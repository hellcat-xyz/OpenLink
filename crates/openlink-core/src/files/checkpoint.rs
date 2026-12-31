//! Receiver-private checkpoints for negotiated, single-document suffix streams.
//! A checkpoint is never published in place. Its name is a digest, never a remote path.
use super::*;
use std::fs;
use std::io;
use std::time::UNIX_EPOCH;

pub(crate) const MIN: u64 = 8 << 20;
pub(crate) const MAX: u64 = 1 << 30;
const AGE: Duration = Duration::from_secs(24 * 3600);

pub(crate) fn valid(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for b in bytes {
        let _ = write!(text, "{b:02x}");
    }
    text
}

fn key(parts: &[&[u8]]) -> String {
    let mut ctx = digest::Context::new(&digest::SHA256);
    for part in parts {
        ctx.update(&(part.len() as u64).to_be_bytes());
        ctx.update(part);
    }
    hex(ctx.finish().as_ref())
}

fn storage_error(e: io::Error) -> StreamError {
    storage(0, e)
}

fn hash(file: &mut File, length: u64, cancel: &CancellationToken) -> Result<String, StreamError> {
    let mut ctx = digest::Context::new(&digest::SHA256);
    let mut remaining = length;
    let mut buffer = vec![0u8; 128 * 1024];
    while remaining > 0 {
        if cancel.is_cancelled() {
            return Err(StreamError::Cancelled);
        }
        let want = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..want])
            .map_err(storage_error)?;
        ctx.update(&buffer[..want]);
        remaining -= want as u64;
    }
    Ok(hex(ctx.finish().as_ref()))
}

pub(crate) fn inspect(
    source: &Source,
    length: u64,
    cancel: &CancellationToken,
) -> Result<(String, String), StreamError> {
    let mut file = File::open(&source.path).map_err(storage_error)?;
    let before = file.metadata().map_err(storage_error)?;
    if !before.is_file() || !unchanged(&before, source) || length > source.size {
        return Err(StreamError::SourceChanged(0));
    }
    let modified = source
        .modified
        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
        .ok_or(StreamError::SourceChanged(0))?;
    let contents = hash(&mut file, length, cancel)?;
    if !unchanged(&file.metadata().map_err(storage_error)?, source) {
        return Err(StreamError::SourceChanged(0));
    }
    let version = key(&[
        source.path.as_os_str().as_encoded_bytes(),
        &source.size.to_be_bytes(),
        &modified.as_nanos().to_be_bytes(),
        contents.as_bytes(),
    ]);
    Ok((contents, version))
}

#[derive(Clone)]
pub(crate) struct Scope {
    dir: PathBuf,
    peer: String,
}

impl Scope {
    pub(crate) fn new(dir: PathBuf, device: &str, paired: u64) -> Self {
        Self {
            dir,
            peer: key(&[device.as_bytes(), &paired.to_be_bytes()]),
        }
    }

    pub(crate) fn open(
        &self,
        token: &str,
        expected: &str,
        destination: &Path,
        target: &Target,
        cancel: &CancellationToken,
    ) -> Result<Part, StreamError> {
        if !valid(token) || !valid(expected) || !(MIN..=MAX).contains(&target.size) {
            return Err(StreamError::Integrity(0));
        }
        storage_dir(&self.dir).map_err(storage_error)?;
        let id = key(&[
            self.peer.as_bytes(),
            token.as_bytes(),
            expected.as_bytes(),
            destination.as_os_str().as_encoded_bytes(),
            target.name.as_bytes(),
            &target.size.to_be_bytes(),
        ]);
        let path = self.dir.join(format!("{id}.part"));
        prune(&self.dir, Some(&path));
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            opts.share_mode(0).custom_flags(0x0020_0000);
        }
        let mut file = opts.open(&path).map_err(storage_error)?;
        let meta = file.metadata().map_err(storage_error)?;
        if !meta.is_file() || link(&meta) {
            return Err(StreamError::Integrity(0));
        }
        if meta.len() > target.size {
            file.set_len(0).map_err(storage_error)?;
        }
        let offset = file.metadata().map_err(storage_error)?.len();
        let prefix = hash(&mut file, offset, cancel)?;
        Ok(Part {
            file,
            path,
            offset,
            prefix,
            expected: expected.to_owned(),
        })
    }
}

