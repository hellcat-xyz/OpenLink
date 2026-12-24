//! Pairing window and the PC side of pairing-only connections (specification §8).

use std::net::SocketAddr;
use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep_until, timeout, timeout_at};
use tokio_util::codec::Framed;

use super::state::{Decision, Shared};
use super::{CommandError, PairingFailure, PairingNotice, PairingSnapshot};
use crate::identity::Fingerprint;
use crate::pairing::{self, NONCE_LEN, PairingSecret, QrPayload};
use crate::protocol::{
    ConnState, Envelope, ErrorBody, ErrorCode, FrameCodec, Goodbye, GoodbyeReason, Hello, Message,
    MessageId, PairRejectReason, decode, encode,
};
use crate::trust::now_ms;

pub(super) struct Slot {
    /// Identifies this request in snapshots and in the user's decision.
    conn_id: u64,
    deadline: Instant,
    phone_name: String,
    platform: String,
    sas: String,
    deadline_ms: u64,
    decide: Option<oneshot::Sender<Decision>>,
}

pub(super) struct Window {
    secret: PairingSecret,
    qr: String,
    addresses: Vec<SocketAddr>,
    expires_at: Instant,
    expires_at_ms: u64,
    generation: u64,
    notice: Option<PairingNotice>,
    slot: Option<Slot>,
}

pub(super) enum Pairing {
    Closed,
    Open(Box<Window>),
    /// A terminal state shown until the user closes the pairing view.
    Final(PairingSnapshot),
}

impl Pairing {
    /// Whether the verifier admits unknown certificates on `openlink-pair/1` right now.
    pub fn accepts_connections(&self) -> bool {
        matches!(self, Self::Open(window) if Instant::now() < window.expires_at)
    }

    pub fn snapshot(&self) -> PairingSnapshot {
        match self {
            Self::Closed => PairingSnapshot::Closed,
            Self::Final(snapshot) => snapshot.clone(),
            Self::Open(window) => match &window.slot {
                Some(slot) => PairingSnapshot::AwaitingDecision {
                    request_id: slot.conn_id,
                    phone_name: slot.phone_name.clone(),
                    platform: slot.platform.clone(),
                    sas: slot.sas.clone(),
                    decision_deadline_ms: slot.deadline_ms,
                },
                None => PairingSnapshot::Open {
                    qr_payload: window.qr.clone(),
                    addresses: window.addresses.clone(),
                    expires_at_ms: window.expires_at_ms,
                    notice: window.notice,
                },
            },
        }
    }

    fn take_decider(&mut self) -> Option<oneshot::Sender<Decision>> {
        match self {
            Self::Open(window) => window.slot.as_mut().and_then(|s| s.decide.take()),
            _ => None,
        }
    }

    /// The decider of exactly `request_id`, if that request is still waiting and not expired.
    fn take_decider_for(&mut self, request_id: u64) -> Option<oneshot::Sender<Decision>> {
        match self {
            Self::Open(window) => {
                let now = Instant::now();
                if now >= window.expires_at {
                    return None;
                }
                let slot = window.slot.as_mut()?;
                if slot.conn_id != request_id || now >= slot.deadline {
                    return None;
                }
                slot.decide.take()
            }
            _ => None,
        }
    }

    /// A request was accepted and its trust write is in flight.
    fn persisting(&self) -> bool {
        matches!(self, Self::Open(window) if window.slot.as_ref().is_some_and(|s| s.decide.is_none()))
    }
}

/// Outcome of a pairing connection, reported back to the window.
enum Outcome {
    Accepted { device_id: String, name: String },
    Rejected,
    TimedOut,
    PhoneLeft,
    WindowClosed,
    TrustFailed,
}

enum SlotError {
    Invalid,
    Busy,
    Closed,
}

struct Ticket {
    nonce: [u8; NONCE_LEN],
    deadline: Instant,
    decision: oneshot::Receiver<Decision>,
}

impl Shared {
    fn new_window(&self, generation: u64) -> Result<Window, CommandError> {
        let secret =
            PairingSecret::generate().map_err(|_| CommandError::Pairing("no randomness".into()))?;
        let port = match self.lock().listener {
            Some(super::ListenerStatus::Listening { port, .. }) => port,
            _ => {
                return Err(CommandError::Pairing(
                    "this PC is not accepting connections".into(),
                ));
            }
        };
        self.refresh_addresses();
        let addresses: Vec<SocketAddr> = self
            .lock()
            .addresses
            .iter()
            .take(pairing::MAX_QR_ADDRESSES)
            .map(|ip| SocketAddr::from((*ip, port)))
            .collect();
        let payload = QrPayload {
            pc: self.fingerprint,
            secret,
            addresses: addresses.clone(),
            name: self.device_name.clone(),
        };
        let qr = payload.encode().to_string();
        let lifetime = self.timing.pairing_window;
        Ok(Window {
            secret: payload.secret,
            qr,
            addresses,
            expires_at: Instant::now() + lifetime,
            expires_at_ms: now_ms() + u64::try_from(lifetime.as_millis()).unwrap_or(u64::MAX),
            generation,
            notice: None,
            slot: None,
        })
    }

