# OpenLink Architecture

This document describes how OpenLink is built and why it is shaped this way. The wire format is in [`protocol/specification.md`](../protocol/specification.md), security analysis in [`THREAT_MODEL.md`](THREAT_MODEL.md), and individual decisions with alternatives in [`DECISIONS.md`](DECISIONS.md).

## 1. System overview

```
┌──────────────────────── Windows PC ────────────────────────┐        ┌──────────────── Android phone ────────────────┐
│  React UI (WebView2)                                       │        │  Compose UI                                   │
│     │  typed Tauri commands / events                       │        │     │  StateFlow                              │
│  Tauri shell (apps/desktop/src-tauri)                      │        │  :app  (Android integration)                  │
│   tray, windows, OS integration, app state                 │        │   ConnectionService (connectedDevice FGS)     │
│     │  Rust API                                            │        │   Keystore identity, NsdManager, permissions  │
│  openlink-core (crates/openlink-core)                      │  LAN   │     │  Kotlin API                             │
│   protocol · transport · session · identity · pairing ·    │◄──────►│  :core (pure Kotlin/JVM)                      │
│   trust store · discovery (mDNS advertise)                 │ TLS 1.3│   protocol · framing · client session ·       │
│   TCP/TLS server                                           │ mTLS   │   TLS client · reconnect policy               │
└────────────────────────────────────────────────────────────┘        └───────────────────────────────────────────────┘
```

Two independent implementations of one small protocol, kept in agreement by shared fixtures (`protocol/fixtures`) and live interoperability tests.

## 2. Repository layout

The layout and its rules are in [`.kiro/steering/structure.md`](../.kiro/steering/structure.md). In short: `crates/` holds Rust libraries and tools, `apps/` holds the desktop and Android applications, `protocol/` holds the specification and fixtures, `docs/` holds project documentation.

## 3. Roles and connection direction

- The **PC is always the server** and the **phone is always the client**, for every connection.
- Reasons: the phone scans the PC's QR code, so it learns the PC's address and fingerprint first; Android delivers reliable network-change callbacks, so the phone is the right side to drive reconnection; one direction means one state machine per side.
- Cost: Windows Firewall must allow inbound connections to the PC. On networks with the Public profile it blocks them, and the PC app detects this and explains how to change the network profile. See risk R3 in `DEVELOPMENT_STATUS.md`.

## 4. Rust engine: `openlink-core`

A library crate with no Tauri dependency. It owns all networking and security logic so it can be tested headless and reused by a future Linux or macOS shell.

| Module | Responsibility | Milestone |
|---|---|---|
| `protocol` | Envelope and message types, two-phase decoding, validation, error codes, frame codec configuration. Pure; no I/O. | M1 |
| `session` | One connection's lifecycle: hello exchange, dispatch, ping/pong, idle timeout, graceful close. | M1 |
| `transport` | Listener and stream setup. M1: loopback-only TCP. M2: TLS 1.3 with custom certificate verifiers. | M1, M2 |
| `identity` | Identity key generation and loading, certificate generation, fingerprints. | M2 |
| `trust` | Trusted-device store (JSON file, atomic writes) and revocation. | M2 |
| `pairing` | Pairing window, secret, proof verification, SAS. | M2 |
| `discovery` | mDNS advertisement through `mdns-sd`. | M2 |
| `engine` | Public facade: start/stop, commands, and a stream of events for the UI layer. | M2 |
| feature modules | `battery`, `notifications`, `files`, `clipboard`; one module each. | M4 |

Platform services the engine needs but must not implement itself are passed in as small traits, for example `SecretStore` (Windows Credential Manager in production, in-memory in tests). Only interfaces with a real second implementation become traits.

### 4.1 Concurrency model

- Tokio multi-threaded runtime. In the desktop app the engine runs on Tauri's runtime.
- **One task per connection.** The task owns the framed stream and runs a `tokio::select!` loop over: the next inbound frame, the bounded outbound queue, the liveness timer and a cancellation token. All per-connection state lives in that task, so it needs no locks. Cancellation is polled first, then the deadlines; inbound frames and commands share an unbiased inner `select!`, so neither can starve the other (D-22).
- Writes happen inside the loop with a 10 s timeout, so a peer that stops reading cannot block the task forever.
- The engine communicates with connection tasks through bounded `mpsc` channels, never by unbounded buffering. Commands use back-pressure. A session never waits on its consumers (D-22): lifecycle state (awaiting hello, established, closed) is published on a `watch` channel, which always holds the latest value, and informational events (pong RTT, peer errors) go to a bounded channel with `try_send` and are dropped with a log entry when it is full.
- Shutdown uses a `CancellationToken` tree: engine → listener → connections. Each connection sends `goodbye` and closes within the 2 s grace period.

