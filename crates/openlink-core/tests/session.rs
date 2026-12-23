//! Session lifecycle tests over in-memory streams with paused time (requirements R5, R2.6, R2.8).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use common::{RawPeer, config, hello_json};
use openlink_core::protocol::{ErrorCode, GoodbyeReason};
use openlink_core::session::{
    self, COMMAND_CAPACITY, CloseReason, Role, SessionCommand, SessionEvent, SessionHandle,
    SessionState,
};
use serde_json::json;
use tokio::io::{AsyncWriteExt, DuplexStream, duplex};
use tokio::task::JoinHandle;
use tokio::time::Instant;

type Started = (
    SessionHandle,
    JoinHandle<CloseReason>,
    RawPeer<DuplexStream>,
);

fn start(role: Role) -> Started {
    let (ours, theirs) = duplex(64 * 1024);
    let (handle, task) = session::spawn(ours, config(role));
    (handle, task, RawPeer::new(theirs))
}

/// Starts a session and completes the hello exchange.
async fn established(role: Role) -> Started {
    let (mut handle, task, mut peer) = start(role);
    let hello = peer.expect("hello").await;
    assert_eq!(hello["id"], 1);
    assert_eq!(hello["body"]["device_name"], "openlink-test");
    peer.send(hello_json(1)).await;
    let state = handle
        .state
        .wait_for(|state| !matches!(state, SessionState::AwaitingHello))
        .await
        .unwrap()
        .clone();
    match state {
        SessionState::Established { peer } => {
            assert_eq!(peer.device_name.as_str(), "openlink-test")
        }
        other => panic!("expected Established, got {other:?}"),
    }
    (handle, task, peer)
}

async fn closed(task: JoinHandle<CloseReason>) -> CloseReason {
    task.await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn hello_is_sent_first_and_exchange_establishes() {
    let (_handle, _task, _peer) = established(Role::Server).await;
}

#[tokio::test(start_paused = true)]
async fn hello_timeout_sends_goodbye_and_closes() {
    let (_handle, task, mut peer) = start(Role::Server);
    let started = Instant::now();
    peer.expect("hello").await;
    let goodbye = peer.expect("goodbye").await;
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(10) && elapsed < Duration::from_secs(11),
        "{elapsed:?}"
    );
    assert_eq!(goodbye["body"]["reason"], "protocol_error");
    // The peer never closes, so the session waits out the 2 s grace period.
    peer.expect_eof().await;
    assert_eq!(closed(task).await, CloseReason::HelloTimeout);
    assert!(started.elapsed() <= Duration::from_secs(12));
}

#[tokio::test(start_paused = true)]
async fn message_before_hello_is_invalid_state() {
    let (_handle, task, mut peer) = start(Role::Server);
    peer.expect("hello").await;
    peer.send(json!({"type":"ping","id":1})).await;
    let error = peer.expect("error").await;
    assert_eq!(error["body"]["code"], "invalid_state");
    assert_eq!(error["reply_to"], 1);
    assert_eq!(
        peer.expect("goodbye").await["body"]["reason"],
        "protocol_error"
    );
    assert_eq!(
        closed(task).await,
        CloseReason::ProtocolError(ErrorCode::InvalidState)
    );
}

#[tokio::test(start_paused = true)]
async fn goodbye_before_hello_closes_without_reply() {
    let (_handle, task, mut peer) = start(Role::Server);
    peer.expect("hello").await;
    peer.send(json!({"type":"goodbye","id":1,"body":{"reason":"shutdown"}}))
        .await;
    peer.expect_eof().await;
    assert_eq!(
        closed(task).await,
        CloseReason::PeerGoodbye(GoodbyeReason::Shutdown)
    );
}

#[tokio::test(start_paused = true)]
async fn second_hello_is_fatal() {
    let (_handle, task, mut peer) = established(Role::Server).await;
    peer.send(hello_json(2)).await;
    assert_eq!(peer.expect("error").await["body"]["code"], "invalid_state");
    peer.expect("goodbye").await;
    assert_eq!(
        closed(task).await,
        CloseReason::ProtocolError(ErrorCode::InvalidState)
    );
}

#[tokio::test(start_paused = true)]
async fn version_mismatch_is_reported_and_closes() {
    let (_handle, task, mut peer) = start(Role::Server);
    peer.expect("hello").await;
    peer.send(json!({"type":"hello","id":1,"body":{"protocol":2}}))
        .await;
    let error = peer.expect("error").await;
    assert_eq!(error["body"]["code"], "unsupported_version");
    assert_eq!(
        peer.expect("goodbye").await["body"]["reason"],
        "unsupported_version"
    );
    assert_eq!(closed(task).await, CloseReason::UnsupportedVersion);
}

#[tokio::test(start_paused = true)]
async fn invalid_hello_body_is_fatal() {
    let (_handle, task, mut peer) = start(Role::Server);
    peer.expect("hello").await;
    peer.send(json!({"type":"hello","id":1,"body":{"protocol":1}}))
        .await;
    assert_eq!(
        peer.expect("error").await["body"]["code"],
        "malformed_message"
    );
    peer.expect("goodbye").await;
    assert_eq!(
        closed(task).await,
        CloseReason::ProtocolError(ErrorCode::MalformedMessage)
    );
}

