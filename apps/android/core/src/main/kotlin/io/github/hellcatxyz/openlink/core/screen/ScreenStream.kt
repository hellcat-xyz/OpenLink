package io.github.hellcatxyz.openlink.core.screen

import io.github.hellcatxyz.openlink.core.protocol.key16Bytes
import java.util.ArrayDeque
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Binary framing of `openlink-screen/1` (specification §11.11.3); mirrors
 * `openlink-core/src/protocol/screen_frame.rs`. Big-endian.
 */
public object ScreenFrame {
    public const val STREAM_HEADER_LEN: Int = 36
    public const val FRAME_HEADER_LEN: Int = 24
    public const val VERSION: Int = 1
    public const val FLAG_KEY: Int = 0x01
    public const val FLAG_CONFIG: Int = 0x02
    public const val FLAG_KEEPALIVE: Int = 0x04
    public const val MAX_ACCESS_UNIT: Int = 2 * 1024 * 1024
    public const val MAX_CONFIG: Int = 4096

    /** `"OLS1" | stream id | token`. */
    public fun streamHeader(stream: String, token: String): ByteArray {
        val s = requireNotNull(key16Bytes(stream)) { "stream" }
        val t = requireNotNull(key16Bytes(token)) { "token" }
        return byteArrayOf('O'.code.toByte(), 'L'.code.toByte(), 'S'.code.toByte(), '1'.code.toByte()) + s + t
    }

    /** Writes one frame header into [out] at offset 0. */
    public fun header(out: ByteArray, f: EncodedFrame, sequence: Int) {
        require(out.size >= FRAME_HEADER_LEN)
        val max = if (f.flags and FLAG_CONFIG != 0) MAX_CONFIG else MAX_ACCESS_UNIT
        require(f.length in 1..max) { "length" }
        out[0] = VERSION.toByte()
        out[1] = f.flags.toByte()
        putShort(out, 2, f.generation)
        putShort(out, 4, f.width)
        putShort(out, 6, f.height)
        putInt(out, 8, sequence)
        putInt(out, 12, (f.ptsUs ushr 32).toInt())
        putInt(out, 16, f.ptsUs.toInt())
        putInt(out, 20, f.length)
    }

    /** Writes the zero-payload header used when the screen is static. */
    public fun keepalive(out: ByteArray, sequence: Int) {
        require(out.size >= FRAME_HEADER_LEN)
        out.fill(0, toIndex = FRAME_HEADER_LEN)
        out[0] = VERSION.toByte()
        out[1] = FLAG_KEEPALIVE.toByte()
        putInt(out, 8, sequence)
    }

    private fun putShort(b: ByteArray, at: Int, v: Int) {
        b[at] = (v ushr 8).toByte(); b[at + 1] = v.toByte()
    }

    private fun putInt(b: ByteArray, at: Int, v: Int) {
        b[at] = (v ushr 24).toByte(); b[at + 1] = (v ushr 16).toByte(); b[at + 2] = (v ushr 8).toByte(); b[at + 3] = v.toByte()
    }
}

/** One encoder output buffer copied into a pooled array. */
public class EncodedFrame(
    public var data: ByteArray,
    public var length: Int = 0,
    public var flags: Int = 0,
    public var ptsUs: Long = 0,
    public var generation: Int = 0,
    public var width: Int = 0,
    public var height: Int = 0,
    public var queuedNs: Long = 0,
) {
    public val isKey: Boolean get() = flags and ScreenFrame.FLAG_KEY != 0
    public val isConfig: Boolean get() = flags and ScreenFrame.FLAG_CONFIG != 0
}

/** What [FrameQueue.offer] did. */
public enum class Offer { QUEUED, DROPPED, CONGESTED }

/**
 * The bounded queue between the encoder and the socket writer, limited by count, bytes and age.
 * Latency wins over completeness: when a limit is hit, every queued picture is discarded and
 * pictures are dropped until the next IDR (single dependent pictures are never dropped, because
 * later pictures reference them). Configuration is always kept. Arrays are pooled.
 */
