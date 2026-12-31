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
    UNPAIRED("unpaired"),
    DISCONNECTED("disconnected");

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

    /** Phone to PC on a pairing connection (specification §8.2). */
    public class PairRequest(proof: ByteArray) : Message {
        public val proof: ByteArray = proof.copyOf()
        override val typeName: String get() = "pair_request"

        init {
            require(proof.size == 32) { "proof length" }
        }

        override fun equals(other: Any?): Boolean = other is PairRequest && other.proof.contentEquals(proof)
        override fun hashCode(): Int = proof.contentHashCode()
        override fun toString(): String = "PairRequest(..)"
    }

    /** PC to phone after a valid proof. */
    public class PairChallenge(nonce: ByteArray) : Message {
        public val nonce: ByteArray = nonce.copyOf()
        override val typeName: String get() = "pair_challenge"

        init {
            require(nonce.size == 16) { "nonce length" }
        }

        override fun equals(other: Any?): Boolean = other is PairChallenge && other.nonce.contentEquals(nonce)
        override fun hashCode(): Int = nonce.contentHashCode()
        override fun toString(): String = "PairChallenge(..)"
    }

    public data object PairAccepted : Message {
        override val typeName: String get() = "pair_accepted"
    }

    public data class PairRejected(val reason: PairRejectReason) : Message {
        override val typeName: String get() = "pair_rejected"
    }

    /** Either side in a trusted session: remove me from your trust store (§9). */
    public data object Unpair : Message {
        override val typeName: String get() = "unpair"
    }

    /** Phone to PC, capability `device_info` (§11.2). */
    public data class DeviceInfo(
        val model: String,
        val manufacturer: String,
        val osVersion: String,
        val apiLevel: Int? = null,
    ) : Message {
        override val typeName: String get() = "device_info"

        init {
            require(model.utf8Length() in Limits.DEVICE_TEXT_LEN) { "model length" }
            require(manufacturer.utf8Length() in Limits.DEVICE_TEXT_LEN) { "manufacturer length" }
            require(osVersion.utf8Length() in Limits.KIND_LEN) { "os_version length" }
            require(apiLevel == null || apiLevel in 1..Limits.MAX_API_LEVEL) { "api_level" }
        }
    }

    /** Phone to PC, capability `battery` (§11.3). */
    public data class Battery(val level: Int, val charging: Boolean, val plugged: PowerSource) : Message {
        override val typeName: String get() = "battery"

        init {
            require(level in 0..100) { "level" }
        }
    }

    /** Both directions, capability `features` (§11.4). */
    public data class Features(val state: FeatureState) : Message {
        override val typeName: String get() = "feature_state"
    }

    /** PC to phone (§11.5.1). */
    public data object NotificationSnapshotRequest : Message {
        override val typeName: String get() = "notification_snapshot_request"
    }

    /** Phone to PC: one part of a full snapshot (§11.5.2). */
    public data class NotificationSnapshot(
        val snapshot: Long,
        val part: Int,
        val last: Boolean,
        val asOf: Long,
        val items: List<NotificationItem>,
    ) : Message {
        override val typeName: String get() = "notification_snapshot"

        init {
            require(snapshot in 1..Limits.MAX_MESSAGE_ID) { "snapshot" }
            require(part in 0 until FeatureLimits.MAX_SNAPSHOT_PARTS) { "part" }
            require(asOf in 0..FeatureLimits.MAX_SAFE_INTEGER) { "as_of" }
            require(items.size <= FeatureLimits.MAX_SNAPSHOT_ITEMS) { "items" }
        }
    }

    /** Phone to PC: posted or updated (§11.5.3). */
    public data class NotificationPosted(val item: NotificationItem, val alert: Boolean) : Message {
        override val typeName: String get() = "notification_posted"
    }

    /** Phone to PC: removed (§11.5.3). */
    public data class NotificationRemoved(val key: String, val seq: Long) : Message {
        override val typeName: String get() = "notification_removed"

        init {
            require(isOpaqueId(key)) { "key" }
            require(seq in 1..FeatureLimits.MAX_SAFE_INTEGER) { "seq" }
        }
    }

    /** Phone to PC: an app icon as PNG (§11.5.4). */
    public class NotificationIcon(public val icon: String, png: ByteArray) : Message {
        public val png: ByteArray = png.copyOf()
        override val typeName: String get() = "notification_icon"

        init {
            require(isOpaqueId(icon)) { "icon" }
            require(png.size in 1..FeatureLimits.MAX_ICON_BYTES) { "png size" }
            val size = pngDimensions(png)
            require(size != null && size.first in 1..FeatureLimits.MAX_ICON_DIMENSION.toLong() && size.second in 1..FeatureLimits.MAX_ICON_DIMENSION.toLong()) { "png header" }
        }

        override fun equals(other: Any?): Boolean = other is NotificationIcon && other.icon == icon && other.png.contentEquals(png)
        override fun hashCode(): Int = icon.hashCode() * 31 + png.contentHashCode()
        override fun toString(): String = "NotificationIcon($icon, ${png.size} bytes)"
    }

    /** PC to phone (§11.5.5). */
    public data class NotificationDismiss(val request: Long, val key: String) : Message {
        override val typeName: String get() = "notification_dismiss"

        init {
            require(request in 1..Limits.MAX_MESSAGE_ID) { "request" }
            require(isOpaqueId(key)) { "key" }
        }
    }

    /** Phone to PC (§11.5.5). */
    public data class NotificationDismissResult(val request: Long, val key: String, val result: DismissResult) : Message {
        override val typeName: String get() = "notification_dismiss_result"

        init {
            require(request in 1..Limits.MAX_MESSAGE_ID) { "request" }
            require(isOpaqueId(key)) { "key" }
        }
    }

    /** Both directions (§11.6). The text is inert and never logged. */
    public class ClipboardText(
        public val transfer: String,
        public val text: String,
        public val sensitive: Boolean,
        public val origin: ClipOrigin,
        public val seq: Long,
    ) : Message {
        override val typeName: String get() = "clipboard_text"

        init {
            require(isOpaqueId(transfer)) { "transfer" }
            require(clipboardTextProblem(text) == null) { "text" }
            require(seq in 1..FeatureLimits.MAX_SAFE_INTEGER) { "seq" }
        }

        override fun equals(other: Any?): Boolean = other is ClipboardText && other.transfer == transfer && other.text == text &&
            other.sensitive == sensitive && other.origin == origin && other.seq == seq
        override fun hashCode(): Int = transfer.hashCode()
        override fun toString(): String = "ClipboardText($transfer, ${text.utf8Length()} bytes)"
    }

    /** Both directions (§11.6). */
    public data class ClipboardAck(val transfer: String, val status: ClipStatus, val reason: ClipReason? = null) : Message {
        override val typeName: String get() = "clipboard_ack"

        init {
            require(isOpaqueId(transfer)) { "transfer" }
        }
    }

    /** Both directions (§11.7.1). [token] only PC to phone. */
    public data class FileOffer(val transfer: String, val files: List<OfferedFile>, val token: String? = null) : Message {
        override val typeName: String get() = "file_offer"

        init {
            require(isKey16(transfer)) { "transfer" }
            require(files.size in 1..FileLimits.MAX_FILES) { "files" }
            require(files.fold(0L) { a, f -> Math.addExact(a, f.size) } <= FeatureLimits.MAX_SAFE_INTEGER) { "size" }
            require(token == null || isKey16(token)) { "token" }
        }
    }

    /** Both directions (§11.7.1). [token] when the PC accepts a phone offer. */
    public data class FileResponse(val transfer: String, val accepted: Boolean, val reason: FileRejectReason? = null, val token: String? = null) : Message {
        override val typeName: String get() = "file_response"

        init {
            require(isKey16(transfer)) { "transfer" }
            require(token == null || isKey16(token)) { "token" }
        }
    }

    /** Both directions (§11.7.2). */
    public data class FileCancel(val transfer: String, val reason: FileCancelReason) : Message {
        override val typeName: String get() = "file_cancel"

        init {
            require(isKey16(transfer)) { "transfer" }
        }
    }
}

