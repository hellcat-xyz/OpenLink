//! Spike S1, Rust side: every acceptance and rejection rule of specification §2.1 and §7 against
//! the rustls server configuration, using Rust clients over loopback TCP.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use openlink_core::protocol::{BoundedString, Capabilities, DeviceKind, Hello};
use openlink_core::session::{
    self, CloseReason, Role, SessionCommand, SessionConfig, SessionEvent, SessionState,
};
use rustls::client::ResolvesClientCert;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::sign::CertifiedKey;
use rustls::{AlertDescription, ClientConfig, HandshakeKind, ProtocolVersion, SignatureScheme};
use spike_s1_tls::{
    ALPN, AcceptError, ConnKind, Fingerprint, Identity, PinnedServerVerifier, ServerStream,
    TrustState, client_config, handshake, register, server_config,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_rustls::{TlsAcceptor, TlsConnector};

const STEP: Duration = Duration::from_secs(5);

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn hello(kind: DeviceKind) -> Hello {
    Hello {
        app_version: BoundedString::new("0.1.0").unwrap(),
        device_name: BoundedString::new("openlink-s1-test").unwrap(),
        device_kind: kind,
        platform: BoundedString::new("test").unwrap(),
        capabilities: Capabilities::default(),
    }
}

/// What the server did with one connection.
#[derive(Debug)]
enum Outcome {
    Rejected(AcceptError),
    Accepted {
        kind: ConnKind,
        fp: Fingerprint,
        stream: Box<ServerStream>,
    },
}

struct Server {
    addr: SocketAddr,
    identity: Identity,
    trust: Arc<TrustState>,
    outcomes: mpsc::UnboundedReceiver<Outcome>,
}

async fn server() -> Server {
    let identity = Identity::generate().unwrap();
    let trust = Arc::new(TrustState::default());
    let acceptor = TlsAcceptor::from(Arc::new(
        server_config(&identity, Arc::clone(&trust)).unwrap(),
    ));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, outcomes) = mpsc::unbounded_channel();
    let trust_for_loop = Arc::clone(&trust);
    tokio::spawn(async move {
        loop {
            let (tcp, _) = listener.accept().await.unwrap();
            let outcome = match handshake(&acceptor, tcp).await {
                Err(error) => Outcome::Rejected(error),
                Ok(stream) => match register(&trust_for_loop, &stream) {
                    Err(error) => Outcome::Rejected(error),
                    Ok((fp, kind)) => Outcome::Accepted {
                        kind,
                        fp,
                        stream: Box::new(stream),
                    },
                },
            };
            if tx.send(outcome).is_err() {
                return;
            }
        }
    });
    Server {
        addr,
        identity,
        trust,
        outcomes,
    }
}

impl Server {
    async fn next(&mut self) -> Outcome {
        timeout(STEP, self.outcomes.recv()).await.unwrap().unwrap()
    }

    async fn expect_rejected(&mut self) -> AcceptError {
        match self.next().await {
            Outcome::Rejected(error) => error,
            Outcome::Accepted { kind, .. } => panic!("expected rejection, accepted as {kind:?}"),
        }
    }

    async fn expect_accepted(&mut self) -> (ConnKind, Fingerprint, ServerStream) {
        match self.next().await {
            Outcome::Accepted { kind, fp, stream } => (kind, fp, *stream),
            Outcome::Rejected(error) => panic!("expected acceptance, got {error}"),
        }
    }
}

type ClientStream = tokio_rustls::client::TlsStream<TcpStream>;

async fn connect(addr: SocketAddr, config: ClientConfig) -> Result<ClientStream, std::io::Error> {
    let tcp = TcpStream::connect(addr).await?;
    let name = ServerName::try_from("openlink").unwrap();
    timeout(
        STEP,
        TlsConnector::from(Arc::new(config)).connect(name, tcp),
    )
    .await
    .unwrap()
}

