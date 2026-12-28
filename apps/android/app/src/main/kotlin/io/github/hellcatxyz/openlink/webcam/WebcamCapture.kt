package io.github.hellcatxyz.openlink.webcam

import android.annotation.SuppressLint
import android.content.Context
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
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
import javax.net.ssl.SSLSocket

/** One consented camera-to-AVC pipeline. Frames are never persisted or logged. */
internal class WebcamCapture(
    private val context: Context,
    private val stream: String,
    private val token: String,
    private val front: Boolean,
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
    @Volatile private var writeStarted = 0L

    fun connecting(socket: Socket) {
        tcp.set(socket)
        if (stopped.get() || !allowed()) runCatching { tcp.getAndSet(null)?.close() }
    }

    fun requestKeyframe() { keyframe.set(true) }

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
            val facing = if (front) CameraCharacteristics.LENS_FACING_FRONT else CameraCharacteristics.LENS_FACING_BACK
            val id = manager.cameraIdList.firstOrNull {
                manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == facing
            } ?: error("Requested camera unavailable")
            val chars = manager.getCameraCharacteristics(id)
            val sizes = requireNotNull(chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP))
                .getOutputSizes(MediaCodec::class.java).orEmpty()
            val encoders = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
                .filter { it.isEncoder && it.supportedTypes.any { t -> t.equals("video/avc", true) } }
                .sortedByDescending { it.isHardwareAccelerated && !it.isSoftwareOnly }
            val selected = listOf(1280 to 720, 640 to 480).firstNotNullOfOrNull { (w, h) ->
                if (sizes.none { it.width == w && it.height == h }) null
                else encoders.firstOrNull { info ->
                    val caps = info.getCapabilitiesForType("video/avc")
                    MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface in caps.colorFormats &&
                        caps.videoCapabilities?.areSizeAndRateSupported(w, h, 30.0) == true
                }?.let { Triple(w, h, it) }
            } ?: error("Unsupported camera encoder")
            val (width, height, info) = selected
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
            val callbacks = HandlerThread("openlink-webcam-camera").apply { start() }.also { thread = it }
            val handler = Handler(callbacks.looper)
            val opened = CountDownLatch(1)
            val configured = CountDownLatch(1)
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
            @Suppress("DEPRECATION")
            device.createCaptureSession(listOf(input), object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(value: CameraCaptureSession) {
                    session.set(value)
                    if (!active()) runCatching { session.getAndSet(null)?.close() }
                    else runCatching {
                        val request = device.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                            addTarget(input)
                            chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
                                ?.firstOrNull { it.lower == 30 && it.upper == 30 }
                                ?.let { set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it) }
                            val modes = chars.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES)
                            if (modes?.contains(CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO) == true)
                                set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO)
                        }
                        value.setRepeatingRequest(request.build(), null, handler)
                    }.onFailure { failure.set(true) }
                    configured.countDown()
                }
                override fun onConfigureFailed(value: CameraCaptureSession) {
                    value.close(); failure.set(true); configured.countDown()
                }
            }, handler)
            check(waitFor(configured) && active())
            writer = Thread({ write(socket) }, "openlink-webcam-network").apply { start() }

            val buffer = MediaCodec.BufferInfo()
            var lastFrame = SystemClock.elapsedRealtime()
            var lastSync = 0L
            var bitrate = 2_000_000
            while (active()) {
                val now = SystemClock.elapsedRealtime()
                check(now - lastFrame < 5_000)
                val started = writeStarted
                check(started == 0L || System.nanoTime() - started < 2_000_000_000L)
                if (congested.getAndSet(false)) {
                    keyframe.set(true)
                    bitrate = maxOf(500_000, bitrate * 3 / 4)
                    runCatching { encoder.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, bitrate) }) }
                }
                if (keyframe.getAndSet(false) && now - lastSync >= 300) {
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
