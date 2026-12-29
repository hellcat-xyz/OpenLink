//! Webcam control messages. Distinct from the screen-sharing capability.
use serde_json::{Value, json};

use super::decode::{BodyResult, object_or_empty, required_str};
use super::{ErrorCode, Key16, Message};

/// Webcam control capability.
pub const CAP_WEBCAM: &str = "webcam";

fn key(obj: &serde_json::Map<String, Value>, name: &'static str) -> BodyResult<Key16> {
    Key16::from_wire(required_str(obj, name)?).ok_or((ErrorCode::MalformedMessage, name))
}

pub(super) fn decode(kind: &str, body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let stream = key(obj, "stream")?;
    match kind {
        "webcam_start" => {
            let front = obj
                .get("front")
                .and_then(Value::as_bool)
                .ok_or((ErrorCode::MalformedMessage, "front"))?;
            Ok(Message::WebcamStart {
                stream,
                mode: obj
                    .get("mode")
                    .map(|v| {
                        v.as_u64()
                            .filter(|n| *n <= 8)
                            .map(|n| n as u8)
                            .ok_or((ErrorCode::MalformedMessage, "mode"))
                    })
                    .transpose()?,
                token: key(obj, "token")?,
                front,
            })
        }
        "webcam_adjust" => {
            let control = obj
                .get("control")
                .and_then(Value::as_u64)
                .filter(|n| *n <= 2)
                .ok_or((ErrorCode::MalformedMessage, "control"))? as u8;
            let value = obj
                .get("value")
                .and_then(Value::as_u64)
                .filter(|n| *n <= 1000 && (control != 2 || *n == 0 || *n == 1000))
                .ok_or((ErrorCode::MalformedMessage, "value"))? as u16;
            Ok(Message::WebcamAdjust {
                stream,
                control,
                value,
            })
        }
        "webcam_approved" => Ok(Message::WebcamApproved { stream }),
        "webcam_stop" => Ok(Message::WebcamStop { stream }),
        "webcam_keyframe" => Ok(Message::WebcamKeyframe { stream }),
        _ => Err((ErrorCode::UnsupportedMessage, "type")),
    }
}

pub(super) fn body(m: &Message) -> Result<Option<Value>, ()> {
    Ok(Some(match m {
        Message::WebcamStart {
            stream,
            token,
            front,
            mode,
        } => {
            let mut body = json!({
                "stream": stream.to_wire(), "token": token.to_wire(), "front": front
            });
            if let Some(mode) = mode {
                body["mode"] = json!(mode);
            }
            body
        }
        Message::WebcamAdjust {
            stream,
            control,
            value,
        } => json!({"stream": stream.to_wire(), "control": control, "value": value}),
        Message::WebcamApproved { stream }
        | Message::WebcamStop { stream }
        | Message::WebcamKeyframe { stream } => json!({"stream": stream.to_wire()}),
        _ => return Err(()),
    }))
}
