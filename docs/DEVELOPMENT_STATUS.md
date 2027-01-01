# Development Status

Single source of truth for progress, risks, open questions and recorded results. Update it at the end of every work session. Milestone details live in `.kiro/specs/<milestone>/` (kept locally, not in the repository).

## Current state

- v0.5.0-alpha.1 adds the [wireless file explorer](SHARED_FOLDERS.md). Android version code is 5. See the [release notes](release-notes/v0.5.0-alpha.1.md).

- v0.4.0-alpha.1 adds Webcam. Android version code is 4. See the [release notes](release-notes/v0.4.0-alpha.1.md).
- Physical screen-mirroring checks are tracked in the [verification report](SCREEN_MIRRORING_VERIFICATION.md) and [acceptance checklist](SCREEN_MIRRORING_ACCEPTANCE.md).

## Shared folder release checks, 2027-01-01

### Physical Galaxy A26 on the phone hotspot

- Verified API 37 and the separate debug package. The owner granted only
  OpenLinkSynthetic. The real provider test passed read-only denial, creation,
  nested copy and move, rename, deletion, stale handles, cancellation and
  simulated insufficient space. Production Android was untouched.
- Wireless pairing compared both codes. Search, 1,200-entry pagination,
  PDF and image previews, permission revocation, checkpoint invalidation,
  process death and verified retries passed. The first restore test raced
  the control reset. The corrected interop test in 728a96b passed.
