use std::collections::HashSet;
use std::fmt;

use super::error_code::ErrorCode;
use super::features::{
    CAP_CLIPBOARD, CAP_FEATURES, CAP_NOTIFICATIONS, ClipReason, ClipStatus, ClipboardText,
    DismissResult, FeatureState, NotificationIcon, NotificationItem, NotificationSnapshot,
    OpaqueId,
};
use super::files::{FileCancelReason, FileOffer, FileRejectReason, Key16};
use super::limits;

/// A string whose UTF-8 length is within `MIN..=MAX` bytes. Invalid values cannot be constructed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BoundedString<const MIN: usize, const MAX: usize>(String);

/// A string violated its byte-length limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("string of {len} bytes is outside {min}..={max}")]
pub struct StringLimitError {
    /// Actual length in bytes.
    pub len: usize,
    /// Minimum length in bytes.
    pub min: usize,
    /// Maximum length in bytes.
    pub max: usize,
}

impl<const MIN: usize, const MAX: usize> BoundedString<MIN, MAX> {
    /// Validates the byte length of `value`.
    pub fn new(value: impl Into<String>) -> Result<Self, StringLimitError> {
        let value = value.into();
        let len = value.len();
        if (MIN..=MAX).contains(&len) {
            Ok(Self(value))
        } else {
            Err(StringLimitError {
                len,
                min: MIN,
                max: MAX,
            })
        }
    }

    /// The validated string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<const MIN: usize, const MAX: usize> fmt::Display for BoundedString<MIN, MAX> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `hello.app_version`.
pub type AppVersion = BoundedString<{ limits::APP_VERSION_LEN.0 }, { limits::APP_VERSION_LEN.1 }>;
/// `hello.device_name`.
pub type DeviceName = BoundedString<{ limits::DEVICE_NAME_LEN.0 }, { limits::DEVICE_NAME_LEN.1 }>;
/// `hello.platform`, kept verbatim for display.
pub type Platform = BoundedString<{ limits::KIND_LEN.0 }, { limits::KIND_LEN.1 }>;
/// One capability name.
pub type Capability = BoundedString<{ limits::CAPABILITY_LEN.0 }, { limits::CAPABILITY_LEN.1 }>;
/// `error.message`.
pub type ErrorText = BoundedString<0, { limits::MAX_ERROR_MESSAGE_LEN }>;

/// `hello.device_kind`. Unknown wire values decode as [`DeviceKind::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    /// A desktop or laptop computer.
    Desktop,
    /// A phone.
    Phone,
    /// A tablet.
    Tablet,
    /// Any value this version does not know.
    Unknown,
}

impl DeviceKind {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Phone => "phone",
            Self::Tablet => "tablet",
            Self::Unknown => "unknown",
        }
    }

    /// Parses a wire value with the `unknown` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "desktop" => Self::Desktop,
            "phone" => Self::Phone,
            "tablet" => Self::Tablet,
            _ => Self::Unknown,
        }
    }
}

/// `hello.capabilities`: at most 64 unique names.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Capabilities(Vec<Capability>);

/// Capabilities violated the count or uniqueness rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CapabilitiesError {
    /// More than 64 entries.
    #[error("more than {} capabilities", limits::MAX_CAPABILITIES)]
    TooMany,
    /// The same name appears twice.
    #[error("duplicate capability")]
    Duplicate,
}

impl Capabilities {
    /// Validates count and uniqueness, keeping the given order.
    pub fn new(values: Vec<Capability>) -> Result<Self, CapabilitiesError> {
        if values.len() > limits::MAX_CAPABILITIES {
            return Err(CapabilitiesError::TooMany);
        }
        let mut seen = HashSet::with_capacity(values.len());
        if !values.iter().all(|c| seen.insert(c.as_str())) {
            return Err(CapabilitiesError::Duplicate);
        }
        Ok(Self(values))
    }

    /// The capability names in wire order.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(BoundedString::as_str)
    }

    /// Whether `name` is listed.
    pub fn contains(&self, name: &str) -> bool {
        self.iter().any(|c| c == name)
    }
}

/// The `hello` body. `protocol` is implied: a decoded `Hello` always has [`limits::PROTOCOL_VERSION`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    /// Sender's application version.
    pub app_version: AppVersion,
    /// User-visible device name.
    pub device_name: DeviceName,
    /// Kind of device.
    pub device_kind: DeviceKind,
    /// Platform name, kept verbatim.
    pub platform: Platform,
    /// Implemented capabilities.
    pub capabilities: Capabilities,
}

