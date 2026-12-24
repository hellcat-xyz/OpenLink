//! OpenLink desktop application: window, tray and typed IPC around the `openlink-core` engine.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod clipboard_win;
mod commands;
mod feature_bridge;
mod feature_commands;
mod features_view;
mod files;
mod keystore;
mod settings;
mod toast;
mod tray;
mod view;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, Emitter, Manager, WindowEvent};

use settings::{Settings, SettingsFile, ThemePreference};

/// Event asking the UI to open a view, e.g. `pair` from the tray menu.
pub const UI_REQUEST_EVENT: &str = "ui-request";

/// State shared by commands, tray and window handlers.
pub struct AppState {
    settings: Mutex<Settings>,
    file: SettingsFile,
    quitting: AtomicBool,
}

impl AppState {
    fn settings(&self) -> Settings {
        self.settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn update_settings(&self, settings: Settings) -> std::io::Result<()> {
        self.file.save(&settings)?;
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        Ok(())
    }
}

/// The tauri-specta builder: commands and types exposed to the frontend.
fn specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .commands(tauri_specta::collect_commands![
            commands::get_app_info,
            commands::get_settings,
            commands::set_settings,
            commands::quit_app,
            commands::get_engine,
            commands::open_pairing,
            commands::close_pairing,
            commands::decide_pairing,
            commands::rename_device,
            commands::disconnect_device,
            commands::forget_device,
            commands::network_profiles,
            feature_commands::get_features,
            feature_commands::set_device_permissions,
            feature_commands::dismiss_notification,
            feature_commands::mark_notifications_seen,
            feature_commands::hide_notification,
            feature_commands::refresh_notifications,
            feature_commands::get_notification_icon,
            feature_commands::send_clipboard_text,
            feature_commands::send_current_clipboard,
            feature_commands::get_clipboard_text,
            feature_commands::copy_clipboard_item,
            feature_commands::delete_clipboard_items,
            files::get_files,
            files::pick_files_to_send,
            files::send_dropped_files,
            files::discard_dropped_files,
            files::respond_file_offer,
            files::cancel_file_transfer,
            files::clear_file_transfers,
            files::open_transferred_file,
            files::reveal_transferred_file,
            files::open_download_folder,
            files::choose_download_folder,
        ])
        .typ::<view::EngineView>()
        .typ::<features_view::FeaturesView>()
        .typ::<files::FilesView>()
        .typ::<files::DroppedFiles>()
}

/// Applies a theme preference to the native window frame. The web content follows through
/// `prefers-color-scheme` for `System` and through its own attribute otherwise.
pub fn apply_theme(app: &AppHandle, theme: ThemePreference) {
    if let Some(window) = app.get_webview_window("main") {
        let theme = match theme {
            ThemePreference::System => None,
            ThemePreference::Light => Some(tauri::Theme::Light),
            ThemePreference::Dark => Some(tauri::Theme::Dark),
        };
        let _ = window.set_theme(theme);
    }
}

/// Ends the application: closes every session gracefully, withdraws the mDNS record, flushes
/// trust writes, then exits.
pub fn quit(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>()
        && state.quitting.swap(true, Ordering::SeqCst)
    {
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = app.try_state::<backend::Backend>() {
            backend.shutdown().await;
        }
        app.exit(0);
    });
}

/// Shows the window and asks the UI to open the pairing dialog.
pub fn request_pairing(app: &AppHandle) {
    open_view(app, "pair");
}

/// Shows the window and asks the UI to open a view: `pair`, `clipboard`, `notifications` or
/// `notifications:<device>:<key>` (a clicked toast).
pub fn open_view(app: &AppHandle, view: &str) {
    commands::show_main_window(app);
    let _ = app.emit(UI_REQUEST_EVENT, view.to_owned());
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let specta = specta_builder();
    let start_hidden_flag = std::env::args().any(|arg| arg == "--minimized");

    let result = tauri::Builder::default()
        // Must be the first plugin: a second launch focuses the running instance and exits.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            commands::show_main_window(app);
        }))
        // Native file and folder pickers, used only from Rust commands; the web view has no
        // dialog or filesystem permission.
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(specta.invoke_handler())
        .setup(move |app| {
            specta.mount_events(app)?;
            let dir = app.path().app_config_dir()?;
            let file = SettingsFile::new(&dir);
            let settings = file.load();
            let start_hidden = start_hidden_flag || settings.start_minimized;
            let theme = settings.theme;
            app.manage(AppState {
                settings: Mutex::new(settings),
                file,
                quitting: AtomicBool::new(false),
            });
            app.manage(backend::Backend::new(commands::computer_name()));
            app.manage(files::DropStore::default());
            let handle = app.handle().clone();
            apply_theme(&handle, theme);
            tray::create(&handle)?;
            backend::start(handle.clone());
            if !start_hidden {
                commands::show_main_window(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(drop) = event {
                files::on_drag_drop(window.app_handle(), drop);
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let Some(state) = app.try_state::<AppState>() else {
                    return;
                };
                if state.quitting.load(Ordering::SeqCst) {
                    return;
                }
                api.prevent_close();
                if state.settings().close_to_tray {
                    let _ = window.hide();
                } else {
                    quit(app);
                }
            }
        })
        .run(tauri::generate_context!());
    if let Err(error) = result {
        tracing::error!(%error, "OpenLink failed to start");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod bindings {
    /// Regenerates `src/lib/bindings.ts`. Run with `cargo test -p openlink-desktop`.
    #[test]
    fn export_typescript_bindings() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/lib/bindings.ts");
        let result = super::specta_builder().export(specta_typescript::Typescript::default(), path);
        assert!(result.is_ok(), "{result:?}");
    }
}
