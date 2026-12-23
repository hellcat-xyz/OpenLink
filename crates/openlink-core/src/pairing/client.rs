//! The phone side of pairing (specification §8.2, §8.5), in Rust. Used by the integration tests
//! and `openlink-cli`; the Android app implements the same state machine in `:core`.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{Instant, timeout, timeout_at};
use tokio_util::codec::Framed;

use super::{QrPayload, format_sas, proof, sas};
use crate::identity::Identity;
use crate::protocol::{
    ConnState, Envelope, ErrorCode, FrameCodec, Goodbye, GoodbyeReason, Hello, Message, MessageId,
    PairRejectReason, decode, encode,
};
use crate::transport::tls::{ALPN_PAIRING, ConnectError, client_config, connect};

/// PC `hello` and `pair_challenge` limit on the phone (§8.4).
pub const PC_HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// Decision limit on the phone (§8.4): the PC's 120 s plus a margin.
pub const DECISION_TIMEOUT: Duration = Duration::from_secs(130);

/// Why pairing did not complete.
#[derive(Debug, thiserror::Error)]
pub enum PairError {
    /// No address in the code was reachable, or the handshake failed (window closed: the PC
    /// refuses unknown certificates with `access_denied`).
    #[error("connection failed: {0}")]
    Connect(#[from] ConnectError),
    /// The QR code lists no address.
    #[error("the code contains no address")]
    NoAddress,
    /// The PC rejected the proof or the window closed (`pairing_failed`).
    #[error("the PC rejected the pairing code")]
    PairingFailed,
    /// Another phone is pairing (`busy`).
    #[error("another device is pairing with this PC")]
    Busy,
    /// `pair_rejected`.
    #[error("pairing rejected: {0:?}")]
    Rejected(PairRejectReason),
    /// No answer in time.
    #[error("no answer from the PC")]
    Timeout,
    /// The PC violated the protocol or closed unexpectedly.
    #[error("protocol error")]
    Protocol,
}

/// Result of a successful pairing.
#[derive(Debug, Clone)]
pub struct Paired {
    /// The PC's hello.
    pub pc: Hello,
    /// The verification code that was shown.
    pub sas: String,
}

/// Connects to the first reachable address in `payload` with ALPN `openlink-pair/1`, pinning the
/// PC fingerprint from the code, and runs the exchange. `on_sas` receives the verification code
/// as soon as it is known.
pub async fn pair(
    payload: &QrPayload,
    identity: &Identity,
    hello: Hello,
    on_sas: impl FnOnce(&str),
) -> Result<Paired, PairError> {
    let config =
        client_config(identity, payload.pc, ALPN_PAIRING).map_err(|_| PairError::Protocol)?;
    let mut last = PairError::NoAddress;
    for addr in &payload.addresses {
        match connect(*addr, std::sync::Arc::clone(&config)).await {
            Ok(stream) => return exchange(stream, payload, identity, hello, on_sas).await,
            Err(error) => last = PairError::Connect(error),
        }
    }
    Err(last)
}

/// Runs the phone's pairing state machine on an established `openlink-pair/1` stream.
pub async fn exchange<S>(
    stream: S,
    payload: &QrPayload,
    identity: &Identity,
    hello: Hello,
    on_sas: impl FnOnce(&str),
) -> Result<Paired, PairError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut framed = Framed::new(stream, FrameCodec::new());
    let mut next = 1u32;
    let mut send =
        async |framed: &mut Framed<S, FrameCodec>, message: Message| -> Result<(), PairError> {
            let id = MessageId::new(next).ok_or(PairError::Protocol)?;
            next += 1;
            let envelope = Envelope {
                id,
                reply_to: None,
                message,
            };
            timeout(Duration::from_secs(10), framed.send(encode(&envelope)))
                .await
                .map_err(|_| PairError::Timeout)?
                .map_err(|_| PairError::Protocol)
        };
    let tag = proof(&payload.secret, &payload.pc, &identity.fingerprint());
    send(&mut framed, Message::Hello(hello)).await?;
    send(&mut framed, Message::PairRequest { proof: tag }).await?;

    // sent_request: the PC's hello, or error + goodbye.
    let deadline = Instant::now() + PC_HELLO_TIMEOUT;
    let pc = match recv(&mut framed, ConnState::AwaitingHello, deadline).await? {
        Message::Hello(pc) => pc,
        Message::Goodbye(_) => return Err(PairError::Protocol),
        _ => return Err(PairError::Protocol),
    };
    let nonce = match recv(&mut framed, ConnState::Established, deadline).await? {
        Message::PairChallenge { nonce } => nonce,
        Message::Error(error) if error.code == ErrorCode::Busy => return Err(PairError::Busy),
        Message::Error(_) => return Err(PairError::PairingFailed),
        _ => return Err(PairError::Protocol),
    };
    let code = format_sas(sas(&payload.pc, &identity.fingerprint(), &nonce));
    on_sas(&code);

    // awaiting_decision
    let deadline = Instant::now() + DECISION_TIMEOUT;
    let result = match recv(&mut framed, ConnState::Established, deadline).await? {
        Message::PairAccepted => Ok(Paired { pc, sas: code }),
        Message::PairRejected { reason } => Err(PairError::Rejected(reason)),
        _ => Err(PairError::Protocol),
    };
    // closing: goodbye, then close_notify; the PC closes too.
    let _ = timeout(Duration::from_secs(2), async {
        let _ = send(
            &mut framed,
            Message::Goodbye(Goodbye {
                reason: GoodbyeReason::Shutdown,
            }),
        )
        .await;
        let stream = framed.get_mut();
        let _ = stream.shutdown().await;
        let mut sink = [0u8; 256];
        while matches!(stream.read(&mut sink).await, Ok(n) if n > 0) {}
    })
    .await;
    result
}

async fn recv<S>(
    framed: &mut Framed<S, FrameCodec>,
    state: ConnState,
    deadline: Instant,
) -> Result<Message, PairError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    {
        let payload = match timeout_at(deadline, framed.next()).await {
            Err(_) => return Err(PairError::Timeout),
            Ok(Some(Ok(payload))) => payload,
            Ok(_) => return Err(PairError::Protocol),
        };
        let envelope = match decode(&payload, state) {
            Ok(envelope) => envelope,
            // Before the PC's hello, `error` is allowed on a pairing connection (§8.5).
            Err(_) if state == ConnState::AwaitingHello => {
                decode(&payload, ConnState::Established).map_err(|_| PairError::Protocol)?
            }
            Err(_) => return Err(PairError::Protocol),
        };
        match envelope.message {
            Message::Error(error) if state == ConnState::AwaitingHello => {
                Err(if error.code == ErrorCode::Busy {
                    PairError::Busy
                } else {
                    PairError::PairingFailed
                })
            }
            Message::Hello(_) | Message::Goodbye(_) | Message::Error(_) => Ok(envelope.message),
            _ if state == ConnState::AwaitingHello => Err(PairError::Protocol),
            other => Ok(other),
        }
    }
}
