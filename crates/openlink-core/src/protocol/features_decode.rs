//! Body decoding of the M4 feature messages (specification §11.4–§11.6).

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value};

use super::decode::{BodyResult, bounded, object_or_empty, required_str};
use super::error_code::ErrorCode;
use super::features::{
    ClipOrigin, ClipReason, ClipStatus, ClipText, ClipboardText, DismissResult, FeatureState,
    NotificationAccess, NotificationIcon, NotificationItem, NotificationSnapshot, OpaqueId,
    PackageName, png_dimensions,
};
use super::limits::{
    MAX_ICON_BYTES, MAX_ICON_DIMENSION, MAX_SAFE_INTEGER, MAX_SNAPSHOT_ITEMS, MAX_SNAPSHOT_PARTS,
};
use super::messages::Message;

const MALFORMED: ErrorCode = ErrorCode::MalformedMessage;

fn required_bool(obj: &Map<String, Value>, key: &'static str) -> BodyResult<bool> {
    obj.get(key)
        .and_then(Value::as_bool)
        .ok_or((MALFORMED, key))
}

pub(super) fn optional_bool(obj: &Map<String, Value>, key: &'static str) -> BodyResult<bool> {
    match obj.get(key) {
        None => Ok(false),
        Some(v) => v.as_bool().ok_or((MALFORMED, key)),
    }
}

/// A JSON integer in `min..=max`.
fn integer(obj: &Map<String, Value>, key: &'static str, min: u64, max: u64) -> BodyResult<u64> {
    obj.get(key)
        .and_then(Value::as_u64)
        .filter(|n| (min..=max).contains(n))
        .ok_or((MALFORMED, key))
}

fn opaque(obj: &Map<String, Value>, key: &'static str) -> BodyResult<OpaqueId> {
    OpaqueId::new(required_str(obj, key)?).map_err(|_| (MALFORMED, key))
}

fn optional_opaque(obj: &Map<String, Value>, key: &'static str) -> BodyResult<Option<OpaqueId>> {
    match obj.get(key) {
        None => Ok(None),
        Some(_) => opaque(obj, key).map(Some),
    }
}

fn optional_bounded<const MIN: usize, const MAX: usize>(
    obj: &Map<String, Value>,
    key: &'static str,
) -> BodyResult<Option<super::messages::BoundedString<MIN, MAX>>> {
    match obj.get(key) {
        None => Ok(None),
        Some(v) => bounded(v.as_str().ok_or((MALFORMED, key))?, key).map(Some),
    }
}

pub(super) fn decode_feature_state(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let notification_access = match obj.get("notification_access") {
        None => None,
        Some(v) => {
            let text = v.as_str().ok_or((MALFORMED, "notification_access"))?;
            let _: super::messages::Platform = bounded(text, "notification_access")?;
            Some(NotificationAccess::from_wire(text))
        }
    };
    Ok(Message::FeatureState(FeatureState {
        notifications_send: required_bool(obj, "notifications_send")?,
        notifications_receive: required_bool(obj, "notifications_receive")?,
        dismiss_send: required_bool(obj, "dismiss_send")?,
        dismiss_receive: required_bool(obj, "dismiss_receive")?,
        clipboard_send: required_bool(obj, "clipboard_send")?,
        clipboard_receive: required_bool(obj, "clipboard_receive")?,
        files_send: optional_bool(obj, "files_send")?,
        files_receive: optional_bool(obj, "files_receive")?,
        reply_send: optional_bool(obj, "reply_send")?,
        reply_receive: optional_bool(obj, "reply_receive")?,
        media_send: optional_bool(obj, "media_send")?,
        media_receive: optional_bool(obj, "media_receive")?,
        ring_send: optional_bool(obj, "ring_send")?,
        ring_receive: optional_bool(obj, "ring_receive")?,
        screen_send: optional_bool(obj, "screen_send")?,
        screen_receive: optional_bool(obj, "screen_receive")?,
        webcam_modes: obj
            .get("webcam_modes")
            .map(|_| integer(obj, "webcam_modes", 0, 262143).map(|n| n as u32))
            .transpose()?,
        webcam_controls: obj
            .get("webcam_controls")
            .map(|_| integer(obj, "webcam_controls", 0, 63).map(|n| n as u8))
            .transpose()?,
        webcam_send: optional_bool(obj, "webcam_send")?,
        webcam_receive: optional_bool(obj, "webcam_receive")?,
        gallery_send: optional_bool(obj, "gallery_send")?,
        notification_access,
    }))
}

