package io.github.hellcatxyz.openlink.core.protocol

/** Limits of the M4 feature messages (specification §11.4–§11.6). */
public object FeatureLimits {
    /** Largest sequence number or timestamp: 2^53 - 1. */
    public const val MAX_SAFE_INTEGER: Long = 9_007_199_254_740_991L
    public const val MAX_OPAQUE_ID_LEN: Int = 64
    public const val MAX_PACKAGE_LEN: Int = 255
    public const val MAX_APP_NAME_LEN: Int = 64
    public const val MAX_TITLE_LEN: Int = 256
    public const val MAX_TEXT_LEN: Int = 1024
    public const val MAX_BIG_TEXT_LEN: Int = 4096
    public const val MAX_SNAPSHOT_ITEMS: Int = 32
    public const val MAX_SNAPSHOT_PARTS: Int = 16
    public const val MAX_NOTIFICATIONS: Int = 200
    public const val MAX_ICON_BYTES: Int = 16_384
    public const val MAX_ICON_DIMENSION: Int = 128
    public const val MAX_CLIPBOARD_TEXT_LEN: Int = 65_536

    /** Senders keep every encoded snapshot part below this size, well under the frame limit. */
    public const val SNAPSHOT_PART_BUDGET: Int = 512 * 1024
}

private val OPAQUE = Regex("[A-Za-z0-9_-]{1,64}")
private val PACKAGE = Regex("[A-Za-z0-9_.]{1,255}")

/** Whether [value] is a valid opaque id: 1–64 characters from `[A-Za-z0-9_-]`. */
public fun isOpaqueId(value: String): Boolean = OPAQUE.matches(value)

/** Whether [value] is a valid package name: 1–255 characters from `[A-Za-z0-9_.]`. */
public fun isPackageName(value: String): Boolean = PACKAGE.matches(value)

/** `feature_state.notification_access`. Unknown values decode as [UNKNOWN]. */
public enum class NotificationAccess(public val wire: String) {
    GRANTED("granted"),
    NOT_GRANTED("not_granted"),
    DISCONNECTED("disconnected"),
    UNKNOWN("unknown");

    public companion object {
        public fun fromWire(value: String): NotificationAccess = entries.firstOrNull { it.wire == value } ?: UNKNOWN
    }
}

/** The sender's own policy for this peer (§11.4). */
public data class FeatureState(
    val notificationsSend: Boolean = false,
    val notificationsReceive: Boolean = false,
    val dismissSend: Boolean = false,
    val dismissReceive: Boolean = false,
    val clipboardSend: Boolean = false,
    val clipboardReceive: Boolean = false,
    /** §11.7; optional on the wire (absent = false), always encoded. */
    val filesSend: Boolean = false,
    val filesReceive: Boolean = false,
    /** v0.2; optional on the wire (absent = false), encoded only when true. */
    val replySend: Boolean = false,
    val replyReceive: Boolean = false,
    val mediaSend: Boolean = false,
    val mediaReceive: Boolean = false,
    val ringSend: Boolean = false,
    val ringReceive: Boolean = false,
    val screenSend: Boolean = false,
    val screenReceive: Boolean = false,
    val webcamSend: Boolean = false,
    val webcamReceive: Boolean = false,
    val webcamModes: Int? = null,
    val webcamControls: Int? = null,
    val gallerySend: Boolean = false,
    val notificationAccess: NotificationAccess? = null,
)

