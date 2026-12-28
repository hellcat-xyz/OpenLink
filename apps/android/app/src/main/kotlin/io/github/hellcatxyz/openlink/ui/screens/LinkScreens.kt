package io.github.hellcatxyz.openlink.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.connection.PairingState
import io.github.hellcatxyz.openlink.ui.components.Banner
import io.github.hellcatxyz.openlink.ui.components.IconTile
import io.github.hellcatxyz.openlink.ui.components.ListRow
import io.github.hellcatxyz.openlink.ui.components.PrimaryButton
import io.github.hellcatxyz.openlink.ui.components.QuietButton
import io.github.hellcatxyz.openlink.ui.components.RowDivider
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.SecondaryButton
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.components.StatusLabel
import io.github.hellcatxyz.openlink.ui.components.Tone
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme

@Composable
fun PairingScreen(state: PairingState, onCancel: () -> Unit, onDone: () -> Unit, onRetry: () -> Unit) {
    ScreenScaffold(title = "Pair with PC", onBack = if (state is PairingState.Verify || state is PairingState.Connecting) onCancel else onDone) {
        Spacer(Modifier.height(16.dp))
        when (state) {
            is PairingState.Connecting, PairingState.Idle -> Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                CircularProgressIndicator(Modifier.size(28.dp), strokeWidth = 2.5.dp)
                Text("Connecting to ${(state as? PairingState.Connecting)?.pcName ?: "your PC"}", style = MaterialTheme.typography.titleLarge)
                Text("Checking that it is the PC from the code…", style = MaterialTheme.typography.bodyLarge, color = OpenLinkTheme.colors.textSecondary)
                QuietButton("Cancel", onClick = onCancel)
            }
            is PairingState.Verify -> Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                Text("Compare the code", style = MaterialTheme.typography.headlineSmall)
                Text(
                    "${state.pcName} shows a code. Confirm on the PC only if it matches this one.",
                    style = MaterialTheme.typography.bodyLarge,
                    color = OpenLinkTheme.colors.textSecondary,
                )
                Surface(
                    shape = MaterialTheme.shapes.medium,
                    color = MaterialTheme.colorScheme.surfaceContainer,
                    modifier = Modifier
                        .fillMaxWidth()
                        .semantics { contentDescription = "Verification code ${state.sas.replace(" ", "").toCharArray().joinToString(" ")}" },
                ) {
                    Text(
                        state.sas,
                        fontSize = 40.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = 3.sp,
                        modifier = Modifier.padding(vertical = 24.dp).fillMaxWidth(),
                        textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                        style = MaterialTheme.typography.headlineSmall.copy(fontFeatureSettings = "tnum"),
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    Text("Waiting for confirmation on the PC", style = MaterialTheme.typography.bodyMedium, color = OpenLinkTheme.colors.textSecondary)
                }
                SecondaryButton("Codes don’t match, cancel", onClick = onCancel, modifier = Modifier.fillMaxWidth())
            }
            is PairingState.Done -> Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                IconTile(HugeIcons.Check, tint = OpenLinkTheme.colors.success, size = 52)
                Text("Paired with ${state.pcName}", style = MaterialTheme.typography.headlineSmall)
                Text(
                    "OpenLink connects whenever this phone and the PC share a network.",
                    style = MaterialTheme.typography.bodyLarge,
                    color = OpenLinkTheme.colors.textSecondary,
                )
                PrimaryButton("Done", onClick = onDone, modifier = Modifier.fillMaxWidth())
            }
            is PairingState.Failed -> Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Banner(state.title, state.detail, Tone.DANGER, HugeIcons.Alert)
                PrimaryButton("Scan again", onClick = onRetry, modifier = Modifier.fillMaxWidth())
                QuietButton("Close", onClick = onDone)
            }
        }
    }
}

