//! TLS 1.3 transport with mutual authentication and fingerprint pinning (specification §2.1, §7).
//!
//! The PC runs [`ServerTls`]. The ClientHello's ALPN list selects one of two server
//! configurations before any certificate is verified: `openlink/1` admits only fingerprints in
//! the trust set, `openlink-pair/1` admits any certificate whose key signs the handshake, and only
//! while a pairing window is open (specification §8.5). The connection kind follows from the
//! configuration and never changes. Every certificate check delegates the `CertificateVerify`
//! signature to rustls, so possession of the key is always verified.

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{NoServerSessionStorage, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, Error,
    PeerIncompatible, ServerConfig, SignatureScheme,
};
use tokio::net::TcpStream;

use crate::identity::{Fingerprint, Identity};

/// ALPN of trusted application connections (protocol major version 1).
pub const ALPN_TRUSTED: &[u8] = b"openlink/1";
/// ALPN of pairing-only connections.
pub const ALPN_PAIRING: &[u8] = b"openlink-pair/1";
/// ALPN of file-transfer data connections (specification §11.7.3); trusted fingerprints only.
pub const ALPN_FILE: &[u8] = b"openlink-file/1";
/// ALPN of screen-mirroring video connections (specification §11.11.3); trusted fingerprints only.
pub const ALPN_SCREEN: &[u8] = b"openlink-screen/1";
/// An authenticated phone gallery lease.
pub const ALPN_GALLERY: &[u8] = b"openlink-gallery/1";
/// TLS handshake limit (specification §6.3). It bounds only the handshake.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// TCP connect limit per address (specification §6.3).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The only signature scheme an OpenLink identity key produces.
pub const SCHEME: SignatureScheme = SignatureScheme::ECDSA_NISTP256_SHA256;

/// A server-side TLS stream.
pub type ServerStream = tokio_rustls::server::TlsStream<TcpStream>;
/// A client-side TLS stream.
pub type ClientStream = tokio_rustls::client::TlsStream<TcpStream>;

/// How the PC classifies an authenticated client (specification §8.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnKind {
    /// `openlink/1` and the fingerprint is trusted.
    Trusted,
    /// `openlink-pair/1` while the pairing window is open.
    Pairing,
    /// `openlink-file/1` and the fingerprint is trusted: one file-transfer data stream.
    File,
    /// `openlink-screen/1` and the fingerprint is trusted: one screen-mirroring video stream.
    Screen,
    /// An authorized, bounded gallery connection.
    Gallery,
    /// A separately consented webcam connection.
    Webcam,
}

/// The PC's admission policy, consulted by the certificate verifier during every handshake.
pub trait TrustPolicy: Send + Sync + fmt::Debug {
    /// Whether `fingerprint` is in the in-memory trust set right now.
    fn is_trusted(&self, fingerprint: &Fingerprint) -> bool;
    /// Whether a pairing window is open right now.
    fn pairing_open(&self) -> bool;
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn algorithms() -> WebPkiSupportedAlgorithms {
    rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms
}

#[derive(Debug)]
struct ChainTooLong;
impl fmt::Display for ChainTooLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("peer sent more than one certificate")
    }
}
impl std::error::Error for ChainTooLong {}

/// Exactly one certificate (specification §7, step 1); returns its fingerprint.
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

fn tls12_refused() -> Result<HandshakeSignatureValid, Error> {
    Err(Error::PeerIncompatible(
        PeerIncompatible::Tls13RequiredForQuic,
    ))
}

/// PC side: admits client certificates according to the policy and connection kind. Anything
/// else fails the handshake with `access_denied` (specification §9).
#[derive(Debug)]
struct PinnedClientVerifier {
    policy: Arc<dyn TrustPolicy>,
    kind: ConnKind,
    algorithms: WebPkiSupportedAlgorithms,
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
        let fingerprint = single_certificate(end_entity, intermediates)?;
        let admitted = match self.kind {
            ConnKind::Trusted
            | ConnKind::File
            | ConnKind::Screen
            | ConnKind::Gallery
            | ConnKind::Webcam => self.policy.is_trusted(&fingerprint),
            ConnKind::Pairing => self.policy.pairing_open(),
        };
        if admitted {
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
        tls12_refused()
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        // Possession: the CertificateVerify signature over the transcript, checked with the
        // certificate's key by rustls' standard verification (specification §7, step 4).
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SCHEME]
    }
}

