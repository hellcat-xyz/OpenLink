# Decision Log

Each entry records a decision, the alternatives considered and the reasoning. Status is **Accepted**, **Proposed** (needs confirmation or a spike) or **Superseded by D-n**. Add new entries at the end; do not rewrite accepted entries, supersede them.

Versions below were the current stable releases on 2026-12-23 and are pinned in lockfiles at scaffolding time.

---

### D-1 Monorepo with independent implementations per platform
**Status:** Accepted

One repository holds the Rust engine, desktop app, Android app, protocol specification and fixtures. The Android app implements the protocol in Kotlin instead of embedding the Rust engine.

Alternatives: Rust engine on Android through UniFFI/JNI.

Reasoning: Android's TLS stack works directly with non-exportable Android Keystore keys; using rustls on Android would require either exporting key material or a JNI signing callback for every handshake. Discovery (NsdManager), permissions and the foreground service must be Kotlin anyway. A Rust library on Android adds NDK cross-compilation, a binding layer and a few MB per ABI. The protocol is deliberately small (length-prefixed JSON), so a second implementation is cheap, and shared fixtures plus live interop tests keep the two in agreement. Revisit if the shared logic grows substantially (for example, screen mirroring codecs).

### D-2 PC is always the server; phone always connects
**Status:** Accepted

Alternatives: both sides listen and connect (KDE Connect); phone as server.

Reasoning: the phone learns the PC's address and fingerprint from the QR code; Android provides reliable network-change callbacks for driving reconnection; a single direction halves the connection logic. Cost: inbound firewall rules on Windows (see R3). A reverse fallback (phone listens) is not planned; it would double the attack surface on the phone.

### D-3 TLS 1.3 with mutual authentication and SPKI pinning
**Status:** Accepted

Self-signed certificates, ECDSA P-256, SHA-256 fingerprint of `SubjectPublicKeyInfo` as identity. Validity dates and names ignored. No session resumption, no 0-RTT.

Alternatives: Noise protocol (snow); PAKE-based pairing (SPAKE2/CPace); certificate pinning on the whole certificate; Ed25519 keys.

Reasoning: TLS 1.3 is available natively on Android 10+ and through rustls, with well-reviewed implementations on both sides; Noise has no platform-native Android implementation and would put a custom library on the phone. A PAKE is unnecessary because the QR code is an authenticated out-of-band channel carrying a full fingerprint and a 128-bit secret. Pinning the key instead of the certificate lets the PC regenerate its certificate freely. P-256 because Android Keystore supports it on every API 29+ device and rustls verifies it; Ed25519 Keystore support is not universal on API 29.

### D-4 rustls with the default aws-lc-rs provider
**Status:** Accepted (verified build)

Alternatives: `ring` provider; native-tls/SChannel; OpenSSL.

Reasoning: rustls is memory-safe, maintained, and supports the custom verifiers pinning needs. The aws-lc-rs provider offers `X25519MLKEM768` hybrid post-quantum key exchange by default (verified locally: groups `X25519MLKEM768, secp384r1, X25519, secp256r1`). It built on this machine without CMake or NASM installed (rustls 0.23.49, tokio-rustls 0.26.6, first build 107 s). `ring` would build faster but lacks ML-KEM. SChannel is Windows-only and makes custom verification awkward.

### D-5 Length-prefixed JSON framing
**Status:** Accepted

4-byte big-endian length, 1 MiB maximum, UTF-8 JSON object payload, `{type, id, reply_to, body}` envelope. File contents travel on separate connections (D-12), so the control channel needs no binary frames.

Alternatives: Protobuf; CBOR; newline-delimited JSON (KDE Connect).

Reasoning: JSON is easy to inspect in logs and fixtures and has mature, stable libraries on both sides (`serde_json`, `kotlinx-serialization-json`). Control messages are small; encoding size and speed are not a bottleneck. Protobuf adds a code generator to both builds; kotlinx CBOR/Protobuf support is still marked experimental. Newline delimiting has no upfront size limit and breaks on embedded newlines. An explicit length lets receivers reject oversize frames before reading them.

