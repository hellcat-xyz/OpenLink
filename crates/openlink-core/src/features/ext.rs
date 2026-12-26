//! PC-side state of notification replies, media sessions and ring phone (v0.2). Pure logic
//! without I/O; the engine owns the locking, authorization and sending.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use crate::protocol::{
    MAX_RING_SECONDS, MediaAction, MediaArtwork, MediaResult, MediaState, OpaqueId, ReplyResult,
    RingPhase, RingReason,
};

/// A reply or media request without an answer fails after this long. A reply is then shown as
/// uncertain and is never retried automatically.
pub const REQUEST_TIMEOUT_MS: u64 = 15_000;
/// Minimum interval between ring requests.
pub const RING_MIN_INTERVAL_MS: u64 = 2_000;
const MAX_PENDING: usize = 8;
const MAX_USED_REPLIES: usize = 64;
const MAX_ARTWORKS: usize = 16;
const MAX_REPLY_STATUSES: usize = 32;

/// Why a PC-side request was refused before sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RefusedExt {
    /// The notification, session or reply id is not current.
    #[error("stale or unknown target")]
    Stale,
    /// A request for this target is already waiting for its answer.
    #[error("a request is already pending")]
    Pending,
    /// The reply id was already used.
    #[error("already submitted")]
    Replayed,
    /// Too many requests are waiting.
    #[error("too many pending requests")]
    Busy,
    /// The session does not support the operation.
    #[error("not supported by the media session")]
    Unsupported,
    /// Sent too soon after the previous request.
    #[error("rate limited")]
    RateLimited,
}

/// What the UI shows for the latest reply to one notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyStatus {
    /// Sent, no answer yet.
    Pending,
    /// The phone's answer.
    Done(ReplyResult),
}

/// Ring state as last reported by the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingView {
    /// Reported phase.
    pub phase: RingPhase,
    /// Why it ended or is suppressed.
    pub reason: Option<RingReason>,
    /// PC clock (ms) when the ring ends, while ringing.
    pub ends_ms: Option<u64>,
    /// A request or stop waits for the phone's answer.
    pub pending: bool,
}

impl Default for RingView {
    fn default() -> Self {
        Self {
            phase: RingPhase::Idle,
            reason: None,
            ends_ms: None,
            pending: false,
        }
    }
}

/// Shared view of one device's media sessions.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MediaView {
    /// Latest state from the phone, `None` before the first one.
    pub state: Option<Arc<MediaState>>,
    /// PC clock (ms) when `state` arrived, the base for local progress extrapolation.
    pub received_ms: u64,
    /// Result of the latest control request.
    pub last_result: Option<MediaResult>,
    /// Increases when artwork arrives.
    pub artwork_revision: u64,
}

/// Per-device state of the v0.2 features.
#[derive(Debug, Default)]
pub struct ExtState {
    pending_replies: HashMap<u32, (OpaqueId, u64)>,
    used_replies: VecDeque<OpaqueId>,
    statuses: HashMap<OpaqueId, ReplyStatus>,
    media: MediaView,
    artworks: HashMap<OpaqueId, Arc<[u8]>>,
    pending_media: HashMap<u32, u64>,
    ring: RingView,
    ring_request: u32,
    last_ring_ms: u64,
    next_request: u32,
}

impl ExtState {
    fn request_id(&mut self) -> u32 {
        self.next_request = self.next_request.wrapping_add(1).max(1);
        self.next_request
    }

    /// Registers a reply and returns its request number. `current` is the reply id of the
    /// notification's current revision, if any.
    pub fn begin_reply(
        &mut self,
        key: &OpaqueId,
        reply: &OpaqueId,
        current: Option<&OpaqueId>,
        now: u64,
    ) -> Result<u32, RefusedExt> {
        if current != Some(reply) {
            return Err(RefusedExt::Stale);
        }
        if self.used_replies.contains(reply) {
            return Err(RefusedExt::Replayed);
        }
        if matches!(self.statuses.get(key), Some(ReplyStatus::Pending)) {
            return Err(RefusedExt::Pending);
        }
        if self.pending_replies.len() >= MAX_PENDING {
            return Err(RefusedExt::Busy);
        }
        if self.used_replies.len() >= MAX_USED_REPLIES {
            self.used_replies.pop_front();
        }
        self.used_replies.push_back(reply.clone());
        if self.statuses.len() >= MAX_REPLY_STATUSES {
            self.statuses
                .retain(|_, s| matches!(s, ReplyStatus::Pending));
        }
        let request = self.request_id();
        self.pending_replies.insert(request, (key.clone(), now));
        self.statuses.insert(key.clone(), ReplyStatus::Pending);
        Ok(request)
    }