/// The `error` body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorBody {
    /// Error code; unknown codes decode as `internal`.
    pub code: ErrorCode,
    /// Diagnostic text for logs.
    pub message: Option<ErrorText>,
}

/// `goodbye.reason`. Unknown wire values decode as [`GoodbyeReason::Shutdown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GoodbyeReason {
    /// Normal close.
    Shutdown,
    /// No frame received within the idle timeout.
    IdleTimeout,
    /// The peer violated the protocol.
    ProtocolError,
    /// Major version mismatch.
    UnsupportedVersion,
    /// A newer session from the same device replaced this one.
    Replaced,
    /// The device was unpaired.
    Unpaired,
    /// The user disconnected this device; the phone does not reconnect automatically until its
    /// user asks (§5 step 6).
    Disconnected,
}

impl GoodbyeReason {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shutdown => "shutdown",
            Self::IdleTimeout => "idle_timeout",
            Self::ProtocolError => "protocol_error",
            Self::UnsupportedVersion => "unsupported_version",
            Self::Replaced => "replaced",
            Self::Unpaired => "unpaired",
            Self::Disconnected => "disconnected",
        }
    }

    /// Parses a wire value with the `shutdown` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "idle_timeout" => Self::IdleTimeout,
            "protocol_error" => Self::ProtocolError,
            "unsupported_version" => Self::UnsupportedVersion,
            "replaced" => Self::Replaced,
            "unpaired" => Self::Unpaired,
            "disconnected" => Self::Disconnected,
            _ => Self::Shutdown,
        }
    }
}

/// The `goodbye` body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Goodbye {
    /// Why the sender is closing.
    pub reason: GoodbyeReason,
}