/// Client side: accepts only the expected PC fingerprint.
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
        let fingerprint = single_certificate(end_entity, intermediates)?;
        if fingerprint.ct_eq(&self.expected) {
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
        tls12_refused()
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

#[derive(Debug)]
struct FixedCert(Arc<CertifiedKey>);

impl ResolvesServerCert for FixedCert {
    fn resolve(&self, _hello: rustls::server::ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(&self.0))
    }
}

fn certified_key(identity: &Identity) -> Result<Arc<CertifiedKey>, Error> {
    let key = provider()
        .key_provider
        .load_private_key(identity.private_key())?;
    Ok(Arc::new(CertifiedKey::new(
        vec![identity.certificate().clone()],
        key,
    )))
}

fn server_config(
    identity: &Identity,
    policy: Arc<dyn TrustPolicy>,
    kind: ConnKind,
) -> Result<Arc<ServerConfig>, Error> {
    let verifier = PinnedClientVerifier {
        policy,
        kind,
        algorithms: algorithms(),
    };
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(Arc::new(verifier))
        .with_cert_resolver(Arc::new(FixedCert(certified_key(identity)?)));
    config.alpn_protocols = vec![match kind {
        ConnKind::Trusted => ALPN_TRUSTED.to_vec(),
        ConnKind::Pairing => ALPN_PAIRING.to_vec(),
        ConnKind::File => ALPN_FILE.to_vec(),
        ConnKind::Screen => ALPN_SCREEN.to_vec(),
        ConnKind::Gallery => ALPN_GALLERY.to_vec(),
        ConnKind::Webcam => crate::engine::webcam::ALPN.to_vec(),
    }];
    // Every connection performs full certificate authentication (specification §2.1).
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(NoServerSessionStorage {});
    config.max_early_data_size = 0;
    Ok(Arc::new(config))
}

/// Why an accepted TCP connection did not become an authenticated TLS connection.
#[derive(Debug, thiserror::Error)]
pub enum AcceptError {
    /// The handshake failed: unknown or wrong certificate, missing certificate, TLS below 1.3,
    /// plaintext, closed window, reset.
    #[error("handshake failed: {0}")]
    Handshake(std::io::Error),
    /// The handshake did not finish within the handshake timeout.
    #[error("handshake timed out")]
    Timeout,
    /// The negotiated ALPN is not the one the configuration requires.
    #[error("required ALPN was not negotiated")]
    Alpn,
    /// No peer certificate after a completed handshake (cannot happen with mandatory auth).
    #[error("no peer certificate")]
    NoPeerCertificate,
}

/// The PC's TLS acceptor.
pub struct ServerTls {
    trusted: Arc<ServerConfig>,
    pairing: Arc<ServerConfig>,
    file: Arc<ServerConfig>,
    screen: Arc<ServerConfig>,
    gallery: Arc<ServerConfig>,
    webcam: Arc<ServerConfig>,
    handshake_timeout: Duration,
}

impl fmt::Debug for ServerTls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerTls").finish_non_exhaustive()
    }
}

impl ServerTls {
    /// Builds both configurations over one identity and admission policy.
    pub fn new(identity: &Identity, policy: Arc<dyn TrustPolicy>) -> Result<Self, Error> {
        Ok(Self {
            trusted: server_config(identity, Arc::clone(&policy), ConnKind::Trusted)?,
            pairing: server_config(identity, Arc::clone(&policy), ConnKind::Pairing)?,
            file: server_config(identity, Arc::clone(&policy), ConnKind::File)?,
            screen: server_config(identity, Arc::clone(&policy), ConnKind::Screen)?,
            gallery: server_config(identity, Arc::clone(&policy), ConnKind::Gallery)?,
            webcam: server_config(identity, policy, ConnKind::Webcam)?,
            handshake_timeout: HANDSHAKE_TIMEOUT,
        })
    }

