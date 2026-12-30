package io.github.hellcatxyz.openlink.files

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.StatFs
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import io.github.hellcatxyz.openlink.core.features.PhoneEffective
import io.github.hellcatxyz.openlink.core.files.FileNames
import io.github.hellcatxyz.openlink.core.files.FileStream
import io.github.hellcatxyz.openlink.core.files.FileStreamException
import io.github.hellcatxyz.openlink.core.files.Progress
import io.github.hellcatxyz.openlink.core.files.StreamSink
import io.github.hellcatxyz.openlink.core.files.StreamSource
import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.FileCancelReason
import io.github.hellcatxyz.openlink.core.protocol.FileLimits
import io.github.hellcatxyz.openlink.core.protocol.FileRejectReason
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.OfferedFile
import io.github.hellcatxyz.openlink.core.protocol.key16
import io.github.hellcatxyz.openlink.core.session.ClientSession
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.SecureRandom
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.SSLSocket
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

enum class Direction { TO_PC, FROM_PC }

enum class Phase {
    /** Incoming: waiting for this phone's user. */
    AWAITING_DECISION,

    /** Outgoing: waiting for the PC's user. */
    WAITING_FOR_PC,
    CONNECTING,
    RUNNING,
    COMPLETED,
    REJECTED,
    FAILED,
    CANCELLED,
    ;

    val finished: Boolean get() = this == COMPLETED || this == REJECTED || this == FAILED || this == CANCELLED
}

data class TransferFile(val name: String, val size: Long, val uri: Uri?, val mime: String)

/** One transfer as the UI shows it. Every value is real: bytes and speed come from the stream. */
data class TransferUi(
    val id: String,
    val direction: Direction,
    val files: List<TransferFile>,
    val total: Long,
    val phase: Phase,
    val bytes: Long = 0,
    val speedBps: Long = 0,
    val filesDone: Int = 0,
    val message: String? = null,
    val createdMs: Long = System.currentTimeMillis(),
    val deadlineMs: Long? = null,
)

/** A file the user picked or shared, with the size its provider reports. */
class PickedFile(val uri: Uri, val name: String, val size: Long, val mime: String)

/**
 * File transfers with the paired PC (specification §11.7): offers on the session, bytes on a
 * separate `openlink-file/1` TLS connection to the same pinned PC. Received files go to
 * Download/OpenLink through MediaStore (no storage permission; pending until verified, removed
 * if verification fails). Sources are content URIs from the Storage Access Framework or the
 * share sheet; nothing else on the phone is readable.
 */
