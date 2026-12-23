package io.github.hellcatxyz.openlink.core.interop

import io.github.hellcatxyz.openlink.core.framing.FrameReader
import io.github.hellcatxyz.openlink.core.framing.FrameWriter
import io.github.hellcatxyz.openlink.core.protocol.DeviceKind
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.core.session.CloseReason
import io.github.hellcatxyz.openlink.core.session.SessionConfig
import io.github.hellcatxyz.openlink.core.session.SessionEvent
import io.github.hellcatxyz.openlink.core.session.SessionState
import io.github.hellcatxyz.openlink.core.transport.LoopbackTransport
import java.net.InetAddress
import java.net.Socket
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * Live interoperability tests: the Kotlin client against the Rust `openlink-cli serve`
 * (requirement R8.2). Started by scripts/interop.ps1, which passes the server address.
 * All traffic is loopback-only and synthetic.
 */
class RustServerInteropTest {
    private val address: InetAddress
    private val port: Int

    init {
        val addr = System.getProperty("openlink.interop.addr").orEmpty()
        val separator = addr.lastIndexOf(':')
        require(separator > 0) { "openlink.interop.addr must be host:port, got '$addr'" }
        // A literal IP, so no DNS lookup happens.
        address = InetAddress.getByName(addr.substring(0, separator).removePrefix("[").removeSuffix("]"))
        port = addr.substring(separator + 1).toInt()
    }

    private val hello = Message.Hello("0.1.0", "openlink-test", DeviceKind.PHONE, "android")

    private fun connect(): Socket = runBlocking { LoopbackTransport.connect(address, port) }

    /** A hand-driven client for scenarios the session API deliberately cannot produce. */
    private inner class RawClient : AutoCloseable {
        val socket = connect().apply { soTimeout = 5_000 }
        private val reader = FrameReader(socket.getInputStream())
        private val writer = FrameWriter(socket.getOutputStream())

        fun send(json: String) = writer.write(json.encodeToByteArray())
        fun sendBytes(bytes: ByteArray) = socket.getOutputStream().apply { write(bytes) }.flush()
        fun recv(): JsonObject? = reader.read()?.let { Json.parseToJsonElement(it.decodeToString()).jsonObject }
        fun expect(type: String): JsonObject {
            val message = recv() ?: error("server closed the connection, expected $type")
            assertEquals(type, message["type"]?.jsonPrimitive?.content, "unexpected $message")
            return message
        }

        fun handshake() {
            val serverHello = expect("hello")
            assertEquals("desktop", serverHello["body"]!!.jsonObject["device_kind"]!!.jsonPrimitive.content)
            send("""{"type":"hello","id":1,"body":{"protocol":1,"app_version":"0.1.0","device_name":"openlink-test","device_kind":"phone","platform":"android","capabilities":[]}}""")
        }

        override fun close() = socket.close()
    }

    private fun JsonObject.body(key: String) = this["body"]!!.jsonObject[key]!!.jsonPrimitive.content

    @Test
    fun `hello exchange and three ping round trips`() = runBlocking {
        val session = ClientSession.start(connect(), SessionConfig(hello))
        withTimeout(10.seconds) {
            val established = session.state.first { it !is SessionState.AwaitingHello }
            assertTrue(established is SessionState.Established, "got $established")
            val peer = (established as SessionState.Established).peer
            assertEquals(DeviceKind.DESKTOP, peer.deviceKind)
            assertEquals("openlink-cli", peer.deviceName)
            repeat(3) {
                session.ping()
                val pong = session.events.receive()
                assertTrue(pong is SessionEvent.PongReceived, "got $pong")
            }
            assertEquals(CloseReason.LocalShutdown, session.close())
        }
    }

    @Test
    fun `client close is answered by the server closing promptly`() = runBlocking {
        val session = ClientSession.start(connect(), SessionConfig(hello))
        withTimeout(10.seconds) {
            assertTrue(session.state.first { it !is SessionState.AwaitingHello } is SessionState.Established)
            val started = TimeSource.Monotonic.markNow()
            assertEquals(CloseReason.LocalShutdown, session.close())
            // The close grace is 2 s; finishing well before it means the server closed its side.
            assertTrue(started.elapsedNow() < 1.5.seconds, "close took ${started.elapsedNow()}")
        }
    }

    @Test
    fun `unknown message type is answered and the session stays open`() {
        RawClient().use { client ->
            client.handshake()
            client.send("""{"type":"teleport","id":2}""")
            val error = client.expect("error")
            assertEquals("unsupported_message", error.body("code"))
            assertEquals("2", error["reply_to"]!!.jsonPrimitive.content)
            client.send("""{"type":"ping","id":3}""")
            assertEquals("3", client.expect("pong")["reply_to"]!!.jsonPrimitive.content)
        }
    }

    @Test
    fun `server closes gracefully on a protocol violation`() {
        RawClient().use { client ->
            client.handshake()
            client.send("""{"type":"hello","id":2,"body":{"protocol":1}}""")
            assertEquals("invalid_state", client.expect("error").body("code"))
            assertEquals("protocol_error", client.expect("goodbye").body("reason"))
            assertNull(client.recv(), "server should close after goodbye")
        }
    }

    @Test
    fun `oversized frame makes the server close the connection`() {
        RawClient().use { client ->
            client.handshake()
            client.send("""{"type":"ping","id":2}""")
            client.expect("pong")
            client.sendBytes(byteArrayOf(0x00, 0x10, 0x00, 0x01)) // 1 MiB + 1
            assertEquals("frame_too_large", client.expect("error").body("code"))
            assertEquals("protocol_error", client.expect("goodbye").body("reason"))
            assertNull(client.recv())
        }
    }

    @Test
    fun `version mismatch is rejected by the server`() {
        RawClient().use { client ->
            client.expect("hello")
            client.send("""{"type":"hello","id":1,"body":{"protocol":2}}""")
            assertEquals("unsupported_version", client.expect("error").body("code"))
            assertEquals("unsupported_version", client.expect("goodbye").body("reason"))
            assertNull(client.recv())
        }
    }
}
