//! Typed IPC commands for notifications and clipboard. Each does one narrow thing; the web view
//! never touches the Windows clipboard or the network itself, and every argument is validated
//! by the engine (ids, sizes) before anything happens.

use base64::Engine as _;
use openlink_core::protocol::ClipOrigin;
use serde::Serialize;
use tauri::State;

use crate::backend::Backend;
use crate::clipboard_win::ClipError;
use crate::features_view::{FeaturesView, PermissionsView};

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The latest notifications and clipboard state. Later changes arrive as the `features` event.
#[tauri::command]
pub fn get_features(backend: State<'_, Backend>) -> FeaturesView {
    backend.features()
}

/// Sets a device's feature permissions. Revocations take effect at once.
#[tauri::command]
pub async fn set_device_permissions(
    backend: State<'_, Backend>,
    id: String,
    permissions: PermissionsView,
) -> Result<(), String> {
    backend
        .with_engine(async |e| {
            e.set_permissions(&id, permissions.into())
                .await
                .map_err(text)
        })
        .await
}

/// Asks the phone to dismiss one notification. The result arrives in the `features` event.
#[tauri::command]
pub async fn dismiss_notification(
    backend: State<'_, Backend>,
    device: String,
    key: String,
) -> Result<(), String> {
    backend
        .with_engine(async |e| e.dismiss_notification(&device, &key).map_err(text))
        .await
}

/// Replies to a notification. submitted in the result means the phone handed the text to the
/// app; it does not confirm that the recipient received it.
#[tauri::command]
pub async fn reply_notification(
    backend: State<'_, Backend>,
    device: String,
    key: String,
    reply: String,
    text: String,
) -> Result<(), String> {
    backend
        .with_engine(async |e| {
            e.reply_notification(&device, &key, &reply, &text)
                .map_err(|e| e.to_string())
        })
        .await
}

/// A transport operation on a media session: play, pause, previous, next or seek.
#[tauri::command]
pub async fn media_control(
    backend: State<'_, Backend>,
    device: String,
    session: String,
    action: String,
    position_ms: Option<u32>,
) -> Result<(), String> {
    use openlink_core::protocol::MediaAction;
    let action = match action.as_str() {
        "play" | "pause" | "previous" | "next" | "seek" => MediaAction::from_wire(&action),
        _ => return Err("Unknown media action.".into()),
    };
    backend
        .with_engine(async |e| {
            e.media_control(&device, &session, action, position_ms.map(u64::from))
                .map_err(|e| e.to_string())
        })
        .await
}

/// Album artwork as a data:image/png URL.
#[tauri::command]
pub async fn get_media_artwork(
    backend: State<'_, Backend>,
    device: String,
    art: String,
) -> Result<Option<String>, String> {
    let png = backend
        .with_engine(async |e| Ok(e.media_artwork(&device, &art)))
        .await?;
    Ok(png.map(|bytes| {
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        )
    }))
}

/// Rings the phone for up to 30 seconds, or stops ringing when seconds is absent.
#[tauri::command]
pub async fn ring_phone(
    backend: State<'_, Backend>,
    device: String,
    seconds: Option<u32>,
) -> Result<(), String> {
    backend
        .with_engine(async |e| {
            e.ring_phone(&device, seconds.map(u64::from))
                .map_err(|e| e.to_string())
        })
        .await
}

/// Marks notifications as seen on this PC; without keys, all of the device.
#[tauri::command]
pub async fn mark_notifications_seen(
    backend: State<'_, Backend>,
    device: String,
    keys: Option<Vec<String>>,
) -> Result<(), String> {
    if keys.as_ref().is_some_and(|k| k.len() > 500) {
        return Err("Too many notifications at once.".into());
    }
    backend
        .with_engine(async |e| e.mark_notifications_seen(&device, keys).map_err(text))
        .await
}

/// Hides a notification on this PC; it stays on the phone.
#[tauri::command]
pub async fn hide_notification(
    backend: State<'_, Backend>,
    device: String,
    key: String,
) -> Result<(), String> {
    backend
        .with_engine(async |e| e.hide_notification(&device, &key).map_err(text))
        .await
}

/// Asks the phone for a fresh, complete list.
#[tauri::command]
pub async fn refresh_notifications(
    backend: State<'_, Backend>,
    device: String,
) -> Result<(), String> {
    backend
        .with_engine(async |e| e.refresh_notifications(&device).map_err(text))
        .await
}

