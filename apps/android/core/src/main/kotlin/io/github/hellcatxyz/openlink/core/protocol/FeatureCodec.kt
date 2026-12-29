package io.github.hellcatxyz.openlink.core.protocol

import java.util.Base64
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Bodies of the M4 feature messages (specification §11.4–§11.6). The field order of checks
 * mirrors the Rust decoder; the shared fixtures pin the result.
 */
internal object FeatureCodec {
    private val enc = Base64.getUrlEncoder().withoutPadding()

    /** Decodes a known feature type, or returns `null` for a type this version does not know. */
    fun decode(type: String, body: JsonElement?): Message? = when (type) {
        "feature_state" -> decodeFeatureState(objectOrEmpty(body))
        "notification_snapshot_request" -> objectOrEmpty(body).let { Message.NotificationSnapshotRequest }
        "notification_snapshot" -> decodeSnapshot(objectOrEmpty(body))
        "notification_posted" -> objectOrEmpty(body).let { Message.NotificationPosted(decodeItem(it), it.requiredBoolean("alert")) }
        "notification_removed" -> objectOrEmpty(body).let {
            Message.NotificationRemoved(it.opaque("key"), it.requiredInteger("seq", 1..FeatureLimits.MAX_SAFE_INTEGER))
        }
        "notification_icon" -> decodeIcon(objectOrEmpty(body))
        "notification_dismiss" -> objectOrEmpty(body).let {
            Message.NotificationDismiss(it.requiredInteger("request", 1..Limits.MAX_MESSAGE_ID), it.opaque("key"))
        }
        "notification_dismiss_result" -> objectOrEmpty(body).let {
            val result = it.requiredString("result").bounded(Limits.KIND_LEN, "result")
            Message.NotificationDismissResult(
                it.requiredInteger("request", 1..Limits.MAX_MESSAGE_ID),
                it.opaque("key"),
                DismissResult.fromWire(result),
            )
        }
        "clipboard_text" -> decodeClipboardText(objectOrEmpty(body))
        "clipboard_ack" -> objectOrEmpty(body).let {
            val status = it.requiredString("status").bounded(Limits.KIND_LEN, "status")
            val reason = it.optionalString("reason")?.bounded(Limits.KIND_LEN, "reason")
            Message.ClipboardAck(it.opaque("transfer"), ClipStatus.fromWire(status), reason?.let(ClipReason::fromWire))
        }
        "file_offer" -> decodeFileOffer(objectOrEmpty(body))
        "file_response" -> objectOrEmpty(body).let {
            val reason = it.optionalString("reason")?.bounded(Limits.KIND_LEN, "reason")
            Message.FileResponse(it.key("transfer"), it.requiredBoolean("accepted"), reason?.let(FileRejectReason::fromWire), it.optionalKey("token"))
        }
        "file_cancel" -> objectOrEmpty(body).let {
            val reason = it.requiredString("reason").bounded(Limits.KIND_LEN, "reason")
            Message.FileCancel(it.key("transfer"), FileCancelReason.fromWire(reason))
        }
        else -> ExtCodec.decode(type, body)
    }

    private fun JsonObject.key(name: String): String = requiredString(name).also { if (!isKey16(it)) bodyError(name) }

    private fun JsonObject.optionalKey(name: String): String? = if (containsKey(name)) key(name) else null

    private fun JsonObject.optionalBoolean(name: String): Boolean = if (containsKey(name)) requiredBoolean(name) else false

    private fun decodeFileOffer(obj: JsonObject): Message.FileOffer {
        val transfer = obj.key("transfer")
        val items = (obj["files"] as? JsonArray)?.takeIf { it.size in 1..FileLimits.MAX_FILES } ?: bodyError("files")
        val files = items.map { item ->
            val o = item as? JsonObject ?: bodyError("files")
            OfferedFile(
                name = o.requiredString("name").bounded(1..FileLimits.MAX_NAME_LEN, "name"),
                size = o.requiredInteger("size", 0..FeatureLimits.MAX_SAFE_INTEGER),
            )
        }
        var total = 0L
        for (f in files) {
            total += f.size
            if (total > FeatureLimits.MAX_SAFE_INTEGER) bodyError("size")
        }
        return Message.FileOffer(transfer, files, obj.optionalKey("token"))
    }

    private fun JsonObject.opaque(key: String): String = requiredString(key).also { if (!isOpaqueId(it)) bodyError(key) }

    private fun JsonObject.optionalOpaque(key: String): String? = if (containsKey(key)) opaque(key) else null

