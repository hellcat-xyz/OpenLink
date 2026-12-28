package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.features.PhonePermissions
import io.github.hellcatxyz.openlink.core.features.localFeatureState
import io.github.hellcatxyz.openlink.core.features.phoneEffective
import io.github.hellcatxyz.openlink.core.protocol.Capabilities
import io.github.hellcatxyz.openlink.core.protocol.FeatureState
import io.github.hellcatxyz.openlink.core.protocol.NotificationAccess
import io.github.hellcatxyz.openlink.core.screen.EncodedFrame
import io.github.hellcatxyz.openlink.core.screen.FrameQueue
import io.github.hellcatxyz.openlink.core.screen.Offer
import io.github.hellcatxyz.openlink.core.screen.RateController
import io.github.hellcatxyz.openlink.core.screen.ScreenFrame
import io.github.hellcatxyz.openlink.core.screen.encodeSize
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/** Screen-mirroring logic of the phone that runs without Android (v0.3). */
class ScreenStreamTest {
    private var now = 0L
    private fun frame(flags: Int, length: Int = 1000) = EncodedFrame(ByteArray(length), length = length, flags = flags)

    @Test
    fun screen_sharing_is_off_by_default_and_needs_both_sides() {
        val caps = listOf(Capabilities.FEATURES, Capabilities.SCREEN)
        val pc = FeatureState(screenReceive = true)
        val off = localFeatureState(PhonePermissions(), NotificationAccess.GRANTED)
        assertFalse(off.screenSend)
        assertFalse(phoneEffective(off, caps, pc).screen)
        val on = localFeatureState(PhonePermissions(shareScreen = true), NotificationAccess.GRANTED)
        assertTrue(phoneEffective(on, caps, pc).screen)
        assertFalse(phoneEffective(on, caps, FeatureState()).screen, "PC did not allow it")
        assertFalse(phoneEffective(on, listOf(Capabilities.FEATURES), pc).screen, "older PC")
    }

    @Test
    fun frame_header_matches_the_wire_layout() {
        val body = byteArrayOf(0, 0, 1, 0x65)
        val out = ByteArray(ScreenFrame.FRAME_HEADER_LEN) + body
        val f = EncodedFrame(out, length = 4, flags = ScreenFrame.FLAG_KEY, ptsUs = 0x0102030405L, generation = 3, width = 720, height = 1600)
        ScreenFrame.header(out, f, 9)
        val expected = byteArrayOf(1, 1, 0, 3, 0x02, 0xD0.toByte(), 0x06, 0x40, 0, 0, 0, 9, 0, 0, 0, 0x01, 0x02, 0x03, 0x04, 0x05, 0, 0, 0, 4)
        assertArrayEquals(expected + body, out)
        assertThrows(IllegalArgumentException::class.java) { ScreenFrame.header(out, frame(ScreenFrame.FLAG_CONFIG, ScreenFrame.MAX_CONFIG + 1), 0) }
        val h = ScreenFrame.streamHeader("AAECAwQFBgcICQoLDA0ODw", "EBESExQVFhcYGRobHB0eHw")
        assertEquals(ScreenFrame.STREAM_HEADER_LEN, h.size)
        assertEquals("OLS1", String(h, 0, 4))
        assertEquals(0x1f, h[35].toInt())
    }

    @Test
    fun congestion_drops_pictures_up_to_the_next_idr() {
        val q = FrameQueue(maxFrames = 3, maxBytes = 1 shl 20, maxAgeNs = Long.MAX_VALUE, clock = { now })
        assertEquals(Offer.QUEUED, q.offer(frame(ScreenFrame.FLAG_CONFIG, 20)))
        assertEquals(Offer.QUEUED, q.offer(frame(ScreenFrame.FLAG_KEY)))
        assertEquals(Offer.QUEUED, q.offer(frame(0)))
        // Full: the queued pictures go, configuration stays, deltas wait for an IDR.
        assertEquals(Offer.CONGESTED, q.offer(frame(0)))
        assertEquals(Offer.DROPPED, q.offer(frame(0)))
        assertEquals(Offer.QUEUED, q.offer(frame(ScreenFrame.FLAG_KEY)))
        assertEquals(Offer.QUEUED, q.offer(frame(0)))
        assertTrue(q.take(0)!!.isConfig)
        assertTrue(q.take(0)!!.isKey)
        assertFalse(q.take(0)!!.isKey)
        assertNull(q.take(0))
        assertEquals(4, q.dropped)
    }

