//! Spike S1: the separate pairing ALPN (`openlink-pair/1`) variant. The ClientHello's ALPN
//! decides which verifier runs, so a connection's kind is fixed before any certificate is read.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{AlertDescription, ClientConfig};
use spike_s1_tls::{
    AcceptError, ConnKind, Identity, IntentAcceptor, PAIRING_ALPN, TrustState, client_config,
};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

const STEP: Duration = Duration::from_secs(5);

struct Server {
    addr: SocketAddr,
    identity: Identity,
    trust: Arc<TrustState>,
    outcomes: mpsc::UnboundedReceiver<Result<ConnKind, String>>,
}

async fn server() -> Server {
    let identity = Identity::generate().unwrap();
    let trust = Arc::new(TrustState::default());
    let acceptor = IntentAcceptor::new(&identity, Arc::clone(&trust)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, outcomes) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (tcp, _) = listener.accept().await.unwrap();
            let outcome = match acceptor.accept(tcp).await {
                Ok((stream, kind)) => {
                    // Keep the stream open briefly so the client can read.
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        drop(stream);
                    });
                    Ok(kind)
                }
                Err(AcceptError::Handshake(e)) => Err(e.to_string()),
                Err(other) => Err(other.to_string()),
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
    async fn next(&mut self) -> Result<ConnKind, String> {
        timeout(STEP, self.outcomes.recv()).await.unwrap().unwrap()
    }
}

fn config(client: &Identity, server: &Server, alpn: &[u8]) -> ClientConfig {
    let mut config = client_config(client, server.identity.fingerprint).unwrap();
    config.alpn_protocols = vec![alpn.to_vec()];
    config
}

/// `Ok(())` if the connection stayed up for a read, else the rustls error the client saw.
async fn client(addr: SocketAddr, config: ClientConfig) -> Result<(), rustls::Error> {
    let tcp = TcpStream::connect(addr).await.unwrap();
    let name = ServerName::try_from("openlink").unwrap();
    let to_rustls = |e: std::io::Error| {
        e.get_ref()
            .and_then(|inner| inner.downcast_ref::<rustls::Error>())
            .cloned()
            .unwrap_or_else(|| panic!("not a rustls error: {e:?}"))
    };
    let mut stream = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(to_rustls)?;
    let mut buf = [0u8; 1];
    match timeout(Duration::from_millis(300), stream.read(&mut buf)).await {
        Err(_) => Ok(()),    // still open: accepted
        Ok(Ok(_)) => Ok(()), // closed by the server after acceptance
        Ok(Err(e)) => Err(to_rustls(e)),
    }
}

#[tokio::test]
async fn trusted_device_uses_the_normal_alpn_even_while_pairing() {
    let mut server = server().await;
    let phone = Identity::generate().unwrap();
    server.trust.trust(phone.fingerprint);
    server.trust.set_window(true);
    client(server.addr, config(&phone, &server, b"openlink/1"))
        .await
        .unwrap();
    assert_eq!(server.next().await, Ok(ConnKind::Trusted));
}

#[tokio::test]
async fn unknown_device_cannot_use_the_normal_alpn_while_the_window_is_open() {
    let mut server = server().await;
    let stranger = Identity::generate().unwrap();
    server.trust.set_window(true);
    let error = client(server.addr, config(&stranger, &server, b"openlink/1"))
        .await
        .unwrap_err();
    assert_eq!(
        error,
        rustls::Error::AlertReceived(AlertDescription::AccessDenied)
    );
    assert!(server.next().await.is_err());
}

#[tokio::test]
async fn pairing_alpn_admits_any_key_holder_only_while_the_window_is_open() {
    let mut server = server().await;
    let phone = Identity::generate().unwrap();
    server.trust.set_window(true);
    client(server.addr, config(&phone, &server, PAIRING_ALPN))
        .await
        .unwrap();
    assert_eq!(server.next().await, Ok(ConnKind::PairingOnly));

    server.trust.set_window(false);
    let error = client(server.addr, config(&phone, &server, PAIRING_ALPN))
        .await
        .unwrap_err();
    assert_eq!(
        error,
        rustls::Error::AlertReceived(AlertDescription::AccessDenied)
    );
    assert!(server.next().await.is_err());
}

#[tokio::test]
async fn already_trusted_device_can_pair_again_through_the_pairing_alpn() {
    // The interrupted-pairing case of specification §8.3: the PC trusts the phone, the phone does
    // not trust the PC. With a separate ALPN the phone states its intent; no trusted connection
    // ever carries pairing messages.
    let mut server = server().await;
    let phone = Identity::generate().unwrap();
    server.trust.trust(phone.fingerprint);
    server.trust.set_window(true);
    client(server.addr, config(&phone, &server, PAIRING_ALPN))
        .await
        .unwrap();
    assert_eq!(server.next().await, Ok(ConnKind::PairingOnly));
}

#[tokio::test]
async fn possession_is_still_required_on_the_pairing_alpn() {
    let mut server = server().await;
    server.trust.set_window(true);
    // A rustls client cannot easily present a mismatched key here; possession on this path uses
    // the same verify_tls13_signature as the normal verifier, covered in tls.rs. Check instead
    // that a client without a certificate is refused even while the window is open.
    let mut config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])
    .unwrap()
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(spike_s1_tls::PinnedServerVerifier::new(
        server.identity.fingerprint,
    )))
    .with_no_client_auth();
    config.alpn_protocols = vec![PAIRING_ALPN.to_vec()];
    let error = client(server.addr, config).await.unwrap_err();
    assert_eq!(
        error,
        rustls::Error::AlertReceived(AlertDescription::CertificateRequired)
    );
    assert!(server.next().await.is_err());
}