fn decode_item(obj: &Map<String, Value>) -> BodyResult<NotificationItem> {
    Ok(NotificationItem {
        key: opaque(obj, "key")?,
        seq: integer(obj, "seq", 1, MAX_SAFE_INTEGER)?,
        package: PackageName::new(required_str(obj, "package")?)
            .map_err(|_| (MALFORMED, "package"))?,
        app_name: bounded(required_str(obj, "app_name")?, "app_name")?,
        title: bounded(required_str(obj, "title")?, "title")?,
        text: bounded(required_str(obj, "text")?, "text")?,
        big_text: optional_bounded(obj, "big_text")?,
        posted_ms: integer(obj, "posted_ms", 0, MAX_SAFE_INTEGER)?,
        category: optional_bounded(obj, "category")?,
        group: optional_opaque(obj, "group")?,
        dismissible: required_bool(obj, "dismissible")?,
        redacted: required_bool(obj, "redacted")?,
        icon: optional_opaque(obj, "icon")?,
        reply: optional_opaque(obj, "reply")?,
    })
}

pub(super) fn decode_notification_snapshot(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let items = match obj.get("items") {
        Some(Value::Array(items)) if items.len() <= MAX_SNAPSHOT_ITEMS => items
            .iter()
            .map(|item| match item {
                Value::Object(map) => decode_item(map),
                _ => Err((MALFORMED, "items")),
            })
            .collect::<BodyResult<Vec<_>>>()?,
        _ => return Err((MALFORMED, "items")),
    };
    let part = integer(obj, "part", 0, MAX_SNAPSHOT_PARTS - 1)?;
    Ok(Message::NotificationSnapshot(Box::new(
        NotificationSnapshot {
            snapshot: u32::try_from(integer(obj, "snapshot", 1, u64::from(u32::MAX))?)
                .map_err(|_| (MALFORMED, "snapshot"))?,
            part: u8::try_from(part).map_err(|_| (MALFORMED, "part"))?,
            last: required_bool(obj, "last")?,
            as_of: integer(obj, "as_of", 0, MAX_SAFE_INTEGER)?,
            items,
        },
    )))
}

pub(super) fn decode_notification_posted(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::NotificationPosted {
        item: Box::new(decode_item(obj)?),
        alert: required_bool(obj, "alert")?,
    })
}

pub(super) fn decode_notification_removed(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::NotificationRemoved {
        key: opaque(obj, "key")?,
        seq: integer(obj, "seq", 1, MAX_SAFE_INTEGER)?,
    })
}

pub(super) fn decode_notification_icon(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let icon = opaque(obj, "icon")?;
    let text = required_str(obj, "png")?;
    // Reject by encoded length before decoding, so an oversized value costs nothing.
    if text.is_empty() || text.len() > MAX_ICON_BYTES.div_ceil(3) * 4 {
        return Err((MALFORMED, "png"));
    }
    let png = URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| (MALFORMED, "png"))?;
    if png.len() > MAX_ICON_BYTES {
        return Err((MALFORMED, "png"));
    }
    let (width, height) = png_dimensions(&png).ok_or((MALFORMED, "png"))?;
    if !(1..=MAX_ICON_DIMENSION).contains(&width) || !(1..=MAX_ICON_DIMENSION).contains(&height) {
        return Err((MALFORMED, "png"));
    }
    Ok(Message::NotificationIcon(Box::new(NotificationIcon {
        icon,
        png,
        width,
        height,
    })))
}

fn request_id(obj: &Map<String, Value>) -> BodyResult<u32> {
    u32::try_from(integer(obj, "request", 1, u64::from(u32::MAX))?)
        .map_err(|_| (MALFORMED, "request"))
}

pub(super) fn decode_notification_dismiss(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::NotificationDismiss {
        request: request_id(obj)?,
        key: opaque(obj, "key")?,
    })
}

pub(super) fn decode_notification_dismiss_result(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let result = required_str(obj, "result")?;
    let _: super::messages::Platform = bounded(result, "result")?;
    Ok(Message::NotificationDismissResult {
        request: request_id(obj)?,
        key: opaque(obj, "key")?,
        result: DismissResult::from_wire(result),
    })
}

pub(super) fn decode_clipboard_text(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let text: ClipText = bounded(required_str(obj, "text")?, "text")?;
    // U+0000 would end the text early in Windows and Android clipboards: refuse rather than
    // truncate silently.
    if text.as_str().contains('\0') {
        return Err((MALFORMED, "text"));
    }
    let origin = required_str(obj, "origin")?;
    let _: super::messages::Platform = bounded(origin, "origin")?;
    Ok(Message::ClipboardText(Box::new(ClipboardText {
        transfer: opaque(obj, "transfer")?,
        text,
        sensitive: required_bool(obj, "sensitive")?,
        origin: ClipOrigin::from_wire(origin),
        seq: integer(obj, "seq", 1, MAX_SAFE_INTEGER)?,
    })))
}

pub(super) fn decode_clipboard_ack(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let status = required_str(obj, "status")?;
    let _: super::messages::Platform = bounded(status, "status")?;
    let reason = match obj.get("reason") {
        None => None,
        Some(v) => {
            let text = v.as_str().ok_or((MALFORMED, "reason"))?;
            let _: super::messages::Platform = bounded(text, "reason")?;
            Some(ClipReason::from_wire(text))
        }
    };
    Ok(Message::ClipboardAck {
        transfer: opaque(obj, "transfer")?,
        status: ClipStatus::from_wire(status),
        reason,
    })
}
