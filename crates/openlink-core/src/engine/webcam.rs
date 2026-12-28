//! Webcam admission primitive. Not wired into the production listener or control
//! session yet. The engine must serialize calls with its trust/session registry lock.
use std::time::{Duration, Instant};

use subtle::ConstantTimeEq;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::sync::CancellationToken;

use crate::identity::Fingerprint;
use crate::protocol::Key16;

/// Separate webcam ALPN; intentionally not advertised by the production listener yet.
pub const ALPN: &[u8] = b"openlink-webcam/1";
/// Fixed-length webcam connection header.
pub const HEADER_LEN: usize = 36;
/// Maximum time from request to claim, including phone-side consent.
pub const CONSENT_TIMEOUT: Duration = Duration::from_secs(60);
/// Maximum time to read the complete header after TLS authentication.
pub const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
const MAGIC: &[u8; 4] = b"OLW1";

/// Claim sent on the webcam connection after mutual TLS authentication.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Claim {
    /// Random request identifier.
    pub stream: Key16,
    /// Random single-use token; never log it.
    pub token: Key16,
}

impl Claim {
    /// Encode a fixed-size, big-endian connection preface.
    pub fn encode(self) -> [u8; HEADER_LEN] {
        let mut bytes = [0; HEADER_LEN];
        bytes[..4].copy_from_slice(MAGIC);
        bytes[4..20].copy_from_slice(&self.stream.0);
        bytes[20..].copy_from_slice(&self.token.0);
        bytes
    }

    /// Reject other stream kinds and malformed lengths.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != HEADER_LEN || &bytes[..4] != MAGIC {
            return None;
        }
        Some(Self {
            stream: Key16(bytes[4..20].try_into().ok()?),
            token: Key16(bytes[20..].try_into().ok()?),
        })
    }
}

/// Read a complete claim under one deadline; cancellation wins over ready bytes.
/// The caller must supply an already authenticated, webcam-ALPN connection.
pub async fn read_claim(
    input: &mut (impl AsyncRead + Unpin),
    cancel: &CancellationToken,
) -> Option<Claim> {
    let mut bytes = [0; HEADER_LEN];
    tokio::select! {
        biased;
        () = cancel.cancelled() => None,
        result = tokio::time::timeout(HEADER_TIMEOUT, input.read_exact(&mut bytes)) => {
            result.ok()?.ok()?;
            Claim::decode(&bytes)
        }
    }
}

/// Identity of the registered authenticated control connection, not wire fields.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    /// Fingerprint from mutual TLS.
    pub peer: Fingerprint,
    /// Locally allocated control-session generation; never reused.
    pub generation: u64,
}

/// Current authorization, obtained under the engine registry lock, never from a claim.
pub struct Access {
    /// Registered control-session identity.
    pub owner: Owner,
    /// True only if both parties support and authorize webcam use.
    pub permitted: bool,
    /// Lifetime of this exact registered control connection.
    pub control: CancellationToken,
}

struct Pending {
    owner: Owner,
    claim: Claim,
    deadline: Instant,
    approved: bool,
    claimed: bool,
    cancel: CancellationToken,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Exclusive admission gate for one camera stream, serialized with current authorization.
#[derive(Default)]
pub struct Gate {
    pending: Option<Pending>,
}

/// The active camera lease. Dropping it or ending the control connection cancels capture.
pub struct Lease {
    cancel: CancellationToken,
}

impl Lease {
    /// Cancellation signal; readers must prioritize it over queued frames.
    pub fn cancellation(&self) -> CancellationToken {
        self.cancel.clone()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Gate {
    fn reap(&mut self, now: Instant) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.cancel.is_cancelled() || (!p.claimed && now >= p.deadline))
        {
            self.pending = None;
        }
    }

    /// Create a fresh request if no active request or lease exists.
    /// Permission alone does not authorize capture.
    pub fn request(&mut self, access: &Access, now: Instant) -> Option<Claim> {
        self.reap(now);
        if !access.permitted || access.control.is_cancelled() || self.pending.is_some() {
            return None;
        }
        let claim = Claim {
            stream: Key16::random()?,
            token: Key16::random()?,
        };
        self.pending = Some(Pending {
            owner: access.owner,
            claim,
            deadline: now.checked_add(CONSENT_TIMEOUT)?,
            approved: false,
            claimed: false,
            cancel: access.control.child_token(),
        });
        Some(claim)
    }

    /// Record an explicit phone-side approval on the original authenticated
    /// control connection. This must never be invoked on virtual camera activation.
    pub fn approve(&mut self, access: &Access, stream: Key16, now: Instant) -> bool {
        self.reap(now);
        let Some(p) = self.pending.as_mut() else {
            return false;
        };
        if !access.permitted
            || access.control.is_cancelled()
            || p.owner != access.owner
            || p.claim.stream != stream
            || p.approved
            || p.claimed
        {
            return false;
        }
        p.approved = true;
        true
    }

    /// Claim once, only after approval, on a data connection whose authenticated
    /// identity matches the current control session. Call under the registry lock.
    pub fn claim(
        &mut self,
        access: &Access,
        authenticated_peer: Fingerprint,
        claim: Claim,
        now: Instant,
    ) -> Option<Lease> {
        self.reap(now);
        let p = self.pending.as_mut()?;
        if !access.permitted
            || access.control.is_cancelled()
            || p.owner != access.owner
            || authenticated_peer != p.owner.peer
            || p.claim.stream != claim.stream
            || !bool::from(p.claim.token.0.ct_eq(&claim.token.0))
            || !p.approved
            || p.claimed
            || p.cancel.is_cancelled()
        {
            return None;
        }
        p.claimed = true;
        Some(Lease {
            cancel: p.cancel.clone(),
        })
    }

