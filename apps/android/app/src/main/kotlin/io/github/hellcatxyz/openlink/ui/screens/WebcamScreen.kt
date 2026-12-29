package io.github.hellcatxyz.openlink.ui.screens

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.ui.components.*
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.webcam.WebcamUi

@Composable
fun WebcamScreen(app: OpenLinkApplication, onBack: () -> Unit) {
    val context = LocalContext.current
    val pcs by app.trust.pcs.collectAsStateWithLifecycle()
    val effective by app.connections.effective.collectAsStateWithLifecycle()
    val state by app.webcam.state.collectAsStateWithLifecycle()
    var permissionRequest by remember { mutableStateOf<String?>(null) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        permissionRequest?.let { if (granted) app.webcam.consent(it) else app.webcam.stop(it) }
        permissionRequest = null
    }
    ScreenScaffold(title = "Webcam", onBack = onBack) {
        Section(title = pcs.firstOrNull()?.name ?: "PC") {
            SwitchRow(title = "Allow camera requests",
                subtitle = "Every session needs your explicit approval. Turning this off stops the camera.",
                checked = pcs.firstOrNull()?.permissions?.shareWebcam == true,
                onCheckedChange = { enabled ->
                    if (!enabled) app.webcam.stop()
                    app.connections.setPermissions { it.copy(shareWebcam = enabled) }
                }, icon = HugeIcons.View)
            RowDivider()
            StatusRow(title = "Availability", status = if (effective.webcam) "Ready" else "Off or unavailable",
                tone = if (effective.webcam) Tone.SUCCESS else Tone.NEUTRAL, icon = HugeIcons.Info)
        }
        when (val s = state) {
            is WebcamUi.Requested -> Section(title = "Camera request") {
                SectionText("${s.name} wants to use your ${if (s.front) "front" else "rear"} camera. Only approve if you want to share live video.")
                SectionText("The PC may adjust supported zoom, exposure and flashlight settings while this session is active.")
                s.mode?.let { index ->
                    SectionText("Requested quality: ${listOf(480, 720, 1080)[index / 3]}p, up to ${listOf(24, 30, 60)[index % 3]} fps.")
                }
                PrimaryButton("Allow this session", onClick = {
                    if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED)
                        app.webcam.consent(s.stream)
                    else { permissionRequest = s.stream; permission.launch(Manifest.permission.CAMERA) }
                })
                QuietButton("Decline", onClick = { app.webcam.stop(s.stream) })
            }
            WebcamUi.Starting, WebcamUi.Active -> Section(title = "Camera session") {
                StatusRow(title = "Status", status = if (s == WebcamUi.Starting) "Starting" else "Active",
                    tone = Tone.ACCENT, icon = HugeIcons.View)
                PrimaryButton("Stop camera", onClick = { app.webcam.stop() })
            }
            WebcamUi.Ended -> SectionText("Camera session ended.")
            WebcamUi.Idle -> Unit
        }
        SectionText("Video is sent directly over the encrypted connection. No microphone, recording or cloud service.")
    }
}