/** The capability a feature message belongs to, or `null` for core messages (§11). */
public val Message.capability: String?
    get() = when (this) {
        is Message.DeviceInfo -> Capabilities.DEVICE_INFO
        is Message.Battery -> Capabilities.BATTERY
        is Message.Features -> Capabilities.FEATURES
        Message.NotificationSnapshotRequest, is Message.NotificationSnapshot, is Message.NotificationPosted,
        is Message.NotificationRemoved, is Message.NotificationIcon, is Message.NotificationDismiss,
        is Message.NotificationDismissResult,
        -> Capabilities.NOTIFICATIONS
        is Message.ClipboardText, is Message.ClipboardAck -> Capabilities.CLIPBOARD
        is Message.FileOffer, is Message.FileResponse, is Message.FileCancel -> Capabilities.FILES
        is ExtMessage.NotificationReply, is ExtMessage.NotificationReplyResult -> Capabilities.REPLIES
        is ExtMessage.MediaState, is ExtMessage.MediaArtwork, is ExtMessage.MediaControl,
        is ExtMessage.MediaControlResult,
        -> Capabilities.MEDIA
        is ExtMessage.RingRequest, is ExtMessage.RingStop, is ExtMessage.RingState -> Capabilities.RING
        is WebcamMessage -> Capabilities.WEBCAM
        is ScreenMessage -> Capabilities.SCREEN
        is ExplorerMessage -> Capabilities.EXPLORER
        is GalleryMessage -> Capabilities.GALLERY
        else -> null
    }

/** Capability names (specification §11). */
public object Capabilities {
    public const val DEVICE_INFO: String = "device_info"
    public const val BATTERY: String = "battery"
    public const val FEATURES: String = "features"
    public const val NOTIFICATIONS: String = "notifications"
    public const val CLIPBOARD: String = "clipboard"
    public const val FILES: String = "files"
    public const val REPLIES: String = "replies"
    public const val MEDIA: String = "media"
    public const val RING: String = "ring"
    public const val WEBCAM: String = "webcam"
    public const val SCREEN: String = "screen"
    public const val EXPLORER: String = "explorer"
    public const val EXPLORER_RESUME: String = "explorer_resume"
    public const val GALLERY: String = "gallery"
}

/** `pair_rejected.reason`. Unknown values decode as [INTERNAL]. */
public enum class PairRejectReason(public val wire: String) {
    USER_REJECTED("user_rejected"),
    TIMEOUT("timeout"),
    WINDOW_CLOSED("window_closed"),
    INTERNAL("internal");

    public companion object {
        public fun fromWire(value: String): PairRejectReason = entries.firstOrNull { it.wire == value } ?: INTERNAL
    }
}

/** `battery.plugged`. Unknown values decode as [UNKNOWN]. */
public enum class PowerSource(public val wire: String) {
    NONE("none"),
    AC("ac"),
    USB("usb"),
    WIRELESS("wireless"),
    DOCK("dock"),
    UNKNOWN("unknown");

    public companion object {
        public fun fromWire(value: String): PowerSource = entries.firstOrNull { it.wire == value } ?: UNKNOWN
    }
}

/** A message with its envelope fields. */
public data class Envelope(
    val id: MessageId,
    val replyTo: MessageId?,
    val message: Message,
)
