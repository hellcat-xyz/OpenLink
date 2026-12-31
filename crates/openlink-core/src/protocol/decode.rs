use serde_json::{Map, Value};

use super::envelope::{Envelope, MessageId};
use super::error_code::ErrorCode;
use super::features_decode as fd;
use super::json_check::{self, ScanError};
use super::limits::{MAX_API_LEVEL, MAX_TYPE_LEN, PROTOCOL_VERSION};
use super::messages::{
    Battery, BoundedString, Capabilities, Capability, DeviceInfo, DeviceKind, ErrorBody, Goodbye,
    GoodbyeReason, Hello, Message, PairRejectReason, Platform, PowerSource,
};

/// The connection state that decides which messages are allowed (specification §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnState {
    /// The peer's `hello` has not been received yet.
    AwaitingHello,
    /// Both hellos have been exchanged.
    Established,
}

/// A payload could not be accepted. Carries exactly what the receiver needs to answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code} ({detail})")]
pub struct DecodeError {
    /// Error code to report to the peer.
    pub code: ErrorCode,
    /// Whether the connection must be closed.
    pub fatal: bool,
    /// The offending message's id, when it could be read.
    pub reply_to: Option<MessageId>,
    /// Short diagnostic for logs. Never contains peer data.
    pub detail: &'static str,
}

impl DecodeError {
    fn fatal(code: ErrorCode, reply_to: Option<MessageId>, detail: &'static str) -> Self {
        Self {
            code,
            fatal: true,
            reply_to,
            detail,
        }
    }

    fn non_fatal(code: ErrorCode, reply_to: MessageId, detail: &'static str) -> Self {
        Self {
            code,
            fatal: false,
            reply_to: Some(reply_to),
            detail,
        }
    }
}

