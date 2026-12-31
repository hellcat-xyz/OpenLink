package io.github.hellcatxyz.openlink.core.protocol

import java.util.Base64
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put

/** Limits of the v0.2 messages (notification replies, media, ring). */
public object ExtLimits {
    public const val MAX_REPLY_LEN: Int = 1024
    public const val MAX_MEDIA_SESSIONS: Int = 8
    public const val MAX_MEDIA_TEXT_LEN: Int = 256
    public const val MAX_ARTWORK_BYTES: Int = 98_304
    public const val MAX_ARTWORK_DIMENSION: Int = 256
    public const val MAX_RING_SECONDS: Int = 30
}

/** `notification_reply_result.result`. [SUBMITTED] means the app's PendingIntent accepted the reply. */
public enum class ReplyResult(public val wire: String) {
    SUBMITTED("submitted"), STALE("stale"), NOT_FOUND("not_found"), NOT_PERMITTED("not_permitted"),
    UNAVAILABLE("unavailable"), FAILED("failed"), UNCERTAIN("uncertain");

    public companion object {
        public fun fromWire(value: String): ReplyResult = entries.firstOrNull { it.wire == value } ?: FAILED
    }
}

public enum class PlaybackState(public val wire: String) {
    PLAYING("playing"), PAUSED("paused"), BUFFERING("buffering"), STOPPED("stopped"), UNKNOWN("unknown");

    public companion object {
        public fun fromWire(value: String): PlaybackState = entries.firstOrNull { it.wire == value } ?: UNKNOWN
    }
}

public enum class MediaAction(public val wire: String) {
    PLAY("play"), PAUSE("pause"), PREVIOUS("previous"), NEXT("next"), SEEK("seek");

    public companion object {
        public fun fromWireOrNull(value: String): MediaAction? = entries.firstOrNull { it.wire == value }
    }
}

public enum class MediaResult(public val wire: String) {
    OK("ok"), NOT_FOUND("not_found"), UNSUPPORTED("unsupported"), NOT_PERMITTED("not_permitted"), FAILED("failed");

    public companion object {
        public fun fromWire(value: String): MediaResult = entries.firstOrNull { it.wire == value } ?: FAILED
    }
}

public enum class RingPhase(public val wire: String) {
    IDLE("idle"), RINGING("ringing"), SUPPRESSED("suppressed"), FAILED("failed");

    public companion object {
        public fun fromWire(value: String): RingPhase = entries.firstOrNull { it.wire == value } ?: FAILED
    }
}

public enum class RingReason(public val wire: String) {
    TIMEOUT("timeout"), STOPPED_REMOTE("stopped_remote"), STOPPED_LOCAL("stopped_local"), REVOKED("revoked"),
    DISCONNECTED("disconnected"), SILENT_MODE("silent_mode"), DO_NOT_DISTURB("do_not_disturb"),
    VOLUME_ZERO("volume_zero"), FOCUS_DENIED("focus_denied"), RATE_LIMITED("rate_limited"),
    UNSUPPORTED("unsupported"), ERROR("error");

    public companion object {
        public fun fromWire(value: String): RingReason = entries.firstOrNull { it.wire == value } ?: ERROR
    }
}

/** One active media session as sent to the PC. Never carries package names, URIs or actions objects. */
public data class MediaSessionInfo(
    val id: String,
    val appName: String,
    val title: String,
    val artist: String,
    val album: String,
    val state: PlaybackState,
    val positionMs: Long?,
    val durationMs: Long?,
    val updatedMs: Long,
    val speedPermille: Int,
    val actions: Set<MediaAction>,
    val artwork: String? = null,
    val icon: String? = null,
) {
    init {
        require(isOpaqueId(id)) { "id" }
        require(appName.utf8Length() <= 64) { "app_name" }
        for (t in listOf(title, artist, album)) require(t.utf8Length() <= ExtLimits.MAX_MEDIA_TEXT_LEN) { "text" }
        require(positionMs == null || positionMs in 0..FeatureLimits.MAX_SAFE_INTEGER) { "position_ms" }
        require(durationMs == null || durationMs in 0..FeatureLimits.MAX_SAFE_INTEGER) { "duration_ms" }
        require(updatedMs in 0..FeatureLimits.MAX_SAFE_INTEGER) { "updated_ms" }
        require(speedPermille in 0..8000) { "speed" }
        require(artwork == null || isOpaqueId(artwork)) { "artwork" }
        require(icon == null || isOpaqueId(icon)) { "icon" }
    }

    override fun toString(): String = "MediaSessionInfo($id, $state)"
}

