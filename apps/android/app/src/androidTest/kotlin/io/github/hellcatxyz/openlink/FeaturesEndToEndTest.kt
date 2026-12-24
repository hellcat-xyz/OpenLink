package io.github.hellcatxyz.openlink

import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.core.features.OutgoingState
import io.github.hellcatxyz.openlink.core.protocol.ClipOrigin
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Phone side of the notification and clipboard end-to-end run against the running desktop app
 * (`apps/desktop/scripts/ui-scenarios/features.mjs`). Uses the real app objects over the real
 * trusted TLS session. The desktop script drives the PC through its UI; the two sides meet on
 * observable state, logged with the tag `OpenLinkE2E`. All texts are synthetic.
 */
@RunWith(AndroidJUnit4::class)
class FeaturesEndToEndTest {
    @Test
    fun notificationsAndClipboard(): Unit = runBlocking {
        assumeTrue("run by features.mjs", InstrumentationRegistry.getArguments().getString("e2e") == "features")
        androidx.test.core.app.ActivityScenario.launch(MainActivity::class.java)
        val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as OpenLinkApplication
        // Start from the defaults: no private previews, no app filter.
        app.preferences.setNotificationFilter(io.github.hellcatxyz.openlink.settings.NotificationFilter())
        val manager = app.connections
        withTimeout(60_000) { manager.link.first { it is LinkState.Connected } }
        log("CONNECTED")

        // Off by default on the phone too.
        val before = app.trust.pcs.value.first().permissions
        log("DEFAULTS share=${before.shareNotifications} send=${before.clipboardSend} receive=${before.clipboardReceive}")
        assertTrue(manager.setPermissions { it.copy(shareNotifications = true, allowDismiss = true, clipboardSend = true, clipboardReceive = true) })
        withTimeout(120_000) {
            manager.effective.first { it.notifications && it.dismiss && it.clipboardToPc && it.clipboardFromPc }
        }
        log("READY")

        withTimeout(90_000) { app.notifications.mirrored.first { it >= 1 } }
        log("MIRRORED ${app.notifications.mirrored.value}")
        // The desktop checked the default redaction; now allow private previews.
        cue("previews")
        val filter = app.preferences.notificationFilter.value
        app.preferences.setNotificationFilter(filter.copy(privatePreviews = true))
        log("PREVIEWS")

        // Phone to PC; the desktop copies it, which the phone sees as `applied`.
        val transfer = app.clipboard.send(PHONE_TEXT, ClipOrigin.MANUAL, false).getOrThrow()
        log("PHONE_SENT")
        val applied = withTimeout(120_000) {
            app.clipboard.sent.first { list -> list.any { it.transfer == transfer && it.state == OutgoingState.APPLIED } }
        }
        log("PHONE_TO_PC ${applied.first { it.transfer == transfer }.state}")

        // PC to phone, with Unicode, tabs and multiple lines preserved.
        val received = withTimeout(120_000) { app.clipboard.received.first { it?.text == PC_TEXT } }
        assertEquals(PC_TEXT, received?.text)
        log("PC_TO_PHONE OK")
        assertTrue(app.clipboard.copyReceived())
        log("COPIED")

        // Automatic sending from the PC: one copy there arrives exactly once.
        val auto = withTimeout(120_000) { app.clipboard.received.first { it?.text == AUTO_TEXT } }
        log("AUTO ${auto?.text?.length}")

        // Revocation on the PC: mirroring stops here at once.
        withTimeout(120_000) { manager.effective.first { !it.notifications } }
        withTimeout(10_000) { app.notifications.mirrored.first { it == 0 } }
        app.preferences.setNotificationFilter(app.preferences.notificationFilter.value.copy(privatePreviews = false))
        log("REVOKED")
    }

    private fun log(message: String) = Log.i(TAG, message)

    private val cues = kotlinx.coroutines.channels.Channel<String>(kotlinx.coroutines.channels.Channel.UNLIMITED)

    private val cueReceiver = object : android.content.BroadcastReceiver() {
        override fun onReceive(context: android.content.Context, intent: android.content.Intent) {
            intent.getStringExtra("step")?.let { cues.trySend(it) }
        }
    }

    @org.junit.Before
    fun registerCues() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        androidx.core.content.ContextCompat.registerReceiver(
            context,
            cueReceiver,
            android.content.IntentFilter(CUE_ACTION),
            androidx.core.content.ContextCompat.RECEIVER_EXPORTED,
        )
    }

    @org.junit.After
    fun unregisterCues() {
        InstrumentationRegistry.getInstrumentation().targetContext.unregisterReceiver(cueReceiver)
    }

    /** Waits for the desktop script's cue (`adb shell am broadcast -a ... --es step <name>`). */
    private suspend fun cue(step: String) = withTimeout(120_000) {
        while (cues.receive() != step) Unit
    }

    companion object {
        const val TAG = "OpenLinkE2E"
        const val CUE_ACTION = "io.github.hellcatxyz.openlink.test.E2E_CUE"
        const val PHONE_TEXT = "Von Android: Grüße 👋\nZeile 2\tmit Tab"
        const val PC_TEXT = "From Windows: 你好 🌍\n\tindented line  "
        const val AUTO_TEXT = "auto-sync check ✓ 42"
    }
}
