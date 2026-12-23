//! Loopback server tests over real TCP sockets (requirements R6).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use common::{RawPeer, config, hello_json};
use openlink_core::session::{self, Role, SessionCommand, SessionEvent, SessionState};
use openlink_core::transport::loopback::{
    self, LoopbackListener, MAX_CONNECTIONS, MAX_PENDING_CONNECTIONS, TransportError,
};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

struct Server {
    addr: SocketAddr,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

async fn start_server() -> Server {
    let listener = LoopbackListener::bind("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let cancel = CancellationToken::new();
    // Events are informational; a small channel nobody reads exercises the drop path.
    let (events, _rx) = mpsc::channel(1);
    let task = tokio::spawn(loopback::serve(
        listener,
        config(Role::Server),
        events,
        cancel.clone(),
    ));
    Server { addr, cancel, task }
}

async fn raw(addr: SocketAddr) -> RawPeer<TcpStream> {
    RawPeer::new(TcpStream::connect(addr).await.unwrap())
}

async fn established_raw(addr: SocketAddr) -> RawPeer<TcpStream> {
    let mut peer = raw(addr).await;
    peer.expect("hello").await;
    peer.send(hello_json(1)).await;
    // A ping round trip proves the server processed our hello.
    peer.send(serde_json::json!({"type":"ping","id":2})).await;
    peer.expect("pong").await;
    peer
}

/// A connection the server refused is closed without receiving a hello.
async fn assert_refused(addr: SocketAddr) {
    let mut peer = raw(addr).await;
    let result = timeout(Duration::from_secs(2), peer.framed.next_frame_or_eof()).await;
    assert!(
        matches!(result, Ok(true)),
        "expected the server to close the connection"
    );
}

trait NextFrameOrEof {
    /// Returns `true` at end of stream or on a reset, `false` if a frame arrived.
    async fn next_frame_or_eof(&mut self) -> bool;
}

impl NextFrameOrEof for tokio_util::codec::Framed<TcpStream, openlink_core::protocol::FrameCodec> {
    async fn next_frame_or_eof(&mut self) -> bool {
        use futures_util::StreamExt;
        !matches!(self.next().await, Some(Ok(_)))
    }
}

#[tokio::test]
async fn non_loopback_bind_is_refused() {
    for addr in [
        "0.0.0.0:0",
        "192.168.1.10:0",
        "[::]:0",
        "[::ffff:127.0.0.1]:0",
    ] {
        let result = LoopbackListener::bind(addr.parse().unwrap()).await;
        assert!(
            matches!(result, Err(TransportError::NotLoopback(_))),
            "{addr}"
        );
    }
}

#[tokio::test]
async fn non_loopback_connect_is_refused_without_network_access() {
    let started = Instant::now();
    let result = loopback::connect("10.255.255.1:9".parse().unwrap()).await;
    assert!(matches!(result, Err(TransportError::NotLoopback(_))));
    assert!(started.elapsed() < Duration::from_millis(100));
}

#[tokio::test]
async fn client_session_against_server() {
    let server = start_server().await;
    let stream = loopback::connect(server.addr).await.unwrap();
    let (mut handle, task) = session::spawn(stream, config(Role::Client));
    let state = handle
        .state
        .wait_for(|state| !matches!(state, SessionState::AwaitingHello))
        .await
        .unwrap()
        .clone();
    assert!(
        matches!(state, SessionState::Established { .. }),
        "{state:?}"
    );
    for _ in 0..3 {
        handle.commands.send(SessionCommand::Ping).await.unwrap();
        assert!(matches!(
            handle.events.recv().await.unwrap(),
            SessionEvent::PongReceived { .. }
        ));
    }
    handle.commands.send(SessionCommand::Close).await.unwrap();
    assert_eq!(task.await.unwrap(), session::CloseReason::LocalShutdown);
    server.cancel.cancel();
    server.task.await.unwrap();
}

#[tokio::test]
async fn pending_connection_limit() {
    let server = start_server().await;
    let mut pending = Vec::new();
    for _ in 0..MAX_PENDING_CONNECTIONS {
        let mut peer = raw(server.addr).await;
        peer.expect("hello").await; // accepted, but we never answer
        pending.push(peer);
    }
    assert_refused(server.addr).await;
    // Completing one hello frees a pending slot.
    pending[0].send(hello_json(1)).await;
    pending[0]
        .send(serde_json::json!({"type":"ping","id":2}))
        .await;
    pending[0].expect("pong").await;
    let mut accepted = raw(server.addr).await;
    accepted.expect("hello").await;
    server.cancel.cancel();
    server.task.await.unwrap();
}

#[tokio::test]
async fn total_connection_limit() {
    let server = start_server().await;
    let mut peers = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        peers.push(established_raw(server.addr).await);
    }
    assert_refused(server.addr).await;
    // Closing one connection frees a slot.
    let mut first = peers.remove(0);
    first
        .send(serde_json::json!({"type":"goodbye","id":3,"body":{"reason":"shutdown"}}))
        .await;
    first.expect_eof().await;
    drop(first);
    let mut accepted = None;
    for _ in 0..50 {
        let mut peer = raw(server.addr).await;
        if !peer.framed.next_frame_or_eof().await {
            accepted = Some(peer);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(accepted.is_some(), "slot was not released");
    server.cancel.cancel();
    server.task.await.unwrap();
}

#[tokio::test]
async fn shutdown_says_goodbye_to_every_session_within_3_seconds() {
    let server = start_server().await;
    let mut peers = Vec::new();
    for _ in 0..3 {
        peers.push(established_raw(server.addr).await);
    }
    let started = Instant::now();
    server.cancel.cancel();
    for peer in &mut peers {
        let goodbye = peer.expect("goodbye").await;
        assert_eq!(goodbye["body"]["reason"], "shutdown");
    }
    // The peers never close, so the server relies on its grace period.
    timeout(Duration::from_secs(3), server.task)
        .await
        .expect("serve did not stop in time")
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    // The listener is gone.
    assert!(TcpStream::connect(server.addr).await.is_err());
}
