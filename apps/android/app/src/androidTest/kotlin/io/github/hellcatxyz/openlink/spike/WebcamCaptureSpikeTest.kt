package io.github.hellcatxyz.openlink.spike

import android.Manifest
import android.annotation.SuppressLint
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.MainActivity
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Development-only Camera2 -> MediaCodec feasibility experiment.
 * Run explicitly on an emulator configured with synthetic cameras.
 * Frames never leave the encoder, are not saved, and are not logged.
 */
@RunWith(AndroidJUnit4::class)
class WebcamCaptureSpikeTest {
    @Test
    fun cameraSurfaceProducesH264AndCanBeReopened() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        assumeTrue("explicit synthetic emulator test only",
            InstrumentationRegistry.getArguments().getString("webcamSpike") == "synthetic" &&
                (Build.FINGERPRINT.contains("generic", ignoreCase = true) || Build.MODEL.startsWith("sdk_gphone")))
        check(instrumentation.targetContext.checkSelfPermission(Manifest.permission.CAMERA) == android.content.pm.PackageManager.PERMISSION_GRANTED) { "Grant CAMERA on the synthetic emulator first" }
        val manager = instrumentation.targetContext.getSystemService(CameraManager::class.java)
        ActivityScenario.launch(MainActivity::class.java).use {
            val cameras = manager.cameraIdList.map { id ->
                id to manager.getCameraCharacteristics(id)
            }
            assertTrue("no cameras", cameras.isNotEmpty())
            // Exercise one camera per facing, reopening each to check lifecycle.
            val distinct = cameras.distinctBy { it.second.get(CameraCharacteristics.LENS_FACING) }
            for ((id, characteristics) in distinct) {
                repeat(2) { capture(manager, id, characteristics) }
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun capture(manager: CameraManager, id: String, characteristics: CameraCharacteristics) {
        val sizes = requireNotNull(characteristics.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP))
            .getOutputSizes(MediaCodec::class.java).orEmpty()
        val encoders = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            .filter { it.isEncoder && it.supportedTypes.any { type -> type.equals("video/avc", true) } }
            .sortedByDescending { it.isHardwareAccelerated }
        val selected = listOf(1280 to 720, 640 to 480).firstNotNullOfOrNull { (w, h) ->
            if (sizes.none { it.width == w && it.height == h }) null
            else encoders.firstOrNull { info ->
                val caps = info.getCapabilitiesForType("video/avc")
                MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface in caps.colorFormats &&
                    caps.videoCapabilities?.areSizeAndRateSupported(w, h, 30.0) == true
            }?.let { Triple(w, h, it) }
        } ?: error("No common camera/AVC surface format for camera $id")
        val (width, height, info) = selected
        val thread = HandlerThread("webcam-spike").apply { start() }
        val handler = Handler(thread.looper)
        val camera = AtomicReference<CameraDevice>()
        val session = AtomicReference<CameraCaptureSession>()
        val failure = AtomicReference<String>()
        val opened = CountDownLatch(1)
        val configured = CountDownLatch(1)
        val stopped = AtomicBoolean(false)
        var codec: MediaCodec? = null
        var surface: Surface? = null
        try {
            val encoder = MediaCodec.createByCodecName(info.name).also { codec = it }
            encoder.configure(MediaFormat.createVideoFormat("video/avc", width, height).apply {
                setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
                setInteger(MediaFormat.KEY_BIT_RATE, 2_000_000)
                setInteger(MediaFormat.KEY_FRAME_RATE, 30)
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
                setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
            }, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            val input = encoder.createInputSurface().also { surface = it }
            encoder.start()
            manager.openCamera(id, object : CameraDevice.StateCallback() {
                override fun onOpened(device: CameraDevice) {
                    camera.set(device)
                    if (stopped.get()) camera.getAndSet(null)?.close()
                    opened.countDown()
                }
                override fun onDisconnected(device: CameraDevice) {
                    failure.set("camera disconnected")
                    device.close()
                    opened.countDown()
                    configured.countDown()
                }
                override fun onError(device: CameraDevice, error: Int) {
                    failure.set("camera error $error")
                    device.close()
                    opened.countDown()
                    configured.countDown()
                }
            }, handler)
            assertTrue("camera open timeout", opened.await(10, TimeUnit.SECONDS))
            check(failure.get() == null) { failure.get().orEmpty() }
            val device = requireNotNull(camera.get())
            // This overload is supported throughout OpenLink's API 29+ range.
            @Suppress("DEPRECATION")
            device.createCaptureSession(listOf(input), object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(value: CameraCaptureSession) {
                    session.set(value)
                    if (stopped.get()) {
                        session.getAndSet(null)?.close()
                    } else {
                        try {
                            val request = device.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                                addTarget(input)
                                characteristics.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
                                    ?.firstOrNull { it.lower == 30 && it.upper == 30 }
                                    ?.let { set(android.hardware.camera2.CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it) }
                            }
                            value.setRepeatingRequest(request.build(), null, handler)
                        } catch (e: Exception) {
                            failure.set("capture request: ${e.javaClass.simpleName}")
                        }
                    }
                    configured.countDown()
                }
                override fun onConfigureFailed(value: CameraCaptureSession) {
                    value.close()
                    failure.set("capture session rejected")
                    configured.countDown()
                }
            }, handler)
            assertTrue("session setup timeout", configured.await(10, TimeUnit.SECONDS))
            check(failure.get() == null) { failure.get().orEmpty() }

            val buffer = MediaCodec.BufferInfo()
            val start = SystemClock.elapsedRealtime()
            var pictures = 0
            var keys = 0
            var config = false
            var lastPts = Long.MIN_VALUE
            var bytes = 0L
            while (SystemClock.elapsedRealtime() - start < 8_000 && pictures < 45) {
                check(failure.get() == null) { failure.get().orEmpty() }
                val index = encoder.dequeueOutputBuffer(buffer, 100_000)
                if (index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                    val format = encoder.outputFormat
                    config = format.containsKey("csd-0") && format.containsKey("csd-1")
                } else if (index >= 0) {
                    try {
                        if (buffer.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                            config = config || buffer.size > 0
                        } else if (buffer.size > 0) {
                            assertTrue("oversized access unit", buffer.size <= 2 * 1024 * 1024)
                            assertTrue("timestamps must increase", buffer.presentationTimeUs > lastPts)
                            lastPts = buffer.presentationTimeUs
                            pictures++
                            bytes += buffer.size
                            if (buffer.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0) keys++
                        }
                    } finally {
                        encoder.releaseOutputBuffer(index, false)
                    }
                }
            }
            val elapsed = SystemClock.elapsedRealtime() - start
            assertTrue("missing AVC config", config)
            assertTrue("too few camera frames: $pictures", pictures >= 20)
            assertTrue("no keyframe", keys > 0)
            Log.i("OpenLinkWebcamSpike", "camera=$id facing=${characteristics.get(CameraCharacteristics.LENS_FACING)} " +
                "format=${width}x$height codec=${info.name} hardware=${info.isHardwareAccelerated} " +
                "frames=$pictures keyframes=$keys elapsedMs=$elapsed encodedBytes=$bytes")
        } finally {
            stopped.set(true)
            session.getAndSet(null)?.close()
            camera.getAndSet(null)?.close()
            thread.quitSafely()
            thread.join(5_000)
            try {
                codec?.stop()
            } finally {
                try { codec?.release() } finally { surface?.release() }
            }
            assertTrue("capture callback thread did not terminate", !thread.isAlive)
        }
    }
}
