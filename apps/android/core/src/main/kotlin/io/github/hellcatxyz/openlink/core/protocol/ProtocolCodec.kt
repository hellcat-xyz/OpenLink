package io.github.hellcatxyz.openlink.core.protocol

import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** The connection state that decides which messages are allowed (specification §5). */
public enum class ConnState { AWAITING_HELLO, ESTABLISHED }

/** A payload could not be accepted. [detail] is a short diagnostic and never contains peer data. */
public data class DecodeError(
    val code: ErrorCode,
    val fatal: Boolean,
    val replyTo: MessageId?,
    val detail: String,
)

/** Result of [ProtocolCodec.decode]. */
public sealed interface DecodeResult {
    public data class Ok(val envelope: Envelope) : DecodeResult
    public data class Failed(val error: DecodeError) : DecodeResult
}

/**
 * Encoding and two-phase decoding of protocol v1 payloads. The steps and their order match the
 * Rust implementation exactly, so both report the same code for the same input; the shared
 * fixtures in protocol/fixtures/v1 pin this down.
 */
public object ProtocolCodec {
    private val TYPE_PATTERN = Regex("[a-z][a-z0-9_]{0,63}")
    private val ID_PATTERN = Regex("[0-9]{1,10}")

    /** Decodes one frame payload received in [state]. Never throws. */
    public fun decode(payload: ByteArray, state: ConnState): DecodeResult = try {
        DecodeResult.Ok(decodeOrThrow(payload, state))
    } catch (e: DecodeFailure) {
        DecodeResult.Failed(e.error)
    }

    /** Encodes an envelope as its canonical JSON object (`body` omitted when empty). */
    public fun encodeToJson(envelope: Envelope): JsonObject = buildJsonObject {
        put("type", envelope.message.typeName)
        put("id", envelope.id.value)
        envelope.replyTo?.let { put("reply_to", it.value) }
        when (val m = envelope.message) {
            is Message.Hello -> put(
                "body",
                buildJsonObject {
                    put("protocol", Limits.PROTOCOL_VERSION)
                    put("app_version", m.appVersion)
                    put("device_name", m.deviceName)
                    put("device_kind", m.deviceKind.wire)
                    put("platform", m.platform)
                    put("capabilities", buildJsonArray { m.capabilities.forEach { add(JsonPrimitive(it)) } })
                },
            )
            Message.Ping, Message.Pong -> Unit
            is Message.Error -> put(
                "body",
                buildJsonObject {
                    put("code", m.code.wire)
                    m.message?.let { put("message", it) }
                },
            )
            is Message.Goodbye -> put("body", buildJsonObject { put("reason", m.reason.wire) })
            is Message.PairRequest -> put("body", buildJsonObject { put("proof", b64(m.proof)) })
            is Message.PairChallenge -> put("body", buildJsonObject { put("nonce", b64(m.nonce)) })
            Message.PairAccepted, Message.Unpair -> Unit
            is Message.PairRejected -> put("body", buildJsonObject { put("reason", m.reason.wire) })
            is Message.DeviceInfo -> put(
                "body",
                buildJsonObject {
                    put("model", m.model)
                    put("manufacturer", m.manufacturer)
                    put("os_version", m.osVersion)
                    m.apiLevel?.let { put("api_level", it) }
                },
            )
            is Message.Battery -> put(
                "body",
                buildJsonObject {
                    put("level", m.level)
                    put("charging", m.charging)
                    put("plugged", m.plugged.wire)
                },
            )
        }
    }

    private fun b64(bytes: ByteArray): String = java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

    /** Encodes an envelope as a UTF-8 JSON payload ready for framing. */
    public fun encode(envelope: Envelope): ByteArray =
        Json.encodeToString(JsonObject.serializer(), encodeToJson(envelope)).encodeToByteArray()

    private class DecodeFailure(val error: DecodeError) : Exception(null, null, false, false)

    private fun fatal(code: ErrorCode, replyTo: MessageId?, detail: String): Nothing =
        throw DecodeFailure(DecodeError(code, fatal = true, replyTo = replyTo, detail = detail))

    private fun nonFatal(code: ErrorCode, replyTo: MessageId, detail: String): Nothing =
        throw DecodeFailure(DecodeError(code, fatal = false, replyTo = replyTo, detail = detail))

    /** A body field violated the specification. */
    private class BodyFailure(val code: ErrorCode, val field: String) : Exception(null, null, false, false)

