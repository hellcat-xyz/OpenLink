package io.github.hellcatxyz.openlink.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.clipboard.ClipRead
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.core.features.ClipTextException
import io.github.hellcatxyz.openlink.core.features.OutgoingClip
import io.github.hellcatxyz.openlink.core.features.OutgoingState
import io.github.hellcatxyz.openlink.core.protocol.ClipOrigin
import io.github.hellcatxyz.openlink.core.protocol.ClipReason
import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.utf8Bytes
import io.github.hellcatxyz.openlink.ui.components.Banner
import io.github.hellcatxyz.openlink.ui.components.ListRow
import io.github.hellcatxyz.openlink.ui.components.PrimaryButton
import io.github.hellcatxyz.openlink.ui.components.QuietButton
import io.github.hellcatxyz.openlink.ui.components.RowDivider
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.SecondaryButton
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.components.SectionText
import io.github.hellcatxyz.openlink.ui.components.StatusLabel
import io.github.hellcatxyz.openlink.ui.components.SwitchRow
import io.github.hellcatxyz.openlink.ui.components.Tone
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme
import kotlinx.coroutines.launch

fun clipProblem(reason: ClipReason?): String = when (reason) {
    ClipReason.NOT_PERMITTED -> "Not allowed. Turn on sending here, and receiving on the PC."
    ClipReason.TOO_LARGE -> "The text is larger than 64 KB. OpenLink never cuts text, so send a shorter part."
    ClipReason.SENSITIVE -> "Marked sensitive; not sent automatically."
    ClipReason.DUPLICATE -> "Already received."
    ClipReason.BUSY -> "Too many transfers are waiting. Try again in a moment."
    else -> "Not connected to the PC."
}

fun sentLabel(clip: OutgoingClip): Pair<String, Tone> = when (clip.state) {
    OutgoingState.SENDING -> "Sending" to Tone.ACCENT
    OutgoingState.DELIVERED -> "On the PC, waiting to be copied" to Tone.SUCCESS
    OutgoingState.APPLIED -> "Copied on the PC" to Tone.SUCCESS
    OutgoingState.REJECTED -> "Refused: ${clipProblem(clip.reason)}" to Tone.DANGER
    OutgoingState.NO_ANSWER -> "No answer from the PC" to Tone.WARNING
    OutgoingState.CANCELLED -> "Cancelled" to Tone.NEUTRAL
}

