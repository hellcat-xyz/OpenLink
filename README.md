# OpenLink

OpenLink connects an Android phone with a Windows PC over the local network. It is a free,
open-source (MIT) alternative to Microsoft Phone Link with no account, no cloud service and no
telemetry. The two devices talk to each other directly, encrypted with TLS 1.3, after a one-time
pairing by QR code.

## Status

Development version 0.1.0. Not production-ready. What works today:

- Pairing a phone with a PC by scanning a QR code and comparing a six-digit code on both screens.
- Automatic reconnection on the same network (mDNS discovery, last-known and manually entered
  addresses), with backoff and network-change detection on the phone.
- The phone's name, model, Android version, battery level and charging state on the PC.
- Device management: rename on the PC, disconnect, forget (the other side is told to unpair).
- Windows: tray icon, close to tray, start in the tray, dark/light/system theme, Ctrl+K palette.
- Android: a `connectedDevice` foreground service with a status notification.

Not implemented yet: notifications, file transfer, clipboard, and everything else on the
roadmap in [docs/DEVELOPMENT_STATUS.md](docs/DEVELOPMENT_STATUS.md). Long-running background
behavior on real phones (Doze, Samsung battery management) and Wi-Fi pairing with a physical
phone's camera are not verified yet; see the status document for exactly what was tested.

| Platform | Support |
|---|---|
| Windows 11 x64 | Primary target |
| Windows 10 22H2 x64 | Best effort; needs WebView2 |
| Android 10 (API 29) and later | Tested on Android 17 (API 37) emulator and Samsung Galaxy A26 |

## Using it

1. Install OpenLink on the PC and on the phone (builds below).
2. On the PC, select **Pair a device**. A QR code valid for five minutes appears.
3. On the phone, allow local network access, tap **Pair with a PC** and scan the code.
4. Compare the six digits on both screens. On the PC, select **Codes match, pair** only if they
   are equal.
5. From then on the phone connects automatically whenever both are on the same network.

When Windows asks whether to allow OpenLink through the firewall, allow it on **Private**
networks. OpenLink never changes firewall settings. If your network is marked Public, Settings ›
Connection in the app explains how to check and change it.

## Security model

- Each device has an ECDSA P-256 identity key: Windows Credential Manager on the PC, a
  non-exportable Android Keystore key on the phone (hardware-backed where the phone supports it;
  the app shows the real security level).
- Every connection is TLS 1.3 with mutual authentication. Each side pins the other's public-key
  fingerprint learned during pairing; no certificate authority is involved. No TLS 1.2, no
  plaintext fallback, no session resumption, no early data.
- Pairing uses a separate ALPN (`openlink-pair/1`). The phone proves it scanned the code (HMAC of
  a 128-bit secret bound to both keys); the user confirms a code derived from both keys and a
  PC nonce. Details: [protocol/specification.md](protocol/specification.md) §7–§9 and
  [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md).

## Building and testing

Requirements: Rust 1.100.1 (pinned in `rust-toolchain.toml`), Node.js and npm, Visual Studio C++
build tools, the Android SDK with platform 37, and a JDK (Android Studio's JBR is used below).

```powershell
# Rust: format, lint, test (from the repository root)
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features

# Desktop app (from apps/desktop)
npm ci
npm run tauri dev          # development window
npm run tauri build        # release build and NSIS installer

# Android (from apps/android)
$env:JAVA_HOME = "D:\Android Studio\jbr"
.\gradlew.bat :core:test :app:assembleDebug
.\gradlew.bat :app:assembleRelease   # unsigned release APK

# Kotlin client against the Rust development server (from the repository root)
.\scripts\interop.ps1
```

End-to-end checks against the running desktop app (start it with
`$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9222"; npm run tauri dev`):

```powershell
cd apps\desktop
node scripts\ui-check.mjs ..\..\target\ui\shell            # screenshots of the main views
node scripts\ui-check.mjs ..\..\target\ui\e2e pairing      # pairing with the developer phone (openlink-cli)
node scripts\ui-check.mjs ..\..\target\ui\android android  # pairing with the Android app via adb
```

`openlink-cli` is a developer tool (never shipped): `serve`/`ping` for the loopback protocol
tests, `pair`/`phone` to act as a phone over the production TLS transport.

## Documentation

- [docs/DEVELOPMENT_STATUS.md](docs/DEVELOPMENT_STATUS.md): progress, test results, open items
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/DECISIONS.md](docs/DECISIONS.md)
- [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md), [protocol/specification.md](protocol/specification.md)

## Contributing

Issues and pull requests are welcome. Keep changes small, include tests for behavior changes,
and run the Rust and Kotlin checks above before submitting. Protocol changes must update the
specification and the shared fixtures in `protocol/fixtures/v1` in the same change.

## License

MIT. Copyright (c) 2026 hellcat. Icons: Hugeicons free set (MIT). Font: Geist (SIL OFL 1.1).
