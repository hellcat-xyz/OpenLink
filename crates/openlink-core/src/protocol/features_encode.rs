//! Canonical JSON bodies of the M4 feature messages. Optional fields are omitted when absent.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value, json};

use super::features::{FeatureState, NotificationItem};
use super::messages::Message;

fn item_fields(item: &NotificationItem, body: &mut Map<String, Value>) {
    body.insert("key".into(), item.key.as_str().into());
    body.insert("seq".into(), item.seq.into());
    body.insert("package".into(), item.package.as_str().into());
    body.insert("app_name".into(), item.app_name.as_str().into());
    body.insert("title".into(), item.title.as_str().into());
    body.insert("text".into(), item.text.as_str().into());
    if let Some(big_text) = &item.big_text {
        body.insert("big_text".into(), big_text.as_str().into());
    }
    body.insert("posted_ms".into(), item.posted_ms.into());
    if let Some(category) = &item.category {
        body.insert("category".into(), category.as_str().into());
    }
    if let Some(group) = &item.group {
        body.insert("group".into(), group.as_str().into());
    }
    body.insert("dismissible".into(), item.dismissible.into());
    body.insert("redacted".into(), item.redacted.into());
    if let Some(icon) = &item.icon {
        body.insert("icon".into(), icon.as_str().into());
    }
    if let Some(reply) = &item.reply {
        body.insert("reply".into(), reply.as_str().into());
    }
}

fn item_value(item: &NotificationItem) -> Value {
    let mut body = Map::new();
    item_fields(item, &mut body);
    Value::Object(body)
}

fn feature_state(state: &FeatureState) -> Value {
    let mut body = Map::new();
    body.insert("notifications_send".into(), state.notifications_send.into());
    body.insert(
        "notifications_receive".into(),
        state.notifications_receive.into(),
    );
    body.insert("dismiss_send".into(), state.dismiss_send.into());
    body.insert("dismiss_receive".into(), state.dismiss_receive.into());
    body.insert("clipboard_send".into(), state.clipboard_send.into());
    body.insert("clipboard_receive".into(), state.clipboard_receive.into());
    body.insert("files_send".into(), state.files_send.into());
    body.insert("files_receive".into(), state.files_receive.into());
    // v0.2 flags are written only when set, so a v0.1 peer sees the exact v0.1 shape by default.
    for (name, on) in [
        ("reply_send", state.reply_send),
        ("reply_receive", state.reply_receive),
        ("media_send", state.media_send),
        ("media_receive", state.media_receive),
        ("ring_send", state.ring_send),
        ("ring_receive", state.ring_receive),
        ("screen_send", state.screen_send),
        ("screen_receive", state.screen_receive),
        ("webcam_send", state.webcam_send),
        ("webcam_receive", state.webcam_receive),
        ("gallery_send", state.gallery_send),
    ] {
        if on {
            body.insert(name.into(), true.into());
        }
    }
    if let Some(controls) = state.webcam_controls {
        body.insert("webcam_controls".into(), controls.into());
    }
    if let Some(modes) = state.webcam_modes {
        body.insert("webcam_modes".into(), modes.into());
    }
    if let Some(access) = state.notification_access {
        body.insert("notification_access".into(), access.as_str().into());
    }
    Value::Object(body)
}

/// The body of a feature message, `None` for an empty body, or `Err(())` for a core message.
pub(super) fn body(message: &Message) -> Result<Option<Value>, ()> {
    Ok(match message {
        Message::FeatureState(state) => Some(feature_state(state)),
        Message::NotificationSnapshotRequest => None,
        Message::NotificationSnapshot(snapshot) => Some(json!({
            "snapshot": snapshot.snapshot,
            "part": snapshot.part,
            "last": snapshot.last,
            "as_of": snapshot.as_of,
            "items": snapshot.items.iter().map(item_value).collect::<Vec<_>>(),
        })),
        Message::NotificationPosted { item, alert } => {
            let mut body = Map::new();
            item_fields(item, &mut body);
            body.insert("alert".into(), (*alert).into());
            Some(Value::Object(body))
        }
        Message::NotificationRemoved { key, seq } => Some(json!({
            "key": key.as_str(),
            "seq": seq,
        })),
        Message::NotificationIcon(icon) => Some(json!({
            "icon": icon.icon.as_str(),
            "png": URL_SAFE_NO_PAD.encode(&icon.png),
        })),
        Message::NotificationDismiss { request, key } => Some(json!({
            "request": request,
            "key": key.as_str(),
        })),
        Message::NotificationDismissResult {
            request,
            key,
            result,
        } => Some(json!({
            "request": request,
            "key": key.as_str(),
            "result": result.as_str(),
        })),
        Message::ClipboardText(clip) => Some(json!({
            "transfer": clip.transfer.as_str(),
            "text": clip.text.as_str(),
            "sensitive": clip.sensitive,
            "origin": clip.origin.as_str(),
            "seq": clip.seq,
        })),
        Message::ClipboardAck {
            transfer,
            status,
            reason,
        } => {
            let mut body = Map::new();
            body.insert("transfer".into(), transfer.as_str().into());
            body.insert("status".into(), status.as_str().into());
            if let Some(reason) = reason {
                body.insert("reason".into(), reason.as_str().into());
            }
            Some(Value::Object(body))
        }
        _ => return Err(()),
    })
}