@Composable
fun ClipboardScreen(app: OpenLinkApplication, onBack: () -> Unit) {
    val scope = rememberCoroutineScope()
    val pcs by app.trust.pcs.collectAsStateWithLifecycle()
    val link by app.connections.link.collectAsStateWithLifecycle()
    val effective by app.connections.effective.collectAsStateWithLifecycle()
    val peer by app.connections.peerFeatures.collectAsStateWithLifecycle()
    val received by app.clipboard.received.collectAsStateWithLifecycle()
    val sent by app.clipboard.sent.collectAsStateWithLifecycle()
    var text by rememberSaveable { mutableStateOf("") }
    var sensitive by rememberSaveable { mutableStateOf(false) }
    var note by remember { mutableStateOf<String?>(null) }
    var reveal by remember { mutableStateOf(false) }
    var confirmSensitive by remember { mutableStateOf(false) }
    val pc = pcs.firstOrNull()
    val permissions = pc?.permissions
    val bytes = utf8Bytes(text)
    val tooLarge = bytes > FeatureLimits.MAX_CLIPBOARD_TEXT_LEN

    fun send() {
        scope.launch {
            note = app.clipboard.send(text, ClipOrigin.MANUAL, sensitive).fold(
                onSuccess = {
                    text = ""
                    sensitive = false
                    null
                },
                onFailure = { clipProblem((it as? ClipTextException)?.reason) },
            )
        }
    }

    ScreenScaffold(title = "Clipboard", onBack = onBack) {
        if (pc == null || permissions == null) {
            Banner("Not paired with a PC", "Pair with your PC first.", Tone.NEUTRAL, HugeIcons.Computer)
            return@ScreenScaffold
        }
        val connected = link is LinkState.Connected
        Section(title = null) {
            val (status, tone) = when {
                !connected -> "Not connected. Text is sent only while connected; nothing is queued." to Tone.NEUTRAL
                effective.clipboardToPc && effective.clipboardFromPc -> "Sending and receiving" to Tone.SUCCESS
                effective.clipboardToPc -> "Sending only" to Tone.SUCCESS
                effective.clipboardFromPc -> "Receiving only" to Tone.SUCCESS
                else -> "Off" to Tone.NEUTRAL
            }
            ListRow(title = pc.name, subtitle = null, icon = HugeIcons.Computer, trailing = null)
            Row(Modifier.padding(start = 52.dp, end = 16.dp, bottom = 12.dp)) { StatusLabel(status, tone) }
        }

        received?.let { clip ->
            Section(title = "From ${pc.name}") {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    val chars = clip.text.codePointCount(0, clip.text.length)
                    Text(
                        "$chars characters" + (if (clip.sensitive) " · marked sensitive" else "") + (if (clip.copied) " · copied" else ""),
                        style = MaterialTheme.typography.labelMedium,
                        color = OpenLinkTheme.colors.textSecondary,
                    )
                    if (clip.sensitive && !reveal) {
                        QuietButton("Show text", onClick = { reveal = true })
                    } else {
                        SelectionContainer {
                            Text(clip.text.take(4_000) + if (clip.text.length > 4_000) "…" else "", style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        PrimaryButton(if (clip.copied) "Copy again" else "Copy to clipboard", onClick = { scope.launch { app.clipboard.copyReceived() } })
                        SecondaryButton("Discard", onClick = { app.clipboard.discardReceived() })
                    }
                    Text("Kept in memory only, at most ${if (clip.sensitive) 2 else 10} minutes.", style = MaterialTheme.typography.bodySmall, color = OpenLinkTheme.colors.textMuted)
                }
            }
        }

        Section(title = "Send text to the PC") {
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(
                    value = text,
                    onValueChange = {
                        text = it
                        note = null
                    },
                    label = { Text("Text") },
                    minLines = 3,
                    maxLines = 8,
                    isError = tooLarge,
                    supportingText = {
                        Text(if (tooLarge) "Larger than 64 KB; it will not be cut" else "${"%,d".format(bytes)} of 65,536 bytes")
                    },
                    modifier = Modifier.fillMaxWidth().heightIn(min = 120.dp),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    SecondaryButton("Paste from clipboard", onClick = {
                        when (val read = app.clipboard.read()) {
                            is ClipRead.Text -> {
                                text = read.text
                                sensitive = read.sensitive
                                note = if (read.sensitive) "The copied text is marked sensitive." else null
                            }
                            ClipRead.Empty -> note = "The clipboard is empty."
                            ClipRead.Unsupported -> note = "The clipboard holds something other than text."
                        }
                    })
                    PrimaryButton(
                        "Send",
                        enabled = text.isNotEmpty() && !tooLarge && connected && effective.clipboardToPc,
                        onClick = { if (sensitive) confirmSensitive = true else send() },
                    )
                }
                note?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = OpenLinkTheme.colors.textSecondary) }
                sent.firstOrNull()?.let { last ->
                    val (label, tone) = sentLabel(last)
                    StatusLabel("Last sent, ${last.chars} characters: $label", tone)
                }
            }
        }

        Section(title = "Settings for ${pc.name}") {
            SwitchRow(
                title = "Send to this PC",
                subtitle = if (connected && peer?.clipboardReceive == false) "On the PC, receiving is off." else "You choose what to send; nothing is sent in the background.",
                checked = permissions.clipboardSend,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(clipboardSend = on, clipboardAutoSend = it.clipboardAutoSend && on) } },
                icon = HugeIcons.Send,
            )
            RowDivider()
            SwitchRow(
                title = "Receive from this PC",
                subtitle = if (connected && peer?.clipboardSend == false) "On the PC, sending is off." else "Text arrives as a notification with a Copy button.",
                checked = permissions.clipboardReceive,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(clipboardReceive = on, clipboardAutoCopy = it.clipboardAutoCopy && on) } },
                icon = HugeIcons.Paste,
            )
            RowDivider()
            SwitchRow(
                title = "Copy received text automatically",
                subtitle = "Writes text from the PC to this phone's clipboard without asking. Android shows a short confirmation.",
                checked = permissions.clipboardAutoCopy,
                enabled = permissions.clipboardReceive,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(clipboardAutoCopy = on) } },
                icon = HugeIcons.Copy,
            )
            RowDivider()
            SwitchRow(
                title = "Send copies while OpenLink is open",
                subtitle = "While this app is on screen, text you copy is sent to the PC. Text marked sensitive is skipped.",
                checked = permissions.clipboardAutoSend,
                enabled = permissions.clipboardSend,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(clipboardAutoSend = on) } },
                icon = HugeIcons.Clipboard,
            )
        }

        Section(title = "About Android's clipboard") {
            SectionText(
                "Android lets only the app on screen (or the keyboard) read the clipboard. OpenLink therefore cannot send what you copy in other apps by itself, " +
                    "also not while it stays connected in the background. To send text from another app, use Share › OpenLink, or open OpenLink and tap Paste from clipboard.",
            )
        }
    }

    if (confirmSensitive) {
        AlertDialog(
            onDismissRequest = { confirmSensitive = false },
            title = { Text("Send sensitive text?") },
            text = { Text("The app you copied from marked this text as sensitive, for example a password. It is sent only to ${pc?.name ?: "your PC"}, encrypted, and the PC does not keep it in history.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmSensitive = false
                    send()
                }) { Text("Send") }
            },
            dismissButton = { TextButton(onClick = { confirmSensitive = false }) { Text("Cancel") } },
        )
    }
}
