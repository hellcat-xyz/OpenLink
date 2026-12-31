//! Native explorer sessions. Only handles, display metadata and bounded previews cross IPC.
use crate::{backend::Backend, files::DropStore};
use openlink_core::{
    engine::{
        CommandError,
        explorer::{Explorer, Page, Request},
    },
    files::{
        names,
        stream::{Progress, Source},
    },
    protocol::Key16,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::Instant,
};
use tauri::{
    AppHandle, Manager, State,
    ipc::{InvokeResponseBody, IpcResponse},
};
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
pub struct ExplorerState(Mutex<Slot>);
#[derive(Default)]
struct Slot {
    generation: u32,
    device: String,
    lease: Option<Arc<Explorer>>,
    batch: Option<Arc<Batch>>,
}

struct Batch {
    viewer: u32,
    device: String,
    progress: Arc<Progress>,
    bytes: AtomicU64,
    acknowledged: AtomicU32,
    skipped: AtomicU32,
    since: Instant,
    cancel: std::sync::Weak<Explorer>,
    result: Mutex<Option<String>>,
}

impl Batch {
    fn active(&self) -> bool {
        self.result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }
}

impl ExplorerState {
    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn get(&self, viewer: u32) -> Result<Arc<Explorer>, String> {
        let slot = self.slot();
        if slot
            .batch
            .as_ref()
            .is_some_and(|b| b.active() && b.viewer == viewer)
        {
            return Err("A folder transfer is running.".into());
        }
        slot.lease
            .clone()
            .filter(|lease| slot.generation == viewer && !lease.closed())
            .ok_or_else(|| "Folder connection ended. Reconnect to refresh.".into())
    }
}

pub fn viewer_gone(app: &AppHandle) {
    if let Some(state) = app.try_state::<ExplorerState>() {
        detach(&mut state.slot());
    }
}

fn detach(slot: &mut Slot) {
    if let Some(lease) = slot.lease.take()
        && !slot
            .batch
            .as_ref()
            .is_some_and(|b| b.viewer == slot.generation && b.active())
    {
        lease.close();
    }
}

#[tauri::command]
pub async fn explorer_start(
    backend: State<'_, Backend>,
    state: State<'_, ExplorerState>,
    device: String,
) -> Result<u32, String> {
    backend
        .with_engine(async |engine| {
            let mut slot = state.slot();
            if slot
                .batch
                .as_ref()
                .is_some_and(|b| b.device == device && b.active())
            {
                return Err("Transfer in progress. Reconnect when it finishes.".into());
            }
            detach(&mut slot);
            slot.device = device;
            slot.lease = Some(Arc::new(
                engine.open_explorer(&slot.device).map_err(message)?,
            ));
            slot.generation = slot.generation.wrapping_add(1);
            Ok(slot.generation)
        })
        .await
}

#[tauri::command]
pub fn explorer_stop(state: State<'_, ExplorerState>, viewer: u32) {
    let mut slot = state.slot();
    if viewer == slot.generation {
        detach(&mut slot);
    }
}

#[derive(Deserialize, specta::Type)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Operation {
    Roots,
    List {
        id: String,
        offset: u32,
    },
    Stat {
        id: String,
    },
    Mkdir {
        id: String,
        name: String,
        keep: bool,
    },
    Rename {
        id: String,
        name: String,
        keep: bool,
    },
    Copy {
        id: String,
        to: String,
        keep: bool,
    },
    Move {
        id: String,
        to: String,
    },
    Delete {
        id: String,
    },
}

#[derive(Serialize, specta::Type)]
pub struct Document {
    id: String,
    name: String,
    mime: String,
    folder: bool,
    #[specta(type=Option<u32>)]
    size: Option<u64>,
    #[specta(type=Option<u32>)]
    modified: Option<u64>,
    actions: Vec<String>,
}

#[derive(Serialize, specta::Type)]
pub struct DocumentPage {
    items: Vec<Document>,
    next: Option<u32>,
}

