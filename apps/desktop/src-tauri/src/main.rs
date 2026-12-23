//! OpenLink desktop application: window, tray and typed IPC around the `openlink-core` engine.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod settings;
mod tray;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, Manager, WindowEvent};

use settings::{Settings, SettingsFile, ThemePreference};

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

/// The tauri-specta builder: commands and events exposed to the frontend.
fn specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new().commands(tauri_specta::collect_commands![
        commands::get_app_info,
        commands::get_settings,
        commands::set_settings,
        commands::quit_app,
    ])
}

/// Applies a theme preference to the native window frame. The web content follows through
/// `prefers-color-scheme` for `System` and through its own class otherwise.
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

/// Ends the application. Connections are closed by the engine's shutdown on exit.
pub fn quit(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.quitting.store(true, Ordering::SeqCst);
    }
    app.exit(0);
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
            let handle = app.handle().clone();
            apply_theme(&handle, theme);
            tray::create(&handle)?;
            if !start_hidden {
                commands::show_main_window(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let Some(state) = app.try_state::<AppState>() else {
                    return;
                };
                if !state.quitting.load(Ordering::SeqCst) && state.settings().close_to_tray {
                    api.prevent_close();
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
