package io.github.hellcatxyz.openlink

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.core.fixtures.FixtureSuite
import io.github.hellcatxyz.openlink.core.protocol.DeviceKind
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.core.session.CloseReason
import io.github.hellcatxyz.openlink.core.session.SessionConfig
import io.github.hellcatxyz.openlink.core.session.SessionEvent
import io.github.hellcatxyz.openlink.core.session.SessionState
import io.github.hellcatxyz.openlink.core.transport.LoopbackTransport
import java.net.InetAddress
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Runs :core on the Android runtime (requirement R8.3).
 *
 * The session test connects to `openlink-cli serve` on the host through `adb reverse`, so all
 * traffic stays on loopback. Pass the port with
 * `-Pandroid.testInstrumentationRunnerArguments.openlinkPort=<port>`.
 */
@RunWith(AndroidJUnit4::class)
class LoopbackInteropTest {
    private val arguments = InstrumentationRegistry.getArguments()

    @Test
    fun sharedFixturesPassOnAndroidRuntime() {
        val assets = InstrumentationRegistry.getInstrumentation().context.assets
        val loader = FixtureSuite.Loader { category ->
            (assets.list(category) ?: emptyArray()).filter { it.endsWith(".json") }.sorted().map { file ->
                val text = assets.open("$category/$file").use { it.readBytes().decodeToString() }
                FixtureSuite.Fixture(file.removeSuffix(".json"), text)
            }
        }
        val counts = FixtureSuite.count(loader)
        assertTrue("missing fixtures: $counts", counts.values.all { it > 0 })
        val failures = FixtureSuite.run(loader)
        assertTrue(failures.joinToString("\n"), failures.isEmpty())
    }

    @Test
    fun helloAndPingAgainstRustServer() = runBlocking {
        val port = arguments.getString("openlinkPort")?.toIntOrNull()
            ?: error("instrumentation argument openlinkPort is required")
        val hello = Message.Hello("0.1.0", "openlink-test", DeviceKind.PHONE, "android")
        val socket = LoopbackTransport.connect(InetAddress.getByName("127.0.0.1"), port)
        val session = ClientSession.start(socket, SessionConfig(hello))
        withTimeout(15.seconds) {
            val established = session.state.first { it !is SessionState.AwaitingHello }
            assertTrue("got $established", established is SessionState.Established)
            assertEquals(DeviceKind.DESKTOP, (established as SessionState.Established).peer.deviceKind)
            repeat(3) {
                session.ping()
                val pong = session.events.receive()
                assertTrue("got $pong", pong is SessionEvent.PongReceived)
            }
            assertEquals(CloseReason.LocalShutdown, session.close())
        }
    }
}
