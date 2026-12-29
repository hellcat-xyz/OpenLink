package io.github.hellcatxyz.openlink.core.protocol

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** A separately authorized webcam session. No start request implies consent. */
public sealed interface WebcamMessage : Message {
    public val stream: String

    public data class Start(override val stream: String, val token: String, val front: Boolean, val mode: Int? = null) : WebcamMessage {
        init { require(isKey16(stream)); require(isKey16(token)); require(mode == null || mode in 0..8) }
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
    public data class Adjust(override val stream: String, val control: Int, val value: Int) : WebcamMessage {
        init { require(isKey16(stream)); require(control in 0..2); require(value in 0..1000); require(control != 2 || value == 0 || value == 1000) }
        override val typeName: String get() = "webcam_adjust"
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
        "webcam_start" -> objectOrEmpty(body).let { WebcamMessage.Start(it.key("stream"), it.key("token"), it.requiredBoolean("front"),
            if ("mode" in it) it.requiredInteger("mode", 0L..8L).toInt() else null) }
        "webcam_adjust" -> objectOrEmpty(body).let {
            val control = it.requiredInteger("control", 0L..2L).toInt()
            val value = it.requiredInteger("value", 0L..1000L).toInt()
            if (control == 2 && value != 0 && value != 1000) bodyError("value")
            WebcamMessage.Adjust(it.key("stream"), control, value)
        }
        "webcam_approved" -> WebcamMessage.Approved(objectOrEmpty(body).key("stream"))
        "webcam_stop" -> WebcamMessage.Stop(objectOrEmpty(body).key("stream"))
        "webcam_keyframe" -> WebcamMessage.Keyframe(objectOrEmpty(body).key("stream"))
        else -> null
    }

    fun body(message: Message): JsonObject? = when (message) {
        is WebcamMessage.Start -> buildJsonObject {
            put("stream", message.stream); put("token", message.token); put("front", message.front)
            message.mode?.let { put("mode", it) }
        }
        is WebcamMessage.Adjust -> buildJsonObject {
            put("stream", message.stream); put("control", message.control); put("value", message.value)
        }
        is WebcamMessage -> buildJsonObject { put("stream", message.stream) }
        else -> null
    }
}
