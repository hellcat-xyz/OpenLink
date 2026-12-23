# OpenLink

OpenLink connects an Android phone with a Windows PC over the local network. It is a local-first, open-source (MIT) alternative to Microsoft Phone Link: no accounts, no servers, no telemetry, encrypted device-to-device communication.

## Status

**Milestone 1 (communication foundation) is complete.** It has no app for end users yet. The repository contains:

- the protocol specification ([`protocol/specification.md`](protocol/specification.md)) and shared conformance fixtures;
- the Rust engine (`crates/openlink-core`) with framing, decoding, session lifecycle and a loopback-only development server;
- the developer CLI (`crates/openlink-cli`);
- the Kotlin networking core for Android (`apps/android/core`), plus a minimal Android shell used only for on-device tests.

M1 uses plaintext TCP restricted to `127.0.0.1` and carries only synthetic data. TLS 1.3 with mutual authentication, QR pairing and discovery arrive in Milestone 2. See [`docs/DEVELOPMENT_STATUS.md`](docs/DEVELOPMENT_STATUS.md) for the roadmap and recorded results.

## Building and testing

Requirements, as verified on 2026-12-23 (see [`docs/DEVELOPMENT_STATUS.md`](docs/DEVELOPMENT_STATUS.md)):

- **Rust 1.100.1** (MSVC target on Windows), pinned in `rust-toolchain.toml`; rustup installs it on first use.
- **JDK 25** to run Gradle 9.9.4 and AGP 9.5.3: Android Studio's bundled JBR 25.0.4 locally, Temurin 25 in CI. Gradle 9 needs at least JDK 17, but no other version has been tested. `:core` compiles to Java 17 bytecode against the JDK 17 API, whatever JDK runs the build.
- **Android SDK** (for `:app` and on-device tests): SDK Platform 37 (`android-37.0`), Build-Tools 36.0.0 and Platform-Tools (for `adb`). `local.properties` with `sdk.dir`, or `ANDROID_HOME`, points Gradle to it. `:core:test` and the JVM interop tests need no SDK.
- **On-device tests:** an emulator or device with Android 10 (API 29) or later. Verified on an API 37 emulator and a Samsung Galaxy A26 with Android 17.

Dependency versions are locked: `Cargo.lock`, the Gradle lockfiles and the version catalog `apps/android/gradle/libs.versions.toml`.

```powershell
# Rust
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features

# Kotlin core (from apps/android)
$env:JAVA_HOME = 'D:\Android Studio\jbr'   # JBR 25; see requirements above
.\gradlew.bat :core:test :app:assembleDebug

# Kotlin client against the Rust server (from the repository root)
.\scripts\interop.ps1
.\scripts\interop.ps1 -Android   # also runs the instrumented test on a connected emulator/device
```

## Trying the development server

```powershell
cargo run -p openlink-cli -- serve                         # prints: listening 127.0.0.1:<port>
cargo run -p openlink-cli -- ping --addr 127.0.0.1:<port> --count 5
```

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Decisions](docs/DECISIONS.md)
- [Threat model](docs/THREAT_MODEL.md)
- [Development status](docs/DEVELOPMENT_STATUS.md)

## License

[MIT](LICENSE). Copyright (c) 2026 hellcat.