fn link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

fn storage_dir(dir: &Path) -> io::Result<()> {
    if !dir.exists() {
        fs::create_dir(dir)?;
    }
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || link(&meta) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

pub(crate) fn prune(dir: &Path, keep: Option<&Path>) {
    if !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !link(&m)) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut other = 0;
    for entry in entries.flatten().take(64) {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "part")
            || !path.file_stem().and_then(|s| s.to_str()).is_some_and(valid)
        {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if link(&meta) || !meta.is_file() {
            continue;
        }
        if Some(path.as_path()) != keep {
            other += 1;
        }
        if other > 1 && Some(path.as_path()) != keep
            || meta
                .modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_none_or(|age| age > AGE)
        {
            let _ = fs::remove_file(path);
        }
    }
}

pub(crate) struct Part {
    file: File,
    path: PathBuf,
    pub offset: u64,
    pub prefix: String,
    expected: String,
}

impl Part {
    pub(crate) fn discard(self) {
        drop(self.file);
        let _ = fs::remove_file(self.path);
    }

    pub(crate) async fn receive<S: AsyncRead + AsyncWrite + Unpin>(
        self,
        socket: &mut S,
        dir: PathBuf,
        target: Target,
        progress: &Progress,
        cancel: &CancellationToken,
    ) -> Result<(), StreamError> {
        let mut file = tokio::fs::File::from_std(self.file);
        let mut remaining = target
            .size
            .checked_sub(self.offset)
            .ok_or(StreamError::Integrity(0))?;
        progress.reused.fetch_add(self.offset, Ordering::Relaxed);
        progress.bytes.fetch_add(self.offset, Ordering::Relaxed);
        let mut digest = digest::Context::new(&digest::SHA256);
        let mut buffer = vec![0; CHUNK];
        let mut expected = [0u8; DIGEST_LEN];
        let copy = async {
            while remaining > 0 {
                let n = remaining.min(CHUNK as u64) as usize;
                read_timed(socket, &mut buffer[..n]).await?;
                file.write_all(&buffer[..n]).await.map_err(storage_error)?;
                digest.update(&buffer[..n]);
                progress.bytes.fetch_add(n as u64, Ordering::Relaxed);
                remaining -= n as u64;
            }
            read_timed(socket, &mut expected).await
        };
        let result = tokio::select! {
            biased;
            () = cancel.cancelled() => Err(StreamError::Cancelled),
            result = copy => result,
        };
        file.flush().await.map_err(storage_error)?;
        result?;
        if !bool::from(sha256_array(digest).ct_eq(&expected)) {
            drop(file);
            let _ = fs::remove_file(self.path);
            return Err(StreamError::Integrity(0));
        }
        let input = file.into_std().await;
        let gate = cancel.clone();
        let path = self.path;
        // Join the blocking finalizer even on cancellation to retain directory guards.
        tokio::task::spawn_blocking(move || {
            let result = publish(input, &dir, target, self.expected, &gate);
            if result.is_ok() || matches!(result, Err(StreamError::Integrity(_))) {
                let _ = fs::remove_file(path);
            }
            result
        })
        .await
        .map_err(|_| StreamError::Cancelled)??;
        progress.files_done.fetch_add(1, Ordering::Relaxed);
        write_timed(socket, &[ACK_OK]).await?;
        tokio::time::timeout(STALL_TIMEOUT, socket.flush())
            .await
            .map_err(|_| StreamError::Stalled)?
            .map_err(StreamError::Connection)
    }
}

