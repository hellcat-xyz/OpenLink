//! Per-device table of file transfers and their state machine (specification §11.7.2).
//!
//! One table per trusted device, so a data connection can only ever claim transfers of the
//! device its TLS certificate authenticates. Every transition is a method here; the engine sends
//! the returned control messages. Limits keep the table bounded.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::SystemTime;

use tokio_util::sync::CancellationToken;

use super::names;
use super::stream::{Progress, Source, StreamError, Target, token_matches};
use crate::protocol::{FileCancelReason, FileOffer, FileRejectReason, Key16, Message, OfferedFile};

/// Time a receiver's user has to decide.
pub const DECISION_TIMEOUT_MS: u64 = 120_000;
/// Time a sender waits for the answer (the receiver's decision plus margin).
pub const ANSWER_TIMEOUT_MS: u64 = 150_000;
/// Time between acceptance and the data connection.
pub const CONNECT_TIMEOUT_MS: u64 = 30_000;
/// Unfinished transfers per device and direction.
pub const MAX_ACTIVE_PER_DIRECTION: usize = 8;
/// Finished transfers kept per device for the UI.
pub const MAX_FINISHED: usize = 50;

/// Which way the bytes flow, seen from this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// From the device to this PC.
    Incoming,
    /// From this PC to the device.
    Outgoing,
}

/// Where a transfer stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransferStatus {
    /// Incoming: waiting for this PC's user to accept or decline.
    AwaitingDecision,
    /// Outgoing: waiting for the device's user.
    WaitingForPeer,
    /// Accepted; the device is opening the data connection.
    Connecting,
    /// Bytes are flowing.
    Running,
    /// Every file arrived and verified.
    Completed,
    /// The receiver declined.
    Rejected {
        /// Why.
        reason: FileRejectReason,
        /// The device declined (false: this PC).
        by_peer: bool,
    },
    /// Stopped before completion.
    Stopped {
        /// Why.
        reason: FileCancelReason,
        /// The device stopped it (false: this PC).
        by_peer: bool,
    },
}

impl TransferStatus {
    /// Whether nothing more will happen.
    pub fn is_finished(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Rejected { .. } | Self::Stopped { .. }
        )
    }
}

/// One file of a transfer as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileView {
    /// Display name: the sanitized name (incoming) or the local file name (outgoing).
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// Incoming: final path once verified. Outgoing: the source. Never sent to the web view.
    pub path: Option<PathBuf>,
}

/// A transfer as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferView {
    /// Transfer id.
    pub id: String,
    /// Device ID.
    pub device_id: String,
    /// Direction.
    pub direction: Direction,
    /// Status.
    pub status: TransferStatus,
    /// Files in offer order.
    pub files: Vec<FileView>,
    /// Sum of sizes.
    pub total: u64,
    /// Bytes transferred so far.
    pub bytes: u64,
    /// Files completed.
    pub files_done: usize,
    /// Recent throughput in bytes per second (0 when not running).
    pub speed_bps: u64,
    /// Created, ms since the epoch.
    pub created_ms: u64,
    /// Data connection started.
    pub started_ms: Option<u64>,
    /// Finished.
    pub finished_ms: Option<u64>,
    /// Current deadline (decision, answer or connection), if any.
    pub deadline_ms: Option<u64>,
    /// Destination folder of an incoming transfer.
    pub folder: Option<PathBuf>,
}

/// What a claimed data connection must do.
#[derive(Debug)]
pub enum Work {
    /// Stream these local files to the device.
    Send(Arc<[Source]>),
    /// Receive into `dir`.
    Receive {
        /// Destination folder.
        dir: PathBuf,
        /// Sanitized names and sizes.
        targets: Arc<[Target]>,
        /// Prefix of partial-file names.
        tag: String,
    },
}

/// A data connection that matched a transfer.
#[derive(Debug)]
pub struct Claim {
    /// What to do.
    pub work: Work,
    /// Live counters.
    pub progress: Arc<Progress>,
    /// Cancelled by the user, the device, revocation or the end of the session.
    pub cancel: CancellationToken,
}

#[derive(Debug)]
struct Transfer {
    token: Key16,
    direction: Direction,
    files: Vec<FileView>,
    modified: Vec<Option<SystemTime>>,
    total: u64,
    status: TransferStatus,
    deadline_ms: Option<u64>,
    progress: Arc<Progress>,
    cancel: CancellationToken,
    created_ms: u64,
    started_ms: Option<u64>,
    finished_ms: Option<u64>,
    folder: Option<PathBuf>,
    sample: (u64, u64),
    speed_bps: u64,
}