/// The TLS alert or error a client observes: during the handshake, or on its first read (in
/// TLS 1.3 the client finishes before the server has checked the client certificate).
async fn client_failure(addr: SocketAddr, config: ClientConfig) -> rustls::Error {
    let io_error = match connect(addr, config).await {
        Err(error) => error,
        Ok(mut stream) => {
            let mut buf = [0u8; 16];
            match timeout(STEP, stream.read(&mut buf)).await.unwrap() {
                Err(error) => error,
                Ok(n) => panic!("expected a TLS failure, read returned {n}"),
            }
        }
    };
    io_error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .cloned()
        .unwrap_or_else(|| panic!("not a rustls error: {io_error:?}"))
}

fn assert_handshake_error(error: AcceptError) -> String {
    match error {
        AcceptError::Handshake(e) => e.to_string(),
        other => panic!("expected a handshake error, got {other}"),
    }
}

#[tokio::test]
async fn trusted_client_runs_the_m1_session_over_tls() {
    let mut server = server().await;
    let client = Identity::generate().unwrap();
    server.trust.trust(client.fingerprint);
    let stream = connect(
        server.addr,
        client_config(&client, server.identity.fingerprint).unwrap(),
    )
    .await
    .unwrap();
    let conn = stream.get_ref().1;
    assert_eq!(conn.protocol_version(), Some(ProtocolVersion::TLSv1_3));
    assert_eq!(conn.alpn_protocol(), Some(ALPN));
    assert_eq!(conn.handshake_kind(), Some(HandshakeKind::Full));

    let (kind, fp, server_stream) = server.expect_accepted().await;
    assert_eq!(kind, ConnKind::Trusted);
    assert!(fp.ct_eq(&client.fingerprint));
    let (server_handle, server_task) = session::spawn(
        server_stream,
        SessionConfig::new(Role::Server, hello(DeviceKind::Desktop)),
    );
    let (mut handle, task) = session::spawn(
        stream,
        SessionConfig::new(Role::Client, hello(DeviceKind::Phone)),
    );
    let state = timeout(
        STEP,
        handle
            .state
            .wait_for(|s| !matches!(s, SessionState::AwaitingHello)),
    )
    .await
    .unwrap()
    .unwrap()
    .clone();
    assert!(
        matches!(state, SessionState::Established { .. }),
        "{state:?}"
    );
    handle.commands.send(SessionCommand::Ping).await.unwrap();
    let event = timeout(STEP, handle.events.recv()).await.unwrap().unwrap();
    assert!(
        matches!(event, SessionEvent::PongReceived { .. }),
        "{event:?}"
    );

    let started = std::time::Instant::now();
    handle.commands.send(SessionCommand::Close).await.unwrap();
    assert_eq!(
        timeout(STEP, task).await.unwrap().unwrap(),
        CloseReason::LocalShutdown
    );
    assert_eq!(
        timeout(STEP, server_task).await.unwrap().unwrap(),
        CloseReason::PeerGoodbye(openlink_core::protocol::GoodbyeReason::Shutdown)
    );
    // Both sides closed with close_notify, so nobody waited out the 2 s grace period.
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    drop(server_handle);
}

#[tokio::test]
async fn close_notify_is_distinguished_from_a_truncated_connection() {
    let mut server = server().await;
    let client = Identity::generate().unwrap();
    server.trust.trust(client.fingerprint);
    let config = client_config(&client, server.identity.fingerprint).unwrap();

    // Server closes with close_notify: the client reads a clean end of stream.
    let mut stream = connect(server.addr, config.clone()).await.unwrap();
    let (_, _, mut server_stream) = server.expect_accepted().await;
    server_stream.shutdown().await.unwrap();
    let mut buf = [0u8; 16];
    assert_eq!(
        timeout(STEP, stream.read(&mut buf)).await.unwrap().unwrap(),
        0
    );

    // Client drops the TCP connection without close_notify: the server sees UnexpectedEof.
    let stream = connect(server.addr, config).await.unwrap();
    let (_, _, mut server_stream) = server.expect_accepted().await;
    let (tcp, _) = stream.into_inner();
    drop(tcp);
    let error = timeout(STEP, server_stream.read(&mut buf))
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
}

