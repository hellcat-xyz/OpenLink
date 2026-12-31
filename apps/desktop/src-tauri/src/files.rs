//! File transfer glue: the `files` event, native file and folder pickers, Windows drag and drop,
//! and Open / Show in folder.
//!
//! The web view never handles paths it could choose itself. Files to send come from the native
//! picker or a native drop, both handled here; the web view receives only names and sizes and
//! refers to a drop by its id. Open and Show in folder take a transfer id and file index and
//! resolve the path in the engine, so only files that OpenLink sent or verified-received can be
//! opened. File contents never pass through IPC.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicU32, Ordering};

use openlink_core::engine::{FilesSnapshot, TransferDirection, TransferStatus};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::backend::Backend;
use crate::toast::{self, Toast};

/// Event carrying a [`FilesView`].
pub const FILES_EVENT: &str = "files";
/// Event carrying a [`DroppedFiles`] after files were dropped on the window.
pub const DROP_EVENT: &str = "files-dropped";
/// Event carrying `true` while files are dragged over the window.
pub const DRAG_EVENT: &str = "files-drag";

/// One file of a transfer. Paths stay in the backend.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct FileItemView {
    /// Name.
    pub name: String,
    /// Size in bytes.
    #[specta(type = u32)]
    pub size: f64,
    /// Open and Show in folder are possible (a verified received file or a sent source).
    pub available: bool,
}

/// One transfer.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct TransferItemView {
    /// Transfer id.
    pub id: String,
    /// Device ID.
    pub device: String,
    /// `incoming` or `outgoing`.
    pub direction: String,
    /// `awaiting_decision`, `waiting_for_peer`, `connecting`, `running`, `completed`,
    /// `rejected`, `stopped`.
    pub status: String,
    /// Wire reason of `rejected` or `stopped`.
    pub reason: Option<String>,
    /// The device rejected or stopped it.
    pub by_peer: bool,
    /// Files in order.
    pub files: Vec<FileItemView>,
    /// Total bytes.
    #[specta(type = u32)]
    pub total: f64,
    /// Bytes so far.
    #[specta(type = u32)]
    pub bytes: f64,
    /// Files completed.
    pub files_done: u32,
    /// Recent bytes per second.
    #[specta(type = u32)]
    pub speed_bps: f64,
    /// Created, ms since the epoch.
    #[specta(type = u32)]
    pub created_ms: f64,
    /// Finished, ms since the epoch.
    #[specta(type = Option<u32>)]
    pub finished_ms: Option<f64>,
    /// Current deadline, ms since the epoch.
    #[specta(type = Option<u32>)]
    pub deadline_ms: Option<f64>,
}

/// Everything the Files page shows.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct FilesView {
    /// Revision.
    #[specta(type = u32)]
    pub revision: f64,
    /// Transfers, newest first.
    pub transfers: Vec<TransferItemView>,
    /// Folder for received files, for display.
    pub download_dir: Option<String>,
}

impl FilesView {
    /// Before the engine runs.
    pub fn empty() -> Self {
        Self {
            revision: 0.0,
            transfers: Vec::new(),
            download_dir: None,
        }
    }
}

/// Files dropped on the window, waiting for the user to pick a device.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct DroppedFiles {
    /// Refers to this drop in `send_dropped_files`.
    pub id: u32,
    /// Names and sizes.
    pub files: Vec<FileItemView>,
    /// Dropped items that are not regular files (folders), skipped.
    pub skipped: u32,
}

/// The latest native drop. Only one is kept; a new drop replaces it.
#[derive(Default)]
pub struct DropStore {
    next: AtomicU32,
    current: Mutex<Option<NativeDrop>>,
}

struct NativeDrop {
    id: u32,
    files: Vec<PathBuf>,
    folders: Vec<PathBuf>,
}

#[allow(clippy::cast_precision_loss)]
fn f(n: u64) -> f64 {
    n as f64
}

fn status(s: TransferStatus) -> (&'static str, Option<String>, bool) {
    match s {
        TransferStatus::AwaitingDecision => ("awaiting_decision", None, false),
        TransferStatus::WaitingForPeer => ("waiting_for_peer", None, false),
        TransferStatus::Connecting => ("connecting", None, false),
        TransferStatus::Running => ("running", None, false),
        TransferStatus::Completed => ("completed", None, false),
        TransferStatus::Rejected { reason, by_peer } => {
            ("rejected", Some(reason.as_str().to_owned()), by_peer)
        }
        TransferStatus::Stopped { reason, by_peer } => {
            ("stopped", Some(reason.as_str().to_owned()), by_peer)
        }
    }
}

