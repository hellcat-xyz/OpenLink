# Spike S3 — Android background connectivity

Status: emulator verified 2026-12-23. **Physical-phone run pending**; it decides the liveness policy. Procedure: `docs/spikes/S3-physical-phone-procedure.md`.

## Question

What does an app targeting API 37 need for a persistent LAN connection (`connectedDevice` foreground service, `ACCESS_LOCAL_NETWORK`)? What happens to the TLS session and to the phone's 30 s ping timer in background, with the screen off, in Doze, in the restricted standby bucket, and across network loss? How fast does it reconnect? What do Samsung's battery controls change?

## Platform rules (documentation, 2026-12-23)

- [Local network permission](https://developer.android.com/privacy-and-security/local-network-permission): for apps targeting API 37, all LAN traffic (outgoing and incoming TCP, UDP unicast/multicast, `.local` resolution, `NsdManager`) needs the runtime permission `ACCESS_LOCAL_NETWORK`, part of the `NEARBY_DEVICES` group. A grant of another permission in the group means no new prompt. Traffic to a LAN DNS server on port 53 is exempt. Alternative without the broad permission: the `NsdManager` system picker (`DiscoveryRequest.FLAG_SHOW_PICKER`), which grants access to one user-selected service.
- [Foreground service types](https://developer.android.com/develop/background-work/services/fgs/service-types): `connectedDevice` needs `FOREGROUND_SERVICE_CONNECTED_DEVICE` and one prerequisite; `CHANGE_NETWORK_STATE` (a normal permission) satisfies it. The documentation suggests the companion device manager as an alternative for continuous transfer.

## Experiment

Debug-only code in `apps/android/app/src/debug/` (not in release builds): `SpikeConnectionService` (`connectedDevice` foreground service, no wake lock) keeps one TLS session to `s1-server` (S1 code, Keystore identity, pinned PC), reconnects with backoff 1–30 s or immediately on a default-network change, and logs every pong with the power state, plus screen, Doze and network callbacks, to logcat and a private file. `SpikeActivity` starts it from the foreground. `S3LocalNetworkTest` checks the permission; `S3NsdDiscoveryTest` is the S2 phone check. `scripts/spike-s3.ps1 -Automated` drives the emulator timeline; the emulator reaches the PC as `10.0.2.2`, a private (local network) address.

## Results — emulator `Medium_Phone_API_37.0` (API 37, target 37)

Run `target/spikes/s3-20261223-173827.log`. Times are from the phone log.

| Condition | Result |
|---|---|
| No `ACCESS_LOCAL_NETWORK`, TCP to `10.0.2.2` | **SocketTimeoutException after 5 s**: silently dropped, no permission error |
| No permission, loopback `127.0.0.1` (adb reverse) | connected in 1 ms: loopback is not gated |
| No permission, `NsdManager.discoverServices` | started and stopped without error (no services visible to the emulator in either case) |
| Permission granted at runtime (no restart) | TCP to `10.0.2.2` connected in 8 ms |
| `connectedDevice` service start | from the launcher activity, with `FOREGROUND_SERVICE_CONNECTED_DEVICE` + `CHANGE_NETWORK_STATE`; no `onTimeout` in 11 min |
| Foreground, then HOME (background) | pong every 30.0 s, RTT 1–4 ms |
| Screen off | pong every 30 s |
| Forced deep Doze, 4 min (`dumpsys deviceidle force-idle`, battery unplugged) | pong every 30 s throughout, `idle=true`; no reconnect |
| Standby bucket `restricted`, 75 s | pongs continued |
| Airplane mode on | `onLost` and session failure (`Software caused connection abort`) at the same second; reconnect attempts fail at once with `ENETUNREACH`, backoff 1, 2, 4, 8, 16 s |
| Airplane mode off | `onAvailable` → reconnect without waiting for the backoff: TLS in 49 ms, session established |
| PC side after the network loss | the old session stayed open until the PC's **idle timeout, 90 s** after its last frame, while the new session was already established |
| First connection (enrollment) | the server closed with `close_notify`; the phone's session ended `Io(Socket closed)` and reconnected as trusted |

The first emulator run (`…-sotimeout-bug.log`, local) failed every 10 s with `Read timed out`: the spike set a 10 s socket read timeout for the handshake and left it on the session socket. Fixed in the spike; recorded as an M2.2 requirement below.

## What the emulator cannot show

The emulator does not suspend its CPU. On a phone, Doze and screen-off without a wake lock let the CPU sleep, so the question that matters, **whether the 30 s coroutine timer and the socket keep working in deep Doze on the Galaxy A26**, is still open. Also unverified: Samsung's app sleeping / "Deep sleeping apps" lists, real Wi-Fi loss and roaming, the permission prompt and its `NEARBY_DEVICES` grouping on Samsung, permission revocation while the service runs (Android kills the process on revocation), and starting the service at boot.

## Conclusions so far

1. **`ACCESS_LOCAL_NETWORK` is mandatory and fails silently.** The app must check the permission before every connection and discovery attempt and show the blocked state; a timeout must never be the only signal. Loopback stays ungated, so M1-style `adb reverse` tests do not exercise the permission.
2. **Foreground service shape confirmed:** `connectedDevice` with `CHANGE_NETWORK_STATE` and `FOREGROUND_SERVICE_CONNECTED_DEVICE`, started from the foreground and kept running while a PC is trusted (ARCHITECTURE §6.2).
3. **Reconnection:** close the session on `onLost`, reconnect on `onAvailable` without waiting for the backoff, otherwise back off 1 s to 30 s. On the PC, session replacement (specification §5 step 7) is required: without it a stale session lingers for up to 90 s.
4. **TLS client socket:** bound only the handshake with a socket timeout, then set `soTimeout = 0`; the session's deadlines govern reads.
5. **Liveness policy: keep the provisional rule (phone pings every 30 s, both sides 90 s idle timeout) until the phone run.** If pings stop in deep Doze on the A26, the candidates are: the PC pings and the phone answers (an inbound packet on an open socket can wake the device), and a longer idle timeout while the phone reports that it is dozing. Record the decision in §5.1 and DECISIONS.
