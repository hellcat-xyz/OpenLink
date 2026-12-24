//! System tray icon and menu. The tooltip reflects the real connection state.

use tauri::AppHandle;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::commands::show_main_window;
use crate::view::{ConnectionView, EngineStatus, EngineView};

const TRAY_ID: &str = "main";

/// Creates the tray icon. Left click opens the window.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open OpenLink", true, None::<&str>)?;
    let pair = MenuItem::with_id(app, "pair", "Pair a device…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit OpenLink", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &pair, &separator, &quit])?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("OpenLink")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main_window(app),
            "pair" => crate::request_pairing(app),
            "quit" => crate::quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// Updates the tooltip, e.g. "OpenLink · Galaxy A26 connected, 73%".
pub fn update(app: &AppHandle, view: &EngineView) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let text = match &view.status {
        EngineStatus::Starting => "OpenLink: starting".to_owned(),
        EngineStatus::Failed { title, .. } => format!("OpenLink: {title}"),
        EngineStatus::Running => {
            let connected: Vec<String> = view
                .devices
                .iter()
                .filter(|d| matches!(d.connection, ConnectionView::Connected))
                .map(|d| match &d.battery {
                    Some(b) => format!("{} connected, {}%", d.display_name, b.level),
                    None => format!("{} connected", d.display_name),
                })
                .collect();
            if connected.is_empty() {
                if view.devices.is_empty() {
                    "OpenLink: no paired devices".to_owned()
                } else {
                    "OpenLink: no device connected".to_owned()
                }
            } else {
                format!("OpenLink: {}", connected.join(", "))
            }
        }
    };
    let _ = tray.set_tooltip(Some(text));
}