/// A body field violated the specification. The `&'static str` names the field for logs.
pub(super) type BodyResult<T> = Result<T, (ErrorCode, &'static str)>;

/// Decodes one frame payload received in `state`.
///
/// Phase 1 parses strict JSON into a generic tree; phase 2 checks the envelope; phase 3 applies
/// the connection-state rules; phase 4 maps the body of a known type.
pub fn decode(payload: &[u8], state: ConnState) -> Result<Envelope, DecodeError> {
    use ErrorCode::{InvalidState, MalformedFrame, MalformedMessage, UnsupportedMessage};

    json_check::scan(payload).map_err(|e| {
        let detail = match e {
            ScanError::TooDeep => "nesting too deep",
            ScanError::ControlCharacter => "raw control character in string",
        };
        DecodeError::fatal(MalformedFrame, None, detail)
    })?;
    // serde_json rejects invalid UTF-8, unpaired surrogate escapes, non-object roots and numbers
    // outside the f64 range. It parses and validates every occurrence of a repeated key before the
    // last one wins (specification §3); the Kotlin decoder scans tokens to get the same result.
    let root: Map<String, Value> = serde_json::from_slice(payload)
        .map_err(|_| DecodeError::fatal(MalformedFrame, None, "not a strict JSON object"))?;

    // `id` is read first so that every later envelope error can name the offending message.
    let id = root
        .get("id")
        .and_then(Value::as_u64)
        .and_then(MessageId::from_u64)
        .ok_or(DecodeError::fatal(MalformedMessage, None, "id"))?;
    let type_name = root
        .get("type")
        .and_then(Value::as_str)
        .filter(|t| is_valid_type(t))
        .ok_or(DecodeError::fatal(MalformedMessage, Some(id), "type"))?;
    let reply_to = match root.get("reply_to") {
        None => None,
        Some(v) => Some(
            v.as_u64()
                .and_then(MessageId::from_u64)
                .ok_or(DecodeError::fatal(MalformedMessage, Some(id), "reply_to"))?,
        ),
    };
    let body = root.get("body");

    let message = match (state, type_name) {
        (ConnState::AwaitingHello, "hello") => decode_hello(body)
            .map(Message::Hello)
            .map_err(|(code, detail)| DecodeError::fatal(code, Some(id), detail))?,
        (ConnState::AwaitingHello, "goodbye") => decode_goodbye(body)
            .map_err(|(code, detail)| DecodeError::fatal(code, Some(id), detail))?,
        (ConnState::AwaitingHello, _) => {
            return Err(DecodeError::fatal(InvalidState, Some(id), "expected hello"));
        }
        (ConnState::Established, "hello") => {
            return Err(DecodeError::fatal(InvalidState, Some(id), "second hello"));
        }
        (ConnState::Established, known) => match known {
            "ping" => object_or_empty(body).map(|_| Message::Ping),
            "pong" => object_or_empty(body).map(|_| Message::Pong),
            "error" => decode_error(body),
            "goodbye" => decode_goodbye(body),
            "pair_request" => decode_pair_request(body),
            "pair_challenge" => decode_pair_challenge(body),
            "pair_accepted" => object_or_empty(body).map(|_| Message::PairAccepted),
            "pair_rejected" => decode_pair_rejected(body),
            "unpair" => object_or_empty(body).map(|_| Message::Unpair),
            "device_info" => decode_device_info(body),
            "battery" => decode_battery(body),
            "feature_state" => fd::decode_feature_state(body),
            "notification_snapshot_request" => {
                object_or_empty(body).map(|_| Message::NotificationSnapshotRequest)
            }
            "notification_snapshot" => fd::decode_notification_snapshot(body),
            "notification_posted" => fd::decode_notification_posted(body),
            "notification_removed" => fd::decode_notification_removed(body),
            "notification_icon" => fd::decode_notification_icon(body),
            "notification_dismiss" => fd::decode_notification_dismiss(body),
            "notification_dismiss_result" => fd::decode_notification_dismiss_result(body),
            "notification_reply" => super::ext::decode_reply(body),
            "notification_reply_result" => super::ext::decode_reply_result(body),
            "media_state" => super::ext::decode_media_state(body),
            "media_artwork" => super::ext::decode_media_artwork(body),
            "media_control" => super::ext::decode_media_control(body),
            "media_control_result" => super::ext::decode_media_control_result(body),
            "ring_request" => super::ext::decode_ring_request(body),
            "ring_stop" => super::ext::decode_ring_stop(body),
            "ring_state" => super::ext::decode_ring_state(body),
            "clipboard_text" => fd::decode_clipboard_text(body),
            "clipboard_ack" => fd::decode_clipboard_ack(body),
            "file_offer" => super::files_codec::decode_file_offer(body),
            "file_response" => super::files_codec::decode_file_response(body),
            "file_cancel" => super::files_codec::decode_file_cancel(body),
            "explorer_open" => object_or_empty(body).and_then(|o| {
                if o.len() != 1 {
                    return Err((ErrorCode::MalformedMessage, "token"));
                }
                let token = super::Key16::from_wire(required_str(o, "token")?)
                    .ok_or((ErrorCode::MalformedMessage, "token"))?;
                Ok(Message::ExplorerOpen { token })
            }),
            "explorer_reset" => object_or_empty(body).and_then(|o| {
                if !o.is_empty() {
                    return Err((ErrorCode::MalformedMessage, "reset"));
                }
                Ok(Message::ExplorerReset)
            }),
            "gallery_open" => object_or_empty(body).and_then(|o| {
                let token = super::Key16::from_wire(required_str(o, "token")?)
                    .ok_or((ErrorCode::MalformedMessage, "token"))?;
                Ok(Message::GalleryOpen { token })
            }),
            "gallery_changed" => object_or_empty(body).and_then(|o| {
                let reset = fd::optional_bool(o, "reset")?;
                Ok(Message::GalleryChanged { reset })
            }),
            "webcam_start" | "webcam_approved" | "webcam_stop" | "webcam_keyframe"
            | "webcam_adjust" => super::webcam::decode(known, body),
            "screen_start" => super::screen::decode_screen_start(body),
            "screen_status" => super::screen::decode_screen_status(body),
            "screen_control" => super::screen::decode_screen_control(body),
            "screen_stop" => super::screen::decode_screen_stop(body),
            _ => {
                return Err(DecodeError::non_fatal(
                    UnsupportedMessage,
                    id,
                    "unknown type",
                ));
            }
        }
        .map_err(|(code, detail)| DecodeError::non_fatal(code, id, detail))?,
    };

    Ok(Envelope {
        id,
        reply_to,
        message,
    })
}

/// `^[a-z][a-z0-9_]{0,63}$`.
fn is_valid_type(t: &str) -> bool {
    let bytes = t.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_TYPE_LEN
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

static EMPTY: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(Map::new);

pub(super) fn object_or_empty(body: Option<&Value>) -> BodyResult<&Map<String, Value>> {
    match body {
        None => Ok(&EMPTY),
        Some(Value::Object(map)) => Ok(map),
        Some(_) => Err((ErrorCode::MalformedMessage, "body is not an object")),
    }
}

pub(super) fn required_str<'a>(
    obj: &'a Map<String, Value>,
    key: &'static str,
) -> BodyResult<&'a str> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or((ErrorCode::MalformedMessage, key))
}

pub(super) fn bounded<const MIN: usize, const MAX: usize>(
    value: &str,
    key: &'static str,
) -> BodyResult<BoundedString<MIN, MAX>> {
    BoundedString::new(value).map_err(|_| (ErrorCode::MalformedMessage, key))
}

