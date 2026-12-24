//! Clipboard transfers on the PC (specification §11.6): pending sends, received text waiting
//! for the user, optional in-memory history, and replay protection. Nothing here is persisted.
//!
//! Retention:
//! - Received text is kept until the user copies or deletes it, and at most 10 minutes
//!   (2 minutes when marked sensitive).
//! - Without history, only the newest received item and the newest sent item (its text dropped
//!   once the transfer finished) are kept, plus transfers still in flight.
//! - With history, at most `limit` items (≤ 50), 1 MiB of text in total, each for `ttl`.
//!   Sensitive text never enters history: it is dropped as soon as the transfer finished.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use crate::protocol::{ClipOrigin, ClipReason, ClipStatus, ClipboardText, OpaqueId};

/// Received text expires after this long.
pub const INCOMING_TTL_MS: u64 = 10 * 60 * 1000;
/// Received sensitive text expires after this long.
pub const SENSITIVE_TTL_MS: u64 = 2 * 60 * 1000;
/// A sent transfer without an answer fails after this long.
pub const ACK_TIMEOUT_MS: u64 = 15_000;
/// Transfers in flight per device.
pub const MAX_PENDING_PER_DEVICE: usize = 8;
/// Largest configurable history.
pub const MAX_HISTORY: usize = 50;
/// Text kept in history in total.
pub const MAX_HISTORY_BYTES: usize = 1024 * 1024;
/// Transfer ids remembered per device for replay detection.
const MAX_SEEN: usize = 64;

/// Direction of a transfer, seen from this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// From the phone.
    Incoming,
    /// To the phone.
    Outgoing,
}

/// State of a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipState {
    /// Outgoing, queued or written, no answer yet.
    Sending,
    /// Outgoing: the phone has it and shows it to its user.
    Delivered,
    /// Outgoing: the phone wrote it to its clipboard.
    Applied,
    /// Outgoing: the phone refused it.
    Rejected(ClipReason),
    /// Outgoing: no answer in time.
    NoAnswer,
    /// Outgoing: cancelled before an answer (disconnected or permission revoked).
    Cancelled,
    /// Incoming: waiting for the user to copy it.
    Waiting,
    /// Incoming: written to this PC's clipboard.
    Copied,
}

impl ClipState {
    fn in_flight(self) -> bool {
        matches!(self, Self::Sending)
    }
}

/// One transfer.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipEntry {
    /// Transfer id.
    pub transfer: OpaqueId,
    /// The other device's ID.
    pub device: String,
    /// Direction.
    pub direction: Direction,
    /// The text while it is retained.
    pub text: Option<Arc<str>>,
    /// Length in characters.
    pub chars: u32,
    /// Length in UTF-8 bytes.
    pub bytes: u32,
    /// Marked sensitive by its source.
    pub sensitive: bool,
    /// How it started.
    pub origin: ClipOrigin,
    /// State.
    pub state: ClipState,
    /// When it was created or received, ms since the epoch.
    pub at_ms: u64,
}

impl std::fmt::Debug for ClipEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipEntry")
            .field("transfer", &self.transfer)
            .field("direction", &self.direction)
            .field("bytes", &self.bytes)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// History preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryConfig {
    /// History on.
    pub enabled: bool,
    /// Items kept, 1–50.
    pub limit: usize,
    /// How long items are kept, ms.
    pub ttl_ms: u64,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            limit: 20,
            ttl_ms: 60 * 60 * 1000,
        }
    }
}

/// All transfers.
#[derive(Debug, Default)]
pub struct ClipboardBook {
    /// Newest first.
    entries: VecDeque<Arc<ClipEntry>>,
    config: HistoryConfig,
    seen: BTreeMap<String, VecDeque<OpaqueId>>,
    last_seq: BTreeMap<String, u64>,
    out_seq: u64,
}

impl ClipboardBook {
    /// Entries, newest first.
    pub fn entries(&self) -> impl Iterator<Item = &Arc<ClipEntry>> {
        self.entries.iter()
    }

