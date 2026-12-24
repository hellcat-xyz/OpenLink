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
pub async fn set_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    backend: State<'_, crate::backend::Backend>,
    settings: Settings,
) -> Result<Settings, String> {
    let mut settings = settings.normalized();
    // The download folder changes only through the native folder picker.
    settings.download_dir = state.settings().download_dir;
    state
        .update_settings(settings.clone())
        .map_err(|error| format!("Preferences could not be saved: {error}"))?;
    crate::apply_theme(&app, settings.theme);
    backend.configure_history(&settings).await;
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

/// The latest engine state. Later changes arrive as the `engine` event.
#[tauri::command]
pub fn get_engine(backend: State<'_, crate::backend::Backend>) -> crate::view::EngineView {
    backend.view()
}

/// Opens a pairing window with a new QR code (replacing a current one).
#[tauri::command]
pub async fn open_pairing(backend: State<'_, crate::backend::Backend>) -> Result<(), String> {
    backend
        .with_engine(async |engine| engine.open_pairing().map_err(|e| e.to_string()))
        .await
}

/// Closes the pairing window or dismisses its final state.
#[tauri::command]
pub async fn close_pairing(backend: State<'_, crate::backend::Backend>) -> Result<(), String> {
    backend
        .with_engine(async |engine| {
            engine.close_pairing();
            Ok(())
        })
        .await
}

/// Accepts or rejects exactly the request the user was shown.
#[tauri::command]
pub async fn decide_pairing(
    backend: State<'_, crate::backend::Backend>,
    request_id: f64,
    accept: bool,
) -> Result<(), String> {
    if !(0.0..=9_007_199_254_740_991.0).contains(&request_id) {
        return Err("Invalid pairing request.".into());
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let id = request_id as u64;
    backend
        .with_engine(async |engine| {
            engine
                .decide_pairing(id, accept)
                .map_err(|_| "This pairing request is no longer waiting.".to_owned())
        })
        .await
}

/// Sets a local name for a device (`None` or empty restores the reported name).
#[tauri::command]
pub async fn rename_device(
    backend: State<'_, crate::backend::Backend>,
    id: String,
    name: Option<String>,
) -> Result<(), String> {
    backend
        .with_engine(async |engine| engine.rename(&id, name).await.map_err(|e| e.to_string()))
        .await
}

/// Ends a device's session; it reconnects when its user asks.
#[tauri::command]
pub async fn disconnect_device(
    backend: State<'_, crate::backend::Backend>,
    id: String,
) -> Result<(), String> {
    backend
        .with_engine(async |engine| engine.disconnect(&id).map_err(|e| e.to_string()))
        .await
}

/// Revokes a device: it is told to unpair if connected and cannot reconnect.
#[tauri::command]
pub async fn forget_device(
    backend: State<'_, crate::backend::Backend>,
    id: String,
) -> Result<(), String> {
    backend
        .with_engine(async |engine| engine.forget(&id).await.map_err(|e| e.to_string()))
        .await
}

/// The Windows network category of one connected network.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct NetworkProfile {
    /// Adapter name, e.g. `Wi-Fi`.
    pub interface: String,
    /// `public`, `private`, `domain` or `unknown`.
    pub category: String,
}

/// Reads the network categories with `Get-NetConnectionProfile`. Public networks block inbound
/// connections unless the user allowed OpenLink there; OpenLink never changes firewall rules.
#[tauri::command]
pub async fn network_profiles() -> Result<Vec<NetworkProfile>, String> {
    tokio::task::spawn_blocking(read_network_profiles)
        .await
        .map_err(|e| e.to_string())?
}

fn read_network_profiles() -> Result<Vec<NetworkProfile>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-NetConnectionProfile | ForEach-Object { \"$($_.InterfaceAlias)`t$($_.NetworkCategory)\" }",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("Windows did not report network categories.".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(interface, category)| NetworkProfile {
            interface: interface.trim().to_owned(),
            category: match category.trim() {
                "Public" => "public",
                "Private" => "private",
                "DomainAuthenticated" => "domain",
                _ => "unknown",
            }
            .to_owned(),
        })
        .collect())
}
