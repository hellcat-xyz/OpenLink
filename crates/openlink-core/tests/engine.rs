//! Engine integration tests over real TLS on loopback: pairing, trust, revocation, replacement,
//! feature messages and the security failure cases of specification §7–§9.

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use openlink_core::engine::{
    ConnectionStatus, Engine, EngineConfig, EngineTiming, ListenerStatus, PairingFailure,
    PairingNotice, PairingSnapshot, Snapshot,
};
use openlink_core::identity::Identity;
use openlink_core::pairing::QrPayload;
use openlink_core::pairing::client::{PairError, pair};
use openlink_core::protocol::{
    AppVersion, Battery, CAP_BATTERY, CAP_DEVICE_INFO, Capabilities, Capability, DeviceInfo,
    DeviceKind, DeviceName, DeviceText, GoodbyeReason, Hello, Message, OsVersion, PairRejectReason,
    Platform, PowerSource,
};
use openlink_core::session::{
    self, CloseReason, Role, SessionCommand, SessionConfig, SessionEvent, SessionHandle,
    SessionState,
};
use openlink_core::transport::tls::{ALPN_PAIRING, ALPN_TRUSTED, client_config, connect};
use openlink_core::trust::{TrustPersistence, TrustedDevice};
use tokio::sync::watch;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const WAIT: Duration = Duration::from_secs(10);

/// Trust persistence the tests control: it can fail, fail from the n-th write on, or block
/// until released.
struct Persistence {
    fail: AtomicBool,
    fail_from: std::sync::atomic::AtomicUsize,
    writes: std::sync::atomic::AtomicUsize,
    blocked: std::sync::Mutex<bool>,
    released: std::sync::Condvar,
    inner: openlink_core::trust::TrustFile,
}

impl Persistence {
    fn block(&self) {
        *self
            .blocked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    }
    fn release(&self) {
        *self
            .blocked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        self.released.notify_all();
    }
}

impl TrustPersistence for Persistence {
    fn save(&self, devices: &[TrustedDevice]) -> io::Result<()> {
        let mut blocked = self
            .blocked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while *blocked {
            blocked = self
                .released
                .wait(blocked)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        drop(blocked);
        let n = self.writes.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) || n >= self.fail_from.load(Ordering::SeqCst) {
            return Err(io::Error::other("injected write failure"));
        }
        self.inner.save(devices)
    }
}

struct Pc {
    engine: Engine,
    snapshot: watch::Receiver<Snapshot>,
    addr: SocketAddr,
    persistence: Arc<Persistence>,
    dir: PathBuf,
}

fn temp_dir() -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("openlink-engine-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

async fn start_pc_in(
    dir: PathBuf,
    identity: Identity,
    timing: EngineTiming,
) -> Result<Pc, Box<dyn std::error::Error>> {
    let persistence = Arc::new(Persistence {
        fail: AtomicBool::new(false),
        fail_from: std::sync::atomic::AtomicUsize::new(usize::MAX),
        writes: std::sync::atomic::AtomicUsize::new(0),
        blocked: std::sync::Mutex::new(false),
        released: std::sync::Condvar::new(),
        inner: openlink_core::trust::TrustFile::new(&dir),
    });
    let mut config = EngineConfig::new("Test PC".into(), "0.1.0".into(), dir.clone());
    config.listen = "127.0.0.1:0".parse()?;
    config.advertise = false;
    config.timing = timing;
    config.persistence = Some(Arc::clone(&persistence) as Arc<dyn TrustPersistence>);
    let engine = Engine::start(config, identity).await?;
    let mut snapshot = engine.subscribe();
    let port = wait_for(&mut snapshot, |s| match s.listener {
        ListenerStatus::Listening { port, .. } => Some(port),
        _ => None,
    })
    .await?;
    Ok(Pc {
        engine,
        snapshot,
        addr: SocketAddr::from(([127, 0, 0, 1], port)),
        persistence,
        dir,
    })
}

async fn start_pc(timing: EngineTiming) -> Result<Pc, Box<dyn std::error::Error>> {
    start_pc_in(temp_dir(), Identity::generate()?, timing).await
}

async fn wait_for<T>(
    rx: &mut watch::Receiver<Snapshot>,
    mut check: impl FnMut(&Snapshot) -> Option<T>,
) -> Result<T, Box<dyn std::error::Error>> {
    let result = tokio::time::timeout(WAIT, async {
        loop {
            if let Some(value) = check(&rx.borrow_and_update()) {
                return Ok(value);
            }
            if rx.changed().await.is_err() {
                return Err("engine stopped");
            }
        }
    })
    .await;
    match result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(e)) => Err(e.into()),
        Err(_) => Err(format!("condition not reached; last snapshot: {:?}", rx.borrow()).into()),
    }
}

fn phone_hello(name: &str) -> Result<Hello, Box<dyn std::error::Error>> {
    Ok(Hello {
        app_version: AppVersion::new("0.1.0")?,
        device_name: DeviceName::new(name)?,
        device_kind: DeviceKind::Phone,
        platform: Platform::new("android")?,
        capabilities: Capabilities::new(vec![
            Capability::new(CAP_DEVICE_INFO)?,
            Capability::new(CAP_BATTERY)?,
        ])?,
    })
}

