//! M2.1 spike S1: TLS 1.3 mutual authentication with SPKI-fingerprint pinning on rustls.
//!
//! Experimental and isolated from production code. It answers whether the design in
//! specification §2.1 and §7 works as written: TLS 1.3 only, ALPN `openlink/1`, no resumption,
//! verifiers that pin the SHA-256 fingerprint of the peer's `SubjectPublicKeyInfo` and delegate the
//! `CertificateVerify` signature check to rustls, and an enrollment window standing in for the
//! pairing window.

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{NoServerSessionStorage, ParsedCertificate};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, Error,
    PeerIncompatible, ServerConfig, SignatureScheme,
};
use subtle::ConstantTimeEq;

/// The only ALPN value of protocol version 1.
pub const ALPN: &[u8] = b"openlink/1";
/// TLS handshake limit (specification §6.3).
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// The only signature scheme an OpenLink identity key produces (ECDSA P-256, SHA-256).
pub const SCHEME: SignatureScheme = SignatureScheme::ECDSA_NISTP256_SHA256;

/// SHA-256 of a DER `SubjectPublicKeyInfo` (specification §1).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    /// The fingerprint of a certificate's public key. Fails for unparsable certificates.
    pub fn of_certificate(cert: &CertificateDer<'_>) -> Result<Self, Error> {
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

    /// Lower-case hex, the form used on the command line of the spike.
    pub fn to_hex(self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Parses 64 hex digits.
    pub fn from_hex(text: &str) -> Option<Self> {
        if text.len() != 64 || !text.is_ascii() {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(Self(out))
    }

    /// Constant-time comparison (security rules).
    pub fn ct_eq(&self, other: &Self) -> bool {
        self.0.ct_eq(&other.0).into()
    }
}

impl fmt::Debug for Fingerprint {
    /// Shortened form; fingerprints may only be logged shortened.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}…", &self.to_hex()[..12])
    }
}

/// A device identity: a self-signed `CN=OpenLink` certificate for an ECDSA P-256 key.
pub struct Identity {
    /// DER certificate.
    pub cert: CertificateDer<'static>,
    /// PKCS#8 private key. In production the PC key lives in Credential Manager.
    pub key: PrivatePkcs8KeyDer<'static>,
    /// Fingerprint of the certificate's public key.
    pub fingerprint: Fingerprint,
}

impl Identity {
    /// Generates a fresh identity with rcgen.
    pub fn generate() -> anyhow::Result<Self> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)?;
        let mut params = rcgen::CertificateParams::default();
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "OpenLink");
        let cert = params.self_signed(&key)?;
        let cert = cert.der().clone();
        let fingerprint = Fingerprint::of_certificate(&cert)?;
        Ok(Self {
            cert,
            key: PrivatePkcs8KeyDer::from(key.serialize_der()),
            fingerprint,
        })
    }

    /// The private key as rustls wants it.
    pub fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(self.key.clone_key())
    }
}

/// How the PC classifies a verified client (specification §8.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnKind {
    /// The fingerprint is in the trust set.
    Trusted,
    /// Unknown fingerprint accepted because the enrollment (pairing) window was open.
    PairingOnly,
}

/// The PC's in-memory trust set and enrollment window, shared by verifier and server.
#[derive(Debug, Default)]
pub struct TrustState {
    inner: Mutex<TrustInner>,
}

#[derive(Debug, Default)]
struct TrustInner {
    trusted: HashSet<[u8; 32]>,
    window_open: bool,
}

impl TrustState {
    fn lock(&self) -> std::sync::MutexGuard<'_, TrustInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a trusted fingerprint.
    pub fn trust(&self, fp: Fingerprint) {
        self.lock().trusted.insert(fp.0);
    }

    /// Removes a fingerprint; returns whether it was trusted.
    pub fn revoke(&self, fp: Fingerprint) -> bool {
        self.lock().trusted.remove(&fp.0)
    }

    /// Opens or closes the enrollment window.
    pub fn set_window(&self, open: bool) {
        self.lock().window_open = open;
    }

