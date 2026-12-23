# M1 — Communication Foundation: Requirements

## Goal

Two independent implementations of protocol v1 (Rust engine and Kotlin `:core`) exchange `hello`, `ping` and `pong` over loopback TCP, handle every malformed input as specified, and prove interoperability with shared fixtures and live tests. No user data, no TLS, no UI.

Normative reference: `protocol/specification.md` §2.2, §3–§6, §12–§13.

## Out of scope

TLS, identities, pairing, discovery, reconnection, desktop app, Android UI, any feature capability. These belong to M2 and later.

## Requirements

### R1 Repository scaffolding

1. WHEN `cargo build --workspace` runs on a clean checkout THEN it SHALL succeed with the toolchain pinned in `rust-toolchain.toml`.
2. WHEN `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` run THEN both SHALL pass.
3. WHEN `gradlew.bat :core:test :app:assembleDebug` runs in `apps/android` with the Android Studio JBR THEN it SHALL succeed using the committed Gradle wrapper and version catalog.
4. The repository SHALL contain `LICENSE` (MIT), `README.md` (purpose, status, build commands), `.gitignore`, `.gitattributes` (LF for fixtures and scripts) and `.editorconfig`.
5. `crates/openlink-core` SHALL have no dependency on Tauri or any UI crate, and SHALL declare `#![forbid(unsafe_code)]`.
6. `apps/android/core` SHALL have no dependency on the Android SDK.

### R2 Framing

1. WHEN a frame is encoded THEN it SHALL be a 4-byte big-endian length followed by that many payload bytes.
2. WHEN a receiver reads a length of 0 THEN it SHALL fail with `malformed_frame` without reading further.
3. WHEN a receiver reads a length greater than 1,048,576 THEN it SHALL fail with `frame_too_large` without allocating or reading the payload.
4. WHEN the stream ends in the middle of a length prefix or payload THEN the receiver SHALL report a truncated-stream error, distinct from a clean end of stream between frames.
5. WHEN a payload is not valid UTF-8, contains an escape producing an unpaired surrogate, nests deeper than 32 levels, is not valid JSON, or is not a JSON object THEN decoding SHALL fail with `malformed_frame`. Nesting depth SHALL be checked before full parsing.
6. WHEN any framing error except a truncated stream occurs THEN the side SHALL stop reading, send `error` and `goodbye` (`protocol_error`) within the 2 s close limit, and close.
7. WHEN the first frame of a connection declares a length above 65,536 bytes THEN the receiver SHALL fail with `frame_too_large` without reading the payload.
8. WHEN a peer sends a frame slowly (for example one byte per second) THEN the hello and idle deadlines SHALL still expire on schedule, because only complete frames reset them.

### R3 Messages and decoding

1. Both implementations SHALL encode and decode `hello`, `ping`, `pong`, `error` and `goodbye` exactly as specified in §4 and §6.1.
2. WHEN `type` or `id` is missing or ill-typed, `type` does not match `^[a-z][a-z0-9_]{0,63}$`, `id` or `reply_to` is out of range or not a JSON integer (`1.0`, `1e0`, `"1"`) THEN decoding SHALL fail with fatal `malformed_message`.
3. WHEN `type` is well-formed but unknown THEN decoding SHALL produce `unsupported_message` with `reply_to` set to the message `id`, and the session SHALL continue.
4. WHEN a known type other than `hello` has an invalid body (null or non-object body, missing required field, wrong JSON type, limit exceeded) THEN decoding SHALL produce non-fatal `malformed_message` with `reply_to` set. String limits SHALL be measured in UTF-8 bytes.
5. WHEN a message contains unknown top-level or body fields THEN they SHALL be ignored.
6. WHEN `body` is absent THEN it SHALL be treated as `{}`.
7. Unknown enum values in `device_kind`, `platform`, `error.code` and `goodbye.reason` SHALL decode to the documented fallback values instead of failing.
8. Decoding SHALL never panic (Rust) or throw anything other than the implementation's typed decode error (Kotlin). Verified by: Rust proptest with arbitrary byte sequences and arbitrary JSON values up to 64 KiB (default 256 cases, 10 000 in the task 9 run); Kotlin randomized test with 10 000 cases and a fixed seed; and fixtures with 1 MiB of `[` characters in both suites.
9. WHEN a payload contains a duplicate key THEN the last occurrence SHALL win, in both implementations.

### R4 Shared fixtures

1. `protocol/fixtures/v1/valid/` SHALL contain at least one fixture per M1 message type, including variants with absent `body`, unknown fields, unknown enum values and a duplicate key. Each fixture holds a `payload` and its `canonical` encoding (specification §13).
2. `protocol/fixtures/v1/invalid/` SHALL contain at least one fixture per error path in R2.5, R3.2, R3.3, R3.4 and R5.3–R5.5, each stating the connection state, expected error code and fatality.
3. `protocol/fixtures/v1/frames/` SHALL contain at least: a valid frame, a zero-length frame, an oversized length prefix, a truncated prefix and a truncated payload.
4. WHEN the Rust and Kotlin test suites run THEN each SHALL load every fixture from the shared directory (no copies), and for valid fixtures decode `payload`, re-encode it and compare it with `canonical` as JSON values.

