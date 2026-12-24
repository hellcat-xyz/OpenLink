//! Connects the engine's notification and clipboard state to Windows: publishes the `features`
//! event, raises toasts for new notifications, writes received text when automatic application
//! is on, and sends local copies when automatic sharing is on. The engine stays authoritative
//! for authorization; this module only acts on what it allows.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use openlink_core::engine::FeaturesSnapshot;
use openlink_core::features::clipboard::{ClipState, Direction};
use openlink_core::protocol::ClipOrigin;
use tauri::{AppHandle, Manager};
use tokio::sync::watch;

use crate::AppState;
use crate::backend::Backend;
use crate::clipboard_win::Clipboard;
use crate::features_view;
use crate::toast::{self, Toast};

/// Event carrying a [`features_view::FeaturesView`] after every change.
pub const FEATURES_EVENT: &str = "features";

/// Toasts shown individually per batch; more are summarized in one toast.
const MAX_TOASTS_PER_BATCH: usize = 3;
/// Clipboard changes within this time are combined (rapid successive copies send the last).
const DEBOUNCE: Duration = Duration::from_millis(300);
/// After writing remote text, an identical change from another program (clipboard managers
/// re-posting it) within this time is not sent back.
const ECHO_WINDOW: Duration = Duration::from_secs(3);

fn hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// State shared by the bridge tasks.
pub struct Bridge {
    pub clipboard: Option<Arc<Clipboard>>,
    last_applied: std::sync::Mutex<Option<(u64, Instant)>>,
}

impl Bridge {
    /// Writes text to the Windows clipboard on the blocking pool.
    pub async fn write(&self, text: Arc<str>, sensitive: bool) -> Result<(), String> {
        let Some(clipboard) = self.clipboard.clone() else {
            return Err("The Windows clipboard is not available.".into());
        };
        let copy = Arc::clone(&text);
        tokio::task::spawn_blocking(move || clipboard.write_text(&copy, sensitive))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        *self
            .last_applied
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((hash(&text), Instant::now()));
        Ok(())
    }

    /// Reads text from the Windows clipboard on the blocking pool.
    pub async fn read(
        &self,
    ) -> Result<crate::clipboard_win::ClipText, crate::clipboard_win::ClipError> {
        let Some(clipboard) = self.clipboard.clone() else {
            return Err(crate::clipboard_win::ClipError::Failed);
        };
        tokio::task::spawn_blocking(move || clipboard.read_text())
            .await
            .unwrap_or(Err(crate::clipboard_win::ClipError::Failed))
    }

    fn is_echo(&self, text: &str) -> bool {
        self.last_applied
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some_and(|(h, at)| h == hash(text) && at.elapsed() < ECHO_WINDOW)
    }
}

/// Starts the clipboard window and the bridge tasks. Called once the engine runs.
pub fn start(
    app: &AppHandle,
    backend: &Backend,
    mut features: watch::Receiver<FeaturesSnapshot>,
) -> Arc<Bridge> {
    let (clipboard, changes) = match Clipboard::start() {
        Ok((clipboard, changes)) => (Some(Arc::new(clipboard)), Some(changes)),
        Err(error) => {
            tracing::warn!(%error, "Windows clipboard unavailable");
            (None, None)
        }
    };
    let bridge = Arc::new(Bridge {
        clipboard,
        last_applied: std::sync::Mutex::new(None),
    });
    // Notifications and received text.
    {
        let app = app.clone();
        let bridge = Arc::clone(&bridge);
        // Nothing that existed before this start raises a toast or is applied.
        let initial = features.borrow_and_update().clone();
        let mut last_alert = max_alert(&initial);
        let mut handled: VecDeque<String> = initial
            .clipboard
            .iter()
            .map(|c| c.transfer.to_string())
            .collect();
        backend.set_features(&app, features_view::from_snapshot(&initial));
        tauri::async_runtime::spawn(async move {
            while features.changed().await.is_ok() {
                let snapshot = features.borrow_and_update().clone();
                if let Some(backend) = app.try_state::<Backend>() {
                    backend.set_features(&app, features_view::from_snapshot(&snapshot));
                }
                last_alert = raise_toasts(&app, &snapshot, last_alert);
                apply_received(&app, &bridge, &snapshot, &mut handled).await;
            }
        });
    }
    // Local copies, only while a device has automatic sharing on.
    if let (Some(clipboard), Some(mut changes)) = (bridge.clipboard.clone(), changes) {
        let app = app.clone();
        let bridge = Arc::clone(&bridge);
        tauri::async_runtime::spawn(async move {
            while changes.changed().await.is_ok() {
                // Combine bursts: wait until the clipboard is quiet, then act on the latest.
                loop {
                    tokio::select! {
                        changed = changes.changed() => if changed.is_err() { return; },
                        () = tokio::time::sleep(DEBOUNCE) => break,
                    }
                }
                let sequence = *changes.borrow_and_update();
                if clipboard.is_own(sequence) {
                    continue;
                }
                auto_send(&app, &bridge).await;
            }
        });
    }
    bridge
}

