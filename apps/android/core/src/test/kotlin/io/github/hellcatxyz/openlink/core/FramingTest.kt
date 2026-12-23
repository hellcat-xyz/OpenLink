package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.framing.FrameErrorKind
import io.github.hellcatxyz.openlink.core.framing.FrameException
import io.github.hellcatxyz.openlink.core.framing.FrameReader
import io.github.hellcatxyz.openlink.core.framing.FrameWriter
import io.github.hellcatxyz.openlink.core.protocol.Limits
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows

class FramingTest {
    private fun header(length: Long) = byteArrayOf(
        (length ushr 24).toByte(), (length ushr 16).toByte(), (length ushr 8).toByte(), length.toByte(),
    )

    private fun frame(payload: ByteArray) = header(payload.size.toLong()) + payload

    @Test
    fun `round trip and clean end`() {
        val out = ByteArrayOutputStream()
        FrameWriter(out).apply {
            write("{}".encodeToByteArray())
            write("{\"a\":1}".encodeToByteArray())
        }
        val reader = FrameReader(ByteArrayInputStream(out.toByteArray()))
        assertArrayEquals("{}".encodeToByteArray(), reader.read())
        assertArrayEquals("{\"a\":1}".encodeToByteArray(), reader.read())
        assertNull(reader.read())
    }

    @Test
    fun `first frame limit is 64 KiB and later frames 1 MiB`() {
        val firstTooLarge = FrameReader(ByteArrayInputStream(header(Limits.MAX_FIRST_FRAME_LEN + 1L)))
        assertEquals(FrameErrorKind.TOO_LARGE, assertThrows<FrameException> { firstTooLarge.read() }.kind)

        val big = ByteArray(Limits.MAX_FIRST_FRAME_LEN + 1) { 'a'.code.toByte() }
        val reader = FrameReader(ByteArrayInputStream(frame("{}".encodeToByteArray()) + frame(big)))
        reader.read()
        assertEquals(big.size, reader.read()?.size)

        val laterTooLarge = FrameReader(ByteArrayInputStream(frame("{}".encodeToByteArray()) + header(Limits.MAX_FRAME_LEN + 1L)))
        laterTooLarge.read()
        assertEquals(FrameErrorKind.TOO_LARGE, assertThrows<FrameException> { laterTooLarge.read() }.kind)
    }

    @Test
    fun `length is validated before the payload is allocated or read`() {
        var bytesRead = 0
        val counting = object : InputStream() {
            val data = header(0xFFFF_FFFFL)
            override fun read(): Int = if (bytesRead < data.size) data[bytesRead++].toInt() and 0xFF else error("payload read")
            override fun read(b: ByteArray, off: Int, len: Int): Int {
                if (bytesRead >= data.size) error("payload read")
                val n = minOf(len, data.size - bytesRead)
                System.arraycopy(data, bytesRead, b, off, n)
                bytesRead += n
                return n
            }
        }
        assertEquals(FrameErrorKind.TOO_LARGE, assertThrows<FrameException> { FrameReader(counting).read() }.kind)
        assertEquals(4, bytesRead)
    }

    @Test
    fun `zero length and truncation`() {
        assertEquals(FrameErrorKind.EMPTY, assertThrows<FrameException> { FrameReader(ByteArrayInputStream(header(0))).read() }.kind)
        assertEquals(FrameErrorKind.TRUNCATED, assertThrows<FrameException> { FrameReader(ByteArrayInputStream(byteArrayOf(0, 0))).read() }.kind)
        val partial = header(10) + "{\"a".encodeToByteArray()
        assertEquals(FrameErrorKind.TRUNCATED, assertThrows<FrameException> { FrameReader(ByteArrayInputStream(partial)).read() }.kind)
    }

    @Test
    fun `writer rejects empty and oversized payloads`() {
        val writer = FrameWriter(ByteArrayOutputStream())
        assertThrows<IllegalArgumentException> { writer.write(ByteArray(0)) }
        assertThrows<IllegalArgumentException> { writer.write(ByteArray(Limits.MAX_FRAME_LEN + 1)) }
    }
}
