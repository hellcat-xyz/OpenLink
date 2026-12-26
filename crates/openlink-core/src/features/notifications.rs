//! Mirrored notifications of one device on the PC (specification §11.5).
//!
//! Ordering: the phone numbers every notification event with an increasing `seq`. Within one
//! session the store applies an event only if it is newer than what it holds for that key
//! (including removals, remembered as bounded tombstones), so duplicates and out-of-order events
//! never overwrite newer state. A complete snapshot replaces the whole set; entries and removals
//! newer than the snapshot's `as_of` survive it. Entries from an earlier session are stale: they
//! are shown as such, never compared by `seq` (a restarted phone starts again at 1), and replaced
//! by the first snapshot of the new session.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use crate::protocol::limits::{MAX_NOTIFICATIONS, MAX_SNAPSHOT_PARTS};
use crate::protocol::{DismissResult, NotificationItem, NotificationSnapshot, OpaqueId};

/// Removals remembered per device, to reject delayed older events.
const MAX_TOMBSTONES: usize = 256;
/// Dismissal requests awaiting a result per device.
pub const MAX_PENDING_DISMISSALS: usize = 32;

/// State of a dismissal requested from this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DismissState {
    /// No request.
    None,
    /// Waiting for the phone's result.
    Pending,
    /// The phone dismissed it; its removal follows.
    Dismissed,
    /// The phone could not dismiss it.
    Failed(DismissResult),
}

/// One notification as the PC holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationEntry {
    /// The notification as last received.
    pub item: NotificationItem,
    /// Local receive time, ms since the epoch.
    pub received_ms: u64,
    /// Session epoch in which it was received.
    pub epoch: u64,
    /// Set when this version should raise a desktop alert; increases across the engine.
    pub alert: Option<u64>,
    /// The user saw it on this PC.
    pub seen: bool,
    /// The user hid it on this PC (it stays on the phone).
    pub hidden: bool,
    /// Remote dismissal state.
    pub dismiss: DismissState,
}

/// Snapshot assembly in progress.
#[derive(Debug)]
struct Assembly {
    snapshot: u32,
    next_part: u8,
    as_of: u64,
    items: Vec<NotificationItem>,
}

/// Why a snapshot part was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotProblem {
    /// A part arrived without its predecessors; a new snapshot is needed.
    OutOfOrder,
}

/// What an event changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    /// Nothing (stale, duplicate or unknown).
    Nothing,
    /// The visible set changed.
    Changed,
}

/// Mirrored notifications of one device.
#[derive(Debug, Default)]
pub struct NotificationStore {
    entries: BTreeMap<OpaqueId, Arc<NotificationEntry>>,
    tombstones: VecDeque<(OpaqueId, u64)>,
    assembly: Option<Assembly>,
    /// Current session epoch (incremented on every reset).
    epoch: u64,
    /// A complete snapshot of the current session was applied.
    synced: bool,
    dismissals: BTreeMap<u32, (OpaqueId, u64)>,
    next_request: u32,
}

