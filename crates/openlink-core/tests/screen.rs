//! Screen mirroring through the real engine over TLS on loopback (specification §11.11):
//! request, single-use token, wrong token, replay, foreign identity, frame validation, oversize
//! input, the viewer queue, stop from either side and revocation. The phone is simulated with
//! the crate's TLS client and synthetic H.264 bytes (no decoder is involved).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use openlink_core::engine::screen::{ScreenPhase, ScreenSnapshot, VIEWER_CONFIG, VIEWER_PICTURE};
use openlink_core::engine::{
    ConnectionStatus, Engine, EngineConfig, FeaturesSnapshot, ListenerStatus, PairingSnapshot,
    Snapshot,
};
use openlink_core::features::DevicePermissions;
use openlink_core::identity::Identity;
use openlink_core::pairing::QrPayload;
use openlink_core::pairing::client::pair;
use openlink_core::protocol::screen_frame::{
    FLAG_CONFIG, FLAG_KEY, FrameHeader, MAX_ACCESS_UNIT, stream_header,
};
use openlink_core::protocol::{
    AppVersion, CAP_FEATURES, CAP_SCREEN, Capabilities, Capability, DeviceKind, DeviceName,
    FeatureState, Hello, Key16, Message, Platform, ScreenQuality, ScreenReason,
};
use openlink_core::session::{
    self, Role, SessionCommand, SessionConfig, SessionEvent, SessionHandle, SessionState,
};
use openlink_core::transport::tls::{
    ALPN_SCREEN, ALPN_TRUSTED, ClientStream, client_config, connect,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

type R<T = ()> = Result<T, Box<dyn std::error::Error>>;

const WAIT: Duration = Duration::from_secs(20);
const QUALITY: ScreenQuality = ScreenQuality {
    short_side: 720,
    fps: 60,
    bitrate: 5_000_000,
};
/// SPS (Baseline, level 3.1) and PPS, Annex B.
const CONFIG: &[u8] = &[
    0, 0, 0, 1, 0x67, 0x42, 0xC0, 0x1F, 0xDA, 0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80,
];

struct Pc {
    engine: Engine,
    snapshot: watch::Receiver<Snapshot>,
    features: watch::Receiver<FeaturesSnapshot>,
    screen: watch::Receiver<ScreenSnapshot>,
    addr: SocketAddr,
}

fn temp(name: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("openlink-screen-{}-{name}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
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

fn hello(caps: &[&str]) -> R<Hello> {
    Ok(Hello {
        app_version: AppVersion::new("0.3.0")?,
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

async fn start_pc() -> R<Pc> {
    let mut config = EngineConfig::new("Test PC".into(), "0.3.0".into(), temp("data"));
    config.listen = "127.0.0.1:0".parse()?;
    config.advertise = false;
    let engine = Engine::start(config, Identity::generate()?).await?;
    let mut snapshot = engine.subscribe();
    let port = wait(&mut snapshot, |s| match s.listener {
        ListenerStatus::Listening { port, .. } => Some(port),
        _ => None,
    })
    .await?;
    Ok(Pc {
        features: engine.subscribe_features(),
        screen: engine.subscribe_screen(),
        engine,
        snapshot,
        addr: SocketAddr::from(([127, 0, 0, 1], port)),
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

fn screen_permission(on: bool) -> DevicePermissions {
    DevicePermissions {
        screen: on,
        ..DevicePermissions::default()
    }
}

/// A paired, connected phone that offers its screen, and the PC allowing it.
async fn setup() -> R<(Pc, Identity, SessionHandle, String)> {
    let mut pc = start_pc().await?;
    let phone = Identity::generate()?;
    pair_phone(&mut pc, &phone).await?;
    let id = phone.fingerprint().device_id();
    pc.engine
        .set_permissions(&id, screen_permission(true))
        .await?;
    let config = client_config(&phone, pc.engine.fingerprint(), ALPN_TRUSTED)?;
    let tls = connect(pc.addr, config).await?;
    let (mut handle, _task) = session::spawn(
        tls,
        SessionConfig::new(Role::Client, hello(&[CAP_FEATURES, CAP_SCREEN])?),
    );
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
    send(
        &handle,
        Message::FeatureState(FeatureState {
            screen_send: true,
            ..FeatureState::default()
        }),
    )
    .await?;
    wait(&mut pc.features, |s| {
        s.devices
            .iter()
            .find(|d| d.id == id && d.effective.screen)
            .map(|_| ())
    })
    .await?;
    Ok((pc, phone, handle, id))
}

/// Starts a stream and returns the viewer queue with the stream id and token the phone got.
async fn request(
    pc: &Pc,
    handle: &mut SessionHandle,
    id: &str,
) -> R<(openlink_core::engine::screen::ViewerStream, Key16, Key16)> {
    let rx = pc.engine.start_screen(id, QUALITY)?;
    let (stream, token) = recv(handle, |m| match m {
        Message::ScreenStart(s) => {
            assert_eq!(s.quality, QUALITY);
            Some((s.stream, s.token))
        }
        _ => None,
    })
    .await?;
    Ok((rx, stream, token))
}

async fn video(pc: &Pc, phone: &Identity, stream: &Key16, token: &Key16) -> R<ClientStream> {
    let config = client_config(phone, pc.engine.fingerprint(), ALPN_SCREEN)?;
    let mut s = connect(pc.addr, config).await?;
    s.write_all(&stream_header(stream, token)).await?;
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

async fn frame(s: &mut ClientStream, flags: u8, sequence: u32, pts_us: u64, payload: &[u8]) -> R {
    let h = FrameHeader {
        flags,
        generation: 1,
        width: 720,
        height: 1600,
        sequence,
        pts_us,
        length: u32::try_from(payload.len())?,
    };
    s.write_all(&h.encode()).await?;
    s.write_all(payload).await?;
    s.flush().await?;
    Ok(())
}

async fn packet(rx: &mut openlink_core::engine::screen::ViewerStream) -> R<Vec<u8>> {
    Ok(tokio::time::timeout(WAIT, rx.recv())
        .await?
        .ok_or("viewer queue closed")?
        .0)
}

async fn ended(pc: &mut Pc) -> R<&'static str> {
    wait(&mut pc.screen, |s| {
        s.session
            .as_ref()
            .filter(|v| v.phase == ScreenPhase::Ended)
            .and_then(|v| v.reason)
    })
    .await
}

#[tokio::test]
async fn stream_reaches_viewer_and_stops() -> R {
    let (mut pc, phone, mut handle, id) = setup().await?;
    let (mut rx, stream, token) = request(&pc, &mut handle, &id).await?;

    // A wrong token is refused and does not consume the claim.
    let mut wrong = video(&pc, &phone, &stream, &Key16([9; 16])).await?;
    assert!(closed_by_pc(&mut wrong).await, "wrong token accepted");

    let mut s = video(&pc, &phone, &stream, &token).await?;
    frame(&mut s, FLAG_CONFIG, 0, 0, CONFIG).await?;
    let idr = [0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00];
    frame(&mut s, FLAG_KEY, 1, 1_000, &idr).await?;
    let delta = [0, 0, 0, 1, 0x41, 0x9A, 0x02];
    frame(&mut s, 0, 2, 17_000, &delta).await?;

    let config = packet(&mut rx).await?;
    assert_eq!(config[0], VIEWER_CONFIG);
    assert_eq!(&config[20..], b"avc1.42C01F");
    let key = packet(&mut rx).await?;
    assert_eq!((key[0], key[1]), (VIEWER_PICTURE, 1));
    assert_eq!(u16::from_be_bytes([key[4], key[5]]), 720);
    assert_eq!(u16::from_be_bytes([key[6], key[7]]), 1600);
    // The IDR carries the configuration in front, so a decoder can start at any IDR.
    assert_eq!(&key[20..], [CONFIG, &idr[..]].concat().as_slice());
    let pic = packet(&mut rx).await?;
    assert_eq!((pic[0], pic[1]), (VIEWER_PICTURE, 0));
    assert_eq!(f64::from_be_bytes(pic[12..20].try_into()?), 17_000.0);
    assert_eq!(&pic[20..], &delta);

    // Replay of a claimed token is refused.
    let mut replay = video(&pc, &phone, &stream, &token).await?;
    assert!(closed_by_pc(&mut replay).await, "replayed token accepted");

    // Stop from the PC reaches the phone and closes the video connection.
    pc.engine.stop_screen();
    let reason = recv(&mut handle, |m| match m {
        Message::ScreenStop { stream: st, reason } if *st == stream => Some(*reason),
        _ => None,
    })
    .await?;
    assert_eq!(reason, ScreenReason::StoppedRemote);
    assert!(
        closed_by_pc(&mut s).await,
        "video connection kept open after stop"
    );
    assert_eq!(ended(&mut pc).await?, "stopped_remote");
    Ok(())
}

#[tokio::test]
async fn foreign_identity_and_unknown_stream_are_refused() -> R {
    let (pc, phone, mut handle, id) = setup().await?;
    let (_rx, stream, token) = request(&pc, &mut handle, &id).await?;
    // An unpaired identity fails the TLS handshake or is closed before any claim.
    let stranger = Identity::generate()?;
    if let Ok(mut s) = video(&pc, &stranger, &stream, &token).await {
        assert!(closed_by_pc(&mut s).await, "stranger accepted");
    }
    // A stream id this PC never issued.
    let mut s = video(&pc, &phone, &Key16([7; 16]), &token).await?;
    assert!(closed_by_pc(&mut s).await, "unknown stream accepted");
    // The real claim still works afterwards.
    let mut ok = video(&pc, &phone, &stream, &token).await?;
    frame(&mut ok, FLAG_CONFIG, 0, 0, CONFIG).await?;
    Ok(())
}

#[tokio::test]
async fn stalled_viewer_resumes_at_a_fresh_idr() -> R {
    let (pc, phone, mut handle, id) = setup().await?;
    let (mut rx, stream, token) = request(&pc, &mut handle, &id).await?;
    let mut s = video(&pc, &phone, &stream, &token).await?;
    let idr = [0, 0, 1, 0x65, 1];
    let delta = [0, 0, 1, 0x41, 1];
    frame(&mut s, FLAG_CONFIG, 0, 0, CONFIG).await?;
    frame(&mut s, FLAG_KEY, 1, 1_000, &idr).await?;
    assert_eq!(packet(&mut rx).await?[0], VIEWER_CONFIG);
    assert_eq!(packet(&mut rx).await?[1], 1);
    for seq in 2..12 {
        frame(&mut s, 0, seq, u64::from(seq) * 1_000, &delta).await?;
    }
    recv(&mut handle, |m| match m {
        Message::ScreenControl(c) if c.stream == stream && c.keyframe => Some(()),
        _ => None,
    })
    .await?;
    tokio::time::sleep(Duration::from_millis(175)).await;
    let next = async {
        // Let the waiting reader discard the expired packets before sending the recovery IDR.
        tokio::task::yield_now().await;
        frame(&mut s, FLAG_KEY, 12, 12_000, &idr).await
    };
    let (picture, sent) = tokio::join!(packet(&mut rx), next);
    sent?;
    let picture = picture?;
    assert_eq!(picture[1], 1);
    assert_eq!(u32::from_be_bytes(picture[8..12].try_into()?), 12);
    Ok(())
}

#[tokio::test]
async fn receiver_backlog_lowers_the_phone_ceiling_without_changing_the_preset() -> R {
    let (mut pc, phone, mut handle, id) = setup().await?;
    let (mut rx, stream, token) = request(&pc, &mut handle, &id).await?;
    let mut s = video(&pc, &phone, &stream, &token).await?;
    frame(&mut s, FLAG_CONFIG, 0, 0, CONFIG).await?;
    frame(&mut s, FLAG_KEY, 1, 1_000, &[0, 0, 1, 0x65, 1]).await?;
    packet(&mut rx).await?;
    packet(&mut rx).await?;
    // Model a delayed picture at the receiver without slowing the control session.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    frame(&mut s, 0, 2, 17_000, &[0, 0, 1, 0x41, 1]).await?;
    let ceiling = recv(&mut handle, |m| match m {
        Message::ScreenControl(c) if c.stream == stream => c.quality,
        _ => None,
    })
    .await?;
    assert!(ceiling.short_side < QUALITY.short_side && ceiling.bitrate < QUALITY.bitrate);
    assert_eq!(ceiling.fps, QUALITY.fps);
    let requested = wait(&mut pc.screen, |s| s.session.as_ref().map(|v| v.requested)).await?;
    assert_eq!(requested, QUALITY);

    // A fresh delta can't repair the skipped stale picture. The next IDR can.
    frame(&mut s, 0, 3, 1_101_000, &[0, 0, 1, 0x41, 1]).await?;
    frame(&mut s, FLAG_KEY, 4, 1_117_000, &[0, 0, 1, 0x65, 1]).await?;
    let picture = packet(&mut rx).await?;
    assert_eq!(picture[1], 1);
    assert_eq!(u32::from_be_bytes(picture[8..12].try_into()?), 4);
    Ok(())
}

#[tokio::test]
async fn malformed_and_oversize_frames_end_the_stream() -> R {
    let (mut pc, phone, mut handle, id) = setup().await?;
    let (_rx, stream, token) = request(&pc, &mut handle, &id).await?;
    let mut s = video(&pc, &phone, &stream, &token).await?;
    frame(&mut s, FLAG_CONFIG, 0, 0, CONFIG).await?;
    // Header announcing more than the limit; no payload follows (nothing is allocated).
    let h = FrameHeader {
        flags: FLAG_KEY,
        generation: 1,
        width: 720,
        height: 1600,
        sequence: 1,
        pts_us: 1,
        length: MAX_ACCESS_UNIT + 1,
    };
    s.write_all(&h.encode()).await?;
    s.flush().await?;
    assert!(closed_by_pc(&mut s).await);
    let reason = recv(&mut handle, |m| match m {
        Message::ScreenStop { reason, .. } => Some(*reason),
        _ => None,
    })
    .await?;
    assert_eq!(reason, ScreenReason::Failed);
    assert_eq!(ended(&mut pc).await?, "failed");

    // A delta picture before any IDR is rejected too.
    let (_rx, stream, token) = request(&pc, &mut handle, &id).await?;
    let mut s = video(&pc, &phone, &stream, &token).await?;
    frame(&mut s, FLAG_CONFIG, 0, 0, CONFIG).await?;
    frame(&mut s, 0, 1, 10, &[0, 0, 1, 0x41, 1]).await?;
    assert!(closed_by_pc(&mut s).await);
    Ok(())
}

#[tokio::test]
async fn revocation_and_phone_stop_end_the_stream() -> R {
    let (mut pc, phone, mut handle, id) = setup().await?;
    let (mut rx, stream, token) = request(&pc, &mut handle, &id).await?;
    let mut s = video(&pc, &phone, &stream, &token).await?;
    frame(&mut s, FLAG_CONFIG, 0, 0, CONFIG).await?;
    frame(&mut s, FLAG_KEY, 1, 1, &[0, 0, 1, 0x65, 1]).await?;
    packet(&mut rx).await?;

    pc.engine
        .set_permissions(&id, screen_permission(false))
        .await?;
    let reason = recv(&mut handle, |m| match m {
        Message::ScreenStop { stream: st, reason } if *st == stream => Some(*reason),
        _ => None,
    })
    .await?;
    assert_eq!(reason, ScreenReason::Revoked);
    assert!(
        closed_by_pc(&mut s).await,
        "video kept flowing after revocation"
    );
    assert_eq!(ended(&mut pc).await?, "revoked");
    // Without the permission a new stream cannot even be requested.
    assert!(pc.engine.start_screen(&id, QUALITY).is_err());

    // The phone ends a stream itself.
    pc.engine
        .set_permissions(&id, screen_permission(true))
        .await?;
    wait(&mut pc.features, |s| {
        s.devices
            .iter()
            .find(|d| d.id == id && d.effective.screen)
            .map(|_| ())
    })
    .await?;
    let (_rx, stream, _token) = request(&pc, &mut handle, &id).await?;
    send(
        &handle,
        Message::ScreenStop {
            stream,
            reason: ScreenReason::Denied,
        },
    )
    .await?;
    assert_eq!(ended(&mut pc).await?, "denied");
    Ok(())
}

#[tokio::test]
async fn viewer_going_away_ends_the_stream() -> R {
    let (mut pc, phone, mut handle, id) = setup().await?;
    let (rx, stream, token) = request(&pc, &mut handle, &id).await?;
    let mut s = video(&pc, &phone, &stream, &token).await?;
    frame(&mut s, FLAG_CONFIG, 0, 0, CONFIG).await?;
    drop(rx);
    frame(&mut s, FLAG_KEY, 1, 1, &[0, 0, 1, 0x65, 1]).await?;
    assert!(closed_by_pc(&mut s).await);
    let reason = recv(&mut handle, |m| match m {
        Message::ScreenStop { reason, .. } => Some(*reason),
        _ => None,
    })
    .await?;
    assert_eq!(reason, ScreenReason::StoppedRemote);
    assert_eq!(ended(&mut pc).await?, "stopped_remote");
    Ok(())
}

#[tokio::test]
async fn webcam_requires_approval_then_streams_and_revokes() -> R {
    use openlink_core::engine::webcam::{ALPN, Claim};
    use openlink_core::protocol::CAP_WEBCAM;
    let mut pc = start_pc().await?;
    let phone = Identity::generate()?;
    pair_phone(&mut pc, &phone).await?;
    let id = phone.fingerprint().device_id();
    let tls = connect(
        pc.addr,
        client_config(&phone, pc.engine.fingerprint(), ALPN_TRUSTED)?,
    )
    .await?;
    let (mut handle, _task) = session::spawn(
        tls,
        SessionConfig::new(Role::Client, hello(&[CAP_FEATURES, CAP_WEBCAM])?),
    );
    wait(&mut handle.state, |s| {
        matches!(s, SessionState::Established { .. }).then_some(())
    })
    .await
    .map_err(|_| "webcam client did not finish its hello exchange")?;
    wait(&mut pc.snapshot, |s| {
        s.devices
            .iter()
            .find(|d| d.id == id && matches!(d.connection, ConnectionStatus::Connected { .. }))
            .map(|_| ())
    })
    .await
    .map_err(|_| "webcam peer did not connect")?;
    send(
        &handle,
        Message::FeatureState(FeatureState {
            webcam_send: true,
            webcam_modes: Some((1 << 4) | (1 << 5)),
            webcam_controls: Some(3),
            ..FeatureState::default()
        }),
    )
    .await?;
    wait(&mut pc.features, |s| {
        s.devices
            .iter()
            .find(|d| d.id == id && d.support.webcam && d.peer.is_some_and(|p| p.webcam_send))
            .map(|_| ())
    })
    .await
    .map_err(|_| "webcam capability and peer permission were not received")?;
    assert!(pc.engine.start_webcam(&id, false).is_err());
    pc.engine
        .set_permissions(
            &id,
            DevicePermissions {
                webcam: true,
                ..DevicePermissions::default()
            },
        )
        .await?;
    wait(&mut pc.features, |s| {
        s.devices
            .iter()
            .find(|d| d.id == id && d.effective.webcam)
            .map(|_| ())
    })
    .await
    .map_err(|_| "initial webcam permission did not take effect")?;
    assert!(pc.engine.start_webcam_mode(&id, true, Some(4)).is_err());
    assert!(pc.engine.start_webcam_mode(&id, false, Some(8)).is_err());
    assert!(pc.engine.start_webcam_mode(&id, false, Some(255)).is_err());
    assert!(pc.engine.adjust_webcam(0, 500).is_err());
    let mut viewer = pc.engine.start_webcam_mode(&id, false, Some(4))?;
    let claim = recv(&mut handle, |m| match m {
        Message::WebcamStart {
            stream,
            token,
            mode: Some(4),
            front,
        } => {
            assert!(!front);
            Some(Claim {
                stream: *stream,
                token: *token,
            })
        }
        _ => None,
    })
    .await?;
    let open = || async {
        let mut s = connect(
            pc.addr,
            client_config(&phone, pc.engine.fingerprint(), ALPN)?,
        )
        .await?;
        s.write_all(&claim.encode()).await?;
        s.flush().await?;
        R::Ok(s)
    };
    assert!(pc.engine.adjust_webcam(0, 500).is_err());
    let mut early = open().await?;
    assert!(
        closed_by_pc(&mut early).await,
        "claim accepted without consent"
    );
    send(
        &handle,
        Message::WebcamApproved {
            stream: claim.stream,
        },
    )
    .await?;
    recv(&mut handle, |m| match m {
        Message::WebcamApproved { stream } if *stream == claim.stream => Some(()),
        _ => None,
    })
    .await?;
    let mut s = open().await?;
    frame(&mut s, FLAG_CONFIG, 0, 0, CONFIG).await?;
    frame(&mut s, FLAG_KEY, 1, 1_000, &[0, 0, 1, 0x65, 1]).await?;
    assert_eq!(packet(&mut viewer).await?[0], VIEWER_CONFIG);
    assert_eq!(packet(&mut viewer).await?[0], VIEWER_PICTURE);
    assert!(pc.engine.adjust_webcam(2, 1000).is_err());
    assert!(pc.engine.adjust_webcam(0, 1001).is_err());
    pc.engine.adjust_webcam(0, 500)?;
    recv(&mut handle, |m| match m {
        Message::WebcamAdjust {
            stream,
            control: 0,
            value: 500,
        } if *stream == claim.stream => Some(()),
        _ => None,
    })
    .await?;
    let mut replay = open().await?;
    assert!(closed_by_pc(&mut replay).await);
    pc.engine
        .set_permissions(&id, DevicePermissions::default())
        .await?;
    assert!(tokio::time::timeout(WAIT, viewer.recv()).await?.is_none());
    assert!(closed_by_pc(&mut s).await);
    recv(&mut handle, |m| match m {
        Message::WebcamStop { stream } if *stream == claim.stream => Some(()),
        _ => None,
    })
    .await?;
    assert!(pc.engine.start_webcam(&id, false).is_err());
    assert!(pc.engine.adjust_webcam(0, 500).is_err());

    // High-speed requests retain the same consent/revocation path and do not
    // expose adjustments that a constrained camera session may ignore.
    pc.engine
        .set_permissions(
            &id,
            DevicePermissions {
                webcam: true,
                ..DevicePermissions::default()
            },
        )
        .await?;
    wait(&mut pc.features, |s| {
        s.devices
            .iter()
            .find(|d| d.id == id && d.effective.webcam)
            .map(|_| ())
    })
    .await
    .map_err(|_| "restored webcam permission did not take effect")?;
    let mut viewer = pc.engine.start_webcam_mode(&id, false, Some(5))?;
    let camera = pc.engine.subscribe_webcam();
    let snapshot = camera.borrow().clone();
    let requested = snapshot
        .session
        .as_ref()
        .ok_or("Missing webcam snapshot")?
        .requested;
    assert_eq!(requested.short_side, 720);
    assert_eq!(requested.fps, 60);
    assert_eq!(requested.bitrate, 4_000_000);
    let claim = recv(&mut handle, |m| match m {
        Message::WebcamStart {
            stream,
            token,
            mode: Some(5),
            front: false,
        } => Some(Claim {
            stream: *stream,
            token: *token,
        }),
        _ => None,
    })
    .await?;
    send(
        &handle,
        Message::WebcamApproved {
            stream: claim.stream,
        },
    )
    .await?;
    recv(&mut handle, |m| match m {
        Message::WebcamApproved { stream } if *stream == claim.stream => Some(()),
        _ => None,
    })
    .await?;
    let mut s = connect(
        pc.addr,
        client_config(&phone, pc.engine.fingerprint(), ALPN)?,
    )
    .await?;
    s.write_all(&claim.encode()).await?;
    s.flush().await?;
    frame(&mut s, FLAG_CONFIG, 0, 0, CONFIG).await?;
    frame(&mut s, FLAG_KEY, 1, 1_000, &[0, 0, 1, 0x65, 1]).await?;
    assert_eq!(packet(&mut viewer).await?[0], VIEWER_CONFIG);
    assert_eq!(packet(&mut viewer).await?[0], VIEWER_PICTURE);
    assert!(pc.engine.adjust_webcam(0, 500).is_err());
    pc.engine.stop_webcam();
    assert!(tokio::time::timeout(WAIT, viewer.recv()).await?.is_none());
    assert!(closed_by_pc(&mut s).await);
    Ok(())
}