public class FrameQueue(
    private val maxFrames: Int = 8,
    private val maxBytes: Int = 1024 * 1024,
    private val maxAgeNs: Long = 120_000_000,
    private val clock: () -> Long = System::nanoTime,
) {
    private val lock = ReentrantLock()
    private val ready = lock.newCondition()
    private val queue = ArrayDeque<EncodedFrame>()
    private val pool = ArrayDeque<EncodedFrame>()
    private var bytes = 0
    private var awaitingKey = false
    private var closed = false

    /** Pictures discarded so far. */
    public var dropped: Long = 0
        private set

    /** Age of the oldest queued frame, ns. */
    public fun oldestAgeNs(): Long = lock.withLock { queue.peekFirst()?.let { clock() - it.queuedNs } ?: 0 }

    /** Gets storage with space for a header before the payload, or skips an unusable delta. */
    public fun obtain(size: Int, flags: Int): EncodedFrame? {
        val needed = ScreenFrame.FRAME_HEADER_LEN + size
        val reusable = lock.withLock {
            if (closed) return null
            if (awaitingKey && flags == 0) {
                dropped++
                return null
            }
            var fit: EncodedFrame? = null
            var capacity = Int.MAX_VALUE
            for (candidate in pool) {
                if (candidate.data.size >= needed && candidate.data.size < capacity) {
                    fit = candidate
                    capacity = candidate.data.size
                }
            }
            if (fit != null) pool.remove(fit)
            fit
        }
        val minimum = if (flags == ScreenFrame.FLAG_CONFIG) ScreenFrame.MAX_CONFIG else 64 * 1024
        return (reusable ?: EncodedFrame(ByteArray(ScreenFrame.FRAME_HEADER_LEN + maxOf(size, minimum))))
            .apply { this.flags = flags }
    }

    /** Returns a written frame to the pool (at most a few are kept). */
    public fun recycle(f: EncodedFrame): Unit = lock.withLock {
        if (closed || f.data.size - ScreenFrame.FRAME_HEADER_LEN > maxBytes) return
        if (pool.size == 4) {
            // Keep room for a burst of deltas and retain the largest IDR allocation.
            val largest = pool.maxByOrNull { it.data.size } ?: return
            if (largest.data.size >= f.data.size) return
            pool.remove(largest)
        }
        pool.addLast(f)
    }

    /** A discarded encoder output invalidates every queued dependent picture. */
    public fun invalidatePictures(): Unit = lock.withLock {
        queue.removeIf { frame ->
            if (frame.isConfig) {
                false
            } else {
                bytes -= frame.length
                dropped++
                recycle(frame)
                true
            }
        }
        awaitingKey = true
    }

    public fun offer(f: EncodedFrame): Offer = lock.withLock {
        if (closed) return Offer.DROPPED
        f.queuedNs = clock()
        if (f.isConfig) {
            // A new configuration supersedes everything still waiting for the writer.
            invalidatePictures()
            queue.pollFirst()?.let(::recycle)
            bytes = 0
            enqueue(f)
            return Offer.QUEUED
        }
        if (awaitingKey && !f.isKey) {
            dropped++
            recycle(f)
            return Offer.DROPPED
        }
        val oldest = queue.firstOrNull { !it.isConfig }
        val over = queue.size >= maxFrames || bytes + f.length > maxBytes ||
            (oldest != null && f.queuedNs - oldest.queuedNs > maxAgeNs)
        if (over) {
            // Keep configuration, discard pictures, restart at an IDR.
            invalidatePictures()
            if (f.isKey && queue.size < maxFrames && bytes + f.length <= maxBytes) {
                enqueue(f)
                awaitingKey = false
            } else {
                dropped++
                recycle(f)
            }
            return Offer.CONGESTED
        }
        awaitingKey = false
        enqueue(f)
        Offer.QUEUED
    }

    private fun enqueue(f: EncodedFrame) {
        queue.addLast(f)
        bytes += f.length
        ready.signal()
    }

    /** The next frame, or null after [timeoutMs] or when closed. */
    public fun take(timeoutMs: Long, onStale: () -> Unit = {}): EncodedFrame? {
        var stale = false
        val frame = lock.withLock {
            var wait = TimeUnit.MILLISECONDS.toNanos(timeoutMs)
            while (queue.isEmpty() && !closed && wait > 0) wait = ready.awaitNanos(wait)
            val next = queue.peekFirst() ?: return null
            if (!next.isConfig && clock() - next.queuedNs > maxAgeNs) {
                invalidatePictures()
                stale = true
                null
            } else {
                bytes -= next.length
                queue.removeFirst()
            }
        }
        if (stale) onStale()
        return frame
    }

    public fun close(): Unit = lock.withLock {
        closed = true
        queue.clear(); pool.clear(); bytes = 0
        ready.signalAll()
    }
}