/// All message types of protocol version 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// First message on every connection.
    Hello(Hello),
    /// Liveness probe.
    Ping,
    /// Answer to [`Message::Ping`].
    Pong,
    /// Problem report.
    Error(ErrorBody),
    /// Graceful close.
    Goodbye(Goodbye),
    /// Phone to PC on a pairing connection: proof of the pairing secret (§8.2).
    PairRequest {
        /// HMAC-SHA256 proof.
        proof: [u8; 32],
    },
    /// PC to phone after a valid proof: the nonce that completes the SAS input (§8.2).
    PairChallenge {
        /// 16 random bytes.
        nonce: [u8; 16],
    },
    /// PC to phone: the user accepted and the PC stored the phone (§8.3).
    PairAccepted,
    /// PC to phone: pairing did not complete.
    PairRejected {
        /// Why.
        reason: PairRejectReason,
    },
    /// Either side in a trusted session: remove me from your trust store (§9).
    Unpair,
    /// Phone to PC: device description (capability `device_info`, §11.2).
    DeviceInfo(DeviceInfo),
    /// Phone to PC: battery state (capability `battery`, §11.3).
    Battery(Battery),
    /// Both directions: the sender's feature policy for this peer (capability `features`, §11.4).
    FeatureState(FeatureState),
    /// PC to phone: send a full snapshot of the active notifications (§11.5.1).
    NotificationSnapshotRequest,
    /// Phone to PC: one part of a full snapshot (§11.5.2).
    NotificationSnapshot(Box<NotificationSnapshot>),
    /// Phone to PC: a notification was posted or updated (§11.5.3).
    NotificationPosted {
        /// The notification.
        item: Box<NotificationItem>,
        /// Whether the phone alerted the user for this version (new, not a silent update).
        alert: bool,
    },
    /// Phone to PC: a notification was removed (§11.5.3).
    NotificationRemoved {
        /// Its key.
        key: OpaqueId,
        /// The phone's sequence number of the removal.
        seq: u64,
    },
    /// Phone to PC: an app icon (§11.5.4).
    NotificationIcon(Box<NotificationIcon>),
    /// PC to phone: dismiss this notification on the phone (§11.5.5).
    NotificationDismiss {
        /// Correlates the result.
        request: u32,
        /// The notification.
        key: OpaqueId,
    },
    /// Phone to PC: outcome of a dismissal request.
    NotificationDismissResult {
        /// The request this answers.
        request: u32,
        /// The notification.
        key: OpaqueId,
        /// Outcome.
        result: DismissResult,
    },
    /// Both directions: clipboard text (§11.6).
    /// PC to phone: reply to a notification through its RemoteInput action (v0.2).
    NotificationReply {
        /// Correlates the result.
        request: u32,
        /// The notification.
        key: OpaqueId,
        /// The reply id advertised on the notification's current revision.
        reply: OpaqueId,
        /// Reply text.
        text: super::ext::ReplyText,
    },
    /// Phone to PC: outcome of a reply request.
    NotificationReplyResult {
        /// The request this answers.
        request: u32,
        /// The notification.
        key: OpaqueId,
        /// Outcome.
        result: super::ext::ReplyResult,
    },
    /// Phone to PC: the full set of active media sessions.
    MediaState(Box<super::ext::MediaState>),
    /// Phone to PC: album artwork.
    MediaArtwork(Box<super::ext::MediaArtwork>),
    /// PC to phone: a transport operation on one session.
    MediaControl {
        /// Correlates the result.
        request: u32,
        /// Opaque session id from media_state.
        session: OpaqueId,
        /// Operation.
        action: super::ext::MediaAction,
        /// Seek target, only with Seek.
        position_ms: Option<u64>,
    },
    /// Phone to PC: outcome of a media control request.
    MediaControlResult {
        /// The request this answers.
        request: u32,
        /// The session.
        session: OpaqueId,
        /// Outcome.
        result: super::ext::MediaResult,
    },
    /// PC to phone: ring the phone.
    RingRequest {
        /// Correlates `ring_state`.
        request: u32,
        /// Duration, 1 to 30 seconds.
        seconds: u8,
    },
    /// PC to phone: stop ringing.
    RingStop {
        /// Request number.
        request: u32,
    },
    /// Phone to PC: the actual ring state.
    RingState {
        /// The ring request it belongs to, 0 when none.
        request: u32,
        /// State.
        phase: super::ext::RingPhase,
        /// Seconds left while ringing.
        remaining_s: Option<u8>,
        /// Why it ended or was suppressed.
        reason: Option<super::ext::RingReason>,
    },
    /// Both directions: clipboard text (A11.6).
    ClipboardText(Box<ClipboardText>),
    /// Both directions: receipt, application or rejection of a clipboard transfer.
    ClipboardAck {
        /// The transfer.
        transfer: OpaqueId,
        /// What happened.
        status: ClipStatus,
        /// Why it was rejected.
        reason: Option<ClipReason>,
    },
    /// Both directions: an offer of files (§11.7.1).
    FileOffer(Box<FileOffer>),
    /// Both directions: the receiver's answer to an offer (§11.7.1).
    FileResponse {
        /// The transfer.
        transfer: Key16,
        /// Whether the receiver accepted.
        accepted: bool,
        /// Why not, when rejected.
        reason: Option<FileRejectReason>,
        /// PC → phone, when the PC accepted a phone's offer: the data-connection token.
        token: Option<Key16>,
    },
    /// Both directions: the transfer stopped (§11.7.2).
    FileCancel {
        /// The transfer.
        transfer: Key16,
        /// Why.
        reason: FileCancelReason,
    },
    /// PC to phone: open a scoped document connection.
    ExplorerOpen {
        /// Single use, bound to this control session.
        token: super::Key16,
    },
    /// Discard previous handles and listings.
    ExplorerReset,
    /// PC to phone: requests one authenticated gallery connection.
    GalleryOpen {
        /// Single-use token bound to the current control session.
        token: super::Key16,
    },
    /// Phone to PC: its authorized media collection changed.
    GalleryChanged {
        /// Android's grant changed and all previously visible media must be discarded.
        reset: bool,
    },
    /// PC to phone: asks the phone to share its screen (§11.11).
    ScreenStart(Box<super::screen::ScreenStart>),
    /// PC requests a camera session; the phone must obtain fresh consent.
    WebcamStart {
        /// Random stream identifier.
        stream: Key16,
        /// Single-use data connection token.
        token: Key16,
        /// Optional advertised camera mode, 0 through 8.
        mode: Option<u8>,
        /// Requested front (true) or rear camera.
        front: bool,
    },
    /// Phone approves this specific request on its registered control session.
    WebcamApproved {
        /// Stream identifier.
        stream: Key16,
    },
    /// Either side ends a specific webcam session.
    WebcamStop {
        /// Stream identifier.
        stream: Key16,
    },
    /// PC adjusts an approved camera session.
    WebcamAdjust {
        /// Stream identifier.
        stream: Key16,
        /// 0 zoom, 1 exposure compensation, 2 torch.
        control: u8,
        /// Normalized 0..1000; torch accepts only 0 or 1000.
        value: u16,
    },
    /// PC requests a fresh keyframe after dropping dependent frames.
    WebcamKeyframe {
        /// Stream identifier.
        stream: Key16,
    },
    /// Phone to PC: progress and actual video parameters of a stream.
    ScreenStatus(Box<super::screen::ScreenStatus>),
    /// PC to phone: keyframe request or quality change.
    ScreenControl(Box<super::screen::ScreenControl>),
    /// Both directions: the stream ended or must end.
    ScreenStop {
        /// The stream.
        stream: Key16,
        /// Why.
        reason: super::screen::ScreenReason,
    },
}

