//! Plaintext TCP restricted to loopback addresses. Development and tests only.
//!
//! The server enforces the connection limits of specification §6.3: at most 8 connections that
//! have not completed the hello exchange and at most 16 connections in total.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::protocol::Hello;
use crate::session::{
    CloseReason, EVENT_CAPACITY, SessionConfig, SessionEvent, SessionState, run_session,
};

/// Connections that have not completed the hello exchange.
pub const MAX_PENDING_CONNECTIONS: usize = 8;
/// All connections, pending or established.
pub const MAX_CONNECTIONS: usize = 16;
/// TCP connect timeout for [`connect`].
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Upper bound for [`serve`] to finish after cancellation.
pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// Transport setup failed.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    /// The address is not a loopback address; plaintext is never used on a network.
    #[error(
        "{0} is not a loopback address; the plaintext development transport only allows 127.0.0.0/8 and ::1"
    )]
    NotLoopback(SocketAddr),
    /// The connection attempt did not complete within [`CONNECT_TIMEOUT`].
    #[error("connecting to {0} timed out")]
    ConnectTimeout(SocketAddr),
    /// Socket error.
    #[error(transparent)]
    Io(#[from] io::Error),
}

fn require_loopback(addr: SocketAddr) -> Result<(), TransportError> {
    if addr.ip().is_loopback() {
        Ok(())
    } else {
        Err(TransportError::NotLoopback(addr))
    }
}

/// A TCP listener bound to a loopback address.
#[derive(Debug)]
pub struct LoopbackListener {
    inner: TcpListener,
}

impl LoopbackListener {
    /// Binds `addr`, refusing any non-loopback address before touching the network.
    pub async fn bind(addr: SocketAddr) -> Result<Self, TransportError> {
        require_loopback(addr)?;
        Ok(Self {
            inner: TcpListener::bind(addr).await?,
        })
    }

    /// The bound address (useful with port 0).
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        Ok(self.inner.local_addr()?)
    }
}

/// Connects to a loopback address, refusing any other address before touching the network.
pub async fn connect(addr: SocketAddr) -> Result<TcpStream, TransportError> {
    require_loopback(addr)?;
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
        .await
        .map_err(|_| TransportError::ConnectTimeout(addr))??;
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// An event from one of the server's sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerEvent {
    /// The peer's address.
    pub peer: SocketAddr,
    /// What happened.
    pub kind: ServerEventKind,
}

/// What happened in one of the server's sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerEventKind {
    /// The hello exchange completed.
    Established {
        /// The peer's hello.
        peer: Hello,
    },
    /// An informational session event.
    Session(SessionEvent),
    /// The session ended and its socket was closed.
    Closed {
        /// Why it ended.
        reason: CloseReason,
    },
}

/// Accepts connections until `cancel` fires, then closes every session gracefully and returns
/// within [`SHUTDOWN_TIMEOUT`].
///
/// `events` receives a copy of every session event. It is informational: when the channel is
/// full, events are dropped instead of slowing sessions down. Connection limits are driven by
/// each session's lifecycle state, which is never dropped.
pub async fn serve(
    listener: LoopbackListener,
    config: SessionConfig,
    events: mpsc::Sender<ServerEvent>,
    cancel: CancellationToken,
) {
    let pending = Arc::new(Semaphore::new(MAX_PENDING_CONNECTIONS));
    let total = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut sessions = JoinSet::new();
    let mut last_reject_log: Option<Instant> = None;

    loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            // Reap finished sessions so the set does not grow.
            Some(_) = sessions.join_next(), if !sessions.is_empty() => {}
            accepted = listener.inner.accept() => {
                let (stream, peer) = match accepted {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        warn!(%error, "accept failed");
                        continue;
                    }
                };
                let permits = Arc::clone(&total)
                    .try_acquire_owned()
                    .ok()
                    .zip(Arc::clone(&pending).try_acquire_owned().ok());
                let Some((total_permit, pending_permit)) = permits else {
                    drop(stream);
                    let now = Instant::now();
                    if last_reject_log.is_none_or(|at| now.duration_since(at) >= Duration::from_secs(1)) {
                        warn!(%peer, "connection limit reached; connection closed");
                        last_reject_log = Some(now);
                    }
                    continue;
                };
                if let Err(error) = stream.set_nodelay(true) {
                    debug!(%error, "set_nodelay failed");
                }
                debug!(%peer, "connection accepted");
                sessions.spawn(handle_connection(
                    stream,
                    peer,
                    config.clone(),
                    events.clone(),
                    cancel.child_token(),
                    total_permit,
                    pending_permit,
                ));
            }
        }
    }

    drop(listener);
    info!(sessions = sessions.len(), "shutting down");
    // Sessions observe the cancelled parent token and close within their grace period.
    if tokio::time::timeout(SHUTDOWN_TIMEOUT, async {
        while sessions.join_next().await.is_some() {}
    })
    .await
    .is_err()
    {
        warn!("sessions did not close in time; aborting them");
        sessions.abort_all();
    }
}

async fn handle_connection(
    stream: TcpStream,
    peer: SocketAddr,
    config: SessionConfig,
    events: mpsc::Sender<ServerEvent>,
    cancel: CancellationToken,
    _total_permit: OwnedSemaphorePermit,
    pending_permit: OwnedSemaphorePermit,
) -> CloseReason {
    let (event_tx, mut event_rx) = mpsc::channel(EVENT_CAPACITY);
    let (state_tx, mut state_rx) = watch::channel(SessionState::AwaitingHello);
    // The server never sends commands; a closed command channel is fine for the session.
    let (_command_tx, command_rx) = mpsc::channel(1);
    let session = run_session(stream, config, command_rx, event_tx, state_tx, cancel);
    tokio::pin!(session);
    let mut pending_permit = Some(pending_permit);

    let forward = |kind: ServerEventKind| {
        if events.try_send(ServerEvent { peer, kind }).is_err() {
            debug!("server event channel full; event dropped");
        }
    };

    let reason = loop {
        tokio::select! {
            reason = &mut session => break reason,
            Some(event) = event_rx.recv() => forward(ServerEventKind::Session(event)),
            Ok(()) = state_rx.changed() => {
                let established = match &*state_rx.borrow_and_update() {
                    SessionState::Established { peer } => Some(peer.clone()),
                    _ => None,
                };
                if let Some(hello) = established {
                    pending_permit.take();
                    forward(ServerEventKind::Established { peer: hello });
                }
            }
        }
    };
    while let Ok(event) = event_rx.try_recv() {
        forward(ServerEventKind::Session(event));
    }
    forward(ServerEventKind::Closed {
        reason: reason.clone(),
    });
    reason
}
