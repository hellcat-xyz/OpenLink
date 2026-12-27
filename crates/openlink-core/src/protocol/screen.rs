//! Messages of v0.3 screen mirroring (specification §11.11). The video itself travels on a
//! separate `openlink-screen/1` connection ([`super::screen_frame`]); these JSON messages only
//! request, describe, adjust and end a stream. Every message belongs to the `screen` capability.

use serde_json::{Map, Value};

use super::decode::{BodyResult, bounded, object_or_empty, required_str};
use super::error_code::ErrorCode;
use super::files::Key16;
use super::messages::{BoundedString, Message, Platform};

/// Capability of `screen_*` and of `openlink-screen/1` connections.
pub const CAP_SCREEN: &str = "screen";
/// Smallest and largest requested short side, in pixels.
pub const SHORT_SIDE: (u64, u64) = (144, 2160);
/// Largest frame rate.
pub const MAX_FPS: u64 = 60;
/// Smallest and largest bitrate, in bits per second.
pub const BITRATE: (u64, u64) = (100_000, 50_000_000);
/// Largest video width or height reported or streamed.
pub const MAX_DIMENSION: u64 = 4096;

const MALFORMED: ErrorCode = ErrorCode::MalformedMessage;

/// Encoder name reported by the phone (for display only).
pub type EncoderName = BoundedString<1, 64>;

/// Requested quality: an upper bound, never a promise. The phone may deliver less.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScreenQuality {
    /// Upper bound of the shorter video side, in pixels (no upscaling).
    pub short_side: u16,
    /// Upper bound of the frame rate.
    pub fps: u8,
    /// Target bitrate in bits per second; the phone adapts below it.
    pub bitrate: u32,
}

/// `screen_start` (PC → phone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenStart {
    /// Stream id chosen by the PC.
    pub stream: Key16,
    /// Single-use token for the `openlink-screen/1` connection.
    pub token: Key16,
    /// Requested quality.
    pub quality: ScreenQuality,
}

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
    /// Progress of a stream as reported by the phone.
    ScreenPhase {
        Waiting = "waiting", Starting = "starting", Streaming = "streaming",
        Unknown = "unknown"; fallback Unknown
    }
}

wire_enum! {
    /// Why a stream ended.
    ScreenReason {
        Denied = "denied", StoppedLocal = "stopped_local", StoppedRemote = "stopped_remote",
        EndedBySystem = "ended_by_system", Revoked = "revoked", Disconnected = "disconnected",
        Timeout = "timeout", EncoderFailed = "encoder_failed", Network = "network",
        Busy = "busy", Unsupported = "unsupported", Failed = "failed"; fallback Failed
    }
}

/// `screen_status` (phone → PC). The video fields describe what the encoder actually delivers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenStatus {
    /// The stream.
    pub stream: Key16,
    /// Progress.
    pub phase: ScreenPhase,
    /// Encoded width and height.
    pub size: Option<(u16, u16)>,
    /// Configured frame-rate bound.
    pub fps: Option<u8>,
    /// Current encoder bitrate (after adaptation).
    pub bitrate: Option<u32>,
    /// Encoder name.
    pub encoder: Option<EncoderName>,
    /// Whether the encoder is hardware accelerated, as reported by Android.
    pub hardware: Option<bool>,
}

/// `screen_control` (PC → phone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenControl {
    /// The stream.
    pub stream: Key16,
    /// Send an IDR frame with codec configuration as soon as possible.
    pub keyframe: bool,
    /// New quality bounds.
    pub quality: Option<ScreenQuality>,
}

fn key(obj: &Map<String, Value>, name: &'static str) -> BodyResult<Key16> {
    Key16::from_wire(required_str(obj, name)?).ok_or((MALFORMED, name))
}

fn int(obj: &Map<String, Value>, key: &'static str, (min, max): (u64, u64)) -> BodyResult<u64> {
    obj.get(key)
        .and_then(Value::as_u64)
        .filter(|n| (min..=max).contains(n))
        .ok_or((MALFORMED, key))
}

fn opt_int(
    obj: &Map<String, Value>,
    key: &'static str,
    range: (u64, u64),
) -> BodyResult<Option<u64>> {
    match obj.get(key) {
        None => Ok(None),
        Some(_) => int(obj, key, range).map(Some),
    }
}

fn enum_str<'a>(obj: &'a Map<String, Value>, name: &'static str) -> BodyResult<&'a str> {
    let text = required_str(obj, name)?;
    let _: Platform = bounded(text, name)?;
    Ok(text)
}

fn narrow<T: TryFrom<u64>>(value: u64, key: &'static str) -> BodyResult<T> {
    T::try_from(value).map_err(|_| (MALFORMED, key))
}