    /// Withdraws a reply that could not be queued; the reply id stays used only if it was sent.
    pub fn abort_reply(&mut self, request: u32, reply: &OpaqueId) {
        if let Some((key, _)) = self.pending_replies.remove(&request) {
            self.statuses.remove(&key);
        }
        self.used_replies.retain(|r| r != reply);
    }

    /// Applies the phone's answer. Answers that match no pending request are ignored, so a
    /// replayed or spoofed result changes nothing.
    pub fn reply_result(&mut self, request: u32, key: &OpaqueId, result: ReplyResult) -> bool {
        match self.pending_replies.get(&request) {
            Some((k, _)) if k == key => {
                self.pending_replies.remove(&request);
                self.statuses.insert(key.clone(), ReplyStatus::Done(result));
                true
            }
            _ => false,
        }
    }

    /// The reply status of a notification.
    pub fn reply_status(&self, key: &OpaqueId) -> Option<ReplyStatus> {
        self.statuses.get(key).copied()
    }

    /// Replies without an answer become `uncertain`.
    pub fn expire(&mut self, now: u64) -> bool {
        let mut changed = false;
        let expired: Vec<u32> = self
            .pending_replies
            .iter()
            .filter(|(_, (_, at))| now.saturating_sub(*at) >= REQUEST_TIMEOUT_MS)
            .map(|(r, _)| *r)
            .collect();
        for request in expired {
            if let Some((key, _)) = self.pending_replies.remove(&request) {
                self.statuses
                    .insert(key, ReplyStatus::Done(ReplyResult::Uncertain));
                changed = true;
            }
        }
        let before = self.pending_media.len();
        self.pending_media
            .retain(|_, at| now.saturating_sub(*at) < REQUEST_TIMEOUT_MS);
        changed |= before != self.pending_media.len();
        if self.ring.pending && self.ring_request != 0 && self.ring.ends_ms.is_none() {
            // Answer to a ring request or stop never arrived.
            if now.saturating_sub(self.last_ring_ms) >= REQUEST_TIMEOUT_MS {
                self.ring.pending = false;
                self.ring.phase = RingPhase::Failed;
                self.ring.reason = Some(RingReason::Error);
                changed = true;
            }
        }
        if self.ring.phase == RingPhase::Ringing
            && self.ring.ends_ms.is_some_and(|end| now >= end + 3_000)
        {
            // The phone's final state is overdue: do not keep showing a countdown.
            self.ring = RingView::default();
            changed = true;
        }
        changed
    }

    /// Forgets reply state (permission revoked or session ended).
    pub fn clear_replies(&mut self) {
        self.pending_replies.clear();
        self.used_replies.clear();
        self.statuses.clear();
    }

    /// Stores a media state from the phone and drops artwork no session references.
    pub fn media_state(&mut self, state: MediaState, now: u64) -> bool {
        if self
            .media
            .state
            .as_ref()
            .is_some_and(|s| s.rev >= state.rev)
        {
            return false;
        }
        self.artworks.retain(|id, _| {
            state
                .sessions
                .iter()
                .any(|s| s.artwork.as_ref() == Some(id))
        });
        self.media.state = Some(Arc::new(state));
        self.media.received_ms = now;
        self.media.artwork_revision += 1;
        true
    }

    /// Stores artwork the current state references; anything else is discarded.
    pub fn artwork(&mut self, art: &MediaArtwork) -> bool {
        let wanted = self.media.state.as_ref().is_some_and(|s| {
            s.sessions
                .iter()
                .any(|session| session.artwork.as_ref() == Some(&art.art))
        });
        if !wanted || (self.artworks.len() >= MAX_ARTWORKS && !self.artworks.contains_key(&art.art))
        {
            return false;
        }
        self.artworks
            .insert(art.art.clone(), Arc::from(art.png.as_slice()));
        self.media.artwork_revision += 1;
        true
    }

    /// Artwork bytes by id.
    pub fn artwork_bytes(&self, art: &str) -> Option<Arc<[u8]>> {
        OpaqueId::new(art)
            .ok()
            .and_then(|id| self.artworks.get(&id).cloned())
    }

