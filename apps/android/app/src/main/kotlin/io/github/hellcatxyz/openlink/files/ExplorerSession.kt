package io.github.hellcatxyz.openlink.files

import android.content.Context
import android.os.CancellationSignal
import android.os.SystemClock
import io.github.hellcatxyz.openlink.core.files.*
import io.github.hellcatxyz.openlink.core.protocol.*
import io.github.hellcatxyz.openlink.trust.TrustRepository
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.Socket
import javax.net.ssl.SSLSocket
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** The control connection owns the lease, including the blocking provider and TLS calls. */
internal class ExplorerSession(
    private val context: Context,
    private val pc: String,
    private val trust: TrustRepository,
    private val established: () -> Boolean,
    private val connect: suspend ((Socket) -> Unit) -> SSLSocket,
    private val resume: Boolean,
) {
    private class Lease(val epoch: Long) {
        val signal = CancellationSignal()
        @Volatile var socket: Socket? = null
        var job: Job? = null
        fun attach(s: Socket) {
            socket = s
            if (signal.isCanceled) s.close()
        }
        fun cancel() {
            signal.cancel()
            runCatching { socket?.close() }
            job?.cancel()
        }
    }

    private var lease: Lease? = null
    private val worker = Mutex()
    private var openWindow = 0L
    private var opened = 0

    @Synchronized fun close() {
        lease?.cancel()
        lease = null
    }

    @Synchronized fun start(scope: CoroutineScope, message: ExplorerMessage.Open) {
        val now = SystemClock.elapsedRealtime()
        if (now - openWindow >= 1000) { openWindow = now; opened = 0 }
        if (!established() || ++opened > 4) return
        close()
        val policy = trust.sharing.value
        val next = Lease(policy.epoch)
        lease = next
        val current = {
            !next.signal.isCanceled && established() && trust.sharing.value.epoch == next.epoch &&
                trust.pcs.value.any { it.id == pc }
        }
        next.job = scope.launch(Dispatchers.IO) {
            try {
                worker.withLock {
                    if (!current()) return@withLock
                    val docs = DocumentTree(context, pc, policy, current, next.signal)
                    connect(next::attach).use { socket ->
                        next.attach(socket)
                        val input = DataInputStream(socket.inputStream)
                        val out = DataOutputStream(socket.outputStream)
                        out.writeBytes("OLX1")
                        out.write(requireNotNull(key16Bytes(message.token)))
                        out.flush()
                        val wire = ExplorerWire()
                        var window = 0L
                        var requests = 0
                        while (current()) {
                            socket.soTimeout = 0
                            val bytes = GalleryWire.read(input)
                            socket.soTimeout = 30000
                            if (!current()) break
                            val time = SystemClock.elapsedRealtime()
                            if (time - window >= 1000) { window = time; requests = 0 }
                            if (++requests > 128) delay(1000 - (time - window))
                            val r = wire.decode(bytes)
                            if (r.op != "push" && r.op != "pull") docs.resetOffer()
                            var length = r.size
                            var source: StreamSource? = null
                            var sink: StreamSink? = null
                            var payload = ByteArray(0)
                            val status = try {
                                when (r.op) {
                                    "prepare_write", "prepare_read" -> {
                                        if (!resume) throw FolderError(4)
                                        payload = docs.prepare(r)
                                    }
                                    "push" -> {
                                        if (!resume) throw FolderError(4)
                                        val (remaining, upload) = docs.resumeUpload(r)
                                        length = remaining
                                        sink = upload
                                    }
                                    "pull" -> {
                                        if (!resume) throw FolderError(4)
                                        source = docs.resumeDownload(r)
                                    }
                                    "download" -> source = docs.download(r)
                                    "upload" -> sink = docs.upload(r)
                                    else -> payload = docs.perform(r)
                                }
                                0
                            } catch (_: SecurityException) { 1 }
                            catch (e: FolderError) { e.status }
                            catch (_: IllegalArgumentException) { 3 }
                            catch (_: UnsupportedOperationException) { 4 }
                            catch (_: java.io.IOException) { 2 }
                            if (!current()) break
                            out.writeInt(r.seq)
                            out.writeByte(status)
                            out.writeInt(payload.size)
                            out.write(payload)
                            out.flush()
                            if (status != 0) continue
                            var checked = time
                            fun cancelled(): Boolean {
                                if (!current()) return true
                                val tick = SystemClock.elapsedRealtime()
                                if (tick - checked < 500) return false
                                checked = tick
                                return !docs.live(r)
                            }
                            source?.let {
                                FileStream.send(input, out, listOf(it), Progress(), ::cancelled) { socket.soTimeout = 120000 }
                            }
                            sink?.let {
                                FileStream.receive(input, out, listOf(requireNotNull(length)), it, Progress(), ::cancelled)
                            }
                        }
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                // Fail closed on malformed frames, provider failures or a truncated stream.
            } finally {
                next.cancel()
            }
        }
    }
}
