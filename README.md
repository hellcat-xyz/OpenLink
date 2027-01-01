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
  <img src="docs/assets/overview-dark.png" alt="OpenLink Overview with a connected Galaxy A26 and its battery level. Address and device ID are redacted.">
</picture>

OpenLink connects Android and Windows over your local network. Use your phone as a wireless webcam, mirror its screen, browse its gallery, reply to supported notifications, or share text and files. Pair once with a QR code and a six-digit confirmation. Day-to-day use works offline, with no account or cloud service.

<p align="center">
  <b>OpenLink v0.5.0-alpha.1</b><br>
  <a href="https://github.com/hellcat-xyz/OpenLink/releases/download/v0.5.0-alpha.1/OpenLink-windows-x64-setup.exe">Download for Windows</a> ·
  <a href="https://github.com/hellcat-xyz/OpenLink/releases/download/v0.5.0-alpha.1/OpenLink-android.apk">Download for Android</a> ·
  <a href="https://github.com/hellcat-xyz/OpenLink/releases/tag/v0.5.0-alpha.1">Release notes</a> ·
  <a href="#building-from-source">Build from source</a>
</p>

## Browse shared Android folders from Windows

Update both apps to v0.5.0-alpha.1. Access starts off for every PC, including devices you already paired.

1. Pair your devices. On Android, open **Settings → Shared folders** and choose
   **Add local folder**. Confirm a folder in Android's picker.
2. Select each PC that may read it. Enable **Allow changes** only for PCs that
   may also upload, rename, move and permanently delete items. Switch on
   **Allow remote browsing**. You can revoke access on the phone at any time.
3. On Windows, open **Files → Browse**. Search by name, include subfolders,
   or switch between list and grid views. Open properties to preview images,
   short text, the first page of a PDF or small supported media files.

Upload and download files or whole folders. On a name conflict, skip the item
or keep both. OpenLink doesn't replace existing files. Android must support
the requested operation, and moves stay within one share. Only folders you
choose from Android's system local storage provider are eligible.

After an interruption, check the destination and retry missing files individually.
For unchanged files from 8 MiB through 1 GiB, compatible devices can verify and
reuse a saved prefix. Transfers restart from zero if the provider can't seek,
the revision changed or the checkpoint is unavailable. See the
[shared folders guide](docs/SHARED_FOLDERS.md) for limits and cleanup.

<img src="docs/assets/files-list.png" alt="Files on Windows browsing the Fieldwork folder shared from Android">

<details>
  <summary>Grid, nested folders, image preview and transfer progress</summary>
  <p><img src="docs/assets/files-grid.png" alt="Fieldwork in grid view" loading="lazy"></p>
  <p><img src="docs/assets/files-nested.png" alt="Navigating from Fieldwork to Photos using the folder path" loading="lazy"></p>
  <p><img src="docs/assets/files-preview.png" alt="An image preview with file properties and a download action" loading="lazy"></p>
  <p><img src="docs/assets/files-dark.png" alt="Upload progress, speed, time remaining and cancellation" loading="lazy"></p>
</details>

<p align="center">
  <img src="docs/assets/android-connected.png" width="270" alt="OpenLink on Android connected to the test PC with folders shared and the address redacted" loading="lazy">
  <img src="docs/assets/android-folders.png" width="270" alt="Android shared folder settings with read-only access for one PC and Allow changes switched off" loading="lazy">
</p>

## Use your phone as a webcam

<img src="docs/assets/webcam-preview-dark.png" alt="OpenLink previewing a synthetic Android camera scene, with target, incoming and rendered FPS visible">

1. Update both apps, then enable webcam access for the paired device on each side. Grant OpenLink Android's Camera permission.
2. On Windows, open **Webcam**, choose the front or rear camera and a quality offered by the phone, then select **Start preview** or **Start virtual camera**.
3. Open Webcam on the phone and approve the request. Stop sharing from either device, or revoke webcam access in the device's settings.