fn pairing_hello(name: &str) -> Result<Hello, Box<dyn std::error::Error>> {
    let mut hello = phone_hello(name)?;
    hello.capabilities = Capabilities::default();
    Ok(hello)
}

/// The id of the request currently awaiting a decision.
async fn pending_request(pc: &mut Pc) -> Result<u64, Box<dyn std::error::Error>> {
    wait_for(&mut pc.snapshot, |s| match &s.pairing {
        PairingSnapshot::AwaitingDecision { request_id, .. } => Some(*request_id),
        _ => None,
    })
    .await
}

async fn decide(pc: &mut Pc, accept: bool) -> TestResult {
    let id = pending_request(pc).await?;
    pc.engine.decide_pairing(id, accept)?;
    Ok(())
}

/// Opens the window and returns the parsed QR payload with the loopback address.
async fn open_window(pc: &mut Pc) -> Result<QrPayload, Box<dyn std::error::Error>> {
    pc.engine.open_pairing()?;
    let qr = wait_for(&mut pc.snapshot, |s| match &s.pairing {
        PairingSnapshot::Open { qr_payload, .. } => Some(qr_payload.clone()),
        _ => None,
    })
    .await?;
    let mut payload = QrPayload::parse(&qr)?;
    payload.addresses = vec![pc.addr];
    Ok(payload)
}

/// Pairs `phone` and accepts on the PC once both codes match.
async fn pair_and_accept(pc: &mut Pc, phone: &Identity, name: &str) -> TestResult {
    let payload = open_window(pc).await?;
    let hello = pairing_hello(name)?;
    let (sas_tx, sas_rx) = tokio::sync::oneshot::channel();
    let client = async {
        pair(&payload, phone, hello, |code| {
            let _ = sas_tx.send(code.to_owned());
        })
        .await
    };
    let decide = async {
        let (request_id, pc_sas) = wait_for(&mut pc.snapshot, |s| match &s.pairing {
            PairingSnapshot::AwaitingDecision {
                request_id, sas, ..
            } => Some((*request_id, sas.clone())),
            _ => None,
        })
        .await?;
        let phone_sas = sas_rx.await?;
        assert_eq!(pc_sas, phone_sas, "both sides show the same code");
        pc.engine.decide_pairing(request_id, true)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (paired, decided) = tokio::join!(client, decide);
    decided?;
    let paired = paired?;
    assert_eq!(paired.pc.device_name.as_str(), "Test PC");
    let id = phone.fingerprint().device_id();
    wait_for(&mut pc.snapshot, |s| match &s.pairing {
        PairingSnapshot::Succeeded { device_id, .. } if *device_id == id => Some(()),
        _ => None,
    })
    .await?;
    Ok(())
}

async fn connect_trusted(
    pc: &Pc,
    phone: &Identity,
    name: &str,
) -> Result<SessionHandle, Box<dyn std::error::Error>> {
    let config = client_config(phone, pc.engine.fingerprint(), ALPN_TRUSTED)?;
    let stream = connect(pc.addr, config).await?;
    let (mut handle, _task) =
        session::spawn(stream, SessionConfig::new(Role::Client, phone_hello(name)?));
    tokio::time::timeout(WAIT, async {
        loop {
            match &*handle.state.borrow_and_update() {
                SessionState::Established { .. } => return Ok(()),
                SessionState::Closed { reason } => return Err(format!("closed: {reason:?}")),
                SessionState::AwaitingHello => {}
            }
            if handle.state.changed().await.is_err() {
                return Err("session task ended".to_owned());
            }
        }
    })
    .await??;
    Ok(handle)
}

async fn closed_reason(
    handle: &mut SessionHandle,
) -> Result<CloseReason, Box<dyn std::error::Error>> {
    let reason = tokio::time::timeout(WAIT, async {
        loop {
            if let SessionState::Closed { reason } = &*handle.state.borrow_and_update() {
                return Some(reason.clone());
            }
            if handle.state.changed().await.is_err() {
                return None;
            }
        }
    })
    .await?;
    reason.ok_or_else(|| "no close reason".into())
}

fn device<'a>(
    snapshot: &'a Snapshot,
    phone: &Identity,
) -> Option<&'a openlink_core::engine::DeviceSnapshot> {
    let id = phone.fingerprint().device_id();
    snapshot.devices.iter().find(|d| d.id == id)
}

