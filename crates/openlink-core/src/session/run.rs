use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep_until, timeout, timeout_at};
use tokio_util::codec::Framed;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use super::state::{IdAllocator, PingTracker};
use super::{
    CloseReason, MAX_OUTSTANDING_PINGS, Role, SessionCommand, SessionConfig, SessionEvent,
    SessionState,
};
use crate::protocol::{
    ConnState, Envelope, ErrorBody, ErrorCode, FrameCodec, FrameError, Goodbye, GoodbyeReason,
    Message, MessageId, decode, encode,
};

/// Runs one session to completion and returns why it ended.
///
/// `commands` may be closed at any time; the session then runs on its own. Lifecycle changes are
/// published on `state`, ending with [`SessionState::Closed`] after the stream was released.
/// Informational events go to `events` and are dropped when it is full. Neither channel can make
/// the session wait, and both may have no receiver.
pub async fn run_session<S>(
    stream: S,
    config: SessionConfig,
    commands: mpsc::Receiver<SessionCommand>,
    events: mpsc::Sender<SessionEvent>,
    state: watch::Sender<SessionState>,
    cancel: CancellationToken,
) -> CloseReason
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (unpaired, _) = watch::channel(false);
    let (dropped, _) = watch::channel(0);
    run_session_with_control(
        stream,
        config,
        commands,
        events,
        state,
        Control {
            unpaired,
            dropped,
            on_unpair: None,
        },
        cancel,
    )
    .await
}

/// Called inside the session task when the peer sends `unpair`. It must not block.
pub type UnpairHook = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Control outputs of a session that must never be lost under event backpressure.
pub struct Control {
    /// Set to `true` when the peer sends `unpair`.
    pub unpaired: watch::Sender<bool>,
    /// Counts feature messages dropped because the event channel was full.
    pub dropped: watch::Sender<u64>,
    /// Runs inside the session task on `unpair`, before the next frame is read.
    pub on_unpair: Option<UnpairHook>,
}

/// [`run_session`] that also reports a received `unpair` on `control.unpaired` and through
/// `control.on_unpair`. Both happen in the session task before the next frame is read, so an
/// owner that sees `Closed` also sees the flag, and the peer cannot observe the close before the
/// hook ran.
pub async fn run_session_with_control<S>(
    stream: S,
    config: SessionConfig,
    mut commands: mpsc::Receiver<SessionCommand>,
    events: mpsc::Sender<SessionEvent>,
    state: watch::Sender<SessionState>,
    control: Control,
    cancel: CancellationToken,
) -> CloseReason
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    state.send_replace(SessionState::AwaitingHello);
    let mut session = Session {
        framed: Framed::new(stream, FrameCodec::new()),
        config,
        events,
        state,
        unpaired: control.unpaired,
        dropped: control.dropped,
        on_unpair: control.on_unpair,
        dropped_events: 0,
        ids: IdAllocator::new(),
        pings: PingTracker::new(MAX_OUTSTANDING_PINGS),
        conn: ConnState::AwaitingHello,
    };
    let reason = session.run(&mut commands, &cancel).await;
    debug!(
        ?reason,
        dropped_events = session.dropped_events,
        "session closed"
    );
    let Session { framed, state, .. } = session;
    // Release the stream before reporting the terminal state.
    drop(framed);
    state.send_replace(SessionState::Closed {
        reason: reason.clone(),
    });
    reason
}

struct Session<S> {
    framed: Framed<S, FrameCodec>,
    config: SessionConfig,
    events: mpsc::Sender<SessionEvent>,
    state: watch::Sender<SessionState>,
    unpaired: watch::Sender<bool>,
    dropped: watch::Sender<u64>,
    on_unpair: Option<UnpairHook>,
    dropped_events: u64,
    ids: IdAllocator,
    pings: PingTracker,
    conn: ConnState,
}

/// What the loop does after handling one inbound payload.
enum Flow {
    Continue,
    Established,
    Close(CloseReason),
}

/// Work that competes fairly inside the session loop.
enum Input {
    Frame(Option<Result<bytes::BytesMut, FrameError>>),
    Command(Option<SessionCommand>),
}

