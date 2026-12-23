package io.github.hellcatxyz.openlink.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.hellcatxyz.openlink.permissions.AppPermission
import io.github.hellcatxyz.openlink.ui.components.Banner
import io.github.hellcatxyz.openlink.ui.components.IconTile
import io.github.hellcatxyz.openlink.ui.components.QuietButton
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.Tone
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme

@Composable
fun HomeScreen(onOpenSettings: () -> Unit, onOpenPermissions: () -> Unit) {
    val permissions = rememberPermissionStates()
    ScreenScaffold(
        title = "OpenLink",
        onBack = null,
        actions = {
            IconButton(onClick = onOpenSettings) {
                Icon(HugeIcons.Settings, contentDescription = "Settings")
            }
        },
    ) {
        if (permissions[AppPermission.LOCAL_NETWORK] == false) {
            Banner(
                title = "Local network access is off",
                body = "Android blocks connections to your PC until you allow it.",
                tone = Tone.WARNING,
                icon = HugeIcons.Alert,
                action = { QuietButton("Review permissions", onClick = onOpenPermissions) },
            )
        }
        Column(Modifier.padding(top = 40.dp, start = 4.dp, end = 4.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            IconTile(HugeIcons.Computer)
            Spacer(Modifier.height(4.dp))
            Text("Not paired with a PC", style = MaterialTheme.typography.titleLarge)
            Text(
                "Open OpenLink on your Windows PC and select Add device to show a pairing code.",
                style = MaterialTheme.typography.bodyLarge,
                color = OpenLinkTheme.colors.textSecondary,
            )
        }
    }
}