fn message(err: CommandError) -> String {
    match err {
        CommandError::NotConnected => "Connection ended. Check the folder before retrying.".into(),
        _ => err.to_string(),
    }
}

fn key(id: &str) -> Result<&str, String> {
    Key16::from_wire(id)
        .map(|_| id)
        .ok_or_else(|| "Invalid item.".into())
}

fn checked_name(name: &str) -> Result<&str, String> {
    if name.is_empty()
        || name.len() > 255
        || name.trim() != name
        || name.ends_with('.')
        || name.chars().any(|c| {
            c.is_control()
                || "/\\:*?\"<>|".contains(c)
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err("Choose a valid file name of at most 255 UTF-8 bytes.".into());
    }
    Ok(name)
}

#[tauri::command]
pub async fn explorer_page(
    state: State<'_, ExplorerState>,
    viewer: u32,
    operation: Operation,
) -> Result<DocumentPage, String> {
    let lease = state.get(viewer)?;
    let request = match &operation {
        Operation::Roots => Request::Roots,
        Operation::List { id, offset } if *offset <= 16384 => Request::List {
            id: key(id)?,
            offset: *offset,
        },
        Operation::Stat { id } => Request::Stat { id: key(id)? },
        Operation::Delete { id } => Request::Delete { id: key(id)? },
        Operation::Mkdir { id, name, keep } => Request::Mkdir {
            id: key(id)?,
            name: checked_name(name)?,
            keep: *keep,
        },
        Operation::Rename { id, name, keep } => Request::Rename {
            id: key(id)?,
            name: checked_name(name)?,
            keep: *keep,
        },
        Operation::Copy { id, to, keep } => Request::Copy {
            id: key(id)?,
            to: key(to)?,
            keep: *keep,
        },
        Operation::Move { id, to } => Request::Move {
            id: key(id)?,
            to: key(to)?,
            keep: false,
        },
        _ => return Err("Invalid page.".into()),
    };
    let Page { items, next } = lease.page(request).await.map_err(message)?;
    Ok(DocumentPage {
        items: items
            .into_iter()
            .map(|e| Document {
                id: e.id,
                name: e.name,
                mime: e.mime,
                folder: e.folder,
                size: e.size,
                modified: e.modified,
                actions: e.actions,
            })
            .collect(),
        next,
    })
}

#[derive(specta::Type)]
#[specta(type=specta_typescript::Unknown)]
pub struct Preview(Vec<u8>);
impl IpcResponse for Preview {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        Ok(InvokeResponseBody::Raw(self.0))
    }
}

#[tauri::command]
pub async fn explorer_preview(
    state: State<'_, ExplorerState>,
    viewer: u32,
    id: String,
    kind: String,
) -> Result<Preview, String> {
    let lease = state.get(viewer)?;
    let id = key(&id)?;
    let op = match kind.as_str() {
        "thumbnail" => Request::Thumbnail { id },
        "preview" => Request::Preview { id },
        "pdf" => Request::Pdf { id },
        _ => return Err("Unsupported preview.".into()),
    };
    lease.preview(op).await.map(Preview).map_err(message)
}

#[derive(Serialize, specta::Type)]
pub struct FolderProgress {
    viewer: u32,
    device: String,
    #[specta(type = u32)]
    bytes: f64,
    #[specta(type = u32)]
    total: f64,
    #[specta(type = u32)]
    speed: f64,
    #[specta(type = u32)]
    resumed: f64,
    completed: u32,
    skipped: u32,
    result: Option<String>,
}

