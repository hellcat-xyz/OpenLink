//! Screen mirroring commands and the video path to the viewer.
//!
//! WebView2 requests one raw binary packet at a time for WebCodecs. This keeps the engine's
//! bounded queue in control of backpressure even if the webview stalls. State changes use
//! the small `screen` event.

use std::sync::{Arc, Mutex, PoisonError};

use openlink_core::engine::screen::{ScreenPhase, ScreenSnapshot, ViewerStream};
use openlink_core::protocol::ScreenQuality;
use serde::{Deserialize, Serialize};
use tauri::ipc::{InvokeResponseBody, IpcResponse};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::backend::Backend;

/// Event carrying a [`ScreenStateView`].
pub const SCREEN_EVENT: &str = "screen";

/// One viewer packet as a raw binary IPC response.
#[derive(specta::Type)]
#[specta(type = specta_typescript::Unknown)]
pub struct ScreenPacket(Vec<u8>);

impl IpcResponse for ScreenPacket {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        Ok(InvokeResponseBody::Raw(self.0))
    }
}

/// Quality presets. The phone treats them as upper bounds and reports what it achieves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ScreenPreset {
    /// 720p-class, 60 fps, 5 Mbit/s.
    Performance,
    /// 1080p-class, 60 fps, 10 Mbit/s.
    Balanced,
    /// 720p-class, 30 fps, 3 Mbit/s.
    BatterySaver,
    /// The custom values.
    Custom,
}

/// Requested quality.
#[derive(Debug, Clone, Copy, Deserialize, specta::Type)]
pub struct ScreenQualityInput {
    /// Preset.
    pub preset: ScreenPreset,
    /// Custom: shorter side in pixels (360 to 1440).
    pub short_side: Option<u16>,
    /// Custom: frames per second (15 to 60).
    pub fps: Option<u8>,
    /// Custom: bitrate in kbit/s (1000 to 20000).
    pub bitrate_kbps: Option<u32>,
}

impl ScreenQualityInput {
    fn quality(self) -> ScreenQuality {
        let (short_side, fps, kbps) = match self.preset {
            ScreenPreset::Performance => (720, 60, 5_000),
            ScreenPreset::Balanced => (1080, 60, 10_000),
            ScreenPreset::BatterySaver => (720, 30, 3_000),
            ScreenPreset::Custom => (
                self.short_side.unwrap_or(1080).clamp(360, 1440),
                self.fps.unwrap_or(60).clamp(15, 60),
                self.bitrate_kbps.unwrap_or(8_000).clamp(1_000, 20_000),
            ),
        };
        ScreenQuality {
            short_side,
            fps,
            bitrate: kbps * 1000,
        }
    }
}

/// The active or last stream, for the UI.
#[derive(Debug, Clone, Default, PartialEq, Serialize, specta::Type)]
pub struct ScreenStateView {
    /// Generation owning system camera delivery while the window is closed.
    pub virtual_camera: Option<u32>,
    /// Viewer generation for an approved webcam request.
    pub webcam_viewer: Option<u32>,
    /// Requested camera facing.
    pub webcam_front: Option<bool>,
    /// Device id, when a stream exists.
    pub device: Option<String>,
    /// `requested`, `waiting`, `starting`, `streaming`, `ended`, or `idle`.
    pub phase: String,
    /// Why it ended (wire reason).
    pub reason: Option<String>,
    /// Requested shorter side, fps and bitrate.
    pub requested_short_side: u16,
    /// Requested frame rate.
    pub requested_fps: u8,
    /// Requested bitrate, bits per second.
    pub requested_bitrate: u32,
    /// Encoded width reported by the phone.
    pub width: Option<u16>,
    /// Encoded height reported by the phone.
    pub height: Option<u16>,
    /// Frame-rate bound reported by the phone.
    pub fps: Option<u8>,
    /// Current encoder target bitrate reported by the phone.
    pub target_bitrate: Option<u32>,
    /// Phone encoder name.
    pub encoder: Option<String>,
    /// Whether Android reports the encoder as hardware accelerated.
    pub hardware_encoder: Option<bool>,
    /// Pictures received.
    pub frames: f64,
    /// IDR pictures received.
    pub keyframes: f64,
    /// Pictures dropped on this PC before decoding.
    pub dropped: f64,
    /// Measured received bitrate, bits per second.
    pub received_bitrate: u32,
    /// Measured received pictures per second.
    pub received_fps: u32,
    /// One-way queueing delay (phone encoder → PC) above its minimum of the last 5 to 10 s, ms.
    /// Not glass-to-glass latency.
    pub queue_delay_ms: u32,
}