    /// Whether `mode` admits `fp` right now.
    pub fn admits(&self, mode: VerifyMode, fp: Fingerprint) -> bool {
        let inner = self.lock();
        match mode {
            VerifyMode::TrustedOrWindow => inner.trusted.contains(&fp.0) || inner.window_open,
            VerifyMode::TrustedOnly => inner.trusted.contains(&fp.0),
            VerifyMode::WindowOnly => inner.window_open,
        }
    }

    /// Classifies a fingerprint, or `None` if it must be rejected. The set lookup is not
    /// constant-time; the fingerprint is public, so only its presence is decided here.
    pub fn classify(&self, fp: Fingerprint) -> Option<ConnKind> {
        let inner = self.lock();
        if inner.trusted.contains(&fp.0) {
            Some(ConnKind::Trusted)
        } else if inner.window_open {
            Some(ConnKind::PairingOnly)
        } else {
            None
        }
    }
}

fn algorithms() -> WebPkiSupportedAlgorithms {
    rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms
}

/// Exactly one certificate (specification §7, step 1), returning its fingerprint.
fn single_certificate(
    end_entity: &CertificateDer<'_>,
    intermediates: &[CertificateDer<'_>],
) -> Result<Fingerprint, Error> {
    if !intermediates.is_empty() {
        return Err(Error::InvalidCertificate(CertificateError::Other(
            rustls::OtherError(Arc::new(ChainTooLong)),
        )));
    }
    Fingerprint::of_certificate(end_entity)
}

#[derive(Debug)]
struct ChainTooLong;
impl fmt::Display for ChainTooLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("peer sent more than one certificate")
    }
}
impl std::error::Error for ChainTooLong {}

/// Which certificates a [`PinnedClientVerifier`] admits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyMode {
    /// Current specification (§8.5): trusted fingerprints, plus any while the window is open.
    TrustedOrWindow,
    /// Separate-ALPN variant, `openlink/1`: trusted fingerprints only, window or not.
    TrustedOnly,
    /// Separate-ALPN variant, `openlink-pair/1`: any fingerprint, only while the window is open.
    WindowOnly,
}

/// PC side: admits client certificates according to its [`VerifyMode`]. Everything else fails
/// with `access_denied` (specification §9). Possession is always checked.
#[derive(Debug)]
pub struct PinnedClientVerifier {
    trust: Arc<TrustState>,
    mode: VerifyMode,
    algorithms: WebPkiSupportedAlgorithms,
}

impl PinnedClientVerifier {
    /// A verifier over `trust` in the current specification's mode.
    pub fn new(trust: Arc<TrustState>) -> Self {
        Self::with_mode(trust, VerifyMode::TrustedOrWindow)
    }

    /// A verifier over `trust` in `mode`.
    pub fn with_mode(trust: Arc<TrustState>, mode: VerifyMode) -> Self {
        Self {
            trust,
            mode,
            algorithms: algorithms(),
        }
    }
}

impl ClientCertVerifier for PinnedClientVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        // Names, validity and extensions are ignored by design (specification §7).
        let fp = single_certificate(end_entity, intermediates)?;
        if self.trust.admits(self.mode, fp) {
            Ok(ClientCertVerified::assertion())
        } else {
            Err(Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::PeerIncompatible(
            PeerIncompatible::Tls13RequiredForQuic,
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        // Possession: the CertificateVerify signature over the transcript is checked with the
        // certificate's key by rustls' standard verification (specification §7, step 4).
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SCHEME]
    }
}

/// Phone side (here: Rust test clients): pins one expected PC fingerprint.
#[derive(Debug)]
pub struct PinnedServerVerifier {
    expected: Fingerprint,
    algorithms: WebPkiSupportedAlgorithms,
}

impl PinnedServerVerifier {
    /// A verifier that accepts only `expected`.
    pub fn new(expected: Fingerprint) -> Self {
        Self {
            expected,
            algorithms: algorithms(),
        }
    }
}

impl ServerCertVerifier for PinnedServerVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let fp = single_certificate(end_entity, intermediates)?;
        if fp.ct_eq(&self.expected) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::PeerIncompatible(
            PeerIncompatible::Tls13RequiredForQuic,
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SCHEME]
    }
}

