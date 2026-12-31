//! The binary data connection of a file transfer (specification §11.7.3).
//!
//! After TLS (`openlink-file/1`) the phone writes a 36-byte header: `OLF1`, the transfer id and
//! the token (16 bytes each). Then the sender writes, for every offered file in order, exactly
//! `size` raw bytes followed by their 32-byte SHA-256 digest. After verifying and finalizing every
//! file the receiver writes one byte `0x00` and closes. Nothing else is on the connection.
//!
//! Throughput design: file I/O and SHA-256 run on a blocking worker thread, TLS runs on the async
//! task, and they exchange a fixed set of reusable 1 MiB buffers. Memory per transfer is bounded
//! by [`BUFFERS`] × [`CHUNK`] regardless of file size, and a slow disk or network back-pressures
//! the other side instead of growing a queue. Hashing happens while streaming on both ends; no
//! file is read twice.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};

#[path = "checkpoint.rs"]
pub(crate) mod checkpoint;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use aws_lc_rs::digest;
use subtle::ConstantTimeEq;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::names;
use crate::protocol::{FileCancelReason, Key16};

/// First bytes of the header.
pub const MAGIC: [u8; 4] = *b"OLF1";
/// Header length: magic, transfer id, token.
pub const HEADER_LEN: usize = 36;
/// SHA-256 digest length.
pub const DIGEST_LEN: usize = 32;
/// Buffer size of one pipeline stage.
pub const CHUNK: usize = 1024 * 1024;
/// Buffers per transfer.
pub const BUFFERS: usize = 4;
/// A read or write that makes no progress for this long fails the transfer.
pub const STALL_TIMEOUT: Duration = Duration::from_secs(30);
/// Time the receiver may take to verify and finalize after the last byte.
pub const ACK_TIMEOUT: Duration = Duration::from_secs(120);
/// The receiver's confirmation byte.
pub const ACK_OK: u8 = 0;

/// Progress counters, updated without locks and read by a UI ticker.
#[derive(Debug, Default)]
pub struct Progress {
    /// Bytes of file content sent or received.
    pub bytes: AtomicU64,
    /// Verified bytes reused from previous attempts.
    pub reused: AtomicU64,
    /// Files completed (sent with digest, or verified and finalized).
    pub files_done: AtomicUsize,
}

/// Why a transfer stream failed.
#[derive(Debug, thiserror::Error)]
pub enum StreamError {
    /// The connection failed.
    #[error("connection failed: {0}")]
    Connection(std::io::Error),
    /// The peer closed before all bytes arrived.
    #[error("the connection ended before the transfer completed")]
    Truncated,
    /// A digest did not match.
    #[error("file {0} failed the SHA-256 check")]
    Integrity(usize),
    /// A source file's size or modification time changed while it was sent.
    #[error("file {0} changed while it was being sent")]
    SourceChanged(usize),
    /// Reading or writing a local file failed.
    #[error("file {index}: {error}")]
    Storage {
        /// File index.
        index: usize,
        /// The error.
        error: std::io::Error,
    },
    /// The destination ran out of space.
    #[error("not enough free space")]
    NoSpace,
    /// No progress within [`STALL_TIMEOUT`].
    #[error("the transfer stalled")]
    Stalled,
    /// Cancelled locally.
    #[error("cancelled")]
    Cancelled,
    /// The receiver closed without confirming.
    #[error("the receiver did not confirm the transfer")]
    NotConfirmed,
}

impl StreamError {
    /// The `file_cancel` reason that describes this failure.
    pub fn reason(&self) -> FileCancelReason {
        match self {
            Self::Integrity(_) => FileCancelReason::Integrity,
            Self::SourceChanged(_) => FileCancelReason::SourceChanged,
            Self::NoSpace => FileCancelReason::NoSpace,
            Self::Stalled => FileCancelReason::Timeout,
            Self::Cancelled => FileCancelReason::Cancelled,
            _ => FileCancelReason::Failed,
        }
    }
}

fn is_disk_full(error: &std::io::Error) -> bool {
    // ERROR_HANDLE_DISK_FULL (39), ERROR_DISK_FULL (112).
    error.kind() == ErrorKind::StorageFull || matches!(error.raw_os_error(), Some(39 | 112))
}

fn storage(index: usize, error: std::io::Error) -> StreamError {
    if is_disk_full(&error) {
        StreamError::NoSpace
    } else {
        StreamError::Storage { index, error }
    }
}