### 4.2 Framing

A small hand-written `tokio_util::codec` decoder (`protocol::FrameCodec`): 4-byte big-endian length, 64 KiB maximum for the first frame and 1 MiB afterwards, lengths validated before any buffer is reserved (D-21). Decoding into messages is a separate step in `protocol`, which keeps framing errors (fatal) distinct from message errors (often non-fatal).

### 4.3 Message decoding

Two phases, on both platforms:

1. Parse the payload into a generic JSON object and read `type`, `id`, `reply_to`.
2. Look up `type`. Unknown types produce `unsupported_message`; known types decode `body` into a typed struct and validate limits.

This keeps unknown-type handling explicit and keeps a malformed body from being confused with a malformed envelope.

### 4.4 TLS (M2)

- `rustls` with its default `aws-lc-rs` provider, TLS 1.3 only, ALPN `openlink/1`, no resumption, no early data.
- Custom `ServerCertVerifier` (phone side is Kotlin, so this is used only by Rust test clients and tools) and `ClientCertVerifier` (PC). They pin the SPKI fingerprint as defined in the specification §7 and delegate signature checks to `rustls::crypto::verify_tls13_signature`. They never skip signature verification.
- After the handshake the server checks that ALPN `openlink/1` was negotiated, because rustls accepts clients that offer no ALPN. No session tickets are issued and no sessions are stored.
- After the handshake the session re-derives the peer fingerprint from the connection's peer certificate and decides the connection state (trusted, pairing-only, reject). The verifier and the session share the trust store through `Arc`.

## 5. Desktop application: `apps/desktop`

- **Tauri 2** shell with a React + TypeScript + Vite frontend rendered by WebView2.
- The engine runs in the Tauri process. Closing to the tray destroys the window and WebView2 by default. With memory saver disabled, closing hides the window. The engine keeps running in either mode. "Quit" in the tray stops the engine gracefully. No Windows service: a per-user process needs no elevation, can show UI, and is simpler to install and debug.
- `src-tauri` contains only glue: Tauri commands that call the engine, an event bridge from engine events to Tauri events, tray, window management, OS integration (network-profile detection, toasts, autostart). It contains no protocol logic.
- IPC types are generated for TypeScript from Rust types (`tauri-specta`, confirmed in M3), so the UI never hand-writes wire shapes.
- Tauri capabilities restrict the frontend to the specific commands it uses. The frontend has no filesystem, shell or HTTP plugin access beyond what a feature needs.
- Frontend structure: `src/components/` (design-system primitives), `src/features/<feature>/` (screens and hooks per feature), `src/lib/` (IPC client, theme, shortcuts). Design rules live in `.kiro/steering/design-system.md`.
- Plugins expected: `single-instance` (M3), `autostart` (opt-in, M3), `notification` (M4), `dialog` (file picking, M4).

### 5.1 Webcam delivery

The webcam receiver has a single delivery owner per authorized phone session. The in-app viewer reads bounded AVC packets through binary IPC and decodes with WebCodecs in WebView2. It reports requested, received and rendered frame rates independently. For system camera delivery, a Rust task writes these packets to a dedicated child process through inherited stdin. The helper owns the Media Foundation H.264 transform, one current decoded image and a session-lifetime virtual camera. Frame Server loads the COM source to serve 1280×720 NV12 samples at 30 or 60 fps independently of React. Output sample cadence can exceed the arrival rate of unique phone frames. The native publisher clears its decoded frame on decoder reset and ages out old frames to neutral output. The phone must approve the requested camera before either path receives pictures. Destroying the main window releases preview ownership. Virtual-camera ownership lasts until stop, revocation, disconnection or application exit.

## 6. Android application: `apps/android`

One Gradle project with two modules.

