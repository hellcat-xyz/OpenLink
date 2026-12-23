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
