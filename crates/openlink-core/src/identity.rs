//! Device identities (specification §1, §7): a persistent ECDSA P-256 key, a self-signed
//! `CN=OpenLink` certificate regenerated at every start, and the SPKI fingerprint that is the
//! device's only identifier.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::ParsedCertificate;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

/// SHA-256 of a DER `SubjectPublicKeyInfo` (32 bytes).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    /// The fingerprint of a certificate's public key.
    pub fn of_certificate(cert: &CertificateDer<'_>) -> Result<Self, rustls::Error> {
        let parsed = ParsedCertificate::try_from(cert)?;
        Ok(Self::of_spki(parsed.subject_public_key_info().as_ref()))
    }

    /// The fingerprint of a DER `SubjectPublicKeyInfo`.
    pub fn of_spki(spki: &[u8]) -> Self {
        let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, spki);
        let mut out = [0u8; 32];
        out.copy_from_slice(digest.as_ref());
        Self(out)
    }

    /// The device ID: base64url without padding, 43 characters (specification §1).
    pub fn device_id(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    /// Parses a device ID. Rejects anything that does not decode to exactly 32 bytes.
    pub fn from_device_id(text: &str) -> Option<Self> {
        if text.len() != 43 {
            return None;
        }
        let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
        <[u8; 32]>::try_from(bytes.as_slice()).ok().map(Self)
    }

    /// Constant-time comparison (security rules).
    pub fn ct_eq(&self, other: &Self) -> bool {
        self.0.ct_eq(&other.0).into()
    }

    /// The first 8 characters of the device ID, used in mDNS names and short log entries.
    pub fn short(&self) -> String {
        let mut id = self.device_id();
        id.truncate(8);
        id
    }
}

impl fmt::Debug for Fingerprint {
    /// Shortened form; fingerprints may only be logged shortened.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}…", self.short())
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// Failure to load or create an identity.
#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    /// The key store could not be read or written. The identity is not regenerated silently:
    /// a new identity would silently break every existing pairing.
    #[error("identity key storage is unavailable: {0}")]
    Storage(String),
    /// A stored key exists but is not a valid ECDSA P-256 PKCS#8 key.
    #[error("the stored identity key is damaged")]
    Corrupt,
    /// Key generation or certificate creation failed.
    #[error("identity could not be created: {0}")]
    Crypto(String),
}

/// Where a device's private key lives. The PC implementation uses Windows Credential Manager.
pub trait KeyStore {
    /// The stored PKCS#8 key, `Ok(None)` if none was ever stored.
    fn load(&self) -> Result<Option<Zeroizing<Vec<u8>>>, IdentityError>;
    /// Stores a PKCS#8 key, replacing any previous one.
    fn save(&self, pkcs8: &[u8]) -> Result<(), IdentityError>;
}

/// A device identity: certificate, private key and fingerprint.
pub struct Identity {
    cert: CertificateDer<'static>,
    key: Zeroizing<Vec<u8>>,
    fingerprint: Fingerprint,
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

impl Identity {
    /// Generates a fresh identity with a new key.
    pub fn generate() -> Result<Self, IdentityError> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(|e| IdentityError::Crypto(e.to_string()))?;
        Self::from_key_pair(&key)
    }

    /// Rebuilds an identity from a stored PKCS#8 key; the certificate is regenerated.
    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, IdentityError> {
        let der = PrivatePkcs8KeyDer::from(pkcs8.to_vec());
        let key =
            rcgen::KeyPair::from_pkcs8_der_and_sign_algo(&der, &rcgen::PKCS_ECDSA_P256_SHA256)
                .map_err(|_| IdentityError::Corrupt)?;
        Self::from_key_pair(&key)
    }

    fn from_key_pair(key: &rcgen::KeyPair) -> Result<Self, IdentityError> {
        let mut params = rcgen::CertificateParams::default();
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "OpenLink");
        let cert = params
            .self_signed(key)
            .map_err(|e| IdentityError::Crypto(e.to_string()))?;
        let cert = cert.der().clone();
        let fingerprint =
            Fingerprint::of_certificate(&cert).map_err(|e| IdentityError::Crypto(e.to_string()))?;
        Ok(Self {
            cert,
            key: Zeroizing::new(key.serialize_der()),
            fingerprint,
        })
    }

    /// Loads the identity from `store`, creating and storing one only if none exists. A storage
    /// error or damaged key is returned to the caller instead of being replaced.
    pub fn load_or_create(store: &dyn KeyStore) -> Result<(Self, bool), IdentityError> {
        match store.load()? {
            Some(pkcs8) => Ok((Self::from_pkcs8(&pkcs8)?, false)),
            None => {
                let identity = Self::generate()?;
                store.save(&identity.key)?;
                Ok((identity, true))
            }
        }
    }

    /// The certificate presented in TLS handshakes.
    pub fn certificate(&self) -> &CertificateDer<'static> {
        &self.cert
    }

    /// The private key for rustls.
    pub fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.to_vec()))
    }

    /// The identity's fingerprint.
    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct MemoryStore {
        key: RefCell<Option<Vec<u8>>>,
        fail: bool,
    }

    impl KeyStore for MemoryStore {
        fn load(&self) -> Result<Option<Zeroizing<Vec<u8>>>, IdentityError> {
            if self.fail {
                return Err(IdentityError::Storage("locked".into()));
            }
            Ok(self.key.borrow().clone().map(Zeroizing::new))
        }
        fn save(&self, pkcs8: &[u8]) -> Result<(), IdentityError> {
            *self.key.borrow_mut() = Some(pkcs8.to_vec());
            Ok(())
        }
    }

    #[test]
    fn identity_persists_across_loads() -> Result<(), IdentityError> {
        let store = MemoryStore::default();
        let (first, created) = Identity::load_or_create(&store)?;
        assert!(created);
        let (second, created) = Identity::load_or_create(&store)?;
        assert!(!created);
        assert_eq!(first.fingerprint(), second.fingerprint());
        Ok(())
    }

    #[test]
    fn storage_failure_does_not_create_a_new_identity() {
        let store = MemoryStore {
            fail: true,
            ..Default::default()
        };
        assert!(matches!(
            Identity::load_or_create(&store),
            Err(IdentityError::Storage(_))
        ));
        assert!(store.key.borrow().is_none());
    }

    #[test]
    fn damaged_key_is_reported() {
        let store = MemoryStore::default();
        *store.key.borrow_mut() = Some(vec![1, 2, 3]);
        assert!(matches!(
            Identity::load_or_create(&store),
            Err(IdentityError::Corrupt)
        ));
    }

    #[test]
    fn device_id_round_trip() -> Result<(), IdentityError> {
        let id = Identity::generate()?.fingerprint();
        let text = id.device_id();
        assert_eq!(text.len(), 43);
        assert_eq!(Fingerprint::from_device_id(&text), Some(id));
        assert_eq!(Fingerprint::from_device_id("short"), None);
        Ok(())
    }
}
