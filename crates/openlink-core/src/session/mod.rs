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
pub use run::{Control, UnpairHook, run_session, run_session_with_control};

use crate::protocol::{ErrorCode, GoodbyeReason, Hello, Message, MessageId};

/// Capacity of the command channel (the session's outbound request queue).
pub const COMMAND_CAPACITY: usize = 32;
/// Capacity of the informational event channel. Further events are dropped until it drains.
pub const EVENT_CAPACITY: usize = 32;
/// Maximum number of pings awaiting a pong; the oldest is forgotten first.
pub const MAX_OUTSTANDING_PINGS: usize = 4;

/// Requests to a running session. Processed in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionCommand {
    /// Send a `ping` now. Ignored before the session is established.
    Ping,
    /// Send `goodbye` (`shutdown`) and close.
    Close,
    /// Send `goodbye` with this reason and close (`replaced`, `unpaired`, `disconnected`).
    CloseWith(GoodbyeReason),
    /// Send a feature or `unpair` message. Ignored before the session is established, and
    /// dropped when the peer did not list the message's capability.
    Send(Message),
    /// Like `Send`, but dropped if `gate` closed while the command waited in the queue, so a
    /// permission revocation cancels feature messages that are already queued.
    SendGated(Message, Gate),
}

/// Cancels queued feature messages: a message sent with a gate is written only if the gate's
/// epoch is still the one it was created with.
#[derive(Debug, Clone)]
pub struct Gate {
    epoch: std::sync::Arc<std::sync::atomic::AtomicU64>,
    expected: u64,
}

impl Gate {
    /// A gate that stays open until `epoch` changes.
    pub fn new(epoch: &std::sync::Arc<std::sync::atomic::AtomicU64>) -> Self {
        Self {
            epoch: std::sync::Arc::clone(epoch),
            expected: epoch.load(std::sync::atomic::Ordering::SeqCst),
        }
    }

    /// Whether the epoch is unchanged.
    pub fn is_open(&self) -> bool {
        self.epoch.load(std::sync::atomic::Ordering::SeqCst) == self.expected
    }
}

impl PartialEq for Gate {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.epoch, &other.epoch) && self.expected == other.expected
    }
}

impl Eq for Gate {}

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
    /// A feature message (for a capability this side listed) or `unpair` arrived.
    Received(Message),
}

/// Why a session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseReason {
    /// Closed locally (command or cancellation); `goodbye` (`shutdown`) was sent.
    LocalShutdown,
    /// Closed locally with another `goodbye` reason (`replaced`, `unpaired`, `disconnected`).
    LocalGoodbye(GoodbyeReason),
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
    /// Transport error. Over TLS, `UnexpectedEof` means the peer closed TCP without
    /// `close_notify` between frames: possibly truncated by an attacker, so nothing that was in
    /// flight may be treated as complete.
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
    /// Becomes `true` when the peer sent `unpair`. A security-critical control signal: it is a
    /// `watch` value, so it is never dropped under event backpressure and is set before any
    /// later message (such as `goodbye`) is processed, hence before `Closed` is published.
    pub peer_unpaired: watch::Receiver<bool>,
    /// Number of `Received` events dropped because `events` was full. Owners that derive state
    /// from feature messages resynchronize when it changes.
    pub dropped_feature_events: watch::Receiver<u64>,
}

/// Spawns [`run_session`] on the current runtime with bounded channels.
pub fn spawn<S>(stream: S, config: SessionConfig) -> (SessionHandle, JoinHandle<CloseReason>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    spawn_with_hook(stream, config, None)
}

/// [`spawn`] with a hook that runs synchronously inside the session task when the peer sends
/// `unpair`, before any later frame is processed or the stream is closed.
pub fn spawn_with_hook<S>(
    stream: S,
    config: SessionConfig,
    on_unpair: Option<UnpairHook>,
) -> (SessionHandle, JoinHandle<CloseReason>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (command_tx, command_rx) = mpsc::channel(COMMAND_CAPACITY);
    let (event_tx, event_rx) = mpsc::channel(EVENT_CAPACITY);
    let (state_tx, state_rx) = watch::channel(SessionState::AwaitingHello);
    let (unpaired_tx, unpaired_rx) = watch::channel(false);
    let (dropped_tx, dropped_rx) = watch::channel(0u64);
    let cancel = CancellationToken::new();
    let task = tokio::spawn(run_session_with_control(
        stream,
        config,
        command_rx,
        event_tx,
        state_tx,
        Control {
            unpaired: unpaired_tx,
            dropped: dropped_tx,
            on_unpair,
        },
        cancel.clone(),
    ));
    let handle = SessionHandle {
        commands: command_tx,
        events: event_rx,
        state: state_rx,
        cancel,
        peer_unpaired: unpaired_rx,
        dropped_feature_events: dropped_rx,
    };
    (handle, task)
}