#[tokio::test]
async fn unknown_client_certificate_gets_access_denied() {
    let mut server = server().await;
    let stranger = Identity::generate().unwrap();
    let error = client_failure(
        server.addr,
        client_config(&stranger, server.identity.fingerprint).unwrap(),
    )
    .await;
    assert_eq!(
        error,
        rustls::Error::AlertReceived(AlertDescription::AccessDenied)
    );
    assert_handshake_error(server.expect_rejected().await);
}

#[tokio::test]
async fn missing_client_certificate_is_rejected() {
    let mut server = server().await;
    let config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedServerVerifier::new(
            server.identity.fingerprint,
        )))
        .with_no_client_auth();
    let mut config = config;
    config.alpn_protocols = vec![ALPN.to_vec()];
    let error = client_failure(server.addr, config).await;
    assert_eq!(
        error,
        rustls::Error::AlertReceived(AlertDescription::CertificateRequired)
    );
    assert_handshake_error(server.expect_rejected().await);
}

/// Presents a fixed certificate chain with a signing key that may not belong to it.
#[derive(Debug)]
struct FixedClientCert(Arc<CertifiedKey>);

impl ResolvesClientCert for FixedClientCert {
    fn resolve(
        &self,
        _root_hint_subjects: &[&[u8]],
        _sigschemes: &[SignatureScheme],
    ) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(&self.0))
    }

    fn has_certs(&self) -> bool {
        true
    }
}

fn config_with_resolver(
    expected: Fingerprint,
    chain: Vec<CertificateDer<'static>>,
    key: &Identity,
) -> ClientConfig {
    let signing_key = provider()
        .key_provider
        .load_private_key(key.private_key())
        .unwrap();
    let mut config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedServerVerifier::new(expected)))
        .with_client_cert_resolver(Arc::new(FixedClientCert(Arc::new(CertifiedKey::new(
            chain,
            signing_key,
        )))));
    config.alpn_protocols = vec![ALPN.to_vec()];
    config
}

#[tokio::test]
async fn trusted_certificate_without_its_private_key_is_rejected() {
    let mut server = server().await;
    let trusted = Identity::generate().unwrap();
    let impostor = Identity::generate().unwrap();
    server.trust.trust(trusted.fingerprint);
    // The trusted certificate, but CertificateVerify signed with another key.
    let config = config_with_resolver(
        server.identity.fingerprint,
        vec![trusted.cert.clone()],
        &impostor,
    );
    let error = client_failure(server.addr, config).await;
    assert_eq!(
        error,
        rustls::Error::AlertReceived(AlertDescription::DecryptError)
    );
    let message = assert_handshake_error(server.expect_rejected().await);
    assert!(message.contains("BadSignature"), "{message}");
}

#[tokio::test]
async fn client_chain_of_two_certificates_is_rejected() {
    let mut server = server().await;
    let trusted = Identity::generate().unwrap();
    let other = Identity::generate().unwrap();
    server.trust.trust(trusted.fingerprint);
    let config = config_with_resolver(
        server.identity.fingerprint,
        vec![trusted.cert.clone(), other.cert.clone()],
        &trusted,
    );
    let error = client_failure(server.addr, config).await;
    // rustls maps `CertificateError::Other` to the `certificate_unknown` alert.
    assert_eq!(
        error,
        rustls::Error::AlertReceived(AlertDescription::CertificateUnknown)
    );
    assert_handshake_error(server.expect_rejected().await);
}