    /// Opens a window with a fresh secret, replacing any current one.
    pub fn open_pairing(self: &Arc<Self>) -> Result<(), CommandError> {
        let generation = self.next_id();
        let window = self.new_window(generation)?;
        let expires_at = window.expires_at;
        let previous = {
            let mut state = self.lock();
            let decider = state.pairing.take_decider();
            state.pairing = Pairing::Open(Box::new(window));
            decider
        };
        if let Some(decider) = previous {
            let _ = decider.send(Decision::WindowClosed);
        }
        self.publish();
        let this = Arc::clone(self);
        tokio::spawn(async move {
            tokio::select! {
                () = sleep_until(expires_at) => this.expire(generation),
                () = this.cancel.cancelled() => {}
            }
        });
        Ok(())
    }

    fn expire(&self, generation: u64) {
        let decider = {
            let mut state = self.lock();
            let current = matches!(&state.pairing, Pairing::Open(w) if w.generation == generation);
            // An accepted request whose trust write is in flight completes; its outcome
            // (success or failure) replaces the window.
            if !current || state.pairing.persisting() {
                return;
            }
            let decider = state.pairing.take_decider();
            state.pairing = Pairing::Final(PairingSnapshot::Expired);
            decider
        };
        if let Some(decider) = decider {
            let _ = decider.send(Decision::WindowClosed);
        }
        self.publish();
    }

    /// Closes the window or dismisses a final state. The secret is dropped (and wiped).
    pub fn close_pairing(&self) {
        let decider = {
            let mut state = self.lock();
            let decider = state.pairing.take_decider();
            state.pairing = Pairing::Closed;
            decider
        };
        if let Some(decider) = decider {
            let _ = decider.send(Decision::WindowClosed);
        }
        self.publish();
    }

    /// Delivers the user's decision for exactly `request_id`. A stale, replaced, expired or
    /// cancelled request fails with [`CommandError::NoPairingRequest`].
    pub fn decide(&self, request_id: u64, decision: Decision) -> Result<(), CommandError> {
        let decider = self.lock().pairing.take_decider_for(request_id);
        let decider = decider.ok_or(CommandError::NoPairingRequest)?;
        decider
            .send(decision)
            .map_err(|_| CommandError::NoPairingRequest)
    }

    /// Verifies the proof against the current secret and takes the single slot (§8.2).
    fn take_slot(
        &self,
        conn_id: u64,
        phone: &Fingerprint,
        proof: &[u8; 32],
        hello: &Hello,
    ) -> Result<Ticket, SlotError> {
        let result = {
            let mut state = self.lock();
            let Pairing::Open(window) = &mut state.pairing else {
                return Err(SlotError::Closed);
            };
            if Instant::now() >= window.expires_at {
                return Err(SlotError::Closed);
            }
            if !pairing::verify_proof(&window.secret, &self.fingerprint, phone, proof) {
                window.notice = Some(PairingNotice::InvalidAttempt);
                Err(SlotError::Invalid)
            } else if window.slot.is_some() {
                Err(SlotError::Busy)
            } else {
                let nonce = pairing::nonce().map_err(|_| SlotError::Closed)?;
                let (tx, rx) = oneshot::channel();
                let decision_ms =
                    u64::try_from(self.timing.pairing_decision.as_millis()).unwrap_or(u64::MAX);
                let deadline = Instant::now() + self.timing.pairing_decision;
                window.slot = Some(Slot {
                    conn_id,
                    deadline,
                    phone_name: hello.device_name.to_string(),
                    platform: hello.platform.to_string(),
                    sas: pairing::format_sas(pairing::sas(&self.fingerprint, phone, &nonce)),
                    deadline_ms: now_ms() + decision_ms,
                    decide: Some(tx),
                });
                Ok(Ticket {
                    nonce,
                    deadline,
                    decision: rx,
                })
            }
        };
        self.publish();
        result
    }