    private fun bodyError(field: String, code: ErrorCode = ErrorCode.MALFORMED_MESSAGE): Nothing =
        throw BodyFailure(code, field)

    private fun decodeOrThrow(payload: ByteArray, state: ConnState): Envelope {
        JsonCheck.scan(payload)?.let { fatal(ErrorCode.MALFORMED_FRAME, null, it) }
        val text = strictUtf8(payload) ?: fatal(ErrorCode.MALFORMED_FRAME, null, "invalid UTF-8")
        val root = try {
            Json.parseToJsonElement(text)
        } catch (e: SerializationException) {
            fatal(ErrorCode.MALFORMED_FRAME, null, "not JSON")
        } catch (e: IllegalArgumentException) {
            fatal(ErrorCode.MALFORMED_FRAME, null, "not JSON")
        }
        if (root !is JsonObject) {
            fatal(ErrorCode.MALFORMED_FRAME, null, "not a JSON object")
        }

        // `id` first, so later envelope errors can name the message.
        val id = readId(root["id"]) ?: fatal(ErrorCode.MALFORMED_MESSAGE, null, "id")
        val type = (root["type"] as? JsonPrimitive)
            ?.takeIf { it.isString && TYPE_PATTERN.matches(it.content) }
            ?.content
            ?: fatal(ErrorCode.MALFORMED_MESSAGE, id, "type")
        val replyTo = root["reply_to"]?.let { readId(it) ?: fatal(ErrorCode.MALFORMED_MESSAGE, id, "reply_to") }
        val body = root["body"]

        val message = try {
            when (state) {
                ConnState.AWAITING_HELLO -> when (type) {
                    "hello" -> decodeHello(body)
                    "goodbye" -> decodeGoodbye(body)
                    else -> fatal(ErrorCode.INVALID_STATE, id, "expected hello")
                }
                ConnState.ESTABLISHED -> when (type) {
                    "hello" -> fatal(ErrorCode.INVALID_STATE, id, "second hello")
                    "ping" -> objectOrEmpty(body).let { Message.Ping }
                    "pong" -> objectOrEmpty(body).let { Message.Pong }
                    "error" -> decodeError(body)
                    "goodbye" -> decodeGoodbye(body)
                    "pair_request" -> Message.PairRequest(objectOrEmpty(body).fixedBytes("proof", 32))
                    "pair_challenge" -> Message.PairChallenge(objectOrEmpty(body).fixedBytes("nonce", 16))
                    "pair_accepted" -> objectOrEmpty(body).let { Message.PairAccepted }
                    "pair_rejected" -> Message.PairRejected(PairRejectReason.fromWire(objectOrEmpty(body).requiredString("reason")))
                    "unpair" -> objectOrEmpty(body).let { Message.Unpair }
                    "device_info" -> decodeDeviceInfo(body)
                    "battery" -> decodeBattery(body)
                    else -> nonFatal(ErrorCode.UNSUPPORTED_MESSAGE, id, "unknown type")
                }
            }
        } catch (e: BodyFailure) {
            // Everything before hello is fatal; after it, a bad body is reported and skipped.
            when (state) {
                ConnState.AWAITING_HELLO -> fatal(e.code, id, e.field)
                ConnState.ESTABLISHED -> nonFatal(e.code, id, e.field)
            }
        }
        return Envelope(id, replyTo, message)
    }

    private fun strictUtf8(bytes: ByteArray): String? = try {
        Charsets.UTF_8.newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
            .decode(ByteBuffer.wrap(bytes))
            .toString()
    } catch (e: CharacterCodingException) {
        null
    }

    /** A JSON integer in `1..4294967295`; `1.0`, `1e0` and quoted numbers are not integers. */
    private fun readId(element: JsonElement?): MessageId? {
        val primitive = element as? JsonPrimitive ?: return null
        if (primitive.isString || primitive is JsonNull || !ID_PATTERN.matches(primitive.content)) return null
        val value = primitive.content.toLong()
        return if (value in 1..Limits.MAX_MESSAGE_ID) MessageId(value) else null
    }

    private fun objectOrEmpty(body: JsonElement?): JsonObject = when (body) {
        null -> JsonObject(emptyMap())
        is JsonObject -> body
        else -> bodyError("body is not an object")
    }

    private fun JsonObject.requiredString(key: String): String {
        val p = this[key] as? JsonPrimitive
        if (p == null || !p.isString) bodyError(key)
        return p.content
    }

