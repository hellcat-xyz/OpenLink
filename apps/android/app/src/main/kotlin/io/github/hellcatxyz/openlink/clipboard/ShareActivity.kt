package io.github.hellcatxyz.openlink.clipboard

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.core.features.ClipTextException
import io.github.hellcatxyz.openlink.core.features.OutgoingState
import io.github.hellcatxyz.openlink.core.protocol.ClipOrigin
import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.utf8Bytes
import io.github.hellcatxyz.openlink.ui.components.Banner
import io.github.hellcatxyz.openlink.ui.components.PrimaryButton
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.SecondaryButton
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.components.StatusLabel
import io.github.hellcatxyz.openlink.ui.components.Tone
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.screens.clipProblem
import io.github.hellcatxyz.openlink.ui.screens.sentLabel
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme
import kotlinx.coroutines.launch

/**
 * Share target for plain text (Share › OpenLink). The user reviews the text and sends it
 * explicitly. Only `EXTRA_TEXT` is read; streams, URIs and other extras are ignored.
 */
class ShareActivity : ComponentActivity() {
    /** The text of the latest share; a share into an open instance replaces it. */
    private var shared by mutableStateOf<String?>(null)

    private fun read(intent: Intent?): String? =
        if (intent?.action == Intent.ACTION_SEND && intent.type?.startsWith("text/") == true) {
            intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        } else {
            null
        }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        shared = read(intent)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val app = application as OpenLinkApplication
        shared = read(intent)
        // The activity is in the foreground: the connection service may start if it is not running.
        app.connections.ensureRunning()
        setContent {
            val theme by app.preferences.theme.collectAsStateWithLifecycle()
            OpenLinkTheme(theme) {
                // A new share starts a fresh screen state.
                androidx.compose.runtime.key(shared) { ShareScreen(app, shared, onClose = ::finish) }
            }
        }
    }
}

@Composable
private fun ShareScreen(app: OpenLinkApplication, text: String?, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    val link by app.connections.link.collectAsStateWithLifecycle()
    val effective by app.connections.effective.collectAsStateWithLifecycle()
    val sent by app.clipboard.sent.collectAsStateWithLifecycle()
    var transfer by rememberSaveable { mutableStateOf<String?>(null) }
    var problem by rememberSaveable { mutableStateOf<String?>(null) }
    val pcs by app.trust.pcs.collectAsStateWithLifecycle()
    val pc = pcs.firstOrNull()
    ScreenScaffold(title = "Send to PC", onBack = onClose) {
        when {
            text.isNullOrEmpty() -> Banner("Nothing to send", "OpenLink accepts plain text from other apps.", Tone.NEUTRAL, HugeIcons.Info)
            pc == null -> Banner("Not paired with a PC", "Open OpenLink and pair with your PC first.", Tone.NEUTRAL, HugeIcons.Computer)
            else -> {
                val bytes = utf8Bytes(text)
                Section(title = "Text") {
                    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(text.take(2_000) + if (text.length > 2_000) "…" else "", style = MaterialTheme.typography.bodyMedium, maxLines = 12)
                        Text("${text.codePointCount(0, text.length)} characters", style = MaterialTheme.typography.labelMedium, color = OpenLinkTheme.colors.textSecondary)
                    }
                }
                val ready = link is LinkState.Connected && effective.clipboardToPc
                when {
                    bytes > FeatureLimits.MAX_CLIPBOARD_TEXT_LEN -> Banner("Too large", "OpenLink sends up to 64 KB of text and never cuts it.", Tone.WARNING, HugeIcons.Alert)
                    link !is LinkState.Connected -> Banner("Not connected to ${pc.name}", "Text is sent only while connected; nothing is queued.", Tone.WARNING, HugeIcons.Unlink)
                    !effective.clipboardToPc -> Banner(
                        "Sending is off",
                        "Turn on Send to this PC in OpenLink › Clipboard, and receiving on the PC.",
                        Tone.WARNING,
                        HugeIcons.Clipboard,
                    )
                    else -> {}
                }
                val current = sent.firstOrNull { it.transfer == transfer }
                if (current != null) {
                    val (label, tone) = sentLabel(current)
                    StatusLabel(label, tone)
                }
                problem?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = OpenLinkTheme.colors.textSecondary) }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (current == null || current.state == OutgoingState.REJECTED || current.state == OutgoingState.NO_ANSWER) {
                        PrimaryButton("Send to ${pc.name}", enabled = ready && bytes <= FeatureLimits.MAX_CLIPBOARD_TEXT_LEN, onClick = {
                            scope.launch {
                                app.clipboard.send(text, ClipOrigin.SHARE, false).fold(
                                    onSuccess = { transfer = it; problem = null },
                                    onFailure = { problem = clipProblem((it as? ClipTextException)?.reason) },
                                )
                            }
                        })
                    }
                    SecondaryButton(if (current?.state == OutgoingState.DELIVERED || current?.state == OutgoingState.APPLIED) "Done" else "Cancel", onClick = onClose)
                }
                LaunchedEffect(current?.state) {
                    if (current?.state == OutgoingState.APPLIED) onClose()
                }
            }
        }
    }
}