    private fun decodeFeatureState(obj: JsonObject): Message.Features {
        val access = obj.optionalString("notification_access")?.bounded(Limits.KIND_LEN, "notification_access")
        return Message.Features(
            FeatureState(
                notificationsSend = obj.requiredBoolean("notifications_send"),
                notificationsReceive = obj.requiredBoolean("notifications_receive"),
                dismissSend = obj.requiredBoolean("dismiss_send"),
                dismissReceive = obj.requiredBoolean("dismiss_receive"),
                clipboardSend = obj.requiredBoolean("clipboard_send"),
                clipboardReceive = obj.requiredBoolean("clipboard_receive"),
                filesSend = obj.optionalBoolean("files_send"),
                filesReceive = obj.optionalBoolean("files_receive"),
                replySend = obj.optionalBoolean("reply_send"),
                replyReceive = obj.optionalBoolean("reply_receive"),
                mediaSend = obj.optionalBoolean("media_send"),
                mediaReceive = obj.optionalBoolean("media_receive"),
                ringSend = obj.optionalBoolean("ring_send"),
                ringReceive = obj.optionalBoolean("ring_receive"),
                screenSend = obj.optionalBoolean("screen_send"),
                screenReceive = obj.optionalBoolean("screen_receive"),
                webcamModes = if ("webcam_modes" in obj) obj.requiredInteger("webcam_modes", 0L..262143L).toInt() else null,
                webcamControls = if ("webcam_controls" in obj) obj.requiredInteger("webcam_controls", 0L..63L).toInt() else null,
                webcamSend = obj.optionalBoolean("webcam_send"),
                webcamReceive = obj.optionalBoolean("webcam_receive"),
                gallerySend = obj.optionalBoolean("gallery_send"),
                notificationAccess = access?.let(NotificationAccess::fromWire),
            ),
        )
    }

    private fun decodeItem(obj: JsonObject): NotificationItem {
        val key = obj.opaque("key")
        val seq = obj.requiredInteger("seq", 1..FeatureLimits.MAX_SAFE_INTEGER)
        val pkg = obj.requiredString("package").also { if (!isPackageName(it)) bodyError("package") }
        return NotificationItem(
            key = key,
            seq = seq,
            packageName = pkg,
            appName = obj.requiredString("app_name").bounded(1..FeatureLimits.MAX_APP_NAME_LEN, "app_name"),
            title = obj.requiredString("title").bounded(0..FeatureLimits.MAX_TITLE_LEN, "title"),
            text = obj.requiredString("text").bounded(0..FeatureLimits.MAX_TEXT_LEN, "text"),
            bigText = obj.optionalString("big_text")?.bounded(0..FeatureLimits.MAX_BIG_TEXT_LEN, "big_text"),
            postedMs = obj.requiredInteger("posted_ms", 0..FeatureLimits.MAX_SAFE_INTEGER),
            category = obj.optionalString("category")?.bounded(Limits.KIND_LEN, "category"),
            group = obj.optionalOpaque("group"),
            dismissible = obj.requiredBoolean("dismissible"),
            redacted = obj.requiredBoolean("redacted"),
            icon = obj.optionalOpaque("icon"),
            reply = obj.optionalOpaque("reply"),
        )
    }

    private fun decodeSnapshot(obj: JsonObject): Message.NotificationSnapshot {
        val items = (obj["items"] as? JsonArray)?.takeIf { it.size <= FeatureLimits.MAX_SNAPSHOT_ITEMS } ?: bodyError("items")
        val decoded = items.map { (it as? JsonObject)?.let(::decodeItem) ?: bodyError("items") }
        val part = obj.requiredInteger("part", 0L until FeatureLimits.MAX_SNAPSHOT_PARTS)
        return Message.NotificationSnapshot(
            snapshot = obj.requiredInteger("snapshot", 1..Limits.MAX_MESSAGE_ID),
            part = part.toInt(),
            last = obj.requiredBoolean("last"),
            asOf = obj.requiredInteger("as_of", 0..FeatureLimits.MAX_SAFE_INTEGER),
            items = decoded,
        )
    }

    private fun decodeIcon(obj: JsonObject): Message.NotificationIcon {
        val icon = obj.opaque("icon")
        val text = obj.requiredString("png")
        if (text.isEmpty() || text.length > (FeatureLimits.MAX_ICON_BYTES + 2) / 3 * 4 || text.contains('=')) bodyError("png")
        val bytes = try {
            Base64.getUrlDecoder().decode(text)
        } catch (e: IllegalArgumentException) {
            bodyError("png")
        }
        // Canonical form only: java.util.Base64 ignores non-zero trailing bits, Rust rejects them.
        if (enc.encodeToString(bytes) != text || bytes.size > FeatureLimits.MAX_ICON_BYTES) bodyError("png")
        val size = pngDimensions(bytes) ?: bodyError("png")
        val max = FeatureLimits.MAX_ICON_DIMENSION.toLong()
        if (size.first !in 1..max || size.second !in 1..max) bodyError("png")
        return Message.NotificationIcon(icon, bytes)
    }

