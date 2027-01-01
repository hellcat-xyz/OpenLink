# OpenLink Protocol, version 1

Status: **draft**. Sections marked *M1* are normative for Milestone 1. Sections marked *M2* are normative once Milestone 2 starts and may still change during its spikes. Sections marked *M4* are outlines; their message schemas are specified in the Milestone 4 spec.

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119.

## 1. Terminology

| Term | Meaning |
|---|---|
| PC | The Windows desktop application. Always the TCP/TLS **server**. |
| Phone | The Android application. Always the TCP/TLS **client**. |
| Identity key | A device's long-term ECDSA P-256 key pair. |
| Fingerprint | SHA-256 of the DER-encoded `SubjectPublicKeyInfo` of a device's identity key (32 bytes). |
| Device ID | The fingerprint encoded as base64url without padding (43 characters). It is the only device identifier in the protocol. |
| Session | A connection that has completed the hello exchange. |
| Frame | One length-prefixed unit on the wire. |

## 2. Transport

### 2.1 Production transport (*M2*)

- TCP. The PC listens; the phone connects. There is no connection in the other direction.
- TLS 1.3 only. Implementations MUST NOT negotiate TLS 1.2 or lower and MUST NOT fall back to plaintext.
- Mutual authentication: both sides present a certificate. Section 7 defines verification.
- ALPN: a client offers exactly one of `openlink/1` (control), `openlink-pair/1` (§8.5), `openlink-file/1` (§11.7.3), `openlink-screen/1` (§11.11), or `openlink-gallery/1` (§11.12). The PC selects its certificate verifier from the ClientHello before verifying certificates. Pairing admits clients only while its window is open. All other ALPNs require a trusted fingerprint. A data connection also requires a current, feature-specific grant and token.
- Implementations MUST check the negotiated ALPN value after the handshake and close the connection if it is not the one offered (rustls completes a handshake when the client offers no ALPN at all).
- `CertificateVerify` uses only `ecdsa_secp256r1_sha256`. Android Keystore identity keys MUST allow digests `SHA-256` and `NONE`: Conscrypt signs with `NONEwithECDSA`, and a `SHA-256`-only key fails client authentication (spike S1, emulator and Samsung Galaxy A26).
- 0-RTT early data MUST be disabled. The PC MUST NOT issue session tickets and MUST NOT store sessions (rustls: `send_tls13_tickets = 0`, `NoServerSessionStorage`), so every connection performs full certificate authentication. The phone cannot reliably disable client-side resumption on Android, and does not need to, because the server refuses it.
- Cipher suites and key-exchange groups are the TLS library defaults for TLS 1.3. Hybrid post-quantum key exchange is used when both sides support it.

### 2.2 Development transport (*M1 only*)

- Plain TCP, used only until TLS lands in M2, then removed.
- A plaintext listener MUST bind only to a loopback address (`127.0.0.0/8` or `::1`) and MUST refuse any other address. A plaintext client MUST refuse to connect to a non-loopback address.
- Android testing reaches the host through `adb reverse`, which keeps traffic on loopback.
- No real user data (notifications, files, clipboard, contacts) is ever carried over this transport. M1 defines no such messages.

## 3. Framing (*M1*)

```
+----------------------+--------------------------------+
| length: u32, big-end | payload: `length` bytes        |
+----------------------+--------------------------------+
```

- `length` MUST be in `1..=1_048_576` (1 MiB). The **first** frame on a connection MUST NOT exceed 65,536 bytes (64 KiB). Before the hello exchange only `hello` or `goodbye` is valid, so this limit bounds the memory an unauthenticated or not-yet-identified peer can make the receiver reserve.
- Deadlines (hello timeout, idle timeout) are reset only when a **complete** frame has been received. Partial frames do not count as activity, so a peer that sends a frame one byte at a time cannot keep a connection open past its deadline.
- A receiver MUST check `length` before allocating or reading the payload. A length of 0 is `malformed_frame`; a length above the maximum is `frame_too_large`. Both are fatal (section 6.2).
- The payload is one JSON object (RFC 8259) encoded as strict UTF-8 without a byte-order mark. Receivers MUST reject, as `malformed_frame`:
  - invalid UTF-8 (decoders MUST NOT substitute replacement characters);
  - string escapes that produce unpaired surrogates (for example `"\ud800"`), anywhere in the payload, including ignored fields;
  - tokens that are not RFC 8259 literals or numbers (`NaN`, `Infinity`, `01`, `1.`, `+1`, unquoted text), and numbers outside the IEEE 754 double range (`1e400`). Underflow to zero (`1e-400`) is allowed;
  - nesting deeper than 32 levels of objects and arrays, counted before full parsing so that deep input cannot exhaust the stack;
  - a top-level value that is not an object.
- Duplicate keys: senders MUST NOT emit them. Receivers do not reject them, but every occurrence MUST be valid under the rules above, including occurrences that a later one overrides. `{"x":NaN,"x":1}` is `malformed_frame`. Only after that check does the last occurrence win, in the generic JSON tree from which typed values are decoded. A well-formed earlier value of the wrong type does not matter: `{"id":"x","id":1}` has `id` 1. Implementations whose parser keeps only the last occurrence MUST validate the raw payload before parsing (the Kotlin implementation scans tokens; serde_json validates every occurrence while parsing).
- Frames are written atomically from the protocol's point of view: a sender never interleaves bytes of two frames.

## 4. Message envelope (*M1*)

```json
{ "type": "ping", "id": 7, "reply_to": 3, "body": { } }
```

| Field | Type | Required | Rules |
|---|---|---|---|
| `type` | string | yes | Matches `^[a-z][a-z0-9_]{0,63}$`. |
| `id` | integer | yes | `1..=4294967295`. Assigned by the sender, unique per connection and direction. Senders count up from 1. Receivers use it only for correlation and do not validate ordering. |
| `reply_to` | integer | no | The `id` of the message being answered. Present only on replies. |
| `body` | object | no | Message-specific fields. Absent is equivalent to `{}`. |

Envelope violations (missing or ill-typed `type` or `id`, `type` not matching the pattern, `id` or `reply_to` out of range) are fatal `malformed_message`. Integers MUST be JSON integers: `1.0`, `1e0` and quoted numbers are invalid. For a known type, a `body` that is `null` or not an object is a non-fatal `malformed_message`. For an unknown type the body is not inspected.

Rules:

- Unknown top-level fields and unknown body fields MUST be ignored. This is the basis of forward compatibility.
- Field names are `snake_case`. Enumerated string values are `snake_case`.
- Binary values are base64url without padding (RFC 4648 §5).
- Timestamps are integers: milliseconds since the Unix epoch, UTC.
- String limits are in UTF-8 bytes and are enforced by the receiver. A violation is `malformed_message`.

## 5. Connection lifecycle (*M1*)

```
TCP connect ─► (M2: TLS handshake) ─► hello exchange ─► session ─► goodbye ─► close
```

