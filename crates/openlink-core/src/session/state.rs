//! Small pieces of per-session state, kept free of I/O so they can be unit-tested.

use std::collections::VecDeque;

use tokio::time::Instant;

use crate::protocol::MessageId;

/// Hands out message ids 1, 2, 3, … (specification §4).
#[derive(Debug)]
pub(crate) struct IdAllocator {
    next: Option<MessageId>,
}

impl IdAllocator {
    pub(crate) fn new() -> Self {
        Self {
            next: Some(MessageId::FIRST),
        }
    }

    /// The next id, or `None` once the id space is exhausted.
    pub(crate) fn allocate(&mut self) -> Option<MessageId> {
        let id = self.next?;
        self.next = id.next();
        Some(id)
    }
}

/// Pings awaiting a pong, bounded so a peer that never answers cannot grow memory.
#[derive(Debug)]
pub(crate) struct PingTracker {
    capacity: usize,
    outstanding: VecDeque<(MessageId, Instant)>,
}

impl PingTracker {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            outstanding: VecDeque::with_capacity(capacity),
        }
    }

    pub(crate) fn sent(&mut self, id: MessageId, at: Instant) {
        if self.outstanding.len() == self.capacity {
            self.outstanding.pop_front();
        }
        self.outstanding.push_back((id, at));
    }

    /// Removes and returns the send time of the ping `id`, if it is still tracked.
    pub(crate) fn answered(&mut self, id: MessageId) -> Option<Instant> {
        let index = self.outstanding.iter().position(|(sent, _)| *sent == id)?;
        self.outstanding.remove(index).map(|(_, at)| at)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.outstanding.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_start_at_one_and_stop_at_the_end() {
        let mut ids = IdAllocator::new();
        assert_eq!(ids.allocate().map(MessageId::get), Some(1));
        assert_eq!(ids.allocate().map(MessageId::get), Some(2));

        let mut ids = IdAllocator {
            next: MessageId::new(u32::MAX),
        };
        assert_eq!(ids.allocate().map(MessageId::get), Some(u32::MAX));
        assert_eq!(ids.allocate(), None);
    }

    #[test]
    fn ping_tracker_is_bounded_and_forgets_oldest() {
        let now = Instant::now();
        let mut pings = PingTracker::new(2);
        let id = |n| MessageId::new(n).unwrap();
        pings.sent(id(1), now);
        pings.sent(id(2), now);
        pings.sent(id(3), now);
        assert_eq!(pings.len(), 2);
        assert_eq!(pings.answered(id(1)), None);
        assert_eq!(pings.answered(id(3)), Some(now));
        assert_eq!(pings.answered(id(3)), None);
        assert_eq!(pings.len(), 1);
    }
}