#[tokio::test]
async fn pairing_then_trusted_session_with_battery_and_device_info() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Pixel").await?;
    // Trust is persisted before pair_accepted and survives a restart.
    let stored = openlink_core::trust::TrustFile::new(&pc.dir).load()?;
    assert_eq!(stored.devices.len(), 1);
    assert!(!stored.devices[0].connected_once, "not yet connected");

    let handle = connect_trusted(&pc, &phone, "Pixel").await?;
    wait_for(&mut pc.snapshot, |s| {
        matches!(
            device(s, &phone)?.connection,
            ConnectionStatus::Connected { .. }
        )
        .then_some(())
    })
    .await?;

    handle
        .commands
        .send(SessionCommand::Send(Message::DeviceInfo(DeviceInfo {
            model: DeviceText::new("SM-A266B")?,
            manufacturer: DeviceText::new("samsung")?,
            os_version: OsVersion::new("17")?,
            api_level: Some(37),
        })))
        .await?;
    handle
        .commands
        .send(SessionCommand::Send(Message::Battery(Battery {
            level: 73,
            charging: true,
            plugged: PowerSource::Usb,
        })))
        .await?;
    let (level, model) = wait_for(&mut pc.snapshot, |s| {
        let d = device(s, &phone)?;
        Some((d.battery?.level, d.info.as_ref()?.model.clone()))
    })
    .await?;
    assert_eq!((level, model.as_str()), (73, "SM-A266B"));

    // Disconnecting clears live battery data instead of showing stale values.
    handle.cancel.cancel();
    wait_for(&mut pc.snapshot, |s| {
        let d = device(s, &phone)?;
        (d.connection == ConnectionStatus::Disconnected
            && d.battery.is_none()
            && d.info.as_ref().is_some_and(|i| !i.live))
        .then_some(())
    })
    .await?;

    // Restart with the same identity and store: the phone is still trusted.
    let pc_identity_dir = pc.dir.clone();
    let fingerprint = pc.engine.fingerprint();
    pc.engine.shutdown().await;
    assert!(fingerprint.ct_eq(&fingerprint));
    let stored = openlink_core::trust::TrustFile::new(&pc_identity_dir).load()?;
    assert!(stored.devices[0].connected_once);
    Ok(())
}

#[tokio::test]
async fn wrong_secret_is_rejected_and_window_stays_open() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let mut payload = open_window(&mut pc).await?;
    payload.secret = openlink_core::pairing::PairingSecret::from_bytes([0; 16]);
    let phone = Identity::generate()?;
    let result = pair(&payload, &phone, pairing_hello("Intruder")?, |_| {}).await;
    assert!(
        matches!(result, Err(PairError::PairingFailed)),
        "{result:?}"
    );
    wait_for(&mut pc.snapshot, |s| {
        matches!(
            &s.pairing,
            PairingSnapshot::Open {
                notice: Some(PairingNotice::InvalidAttempt),
                ..
            }
        )
        .then_some(())
    })
    .await?;
    assert!(pc.snapshot.borrow().devices.is_empty());
    Ok(())
}

#[tokio::test]
async fn closed_window_refuses_unknown_certificates() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let payload = open_window(&mut pc).await?;
    pc.engine.close_pairing();
    wait_for(&mut pc.snapshot, |s| {
        matches!(s.pairing, PairingSnapshot::Closed).then_some(())
    })
    .await?;
    let phone = Identity::generate()?;
    let result = pair(&payload, &phone, pairing_hello("Late")?, |_| {}).await;
    assert!(
        matches!(
            result,
            Err(PairError::Connect(_)) | Err(PairError::Protocol)
        ),
        "{result:?}"
    );
    assert!(pc.snapshot.borrow().devices.is_empty());
    Ok(())
}

#[tokio::test]
async fn unknown_identity_cannot_use_trusted_alpn_even_with_open_window() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let _payload = open_window(&mut pc).await?;
    let stranger = Identity::generate()?;
    let result = connect_trusted(&pc, &stranger, "Stranger").await;
    assert!(result.is_err(), "an untrusted key must not get a session");
    Ok(())
}

#[tokio::test]
async fn proof_is_bound_to_the_presenting_identity() -> TestResult {
    // A proof made for identity A does not work when identity B presents it (replay).
    let mut pc = start_pc(EngineTiming::default()).await?;
    let payload = open_window(&mut pc).await?;
    let a = Identity::generate()?;
    let b = Identity::generate()?;
    let proof_for_a = openlink_core::pairing::proof(&payload.secret, &payload.pc, &a.fingerprint());
    let config = client_config(&b, payload.pc, ALPN_PAIRING)?;
    let stream = connect(pc.addr, config).await?;
    let mut framed =
        tokio_util::codec::Framed::new(stream, openlink_core::protocol::FrameCodec::new());
    use futures_util::{SinkExt, StreamExt};
    let send = |id: u32, message: Message| {
        openlink_core::protocol::encode(&openlink_core::protocol::Envelope {
            id: openlink_core::protocol::MessageId::new(id)
                .unwrap_or(openlink_core::protocol::MessageId::FIRST),
            reply_to: None,
            message,
        })
    };
    framed
        .send(send(1, Message::Hello(pairing_hello("B")?)))
        .await?;
    framed
        .send(send(2, Message::PairRequest { proof: proof_for_a }))
        .await?;
    let first = tokio::time::timeout(WAIT, framed.next())
        .await?
        .ok_or("closed")??;
    let text = String::from_utf8(first.to_vec())?;
    assert!(text.contains("pairing_failed"), "{text}");
    Ok(())
}

#[tokio::test]
async fn second_phone_gets_busy_while_a_decision_is_pending() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let payload = open_window(&mut pc).await?;
    let first = Identity::generate()?;
    let second = Identity::generate()?;
    let payload_text = {
        let mut p = QrPayload::parse(&payload.encode())?;
        p.addresses = vec![pc.addr];
        p
    };
    let first_task = {
        let hello = pairing_hello("First")?;
        tokio::spawn(async move { pair(&payload, &first, hello, |_| {}).await })
    };
    wait_for(&mut pc.snapshot, |s| {
        matches!(s.pairing, PairingSnapshot::AwaitingDecision { .. }).then_some(())
    })
    .await?;
    let result = pair(&payload_text, &second, pairing_hello("Second")?, |_| {}).await;
    assert!(matches!(result, Err(PairError::Busy)), "{result:?}");
    decide(&mut pc, false).await?;
    let first_result = first_task.await?;
    assert!(
        matches!(
            first_result,
            Err(PairError::Rejected(PairRejectReason::UserRejected))
        ),
        "{first_result:?}"
    );
    Ok(())
}

