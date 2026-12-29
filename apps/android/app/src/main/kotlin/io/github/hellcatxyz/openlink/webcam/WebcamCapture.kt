package io.github.hellcatxyz.openlink.webcam

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Rect
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraConstrainedHighSpeedCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.MediaCodec
import io.github.hellcatxyz.openlink.core.screen.RateController
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.view.Surface
import io.github.hellcatxyz.openlink.core.screen.FrameQueue
import io.github.hellcatxyz.openlink.core.screen.Offer
import io.github.hellcatxyz.openlink.core.screen.ScreenFrame
import io.github.hellcatxyz.openlink.core.webcam.WebcamPreface
import java.net.Socket
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import java.util.concurrent.atomic.AtomicIntegerArray
import kotlin.math.roundToInt
import javax.net.ssl.SSLSocket

/** One consented camera-to-AVC pipeline. Frames are never persisted or logged. */
internal class WebcamCapture(
    private val context: Context,
    private val stream: String,
    private val token: String,
    private val front: Boolean,
    private val requestedMode: Int?,
    private val allowed: () -> Boolean,
    private val ended: (WebcamCapture) -> Unit,
) {
    private val stopped = AtomicBoolean(false)
    private val tcp = AtomicReference<Socket>()
    private val camera = AtomicReference<CameraDevice>()
    private val session = AtomicReference<CameraCaptureSession>()
    private val queue = FrameQueue()
    private val keyframe = AtomicBoolean(false)
    private val congested = AtomicBoolean(false)
    private val failure = AtomicBoolean(false)
    // Fixed-size, latest-value mailbox. A flood cannot grow a command queue.
    private val adjustments = AtomicIntegerArray(intArrayOf(-1, -1, -1))
    @Volatile private var writeStarted = 0L

    fun connecting(socket: Socket) {
        tcp.set(socket)
        if (stopped.get() || !allowed()) runCatching { tcp.getAndSet(null)?.close() }
    }

    fun requestKeyframe() { keyframe.set(true) }

    fun adjust(control: Int, value: Int) {
        if (active() && control in 0..2 && value in 0..1000 && (control != 2 || value == 0 || value == 1000)) adjustments.set(control, value)
    }

    fun stop() {
        if (!stopped.compareAndSet(false, true)) return
        queue.close()
        runCatching { tcp.getAndSet(null)?.close() }
        runCatching { session.getAndSet(null)?.close() }
        runCatching { camera.getAndSet(null)?.close() }
    }

    fun start(socket: SSLSocket) {
        Thread({ run(socket) }, "openlink-webcam-capture").start()
    }

    private fun active(): Boolean = !stopped.get() && !failure.get() && allowed()

    @SuppressLint("MissingPermission")
    private fun run(socket: SSLSocket) {
        var thread: HandlerThread? = null
        var codec: MediaCodec? = null
        var surface: Surface? = null
        var writer: Thread? = null
        try {
            check(active())
            val manager = context.getSystemService(CameraManager::class.java)
            val modes = cameraModes(context, front)
            val mode = if (requestedMode != null) modes.firstOrNull { it.index == requestedMode }
                else modes.firstOrNull { it.index == 4 } ?: modes.firstOrNull { it.fps == 30 } ?: modes.firstOrNull()
            requireNotNull(mode) { "Requested camera mode unavailable" }
            val id = mode.camera
            val chars = manager.getCameraCharacteristics(id)
            val width = mode.size.width
            val height = mode.size.height
            val (encoder, input, info) = mode.startEncoder()
            codec = encoder
            surface = input
            val bitrateRange = info.getCapabilitiesForType("video/avc").videoCapabilities!!.bitrateRange
            val rate = RateController(bitrateRange.clamp(mode.bitrate), SystemClock::elapsedRealtime)
            val callbacks = HandlerThread("openlink-webcam-camera").apply { start() }.also { thread = it }
            val handler = Handler(callbacks.looper)
            val opened = CountDownLatch(1)
            val configured = CountDownLatch(1)
            val repeating = AtomicReference<CaptureRequest.Builder>()
            check(active())
            manager.openCamera(id, object : CameraDevice.StateCallback() {
                override fun onOpened(value: CameraDevice) {
                    camera.set(value)
                    if (!active()) runCatching { camera.getAndSet(null)?.close() }
                    opened.countDown()
                }
                override fun onDisconnected(value: CameraDevice) {
                    failure.set(true); value.close(); opened.countDown(); configured.countDown()
                }
                override fun onError(value: CameraDevice, error: Int) {
                    failure.set(true); value.close(); opened.countDown(); configured.countDown()
                }
            }, handler)
            check(waitFor(opened) && active())
            val device = requireNotNull(camera.get())
            val callback = object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(value: CameraCaptureSession) {
                    session.set(value)
                    if (!active()) runCatching { session.getAndSet(null)?.close() }
                    else runCatching {
                        val request = device.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                            addTarget(input)
                            set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, mode.range)
                            val modes = chars.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES)
                            if (modes?.contains(CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO) == true)
                                set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO)
                        }
                        if (mode.highSpeed) {
                            val fast = value as CameraConstrainedHighSpeedCaptureSession
                            fast.setRepeatingBurst(fast.createHighSpeedRequestList(request.build()), null, handler)
                        } else value.setRepeatingRequest(request.build(), null, handler)
                        repeating.set(request)
                    }.onFailure { failure.set(true) }
                    configured.countDown()
                }
                override fun onConfigureFailed(value: CameraCaptureSession) {
                    value.close(); failure.set(true); configured.countDown()
                }
            }
            @Suppress("DEPRECATION")
            if (mode.highSpeed) device.createConstrainedHighSpeedCaptureSession(listOf(input), callback, handler)
            else device.createCaptureSession(listOf(input), callback, handler)
            check(waitFor(configured) && active())
            writer = Thread({ write(socket) }, "openlink-webcam-network").apply { start() }

            val buffer = MediaCodec.BufferInfo()
            var lastFrame = SystemClock.elapsedRealtime()
            var lastSync = 0L
            var rateCheck = 0L
            var lastAdjustment = 0L
            val request = requireNotNull(repeating.get())
            // Constrained sessions override/limit manual controls; keep them disabled.
            val controls = if (mode.fps == 60) 0 else cameraControls(chars)
            while (active()) {
                val now = SystemClock.elapsedRealtime()
                check(now - lastFrame < 5_000)
                if (now - lastAdjustment >= 100) {
                    lastAdjustment = now
                    var changed = false
                    for (control in 0..2) {
                        val value = adjustments.getAndSet(control, -1)
                        if (value >= 0 && controls and (1 shl control) != 0 && active()) {
                            applyAdjustment(request, chars, control, value)
                            changed = true
                        }
                    }
                    if (changed && active()) requireNotNull(session.get()).setRepeatingRequest(request.build(), null, handler)
                }
                val started = writeStarted
                check(started == 0L || System.nanoTime() - started < 2_000_000_000L)
                val change = if (congested.getAndSet(false)) {
                    keyframe.set(true)
                    rate.congested()
                } else if (now - rateCheck >= 1000) {
                    rateCheck = now
                    rate.tick()
                } else null
                change?.bitrate?.let { target ->
                    runCatching { encoder.setParameters(Bundle().apply {
                        putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, bitrateRange.clamp(target))
                    }) }
                }
                if (now - lastSync >= 300 && keyframe.getAndSet(false)) {
                    lastSync = now
                    runCatching { encoder.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) }) }
                }
                val index = encoder.dequeueOutputBuffer(buffer, 50_000)
                if (index < 0) continue
                try {
                    if (!active() || buffer.size <= 0) continue
                    val config = buffer.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0
                    val flags = when {
                        config -> ScreenFrame.FLAG_CONFIG
                        buffer.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0 -> ScreenFrame.FLAG_KEY
                        else -> 0
                    }
                    if (!config) lastFrame = now
                    val limit = if (config) ScreenFrame.MAX_CONFIG else ScreenFrame.MAX_ACCESS_UNIT
                    if (buffer.size > limit) {
                        if (config) error("Oversized codec configuration")
                        queue.invalidatePictures(); congested.set(true); continue
                    }
                    val bytes = encoder.getOutputBuffer(index) ?: continue
                    val frame = queue.obtain(buffer.size, flags) ?: continue
                    bytes.position(buffer.offset); bytes.limit(buffer.offset + buffer.size)
                    bytes.get(frame.data, ScreenFrame.FRAME_HEADER_LEN, buffer.size)
                    frame.length = buffer.size
                    frame.generation = 1
                    frame.width = width; frame.height = height
                    frame.ptsUs = buffer.presentationTimeUs.coerceAtLeast(0)
                    if (queue.offer(frame) == Offer.CONGESTED) congested.set(true)
                } finally { encoder.releaseOutputBuffer(index, false) }
            }
        } catch (_: Exception) {
            // Never report camera content or credential material.
        } finally {
            stop()
            runCatching { socket.close() }
            runCatching { writer?.join(2_000) }
            thread?.quitSafely()
            runCatching { thread?.join(2_000) }
            runCatching { codec?.stop() }
            runCatching { codec?.release() }
            runCatching { surface?.release() }
            ended(this)
        }
    }

    private fun applyAdjustment(request: CaptureRequest.Builder, chars: CameraCharacteristics, control: Int, value: Int) {
        when (control) {
            0 -> {
                val area = requireNotNull(chars[CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE])
                val maxZoom = requireNotNull(chars[CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM])
                val zoom = 1f + (maxZoom - 1f) * (value / 1000f)
                val width = (area.width() / zoom).roundToInt().coerceIn(1, area.width())
                val height = (area.height() / zoom).roundToInt().coerceIn(1, area.height())
                val left = area.left + (area.width() - width) / 2
                val top = area.top + (area.height() - height) / 2
                request.set(CaptureRequest.SCALER_CROP_REGION, Rect(left, top, left + width, top + height))
            }
            1 -> {
                val range = requireNotNull(chars[CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE])
                val neutral = range.clamp(0)
                val steps = if (value < 500) neutral + ((neutral - range.lower) * ((value - 500) / 500f)).roundToInt()
                    else neutral + ((range.upper - neutral) * ((value - 500) / 500f)).roundToInt()
                request.set(CaptureRequest.CONTROL_AE_EXPOSURE_COMPENSATION, range.clamp(steps))
            }
            2 -> request.set(CaptureRequest.FLASH_MODE, if (value == 1000) CaptureRequest.FLASH_MODE_TORCH else CaptureRequest.FLASH_MODE_OFF)
        }
    }

    private fun waitFor(latch: CountDownLatch): Boolean {
        val deadline = SystemClock.elapsedRealtime() + 10_000
        while (active() && SystemClock.elapsedRealtime() < deadline) {
            if (latch.await(100, TimeUnit.MILLISECONDS)) return true
        }
        return false
    }

    private fun write(socket: SSLSocket) {
        try {
            socket.sendBufferSize = 256 * 1024
            val out = socket.outputStream
            val header = ByteArray(ScreenFrame.FRAME_HEADER_LEN)
            var sequence = 0
            writeStarted = System.nanoTime()
            out.write(WebcamPreface.encode(stream, token)); out.flush()
            writeStarted = 0L
            while (active()) {
                val f = queue.take(500) { congested.set(true) }
                if (!active()) break
                writeStarted = System.nanoTime()
                if (f == null) {
                    ScreenFrame.keepalive(header, sequence++)
                    out.write(header)
                } else {
                    ScreenFrame.header(f.data, f, sequence++)
                    out.write(f.data, 0, ScreenFrame.FRAME_HEADER_LEN + f.length)
                }
                out.flush()
                writeStarted = 0L
                if (f != null) queue.recycle(f)
            }
        } catch (_: Exception) { failure.set(true) }
    }
}
