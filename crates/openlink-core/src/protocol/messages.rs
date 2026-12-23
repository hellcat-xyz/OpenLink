use std::collections::HashSet;
use std::fmt;

use super::error_code::ErrorCode;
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

/// All message types defined for M1.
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
        }
    }
}