/// Converts the engine's snapshot.
pub fn from_snapshot(s: &FilesSnapshot) -> FilesView {
    FilesView {
        revision: f(s.revision),
        transfers: s
            .transfers
            .iter()
            .map(|t| {
                let (status, reason, by_peer) = status(t.status);
                TransferItemView {
                    id: t.id.clone(),
                    device: t.device_id.clone(),
                    direction: match t.direction {
                        TransferDirection::Incoming => "incoming",
                        TransferDirection::Outgoing => "outgoing",
                    }
                    .to_owned(),
                    status: status.to_owned(),
                    reason,
                    by_peer,
                    files: t
                        .files
                        .iter()
                        .map(|file| FileItemView {
                            name: file.name.clone(),
                            size: f(file.size),
                            available: file.path.is_some()
                                && (t.direction == TransferDirection::Outgoing
                                    || t.status == TransferStatus::Completed
                                    || matches!(t.status, TransferStatus::Stopped { .. })),
                        })
                        .collect(),
                    total: f(t.total),
                    bytes: f(t.bytes),
                    files_done: u32::try_from(t.files_done).unwrap_or(u32::MAX),
                    speed_bps: f(t.speed_bps),
                    created_ms: f(t.created_ms),
                    finished_ms: t.finished_ms.map(f),
                    deadline_ms: t.deadline_ms.map(f),
                }
            })
            .collect(),
        download_dir: s.download_dir.as_ref().map(|d| d.display().to_string()),
    }
}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = f(bytes);
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// The folder received files go to: the user's choice or Downloads\OpenLink.
pub fn download_dir(app: &AppHandle) -> Option<PathBuf> {
    let chosen = app
        .try_state::<crate::AppState>()
        .and_then(|s| s.settings().download_dir)
        .map(PathBuf::from);
    chosen.or_else(|| app.path().download_dir().ok().map(|d| d.join("OpenLink")))
}

/// Bridges file snapshots to the UI (the engine publishes at most four times a second while
/// bytes flow) and announces new incoming offers with a toast.
pub fn start(app: &AppHandle, mut rx: tokio::sync::watch::Receiver<FilesSnapshot>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut announced: std::collections::HashSet<String> =
            rx.borrow().transfers.iter().map(|t| t.id.clone()).collect();
        loop {
            let snapshot = rx.borrow_and_update().clone();
            for t in &snapshot.transfers {
                if t.status == TransferStatus::AwaitingDecision && announced.insert(t.id.clone()) {
                    announce(&app, t);
                }
            }
            announced.retain(|id| snapshot.transfers.iter().any(|t| &t.id == id));
            if let Some(backend) = app.try_state::<Backend>() {
                backend.set_files(&app, from_snapshot(&snapshot));
            }
            if rx.changed().await.is_err() {
                break;
            }
        }
    });
}

fn announce(app: &AppHandle, t: &openlink_core::engine::TransferView) {
    let focused = app
        .get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false));
    if focused {
        return;
    }
    let device = app
        .try_state::<Backend>()
        .and_then(|b| {
            b.view()
                .devices
                .iter()
                .find(|d| d.id == t.device_id)
                .map(|d| d.display_name.clone())
        })
        .unwrap_or_else(|| "Your phone".to_owned());
    let count = t.files.len();
    toast::show(
        app,
        Toast {
            title: format!(
                "{device} wants to send {count} {}",
                if count == 1 { "file" } else { "files" }
            ),
            body: format_size(t.total),
            tag: t.id.clone(),
            open: "files".to_owned(),
        },
    );
}