/** v0.2 messages. They belong to the `replies`, `media` and `ring` capabilities. */
public sealed interface ExtMessage : Message {
    /** PC to phone: reply text for the notification's current reply id. Never logged. */
    public class NotificationReply(public val request: Long, public val key: String, public val reply: String, public val text: String) : ExtMessage {
        override val typeName: String get() = "notification_reply"

        init {
            require(request in 1..Limits.MAX_MESSAGE_ID) { "request" }
            require(isOpaqueId(key) && isOpaqueId(reply)) { "id" }
            require(text.utf8Length() in 1..ExtLimits.MAX_REPLY_LEN && !text.contains('\u0000') && text.isNotBlank()) { "text" }
        }

        override fun equals(other: Any?): Boolean = other is NotificationReply && other.request == request && other.key == key &&
            other.reply == reply && other.text == text
        override fun hashCode(): Int = request.hashCode()
        override fun toString(): String = "NotificationReply($request, $key)"
    }

    public data class NotificationReplyResult(val request: Long, val key: String, val result: ReplyResult) : ExtMessage {
        override val typeName: String get() = "notification_reply_result"

        init {
            require(request in 1..Limits.MAX_MESSAGE_ID) { "request" }
            require(isOpaqueId(key)) { "key" }
        }
    }

    public data class MediaState(val rev: Long, val sessions: List<MediaSessionInfo>) : ExtMessage {
        override val typeName: String get() = "media_state"

        init {
            require(rev in 1..FeatureLimits.MAX_SAFE_INTEGER) { "rev" }
            require(sessions.size <= ExtLimits.MAX_MEDIA_SESSIONS) { "sessions" }
        }
    }

    public class MediaArtwork(public val art: String, public val png: ByteArray) : ExtMessage {
        override val typeName: String get() = "media_artwork"

        init {
            require(isOpaqueId(art)) { "art" }
            require(png.size in 1..ExtLimits.MAX_ARTWORK_BYTES) { "png" }
            val size = pngDimensions(png)
            val max = ExtLimits.MAX_ARTWORK_DIMENSION.toLong()
            require(size != null && size.first in 1..max && size.second in 1..max) { "png header" }
        }

        override fun equals(other: Any?): Boolean = other is MediaArtwork && other.art == art && other.png.contentEquals(png)
        override fun hashCode(): Int = art.hashCode()
        override fun toString(): String = "MediaArtwork($art, ${png.size} bytes)"
    }

    public data class MediaControl(val request: Long, val session: String, val action: MediaAction, val positionMs: Long? = null) : ExtMessage {
        override val typeName: String get() = "media_control"

        init {
            require(request in 1..Limits.MAX_MESSAGE_ID) { "request" }
            require(isOpaqueId(session)) { "session" }
            require((action == MediaAction.SEEK) == (positionMs != null)) { "position_ms" }
            require(positionMs == null || positionMs in 0..FeatureLimits.MAX_SAFE_INTEGER) { "position_ms" }
        }
    }

    public data class MediaControlResult(val request: Long, val session: String, val result: MediaResult) : ExtMessage {
        override val typeName: String get() = "media_control_result"

        init {
            require(request in 1..Limits.MAX_MESSAGE_ID) { "request" }
            require(isOpaqueId(session)) { "session" }
        }
    }

    public data class RingRequest(val request: Long, val seconds: Int) : ExtMessage {
        override val typeName: String get() = "ring_request"

        init {
            require(request in 1..Limits.MAX_MESSAGE_ID) { "request" }
            require(seconds in 1..ExtLimits.MAX_RING_SECONDS) { "seconds" }
        }
    }

    public data class RingStop(val request: Long) : ExtMessage {
        override val typeName: String get() = "ring_stop"

        init {
            require(request in 1..Limits.MAX_MESSAGE_ID) { "request" }
        }
    }

    public data class RingState(val request: Long, val phase: RingPhase, val remainingS: Int? = null, val reason: RingReason? = null) : ExtMessage {
        override val typeName: String get() = "ring_state"

        init {
            require(request in 0..Limits.MAX_MESSAGE_ID) { "request" }
            require(remainingS == null || remainingS in 0..ExtLimits.MAX_RING_SECONDS) { "remaining_s" }
        }
    }
}

/** Codec of [ExtMessage] bodies; mirrors `openlink-core/src/protocol/ext.rs`. */
internal object ExtCodec {
    private val enc = Base64.getUrlEncoder().withoutPadding()