/// The header the phone writes first.
pub fn header(transfer: &Key16, token: &Key16) -> [u8; HEADER_LEN] {
    let mut out = [0u8; HEADER_LEN];
    out[..4].copy_from_slice(&MAGIC);
    out[4..20].copy_from_slice(&transfer.0);
    out[20..].copy_from_slice(&token.0);
    out
}

/// Parses a header; `None` if the magic is wrong.
pub fn parse_header(bytes: &[u8; HEADER_LEN]) -> Option<(Key16, Key16)> {
    if bytes[..4] != MAGIC {
        return None;
    }
    let mut transfer = [0u8; 16];
    let mut token = [0u8; 16];
    transfer.copy_from_slice(&bytes[4..20]);
    token.copy_from_slice(&bytes[20..]);
    Some((Key16(transfer), Key16(token)))
}

/// Constant-time token comparison.
pub fn token_matches(a: &Key16, b: &Key16) -> bool {
    a.0.ct_eq(&b.0).into()
}

async fn write_timed<S: AsyncWrite + Unpin>(
    stream: &mut S,
    bytes: &[u8],
) -> Result<(), StreamError> {
    match tokio::time::timeout(STALL_TIMEOUT, stream.write_all(bytes)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(StreamError::Connection(e)),
        Err(_) => Err(StreamError::Stalled),
    }
}

async fn read_timed<S: AsyncRead + Unpin>(
    stream: &mut S,
    buf: &mut [u8],
) -> Result<(), StreamError> {
    let mut filled = 0;
    while filled < buf.len() {
        match tokio::time::timeout(STALL_TIMEOUT, stream.read(&mut buf[filled..])).await {
            Ok(Ok(0)) => return Err(StreamError::Truncated),
            Ok(Ok(n)) => filled += n,
            Ok(Err(e)) if e.kind() == ErrorKind::UnexpectedEof => {
                return Err(StreamError::Truncated);
            }
            Ok(Err(e)) => return Err(StreamError::Connection(e)),
            Err(_) => return Err(StreamError::Stalled),
        }
    }
    Ok(())
}

fn buffers() -> (mpsc::Sender<Vec<u8>>, mpsc::Receiver<Vec<u8>>) {
    let (tx, rx) = mpsc::channel(BUFFERS);
    for _ in 0..BUFFERS {
        let _ = tx.try_send(vec![0u8; CHUNK]);
    }
    (tx, rx)
}

fn sha256_array(ctx: digest::Context) -> [u8; DIGEST_LEN] {
    let mut out = [0u8; DIGEST_LEN];
    out.copy_from_slice(ctx.finish().as_ref());
    out
}

// ----- Sending -----

/// A local file to send, with the size and modification time recorded when it was offered.
#[derive(Debug, Clone)]
pub struct Source {
    /// Path on this PC.
    pub path: PathBuf,
    /// Offered size.
    pub size: u64,
    /// Modification time when offered, if the file system reports one.
    pub modified: Option<SystemTime>,
}

enum ReadChunk {
    Data(Vec<u8>, usize),
    End([u8; DIGEST_LEN]),
    Failed(StreamError),
}

fn unchanged(meta: &std::fs::Metadata, source: &Source) -> bool {
    meta.len() == source.size
        && (source.modified.is_none() || meta.modified().ok() == source.modified)
}

fn read_one(
    index: usize,
    source: &Source,
    start: u64,
    data: &mpsc::Sender<ReadChunk>,
    free: &mut mpsc::Receiver<Vec<u8>>,
) -> Result<(), StreamError> {
    let mut file = File::open(&source.path).map_err(|e| storage(index, e))?;
    let meta = file.metadata().map_err(|e| storage(index, e))?;
    if !meta.is_file() || !unchanged(&meta, source) {
        return Err(StreamError::SourceChanged(index));
    }
    let mut ctx = digest::Context::new(&digest::SHA256);
    let mut remaining = source
        .size
        .checked_sub(start)
        .ok_or(StreamError::SourceChanged(index))?;
    if start > 0 {
        file.seek(SeekFrom::Start(start))
            .map_err(|e| storage(index, e))?;
    }
    while remaining > 0 {
        let Some(mut buf) = free.blocking_recv() else {
            return Err(StreamError::Cancelled);
        };
        let want = usize::try_from(remaining.min(CHUNK as u64)).unwrap_or(CHUNK);
        let mut filled = 0;
        while filled < want {
            match file.read(&mut buf[filled..want]) {
                Ok(0) => return Err(StreamError::SourceChanged(index)),
                Ok(n) => filled += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(storage(index, e)),
            }
        }
        ctx.update(&buf[..filled]);
        remaining -= filled as u64;
        if data.blocking_send(ReadChunk::Data(buf, filled)).is_err() {
            return Err(StreamError::Cancelled);
        }
    }
    // A file that grew, shrank or was rewritten during the transfer is not sent as complete.
    let after = file.metadata().map_err(|e| storage(index, e))?;
    if !unchanged(&after, source) {
        return Err(StreamError::SourceChanged(index));
    }
    data.blocking_send(ReadChunk::End(sha256_array(ctx)))
        .map_err(|_| StreamError::Cancelled)
}

