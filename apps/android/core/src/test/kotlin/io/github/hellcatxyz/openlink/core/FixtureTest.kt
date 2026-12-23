package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.fixtures.FixtureSuite
import io.github.hellcatxyz.openlink.core.protocol.ConnState
import io.github.hellcatxyz.openlink.core.protocol.DecodeResult
import io.github.hellcatxyz.openlink.core.protocol.ErrorCode
import io.github.hellcatxyz.openlink.core.protocol.ProtocolCodec
import java.io.File
import kotlin.random.Random
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class FixtureTest {
    private val root = File(System.getProperty("openlink.fixtures") ?: error("openlink.fixtures not set"))

    private val loader = FixtureSuite.Loader { category ->
        (root.resolve(category).listFiles { f -> f.extension == "json" } ?: emptyArray())
            .sortedBy { it.name }
            .map { FixtureSuite.Fixture(it.nameWithoutExtension, it.readText(Charsets.UTF_8)) }
    }

    @Test
    fun `shared fixtures pass`() {
        val counts = FixtureSuite.count(loader)
        assertTrue(counts.values.all { it > 0 }, "missing fixtures: $counts")
        val failures = FixtureSuite.run(loader)
        assertTrue(failures.isEmpty(), failures.joinToString("\n"))
    }

    @Test
    fun `one mebibyte of open brackets is malformed without exhausting the stack`() {
        val result = ProtocolCodec.decode(ByteArray(1 shl 20) { '['.code.toByte() }, ConnState.ESTABLISHED)
        val error = (result as DecodeResult.Failed).error
        assertEquals(ErrorCode.MALFORMED_FRAME, error.code)
        assertTrue(error.fatal)
    }

    @Test
    fun `decoder never throws on random input`() {
        val random = Random(20261223)
        val fragments = listOf(
            "{", "}", "[", "]", "\"", ":", ",", "type", "id", "body", "hello", "ping", "1", "-", "e", "\\u", "d800", "null", "true", " ", "\u00e9",
            // Paths of the lexical scan: escapes, surrogate pairing, numbers, duplicate keys.
            "\\", "\\ud83d\\ude00", "\\udc00", "dc00", "00", "NaN", "1e400", ".", "+", "0x", "\"x\":1,\"x\":", "\u00a0", "\u000c",
        )
        repeat(10_000) { i ->
            val bytes = if (i % 2 == 0) {
                Random(random.nextLong()).nextBytes(random.nextInt(0, 512))
            } else {
                buildString { repeat(random.nextInt(0, 64)) { append(fragments.random(random)) } }.encodeToByteArray()
            }
            for (state in ConnState.entries) {
                ProtocolCodec.decode(bytes, state) // must return, never throw
            }
        }
    }
}
