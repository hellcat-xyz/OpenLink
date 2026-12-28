package io.github.hellcatxyz.openlink.files

import android.content.Intent
import android.net.Uri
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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.IntentCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.MainActivity
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.ui.components.Banner
import io.github.hellcatxyz.openlink.ui.components.PrimaryButton
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.SecondaryButton
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.components.Tone
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme
import kotlinx.coroutines.launch

/**
 * Share target for files (Share › Send files to PC), one or many. Reads only `EXTRA_STREAM`
 * content URIs; the user confirms before anything is offered. After sending it opens the Files
 * screen, where progress continues.
 */
class FileShareActivity : ComponentActivity() {
    private var shared by mutableStateOf<List<Uri>>(emptyList())

    private fun read(intent: Intent?): List<Uri> = when (intent?.action) {
        Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
        Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
        else -> emptyList()
    }.filter { it.scheme == "content" }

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
        app.connections.ensureRunning()
        setContent {
            val theme by app.preferences.theme.collectAsStateWithLifecycle()
            OpenLinkTheme(theme) {
                androidx.compose.runtime.key(shared) {
                    FileShareScreen(app, shared, onClose = ::finish, onSent = {
                        startActivity(Intent(this, MainActivity::class.java).setAction(MainActivity.ACTION_OPEN_FILES).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                        finish()
                    })
                }
            }
        }
    }
}

@Composable
private fun FileShareScreen(app: OpenLinkApplication, uris: List<Uri>, onClose: () -> Unit, onSent: () -> Unit) {
    val scope = rememberCoroutineScope()
    val link by app.connections.link.collectAsStateWithLifecycle()
    val effective by app.connections.effective.collectAsStateWithLifecycle()
    var problem by rememberSaveable { mutableStateOf<String?>(null) }
    val pcs by app.trust.pcs.collectAsStateWithLifecycle()
    val pc = pcs.firstOrNull()
    val described = androidx.compose.runtime.remember(uris) { app.files.describe(uris) }
    ScreenScaffold(title = "Send files to PC", onBack = onClose) {
        val files = described.getOrNull()
        when {
            uris.isEmpty() -> Banner("Nothing to send", "OpenLink accepts files shared from other apps.", Tone.NEUTRAL, HugeIcons.Info)
            pc == null -> Banner("Not paired with a PC", "Open OpenLink and pair with your PC first.", Tone.NEUTRAL, HugeIcons.Computer)
            files == null -> Banner("Cannot send these files", described.exceptionOrNull()?.message, Tone.WARNING, HugeIcons.Alert)
            else -> {
                Section(title = "${files.size} ${if (files.size == 1) "file" else "files"}, ${formatBytes(files.sumOf { it.size })}") {
                    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        files.take(12).forEach { Text("${it.name} · ${formatBytes(it.size)}", style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.MiddleEllipsis) }
                        if (files.size > 12) Text("and ${files.size - 12} more", style = MaterialTheme.typography.bodySmall, color = OpenLinkTheme.colors.textSecondary)
                    }
                }
                when {
                    link !is LinkState.Connected -> Banner("Not connected to ${pc.name}", "Files are sent only while connected.", Tone.WARNING, HugeIcons.Unlink)
                    !effective.filesToPc -> Banner("Sending files is off", "Turn on Send files in OpenLink › Files, and receiving on the PC.", Tone.WARNING, HugeIcons.Folder)
                    else -> {}
                }
                problem?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = OpenLinkTheme.colors.textSecondary) }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    PrimaryButton("Send to ${pc.name}", enabled = link is LinkState.Connected && effective.filesToPc, onClick = {
                        scope.launch { app.files.send(files).fold(onSuccess = { onSent() }, onFailure = { problem = it.message }) }
                    })
                    SecondaryButton("Cancel", onClick = onClose)
                }
            }
        }
    }
}
