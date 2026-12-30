//! File transfer inside the engine (specification §11.7): control messages on the session,
//! user commands, and the binary data connections (`openlink-file/1`).
//!
//! Authorization is checked under the state lock at every step: when an offer arrives or is
//! made, when the user accepts, and when a data connection claims its transfer. A claim must
//! come from the TLS-authenticated device that owns the transfer, carry the token this PC issued,
//! arrive before the deadline, and find the direction still permitted; it is single use.
//! Revocation, unpairing and the end of the session cancel every affected transfer through its
//! cancellation token, which stops the stream and deletes partial files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::feature_ops::{effective, established, send};
use super::{Device, Shared};
use crate::engine::{CommandError, FilesSnapshot};
use crate::files::book::{Claim, Direction, LocalFile, Work};
use crate::files::stream::{self, HEADER_LEN};
use crate::identity::Fingerprint;
use crate::protocol::{
    FileCancelReason, FileRejectReason, Key16, Message, WireFileName, limits::MAX_SAFE_INTEGER,
};
use crate::transport::tls::ServerStream;
use crate::trust::now_ms;

/// Time the phone has to send the header after the handshake.
const HEADER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// Maximum cadence for progress updates and deadline checks while transfers are unfinished.
const FILES_TICK: std::time::Duration = std::time::Duration::from_millis(250);

fn random_key() -> Result<Key16, CommandError> {
    use aws_lc_rs::rand::SecureRandom as _;
    let mut bytes = [0u8; 16];
    aws_lc_rs::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| CommandError::Busy)?;
    Ok(Key16(bytes))
}

fn parse_key(id: &str) -> Result<Key16, CommandError> {
    Key16::from_wire(id).ok_or(CommandError::InvalidInput("transfer"))
}

/// Handles a `file_*` message from the registered, established session. Returns whether the
/// view changed.
pub(super) fn handle(device: &mut Device, message: Message, now: u64) -> bool {
    let eff = effective(device);
    match message {
        Message::FileOffer(offer) => {
            let verdict = if !eff.files_from_peer {
                Err(FileRejectReason::NotPermitted)
            } else if offer.token.is_some() {
                // Tokens are issued by the PC only.
                Err(FileRejectReason::Other)
            } else {
                match random_key() {
                    Ok(token) => device.feat.files.incoming_offer(&offer, token, now),
                    Err(_) => Err(FileRejectReason::Other),
                }
            };
            match verdict {
                Ok(()) => true,
                Err(reason) => {
                    // A replayed id that is still known keeps its entry and gets no answer that
                    // could be confused with the original.
                    if !(reason == FileRejectReason::Other
                        && device.feat.files.contains(&offer.transfer))
                    {
                        send(
                            device,
                            Message::FileResponse {
                                transfer: offer.transfer,
                                accepted: false,
                                reason: Some(reason),
                                token: None,
                            },
                            false,
                        );
                    }
                    false
                }
            }
        }
        Message::FileResponse {
            transfer,
            accepted,
            reason,
            ..
        } => {
            if accepted && !eff.files_to_peer {
                // Permission withdrawn here in the meantime.
                if let Some(m) = device
                    .feat
                    .files
                    .cancel(&transfer, FileCancelReason::Revoked, now)
                {
                    send(device, m, false);
                }
                return true;
            }
            device
                .feat
                .files
                .peer_response(&transfer, accepted, reason, now)
        }
        Message::FileCancel { transfer, reason } => {
            device.feat.files.peer_cancel(&transfer, reason, now)
        }
        _ => false,
    }
}

/// A local path prepared for an offer: regular file, known size, a valid wire name.
fn prepare(path: &Path) -> Result<LocalFile, CommandError> {
    let meta = std::fs::metadata(path)
        .map_err(|_| CommandError::Refused(format!("{} cannot be read", display_name(path))))?;
    if !meta.is_file() {
        return Err(CommandError::Refused(format!(
            "{} is not a file; folders are not supported",
            display_name(path)
        )));
    }
    let raw = display_name(path);
    let mut name = raw.as_str();
    while name.len() > crate::protocol::limits::MAX_FILE_NAME_LEN {
        let mut end = name.len() - 1;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name = &name[..end];
    }
    let name = WireFileName::new(name).map_err(|_| CommandError::InvalidInput("file name"))?;
    Ok(LocalFile {
        path: path.to_path_buf(),
        name,
        size: meta.len(),
        modified: meta.modified().ok(),
    })
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "file".to_owned())
}

