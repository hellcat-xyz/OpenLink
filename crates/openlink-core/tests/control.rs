//! `unpair` is a security-critical control message: it must reach the session owner even when
//! the informational event channel is full or nobody reads it (review finding A1).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use openlink_core::protocol::{
    AppVersion, Capabilities, DeviceKind, DeviceName, Envelope, ErrorBody, ErrorCode, FrameCodec,
    Goodbye, GoodbyeReason, Hello, Message, MessageId, Platform, encode,
};
use openlink_core::session::{self, Role, SessionConfig, SessionState, UnpairHook};
use tokio_util::codec::Framed;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn hello(name: &str) -> Result<Hello, Box<dyn std::error::Error>> {
    Ok(Hello {
        app_version: AppVersion::new("0.1.0")?,
        device_name: DeviceName::new(name)?,
        device_kind: DeviceKind::Phone,
        platform: Platform::new("android")?,
        capabilities: Capabilities::default(),
    })
}

fn frame(id: u32, message: Message) -> Vec<u8> {
    encode(&Envelope {
        id: MessageId::new(id).unwrap_or(MessageId::FIRST),
        reply_to: None,
        message,
    })
}

async fn run(flood: u32, goodbye_after: bool) -> TestResult {
    let (server_io, client_io) = tokio::io::duplex(1 << 20);
    let calls = Arc::new(AtomicUsize::new(0));
    let hook: UnpairHook = {
        let calls = Arc::clone(&calls);
        Arc::new(move || {
            calls.fetch_add(1, Ordering::SeqCst);
        })
    };
    // The event receiver is kept but never read: an absent consumer.
    let (mut handle, task) = session::spawn_with_hook(
        server_io,
        SessionConfig::new(Role::Server, hello("PC")?),
        Some(hook),
    );
    let mut client = Framed::new(client_io, FrameCodec::new());
    let mut id = 1;
    client
        .send(frame(id, Message::Hello(hello("Phone")?)))
        .await?;
    // Fill the informational channel (capacity 32) with peer errors.
    for _ in 0..flood {
        id += 1;
        client
            .send(frame(
                id,
                Message::Error(ErrorBody {
                    code: ErrorCode::Internal,
                    message: None,
                }),
            ))
            .await?;
    }
    id += 1;
    client.send(frame(id, Message::Unpair)).await?;
    if goodbye_after {
        id += 1;
        client
            .send(frame(
                id,
                Message::Goodbye(Goodbye {
                    reason: GoodbyeReason::Unpaired,
                }),
            ))
            .await?;
    }
    // Wait until the session is closed (goodbye) or the flag is set.
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let closed = matches!(*handle.state.borrow(), SessionState::Closed { .. });
            if *handle.peer_unpaired.borrow() && (closed || !goodbye_after) {
                return;
            }
            tokio::select! {
                _ = handle.state.changed() => {}
                _ = handle.peer_unpaired.changed() => {}
                _ = client.next() => {}
            }
        }
    })
    .await?;
    assert!(
        *handle.peer_unpaired.borrow(),
        "unpair flag survives backpressure"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1, "hook runs exactly once");
    if goodbye_after {
        task.await?;
    } else {
        handle.cancel.cancel();
        let _ = task.await;
    }
    Ok(())
}

#[tokio::test]
async fn unpair_survives_a_full_event_channel() -> TestResult {
    run(64, false).await
}

#[tokio::test]
async fn unpair_followed_by_goodbye_is_seen_before_closed() -> TestResult {
    for _ in 0..20 {
        run(0, true).await?;
    }
    Ok(())
}

#[tokio::test]
async fn unpair_followed_by_goodbye_under_backpressure() -> TestResult {
    run(64, true).await
}

fn with_clipboard(mut hello: Hello) -> Result<Hello, Box<dyn std::error::Error>> {
    hello.capabilities = Capabilities::new(vec![openlink_core::protocol::Capability::new(
        openlink_core::protocol::CAP_CLIPBOARD,
    )?])?;
    Ok(hello)
}

fn ack(transfer: &str) -> Result<Message, Box<dyn std::error::Error>> {
    Ok(Message::ClipboardAck {
        transfer: openlink_core::protocol::OpaqueId::new(transfer)?,
        status: openlink_core::protocol::ClipStatus::Delivered,
        reason: None,
    })
}

/// A permission revocation closes the gate of feature messages already in the session's queue:
/// they are never written (specification §11.4, "queued feature messages are cancelled").
#[tokio::test]
async fn closed_gate_cancels_a_queued_feature_message() -> TestResult {
    use openlink_core::session::{Gate, SessionCommand};
    use std::sync::atomic::AtomicU64;
    let (server_io, client_io) = tokio::io::duplex(1 << 20);
    let (mut handle, _task) = session::spawn(
        server_io,
        SessionConfig::new(Role::Server, with_clipboard(hello("PC")?)?),
    );
    let mut client = Framed::new(client_io, FrameCodec::new());
    client
        .send(frame(1, Message::Hello(with_clipboard(hello("Phone")?)?)))
        .await?;
    let _server_hello = client.next().await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while !matches!(
            *handle.state.borrow_and_update(),
            SessionState::Established { .. }
        ) {
            if handle.state.changed().await.is_err() {
                break;
            }
        }
    })
    .await?;
    let epoch = Arc::new(AtomicU64::new(0));
    let gate = Gate::new(&epoch);
    // Revoked after queuing, before the session wrote it.
    epoch.fetch_add(1, Ordering::SeqCst);
    handle
        .commands
        .send(SessionCommand::SendGated(ack("cancelled")?, gate))
        .await?;
    handle
        .commands
        .send(SessionCommand::SendGated(
            ack("current")?,
            Gate::new(&epoch),
        ))
        .await?;
    let frame = tokio::time::timeout(Duration::from_secs(5), client.next())
        .await?
        .ok_or("stream ended")??;
    let value: serde_json::Value = serde_json::from_slice(&frame)?;
    assert_eq!(value["body"]["transfer"], "current", "got {value}");
    handle.cancel.cancel();
    Ok(())
}

/// Feature messages dropped under event backpressure are counted, so the owner can resync.
#[tokio::test]
async fn dropped_feature_messages_are_counted() -> TestResult {
    let (server_io, client_io) = tokio::io::duplex(1 << 20);
    let (handle, _task) = session::spawn(
        server_io,
        SessionConfig::new(Role::Server, with_clipboard(hello("PC")?)?),
    );
    let mut client = Framed::new(client_io, FrameCodec::new());
    client
        .send(frame(1, Message::Hello(with_clipboard(hello("Phone")?)?)))
        .await?;
    for i in 0..64u32 {
        client.send(frame(i + 2, ack(&format!("t{i}"))?)).await?;
    }
    let mut dropped = handle.dropped_feature_events.clone();
    tokio::time::timeout(Duration::from_secs(5), async {
        while *dropped.borrow_and_update() < 32 {
            if dropped.changed().await.is_err() {
                break;
            }
        }
    })
    .await?;
    assert_eq!(*handle.dropped_feature_events.borrow(), 32);
    handle.cancel.cancel();
    Ok(())
}
