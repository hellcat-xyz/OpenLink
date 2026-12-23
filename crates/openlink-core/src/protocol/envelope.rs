use std::fmt;
use std::num::NonZeroU32;

use super::messages::Message;

/// A message identifier in `1..=u32::MAX` (specification §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MessageId(NonZeroU32);

impl MessageId {
    /// The first id a sender uses on a connection.
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    /// Creates an id; returns `None` for 0.
    pub fn new(value: u32) -> Option<Self> {
        NonZeroU32::new(value).map(Self)
    }

    /// Creates an id from a JSON integer, rejecting values outside `1..=u32::MAX`.
    pub fn from_u64(value: u64) -> Option<Self> {
        u32::try_from(value).ok().and_then(Self::new)
    }

    /// Numeric value.
    pub fn get(self) -> u32 {
        self.0.get()
    }

    /// The following id, or `None` when the id space is exhausted.
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

impl fmt::Display for MessageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A decoded message with its envelope fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    /// Sender-assigned id.
    pub id: MessageId,
    /// The id of the message this one answers.
    pub reply_to: Option<MessageId>,
    /// The typed message.
    pub message: Message,
}
