package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.framing.FrameReader
import io.github.hellcatxyz.openlink.core.framing.FrameWriter
import io.github.hellcatxyz.openlink.core.protocol.DeviceKind
import io.github.hellcatxyz.openlink.core.protocol.ErrorCode
import io.github.hellcatxyz.openlink.core.protocol.GoodbyeReason
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.core.session.CloseReason
import io.github.hellcatxyz.openlink.core.session.SessionConfig
import io.github.hellcatxyz.openlink.core.session.SessionEvent
import io.github.hellcatxyz.openlink.core.session.SessionState
import io.github.hellcatxyz.openlink.core.session.Timing
import io.github.hellcatxyz.openlink.core.transport.LoopbackTransport
import io.github.hellcatxyz.openlink.core.transport.NotLoopbackException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows

/** Client session tests against a hand-driven loopback server, with shortened timings. */
class SessionTest {
    private val loopback: InetAddress = InetAddress.getLoopbackAddress()
    private val server = ServerSocket(0, 50, loopback)
    private lateinit var peer: Socket
    private lateinit var peerReader: FrameReader
    private lateinit var peerWriter: FrameWriter

    private val hello = Message.Hello("0.1.0", "openlink-test", DeviceKind.PHONE, "test")
    private val fast = Timing(
        helloTimeout = 400.milliseconds,
        pingInterval = 200.milliseconds,
        idleTimeout = 2.seconds,
        writeTimeout = 400.milliseconds,
        closeGrace = 300.milliseconds,
    )

    @AfterEach
    fun tearDown() {
        if (::peer.isInitialized) peer.close()
        server.close()
    }

    private fun start(timing: Timing = fast, socket: Socket? = null): ClientSession = runBlocking {
        val s = socket ?: LoopbackTransport.connect(loopback, server.localPort)
        peer = server.accept().apply { soTimeout = 5_000 }
        peerReader = FrameReader(peer.getInputStream())
        peerWriter = FrameWriter(peer.getOutputStream())
        ClientSession.start(s, SessionConfig(hello, timing))
    }

    private fun recv(): JsonObject? = peerReader.read()?.let { Json.parseToJsonElement(it.decodeToString()).jsonObject }

    private fun expect(type: String): JsonObject {
        val message = recv() ?: error("stream ended, expected $type")
        assertEquals(type, message["type"]?.jsonPrimitive?.content, "unexpected $message")
        return message
    }

    private fun send(json: String) = peerWriter.write(json.encodeToByteArray())

    private fun sendHello() =
        send("""{"type":"hello","id":1,"body":{"protocol":1,"app_version":"0.1.0","device_name":"openlink-cli","device_kind":"desktop","platform":"test","capabilities":[]}}""")

    private fun JsonObject.body(key: String) = this["body"]!!.jsonObject[key]!!.jsonPrimitive.content

    private fun establish(session: ClientSession) {
        val ours = expect("hello")
        assertEquals("1", ours["id"]!!.jsonPrimitive.content)
        assertEquals("openlink-test", ours.body("device_name"))
        sendHello()
        val state = runBlocking { withTimeout(2.seconds) { session.state.first { it !is SessionState.AwaitingHello } } }
        assertTrue(state is SessionState.Established, "got $state")
    }

    private fun closed(session: ClientSession): CloseReason = runBlocking { withTimeout(5.seconds) { session.awaitClosed() } }

    @Test
    fun `hello exchange and periodic pings with rtt`() {
        val session = start()
        establish(session)
        repeat(2) { round ->
            val ping = expect("ping")
            send("""{"type":"pong","id":${round + 2},"reply_to":${ping["id"]}}""")
            val event = runBlocking { withTimeout(2.seconds) { session.events.receive() } }
            assertTrue(event is SessionEvent.PongReceived, "got $event")
        }
    }

    @Test
    fun `answers pings and reports unknown types`() {
        val session = start(fast.copy(pingInterval = 60.seconds))
        establish(session)
        send("""{"type":"ping","id":2}""")
        assertEquals("2", expect("pong")["reply_to"]!!.jsonPrimitive.content)
        send("""{"type":"teleport","id":3}""")
        val error = expect("error")
        assertEquals("unsupported_message", error.body("code"))
        assertEquals("3", error["reply_to"]!!.jsonPrimitive.content)
        // Still established.
        send("""{"type":"ping","id":4}""")
        expect("pong")
    }

