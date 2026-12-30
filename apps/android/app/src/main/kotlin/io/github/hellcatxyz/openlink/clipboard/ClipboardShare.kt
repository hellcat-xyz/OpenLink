package io.github.hellcatxyz.openlink.clipboard

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.PersistableBundle
import io.github.hellcatxyz.openlink.core.features.ClipTextException
import io.github.hellcatxyz.openlink.core.features.ClipboardLedger
import io.github.hellcatxyz.openlink.core.features.OutgoingClip
import io.github.hellcatxyz.openlink.core.features.OutgoingState
import io.github.hellcatxyz.openlink.core.features.PhoneEffective
import io.github.hellcatxyz.openlink.core.protocol.ClipOrigin
import io.github.hellcatxyz.openlink.core.protocol.ClipReason
import io.github.hellcatxyz.openlink.core.protocol.ClipStatus
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.trust.TrustRepository
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Text received from the PC, kept in memory only until copied, discarded or expired. */
data class ReceivedClip(
    val transfer: String,
    val text: String,
    val sensitive: Boolean,
    val atMs: Long,
    val copied: Boolean,
    /** Session generation it arrived in; an `applied` answer goes only to that session. */
    val generation: Long = 0,
)

/** What clipboard sharing can do right now. */
data class ClipLink(val connected: Boolean = false, val pcName: String? = null, val effective: PhoneEffective = PhoneEffective())

/** Result of reading this phone's clipboard while OpenLink is focused. */
sealed interface ClipRead {
    data class Text(val text: String, val sensitive: Boolean) : ClipRead
    data object Empty : ClipRead
    data object Unsupported : ClipRead
}

/**
 * Process-wide clipboard sharing (specification §11.6), within Android's rules: this app reads the
 * clipboard only while it is focused and the user asked (or enabled sending while open); it never
 * reads in the background. Text from the PC is kept in memory, shown in a notification without its
 * content, and written to the clipboard when the user taps Copy (or automatically if enabled).
 * Nothing is stored on disk, nothing is queued while disconnected.
 */
