//! File-transfer control messages (specification §11.7). File contents never travel in these
//! messages; they use a separate binary data connection (`openlink-file/1`, §11.7.3).

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use super::limits;
use super::messages::BoundedString;

/// Capability of the `file_*` messages.
pub const CAP_FILES: &str = "files";

/// A file name as the sender reports it: 1–255 UTF-8 bytes, untrusted. Receivers sanitize it
/// before it touches a file system.
pub type WireFileName = BoundedString<1, { limits::MAX_FILE_NAME_LEN }>;

/// 16 random bytes, base64url without padding (22 characters). Used for transfer ids and
/// data-connection tokens.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key16(pub [u8; 16]);

impl Key16 {
    /// Generates a random key using the operating system's secure random source.
    pub fn random() -> Option<Self> {
        use aws_lc_rs::rand::{SecureRandom, SystemRandom};
        let mut bytes = [0; 16];
        SystemRandom::new().fill(&mut bytes).ok()?;
        Some(Self(bytes))
    }

    /// Parses exactly 22 base64url characters that decode to 16 bytes in canonical form.
    pub fn from_wire(text: &str) -> Option<Self> {
        if text.len() != 22 {
            return None;
        }
        let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
        let array: [u8; 16] = bytes.try_into().ok()?;
        let key = Self(array);
        // Reject non-canonical trailing bits so that one key has exactly one spelling.
        (key.to_wire() == text).then_some(key)
    }

    /// The wire form.
    pub fn to_wire(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    /// A short, log-safe prefix.
    pub fn short(&self) -> String {
        self.to_wire().chars().take(6).collect()
    }
}

impl fmt::Debug for Key16 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key16({}…)", self.short())
    }
}

impl fmt::Display for Key16 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_wire())
    }
}

/// One file of an offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedFile {
    /// Untrusted name.
    pub name: WireFileName,
    /// Exact size in bytes, 0–2^53−1.
    pub size: u64,
}

/// `file_offer` (§11.7.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOffer {
    /// Transfer id chosen by the sender.
    pub transfer: Key16,
    /// 1–64 files, streamed in this order.
    pub files: Vec<OfferedFile>,
    /// PC → phone only: the token the phone presents on the data connection.
    pub token: Option<Key16>,
}

impl FileOffer {
    /// Sum of all sizes (checked to fit 2^53−1 by the decoder and by senders).
    pub fn total(&self) -> u64 {
        self.files
            .iter()
            .map(|f| f.size)
            .fold(0u64, u64::saturating_add)
    }
}

/// Why an offer was not accepted. Unknown wire values decode as `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileRejectReason {
    /// The user declined.
    Declined,
    /// Receiving files from this device is not allowed.
    NotPermitted,
    /// Too many transfers are waiting or running.
    Busy,
    /// The receiver cannot store files this large.
    TooLarge,
    /// Not enough free storage.
    NoSpace,
    /// Nobody decided in time.
    Timeout,
    /// Anything else.
    Other,
}

impl FileRejectReason {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Declined => "declined",
            Self::NotPermitted => "not_permitted",
            Self::Busy => "busy",
            Self::TooLarge => "too_large",
            Self::NoSpace => "no_space",
            Self::Timeout => "timeout",
            Self::Other => "other",
        }
    }

    /// Parses a wire value with the `other` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "declined" => Self::Declined,
            "not_permitted" => Self::NotPermitted,
            "busy" => Self::Busy,
            "too_large" => Self::TooLarge,
            "no_space" => Self::NoSpace,
            "timeout" => Self::Timeout,
            _ => Self::Other,
        }
    }
}

/// Why a transfer stopped. Unknown wire values decode as `Failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileCancelReason {
    /// A user cancelled it.
    Cancelled,
    /// Reading, writing or the connection failed.
    Failed,
    /// A SHA-256 digest or length did not match.
    Integrity,
    /// The data connection did not arrive or stalled.
    Timeout,
    /// The permission or trust was withdrawn.
    Revoked,
    /// The source file changed while it was being sent.
    SourceChanged,
    /// The receiver ran out of storage.
    NoSpace,
}

impl FileCancelReason {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
            Self::Integrity => "integrity",
            Self::Timeout => "timeout",
            Self::Revoked => "revoked",
            Self::SourceChanged => "source_changed",
            Self::NoSpace => "no_space",
        }
    }

    /// Parses a wire value with the `failed` fallback.
    pub fn from_wire(value: &str) -> Self {
        match value {
            "cancelled" => Self::Cancelled,
            "integrity" => Self::Integrity,
            "timeout" => Self::Timeout,
            "revoked" => Self::Revoked,
            "source_changed" => Self::SourceChanged,
            "no_space" => Self::NoSpace,
            _ => Self::Failed,
        }
    }
}
