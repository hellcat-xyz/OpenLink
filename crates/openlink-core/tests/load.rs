//! Sessions under sustained inbound traffic and with an event consumer that stops reading
//! (M1.1 findings 1a–1c and 2a in docs/DEVELOPMENT_STATUS.md). Uses real time.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::{Duration, Instant};

use common::{RawPeer, config, hello_json};
use futures_util::StreamExt;
use openlink_core::protocol::FrameCodec;
use openlink_core::session::{
    self, CloseReason, EVENT_CAPACITY, Role, SessionCommand, SessionConfig, SessionEvent,
    SessionHandle, SessionState, Timing,
};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, DuplexStream, ReadHalf, WriteHalf, duplex, split};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::codec::FramedRead;
use tokio_util::sync::CancellationToken;

const STEP: Duration = Duration::from_secs(5);

fn config_with(role: Role, timing: Timing) -> SessionConfig {
    let mut config = config(role);
    config.timing = timing;
    config
}

/// Starts a session and completes the hello exchange; returns the peer's raw stream.
async fn established(
    config: SessionConfig,
) -> (SessionHandle, JoinHandle<CloseReason>, DuplexStream) {
    let (ours, theirs) = duplex(64 * 1024);
    let (mut handle, task) = session::spawn(ours, config);
    let mut peer = RawPeer::new(theirs);
    peer.expect("hello").await;
    peer.send(hello_json(1)).await;
    let state = timeout(
        STEP,
        handle
            .state
            .wait_for(|state| !matches!(state, SessionState::AwaitingHello)),
    )
    .await
    .unwrap()
    .unwrap()
    .clone();
    assert!(
        matches!(state, SessionState::Established { .. }),
        "{state:?}"
    );
    (handle, task, peer.framed.into_inner())
}

/// `count` ping frames with consecutive ids, as one buffer.
fn ping_batch(first_id: u64, count: u64) -> Vec<u8> {
    let mut out = Vec::new();
    for id in first_id..first_id + count {
        let payload = format!(r#"{{"type":"ping","id":{id}}}"#);
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(payload.as_bytes());
    }
    out
}

/// Writes pings as fast as the session accepts them until stopped, then closes the write half.
fn flood(mut writer: WriteHalf<DuplexStream>, stop: CancellationToken) -> JoinHandle<u64> {
    tokio::spawn(async move {
        let mut next_id = 2u64;
        let batch_len = 256;
        loop {
            let batch = ping_batch(next_id, batch_len);
            tokio::select! {
                () = stop.cancelled() => break,
                result = writer.write_all(&batch) => if result.is_err() { break },
            }
            next_id += batch_len;
        }
        let _ = writer.shutdown().await;
        next_id - 2
    })
}

/// Reads everything the session writes; forwards every message that is not a `pong`.
fn drain(reader: ReadHalf<DuplexStream>) -> mpsc::UnboundedReceiver<(Instant, Value)> {
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut frames = FramedRead::new(reader, FrameCodec::new());
        while let Some(Ok(frame)) = frames.next().await {
            let value: Value = serde_json::from_slice(&frame).unwrap();
            if value["type"] != "pong" && tx.send((Instant::now(), value)).is_err() {
                break;
            }
        }
    });
    rx
}

