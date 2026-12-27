// Writes the v0.3 screen-mirroring conformance fixtures (specification Â§11.11).
// Run from the repository root: node scripts/gen-screen-fixtures.mjs
import { writeFileSync } from "node:fs";

const S = "AAECAwQFBgcICQoLDA0ODw"; // stream id, bytes 00..0f
const T = "EBESExQVFhcYGRobHB0eHw"; // token, bytes 10..1f
const dir = "protocol/fixtures/v1";

function valid(name, note, type, body, canonicalBody = body) {
  const payload = JSON.stringify({ type, id: 7, body });
  const canonical = { type, id: 7, body: canonicalBody };
  writeFileSync(`${dir}/valid/${name}.json`, JSON.stringify({ note, state: "established", payload, canonical }, null, 2) + "\n");
}

function invalid(name, note, type, body) {
  const payload = JSON.stringify({ type, id: 7, body });
  const expect = { code: "malformed_message", fatal: false, reply_to: 7 };
  writeFileSync(`${dir}/invalid/${name}.json`, JSON.stringify({ note, state: "established", payload, expect }, null, 2) + "\n");
}

valid("screen_start", "PC asks the phone to share its screen", "screen_start", { stream: S, token: T, short_side: 1080, fps: 60, bitrate: 10000000 });
valid("screen_status_waiting", "Waiting for Android's consent; video fields absent", "screen_status", { stream: S, state: "waiting" });
valid(
  "screen_status_streaming",
  "Actual encoder parameters",
  "screen_status",
  { stream: S, state: "streaming", width: 1072, height: 2384, fps: 60, bitrate: 6000000, encoder: "c2.exynos.h264.encoder", hardware: true },
);
valid("screen_status_unknown_state", "Unknown states decode as unknown and are re-encoded verbatim as unknown", "screen_status", { stream: S, state: "paused" }, { stream: S, state: "unknown" });
valid("screen_control_keyframe", "IDR request only", "screen_control", { stream: S, keyframe: true });
valid("screen_control_quality", "New quality bounds; keyframe false is omitted", "screen_control", { stream: S, keyframe: false, short_side: 720, fps: 30, bitrate: 3000000 }, { stream: S, short_side: 720, fps: 30, bitrate: 3000000 });
valid("screen_stop", "Stream ended", "screen_stop", { stream: S, reason: "stopped_local" });
valid("screen_stop_unknown_reason", "Unknown reasons decode as failed", "screen_stop", { stream: S, reason: "cosmic_ray" }, { stream: S, reason: "failed" });

invalid("screen_start_fps_zero", "fps is 1 to 60", "screen_start", { stream: S, token: T, short_side: 1080, fps: 0, bitrate: 10000000 });
invalid("screen_start_fps_high", "fps is 1 to 60", "screen_start", { stream: S, token: T, short_side: 1080, fps: 61, bitrate: 10000000 });
invalid("screen_start_no_token", "A start needs the single-use token", "screen_start", { stream: S, short_side: 1080, fps: 60, bitrate: 10000000 });
invalid("screen_start_bad_stream", "Stream ids are canonical 16-byte keys", "screen_start", { stream: "AAECAwQFBgcICQoLDA0ODx", token: T, short_side: 1080, fps: 60, bitrate: 10000000 });
invalid("screen_start_bitrate_low", "bitrate is 100000 to 50000000", "screen_start", { stream: S, token: T, short_side: 1080, fps: 60, bitrate: 99999 });
invalid("screen_status_half_size", "width and height come together", "screen_status", { stream: S, state: "streaming", width: 1080 });
invalid("screen_status_huge", "Dimensions are at most 4096", "screen_status", { stream: S, state: "streaming", width: 8192, height: 4096 });
invalid("screen_control_partial_quality", "Quality fields come as a complete set", "screen_control", { stream: S, fps: 30 });
invalid("screen_stop_no_reason", "reason is required", "screen_stop", { stream: S });

// feature_state with the v0.3 flags.
{
  const body = {
    notifications_send: false, notifications_receive: false, dismiss_send: false, dismiss_receive: false,
    clipboard_send: false, clipboard_receive: false, files_send: false, files_receive: false,
    screen_send: true, screen_receive: false,
  };
  const canonicalBody = { ...body };
  delete canonicalBody.screen_receive;
  valid("feature_state_screen", "v0.3 screen flag; false optional flags are omitted", "feature_state", body, canonicalBody);
}