impl Message {
    /// Wire `type` value.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Hello(_) => "hello",
            Self::Ping => "ping",
            Self::Pong => "pong",
            Self::Error(_) => "error",
            Self::Goodbye(_) => "goodbye",
            Self::PairRequest { .. } => "pair_request",
            Self::PairChallenge { .. } => "pair_challenge",
            Self::PairAccepted => "pair_accepted",
            Self::PairRejected { .. } => "pair_rejected",
            Self::Unpair => "unpair",
            Self::DeviceInfo(_) => "device_info",
            Self::Battery(_) => "battery",
            Self::FeatureState(_) => "feature_state",
            Self::NotificationSnapshotRequest => "notification_snapshot_request",
            Self::NotificationSnapshot(_) => "notification_snapshot",
            Self::NotificationPosted { .. } => "notification_posted",
            Self::NotificationRemoved { .. } => "notification_removed",
            Self::NotificationIcon(_) => "notification_icon",
            Self::NotificationDismiss { .. } => "notification_dismiss",
            Self::NotificationDismissResult { .. } => "notification_dismiss_result",
            Self::NotificationReply { .. } => "notification_reply",
            Self::NotificationReplyResult { .. } => "notification_reply_result",
            Self::MediaState(_) => "media_state",
            Self::MediaArtwork(_) => "media_artwork",
            Self::MediaControl { .. } => "media_control",
            Self::MediaControlResult { .. } => "media_control_result",
            Self::RingRequest { .. } => "ring_request",
            Self::RingStop { .. } => "ring_stop",
            Self::RingState { .. } => "ring_state",
            Self::ClipboardText(_) => "clipboard_text",
            Self::ClipboardAck { .. } => "clipboard_ack",
            Self::FileOffer(_) => "file_offer",
            Self::FileResponse { .. } => "file_response",
            Self::FileCancel { .. } => "file_cancel",
            Self::ExplorerOpen { .. } => "explorer_open",
            Self::ExplorerReset => "explorer_reset",
            Self::GalleryOpen { .. } => "gallery_open",
            Self::GalleryChanged { .. } => "gallery_changed",
            Self::WebcamStart { .. } => "webcam_start",
            Self::WebcamApproved { .. } => "webcam_approved",
            Self::WebcamStop { .. } => "webcam_stop",
            Self::WebcamKeyframe { .. } => "webcam_keyframe",
            Self::WebcamAdjust { .. } => "webcam_adjust",
            Self::ScreenStart(_) => "screen_start",
            Self::ScreenStatus(_) => "screen_status",
            Self::ScreenControl(_) => "screen_control",
            Self::ScreenStop { .. } => "screen_stop",
        }
    }

    /// The capability a feature message belongs to, or `None` for core messages.
    pub fn capability(&self) -> Option<&'static str> {
        match self {
            Self::DeviceInfo(_) => Some(CAP_DEVICE_INFO),
            Self::Battery(_) => Some(CAP_BATTERY),
            Self::FeatureState(_) => Some(CAP_FEATURES),
            Self::NotificationSnapshotRequest
            | Self::NotificationSnapshot(_)
            | Self::NotificationPosted { .. }
            | Self::NotificationRemoved { .. }
            | Self::NotificationIcon(_)
            | Self::NotificationDismiss { .. }
            | Self::NotificationDismissResult { .. } => Some(CAP_NOTIFICATIONS),
            Self::NotificationReply { .. } | Self::NotificationReplyResult { .. } => {
                Some(super::ext::CAP_REPLIES)
            }
            Self::MediaState(_)
            | Self::MediaArtwork(_)
            | Self::MediaControl { .. }
            | Self::MediaControlResult { .. } => Some(super::ext::CAP_MEDIA),
            Self::RingRequest { .. } | Self::RingStop { .. } | Self::RingState { .. } => {
                Some(super::ext::CAP_RING)
            }
            Self::ClipboardText(_) | Self::ClipboardAck { .. } => Some(CAP_CLIPBOARD),
            Self::FileOffer(_) | Self::FileResponse { .. } | Self::FileCancel { .. } => {
                Some(super::files::CAP_FILES)
            }
            Self::ExplorerOpen { .. } | Self::ExplorerReset => Some(super::CAP_EXPLORER),
            Self::GalleryOpen { .. } | Self::GalleryChanged { .. } => Some(super::CAP_GALLERY),
            Self::WebcamStart { .. }
            | Self::WebcamApproved { .. }
            | Self::WebcamStop { .. }
            | Self::WebcamKeyframe { .. }
            | Self::WebcamAdjust { .. } => Some(super::CAP_WEBCAM),
            Self::ScreenStart(_)
            | Self::ScreenStatus(_)
            | Self::ScreenControl(_)
            | Self::ScreenStop { .. } => Some(super::screen::CAP_SCREEN),
            _ => None,
        }
    }

    /// Whether this is one of the pairing messages, which only pairing connections carry.
    pub fn is_pairing(&self) -> bool {
        matches!(
            self,
            Self::PairRequest { .. }
                | Self::PairChallenge { .. }
                | Self::PairAccepted
                | Self::PairRejected { .. }
        )
    }
}