#[allow(clippy::cast_precision_loss)]
fn view_of(snapshot: &ScreenSnapshot) -> ScreenStateView {
    let Some(s) = &snapshot.session else {
        return ScreenStateView {
            phase: "idle".into(),
            ..ScreenStateView::default()
        };
    };
    ScreenStateView {
        virtual_camera: None,
        webcam_viewer: None,
        webcam_front: None,
        device: Some(s.device_id.clone()),
        phase: match s.phase {
            ScreenPhase::Requested => "requested",
            ScreenPhase::Waiting => "waiting",
            ScreenPhase::Starting => "starting",
            ScreenPhase::Streaming => "streaming",
            ScreenPhase::Ended => "ended",
        }
        .into(),
        reason: s.reason.map(str::to_owned),
        requested_short_side: s.requested.short_side,
        requested_fps: s.requested.fps,
        requested_bitrate: s.requested.bitrate,
        width: s.size.map(|(w, _)| w),
        height: s.size.map(|(_, h)| h),
        fps: s.fps,
        target_bitrate: s.target_bitrate,
        encoder: s.encoder.clone(),
        hardware_encoder: s.hardware,
        frames: s.frames as f64,
        keyframes: s.keyframes as f64,
        dropped: s.dropped as f64,
        received_bitrate: s.received_bitrate,
        received_fps: s.received_fps,
        queue_delay_ms: s.delay_ms,
    }
}

/// The latest stream state, kept for windows that open later.
#[derive(Default)]
pub struct ScreenState {
    view: Mutex<ScreenStateView>,
    reader: Arc<Mutex<ReaderSlot>>,
}

#[derive(Default)]
struct ReaderSlot {
    native: bool,
    front: bool,
    id: u32,
    stream: Option<Arc<tokio::sync::Mutex<ViewerStream>>>,
}

fn viewer_owns(slot: &ReaderSlot, viewer: u32) -> bool {
    slot.id == viewer && slot.stream.is_some()
}

/// Bridges screen snapshots to the `screen` event.
pub fn start(app: &AppHandle, mut rx: tokio::sync::watch::Receiver<ScreenSnapshot>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let view = view_of(&rx.borrow_and_update());
            if let Some(state) = app.try_state::<ScreenState>() {
                *state.view.lock().unwrap_or_else(PoisonError::into_inner) = view.clone();
            }
            if crate::window::exists(&app) {
                let _ = app.emit(SCREEN_EVENT, view);
            }
            if rx.changed().await.is_err() {
                break;
            }
        }
    });
}

/// Ends mirroring because its viewer went away (window hidden or destroyed). Never capture for
/// an invisible window.
pub fn viewer_gone(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = app.try_state::<Backend>() {
            let _ = backend
                .with_engine(async |e| {
                    let state = app.state::<ScreenState>();
                    let mut slot = state.reader.lock().unwrap_or_else(PoisonError::into_inner);
                    e.stop_screen();
                    slot.stream = None;
                    Ok(())
                })
                .await;
        }
    });
}

