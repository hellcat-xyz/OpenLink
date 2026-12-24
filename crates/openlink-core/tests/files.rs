//! File transfer through the real engine over TLS on loopback (specification §11.7): approval,
//! both directions, integrity, single-use tokens, unauthorized connections, revocation during a
//! transfer and control-session responsiveness while bytes flow. The phone is simulated with
//! the crate's own TLS client and stream functions. All data is synthetic.
//!
//! `loopback_throughput` is a benchmark (`--ignored`): `cargo test --release -p openlink-core
//! --test files -- --ignored --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use openlink_core::engine::{
    ConnectionStatus, Engine, EngineConfig, FeaturesSnapshot, FilesSnapshot, ListenerStatus,
    PairingSnapshot, Snapshot, TransferStatus, TransferView,
};
use openlink_core::features::DevicePermissions;
use openlink_core::files::stream::{self, Progress, Source, Target};
use openlink_core::identity::Identity;
use openlink_core::pairing::QrPayload;
use openlink_core::pairing::client::pair;
use openlink_core::protocol::{
    AppVersion, CAP_CLIPBOARD, CAP_FEATURES, CAP_FILES, Capabilities, Capability, ClipOrigin,
    ClipText, ClipboardText, DeviceKind, DeviceName, FeatureState, FileCancelReason, FileOffer,
    FileRejectReason, Hello, Key16, Message, OfferedFile, OpaqueId, Platform, WireFileName,
};
use openlink_core::session::{
    self, Role, SessionCommand, SessionConfig, SessionEvent, SessionHandle, SessionState,
};
use openlink_core::transport::tls::{
    ALPN_FILE, ALPN_TRUSTED, ClientStream, client_config, connect,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

type R<T = ()> = Result<T, Box<dyn std::error::Error>>;

const WAIT: Duration = Duration::from_secs(20);
const CAPS: &[&str] = &[CAP_FEATURES, CAP_CLIPBOARD, CAP_FILES];

struct Pc {
    engine: Engine,
    snapshot: watch::Receiver<Snapshot>,
    features: watch::Receiver<FeaturesSnapshot>,
    files: watch::Receiver<FilesSnapshot>,
    addr: SocketAddr,
    downloads: PathBuf,
}

fn temp(name: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("openlink-files-{}-{name}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

async fn start_pc() -> R<Pc> {
    let mut config = EngineConfig::new("Test PC".into(), "0.1.0".into(), temp("data"));
    config.listen = "127.0.0.1:0".parse()?;
    config.advertise = false;
    let engine = Engine::start(config, Identity::generate()?).await?;
    let mut snapshot = engine.subscribe();
    let port = wait(&mut snapshot, |s| match s.listener {
        ListenerStatus::Listening { port, .. } => Some(port),
        _ => None,
    })
    .await?;
    let downloads = temp("downloads");
    engine.set_download_dir(downloads.clone());
    Ok(Pc {
        features: engine.subscribe_features(),
        files: engine.subscribe_files(),
        engine,
        snapshot,
        addr: SocketAddr::from(([127, 0, 0, 1], port)),
        downloads,
    })
}

async fn wait<S: Clone + std::fmt::Debug, T>(
    rx: &mut watch::Receiver<S>,
    mut check: impl FnMut(&S) -> Option<T>,
) -> R<T> {
    let result = tokio::time::timeout(WAIT, async {
        loop {
            if let Some(v) = check(&rx.borrow_and_update()) {
                return Some(v);
            }
            if rx.changed().await.is_err() {
                return None;
            }
        }
    })
    .await;
    match result {
        Ok(Some(v)) => Ok(v),
        _ => Err("condition not reached".into()),
    }
}

async fn transfer_where(
    pc: &mut Pc,
    id: &str,
    check: impl Fn(&TransferView) -> bool,
) -> R<TransferView> {
    let id = id.to_owned();
    wait(&mut pc.files, |s| {
        s.transfers.iter().find(|t| t.id == id && check(t)).cloned()
    })
    .await
}

fn hello(caps: &[&str]) -> R<Hello> {
    Ok(Hello {
        app_version: AppVersion::new("0.1.0")?,
        device_name: DeviceName::new("Phone")?,
        device_kind: DeviceKind::Phone,
        platform: Platform::new("android")?,
        capabilities: Capabilities::new(
            caps.iter()
                .map(|c| Capability::new(*c))
                .collect::<Result<_, _>>()?,
        )?,
    })
}

async fn pair_phone(pc: &mut Pc, phone: &Identity) -> R {
    pc.engine.open_pairing()?;
    let qr = wait(&mut pc.snapshot, |s| match &s.pairing {
        PairingSnapshot::Open { qr_payload, .. } => Some(qr_payload.clone()),
        _ => None,
    })
    .await?;
    let mut payload = QrPayload::parse(&qr)?;
    payload.addresses = vec![pc.addr];
    let client = pair(&payload, phone, hello(&[])?, |_| {});
    let decide = async {
        let id = wait(&mut pc.snapshot, |s| match &s.pairing {
            PairingSnapshot::AwaitingDecision { request_id, .. } => Some(*request_id),
            _ => None,
        })
        .await?;
        pc.engine.decide_pairing(id, true)?;
        R::Ok(())
    };
    let (paired, decided) = tokio::join!(client, decide);
    decided?;
    paired?;
    Ok(())
}

async fn send(handle: &SessionHandle, message: Message) -> R {
    handle.commands.send(SessionCommand::Send(message)).await?;
    Ok(())
}

async fn recv<T>(handle: &mut SessionHandle, mut pick: impl FnMut(&Message) -> Option<T>) -> R<T> {
    tokio::time::timeout(WAIT, async {
        loop {
            match handle.events.recv().await {
                Some(SessionEvent::Received(m)) => {
                    if let Some(v) = pick(&m) {
                        return Ok(v);
                    }
                }
                Some(_) => {}
                None => return Err("session ended".into()),
            }
        }
    })
    .await?
}

fn phone_state(files: bool) -> Message {
    Message::FeatureState(FeatureState {
        clipboard_send: true,
        clipboard_receive: true,
        files_send: files,
        files_receive: files,
        ..FeatureState::default()
    })
}

fn pc_permissions(files: bool) -> DevicePermissions {
    DevicePermissions {
        clipboard_receive: true,
        clipboard_send: true,
        files_receive: files,
        files_send: files,
        ..DevicePermissions::default()
    }
}

/// A paired, connected phone with file permissions on both sides (`files`).
async fn setup(files: bool) -> R<(Pc, Identity, SessionHandle)> {
    let mut pc = start_pc().await?;
    let phone = Identity::generate()?;
    pair_phone(&mut pc, &phone).await?;
    let id = phone.fingerprint().device_id();
    pc.engine
        .set_permissions(&id, pc_permissions(files))
        .await?;
    let config = client_config(&phone, pc.engine.fingerprint(), ALPN_TRUSTED)?;
    let tls = connect(pc.addr, config).await?;
    let (mut handle, _task) = session::spawn(tls, SessionConfig::new(Role::Client, hello(CAPS)?));
    tokio::time::timeout(WAIT, async {
        while !matches!(
            *handle.state.borrow_and_update(),
            SessionState::Established { .. }
        ) {
            if handle.state.changed().await.is_err() {
                return;
            }
        }
    })
    .await?;
    wait(&mut pc.snapshot, |s| {
        s.devices
            .iter()
            .find(|d| d.id == id)
            .filter(|d| matches!(d.connection, ConnectionStatus::Connected { .. }))
            .map(|_| ())
    })
    .await?;
    send(&handle, phone_state(files)).await?;
    wait(&mut pc.features, |s| {
        s.devices
            .iter()
            .find(|d| d.id == id)
            .filter(|d| d.effective.clipboard_from_peer && d.effective.files_from_peer == files)
            .map(|_| ())
    })
    .await?;
    Ok((pc, phone, handle))
}

async fn data_connection(
    pc: &Pc,
    phone: &Identity,
    transfer: Key16,
    token: Key16,
) -> R<ClientStream> {
    let config = client_config(phone, pc.engine.fingerprint(), ALPN_FILE)?;
    let mut s = connect(pc.addr, config).await?;
    s.write_all(&stream::header(&transfer, &token)).await?;
    s.flush().await?;
    Ok(s)
}

/// Whether the PC closes the connection without sending anything.
async fn closed_by_pc(s: &mut ClientStream) -> bool {
    let mut buf = [0u8; 1];
    matches!(
        tokio::time::timeout(WAIT, s.read(&mut buf)).await,
        Ok(Ok(0) | Err(_))
    )
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(131).wrapping_add(seed))
        .collect()
}

fn write_source(dir: &Path, name: &str, bytes: &[u8]) -> Source {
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

fn offer(transfer: Key16, files: &[(&str, u64)]) -> Message {
    Message::FileOffer(Box::new(FileOffer {
        transfer,
        files: files
            .iter()
            .map(|(name, size)| OfferedFile {
                name: WireFileName::new(*name).unwrap(),
                size: *size,
            })
            .collect(),
        token: None,
    }))
}

fn partials(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
        .count()
}

/// Phone to PC: offer, approval, verified stream; then the same header again is refused.
async fn phone_to_pc(
    pc: &mut Pc,
    phone: &Identity,
    handle: &mut SessionHandle,
    files: &[(&str, Vec<u8>)],
) -> R<(TransferView, f64)> {
    let src = temp("phone-src");
    let key = Key16(rand_bytes());
    let sizes: Vec<(&str, u64)> = files.iter().map(|(n, b)| (*n, b.len() as u64)).collect();
    let sources: Vec<Source> = files
        .iter()
        .enumerate()
        .map(|(i, (_, b))| write_source(&src, &format!("{i}.bin"), b))
        .collect();
    send(handle, offer(key, &sizes)).await?;
    let id = key.to_wire();
    transfer_where(pc, &id, |t| t.status == TransferStatus::AwaitingDecision).await?;
    pc.engine.respond_file_offer(&id, true)?;
    let token = recv(handle, |m| match m {
        Message::FileResponse {
            transfer,
            accepted: true,
            token: Some(token),
            ..
        } if *transfer == key => Some(*token),
        _ => None,
    })
    .await?;
    let started = Instant::now();
    let mut s = data_connection(pc, phone, key, token).await?;
    stream::send(
        &mut s,
        sources.into(),
        &Progress::default(),
        &CancellationToken::new(),
    )
    .await?;
    let seconds = started.elapsed().as_secs_f64();
    let view = transfer_where(pc, &id, |t| t.status.is_finished()).await?;
    let _ = std::fs::remove_dir_all(&src);
    // Replay of the same header on a new connection: refused, nothing changes.
    let mut replay = data_connection(pc, phone, key, token).await?;
    let _ = replay.write_all(&[1u8; 64]).await;
    assert!(
        closed_by_pc(&mut replay).await,
        "replayed token was accepted"
    );
    Ok((view, seconds))
}

/// PC to phone: offer from the engine, phone accepts, receives and verifies.
async fn pc_to_phone(
    pc: &mut Pc,
    phone: &Identity,
    handle: &mut SessionHandle,
    path: &Path,
) -> R<(TransferView, PathBuf, f64)> {
    let device = phone.fingerprint().device_id();
    let id = pc.engine.send_files(&device, &[path.to_path_buf()])?;
    let (key, token, files) = recv(handle, |m| match m {
        Message::FileOffer(o) => Some((o.transfer, o.token, o.files.clone())),
        _ => None,
    })
    .await?;
    assert_eq!(key.to_wire(), id);
    let token = token.ok_or("PC offers carry a token")?;
    send(
        handle,
        Message::FileResponse {
            transfer: key,
            accepted: true,
            reason: None,
            token: None,
        },
    )
    .await?;
    transfer_where(pc, &id, |t| t.status == TransferStatus::Connecting).await?;
    let dest = temp("phone-dest");
    let targets: Vec<Target> = files
        .iter()
        .map(|f| Target {
            name: f.name.to_string(),
            size: f.size,
        })
        .collect();
    let started = Instant::now();
    let mut s = data_connection(pc, phone, key, token).await?;
    let mut done = Vec::new();
    stream::receive(
        &mut s,
        dest,
        "p".into(),
        targets.into(),
        &Progress::default(),
        &CancellationToken::new(),
        &mut done,
    )
    .await?;
    let seconds = started.elapsed().as_secs_f64();
    let _ = s.shutdown().await;
    let view = transfer_where(pc, &id, |t| t.status.is_finished()).await?;
    Ok((view, done.remove(0), seconds))
}

fn rand_bytes() -> [u8; 16] {
    use aws_lc_rs::rand::SecureRandom as _;
    let mut b = [0u8; 16];
    aws_lc_rs::rand::SystemRandom::new().fill(&mut b).unwrap();
    b
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_directions_arrive_identical_and_tokens_are_single_use() -> R {
    let (mut pc, phone, mut handle) = setup(true).await?;
    let files = [
        (
            "../../Windows/évil name.bin",
            pattern(2 * 1024 * 1024 + 3, 1),
        ),
        ("empty.txt", Vec::new()),
        ("CON.txt", pattern(10, 2)),
    ];
    let (view, _) = phone_to_pc(&mut pc, &phone, &mut handle, &files).await?;
    assert_eq!(view.status, TransferStatus::Completed);
    let names: Vec<&str> = view.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["évil name.bin", "empty.txt", "_CON.txt"]);
    for (file, (_, bytes)) in view.files.iter().zip(&files) {
        let path = file.path.as_ref().ok_or("no final path")?;
        assert!(path.starts_with(&pc.downloads));
        assert_eq!(sha256(&std::fs::read(path)?), sha256(bytes));
    }
    assert_eq!(partials(&pc.downloads), 0);

    let src = temp("pc-src");
    let bytes = pattern(3 * 1024 * 1024 + 5, 4);
    let path = src.join("from pc ✓.bin");
    std::fs::write(&path, &bytes)?;
    let (view, received, _) = pc_to_phone(&mut pc, &phone, &mut handle, &path).await?;
    assert_eq!(view.status, TransferStatus::Completed);
    assert_eq!(
        received.file_name().unwrap().to_string_lossy(),
        "from pc ✓.bin"
    );
    assert_eq!(sha256(&std::fs::read(&received)?), sha256(&bytes));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unauthorized_offers_and_connections_are_refused() -> R {
    let (mut pc, phone, mut handle) = setup(false).await?;
    let device = phone.fingerprint().device_id();
    // Phone offer without the PC's permission.
    let key = Key16(rand_bytes());
    send(&handle, offer(key, &[("a.bin", 10)])).await?;
    let reason = recv(&mut handle, |m| match m {
        Message::FileResponse {
            transfer,
            accepted: false,
            reason,
            ..
        } if *transfer == key => Some(*reason),
        _ => None,
    })
    .await?;
    assert_eq!(reason, Some(FileRejectReason::NotPermitted));
    // PC send without permission.
    let src = temp("unauth");
    std::fs::write(src.join("a.bin"), b"x")?;
    assert!(pc.engine.send_files(&device, &[src.join("a.bin")]).is_err());
    // A data connection with an unknown transfer and token.
    let mut s = data_connection(&pc, &phone, Key16(rand_bytes()), Key16(rand_bytes())).await?;
    assert!(closed_by_pc(&mut s).await);
    // An untrusted identity cannot complete the file-connection handshake at all.
    let stranger = Identity::generate()?;
    let config = client_config(&stranger, pc.engine.fingerprint(), ALPN_FILE)?;
    let refused = match connect(pc.addr, config).await {
        Err(_) => true,
        Ok(mut s) => closed_by_pc(&mut s).await,
    };
    assert!(refused, "untrusted identity got a file connection");
    // A wrong token for a real, accepted transfer.
    pc.engine
        .set_permissions(&device, pc_permissions(true))
        .await?;
    send(&handle, phone_state(true)).await?;
    wait(&mut pc.features, |s| {
        s.devices
            .iter()
            .find(|d| d.id == device && d.effective.files_from_peer)
            .map(|_| ())
    })
    .await?;
    let key = Key16(rand_bytes());
    send(&handle, offer(key, &[("a.bin", 10)])).await?;
    transfer_where(&mut pc, &key.to_wire(), |t| {
        t.status == TransferStatus::AwaitingDecision
    })
    .await?;
    pc.engine.respond_file_offer(&key.to_wire(), true)?;
    let mut s = data_connection(&pc, &phone, key, Key16(rand_bytes())).await?;
    assert!(closed_by_pc(&mut s).await);
    let view = transfer_where(&mut pc, &key.to_wire(), |_| true).await?;
    assert_eq!(view.status, TransferStatus::Connecting);
    let _ = pc.engine.cancel_file_transfer(&key.to_wire());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn revocation_during_transfer_cancels_and_control_stays_responsive() -> R {
    let (mut pc, phone, mut handle) = setup(true).await?;
    let device = phone.fingerprint().device_id();
    let key = Key16(rand_bytes());
    let size: u64 = 64 * 1024 * 1024;
    send(&handle, offer(key, &[("big.bin", size)])).await?;
    let id = key.to_wire();
    transfer_where(&mut pc, &id, |t| {
        t.status == TransferStatus::AwaitingDecision
    })
    .await?;
    pc.engine.respond_file_offer(&id, true)?;
    let token = recv(&mut handle, |m| match m {
        Message::FileResponse { token: Some(t), .. } => Some(*t),
        _ => None,
    })
    .await?;
    let mut s = data_connection(&pc, &phone, key, token).await?;
    // Stream part of the file, slowly enough that the transfer is still running.
    let chunk = pattern(1024 * 1024, 5);
    for _ in 0..4 {
        s.write_all(&chunk).await?;
    }
    s.flush().await?;
    transfer_where(&mut pc, &id, |t| {
        t.status == TransferStatus::Running && t.bytes >= 2 * 1024 * 1024
    })
    .await?;
    assert_eq!(partials(&pc.downloads), 1);

    // Clipboard on the control session while the data connection is busy.
    let started = Instant::now();
    send(
        &handle,
        Message::ClipboardText(Box::new(ClipboardText {
            transfer: OpaqueId::new("clip-during-transfer")?,
            text: ClipText::new("synthetic text")?,
            sensitive: false,
            origin: ClipOrigin::Manual,
            seq: 1,
        })),
    )
    .await?;
    recv(&mut handle, |m| {
        matches!(m, Message::ClipboardAck { .. }).then_some(())
    })
    .await?;
    let ack_ms = started.elapsed().as_millis();
    println!("clipboard ack during transfer: {ack_ms} ms");
    assert!(ack_ms < 2_000);

    // Revoke receiving on the PC: the transfer stops at once and the partial file goes.
    pc.engine
        .set_permissions(&device, pc_permissions(false))
        .await?;
    let reason = recv(&mut handle, |m| match m {
        Message::FileCancel { transfer, reason } if *transfer == key => Some(*reason),
        _ => None,
    })
    .await?;
    assert_eq!(reason, FileCancelReason::Revoked);
    let view = transfer_where(&mut pc, &id, |t| t.status.is_finished()).await?;
    assert_eq!(
        view.status,
        TransferStatus::Stopped {
            reason: FileCancelReason::Revoked,
            by_peer: false
        }
    );
    tokio::time::timeout(WAIT, async {
        while partials(&pc.downloads) != 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await?;
    assert!(std::fs::read_dir(&pc.downloads)?.next().is_none());
    assert!(closed_by_pc(&mut s).await);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "benchmark; run with --release --ignored --nocapture"]
async fn loopback_throughput() -> R {
    let (mut pc, phone, mut handle) = setup(true).await?;
    for &(label, size) in &[
        ("1 MiB", 1usize << 20),
        ("100 MiB", 100 << 20),
        ("1 GiB", 1 << 30),
    ] {
        let bytes = pattern(size, 3);
        let (view, seconds) =
            phone_to_pc(&mut pc, &phone, &mut handle, &[("bench.bin", bytes)]).await?;
        assert_eq!(view.status, TransferStatus::Completed);
        let path = view.files[0].path.clone().ok_or("no path")?;
        println!(
            "phone->PC {label}: {:.3} s, {:.1} MiB/s",
            seconds,
            size as f64 / seconds / 1048576.0
        );
        let (view, received, seconds) = pc_to_phone(&mut pc, &phone, &mut handle, &path).await?;
        assert_eq!(view.status, TransferStatus::Completed);
        assert_eq!(std::fs::metadata(&received)?.len(), size as u64);
        println!(
            "PC->phone {label}: {:.3} s, {:.1} MiB/s",
            seconds,
            size as f64 / seconds / 1048576.0
        );
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&received);
    }
    Ok(())
}
