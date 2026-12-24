package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.features.ClipTextException
import io.github.hellcatxyz.openlink.core.features.ClipboardLedger
import io.github.hellcatxyz.openlink.core.features.OutgoingState
import io.github.hellcatxyz.openlink.core.features.PhonePermissions
import io.github.hellcatxyz.openlink.core.features.localFeatureState
import io.github.hellcatxyz.openlink.core.features.phoneEffective
import io.github.hellcatxyz.openlink.core.features.sanitizeText
import io.github.hellcatxyz.openlink.core.features.snapshotParts
import io.github.hellcatxyz.openlink.core.protocol.Capabilities
import io.github.hellcatxyz.openlink.core.protocol.ClipOrigin
import io.github.hellcatxyz.openlink.core.protocol.ClipReason
import io.github.hellcatxyz.openlink.core.protocol.ClipStatus
import io.github.hellcatxyz.openlink.core.protocol.DecodeResult
import io.github.hellcatxyz.openlink.core.protocol.Envelope
import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.FeatureState
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.MessageId
import io.github.hellcatxyz.openlink.core.protocol.NotificationAccess
import io.github.hellcatxyz.openlink.core.protocol.NotificationItem
import io.github.hellcatxyz.openlink.core.protocol.ProtocolCodec
import io.github.hellcatxyz.openlink.core.protocol.ConnState
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class FeaturesTest {
    private val m4 = listOf(Capabilities.FEATURES, Capabilities.NOTIFICATIONS, Capabilities.CLIPBOARD)
    private val pcAll = FeatureState(notificationsReceive = true, dismissSend = true, clipboardSend = true, clipboardReceive = true)

    @Test
    fun `defaults share nothing and access needs both sides`() {
        val none = localFeatureState(PhonePermissions(), NotificationAccess.GRANTED)
        assertEquals(FeatureState(notificationAccess = NotificationAccess.GRANTED), none)
        assertEquals(false, phoneEffective(none, m4, pcAll).notifications)

        val all = PhonePermissions(shareNotifications = true, allowDismiss = true, clipboardSend = true, clipboardReceive = true)
        // No listener access: never sends notifications, even if enabled.
        val noAccess = localFeatureState(all, NotificationAccess.NOT_GRANTED)
        assertFalse(noAccess.notificationsSend)
        assertFalse(noAccess.dismissReceive)

        val local = localFeatureState(all, NotificationAccess.GRANTED)
        val full = phoneEffective(local, m4, pcAll)
        assertTrue(full.notifications && full.dismiss && full.clipboardToPc && full.clipboardFromPc)
        // Before the PC's state arrives, nothing; older PC without the capabilities, nothing.
        assertEquals(false, phoneEffective(local, m4, null).clipboardToPc)
        assertEquals(false, phoneEffective(local, listOf(Capabilities.BATTERY), pcAll).clipboardToPc)
        // PC mirrors but does not dismiss.
        assertFalse(phoneEffective(local, m4, pcAll.copy(dismissSend = false)).dismiss)
    }

    @Test
    fun `notification text is cleaned and cut at character boundaries`() {
        assertEquals("a b\nc\td", sanitizeText("  a\u0007b\r\nc\td \u0000", 100))
        val emoji = "😀".repeat(70) // 280 bytes
        val cut = sanitizeText(emoji, FeatureLimits.MAX_TITLE_LEN)
        assertTrue(cut.encodeToByteArray().size <= FeatureLimits.MAX_TITLE_LEN)
        assertTrue(cut.endsWith("…"))
        assertEquals(0, cut.dropLast(1).length % 2, "no split surrogate pair")
        // Unpaired surrogates are dropped, not sent.
        assertEquals("ab", sanitizeText("a\uD800b", 10))
        assertEquals("", sanitizeText(null, 10))
    }

    private fun item(i: Int, text: String = "") = NotificationItem(
        key = "k$i", seq = i.toLong() + 1, packageName = "org.example", appName = "Example",
        title = "t$i", text = text, postedMs = i.toLong(), dismissible = true, redacted = false,
    )

    @Test
    fun `snapshots split by count and size and stay decodable`() {
        assertEquals(1, snapshotParts(1, 0, emptyList()).size)
        assertTrue(snapshotParts(1, 0, emptyList()).single().last)
        val many = (0 until 250).map { item(it) }
        val parts = snapshotParts(2, 300, many)
        assertEquals(200, parts.sumOf { it.items.size }, "bounded to 200")
        assertTrue(parts.all { it.items.size <= FeatureLimits.MAX_SNAPSHOT_ITEMS })
        assertEquals(listOf(true), parts.map { it.last }.filter { it })
        assertEquals(parts.indices.toList(), parts.map { it.part })
        // Large items: every encoded part stays under the budget and decodes.
        val big = (0 until 200).map { item(it, "\u0001x".repeat(500)) }
        for (part in snapshotParts(3, 0, big)) {
            val bytes = ProtocolCodec.encode(Envelope(MessageId(1), null, part))
            assertTrue(bytes.size < FeatureLimits.SNAPSHOT_PART_BUDGET + 16_384)
            assertTrue(ProtocolCodec.decode(bytes, ConnState.ESTABLISHED) is DecodeResult.Ok)
        }
    }

    @Test
    fun `clipboard ledger refuses replays, oversize and automatic sensitive text`() {
        var now = 0L
        val ledger = ClipboardLedger { now }
        val first = Message.ClipboardText("t1", "a", false, ClipOrigin.MANUAL, 1)
        assertNull(ledger.acceptIncoming(first))
        assertEquals(ClipReason.DUPLICATE, ledger.acceptIncoming(first))
        assertEquals(ClipReason.DUPLICATE, ledger.acceptIncoming(Message.ClipboardText("t2", "a", false, ClipOrigin.MANUAL, 1)))
        // The same text again as a new transfer is accepted.
        assertNull(ledger.acceptIncoming(Message.ClipboardText("t3", "a", false, ClipOrigin.MANUAL, 2)))
        ledger.newSession()
        assertNull(ledger.acceptIncoming(Message.ClipboardText("t9", "a", false, ClipOrigin.MANUAL, 1)), "new session: sequence starts over")
        assertEquals(ClipReason.DUPLICATE, ledger.acceptIncoming(Message.ClipboardText("t3", "a", false, ClipOrigin.MANUAL, 5)), "a transfer re-sent after reconnect stays a duplicate")

        val tooBig = "a".repeat(FeatureLimits.MAX_CLIPBOARD_TEXT_LEN + 1)
        assertEquals(ClipReason.TOO_LARGE, (ledger.prepare(tooBig, false, ClipOrigin.MANUAL).exceptionOrNull() as ClipTextException).reason)
        assertEquals(ClipReason.SENSITIVE, (ledger.prepare("pw", true, ClipOrigin.AUTOMATIC).exceptionOrNull() as ClipTextException).reason)
        val max = "é".repeat(32_768)
        val sent = ledger.prepare(max, false, ClipOrigin.MANUAL).getOrThrow()
        assertEquals(max, sent.text, "never truncated")
        assertTrue(ledger.onAck(Message.ClipboardAck(sent.transfer, ClipStatus.DELIVERED)))
        assertTrue(ledger.onAck(Message.ClipboardAck(sent.transfer, ClipStatus.APPLIED)))
        assertFalse(ledger.onAck(Message.ClipboardAck(sent.transfer, ClipStatus.REJECTED)), "final")
        val unanswered = ledger.prepare("x", false, ClipOrigin.MANUAL).getOrThrow()
        now = ClipboardLedger.ACK_TIMEOUT_MS
        assertTrue(ledger.expire())
        assertEquals(OutgoingState.NO_ANSWER, ledger.sent.first { it.transfer == unanswered.transfer }.state)
        assertFalse(ledger.onAck(Message.ClipboardAck(unanswered.transfer, ClipStatus.APPLIED)), "late answer ignored")
    }

    /**
     * One user copy on the PC must not bounce back and forth. The phone writes received text with
     * a marker and ignores clipboard changes that carry its own markers; the PC side ignores
     * clipboard sequence numbers it produced itself. Both sides run automatic sending here.
     */
    @Test
    fun `one copy produces exactly one transfer, without a loop`() {
        val phone = ClipboardLedger()
        val wire = ArrayDeque<Message.ClipboardText>()
        // PC model: a clipboard with sequence numbers and a set of self-written ones.
        var pcSeq = 0
        val pcOwn = mutableSetOf<Int>()
        var pcSent = 0
        var pcTransfer = 0L
        fun pcClipboardChanged(seq: Int, text: String) {
            if (seq in pcOwn) return
            pcSent++
            pcTransfer++
            wire.addLast(Message.ClipboardText("pc$pcTransfer", text, false, ClipOrigin.AUTOMATIC, pcTransfer))
        }
        // Phone model: clipboard changes carry the marker of the writer, if any.
        var phoneSent = 0
        fun phoneClipboardChanged(text: String, marker: String?) {
            if (phone.isOwnWrite(marker)) return
            phoneSent++
            val m = phone.prepare(text, false, ClipOrigin.AUTOMATIC).getOrThrow()
            pcSeq++
            pcOwn.add(pcSeq) // the PC writes it, then sees its own change
            pcClipboardChanged(pcSeq, m.text)
        }
        // The user copies on the PC.
        pcSeq++
        pcClipboardChanged(pcSeq, "hello")
        repeat(10) {
            val m = wire.removeFirstOrNull() ?: return@repeat
            assertNull(phone.acceptIncoming(m))
            val marker = phone.newMarker()
            phone.recordOwnWrite(marker)
            phoneClipboardChanged(m.text, marker) // the write the phone made itself
            phoneClipboardChanged(m.text, marker) // duplicate callback for the same write
        }
        assertEquals(1, pcSent)
        assertEquals(0, phoneSent)
        // The user deliberately copies the same text again on the phone: sent once.
        phoneClipboardChanged("hello", null)
        assertEquals(1, phoneSent)
        assertEquals(1, pcSent, "the PC does not echo it back")
    }
}
