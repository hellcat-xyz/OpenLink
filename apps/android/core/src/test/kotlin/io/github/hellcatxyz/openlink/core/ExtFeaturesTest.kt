package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.features.PhonePermissions
import io.github.hellcatxyz.openlink.core.features.localFeatureState
import io.github.hellcatxyz.openlink.core.features.phoneEffective
import io.github.hellcatxyz.openlink.core.protocol.Capabilities
import io.github.hellcatxyz.openlink.core.protocol.ExtMessage
import io.github.hellcatxyz.openlink.core.protocol.FeatureState
import io.github.hellcatxyz.openlink.core.protocol.MediaAction
import io.github.hellcatxyz.openlink.core.protocol.NotificationAccess
import io.github.hellcatxyz.openlink.core.protocol.capability
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/** Authorization of replies, media and ring on the phone (v0.2). */
class ExtFeaturesTest {
    private val v2 = listOf(
        Capabilities.FEATURES, Capabilities.NOTIFICATIONS, Capabilities.REPLIES, Capabilities.MEDIA, Capabilities.RING,
    )
    private val pc = FeatureState(notificationsReceive = true, replySend = true, mediaReceive = true, ringSend = true)

    @Test
    fun everything_is_off_by_default() {
        val local = localFeatureState(PhonePermissions(), NotificationAccess.GRANTED)
        assertFalse(local.replyReceive || local.mediaSend || local.ringReceive)
        val eff = phoneEffective(local, v2, pc)
        assertFalse(eff.reply || eff.media || eff.ring)
    }

    @Test
    fun each_feature_needs_both_sides_peer_support_and_notification_access() {
        val all = PhonePermissions(shareNotifications = true, allowReply = true, shareMedia = true, allowRing = true)
        val local = localFeatureState(all, NotificationAccess.GRANTED)
        val eff = phoneEffective(local, v2, pc)
        assertTrue(eff.reply && eff.media && eff.ring)
        // Older PC: no v0.2 capabilities, nothing.
        val old = phoneEffective(local, listOf(Capabilities.FEATURES, Capabilities.NOTIFICATIONS), pc)
        assertFalse(old.reply || old.media || old.ring)
        // PC side off.
        assertFalse(phoneEffective(local, v2, pc.copy(ringSend = false)).ring)
        // Without listener access neither replies nor media are offered; ringing does not need it.
        val noAccess = localFeatureState(all, NotificationAccess.NOT_GRANTED)
        assertFalse(noAccess.replyReceive || noAccess.mediaSend)
        assertTrue(noAccess.ringReceive)
        // Replies follow notification sharing.
        assertFalse(localFeatureState(all.copy(shareNotifications = false), NotificationAccess.GRANTED).replyReceive)
    }

    @Test
    fun messages_validate_and_belong_to_their_capability() {
        assertThrows(IllegalArgumentException::class.java) { ExtMessage.RingRequest(1, 31) }
        assertThrows(IllegalArgumentException::class.java) { ExtMessage.NotificationReply(1, "k", "r", "  ") }
        assertThrows(IllegalArgumentException::class.java) { ExtMessage.NotificationReply(1, "k", "com.app/x", "hi") }
        assertThrows(IllegalArgumentException::class.java) { ExtMessage.MediaControl(1, "s", MediaAction.SEEK, null) }
        assertThrows(IllegalArgumentException::class.java) { ExtMessage.MediaControl(1, "s", MediaAction.PLAY, 5) }
        assertEquals(Capabilities.RING, ExtMessage.RingStop(1).capability)
        assertEquals(Capabilities.MEDIA, ExtMessage.MediaControl(1, "s", MediaAction.NEXT).capability)
        // Reply text is never printed.
        assertFalse(ExtMessage.NotificationReply(1, "k", "r", "secret words").toString().contains("secret"))
    }
}