@Composable
fun ManualAddressScreen(onBack: () -> Unit, onSubmit: (String) -> Boolean) {
    var text by remember { mutableStateOf("") }
    var invalid by remember { mutableStateOf(false) }
    ScreenScaffold(title = "Enter PC address", onBack = onBack) {
        Text(
            "Use this if your PC is not found automatically. " +
                "The PC shows its address in OpenLink › Settings › Connection.",
            style = MaterialTheme.typography.bodyLarge,
            color = OpenLinkTheme.colors.textSecondary,
            modifier = Modifier.padding(horizontal = 4.dp),
        )
        OutlinedTextField(
            value = text,
            onValueChange = {
                text = it
                invalid = false
            },
            label = { Text("Address and port") },
            placeholder = { Text("192.168.1.20:4716") },
            singleLine = true,
            isError = invalid,
            supportingText = { if (invalid) Text("Enter an IP address and port, like 192.168.1.20:4716") },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { if (onSubmit(text)) onBack() else invalid = true }),
            modifier = Modifier.fillMaxWidth(),
        )
        Text(
            "The PC is still verified by its key; a wrong address only fails to connect.",
            style = MaterialTheme.typography.bodySmall,
            color = OpenLinkTheme.colors.textMuted,
            modifier = Modifier.padding(horizontal = 4.dp),
        )
        PrimaryButton("Connect", onClick = { if (onSubmit(text)) onBack() else invalid = true }, modifier = Modifier.fillMaxWidth())
    }
}

private fun statusOf(state: LinkState): Pair<String, Tone> = when (state) {
    is LinkState.Connected -> "Connected" to Tone.SUCCESS
    is LinkState.Connecting -> "Connecting to ${state.address}" to Tone.ACCENT
    is LinkState.Discovering -> "Looking for the PC on this network" to Tone.ACCENT
    is LinkState.Reconnecting -> "${state.problem.message}. Retrying" to Tone.WARNING
    is LinkState.PermissionRequired -> "Local network access needed" to Tone.WARNING
    is LinkState.Paused -> (if (state.byPc) "Disconnected from the PC" else "Disconnected") to Tone.NEUTRAL
    is LinkState.Refused -> "The PC no longer accepts this phone" to Tone.DANGER
    LinkState.NotPaired -> "Not paired" to Tone.NEUTRAL
    is LinkState.IdentityUnavailable -> "Cannot connect" to Tone.DANGER
}

/** Feature rows on Home, each with a summary of its real state. */
class HomeFeatures(
    val notifications: String,
    val clipboard: String,
    val files: String,
    val onNotifications: () -> Unit,
    val onClipboard: () -> Unit,
    val onFiles: () -> Unit,
    val screen: String,
    val onScreen: () -> Unit,
    val gallery: String,
    val onGallery: () -> Unit,
    val webcam: String,
    val onWebcam: () -> Unit,
)

