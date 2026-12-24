# Spike S1 — Android Keystore identity and mutual TLS 1.3 with rustls

Status: emulator verified 2026-12-23. **Physical-device run pending** (Samsung Galaxy A26 not connected).

## Question

Can a non-exportable Android Keystore ECDSA P-256 key authenticate the phone to a rustls TLS 1.3 server, with SHA-256 SPKI pinning in both directions (specification §7)? Does each side really check `CertificateVerify` (possession), reject wrong, unknown, missing and multi-certificate identities, handle `close_notify`, and never fall back to plaintext? Which Keystore digest authorizations does Conscrypt need? Should pairing use a separate ALPN or pairing states on the normal ALPN (specification §8.5)?

## Experiment

| Part | Location |
|---|---|
| rustls verifiers, configs, enrollment window, pairing-ALPN acceptor | `spikes/s1-tls/src/lib.rs` |
| Rust tests (Rust clients, loopback) | `spikes/s1-tls/tests/tls.rs` (16), `tests/pairing_alpn.rs` (5) |
| Test server running the existing M1 `run_session` over TLS | `spikes/s1-tls/src/bin/s1-server.rs` |
| Keystore identity, pinned `X509ExtendedTrustManager`, key manager | `apps/android/app/src/debug/kotlin/.../spike/SpikeTls.kt` (debug builds only) |
| Instrumented test | `apps/android/app/src/androidTest/kotlin/.../spike/S1KeystoreTlsTest.kt` |
| Runner | `scripts/spike-s1.ps1` (starts the server, `adb reverse`, runs the test, writes `target/spikes/s1-*.log`) |

The server has four ports: **main** (trusted devices, one-shot enrollment window), **open** (window always open, used to probe key configurations), **impostor** (pinned certificate, `CertificateVerify` signed with another key), **intent** (separate pairing ALPN). No verifier accepts everything: each pins a fingerprint or a trust set, requires exactly one certificate, and delegates the signature check to the TLS library (`rustls::crypto::verify_tls13_signature`; Conscrypt/BoringSSL on the phone). Only `ecdsa_secp256r1_sha256` is offered for `CertificateVerify`.

## Results

### Rust (`cargo test -p spike-s1-tls`): 21 passed

Trusted client runs the unchanged M1 session over TLS (hello, ping/pong, goodbye; both close in < 1 s via `close_notify`). Rejected, with the alert the client sees:

| Case | Result |
|---|---|
| Unknown client certificate | `access_denied` |
| No client certificate | `certificate_required` |
| Trusted certificate, `CertificateVerify` by another key | `decrypt_error`; server error `BadSignature` |
| Two-certificate client chain | `certificate_unknown` (rustls maps `CertificateError::Other` to it) |
| Server with wrong fingerprint | client `ApplicationVerificationFailure`, sends `access_denied` |
| Server presenting the pinned certificate without its key | client `BadSignature` |
| TLS 1.2-only client | `protocol_version` |
| Client offering no ALPN | handshake **completes**; caught only by the explicit post-handshake check (§2.1 confirmed necessary) |
| Client offering another ALPN | `no_application_protocol` |
| Plaintext M1 frame | handshake error; no session starts |
| Resumption / 0-RTT | 3 connections with one client config: all `Full`, no early data |
| Revocation between verification and registration | caught by the re-check (`register`) |
| Close | server `close_notify` → client reads clean EOF; client TCP drop without `close_notify` → server `UnexpectedEof` |

### Android emulator (`scripts\spike-s1.ps1`, `Medium_Phone_API_37.0`, API 37): 3/3 tests passed

