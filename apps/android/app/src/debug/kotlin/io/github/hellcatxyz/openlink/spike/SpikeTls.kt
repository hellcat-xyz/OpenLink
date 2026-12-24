package io.github.hellcatxyz.openlink.spike

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyInfo
import android.security.keystore.KeyProperties
import java.math.BigInteger
import java.net.InetSocketAddress
import java.net.Socket
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.MessageDigest
import java.security.Principal
import java.security.PrivateKey
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.security.spec.ECGenParameterSpec
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLEngine
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509ExtendedKeyManager
import javax.net.ssl.X509ExtendedTrustManager
import javax.security.auth.x500.X500Principal

/**
 * M2.1 spike S1 (debug builds only): Android Keystore identity and a pinned TLS 1.3 client.
 * Experimental; production code will live in `:core` (TLS client) and `:app` (Keystore).
 */
object SpikeTls {
    const val ALPN = "openlink/1"
    private const val KEYSTORE = "AndroidKeyStore"

    private val keyStore: KeyStore by lazy { KeyStore.getInstance(KEYSTORE).apply { load(null) } }

    /** Generates a non-exportable ECDSA P-256 signing key with a self-signed `CN=OpenLink` certificate. */
    fun generate(alias: String, digests: List<String>, strongBox: Boolean = false) {
        keyStore.deleteEntry(alias)
        val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_SIGN)
            .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
            .setDigests(*digests.toTypedArray())
            .setCertificateSubject(X500Principal("CN=OpenLink"))
            .setCertificateSerialNumber(BigInteger.ONE)
            .setIsStrongBoxBacked(strongBox)
            .build()
        KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, KEYSTORE).run {
            initialize(spec)
            generateKeyPair()
        }
    }

    fun delete(alias: String) = keyStore.deleteEntry(alias)

    fun certificate(alias: String): X509Certificate = keyStore.getCertificate(alias) as X509Certificate

    fun privateKey(alias: String): PrivateKey = keyStore.getKey(alias, null) as PrivateKey

    /** Where the key lives, as Keystore reports it. */
    fun describeKey(alias: String): String {
        val key = privateKey(alias)
        val info = KeyFactory.getInstance(key.algorithm, KEYSTORE).getKeySpec(key, KeyInfo::class.java)
        val level = if (Build.VERSION.SDK_INT >= 31) {
            when (info.securityLevel) {
                KeyProperties.SECURITY_LEVEL_STRONGBOX -> "strongbox"
                KeyProperties.SECURITY_LEVEL_TRUSTED_ENVIRONMENT -> "tee"
                KeyProperties.SECURITY_LEVEL_SOFTWARE -> "software"
                else -> "level ${info.securityLevel}"
            }
        } else {
            @Suppress("DEPRECATION")
            if (info.isInsideSecureHardware) "secure hardware" else "software"
        }
        return "security=$level encoded=${key.encoded?.size ?: "null"} format=${key.format}"
    }

    /** SHA-256 of the DER SubjectPublicKeyInfo (specification §1). */
    fun fingerprint(cert: X509Certificate): ByteArray = MessageDigest.getInstance("SHA-256").digest(cert.publicKey.encoded)

    fun hex(bytes: ByteArray): String = bytes.joinToString("") { "%02x".format(it) }

    fun unhex(text: String): ByteArray = ByteArray(text.length / 2) { text.substring(2 * it, 2 * it + 2).toInt(16).toByte() }

    /** Presents one certificate chain and signs with one key, which may not match (impostor tests). */
    class FixedKeyManager(private val chain: Array<X509Certificate>?, private val key: PrivateKey?) : X509ExtendedKeyManager() {
        override fun chooseClientAlias(keyType: Array<out String>?, issuers: Array<out Principal>?, socket: Socket?): String? =
            if (chain != null) "identity" else null

        override fun chooseEngineClientAlias(keyType: Array<out String>?, issuers: Array<out Principal>?, engine: SSLEngine?): String? =
            chooseClientAlias(keyType, issuers, null)

        override fun getCertificateChain(alias: String?): Array<X509Certificate>? = chain
        override fun getPrivateKey(alias: String?): PrivateKey? = key
        override fun getClientAliases(keyType: String?, issuers: Array<out Principal>?): Array<String>? = null
        override fun getServerAliases(keyType: String?, issuers: Array<out Principal>?): Array<String>? = null
        override fun chooseServerAlias(keyType: String?, issuers: Array<out Principal>?, socket: Socket?): String? = null
    }

    /**
     * Accepts exactly one server certificate whose public-key fingerprint equals [expected]. Names
     * and validity are ignored by design (specification §7). Not a trust-all manager: everything
     * else throws. Conscrypt checks the CertificateVerify signature itself, after this check.
     */
    class PinnedTrustManager(private val expected: ByteArray) : X509ExtendedTrustManager() {
        @Volatile var pinMatched = false
            private set

        override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
            if (chain == null || chain.size != 1) throw CertificateException("expected exactly one certificate")
            if (!MessageDigest.isEqual(fingerprint(chain[0]), expected)) throw CertificateException("fingerprint mismatch")
            pinMatched = true
        }

        override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?) = checkServerTrusted(chain, authType)
        override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?) = checkServerTrusted(chain, authType)
        override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?): Unit = throw CertificateException("client role only")
        override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?): Unit = throw CertificateException("client role only")
        override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?): Unit = throw CertificateException("client role only")
        override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
    }

    /** Connects, then runs a TLS 1.3-only handshake offering ALPN `openlink/1`. No fallback exists. */
    fun connect(host: String, port: Int, keyManager: FixedKeyManager, trust: PinnedTrustManager, alpn: String = ALPN): SSLSocket {
        val context = SSLContext.getInstance("TLS").apply { init(arrayOf(keyManager), arrayOf(trust), null) }
        val tcp = Socket()
        try {
            tcp.tcpNoDelay = true
            tcp.connect(InetSocketAddress(host, port), 5_000)
            val socket = context.socketFactory.createSocket(tcp, host, port, true) as SSLSocket
            socket.soTimeout = 10_000
            socket.sslParameters = socket.sslParameters.apply {
                protocols = arrayOf("TLSv1.3")
                applicationProtocols = arrayOf(alpn)
            }
            try {
                socket.startHandshake()
            } catch (e: Exception) {
                socket.close()
                throw e
            }
            // The read timeout bounds only the handshake. The session's own deadlines (hello,
            // idle) govern reads afterwards; a socket timeout would end idle sessions after 10 s.
            socket.soTimeout = 0
            return socket
        } catch (e: Exception) {
            tcp.close()
            throw e
        }
    }
}
