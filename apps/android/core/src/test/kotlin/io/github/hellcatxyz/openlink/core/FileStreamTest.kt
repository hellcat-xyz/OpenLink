package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.files.FileNames
import io.github.hellcatxyz.openlink.core.files.FileStream
import io.github.hellcatxyz.openlink.core.files.FileStreamException
import io.github.hellcatxyz.openlink.core.files.Progress
import io.github.hellcatxyz.openlink.core.files.StreamSink
import io.github.hellcatxyz.openlink.core.files.StreamSource
import io.github.hellcatxyz.openlink.core.protocol.FileCancelReason
import io.github.hellcatxyz.openlink.core.protocol.isKey16
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.io.PipedInputStream
import java.io.PipedOutputStream
import java.security.MessageDigest
import java.time.Duration
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTimeoutPreemptively
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/** The file stream (specification §11.7.3) over in-memory pipes. All data is synthetic. */
class FileStreamTest {
    private fun pattern(len: Int, seed: Int) = ByteArray(len) { ((it * 31 + seed) and 0xff).toByte() }

    private fun source(bytes: ByteArray) = object : StreamSource {
        override val size = bytes.size.toLong()
        override fun open(): InputStream = ByteArrayInputStream(bytes)
    }

    /** Collects committed files; discarded ones disappear. */
    private class MemorySink(n: Int) : StreamSink {
        val open = arrayOfNulls<ByteArrayOutputStream>(n)
        val committed = arrayOfNulls<ByteArray>(n)
        var discarded = 0
        override fun open(index: Int): OutputStream = ByteArrayOutputStream().also { open[index] = it }
        override fun commit(index: Int) {
            committed[index] = open[index]!!.toByteArray()
        }
        override fun discard(index: Int) {
            open[index] = null
            discarded++
        }
    }

    /** Runs sender and receiver over two pipes, each on its own thread. */
    private fun run(files: List<ByteArray>, receiverSizes: List<Long> = files.map { it.size.toLong() }): Pair<Throwable?, Pair<Throwable?, MemorySink>> {
        val toReceiver = PipedInputStream(256 * 1024)
        val senderOut = PipedOutputStream(toReceiver)
        val toSender = PipedInputStream(1024)
        val receiverOut = PipedOutputStream(toSender)
        val sink = MemorySink(files.size)
        var sendError: Throwable? = null
        var receiveError: Throwable? = null
        val sender = Thread {
            sendError = runCatching { FileStream.send(toSender, senderOut, files.map(::source), Progress(), { false }) }.exceptionOrNull()
            senderOut.close()
        }
        val receiver = Thread {
            receiveError = runCatching { FileStream.receive(toReceiver, receiverOut, receiverSizes, sink, Progress(), { false }) }.exceptionOrNull()
            receiverOut.close()
        }
        sender.start(); receiver.start(); sender.join(); receiver.join()
        return sendError to (receiveError to sink)
    }

    @Test
    fun `multiple files including empty and large arrive identical`() {
        val files = listOf(pattern(3 * 1024 * 1024 + 7, 1), ByteArray(0), pattern(10, 2))
        val (sent, received) = run(files)
        assertEquals(null, sent)
        assertEquals(null, received.first)
        files.forEachIndexed { i, f -> assertArrayEquals(f, received.second.committed[i]) }
    }

    @Test
    fun `digest mismatch is rejected and discarded`() {
        val data = pattern(1000, 3)
        val stream = data + ByteArray(32)
        val sink = MemorySink(1)
        val ack = ByteArrayOutputStream()
        val e = assertThrows(FileStreamException::class.java) {
            FileStream.receive(ByteArrayInputStream(stream), ack, listOf(1000L), sink, Progress(), { false })
        }
        assertEquals(FileCancelReason.INTEGRITY, e.reason)
        assertEquals(null, sink.committed[0])
        assertEquals(1, sink.discarded)
        assertEquals(0, ack.size(), "no confirmation after a failure")
    }

    @Test
    fun `truncated stream fails and discards`() {
        val sink = MemorySink(1)
        assertThrows(FileStreamException::class.java) {
            FileStream.receive(ByteArrayInputStream(pattern(500, 1)), ByteArrayOutputStream(), listOf(1000L), sink, Progress(), { false })
        }
        assertEquals(null, sink.committed[0])
        // Whatever was opened before the failure is discarded.
        assertEquals(null, sink.open[0])
    }

