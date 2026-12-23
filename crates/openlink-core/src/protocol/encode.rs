use serde_json::{Map, Value, json};

use super::envelope::Envelope;
use super::limits::PROTOCOL_VERSION;
use super::messages::Message;

/// Encodes an envelope as its canonical JSON value (specification §4, §13).
///
/// `body` is omitted when empty; optional fields are omitted when absent.
pub fn encode_value(envelope: &Envelope) -> Value {
    let mut root = Map::new();
    root.insert("type".into(), envelope.message.type_name().into());
    root.insert("id".into(), envelope.id.get().into());
    if let Some(reply_to) = envelope.reply_to {
        root.insert("reply_to".into(), reply_to.get().into());
    }
    let body = match &envelope.message {
        Message::Hello(hello) => Some(json!({
            "protocol": PROTOCOL_VERSION,
            "app_version": hello.app_version.as_str(),
            "device_name": hello.device_name.as_str(),
            "device_kind": hello.device_kind.as_str(),
            "platform": hello.platform.as_str(),
            "capabilities": hello.capabilities.iter().collect::<Vec<_>>(),
        })),
        Message::Ping | Message::Pong => None,
        Message::Error(error) => {
            let mut body = Map::new();
            body.insert("code".into(), error.code.as_str().into());
            if let Some(message) = &error.message {
                body.insert("message".into(), message.as_str().into());
            }
            Some(Value::Object(body))
        }
        Message::Goodbye(goodbye) => Some(json!({ "reason": goodbye.reason.as_str() })),
    };
    if let Some(body) = body {
        root.insert("body".into(), body);
    }
    Value::Object(root)
}

/// Encodes an envelope as a UTF-8 JSON payload ready for framing.
pub fn encode(envelope: &Envelope) -> Vec<u8> {
    encode_value(envelope).to_string().into_bytes()
}
