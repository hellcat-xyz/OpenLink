use std::io::Write;
use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context, bail};
use openlink_core::protocol::DeviceKind;
use openlink_core::session::{
    self, CloseReason, Role, SessionCommand, SessionConfig, SessionEvent, SessionHandle,
    SessionState,
};
use openlink_core::transport::loopback;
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

    let state = timeout(
        ESTABLISH_TIMEOUT,
        handle
            .state
            .wait_for(|state| !matches!(state, SessionState::AwaitingHello)),
    )
    .await
    .context("timed out waiting for the server's hello")?
    .context("session task ended unexpectedly")?
    .clone();
    let peer = match state {
        SessionState::Established { peer } => peer,
        SessionState::Closed { reason } => {
            bail!("session closed before it was established: {reason:?}")
        }
        SessionState::AwaitingHello => bail!("session is still awaiting hello"),
    };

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
        let rtt = timeout(PONG_TIMEOUT, next_rtt(&mut handle))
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

/// Waits for the next pong event, failing if the session reports an error or closes.
async fn next_rtt(handle: &mut SessionHandle) -> anyhow::Result<Duration> {
    tokio::select! {
        event = handle.events.recv() => match event {
            Some(SessionEvent::PongReceived { rtt }) => Ok(rtt),
            Some(SessionEvent::PeerError { code, .. }) => bail!("server reported {code}"),
            Some(SessionEvent::Received(message)) => bail!("unexpected {}", message.type_name()),
            None => bail!("session ended"),
        },
        closed = handle.state.wait_for(|state| matches!(state, SessionState::Closed { .. })) => {
            let state = closed.map(|state| state.clone()).ok();
            bail!("session closed: {state:?}")
        }
    }
}