    /// Frees the slot and moves the window according to the outcome.
    fn finish_slot(self: &Arc<Self>, conn_id: u64, outcome: Outcome) {
        let rotate = {
            let mut state = self.lock();
            let Pairing::Open(window) = &mut state.pairing else {
                drop(state);
                self.publish();
                return;
            };
            if window.slot.as_ref().map(|s| s.conn_id) != Some(conn_id) {
                return;
            }
            window.slot = None;
            match outcome {
                Outcome::Accepted { device_id, name } => {
                    state.pairing = Pairing::Final(PairingSnapshot::Succeeded { device_id, name });
                    None
                }
                Outcome::TrustFailed => {
                    state.pairing = Pairing::Final(PairingSnapshot::Failed {
                        reason: PairingFailure::TrustNotSaved,
                    });
                    None
                }
                Outcome::PhoneLeft => {
                    window.notice = Some(PairingNotice::PhoneLeft);
                    None
                }
                Outcome::Rejected => Some(PairingNotice::Rejected),
                Outcome::TimedOut => Some(PairingNotice::TimedOut),
                Outcome::WindowClosed => None,
            }
        };
        match rotate {
            // After a rejection the old code stops working (§8.3).
            Some(notice) => {
                if self.open_pairing().is_ok()
                    && let Pairing::Open(window) = &mut self.lock().pairing
                {
                    window.notice = Some(notice);
                }
                self.publish();
            }
            None => self.publish(),
        }
    }
}

/// Frames on one pairing connection, with this side's message ids.
struct Wire<S> {
    framed: Framed<S, FrameCodec>,
    next_id: u32,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Wire<S> {
    async fn send(
        &mut self,
        message: Message,
        reply_to: Option<MessageId>,
        shared: &Shared,
    ) -> bool {
        let Some(id) = MessageId::new(self.next_id) else {
            return false;
        };
        self.next_id += 1;
        let envelope = Envelope {
            id,
            reply_to,
            message,
        };
        let write = shared.timing.session.write_timeout;
        matches!(
            timeout(write, self.framed.send(encode(&envelope))).await,
            Ok(Ok(()))
        )
    }

    /// Next decoded message before `deadline`; `None` on timeout, close or a fatal error.
    async fn recv(
        &mut self,
        state: ConnState,
        deadline: Instant,
    ) -> Result<Envelope, Option<(ErrorCode, Option<MessageId>)>> {
        match timeout_at(deadline, self.framed.next()).await {
            Ok(Some(Ok(payload))) => {
                decode(&payload, state).map_err(|e| Some((e.code, e.reply_to)))
            }
            Ok(Some(Err(error))) => Err(error.peer_code().map(|code| (code, None))),
            Ok(None) | Err(_) => Err(None),
        }
    }

    /// Optional error, `goodbye`, `close_notify`, then wait for the peer within the grace period.
    async fn close(
        mut self,
        error: Option<(ErrorCode, Option<MessageId>)>,
        reason: GoodbyeReason,
        shared: &Shared,
    ) {
        let grace = shared.timing.session.close_grace;
        let _ = timeout(grace, async {
            if let Some((code, reply_to)) = error {
                self.send(
                    Message::Error(ErrorBody {
                        code,
                        message: None,
                    }),
                    reply_to,
                    shared,
                )
                .await;
            }
            self.send(Message::Goodbye(Goodbye { reason }), None, shared)
                .await;
            let stream = self.framed.get_mut();
            let _ = stream.shutdown().await;
            let mut sink = [0u8; 512];
            while matches!(stream.read(&mut sink).await, Ok(n) if n > 0) {}
        })
        .await;
    }
}

/// Serves one pairing-only connection. The PC sends nothing until the proof verified (§8.2).
pub(super) async fn serve<S>(shared: Arc<Shared>, stream: S, phone: Fingerprint)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let conn_id = shared.next_id();
    let mut wire = Wire {
        framed: Framed::new(stream, FrameCodec::new()),
        next_id: 1,
    };
    let deadline = Instant::now() + shared.timing.pairing_request;

    // awaiting_hello
    let hello = match wire.recv(ConnState::AwaitingHello, deadline).await {
        Ok(Envelope {
            message: Message::Hello(hello),
            ..
        }) => hello,
        Ok(Envelope {
            message: Message::Goodbye(_),
            ..
        })
        | Err(None) => return,
        Ok(envelope) => {
            return wire
                .close(
                    Some((ErrorCode::InvalidState, Some(envelope.id))),
                    GoodbyeReason::ProtocolError,
                    &shared,
                )
                .await;
        }
        Err(Some((code, reply_to))) => {
            let reason = if code == ErrorCode::UnsupportedVersion {
                GoodbyeReason::UnsupportedVersion
            } else {
                GoodbyeReason::ProtocolError
            };
            return wire.close(Some((code, reply_to)), reason, &shared).await;
        }
    };

