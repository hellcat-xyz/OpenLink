// Generates the M4 conformance fixtures (feature_state, notification_*, clipboard_*, file_*) in
// protocol/fixtures/v1. Run from the repository root:  node scripts/gen-m4-fixtures.mjs
// The output files are committed; rerun only when the specification changes. Test payloads are
// synthetic and contain no real notification or clipboard data.
import { mkdirSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { deflateSync, crc32 } from "node:zlib";

const root = "protocol/fixtures/v1";

function write(kind, name, fixture) {
  writeFileSync(`${root}/${kind}/${name}.json`, JSON.stringify(fixture, null, 2) + "\n");
}

function valid(name, note, message, payload = JSON.stringify(message), canonical = message) {
  write("valid", name, { note, state: "established", payload, canonical });
}

function invalid(name, note, payload, expect = { code: "malformed_message", fatal: false, reply_to: 7 }, state = "established") {
  write("invalid", name, { note, state, payload: typeof payload === "string" ? payload : JSON.stringify(payload), expect });
}

// ---------- PNG helpers ----------
function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body) >>> 0);
  return Buffer.concat([len, body, crc]);
}
function png(width, height) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  const row = Buffer.alloc(1 + width * 4, 0x80);
  row[0] = 0;
  const raw = Buffer.concat(Array.from({ length: height }, () => row));
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}
const b64 = (bytes) => Buffer.from(bytes).toString("base64url");

// ---------- feature_state ----------
const state = {
  notifications_send: true,
  notifications_receive: false,
  dismiss_send: false,
  dismiss_receive: true,
  clipboard_send: true,
  clipboard_receive: true,
};
// files_send and files_receive (M4.3) are optional on the wire, absent means false, and
// encoders always emit them.
const noFiles = { files_send: false, files_receive: false };
const fs1 = (body) => ({ type: "feature_state", id: 7, body });
valid("feature_state_phone", "feature_state from a phone with notification access; no file flags (absent = false)", null,
  JSON.stringify(fs1({ ...state, notification_access: "granted" })), fs1({ ...state, ...noFiles, notification_access: "granted" }));
valid("feature_state_pc", "feature_state from a PC: no notification_access field", null,
  JSON.stringify(fs1({ ...state, notifications_send: false, notifications_receive: true })),
  fs1({ ...state, ...noFiles, notifications_send: false, notifications_receive: true }));
valid("feature_state_files", "feature_state with file flags", fs1({ ...state, files_send: true, files_receive: false }));
invalid("feature_state_files_not_boolean", "File flags are JSON booleans when present", fs1({ ...state, files_send: 1 }));
valid(
  "feature_state_unknown_access_and_field",
  "Unknown notification_access decodes as unknown; unknown fields (future features) are ignored",
  null,
  JSON.stringify({ type: "feature_state", id: 7, body: { ...state, notification_access: "restricted_by_oem", screen_send: true } }),
  { type: "feature_state", id: 7, body: { ...state, ...noFiles, notification_access: "unknown" } },
);
invalid("feature_state_missing_flag", "Every flag is required", { type: "feature_state", id: 7, body: { ...state, clipboard_receive: undefined } });
invalid("feature_state_flag_not_boolean", "Flags are JSON booleans", { type: "feature_state", id: 7, body: { ...state, clipboard_send: "true" } });

