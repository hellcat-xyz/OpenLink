//! Screen mirroring inside the engine (specification §11.11): the control messages on the
//! session and the `openlink-screen/1` video connection.
//!
//! At most one stream exists per engine. A video connection is admitted only when it comes from
//! the TLS-authenticated device that owns the stream, during the session that requested it,
//! while screen sharing is in effect, before the deadline, with the token this PC issued; the
//! claim is single use. Revocation, unpairing, the end of the session, the viewer going away and
//! engine shutdown all end the stream through its cancellation token.
//!
//! Latency over completeness: the queue towards the viewer holds [`VIEWER_QUEUE`] packets. When
//! it is full, pictures are dropped up to the next IDR (dropping single dependent pictures would
//! corrupt the ones after them) and the phone is asked for an IDR. When the queueing delay of
//! the connection itself grows past [`STALE_MS`], the stream ends instead of showing seconds of
//! old video.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use subtle::ConstantTimeEq as _;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::feature_ops::{effective, established, send};
use super::{Device, Shared};
use crate::engine::CommandError;
use crate::engine::screen::{
    ScreenPhase, ScreenSnapshot, ScreenView, StreamStats, VIEWER_CONFIG, VIEWER_PICTURE,
    VIEWER_QUEUE, ViewerPacket, ViewerStream,
};
use crate::identity::Fingerprint;
use crate::protocol::screen_frame::{
    self, Accepted, FRAME_HEADER_LEN, STREAM_HEADER_LEN, StreamValidator,
};
use crate::protocol::{
    Key16, Message, ScreenControl, ScreenQuality, ScreenReason, ScreenStart, ScreenStatus,
};
use crate::transport::tls::ServerStream;
use crate::trust::now_ms;

/// Time from `screen_start` to the video connection: the user has to answer Android's consent
/// dialog in between.
const CONSENT_TIMEOUT_MS: u64 = 60_000;
/// Time the phone has to send the connection header after the handshake.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// No frame for this long ends the stream. The phone repeats the last picture of a static
/// screen a few times per second, so silence means a dead or stalled connection.
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
/// Time a closed video connection waits for the phone's `screen_stop` with the real reason.
const STOP_GRACE: Duration = Duration::from_millis(1500);
/// Window of the sliding minimum behind the queueing-delay measurement.
const BASELINE_WINDOW: Duration = Duration::from_secs(5);
/// Queueing delay that ends the stream (TCP head-of-line blocking that does not drain).
const STALE_MS: u64 = 3_000;
/// Continue draining and validating TCP at this delay, but stop displaying stale pictures.
const MAX_DISPLAY_BACKLOG_MS: u64 = 500;
/// Minimum interval between IDR requests.
const KEYFRAME_INTERVAL_MS: u64 = 500;
const RECEIVER_PRESSURE_MS: u64 = 250;
const RECEIVER_QUIET_MS: u64 = 150;
const RECEIVER_FEEDBACK_INTERVAL: Duration = Duration::from_millis(250);
const RECEIVER_STEP_INTERVAL_MS: u64 = 2_000;
const RECEIVER_RECOVERY_MS: u64 = 12_000;

#[derive(Clone, Copy, Debug, Default)]
struct ReceiverQuality {
    step: usize,
    changed_ms: u64,
    quiet_since_ms: Option<u64>,
}

impl ReceiverQuality {
    const SCALE: [u16; 4] = [100, 75, 60, 50];

    fn observe(&mut self, now: u64, queue_ms: u64) -> Option<usize> {
        if queue_ms >= RECEIVER_QUIET_MS {
            self.quiet_since_ms = None;
        }
        if queue_ms >= RECEIVER_PRESSURE_MS
            && now.saturating_sub(self.changed_ms) >= RECEIVER_STEP_INTERVAL_MS
            && self.step + 1 < Self::SCALE.len()
        {
            return Some(self.step + 1);
        }
        if queue_ms < RECEIVER_QUIET_MS && self.step != 0 {
            let quiet = *self.quiet_since_ms.get_or_insert(now);
            if now.saturating_sub(quiet) >= RECEIVER_RECOVERY_MS {
                return Some(self.step - 1);
            }
        }
        None
    }

