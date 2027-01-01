//! Opt-in API 37 device check. Only use with an empty side-by-side test app,
//! one synthetic picker grant and the SDK's adb executable in OPENLINK_TEST_ADB.
//! For hardware set OPENLINK_TEST_TRANSPORT to the ADB transport ID and
//! OPENLINK_TEST_HOST to this PC's private Wi-Fi IPv4 address.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
use base64::Engine as _;
use openlink_core::{
    engine::{Engine, EngineConfig, ListenerStatus, PairingSnapshot, explorer::Request},
    files::stream::{Progress, Source},
    identity::Identity,
    pairing::QrPayload,
    protocol::Key16,
};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::timeout;

fn digest(file: &std::path::Path) -> Vec<u8> {
    let mut sha = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let mut input = fs::File::open(file).unwrap();
    let mut buf = vec![0; 65536];
    loop {
        let n = input.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
    }
    sha.finish().as_ref().to_vec()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated debug app and explicit OpenLinkSynthetic SAF grant"]
async fn real_android_documents() {
    let adb = std::env::var("OPENLINK_TEST_ADB").unwrap();
    let transport = std::env::var("OPENLINK_TEST_TRANSPORT").ok();
    let (selector, target, bind, advertised) = match transport.as_deref() {
        Some(id) => {
            assert!(id.parse::<u64>().unwrap() > 0);
            let host: std::net::Ipv4Addr = std::env::var("OPENLINK_TEST_HOST")
                .unwrap()
                .parse()
                .unwrap();
            assert!(host.is_private());
            ("-t", id, host, host)
        }
        None => (
            "-s",
            "emulator-5554",
            std::net::Ipv4Addr::LOCALHOST,
            [10, 0, 2, 2].into(),
        ),
    };
    let scratch = std::env::temp_dir().join(Key16::random().unwrap().to_wire());
    fs::create_dir(&scratch).unwrap();
    let mut cfg = EngineConfig::new("Explorer test".into(), "0.4.0".into(), scratch.clone());
    cfg.listen = (bind, 0).into();
    cfg.advertise = false;
    let engine = Engine::start(cfg, Identity::generate().unwrap())
        .await
        .unwrap();
    let mut state = engine.subscribe();
    let wait = Duration::from_secs(70);
    let port = timeout(wait, async {
        loop {
            if let ListenerStatus::Listening { port, .. } = state.borrow_and_update().listener {
                break port;
            }
            state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    engine.open_pairing().unwrap();
    let PairingSnapshot::Open { qr_payload, .. } = state.borrow().pairing.clone() else {
        panic!("no pairing window")
    };
    let mut payload = QrPayload::parse(&qr_payload).unwrap();
    payload.addresses = vec![(advertised, port).into()];
    let encoded = base64::engine::general_purpose::STANDARD.encode(payload.encode().as_bytes());
    let revoke = std::env::var_os("OPENLINK_TEST_REVOKE").is_some();
    let marker = if revoke {
        Key16::random().unwrap().to_wire()
    } else {
        "off".into()
    };
    let signal = |suffix: &str| {
        let status = Command::new(&adb)
            .args([
                selector,
                target,
                "shell",
                "run-as",
                "io.github.hellcatxyz.openlink.webcamtest",
                "touch",
                &format!("cache/explorer-{marker}-{suffix}"),
            ])
            .status()
            .unwrap();
        assert!(status.success());
    };
    let mut child = Command::new(&adb)
        .args([
            selector,
            target,
            "shell",
            "am",
            "instrument",
            "-w",
            "-r",
            "-e",
            "class",
            "io.github.hellcatxyz.openlink.SharedFoldersTest#interop",
            "-e",
            "explorerRevoke",
            &marker,
            "-e",
            "explorerQr",
            &encoded,
            "io.github.hellcatxyz.openlink.webcamtest.test/androidx.test.runner.AndroidJUnitRunner",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let reader = std::thread::spawn(move || {
        let mut tx = Some(tx);
        let mut passed = false;
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Some((_, code)) = line.split_once("comparison=")
                && let Some(tx) = tx.take()
            {
                let _ = tx.send(code.trim().to_owned());
            }
            if line.contains("OK (1 test)") {
                passed = true;
            }
        }
        passed
    });
    let sas = timeout(wait, rx)
        .await
        .expect("comparison timeout")
        .expect("no comparison");
    let decision = timeout(wait, async {
        loop {
            if let PairingSnapshot::AwaitingDecision {
                sas: expected,
                request_id,
                ..
            } = &state.borrow_and_update().pairing
            {
                assert!(expected == &sas);
                break *request_id;
            }
            state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    engine.decide_pairing(decision, true).unwrap();
    let mut features = engine.subscribe_features();
    let id = timeout(wait, async {
        loop {
            if let Some(device) = features
                .borrow_and_update()
                .devices
                .iter()
                .find(|d| d.connected && d.support.explorer && d.peer.is_some())
            {
                break device.id.clone();
            }
            features.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let result = std::panic::AssertUnwindSafe(async {
        let lease = engine.open_explorer(&id).unwrap();
        let roots = lease.page(Request::Roots).await.unwrap();
        let root = &roots
            .items
            .iter()
            .find(|e| e.name == "OpenLinkSynthetic")
            .unwrap()
            .id;
        let run = Key16::random().unwrap().to_wire();
        let folder = lease
            .page(Request::Mkdir {
                id: root,
                name: &run,
                keep: false,
            })
            .await
            .unwrap();
        let folder = &folder.items[0].id;
        for i in 0..30 {
            assert!(
                lease
                    .page(Request::List {
                        id: folder,
                        offset: 0
                    })
                    .await
                    .unwrap()
                    .items
                    .is_empty()
            );
            if i == 0 {
                println!("connected, browsing");
            }
        }
        if revoke || std::env::var_os("OPENLINK_TEST_CATALOG").is_some() {
            let page = lease
                .page(Request::List {
                    id: root,
                    offset: 0,
                })
                .await
                .unwrap();
            let batch = page.items.iter().find(|e| e.name == "Catalog").unwrap();
            for cycle in 1..=3 {
                let start = Instant::now();
                let mut offset = 0;
                let mut seen = std::collections::HashSet::new();
                loop {
                    let part = lease
                        .page(Request::List {
                            id: &batch.id,
                            offset,
                        })
                        .await
                        .unwrap();
                    for e in part.items {
                        assert!(seen.insert(e.id));
                    }
                    let Some(next) = part.next else {
                        break;
                    };
                    offset = next;
                }
                assert_eq!(seen.len(), 1200);
                println!("1200 entries, cycle {cycle}, {:?}", start.elapsed());
            }
            let mut previews = 0;
            for file in &page.items {
                if file.name == "preview.pdf" || file.name == "preview.png" {
                    let request = if file.name.ends_with(".pdf") {
                        Request::Pdf { id: &file.id }
                    } else {
                        Request::Thumbnail { id: &file.id }
                    };
                    let jpeg = lease.preview(request).await.unwrap();
                    assert!(jpeg.starts_with(&[255, 216]));
                    previews += 1;
                    println!("Raster preview {} bytes", jpeg.len());
                }
            }
            assert_eq!(previews, 2);
            let path = scratch.join("cancel");
            let size = 64 * 1024 * 1024;
            let mut source = fs::File::create(&path).unwrap();
            for i in 0..1024_u32 {
                let mut bytes = vec![0x3c; 65536];
                bytes[..4].copy_from_slice(&i.to_be_bytes());
                source.write_all(&bytes).unwrap();
            }
            drop(source);
            let progress = Arc::new(Progress::default());
            let send = lease.upload(
                folder,
                "cancel.bin",
                false,
                Source {
                    path: path.clone(),
                    size,
                    modified: fs::metadata(&path).unwrap().modified().ok(),
                },
                progress.clone(),
            );
            let (result, ()) = tokio::join!(send, async {
                timeout(wait, async {
                    while progress.bytes.load(std::sync::atomic::Ordering::Relaxed)
                        < 8 * 1024 * 1024
                    {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                })
                .await
                .unwrap();
                if revoke {
                    println!("Revoking after 8 MiB");
                    signal("deny");
                } else {
                    println!("Cancelling after 8 MiB");
                    lease.close();
                }
            });
            assert!(result.is_err());
            if revoke {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let denied = engine.open_explorer(&id).unwrap();
                assert!(denied.page(Request::Roots).await.unwrap().items.is_empty());
                assert!(denied.page(Request::Stat { id: folder }).await.is_err());
                // The data socket can close before the control link delivers
                // ExplorerReset. Opening early would invalidate the new lease.
                let epoch = features
                    .borrow()
                    .devices
                    .iter()
                    .find(|d| d.id == id)
                    .unwrap()
                    .explorer_epoch;
                signal("restore");
                timeout(wait, async {
                    features
                        .wait_for(|snapshot| {
                            snapshot
                                .devices
                                .iter()
                                .any(|d| d.id == id && d.connected && d.explorer_epoch != epoch)
                        })
                        .await
                        .unwrap();
                    while !denied.closed() {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                })
                .await
                .unwrap();
                println!("Access denied until explicit restoration");
            } else {
                tokio::time::sleep(Duration::from_secs(4)).await;
            }
            let again = engine.open_explorer(&id).unwrap();
            let roots = again.page(Request::Roots).await.unwrap();
            let root = &roots
                .items
                .iter()
                .find(|e| e.name == "OpenLinkSynthetic")
                .unwrap()
                .id;
            let page = again
                .page(Request::List {
                    id: root,
                    offset: 0,
                })
                .await
                .unwrap();
            let current = page.items.iter().find(|e| e.name == run).unwrap();
            assert!(
                again
                    .page(Request::List {
                        id: &current.id,
                        offset: 0
                    })
                    .await
                    .unwrap()
                    .items
                    .is_empty()
            );
            let resumed = Arc::new(Progress::default());
            again
                .upload(
                    &current.id,
                    "cancel.bin",
                    false,
                    Source {
                        path: path.clone(),
                        size,
                        modified: fs::metadata(&path).unwrap().modified().ok(),
                    },
                    resumed.clone(),
                )
                .await
                .unwrap();
            let upload_offset = resumed.reused.load(std::sync::atomic::Ordering::Relaxed);
            if revoke {
                assert_eq!(upload_offset, 0);
            } else {
                assert!(upload_offset > 0 && upload_offset < size);
            }
            println!("Retried upload at byte {upload_offset}");
            let entries = again
                .page(Request::List {
                    id: &current.id,
                    offset: 0,
                })
                .await
                .unwrap();
            assert_eq!(entries.items.len(), 1);
            let down = Arc::new(Progress::default());
            let receive = again.download(&entries.items[0], scratch.clone(), down.clone());
            let (outcome, ()) = tokio::join!(receive, async {
                timeout(wait, async {
                    while down.bytes.load(std::sync::atomic::Ordering::Relaxed) < 4 * 1024 * 1024 {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await
                .unwrap();
                again.close();
            });
            assert!(outcome.is_err());
            assert!(!scratch.join("cancel.bin").exists());
            tokio::time::sleep(Duration::from_secs(1)).await;
            let third = engine.open_explorer(&id).unwrap();
            let roots = third.page(Request::Roots).await.unwrap();
            let entries = third
                .page(Request::List {
                    id: &roots.items[0].id,
                    offset: 0,
                })
                .await
                .unwrap();
            let new_id = &entries.items.iter().find(|f| f.name == run).unwrap().id;
            let docs = third
                .page(Request::List {
                    id: new_id,
                    offset: 0,
                })
                .await
                .unwrap();
            let finished = Arc::new(Progress::default());
            third
                .download(&docs.items[0], scratch.clone(), finished.clone())
                .await
                .unwrap();
            let download_offset = finished.reused.load(std::sync::atomic::Ordering::Relaxed);
            assert!(download_offset > 0 && download_offset < size);
            assert_eq!(digest(&path), digest(&scratch.join("cancel.bin")));
            println!("Retried download at byte {download_offset}, SHA-256 equal");
            fs::remove_file(scratch.join("cancel.bin")).unwrap();
            fs::remove_file(path).unwrap();
            third.page(Request::Delete { id: new_id }).await.unwrap();
            println!("Reconnected, no partials");
            return;
        }
        for size in [1024_u64, 64 * 1024 * 1024] {
            let name = format!("sample-{size}.bin");
            let path = scratch.join("source");
            let mut file = fs::File::create(&path).unwrap();
            let mut block = vec![0; 65536];
            for i in 0..size.div_ceil(65536) {
                block[..8].copy_from_slice(&i.to_be_bytes());
                file.write_all(&block[..size.min(65536) as usize]).unwrap();
            }
            drop(file);
            let start = Instant::now();
            lease
                .upload(
                    folder,
                    &name,
                    false,
                    Source {
                        path: path.clone(),
                        size,
                        modified: None,
                    },
                    Arc::new(Progress::default()),
                )
                .await
                .unwrap();
            let upload = start.elapsed();
            let page = lease
                .page(Request::List {
                    id: folder,
                    offset: 0,
                })
                .await
                .unwrap();
            let entry = &page.items[0];
            assert_eq!(entry.size, Some(size));
            let start = Instant::now();
            lease
                .download(entry, scratch.clone(), Arc::new(Progress::default()))
                .await
                .unwrap();
            let download = start.elapsed();
            let received = scratch.join(&name);
            assert_eq!(digest(&received), digest(&path));
            println!("{size} bytes, upload {upload:?}, download {download:?}, SHA-256 equal");
            fs::remove_file(received).unwrap();
            fs::remove_file(path).unwrap();
            lease.page(Request::Delete { id: &entry.id }).await.unwrap();
        }
        lease.page(Request::Delete { id: folder }).await.unwrap();
    });
    use futures_util::FutureExt;
    let outcome = result.catch_unwind().await;
    engine.forget(&id).await.unwrap();
    engine.shutdown().await;
    let status = child.wait().unwrap();
    let passed = reader.join().unwrap();
    let _ = fs::remove_file(scratch.join("trusted-devices.json"));
    let _ = fs::remove_dir(scratch.join("explorer-parts"));
    let _ = fs::remove_dir(&scratch);
    if let Err(err) = outcome {
        std::panic::resume_unwind(err);
    }
    assert!(status.success() && passed, "Android instrumentation failed");
}