class FileTransfers(private val context: Context) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val resolver = context.contentResolver
    private val random = SecureRandom()
    private val notifier = FileNotifier(context)

    private class Entry(
        @Volatile var ui: TransferUi,
        val token: String? = null,
        @Volatile var galleryAllowed: (() -> Boolean)? = null,
    ) {
        val fromGallery = galleryAllowed != null
        val progress = Progress()
        val cancelled = AtomicBoolean()
        @Volatile var socket: SSLSocket? = null
        var job: Job? = null
        var sample = System.currentTimeMillis() to 0L
        var dataToken: String? = token
    }

    private val lock = Any()
    private val entries = LinkedHashMap<String, Entry>()
    private val _transfers = MutableStateFlow<List<TransferUi>>(emptyList())
    val transfers: StateFlow<List<TransferUi>> = _transfers.asStateFlow()

    @Volatile private var session: ClientSession? = null
    @Volatile private var connector: (suspend () -> SSLSocket)? = null
    @Volatile private var effective = PhoneEffective()
    @Volatile var pcName: String = "your PC"
        private set
    private var ticker: Job? = null

    private fun publish() {
        val list = synchronized(lock) {
            entries.values.map { it.ui }.reversed().also { _transfers.value = it }
        }
        notifier.update(list, pcName)
    }

    private fun newKey(): String = ByteArray(16).also(random::nextBytes).let(::key16)

    private fun update(id: String, change: (TransferUi) -> TransferUi) {
        synchronized(lock) { entries[id]?.let { it.ui = change(it.ui) } }
        publish()
    }

    // ----- Session lifecycle -----

    fun attach(active: ClientSession, name: String, connect: suspend () -> SSLSocket) {
        session = active
        connector = connect
        pcName = name
        ticker?.cancel()
        ticker = scope.launch { tick(active) }
    }

    /** The session ended: transfers cannot outlive it (no resumption); partial files are removed. */
    fun detach(active: ClientSession) {
        if (session !== active) return
        session = null
        connector = null
        effective = PhoneEffective()
        stopAll(null, Phase.FAILED, "Connection to the PC was lost. Send the files again.", sendCancel = null)
        ticker?.cancel()
    }

    /** Effective access changed: a revoked direction stops at once. */
    fun update(next: PhoneEffective) {
        val before = effective
        effective = next
        if (before.filesToPc && !next.filesToPc) stopAll(Direction.TO_PC, Phase.CANCELLED, "Sending files was turned off.", FileCancelReason.REVOKED)
        if (before.filesFromPc && !next.filesFromPc) stopAll(Direction.FROM_PC, Phase.CANCELLED, "Receiving files was turned off.", FileCancelReason.REVOKED)
    }

    private fun stopAll(direction: Direction?, phase: Phase, message: String, sendCancel: FileCancelReason?) {
        val stopped = synchronized(lock) {
            entries.values.filter { !it.ui.phase.finished && (direction == null || it.ui.direction == direction) }.onEach { stop(it, phase, message) }
        }
        if (sendCancel != null) {
            val active = session
            if (active != null) scope.launch { stopped.forEach { active.send(Message.FileCancel(it.ui.id, sendCancel)) } }
        }
        if (stopped.isNotEmpty()) publish()
    }

    /** Marks [e] finished and interrupts its connection. Caller holds [lock]. */
    private fun stop(e: Entry, phase: Phase, message: String?) {
        e.cancelled.set(true)
        runCatching { e.socket?.close() }
        e.ui = e.ui.copy(phase = phase, message = message, speedBps = 0, deadlineMs = null)
        e.galleryAllowed = null
        if (!e.fromGallery) releaseGrants(e.ui)
    }

    // ----- Sending -----

    /** Reads name and size of picked or shared content URIs. Files without a known size are refused. */
    fun describe(uris: List<Uri>): Result<List<PickedFile>> = runCatching {
        uris.map { uri ->
            var name: String? = null
            var size: Long? = null
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    val ni = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    val si = c.getColumnIndex(OpenableColumns.SIZE)
                    if (ni >= 0 && !c.isNull(ni)) name = c.getString(ni)
                    if (si >= 0 && !c.isNull(si)) size = c.getLong(si)
                }
            }
            // Some providers leave SIZE empty (for example a MediaStore item just written); a
            // file-backed descriptor still knows its length. Pipes report -1 and stay refused.
            val known = size
                ?: runCatching { resolver.openFileDescriptor(uri, "r")?.use { it.statSize.takeIf { s -> s >= 0 } } }.getOrNull()
                ?: throw IOException("${name ?: "A file"} has no known size. OpenLink sends only files whose size the app providing them reports.")
            val display = FileNames.sanitize(name ?: uri.lastPathSegment ?: "file")
            PickedFile(uri, display, known, resolver.getType(uri) ?: "application/octet-stream")
        }
    }

    /** Offers [files] to the PC. The user's grant for each URI is kept until the transfer ends. */
    suspend fun send(files: List<PickedFile>): Result<String> = offer(files, null)

    internal suspend fun sendGallery(files: List<PickedFile>, allowed: () -> Boolean): Result<String> =
        offer(files, allowed)

    private suspend fun offer(files: List<PickedFile>, galleryAllowed: (() -> Boolean)?): Result<String> {
        val active = session ?: return Result.failure(IOException("Not connected to the PC."))
        if (!effective.filesToPc) return Result.failure(IOException("Sending files is off here or receiving is off on the PC."))
        if (files.isEmpty()) return Result.failure(IOException("No files selected."))
        if (files.size > FileLimits.MAX_FILES) return Result.failure(IOException("Send at most ${FileLimits.MAX_FILES} files at a time."))
        val total = files.fold(0L) { a, f -> a + f.size }
        if (total > FeatureLimits.MAX_SAFE_INTEGER) return Result.failure(IOException("The files are too large."))
        if (galleryAllowed == null) files.forEach { f ->
            // Keeps read access after the picker or share sheet closes; released when the transfer ends.
            runCatching { context.grantUriPermission(context.packageName, f.uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        }
        val id = newKey()
        val ui = TransferUi(
            id = id,
            direction = Direction.TO_PC,
            files = files.map { TransferFile(it.name, it.size, it.uri, it.mime) },
            total = total,
            phase = Phase.WAITING_FOR_PC,
            deadlineMs = System.currentTimeMillis() + ANSWER_TIMEOUT_MS,
        )
        synchronized(lock) {
            if (galleryAllowed != null && (!galleryAllowed() ||
                    entries.values.count { !it.ui.phase.finished && it.fromGallery } >= MAX_ACTIVE)) {
                return Result.failure(IOException("Gallery transfer is unavailable."))
            }
            entries[id] = Entry(ui, galleryAllowed = galleryAllowed)
        }
        prune()
        publish()
        active.send(Message.FileOffer(id, files.map { OfferedFile(it.name.take(200), it.size) })) {
            galleryAllowed?.invoke() != false
        }
        return Result.success(id)
    }

    private fun releaseGrants(ui: TransferUi) {
        if (ui.direction != Direction.TO_PC) return
        ui.files.forEach { f -> f.uri?.let { runCatching { context.revokeUriPermission(context.packageName, it, Intent.FLAG_GRANT_READ_URI_PERMISSION) } } }
    }

    // ----- Messages from the PC -----

    suspend fun onMessage(m: Message) {
        val active = session ?: return
        when (m) {
            is Message.FileOffer -> {
                val reject: FileRejectReason? = when {
                    synchronized(lock) { entries.containsKey(m.transfer) } -> return
                    !effective.filesFromPc -> FileRejectReason.NOT_PERMITTED
                    m.token == null -> FileRejectReason.OTHER
                    synchronized(lock) { entries.values.count { it.ui.direction == Direction.FROM_PC && !it.ui.phase.finished } } >= MAX_ACTIVE -> FileRejectReason.BUSY
                    m.files.fold(0L) { a, f -> a + f.size } > freeSpace() - SPACE_MARGIN -> FileRejectReason.NO_SPACE
                    else -> null
                }
                if (reject != null) {
                    active.send(Message.FileResponse(m.transfer, false, reject))
                    return
                }
                val files = m.files.map { f ->
                    val name = FileNames.sanitize(f.name)
                    TransferFile(name, f.size, null, mimeOf(name))
                }
                val ui = TransferUi(
                    id = m.transfer,
                    direction = Direction.FROM_PC,
                    files = files,
                    total = files.fold(0L) { a, f -> a + f.size },
                    phase = Phase.AWAITING_DECISION,
                    deadlineMs = System.currentTimeMillis() + DECISION_TIMEOUT_MS,
                )
                synchronized(lock) { entries[m.transfer] = Entry(ui, m.token) }
                prune()
                publish()
                notifier.offer(ui, pcName)
            }
            is Message.FileResponse -> {
                val e = synchronized(lock) { entries[m.transfer] } ?: return
                if (e.ui.direction != Direction.TO_PC || e.ui.phase != Phase.WAITING_FOR_PC) return
                if (m.accepted && m.token != null && effective.filesToPc) {
                    e.dataToken = m.token
                    update(m.transfer) { it.copy(phase = Phase.CONNECTING, deadlineMs = null) }
                    start(e)
                } else if (m.accepted) {
                    active.send(Message.FileCancel(m.transfer, FileCancelReason.REVOKED))
                    synchronized(lock) { stop(e, Phase.CANCELLED, "Sending files was turned off.") }
                    publish()
                } else {
                    synchronized(lock) { stop(e, Phase.REJECTED, rejectText(m.reason)) }
                    publish()
                }
            }
            is Message.FileCancel -> {
                val e = synchronized(lock) { entries[m.transfer] } ?: return
                if (e.ui.phase.finished) return
                synchronized(lock) { stop(e, if (m.reason == FileCancelReason.CANCELLED) Phase.CANCELLED else Phase.FAILED, "On the PC: ${cancelText(m.reason)}") }
                publish()
            }
            else -> Unit
        }
    }

    // ----- User actions -----

    fun accept(id: String) {
        val active = session ?: return
        val e = synchronized(lock) { entries[id] } ?: return
        if (e.ui.phase != Phase.AWAITING_DECISION || !effective.filesFromPc) return
        update(id) { it.copy(phase = Phase.CONNECTING, deadlineMs = null) }
        notifier.cancelOffer(id)
        scope.launch {
            active.send(Message.FileResponse(id, true))
            start(e)
        }
    }

    fun decline(id: String) {
        val active = session
        val e = synchronized(lock) { entries[id] } ?: return
        if (e.ui.phase != Phase.AWAITING_DECISION) return
        synchronized(lock) { stop(e, Phase.REJECTED, "Declined") }
        notifier.cancelOffer(id)
        publish()
        if (active != null) scope.launch { active.send(Message.FileResponse(id, false, FileRejectReason.DECLINED)) }
    }

    fun cancel(id: String) {
        val e = synchronized(lock) { entries[id] } ?: return
        if (e.ui.phase == Phase.AWAITING_DECISION) return decline(id)
        if (e.ui.phase.finished) return
        synchronized(lock) { stop(e, Phase.CANCELLED, "Cancelled") }
        publish()
        val active = session ?: return
        scope.launch { active.send(Message.FileCancel(id, FileCancelReason.CANCELLED)) }
    }

    fun clearFinished() {
        synchronized(lock) { entries.values.removeAll { it.ui.phase.finished } }
        publish()
    }

    internal fun cancelGallery() {
        val stopped = synchronized(lock) {
            entries.values.filter { !it.ui.phase.finished && it.fromGallery }.onEach {
                stop(it, Phase.CANCELLED, "Gallery access ended.")
            }
        }
        if (stopped.isEmpty()) return
        publish()
        val active = session ?: return
        scope.launch { stopped.forEach { active.send(Message.FileCancel(it.ui.id, FileCancelReason.REVOKED)) } }
    }

    private fun prune() {
        synchronized(lock) {
            val finished = entries.values.filter { it.ui.phase.finished }
            if (finished.size > MAX_FINISHED) finished.take(finished.size - MAX_FINISHED).forEach { entries.remove(it.ui.id) }
        }
    }

    // ----- Data connection -----

    private fun start(e: Entry) {
        val connect = connector ?: return
        e.job = scope.launch {
            val id = e.ui.id
            val token = e.dataToken ?: return@launch
            var received: DownloadsSink? = null
            val result = runCatching {
                val socket = connect()
                e.socket = socket
                if (e.cancelled.get() || e.galleryAllowed?.invoke() == false) {
                    socket.close()
                    throw FileStreamException(FileCancelReason.CANCELLED, "cancelled")
                }
                socket.soTimeout = STALL_MS
                socket.use { s ->
                    val output = s.outputStream
                    val input = s.inputStream
                    output.write(FileStream.header(id, token))
                    update(id) { it.copy(phase = Phase.RUNNING) }
                    synchronized(lock) { e.sample = System.currentTimeMillis() to 0L }
                    if (e.ui.direction == Direction.TO_PC) {
                        val sources = e.ui.files.map { f ->
                            object : StreamSource {
                                override val size = f.size
                                override fun open(): InputStream = f.uri?.let { resolver.openInputStream(it) } ?: throw IOException("The file is no longer available")
                            }
                        }
                        FileStream.send(input, output, sources, e.progress, {
                            e.cancelled.get() || e.galleryAllowed?.invoke() == false
                        }, beforeAck = { s.soTimeout = ACK_MS })
                    } else {
                        val sink = DownloadsSink(e.ui.files)
                        received = sink
                        FileStream.receive(input, output, e.ui.files.map { it.size }, sink, e.progress, { e.cancelled.get() })
                    }
                }
            }
            val failure = result.exceptionOrNull()
            synchronized(lock) {
                if (!e.ui.phase.finished) {
                    if (failure == null) {
                        val files = received?.let { sink -> e.ui.files.mapIndexed { i, f -> f.copy(uri = sink.publishedUri(i)) } } ?: e.ui.files
                        e.ui = e.ui.copy(phase = Phase.COMPLETED, files = files, bytes = e.progress.bytes.get(), filesDone = e.ui.files.size, speedBps = 0, message = null)
                        e.galleryAllowed = null
                        if (!e.fromGallery) releaseGrants(e.ui)
                    } else {
                        val reason = (failure as? FileStreamException)?.reason ?: FileCancelReason.FAILED
                        stop(e, Phase.FAILED, cancelText(reason))
                        val active = session
                        if (active != null) scope.launch { active.send(Message.FileCancel(id, reason)) }
                    }
                } else {
                    // Already stopped: keep the files that were verified before the stop.
                    received?.let { sink -> e.ui = e.ui.copy(files = e.ui.files.mapIndexed { i, f -> f.copy(uri = sink.publishedUri(i)) }) }
                }
            }
            publish()
            if (failure == null) notifier.completed(e.ui, pcName)
        }
    }

    /** Received files: MediaStore Downloads/OpenLink, pending (invisible) until verified. */
    private inner class DownloadsSink(private val files: List<TransferFile>) : StreamSink {
        val uris = arrayOfNulls<Uri>(files.size)

        override fun open(index: Int): OutputStream {
            val f = files[index]
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, f.name)
                put(MediaStore.MediaColumns.MIME_TYPE, f.mime)
                put(MediaStore.MediaColumns.RELATIVE_PATH, "Download/OpenLink")
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            // MediaStore picks "name (1).ext" when the name exists; nothing is overwritten.
            val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: throw IOException("Downloads is not available")
            uris[index] = uri
            return resolver.openOutputStream(uri, "w") ?: throw IOException("Downloads is not writable")
        }

        /** Set only after MediaStore confirmed publication; read from the transfer job afterwards. */
        private val published = java.util.concurrent.atomic.AtomicIntegerArray(files.size)

        /** The URI of file [index] if it was verified and published, else null. */
        fun publishedUri(index: Int): Uri? = if (published.get(index) == 1) uris[index] else null

        override fun commit(index: Int) {
            val uri = uris[index] ?: throw IOException("file $index has no pending destination")
            // update() returns the number of rows changed; anything but 1 means the file is still
            // pending (invisible) or gone, so it is not delivered. The stream then discards it.
            val rows = resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
            if (rows != 1) throw IOException("Downloads did not publish file $index")
            published.set(index, 1)
        }

        override fun discard(index: Int) {
            if (published.get(index) == 1) return
            val uri = uris[index] ?: return
            runCatching { resolver.delete(uri, null, null) }
            uris[index] = null
        }
    }

    // ----- Progress and deadlines -----

    private suspend fun tick(active: ClientSession) {
        while (currentCoroutineContext().isActive) {
            _transfers.first { transfers -> transfers.any { !it.phase.finished } }
            delay(TICK_MS)
            val now = System.currentTimeMillis()
            val expired = mutableListOf<Pair<String, Message>>()
            var changed = false
            synchronized(lock) {
                if (session !== active) return
                for (e in entries.values) {
                    val ui = e.ui
                    val deadline = ui.deadlineMs
                    if (deadline != null && now > deadline && !ui.phase.finished) {
                        if (ui.phase == Phase.AWAITING_DECISION) {
                            stop(e, Phase.REJECTED, "No decision in time")
                            expired += ui.id to Message.FileResponse(ui.id, false, FileRejectReason.TIMEOUT)
                        } else {
                            stop(e, Phase.FAILED, "No answer from the PC")
                            expired += ui.id to Message.FileCancel(ui.id, FileCancelReason.TIMEOUT)
                        }
                        changed = true
                    }
                    if (e.ui.phase == Phase.RUNNING) {
                        val bytes = e.progress.bytes.get()
                        val (at, before) = e.sample
                        val dt = now - at
                        if (dt >= 500) {
                            val instant = (bytes - before) * 1000 / dt
                            val speed = if (e.ui.speedBps == 0L) instant else (e.ui.speedBps * 3 + instant * 2) / 5
                            e.sample = now to bytes
                            e.ui = e.ui.copy(bytes = bytes, speedBps = speed, filesDone = e.progress.filesDone.get())
                            changed = true
                        }
                    }
                }
            }
            expired.forEach { (id, m) ->
                notifier.cancelOffer(id)
                active.send(m)
            }
            if (changed) publish()
        }
    }

    private fun freeSpace(): Long = runCatching {
        StatFs((context.getExternalFilesDir(null) ?: context.filesDir).path).availableBytes
    }.getOrDefault(Long.MAX_VALUE)

    companion object {
        const val DECISION_TIMEOUT_MS = 120_000L
        const val ANSWER_TIMEOUT_MS = 150_000L
        const val MAX_ACTIVE = 8
        const val MAX_FINISHED = 50
        const val STALL_MS = 30_000
        const val ACK_MS = 120_000
        const val TICK_MS = 500L
        const val SPACE_MARGIN = 64L * 1024 * 1024

        fun mimeOf(name: String): String =
            name.substringAfterLast('.', "").lowercase().takeIf { it.isNotEmpty() }
                ?.let { MimeTypeMap.getSingleton().getMimeTypeFromExtension(it) } ?: "application/octet-stream"

        fun rejectText(reason: FileRejectReason?): String = when (reason) {
            FileRejectReason.DECLINED -> "Declined on the PC"
            FileRejectReason.NOT_PERMITTED -> "The PC does not accept files from this phone. Turn on receiving on the PC."
            FileRejectReason.BUSY -> "The PC has too many transfers waiting. Try again shortly."
            FileRejectReason.TOO_LARGE -> "Too large for the PC"
            FileRejectReason.NO_SPACE -> "Not enough free space on the PC"
            FileRejectReason.TIMEOUT -> "Nobody accepted on the PC in time"
            else -> "The PC refused the files"
        }

        fun cancelText(reason: FileCancelReason): String = when (reason) {
            FileCancelReason.CANCELLED -> "Cancelled"
            FileCancelReason.INTEGRITY -> "A file failed the integrity check and was discarded"
            FileCancelReason.TIMEOUT -> "The transfer stalled"
            FileCancelReason.REVOKED -> "File sharing was turned off"
            FileCancelReason.SOURCE_CHANGED -> "A file changed while it was being sent"
            FileCancelReason.NO_SPACE -> "Not enough free space"
            FileCancelReason.FAILED -> "The connection failed"
        }
    }
}