impl NotificationStore {
    /// Entries ordered by key. Callers sort for display.
    pub fn entries(&self) -> impl Iterator<Item = &Arc<NotificationEntry>> {
        self.entries.values()
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether a complete snapshot of the current session was applied.
    pub fn synced(&self) -> bool {
        self.synced
    }

    /// Whether an entry is from the current session.
    pub fn is_current(&self, entry: &NotificationEntry) -> bool {
        entry.epoch == self.epoch
    }

    /// Entries the user has not seen or hidden, from the current session.
    pub fn unseen(&self) -> usize {
        self.entries
            .values()
            .filter(|e| e.epoch == self.epoch && !e.seen && !e.hidden)
            .count()
    }

    /// A new session (or the end of one): existing entries become stale, assembly, tombstones
    /// and pending dismissals are dropped. Returns the dismissals that were pending.
    pub fn reset_session(&mut self) -> Vec<(u32, OpaqueId)> {
        self.epoch += 1;
        self.synced = false;
        self.assembly = None;
        self.tombstones.clear();
        let pending: Vec<_> = std::mem::take(&mut self.dismissals)
            .into_iter()
            .map(|(request, (key, _))| (request, key))
            .collect();
        for (_, key) in &pending {
            self.update(key, |e| e.dismiss = DismissState::None);
        }
        pending
    }

    /// Removes everything (feature disabled, device forgotten).
    pub fn clear(&mut self) {
        let epoch = self.epoch + 1;
        *self = Self {
            epoch,
            next_request: self.next_request,
            ..Self::default()
        };
    }

    fn update(&mut self, key: &OpaqueId, f: impl FnOnce(&mut NotificationEntry)) -> bool {
        match self.entries.get_mut(key) {
            Some(entry) => {
                f(Arc::make_mut(entry));
                true
            }
            None => false,
        }
    }

    fn newest_known(&self, key: &OpaqueId) -> Option<u64> {
        let entry = self
            .entries
            .get(key)
            .filter(|e| e.epoch == self.epoch)
            .map(|e| e.item.seq);
        let tomb = self
            .tombstones
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, s)| *s)
            .max();
        entry.max(tomb)
    }

    fn bury(&mut self, key: OpaqueId, seq: u64) {
        if self.tombstones.len() == MAX_TOMBSTONES {
            self.tombstones.pop_front();
        }
        self.tombstones.push_back((key, seq));
    }

    /// Keeps at most [`MAX_NOTIFICATIONS`]: drops stale entries first, then the oldest.
    fn enforce_bound(&mut self) {
        while self.entries.len() > MAX_NOTIFICATIONS {
            let epoch = self.epoch;
            let victim = self
                .entries
                .iter()
                .min_by_key(|(_, e)| (e.epoch == epoch, e.item.posted_ms, e.item.seq))
                .map(|(k, _)| k.clone());
            match victim {
                Some(key) => {
                    self.entries.remove(&key);
                }
                None => break,
            }
        }
    }

    /// Applies `notification_posted`. `next_alert` is called only when this version alerts.
    pub fn posted(
        &mut self,
        item: NotificationItem,
        alert: bool,
        now_ms: u64,
        next_alert: impl FnOnce() -> u64,
    ) -> Applied {
        if self.newest_known(&item.key).is_some_and(|s| s >= item.seq) {
            return Applied::Nothing;
        }
        let previous = self
            .entries
            .get(&item.key)
            .filter(|e| e.epoch == self.epoch)
            .cloned();
        // An update alerts again only if the phone alerted and the visible content changed.
        let content_changed = previous.as_ref().is_none_or(|p| {
            p.item.title != item.title
                || p.item.text != item.text
                || p.item.big_text != item.big_text
        });
        let alerts = alert && self.synced && content_changed;
        let entry = NotificationEntry {
            received_ms: now_ms,
            epoch: self.epoch,
            alert: if alerts {
                Some(next_alert())
            } else {
                previous.as_ref().and_then(|p| p.alert)
            },
            seen: previous.as_ref().is_some_and(|p| p.seen) && !alerts,
            hidden: previous.as_ref().is_some_and(|p| p.hidden) && !alerts,
            dismiss: previous.as_ref().map_or(DismissState::None, |p| p.dismiss),
            item,
        };
        self.entries.insert(entry.item.key.clone(), Arc::new(entry));
        self.enforce_bound();
        Applied::Changed
    }

    /// Applies `notification_removed`.
    pub fn removed(&mut self, key: OpaqueId, seq: u64) -> Applied {
        if self.newest_known(&key).is_some_and(|s| s >= seq) {
            return Applied::Nothing;
        }
        let removed = self.entries.remove(&key).is_some();
        self.bury(key, seq);
        if removed {
            Applied::Changed
        } else {
            Applied::Nothing
        }
    }

    /// Applies one snapshot part. Returns `Ok(Changed)` when the final part replaced the set.
    pub fn snapshot_part(
        &mut self,
        part: NotificationSnapshot,
        now_ms: u64,
    ) -> Result<Applied, SnapshotProblem> {
        if part.part == 0 {
            self.assembly = Some(Assembly {
                snapshot: part.snapshot,
                next_part: 0,
                as_of: part.as_of,
                items: Vec::new(),
            });
        }
        let Some(assembly) = self.assembly.as_mut() else {
            return Err(SnapshotProblem::OutOfOrder);
        };
        if assembly.snapshot != part.snapshot
            || assembly.next_part != part.part
            || u64::from(part.part) >= MAX_SNAPSHOT_PARTS
        {
            self.assembly = None;
            return Err(SnapshotProblem::OutOfOrder);
        }
        assembly.next_part = part.part.saturating_add(1);
        let room = MAX_NOTIFICATIONS.saturating_sub(assembly.items.len());
        assembly.items.extend(part.items.into_iter().take(room));
        if !part.last {
            return Ok(Applied::Nothing);
        }
        let Some(assembly) = self.assembly.take() else {
            return Err(SnapshotProblem::OutOfOrder);
        };
        let epoch = self.epoch;
        let mut next: BTreeMap<OpaqueId, Arc<NotificationEntry>> = BTreeMap::new();
        for item in assembly.items {
            if next.get(&item.key).is_some_and(|e| e.item.seq >= item.seq) {
                continue;
            }
            // Keep local flags of notifications that persist across the snapshot.
            let previous = self.entries.get(&item.key);
            let entry = NotificationEntry {
                received_ms: previous.map_or(now_ms, |p| p.received_ms),
                epoch,
                alert: previous.and_then(|p| p.alert),
                seen: previous.is_some_and(|p| p.seen),
                hidden: previous.is_some_and(|p| p.hidden),
                dismiss: previous.map_or(DismissState::None, |p| p.dismiss),
                item,
            };
            next.insert(entry.item.key.clone(), Arc::new(entry));
        }
        // Events of this session newer than the snapshot win over it.
        for (key, entry) in &self.entries {
            if entry.epoch == epoch && entry.item.seq > assembly.as_of {
                next.insert(key.clone(), Arc::clone(entry));
            }
        }
        for (key, seq) in &self.tombstones {
            if *seq > assembly.as_of && next.get(key).is_some_and(|e| e.item.seq < *seq) {
                next.remove(key);
            }
        }
        self.entries = next;
        self.enforce_bound();
        self.synced = true;
        Ok(Applied::Changed)
    }

    /// Marks entries as seen; `None` marks all current ones.
    pub fn mark_seen(&mut self, keys: Option<&[OpaqueId]>) -> bool {
        let epoch = self.epoch;
        let mut changed = false;
        for (key, entry) in &mut self.entries {
            let selected = keys.is_none_or(|k| k.contains(key));
            if selected && !entry.seen && entry.epoch == epoch {
                Arc::make_mut(entry).seen = true;
                changed = true;
            }
        }
        changed
    }

    /// Hides one entry on this PC. The phone is not told.
    pub fn hide(&mut self, key: &OpaqueId) -> bool {
        self.update(key, |e| {
            e.hidden = true;
            e.seen = true;
        })
    }

    /// Starts a dismissal of a current, dismissible entry. Returns the request id.
    pub fn begin_dismiss(&mut self, key: &OpaqueId, now_ms: u64) -> Result<u32, DismissRefusal> {
        let entry = self.entries.get(key).ok_or(DismissRefusal::NotFound)?;
        if entry.epoch != self.epoch {
            return Err(DismissRefusal::Stale);
        }
        if !entry.item.dismissible {
            return Err(DismissRefusal::NotDismissible);
        }
        if entry.dismiss == DismissState::Pending {
            return Err(DismissRefusal::InProgress);
        }
        if self.dismissals.len() >= MAX_PENDING_DISMISSALS {
            return Err(DismissRefusal::Busy);
        }
        self.next_request = self.next_request.checked_add(1).unwrap_or(1);
        let request = self.next_request;
        self.dismissals.insert(request, (key.clone(), now_ms));
        self.update(key, |e| e.dismiss = DismissState::Pending);
        Ok(request)
    }

    /// Withdraws a request that could not be queued.
    pub fn abort_dismiss(&mut self, request: u32) {
        if let Some((key, _)) = self.dismissals.remove(&request) {
            self.update(&key, |e| e.dismiss = DismissState::None);
        }
    }

    /// Fails every pending dismissal (remote dismissal was turned off).
    pub fn cancel_dismissals(&mut self) -> bool {
        let pending = std::mem::take(&mut self.dismissals);
        for (key, _) in pending.values() {
            self.update(key, |e| {
                e.dismiss = DismissState::Failed(DismissResult::NotPermitted)
            });
        }
        !pending.is_empty()
    }

    /// Applies `notification_dismiss_result`. Results for unknown requests or a different key
    /// are ignored.
    pub fn dismiss_result(
        &mut self,
        request: u32,
        key: &OpaqueId,
        result: DismissResult,
    ) -> Applied {
        match self.dismissals.get(&request) {
            Some((k, _)) if k == key => {}
            _ => return Applied::Nothing,
        }
        self.dismissals.remove(&request);
        let state = match result {
            DismissResult::Dismissed => DismissState::Dismissed,
            DismissResult::NotFound => {
                // The phone no longer has it: drop it here too.
                self.entries.remove(key);
                return Applied::Changed;
            }
            other => DismissState::Failed(other),
        };
        if self.update(key, |e| e.dismiss = state) {
            Applied::Changed
        } else {
            Applied::Nothing
        }
    }

    /// Fails dismissals older than `timeout_ms`. Returns whether anything changed.
    pub fn expire_dismissals(&mut self, now_ms: u64, timeout_ms: u64) -> bool {
        let expired: Vec<u32> = self
            .dismissals
            .iter()
            .filter(|(_, (_, at))| now_ms.saturating_sub(*at) >= timeout_ms)
            .map(|(r, _)| *r)
            .collect();
        for request in &expired {
            if let Some((key, _)) = self.dismissals.remove(request) {
                self.update(&key, |e| {
                    e.dismiss = DismissState::Failed(DismissResult::Failed)
                });
            }
        }
        !expired.is_empty()
    }

    /// Whether any dismissal is pending.
    pub fn has_pending_dismissals(&self) -> bool {
        !self.dismissals.is_empty()
    }
}

