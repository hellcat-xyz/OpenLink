//! Feature messages of Milestone 4: feature authorization state, notification mirroring and
//! clipboard text (specification §11.4–§11.6). Types validate their limits on construction.

use std::fmt;

use super::limits;
use super::messages::BoundedString;

/// Capability of [`super::Message::FeatureState`].
pub const CAP_FEATURES: &str = "features";
/// Capability of the `notification_*` messages.
pub const CAP_NOTIFICATIONS: &str = "notifications";
/// Capability of the `clipboard_*` messages.
pub const CAP_CLIPBOARD: &str = "clipboard";

/// An opaque identifier: 1–64 characters from `[A-Za-z0-9_-]`. Used for notification keys,
/// group keys, icon ids and clipboard transfer ids, so they are safe in logs, DOM attributes and
/// file names and carry no peer-chosen markup.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OpaqueId(String);

/// A value is not a valid [`OpaqueId`] or [`PackageName`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid identifier")]
pub struct InvalidId;

impl OpaqueId {
    /// Validates length and alphabet.
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidId> {
        let value = value.into();
        let ok = (1..=limits::MAX_OPAQUE_ID_LEN).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if ok { Ok(Self(value)) } else { Err(InvalidId) }
    }

    /// The identifier.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for OpaqueId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An Android package name: 1–255 characters from `[A-Za-z0-9_.]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PackageName(String);

impl PackageName {
    /// Validates length and alphabet.
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidId> {
        let value = value.into();
        let ok = (1..=limits::MAX_PACKAGE_LEN).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.');
        if ok { Ok(Self(value)) } else { Err(InvalidId) }
    }

    /// The package name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PackageName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `notification.app_name`.
pub type AppName = BoundedString<1, { limits::MAX_APP_NAME_LEN }>;
/// `notification.title`.
pub type NotificationTitle = BoundedString<0, { limits::MAX_NOTIFICATION_TITLE_LEN }>;
/// `notification.text`.
pub type NotificationText = BoundedString<0, { limits::MAX_NOTIFICATION_TEXT_LEN }>;
/// `notification.big_text`.
pub type NotificationBigText = BoundedString<0, { limits::MAX_NOTIFICATION_BIG_TEXT_LEN }>;
/// `notification.category`, kept verbatim.
pub type NotificationCategory = BoundedString<1, { limits::KIND_LEN.1 }>;

/// The phone's notification-listener access, reported in `feature_state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotificationAccess {
    /// The user granted notification access and the listener is connected.
    Granted,
    /// Notification access is not granted (never, denied or revoked).
    NotGranted,
    /// Access is granted but Android has not bound (or has unbound) the listener.
    Disconnected,
    /// A value this version does not know.
    Unknown,
}

impl NotificationAccess {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Granted => "granted",
            Self::NotGranted => "not_granted",
            Self::Disconnected => "disconnected",
            Self::Unknown => "unknown",
        }
    }

    /// Parses a wire value with the `unknown` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "granted" => Self::Granted,
            "not_granted" => Self::NotGranted,
            "disconnected" => Self::Disconnected,
            _ => Self::Unknown,
        }
    }
}

