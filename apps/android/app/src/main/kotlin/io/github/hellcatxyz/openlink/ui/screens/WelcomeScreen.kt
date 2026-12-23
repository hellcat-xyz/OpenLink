package io.github.hellcatxyz.openlink.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.hellcatxyz.openlink.permissions.AppPermission
import io.github.hellcatxyz.openlink.ui.components.Banner
import io.github.hellcatxyz.openlink.ui.components.IconTile
import io.github.hellcatxyz.openlink.ui.components.PrimaryButton
import io.github.hellcatxyz.openlink.ui.components.RowDivider
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.components.Tone
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme

/** First run: what OpenLink does, then the permissions it needs to connect. */
@Composable
fun WelcomeScreen(onDone: () -> Unit) {
    val context = LocalContext.current
    var step by remember { mutableIntStateOf(0) }
    val states = rememberPermissionStates()
    var refresh by remember { mutableIntStateOf(0) }
    val current = remember(states, refresh) { AppPermission.entries.associateWith { it.isGranted(context) } }

    Column(
        Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .statusBarsPadding()
            .navigationBarsPadding()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 24.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Spacer(Modifier.height(32.dp))
        if (step == 0) {
            IconTile(HugeIcons.Link, tint = MaterialTheme.colorScheme.primary, size = 52)
            Text("Connect this phone with your PC", style = MaterialTheme.typography.headlineSmall)
            Text(
                "OpenLink links your phone and your Windows PC directly over your Wi-Fi network. " +
                    "There is no account, and nothing passes through a server.",
                style = MaterialTheme.typography.bodyLarge,
                color = OpenLinkTheme.colors.textSecondary,
            )
            Section(title = null) {
                StepRow("1", "Install OpenLink on your Windows PC.")
                RowDivider()
                StepRow("2", "On the PC, select Add device to show a QR code.")
                RowDivider()
                StepRow("3", "Scan it with this phone and confirm the code on both screens.")
            }
            Spacer(Modifier.height(8.dp))
            PrimaryButton("Continue", onClick = { step = 1 }, modifier = Modifier.fillMaxWidth())
        } else {
            IconTile(HugeIcons.Shield, tint = MaterialTheme.colorScheme.primary, size = 52)
            Text("Allow access", style = MaterialTheme.typography.headlineSmall)
            Text(
                "Android asks before an app may use the local network. The camera is requested later, when you scan a code.",
                style = MaterialTheme.typography.bodyLarge,
                color = OpenLinkTheme.colors.textSecondary,
            )
            Section(title = null) {
                val shown = listOf(AppPermission.LOCAL_NETWORK, AppPermission.NOTIFICATIONS).filter { it.applies }
                shown.forEachIndexed { index, permission ->
                    if (index > 0) RowDivider()
                    PermissionRow(permission, current.getValue(permission), onChanged = { refresh++ })
                }
            }
            if (!current.getValue(AppPermission.LOCAL_NETWORK)) {
                Banner(
                    title = "OpenLink cannot connect without local network access",
                    body = "You can continue and allow it later in Permissions.",
                    tone = Tone.WARNING,
                    icon = HugeIcons.Alert,
                )
            }
            Spacer(Modifier.height(8.dp))
            PrimaryButton("Done", onClick = onDone, modifier = Modifier.fillMaxWidth())
        }
    }
}

@Composable
private fun StepRow(number: String, text: String) {
    androidx.compose.foundation.layout.Row(
        Modifier.padding(horizontal = 16.dp, vertical = 14.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text(number, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
        Text(text, style = MaterialTheme.typography.bodyLarge)
    }
}
