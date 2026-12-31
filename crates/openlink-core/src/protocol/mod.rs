//! Protocol v1 wire format: framing, envelope, messages and decoding rules.
//!
//! Decoding is split into two phases (specification §4, ARCHITECTURE §4.3):
//! the payload is first parsed into a generic JSON tree and the envelope is checked, then the body
//! of a known message type is mapped to a typed value. [`decode`] applies the connection-state
//! rules on top, so callers get exactly the error code and fatality the specification requires.

mod decode;
mod encode;
mod envelope;
mod error_code;
mod ext;
mod features;
mod features_decode;
mod features_encode;
mod files;
mod files_codec;
mod frame;
mod json_check;
pub mod limits;
mod messages;
mod screen;
mod webcam;
pub use webcam::CAP_WEBCAM;

/// Read-only browsing of the Android device's authorized media collection.
pub const CAP_GALLERY: &str = "gallery";
/// Browsing explicitly shared local document trees.
pub const CAP_EXPLORER: &str = "explorer";
/// Checked suffix transfers within a document lease.
pub const CAP_EXPLORER_RESUME: &str = "explorer_resume";
pub mod screen_frame;

pub use decode::{ConnState, DecodeError, decode};
pub use encode::{encode, encode_value};
pub use envelope::{Envelope, MessageId};
pub use error_code::ErrorCode;
pub use ext::{
    CAP_MEDIA, CAP_REPLIES, CAP_RING, MAX_ARTWORK_BYTES, MAX_ARTWORK_DIMENSION, MAX_MEDIA_SESSIONS,
    MAX_REPLY_LEN, MAX_RING_SECONDS, MediaAction, MediaActions, MediaArtwork, MediaResult,
    MediaSession, MediaState, MediaText, PlaybackState, ReplyResult, ReplyText, RingPhase,
    RingReason,
};
pub use features::{
    AppName, CAP_CLIPBOARD, CAP_FEATURES, CAP_NOTIFICATIONS, ClipOrigin, ClipReason, ClipStatus,
    ClipText, ClipboardText, DismissResult, FeatureState, InvalidId, NotificationAccess,
    NotificationBigText, NotificationCategory, NotificationIcon, NotificationItem,
    NotificationSnapshot, NotificationText, NotificationTitle, OpaqueId, PackageName,
    png_dimensions,
};
pub use files::{
    CAP_FILES, FileCancelReason, FileOffer, FileRejectReason, Key16, OfferedFile, WireFileName,
};
pub use frame::{FrameCodec, FrameError};
pub use messages::{
    AppVersion, Battery, BoundedString, CAP_BATTERY, CAP_DEVICE_INFO, Capabilities, Capability,
    DeviceInfo, DeviceKind, DeviceName, DeviceText, ErrorBody, Goodbye, GoodbyeReason, Hello,
    Message, OsVersion, PairRejectReason, Platform, PowerSource, StringLimitError,
};
pub use screen::{
    CAP_SCREEN, EncoderName, ScreenControl, ScreenPhase, ScreenQuality, ScreenReason, ScreenStart,
    ScreenStatus,
};