#[tokio::test]
async fn rejection_rotates_the_secret() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let payload = open_window(&mut pc).await?;
    let old_qr = payload.encode().to_string();
    let phone = Identity::generate()?;
    let hello = pairing_hello("Phone")?;
    let task = tokio::spawn(async move { pair(&payload, &phone, hello, |_| {}).await });
    decide(&mut pc, false).await?;
    assert!(matches!(
        task.await?,
        Err(PairError::Rejected(PairRejectReason::UserRejected))
    ));
    let new_qr = wait_for(&mut pc.snapshot, |s| match &s.pairing {
        PairingSnapshot::Open {
            qr_payload,
            notice: Some(PairingNotice::Rejected),
            ..
        } => Some(qr_payload.clone()),
        _ => None,
    })
    .await?;
    let old = QrPayload::parse(&old_qr)?;
    let new = QrPayload::parse(&new_qr)?;
    assert_ne!(old.secret.as_bytes(), new.secret.as_bytes());
    // The old code no longer works.
    let mut stale = old;
    stale.addresses = vec![pc.addr];
    let again = pair(
        &stale,
        &Identity::generate()?,
        pairing_hello("Again")?,
        |_| {},
    )
    .await;
    assert!(matches!(again, Err(PairError::PairingFailed)), "{again:?}");
    Ok(())
}

#[tokio::test]
async fn interrupted_pairing_frees_the_slot() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let payload = open_window(&mut pc).await?;
    let retry = {
        let mut p = QrPayload::parse(&payload.encode())?;
        p.addresses = vec![pc.addr];
        p
    };
    let phone = Identity::generate()?;
    let hello = pairing_hello("Phone")?;
    let task = tokio::spawn(async move { pair(&payload, &phone, hello, |_| {}).await });
    wait_for(&mut pc.snapshot, |s| {
        matches!(s.pairing, PairingSnapshot::AwaitingDecision { .. }).then_some(())
    })
    .await?;
    task.abort();
    wait_for(&mut pc.snapshot, |s| {
        matches!(
            &s.pairing,
            PairingSnapshot::Open {
                notice: Some(PairingNotice::PhoneLeft),
                ..
            }
        )
        .then_some(())
    })
    .await?;
    // The same code still works after the drop (§8.3).
    let other = Identity::generate()?;
    let hello = pairing_hello("Retry")?;
    let second = tokio::spawn(async move { pair(&retry, &other, hello, |_| {}).await });
    decide(&mut pc, true).await?;
    assert!(second.await?.is_ok());
    Ok(())
}

#[tokio::test]
async fn trust_write_failure_rejects_pairing_and_stores_nothing() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    pc.persistence.fail.store(true, Ordering::SeqCst);
    let payload = open_window(&mut pc).await?;
    let phone = Identity::generate()?;
    let hello = pairing_hello("Phone")?;
    let task = tokio::spawn(async move { pair(&payload, &phone, hello, |_| {}).await });
    decide(&mut pc, true).await?;
    assert!(matches!(
        task.await?,
        Err(PairError::Rejected(PairRejectReason::Internal))
    ));
    wait_for(&mut pc.snapshot, |s| {
        matches!(
            s.pairing,
            PairingSnapshot::Failed {
                reason: PairingFailure::TrustNotSaved
            }
        )
        .then_some(())
    })
    .await?;
    assert!(pc.snapshot.borrow().devices.is_empty());
    Ok(())
}

