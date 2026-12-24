package io.github.hellcatxyz.openlink.spike

import android.os.Build
import android.security.keystore.KeyProperties
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.core.protocol.DeviceKind
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.core.session.SessionConfig
import io.github.hellcatxyz.openlink.core.session.SessionEvent
import io.github.hellcatxyz.openlink.core.session.SessionState
import java.security.SecureRandom
import javax.net.ssl.SSLSocket
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Spike S1 on the Android runtime: Keystore identity and Conscrypt TLS 1.3 against the rustls
 * spike server (`spikes/s1-tls`, started by `scripts/spike-s1.ps1` with `--enroll`). Results are
 * logged under the tag `OpenLinkS1`.
 */
@RunWith(AndroidJUnit4::class)
class S1KeystoreTlsTest {
    private val args = InstrumentationRegistry.getArguments()
    private val host = args.getString("s1Host") ?: "127.0.0.1"
    private fun port(name: String): Int = args.getString(name)?.toIntOrNull() ?: error("instrumentation argument $name is required")
    private val serverFp: ByteArray get() = SpikeTls.unhex(args.getString("s1ServerFp") ?: error("s1ServerFp is required"))

    /** Spike tests run only from scripts/spike-s1.ps1, which passes the server ports. */
    @Before
    fun requireSpikeServer() {
        assumeTrue("s1-server arguments not set; run scripts/spike-s1.ps1", args.getString("s1Port") != null)
    }

    private fun log(message: String) {
        Log.i(TAG, message)
    }

    private fun identity(alias: String) = SpikeTls.FixedKeyManager(arrayOf(SpikeTls.certificate(alias)), SpikeTls.privateKey(alias))

    /** Connects and reads once; returns the failure text, or null if the server accepted and closed cleanly. */
    private fun attempt(
        port: Int,
        keyManager: SpikeTls.FixedKeyManager,
        trust: SpikeTls.PinnedTrustManager = SpikeTls.PinnedTrustManager(serverFp),
        alpn: String = SpikeTls.ALPN,
    ): String? = try {
        SpikeTls.connect(host, port, keyManager, trust, alpn).use { socket ->
            // The server reports its verdict on the client certificate after the client's handshake ends.
            socket.soTimeout = 10_000
            val n = socket.inputStream.read()
            if (n == -1) null else "unexpected data $n"
        }
    } catch (e: Exception) {
        "${e::class.java.simpleName}: ${e.message}"
    }

    @Test
    fun keystoreKeyIsNonExportableAndFingerprinted() {
        SpikeTls.generate(ALIAS_EXPORT, listOf(KeyProperties.DIGEST_SHA256))
        val key = SpikeTls.privateKey(ALIAS_EXPORT)
        val cert = SpikeTls.certificate(ALIAS_EXPORT)
        log("device ${Build.MANUFACTURER} ${Build.MODEL} sdk ${Build.VERSION.SDK_INT}; key ${SpikeTls.describeKey(ALIAS_EXPORT)}")
        log("certificate subject=${cert.subjectX500Principal} sigalg=${cert.sigAlgName} spki=${cert.publicKey.encoded.size} bytes")
        assertNull("private key material must not be exportable", key.encoded)
        assertEquals("EC", key.algorithm)
        assertEquals(32, SpikeTls.fingerprint(cert).size)
        assertEquals("CN=OpenLink", cert.subjectX500Principal.name)
        val strongBox = try {
            SpikeTls.generate(ALIAS_STRONGBOX, listOf(KeyProperties.DIGEST_SHA256), strongBox = true)
            "available: ${SpikeTls.describeKey(ALIAS_STRONGBOX)}"
        } catch (e: Exception) {
            "unavailable (${e::class.java.simpleName})"
        } finally {
            SpikeTls.delete(ALIAS_STRONGBOX)
        }
        log("strongbox $strongBox")
        SpikeTls.delete(ALIAS_EXPORT)
    }