fn decode_hello(body: Option<&Value>) -> BodyResult<Hello> {
    // An absent body has no protocol field, which is a version problem, not a schema problem.
    let obj = match body {
        None => return Err((ErrorCode::UnsupportedVersion, "protocol")),
        Some(_) => object_or_empty(body)?,
    };
    // `protocol` is checked first and alone so a future version may change everything else.
    if obj.get("protocol").and_then(Value::as_u64) != Some(PROTOCOL_VERSION) {
        return Err((ErrorCode::UnsupportedVersion, "protocol"));
    }
    let capabilities = match obj.get("capabilities") {
        Some(Value::Array(items)) => {
            let names = items
                .iter()
                .map(|item| {
                    item.as_str()
                        .ok_or((ErrorCode::MalformedMessage, "capabilities"))
                        .and_then(|s| bounded(s, "capabilities"))
                })
                .collect::<BodyResult<Vec<Capability>>>()?;
            Capabilities::new(names).map_err(|_| (ErrorCode::MalformedMessage, "capabilities"))?
        }
        _ => return Err((ErrorCode::MalformedMessage, "capabilities")),
    };
    let device_kind = required_str(obj, "device_kind")?;
    // Validate the length even though unknown values fall back to `unknown`.
    let _: Platform = bounded(device_kind, "device_kind")?;
    Ok(Hello {
        app_version: bounded(required_str(obj, "app_version")?, "app_version")?,
        device_name: bounded(required_str(obj, "device_name")?, "device_name")?,
        device_kind: DeviceKind::from_wire(device_kind),
        platform: bounded(required_str(obj, "platform")?, "platform")?,
        capabilities,
    })
}

fn decode_error(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let code = ErrorCode::from_wire(required_str(obj, "code")?);
    let message = match obj.get("message") {
        None => None,
        Some(v) => Some(bounded(
            v.as_str().ok_or((ErrorCode::MalformedMessage, "message"))?,
            "message",
        )?),
    };
    Ok(Message::Error(ErrorBody { code, message }))
}

fn decode_goodbye(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let reason = GoodbyeReason::from_wire(required_str(obj, "reason")?);
    Ok(Message::Goodbye(Goodbye { reason }))
}

/// A base64url value without padding that decodes to exactly `N` bytes.
fn fixed_bytes<const N: usize>(obj: &Map<String, Value>, key: &'static str) -> BodyResult<[u8; N]> {
    use base64::Engine as _;
    let text = required_str(obj, key)?;
    // Reject before decoding so an oversized value costs nothing.
    if text.len() != (N * 4).div_ceil(3) {
        return Err((ErrorCode::MalformedMessage, key));
    }
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| (ErrorCode::MalformedMessage, key))?;
    <[u8; N]>::try_from(bytes.as_slice()).map_err(|_| (ErrorCode::MalformedMessage, key))
}

fn decode_pair_request(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::PairRequest {
        proof: fixed_bytes(obj, "proof")?,
    })
}

fn decode_pair_challenge(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::PairChallenge {
        nonce: fixed_bytes(obj, "nonce")?,
    })
}

fn decode_pair_rejected(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    Ok(Message::PairRejected {
        reason: PairRejectReason::from_wire(required_str(obj, "reason")?),
    })
}

fn decode_device_info(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let api_level = match obj.get("api_level") {
        None => None,
        Some(v) => Some(
            v.as_u64()
                .filter(|n| (1..=MAX_API_LEVEL).contains(n))
                .and_then(|n| u32::try_from(n).ok())
                .ok_or((ErrorCode::MalformedMessage, "api_level"))?,
        ),
    };
    Ok(Message::DeviceInfo(DeviceInfo {
        model: bounded(required_str(obj, "model")?, "model")?,
        manufacturer: bounded(required_str(obj, "manufacturer")?, "manufacturer")?,
        os_version: bounded(required_str(obj, "os_version")?, "os_version")?,
        api_level,
    }))
}

fn decode_battery(body: Option<&Value>) -> BodyResult<Message> {
    let obj = object_or_empty(body)?;
    let level = obj
        .get("level")
        .and_then(Value::as_u64)
        .filter(|n| *n <= 100)
        .and_then(|n| u8::try_from(n).ok())
        .ok_or((ErrorCode::MalformedMessage, "level"))?;
    let charging = obj
        .get("charging")
        .and_then(Value::as_bool)
        .ok_or((ErrorCode::MalformedMessage, "charging"))?;
    let plugged = required_str(obj, "plugged")?;
    let _: Platform = bounded(plugged, "plugged")?;
    Ok(Message::Battery(Battery {
        level,
        charging,
        plugged: PowerSource::from_wire(plugged),
    }))
}