    @Test
    fun `hello timeout`() {
        val session = start()
        expect("hello")
        assertEquals("protocol_error", expect("goodbye").body("reason"))
        assertEquals(CloseReason.HelloTimeout, closed(session))
    }

    @Test
    fun `dribbled hello does not extend the hello deadline`() {
        val session = start()
        expect("hello")
        val payload = """{"type":"hello","id":1,"body":{"protocol":1,"app_version":"0.1.0","device_name":"openlink-cli","device_kind":"desktop","platform":"test","capabilities":[]}}""".encodeToByteArray()
        val frame = byteArrayOf(0, 0, 0, payload.size.toByte()) + payload
        val started = TimeSource.Monotonic.markNow()
        runBlocking {
            val dribble = launch(Dispatchers.IO) {
                for (b in frame) {
                    Thread.sleep(20)
                    runCatching { peer.getOutputStream().write(byteArrayOf(b)) }.onFailure { return@launch }
                }
            }
            assertEquals(CloseReason.HelloTimeout, withTimeout(5.seconds) { session.awaitClosed() })
            dribble.cancel()
        }
        assertTrue(started.elapsedNow() < 1.seconds, "closed after ${started.elapsedNow()}")
    }

    @Test
    fun `idle timeout`() {
        val session = start(fast.copy(idleTimeout = 500.milliseconds, pingInterval = 60.seconds))
        establish(session)
        assertEquals("idle_timeout", expect("goodbye").body("reason"))
        assertEquals(CloseReason.IdleTimeout, closed(session))
    }

    @Test
    fun `local close sends goodbye`() {
        val session = start(fast.copy(pingInterval = 60.seconds))
        establish(session)
        val reason = runBlocking {
            val closing = launch(Dispatchers.IO) {
                assertEquals("shutdown", expect("goodbye").body("reason"))
                assertNull(recv())
                peer.close()
            }
            val reason = withTimeout(2.seconds) { session.close() }
            closing.join()
            reason
        }
        assertEquals(CloseReason.LocalShutdown, reason)
    }

    @Test
    fun `peer goodbye closes without reply`() {
        val session = start(fast.copy(pingInterval = 60.seconds))
        establish(session)
        send("""{"type":"goodbye","id":2,"body":{"reason":"idle_timeout"}}""")
        assertEquals(CloseReason.PeerGoodbye(GoodbyeReason.IDLE_TIMEOUT), closed(session))
        assertNull(recv())
    }

    @Test
    fun `oversized frame is reported and closes`() {
        val session = start(fast.copy(pingInterval = 60.seconds))
        establish(session)
        peer.getOutputStream().write(byteArrayOf(0x00, 0x10, 0x00, 0x01))
        assertEquals("frame_too_large", expect("error").body("code"))
        assertEquals("protocol_error", expect("goodbye").body("reason"))
        assertEquals(CloseReason.ProtocolError(ErrorCode.FRAME_TOO_LARGE), closed(session))
    }

    @Test
    fun `version mismatch`() {
        val session = start()
        expect("hello")
        send("""{"type":"hello","id":1,"body":{"protocol":2}}""")
        assertEquals("unsupported_version", expect("error").body("code"))
        assertEquals("unsupported_version", expect("goodbye").body("reason"))
        assertEquals(CloseReason.UnsupportedVersion, closed(session))
    }

    @Test
    fun `write timeout when the peer stops reading`() {
        val client = Socket().apply {
            sendBufferSize = 1024
            connect(InetSocketAddress(loopback, server.localPort))
        }
        val session = start(fast.copy(pingInterval = 60.seconds, idleTimeout = 30.seconds), client)
        establish(session)
        // The peer never reads again; keep requesting pings until the writes block.
        val reason = runBlocking {
            withTimeout(20.seconds) {
                val flood = launch { while (true) session.ping() }
                session.awaitClosed().also { flood.cancel() }
            }
        }
        assertEquals(CloseReason.WriteTimeout, reason)
    }

    @Test
    fun `non-loopback addresses are refused without network access`() {
        val started = TimeSource.Monotonic.markNow()
        assertThrows<NotLoopbackException> {
            runBlocking { withContext(Dispatchers.IO) { LoopbackTransport.connect(InetAddress.getByName("10.255.255.1"), 9) } }
        }
        assertTrue(started.elapsedNow() < 200.milliseconds)
    }
}