    private fun String.bounded(range: IntRange, key: String): String =
        if (utf8Length() in range) this else bodyError(key)

    private fun decodeHello(body: JsonElement?): Message.Hello {
        // An absent body has no protocol field: a version problem, not a schema problem.
        if (body == null) bodyError("protocol", ErrorCode.UNSUPPORTED_VERSION)
        val obj = objectOrEmpty(body)
        // `protocol` is checked first and alone so a future version may change everything else.
        val protocol = obj["protocol"] as? JsonPrimitive
        if (protocol == null || protocol.isString || protocol.content != Limits.PROTOCOL_VERSION.toString()) {
            bodyError("protocol", ErrorCode.UNSUPPORTED_VERSION)
        }
        val capabilities = (obj["capabilities"] as? JsonArray ?: bodyError("capabilities")).map { item ->
            val p = item as? JsonPrimitive
            if (p == null || !p.isString) bodyError("capabilities")
            p.content.bounded(Limits.CAPABILITY_LEN, "capabilities")
        }
        if (capabilities.size > Limits.MAX_CAPABILITIES || capabilities.toSet().size != capabilities.size) {
            bodyError("capabilities")
        }
        val deviceKind = obj.requiredString("device_kind").bounded(Limits.KIND_LEN, "device_kind")
        return Message.Hello(
            appVersion = obj.requiredString("app_version").bounded(Limits.APP_VERSION_LEN, "app_version"),
            deviceName = obj.requiredString("device_name").bounded(Limits.DEVICE_NAME_LEN, "device_name"),
            deviceKind = DeviceKind.fromWire(deviceKind),
            platform = obj.requiredString("platform").bounded(Limits.KIND_LEN, "platform"),
            capabilities = capabilities,
        )
    }

    private fun decodeError(body: JsonElement?): Message.Error {
        val obj = objectOrEmpty(body)
        val code = ErrorCode.fromWire(obj.requiredString("code"))
        val message = if (obj.containsKey("message")) {
            obj.requiredString("message").bounded(Limits.ERROR_MESSAGE_LEN, "message")
        } else {
            null
        }
        return Message.Error(code, message)
    }

    /** A base64url value without padding that decodes to exactly [size] bytes. */
    private fun JsonObject.fixedBytes(key: String, size: Int): ByteArray {
        val text = requiredString(key)
        if (text.length != (size * 4 + 2) / 3 || text.contains('=')) bodyError(key)
        val bytes = try {
            java.util.Base64.getUrlDecoder().decode(text)
        } catch (e: IllegalArgumentException) {
            bodyError(key)
        }
        if (bytes.size != size) bodyError(key)
        return bytes
    }

    private fun JsonObject.integer(key: String, range: LongRange): Long? {
        val p = this[key] ?: return null
        if (p !is JsonPrimitive || p.isString || !Regex("-?[0-9]{1,10}").matches(p.content)) bodyError(key)
        val value = p.content.toLong()
        if (value !in range) bodyError(key)
        return value
    }

    private fun decodeDeviceInfo(body: JsonElement?): Message.DeviceInfo {
        val obj = objectOrEmpty(body)
        return Message.DeviceInfo(
            model = obj.requiredString("model").bounded(Limits.DEVICE_TEXT_LEN, "model"),
            manufacturer = obj.requiredString("manufacturer").bounded(Limits.DEVICE_TEXT_LEN, "manufacturer"),
            osVersion = obj.requiredString("os_version").bounded(Limits.KIND_LEN, "os_version"),
            apiLevel = obj.integer("api_level", 1L..Limits.MAX_API_LEVEL)?.toInt(),
        )
    }

    private fun decodeBattery(body: JsonElement?): Message.Battery {
        val obj = objectOrEmpty(body)
        val level = obj.integer("level", 0L..100L) ?: bodyError("level")
        val charging = (obj["charging"] as? JsonPrimitive)?.takeIf { !it.isString && (it.content == "true" || it.content == "false") }
            ?: bodyError("charging")
        val plugged = obj.requiredString("plugged").bounded(Limits.KIND_LEN, "plugged")
        return Message.Battery(level.toInt(), charging.content == "true", PowerSource.fromWire(plugged))
    }

    private fun decodeGoodbye(body: JsonElement?): Message.Goodbye =
        Message.Goodbye(GoodbyeReason.fromWire(objectOrEmpty(body).requiredString("reason")))
}