    @Test
    fun `source shorter or longer than offered is a source change`() {
        val short = object : StreamSource {
            override val size = 100L
            override fun open(): InputStream = ByteArrayInputStream(pattern(50, 1))
        }
        val long = object : StreamSource {
            override val size = 100L
            override fun open(): InputStream = ByteArrayInputStream(pattern(150, 1))
        }
        for (s in listOf(short, long)) {
            val e = assertThrows(FileStreamException::class.java) {
                FileStream.send(ByteArrayInputStream(byteArrayOf(0)), ByteArrayOutputStream(), listOf(s), Progress(), { false })
            }
            assertEquals(FileCancelReason.SOURCE_CHANGED, e.reason)
        }
    }

    @Test
    fun `missing confirmation is a failure and cancellation stops sending`() {
        val e = assertThrows(FileStreamException::class.java) {
            FileStream.send(ByteArrayInputStream(ByteArray(0)), ByteArrayOutputStream(), listOf(source(pattern(10, 1))), Progress(), { false })
        }
        assertEquals(FileCancelReason.FAILED, e.reason)
        val cancelled = AtomicBoolean(true)
        val c = assertThrows(FileStreamException::class.java) {
            FileStream.send(ByteArrayInputStream(byteArrayOf(0)), ByteArrayOutputStream(), listOf(source(pattern(5_000_000, 1))), Progress(), { cancelled.get() })
        }
        assertEquals(FileCancelReason.CANCELLED, c.reason)
    }

    @Test
    fun `shared stream fixture is received and confirmed`() {
        val root = File(System.getProperty("openlink.fixtures") ?: error("openlink.fixtures not set"))
        val fixture = Json.parseToJsonElement(root.resolve("files/stream_three_files.json").readText()).jsonObject
        fun hex(s: String) = ByteArray(s.length / 2) { s.substring(it * 2, it * 2 + 2).toInt(16).toByte() }
        val t = fixture["transfer"]!!.jsonPrimitive.content
        val k = fixture["token"]!!.jsonPrimitive.content
        assertTrue(isKey16(t) && isKey16(k))
        assertArrayEquals(hex(fixture["header_hex"]!!.jsonPrimitive.content), FileStream.header(t, k))
        val files = fixture["files_hex"]!!.jsonArray.map { hex(it.jsonPrimitive.content) }
        val sink = MemorySink(files.size)
        val ack = ByteArrayOutputStream()
        FileStream.receive(ByteArrayInputStream(hex(fixture["stream_hex"]!!.jsonPrimitive.content)), ack, files.map { it.size.toLong() }, sink, Progress(), { false })
        assertArrayEquals(hex(fixture["ack_hex"]!!.jsonPrimitive.content), ack.toByteArray())
        files.forEachIndexed { i, f -> assertArrayEquals(f, sink.committed[i]) }
        // The sender side produces exactly the fixture's stream.
        val out = ByteArrayOutputStream()
        FileStream.send(ByteArrayInputStream(byteArrayOf(0)), out, files.map(::source), Progress(), { false })
        assertArrayEquals(hex(fixture["stream_hex"]!!.jsonPrimitive.content), out.toByteArray())
        assertArrayEquals(MessageDigest.getInstance("SHA-256").digest(files[0]), out.toByteArray().copyOfRange(files[0].size, files[0].size + 32))
    }

    private fun liveWorkers() = Thread.getAllStackTraces().keys.filter { it.isAlive && it.name.startsWith("openlink-file-") }

    private fun <T> within(seconds: Long, body: () -> T): T =
        assertTimeoutPreemptively(Duration.ofSeconds(seconds), org.junit.jupiter.api.function.ThrowingSupplier { body() })

    /** Begin/End for empty files need no buffers, so they can saturate the chunk queue. */
    private fun emptyFilesStream(n: Int): ByteArray {
        val digest = MessageDigest.getInstance("SHA-256").digest(ByteArray(0))
        return ByteArray(0).let { var s = it; repeat(n) { s += digest }; s }
    }

    @Test
    fun `storage failure with a saturated queue ends the receive`() {
        val sink = object : StreamSink {
            override fun open(index: Int): OutputStream = throw IOException("storage unavailable")
            override fun commit(index: Int) = error("must not commit")
            override fun discard(index: Int) = Unit
        }
        val ack = ByteArrayOutputStream()
        val e = within(10) {
            assertThrows(FileStreamException::class.java) {
                FileStream.receive(ByteArrayInputStream(emptyFilesStream(200)), ack, List(200) { 0L }, sink, Progress(), { false })
            }
        }
        assertEquals(FileCancelReason.FAILED, e.reason)
        assertEquals(0, ack.size())
        assertTrue(liveWorkers().isEmpty())
    }