impl Transfer {
    fn new(token: Key16, direction: Direction, files: Vec<FileView>, now: u64) -> Self {
        let total = files.iter().map(|f| f.size).fold(0u64, u64::saturating_add);
        Self {
            token,
            direction,
            modified: vec![None; files.len()],
            files,
            total,
            status: TransferStatus::AwaitingDecision,
            deadline_ms: None,
            progress: Arc::new(Progress::default()),
            cancel: CancellationToken::new(),
            created_ms: now,
            started_ms: None,
            finished_ms: None,
            folder: None,
            sample: (now, 0),
            speed_bps: 0,
        }
    }

    fn end(&mut self, status: TransferStatus, now: u64) {
        self.status = status;
        self.deadline_ms = None;
        self.finished_ms = Some(now);
        self.speed_bps = 0;
        self.cancel.cancel();
    }
}

/// A local file prepared for an outgoing offer.
#[derive(Debug, Clone)]
pub struct LocalFile {
    /// Path on this PC.
    pub path: PathBuf,
    /// Name sent to the device.
    pub name: crate::protocol::WireFileName,
    /// Size when offered.
    pub size: u64,
    /// Modification time when offered.
    pub modified: Option<SystemTime>,
}

/// The transfers of one device.
#[derive(Debug, Default)]
pub struct FileTransfers {
    map: BTreeMap<Key16, Transfer>,
}

fn cancel_message(key: Key16, reason: FileCancelReason) -> Message {
    Message::FileCancel {
        transfer: key,
        reason,
    }
}

fn reject_message(key: Key16, reason: FileRejectReason) -> Message {
    Message::FileResponse {
        transfer: key,
        accepted: false,
        reason: Some(reason),
        token: None,
    }
}

impl FileTransfers {
    fn active(&self, direction: Direction) -> usize {
        self.map
            .values()
            .filter(|t| t.direction == direction && !t.status.is_finished())
            .count()
    }

    fn prune(&mut self) {
        let mut finished: Vec<(u64, Key16)> = self
            .map
            .iter()
            .filter(|(_, t)| t.status.is_finished())
            .map(|(k, t)| (t.finished_ms.unwrap_or(0), *k))
            .collect();
        if finished.len() > MAX_FINISHED {
            finished.sort();
            for (_, key) in finished.iter().take(finished.len() - MAX_FINISHED) {
                self.map.remove(key);
            }
        }
    }

    /// Whether the table holds `key` (finished entries included, so a replayed offer is refused).
    pub fn contains(&self, key: &Key16) -> bool {
        self.map.contains_key(key)
    }

    /// Records an offer from the device. `token` is the data-connection token this PC will issue
    /// on acceptance.
    pub fn incoming_offer(
        &mut self,
        offer: &FileOffer,
        token: Key16,
        now: u64,
    ) -> Result<(), FileRejectReason> {
        if self.map.contains_key(&offer.transfer) {
            return Err(FileRejectReason::Other);
        }
        if self.active(Direction::Incoming) >= MAX_ACTIVE_PER_DIRECTION {
            return Err(FileRejectReason::Busy);
        }
        let files = offer
            .files
            .iter()
            .map(|f: &OfferedFile| FileView {
                name: names::sanitize(f.name.as_str()),
                size: f.size,
                path: None,
            })
            .collect();
        let mut transfer = Transfer::new(token, Direction::Incoming, files, now);
        transfer.deadline_ms = Some(now + DECISION_TIMEOUT_MS);
        self.map.insert(offer.transfer, transfer);
        self.prune();
        Ok(())
    }

    /// Records an outgoing offer and returns the message to send.
    pub fn outgoing_offer(
        &mut self,
        key: Key16,
        token: Key16,
        files: Vec<LocalFile>,
        now: u64,
    ) -> Result<Message, FileRejectReason> {
        if self.active(Direction::Outgoing) >= MAX_ACTIVE_PER_DIRECTION {
            return Err(FileRejectReason::Busy);
        }
        let offered = files
            .iter()
            .map(|f| OfferedFile {
                name: f.name.clone(),
                size: f.size,
            })
            .collect();
        let views = files
            .iter()
            .map(|f| FileView {
                name: f.name.to_string(),
                size: f.size,
                path: Some(f.path.clone()),
            })
            .collect();
        let mut transfer = Transfer::new(token, Direction::Outgoing, views, now);
        transfer.modified = files.iter().map(|f| f.modified).collect();
        transfer.status = TransferStatus::WaitingForPeer;
        transfer.deadline_ms = Some(now + ANSWER_TIMEOUT_MS);
        self.map.insert(key, transfer);
        self.prune();
        Ok(Message::FileOffer(Box::new(FileOffer {
            transfer: key,
            files: offered,
            token: Some(token),
        })))
    }

