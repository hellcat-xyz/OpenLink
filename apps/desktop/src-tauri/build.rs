//! Build script: Tauri context and the application-command manifest.
fn main() {
    // Application commands are only callable from windows whose capability grants them
    // (capabilities/main.json), instead of Tauri's default of allowing every command.
    let attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "get_app_info",
            "get_settings",
            "set_settings",
            "quit_app",
            "get_engine",
            "open_pairing",
            "close_pairing",
            "decide_pairing",
            "rename_device",
            "disconnect_device",
            "forget_device",
            "network_profiles",
            "get_features",
            "set_device_permissions",
            "dismiss_notification",
            "reply_notification",
            "media_control",
            "get_media_artwork",
            "ring_phone",
            "get_screen",
            "start_screen",
            "read_screen_packet",
            "stop_screen",
            "request_screen_keyframe",
            "set_screen_quality",
            "mark_notifications_seen",
            "hide_notification",
            "refresh_notifications",
            "get_notification_icon",
            "send_clipboard_text",
            "send_current_clipboard",
            "get_clipboard_text",
            "copy_clipboard_item",
            "delete_clipboard_items",
            "get_files",
            "pick_files_to_send",
            "send_dropped_files",
            "discard_dropped_files",
            "respond_file_offer",
            "cancel_file_transfer",
            "clear_file_transfers",
            "open_transferred_file",
            "reveal_transferred_file",
            "open_download_folder",
            "choose_download_folder",
            "window_ready",
            "get_launch_at_login",
            "set_launch_at_login",
        ]));
    if let Err(error) = tauri_build::try_build(attributes) {
        println!("cargo::error={error}");
    }
}