#[tokio::test]
async fn client_rejects_a_server_with_the_wrong_fingerprint() {
    let mut server = server().await;
    let client = Identity::generate().unwrap();
    server.trust.trust(client.fingerprint);
    let wrong = Identity::generate().unwrap().fingerprint;
    let error = connect(server.addr, client_config(&client, wrong).unwrap())
        .await
        .unwrap_err();
    let inner = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<rustls::Error>());
    assert_eq!(
        inner,
        Some(&rustls::Error::InvalidCertificate(
            rustls::CertificateError::ApplicationVerificationFailure
        ))
    );
    // The client aborted before sending its certificate; the server saw an alert.
    let message = assert_handshake_error(server.expect_rejected().await);
    assert!(message.contains("AccessDenied"), "{message}");
}

#[tokio::test]
async fn client_rejects_a_server_that_cannot_prove_possession() {
    let identity = Identity::generate().unwrap();
    let signer = Identity::generate().unwrap();
    let client = Identity::generate().unwrap();
    let trust = Arc::new(TrustState::default());
    trust.trust(client.fingerprint);
    let acceptor = TlsAcceptor::from(Arc::new(
        spike_s1_tls::impostor_server_config(&identity, &signer, trust).unwrap(),
    ));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let _ = acceptor.accept(tcp).await;
    });
    // The pinned fingerprint matches the presented certificate; the signature does not.
    let error = connect(addr, client_config(&client, identity.fingerprint).unwrap())
        .await
        .unwrap_err();
    let inner = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<rustls::Error>());
    assert_eq!(
        inner,
        Some(&rustls::Error::InvalidCertificate(
            rustls::CertificateError::BadSignature
        ))
    );
}

#[tokio::test]
async fn tls12_client_is_rejected() {
    let mut server = server().await;
    let client = Identity::generate().unwrap();
    server.trust.trust(client.fingerprint);
    let mut config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS12])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedServerVerifier::new(
            server.identity.fingerprint,
        )))
        .with_client_auth_cert(vec![client.cert.clone()], client.private_key())
        .unwrap();
    config.alpn_protocols = vec![ALPN.to_vec()];
    let error = connect(server.addr, config).await.unwrap_err();
    let inner = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<rustls::Error>());
    assert_eq!(
        inner,
        Some(&rustls::Error::AlertReceived(
            AlertDescription::ProtocolVersion
        ))
    );
    assert_handshake_error(server.expect_rejected().await);
}

#[tokio::test]
async fn client_without_alpn_is_closed_after_the_handshake() {
    let mut server = server().await;
    let client = Identity::generate().unwrap();
    server.trust.trust(client.fingerprint);
    let mut config = client_config(&client, server.identity.fingerprint).unwrap();
    config.alpn_protocols.clear();
    // rustls completes this handshake; only the explicit check catches it.
    let _stream = connect(server.addr, config).await.unwrap();
    assert!(matches!(server.expect_rejected().await, AcceptError::Alpn));
}

#[tokio::test]
async fn other_alpn_is_rejected_in_the_handshake() {
    let mut server = server().await;
    let client = Identity::generate().unwrap();
    server.trust.trust(client.fingerprint);
    let mut config = client_config(&client, server.identity.fingerprint).unwrap();
    config.alpn_protocols = vec![b"openlink/2".to_vec()];
    let error = connect(server.addr, config).await.unwrap_err();
    let inner = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<rustls::Error>());
    assert_eq!(
        inner,
        Some(&rustls::Error::AlertReceived(
            AlertDescription::NoApplicationProtocol
        ))
    );
    assert_handshake_error(server.expect_rejected().await);
}