@Composable
fun HomeScreen(
    link: LinkState,
    onOpenSettings: () -> Unit,
    onOpenPermissions: () -> Unit,
    onPair: () -> Unit,
    onConnect: () -> Unit,
    onDisconnect: () -> Unit,
    onManual: () -> Unit,
    features: HomeFeatures? = null,
) {
    val permissions = rememberPermissionStates()
    ScreenScaffold(
        title = "OpenLink",
        onBack = null,
        actions = {
            IconButton(onClick = onOpenSettings) { Icon(HugeIcons.Settings, contentDescription = "Settings") }
        },
    ) {
        if (permissions[io.github.hellcatxyz.openlink.permissions.AppPermission.LOCAL_NETWORK] == false) {
            Banner(
                title = "Local network access is off",
                body = "Android blocks connections to your PC until you allow it.",
                tone = Tone.WARNING,
                icon = HugeIcons.Alert,
                action = { QuietButton("Review permissions", onClick = onOpenPermissions) },
            )
        }
        when (link) {
            LinkState.NotPaired -> Column(Modifier.padding(top = 32.dp, start = 4.dp, end = 4.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                IconTile(HugeIcons.Computer)
                Spacer(Modifier.height(4.dp))
                Text("Not paired with a PC", style = MaterialTheme.typography.titleLarge)
                Text(
                    "Open OpenLink on your Windows PC and select Pair a device to show a code.",
                    style = MaterialTheme.typography.bodyLarge,
                    color = OpenLinkTheme.colors.textSecondary,
                )
                Spacer(Modifier.height(12.dp))
                PrimaryButton("Pair with a PC", onClick = onPair, modifier = Modifier.fillMaxWidth())
            }
            is LinkState.IdentityUnavailable -> Banner("This phone's identity is unavailable", link.reason + " Restart the phone; if this persists, reinstall OpenLink and pair again.", Tone.DANGER, HugeIcons.Alert)
            else -> {
                val pc = when (link) {
                    is LinkState.Connected -> link.pc
                    is LinkState.Connecting -> link.pc
                    is LinkState.Discovering -> link.pc
                    is LinkState.Reconnecting -> link.pc
                    is LinkState.PermissionRequired -> link.pc
                    is LinkState.Paused -> link.pc
                    is LinkState.Refused -> link.pc
                    LinkState.NotPaired, is LinkState.IdentityUnavailable -> null
                }
                val (status, tone) = statusOf(link)
                Section(title = null) {
                    Row(Modifier.padding(16.dp), horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                        IconTile(HugeIcons.Computer, tint = MaterialTheme.colorScheme.onSurface)
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(pc?.name ?: "PC", style = MaterialTheme.typography.titleLarge)
                            StatusLabel(status, tone)
                        }
                    }
                    if (link is LinkState.Connected) {
                        RowDivider()
                        ListRow(title = "Address", subtitle = link.address, icon = HugeIcons.Router)
                        RowDivider()
                        ListRow(title = "Always shared with this PC", subtitle = "Device name, model, Android version, battery level and charging state", icon = HugeIcons.Battery)
                    }
                }
                if (features != null) {
                    Section(title = "Features") {
                        ListRow(
                            title = "Notifications",
                            subtitle = features.notifications,
                            icon = HugeIcons.Notification,
                            onClick = features.onNotifications,
                            trailing = { Icon(HugeIcons.ArrowRight, null, tint = OpenLinkTheme.colors.textMuted) },
                        )
                        RowDivider()
                        ListRow(
                            title = "Clipboard",
                            subtitle = features.clipboard,
                            icon = HugeIcons.Clipboard,
                            onClick = features.onClipboard,
                            trailing = { Icon(HugeIcons.ArrowRight, null, tint = OpenLinkTheme.colors.textMuted) },
                        )
                        RowDivider()
                        ListRow(
                            title = "Files",
                            subtitle = features.files,
                            icon = HugeIcons.Folder,
                            onClick = features.onFiles,
                            trailing = { Icon(HugeIcons.ArrowRight, null, tint = OpenLinkTheme.colors.textMuted) },
                        )
                        RowDivider()
                        ListRow(
                            title = "Screen sharing",
                            subtitle = features.screen,
                            icon = HugeIcons.View,
                            onClick = features.onScreen,
                            trailing = { Icon(HugeIcons.ArrowRight, null, tint = OpenLinkTheme.colors.textMuted) },
                        )
                        RowDivider()
                        ListRow(
                            title = "Gallery access",
                            subtitle = features.gallery,
                            icon = HugeIcons.View,
                            onClick = features.onGallery,
                            trailing = { Icon(HugeIcons.ArrowRight, null, tint = OpenLinkTheme.colors.textMuted) },
                        )
                        RowDivider()
                        ListRow(title = "Webcam", subtitle = features.webcam, icon = HugeIcons.View,
                            onClick = features.onWebcam,
                            trailing = { Icon(HugeIcons.ArrowRight, null, tint = OpenLinkTheme.colors.textMuted) })
                    }
                }
                when (link) {
                    is LinkState.Connected -> SecondaryButton("Disconnect", onClick = onDisconnect, modifier = Modifier.fillMaxWidth())
                    is LinkState.Paused -> PrimaryButton("Connect", onClick = onConnect, modifier = Modifier.fillMaxWidth())
                    is LinkState.Refused -> {
                        Banner("Pair again to reconnect", "The PC refused this phone several times; it may have been removed there.", Tone.DANGER, HugeIcons.Unlink)
                        PrimaryButton("Pair with a PC", onClick = onPair, modifier = Modifier.fillMaxWidth())
                    }
                    is LinkState.Reconnecting -> {
                        SecondaryButton("Try now", onClick = onConnect, modifier = Modifier.fillMaxWidth())
                        QuietButton("Enter the PC's address", onClick = onManual)
                    }
                    is LinkState.PermissionRequired -> PrimaryButton("Allow local network access", onClick = onOpenPermissions, modifier = Modifier.fillMaxWidth())
                    is LinkState.Connecting, is LinkState.Discovering, LinkState.NotPaired, is LinkState.IdentityUnavailable -> {}
                }
            }
        }
    }
}
