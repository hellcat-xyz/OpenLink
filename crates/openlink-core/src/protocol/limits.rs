//! Numeric limits from specification §3, §4, §6 and §11.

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

/// Largest sequence number or timestamp in M4 messages: 2^53 - 1, exact in every JSON parser.
pub const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

/// Maximum length of an opaque id (notification key, group, icon id, transfer id).
pub const MAX_OPAQUE_ID_LEN: usize = 64;

/// Maximum length of an Android package name.
pub const MAX_PACKAGE_LEN: usize = 255;

/// Maximum `notification.app_name` length, in UTF-8 bytes.
pub const MAX_APP_NAME_LEN: usize = 64;

/// Maximum `notification.title` length, in UTF-8 bytes.
pub const MAX_NOTIFICATION_TITLE_LEN: usize = 256;

/// Maximum `notification.text` length, in UTF-8 bytes.
pub const MAX_NOTIFICATION_TEXT_LEN: usize = 1024;

/// Maximum `notification.big_text` length, in UTF-8 bytes.
pub const MAX_NOTIFICATION_BIG_TEXT_LEN: usize = 4096;

/// Maximum notifications in one `notification_snapshot` part.
pub const MAX_SNAPSHOT_ITEMS: usize = 32;

/// Maximum number of parts of one snapshot (`part` is `0..MAX_SNAPSHOT_PARTS`).
pub const MAX_SNAPSHOT_PARTS: u64 = 16;

/// Maximum active notifications a phone mirrors and a PC keeps per device.
pub const MAX_NOTIFICATIONS: usize = 200;

/// Maximum PNG size of a `notification_icon`, in bytes.
pub const MAX_ICON_BYTES: usize = 16_384;

/// Maximum icon width and height, in pixels.
pub const MAX_ICON_DIMENSION: u32 = 128;

/// Maximum clipboard text, in UTF-8 bytes (64 KiB).
pub const MAX_CLIPBOARD_TEXT_LEN: usize = 65_536;

/// Maximum `file_offer` file name length, in UTF-8 bytes.
pub const MAX_FILE_NAME_LEN: usize = 255;

/// Maximum number of files in one `file_offer`.
pub const MAX_OFFER_FILES: usize = 64;
