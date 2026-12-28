package io.github.hellcatxyz.openlink.screen

import android.content.Context
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Process
import android.os.SystemClock
import android.util.DisplayMetrics
import android.util.Log
import android.view.Display
import android.view.Surface
import io.github.hellcatxyz.openlink.core.protocol.ScreenMessage
import io.github.hellcatxyz.openlink.core.protocol.ScreenPhase
import io.github.hellcatxyz.openlink.core.protocol.ScreenQuality
import io.github.hellcatxyz.openlink.core.protocol.ScreenReason
import io.github.hellcatxyz.openlink.core.screen.FrameQueue
import io.github.hellcatxyz.openlink.core.screen.Offer
import io.github.hellcatxyz.openlink.core.screen.RateDecision
import io.github.hellcatxyz.openlink.core.screen.RateController
import io.github.hellcatxyz.openlink.core.screen.ScreenFrame
import io.github.hellcatxyz.openlink.core.screen.encodeSize
import java.io.IOException
import java.net.Socket
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.SSLSocket

/**
 * The capture pipeline of one stream, entirely on the GPU/encoder path:
 * MediaProjection → VirtualDisplay → MediaCodec input Surface (hardware H.264 when available)
 * → encoded access units → bounded [FrameQueue] → `openlink-screen/1` socket. No pixel ever
 * reaches the CPU, and nothing is written to disk.
 *
 * One VirtualDisplay exists for the lifetime of the projection (Android 14 allows one per
 * consent); rotation, app-window resizes and quality changes replace only the encoder and point
 * the display at its new Surface with [VirtualDisplay.resize]. Every resource is released by
 * [stop], which is idempotent and safe from any thread.
 */