    /// Overrides the handshake timeout (tests).
    pub fn with_handshake_timeout(mut self, timeout: Duration) -> Self {
        self.handshake_timeout = timeout;
        self
    }

    /// Reads the ClientHello, picks the configuration by ALPN, completes the handshake, checks the
    /// negotiated ALPN and returns the authenticated peer fingerprint. The caller must still
    /// re-check trust when registering the connection (specification §9.2).
    pub async fn accept(
        &self,
        tcp: TcpStream,
    ) -> Result<(ServerStream, Fingerprint, ConnKind), AcceptError> {
        let run = async {
            let start =
                tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), tcp)
                    .await
                    .map_err(AcceptError::Handshake)?;
            let offers = |wanted: &[u8]| {
                start
                    .client_hello()
                    .alpn()
                    .is_some_and(|mut offered| offered.any(|p| p == wanted))
            };
            let (config, kind, alpn) = if offers(ALPN_PAIRING) {
                (Arc::clone(&self.pairing), ConnKind::Pairing, ALPN_PAIRING)
            } else if offers(ALPN_FILE) {
                (Arc::clone(&self.file), ConnKind::File, ALPN_FILE)
            } else if offers(ALPN_GALLERY) {
                (Arc::clone(&self.gallery), ConnKind::Gallery, ALPN_GALLERY)
            } else if offers(crate::engine::webcam::ALPN) {
                (
                    Arc::clone(&self.webcam),
                    ConnKind::Webcam,
                    crate::engine::webcam::ALPN,
                )
            } else if offers(ALPN_SCREEN) {
                (Arc::clone(&self.screen), ConnKind::Screen, ALPN_SCREEN)
            } else {
                (Arc::clone(&self.trusted), ConnKind::Trusted, ALPN_TRUSTED)
            };
            let stream = start
                .into_stream(config)
                .await
                .map_err(AcceptError::Handshake)?;
            // rustls completes a handshake in which the client offered no ALPN at all.
            if stream.get_ref().1.alpn_protocol() != Some(alpn) {
                return Err(AcceptError::Alpn);
            }
            let fingerprint = stream
                .get_ref()
                .1
                .peer_certificates()
                .and_then(|certs| certs.first())
                .and_then(|cert| Fingerprint::of_certificate(cert).ok())
                .ok_or(AcceptError::NoPeerCertificate)?;
            Ok((stream, fingerprint, kind))
        };
        tokio::time::timeout(self.handshake_timeout, run)
            .await
            .map_err(|_| AcceptError::Timeout)?
    }
}

/// A client configuration that pins `expected`, authenticates with `identity` and offers exactly
/// one ALPN value. Used by Rust clients (tests and `openlink-cli`); the phone uses `SSLSocket`.
pub fn client_config(
    identity: &Identity,
    expected: Fingerprint,
    alpn: &[u8],
) -> Result<Arc<ClientConfig>, Error> {
    let mut config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        // "dangerous" is rustls' name for any custom verifier; this one pins a fingerprint.
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedServerVerifier::new(expected)))
        .with_client_auth_cert(vec![identity.certificate().clone()], identity.private_key())?;
    config.alpn_protocols = vec![alpn.to_vec()];
    config.resumption = rustls::client::Resumption::disabled();
    config.enable_early_data = false;
    Ok(Arc::new(config))
}

/// Why a client connection attempt failed.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// TCP connect failed or timed out.
    #[error("could not reach {0}")]
    Unreachable(SocketAddr),
    /// The handshake failed (wrong PC, refused identity, closed pairing window).
    #[error("handshake failed: {0}")]
    Handshake(std::io::Error),
    /// The handshake did not finish in time.
    #[error("handshake timed out")]
    Timeout,
    /// The server did not select the offered ALPN.
    #[error("required ALPN was not negotiated")]
    Alpn,
}

