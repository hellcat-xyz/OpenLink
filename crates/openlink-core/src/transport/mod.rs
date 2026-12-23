//! Connection setup.
//!
//! M1 provides only [`loopback`]: plaintext TCP that refuses non-loopback addresses
//! (specification §2.2). M2 adds the TLS transport and removes plaintext from production builds.

pub mod loopback;