/// Handles native drag and drop on the main window.
pub fn on_drag_drop(app: &AppHandle, event: &tauri::DragDropEvent) {
    match event {
        tauri::DragDropEvent::Enter { .. } => {
            let _ = app.emit(DRAG_EVENT, true);
        }
        tauri::DragDropEvent::Leave => {
            let _ = app.emit(DRAG_EVENT, false);
        }
        tauri::DragDropEvent::Drop { paths, .. } => {
            let _ = app.emit(DRAG_EVENT, false);
            let Some(store) = app.try_state::<DropStore>() else {
                return;
            };
            let mut files = Vec::new();
            let mut kept = Vec::new();
            let mut folders = Vec::new();
            let mut skipped = 0u32;
            for path in paths
                .iter()
                .take(openlink_core::files::MAX_FILES_PER_TRANSFER)
            {
                match std::fs::symlink_metadata(path) {
                    Ok(meta) if meta.is_dir() => {
                        folders.push(path.clone());
                        skipped += 1;
                    }
                    Ok(meta) if meta.is_file() => {
                        files.push(FileItemView {
                            name: path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                            size: f(meta.len()),
                            available: true,
                        });
                        kept.push(path.clone());
                    }
                    _ => skipped += 1,
                }
            }
            skipped += u32::try_from(
                paths
                    .len()
                    .saturating_sub(openlink_core::files::MAX_FILES_PER_TRANSFER),
            )
            .unwrap_or(u32::MAX);
            let id = store.next.fetch_add(1, Ordering::SeqCst) + 1;
            *store.current.lock().unwrap_or_else(PoisonError::into_inner) = Some(NativeDrop {
                id,
                files: kept,
                folders,
            });
            crate::commands::show_main_window(app);
            let _ = app.emit(DROP_EVENT, DroppedFiles { id, files, skipped });
        }
        _ => {}
    }
}

impl DropStore {
    pub(crate) fn take_for_explorer(&self, id: u32) -> Result<Vec<PathBuf>, String> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let mut drop = current
            .take_if(|d| d.id == id)
            .ok_or("Drop these items again.")?;
        drop.files.extend(drop.folders);
        Ok(drop.files)
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The latest file transfers. Later changes arrive as the `files` event.
#[tauri::command]
pub fn get_files(backend: State<'_, Backend>) -> FilesView {
    backend.files()
}

/// Opens the native multi-file picker and offers the chosen files to `device`. Returns the
/// transfer id, or none when the user cancelled.
#[tauri::command]
pub async fn pick_files_to_send(
    app: AppHandle,
    backend: State<'_, Backend>,
    device: String,
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Send files")
        .pick_files(move |picked| {
            let _ = tx.send(picked);
        });
    let Some(picked) = rx.await.map_err(text)? else {
        return Ok(None);
    };
    let paths: Vec<PathBuf> = picked
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    if paths.is_empty() {
        return Ok(None);
    }
    backend
        .with_engine(async |e| e.send_files(&device, &paths).map(Some).map_err(text))
        .await
}

/// Offers the files of drop `id` to `device`. A drop can be sent once.
#[tauri::command]
pub async fn send_dropped_files(
    store: State<'_, DropStore>,
    backend: State<'_, Backend>,
    id: u32,
    device: String,
) -> Result<String, String> {
    let paths = {
        let mut current = store.current.lock().unwrap_or_else(PoisonError::into_inner);
        current
            .take_if(|d| d.id == id)
            .ok_or("Drop these files again.")?
            .files
    };
    if paths.is_empty() {
        return Err("Only files can be sent; folders are skipped.".into());
    }
    backend
        .with_engine(async |e| e.send_files(&device, &paths).map_err(text))
        .await
}

/// Forgets a drop without sending it.
#[tauri::command]
pub fn discard_dropped_files(store: State<'_, DropStore>, id: u32) {
    let mut current = store.current.lock().unwrap_or_else(PoisonError::into_inner);
    if current.as_ref().is_some_and(|d| d.id == id) {
        *current = None;
    }
}

/// Accepts (into the download folder) or declines an incoming offer.
#[tauri::command]
pub async fn respond_file_offer(
    backend: State<'_, Backend>,
    transfer: String,
    accept: bool,
) -> Result<(), String> {
    backend
        .with_engine(async |e| e.respond_file_offer(&transfer, accept).map_err(text))
        .await
}

/// Cancels a transfer; partial files are deleted.
#[tauri::command]
pub async fn cancel_file_transfer(
    backend: State<'_, Backend>,
    transfer: String,
) -> Result<(), String> {
    backend
        .with_engine(async |e| e.cancel_file_transfer(&transfer).map_err(text))
        .await
}

/// Removes finished transfers from the list. Files on disk stay.
#[tauri::command]
pub async fn clear_file_transfers(backend: State<'_, Backend>) -> Result<(), String> {
    backend
        .with_engine(async |e| {
            e.clear_file_transfers();
            Ok(())
        })
        .await
}

/// File types OpenLink opens directly with their default app: passive media, PDF and plain
/// text, whose default handlers do not run embedded code. Anything else (programs, scripts,
/// shortcuts, installers, archives, disk images, Office and web documents, unknown types) is
/// only shown in File Explorer, where the user decides. An allowlist fails safe for types
/// nobody thought of; a denylist does not. Order: images, audio, video, documents and text.
const DIRECT_OPEN: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "heif", "avif", "tif", "tiff", "mp3",
    "m4a", "aac", "flac", "wav", "ogg", "opus", "amr", "mp4", "m4v", "mov", "mkv", "webm", "avi",
    "3gp", "pdf", "txt", "log", "csv",
];