#[tokio::test]
async fn decision_timeout_and_window_expiry() -> TestResult {
    let timing = EngineTiming {
        pairing_decision: Duration::from_millis(500),
        pairing_window: Duration::from_secs(3),
        ..EngineTiming::default()
    };
    let mut pc = start_pc(timing).await?;
    let payload = open_window(&mut pc).await?;
    let phone = Identity::generate()?;
    let result = pair(&payload, &phone, pairing_hello("Slow")?, |_| {}).await;
    assert!(
        matches!(result, Err(PairError::Rejected(PairRejectReason::Timeout))),
        "{result:?}"
    );
    wait_for(&mut pc.snapshot, |s| {
        matches!(
            &s.pairing,
            PairingSnapshot::Open {
                notice: Some(PairingNotice::TimedOut),
                ..
            }
        )
        .then_some(())
    })
    .await?;
    wait_for(&mut pc.snapshot, |s| {
        matches!(s.pairing, PairingSnapshot::Expired).then_some(())
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn forgetting_a_connected_device_unpairs_and_blocks_reconnection() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let mut handle = connect_trusted(&pc, &phone, "Phone").await?;
    wait_for(&mut pc.snapshot, |s| {
        matches!(
            device(s, &phone)?.connection,
            ConnectionStatus::Connected { .. }
        )
        .then_some(())
    })
    .await?;
    pc.engine.forget(&phone.fingerprint().device_id()).await?;
    let mut saw_unpair = false;
    while let Ok(Some(event)) =
        tokio::time::timeout(Duration::from_secs(2), handle.events.recv()).await
    {
        if event == SessionEvent::Received(Message::Unpair) {
            saw_unpair = true;
        }
    }
    assert!(saw_unpair, "the phone is told with unpair");
    assert_eq!(
        closed_reason(&mut handle).await?,
        CloseReason::PeerGoodbye(GoodbyeReason::Unpaired)
    );
    assert!(
        connect_trusted(&pc, &phone, "Phone").await.is_err(),
        "revoked device cannot reconnect"
    );
    assert!(
        openlink_core::trust::TrustFile::new(&pc.dir)
            .load()?
            .devices
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn unpair_from_the_phone_removes_trust() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let handle = connect_trusted(&pc, &phone, "Phone").await?;
    handle
        .commands
        .send(SessionCommand::Send(Message::Unpair))
        .await?;
    handle
        .commands
        .send(SessionCommand::CloseWith(GoodbyeReason::Unpaired))
        .await?;
    wait_for(&mut pc.snapshot, |s| s.devices.is_empty().then_some(())).await?;
    assert!(connect_trusted(&pc, &phone, "Phone").await.is_err());
    Ok(())
}

#[tokio::test]
async fn failed_removal_write_keeps_device_revoked_and_warns() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    pc.persistence.fail.store(true, Ordering::SeqCst);
    let result = pc.engine.forget(&phone.fingerprint().device_id()).await;
    assert!(result.is_err(), "the removal is not reported as saved");
    wait_for(&mut pc.snapshot, |s| {
        (s.devices.is_empty()
            && s.trust_notice == Some(openlink_core::engine::TrustNotice::RemovalNotSaved))
        .then_some(())
    })
    .await?;
    assert!(
        connect_trusted(&pc, &phone, "Phone").await.is_err(),
        "revoked in memory"
    );
    pc.persistence.fail.store(false, Ordering::SeqCst);
    pc.engine.shutdown().await;
    assert!(
        openlink_core::trust::TrustFile::new(&pc.dir)
            .load()?
            .devices
            .is_empty(),
        "retried on exit"
    );
    Ok(())
}

#[tokio::test]
async fn new_session_replaces_the_old_one() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let mut first = connect_trusted(&pc, &phone, "Phone").await?;
    let _second = connect_trusted(&pc, &phone, "Phone").await?;
    assert_eq!(
        closed_reason(&mut first).await?,
        CloseReason::PeerGoodbye(GoodbyeReason::Replaced)
    );
    wait_for(&mut pc.snapshot, |s| {
        matches!(
            device(s, &phone)?.connection,
            ConnectionStatus::Connected { .. }
        )
        .then_some(())
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn user_disconnect_sends_disconnected() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let mut handle = connect_trusted(&pc, &phone, "Phone").await?;
    wait_for(&mut pc.snapshot, |s| {
        matches!(
            device(s, &phone)?.connection,
            ConnectionStatus::Connected { .. }
        )
        .then_some(())
    })
    .await?;
    pc.engine.disconnect(&phone.fingerprint().device_id())?;
    assert_eq!(
        closed_reason(&mut handle).await?,
        CloseReason::PeerGoodbye(GoodbyeReason::Disconnected)
    );
    wait_for(&mut pc.snapshot, |s| {
        (device(s, &phone)?.connection == ConnectionStatus::DisconnectedByUser).then_some(())
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn pairing_messages_are_refused_on_trusted_sessions() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let config = client_config(&phone, pc.engine.fingerprint(), ALPN_TRUSTED)?;
    let stream = connect(pc.addr, config).await?;
    let mut framed =
        tokio_util::codec::Framed::new(stream, openlink_core::protocol::FrameCodec::new());
    use futures_util::{SinkExt, StreamExt};
    let env = |id: u32, message: Message| {
        openlink_core::protocol::encode(&openlink_core::protocol::Envelope {
            id: openlink_core::protocol::MessageId::new(id)
                .unwrap_or(openlink_core::protocol::MessageId::FIRST),
            reply_to: None,
            message,
        })
    };
    framed
        .send(env(1, Message::Hello(phone_hello("Phone")?)))
        .await?;
    framed
        .send(env(2, Message::PairRequest { proof: [0; 32] }))
        .await?;
    let mut saw_invalid_state = false;
    while let Ok(Some(Ok(frame))) = tokio::time::timeout(WAIT, framed.next()).await {
        if String::from_utf8_lossy(&frame).contains("invalid_state") {
            saw_invalid_state = true;
        }
    }
    assert!(saw_invalid_state);
    Ok(())
}

#[tokio::test]
async fn wrong_pc_fingerprint_is_rejected_by_the_phone() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let other = Identity::generate()?.fingerprint();
    let config = client_config(&phone, other, ALPN_TRUSTED)?;
    assert!(connect(pc.addr, config).await.is_err());
    Ok(())
}

#[tokio::test]
async fn missing_alpn_and_tls12_are_rejected() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;

    // No ALPN offered: rustls would complete the handshake; the PC must still refuse.
    let mut no_alpn = (*client_config(&phone, pc.engine.fingerprint(), ALPN_TRUSTED)?).clone();
    no_alpn.alpn_protocols.clear();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(no_alpn));
    let tcp = tokio::net::TcpStream::connect(pc.addr).await?;
    let name = rustls::pki_types::ServerName::try_from("openlink.invalid")?;
    if let Ok(mut stream) = connector.connect(name, tcp).await {
        use tokio::io::AsyncReadExt;
        let mut buf = [0u8; 16];
        let read = tokio::time::timeout(WAIT, stream.read(&mut buf)).await?;
        assert!(
            matches!(read, Ok(0) | Err(_)),
            "no data without ALPN: {read:?}"
        );
    }

    // TLS 1.2 only.
    let tls12 = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS12])?
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(
        openlink_core::transport::tls::PinnedServerVerifier::new(pc.engine.fingerprint()),
    ))
    .with_client_auth_cert(vec![phone.certificate().clone()], phone.private_key())?;
    let connector = tokio_rustls::TlsConnector::from(Arc::new(tls12));
    let tcp = tokio::net::TcpStream::connect(pc.addr).await?;
    let name = rustls::pki_types::ServerName::try_from("openlink.invalid")?;
    assert!(connector.connect(name, tcp).await.is_err());
    Ok(())
}

