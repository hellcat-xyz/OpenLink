---
inclusion: always
---

# OpenLink — Technology

Rationale for each choice is in `docs/DECISIONS.md` (D-n references). Architecture is in `docs/ARCHITECTURE.md`. Do not duplicate them here.

## Stack

| Area | Choice |
|---|---|
| Rust | 1.100.1 pinned in `rust-toolchain.toml` (D-22), edition 2024, MSVC target on Windows |
| Async | Tokio (multi-thread runtime), `tokio-util` codecs, `CancellationToken` |
| TLS | `rustls` 0.23 + `tokio-rustls` 0.26, default `aws-lc-rs` provider, TLS 1.3 only (D-3, D-4) |
| Certificates | `rcgen` 0.14, ECDSA P-256 |
| Discovery | `mdns-sd` 0.23 (PC advertises) / `NsdManager` (phone browses) (D-9) |
| Secrets (PC) | `keyring-core` 1 + `windows-native-keyring-store` 1 (D-8) |
| Serialization | `serde` + `serde_json`; `kotlinx-serialization-json` on Android (D-5) |
| Errors / logs | `thiserror` 2 in libraries; `tracing` |
| Desktop shell | Tauri 2 (WebView2), `tauri-specta` for typed IPC (D-14) |
| Frontend | React 19, TypeScript, Vite, Radix UI primitives, Hugeicons free set, Motion (D-15, D-16) |
| Android | Kotlin 2.x, Jetpack Compose + Material 3, coroutines, AGP 9, Gradle version catalog |
| Android SDK | minSdk 29, targetSdk 37, compileSdk 37 |
| QR | CameraX + ZXing `core` (D-13) |

## Dependency policy

- Add a dependency only when it replaces substantial or security-sensitive code. Record new runtime dependencies in `docs/DECISIONS.md` with purpose and license.
- Allowed licenses: MIT, Apache-2.0, BSD-2/3, ISC, Zlib, Unicode-3.0, MPL-2.0 (unmodified), OpenSSL/ISC for aws-lc. Anything else needs a decision entry. Commons Clause and similar source-available licenses are not allowed.
- Commit `Cargo.lock`, `package-lock.json` and Gradle lockfiles. Pin exact versions for the frontend.
- No runtime network access to third parties. Fonts, icons and assets are bundled.

## Commands

Run from the repository root unless noted. Record results of significant runs in `docs/DEVELOPMENT_STATUS.md`.

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-features
.\scripts\interop.ps1                    # Rust dev server + Kotlin JVM interop tests (M1+)
```

Android (`apps/android`, JDK from Android Studio: `D:\Android Studio\jbr`):

```powershell
.\gradlew.bat :core:test                  # pure JVM tests
.\gradlew.bat :app:assembleDebug
.\gradlew.bat :app:connectedDebugAndroidTest   # needs emulator/device + adb reverse
```

Desktop (`apps/desktop`, M3+): `npm ci`, `npm run tauri dev`, `npm run tauri build`.

## Conventions

- Rust: no `unwrap`/`expect` on data from the network, disk or user; `#![forbid(unsafe_code)]` in `openlink-core` unless a decision entry allows an exception; public items documented; modules under ~400 lines, split by responsibility, not by type.
- Kotlin: explicit API mode in `:core`; no `!!` on external data; structured concurrency only (no `GlobalScope`).
- TypeScript: `strict` mode; no `any` at IPC boundaries; generated IPC types are not edited by hand.
- Protocol changes update `protocol/specification.md` and `protocol/fixtures/` in the same commit.
- Tests accompany behavior changes. Never claim a test, build or measurement result that was not actually run.
- Git: small commits with descriptive messages. Never push, force-push, rewrite history or run destructive commands without the owner's request.

## Verified environment (2026-12-23)

Windows 11 build 26300; rustc/cargo 1.100.1 (x86_64-pc-windows-msvc); Visual Studio Community 2026; Node 26.14.0, npm 11.21.3; Android Studio (JBR OpenJDK 25.0.4) at `D:\Android Studio`; Android SDK at `%LOCALAPPDATA%\Android\Sdk` with platform `android-37.0`, build-tools 36.0.0, platform-tools 37.0.3, android-37.0 Google Play x86_64 system image, AVD `Medium_Phone_API_37.0`; WebView2 159.0; RustRover 2026.3. `java` and `JAVA_HOME` are not on PATH (use Android Studio's JBR); the Tauri CLI is not installed yet (M3 uses the npm `@tauri-apps/cli`).
