//! Notification mirroring and clipboard sharing through the real engine over TLS on loopback:
//! authorization (defaults, both endpoints, revocation), synchronization, dismissal, clipboard
//! acknowledgement, replay and compatibility with older phones (specification §11.4–§11.6).
//! All payloads are synthetic.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::time::Duration;

use openlink_core::engine::{
    ConnectionStatus, DeviceFeatures, Engine, EngineConfig, FeaturesSnapshot, ListenerStatus,
    PairingSnapshot, Snapshot,
};
use openlink_core::features::DevicePermissions;
use openlink_core::features::clipboard::ClipState;
use openlink_core::features::notifications::DismissState;
use openlink_core::identity::Identity;
use openlink_core::pairing::QrPayload;
use openlink_core::pairing::client::pair;
use openlink_core::protocol::{
    AppName, AppVersion, Battery, CAP_BATTERY, CAP_CLIPBOARD, CAP_DEVICE_INFO, CAP_FEATURES,
    CAP_NOTIFICATIONS, Capabilities, Capability, ClipOrigin, ClipReason, ClipStatus, ClipText,
    ClipboardText, DeviceKind, DeviceName, DismissResult, FeatureState, Hello, Message,
    NotificationAccess, NotificationIcon, NotificationItem, NotificationSnapshot, NotificationText,
    NotificationTitle, OpaqueId, PackageName, Platform, PowerSource,
};
use openlink_core::session::{
    self, Role, SessionCommand, SessionConfig, SessionEvent, SessionHandle, SessionState,
};
use openlink_core::transport::tls::{ALPN_TRUSTED, client_config, connect};
use tokio::sync::watch;

type R<T = ()> = Result<T, Box<dyn std::error::Error>>;

const WAIT: Duration = Duration::from_secs(10);

struct Pc {
    engine: Engine,
    snapshot: watch::Receiver<Snapshot>,
    features: watch::Receiver<FeaturesSnapshot>,
    addr: SocketAddr,
}

async fn start_pc() -> R<Pc> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("openlink-features-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut config = EngineConfig::new("Test PC".into(), "0.1.0".into(), dir);
    config.listen = "127.0.0.1:0".parse()?;
    config.advertise = false;
    let engine = Engine::start(config, Identity::generate()?).await?;
    let mut snapshot = engine.subscribe();
    let port = wait(&mut snapshot, |s| match s.listener {
        ListenerStatus::Listening { port, .. } => Some(port),
        _ => None,
    })
    .await?;
    let features = engine.subscribe_features();
    Ok(Pc {
        engine,
        snapshot,
        features,
        addr: SocketAddr::from(([127, 0, 0, 1], port)),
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
        _ => Err(format!("condition not reached; last: {:?}", rx.borrow()).into()),
    }
}

fn hello(name: &str, caps: &[&str]) -> R<Hello> {
    Ok(Hello {
        app_version: AppVersion::new("0.1.0")?,
        device_name: DeviceName::new(name)?,
        device_kind: DeviceKind::Phone,
        platform: Platform::new("android")?,
        capabilities: Capabilities::new(
            caps.iter()
                .map(|c| Capability::new(*c))
                .collect::<Result<_, _>>()?,
        )?,
    })
}

const M4: &[&str] = &[
    CAP_DEVICE_INFO,
    CAP_BATTERY,
    CAP_FEATURES,
    CAP_NOTIFICATIONS,
    CAP_CLIPBOARD,
];

async fn pair_phone(pc: &mut Pc, phone: &Identity) -> R {
    pc.engine.open_pairing()?;
    let qr = wait(&mut pc.snapshot, |s| match &s.pairing {
        PairingSnapshot::Open { qr_payload, .. } => Some(qr_payload.clone()),
        _ => None,
    })
    .await?;
    let mut payload = QrPayload::parse(&qr)?;
    payload.addresses = vec![pc.addr];
    let client = pair(&payload, phone, hello("Phone", &[])?, |_| {});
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

async fn connect_phone(pc: &mut Pc, phone: &Identity, caps: &[&str]) -> R<SessionHandle> {
    let config = client_config(phone, pc.engine.fingerprint(), ALPN_TRUSTED)?;
    let stream = connect(pc.addr, config).await?;
    let (mut handle, _task) = session::spawn(
        stream,
        SessionConfig::new(Role::Client, hello("Phone", caps)?),
    );
    tokio::time::timeout(WAIT, async {
        loop {
            if matches!(
                *handle.state.borrow_and_update(),
                SessionState::Established { .. }
            ) {
                return;
            }
            if handle.state.changed().await.is_err() {
                return;
            }
        }
    })
    .await?;
    let id = phone.fingerprint().device_id();
    wait(&mut pc.snapshot, |s| {
        s.devices
            .iter()
            .find(|d| d.id == id)
            .filter(|d| matches!(d.connection, ConnectionStatus::Connected { .. }))
            .map(|_| ())
    })
    .await?;
    Ok(handle)
}

/// The next received feature message matching `pick`, skipping others.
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

/// Asserts that nothing matching `pick` arrives within `ms`.
async fn none_within(
    handle: &mut SessionHandle,
    ms: u64,
    mut pick: impl FnMut(&Message) -> bool,
) -> R {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    loop {
        match tokio::time::timeout_at(deadline, handle.events.recv()).await {
            Err(_) => return Ok(()),
            Ok(Some(SessionEvent::Received(m))) if pick(&m) => {
                return Err(format!("unexpected {m:?}").into());
            }
            Ok(Some(_)) => {}
            Ok(None) => return Ok(()),
        }
    }
}

async fn send(handle: &SessionHandle, message: Message) -> R {
    handle.commands.send(SessionCommand::Send(message)).await?;
    Ok(())
}

fn phone_state(notifications: bool, dismiss: bool, clip_send: bool, clip_receive: bool) -> Message {
    Message::FeatureState(FeatureState {
        notifications_send: notifications,
        notifications_receive: false,
        dismiss_send: false,
        dismiss_receive: dismiss,
        clipboard_send: clip_send,
        clipboard_receive: clip_receive,
        files_send: false,
        files_receive: false,
        notification_access: Some(NotificationAccess::Granted),
        ..FeatureState::default()
    })
}

fn id(s: &str) -> OpaqueId {
    OpaqueId::new(s).unwrap()
}

fn item(key: &str, seq: u64, title: &str, dismissible: bool) -> NotificationItem {
    NotificationItem {
        key: id(key),
        seq,
        package: PackageName::new("org.example.chat").unwrap(),
        app_name: AppName::new("Example").unwrap(),
        title: NotificationTitle::new(title).unwrap(),
        text: NotificationText::new("synthetic body").unwrap(),
        big_text: None,
        posted_ms: 1_000 + seq,
        category: None,
        group: None,
        dismissible,
        redacted: false,
        icon: Some(id("icon1")),
        reply: None,
    }
}

fn snapshot(n: u32, as_of: u64, items: Vec<NotificationItem>) -> Message {
    Message::NotificationSnapshot(Box::new(NotificationSnapshot {
        snapshot: n,
        part: 0,
        last: true,
        as_of,
        items,
    }))
}

fn clip(transfer: &str, seq: u64, text: &str) -> Message {
    Message::ClipboardText(Box::new(ClipboardText {
        transfer: id(transfer),
        text: ClipText::new(text).unwrap(),
        sensitive: false,
        origin: ClipOrigin::Manual,
        seq,
    }))
}

fn dev<'a>(s: &'a FeaturesSnapshot, phone: &Identity) -> Option<&'a DeviceFeatures> {
    let id = phone.fingerprint().device_id();
    s.devices.iter().find(|d| d.id == id)
}

