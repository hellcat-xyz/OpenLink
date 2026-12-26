//! Messages of v0.2: notification replies, media controls and ring phone (specification A11.8 to
//! A11.10). Every flag and field is optional on the wire for older peers, and every message
//! belongs to a negotiated capability, so a v0.1 peer never receives one.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value, json};

use super::decode::{BodyResult, bounded, object_or_empty, required_str};
use super::error_code::ErrorCode;
use super::features::{OpaqueId, png_dimensions};
use super::limits::MAX_SAFE_INTEGER;
use super::messages::{BoundedString, Message};

/// Capability of `notification_reply*`.
pub const CAP_REPLIES: &str = "replies";
/// Capability of `media_*`.
pub const CAP_MEDIA: &str = "media";
/// Capability of `ring_*`.
pub const CAP_RING: &str = "ring";

/// Maximum reply text, in UTF-8 bytes.
pub const MAX_REPLY_LEN: usize = 1024;
/// Maximum media sessions in one `media_state`.
pub const MAX_MEDIA_SESSIONS: usize = 8;
/// Maximum media text field (title, artist, album, app), in UTF-8 bytes.
pub const MAX_MEDIA_TEXT_LEN: usize = 256;
/// Maximum PNG size of `media_artwork`, in bytes.
pub const MAX_ARTWORK_BYTES: usize = 98_304;
/// Maximum artwork width and height, in pixels.
pub const MAX_ARTWORK_DIMENSION: u32 = 256;
/// Longest ring duration, in seconds.
pub const MAX_RING_SECONDS: u64 = 30;

const MALFORMED: ErrorCode = ErrorCode::MalformedMessage;

/// Reply text: 1 to [`MAX_REPLY_LEN`] bytes.
pub type ReplyText = BoundedString<1, MAX_REPLY_LEN>;
/// A media text field.
pub type MediaText = BoundedString<0, MAX_MEDIA_TEXT_LEN>;

macro_rules! wire_enum {
    ($(#[$m:meta])* $name:ident { $($var:ident = $wire:literal),+ ; fallback $fb:ident }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $(#[doc = $wire] $var),+ }
        impl $name {
            /// Wire representation.
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$var => $wire),+ }
            }
            /// Parses a wire value; unknown values map to the fallback variant.
            pub fn from_wire(value: &str) -> Self {
                match value { $($wire => Self::$var,)+ _ => Self::$fb }
            }
        }
    };
}

wire_enum! {
    /// Outcome of `notification_reply_result`. `Submitted` means Android accepted the reply into
    /// the app's `PendingIntent`; it does not confirm delivery to the recipient.
    ReplyResult {
        Submitted = "submitted", Stale = "stale", NotFound = "not_found",
        NotPermitted = "not_permitted", Unavailable = "unavailable", Failed = "failed",
        Uncertain = "uncertain"; fallback Failed
    }
}

wire_enum! {
    /// Playback state of a media session.
    PlaybackState {
        Playing = "playing", Paused = "paused", Buffering = "buffering", Stopped = "stopped",
        Unknown = "unknown"; fallback Unknown
    }
}

wire_enum! {
    /// A transport operation the PC may request.
    MediaAction {
        Play = "play", Pause = "pause", Previous = "previous", Next = "next", Seek = "seek"
        ; fallback Pause
    }
}

wire_enum! {
    /// Outcome of `media_control_result`.
    MediaResult {
        Ok = "ok", NotFound = "not_found", Unsupported = "unsupported",
        NotPermitted = "not_permitted", Failed = "failed"; fallback Failed
    }
}

wire_enum! {
    /// State in `ring_state`. `Suppressed` means Android accepted the request but the phone
    /// cannot be expected to be audible (silent mode, Do Not Disturb, zero volume, no audio focus).
    RingPhase {
        Idle = "idle", Ringing = "ringing", Suppressed = "suppressed", Failed = "failed"
        ; fallback Failed
    }
}

wire_enum! {
    /// Why a ring ended or was suppressed.
    RingReason {
        Timeout = "timeout", StoppedRemote = "stopped_remote", StoppedLocal = "stopped_local",
        Revoked = "revoked", Disconnected = "disconnected", SilentMode = "silent_mode",
        DoNotDisturb = "do_not_disturb", VolumeZero = "volume_zero", FocusDenied = "focus_denied",
        RateLimited = "rate_limited", Unsupported = "unsupported", Error = "error"
        ; fallback Error
    }
}