**Preview** plays video inside OpenLink with rotation, mirroring, fullscreen and performance statistics. Leaving the preview or closing its window ends it.

**Virtual camera** requires Windows 11 x64 and the separate [OpenLink Camera installer](https://github.com/hellcat-xyz/OpenLink/releases/download/v0.5.0-alpha.1/OpenLinkCamera-x64-setup.exe). Windows asks for administrator authorization to install the component in Program Files and register its Media Foundation COM source for the system camera service. Run OpenLink as your normal user, start the virtual camera, then select **OpenLink Camera** in your video app. It can keep streaming while OpenLink is in the tray. If an older component is installed, stop sharing, close camera consumers and uninstall the old component in Windows Settings before installing the new one.

Available capture modes depend on the Android camera and H.264 encoder. The app can offer 480p, 720p or 1080p at 24, 30 or 60 FPS. Some phones use a 120 FPS sensor mode with encoder input capped at 60 FPS. Bright lighting helps. Zoom, exposure and flashlight depend on the camera and are disabled at 60 FPS. The preview reports requested, incoming and rendered FPS separately. The virtual camera supplies 720p output at 30 or 60 FPS according to the request and can repeat fresh frames when the phone delivers fewer frames.

<details>
  <summary>Camera setup and phone approval</summary>
  <p><img src="docs/assets/webcam-quality-dark.png" alt="Webcam configuration with camera facing, capture quality, and preview and virtual camera buttons" loading="lazy"></p>
  <p>
    <img src="docs/assets/android-webcam-request.png" width="250" alt="Android Webcam approval showing the requesting PC, requested camera and quality" loading="lazy">
    <img src="docs/assets/android-webcam-active.png" width="250" alt="Android Webcam showing an active sharing session and the Stop camera button" loading="lazy">
  </p>
</details>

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
- **File offers in both directions.** Under **Files → Transfers**, each transfer uses its own encrypted connection and a
  fixed amount of memory regardless of file size; free space and the destination file system
  (for example FAT32's 4 GiB per-file limit) set the practical limit. The largest file tested
  so far is 1 GiB. Every incoming transfer needs your approval, and each file is kept only if
  its SHA-256 hash matches.
- **Per-device permissions.** Notifications, replies, media controls, ringing, screen mirroring,
  clipboard and files start off for each new device and are authorized on both sides.
- **Tray app.** Runs in the Windows notification area and releases its window while in the tray.
  Dark, light and system themes, a command palette (Ctrl+K) and keyboard shortcuts.

## Screenshots

Each feature asks for its own access. See the Windows controls before you enable [notifications](docs/assets/notifications-permission.png), [clipboard](docs/assets/clipboard-permission.png), [media](docs/assets/media-permission.png), [screen mirroring](docs/assets/screen-permission.png), [Gallery](docs/assets/gallery-permission.png) or [webcam](docs/assets/webcam-permission.png).

### Phone Gallery

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/gallery-light.png">
  <img src="docs/assets/gallery-dark.png" alt="OpenLink Gallery showing an Android MediaStore album with photo thumbnails, search, sorting and an album download button" loading="lazy">
</picture>

[Full-resolution photo viewer with image details](docs/assets/gallery-photo.png)

### Screen mirroring

<img src="docs/assets/screen-mirroring-dark.png" alt="OpenLink mirroring the Android emulator’s Display settings on Windows" loading="lazy">

### Media controls

<img src="docs/assets/media-dark.png" alt="OpenLink Media showing the Evening Tide demo track, Coastal Notes artwork, progress, and playback controls" loading="lazy">

<details>
  <summary>Notification replies, clipboard, file transfers and device settings</summary>

  <p><img src="docs/assets/notifications-reply-dark.png" alt="OpenLink Notifications showing a Field Notes reminder with a reply being composed" loading="lazy"></p>
  <p><img src="docs/assets/files-empty-light.png" alt="An empty subfolder in the compact light layout with breadcrumb navigation and upload controls" loading="lazy"></p>
  <p><img src="docs/assets/files-transfers-dark.png" alt="The separate Transfers tab with ordinary file offers disabled for the paired phone" loading="lazy"></p>
  <p><img src="docs/assets/clipboard-dark.png" alt="OpenLink Clipboard showing synthetic text shared from the Android emulator" loading="lazy"></p>
  <p><img src="docs/assets/settings-light.png" alt="OpenLink window, tray and startup settings" loading="lazy"></p>
  <p align="center"><img src="docs/assets/android-screen-sharing.png" width="340" alt="OpenLink on Android showing screen-sharing permission and readiness for the connected PC" loading="lazy"></p>
</details>

## Status

v0.5.0-alpha.1 adds wireless folder browsing. Existing file offers and Gallery keep their own permissions.

OpenLink is in public alpha. Keep backups of files you transfer. See the
[published release notes](https://github.com/hellcat-xyz/OpenLink/releases/tag/v0.5.0-alpha.1) and
[development status](docs/DEVELOPMENT_STATUS.md) for test coverage and open issues.

| Platform | Minimum supported | Tested on |
|---|---|---|
| Windows | Windows 11 x64 (primary target); Windows 10 22H2 x64 best effort, needs WebView2 | Windows 11 x64 only |
| Android | Android 10 (API 29) | Android 17 (API 37) emulator and a Samsung Galaxy A26 |

Versions between the minimum and the tested ones are expected to work but have not been tested.

## Installation

1. Download `OpenLink-windows-x64-setup.exe` and `OpenLink-android.apk` from the
   [release page](https://github.com/hellcat-xyz/OpenLink/releases/tag/v0.5.0-alpha.1),
   or [build from source](#building-from-source). Verify the downloads against
   [`SHA256SUMS.txt`](https://github.com/hellcat-xyz/OpenLink/releases/download/v0.5.0-alpha.1/SHA256SUMS.txt).
2. **Windows:** run the installer. WebView2 Runtime must already be installed. The unsigned installer may trigger a SmartScreen warning. After verifying the checksum, select **More info > Run anyway** if Windows offers that option.
3. **Android:** open the APK on the phone. Android asks you to allow installs from the app you
   opened it with (browser or Files); allow it, install, then you can turn that permission off
   again. The APK uses the same OpenLink release certificate as the previous official APK. Android accepts in-place upgrades signed with that certificate.

**Notification access on sideloaded apps:** Android blocks it with "Restricted setting" at first.
Open Settings › Apps › OpenLink, tap ⋮ › **Allow restricted settings**, then turn on notification
access in OpenLink.

## Secure pairing

1. Connect both devices to the same local network and mark it **Private** on Windows.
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

### Webcam troubleshooting

- If no quality is available, try the other camera or a lower capture mode. Keep OpenLink in the foreground on the phone while approving a request.
- If a Windows app cannot find **OpenLink Camera**, check the optional component installation, start an approved virtual camera session and reopen the camera selector in that app. Webcam preview runs inside OpenLink.
- If a 60 FPS session drops frames, use more light or switch to a 30 FPS mode. Switching capture mode requires fresh approval.

## Known limitations

- Webcam is video-only. Choose either the in-app preview or the virtual camera for each session. Manual focus is unavailable. Sustained 60 FPS capture has yet to be independently measured on physical hardware.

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
$env:CARGO_BUILD_JOBS = '1'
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
.\gradlew.bat --max-workers=1 :core:test :app:assembleDebug
.\gradlew.bat --max-workers=1 :app:assembleRelease   # unsigned unless signing is configured, see docs/RELEASING.md
cd ..\..

# Kotlin client against the Rust development server (needs JAVA_HOME as above)
.\scripts\interop.ps1
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md). Changes:
[CHANGELOG.md](CHANGELOG.md).

## License

[MIT](LICENSE). Icons from the Hugeicons free set (MIT); Geist font (SIL OFL 1.1).
