//! Spike S1 test server: rustls TLS 1.3 with mutual SPKI pinning, running the existing M1
//! session (`openlink_core::session::run_session`) over the TLS stream.
//!
//! Prints one line on stdout:
//! `listening <addr> fingerprint <hex> open <addr> impostor <addr> intent <addr>`
//!
//! - **main**: trusted fingerprints run a session. With `--enroll`, the first unknown client is
//!   accepted as pairing-only, its fingerprint becomes trusted, and the connection is closed with
//!   `close_notify`. Every other unknown client gets `access_denied`.
//! - **open**: a pairing window that never closes. Every client that proves possession of its key
//!   is accepted as pairing-only and closed with `close_notify`; nothing is trusted. Used to test
//!   which Keystore key configurations can sign `CertificateVerify`.
//! - **impostor**: presents the main certificate but signs with another key. Clients must fail.
//! - **intent**: the separate-ALPN pairing variant with its window always open and no trusted
//!   devices: `openlink-pair/1` is accepted as pairing-only, `openlink/1` gets `access_denied`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use openlink_core::protocol::{BoundedString, Capabilities, DeviceKind, Hello};
use openlink_core::session::{Role, SessionConfig, SessionState, run_session};
use spike_s1_tls::{
    ConnKind, Fingerprint, Identity, IntentAcceptor, ServerStream, TrustState, accept,
    impostor_server_config, server_config,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

#[derive(Parser)]
struct Args {
    /// Address to listen on. Non-loopback addresses trigger the Windows Firewall prompt.
    #[arg(long, default_value = "127.0.0.1:0")]
    bind: SocketAddr,
    /// Open the main enrollment window for one unknown client.
    #[arg(long)]
    enroll: bool,
    /// Trust this client fingerprint (64 hex digits). Repeatable.
    #[arg(long)]
    trust: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
enum Port {
    Main,
    Open,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let identity = Identity::generate()?;
    let trust = Arc::new(TrustState::default());
    for hex in &args.trust {
        trust.trust(Fingerprint::from_hex(hex).context("--trust needs 64 hex digits")?);
    }
    trust.set_window(args.enroll);
    let open_trust = Arc::new(TrustState::default());
    open_trust.set_window(true);

    let main_acceptor = TlsAcceptor::from(Arc::new(server_config(&identity, Arc::clone(&trust))?));
    let open_acceptor =
        TlsAcceptor::from(Arc::new(server_config(&identity, Arc::clone(&open_trust))?));
    let signer = Identity::generate()?;
    let impostor_acceptor = TlsAcceptor::from(Arc::new(impostor_server_config(
        &identity,
        &signer,
        Arc::clone(&open_trust),
    )?));

    let main = TcpListener::bind(args.bind).await?;
    let open = TcpListener::bind(SocketAddr::new(args.bind.ip(), 0)).await?;
    let impostor = TcpListener::bind(SocketAddr::new(args.bind.ip(), 0)).await?;
    let intent = TcpListener::bind(SocketAddr::new(args.bind.ip(), 0)).await?;
    let intent_trust = Arc::new(TrustState::default());
    intent_trust.set_window(true);
    let intent_acceptor = IntentAcceptor::new(&identity, intent_trust)?;
    println!(
        "listening {} fingerprint {} open {} impostor {} intent {}",
        main.local_addr()?,
        identity.fingerprint.to_hex(),
        open.local_addr()?,
        impostor.local_addr()?,
        intent.local_addr()?
    );
    tokio::spawn(async move {
        while let Ok((tcp, peer)) = intent.accept().await {
            match intent_acceptor.accept(tcp).await {
                Ok((stream, kind)) => {
                    info!(%peer, ?kind, alpn = ?stream.get_ref().1.alpn_protocol().map(String::from_utf8_lossy), "intent connection accepted");
                    let end = close_with_notify(stream).await;
                    info!(%peer, end, "intent connection closed");
                }
                Err(error) => warn!(%peer, %error, "intent connection rejected"),
            }
        }
    });

    let cancel = CancellationToken::new();
    let shutdown = cancel.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        shutdown.cancel();
    });
    tokio::spawn(async move {
        while let Ok((tcp, peer)) = impostor.accept().await {
            match impostor_acceptor.accept(tcp).await {
                Ok(_) => {
                    warn!(%peer, "impostor handshake SUCCEEDED: the client did not check CertificateVerify")
                }
                Err(error) => info!(%peer, %error, "impostor handshake failed as expected"),
            }
        }
    });
    tokio::spawn(serve(
        open,
        open_acceptor,
        open_trust,
        Port::Open,
        cancel.clone(),
    ));
    serve(main, main_acceptor, trust, Port::Main, cancel).await;
    info!("stopped");
    Ok(())
}