/** A bitrate or size change decided by [RateController]. */
public data class RateDecision(val bitrate: Int? = null, val scale: Float? = null)

/**
 * Adaptive bitrate with conservative hysteresis: cut fast on congestion, recover slowly once the
 * link has been clean for a while. Persistent congestion at the floor bitrate steps the
 * resolution down; long clean periods at the full bitrate step it back up.
 */
public class RateController(target: Int, private val clockMs: () -> Long = System::currentTimeMillis) {
    public var target: Int = target
        private set
    public var bitrate: Int = target
        private set
    public var scale: Float = 1f
        private set
    private val floor get() = maxOf(target / 4, 500_000)
    private var lastCongestion = Long.MIN_VALUE / 2
    private var lastChange = Long.MIN_VALUE / 2
    private var floorHits = 0
    private var floorWindowStart = 0L

    public fun retarget(next: Int) {
        target = next
        bitrate = minOf(bitrate, next).coerceAtLeast(floor)
        scale = 1f
    }

    public fun congested(): RateDecision {
        val now = clockMs()
        val atFloor = bitrate <= floor
        lastCongestion = now
        if (atFloor) {
            if (now - floorWindowStart > 10_000) {
                floorWindowStart = now; floorHits = 0
            }
            floorHits++
            if (floorHits >= 3 && scale > 0.5f) {
                floorHits = 0
                scale = maxOf(0.5f, scale * 0.75f)
                lastChange = now
                return RateDecision(scale = scale)
            }
            return RateDecision()
        }
        // At most one cut per 500 ms: a burst of drops is one event.
        if (now - lastChange < 500) return RateDecision()
        bitrate = maxOf(floor, (bitrate * 0.6).toInt())
        lastChange = now
        return RateDecision(bitrate = bitrate)
    }

    /** Called about once a second. */
    public fun tick(): RateDecision {
        val now = clockMs()
        if (now - lastCongestion < 4_000 || now - lastChange < 2_000) return RateDecision()
        if (bitrate < target) {
            bitrate = minOf(target, (bitrate * 1.15).toInt() + 1)
            lastChange = now
            return RateDecision(bitrate = bitrate)
        }
        if (scale < 1f && now - lastCongestion > 20_000) {
            scale = minOf(1f, scale / 0.75f)
            lastChange = now
            return RateDecision(scale = scale)
        }
        return RateDecision()
    }
}

/**
 * Encoder size for a display of [displayW]×[displayH]: the shorter side at most [shortSide]
 * (scaled by [scale]), aspect ratio kept, never upscaled, both sides multiples of [align].
 */
public fun encodeSize(displayW: Int, displayH: Int, shortSide: Int, scale: Float = 1f, align: Int = 16): Pair<Int, Int> {
    val short = minOf(displayW, displayH)
    val cap = (shortSide * scale).toInt().coerceAtLeast(align * 9)
    val factor = minOf(1.0, cap.toDouble() / short)
    fun fit(v: Int) = maxOf(align, (Math.round(v * factor).toInt() / align) * align)
    return fit(displayW) to fit(displayH)
}
