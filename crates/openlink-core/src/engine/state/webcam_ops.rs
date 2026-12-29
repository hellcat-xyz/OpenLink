//! Separate webcam session lifecycle. Reuses the bounded AVC receiver, not screen consent.
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

use super::feature_ops::{effective, established, send};
use super::{Device, Shared};
use crate::engine::{
    CommandError,
    screen::{
        ScreenPhase, ScreenSnapshot, ScreenView, StreamStats, VIEWER_QUEUE, ViewerPacket,
        ViewerStream,
    },
    webcam::{self, Access, Claim, Gate, Lease, Owner},
};
use crate::identity::Fingerprint;
use crate::protocol::{Key16, Message, ScreenQuality};
use crate::transport::tls::ServerStream;

fn requested_quality(mode: Option<u8>) -> ScreenQuality {
    let mode = mode.unwrap_or(4).min(8);
    let (short_side, bitrate) = match mode / 3 {
        0 => (480, 1_000_000),
        1 => (720, 2_000_000),
        _ => (1080, 4_000_000),
    };
    let fps = [24, 30, 60][usize::from(mode % 3)];
    ScreenQuality {
        short_side,
        fps,
        bitrate: bitrate * if fps == 60 { 2 } else { 1 },
    }
}

pub(in crate::engine) struct WebcamSession {
    gate: Gate,
    stream: Key16,
    owner: Owner,
    deadline: Instant,
    cancel: tokio_util::sync::CancellationToken,
    sink: Option<mpsc::Sender<ViewerPacket>>,
    stats: Arc<StreamStats>,
    view: ScreenView,
    last_keyframe: Option<Instant>,
    front: bool,
    last_adjust: Option<Instant>,
}

impl std::fmt::Debug for WebcamSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebcamSession")
            .field("phase", &self.view.phase)
            .finish_non_exhaustive()
    }
}

impl Drop for WebcamSession {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn access(device: &Device, fp: Fingerprint) -> Option<Access> {
    let conn = device.conn.as_ref()?;
    Some(Access {
        owner: Owner {
            peer: fp,
            generation: conn.id,
        },
        permitted: established(device) && effective(device).webcam,
        control: conn.cancel.clone(),
    })
}

pub(super) fn end(device: &mut Device, reason: &'static str, tell: bool) -> bool {
    let Some(s) = device.feat.webcam.as_mut() else {
        return false;
    };
    if s.view.phase == ScreenPhase::Ended {
        return false;
    }
    s.gate.stop(s.owner, s.stream);
    s.cancel.cancel();
    s.sink = None;
    s.view.phase = ScreenPhase::Ended;
    s.view.reason = Some(reason);
    s.view.fill(&s.stats);
    let stream = s.stream;
    if tell {
        send(device, Message::WebcamStop { stream }, false);
    }
    true
}

pub(super) fn tick(device: &mut Device) -> bool {
    let Some(s) = device.feat.webcam.as_ref() else {
        return false;
    };
    if s.view.phase == ScreenPhase::Ended {
        return false;
    }
    if s.cancel.is_cancelled() {
        return end(device, "disconnected", true);
    }
    if s.sink.as_ref().is_some_and(mpsc::Sender::is_closed) {
        return end(device, "viewer_gone", true);
    }
    if s.view.phase != ScreenPhase::Streaming && Instant::now() >= s.deadline {
        return end(device, "timeout", true);
    }
    false
}

pub(super) fn handle(device: &mut Device, message: Message) -> bool {
    match message {
        Message::WebcamApproved { stream } => {
            let Some(fp) = Fingerprint::from_device_id(&device.stored.id) else {
                return false;
            };
            let Some(a) = access(device, fp) else {
                return false;
            };
            let Some(s) = device.feat.webcam.as_mut() else {
                return false;
            };
            if !s.gate.approve(&a, stream, Instant::now()) {
                return false;
            }
            s.view.phase = ScreenPhase::Starting;
            // Acknowledge approval before the phone opens its data connection. This
            // avoids racing the independent TLS handshake against the control message.
            if !send(device, Message::WebcamApproved { stream }, true) {
                return end(device, "busy", true);
            }
            true
        }
        Message::WebcamStop { stream }
            if device
                .feat
                .webcam
                .as_ref()
                .is_some_and(|s| s.stream == stream) =>
        {
            end(device, "stopped", false)
        }
        _ => false,
    }
}

impl Shared {
    pub(in crate::engine) fn publish_webcam(&self) {
        let state = self.lock();
        let session = state
            .devices
            .values()
            .filter_map(|d| d.feat.webcam.as_ref())
            .max_by_key(|s| u8::from(s.view.phase != ScreenPhase::Ended))
            .map(|s| {
                let mut v = s.view.clone();
                v.fill(&s.stats);
                v
            });
        let next = ScreenSnapshot { session };
        self.webcam_tx.send_if_modified(|old| {
            if *old == next {
                false
            } else {
                *old = next;
                true
            }
        });
    }