/// Supported operations of one media session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct MediaActions {
    /// Play.
    pub play: bool,
    /// Pause.
    pub pause: bool,
    /// Previous track.
    pub previous: bool,
    /// Next track.
    pub next: bool,
    /// Seek to a position.
    pub seek: bool,
}

impl MediaActions {
    /// Whether `action` is supported.
    pub fn allows(self, action: MediaAction) -> bool {
        match action {
            MediaAction::Play => self.play,
            MediaAction::Pause => self.pause,
            MediaAction::Previous => self.previous,
            MediaAction::Next => self.next,
            MediaAction::Seek => self.seek,
        }
    }
}

/// One active media session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaSession {
    /// Opaque session id, assigned by the phone, never a package name.
    pub id: OpaqueId,
    /// Application name.
    pub app_name: BoundedString<0, 64>,
    /// Track title.
    pub title: MediaText,
    /// Artist.
    pub artist: MediaText,
    /// Album.
    pub album: MediaText,
    /// Playback state.
    pub state: PlaybackState,
    /// Authoritative position at `updated_ms`, if known.
    pub position_ms: Option<u64>,
    /// Track duration, if known.
    pub duration_ms: Option<u64>,
    /// Phone clock when `position_ms` was valid.
    pub updated_ms: u64,
    /// Playback speed in permille (1000 = normal).
    pub speed_permille: u16,
    /// Supported operations.
    pub actions: MediaActions,
    /// Id of the artwork sent with `media_artwork`.
    pub artwork: Option<OpaqueId>,
    /// Id of the app icon sent with `notification_icon`.
    pub icon: Option<OpaqueId>,
}

/// The complete set of active sessions. `rev` increases per phone session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaState {
    /// Revision.
    pub rev: u64,
    /// Active sessions, at most [`MAX_MEDIA_SESSIONS`].
    pub sessions: Vec<MediaSession>,
}

/// Album artwork. `png` passed signature and dimension checks.
#[derive(Clone, PartialEq, Eq)]
pub struct MediaArtwork {
    /// Content-derived id referenced by [`MediaSession::artwork`].
    pub art: OpaqueId,
    /// PNG bytes.
    pub png: Vec<u8>,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl std::fmt::Debug for MediaArtwork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MediaArtwork({} bytes)", self.png.len())
    }
}

fn int(obj: &Map<String, Value>, key: &'static str, min: u64, max: u64) -> BodyResult<u64> {
    obj.get(key)
        .and_then(Value::as_u64)
        .filter(|n| (min..=max).contains(n))
        .ok_or((MALFORMED, key))
}

fn opt_int(obj: &Map<String, Value>, key: &'static str, max: u64) -> BodyResult<Option<u64>> {
    match obj.get(key) {
        None => Ok(None),
        Some(_) => int(obj, key, 0, max).map(Some),
    }
}

fn request(obj: &Map<String, Value>) -> BodyResult<u32> {
    u32::try_from(int(obj, "request", 1, u64::from(u32::MAX))?).map_err(|_| (MALFORMED, "request"))
}

fn opaque(obj: &Map<String, Value>, key: &'static str) -> BodyResult<OpaqueId> {
    OpaqueId::new(required_str(obj, key)?).map_err(|_| (MALFORMED, key))
}

fn opt_opaque(obj: &Map<String, Value>, key: &'static str) -> BodyResult<Option<OpaqueId>> {
    match obj.get(key) {
        None => Ok(None),
        Some(_) => opaque(obj, key).map(Some),
    }
}

fn enum_str<'a>(obj: &'a Map<String, Value>, key: &'static str) -> BodyResult<&'a str> {
    let text = required_str(obj, key)?;
    let _: super::messages::Platform = bounded(text, key)?;
    Ok(text)
}

