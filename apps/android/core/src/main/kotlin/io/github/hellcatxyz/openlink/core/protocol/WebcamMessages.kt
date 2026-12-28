package io.github.hellcatxyz.openlink.core.protocol

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** A separately authorized webcam session. No start request implies consent. */
public sealed interface WebcamMessage : Message {
    public val stream: String

    public data class Start(override val stream: String, val token: String, val front: Boolean) : WebcamMessage {
        init { require(isKey16(stream)); require(isKey16(token)) }
        override val typeName: String get() = "webcam_start"
        override fun toString(): String = "WebcamStart(front=$front)"
    }
    public data class Approved(override val stream: String) : WebcamMessage {
        init { require(isKey16(stream)) }
        override val typeName: String get() = "webcam_approved"
    }
    public data class Stop(override val stream: String) : WebcamMessage {
        init { require(isKey16(stream)) }
        override val typeName: String get() = "webcam_stop"
    }
    public data class Keyframe(override val stream: String) : WebcamMessage {
        init { require(isKey16(stream)) }
        override val typeName: String get() = "webcam_keyframe"
    }
}

internal object WebcamCodec {
    private fun JsonObject.key(name: String): String =
        requiredString(name).also { if (!isKey16(it)) bodyError(name) }

    fun decode(type: String, body: JsonElement?): Message? = when (type) {
        "webcam_start" -> objectOrEmpty(body).let { WebcamMessage.Start(it.key("stream"), it.key("token"), it.requiredBoolean("front")) }
        "webcam_approved" -> WebcamMessage.Approved(objectOrEmpty(body).key("stream"))
        "webcam_stop" -> WebcamMessage.Stop(objectOrEmpty(body).key("stream"))
        "webcam_keyframe" -> WebcamMessage.Keyframe(objectOrEmpty(body).key("stream"))
        else -> null
    }

    fun body(message: Message): JsonObject? = when (message) {
        is WebcamMessage.Start -> buildJsonObject {
            put("stream", message.stream); put("token", message.token); put("front", message.front)
        }
        is WebcamMessage -> buildJsonObject { put("stream", message.stream) }
        else -> null
    }
}
