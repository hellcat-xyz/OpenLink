package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.webcam.WebcamPreface
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Test

class WebcamPrefaceTest {
    @Test
    fun matchesRustPreface() {
        val expected = byteArrayOf(0x4f, 0x4c, 0x57, 0x31) + ByteArray(32) { it.toByte() }
        assertArrayEquals(expected, WebcamPreface.encode(
            "AAECAwQFBgcICQoLDA0ODw", "EBESExQVFhcYGRobHB0eHw"))
        assertThrows(IllegalArgumentException::class.java) {
            WebcamPreface.encode("invalid", "EBESExQVFhcYGRobHB0eHw")
        }
    }
}
