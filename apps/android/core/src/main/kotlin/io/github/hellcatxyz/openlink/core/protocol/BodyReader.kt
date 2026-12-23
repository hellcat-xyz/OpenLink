package io.github.hellcatxyz.openlink.core.protocol

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** A body field violated the specification; [field] names it for logs. */
internal class BodyFailure(val code: ErrorCode, val field: String) : Exception(null, null, false, false)

internal fun bodyError(field: String, code: ErrorCode = ErrorCode.MALFORMED_MESSAGE): Nothing =
    throw BodyFailure(code, field)

internal fun objectOrEmpty(body: JsonElement?): JsonObject = when (body) {
    null -> JsonObject(emptyMap())
    is JsonObject -> body
    else -> bodyError("body is not an object")
}

internal fun JsonObject.requiredString(key: String): String {
    val p = this[key] as? JsonPrimitive
    if (p == null || !p.isString) bodyError(key)
    return p.content
}

internal fun JsonObject.optionalString(key: String): String? = if (containsKey(key)) requiredString(key) else null

internal fun String.bounded(range: IntRange, key: String): String =
    if (utf8Length() in range) this else bodyError(key)

internal fun JsonObject.requiredBoolean(key: String): Boolean {
    val p = this[key] as? JsonPrimitive
    if (p == null || p.isString || p is JsonNull || (p.content != "true" && p.content != "false")) bodyError(key)
    return p.content == "true"
}

private val INTEGER = Regex("-?[0-9]{1,19}")

/** An optional JSON integer in [range]; `1.0`, `1e0` and quoted numbers are not integers. */
internal fun JsonObject.integer(key: String, range: LongRange): Long? {
    val p = this[key] ?: return null
    if (p !is JsonPrimitive || p.isString || !INTEGER.matches(p.content)) bodyError(key)
    val value = p.content.toLongOrNull() ?: bodyError(key)
    if (value !in range) bodyError(key)
    return value
}

internal fun JsonObject.requiredInteger(key: String, range: LongRange): Long = integer(key, range) ?: bodyError(key)
