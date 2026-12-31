package io.github.hellcatxyz.openlink.core.protocol

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

public sealed interface ExplorerMessage : Message {
    public data class Open(val token: String) : ExplorerMessage {
        override val typeName: String get() = "explorer_open"
        init { require(isKey16(token)) }
    }
    public data object Reset : ExplorerMessage {
        override val typeName: String get() = "explorer_reset"
    }
}

/** Sequential, lease-scoped requests. Reject duplicate keys, unknown fields and coercions. */
public class ExplorerWire {
    public data class Request(
        val seq: Int, val op: String, val id: String?, val to: String?, val name: String?,
        val offset: Int, val size: Long?, val keep: Boolean,
        val start: Long = 0, val digest: String? = null, val version: String? = null,
    )

    public companion object {
        public const val MIN_RESUME: Long = 8L shl 20
        public const val MAX_RESUME: Long = 1L shl 30
    }

    private var last = 0

    public fun decode(payload: ByteArray): Request {
        require(payload.size in 1..8192 && JsonCheck.scan(payload) == null)
        val obj = Json.parseToJsonElement(payload.decodeToString(throwOnInvalidSequence = true)) as? JsonObject
            ?: throw IllegalArgumentException()
        require(JsonCheck.fieldCount(payload) == obj.size)
        fun text(key: String) = (obj[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
            ?: throw IllegalArgumentException(key)
        fun number(key: String) = (obj[key] as? JsonPrimitive)?.takeUnless { it.isString }?.content?.toLongOrNull()
            ?: throw IllegalArgumentException(key)
        val seq = number("seq").also { require(it in last.toLong()+1..Int.MAX_VALUE.toLong()) }.toInt()
        last = seq
        val op = text("op")
        val fields = when (op) {
            "roots" -> emptyList()
            "list" -> listOf("id", "offset")
            "stat", "delete", "thumbnail", "preview", "pdf" -> listOf("id")
            "mkdir", "rename" -> listOf("id", "name", "keep")
            "copy", "move" -> listOf("id", "to", "keep")
            "upload" -> listOf("id", "name", "size", "keep")
            "download", "prepare_read" -> listOf("id", "size")
            "prepare_write" -> listOf("id", "name", "size", "keep", "digest", "version")
            "push", "pull" -> listOf("id", "start", "digest")
            else -> throw IllegalArgumentException()
        }
        require(obj.keys == (fields + listOf("op", "seq")).toSet())
        fun id(key: String) = if (key in fields) text(key).also { require(isKey16(it)) } else null
        val name = if ("name" in fields) text("name").also { name ->
            require(name.isNotBlank() && name == name.trim() && !name.endsWith('.') &&
                name.encodeToByteArray(throwOnInvalidSequence = true).size <= 255 &&
                name.none { it.isISOControl() || it in "/\\:*?\"<>|" || it in '\u202a'..'\u202e' || it in '\u2066'..'\u2069' })
        } else null
        val keep = if ("keep" in fields) when (obj["keep"]) {
            JsonPrimitive(true) -> true
            JsonPrimitive(false) -> false
            else -> throw IllegalArgumentException()
        } else false
        fun hash(key: String) = if (key in fields) text(key).also { hash ->
            require(hash.length == 64 && hash.all { it in '0'..'9' || it in 'a'..'f' })
        } else null
        return Request(seq, op, id("id"), id("to"), name,
            if ("offset" in fields) number("offset").also { require(it in 0..16384) }.toInt() else 0,
            if ("size" in fields) number("size").also { require(it in 0..FeatureLimits.MAX_SAFE_INTEGER) } else null, keep,
            if ("start" in fields) number("start").also { require(it in 0..MAX_RESUME) } else 0,
            hash("digest"), hash("version"))
    }
}
