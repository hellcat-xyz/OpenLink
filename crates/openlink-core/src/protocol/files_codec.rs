//! Body decoding and encoding of the `file_*` messages (specification §11.7).

use serde_json::{Map, Value};

use super::decode::{BodyResult, bounded, object_or_empty, required_str};
use super::error_code::ErrorCode;
use super::files::{FileCancelReason, FileOffer, FileRejectReason, Key16, OfferedFile};
use super::limits::{MAX_OFFER_FILES, MAX_SAFE_INTEGER};
use super::messages::{Message, Platform};

const MALFORMED: ErrorCode = ErrorCode::MalformedMessage;

fn key(obj: &Map<String, Value>, name: &'static str) -> BodyResult<Key16> {
    Key16::from_wire(required_str(obj, name)?).ok_or((MALFORMED, name))
}

fn optional_key(obj: &Map<String, Value>, name: &'static str) -> BodyResult<Option<Key16>> {
    match obj.get(name) {
        None => Ok(None),
        Some(_) => key(obj, name).map(Some),
    }
}

/// A short enum string (1–32 bytes), returned verbatim for the caller's fallback mapping.
fn enum_str<'a>(obj: &'a Map<String, Value>, name: &'static str) -> BodyResult<&'a str> {
    let text = required_str(obj, name)?;
    let _: Platform = bounded(text, name)?;
    Ok(text)
}

pub(super) fn decode_file_offer(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let transfer = key(obj, "transfer")?;
    let files = match obj.get("files") {
        Some(Value::Array(items)) if (1..=MAX_OFFER_FILES).contains(&items.len()) => items
            .iter()
            .map(|item| {
                let Value::Object(map) = item else {
                    return Err((MALFORMED, "files"));
                };
                Ok(OfferedFile {
                    name: bounded(required_str(map, "name")?, "name")?,
                    size: map
                        .get("size")
                        .and_then(Value::as_u64)
                        .filter(|n| *n <= MAX_SAFE_INTEGER)
                        .ok_or((MALFORMED, "size"))?,
                })
            })
            .collect::<BodyResult<Vec<_>>>()?,
        _ => return Err((MALFORMED, "files")),
    };
    let mut total: u64 = 0;
    for file in &files {
        total = total
            .checked_add(file.size)
            .filter(|t| *t <= MAX_SAFE_INTEGER)
            .ok_or((MALFORMED, "size"))?;
    }
    Ok(Message::FileOffer(Box::new(FileOffer {
        transfer,
        files,
        token: optional_key(obj, "token")?,
    })))
}

pub(super) fn decode_file_response(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let accepted = obj
        .get("accepted")
        .and_then(Value::as_bool)
        .ok_or((MALFORMED, "accepted"))?;
    let reason = match obj.get("reason") {
        None => None,
        Some(_) => Some(FileRejectReason::from_wire(enum_str(obj, "reason")?)),
    };
    Ok(Message::FileResponse {
        transfer: key(obj, "transfer")?,
        accepted,
        reason,
        token: optional_key(obj, "token")?,
    })
}

pub(super) fn decode_file_cancel(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::FileCancel {
        transfer: key(obj, "transfer")?,
        reason: FileCancelReason::from_wire(enum_str(obj, "reason")?),
    })
}

/// The body of a `file_*` message, or `Err(())` for any other message.
pub(super) fn body(message: &Message) -> Result<Option<Value>, ()> {
    let mut body = Map::new();
    match message {
        Message::FileOffer(offer) => {
            body.insert("transfer".into(), offer.transfer.to_wire().into());
            let files: Vec<Value> = offer
                .files
                .iter()
                .map(|f| serde_json::json!({ "name": f.name.as_str(), "size": f.size }))
                .collect();
            body.insert("files".into(), Value::Array(files));
            if let Some(token) = &offer.token {
                body.insert("token".into(), token.to_wire().into());
            }
        }
        Message::FileResponse {
            transfer,
            accepted,
            reason,
            token,
        } => {
            body.insert("transfer".into(), transfer.to_wire().into());
            body.insert("accepted".into(), (*accepted).into());
            if let Some(reason) = reason {
                body.insert("reason".into(), reason.as_str().into());
            }
            if let Some(token) = token {
                body.insert("token".into(), token.to_wire().into());
            }
        }
        Message::FileCancel { transfer, reason } => {
            body.insert("transfer".into(), transfer.to_wire().into());
            body.insert("reason".into(), reason.as_str().into());
        }
        _ => return Err(()),
    }
    Ok(Some(Value::Object(body)))
}
