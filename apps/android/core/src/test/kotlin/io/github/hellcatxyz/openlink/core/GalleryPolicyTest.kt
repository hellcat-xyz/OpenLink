package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.features.PhonePermissions
import io.github.hellcatxyz.openlink.core.features.localFeatureState
import io.github.hellcatxyz.openlink.core.features.phoneEffective
import io.github.hellcatxyz.openlink.core.protocol.Capabilities
import io.github.hellcatxyz.openlink.core.protocol.FeatureState
import io.github.hellcatxyz.openlink.core.protocol.GalleryWire
import io.github.hellcatxyz.openlink.core.protocol.NotificationAccess
import java.io.ByteArrayInputStream
import java.io.DataInputStream
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class GalleryPolicyTest {
    @Test
    fun permissionAndNegotiationAreIndependentOfFileTransfers() {
        val grant = PhonePermissions(shareGallery = true)
        val caps = listOf(Capabilities.FEATURES, Capabilities.GALLERY)
        val state = localFeatureState(grant, NotificationAccess.NOT_GRANTED, mediaAccess = true)
        assertFalse(localFeatureState(grant, NotificationAccess.GRANTED).gallerySend)
        assertFalse(localFeatureState(PhonePermissions(), NotificationAccess.GRANTED, mediaAccess = true).gallerySend)
        assertFalse(phoneEffective(state, listOf(Capabilities.FEATURES), FeatureState()).gallery)
        assertFalse(phoneEffective(state, caps, null).gallery)
        val effective = phoneEffective(state, caps, FeatureState())
        assertTrue(effective.gallery)
        assertFalse(effective.filesToPc)
    }

    private fun assertFails(block: () -> Unit) {
        assertThrows(Exception::class.java, block)
    }

    @Test
    fun wireRejectsPathsInvalidRangesAndOversizedRequests() {
        val id = "AAAAAAAAAAAAAAAAAAAAAA"
        fun decode(text: String) = GalleryWire.decode(text.encodeToByteArray())
        assertEquals(GalleryWire.Request.Read(id, 3_000_000, 2_000_000),
            decode("""{"op":"read","id":"$id","offset":3000000,"length":2000000}"""))
        assertFails { decode("""{"op":"thumbnail","id":"../../DCIM/private.jpg"}""") }
        assertFails { decode("""{"op":"read","id":"$id","offset":-1,"length":1}""") }
        assertFails { decode("""{"op":"read","id":"$id","offset":0,"length":2097153}""") }
        assertFails { decode("""{"op":"read","id":"$id","offset":"0","length":1}""") }
        assertFails { decode("""{"op":"download","ids":["$id"],"album":"$id","offset":0}""") }
        assertFails { GalleryWire.decode(ByteArray(8193)) }
        assertFails { GalleryWire.read(DataInputStream(ByteArrayInputStream(byteArrayOf(0, 0, 32, 1)))) }
    }
}