    // awaiting_request
    let proof = match wire.recv(ConnState::Established, deadline).await {
        Ok(Envelope {
            message: Message::PairRequest { proof },
            ..
        }) => proof,
        Ok(Envelope {
            message: Message::Goodbye(_),
            ..
        })
        | Err(None) => return,
        Ok(envelope) => {
            return wire
                .close(
                    Some((ErrorCode::InvalidState, Some(envelope.id))),
                    GoodbyeReason::ProtocolError,
                    &shared,
                )
                .await;
        }
        Err(Some(error)) => {
            return wire
                .close(Some(error), GoodbyeReason::ProtocolError, &shared)
                .await;
        }
    };
    let ticket = match shared.take_slot(conn_id, &phone, &proof, &hello) {
        Ok(ticket) => ticket,
        Err(SlotError::Busy) => {
            return wire
                .close(
                    Some((ErrorCode::Busy, None)),
                    GoodbyeReason::ProtocolError,
                    &shared,
                )
                .await;
        }
        Err(SlotError::Invalid | SlotError::Closed) => {
            shared.publish();
            return wire
                .close(
                    Some((ErrorCode::PairingFailed, None)),
                    GoodbyeReason::ProtocolError,
                    &shared,
                )
                .await;
        }
    };

    if !wire
        .send(Message::Hello(shared.pairing_hello.clone()), None, &shared)
        .await
        || !wire
            .send(
                Message::PairChallenge {
                    nonce: ticket.nonce,
                },
                None,
                &shared,
            )
            .await
    {
        shared.finish_slot(conn_id, Outcome::PhoneLeft);
        return;
    }

    // awaiting_decision: only error or goodbye may arrive from the phone.
    // The same instant the snapshot's deadline was computed from.
    let decision_deadline = ticket.deadline;
    let mut decision = ticket.decision;
    let decided = loop {
        tokio::select! {
            result = &mut decision => break result.unwrap_or(Decision::WindowClosed),
            () = sleep_until(decision_deadline) => {
                wire.send(Message::PairRejected { reason: PairRejectReason::Timeout }, None, &shared).await;
                shared.finish_slot(conn_id, Outcome::TimedOut);
                return wire.close(None, GoodbyeReason::Shutdown, &shared).await;
            }
            () = shared.cancel.cancelled() => break Decision::WindowClosed,
            frame = wire.framed.next() => match frame {
                Some(Ok(payload)) => match decode(&payload, ConnState::Established) {
                    Ok(Envelope { message: Message::Error(_), .. }) => continue,
                    Ok(Envelope { message: Message::Goodbye(_), .. }) => {
                        shared.finish_slot(conn_id, Outcome::PhoneLeft);
                        return wire.close(None, GoodbyeReason::Shutdown, &shared).await;
                    }
                    Ok(envelope) => {
                        shared.finish_slot(conn_id, Outcome::PhoneLeft);
                        return wire.close(Some((ErrorCode::InvalidState, Some(envelope.id))), GoodbyeReason::ProtocolError, &shared).await;
                    }
                    Err(error) => {
                        shared.finish_slot(conn_id, Outcome::PhoneLeft);
                        return wire.close(Some((error.code, error.reply_to)), GoodbyeReason::ProtocolError, &shared).await;
                    }
                },
                _ => {
                    shared.finish_slot(conn_id, Outcome::PhoneLeft);
                    return;
                }
            },
        }
    };

    let (reply, outcome) = match decided {
        Decision::Accept => match shared.add_trusted(phone, &hello).await {
            // Trust is written before pair_accepted, so a phone never trusts a PC that has
            // not stored it (§8.3).
            Ok(()) => (
                Message::PairAccepted,
                Outcome::Accepted {
                    device_id: phone.device_id(),
                    name: hello.device_name.to_string(),
                },
            ),
            Err(error) => {
                tracing::warn!(%error, "pairing accepted but trust could not be stored");
                (
                    Message::PairRejected {
                        reason: PairRejectReason::Internal,
                    },
                    Outcome::TrustFailed,
                )
            }
        },
        Decision::Reject => (
            Message::PairRejected {
                reason: PairRejectReason::UserRejected,
            },
            Outcome::Rejected,
        ),
        Decision::WindowClosed => (
            Message::PairRejected {
                reason: PairRejectReason::WindowClosed,
            },
            Outcome::WindowClosed,
        ),
    };
    wire.send(reply, None, &shared).await;
    shared.finish_slot(conn_id, outcome);
    wire.close(None, GoodbyeReason::Shutdown, &shared).await;
}