    fn bounds(requested: ScreenQuality, step: usize) -> ScreenQuality {
        let scale = Self::SCALE[step];
        ScreenQuality {
            short_side: (u32::from(requested.short_side) * u32::from(scale) / 100)
                .try_into()
                .unwrap_or(requested.short_side)
                .max(144),
            fps: if step == Self::SCALE.len() - 1 {
                requested.fps.min(30)
            } else {
                requested.fps
            },
            bitrate: (u64::from(requested.bitrate) * u64::from(scale) / 100)
                .try_into()
                .unwrap_or(requested.bitrate)
                .max(100_000),
        }
    }
}

/// The stream of one device.
#[derive(Debug)]
pub(in crate::engine) struct ScreenSession {
    pub stream: Key16,
    token: Key16,
    pub view: ScreenView,
    deadline_ms: u64,
    claimed: bool,
    cancel: CancellationToken,
    sink: Option<mpsc::Sender<ViewerPacket>>,
    pub stats: Arc<StreamStats>,
    last_keyframe_ms: u64,
    receiver_quality: ReceiverQuality,
}

impl ScreenSession {
    fn active(&self) -> bool {
        self.view.phase != ScreenPhase::Ended
    }
}

impl Drop for ScreenSession {
    fn drop(&mut self) {
        // A forgotten device takes its stream with it.
        self.cancel.cancel();
    }
}

fn random_key() -> Result<Key16, CommandError> {
    use aws_lc_rs::rand::SecureRandom as _;
    let mut bytes = [0u8; 16];
    aws_lc_rs::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| CommandError::Busy)?;
    Ok(Key16(bytes))
}

/// Ends the device's active stream, if any. Returns whether anything changed.
pub(super) fn end(device: &mut Device, reason: ScreenReason, tell_peer: bool) -> bool {
    let Some(session) = device.feat.screen.as_mut() else {
        return false;
    };
    if !session.active() {
        return false;
    }
    session.cancel.cancel();
    session.sink = None;
    session.claimed = true;
    session.view.phase = ScreenPhase::Ended;
    session.view.reason = Some(reason.as_str());
    session.view.fill(&session.stats);
    let stream = session.stream;
    tracing::info!(stream = %stream.short(), reason = reason.as_str(), "screen stream ended");
    if tell_peer {
        send(device, Message::ScreenStop { stream, reason }, false);
    }
    true
}

/// Handles `screen_status` and `screen_stop` from the registered session.
pub(super) fn handle(device: &mut Device, message: Message, _now: u64) -> bool {
    let allowed = effective(device).screen;
    let current = device
        .feat
        .screen
        .as_ref()
        .filter(|s| s.active())
        .map(|s| s.stream);
    match message {
        Message::ScreenStatus(status) => {
            if current != Some(status.stream) {
                // A stream this PC does not know (or no longer wants): make the phone stop it.
                send(
                    device,
                    Message::ScreenStop {
                        stream: status.stream,
                        reason: ScreenReason::Failed,
                    },
                    false,
                );
                return false;
            }
            if !allowed {
                return end(device, ScreenReason::Revoked, true);
            }
            let Some(session) = device.feat.screen.as_mut() else {
                return false;
            };
            apply_status(&mut session.view, &status);
            true
        }
        Message::ScreenStop { stream, reason } if current == Some(stream) => {
            end(device, reason, false)
        }
        _ => false,
    }
}

fn apply_status(view: &mut ScreenView, status: &ScreenStatus) {
    use crate::protocol::ScreenPhase as Wire;
    match status.phase {
        Wire::Waiting => view.phase = ScreenPhase::Waiting,
        Wire::Starting => view.phase = ScreenPhase::Starting,
        Wire::Streaming => view.phase = ScreenPhase::Streaming,
        Wire::Unknown => {}
    }
    if status.size.is_some() {
        view.size = status.size;
    }
    view.fps = status.fps.or(view.fps);
    view.target_bitrate = status.bitrate.or(view.target_bitrate);
    if let Some(e) = &status.encoder {
        view.encoder = Some(e.as_str().to_owned());
    }
    view.hardware = status.hardware.or(view.hardware);
}

/// Consent deadline. Returns whether anything changed.
pub(super) fn tick(device: &mut Device, now: u64) -> bool {
    match device.feat.screen.as_ref() {
        Some(s) if s.active() && !s.claimed && now > s.deadline_ms => {
            end(device, ScreenReason::Timeout, true)
        }
        _ => false,
    }
}

