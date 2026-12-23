//! Protocol v1 wire format: framing, envelope, messages and decoding rules.
//!
//! Decoding is split into two phases (specification §4, ARCHITECTURE §4.3):
//! the payload is first parsed into a generic JSON tree and the envelope is checked, then the body
//! of a known message type is mapped to a typed value. [`decode`] applies the connection-state
//! rules on top, so callers get exactly the error code and fatality the specification requires.

mod decode;
mod encode;
mod envelope;
mod error_code;
mod frame;
mod json_check;
pub mod limits;
mod messages;

pub use decode::{ConnState, DecodeError, decode};
pub use encode::{encode, encode_value};
pub use envelope::{Envelope, MessageId};
pub use error_code::ErrorCode;
pub use frame::{FrameCodec, FrameError};
pub use messages::{
    BoundedString, Capabilities, DeviceKind, ErrorBody, Goodbye, GoodbyeReason, Hello, Message,
    StringLimitError,
};