/// Capability name of [`Message::DeviceInfo`].
pub const CAP_DEVICE_INFO: &str = "device_info";
/// Capability name of [`Message::Battery`].
pub const CAP_BATTERY: &str = "battery";

/// `pair_rejected.reason`. Unknown wire values decode as [`PairRejectReason::Internal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PairRejectReason {
    /// The user selected Reject.
    UserRejected,
    /// The user did not decide in time.
    Timeout,
    /// The pairing window closed or expired.
    WindowClosed,
    /// The PC failed, for example while writing its trust store.
    Internal,
}

impl PairRejectReason {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UserRejected => "user_rejected",
            Self::Timeout => "timeout",
            Self::WindowClosed => "window_closed",
            Self::Internal => "internal",
        }
    }

    /// Parses a wire value with the `internal` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "user_rejected" => Self::UserRejected,
            "timeout" => Self::Timeout,
            "window_closed" => Self::WindowClosed,
            _ => Self::Internal,
        }
    }
}

/// `device_info.model` and `device_info.manufacturer`.
pub type DeviceText = BoundedString<1, { limits::DEVICE_TEXT_LEN }>;
/// `device_info.os_version`.
pub type OsVersion = BoundedString<1, { limits::KIND_LEN.1 }>;

/// The `device_info` body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Model name, e.g. `SM-A266B`.
    pub model: DeviceText,
    /// Manufacturer, e.g. `samsung`.
    pub manufacturer: DeviceText,
    /// User-visible OS version, e.g. `17`.
    pub os_version: OsVersion,
    /// Android API level, if known.
    pub api_level: Option<u32>,
}

/// `battery.plugged`. Unknown wire values decode as [`PowerSource::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PowerSource {
    /// Running on battery.
    None,
    /// AC charger.
    Ac,
    /// USB.
    Usb,
    /// Wireless charger.
    Wireless,
    /// Dock.
    Dock,
    /// A value this version does not know.
    Unknown,
}

impl PowerSource {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Ac => "ac",
            Self::Usb => "usb",
            Self::Wireless => "wireless",
            Self::Dock => "dock",
            Self::Unknown => "unknown",
        }
    }

    /// Parses a wire value with the `unknown` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "none" => Self::None,
            "ac" => Self::Ac,
            "usb" => Self::Usb,
            "wireless" => Self::Wireless,
            "dock" => Self::Dock,
            _ => Self::Unknown,
        }
    }
}

/// The `battery` body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    /// Charge level, 0–100.
    pub level: u8,
    /// Whether the battery is charging (or full while plugged in).
    pub charging: bool,
    /// Power source.
    pub plugged: PowerSource,
}