impl Shared {
    /// Publishes the screen snapshot when it changed.
    pub(in crate::engine) fn publish_screen(&self) {
        let next = {
            let state = self.lock();
            let mut view = state
                .devices
                .values()
                .filter_map(|d| d.feat.screen.as_ref())
                .max_by_key(|s| u8::from(s.active()))
                .map(|s| s.view.clone());
            if let Some(v) = view.as_mut()
                && v.phase != ScreenPhase::Ended
                && let Some(s) = state
                    .devices
                    .values()
                    .filter_map(|d| d.feat.screen.as_ref())
                    .find(|s| s.active())
            {
                v.fill(&s.stats);
            }
            ScreenSnapshot { session: view }
        };
        self.screen_tx.send_if_modified(|current| {
            let changed = *current != next;
            if changed {
                *current = next;
            }
            changed
        });
    }

    /// Asks `id` to share its screen. Any other stream ends first. Returns the viewer queue.
    pub(in crate::engine) fn start_screen(
        &self,
        id: &str,
        quality: ScreenQuality,
    ) -> Result<ViewerStream, CommandError> {
        let fp = Fingerprint::from_device_id(id).ok_or(CommandError::UnknownDevice)?;
        let (stream, token) = (random_key()?, random_key()?);
        let (tx, rx) = mpsc::channel(VIEWER_QUEUE);
        let cancel = CancellationToken::new();
        let stats = Arc::new(StreamStats::default());
        {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            if !established(device) {
                return Err(CommandError::NotConnected);
            }
            if !device.feat.support.screen {
                return Err(CommandError::NotSupported);
            }
            if !effective(device).screen {
                return Err(CommandError::NotPermitted);
            }
            let message = Message::ScreenStart(Box::new(ScreenStart {
                stream,
                token,
                quality,
            }));
            if !send(device, message, true) {
                return Err(CommandError::Busy);
            }
            for (peer, device) in &mut state.devices {
                // Android replaces its previous capture when it receives the new request.
                end(device, ScreenReason::StoppedRemote, *peer != fp);
            }
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            let now = now_ms();
            device.feat.screen = Some(ScreenSession {
                stream,
                token,
                view: ScreenView {
                    device_id: device.stored.id.clone(),
                    phase: ScreenPhase::Requested,
                    reason: None,
                    requested: quality,
                    size: None,
                    fps: None,
                    target_bitrate: None,
                    encoder: None,
                    hardware: None,
                    frames: 0,
                    keyframes: 0,
                    dropped: 0,
                    received_bitrate: 0,
                    received_fps: 0,
                    delay_ms: 0,
                },
                deadline_ms: now + CONSENT_TIMEOUT_MS,
                claimed: false,
                cancel: cancel.clone(),
                sink: Some(tx),
                stats: Arc::clone(&stats),
                last_keyframe_ms: 0,
                receiver_quality: ReceiverQuality::default(),
            });
            tracing::info!(stream = %stream.short(), "screen stream requested");
        }
        self.publish_screen();
        Ok(ViewerStream {
            packets: rx,
            cancel,
            stats,
            awaiting_key: true,
        })
    }

    /// Ends the active stream, if any.
    pub(in crate::engine) fn stop_screen(&self) {
        let changed = {
            let mut state = self.lock();
            let mut changed = false;
            for device in state.devices.values_mut() {
                changed |= end(device, ScreenReason::StoppedRemote, true);
            }
            changed
        };
        if changed {
            self.publish_screen();
        }
    }

    /// Sends a keyframe request and/or new quality bounds for the active stream.
    pub(in crate::engine) fn control_screen(
        &self,
        keyframe: bool,
        quality: Option<ScreenQuality>,
    ) -> Result<(), CommandError> {
        self.control_screen_for(keyframe, quality, None)
    }

    fn control_screen_for(
        &self,
        keyframe: bool,
        quality: Option<ScreenQuality>,
        owner: Option<(&Fingerprint, &Key16)>,
    ) -> Result<(), CommandError> {
        let mut state = self.lock();
        let now = now_ms();
        let device = state
            .devices
            .iter_mut()
            .find_map(|(fp, d)| {
                let s = d.feat.screen.as_ref()?;
                (s.active() && owner.is_none_or(|(peer, stream)| fp == peer && &s.stream == stream))
                    .then_some(d)
            })
            .ok_or(CommandError::NotConnected)?;
        let Some(session) = device.feat.screen.as_mut() else {
            return Err(CommandError::NotConnected);
        };
        let keyframe =
            keyframe && now.saturating_sub(session.last_keyframe_ms) >= KEYFRAME_INTERVAL_MS;
        if keyframe {
            session.last_keyframe_ms = now;
        }
        if !keyframe && quality.is_none() {
            return Ok(());
        }
        let stream = session.stream;
        let message = Message::ScreenControl(Box::new(ScreenControl {
            stream,
            keyframe,
            quality,
        }));
        if send(device, message, true) {
            if let Some(q) = quality
                && let Some(session) = device.feat.screen.as_mut()
            {
                session.view.requested = q;
                session.receiver_quality = ReceiverQuality::default();
            }
            Ok(())
        } else {
            Err(CommandError::Busy)
        }
    }

