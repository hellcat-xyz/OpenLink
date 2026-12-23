use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until, timeout, timeout_at};
use tokio_util::codec::Framed;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use super::state::{IdAllocator, PingTracker};
use super::{
    CloseReason, MAX_OUTSTANDING_PINGS, Role, SessionCommand, SessionConfig, SessionEvent,
};
use crate::protocol::{
    ConnState, Envelope, ErrorBody, ErrorCode, FrameCodec, FrameError, Goodbye, GoodbyeReason,
    Message, MessageId, decode, encode,
};

/// Runs one session to completion and returns why it ended.
///
/// `commands` may be closed at any time; the session then runs on its own. The last event sent is
/// always [`SessionEvent::Closed`] (unless the event receiver was dropped).
pub async fn run_session<S>(
    stream: S,
    config: SessionConfig,
    mut commands: mpsc::Receiver<SessionCommand>,
    events: mpsc::Sender<SessionEvent>,
    cancel: CancellationToken,
) -> CloseReason
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut session = Session {
        framed: Framed::new(stream, FrameCodec::new()),
        config,
        events,
        ids: IdAllocator::new(),
        pings: PingTracker::new(MAX_OUTSTANDING_PINGS),
        state: ConnState::AwaitingHello,
    };
    let reason = session.run(&mut commands, &cancel).await;
    debug!(?reason, "session closed");
    // Ignore a dropped receiver: nobody is listening any more.
    let _ = session
        .events
        .send(SessionEvent::Closed {
            reason: reason.clone(),
        })
        .await;
    reason
}

struct Session<S> {
    framed: Framed<S, FrameCodec>,
    config: SessionConfig,
    events: mpsc::Sender<SessionEvent>,
    ids: IdAllocator,
    pings: PingTracker,
    state: ConnState,
}

/// What the loop does after handling one inbound payload.
enum Flow {
    Continue,
    Established,
    Close(CloseReason),
}

async fn sleep_until_opt(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at).await,
        None => std::future::pending().await,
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
            tokio::select! {
                biased;
                () = cancel.cancelled() => {
                    return self.close(None, GoodbyeReason::Shutdown, CloseReason::LocalShutdown).await;
                }
                () = sleep_until(deadline) => {
                    return match self.state {
                        ConnState::AwaitingHello => {
                            self.close(None, GoodbyeReason::ProtocolError, CloseReason::HelloTimeout).await
                        }
                        ConnState::Established => {
                            self.close(None, GoodbyeReason::IdleTimeout, CloseReason::IdleTimeout).await
                        }
                    };
                }
                frame = self.framed.next() => {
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
                command = commands.recv(), if commands_open => match command {
                    None => commands_open = false,
                    Some(SessionCommand::Close) => {
                        return self.close(None, GoodbyeReason::Shutdown, CloseReason::LocalShutdown).await;
                    }
                    Some(SessionCommand::Ping) => {
                        if self.state == ConnState::Established {
                            if let Err(reason) = self.send_ping().await {
                                return reason;
                            }
                        } else {
                            debug!("ping requested before the session was established; ignored");
                        }
                    }
                },
                () = sleep_until_opt(next_ping) => {
                    if let Err(reason) = self.send_ping().await {
                        return reason;
                    }
                    next_ping = Some(Instant::now() + timing.ping_interval);
                }
            }
        }
    }

    async fn on_payload(&mut self, payload: &[u8]) -> Flow {
        let envelope = match decode(payload, self.state) {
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

        match (self.state, envelope.message) {
            (ConnState::AwaitingHello, Message::Hello(peer)) => {
                self.state = ConnState::Established;
                let _ = self.events.send(SessionEvent::Established { peer }).await;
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
                        if self
                            .events
                            .try_send(SessionEvent::PongReceived { rtt })
                            .is_err()
                        {
                            debug!("event channel full; pong event dropped");
                        }
                    }
                    None => debug!("pong for an unknown ping ignored"),
                }
                Flow::Continue
            }
            (ConnState::Established, Message::Error(ErrorBody { code, .. })) => {
                debug!(%code, "peer reported an error");
                let _ = self
                    .events
                    .send(SessionEvent::PeerError {
                        code,
                        reply_to: envelope.reply_to,
                    })
                    .await;
                Flow::Continue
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