/// An app icon as a `data:image/png` URL, if the phone sent one. The PNG was fully decoded and
/// validated by the engine; no remote URL is ever used.
#[tauri::command]
pub async fn get_notification_icon(
    backend: State<'_, Backend>,
    device: String,
    icon: String,
) -> Result<Option<String>, String> {
    let png = backend
        .with_engine(async |e| Ok(e.notification_icon(&device, &icon)))
        .await?;
    Ok(png.map(|bytes| {
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        )
    }))
}

/// Sends text typed or pasted into OpenLink. `sensitive` comes from the user's choice.
#[tauri::command]
pub async fn send_clipboard_text(
    backend: State<'_, Backend>,
    device: String,
    text: String,
    sensitive: bool,
) -> Result<String, String> {
    backend
        .with_engine(async |e| {
            e.send_clipboard(&device, &text, ClipOrigin::Manual, sensitive)
                .map_err(|e| e.to_string())
        })
        .await
}

/// Result of sending the current Windows clipboard.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum CurrentClipboard {
    /// Sent; the transfer id.
    Sent {
        /// Transfer id.
        transfer: String,
    },
    /// The copying program marked it sensitive: ask the user, then call again with `allow_sensitive`.
    Sensitive {
        /// Its length in characters.
        chars: u32,
    },
    /// Nothing to send.
    Empty,
    /// Not text.
    Unsupported,
    /// Larger than 64 KB.
    TooLarge,
}

/// Reads the Windows clipboard in the backend and sends its text to `device`.
#[tauri::command]
pub async fn send_current_clipboard(
    backend: State<'_, Backend>,
    device: String,
    allow_sensitive: bool,
) -> Result<CurrentClipboard, String> {
    let bridge = backend
        .bridge()
        .ok_or("The Windows clipboard is not available.")?;
    let clip = match bridge.read().await {
        Ok(clip) => clip,
        Err(ClipError::Empty) => return Ok(CurrentClipboard::Empty),
        Err(ClipError::Unsupported) => return Ok(CurrentClipboard::Unsupported),
        Err(ClipError::TooLarge) => return Ok(CurrentClipboard::TooLarge),
        Err(error) => return Err(error.to_string()),
    };
    if clip.sensitive && !allow_sensitive {
        return Ok(CurrentClipboard::Sensitive {
            chars: u32::try_from(clip.text.chars().count()).unwrap_or(u32::MAX),
        });
    }
    let transfer = backend
        .with_engine(async |e| {
            e.send_clipboard(&device, &clip.text, ClipOrigin::Manual, clip.sensitive)
                .map_err(|e| e.to_string())
        })
        .await?;
    Ok(CurrentClipboard::Sent { transfer })
}

/// The full text of a retained clipboard entry, for display as plain text.
#[tauri::command]
pub async fn get_clipboard_text(
    backend: State<'_, Backend>,
    transfer: String,
) -> Result<Option<String>, String> {
    backend
        .with_engine(async |e| Ok(e.clipboard_text(&transfer).map(|t| t.to_string())))
        .await
}

/// Copies a retained entry to the Windows clipboard; for received text the phone is told.
#[tauri::command]
pub async fn copy_clipboard_item(
    backend: State<'_, Backend>,
    transfer: String,
) -> Result<(), String> {
    let bridge = backend
        .bridge()
        .ok_or("The Windows clipboard is not available.")?;
    let sensitive = backend
        .features()
        .clipboard
        .iter()
        .any(|c| c.transfer == transfer && c.sensitive);
    let content = backend
        .with_engine(async |e| Ok(e.clipboard_text(&transfer)))
        .await?
        .ok_or("This text is no longer kept.")?;
    bridge.write(content, sensitive).await?;
    backend
        .with_engine(async |e| e.clipboard_copied(&transfer).map_err(text))
        .await
}

/// Deletes one clipboard entry, or every entry without an id.
#[tauri::command]
pub async fn delete_clipboard_items(
    backend: State<'_, Backend>,
    transfer: Option<String>,
) -> Result<(), String> {
    backend
        .with_engine(async |e| e.delete_clipboard(transfer.as_deref()).map_err(text))
        .await
}