/** One mirrored notification (§11.5). Constructor validates every limit. */
public data class NotificationItem(
    val key: String,
    val seq: Long,
    val packageName: String,
    val appName: String,
    val title: String,
    val text: String,
    val bigText: String? = null,
    val postedMs: Long,
    val category: String? = null,
    val group: String? = null,
    val dismissible: Boolean,
    val redacted: Boolean,
    val icon: String? = null,
    /** v0.2: opaque reply id of this revision, only while a reply is possible. */
    val reply: String? = null,
) {
    init {
        require(isOpaqueId(key)) { "key" }
        require(seq in 1..FeatureLimits.MAX_SAFE_INTEGER) { "seq" }
        require(isPackageName(packageName)) { "package" }
        require(appName.utf8Length() in 1..FeatureLimits.MAX_APP_NAME_LEN) { "app_name" }
        require(title.utf8Length() <= FeatureLimits.MAX_TITLE_LEN) { "title" }
        require(text.utf8Length() <= FeatureLimits.MAX_TEXT_LEN) { "text" }
        require(bigText == null || bigText.utf8Length() <= FeatureLimits.MAX_BIG_TEXT_LEN) { "big_text" }
        require(postedMs in 0..FeatureLimits.MAX_SAFE_INTEGER) { "posted_ms" }
        require(category == null || category.utf8Length() in Limits.KIND_LEN) { "category" }
        require(group == null || isOpaqueId(group)) { "group" }
        require(icon == null || isOpaqueId(icon)) { "icon" }
        require(reply == null || isOpaqueId(reply)) { "reply" }
    }

    // Never print notification contents.
    override fun toString(): String = "NotificationItem(key=$key, seq=$seq)"
}

/** `notification_dismiss_result.result`. Unknown values decode as [FAILED]. */
public enum class DismissResult(public val wire: String) {
    DISMISSED("dismissed"),
    NOT_FOUND("not_found"),
    NOT_DISMISSIBLE("not_dismissible"),
    NOT_PERMITTED("not_permitted"),
    FAILED("failed");

    public companion object {
        public fun fromWire(value: String): DismissResult = entries.firstOrNull { it.wire == value } ?: FAILED
    }
}

/** `clipboard_text.origin`. Unknown values decode as [MANUAL]. */
public enum class ClipOrigin(public val wire: String) {
    MANUAL("manual"),
    AUTOMATIC("automatic"),
    SHARE("share");

    public companion object {
        public fun fromWire(value: String): ClipOrigin = entries.firstOrNull { it.wire == value } ?: MANUAL
    }
}

/** `clipboard_ack.status`. Unknown values decode as [REJECTED]. */
public enum class ClipStatus(public val wire: String) {
    DELIVERED("delivered"),
    APPLIED("applied"),
    REJECTED("rejected");

    public companion object {
        public fun fromWire(value: String): ClipStatus = entries.firstOrNull { it.wire == value } ?: REJECTED
    }
}

/** `clipboard_ack.reason`. Unknown values decode as [OTHER]. */
public enum class ClipReason(public val wire: String) {
    NOT_PERMITTED("not_permitted"),
    TOO_LARGE("too_large"),
    SENSITIVE("sensitive"),
    DUPLICATE("duplicate"),
    BUSY("busy"),
    OTHER("other");

    public companion object {
        public fun fromWire(value: String): ClipReason = entries.firstOrNull { it.wire == value } ?: OTHER
    }
}

/** Why [text] cannot be sent as clipboard text, or `null` if it can (§11.6). */
public fun clipboardTextProblem(text: String): ClipReason? = when {
    text.isEmpty() || text.contains('\u0000') -> ClipReason.OTHER
    text.utf8Length() > FeatureLimits.MAX_CLIPBOARD_TEXT_LEN -> ClipReason.TOO_LARGE
    else -> null
}

/** UTF-8 byte length, exposed for callers outside the protocol package. */
public fun utf8Bytes(text: String): Int = text.utf8Length()

/** Width and height from a PNG signature and IHDR chunk, or `null` if [bytes] is not a PNG. */
public fun pngDimensions(bytes: ByteArray): Pair<Long, Long>? {
    val signature = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)
    val ihdr = byteArrayOf(0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52)
    if (bytes.size < 24) return null
    if (!bytes.copyOfRange(0, 8).contentEquals(signature) || !bytes.copyOfRange(8, 16).contentEquals(ihdr)) return null
    fun u32(at: Int): Long = (0 until 4).fold(0L) { acc, i -> (acc shl 8) or (bytes[at + i].toLong() and 0xFF) }
    return u32(16) to u32(20)
}
