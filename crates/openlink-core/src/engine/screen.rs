//! Public types of screen mirroring (specification §11.11): the published view of the one
//! active stream and the packets handed to the desktop viewer.
//!
//! Viewer packet format (big-endian), produced by the engine and parsed by the desktop viewer:
//!
//! ```text
//! u8 kind (0 picture, 1 configuration) | u8 flags (bit 0: IDR) | u16 generation
//! | u16 width | u16 height | u32 sequence | f64 pts_us | payload
//! ```
//!
//! A configuration payload is the ASCII codec string (`avc1.PPCCLL`). A picture payload is
//! H.264 Annex B; IDR pictures carry the SPS and PPS in front, so a decoder configured without
//! a description can start at any IDR.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::protocol::ScreenQuality;

/// Length of the viewer packet header.
pub const VIEWER_HEADER_LEN: usize = 20;
/// Viewer packet kind: a picture.
pub const VIEWER_PICTURE: u8 = 0;
/// Viewer packet kind: codec configuration.
pub const VIEWER_CONFIG: u8 = 1;
/// Viewer packets queued between the network task and the viewer. Small on purpose: when the
/// viewer falls behind, pictures are dropped up to the next IDR instead of queueing.
pub const VIEWER_QUEUE: usize = 4;
const MAX_VIEWER_AGE: Duration = Duration::from_millis(150);

/// One packet for the viewer, header included.
#[derive(Debug)]
pub struct ViewerPacket(pub Vec<u8>, Instant);

/// The bounded packet stream for one viewer. Cancellation takes precedence over buffered video.
pub struct ViewerStream {
    pub(in crate::engine) packets: mpsc::Receiver<ViewerPacket>,
    pub(in crate::engine) cancel: CancellationToken,
    pub(in crate::engine) stats: Arc<StreamStats>,
    pub(in crate::engine) awaiting_key: bool,
}

impl ViewerStream {
    /// Receives the next packet, or ends immediately when this stream is cancelled.
    pub async fn recv(&mut self) -> Option<ViewerPacket> {
        loop {
            let packet = tokio::select! {
                biased;
                () = self.cancel.cancelled() => return None,
                packet = self.packets.recv() => packet?,
            };
            if packet.0[0] == VIEWER_CONFIG {
                self.awaiting_key = true;
                return Some(packet);
            }
            if packet.1.elapsed() > MAX_VIEWER_AGE || (self.awaiting_key && packet.0[1] == 0) {
                self.awaiting_key = true;
                self.stats.dropped.fetch_add(1, Ordering::Relaxed);
            } else {
                self.awaiting_key = false;
                return Some(packet);
            }
        }
    }

    /// Lets the viewer release this receiver even when it is no longer reading packets.
    pub fn cancelled(&self) -> impl Future<Output = ()> + Send + 'static {
        self.cancel.clone().cancelled_owned()
    }
}

impl ViewerPacket {
    /// Builds a packet from its header fields and payload parts.
    pub fn new(
        kind: u8,
        key: bool,
        h: &crate::protocol::screen_frame::FrameHeader,
        parts: &[&[u8]],
    ) -> Self {
        let len = VIEWER_HEADER_LEN + parts.iter().map(|p| p.len()).sum::<usize>();
        let mut out = Vec::with_capacity(len);
        out.push(kind);
        out.push(u8::from(key));
        out.extend_from_slice(&h.generation.to_be_bytes());
        out.extend_from_slice(&h.width.to_be_bytes());
        out.extend_from_slice(&h.height.to_be_bytes());
        out.extend_from_slice(&h.sequence.to_be_bytes());
        // Exact for every value below 2^53 µs (285 years).
        #[allow(clippy::cast_precision_loss)]
        out.extend_from_slice(&(h.pts_us as f64).to_be_bytes());
        for part in parts {
            out.extend_from_slice(part);
        }
        Self(out, Instant::now())
    }
}

/// Where a stream stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenPhase {
    /// `screen_start` sent; no answer yet.
    Requested,
    /// The phone asks its user for consent.
    Waiting,
    /// Consent given; the phone is starting capture and connecting.
    Starting,
    /// Video is flowing.
    Streaming,
    /// Ended; see the reason.
    Ended,
}

/// Counters of the running stream, written by the network task.
#[derive(Debug, Default)]
pub struct StreamStats {
    /// Pictures received.
    pub frames: AtomicU64,
    /// IDR pictures received.
    pub keyframes: AtomicU64,
    /// Pictures dropped on this PC (viewer behind, or waiting for an IDR).
    pub dropped: AtomicU64,
    /// Payload bytes received.
    pub bytes: AtomicU64,
    /// Received bitrate over the last second, bits per second.
    pub bitrate: AtomicU32,
    /// Pictures received in the last second.
    pub fps: AtomicU32,
    /// Queueing delay of the latest picture relative to the least-delayed one of the last 5 to
    /// 10 s, in ms (encoder output to PC arrival), not glass-to-glass latency.
    pub delay_ms: AtomicU32,
}

/// The published state of the active (or last) stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenView {
    /// Device id.
    pub device_id: String,
    /// Phase.
    pub phase: ScreenPhase,
    /// Why it ended, wire name.
    pub reason: Option<&'static str>,
    /// Requested bounds.
    pub requested: ScreenQuality,
    /// Encoded size reported by the phone.
    pub size: Option<(u16, u16)>,
    /// Frame-rate bound reported by the phone.
    pub fps: Option<u8>,
    /// Current encoder target bitrate reported by the phone.
    pub target_bitrate: Option<u32>,
    /// Encoder name.
    pub encoder: Option<String>,
    /// Whether Android reports the encoder as hardware accelerated.
    pub hardware: Option<bool>,
    /// Pictures received.
    pub frames: u64,
    /// IDR pictures received.
    pub keyframes: u64,
    /// Pictures dropped on this PC.
    pub dropped: u64,
    /// Measured received bitrate.
    pub received_bitrate: u32,
    /// Measured received pictures per second.
    pub received_fps: u32,
    /// See [`StreamStats::delay_ms`].
    pub delay_ms: u32,
}

impl ScreenView {
    pub(in crate::engine) fn fill(&mut self, stats: &StreamStats) {
        self.frames = stats.frames.load(Ordering::Relaxed);
        self.keyframes = stats.keyframes.load(Ordering::Relaxed);
        self.dropped = stats.dropped.load(Ordering::Relaxed);
        self.received_bitrate = stats.bitrate.load(Ordering::Relaxed);
        self.received_fps = stats.fps.load(Ordering::Relaxed);
        self.delay_ms = stats.delay_ms.load(Ordering::Relaxed);
    }
}

/// Screen-mirroring state, published on change and once per second while streaming.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScreenSnapshot {
    /// The active stream, or the last one with its end reason.
    pub session: Option<ScreenView>,
}
