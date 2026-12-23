//! One connection's lifecycle: hello exchange, ping/pong, idle timeout and graceful close
//! (specification §5, §6).
//!
//! [`run_session`] drives a single connection inside one task with one `select!` loop, so all
//! per-connection state is owned by that task and needs no locks. It is generic over the byte
//! stream: tests use `tokio::io::duplex`, M1 uses loopback TCP and M2 passes a TLS stream.
//!
//! The session reports two kinds of output, and neither can stall it:
//!
//! - **Lifecycle state** ([`SessionState`]) is published on a `watch` channel. Publishing never
//!   waits, and the latest state is always available, so a consumer that stops reading cannot
//!   miss `Established` or the terminal `Closed`, and cannot delay networking, timeouts,
//!   cancellation or socket cleanup.
//! - **Informational events** ([`SessionEvent`]) go to a bounded `mpsc` channel with `try_send`.
//!   They are dropped, with a debug log entry, when the consumer falls behind.

mod config;
mod run;
mod state;

use std::io;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub use config::{Role, SessionConfig, Timing};
pub use run::run_session;

use crate::protocol::{ErrorCode, GoodbyeReason, Hello, MessageId};

/// Capacity of the command channel (the session's outbound request queue).
pub const COMMAND_CAPACITY: usize = 32;
/// Capacity of the informational event channel. Further events are dropped until it drains.
pub const EVENT_CAPACITY: usize = 32;
/// Maximum number of pings awaiting a pong; the oldest is forgotten first.
pub const MAX_OUTSTANDING_PINGS: usize = 4;

/// Requests to a running session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCommand {
    /// Send a `ping` now. Ignored before the session is established.
    Ping,
    /// Send `goodbye` (`shutdown`) and close.
    Close,
}

/// Lifecycle state of a session, published on a `watch` channel. It only moves forward:
/// `AwaitingHello`, then optionally `Established`, then `Closed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    /// Our hello is sent or being sent; the peer's hello has not arrived.
    AwaitingHello,
    /// Both hellos were exchanged.
    Established {
        /// The peer's hello.
        peer: Hello,
    },
    /// The session ended and its stream was released. Terminal.
    Closed {
        /// Why it ended. Same value as the one [`run_session`] returns.
        reason: CloseReason,
    },
}

/// Informational notifications from a running session. Disposable: dropped when the event
/// channel is full. Lifecycle changes are reported through [`SessionState`] instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// A `pong` answered one of our pings.
    PongReceived {
        /// Measured round-trip time.
        rtt: Duration,
    },
    /// The peer reported a non-fatal error.
    PeerError {
        /// Reported code.
        code: ErrorCode,
        /// Our message the error refers to.
        reply_to: Option<MessageId>,
    },
}

/// Why a session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseReason {
    /// Closed locally (command or cancellation); `goodbye` (`shutdown`) was sent.
    LocalShutdown,
    /// The peer sent `goodbye`.
    PeerGoodbye(GoodbyeReason),
    /// The peer closed the stream between frames without `goodbye`.
    PeerClosed,
    /// The peer's `hello` did not arrive in time.
    HelloTimeout,
    /// No complete frame arrived within the idle timeout.
    IdleTimeout,
    /// The peer violated the protocol; we reported `code` and closed.
    ProtocolError(ErrorCode),
    /// The peer speaks another major version.
    UnsupportedVersion,
    /// A frame write did not complete in time.
    WriteTimeout,
    /// The stream ended inside a frame.
    Truncated,
    /// Transport error.
    Io(io::ErrorKind),
    /// All 2^32-1 message ids were used.
    IdsExhausted,
}

/// Handles for a session started with [`spawn`].
#[derive(Debug)]
pub struct SessionHandle {
    /// Send commands to the session.
    pub commands: mpsc::Sender<SessionCommand>,
    /// Informational events. Ends when the session has ended.
    pub events: mpsc::Receiver<SessionEvent>,
    /// Lifecycle state. Ends with [`SessionState::Closed`]; if the task is aborted instead, the
    /// sender is dropped and `changed()` returns an error.
    pub state: watch::Receiver<SessionState>,
    /// Cancelling closes the session gracefully.
    pub cancel: CancellationToken,
}

/// Spawns [`run_session`] on the current runtime with bounded channels.
pub fn spawn<S>(stream: S, config: SessionConfig) -> (SessionHandle, JoinHandle<CloseReason>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (command_tx, command_rx) = mpsc::channel(COMMAND_CAPACITY);
    let (event_tx, event_rx) = mpsc::channel(EVENT_CAPACITY);
    let (state_tx, state_rx) = watch::channel(SessionState::AwaitingHello);
    let cancel = CancellationToken::new();
    let task = tokio::spawn(run_session(
        stream,
        config,
        command_rx,
        event_tx,
        state_tx,
        cancel.clone(),
    ));
    let handle = SessionHandle {
        commands: command_tx,
        events: event_rx,
        state: state_rx,
        cancel,
    };
    (handle, task)
}
