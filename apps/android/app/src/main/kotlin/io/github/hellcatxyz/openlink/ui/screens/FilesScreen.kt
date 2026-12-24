package io.github.hellcatxyz.openlink.ui.screens

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.files.Direction
import io.github.hellcatxyz.openlink.files.Phase
import io.github.hellcatxyz.openlink.files.TransferUi
import io.github.hellcatxyz.openlink.files.formatBytes
import io.github.hellcatxyz.openlink.files.formatDuration
import io.github.hellcatxyz.openlink.ui.components.Banner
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

private val tabular = androidx.compose.ui.text.TextStyle(fontFeatureSettings = "tnum")

fun phaseLabel(t: TransferUi): Pair<String, Tone> = when (t.phase) {
    Phase.AWAITING_DECISION -> "Waiting for you to accept" to Tone.ACCENT
    Phase.WAITING_FOR_PC -> "Waiting for the PC to accept" to Tone.ACCENT
    Phase.CONNECTING -> "Connecting" to Tone.ACCENT
    Phase.RUNNING -> (if (t.direction == Direction.TO_PC) "Sending" else "Receiving") to Tone.ACCENT
    Phase.COMPLETED -> (if (t.direction == Direction.TO_PC) "Sent and verified on the PC" else "Received and verified") to Tone.SUCCESS
    Phase.REJECTED -> (t.message ?: "Declined") to Tone.NEUTRAL
    Phase.CANCELLED -> (t.message ?: "Cancelled") to Tone.NEUTRAL
    Phase.FAILED -> (t.message ?: "Failed") to Tone.DANGER
}

private fun open(context: Context, uri: Uri, mime: String): String? = try {
    // An explicit user action; Android picks the viewer. Nothing is opened automatically.
    context.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK))
    null
} catch (e: ActivityNotFoundException) {
    "No app on this phone opens this kind of file."
}

private fun openDownloads(context: Context): String? = try {
    context.startActivity(Intent(android.app.DownloadManager.ACTION_VIEW_DOWNLOADS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    null
} catch (e: ActivityNotFoundException) {
    "No app shows the Downloads folder."
}

@Composable
fun FilesScreen(app: OpenLinkApplication, onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val pcs by app.trust.pcs.collectAsStateWithLifecycle()
    val link by app.connections.link.collectAsStateWithLifecycle()
    val effective by app.connections.effective.collectAsStateWithLifecycle()
    val peer by app.connections.peerFeatures.collectAsStateWithLifecycle()
    val transfers by app.files.transfers.collectAsStateWithLifecycle()
    var note by remember { mutableStateOf<String?>(null) }
    val pc = pcs.firstOrNull()
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        scope.launch {
            note = app.files.describe(uris).fold(
                onSuccess = { files -> app.files.send(files).exceptionOrNull()?.message },
                onFailure = { it.message },
            )
        }
    }

    ScreenScaffold(title = "Files", onBack = onBack) {
        if (pc == null) {
            Banner("Not paired with a PC", "Pair with your PC first.", Tone.NEUTRAL, HugeIcons.Computer)
            return@ScreenScaffold
        }
        val connected = link is LinkState.Connected
        val permissions = pc.permissions
        Section(title = null) {
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                val (status, tone) = when {
                    !connected -> "Not connected. Files are sent only while connected." to Tone.NEUTRAL
                    effective.filesToPc && effective.filesFromPc -> "Sending and receiving" to Tone.SUCCESS
                    effective.filesToPc -> "Sending only" to Tone.SUCCESS
                    effective.filesFromPc -> "Receiving only" to Tone.SUCCESS
                    else -> "Off" to Tone.NEUTRAL
                }
                StatusLabel("${pc.name}: $status", tone)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    PrimaryButton("Send files", enabled = connected && effective.filesToPc, onClick = { note = null; picker.launch(arrayOf("*/*")) })
                    SecondaryButton("Open Downloads", onClick = { note = openDownloads(context) })
                }
                if (connected && !effective.filesToPc) {
                    Text(
                        if (!permissions.filesSend) "Turn on Send files below." else if (peer?.filesReceive != true) "On the PC, receiving files from this phone is off." else "",
                        style = MaterialTheme.typography.bodyMedium,
                        color = OpenLinkTheme.colors.textSecondary,
                    )
                }
                note?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = OpenLinkTheme.colors.textSecondary) }
            }
        }

        if (transfers.isNotEmpty()) {
            Section(title = "Transfers") {
                transfers.forEachIndexed { i, t ->
                    if (i > 0) RowDivider()
                    TransferRow(
                        t,
                        onAccept = { app.files.accept(t.id) },
                        onDecline = { app.files.decline(t.id) },
                        onCancel = { app.files.cancel(t.id) },
                        onOpen = { f -> note = f.uri?.let { open(context, it, f.mime) } },
                    )
                }
                if (transfers.any { it.phase.finished }) {
                    Row(Modifier.padding(horizontal = 8.dp, vertical = 4.dp)) { QuietButton("Clear finished", onClick = { app.files.clearFinished() }) }
                }
            }
        }

        Section(title = "Settings for ${pc.name}") {
            SwitchRow(
                title = "Send files to this PC",
                subtitle = "You pick each file; the PC's user accepts each transfer.",
                checked = permissions.filesSend,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(filesSend = on) } },
                icon = HugeIcons.Upload,
            )
            RowDivider()
            SwitchRow(
                title = "Receive files from this PC",
                subtitle = "You accept each transfer. Files go to Download/OpenLink and are kept only if their SHA-256 matches.",
                checked = permissions.filesReceive,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(filesReceive = on) } },
                icon = HugeIcons.Download,
            )
        }

        Section(title = "About file transfer") {
            SectionText(
                "Files travel directly over your network, encrypted, on their own connection, and are checked byte for byte. " +
                    "An interrupted transfer is not resumed: incomplete files are removed and you send them again. " +
                    "Files whose size the providing app does not report cannot be sent.",
            )
        }
    }
}

