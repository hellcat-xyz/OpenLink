<p align="center">
  <img src="docs/assets/openlink.svg" width="88" height="88" alt="OpenLink logo">
</p>

<h1 align="center">OpenLink</h1>

<p align="center">
  Your Android phone and your Windows PC, connected directly over your own network.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-informational" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/Android-10%2B-informational" alt="Android 10 and later">
  <img src="https://img.shields.io/badge/status-public%20alpha-orange" alt="Status: public alpha">
</p>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/overview-light.png">
  <img src="docs/assets/overview-dark.png" alt="OpenLink Overview on Windows with a connected Android emulator, battery, media playback, and sharing controls">
</picture>

OpenLink shows your phone's notifications, battery and device details on your PC, and moves
text and files between the two. You can also reply to supported notifications, control media,
ring your phone, mirror its screen and browse its photo and video library. It is a free, open-source alternative to Microsoft Phone Link.

The two devices talk to each other directly, encrypted with TLS 1.3, after you pair them once
with a QR code. There is no account to create, no cloud service in between and no telemetry.
Everything works on a local network without an internet connection.

<p align="center">
  <b>OpenLink v0.3.0-alpha.1</b><br>
  <a href="https://github.com/hellcat-xyz/OpenLink/releases/download/v0.3.0-alpha.1/OpenLink-windows-x64-setup.exe">Download for Windows</a> ·
  <a href="https://github.com/hellcat-xyz/OpenLink/releases/download/v0.3.0-alpha.1/OpenLink-android.apk">Download for Android</a> ·
  <a href="https://github.com/hellcat-xyz/OpenLink/releases/tag/v0.3.0-alpha.1">Release notes</a> ·
  <a href="#building-from-source">Build from source</a>
</p>

## Features

- **Phone Gallery.** Browse Android photos, videos and real folders from Windows,
  open photos at full resolution, play and seek compatible videos, and download originals.

- **Screen mirroring.** View your Android screen on Windows over the local network. Approve each
  session on the phone and choose what to share. The viewer offers three quality presets,
  fullscreen and performance stats.
- **Media controls.** See the title, artist, artwork and progress for what is playing on your
  phone. Play, pause, skip or seek when the player supports it. Audio stays on the phone.

- **Secure pairing.** Scan a QR code on the PC with the phone, then compare a six-digit code on
  both screens.
- **Direct connection.** The phone finds the PC on the local network (mDNS, last known or
  manually entered address) and reconnects on its own when both are on the same network.
- **Battery and device information.** Level, charging state, model and Android version.
- **Notifications.** The phone's notifications appear on the PC with app icons, search and
  filters, and optionally as Windows notifications. Dismissing one on the PC can remove it from
  the phone.