fn max_alert(s: &FeaturesSnapshot) -> u64 {
    s.devices
        .iter()
        .flat_map(|d| d.notifications.iter())
        .filter_map(|n| n.entry.alert)
        .max()
        .unwrap_or(0)
}

fn device_name(app: &AppHandle, id: &str) -> Option<String> {
    let backend = app.try_state::<Backend>()?;
    backend
        .view()
        .devices
        .iter()
        .find(|d| d.id == id)
        .map(|d| d.display_name.clone())
}

fn window_in_front(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false))
}

/// Raises toasts for alerts newer than `last`; returns the new high-water mark. Reconnect
/// snapshots carry no alerts, so nothing is replayed.
fn raise_toasts(app: &AppHandle, snapshot: &FeaturesSnapshot, last: u64) -> u64 {
    let newest = max_alert(snapshot).max(last);
    let Some(state) = app.try_state::<AppState>() else {
        return newest;
    };
    let settings = state.settings();
    let now = openlink_core::trust::now_ms();
    let muted = settings
        .toasts_muted_until_ms
        .is_some_and(|until| until > now);
    if !settings.notification_toasts || muted || window_in_front(app) {
        return newest;
    }
    let multi = snapshot.devices.len() > 1;
    let mut fresh: Vec<_> = snapshot
        .devices
        .iter()
        .flat_map(|d| d.notifications.iter().map(move |n| (d, n)))
        .filter(|(_, n)| n.current && !n.entry.hidden && n.entry.alert.is_some_and(|a| a > last))
        .filter(|(_, n)| {
            !settings
                .toast_muted_apps
                .iter()
                .any(|p| p == n.entry.item.package.as_str())
        })
        .collect();
    fresh.sort_by_key(|(_, n)| n.entry.alert);
    let extra = fresh.len().saturating_sub(MAX_TOASTS_PER_BATCH);
    for (device, n) in fresh.iter().rev().take(MAX_TOASTS_PER_BATCH) {
        let item = &n.entry.item;
        let source = if multi {
            format!(
                "{} · {}",
                item.app_name,
                device_name(app, &device.id).unwrap_or_default()
            )
        } else {
            item.app_name.to_string()
        };
        let (title, body) = if settings.toast_previews && !item.redacted {
            let title = if item.title.as_str().is_empty() {
                source.clone()
            } else {
                format!("{}: {}", source, item.title)
            };
            (title, item.text.to_string())
        } else {
            (source, "New notification".to_owned())
        };
        toast::show(
            app,
            Toast {
                title,
                body,
                tag: item.key.to_string(),
                open: format!("notifications:{}:{}", device.id, item.key),
            },
        );
    }
    if extra > 0 {
        toast::show(
            app,
            Toast {
                title: format!("{extra} more notifications"),
                body: String::new(),
                tag: "summary".into(),
                open: "notifications".into(),
            },
        );
    }
    newest
}