fn provider() -> Arc<CryptoProvider> {
    // rustls ranks key-exchange groups itself (post-quantum hybrids, then secp384r1, then
    // X25519/secp256r1), so provider order does not change the choice. Conscrypt sends a key
    // share only for X25519, so with secp384r1 enabled every Android handshake needs a
    // HelloRetryRequest. `S1_KX_NO_P384` removes secp384r1 to measure the alternative.
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    if std::env::var_os("S1_KX_NO_P384").is_some() {
        provider
            .kx_groups
            .retain(|group| group.name() != rustls::NamedGroup::secp384r1);
    }
    Arc::new(provider)
}

/// The PC's server configuration (specification §2.1).
pub fn server_config(identity: &Identity, trust: Arc<TrustState>) -> Result<ServerConfig, Error> {
    let key = provider()
        .key_provider
        .load_private_key(identity.private_key())?;
    let certified = Arc::new(rustls::sign::CertifiedKey::new(
        vec![identity.cert.clone()],
        key,
    ));
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(Arc::new(PinnedClientVerifier::new(trust)))
        .with_cert_resolver(Arc::new(FixedServerCert(certified)));
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(NoServerSessionStorage {});
    config.max_early_data_size = 0;
    Ok(config)
}

/// A server that presents `identity`'s certificate but signs `CertificateVerify` with `signer`'s
/// key: a peer holding a trusted certificate without its private key. Test use only.
pub fn impostor_server_config(
    identity: &Identity,
    signer: &Identity,
    trust: Arc<TrustState>,
) -> Result<ServerConfig, Error> {
    let key = provider()
        .key_provider
        .load_private_key(signer.private_key())?;
    let certified = Arc::new(rustls::sign::CertifiedKey::new(
        vec![identity.cert.clone()],
        key,
    ));
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(Arc::new(PinnedClientVerifier::new(trust)))
        .with_cert_resolver(Arc::new(FixedServerCert(certified)));
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(NoServerSessionStorage {});
    Ok(config)
}

#[derive(Debug)]
struct FixedServerCert(Arc<rustls::sign::CertifiedKey>);

impl rustls::server::ResolvesServerCert for FixedServerCert {
    fn resolve(
        &self,
        client_hello: rustls::server::ClientHello<'_>,
    ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        tracing::debug!(
            groups = ?client_hello.named_groups(),
            schemes = ?client_hello.signature_schemes(),
            "client hello"
        );
        Some(Arc::clone(&self.0))
    }
}

/// A Rust client configuration that pins `expected` and authenticates with `identity`.
pub fn client_config(identity: &Identity, expected: Fingerprint) -> Result<ClientConfig, Error> {
    let mut config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        // "dangerous" is rustls' name for any custom verifier; this one pins a fingerprint.
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedServerVerifier::new(expected)))
        .with_client_auth_cert(vec![identity.cert.clone()], identity.private_key())?;
    config.alpn_protocols = vec![ALPN.to_vec()];
    Ok(config)
}

/// Why an accepted TCP connection did not become a TLS connection.
#[derive(Debug, thiserror::Error)]
pub enum AcceptError {
    /// The handshake failed (bad certificate, wrong version, plaintext, ...).
    #[error("handshake failed: {0}")]
    Handshake(std::io::Error),
    /// The handshake did not finish within [`HANDSHAKE_TIMEOUT`].
    #[error("handshake timed out")]
    Timeout,
    /// The client did not negotiate `openlink/1` (specification §2.1).
    #[error("openlink/1 was not negotiated")]
    Alpn,
    /// No peer certificate after a completed handshake (cannot happen with mandatory auth).
    #[error("no peer certificate")]
    NoPeerCertificate,
    /// Trust changed between verification and registration (specification §9.2).
    #[error("trust was revoked during the handshake")]
    Revoked,
}
/// A server-side TLS stream over TCP.
pub type ServerStream = tokio_rustls::server::TlsStream<tokio::net::TcpStream>;

/// Runs the server handshake on `tcp` and checks that ALPN `openlink/1` was negotiated.
pub async fn handshake(
    acceptor: &tokio_rustls::TlsAcceptor,
    tcp: tokio::net::TcpStream,
) -> Result<ServerStream, AcceptError> {
    let stream = tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(tcp))
        .await
        .map_err(|_| AcceptError::Timeout)?
        .map_err(AcceptError::Handshake)?;
    if stream.get_ref().1.alpn_protocol() != Some(ALPN) {
        return Err(AcceptError::Alpn);
    }
    Ok(stream)
}

