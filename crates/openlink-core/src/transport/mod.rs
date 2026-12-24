//! Connection setup.
//!
//! - [`tls`]: the production transport, TLS 1.3 with mutual authentication and fingerprint
//!   pinning (specification §2.1, §7).
//! - `loopback`: plaintext TCP that refuses non-loopback addresses (specification §2.2), behind
//!   the `loopback-transport` feature for development and tests. The desktop app never enables it.

pub mod tls;

#[cfg(feature = "loopback-transport")]
pub mod loopback;