    /// This PC's user decided on an incoming offer. Returns the answer to send.
    pub fn decide(&mut self, key: &Key16, accept: Option<PathBuf>, now: u64) -> Option<Message> {
        let t = self.map.get_mut(key)?;
        if t.direction != Direction::Incoming || t.status != TransferStatus::AwaitingDecision {
            return None;
        }
        Some(match accept {
            Some(folder) => {
                t.status = TransferStatus::Connecting;
                t.deadline_ms = Some(now + CONNECT_TIMEOUT_MS);
                t.folder = Some(folder);
                Message::FileResponse {
                    transfer: *key,
                    accepted: true,
                    reason: None,
                    token: Some(t.token),
                }
            }
            None => {
                t.end(
                    TransferStatus::Rejected {
                        reason: FileRejectReason::Declined,
                        by_peer: false,
                    },
                    now,
                );
                reject_message(*key, FileRejectReason::Declined)
            }
        })
    }

    /// The device answered an outgoing offer. Returns whether anything changed.
    pub fn peer_response(
        &mut self,
        key: &Key16,
        accepted: bool,
        reason: Option<FileRejectReason>,
        now: u64,
    ) -> bool {
        let Some(t) = self.map.get_mut(key) else {
            return false;
        };
        if t.direction != Direction::Outgoing || t.status != TransferStatus::WaitingForPeer {
            return false;
        }
        if accepted {
            t.status = TransferStatus::Connecting;
            t.deadline_ms = Some(now + CONNECT_TIMEOUT_MS);
        } else {
            t.end(
                TransferStatus::Rejected {
                    reason: reason.unwrap_or(FileRejectReason::Other),
                    by_peer: true,
                },
                now,
            );
        }
        true
    }

    /// The device stopped a transfer.
    pub fn peer_cancel(&mut self, key: &Key16, reason: FileCancelReason, now: u64) -> bool {
        match self.map.get_mut(key) {
            Some(t) if !t.status.is_finished() => {
                t.end(
                    TransferStatus::Stopped {
                        reason,
                        by_peer: true,
                    },
                    now,
                );
                true
            }
            _ => false,
        }
    }

    /// Stops one transfer locally. Returns the message that tells the device.
    pub fn cancel(&mut self, key: &Key16, reason: FileCancelReason, now: u64) -> Option<Message> {
        let t = self.map.get_mut(key)?;
        if t.status.is_finished() {
            return None;
        }
        let awaiting = t.status == TransferStatus::AwaitingDecision;
        t.end(
            TransferStatus::Stopped {
                reason,
                by_peer: false,
            },
            now,
        );
        Some(if awaiting {
            reject_message(*key, FileRejectReason::Declined)
        } else {
            cancel_message(*key, reason)
        })
    }

    /// Stops every unfinished transfer, optionally of one direction. Returns the messages for
    /// the device (the caller drops them when the session is gone).
    pub fn stop_all(
        &mut self,
        direction: Option<Direction>,
        reason: FileCancelReason,
        now: u64,
    ) -> Vec<Message> {
        let keys: Vec<Key16> = self
            .map
            .iter()
            .filter(|(_, t)| !t.status.is_finished() && direction.is_none_or(|d| d == t.direction))
            .map(|(k, _)| *k)
            .collect();
        keys.iter()
            .filter_map(|k| self.cancel(k, reason, now))
            .collect()
    }

    /// A data connection presented `key` and `token`. Single use: a match moves the transfer to
    /// `Running`, so a replayed header finds nothing. `allowed` is the current effective
    /// permission for each direction.
    pub fn claim(
        &mut self,
        key: &Key16,
        token: &Key16,
        allowed: impl Fn(Direction) -> bool,
        now: u64,
    ) -> Option<Claim> {
        let t = self.map.get_mut(key)?;
        if !token_matches(&t.token, token)
            || t.status != TransferStatus::Connecting
            || t.deadline_ms.is_some_and(|d| now > d)
            || !allowed(t.direction)
        {
            return None;
        }
        let work = match t.direction {
            Direction::Outgoing => Work::Send(
                t.files
                    .iter()
                    .zip(&t.modified)
                    .filter_map(|(f, m)| {
                        Some(Source {
                            path: f.path.clone()?,
                            size: f.size,
                            modified: *m,
                        })
                    })
                    .collect(),
            ),
            Direction::Incoming => Work::Receive {
                dir: t.folder.clone()?,
                targets: t
                    .files
                    .iter()
                    .map(|f| Target {
                        name: f.name.clone(),
                        size: f.size,
                    })
                    .collect(),
                tag: key.short(),
            },
        };
        t.status = TransferStatus::Running;
        t.deadline_ms = None;
        t.started_ms = Some(now);
        t.sample = (now, 0);
        Some(Claim {
            work,
            progress: Arc::clone(&t.progress),
            cancel: t.cancel.clone(),
        })
    }