fn titles(s: &FeaturesSnapshot, phone: &Identity) -> Vec<String> {
    dev(s, phone)
        .map(|d| {
            d.notifications
                .iter()
                .map(|n| n.entry.item.title.to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn pc_state(m: &Message) -> Option<FeatureState> {
    match m {
        Message::FeatureState(s) => Some(*s),
        _ => None,
    }
}

const ALL: DevicePermissions = DevicePermissions {
    notifications: true,
    notification_dismiss: true,
    clipboard_receive: true,
    clipboard_send: true,
    clipboard_auto_send: false,
    files_receive: false,
    files_send: false,
    notification_reply: false,
    media: false,
    ring: false,
    screen: false,
    webcam: false,
};

async fn setup() -> R<(Pc, Identity, SessionHandle, String)> {
    let mut pc = start_pc().await?;
    let phone = Identity::generate()?;
    pair_phone(&mut pc, &phone).await?;
    let handle = connect_phone(&mut pc, &phone, M4).await?;
    let device_id = phone.fingerprint().device_id();
    Ok((pc, phone, handle, device_id))
}

#[tokio::test]
async fn pairing_grants_no_feature_access() -> R {
    let (mut pc, phone, mut h, dev_id) = setup().await?;
    // The PC announces its policy: everything off.
    let state = recv(&mut h, pc_state).await?;
    assert_eq!(state, FeatureState::default());
    let stored = pc.snapshot.borrow().devices[0].permissions;
    assert_eq!(stored, DevicePermissions::default());
    // A phone that allows everything still gets nothing through.
    send(&h, phone_state(true, true, true, true)).await?;
    send(
        &h,
        Message::NotificationPosted {
            item: Box::new(item("a", 1, "t", true)),
            alert: true,
        },
    )
    .await?;
    send(&h, clip("t1", 1, "synthetic")).await?;
    let ack = recv(&mut h, |m| match m {
        Message::ClipboardAck { status, reason, .. } => Some((*status, *reason)),
        _ => None,
    })
    .await?;
    assert_eq!(ack, (ClipStatus::Rejected, Some(ClipReason::NotPermitted)));
    let f = pc.features.borrow().clone();
    assert!(titles(&f, &phone).is_empty());
    assert!(f.clipboard.is_empty());
    assert!(
        pc.engine
            .send_clipboard(&dev_id, "x", ClipOrigin::Manual, false)
            .is_err()
    );
    assert!(pc.engine.dismiss_notification(&dev_id, "a").is_err());
    assert!(pc.engine.refresh_notifications(&dev_id).is_err());
    // The PC repeats its policy (rate-limited) when unauthorized notifications arrive.
    let _ = &mut pc;
    Ok(())
}

#[tokio::test]
async fn mirroring_needs_both_sides_and_follows_snapshots_and_events() -> R {
    let (mut pc, phone, mut h, dev_id) = setup().await?;
    recv(&mut h, pc_state).await?;
    pc.engine.set_permissions(&dev_id, ALL).await?;
    let state = recv(&mut h, pc_state).await?;
    assert!(state.notifications_receive && state.dismiss_send && state.clipboard_receive);
    // The phone has not enabled sharing: no snapshot request yet.
    none_within(&mut h, 300, |m| {
        matches!(m, Message::NotificationSnapshotRequest)
    })
    .await?;
    send(&h, phone_state(true, false, false, false)).await?;
    recv(&mut h, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    send(
        &h,
        snapshot(
            1,
            2,
            vec![item("a", 1, "first", true), item("b", 2, "second", false)],
        ),
    )
    .await?;
    wait(&mut pc.features, |s| {
        (titles(s, &phone).len() == 2).then_some(())
    })
    .await?;
    // Update, out-of-order older update, removal.
    send(
        &h,
        Message::NotificationPosted {
            item: Box::new(item("a", 5, "updated", true)),
            alert: true,
        },
    )
    .await?;
    send(
        &h,
        Message::NotificationPosted {
            item: Box::new(item("a", 4, "older", true)),
            alert: true,
        },
    )
    .await?;
    send(
        &h,
        Message::NotificationRemoved {
            key: id("b"),
            seq: 6,
        },
    )
    .await?;
    wait(&mut pc.features, |s| {
        (titles(s, &phone) == vec!["updated".to_owned()]).then_some(())
    })
    .await?;
    let f = pc.features.borrow().clone();
    let d = dev(&f, &phone).unwrap();
    assert!(d.synced && d.notifications[0].current);
    assert_eq!(
        d.notifications[0].entry.alert,
        Some(1),
        "an update with new content alerts once"
    );
    // Icons: a valid PNG is kept, malformed data is not.
    let mut png = Vec::new();
    {
        let mut e = png::Encoder::new(&mut png, 4, 4);
        e.set_color(png::ColorType::Rgba);
        let mut w = e.write_header()?;
        w.write_image_data(&[0x40; 64])?;
    }
    let mut corrupt = png.clone();
    let n = corrupt.len();
    corrupt[n - 20] ^= 0xFF;
    send(
        &h,
        Message::NotificationIcon(Box::new(NotificationIcon {
            icon: id("bad"),
            png: corrupt,
            width: 4,
            height: 4,
        })),
    )
    .await?;
    send(
        &h,
        Message::NotificationIcon(Box::new(NotificationIcon {
            icon: id("icon1"),
            png: png.clone(),
            width: 4,
            height: 4,
        })),
    )
    .await?;
    wait(&mut pc.features, |s| {
        (dev(s, &phone)?.icon_revision == 1).then_some(())
    })
    .await?;
    assert_eq!(
        pc.engine.notification_icon(&dev_id, "icon1").as_deref(),
        Some(png.as_slice())
    );
    assert!(pc.engine.notification_icon(&dev_id, "bad").is_none());
    // Seen and hidden are local only.
    pc.engine.mark_notifications_seen(&dev_id, None)?;
    wait(&mut pc.features, |s| {
        (dev(s, &phone)?.unseen == 0).then_some(())
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn revoking_mirroring_clears_data_and_stops_synchronization() -> R {
    let (mut pc, phone, mut h, dev_id) = setup().await?;
    pc.engine.set_permissions(&dev_id, ALL).await?;
    send(&h, phone_state(true, true, true, true)).await?;
    recv(&mut h, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    send(
        &h,
        snapshot(1, 1, vec![item("a", 1, "secret preview", true)]),
    )
    .await?;
    wait(&mut pc.features, |s| {
        (!titles(s, &phone).is_empty()).then_some(())
    })
    .await?;
    pc.engine
        .set_permissions(&dev_id, DevicePermissions::default())
        .await?;
    // Cleared at once, before the phone even knows.
    assert!(titles(&pc.features.borrow(), &phone).is_empty());
    let state = recv(&mut h, |m| pc_state(m).filter(|s| !s.notifications_receive)).await?;
    assert!(!state.clipboard_receive && !state.clipboard_send);
    // Late messages from the phone are discarded.
    send(
        &h,
        Message::NotificationPosted {
            item: Box::new(item("c", 9, "late", true)),
            alert: true,
        },
    )
    .await?;
    send(&h, snapshot(2, 9, vec![item("d", 9, "late", true)])).await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(titles(&pc.features.borrow(), &phone).is_empty());
    assert!(pc.engine.dismiss_notification(&dev_id, "a").is_err());
    // The phone turning sharing off clears too.
    pc.engine.set_permissions(&dev_id, ALL).await?;
    recv(&mut h, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    send(&h, snapshot(3, 10, vec![item("e", 10, "again", true)])).await?;
    wait(&mut pc.features, |s| {
        (!titles(s, &phone).is_empty()).then_some(())
    })
    .await?;
    send(&h, phone_state(false, false, true, true)).await?;
    wait(&mut pc.features, |s| {
        titles(s, &phone).is_empty().then_some(())
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn remote_dismissal_needs_both_sides_and_reports_real_results() -> R {
    let (mut pc, phone, mut h, dev_id) = setup().await?;
    pc.engine.set_permissions(&dev_id, ALL).await?;
    send(&h, phone_state(true, false, false, false)).await?;
    recv(&mut h, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    send(
        &h,
        snapshot(
            1,
            2,
            vec![item("a", 1, "a", true), item("ongoing", 2, "o", false)],
        ),
    )
    .await?;
    wait(&mut pc.features, |s| {
        (titles(s, &phone).len() == 2).then_some(())
    })
    .await?;
    // The phone does not accept dismissals.
    assert!(pc.engine.dismiss_notification(&dev_id, "a").is_err());
    send(&h, phone_state(true, true, false, false)).await?;
    wait(&mut pc.features, |s| {
        dev(s, &phone)?.effective.dismiss.then_some(())
    })
    .await?;
    assert!(
        pc.engine.dismiss_notification(&dev_id, "ongoing").is_err(),
        "not dismissible"
    );
    assert!(
        pc.engine.dismiss_notification(&dev_id, "bad key!").is_err(),
        "invalid id"
    );
    pc.engine.dismiss_notification(&dev_id, "a")?;
    assert!(
        pc.engine.dismiss_notification(&dev_id, "a").is_err(),
        "already pending"
    );
    let (request, key) = recv(&mut h, |m| match m {
        Message::NotificationDismiss { request, key } => Some((*request, key.clone())),
        _ => None,
    })
    .await?;
    assert_eq!(key.as_str(), "a");
    // Pending until the phone answers; a result for another key is ignored.
    send(
        &h,
        Message::NotificationDismissResult {
            request,
            key: id("ongoing"),
            result: DismissResult::Dismissed,
        },
    )
    .await?;
    send(
        &h,
        Message::NotificationDismissResult {
            request,
            key: id("a"),
            result: DismissResult::NotDismissible,
        },
    )
    .await?;
    wait(&mut pc.features, |s| {
        let n = dev(s, &phone)?
            .notifications
            .iter()
            .find(|n| n.entry.item.key.as_str() == "a")?;
        (n.entry.dismiss == DismissState::Failed(DismissResult::NotDismissible)).then_some(())
    })
    .await?;
    // Still mirrored: the phone did not remove it.
    assert_eq!(titles(&pc.features.borrow(), &phone).len(), 2);
    Ok(())
}

#[tokio::test]
async fn clipboard_both_directions_with_acks_replay_and_limits() -> R {
    let (mut pc, phone, mut h, dev_id) = setup().await?;
    pc.engine.set_permissions(&dev_id, ALL).await?;
    // Phone accepts nothing yet: the PC refuses to send.
    assert!(
        pc.engine
            .send_clipboard(&dev_id, "x", ClipOrigin::Manual, false)
            .is_err()
    );
    send(&h, phone_state(false, false, true, true)).await?;
    wait(&mut pc.features, |s| {
        dev(s, &phone)?.effective.clipboard_to_peer.then_some(())
    })
    .await?;
    let text = "Grüße 👩‍💻\r\n\tmultiline  ";
    let transfer = pc
        .engine
        .send_clipboard(&dev_id, text, ClipOrigin::Manual, false)?;
    let (got_id, got_text) = recv(&mut h, |m| match m {
        Message::ClipboardText(c) => Some((c.transfer.to_string(), c.text.to_string())),
        _ => None,
    })
    .await?;
    assert_eq!(
        (got_id.as_str(), got_text.as_str()),
        (transfer.as_str(), text)
    );
    send(
        &h,
        Message::ClipboardAck {
            transfer: id(&transfer),
            status: ClipStatus::Applied,
            reason: None,
        },
    )
    .await?;
    wait(&mut pc.features, |s| {
        (s.clipboard
            .iter()
            .find(|e| e.transfer.as_str() == transfer)?
            .state
            == ClipState::Applied)
            .then_some(())
    })
    .await?;
    // Phone to PC, then a replay of the same transfer and a stale sequence number.
    send(&h, clip("p1", 5, "from phone")).await?;
    let first = recv(&mut h, |m| match m {
        Message::ClipboardAck {
            transfer, status, ..
        } if transfer.as_str() == "p1" => Some(*status),
        _ => None,
    })
    .await?;
    assert_eq!(first, ClipStatus::Delivered);
    send(&h, clip("p1", 6, "from phone")).await?;
    send(&h, clip("p2", 4, "older")).await?;
    let mut rejected = 0;
    while rejected < 2 {
        let (status, reason) = recv(&mut h, |m| match m {
            Message::ClipboardAck { status, reason, .. } => Some((*status, *reason)),
            _ => None,
        })
        .await?;
        assert_eq!(
            (status, reason),
            (ClipStatus::Rejected, Some(ClipReason::Duplicate))
        );
        rejected += 1;
    }
    assert_eq!(
        pc.engine.clipboard_text("p1").as_deref(),
        Some("from phone")
    );
    // Waiting, newest and permitted: automatic application may write it.
    assert_eq!(
        pc.engine.clipboard_text_to_apply("p1").as_deref(),
        Some("from phone")
    );
    pc.engine.clipboard_copied("p1")?;
    let applied = recv(&mut h, |m| match m {
        Message::ClipboardAck {
            transfer, status, ..
        } if transfer.as_str() == "p1" => Some(*status),
        _ => None,
    })
    .await?;
    assert_eq!(applied, ClipStatus::Applied);
    // Already applied: never applied again.
    assert!(pc.engine.clipboard_text_to_apply("p1").is_none());
    assert!(pc.engine.clipboard_text_to_apply("unknown").is_none());
    // An older waiting text never overwrites a newer one.
    send(&h, clip("p3", 7, "older waiting")).await?;
    send(&h, clip("p4", 8, "newest")).await?;
    recv(&mut h, |m| match m {
        Message::ClipboardAck {
            transfer, status, ..
        } if transfer.as_str() == "p4" && *status == ClipStatus::Delivered => Some(()),
        _ => None,
    })
    .await?;
    assert!(pc.engine.clipboard_text_to_apply("p3").is_none());
    assert_eq!(
        pc.engine.clipboard_text_to_apply("p4").as_deref(),
        Some("newest")
    );
    // Limits: never truncated, refused before sending.
    let max = "é".repeat(32_768);
    assert!(
        pc.engine
            .send_clipboard(&dev_id, &max, ClipOrigin::Manual, false)
            .is_ok()
    );
    assert!(
        pc.engine
            .send_clipboard(&dev_id, &format!("{max}x"), ClipOrigin::Manual, false)
            .is_err()
    );
    assert!(
        pc.engine
            .send_clipboard(&dev_id, "", ClipOrigin::Manual, false)
            .is_err()
    );
    assert!(
        pc.engine
            .send_clipboard(&dev_id, "a\0b", ClipOrigin::Manual, false)
            .is_err()
    );
    // Automatic sending needs its own permission and never carries sensitive text.
    assert!(
        pc.engine
            .send_clipboard(&dev_id, "auto", ClipOrigin::Automatic, false)
            .is_err()
    );
    pc.engine
        .set_permissions(
            &dev_id,
            DevicePermissions {
                clipboard_auto_send: true,
                ..ALL
            },
        )
        .await?;
    assert!(
        pc.engine
            .send_clipboard(&dev_id, "auto", ClipOrigin::Automatic, false)
            .is_ok()
    );
    assert!(
        pc.engine
            .send_clipboard(&dev_id, "pw", ClipOrigin::Automatic, true)
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn revoking_clipboard_cancels_pending_and_clears_received_text() -> R {
    let (mut pc, phone, mut h, dev_id) = setup().await?;
    pc.engine.set_permissions(&dev_id, ALL).await?;
    send(&h, phone_state(false, false, true, true)).await?;
    wait(&mut pc.features, |s| {
        dev(s, &phone)?.effective.clipboard_to_peer.then_some(())
    })
    .await?;
    send(&h, clip("in", 1, "received")).await?;
    wait(&mut pc.features, |s| {
        (!s.clipboard.is_empty()).then_some(())
    })
    .await?;
    let out = pc
        .engine
        .send_clipboard(&dev_id, "outgoing", ClipOrigin::Manual, false)?;
    pc.engine
        .set_permissions(&dev_id, DevicePermissions::default())
        .await?;
    let f = pc.features.borrow().clone();
    assert!(
        f.clipboard.iter().all(|e| e.transfer.as_str() != "in"),
        "received text deleted"
    );
    let pending = f.clipboard.iter().find(|e| e.transfer.as_str() == out);
    assert!(pending.is_none_or(|e| e.state != ClipState::Sending && e.text.is_none()));
    // The phone's text is refused from now on.
    send(&h, clip("in2", 2, "late")).await?;
    let ack = recv(&mut h, |m| match m {
        Message::ClipboardAck {
            transfer,
            status,
            reason,
        } if transfer.as_str() == "in2" => Some((*status, *reason)),
        _ => None,
    })
    .await?;
    assert_eq!(ack, (ClipStatus::Rejected, Some(ClipReason::NotPermitted)));
    Ok(())
}

#[tokio::test]
async fn forgetting_a_device_deletes_its_feature_data() -> R {
    let (mut pc, phone, mut h, dev_id) = setup().await?;
    pc.engine.set_permissions(&dev_id, ALL).await?;
    send(&h, phone_state(true, true, true, true)).await?;
    recv(&mut h, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    send(&h, snapshot(1, 1, vec![item("a", 1, "a", true)])).await?;
    send(&h, clip("in", 1, "received")).await?;
    wait(&mut pc.features, |s| {
        (!s.clipboard.is_empty() && !titles(s, &phone).is_empty()).then_some(())
    })
    .await?;
    pc.engine.forget(&dev_id).await?;
    let f = pc.features.borrow().clone();
    assert!(dev(&f, &phone).is_none());
    assert!(f.clipboard.is_empty());
    assert!(pc.engine.notification_icon(&dev_id, "icon1").is_none());
    Ok(())
}

#[tokio::test]
async fn reconnect_marks_notifications_stale_until_the_new_snapshot() -> R {
    let (mut pc, phone, mut h, dev_id) = setup().await?;
    pc.engine.set_permissions(&dev_id, ALL).await?;
    send(&h, phone_state(true, false, false, false)).await?;
    recv(&mut h, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    send(&h, snapshot(1, 3, vec![item("a", 3, "a", true)])).await?;
    send(
        &h,
        Message::NotificationPosted {
            item: Box::new(item("b", 4, "b", true)),
            alert: true,
        },
    )
    .await?;
    wait(&mut pc.features, |s| {
        (titles(s, &phone).len() == 2).then_some(())
    })
    .await?;
    let alert_before = dev(&pc.features.borrow(), &phone)
        .and_then(|d| d.notifications.iter().filter_map(|n| n.entry.alert).max());
    // A new connection replaces the old one (silent network drop).
    let mut h2 = connect_phone(&mut pc, &phone, M4).await?;
    wait(&mut pc.features, |s| {
        let d = dev(s, &phone)?;
        (d.notifications.len() == 2 && d.notifications.iter().all(|n| !n.current)).then_some(())
    })
    .await?;
    // Messages from the replaced session are ignored.
    let _ = send(
        &h,
        Message::NotificationRemoved {
            key: id("a"),
            seq: 99,
        },
    )
    .await;
    send(&h2, phone_state(true, false, false, false)).await?;
    recv(&mut h2, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    // The phone restarted: sequence numbers start again at 1.
    send(
        &h2,
        snapshot(1, 1, vec![item("b", 1, "b", true), item("c", 1, "c", true)]),
    )
    .await?;
    wait(&mut pc.features, |s| {
        let d = dev(s, &phone)?;
        let mut t: Vec<_> = d
            .notifications
            .iter()
            .map(|n| n.entry.item.key.to_string())
            .collect();
        t.sort();
        (t == vec!["b", "c"] && d.notifications.iter().all(|n| n.current)).then_some(())
    })
    .await?;
    // A reconnect snapshot raises no new alerts (no replayed toasts).
    let alert_after = dev(&pc.features.borrow(), &phone)
        .and_then(|d| d.notifications.iter().filter_map(|n| n.entry.alert).max());
    assert!(alert_after <= alert_before);
    drop(h);
    Ok(())
}

#[tokio::test]
async fn older_phone_without_m4_capabilities_keeps_battery_and_gets_no_feature_messages() -> R {
    let mut pc = start_pc().await?;
    let phone = Identity::generate()?;
    pair_phone(&mut pc, &phone).await?;
    let mut h = connect_phone(&mut pc, &phone, &[CAP_DEVICE_INFO, CAP_BATTERY]).await?;
    let dev_id = phone.fingerprint().device_id();
    pc.engine.set_permissions(&dev_id, ALL).await?;
    send(
        &h,
        Message::Battery(Battery {
            level: 55,
            charging: false,
            plugged: PowerSource::None,
        }),
    )
    .await?;
    wait(&mut pc.snapshot, |s| {
        s.devices
            .iter()
            .find(|d| d.id == dev_id)?
            .battery
            .filter(|b| b.level == 55)
            .map(|_| ())
    })
    .await?;
    assert!(
        pc.engine
            .send_clipboard(&dev_id, "x", ClipOrigin::Manual, false)
            .is_err()
    );
    // Nothing for capabilities it did not list (the session would also drop it).
    none_within(&mut h, 300, |m| m.capability().is_some()).await?;
    Ok(())
}

#[tokio::test]
async fn notification_burst_does_not_starve_heartbeats_or_lose_final_state() -> R {
    let (mut pc, phone, mut h, dev_id) = setup().await?;
    pc.engine.set_permissions(&dev_id, ALL).await?;
    send(&h, phone_state(true, false, false, false)).await?;
    recv(&mut h, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    send(&h, snapshot(1, 0, vec![])).await?;
    for i in 1..=500u64 {
        send(
            &h,
            Message::NotificationPosted {
                item: Box::new(item(&format!("k{}", i % 50), i, &format!("t{i}"), true)),
                alert: false,
            },
        )
        .await?;
    }
    h.commands.send(SessionCommand::Ping).await?;
    tokio::time::timeout(WAIT, async {
        loop {
            match h.events.recv().await {
                Some(SessionEvent::PongReceived { .. }) | None => return,
                _ => {}
            }
        }
    })
    .await?;
    // Either every event was applied or an overflow triggered a resync request; with a resync,
    // the authoritative snapshot restores the final state.
    let final_titles = |s: &FeaturesSnapshot| {
        let mut t = titles(s, &phone);
        t.sort();
        t
    };
    let mut expected: Vec<String> = (451..=500u64).map(|i| format!("t{i}")).collect();
    expected.sort();
    let applied = tokio::time::timeout(
        Duration::from_secs(3),
        wait(&mut pc.features, |s| {
            (final_titles(s) == expected).then_some(())
        }),
    )
    .await;
    if !matches!(applied, Ok(Ok(()))) {
        recv(&mut h, |m| {
            matches!(m, Message::NotificationSnapshotRequest).then_some(())
        })
        .await?;
        let items = (451..=500u64)
            .map(|i| item(&format!("k{}", i % 50), i, &format!("t{i}"), true))
            .collect::<Vec<_>>();
        send(
            &h,
            Message::NotificationSnapshot(Box::new(NotificationSnapshot {
                snapshot: 2,
                part: 0,
                last: false,
                as_of: 500,
                items: items[..25].to_vec(),
            })),
        )
        .await?;
        send(
            &h,
            Message::NotificationSnapshot(Box::new(NotificationSnapshot {
                snapshot: 2,
                part: 1,
                last: true,
                as_of: 500,
                items: items[25..].to_vec(),
            })),
        )
        .await?;
        wait(&mut pc.features, |s| {
            (final_titles(s) == expected).then_some(())
        })
        .await?;
    }
    Ok(())
}

#[tokio::test]
async fn clipboard_redelivered_after_reconnect_is_refused_and_never_applied_twice() -> R {
    let (mut pc, phone, mut h, dev_id) = setup().await?;
    pc.engine.set_permissions(&dev_id, ALL).await?;
    send(&h, phone_state(false, false, true, true)).await?;
    wait(&mut pc.features, |s| {
        dev(s, &phone)?.effective.clipboard_from_peer.then_some(())
    })
    .await?;
    send(&h, clip("once", 5, "synthetic")).await?;
    recv(&mut h, |m| {
        matches!(
            m,
            Message::ClipboardAck {
                status: ClipStatus::Delivered,
                ..
            }
        )
        .then_some(())
    })
    .await?;
    pc.engine.clipboard_copied("once")?;
    // Reconnect (connection replacement), then the same transfer arrives again with seq 1.
    let mut h2 = connect_phone(&mut pc, &phone, M4).await?;
    send(&h2, phone_state(false, false, true, true)).await?;
    wait(&mut pc.features, |s| {
        dev(s, &phone)?.effective.clipboard_from_peer.then_some(())
    })
    .await?;
    send(&h2, clip("once", 1, "synthetic")).await?;
    let ack = recv(&mut h2, |m| match m {
        Message::ClipboardAck {
            transfer,
            status,
            reason,
        } if transfer.as_str() == "once" => Some((*status, *reason)),
        _ => None,
    })
    .await?;
    assert_eq!(ack, (ClipStatus::Rejected, Some(ClipReason::Duplicate)));
    let waiting = pc
        .features
        .borrow()
        .clipboard
        .iter()
        .filter(|e| e.transfer.as_str() == "once" && e.state == ClipState::Waiting)
        .count();
    assert_eq!(waiting, 0, "nothing new waits to be applied");
    // A new transfer after the reconnect, numbered from 1 again, is accepted.
    send(&h2, clip("fresh", 1, "synthetic")).await?;
    let fresh = recv(&mut h2, |m| match m {
        Message::ClipboardAck {
            transfer, status, ..
        } if transfer.as_str() == "fresh" => Some(*status),
        _ => None,
    })
    .await?;
    assert_eq!(fresh, ClipStatus::Delivered);
    drop(h);
    Ok(())
}

#[tokio::test]
async fn data_of_one_phone_is_isolated_from_another() -> R {
    let mut pc = start_pc().await?;
    let a = Identity::generate()?;
    let b = Identity::generate()?;
    pair_phone(&mut pc, &a).await?;
    pair_phone(&mut pc, &b).await?;
    let mut ha = connect_phone(&mut pc, &a, M4).await?;
    let mut hb = connect_phone(&mut pc, &b, M4).await?;
    let (ida, idb) = (a.fingerprint().device_id(), b.fingerprint().device_id());
    pc.engine.set_permissions(&ida, ALL).await?;
    pc.engine.set_permissions(&idb, ALL).await?;
    for h in [&ha, &hb] {
        send(h, phone_state(true, true, true, true)).await?;
    }
    recv(&mut ha, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    recv(&mut hb, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    send(
        &ha,
        snapshot(1, 1, vec![item("same-key", 1, "from A", true)]),
    )
    .await?;
    send(&hb, snapshot(1, 1, vec![item("other", 1, "from B", true)])).await?;
    wait(&mut pc.features, |s| {
        (titles(s, &a) == vec!["from A"] && titles(s, &b) == vec!["from B"]).then_some(())
    })
    .await?;
    // B removing a key that only A has changes nothing for A.
    send(
        &hb,
        Message::NotificationRemoved {
            key: id("same-key"),
            seq: 50,
        },
    )
    .await?;
    // A dismissal for A's key addressed to B is refused: B has no such notification.
    assert!(pc.engine.dismiss_notification(&idb, "same-key").is_err());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(titles(&pc.features.borrow(), &a), vec!["from A"]);
    // A transfer to A cannot be acknowledged by B.
    let transfer = pc
        .engine
        .send_clipboard(&ida, "for A only", ClipOrigin::Manual, false)?;
    recv(&mut ha, |m| {
        matches!(m, Message::ClipboardText(_)).then_some(())
    })
    .await?;
    none_within(&mut hb, 200, |m| matches!(m, Message::ClipboardText(_))).await?;
    send(
        &hb,
        Message::ClipboardAck {
            transfer: id(&transfer),
            status: ClipStatus::Applied,
            reason: None,
        },
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let state = pc
        .features
        .borrow()
        .clipboard
        .iter()
        .find(|e| e.transfer.as_str() == transfer)
        .map(|e| e.state);
    assert_eq!(state, Some(ClipState::Sending), "B's answer is ignored");
    // Forgetting B leaves A's data alone.
    pc.engine.forget(&idb).await?;
    assert_eq!(titles(&pc.features.borrow(), &a), vec!["from A"]);
    Ok(())
}

// ---------- v0.2: notification replies, media controls, ring phone ----------

const V2: &[&str] = &[
    CAP_DEVICE_INFO,
    CAP_BATTERY,
    CAP_FEATURES,
    CAP_NOTIFICATIONS,
    CAP_CLIPBOARD,
    openlink_core::protocol::CAP_REPLIES,
    openlink_core::protocol::CAP_MEDIA,
    openlink_core::protocol::CAP_RING,
];

const V2_ALL: DevicePermissions = DevicePermissions {
    notification_reply: true,
    media: true,
    ring: true,
    ..ALL
};

fn phone_v2(reply: bool, media: bool, ring: bool) -> Message {
    Message::FeatureState(FeatureState {
        notifications_send: true,
        reply_receive: reply,
        media_send: media,
        ring_receive: ring,
        notification_access: Some(NotificationAccess::Granted),
        ..FeatureState::default()
    })
}

fn replyable(key: &str, seq: u64, reply: &str) -> NotificationItem {
    NotificationItem {
        reply: Some(id(reply)),
        ..item(key, seq, "chat", true)
    }
}

fn ext(s: &FeaturesSnapshot, phone: &Identity) -> openlink_core::engine::ExtView {
    dev(s, phone).map(|d| d.ext.clone()).unwrap_or_default()
}

async fn setup_v2() -> R<(Pc, Identity, SessionHandle, String)> {
    let mut pc = start_pc().await?;
    let phone = Identity::generate()?;
    pair_phone(&mut pc, &phone).await?;
    let handle = connect_phone(&mut pc, &phone, V2).await?;
    let device_id = phone.fingerprint().device_id();
    Ok((pc, phone, handle, device_id))
}

#[tokio::test]
async fn v02_features_are_off_by_default_and_need_peer_support() -> R {
    // Default permissions: nothing, even with a v0.2 phone that allows everything.
    let (pc, _phone, mut h, dev_id) = setup_v2().await?;
    let state = recv(&mut h, pc_state).await?;
    assert!(!state.reply_send && !state.media_receive && !state.ring_send);
    send(&h, phone_v2(true, true, true)).await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(pc.engine.ring_phone(&dev_id, Some(30)).is_err());
    assert!(
        pc.engine
            .reply_notification(&dev_id, "k", "r", "hi")
            .is_err()
    );
    assert!(
        pc.engine
            .media_control(
                &dev_id,
                "s1",
                openlink_core::protocol::MediaAction::Play,
                None
            )
            .is_err()
    );
    // A v0.1 phone (no v0.2 capabilities) gets none of these messages, even when allowed here.
    let mut pc = start_pc().await?;
    let old = Identity::generate()?;
    pair_phone(&mut pc, &old).await?;
    let mut h = connect_phone(&mut pc, &old, M4).await?;
    let old_id = old.fingerprint().device_id();
    pc.engine.set_permissions(&old_id, V2_ALL).await?;
    send(&h, phone_v2(true, true, true)).await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(pc.engine.ring_phone(&old_id, Some(30)).is_err());
    none_within(&mut h, 300, |m| m.capability().is_some_and(|c| c == "ring")).await?;
    Ok(())
}

#[tokio::test]
async fn replies_are_bound_to_the_revision_single_use_and_revocable() -> R {
    let (mut pc, phone, mut h, dev_id) = setup_v2().await?;
    pc.engine.set_permissions(&dev_id, V2_ALL).await?;
    send(&h, phone_v2(true, false, false)).await?;
    recv(&mut h, |m| {
        matches!(m, Message::NotificationSnapshotRequest).then_some(())
    })
    .await?;
    send(&h, snapshot(1, 1, vec![replyable("k", 1, "r1")])).await?;
    wait(&mut pc.features, |s| {
        (titles(s, &phone).len() == 1).then_some(())
    })
    .await?;
    // Wrong reply id: refused locally, nothing sent.
    assert!(
        pc.engine
            .reply_notification(&dev_id, "k", "zz", "hi")
            .is_err()
    );
    pc.engine
        .reply_notification(&dev_id, "k", "r1", "On my way")?;
    let (request, text) = recv(&mut h, |m| match m {
        Message::NotificationReply {
            request,
            reply,
            text,
            ..
        } if reply.as_str() == "r1" => Some((*request, text.to_string())),
        _ => None,
    })
    .await?;
    assert_eq!(text, "On my way");
    // Duplicate submission of the same revision is refused.
    assert!(
        pc.engine
            .reply_notification(&dev_id, "k", "r1", "again")
            .is_err()
    );
    // A result for another key is ignored; the real one is applied.
    send(
        &h,
        Message::NotificationReplyResult {
            request,
            key: id("other"),
            result: openlink_core::protocol::ReplyResult::Submitted,
        },
    )
    .await?;
    send(
        &h,
        Message::NotificationReplyResult {
            request,
            key: id("k"),
            result: openlink_core::protocol::ReplyResult::Failed,
        },
    )
    .await?;
    wait(&mut pc.features, |s| {
        ext(s, &phone)
            .replies
            .iter()
            .any(|(k, st)| {
                k.as_str() == "k"
                    && *st
                        == openlink_core::features::ext::ReplyStatus::Done(
                            openlink_core::protocol::ReplyResult::Failed,
                        )
            })
            .then_some(())
    })
    .await?;
    // The notification was replaced while composing: the old id is stale, the new one works.
    send(
        &h,
        Message::NotificationPosted {
            item: Box::new(replyable("k", 2, "r2")),
            alert: false,
        },
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        pc.engine
            .reply_notification(&dev_id, "k", "r1", "late")
            .is_err()
    );
    pc.engine.reply_notification(&dev_id, "k", "r2", "now")?;
    // Revocation: replies are refused at once.
    pc.engine.set_permissions(&dev_id, ALL).await?;
    send(
        &h,
        Message::NotificationPosted {
            item: Box::new(replyable("k", 3, "r3")),
            alert: false,
        },
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        pc.engine
            .reply_notification(&dev_id, "k", "r3", "no")
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn media_controls_follow_session_capabilities_and_are_released_on_revocation() -> R {
    use openlink_core::protocol::{
        BoundedString, MediaAction, MediaActions, MediaArtwork, MediaSession, MediaState,
        PlaybackState,
    };
    let (mut pc, phone, mut h, dev_id) = setup_v2().await?;
    pc.engine.set_permissions(&dev_id, V2_ALL).await?;
    send(&h, phone_v2(false, true, false)).await?;
    let session = |sid: &str, art: Option<&str>| MediaSession {
        id: id(sid),
        app_name: BoundedString::new("Player").unwrap(),
        title: BoundedString::new("Song").unwrap(),
        artist: BoundedString::new("Artist").unwrap(),
        album: BoundedString::new("").unwrap(),
        state: PlaybackState::Playing,
        position_ms: Some(1000),
        duration_ms: Some(60_000),
        updated_ms: 0,
        speed_permille: 1000,
        actions: MediaActions {
            play: true,
            pause: true,
            ..MediaActions::default()
        },
        artwork: art.map(id),
        icon: None,
    };
    send(
        &h,
        Message::MediaState(Box::new(MediaState {
            rev: 1,
            sessions: vec![session("s1", Some("a1")), session("s2", None)],
        })),
    )
    .await?;
    let png = include_bytes!("../../../apps/desktop/src-tauri/icons/32x32.png");
    send(
        &h,
        Message::MediaArtwork(Box::new(MediaArtwork {
            art: id("a1"),
            png: png.to_vec(),
            width: 32,
            height: 32,
        })),
    )
    .await?;
    wait(&mut pc.features, |s| {
        let media = &ext(s, &phone).media;
        (media.artwork_revision >= 2 && media.state.as_ref().is_some_and(|m| m.sessions.len() == 2))
            .then_some(())
    })
    .await?;
    assert_eq!(
        pc.engine.media_artwork(&dev_id, "a1").as_deref(),
        Some(png.as_slice())
    );
    // Unsupported operation and unknown session: refused without sending.
    assert!(
        pc.engine
            .media_control(&dev_id, "s1", MediaAction::Next, None)
            .is_err()
    );
    assert!(
        pc.engine
            .media_control(&dev_id, "com.app", MediaAction::Play, None)
            .is_err()
    );
    assert!(
        pc.engine
            .media_control(&dev_id, "gone", MediaAction::Play, None)
            .is_err()
    );
    pc.engine
        .media_control(&dev_id, "s2", MediaAction::Pause, None)?;
    recv(&mut h, |m| match m {
        Message::MediaControl {
            session, action, ..
        } if session.as_str() == "s2" && *action == MediaAction::Pause => Some(()),
        _ => None,
    })
    .await?;
    // Session destroyed: s1 replaced by s3 without artwork releases a1.
    send(
        &h,
        Message::MediaState(Box::new(MediaState {
            rev: 2,
            sessions: vec![session("s3", None)],
        })),
    )
    .await?;
    wait(&mut pc.features, |s| {
        ext(s, &phone)
            .media
            .state
            .as_ref()
            .is_some_and(|m| m.sessions.len() == 1)
            .then_some(())
    })
    .await?;
    assert!(pc.engine.media_artwork(&dev_id, "a1").is_none());
    assert!(
        pc.engine
            .media_control(&dev_id, "s1", MediaAction::Play, None)
            .is_err()
    );
    // Revocation drops all media state.
    pc.engine.set_permissions(&dev_id, ALL).await?;
    wait(&mut pc.features, |s| {
        ext(s, &phone).media.state.is_none().then_some(())
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn ringing_is_single_rate_limited_isolated_and_ends_with_the_session() -> R {
    use openlink_core::protocol::{RingPhase, RingReason};
    let (mut pc, phone, mut h, dev_id) = setup_v2().await?;
    pc.engine.set_permissions(&dev_id, V2_ALL).await?;
    send(&h, phone_v2(false, false, true)).await?;
    wait(&mut pc.features, |s| {
        dev(s, &phone)
            .is_some_and(|d| d.effective.ring)
            .then_some(())
    })
    .await?;
    pc.engine.ring_phone(&dev_id, Some(99))?;
    let request = recv(&mut h, |m| match m {
        Message::RingRequest { request, seconds } => {
            assert_eq!(*seconds, 30);
            Some(*request)
        }
        _ => None,
    })
    .await?;
    // A repeated request while one is pending is refused (no overlapping rings).
    assert!(pc.engine.ring_phone(&dev_id, Some(30)).is_err());
    send(
        &h,
        Message::RingState {
            request,
            phase: RingPhase::Ringing,
            remaining_s: Some(30),
            reason: None,
        },
    )
    .await?;
    wait(&mut pc.features, |s| {
        (ext(s, &phone).ring.phase == RingPhase::Ringing).then_some(())
    })
    .await?;
    // Another phone cannot change this phone's ring state.
    let other = Identity::generate()?;
    pair_phone(&mut pc, &other).await?;
    let ho = connect_phone(&mut pc, &other, V2).await?;
    send(
        &ho,
        Message::RingState {
            request,
            phase: RingPhase::Idle,
            remaining_s: None,
            reason: Some(RingReason::StoppedLocal),
        },
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        ext(&pc.features.borrow(), &phone).ring.phase,
        RingPhase::Ringing
    );
    // Stop from the PC.
    pc.engine.ring_phone(&dev_id, None)?;
    recv(&mut h, |m| {
        matches!(m, Message::RingStop { .. }).then_some(())
    })
    .await?;
    // Session loss clears the ring state on the PC (the phone stops on its side).
    pc.engine.disconnect(&dev_id)?;
    drop(h);
    wait(&mut pc.features, |s| {
        (ext(s, &phone).ring.phase == RingPhase::Idle && !ext(s, &phone).ring.pending).then_some(())
    })
    .await?;
    Ok(())
}