    /// End the matching request or active stream on stop, denial, or revocation.
    /// A stale stop from an old session cannot affect a newer request.
    pub fn stop(&mut self, owner: Owner, stream: Key16) -> bool {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.owner == owner && p.claim.stream == stream)
        {
            self.pending = None;
            true
        } else {
            false
        }
    }

    /// Revoke all webcam access for this registered control connection.
    pub fn revoke(&mut self, owner: Owner) {
        if self.pending.as_ref().is_some_and(|p| p.owner == owner) {
            self.pending = None;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    fn access(generation: u64, permitted: bool) -> Access {
        Access {
            owner: Owner {
                peer: Fingerprint([7; 32]),
                generation,
            },
            permitted,
            control: CancellationToken::new(),
        }
    }

    #[test]
    fn header_is_distinct_from_screen_and_exact_length() {
        let claim = Claim {
            stream: Key16(core::array::from_fn(|i| i as u8)),
            token: Key16(core::array::from_fn(|i| i as u8 + 16)),
        };
        let bytes = claim.encode();
        assert_eq!(&bytes[..4], b"OLW1");
        assert_eq!(&bytes[4..], &(0..32).collect::<Vec<u8>>());
        assert!(Claim::decode(&bytes) == Some(claim));
        assert!(Claim::decode(&bytes[..35]).is_none());
        let mut screen = bytes;
        screen[..4].copy_from_slice(b"OLS1");
        assert!(Claim::decode(&screen).is_none());
    }

    #[test]
    fn default_denied_and_consent_required() {
        let mut gate = Gate::default();
        let now = Instant::now();
        assert!(gate.request(&access(1, false), now).is_none());
        let a = access(1, true);
        let c = gate.request(&a, now).unwrap();
        assert!(gate.request(&a, now).is_none());
        assert!(gate.claim(&a, a.owner.peer, c, now).is_none());
        assert!(gate.approve(&a, c.stream, now));
        assert!(!gate.approve(&a, c.stream, now));
        let lease = gate.claim(&a, a.owner.peer, c, now).unwrap();
        assert!(gate.claim(&a, a.owner.peer, c, now).is_none());
        assert!(!lease.cancellation().is_cancelled());
    }

    #[test]
    fn wrong_peer_token_and_generation_do_not_consume_claim() {
        let now = Instant::now();
        let mut gate = Gate::default();
        let a = access(1, true);
        let stale = access(2, true);
        let c = gate.request(&a, now).unwrap();
        assert!(!gate.approve(&stale, c.stream, now));
        assert!(gate.approve(&a, c.stream, now));
        assert!(gate.claim(&stale, a.owner.peer, c, now).is_none());
        assert!(gate.claim(&a, Fingerprint([8; 32]), c, now).is_none());
        assert!(
            gate.claim(
                &a,
                a.owner.peer,
                Claim {
                    token: Key16([9; 16]),
                    ..c
                },
                now
            )
            .is_none()
        );
        assert!(gate.claim(&a, a.owner.peer, c, now).is_some());
    }

    #[test]
    fn deadlines_and_revocation_are_fail_closed() {
        let now = Instant::now();
        let mut gate = Gate::default();
        let mut a = access(1, true);
        let c = gate.request(&a, now).unwrap();
        assert!(!gate.approve(&a, c.stream, now + CONSENT_TIMEOUT));
        let c = gate.request(&a, now).unwrap();
        assert!(gate.approve(&a, c.stream, now));
        assert!(
            gate.claim(&a, a.owner.peer, c, now + CONSENT_TIMEOUT)
                .is_none()
        );
        let c = gate.request(&a, now).unwrap();
        assert!(gate.approve(&a, c.stream, now));
        a.permitted = false;
        assert!(gate.claim(&a, a.owner.peer, c, now).is_none());
        gate.revoke(a.owner);
        a.permitted = true;
        assert!(gate.claim(&a, a.owner.peer, c, now).is_none());
    }

    #[test]
    fn stop_disconnect_and_lease_drop_cancel_and_prevent_replay() {
        let now = Instant::now();
        let mut gate = Gate::default();
        let a = access(1, true);
        let c = gate.request(&a, now).unwrap();
        assert!(gate.approve(&a, c.stream, now));
        let lease = gate.claim(&a, a.owner.peer, c, now).unwrap();
        let signal = lease.cancellation();
        assert!(!gate.stop(access(2, true).owner, c.stream));
        assert!(!signal.is_cancelled());
        gate.revoke(a.owner);
        assert!(signal.is_cancelled());
        let next = gate.request(&a, now).unwrap();
        assert!(!gate.stop(a.owner, c.stream));
        assert!(gate.approve(&a, next.stream, now));
        let lease = gate.claim(&a, a.owner.peer, next, now).unwrap();
        let signal = lease.cancellation();
        drop(lease);
        assert!(signal.is_cancelled());
        let third = gate.request(&a, now).unwrap();
        assert!(gate.approve(&a, third.stream, now));
        let lease = gate.claim(&a, a.owner.peer, third, now).unwrap();
        a.control.cancel();
        assert!(lease.cancellation().is_cancelled());
        assert!(gate.request(&a, now).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn header_deadline_and_cancellation() {
        let (mut tx, mut rx) = tokio::io::duplex(64);
        let cancel = CancellationToken::new();
        tx.write_all(b"OLW1").await.unwrap();
        assert!(read_claim(&mut rx, &cancel).await.is_none());
        let (mut tx, mut rx) = tokio::io::duplex(64);
        let c = Claim {
            stream: Key16([1; 16]),
            token: Key16([2; 16]),
        };
        tx.write_all(&c.encode()).await.unwrap();
        cancel.cancel();
        assert!(read_claim(&mut rx, &cancel).await.is_none());
    }
}