@Composable
private fun TransferRow(
    t: TransferUi,
    onAccept: () -> Unit,
    onDecline: () -> Unit,
    onCancel: () -> Unit,
    onOpen: (io.github.hellcatxyz.openlink.files.TransferFile) -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Icon(
                if (t.direction == Direction.TO_PC) HugeIcons.Upload else HugeIcons.Download,
                contentDescription = if (t.direction == Direction.TO_PC) "To the PC" else "From the PC",
                tint = OpenLinkTheme.colors.textSecondary,
            )
            Column(Modifier.weight(1f)) {
                val title = if (t.files.size == 1) t.files[0].name else "${t.files.size} files"
                Text(title, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                Text(formatBytes(t.total), style = MaterialTheme.typography.bodySmall.merge(tabular), color = OpenLinkTheme.colors.textSecondary)
            }
            if (!t.phase.finished && t.phase != Phase.AWAITING_DECISION) {
                IconButton(onClick = onCancel, modifier = Modifier.semantics { contentDescription = "Cancel transfer" }) {
                    Icon(HugeIcons.Close, contentDescription = null)
                }
            }
        }
        val (label, tone) = phaseLabel(t)
        StatusLabel(label, tone)
        if (t.phase == Phase.RUNNING) {
            val fraction = if (t.total > 0) (t.bytes.toFloat() / t.total).coerceIn(0f, 1f) else 1f
            LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth())
            val eta = if (t.speedBps > 0) formatDuration((t.total - t.bytes) / t.speedBps) + " left" else "Estimating"
            Text(
                "${formatBytes(t.bytes)} of ${formatBytes(t.total)} · ${if (t.speedBps > 0) formatBytes(t.speedBps) + "/s" else "—"} · $eta",
                style = MaterialTheme.typography.bodySmall.merge(tabular),
                color = OpenLinkTheme.colors.textSecondary,
            )
        }
        if (t.phase == Phase.AWAITING_DECISION) {
            if (t.files.size > 1) {
                Text(t.files.joinToString(", ") { it.name }, style = MaterialTheme.typography.bodySmall, color = OpenLinkTheme.colors.textSecondary, maxLines = 3, overflow = TextOverflow.Ellipsis)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                PrimaryButton("Accept", onClick = onAccept)
                SecondaryButton("Decline", onClick = onDecline)
            }
        }
        if (t.phase == Phase.COMPLETED && t.direction == Direction.FROM_PC) {
            t.files.filter { it.uri != null }.take(8).forEach { f ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(f.name, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.MiddleEllipsis, modifier = Modifier.weight(1f))
                    QuietButton("Open", onClick = { onOpen(f) })
                }
            }
        }
    }
}
