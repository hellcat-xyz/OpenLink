//! State of the M4 features on the PC: per-device authorization, mirrored notifications, app
//! icons and clipboard transfers. Pure data structures without I/O; the engine owns them inside
//! its state lock and enforces authorization before touching them.

pub mod clipboard;
pub mod ext;
pub mod icons;
pub mod notifications;
pub mod permissions;

pub use permissions::{DevicePermissions, Effective, PeerSupport};