class ScreenCapture(
    private val context: Context,
    private val projection: MediaProjection,
    val stream: String,
    private var quality: ScreenQuality,
    private val onStatus: (ScreenMessage.Status) -> Unit,
    private val onEnded: (ScreenCapture, ScreenReason) -> Unit,
) {
    private val thread = HandlerThread("openlink-screen", Process.THREAD_PRIORITY_DISPLAY).apply { start() }
    private val handler = Handler(thread.looper)
    private val displays = context.getSystemService(DisplayManager::class.java)
    private val queue = FrameQueue()
    private val rate = RateController(quality.bitrate, SystemClock::elapsedRealtime)
    private val stopped = AtomicBoolean(false)
    private val congestionPosted = AtomicBoolean(false)
    private val tcp = AtomicReference<Socket>()

    private var socket: SSLSocket? = null
    private var writer: Writer? = null
    private var display: VirtualDisplay? = null
    private var encoder: Encoder? = null
    private var candidates: List<MediaCodecInfo> = emptyList()
    private var generation = 0
    private var contentSize: Pair<Int, Int>? = null
    private var lastSource: Pair<Int, Int>? = null
    private var lastSyncMs = 0L

    private class Encoder(val codec: MediaCodec, val surface: Surface, val info: MediaCodecInfo, val width: Int, val height: Int, val fps: Int, var bitrate: Int) {
        var drain: Thread? = null
        @Volatile var running = true
    }

    private val callback = object : MediaProjection.Callback() {
        override fun onStop() = stop(ScreenReason.ENDED_BY_SYSTEM)

        override fun onCapturedContentResize(width: Int, height: Int) {
            // Android 14+: the captured region (display or single app window) changed size.
            if (width > 0 && height > 0) {
                contentSize = width to height
                settle()
            }
        }
    }

    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) = Unit
        override fun onDisplayRemoved(displayId: Int) = Unit
        override fun onDisplayChanged(displayId: Int) {
            if (displayId != Display.DEFAULT_DISPLAY) return
            val now = displaySize()
            val before = lastDisplay
            lastDisplay = now
            val content = contentSize
            // Whole-display capture follows the display: not every Android version reports a
            // content resize on rotation. A single captured app keeps its own reported size.
            if (content != null && before != null && (content == before || content == before.second to before.first)) contentSize = null
            if (contentSize == null) settle()
        }
    }

    init {
        handler.post {
            if (!stopped.get()) {
                try {
                    projection.registerCallback(callback, handler)
                } catch (e: RuntimeException) {
                    stop(ScreenReason.ENDED_BY_SYSTEM)
                }
            }
        }
    }

    /** Publishes the underlying socket before blocking in connect or the TLS handshake. */
    fun connecting(socket: Socket) {
        tcp.set(socket)
        if (stopped.get()) {
            tcp.compareAndSet(socket, null)
            socket.close()
        }
    }

    /** Starts capture on an authenticated socket. Called once. */
    fun start(socket: SSLSocket, token: String) {
        val posted = handler.post {
            if (stopped.get()) {
                runCatching { socket.close() }
                return@post
            }
            this.socket = socket
            try {
                runCatching { socket.sendBufferSize = SEND_BUFFER }
                writer = Writer(socket, ScreenFrame.streamHeader(stream, token)).also { it.start() }
                candidates = encoders()
                if (candidates.isEmpty()) return@post stop(ScreenReason.UNSUPPORTED)
                lastDisplay = displaySize()
                displays.registerDisplayListener(displayListener, handler)
                reconfigure()
                if (!stopped.get()) handler.postDelayed(::tick, 1_000)
            } catch (e: RuntimeException) {
                Log.w(TAG, "capture start failed: ${e.javaClass.simpleName}")
                stop(ScreenReason.ENCODER_FAILED)
            }
        }
        if (!posted) runCatching { socket.close() }
    }

    /** A PC request: IDR and/or new quality bounds. */
    fun control(keyframe: Boolean, next: ScreenQuality?) = handler.post {
        if (next != null && next != quality) {
            quality = next
            rate.retarget(next.bitrate)
            reconfigure(force = true)
        } else if (keyframe) {
            requestSync()
        }
    }

    private var lastDisplay: Pair<Int, Int>? = null

    private fun displaySize(): Pair<Int, Int> {
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION")
        displays.getDisplay(Display.DEFAULT_DISPLAY)?.getRealMetrics(metrics)
        return metrics.widthPixels to metrics.heightPixels
    }

    private fun sourceSize(): Triple<Int, Int, Int> {
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION")
        displays.getDisplay(Display.DEFAULT_DISPLAY)?.getRealMetrics(metrics)
        val (w, h) = contentSize ?: (metrics.widthPixels to metrics.heightPixels)
        return Triple(w, h, metrics.densityDpi.takeIf { it > 0 } ?: DisplayMetrics.DENSITY_DEFAULT)
    }

    private fun encoders(): List<MediaCodecInfo> =
        MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { info ->
            info.isEncoder && info.supportedTypes.any { it.equals(AVC, ignoreCase = true) } &&
                runCatching { MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface in info.getCapabilitiesForType(AVC).colorFormats }.getOrDefault(false)
        }.sortedByDescending { it.isHardwareAccelerated && !it.isSoftwareOnly }

    /** Builds the encoder for the current source size and quality, replacing the previous one. */
    private val settled = Runnable { reconfigure() }
    private val reproject = Runnable {
        // Re-applying the size makes the system recompute the mirror projection once the
        // rotation has finished; without it some devices keep the old layout scaled in a corner.
        val e = encoder
        val vd = display
        if (!stopped.get() && e != null && vd != null) {
            runCatching {
                vd.surface = null
                vd.resize(e.width, e.height, sourceSize().third)
                vd.surface = e.surface
            }
            requestSync()
        }
    }

    /** Rotation and resizes arrive as a burst of callbacks: rebuild once it has settled. */
    private fun settle() {
        handler.removeCallbacks(settled)
        handler.postDelayed(settled, SETTLE_MS)
    }

    private fun reconfigure(force: Boolean = false) {
        if (stopped.get()) return
        val (sw, sh, dpi) = sourceSize()
        if (!force && lastSource == (sw to sh) && encoder != null) return
        if (sw <= 0 || sh <= 0) return stop(ScreenReason.UNSUPPORTED)
        lastSource = sw to sh
        try {
            val vd = display
            vd?.surface = null
            encoder?.let(::releaseEncoder)
            encoder = null
            val next = candidates.firstNotNullOfOrNull { openEncoder(it, sw, sh) }
                ?: return stop(ScreenReason.ENCODER_FAILED)
            encoder = next
            if (stopped.get()) return
            if (vd == null) {
                display = projection.createVirtualDisplay("OpenLink", next.width, next.height, dpi, DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, next.surface, null, handler)
                    ?: return stop(ScreenReason.ENDED_BY_SYSTEM)
            } else {
                vd.resize(next.width, next.height, dpi)
                vd.surface = next.surface
                handler.removeCallbacks(reproject)
                handler.postDelayed(reproject, REPROJECT_MS)
            }
            generation = (generation + 1) and 0xFFFF
            val gen = generation
            next.drain = Thread({ drain(next, gen) }, "openlink-screen-enc").also { it.start() }
            Log.i(TAG, "encoder ${next.info.name} ${next.width}x${next.height}@${next.fps} ${next.bitrate / 1000} kbit/s (gen $gen)")
            status(next)
        } catch (e: SecurityException) {
            stop(ScreenReason.ENDED_BY_SYSTEM)
        } catch (e: RuntimeException) {
            Log.w(TAG, "capture resize failed: ${e.javaClass.simpleName}")
            stop(ScreenReason.ENCODER_FAILED)
        }
    }

    private fun openEncoder(codecInfo: MediaCodecInfo, sw: Int, sh: Int): Encoder? {
        val caps = codecInfo.getCapabilitiesForType(AVC)
        val vc = caps.videoCapabilities ?: return null
        val align = maxOf(16, vc.widthAlignment, vc.heightAlignment)
        var (w, h) = encodeSize(sw, sh, quality.shortSide, rate.scale, align)
        var tries = 0
        while (!vc.isSizeSupported(w, h) && tries++ < 10) {
            val next = encodeSize(sw, sh, (minOf(w, h) * 0.85).toInt(), 1f, align)
            w = next.first; h = next.second
        }
        if (!vc.isSizeSupported(w, h)) return null
        val maxFps = runCatching { vc.getSupportedFrameRatesFor(w, h).upper.toInt() }.getOrDefault(30)
        val fps = minOf(quality.fps, maxFps).coerceAtLeast(1)
        val bitrate = rate.bitrate.coerceIn(vc.bitrateRange.lower, vc.bitrateRange.upper)

        return configure(codecInfo, w, h, fps, bitrate)
    }

    private fun configure(info: MediaCodecInfo, w: Int, h: Int, fps: Int, bitrate: Int): Encoder? {
        for (lowLatency in listOf(true, false)) {
            val codec = try {
                MediaCodec.createByCodecName(info.name)
            } catch (e: IOException) {
                return null
            } catch (e: RuntimeException) {
                return null
            }
            val format = MediaFormat.createVideoFormat(AVC, w, h).apply {
                setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
                setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
                setInteger(MediaFormat.KEY_FRAME_RATE, fps)
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2)
                // Repeat the last picture once to drain encoders that hold it awaiting input.
                setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 250_000L)
                if (lowLatency) {
                    // Caps 90/120 Hz panels at the requested rate instead of encoding every vsync.
                    setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, fps.toFloat())
                    setInteger(MediaFormat.KEY_PRIORITY, 0)
                    setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) setInteger(MediaFormat.KEY_LATENCY, 1)
                }
            }
            var surface: Surface? = null
            try {
                codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                surface = codec.createInputSurface()
                codec.start()
                return Encoder(codec, surface, info, w, h, fps, bitrate)
            } catch (e: RuntimeException) {
                // An encoder that rejects an optional key gets the plain configuration.
                Log.i(TAG, "encoder rejected configuration (lowLatency=$lowLatency)")
                runCatching { codec.release() }
                surface?.release()
            }
        }
        return null
    }

    private fun drain(e: Encoder, gen: Int) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_DISPLAY)
        val info = MediaCodec.BufferInfo()
        try {
            while (e.running) {
                val index = e.codec.dequeueOutputBuffer(info, 50_000)
                if (index < 0) continue
                try {
                    if (info.size <= 0 || info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) continue
                    val config = info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0
                    val limit = if (config) ScreenFrame.MAX_CONFIG else ScreenFrame.MAX_ACCESS_UNIT
                    if (info.size > limit) {
                        if (config) {
                            stop(ScreenReason.ENCODER_FAILED)
                        } else {
                            queue.invalidatePictures()
                            signalCongestion()
                        }
                        continue
                    }
                    val flags = when {
                        config -> ScreenFrame.FLAG_CONFIG
                        info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0 -> ScreenFrame.FLAG_KEY
                        else -> 0
                    }
                    val buffer = e.codec.getOutputBuffer(index) ?: continue
                    val f = queue.obtain(info.size, flags) ?: continue
                    buffer.position(info.offset)
                    buffer.limit(info.offset + info.size)
                    buffer.get(f.data, ScreenFrame.FRAME_HEADER_LEN, info.size)
                    f.length = info.size
                    f.ptsUs = info.presentationTimeUs.coerceAtLeast(0)
                    f.generation = gen
                    f.width = e.width
                    f.height = e.height
                    if (queue.offer(f) == Offer.CONGESTED) signalCongestion()
                } finally {
                    e.codec.releaseOutputBuffer(index, false)
                }
            }
        } catch (ex: IllegalStateException) {
            if (e.running) handler.post { stop(ScreenReason.ENCODER_FAILED) }
        }
    }

    private fun requestSync() {
        val now = SystemClock.elapsedRealtime()
        if (now - lastSyncMs < 300) return
        lastSyncMs = now
        runCatching { encoder?.codec?.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) }) }
    }

    private fun congested() {
        if (stopped.get()) return
        requestSync()
        apply(rate.congested())
    }

    private fun signalCongestion() {
        if (congestionPosted.compareAndSet(false, true)) {
            handler.post {
                congestionPosted.set(false)
                congested()
            }
        }
    }

    private fun apply(d: RateDecision) {
        val e = encoder ?: return
        val bitrate = d.bitrate
        if (d.scale != null) {
            reconfigure(force = true)
        } else if (bitrate != null) {
            val range = e.info.getCapabilitiesForType(AVC).videoCapabilities?.bitrateRange ?: return
            val target = bitrate.coerceIn(range.lower, range.upper)
            if (target != e.bitrate && runCatching {
                    e.codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, target) })
                }.isSuccess
            ) {
                e.bitrate = target
                status(e)
            }
        }
    }

    private fun tick() {
        if (stopped.get()) return
        val w = writer
        val started = w?.writeStartNs ?: 0L
        if (started != 0L && System.nanoTime() - started > STALL_NS) {
            // TCP has not drained for seconds: end rather than show old video.
            return stop(ScreenReason.NETWORK)
        }
        apply(rate.tick())
        handler.postDelayed(::tick, 1_000)
    }

    private fun status(e: Encoder) {
        onStatus(ScreenMessage.Status(stream, ScreenPhase.STREAMING, e.width, e.height, e.fps, e.bitrate.coerceIn(100_000, 50_000_000), e.info.name.take(64), e.info.isHardwareAccelerated && !e.info.isSoftwareOnly))
    }

    private inner class Writer(private val socket: SSLSocket, private val header: ByteArray) : Thread("openlink-screen-net") {
        @Volatile var writeStartNs = 0L

        override fun run() {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_DISPLAY)
            val frameHeader = ByteArray(ScreenFrame.FRAME_HEADER_LEN)
            var sequence = 0
            try {
                val out = socket.outputStream
                writeStartNs = System.nanoTime()
                out.write(header)
                out.flush()
                writeStartNs = 0L
                while (!stopped.get()) {
                    val f = queue.take(1_000, ::signalCongestion)
                    if (stopped.get()) break
                    writeStartNs = System.nanoTime()
                    if (f == null) {
                        ScreenFrame.keepalive(frameHeader, sequence++)
                        out.write(frameHeader)
                    } else {
                        ScreenFrame.header(f.data, f, sequence++)
                        out.write(f.data, 0, ScreenFrame.FRAME_HEADER_LEN + f.length)
                    }
                    // One flush per access unit, never per NAL unit.
                    out.flush()
                    writeStartNs = 0L
                    if (f != null) queue.recycle(f)
                }
            } catch (e: IOException) {
                if (!stopped.get()) handler.post { stop(ScreenReason.NETWORK) }
            }
        }
    }

    /** Ends capture and releases everything. Idempotent. */
    fun stop(reason: ScreenReason) {
        if (!stopped.compareAndSet(false, true)) return
        Log.i(TAG, "capture stopped: ${reason.wire}")
        queue.close()
        runCatching { tcp.getAndSet(null)?.close() }
        handler.postAtFrontOfQueue {
            runCatching { projection.stop() }
            runCatching { projection.unregisterCallback(callback) }
            runCatching { displays.unregisterDisplayListener(displayListener) }
            runCatching { display?.release() }
            display = null
            encoder?.let(::releaseEncoder)
            encoder = null
            runCatching { socket?.close() }
            socket = null
            writer?.join(500)
            writer = null
            thread.quitSafely()
            onEnded(this, reason)
        }
    }

    private fun releaseEncoder(e: Encoder) {
        e.running = false
        e.drain?.join(500)
        runCatching { e.codec.stop() }
        runCatching { e.codec.release() }
        runCatching { e.surface.release() }
    }

    private companion object {
        const val TAG = "OpenLinkScreen"
        const val AVC = MediaFormat.MIMETYPE_VIDEO_AVC
        /** Bounds data queued in the kernel: about 250 ms at 8 Mbit/s. */
        const val SEND_BUFFER = 256 * 1024
        const val STALL_NS = 2_000_000_000L
        const val SETTLE_MS = 150L
        const val REPROJECT_MS = 600L
    }
}
