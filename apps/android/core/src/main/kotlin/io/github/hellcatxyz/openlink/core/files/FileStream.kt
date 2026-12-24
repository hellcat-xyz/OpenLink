package io.github.hellcatxyz.openlink.core.files

import io.github.hellcatxyz.openlink.core.protocol.FileCancelReason
import io.github.hellcatxyz.openlink.core.protocol.key16Bytes
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.SocketTimeoutException
import java.security.MessageDigest
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/** Why a file stream failed; [reason] is what `file_cancel` reports. */
public open class FileStreamException(public val reason: FileCancelReason, message: String, cause: Throwable? = null) : IOException(message, cause)

/** Live counters, read by the UI without locks. */
public class Progress {
    public val bytes: AtomicLong = AtomicLong()
    public val filesDone: AtomicInteger = AtomicInteger()
}

/** A file to send: its exact offered size and a way to open it (a content URI on Android). */
public interface StreamSource {
    public val size: Long
    public fun open(): InputStream
}

/**
 * Where received files go. [open] creates a pending destination, [commit] makes a verified file
 * visible under its final name, [discard] deletes an unverified one. Never overwrites.
 */
public interface StreamSink {
    public fun open(index: Int): OutputStream
    public fun commit(index: Int)
    public fun discard(index: Int)
}

/**
 * The binary data connection of a transfer (specification §11.7.3): a 36-byte header, then per
 * file exactly `size` bytes and their SHA-256, then the receiver's confirmation byte `00`.
 *
 * Two threads per transfer: one does file I/O and SHA-256, the caller's thread does TLS, and they
 * share four reusable 1 MiB buffers. Memory stays bounded for any file size, nothing is hashed
 * twice, and a slow side back-pressures the other.
 */
public object FileStream {
    public const val HEADER_LEN: Int = 36
    public const val DIGEST_LEN: Int = 32
    public const val CHUNK: Int = 1 shl 20
    public const val BUFFERS: Int = 4
    private val MAGIC = byteArrayOf('O'.code.toByte(), 'L'.code.toByte(), 'F'.code.toByte(), '1'.code.toByte())

    /** The header the phone writes first. */
    public fun header(transfer: String, token: String): ByteArray {
        val t = requireNotNull(key16Bytes(transfer)) { "transfer" }
        val k = requireNotNull(key16Bytes(token)) { "token" }
        return MAGIC + t + k
    }

    private sealed interface Chunk {
        class Begin(val index: Int) : Chunk
        class Data(val buf: ByteArray, val len: Int) : Chunk
        class End(val digest: ByteArray) : Chunk
        data object Finish : Chunk
    }

    /** Queue wait slice: every blocking queue operation re-checks cancellation and the peer thread. */
    private const val POLL_MS = 200L

    /** Longest wait for a worker thread to exit after it was interrupted. */
    internal const val JOIN_MS: Long = 2_000L

    private fun buffers() = ArrayBlockingQueue<ByteArray>(BUFFERS).apply { repeat(BUFFERS) { add(ByteArray(CHUNK)) } }

    private fun cancelled() = FileStreamException(FileCancelReason.CANCELLED, "cancelled")

    private fun mapIo(e: IOException): IOException = when (e) {
        is FileStreamException -> e
        is SocketTimeoutException -> FileStreamException(FileCancelReason.TIMEOUT, "the transfer stalled", e)
        is EOFException -> FileStreamException(FileCancelReason.FAILED, "the connection ended before the transfer completed", e)
        else -> FileStreamException(FileCancelReason.FAILED, e.message ?: "connection failed", e)
    }

    private fun readFully(input: InputStream, buf: ByteArray, len: Int) {
        var filled = 0
        while (filled < len) {
            val n = input.read(buf, filled, len - filled)
            if (n < 0) throw EOFException()
            filled += n
        }
    }

    private fun worker(name: String, body: () -> Unit): Thread = Thread(body, name).apply {
        // A worker stuck in a non-interruptible provider call must not keep the process alive.
        isDaemon = true
        start()
    }