    private fun JsonObject.opaque(key: String): String = requiredString(key).also { if (!isOpaqueId(it)) bodyError(key) }
    private fun JsonObject.optionalOpaque(key: String): String? = if (containsKey(key)) opaque(key) else null
    private fun JsonObject.enumText(key: String): String = requiredString(key).bounded(Limits.KIND_LEN, key)
    private fun JsonObject.request(): Long = requiredInteger("request", 1..Limits.MAX_MESSAGE_ID)
    private fun JsonObject.optionalInt(key: String, max: Long): Long? = if (containsKey(key)) requiredInteger(key, 0..max) else null

    fun decode(type: String, body: JsonElement?): Message? = when (type) {
        "notification_reply" -> objectOrEmpty(body).let {
            val text = it.requiredString("text").bounded(1..ExtLimits.MAX_REPLY_LEN, "text")
            if (text.contains('\u0000') || text.isBlank()) bodyError("text")
            ExtMessage.NotificationReply(it.request(), it.opaque("key"), it.opaque("reply"), text)
        }
        "notification_reply_result" -> objectOrEmpty(body).let {
            ExtMessage.NotificationReplyResult(it.request(), it.opaque("key"), ReplyResult.fromWire(it.enumText("result")))
        }
        "media_state" -> objectOrEmpty(body).let { obj ->
            val list = (obj["sessions"] as? JsonArray)?.takeIf { it.size <= ExtLimits.MAX_MEDIA_SESSIONS } ?: bodyError("sessions")
            val sessions = list.map { (it as? JsonObject)?.let(::session) ?: bodyError("sessions") }
            ExtMessage.MediaState(obj.requiredInteger("rev", 1..FeatureLimits.MAX_SAFE_INTEGER), sessions)
        }
        "media_artwork" -> artwork(objectOrEmpty(body))
        "media_control" -> objectOrEmpty(body).let {
            val action = MediaAction.fromWireOrNull(it.enumText("action")) ?: bodyError("action")
            val position = it.optionalInt("position_ms", FeatureLimits.MAX_SAFE_INTEGER)
            if ((action == MediaAction.SEEK) != (position != null)) bodyError("position_ms")
            ExtMessage.MediaControl(it.request(), it.opaque("session"), action, position)
        }
        "media_control_result" -> objectOrEmpty(body).let {
            ExtMessage.MediaControlResult(it.request(), it.opaque("session"), MediaResult.fromWire(it.enumText("result")))
        }
        "ring_request" -> objectOrEmpty(body).let {
            ExtMessage.RingRequest(it.request(), it.requiredInteger("seconds", 1..ExtLimits.MAX_RING_SECONDS.toLong()).toInt())
        }
        "ring_stop" -> objectOrEmpty(body).let { ExtMessage.RingStop(it.request()) }
        "ring_state" -> objectOrEmpty(body).let {
            val reason = if (it.containsKey("reason")) RingReason.fromWire(it.enumText("reason")) else null
            ExtMessage.RingState(
                it.requiredInteger("request", 0..Limits.MAX_MESSAGE_ID),
                RingPhase.fromWire(it.enumText("state")),
                it.optionalInt("remaining_s", ExtLimits.MAX_RING_SECONDS.toLong())?.toInt(),
                reason,
            )
        }
        "explorer_open" -> objectOrEmpty(body).let {
            if (it.size != 1) bodyError("token")
            ExplorerMessage.Open(it.requiredString("token").also { if (!isKey16(it)) bodyError("token") })
        }
        "explorer_reset" -> ExplorerMessage.Reset.also { if (objectOrEmpty(body).isNotEmpty()) bodyError("reset") }
        "gallery_open" -> GalleryMessage.Open(objectOrEmpty(body).requiredString("token").also { if (!isKey16(it)) bodyError("token") })
        "gallery_changed" -> objectOrEmpty(body).let { GalleryMessage.Changed(it.containsKey("reset") && it.requiredBoolean("reset")) }
        else -> WebcamCodec.decode(type, body) ?: ScreenCodec.decode(type, body)
    }