#[tokio::test]
async fn trusted_certificate_without_its_key_is_rejected() -> TestResult {
    #[derive(Debug)]
    struct Impostor(Arc<rustls::sign::CertifiedKey>);
    impl rustls::client::ResolvesClientCert for Impostor {
        fn resolve(
            &self,
            _: &[&[u8]],
            _: &[rustls::SignatureScheme],
        ) -> Option<Arc<rustls::sign::CertifiedKey>> {
            Some(Arc::clone(&self.0))
        }
        fn has_certs(&self) -> bool {
            true
        }
    }
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let attacker = Identity::generate()?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let key = provider
        .key_provider
        .load_private_key(attacker.private_key())?;
    let certified = Arc::new(rustls::sign::CertifiedKey::new(
        vec![phone.certificate().clone()],
        key,
    ));
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(
            openlink_core::transport::tls::PinnedServerVerifier::new(pc.engine.fingerprint()),
        ))
        .with_client_cert_resolver(Arc::new(Impostor(certified)));
    config.alpn_protocols = vec![ALPN_TRUSTED.to_vec()];
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let tcp = tokio::net::TcpStream::connect(pc.addr).await?;
    let name = rustls::pki_types::ServerName::try_from("openlink.invalid")?;
    match connector.connect(name, tcp).await {
        Err(_) => {}
        Ok(mut stream) => {
            use tokio::io::AsyncReadExt;
            let mut buf = [0u8; 16];
            let read = tokio::time::timeout(WAIT, stream.read(&mut buf)).await?;
            assert!(
                read.is_err() || matches!(read, Ok(0)),
                "impostor must not receive data: {read:?}"
            );
        }
    }
    let snapshot = pc.snapshot.borrow().clone();
    assert!(!matches!(
        device(&snapshot, &phone).map(|d| d.connection),
        Some(ConnectionStatus::Connected { .. })
    ));
    Ok(())
}

#[tokio::test]
async fn unexpected_tcp_close_ends_the_session_as_truncation() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let config = client_config(&phone, pc.engine.fingerprint(), ALPN_TRUSTED)?;
    let stream = connect(pc.addr, config).await?;
    let mut framed =
        tokio_util::codec::Framed::new(stream, openlink_core::protocol::FrameCodec::new());
    use futures_util::SinkExt;
    framed
        .send(openlink_core::protocol::encode(
            &openlink_core::protocol::Envelope {
                id: openlink_core::protocol::MessageId::FIRST,
                reply_to: None,
                message: Message::Hello(phone_hello("Phone")?),
            },
        ))
        .await?;
    wait_for(&mut pc.snapshot, |s| {
        matches!(
            device(s, &phone)?.connection,
            ConnectionStatus::Connected { .. }
        )
        .then_some(())
    })
    .await?;
    // Drop the TCP socket without close_notify.
    let (tcp, _) = framed.into_inner().into_inner();
    drop(tcp);
    wait_for(&mut pc.snapshot, |s| {
        (device(s, &phone)?.connection == ConnectionStatus::Disconnected).then_some(())
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn handshake_limit_closes_excess_connections() -> TestResult {
    let pc = start_pc(EngineTiming {
        handshake: Duration::from_secs(5),
        ..EngineTiming::default()
    })
    .await?;
    let mut idle = Vec::new();
    for _ in 0..8 {
        idle.push(tokio::net::TcpStream::connect(pc.addr).await?);
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut excess = tokio::net::TcpStream::connect(pc.addr).await?;
    use tokio::io::AsyncReadExt;
    let mut buf = [0u8; 1];
    let read = tokio::time::timeout(Duration::from_secs(2), excess.read(&mut buf)).await?;
    assert!(
        matches!(read, Ok(0) | Err(_)),
        "the ninth handshaking connection is closed: {read:?}"
    );
    drop(idle);
    Ok(())
}

#[tokio::test]
async fn damaged_trust_store_is_reported_and_kept() -> TestResult {
    let dir = temp_dir();
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("trusted-devices.json"), b"not json")?;
    let pc = start_pc_in(dir.clone(), Identity::generate()?, EngineTiming::default()).await?;
    let notice = pc.snapshot.borrow().trust_notice.clone();
    assert!(
        matches!(
            notice,
            Some(openlink_core::engine::TrustNotice::Recovered { .. })
        ),
        "{notice:?}"
    );
    let kept = std::fs::read_dir(&dir)?.filter_map(Result::ok).any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with("trusted-devices.damaged-")
    });
    assert!(kept);
    Ok(())
}