#[tauri::command]
pub fn explorer_progress(state: State<'_, ExplorerState>) -> Option<FolderProgress> {
    let batch = state.slot().batch.clone()?;
    let bytes = batch.progress.bytes.load(Ordering::Relaxed) as f64;
    let resumed = batch.progress.reused.load(Ordering::Relaxed) as f64;
    let result = batch
        .result
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    Some(FolderProgress {
        viewer: batch.viewer,
        device: batch.device.clone(),
        bytes,
        total: batch.bytes.load(Ordering::Relaxed) as f64,
        resumed,
        speed: (bytes - resumed).max(0.0) / batch.since.elapsed().as_secs_f64().max(0.1),
        completed: batch.acknowledged.load(Ordering::Relaxed),
        skipped: batch.skipped.load(Ordering::Relaxed),
        result,
    })
}

#[tauri::command]
pub fn explorer_cancel(state: State<'_, ExplorerState>, viewer: u32) {
    if let Some(batch) = state
        .slot()
        .batch
        .as_ref()
        .filter(|b| b.viewer == viewer && b.active())
        && let Some(lease) = batch.cancel.upgrade()
    {
        lease.close();
    }
}

#[derive(Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Selection {
    Download { ids: Vec<String> },
    Files { to: String },
    Folder { to: String },
    Drop { to: String, id: u32 },
}

enum Work {
    Up(PathBuf, String, usize),
    Down(String, PathBuf, usize),
}

const LIMIT: usize = 4096;
const TOO_MANY: &str = "Transfer at most 4,096 items and 32 folder levels at once.";
const LOCAL: &str = "Local item unavailable. Check disk space, file names and folder permissions.";

async fn choose(app: &AppHandle, selection: Selection) -> Result<Vec<Work>, String> {
    let dialog = app.dialog().file();
    let (paths, to) = match selection {
        Selection::Download { ids } => {
            if ids.is_empty() || ids.len() > LIMIT {
                return Err(TOO_MANY.into());
            }
            for id in &ids {
                key(id)?;
            }
            let (tx, rx) = tokio::sync::oneshot::channel();
            dialog
                .set_title("Download into folder")
                .pick_folder(move |p| {
                    let _ = tx.send(p);
                });
            let Some(dir) = rx
                .await
                .map_err(|_| LOCAL)?
                .and_then(|p| p.into_path().ok())
            else {
                return Ok(vec![]);
            };
            #[cfg(windows)]
            let dir = download_root(&dir)?;
            return Ok(ids
                .into_iter()
                .map(|id| Work::Down(id, dir.clone(), 0))
                .collect());
        }
        Selection::Drop { id, to } => (app.state::<DropStore>().take_for_explorer(id)?, to),
        Selection::Folder { to } => {
            let (tx, rx) = tokio::sync::oneshot::channel();
            dialog
                .set_title("Upload folder and contents")
                .pick_folder(move |p| {
                    let _ = tx.send(p);
                });
            (
                rx.await
                    .map_err(|_| LOCAL)?
                    .and_then(|p| p.into_path().ok())
                    .into_iter()
                    .collect(),
                to,
            )
        }
        Selection::Files { to } => {
            let (tx, rx) = tokio::sync::oneshot::channel();
            dialog.set_title("Upload files").pick_files(move |p| {
                let _ = tx.send(p);
            });
            (
                rx.await
                    .map_err(|_| LOCAL)?
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|p| p.into_path().ok())
                    .collect(),
                to,
            )
        }
    };
    key(&to)?;
    if paths.len() > LIMIT {
        return Err(TOO_MANY.into());
    }
    Ok(paths
        .into_iter()
        .map(|p| Work::Up(p, to.clone(), 0))
        .collect())
}