fn publish(
    mut input: File,
    dir: &Path,
    target: Target,
    expected: String,
    cancel: &CancellationToken,
) -> Result<(), StreamError> {
    input.rewind().map_err(storage_error)?;
    if input.metadata().map_err(storage_error)?.len() != target.size {
        return Err(StreamError::Integrity(0));
    }
    let tag = Key16::random().ok_or(StreamError::Cancelled)?.to_wire();
    let mut partial = begin(dir, &tag, 0, target.size)?;
    let mut buf = vec![0; CHUNK];
    while partial.written < target.size {
        if cancel.is_cancelled() {
            return Err(StreamError::Cancelled);
        }
        let count = (target.size - partial.written).min(CHUNK as u64) as usize;
        input.read_exact(&mut buf[..count]).map_err(storage_error)?;
        partial
            .file
            .as_mut()
            .ok_or(StreamError::Cancelled)?
            .write_all(&buf[..count])
            .map_err(storage_error)?;
        partial.ctx.update(&buf[..count]);
        partial.written += count as u64;
    }
    let actual = sha256_array(partial.ctx.clone());
    if hex(&actual) != expected {
        return Err(StreamError::Integrity(0));
    }
    finish(partial, &actual, dir, &target.name, cancel)?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn restart_rechecks_prefix_identity_and_complete_digest() {
        let dir = std::env::temp_dir().join(Key16::random().unwrap().to_wire());
        fs::create_dir(&dir).unwrap();
        let cache = dir.join("parts");
        let src = dir.join("source");
        let data = vec![42u8; MIN as usize];
        fs::write(&src, &data).unwrap();
        let source = Source {
            path: src.clone(),
            size: MIN,
            modified: fs::metadata(&src).unwrap().modified().ok(),
        };
        let cancel = CancellationToken::new();
        let (expected, _) = inspect(&source, MIN, &cancel).unwrap();
        let scope = Scope::new(cache.clone(), "phone", 1);
        let target = Target {
            name: "received".into(),
            size: MIN,
        };
        let open =
            |s: &Scope, token: &str| s.open(token, &expected, &dir, &target, &cancel).unwrap();
        let mut partial = open(&scope, &expected);
        partial.file.write_all(&data[..CHUNK]).unwrap();
        let path = partial.path.clone();
        drop(partial);
        let foreign = Scope::new(cache.clone(), "other", 1);
        assert_eq!(open(&foreign, &expected).offset, 0);
        let new_pair = Scope::new(cache.clone(), "phone", 2);
        assert_eq!(open(&new_pair, &expected).offset, 0);
        // Recreate the original scope after an application restart.
        let scope = Scope::new(cache.clone(), "phone", 1);
        fs::write(&path, &data[..CHUNK]).unwrap();
        let part = open(&scope, &expected);
        assert_eq!(part.offset, CHUNK as u64);
        assert_eq!(
            part.prefix,
            inspect(&source, CHUNK as u64, &cancel).unwrap().0
        );
        let progress = Progress::default();
        let (mut a, mut b) = tokio::io::duplex(16384);
        let sources = Arc::from([source.clone()]);
        let (sent, received) = tokio::join!(
            send_from(&mut a, sources, &progress, &cancel, CHUNK as u64),
            part.receive(&mut b, dir.clone(), target.clone(), &progress, &cancel)
        );
        sent.unwrap();
        received.unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read(dir.join("received")).unwrap(), data);
        fs::remove_file(dir.join("received")).unwrap();
        let mut corrupt = open(&scope, &expected);
        corrupt.file.write_all(&data).unwrap();
        corrupt.file.rewind().unwrap();
        corrupt.file.write_all(b"x").unwrap();
        assert!(matches!(
            publish(corrupt.file, &dir, target, expected, &cancel),
            Err(StreamError::Integrity(0))
        ));
        assert!(!dir.join("received").exists());
        for item in fs::read_dir(&cache).unwrap() {
            fs::remove_file(item.unwrap().path()).unwrap();
        }
        fs::remove_dir(cache).unwrap();
        fs::remove_file(src).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
