package io.github.hellcatxyz.openlink.core.protocol

import java.util.Base64

/** Limits of the `file_*` messages (specification §11.7). */
public object FileLimits {
    public const val MAX_NAME_LEN: Int = 255
    public const val MAX_FILES: Int = 64
}

private val keyEncoder = Base64.getUrlEncoder().withoutPadding()

/** Whether [value] is a canonical 16-byte key: exactly 22 base64url characters, zero trailing bits. */
public fun isKey16(value: String): Boolean = key16Bytes(value) != null

/** The 16 bytes of a canonical key, or null. */
public fun key16Bytes(value: String): ByteArray? {
    if (value.length != 22) return null
    val bytes = try {
        Base64.getUrlDecoder().decode(value)
    } catch (e: IllegalArgumentException) {
        return null
    }
    // java.util.Base64 ignores non-zero trailing bits; re-encoding rejects them like Rust does.
    return bytes.takeIf { it.size == 16 && keyEncoder.encodeToString(it) == value }
}

/** The wire form of 16 bytes. */
public fun key16(bytes: ByteArray): String {
    require(bytes.size == 16) { "key length" }
    return keyEncoder.encodeToString(bytes)
}

/** One file of an offer. The name is untrusted text. */
public data class OfferedFile(val name: String, val size: Long) {
    init {
        require(name.utf8Length() in 1..FileLimits.MAX_NAME_LEN) { "name" }
        require(size in 0..FeatureLimits.MAX_SAFE_INTEGER) { "size" }
    }
}

/** `file_response.reason`. Unknown values decode as [OTHER]. */
public enum class FileRejectReason(public val wire: String) {
    DECLINED("declined"),
    NOT_PERMITTED("not_permitted"),
    BUSY("busy"),
    TOO_LARGE("too_large"),
    NO_SPACE("no_space"),
    TIMEOUT("timeout"),
    OTHER("other");

    public companion object {
        public fun fromWire(value: String): FileRejectReason = entries.firstOrNull { it.wire == value } ?: OTHER
    }
}

/** `file_cancel.reason`. Unknown values decode as [FAILED]. */
public enum class FileCancelReason(public val wire: String) {
    CANCELLED("cancelled"),
    FAILED("failed"),
    INTEGRITY("integrity"),
    TIMEOUT("timeout"),
    REVOKED("revoked"),
    SOURCE_CHANGED("source_changed"),
    NO_SPACE("no_space");

    public companion object {
        public fun fromWire(value: String): FileCancelReason = entries.firstOrNull { it.wire == value } ?: FAILED
    }
}
