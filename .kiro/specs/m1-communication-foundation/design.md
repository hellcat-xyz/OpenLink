# M1 — Communication Foundation: Design

Implements `requirements.md`. Architecture context: `docs/ARCHITECTURE.md` §4 and §6.1.

## 1. Files added in M1

```
Cargo.toml                      workspace: members = ["crates/*"]; shared [workspace.dependencies] and lints
rust-toolchain.toml             channel = "1.100.1", components = ["rustfmt", "clippy"]
LICENSE  README.md  .gitignore  .gitattributes  .editorconfig
crates/openlink-core/
  Cargo.toml
  src/lib.rs
  src/protocol/{mod.rs, envelope.rs, messages.rs, decode.rs, limits.rs, error_code.rs}
  src/session/{mod.rs, config.rs, state.rs}
  src/transport/{mod.rs, loopback.rs}
  tests/{fixtures.rs, session.rs, server.rs}
crates/openlink-cli/
  Cargo.toml
  src/{main.rs, serve.rs, ping.rs}
protocol/fixtures/v1/{valid,invalid,frames}/*.json
apps/android/
  settings.gradle.kts  build.gradle.kts  gradle.properties  gradle/libs.versions.toml
  gradlew  gradlew.bat  gradle/wrapper/*
  core/build.gradle.kts
  core/src/main/kotlin/io/github/hellcatxyz/openlink/core/protocol/{Envelope.kt, Messages.kt, Decoder.kt, Limits.kt, ErrorCode.kt}
  core/src/main/kotlin/io/github/hellcatxyz/openlink/core/framing/{FrameReader.kt, FrameWriter.kt}
  core/src/main/kotlin/io/github/hellcatxyz/openlink/core/session/{ClientSession.kt, SessionConfig.kt, SessionEvent.kt}
  core/src/main/kotlin/io/github/hellcatxyz/openlink/core/transport/LoopbackTransport.kt
  core/src/test/kotlin/...         unit + fixture tests
  core/src/interopTest/kotlin/...  live tests against the Rust server (separate source set)
  app/build.gradle.kts
  app/src/main/AndroidManifest.xml  INTERNET permission only; no activities in M1
  app/src/androidTest/kotlin/...    instrumented ping test
scripts/interop.ps1
.github/workflows/ci.yml
```

Kotlin packages live under `io.github.hellcatxyz.openlink` (D-18).

## 2. Rust: `openlink-core`

### 2.1 Dependencies

| Crate | Purpose | Notes |
|---|---|---|
| `tokio` (`rt-multi-thread`, `net`, `io-util`, `time`, `sync`, `macros`) | Async runtime | |
| `tokio-util` (`codec`, `rt`) | `LengthDelimitedCodec`, `CancellationToken` | Avoids a hand-written frame codec |
| `futures-util` (`sink`) | `StreamExt`/`SinkExt` on `Framed` | |
| `bytes` | Frame buffers | Already a tokio-util dependency |
| `serde` (`derive`), `serde_json` | Message encoding | |
| `thiserror` | Error enums | |
| `tracing` | Logging | |
| dev: `proptest`, `tokio` (`test-util`) | Property tests, paused-time session tests | |

### 2.2 `protocol`

```rust
pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME_LEN: usize = 1 << 20;

pub struct MessageId(NonZeroU32);

pub struct Envelope {
    pub id: MessageId,
    pub reply_to: Option<MessageId>,
    pub message: Message,
}

pub enum Message {
    Hello(Hello),
    Ping,
    Pong,
    Error(ErrorBody),
    Goodbye(Goodbye),
}

pub struct Hello {
    pub protocol: u32,
    pub app_version: BoundedString<1, 32>,
    pub device_name: BoundedString<1, 128>,
    pub device_kind: DeviceKind,          // Desktop | Phone | Tablet | Unknown
    pub platform: Platform,               // Windows | Android | Unknown(String)
    pub capabilities: Capabilities,       // ≤ 64 unique entries, 1–64 bytes each
}
```

