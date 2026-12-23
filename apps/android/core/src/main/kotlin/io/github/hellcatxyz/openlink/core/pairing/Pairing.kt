package io.github.hellcatxyz.openlink.core.pairing

import java.net.InetAddress
import java.net.URLDecoder
import java.security.MessageDigest
import java.util.Base64
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/** Pairing primitives (specification §8): proof, SAS and the QR payload. */
public object PairingCrypto {
    private val PROOF_LABEL = "openlink-pair-v1".encodeToByteArray()
    private val SAS_LABEL = "openlink-sas-v1".encodeToByteArray()

    /** `HMAC-SHA256(S, "openlink-pair-v1" || fp_pc || fp_phone)`. */
    public fun proof(secret: ByteArray, pc: ByteArray, phone: ByteArray): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(secret, "HmacSHA256"))
        mac.update(PROOF_LABEL)
        mac.update(pc)
        mac.update(phone)
        return mac.doFinal()
    }

    /** `u32_be(SHA-256("openlink-sas-v1" || fp_pc || fp_phone || nonce)[0..4]) mod 1_000_000`. */
    public fun sas(pc: ByteArray, phone: ByteArray, nonce: ByteArray): Int {
        val digest = MessageDigest.getInstance("SHA-256").run {
            update(SAS_LABEL)
            update(pc)
            update(phone)
            update(nonce)
            digest()
        }
        val value = ((digest[0].toLong() and 0xff) shl 24) or ((digest[1].toLong() and 0xff) shl 16) or
            ((digest[2].toLong() and 0xff) shl 8) or (digest[3].toLong() and 0xff)
        return (value % 1_000_000).toInt()
    }

    /** `042 917`. */
    public fun formatSas(value: Int): String {
        val digits = value.toString().padStart(6, '0')
        return digits.substring(0, 3) + " " + digits.substring(3)
    }
}

/** One `host:port` from the QR address list. Only literal IP addresses are accepted. */
public data class PcAddress(val address: InetAddress, val port: Int) {
    override fun toString(): String = if (address is java.net.Inet6Address) "[${address.hostAddress}]:$port" else "${address.hostAddress}:$port"

    public companion object {
        private val IPV4 = Regex("""(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})""")

        /** Parses `192.168.1.20:4716` or `[fd00::1]:4716` without any DNS lookup. */
        public fun parse(text: String): PcAddress? {
            val (host, portText) = if (text.startsWith("[")) {
                val end = text.indexOf("]:")
                if (end < 0) return null
                text.substring(1, end) to text.substring(end + 2)
            } else {
                val colon = text.lastIndexOf(':')
                if (colon < 0) return null
                text.substring(0, colon) to text.substring(colon + 1)
            }
            val port = portText.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
            val address = if (text.startsWith("[")) {
                if (!host.all { it.isLetterOrDigit() || it == ':' }) return null
                runCatching { InetAddress.getByName(host) }.getOrNull() ?: return null
            } else {
                val match = IPV4.matchEntire(host) ?: return null
                val bytes = match.groupValues.drop(1).map { it.toInt() }
                if (bytes.any { it > 255 }) return null
                InetAddress.getByAddress(ByteArray(4) { bytes[it].toByte() })
            }
            return PcAddress(address, port)
        }
    }
}

/** Why a scanned code was refused. */
public enum class QrError { NOT_OPENLINK, UNSUPPORTED_VERSION, MALFORMED }

/** The content of a pairing QR code (specification §8.1). */
public class QrPayload(pc: ByteArray, secret: ByteArray, public val addresses: List<PcAddress>, public val name: String) {
    private val pcBytes = pc.copyOf()
    private val secretBytes = secret.copyOf()

    /** PC fingerprint. */
    public val pc: ByteArray get() = pcBytes.copyOf()

    /** Pairing secret. Held only in memory, never stored or logged. */
    public val secret: ByteArray get() = secretBytes.copyOf()

    /** Overwrites the secret once pairing ended. */
    public fun wipe() {
        secretBytes.fill(0)
    }

    override fun toString(): String = "QrPayload(name=$name, addresses=$addresses)"

    public companion object {
        public const val MAX_ADDRESSES: Int = 8

        public fun parse(text: String): Result {
            val query = text.removePrefix("openlink:pair?").takeIf { it.length != text.length } ?: return Result.Failed(QrError.NOT_OPENLINK)
            val fields = HashMap<String, String>()
            for (pair in query.split('&')) {
                val eq = pair.indexOf('=')
                if (eq < 0) return Result.Failed(QrError.MALFORMED)
                fields[pair.substring(0, eq)] = pair.substring(eq + 1)
            }
            if (fields["v"] != "1") return Result.Failed(if (fields.containsKey("v")) QrError.UNSUPPORTED_VERSION else QrError.MALFORMED)
            fun bytes(key: String, size: Int): ByteArray? {
                val value = fields[key] ?: return null
                if (value.contains('=')) return null
                return runCatching { Base64.getUrlDecoder().decode(value) }.getOrNull()?.takeIf { it.size == size }
            }
            val pc = bytes("fp", 32) ?: return Result.Failed(QrError.MALFORMED)
            val secret = bytes("s", 16) ?: return Result.Failed(QrError.MALFORMED)
            val addresses = (fields["a"] ?: "").split(',').filter { it.isNotEmpty() }.take(MAX_ADDRESSES).map {
                PcAddress.parse(it) ?: return Result.Failed(QrError.MALFORMED)
            }
            val name = runCatching { URLDecoder.decode((fields["n"] ?: "").replace("+", "%2B"), "UTF-8") }.getOrNull()
                ?: return Result.Failed(QrError.MALFORMED)
            return Result.Ok(QrPayload(pc, secret, addresses, name.take(63)))
        }
    }

    public sealed interface Result {
        public class Ok(public val payload: QrPayload) : Result
        public data class Failed(val error: QrError) : Result
    }
}
