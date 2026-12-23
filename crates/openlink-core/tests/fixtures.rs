//! Runs every shared conformance fixture in protocol/fixtures/v1 (specification §13).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use bytes::BytesMut;
use openlink_core::protocol::{ConnState, FrameCodec, FrameError, decode, encode_value};
use proptest::prelude::*;
use serde_json::Value;
use tokio_util::codec::Decoder;

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../protocol/fixtures/v1")
}

fn load(category: &str) -> Vec<(String, Value)> {
    let dir = fixtures_dir().join(category);
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no fixtures in {}", dir.display());
    files
        .into_iter()
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
            (name, value)
        })
        .collect()
}

fn state(value: &Value) -> ConnState {
    match value["state"].as_str() {
        Some("awaiting_hello") => ConnState::AwaitingHello,
        Some("established") | None => ConnState::Established,
        Some(other) => panic!("unknown state {other}"),
    }
}

#[test]
fn valid_fixtures_round_trip_to_canonical() {
    for (name, fixture) in load("valid") {
        let payload = fixture["payload"].as_str().unwrap();
        let envelope = decode(payload.as_bytes(), state(&fixture))
            .unwrap_or_else(|e| panic!("{name}: expected valid, got {e}"));
        assert_eq!(encode_value(&envelope), fixture["canonical"], "{name}");
    }
}

#[test]
fn invalid_fixtures_produce_expected_errors() {
    for (name, fixture) in load("invalid") {
        let payload = fixture["payload"].as_str().unwrap();
        let expect = &fixture["expect"];
        let error = match decode(payload.as_bytes(), state(&fixture)) {
            Ok(envelope) => panic!("{name}: expected error, decoded {envelope:?}"),
            Err(error) => error,
        };
        assert_eq!(error.code.as_str(), expect["code"], "{name}: code");
        assert_eq!(Value::Bool(error.fatal), expect["fatal"], "{name}: fatal");
        let reply_to = error.reply_to.map(|id| Value::from(id.get()));
        assert_eq!(
            reply_to.as_ref(),
            expect.get("reply_to"),
            "{name}: reply_to"
        );
    }
}

fn hex(text: &str) -> Vec<u8> {
    assert!(text.len().is_multiple_of(2));
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// Reads frames from the start of a stream, as specified for `frames/*.json`.
fn read_all(bytes: &[u8]) -> Vec<Value> {
    let mut codec = FrameCodec::new();
    let mut buf = BytesMut::from(bytes);
    let mut results = Vec::new();
    let error_value = |e: FrameError| match e {
        FrameError::Truncated => "truncated".to_string(),
        other => other.peer_code().unwrap().as_str().to_string(),
    };
    loop {
        let next = match codec.decode(&mut buf) {
            Ok(None) => codec.decode_eof(&mut buf),
            other => other,
        };
        match next {
            Ok(Some(frame)) => {
                let entry = match decode(&frame, ConnState::Established) {
                    Ok(_) => {
                        serde_json::json!({ "payload": String::from_utf8(frame.to_vec()).unwrap() })
                    }
                    Err(e) => serde_json::json!({ "decode": e.code.as_str() }),
                };
                results.push(entry);
            }
            Ok(None) => return results,
            Err(e) => {
                results.push(serde_json::json!({ "error": error_value(e) }));
                return results;
            }
        }
    }
}

#[test]
fn frame_fixtures_read_as_expected() {
    for (name, fixture) in load("frames") {
        let bytes = hex(fixture["hex"].as_str().unwrap());
        assert_eq!(Value::Array(read_all(&bytes)), fixture["expect"], "{name}");
    }
}

#[test]
fn one_mebibyte_of_open_brackets_is_malformed() {
    let payload = vec![b'['; 1 << 20];
    let error = decode(&payload, ConnState::Established).unwrap_err();
    assert_eq!(error.code.as_str(), "malformed_frame");
    assert!(error.fatal);
}

proptest! {
    #[test]
    fn decode_never_panics_on_arbitrary_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..65_536)) {
        let _ = decode(&bytes, ConnState::AwaitingHello);
        let _ = decode(&bytes, ConnState::Established);
        let _ = read_all(&bytes);
    }

    #[test]
    fn decode_never_panics_on_arbitrary_json(value in arbitrary_json()) {
        let bytes = value.to_string().into_bytes();
        let _ = decode(&bytes, ConnState::AwaitingHello);
        let _ = decode(&bytes, ConnState::Established);
    }

    #[test]
    fn envelope_shaped_json_never_panics(
        type_name in "[a-z_]{1,8}",
        id in any::<i64>(),
        body in arbitrary_json(),
    ) {
        let value = serde_json::json!({ "type": type_name, "id": id, "body": body });
        let bytes = value.to_string().into_bytes();
        let _ = decode(&bytes, ConnState::AwaitingHello);
        let _ = decode(&bytes, ConnState::Established);
    }
}

fn arbitrary_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        any::<f64>()
            .prop_filter("finite", |f| f.is_finite())
            .prop_map(Value::from),
        ".{0,40}".prop_map(Value::String),
    ];
    leaf.prop_recursive(6, 256, 10, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..10).prop_map(Value::Array),
            proptest::collection::btree_map("[a-z_]{0,12}", inner, 0..10)
                .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}