/// New text from a phone: written to the Windows clipboard when automatic application is on,
/// otherwise announced with a toast that has no content.
async fn apply_received(
    app: &AppHandle,
    bridge: &Bridge,
    snapshot: &FeaturesSnapshot,
    handled: &mut VecDeque<String>,
) {
    let auto = app
        .try_state::<AppState>()
        .is_some_and(|s| s.settings().clipboard_auto_apply);
    let toasts = app
        .try_state::<AppState>()
        .is_some_and(|s| s.settings().notification_toasts);
    // Only the newest waiting item is applied: an older one must not overwrite a newer one.
    let mut newest = true;
    for entry in snapshot
        .clipboard
        .iter()
        .filter(|c| c.direction == Direction::Incoming)
    {
        let id = entry.transfer.to_string();
        if handled.contains(&id) {
            newest = false;
            continue;
        }
        if handled.len() == 64 {
            handled.pop_front();
        }
        handled.push_back(id.clone());
        if entry.state != ClipState::Waiting || !newest {
            newest = false;
            continue;
        }
        newest = false;
        let Some(backend) = app.try_state::<Backend>() else {
            continue;
        };
        if auto {
            // Revalidated now, after the awaits above: the setting, the entry's state, newer
            // text, the device's connection and its clipboard permission may all have changed.
            let still_auto = app
                .try_state::<AppState>()
                .is_some_and(|s| s.settings().clipboard_auto_apply);
            let text = if still_auto {
                backend
                    .with_engine(async |e| Ok(e.clipboard_text_to_apply(&id)))
                    .await
                    .ok()
                    .flatten()
            } else {
                None
            };
            let Some(text) = text else {
                continue;
            };
            if bridge.write(text, entry.sensitive).await.is_ok() {
                // Acknowledged as applied only if the entry is still waiting (engine-checked).
                let _ = backend
                    .with_engine(async |e| e.clipboard_copied(&id).map_err(|e| e.to_string()))
                    .await;
            } else if toasts {
                // The text stays waiting in OpenLink; offer the manual copy instead.
                announce(app, entry, &id);
            }
        } else if toasts && !window_in_front(app) {
            announce(app, entry, &id);
        }
    }
}

/// A toast without content that leads to the clipboard view, where the user copies the text.
fn announce(app: &AppHandle, entry: &openlink_core::features::clipboard::ClipEntry, id: &str) {
    let name = device_name(app, &entry.device).unwrap_or_else(|| "your phone".into());
    toast::show(
        app,
        Toast {
            title: format!("Text from {name}"),
            body: format!("{} characters. Open OpenLink to copy it.", entry.chars),
            tag: id.chars().take(60).collect(),
            open: "clipboard".into(),
        },
    );
}

/// Sends the current clipboard text to the one device with automatic sharing on.
async fn auto_send(app: &AppHandle, bridge: &Bridge) {
    let Some(backend) = app.try_state::<Backend>() else {
        return;
    };
    let target = backend
        .view()
        .devices
        .iter()
        .find(|d| {
            d.permissions.clipboard_auto_send
                && matches!(d.connection, crate::view::ConnectionView::Connected)
        })
        .map(|d| d.id.clone());
    let Some(device) = target else {
        return;
    };
    let Ok(clip) = bridge.read().await else {
        return;
    };
    // Password managers mark secrets; those are never sent automatically.
    if clip.sensitive || bridge.is_echo(&clip.text) {
        return;
    }
    let result = backend
        .with_engine(async |e| {
            e.send_clipboard(&device, &clip.text, ClipOrigin::Automatic, false)
                .map_err(|e| e.to_string())
        })
        .await;
    if let Err(error) = result {
        tracing::debug!(%error, "automatic clipboard send skipped");
    }
}

/// Whether any device has automatic sharing on; the clipboard listener runs only then.
pub fn wants_listener(view: &crate::view::EngineView) -> bool {
    view.devices
        .iter()
        .any(|d| d.permissions.clipboard_auto_send)
}