impl Shared {
    /// Builds and publishes the files snapshot unless a newer one is out.
    pub(in crate::engine) fn publish_files(&self) {
        let next = {
            let mut state = self.lock();
            state.files_revision += 1;
            let mut transfers: Vec<_> = state
                .devices
                .values()
                .flat_map(|d| d.feat.files.views(&d.stored.id))
                .collect();
            transfers.sort_by(|a, b| b.created_ms.cmp(&a.created_ms).then(a.id.cmp(&b.id)));
            FilesSnapshot {
                revision: state.files_revision,
                transfers,
                download_dir: state.download_dir.clone(),
            }
        };
        self.files_tx.send_if_modified(|current| {
            if next.revision <= current.revision {
                return false;
            }
            current.revision = next.revision;
            if *current == next {
                return false;
            }
            *current = next;
            true
        });
    }

    /// Offers local files to a device. Returns the transfer id.
    pub(in crate::engine) fn send_files(
        &self,
        id: &str,
        paths: &[PathBuf],
    ) -> Result<String, CommandError> {
        let fp = Fingerprint::from_device_id(id).ok_or(CommandError::UnknownDevice)?;
        if paths.is_empty() {
            return Err(CommandError::InvalidInput("no files"));
        }
        if paths.len() > crate::files::MAX_FILES_PER_TRANSFER {
            return Err(CommandError::Refused(format!(
                "send at most {} files at a time",
                crate::files::MAX_FILES_PER_TRANSFER
            )));
        }
        let files = paths
            .iter()
            .map(|p| prepare(p))
            .collect::<Result<Vec<_>, _>>()?;
        files
            .iter()
            .try_fold(0u64, |acc, f| acc.checked_add(f.size))
            .filter(|t| *t <= MAX_SAFE_INTEGER)
            .ok_or(CommandError::TooLarge)?;
        let key = random_key()?;
        let token = random_key()?;
        {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            if !established(device) {
                return Err(CommandError::NotConnected);
            }
            if !device.feat.support.files {
                return Err(CommandError::NotSupported);
            }
            if !effective(device).files_to_peer {
                return Err(CommandError::NotPermitted);
            }
            let message = device
                .feat
                .files
                .outgoing_offer(key, token, files, now_ms())
                .map_err(|_| CommandError::Busy)?;
            if !send(device, message, true) {
                device
                    .feat
                    .files
                    .cancel(&key, FileCancelReason::Failed, now_ms());
                return Err(CommandError::Busy);
            }
        }
        self.publish_files();
        Ok(key.to_wire())
    }

    fn device_of(&self, key: &Key16) -> Option<Fingerprint> {
        self.lock()
            .devices
            .iter()
            .find(|(_, d)| d.feat.files.contains(key))
            .map(|(fp, _)| *fp)
    }

    /// Accepts or declines an incoming offer.
    pub(in crate::engine) fn respond_file_offer(
        &self,
        transfer: &str,
        accept: bool,
    ) -> Result<(), CommandError> {
        let key = parse_key(transfer)?;
        let fp = self
            .device_of(&key)
            .ok_or(CommandError::InvalidInput("transfer"))?;
        let folder = if accept {
            let dir =
                self.lock().download_dir.clone().ok_or_else(|| {
                    CommandError::Refused("choose a download folder first".into())
                })?;
            std::fs::create_dir_all(&dir).map_err(|e| {
                CommandError::Refused(format!("the download folder is not available: {e}"))
            })?;
            Some(dir)
        } else {
            None
        };
        {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            if accept && !(established(device) && effective(device).files_from_peer) {
                return Err(CommandError::NotPermitted);
            }
            let message = device
                .feat
                .files
                .decide(&key, folder, now_ms())
                .ok_or_else(|| CommandError::Refused("this offer is no longer waiting".into()))?;
            send(device, message, false);
        }
        self.publish_files();
        Ok(())
    }

    /// Cancels a transfer in any unfinished state.
    pub(in crate::engine) fn cancel_file_transfer(
        &self,
        transfer: &str,
    ) -> Result<(), CommandError> {
        let key = parse_key(transfer)?;
        let fp = self
            .device_of(&key)
            .ok_or(CommandError::InvalidInput("transfer"))?;
        {
            let mut state = self.lock();
            if let Some(device) = state.devices.get_mut(&fp)
                && let Some(message) =
                    device
                        .feat
                        .files
                        .cancel(&key, FileCancelReason::Cancelled, now_ms())
            {
                send(device, message, false);
            }
        }
        self.publish_files();
        Ok(())
    }

    /// Removes finished transfers from the list (files on disk stay).
    pub(in crate::engine) fn clear_file_transfers(&self) {
        {
            let mut state = self.lock();
            for device in state.devices.values_mut() {
                device.feat.files.clear_finished();
            }
        }
        self.publish_files();
    }

