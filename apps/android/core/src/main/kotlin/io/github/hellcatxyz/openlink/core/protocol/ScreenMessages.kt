package io.github.hellcatxyz.openlink.core.protocol

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** Limits of the v0.3 screen messages (specification §11.11). */
public object ScreenLimits {
    public val SHORT_SIDE: LongRange = 144L..2160L
    public const val MAX_FPS: Int = 60
    public val BITRATE: LongRange = 100_000L..50_000_000L
    public const val MAX_DIMENSION: Int = 4096
}

/** Requested quality: upper bounds the phone may undershoot. */
public data class ScreenQuality(val shortSide: Int, val fps: Int, val bitrate: Int) {
    init {
        require(shortSide.toLong() in ScreenLimits.SHORT_SIDE) { "short_side" }
        require(fps in 1..ScreenLimits.MAX_FPS) { "fps" }
        require(bitrate.toLong() in ScreenLimits.BITRATE) { "bitrate" }
    }
}

/** `screen_status.state`. Unknown values decode as [UNKNOWN]. */
public enum class ScreenPhase(public val wire: String) {
    WAITING("waiting"), STARTING("starting"), STREAMING("streaming"), UNKNOWN("unknown");

    public companion object {
        public fun fromWire(value: String): ScreenPhase = entries.firstOrNull { it.wire == value } ?: UNKNOWN
    }
}

/** `screen_stop.reason`. Unknown values decode as [FAILED]. */
public enum class ScreenReason(public val wire: String) {
    DENIED("denied"), STOPPED_LOCAL("stopped_local"), STOPPED_REMOTE("stopped_remote"),
    ENDED_BY_SYSTEM("ended_by_system"), REVOKED("revoked"), DISCONNECTED("disconnected"),
    TIMEOUT("timeout"), ENCODER_FAILED("encoder_failed"), NETWORK("network"), BUSY("busy"),
    UNSUPPORTED("unsupported"), FAILED("failed");

    public companion object {
        public fun fromWire(value: String): ScreenReason = entries.firstOrNull { it.wire == value } ?: FAILED
    }
}

/** v0.3 messages of the `screen` capability. */
public sealed interface ScreenMessage : Message {
    public val stream: String

    /** PC to phone: share the screen, connecting with [token] on `openlink-screen/1`. */
    public data class Start(override val stream: String, val token: String, val quality: ScreenQuality) : ScreenMessage {
        override val typeName: String get() = "screen_start"

        init {
            require(isKey16(stream)) { "stream" }
            require(isKey16(token)) { "token" }
        }

        override fun toString(): String = "Start(stream, $quality)"
    }

    /** Phone to PC: progress and what the encoder actually delivers. */
    public data class Status(
        override val stream: String,
        val phase: ScreenPhase,
        val width: Int? = null,
        val height: Int? = null,
        val fps: Int? = null,
        val bitrate: Int? = null,
        val encoder: String? = null,
        val hardware: Boolean? = null,
    ) : ScreenMessage {
        override val typeName: String get() = "screen_status"

        init {
            require(isKey16(stream)) { "stream" }
            require((width == null) == (height == null)) { "width" }
            require(width == null || width in 2..ScreenLimits.MAX_DIMENSION) { "width" }
            require(height == null || height in 2..ScreenLimits.MAX_DIMENSION) { "height" }
            require(fps == null || fps in 1..ScreenLimits.MAX_FPS) { "fps" }
            require(bitrate == null || bitrate.toLong() in ScreenLimits.BITRATE) { "bitrate" }
            require(encoder == null || encoder.utf8Length() in 1..64) { "encoder" }
        }
    }

    /** PC to phone: IDR request and/or new quality bounds. */
    public data class Control(override val stream: String, val keyframe: Boolean = false, val quality: ScreenQuality? = null) : ScreenMessage {
        override val typeName: String get() = "screen_control"

        init {
            require(isKey16(stream)) { "stream" }
        }
    }

    /** Both directions: the stream ended or must end. */
    public data class Stop(override val stream: String, val reason: ScreenReason) : ScreenMessage {
        override val typeName: String get() = "screen_stop"

        init {
            require(isKey16(stream)) { "stream" }
        }
    }
}

/** Codec of [ScreenMessage] bodies; mirrors `openlink-core/src/protocol/screen.rs`. */
internal object ScreenCodec {
    private fun JsonObject.key(name: String): String = requiredString(name).also { if (!isKey16(it)) bodyError(name) }
    private fun JsonObject.enumText(key: String): String = requiredString(key).bounded(Limits.KIND_LEN, key)

    private fun JsonObject.quality(): ScreenQuality = ScreenQuality(
        requiredInteger("short_side", ScreenLimits.SHORT_SIDE).toInt(),
        requiredInteger("fps", 1L..ScreenLimits.MAX_FPS).toInt(),
        requiredInteger("bitrate", ScreenLimits.BITRATE).toInt(),
    )

    fun decode(type: String, body: JsonElement?): Message? = when (type) {
        "screen_start" -> objectOrEmpty(body).let { ScreenMessage.Start(it.key("stream"), it.key("token"), it.quality()) }
        "screen_status" -> objectOrEmpty(body).let {
            val dim = 2L..ScreenLimits.MAX_DIMENSION
            val w = it.integer("width", dim)?.toInt()
            val h = it.integer("height", dim)?.toInt()
            if ((w == null) != (h == null)) bodyError("width")
            ScreenMessage.Status(
                it.key("stream"),
                ScreenPhase.fromWire(it.enumText("state")),
                w, h,
                it.integer("fps", 1L..ScreenLimits.MAX_FPS)?.toInt(),
                it.integer("bitrate", ScreenLimits.BITRATE)?.toInt(),
                it.optionalString("encoder")?.bounded(1..64, "encoder"),
                if (it.containsKey("hardware")) it.requiredBoolean("hardware") else null,
            )
        }
        "screen_control" -> objectOrEmpty(body).let {
            val keyframe = if (it.containsKey("keyframe")) it.requiredBoolean("keyframe") else false
            val any = it.containsKey("short_side") || it.containsKey("fps") || it.containsKey("bitrate")
            ScreenMessage.Control(it.key("stream"), keyframe, if (any) it.quality() else null)
        }
        "screen_stop" -> objectOrEmpty(body).let { ScreenMessage.Stop(it.key("stream"), ScreenReason.fromWire(it.enumText("reason"))) }
        else -> null
    }

    fun body(m: Message): JsonObject? = when (m) {
        is ScreenMessage.Start -> buildJsonObject {
            put("stream", m.stream); put("token", m.token)
            put("short_side", m.quality.shortSide); put("fps", m.quality.fps); put("bitrate", m.quality.bitrate)
        }
        is ScreenMessage.Status -> buildJsonObject {
            put("stream", m.stream); put("state", m.phase.wire)
            m.width?.let { put("width", it) }
            m.height?.let { put("height", it) }
            m.fps?.let { put("fps", it) }
            m.bitrate?.let { put("bitrate", it) }
            m.encoder?.let { put("encoder", it) }
            m.hardware?.let { put("hardware", it) }
        }
        is ScreenMessage.Control -> buildJsonObject {
            put("stream", m.stream)
            if (m.keyframe) put("keyframe", true)
            m.quality?.let { put("short_side", it.shortSide); put("fps", it.fps); put("bitrate", it.bitrate) }
        }
        is ScreenMessage.Stop -> buildJsonObject { put("stream", m.stream); put("reason", m.reason.wire) }
        else -> null
    }
}