#[tauri::command]
pub async fn explorer_transfer(
    app: AppHandle,
    state: State<'_, ExplorerState>,
    viewer: u32,
    selection: Selection,
    keep: bool,
) -> Result<bool, String> {
    let lease = state.get(viewer)?;
    let work = choose(&app, selection).await?;
    if work.is_empty() {
        return Ok(false);
    }
    let mut slot = state.slot();
    if slot.generation != viewer
        || slot.lease.is_none()
        || lease.closed()
        || slot.batch.as_ref().is_some_and(|b| b.active())
    {
        return Err("Folder changed or a transfer is running.".into());
    }
    let batch = Arc::new(Batch {
        viewer,
        device: slot.device.clone(),
        progress: Arc::default(),
        bytes: AtomicU64::new(0),
        skipped: AtomicU32::new(0),
        acknowledged: AtomicU32::new(0),
        since: Instant::now(),
        result: Mutex::new(None),
        cancel: Arc::downgrade(&lease),
    });
    slot.batch = Some(batch.clone());
    tauri::async_runtime::spawn(async move {
        let result = run(&lease, &batch, work, keep).await;
        *batch.result.lock().unwrap_or_else(PoisonError::into_inner) = Some(match result {
            Ok(()) => "Completed".into(),
            Err(e) if e.ends_with("before retrying.") => e,
            Err(e) => format!("{e} Check the destination before retrying."),
        });
    });
    Ok(true)
}

// MoveFileExW in the atomic publisher needs a verbatim path beyond MAX_PATH.
// Resolve only a pinned local folder. Every queued child is pinned again at use.
#[cfg(windows)]
fn download_root(dir: &Path) -> Result<PathBuf, String> {
    let _guards = pin(dir, true)?;
    fs::canonicalize(dir).map_err(|_| LOCAL.into())
}

// Hold every component without FILE_SHARE_DELETE through the no-replace commit.
// OPEN_REPARSE_POINT inspects the component itself, never a junction target.
#[cfg(windows)]
fn pin(path: &Path, destination: bool) -> Result<Vec<File>, String> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::path::{Component, Prefix};
    if !path.is_absolute()
        || !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
        || path.components().any(|c| matches!(c, Component::ParentDir))
    {
        return Err(LOCAL.into());
    }
    let mut guards = Vec::new();
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let file = fs::OpenOptions::new()
            // FILE_LIST_DIRECTORY / FILE_READ_DATA participates in share checks.
            // A metadata-only open (zero access) did not prevent a rename on NTFS.
            .access_mode(1)
            // Finalization requires write sharing on the receiving directory.
            // Keep delete sharing off on every component, including the leaf.
            .share_mode(if destination && part == path { 3 } else { 1 })
            .custom_flags(0x0220_0000)
            .open(part)
            .map_err(|_| LOCAL)?;
        if file.metadata().map_err(|_| LOCAL)?.file_attributes() & 0x400 != 0 {
            return Err("Links and reparse points cannot be transferred.".into());
        }
        guards.push(file);
    }
    Ok(guards)
}

#[cfg(not(windows))]
fn pin(path: &Path, _destination: bool) -> Result<Vec<File>, String> {
    for part in path.ancestors() {
        if fs::symlink_metadata(part).map_err(|_| LOCAL)?.is_symlink() {
            return Err(LOCAL.into());
        }
    }
    Ok(vec![])
}

