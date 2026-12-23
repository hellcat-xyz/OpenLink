package io.github.hellcatxyz.openlink.core.protocol

/** Protocol error codes (specification §6.2). */
public enum class ErrorCode(public val wire: String) {
    MALFORMED_FRAME("malformed_frame"),
    FRAME_TOO_LARGE("frame_too_large"),
    MALFORMED_MESSAGE("malformed_message"),
    UNSUPPORTED_MESSAGE("unsupported_message"),
    UNSUPPORTED_VERSION("unsupported_version"),
    INVALID_STATE("invalid_state"),
    NOT_PERMITTED("not_permitted"),
    PAIRING_FAILED("pairing_failed"),
    BUSY("busy"),
    INTERNAL("internal");

    public companion object {
        /** Unknown codes map to [INTERNAL]. */
        public fun fromWire(value: String): ErrorCode = entries.firstOrNull { it.wire == value } ?: INTERNAL
    }
}

/** `hello.device_kind`. Unknown wire values decode as [UNKNOWN]. */
public enum class DeviceKind(public val wire: String) {
    DESKTOP("desktop"),
    PHONE("phone"),
    TABLET("tablet"),
    UNKNOWN("unknown");

    public companion object {
        public fun fromWire(value: String): DeviceKind = entries.firstOrNull { it.wire == value } ?: UNKNOWN
    }
}

/** `goodbye.reason`. Unknown wire values decode as [SHUTDOWN]. */
public enum class GoodbyeReason(public val wire: String) {
    SHUTDOWN("shutdown"),
    IDLE_TIMEOUT("idle_timeout"),
    PROTOCOL_ERROR("protocol_error"),
    UNSUPPORTED_VERSION("unsupported_version"),
    REPLACED("replaced"),
    UNPAIRED("unpaired");

    public companion object {
        public fun fromWire(value: String): GoodbyeReason = entries.firstOrNull { it.wire == value } ?: SHUTDOWN
    }
}

/** A message id in `1..4294967295`. */
@JvmInline
public value class MessageId(public val value: Long) {
    init {
        require(value in 1..Limits.MAX_MESSAGE_ID) { "message id out of range" }
    }

    override fun toString(): String = value.toString()
}

/** All message types defined for M1. Constructors validate the specification's limits. */
public sealed interface Message {
    public val typeName: String

    /** First message on every connection. `protocol` is implied: always [Limits.PROTOCOL_VERSION]. */
    public data class Hello(
        val appVersion: String,
        val deviceName: String,
        val deviceKind: DeviceKind,
        val platform: String,
        val capabilities: List<String> = emptyList(),
    ) : Message {
        override val typeName: String get() = "hello"

        init {
            require(appVersion.utf8Length() in Limits.APP_VERSION_LEN) { "app_version length" }
            require(deviceName.utf8Length() in Limits.DEVICE_NAME_LEN) { "device_name length" }
            require(platform.utf8Length() in Limits.KIND_LEN) { "platform length" }
            require(capabilities.size <= Limits.MAX_CAPABILITIES) { "too many capabilities" }
            require(capabilities.all { it.utf8Length() in Limits.CAPABILITY_LEN }) { "capability length" }
            require(capabilities.toSet().size == capabilities.size) { "duplicate capability" }
        }
    }

    public data object Ping : Message {
        override val typeName: String get() = "ping"
    }

    public data object Pong : Message {
        override val typeName: String get() = "pong"
    }

    public data class Error(val code: ErrorCode, val message: String? = null) : Message {
        override val typeName: String get() = "error"

        init {
            require(message == null || message.utf8Length() in Limits.ERROR_MESSAGE_LEN) { "message length" }
        }
    }

    public data class Goodbye(val reason: GoodbyeReason) : Message {
        override val typeName: String get() = "goodbye"
    }
}

/** A message with its envelope fields. */
public data class Envelope(
    val id: MessageId,
    val replyTo: MessageId?,
    val message: Message,
)