#[tokio::test(start_paused = true)]
async fn server_answers_ping_with_pong_and_ids_increase() {
    let (_handle, _task, mut peer) = established(Role::Server).await;
    peer.send(json!({"type":"ping","id":2})).await;
    let pong = peer.expect("pong").await;
    assert_eq!(pong["reply_to"], 2);
    assert_eq!(
        pong["id"], 2,
        "hello was 1, so the pong is the server's second message"
    );
    peer.send(json!({"type":"ping","id":3})).await;
    assert_eq!(peer.expect("pong").await["id"], 3);
}

#[tokio::test(start_paused = true)]
async fn client_pings_every_30_seconds_and_reports_rtt() {
    let (mut handle, _task, mut peer) = established(Role::Client).await;
    let established_at = Instant::now();
    for round in 1..=2u64 {
        let ping = peer.expect("ping").await;
        let at = established_at.elapsed();
        assert!(
            at >= Duration::from_secs(30 * round) && at < Duration::from_secs(30 * round + 1),
            "{at:?}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
        peer.send(json!({"type":"pong","id":round + 1,"reply_to":ping["id"]}))
            .await;
        match handle.events.recv().await.unwrap() {
            SessionEvent::PongReceived { rtt } => assert_eq!(rtt, Duration::from_millis(250)),
            other => panic!("expected pong event, got {other:?}"),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn ping_command_and_unknown_pong() {
    let (mut handle, _task, mut peer) = established(Role::Client).await;
    peer.send(json!({"type":"pong","id":2,"reply_to":999}))
        .await;
    handle.commands.send(SessionCommand::Ping).await.unwrap();
    let ping = peer.expect("ping").await;
    peer.send(json!({"type":"pong","id":3,"reply_to":ping["id"]}))
        .await;
    // The unknown pong produced no event; the first event is for the real one.
    assert!(matches!(
        handle.events.recv().await.unwrap(),
        SessionEvent::PongReceived { .. }
    ));
}

#[tokio::test(start_paused = true)]
async fn unknown_type_is_answered_and_session_continues() {
    let (_handle, _task, mut peer) = established(Role::Server).await;
    peer.send(json!({"type":"teleport","id":2})).await;
    let error = peer.expect("error").await;
    assert_eq!(error["body"]["code"], "unsupported_message");
    assert_eq!(error["reply_to"], 2);
    peer.send(json!({"type":"ping","id":3})).await;
    assert_eq!(peer.expect("pong").await["reply_to"], 3);
}

#[tokio::test(start_paused = true)]
async fn peer_error_is_reported_as_event() {
    let (mut handle, _task, mut peer) = established(Role::Server).await;
    peer.send(json!({"type":"error","id":2,"reply_to":1,"body":{"code":"internal"}}))
        .await;
    match handle.events.recv().await.unwrap() {
        SessionEvent::PeerError { code, reply_to } => {
            assert_eq!(code, ErrorCode::Internal);
            assert_eq!(reply_to.map(|id| id.get()), Some(1));
        }
        other => panic!("expected PeerError, got {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn idle_timeout_after_90_seconds() {
    let (_handle, task, mut peer) = established(Role::Server).await;
    let started = Instant::now();
    assert_eq!(
        peer.expect("goodbye").await["body"]["reason"],
        "idle_timeout"
    );
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(90) && elapsed < Duration::from_secs(91),
        "{elapsed:?}"
    );
    assert_eq!(closed(task).await, CloseReason::IdleTimeout);
}

#[tokio::test(start_paused = true)]
async fn dribbled_frame_does_not_extend_idle_deadline() {
    let (_handle, task, mut peer) = established(Role::Server).await;
    let started = Instant::now();
    let frame = {
        let payload = br#"{"type":"ping","id":2}"#;
        let mut f = (payload.len() as u32).to_be_bytes().to_vec();
        f.extend_from_slice(payload);
        f
    };
    // One byte every 5 s: the frame would complete after ~130 s, long after the deadline.
    let dribble = async {
        for byte in frame {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if peer.stream().write_all(&[byte]).await.is_err() {
                break;
            }
        }
    };
    let reason = tokio::select! {
        reason = closed(task) => reason,
        () = dribble => panic!("the whole frame was delivered before the session closed"),
    };
    assert_eq!(reason, CloseReason::IdleTimeout);
    // 90 s idle timeout plus at most the 2 s close grace.
    let elapsed = started.elapsed();
    assert!(elapsed <= Duration::from_secs(92), "{elapsed:?}");
}

#[tokio::test(start_paused = true)]
async fn dribbled_hello_does_not_extend_hello_deadline() {
    let (_handle, task, mut peer) = start(Role::Server);
    peer.expect("hello").await;
    let started = Instant::now();
    let payload = hello_json(1).to_string().into_bytes();
    let mut frame = (payload.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(&payload);
    let dribble = async {
        for byte in frame {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if peer.stream().write_all(&[byte]).await.is_err() {
                break;
            }
        }
    };
    let reason = tokio::select! {
        reason = closed(task) => reason,
        () = dribble => panic!("the whole hello was delivered before the session closed"),
    };
    assert_eq!(reason, CloseReason::HelloTimeout);
    // 10 s hello timeout plus at most the 2 s close grace.
    let elapsed = started.elapsed();
    assert!(elapsed <= Duration::from_secs(12), "{elapsed:?}");
}

#[tokio::test(start_paused = true)]
async fn local_close_sends_goodbye_and_respects_grace() {
    let (handle, task, mut peer) = established(Role::Server).await;
    let started = Instant::now();
    handle.commands.send(SessionCommand::Close).await.unwrap();
    assert_eq!(peer.expect("goodbye").await["body"]["reason"], "shutdown");
    // The peer never closes; the session gives up after the 2 s grace period.
    peer.expect_eof().await;
    assert_eq!(closed(task).await, CloseReason::LocalShutdown);
    assert!(started.elapsed() <= Duration::from_secs(2));
}

#[tokio::test(start_paused = true)]
async fn cancellation_closes_gracefully() {
    let (handle, task, mut peer) = established(Role::Client).await;
    handle.cancel.cancel();
    assert_eq!(peer.expect("goodbye").await["body"]["reason"], "shutdown");
    drop(peer);
    assert_eq!(closed(task).await, CloseReason::LocalShutdown);
}

#[tokio::test(start_paused = true)]
async fn peer_goodbye_closes_without_reply() {
    let (mut handle, task, mut peer) = established(Role::Server).await;
    peer.send(json!({"type":"goodbye","id":2,"body":{"reason":"idle_timeout"}}))
        .await;
    peer.expect_eof().await;
    assert_eq!(
        closed(task).await,
        CloseReason::PeerGoodbye(GoodbyeReason::IdleTimeout)
    );
    assert_eq!(
        *handle.state.borrow_and_update(),
        SessionState::Closed {
            reason: CloseReason::PeerGoodbye(GoodbyeReason::IdleTimeout)
        }
    );
    // The informational channel ends with the session.
    assert_eq!(handle.events.recv().await, None);
}

#[tokio::test(start_paused = true)]
async fn peer_disconnect_without_goodbye() {
    let (_handle, task, peer) = established(Role::Server).await;
    drop(peer);
    assert_eq!(closed(task).await, CloseReason::PeerClosed);
}

#[tokio::test(start_paused = true)]
async fn oversized_frame_is_reported_and_closes() {
    let (_handle, task, mut peer) = established(Role::Server).await;
    peer.stream()
        .write_all(&0x0010_0001u32.to_be_bytes())
        .await
        .unwrap();
    assert_eq!(
        peer.expect("error").await["body"]["code"],
        "frame_too_large"
    );
    assert_eq!(
        peer.expect("goodbye").await["body"]["reason"],
        "protocol_error"
    );
    assert_eq!(
        closed(task).await,
        CloseReason::ProtocolError(ErrorCode::FrameTooLarge)
    );
}

#[tokio::test(start_paused = true)]
async fn malformed_json_is_reported_and_closes() {
    let (_handle, task, mut peer) = established(Role::Server).await;
    peer.framed
        .get_mut()
        .write_all(&[0, 0, 0, 3, b'{', b'x', b'}'])
        .await
        .unwrap();
    assert_eq!(
        peer.expect("error").await["body"]["code"],
        "malformed_frame"
    );
    peer.expect("goodbye").await;
    assert_eq!(
        closed(task).await,
        CloseReason::ProtocolError(ErrorCode::MalformedFrame)
    );
}

#[tokio::test(start_paused = true)]
async fn truncated_frame_closes_without_reply() {
    let (_handle, task, mut peer) = established(Role::Server).await;
    peer.stream().write_all(&[0, 0, 0, 20, b'{']).await.unwrap();
    peer.stream().shutdown().await.unwrap();
    assert_eq!(closed(task).await, CloseReason::Truncated);
}

#[tokio::test(start_paused = true)]
async fn write_timeout_when_peer_stops_reading() {
    // A 16-byte pipe cannot hold the hello, so the first write blocks.
    let (ours, _theirs) = duplex(16);
    let started = Instant::now();
    let (_handle, task) = session::spawn(ours, config(Role::Server));
    assert_eq!(closed(task).await, CloseReason::WriteTimeout);
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(10) && elapsed < Duration::from_secs(11),
        "{elapsed:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn command_queue_is_bounded() {
    // The peer never reads, so the session blocks writing its hello and stops draining commands.
    let (ours, _theirs) = duplex(16);
    let (handle, _task) = session::spawn(ours, config(Role::Server));
    for _ in 0..COMMAND_CAPACITY {
        handle.commands.try_send(SessionCommand::Ping).unwrap();
    }
    assert!(handle.commands.try_send(SessionCommand::Ping).is_err());
}