/// Whether `path` may be opened directly (case-insensitive extension match).
fn opens_directly(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| DIRECT_OPEN.contains(&e.to_ascii_lowercase().as_str()))
}

async fn resolve(backend: &Backend, transfer: &str, index: u32) -> Result<PathBuf, String> {
    let path = backend
        .with_engine(async |e| Ok(e.transfer_path(transfer, index as usize)))
        .await?
        .ok_or("This file is not available.")?;
    if !path.is_file() {
        return Err("The file was moved or deleted.".into());
    }
    Ok(path)
}

/// Opens a transferred file with its default app. Only allowlisted types are opened.
#[tauri::command]
pub async fn open_transferred_file(
    backend: State<'_, Backend>,
    transfer: String,
    index: u32,
) -> Result<(), String> {
    let path = resolve(&backend, &transfer, index).await?;
    if !opens_directly(&path) {
        return Err(
            "OpenLink opens only photos, videos, audio, PDF and text files. Use Show in folder to open this file yourself."
                .into(),
        );
    }
    std::process::Command::new("explorer.exe")
        .arg(&path)
        .spawn()
        .map(|_| ())
        .map_err(text)
}

/// Shows a transferred file selected in File Explorer.
#[tauri::command]
pub async fn reveal_transferred_file(
    backend: State<'_, Backend>,
    transfer: String,
    index: u32,
) -> Result<(), String> {
    let path = resolve(&backend, &transfer, index).await?;
    std::process::Command::new("explorer.exe")
        .arg("/select,")
        .arg(&path)
        .spawn()
        .map(|_| ())
        .map_err(text)
}

/// Opens the download folder in File Explorer, creating it if needed.
#[tauri::command]
pub fn open_download_folder(app: AppHandle) -> Result<(), String> {
    let dir = download_dir(&app).ok_or("No download folder is set.")?;
    std::fs::create_dir_all(&dir).map_err(text)?;
    std::process::Command::new("explorer.exe")
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(text)
}

/// Lets the user choose the download folder with the native picker. Returns the new folder, or
/// none when cancelled.
#[tauri::command]
pub async fn choose_download_folder(
    app: AppHandle,
    state: State<'_, crate::AppState>,
    backend: State<'_, Backend>,
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file().set_title("Folder for received files");
    if let Some(current) = download_dir(&app) {
        dialog = dialog.set_directory(current);
    }
    dialog.pick_folder(move |picked| {
        let _ = tx.send(picked);
    });
    let Some(dir) = rx.await.map_err(text)?.and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    let mut settings = state.settings();
    settings.download_dir = Some(dir.display().to_string());
    state
        .update_settings(settings)
        .map_err(|e| format!("The folder could not be saved: {e}"))?;
    backend
        .with_engine(async |e| {
            e.set_download_dir(dir.clone());
            Ok(())
        })
        .await?;
    Ok(Some(dir.display().to_string()))
}

#[cfg(test)]
mod drop_tests {
    use super::*;

    #[test]
    fn explorer_claims_files_and_folders_once() -> Result<(), String> {
        let store = DropStore::default();
        *store.current.lock().unwrap_or_else(PoisonError::into_inner) = Some(NativeDrop {
            id: 42,
            files: vec!["sample.txt".into()],
            folders: vec!["nested".into()],
        });
        assert!(store.take_for_explorer(41).is_err());
        assert_eq!(
            store.take_for_explorer(42)?,
            [PathBuf::from("sample.txt"), PathBuf::from("nested")]
        );
        assert!(store.take_for_explorer(42).is_err());
        Ok(())
    }
}