/// The current stream state. Later changes arrive as the `screen` event.
#[tauri::command]
pub fn get_screen(state: State<'_, ScreenState>) -> ScreenStateView {
    state
        .view
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Asks the phone to share its screen and returns the local viewer generation.
#[tauri::command]
pub async fn start_screen(
    backend: State<'_, Backend>,
    state: State<'_, ScreenState>,
    device: String,
    quality: ScreenQualityInput,
) -> Result<u32, String> {
    let reader = Arc::clone(&state.reader);
    backend
        .with_engine(async |e| {
            let mut slot = reader.lock().unwrap_or_else(PoisonError::into_inner);
            let stream = e
                .start_screen(&device, quality.quality())
                .map_err(|e| e.to_string())?;
            let cancelled = stream.cancelled();
            slot.id = slot.id.wrapping_add(1);
            let id = slot.id;
            slot.stream = Some(Arc::new(tokio::sync::Mutex::new(stream)));
            let reader = Arc::clone(&reader);
            tauri::async_runtime::spawn(async move {
                cancelled.await;
                let mut slot = reader.lock().unwrap_or_else(PoisonError::into_inner);
                if slot.id == id {
                    slot.stream = None;
                }
            });
            Ok(id)
        })
        .await
}

/// Waits for one binary video packet. An empty response ends this viewer generation.
#[tauri::command]
pub async fn read_screen_packet(
    state: State<'_, ScreenState>,
    viewer: u32,
) -> Result<ScreenPacket, String> {
    let stream = {
        let slot = state.reader.lock().unwrap_or_else(PoisonError::into_inner);
        slot.stream.as_ref().filter(|_| slot.id == viewer).cloned()
    };
    let Some(stream) = stream else {
        return Ok(ScreenPacket(Vec::new()));
    };
    let mut reader = stream
        .try_lock()
        .map_err(|_| "A screen read is already pending.")?;
    Ok(ScreenPacket(
        reader.recv().await.map_or_else(Vec::new, |packet| packet.0),
    ))
}

/// Stops mirroring.
#[tauri::command]
pub async fn stop_screen(
    backend: State<'_, Backend>,
    state: State<'_, ScreenState>,
    viewer: u32,
) -> Result<(), String> {
    backend
        .with_engine(async |e| {
            let mut slot = state.reader.lock().unwrap_or_else(PoisonError::into_inner);
            if viewer_owns(&slot, viewer) {
                e.stop_screen();
                slot.stream = None;
            }
            Ok(())
        })
        .await
}

/// Asks the phone for an IDR picture (the decoder needs to resynchronize). Rate limited.
#[tauri::command]
pub async fn request_screen_keyframe(
    backend: State<'_, Backend>,
    state: State<'_, ScreenState>,
    viewer: u32,
) -> Result<(), String> {
    backend
        .with_engine(async |e| {
            let slot = state.reader.lock().unwrap_or_else(PoisonError::into_inner);
            if viewer_owns(&slot, viewer) {
                e.control_screen(true, None).map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .await
}

/// Changes the quality bounds of the running stream.
#[tauri::command]
pub async fn set_screen_quality(
    backend: State<'_, Backend>,
    state: State<'_, ScreenState>,
    viewer: u32,
    quality: ScreenQualityInput,
) -> Result<(), String> {
    backend
        .with_engine(async |e| {
            let slot = state.reader.lock().unwrap_or_else(PoisonError::into_inner);
            if !viewer_owns(&slot, viewer) {
                return Err("This viewer has closed.".into());
            }
            e.control_screen(false, Some(quality.quality()))
                .map_err(|e| e.to_string())
        })
        .await
}

/// Independent camera preview state and viewer generation.
#[derive(Default)]
pub struct WebcamState(ScreenState, tokio::sync::Mutex<()>);

/// Publishes webcam state without retaining a decoder or requiring a window.
pub fn start_webcam_bridge(app: &AppHandle, mut rx: tokio::sync::watch::Receiver<ScreenSnapshot>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let mut view = view_of(&rx.borrow_and_update());
            if let Some(state) = app.try_state::<WebcamState>() {
                let slot = state
                    .0
                    .reader
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let active = view.phase != "ended"
                    && view.phase != "idle"
                    && (slot.native || slot.stream.is_some());
                view.virtual_camera = (slot.native && active).then_some(slot.id);
                view.webcam_viewer = active.then_some(slot.id);
                view.webcam_front = active.then_some(slot.front);
                *state.0.view.lock().unwrap_or_else(PoisonError::into_inner) = view.clone();
            }
            if crate::window::exists(&app) {
                let _ = app.emit("webcam", view);
            }
            if rx.changed().await.is_err() {
                break;
            }
        }
    });
}

/// Ends the preview when the window is destroyed or hidden.
pub fn webcam_viewer_gone(app: &AppHandle) {
    let state = app.state::<WebcamState>();
    let id = state
        .0
        .reader
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .id;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = app.try_state::<Backend>() {
            let _ = backend
                .with_engine(async |e| {
                    let state = app.state::<WebcamState>();
                    let mut slot = state
                        .0
                        .reader
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    if slot.native || slot.id != id {
                        return Ok(());
                    }
                    e.stop_webcam();
                    slot.stream = None;
                    Ok(())
                })
                .await;
        }
    });
}

