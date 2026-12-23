package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.framing.FrameReader
import io.github.hellcatxyz.openlink.core.framing.FrameWriter
import io.github.hellcatxyz.openlink.core.protocol.DeviceKind
import io.github.hellcatxyz.openlink.core.protocol.GoodbyeReason
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.core.session.CloseReason
import io.github.hellcatxyz.openlink.core.session.SessionConfig
import io.github.hellcatxyz.openlink.core.session.SessionEvent
import io.github.hellcatxyz.openlink.core.session.SessionState
import io.github.hellcatxyz.openlink.core.session.Timing
import java.io.FilterInputStream
import java.io.FilterOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.Collections
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows

/**
 * Regression tests for M1.1 findings 1d, 1e, 2b and 3a–3e (docs/DEVELOPMENT_STATUS.md): a consumer
 * that stops reading events, sustained inbound traffic, injected failures and write-watchdog races.
 * Every test also checks that no exception escaped to an uncaught-exception handler.
 */
class SessionReliabilityTest {
    private val loopback: InetAddress = InetAddress.getLoopbackAddress()
    private val server = ServerSocket(0, 50, loopback)
    private lateinit var peer: Socket
    private lateinit var peerReader: FrameReader
    private lateinit var peerWriter: FrameWriter

    private val uncaught = Collections.synchronizedList(mutableListOf<Throwable>())
    private var previousHandler: Thread.UncaughtExceptionHandler? = null

    private val hello = Message.Hello("0.1.0", "openlink-test", DeviceKind.PHONE, "test")
    private val timing = Timing(
        helloTimeout = 2.seconds,
        pingInterval = 60.seconds,
        idleTimeout = 5.seconds,
        writeTimeout = 1.seconds,
        closeGrace = 300.milliseconds,
    )

    @BeforeEach
    fun captureUncaught() {
        previousHandler = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { _, e -> uncaught += e }
    }

    @AfterEach
    fun tearDown() {
        if (::peer.isInitialized) peer.close()
        server.close()
        Thread.setDefaultUncaughtExceptionHandler(previousHandler)
        assertTrue(uncaught.isEmpty(), "uncaught exceptions: $uncaught")
    }

    /** A real loopback socket whose streams can inject failures and delays. */
    private class FaultySocket : Socket() {
        @Volatile var failWrites = false

        @Volatile var failReads = false

        @Volatile var failStreams = false

        @Volatile var writeDelayMs = 0L

        override fun getOutputStream(): OutputStream {
            val out = super.getOutputStream()
            return object : FilterOutputStream(out) {
                override fun write(b: Int) = write(byteArrayOf(b.toByte()), 0, 1)

                override fun write(b: ByteArray, off: Int, len: Int) {
                    if (writeDelayMs > 0) {
                        // A write that "completes" late without touching the socket.
                        Thread.sleep(writeDelayMs)
                        return
                    }
                    check(!failWrites) { "injected write failure" }
                    out.write(b, off, len)
                }
            }
        }

        override fun getInputStream(): InputStream {
            if (failStreams) throw IOException("injected stream failure")
            val input = super.getInputStream()
            return object : FilterInputStream(input) {
                override fun read(b: ByteArray, off: Int, len: Int): Int {
                    val n = input.read(b, off, len)
                    check(!failReads) { "injected read failure" }
                    return n
                }
            }
        }
    }

    private fun connectFaulty(): FaultySocket = FaultySocket().apply { connect(InetSocketAddress(loopback, server.localPort)) }

    private fun start(timing: Timing = this.timing, socket: Socket = connectFaulty()): ClientSession {
        peer = server.accept().apply { soTimeout = 5_000 }
        peerReader = FrameReader(peer.getInputStream())
        peerWriter = FrameWriter(peer.getOutputStream())
        return ClientSession.start(socket, SessionConfig(hello, timing))
    }

    private fun recv(): JsonObject? = peerReader.read()?.let { Json.parseToJsonElement(it.decodeToString()).jsonObject }

    private fun expect(type: String): JsonObject {
        val message = recv() ?: error("stream ended, expected $type")
        assertEquals(type, message["type"]?.jsonPrimitive?.content, "unexpected $message")
        return message
    }

    private fun send(json: String) = peerWriter.write(json.encodeToByteArray())

    private fun establish(session: ClientSession) {
        expect("hello")
        send("""{"type":"hello","id":1,"body":{"protocol":1,"app_version":"0.1.0","device_name":"openlink-cli","device_kind":"desktop","platform":"test","capabilities":[]}}""")
        val state = runBlocking { withTimeout(2.seconds) { session.state.first { it !is SessionState.AwaitingHello } } }
        assertTrue(state is SessionState.Established, "got $state")
    }

