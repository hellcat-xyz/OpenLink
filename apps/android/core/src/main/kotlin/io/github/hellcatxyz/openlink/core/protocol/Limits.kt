package io.github.hellcatxyz.openlink.core.protocol

/** Numeric limits from protocol/specification.md §3, §4 and §6. */
public object Limits {
    /** Major protocol version implemented by this library. */
    public const val PROTOCOL_VERSION: Long = 1

    /** Maximum payload length of any frame (1 MiB). */
    public const val MAX_FRAME_LEN: Int = 1_048_576

    /** Maximum payload length of the first frame on a connection (64 KiB). */
    public const val MAX_FIRST_FRAME_LEN: Int = 65_536

    /** Maximum nesting depth of JSON objects and arrays. */
    public const val MAX_JSON_DEPTH: Int = 32

    /** Maximum length of the envelope `type`, in bytes. */
    public const val MAX_TYPE_LEN: Int = 64

    /** Largest message id. */
    public const val MAX_MESSAGE_ID: Long = 0xFFFF_FFFFL

    internal val APP_VERSION_LEN: IntRange = 1..32
    internal val DEVICE_NAME_LEN: IntRange = 1..63
    internal val KIND_LEN: IntRange = 1..32
    internal val CAPABILITY_LEN: IntRange = 1..64
    internal const val MAX_CAPABILITIES: Int = 64
    internal val ERROR_MESSAGE_LEN: IntRange = 0..512
    internal val DEVICE_TEXT_LEN: IntRange = 1..64
    internal const val MAX_API_LEVEL: Int = 1000
}

/** UTF-8 length of a string, which is what every string limit measures. */
internal fun String.utf8Length(): Int = encodeToByteArray().size