    /// Tightens the current encoder ceiling without changing the user's preset.
    fn adjust_screen(&self, fp: &Fingerprint, stream: &Key16, queue_ms: u64) {
        let mut state = self.lock();
        let now = now_ms();
        let Some(device) = state.devices.get_mut(fp) else {
            return;
        };
        let Some(session) = device
            .feat
            .screen
            .as_mut()
            .filter(|s| s.active() && s.stream == *stream)
        else {
            return;
        };
        let Some(step) = session.receiver_quality.observe(now, queue_ms) else {
            return;
        };
        let quality = ReceiverQuality::bounds(session.view.requested, step);
        let message = Message::ScreenControl(Box::new(ScreenControl {
            stream: *stream,
            keyframe: true,
            quality: Some(quality),
        }));
        if send(device, message, true)
            && let Some(session) = device.feat.screen.as_mut()
        {
            session.receiver_quality = ReceiverQuality {
                step,
                changed_ms: now,
                quiet_since_ms: None,
            };
        }
    }

    /// Validates a video connection's claim. Single use.
    fn claim_screen(
        &self,
        fp: &Fingerprint,
        stream: &Key16,
        token: &Key16,
    ) -> Option<(
        mpsc::Sender<ViewerPacket>,
        CancellationToken,
        Arc<StreamStats>,
    )> {
        let mut state = self.lock();
        let device = state.devices.get_mut(fp)?;
        if !established(device) || !effective(device).screen {
            return None;
        }
        let session = device.feat.screen.as_mut()?;
        let token_ok: bool = session.token.0.ct_eq(&token.0).into();
        if !session.active()
            || session.claimed
            || session.stream != *stream
            || !token_ok
            || now_ms() > session.deadline_ms
        {
            return None;
        }
        session.claimed = true;
        let sink = session.sink.take()?;
        Some((sink, session.cancel.clone(), Arc::clone(&session.stats)))
    }

    /// The video connection ended on its own.
    fn screen_closed(&self, fp: &Fingerprint, stream: &Key16, reason: ScreenReason) {
        let changed = {
            let mut state = self.lock();
            match state.devices.get_mut(fp) {
                Some(device)
                    if device
                        .feat
                        .screen
                        .as_ref()
                        .is_some_and(|s| s.stream == *stream) =>
                {
                    end(device, reason, true)
                }
                _ => false,
            }
        };
        if changed {
            self.publish_screen();
        }
    }
}

/// Why the receive loop stopped.
pub(super) enum Exit {
    Cancelled,
    ViewerGone,
    Network,
    Malformed(screen_frame::FrameError),
    Stale(u64),
}

