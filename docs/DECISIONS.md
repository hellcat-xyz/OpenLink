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
**Status:** Proposed (confirm in M4 spec)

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