    /// Validates a media control request against the session's advertised operations.
    pub fn begin_media(
        &mut self,
        session: &OpaqueId,
        action: MediaAction,
        now: u64,
    ) -> Result<u32, RefusedExt> {
        let state = self.media.state.as_ref().ok_or(RefusedExt::Stale)?;
        let found = state
            .sessions
            .iter()
            .find(|s| &s.id == session)
            .ok_or(RefusedExt::Stale)?;
        if !found.actions.allows(action) {
            return Err(RefusedExt::Unsupported);
        }
        if self.pending_media.len() >= MAX_PENDING {
            return Err(RefusedExt::Busy);
        }
        let request = self.request_id();
        self.pending_media.insert(request, now);
        Ok(request)
    }

    /// Withdraws a media request that could not be queued.
    pub fn abort_media(&mut self, request: u32) {
        self.pending_media.remove(&request);
    }

    /// Applies a media control answer; unknown requests are ignored.
    pub fn media_result(&mut self, request: u32, result: MediaResult) -> bool {
        if self.pending_media.remove(&request).is_none() {
            return false;
        }
        self.media.last_result = Some(result);
        true
    }

    /// The media view.
    pub fn media_view(&self) -> &MediaView {
        &self.media
    }

    /// Drops all media state and retained artwork.
    pub fn clear_media(&mut self) {
        self.media = MediaView::default();
        self.artworks = HashMap::new();
        self.pending_media.clear();
    }

    /// Starts a ring request. Only one ring exists at a time and requests are rate limited.
    pub fn begin_ring(&mut self, seconds: u64, now: u64) -> Result<(u32, u8), RefusedExt> {
        if now.saturating_sub(self.last_ring_ms) < RING_MIN_INTERVAL_MS {
            return Err(RefusedExt::RateLimited);
        }
        if self.ring.pending || self.ring.phase == RingPhase::Ringing {
            return Err(RefusedExt::Pending);
        }
        let seconds = seconds.clamp(1, MAX_RING_SECONDS);
        let request = self.request_id();
        self.ring_request = request;
        self.last_ring_ms = now;
        self.ring = RingView {
            pending: true,
            ..RingView::default()
        };
        Ok((request, u8::try_from(seconds).unwrap_or(30)))
    }

    /// Starts a stop request.
    pub fn begin_stop(&mut self, now: u64) -> u32 {
        let request = self.request_id();
        self.ring_request = request;
        self.last_ring_ms = now;
        self.ring.pending = true;
        request
    }

    /// Applies the phone's actual ring state.
    pub fn ring_state(
        &mut self,
        phase: RingPhase,
        remaining_s: Option<u8>,
        reason: Option<RingReason>,
        now: u64,
    ) -> bool {
        let next = RingView {
            phase,
            reason,
            ends_ms: (phase == RingPhase::Ringing)
                .then(|| now + u64::from(remaining_s.unwrap_or(0)) * 1_000),
            pending: false,
        };
        let changed = next != self.ring;
        self.ring = next;
        changed
    }

    /// The ring view.
    pub fn ring_view(&self) -> RingView {
        self.ring
    }

    /// Forgets ring state (the phone stops when its session ends).
    pub fn clear_ring(&mut self) {
        self.ring = RingView::default();
    }