async fn sleep_until_opt(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The next inbound frame or command. Unbiased, so a steady stream of one cannot starve the other.
async fn next_input<S>(
    framed: &mut Framed<S, FrameCodec>,
    commands: &mut mpsc::Receiver<SessionCommand>,
    commands_open: bool,
) -> Input
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    tokio::select! {
        frame = framed.next() => Input::Frame(frame),
        command = commands.recv(), if commands_open => Input::Command(command),
    }
}

impl<S> Session<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    async fn run(
        &mut self,
        commands: &mut mpsc::Receiver<SessionCommand>,
        cancel: &CancellationToken,
    ) -> CloseReason {
        let timing = self.config.timing;
        let hello = Message::Hello(self.config.local_hello.clone());
        if let Err(reason) = self.send(hello, None).await {
            return reason;
        }
        // Deadlines move only when a complete frame arrives (specification §3).
        let mut deadline = Instant::now() + timing.hello_timeout;
        let mut next_ping: Option<Instant> = None;
        let mut commands_open = true;

        loop {
            // Cancellation first, then the timers. Timers re-arm into the future after firing,
            // so they cannot starve frames or commands; frames and commands share `next_input`.
            let input = tokio::select! {
                biased;
                () = cancel.cancelled() => {
                    return self.close(None, GoodbyeReason::Shutdown, CloseReason::LocalShutdown).await;
                }
                () = sleep_until(deadline) => {
                    return match self.conn {
                        ConnState::AwaitingHello => {
                            self.close(None, GoodbyeReason::ProtocolError, CloseReason::HelloTimeout).await
                        }
                        ConnState::Established => {
                            self.close(None, GoodbyeReason::IdleTimeout, CloseReason::IdleTimeout).await
                        }
                    };
                }
                () = sleep_until_opt(next_ping) => {
                    if let Err(reason) = self.send_ping().await {
                        return reason;
                    }
                    next_ping = Some(Instant::now() + timing.ping_interval);
                    continue;
                }
                input = next_input(&mut self.framed, commands, commands_open) => input,
            };
            match input {
                Input::Frame(frame) => {
                    let payload = match frame {
                        None => return CloseReason::PeerClosed,
                        Some(Err(error)) => return self.on_frame_error(error).await,
                        Some(Ok(payload)) => payload,
                    };
                    let now = Instant::now();
                    deadline = now + timing.idle_timeout;
                    match self.on_payload(&payload).await {
                        Flow::Continue => {}
                        Flow::Established => {
                            if self.config.role == Role::Client {
                                next_ping = Some(now + timing.ping_interval);
                            }
                        }
                        Flow::Close(reason) => return reason,
                    }
                }
                Input::Command(None) => commands_open = false,
                Input::Command(Some(SessionCommand::Close)) => {
                    return self
                        .close(None, GoodbyeReason::Shutdown, CloseReason::LocalShutdown)
                        .await;
                }
                Input::Command(Some(SessionCommand::CloseWith(reason))) => {
                    let local = if reason == GoodbyeReason::Shutdown {
                        CloseReason::LocalShutdown
                    } else {
                        CloseReason::LocalGoodbye(reason)
                    };
                    return self.close(None, reason, local).await;
                }
                Input::Command(Some(SessionCommand::Send(message))) => {
                    if let Some(reason) = self.send_feature(message).await {
                        return reason;
                    }
                }
                Input::Command(Some(SessionCommand::SendGated(message, gate))) => {
                    if !gate.is_open() {
                        debug!(
                            r#type = message.type_name(),
                            "queued message cancelled by its gate"
                        );
                    } else if let Some(reason) = self.send_feature(message).await {
                        return reason;
                    }
                }
                Input::Command(Some(SessionCommand::Ping)) => {
                    if self.conn == ConnState::Established {
                        if let Err(reason) = self.send_ping().await {
                            return reason;
                        }
                    } else {
                        debug!("ping requested before the session was established; ignored");
                    }
                }
            }
        }
    }

    /// Queues an informational event without waiting; drops it when the channel is full.
    fn notify(&mut self, event: SessionEvent) {
        match self.events.try_send(event) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(event)) => {
                self.dropped_events += 1;
                if matches!(event, SessionEvent::Received(_)) {
                    self.dropped.send_modify(|n| *n += 1);
                }
                debug!(
                    dropped = self.dropped_events,
                    "event channel full; event dropped"
                );
            }
            // Nobody is listening.
            Err(mpsc::error::TrySendError::Closed(_)) => {}
        }
    }

    async fn on_payload(&mut self, payload: &[u8]) -> Flow {
        let envelope = match decode(payload, self.conn) {
            Ok(envelope) => envelope,
            Err(error) if error.fatal => {
                warn!(code = %error.code, detail = error.detail, "fatal protocol error from peer");
                let (goodbye, reason) = if error.code == ErrorCode::UnsupportedVersion {
                    (
                        GoodbyeReason::UnsupportedVersion,
                        CloseReason::UnsupportedVersion,
                    )
                } else {
                    (
                        GoodbyeReason::ProtocolError,
                        CloseReason::ProtocolError(error.code),
                    )
                };
                return Flow::Close(
                    self.close(Some((error.code, error.reply_to)), goodbye, reason)
                        .await,
                );
            }
            Err(error) => {
                debug!(code = %error.code, detail = error.detail, "non-fatal protocol error from peer");
                let report = Message::Error(ErrorBody {
                    code: error.code,
                    message: None,
                });
                return match self.send(report, error.reply_to).await {
                    Ok(_) => Flow::Continue,
                    Err(reason) => Flow::Close(reason),
                };
            }
        };

        match (self.conn, envelope.message) {
            (ConnState::AwaitingHello, Message::Hello(peer)) => {
                self.conn = ConnState::Established;
                self.state.send_replace(SessionState::Established { peer });
                Flow::Established
            }
            (_, Message::Goodbye(Goodbye { reason })) => {
                // Close without sending anything further; a clean FIN is best effort.
                let grace = self.config.timing.close_grace;
                let _ = timeout(grace, self.framed.get_mut().shutdown()).await;
                Flow::Close(CloseReason::PeerGoodbye(reason))
            }
            (ConnState::Established, Message::Ping) => {
                match self.send(Message::Pong, Some(envelope.id)).await {
                    Ok(_) => Flow::Continue,
                    Err(reason) => Flow::Close(reason),
                }
            }
            (ConnState::Established, Message::Pong) => {
                let sent_at = envelope.reply_to.and_then(|id| self.pings.answered(id));
                match sent_at {
                    Some(sent_at) => {
                        let rtt = Instant::now().saturating_duration_since(sent_at);
                        self.notify(SessionEvent::PongReceived { rtt });
                    }
                    None => debug!("pong for an unknown ping ignored"),
                }
                Flow::Continue
            }
            (ConnState::Established, Message::Error(ErrorBody { code, .. })) => {
                debug!(%code, "peer reported an error");
                self.notify(SessionEvent::PeerError {
                    code,
                    reply_to: envelope.reply_to,
                });
                Flow::Continue
            }
            // Pairing messages travel only on pairing connections (`openlink-pair/1`), never in
            // a session (specification §8.5).
            (ConnState::Established, message) if message.is_pairing() => Flow::Close(
                self.close(
                    Some((ErrorCode::InvalidState, Some(envelope.id))),
                    GoodbyeReason::ProtocolError,
                    CloseReason::ProtocolError(ErrorCode::InvalidState),
                )
                .await,
            ),
            (ConnState::Established, Message::Unpair) => {
                self.unpaired.send_replace(true);
                if let Some(hook) = &self.on_unpair {
                    hook();
                }
                self.notify(SessionEvent::Received(Message::Unpair));
                Flow::Continue
            }
            (ConnState::Established, message) if message.capability().is_some() => {
                // Feature messages are allowed only for capabilities this side listed (§5 step 5).
                let listed = message
                    .capability()
                    .is_some_and(|cap| self.config.local_hello.capabilities.contains(cap));
                if listed {
                    self.notify(SessionEvent::Received(message));
                    return Flow::Continue;
                }
                let report = Message::Error(ErrorBody {
                    code: ErrorCode::UnsupportedMessage,
                    message: None,
                });
                match self.send(report, Some(envelope.id)).await {
                    Ok(_) => Flow::Continue,
                    Err(reason) => Flow::Close(reason),
                }
            }
            // `decode` already rejects every other combination; treat a mismatch as a state error.
            _ => Flow::Close(
                self.close(
                    Some((ErrorCode::InvalidState, Some(envelope.id))),
                    GoodbyeReason::ProtocolError,
                    CloseReason::ProtocolError(ErrorCode::InvalidState),
                )
                .await,
            ),
        }
    }

    async fn on_frame_error(&mut self, error: FrameError) -> CloseReason {
        match error {
            FrameError::Truncated => CloseReason::Truncated,
            FrameError::Io(error) => CloseReason::Io(error.kind()),
            other => {
                let code = other.peer_code().unwrap_or(ErrorCode::Internal);
                warn!(%code, "framing error from peer");
                self.close(
                    Some((code, None)),
                    GoodbyeReason::ProtocolError,
                    CloseReason::ProtocolError(code),
                )
                .await
            }
        }
    }

    async fn send_ping(&mut self) -> Result<(), CloseReason> {
        let id = self.send(Message::Ping, None).await?;
        self.pings.sent(id, Instant::now());
        Ok(())
    }

    /// Sends a feature or `unpair` message requested by the owner. Returns a close reason if the
    /// write failed.
    async fn send_feature(&mut self, message: Message) -> Option<CloseReason> {
        let allowed = {
            let state = self.state.borrow();
            let SessionState::Established { peer } = &*state else {
                debug!("feature message requested before the session was established; dropped");
                return None;
            };
            match message.capability() {
                Some(cap) => peer.capabilities.contains(cap),
                None => matches!(message, Message::Unpair),
            }
        };
        if !allowed {
            debug!(
                r#type = message.type_name(),
                "peer does not accept this message; dropped"
            );
            return None;
        }
        self.send(message, None).await.err()
    }

    /// Writes one message within the write timeout and returns its id.
    async fn send(
        &mut self,
        message: Message,
        reply_to: Option<MessageId>,
    ) -> Result<MessageId, CloseReason> {
        let write_timeout = self.config.timing.write_timeout;
        match timeout(write_timeout, self.write(message, reply_to)).await {
            Ok(result) => result,
            Err(_) => Err(CloseReason::WriteTimeout),
        }
    }

    async fn write(
        &mut self,
        message: Message,
        reply_to: Option<MessageId>,
    ) -> Result<MessageId, CloseReason> {
        let id = self.ids.allocate().ok_or(CloseReason::IdsExhausted)?;
        let envelope = Envelope {
            id,
            reply_to,
            message,
        };
        self.framed
            .send(encode(&envelope))
            .await
            .map_err(|error| match error {
                FrameError::Io(error) => CloseReason::Io(error.kind()),
                _ => CloseReason::ProtocolError(ErrorCode::Internal),
            })?;
        Ok(id)
    }

    /// Optionally reports an error, sends `goodbye`, half-closes and waits for the peer to close,
    /// all within the close grace period (specification §5 step 6). Returns `reason`.
    async fn close(
        &mut self,
        error: Option<(ErrorCode, Option<MessageId>)>,
        goodbye: GoodbyeReason,
        reason: CloseReason,
    ) -> CloseReason {
        let deadline = Instant::now() + self.config.timing.close_grace;
        let result = timeout_at(deadline, async {
            if let Some((code, reply_to)) = error {
                let report = Message::Error(ErrorBody {
                    code,
                    message: None,
                });
                self.write(report, reply_to).await?;
            }
            self.write(Message::Goodbye(Goodbye { reason: goodbye }), None)
                .await?;
            let stream = self.framed.get_mut();
            stream
                .shutdown()
                .await
                .map_err(|e| CloseReason::Io(e.kind()))?;
            // Discard anything the peer still sends until it closes.
            let mut sink = [0u8; 1024];
            while stream
                .read(&mut sink)
                .await
                .map_err(|e| CloseReason::Io(e.kind()))?
                > 0
            {}
            Ok::<(), CloseReason>(())
        })
        .await;
        if let Ok(Err(error)) = result {
            debug!(?error, "error while closing");
        }
        reason
    }
}