class ClipboardShare(private val context: Context, private val trust: TrustRepository) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val lock = Any()
    private val ledger = ClipboardLedger()
    private val notifier = ClipboardNotifier(context)
    private val epoch = AtomicLong()
    /** Bumped when a session starts or ends. */
    private val generation = AtomicLong()
    private var expiry: Job? = null
    private var lastHandledClip = 0L

    @Volatile
    private var session: ClientSession? = null

    private val _link = MutableStateFlow(ClipLink())
    val link: StateFlow<ClipLink> = _link.asStateFlow()

    private val _received = MutableStateFlow<ReceivedClip?>(null)
    val received: StateFlow<ReceivedClip?> = _received.asStateFlow()

    private val _sent = MutableStateFlow<List<OutgoingClip>>(emptyList())
    val sent: StateFlow<List<OutgoingClip>> = _sent.asStateFlow()

    private val manager: ClipboardManager? get() = context.getSystemService(ClipboardManager::class.java)

    init {
        scope.launch {
            while (isActive) {
                _sent.first { transfers -> transfers.any { it.state == OutgoingState.SENDING } }
                delay(1_000)
                synchronized(lock) { if (ledger.expire()) _sent.value = ledger.sent }
            }
        }
    }

    private fun permissions() = trust.pcs.value.firstOrNull()?.permissions

    /** A session with [pcName] started. */
    fun attach(active: ClientSession, pcName: String) {
        synchronized(lock) {
            session = active
            generation.incrementAndGet()
            ledger.newSession()
            _sent.value = ledger.sent
        }
        _link.value = ClipLink(connected = true, pcName = pcName)
    }

    /** Effective access changed; revocations cancel queued transfers and drop received text. */
    fun update(effective: PhoneEffective) {
        val before = _link.value.effective
        if (before.clipboardToPc && !effective.clipboardToPc) epoch.incrementAndGet()
        if (before.clipboardFromPc && !effective.clipboardFromPc) discardReceived()
        _link.value = _link.value.copy(effective = effective)
    }

    /** The session ended. Received text stays until it expires; nothing is queued. */
    fun detach(active: ClientSession) {
        synchronized(lock) {
            if (session !== active) return
            session = null
            generation.incrementAndGet()
            epoch.incrementAndGet()
            ledger.newSession()
            _sent.value = ledger.sent
        }
        _link.value = ClipLink()
    }

    /** Sends [text] to the PC. Fails with [ClipTextException] when not allowed or invalid. */
    suspend fun send(text: String, origin: ClipOrigin, sensitive: Boolean): Result<String> {
        val active = session ?: return Result.failure(ClipTextException(ClipReason.OTHER))
        if (!_link.value.effective.clipboardToPc) return Result.failure(ClipTextException(ClipReason.NOT_PERMITTED))
        if (origin == ClipOrigin.AUTOMATIC && permissions()?.clipboardAutoSend != true) {
            return Result.failure(ClipTextException(ClipReason.NOT_PERMITTED))
        }
        val message = synchronized(lock) {
            val prepared = ledger.prepare(text, sensitive, origin)
            _sent.value = ledger.sent
            prepared
        }.getOrElse { return Result.failure(it) }
        val current = epoch.get()
        active.send(message) { epoch.get() == current }
        return Result.success(message.transfer)
    }

    /** Text from the PC. Always answered: delivered, applied or rejected. */
    suspend fun onIncoming(active: ClientSession, message: Message.ClipboardText) {
        val reason = when {
            !_link.value.effective.clipboardFromPc -> ClipReason.NOT_PERMITTED
            else -> synchronized(lock) { ledger.acceptIncoming(message) }
        }
        if (reason != null) {
            active.send(Message.ClipboardAck(message.transfer, ClipStatus.REJECTED, reason))
            return
        }
        val clip = ReceivedClip(message.transfer, message.text, message.sensitive, System.currentTimeMillis(), copied = false, generation = generation.get())
        _received.value = clip
        active.send(Message.ClipboardAck(message.transfer, ClipStatus.DELIVERED))
        scheduleExpiry(clip)
        val autoCopied = permissions()?.clipboardAutoCopy == true && copyReceived(clip.transfer)
        // Automatic copying off or failed: offer the manual copy, unless the text is already gone.
        if (!autoCopied && _received.value?.transfer == clip.transfer) {
            notifier.showReceived(_link.value.pcName ?: "your PC", clip)
        }
    }

    fun onAck(message: Message.ClipboardAck) {
        synchronized(lock) { if (ledger.onAck(message)) _sent.value = ledger.sent }
    }

    private fun scheduleExpiry(clip: ReceivedClip) {
        expiry?.cancel()
        expiry = scope.launch {
            delay(if (clip.sensitive) SENSITIVE_TTL_MS else TTL_MS)
            if (_received.value?.transfer == clip.transfer) discardReceived()
        }
    }

    /**
     * Writes the received text to this phone's clipboard (the user tapped Copy, or automatic
     * copying is on) and tells the PC. The write is marked so it is not sent back.
     *
     * [expected] is set for automatic copying: the write happens only for that transfer, in the
     * session it arrived in, with automatic copying still on. Every copy revalidates the receive
     * permission and expiry, and a completion never overwrites newer received text.
     */
    suspend fun copyReceived(expected: String? = null): Boolean {
        val clip = _received.value ?: return false
        if (expected != null) {
            if (clip.transfer != expected || clip.generation != generation.get()) return false
            if (permissions()?.clipboardAutoCopy != true) return false
        }
        val ttl = if (clip.sensitive) SENSITIVE_TTL_MS else TTL_MS
        if (permissions()?.clipboardReceive != true || System.currentTimeMillis() - clip.atMs >= ttl) {
            if (_received.value?.transfer == clip.transfer) discardReceived()
            return false
        }
        val marker = synchronized(lock) { ledger.newMarker().also(ledger::recordOwnWrite) }
        val written = withContext(Dispatchers.Main) {
            // Checked again on the thread that writes: newer text or a discard wins.
            _received.value?.transfer == clip.transfer && write(clip.text, clip.sensitive, marker)
        }
        if (!written) return false
        val updated = _received.compareAndSet(clip, clip.copy(copied = true))
        if (updated) notifier.cancel()
        if (!clip.copied && clip.generation == generation.get()) session?.send(Message.ClipboardAck(clip.transfer, ClipStatus.APPLIED))
        return true
    }

    /** [copyReceived] on this object's scope, for callers without one (notification action). */
    fun copyInBackground(done: () -> Unit) {
        scope.launch {
            try {
                copyReceived()
            } finally {
                done()
            }
        }
    }

    /** Forgets the received text. */
    fun discardReceived() {
        _received.value = null
        expiry?.cancel()
        notifier.cancel()
    }

    private fun write(text: String, sensitive: Boolean, marker: String): Boolean {
        val cm = manager ?: return false
        val clip = ClipData.newPlainText("OpenLink", text)
        clip.description.extras = PersistableBundle().apply {
            putString(MARKER, marker)
            if (sensitive) putBoolean(EXTRA_IS_SENSITIVE, true)
        }
        return try {
            cm.setPrimaryClip(clip)
            true
        } catch (e: RuntimeException) {
            false
        }
    }

    /**
     * Reads plain text from the clipboard. Call only while OpenLink is focused and the user acted
     * (Android refuses background reads). Only the text of the first item is read: URIs, intents
     * and other formats are never resolved.
     */
    fun read(): ClipRead {
        val cm = manager ?: return ClipRead.Empty
        val clip = try {
            cm.primaryClip
        } catch (e: SecurityException) {
            null
        } ?: return ClipRead.Empty
        val description = clip.description
        if (!description.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) && !description.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML)) {
            return ClipRead.Unsupported
        }
        val text = clip.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString()?.takeIf { it.isNotEmpty() } ?: return ClipRead.Empty
        return ClipRead.Text(text, description.extras?.getBoolean(EXTRA_IS_SENSITIVE) == true)
    }

    /**
     * The clipboard changed, or OpenLink regained focus, while it is focused. Sends the new text
     * automatically if the user enabled it, unless OpenLink wrote it, it is marked sensitive, or
     * this change was already handled (duplicate callbacks, refocus without a change).
     */
    suspend fun onFocusedClipboardChange() {
        if (permissions()?.clipboardAutoSend != true || !_link.value.effective.clipboardToPc) return
        val cm = manager ?: return
        val clip = try {
            cm.primaryClip
        } catch (e: SecurityException) {
            null
        } ?: return
        val description = clip.description
        val stamp = description.timestamp
        val marker = description.extras?.getString(MARKER)
        synchronized(lock) {
            if (stamp != 0L && stamp == lastHandledClip) return
            lastHandledClip = stamp
            if (ledger.isOwnWrite(marker)) return
        }
        val read = read() as? ClipRead.Text ?: return
        if (read.sensitive) return
        send(read.text, ClipOrigin.AUTOMATIC, false)
    }

    companion object {
        /** `ClipDescription.EXTRA_IS_SENSITIVE`; the same key is honored before API 33. */
        const val EXTRA_IS_SENSITIVE = "android.content.extra.IS_SENSITIVE"
        private const val MARKER = "io.github.hellcatxyz.openlink.WRITTEN_BY"
        const val TTL_MS = 10 * 60_000L
        const val SENSITIVE_TTL_MS = 2 * 60_000L
    }
}
