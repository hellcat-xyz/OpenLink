# OpenLink Threat Model

Scope: the communication between the OpenLink desktop app (Windows) and the Android app, their pairing, and the data they store. Wire details are in [`protocol/specification.md`](../protocol/specification.md). Review this document at the start of every milestone and in the M5 security review.

## 1. Assets

| Asset | Where | Impact if compromised |
|---|---|---|
| Identity private keys | Windows Credential Manager; Android Keystore | Impersonation of a device to its paired peer |
| Trust stores | App data on both sides | Attacker device becomes trusted; or denial of service by deletion |
| Pairing secret | PC memory, QR code on screen | Attacker can submit a valid pairing request while the window is open |
| Mirrored data (M4) | In transit; PC memory and UI | Disclosure of notifications, clipboard, files, battery/device information |
| Received files (M4) | PC download folder; phone storage | Overwrite or creation of files outside the intended folder |
| Phone gallery (v0.3) | Android MediaStore, encrypted channel, PC window memory | Disclosure of media, folder names and timestamps |
| Webcam video (v0.4) | Android camera and encoder, authenticated channel, PC decoder and authorized OS camera consumers | Disclosure of live camera images |
| Availability | Both apps | Connection disruption, battery drain, resource exhaustion |

## 2. Adversaries

| Adversary | Capabilities | In scope |
|---|---|---|
| A1 LAN attacker | Same network: sniff, spoof mDNS/ARP, inject, connect to the PC's port, run a modified client | Yes |
| A2 Malicious paired-looking device | Valid TLS, sends malformed or hostile messages | Yes (a once-trusted but later compromised phone is A2 with a valid identity) |
| A3 Malicious app on the phone | Ordinary app without special permissions | Yes |
| A4 Shoulder surfer / screen viewer | Sees the QR code (in person, screen share, photo) | Yes |
| A5 Local malware on the PC running as the user | Full user-level access | No. It can read DPAPI-protected data and the screen anyway. |
| A6 Attacker with root on the phone or admin on the PC | Full device control | No |
| A7 Internet attacker | No LAN access | Only via a misconfigured network exposing the port; mitigations below apply equally |

## 3. Threats and mitigations