- `BoundedString<MIN, MAX>` validates UTF-8 byte length at construction and on deserialize, so an invalid value cannot exist in a typed message.
- Enums with fallbacks use `#[serde(other)]` or a custom `Deserialize` to map unknown strings to `Unknown` (R3.7).
- `encode(&Envelope) -> Bytes` serializes `{type, id, reply_to?, body?}`. `body` is omitted when empty.
- `decode(&[u8]) -> Result<Envelope, DecodeError>` runs the two phases:
  0. `check_depth(&[u8])`: a single pass over the bytes that tracks string state and counts `[`/`{` nesting; depth > 32 → `Fatal(MalformedFrame)`. This avoids relying on parser recursion limits, which differ between serde_json (128) and kotlinx (none, and a deep input overflows the stack).
  1. `serde_json::from_slice::<serde_json::Map<String, Value>>` → failure is `Fatal(MalformedFrame)`. serde_json already rejects invalid UTF-8 and unpaired surrogate escapes; duplicate keys resolve to the last occurrence in the generic tree.
  2. Read `type` (pattern `^[a-z][a-z0-9_]{0,63}$`, checked by hand without a regex dependency) and `id` (`Value::as_u64` in `1..=u32::MAX`, which rejects `1.0` and strings) → failure is `Fatal(MalformedMessage)`. Read optional `reply_to` the same way.
  3. Match `type`; unknown → `NonFatal { code: UnsupportedMessage, reply_to: id }`. The session turns this into `invalid_state` before `hello` (spec §5).
  4. Deserialize `body` (absent → `{}`; `null` or non-object → error) into the typed struct → failure is `NonFatal { code: MalformedMessage, reply_to: id }`. For `hello`, `protocol` is read first and a mismatch yields `UnsupportedVersion`; the session treats every `hello` failure as fatal.
- `DecodeError` carries the `ErrorCode`, whether it is fatal, and the `reply_to` when known. It never carries the raw payload (to keep peer data out of logs).

The same steps, in the same order, are implemented in Kotlin (section 4.2), so both sides report the same code for the same input. The fixtures pin this down.

### 2.3 Framing

Implemented as a hand-written `FrameCodec` (`Decoder`/`Encoder`) instead of wrapping `LengthDelimitedCodec`, so that zero-length, oversize, truncation and the first-frame limit map directly to protocol codes (D-21). Fixture tests feed `frames/*.json` through it.

### 2.4 `session`

```rust
pub enum Role { Client, Server }

pub struct SessionConfig {
    pub role: Role,
    pub local_hello: Hello,
    pub timing: Timing,           // hello_timeout, ping_interval, idle_timeout, write_timeout, close_grace
    pub outbound_capacity: usize, // default 32
}

pub enum SessionEvent {
    Established { peer: Hello },
    PongReceived { rtt: Duration },
    PeerError { code: ErrorCode },
    Closed { reason: CloseReason },
}

pub enum SessionCommand { Ping, Close }

pub struct SessionHandle { /* commands: mpsc::Sender<SessionCommand>, cancel: CancellationToken */ }

pub async fn run_session<S>(
    stream: S,
    config: SessionConfig,
    commands: mpsc::Receiver<SessionCommand>,
    events: mpsc::Sender<SessionEvent>,
    cancel: CancellationToken,
) -> CloseReason
where S: AsyncRead + AsyncWrite + Unpin + Send;
```

- Generic over the stream, so tests use `tokio::io::duplex` and M2 passes a TLS stream unchanged.
- Single task, single `select!` loop (biased: cancellation, inbound frame, commands, timers). States: `AwaitingHello` → `Established` → `Closing`. The state lives in `state.rs` as a plain enum with transition functions that are unit-tested without I/O.
- Outstanding pings: a small map `MessageId → Instant`, capped at 4 entries; when full, the oldest is dropped. This bounds memory if the peer never answers.
- Idle timer resets on every received frame. Ping timer runs only for `Role::Client`.
- Writes use `tokio::time::timeout(write_timeout, framed.send(..))`.
- `CloseReason` distinguishes local shutdown, peer goodbye (with reason), idle timeout, hello timeout, protocol error (with code), version mismatch, write timeout, I/O error, and truncated stream.

Session tests run with `#[tokio::test(start_paused = true)]` so 10 s, 30 s and 90 s timers are tested in virtual time.

### 2.5 `transport::loopback`

- `LoopbackListener::bind(addr)` checks `addr.ip().is_loopback()` before binding (R6.1). `connect(addr)` performs the same check (R6.2).
- `serve(listener, config_factory, cancel)` accepts connections and spawns one session task each. A `Semaphore` with 8 permits guards connections that have not finished the hello exchange; the permit is released on `Established` or close. When no permit is available the accepted socket is dropped immediately (R6.3). A `JoinSet` tracks sessions for shutdown (R6.5).
- The module is gated behind the `loopback-transport` cargo feature, enabled by `openlink-cli` and by tests. M2 deletes it from production builds.