### D-6 Protocol versioning by major version and capabilities
**Status:** Accepted

Major version in ALPN (`openlink/1`) and `hello.protocol`; optional features advertised as capabilities; unknown fields ignored; unknown types answered with `unsupported_message`.

Reasoning: avoids a minor-version matrix; both apps update independently through different channels, so tolerant decoding matters.

### D-7 QR pairing with HMAC proof and PC-side SAS confirmation
**Status:** Accepted

See specification §8. The QR code carries the PC fingerprint, a 128-bit single-use secret, addresses and the PC name. The phone proves knowledge of the secret with an HMAC bound to both fingerprints. The PC shows a 6-digit code derived from both fingerprints and a nonce it picks after the phone's key is fixed; the user accepts on the PC.

Alternatives: secret alone with no confirmation; confirmation code alone (KDE Connect); TLS exporter for channel binding.

Reasoning: secret plus pin defeats network attackers; the SAS protects against a leaked QR code at the cost of one click. Binding to fingerprints achieves the same as a TLS exporter here, and the JDK has no public exporter API, which would block JVM-based interop tests.

### D-8 Identity key storage
**Status:** Accepted

PC: PKCS#8 private key in Windows Credential Manager via `keyring-core` 1.x + `windows-native-keyring-store` 1.x (DPAPI-protected, per user). Phone: non-exportable Android Keystore key, StrongBox when available.

Alternatives (PC): DPAPI `CryptProtectData` through the `windows` crate with an encrypted file; plain file with ACLs.

Reasoning: Credential Manager gives the same DPAPI protection without hand-written unsafe FFI; `keyring-core` has native stores for macOS and Linux if the engine is reused there. A P-256 PKCS#8 key (~140 bytes) fits the 2560-byte credential limit. The engine reaches it through a `SecretStore` trait so tests use memory.

### D-9 Discovery with mDNS/DNS-SD, PC-only advertisement
**Status:** Accepted

PC advertises `_openlink._tcp.local.` with `mdns-sd` 0.23 (pure Rust). Phone browses with `NsdManager`. Fallback to last known addresses and manual entry.

Alternatives: UDP broadcast (KDE Connect); UDP multicast announcements (LocalSend); NsdManager system picker (`FLAG_SHOW_PICKER`), which avoids `ACCESS_LOCAL_NETWORK`.