/// Streams `sources` with digests and waits for the receiver's confirmation.
pub async fn send<S>(
    stream: &mut S,
    sources: Arc<[Source]>,
    progress: &Progress,
    cancel: &CancellationToken,
) -> Result<(), StreamError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    send_from(stream, sources, progress, cancel, 0).await
}

pub(crate) async fn send_from<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    sources: Arc<[Source]>,
    progress: &Progress,
    cancel: &CancellationToken,
    start: u64,
) -> Result<(), StreamError> {
    if start != 0 && sources.len() != 1 {
        return Err(StreamError::SourceChanged(0));
    }
    progress.reused.fetch_add(start, Ordering::Relaxed);
    progress.bytes.fetch_add(start, Ordering::Relaxed);
    let (data_tx, mut data_rx) = mpsc::channel::<ReadChunk>(BUFFERS);
    let (free_tx, mut free_rx) = buffers();
    let count = sources.len();
    let worker = tokio::task::spawn_blocking(move || {
        for (index, source) in sources.iter().enumerate() {
            if let Err(error) = read_one(index, source, start, &data_tx, &mut free_rx) {
                let _ = data_tx.blocking_send(ReadChunk::Failed(error));
                return;
            }
        }
    });
    let run = async {
        let mut left = count;
        while left > 0 {
            match data_rx.recv().await.ok_or(StreamError::Cancelled)? {
                ReadChunk::Data(buf, n) => {
                    write_timed(stream, &buf[..n]).await?;
                    progress.bytes.fetch_add(n as u64, Ordering::Relaxed);
                    let _ = free_tx.try_send(buf);
                }
                ReadChunk::End(digest) => {
                    write_timed(stream, &digest).await?;
                    progress.files_done.fetch_add(1, Ordering::Relaxed);
                    left -= 1;
                }
                ReadChunk::Failed(error) => return Err(error),
            }
        }
        match tokio::time::timeout(STALL_TIMEOUT, stream.flush()).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(StreamError::Connection(e)),
            Err(_) => return Err(StreamError::Stalled),
        }
        let mut ack = [0u8; 1];
        match tokio::time::timeout(ACK_TIMEOUT, stream.read_exact(&mut ack)).await {
            Ok(Ok(_)) if ack[0] == ACK_OK => Ok(()),
            Ok(Ok(_)) => Err(StreamError::NotConfirmed),
            Ok(Err(e)) if e.kind() == ErrorKind::UnexpectedEof => Err(StreamError::NotConfirmed),
            Ok(Err(e)) => Err(StreamError::Connection(e)),
            Err(_) => Err(StreamError::Stalled),
        }
    };
    let outcome = tokio::select! {
        result = run => result,
        () = cancel.cancelled() => Err(StreamError::Cancelled),
    };
    // The worker may be blocked sending a chunk or waiting for a recycled buffer.
    // Close both ends before joining, even when cancellation interrupted a TLS write.
    drop(data_rx);
    drop(free_tx);
    let _ = worker.await;
    outcome
}

// ----- Receiving -----

/// A file to receive: its sanitized name and the offered size.
#[derive(Debug, Clone)]
pub struct Target {
    /// Safe single path component.
    pub name: String,
    /// Exact size.
    pub size: u64,
}

enum WriteChunk {
    Begin(usize),
    Data(Vec<u8>, usize),
    End([u8; DIGEST_LEN]),
}

/// A partial file that is deleted unless it was finalized.
struct Partial {
    index: usize,
    path: PathBuf,
    file: Option<File>,
    ctx: digest::Context,
    written: u64,
    size: u64,
}