    @Test
    fun `reader failure behind a full queue is reported, not lost`() {
        val failing = object : StreamSource {
            override val size = 10L
            override fun open(): InputStream = throw IOException("provider gone")
        }
        // A slow connection keeps the queue full when the reader fails.
        val slow = object : OutputStream() {
            override fun write(b: Int) = Thread.sleep(20)
            override fun write(b: ByteArray, off: Int, len: Int) = Thread.sleep(20)
        }
        val sources = List(30) { source(ByteArray(0)) } + failing
        val e = within(10) {
            assertThrows(FileStreamException::class.java) {
                FileStream.send(ByteArrayInputStream(byteArrayOf(0)), slow, sources, Progress(), { false })
            }
        }
        assertEquals(FileCancelReason.FAILED, e.reason)
        assertTrue(liveWorkers().isEmpty())
    }

    @Test
    fun `cancellation after a commit keeps that file and discards the rest`() {
        val cancelled = AtomicBoolean(false)
        val files = listOf(pattern(1000, 1), pattern(2000, 2), pattern(3000, 3))
        val sha = MessageDigest.getInstance("SHA-256")
        val stream = files.fold(ByteArray(0)) { acc, f -> acc + f + sha.digest(f) }
        val sink = object : StreamSink {
            val inner = MemorySink(3)
            override fun open(index: Int) = inner.open(index)
            override fun commit(index: Int) {
                inner.commit(index)
                // Cancellation arrives right after file 0 was delivered.
                cancelled.set(true)
            }
            override fun discard(index: Int) = inner.discard(index)
        }
        val ack = ByteArrayOutputStream()
        val e = within(10) {
            assertThrows(FileStreamException::class.java) {
                FileStream.receive(ByteArrayInputStream(stream), ack, files.map { it.size.toLong() }, sink, Progress(), { cancelled.get() })
            }
        }
        assertEquals(FileCancelReason.CANCELLED, e.reason)
        assertArrayEquals(files[0], sink.inner.committed[0])
        assertEquals(null, sink.inner.committed[1])
        assertEquals(null, sink.inner.committed[2])
        assertEquals(0, ack.size(), "no confirmation after cancellation")
        assertTrue(liveWorkers().isEmpty())
    }

    @Test
    fun `cancellation during a blocked receive ends promptly and stops the writer`() {
        val cancelled = AtomicBoolean(false)
        // The writer blocks in storage until interrupted, so the queue fills behind it.
        val sink = object : StreamSink {
            override fun open(index: Int): OutputStream = object : OutputStream() {
                override fun write(b: Int) = Thread.sleep(60_000)
                override fun write(b: ByteArray, off: Int, len: Int) = Thread.sleep(60_000)
            }
            override fun commit(index: Int) = error("must not commit")
            override fun discard(index: Int) = Unit
        }
        val size = 16L * FileStream.CHUNK
        val input = ByteArrayInputStream(pattern(size.toInt(), 1))
        val canceller = Thread { Thread.sleep(300); cancelled.set(true) }.apply { start() }
        val e = within(10) {
            assertThrows(FileStreamException::class.java) {
                FileStream.receive(input, ByteArrayOutputStream(), listOf(size), sink, Progress(), { cancelled.get() })
            }
        }
        canceller.join()
        assertEquals(FileCancelReason.CANCELLED, e.reason)
        assertTrue(liveWorkers().isEmpty())
    }

    @Test
    fun `many small and empty files stream without stalling`() {
        val files = List(150) { if (it % 3 == 0) ByteArray(0) else pattern(it * 7, it) }
        val (sent, received) = within(30) { run(files) }
        assertEquals(null, sent)
        assertEquals(null, received.first)
        files.forEachIndexed { i, f -> assertArrayEquals(f, received.second.committed[i]) }
        assertTrue(liveWorkers().isEmpty())
    }

    @Test
    fun `names are reduced to one safe component`() {
        assertEquals("evil.dll", FileNames.sanitize("../../Windows/System32/evil.dll"))
        assertEquals("boot.ini", FileNames.sanitize("..\\..\\boot.ini"))
        assertEquals("file", FileNames.sanitize(".."))
        assertEquals("_CON", FileNames.sanitize("CON"))
        assertEquals("_con.txt", FileNames.sanitize("con.txt"))
        assertEquals("report.txthidden", FileNames.sanitize("report.txt:hidden"))
        assertEquals("photogpj.exe", FileNames.sanitize("photo\u202Egpj.exe"))
        assertEquals("Grüße 日本語 🎉.pdf", FileNames.sanitize("Grüße 日本語 🎉.pdf"))
        val long = FileNames.sanitize("é".repeat(300) + ".bin")
        assertTrue(long.encodeToByteArray().size <= FileNames.MAX_SAFE_NAME_LEN && long.endsWith(".bin"))
        assertFalse(FileNames.sanitize("name. . .").endsWith("."))
    }
}