Reasoning: DNS-SD is standard and has a system implementation on Android. The phone does not advertise, which reduces tracking. The system picker is a one-shot user selection and cannot support background reconnection, so OpenLink requests `ACCESS_LOCAL_NETWORK` (Path B in the [Android documentation](https://developer.android.com/privacy-and-security/local-network-permission)).

### D-10 Desktop process model: engine inside the Tauri process
**Status:** Accepted

The app stays in the tray when its window closes; no Windows service.

Reasoning: no elevation, a single process to debug, and UI access for pairing confirmations. A service would add installer complexity and an IPC boundary without user benefit for a per-user tool.

### D-11 Android I/O on blocking sockets with coroutines
**Status:** Accepted

`java.net.Socket`/`SSLSocket` on `Dispatchers.IO`, reader and writer coroutines per connection.

Alternatives: Ktor network sockets with Ktor TLS; Netty; OkHttp.

Reasoning: `SSLSocket` is the API that platform Conscrypt and Keystore-backed `KeyManager`s are tested with; it supports TLS 1.3 and ALPN on API 29+. Ktor's TLS implementation does not use the platform provider. One connection per device needs no non-blocking I/O.

### D-12 File contents on separate TLS connections
**Status:** Accepted; details in D-26

Each transfer opens its own phone-initiated TLS connection, authenticated like the session. Alternative: multiplex chunks on the session connection with per-stream flow control. Separate connections keep control messages responsive and reuse TCP flow control, at the cost of one handshake per transfer (negligible on a LAN).

### D-13 QR scanning with CameraX and ZXing core
**Status:** Accepted

Alternatives: ML Kit barcode scanning; Google Code Scanner.

Reasoning: both alternatives depend on Google Play services or ship closed-source models, which blocks F-Droid distribution and de-Googled devices. ZXing `core` 3.6.0 is Apache-2.0 and offline.

### D-14 Typed desktop IPC with tauri-specta
**Status:** Proposed (confirm at M3 start)

`tauri-specta` 1.0.x generates TypeScript bindings for commands and events from Rust types. Fallback: `ts-rs` for types with hand-written command wrappers.

### D-15 React Bits not used
**Status:** Accepted (confirmed by owner 2026-12-23)

React Bits is licensed MIT + Commons Clause ([README](https://github.com/DavidHDev/react-bits/blob/main/README.md)). Commons Clause is not an open-source license and restricts selling the software, so vendored components would stop OpenLink from being purely MIT. Interactions are built with Motion, Radix primitives, custom components and CSS. The design-system steering file has been updated.

### D-16 Icons and UI primitives
**Status:** Accepted

Hugeicons free Stroke Rounded set only (`@hugeicons/react` + `@hugeicons/core-free-icons`, MIT, [license](https://hugeicons.com/license-agreement)), with no Pro or other proprietary icon assets; Radix UI primitives (`radix-ui`, MIT); Motion (MIT). All bundled; no CDN.

### D-17 Plaintext transport limited to loopback during M1
**Status:** Accepted

M1 has no TLS. The plaintext listener and client refuse non-loopback addresses; devices reach the host through `adb reverse`. The plaintext path is removed from production code in M2 and survives only as an in-memory test transport.

Reasoning: lets M1 validate framing and interop without any possibility of user data crossing a network unencrypted. The CLI and all tests use fixed synthetic names (for example `openlink-cli`), never the hostname or other real device data.

### D-18 Identifiers
**Status:** Accepted

- Android application ID and Kotlin root package: `io.github.hellcatxyz.openlink`.
- Desktop: the Tauri `identifier` is `io.github.hellcatxyz.openlink`, which is also the basis for the Windows AppUserModelID (M3).
- Windows Credential Manager service name: `io.github.hellcatxyz.openlink` (M2).
- License notice: "Copyright (c) 2026 hellcat".

### D-19 Command palette on cmdk
**Status:** Proposed (confirm when the command palette is built)

`cmdk` (MIT) provides filtering, keyboard navigation and accessible listbox semantics. It is rendered inside a Radix Dialog and styled with OpenLink tokens.

### D-20 Hardening rules added before M1 implementation
**Status:** Accepted

Owner requirements folded into the specification:

- Limits apply to both pending and established connections: 8 pending, 16 total, 64 KiB for the first frame, and bounded queues (§6.3).
- Hello and idle deadlines are reset only by **complete** frames, so a peer that dribbles bytes cannot extend them (§3).
- No device metadata goes to unauthenticated parties. The PC sends no `hello` to a pairing candidate until its proof verifies, and mDNS carries no human-readable name (§8, §10).
- Revocation closes active sessions immediately (§9).
- Pairing defines behavior for interrupted connections, expired secrets, simultaneous attempts and trust-store write failures (§8.3).
- M2 must test that a peer presenting a trusted certificate without its private key is rejected, which proves `CertificateVerify` is checked (§7).
- Background and boot-time connectivity on Android stays provisional until verified on physical devices (spike S3).

### D-21 M1 implementation choices
**Status:** Accepted

- **Hand-written frame decoder** instead of `LengthDelimitedCodec`. It is about 40 lines, and it maps the zero-length, oversize and truncation cases directly to protocol error codes. It also lets the first-frame limit differ from later frames.
- **Manual JSON mapping** instead of serde derive or the kotlinx-serialization compiler plugin. Messages are decoded by hand from the generic JSON tree on both sides. This makes the two-phase rules, fallback enums and byte limits explicit and identical, and it removes the serialization compiler plugin from the Android build. Revisit if the message count grows large in M4.
- **A single actor coroutine per Kotlin session** owns all state, fed by a reader coroutine and a deadline-timer coroutine. It needs no mutex and no experimental `select` timeouts.
- **`rust-toolchain.toml` uses the `stable` channel**, with `rust-version = "1.100"` in `Cargo.toml` as the minimum. Pinning an exact patch release would force a separate toolchain download for every contributor. *Superseded by D-22: pinned to 1.100.1.*

### D-22 M1.1 reliability hardening
**Status:** Accepted

Choices made while fixing the findings recorded under M1.1 in `docs/DEVELOPMENT_STATUS.md`.

- **Lifecycle state is separate from informational events.** A session publishes `AwaitingHello`, `Established` and `Closed` as state (Rust `tokio::sync::watch`, Kotlin `StateFlow`). Publishing never waits, the latest value is always readable, and the terminal `Closed` cannot be lost. Pong RTTs and peer errors are informational events on a bounded channel, sent with `try_send` and dropped when the consumer falls behind. Rejected: blocking sends (a slow consumer stalls networking, timeouts and cleanup) and reserving channel slots for lifecycle events (tokio supports it, kotlinx channels do not, so the two implementations would differ).
- **Fair session loop (Rust).** Cancellation is polled first, then the hello/idle deadline and the ping timer. Timers move into the future after firing, so they cannot starve other work. Inbound frames and commands share an unbiased inner `select!`. Rejected: a fully unbiased loop, which would lose cancellation priority.
- **Kotlin session cleanup.** The actor's end is a single non-suspending `finish()` in a `finally` block. Unexpected exceptions become `CloseReason.Internal` instead of escaping to the uncaught-exception handler, which crashes an Android process. The terminal state is published from the scope job's completion handler, so `awaitClosed()` returning means no session coroutine is still running. The timer is woken through a conflated channel when the deadline moves earlier.
- **Duplicate-key policy.** Duplicates are accepted (senders must not emit them), but every occurrence must be valid JSON under §3 before the last one wins. This is serde_json's existing behavior, so no wire behavior changed for Rust. Kotlin gets the same result from a token scan of the raw payload (string escapes and surrogate pairing, literals, numbers and their double range, depth, raw control characters), while kotlinx still checks the structure. Rejected: rejecting all duplicates (needs a custom map visitor in Rust and a custom parser in Kotlin, and it would change accepted inputs), and a full custom JSON parser.
- **Rust toolchain pinned to 1.100.1** in `rust-toolchain.toml`. This replaces the `stable` channel from D-21: local builds and CI now use the same, verified compiler, and a new stable release can no longer change lints or behavior unannounced. The cost is one toolchain download per machine. Update the pin deliberately, with a full test run. CI installs it with `rustup toolchain install`.

### D-23 M2.1 spike outcomes (proposed)
**Status:** Proposed, pending owner approval and the physical-phone run

- **Pairing on a separate ALPN `openlink-pair/1`** instead of pairing states on `openlink/1` (spike S1). The connection kind is fixed by the ClientHello before certificate verification; trusted connections never carry pairing messages; re-pairing a still-trusted phone needs no exception. Cost: a second server configuration and rustls' lazy acceptor. The ALPN value is visible on the LAN; it reveals only that a pairing is happening.
- **Keystore identity digests `SHA-256` + `NONE`**: Conscrypt signs `CertificateVerify` with `NONEwithECDSA`.
- **TLS close:** the phone never half-closes; see the proposed §5 change in DEVELOPMENT_STATUS.
- **Keep mdns-sd (D-9)** with interface filtering and short TTLs. The Windows DNS-SD API was rejected because it can only advertise the computer name and needs FFI.
- **Spike dependencies** (spikes only): rustls 0.23.49, tokio-rustls 0.26.6, rcgen 0.14.12 (aws-lc-rs backend), aws-lc-rs 1.20, subtle 2.6, mdns-sd 0.23.1, windows-sys 0.61. All under allowed licenses.
### D-24 M2 + M3 implementation choices

**Status:** Accepted (2026-12-24)

- **D-23 approved by implementation:** separate pairing ALPN, digests `SHA256`+`NONE`, phone does not half-close TLS, interface-filtered mDNS with 120 s TTLs, handshake timeout cleared after the handshake. Recorded in the specification.
- **Default port 4716** (IANA: unassigned range 4712–4724), OS-assigned port if busy.
- **`unpair` is a control signal, not an event.** A `watch` flag plus an in-task hook revoke before the next frame; lifecycle state stays independent of the lossy event channel (M1.1 rule kept).
- **Versioned trust mutations** in the engine instead of an owner task: the verifier needs synchronous reads, so the trust set stays behind one short-held mutex, and every write is tagged with the version it persisted.
- **Pairing decisions carry the request id** shown in the UI.
- **Goodbye reason `disconnected`** for a user-requested disconnect: the phone stops automatic reconnection until its user taps Connect. The PC cannot dial the phone (D-2), so there is no "reconnect" action on the PC.
- **New runtime dependencies:** `atomicwrites` 0.4.4 (MIT; write-through atomic replace of the trust store, keeps `unsafe` out of our crates), `keyring-core` 1.1 + `windows-native-keyring-store` 1.1 (MIT/Apache-2.0, per D-8), `qrcode` 0.15 (MIT/Apache-2.0, QR matrix generated in Rust so the secret never reaches the web view as text), `zeroize` 1.9 (MIT/Apache-2.0). Android: CameraX 1.7.0 and ZXing core 3.6.0 (Apache-2.0, per D-13), Compose BOM 2026.08.00 (Apache-2.0; newer BOMs need compileSdk 37.1, which is not installed). Dev only: `jsqr` 1.4.0 (Apache-2.0) to read the QR code from the desktop window in end-to-end scripts.
- **Native window frame** (Windows decorations with theme sync) instead of a custom title bar: keeps snap layouts and standard controls.
- **Network category check** runs `Get-NetConnectionProfile` with fixed arguments from the backend; no shell access for the web view.
- **Developer phone in `openlink-cli`** stores its development key in a file under `target/`; real devices keep keys in Credential Manager or Keystore.

### D-25 M4.1 + M4.2 notifications and clipboard

**Status:** Accepted

- **Authorization in three parts.** Capabilities (`features`, `notifications`, `clipboard`) say what a side implements; per-device permissions say what the user allowed locally; `feature_state` tells the peer. A feature is in effect only when all agree, and each side enforces its own policy on receipt (specification §11.4). Every permission starts off: new pairings, re-pairings and trust stores written before M4. Rejected: one combined "trusted means allowed" flag (a pairing would grant access to notifications and clipboard), and permissions decided by the UI only.
- **Revocation cancels queued messages.** Feature messages are queued with a gate (an epoch per device on the PC, per session on the phone) that the session checks before writing; a revocation bumps the epoch. Mirrored notifications and pending received text are deleted when the permission goes. Rejected: draining the queue on revocation (needs a second channel and races the writer).
- **Notification ordering by phone sequence numbers** with bounded tombstones and snapshot reconciliation by `as_of`, instead of per-key timestamps (phone clocks jump) or full snapshots for every change (traffic). Reconnect snapshots never raise toasts.
- **Clipboard replay memory.** Transfer ids (128-bit random) are remembered across sessions; per-sender sequence numbers restart with each session because a restarted app numbers from 1. A transfer re-delivered after a reconnect is a duplicate and is never applied twice.
- **Lost feature events are repaired, not prevented.** Sessions still never wait on consumers (D-22); a counter of dropped feature messages makes the owner request (PC) or push (phone) a full snapshot.
- **Windows clipboard via a narrow Win32 module.** `apps/desktop/src-tauri/src/clipboard_win.rs` uses `AddClipboardFormatListener`/`WM_CLIPBOARDUPDATE` on a message-only window thread (no polling), `OpenClipboard` with bounded retries, `CF_UNICODETEXT` only, at most 65,536 UTF-16 units scanned, and Microsoft's `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory` and `CanUploadToCloudClipboard` formats to detect and mark sensitive text. Loop prevention records the clipboard sequence number of every write OpenLink makes, also failed ones. It is the only `unsafe` code in the workspace: the desktop crate's lint is `deny` instead of the workspace `forbid`, and only this module allows it. Safety requirements, stated at each block: pointers come only from `GlobalLock` on handles owned by the clipboard (read) or allocated by us (write, freed on failure); reads stay within `GlobalSize`; the clipboard is closed on every path (RAII guard); the window and its message loop live on one thread, ended by `WM_CLOSE`. Rejected: `arboard` and `clipboard-win` (BSL-1.0, not on the license list, and no change listener in `arboard`), JavaScript clipboard APIs (the web view would need clipboard access and could not observe changes in the background).
- **Toasts through WinRT** (`ToastNotificationManager`) using the `windows` crate that Tauri already depends on, instead of `tauri-plugin-notification` (no click activation on Windows). Installed builds use the bundle identifier as AppUserModelID (the installer's Start menu shortcut); debug builds use Windows PowerShell's, the documented development fallback. A portable `openlink.exe` that was not installed shows no toasts. Lock-screen display and Do not disturb are governed by Windows; OpenLink hides previews by default.
- **App icons and labels on Android** come from `PackageManager` when the app is visible to OpenLink and otherwise from the `ApplicationInfo` that `Notification.Builder` records in the notification's extras; no `QUERY_ALL_PACKAGES` and no `<queries>` declaration. When neither works, the PC shows the package name and a generic icon. Icons are re-encoded as at most 96 px PNG on the phone and fully decoded with the `png` crate on the PC before use.
- **Android clipboard within platform rules:** reads only while OpenLink is focused (explicit paste, or "Send copies while OpenLink is open"), share target for `text/plain` (`EXTRA_TEXT` only), received text kept in memory with a content-free notification and a Copy action. No accessibility service, overlay, IME or focus stealing.
- **New dependencies:** `png` 0.18 (MIT/Apache-2.0, already in the lock through Tauri) in `openlink-core`; `windows` 0.62 features `Data_Xml_Dom`, `Foundation`, `UI_Notifications` and `windows-sys` 0.61 (both MIT/Apache-2.0, same versions as Tauri's) and `base64` 0.23 (MIT/Apache-2.0) in the desktop crate. No new Android dependencies.
- **Debug test utility:** the emulator run grants notification access with `adb shell cmd notification allow_listener`. This is only for automated tests; users grant it in Settings, and the app never suggests ADB.

### D-26 M4.3 file transfer

**Status:** Accepted (implemented 2026-12-24)

Confirms D-12 and fixes the details (specification §11.7).

- **One data connection per transfer, not per file.** A transfer is one offer of 1–64 files streamed in order on one `openlink-file/1` TLS connection, so many small files cost one handshake. Multiple connections were not added: one TCP stream already saturates the measured paths, and parallel streams would compete for the same Wi-Fi airtime.
- **The PC issues every token.** The phone is always the TLS client, so it opens the data connection in both directions. A 16-byte token from the PC's CSPRNG, bound to the transfer id and the TLS-authenticated device, single use, valid for 30 s after acceptance. Alternative: transfer id alone (it is secret too); the separate token keeps the binding under PC control and costs nothing.
- **Raw stream with per-file SHA-256 trailers and a confirmation byte.** No chunk framing: TCP and TLS already provide ordering and authenticity; SHA-256 trailers detect anything that differs from the source (including a source that changed while it was read), and the receiver's `00` after finalizing lets the sender report success only when the receiver has a verified file. Hashing happens while streaming on both sides; no file is read twice.
- **Pipelined I/O with fixed buffers.** Rust: a blocking worker does file I/O and hashing, the async task does TLS, four reusable 1 MiB buffers between them. Kotlin: the same with two threads and `ArrayBlockingQueue`. Memory per transfer is bounded (8 MiB at most across both stages) and independent of file size. No compression (most large files are already compressed).
- **No resumption.** An interrupted transfer fails; partial files are deleted; the user sends again. Safe resumption needs persistent partial state, source identity checks and a protocol extension; deferred until measurements show a need.
- **Destinations.** PC: user-chosen folder (default `Downloads\OpenLink`), partial file created exclusively in that folder, size reserved with `set_len`, `sync_all`, then a hard link to the first free name (atomic no-replace; rename after an existence check on file systems without hard links), so an existing file is never replaced. Phone: MediaStore `Download/OpenLink`, `IS_PENDING` until verified, deleted otherwise; MediaStore picks a free name. No storage permission on the phone.
- **Sources.** PC: native picker or native drop, handled in Rust; the web view only sees names and sizes and refers to a drop by id. Phone: Storage Access Framework and the share sheet; files whose provider reports no size are refused (stated in the UI). The app grants itself read access to shared URIs until the transfer ends.
- **Opening received files.** Only on explicit user action; on the PC programs and scripts (by extension) are never opened, Show in folder still works.
- **New dependency:** `tauri-plugin-dialog` 2.9.0 (MIT OR Apache-2.0, Tauri project; pulls `rfd` 0.18, MIT, and `tauri-plugin-fs`, MIT OR Apache-2.0) for the native file and folder pickers. It is used only from Rust commands; the capability grants the web view no dialog or filesystem permission.
### D-27 M5 window lifecycle: release the web view in the tray

**Status:** Accepted (implemented 2026-12-24)

OpenLink runs all day; before this change the hidden window kept six WebView2 processes alive (measured in the tray: 100.6 MB private working set, 319 MB commit, of which openlink.exe was 7.5 MB).

- **Closing to the tray destroys the window** when *Release the window in the tray* is on (default). The engine, tray, toasts, Windows clipboard listener, file transfers and the stored views live in Rust (`backend.rs`) and never depended on the window; a new window loads them through the existing `get_*` commands. With the setting off, the window is only hidden (faster reopening).
- **Window creation is serialized on the main thread** (`window.rs`): tray, second launch, toast click and drop requests all go through `run_on_main_thread`, which checks for an existing window first, so concurrent requests cannot create two windows. `tauri.conf.json` declares the window with `"create": false`; `RunEvent::ExitRequested` without an exit code is prevented so the last window closing never ends the process (Quit exits with code 0).
- **Show when ready.** A new window stays hidden until the page calls `window_ready` (fallback after 3 s), which avoids an empty frame and hands over a view requested before the page could listen (for example a clicked toast). Without a window, engine, feature and file views are stored but not serialized or emitted.
- **Restored state:** page, settings section and selected device in the web view's `localStorage` (identifiers only, no notification or clipboard content); window position and size in `window.json` in the config directory, used only if the title bar lies on a connected monitor and the window fits on it; theme from settings.
- **Rejected:** `MemoryUsageTargetLevel` and `TrySuspendAsync` (not measured: they keep every WebView2 process alive, and Tauri exposes them only through direct COM calls, which would add unsafe code); trimming working sets or terminating WebView2 processes (not supported, and paging memory out is not a reduction).
- **Launch at sign-in** uses the current user's `Run` registry value (`"<exe>" --minimized`), written with `reg.exe` without a shell, so no new dependency, no unsafe code and no elevation. Off by default.

### D-28 M5 release builds

**Status:** Accepted (2026-12-24)

- **Android R8 and resource shrinking** for release builds with the default optimized rules plus `proguard-rules.pro` for the project's serializers. Release APK 33.6 MB to 4.1 MB. Verified by installing the release build (signed locally with the debug key) on the API 37 emulator: start, Keystore identity, TLS 1.3 connection to the PC, clipboard from the PC. Debug builds are unchanged.
- **Rust release profile unchanged.** Measured: `lto = "fat"` with `codegen-units = 1` reduced `openlink.exe` from 18.75 MB to 17.29 MB (−7.8 %) and the installer from 4.76 MB to 4.64 MB, but the release build took 25 min instead of about 4 min. No runtime benefit was measured, so the change was reverted. `panic` stays `unwind`.
- **Unused frontend dependency `motion` removed** (it was never imported; the bundle did not change).
### D-29 v0.3 screen mirroring pipeline

**Status:** Accepted (2026-12-27)

- **Phone:** MediaProjection → one VirtualDisplay per consent → MediaCodec H.264 encoder with Surface input. Try hardware codecs first, with low-latency settings, a 2 s IDR interval and a requested frame rate cap. Rotate, resize or change quality by replacing the encoder and updating the display's Surface. The one-time 250 ms repeat helps drain the last encoder picture. Small transport keepalives cover static screens without encoding extra pictures.
- **Transport:** a dedicated `openlink-screen/1` mutual-TLS connection per stream (the scrcpy model of one socket per stream, ARCHITECTURE), binary 24-byte frame headers, single-use token. Control stays on `openlink/1`, so notifications, files, clipboard, media and ring keep working while video flows.
- **PC rendering:** WebCodecs `VideoDecoder` in the existing WebView2, fed through one outstanding raw binary Tauri read. Backpressure stays at the four-packet engine queue even if the renderer stalls. The canvas paints the newest `VideoFrame` once per animation frame with `drawImage`. The viewer reports the requested WebCodecs acceleration hint. Confirm actual decoder acceleration separately through platform diagnostics.
- **Rejected:** Media Foundation + Direct3D in Rust (unsafe COM, a second rendering surface, much more code for a solo project); MSE/fragmented MP4 (adds a muxer and a playback buffer, which costs latency); sending video over Tauri events (JSON serialization).
- **Congestion:** latency over completeness on both sides (specification §11.11.3). The PC does not skip pictures by measured delay: it reads at line speed, so skipping there would not reduce lateness, only lose pictures; congestion is answered by the phone's bounded queue and bitrate/resolution adaptation.

### D-30 Windows webcam delivery

Keep COM activation and sample production in a small x64 native DLL and decode the phone stream in a normal-user helper. The session-lifetime virtual camera uses current-user access. The Rust engine owns consent, transport and cancellation. Neither the decoder nor the virtual camera depends on WebView2. Preview-only use loads neither native component.

The source adapts Microsoft's MIT-licensed Windows camera sample. The native components use Microsoft's header-only Windows Implementation Libraries v1.0.250325.1 (MIT) for COM, handle ownership and HRESULT handling. The existing Windows SDK supplies C++/WinRT, Media Foundation and the H.264 decoder. See the native camera directory for the source revision, license and build instructions.

For v0.4, the normal Camera2 session remains preferred. A supported fixed 120 fps constrained session can supply a 60 fps target through MediaCodec surface input rate limiting, preserving the encoded reference chain. Both endpoints disable camera adjustments for all 60 fps sessions. Native delivery offers 720p at 30 or 60 fps and uses the latest fresh decoded frame at each output sample deadline.

### Shared folders on local document trees (development)

Use Android's native picker and the verified system external-storage documents
provider. The system grant alone is insufficient. A separate disabled-by-default
policy ties each tree to approved paired identities. Reuse pinned TLS, Gallery
framing and the existing file stream with separate lease tokens and a distinct
capability. There are no new runtime dependencies.

Document IDs can change, timestamps can be missing and a descriptor may be a pipe.
The first protocol uses forward-only streaming and restarts after interruption.
It has no authenticated resume checkpoint or conditional replace. Keep both uses
provider naming or Windows no-replace publication. A move requires a native move
within one tree. File copy stages and checks the destination before publishing.
There is no copy-and-delete fallback. Native outbound Windows shell drag would
require delayed data objects, stream lifetime management and cancellation after
the window closes. Download is the supported export action.