    /// The data connection ended. Returns the message for the device, if any.
    pub fn finish(
        &mut self,
        key: &Key16,
        result: Result<(), StreamError>,
        received: Vec<PathBuf>,
        now: u64,
    ) -> Option<Message> {
        let t = self.map.get_mut(key)?;
        for (file, path) in t.files.iter_mut().zip(received) {
            if t.direction == Direction::Incoming {
                file.path = Some(path);
            }
        }
        if t.status != TransferStatus::Running {
            // Already stopped by the user, the device or a revocation.
            return None;
        }
        match result {
            Ok(()) => {
                t.end(TransferStatus::Completed, now);
                None
            }
            Err(error) => {
                let reason = error.reason();
                t.end(
                    TransferStatus::Stopped {
                        reason,
                        by_peer: false,
                    },
                    now,
                );
                Some(cancel_message(*key, reason))
            }
        }
    }

    /// Whether [`tick`](Self::tick) has anything to do.
    pub fn needs_tick(&self) -> bool {
        self.map.values().any(|t| !t.status.is_finished())
    }

    /// Expires deadlines and updates speeds. Returns messages for the device and whether the view
    /// changed.
    pub fn tick(&mut self, now: u64) -> (Vec<Message>, bool) {
        let mut out = Vec::new();
        let mut changed = false;
        for (key, t) in self.map.iter_mut() {
            if let Some(deadline) = t.deadline_ms
                && now > deadline
            {
                changed = true;
                if t.status == TransferStatus::AwaitingDecision {
                    t.end(
                        TransferStatus::Rejected {
                            reason: FileRejectReason::Timeout,
                            by_peer: false,
                        },
                        now,
                    );
                    out.push(reject_message(*key, FileRejectReason::Timeout));
                } else {
                    t.end(
                        TransferStatus::Stopped {
                            reason: FileCancelReason::Timeout,
                            by_peer: false,
                        },
                        now,
                    );
                    out.push(cancel_message(*key, FileCancelReason::Timeout));
                }
            }
            if t.status == TransferStatus::Running {
                let bytes = t.progress.bytes.load(Ordering::Relaxed);
                let (at, before) = t.sample;
                let dt = now.saturating_sub(at);
                if dt >= 500 {
                    let instant = bytes.saturating_sub(before).saturating_mul(1000) / dt;
                    t.speed_bps = if t.speed_bps == 0 {
                        instant
                    } else {
                        (t.speed_bps * 3 + instant * 2) / 5
                    };
                    t.sample = (now, bytes);
                }
                changed = true;
            }
        }
        (out, changed)
    }

    /// Removes finished transfers.
    pub fn clear_finished(&mut self) -> bool {
        let before = self.map.len();
        self.map.retain(|_, t| !t.status.is_finished());
        before != self.map.len()
    }

    /// The path of file `index` of a transfer, for Open and Show in folder.
    pub fn path(&self, key: &Key16, index: usize) -> Option<PathBuf> {
        let t = self.map.get(key)?;
        if t.direction == Direction::Incoming && t.files.get(index)?.path.is_none() {
            return None;
        }
        t.files.get(index)?.path.clone()
    }