/// Serves one `openlink-screen/1` connection from the authenticated device `fp`.
pub(in crate::engine) async fn serve_video(
    shared: Arc<Shared>,
    mut stream: ServerStream,
    fp: Fingerprint,
) {
    let mut header = [0u8; STREAM_HEADER_LEN];
    let read = tokio::select! {
        r = tokio::time::timeout(HEADER_TIMEOUT, stream.read_exact(&mut header)) => r,
        () = shared.cancel.cancelled() => return,
    };
    if !matches!(read, Ok(Ok(_))) {
        return;
    }
    let Some((key, token)) = screen_frame::parse_stream_header(&header) else {
        tracing::debug!(device = %fp, "screen connection with a malformed header");
        return;
    };
    let Some((sink, cancel, stats)) = shared.claim_screen(&fp, &key, &token) else {
        // Unknown, foreign, expired, replayed or no longer permitted.
        tracing::info!(device = %fp, stream = %key.short(), "screen connection refused");
        return;
    };
    tracing::info!(device = %fp, stream = %key.short(), "screen stream connected");
    shared.publish_screen();
    let exit = tokio::select! {
        biased;
        () = cancel.cancelled() => Exit::Cancelled,
        () = shared.cancel.cancelled() => Exit::Cancelled,
        () = sink.closed() => Exit::ViewerGone,
        exit = receive(&mut stream, &sink, &stats, |delay| {
            if let Some(delay) = delay {
                shared.adjust_screen(&fp, &key, delay);
            } else {
                let _ = shared.control_screen_for(true, None, Some((&fp, &key)));
            }
        }, || shared.publish_screen()) => exit,
    };
    drop(sink);
    let reason = match exit {
        Exit::Cancelled => None,
        Exit::ViewerGone => Some(ScreenReason::StoppedRemote),
        Exit::Network => {
            // The phone closes the video connection first and says why on the session right
            // after (stopped, revoked, ended by Android); wait briefly for that reason.
            tokio::select! {
                () = tokio::time::sleep(STOP_GRACE) => {}
                () = cancel.cancelled() => {}
                () = shared.cancel.cancelled() => {}
            }
            Some(ScreenReason::Network)
        }
        Exit::Stale(delay_ms) => {
            tracing::info!(device = %fp, delay_ms, "screen delivery backlog did not drain");
            Some(ScreenReason::Network)
        }
        Exit::Malformed(error) => {
            tracing::info!(device = %fp, %error, "screen stream rejected");
            Some(ScreenReason::Failed)
        }
    };
    if let Some(reason) = reason {
        shared.screen_closed(&fp, &key, reason);
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), stream.shutdown()).await;
    tracing::info!(device = %fp, stream = %key.short(), "screen connection closed");
}