    private fun decodeClipboardText(obj: JsonObject): Message.ClipboardText {
        val text = obj.requiredString("text").bounded(1..FeatureLimits.MAX_CLIPBOARD_TEXT_LEN, "text")
        if (text.contains('\u0000')) bodyError("text")
        val origin = obj.requiredString("origin").bounded(Limits.KIND_LEN, "origin")
        return Message.ClipboardText(
            transfer = obj.opaque("transfer"),
            text = text,
            sensitive = obj.requiredBoolean("sensitive"),
            origin = ClipOrigin.fromWire(origin),
            seq = obj.requiredInteger("seq", 1..FeatureLimits.MAX_SAFE_INTEGER),
        )
    }

    private fun item(i: NotificationItem): JsonObject = buildJsonObject { itemFields(i) }

    private fun kotlinx.serialization.json.JsonObjectBuilder.itemFields(i: NotificationItem) {
        put("key", i.key)
        put("seq", i.seq)
        put("package", i.packageName)
        put("app_name", i.appName)
        put("title", i.title)
        put("text", i.text)
        i.bigText?.let { put("big_text", it) }
        put("posted_ms", i.postedMs)
        i.category?.let { put("category", it) }
        i.group?.let { put("group", it) }
        put("dismissible", i.dismissible)
        put("redacted", i.redacted)
        i.icon?.let { put("icon", it) }
        i.reply?.let { put("reply", it) }
    }

    /** The body of a feature message, or `null` when it is empty or [m] is not a feature message. */
    fun body(m: Message): JsonObject? = when (m) {
        is Message.Features -> buildJsonObject {
            val s = m.state
            put("notifications_send", s.notificationsSend)
            put("notifications_receive", s.notificationsReceive)
            put("dismiss_send", s.dismissSend)
            put("dismiss_receive", s.dismissReceive)
            put("clipboard_send", s.clipboardSend)
            put("clipboard_receive", s.clipboardReceive)
            put("files_send", s.filesSend)
            put("files_receive", s.filesReceive)
            // v0.2 flags only when set, so a v0.1 PC sees the v0.1 shape.
            if (s.replySend) put("reply_send", true)
            if (s.replyReceive) put("reply_receive", true)
            if (s.mediaSend) put("media_send", true)
            if (s.mediaReceive) put("media_receive", true)
            if (s.ringSend) put("ring_send", true)
            if (s.ringReceive) put("ring_receive", true)
            if (s.screenSend) put("screen_send", true)
            if (s.screenReceive) put("screen_receive", true)
            s.webcamModes?.let { put("webcam_modes", it) }
            s.webcamControls?.let { put("webcam_controls", it) }
            if (s.webcamSend) put("webcam_send", true)
            if (s.webcamReceive) put("webcam_receive", true)
            if (s.gallerySend) put("gallery_send", true)
            s.notificationAccess?.let { put("notification_access", it.wire) }
        }
        Message.NotificationSnapshotRequest -> null
        is Message.NotificationSnapshot -> buildJsonObject {
            put("snapshot", m.snapshot)
            put("part", m.part)
            put("last", m.last)
            put("as_of", m.asOf)
            put("items", buildJsonArray { m.items.forEach { add(item(it)) } })
        }
        is Message.NotificationPosted -> buildJsonObject {
            itemFields(m.item)
            put("alert", m.alert)
        }
        is Message.NotificationRemoved -> buildJsonObject {
            put("key", m.key)
            put("seq", m.seq)
        }
        is Message.NotificationIcon -> buildJsonObject {
            put("icon", m.icon)
            put("png", enc.encodeToString(m.png))
        }
        is Message.NotificationDismiss -> buildJsonObject {
            put("request", m.request)
            put("key", m.key)
        }
        is Message.NotificationDismissResult -> buildJsonObject {
            put("request", m.request)
            put("key", m.key)
            put("result", m.result.wire)
        }
        is Message.ClipboardText -> buildJsonObject {
            put("transfer", m.transfer)
            put("text", m.text)
            put("sensitive", m.sensitive)
            put("origin", m.origin.wire)
            put("seq", m.seq)
        }
        is Message.ClipboardAck -> buildJsonObject {
            put("transfer", m.transfer)
            put("status", m.status.wire)
            m.reason?.let { put("reason", it.wire) }
        }
        is Message.FileOffer -> buildJsonObject {
            put("transfer", m.transfer)
            put("files", buildJsonArray { m.files.forEach { f -> add(buildJsonObject { put("name", f.name); put("size", f.size) }) } })
            m.token?.let { put("token", it) }
        }
        is Message.FileResponse -> buildJsonObject {
            put("transfer", m.transfer)
            put("accepted", m.accepted)
            m.reason?.let { put("reason", it.wire) }
            m.token?.let { put("token", it) }
        }
        is Message.FileCancel -> buildJsonObject {
            put("transfer", m.transfer)
            put("reason", m.reason.wire)
        }
        else -> ExtCodec.body(m)
    }
}
