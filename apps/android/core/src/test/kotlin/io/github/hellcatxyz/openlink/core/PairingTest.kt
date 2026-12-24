package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.connection.ReconnectPolicy
import io.github.hellcatxyz.openlink.core.pairing.PairingCrypto
import io.github.hellcatxyz.openlink.core.pairing.PcAddress
import io.github.hellcatxyz.openlink.core.pairing.QrError
import io.github.hellcatxyz.openlink.core.pairing.QrPayload
import io.github.hellcatxyz.openlink.core.transport.Fingerprints
import java.io.File
import java.util.Base64
import kotlin.random.Random
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class PairingTest {
    private val b64 = Base64.getUrlDecoder()

    @Test
    fun `shared proof and SAS vector`() {
        val dir = File(System.getProperty("openlink.fixtures"))
        val vector = Json.parseToJsonElement(File(dir, "pairing/vector_basic.json").readText()).jsonObject
        fun bytes(key: String) = b64.decode(vector.getValue(key).jsonPrimitive.content)
        val pc = bytes("fp_pc")
        val phone = bytes("fp_phone")
        assertArrayEquals(bytes("proof"), PairingCrypto.proof(bytes("secret"), pc, phone))
        val sas = PairingCrypto.sas(pc, phone, bytes("nonce"))
        assertEquals(vector.getValue("sas").jsonPrimitive.long, sas.toLong())
        assertEquals(vector.getValue("sas_display").jsonPrimitive.content, PairingCrypto.formatSas(sas))
    }

    @Test
    fun `QR payload from the Rust encoder parses`() {
        // Produced by openlink-core QrPayload::encode for name "Büro PC & more".
        val fp = Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(32) { 9 })
        val s = Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(16) { 5 })
        val text = "openlink:pair?v=1&fp=$fp&s=$s&a=192.168.1.20:4716,[fd00::1]:4716&n=B%C3%BCro%20PC%20%26%20more"
        val ok = QrPayload.parse(text) as QrPayload.Result.Ok
        assertEquals("Büro PC & more", ok.payload.name)
        assertEquals(listOf("192.168.1.20:4716", "[fd00:0:0:0:0:0:0:1]:4716"), ok.payload.addresses.map { it.toString() })
        assertArrayEquals(ByteArray(16) { 5 }, ok.payload.secret)
    }

    @Test
    fun `QR payload rejects bad input`() {
        val fp = Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(32))
        val s = Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(16))
        assertEquals(QrPayload.Result.Failed(QrError.NOT_OPENLINK), QrPayload.parse("https://example.com"))
        assertEquals(QrPayload.Result.Failed(QrError.UNSUPPORTED_VERSION), QrPayload.parse("openlink:pair?v=2&fp=$fp&s=$s"))
        val short = Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(15))
        assertEquals(QrPayload.Result.Failed(QrError.MALFORMED), QrPayload.parse("openlink:pair?v=1&fp=$fp&s=$short"))
        assertEquals(QrPayload.Result.Failed(QrError.MALFORMED), QrPayload.parse("openlink:pair?v=1&fp=$fp&s=$s&a=evil.example:4716"))
    }

    @Test
    fun `addresses never trigger DNS`() {
        assertNull(PcAddress.parse("phone.local:4716"))
        assertNull(PcAddress.parse("300.1.1.1:4716"))
        assertNull(PcAddress.parse("10.0.0.1:0"))
        assertEquals("10.0.0.1:4716", PcAddress.parse("10.0.0.1:4716").toString())
    }

    @Test
    fun `device ids round trip`() {
        val fp = ByteArray(32) { it.toByte() }
        val id = Fingerprints.deviceId(fp)
        assertEquals(43, id.length)
        assertArrayEquals(fp, Fingerprints.fromDeviceId(id))
        assertNull(Fingerprints.fromDeviceId("short"))
    }

    @Test
    fun `backoff grows, stays bounded and resets`() {
        val policy = ReconnectPolicy(initial = 1.seconds, maximum = 1.minutes, random = Random(1))
        val delays = List(12) { policy.nextDelay() }
        assertTrue(delays.all { it >= 500.milliseconds && it <= 1.minutes }, delays.toString())
        assertTrue(delays.takeLast(4).any { it > 10.seconds }, delays.toString())
        policy.reset()
        assertTrue(policy.nextDelay() <= 1.seconds)
    }
}
