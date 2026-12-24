package io.github.hellcatxyz.openlink

import android.util.Base64
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.connection.PairingState
import io.github.hellcatxyz.openlink.core.pairing.QrPayload
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assume.assumeTrue
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * End-to-end pairing of the real app code (Keystore identity, Conscrypt TLS, pairing client,
 * trust store, connection manager, battery reporter) with a running desktop app. Only the
 * camera is replaced: the QR text comes in as an instrumentation argument (`qr`, base64), read
 * from the desktop window by `apps/desktop/scripts/ui-scenarios/android.mjs`.
 */
@RunWith(AndroidJUnit4::class)
class PairingEndToEndTest {
    @Test
    fun pairsAndConnects(): Unit = runBlocking {
        val args = InstrumentationRegistry.getArguments()
        val encoded = args.getString("qr")
        assumeTrue("needs -e qr <base64 payload>", encoded != null)
        val text = String(Base64.decode(encoded, Base64.DEFAULT))
        val payload = (QrPayload.parse(text) as QrPayload.Result.Ok).payload
        // The app must be in the foreground to start its foreground service, as for a user.
        androidx.test.core.app.ActivityScenario.launch(MainActivity::class.java)
        val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as OpenLinkApplication
        val manager = app.connections

        manager.pair(payload)
        val verify = withTimeout(30_000) { manager.pairing.first { it is PairingState.Verify || it is PairingState.Failed } }
        assertTrue("pairing failed: $verify", verify is PairingState.Verify)
        Log.i(TAG, "SAS ${(verify as PairingState.Verify).sas}")

        val done = withTimeout(150_000) { manager.pairing.first { it is PairingState.Done || it is PairingState.Failed } }
        assertTrue("pairing failed: $done", done is PairingState.Done)
        Log.i(TAG, "PAIRED")

        val connected = withTimeout(60_000) { manager.link.first { it is LinkState.Connected } }
        Log.i(TAG, "CONNECTED ${(connected as LinkState.Connected).address}")
        // Keep the session open while the desktop side checks battery and device info.
        val hold = args.getString("hold")?.toLongOrNull() ?: 20_000
        kotlinx.coroutines.delay(hold)
        val still = manager.link.value
        assertTrue("session did not stay up: $still", still is LinkState.Connected)
        Log.i(TAG, "HELD ${hold}ms")
    }

    private companion object {
        const val TAG = "OpenLinkE2E"
    }
}