impl Drop for Partial {
    fn drop(&mut self) {
        drop(self.file.take());
        if !self.path.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Moves `temp` to the first free name in `dir` without ever replacing an existing entry.
///
/// Each attempt is one atomic no-replace move (`MoveFileExW` without
/// `MOVEFILE_REPLACE_EXISTING` on Windows, `renameat2(RENAME_NOREPLACE)` on Linux), so a file,
/// directory, symbolic link or junction occupying a candidate name, including one created
/// concurrently, is neither replaced nor followed. There is no check-then-rename fallback: if
/// the file system cannot do the move, finalization fails and the caller deletes the partial file.
pub fn finalize(dir: &Path, name: &str, temp: &Path) -> std::io::Result<PathBuf> {
    for candidate in names::candidates(name) {
        let target = dir.join(&candidate);
        match atomicwrites::move_atomic(temp, &target) {
            Ok(()) => return Ok(target),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            // Windows reports ACCESS_DENIED when a directory holds the name. The check only
            // selects the next name; nothing is ever moved over an existing entry.
            Err(e)
                if e.kind() == ErrorKind::PermissionDenied
                    && std::fs::symlink_metadata(&target).is_ok() => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        ErrorKind::AlreadyExists,
        "no free file name",
    ))
}

fn begin(dir: &Path, tag: &str, index: usize, size: u64) -> Result<Partial, StreamError> {
    let path = dir.join(format!(".openlink-{tag}-{index}.part"));
    // create_new: never opens an existing file or follows a planted link at this path.
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| storage(index, e))?;
    let partial = Partial {
        index,
        path,
        file: Some(file),
        ctx: digest::Context::new(&digest::SHA256),
        written: 0,
        size,
    };
    // Reserving the size up front fails early when the disk is too small and limits
    // fragmentation. The file is deleted unless every byte arrives and verifies.
    if size > 0
        && let Some(file) = partial.file.as_ref()
    {
        file.set_len(size).map_err(|e| storage(index, e))?;
    }
    Ok(partial)
}

/// Verifies and commits one file. Completion boundary: a file counts as delivered once it passes
/// the cancellation check below and its no-replace move succeeds. Cancellation before that
/// point deletes the partial file; a file committed before cancellation is kept and reported.
/// Marks a received file as coming from another device (Mark of the Web, zone 3 "Internet"), the
/// same `Zone.Identifier` stream browsers write, so SmartScreen, Office Protected View and
/// archive tools treat it with caution. Written to the partial file; NTFS keeps the stream when
/// the file is moved to its final name. Best effort: FAT32 and exFAT have no alternate streams.
#[cfg(windows)]
fn mark_of_the_web(path: &Path) {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    if let Err(error) = std::fs::write(&stream, b"[ZoneTransfer]\r\nZoneId=3\r\n") {
        tracing::debug!(%error, "Mark of the Web not written");
    }
}

#[cfg(not(windows))]
fn mark_of_the_web(_path: &Path) {}

fn finish(
    mut partial: Partial,
    expected: &[u8; DIGEST_LEN],
    dir: &Path,
    name: &str,
    cancel: &CancellationToken,
) -> Result<PathBuf, StreamError> {
    let index = partial.index;
    let ctx = std::mem::replace(&mut partial.ctx, digest::Context::new(&digest::SHA256));
    let actual = sha256_array(ctx);
    if partial.written != partial.size || !bool::from(actual.ct_eq(expected)) {
        return Err(StreamError::Integrity(index));
    }
    if let Some(file) = partial.file.take() {
        file.sync_all().map_err(|e| storage(index, e))?;
    }
    mark_of_the_web(&partial.path);
    if cancel.is_cancelled() {
        return Err(StreamError::Cancelled);
    }
    let path = finalize(dir, name, &partial.path).map_err(|e| storage(index, e))?;
    // Finalized: nothing to delete.
    partial.path = PathBuf::new();
    Ok(path)
}

fn write_files(
    dir: &Path,
    tag: &str,
    targets: &[Target],
    data: &mut mpsc::Receiver<WriteChunk>,
    free: &mpsc::Sender<Vec<u8>>,
    results: &mpsc::Sender<Result<PathBuf, StreamError>>,
    cancel: &CancellationToken,
) -> Result<(), StreamError> {
    let mut current: Option<Partial> = None;
    while let Some(chunk) = data.blocking_recv() {
        // Chunks still buffered when the transfer is cancelled are discarded, not written.
        if cancel.is_cancelled() {
            return Err(StreamError::Cancelled);
        }
        match chunk {
            WriteChunk::Begin(index) => {
                let size = targets.get(index).map_or(0, |t| t.size);
                current = Some(begin(dir, tag, index, size)?);
            }
            WriteChunk::Data(buf, n) => {
                let partial = current.as_mut().ok_or(StreamError::Cancelled)?;
                let index = partial.index;
                if let Some(file) = partial.file.as_mut() {
                    file.write_all(&buf[..n]).map_err(|e| storage(index, e))?;
                }
                partial.ctx.update(&buf[..n]);
                partial.written += n as u64;
                let _ = free.try_send(buf);
            }
            WriteChunk::End(expected) => {
                let partial = current.take().ok_or(StreamError::Cancelled)?;
                let name = targets
                    .get(partial.index)
                    .map_or("file", |t| t.name.as_str())
                    .to_owned();
                let path = finish(partial, &expected, dir, &name, cancel)?;
                // Committed: always reported, even if cancellation arrives now.
                if results.blocking_send(Ok(path)).is_err() {
                    return Err(StreamError::Cancelled);
                }
            }
        }
    }
    // The stream ended early or was cancelled: `current` is dropped and deleted.
    Ok(())
}

/// Receives `targets` into `dir`, verifying each file's length and SHA-256 before it gets its
/// final name, then confirms to the sender. Returns the final paths in offer order. Files
/// finalized before a later failure stay (they are complete and verified) and are returned in
/// the error's companion vector through `done`.
pub async fn receive<S>(
    stream: &mut S,
    dir: PathBuf,
    tag: String,
    targets: Arc<[Target]>,
    progress: &Progress,
    cancel: &CancellationToken,
    done: &mut Vec<PathBuf>,
) -> Result<(), StreamError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (data_tx, mut data_rx) = mpsc::channel::<WriteChunk>(BUFFERS);
    let (free_tx, mut free_rx) = buffers();
    let (result_tx, mut result_rx) = mpsc::channel(super::MAX_FILES_PER_TRANSFER + 1);
    let worker_targets = Arc::clone(&targets);
    let worker_cancel = cancel.clone();
    let worker = tokio::task::spawn_blocking(move || {
        if let Err(error) = write_files(
            &dir,
            &tag,
            &worker_targets,
            &mut data_rx,
            &free_tx,
            &result_tx,
            &worker_cancel,
        ) {
            let _ = result_tx.blocking_send(Err(error));
        }
    });
    let run = async {
        let mut digest = [0u8; DIGEST_LEN];
        for (index, target) in targets.iter().enumerate() {
            if data_tx.send(WriteChunk::Begin(index)).await.is_err() {
                return Ok::<bool, StreamError>(false);
            }
            let mut remaining = target.size;
            while remaining > 0 {
                let Some(mut buf) = free_rx.recv().await else {
                    return Ok(false);
                };
                let want = usize::try_from(remaining.min(CHUNK as u64)).unwrap_or(CHUNK);
                read_timed(stream, &mut buf[..want]).await?;
                remaining -= want as u64;
                progress.bytes.fetch_add(want as u64, Ordering::Relaxed);
                if data_tx.send(WriteChunk::Data(buf, want)).await.is_err() {
                    return Ok(false);
                }
            }
            read_timed(stream, &mut digest).await?;
            if data_tx.send(WriteChunk::End(digest)).await.is_err() {
                return Ok(false);
            }
        }
        Ok(true)
    };
    let streamed = tokio::select! {
        result = run => result,
        () = cancel.cancelled() => Err(StreamError::Cancelled),
    };
    // Closing the data channel lets the worker finish the last file or discard a partial one.
    drop(data_tx);
    let mut worker_error = None;
    while let Some(result) = result_rx.recv().await {
        match result {
            Ok(path) => {
                progress.files_done.fetch_add(1, Ordering::Relaxed);
                done.push(path);
            }
            Err(e) => worker_error = Some(e),
        }
    }
    let _ = worker.await;
    match (streamed, worker_error) {
        (Err(e), _) | (Ok(_), Some(e)) => return Err(e),
        (Ok(true), None) if done.len() == targets.len() => {}
        (Ok(_), None) => return Err(StreamError::Cancelled),
    }
    if cancel.is_cancelled() {
        return Err(StreamError::Cancelled);
    }
    write_timed(stream, &[ACK_OK]).await?;
    match tokio::time::timeout(STALL_TIMEOUT, stream.flush()).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(StreamError::Connection(e)),
        Err(_) => Err(StreamError::Stalled),
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