// ---------- notifications ----------
const full = {
  key: "Zk3tq0Vx1yP9aB2cD4eF6g",
  seq: 41,
  package: "org.example.chat",
  app_name: "Example Chat",
  title: "Ana 👋",
  text: "Line one\nLine two – ünïcödé 漢字",
  big_text: "Line one\nLine two – ünïcödé 漢字\n\nThird line",
  posted_ms: 1798000000000,
  category: "msg",
  group: "g_7Hq2",
  dismissible: true,
  redacted: false,
  icon: "icon-Ab12",
};
const minimal = {
  key: "k1",
  seq: 1,
  package: "a",
  app_name: "A",
  title: "",
  text: "",
  posted_ms: 0,
  dismissible: false,
  redacted: true,
};
valid("notification_snapshot_request", "Empty body; canonical form omits it", { type: "notification_snapshot_request", id: 7 });
valid("notification_snapshot_part", "First part of a two-part snapshot", {
  type: "notification_snapshot", id: 7, body: { snapshot: 3, part: 0, last: false, as_of: 41, items: [full, minimal] },
});
valid("notification_snapshot_empty_last", "An empty active set is one empty final part", {
  type: "notification_snapshot", id: 7, body: { snapshot: 1, part: 0, last: true, as_of: 0, items: [] },
});
valid("notification_posted_full", "All optional fields, Unicode and newlines", {
  type: "notification_posted", id: 7, body: { ...full, alert: true },
});
valid("notification_posted_minimal", "Empty title and text are allowed", {
  type: "notification_posted", id: 7, body: { ...minimal, alert: false },
});
valid("notification_posted_limits", "Title of exactly 256 bytes (64 four-byte emoji), seq 2^53-1", {
  type: "notification_posted", id: 7, body: { ...minimal, title: "😀".repeat(64), seq: 9007199254740991, posted_ms: 9007199254740991, alert: false },
});
valid("notification_removed", "Removal by key", { type: "notification_removed", id: 7, body: { key: full.key, seq: 42 } });
valid("notification_icon", "A 2x2 RGBA PNG", { type: "notification_icon", id: 7, body: { icon: "icon-Ab12", png: b64(png(2, 2)) } });
valid("notification_dismiss", "Dismissal request", { type: "notification_dismiss", id: 7, body: { request: 5, key: full.key } });
valid("notification_dismiss_result", "Dismissal result", {
  type: "notification_dismiss_result", id: 7, reply_to: 3, body: { request: 5, key: full.key, result: "not_dismissible" },
});
valid(
  "notification_dismiss_result_unknown",
  "Unknown result decodes as failed",
  null,
  JSON.stringify({ type: "notification_dismiss_result", id: 7, body: { request: 5, key: "k", result: "maybe_later" } }),
  { type: "notification_dismiss_result", id: 7, body: { request: 5, key: "k", result: "failed" } },
);

const posted = (patch) => ({ type: "notification_posted", id: 7, body: { ...minimal, alert: false, ...patch } });
invalid("notification_posted_key_charset", "Keys are [A-Za-z0-9_-]", posted({ key: "a/b" }));
invalid("notification_posted_key_too_long", "Keys are at most 64 characters", posted({ key: "k".repeat(65) }));
invalid("notification_posted_key_empty", "Keys are at least 1 character", posted({ key: "" }));
invalid("notification_posted_title_too_long", "Title above 256 bytes (65 four-byte emoji)", posted({ title: "😀".repeat(65) }));
invalid("notification_posted_text_too_long", "Text above 1024 bytes", posted({ text: "x".repeat(1025) }));
invalid("notification_posted_big_text_too_long", "Expanded text above 4096 bytes", posted({ big_text: "x".repeat(4097) }));
invalid("notification_posted_app_name_empty", "App name is 1-64 bytes", posted({ app_name: "" }));
invalid("notification_posted_package_charset", "Package names are [A-Za-z0-9_.]", posted({ package: "com.example/../x" }));
invalid("notification_posted_seq_zero", "seq starts at 1", posted({ seq: 0 }));
invalid("notification_posted_seq_too_large", "seq above 2^53-1", posted({ seq: 9007199254740992 }));
invalid("notification_posted_seq_float", "seq is a JSON integer", '{"type":"notification_posted","id":7,"body":{"key":"k1","seq":1.0,"package":"a","app_name":"A","title":"","text":"","posted_ms":0,"dismissible":false,"redacted":true,"alert":false}}');
invalid("notification_posted_missing_alert", "alert is required", { type: "notification_posted", id: 7, body: { ...minimal } });
invalid("notification_posted_icon_charset", "Icon ids are opaque ids", posted({ icon: "../icon" }));
invalid("notification_removed_missing_seq", "seq is required", { type: "notification_removed", id: 7, body: { key: "k" } });
const snapshot = (patch) => ({ type: "notification_snapshot", id: 7, body: { snapshot: 1, part: 0, last: true, as_of: 0, items: [], ...patch } });
invalid("notification_snapshot_too_many_items", "At most 32 items per part", snapshot({ items: Array.from({ length: 33 }, (_, i) => ({ ...minimal, key: `k${i}` })) }));
invalid("notification_snapshot_part_out_of_range", "part is 0-15", snapshot({ part: 16 }));
invalid("notification_snapshot_zero", "snapshot starts at 1", snapshot({ snapshot: 0 }));
invalid("notification_snapshot_items_not_array", "items is an array", snapshot({ items: {} }));
invalid("notification_snapshot_bad_item", "Every item is validated", snapshot({ items: [{ ...minimal, key: "bad key" }] }));
const icon = (bytes) => ({ type: "notification_icon", id: 7, body: { icon: "i", png: typeof bytes === "string" ? bytes : b64(bytes) } });
invalid("notification_icon_not_png", "PNG signature required", icon(Buffer.from("GIF89a-not-a-png-image-data")));
invalid("notification_icon_too_wide", "At most 128x128 pixels", icon(png(129, 1)));
const big = Buffer.concat([png(1, 1), Buffer.alloc(16385 - png(1, 1).length)]);
invalid("notification_icon_too_many_bytes", "At most 16384 bytes", icon(big));
invalid("notification_icon_padding", "base64url without padding", icon(b64(png(1, 1)) + "=="));
invalid("notification_icon_empty", "Empty data", icon(""));
invalid("notification_dismiss_request_zero", "request is 1-4294967295", { type: "notification_dismiss", id: 7, body: { request: 0, key: "k" } });
invalid("notification_dismiss_result_missing_key", "key is required", { type: "notification_dismiss_result", id: 7, body: { request: 1, result: "dismissed" } });
invalid(
  "notification_posted_before_hello",
  "Feature messages before hello are fatal invalid_state",
  posted({}),
  { code: "invalid_state", fatal: true, reply_to: 7 },
  "awaiting_hello",
);