## 3. Rust: `openlink-cli`

- `clap` (derive) for arguments, `tracing-subscriber` writing to **stderr** (`RUST_LOG` respected) so stdout carries only the `listening` line and ping results, `anyhow` for top-level errors. These are dev-tool-only dependencies.
- `serve`: binds, prints `listening 127.0.0.1:<port>` and flushes stdout, logs session events, shuts down on Ctrl+C through the cancellation token.
- `ping`: connects with a 5 s timeout, waits for `Established`, sends `n` pings one at a time and prints `pong <i> rtt=<ms> ms`, then closes. Round-trip times are real measurements of loopback latency, not benchmarks.
- `serve` stands in for the PC (`device_kind=desktop`); `ping` stands in for the phone (`device_kind=phone`). Both use `platform` from the build target OS and the fixed synthetic `device_name` `openlink-cli` (R6.6).

## 4. Kotlin: `apps/android/core`

### 4.1 Build

- Gradle wrapper generated from the official Gradle distribution (latest stable 9.x) with `distributionSha256Sum` set; version catalog in `gradle/libs.versions.toml` with the latest stable Kotlin, kotlinx-serialization, kotlinx-coroutines, AGP 9 and JUnit 5 at scaffolding time; `dependencyLocking { lockAllConfigurations() }` with committed lockfiles.
- JDK 25 everywhere: the Android Studio JBR locally, Temurin 25 in CI.
- `:core` applies `org.jetbrains.kotlin.jvm` and `org.jetbrains.kotlin.plugin.serialization`; `explicitApi()`; JVM bytecode target 17 (compiled by the Android Studio JBR with `--release`-style targeting); dependencies `kotlinx-serialization-json`, `kotlinx-coroutines-core`; test dependencies JUnit 5 and `kotlinx-coroutines-test`.
- An `interopTest` source set and Gradle task that is skipped unless the Gradle property `openlink.interop.addr` is set (forwarded to the test JVM as a system property), so `:core:test` never needs a running server.
- Fixture location passed to tests as a system property pointing at `../../protocol/fixtures/v1` (no copies, R4.4).

### 4.2 Protocol and framing

Mirrors the Rust types: `Envelope(id: UInt, replyTo: UInt?, message: Message)`, `sealed interface Message` with `Hello`, `Ping`, `Pong`, `Error`, `Goodbye`. Decoding follows the same numbered steps as Rust (section 2.2):

- step 0: the same byte-level depth check;
- strict UTF-8: decode bytes with a `CharsetDecoder` configured with `CodingErrorAction.REPORT` (never `String(bytes, UTF_8)`, which substitutes);
- step 1: `Json.parseToJsonElement`, then a walk over the tree (depth ≤ 32, so recursion is safe) rejecting any string or key containing an unpaired surrogate, to match serde_json;
- steps 2–4: manual envelope checks (`JsonPrimitive.isString`, `longOrNull` on non-string primitives whose content has no `.`/`e`/`E`), then `Json.decodeFromJsonElement(serializer, body)`, mapping `SerializationException` and validation failures to `DecodeError`. `Json { ignoreUnknownKeys = true }`. String limits use `encodeToByteArray().size`.

`FrameReader` reads with `DataInputStream.readInt()`, validates the length before allocating (`0` → `malformed_frame`, `> MAX` → `frame_too_large`), then `readFully`. `EOFException` before the first length byte is a clean end; anywhere else is truncation. `FrameWriter` writes length and payload to a `BufferedOutputStream` and flushes once per frame.

### 4.3 Session

`ClientSession.connect(transport, config): ClientSession` (suspend) opens the socket, then runs inside a connection-scoped `CoroutineScope(SupervisorJob() + Dispatchers.IO)`:

- reader coroutine: blocking `FrameReader.read()` loop → decode → state machine;
- writer coroutine: drains a `Channel<Envelope>(capacity = 32)`. A coroutine timeout cannot interrupt a blocking `OutputStream.write`, so each write arms a watchdog job that closes the socket when the write timeout (or the close limit while closing) expires;
- timer coroutine: ping interval and idle timeout.
- Public surface: `events: Flow<SessionEvent>`, `suspend fun ping()`, `suspend fun close()`. Closing cancels the scope and closes the socket, which unblocks the blocking read.
- Session state transitions are a pure class shared by the coroutines through a single `Mutex`, and are unit-tested without sockets.

