use std::time::Duration;

use crate::protocol::Hello;

/// Which side of the connection this session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The phone side. Sends periodic pings (specification §5.1).
    Client,
    /// The PC side. Answers pings, never sends them on its own.
    Server,
}

/// Session timing. Defaults are the specification values (§6.3); tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Maximum wait for the peer's `hello`.
    pub hello_timeout: Duration,
    /// Interval between client pings.
    pub ping_interval: Duration,
    /// Close after this long without a complete inbound frame.
    pub idle_timeout: Duration,
    /// Maximum duration of a single frame write.
    pub write_timeout: Duration,
    /// Total time allowed for everything written and awaited while closing.
    pub close_grace: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            hello_timeout: Duration::from_secs(10),
            ping_interval: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(90),
            write_timeout: Duration::from_secs(10),
            close_grace: Duration::from_secs(2),
        }
    }
}

/// Configuration of one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionConfig {
    /// Client or server behavior.
    pub role: Role,
    /// The hello this side sends.
    pub local_hello: Hello,
    /// Timeouts and intervals.
    pub timing: Timing,
}

impl SessionConfig {
    /// Configuration with the specification's default timing.
    pub fn new(role: Role, local_hello: Hello) -> Self {
        Self {
            role,
            local_hello,
            timing: Timing::default(),
        }
    }
}