/// Why a dismissal could not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DismissRefusal {
    /// The notification is not mirrored.
    #[error("the notification is no longer on the phone")]
    NotFound,
    /// From an earlier session; the phone is disconnected or not yet synchronized.
    #[error("the phone is not connected")]
    Stale,
    /// Ongoing or not clearable.
    #[error("this notification cannot be dismissed")]
    NotDismissible,
    /// Already requested.
    #[error("dismissal already requested")]
    InProgress,
    /// Too many requests waiting.
    #[error("too many dismissals are waiting")]
    Busy,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::protocol::{AppName, NotificationText, NotificationTitle, PackageName};

    fn id(s: &str) -> OpaqueId {
        OpaqueId::new(s).unwrap_or_else(|_| OpaqueId::new("x").unwrap_or_else(|_| unreachable!()))
    }

    fn item(key: &str, seq: u64, title: &str) -> NotificationItem {
        NotificationItem {
            key: id(key),
            seq,
            package: PackageName::new("org.example").unwrap_or_else(|_| unreachable!()),
            app_name: AppName::new("Example").unwrap_or_else(|_| unreachable!()),
            title: NotificationTitle::new(title).unwrap_or_else(|_| unreachable!()),
            text: NotificationText::new("").unwrap_or_else(|_| unreachable!()),
            big_text: None,
            posted_ms: seq,
            category: None,
            group: None,
            dismissible: true,
            redacted: false,
            icon: None,
            reply: None,
        }
    }

    fn snapshot(
        id: u32,
        part: u8,
        last: bool,
        as_of: u64,
        items: Vec<NotificationItem>,
    ) -> NotificationSnapshot {
        NotificationSnapshot {
            snapshot: id,
            part,
            last,
            as_of,
            items,
        }
    }

    fn keys(store: &NotificationStore) -> Vec<String> {
        store.entries().map(|e| e.item.key.to_string()).collect()
    }

    fn title(store: &NotificationStore, key: &str) -> Option<String> {
        store
            .entries()
            .find(|e| e.item.key.as_str() == key)
            .map(|e| e.item.title.to_string())
    }

    #[test]
    fn out_of_order_and_duplicate_updates_are_ignored() {
        let mut s = NotificationStore::default();
        let mut alerts = 0;
        assert_eq!(
            s.posted(item("a", 5, "new"), true, 0, || {
                alerts += 1;
                alerts
            }),
            Applied::Changed
        );
        assert_eq!(
            s.posted(item("a", 3, "old"), true, 0, || 99),
            Applied::Nothing
        );
        assert_eq!(
            s.posted(item("a", 5, "dup"), true, 0, || 99),
            Applied::Nothing
        );
        assert_eq!(title(&s, "a").as_deref(), Some("new"));
        // A removal followed by a delayed older post does not resurrect it.
        assert_eq!(s.removed(id("a"), 6), Applied::Changed);
        assert_eq!(
            s.posted(item("a", 4, "late"), true, 0, || 99),
            Applied::Nothing
        );
        assert!(s.is_empty());
        // A newer post after the removal is a new notification.
        assert_eq!(
            s.posted(item("a", 7, "again"), false, 0, || 99),
            Applied::Changed
        );
    }

    #[test]
    fn alerts_only_for_new_content_after_sync() {
        let mut s = NotificationStore::default();
        let mut n = 0;
        let mut next = || {
            n += 1;
            n
        };
        // Before the first snapshot nothing alerts (reconnect replay).
        s.posted(item("a", 1, "t"), true, 0, &mut next);
        assert_eq!(s.entries().next().and_then(|e| e.alert), None);
        assert_eq!(
            s.snapshot_part(snapshot(1, 0, true, 1, vec![item("a", 1, "t")]), 0),
            Ok(Applied::Changed)
        );
        assert_eq!(
            s.entries().next().and_then(|e| e.alert),
            None,
            "snapshot never alerts"
        );
        s.posted(item("b", 2, "hello"), true, 0, &mut next);
        let alert_b = s
            .entries()
            .find(|e| e.item.key.as_str() == "b")
            .and_then(|e| e.alert);
        assert_eq!(alert_b, Some(1));
        // Same content, newer seq: no new alert.
        s.posted(item("b", 3, "hello"), true, 0, &mut next);
        let again = s
            .entries()
            .find(|e| e.item.key.as_str() == "b")
            .and_then(|e| e.alert);
        assert_eq!(again, Some(1));
        // Silent update with new content: no new alert.
        s.posted(item("b", 4, "progress"), false, 0, &mut next);
        let silent = s
            .entries()
            .find(|e| e.item.key.as_str() == "b")
            .and_then(|e| e.alert);
        assert_eq!(silent, Some(1));
    }

    #[test]
    fn snapshot_reconciles_with_newer_events() {
        let mut s = NotificationStore::default();
        s.posted(item("old", 1, "o"), false, 0, || 1);
        // Snapshot taken at seq 10; while its parts travel, "c" is posted (11) and "a" removed (12).
        assert_eq!(
            s.snapshot_part(snapshot(2, 0, false, 10, vec![item("a", 9, "a")]), 0),
            Ok(Applied::Nothing)
        );
        s.posted(item("c", 11, "c"), false, 0, || 1);
        s.removed(id("a"), 12);
        assert_eq!(
            s.snapshot_part(snapshot(2, 1, true, 10, vec![item("b", 8, "b")]), 0),
            Ok(Applied::Changed)
        );
        // "old" is gone (not in the snapshot), "a" stays removed, "b" and "c" are present.
        assert_eq!(keys(&s), vec!["b", "c"]);
        assert!(s.synced());
    }

    #[test]
    fn incomplete_or_misordered_snapshots_are_refused() {
        let mut s = NotificationStore::default();
        s.posted(item("x", 1, "x"), false, 0, || 1);
        assert_eq!(
            s.snapshot_part(snapshot(1, 1, true, 0, vec![]), 0),
            Err(SnapshotProblem::OutOfOrder)
        );
        assert_eq!(
            s.snapshot_part(snapshot(1, 0, false, 0, vec![]), 0),
            Ok(Applied::Nothing)
        );
        assert_eq!(
            s.snapshot_part(snapshot(2, 1, true, 0, vec![]), 0),
            Err(SnapshotProblem::OutOfOrder)
        );
        // A new snapshot restarts cleanly; the old set stayed until it completed.
        assert_eq!(keys(&s), vec!["x"]);
        assert_eq!(
            s.snapshot_part(snapshot(3, 0, true, 5, vec![]), 0),
            Ok(Applied::Changed)
        );
        assert!(s.is_empty());
    }

    #[test]
    fn reconnect_marks_entries_stale_and_new_session_replaces_them() {
        let mut s = NotificationStore::default();
        s.snapshot_part(snapshot(1, 0, true, 50, vec![item("a", 50, "a")]), 0)
            .ok();
        s.mark_seen(None);
        s.reset_session();
        assert_eq!(s.unseen(), 0);
        assert!(!s.synced());
        let stale = s.entries().next().map(|e| s.is_current(e));
        assert_eq!(stale, Some(false));
        // A restarted phone numbers from 1 again; its events replace stale entries.
        assert_eq!(
            s.posted(item("a", 1, "fresh"), true, 0, || 1),
            Applied::Changed
        );
        assert_eq!(title(&s, "a").as_deref(), Some("fresh"));
        // The snapshot keeps local "seen" flags of persisting keys.
        s.snapshot_part(
            snapshot(
                1,
                0,
                true,
                1,
                vec![item("a", 1, "fresh"), item("b", 1, "b")],
            ),
            0,
        )
        .ok();
        assert_eq!(s.unseen(), 2, "a was re-posted after the reset, b is new");
    }

    #[test]
    fn bounded_entries_and_tombstones() {
        let mut s = NotificationStore::default();
        for i in 0..(MAX_NOTIFICATIONS as u64 + 50) {
            s.posted(item(&format!("k{i}"), i + 1, "t"), false, 0, || 1);
        }
        assert_eq!(s.len(), MAX_NOTIFICATIONS);
        for i in 0..1000u64 {
            s.removed(id(&format!("r{i}")), 10_000 + i);
        }
        assert!(s.tombstones.len() <= MAX_TOMBSTONES);
        let parts: Vec<_> = (0..300).map(|i| item(&format!("s{i}"), 1, "s")).collect();
        for (part, chunk) in (0u8..).zip(parts.chunks(32)) {
            let last = part == 9;
            s.snapshot_part(snapshot(9, part, last, 0, chunk.to_vec()), 0)
                .ok();
        }
        assert!(s.len() <= MAX_NOTIFICATIONS);
    }

    #[test]
    fn dismissal_lifecycle() {
        let mut s = NotificationStore::default();
        s.snapshot_part(
            snapshot(
                1,
                0,
                true,
                2,
                vec![
                    item("a", 1, "a"),
                    NotificationItem {
                        dismissible: false,
                        ..item("ongoing", 2, "o")
                    },
                ],
            ),
            0,
        )
        .ok();
        assert_eq!(
            s.begin_dismiss(&id("ongoing"), 0),
            Err(DismissRefusal::NotDismissible)
        );
        assert_eq!(
            s.begin_dismiss(&id("missing"), 0),
            Err(DismissRefusal::NotFound)
        );
        let request = s.begin_dismiss(&id("a"), 0).unwrap_or(0);
        assert_eq!(
            s.begin_dismiss(&id("a"), 0),
            Err(DismissRefusal::InProgress)
        );
        // A result for another key or request is ignored.
        assert_eq!(
            s.dismiss_result(request, &id("ongoing"), DismissResult::Dismissed),
            Applied::Nothing
        );
        assert_eq!(
            s.dismiss_result(request + 7, &id("a"), DismissResult::Dismissed),
            Applied::Nothing
        );
        assert_eq!(
            s.dismiss_result(request, &id("a"), DismissResult::Dismissed),
            Applied::Changed
        );
        // A repeated result for the same request is ignored.
        assert_eq!(
            s.dismiss_result(request, &id("a"), DismissResult::Dismissed),
            Applied::Nothing
        );
        // The removal follows.
        assert_eq!(s.removed(id("a"), 3), Applied::Changed);
        // Timeout and disconnect.
        s.posted(item("b", 4, "b"), false, 0, || 1);
        let r = s.begin_dismiss(&id("b"), 1_000).unwrap_or(0);
        assert!(s.has_pending_dismissals());
        assert!(s.expire_dismissals(20_000, 10_000));
        assert_eq!(
            s.dismiss_result(r, &id("b"), DismissResult::Dismissed),
            Applied::Nothing,
            "late result after timeout"
        );
        let _ = s.begin_dismiss(&id("b"), 0);
        assert_eq!(s.reset_session().len(), 1);
        assert_eq!(s.begin_dismiss(&id("b"), 0), Err(DismissRefusal::Stale));
    }
}
