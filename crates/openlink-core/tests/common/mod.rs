//! Helpers shared by the integration tests. All data is synthetic.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use futures_util::{SinkExt, StreamExt};
use openlink_core::protocol::{BoundedString, Capabilities, DeviceKind, FrameCodec, Hello};
use openlink_core::session::{Role, SessionConfig};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::Framed;

pub fn hello(kind: DeviceKind) -> Hello {
    Hello {
        app_version: BoundedString::new("0.1.0").unwrap(),
        device_name: BoundedString::new("openlink-test").unwrap(),
        device_kind: kind,
        platform: BoundedString::new("test").unwrap(),
        capabilities: Capabilities::default(),
    }
}

pub fn config(role: Role) -> SessionConfig {
    let kind = match role {
        Role::Client => DeviceKind::Phone,
        Role::Server => DeviceKind::Desktop,
    };
    SessionConfig::new(role, hello(kind))
}

pub fn hello_json(id: u32) -> Value {
    json!({"type":"hello","id":id,"body":{"protocol":1,"app_version":"0.1.0","device_name":"openlink-test","device_kind":"phone","platform":"test","capabilities":[]}})
}

/// A hand-driven protocol peer that sends and receives raw JSON envelopes.
pub struct RawPeer<S> {
    pub framed: Framed<S, FrameCodec>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> RawPeer<S> {
    pub fn new(stream: S) -> Self {
        Self {
            framed: Framed::new(stream, FrameCodec::new()),
        }
    }

    pub async fn send(&mut self, value: Value) {
        self.framed
            .send(value.to_string().into_bytes())
            .await
            .unwrap();
    }

    /// The next frame as JSON, or `None` at a clean end of stream.
    pub async fn recv(&mut self) -> Option<Value> {
        let frame = self.framed.next().await?.unwrap();
        Some(serde_json::from_slice(&frame).unwrap())
    }

    pub async fn expect(&mut self, type_name: &str) -> Value {
        let value = self.recv().await.expect("stream ended");
        assert_eq!(value["type"], type_name, "unexpected message {value}");
        value
    }

    pub async fn expect_eof(&mut self) {
        if let Some(value) = self.recv().await {
            panic!("expected end of stream, got {value}");
        }
    }

    pub fn stream(&mut self) -> &mut S {
        self.framed.get_mut()
    }
}