fn session(value: &Value) -> BodyResult<MediaSession> {
    let obj = value.as_object().ok_or((MALFORMED, "sessions"))?;
    let actions = match obj.get("actions") {
        Some(Value::Array(list)) if list.len() <= 8 => {
            let mut a = MediaActions::default();
            for entry in list {
                match entry.as_str() {
                    Some("play") => a.play = true,
                    Some("pause") => a.pause = true,
                    Some("previous") => a.previous = true,
                    Some("next") => a.next = true,
                    Some("seek") => a.seek = true,
                    Some(_) => {}
                    None => return Err((MALFORMED, "actions")),
                }
            }
            a
        }
        _ => return Err((MALFORMED, "actions")),
    };
    Ok(MediaSession {
        id: opaque(obj, "id")?,
        app_name: bounded(required_str(obj, "app_name")?, "app_name")?,
        title: bounded(required_str(obj, "title")?, "title")?,
        artist: bounded(required_str(obj, "artist")?, "artist")?,
        album: bounded(required_str(obj, "album")?, "album")?,
        state: PlaybackState::from_wire(enum_str(obj, "state")?),
        position_ms: opt_int(obj, "position_ms", MAX_SAFE_INTEGER)?,
        duration_ms: opt_int(obj, "duration_ms", MAX_SAFE_INTEGER)?,
        updated_ms: int(obj, "updated_ms", 0, MAX_SAFE_INTEGER)?,
        speed_permille: u16::try_from(int(obj, "speed", 0, 8000)?)
            .map_err(|_| (MALFORMED, "speed"))?,
        actions,
        artwork: opt_opaque(obj, "artwork")?,
        icon: opt_opaque(obj, "icon")?,
    })
}

fn session_value(s: &MediaSession) -> Value {
    let mut actions = Vec::new();
    for (on, name) in [
        (s.actions.play, "play"),
        (s.actions.pause, "pause"),
        (s.actions.previous, "previous"),
        (s.actions.next, "next"),
        (s.actions.seek, "seek"),
    ] {
        if on {
            actions.push(name);
        }
    }
    let mut o = Map::new();
    o.insert("id".into(), s.id.as_str().into());
    o.insert("app_name".into(), s.app_name.as_str().into());
    o.insert("title".into(), s.title.as_str().into());
    o.insert("artist".into(), s.artist.as_str().into());
    o.insert("album".into(), s.album.as_str().into());
    o.insert("state".into(), s.state.as_str().into());
    if let Some(p) = s.position_ms {
        o.insert("position_ms".into(), p.into());
    }
    if let Some(d) = s.duration_ms {
        o.insert("duration_ms".into(), d.into());
    }
    o.insert("updated_ms".into(), s.updated_ms.into());
    o.insert("speed".into(), s.speed_permille.into());
    o.insert("actions".into(), actions.into());
    if let Some(a) = &s.artwork {
        o.insert("artwork".into(), a.as_str().into());
    }
    if let Some(i) = &s.icon {
        o.insert("icon".into(), i.as_str().into());
    }
    Value::Object(o)
}

pub(super) fn decode_reply(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let text: ReplyText = bounded(required_str(obj, "text")?, "text")?;
    if text.as_str().contains('\0') || text.as_str().trim().is_empty() {
        return Err((MALFORMED, "text"));
    }
    Ok(Message::NotificationReply {
        request: request(obj)?,
        key: opaque(obj, "key")?,
        reply: opaque(obj, "reply")?,
        text,
    })
}

pub(super) fn decode_reply_result(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::NotificationReplyResult {
        request: request(obj)?,
        key: opaque(obj, "key")?,
        result: ReplyResult::from_wire(enum_str(obj, "result")?),
    })
}

pub(super) fn decode_media_state(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let sessions = match obj.get("sessions") {
        Some(Value::Array(list)) if list.len() <= MAX_MEDIA_SESSIONS => {
            list.iter().map(session).collect::<BodyResult<Vec<_>>>()?
        }
        _ => return Err((MALFORMED, "sessions")),
    };
    Ok(Message::MediaState(Box::new(MediaState {
        rev: int(obj, "rev", 1, MAX_SAFE_INTEGER)?,
        sessions,
    })))
}

pub(super) fn decode_media_artwork(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let art = opaque(obj, "art")?;
    let text = required_str(obj, "png")?;
    if text.is_empty() || text.len() > MAX_ARTWORK_BYTES.div_ceil(3) * 4 {
        return Err((MALFORMED, "png"));
    }
    let png = URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| (MALFORMED, "png"))?;
    if png.len() > MAX_ARTWORK_BYTES {
        return Err((MALFORMED, "png"));
    }
    let (width, height) = png_dimensions(&png).ok_or((MALFORMED, "png"))?;
    let ok = 1..=MAX_ARTWORK_DIMENSION;
    if !ok.contains(&width) || !ok.contains(&height) {
        return Err((MALFORMED, "png"));
    }
    Ok(Message::MediaArtwork(Box::new(MediaArtwork {
        art,
        png,
        width,
        height,
    })))
}

