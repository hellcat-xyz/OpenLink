//! OpenLink desktop application: window, tray and typed IPC around the `openlink-core` engine.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod backend;
mod camera_host;
mod clipboard_win;
mod commands;
mod explorer;
mod feature_bridge;
mod feature_commands;
mod features_view;
mod files;
mod gallery;
mod keystore;
mod screen;
mod settings;
mod toast;
mod tray;
mod view;
mod window;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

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
            feature_commands::reply_notification,
            feature_commands::media_control,
            feature_commands::get_media_artwork,
            feature_commands::ring_phone,
            screen::get_screen,
            screen::get_webcam,
            screen::start_webcam,
            screen::read_webcam_packet,
            screen::stop_webcam,
            screen::request_webcam_keyframe,
            screen::adjust_webcam,
            explorer::explorer_start,
            explorer::explorer_stop,
            explorer::explorer_page,
            explorer::explorer_preview,
            explorer::explorer_transfer,
            explorer::explorer_progress,
            explorer::explorer_cancel,
            gallery::gallery_start,
            gallery::gallery_stop,
            gallery::gallery_list,
            gallery::gallery_thumbnail,
            gallery::gallery_read,
            gallery::gallery_download,
            gallery::gallery_video,
            gallery::gallery_close_video,
            screen::start_screen,
            screen::read_screen_packet,
            screen::stop_screen,
            screen::request_screen_keyframe,
            screen::set_screen_quality,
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
            window::window_ready,
            autostart::get_launch_at_login,
            autostart::set_launch_at_login,
        ])
        .typ::<view::EngineView>()
        .typ::<features_view::FeaturesView>()
        .typ::<files::FilesView>()
        .typ::<files::DroppedFiles>()
        .typ::<screen::ScreenStateView>()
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
    window::save_bounds(app);
    if let Some(window) = app.get_webview_window(window::MAIN) {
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
    window::open_view(app, view);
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
        .register_asynchronous_uri_scheme_protocol("gallery", gallery::protocol)
        .invoke_handler(specta.invoke_handler())
        .setup(move |app| {
            specta.mount_events(app)?;
            let dir = app.path().app_config_dir()?;
            let file = SettingsFile::new(&dir);
            let settings = file.load();
            let start_hidden = start_hidden_flag || settings.start_minimized;
            let keep_window = !settings.background_memory_saver;
            app.manage(window::WindowState::new(&dir));
            app.manage(AppState {
                settings: Mutex::new(settings),
                file,
                quitting: AtomicBool::new(false),
            });
            app.manage(backend::Backend::new(commands::computer_name()));
            app.manage(files::DropStore::default());
            app.manage(screen::ScreenState::default());
            app.manage(screen::WebcamState::default());
            app.manage(explorer::ExplorerState::default());
            app.manage(gallery::GalleryState::default());
            let handle = app.handle().clone();
            tray::create(&handle)?;
            backend::start(handle.clone());
            // In the tray with the memory saver on, no window (and no WebView2) exists until
            // the user opens OpenLink.
            if !start_hidden {
                window::show(&handle);
            } else if keep_window {
                window::create_hidden(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::DragDrop(drop) => files::on_drag_drop(window.app_handle(), drop),
            WindowEvent::Destroyed => {
                screen::viewer_gone(window.app_handle());
                screen::webcam_viewer_gone(window.app_handle());
                explorer::viewer_gone(window.app_handle());
                gallery::viewer_gone(window.app_handle());
                window::on_destroyed(window.app_handle());
            }
            WindowEvent::CloseRequested { api, .. } => {
                let app = window.app_handle();
                let Some(state) = app.try_state::<AppState>() else {
                    return;
                };
                if state.quitting.load(Ordering::SeqCst) {
                    return;
                }
                let settings = state.settings();
                window::save_bounds(app);
                if !settings.close_to_tray {
                    api.prevent_close();
                    quit(app);
                } else if !settings.background_memory_saver {
                    api.prevent_close();
                    screen::viewer_gone(app);
                    screen::webcam_viewer_gone(app);
                    explorer::viewer_gone(app);
                    gallery::viewer_gone(app);
                    let _ = window.hide();
                }
                // Otherwise the window closes and is destroyed; the process keeps running.
            }
            _ => {}
        })
        .build(tauri::generate_context!());
    let app = match result {
        Ok(app) => app,
        Err(error) => {
            tracing::error!(%error, "OpenLink failed to start");
            std::process::exit(1);
        }
    };
    app.run(|app, event| {
        // Closing the last window must not end the process: the engine and tray keep running.
        // `quit` exits with an explicit code, which is allowed.
        if let RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            let quitting = app
                .try_state::<AppState>()
                .is_some_and(|s| s.quitting.load(Ordering::SeqCst));
            if !quitting {
                api.prevent_exit();
            }
        }
    });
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
