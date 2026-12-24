//! The binary file stream (specification §11.7.3) over in-memory pipes: integrity, truncation,
//! cancellation, collisions, source changes, back-pressure. All data is synthetic.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use openlink_core::files::stream::{self, Progress, Source, StreamError, Target};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("openlink-fs-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

fn source(dir: &Path, name: &str, bytes: &[u8]) -> Source {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    let meta = std::fs::metadata(&path).unwrap();
    Source {
        path,
        size: meta.len(),
        modified: meta.modified().ok(),
    }
}

fn sha256(bytes: &[u8]) -> Vec<u8> {
    aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, bytes)
        .as_ref()
        .to_vec()
}

/// Leftover partial files in `dir`.
fn partials(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".part"))
        .collect()
}

async fn transfer(
    sources: Vec<Source>,
    targets: Vec<Target>,
    dest: &Path,
    pipe: usize,
) -> (
    Result<(), StreamError>,
    Result<(), StreamError>,
    Vec<PathBuf>,
) {
    let (mut a, mut b) = tokio::io::duplex(pipe);
    let cancel = CancellationToken::new();
    let send_progress = Progress::default();
    let recv_progress = Progress::default();
    let (cancel_a, progress_a) = (&cancel, &send_progress);
    let (cancel_b, progress_b) = (&cancel, &recv_progress);
    let dest = dest.to_path_buf();
    // Each side closes its end when it finishes, as the engine does.
    let (sent, (received, done)) = tokio::join!(
        async move {
            let r = stream::send(&mut a, sources.into(), progress_a, cancel_a).await;
            drop(a);
            r
        },
        async move {
            let mut done = Vec::new();
            let r = stream::receive(
                &mut b,
                dest,
                "t".into(),
                targets.into(),
                progress_b,
                cancel_b,
                &mut done,
            )
            .await;
            drop(b);
            (r, done)
        },
    );
    (sent, received, done)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multiple_files_with_empty_and_unicode_names_arrive_identical() {
    let src = temp_dir("multi-src");
    let dest = temp_dir("multi-dest");
    let files = [
        ("Grüße 日本語 🎉.bin", pattern(3 * 1024 * 1024 + 17, 1)),
        ("empty.txt", Vec::new()),
        ("small.dat", pattern(5, 2)),
    ];
    let sources: Vec<Source> = files.iter().map(|(n, b)| source(&src, n, b)).collect();
    let targets: Vec<Target> = files
        .iter()
        .map(|(n, b)| Target {
            name: (*n).to_owned(),
            size: b.len() as u64,
        })
        .collect();
    let (sent, received, done) = transfer(sources, targets, &dest, 256 * 1024).await;
    sent.unwrap();
    received.unwrap();
    assert_eq!(done.len(), 3);
    for ((name, bytes), path) in files.iter().zip(&done) {
        assert_eq!(path.file_name().unwrap().to_string_lossy(), *name);
        assert_eq!(sha256(&std::fs::read(path).unwrap()), sha256(bytes));
    }
    assert!(partials(&dest).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn large_file_streams_through_a_small_pipe_with_bounded_buffers() {
    // 64 MiB through a 64 KiB pipe: the sender is back-pressured by the slow side and memory
    // stays at the fixed buffer set (4 x 1 MiB per side) instead of growing with the file.
    let src = temp_dir("large-src");
    let dest = temp_dir("large-dest");
    let bytes = pattern(64 * 1024 * 1024, 7);
    let s = source(&src, "large.bin", &bytes);
    let t = Target {
        name: "large.bin".into(),
        size: s.size,
    };
    let (sent, received, done) = transfer(vec![s], vec![t], &dest, 64 * 1024).await;
    sent.unwrap();
    received.unwrap();
    assert_eq!(sha256(&std::fs::read(&done[0]).unwrap()), sha256(&bytes));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn collisions_never_overwrite_existing_files() {
    let src = temp_dir("collide-src");
    let dest = temp_dir("collide-dest");
    std::fs::write(dest.join("a.txt"), b"original").unwrap();
    let sources = vec![
        source(&src, "a1.txt", b"first"),
        source(&src, "a2.txt", b"second"),
    ];
    let targets = vec![
        Target {
            name: "a.txt".into(),
            size: 5,
        },
        Target {
            name: "a.txt".into(),
            size: 6,
        },
    ];
    let (sent, received, done) = transfer(sources, targets, &dest, 64 * 1024).await;
    sent.unwrap();
    received.unwrap();
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"original");
    assert_eq!(done[0], dest.join("a (1).txt"));
    assert_eq!(done[1], dest.join("a (2).txt"));
    assert_eq!(std::fs::read(&done[1]).unwrap(), b"second");
    // Received files carry Mark of the Web (NTFS temp directories keep alternate streams).
    #[cfg(windows)]
    {
        let mut zone = done[1].clone().into_os_string();
        zone.push(":Zone.Identifier");
        assert!(std::fs::read_to_string(&zone).unwrap().contains("ZoneId=3"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sha256_mismatch_is_rejected_and_nothing_is_kept() {
    let dest = temp_dir("mismatch");
    let (mut a, mut b) = tokio::io::duplex(64 * 1024);
    let cancel = CancellationToken::new();
    let progress = Progress::default();
    let sender = async {
        a.write_all(&pattern(1000, 3)).await.unwrap();
        a.write_all(&[0u8; 32]).await.unwrap();
        let mut ack = [0u8; 1];
        a.read(&mut ack).await
    };
    let targets: Arc<[Target]> = vec![Target {
        name: "x.bin".into(),
        size: 1000,
    }]
    .into();
    let receiver = async {
        let mut done = Vec::new();
        let r = stream::receive(
            &mut b,
            dest.clone(),
            "t".into(),
            targets,
            &progress,
            &cancel,
            &mut done,
        )
        .await;
        // The engine closes the connection after a failure.
        drop(b);
        (r, done)
    };
    let (ack, (received, done)) = tokio::join!(sender, receiver);
    assert!(matches!(received, Err(StreamError::Integrity(0))));
    // The sender never sees a confirmation byte.
    assert!(!matches!(ack, Ok(1)));
    assert!(done.is_empty());
    assert!(partials(&dest).is_empty());
    assert!(!dest.join("x.bin").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn truncated_and_interrupted_streams_fail_and_clean_up() {
    let dest = temp_dir("truncated");
    let (mut a, mut b) = tokio::io::duplex(64 * 1024);
    let cancel = CancellationToken::new();
    let progress = Progress::default();
    let mut done = Vec::new();
    let sender = async move {
        a.write_all(&pattern(4096, 3)).await.unwrap();
        // Connection drops mid-file.
        drop(a);
    };
    let targets: Arc<[Target]> = vec![Target {
        name: "x.bin".into(),
        size: 10_000,
    }]
    .into();
    let (_, received) = tokio::join!(
        sender,
        stream::receive(
            &mut b,
            dest.clone(),
            "t".into(),
            targets,
            &progress,
            &cancel,
            &mut done
        )
    );
    assert!(matches!(received, Err(StreamError::Truncated)));
    assert!(partials(&dest).is_empty());
    assert!(std::fs::read_dir(&dest).unwrap().next().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sender_without_confirmation_reports_failure() {
    let src = temp_dir("noack");
    let s = source(&src, "a.bin", &pattern(10, 1));
    let (mut a, mut b) = tokio::io::duplex(64 * 1024);
    let cancel = CancellationToken::new();
    let progress = Progress::default();
    let receiver = async move {
        let mut buf = vec![0u8; 42];
        b.read_exact(&mut buf).await.unwrap();
        // Close without the confirmation byte.
        drop(b);
    };
    let (sent, ()) = tokio::join!(
        stream::send(&mut a, vec![s].into(), &progress, &cancel),
        receiver
    );
    assert!(matches!(sent, Err(StreamError::NotConfirmed)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_stops_both_sides_and_deletes_the_partial_file() {
    let src = temp_dir("cancel-src");
    let dest = temp_dir("cancel-dest");
    let bytes = pattern(32 * 1024 * 1024, 9);
    let s = source(&src, "big.bin", &bytes);
    let (mut a, mut b) = tokio::io::duplex(16 * 1024);
    let cancel = CancellationToken::new();
    let send_progress = Progress::default();
    let recv_progress = Progress::default();
    let mut done = Vec::new();
    let targets: Arc<[Target]> = vec![Target {
        name: "big.bin".into(),
        size: s.size,
    }]
    .into();
    let canceller = async {
        while recv_progress
            .bytes
            .load(std::sync::atomic::Ordering::Relaxed)
            < 1024 * 1024
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        cancel.cancel();
    };
    let (sent, received, ()) = tokio::join!(
        stream::send(&mut a, vec![s].into(), &send_progress, &cancel),
        stream::receive(
            &mut b,
            dest.clone(),
            "t".into(),
            targets,
            &recv_progress,
            &cancel,
            &mut done
        ),
        canceller,
    );
    assert!(matches!(sent, Err(StreamError::Cancelled)));
    assert!(matches!(received, Err(StreamError::Cancelled)));
    assert!(partials(&dest).is_empty());
    assert!(!dest.join("big.bin").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn modified_source_is_detected() {
    let src = temp_dir("changed-src");
    let dest = temp_dir("changed-dest");
    let s = source(&src, "a.bin", &pattern(1000, 1));
    // The file changes after it was offered.
    std::fs::write(&s.path, pattern(2000, 2)).unwrap();
    let t = Target {
        name: "a.bin".into(),
        size: 1000,
    };
    let (sent, received, _) = transfer(vec![s], vec![t], &dest, 64 * 1024).await;
    assert!(matches!(sent, Err(StreamError::SourceChanged(0))));
    assert!(received.is_err());
    assert!(partials(&dest).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shared_stream_fixture_is_received_and_confirmed() {
    use openlink_core::protocol::Key16;
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../protocol/fixtures/v1/files/stream_three_files.json");
    let fixture: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let hex = |s: &str| -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    };
    let t = Key16::from_wire(fixture["transfer"].as_str().unwrap()).unwrap();
    let k = Key16::from_wire(fixture["token"].as_str().unwrap()).unwrap();
    assert_eq!(
        stream::header(&t, &k).to_vec(),
        hex(fixture["header_hex"].as_str().unwrap())
    );
    let files: Vec<Vec<u8>> = fixture["files_hex"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| hex(v.as_str().unwrap()))
        .collect();
    let targets: Arc<[Target]> = files
        .iter()
        .enumerate()
        .map(|(i, f)| Target {
            name: format!("f{i}"),
            size: f.len() as u64,
        })
        .collect();
    let dest = temp_dir("fixture");
    let (mut a, mut b) = tokio::io::duplex(64 * 1024);
    a.write_all(&hex(fixture["stream_hex"].as_str().unwrap()))
        .await
        .unwrap();
    let mut done = Vec::new();
    stream::receive(
        &mut b,
        dest,
        "t".into(),
        targets,
        &Progress::default(),
        &CancellationToken::new(),
        &mut done,
    )
    .await
    .unwrap();
    let mut ack = [9u8; 1];
    a.read_exact(&mut ack).await.unwrap();
    assert_eq!(ack.to_vec(), hex(fixture["ack_hex"].as_str().unwrap()));
    for (path, expected) in done.iter().zip(&files) {
        assert_eq!(&std::fs::read(path).unwrap(), expected);
    }
}

#[test]
fn header_round_trip_and_bad_magic() {
    use openlink_core::protocol::Key16;
    let t = Key16([1; 16]);
    let k = Key16([2; 16]);
    let h = stream::header(&t, &k);
    assert_eq!(&h[..4], b"OLF1");
    assert_eq!(stream::parse_header(&h), Some((t, k)));
    let mut bad = h;
    bad[0] = b'X';
    assert_eq!(stream::parse_header(&bad), None);
}

#[test]
fn finalize_skips_names_held_by_files_and_directories() {
    let dir = temp_dir("finalize-collide");
    std::fs::write(dir.join("a.txt"), b"original").unwrap();
    std::fs::create_dir(dir.join("a (1).txt")).unwrap();
    let temp = dir.join(".openlink-t-0.part");
    std::fs::write(&temp, b"new").unwrap();
    let path = stream::finalize(&dir, "a.txt", &temp).unwrap();
    assert_eq!(path, dir.join("a (2).txt"));
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"original");
    assert!(dir.join("a (1).txt").is_dir());
    assert!(!temp.exists());
}

#[test]
fn concurrent_finalization_never_overwrites() {
    // Many workers finalize the same name at once; each must get its own file and the
    // pre-existing file must survive. A check-then-rename would lose files here.
    const N: usize = 16;
    let dir = temp_dir("finalize-race");
    std::fs::write(dir.join("same.bin"), b"original").unwrap();
    let barrier = Arc::new(std::sync::Barrier::new(N));
    let handles: Vec<_> = (0..N)
        .map(|i| {
            let (dir, barrier) = (dir.clone(), Arc::clone(&barrier));
            std::thread::spawn(move || {
                let temp = dir.join(format!(".openlink-r{i}-0.part"));
                std::fs::write(&temp, format!("writer {i}")).unwrap();
                barrier.wait();
                stream::finalize(&dir, "same.bin", &temp).unwrap()
            })
        })
        .collect();
    let mut paths: Vec<PathBuf> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), N);
    assert_eq!(std::fs::read(dir.join("same.bin")).unwrap(), b"original");
    let mut contents: Vec<String> = paths
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect();
    contents.sort();
    let mut expected: Vec<String> = (0..N).map(|i| format!("writer {i}")).collect();
    expected.sort();
    assert_eq!(contents, expected);
    assert!(partials(&dir).is_empty());
}