/// Connects to `addr` and completes the client handshake.
pub async fn connect(
    addr: SocketAddr,
    config: Arc<ClientConfig>,
) -> Result<ClientStream, ConnectError> {
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
        .await
        .map_err(|_| ConnectError::Unreachable(addr))?
        .map_err(|_| ConnectError::Unreachable(addr))?;
    let _ = tcp.set_nodelay(true);
    let alpn = config.alpn_protocols.first().cloned();
    let connector = tokio_rustls::TlsConnector::from(config);
    // The server name is unused: the verifier pins the fingerprint and ignores names.
    let name = ServerName::try_from("openlink.invalid").map_err(|_| ConnectError::Alpn)?;
    let stream = tokio::time::timeout(HANDSHAKE_TIMEOUT, connector.connect(name, tcp))
        .await
        .map_err(|_| ConnectError::Timeout)?
        .map_err(ConnectError::Handshake)?;
    if stream.get_ref().1.alpn_protocol() != alpn.as_deref() {
        return Err(ConnectError::Alpn);
    }
    Ok(stream)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod webcam_probe {
    use super::*;
    use crate::engine::webcam::{self, Access, Gate, Owner};
    use std::time::Instant;
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;
    use tokio_util::sync::CancellationToken;

    #[derive(Debug)]
    struct Only(Fingerprint);
    impl TrustPolicy for Only {
        fn is_trusted(&self, fingerprint: &Fingerprint) -> bool {
            self.0.ct_eq(fingerprint)
        }
        fn pairing_open(&self) -> bool {
            false
        }
    }

    // Isolated test listener: reuse the exact pinned trusted verifier and TLS
    // configuration, with the proposed webcam ALPN. Production routing is unchanged.
    #[tokio::test]
    async fn webcam_mutual_tls_and_single_use_claim() {
        let pc = Identity::generate().unwrap();
        let phone = Identity::generate().unwrap();
        let stranger = Identity::generate().unwrap();
        let policy = Arc::new(Only(phone.fingerprint()));
        let mut config = server_config(&pc, policy, ConnKind::Screen).unwrap();
        Arc::get_mut(&mut config).unwrap().alpn_protocols = vec![webcam::ALPN.to_vec()];
        let acceptor = tokio_rustls::TlsAcceptor::from(config);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let mut gate = Gate::default();
        let access = Access {
            owner: Owner {
                peer: phone.fingerprint(),
                generation: 1,
            },
            permitted: true,
            control: CancellationToken::new(),
        };
        let claim = gate.request(&access, Instant::now()).unwrap();
        assert!(gate.approve(&access, claim.stream, Instant::now()));

        for (identity, allowed) in [(&stranger, false), (&phone, true), (&phone, false)] {
            let client = async {
                let config = client_config(identity, pc.fingerprint(), webcam::ALPN).unwrap();
                if let Ok(mut stream) = connect(addr, config).await {
                    let _ = stream.write_all(&claim.encode()).await;
                    let _ = stream.shutdown().await;
                }
            };
            let server = async {
                let (tcp, _) = listener.accept().await.unwrap();
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    assert!(!allowed);
                    return;
                };
                assert_eq!(tls.get_ref().1.alpn_protocol(), Some(webcam::ALPN));
                let peer =
                    Fingerprint::of_certificate(&tls.get_ref().1.peer_certificates().unwrap()[0])
                        .unwrap();
                assert_eq!(peer, phone.fingerprint());
                let received = webcam::read_claim(&mut tls, &access.control).await.unwrap();
                let lease = gate.claim(&access, peer, received, Instant::now());
                assert_eq!(lease.is_some(), allowed);
                if let Some(lease) = lease {
                    let cancel = lease.cancellation();
                    gate.revoke(access.owner);
                    assert!(cancel.is_cancelled());
                }
            };
            tokio::time::timeout(Duration::from_secs(15), async {
                tokio::join!(client, server);
            })
            .await
            .unwrap();
        }
    }
}
