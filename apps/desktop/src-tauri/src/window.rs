//! The main window's lifecycle.
//!
//! The engine, tray, toasts and clipboard listener live in Rust and never depend on the window.
//! With the background memory saver on (the default), closing to the tray destroys the window and
//! its WebView2 processes; opening OpenLink again creates a new window that loads the current
//! state through the usual `get_*` commands. With it off, the window is only hidden.
//!
//! Every create-or-show request runs on the main thread, so concurrent requests from the tray,
//! a second launch and a toast click cannot create two windows. A new window stays hidden until
//! the web content reports `window_ready`, which avoids an empty frame and hands over a view
//! requested before the page could listen (for example a clicked toast).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow};

/// Label of the main window in `tauri.conf.json` (`"create": false`).
pub const MAIN: &str = "main";
/// Shows a window anyway if its content did not report ready in time.
const READY_FALLBACK: Duration = Duration::from_secs(3);

#[derive(Default)]
struct Inner {
    /// The current window's content is loaded and listening for `ui-request`.
    ready: bool,
    /// Show the window once ready (false for a window created hidden at startup).
    show_on_ready: bool,
    /// The latest view requested before the content was ready.
    pending: Option<String>,
    /// Increases with every window created or destroyed; a ready fallback timer acts only on
    /// the window generation that started it.
    generation: u64,
}

/// Window lifecycle state, managed by Tauri.
pub struct WindowState {
    inner: Mutex<Inner>,
    bounds_path: PathBuf,
}

impl WindowState {
    /// State whose window bounds are stored in `dir`.
    pub fn new(dir: &Path) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            bounds_path: dir.join("window.json"),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Saved outer position and inner size in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Bounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
}

/// Whether the main window exists, i.e. whether anything listens to UI events.
pub fn exists(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN).is_some()
}

/// Shows the main window, creating it if it does not exist.
pub fn show(app: &AppHandle) {
    if let Some(state) = app.try_state::<WindowState>() {
        state.lock().show_on_ready = true;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || show_or_create(&handle, true));
}

/// Creates the window hidden, for a start in the tray with the memory saver off.
pub fn create_hidden(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || show_or_create(&handle, false));
}

/// Shows the window and asks its content to open `view`, now or once it is ready.
pub fn open_view(app: &AppHandle, view: &str) {
    let ready = app.try_state::<WindowState>().is_some_and(|state| {
        let mut inner = state.lock();
        if !inner.ready {
            inner.pending = Some(view.to_owned());
        }
        inner.ready
    });
    show(app);
    if ready {
        let _ = app.emit(crate::UI_REQUEST_EVENT, view.to_owned());
    }
}

fn reveal(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

fn show_or_create(app: &AppHandle, visible: bool) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let ready = app
            .try_state::<WindowState>()
            .is_some_and(|state| state.lock().ready);
        // A window still loading is shown by `window_ready`.
        if visible && ready {
            reveal(&window);
        }
        return;
    }
    let Some(config) = app.config().app.windows.iter().find(|w| w.label == MAIN) else {
        return;
    };
    let window = match tauri::WebviewWindowBuilder::from_config(app, config).and_then(|b| b.build())
    {
        Ok(window) => window,
        Err(error) => {
            tracing::error!(%error, "main window could not be created");
            return;
        }
    };
    let mut generation = 0;
    if let Some(state) = app.try_state::<WindowState>() {
        let mut inner = state.lock();
        inner.ready = false;
        inner.show_on_ready = visible;
        inner.generation += 1;
        generation = inner.generation;
        drop(inner);
        restore_bounds(app, &window, &state.bounds_path);
    }
    if let Some(settings) = app.try_state::<crate::AppState>() {
        crate::apply_theme(app, settings.settings().theme);
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(READY_FALLBACK).await;
        let Some(state) = handle.try_state::<WindowState>() else {
            return;
        };
        let show = {
            let inner = state.lock();
            fallback_applies(&inner, generation)
        };
        if show && let Some(window) = handle.get_webview_window(MAIN) {
            tracing::warn!("window content did not report ready; showing it anyway");
            reveal(&window);
        }
    });
}

/// Whether a fallback timer started for window `generation` should still show the window: it
/// is the current window, its content has not reported ready, and showing was requested.
fn fallback_applies(inner: &Inner, generation: u64) -> bool {
    inner.generation == generation && !inner.ready && inner.show_on_ready
}