async fn next_message(rx: &mut mpsc::UnboundedReceiver<(Instant, Value)>) -> (Instant, Value) {
    timeout(STEP, rx.recv())
        .await
        .expect("no message from the session in time")
        .expect("session output ended")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_command_is_served_under_sustained_inbound_traffic() {
    let (handle, task, stream) = established(config(Role::Server)).await;
    let (reader, writer) = split(stream);
    let mut output = drain(reader);
    let stop = CancellationToken::new();
    let flooder = flood(writer, stop.clone());
    tokio::time::sleep(Duration::from_millis(300)).await;

    let requested = Instant::now();
    timeout(STEP, handle.commands.send(SessionCommand::Close))
        .await
        .expect("command queue blocked")
        .unwrap();
    let (at, message) = next_message(&mut output).await;
    assert_eq!(message["type"], "goodbye", "{message}");
    assert_eq!(message["body"]["reason"], "shutdown");
    let latency = at - requested;
    assert!(latency < Duration::from_secs(1), "close took {latency:?}");

    stop.cancel();
    let sent = flooder.await.unwrap();
    assert!(
        sent > 1000,
        "only {sent} pings were sent; the traffic was not sustained"
    );
    let reason = timeout(STEP, task).await.unwrap().unwrap();
    assert_eq!(reason, CloseReason::LocalShutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn heartbeat_and_idle_deadline_under_sustained_inbound_traffic() {
    let timing = Timing {
        ping_interval: Duration::from_millis(100),
        idle_timeout: Duration::from_millis(400),
        ..Timing::default()
    };
    let (handle, task, stream) = established(config_with(Role::Client, timing)).await;
    let (reader, writer) = split(stream);
    let mut output = drain(reader);
    let stop = CancellationToken::new();
    let flooder = flood(writer, stop.clone());

    // Three idle timeouts' worth of traffic: heartbeats keep coming, the session stays open.
    let started = Instant::now();
    let mut heartbeats = Vec::new();
    while started.elapsed() < Duration::from_millis(1200) {
        let (at, message) = next_message(&mut output).await;
        assert_eq!(message["type"], "ping", "unexpected {message}");
        heartbeats.push(at - started);
    }
    assert!(heartbeats.len() >= 6, "heartbeats at {heartbeats:?}");
    let first = heartbeats[0];
    assert!(
        first < Duration::from_millis(400),
        "first heartbeat at {first:?}"
    );

    handle.cancel.cancel();
    let (_, message) = next_message(&mut output).await;
    assert_eq!(message["type"], "goodbye", "{message}");
    stop.cancel();
    flooder.await.unwrap();
    let reason = timeout(STEP, task).await.unwrap().unwrap();
    assert_eq!(reason, CloseReason::LocalShutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn write_timeout_under_sustained_inbound_traffic() {
    let timing = Timing {
        write_timeout: Duration::from_millis(300),
        close_grace: Duration::from_millis(300),
        ..Timing::default()
    };
    let (_handle, task, stream) = established(config_with(Role::Server, timing)).await;
    // The peer floods pings but never reads the pongs, so the session's writes back up.
    let (_unread, writer) = split(stream);
    let stop = CancellationToken::new();
    let flooder = flood(writer, stop.clone());
    let started = Instant::now();
    let reason = timeout(STEP, task)
        .await
        .expect("session did not close")
        .unwrap();
    assert_eq!(reason, CloseReason::WriteTimeout);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    stop.cancel();
    flooder.await.unwrap();
}

/// Sends `count` peer `error` messages, each of which becomes an informational event.
async fn send_errors(peer: &mut RawPeer<DuplexStream>, first_id: u64, count: u64) {
    for id in first_id..first_id + count {
        peer.send(json!({"type":"error","id":id,"reply_to":1,"body":{"code":"internal"}}))
            .await;
    }
}

fn fast_close() -> Timing {
    Timing {
        close_grace: Duration::from_millis(300),
        ..Timing::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_event_channel_does_not_stall_the_session() {
    let (mut handle, task, stream) = established(config_with(Role::Server, fast_close())).await;
    let mut peer = RawPeer::new(stream);
    // Nobody reads events: three channels' worth of errors from the peer.
    let errors = 3 * EVENT_CAPACITY as u64;
    send_errors(&mut peer, 2, errors).await;
    // The loop is still running: it answers a ping sent after all the errors.
    let ping_id = 2 + errors;
    peer.send(json!({"type":"ping","id":ping_id})).await;
    let pong = timeout(STEP, peer.expect("pong"))
        .await
        .expect("session stalled");
    assert_eq!(pong["reply_to"], ping_id);

    let started = Instant::now();
    handle.cancel.cancel();
    assert_eq!(
        timeout(STEP, peer.expect("goodbye")).await.unwrap()["body"]["reason"],
        "shutdown"
    );
    // The peer never closes, so the session waits out the 300 ms grace period.
    let reason = timeout(STEP, task)
        .await
        .expect("session did not end")
        .unwrap();
    assert_eq!(reason, CloseReason::LocalShutdown);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        *handle.state.borrow_and_update(),
        SessionState::Closed {
            reason: CloseReason::LocalShutdown
        }
    );

    // Exactly one channel's worth of events was kept; the rest were dropped.
    let mut kept = 0;
    while let Some(event) = handle.events.recv().await {
        assert!(matches!(event, SessionEvent::PeerError { .. }), "{event:?}");
        kept += 1;
    }
    assert_eq!(kept, EVENT_CAPACITY);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closed_state_is_published_while_event_channel_is_full() {
    let (mut handle, task, stream) = established(config_with(Role::Server, fast_close())).await;
    let mut peer = RawPeer::new(stream);
    send_errors(&mut peer, 2, 2 * EVENT_CAPACITY as u64).await;
    peer.send(json!({"type":"goodbye","id":1000,"body":{"reason":"shutdown"}}))
        .await;
    let reason = timeout(STEP, task)
        .await
        .expect("session did not end")
        .unwrap();
    assert_eq!(
        reason,
        CloseReason::PeerGoodbye(openlink_core::protocol::GoodbyeReason::Shutdown)
    );
    let state = timeout(
        STEP,
        handle
            .state
            .wait_for(|state| matches!(state, SessionState::Closed { .. })),
    )
    .await
    .unwrap()
    .unwrap()
    .clone();
    assert_eq!(state, SessionState::Closed { reason });
    // The session released its stream: the peer sees the end of the stream.
    timeout(STEP, peer.expect_eof()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn absent_consumers_do_not_affect_the_session() {
    let (handle, task, stream) = established(config_with(Role::Client, fast_close())).await;
    let SessionHandle {
        commands,
        events,
        state,
        cancel: _cancel,
        peer_unpaired: _peer_unpaired,
        dropped_feature_events: _dropped,
    } = handle;
    drop(events);
    drop(state);
    let mut peer = RawPeer::new(stream);
    send_errors(&mut peer, 2, 2 * EVENT_CAPACITY as u64).await;
    // Pongs to our own pings produce events too; nobody receives them.
    for round in 0..3u64 {
        commands.send(SessionCommand::Ping).await.unwrap();
        let ping = timeout(STEP, peer.expect("ping")).await.unwrap();
        peer.send(json!({"type":"pong","id":500 + round,"reply_to":ping["id"]}))
            .await;
    }
    commands.send(SessionCommand::Close).await.unwrap();
    timeout(STEP, peer.expect("goodbye")).await.unwrap();
    drop(peer);
    let reason = timeout(STEP, task)
        .await
        .expect("session did not end")
        .unwrap();
    assert_eq!(reason, CloseReason::LocalShutdown);
}