fn quality(obj: &Map<String, Value>) -> BodyResult<ScreenQuality> {
    Ok(ScreenQuality {
        short_side: narrow(int(obj, "short_side", SHORT_SIDE)?, "short_side")?,
        fps: narrow(int(obj, "fps", (1, MAX_FPS))?, "fps")?,
        bitrate: narrow(int(obj, "bitrate", BITRATE)?, "bitrate")?,
    })
}

fn put_quality(o: &mut Map<String, Value>, q: &ScreenQuality) {
    o.insert("short_side".into(), q.short_side.into());
    o.insert("fps".into(), q.fps.into());
    o.insert("bitrate".into(), q.bitrate.into());
}

pub(super) fn decode_screen_start(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::ScreenStart(Box::new(ScreenStart {
        stream: key(obj, "stream")?,
        token: key(obj, "token")?,
        quality: quality(obj)?,
    })))
}

pub(super) fn decode_screen_status(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let dim = (2, MAX_DIMENSION);
    let width = opt_int(obj, "width", dim)?;
    let height = opt_int(obj, "height", dim)?;
    let size = match (width, height) {
        (Some(w), Some(h)) => Some((narrow(w, "width")?, narrow(h, "height")?)),
        (None, None) => None,
        _ => return Err((MALFORMED, "width")),
    };
    let encoder = match obj.get("encoder") {
        None => None,
        Some(v) => Some(bounded(
            v.as_str().ok_or((MALFORMED, "encoder"))?,
            "encoder",
        )?),
    };
    let hardware = match obj.get("hardware") {
        None => None,
        Some(v) => Some(v.as_bool().ok_or((MALFORMED, "hardware"))?),
    };
    Ok(Message::ScreenStatus(Box::new(ScreenStatus {
        stream: key(obj, "stream")?,
        phase: ScreenPhase::from_wire(enum_str(obj, "state")?),
        size,
        fps: opt_int(obj, "fps", (1, MAX_FPS))?
            .map(|n| narrow(n, "fps"))
            .transpose()?,
        bitrate: opt_int(obj, "bitrate", BITRATE)?
            .map(|n| narrow(n, "bitrate"))
            .transpose()?,
        encoder,
        hardware,
    })))
}

pub(super) fn decode_screen_control(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let keyframe = match obj.get("keyframe") {
        None => false,
        Some(v) => v.as_bool().ok_or((MALFORMED, "keyframe"))?,
    };
    // Quality fields come as a complete set or not at all.
    let quality = match (obj.get("short_side"), obj.get("fps"), obj.get("bitrate")) {
        (None, None, None) => None,
        _ => Some(quality(obj)?),
    };
    Ok(Message::ScreenControl(Box::new(ScreenControl {
        stream: key(obj, "stream")?,
        keyframe,
        quality,
    })))
}

pub(super) fn decode_screen_stop(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::ScreenStop {
        stream: key(obj, "stream")?,
        reason: ScreenReason::from_wire(enum_str(obj, "reason")?),
    })
}

/// The body of a screen message, or `Err(())` for any other message.
pub(super) fn body(message: &Message) -> Result<Option<Value>, ()> {
    let mut o = Map::new();
    match message {
        Message::ScreenStart(s) => {
            o.insert("stream".into(), s.stream.to_wire().into());
            o.insert("token".into(), s.token.to_wire().into());
            put_quality(&mut o, &s.quality);
        }
        Message::ScreenStatus(s) => {
            o.insert("stream".into(), s.stream.to_wire().into());
            o.insert("state".into(), s.phase.as_str().into());
            if let Some((w, h)) = s.size {
                o.insert("width".into(), w.into());
                o.insert("height".into(), h.into());
            }
            if let Some(fps) = s.fps {
                o.insert("fps".into(), fps.into());
            }
            if let Some(b) = s.bitrate {
                o.insert("bitrate".into(), b.into());
            }
            if let Some(e) = &s.encoder {
                o.insert("encoder".into(), e.as_str().into());
            }
            if let Some(h) = s.hardware {
                o.insert("hardware".into(), h.into());
            }
        }
        Message::ScreenControl(c) => {
            o.insert("stream".into(), c.stream.to_wire().into());
            if c.keyframe {
                o.insert("keyframe".into(), true.into());
            }
            if let Some(q) = &c.quality {
                put_quality(&mut o, q);
            }
        }
        Message::ScreenStop { stream, reason } => {
            o.insert("stream".into(), stream.to_wire().into());
            o.insert("reason".into(), reason.as_str().into());
        }
        _ => return Err(()),
    }
    Ok(Some(Value::Object(o)))
}