/// Called by the content once it has rendered: shows the window if it was requested and returns
/// the view requested while it loaded.
#[tauri::command]
pub fn window_ready(app: AppHandle, state: State<'_, WindowState>) -> Option<String> {
    let (show, pending) = {
        let mut inner = state.lock();
        inner.ready = true;
        (inner.show_on_ready, inner.pending.take())
    };
    if show && let Some(window) = app.get_webview_window(MAIN) {
        reveal(&window);
    }
    pending
}

/// The window was destroyed: a new one starts over.
pub fn on_destroyed(app: &AppHandle) {
    if let Some(state) = app.try_state::<WindowState>() {
        let mut inner = state.lock();
        inner.ready = false;
        inner.show_on_ready = false;
        inner.generation += 1;
    }
}

/// Saves the window's position and size, keeping the last normal bounds while maximized.
pub fn save_bounds(app: &AppHandle) {
    let (Some(window), Some(state)) =
        (app.get_webview_window(MAIN), app.try_state::<WindowState>())
    else {
        return;
    };
    if window.is_minimized().unwrap_or(true) || !window.is_visible().unwrap_or(false) {
        return;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let bounds = if maximized {
        match load(&state.bounds_path) {
            Some(previous) => Bounds {
                maximized: true,
                ..previous
            },
            None => return,
        }
    } else {
        let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) else {
            return;
        };
        Bounds {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
            maximized: false,
        }
    };
    if let Ok(bytes) = serde_json::to_vec(&bounds) {
        if let Some(dir) = state.bounds_path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Err(error) = fs::write(&state.bounds_path, bytes) {
            tracing::debug!(%error, "window bounds not saved");
        }
    }
}

fn load(path: &Path) -> Option<Bounds> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// A rectangle as (left, top, right, bottom).
type Rect = (i64, i64, i64, i64);

/// Bounds are used only if the title bar's middle lies on a connected monitor and the window
/// fits on it, so a window saved on a disconnected or rearranged monitor opens centered.
fn usable(bounds: &Bounds, monitors: &[Rect]) -> bool {
    let probe_x = i64::from(bounds.x) + i64::from(bounds.width) / 2;
    let probe_y = i64::from(bounds.y) + 16;
    monitors.iter().any(|&(left, top, right, bottom)| {
        (left..right).contains(&probe_x)
            && (top..bottom).contains(&probe_y)
            && i64::from(bounds.width) <= right - left
            && i64::from(bounds.height) <= bottom - top
    })
}

fn restore_bounds(app: &AppHandle, window: &WebviewWindow, path: &Path) {
    let Some(bounds) = load(path) else {
        return;
    };
    let monitors: Vec<Rect> = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let (p, s) = (m.position(), m.size());
            (
                i64::from(p.x),
                i64::from(p.y),
                i64::from(p.x) + i64::from(s.width),
                i64::from(p.y) + i64::from(s.height),
            )
        })
        .collect();
    if !usable(&bounds, &monitors) {
        return;
    }
    // Position first: moving across monitors with different scaling resizes the window.
    let _ = window.set_position(PhysicalPosition::new(bounds.x, bounds.y));
    let _ = window.set_size(PhysicalSize::new(bounds.width, bounds.height));
    if bounds.maximized {
        let _ = window.maximize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_fallback_acts_only_on_its_own_window() {
        let mut inner = Inner {
            show_on_ready: true,
            generation: 1,
            ..Inner::default()
        };
        assert!(fallback_applies(&inner, 1));
        // Closed and reopened before the timer fired: the old timer must not act.
        inner.generation = 3;
        assert!(!fallback_applies(&inner, 1));
        assert!(fallback_applies(&inner, 3));
        inner.ready = true;
        assert!(!fallback_applies(&inner, 3));
    }

    #[test]
    fn bounds_off_screen_or_too_large_are_ignored() {
        let monitors = [(0, 0, 1920, 1080), (1920, 0, 4480, 1440)];
        let at = |x, y, width, height| Bounds {
            x,
            y,
            width,
            height,
            maximized: false,
        };
        assert!(usable(&at(100, 100, 1040, 680), &monitors));
        assert!(usable(&at(2000, 50, 1200, 800), &monitors));
        // The second monitor was disconnected or the window lies above every monitor.
        assert!(!usable(&at(2000, 50, 1200, 800), &monitors[..1]));
        assert!(!usable(&at(100, -400, 1040, 680), &monitors));
        assert!(!usable(&at(0, 0, 3000, 680), &monitors[..1]));
        assert!(!usable(&at(0, 0, 1040, 680), &[]));
    }
}