/// Re-derives the peer fingerprint from the authenticated connection and classifies it against
/// the trust state as it is now, so a revocation during the handshake is not missed (§9.2).
pub fn register(
    trust: &TrustState,
    stream: &ServerStream,
) -> Result<(Fingerprint, ConnKind), AcceptError> {
    let fp = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|certs| certs.first())
        .and_then(|cert| Fingerprint::of_certificate(cert).ok())
        .ok_or(AcceptError::NoPeerCertificate)?;
    let kind = trust.classify(fp).ok_or(AcceptError::Revoked)?;
    Ok((fp, kind))
}

/// [`handshake`] followed by [`register`].
pub async fn accept(
    acceptor: &tokio_rustls::TlsAcceptor,
    trust: &TrustState,
    tcp: tokio::net::TcpStream,
) -> Result<(ServerStream, Fingerprint, ConnKind), AcceptError> {
    let stream = handshake(acceptor, tcp).await?;
    let (fp, kind) = register(trust, &stream)?;
    Ok((stream, fp, kind))
}

/// ALPN value of the separate-ALPN pairing variant evaluated in spike S1.
pub const PAIRING_ALPN: &[u8] = b"openlink-pair/1";

/// Separate-ALPN variant: the ClientHello's ALPN list chooses the server configuration before
/// any certificate is verified. `openlink/1` gets a verifier that admits only trusted devices;
/// `openlink-pair/1` gets one that admits any device that proves possession of its key, and
/// only while the pairing window is open.
pub struct IntentAcceptor {
    trusted: Arc<ServerConfig>,
    pairing: Arc<ServerConfig>,
}

impl IntentAcceptor {
    /// Builds both configurations over the same identity and trust state.
    pub fn new(identity: &Identity, trust: Arc<TrustState>) -> Result<Self, Error> {
        let build = |mode: VerifyMode, alpn: &[u8]| -> Result<Arc<ServerConfig>, Error> {
            let key = provider()
                .key_provider
                .load_private_key(identity.private_key())?;
            let certified = Arc::new(rustls::sign::CertifiedKey::new(
                vec![identity.cert.clone()],
                key,
            ));
            let mut config = ServerConfig::builder_with_provider(provider())
                .with_protocol_versions(&[&rustls::version::TLS13])?
                .with_client_cert_verifier(Arc::new(PinnedClientVerifier::with_mode(
                    Arc::clone(&trust),
                    mode,
                )))
                .with_cert_resolver(Arc::new(FixedServerCert(certified)));
            config.alpn_protocols = vec![alpn.to_vec()];
            config.send_tls13_tickets = 0;
            config.session_storage = Arc::new(NoServerSessionStorage {});
            Ok(Arc::new(config))
        };
        Ok(Self {
            trusted: build(VerifyMode::TrustedOnly, ALPN)?,
            pairing: build(VerifyMode::WindowOnly, PAIRING_ALPN)?,
        })
    }

    /// Reads the ClientHello, picks the configuration by ALPN, and completes the handshake.
    /// The connection kind follows from the configuration, never from later messages.
    pub async fn accept(
        &self,
        tcp: tokio::net::TcpStream,
    ) -> Result<(ServerStream, ConnKind), AcceptError> {
        let run = async {
            let start =
                tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), tcp)
                    .await
                    .map_err(AcceptError::Handshake)?;
            let pairing = start
                .client_hello()
                .alpn()
                .is_some_and(|mut offered| offered.any(|p| p == PAIRING_ALPN));
            let (config, kind, alpn) = if pairing {
                (
                    Arc::clone(&self.pairing),
                    ConnKind::PairingOnly,
                    PAIRING_ALPN,
                )
            } else {
                (Arc::clone(&self.trusted), ConnKind::Trusted, ALPN)
            };
            let stream = start
                .into_stream(config)
                .await
                .map_err(AcceptError::Handshake)?;
            if stream.get_ref().1.alpn_protocol() != Some(alpn) {
                return Err(AcceptError::Alpn);
            }
            Ok((stream, kind))
        };
        tokio::time::timeout(HANDSHAKE_TIMEOUT, run)
            .await
            .map_err(|_| AcceptError::Timeout)?
    }
}
