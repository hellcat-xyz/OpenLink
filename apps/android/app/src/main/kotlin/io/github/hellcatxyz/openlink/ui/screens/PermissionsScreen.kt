package io.github.hellcatxyz.openlink.ui.screens

import android.app.Activity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.hellcatxyz.openlink.permissions.AppPermission
import io.github.hellcatxyz.openlink.permissions.openAppSettings
import io.github.hellcatxyz.openlink.ui.components.QuietButton
import io.github.hellcatxyz.openlink.ui.components.RowDivider
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme

/** Permission states that refresh whenever the screen resumes (the user may change them in Settings). */
@Composable
fun rememberPermissionStates(): Map<AppPermission, Boolean> {
    val context = LocalContext.current
    var version by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(Unit) {
        version++
        onPauseOrDispose {}
    }
    return remember(version) { AppPermission.entries.associateWith { it.isGranted(context) } }
}

/** One permission with its reason and an Allow or Open settings action. */
@Composable
fun PermissionRow(permission: AppPermission, granted: Boolean, onChanged: () -> Unit) {
    val context = LocalContext.current
    // Requests the system has stopped showing (denied twice) are sent to the app's settings page.
    val asked = remember { mutableStateMapOf<AppPermission, Boolean>() }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        asked[permission] = true
        onChanged()
    }
    val activity = context as? Activity
    val blocked = asked[permission] == true && !granted &&
        activity?.shouldShowRequestPermissionRationale(permission.manifestName) == false
    Row(
        Modifier
            .fillMaxWidth()
            .padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        verticalAlignment = Alignment.Top,
    ) {
        Icon(
            if (granted) HugeIcons.Check else permissionIcon(permission),
            contentDescription = null,
            tint = if (granted) OpenLinkTheme.colors.success else OpenLinkTheme.colors.textSecondary,
            modifier = Modifier
                .padding(top = 2.dp)
                .size(22.dp),
        )
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                permission.title + if (permission.required) "" else " (optional)",
                style = MaterialTheme.typography.bodyLarge,
            )
            Text(permission.reason, style = MaterialTheme.typography.bodyMedium, color = OpenLinkTheme.colors.textSecondary)
            if (granted) {
                Text("Allowed", style = MaterialTheme.typography.labelMedium, color = OpenLinkTheme.colors.success)
            }
        }
        if (!granted) {
            if (blocked) {
                QuietButton("Settings", onClick = { openAppSettings(context) })
            } else {
                QuietButton("Allow", onClick = { launcher.launch(permission.manifestName) })
            }
        }
    }
}

fun permissionIcon(permission: AppPermission) = when (permission) {
    AppPermission.LOCAL_NETWORK -> HugeIcons.Wifi
    AppPermission.NOTIFICATIONS -> HugeIcons.Notification
    AppPermission.CAMERA -> HugeIcons.Camera
}

@Composable
fun PermissionsScreen(onBack: () -> Unit) {
    val context = LocalContext.current
    val states = rememberPermissionStates()
    var refresh by remember { mutableIntStateOf(0) }
    val current = remember(states, refresh) { AppPermission.entries.associateWith { it.isGranted(context) } }
    ScreenScaffold(title = "Permissions", onBack = onBack) {
        Text(
            "OpenLink asks only for what its current features use. You can change these at any time in Android Settings.",
            style = MaterialTheme.typography.bodyMedium,
            color = OpenLinkTheme.colors.textSecondary,
            modifier = Modifier.padding(horizontal = 4.dp),
        )
        Section(title = null) {
            val applicable = AppPermission.entries.filter { it.applies }
            applicable.forEachIndexed { index, permission ->
                if (index > 0) RowDivider()
                PermissionRow(permission, current.getValue(permission), onChanged = { refresh++ })
            }
        }
        QuietButton("Open Android settings for OpenLink", onClick = { openAppSettings(context) })
    }
}