| # | Threat | Mitigation | Residual risk |
|---|---|---|---|
| T1 | Eavesdropping (A1) | TLS 1.3 only, no downgrade, hybrid PQ key exchange when available. M1 plaintext transport is loopback-only and carries no user data. | None known |
| T2 | MITM during pairing (A1) | Phone pins the PC fingerprint from the QR code. The pairing secret travels only inside that pinned TLS channel. | None if the QR code is authentic |
| T3 | MITM after pairing (A1) | Both sides pin the peer's SPKI fingerprint; full handshake on every connection (no resumption). | None known |
| T4 | Impersonating a trusted device (A1) | Device identity exists only as the TLS-authenticated key. No identity field in plaintext or in `hello` (avoids the KDE Connect CVE-2025-66270 class). | Key theft requires A5/A6 |
| T5 | Unauthorized pairing (A1) | Pairing only while the user has the window open; 128-bit single-use secret; HMAC proof bound to the presenting certificate; the single pairing slot is taken only after a valid proof; at most 4 pairing-only connections; each must present its proof within 10 s. Failed proofs close only that connection, so a LAN device cannot cancel the user's pairing window. The 10 s request deadline starts at TLS completion (spec §8.4). | None known |
| T6 | Leaked QR code (A4) | 5-minute expiry; single use; while another device holds the pairing slot the phone warns the user to reject a code that does not match; PC shows requesting device name and a 6-digit SAS that must match the phone; SAS depends on a PC nonce chosen after the phone's key is fixed, so it cannot be ground (avoids the CVE-2025-32898 class). | User accepting a mismatched code |
| T7 | Malicious app captures QR secret (A3) | QR scanned only inside OpenLink; no deep-link handler for `openlink:`. | User scanning with another app and copying text manually |
| T8 | Replay (A1) | TLS 1.3 record protection; 0-RTT disabled; pairing proof bound to fingerprints and single-use secret; SAS nonce fresh per attempt. | None known |
| T9 | Malformed messages (A1 pre-auth, A2) | Explicit length prefix checked before allocation; 1 MiB cap; per-field limits; two-phase decoding; parsers never panic (property tests, fuzzing in M5); unknown input rejected or ignored as specified. | Parser bugs; mitigated by memory-safe languages |
| T10 | Resource exhaustion (A1) | Max 8 connections before `hello`; 10 s handshake and hello timeouts; bounded queues; write timeouts; one pairing at a time; mDNS rate of responses bounded by the library. | A LAN attacker can repeatedly occupy the pairing slot or the pre-hello limit, delaying pairing or reconnection. Any LAN attacker can also flood the network; an app cannot prevent that |
| T11 | Directory traversal and hostile file names (A2, M4) | Receiver chooses the destination folder; incoming names reduced to a single path component; reject `..`, separators, drive letters, ADS `:`, control characters, Windows reserved names, trailing dots/spaces; write to a temporary file in the destination folder, then rename without overwriting; enforce declared size; user accepts transfers by default. | — |
| T12 | Hostile content shown in UI (A2) | Notification and device text rendered as text, never HTML; length limits; images decoded with size limits; no `dangerouslySetInnerHTML`. Tauri CSP restricts scripts to bundled assets. | WebView2 vulnerabilities (kept updated by Windows) |
| T13 | Compromised paired phone (A2) | Per-device permissions; the PC never executes commands from the phone beyond the implemented features; clipboard from phone is applied only on explicit user action on the phone. Revocation from either side. | Data the user permitted to sync |
| T14 | Spoofed mDNS (A1) | mDNS used only to find addresses; identity verified by pin. | Failed connection attempts (availability only) |
| T15 | Tracking via discovery (A1) | Only the PC advertises; the phone never broadcasts. The PC advertises its name and device ID. | LAN observers can see that an OpenLink PC is present, and the stable `id` lets them recognize the same PC on other networks (for example a laptop on public Wi-Fi). Accepted for now; a rotating identifier would need the phone to resolve it, which M2 can evaluate |
| T16 | Secret leakage via logs or crashes | Logging rules in `.kiro/steering/security.md`; secrets zeroized after use where the library allows; no crash upload. | — |
| T17 | Supply-chain compromise | Minimal dependencies; lockfiles committed; `cargo-deny` (advisories, licenses, sources) and Gradle dependency verification in CI (M5); fonts and assets bundled. | Compromised upstream release before advisory |
| T18 | Cross-protocol confusion | ALPN `openlink/1` required; frames must be valid JSON objects with known envelope. | — |
| T19 | Feature access before pairing completes (A1, A2) | Connection kind fixed at certificate verification; a pairing-only connection never becomes a session and accepts only pairing messages, everything else is fatal `invalid_state`; trust is used only on a new, verified connection; new devices start with no permissions (spec §8.5). | — |
| T20 | Revoked device keeps or regains access (A2) | Revocation and connection registration in one critical section; registration re-checks trust; no TLS resumption (spec §9.2). Atomic trust-store writes; a failed revocation write keeps the device revoked in memory and is reported, never shown as done (spec §9.1). | A crash or restart before the revocation is saved restores trust on that side; the user is warned and must remove the device again |
| T21 | Stalled session from a hostile peer or slow consumer (A1, A2) | Sessions never wait on event consumers; informational events are dropped when unread; inbound frames cannot starve commands, heartbeats or cancellation (D-22). | Cancellation waits for an in-progress write, at most the 10 s write timeout |
| T22 | Notification or clipboard content reaches a device the user did not authorize (A2) | Every permission off by default and on re-pairing; access needs the local permission, the peer's capability and the peer's `feature_state`; each side enforces its own policy on receipt; data is keyed by the TLS-authenticated device, never a claimed id; no forwarding between devices (spec §11.4). | — |
| T23 | Revoked feature keeps flowing (A2) | Revocation is applied in memory first, bumps a gate epoch that cancels feature messages already queued for the session, deletes mirrored notifications and pending received text, and cancels transfers in flight. Grants that fail to save are withdrawn. | A message already being written when the revocation happens is delivered; the receiver discards it |
| T24 | Sensitive notification content exposed (A2, A4) | Phone never mirrors secret notifications (app or user lock-screen choice) and redacts private ones by default; Android 15+ OTP redaction passed through; app filter; PC keeps notifications in memory only, toasts without previews by default, text rendered as text; icons fully decoded and bounded. | Detection of secrets in ordinary notifications is impossible in general; users exclude sensitive apps |
| T25 | Clipboard secrets leaked, replayed or looped (A1, A2) | Text only, 64 KiB, never truncated; sensitive markers (Windows exclusion formats, `EXTRA_IS_SENSITIVE`) block automatic sending and history and are preserved on write; transfer ids remembered across reconnects; no offline queue; own writes recognized by clipboard sequence number (Windows) and clip marker (Android); in-memory retention with expiry; nothing on disk. | Copied text that is not marked sensitive can still be a secret; automatic sending says so before it is enabled |
| T27 | Unauthorized, replayed or hostile file transfers (A1, A2) | Data connections (`openlink-file/1`) admit only trusted fingerprints; a connection must present the PC-issued token (constant-time compare) of an accepted transfer of the same TLS-authenticated device within 30 s, single use; permission checked again at claim. Every offer needs the user's approval; file permissions default off on both sides; revocation, unpairing and session end cancel transfers and delete partial files. Sizes and the sum checked to 2^53−1; at most 64 files, 8 unfinished transfers per direction and device, 8 data connections; each file streams to an exclusively created partial file and is finalized only after length and SHA-256 match, never replacing an existing file; disk-full fails early (`set_len`). Received programs and scripts are never opened by OpenLink. | Files a user accepts can still be malicious; OpenLink does not scan them. |
| T26 | Hostile phone floods the PC with notifications (A2) | 200 notifications and 64 icons per device, 32 items and 16 parts per snapshot, bounded tombstones and dismissals; per-device data only; overload repaired by snapshot, never by an unbounded queue. | — |
| T28 | PC abuses notification replies to run arbitrary actions or send as the user (A2) | The PC sends only text, an opaque notification key and the reply id of the current revision; the `Notification.Action`, `PendingIntent` and `RemoteInput` result key never leave the phone, so the PC cannot choose an intent, package, key or non-reply action. Only an action with exactly one free-form input is used; actions that require device unlock, contextual actions, data-only inputs and redacted or secret notifications are never offered. Reply ids are 128-bit random, new per revision, compared in constant time and single use (consumed before sending). Off by default on both sides and per device; requires mirroring; revocation clears all ids. Text ≤ 1024 bytes, never logged or stored. No automatic retries; an unanswered request is shown as uncertain. | An authorized PC can send any text the user could type into that app's reply field. "Submitted" means the app received the input, not that a message was delivered. |
| T29 | PC controls or inspects media beyond what the user allowed (A2) | Off by default on both sides; requires listener access. The PC sees opaque random session ids, sanitized text and re-encoded PNG artwork (≤ 256 px, ≤ 96 KiB, validated on the PC); never package names, tokens or URIs. Commands are limited to play, pause, previous, next and seek, executed only through the session's `MediaController` and only if its current `PlaybackState` advertises them. Listeners are registered only while effective and released with all cached artwork on revocation or session end. At most 8 sessions and 16 cached artworks. | The PC learns what is playing while the feature is on. |
| T30 | PC uses ring phone to annoy or to bypass quiet settings (A2) | Off by default on both sides; at most 30 s; one ring at a time; at least 2 s between requests; ringtone audio attributes so ringer mode, Do Not Disturb and ring volume apply; no volume, ringer or DND change and no DND access requested; suppression reported as such. Always a visible notification with Stop; stops on timeout, remote stop, revocation, session end and service shutdown, releasing audio focus and the player. | A PC allowed to ring can ring repeatedly every 2 s while the user does not revoke it. |
| T31 | Screen contents exposed to a PC or attacker that should not see them, or a hostile video stream attacks the PC (A1, A2) | Off by default on both sides, per device; every stream also needs Android's MediaProjection consent on the phone, with an ongoing notification and Stop for its whole duration (`mediaProjection` foreground service, started only after consent). Video travels only on `openlink-screen/1` (mutual TLS, pinned identities) with a PC-issued 128-bit token, constant-time compare, single use, bound to the TLS-authenticated device and the requesting session, within 60 s. Revocation, unpairing, session end, viewer closing and engine shutdown end capture and the connection at once. Frame headers are checked before the payload is read (≤ 2 MiB picture, ≤ 4096 B configuration, even dimensions ≤ 4096, contiguous sequence, IDR after configuration); queues are bounded (phone 8 frames/1 MiB, PC 4 packets); nothing is written to disk on either side; protected content (`FLAG_SECURE`, DRM) stays as Android delivers it. The H.264 bitstream itself is parsed by the WebView2 (Chromium) decoder, sandboxed in its GPU process. | - |
| T32 | Gallery access leaks media, survives revocation, or allows arbitrary file reads (A1, A2) | Per-PC Android opt-in plus currently scoped MediaStore access. Authenticated lease requires the current control session and a single-use token. Each read revalidates an opaque handle against the typed media collection. No local paths are accepted. Bounded page, handle, queue and binary sizes restrict work. Gallery previews are memory-only, and revocation or unpairing clears the view and cancels sockets and Gallery-origin transfers. The private video endpoint is restricted to the app webview and a live random URL. Sensitive Gallery payloads are excluded from diagnostic logs. | A permitted PC may retain copies. The platform decoders handle untrusted media contents. |

