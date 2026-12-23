package io.github.hellcatxyz.openlink.core.fixtures

import io.github.hellcatxyz.openlink.core.framing.FrameException
import io.github.hellcatxyz.openlink.core.framing.FrameReader
import io.github.hellcatxyz.openlink.core.protocol.ConnState
import io.github.hellcatxyz.openlink.core.protocol.DecodeResult
import io.github.hellcatxyz.openlink.core.protocol.ProtocolCodec
import java.io.ByteArrayInputStream
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put

/**
 * Runs the shared conformance fixtures (protocol/fixtures/v1, specification §13). Used by the JVM
 * unit tests and by the Android instrumented tests, so the same vectors run on both runtimes.
 */
public object FixtureSuite {
    /** A fixture file: its name and JSON text. */
    public data class Fixture(val name: String, val text: String)

    /** Loads the fixtures of one category (`valid`, `invalid`, `frames`). */
    public fun interface Loader {
        public fun load(category: String): List<Fixture>
    }

    public val CATEGORIES: List<String> = listOf("valid", "invalid", "frames")

    /** Runs every category and returns a description of each failure; empty means all passed. */
    public fun run(loader: Loader): List<String> = CATEGORIES.flatMap { category ->
        val fixtures = loader.load(category)
        if (fixtures.isEmpty()) {
            listOf("$category: no fixtures found")
        } else {
            fixtures.mapNotNull { fixture ->
                val value = Json.parseToJsonElement(fixture.text).jsonObject
                val failure = when (category) {
                    "valid" -> checkValid(value)
                    "invalid" -> checkInvalid(value)
                    else -> checkFrames(value)
                }
                failure?.let { "$category/${fixture.name}: $it" }
            }
        }
    }

    /** Number of fixtures per category, for reporting. */
    public fun count(loader: Loader): Map<String, Int> = CATEGORIES.associateWith { loader.load(it).size }

    private fun state(value: JsonObject): ConnState = when (value["state"]?.jsonPrimitive?.content) {
        "awaiting_hello" -> ConnState.AWAITING_HELLO
        else -> ConnState.ESTABLISHED
    }

    private fun payload(value: JsonObject): ByteArray = value.getValue("payload").jsonPrimitive.content.encodeToByteArray()

    private fun checkValid(value: JsonObject): String? =
        when (val result = ProtocolCodec.decode(payload(value), state(value))) {
            is DecodeResult.Failed -> "expected valid, got ${result.error}"
            is DecodeResult.Ok -> {
                val encoded = ProtocolCodec.encodeToJson(result.envelope)
                val canonical = value.getValue("canonical")
                if (encoded == canonical) null else "encoded $encoded, expected $canonical"
            }
        }

    private fun checkInvalid(value: JsonObject): String? {
        val expect = value.getValue("expect").jsonObject
        return when (val result = ProtocolCodec.decode(payload(value), state(value))) {
            is DecodeResult.Ok -> "expected an error, decoded ${result.envelope}"
            is DecodeResult.Failed -> {
                val error = result.error
                val expectedReplyTo = expect["reply_to"]?.jsonPrimitive?.long
                when {
                    error.code.wire != expect.getValue("code").jsonPrimitive.content -> "code ${error.code.wire}, expected ${expect["code"]}"
                    error.fatal != expect.getValue("fatal").jsonPrimitive.boolean -> "fatal ${error.fatal}, expected ${expect["fatal"]}"
                    error.replyTo?.value != expectedReplyTo -> "reply_to ${error.replyTo}, expected $expectedReplyTo"
                    else -> null
                }
            }
        }
    }

    private fun checkFrames(value: JsonObject): String? {
        val bytes = hex(value.getValue("hex").jsonPrimitive.content)
        val reader = FrameReader(ByteArrayInputStream(bytes))
        val results = mutableListOf<JsonElement>()
        while (true) {
            val frame = try {
                reader.read()
            } catch (e: FrameException) {
                val error = e.kind.peerCode?.wire ?: "truncated"
                results += buildJsonObject { put("error", error) }
                break
            } ?: break
            results += when (val decoded = ProtocolCodec.decode(frame, ConnState.ESTABLISHED)) {
                is DecodeResult.Ok -> buildJsonObject { put("payload", JsonPrimitive(frame.decodeToString())) }
                is DecodeResult.Failed -> buildJsonObject { put("decode", decoded.error.code.wire) }
            }
        }
        val actual = JsonArray(results)
        val expected = value.getValue("expect")
        return if (actual == expected) null else "read $actual, expected $expected"
    }

    private fun hex(text: String): ByteArray {
        require(text.length % 2 == 0) { "odd hex length" }
        return ByteArray(text.length / 2) { i -> text.substring(2 * i, 2 * i + 2).toInt(16).toByte() }
    }
}
