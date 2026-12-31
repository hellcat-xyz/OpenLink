package io.github.hellcatxyz.openlink.core.protocol

/**
 * Strictness checks that make kotlinx.serialization accept exactly what serde_json accepts
 * (specification §3).
 *
 * The scan runs on the raw payload before parsing, so it also covers every value of a repeated
 * key. kotlinx keeps only the last occurrence in its tree, which a check after parsing could never
 * see; serde_json validates every occurrence while parsing. The scan checks tokens only: string
 * escapes (including surrogate pairing), raw control characters in strings, bare literals and
 * numbers, and nesting depth. kotlinx still parses and validates the structure. The Rust
 * implementation applies the same depth and control-character scan before serde_json.
 */
internal object JsonCheck {
    private val NUMBER = Regex("-?(0|[1-9][0-9]*)(\\.[0-9]+)?([eE][+-]?[0-9]+)?")
    private const val UNPAIRED = "unpaired surrogate escape"

    private class ScanFailure(val reason: String) : Exception(reason, null, false, false)

    private fun fail(reason: String): Nothing = throw ScanFailure(reason)

    /** Returns why [payload] is not strict JSON, or `null` if the scan found nothing. */
    fun scan(payload: ByteArray): String? = try {
        scanOrThrow(payload)
        null
    } catch (e: ScanFailure) {
        e.reason
    }

    private fun scanOrThrow(p: ByteArray) {
        var depth = 0
        var i = 0
        while (i < p.size) {
            when (p[i].toInt() and 0xFF) {
                '"'.code -> i = skipString(p, i + 1)
                '{'.code, '['.code -> {
                    depth++
                    if (depth > Limits.MAX_JSON_DEPTH) fail("nesting too deep")
                    i++
                }
                '}'.code, ']'.code -> {
                    if (depth > 0) depth--
                    i++
                }
                ','.code, ':'.code, ' '.code, '\t'.code, '\n'.code, '\r'.code -> i++
                else -> i = checkToken(p, i)
            }
        }
    }

    /** On previously scanned flat objects, counting separators detects even escaped duplicate keys. */
    fun fieldCount(p: ByteArray): Int {
        var i = 0
        var fields = 0
        while (i < p.size) {
            when (p[i++].toInt()) {
                '"'.code -> i = skipString(p, i)
                ':'.code -> fields++
            }
        }
        return fields
    }

    /** Validates one string body starting after its opening quote; returns the index after it. */
    private fun skipString(p: ByteArray, start: Int): Int {
        var i = start
        var pendingHigh = false
        while (i < p.size) {
            val b = p[i].toInt() and 0xFF
            when {
                b == '"'.code -> {
                    if (pendingHigh) fail(UNPAIRED)
                    return i + 1
                }
                b == '\\'.code -> {
                    if (i + 1 >= p.size) return p.size
                    val escape = p[i + 1].toInt().toChar()
                    if (escape == 'u') {
                        val unit = hex4(p, i + 2).toChar()
                        when {
                            unit.isHighSurrogate() -> if (pendingHigh) fail(UNPAIRED) else pendingHigh = true
                            unit.isLowSurrogate() -> if (pendingHigh) pendingHigh = false else fail(UNPAIRED)
                            pendingHigh -> fail(UNPAIRED)
                        }
                        i += 6
                    } else {
                        if (pendingHigh) fail(UNPAIRED)
                        if (escape !in "\"\\/bfnrt") fail("invalid escape")
                        i += 2
                    }
                }
                b < 0x20 -> fail("raw control character in string")
                else -> {
                    if (pendingHigh) fail(UNPAIRED)
                    i++
                }
            }
        }
        // Unterminated; the parser rejects it.
        return p.size
    }

    private fun hex4(p: ByteArray, start: Int): Int {
        if (start + 4 > p.size) fail("invalid escape")
        var value = 0
        for (k in start until start + 4) {
            val digit = Character.digit(p[k].toInt().toChar(), 16)
            if (digit < 0 || p[k] < 0) fail("invalid escape")
            value = value * 16 + digit
        }
        return value
    }

    /** Validates a bare token (literal or number) outside strings; returns the index after it. */
    private fun checkToken(p: ByteArray, start: Int): Int {
        var end = start
        while (end < p.size && !isDelimiter(p[end].toInt() and 0xFF)) end++
        val token = String(p, start, end - start, Charsets.ISO_8859_1)
        val valid = token == "true" || token == "false" || token == "null" ||
            (NUMBER.matches(token) && token.toDouble().isFinite())
        if (!valid) fail("invalid literal or number")
        return end
    }

    private fun isDelimiter(b: Int): Boolean =
        b == '{'.code || b == '}'.code || b == '['.code || b == ']'.code || b == ','.code || b == ':'.code ||
            b == '"'.code || b == ' '.code || b == '\t'.code || b == '\n'.code || b == '\r'.code
}