    /**
     * Throws the terminal state of a transfer: cancellation, a failure recorded by the worker, or
     * a worker that stopped without recording one. The failure is read after the liveness check,
     * so a worker's last write is always visible (thread termination happens-before isAlive).
     */
    private fun ensureLive(isCancelled: () -> Boolean, failure: AtomicReference<IOException?>, peer: Thread) {
        if (isCancelled()) throw cancelled()
        failure.get()?.let { throw it }
        if (!peer.isAlive) {
            failure.get()?.let { throw it }
            throw FileStreamException(FileCancelReason.FAILED, "the file worker stopped unexpectedly")
        }
    }

    /** Interrupts [thread] and waits a bounded time; a stuck worker is abandoned (it is a daemon). */
    private fun stopWorker(thread: Thread) {
        thread.interrupt()
        thread.join(JOIN_MS)
    }

    /** Records the first failure only; later ones are consequences. */
    private fun fail(failure: AtomicReference<IOException?>, e: IOException) {
        failure.compareAndSet(null, e)
    }

    /**
     * Streams [sources] with their digests and waits for the receiver's confirmation. [beforeAck]
     * lets the caller lengthen the socket timeout while the receiver finalizes. Throws
     * [FileStreamException] on any failure; returns only after the receiver confirmed.
     */
    public fun send(
        input: InputStream,
        output: OutputStream,
        sources: List<StreamSource>,
        progress: Progress,
        isCancelled: () -> Boolean,
        beforeAck: () -> Unit = {},
    ) {
        val free = buffers()
        val data = ArrayBlockingQueue<Chunk>(BUFFERS + 2)
        val failure = AtomicReference<IOException?>(null)
        val reader = worker("openlink-file-read") { readSources(sources, free, data, failure, isCancelled) }
        try {
            var left = sources.size
            while (left > 0) {
                if (isCancelled()) throw cancelled()
                failure.get()?.let { throw it }
                val chunk = data.poll(POLL_MS, TimeUnit.MILLISECONDS)
                if (chunk == null) {
                    // Nothing queued: either the reader is slow or it has ended.
                    if (!reader.isAlive && data.isEmpty()) ensureLive(isCancelled, failure, reader)
                    continue
                }
                when (chunk) {
                    is Chunk.Data -> {
                        output.write(chunk.buf, 0, chunk.len)
                        progress.bytes.addAndGet(chunk.len.toLong())
                        free.offer(chunk.buf)
                    }
                    is Chunk.End -> {
                        output.write(chunk.digest)
                        progress.filesDone.incrementAndGet()
                        left--
                    }
                    else -> Unit
                }
            }
            output.flush()
            beforeAck()
            val ack = input.read()
            if (ack != 0) throw FileStreamException(FileCancelReason.FAILED, "the receiver did not confirm the transfer")
        } catch (e: InterruptedException) {
            Thread.currentThread().interrupt()
            throw cancelled()
        } catch (e: IOException) {
            throw mapIo(e)
        } finally {
            stopWorker(reader)
        }
    }

    private fun readSources(
        sources: List<StreamSource>,
        free: ArrayBlockingQueue<ByteArray>,
        data: ArrayBlockingQueue<Chunk>,
        failure: AtomicReference<IOException?>,
        isCancelled: () -> Boolean,
    ) {
        try {
            sources.forEachIndexed { index, source ->
                val digest = MessageDigest.getInstance("SHA-256")
                try {
                    source.open().use { stream ->
                        var remaining = source.size
                        while (remaining > 0) {
                            if (isCancelled()) return
                            val buf = free.take()
                            val want = minOf(remaining, CHUNK.toLong()).toInt()
                            var filled = 0
                            while (filled < want) {
                                val n = stream.read(buf, filled, want - filled)
                                if (n < 0) throw FileStreamException(FileCancelReason.SOURCE_CHANGED, "file $index is shorter than offered")
                                filled += n
                            }
                            digest.update(buf, 0, filled)
                            remaining -= filled
                            data.put(Chunk.Data(buf, filled))
                        }
                        // A source that grew after it was offered is not sent as complete.
                        if (stream.read() >= 0) throw FileStreamException(FileCancelReason.SOURCE_CHANGED, "file $index is longer than offered")
                    }
                } catch (e: FileStreamException) {
                    throw e
                } catch (e: IOException) {
                    throw FileStreamException(FileCancelReason.FAILED, "file $index cannot be read", e)
                } catch (e: SecurityException) {
                    throw FileStreamException(FileCancelReason.FAILED, "file $index is no longer accessible", IOException(e))
                }
                data.put(Chunk.End(digest.digest()))
            }
        } catch (e: InterruptedException) {
            // The sender stopped; it owns the outcome.
        } catch (e: IOException) {
            // Recorded, never queued: a full queue cannot lose it.
            fail(failure, e)
        } catch (e: RuntimeException) {
            fail(failure, FileStreamException(FileCancelReason.FAILED, "a file cannot be read", IOException(e)))
        }
    }

