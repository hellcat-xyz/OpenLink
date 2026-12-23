use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};

use anyhow::Context;
use openlink_core::protocol::DeviceKind;
use openlink_core::session::{Role, SessionConfig, SessionEvent};
use openlink_core::transport::loopback::{self, LoopbackListener, ServerEvent, ServerEventKind};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::info;

pub(crate) async fn run(port: u16) -> anyhow::Result<()> {
    let listener = LoopbackListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .await
        .context("could not start the development server")?;
    let addr = listener.local_addr()?;
    {
        let mut stdout = std::io::stdout().lock();
        writeln!(stdout, "listening {addr}")?;
        stdout.flush()?;
    }

    let config = SessionConfig::new(Role::Server, crate::hello(DeviceKind::Desktop)?);
    let (event_tx, mut event_rx) = mpsc::channel(64);
    let cancel = CancellationToken::new();

    let server = tokio::spawn(loopback::serve(listener, config, event_tx, cancel.clone()));
    let logger = tokio::spawn(async move {
        while let Some(ServerEvent { peer, kind }) = event_rx.recv().await {
            match kind {
                ServerEventKind::Established { peer: hello } => info!(
                    %peer,
                    device_kind = hello.device_kind.as_str(),
                    platform = hello.platform.as_str(),
                    "session established"
                ),
                ServerEventKind::Session(SessionEvent::PongReceived { rtt }) => {
                    info!(%peer, ?rtt, "pong")
                }
                ServerEventKind::Session(SessionEvent::PeerError { code, .. }) => {
                    info!(%peer, %code, "peer reported error")
                }
                ServerEventKind::Session(SessionEvent::Received(message)) => {
                    info!(%peer, r#type = message.type_name(), "message")
                }
                ServerEventKind::Closed { reason } => info!(%peer, ?reason, "session closed"),
            }
        }
    });

    tokio::signal::ctrl_c()
        .await
        .context("could not listen for Ctrl+C")?;
    info!("Ctrl+C received; shutting down");
    cancel.cancel();
    server.await.context("server task failed")?;
    // The logger ends once the server dropped every event sender.
    logger.await.context("logger task failed")?;
    info!("stopped");
    Ok(())
}
