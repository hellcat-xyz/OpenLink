package io.github.hellcatxyz.openlink.core.features

import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.NotificationItem
import io.github.hellcatxyz.openlink.core.protocol.ProtocolCodec
import io.github.hellcatxyz.openlink.core.protocol.Envelope
import io.github.hellcatxyz.openlink.core.protocol.MessageId
import io.github.hellcatxyz.openlink.core.protocol.utf8Bytes

/**
 * Notification text for the wire: control characters other than line feed and tab removed,
 * surrounding whitespace trimmed, and cut at a character boundary (never inside a surrogate
 * pair) to at most [maxBytes] UTF-8 bytes, ending with an ellipsis when cut.
 */
public fun sanitizeText(input: CharSequence?, maxBytes: Int): String {
    if (input == null) return ""
    val clean = buildString(input.length) {
        var i = 0
        while (i < input.length) {
            val c = input[i]
            when {
                c.isHighSurrogate() && i + 1 < input.length && input[i + 1].isLowSurrogate() -> {
                    append(c)
                    append(input[i + 1])
                    i++
                }
                c.isSurrogate() -> Unit // unpaired: not representable in UTF-8
                c == '\n' || c == '\t' -> append(c)
                c == '\r' -> Unit
                c.isISOControl() || c == '\u2028' || c == '\u2029' -> append(' ')
                else -> append(c)
            }
            i++
        }
    }.trim()
    if (clean.utf8Bytes() <= maxBytes) return clean
    val ellipsis = "…"
    val budget = maxBytes - ellipsis.utf8Bytes()
    var bytes = 0
    var end = 0
    while (end < clean.length) {
        val cp = clean.codePointAt(end)
        val n = String(Character.toChars(cp)).utf8Bytes()
        if (bytes + n > budget) break
        bytes += n
        end += Character.charCount(cp)
    }
    return clean.substring(0, end).trimEnd() + ellipsis
}

private fun String.utf8Bytes(): Int = utf8Bytes(this)

/**
 * Splits a snapshot into parts of at most 32 items whose encoded size stays below
 * [FeatureLimits.SNAPSHOT_PART_BUDGET]. At most 200 items and 16 parts; an empty set is one
 * empty final part (specification §11.5.2).
 */
public fun snapshotParts(snapshot: Long, asOf: Long, items: List<NotificationItem>): List<Message.NotificationSnapshot> {
    val bounded = items.take(FeatureLimits.MAX_NOTIFICATIONS)
    val parts = mutableListOf<MutableList<NotificationItem>>(mutableListOf())
    var size = 0
    for (item in bounded) {
        val itemSize = encodedSize(item)
        val current = parts.last()
        if (current.isNotEmpty() && (current.size == FeatureLimits.MAX_SNAPSHOT_ITEMS || size + itemSize > FeatureLimits.SNAPSHOT_PART_BUDGET)) {
            if (parts.size == FeatureLimits.MAX_SNAPSHOT_PARTS) break
            parts.add(mutableListOf())
            size = 0
        }
        parts.last().add(item)
        size += itemSize
    }
    return parts.mapIndexed { index, part ->
        Message.NotificationSnapshot(snapshot, index, index == parts.lastIndex, asOf, part)
    }
}

private fun encodedSize(item: NotificationItem): Int =
    ProtocolCodec.encode(Envelope(MessageId(1), null, Message.NotificationPosted(item, false))).size
