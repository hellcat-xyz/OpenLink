# Screen mirroring verification

## Test environment

Windows 11 and the repository's API 37 Android emulator. The live run uses the rebuilt Windows release executable and the Android debug APK over the paired local TLS connection. Android reported the software encoder `c2.android.avc.encoder`. The Windows viewer reports the WebCodecs acceleration preference. Windows GPU counters independently showed Video Decode engine activity in OpenLink's WebView2 process tree while the viewer was active. [WebCodecs specification](https://www.w3.org/TR/webcodecs/#hardware-acceleration)

## Live API 37 emulator measurements

| Measurement | Result |
|---|---|
| Consent tap to visible picture, including test polling | 2.37 s. This measures startup. |
| 10.3 s of Settings scrolling | 33.7 fps received across the interval, 21.8 fps rendered on average across the viewer samples. The final sample was 25 fps received and rendered. |
| Receiver adaptation | Balanced started at 896 × 2016 and 10 Mbit/s. The receiver lowered the ceiling as backlog rose, reaching 528 × 1200 and 5 Mbit/s. The phone's own rate controller adjusted its reported target to 3.1 Mbit/s in the final sample. The stream stayed live. |
| Estimated network queueing | 15–309 ms across ten snapshots, 28 ms in the final snapshot. The last one-second mean decoder submission-to-output time was 2.7 ms. |
| Windows CPU and private commit | 10.5% of one core for OpenLink and 52.8% for its WebView2 descendants. OpenLink went from 7.0 to 7.4 MiB and the WebView2 tree from 337.3 to 353.3 MiB. |
| Android OpenLink process | 34.6% CPU and 94.6 MiB PSS while streaming, compared with 94.9 MiB PSS before the first stream. |
| Windows GPU peak samples, scoped to OpenLink's process tree | Video Decode 2.56%, 3D 3.53%, Copy 0.04%. Values are individual engine counters. |

The two initial motion runs had reached the 3 s receiver queueing cutoff, at 3.056 s in Balanced and 3.038 s in Performance. The final build ran the motion sample with receiver feedback enabled. Queueing figures are relative to the recent delivery baseline. The camera-based latency measurement remains open.

## Live lifecycle checks

The emulator exercised Android's real capture dialog. Decline and cancellation left the capture service inactive. After approval, preset changes reached the encoder, landscape rendered at 2016 × 896 with the correct aspect ratio, portrait restored, and Escape left fullscreen. Deliberately stalling the WebView for 900 ms dropped four packets and the viewer resumed drawing. Revoking either side's permission stopped capture, and the phone's Stop action ended the stream with the local stop reason.

Five additional start/stop cycles left no MediaProjection active. Before and after the cycles, OpenLink private commit was 7.9 → 8.1 MiB, the WebView2 tree was 346.1 → 360.3 MiB and phone PSS was 97.2 → 98.1 MiB. With the Screen page open after stopping, the measured idle CPU was 0.3% of one core for OpenLink and 0.0% for WebView2. The original control connection stayed up through mirroring.

Airplane mode ended the stream with the network reason after 6.96 s. The capture service stopped and the emulator reconnected once Wi-Fi returned. The earlier emulator traffic-shaping run did not constrain the host path, so controlled Wi-Fi throttling remains part of physical acceptance.

Performance preset capture started at 720 × 1600 with a reported 54 fps encoder ceiling. A PC-to-phone clipboard message was acknowledged in 209 ms while that stream was active. Closing the native window to the tray stopped capture and released all OpenLink WebView2 processes. The tray process used 8.1 MiB private commit.

Live-run logs, samples and screenshots are in `target/ui/screen-adaptive/`, `target/ui/screen-adaptive-lifecycle/` and `target/ui/screen-tray/`. The lifecycle run resumed the live stream after the performance run. The first quality assertion matched an earlier encoder state before the Battery saver update. The resumed check waited for the requested preset and applied encoder target. Earlier Kiro emulator logs are retained under `target/ui/screen-e2e/`.

## Automated checks

| Check | Result |
|---|---|
| Rust unit, shared fixture, screen, feature and file integration tests | 99 passed, one file throughput benchmark ignored |
| Rust Clippy for core and desktop, all targets, warnings denied | Passed |
| Desktop TypeScript, frontend build and IPC ACL checker | Passed, all 48 commands accounted for |
| Android JVM tests, including shared fixtures and screen queue and bitrate control | 63 passed, including 8 screen tests |
| Android notification reply, media control and ring instrumentation tests | 3 passed on the API 37 emulator |
| Media artwork, clipboard and file transfer | Rust regressions passed. The feature suite covers artwork retrieval and eviction, clipboard acknowledgments and replay handling. The file suite covers two-way transfer, token replay, revocation and control-session responsiveness. |
| Older peer interoperability | A paired Android peer without the screen capability stayed connected to the new Windows app during emulator verification. |

The mirroring tests exercise pinned peer identity, token rejection and replay, malformed and oversized frames, revocation, stop and loss of the viewer. The stalled-viewer test confirms that stale packets are discarded and decoding resumes from a fresh IDR. A delayed-picture test confirms that the PC lowers the phone's encoder ceiling and preserves the selected preset. Android JVM tests cover queue age, oversized pictures, configuration replacement and bitrate adaptation.

## Initial v0.3 build artifacts

| Artifact | Workspace path | SHA-256 |
|---|---|---|
| Windows x64 NSIS installer | `target/release/bundle/nsis/OpenLink_0.1.0-alpha.1_x64-setup.exe` | `5dd8dfe24cb99f6b8a352a9e0101c83a45a6bc7ea2b6dfd019473576f8dabf84` |
| Android debug APK | `apps/android/app/build/outputs/apk/debug/app-debug.apk` | `a8d9f636710ee247d2d5c5753178cb6ac61caa5cb4473e587802b3eabd9532f3` |
| Android unsigned release APK | `apps/android/app/build/outputs/apk/release/app-release-unsigned.apk` | `cc9c37e8ea230083bfa1e025181dcecaf9f06815f3038fe43e089635beee25` |

The filenames use the repository's existing package version. The debug signature verified, the release APK has no signature, and both APKs contain the updated capture code. The permanent Android signing key was unused.

## Physical acceptance

Use the [physical-device checklist](SCREEN_MIRRORING_ACCEPTANCE.md) to close 1080p-class 60 fps, hardware encoder and decoder confirmation, physical CPU and GPU overhead, real Wi-Fi congestion and camera-measured glass-to-glass latency.

## Screen mirroring optimization benchmark

Compared the archived `4fb86e2` release executable and debug APK with the optimized builds on the same Windows 11 host and API 37 emulator. Each sample uses Balanced and 15 seconds of repeated Settings scrolling. The emulator used the software H.264 encoder `c2.android.avc.encoder`. Windows reported Video Decode engine activity in the OpenLink WebView2 process tree in both runs.

| Measurement | Before | After |
|---|---:|---:|
| Received FPS, sampled from backend counters | 13.1 | 19.6 |
| Painted FPS | 13.8 | 18.2 |
| Time between canvas draws, p50 / p95 / p99 | 46.5 / 191.5 / 457.8 ms | 44.0 / 100.9 / 144.3 ms |
| Decoded frame age before draw, p50 / p95 / p99 | 0.5 / 5.7 / 9.6 ms | 0.3 / 4.9 / 7.4 ms |
| Estimated delivery backlog, p50 / p95 | 544 / 2,405 ms | 93 / 1,421 ms |
| Windows CPU, OpenLink / WebView2 (% of one core) | 5.0 / 35.6% | 6.8 / 29.7% |
| Windows private commit, OpenLink / WebView2 | 7.3 / 338.9 MiB | 7.9 / 331.5 MiB |
| GPU 3D, mean / peak | 2.48 / 5.35% | 2.89 / 3.46% |
| GPU Video Decode, mean / peak | 2.02 / 3.51% | 1.53 / 1.86% |
| GPU Copy, mean / peak | 0.01 / 0.03% | 0.00 / 0.00% |
| Emulator OpenLink CPU sample / PSS | 23.0% / 92.1 MiB | 34.6% / 95.0 MiB |

The received and painted rates use independent sampling windows. GPU figures sum the matching engine counters for the OpenLink process tree in each one-second sample. Delivery backlog measures arrival time relative to the recent minimum. The draw and queue measurements run inside the viewer. Glass-to-glass latency, sustained 60 FPS on physical hardware, and battery impact remain unmeasured. At 640 × 1440, the reported encoder ceiling rose from 30 to 60 FPS during adaptation.

The optimized stream stayed connected through the measurement and released the capture service and MediaProjection on Stop. Closing the native viewer to the memory-saver tray also stopped capture and released the WebView2 process tree. The tray process used 8.0 MiB of private commit. The live clipboard check was acknowledged in 52 ms while mirroring. The tray checks are recorded in `target/ui/opt-after-tray-viewer/`.

Rust core passed 183 tests, including the fresh-IDR recovery regression. Android core passed 64 tests, including in-place framing and large-buffer reuse. Clippy, TypeScript and the desktop IPC ACL check passed. Render timings, GPU samples and encoder logs are in `target/ui/opt-before-motion/` and `target/ui/opt-after-motion/`. To repeat the comparison, run the `screen` UI scenario with `SCREEN_BENCH_ONLY=1` and `SCREEN_MOTION_SECONDS=15`.

| Optimized package | Workspace path | SHA-256 |
|---|---|---|
| Windows x64 NSIS installer | `target/release/bundle/nsis/OpenLink_0.1.0-alpha.1_x64-setup.exe` | `36e1ee74872292787a5122d6599e33e56d524398cc83f34162e895b5a3c4130b` |
| Android debug APK | `apps/android/app/build/outputs/apk/debug/app-debug.apk` | `e57bf6a44ac4d2e3cb83a168b444c8644cab27399e112047a9f4508fe4a371e0` |
| Android unsigned release APK | `apps/android/app/build/outputs/apk/release/app-release-unsigned.apk` | `2bab88d6c46b27b5100f9f46e1ed46ba2b545c89064321987e1793a718ca3bf9` |