pub(super) fn decode_media_control(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let name = enum_str(obj, "action")?;
    let action = match name {
        "play" | "pause" | "previous" | "next" | "seek" => MediaAction::from_wire(name),
        _ => return Err((MALFORMED, "action")),
    };
    let position_ms = opt_int(obj, "position_ms", MAX_SAFE_INTEGER)?;
    // A seek needs a target and no other action carries one.
    if (action == MediaAction::Seek) != position_ms.is_some() {
        return Err((MALFORMED, "position_ms"));
    }
    Ok(Message::MediaControl {
        request: request(obj)?,
        session: opaque(obj, "session")?,
        action,
        position_ms,
    })
}

pub(super) fn decode_media_control_result(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::MediaControlResult {
        request: request(obj)?,
        session: opaque(obj, "session")?,
        result: MediaResult::from_wire(enum_str(obj, "result")?),
    })
}

pub(super) fn decode_ring_request(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::RingRequest {
        request: request(obj)?,
        seconds: u8::try_from(int(obj, "seconds", 1, MAX_RING_SECONDS)?)
            .map_err(|_| (MALFORMED, "seconds"))?,
    })
}

pub(super) fn decode_ring_stop(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::RingStop {
        request: request(obj)?,
    })
}

pub(super) fn decode_ring_state(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let reason = match obj.get("reason") {
        None => None,
        Some(_) => Some(RingReason::from_wire(enum_str(obj, "reason")?)),
    };
    Ok(Message::RingState {
        request: u32::try_from(int(obj, "request", 0, u64::from(u32::MAX))?)
            .map_err(|_| (MALFORMED, "request"))?,
        phase: RingPhase::from_wire(enum_str(obj, "state")?),
        remaining_s: match opt_int(obj, "remaining_s", MAX_RING_SECONDS)? {
            None => None,
            Some(n) => Some(u8::try_from(n).map_err(|_| (MALFORMED, "remaining_s"))?),
        },
        reason,
    })
}

/// The body of a v0.2 message, or `Err(())` for any other message.
pub(super) fn body(message: &Message) -> Result<Option<Value>, ()> {
    Ok(match message {
        Message::NotificationReply {
            request,
            key,
            reply,
            text,
        } => Some(json!({
            "request": request, "key": key.as_str(), "reply": reply.as_str(),
            "text": text.as_str(),
        })),
        Message::NotificationReplyResult {
            request,
            key,
            result,
        } => Some(json!({
            "request": request, "key": key.as_str(), "result": result.as_str(),
        })),
        Message::MediaState(state) => Some(json!({
            "rev": state.rev,
            "sessions": state.sessions.iter().map(session_value).collect::<Vec<_>>(),
        })),
        Message::MediaArtwork(art) => Some(json!({
            "art": art.art.as_str(), "png": URL_SAFE_NO_PAD.encode(&art.png),
        })),
        Message::MediaControl {
            request,
            session,
            action,
            position_ms,
        } => {
            let mut o = Map::new();
            o.insert("request".into(), (*request).into());
            o.insert("session".into(), session.as_str().into());
            o.insert("action".into(), action.as_str().into());
            if let Some(p) = position_ms {
                o.insert("position_ms".into(), (*p).into());
            }
            Some(Value::Object(o))
        }
        Message::MediaControlResult {
            request,
            session,
            result,
        } => Some(json!({
            "request": request, "session": session.as_str(), "result": result.as_str(),
        })),
        Message::RingRequest { request, seconds } => Some(json!({
            "request": request, "seconds": seconds,
        })),
        Message::RingStop { request } => Some(json!({ "request": request })),
        Message::RingState {
            request,
            phase,
            remaining_s,
            reason,
        } => {
            let mut o = Map::new();
            o.insert("request".into(), (*request).into());
            o.insert("state".into(), phase.as_str().into());
            if let Some(r) = remaining_s {
                o.insert("remaining_s".into(), (*r).into());
            }
            if let Some(r) = reason {
                o.insert("reason".into(), r.as_str().into());
            }
            Some(Value::Object(o))
        }
        _ => return Err(()),
    })
}
