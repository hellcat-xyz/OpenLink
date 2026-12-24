package io.github.hellcatxyz.openlink.identity

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyInfo
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import io.github.hellcatxyz.openlink.core.transport.Fingerprints
import io.github.hellcatxyz.openlink.core.transport.IdentityKeyManager
import java.math.BigInteger
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.cert.X509Certificate
import java.security.spec.ECGenParameterSpec
import javax.security.auth.x500.X500Principal

/** Where the identity key lives, as Android Keystore reports it. Never assumed. */
enum class KeySecurity(val label: String) {
    STRONGBOX("StrongBox security chip"),
    TEE("Hardware-backed (trusted execution environment)"),
    SOFTWARE("Software (no secure hardware on this device)"),
    UNKNOWN("Unknown"),
}

/** This phone's identity: a non-exportable ECDSA P-256 Keystore key with a `CN=OpenLink` certificate. */
class Identity(val certificate: X509Certificate, val key: PrivateKey, val security: KeySecurity) {
    val fingerprint: ByteArray = Fingerprints.of(certificate)
    val deviceId: String = Fingerprints.deviceId(fingerprint)
    fun keyManager(): IdentityKeyManager = IdentityKeyManager(certificate, key)
}

sealed interface IdentityResult {
    data class Ready(val identity: Identity, val created: Boolean) : IdentityResult

    /** Keystore failed or the key is unusable. Not replaced silently: pairings depend on it. */
    data class Unavailable(val reason: String) : IdentityResult
}

object KeystoreIdentity {
    private const val ALIAS = "openlink-identity-v1"
    private const val PROVIDER = "AndroidKeyStore"

    fun loadOrCreate(): IdentityResult = try {
        val store = KeyStore.getInstance(PROVIDER).apply { load(null) }
        if (store.containsAlias(ALIAS)) {
            val key = store.getKey(ALIAS, null) as? PrivateKey
            val cert = store.getCertificate(ALIAS) as? X509Certificate
            if (key == null || cert == null) {
                IdentityResult.Unavailable("The identity key exists but cannot be used.")
            } else {
                IdentityResult.Ready(Identity(cert, key, securityOf(key)), created = false)
            }
        } else {
            generate()
            val key = store.getKey(ALIAS, null) as PrivateKey
            val cert = store.getCertificate(ALIAS) as X509Certificate
            IdentityResult.Ready(Identity(cert, key, securityOf(key)), created = true)
        }
    } catch (e: Exception) {
        IdentityResult.Unavailable("Android Keystore is unavailable (${e.javaClass.simpleName}).")
    }

    /** Removes the key. Only called when the user chooses to reset this phone's identity. */
    fun reset() {
        KeyStore.getInstance(PROVIDER).apply { load(null) }.deleteEntry(ALIAS)
    }

    private fun spec(strongBox: Boolean) = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN)
        .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
        // Conscrypt signs CertificateVerify with NONEwithECDSA; SHA-256 alone fails (spike S1).
        .setDigests(KeyProperties.DIGEST_SHA256, KeyProperties.DIGEST_NONE)
        .setCertificateSubject(X500Principal("CN=OpenLink"))
        .setCertificateSerialNumber(BigInteger.ONE)
        .apply { if (strongBox) setIsStrongBoxBacked(true) }
        .build()

    private fun generate() {
        val generator = KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, PROVIDER)
        try {
            generator.initialize(spec(strongBox = true))
            generator.generateKeyPair()
        } catch (e: StrongBoxUnavailableException) {
            generator.initialize(spec(strongBox = false))
            generator.generateKeyPair()
        } catch (e: java.security.ProviderException) {
            generator.initialize(spec(strongBox = false))
            generator.generateKeyPair()
        }
    }

    private fun securityOf(key: PrivateKey): KeySecurity = try {
        val info = KeyFactory.getInstance(key.algorithm, PROVIDER).getKeySpec(key, KeyInfo::class.java)
        if (Build.VERSION.SDK_INT >= 31) {
            when (info.securityLevel) {
                KeyProperties.SECURITY_LEVEL_STRONGBOX -> KeySecurity.STRONGBOX
                KeyProperties.SECURITY_LEVEL_TRUSTED_ENVIRONMENT -> KeySecurity.TEE
                KeyProperties.SECURITY_LEVEL_SOFTWARE -> KeySecurity.SOFTWARE
                else -> KeySecurity.UNKNOWN
            }
        } else {
            @Suppress("DEPRECATION")
            if (info.isInsideSecureHardware) KeySecurity.TEE else KeySecurity.SOFTWARE
        }
    } catch (e: Exception) {
        KeySecurity.UNKNOWN
    }
}