#[tokio::test]
async fn plaintext_m1_peer_is_rejected() {
    let mut server = server().await;
    let mut tcp = TcpStream::connect(server.addr).await.unwrap();
    let payload = br#"{"type":"hello","id":1,"body":{"protocol":1}}"#;
    let mut frame = (payload.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(payload);
    tcp.write_all(&frame).await.unwrap();
    let message = assert_handshake_error(server.expect_rejected().await);
    assert!(!message.is_empty());
    // Nothing readable comes back except a TLS alert record or the end of the stream.
    let mut buf = [0u8; 64];
    let n = timeout(STEP, tcp.read(&mut buf))
        .await
        .unwrap()
        .unwrap_or(0);
    assert!(
        n == 0 || buf[0] == 0x15,
        "server answered plaintext with {:?}",
        &buf[..n]
    );
}

#[tokio::test]
async fn every_connection_is_a_full_handshake() {
    let mut server = server().await;
    let client = Identity::generate().unwrap();
    server.trust.trust(client.fingerprint);
    // One config, so a resumption-capable client would reuse its session cache.
    let mut config = client_config(&client, server.identity.fingerprint).unwrap();
    config.enable_early_data = true;
    for _ in 0..3 {
        let mut stream = connect(server.addr, config.clone()).await.unwrap();
        let (_, _, mut server_stream) = server.expect_accepted().await;
        // Let any session ticket reach the client before the next connection.
        server_stream.write_all(b"x").await.unwrap();
        server_stream.flush().await.unwrap();
        let mut buf = [0u8; 1];
        stream.read_exact(&mut buf).await.unwrap();
        assert_eq!(
            stream.get_ref().1.handshake_kind(),
            Some(HandshakeKind::Full)
        );
        assert!(!stream.get_ref().1.is_early_data_accepted());
    }
}

#[tokio::test]
async fn enrollment_window_admits_exactly_one_unknown_client() {
    let mut server = server().await;
    let first = Identity::generate().unwrap();
    let second = Identity::generate().unwrap();
    server.trust.set_window(true);
    let _stream = connect(
        server.addr,
        client_config(&first, server.identity.fingerprint).unwrap(),
    )
    .await
    .unwrap();
    let (kind, fp, _) = server.expect_accepted().await;
    assert_eq!(kind, ConnKind::PairingOnly);
    server.trust.trust(fp);
    server.trust.set_window(false);

    let _stream = connect(
        server.addr,
        client_config(&first, server.identity.fingerprint).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(server.expect_accepted().await.0, ConnKind::Trusted);

    let error = client_failure(
        server.addr,
        client_config(&second, server.identity.fingerprint).unwrap(),
    )
    .await;
    assert_eq!(
        error,
        rustls::Error::AlertReceived(AlertDescription::AccessDenied)
    );
}

#[tokio::test]
async fn revocation_after_verification_is_caught_at_registration() {
    let identity = Identity::generate().unwrap();
    let trust = Arc::new(TrustState::default());
    let acceptor = TlsAcceptor::from(Arc::new(
        server_config(&identity, Arc::clone(&trust)).unwrap(),
    ));
    let client = Identity::generate().unwrap();
    trust.trust(client.fingerprint);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let config = client_config(&client, identity.fingerprint).unwrap();
    let client_task = tokio::spawn(async move { connect(addr, config).await.map(|_| ()) });
    let (tcp, _) = listener.accept().await.unwrap();
    // The verifier accepted the certificate during the handshake...
    let stream = handshake(&acceptor, tcp).await.unwrap();
    // ...and the device is revoked before the connection is registered.
    assert!(trust.revoke(client.fingerprint));
    assert!(matches!(
        register(&trust, &stream),
        Err(AcceptError::Revoked)
    ));
    client_task.await.unwrap().unwrap();
}

#[test]
fn fingerprint_hex_round_trip_and_constant_time_compare() {
    let a = Identity::generate().unwrap().fingerprint;
    let b = Identity::generate().unwrap().fingerprint;
    assert_eq!(Fingerprint::from_hex(&a.to_hex()), Some(a));
    assert!(a.ct_eq(&a) && !a.ct_eq(&b));
    assert_eq!(Fingerprint::from_hex("zz"), None);
    // Debug output is shortened (logging rules).
    assert_eq!(format!("{a:?}").chars().count(), 13);
}