/// Reads, validates and forwards frames until something ends the stream.
pub(super) async fn receive(
    stream: &mut ServerStream,
    sink: &mpsc::Sender<ViewerPacket>,
    stats: &StreamStats,
    feedback: impl Fn(Option<u64>),
    publish: impl Fn(),
) -> Exit {
    let mut validator = StreamValidator::default();
    let mut header = [0u8; FRAME_HEADER_LEN];
    // Reused between frames; grows to the largest access unit seen (bounded by the header check).
    let mut payload: Vec<u8> = Vec::new();
    let mut config: Vec<u8> = Vec::new();
    let mut codec = String::new();
    let mut config_pending = false;
    let mut resync = false;
    let mut network_behind = false;
    let start = Instant::now();
    // (window start, minimum of the previous window, minimum of the current window)
    let mut minimum = (Instant::now(), i64::MAX, i64::MAX);
    let mut window = (Instant::now(), 0u64, 0u32);
    let mut last_feedback = start;
    let mut delay_ms = 0;
    loop {
        match tokio::time::timeout(FRAME_TIMEOUT, stream.read_exact(&mut header)).await {
            Ok(Ok(_)) => {}
            _ => return Exit::Network,
        }
        let h = match screen_frame::parse_frame_header(&header) {
            Ok(h) => h,
            Err(e) => return Exit::Malformed(e),
        };
        let len = h.length as usize;
        payload.resize(len, 0);
        match tokio::time::timeout(FRAME_TIMEOUT, stream.read_exact(&mut payload[..len])).await {
            Ok(Ok(_)) => {}
            _ => return Exit::Network,
        }
        let accepted = match validator.accept(&h, &payload[..len]) {
            Ok(a) => a,
            Err(e) => return Exit::Malformed(e),
        };
        if let Accepted::Config { codec: c } = accepted {
            config.clear();
            config.extend_from_slice(&payload[..len]);
            codec = c;
            config_pending = true;
            continue;
        }
        if accepted == Accepted::Keepalive {
            if stats.frames.load(Ordering::Relaxed) == 0 && start.elapsed() > FRAME_TIMEOUT {
                return Exit::Network;
            }
        } else {
            // Queueing delay: arrival minus capture time, relative to the smallest value of the last
            // 5 to 10 s. Both clocks are monotonic; only their difference over time is used, never
            // their offset. The sliding minimum absorbs clock drift and constant encoder latency,
            // so the value shows backlog growth (TCP, Wi-Fi), not glass-to-glass latency.
            let arrival = i64::try_from(start.elapsed().as_micros()).unwrap_or(i64::MAX);
            let offset = arrival.saturating_sub(i64::try_from(h.pts_us).unwrap_or(i64::MAX));
            if minimum.0.elapsed() >= BASELINE_WINDOW {
                minimum = (Instant::now(), minimum.2, i64::MAX);
            }
            minimum.2 = minimum.2.min(offset);
            let base = minimum.1.min(minimum.2);
            delay_ms = u64::try_from(offset.saturating_sub(base) / 1000).unwrap_or(0);
            stats.delay_ms.store(
                u32::try_from(delay_ms).unwrap_or(u32::MAX),
                Ordering::Relaxed,
            );
            stats.frames.fetch_add(1, Ordering::Relaxed);
            stats.bytes.fetch_add(len as u64, Ordering::Relaxed);
            if h.is_key() {
                stats.keyframes.fetch_add(1, Ordering::Relaxed);
            }
            window.1 += len as u64;
            window.2 += 1;
            if delay_ms > STALE_MS {
                return Exit::Stale(delay_ms);
            }
            if last_feedback.elapsed() >= RECEIVER_FEEDBACK_INTERVAL {
                last_feedback = Instant::now();
                feedback(Some(delay_ms));
            }
        }
        if window.0.elapsed() >= Duration::from_secs(1) {
            let secs = window.0.elapsed().as_secs_f64();
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss
            )]
            {
                stats
                    .bitrate
                    .store((window.1 as f64 * 8.0 / secs) as u32, Ordering::Relaxed);
                stats.fps.store(
                    (f64::from(window.2) / secs).round() as u32,
                    Ordering::Relaxed,
                );
            }
            window = (Instant::now(), 0, 0);
            publish();
        }
        if accepted == Accepted::Keepalive {
            continue;
        }
        if delay_ms >= MAX_DISPLAY_BACKLOG_MS {
            network_behind = true;
            resync = true;
            stats.dropped.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        if network_behind {
            network_behind = false;
            if !h.is_key() {
                feedback(None);
            }
        }

        if h.is_key() {
            if config_pending {
                match sink.try_reserve() {
                    Ok(slot) => {
                        slot.send(ViewerPacket::new(
                            VIEWER_CONFIG,
                            false,
                            &h,
                            &[codec.as_bytes()],
                        ));
                        config_pending = false;
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => return Exit::ViewerGone,
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        stats.dropped.fetch_add(1, Ordering::Relaxed);
                        feedback(None);
                        continue;
                    }
                }
            }
            match sink.try_reserve() {
                Ok(slot) => {
                    slot.send(ViewerPacket::new(
                        VIEWER_PICTURE,
                        true,
                        &h,
                        &[&config, &payload[..len]],
                    ));
                    resync = false;
                }
                Err(mpsc::error::TrySendError::Closed(_)) => return Exit::ViewerGone,
                Err(mpsc::error::TrySendError::Full(_)) => {
                    stats.dropped.fetch_add(1, Ordering::Relaxed);
                    resync = true;
                    feedback(None);
                }
            }
            continue;
        }
        if resync || config_pending {
            stats.dropped.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        match sink.try_reserve() {
            Ok(slot) => slot.send(ViewerPacket::new(
                VIEWER_PICTURE,
                false,
                &h,
                &[&payload[..len]],
            )),
            Err(mpsc::error::TrySendError::Closed(_)) => return Exit::ViewerGone,
            Err(mpsc::error::TrySendError::Full(_)) => {
                // Later pictures depend on this one: skip to the next IDR.
                stats.dropped.fetch_add(1, Ordering::Relaxed);
                resync = true;
                feedback(None);
                tracing::debug!("viewer behind; waiting for an IDR");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receiver_quality_steps_down_and_recovers_after_sustained_clear_delivery() {
        let requested = ScreenQuality {
            short_side: 1080,
            fps: 60,
            bitrate: 50_000_000,
        };
        let mut quality = ReceiverQuality::default();
        assert_eq!(quality.observe(10_000, 200), None);
        assert_eq!(quality.observe(10_000, 450), Some(1));
        let ceiling = ReceiverQuality::bounds(requested, 1);
        assert_eq!(ceiling.short_side, 810);
        assert_eq!(ceiling.fps, 60);
        assert_eq!(ReceiverQuality::bounds(requested, 2).fps, 60);
        assert_eq!(ReceiverQuality::bounds(requested, 3).fps, 30);
        assert_eq!(ceiling.bitrate, 37_500_000);

        quality.step = 1;
        quality.changed_ms = 10_000;
        assert_eq!(quality.observe(11_000, 450), None);
        assert_eq!(quality.observe(12_000, 50), None);
        assert_eq!(quality.observe(20_000, 175), None);
        assert_eq!(quality.observe(21_000, 50), None);
        assert_eq!(quality.observe(33_000, 50), Some(0));
        assert_eq!(ReceiverQuality::bounds(requested, 0), requested);
    }
}