    /**
     * Receives files of [sizes] into [sink], verifying each file's length and SHA-256 before
     * [StreamSink.commit], then writes the confirmation byte. Unverified files are discarded.
     *
     * Completion boundary: a file is delivered once the writer has verified it, found the transfer
     * not cancelled, and [StreamSink.commit] returned. Files committed before a later cancellation
     * or failure stay committed; anything after that point is discarded.
     */
    public fun receive(
        input: InputStream,
        output: OutputStream,
        sizes: List<Long>,
        sink: StreamSink,
        progress: Progress,
        isCancelled: () -> Boolean,
    ) {
        val free = buffers()
        val data = ArrayBlockingQueue<Chunk>(BUFFERS + 2)
        val failure = AtomicReference<IOException?>(null)
        val writer = worker("openlink-file-write") { writeFiles(sizes, sink, free, data, failure, progress, isCancelled) }
        // Never blocks indefinitely: a stopped writer or a cancellation ends the wait.
        fun put(chunk: Chunk) {
            while (!data.offer(chunk, POLL_MS, TimeUnit.MILLISECONDS)) ensureLive(isCancelled, failure, writer)
        }
        var finished = false
        try {
            val digest = ByteArray(DIGEST_LEN)
            sizes.forEachIndexed { index, size ->
                ensureLive(isCancelled, failure, writer)
                put(Chunk.Begin(index))
                var remaining = size
                while (remaining > 0) {
                    ensureLive(isCancelled, failure, writer)
                    val buf = free.poll(POLL_MS, TimeUnit.MILLISECONDS) ?: continue
                    val want = minOf(remaining, CHUNK.toLong()).toInt()
                    readFully(input, buf, want)
                    remaining -= want
                    progress.bytes.addAndGet(want.toLong())
                    put(Chunk.Data(buf, want))
                }
                readFully(input, digest, DIGEST_LEN)
                put(Chunk.End(digest.copyOf()))
            }
            put(Chunk.Finish)
            while (writer.isAlive) {
                if (isCancelled()) throw cancelled()
                writer.join(POLL_MS)
            }
            finished = true
            failure.get()?.let { throw it }
            if (isCancelled()) throw cancelled()
            output.write(0)
            output.flush()
        } catch (e: InterruptedException) {
            Thread.currentThread().interrupt()
            throw cancelled()
        } catch (e: IOException) {
            throw mapIo(e)
        } finally {
            if (!finished) stopWorker(writer)
        }
    }

