//! Deterministic tests of the storage worker's cancellation boundary. The worker is driven
//! directly through its channels, so no timing is involved. All data is synthetic.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("openlink-sw-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn digest_of(bytes: &[u8]) -> [u8; DIGEST_LEN] {
    let mut ctx = digest::Context::new(&digest::SHA256);
    ctx.update(bytes);
    sha256_array(ctx)
}

struct Worker {
    data: mpsc::Sender<WriteChunk>,
    results: mpsc::Receiver<Result<PathBuf, StreamError>>,
    handle: std::thread::JoinHandle<Result<(), StreamError>>,
}

fn start(dir: &Path, targets: Vec<Target>, cancel: &CancellationToken) -> Worker {
    let (data, mut data_rx) = mpsc::channel(16);
    let (free_tx, _free_rx) = mpsc::channel(16);
    let (result_tx, results) = mpsc::channel(16);
    let (dir, cancel) = (dir.to_path_buf(), cancel.clone());
    let handle = std::thread::spawn(move || {
        write_files(
            &dir,
            "t",
            &targets,
            &mut data_rx,
            &free_tx,
            &result_tx,
            &cancel,
        )
    });
    Worker {
        data,
        results,
        handle,
    }
}

fn file(data: &mpsc::Sender<WriteChunk>, index: usize, bytes: &[u8]) {
    // Sends fail once a cancelled worker has stopped; that is expected.
    let _ = data.blocking_send(WriteChunk::Begin(index));
    let mut buf = vec![0u8; CHUNK];
    buf[..bytes.len()].copy_from_slice(bytes);
    let _ = data.blocking_send(WriteChunk::Data(buf, bytes.len()));
    let _ = data.blocking_send(WriteChunk::End(digest_of(bytes)));
}

fn target(name: &str, size: usize) -> Target {
    Target {
        name: name.into(),
        size: size as u64,
    }
}

#[test]
fn buffered_chunks_are_not_finalized_after_cancellation() {
    let dir = temp_dir("buffered");
    let cancel = CancellationToken::new();
    let (data, mut data_rx) = mpsc::channel(16);
    // A complete file is already queued when the transfer is cancelled.
    file(&data, 0, b"complete");
    drop(data);
    cancel.cancel();
    let (free_tx, _free_rx) = mpsc::channel(16);
    let (result_tx, mut results) = mpsc::channel(16);
    let outcome = write_files(
        &dir,
        "t",
        &[target("a.txt", 8)],
        &mut data_rx,
        &free_tx,
        &result_tx,
        &cancel,
    );
    assert!(matches!(outcome, Err(StreamError::Cancelled)));
    assert!(results.try_recv().is_err());
    assert!(entries(&dir).is_empty());
}

#[test]
fn cancellation_immediately_before_finalization_deletes_the_partial_file() {
    let dir = temp_dir("before-finalize");
    let cancel = CancellationToken::new();
    let mut partial = begin(&dir, "t", 0, 4).unwrap();
    if let Some(f) = partial.file.as_mut() {
        f.write_all(b"data").unwrap();
    }
    partial.ctx.update(b"data");
    partial.written = 4;
    cancel.cancel();
    let outcome = finish(partial, &digest_of(b"data"), &dir, "a.txt", &cancel);
    assert!(matches!(outcome, Err(StreamError::Cancelled)));
    assert!(entries(&dir).is_empty());
}

#[test]
fn files_committed_before_cancellation_are_kept_and_reported() {
    let dir = temp_dir("committed");
    let cancel = CancellationToken::new();
    let mut w = start(&dir, vec![target("a.txt", 5), target("b.txt", 5)], &cancel);
    file(&w.data, 0, b"first");
    // Wait until file 0 is committed, then cancel before file 1 is processed.
    let first = w.results.blocking_recv().unwrap().unwrap();
    cancel.cancel();
    file(&w.data, 1, b"later");
    drop(w.data);
    assert!(matches!(
        w.handle.join().unwrap(),
        Err(StreamError::Cancelled)
    ));
    assert_eq!(first, dir.join("a.txt"));
    assert_eq!(std::fs::read(&first).unwrap(), b"first");
    assert_eq!(entries(&dir), vec!["a.txt".to_owned()]);
}

#[tokio::test]
async fn cancelled_sender_releases_a_starved_buffer_pool() {
    let dir = temp_dir("sender_backpressure");
    let path = dir.join("input");
    let size = (CHUNK * (BUFFERS + 2)) as u64;
    File::create(&path).unwrap().set_len(size).unwrap();
    let (mut sender, mut receiver) = tokio::io::duplex(1);
    let cancel = CancellationToken::new();
    let progress = Progress::default();
    let sources = Arc::from([Source {
        path: path.clone(),
        size,
        modified: None,
    }]);
    let test = async {
        let (outcome, ()) = tokio::join!(send(&mut sender, sources, &progress, &cancel), async {
            receiver.read_u8().await.unwrap();
            // Keep TLS backpressured until the disk worker has exhausted all buffers.
            tokio::time::sleep(Duration::from_millis(250)).await;
            cancel.cancel();
        });
        assert!(matches!(outcome, Err(StreamError::Cancelled)));
    };
    tokio::time::timeout(Duration::from_secs(5), test)
        .await
        .unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
