//! Numeric limits from specification §3, §4 and §6.

/// Major protocol version implemented by this crate.
pub const PROTOCOL_VERSION: u64 = 1;

/// Maximum payload length of any frame (1 MiB).
pub const MAX_FRAME_LEN: usize = 1_048_576;

/// Maximum payload length of the first frame on a connection (64 KiB).
pub const MAX_FIRST_FRAME_LEN: usize = 65_536;

/// Maximum nesting depth of JSON objects and arrays in a payload.
pub const MAX_JSON_DEPTH: usize = 32;

/// Maximum length of the envelope `type` field, in bytes.
pub const MAX_TYPE_LEN: usize = 64;

/// `hello.app_version` length range, in UTF-8 bytes.
pub const APP_VERSION_LEN: (usize, usize) = (1, 32);

/// `hello.device_name` length range, in UTF-8 bytes.
pub const DEVICE_NAME_LEN: (usize, usize) = (1, 63);

/// `hello.device_kind` and `hello.platform` length range, in UTF-8 bytes.
pub const KIND_LEN: (usize, usize) = (1, 32);

/// Maximum number of entries in `hello.capabilities`.
pub const MAX_CAPABILITIES: usize = 64;

/// Length range of a single capability name, in UTF-8 bytes.
pub const CAPABILITY_LEN: (usize, usize) = (1, 64);

/// Maximum length of `error.message`, in UTF-8 bytes.
pub const MAX_ERROR_MESSAGE_LEN: usize = 512;

/// Maximum length of `device_info.model` and `device_info.manufacturer`, in UTF-8 bytes.
pub const DEVICE_TEXT_LEN: usize = 64;

/// Maximum `device_info.api_level`.
pub const MAX_API_LEVEL: u64 = 1000;