// ---------- clipboard ----------
const clip = (patch) => ({ type: "clipboard_text", id: 7, body: { transfer: "T0aZ9-_q", text: "hi", sensitive: false, origin: "manual", seq: 1, ...patch } });
valid("clipboard_text_unicode", "Emoji, CJK, RTL, tabs, CRLF and surrounding whitespace are preserved", clip({
  text: "  👩‍💻 Grüße, 世界, مرحبا\tTab\r\nNext line \n\n",
  sensitive: true,
  origin: "share",
  seq: 9007199254740991,
}));
valid("clipboard_text_max", "Exactly 65536 bytes", clip({ text: "é".repeat(32768), origin: "automatic" }));
valid(
  "clipboard_text_unknown_origin",
  "Unknown origin decodes as manual",
  null,
  JSON.stringify(clip({ origin: "telepathy" })),
  clip({ origin: "manual" }),
);
valid("clipboard_ack_delivered", "Receipt", { type: "clipboard_ack", id: 7, body: { transfer: "T0aZ9-_q", status: "delivered" } });
valid("clipboard_ack_rejected", "Rejection with reason", { type: "clipboard_ack", id: 7, body: { transfer: "T0aZ9-_q", status: "rejected", reason: "too_large" } });
valid(
  "clipboard_ack_unknown_values",
  "Unknown status decodes as rejected, unknown reason as other",
  null,
  JSON.stringify({ type: "clipboard_ack", id: 7, body: { transfer: "x", status: "teleported", reason: "cosmic_rays" } }),
  { type: "clipboard_ack", id: 7, body: { transfer: "x", status: "rejected", reason: "other" } },
);
invalid("clipboard_text_too_large", "65537 bytes is above the limit; never truncated", clip({ text: "a".repeat(65537) }));
invalid("clipboard_text_empty", "Empty text", clip({ text: "" }));
invalid("clipboard_text_nul", "U+0000 is refused", clip({ text: "a\u0000b" }));
invalid("clipboard_text_missing_transfer", "transfer is required", clip({ transfer: undefined }));
invalid("clipboard_text_transfer_charset", "Transfer ids are opaque ids", clip({ transfer: "t 1" }));
invalid("clipboard_text_sensitive_missing", "sensitive is required", clip({ sensitive: undefined }));
invalid("clipboard_text_seq_negative", "seq is positive", clip({ seq: -1 }));
invalid("clipboard_ack_missing_status", "status is required", { type: "clipboard_ack", id: 7, body: { transfer: "x" } });
invalid("clipboard_text_body_not_object", "Body must be an object", { type: "clipboard_text", id: 7, body: "hello" });

// ---------- files (M4.3) ----------
const T = Buffer.from([...Array(16).keys()]).toString("base64url"); // AAECAwQFBgcICQoLDA0ODw
const K = Buffer.alloc(16, 0xab).toString("base64url");
const offer = (body) => ({ type: "file_offer", id: 7, body: { transfer: T, files: [{ name: "Grüße 🎉.pdf", size: 12345 }, { name: "empty.txt", size: 0 }], ...body } });
valid("file_offer_phone", "Phone offer: two files, no token", offer({}));
valid("file_offer_pc_token", "PC offer with the data-connection token", offer({ token: K }));
valid("file_offer_max_size", "One file of 2^53-1 bytes", offer({ files: [{ name: "big.bin", size: 9007199254740991 }] }));
valid("file_offer_hostile_name", "Names are untrusted text; receivers sanitize them before use", offer({ files: [{ name: "../..\\CON:evil.exe", size: 1 }] }));
valid("file_offer_unknown_fields", "Unknown fields in the body and in file objects are ignored", null,
  JSON.stringify(offer({ files: [{ name: "a.txt", size: 1, mime: "text/plain" }], compression: "zstd" })),
  offer({ files: [{ name: "a.txt", size: 1 }] }));