### 6.1 `:core` (pure Kotlin/JVM library)

Protocol types, framing, two-phase decoding, client session, TLS client setup (M2) and the reconnection policy (M2). It depends on `kotlinx-serialization-json` (JSON tree API only, no compiler plugin) and `kotlinx-coroutines-core` only. Because it has no Android dependency, its unit tests and the interoperability tests run on the JVM against the Rust engine without an emulator.

- Sockets: `java.net.Socket` / `javax.net.ssl.SSLSocket` on `Dispatchers.IO`. These are the APIs Android's TLS stack (Conscrypt) and Keystore-backed keys work with directly.
- One actor coroutine per connection owns all session state. It consumes a single bounded inbox fed by a reader coroutine (blocking frame reads), a deadline-timer coroutine and caller commands. Writes are blocking and guarded by a watchdog that closes the socket on timeout (D-21); the write and the watchdog decide the outcome with one compare-and-set (D-22). Closing the socket unblocks the blocking read. Lifecycle state is a `StateFlow`; informational events are dropped when nobody reads them. However the actor ends, it closes the socket and channels and cancels its scope, and `Closed` is published only after every session coroutine has finished.
- Key material and trust are injected: `:core` receives an `X509KeyManager` and the expected peer fingerprint; it does not know about Android Keystore.

### 6.2 `:app` (Android integration and UI)

- **Identity**: an EC P-256 key generated in Android Keystore (non-exportable, StrongBox when available), exposed to TLS through an `X509KeyManager`.
- **ConnectionService**: a foreground service of type `connectedDevice` that runs whenever at least one PC is trusted and the user has not paused OpenLink. It owns discovery, reconnection and the session, and its required notification shows the state ("Connected to Workstation", "Waiting for Workstation"). It is started from the UI, from `BOOT_COMPLETED` and from `MY_PACKAGE_REPLACED`. It is never started from a network callback, because Android 12+ forbids starting foreground services from the background. Manifest: `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_CONNECTED_DEVICE`, and `CHANGE_NETWORK_STATE` as the type's prerequisite permission ([service types](https://developer.android.com/develop/background-work/services/fgs/service-types)). The M2 spec confirms the exact set on Android 17.
- **Network awareness**: inside the running service, `ConnectivityManager.NetworkCallback` triggers reconnect attempts on Wi-Fi/Ethernet changes, and `NsdManager` resolves trusted PCs by their TXT `id`.
- **Permissions**: `ACCESS_LOCAL_NETWORK` (runtime, Android 17+ when targeting API 37), `POST_NOTIFICATIONS`, `CAMERA` (QR scan only), notification-listener access (M4). Each is requested in context with an explanation, and each revocation is handled.
- **QR scanning**: CameraX with ZXing `core` decoding, so the app has no dependency on Google Play services.
- **UI**: Jetpack Compose with a customized Material 3 theme that follows the OpenLink identity.

### 6.3 Webcam capture

Android intersects Camera2 output sizes and frame-rate ranges with MediaCodec H.264 encoder capabilities and prefers hardware encoders. Where regular 60 fps capture is unavailable, a supported fixed 120 fps constrained Camera2 session can feed a surface encoder capped to 60 fps at its input. This preserves encoded reference pictures. Manual adjustments are disabled for 60 fps sessions. After fresh phone approval, a foreground camera service owns capture and uses bounded buffering on a dedicated authenticated video connection. Stop, permission revocation and loss of the control connection cancel the stream and release the camera.

## 7. Connection lifecycle

```
Phone                                                     PC
 network available ─┐
 trusted PC known?  ├─► resolve: mDNS (id match) ∥ last known addresses
                    └─► TCP connect (5 s / address, parallel; the first TCP success cancels the others, then TLS runs on that one socket)
                         TLS 1.3, mutual, pinned ─────────────────────► verify client fp ∈ trust store
                         hello ◄──────────────────────────────────────► hello
                         session: ping every 30 s, idle timeout 90 s
 failure ─► backoff 1 s, 2 s, 4 s … 60 s max, ±20 % jitter; reset on network change or success
```

The PC tracks sessions by device ID. A new session from a device replaces its old one (specification §5).

The engine supports several trusted devices and several simultaneous sessions, because a server naturally handles more than one client. The initial UI presents one selected device. A multi-device UI is a future feature.

