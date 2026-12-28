package io.github.hellcatxyz.openlink.core.webcam

import io.github.hellcatxyz.openlink.core.protocol.key16Bytes

/** Experimental webcam connection preface. Not used by the production app yet. */
public object WebcamPreface {
    public const val ALPN: String = "openlink-webcam/1"
    public const val LENGTH: Int = 36

    /** Distinct from screen sharing: OLW1 followed by stream and single-use token. */
    public fun encode(stream: String, token: String): ByteArray {
        val s = requireNotNull(key16Bytes(stream)) { "stream" }
        val t = requireNotNull(key16Bytes(token)) { "token" }
        return byteArrayOf(0x4f, 0x4c, 0x57, 0x31) + s + t
    }
}
