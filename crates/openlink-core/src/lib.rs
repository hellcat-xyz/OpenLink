//! OpenLink communication engine.
//!
//! The wire protocol is defined in `protocol/specification.md` at the repository root. This crate
//! has no dependency on Tauri or any UI layer so it can be tested headless and reused.
//!
//! - [`protocol`]: message types, framing and two-phase decoding (pure, no I/O).
//! - [`session`]: one connection's lifecycle over any async byte stream.
//! - [`transport`]: TLS 1.3 with pinned identities; loopback plaintext for tests only.
//! - [`identity`], [`trust`], [`pairing`], [`discovery`]: device identity, trust store, QR
//!   pairing and mDNS advertisement.
//! - [`engine`]: the PC engine that combines them behind one handle.

#![forbid(unsafe_code)]

pub mod discovery;
pub mod engine;
pub mod features;
pub mod files;
pub mod identity;
pub mod pairing;
pub mod protocol;
pub mod session;
pub mod transport;
pub mod trust;