## 8. Persistence

| Data | PC | Phone |
|---|---|---|
| Identity private key | Windows Credential Manager (DPAPI, per user) via `keyring-core` + `windows-native-keyring-store` | Android Keystore, non-exportable |
| Trust store | `%APPDATA%\OpenLink\trusted_devices.json`, atomic replace | App-private storage (DataStore, decided in M2) |
| Settings | `%APPDATA%\OpenLink\settings.json` | DataStore |
| Transfer history (M4) | App data directory; format decided in M4 | App-private storage |

Every stored format has a `version` field and a migration path from its first release.

## 9. Error handling and logging

- Rust: `thiserror` enums per module at library boundaries; no `unwrap`/`expect` on runtime data. The Tauri layer maps engine errors to user-facing states with a cause and a fix ("Windows Firewall blocks connections on Public networks. Set this network to Private.").
- Kotlin: sealed result/error types in `:core`; exceptions do not cross module boundaries untyped.
- Logging: `tracing` (Rust) and a thin logger in Kotlin. Logs never contain secrets, pairing secrets, private keys, notification contents, clipboard contents or file names at default levels. Logs stay on the device.

## 10. Testing strategy

| Layer | What | Where |
|---|---|---|
| Unit | Codec, decoding, validation, state machines, SAS/proof vectors | Rust `#[cfg(test)]`, Kotlin JUnit in `:core` |
| Conformance | Shared fixtures decoded and re-encoded by both implementations | `protocol/fixtures`, both test suites |
| Property / fuzz | Arbitrary frames and JSON never panic and never allocate beyond limits | `proptest` in M1; `cargo-fuzz` targets in M5 |
| Integration | Engine against an in-process Rust client over loopback | `crates/openlink-core/tests` |
| Interoperability | Kotlin `:core` client against the Rust dev server | `scripts/interop.ps1`, CI |
| Android runtime | `:core` on an emulator or device through `adb reverse` | `:app` instrumented test |
| UI | Component and screen behavior, manual visual QA per design-system checklist | M3 |

## 11. Lessons from existing projects