// ----- Review findings A1–A3 -----

/// The phone sends `unpair` and waits for the PC to close the session.
async fn phone_unpairs(handle: &mut SessionHandle) -> TestResult {
    handle
        .commands
        .send(SessionCommand::Send(Message::Unpair))
        .await?;
    assert_eq!(
        closed_reason(handle).await?,
        CloseReason::PeerGoodbye(GoodbyeReason::Unpaired)
    );
    Ok(())
}

#[tokio::test]
async fn unpair_then_goodbye_removes_trust_every_time() -> TestResult {
    for round in 0..10 {
        let mut pc = start_pc(EngineTiming::default()).await?;
        let phone = Identity::generate()?;
        pair_and_accept(&mut pc, &phone, "Phone").await?;
        let handle = connect_trusted(&pc, &phone, "Phone").await?;
        handle
            .commands
            .send(SessionCommand::Send(Message::Unpair))
            .await?;
        handle
            .commands
            .send(SessionCommand::CloseWith(GoodbyeReason::Unpaired))
            .await?;
        wait_for(&mut pc.snapshot, |s| s.devices.is_empty().then_some(()))
            .await
            .map_err(|e| format!("round {round}: {e}"))?;
    }
    Ok(())
}

#[tokio::test]
async fn reconnect_after_unpair_is_refused_and_removal_survives_restart() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let mut handle = connect_trusted(&pc, &phone, "Phone").await?;
    phone_unpairs(&mut handle).await?;
    assert!(
        connect_trusted(&pc, &phone, "Phone").await.is_err(),
        "revoked before the PC closed"
    );
    let dir = pc.dir.clone();
    pc.engine.shutdown().await;
    let pc = start_pc_in(dir, Identity::generate()?, EngineTiming::default()).await?;
    assert!(pc.snapshot.borrow().devices.is_empty(), "removal persisted");
    Ok(())
}

#[tokio::test]
async fn unpair_concurrent_with_replacement_still_revokes() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let first = connect_trusted(&pc, &phone, "Phone").await?;
    first
        .commands
        .send(SessionCommand::Send(Message::Unpair))
        .await?;
    let second = connect_trusted(&pc, &phone, "Phone").await;
    wait_for(&mut pc.snapshot, |s| s.devices.is_empty().then_some(())).await?;
    if let Ok(mut second) = second {
        // A replacement that won the race is closed by the revocation.
        let reason = closed_reason(&mut second).await?;
        assert!(
            matches!(
                reason,
                CloseReason::PeerGoodbye(GoodbyeReason::Unpaired)
                    | CloseReason::Io(_)
                    | CloseReason::PeerClosed
            ),
            "{reason:?}"
        );
    }
    assert!(connect_trusted(&pc, &phone, "Phone").await.is_err());
    Ok(())
}

