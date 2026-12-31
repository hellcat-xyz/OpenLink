use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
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
        Message::PairRequest { proof } => Some(json!({ "proof": URL_SAFE_NO_PAD.encode(proof) })),
        Message::PairChallenge { nonce } => Some(json!({ "nonce": URL_SAFE_NO_PAD.encode(nonce) })),
        Message::PairAccepted | Message::Unpair => None,
        Message::PairRejected { reason } => Some(json!({ "reason": reason.as_str() })),
        Message::DeviceInfo(info) => {
            let mut body = Map::new();
            body.insert("model".into(), info.model.as_str().into());
            body.insert("manufacturer".into(), info.manufacturer.as_str().into());
            body.insert("os_version".into(), info.os_version.as_str().into());
            if let Some(level) = info.api_level {
                body.insert("api_level".into(), level.into());
            }
            Some(Value::Object(body))
        }
        Message::Battery(battery) => Some(json!({
            "level": battery.level,
            "charging": battery.charging,
            "plugged": battery.plugged.as_str(),
        })),
        Message::ExplorerReset => None,
        Message::ExplorerOpen { token } | Message::GalleryOpen { token } => {
            Some(json!({ "token": token.to_wire() }))
        }
        Message::GalleryChanged { reset } => reset.then(|| json!({ "reset": true })),
        other => super::features_encode::body(other)
            .or_else(|()| super::files_codec::body(other))
            .or_else(|()| super::ext::body(other))
            .or_else(|()| super::screen::body(other))
            .or_else(|()| super::webcam::body(other))
            .unwrap_or(None),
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
