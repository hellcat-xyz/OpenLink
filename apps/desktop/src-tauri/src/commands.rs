//! Typed IPC commands. Every command here is listed in `build.rs` and granted in
//! `capabilities/main.json`; the TypeScript bindings are generated from these signatures.

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::AppState;
use crate::settings::Settings;

/// Static information about this PC and build.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct AppInfo {
    /// Application version.
    pub version: String,
    /// The Windows computer name, used as this PC's device name.
    pub computer_name: String,
}

/// The computer name, limited to the protocol's 63-byte device-name limit.
pub fn computer_name() -> String {
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    let name = name.trim();
    if name.is_empty() {
        return "Windows PC".to_owned();
    }
    let mut end = name.len().min(63);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_owned()
}

/// Application version and this PC's name.
#[tauri::command]
pub fn get_app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        computer_name: computer_name(),
    }
}

/// Current preferences.
#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings()
}

/// Saves preferences and applies them. Returns the stored value.
#[tauri::command]
pub fn set_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<Settings, String> {
    state
        .update_settings(settings.clone())
        .map_err(|error| format!("Preferences could not be saved: {error}"))?;
    crate::apply_theme(&app, settings.theme);
    Ok(settings)
}

/// Quits the application, ending every connection gracefully.
#[tauri::command]
pub fn quit_app(app: AppHandle) {
    crate::quit(&app);
}

/// Shows and focuses the main window.
pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
