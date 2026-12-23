//! OpenLink communication engine.
//!
//! The wire protocol is defined in `protocol/specification.md` at the repository root. This crate
//! has no dependency on Tauri or any UI layer so it can be tested headless and reused.
//!
//! - [`protocol`]: message types, framing and two-phase decoding (pure, no I/O).
//! - [`session`]: one connection's lifecycle over any async byte stream.
//! - `transport`: listeners and connection setup (M1: loopback-only plaintext TCP behind the
//!   `loopback-transport` feature).

#![forbid(unsafe_code)]

pub mod protocol;
pub mod session;

#[cfg(feature = "loopback-transport")]
pub mod transport;