    private fun session(o: JsonObject): MediaSessionInfo {
        val list = (o["actions"] as? JsonArray)?.takeIf { it.size <= 8 } ?: bodyError("actions")
        val actions = list.mapNotNull {
            val text = (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.contentOrNull ?: bodyError("actions")
            MediaAction.fromWireOrNull(text)
        }.toSet()
        val id = o.opaque("id")
        return MediaSessionInfo(
            id = id,
            appName = o.requiredString("app_name").bounded(0..64, "app_name"),
            title = o.requiredString("title").bounded(0..ExtLimits.MAX_MEDIA_TEXT_LEN, "title"),
            artist = o.requiredString("artist").bounded(0..ExtLimits.MAX_MEDIA_TEXT_LEN, "artist"),
            album = o.requiredString("album").bounded(0..ExtLimits.MAX_MEDIA_TEXT_LEN, "album"),
            state = PlaybackState.fromWire(o.enumText("state")),
            positionMs = o.optionalInt("position_ms", FeatureLimits.MAX_SAFE_INTEGER),
            durationMs = o.optionalInt("duration_ms", FeatureLimits.MAX_SAFE_INTEGER),
            updatedMs = o.requiredInteger("updated_ms", 0..FeatureLimits.MAX_SAFE_INTEGER),
            speedPermille = o.requiredInteger("speed", 0..8000L).toInt(),
            actions = actions,
            artwork = o.optionalOpaque("artwork"),
            icon = o.optionalOpaque("icon"),
        )
    }

    private fun artwork(obj: JsonObject): ExtMessage.MediaArtwork {
        val art = obj.opaque("art")
        val text = obj.requiredString("png")
        if (text.isEmpty() || text.length > (ExtLimits.MAX_ARTWORK_BYTES + 2) / 3 * 4 || text.contains('=')) bodyError("png")
        val bytes = try {
            Base64.getUrlDecoder().decode(text)
        } catch (e: IllegalArgumentException) {
            bodyError("png")
        }
        if (enc.encodeToString(bytes) != text || bytes.size > ExtLimits.MAX_ARTWORK_BYTES) bodyError("png")
        val size = pngDimensions(bytes) ?: bodyError("png")
        val max = ExtLimits.MAX_ARTWORK_DIMENSION.toLong()
        if (size.first !in 1..max || size.second !in 1..max) bodyError("png")
        return ExtMessage.MediaArtwork(art, bytes)
    }

    private val ORDER = listOf(MediaAction.PLAY, MediaAction.PAUSE, MediaAction.PREVIOUS, MediaAction.NEXT, MediaAction.SEEK)

    fun body(m: Message): JsonObject? = when (m) {
        is ExtMessage.NotificationReply -> buildJsonObject {
            put("request", m.request); put("key", m.key); put("reply", m.reply); put("text", m.text)
        }
        is ExtMessage.NotificationReplyResult -> buildJsonObject {
            put("request", m.request); put("key", m.key); put("result", m.result.wire)
        }
        is ExtMessage.MediaState -> buildJsonObject {
            put("rev", m.rev)
            put("sessions", buildJsonArray {
                m.sessions.forEach { s ->
                    add(buildJsonObject {
                        put("id", s.id); put("app_name", s.appName); put("title", s.title)
                        put("artist", s.artist); put("album", s.album); put("state", s.state.wire)
                        s.positionMs?.let { put("position_ms", it) }
                        s.durationMs?.let { put("duration_ms", it) }
                        put("updated_ms", s.updatedMs); put("speed", s.speedPermille)
                        put("actions", buildJsonArray { ORDER.filter { it in s.actions }.forEach { add(JsonPrimitive(it.wire)) } })
                        s.artwork?.let { put("artwork", it) }
                        s.icon?.let { put("icon", it) }
                    })
                }
            })
        }
        is ExtMessage.MediaArtwork -> buildJsonObject { put("art", m.art); put("png", enc.encodeToString(m.png)) }
        is ExtMessage.MediaControl -> buildJsonObject {
            put("request", m.request); put("session", m.session); put("action", m.action.wire)
            m.positionMs?.let { put("position_ms", it) }
        }
        is ExtMessage.MediaControlResult -> buildJsonObject {
            put("request", m.request); put("session", m.session); put("result", m.result.wire)
        }
        is ExtMessage.RingRequest -> buildJsonObject { put("request", m.request); put("seconds", m.seconds) }
        is ExtMessage.RingStop -> buildJsonObject { put("request", m.request) }
        is ExtMessage.RingState -> buildJsonObject {
            put("request", m.request); put("state", m.phase.wire)
            m.remainingS?.let { put("remaining_s", it) }
            m.reason?.let { put("reason", it.wire) }
        }
        is ExplorerMessage.Open -> buildJsonObject { put("token", m.token) }
        ExplorerMessage.Reset -> null
        is GalleryMessage.Open -> buildJsonObject { put("token", m.token) }
        is GalleryMessage.Changed -> if (m.reset) buildJsonObject { put("reset", true) } else null
        else -> WebcamCodec.body(m) ?: ScreenCodec.body(m)
    }
}