invalid("file_offer_no_files", "At least one file", offer({ files: [] }));
invalid("file_offer_65_files", "At most 64 files", offer({ files: Array.from({ length: 65 }, (_, i) => ({ name: `f${i}`, size: 1 })) }));
invalid("file_offer_name_empty", "Names are 1-255 bytes", offer({ files: [{ name: "", size: 1 }] }));
invalid("file_offer_name_256_bytes", "Names are 1-255 bytes", offer({ files: [{ name: "é".repeat(128), size: 1 }] }));
invalid("file_offer_size_negative", "Sizes are non-negative integers", offer({ files: [{ name: "a", size: -1 }] }));
invalid("file_offer_size_fraction", "Sizes are integers", offer({ files: [{ name: "a", size: 1.5 }] }));
invalid("file_offer_size_2_53", "Sizes are at most 2^53-1", "{\"type\":\"file_offer\",\"id\":7,\"body\":{\"transfer\":\"" + T + "\",\"files\":[{\"name\":\"a\",\"size\":9007199254740992}]}}");
invalid("file_offer_total_overflow", "The sum of sizes is at most 2^53-1", offer({ files: [{ name: "a", size: 9007199254740991 }, { name: "b", size: 1 }] }));
invalid("file_offer_transfer_short", "Transfer ids are 16 bytes in 22 base64url characters", offer({ transfer: T.slice(0, 21) }));
invalid("file_offer_transfer_padded", "No padding", offer({ transfer: T + "==" }));
invalid("file_offer_transfer_noncanonical", "Non-zero trailing bits are not canonical", offer({ transfer: T.slice(0, 21) + "x" }));
invalid("file_offer_token_bad", "Tokens are 16 bytes in 22 base64url characters", offer({ token: "abc" }));
invalid("file_offer_files_not_array", "files is an array", offer({ files: { name: "a", size: 1 } }));
valid("file_response_accepted", "PC accepts a phone offer and issues the token", { type: "file_response", id: 7, body: { transfer: T, accepted: true, token: K } });
valid("file_response_rejected", "Declined", { type: "file_response", id: 7, body: { transfer: T, accepted: false, reason: "declined" } });
valid("file_response_unknown_reason", "Unknown reasons decode as other", null,
  JSON.stringify({ type: "file_response", id: 7, body: { transfer: T, accepted: false, reason: "on_vacation" } }),
  { type: "file_response", id: 7, body: { transfer: T, accepted: false, reason: "other" } });
invalid("file_response_missing_accepted", "accepted is required", { type: "file_response", id: 7, body: { transfer: T } });
valid("file_cancel", "Integrity failure", { type: "file_cancel", id: 7, body: { transfer: T, reason: "integrity" } });
valid("file_cancel_unknown_reason", "Unknown reasons decode as failed", null,
  JSON.stringify({ type: "file_cancel", id: 7, body: { transfer: T, reason: "solar_flare" } }),
  { type: "file_cancel", id: 7, body: { transfer: T, reason: "failed" } });
invalid("file_cancel_missing_reason", "reason is required", { type: "file_cancel", id: 7, body: { transfer: T } });

// Data-connection stream (specification §11.7.3): header, then per file the bytes and SHA-256.
mkdirSync(`${root}/files`, { recursive: true });
const contents = [Buffer.from("OpenLink synthetic file\n", "utf8"), Buffer.alloc(0), Buffer.from([0, 1, 2, 255])];
const header = Buffer.concat([Buffer.from("OLF1", "ascii"), Buffer.from(T, "base64url"), Buffer.from(K, "base64url")]);
const body = Buffer.concat(contents.flatMap((c) => [c, createHash("sha256").update(c).digest()]));
writeFileSync(`${root}/files/stream_three_files.json`, JSON.stringify({
  note: "Phone header, then three files (one empty) each followed by its SHA-256; the receiver answers 00 after verifying",
  transfer: T,
  token: K,
  header_hex: header.toString("hex"),
  files_hex: contents.map((c) => c.toString("hex")),
  stream_hex: body.toString("hex"),
  ack_hex: "00",
}, null, 2) + "\n");

console.log("M4 fixtures written");
