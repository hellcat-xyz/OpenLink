---
inclusion: always
---

# OpenLink — Product

OpenLink connects an Android phone with a Windows PC over the local network: notifications, files, clipboard, battery and device information. It is an open-source (MIT) alternative to Microsoft Phone Link.

Users install both apps, pair once by scanning a QR code, and the devices reconnect automatically whenever they share a network.

## Non-negotiable requirements

- No accounts, logins, centralized servers, telemetry, analytics, advertisements or subscriptions.
- No mandatory internet connection. All communication is direct device-to-device on the LAN.
- All traffic is encrypted and mutually authenticated (TLS 1.3, pinned device identities).
- No root and no ADB for standard functionality. Optional ADB-based features, if ever added, must be clearly opt-in.
- Every sensitive capability requires explicit user authorization, per device.
- No automatic network requests to third parties. Update checks, if added, are opt-in.

## Platform support

| Platform | Support |
|---|---|
| Windows 11 x64 | Primary target |
| Windows 10 22H2 x64 | Best effort (WebView2 required) |
| Android 10 (API 29) and later | minSdk 29, targetSdk 37 |

## Scope

Initial release, in milestone order (see `docs/DEVELOPMENT_STATUS.md` for the roadmap):

- Discovery, QR pairing, trusted device management, automatic reconnection, revocation.
- Device information, battery and charging status.
- Notification mirroring, and replies where the source app supports inline replies.
- Bidirectional file transfer with history.
- Explicit clipboard sharing (user-initiated in both directions).
- System tray integration, per-device permissions, polished desktop and Android UIs.

Future releases (each needs a feasibility study before it is promised): screen mirroring, remote input, SMS, calls, audio streaming, camera as webcam, storage browsing, USB transport, multiple simultaneously connected devices, command palette, plugins.

## Platform constraints that shape the product

These are verified platform rules, not implementation choices. Never promise behavior that contradicts them.

- **Local network permission (Android 17+).** Apps targeting API 37 must hold the `ACCESS_LOCAL_NETWORK` runtime permission for any LAN traffic, including mDNS. Without it, connections time out. The app must explain and request it during onboarding and handle revocation.
- **Background clipboard.** Since Android 10, only the focused app or default keyboard can read the clipboard. Phone-to-PC clipboard is therefore always explicit (share sheet, Quick Settings tile, notification action). No automatic phone clipboard monitoring.
- **Sensitive notifications.** Android 15+ redacts notifications containing one-time codes for untrusted notification listeners. OpenLink will not mirror OTP contents and must not suggest workarounds that need ADB.
- **Restricted settings.** For sideloaded APKs, Android blocks notification-listener access until the user enables "Allow restricted settings" in App info. Onboarding must guide this.
- **Background execution.** A persistent connection requires a `connectedDevice` foreground service with a visible notification. OEM battery managers may still kill it.
- **Windows inbound connections.** Windows Firewall blocks inbound connections on networks with the Public profile. The desktop app must detect this and explain it. It must never disable the firewall.

## Product principles

- Only expose features that work. No placeholder pages, fake devices, fake data or non-functional controls.
- When something cannot work (permission missing, network blocked), say exactly why and how to fix it.
- Reliability and speed before feature count.
- The project is maintained by a solo developer. Prefer fewer, well-finished features.