`LoopbackTransport.connect(host, port)` resolves the address and rejects non-loopback addresses before connecting (R6.2).

Kotlin implements only the client role; the server role exists only in Rust (D-2).

## 5. Android `:app` (M1 scope)

`com.android.application` with `minSdk 29`, `targetSdk 37`, `compileSdk 37`, depending on `:core`. The manifest declares `INTERNET` and no activities: M1 ships no UI, so there is nothing to launch and nothing non-functional to show. The instrumented test reads the server port from the instrumentation argument `openlinkPort` and connects to `127.0.0.1`, which `adb reverse tcp:<port> tcp:<port>` forwards to the host. Loopback traffic is expected not to require `ACCESS_LOCAL_NETWORK`; the test confirms or refutes this, and the result is recorded.

## 6. Fixtures

All fixture files are JSON so both suites need one loader.

```jsonc
// valid/hello_unknown_kind.json — payload and its canonical re-encoding
{"payload":   {"type":"hello","id":1,"extra":true,"body":{"protocol":1,"app_version":"0.1.0","device_name":"Watch","device_kind":"watch","platform":"wearos","capabilities":[]}},
 "canonical": {"type":"hello","id":1,"body":{"protocol":1,"app_version":"0.1.0","device_name":"Watch","device_kind":"unknown","platform":"wearos","capabilities":[]}}}

// invalid/unknown_type.json
{"payload": "{\"type\":\"teleport\",\"id\":4}", "expect": {"code": "unsupported_message", "fatal": false, "reply_to": 4}}

// frames/oversized_length.json
{"hex": "00100001", "expect": {"error": "frame_too_large"}}
// frames/valid_ping.json
{"hex": "000000167b2274797065223a2270696e67222c226964223a317d", "expect": {"payload": "{\"type\":\"ping\",\"id\":1}"}}
```

Invalid payloads that are not valid UTF-8 are expressed as frames (`hex`) with `"expect": {"error": "malformed_frame"}`.

## 7. `scripts/interop.ps1`

1. `cargo build -p openlink-cli`.
2. Start `openlink-cli serve` with `Start-Process -PassThru`, redirecting stdout to a temp file; poll the file (up to 10 s) for the `listening` line and parse the address.
3. Run `gradlew.bat :core:interopTest -Popenlink.interop.addr=<addr>` with `JAVA_HOME` set to the Android Studio JBR when not already set.
4. In `finally`: stop the server process and remove the temp file. Exit with the Gradle exit code, or 1 if the server never reported its address.

## 8. CI (`.github/workflows/ci.yml`)

One `windows-latest` job (the primary platform): checkout, install the pinned Rust toolchain, `actions/setup-java` (Temurin 25, matching the local JBR); the Android SDK is not needed for `:core`; steps: fmt check, clippy, `cargo test --workspace`, `gradlew :core:test`, `scripts/interop.ps1`. Cargo and Gradle caches keyed by lockfiles. `:app` builds and instrumented tests are added in M3 when the app has content. The workflow is written in M1 but only runs after the owner pushes; it is recorded as "not yet run".

## 9. Requirement traceability

| Requirement | Verified by |
|---|---|
| R1 | Build, fmt, clippy and Gradle commands in task 8 |
| R2 | Rust `protocol` unit tests + `tests/fixtures.rs`; Kotlin `FrameReaderTest` + fixture test; proptest/random-input tests |
| R3 | Fixture suites (both); proptest "never panics" on arbitrary bytes ≤ 64 KiB; Kotlin randomized test with fixed seed |
| R4 | Fixture loaders iterate the shared directory and fail if a category is empty |
| R5 | Rust `tests/session.rs` with paused time; Kotlin session tests with short real timings |
| R6 | Rust `tests/server.rs` (non-loopback bind refused, 9th pre-hello connection dropped, shutdown within 3 s) |
| R7 | Manual run recorded in DEVELOPMENT_STATUS, plus `interop.ps1` exercising `serve` |
| R8 | `scripts/interop.ps1`; instrumented test on `Medium_Phone_API_37.0` |
| R9 | Workflow file review; DEVELOPMENT_STATUS entries |