    /// Sets the folder for received files.
    pub(in crate::engine) fn set_download_dir(&self, dir: PathBuf) {
        self.lock().download_dir = Some(dir);
        self.publish_files();
    }

    /// The local path of a file of a transfer (verified received file, or the sent source).
    pub(in crate::engine) fn transfer_path(&self, transfer: &str, index: usize) -> Option<PathBuf> {
        let key = Key16::from_wire(transfer)?;
        let state = self.lock();
        state
            .devices
            .values()
            .find_map(|d| d.feat.files.path(&key, index))
    }

    /// Wake on a published offer and stop scheduling ticks after the last transfer finishes.
    pub(in crate::engine) async fn maintain_files(&self) {
        let mut files = self.files_tx.subscribe();
        while files
            .wait_for(|snapshot| {
                snapshot
                    .transfers
                    .iter()
                    .any(|transfer| !transfer.status.is_finished())
            })
            .await
            .is_ok()
        {
            tokio::time::sleep(FILES_TICK).await;
            self.files_tick();
        }
    }

    /// Deadlines and speed samples; publishes while anything is running.
    fn files_tick(&self) {
        let now = now_ms();
        let changed = {
            let mut state = self.lock();
            let mut changed = false;
            for device in state.devices.values_mut() {
                if !device.feat.files.needs_tick() {
                    continue;
                }
                let (messages, c) = device.feat.files.tick(now);
                changed |= c;
                for message in messages {
                    send(device, message, false);
                }
            }
            changed
        };
        if changed {
            self.publish_files();
        }
    }

    fn claim(&self, fp: &Fingerprint, key: &Key16, token: &Key16) -> Option<Claim> {
        let claim = {
            let mut state = self.lock();
            let device = state.devices.get_mut(fp)?;
            if !established(device) {
                return None;
            }
            let eff = effective(device);
            device.feat.files.claim(
                key,
                token,
                |d| match d {
                    Direction::Outgoing => eff.files_to_peer,
                    Direction::Incoming => eff.files_from_peer,
                },
                now_ms(),
            )
        };
        if claim.is_some() {
            self.publish_files();
        }
        claim
    }

    fn finished(
        &self,
        fp: &Fingerprint,
        key: &Key16,
        result: Result<(), stream::StreamError>,
        received: Vec<PathBuf>,
    ) {
        {
            let mut state = self.lock();
            if let Some(device) = state.devices.get_mut(fp)
                && let Some(message) = device.feat.files.finish(key, result, received, now_ms())
            {
                send(device, message, false);
            }
        }
        self.publish_files();
    }
}

/// Serves one `openlink-file/1` connection from the authenticated device `fp`.
pub(in crate::engine) async fn serve_data(
    shared: Arc<Shared>,
    mut stream: ServerStream,
    fp: Fingerprint,
) {
    let mut header = [0u8; HEADER_LEN];
    let read = tokio::select! {
        r = tokio::time::timeout(HEADER_TIMEOUT, stream.read_exact(&mut header)) => r,
        () = shared.cancel.cancelled() => return,
    };
    if !matches!(read, Ok(Ok(_))) {
        tracing::debug!(device = %fp, "file connection without a header");
        return;
    }
    let Some((key, token)) = stream::parse_header(&header) else {
        tracing::debug!(device = %fp, "file connection with a malformed header");
        return;
    };
    let Some(claim) = shared.claim(&fp, &key, &token) else {
        // Unknown, foreign, expired, replayed or no longer permitted.
        tracing::info!(device = %fp, transfer = %key.short(), "file connection refused");
        return;
    };
    tracing::info!(device = %fp, transfer = %key.short(), "file transfer started");
    let cancel = claim.cancel.clone();
    let engine_cancel = shared.cancel.clone();
    let stop = tokio_util::sync::CancellationToken::new();
    let watcher = {
        let stop = stop.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = cancel.cancelled() => stop.cancel(),
                () = engine_cancel.cancelled() => stop.cancel(),
                () = stop.cancelled() => {}
            }
        })
    };
    let mut received = Vec::new();
    let result = match claim.work {
        Work::Send(sources) => stream::send(&mut stream, sources, &claim.progress, &stop).await,
        Work::Receive { dir, targets, tag } => {
            stream::receive(
                &mut stream,
                dir,
                tag,
                targets,
                &claim.progress,
                &stop,
                &mut received,
            )
            .await
        }
    };
    stop.cancel();
    let _ = watcher.await;
    match &result {
        Ok(()) => tracing::info!(device = %fp, transfer = %key.short(), "file transfer completed"),
        Err(error) => {
            tracing::info!(device = %fp, transfer = %key.short(), %error, "file transfer failed");
        }
    }
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), stream.shutdown()).await;
    shared.finished(&fp, &key, result, received);
}
