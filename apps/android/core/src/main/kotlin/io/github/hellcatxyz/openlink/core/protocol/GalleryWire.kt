package io.github.hellcatxyz.openlink.core.protocol

import java.io.DataInputStream
import java.io.DataOutputStream
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** The bounded request/response framing of the separate gallery channel. */
public object GalleryWire {
    public const val MAX_REQUEST: Int = 8192
    public const val MAX_CATALOG: Int = 256 * 1024
    public const val MAX_THUMBNAIL: Int = 256 * 1024
    public const val MAX_RANGE: Int = 2 * 1024 * 1024
    public const val PAGE_SIZE: Int = 96

    public enum class View { ALL, PHOTOS, VIDEOS, RECENT, ALBUMS }
    public enum class Sort { DATE, NAME, SIZE, TYPE }

    public sealed interface Request {
        public data class ListMedia(val view: View, val album: String?, val search: String, val sort: Sort, val offset: Int) : Request
        public data class Thumbnail(val id: String) : Request
        public data class Read(val id: String, val offset: Long, val length: Int) : Request
        public data class Download(val ids: List<String>, val album: String?, val offset: Int) : Request
    }

    public fun read(input: DataInputStream): ByteArray {
        val size = input.readInt()
        require(size in 1..MAX_REQUEST)
        return ByteArray(size).also(input::readFully)
    }

    public fun decode(payload: ByteArray): Request {
        require(payload.size in 1..MAX_REQUEST && JsonCheck.scan(payload) == null)
        val obj = Json.parseToJsonElement(payload.decodeToString(throwOnInvalidSequence = true)) as? JsonObject
            ?: throw IllegalArgumentException("request")
        return when (obj.text("op")) {
            "list" -> Request.ListMedia(
                View.valueOf(obj.text("view").uppercase(java.util.Locale.ROOT)),
                obj.optionalId("album"),
                obj.text("search").also { require(it.length <= 128 && '\u0000' !in it) },
                Sort.valueOf(obj.text("sort").uppercase(java.util.Locale.ROOT)),
                obj.number("offset", 0..Int.MAX_VALUE.toLong()).toInt(),
            )
            "thumbnail" -> Request.Thumbnail(obj.id("id"))
            "read" -> Request.Read(
                obj.id("id"),
                obj.number("offset", 0..FeatureLimits.MAX_SAFE_INTEGER),
                obj.number("length", 1..MAX_RANGE.toLong()).toInt(),
            )
            "download" -> {
                val ids = (obj["ids"] as? JsonArray)?.let { array ->
                    require(array.size <= FileLimits.MAX_FILES)
                    array.map { checkedId((it as? JsonPrimitive)?.takeIf(JsonPrimitive::isString)?.content) }.distinct()
                } ?: throw IllegalArgumentException("ids")
                val album = obj.optionalId("album")
                val offset = obj.number("offset", 0..Int.MAX_VALUE.toLong()).toInt()
                require(if (album == null) ids.isNotEmpty() && offset == 0 else ids.isEmpty())
                Request.Download(ids, album, offset)
            }
            else -> throw IllegalArgumentException("operation")
        }
    }

    public fun respond(output: DataOutputStream, status: Int, bytes: ByteArray) {
        require(status in 0..5 && bytes.size <= MAX_RANGE && (status == 0 || bytes.isEmpty()))
        output.writeByte(status)
        output.writeInt(bytes.size)
        output.write(bytes)
        output.flush()
    }

    private fun JsonObject.text(key: String): String = (get(key) as? JsonPrimitive)
        ?.takeIf(JsonPrimitive::isString)?.content ?: throw IllegalArgumentException(key)

    private fun JsonObject.number(key: String, range: LongRange): Long =
        (get(key) as? JsonPrimitive)?.takeUnless(JsonPrimitive::isString)?.content?.toLongOrNull()
            ?.takeIf { it in range } ?: throw IllegalArgumentException(key)

    private fun checkedId(value: String?): String {
        require(value != null && isKey16(value))
        return value
    }

    private fun JsonObject.id(key: String): String = checkedId(text(key))

    private fun JsonObject.optionalId(key: String): String? =
        if (get(key) == null || get(key) == kotlinx.serialization.json.JsonNull) null else id(key)
}