    private fun writeFiles(
        sizes: List<Long>,
        sink: StreamSink,
        free: ArrayBlockingQueue<ByteArray>,
        data: ArrayBlockingQueue<Chunk>,
        failure: AtomicReference<IOException?>,
        progress: Progress,
        isCancelled: () -> Boolean,
    ) {
        var current = -1
        var out: OutputStream? = null
        var md = MessageDigest.getInstance("SHA-256")
        var written = 0L
        try {
            while (true) {
                val chunk = data.take()
                // Chunks still queued when the transfer is cancelled are discarded, not written.
                if (isCancelled()) throw cancelled()
                when (chunk) {
                    is Chunk.Begin -> {
                        current = chunk.index
                        out = sink.open(chunk.index)
                        md = MessageDigest.getInstance("SHA-256")
                        written = 0
                    }
                    is Chunk.Data -> {
                        val o = out ?: throw FileStreamException(FileCancelReason.FAILED, "no open file")
                        o.write(chunk.buf, 0, chunk.len)
                        md.update(chunk.buf, 0, chunk.len)
                        written += chunk.len
                        free.offer(chunk.buf)
                    }
                    is Chunk.End -> {
                        val o = out ?: throw FileStreamException(FileCancelReason.FAILED, "no open file")
                        o.flush()
                        o.close()
                        out = null
                        val ok = written == sizes[current] && MessageDigest.isEqual(md.digest(), chunk.digest)
                        if (!ok) throw FileStreamException(FileCancelReason.INTEGRITY, "file $current failed the SHA-256 check")
                        if (isCancelled()) throw cancelled()
                        sink.commit(current)
                        progress.filesDone.incrementAndGet()
                        current = -1
                    }
                    Chunk.Finish -> return
                }
            }
        } catch (e: InterruptedException) {
            fail(failure, cancelled())
        } catch (e: FileStreamException) {
            fail(failure, e)
        } catch (e: IOException) {
            val noSpace = e.message?.contains("ENOSPC") == true || e.message?.contains("No space") == true
            fail(
                failure,
                if (noSpace) FileStreamException(FileCancelReason.NO_SPACE, "not enough free space", e)
                else FileStreamException(FileCancelReason.FAILED, "file $current cannot be written", e),
            )
        } catch (e: RuntimeException) {
            // Provider errors (SecurityException, IllegalStateException) end the transfer visibly.
            fail(failure, FileStreamException(FileCancelReason.FAILED, "file $current cannot be written", IOException(e)))
        } finally {
            runCatching { out?.close() }
            if (current >= 0) runCatching { sink.discard(current) }
        }
    }
}

/** Untrusted file names to one safe component; the rules of specification §11.7.1. */
public object FileNames {
    public const val MAX_SAFE_NAME_LEN: Int = 200
    private const val FORBIDDEN = "<>:\"/\\|?*"
    private val RESERVED = setOf("CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$")

    private fun isBidi(c: Int) = c == 0x200E || c == 0x200F || c in 0x202A..0x202E || c in 0x2066..0x2069

    private fun reserved(stem: String): Boolean {
        val upper = stem.trimEnd(' ', '.').uppercase()
        if (upper in RESERVED) return true
        if (upper.length != 4 || !(upper.startsWith("COM") || upper.startsWith("LPT"))) return false
        return upper[3] in '0'..'9' || upper[3] in "\u00B9\u00B2\u00B3"
    }

    private fun splitExtension(name: String): Pair<String, String> {
        val i = name.lastIndexOf('.')
        return if (i > 0 && name.substring(i).encodeToByteArray().size <= 16) name.substring(0, i) to name.substring(i) else name to ""
    }

    private fun cut(text: String, maxBytes: Int): String {
        if (text.encodeToByteArray().size <= maxBytes) return text
        val out = StringBuilder()
        var bytes = 0
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            val s = String(Character.toChars(cp))
            val n = s.encodeToByteArray().size
            if (bytes + n > maxBytes) break
            out.append(s)
            bytes += n
            i += Character.charCount(cp)
        }
        return out.toString()
    }

    public fun sanitize(untrusted: String): String {
        val last = untrusted.split('/', '\\').last()
        val sb = StringBuilder()
        last.codePoints().forEach { cp ->
            val control = Character.isISOControl(cp)
            if (!control && !isBidi(cp) && !(cp < 128 && FORBIDDEN.indexOf(cp.toChar()) >= 0) &&
                Character.getType(cp) != Character.SURROGATE.toInt()
            ) {
                sb.appendCodePoint(cp)
            }
        }
        var clean = sb.toString().trim().trimEnd('.', ' ')
        if (clean.isEmpty() || clean.all { it == '.' }) clean = "file"
        val (stemRaw, ext) = splitExtension(clean)
        var stem = stemRaw
        if (reserved(stem.substringBefore('.'))) stem = "_$stem"
        stem = cut(stem, MAX_SAFE_NAME_LEN - ext.encodeToByteArray().size).trimEnd('.', ' ')
        if (stem.isEmpty()) stem = "file"
        return stem + ext
    }
}