| Check | Result |
|---|---|
| Key | `PrivateKey.getEncoded()` = `null`; security level **software** (emulator; no TEE). StrongBox: `StrongBoxUnavailableException` |
| Certificate | Keystore self-signed, `CN=OpenLink`, `SHA256withECDSA`, 91-byte SPKI. Fingerprint computed on the phone equals the one rustls derived |
| Digest `SHA256` only | **fails**: Conscrypt signs with `NONEwithECDSA`; keystore2 `INCOMPATIBLE_DIGEST` |
| Digest `NONE` | works |
| Digest `SHA256` + `NONE` | works |
| Negotiated | TLS 1.3, `TLS_AES_128_GCM_SHA256`, ALPN `openlink/1` |
| Key exchange | rustls defaults: **secp384r1 with HelloRetryRequest** on every connection. Conscrypt offers `X25519, secp256r1, secp384r1` with a key share for X25519 only; rustls ranks secp384r1 above X25519 regardless of provider order. Without secp384r1 (`S1_KX_NO_P384`): X25519, `Full`, no retry |
| Enrollment, then trusted session | M1 `ClientSession` over Conscrypt `SSLSocket`: established, 3 pings, `close()` → `LocalShutdown`; server `PeerGoodbye(shutdown)` |
| Unknown key after the window closed | `TLSV1_ALERT_ACCESS_DENIED` on the first read |
| Wrong pinned PC fingerprint | `SSLHandshakeException: fingerprint mismatch` (pinned trust manager) |
| No client certificate | `TLSV1_ALERT_CERTIFICATE_REQUIRED` |
| Trusted certificate signed by another Keystore key | `TLSV1_ALERT_DECRYPT_ERROR`; server `BadSignature` |
| Two-certificate chain | `SSLV3_ALERT_CERTIFICATE_UNKNOWN` |
| Impostor PC (pin matched, wrong key) | Conscrypt `BAD_SIGNATURE`: the phone checks possession after the pin matched |
| TLS 1.2-only phone | `TLSV1_ALERT_PROTOCOL_VERSION` |
| Pairing ALPN `openlink-pair/1`, window open | accepted as pairing-only; the same unknown key on `openlink/1` gets `access_denied` |
| `SSLSocket.close()` | sends `close_notify` (server: `PeerClosed`) |
| `SSLSocket.shutdownOutput()` then `close()` | returns normally but sends a **TCP FIN without `close_notify`**; `close()` cannot send it afterwards (server: `Io(UnexpectedEof)`) |
| `close()` after receiving the PC's `close_notify` | TCP closed without the phone's own `close_notify` |

## Conclusions and selected approach

1. **Design works as specified.** Keystore keys authenticate through the standard `X509KeyManager` path; no custom crypto, no trust-all manager, no disabled verification on either side.
2. **Keystore key spec: digests `SHA256` and `NONE`**, purpose `SIGN`, `secp256r1`. `NONE` is required by Conscrypt's signing path. The key remains non-exportable and usable only for signing; `NONE` lets the holder of the app UID sign arbitrary 32-byte digests, which it can already do with `SHA256` for arbitrary data, so it does not widen access.
3. **Phone close:** never call `shutdownOutput()` on an `SSLSocket`. After `goodbye`, wait (within the 2 s grace) for the PC's `close_notify`/EOF, then `close()`, which sends `close_notify` when the PC has not closed first. M2.2 changes `ClientSession` accordingly (`:core` stays Android-free: decide by `socket is SSLSocket`).
4. **PC close:** after the PC sent `goodbye`, a phone FIN without `close_notify` (`UnexpectedEof`) is a normal end, not an error; before `goodbye` it is a truncation and stays `Io`.
5. **Key exchange:** keep rustls defaults. The HelloRetryRequest costs one extra round trip on the LAN; removing secp384r1 would be a custom provider for a millisecond-scale gain. Revisit only if handshake time matters in measurements.
6. **Pairing: separate ALPN `openlink-pair/1` (recommended).** Implemented with `rustls::server::Acceptor` / `LazyConfigAcceptor`: the ClientHello's ALPN picks the verifier before any certificate is read.

| Aspect | Pairing states on `openlink/1` (current §8.5) | Separate ALPN `openlink-pair/1` |
|---|---|---|
| Intent | Inferred from the fingerprint and window state | Stated by the phone in the handshake |
| Unknown key on `openlink/1` while the window is open | Admitted as pairing-only | `access_denied` (tested) |
| Re-pairing a device the PC still trusts | Special rule: `pair_request` allowed on a trusted connection | Ordinary pairing connection (tested) |
| Trusted connections | May carry `pair_*` while the window is open | Never carry `pair_*` |
| Cost | One verifier | Two server configs, lazy acceptor (≈60 lines in the spike) |
| Observability | — | The ALPN value is sent in clear in the ClientHello, so a LAN observer learns that a device is pairing. It already learns this from the timing of a new connection; no secret or identity is revealed |

The separate ALPN removes the re-pairing exception and the only path where a trusted connection could carry pairing messages. Proposed specification changes are listed in `docs/DEVELOPMENT_STATUS.md` (M2.1 summary).

## Limitations

- Emulator only: software Keystore, no TEE or StrongBox, Conscrypt of the API 37 image. The physical run (`scripts\spike-s1.ps1` with the phone connected over USB) must confirm TEE/StrongBox levels and the digest result on Samsung's Keystore implementation.
- `adb reverse` carries the TCP connection; TLS is end to end, but no Wi-Fi path was involved (S3 covers it).
- Server identity is regenerated per run; persistence in Credential Manager is M2.2 work.