### R5 Session behavior

1. WHEN a connection is established THEN each side SHALL send `hello` immediately as its first message.
2. WHEN the peer's `hello` does not arrive within 10 s THEN the side SHALL send `goodbye` (`protocol_error`) and close.
3. WHEN the first message received is neither `hello` nor `goodbye` (including an unknown type) THEN the side SHALL send `error` (`invalid_state`) and `goodbye` (`protocol_error`) and close. WHEN it is `goodbye` THEN the side SHALL close.
4. WHEN a second `hello` arrives in an established session THEN the side SHALL treat it as `invalid_state` (fatal).
5. WHEN the peer's `hello.protocol` is missing, not an integer, or not 1 THEN the side SHALL send `error` (`unsupported_version`) and `goodbye` (`unsupported_version`) and close, before validating other `hello` fields. WHEN `protocol` is 1 and another `hello` field is invalid THEN the side SHALL treat it as fatal `malformed_message`.
6. WHILE a session is established the client SHALL send `ping` every 30 s.
7. WHEN either side receives `ping` THEN it SHALL reply with `pong` whose `reply_to` equals the ping's `id`.
8. WHEN the client receives a `pong` THEN it SHALL report the round-trip time for the matching ping. A `pong` with an unknown `reply_to` SHALL be ignored with a debug log entry.
9. WHEN no frame has been received for 90 s THEN the side SHALL send `goodbye` (`idle_timeout`) and close.
10. WHEN a local close is requested THEN the side SHALL send `goodbye` (`shutdown`), shut down its write half, wait at most 2 s for the peer to close, and close.
11. WHEN a `goodbye` is received THEN the side SHALL close without sending further messages and report the peer's reason.
12. WHEN a single frame write does not complete within 10 s THEN the side SHALL close the connection. Writes made while closing SHALL share the 2 s close limit.
13. Message ids SHALL start at 1 and increase by 1 per sent message on each connection.
14. All timing values in R5 SHALL be configurable for tests, with the specification values as defaults.

### R6 Transport and resource limits

1. The plaintext listener SHALL refuse to bind to any non-loopback address, returning an error that names the restriction.
2. The plaintext client SHALL refuse to connect to any non-loopback address.
3. WHEN 8 connections are open that have not completed the hello exchange, or 16 connections are open in total, THEN further incoming connections SHALL be closed immediately, and a log entry SHALL be written at most once per second.
4. The per-connection outbound queue SHALL hold at most 32 messages and apply back-pressure when full; the session event channel SHALL hold at most 32 events; at most 4 pings SHALL be outstanding, the oldest being forgotten first. Verified by a test that fills each and by code review that no unbounded channel or collection fed by the network exists.
5. WHEN the server is asked to shut down THEN it SHALL stop accepting connections, send `goodbye` (`shutdown`) on every session, and finish within 3 s.
6. All M1 traffic SHALL be synthetic: the CLI, tests and the Android test use fixed device names (`openlink-cli`, `openlink-test`) and no hostname, account or device data.

### R7 Developer tool

1. `openlink-cli serve [--port <n>]` SHALL listen on `127.0.0.1` (port 0 by default), print `listening <addr>` as its first stdout line, write all logs to stderr, and serve sessions until Ctrl+C, then shut down gracefully.
2. `openlink-cli ping --addr <addr> [--count <n>]` SHALL identify itself with `device_kind=phone` (it plays the client role), connect, complete the hello exchange, send `n` pings (default 3), print each measured round-trip time, close with `goodbye`, and exit 0 on success or non-zero with an error message on failure.

### R8 Interoperability

1. `scripts/interop.ps1` SHALL build `openlink-cli`, start `serve` on a free loopback port, run the Kotlin interop tests against it, stop the server, and exit non-zero if any step fails. It SHALL not leave the server running after it exits, including on failure.
2. The Kotlin interop tests SHALL cover: hello exchange; at least 3 ping/pong round trips; an unknown message type answered with `unsupported_message` while the session stays open; graceful close in both directions; and an oversized frame causing the Rust server to close the connection.
3. An instrumented test in `:app` SHALL run the hello exchange and 3 ping/pong round trips from the Android runtime against `openlink-cli serve`, reached through `adb reverse` on `127.0.0.1`, and pass on `Medium_Phone_API_37.0`. If loopback traffic turns out to need `ACCESS_LOCAL_NETWORK`, the test grants it with `GrantPermissionRule` and the finding is recorded.

### R9 Automation and records

1. `.github/workflows/ci.yml` SHALL run formatting, clippy, Rust tests, Kotlin `:core` tests and the interop script on every push and pull request. (Defined in M1; it runs only once the owner pushes to GitHub.)
2. `docs/DEVELOPMENT_STATUS.md` SHALL contain, for the final task 9 run, each command with its exit code, test counts (passed/failed/ignored) and duration, plus a list of failed runs during M1 and what was changed. M1 is complete only when every command in task 9 exits 0.