/// Current camera session state.
#[tauri::command]
pub fn get_webcam(state: State<'_, WebcamState>) -> ScreenStateView {
    state
        .0
        .view
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Request a fresh camera session. Phone approval is mandatory.
#[tauri::command]
pub async fn start_webcam(
    backend: State<'_, Backend>,
    state: State<'_, WebcamState>,
    device: String,
    front: bool,
    virtual_camera: Option<bool>,
    mode: Option<u8>,
) -> Result<u32, String> {
    let reader = Arc::clone(&state.0.reader);
    let _start = state.1.lock().await;
    let native = virtual_camera.unwrap_or(false);
    let host = if native {
        {
            let slot = reader.lock().unwrap_or_else(PoisonError::into_inner);
            if slot.native || slot.stream.is_some() {
                return Err("A camera session is already active.".into());
            }
        }
        Some(
            crate::camera_host::launch(if mode.is_some_and(|m| m <= 8 && m % 3 == 2) {
                60
            } else {
                30
            })
            .await?,
        )
    } else {
        None
    };
    backend
        .with_engine(async |e| {
            let mut slot = reader.lock().unwrap_or_else(PoisonError::into_inner);
            let stream = e
                .start_webcam_mode(&device, front, mode)
                .map_err(|e| e.to_string())?;
            let cancelled = stream.cancelled();
            slot.id = slot.id.wrapping_add(1);
            let id = slot.id;
            slot.native = native;
            slot.front = front;
            if let Some(child) = host {
                tauri::async_runtime::spawn(crate::camera_host::deliver(child, stream));
                slot.stream = None;
            } else {
                slot.stream = Some(Arc::new(tokio::sync::Mutex::new(stream)));
            }
            let reader = Arc::clone(&reader);
            tauri::async_runtime::spawn(async move {
                cancelled.await;
                let mut slot = reader.lock().unwrap_or_else(PoisonError::into_inner);
                if slot.id == id {
                    slot.native = false;
                    slot.stream = None;
                }
            });
            Ok(id)
        })
        .await
}

/// Reads one camera packet; only one read per viewer is permitted.
#[tauri::command]
pub async fn read_webcam_packet(
    state: State<'_, WebcamState>,
    viewer: u32,
) -> Result<ScreenPacket, String> {
    let stream = {
        let slot = state
            .0
            .reader
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        slot.stream.as_ref().filter(|_| slot.id == viewer).cloned()
    };
    let Some(stream) = stream else {
        return Ok(ScreenPacket(Vec::new()));
    };
    let mut reader = stream
        .try_lock()
        .map_err(|_| "A webcam read is already pending.")?;
    Ok(ScreenPacket(
        reader.recv().await.map_or_else(Vec::new, |p| p.0),
    ))
}

/// Stops only the webcam session belonging to this viewer.
#[tauri::command]
pub async fn stop_webcam(
    backend: State<'_, Backend>,
    state: State<'_, WebcamState>,
    viewer: u32,
) -> Result<(), String> {
    backend
        .with_engine(async |e| {
            let mut slot = state
                .0
                .reader
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if slot.id == viewer && (slot.native || slot.stream.is_some()) {
                e.stop_webcam();
                slot.stream = None;
            }
            Ok(())
        })
        .await
}

/// Requests a keyframe for the current authorized camera viewer.
#[tauri::command]
pub async fn request_webcam_keyframe(
    backend: State<'_, Backend>,
    state: State<'_, WebcamState>,
    viewer: u32,
) -> Result<(), String> {
    backend
        .with_engine(async |e| {
            let slot = state
                .0
                .reader
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if viewer_owns(&slot, viewer) {
                e.webcam_keyframe();
            }
            Ok(())
        })
        .await
}

/// Adjust the current camera. A stale viewer cannot affect a new session.
#[tauri::command]
pub async fn adjust_webcam(
    backend: State<'_, Backend>,
    state: State<'_, WebcamState>,
    viewer: u32,
    control: u8,
    value: u16,
) -> Result<(), String> {
    backend
        .with_engine(async |e| {
            let slot = state
                .0
                .reader
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if slot.id != viewer || !(slot.native || slot.stream.is_some()) {
                return Err("The camera session has ended.".into());
            }
            e.adjust_webcam(control, value).map_err(|e| e.to_string())
        })
        .await
}
