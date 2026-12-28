package io.github.hellcatxyz.openlink.ui.screens

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.ui.components.PrimaryButton
import io.github.hellcatxyz.openlink.ui.components.QuietButton
import io.github.hellcatxyz.openlink.ui.components.RowDivider
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.components.StatusRow
import io.github.hellcatxyz.openlink.ui.components.SwitchRow
import io.github.hellcatxyz.openlink.ui.components.Tone
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons

@Composable
internal fun GalleryAccessScreen(app: OpenLinkApplication, onBack: () -> Unit) {
    val context = LocalContext.current
    val entries by app.trust.pcs.collectAsStateWithLifecycle()
    val pc = entries.firstOrNull()
    val access = app.connections.galleryAccess
    val revision by access.changes.collectAsStateWithLifecycle()
    val scope = remember(revision) { access.current() }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        access.refresh(selectionChanged = true)
    }
    val enabled = pc?.permissions?.shareGallery == true

    ScreenScaffold(title = "Gallery access", onBack = onBack) {
        if (pc != null) {
            Section(title = pc.name) {
                SwitchRow(
                    title = "Allow gallery access",
                    subtitle = "This PC can browse, view and request downloads of media you allow Android to share.",
                    checked = enabled,
                    onCheckedChange = { on ->
                        val saved = app.connections.setPermissions { it.copy(shareGallery = on) }
                        if (on && saved && !access.current().available) launcher.launch(access.permissions())
                    },
                    icon = HugeIcons.View,
                )
                RowDivider()
                val coverage = when {
                    !enabled -> "Off"
                    scope.photos && scope.videos -> "All photos and videos"
                    scope.selected -> "Selected photos and videos"
                    scope.photos -> "Photos only"
                    scope.videos -> "Videos only"
                    else -> "Permission required"
                }
                StatusRow(
                    title = "Android access",
                    status = coverage,
                    tone = if (enabled && scope.available) Tone.SUCCESS else Tone.NEUTRAL,
                    icon = HugeIcons.Info,
                )
                if (enabled && !(scope.photos && scope.videos)) {
                    PrimaryButton(
                        if (scope.available) "Change media selection" else "Allow Android media access",
                        onClick = { launcher.launch(access.permissions()) },
                    )
                }
                if (enabled) {
                    QuietButton("Open Android app settings", onClick = {
                        context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}")))
                    })
                }
            }
        }
    }
}