1. Immediately after the transport is established, **both** sides send `hello` without waiting for the peer.
2. Each side waits up to 10 s for the peer's `hello`. On expiry it sends `goodbye` (`protocol_error`) and closes.
3. Before the peer's `hello`: a received `goodbye` closes the connection; any other message, including an unknown type, is fatal `invalid_state`.
4. `hello` is validated in this order: first `body.protocol` alone; if it is missing, not an integer, or differs from the local major version, the side sends `error` (`unsupported_version`), then `goodbye` (`unsupported_version`), and closes. This lets a future version change the rest of `hello`. Then the remaining fields; any violation is **fatal** `malformed_message`, because a session cannot start without a valid `hello`.
5. After both hellos are exchanged the connection is a session. A second `hello` is fatal `invalid_state`. Feature messages are allowed only for capabilities the **receiver** listed in its hello.
6. Either side ends a session by sending `goodbye`, then closing its write half. Over TLS the PC sends `close_notify` and shuts down its write side; the phone does not half-close (Conscrypt's `shutdownOutput()` sends no `close_notify`), it waits for the PC's `close_notify` and then closes, which sends its own. Each side waits up to 2 s for the peer to close, then closes the socket. Every write made while closing, including `error` and `goodbye`, shares this 2 s limit instead of the normal write timeout. A TCP close without `close_notify` after `goodbye` is a normal end; before `goodbye` it is a possible truncation: anything in flight (for example a partly received message or transfer) MUST NOT be treated as complete.
7. If a PC receives a new session from a device that already has one, the PC keeps the new session and closes the old one with `goodbye` (`replaced`). This makes reconnection after a silent network drop immediate. (*M2*; in M1 there is no device identity.)

### 5.1 Liveness

The protocol rule is symmetric: either side MAY send `ping`, and the receiver MUST answer every `ping` with `pong`.

The initial policy, which is provisional until M2 spike S3 measures it on real phones in Doze:

- The phone sends `ping` every 30 s while a session is open, regardless of other traffic. The PC does not send `ping`.
- Either side closes the session with `goodbye` (`idle_timeout`) if it has received no frame for 90 s.

A sleeping phone may stop its timers, in which case the PC would drop it every 90 s. If S3 shows this, the policy changes (for example, the PC pings and the phone only answers) without a protocol version change. Any change is recorded here and in `docs/DECISIONS.md`.

## 6. Messages and errors (*M1*)

### 6.1 Messages

#### `hello`

Sent once by each side as the first message.

| Body field | Type | Required | Rules |
|---|---|---|---|
| `protocol` | integer | yes | Major protocol version. `1` for this document. |
| `app_version` | string | yes | Sender's application version, 1–32 bytes. |
| `device_name` | string | yes | User-visible name, 1–63 bytes (the DNS-SD instance-name limit, used everywhere a device name appears). |
| `device_kind` | string | yes | 1–32 bytes. `desktop`, `phone` or `tablet`. Unknown values decode as `unknown`. |
| `platform` | string | yes | 1–32 bytes. `windows` or `android`; unknown values are kept as received, for display. |
| `capabilities` | array of strings | yes | 0–64 entries, each 1–64 bytes, no duplicates. Empty in M1. |

```json
{"type":"hello","id":1,"body":{"protocol":1,"app_version":"0.1.0","device_name":"Workstation","device_kind":"desktop","platform":"windows","capabilities":[]}}
```

The device ID is deliberately **not** part of `hello`. In M2 it is derived only from the certificate authenticated by TLS, so a peer cannot claim an identity it does not hold.

#### `ping` / `pong`

`ping` has an empty body. `pong` has an empty body and `reply_to` set to the `ping` id.

```json
{"type":"ping","id":5}
{"type":"pong","id":9,"reply_to":5}
```

#### `error`

Reports a non-fatal problem with a received message, or precedes `goodbye` for fatal ones.

| Body field | Type | Required | Rules |
|---|---|---|---|
| `code` | string | yes | One of section 6.2. Unknown codes are treated as `internal`. |
| `message` | string | no | Diagnostic text for logs, 0–512 bytes. Never shown to users verbatim. |

`reply_to` is set when the error refers to a specific message whose `id` could be read. Receivers read `id` before every other envelope field, so an envelope error carries `reply_to` whenever `id` itself is valid.

#### `goodbye`

| Body field | Type | Required | Rules |
|---|---|---|---|
| `reason` | string | yes | `shutdown`, `idle_timeout`, `protocol_error`, `unsupported_version`, `replaced`, `unpaired`, `disconnected`. Unknown values are treated as `shutdown`. |

`disconnected` means the user on the sending side ended this device's connection on purpose. A phone that receives it does not reconnect automatically to that PC until its own user asks; a PC that receives it shows the phone as disconnected by its user. `shutdown` (for example the PC app quitting) never stops automatic reconnection.

### 6.2 Error codes and handling

| Code | Meaning | Fatal |
|---|---|---|
| `malformed_frame` | Frame length is 0, payload is not UTF-8 JSON, or is not an object. | yes |
| `frame_too_large` | Frame length above the maximum. | yes |
| `malformed_message` | Envelope or body violates this specification. | envelope: yes; body: no |
| `unsupported_message` | Unknown `type`. | no |
| `unsupported_version` | `protocol` mismatch in `hello`. | yes |
| `invalid_state` | Message not allowed in the current connection state. | yes |
| `not_permitted` | Peer lacks the per-device permission for this request (*M4*). | no |
| `pairing_failed` | Pairing proof invalid or pairing window closed (*M2*). | yes |
| `busy` | Another pairing attempt is in progress (*M2*). | yes |
| `internal` | Receiver failed for its own reasons. | no |

For a **fatal** condition, including every framing error, the detecting side stops reading, sends `error`, then `goodbye` with reason `protocol_error` (or `unsupported_version`), then closes, all within the 2 s close limit. Its own write direction is still frame-aligned even when the input is not. The one exception is a truncated stream (the peer closed in the middle of a frame): there is nobody to tell, so the side just closes.

For a **non-fatal** condition the receiver replies with `error` and continues.

### 6.3 Timeouts and limits

| Item | Value |
|---|---|
| TCP connect, per address (phone) | 5 s |
| TLS handshake (*M2*) | 10 s; a socket read timeout used for it is cleared once the handshake completes |
| Peer `hello` after transport established | 10 s |
| Single frame write | 10 s; on expiry the connection is closed (closing the socket is how a blocked write is interrupted) |
| Ping interval (phone, provisional, §5.1) | 30 s |
| Receive idle timeout (both) | 90 s |
| Graceful close wait | 2 s |
| Maximum frame payload | 1 MiB; 64 KiB for the first frame of a connection |
| Concurrent connections that have not completed `hello` (PC) | 8; further connections are closed immediately |
| Concurrent connections in total (PC) | 16, including those not yet established; further connections are closed immediately |
| Concurrent pairing-only connections (PC, *M2*) | 4, counted separately; further pairing-only connections are closed |
| Concurrent file data connections (PC, *M4*) | 8, counted separately (§11.7.3) |
| JSON nesting depth | 32 |
| Outbound queue per connection | 32 messages; when full, the producer waits (back-pressure) |

## 7. Identity and certificate verification (*M2*)

- Each device has one identity key: ECDSA P-256. The PC stores the private key in Windows Credential Manager; the phone generates it inside Android Keystore as non-exportable.
- Each device presents a self-signed X.509 v3 certificate for its identity key, signed with ECDSA P-256 SHA-256. The PC may regenerate its certificate at any start; only the key is persistent.
- A verifier MUST:
  1. require exactly one certificate in the peer's chain;
  2. compute the fingerprint from the certificate's `SubjectPublicKeyInfo`;
  3. compare it in constant time with the expected fingerprint (section 7.1);
  4. verify the TLS 1.3 `CertificateVerify` signature with the certificate's key, through the TLS library's standard signature verification.
- Tests MUST show that possession is checked, not just the fingerprint. A peer that presents a trusted certificate but signs `CertificateVerify` with a different key MUST be rejected, and so MUST a peer whose chain has two certificates.
- The certificate contains no device name or other metadata: subject and issuer are the fixed string `CN=OpenLink`.
- A verifier MUST ignore certificate names, validity dates, key usage and other extensions. Trust comes from pairing, not from a certificate authority. Validity is ignored so that clock errors and certificate regeneration do not break trusted connections. Revocation is done by unpairing (section 9).
- Expected fingerprint:
  - Phone verifying the PC: the PC fingerprint from the QR code (pairing) or from the trust store (reconnection). The phone MUST NOT connect to a PC without an expected fingerprint.
  - PC verifying the phone: any fingerprint in the trust store; or, only while a pairing window is open, any fingerprint, with the connection restricted to pairing messages.

### 7.1 Trust store contents

Each side stores, per trusted peer: fingerprint, display name, device kind, platform, pairing time, last-seen time, and per-device permissions (*M4*). The phone also stores the PC's last known addresses. The trust store contains no secrets but is integrity-relevant; it is stored in the application's private data directory. Writes, failures and crash recovery follow §9.1–§9.3.

## 8. Pairing (*M2*)

Pairing creates mutual trust between one PC and one phone. It uses the QR code as an out-of-band authenticated channel from the PC to the phone, and a confirmation on the PC to bind the phone the user is holding.

### 8.1 Pairing window and QR payload

When the user opens "Pair a device" on the PC, the PC generates a 16-byte random pairing secret `S` from the OS CSPRNG and shows a QR code containing:

```
openlink:pair?v=1&fp=<PC fingerprint, base64url>&s=<S, base64url>&a=<address list>&n=<PC name>
```

- `a`: comma-separated `host:port` entries (IPv4 dotted, or IPv6 in brackets) for each usable LAN interface, at most 8. Link-local IPv6 addresses are excluded.
- `n`: percent-encoded display name, at most 63 bytes before encoding.
- The phone MUST reject a payload with an unknown `v`, a fingerprint that is not 32 bytes, or a secret that is not 16 bytes.

The window closes, and `S` is destroyed, when the user closes it, after 5 minutes, or after a successful pairing. After the user rejects a request, the PC generates a new `S` and a new QR code.

A failed proof closes only that connection (`pairing_failed`). Failures do not close the window: guessing a 128-bit secret is infeasible, so a failure limit would add no protection and would let any LAN device cancel the user's pairing. The PC shows a notice in the pairing window after a failed attempt.

The phone scans the code only from inside the OpenLink app. The app does not register a deep link for the `openlink:` scheme, so another app cannot receive the secret.

### 8.2 Exchange

```
Phone                                              PC (window open)
  │── TLS (pins fp from QR; presents phone cert) ──►│  accepts unknown client cert,
  │◄────────────── hello / hello ──────────────────►│  connection = pairing-only
  │── pair_request { proof } ─────────────────────►│  verify proof (constant time)
  │◄───────────── pair_challenge { nonce } ─────────│  both compute SAS, PC shows
  │  phone shows SAS                                │  name + SAS + Accept/Reject
  │◄────────── pair_accepted | pair_rejected ───────│  
  │  stores PC as trusted                           │  stores phone as trusted
  └──────────── both close the connection ──────────┘
Phone then reconnects as a trusted device.
```

- `proof = HMAC-SHA256(key = S, data = "openlink-pair-v1" || fp_pc || fp_phone)`, where `fp_*` are the raw 32-byte fingerprints and the label is ASCII without terminator. `fp_phone` is the fingerprint of the certificate the phone presented in this TLS handshake, so the proof cannot be moved to another identity.
- `nonce`: 16 random bytes generated by the PC **after** it verified the proof. Because the phone's key is fixed by the TLS handshake before the nonce exists, an attacker cannot search for a key that produces a chosen code.
- `SAS = (first 4 bytes of SHA-256("openlink-sas-v1" || fp_pc || fp_phone || nonce) as u32 big-endian) mod 1_000_000`, shown as six digits with leading zeros, formatted `123 456`.
- The SAS lets the user confirm that the request on the PC comes from the phone in their hand. It is not the authentication secret; `S` and the fingerprint pin are.
- A connection takes the single pairing slot only once its proof has been verified, so a device without the secret can never hold it. A valid proof arriving while the slot is taken receives `busy`; the phone retries after 2 s and meanwhile tells the user: "Another device is pairing with this PC. If your PC shows a code that does not match, reject it." Rejecting rotates `S`.
- Deadlines are defined in §8.4 and allowed messages in §8.5.
- On a pairing-only connection the PC does **not** send its `hello` until the proof has verified, so a device without the secret learns nothing about the PC beyond its certificate. The phone sends `hello` and `pair_request` without waiting for the PC's `hello`. The PC sends `pair_challenge` right after its `hello`.

### 8.3 Failure handling

| Situation | Behavior |
|---|---|
| Connection drops before the user decides | The PC discards the attempt, frees the slot and keeps the window open with the same `S`. The phone may retry. |
| Window expired or closed while the phone connects | The PC is no longer accepting unknown certificates, so the TLS handshake fails with `access_denied`. The phone shows "Pairing code expired. Show a new code on the PC." |
| Second phone with a valid proof | `busy` (§8.2). |
| User rejects | `pair_rejected` (`user_rejected`); `S` rotates; the old QR code stops working. |
| PC fails to write its trust store | The PC sends `pair_rejected` (`internal`) and stores nothing. |
| Connection drops after the PC stored the phone, before the phone stored the PC | The PC trusts a phone that does not trust it. The phone pairs again. A pairing request from an already-trusted fingerprint updates the existing entry instead of creating a duplicate. The PC marks devices that have never completed a trusted session as "Not yet connected" in its device list. |
| Phone fails to write its trust store | The phone closes the connection and shows the error. The PC entry stays "Not yet connected" until the user removes it or the phone pairs again. |

The PC writes its trust store **before** sending `pair_accepted`, so a phone never trusts a PC that has not stored it.

| Message | Direction | Body |
|---|---|---|
| `pair_request` | phone → PC | `proof`: base64url, 32 bytes |
| `pair_challenge` | PC → phone | `nonce`: base64url, 16 bytes |
| `pair_accepted` | PC → phone | empty |
| `pair_rejected` | PC → phone | `reason`: `user_rejected`, `timeout`, `window_closed`, `internal` |

### 8.4 Pairing deadlines

All deadlines are measured from the receiver's own clock, and, as in §3, only complete frames count as arrival.

| Deadline | Starts | Covers | On expiry |
|---|---|---|---|
| Pairing request, PC: 10 s | When the PC's TLS handshake completes (the TLS accept returns) | Arrival of the phone's `hello` **and** `pair_request`. It replaces the ordinary hello timeout of §5 step 2 | Close without sending anything (the PC has not sent `hello`) |
| PC hello, phone: 10 s | When the phone's TLS handshake completes | Arrival of the PC's `hello` and `pair_challenge`, or of `error` + `goodbye` | Close; retry with backoff |
| User decision, PC: 120 s | When the PC has written `pair_challenge` | The user's Accept or Reject | `pair_rejected` (`timeout`), then close |
| Decision, phone: 130 s | When the phone receives `pair_challenge` | `pair_accepted` or `pair_rejected` (10 s margin over the PC limit) | Close; show "No answer from the PC" |
| Pairing window: 5 min | When the window opens | Nothing new is accepted after expiry | Handshakes from unknown certificates fail (§8.3). A connection awaiting a decision receives `pair_rejected` (`window_closed`) |

`ping`, `pong` and the 90 s idle timeout of §5.1 do not apply to pairing-only connections; the deadlines above bound every wait. All writes keep the 10 s write timeout and the 2 s close limit.

### 8.5 Pairing connection states

The kind of a connection is decided once, when the PC's certificate verifier runs, and never changes: a fingerprint in the trust set gives a **trusted** connection, an unknown fingerprint while the window is open gives a **pairing-only** connection, and anything else fails the handshake with `access_denied`. A pairing-only connection never becomes a session. After `pair_accepted` both sides close, and the phone reconnects; only that new connection, verified against the trust set, can carry feature messages.

This is the one exception to the ordinary hello exchange (§5 steps 1–3): the PC does not send `hello` first, and before the PC's `hello` the phone accepts `error` (`pairing_failed` or `busy`) followed by `goodbye`, instead of treating them as `invalid_state`.

PC side of a pairing-only connection:

| State | Accepted from the phone | Transition |
|---|---|---|
| `awaiting_hello` | `hello`, `goodbye` | Valid `hello` → `awaiting_request`. Invalid `hello`: §5 step 4 without sending `hello` |
| `awaiting_request` | `pair_request`, `goodbye` | Proof invalid → `error` (`pairing_failed`) + `goodbye`. Proof valid, slot taken → `error` (`busy`) + `goodbye`. Proof valid, slot free → take slot, send `hello` and `pair_challenge` → `awaiting_decision` |
| `awaiting_decision` | `error`, `goodbye` | Accept → write trust store (§9.1) → `pair_accepted`. Reject, timeout, window closed or failed write → `pair_rejected`. Then `closing`, slot freed |
| `closing` | nothing | `goodbye`, close (§5 step 6) |

Phone side: `sent_request` (after sending `hello` and `pair_request`; accepts the PC's `hello`, then `pair_challenge`, or `error` + `goodbye`) → `awaiting_decision` (shows the SAS; accepts `pair_accepted`, `pair_rejected`, `error`, `goodbye`) → `closing`. On `pair_accepted` the phone writes its trust store before closing.

Any other message, in either direction and in any state, is fatal `invalid_state`, including every feature message. Capabilities in a pairing-only `hello` are ignored, and the PC grants a newly paired device no permissions (*M4*: every per-device permission starts disabled).

Pairing always uses ALPN `openlink-pair/1` (decided after spike S1, D-23). The kind of a connection is fixed by the ALPN the PC selected: `openlink-pair/1` connections are pairing-only, also for a fingerprint that is already trusted (re-pairing after an interrupted pairing, §8.3), and `openlink/1` connections never carry `pair_*` messages: any `pair_*` message there is fatal `invalid_state`. A pairing phone sends an empty `capabilities` list.

Every decision the user makes refers to one request: the PC identifies the request awaiting a decision, and a decision for any other request (replaced, expired, timed out or cancelled) is refused. Once the user accepted and the PC is writing its trust store, closing or expiring the window no longer cancels that request; it completes with `pair_accepted`, or with `pair_rejected` (`internal`) if the write fails.

## 9. Unpairing (*M2*)

- `unpair` (empty body) may be sent by either side in a trusted session. The receiver removes the sender from its trust store and closes the session with `goodbye` (`unpaired`); the sender waits for that close (or closes with `goodbye` `unpaired` itself after the 2 s grace). `unpair` is a control message: an implementation MUST NOT route it through a queue that can drop or reorder it behind the session's close, and the removal MUST be effective before the receiver processes any later frame of that session.
- Revocation takes effect immediately. When a side removes a device locally, it first removes it from the in-memory trust set that the certificate verifier consults, then closes every active session with that device (`goodbye` `unpaired`), then persists the change. There is no window in which a revoked device can open a new session or keep an existing one.
- If the devices are not connected, each side removes trust locally.
- A PC that does not trust the phone's certificate aborts the handshake with the TLS alert `access_denied`. In TLS 1.3 the client may already consider its handshake complete, so the phone sees this alert on its first read, before the PC's `hello`. The alert is sent after the phone has verified the PC's pinned certificate, so it comes from the real PC. The phone treats `access_denied` before `hello` as "this PC no longer trusts this phone". After 3 consecutive such results it stops reconnecting to that PC and offers re-pairing or removal. Other failures (timeouts, resets) are retried with backoff.

### 9.1 Trust-store persistence

- One owner per side (the engine on the PC, one repository on the phone) serializes every trust change. The in-memory trust set is authoritative for the certificate verifier; the file is its durable copy.
- Every write replaces the whole store atomically: write a temporary file in the same directory, flush it to disk, then rename it over the old file (Windows `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`; Android `AtomicFile`). A crash leaves either the old or the new store, never a partial one. The store carries a format version.
- Trust mutations are totally ordered by a version taken inside the owner's critical section. A write records the version it persisted and clears only state belonging to that version or older. An addition whose device is removed while its write is in flight is dropped and the store is rewritten without it.
- A store that cannot be read or parsed is not overwritten silently. The app moves it aside, starts with an empty trust set and tells the user that paired devices must be paired again.
- **Adding trust** (pairing) is persisted before it takes effect: the PC writes before sending `pair_accepted`, the phone before closing. A failed write adds nothing (§8.3).
- **Removing trust** takes effect before it is persisted (§9 order). If the write fails, the device stays removed from the in-memory set and its sessions stay closed, so it cannot connect while the app runs. The app shows that the removal was not saved, retries on every later trust change and on exit, and never reports the removal as done until a write succeeded. A restart with the removal still unsaved restores the device's trust; the warning says so.

### 9.2 Races between verification, sessions and revocation

- The trust set and the registry of active connections (keyed by fingerprint) change only under one lock or inside one owner task.
- A connection is registered right after its TLS handshake, before any message is processed. Registration re-checks the fingerprint against the trust set in the same critical section. If the device was revoked between certificate verification and registration, the connection is closed with `goodbye` (`unpaired`) without processing anything.
- Revocation removes the fingerprint and collects that device's registered connections in one critical section, then closes them. Either the revocation sees the connection or the registration sees the revocation; no ordering leaves a revoked device connected.
- Messages from a connection are handled only while it is registered. Work already in progress for a connection when it is closed (for example a file write in *M4*) is cancelled, and its results are discarded.
- Session replacement (§5 step 7) uses the same registry, so a replaced and a revoked session are closed by the same path.
- The PC refuses TLS resumption (§2.1), so every connection runs the verifier against the current trust set.

### 9.3 Crash recovery

| Crash point | State after restart | Recovery |
|---|---|---|
| PC, pairing window open | `S` existed only in memory: no window | The phone's next attempt fails with `access_denied`; the user opens a new window |
| PC, after writing trust, before `pair_accepted` was received | PC trusts the phone, the phone does not trust the PC | "Not yet connected" entry; the phone pairs again (§8.3, §8.5) |
| Phone, after `pair_accepted`, before its write | Same as the previous row | Same |
| Either side, revocation removed in memory, not yet persisted | The device is trusted again on that side | The other side, if it received `unpair`, has removed it; the restored side gets `access_denied` (phone, §9) or sees a phone that no longer connects (PC). The user removes the stale entry |
| Either side, during a trust-store write | Old or new store (atomic rename) | None needed |

## 10. Discovery (*M2*)

- The PC listens on TCP port 4716 by default (unassigned in the IANA registry, checked 2026-12-23). If that port is busy it uses an OS-assigned port. The port is part of the QR address list and the mDNS record.
- The PC advertises a DNS-SD service over mDNS: type `_openlink._tcp.local.`, instance and host name `openlink-<first 8 characters of the PC device ID, lower case>` (`.local.`), the listening port, and TXT records `v=1` and `id=<PC device ID>`. PTR, SRV, TXT and address records use a TTL of 120 s so that a PC that crashed disappears quickly. It advertises only on interfaces that are up, not loopback, not virtual or tunnel adapters (Hyper-V, WSL, VMware, VirtualBox, Docker, VPNs), and that have a private IPv4 address (spike S2). No human-readable name, user name or app version is advertised; the phone shows the PC's name from its trust store. The `id` is a stable identifier visible to every device on the LAN, which can recognize the PC across networks (THREAT_MODEL T15).
- The phone does not advertise.
- Discovery data is unauthenticated. The phone uses it only to find addresses for PCs already in its trust store (matching `id`), then verifies the PC by its pinned fingerprint during TLS. A spoofed announcement can cause a failed connection attempt and nothing else.
- When mDNS is unavailable (multicast filtering, client isolation), the phone tries the PC's last known addresses. The user can also enter an address manually.

## 11. Capabilities

Capabilities advertise what a side implements, not what the user has allowed. A feature message for capability X is sent only when the receiver listed X, and a receiver that did not list X answers it with `unsupported_message`. Per-device permissions are local policy enforced by the receiving side, which answers disallowed requests with `not_permitted` (*M4*).

Reserved capability names for the initial release: `battery`, `device_info` (§11.2, §11.3), `features`, `notifications`, `clipboard` (§11.4–§11.6), `files` (§11.7), `notification_reply` (later milestones). Feature messages travel only in trusted sessions (`openlink/1`).

### 11.2 `device_info` (phone → PC)

Sent once after the session is established and again when a value changes.

| Body field | Type | Required | Rules |
|---|---|---|---|
| `model` | string | yes | 1–64 bytes, e.g. `SM-A266B` |
| `manufacturer` | string | yes | 1–64 bytes, e.g. `samsung` |
| `os_version` | string | yes | 1–32 bytes, user-visible version, e.g. `17` |
| `api_level` | integer | no | 1–1000 |

The device's user-visible name is `hello.device_name`.

### 11.3 `battery` (phone → PC)

A full snapshot, sent after the session is established and when the level or charging state changes, at most once every 30 s for level-only changes. Charging-state changes are sent at once.

| Body field | Type | Required | Rules |
|---|---|---|---|
| `level` | integer | yes | 0–100 |
| `charging` | boolean | yes | Charging, or full while plugged in |
| `plugged` | string | yes | 1–32 bytes: `none`, `ac`, `usb`, `wireless`, `dock`; unknown values are kept as `unknown` |

A PC shows battery data only from the current session. After the session ends it shows none, never the last value as current.

### 11.4 `features`: feature authorization (*M4*)

Capabilities say what a side implements. Whether a feature may be used is decided by the users on both sides, per device, and every permission starts disabled: pairing grants nothing (§8.5), and entries stored before M4 load with every permission off. A side that lists `notifications`, `clipboard` or `files` MUST also list `features`; a receiver treats them without `features` as not listed.

`feature_state` (both directions) carries the sender's own policy for this peer. Each side sends it right after the session is established and again whenever its policy changes. Until the peer's first `feature_state` arrives, every peer flag is `false`.

| Body field | Type | Required | Rules |
|---|---|---|---|
| `notifications_send` | boolean | yes | The sender sends its notifications (phone: sharing enabled and notification access granted) |
| `notifications_receive` | boolean | yes | The sender accepts notifications (PC: mirroring enabled for this phone) |
| `dismiss_send` | boolean | yes | The sender may ask the peer to dismiss notifications |
| `dismiss_receive` | boolean | yes | The sender accepts dismissal requests |
| `clipboard_send` | boolean | yes | The sender may send clipboard text |
| `clipboard_receive` | boolean | yes | The sender accepts clipboard text |
| `files_send` | boolean | no | The sender may offer files (§11.7). Absent means `false`; encoders always emit it |
| `files_receive` | boolean | no | The sender accepts file offers. Absent means `false`; encoders always emit it |
| `reply_send`, `reply_receive` | boolean | no | v0.2 (§11.8). Absent means `false`; encoders emit them only when `true` |
| `media_send`, `media_receive` | boolean | no | v0.2 (§11.9). Phone sends media sessions / PC accepts and may control them |
| `ring_send`, `ring_receive` | boolean | no | v0.2 (§11.10). PC may ring / phone accepts ring requests |
| `screen_send`, `screen_receive` | boolean | no | v0.3 (§11.11). Phone may share its screen / PC accepts it |
| `notification_access` | string | no | Phone only, 1–32 bytes: `granted`, `not_granted`, `disconnected` (granted but the listener is not bound); unknown values decode as `unknown` |

Effective access, recomputed on every change:

- notifications flow phone → PC iff phone `notifications_send` ∧ PC `notifications_receive`;
- dismissal requests flow PC → phone iff that holds ∧ PC `dismiss_send` ∧ phone `dismiss_receive`;
- clipboard text flows A → B iff A `clipboard_send` ∧ B `clipboard_receive`;
- files flow A → B iff A `files_send` ∧ B `files_receive`.

Enforcement is local and immediate on both sides. A sender MUST NOT send what the peer's latest `feature_state` does not accept; a receiver MUST discard what its own policy does not allow, even if the peer believes otherwise. Requests that expect an answer are answered with a typed refusal (`notification_dismiss_result` `not_permitted`, `clipboard_ack` `rejected`/`not_permitted`); for discarded notification events the receiver repeats its `feature_state`, at most every 5 s. A revocation takes effect before anything else: feature messages already queued for the session are cancelled, mirrored notifications are deleted when mirroring stops, pending clipboard text is deleted when receiving stops, and transfers in flight are cancelled. Unpairing (§9) deletes all feature data of that device. Messages sent in the wrong direction (for example `notification_dismiss` from a phone) are ignored.

### 11.5 `notifications`: notification mirroring (*M4*)

The phone mirrors its active notifications that its user selected (§11.5.6). The PC never asks for anything the phone did not decide to share, and never stores notification content on disk.

**Notification object** (used in `notification_snapshot.items` and as the body of `notification_posted`):

| Field | Type | Required | Rules |
|---|---|---|---|
| `key` | string | yes | Opaque id (below), stable for the notification's lifetime on the phone. The phone derives it from its own key (hash); it is meaningless to the PC |
| `seq` | integer | yes | 1–2^53−1. The phone's event sequence number for this version (below) |
| `package` | string | yes | 1–255 characters from `[A-Za-z0-9_.]` |
| `app_name` | string | yes | 1–64 bytes |
| `title` | string | yes | 0–256 bytes |
| `text` | string | yes | 0–1024 bytes |
| `big_text` | string | no | 0–4096 bytes, the expanded text when it differs from `text` |
| `posted_ms` | integer | yes | 0–2^53−1, phone clock |
| `category` | string | no | 1–32 bytes, Android category, kept verbatim |
| `group` | string | no | Opaque id of the group |
| `dismissible` | boolean | yes | Neither ongoing nor marked not clearable |
| `redacted` | boolean | yes | The phone withheld the content under its privacy policy; `title`/`text` are generic |
| `icon` | string | no | Opaque id of the app icon (§11.5.4) |

An **opaque id** is 1–64 characters from `[A-Za-z0-9_-]`. All strings are inert text: receivers render them as text, never as markup. Senders remove control characters other than line feed and tab and cut text at a character boundary to fit the limits.

**Ordering.** The phone numbers every notification event (post, update, removal) with one increasing `seq` per app process. Within a session the PC applies an event for a key only if its `seq` is greater than the newest `seq` it knows for that key, including removals, which it remembers (bounded, at least 256). Duplicates and delayed older events therefore change nothing. Entries from earlier sessions are stale: they are shown as such, not compared by `seq` (a restarted phone starts again at 1), and replaced by the first snapshot of the new session.

#### 11.5.1 `notification_snapshot_request` (PC → phone)

Empty body. The PC sends it when notifications become effective in a session (§11.4), when a snapshot part arrives out of order, and when it lost feature messages under backpressure. The phone answers with a complete snapshot.

#### 11.5.2 `notification_snapshot` (phone → PC)

A full set of the active mirrored notifications, in parts.

| Body field | Type | Required | Rules |
|---|---|---|---|
| `snapshot` | integer | yes | 1–4294967295, increases per snapshot |
| `part` | integer | yes | 0–15, consecutive from 0 |
| `last` | boolean | yes | Final part |
| `as_of` | integer | yes | 0–2^53−1, the phone's `seq` when the snapshot was taken |
| `items` | array | yes | 0–32 notification objects |

A phone mirrors at most 200 notifications and keeps every encoded part below 512 KiB. The PC assembles parts of one `snapshot` in order; a part that does not continue the current assembly discards it and the PC requests a new snapshot. The previous set stays until the final part arrives; then the snapshot replaces it atomically, except that entries and removals of the current session with `seq` greater than `as_of` win over the snapshot. Snapshot entries never raise desktop alerts, so a reconnect does not replay old notifications. A phone sends an unsolicited snapshot when its selection changes (filter, privacy policy, listener reconnected).

#### 11.5.3 `notification_posted`, `notification_removed` (phone → PC)

`notification_posted`: the notification object plus `alert` (boolean, required): whether the phone alerted its user for this version (`false` for silent and only-alert-once updates). The PC raises a desktop alert only if `alert` is true, a snapshot of the current session was applied, and the notification is new or its title or text changed.

`notification_removed`: `key` (opaque id) and `seq` (1–2^53−1).

#### 11.5.4 `notification_icon` (phone → PC)

| Body field | Type | Required | Rules |
|---|---|---|---|
| `icon` | string | yes | Opaque id, referenced by notification objects |
| `png` | string | yes | base64url without padding of a PNG file of at most 16,384 bytes whose IHDR declares 1–128 × 1–128 pixels |

The decoder checks the size, the PNG signature and the IHDR dimensions. Receivers MUST decode the complete image (with memory limits) before showing it and discard icons that fail. The phone sends an icon at most once per session, before the first notification that references it. Receivers keep at most 64 icons per device. Remote image URLs are never used.

#### 11.5.5 `notification_dismiss` (PC → phone), `notification_dismiss_result` (phone → PC)

`notification_dismiss`: `request` (1–4294967295, correlates the result) and `key`. The PC sends it only after an explicit user action, only for a current, dismissible notification and only while dismissal is effective; at most 32 requests wait at a time. The phone checks its own policy, that the key is currently mirrored and that the notification is dismissible, then cancels it through the platform API.

`notification_dismiss_result`: `request`, `key` and `result`: `dismissed`, `not_found`, `not_dismissible`, `not_permitted`, `failed` (unknown values decode as `failed`). A result for an unknown request or for another key is ignored. `dismissed` does not remove the entry: the phone's `notification_removed` does. `not_found` removes it. Without a result within 10 s the PC reports the request as failed.

#### 11.5.6 Phone-side selection (informative for the PC)

The phone never mirrors: its own notifications; notifications whose visibility (or the user's lock-screen override) is secret; group summaries; notifications without a title and text; apps excluded by the user's app filter. Private notifications are sent redacted (the app's public version, or a generic text) unless the user chose to show private contents. OS-level redaction of sensitive content (Android 15+) is passed through as received; the phone does not try to reconstruct it.

### 11.6 `clipboard`: text clipboard sharing (*M4*)

Plain text only. Every transfer is explicit or covered by an explicit automatic-sharing setting, goes to exactly one device, and is never forwarded automatically to another device.

#### `clipboard_text` (both directions)

| Body field | Type | Required | Rules |
|---|---|---|---|
| `transfer` | string | yes | Opaque id; 16 random bytes in base64url from the sender's CSPRNG |
| `text` | string | yes | 1–65,536 UTF-8 bytes. MUST NOT contain U+0000. Never truncated: larger text is refused by the sender and rejected by the receiver as `malformed_message` |
| `sensitive` | boolean | yes | The source marked it sensitive (password manager formats, `EXTRA_IS_SENSITIVE`, or the user's choice) |
| `origin` | string | yes | 1–32 bytes: `manual`, `automatic`, `share`; unknown values decode as `manual` |
| `seq` | integer | yes | 1–2^53−1, increases per sender for each transfer |

The source device is the TLS-authenticated peer; there is no identity field. Within a session, the receiver refuses a transfer id it has already seen (bounded memory of at least 64 per device, kept across sessions) and a `seq` that is not greater than the last accepted one from that device, as `duplicate`. Only the `seq` memory restarts with every session, because a restarted app numbers from 1 again; a transfer re-delivered after a reconnect is therefore still a duplicate. Automatic sending never carries text marked sensitive. There is no offline queue: a transfer that cannot be written to the current session fails at once, and transfers in flight are cancelled when the session ends.

#### `clipboard_ack` (both directions)

| Body field | Type | Required | Rules |
|---|---|---|---|
| `transfer` | string | yes | The transfer |
| `status` | string | yes | `delivered` (kept for the user), `applied` (written to the receiver's clipboard), `rejected`; unknown values decode as `rejected` |
| `reason` | string | no | With `rejected`: `not_permitted`, `too_large`, `sensitive`, `duplicate`, `busy`, `other`; unknown values decode as `other` |

A receiver answers every `clipboard_text` with `delivered` or `rejected`, and later with `applied` when the text is written to its clipboard (automatically if its user enabled that, otherwise when the user copies it). Without an answer within 15 s the sender reports the transfer as unanswered. Answers for unknown or finished transfers are ignored.

**Loop prevention.** A side never sends text because it wrote that text itself: the PC ignores clipboard changes whose Windows clipboard sequence number it produced by writing, the phone marks its own writes in the clip description and ignores them. Identical text copied again by the user is a new transfer.

**Retention.** Received text is kept in memory only: until copied or deleted and at most 10 minutes (2 minutes when sensitive), or, with the user's opt-in history, at most 50 items, 1 MiB and the configured age. Sensitive text never enters history. Nothing is written to disk.

### 11.7 `files`: file transfer (*M4*)

Files of any size travel on a dedicated TLS connection per transfer, never on the session and never as JSON or base64. The session carries offers, answers and cancellations. A transfer is one offer of 1–64 files, streamed in order on one data connection. There is no resumption: an interrupted transfer fails, its partial files are deleted, and the user sends it again.

**Transfer ids and tokens** are 16 bytes from the CSPRNG, written as exactly 22 base64url characters without padding in canonical form (zero trailing bits). The sender chooses the transfer id. The token is always chosen by the PC: it binds the phone's data connection to one accepted transfer.

#### 11.7.1 `file_offer`, `file_response` (both directions)

`file_offer`:

| Body field | Type | Required | Rules |
|---|---|---|---|
| `transfer` | string | yes | Transfer id |
| `files` | array | yes | 1–64 objects `{name, size}`: `name` 1–255 bytes, `size` integer 0–2^53−1. The sum of sizes MUST NOT exceed 2^53−1 |
| `token` | string | PC → phone only | The token the phone presents if it accepts. A phone's offer carries none; the PC refuses one that does |

Names are untrusted. A receiver reduces each to one safe path component before use: the last component after `/` or `\`; control, bidirectional-override and `<>:"/\|?*` characters removed (so no drive letters or alternate data streams); leading and trailing white space and trailing dots removed; Windows device names (`CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9`, `LPT0`–`LPT9`, superscript variants, `CONIN$`, `CONOUT$`) prefixed with `_`; at most 200 bytes, cut at a character boundary keeping the extension; `file` if nothing remains. An offer whose `transfer` the receiver already knows (finished ones included) is refused without changing the known transfer.

`file_response`: `transfer`; `accepted` (boolean, required); `reason` when not accepted: `declined`, `not_permitted`, `busy`, `too_large`, `no_space`, `timeout`, `other` (unknown values decode as `other`); `token` when the PC accepts a phone's offer.

A receiver answers every offer. Offers are accepted only by an explicit user decision; a receiver whose own policy does not allow receiving answers `not_permitted` at once, and one with 8 unfinished incoming transfers from that device answers `busy`. Without a decision within 120 s the receiver answers `timeout`; a sender without an answer within 150 s fails the transfer with `file_cancel` `timeout`.

#### 11.7.2 `file_cancel` (both directions)

`transfer` and `reason`: `cancelled`, `failed`, `integrity`, `timeout`, `revoked`, `source_changed`, `no_space` (unknown values decode as `failed`). Either side sends it when it stops an unfinished transfer: the user cancelled, a check failed, a deadline passed, or the permission was withdrawn. The receiver of `file_cancel` stops at once and closes the data connection. Revocation of `files_send`/`files_receive`, unpairing and the end of the session cancel every affected transfer immediately and delete partial files.

#### 11.7.3 Data connection (`openlink-file/1`)

After acceptance (the phone's `file_response` for a PC offer, the PC's `file_response` for a phone offer) the phone opens a TLS connection with ALPN `openlink-file/1` and the same identity verification as `openlink/1` (§7), within 30 s. It writes a 36-byte header: ASCII `OLF1`, the 16 transfer-id bytes, the 16 token bytes. The PC accepts it only if, under the same lock as revocation: the TLS-authenticated device owns the transfer, the token matches (constant-time), the transfer is accepted and waiting for its connection, the deadline has not passed and the direction is still allowed. A match is single use. Anything else closes the connection without an answer; the transfer keeps waiting until its deadline.

Then the sender (the PC for PC offers, the phone otherwise) writes, for each offered file in order, exactly `size` bytes followed by the 32-byte SHA-256 of those bytes. Senders hash while reading, so no file is read twice. A source whose size or modification time changed while it was sent fails with `source_changed` instead of sending a digest. The receiver writes each file into a new temporary file in the destination folder (created exclusively, never opening an existing file), hashes while writing, and only when the byte count and digest match does it flush the file to storage and give it its final name without ever replacing an existing file (`name (1).ext`, … when the name is taken). After the last file it writes one byte `00` and closes. The sender reports success only after reading `00`. Every other ending (fewer bytes, a wrong digest, a stall of 30 s without progress, a close) fails the transfer; the receiver deletes the partial file, and the side that detected the failure sends `file_cancel` with the reason. Files finalized before a later file failed are complete and verified and stay.

The data connection carries nothing else, uses TCP flow control instead of its own, and keeps control messages and liveness on the session responsive while it is busy. Content is not compressed.

### 11.8 `replies`: notification replies (*v0.2*)

The PC may answer a mirrored notification through the notification's own plain-text reply action (Android `Notification.Action` with exactly one free-form `RemoteInput`). The action, its `PendingIntent` and the result key never leave the phone; the PC never supplies an intent, package or key.

Effective iff notifications flow (§11.4) ∧ both list `replies` ∧ PC `reply_send` ∧ phone `reply_receive`. The phone sets `reply_receive` only with notification sharing on and listener access granted.

`notification.reply` (optional opaque id, §11.5) is present only while replying is effective and the notification offers a usable action. The phone generates a new random id (≥ 128 bits) for every revision it sends, so a new `seq` of the same key invalidates the previous id. It never advertises one for redacted or secret notifications, for actions that require device authentication, contextual (system-generated) actions or data-only inputs.

`notification_reply` (PC → phone): `request` (1–4294967295), `key`, `reply` (opaque ids), `text` (1–1024 UTF-8 bytes, not only whitespace, no U+0000). The phone accepts it only if the key is mirrored now and `reply` equals the current revision's id (constant-time comparison). An id is single use: it is consumed before the intent is sent, whatever the outcome. Reply text is never logged or stored by either side.

`notification_reply_result` (phone → PC): `request`, `key`, `result`: `submitted` (the app's `PendingIntent` accepted the input; this is not delivery confirmation), `stale` (id not current or already used), `not_found`, `not_permitted`, `unavailable` (no usable action), `failed` (the `PendingIntent` was cancelled or rejected), `uncertain` (an error after handing over). Unknown values decode as `failed`. The PC applies a result only for a pending request of the same device and key. A request without an answer within 15 s is shown as `uncertain`. Neither side retries a reply automatically.

### 11.9 `media`: media controls (*v0.2*)

Effective iff both list `media` ∧ phone `media_send` ∧ PC `media_receive`. The phone reads active sessions with `MediaSessionManager` through its notification listener, so `media_send` requires listener access. Observation starts only while effective and stops (listeners unregistered, artwork released) when it ends.

`media_state` (phone → PC): `rev` (1–2^53−1, increasing per session; older or equal revisions are ignored) and `sessions` (array, 0–8 items). Each session: `id` (opaque, random per controller, never a package name), `app_name` (0–64 bytes), `title`, `artist`, `album` (0–256 bytes each), `state` (`playing`, `paused`, `buffering`, `stopped`, unknown values decode as `unknown`), `position_ms`, `duration_ms` (optional integers), `updated_ms` (phone wall clock when `position_ms` was valid), `speed` (0–8000, permille), `actions` (array of at most 8 strings; known values `play`, `pause`, `previous`, `next`, `seek`, unknown values ignored, encoded in that order), `artwork`, `icon` (optional opaque ids). The state is sent on session, metadata and playback-state changes, coalesced; never periodically. The PC extrapolates the position locally from `position_ms`, `speed` and the time it received the state.

`media_artwork` (phone → PC): `art` (opaque id derived from the content) and `png` (base64url, ≤ 98 304 bytes, PNG of 1–256 px per side). The phone sends the referencing `media_state` first, then sends each newly referenced image once. The PC keeps artwork only while a current session references it (at most 16). The phone resends an image when its ID returns after being unreferenced, or when media sharing starts on a new connection.

`media_control` (PC → phone): `request`, `session`, `action` (one of the five; anything else is malformed), `position_ms` (required for `seek`, forbidden otherwise). The phone executes it only through the `MediaController` of that session and only if the session's current `PlaybackState` advertises the action. `media_control_result`: `request`, `session`, `result` (`ok`, `not_found`, `unsupported`, `not_permitted`, `failed`).

### 11.10 `ring`: ring phone (*v0.2*)

Effective iff both list `ring` ∧ PC `ring_send` ∧ phone `ring_receive`.

`ring_request` (PC → phone): `request`, `seconds` (1–30). `ring_stop` (PC → phone): `request`. `ring_state` (phone → PC): `request` (0–4294967295), `state` (`idle`, `ringing`, `suppressed`, `failed`), `remaining_s` (optional, 0–30), `reason` (optional: `timeout`, `stopped_remote`, `stopped_local`, `revoked`, `disconnected`, `silent_mode`, `do_not_disturb`, `volume_zero`, `focus_denied`, `rate_limited`, `unsupported`, `error`; unknown values decode as `error`).

The phone plays the user's ringtone with ringtone audio attributes, so ringer mode, Do Not Disturb and ring volume apply unchanged; it changes no volume or sound setting. If Android would keep the phone quiet it answers `suppressed` with the reason and plays nothing. At most one ring exists; a request while ringing answers the current state; requests closer than 2 s answer `failed`/`rate_limited`. A ring ends on timeout, on `ring_stop`, on the local Stop action, on revocation and when the session ends, always releasing audio focus and the player, and reports `idle` with the reason when the session still exists. The phone shows a notification with Stop while ringing. `ringing` means the player started; it does not prove the sound was heard.

### 11.11 `screen`: screen mirroring, view only (*v0.3*)

The PC shows the phone's screen. Nothing flows from the PC to the phone except control messages; there is no remote input, no audio and no recording on either side.

Effective iff both list `screen` ∧ phone `screen_send` ∧ PC `screen_receive` (new `feature_state` flags, §11.4; absent means `false`, emitted only when `true`). Effective access only allows the PC to *ask*: every stream additionally needs the phone user's MediaProjection consent, given on the phone each time. At most one stream exists per PC and per phone.

#### 11.11.1 Control messages (on `openlink/1`)

| Message | Direction | Body |
|---|---|---|
| `screen_start` | PC → phone | `stream`, `token` (16-byte keys as in §11.7), `short_side` (144–2160), `fps` (1–60), `bitrate` (100 000–50 000 000 bit/s) |
| `screen_status` | phone → PC | `stream`, `state` (`waiting`, `starting`, `streaming`; unknown values decode as `unknown`), optional `width`/`height` (2–4096, together or not at all), `fps` (1–60), `bitrate`, `encoder` (1–64 bytes, display only), `hardware` (boolean, as reported by Android) |
| `screen_control` | PC → phone | `stream`, optional `keyframe` (boolean, encoded only when `true`), optional `short_side`/`fps`/`bitrate` (a complete set or none) |
| `screen_stop` | both | `stream`, `reason`: `denied`, `stopped_local`, `stopped_remote`, `ended_by_system`, `revoked`, `disconnected`, `timeout`, `encoder_failed`, `network`, `busy`, `unsupported`, `failed` (unknown values decode as `failed`) |

The quality in `screen_start` and `screen_control` is an upper bound. The phone never upscales, keeps the aspect ratio, and reports what it actually encodes in `screen_status`, again after every change (rotation, adaptation, new bounds). A new `screen_start` replaces any earlier stream. The phone answers `screen_start` with `screen_status` `waiting` while its user decides, `starting` after consent, and `screen_stop` `denied` when the user declines. A PC that receives `screen_status` for a stream it does not know answers `screen_stop`. The PC ends a stream that is not connected within 60 s of `screen_start` (`timeout`); the phone gives up after 55 s.

Revocation of `screen_send` or `screen_receive`, unpairing, the end of the session, the PC viewer closing, Android ending the projection and any failure end the stream at once: capture, encoder and video connection are released, and the side that ended it sends `screen_stop` when the session still exists.

#### 11.11.2 Video connection (`openlink-screen/1`)

After consent the phone opens a TLS connection with ALPN `openlink-screen/1` and the same identity verification as `openlink/1` (§7). It writes a 36-byte header: ASCII `OLS1`, the 16 stream-id bytes, the 16 token bytes. The PC accepts it only if, under the same lock as revocation: the TLS-authenticated device owns the stream, the session that sent `screen_start` is still established, screen sharing is effective, the stream is waiting for its connection, the deadline has not passed and the token matches (constant-time). A match is single use. Anything else closes the connection without an answer; a refused attempt does not consume the claim.

#### 11.11.3 Frames

Then the phone writes frames, phone → PC only. Each frame is a 24-byte big-endian header followed by `length` payload bytes:

```text
u8 version (1) | u8 flags | u16 generation | u16 width | u16 height
| u32 sequence | u64 pts_us | u32 length
```

- `flags`: `0x00` dependent picture, `0x01` IDR picture, `0x02` codec configuration, or `0x04` idle keepalive. Other values are an error.
- `width`, `height`: even, 2–4096, the coded size of the generation.
- `generation`: changes whenever the encoder is reconfigured (rotation, resize, quality).
- `sequence`: 0 for the first frame of the connection, +1 per frame. The phone drops frames only before numbering them, so a gap is an error.
- `pts_us`: capture time in microseconds on the phone's monotonic clock; non-decreasing for pictures within a connection. Only its change over time is meaningful.
- `length`: 1–4096 bytes for configuration, 1 byte to 2 MiB for pictures, or zero for a keepalive. The receiver checks the header before reading the payload.
- Payload is H.264 Annex B. A configuration frame holds the SPS and PPS (profile known to H.264 Annex A, level non-zero) and starts a generation. The next picture MUST contain an IDR NAL unit of that generation and size. Pictures of another generation or size are an error.
- An idle keepalive has zero generation, width, height, PTS and length. It consumes one sequence number and leaves decoder configuration and picture counters alone. The phone sends one after roughly a second without a picture. Older peers without the `screen` capability continue to use the existing control protocol.

Invalid framing ends the stream with `failed`. Five seconds without a complete frame header, or roughly five seconds of keepalives without an initial picture, ends the stream with `network`.

On the phone, the frame queue holds at most 8 entries or 1 MiB. Reaching either limit or finding a picture older than 120 ms discards queued pictures and waits for an IDR. The phone requests an IDR and reduces bitrate by 40% at most once per 500 ms, with a floor of 25% of the requested bitrate or 500 kbit/s, whichever is higher. Continued congestion at the floor can reduce the shorter side to half its target. After 4 s without congestion, bitrate increases by 15% at most once every 2 s. Resolution can recover after bitrate reaches its target and the link has been clean for 20 s.

The PC reads at line speed. Its viewer queue holds 4 packets, and the webview requests one binary IPC response at a time. A full queue triggers a new IDR request and drops dependent pictures until an IDR is available. The viewer also drops pictures waiting locally for more than 150 ms and resumes at a fresh IDR. Network queueing estimates the change in one-way arrival time from the minimum over the preceding 5–10 s. It excludes the constant part of glass-to-glass latency. At 250 ms or more, the PC can lower the encoder ceiling through `screen_control` without changing the selected preset. It steps down to 75%, 60% and 50% of the requested size and bitrate, retaining the requested FPS ceiling on the first two steps and capping it at 30 on the last step. Steps are at least 2 s apart. It raises the ceiling one step after 12 s below 150 ms. At 500 ms of backlog the PC continues reading and validating frames, then resumes display at a fresh IDR after the backlog falls below that limit. The PC ends the stream with `network` when the delay estimate exceeds 3 s. Keyframe requests are rate limited to one every 500 ms on the PC and 300 ms on the phone.

The phone captures only through MediaProjection with Android's consent and its foreground service of type `mediaProjection`, which shows an ongoing notification with Stop for the whole stream. Content that apps protect (`FLAG_SECURE`, DRM) is captured as Android delivers it (black); nothing tries to work around it. Neither side writes video to storage.

### 11.12 `gallery`: read-only phone media (*v0.3*)

Both peers MUST advertise `features` and `gallery` before exchanging Gallery messages. The phone
sets the optional boolean `feature_state.gallery_send` to true only when the user has granted
Gallery access to this PC and Android currently permits at least some visual media access. Absent
means false. File-transfer permission and Gallery permission are independent.

The PC sends `gallery_open` with a fresh `token` (16 random bytes in canonical unpadded base64url).
The phone opens an `openlink-gallery/1` TLS connection to the same PC and writes four ASCII bytes
`OLG1` followed by the 16 raw token bytes. The PC MUST accept the token only once, within eight
seconds, from the same authenticated fingerprint and while the authorizing control session and
grant remain valid. There is one current lease per device. Disconnect, unpair, revocation and
viewer close end its requests. The PC admits at most two claimed or handshaken Gallery sockets
at one time, including replacements.

The phone sends `gallery_changed` when its authorized catalog changes. The PC invalidates cached
catalog pages and thumbnails. An optional boolean `reset` defaults to false. If true, the PC
MUST discard the previous lease and cached content because Android access or the selection changed.

Within a lease, operations are sequential. The PC writes a big-endian `u32` length (1–8192)
and that many bytes of UTF-8 JSON. The phone replies with a `u8` status, a big-endian `u32`
length, and the payload. Status 0 is success. Statuses 1–5 mean permission denied, item unavailable,
invalid request, unsupported, and busy, respectively, with zero payload. Unknown statuses and
invalid framing end the lease. A PC MUST check the declared length against the operation's limit
before allocation and stop waiting for a reply after a bounded deadline.

| Operation (`op`) | Request fields | Success payload |
|---|---|---|
| `list` | `view` of `all`, `photos`, `videos`, `recent` (added in the last 30 days), or `albums`. Nullable `album`, literal `search` (up to 128 UTF-16 code units), `sort` of `date`, `name`, `size`, or `type`, and nonnegative `offset` up to 2³¹−1. | JSON up to 256 KiB with up to 96 entries in `items` or `albums`, nullable next `offset` in `next`, and `scope` of `full`, `selected`, `photos`, or `videos`. Empty arrays and null `next` may be omitted. |
| `thumbnail` | Media `id`. | JPEG up to 256 KiB. |
| `read` | Media `id`, nonnegative byte `offset` up to 2⁵³−1 and byte `length` of 1–2,097,152. | At most the requested bytes of the original available through the Android provider, ending at EOF if necessary. |
| `download` | Up to 64 distinct media `ids` with null `album` and zero `offset`, or an album ID with empty `ids` and an album batch `offset`. | JSON with `transfer` (standard file transfer ID) and optional next batch offset `next`. The phone offers the originals using §11.7. Normal file sending and receiving grants and offer acceptance apply. |

Media entries contain `id`, `name`, display `album`, `mime`, `video` (boolean), `size` (bytes),
`width`, `height` (pixels), `added` and `captured` (Unix ms), and `duration` (ms). Unknown dimensions,
timestamps and duration use zero. Album entries contain `id`, `name`, `cover` (media ID) and `count`.
All Gallery IDs are canonical opaque 16-byte keys. The phone MUST revalidate every media locator
against the authorized collection before reading. It MUST NOT interpret IDs as locations, URLs or
filesystem paths. Media contents travel as binary bytes. Gallery control messages and diagnostics MUST NOT
carry filenames, thumbnails or originals.

### 11.13 `webcam` (*v0.4*)

Both peers negotiate `webcam` on the established control connection. The respective feature-state fields are `webcam_receive` (PC) and `webcam_send` (phone). Missing fields mean false. Each endpoint also requires its local per-device grant.

| Message | Direction | Body |
| --- | --- | --- |
| `webcam_start` | PC to phone | Fresh `stream` and single-use `token` encoded as in §11.7, plus required boolean `front` and optional integer `mode` (0–8) |
| `webcam_approved` | Phone to PC, then PC to phone | `stream` |
| `webcam_keyframe` | PC to phone | `stream` |
| `webcam_adjust` | PC to phone | `stream`, integer `control` (0 zoom, 1 exposure, 2 torch), integer `value` (0–1000; torch only 0 or 1000) |
| `webcam_stop` | Either | `stream` |

Optional `webcam_modes` is an 18-bit mask: rear bits 0–8, front bits 9–17. Within each facing, index = resolution index × 3 + rate index, using resolutions 640×480, 1280×720, 1920×1080 and rates 24, 30, 60 fps. A set bit means the camera and encoder report support; actual frame rate can vary with exposure and device load. A missing mode uses the legacy default selection. Optional `webcam_controls` is a six-bit mask: zoom, exposure, torch in bits 0–2 for rear and 3–5 for front. Adjustments require an approved active session, advertised support and current permission; they are rate-limited and coalesced. Zoom is normalized from minimum to maximum, exposure has neutral at 500, and torch is off/on. Both endpoints disable adjustments for a 60 fps session, even if the facing advertises adjustment support for other rates. Changing facing or mode requires a new consent request.

The phone displays the requesting PC and camera facing. After fresh approval and foreground service startup it sends approval, then waits for the PC's acknowledgement before opening the data connection. Decline uses stop. Only one webcam request may be outstanding. The PC binds the claim to the authenticated control generation, peer identity and current permission. It expires after 60 seconds. The phone abandons an unanswered request after 55 seconds.

The separate mutually authenticated TLS connection negotiates `openlink-webcam/1`. Its 36-byte preface contains ASCII `OLW1`, the 16 raw stream bytes and 16 raw token bytes. There is a single ten-second deadline for the preface. Successful admission consumes the token. The connection uses the bounded AVC framing in §11.11.3. Ending the control session or revoking either grant invalidates the data connection. A new control connection requires a new request and consent.

### 11.14 `explorer` (development)

Requires both `features` and `explorer`. PC sends `explorer_open` with a canonical 16-byte
single-use token as in section 11.12. Use that pinned TLS transport and claim deadline with
magic OLX1, a separate slot, and a separate token namespace. No Gallery or ordinary
file-offer grant confers folder access. Empty roots are valid. Phone sends
`explorer_reset` without a body when grants change. Both ends discard the lease,
outstanding operations, handles and listings on reset or session end.
The data channel can close before the control message arrives. Treat a
socket close as interruption, never as confirmation that a permission
change has been processed. Discard even a newly opened lease if it
predates the reset. Do not replay a pending mutation.

Sequential requests use the section 11.12 length prefix and 8192 byte bound. Every flat JSON
object has op and strictly increasing integer seq (1..2147483647). No extra fields.
Responses prepend the same big-endian u32 seq to section 11.12 status/length/data. Additional
empty error statuses are 6 name conflict, 7 limit, 8 insufficient storage. Invalid
framing, replay or wrong correlation closes the lease. Close to cancel. Refresh and
inspect the destination after any uncertain outcome. Never replay mutations.

| op | Additional fields | Success |
| --- | --- | --- |
| roots | none | Authorized folders |
| list | id, offset (0..16384) | Immediate children. Start at zero and continue sequentially |
| stat | id | One current entry |
| mkdir, rename | id, name, keep | New entry with current ID |
| copy, move | id, to, keep | Empty page or resulting entry |
| delete | id | Empty page |
| thumbnail | id | JPEG up to 256 KiB |
| preview, pdf | id | Original bytes or raster PDF preview up to 2 MiB |
| upload | id, name, size, keep | Empty payload followed by section 11.7.3 file stream |
| download | id, size | Empty payload followed by section 11.7.3 file stream |

Each id or to is a canonical 16-byte opaque key issued for this lease. Name is one
safe component up to 255 UTF-8 bytes. Size is an exact nonnegative safe integer.
Boolean keep requests a unique name on collision when supported. False rejects known
conflicts. Replacement is unsupported. The current file stream runs immediately on
this claimed binary channel without a second header, one file with SHA-256 and ACK.
Stream failures end the lease. Pages are at most
256 KiB with items (0..96 entries) and optional next offset. Each item has id, name,
mime, folder boolean, optional size and modified (Unix ms), and actions drawn from
create, rename, move, copy, delete, download, thumbnail. Do not infer grants from
metadata. Phone rechecks before access and finalization.

#### 11.14.1 Optional `explorer_resume`

Only when both ends advertise this additional capability, an eligible single file
(8 MiB through 1 GiB inclusive with known revision) may use the following frames.
The capability supports negotiation. It does not promise random access to a document.
All digest, version and key values are 64 lowercase hexadecimal SHA-256 characters.

| op | Additional fields | Success |
| --- | --- | --- |
| prepare_write | id, name, size, keep, digest, version | JSON {offset, digest} for the private prefix |
| prepare_read | id, size | JSON {key, digest} for the current revision and whole content |
| push | id, start, digest | Empty payload then upload suffix |
| pull | id, start, digest | Empty payload then download suffix |

Prepare hashes the whole source, binds its revision to the authenticated peer,
current grant, document and size, checks seekability and authorizes one immediately
following push or pull for the same id and direction. The upload version binds
source identity, size, modification time and content. The opaque read key changes
when authorization or the source changes. Neither token grants access. Reopening
requires new handles and another prepare. Status 4 on prepare selects ordinary
transfer. No negotiation with old peers.

Start is in 0..size and digest hashes exactly that prefix, including the empty
string at zero. Push uses either the verified offered offset or zero to restart.
A mismatched pull prefix returns empty status 9 before streaming. Discard it and
start a new read at zero. Section 11.7.3 covers size minus start bytes, including
its suffix checksum. The receiver must also verify the entire result against the
original digest before non-replacing publication and ACK. Do not automatically
retry writes following an ambiguous outcome. See the shared resume fixture.

## 12. Versioning

- The major version changes only for incompatible changes. It is carried in ALPN (`openlink/<major>`) and in `hello.protocol`.
- Compatible changes are made by adding capabilities, message types or optional fields. Receivers answer unknown types with `unsupported_message` and ignore unknown fields.
- There is no minor version number; capabilities express optional features.

## 13. Conformance fixtures

`protocol/fixtures/v1/` contains the shared test vectors used by the Rust and Kotlin test suites:

All fixture files are JSON.

- `valid/*.json`: `{"note", "state", "payload": "<payload text>", "canonical": <message object>}`. The payload is text so that it can express duplicate keys and exact whitespace. Both implementations decode `payload` in `state` (`awaiting_hello` for `hello`, `established` otherwise), re-encode it and compare the result with `canonical` as a JSON value (key order may differ). `canonical` is what a correct encoder emits: unknown fields dropped, fallback enum values substituted, empty `body` omitted.
- `invalid/*.json`: `{"note", "state": "awaiting_hello"|"established", "payload": "<payload text>", "expect": {"code", "fatal", "reply_to"?}}`.
- `frames/*.json`: `{"note", "hex": "<bytes of a connection's inbound stream>", "expect": [...]}`. The expectations are the results of reading frames from the start of the stream, in order: `{"payload": "<text>"}` for a frame whose payload decodes, `{"decode": "<code>"}` for a frame that is read but whose payload fails decoding, or `{"error": "<code>"|"truncated"}` for a framing error, which ends the list. If the list ends without an error, the stream ends cleanly. The first-frame limit applies to the first frame of each fixture.
- M2 adds pairing vectors: fixed fingerprints, secret and nonce with the expected `proof` and SAS.
- M4 adds `feature_state`, `notification_*`, `clipboard_*` and `file_*` vectors, generated by `scripts/gen-m4-fixtures.mjs` (synthetic data only). v0.3 adds `screen_*` vectors from `scripts/gen-screen-fixtures.mjs`; the binary video framing (§11.11.3) is covered by unit and loopback tests on both sides, and `files/*.json`: `{"note", "transfer", "token", "header_hex", "files_hex", "stream_hex", "ack_hex"}`, a data-connection header and sender stream (§11.7.3) that a receiver must accept and confirm.

A change to this specification that affects the wire format MUST update the fixtures in the same commit.