- Native Explorer drops passed for one file, multiple files and a mixed
  selection containing a nested folder. Cancel, skip and keep both worked.
  Native dialogs returned matching directory and SHA-256 manifests, including
  Unicode, empty folders and a long path. A junction delivered zero files.
  Reserved names were sanitized. See [physical measurements](PERFORMANCE.md#galaxy-a26-wireless-checks).
- After reboot the real provider test passed without another picker grant.
  The debug app removed the expired synthetic checkpoint on startup.
  Read-only paired browsing withheld write controls, and an Explorer drop
  could not be confirmed. A disconnected drop queued nothing on reconnect.
- A separate Wi-Fi interruption stopped the upload at 92 MiB. The app
  reconnected and displayed the root, with no published file. The test
  checked navigation too early and unpaired before retry, which cleared
  the partial. The corrected rerun on 2027-01-01 passed. The paired PC
  reopened the share and resumed at 122 MiB. All 896 MiB matched by
  SHA-256, with no duplicate or partial left. See the [handoff](spikes/FILE_EXPLORER_RESUME.md).

### Earlier emulator coverage

- Final Windows verification on 998e312 used a separate loopback Tauri test build
  with the production Files interface, native upload and download dialogs and
  the side-by-side API 37 debug app. Both a five-file tree and the 110-file,
  22-directory tree passed in both directions. Android and returned Windows
  manifests matched file contents and empty directories, including paths over
  260 characters. A synthetic junction was refused. A created parent may remain.
- Strict Clippy passed on all core and desktop targets. JVM interop passed 6/6.
  The API 37 loopback tests passed 2/2 after precompiling the two debug packages.
  A heavily loaded emulator had killed the instrumentation process before test
  startup. Its PDF preview also fell back to metadata, while the earlier live
  rasterization tests passed. The compact real WebView confirmed the breadcrumb
  fix and keyboard back navigation.
- Final 96 MiB transfer through the native Windows dialogs reused 16 MiB after
  cancellation and returned identical bytes. See the [performance report](PERFORMANCE.md#native-windows-transfers-after-the-long-path-correction).
  This run preceded the physical checks above.
- Local commits e11ed2b, 7bd7bea, 0b8c3d3, e59047f and 998e312 extend
  1528d6d. All 14 previous explorer commits and six performance commits remain.
  No release, version, production signing or cellular branch changes.
- Optional verified resume uses Android and Windows private files for eligible
  seekable sources. The user must inspect the destination and reselect missing
  files. No automatic retries, conditional overwrite or recursive folder merge.
  See [user guide](SHARED_FOLDERS.md), [wire format](../protocol/specification.md#11141-optional-explorer_resume)
  and [security review](THREAT_MODEL.md#resuming-shared-files).
- The core and desktop run passed 207 Rust tests. After adding the long-path
  regression, all 12 enabled desktop tests passed again. The real clipboard
  test remains opt-in. Kotlin core passed 71 tests. Both debug APKs built.
  The 69-command IPC check, TypeScript, Vite production build and Edge UI
  tests passed. Vite still warns about the main chunk size.
- On API 37 the Gallery test now checks the initial permission transition.
  The RemoteInput test supplies the listener's immutable rank snapshot and
  verifies absent ranks still fail closed. Shared folders, both Gallery suites,
  notification reply, ring, media and artwork ran together without failure.
  Synthetic emulator webcam capture passed separately. Rust tests covered
  clipboard, media, mirroring, webcam transport, file streaming and protocol.
- Live 64 MiB cancellation tests reused verified bytes in both directions.
  Revocation required a new grant and discarded the old prefix. Force-stopping
  the debug app during a Windows upload and relaunching it recovered 9 MiB of
  96 MiB and produced the correct SHA-256. A real native download sanitized
  reserved device names. See [measurements](PERFORMANCE.md) and
  [remaining gates](spikes/FILE_EXPLORER_RESUME.md).

## Shared folder development, 2026-12-31

- Unreleased work on feat/remote-file-explorer builds on c187385. The calling branch
  remains separate. Both apps still report v0.4.0-alpha.1.
- [Shared folders](SHARED_FOLDERS.md) adds explicit per-PC Android consent and a
  lazy Files browser using pinned TLS, opaque lease-scoped document handles and
  existing file stream workers. The first implementation accepts only the verified
  system external-storage documents provider. See the [protocol](../protocol/specification.md#1114-explorer)
  and [security review](THREAT_MODEL.md#shared-document-trees-review-development).
- API 37 side-by-side debug instrumentation exercised the real system picker grant,
  authorization, tree operations and staged files. A Windows Rust test engine verified
  1 KiB and 64 MiB transfers with SHA-256. Repeating an interrupted upload exposed a
  blocked disk reader. Closing the free buffer channel restored normal shutdown.
- Rust core and desktop passed 205 tests and strict Clippy. The opt-in device test ran separately
  in all three modes. Kotlin core passed 70 tests. The latest debug emulator
  round trip, cancellation and mid-upload revocation checks passed. The Windows
  guard test exposed a rename race during development. Read access and appropriate
  sharing modes now keep the root pinned through actual no-replace publication.
- An isolated optimized Tauri build paired with the emulator, opened Files,
  displayed 1,200 entries and a PDF preview, released WebView2 in the tray and
  reopened still connected. Its open working set was above the historic reference
  under different conditions. No performance improvement is inferred.
- The desktop production bundle, 69-command IPC check and synthetic Edge navigation
  test passed. The [performance report](PERFORMANCE.md) separates measurements by
  process and workload. Hardware, provider and release gates remain tracked in the
  [resume notes](spikes/FILE_EXPLORER_RESUME.md).
- No automatic restart, conditional replacement, on-phone recursive folder copy,
  cross-share move, shell mounting or outbound native drag. Interrupted transfers
  require inspecting the destination before selecting missing files to send again.

## Performance engineering, 2026-12-30

- Added local Windows process-tree and Android PSS sampling, startup timing and repeated window lifecycle checks. See [performance methodology and results](PERFORMANCE.md).
- Desktop file-transfer maintenance and Android file and clipboard maintenance wait for pending work. Screen and its shared video module load on demand. Gallery thumbnail requests detach abort listeners when they settle.
- Both Windows release builds held one OpenLink connection through 30 window cycles and returned to a single process in the tray. Median candidate tray footprint was 5.727 MiB private working set and 7.613 MiB private commit. Handle count increased during cycling on both builds.
- Rust workspace checks, production desktop build and IPC checks, release-WebView Playwright navigation, Android release lint and Kotlin interoperability passed. API 37 instrumentation passed nine of ten tests. The Gallery initial revision assertion disagrees with the implementation in both the release tag and candidate. Physical Android power and sustained webcam performance remain open.
- The API 37 emulator paired and reconnected through the release desktop builds. Both rendered an approved screen mirror and released the projection and foreground capture service on stop. Resource and frame-rate observations from the short synthetic comparison are recorded in the performance report.

## v0.4.0-alpha.1 verification, 2026-12-29

- Rust workspace formatting, Clippy with warnings denied and the workspace test suite passed. The webcam integration test now waits for both endpoints to finish the hello exchange and the peer's webcam grant before exercising 30 and 60 fps requests, adjustment rejection, fresh approval and revocation. The first run timed out before that test synchronization fix. Bindings regenerated without a diff. The throughput benchmark and physical Windows clipboard test were ignored as configured.
- Desktop production build, TypeScript, 62 IPC checks and two Gallery cache tests passed. Playwright also verified compact-width keyboard navigation in dark and light themes. The application extracted from the desktop installer loaded the same production frontend asset names generated by Vite on the Tauri origin. Its executable differs from the retained build only in the three-byte bundle marker.
- All 67 Android core JVM tests, including shared fixtures, passed. Release lint and emulator debug and instrumentation packaging passed. The synthetic API 37 Camera2 instrumented test captured and reopened both cameras. The targeted legacy instrumentation ran nine tests. Gallery permission refresh and media artwork passed. One RemoteInput test timed out. The notification implementation and failing test are unchanged from v0.3.0-alpha.1. The release desktop UI separately sent a reply through Android to a synthetic app whose real receiver dismissed the notification.
- Synthetic API 37 emulator paired with the extracted Windows release application. Rear offered 480p and 720p at 30 fps. Front also offered 1080p at 30 fps. At 720p and a 30 fps target, ten rear reporting samples showed 29 to 32 incoming fps, 29 to 31 rendered fps and zero receiver drops. One 720p front sample showed 29 incoming and 29 rendered fps. Phone decline, Android camera permission denial, stop from either device and PC revocation ended the preview. A supported exposure request kept video flowing. Force-stopping the emulator app cleared the preview and reconnecting required a new camera request.
- The native component delivered 30 non-neutral NV12 samples at 30.4 fps from the synthetic rear camera. Microsoft Edge 159 presented 60 of 60 non-neutral frames at 1280×720. Separate neutral-frame checks measured approximately 30.5 and 60.8 fps at the requested native output rates. These checks measure output pacing. Sustained unique phone frames and glass-to-glass latency remain unmeasured on physical hardware. Prior emulator evidence below covers tray delivery. The final run did not independently confirm WebView2 teardown, and an in-place component upgrade remains unverified.
- Refreshed 22 application screenshots using the extracted Windows release and final Android debug build on the synthetic emulator. Verified a completed file transfer, clipboard sharing, screen mirroring, Gallery thumbnails and full-resolution photo viewing through the applications. Pairing secrets and network addresses were omitted from the documentation captures.
- The owner reported successful Windows and Samsung Galaxy A26 installation and live 60 fps operation. No independently recorded sustained physical-device capture measurement is available. The physical phone and its signing key were left outside emulator testing.
- The two Windows installers are unsigned. The camera installer payloads match the local native build and the installed DLL and helper. The APK verifies with signature scheme v3, the expected RSA 4096-bit release certificate, production package ID and version code 4. All 373 unsigned APK ZIP entries match the signed APK; the signed file adds signing metadata. The installers and APK were reused.

## Webcam modes, adjustments and packaged camera, 2026-12-29

- Negotiated per-facing capture modes (480p/720p/1080p and 24/30/60 fps only when both the camera and AVC encoder report support). The API 37 emulator advertised rear 480p/720p at 30 fps and front 480p/720p/1080p at 30 fps. Unsupported modes are rejected.
- Session-scoped zoom, exposure and torch adjustments with advertised capability bits, bounded normalized values, server-side rate limiting and a fixed-size Android mailbox. The phone consent UI identifies the requested quality and explains remote adjustments. Facing and quality changes require a new session. Fullscreen, rotation and mirroring are preview-only controls.
- Native helper preserves aspect ratio when converting to the fixed 1280x720 NV12 format and clears its latest frame on decoder reset.
- Optional x64 Windows 11 installer built at target/camera/OpenLinkCamera-x64-setup.exe. It refused a conflicting development registration (exit 1), then installed successfully (exit 0) after removal of that registration. The installed host hash matched the build; the Program Files directory is administrator-owned with standard-user read/execute access. A subsequent uninstall (exit 0) removed the complete component directory, COM class and uninstall registry entry. A clean reinstall (exit 0) restored the expected COM class and exact host binary hash. A true version-to-version upgrade is not yet verified.
- Verified before the host crash: 73 Rust unit tests, 7 fixture tests, 8 streaming tests, generated TypeScript bindings, 62 IPC checks, desktop production frontend build, Android core tests, both debug APK builds and release lint. Native rebuild delivered 30 neutral in-process samples. Live rear-camera preview rendered 640x480; after the exposure request, streaming continued (62 received frames). The installed native camera delivered 30/30 non-neutral timestamped NV12 samples from 480p capture. This does not prove visual exposure accuracy.
- The host crashed during concurrent compilation and front-camera testing. Source files and installed component survived. Post-reboot core Clippy with warnings denied passed with one Cargo build job. Final workspace Clippy/test results, front 1080p/zoom, physical-device testing, version-to-version upgrade, remaining Android regressions, screenshots and release preparation are still open. No release or version bump.


## Windows 11 virtual camera, 2026-12-29

The development component registers an x64 Media Foundation COM source in a protected Program Files directory. The desktop's normal-user helper creates a current-user, session-lifetime OpenLink Camera, decodes the approved H.264 stream and supplies NV12 to Frame Server. Setup and removal use the optional camera component installer or the development registration script. See [native camera development](../apps/desktop/native/camera/README.md).

On Windows 11 build 26300 with the API 37 emulator:

- A Source Reader obtained 30 neutral 1280×720 NV12 samples both directly from the DLL and through OS enumeration with no phone session.
- The installed system camera delivered 30 timestamped samples after phone approval. The first check had 23 non-neutral samples. A subsequent check after the desktop window and WebView were destroyed had 30 of 30 non-neutral samples.
- Microsoft Edge 159.0.4402.78 selected this device by exact device ID using getUserMedia and presented 60 of 60 non-neutral frames at 1280×720. The browser test kept no image data.
- A live receiver snapshot showed 29 incoming fps, 2,083,120 bit/s and 72 receiver drops over 1,955 received frames. With the WebView destroyed and capture still active, the debug desktop used 9,355,264 bytes of private memory and the helper used 15,278,080 bytes. End-to-end latency and hardware acceleration remain unmeasured.
- Reopening the window restored the virtual camera Stop control. Stopping removed the decoder process. Starting and stopping require no desktop elevation.

The JVM interop run passed. The broader Android instrumented run reported failures in notification reply delivery, Gallery permission refresh and media artwork. Gradle removed the emulator APK after testing. The debug APKs were reinstalled and a fresh emulator identity paired after comparing both SAS codes. The original desktop trust entry was retained. Use direct instrumentation on this AVD to preserve its pairing.

## Wireless webcam preview, 2026-12-28

The development builds negotiate webcam permission separately from screen sharing. Both synthetic cameras on the API 37 emulator delivered live, decoded video to the Windows WebView2 canvas over the production authenticated connection. On the rear camera, one reporting interval showed 1280×720, 24 rendered fps and 1.5 Mbit/s. On the front camera one interval showed 1280×720, 26 rendered fps and 0.6 Mbit/s. These are short observations with the emulator and desktop on the same machine.

Verified through the application UI: decline followed by a fresh request, approval, desktop stop, phone stop (canvas backing width returned to zero), rotation and mirroring controls, PC-side permission revocation, and navigating away. Revocation and navigation both ended the session on Android. Existing emulator pairing was preserved. Rust workspace tests, Clippy with warnings denied, formatting, the desktop production build with 61 IPC checks, Android core test task, release lint, and both debug APK builds passed.

Open checks include simultaneous screen sharing, live disconnect and unpair, sustained performance, physical hardware, independent native frame delivery, Windows camera registration, consumer playback, installation and release preparation.

## Webcam admission foundation, 2026-12-28

- Added an isolated Rust admission gate and Kotlin connection-preface encoder. The proposed `openlink-webcam/1` ALPN and `OLW1` header are distinct from screen mirroring. They are not advertised or routed by the production engine yet.
- The gate binds an exclusive request to the authenticated peer and registered control-session generation, a random stream ID and single-use random token, current permission, explicit approval and a monotonic 60-second claim deadline. Revocation, control disconnect and lease drop cancel its lifetime. The preface reader has a single 10-second deadline and prioritizes cancellation.
- Verified seven Rust webcam tests (including a test-only mutual TLS listener with the existing pinned verifier, untrusted certificate rejection and token replay rejection). All 73 Rust core unit tests, core Clippy with all targets/features, workspace formatting and Kotlin core tests passed.
- Remaining: wire capability and permission negotiation into both production control sessions, bind the gate to the actual registry and Android consent/service lifecycle, transmit real camera frames, integrate the Windows native media source and test consumers. No live webcam preview or OS webcam is available yet.

## Webcam feasibility, 2026-12-28

- Isolated development probes on feat/webcam; no production webcam functionality or protocol changes.
- Windows 11 build 26300: native virtual-camera API export found; H.264 decoder enumerated and 30 synthetic video frames decoded to NV12. No virtual camera registered.
- Android API 37 synthetic emulator: one instrumentation test passed, covering four 1280x720 camera-to-AVC capture runs and camera reopen. Software encoding only. Kotlin core test task was up to date. No camera frames persisted or sent.
- Next: authenticated webcam session and stream, native media source and virtual-camera consumer lifecycle, Windows 10 feasibility and physical camera verification. See [the reproducible spike report](../spikes/webcam/README.md).

## Phone Gallery, 2026-12-28

- Implemented scoped MediaStore browsing, album discovery, a virtualized Windows grid, full-image
  viewing, video ranges and transfers via Files. Gallery has its own per-PC grant and closes its
  mutually authenticated media lease on revocation, disconnect or window teardown.
- Rust workspace, Kotlin unit tests, JVM and emulator interoperability, Tauri IPC checks and
  desktop layout checks passed. Gallery tests covered a synthetic 10,000-entry catalog on the
  transport and 101 real MediaStore inserts on the emulator. The Windows app displayed a
  selected-media grant, opened albums and photos, played and sought an H.264 MP4, received a
  verified original through Files, and cleared the viewer and tiles on revocation.
- Five Windows WebView2 runs against Android API 37 gave a median catalog opening time of
  1,024 ms and a median first-thumbnail time of 1,256 ms, both measured from the Gallery
  shortcut. Seeking in the 2,132,944-byte H.264 MP4 took 39 ms in the recorded run.
  Windows private memory for OpenLink and WebView2 was 454.5 MiB on Overview, 526.9 MiB with
  Gallery open, and 689.5 MiB after starting and seeking the clip. Closing to tray left
  OpenLink at 8.8 MiB private memory with zero WebView2 processes. Android app PSS was
  86.7 MiB, 87.0 MiB and 91.8 MiB for the three corresponding UI samples.
- Measurements are from debug Windows and Android builds, with synthetic media on the emulator.
  Physical-device performance and additional image and video formats are still unverified.
  See [Gallery usage and limitations](GALLERY.md).

## v0.2.0-alpha.1 release preparation

- The version bump preserves the previously tested feature code. Release checks passed for Rust formatting, 183 Rust core tests, 64 cached Android core tests, TypeScript, the frontend build and the IPC check for all 48 desktop commands. A file-transfer cancellation test stalled in the initial parallel run and passed in the complete serial rerun.
- The Windows installer reports v0.2.0-alpha.1. The release APK reports v0.2.0-alpha.1 and version code 2 and was verified unsigned. The installed Windows app was running, so feature-level runtime evidence comes from the [prior emulator verification](SCREEN_MIRRORING_VERIFICATION.md).
- [GitHub release notes](release-notes/v0.2.0-alpha.1.md) cover the updated features and alpha limitations. Complete the [release procedure](RELEASING.md) after the signed APK has been verified.

## v0.3 takeover, 2026-12-27

- Recovered the capture, transport, viewer, protocol fixtures and ACL entries from the branch's unstaged and untracked files. There were no staged changes or merge in progress. Existing final Rust logs passed after an earlier validator test failure. Existing Android tests and the installer, debug APK and unsigned APK builds succeeded. The historical emulator measurements below predate the takeover changes.
- The app still uses Android's consent dialog, one MediaProjection VirtualDisplay, a surface-input H.264 codec, pinned TLS 1.3, WebCodecs and a canvas. Each WebView reads one raw binary packet at a time from the four-packet engine queue. The viewer generation binds IPC reads and controls to the stream that opened them.
- Android binds service starts and notification actions to their original consent request. Stop closes the underlying socket during connect, TLS negotiation or streaming, releases resources on the capture thread, and clears the active request. The binary video protocol now sends an idle keepalive when Android has no picture to encode. Queue limits apply both when a picture is queued and when it is taken for delivery. The decoder reports its acceleration preference, and device diagnostics are needed to identify the selected implementation.
- The first sustained-motion release runs on the emulator hit the 3 s network queueing cutoff in Balanced and Performance. Receiver feedback now progressively lowers the encoder ceiling while keeping the selected preset. The loopback test reproduces the receiver-side delay and verifies the new encoder ceiling. See the [verification report](SCREEN_MIRRORING_VERIFICATION.md) for the live-run results.
- The Windows x64 NSIS installer, Android debug APK and Android unsigned release APK were rebuilt. The report records their paths and checksums, the release Windows run against the debug APK, GPU counter evidence and the verified lifecycle cases. The builds used repository version `0.1.0-alpha.1`.
- Physical verification uses [the acceptance checklist](SCREEN_MIRRORING_ACCEPTANCE.md). It covers 60 fps, actual decoder acceleration, real Wi-Fi congestion and glass-to-glass latency.

## v0.3 screen mirroring work before takeover, 2026-12-27

Resume notes (kept current so an interrupted session can continue):

- Architecture: Android MediaProjection → one VirtualDisplay → MediaCodec H.264 encoder with Surface input (hardware preferred, low-latency keys, no B-frames, 250 ms repeat of a static picture) → bounded `FrameQueue` (8 frames / 1 MiB / 120 ms, drop to next IDR) → dedicated `openlink-screen/1` mutual-TLS connection with a single-use token → engine validator and 4-packet viewer queue → raw binary Tauri `Channel` (no JSON/events/base64) → WebCodecs `VideoDecoder` (prefer-hardware, then software, reported) → newest frame painted on a canvas per animation frame. Specification §11.11, fixtures from `scripts/gen-screen-fixtures.mjs`.
- Code: core `protocol/screen.rs`, `protocol/screen_frame.rs`, `engine/screen.rs`, `engine/state/screen_ops.rs`; desktop `src-tauri/src/screen.rs`, `src/lib/screen.ts`, `src/features/screen/`; Android `core/screen/ScreenStream.kt`, `core/protocol/ScreenMessages.kt`, `app/screen/` (`ScreenShare`, `ScreenCapture`, `ScreenCaptureService`, `ScreenConsentActivity`), `ui/screens/ScreenShareScreen.kt`.
- Session of 2026-12-27 (after a crash of the previous session, which left everything uncommitted and unbuilt): fixed the two compile/lint errors, validator now advances only on accepted frames, Kotlin `encodeSize` rounds instead of truncating, `FrameQueue` pool bounded on the drop path; added `crates/openlink-core/tests/screen.rs` (5 loopback tests: token, replay, foreign identity, unknown stream, oversize/malformed frames, revocation, phone stop, viewer gone), `ScreenStreamTest` (6 JVM tests), spec §11.11, 18 fixtures; the old fixture `feature_state_unknown_access_and_field` used `screen_send` as its unknown field and now uses `future_send`.
- Verified so far: `cargo clippy --workspace --all-targets -D warnings` clean; `cargo test -p openlink-core` lib 64, screen 5, fixtures 7 passed; `gradlew :core:test :app:assembleDebug` passed (ScreenStreamTest 6); IPC ACL checker (47 commands) and `tsc --noEmit` clean.
- End-to-end scenario: `apps/desktop/scripts/ui-scenarios/screen.mjs` (results in `target/ui/screen-e2e/`, screenshots in `target/ui/screen/`; `SCREEN_QUICK=1` stops after the visual checks).

Fixes found by the end-to-end runs (2026-12-27):

- The PC skipped every non-IDR picture while its delay estimate was above 400 ms, and the estimate's baseline was broken (it was reset every frame). On the emulator this rendered 0.8 fps out of 28 received. The PC now never skips by delay (it reads at line speed, so skipping cannot reduce lateness); the estimate uses a 5–10 s sliding minimum; only > 3 s ends the stream.
- Fit to window did not letterbox: the canvas's intrinsic size grew the grid. The canvas is now positioned inside the stage with `object-fit: contain`.
- Rotation produced a landscape stream with the old portrait projection in a corner. Rotation callbacks are now debounced (150 ms) and, 600 ms after a resize, the virtual display's surface is detached, resized and re-attached, which makes Android recompute the mirror projection.
- Stopping or revoking on the phone was reported as `network` because the video connection closed before `screen_stop` arrived. A closed connection now waits up to 1.5 s for the phone's reason.
- The consent activity was `singleTask`; with an earlier instance alive, a new Start did nothing and a late result could decline a newer request. It is now a standard activity bound to the stream id it was opened for.

End-to-end results, API 37 emulator (`sdk_gphone64_x86_64`, software encoder `c2.android.avc.encoder`, the only AVC encoder of the emulator) with the desktop dev build on this PC:

| Check | Result |
|---|---|
| Off by default on PC and phone; PC explains "Off on the phone"; Start offered only when both allow | PASS |
| Declining in Android's real MediaProjection dialog | PASS, `denied`, no capture service left |
| Streaming 896×2016 (Balanced, aspect kept), PC decoder WebCodecs `prefer-hardware` accepted (`avc1.42C029`) | PASS; decode 1.0–2.3 ms per picture. Actual decoder acceleration was not verified. |
| Frame rate under continuous scrolling, 10 s, 6 runs | received 12–33 fps, rendered 10–29 fps; limited by the emulator's software encoder (≤ 34 fps reported by the codec at this size, ≤ 54 at 720×1600). 60 fps not reached on this setup |
| PC CPU while streaming (% of one core) | app 10–19 %, all WebView2 processes 28–59 % |
| Phone (emulator) OpenLink process while streaming | 11–54 % CPU, PSS 91–98 MiB |
| Quality preset change while streaming (Battery saver) | PASS, encoder 720×1600 ≤ 30 fps 3 Mbit/s |
| Rotation to landscape and back | PASS, 2016×896, picture correct and letterboxed (after the fix above) |
| Full screen, Escape | PASS |
| Congestion | not reproducible: `adb emu network speed` did not slow the host-NAT path (no drops, bitrate unchanged). Covered by `ScreenStreamTest` and the engine tests only |
| Revocation on the PC / on the phone / Stop on the phone | PASS `revoked` / `revoked` / `stopped_local`; capture service gone within 5 s |
| 5 start/stop cycles | PASS; app private memory 12.5 → 12.4 MiB, WebView2 727 → 743 MiB, phone PSS 98.2 → 97.7 MiB; no media projection left |
| Idle after mirroring, Screen page open | app 0.6 % CPU, WebView2 0.3 % |
| Session stays up while mirroring | PASS |
| Network loss (airplane mode) | PASS, `network` after 6.7–7.2 s, capture stopped, phone reconnects |

Not measured: glass-to-glass latency (no camera setup; the "network queueing" figure is not latency), a hardware phone encoder, 60 fps, real Wi-Fi congestion, WebView2 memory before the first stream (the WebView2 total includes the dev build's DevTools and Vite client), the release build, the physical Galaxy A26.

## v0.2.0-alpha.1 work, 2026-12-26

Features (all off by default on both devices, per device; enforced in the Rust engine and in the Android native handlers):

- **Notification replies.** The phone advertises a random, per-revision, single-use reply id only for notifications with exactly one free-form `RemoteInput` action that needs no unlock, is not contextual, and is not redacted or secret. The PC sends only key, reply id and text (≤ 1024 bytes); the phone runs the notification's own `PendingIntent`. Results: submitted (not delivery), stale, not found, not permitted, unavailable, failed, uncertain (no answer in 15 s; never retried). Desktop: Reply in the notification detail pane, multiline composer (Ctrl+Enter sends, Esc cancels), draft kept on failure and across revisions, duplicate sends blocked.
- **Media controls.** `MediaSessionManager` through the listener; event-driven `MediaController` callbacks, coalesced 250 ms; no periodic updates; position extrapolated on the PC. Opaque random session ids; only advertised actions are executed. Artwork re-encoded ≤ 256 px / ≤ 96 KiB PNG, sent once per id, PC keeps only referenced artwork (≤ 16). Listeners and artwork released on revocation or session end. Desktop: Media page (Ctrl+6), player selector, Overview now-playing row, palette Play/Pause/Next.
- **Ring phone.** Ringtone audio attributes, audio focus, ≤ 30 s, one instance, 2 s rate limit; silent/vibrate, Do Not Disturb, zero ring volume and denied focus reported as `suppressed` without playing; visible notification with Stop; stops on timeout, PC stop, local stop, revocation, session end and service shutdown. Desktop: Ring phone / Stop ringing with countdown on Overview and Devices, palette entry.

Protocol: §11.8–§11.10, capabilities `replies`, `media`, `ring`; 15 new valid and 15 new invalid fixtures shared by Rust and Kotlin. v0.1 peers receive none of the new messages; new `feature_state` flags are emitted only when true.

Verification runs, 2026-12-26:

| Command | Result |
|---|---|
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo test --workspace --all-features` | all passed (core lib 59 incl. 6 new `features::ext`, features 16 incl. 4 new v0.2 engine tests, fixtures 7) |
| `gradlew :core:test :app:testDebugUnitTest :app:assembleDebug :app:assembleRelease` | exit 0 (new `ExtFeaturesTest`; fixtures) |
| `ExtFeaturesDeviceTest` on API 37 emulator (`am instrument`, listener allowed with `cmd notification allow_listener`) | OK (3 tests): synthetic notification with a real `RemoteInput` action delivered to a test receiver, wrong id / replay / replaced revision stale, cancelled `PendingIntent` failed, private notification not replyable, revocation; test `MediaSession` discovered with its actions, unsupported/unknown refused, pause delivered, destruction removes it; ring timeout, no overlap, remote stop, rate limit |
| `scripts\interop.ps1` | PASSED |
| `npm run build`; `npm run tauri build` | clean; `OpenLink_0.1.0-alpha.1_x64-setup.exe` 4.63 MiB |
| Release APK (R8, unsigned, no permanent key used) | 4,134,253 bytes (v0.1: 4,085,065–4,117,837) |
| Tray private working set, `--minimized`, no phone connected, 25 s settle, 15 s sample | v0.1.0 installed build 2.8 MB / commit 3.8 MB; new build 2.7 MB / 3.8 MB; 0 WebView2 processes |
| Screenshots (`apps/desktop/scripts/ui-shots-v02.mjs`, `target/ui/`) | Media empty state and Devices, dark and light |

Not verified: PC ↔ phone end-to-end for the new features (the emulator app is not paired with this PC; the only paired device is the physical A26), tray memory with a connected phone, real messaging or media apps, the Media page with live sessions and the composer/ring states rendered with real data, Windows 10.

### Physical-phone checklist (Galaxy A26, owner)

1. Install the new debug APK over the existing app; pairing and permissions survive; everything new is off.
2. Replies: enable on both sides; reply to a messaging notification (for example Google Messages); PC shows "Reply submitted"; message appears in the app. Private notification with previews off shows no Reply. Edit the notification by receiving a new message while composing; Send still works with the new revision. Turn replying off on the phone while the composer is open: Send fails, text stays.
3. Media: play in two players; selector switches; play/pause/next/seek work only where offered; artwork appears once; close a player; revoke notification access: Media shows the access notice.
4. Ring: normal mode rings ≤ 30 s with notification and Stop; Stop from PC and from the phone; silent and DND show "Not audible" with the reason; disconnect Wi-Fi while ringing stops it; repeated clicks do not overlap.
5. Battery: with all three features on and the phone idle for 30 min, no extra wake-ups compared with v0.1 (Settings › Battery usage).

## Release v0.1.0-alpha.1, 2026-12-24

| Artifact | Bytes | SHA-256 | Signing |
|---|---|---|---|
| `OpenLink-windows-x64-setup.exe` | 4,791,909 | `e4412c2e500bf5998a196fc848b5347a4c9b48d00bbe3c371fa194e50c6f24ab` | not code-signed; file and product version 0.1.0-alpha.1 |
| `OpenLink-android.apk` | 4,117,837 | `4885e37529b6ab91a11205cf7e7a8869672da47d657db04858a786d67163a156` | `apksigner verify` exit 0, scheme v3, RSA 4096, certificate SHA-256 `958167c0…3268def`; `io.github.hellcatxyz.openlink`, versionName 0.1.0-alpha.1, versionCode 1 |

Both built as optimized release builds from commit `52e328a` (later commits change documentation only). Not done for these exact files: installation on a physical phone or a clean Windows machine.

## Pre-release stabilization, 2026-12-24

| Finding | Status | Change | Evidence |
|---|---|---|---|
| A1 TOCTOU in `finalize()` fallback | Fixed | One atomic no-replace move per candidate name (`atomicwrites::move_atomic`, already a dependency: `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`); a name held by a file, directory, link or junction is skipped, never replaced or followed; no fallback | `finalize_skips_names_held_by_files_and_directories`, `concurrent_finalization_never_overwrites` (16 threads, one name, pre-existing file survives) |
| A2 Android pipeline hangs and lost failures | Fixed | Failures recorded in an `AtomicReference`, never queued; every queue wait is a 200 ms slice that rechecks cancellation, the recorded failure and worker liveness; daemon workers, interrupted and joined for at most 2 s; runtime provider errors end the transfer | 5 new `FileStreamTest` cases. Against the old `FileStream.kt` 3 of them fail (two 10 s timeouts: storage failure with 200 empty files, reader failure behind a full queue; one commit after cancellation); all 12 pass with the fix |
| A3 Finalize after cancellation | Fixed (Rust and Android) | Workers check cancellation for every chunk taken from the queue and immediately before the move/commit. Completion boundary: a file is delivered once it passed that check and the move/commit returned; it is then kept and reported | Rust `files::stream::tests` (3 deterministic channel-driven tests), Kotlin `cancellation after a commit keeps that file and discards the rest` |
| A4 MediaStore `update()` result ignored | Fixed | `commit()` requires exactly 1 updated row, else throws; the stream then discards the pending entry; only published URIs are reported | Code review and app build; no device test forces `update()` to fail |
| A5 Clipboard apply races | Fixed | PC: new `Engine::clipboard_text_to_apply` (waiting, newest incoming, device connected, permission in effect) checked after the setting is re-read, right before the write; a failed write shows the manual-copy toast. Android: copy revalidates receive permission and expiry, automatic copy also transfer id, session generation and the auto-copy setting; the write rechecks the current transfer on the main thread; state is updated with `compareAndSet`; `applied` goes only to the arrival session; a failed automatic write shows the Copy notification | `tests/features.rs` (applied once, unknown id, older waiting text refused); Android build and unit tests. Loop prevention unchanged |
| A6 Executable denylist | Fixed | `DIRECT_OPEN` allowlist (images, audio, video, PDF, txt/log/csv); Open hidden for other types, Show in folder always available. Mark of the Web (`Zone.Identifier`, ZoneId=3) written to the partial file before the move, best effort | `collisions_never_overwrite_existing_files` asserts the stream on NTFS |
| A7 Ready fallback bound to window | Fixed | Window generation counter; the fallback acts only on the generation that started it | `ready_fallback_acts_only_on_its_own_window` |
| A7 Handle growth | Remaining (minor) | Not root-caused; growth is outside OpenLink's own handles as far as visible (threads and memory flat) | 50 cycles (`scripts/window-cycles.ps1`): handles 383 → 429 (≈ 1 per open), threads 26 → 21, commit 6.8–8.9 MB, 0 WebView2 processes after every close, emulator connection kept (1 established TCP connection throughout), reopen 352 ms – 3.4 s. Tray afterwards: 5.7 MB private working set, 8.2 MB commit |

Verification runs (all on this PC, synthetic data):

| Check | Result |
|---|---|
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo test --workspace --all-features` | all passed (core lib 55, file_stream 12, features 12, …) |
| `gradlew :core:test :app:assembleDebug :app:assembleRelease`, `:app:testDebugUnitTest` | exit 0; release APK 4,101,449 bytes (unsigned) |
| `scripts\interop.ps1` | PASSED |
| `npm run typecheck`; `npm run tauri build` | clean; `OpenLink_0.1.0_x64-setup.exe` 4.57 MiB |
| Loopback benchmark (`loopback_throughput`, release) | 1 GiB phone→PC 2.67 s (384 MiB/s), PC→phone 2.92 s (351 MiB/s); before 3.06 / 2.90 s |
| Emulator end-to-end (`files` scenario, new release exe and debug APK) | 1 MiB and 100 MiB both directions completed, SHA-256 equal on both ends. 100 MiB: phone→PC 166–170 s (0.6 MiB/s), PC→phone 84 s (1.2 MiB/s); clipboard answered in 94–272 ms during transfers |
| Raw TCP emulator→PC (`nc`, same session) | 0.70 MiB/s (1.52 MiB/s when measured for M4.3). OpenLink reaches about 86 % of today's ceiling, as before (80–90 %), so the lower numbers come from the emulator network path |

Not verified in this session: clipboard, toast activation and incoming file offers while the window is released (the emulator's *Send to this PC* permission is off and was left unchanged); A4 with a real `update()` failure; physical phone; the new CI jobs (added, not run). One observation: an instance started with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` after Playwright had attached did not recreate its window on a second launch; a normally started instance reopened every time (52 reopens). Not investigated further (test harness only).

## M5.2 — Responsive layout, collapsible sidebar, concise copy, README

### Checklist

- [x] Responsive content: Overview moves Features beside the device above ~1040 px of content (container query); split panes (Devices, Notifications, Clipboard) scale their list column (`clamp`) and center detail content at a readable width; Files and Settings center at 1120 / 720 px; empty states centered; page headers wrap at the minimum window size
- [x] Collapsible sidebar (60 px): toggle next to the logo, Ctrl+B (ignored in text fields), tooltips with shortcuts for every destination, badges and active indicator kept, search and status adapt; stored with the session in `localStorage`, so it survives window release, tray reopen and restart; 160 ms column transition, off with reduced motion
- [x] Sidebar footer: several connected phones show "N devices connected" instead of the first phone's name; one phone shows its name and battery
- [x] Friendly names: manufacturer capitalization table and retail names for the tested models (`sdk_gphone*` → Android Emulator, `SM-A266*` → Galaxy A26 5G) when the phone reports only its model; raw model stays in Device details
- [x] Shorter UI copy on both apps ("6 files received 2 min ago", "20 unread", "Copied 2 min ago"); permission, privacy, clipboard-limit and destructive-action texts kept. Files header shows `Downloads\OpenLink` with the full path as tooltip
- [x] README rewritten with sanitized screenshots in `docs/assets` (emulator only; address, device ID and other paired phones removed by `scripts/layout-check.mjs --readme`)

### Verification, 2026-12-24

| Check | Result |
|---|---|
| `npx tsc --noEmit` (desktop) | clean |
| `node scripts/layout-check.mjs` (760×520, 1040×680, 1920×1032, 1280×688 at 150 %; expanded and collapsed; dark and light; all six pages) | first run: Files header overflowed at 760×520 expanded; after the fix, no horizontal overflow or clipped controls |
| Collapse, close to tray (WebView2 destroyed, DevTools port gone), reopen by second launch | sidebar still collapsed, session stored |
| `gradlew :app:testDebugUnitTest :app:assembleRelease` | exit 0; release APK 4,085,065 bytes |
| `npm run tauri build` | `OpenLink_0.1.0_x64-setup.exe` 4.57 MiB |

Not repeated: memory and transfer benchmarks (no backend or window lifecycle changes), Rust tests (no Rust changes), physical-phone checks. The new build was not installed over the existing one.

## M5.1 — Refinement, background memory and release builds

### Checklist

- [x] Tray mode releases the window and all WebView2 processes; the Rust process keeps every connection and feature (D-27)
- [x] Window recreation from tray, second launch, toast click and drop; show when the page is ready; restored page, section, selected device, theme, window position and size (validated against connected monitors)
- [x] Settings › General: *Release the window in the tray* (default on), *Start with Windows* (opt-in, HKCU `Run`, `--minimized`)
- [x] No UI events are serialized while no window exists
- [x] New OpenLink mark (phone and PC screen overlapping, the overlap is the link): Windows icons and installer, tray, sidebar, Android adaptive and monochrome launcher icon, status-bar icon; source `apps/desktop/src-tauri/icons/source.svg`
- [x] Overview: Features section with real quick actions (Send files, Send clipboard, only when allowed and connected; Manage device) and a Files summary line
- [x] Files: file-type icons from the name only, direction badge, "Checking integrity" once every byte arrived and until the SHA-256 check passed, fixed header spacing and wrapping
- [x] Command palette: shortcut hints rendered consistently as key caps; 120 ms page fade (off with reduced motion)
- [x] Android release: R8 + resource shrinking (D-28); unused `motion` npm dependency removed
- [ ] Android visual refinement beyond the new icon (not started; the existing Compose theme already uses the OpenLink tokens)
- [ ] Discovered-PC list and Android diagnostics screen (not started)

### Measurements, 2026-12-24

Windows 11, Intel Core 5 210H, WebView2 159. `scripts\measure-desktop.ps1` counts openlink.exe and only the WebView2 processes it started (parent chain). Private working set and commit are per-process private memory; working set (WS) includes shared pages and is shown only for comparison with older numbers.

| Condition | Before (M4.3 build) | After |
|---|---|---|
| Tray, phone connected: total private WS / commit | 100.6 MB / 319 MB (openlink 7.5 / 16.9, WebView2 ×6 93.1 / 302) | **5.0 MB / 6.6 MB** (openlink only, WebView2 ×0) |
| Tray: summed WS | 485 MB (69 + 416) | 32.6 MB |
| Tray: CPU over 30 s | 31 ms (16 + 15) | 16–124 ms (two runs; the higher one included a reconnecting phone) |
| Window visible, idle: total private WS / commit | 86.3 MB / 217 MB | 82.5 MB / 220 MB |
| Window visible: CPU over 20 s | 204 ms | 109 ms |
| Threads (openlink.exe, tray) | 27 | 21–22 |
| Startup to titled window, warm (same binary run twice) | 637 ms (window shown before content) | 508–511 ms (shown after first render) |
| Startup, first run after install or rebuild | 2.5 s | 4.1–6.0 s (not cold-cache controlled; includes WebView2 start) |
| Reopen from tray (second launch until window visible) | window was only hidden | 451 ms – 1.2 s (new WebView2 started) |
| 10 close/reopen cycles (tray after each) | — | commit 7.0–8.0 MB, threads 20, 0 WebView2 processes, handles 352 → 363, connections kept |
| `openlink.exe` / installer | 18.75 MB / 4.76 MB | 18.88 MB / 4.79 MB |
| Frontend JS / CSS | 491 KB / 39.6 KB | 505 KB / 40.6 KB (new Overview, Files and settings code) |
| Android release APK | 33.6 MB (no shrinking) | **4.1 MB** (R8) |
| Android debug APK | — | 43.4 MB |
| Android release on emulator, PSS after start | — | 22.5 MB |

Not measured in this phase: file-transfer throughput (the transport did not change; previous loopback and emulator numbers stand), physical Wi-Fi throughput, Android memory on the phone, high-DPI and minimum-size screenshots.

### Verified, 2026-12-24

- Release build, window destroyed in the tray: the physical Galaxy A26 and the emulator stayed connected through 10 close/reopen cycles; one openlink.exe; no WebView2 process left after closing.
- Automatic PC → phone clipboard with no window: a synthetic `Set-Clipboard` text reached the emulator (its "Text from your PC" notification appeared). Auto-send was turned on for the emulator only.
- R8 release APK (signed locally with the debug key) on the API 37 emulator: starts, loads the Keystore identity, connects over TLS 1.3 to the PC, receives clipboard text; no crash in `logcat -b crash`.
- Screenshots of the release build (`apps/desktop/scripts/ui-shots.mjs`, output in `target/ui/`, not committed): Overview, Devices, Files and Settings in dark and light, focus ring, palette. Notifications and Clipboard pages were not captured because they would show the owner's real content.

Not verified: clicking a Windows toast while the window is released (code path shared with the second-launch path, which was verified), incoming file offers and pairing started while the window is released, the minimum window size and 150 % scaling after the changes, the Android app in light theme after the icon change.

### M5.1 checks on the physical phone (owner)

1. Close OpenLink to the tray, then: a phone notification raises a Windows toast; clicking it opens OpenLink on that notification.
2. Copy text on the PC with automatic sending on: it reaches the phone while the window is closed.
3. Send a file from the phone while the window is closed: the toast appears; opening OpenLink shows the offer.
4. Settings › General › Start with Windows, sign out and in: OpenLink starts in the tray.
5. Galaxy A26 launcher: the new icon in light and dark mode, and in themed-icons mode.
### Recorded results, 2026-12-24 (M5.1)

| Command | Exit | Result |
|---|---|---|
| `cargo fmt --all --check` | 0 | clean |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | no warnings |
| `cargo test --workspace --all-features` | 0 | 181 passed (180 + window-bounds test), 0 failed, 2 ignored |
| `npx tsc --noEmit` (desktop) | 0 | clean |
| `gradlew :core:test` | 0 | 47/47 (`:core` unchanged) |
| `gradlew :app:assembleDebug :app:assembleRelease` | 0 | debug 43.4 MB, release (R8, unsigned) 4.1 MB |
| `scripts\interop.ps1` | 0 | passed |
| `npm run tauri build` | 0 | `OpenLink_0.1.0_x64-setup.exe` 4.57 MiB, installed over the previous build with `/S` |

### M5.1 checkpoints

- `22fc6f9` window lifecycle, memory saver, launch at sign-in, measurement scripts
- `5bc9663` branding, Overview, Files and palette refinements, Android R8
- docs: this file and D-27, D-28
## M4.3 — File transfer (emulator and loopback verified; physical phone pending)

### Checklist

- [x] Protocol §11.7: `file_offer`, `file_response`, `file_cancel` (capability `files`), `feature_state.files_send/files_receive` (optional, absent = false), `openlink-file/1` data connection, header, per-file SHA-256 trailer, confirmation byte; 27 new message fixtures, 11 valid and 16 invalid (`scripts/gen-m4-fixtures.mjs`), and a shared data-stream fixture used by Rust and Kotlin
- [x] Rust core: third TLS server configuration (trusted fingerprints only), separate connection limit (8), PC-issued single-use token bound to device and transfer, per-device transfer table with deadlines (120 s decision, 150 s answer, 30 s connect, 30 s stall), revocation, unpairing and session end cancel; pipelined stream (blocking I/O + SHA-256 worker, four reusable 1 MiB buffers), exclusive partial files, `set_len` reservation, `sync_all`, no-replace finalization, name sanitization (proptest)
- [x] Desktop: Files page (sidebar, Ctrl+5), compact drop zone with native drag and drop, native multi-file picker (Ctrl+O), destination device choice for drops, approval, progress, speed, time left, cancel, completed and failed states, Open and Show in folder (programs and scripts never opened), download folder setting (native folder picker; the web view cannot set the path), toast for incoming offers, palette actions, per-device permissions in Settings › Files
- [x] Android: Files screen, Storage Access Framework multi-select, Share › Send files to PC (single and multiple), incoming approval in the app and from the notification, progress notification, speed and time left, cancel, Open through `ACTION_VIEW`, Download/OpenLink through MediaStore (no storage permission), transfers run under the existing `connectedDevice` foreground service
- [x] Documentation: specification §11.7, D-12 accepted, D-26, THREAT_MODEL T27, ARCHITECTURE §14, README
- [ ] Physical phone over Wi-Fi (owner)

### Recorded results, 2026-12-24 (M4.3)

| Command | Exit | Result |
|---|---|---|
| `cargo fmt --all --check` | 0 | clean |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | no warnings |
| `cargo test --workspace --all-features` | 0 | 180 passed, 0 failed, 2 ignored (benchmark, real Windows clipboard) |
| `npx tsc --noEmit` (desktop) | 0 | clean |
| `gradlew :core:test --rerun-tasks :app:assembleDebug :app:assembleRelease` | 0 | `:core` 47/47; debug and release APKs built |
| `scripts\interop.ps1` | 0 | Rust dev server + Kotlin JVM interop passed |
| `npm run tauri build` | 0 | `OpenLink_0.1.0_x64-setup.exe` (4.54 MiB), installed over the previous build |
| UI scenario `android` (pairing) then `files` on the API 37 emulator | 0 | every check passed (below) |

New focused tests: `files::names` (traversal, absolute and UNC paths, ADS, device names, bidi overrides, trailing dots, Unicode, length; proptest), `files::book` (sanitized offers, replayed offer ids, token and permission checks, single-use claims, deadlines, per-direction revocation, bounds), `tests/file_stream.rs` (multiple files with empty and Unicode names, 64 MiB through a 64 KiB pipe with fixed buffers, collisions never overwrite, SHA-256 mismatch, truncation, missing confirmation, cancellation deletes the partial file, modified source, shared fixture), `tests/files.rs` over real TLS (both directions, hostile names, replayed token refused, unauthorized offer, untrusted identity refused at the handshake, wrong token, revocation during a transfer, clipboard answered during a transfer), Kotlin `FileStreamTest` (both directions, digest mismatch, truncation, source shorter or longer, missing confirmation, cancellation, shared fixture, names).

### Performance

Measured, not estimated. "Loopback" and "emulator" are not Wi-Fi results; nothing was measured on the physical phone or over Wi-Fi.

**Loopback, real TLS 1.3, release build** (`cargo test --release -p openlink-core --test files -- --ignored --nocapture`; engine on one side, the crate's own client as the phone; Intel Core 5 210H, NVMe; includes writing, `sync_all` and finalizing on the receiver):

| Size | Phone → PC | PC → phone |
|---|---|---|
| 1 MiB | 0.023 s (44 MiB/s, dominated by setup) | 0.028 s (36 MiB/s) |
| 100 MiB | 0.404 s (248 MiB/s) | 0.423 s (236 MiB/s) |
| 1 GiB | 3.06 s (335 MiB/s) | 2.90 s (353 MiB/s) |

So the PC side can stream about 2.7 Gbit/s including TLS, hashing on both ends and disk writes, well above any Wi-Fi link; on a LAN the network sets the limit.

**API 37 emulator against the installed release app** (`files` scenario; emulator traffic goes through QEMU's user-mode network to 10.0.2.2):

| Size | Phone → PC | PC → phone | SHA-256 |
|---|---|---|---|
| 1 MiB | 0.87 s | 0.33 s | equal on both ends (PC: `Get-FileHash`, phone: `MessageDigest` over the MediaStore file) |
| 100 MiB | 74–78 s (1.3 MiB/s) | 48–49 s (2.0 MiB/s) | equal |
| 1 GiB | 831 s (1.2 MiB/s) | 611 s (1.7 MiB/s) | equal |

Bottleneck identified before adding complexity: the emulator's network path. Raw TCP through the same path without TLS or OpenLink (`nc` in the emulator, .NET socket on the PC) moved 1.52 MiB/s emulator → PC and 2.19 MiB/s PC → emulator, and receiving 48 MiB with plain `nc` cost 10.7 s of system CPU in the guest. OpenLink reaches 80–90 % of that ceiling. The high phone CPU while receiving (587 s for 1 GiB, mostly in the thread reading the socket) follows the same pattern as plain `nc` (kernel time for the emulated network), so it is an emulator property, not a measurement of a real phone.

Resources (same runs): PC working set 74–79 MiB during 1 GiB transfers (75 MiB before), so memory does not grow with file size; PC CPU 11.3 s over 611 s sending 1 GiB, 63 s over 831 s receiving 1 GiB at 1.2 MiB/s (many small reads at this slow rate; at loopback speed the whole 1 GiB takes 3 s of wall time); phone PSS 88–105 MB, Java heap 6–19 MB. Control session while a transfer saturates the path: clipboard text answered in 78–184 ms on the emulator (100 MiB and 1 GiB runs) and in under 2 s on loopback (asserted by `tests/files.rs`).

### Limitations and what was not verified

- No measurement on the physical phone or over Wi-Fi. Expect the Wi-Fi link, not the software, to set the speed; this has to be confirmed on the A26.
- Interrupted transfers are not resumed: partial files are deleted and the user sends again (D-26). The session ending (Wi-Fi drop, PC quit) cancels transfers in flight.
- Android sources must report their size (OpenableColumns or a file descriptor). Streams without a known length (some cloud providers, pipes) are refused with an explanation.
- Folders are not sent (dropped folders are skipped and counted). At most 64 files per transfer.
- The PC checks free space by reserving each file's size before writing (`set_len`), not the whole transfer up front; a transfer of several files can therefore fail on a later file with "Not enough free space" (earlier verified files stay). The phone checks free space for the whole offer before accepting.
- Drag and drop: native Windows drops onto the window; dragging within the web page is disabled (`dragDropEnabled`). Drag-and-drop itself was not exercised by the automated run (the picker was); the drop path shares the same engine command.
- Finalization on any file system is one atomic no-replace move (`MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`); on a file system that cannot do it, the file fails instead of falling back to check-then-rename (2026-12-24 stabilization, A1).
- The end-to-end run drives the native picker with a test helper (`apps/desktop/scripts/ui-scenarios/pick-file.ps1`, Win32 messages). Running `files.mjs` needs the emulator screen awake; the script now wakes it.
- During this work the running desktop app was stopped and replaced by the new installer twice; it now runs the new build. The emulator was paired again (its earlier pairing had been wiped).

### M4.3 checks on the physical phone (owner)

1. Install the new desktop installer and `adb install -r apps\android\app\build\outputs\apk\debug\app-debug.apk` (or the release APK).
2. On the PC: Files › Turn on file transfer (or Settings › Files). On the phone: OpenLink › Files › turn on both switches.
3. Phone → PC: Send files, pick a large video (1 GB or more); accept on the PC; note the speed shown and the time; open it with Open.
4. PC → phone: drag a large file onto the PC window, choose the phone, Send; accept on the phone (notification Accept works too); open it on the phone.
5. Share › Send files to PC from the Gallery with several photos.
6. Cancel a transfer on each side; turn off receiving during a transfer; check that no partial file remains (`Downloads\OpenLink` on the PC, `Download/OpenLink` on the phone).
7. Report the speeds together with the Wi-Fi standard and band (for example Wi-Fi 6, 5 GHz) and whether both devices were on the same access point.

### M4.3 checkpoints

- `fc0af1d` feat(protocol,core): M4.3 file transfer protocol and engine
- `de3ecfe` feat(desktop,android): M4.3 file transfer in both apps (application integration, end-to-end scenario, documentation)
## M4.1 + M4.2 — Notifications and clipboard (emulator verified; physical phone pending)

### Physical phone: first real connection (owner, reported at the start of M4)

Reported by the owner; the agent did not observe it. The Samsung Galaxy A26 (SM-A266B, Android 17, API 37) paired with and connected to the Windows app. The desktop showed the phone's real device name, model SM-A266B, "Android 17, API 37", the battery percentage, "Charging via USB" and Connected. This verifies on hardware: QR pairing with the camera, the trusted TLS session, `device_info` and `battery`. It does **not** verify: NSD discovery over Wi-Fi without a known address, long-duration Doze, Samsung app sleeping, reconnection after Wi-Fi loss, the remaining M3 acceptance checks.

### M4.1 + M4.2 checklist

- [x] Phase A: protocol §11.4–§11.6 (`feature_state`, `notification_*`, `clipboard_*`), Rust and Kotlin codecs, 58 shared fixtures (20 valid, 38 invalid) (`scripts/gen-m4-fixtures.mjs`), per-device permissions in the PC trust store (default off, M3 stores migrate to off), effective access from both endpoints, gated session sends that revocation cancels, dropped-feature-event counter with resync, engine notification store, icon cache (full PNG decode), clipboard book (acks, replay, retention)
- [x] Phase B, Android: notification listener, hub and extractor (title, text, app label and icon through `PackageManager` then the `android.appInfo` extra; no `QUERY_ALL_PACKAGES`), visibility rule (the more private of the app's and the user's lock-screen choice; secret never sent; private redacted unless allowed), app filter (all except / only selected), dismissal from the PC, gated sends that revocation cancels, Notifications and Clipboard screens, share target (`ShareActivity`, single instance, new shares through `onNewIntent`), "Text from your PC" notification with a Copy action, optional automatic copy, optional sending of copies while OpenLink is on screen, `:core` feature logic (`PhonePolicy`, `NotificationText`, `ClipboardLedger`)
- [x] Phase B/C, desktop: Win32 clipboard module `clipboard_win.rs` (the crate's only `unsafe`, D-25), WinRT toasts with privacy defaults (app name only; click opens the Notifications page), feature bridge, 12 IPC commands, toast and clipboard settings, bounded in-memory clipboard history (off by default)
- [x] Phase C, loop prevention and replay: transfer ids remembered across sessions, sequence reset per session, OpenLink's own clipboard writes not sent back (end-to-end check below)
- [x] Phase D: desktop Notifications and Clipboard pages, sidebar entries with unseen badge, Overview summaries, Settings (Notifications, Clipboard, per-device permissions), palette actions and Ctrl+1–4 / Ctrl+, shortcuts; documentation (D-25, THREAT_MODEL T22–T26 and M4 review, ARCHITECTURE §13, specification §11.4–§11.6, README); end-to-end runs; installer and APKs
- [ ] Physical phone (owner): see "M4 checks on the physical phone" below

### M4 security model (review summary)

- Three conditions must agree before any feature traffic: both capabilities negotiated in `hello`, the local per-device permission (off by default on both sides, migrated M3 stores are off), and the peer's `feature_state`. Trust alone grants nothing.
- Revocation: turning a permission off bumps a per-device epoch; queued gated sends from the old epoch are dropped before writing (Rust `SessionCommand::SendGated`, Kotlin `ClientSession.send(message, gate)`); the PC deletes the mirrored notifications (mirroring revoked) or that phone's clipboard entries of the revoked direction.
- Sessions never wait for UI consumers: feature events go through bounded channels; a dropped event increments a counter, which triggers a full resync snapshot.
- Limits from specification §11.4–§11.6 are checked before allocation; icons are decoded in full with memory limits (`png` 0.18) and their size and dimensions checked before they are stored in a bounded per-device cache; clipboard text above 64 KiB is refused, never truncated.
- Nothing from notifications or the clipboard is logged, written to disk or sent to third parties. Toasts show only the app name unless the user opts into previews.

### Recorded results, 2026-12-24 (M4)

| Command | Exit | Result |
|---|---|---|
| `cargo fmt --all --check` | 0 | clean |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | no warnings |
| `cargo test --workspace --all-features` | 0 | 158 passed, 0 failed, 1 ignored (core unit 43, control 5, engine 31, features 12, fixtures 7, load 6, server 6, session 24, desktop 3 + 1 ignored, spikes 21) |
| `cargo test -p openlink-desktop -- --ignored` (real Windows clipboard round trip) | 0 | 1 passed (run once, earlier in the session) |
| `gradlew :core:test --rerun-tasks :app:assembleDebug :app:assembleRelease :app:installDebug` | 0 | `:core` 40/40; both APKs built |
| `scripts\interop.ps1 -Android` | 0 | JVM `RustServerInteropTest` 6/6; instrumented `LoopbackInteropTest` 2/2 on the API 37 emulator (end-to-end and spike tests skip themselves without their arguments) |
| `npx tsc --noEmit` (desktop) | 0 | clean |
| `scripts\android-screens.ps1` | 0 | screens in dark and light; text shared through the share target reached the PC (`get_features`: incoming, origin `share`, state `waiting`) and the phone showed "On the PC, waiting to be copied" |
| UI scenario `android` (pairing, final build) | 0 | 6/6 |
| Release `openlink.exe` idle, two phones connected | n/a | 30.9 MB working set (6.2 MB private), 47 ms CPU over 30 s; WebView2 6 processes, 354.1 MB working set in total |

`interop.ps1 -Android` runs `connectedDebugAndroidTest`, which uninstalls the app and its test APK from the emulator afterwards (AGP behavior), so the emulator's OpenLink data (identity, trust, preferences) is lost and it has to be paired again.

### End-to-end on the API 37 emulator against the installed release app

Scripts: `apps/desktop/scripts/ui-scenarios/android.mjs` (pairing) and `features.mjs` (driven over the WebView2 debugging port), phone side `FeaturesEndToEndTest` (cued through logcat tag `OpenLinkE2E`). All texts are synthetic. The scenario writes to the Windows clipboard.

Checks of the `features` scenario: defaults off on both sides; private notifications redacted by default; a real notification posted on the phone appears on the PC, updates and removals follow; a Windows toast is recorded in the toast history; dismissing on the PC removes it on the phone; phone → PC text arrives byte-identical and is applied; PC → phone text arrives byte-identical and is copied; automatic sending sends exactly once and OpenLink's own write does not loop back; history search and Clear history; revoking mirroring deletes the PC's copies and stops the phone.

| Run | Result |
|---|---|
| Installer build before the final UI fixes (earlier on 2026-12-24) | 20/20 checks passed |
| Final build (device-name disambiguation, share-target and theme fixes) | the first 10 checks (all notification checks, toast 27 → 28) passed. The clipboard checks could not run: every clipboard access on the PC failed (`OpenClipboard` error 5, `CLIPBRD_E_CANT_OPEN`) for every process, also with OpenLink and the emulator stopped. LogonUI.exe was running, so the session was most likely locked; Windows denies clipboard access while the workstation is locked. They passed in the 20/20 run; the clipboard code (`clipboard_win.rs`, bridge, core) has not changed since. Rerun `node scripts/ui-check.mjs ../../target/ui/features-e2e features` (after the `android` scenario) with the session unlocked |

### Limitations and what was not verified

- Physical phone: nothing in M4 has run on the Galaxy A26 yet. Unverified there: notification access with "Allow restricted settings" for the sideloaded APK, Samsung app labels and icons, One UI notification styles, OTP redaction by Android 15+, clipboard confirmation toast, Doze and app sleeping with mirroring on.
- Toasts: entries were confirmed in Windows' toast history; the banners themselves were not observed on screen (Do not disturb may have been on). Debug builds use the PowerShell AUMID, release builds `io.github.hellcatxyz.openlink`.
- Tray, close-to-tray, minimum window size and 150%/200% DPI are still verified only through code paths (M3 limitation).
- Inline replies, notification actions, images and files are not part of M4.1/M4.2.
- During this work the running desktop app was restarted from the new installer (the previous process was stopped to install it).
- The PC's trust list now also holds an older identity of the emulator (`MBxMpvZw`, from before the app was reinstalled; same name, so pages show the start of the ID). It can be removed with Forget on the Devices page. The emulator app's own preferences were reset by the reinstall (its theme is back to System).

### M4 checks on the physical phone (owner)

1. Install the new APK on the A26 (`adb install -r apps\android\app\build\outputs\apk\debug\app-debug.apk`) and the new desktop installer.
2. Phone › Notifications › Manage in Android settings. If Android blocks it, App info › ⋮ › Allow restricted settings, then grant notification access.
3. Turn on Share notifications on the phone and Receive on the PC (Settings › Notifications). Post a message in any app: it should appear on the PC with the right app name and icon; dismiss it on the PC with "Allow dismissing" on.
4. Clipboard: turn on both directions; share text from a browser (Share › OpenLink), and send text from the PC Clipboard page; check the Copy action on the phone.
5. Leave mirroring on with the screen off for an hour; note missed or late notifications.


## Previous phase

- **Phase:** combined M2 + M3 on `feat/m2-secure-connectivity`. M1 and M1.1 complete. M2.1 spikes complete; S1 verified on the physical Samsung Galaxy A26 (2026-12-23).
- **Code:** `openlink-core` now contains the production TLS transport, identity, trust store, pairing, mDNS advertiser and PC engine; `apps/desktop` (Tauri 2) and the Compose app in `apps/android/app` exist (M3 phase A). The engine is not yet wired into either application.
- **Git:** phase A `3a84bc2`; security corrections in the next checkpoint. No pushes.
- **Next step:** see "M2 + M3 checklist" below.

## M2 + M3 — Secure connectivity and application foundations (in progress)

### Physical S1 run (owner, Samsung Galaxy A26 SM-A266B, Android 17, API 37)

Report `target/spikes/s1-20261223-180357.log` (local). Run by the owner; the agent read the log.

| Check | Result |
|---|---|
| Keystore ECDSA P-256 key security level | `tee` (hardware-backed); `getEncoded()` and `getFormat()` return null (not exportable through the API) |
| StrongBox | Unavailable (`StrongBoxUnavailableException`) |
| Key digests `SHA256` only | Client authentication fails |
| Key digests `NONE` and `SHA256+NONE` | Handshake succeeds, `close_notify` received |
| Negotiated | TLS 1.3, `TLS_AES_128_GCM_SHA256`, ALPN `openlink/1`; rustls chose secp384r1 after a HelloRetryRequest |
| Enrollment, then trusted session (hello, close) | Accepted |
| Unknown client identity | `access_denied` |
| Wrong server pin | Rejected by the phone |
| No client certificate | `certificate_required` |
| Trusted certificate without its key | `decrypt_error` (BadSignature on the PC) |
| Two-certificate chain | Rejected (ChainTooLong) |
| Impostor server with the pinned certificate | Rejected (BAD_SIGNATURE on the phone) |
| TLS 1.2-only client | `protocol_version` |
| `openlink-pair/1` while the window is open | Accepted |
| `openlink/1` from an unknown key while the window is open | `access_denied` |

Still unverified on hardware: Wi-Fi discovery (NSD), real Doze with CPU suspend, Samsung app sleeping, Wi-Fi loss and roaming.

### Review findings (independent static review), 2026-12-24

| # | Finding | Verdict | Fix and evidence |
|---|---|---|---|
| A1 | `unpair` travelled through the lossy event channel; the supervisor's unbiased `select!` could see `Closed` before the queued `unpair` | Confirmed: explains the intermittent `unpair_from_the_phone_removes_trust` failure (unpair then goodbye) | `unpair` is now a control signal: a `watch` flag plus a hook that revokes in memory inside the session task before the next frame is read. `tests/control.rs` (full unread event channel, unpair+goodbye x20), engine tests for unpair+goodbye x10, reconnect after unpair, unpair during replacement, shutdown right after unpair, removal after restart. Stale `unpair` from an older pairing is ignored (per-device trust generation) |
| A2 | Async trust writes: an addition in flight could re-insert a device the user removed meanwhile; any successful write cleared "removal not saved"; one task per scheduled save | Confirmed by reading the code (re-pair + forget race) | Every trust mutation bumps a version under the state lock; writes record the version they persisted and clear only flags for that version; additions are dropped (and the store rewritten) if the device was removed during the write; at most one queued background save. Tests `removal_during_a_trust_write_wins_over_the_addition`, `an_older_write_does_not_clear_a_newer_removal_flag` with a blockable, failing persistence |
| A3 | `decide_pairing(accept)` applied to whatever request was pending; expiry during the trust write showed "Expired" for a pairing that succeeded | Confirmed | Decisions carry the request id from the snapshot and are refused when stale, replaced, expired, past the decision deadline or cancelled; an accepted request whose write is in flight completes; UI deadline and enforced deadline come from the same instant. Tests `stale_expired_cancelled_and_replaced_decisions_are_refused`, `decision_after_the_deadline_is_refused`, `cancelling_while_the_accepted_trust_is_written_completes_the_pairing` |
| A4 | Snapshots built under the lock and published after it: concurrent publishers could publish out of order | Confirmed by construction | Snapshot `revision` assigned under the lock; `publish_ordered` refuses older revisions. Unit test `older_snapshot_never_replaces_newer` |
| A5 | Trust store used `std::fs::rename` (no `MOVEFILE_WRITE_THROUGH`), contrary to §9.1 | Confirmed | `atomicwrites` 0.4.4 (MIT): temp file in the same directory, `sync_all`, `MoveFileExW(REPLACE_EXISTING | WRITE_THROUGH)`. Damaged store is moved aside and reported (test); identity errors are returned, never replaced (unit tests) |
| A6 | Specification still described pairing on `openlink/1` | Confirmed | Spec §2.1, §5 step 6, §6.1, §6.3, §8.5, §9, §9.1, §10 and new §11.2/§11.3 updated with the S1 decisions; fixtures for every new message and a pairing proof/SAS vector computed independently with .NET HMACSHA256/SHA256 |

### M2 + M3 checklist

- [x] Production TLS (`transport/tls.rs`): TLS 1.3 only, separate ALPN verifiers chosen from the ClientHello, single certificate, SPKI pin, `CertificateVerify` checked by rustls, ALPN re-checked, no tickets, no early data, client resumption disabled, bounded handshake
- [x] Identity type with load-or-create that never regenerates on storage errors (`identity.rs`); Windows Credential Manager store not yet wired
- [x] Trust store with atomic write-through replace and damaged-store recovery (`trust.rs`)
- [x] Pairing proof, SAS, QR payload (`pairing/`), Rust phone-side client for tests and CLI
- [x] PC engine: listener with port fallback, limits (16 total, 8 handshaking, 4 pairing), pairing window, request-bound decisions, registry with re-check, replacement, revocation, unpair, device info and battery, ordered snapshots, mDNS advertiser
- [x] Protocol messages `pair_*`, `unpair`, `device_info`, `battery`, goodbye `disconnected`, in Rust and Kotlin with shared fixtures
- [x] Desktop: Credential Manager key store, engine in the Tauri backend, typed IPC (engine view event, pairing, rename, disconnect, forget, network category), pairing dialog with QR and request-bound decisions, devices split pane, connected overview, settings Connection/Devices/Privacy, palette actions, tray status and "Pair a device", graceful Quit
- [x] Desktop end-to-end with the developer phone (`openlink-cli pair`/`phone`) against the running app, 2026-12-24: QR read from the rendered window and decoded with jsQR; same code on both sides (`827 451`); trust stored; battery 73% shown from the trusted session; Forget closes the phone session with `goodbye unpaired`; the revoked identity cannot reconnect. Script `apps/desktop/scripts/ui-scenarios/pairing.mjs`, screenshots `target/ui/e2e/` (local). Real Android phone: pending
- [x] Android: Keystore identity (P-256, SHA256+NONE, StrongBox when available, real security level shown), Conscrypt TLS 1.3 client in `:core` (pin, one certificate, ALPN checked, handshake timeout cleared), pairing client, ZXing/CameraX scanner (offline), AtomicFile trust repository, NSD discovery by `id`, last-known and manual addresses, backoff with jitter and network-change wake-up, `connectedDevice` foreground service with state notification, device info and event-driven battery (charging changes at once, level at most every 30 s), Disconnect/Connect, Forget with `unpair`, refusal after 3 `access_denied`
- [x] Android end-to-end on the API 37 emulator against the running desktop app, 2026-12-24: QR read from the desktop window and given to the app's real pairing path by `PairingEndToEndTest` (only the camera is bypassed); same code on both (`961 834`); PC accepted; phone stored trust and reconnected over `openlink/1` to 10.148.70.222:4716 (the PC's LAN address); desktop showed battery 100% and "Google sdk_gphone64_x86_64, Android 17, API 37" from the phone; session held 20 s. Script `apps/desktop/scripts/ui-scenarios/android.mjs`. Physical phone over Wi-Fi with the camera: pending
- [x] UI: onboarding and connected Overview (I1, I2), Devices split pane (I3), pairing dialog (I4), sidebar status and inset focus rings (I5), Settings Connection/Devices/Privacy (I6), palette actions (I7); Android Home, scanner, pairing, manual address, settings. Screenshots of the real apps in `target/ui/` (local)
- [x] Packaging: `target/release/bundle/nsis/OpenLink_0.1.0_x64-setup.exe` (4.12 MiB, unsigned); `apps/android/app/build/outputs/apk/release/app-release-unsigned.apk` (unsigned, R8 off; release manifest has no spike components)
- [ ] I8 branding pass (icon is the phase A mark), desktop "launch at sign-in" (not implemented, so not offered), persistent window size
- [ ] Physical phone: camera pairing over Wi-Fi, NSD discovery on a real LAN, Samsung background behavior and Doze over hours, Wi-Fi loss and roaming, hotspot
- [ ] Windows: tray menu and close-to-tray verified by hand only through code paths exercised in dev runs; minimum-size and 150%/200% DPI screenshots pending

### Recorded results, 2026-12-24

| Command | Exit | Result |
|---|---|---|
| `cargo fmt --all --check` | 0 | clean (after `cargo fmt`) |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | no warnings |
| `cargo test --workspace --all-features` | 0 | 125 passed, 0 failed (core unit 25, control 3, engine 31, fixtures 7, load 6, server 6, session 24, desktop 2, spikes 21) |
| `gradlew :core:test --rerun-tasks` | 0 | 35 passed (29 previous + 6 pairing/QR/backoff) |
| `scripts\interop.ps1 -Android` | 0 | JVM 6/6; instrumented loopback interop on the API 37 emulator passed |
| `npx tsc --noEmit` (desktop) | 0 | clean |
| UI scenario `pairing` (CLI phone) | 0 | 6/6 checks, see above |
| UI scenario `android` (emulator) | 0 | 6/6 checks, see above |
| `npm run tauri build` | 0 | NSIS installer |
| `gradlew :app:assembleRelease` | 0 | unsigned APK |
| Release `openlink.exe` idle | n/a | 29.9 MB working set (5.5 MB private) for `openlink.exe`, 172 ms CPU over 30 s idle; WebView2 6 processes, 373.6 MB working set in total; port open 1.46 s after launch (11.5 s on the very first launch of the new binary) |

### Manual verification on the physical phone (owner)

1. Install: `& "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe" install -r apps\android\app\build\outputs\apk\debug\app-debug.apk` (or copy the APK to the phone).
2. Run the installer `target\release\bundle\nsis\OpenLink_0.1.0_x64-setup.exe`, start OpenLink, allow it on Private networks when Windows asks.
3. Phone and PC on the same Wi-Fi. On the PC: Pair a device. On the phone: allow local network, Pair with a PC, scan, compare codes, confirm on the PC.
4. Check on the PC: phone name, Samsung SM-A266B, Android 17, battery and charging state; unplug/plug the charger and watch it change.
5. Quit both apps, reopen: the phone reconnects without pairing.
6. Lock the phone for 30, 60 and 90+ minutes; note whether the PC shows it connected (heartbeat and Doze behavior).
7. On the PC: Forget the phone; the phone shows Not paired; pair again with a new code.
## M2.1 — Feasibility spikes (emulator and PC done; physical phone pending)

Experimental code is isolated: Rust in `spikes/` (workspace members, never shipped), Android in the `:app` **debug** source set and instrumented tests. Production crates and `:core` are unchanged unless noted.

| Spike | Question | Status |
|---|---|---|
| S1 | Can a non-exportable Android Keystore ECDSA P-256 key authenticate the phone to a rustls TLS 1.3 server with SPKI pinning in both directions, with `CertificateVerify` really checked, unauthorized/missing/wrong identities rejected, `close_notify` handled, and no plaintext fallback? Which key digests does Conscrypt need? Pairing: separate ALPN or pairing states? | **Emulator verified; physical phone pending.** All checks pass (`docs/spikes/S1-keystore-mutual-tls.md`). Findings: Keystore key needs digest `NONE` (with `SHA256`); Conscrypt `shutdownOutput()` sends FIN without `close_notify`; rustls picks secp384r1 with a HelloRetryRequest for Conscrypt. Recommended: separate pairing ALPN `openlink-pair/1` |
| S2 | Can `mdns-sd` advertise and browse on Windows next to the Windows mDNS responder (UDP 5353 shared), on the right interfaces, with cleanup on exit, and what do Windows Firewall and missing multicast do to it? | **PC side verified; phone discovery pending.** Coexists with `dnscache` in both directions (`docs/spikes/S2-windows-mdns.md`). Needs interface filtering (loopback and VMware adapters used by default), short TTLs (stale records after a crash), and a timeout-based fallback (no error without multicast). Windows DNS-SD API works but can only advertise the computer name. Keep mdns-sd |
| S3 | What does Android 17 require for a persistent LAN connection (`connectedDevice` foreground service, `ACCESS_LOCAL_NETWORK`), and what happens to the connection and phone-side heartbeat timers in background, screen lock, Doze, network changes and Samsung battery management? | **Emulator verified; physical phone pending (decides liveness).** Without `ACCESS_LOCAL_NETWORK`, LAN TCP times out silently (loopback is not gated). `connectedDevice` service kept 30 s pings through background, screen off, forced Doze and the restricted bucket; reconnect 49 ms after the network returned. The emulator does not suspend its CPU, so real Doze is untested (`docs/spikes/S3-android-background.md`) |

### M2.1 summary and proposals (awaiting owner approval)

**Unverified hardware requirements (physical Galaxy A26):** Keystore security level (TEE/StrongBox) and the digest result on Samsung's Keystore; NSD discovery of the PC over Wi-Fi (mdns-sd and Windows API advertisers); 30 s timer and socket survival in real deep Doze with the CPU suspended; Samsung app sleeping; real Wi-Fi loss/roaming; the `ACCESS_LOCAL_NETWORK` prompt. Procedure: `docs/spikes/S3-physical-phone-procedure.md`.

**Confirmed platform limitations:** Conscrypt signs `CertificateVerify` with `NONEwithECDSA` (Keystore key needs `DIGEST_NONE`); Conscrypt `shutdownOutput()` sends no `close_notify`; rustls completes handshakes without ALPN and chooses secp384r1 with a HelloRetryRequest for Conscrypt; `ACCESS_LOCAL_NETWORK` denial is a silent timeout, loopback is exempt; mdns-sd reports no error without multicast and uses loopback and virtual adapters by default; Windows DNS-SD only resolves the computer name; Windows Firewall requires the user's consent per executable and profile.

**Proposed specification changes** (not applied yet):
1. §8.5 and §2.1: replace the pairing states on `openlink/1` with a separate ALPN `openlink-pair/1`, selected from the ClientHello before certificate verification. Remove the rule allowing `pair_request` on a trusted connection. Pairing-only connections keep the §8.5 message rules and deadlines.
2. §5 step 6: on TLS, "close the write half" becomes: the PC sends `close_notify` and shuts down its write side; the phone does not half-close (Conscrypt cannot), it waits within the 2 s grace for the PC's `close_notify` and then closes, which sends its own `close_notify`. A missing `close_notify` after `goodbye` is a normal end; before `goodbye` it is a truncation.
3. §7: identity keys are generated with digests `SHA-256` and `NONE` (Android); `CertificateVerify` offers only `ecdsa_secp256r1_sha256`.
4. §10: advertise only on up, non-loopback, non-virtual interfaces with private IPv4 addresses; host name `openlink-<8 chars>.local`; PTR/SRV/TXT TTL 120 s; discovery timeout then last-known addresses.
5. §6.3: the TLS handshake timeout is a socket timeout that is cleared after the handshake.
6. §5.1 liveness: unchanged until the phone run.

**Recommended production approach:** rustls server with the spike's verifier design (pinned trust set, exactly one certificate, `verify_tls13_signature`, post-handshake ALPN check, register-time re-check), lazy acceptor for the pairing ALPN; Conscrypt client with a pinned `X509ExtendedTrustManager` and a Keystore-backed `X509KeyManager` injected into `:core`; mdns-sd with interface filtering; `connectedDevice` service with network-callback-driven reconnection; PC session replacement.

**M2.2 checklist (after approval):**
- [ ] Apply the specification changes above, with fixtures where the wire format changes (pairing messages, vectors for proof and SAS)
- [ ] `openlink-core`: `transport/tls` (configs, verifiers, acceptor with pairing ALPN, timeouts), `identity` (Credential Manager key, certificate regeneration), `trust` (atomic store, single owner, registry with revocation re-check, §9.1–9.3); failure-case tests for wrong fingerprint, bad proof, oversize input, timeout
- [ ] Session: TLS-aware close on both sides; `UnexpectedEof` after `goodbye` treated as a normal end
- [ ] `:core`: TLS client (`SSLSocket`, TLS 1.3, ALPN, pinned trust manager, injected key manager, `soTimeout` reset), reconnection policy with backoff and network triggers
- [ ] `:app`: Keystore identity (`SHA256`+`NONE`, StrongBox when available), `ACCESS_LOCAL_NETWORK` check and request flow, `connectedDevice` service
- [ ] Pairing (§8) on the pairing ALPN; unpairing and revocation (§9)
- [ ] Discovery: mdns-sd advertiser with interface filtering and TTLs; Android `NsdManager` resolution by `id`; last-known-address fallback
- [ ] PC session replacement; Windows network-profile detection and explanation
- [ ] Liveness policy decision from the phone run (§5.1, DECISIONS)
- [ ] `openlink-cli` pairing and diagnostics commands
- [ ] Remove `spikes/` and the debug spike code once production equivalents exist
## M1.1 — Reliability hardening (complete)

Source review of the issues reported by the independent static review. Each finding was checked against the code before changing it.

| # | Finding | Verdict | Status |
|---|---|---|---|
| 1a | Rust `run_session`: `PeerError` uses `send().await` inside the select arm. A peer that sends `error` messages to a session whose consumer stops reading fills the 32-slot channel, then the loop blocks: cancellation, deadlines, reads and socket cleanup all stop. | Confirmed | Fixed: lifecycle state on a `watch` channel, informational events via `try_send` (D-22). Tests `load::full_event_channel_does_not_stall_the_session`, `load::absent_consumers_do_not_affect_the_session` |
| 1b | Rust `run_session`: the final `Closed` send has no bound. With a full channel and a live receiver, the task never returns and keeps the socket open. | Confirmed | Fixed: the stream is dropped, then `Closed` is published on the `watch` channel. Test `load::closed_state_is_published_while_event_channel_is_full` |
| 1c | Rust `Established` uses `send().await`. It is the first event on a fresh channel, so it cannot block today, but only by an undocumented invariant. | Latent | Fixed with 1a: `Established` is state, not an event |
| 1d | Kotlin `ClientSession`: `PeerError` uses `send` from the actor. A full event channel blocks the actor, so close commands, ticks and frames queue forever and `close()` never returns. | Confirmed | Fixed: `state: StateFlow<SessionState>`, events via `trySend` (D-22). Test `SessionReliabilityTest.full event channel does not stall the session` |
| 1e | Kotlin `finish()`: `Closed` is dropped after the 2 s grace if the channel is full. The socket is closed and `awaitClosed()` works, but the event stream loses its terminal event. | Confirmed | Fixed: `Closed` is state. Test `closed state is published while the event channel is full` |
| 2a | Rust select loop is `biased` with frames polled before commands and the ping timer. While frames are continuously ready (buffered input), commands (including `Close`) and the client heartbeat are not polled. | Confirmed: `load::close_command_is_served_under_sustained_inbound_traffic` and `load::heartbeat_and_idle_deadline_under_sustained_inbound_traffic` failed on the M1 code | Fixed: cancellation, deadline, ping timer, then frames and commands in an unbiased inner `select!` (D-22) |
| 2b | Kotlin shared inbox: one FIFO channel; suspended senders (commands, ticks) are served in order. A tick or command waits behind at most 32 queued frames, so nothing starves. | Disproven for the inbox. The sustained-traffic test found a different timer defect, 2c | Test `heartbeat, idle deadline and close under sustained inbound traffic` |
| 2c | Kotlin timer: it sleeps until the `wakeAt` it read. After the hello it was sleeping toward the 2 s hello deadline, so the first heartbeat (due after 100 ms in the test) came only after 2 s. With default timing the first ping was late by up to 10 s minus the hello time. | Confirmed by the new test (first heartbeat at 1999 ms) | Fixed: the actor wakes the timer through a conflated `reschedule` channel whenever the deadline moves earlier |
| 3a | Kotlin actor catches only its internal `SessionClosed`. Any other throwable skips `finish()`: socket stays open, `result` never completes, reader and timer keep running; the exception reaches the uncaught handler (a crash on Android). | Confirmed | Fixed: `runActor` maps any exception to `CloseReason.Internal` and always runs `finish()`, which closes the socket and both channels, cancels the scope, and publishes `Closed` and completes `awaitClosed()` only after every session coroutine has finished. Test `unexpected exception while writing closes everything` |
| 3b | Kotlin timer: `inbox.send(Tick)` after `finish()` closed the inbox throws `ClosedSendChannelException`, uncaught in a `SupervisorJob` scope. | Confirmed (race) | Fixed: every inbox send goes through `deliver()`, which treats a closed inbox as "session ended". Test `ending sessions repeatedly leaks no exceptions`; every reliability test fails on an uncaught exception |
| 3c | Kotlin reader catches only `IOException`; any other throwable kills it without telling the actor. | Confirmed | Fixed: `RuntimeException` becomes `ReadFailed`. Test `unexpected exception while reading closes everything` |
| 3d | Kotlin write watchdog: the `writeTimedOut` flag is set by the watchdog even when the write finishes at the same moment, and the write path does not check who won. The outcome depends on timing. | Confirmed (race) | Fixed: per-write `AtomicInteger` outcome decided by one compare-and-set; the loser defers to the winner. Tests `write completing after its limit is a write timeout`, `writes within their limit are not affected by the watchdog` |
| 3e | Kotlin `ClientSession.start`: if the constructor throws (closed socket), the socket the session should own is not closed. | Confirmed | Fixed. Test `start closes the socket when the session cannot be created` |
| 4a | Duplicate keys: serde_json parses every value before the last one wins, so `{"x":NaN,"x":1}` is `malformed_frame` in Rust. Kotlin validates strictness after parsing, on the tree where the earlier value is already gone, and accepts it. Same for unpaired surrogates and `1e400` in an overridden value. | Confirmed: 15 of the new fixtures were accepted by the M1 Kotlin decoder | Fixed: one documented policy (specification §3): every occurrence must be valid, then the last wins. This is what serde_json already did, so Rust behavior is unchanged. Kotlin now validates tokens on the raw payload (`JsonCheck.scan`) instead of walking the parsed tree |
| 5a | `rust-toolchain.toml` uses the floating `stable` channel. | Confirmed | Fixed: pinned to `1.100.1` (D-22 supersedes the D-21 choice); CI runs `rustup toolchain install`. Dependency locks unchanged; no dependency added or upgraded |
| 5b | README says "JDK 17+" while only JDK 25 (JBR 25.0.4 locally, Temurin 25 in CI) was ever tested. | Confirmed | Fixed: README lists the verified Rust, JDK, Android SDK parts and device levels |
| 6 | M2 security clarifications (pairing states, deadlines, trust-store persistence, crash recovery, revocation races, pre-pairing feature access). | Docs | Done: specification §8.2, §8.4 deadlines, §8.5 connection states, §9.1 persistence, §9.2 races, §9.3 crash recovery; THREAT_MODEL T5, T19–T21. Not implemented (M2) |

Remaining limitations:
- Cancellation (Rust) and a `close()` request (Kotlin) wait for a write that is already in progress, at most the 10 s write timeout. Interrupting it would leave the stream inside a frame, so `goodbye` could no longer be sent.
- The loopback server forwards `Established` and `Closed` to its `ServerEvent` channel with `try_send`, so a full channel drops them. Only the CLI log consumes them; connection limits use each session's `watch` state. The M2 engine facade needs a reliable per-device state of its own.
- Kotlin `shutdownOutput()` catches only `IOException`. Android's `SSLSocket` throws `UnsupportedOperationException` there, which the actor would now report as `CloseReason.Internal`. M2 must close TLS with `close_notify` instead (specification §5 step 6).
- §8.5 allows `pair_request` on a trusted connection for re-pairing. The alternative, a separate pairing ALPN value, is open until spike S1.
- The instrumented tests ran on the API 37 emulator only, not on the physical phone, after these changes.

## Roadmap

Each milestone ends with its exit criteria met, results recorded below, and the threat-model checklist reviewed. Only the current milestone has a detailed spec; later specs are written when their milestone starts, informed by what earlier ones learned.

### M1 — Communication foundation
- [x] Repository scaffolding (workspace, Gradle project, license, CI definition)
- [x] Protocol module in Rust (envelope, messages, two-phase decoding, limits)
- [x] Protocol module in Kotlin `:core`
- [x] Shared fixtures; both suites pass them (JVM and Android runtime)
- [x] Session: hello exchange, PING/PONG, idle timeout, goodbye, error handling (Rust and Kotlin)
- [x] Loopback-only TCP transport; `openlink-cli serve` / `ping`
- [x] Interop: Kotlin client ↔ Rust server on JVM (`scripts/interop.ps1`) and on the Android emulator via `adb reverse`
- [x] Interop on a physical phone (Samsung Galaxy A26, SM-A266B, Android 17) via `adb reverse`, verified by the owner
- [ ] CI workflow run on GitHub (defined in `.github/workflows/ci.yml`; runs only after the owner pushes)

Exit: all M1 acceptance criteria verified by tests whose results are recorded below.

### M2 — Secure connectivity
- [ ] Spikes first: S1 Keystore key + `SSLSocket` TLS 1.3 client auth against rustls with pinning (key digests including `DIGEST_NONE`, StrongBox digest support, the `access_denied` alert as seen by the phone, rustls parsing Keystore certificates); S2 `mdns-sd` coexistence with the Windows mDNS responder; S3 session survival in Doze on a real device, including whether phone timers fire and which side should ping
- [ ] Identity keys and certificates (Credential Manager, Keystore)
- [ ] TLS 1.3 transport with pinning verifiers; plaintext transport removed from production code
- [ ] Trust stores, QR pairing, SAS confirmation, pairing fixtures
- [ ] mDNS advertisement and NSD resolution; last-known-address fallback
- [ ] Heartbeats tuned with measurements; reconnection with backoff; session replacement
- [ ] Unpairing and revocation handling
- [ ] Windows network-profile detection (Public profile explanation)
- [ ] `openlink-cli` pairing/diagnostic commands for headless testing

### M3 — Application foundations
- [ ] Tauri 2 shell, engine integration, typed IPC, single instance, tray, close-to-tray
- [ ] Design-system primitives and themes (light/dark/system, persisted)
- [ ] Pairing screen with QR and SAS confirmation; trusted device management; settings
- [ ] Android onboarding (local network, notifications permission, camera for scan), QR scanner, connection status, device management
- [ ] Keyboard navigation and accessibility per design system; visual QA with screenshots

### M4 — Core features
Each feature gets its own capability, messages, fixtures, per-device permission and UI. Order: battery and device info → notifications (mirroring, dismiss, inline reply) → file transfer and history → explicit clipboard sharing → permission management screens.

### M5 — Production readiness
- [ ] Security review against THREAT_MODEL; fuzzing targets for decoders
- [ ] `cargo-deny`, Gradle dependency verification, license inventory
- [ ] Performance measurements (connection time, transfer throughput, idle battery) with recorded methodology
- [ ] Windows installer (NSIS or MSI), signed release APK, reproducible build notes
- [ ] User documentation and troubleshooting (firewall profile, restricted settings, battery optimization)
- [ ] CI for desktop and Android release builds

### M6 — Advanced features
Each candidate gets a feasibility study (platform APIs, permissions, Play policy, effort) before any commitment: screen mirroring (MediaProjection + MediaCodec), remote input (AccessibilityService; policy-sensitive), SMS, calls, audio, camera as webcam, storage browsing, USB transport, multi-device UI, command palette, plugins.

## Risks

| ID | Risk | Impact | Mitigation / next action |
|---|---|---|---|
| R1 | Android may suspend the connection in Doze or OEM battery managers may kill the service. Foreground services cannot be started from the background, so the service must already be running when the network returns. Android's documentation says an app running a foreground service has no app-state network restriction, but device-level Doze is listed as restricting network ([power details](https://developer.android.com/topic/performance/power/power-details)). | Delayed notifications, reconnect churn | Spike S3 on a real device; guide users to battery-optimization exemption only with an explanation |
| R2 | Keystore-backed EC key with platform TLS 1.3 client auth, and rustls parsing Keystore-generated certificates, are unverified | Blocks D-3 as designed | Spike S1 at M2 start. Fallback: Keystore-wrapped software key |
| R3 | Windows Firewall: the first listen triggers a firewall prompt; Public profile blocks inbound; adding a rule at install needs elevation | Connection fails for some users | Detect profile and explain; decide installer rule strategy in M5. Never alter firewall settings from the app |
| R4 | mDNS unreliable on some networks (client isolation, multicast filtering); possible port 5353 conflicts with Windows' own responder | Discovery failures | Last-known addresses, manual address entry; spike S2 |
| R5 | Users deny `ACCESS_LOCAL_NETWORK` (part of the Nearby devices group) | App cannot connect | Contextual rationale, clear blocked state with a settings shortcut |
| R6 | Sideloaded APKs need "Allow restricted settings" for notification access | Notification setup friction | Guided onboarding in M4 |
| R7 | Rust and Kotlin implementations drift | Interop bugs | Shared fixtures, interop tests in CI |
| R8 | `:core` compiles against a modern JDK but runs on Android API 29; an API missing on old Android would only fail at runtime | Crashes on older phones | Restrict `:core` to long-standing `java.*` APIs; run instrumented tests on an API 29 emulator in M5 |
| R9 | Solo-maintainer scope: M4 contains several large features | Schedule | Ship features in the M4 order above; each one complete before the next starts |

## Open questions for the owner

| ID | Question | Status |
|---|---|---|
| Q1 | React Bits (MIT + Commons Clause) | Resolved: removed; Motion, Radix, custom components and CSS (D-15) |
| Q2 | Copyright line | Resolved: "Copyright (c) 2026 hellcat" |
| Q3 | Android application ID | Resolved: `io.github.hellcatxyz.openlink` (D-18) |

Later, not blocking: Android distribution channels (GitHub releases, F-Droid, Google Play) decide signing, Play policy declarations and update mechanics. Needed by M5.

## Manual checks (M1)

All manual checks are done; see "Owner manual verification" below. The only check still open is the first CI run on GitHub, after the owner pushes.

## Recorded results

### 2026-12-23 — M2.1 spike S3 (emulator) and regression checks

| Command | Exit | Result |
|---|---|---|
| `scripts\spike-s3.ps1 -Automated` on `Medium_Phone_API_37.0` | 0 | `S3LocalNetworkTest` passed; 11-minute service timeline completed. Report `target/spikes/s3-20261223-173827.log` (local). A first run (`…-172713…`) exposed a spike bug (10 s socket timeout left on the session socket), fixed before the rerun |
| `scripts\spike-s1.ps1` after the S3 changes | 0 | 3/3 |
| `scripts\interop.ps1 -Android` | 0 | JVM 6/6; instrumented `LoopbackInteropTest` 2/2. Spike tests skip themselves without their server arguments (the first attempt failed because they ran unconfigured) |
| `gradlew :core:test :app:assembleRelease` | 0 | `:core` 29/29. The release APK contains no spike classes, no `ACCESS_LOCAL_NETWORK` and no foreground-service permission (debug source set only) |

### 2026-12-23 — M2.1 spike S2 (PC only)

| Command | Exit | Result |
|---|---|---|
| `scripts\spike-s2.ps1` | 0 | All PC scenarios ran; report `target/spikes/s2-*.log` (local). Results in `docs/spikes/S2-windows-mdns.md` |
| `spike-s2-mdns win-advertise --host openlink-….local [--ip4 <Wi-Fi IP>]` + `browse` + `Resolve-DnsName` | 0 | Service found, host not resolvable in both variants |
| `cargo clippy -p spike-s2-mdns -- -D warnings` | 0 | clean |

Observation for the owner: Windows Defender Firewall now has two inbound Allow rules for `target\debug\spike-s2-mdns.exe` on the **Public** profile, created by Windows' firewall prompt during the run. The agent did not create or change firewall rules. Remove them when the spikes are done (Windows Security → Allow an app through firewall).

New Rust dependencies, used only by `spikes/s2-mdns`: mdns-sd 0.23.1 (Apache-2.0/MIT) and windows-sys 0.61 (MIT/Apache-2.0, Windows DNS-SD comparison).

### 2026-12-23 — M2.1 spike S1 (emulator)

| Command | Exit | Result |
|---|---|---|
| `cargo test -p spike-s1-tls` | 0 | 21 passed: `tls` 16, `pairing_alpn` 5 |
| `scripts\spike-s1.ps1` on `Medium_Phone_API_37.0` (API 37) | 0 | `S1KeystoreTlsTest` 3/3. Report: `target/spikes/s1-20261223-170704.log` (local, not committed). Earlier runs on the same day found the digest and key-exchange results recorded in the S1 report |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | clean |
| `cargo test --workspace --all-features` | 0 | 74 passed (53 existing + 21 spike) |

New Rust dependencies, used only by `spikes/s1-tls`: rustls 0.23.49, tokio-rustls 0.26.6, rcgen 0.14.12 (aws-lc-rs backend, no `ring`), aws-lc-rs 1.20.0, subtle 2.6.1, and their transitive dependencies (all MIT/Apache-2.0/ISC/BSD-3; aws-lc-sys also OpenSSL). These are the versions from the 2026-12-23 dependency build check. Production crates do not depend on them yet.

### 2026-12-23 — M1.1 final verification (pinned toolchain)

Toolchain: Rust 1.100.1 from `rust-toolchain.toml` (installed with `rustup toolchain install`; rustup updated itself from 1.29.3 to 1.29.4 while doing so). JDK: JBR 25.0.4.1.

| Command (from repo root unless noted) | Exit | Duration | Result |
|---|---|---|---|
| `cargo fmt --all --check` | 0 | 0.8 s | clean |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | 1.8 s | no warnings |
| `cargo test --workspace --all-features` with `PROPTEST_CASES=10000` | 0 | 116.6 s | 53 passed, 0 failed, 0 ignored. Unit 10, `fixtures` 7 (89 s, proptest), `load` 6, `server` 6, `session` 24 |
| `apps/android: gradlew :core:test :app:assembleDebug --rerun-tasks` | 0 | 17 s | 29 passed: `FixtureTest` 3, `FramingTest` 5, `SessionReliabilityTest` 10, `SessionTest` 11. APK built |
| `scripts\interop.ps1 -Android` | 0 | 20 s | JVM `RustServerInteropTest` 6/6. Instrumented `LoopbackInteropTest` 2/2 on `Medium_Phone_API_37.0` (API 37, emulator-5554): shared fixtures (including the 34 new ones) on the Android runtime, and hello + 3 pings against the Rust server |

No `openlink-cli` process remained after the interop run. The emulator was started for this run and shut down afterwards. The physical Samsung Galaxy A26 was not connected, so the instrumented tests were not repeated on it.

### 2026-12-23 — M1.1 group 3: duplicate keys and JSON boundary cases

34 new fixtures: 29 invalid (`duplicate_*`, `number_*`, `escape_*`, `literal_uppercase`, `unquoted_key_*`, `whitespace_*`) and 5 valid (`duplicate_id_earlier_wrong_type`, `duplicate_body_earlier_null`, `duplicate_key_earlier_surrogate_pair`, `escaped_control_characters`, `number_exponent_forms`). Totals: 25 valid, 94 invalid, 14 frames.

| Command | Exit | Result |
|---|---|---|
| `cargo test -p openlink-core --test fixtures`, unchanged Rust decoder | 0 | all new fixtures matched serde_json's behavior, so the expectations describe the existing Rust behavior |
| `gradlew :core:test --tests *FixtureTest*`, M1 Kotlin decoder | 1 | 15 invalid fixtures decoded successfully: every duplicate-key case, including `duplicate_id_earlier_nan`, `duplicate_type_earlier_surrogate` and `duplicate_hello_field_earlier_surrogate` |
| Same, after the fix | 0 | all fixtures pass; the random-input test has extra fragments for the scanner (escapes, surrogates, numbers, duplicate keys) |
| `cargo fmt --all --check` | 0 | clean |

### 2026-12-23 — M1.1 group 2: Kotlin session cleanup, backpressure and timer

| Command | Exit | Result |
|---|---|---|
| `apps/android: gradlew :core:test` | 0 | 29 passed: `FixtureTest` 3, `FramingTest` 5, `SessionTest` 11, `SessionReliabilityTest` 10 (new). Repeated 5 times with `--rerun-tasks`: 0 failures |
| Mutation check: blocking `send` for `PeerError`, no `catch (e: Exception)` in the actor, no `RuntimeException` catch in the reader | 1 | 4 of 10 reliability tests failed, as intended (both backpressure tests and both injected-failure tests) |
| `apps/android: gradlew :app:assembleDebug` | 0 | built |
| `scripts\interop.ps1` | 0 | `RustServerInteropTest` 6/6 against the group 1 Rust server |

API change: Kotlin `SessionEvent` now carries only `PongReceived` and `PeerError`. `ClientSession.state` (`StateFlow<SessionState>`) reports `AwaitingHello`, `Established(peer)` and `Closed(reason)`. New `CloseReason.Internal(type)` for unexpected local exceptions.

### 2026-12-23 — M1.1 group 1: Rust session backpressure and fairness

| Command | Exit | Result |
|---|---|---|
| `cargo test -p openlink-core --test load` on the M1 session code, before the fix | 1 | 2 of 3 sustained-traffic tests failed: no `goodbye` within 5 s after `Close`, and no heartbeat `ping` within 5 s, while the peer flooded pings |
| Same, after the fix | 0 | 6/6 passed. Run 10 times in a row: 0 failures |
| Mutation check: `PeerError` sent with the old blocking `send().await` | 1 | `full_event_channel_does_not_stall_the_session` and `closed_state_is_published_while_event_channel_is_full` failed, as intended |
| `cargo fmt --all --check` | 0 | clean |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | no warnings |
| `cargo test --workspace --all-features` (default proptest cases) | 0 | 53 passed: unit 10, `fixtures` 7, `load` 6 (new), `server` 6, `session` 24; 29.5 s including build |
| `openlink-cli serve` + `openlink-cli ping --count 3` | 0 | connected, 3 pongs, closed |

API change: `SessionEvent` now carries only `PongReceived` and `PeerError`. `SessionHandle.state` (`watch::Receiver<SessionState>`) reports `AwaitingHello`, `Established { peer }` and `Closed { reason }`. `run_session` takes the `watch::Sender`. The loopback server's `ServerEvent` has a `kind: ServerEventKind` field.

### 2026-12-23 — Owner manual verification on physical hardware

Performed and reported by the owner. The agent did not rerun these checks.

| Check | Result |
|---|---|
| `openlink-cli serve` starts | Passed |
| Desktop client (`openlink-cli ping`) establishes and closes a session | Passed |
| Ctrl+C on `openlink-cli serve` shuts it down gracefully | Passed |
| Physical device detected through ADB: Samsung Galaxy A26 (SM-A266B), Android 17 | Passed |
| `scripts\interop.ps1 -Android` against the physical device | Passed |
| JVM interop tests (`RustServerInteropTest`) | Passed |
| Instrumented tests on the physical device (`LoopbackInteropTest`: shared fixtures on the device runtime, hello + pings against the Rust server) | Passed |
| Oversized frame, duplicate `hello` and unsupported protocol version rejected | Passed |
| Valid sessions keep working after the invalid-input tests | Passed |

Observation: Gradle printed a `sun.misc.Unsafe` deprecation warning from `protobuf-java` 3.25.5. It did not affect the build or the tests. `protobuf-java` does not appear in the committed `:app` or `:core` lockfiles, so it comes from the Android build and test tooling, not from OpenLink's dependencies. No action needed; recheck when AGP is next updated.

### 2026-12-23 — M1 final verification (all exit 0)

| Command (from repo root unless noted) | Exit | Duration | Result |
|---|---|---|---|
| `cargo fmt --all --check` | 0 | 0.3 s | clean |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | 2.5 s | no warnings |
| `cargo test --workspace --all-features` with `PROPTEST_CASES=10000` | 0 | 124.8 s | 47 passed, 0 failed, 0 ignored. Unit tests: 10. `fixtures`: 7 (3 proptest properties at 10 000 cases each, 103 s). `server`: 6. `session`: 24. |
| `apps/android: gradlew :core:test :app:assembleDebug` | 0 | 2.2 s (inputs unchanged since the run below) | 19 tests passed, 0 failed: `FixtureTest` 3, `FramingTest` 5, `SessionTest` 11. `app-debug.apk` 5.0 MB. |
| `scripts\interop.ps1 -Android` | 0 | 17.5 s | JVM `RustServerInteropTest` 6/6. Instrumented `LoopbackInteropTest` 2/2 on `Medium_Phone_API_37.0` (API 37, emulator-5554): shared fixtures on the Android runtime, and hello + 3 pings against the Rust server. |

The full Gradle run that executed the 19 tests (not up to date) took 2 min 30 s on the first build with an empty dependency cache, then 16 s after the `ClientSession` warning fix.

Findings:
- Loopback traffic through `adb reverse` to `127.0.0.1` worked on API 37 with targetSdk 37 **without** `ACCESS_LOCAL_NETWORK`.
- Loopback RTT measured by `openlink-cli ping --count 5`: 4.456 ms for the first ping, then 0.11–0.18 ms. This is a debug build on loopback and is not a performance claim.
- Negative check: `:core:interopTest` against `127.0.0.1:1` (no server) fails with exit 1. No `openlink-cli` process remained after any passing or failing interop run.

### 2026-12-23 — Failures during M1 and fixes

| Failure | Cause | Fix |
|---|---|---|
| Fixture tests: `hello_*` valid fixtures decoded as `invalid_state` | Valid fixtures were decoded in the established state | Fixtures gained a `state` field (`awaiting_hello` for hello); spec §13 updated |
| Fixture tests: `reply_to_null` expected no `reply_to` | Spec was ambiguous about `reply_to` on envelope errors | Spec §6.1: `id` is read first; envelope errors carry `reply_to` whenever `id` is valid. Decoders and fixtures follow |
| 4 Rust session tests | Assertions ignored the 2 s close grace when the peer never closes | Assertions measure the goodbye time and allow the grace period; behavior unchanged |
| Gradle: `gradle-9.9.4-bin.zip` download timed out | Wrapper default `networkTimeout=10000` and `retries=0`; the download from services.gradle.org was slow (the first download took about 5 min) | The already verified zip (SHA-256 `b2e94884…de9f9b`) was placed in the wrapper cache, and `networkTimeout=60000`, `retries=3` were set. Versions unchanged |
| `:core:compileInteropTestKotlin` | `interopTest` suite lacked `kotlinx-serialization-json` | Dependency added; lock state refreshed with `--write-locks` |
| `interop.ps1` aborted on cargo's stderr progress | `$ErrorActionPreference = 'Stop'` under Windows PowerShell 5.1 treats native stderr as errors | `Continue`, with exit-code checks |
| Kotlin warnings `RETURN_VALUE_NOT_USED` (4) | `runCatching` around best-effort socket calls (it also swallowed `CancellationException`) | Replaced with helpers that catch only `IOException` |

Compatibility confirmed by a successful build: Gradle 9.9.4 + AGP 9.5.3 + Kotlin Gradle plugin 2.5.0 (AGP built-in Kotlin for `:app`) + JBR 25.0.4 running Gradle, bytecode target 17 with `-Xjdk-release=17`.

### 2026-12-23 — Environment verification (planning session)

| Check | Result |
|---|---|
| OS | Windows 11 Home, build 26300 |
| Rust | rustc 1.100.1, cargo 1.100.1, `stable-x86_64-pc-windows-msvc` |
| C++ toolchain | Visual Studio Community 2026 (vswhere) |
| Node / npm | 26.14.0 / 11.21.3 (pnpm not installed; not required) |
| JDK | Android Studio JBR OpenJDK 25.0.4.1; no `java` on PATH, `JAVA_HOME` unset |
| Android SDK | platform `android-37.0`, build-tools 36.0.0, platform-tools 37.0.3, system image android-37.0 Google Play x86_64, AVD `Medium_Phone_API_37.0` |
| WebView2 | 159.0.4402.78 |
| Tauri CLI | not installed (to be added as an npm dev dependency in M3) |
| CMake / NASM | not installed; not needed (see below) |

### 2026-12-23 — Independent planning review

A separate agent reviewed all planning documents for security flaws, platform errors, contradictions and overengineering. The following changes were applied:
- The fixture format now uses `payload` + `canonical`.
- The Android service model avoids starting a foreground service from the background.
- The pairing slot is taken only after a valid proof, with a cap on pairing-only connections.
- The decoding rules are explicit and shared: depth limit, strict UTF-8, surrogates, duplicate keys, integer form and the `type` grammar.
- `hello` errors are fatal, and `protocol` is checked first.
- Handling of framing errors is unified.
- Revocation is signalled by a TLS `access_denied` alert, with a retry limit.
- ALPN is checked after the handshake, and the server refuses resumption.
- The liveness policy is provisional pending spike S3.
- The PC uses a fixed default port.
- The name limit is 63 bytes everywhere.
- Logs go to stderr in the CLI.
- A JDK is pinned and Gradle dependency locking is enabled.
- The M1 acceptance criteria were tightened.

### 2026-12-23 — Dependency build check

A throwaway crate outside the repository (`%TEMP%\openlink-depcheck`, deleted afterwards) compiled tokio 1.55, tokio-util 0.7.20, rustls 0.23.49 (default aws-lc-rs), tokio-rustls 0.26.6, rcgen 0.14.12, mdns-sd 0.23.1, keyring-core 1 and windows-native-keyring-store 1 with no extra build tools. First build and run took 107 s. At runtime the aws-lc-rs provider offered the key-exchange groups `X25519MLKEM768, secp384r1, X25519, secp256r1`, and an rcgen-generated ECDSA P-256 self-signed certificate (327 bytes) parsed with rustls' `ParsedCertificate`. No OpenLink code was built or tested.