    /// Whether any timer needs [`ExtState::expire`].
    pub fn needs_tick(&self) -> bool {
        !self.pending_replies.is_empty()
            || !self.pending_media.is_empty()
            || self.ring.pending
            || self.ring.ends_ms.is_some()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::protocol::{BoundedString, MediaActions, MediaSession, PlaybackState};

    fn id(s: &str) -> OpaqueId {
        OpaqueId::new(s).unwrap()
    }

    fn state(rev: u64, art: Option<&str>, actions: MediaActions) -> MediaState {
        MediaState {
            rev,
            sessions: vec![MediaSession {
                id: id("s1"),
                app_name: BoundedString::new("Player").unwrap(),
                title: BoundedString::new("T").unwrap(),
                artist: BoundedString::new("A").unwrap(),
                album: BoundedString::new("").unwrap(),
                state: PlaybackState::Playing,
                position_ms: Some(0),
                duration_ms: Some(1000),
                updated_ms: 0,
                speed_permille: 1000,
                actions,
                artwork: art.map(id),
                icon: None,
            }],
        }
    }

    #[test]
    fn reply_is_bound_to_current_revision_and_single_use() {
        let mut e = ExtState::default();
        let (k, r1, r2) = (id("k"), id("r1"), id("r2"));
        assert_eq!(e.begin_reply(&k, &r1, Some(&r2), 0), Err(RefusedExt::Stale));
        assert_eq!(e.begin_reply(&k, &r1, None, 0), Err(RefusedExt::Stale));
        let req = e.begin_reply(&k, &r1, Some(&r1), 0).unwrap();
        assert_eq!(
            e.begin_reply(&k, &r1, Some(&r1), 1),
            Err(RefusedExt::Replayed)
        );
        // A spoofed result (wrong key or request) is ignored.
        assert!(!e.reply_result(req, &id("other"), ReplyResult::Submitted));
        assert!(!e.reply_result(req + 1, &k, ReplyResult::Submitted));
        assert!(e.reply_result(req, &k, ReplyResult::Submitted));
        assert!(!e.reply_result(req, &k, ReplyResult::Failed));
        assert_eq!(
            e.reply_status(&k),
            Some(ReplyStatus::Done(ReplyResult::Submitted))
        );
        // The next revision brings a new id.
        assert!(e.begin_reply(&k, &r2, Some(&r2), 2).is_ok());
    }

    #[test]
    fn unanswered_reply_becomes_uncertain_and_is_not_retried() {
        let mut e = ExtState::default();
        let (k, r) = (id("k"), id("r"));
        e.begin_reply(&k, &r, Some(&r), 0).unwrap();
        assert_eq!(
            e.begin_reply(&k, &r, Some(&r), 1),
            Err(RefusedExt::Replayed)
        );
        assert!(e.expire(REQUEST_TIMEOUT_MS));
        assert_eq!(
            e.reply_status(&k),
            Some(ReplyStatus::Done(ReplyResult::Uncertain))
        );
    }

    #[test]
    fn media_validates_session_actions_and_artwork() {
        let mut e = ExtState::default();
        let only_play = MediaActions {
            play: true,
            ..MediaActions::default()
        };
        assert_eq!(
            e.begin_media(&id("s1"), MediaAction::Play, 0),
            Err(RefusedExt::Stale)
        );
        assert!(e.media_state(state(2, Some("a1"), only_play), 5));
        // Older revisions are ignored.
        assert!(!e.media_state(state(1, None, only_play), 6));
        assert!(e.begin_media(&id("s1"), MediaAction::Play, 7).is_ok());
        assert_eq!(
            e.begin_media(&id("s1"), MediaAction::Next, 7),
            Err(RefusedExt::Unsupported)
        );
        assert_eq!(
            e.begin_media(&id("nope"), MediaAction::Play, 7),
            Err(RefusedExt::Stale)
        );
        // Unreferenced artwork is dropped.
        let art = |n: &str| MediaArtwork {
            art: id(n),
            png: vec![1, 2],
            width: 1,
            height: 1,
        };
        assert!(!e.artwork(&art("zzz")));
        assert!(e.artwork(&art("a1")));
        assert!(e.artwork_bytes("a1").is_some());
        // A replacement session without that artwork releases it.
        assert!(e.media_state(state(3, None, only_play), 8));
        assert!(e.artwork_bytes("a1").is_none());
        e.clear_media();
        assert!(e.media_view().state.is_none());
    }

    #[test]
    fn ring_is_rate_limited_single_and_follows_the_phone() {
        let mut e = ExtState::default();
        assert!(e.begin_ring(99, 10_000).is_ok());
        assert_eq!(e.begin_ring(5, 10_500), Err(RefusedExt::RateLimited));
        assert_eq!(e.begin_ring(5, 13_000), Err(RefusedExt::Pending));
        assert!(e.ring_state(RingPhase::Ringing, Some(30), None, 13_000));
        assert_eq!(e.begin_ring(5, 20_000), Err(RefusedExt::Pending));
        assert_eq!(e.ring_view().ends_ms, Some(43_000));
        assert!(e.ring_state(RingPhase::Idle, None, Some(RingReason::Timeout), 44_000));
        assert!(e.begin_ring(5, 50_000).is_ok());
        // Suppression is reported as such, not as ringing.
        e.ring_state(
            RingPhase::Suppressed,
            None,
            Some(RingReason::SilentMode),
            51_000,
        );
        assert_eq!(e.ring_view().phase, RingPhase::Suppressed);
    }
}