- **Notification replies.** Answer a notification from the PC when the
  app offers a plain-text reply action on the notification (Android's `RemoteInput`). The PC
  shows "Reply submitted" when Android accepts the reply action. Delivery is unconfirmed.
- **Ring phone.** Ring the connected phone for up to 30 seconds from
  Overview or Devices. Silent mode, Do Not Disturb and the ring volume are respected, so the
  phone may stay quiet; the PC then says why.
- **Text sharing in both directions.** Send the Windows clipboard or typed text to the phone,
  and share text from the phone to the PC. Optionally, every copy on Windows is sent to one phone
  automatically, and copies on the phone are sent while OpenLink is open on it.
- **File transfer in both directions.** Each transfer uses its own encrypted connection and a
  fixed amount of memory regardless of file size; free space and the destination file system
  (for example FAT32's 4 GiB per-file limit) set the practical limit. The largest file tested
  so far is 1 GiB. Every incoming transfer needs your approval, and each file is kept only if
  its SHA-256 hash matches.
- **Per-device permissions.** Notifications, replies, media controls, ringing, screen mirroring,
  clipboard and files start off for each new device and are authorized on both sides.
- **Tray app.** Runs in the Windows notification area and releases its window while in the tray.
  Dark, light and system themes, a command palette (Ctrl+K) and keyboard shortcuts.

## Screenshots

### Additional Gallery screenshots

[Full-resolution photo viewer with image details](docs/assets/gallery-photo.png)

### Phone Gallery

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/gallery-light.png">
  <img src="docs/assets/gallery-dark.png" alt="OpenLink Gallery showing an Android MediaStore album with photo thumbnails, search, sorting and an album download button" loading="lazy">
</picture>

### Screen mirroring

<img src="docs/assets/screen-mirroring-dark.png" alt="OpenLink mirroring the Android emulator’s Display settings on Windows" loading="lazy">

### Media controls

<img src="docs/assets/media-dark.png" alt="OpenLink Media showing the Evening Tide demo track, Coastal Notes artwork, progress, and playback controls" loading="lazy">

<details>
  <summary>Notification replies, clipboard, file transfers and device settings</summary>

  <p><img src="docs/assets/notifications-reply-dark.png" alt="OpenLink Notifications showing a Field Notes reminder with a reply being composed" loading="lazy"></p>
  <p><img src="docs/assets/files-dark.png" alt="OpenLink Files showing the completed Coastal Notes image transfer from Android" loading="lazy"></p>
  <p><img src="docs/assets/clipboard-dark.png" alt="OpenLink Clipboard showing synthetic text shared from the Android emulator" loading="lazy"></p>
  <p><img src="docs/assets/settings-dark.png" alt="OpenLink device settings with per-device phone controls" loading="lazy"></p>
  <p align="center"><img src="docs/assets/android-screen-sharing.png" width="340" alt="OpenLink on Android showing screen-sharing permission and readiness for the connected PC" loading="lazy"></p>
</details>

## Status

Gallery is available in v0.3.0-alpha.1. Update both apps before using it.

OpenLink is in public alpha. Keep backups of files you transfer. See the
[published release notes](https://github.com/hellcat-xyz/OpenLink/releases/tag/v0.3.0-alpha.1) and
[development status](docs/DEVELOPMENT_STATUS.md) for test coverage and open issues.

| Platform | Minimum supported | Tested on |
|---|---|---|
| Windows | Windows 11 x64 (primary target); Windows 10 22H2 x64 best effort, needs WebView2 | Windows 11 x64 only |
| Android | Android 10 (API 29) | Android 17 (API 37) emulator and a Samsung Galaxy A26 |

Versions between the minimum and the tested ones are expected to work but have not been tested.

## Installation

1. Download `OpenLink-windows-x64-setup.exe` and `OpenLink-android.apk` from the
   [release page](https://github.com/hellcat-xyz/OpenLink/releases/tag/v0.3.0-alpha.1),
   or [build from source](#building-from-source). Check the public downloads against
   [`SHA256SUMS.txt`](https://github.com/hellcat-xyz/OpenLink/releases/download/v0.3.0-alpha.1/SHA256SUMS.txt).
2. **Windows:** run the installer. It is not code-signed yet, so SmartScreen shows "Windows
   protected your PC" with an unknown publisher: select **More info › Run anyway**.
3. **Android:** open the APK on the phone. Android asks you to allow installs from the app you
   opened it with (browser or Files); allow it, install, then you can turn that permission off
   again. The APK is signed with OpenLink's permanent release key (certificate SHA-256
   `958167c050dcb2692ad15c7d866008c9d400628a6fb53ef2c378f73f33268def`); future updates install
   over it only if they carry the same signature.
4. Connect the PC and the phone to the same local network (Wi-Fi or the PC's Ethernet on the same
   router). Mark the network as **Private** on Windows.
5. On the PC, select **Pair a device**. On the phone, open OpenLink, allow local network access,
   tap **Pair with a PC**, scan the QR code and confirm the six-digit code on the PC.

**Notification access on sideloaded apps:** Android blocks it with "Restricted setting" at first.
Open Settings › Apps › OpenLink, tap ⋮ › **Allow restricted settings**, then turn on notification
access in OpenLink.

## Getting started

1. Install the desktop app and the Android app ([Installation](#installation), or
   [Building from source](#building-from-source)).
2. On the PC, select **Pair a device**. A QR code valid for five minutes appears.
3. On the phone, allow local network access, tap **Pair with a PC** and scan the code.
4. Check that the six digits match on both screens, then confirm on the PC.

From then on the phone connects whenever both devices share a network. When Windows asks
whether to allow OpenLink through the firewall, allow it on **Private** networks. OpenLink never
changes firewall settings; on a network marked Public, Settings › Connection explains what to do.

For screen mirroring, enable it for the paired device on Windows and under **Screen sharing**
on Android. On the PC, open **Screen** and select **Start mirroring**, then approve the system
prompt on the phone. Use **Stop** on either device to end the session.

For Gallery, open **Gallery access** in OpenLink on Android, enable access for the paired PC,
and choose the media Android may share. Then open **Gallery** on Windows. Use Ctrl+click or
Space to select items and Shift to extend a selection. Downloads use **Files** and require
file sending on Android, file receiving on Windows, and approval of each offer.
See [Gallery permissions and troubleshooting](docs/GALLERY.md).

## Privacy and security

- No accounts, servers, telemetry, analytics or advertisements. OpenLink makes no requests to
  third parties.
- No root and no ADB needed.
- Every connection uses TLS 1.3; there is no certificate authority and no plaintext fallback.
- **Pairing** runs on a separate TLS 1.3 connection. The phone checks the PC against the key
  fingerprint in the QR code. The PC does not know the phone yet: it accepts the phone only after
  the phone proves it knows the QR code's one-time secret (HMAC-SHA256 bound to both keys) and
  you confirm the matching six-digit code on the PC.
- **After pairing**, every connection is mutually authenticated: each device presents its
  certificate and accepts only the key fingerprint it pinned during pairing.
- Identity keys stay in Windows Credential Manager on the PC and in a non-exportable Android
  Keystore key on the phone.
- Mirrored notifications and clipboard history are kept in memory only on the PC.

The pairing protocol and the threats it addresses are described in
[protocol/specification.md](protocol/specification.md) and [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md).

## Measured footprint

The published Android APK is about 4 MB. Closing the Windows viewer to the tray released its
WebView2 processes in the emulator test setup. The remaining tray process used 8 MiB of private
commit on that PC. See the [verification report](docs/SCREEN_MIRRORING_VERIFICATION.md) for the
test setup and measurements.

## Known limitations

- **Notification mirroring requires Android 12 or later.** Android 10 and 11 cannot expose the notification privacy override through the public API used by OpenLink.

- **Phone-to-PC clipboard needs OpenLink in the foreground.** Android lets only the app on
  screen or the keyboard read the clipboard, so OpenLink cannot read what you copy while it is
  in the background. Automatic sending works while OpenLink is open and focused (if you turn it
  on); otherwise use Share › OpenLink or paste into OpenLink.
- **PC-to-phone text arrives in the background**, but it reaches the phone's clipboard only
  when you tap Copy in OpenLink's notification or turn on automatic copying for the PC. If
  Android refuses an automatic write, the notification with the Copy action appears instead.
- **Interrupted file transfers are not resumed.** Incomplete files are deleted; send them again.
- **Notification access on sideloaded installs.** Android may show "Restricted setting". Open
  Settings › Apps › OpenLink, tap ⋮ › Allow restricted settings, then turn on notification access.
- Android hides one-time codes and similar sensitive notification content from apps like
  OpenLink. OpenLink does not try to work around this.
- Replies work only for notifications that expose a plain-text reply action, and not for
  private notifications while private previews are off, nor for actions that need the phone
  unlocked. Compatibility with individual messaging apps varies. Media controls need notification
  access and depend on the player's supported actions.
- **Mirroring is view only.** Audio stays on the phone, and Android may hide protected content.
  Frame rate, resolution and latency depend on the phone's encoder, Windows decoder, display
  and network. The 60 FPS preset is a ceiling on supported hardware. Sustained 60 FPS and
  glass-to-glass latency are still unverified on physical hardware. See the
  [mirroring verification report](docs/SCREEN_MIRRORING_VERIFICATION.md).
- Long-running background behavior on physical phones (Doze, OEM battery managers) is not fully
  verified yet.

## Architecture

| Part | Location | Built with |
|---|---|---|
| Networking engine: protocol, TLS, pairing, trust, discovery, transfers | [`crates/openlink-core`](crates/openlink-core) | Rust, Tokio, rustls |
| Windows app | [`apps/desktop`](apps/desktop) | Tauri 2, React, TypeScript |
| Android protocol and client (pure JVM) | [`apps/android/core`](apps/android/core) | Kotlin, coroutines |
| Android app | [`apps/android/app`](apps/android/app) | Jetpack Compose, Material 3 |
| Wire protocol and shared test vectors | [`protocol`](protocol) | |

The reasoning behind the design is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and
[docs/DECISIONS.md](docs/DECISIONS.md).

## Building from source

Requirements: Rust 1.100.1 (pinned in `rust-toolchain.toml`), Visual Studio C++ build tools,
Node.js and npm, the Android SDK with platform 37 and a JDK (Android Studio's bundled JBR works).
Each block starts from the repository root.

```powershell
# Rust checks
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features

# Windows app
cd apps\desktop
npm ci
npm run typecheck
npm run tauri dev      # development window
npm run tauri build    # installer: ..\..\target\release\bundle\nsis\OpenLink_<version>_x64-setup.exe
cd ..\..

# Android app (set JAVA_HOME to your Android Studio's jbr folder)
cd apps\android
$env:JAVA_HOME = "C:\Program Files\Android\Android Studio\jbr"
.\gradlew.bat :core:test :app:assembleDebug
.\gradlew.bat :app:assembleRelease   # unsigned unless signing is configured, see docs/RELEASING.md
cd ..\..

# Kotlin client against the Rust development server (needs JAVA_HOME as above)
.\scripts\interop.ps1
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md). Changes:
[CHANGELOG.md](CHANGELOG.md).

## License

[MIT](LICENSE). Icons from the Hugeicons free set (MIT); Geist font (SIL OFL 1.1).