async fn serve(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    trust: Arc<TrustState>,
    port: Port,
    cancel: CancellationToken,
) {
    loop {
        let (tcp, peer) = tokio::select! {
            () = cancel.cancelled() => return,
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(error) => { warn!(%error, "accept failed"); continue; }
            },
        };
        let acceptor = acceptor.clone();
        let trust = Arc::clone(&trust);
        let cancel = cancel.child_token();
        tokio::spawn(async move {
            let (stream, fp, kind) = match accept(&acceptor, &trust, tcp).await {
                Ok(accepted) => accepted,
                Err(error) => {
                    warn!(?port, %peer, %error, "connection rejected");
                    return;
                }
            };
            let tls = stream.get_ref().1;
            info!(?port, %peer, fingerprint = ?fp, ?kind, version = ?tls.protocol_version(),
                  suite = ?tls.negotiated_cipher_suite().map(|s| s.suite()),
                  group = ?tls.negotiated_key_exchange_group().map(|g| g.name()),
                  handshake = ?tls.handshake_kind(), "tls established");
            match kind {
                ConnKind::PairingOnly => {
                    if let Port::Main = port {
                        trust.trust(fp);
                        trust.set_window(false);
                        info!(%peer, fingerprint = %fp.to_hex(), "enrolled; window closed");
                    }
                    let end = close_with_notify(stream).await;
                    info!(?port, %peer, end, "pairing-only connection closed");
                }
                ConnKind::Trusted => run_trusted(stream, peer, cancel).await,
            }
        });
    }
}

/// Stand-in for `pair_accepted`: send `close_notify`, then report how the peer ended.
async fn close_with_notify(mut stream: ServerStream) -> &'static str {
    let _ = stream.shutdown().await;
    let mut sink = [0u8; 256];
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match stream.read(&mut sink).await {
                Ok(0) => return "peer sent close_notify",
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return "peer closed TCP without close_notify";
                }
                Err(_) => return "read error",
            }
        }
    })
    .await
    .unwrap_or("peer did not close within 2 s")
}

async fn run_trusted(stream: ServerStream, peer: SocketAddr, cancel: CancellationToken) {
    let hello = match local_hello() {
        Ok(hello) => hello,
        Err(error) => return warn!(%error, "bad hello"),
    };
    let (_commands, command_rx) = mpsc::channel(1);
    let (event_tx, _events) = mpsc::channel(32);
    let (state_tx, mut state_rx) = watch::channel(SessionState::AwaitingHello);
    let watcher = tokio::spawn(async move {
        while state_rx.changed().await.is_ok() {
            let state = state_rx.borrow_and_update().clone();
            if let SessionState::Established { peer: hello } = state {
                info!(%peer, name = hello.device_name.as_str(),
                      platform = hello.platform.as_str(), "session established");
            }
        }
    });
    let config = SessionConfig::new(Role::Server, hello);
    let reason = run_session(stream, config, command_rx, event_tx, state_tx, cancel).await;
    let _ = watcher.await;
    // PeerClosed means the phone sent close_notify; Io(UnexpectedEof) means it did not.
    info!(%peer, ?reason, "session closed");
}

fn local_hello() -> anyhow::Result<Hello> {
    Ok(Hello {
        app_version: BoundedString::new("0.1.0-s1")?,
        device_name: BoundedString::new("openlink-s1")?,
        device_kind: DeviceKind::Desktop,
        platform: BoundedString::new("windows")?,
        capabilities: Capabilities::default(),
    })
}
