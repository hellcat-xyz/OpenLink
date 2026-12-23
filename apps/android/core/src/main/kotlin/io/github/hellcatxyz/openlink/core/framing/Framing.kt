package io.github.hellcatxyz.openlink.core.framing

import io.github.hellcatxyz.openlink.core.protocol.ErrorCode
import io.github.hellcatxyz.openlink.core.protocol.Limits
import java.io.BufferedOutputStream
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

/** Why a frame could not be read (specification §3). */
public enum class FrameErrorKind(public val peerCode: ErrorCode?) {
    /** Declared length 0. */
    EMPTY(ErrorCode.MALFORMED_FRAME),

    /** Declared length above the applicable limit; detected before reading the payload. */
    TOO_LARGE(ErrorCode.FRAME_TOO_LARGE),

    /** The stream ended inside a length prefix or payload. */
    TRUNCATED(null),
}

/** A framing failure caused by the peer's input. */
public class FrameException(public val kind: FrameErrorKind) : IOException(kind.name)

/**
 * Reads `u32` big-endian length-prefixed frames. The first frame is limited to 64 KiB, later
 * frames to 1 MiB; lengths are validated before the payload buffer is allocated.
 */
public class FrameReader(private val input: InputStream) {
    private var firstFrame = true

    /** The next payload, or `null` at a clean end of stream between frames. */
    @Throws(IOException::class)
    public fun read(): ByteArray? {
        val b0 = input.read()
        if (b0 < 0) return null
        val rest = ByteArray(3)
        readFully(rest)
        val length = (b0.toLong() shl 24) or
            ((rest[0].toLong() and 0xFF) shl 16) or
            ((rest[1].toLong() and 0xFF) shl 8) or
            (rest[2].toLong() and 0xFF)
        if (length == 0L) throw FrameException(FrameErrorKind.EMPTY)
        val limit = if (firstFrame) Limits.MAX_FIRST_FRAME_LEN else Limits.MAX_FRAME_LEN
        if (length > limit) throw FrameException(FrameErrorKind.TOO_LARGE)
        val payload = ByteArray(length.toInt())
        readFully(payload)
        firstFrame = false
        return payload
    }

    private fun readFully(buffer: ByteArray) {
        var offset = 0
        while (offset < buffer.size) {
            val n = try {
                input.read(buffer, offset, buffer.size - offset)
            } catch (e: EOFException) {
                -1
            }
            if (n < 0) throw FrameException(FrameErrorKind.TRUNCATED)
            offset += n
        }
    }
}

/** Writes length-prefixed frames; each frame is flushed as one write. */
public class FrameWriter(output: OutputStream) {
    private val output = BufferedOutputStream(output, 8192)

    @Throws(IOException::class)
    public fun write(payload: ByteArray) {
        require(payload.isNotEmpty() && payload.size <= Limits.MAX_FRAME_LEN) { "payload size ${payload.size}" }
        val n = payload.size
        output.write(byteArrayOf((n ushr 24).toByte(), (n ushr 16).toByte(), (n ushr 8).toByte(), n.toByte()))
        output.write(payload)
        output.flush()
    }
}