/// The sender's own policy for this peer (§11.4). Every flag defaults to `false` until the peer's
/// first `feature_state` arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct FeatureState {
    /// The sender will send its notifications.
    pub notifications_send: bool,
    /// The sender accepts notifications.
    pub notifications_receive: bool,
    /// The sender may ask the peer to dismiss notifications.
    pub dismiss_send: bool,
    /// The sender accepts dismissal requests.
    pub dismiss_receive: bool,
    /// The sender may send clipboard text.
    pub clipboard_send: bool,
    /// The sender accepts clipboard text.
    pub clipboard_receive: bool,
    /// The sender may send files (§11.7). Absent on the wire means `false`.
    pub files_send: bool,
    /// The sender accepts file offers (§11.7). Absent on the wire means `false`.
    pub files_receive: bool,
    /// The sender may send notification replies (v0.2). Absent on the wire means `false`.
    pub reply_send: bool,
    /// The sender accepts notification replies.
    pub reply_receive: bool,
    /// The sender shares media sessions (phone).
    pub media_send: bool,
    /// The sender accepts media sessions and may control them (PC).
    pub media_receive: bool,
    /// The sender may ring the peer (PC).
    pub ring_send: bool,
    /// The sender accepts ring requests (phone).
    pub ring_receive: bool,
    /// The sender shares its screen (phone).
    pub screen_send: bool,
    /// The sender accepts screen sharing (PC).
    pub screen_receive: bool,
    /// Phone allows requests for a camera session (fresh consent is still required).
    pub webcam_send: bool,
    /// PC accepts authorized webcam video.
    pub webcam_receive: bool,
    /// Available capture modes for both camera facings (?11.13).
    pub webcam_modes: Option<u32>,
    /// Supported camera adjustments, three bits per facing.
    pub webcam_controls: Option<u8>,
    /// The phone has granted access to its authorized photos and videos.
    pub gallery_send: bool,
    /// Phone only: notification-listener access.
    pub notification_access: Option<NotificationAccess>,
}

/// One mirrored notification (§11.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationItem {
    /// Opaque key, stable for the notification's lifetime on the phone.
    pub key: OpaqueId,
    /// The phone's event sequence number of this version of the notification.
    pub seq: u64,
    /// Package of the posting app.
    pub package: PackageName,
    /// The app's user-visible name.
    pub app_name: AppName,
    /// Title, possibly empty.
    pub title: NotificationTitle,
    /// Text, possibly empty.
    pub text: NotificationText,
    /// Expanded text, when the app provides one that differs from `text`.
    pub big_text: Option<NotificationBigText>,
    /// When the notification was posted, ms since the epoch (phone clock).
    pub posted_ms: u64,
    /// Android category, kept verbatim.
    pub category: Option<NotificationCategory>,
    /// Opaque group key.
    pub group: Option<OpaqueId>,
    /// Whether the user can dismiss it (not ongoing, clearable).
    pub dismissible: bool,
    /// The phone withheld the content under its privacy policy; `title`/`text` are generic.
    pub redacted: bool,
    /// Id of the app icon sent with `notification_icon`.
    pub icon: Option<OpaqueId>,
    /// Opaque reply id of this revision, present only while a reply is possible (v0.2).
    pub reply: Option<OpaqueId>,
}

/// One part of a full active-notification snapshot (§11.5.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationSnapshot {
    /// Snapshot number, increasing per session.
    pub snapshot: u32,
    /// Part index, starting at 0.
    pub part: u8,
    /// Whether this is the final part.
    pub last: bool,
    /// The phone's sequence number when the snapshot was taken.
    pub as_of: u64,
    /// Notifications in this part.
    pub items: Vec<NotificationItem>,
}

/// An app icon (§11.5.4). `png` passed the decoder's signature and dimension checks; receivers
/// still decode it fully before showing it.
#[derive(Clone, PartialEq, Eq)]
pub struct NotificationIcon {
    /// Icon id referenced by `NotificationItem::icon`.
    pub icon: OpaqueId,
    /// PNG bytes, at most [`limits::MAX_ICON_BYTES`].
    pub png: Vec<u8>,
    /// Width from the PNG header.
    pub width: u32,
    /// Height from the PNG header.
    pub height: u32,
}

impl fmt::Debug for NotificationIcon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NotificationIcon")
            .field("icon", &self.icon)
            .field("bytes", &self.png.len())
            .finish()
    }
}

/// `notification_dismiss_result.result`. Unknown wire values decode as `Failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DismissResult {
    /// The phone cancelled the notification.
    Dismissed,
    /// No such notification (already removed or never mirrored).
    NotFound,
    /// Ongoing or not clearable.
    NotDismissible,
    /// Remote dismissal is not allowed on the phone.
    NotPermitted,
    /// Anything else, including a timeout seen by the PC.
    Failed,
}