fn folder(dir: &Path, name: &str, keep: bool) -> Result<Option<PathBuf>, String> {
    for candidate in names::candidates(&names::sanitize(name)) {
        let path = dir.join(candidate);
        match fs::create_dir(&path) {
            Ok(()) => return Ok(Some(path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if !keep {
                    return Ok(None);
                }
            }
            Err(_) => return Err(LOCAL.into()),
        }
    }
    Err(LOCAL.into())
}

fn check_budget(done: usize, queued: usize, adding: usize, depth: usize) -> Result<(), String> {
    if (adding != 0 && depth > 32) || done.saturating_add(queued).saturating_add(adding) > LIMIT {
        return Err(TOO_MANY.into());
    }
    Ok(())
}

fn skip(batch: &Batch) {
    batch.skipped.fetch_add(1, Ordering::Relaxed);
}
fn add_size(batch: &Batch, n: u64) -> Result<(), String> {
    let total = batch
        .bytes
        .load(Ordering::Relaxed)
        .checked_add(n)
        .filter(|v| *v <= 9_007_199_254_740_991)
        .ok_or(TOO_MANY)?;
    batch.bytes.store(total, Ordering::Relaxed);
    Ok(())
}

async fn run(
    lease: &Explorer,
    batch: &Batch,
    mut queue: Vec<Work>,
    keep: bool,
) -> Result<(), String> {
    let mut count = 0;
    let mut visited = std::collections::HashSet::new();
    while let Some(item) = queue.pop() {
        if lease.closed() {
            return Err("Transfer stopped.".into());
        }
        let depth = match &item {
            Work::Up(_, _, d) | Work::Down(_, _, d) => *d,
        };
        check_budget(count, queue.len(), 1, depth)?;
        count += 1;
        match item {
            Work::Up(path, to, depth) => {
                let _guard = pin(&path, false)?;
                let meta = fs::symlink_metadata(&path).map_err(|_| LOCAL)?;
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| n.len() <= 255)
                    .ok_or(LOCAL)?;
                let name = checked_name(name)?;
                let result = if meta.is_dir() {
                    match lease
                        .page(Request::Mkdir {
                            id: &to,
                            name,
                            keep,
                        })
                        .await
                    {
                        Ok(page) => {
                            let child = page.items.first().filter(|e| e.folder).ok_or(LOCAL)?;
                            for entry in fs::read_dir(&path).map_err(|_| LOCAL)? {
                                check_budget(count, queue.len(), 1, depth + 1)?;
                                queue.push(Work::Up(
                                    entry.map_err(|_| LOCAL)?.path(),
                                    child.id.clone(),
                                    depth + 1,
                                ));
                            }
                            Ok(())
                        }
                        Err(err) => Err(err),
                    }
                } else if meta.is_file() {
                    add_size(batch, meta.len())?;
                    let source = Source {
                        path: path.clone(),
                        size: meta.len(),
                        modified: meta.modified().ok(),
                    };
                    lease
                        .upload(&to, name, keep, source, batch.progress.clone())
                        .await
                } else {
                    return Err(LOCAL.into());
                };
                match result {
                    Err(CommandError::Refused(s)) if !keep && s == "Name already exists" => {
                        if meta.is_file() {
                            batch.bytes.fetch_sub(meta.len(), Ordering::Relaxed);
                        }
                        skip(batch)
                    }
                    Err(err) => return Err(message(err)),
                    Ok(()) => {
                        if meta.is_file() {
                            batch.acknowledged.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
            Work::Down(id, dir, depth) => {
                if !visited.insert(id.clone()) {
                    return Err(TOO_MANY.into());
                }
                let _guard = pin(&dir, true)?;
                let page = lease
                    .page(Request::Stat { id: &id })
                    .await
                    .map_err(message)?;
                let entry = page
                    .items
                    .first()
                    .filter(|e| e.id == id)
                    .ok_or("Item changed.")?;
                if entry.folder {
                    let Some(dest) = folder(&dir, &entry.name, keep)? else {
                        skip(batch);
                        continue;
                    };
                    let mut offset = 0;
                    loop {
                        let page = lease
                            .page(Request::List { id: &id, offset })
                            .await
                            .map_err(message)?;
                        check_budget(count, queue.len(), page.items.len(), depth + 1)?;
                        queue.extend(
                            page.items
                                .into_iter()
                                .map(|e| Work::Down(e.id, dest.clone(), depth + 1)),
                        );
                        let Some(next) = page.next else { break };
                        offset = next;
                    }
                } else {
                    if !keep && fs::symlink_metadata(dir.join(names::sanitize(&entry.name))).is_ok()
                    {
                        skip(batch);
                        continue;
                    }
                    add_size(batch, entry.size.ok_or("Unknown file size.")?)?;
                    lease
                        .download(entry, dir, batch.progress.clone())
                        .await
                        .map_err(message)?;
                    batch.acknowledged.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn traversal_checks_the_entire_queue_before_adding_children() {
        assert!(check_budget(1000, 3000, 96, 32).is_ok());
        assert!(check_budget(1001, 3000, 96, 32).is_err());
        assert!(check_budget(1, 0, 1, 33).is_err());
        assert!(check_budget(4096, 0, 0, 33).is_ok());
        assert!(check_budget(1, usize::MAX, 1, 1).is_err());
    }

    #[test]
    fn rejects_names_that_would_break_the_lease() {
        for name in [
            "..",
            "a/b",
            "x\\y",
            ":",
            "a.",
            "x ",
            "",
            "\u{202e}exe",
            "a\0b",
        ] {
            assert!(checked_name(name).is_err());
        }
        assert!(checked_name(&"x".repeat(256)).is_err());
        assert!(checked_name("\u{1f30d}.txt").is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn rejects_external_paths_and_holds_the_download_root() -> std::io::Result<()> {
        assert!(pin(Path::new(r"\\server\share"), true).is_err());
        assert!(pin(Path::new(r"C:\Windows\.."), true).is_err());
        let base = std::env::current_dir()?
            .join(Key16::random().ok_or(std::io::ErrorKind::Other)?.to_wire());
        fs::create_dir(&base)?;
        let guards = pin(&base, true).map_err(std::io::Error::other)?;
        let child = base.join("synthetic");
        fs::write(&child, b"test")?;
        let child_guards = pin(&child, false).map_err(std::io::Error::other)?;
        assert_eq!(fs::read(&child)?, b"test");
        assert!(fs::OpenOptions::new().write(true).open(&child).is_err());
        drop(child_guards);
        let published = openlink_core::files::stream::finalize(&base, "published", &child)?;
        fs::remove_file(published)?;
        let renamed = base.with_extension("changed");
        let result = fs::rename(&base, &renamed);
        drop(guards);
        fs::remove_dir(if result.is_err() { base } else { renamed })?;
        assert!(result.is_err());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn publishes_beyond_the_legacy_windows_path_limit() -> std::io::Result<()> {
        let base = std::env::current_dir()?
            .join(Key16::random().ok_or(std::io::ErrorKind::Other)?.to_wire());
        fs::create_dir(&base)?;
        let root = download_root(&base).map_err(std::io::Error::other)?;
        let first = root.join("a".repeat(118));
        let dest = first.join("b".repeat(118));
        fs::create_dir_all(&dest)?;
        let guards = pin(&dest, true).map_err(std::io::Error::other)?;
        let part = dest.join("transfer.part");
        assert!(part.as_os_str().len() > 260);
        fs::write(&part, b"new")?;
        fs::write(dest.join("end.bin"), b"old")?;
        let final_path = openlink_core::files::stream::finalize(&dest, "end.bin", &part)?;
        assert_eq!(fs::read(&final_path)?, b"new");
        assert_eq!(fs::read(dest.join("end.bin"))?, b"old");
        fs::remove_file(final_path)?;
        fs::remove_file(dest.join("end.bin"))?;
        drop(guards);
        fs::remove_dir(dest)?;
        fs::remove_dir(first)?;
        fs::remove_dir(base)
    }

    #[test]
    fn never_merges_into_existing_folders() -> std::io::Result<()> {
        let base = std::env::current_dir()?
            .join(Key16::random().ok_or(std::io::ErrorKind::Other)?.to_wire());
        fs::create_dir(&base)?;
        let guards = pin(&base, true).map_err(std::io::Error::other)?;
        let one = folder(&base, "../NUL", false)
            .map_err(std::io::Error::other)?
            .ok_or(std::io::ErrorKind::Other)?;
        assert_eq!(one.parent(), Some(base.as_path()));
        assert!(
            folder(&base, "../NUL", false)
                .map_err(std::io::Error::other)?
                .is_none()
        );
        let two = folder(&base, "../NUL", true)
            .map_err(std::io::Error::other)?
            .ok_or(std::io::ErrorKind::Other)?;
        assert_ne!(one, two);
        drop(guards);
        fs::remove_dir(one)?;
        fs::remove_dir(two)?;
        fs::remove_dir(base)
    }
}
