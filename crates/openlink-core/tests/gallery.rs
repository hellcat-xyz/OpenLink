//! The actual gallery transport talking to a synthetic, mutually authenticated phone.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{net::SocketAddr, time::Duration};

use openlink_core::engine::{CommandError, Engine, EngineConfig, ListenerStatus, gallery::Request};
use openlink_core::identity::Identity;
use openlink_core::protocol::{
    AppVersion, CAP_FEATURES, CAP_GALLERY, Capabilities, Capability, DeviceKind, DeviceName,
    FeatureState, Hello, Key16, Message, Platform,
};
use openlink_core::session::{
    self, Role, SessionCommand, SessionConfig, SessionEvent, SessionHandle, SessionState,
};
use openlink_core::transport::tls::{
    ALPN_GALLERY, ALPN_TRUSTED, ClientStream, client_config, connect,
};
use openlink_core::trust::{TrustFile, TrustPersistence, TrustedDevice};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);

async fn setup(supports_gallery: bool) -> (Engine, Identity, SocketAddr, SessionHandle, String) {
    let phone = Identity::generate().unwrap();
    let id = phone.fingerprint().device_id();
    let store = std::env::temp_dir().join(format!(
        "openlink-gallery-test-{}",
        Key16::random().unwrap()
    ));
    TrustFile::new(&store)
        .save(&[TrustedDevice {
            id: id.clone(),
            name: "Gallery test".into(),
            local_name: None,
            kind: "phone".into(),
            platform: "android".into(),
            paired_at_ms: 0,
            last_seen_ms: None,
            connected_once: false,
            model: None,
            permissions: Default::default(),
        }])
        .unwrap();
    let mut config = EngineConfig::new("PC".into(), "0.2.0".into(), store);
    config.listen = "127.0.0.1:0".parse().unwrap();
    config.advertise = false;
    let engine = Engine::start(config, Identity::generate().unwrap())
        .await
        .unwrap();
    let mut snapshot = engine.subscribe();
    let port = timeout(WAIT, async {
        loop {
            if let ListenerStatus::Listening { port, .. } = snapshot.borrow_and_update().listener {
                break port;
            }
            snapshot.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    let addr = ([127, 0, 0, 1], port).into();
    let mut caps = vec![Capability::new(CAP_FEATURES).unwrap()];
    if supports_gallery {
        caps.push(Capability::new(CAP_GALLERY).unwrap());
        caps.push(Capability::new(openlink_core::protocol::CAP_EXPLORER).unwrap());
    }
    let hello = Hello {
        app_version: AppVersion::new("0.2.0").unwrap(),
        device_name: DeviceName::new("Test phone").unwrap(),
        device_kind: DeviceKind::Phone,
        platform: Platform::new("android").unwrap(),
        capabilities: Capabilities::new(caps).unwrap(),
    };
    let tls = connect(
        addr,
        client_config(&phone, engine.fingerprint(), ALPN_TRUSTED).unwrap(),
    )
    .await
    .unwrap();
    let (mut handle, _) = session::spawn(tls, SessionConfig::new(Role::Client, hello));
    timeout(
        WAIT,
        handle
            .state
            .wait_for(|state| matches!(state, SessionState::Established { .. })),
    )
    .await
    .unwrap()
    .unwrap();
    set_grant(&engine, &handle, false).await;
    (engine, phone, addr, handle, id)
}

async fn set_grant(engine: &Engine, handle: &SessionHandle, granted: bool) {
    let mut states = engine.subscribe_features();
    handle
        .commands
        .send(SessionCommand::Send(Message::FeatureState(FeatureState {
            gallery_send: granted,
            ..FeatureState::default()
        })))
        .await
        .unwrap();
    timeout(WAIT, async {
        loop {
            if states
                .borrow_and_update()
                .devices
                .iter()
                .any(|d| d.connected && d.peer.is_some_and(|p| p.gallery_send == granted))
            {
                break;
            }
            states.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
}

async fn token(handle: &mut SessionHandle) -> Key16 {
    timeout(WAIT, async {
        while let Some(event) = handle.events.recv().await {
            if let SessionEvent::Received(Message::GalleryOpen { token }) = event {
                return token;
            }
        }
        panic!("gallery open was not sent");
    })
    .await
    .unwrap()
}

async fn claim(engine: &Engine, phone: &Identity, addr: SocketAddr, token: Key16) -> ClientStream {
    let mut socket = connect(
        addr,
        client_config(phone, engine.fingerprint(), ALPN_GALLERY).unwrap(),
    )
    .await
    .unwrap();
    socket.write_all(b"OLG1").await.unwrap();
    socket.write_all(&token.0).await.unwrap();
    socket.flush().await.unwrap();
    socket
}

async fn request(socket: &mut ClientStream) -> serde_json::Value {
    let n = timeout(WAIT, socket.read_u32()).await.unwrap().unwrap() as usize;
    assert!((1..=8192).contains(&n));
    let mut body = vec![0; n];
    socket.read_exact(&mut body).await.unwrap();
    serde_json::from_slice(&body).unwrap()
}

async fn respond(socket: &mut ClientStream, data: &[u8]) {
    socket.write_u8(0).await.unwrap();
    socket.write_u32(data.len() as u32).await.unwrap();
    socket.write_all(data).await.unwrap();
    socket.flush().await.unwrap();
}

async fn assert_closed(socket: &mut ClientStream) {
    assert!(matches!(
        timeout(WAIT, socket.read(&mut [0])).await,
        Ok(Ok(0) | Err(_))
    ));
}

#[tokio::test]
async fn legacy_client_cannot_open_gallery_even_if_it_claims_a_grant() {
    let (engine, _, _, handle, id) = setup(false).await;
    assert!(matches!(
        engine.open_explorer(&id),
        Err(CommandError::NotSupported)
    ));
    set_grant(&engine, &handle, true).await;
    assert!(matches!(
        engine.open_gallery(&id),
        Err(CommandError::NotSupported)
    ));
    engine.shutdown().await;
}

#[tokio::test]
async fn lease_requires_a_grant_and_one_authenticated_claim() {
    let (engine, phone, addr, mut handle, id) = setup(true).await;
    assert!(matches!(
        engine.open_gallery(&id),
        Err(CommandError::NotPermitted)
    ));
    set_grant(&engine, &handle, true).await;
    let gallery = engine.open_gallery(&id).unwrap();
    let key = token(&mut handle).await;
    let foreign = Identity::generate().unwrap();
    let mut rejected = connect(
        addr,
        client_config(&foreign, engine.fingerprint(), ALPN_GALLERY).unwrap(),
    )
    .await;
    if let Ok(socket) = &mut rejected {
        assert_closed(socket).await;
    }
    let mut wrong = claim(&engine, &phone, addr, Key16::random().unwrap()).await;
    assert_closed(&mut wrong).await;
    let mut active = claim(&engine, &phone, addr, key).await;
    tokio::join!(
        async {
            assert_eq!(
                gallery
                    .request(Request::Thumbnail { id: "AA" })
                    .await
                    .unwrap(),
                b"thumbnail"
            );
        },
        async {
            assert_eq!(request(&mut active).await["op"], "thumbnail");
            respond(&mut active, b"thumbnail").await;
        },
    );
    let mut replay = claim(&engine, &phone, addr, key).await;
    assert_closed(&mut replay).await;
    set_grant(&engine, &handle, false).await;
    assert!(gallery.closed());
    assert_closed(&mut active).await;
    set_grant(&engine, &handle, true).await;
    let reopened = engine.open_gallery(&id).unwrap();
    let mut replacement = claim(&engine, &phone, addr, token(&mut handle).await).await;
    engine.forget(&id).await.unwrap();
    assert!(reopened.closed());
    assert_closed(&mut replacement).await;
    engine.shutdown().await;
}

#[tokio::test]
async fn paginates_ten_thousand_entries_and_seeks_in_bounded_ranges() {
    let (engine, phone, addr, mut handle, id) = setup(true).await;
    set_grant(&engine, &handle, true).await;
    let gallery = engine.open_gallery(&id).unwrap();
    let mut socket = claim(&engine, &phone, addr, token(&mut handle).await).await;
    let first = async {
        for offset in (0..10_000).step_by(96) {
            let response = gallery
                .request(Request::List {
                    view: "all",
                    album: None,
                    search: "",
                    sort: "date",
                    offset,
                })
                .await
                .unwrap();
            let expected: Vec<u32> = (offset..10_000.min(offset + 96)).collect();
            assert_eq!(
                serde_json::from_slice::<Vec<u32>>(&response).unwrap(),
                expected
            );
        }
        let read = |offset| {
            gallery.request(Request::Read {
                id: "test",
                offset,
                length: 2_097_152,
            })
        };
        let (one, two) = tokio::join!(read(40_000_000), read(200_000_000));
        assert_eq!(one.unwrap(), [1; 1024]);
        assert_eq!(two.unwrap(), [2; 1024]);
        gallery.close();
    };
    let second = async {
        for offset in (0..10_000).step_by(96) {
            let body = request(&mut socket).await;
            assert_eq!(body["offset"], offset);
            let page: Vec<u32> = (offset..10_000.min(offset + 96)).collect();
            respond(&mut socket, &serde_json::to_vec(&page).unwrap()).await;
        }
        for (offset, sample) in [(40_000_000, 1), (200_000_000, 2)] {
            let body = request(&mut socket).await;
            assert_eq!(body["offset"], offset);
            respond(&mut socket, &[sample; 1024]).await;
        }
        assert_closed(&mut socket).await;
    };
    timeout(Duration::from_secs(15), async {
        tokio::join!(first, second);
    })
    .await
    .unwrap();
    engine.shutdown().await;
}

#[tokio::test]
async fn interruption_cancels_inflight_and_oversize_is_rejected_before_allocation() {
    let (engine, phone, addr, mut handle, id) = setup(true).await;
    set_grant(&engine, &handle, true).await;
    for truncated in [true, false] {
        let gallery = engine.open_gallery(&id).unwrap();
        let mut socket = claim(&engine, &phone, addr, token(&mut handle).await).await;
        let receive = async {
            assert!(
                gallery
                    .request(Request::Read {
                        id: "test",
                        offset: 0,
                        length: 128
                    })
                    .await
                    .is_err()
            );
        };
        let abort = async move {
            let _ = request(&mut socket).await;
            socket.write_u8(0).await.unwrap();
            socket
                .write_u32(if truncated { 128 } else { u32::MAX })
                .await
                .unwrap();
            if truncated {
                socket.write_all(b"partial").await.unwrap();
            }
            socket.flush().await.unwrap();
        };
        tokio::join!(receive, abort);
        assert!(gallery.closed());
    }
    engine.shutdown().await;
}

#[tokio::test]
async fn document_lease_is_distinct_and_reset_cancels_inflight() {
    use openlink_core::engine::explorer::Request as Op;
    let (engine, phone, addr, mut handle, id) = setup(true).await;
    let lease = engine.open_explorer(&id).unwrap();
    let key = timeout(WAIT, async {
        loop {
            if let Some(SessionEvent::Received(Message::ExplorerOpen { token })) =
                handle.events.recv().await
            {
                return token;
            }
        }
    })
    .await
    .unwrap();
    let mut wrong = claim(&engine, &phone, addr, key).await;
    assert_closed(&mut wrong).await;
    let mut socket = connect(
        addr,
        client_config(&phone, engine.fingerprint(), ALPN_GALLERY).unwrap(),
    )
    .await
    .unwrap();
    socket.write_all(b"OLX1").await.unwrap();
    socket.write_all(&key.0).await.unwrap();
    socket.flush().await.unwrap();
    let (page, ()) = tokio::join!(lease.page(Op::Roots), async {
        let req = request(&mut socket).await;
        assert_eq!(req, serde_json::json!({"op":"roots","seq":1}));
        socket.write_u32(1).await.unwrap();
        respond(&mut socket, br#"{"items":[]}"#).await;
    });
    assert!(page.unwrap().items.is_empty());
    let (page, ()) = tokio::join!(lease.page(Op::Roots), async {
        assert_eq!(request(&mut socket).await["seq"], 2);
        handle
            .commands
            .send(SessionCommand::Send(Message::ExplorerReset))
            .await
            .unwrap();
        assert_closed(&mut socket).await;
    });
    assert!(page.is_err());
    assert!(lease.closed());
    engine.shutdown().await;
}

#[test]
fn document_requests_match_shared_wire_sequence() {
    use openlink_core::engine::explorer::Request as Op;
    let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
        "../../../protocol/fixtures/v1/explorer/requests.json"
    ))
    .unwrap();
    let id = "AAAAAAAAAAAAAAAAAAAAAA";
    let to = "AQEBAQEBAQEBAQEBAQEBAQ";
    let name = "sample.txt";
    let keep = false;
    let operations = [
        Op::Roots,
        Op::List { id, offset: 96 },
        Op::Stat { id },
        Op::Mkdir { id, name, keep },
        Op::Rename { id, name, keep },
        Op::Copy { id, to, keep },
        Op::Move { id, to, keep },
        Op::Delete { id },
        Op::Thumbnail { id },
        Op::Pdf { id },
        Op::Preview { id },
    ];
    assert_eq!(cases.len(), operations.len() + 2);
    for (index, op) in operations.iter().enumerate() {
        let mut payload = serde_json::to_value(op).unwrap();
        payload["seq"] = (index + 1).into();
        assert_eq!(payload, cases[index]);
    }
    for case in &cases[11..] {
        assert_eq!(case["size"], 4_294_967_297_u64);
    }
}

#[test]
fn resume_request_fixtures_use_exact_integers_and_digests() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(include_str!(
        "../../../protocol/fixtures/v1/explorer/resume.json"
    ))
    .unwrap();
    let id = "AAAAAAAAAAAAAAAAAAAAAA";
    let digest = "a".repeat(64);
    let version = "b".repeat(64);
    assert_eq!(
        rows,
        vec![
            serde_json::json!({"op":"prepare_write","id":id,"name":"sample.bin","size":8388608,"keep":false,"digest":digest,"version":version,"seq":1}),
            serde_json::json!({"op":"push","id":id,"start":1048576,"digest":digest,"seq":2}),
            serde_json::json!({"op":"prepare_read","id":id,"size":8388608,"seq":3}),
            serde_json::json!({"op":"pull","id":id,"start":1048576,"digest":digest,"seq":4}),
        ]
    );
}