    /// Current history preferences.
    pub fn config(&self) -> HistoryConfig {
        self.config
    }

    /// Applies new history preferences; turning history off clears it.
    pub fn configure(&mut self, config: HistoryConfig, now_ms: u64) {
        self.config = HistoryConfig {
            limit: config.limit.clamp(1, MAX_HISTORY),
            ..config
        };
        self.prune(now_ms);
    }

    /// Transfers to `device` waiting for an answer.
    pub fn pending_to(&self, device: &str) -> usize {
        self.entries
            .iter()
            .filter(|e| {
                e.device == device && e.direction == Direction::Outgoing && e.state.in_flight()
            })
            .count()
    }

    /// Records a transfer being sent. Returns its sequence number.
    pub fn outgoing(
        &mut self,
        device: &str,
        transfer: OpaqueId,
        text: &str,
        sensitive: bool,
        origin: ClipOrigin,
        now_ms: u64,
    ) -> u64 {
        self.out_seq += 1;
        self.entries.push_front(Arc::new(ClipEntry {
            transfer,
            device: device.to_owned(),
            direction: Direction::Outgoing,
            text: Some(Arc::from(text)),
            chars: count_chars(text),
            bytes: u32::try_from(text.len()).unwrap_or(u32::MAX),
            sensitive,
            origin,
            state: ClipState::Sending,
            at_ms: now_ms,
        }));
        self.prune(now_ms);
        self.out_seq
    }

    /// Withdraws a send that could not be queued.
    pub fn forget(&mut self, transfer: &OpaqueId) {
        self.entries.retain(|e| &e.transfer != transfer);
    }

    fn find_mut(
        &mut self,
        device: &str,
        transfer: &OpaqueId,
        direction: Direction,
    ) -> Option<&mut ClipEntry> {
        self.entries
            .iter_mut()
            .find(|e| e.device == device && &e.transfer == transfer && e.direction == direction)
            .map(Arc::make_mut)
    }

    /// Applies `clipboard_ack` from `device`. Unknown transfers and late answers are ignored.
    pub fn ack(
        &mut self,
        device: &str,
        transfer: &OpaqueId,
        status: ClipStatus,
        reason: Option<ClipReason>,
        now_ms: u64,
    ) -> bool {
        let Some(entry) = self.find_mut(device, transfer, Direction::Outgoing) else {
            return false;
        };
        let next = match (entry.state, status) {
            (ClipState::Sending, ClipStatus::Delivered) => ClipState::Delivered,
            (ClipState::Sending | ClipState::Delivered, ClipStatus::Applied) => ClipState::Applied,
            (ClipState::Sending | ClipState::Delivered, ClipStatus::Rejected) => {
                ClipState::Rejected(reason.unwrap_or(ClipReason::Other))
            }
            _ => return false,
        };
        entry.state = next;
        self.prune(now_ms);
        true
    }

    /// Accepts text from `device`, or says why not. Duplicate transfer ids and sequence numbers
    /// that do not increase are replays and are refused.
    pub fn incoming(
        &mut self,
        device: &str,
        clip: &ClipboardText,
        now_ms: u64,
    ) -> Result<(), ClipReason> {
        let seen = self.seen.entry(device.to_owned()).or_default();
        let last = self.last_seq.get(device).copied().unwrap_or(0);
        if seen.contains(&clip.transfer) || clip.seq <= last {
            return Err(ClipReason::Duplicate);
        }
        if seen.len() == MAX_SEEN {
            seen.pop_front();
        }
        seen.push_back(clip.transfer.clone());
        self.last_seq.insert(device.to_owned(), clip.seq);
        let text = clip.text.as_str();
        self.entries.push_front(Arc::new(ClipEntry {
            transfer: clip.transfer.clone(),
            device: device.to_owned(),
            direction: Direction::Incoming,
            text: Some(Arc::from(text)),
            chars: count_chars(text),
            bytes: u32::try_from(text.len()).unwrap_or(u32::MAX),
            sensitive: clip.sensitive,
            origin: clip.origin,
            state: ClipState::Waiting,
            at_ms: now_ms,
        }));
        self.prune(now_ms);
        Ok(())
    }

