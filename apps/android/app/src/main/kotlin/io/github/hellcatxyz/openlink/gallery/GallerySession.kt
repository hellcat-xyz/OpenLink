package io.github.hellcatxyz.openlink.gallery

import android.content.ContentResolver
import android.database.ContentObserver
import android.os.CancellationSignal
import io.github.hellcatxyz.openlink.core.protocol.GalleryMessage
import io.github.hellcatxyz.openlink.core.protocol.GalleryWire
import io.github.hellcatxyz.openlink.core.protocol.key16Bytes
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.files.FileTransfers
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.net.Socket
import java.util.concurrent.atomic.AtomicLong
import javax.net.ssl.SSLSocket
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** Runs only for the trusted control session. The socket and provider operations share its lifetime. */
internal class GallerySession(
    private val resolver: ContentResolver,
    private val control: ClientSession,
    private val access: GalleryAccess,
    private val allowed: () -> Boolean,
    private val connect: suspend ((Socket) -> Unit) -> SSLSocket,
    private val files: FileTransfers,
) {
    private class Lease {
        val signal = CancellationSignal()
        private val lock = Any()
        private var socket: Socket? = null
        private var closed = false
        var worker: Job? = null

        fun attach(incoming: Socket) = synchronized(lock) {
            if (closed) incoming.close() else socket = incoming
        }

        fun close() {
            synchronized(lock) {
                closed = true
                runCatching { socket?.close() }
                socket = null
            }
            signal.cancel()
            worker?.cancel()
        }
    }

    private val lock = Any()
    private val catalogLock = Mutex()
    private var lease: Lease? = null

    fun close() {
        synchronized(lock) {
            lease?.close()
            lease = null
        }
    }

    fun start(scope: CoroutineScope, message: GalleryMessage.Open) {
        val token = key16Bytes(message.token) ?: return
        synchronized(lock) {
            if (!allowed() || !access.current().available) return
            lease?.close()
            val next = Lease()
            lease = next
            next.worker = scope.launch(Dispatchers.IO) {
                try {
                    catalogLock.withLock { serve(token, next) }
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: IOException) {
                    // A peer closing a gallery or a lost connection ends only this lease.
                } catch (_: SecurityException) {
                    // Android authorization changed while the operation was running.
                } catch (_: android.os.OperationCanceledException) {
                    // A revoked or replaced lease cancels its provider work.
                } catch (_: IllegalArgumentException) {
                    // Malformed framing closes this lease without reporting peer input.
                } finally {
                    next.close()
                }
            }
        }
    }

    private suspend fun CoroutineScope.serve(token: ByteArray, lease: Lease) {
        val catalog = GalleryCatalog(resolver)
        val revisions = AtomicLong()
        val changed = Channel<Unit>(Channel.CONFLATED)
        val observer = object : ContentObserver(null) {
            override fun onChange(selfChange: Boolean) {
                revisions.incrementAndGet()
                changed.trySend(Unit)
            }
        }
        resolver.registerContentObserver(GalleryCatalog.COLLECTION, true, observer)
        val report = launch {
            for (ignored in changed) {
                delay(250)
                while (changed.tryReceive().isSuccess) { /* coalesce bursts */ }
                control.send(GalleryMessage.Changed()) { allowed() && !lease.signal.isCanceled }
            }
        }
        try {
            connect(lease::attach).use { socket ->
                lease.attach(socket)
                val input = DataInputStream(socket.inputStream)
                val output = DataOutputStream(socket.outputStream)
                output.write(byteArrayOf(79, 76, 71, 49))
                output.write(token)
                output.flush()
                var indexRevision = revisions.get()
                while (!lease.signal.isCanceled) {
                    val payload = GalleryWire.read(input)
                    val scope = access.current()
                    if (!allowed() || !scope.available) return
                    val revision = revisions.get()
                    if (revision != indexRevision) {
                        catalog.invalidateAlbums()
                        indexRevision = revision
                    }
                    val (status, bytes) = try {
                        val request = GalleryWire.decode(payload)
                        val data = when (request) {
                            is GalleryWire.Request.ListMedia -> catalog.list(request, scope, lease.signal)
                            is GalleryWire.Request.Thumbnail -> catalog.thumbnail(request.id, scope, lease.signal)
                            is GalleryWire.Request.Read -> catalog.read(request, scope, lease.signal)
                            is GalleryWire.Request.Download -> {
                                val (originals, next) = catalog.download(request, scope, lease.signal)
                                if (originals.isEmpty()) throw MissingMedia()
                                if (!allowed() || access.current() != scope) throw SecurityException()
                                val transfer = files.sendGallery(originals) {
                                    allowed() && access.current() == scope
                                }.getOrElse { throw GalleryTransferBusy() }
                                buildJsonObject {
                                    put("transfer", transfer)
                                    if (next != null) put("next", next)
                                }.toString().encodeToByteArray()
                            }
                        }
                        0 to data
                    } catch (_: SecurityException) {
                        1 to EMPTY
                    } catch (_: MissingMedia) {
                        2 to EMPTY
                    } catch (_: UnsupportedMedia) {
                        4 to EMPTY
                    } catch (_: GalleryTransferBusy) {
                        5 to EMPTY
                    } catch (_: IllegalArgumentException) {
                        3 to EMPTY
                    } catch (_: java.nio.charset.CharacterCodingException) {
                        3 to EMPTY
                    } catch (_: kotlinx.serialization.SerializationException) {
                        3 to EMPTY
                    } catch (_: IOException) {
                        2 to EMPTY
                    }
                    if (!allowed() || access.current() != scope || lease.signal.isCanceled) return
                    GalleryWire.respond(output, status, bytes)
                }
            }
        } finally {
            report.cancel()
            changed.close()
            resolver.unregisterContentObserver(observer)
        }
    }

    private class GalleryTransferBusy : IOException()

    private companion object {
        val EMPTY = ByteArray(0)
    }
}