    private fun sendErrors(firstId: Int, count: Int) = repeat(count) { i ->
        send("""{"type":"error","id":${firstId + i},"reply_to":1,"body":{"code":"internal"}}""")
    }

    private fun awaitClosed(session: ClientSession, limit: Duration = 3.seconds): CloseReason =
        runBlocking { withTimeout(limit) { session.awaitClosed() } }

    /** After the session ended: terminal state, closed socket and closed event channel. */
    private fun assertReleased(session: ClientSession, socket: Socket, reason: CloseReason) {
        assertEquals(SessionState.Closed(reason), session.state.value)
        assertTrue(socket.isClosed, "socket left open")
        while (session.events.tryReceive().isSuccess) {
            // Drain informational events.
        }
        assertEventsClosed(session)
    }

    private fun assertEventsClosed(session: ClientSession) {
        val last = runBlocking { withTimeout(1.seconds) { session.events.receiveCatching() } }
        assertTrue(last.isClosed, "event channel left open: $last")
    }

    @Test
    fun `full event channel does not stall the session`() {
        val socket = connectFaulty()
        val session = start(socket = socket)
        establish(session)
        val errors = 3 * ClientSession.EVENT_CAPACITY
        sendErrors(2, errors)
        // The actor still runs: a ping sent after all the errors is answered.
        send("""{"type":"ping","id":${2 + errors}}""")
        assertEquals("${2 + errors}", expect("pong")["reply_to"]!!.jsonPrimitive.content)

        val started = TimeSource.Monotonic.markNow()
        val closer = thread { assertEquals("shutdown", expect("goodbye")["body"]!!.jsonObject["reason"]!!.jsonPrimitive.content) }
        val reason = runBlocking { withTimeout(2.seconds) { session.close() } }
        closer.join()
        assertEquals(CloseReason.LocalShutdown, reason)
        assertTrue(started.elapsedNow() < 1.seconds, "close took ${started.elapsedNow()}")
        assertEquals(SessionState.Closed(reason), session.state.value)
        assertTrue(socket.isClosed)

        // Exactly one channel's worth of events was kept; the rest were dropped.
        var kept = 0
        while (true) {
            val event = session.events.tryReceive().getOrNull() ?: break
            assertTrue(event is SessionEvent.PeerError, "got $event")
            kept++
        }
        assertEquals(ClientSession.EVENT_CAPACITY, kept)
        assertEventsClosed(session)
    }

    @Test
    fun `closed state is published while the event channel is full`() {
        val socket = connectFaulty()
        val session = start(socket = socket)
        establish(session)
        sendErrors(2, 2 * ClientSession.EVENT_CAPACITY)
        send("""{"type":"goodbye","id":1000,"body":{"reason":"shutdown"}}""")
        val reason = awaitClosed(session)
        assertEquals(CloseReason.PeerGoodbye(GoodbyeReason.SHUTDOWN), reason)
        assertEquals(SessionState.Closed(reason), session.state.value)
        assertTrue(socket.isClosed)
        assertNull(recv(), "the session should have closed its socket")
    }

    /** Peer side of a sustained-traffic test: floods pings and collects every non-pong message. */
    private inner class Flood : AutoCloseable {
        @Volatile private var stopped = false
        val received = LinkedBlockingQueue<Pair<Long, JsonObject>>()
        val clock = TimeSource.Monotonic.markNow()
        var sent = 0L
            private set

        private val writerThread = thread(name = "flood-writer") {
            val out = peer.getOutputStream()
            var id = 2L
            try {
                while (!stopped) {
                    val batch = java.io.ByteArrayOutputStream()
                    repeat(256) {
                        val payload = """{"type":"ping","id":${id++}}""".encodeToByteArray()
                        val n = payload.size
                        batch.write(byteArrayOf((n ushr 24).toByte(), (n ushr 16).toByte(), (n ushr 8).toByte(), n.toByte()))
                        batch.write(payload)
                    }
                    out.write(batch.toByteArray())
                    sent += 256
                }
            } catch (e: IOException) {
                // The session closed the connection.
            }
        }

        private val readerThread = thread(name = "flood-reader") {
            try {
                while (true) {
                    val message = recv() ?: break
                    if (message["type"]?.jsonPrimitive?.content != "pong") received += clock.elapsedNow().inWholeMilliseconds to message
                }
            } catch (e: IOException) {
                // Closed.
            }
        }

        fun next(): Pair<Long, JsonObject> = received.poll(5, TimeUnit.SECONDS) ?: error("no message from the session in time")

        override fun close() {
            stopped = true
            writerThread.join(5_000)
            peer.close()
            readerThread.join(5_000)
        }
    }

