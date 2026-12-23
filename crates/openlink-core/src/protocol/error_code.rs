use std::fmt;

/// Protocol error codes (specification §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// Frame length 0, payload not strict UTF-8 JSON, or not an object.
    MalformedFrame,
    /// Frame length above the applicable maximum.
    FrameTooLarge,
    /// Envelope or body violates the specification.
    MalformedMessage,
    /// Unknown message type.
    UnsupportedMessage,
    /// `hello.protocol` mismatch.
    UnsupportedVersion,
    /// Message not allowed in the current connection state.
    InvalidState,
    /// Peer lacks the per-device permission (M4).
    NotPermitted,
    /// Pairing proof invalid or window closed (M2).
    PairingFailed,
    /// Another pairing attempt is in progress (M2).
    Busy,
    /// The receiver failed for its own reasons. Also the fallback for unknown codes.
    Internal,
}

impl ErrorCode {
    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MalformedFrame => "malformed_frame",
            Self::FrameTooLarge => "frame_too_large",
            Self::MalformedMessage => "malformed_message",
            Self::UnsupportedMessage => "unsupported_message",
            Self::UnsupportedVersion => "unsupported_version",
            Self::InvalidState => "invalid_state",
            Self::NotPermitted => "not_permitted",
            Self::PairingFailed => "pairing_failed",
            Self::Busy => "busy",
            Self::Internal => "internal",
        }
    }

    /// Parses a wire value. Unknown codes map to [`ErrorCode::Internal`] (specification §6.1).
    pub fn from_wire(value: &str) -> Self {
        match value {
            "malformed_frame" => Self::MalformedFrame,
            "frame_too_large" => Self::FrameTooLarge,
            "malformed_message" => Self::MalformedMessage,
            "unsupported_message" => Self::UnsupportedMessage,
            "unsupported_version" => Self::UnsupportedVersion,
            "invalid_state" => Self::InvalidState,
            "not_permitted" => Self::NotPermitted,
            "pairing_failed" => Self::PairingFailed,
            "busy" => Self::Busy,
            _ => Self::Internal,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