    /// The text of a retained entry.
    pub fn text(&self, transfer: &OpaqueId) -> Option<Arc<str>> {
        self.entries
            .iter()
            .find(|e| &e.transfer == transfer)
            .and_then(|e| e.text.clone())
    }

    /// Marks an incoming entry as written to the clipboard. Returns its device, to acknowledge.
    pub fn copied(&mut self, transfer: &OpaqueId, now_ms: u64) -> Option<String> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| &e.transfer == transfer && e.direction == Direction::Incoming)
            .map(Arc::make_mut)?;
        let first = entry.state == ClipState::Waiting;
        entry.state = ClipState::Copied;
        let device = entry.device.clone();
        self.prune(now_ms);
        first.then_some(device)
    }

    /// Deletes one entry.
    pub fn remove(&mut self, transfer: &OpaqueId) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| &e.transfer != transfer);
        before != self.entries.len()
    }

    /// Deletes everything except transfers still in flight.
    pub fn clear(&mut self) {
        self.entries.retain(|e| e.state.in_flight());
    }

    /// A new session with `device` started: its sequence numbers start again. Transfer ids stay
    /// remembered (they are 128-bit random), so a transfer delivered again after a reconnect is
    /// still refused as a duplicate and never applied twice. TLS rules out injected replays.
    pub fn reset_peer(&mut self, device: &str) {
        self.last_seq.remove(device);
    }

    /// Revocation, disconnect or forget: cancels sends to `device` in flight, and deletes
    /// received entries (`incoming`) and sent entries (`outgoing`) of that device.
    pub fn drop_device(&mut self, device: &str, incoming: bool, outgoing: bool) -> bool {
        let mut changed = false;
        for entry in &mut self.entries {
            if entry.device == device
                && entry.direction == Direction::Outgoing
                && entry.state.in_flight()
            {
                let e = Arc::make_mut(entry);
                e.state = ClipState::Cancelled;
                e.text = None;
                changed = true;
            }
        }
        let before = self.entries.len();
        self.entries.retain(|e| {
            e.device != device
                || !match e.direction {
                    Direction::Incoming => incoming,
                    Direction::Outgoing => outgoing,
                }
        });
        if incoming {
            self.seen.remove(device);
            self.last_seq.remove(device);
        }
        changed || before != self.entries.len()
    }

    /// Times out unanswered sends and applies retention. Returns whether anything changed.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        let mut changed = false;
        for entry in &mut self.entries {
            if entry.state.in_flight() && now_ms.saturating_sub(entry.at_ms) >= ACK_TIMEOUT_MS {
                Arc::make_mut(entry).state = ClipState::NoAnswer;
                changed = true;
            }
        }
        self.prune(now_ms) || changed
    }

    /// Whether `tick` has work to do soon.
    pub fn needs_tick(&self) -> bool {
        !self.entries.is_empty()
    }

    fn prune(&mut self, now_ms: u64) -> bool {
        let before: Vec<(OpaqueId, bool, ClipState)> = self
            .entries
            .iter()
            .map(|e| (e.transfer.clone(), e.text.is_some(), e.state))
            .collect();
        let config = self.config;
        // Expiry of received text.
        self.entries.retain(|e| {
            if e.direction != Direction::Incoming {
                return true;
            }
            let ttl = if e.sensitive {
                SENSITIVE_TTL_MS
            } else {
                INCOMING_TTL_MS
            };
            let ttl = if config.enabled && !e.sensitive {
                ttl.max(config.ttl_ms)
            } else {
                ttl
            };
            now_ms.saturating_sub(e.at_ms) < ttl
        });
        // Sensitive and finished sends never keep their text in memory longer than needed.
        for entry in &mut self.entries {
            let finished = !entry.state.in_flight();
            let drop_text = entry.text.is_some()
                && entry.direction == Direction::Outgoing
                && finished
                && (entry.sensitive || !config.enabled);
            if drop_text {
                Arc::make_mut(entry).text = None;
            }
        }
        if config.enabled {
            self.entries
                .retain(|e| e.state.in_flight() || now_ms.saturating_sub(e.at_ms) < config.ttl_ms);
            let mut kept = 0usize;
            let mut bytes = 0usize;
            self.entries.retain(|e| {
                if e.state.in_flight() {
                    return true;
                }
                kept += 1;
                bytes += e.text.as_ref().map_or(0, |t| t.len());
                kept <= config.limit && bytes <= MAX_HISTORY_BYTES
            });
        } else {
            let mut newest_in = false;
            let mut newest_out = false;
            self.entries.retain(|e| {
                if e.state.in_flight() {
                    return true;
                }
                let slot = match e.direction {
                    Direction::Incoming => &mut newest_in,
                    Direction::Outgoing => &mut newest_out,
                };
                let keep = !*slot;
                *slot = true;
                keep
            });
        }
        let after: Vec<(OpaqueId, bool, ClipState)> = self
            .entries
            .iter()
            .map(|e| (e.transfer.clone(), e.text.is_some(), e.state))
            .collect();
        before != after
    }

    /// Ids for this PC's next transfer and its sequence number are generated by the caller.
    pub fn next_seq_hint(&self) -> u64 {
        self.out_seq + 1
    }
}