    @Test
    fun encoder_queue_reuses_large_buffers_and_skips_unusable_deltas() {
        val q = FrameQueue()
        val deltas = List(4) { q.obtain(12_000, 0)!! }
        val idr = q.obtain(180_000, ScreenFrame.FLAG_KEY)!!
        deltas.forEach(q::recycle)
        q.recycle(idr)
        q.invalidatePictures()

        assertNull(q.obtain(12_000, 0))
        assertSame(idr, q.obtain(180_000, ScreenFrame.FLAG_KEY))
        assertEquals(1, q.dropped)
        q.close()
        assertNull(q.obtain(180_000, ScreenFrame.FLAG_KEY))
    }

    @Test
    fun old_frames_are_not_sent() {
        val q = FrameQueue(maxFrames = 100, maxBytes = 1 shl 20, maxAgeNs = 100, clock = { now })
        q.offer(frame(ScreenFrame.FLAG_KEY))
        now = 500
        assertEquals(Offer.CONGESTED, q.offer(frame(ScreenFrame.FLAG_KEY)))
        assertTrue(q.take(0)!!.isKey)
        assertNull(q.take(0))
        q.close()
        assertEquals(Offer.DROPPED, q.offer(frame(ScreenFrame.FLAG_KEY)))
        assertNull(q.take(10))
    }

    @Test
    fun writer_discards_stale_pictures_and_needs_a_new_idr() {
        val q = FrameQueue(maxAgeNs = 100, clock = { now })
        q.offer(frame(ScreenFrame.FLAG_KEY))
        q.offer(frame(0))
        now = 101
        var stale = false
        assertNull(q.take(0) { stale = true })
        assertTrue(stale)
        assertEquals(Offer.DROPPED, q.offer(frame(0)))
        assertEquals(Offer.CONGESTED, q.offer(frame(ScreenFrame.FLAG_KEY, (1 shl 20) + 1)))
        assertNull(q.take(0))
        assertEquals(Offer.QUEUED, q.offer(frame(ScreenFrame.FLAG_KEY)))
        assertTrue(q.take(0)!!.isKey)
    }

    @Test
    fun reconfiguring_replaces_queued_generations() {
        val q = FrameQueue(clock = { now })
        repeat(20) { generation ->
            q.offer(frame(ScreenFrame.FLAG_CONFIG, 20).apply { this.generation = generation })
            q.offer(frame(ScreenFrame.FLAG_KEY).apply { this.generation = generation })
        }
        assertEquals(19, q.take(0)!!.generation)
        assertEquals(19, q.take(0)!!.generation)
        assertNull(q.take(0))
    }

    @Test
    fun bitrate_cuts_fast_and_recovers_slowly() {
        val r = RateController(10_000_000) { now }
        now = 10_000
        assertEquals(6_000_000, r.congested().bitrate)
        assertNull(r.congested().bitrate, "one cut per burst")
        now += 1_000
        assertNull(r.tick().bitrate, "no recovery right after congestion")
        now += 5_000
        val up = r.tick().bitrate
        assertNotNull(up)
        assertTrue(up!! in 6_000_001..7_000_000)
        // Persistent congestion at the floor reduces resolution, never below half.
        repeat(20) { now += 600; r.congested() }
        assertEquals(2_500_000, r.bitrate)
        assertTrue(r.scale < 1f && r.scale >= 0.5f)
    }

    @Test
    fun encode_size_keeps_aspect_and_never_upscales() {
        assertEquals(1072 to 2400, encodeSize(1080, 2400, 1080))
        assertEquals(720 to 1600, encodeSize(1080, 2400, 720))
        assertEquals(1600 to 720, encodeSize(2400, 1080, 720), "landscape")
        assertEquals(720 to 1280, encodeSize(720, 1280, 1080), "no upscale")
        val (w, h) = encodeSize(1080, 2340, 1080, scale = 0.5f)
        assertEquals(0, w % 16); assertEquals(0, h % 16)
        assertTrue(w in 528..540)
    }
}