| Project | What OpenLink takes | What it avoids |
|---|---|---|
| KDE Connect | TLS with self-signed certificates, capability-based features, separate connections for payloads | Plaintext identity packets before TLS and identity not bound to the certificate ([CVE-2025-66270](https://www.sentinelone.com/vulnerability-database/cve-2025-66270/)); short verification codes as the pairing authenticator ([CVE-2025-32898](https://www.sentinelone.com/vulnerability-database/cve-2025-32898/)); newline-delimited JSON |
| LocalSend | Simple, documented protocol; receiver accepts or rejects transfers from metadata first | Unauthenticated fingerprints in multicast announcements used as identity ([protocol](https://github.com/localsend/protocol)) |
| Sefirah | Product scope and Android limitations (restricted settings, sensitive-notification redaction) documented for users | Features that depend on ADB or Shizuku in the standard path ([README](https://github.com/shrimqy/Sefirah)) |
| scrcpy | Separate sockets per stream, minimal framing, for future screen mirroring | Its ADB-based server model as a default requirement |

## 12. Implemented components (M2 + M3, 2026-12-24)

| Component | Location | Notes |
|---|---|---|
| TLS transport | `crates/openlink-core/src/transport/tls.rs` | Verifier chosen from the ClientHello ALPN (`openlink/1` trusted, `openlink-pair/1` window only) |
| Identity | `crates/openlink-core/src/identity.rs`, `apps/desktop/src-tauri/src/keystore.rs`, `apps/android/app/.../identity/` | PC key in Credential Manager; phone key in Keystore |
| Trust store | `crates/openlink-core/src/trust.rs`, `apps/android/app/.../trust/` | Atomic write-through replace (PC), `AtomicFile` (phone) |
| Engine | `crates/openlink-core/src/engine/` | `state.rs` (trust set, registry, versions, snapshots), `conn.rs` (accept loop, limits, sessions), `pairing.rs` (window, request-bound decisions) |
| Discovery | `crates/openlink-core/src/discovery.rs`, `apps/android/app/.../connection/Discovery.kt` | mdns-sd advertiser; NsdManager resolution by TXT `id` |
| Desktop bridge | `apps/desktop/src-tauri/src/backend.rs`, `view.rs`, `commands.rs` | `engine` event with an `EngineView`; QR sent as a module matrix |
| Phone connection | `apps/android/app/.../connection/ConnectionManager.kt`, `ConnectionService.kt` | Process-wide manager; `connectedDevice` service observes it |
| Phone TLS and pairing | `apps/android/core/.../transport/TlsTransport.kt`, `pairing/` | Pure JVM, unit-tested |

Unpair is a control signal: the session sets a `watch` flag (Rust) or `StateFlow` (Kotlin) and the PC revokes inside the session task before the next frame is read.

## 13. Notifications and clipboard (M4.1 + M4.2)

```
Android                                             Windows
NotificationListenerService ─► NotificationHub ──┐      ┌─► engine NotificationStore ─► features event ─► Notifications page
  (privacy filter, app filter, icons, seq)       │ TLS  │      (seq, snapshots, tombstones,       │
ClipboardShare (focused reads, share target,     ├──────┤       icons, dismissals)                 ├─► toasts (WinRT)
  received text, Copy action, ledger)            │      └─► engine ClipboardBook ──────────────────┼─► Clipboard page
FeatureLink (feature_state, effective access)  ──┘           (acks, replay, retention)           └─► clipboard_win (Win32)
```

- **Authorization** (`openlink-core/src/features/permissions.rs`, Kotlin `core/features/PhonePolicy.kt`): permissions are stored per device (PC trust store, phone `TrustedPc`), exchanged as `feature_state`, and combined with the peer's capabilities into `Effective`. The engine checks `Effective` in the same critical section that checks the connection registration, for every received and every sent feature message.
- **Engine state** (`engine/state/feature_ops.rs`): one `DeviceFeatureState` per paired device (store, icon cache, gate epoch) and one `ClipboardBook` for all devices, all under the existing state lock. Feature changes are published on a second `watch` channel (`Engine::subscribe_features`), separate from the device snapshot, with `Arc`-shared entries. A 1 s tick handles dismissal and clipboard timeouts and expiry.
- **Sessions:** `SessionCommand::SendGated` (Rust) and `ClientSession.send(message, gate)` (Kotlin) drop queued messages whose gate closed; a dropped-feature-event counter triggers a resynchronizing snapshot.
- **Desktop** (`apps/desktop/src-tauri`): `feature_bridge.rs` turns feature snapshots into the `features` event, toasts (`toast.rs`, WinRT on the main thread) and automatic application of received text; `clipboard_win.rs` owns the Win32 clipboard window thread (D-25); `feature_commands.rs` holds the twelve narrow IPC commands. The web view never touches the clipboard or the network.
- **Android** (`apps/android/app`): `notifications/` (listener, hub actor with a bounded inbox, extractor), `clipboard/` (share coordinator, notifier with Copy action, share activity), `connection/FeatureLink.kt` (per-session routing). Pure logic (policy, text cleaning, snapshot parts, clipboard ledger) is in `:core/features` and tested on the JVM.
- **Nothing persists** except permissions, the phone's app filter and the list of apps seen in notifications (names only). Notification content, icons and clipboard text live in memory and are deleted on revocation, unpairing, expiry or exit.

## 14. File transfer (M4.3)

Specification §11.7, decisions D-12 and D-26, threat T27.

- **Control** on the session: `file_offer`, `file_response`, `file_cancel` under capability `files` and the `files_send`/`files_receive` flags of `feature_state`.
- **Data** on one `openlink-file/1` TLS connection per transfer, always opened by the phone. The PC's `ServerTls` picks a third server configuration (trusted fingerprints only) by ALPN; `conn.rs` hands such connections to `engine/state/file_ops.rs`, which claims the transfer under the state lock.
- **Core modules:** `files/names.rs` (sanitization), `files/stream.rs` (header, pipelined send and receive, finalization), `files/book.rs` (per-device transfer table and state machine). Kotlin: `core/files/FileStream.kt` (same stream and names), app `files/FileTransfers.kt` (MediaStore, SAF, share sheet, notifications).
- **UI updates** come from a `watch` snapshot published on change and at most four times a second while bytes flow (250 ms tick); the desktop bridge forwards it as the `files` event; Android samples counters every 500 ms. No per-chunk events.
- **Desktop glue** (`src-tauri/src/files.rs`): native pickers (`tauri-plugin-dialog`, Rust side only), native drag and drop (window `DragDrop` events), Open and Show in folder by transfer id and index.

## 15. Phone Gallery

- **Authorization.** Android stores an off-by-default Gallery grant per PC and intersects it
  with current OS visual media access. The existing control session negotiates `gallery` and
  issues a single-use lease token. The Rust listener admits Gallery traffic only through the
  pinned TLS channel described in [protocol §11.12](../protocol/specification.md#1112-gallery-read-only-phone-media-v03).
- **MediaStore.** A socket worker reads bounded metadata pages with provider selection and sort
  arguments. It uses a lazy folder index of at most 4,096 entries. A bounded handle table maps
  session-scoped IDs to typed MediaStore locators. Reads revalidate locators against the currently
  authorized collection. The worker registers its observer only for the lease and reports
  catalog changes without polling the library.
- **Windows.** The lazily loaded Gallery route renders only visible rows and retains at most
  768 catalog entries at a time. It limits thumbnail IPC to two requests and its in-memory
  thumbnail cache to 16 MiB or 256 entries. The tray and other views do not open a Gallery lease.
- **Preview.** Binary IPC carries thumbnails and bounded photo chunks. WebView2 video uses a
  private Tauri URI on the main webview, with a random per-viewer URL, no-store responses and
  ranges up to 2 MiB. The Gallery channel has one active operation and a four-request queue.
  Android and WebView2 use their existing image and video decoders.
- **Downloads.** MediaStore content URIs enter the existing file-offer engine. Normal transfer
  permission, acceptance, integrity checks, destination naming and cancellation still apply.
  Revocation stops pending Gallery offers and active Gallery-origin transfers.

## 16. Shared folders (development)

The [Files browser](SHARED_FOLDERS.md) loads on demand. Ordinary transfers and
Gallery retain independent permissions. A paired PC can request an explorer lease
when both peers negotiate [explorer](../protocol/specification.md#1114-explorer-development).
The phone checks per-share grants independently for reads and mutations.

- Android keeps picker grants in the system and persists share labels and access
  lists with device trust. A changed sharing epoch cancels the active lease.
  ExplorerWire validates flat requests in Kotlin core. ExplorerSession binds the
  authenticated PC and epoch to DocumentTree, which owns provider calls, handles
  and one listing snapshot. There is no periodic storage scan.
- The Rust engine reuses the pinned binary Gallery listener. Separate magic, tokens,
  pending slots and cancellation keep the two services independent. Each lease
  executes one request at a time. An upload or download switches the same socket
  into the existing single-file SHA-256 pipeline until its acknowledgement.
- Tauri mediates selections, inbound drops, batch traversal and directory guards.
  IPC exposes bounded metadata, binary previews and transfer counters. The webview
  never supplies a local path. Closing it releases the viewer while an authorized
  transfer can finish in the native task. The next window can inspect its status.
- The UI keys browser state to the phone and authorization epoch, discards obsolete
  page responses and renders a window of rows. Search walks immediate-child pages
  within a bounded scope on demand. Switching to another phone clears selection,
  history, preview URLs and the internal copy/cut selection.
- Android renders PDF page one in an isolated process and obtains thumbnails from
  the local provider. Text and allowlisted small media previews remain in memory
  only while open. Original files are never launched by the explorer.

The optional `explorer_resume` handshake runs inside that same lease. A receiver
keeps an app-private prefix named by a hash of peer, revision, destination and
authorization scope. It has no independent access rights. A new request must
resolve a fresh handle and match current metadata, the whole source digest and
the prefix digest. A single-use prepare response precedes the suffix stream.
Its normal checksum is followed by verification of the whole file while copying
into the existing publication path. Progress distinguishes verified reused bytes
from network traffic. There is no journal of executable operations or background
retry service. Provider documents are never opened for append.

Authorization changes close the data socket and send `explorer_reset` on
the control connection. The two events can arrive in either order. The Files
page keys its explorer by device and permission epoch. After a grant changes,
wait for the new epoch before opening a fresh lease. A socket closing alone
does not acknowledge a policy update.