## 4. Accepted limitations

**Wireless camera (v0.4).** Independent grants on both devices, visible phone consent, a camera foreground service and session-bound, single-use stream admission protect camera access. Opening the Windows camera only reads from an existing publisher. A random per-session local pipe supplies one bounded NV12 image per request. The pipe rejects remote clients. The publisher clears decoded output on decoder reset and returns neutral frames when its current image expires. The COM DLL resides under Program Files because Frame Server loads it into a service process. The normal-user helper performs H.264 decoding. Unpairing or revocation cancels its engine stream. Consumers with camera access can retain samples they have already received. Camera adjustments are limited to the approved stream and supported controls. Both endpoints disable adjustments at 60 fps. Mode and adjustment inputs are bounded and validated on both endpoints, with a fixed-size latest-value mailbox on Android. The optional elevated installer refuses conflicting COM registrations and existing installation directories; the helper is launched under the normal desktop user token.

- While Gallery access is granted, the authorized PC can keep copies by downloading originals or
  copying a photo. Revocation removes OpenLink's live access and in-memory previews. It cannot
  recall files already saved or data written to the Windows clipboard.

- A5/A6 (malware with the user's privileges, root, admin) are out of scope; no app-level design can defend against them.
- Certificate validity dates are ignored by design; trust is revoked by unpairing, not by expiry.
- If the user moves a Windows network to the Public profile, inbound connections are blocked. OpenLink explains this and never changes firewall settings itself.
- OEM battery managers can kill the Android foreground service. This affects availability, not security.

## 5. Security review checklist (per milestone)

- [ ] New messages have documented size limits and fixtures, including invalid cases.
- [ ] New stored data is classified (secret / integrity-relevant / plain) and stored accordingly.
- [ ] New permissions are requested in context, revocation is handled, and they are per device where applicable.
- [ ] No new code path accepts a connection without the verification in specification §7.
- [ ] Logs reviewed for sensitive content.
- [ ] Dependencies added are recorded in `docs/DECISIONS.md` with justification and license.

## Implementation review (M2 + M3, 2026-12-24)

- T5 (pairing hijack): proof bound to both fingerprints; SAS from both keys and a PC nonce chosen after the proof; decisions bound to the request id. Tests in `crates/openlink-core/tests/engine.rs`.
- T19–T21 (revocation races, persistence): versioned trust mutations; removal effective in memory before persistence; additions lose to removals made during their write; unpair cannot be dropped under backpressure (`tests/control.rs`).
- Residual: the developer CLI keeps its test key in a file under `target/` (never shipped). The PC's QR payload exists in backend memory while the window is open and as a QR image in the web view; it is not logged or written to disk.
- Not yet reviewed on hardware: real-network attackers on Wi-Fi (mDNS spoofing only causes failed attempts by design; untested on a physical LAN).

## Implementation review (M4.1 + M4.2)

- T22–T26: tests in `crates/openlink-core/tests/features.rs` (defaults off, both endpoints required, revocation clears and cancels, dismissal results, reconnect staleness and no replayed alerts, re-delivered clipboard refused after reconnect, two-phone isolation, older peer without capabilities, burst with resync), `tests/control.rs` (gate cancels a queued message, dropped feature messages counted), unit tests in `features/` and the shared fixtures; Kotlin `FeaturesTest` (phone policy, text cleaning, snapshot parts, clipboard ledger, loop model).
- Unsafe code: only `apps/desktop/src-tauri/src/clipboard_win.rs` (D-25); every block states its invariants; verified against the real Windows clipboard by its ignored test.
- Logs: no notification text, clipboard text or icon data is logged on either side; debug logs name only device id prefixes and message types.

## Shared document trees review (development)

- Trust boundary. Only the authenticated, still-established PC can claim a pending OLX1
  lease. Its token cannot claim Gallery. Sharing starts disabled. Each share maps PC pins
  to read-only or read/write. Unpair and new pairing remove the pin from that map. A grant
  edit changes the policy epoch, invalidates outstanding handles and closes the socket.
  An Android permission change outside OpenLink is checked on the next access and during
  file streaming. A previously authorized PC can retain what it already saw.
- Confused deputy. Accept only canonical picker trees owned by the system external-storage
  package. Do not resolve remote paths or URIs. The session table binds a random key to
  a grant, provider ID, parent and observed metadata. Descendant checks use the provider.
  Reject stale file revisions, unrecognized operations, virtual documents and unauthorized
  mutations. Provider flags are checked again for each action. Root rename/delete are absent.
- Integrity. Authorize staged writes, verify length and SHA-256, sync before finalization,
  check the grant again and rename with provider conflict handling. No copy-delete moves.
  Windows accepts only native-selected paths, holds directory handles through publication,
  rejects reparse points, reduces each incoming name to one component and uses no-replace
  moves. Never automatically launch a received item. Test case, Unicode and reserved-name
  collisions in the shared stream suite. A malicious local process able to rewrite normal
  user files remains outside the protection of authenticated transport.
- Content and denial of service. Bound requests, responses, handle count, folder traversal
  and queues. Drop invalid correlation, framing and replay. Restrict preview types. Render
  UTF-8 as text, images as Android-generated JPEG, local audio/video as typed blobs and
  PDFs in a separate isolated Android process with one read-only descriptor. Disable
  scriptable content and external media fetching. Provider operations may block despite
  cancellation. There is no continuously running index or background preview worker.
- Residual review before release. Android's external storage document IDs may be reused
  after an out-of-band delete and recreation. Metadata checks cannot prove identity after
  a same-name, same-size, same-timestamp replacement. Directory changes cannot be made
  conditional through SAF. A provider may complete a call after a cancel or disconnect.
  Lost acknowledgements require inspecting the destination before retry. A crash can
  strand staging files. Re-test these races, low storage, unsupported vendor behavior,
  OS permission loss and Windows junction substitution on real hardware before release.

### Verification on the development branch

A synthetic Windows rename test exposed that opening an NTFS directory for
metadata alone did not prevent renaming it. Opening for directory listing and
denying delete sharing prevented substitution by rename. Denying write sharing
on the final destination also blocked publication, so this directory permits
write sharing. A local probe created a real junction into a second synthetic
directory, checked rejection of the junction and a nested target, and verified
that a staged file could be renamed inside the guarded destination. See
[Windows sharing modes](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew).
The probe covers an existing junction and rename while held. It does not
establish protection against every race by another local process with write
access. Do not choose a destination controlled by an untrusted local user.

The API 37 debug test removed the PC grant during a 64 MiB upload. The PC
lost its lease, received no roots on a new lease and could not stat the old
handle. After a new explicit grant, the synthetic folder was empty. A separate
test covered an unavailable grant before commit, an unknown PC and denied
creation through a read-only lease. Hostile custom providers are excluded by
the provider allowlist. Other manufacturers and external OS permission loss
during a blocked provider call still need verification.

### Resuming shared files

A prefix is untrusted input. Neither a matching name nor an offset authorizes
a read or a write. The authenticated OLX1 lease binds the request to one PC.
The phone checks the share, access mode, persisted grant and file metadata
again. The key includes the policy epoch and grant time, so changing consent
invalidates the old prefix. Windows additionally scopes the prefix to the
phone fingerprint, pairing time and chosen destination. Reconnecting or
restarting cannot replay a write. A later user selection obtains a new handle
and fresh one-use offer. Another intervening request consumes the offer.

A seek test uses only a readable source or an exclusively created staging
document. Check the previously received prefix against the source before
transmitting a suffix. Independently verify the stream checksum and complete
digest before publication. Fail closed on truncation or changed revision.
A lost final acknowledgement remains ambiguous. Inspect the destination and
never replay the mutation automatically. Existing destinations cannot be
replaced by this policy. The local provider can choose a collision suffix.

Cancellation can retain unencrypted app-private file bytes on disk. Files
are eligible for 24 hours, with opportunistic cleanup rather than a timer.
An offline PC cannot learn of Android revocation immediately. On reconnection
the old scope no longer matches. Access revocation cannot erase bytes already
received on another device. A compromised local account, a malicious OS or
concurrent local changes to a provider's backing store are outside the peer
security boundary. Avoid shared or attacker-controlled Windows destinations.
A kill during the final provider copy may strand a randomly named staging
document. Never delete a file from the user's share solely by filename.

### Windows publication retest, 2027-01-01

The native download initially stopped after two files at a path beyond the
legacy Win32 length limit. The existing no-replace publisher calls MoveFileExW.
At 998e312, Windows opens and checks the selected directory and every ancestor
before obtaining a verbatim path. Queued children are checked again. A local
test published a file beyond 260 characters while preserving a competing
destination. The isolated Tauri application then returned a five-file tree
through the real native dialogs, including a file with a relative path longer
than 260 characters. Both manifests matched the source. A separate junction
pointing to another synthetic directory was rejected with zero files delivered.
A same-account adversary controlling the destination remains outside this test.

### Physical permission change during upload

On the Galaxy A26, removing the test PC's permission after 8 MiB interrupted
the transfer. A new lease returned no roots and refused the previous handle.
After access was explicitly restored, the folder was empty and retry began
at byte zero. Download resume then reused 4 MiB and the full SHA-256 matched.
The first test raced a delayed control reset after restoration. The rerun
waited for both the new permission epoch and lease closure. This exercised
OpenLink authorization independently of Android system URI revocation.