fn count_chars(text: &str) -> u32 {
    u32::try_from(text.chars().count()).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::protocol::ClipText;

    fn id(s: &str) -> OpaqueId {
        OpaqueId::new(s).unwrap()
    }

    fn clip(transfer: &str, seq: u64, text: &str, sensitive: bool) -> ClipboardText {
        ClipboardText {
            transfer: id(transfer),
            text: ClipText::new(text).unwrap(),
            sensitive,
            origin: ClipOrigin::Manual,
            seq,
        }
    }

    #[test]
    fn duplicates_and_replays_are_refused() {
        let mut b = ClipboardBook::default();
        assert_eq!(b.incoming("p", &clip("t1", 1, "a", false), 0), Ok(()));
        assert_eq!(
            b.incoming("p", &clip("t1", 2, "a", false), 0),
            Err(ClipReason::Duplicate)
        );
        assert_eq!(
            b.incoming("p", &clip("t2", 1, "a", false), 0),
            Err(ClipReason::Duplicate),
            "seq must increase"
        );
        // Identical text sent again intentionally (new transfer, higher seq) is accepted.
        assert_eq!(b.incoming("p", &clip("t3", 2, "a", false), 0), Ok(()));
        // Another device has its own sequence.
        assert_eq!(b.incoming("q", &clip("t1", 1, "a", false), 0), Ok(()));
        // Reconnect: sequence numbers restart, transfer ids stay remembered.
        b.reset_peer("p");
        assert_eq!(
            b.incoming("p", &clip("t3", 9, "a", false), 0),
            Err(ClipReason::Duplicate),
            "re-delivered after reconnect"
        );
        assert_eq!(
            b.incoming("p", &clip("t4", 1, "a", false), 0),
            Ok(()),
            "a restarted app numbers from 1"
        );
    }

    #[test]
    fn without_history_only_the_newest_items_remain() {
        let mut b = ClipboardBook::default();
        for i in 1..=5 {
            b.incoming("p", &clip(&format!("i{i}"), i, "text", false), 0)
                .unwrap();
        }
        let incoming: Vec<_> = b
            .entries()
            .filter(|e| e.direction == Direction::Incoming)
            .collect();
        assert_eq!(incoming.len(), 1);
        assert_eq!(incoming[0].transfer.as_str(), "i5");
        b.outgoing("p", id("o1"), "x", false, ClipOrigin::Manual, 0);
        b.outgoing("p", id("o2"), "y", false, ClipOrigin::Manual, 0);
        assert_eq!(b.pending_to("p"), 2, "in-flight sends are kept");
        assert!(b.ack("p", &id("o1"), ClipStatus::Applied, None, 1));
        assert!(b.ack("p", &id("o2"), ClipStatus::Delivered, None, 1));
        let out: Vec<_> = b
            .entries()
            .filter(|e| e.direction == Direction::Outgoing)
            .collect();
        assert_eq!(out.len(), 1);
        assert!(
            out[0].text.is_none(),
            "finished sends drop their text without history"
        );
        // Expiry.
        assert!(b.tick(INCOMING_TTL_MS + 1));
        assert!(b.entries().all(|e| e.direction == Direction::Outgoing));
    }

    #[test]
    fn history_is_bounded_and_skips_sensitive_text() {
        let mut b = ClipboardBook::default();
        b.configure(
            HistoryConfig {
                enabled: true,
                limit: 3,
                ttl_ms: 60_000,
            },
            0,
        );
        for i in 1..=6 {
            b.incoming("p", &clip(&format!("i{i}"), i, "text", false), 0)
                .unwrap();
        }
        assert_eq!(b.entries().count(), 3);
        b.outgoing("p", id("s"), "secret", true, ClipOrigin::Manual, 0);
        b.ack("p", &id("s"), ClipStatus::Applied, None, 0);
        let s = b.entries().find(|e| e.transfer.as_str() == "s").unwrap();
        assert!(s.text.is_none());
        b.incoming("p", &clip("sens", 7, "pw", true), 0).unwrap();
        assert!(b.tick(SENSITIVE_TTL_MS + 1));
        assert!(
            b.entries().all(|e| e.transfer.as_str() != "sens"),
            "sensitive text expires after 2 minutes"
        );
        b.tick(60_001);
        assert_eq!(b.entries().count(), 0, "history ttl");
        // A total of 1 MiB of text at most.
        b.configure(
            HistoryConfig {
                enabled: true,
                limit: 50,
                ttl_ms: 600_000,
            },
            0,
        );
        let big = "x".repeat(65_536);
        for i in 0..40 {
            b.incoming("p", &clip(&format!("b{i}"), 100 + i, &big, false), 0)
                .unwrap();
        }
        let bytes: usize = b
            .entries()
            .filter_map(|e| e.text.as_ref())
            .map(|t| t.len())
            .sum();
        assert!(bytes <= MAX_HISTORY_BYTES);
        // Turning history off keeps only the newest.
        b.configure(HistoryConfig::default(), 0);
        assert_eq!(b.entries().count(), 1);
    }

    #[test]
    fn timeouts_late_acks_and_device_removal() {
        let mut b = ClipboardBook::default();
        b.outgoing("p", id("o"), "x", false, ClipOrigin::Manual, 0);
        assert!(b.tick(ACK_TIMEOUT_MS));
        assert!(
            !b.ack("p", &id("o"), ClipStatus::Applied, None, ACK_TIMEOUT_MS),
            "late answer ignored"
        );
        assert!(
            !b.ack("q", &id("o"), ClipStatus::Applied, None, 0),
            "answer from another device ignored"
        );
        b.outgoing("p", id("o2"), "x", false, ClipOrigin::Manual, 0);
        b.incoming("p", &clip("i", 1, "y", false), 0).unwrap();
        assert!(b.drop_device("p", true, false));
        let o2 = b.entries().find(|e| e.transfer.as_str() == "o2").unwrap();
        assert_eq!(o2.state, ClipState::Cancelled);
        assert!(b.entries().all(|e| e.direction == Direction::Outgoing));
        // After removal, replay state for that device is gone too (a new pairing starts fresh).
        assert_eq!(b.incoming("p", &clip("i", 1, "y", false), 0), Ok(()));
        assert_eq!(b.copied(&id("i"), 0).as_deref(), Some("p"));
        assert_eq!(
            b.copied(&id("i"), 0),
            None,
            "second copy is not acknowledged again"
        );
    }
}
