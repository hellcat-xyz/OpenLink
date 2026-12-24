//! File transfer (specification §11.7): name sanitization, the binary data stream and the
//! per-device transfer table. The engine owns the control messages and the data connections.

pub mod book;
pub mod names;
pub mod stream;

/// Maximum files in one transfer (one `file_offer`).
pub const MAX_FILES_PER_TRANSFER: usize = crate::protocol::limits::MAX_OFFER_FILES;