    @Test
    fun `heartbeat, idle deadline and close under sustained inbound traffic`() {
        val session = start(timing.copy(pingInterval = 100.milliseconds, idleTimeout = 400.milliseconds))
        establish(session)
        Flood().use { flood ->
            // Three idle timeouts' worth of traffic: heartbeats keep coming, the session stays open.
            val heartbeats = mutableListOf<Long>()
            while (flood.clock.elapsedNow() < 1200.milliseconds) {
                val (at, message) = flood.next()
                assertEquals("ping", message["type"]!!.jsonPrimitive.content, "unexpected $message")
                heartbeats += at
            }
            assertTrue(heartbeats.size >= 6, "heartbeats at $heartbeats ms")
            assertTrue(heartbeats.first() < 400, "first heartbeat at ${heartbeats.first()} ms")
            assertTrue(session.state.value is SessionState.Established)

            val started = TimeSource.Monotonic.markNow()
            val reason = runBlocking { withTimeout(3.seconds) { session.close() } }
            assertEquals(CloseReason.LocalShutdown, reason)
            assertTrue(started.elapsedNow() < 1.seconds, "close took ${started.elapsedNow()}")
            val (_, goodbye) = flood.next()
            assertEquals("goodbye", goodbye["type"]!!.jsonPrimitive.content)
            assertTrue(flood.sent > 1000, "only ${flood.sent} pings were sent; the traffic was not sustained")
        }
    }

    @Test
    fun `unexpected exception while writing closes everything`() {
        val socket = connectFaulty()
        val session = start(socket = socket)
        establish(session)
        socket.failWrites = true
        runBlocking { session.ping() }
        val reason = awaitClosed(session)
        assertEquals(CloseReason.Internal(IllegalStateException::class.java.name), reason)
        assertReleased(session, socket, reason)
        assertNull(recv())
    }

    @Test
    fun `unexpected exception while reading closes everything`() {
        val socket = connectFaulty()
        val session = start(socket = socket)
        establish(session)
        socket.failReads = true
        send("""{"type":"ping","id":2}""")
        val started = TimeSource.Monotonic.markNow()
        val reason = awaitClosed(session)
        assertEquals(CloseReason.Io(IllegalStateException::class.java.name), reason)
        // Well before the 5 s idle timeout: the actor learned about the failed reader.
        assertTrue(started.elapsedNow() < 2.seconds, "closed after ${started.elapsedNow()}")
        assertReleased(session, socket, reason)
    }

    @Test
    fun `write completing after its limit is a write timeout`() {
        val socket = connectFaulty()
        val session = start(timing.copy(writeTimeout = 200.milliseconds), socket)
        establish(session)
        socket.writeDelayMs = 600
        runBlocking { session.ping() }
        val reason = awaitClosed(session)
        assertEquals(CloseReason.WriteTimeout, reason)
        assertReleased(session, socket, reason)
    }

    @Test
    fun `writes within their limit are not affected by the watchdog`() {
        val session = start(timing.copy(writeTimeout = 100.milliseconds))
        establish(session)
        repeat(200) { round ->
            runBlocking { session.ping() }
            val ping = expect("ping")
            send("""{"type":"pong","id":${round + 2},"reply_to":${ping["id"]}}""")
        }
        assertTrue(session.state.value is SessionState.Established, "got ${session.state.value}")
    }

    @Test
    fun `cancelling the caller of close does not cancel the close`() {
        val socket = connectFaulty()
        val session = start(socket = socket)
        establish(session)
        val closer = thread { expect("goodbye") }
        runBlocking { assertNull(withTimeoutOrNull(1.milliseconds) { session.close() }) }
        closer.join()
        assertEquals(CloseReason.LocalShutdown, awaitClosed(session))
        assertTrue(socket.isClosed)
    }

    @Test
    fun `start closes the socket when the session cannot be created`() {
        val socket = connectFaulty().apply { failStreams = true }
        peer = server.accept()
        assertThrows<IOException> { ClientSession.start(socket, SessionConfig(hello, timing)) }
        assertTrue(socket.isClosed)
    }

    @Test
    fun `ending sessions repeatedly leaks no exceptions`() {
        // Exercises the race between finish() closing the inbox and the timer delivering a tick.
        repeat(20) {
            val session = start(timing.copy(helloTimeout = 20.milliseconds, closeGrace = 1.milliseconds))
            assertEquals(CloseReason.HelloTimeout, awaitClosed(session))
            peer.close()
        }
    }
}
