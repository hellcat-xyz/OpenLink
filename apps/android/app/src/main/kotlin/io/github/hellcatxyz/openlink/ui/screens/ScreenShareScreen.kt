package io.github.hellcatxyz.openlink.ui.screens

import android.content.Intent
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.core.protocol.ScreenReason
import io.github.hellcatxyz.openlink.screen.ScreenConsentActivity
import io.github.hellcatxyz.openlink.screen.ScreenUi
import io.github.hellcatxyz.openlink.ui.components.PrimaryButton
import io.github.hellcatxyz.openlink.ui.components.QuietButton
import io.github.hellcatxyz.openlink.ui.components.RowDivider
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.components.SectionText
import io.github.hellcatxyz.openlink.ui.components.StatusRow
import io.github.hellcatxyz.openlink.ui.components.SwitchRow
import io.github.hellcatxyz.openlink.ui.components.Tone
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons

/** Short text for why a stream ended. */
fun ScreenReason.label(): String = when (this) {
    ScreenReason.DENIED -> "Declined"
    ScreenReason.STOPPED_LOCAL -> "Stopped on this phone"
    ScreenReason.STOPPED_REMOTE -> "Stopped on the PC"
    ScreenReason.ENDED_BY_SYSTEM -> "Ended by Android"
    ScreenReason.REVOKED -> "Permission turned off"
    ScreenReason.DISCONNECTED -> "Connection ended"
    ScreenReason.TIMEOUT -> "Request expired"
    ScreenReason.ENCODER_FAILED -> "Video encoder failed"
    ScreenReason.NETWORK -> "Network too slow or lost"
    ScreenReason.BUSY -> "Busy"
    ScreenReason.UNSUPPORTED -> "Not supported on this phone"
    ScreenReason.FAILED -> "Failed"
}

@Composable
fun ScreenShareScreen(app: OpenLinkApplication, onBack: () -> Unit) {
    val context = LocalContext.current
    val pcs by app.trust.pcs.collectAsStateWithLifecycle()
    val link by app.connections.link.collectAsStateWithLifecycle()
    val effective by app.connections.effective.collectAsStateWithLifecycle()
    val peer by app.connections.peerFeatures.collectAsStateWithLifecycle()
    val state by app.screen.state.collectAsStateWithLifecycle()
    val pc = pcs.firstOrNull()
    val permissions = pc?.permissions

    ScreenScaffold(title = "Screen sharing", onBack = onBack) {
        Section(title = pc?.name ?: "PC") {
            SwitchRow(
                title = "Allow the PC to request screen sharing",
                subtitle = "Off by default. Each time, Android asks you first and you choose what to share. Content apps protect stays black.",
                checked = permissions?.shareScreen == true,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(shareScreen = on) } },
                icon = HugeIcons.View,
            )
            RowDivider()
            val availability = when {
                permissions?.shareScreen != true -> "Off" to Tone.NEUTRAL
                link !is LinkState.Connected -> "Available when connected" to Tone.NEUTRAL
                peer?.screenReceive != true -> "Not enabled on the PC" to Tone.WARNING
                effective.screen -> "Ready" to Tone.SUCCESS
                else -> "Update OpenLink on the PC" to Tone.WARNING
            }
            StatusRow(title = "Availability", status = availability.first, tone = availability.second, icon = HugeIcons.Info)
        }

        when (val s = state) {
            is ScreenUi.Requested -> Section(title = "Request") {
                StatusRow(title = "${s.pcName} wants to view your screen", status = "Waiting for you", tone = Tone.ACCENT, icon = HugeIcons.Computer)
                PrimaryButton(
                    "Start sharing",
                    onClick = { context.startActivity(Intent(context, ScreenConsentActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) },
                    modifier = Modifier.fillMaxWidth(),
                )
                QuietButton("Decline", onClick = { app.screen.pendingStream()?.let(app.screen::declined) })
            }
            ScreenUi.Starting -> Section(title = "Sharing") {
                StatusRow(title = "Status", status = "Starting", tone = Tone.ACCENT, icon = HugeIcons.Info)
            }
            is ScreenUi.Streaming -> Section(title = "Sharing") {
                StatusRow(title = "Status", status = "Sharing with the PC", tone = Tone.SUCCESS, icon = HugeIcons.View)
                RowDivider()
                val quality = if (s.width > 0) "${s.width}×${s.height}, up to ${s.fps} fps, ${s.bitrate / 1000} kbit/s" else "Starting"
                StatusRow(title = "Quality", status = quality, tone = Tone.NEUTRAL, icon = HugeIcons.Info)
                RowDivider()
                StatusRow(title = "Encoder", status = if (s.hardware) "Hardware" else "Software", tone = Tone.NEUTRAL, icon = HugeIcons.Phone)
                PrimaryButton("Stop sharing", onClick = { app.screen.stopLocal() }, modifier = Modifier.fillMaxWidth())
            }
            is ScreenUi.Ended -> Section(title = "Last session") {
                StatusRow(title = "Ended", status = s.reason.label(), tone = Tone.NEUTRAL, icon = HugeIcons.Info)
            }
            ScreenUi.Idle -> {}
        }
        SectionText("Start screen mirroring on the PC. Video goes directly to your PC over the encrypted connection and is never saved.")
    }
}