impl DismissResult {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dismissed => "dismissed",
            Self::NotFound => "not_found",
            Self::NotDismissible => "not_dismissible",
            Self::NotPermitted => "not_permitted",
            Self::Failed => "failed",
        }
    }

    /// Parses a wire value with the `failed` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "dismissed" => Self::Dismissed,
            "not_found" => Self::NotFound,
            "not_dismissible" => Self::NotDismissible,
            "not_permitted" => Self::NotPermitted,
            _ => Self::Failed,
        }
    }
}

/// Clipboard text: 1–65,536 UTF-8 bytes without U+0000 (§11.6).
pub type ClipText = BoundedString<1, { limits::MAX_CLIPBOARD_TEXT_LEN }>;

/// How a clipboard transfer started. Unknown wire values decode as `Manual`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipOrigin {
    /// The user sent it explicitly.
    Manual,
    /// Automatic sharing of a local copy, enabled by the user.
    Automatic,
    /// The Android share sheet.
    Share,
}

impl ClipOrigin {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Automatic => "automatic",
            Self::Share => "share",
        }
    }

    /// Parses a wire value with the `manual` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "automatic" => Self::Automatic,
            "share" => Self::Share,
            _ => Self::Manual,
        }
    }
}

/// A clipboard text transfer.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardText {
    /// Random transfer id, unique per sender.
    pub transfer: OpaqueId,
    /// The text, inert.
    pub text: ClipText,
    /// The source marked it sensitive (password manager, `EXTRA_IS_SENSITIVE`, user choice).
    pub sensitive: bool,
    /// How it started.
    pub origin: ClipOrigin,
    /// Sender's sequence number, increasing per sender.
    pub seq: u64,
}

impl fmt::Debug for ClipboardText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print clipboard contents.
        f.debug_struct("ClipboardText")
            .field("transfer", &self.transfer)
            .field("bytes", &self.text.as_str().len())
            .field("sensitive", &self.sensitive)
            .field("origin", &self.origin)
            .field("seq", &self.seq)
            .finish()
    }
}

/// `clipboard_ack.status`. Unknown wire values decode as `Rejected`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipStatus {
    /// Received and kept for the user to copy.
    Delivered,
    /// Written to the receiver's clipboard.
    Applied,
    /// Not accepted; see the reason.
    Rejected,
}

impl ClipStatus {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Delivered => "delivered",
            Self::Applied => "applied",
            Self::Rejected => "rejected",
        }
    }

    /// Parses a wire value with the `rejected` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "delivered" => Self::Delivered,
            "applied" => Self::Applied,
            _ => Self::Rejected,
        }
    }
}

/// `clipboard_ack.reason`. Unknown wire values decode as `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipReason {
    /// The receiver does not accept clipboard text from this device.
    NotPermitted,
    /// Larger than the receiver accepts.
    TooLarge,
    /// Marked sensitive and the receiver does not take sensitive text.
    Sensitive,
    /// The transfer id was already received.
    Duplicate,
    /// The receiver cannot take more right now.
    Busy,
    /// Anything else.
    Other,
}

impl ClipReason {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotPermitted => "not_permitted",
            Self::TooLarge => "too_large",
            Self::Sensitive => "sensitive",
            Self::Duplicate => "duplicate",
            Self::Busy => "busy",
            Self::Other => "other",
        }
    }

    /// Parses a wire value with the `other` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "not_permitted" => Self::NotPermitted,
            "too_large" => Self::TooLarge,
            "sensitive" => Self::Sensitive,
            "duplicate" => Self::Duplicate,
            "busy" => Self::Busy,
            _ => Self::Other,
        }
    }
}

/// Reads width and height from a PNG signature and IHDR chunk. `None` if `bytes` does not start
/// like a PNG file. Only the header is inspected; receivers decode the whole image before use.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let header = bytes.get(..24)?;
    if header[..8] != SIGNATURE || &header[8..16] != b"\0\0\0\x0dIHDR" {
        return None;
    }
    let width = u32::from_be_bytes(header[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(header[20..24].try_into().ok()?);
    Some((width, height))
}
