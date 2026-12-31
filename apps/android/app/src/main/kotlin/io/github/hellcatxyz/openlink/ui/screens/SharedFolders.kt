package io.github.hellcatxyz.openlink.ui.screens

import android.app.Activity
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.files.LocalTrees
import io.github.hellcatxyz.openlink.trust.FolderShare
import io.github.hellcatxyz.openlink.trust.TrustedPc
import io.github.hellcatxyz.openlink.ui.components.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun SharedFolders(app: OpenLinkApplication, pcs: List<TrustedPc>) {
    val trees = remember { LocalTrees(app) }
    val trust = app.trust
    val state by trust.sharing.collectAsStateWithLifecycle()
    var note by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var refresh by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(Unit) {
        refresh++
        onPauseOrDispose {}
    }
    val scope = rememberCoroutineScope()
    fun save(task: () -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            note = try {
                withContext(Dispatchers.IO) { task() }
                null
            } catch (_: Exception) {
                "Could not save. Check storage and pick a separate local folder. Review access before reconnecting."
            } finally { busy = false }
        }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val data = result.data
        val tree = data?.data
        if (result.resultCode == Activity.RESULT_OK && tree != null) save { trees.add(trust, tree, data.flags) }
    }
    Section(title = "Shared folders") {
        SwitchRow("Allow remote browsing", "Only PCs you enable below can see a folder.", state.enabled,
            { on -> save { trust.changeSharing { it.copy(enabled = on) } } }, enabled = !busy)
        state.folders.forEach { folder ->
            key(folder.tree) {
                val tree = Uri.parse(folder.tree)
                val rights by produceState<Pair<String, Boolean>?>(null, refresh, tree) {
                    value = withContext(Dispatchers.IO) {
                        runCatching {
                            require(trees.granted(tree, false))
                            trees.inspect(tree) to trees.granted(tree, true)
                        }.getOrDefault("" to false)
                    }
                }
                fun update(change: (FolderShare) -> FolderShare) = save {
                    trust.changeSharing { old ->
                        old.copy(folders = old.folders.map { if (it.tree == folder.tree) change(it) else it })
                    }
                }
                RowDivider()
                var label by remember(folder.label) { mutableStateOf(folder.label) }
                Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedTextField(label, { label = it }, label = { Text("Shared as") }, singleLine = true,
                        modifier = Modifier.fillMaxWidth())
                    if (label != folder.label) SecondaryButton("Save label", enabled = !busy && label.isNotBlank(),
                        onClick = { val name = label.trim(); update { it.copy(label = name) } })
                    StatusLabel(when (val name = rights?.first) {
                        null -> "Checking folder…"
                        "" -> "Unavailable. Revoke and pick this folder again."
                        else -> name
                    }, if (rights?.first == "") Tone.DANGER else Tone.NEUTRAL)
                }
                for (pc in pcs) {
                    val mode = folder.access[pc.id]
                    SwitchRow(pc.name, when (mode) {
                        null -> "No access"
                        false -> "Read only"
                        true -> "Read and write"
                    }, mode != null, { on ->
                        update { it.copy(access = if (on) it.access + (pc.id to false) else it.access - pc.id) }
                    }, enabled = !busy && (mode != null || !rights?.first.isNullOrEmpty()))
                    if (mode != null) SwitchRow("Allow changes", "Includes uploading and permanent deletion.",
                        mode, { write -> update { it.copy(access = it.access + (pc.id to write)) } },
                        enabled = !busy && (mode || rights?.second == true))
                }
                Row(Modifier.padding(horizontal = 8.dp)) {
                    QuietButton("Revoke folder", onClick = { save {
                        trust.changeSharing { old -> old.copy(folders = old.folders.filterNot { it.tree == folder.tree }) }
                        trees.release(tree)
                    } })
                }
            }
        }
        RowDivider()
        Row(Modifier.padding(16.dp)) {
            SecondaryButton("Add local folder", enabled = !busy && state.folders.size < 32, onClick = {
                picker.launch(Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).putExtra(Intent.EXTRA_LOCAL_ONLY, true)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                        Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION or Intent.FLAG_GRANT_PREFIX_URI_PERMISSION))
            })
        }
        note?.let { SectionText(it) }
    }
}