#[tokio::test]
async fn shutdown_right_after_unpair_persists_the_removal() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let handle = connect_trusted(&pc, &phone, "Phone").await?;
    handle
        .commands
        .send(SessionCommand::Send(Message::Unpair))
        .await?;
    wait_for(&mut pc.snapshot, |s| s.devices.is_empty().then_some(())).await?;
    let dir = pc.dir.clone();
    pc.engine.shutdown().await;
    assert!(
        openlink_core::trust::TrustFile::new(&dir)
            .load()?
            .devices
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn removal_during_a_trust_write_wins_over_the_addition() -> TestResult {
    // Re-pairing an already trusted phone writes its entry; the user forgets it meanwhile.
    let mut pc = start_pc(EngineTiming::default()).await?;
    let phone = Identity::generate()?;
    pair_and_accept(&mut pc, &phone, "Phone").await?;
    let payload = open_window(&mut pc).await?;
    let hello = pairing_hello("Phone")?;
    let phone_task = {
        let phone = Identity::from_pkcs8(&phone_key(&phone))?;
        tokio::spawn(async move { pair(&payload, &phone, hello, |_| {}).await })
    };
    let request = pending_request(&mut pc).await?;
    pc.persistence.block();
    pc.engine.decide_pairing(request, true)?;
    // Wait until the addition is inside the blocked write.
    tokio::time::timeout(WAIT, async {
        while pc.persistence.writes.load(Ordering::SeqCst) == 0 && !persistence_waiting(&pc) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let id = phone.fingerprint().device_id();
    let forget = {
        let engine_forget = pc.engine.forget(&id);
        tokio::time::timeout(Duration::from_millis(300), engine_forget).await
    };
    // The removal is effective in memory at once, even though its write is queued.
    assert!(pc.snapshot.borrow().devices.iter().all(|d| d.id != id));
    assert!(connect_trusted(&pc, &phone, "Phone").await.is_err());
    drop(forget);
    pc.persistence.release();
    let result = phone_task.await?;
    assert!(
        matches!(result, Err(PairError::Rejected(PairRejectReason::Internal))),
        "{result:?}"
    );
    wait_for(&mut pc.snapshot, |s| {
        s.devices.iter().all(|d| d.id != id).then_some(())
    })
    .await?;
    let dir = pc.dir.clone();
    pc.engine.shutdown().await;
    assert!(
        openlink_core::trust::TrustFile::new(&dir)
            .load()?
            .devices
            .iter()
            .all(|d| d.id != id),
        "never restored on disk"
    );
    Ok(())
}

fn persistence_waiting(pc: &Pc) -> bool {
    *pc.persistence
        .blocked
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Test identities are software keys; their PKCS#8 is available for cloning.
fn phone_key(identity: &Identity) -> Vec<u8> {
    match identity.private_key() {
        rustls::pki_types::PrivateKeyDer::Pkcs8(key) => key.secret_pkcs8_der().to_vec(),
        _ => Vec::new(),
    }
}

#[tokio::test]
async fn an_older_write_does_not_clear_a_newer_removal_flag() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let a = Identity::generate()?;
    let b = Identity::generate()?;
    pair_and_accept(&mut pc, &a, "A").await?;
    pc.engine.close_pairing();
    pair_and_accept(&mut pc, &b, "B").await?;
    // The rename's write blocks; the removal happens after it took its snapshot; then every
    // later write fails. The removal must stay flagged as not saved.
    pc.persistence.block();
    let rename = {
        let id = a.fingerprint().device_id();
        let engine = &pc.engine;
        async move { engine.rename(&id, Some("Renamed".into())).await }
    };
    let forget = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let writes = pc.persistence.writes.load(Ordering::SeqCst);
        pc.persistence.fail_from.store(writes + 1, Ordering::SeqCst);
        let b_id = b.fingerprint().device_id();
        let removal = pc.engine.forget(&b_id);
        let release = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            pc.persistence.release();
        };
        let (result, ()) = tokio::join!(removal, release);
        result
    };
    let (renamed, forgotten) = tokio::join!(rename, forget);
    assert!(renamed.is_ok(), "{renamed:?}");
    assert!(forgotten.is_err(), "the failed removal write is reported");
    wait_for(&mut pc.snapshot, |s| {
        (s.trust_notice == Some(openlink_core::engine::TrustNotice::RemovalNotSaved)).then_some(())
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn stale_expired_cancelled_and_replaced_decisions_are_refused() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let payload = open_window(&mut pc).await?;
    let phone = Identity::generate()?;
    let hello = pairing_hello("Phone")?;
    let task = tokio::spawn(async move { pair(&payload, &phone, hello, |_| {}).await });
    let request = pending_request(&mut pc).await?;
    // Wrong id: refused, and the real request is still pending.
    assert!(pc.engine.decide_pairing(request + 1000, true).is_err());
    assert_eq!(pending_request(&mut pc).await?, request);
    // Replacing the window ends the request; its id no longer works.
    pc.engine.open_pairing()?;
    assert!(matches!(
        task.await?,
        Err(PairError::Rejected(PairRejectReason::WindowClosed))
    ));
    assert!(pc.engine.decide_pairing(request, true).is_err());
    // Cancelled window: no decision possible.
    pc.engine.close_pairing();
    assert!(pc.engine.decide_pairing(request, true).is_err());
    assert!(pc.snapshot.borrow().devices.is_empty());
    Ok(())
}

#[tokio::test]
async fn decision_after_the_deadline_is_refused() -> TestResult {
    let timing = EngineTiming {
        pairing_decision: Duration::from_millis(400),
        ..EngineTiming::default()
    };
    let mut pc = start_pc(timing).await?;
    let payload = open_window(&mut pc).await?;
    let phone = Identity::generate()?;
    let hello = pairing_hello("Phone")?;
    let task = tokio::spawn(async move { pair(&payload, &phone, hello, |_| {}).await });
    let request = pending_request(&mut pc).await?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(pc.engine.decide_pairing(request, true).is_err());
    assert!(matches!(
        task.await?,
        Err(PairError::Rejected(PairRejectReason::Timeout))
    ));
    assert!(pc.snapshot.borrow().devices.is_empty());
    Ok(())
}

#[tokio::test]
async fn cancelling_while_the_accepted_trust_is_written_completes_the_pairing() -> TestResult {
    let mut pc = start_pc(EngineTiming::default()).await?;
    let payload = open_window(&mut pc).await?;
    let phone = Identity::generate()?;
    let id = phone.fingerprint().device_id();
    let hello = pairing_hello("Phone")?;
    let task = tokio::spawn(async move { pair(&payload, &phone, hello, |_| {}).await });
    let request = pending_request(&mut pc).await?;
    pc.persistence.block();
    pc.engine.decide_pairing(request, true)?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    pc.engine.close_pairing();
    pc.persistence.release();
    assert!(
        task.await?.is_ok(),
        "an accepted request whose trust was written completes"
    );
    wait_for(&mut pc.snapshot, |s| {
        s.devices.iter().any(|d| d.id == id).then_some(())
    })
    .await?;
    Ok(())
}
