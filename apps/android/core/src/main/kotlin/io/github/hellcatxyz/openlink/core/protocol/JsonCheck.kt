package io.github.hellcatxyz.openlink.core.protocol

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * Strictness checks that make kotlinx.serialization accept exactly what serde_json accepts
 * (specification §3). The Rust implementation applies the same byte scan.
 */
internal object JsonCheck {
    /** Byte-level scan before parsing: nesting depth and raw control characters in strings. */
    fun scan(payload: ByteArray): String? {
        var depth = 0
        var inString = false
        var escaped = false
        for (b in payload) {
            val byte = b.toInt() and 0xFF
            if (inString) {
                when {
                    escaped -> escaped = false
                    byte == '\\'.code -> escaped = true
                    byte == '"'.code -> inString = false
                    byte < 0x20 -> return "raw control character in string"
                }
                continue
            }
            when (byte) {
                '"'.code -> inString = true
                '{'.code, '['.code -> {
                    depth++
                    if (depth > Limits.MAX_JSON_DEPTH) return "nesting too deep"
                }
                '}'.code, ']'.code -> if (depth > 0) depth--
            }
        }
        return null
    }

    private val NUMBER = Regex("-?(0|[1-9][0-9]*)(\\.[0-9]+)?([eE][+-]?[0-9]+)?")

    /**
     * Tree walk after parsing. kotlinx accepts unquoted literals (`abc`, `NaN`), out-of-range
     * numbers and unpaired surrogate escapes, all of which serde_json rejects. Depth is already
     * bounded by [scan], so recursion is safe.
     */
    fun isStrict(element: JsonElement): Boolean = when (element) {
        is JsonObject -> element.all { (key, value) -> hasPairedSurrogates(key) && isStrict(value) }
        is JsonArray -> element.all(::isStrict)
        JsonNull -> true
        is JsonPrimitive -> if (element.isString) {
            hasPairedSurrogates(element.content)
        } else {
            val content = element.content
            content == "true" || content == "false" ||
                (NUMBER.matches(content) && content.toDouble().isFinite())
        }
    }

    private fun hasPairedSurrogates(s: String): Boolean {
        var i = 0
        while (i < s.length) {
            val c = s[i]
            if (c.isHighSurrogate()) {
                if (i + 1 >= s.length || !s[i + 1].isLowSurrogate()) return false
                i += 2
                continue
            }
            if (c.isLowSurrogate()) return false
            i++
        }
        return true
    }
}
