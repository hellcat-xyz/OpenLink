package io.github.hellcatxyz.openlink.ui.screens

import android.Manifest
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.NotFoundException
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import io.github.hellcatxyz.openlink.core.pairing.QrError
import io.github.hellcatxyz.openlink.core.pairing.QrPayload
import io.github.hellcatxyz.openlink.permissions.AppPermission
import io.github.hellcatxyz.openlink.permissions.openAppSettings
import io.github.hellcatxyz.openlink.ui.components.Banner
import io.github.hellcatxyz.openlink.ui.components.PrimaryButton
import io.github.hellcatxyz.openlink.ui.components.QuietButton
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.Tone
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme
import java.util.concurrent.Executors

/** Decodes QR codes from camera frames on-device with ZXing; no network, no Play Services. */
private class QrAnalyzer(private val onText: (String) -> Unit) : ImageAnalysis.Analyzer {
    private val reader = MultiFormatReader().apply {
        setHints(mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE), DecodeHintType.TRY_HARDER to true))
    }

    override fun analyze(image: ImageProxy) {
        try {
            val plane = image.planes[0]
            val buffer = plane.buffer
            val data = ByteArray(buffer.remaining()).also { buffer.get(it) }
            val source = PlanarYUVLuminanceSource(data, plane.rowStride, image.height, 0, 0, image.width, image.height, false)
            val result = reader.decodeWithState(BinaryBitmap(HybridBinarizer(source)))
            onText(result.text)
        } catch (e: NotFoundException) {
            // No code in this frame.
        } catch (e: RuntimeException) {
            // Unreadable frame.
        } finally {
            reader.reset()
            image.close()
        }
    }
}

@Composable
fun ScannerScreen(onBack: () -> Unit, onScanned: (QrPayload) -> Unit) {
    val context = LocalContext.current
    var granted by remember { mutableStateOf(AppPermission.CAMERA.isGranted(context)) }
    var denied by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        granted = it
        denied = !it
    }
    LaunchedEffect(Unit) {
        if (!granted) launcher.launch(Manifest.permission.CAMERA)
    }
    ScreenScaffold(title = "Scan pairing code", onBack = onBack) {
        Text(
            "On your PC, open OpenLink and select Pair a device. Point the camera at the code.",
            style = MaterialTheme.typography.bodyLarge,
            color = OpenLinkTheme.colors.textSecondary,
            modifier = Modifier.padding(horizontal = 4.dp),
        )
        if (granted) {
            CameraPreview(
                onText = { text ->
                    when (val parsed = QrPayload.parse(text)) {
                        is QrPayload.Result.Ok -> onScanned(parsed.payload)
                        is QrPayload.Result.Failed -> error = when (parsed.error) {
                            QrError.NOT_OPENLINK -> "This is not an OpenLink pairing code."
                            QrError.UNSUPPORTED_VERSION -> "This code is from a newer OpenLink version. Update OpenLink on this phone."
                            QrError.MALFORMED -> "The code could not be read completely. Try again."
                        }
                    }
                },
            )
            error?.let { Banner(it, null, Tone.WARNING, HugeIcons.Alert) }
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Banner(
                    title = "Camera access is needed to scan",
                    body = "OpenLink uses the camera only on this screen, to read the code shown on your PC.",
                    tone = Tone.WARNING,
                    icon = HugeIcons.Camera,
                )
                if (denied) {
                    QuietButton("Open Android settings", onClick = { openAppSettings(context) })
                }
                PrimaryButton("Allow camera", onClick = { launcher.launch(Manifest.permission.CAMERA) }, modifier = Modifier.fillMaxWidth())
            }
        }
    }
}

@Composable
private fun CameraPreview(onText: (String) -> Unit) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val executor = remember { Executors.newSingleThreadExecutor() }
    var delivered by remember { mutableStateOf(false) }
    DisposableEffect(Unit) { onDispose { executor.shutdown() } }
    Box(
        Modifier
            .fillMaxWidth()
            .aspectRatio(1f)
            .clip(RoundedCornerShape(16.dp))
            .border(1.dp, OpenLinkTheme.colors.border, RoundedCornerShape(16.dp)),
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                val view = PreviewView(ctx).apply { scaleType = PreviewView.ScaleType.FILL_CENTER }
                val providerFuture = ProcessCameraProvider.getInstance(ctx)
                providerFuture.addListener({
                    val provider = providerFuture.get()
                    val preview = Preview.Builder().build().also { it.surfaceProvider = view.surfaceProvider }
                    val analysis = ImageAnalysis.Builder()
                        .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                        .build()
                    analysis.setAnalyzer(executor, QrAnalyzer { text ->
                        ContextCompat.getMainExecutor(ctx).execute {
                            if (!delivered && text.startsWith("openlink:")) {
                                delivered = true
                                provider.unbindAll()
                            }
                            onText(text)
                        }
                    })
                    provider.unbindAll()
                    provider.bindToLifecycle(lifecycleOwner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
                }, ContextCompat.getMainExecutor(ctx))
                view
            },
        )
        Box(
            Modifier
                .fillMaxSize()
                .padding(48.dp)
                .border(2.dp, Color.White.copy(alpha = 0.85f), RoundedCornerShape(12.dp)),
        )
    }
}
