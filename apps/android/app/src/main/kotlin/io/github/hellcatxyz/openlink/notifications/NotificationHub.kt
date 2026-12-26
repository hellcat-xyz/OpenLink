package io.github.hellcatxyz.openlink.notifications

import android.content.ComponentName
import android.content.Context
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log
import androidx.core.app.NotificationManagerCompat
import io.github.hellcatxyz.openlink.core.features.snapshotParts
import io.github.hellcatxyz.openlink.core.protocol.DismissResult
import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.NotificationAccess
import io.github.hellcatxyz.openlink.core.protocol.ReplyResult
import io.github.hellcatxyz.openlink.settings.Preferences
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** Where mirrored messages go while sharing is in effect. Returns when the session queued it. */
typealias NotificationSink = suspend (Message) -> Unit

/**
 * Process-wide owner of notification mirroring on the phone. The listener service reports
 * Android's callbacks here; one actor coroutine turns them into protocol messages in order, so
 * the PC sees a single increasing sequence. Nothing is processed, kept or sent while sharing is
 * not in effect (no session, not authorized on either side): the hub then holds no notification
 * content at all. Callbacks never block: the inbox is bounded, and an overflow is repaired with a
 * full snapshot instead of an unbounded queue.
 */
class NotificationHub(private val context: Context, private val preferences: Preferences) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val inbox = Channel<Input>(INBOX_CAPACITY)
    private val overflow = AtomicBoolean(false)
    private val extractor = NotificationExtractor(context, preferences)

    @Volatile
    private var listener: OpenLinkNotificationListener? = null

    private val _access = MutableStateFlow(computeAccess())
    /** Listener access as Android reports it, refreshed on resume and on listener changes. */
    val access: StateFlow<NotificationAccess> = _access.asStateFlow()

    private val _mirrored = MutableStateFlow(0)
    /** Notifications currently mirrored (0 while not sharing). */
    val mirrored: StateFlow<Int> = _mirrored.asStateFlow()

    // ----- Actor state -----
    private class Entry(val sbnKey: String, val dismissible: Boolean, val postedMs: Long, val reply: ReplyAction? = null, var replyId: String? = null)

    /** Replies are authorized for the current session; reply ids are advertised only then. */
    private var repliesEnabled = false
    private val random = java.security.SecureRandom()

    /** A fresh opaque reply id for one notification revision (128 random bits). */
    private fun newReplyId(): String {
        val bytes = ByteArray(16).also(random::nextBytes)
        return java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
    }

    private var sink: NotificationSink? = null
    private val entries = LinkedHashMap<String, Entry>()
    private var seq = 0L
    private var snapshotId = 0L
    private val iconsSent = HashSet<String>()

    init {
        scope.launch { actor() }
        // A changed filter or privacy choice changes what is shared: send a fresh snapshot.
        scope.launch { preferences.notificationFilter.drop(1).collect { inbox.trySend(Input.Resync) } }
    }

    fun component(): ComponentName = ComponentName(context, OpenLinkNotificationListener::class.java)

    private fun computeAccess(): NotificationAccess {
        val granted = NotificationManagerCompat.getEnabledListenerPackages(context).contains(context.packageName)
        return when {
            !granted -> NotificationAccess.NOT_GRANTED
            listener == null -> NotificationAccess.DISCONNECTED
            else -> NotificationAccess.GRANTED
        }
    }

    /** Re-reads the access state (the user may have changed it in Settings). */
    fun refreshAccess() {
        _access.value = computeAccess()
    }

    /** Asks Android to bind the listener again, after it was unbound. */
    fun requestRebind() {
        try {
            NotificationListenerService.requestRebind(component())
        } catch (e: RuntimeException) {
            Log.w(TAG, "rebind refused")
        }
    }

    // ----- Listener callbacks (main thread, never block) -----

    internal fun attach(service: OpenLinkNotificationListener) {
        listener = service
        refreshAccess()
        offer(Input.Resync)
    }

    internal fun detach(service: OpenLinkNotificationListener) {
        if (listener === service) listener = null
        refreshAccess()
    }

    internal fun posted(sbn: StatusBarNotification, ranking: NotificationListenerService.Ranking?) = offer(Input.Posted(sbn, ranking))

    internal fun removed(sbn: StatusBarNotification) = offer(Input.Removed(sbn.key))

    private fun offer(input: Input) {
        if (!inbox.trySend(input).isSuccess) overflow.set(true)
    }

    // ----- Session side -----

    /** Sharing is in effect: start mirroring into [sink]. The PC asks for the snapshot. */
    suspend fun activate(sink: NotificationSink) = inbox.send(Input.Activate(sink))

    /** Sharing stopped: forget everything mirrored. */
    suspend fun deactivate() = inbox.send(Input.Deactivate)

    /** The PC asked for a full snapshot. */
    suspend fun requestSnapshot() = inbox.send(Input.Snapshot)

    /** Pushes a snapshot without a request (after lost messages). */
    fun pushSnapshot() = offer(Input.Resync)

    /** Dismisses a mirrored notification on this phone. The caller checked authorization. */
    suspend fun dismiss(key: String): DismissResult {
        val result = CompletableDeferred<DismissResult>()
        inbox.send(Input.Dismiss(key, result))
        return result.await()
    }

    /** Turns reply ids on or off (authorization changed). Re-sends the snapshot so ids appear or vanish. */
    suspend fun setReplies(enabled: Boolean) = inbox.send(Input.SetReplies(enabled))

    /**
     * Sends [text] through the notification's own RemoteInput action. The PC supplies only the
     * opaque key and the reply id of the current revision; the PendingIntent and result key never
     * leave this process. Each id works once. The text is never logged or stored.
     */
    suspend fun reply(key: String, replyId: String, text: String): ReplyResult {
        val result = CompletableDeferred<ReplyResult>()
        inbox.send(Input.Reply(key, replyId, text, result))
        return result.await()
    }

    private sealed interface Input {
        class SetReplies(val enabled: Boolean) : Input
        class Reply(val key: String, val replyId: String, val text: String, val result: CompletableDeferred<ReplyResult>) : Input
        class Posted(val sbn: StatusBarNotification, val ranking: NotificationListenerService.Ranking?) : Input
        class Removed(val sbnKey: String) : Input
        class Activate(val sink: NotificationSink) : Input
        data object Deactivate : Input
        data object Snapshot : Input
        data object Resync : Input
        class Dismiss(val key: String, val result: CompletableDeferred<DismissResult>) : Input
    }

    private suspend fun actor() {
        for (input in inbox) {
            try {
                handle(input)
                if (overflow.getAndSet(false) && sink != null) snapshot()
            } catch (e: RuntimeException) {
                // A single bad notification must not stop mirroring. No content is logged.
                Log.w(TAG, "notification event failed: ${e.javaClass.simpleName}")
                if (input is Input.Dismiss) input.result.complete(DismissResult.FAILED)
                if (input is Input.Reply) input.result.complete(ReplyResult.FAILED)
            }
        }
    }

    private suspend fun handle(input: Input) {
        when (input) {
            is Input.Activate -> {
                sink = input.sink
                iconsSent.clear()
                entries.clear()
            }
            Input.Deactivate -> {
                sink = null
                repliesEnabled = false
                entries.clear()
                iconsSent.clear()
                _mirrored.value = 0
            }
            Input.Snapshot -> if (sink != null) snapshot()
            Input.Resync -> if (sink != null) snapshot()
            is Input.Posted -> if (sink != null) onPosted(input.sbn, input.ranking)
            is Input.Removed -> if (sink != null) onRemoved(input.sbnKey)
            is Input.Dismiss -> input.result.complete(dismissNow(input.key))
            is Input.SetReplies -> if (input.enabled != repliesEnabled) {
                repliesEnabled = input.enabled
                if (!input.enabled) entries.values.forEach { it.replyId = null }
                if (sink != null) snapshot()
            }
            is Input.Reply -> input.result.complete(replyNow(input.key, input.replyId, input.text))
        }
    }

    private suspend fun emit(message: Message) {
        sink?.invoke(message)
    }

    private suspend fun sendIcon(item: Extracted) {
        val id = item.item.icon ?: return
        val png = item.iconPng ?: return
        if (iconsSent.add(id)) emit(Message.NotificationIcon(id, png))
    }

    private suspend fun onPosted(sbn: StatusBarNotification, ranking: NotificationListenerService.Ranking?) {
        val extracted = extractor.extract(sbn, ranking, preferences.notificationFilter.value)
        val key = NotificationExtractor.hash(sbn.key)
        if (extracted == null) {
            // No longer eligible (for example now secret, or its app was filtered).
            if (entries.remove(key) != null) emit(Message.NotificationRemoved(key, ++seq))
            _mirrored.value = entries.size
            return
        }
        val update = key in entries
        // Every revision gets a new reply id: a reply composed for an older revision is stale.
        val replyId = if (repliesEnabled && extracted.reply != null) newReplyId() else null
        val item = extracted.item.copy(seq = ++seq, reply = replyId)
        sendIcon(extracted)
        entries.remove(key)
        entries[key] = Entry(sbn.key, item.dismissible, item.postedMs, extracted.reply, replyId)
        emit(Message.NotificationPosted(item, if (update) extracted.alertsOnUpdate else extracted.alertsWhenNew))
        // Bounded like the PC: the oldest goes first.
        while (entries.size > FeatureLimits.MAX_NOTIFICATIONS) {
            val oldest = entries.entries.minByOrNull { it.value.postedMs }?.key ?: break
            entries.remove(oldest)
            emit(Message.NotificationRemoved(oldest, ++seq))
        }
        _mirrored.value = entries.size
    }

    private suspend fun onRemoved(sbnKey: String) {
        val key = NotificationExtractor.hash(sbnKey)
        if (entries.remove(key) != null) emit(Message.NotificationRemoved(key, ++seq))
        _mirrored.value = entries.size
    }

    internal fun activeNotifications(): List<StatusBarNotification> = try {
        listener?.activeNotifications?.asList().orEmpty()
    } catch (_: RuntimeException) {
        // The listener was unbound meanwhile.
        emptyList()
    }

    /** Rebuilds the mirrored set from Android's active notifications and sends it. */
    private suspend fun snapshot() {
        val service = listener
        val filter = preferences.notificationFilter.value
        val active = activeNotifications()
        val ranking = try {
            service?.currentRanking
        } catch (e: RuntimeException) {
            null
        }
        val extracted = active
            .sortedByDescending { it.postTime }
            .mapNotNull { sbn ->
                val r = ranking?.let { map -> NotificationListenerService.Ranking().takeIf { map.getRanking(sbn.key, it) } }
                extractor.extract(sbn, r, filter)?.let { sbn.key to it }
            }
            .take(FeatureLimits.MAX_NOTIFICATIONS)
        entries.clear()
        val items = extracted.map { (sbnKey, e) ->
            val replyId = if (repliesEnabled && e.reply != null) newReplyId() else null
            val item = e.item.copy(seq = ++seq, reply = replyId)
            entries[item.key] = Entry(sbnKey, item.dismissible, item.postedMs, e.reply, replyId)
            sendIcon(e)
            item
        }
        val asOf = seq
        snapshotId = if (snapshotId >= 0xFFFF_FFFFL) 1 else snapshotId + 1
        for (part in snapshotParts(snapshotId, asOf, items)) emit(part)
        _mirrored.value = entries.size
    }

    private fun replyNow(key: String, replyId: String, text: String): ReplyResult {
        if (!repliesEnabled) return ReplyResult.NOT_PERMITTED
        val entry = entries[key] ?: return ReplyResult.NOT_FOUND
        val target = entry.reply ?: return ReplyResult.UNAVAILABLE
        val current = entry.replyId ?: return ReplyResult.STALE
        if (!java.security.MessageDigest.isEqual(current.encodeToByteArray(), replyId.encodeToByteArray())) return ReplyResult.STALE
        // Single use: a duplicate or replayed request for this revision is stale from now on,
        // whatever the outcome below. Nothing is retried.
        entry.replyId = null
        if (text.isBlank() || text.encodeToByteArray().size > io.github.hellcatxyz.openlink.core.protocol.ExtLimits.MAX_REPLY_LEN) return ReplyResult.FAILED
        return try {
            val intent = android.content.Intent()
            val results = android.os.Bundle().apply { putCharSequence(target.input.resultKey, text) }
            android.app.RemoteInput.addResultsToIntent(arrayOf(target.input), intent, results)
            android.app.RemoteInput.setResultsSource(intent, android.app.RemoteInput.SOURCE_FREE_FORM_INPUT)
            target.action.actionIntent.send(context, 0, intent)
            ReplyResult.SUBMITTED
        } catch (e: android.app.PendingIntent.CanceledException) {
            ReplyResult.FAILED
        } catch (e: RuntimeException) {
            // The intent may or may not have reached the app.
            ReplyResult.UNCERTAIN
        }
    }

    private fun dismissNow(key: String): DismissResult {
        val entry = entries[key] ?: return DismissResult.NOT_FOUND
        if (!entry.dismissible) return DismissResult.NOT_DISMISSIBLE
        val service = listener ?: return DismissResult.FAILED
        return try {
            service.cancelNotification(entry.sbnKey)
            DismissResult.DISMISSED
        } catch (e: RuntimeException) {
            DismissResult.FAILED
        }
    }

    private companion object {
        const val TAG = "OpenLinkNotifications"
        const val INBOX_CAPACITY = 256
    }
}
