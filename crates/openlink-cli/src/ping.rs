use std::io::Write;
use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context, bail};
use openlink_core::protocol::DeviceKind;
use openlink_core::session::{
    self, CloseReason, Role, SessionCommand, SessionConfig, SessionEvent,
};
use openlink_core::transport::loopback;
use tokio::sync::mpsc;
use tokio::time::timeout;

const ESTABLISH_TIMEOUT: Duration = Duration::from_secs(15);
const PONG_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) async fn run(addr: SocketAddr, count: u32) -> anyhow::Result<()> {
    let stream = loopback::connect(addr)
        .await
        .with_context(|| format!("could not connect to {addr}"))?;
    // `ping` plays the phone (client) role.
    let config = SessionConfig::new(Role::Client, crate::hello(DeviceKind::Phone)?);
    let (mut handle, task) = session::spawn(stream, config);

    let peer = timeout(ESTABLISH_TIMEOUT, async {
        loop {
            match next_event(&mut handle.events).await? {
                SessionEvent::Established { peer } => return Ok(peer),
                SessionEvent::Closed { reason } => {
                    bail!("session closed before it was established: {reason:?}")
                }
                _ => {}
            }
        }
    })
    .await
    .context("timed out waiting for the server's hello")??;

    let mut stdout = std::io::stdout().lock();
    writeln!(
        stdout,
        "connected to {addr} ({} {}, protocol 1)",
        peer.device_kind.as_str(),
        peer.platform.as_str()
    )?;
    for i in 1..=count {
        handle
            .commands
            .send(SessionCommand::Ping)
            .await
            .context("session ended unexpectedly")?;
        let rtt = timeout(PONG_TIMEOUT, async {
            loop {
                match next_event(&mut handle.events).await? {
                    SessionEvent::PongReceived { rtt } => return Ok(rtt),
                    SessionEvent::Closed { reason } => bail!("session closed: {reason:?}"),
                    SessionEvent::PeerError { code, .. } => bail!("server reported {code}"),
                    SessionEvent::Established { .. } => {}
                }
            }
        })
        .await
        .with_context(|| format!("no pong for ping {i} within {PONG_TIMEOUT:?}"))??;
        writeln!(stdout, "pong {i} rtt={:.3} ms", rtt.as_secs_f64() * 1000.0)?;
        stdout.flush()?;
    }

    handle
        .commands
        .send(SessionCommand::Close)
        .await
        .context("session ended unexpectedly")?;
    let reason = task.await.context("session task failed")?;
    if reason != CloseReason::LocalShutdown {
        bail!("session ended with {reason:?}");
    }
    writeln!(stdout, "closed")?;
    Ok(())
}

async fn next_event(events: &mut mpsc::Receiver<SessionEvent>) -> anyhow::Result<SessionEvent> {
    events
        .recv()
        .await
        .context("session ended without a close event")
}
