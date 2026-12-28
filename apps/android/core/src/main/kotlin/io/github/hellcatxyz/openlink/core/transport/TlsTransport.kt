package io.github.hellcatxyz.openlink.core.transport

import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.security.MessageDigest
import java.security.Principal
import java.security.PrivateKey
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.Base64
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLEngine
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509ExtendedKeyManager
import javax.net.ssl.X509ExtendedTrustManager
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** SHA-256 of a certificate's DER SubjectPublicKeyInfo, and the device ID derived from it (§1). */
public object Fingerprints {
    public fun of(cert: X509Certificate): ByteArray = MessageDigest.getInstance("SHA-256").digest(cert.publicKey.encoded)

    public fun deviceId(fingerprint: ByteArray): String = Base64.getUrlEncoder().withoutPadding().encodeToString(fingerprint)

    /** Parses a 43-character device ID; null if it does not decode to 32 bytes. */
    public fun fromDeviceId(id: String): ByteArray? {
        if (id.length != 43) return null
        val bytes = try {
            Base64.getUrlDecoder().decode(id)
        } catch (e: IllegalArgumentException) {
            return null
        }
        return bytes.takeIf { it.size == 32 }
    }
}

/** ALPN values (specification §2.1, §8.5). */
public object Alpn {
    public const val TRUSTED: String = "openlink/1"
    public const val PAIRING: String = "openlink-pair/1"

    /** File-transfer data connections (§11.7.3). */
    public const val FILE: String = "openlink-file/1"

    /** Screen-mirroring video connections (§11.11.3). */
    public const val SCREEN: String = "openlink-screen/1"
    public const val GALLERY: String = "openlink-gallery/1"
}

/** The PC presented a certificate other than the pinned one. */
public class PinMismatchException(message: String) : CertificateException(message)

/** The handshake completed without the offered ALPN value. */
public class AlpnMismatchException : IOException("required ALPN was not negotiated")

/**
 * Accepts exactly one server certificate whose SPKI fingerprint equals [expected], compared in
 * constant time. Names and validity are ignored by design (specification §7). Not a trust-all
 * manager: every other certificate throws. The TLS stack verifies the CertificateVerify
 * signature with the certificate's key after this check, which proves possession.
 */
public class PinnedTrustManager(expected: ByteArray) : X509ExtendedTrustManager() {
    private val expected = expected.copyOf()

    init {
        require(expected.size == 32) { "fingerprint length" }
    }

    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
        if (chain == null || chain.size != 1) throw PinMismatchException("expected exactly one certificate")
        if (!MessageDigest.isEqual(Fingerprints.of(chain[0]), expected)) throw PinMismatchException("fingerprint mismatch")
    }

    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?): Unit = checkServerTrusted(chain, authType)
    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?): Unit = checkServerTrusted(chain, authType)
    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?): Unit = throw CertificateException("client role only")
    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?): Unit = throw CertificateException("client role only")
    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?): Unit = throw CertificateException("client role only")
    override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
}

/** Presents the device identity: one certificate and its (Keystore-held) private key. */
public class IdentityKeyManager(private val certificate: X509Certificate, private val key: PrivateKey) : X509ExtendedKeyManager() {
    override fun chooseClientAlias(keyType: Array<out String>?, issuers: Array<out Principal>?, socket: Socket?): String = ALIAS
    override fun chooseEngineClientAlias(keyType: Array<out String>?, issuers: Array<out Principal>?, engine: SSLEngine?): String = ALIAS
    override fun getCertificateChain(alias: String?): Array<X509Certificate> = arrayOf(certificate)
    override fun getPrivateKey(alias: String?): PrivateKey = key
    override fun getClientAliases(keyType: String?, issuers: Array<out Principal>?): Array<String> = arrayOf(ALIAS)
    override fun getServerAliases(keyType: String?, issuers: Array<out Principal>?): Array<String>? = null
    override fun chooseServerAlias(keyType: String?, issuers: Array<out Principal>?, socket: Socket?): String? = null

    private companion object {
        const val ALIAS = "openlink-identity"
    }
}

/**
 * The production transport: TCP, then a TLS 1.3-only handshake that pins the PC fingerprint,
 * authenticates with the device identity and offers exactly one ALPN value. There is no
 * fallback to TLS 1.2 or plaintext. Takes an [InetAddress], so no DNS lookup happens here.
 */
public object TlsTransport {
    public val CONNECT_TIMEOUT: Duration = 5.seconds
    public val HANDSHAKE_TIMEOUT: Duration = 10.seconds

    public suspend fun connect(
        address: InetAddress,
        port: Int,
        expectedPc: ByteArray,
        identity: IdentityKeyManager,
        alpn: String,
        connectTimeout: Duration = CONNECT_TIMEOUT,
        onConnecting: ((Socket) -> Unit)? = null,
    ): SSLSocket = withContext(Dispatchers.IO) {
        require(port in 1..65535) { "port $port" }
        val context = SSLContext.getInstance("TLS").apply { init(arrayOf(identity), arrayOf(PinnedTrustManager(expectedPc)), null) }
        val tcp = Socket()
        try {
            onConnecting?.invoke(tcp)
            tcp.tcpNoDelay = true
            tcp.connect(InetSocketAddress(address, port), connectTimeout.inWholeMilliseconds.toInt())
            val socket = context.socketFactory.createSocket(tcp, address.hostAddress, port, true) as SSLSocket
            try {
                socket.soTimeout = HANDSHAKE_TIMEOUT.inWholeMilliseconds.toInt()
                socket.sslParameters = socket.sslParameters.apply {
                    protocols = arrayOf("TLSv1.3")
                    applicationProtocols = arrayOf(alpn)
                }
                socket.startHandshake()
                if (socket.applicationProtocol != alpn) throw AlpnMismatchException()
                // The read timeout bounds only the handshake; the session's deadlines govern after.
                socket.soTimeout = 0
                socket
            } catch (e: Exception) {
                socket.close()
                throw e
            }
        } catch (e: Exception) {
            tcp.close()
            throw e
        }
    }
}