    /// Views of every transfer, newest first.
    pub fn views(&self, device_id: &str) -> impl Iterator<Item = TransferView> + '_ {
        let device_id = device_id.to_owned();
        self.map.iter().map(move |(key, t)| TransferView {
            id: key.to_wire(),
            device_id: device_id.clone(),
            direction: t.direction,
            status: t.status,
            files: t.files.clone(),
            total: t.total,
            bytes: t.progress.bytes.load(Ordering::Relaxed),
            files_done: t.progress.files_done.load(Ordering::Relaxed),
            speed_bps: t.speed_bps,
            created_ms: t.created_ms,
            started_ms: t.started_ms,
            finished_ms: t.finished_ms,
            deadline_ms: t.deadline_ms,
            folder: t.folder.clone(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::protocol::WireFileName;

    fn key(n: u8) -> Key16 {
        Key16([n; 16])
    }

    fn offer(n: u8, names: &[&str]) -> FileOffer {
        FileOffer {
            transfer: key(n),
            files: names
                .iter()
                .map(|name| OfferedFile {
                    name: WireFileName::new(*name).unwrap(),
                    size: 10,
                })
                .collect(),
            token: None,
        }
    }

    #[test]
    fn incoming_offer_is_sanitized_and_replay_refused() {
        let mut book = FileTransfers::default();
        book.incoming_offer(&offer(1, &["../../evil.exe", "CON"]), key(9), 0)
            .unwrap();
        let view = book.views("d").next().unwrap();
        assert_eq!(view.files[0].name, "evil.exe");
        assert_eq!(view.files[1].name, "_CON");
        assert_eq!(view.status, TransferStatus::AwaitingDecision);
        assert_eq!(
            book.incoming_offer(&offer(1, &["x"]), key(9), 1),
            Err(FileRejectReason::Other)
        );
    }

    #[test]
    fn claim_is_single_use_token_checked_and_permission_gated() {
        let mut book = FileTransfers::default();
        book.incoming_offer(&offer(1, &["a"]), key(9), 0).unwrap();
        // Not accepted yet.
        assert!(book.claim(&key(1), &key(9), |_| true, 1).is_none());
        let answer = book.decide(&key(1), Some(PathBuf::from(".")), 1).unwrap();
        assert!(
            matches!(answer, Message::FileResponse { accepted: true, token: Some(t), .. } if t == key(9))
        );
        assert!(
            book.claim(&key(1), &key(8), |_| true, 2).is_none(),
            "wrong token"
        );
        assert!(
            book.claim(&key(1), &key(9), |_| false, 2).is_none(),
            "revoked"
        );
        assert!(book.claim(&key(1), &key(9), |_| true, 2).is_some());
        assert!(
            book.claim(&key(1), &key(9), |_| true, 3).is_none(),
            "replay"
        );
    }

    #[test]
    fn deadlines_expire_with_messages() {
        let mut book = FileTransfers::default();
        book.incoming_offer(&offer(1, &["a"]), key(9), 0).unwrap();
        let (out, changed) = book.tick(DECISION_TIMEOUT_MS + 1);
        assert!(changed);
        assert!(matches!(
            out.as_slice(),
            [Message::FileResponse {
                accepted: false,
                reason: Some(FileRejectReason::Timeout),
                ..
            }]
        ));
        // A late acceptance does nothing.
        assert!(book.decide(&key(1), Some(PathBuf::from(".")), 1).is_none());

        let mut book = FileTransfers::default();
        book.incoming_offer(&offer(2, &["a"]), key(9), 0).unwrap();
        book.decide(&key(2), Some(PathBuf::from(".")), 0);
        let (out, _) = book.tick(CONNECT_TIMEOUT_MS + 1);
        assert!(matches!(
            out.as_slice(),
            [Message::FileCancel {
                reason: FileCancelReason::Timeout,
                ..
            }]
        ));
        assert!(
            book.claim(&key(2), &key(9), |_| true, CONNECT_TIMEOUT_MS + 2)
                .is_none()
        );
    }

    #[test]
    fn revocation_stops_only_the_revoked_direction_and_bounds_hold() {
        let mut book = FileTransfers::default();
        book.incoming_offer(&offer(1, &["a"]), key(9), 0).unwrap();
        let local = LocalFile {
            path: PathBuf::from("x"),
            name: WireFileName::new("x").unwrap(),
            size: 1,
            modified: None,
        };
        book.outgoing_offer(key(2), key(3), vec![local.clone()], 0)
            .unwrap();
        let out = book.stop_all(Some(Direction::Outgoing), FileCancelReason::Revoked, 1);
        assert_eq!(out.len(), 1);
        let statuses: Vec<_> = book.views("d").map(|v| (v.direction, v.status)).collect();
        assert!(statuses.contains(&(Direction::Incoming, TransferStatus::AwaitingDecision)));
        for n in 10..(10 + MAX_ACTIVE_PER_DIRECTION as u8 - 1) {
            book.incoming_offer(&offer(n, &["a"]), key(9), 0).unwrap();
        }
        assert_eq!(
            book.incoming_offer(&offer(99, &["a"]), key(9), 0),
            Err(FileRejectReason::Busy)
        );
    }
}