    pub(in crate::engine) fn start_webcam(
        &self,
        id: &str,
        front: bool,
        mode: Option<u8>,
    ) -> Result<ViewerStream, CommandError> {
        let fp = Fingerprint::from_device_id(id).ok_or(CommandError::UnknownDevice)?;
        let (tx, rx) = mpsc::channel(VIEWER_QUEUE);
        let stats = Arc::new(StreamStats::default());
        let cancel = self.cancel.child_token();
        {
            let mut state = self.lock();
            // Never silently replace an active camera; explicit stop first.
            if state.devices.values().any(|d| {
                d.feat
                    .webcam
                    .as_ref()
                    .is_some_and(|s| s.view.phase != ScreenPhase::Ended)
            }) {
                return Err(CommandError::Busy);
            }
            let d = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            let a = access(d, fp)
                .filter(|_| established(d))
                .ok_or(CommandError::NotConnected)?;
            if !d.feat.support.webcam {
                return Err(CommandError::NotSupported);
            }
            if !a.permitted {
                return Err(CommandError::NotPermitted);
            }
            if let Some(mode) = mode {
                let modes = d.feat.peer.and_then(|p| p.webcam_modes).unwrap_or(0);
                if mode > 8 || modes & (1 << (mode + 9 * u8::from(front))) == 0 {
                    return Err(CommandError::NotSupported);
                }
            }
            let now = Instant::now();
            let mut gate = Gate::default();
            let c = gate.request(&a, now).ok_or(CommandError::Busy)?;
            if !send(
                d,
                Message::WebcamStart {
                    stream: c.stream,
                    token: c.token,
                    front,
                    mode,
                },
                true,
            ) {
                return Err(CommandError::Busy);
            }
            d.feat.webcam = Some(WebcamSession {
                gate,
                owner: a.owner,
                stream: c.stream,
                deadline: now + webcam::CONSENT_TIMEOUT,
                cancel: cancel.clone(),
                sink: Some(tx),
                stats: stats.clone(),
                last_keyframe: None,
                front,
                last_adjust: None,
                view: ScreenView {
                    device_id: d.stored.id.clone(),
                    phase: ScreenPhase::Requested,
                    reason: None,
                    requested: requested_quality(mode),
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
            });
        }
        self.publish_webcam();
        Ok(ViewerStream {
            packets: rx,
            cancel,
            stats,
            awaiting_key: true,
        })
    }

    pub(in crate::engine) fn stop_webcam(&self) {
        {
            let mut state = self.lock();
            for d in state.devices.values_mut() {
                end(d, "stopped", true);
            }
        }
        self.publish_webcam();
    }

    pub(in crate::engine) fn webcam_keyframe(&self, owner: Option<(Fingerprint, Key16)>) {
        let mut state = self.lock();
        for (fp, d) in &mut state.devices {
            if !effective(d).webcam {
                continue;
            }
            let Some(s) = d.feat.webcam.as_mut() else {
                continue;
            };
            if s.view.phase != ScreenPhase::Streaming || owner.is_some_and(|o| o != (*fp, s.stream))
            {
                continue;
            }
            let now = Instant::now();
            if s.last_keyframe
                .is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
            {
                continue;
            }
            s.last_keyframe = Some(now);
            let stream = s.stream;
            send(d, Message::WebcamKeyframe { stream }, true);
        }
    }

    pub(in crate::engine) fn adjust_webcam(
        &self,
        control: u8,
        value: u16,
    ) -> Result<(), CommandError> {
        if control > 2 || value > 1000 || (control == 2 && value != 0 && value != 1000) {
            return Err(CommandError::InvalidInput("camera adjustment"));
        }
        let mut state = self.lock();
        for d in state.devices.values_mut() {
            if !established(d) || !effective(d).webcam {
                continue;
            }
            let Some(s) = d.feat.webcam.as_mut() else {
                continue;
            };
            if s.view.phase != ScreenPhase::Streaming || s.cancel.is_cancelled() {
                continue;
            }
            if s.view.requested.fps == 60 {
                return Err(CommandError::NotSupported);
            }
            let mask = d.feat.peer.and_then(|p| p.webcam_controls).unwrap_or(0);
            if mask & (1 << (control + 3 * u8::from(s.front))) == 0 {
                return Err(CommandError::NotSupported);
            }
            let now = Instant::now();
            if s.last_adjust
                .is_some_and(|t| now.duration_since(t) < Duration::from_millis(100))
            {
                return Err(CommandError::Busy);
            }
            s.last_adjust = Some(now);
            let stream = s.stream;
            return if send(
                d,
                Message::WebcamAdjust {
                    stream,
                    control,
                    value,
                },
                true,
            ) {
                Ok(())
            } else {
                Err(CommandError::Busy)
            };
        }
        Err(CommandError::NotPermitted)
    }

    fn claim_webcam(
        &self,
        fp: Fingerprint,
        c: Claim,
    ) -> Option<(
        Lease,
        mpsc::Sender<ViewerPacket>,
        Arc<StreamStats>,
        tokio_util::sync::CancellationToken,
    )> {
        let mut state = self.lock();
        let d = state.devices.get_mut(&fp)?;
        let a = access(d, fp)?;
        let s = d.feat.webcam.as_mut()?;
        let lease = s.gate.claim(&a, fp, c, Instant::now())?;
        let sink = s.sink.take()?;
        s.view.phase = ScreenPhase::Streaming;
        Some((lease, sink, s.stats.clone(), s.cancel.clone()))
    }

    fn webcam_closed(&self, fp: Fingerprint, stream: Key16, reason: &'static str) {
        {
            let mut state = self.lock();
            if let Some(d) = state.devices.get_mut(&fp)
                && d.feat.webcam.as_ref().is_some_and(|s| s.stream == stream)
            {
                end(d, reason, true);
            }
        }
        self.publish_webcam();
    }
}

pub(in crate::engine) async fn serve(
    shared: Arc<Shared>,
    mut socket: ServerStream,
    fp: Fingerprint,
) {
    let Some(c) = webcam::read_claim(&mut socket, &shared.cancel).await else {
        return;
    };
    let Some((lease, sink, stats, cancel)) = shared.claim_webcam(fp, c) else {
        return;
    };
    let lease_cancel = lease.cancellation();
    shared.publish_webcam();
    let reason = tokio::select! {
        biased;
        () = cancel.cancelled() => "stopped",
        () = lease_cancel.cancelled() => "disconnected",
        () = shared.cancel.cancelled() => "shutdown",
        () = sink.closed() => "viewer_gone",
        exit = super::screen_ops::receive(&mut socket, &sink, &stats, |delay| {
            if delay.is_none() { shared.webcam_keyframe(Some((fp, c.stream))); }
        }, || shared.publish_webcam()) => match exit {
            super::screen_ops::Exit::Malformed(_) => "malformed",
            _ => "network",
        }
    };
    drop(lease);
    drop(sink);
    shared.webcam_closed(fp, c.stream, reason);
    let _ = tokio::time::timeout(Duration::from_secs(1), socket.shutdown()).await;
}
