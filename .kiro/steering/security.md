---
inclusion: always
---

# OpenLink — Security Rules

Binding rules for all code in this repository. The analysis behind them is in `docs/THREAT_MODEL.md`; the protocol rules are in `protocol/specification.md` §2, §7–§9.

## Cryptography and TLS

- Use only TLS 1.3 through rustls (Rust) or the platform `SSLSocket` (Android). No custom cryptographic algorithms or constructions beyond those in the specification (HMAC-SHA256 proof, SHA-256 SAS).
- Never disable or short-circuit certificate verification. Custom verifiers pin SPKI fingerprints and still verify handshake signatures via the TLS library. No "trust all" managers, not even in tests; tests use generated identities.
- Compare secrets and fingerprints in constant time (`subtle` / `MessageDigest.isEqual`).
- Random values come from the OS CSPRNG (`rand::rngs::OsRng` or the crypto provider; `SecureRandom` on Android).
- Plaintext transport exists only in M1, only on loopback, and carries no user data.

## Secrets and identity

- Private keys: Windows Credential Manager (PC), non-exportable Android Keystore (phone). Never in files, settings, logs, IPC payloads or the frontend.
- The pairing secret lives only in memory and in the QR code, and is discarded when the window closes.
- Device identity is the TLS-authenticated key fingerprint, never a claimed field.

## Input handling

- Check frame length before allocation; enforce the 1 MiB maximum and every field limit in the specification.
- Decode in two phases; reject malformed envelopes, answer unknown types with `unsupported_message`, ignore unknown fields.
- Parsers must not panic or throw unhandled exceptions on any input.
- Bound every queue, buffer, collection received from the network, and number of concurrent connections. Every network wait has a timeout.
- File names from peers are untrusted: sanitize to one path component and write only inside the user-chosen folder (THREAT_MODEL T11).
- Peer-provided text is rendered as text. No `dangerouslySetInnerHTML`, no HTML in Android `Text`.

## Permissions and data

- Every sensitive capability needs explicit user authorization, per device, and can be revoked.
- Request Android permissions in context with an explanation; handle denial and later revocation.
- Never mirror OTP contents; never suggest ADB or Shizuku workarounds in the standard path.
- No telemetry, analytics, crash upload or third-party network requests.

## Logging

Never log: keys, pairing secrets, proofs, notification contents, clipboard contents, file contents. Log file names and device names only at debug level. Fingerprints may be logged in shortened form.

## Desktop specifics

- Tauri capabilities grant only the commands the UI uses; no shell plugin; strict CSP with bundled assets only.
- Never modify Windows Firewall rules or settings from the app. Detect the Public network profile and explain it.

## Process

- Changes touching transport, verification, pairing, trust storage or file writes need tests for the failure cases (wrong fingerprint, bad proof, oversize input, timeout).
- If a requirement cannot be met securely, stop and record it as an open question instead of weakening it.