    @Test
    fun keyDigestRequirementsForTls13ClientAuth() {
        // Which Keystore digest authorizations let Conscrypt sign CertificateVerify?
        val sets = listOf(
            "SHA256" to listOf(KeyProperties.DIGEST_SHA256),
            "NONE" to listOf(KeyProperties.DIGEST_NONE),
            "SHA256+NONE" to listOf(KeyProperties.DIGEST_SHA256, KeyProperties.DIGEST_NONE),
        )
        val results = sets.associate { (name, digests) ->
            SpikeTls.generate(ALIAS_DIGEST, digests)
            val failure = attempt(port("s1OpenPort"), identity(ALIAS_DIGEST))
            SpikeTls.delete(ALIAS_DIGEST)
            log("digests $name -> ${failure ?: "handshake ok, close_notify received"}")
            name to failure
        }
        assertTrue("no digest configuration worked: $results", results.values.any { it == null })
    }

    @Test
    fun mutualTlsSequenceAgainstRustServer() {
        val main = port("s1Port")
        val digests = listOf(KeyProperties.DIGEST_SHA256, KeyProperties.DIGEST_NONE)
        SpikeTls.generate(ALIAS_A, digests)
        SpikeTls.generate(ALIAS_B, digests)
        val fpA = SpikeTls.fingerprint(SpikeTls.certificate(ALIAS_A))
        log("phone fingerprint A ${SpikeTls.hex(fpA)}")

        // 1. Enrollment window: A is accepted as pairing-only, then closed with close_notify.
        val enrolled = attempt(main, identity(ALIAS_A))
        log("1 enrollment -> ${enrolled ?: "accepted, clean end of stream (close_notify)"}")
        assertNull(enrolled)

        // 2. A is now trusted: run the M1 session over Conscrypt TLS 1.3.
        val trust = SpikeTls.PinnedTrustManager(serverFp)
        val socket = SpikeTls.connect(host, main, identity(ALIAS_A), trust)
        assertTrue(trust.pinMatched)
        val session = socket.session
        log("2 tls protocol=${session.protocol} suite=${session.cipherSuite} alpn=${socket.applicationProtocol}")
        assertEquals("TLSv1.3", session.protocol)
        assertEquals(SpikeTls.ALPN, socket.applicationProtocol)
        val hello = Message.Hello("0.1.0-s1", "openlink-s1-phone", DeviceKind.PHONE, "android")
        val client = ClientSession.start(socket, SessionConfig(hello))
        val reason = runBlocking {
            withTimeout(15.seconds) {
                val state = client.state.first { it !is SessionState.AwaitingHello }
                assertTrue("got $state", state is SessionState.Established)
                repeat(3) {
                    client.ping()
                    val event = client.events.receive()
                    assertTrue("got $event", event is SessionEvent.PongReceived)
                }
                client.close()
            }
        }
        log("2 session close reason=$reason (SSLSocket.shutdownOutput support decides this)")

        // 3. close_notify from the phone, two ways. The server logs PeerClosed for a clean
        //    close_notify and Io(UnexpectedEof) for a bare TCP FIN.
        SpikeTls.connect(host, main, identity(ALIAS_A), SpikeTls.PinnedTrustManager(serverFp)).use { raw ->
            Thread.sleep(300)
            log("3a close() only, local port ${raw.localPort}")
        }
        Thread.sleep(300)
        SpikeTls.connect(host, main, identity(ALIAS_A), SpikeTls.PinnedTrustManager(serverFp)).use { raw ->
            Thread.sleep(300)
            val halfClose = try {
                raw.shutdownOutput()
                "returned normally"
            } catch (e: Exception) {
                "${e::class.java.simpleName}: ${e.message}"
            }
            log("3b shutdownOutput() $halfClose, then close(), local port ${raw.localPort}")
            Thread.sleep(300)
        }
        Thread.sleep(300)

        // 4. Unknown key B after the window closed: access_denied.
        val denied = attempt(main, identity(ALIAS_B))
        log("4 unknown client -> $denied")
        assertTrue("expected access_denied, got $denied", denied != null && denied.contains("denied", ignoreCase = true))

        // 5. Wrong pinned server fingerprint: rejected by the phone before it sends its certificate.
        val wrongPin = SpikeTls.PinnedTrustManager(ByteArray(32).also { SecureRandom().nextBytes(it) })
        val pinFailure = attempt(main, identity(ALIAS_A), wrongPin)
        log("5 wrong server pin -> $pinFailure")
        assertTrue(pinFailure != null)
        assertFalse(wrongPin.pinMatched)

        // 6. No client certificate.
        val none = attempt(main, SpikeTls.FixedKeyManager(null, null))
        log("6 no client certificate -> $none")
        assertTrue("expected a rejection", none != null)

        // 7. Trusted certificate A, CertificateVerify signed with key B.
        val impostorClient = attempt(main, SpikeTls.FixedKeyManager(arrayOf(SpikeTls.certificate(ALIAS_A)), SpikeTls.privateKey(ALIAS_B)))
        log("7 trusted certificate without its key -> $impostorClient")
        assertTrue("expected a rejection", impostorClient != null)

        // 8. Two certificates in the chain.
        val chain = attempt(main, SpikeTls.FixedKeyManager(arrayOf(SpikeTls.certificate(ALIAS_A), SpikeTls.certificate(ALIAS_B)), SpikeTls.privateKey(ALIAS_A)))
        log("8 two-certificate chain -> $chain")
        assertTrue("expected a rejection", chain != null)

        // 9. Server presents the pinned certificate but signs with another key: Conscrypt must fail.
        val impostorTrust = SpikeTls.PinnedTrustManager(serverFp)
        val impostorServer = attempt(port("s1ImpostorPort"), identity(ALIAS_A), impostorTrust)
        log("9 impostor server (pin matched=${impostorTrust.pinMatched}) -> $impostorServer")
        assertTrue("the phone accepted a server that cannot prove possession", impostorServer != null)

        // 10. TLS 1.2 cannot be negotiated: the server is TLS 1.3 only.
        val tls12 = try {
            val ctx = javax.net.ssl.SSLContext.getInstance("TLS").apply { init(arrayOf(identity(ALIAS_A)), arrayOf(SpikeTls.PinnedTrustManager(serverFp)), null) }
            (ctx.socketFactory.createSocket(host, main) as SSLSocket).use { s ->
                s.enabledProtocols = arrayOf("TLSv1.2")
                s.startHandshake()
                "negotiated ${s.session.protocol}"
            }
        } catch (e: Exception) {
            "${e::class.java.simpleName}: ${e.message}"
        }
        log("10 TLS 1.2 only client -> $tls12")
        assertFalse(tls12.startsWith("negotiated"))

        // 11. Separate pairing ALPN: accepted as pairing-only; the normal ALPN from the same
        //     unknown key is refused by the same server.
        val intent = port("s1IntentPort")
        val pairAlpn = attempt(intent, identity(ALIAS_B), alpn = "openlink-pair/1")
        log("11a openlink-pair/1 while the window is open -> ${pairAlpn ?: "accepted, close_notify received"}")
        assertNull(pairAlpn)
        val normalAlpn = attempt(intent, identity(ALIAS_B))
        log("11b openlink/1 from an unknown key while the window is open -> $normalAlpn")
        assertTrue("expected access_denied, got $normalAlpn", normalAlpn != null && normalAlpn.contains("denied", ignoreCase = true))

        assertArrayEquals(fpA, SpikeTls.fingerprint(SpikeTls.certificate(ALIAS_A)))
        SpikeTls.delete(ALIAS_A)
        SpikeTls.delete(ALIAS_B)
    }

    private companion object {
        const val TAG = "OpenLinkS1"
        const val ALIAS_A = "openlink-s1-a"
        const val ALIAS_B = "openlink-s1-b"
        const val ALIAS_DIGEST = "openlink-s1-digest"
        const val ALIAS_EXPORT = "openlink-s1-export"
        const val ALIAS_STRONGBOX = "openlink-s1-strongbox"
    }
}
