# M1 — Communication Foundation: Tasks

Work top to bottom. Each task lists the requirements it satisfies and how it is verified. A task is done only when its verification has actually run and passed; results are recorded in `docs/DEVELOPMENT_STATUS.md`. No pushes.

- [x] **1. Resolve inputs and scaffold the repository** — R1.4
  - Q2 and Q3 answered: "Copyright (c) 2026 hellcat", `io.github.hellcatxyz.openlink`.
  - Added `LICENSE`, `README.md`, `.gitignore`, `.gitattributes`, `.editorconfig`, `rust-toolchain.toml` (stable channel, D-21), root `Cargo.toml` with workspace dependencies and lints, `clippy.toml`.
  - Verified: `git status` shows only intended files; `.kiro/`, `.agents/` and `skills-lock.json` are unchanged apart from the documented steering edits. Nothing is committed yet; see DEVELOPMENT_STATUS.

- [x] **2. Shared fixtures** — R4.1–R4.3
  - `protocol/fixtures/v1`: 20 valid, 65 invalid, 14 frame fixtures.
  - Verified: both test suites load every file; categories are non-empty.

- [x] **3. Rust protocol module** — R2, R3, R4.4
  - `limits`, `error_code`, `envelope`, `messages`, `json_check`, `decode`, `encode`, `frame`.
  - Verified: unit tests, `tests/fixtures.rs` (7 tests, including proptest at 10 000 cases), clippy clean.

- [x] **4. Rust session** — R5
  - `session::{config, state, run}`; `spawn` helper with bounded channels.
  - Verified: `tests/session.rs`, 24 tests with paused time, covering every scenario listed in this task, plus slowly dribbled frames (R2.8), malformed and oversized frames, and the bounded command queue.

- [x] **5. Rust loopback transport and server** — R6
  - `transport::loopback` behind the `loopback-transport` feature: 8 pending and 16 total connections, rate-limited rejection log, `JoinSet` shutdown.
  - Verified: `tests/server.rs`, 6 tests: non-loopback bind/connect refused, pending and total limits, shutdown goodbye within 3 s, end-to-end client session.

- [x] **6. `openlink-cli`** — R7
  - `serve` and `ping`; logs on stderr; synthetic name `openlink-cli`.
  - Verified manually by the agent:
    - `ping --count 5` printed 5 round-trip times and `closed`, exit 0;
    - ping to a closed port gave exit 1 with a clear error.
  - Verified by the owner on 2026-12-23:
    - `serve` starts;
    - a desktop client session establishes and closes;
    - Ctrl+C shuts the server down gracefully.

- [x] **7. Android Gradle project and Kotlin `:core`** — R1.3, R1.6, R2, R3, R4.4, R5, R6.2
  - Gradle 9.9.4 wrapper (checksum pinned), AGP 9.5.3, Kotlin 2.5.0, JDK 25 (JBR), dependency locking.
  - `:core`: protocol, framing, `ProtocolCodec`, `ClientSession`, `LoopbackTransport`; `testFixtures` holds the shared `FixtureSuite`.
  - Verified: `gradlew :core:test :app:assembleDebug`, 19 tests pass (fixtures, 10 000 random inputs, 1 MiB brackets, framing limits, 11 session scenarios including write timeout), APK built.

- [x] **8. Interoperability** — R8
  - `core/src/interopTest` (6 scenarios); `scripts/interop.ps1` with `-Android`; `:app` instrumented test (fixtures + live session).
  - Verified: `.\scripts\interop.ps1 -Android` exits 0. The JVM suite runs 6/6 tests, and on `Medium_Phone_API_37.0` the instrumented suite runs 2/2. Against a port with no server, the interop tests fail with exit 1. No `openlink-cli` process remains after passing or failing runs. Loopback through `adb reverse` did not need `ACCESS_LOCAL_NETWORK` (targetSdk 37, API 37 emulator).
  - Verified by the owner on a physical Samsung Galaxy A26 (SM-A266B, Android 17):
    - `.\scripts\interop.ps1 -Android` passed, including the JVM interop tests and the instrumented tests on the device;
    - oversized frames, duplicate `hello` and unsupported versions were rejected;
    - valid sessions continued to work afterwards.

- [x] **9. CI definition and final verification** — R1.1, R1.2, R9
  - `.github/workflows/ci.yml` defined; not run (requires a push by the owner).
  - Final local run recorded in DEVELOPMENT_STATUS: fmt, clippy, Rust tests, Gradle build and tests, interop including Android all exit 0.
  - THREAT_MODEL §5 checklist reviewed for M1.

- [ ] **10. M2 preparation**
  - Write `.kiro/specs/m2-secure-connectivity/` starting with spikes S1–S3 from the roadmap, using what M1 taught.
