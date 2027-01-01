# OpenLink performance engineering

This report compares the retained v0.4.0-alpha.1 release with local changes on `perf/resource-efficiency`. The release tag, version and owner-signed artifacts are preserved. Artifact and sampling outputs are local under `target/perf/`.

## Host and method

- Windows 11 26H2, build 26300.10251. Intel Core 5 210H, 12 logical processors and 23.6 GiB of OS-visible RAM. Intel Graphics driver 32.0.101.6314 and NVIDIA GeForce RTX 3050 A Laptop GPU driver 32.0.15.7240. WebView2 159.0.4402.78.
- Baseline source `5f4fbdf` differs from the `v0.4.0-alpha.1` tag only in screenshots. The retained release executable is 20,615,680 bytes and its SHA-256 begins `3e57881d114f`. Runs use normal interactive Windows and a dedicated WebView2 data directory. The desktop reuses the existing trust configuration. The open and tray baseline each had one established OpenLink socket. No phone content is captured by the harness.
- Windows memory metrics are MiB. Private working set is the private portion resident in physical RAM. Private commit includes private memory that may be paged out. Use the sum of private working set or private commit across attributable processes. The per-process working sets include shareable pages, so a sum can count the same pages several times. The derived shareable portion is per process and can differ slightly from counters collected at the same instant.
- The sampler starts from the application PID and walks the Windows process snapshot at each sample. It preserves attribution to an already observed child if the parent exits, while checking for PID reuse. It includes WebView2 and an OpenLink-owned camera helper whenever they are descendants. Explicit helper PIDs cover dedicated processes started separately. Frame Server and third-party camera consumers are shared or independent processes and require a separate trace in an isolated scenario.
- CPU is the change in cumulative CPU time divided by elapsed wall time. 100% is one logical processor saturated. The summary omits intervals in which observed membership changes. Sampling cannot capture a child that starts and exits between samples. Use process lifetime events from ETW for short-lived helpers, disk I/O, GPU engines, graphics allocations, network traffic and wakeups. Isolate Frame Server workloads before attributing its resource cost.
- The Android sampler reports total PSS, which apportions shared pages, and captures RSS plus Java, native and graphics PSS per process when Android reports them. It requires an explicit ADB target. A physical Galaxy A26 workload and battery properties require a separate owner-authorized session.
- Android ran on a read-only x86_64 API 37 AVD, build `CE2A.260420.051.A2`, with two virtual CPUs and 2 GiB guest RAM. We installed the two shrunk release APKs with SDK debug signatures in the disposable instance. Each run began with cleared OpenLink data and no trusted peer. Foreground and cached background captures used ten samples at four-second intervals.

## Measurements

The desktop footprint is dominated by WebView2 while the window exists. In the 30-second baseline, the seven attributable processes used a median 83.711 MiB private working set and 249.145 MiB private commit. With the window released, the single-process tray baseline used median values of 5.398 MiB private working set and 7.777 MiB private commit over 60 seconds. Keeping a hidden WebView2 window retains the process group.

| Metric | Before | After | Improvement |
| --- | ---: | ---: | ---: |
| Connected desktop tray private working set | 5.398 MiB | 5.727 MiB | 6.1% higher |
| Connected desktop tray private commit | 7.777 MiB | 7.613 MiB | 2.1% lower |
| Hidden window with memory saver disabled, private working set | 97.674 MiB | 89.676 MiB | 8.2% lower in one run |
| Hidden window with memory saver disabled, private commit | 277.398 MiB | 281.754 MiB | 1.6% higher in one run |
| Open desktop private working set, entire attributable tree | 88.563 MiB | 86.456 MiB | 2.4% lower in the repeat |
| Open desktop private commit, entire attributable tree | 325.257 MiB | 306.369 MiB | 5.8% lower in the repeat |
| Connected tray idle CPU, mean % of one core | 0.075% | 0.100% | +0.025 percentage points |
| Android background PSS, physical | Unavailable | Unavailable | Unavailable |
| Android unpaired foreground PSS, emulator | 22.364 MiB | 22.603 MiB | 1.1% higher |
| Android unpaired background PSS, emulator | 22.440 MiB | 22.688 MiB | 1.1% higher |
| Desktop startup, warm window visible, median | 359 ms | 364 ms | 1.4% slower |
| Tray threads, median | 22 | 22 | 0 |
| Tray handles, median | 391 | 383 | 8 fewer |
| Gallery peak memory | Unavailable | Unavailable | Unavailable |
| File transfer peak memory | Unavailable | Unavailable | Unavailable |
| Screen mirroring desktop CPU, emulator feed, % of one core | 26.7% | 24.6% | -2.1 percentage points in one run |
| Webcam 720p30 CPU | Unavailable | Unavailable | Unavailable |
| Webcam 720p60 CPU | Unavailable | Unavailable | Unavailable |
| Virtual camera memory | Unavailable | Unavailable | Unavailable |
| Post-feature idle memory | Unavailable | Unavailable | Unavailable |
| Windows x64 installer | 5,088,331 B | 5,095,206 B | 0.14% larger |
| Android unsigned, shrunk release APK | 4,249,285 B | 4,249,285 B | 0% |
| Desktop entry JavaScript, minified | 568,524 B | 544,453 B | 4.23% smaller |
| Desktop entry CSS, minified | 49,241 B | 47,067 B | 4.42% smaller |

Both entry assets together are 26,245 bytes smaller. Including deferred modules and all local fonts, Vite assets grew from 735,682 to 736,544 bytes.

The first open-UI comparison showed higher candidate commit (331.129 MiB versus 249.145 MiB) and private working set (87.781 MiB versus 83.711 MiB). An alternating baseline/candidate/candidate/baseline repeat used one connected peer, the same profile, 15 seconds of settling and 25 seconds of sampling per run. The table uses the median of the two run medians per build from this repeat. The seven-process group comprised the app, WebView browser, renderer, GPU, two utilities and crash handler. The GPU process's mean private commit across individual runs ranged from 189 to 241 MiB. These values are process commit, separate from dedicated and shared GPU allocations. The UI results changed across runs and establish no reliable memory gain attributable to the code changes.

Five warm launches per executable ranged from 336 to 399 ms before and 353 to 452 ms after. The small median shift falls within the run-to-run spread. The first candidate launch took 4,885 ms and was excluded as a predefined warmup. A reboot-controlled cold startup series is unavailable.

Android `am start -W` reported one cold-process launch per APK at 2,194 ms and 1,497 ms. The emulator and system caches were reused between installs, so these observations are insufficient for a startup performance conclusion. Both background processes remained cached for the capture. Connected foreground service PSS, physical idle, wakeups and battery remain unmeasured.

Median cached-background RSS was 141.219 MiB before and 141.215 MiB after. Median Java heap PSS was 2.895 and 2.883 MiB, and native heap PSS was 8.473 and 8.508 MiB. The emulator's graphics PSS category read zero in these background samples.

The retained executable was also run directly in the tray with `TOKIO_WORKER_THREADS` set to 2 and 4. Median thread counts were 9 and 11 and private commit was 3.316 and 3.625 MiB. The first run began without a connected peer. The four-worker run began with one. The default run followed repeated window creation. Use these readings as configuration smoke tests. A matched load and reconnect study is needed to choose a different default safely.

Both releases retained one established connection through all 30 window cycles and left zero direct WebView2 children after each close. Both 60-second recovery captures contained one process. Reopen mean moved from 358 to 392 ms and close mean from 324 to 305 ms. Engine handles rose from 347 to 391 across the baseline cycles and from 358 to 383 across the candidate cycles. Growth persisted through the recovery sample in both cases. Windows rejected the WPR Handle recording with access denied. Handle ownership and the long-run growth rate remain open.

Both connected tray runs had median CPU of 0% in the one-second samples. Peaks were 1.505% before and 1.501% after. The mean difference is within the resolution of these short captures. Private working set and commit both remained below 8 MiB in the tray.

The separate memory-saver-disabled test used the same loopback Playwright diagnostics for both builds while one phone was connected. Closing kept the same hidden window and all seven processes for each 25-second run. The preference was restored. Five subsequent candidate cycles also verified that the browser, renderers, GPU and utility descendants observed before close exited.

### Loopback transfer throughput

The retained-build benchmark used synthetic files, the release Rust engine and TLS in both directions on one host. The benchmark peer allocates the source payload in memory. Its process peak includes the fixture and is unsuitable for estimating OpenLink's transfer memory. The production pipeline streams through four 1 MiB buffers per transfer and uses bounded handoff queues, with temporary files finalized only after verification.

| Payload | Phone to PC before | PC to phone before | Phone to PC after | PC to phone after |
| --- | ---: | ---: | ---: | ---: |
| 1 MiB | 53.0 MiB/s | 92.1 MiB/s | 47.5 MiB/s | 115.8 MiB/s |
| 100 MiB | 464.2 MiB/s | 372.4 MiB/s | 621.9 MiB/s | 335.7 MiB/s |
| 1 GiB | 422.1 MiB/s | 241.6 MiB/s | 513.5 MiB/s | 265.5 MiB/s |

There was one timed transfer per size and direction on each build. All passed their integrity checks. The variations need repeated measurements with controlled cache state before drawing a throughput conclusion.

### Live screen mirroring

A temporary synthetic emulator paired through the production flow, reconnected to the candidate, and approved system MediaProjection consent in both runs. The same Android debug build and Balanced preset supplied both desktop releases. Android reported a software AVC encoder starting at 896 x 2016, up to 34 fps and 10 Mbit/s in each run. Both sessions adapted to 528 x 1200, a 30 fps ceiling and a 5 Mbit/s encoder target under the scrolling workload.

| Metric | Before | After |
| --- | ---: | ---: |
| Active measurement duration | 12.3 s | 12.2 s |
| Received / rendered rate | 17.1 / 13.2 fps | 20.9 / 15.4 fps |
| Windows engine / WebView2 CPU, % of one core | 3.0 / 23.7% | 3.2 / 21.4% |
| Windows engine / WebView2 private commit at end | 7.4 / 327.3 MiB | 7.2 / 328.1 MiB |
| Windows GPU 3D engine utilization, mean | 2.03% | 2.32% |
| Windows GPU video decode engine utilization, mean | 1.26% | 1.45% |
| Android app PSS at end | 95.1 MiB | 95.5 MiB |

These measurements cover one run per build with varying frame delivery and automatic adaptation. The CPU shift is an observation for this workload. The emulator software encoder and loopback transport limit comparisons with a physical phone. The capture service and projection stopped after each run. The temporary desktop trust entry was removed and the disposable emulator stopped.

## Implementation and audit

- Rust file maintenance waits for the existing snapshot to contain an unfinished transfer. This removes the always-armed 250 ms timer at startup and after transfers finish. Active cadence, offer deadlines, integrity checking and authorization use the existing transfer logic. Snapshot publication compares the existing and new views with the same revision and avoids cloning the new view.
- Android clipboard maintenance waits for a pending outgoing acknowledgement. File maintenance waits for an unfinished transfer and uses the session that owns the ticker when sending expirations. The old clipboard loop scheduled one delay per second from process startup, and the connected file loop scheduled two per second. The new code parks on state changes when there is no pending work. These are changes to scheduled checks. The actual device wakeup and battery effects require Android tracing.
- The frontend defers the Screen page and shared video viewer implementation until Screen or Webcam is selected. The Gallery thumbnail cache removes work's abort listener when it resolves, including eviction of queued work and view cleanup. Cache byte and concurrency limits are unchanged.
- The connection actors use bounded queues and cancellation tokens. Discovery already uses Android network availability callbacks with bounded reconnect backoff. Desktop still refreshes LAN addresses periodically and checks feature deadlines once a second. Protocol liveness, TLS and authorization have the existing timings and limits.
- Android's main Compose screens use lifecycle-aware collection. The connection service owns connectivity independently of the activity. The app's media, notification, file, clipboard and capture managers use application context. The files activity and clipboard share activity use the same lifecycle-aware collection APIs.
- Full-resolution Gallery images and videos use bounded paths. The thumbnail grid uses a memory-only byte budget, limits concurrent requests and releases object URLs when cleared. Large synthetic gallery pressure, cross-navigation and cache refill require browser and device profiling.
- Active screen and webcam capture already own dedicated bounded transports. WebCodecs is initialized by the viewer, and the native camera helper only runs for a virtual camera delivery session. Native code currently allocates Media Foundation input samples and copies encoded data per frame, and may rescale NV12 before publication. Measure allocation stacks, actual decoder acceleration and native frame pacing with a live consumer before changing these paths. Native output cadence alone cannot establish the number of unique capture frames or glass-to-glass latency.
- The dependency inventory has build-versus-target duplicates and platform transitive dependencies. The runtime dependency lists stay at the release versions, and Android builds use the existing R8 and resource shrinking settings. D-28 records the cost of a prior Rust LTO experiment. Changing packaging or browser flags needs a separate build-size and active-streaming comparison. A native shell could avoid WebView2 overhead, at the cost of replacing the existing renderer, accessibility behavior, UI development workflow and WebCodecs path.

## Verification

- Rust formatting, workspace Clippy with warnings denied, and the workspace test suites passed. This includes 222 tests across crates, including shared fixtures, authenticated pairing and revocation, notification and clipboard flow, file streaming and cancellation, screen and webcam admission and cleanup, and a 10,000-entry synthetic Gallery. The Windows clipboard test that writes to the live system clipboard was skipped as configured. The separate release throughput invocation exercised the benchmark marked ignored in the workspace run.
- Windows production build, 62 typed IPC checks, TypeScript and the two Gallery cache tests passed.
- Playwright used the production Tauri origin. It verified that the Screen module was absent at startup, then loaded when navigated to. It exercised Screen, Webcam and Settings by keyboard at 760 px in dark mode and 1,040 px in light mode. Settings was visually checked at both sizes.
- The Android Gradle run used one worker and the local dependency cache. It reused 67 passing JVM test results and passed release lint, unsigned release packaging and debug and instrumentation packaging. The Kotlin JVM client also passed six interoperability tests against the Rust loopback development server.
- API 37 instrumentation passed 9 of 10 tests, including the Android shared fixtures, MediaStore pagination, Gallery access transitions and media artwork. `GalleryCatalogTest.permissionRefreshDistinguishesStableFullAccessFromSelectedMedia` expects revision 0 on its first denied refresh. `GalleryAccess` starts with a null previous scope and increments to 1 on that call. Both the test and this implementation match the release tag.
- The installed virtual camera delivered 30 neutral NV12 samples in each requested mode. Measured output cadence was 30.5 fps at a 30 fps request and 60.9 fps at a 60 fps request. This exercises the camera source and Frame Server pacing with no active phone stream.

## Reproduce and extend

Run one build or one capture at a time. Use a dedicated profile and synthetic peer data for feature tests. Tag each capture with the same build mode, power mode, topology, scenario and workload before and after. The PowerShell sampler results are `run.json`, `processes.csv`, `totals.csv` and `statistics.csv`. The last file includes sample counts, mean, median, nearest-rank p95 and peak.

```powershell
$env:CARGO_BUILD_JOBS = '1'
npm --prefix apps/desktop run tauri build -- --ci --no-bundle
.\scripts\measure-startup.ps1 -Exe .\target\release\openlink.exe -Scenario warm -Out target/perf/startup.csv
.\scripts\measure-desktop.ps1 -Seconds 60 -Scenario ui-one-device -Out target/perf/ui-one-device
.\scripts\window-cycles.ps1 -Cycles 30 -Out target/perf/cycles.csv
.\scripts\measure-desktop.ps1 -Seconds 120 -Scenario tray-one-device -Out target/perf/tray-one-device
cargo test --release --locked -p openlink-core --test files loopback_throughput -- --ignored --nocapture
```

For startup, repeat warm launches after quitting the previous instance. Label the first launch after a reboot separately and record if the WebView2 user data folder already exists. Native window visibility includes OpenLink's three-second fallback if the frontend ready signal fails. Use the same power settings and WebView profile for comparison.

To size the installer, copy the candidate executable into the `release` subdirectory of a separate `CARGO_TARGET_DIR`, then run `npm --prefix apps/desktop run tauri bundle -- --ci --no-sign --bundles nsis` with that target directory. The benchmark used `target/perf/bundle` for this step.

For active scenarios, begin capture first. Measure both a steady active interval and a fixed recovery interval after stopping. Use unique `-Out` directories. Repeat with memory saver disabled, zero and multiple active peers, sustained idle, notification sync, clipboard, media, Gallery and full-size viewer, small files and files larger than the app memory budget, and identical screen/webcam presets. Run the repository's Playwright workflows from `apps/desktop/scripts/ui-scenarios` against a synthetic peer. The screen scenario supports `SCREEN_BENCH_ONLY=1` for stream counters. To attribute a native run, follow the [camera verification commands](../apps/desktop/native/camera/README.md) and capture the application's process group and separate Frame Server/consumer contribution.

For Windows traces, use `wpr -profiles` to see the installed profiles. Start a separate trace under the same workload and keep ETL files local.

```powershell
wpr -start CPU.light -start DiskIO -start Network -start GPU -filemode
# Exercise the workload during the trace.
wpr -stop target/perf/active.etl
```

GPU process memory counters report dedicated and shared graphics memory separately. Report those readings per attributable PID. Use the GPU trace to connect allocations and engine activity to the workload. For handle growth use the Handle profile and inspect allocation and close stacks by process.

```powershell
Push-Location apps/android
.\gradlew.bat --offline --max-workers=1 :core:test :app:lintRelease :app:assembleRelease :app:assembleDebug :app:assembleDebugAndroidTest
Pop-Location
.\scripts\measure-android.ps1 -Adb $adb -Serial emulator-5554 -Scenario foreground -Out target/perf/emulator-foreground
.\scripts\measure-android.ps1 -Adb $adb -Serial emulator-5554 -Scenario background -Out target/perf/emulator-background
```

Use `adb -s SERIAL shell am start -W` with the matching package on a disposable emulator for Android startup measurements. For connected, screen-off, Doze and network recovery workloads, monitor foreground service state and disconnect/reconnect timestamps alongside memory. Perfetto and Android power diagnostics can measure scheduling and wakeups. Battery comparisons require the same physical phone, build type, charge range, thermal conditions, radios, screen state, application grants and workload. Emulator battery figures are unsuitable.

## Remaining measurements

- Extend the Windows matrix to explicitly unpaired and multiple-connected-device runs, reboot-controlled cold starts, and multi-hour connected idle. Trace disk activity, scheduling and dedicated and shared GPU memory under equivalent workloads. The existing footprint figures describe the short captures above.
- Capture a handle trace from an administrator session over at least 30 close cycles. Correlate allocation and close stacks with each cycle, then sample again after several minutes in the tray. Identify the owning layer before changing the window lifecycle.
- Run the Galaxy A26 with an owner-authorized synthetic workload to capture connected screen-off and Doze PSS, CPU scheduling and battery usage. Use the same conditions for sustained 720p30 and 720p60 camera runs, verify decoder acceleration and count unique capture frames separately from virtual camera output.
- Record live Windows and Android memory while transferring a disk-backed synthetic file larger than the application budget. Include both peers, compare cancellation and cleanup, and repeat across transfer sizes and concurrent sessions. Add active video and Gallery recovery captures using the same pre- and post-feature settling time.

## Shared folder development measurements, 2026-12-31

Local Windows to API 37 (two cores, 2 GiB, read-only AVD). The debug side-by-side
Android app used a real persisted picker grant for a synthetic Documents subfolder.
An ephemeral Rust debug test engine paired over the emulator host loopback bridge.
This measures the pinned TLS and SAF path. It excludes radio performance and the
desktop UI. Times include digest verification and acknowledgements.

| Payload | Upload to Android | Download to Windows | SHA-256 |
| --- | ---: | ---: | --- |
| 1 KiB | 265 ms | 80 ms | Equal |
| 64 MiB | 32.31 s (1.98 MiB/s) | 48.68 s (1.31 MiB/s) | Equal |

- Sampled test process private commit started around 2.46 MiB connected, peaked at
  6.89 MiB and returned to 2.70 MiB at completion. Peak total working set was
  18.09 MiB, peak handles 141 and peak threads 11. Peak Android PSS was 98,747 KiB.
  The phone ran debug instrumentation in the foreground. See target/explorer-live.csv.
- After 30 empty directory reads, three full passes over 1,200 children took
  1.99, 2.53 and 1.89 s. One PDF preview and one image preview returned JPEG
  payloads of 12,379 and 2,863 bytes. The browser retains no multi-item thumbnail
  cache. Decoded image memory is separate. At the first pass the client sampled
  3.07 MiB private commit, 134 handles and nine threads. It reached 7.23 MiB and
  135 handles during upload. After cancellation at 2 MiB and reconnect it returned
  to 2.99 MiB, 133 handles and nine threads. The synthetic directory was empty.
  The initial run left a blocked sender thread. Releasing the buffer channel fixed
  it and the repeat exited normally. See target/explorer-recovery.csv.
- Process samples are roughly one second apart. Peaks between samples and Tokio
  task counts are unknown. No forced collection or working set trimming was used.
- Vite produced a 550.52 kB entry (544.45 kB on the performance branch) and a
  separate 17.14 kB explorer chunk, 6.62 kB gzipped. The existing large entry
  chunk warning remains. No new runtime dependency was added.

### Connected desktop with synthetic phone data

One optimized local Tauri test build used production frontend assets, a separate app
identifier and WebView2 profile, an ephemeral in-memory identity, a loopback listener
and discovery disabled. Test-only source adaptations stayed under target/explorer-host.
It included 111198d and the sender fix. This capture predates subsequent lease and
name-validation hardening. The emulator ran the side-by-side debug build with Android
instrumentation. Playwright connected to the test WebView2 over loopback. Counters
are from the repository samplers in target/perf/explorer-344e85af.

| State | Samples | Processes | Tree private working set | Tree private commit | WebView2 private working set | WebView2 private commit | Mean CPU, one core |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,200 items displayed | 9 | 7 | 136.219 MiB | 196.488 MiB | 131.340 MiB | 190.000 MiB | 1.542% |
| Transfers after browsing | 11 | 7 | 145.629 MiB | 206.648 MiB | 140.531 MiB | 199.891 MiB | 1.064% |
| Connected tray | 16 | 1 | 5.012 MiB | 6.621 MiB | 0 | 0 | 0.000% |

Memory and counts are medians. CPU uses differences between stable samples. No CPU
time increment was observed over the short tray window. OpenLink had 361 handles
and 24 threads with the catalog displayed, 359 and 23 after five refreshes and a PDF
preview, then 331 and 20 in the tray. Reopening the window showed the phone still
connected. Android background PSS after sending the phone UI home was 87.065 MiB
(median of six samples). The Android instrumentation process was still active.

For context c187385 recorded 5.727 / 7.613 MiB in the connected tray with 0.100%
CPU and 86.456 / 306.369 MiB for the open tree. The current open working set was
59.173 MiB higher in this run. The different pages, short sampling intervals,
automation, identity and discovery settings preclude attributing that difference to
the feature. The historical emulator background PSS of 22.688 MiB was a shrunk,
unpaired build. Repeat with matched release profiles, workload and phone before
drawing a performance conclusion. Sustained cycles, Tokio task counts and physical
power usage remain open.

A later repeat on the updated debug device test, without the process sampler,
took 200 ms up and 75 ms down for 1 KiB, then 20.33 s up and 17.83 s down
for 64 MiB (3.15 and 3.59 MiB/s). Digests matched. This repeat ran alongside
Rust regression tests. Timing variability and host load rule out a reliable
before/after throughput comparison. The separate access-revocation test stopped
an upload after 2 MiB and found no partials after reauthorization.

## Matched explorer development checks, 2026-12-31

Compared c187385 with 0b8c3d3 on the same Windows host. Both used the Cargo dev
profile with bundled Vite production assets, a separate app ID, fresh WebView2
profile, ephemeral identity, no discovery and loopback only. These are test
adaptations under target, not shipping configuration. Each used the same
candidate side-by-side Android debug app and disposable API 37 AVD with a
synthetic share. Both opened Files on ordinary transfers, sent the phone UI home,
then closed the window to the connected tray. No concurrent compilation, trimming
or forced collection. See target/perf/explorer-fc7bb242 and explorer-c4feed07.

Medians in MiB from measure-desktop.ps1, 13 open samples and 16 tray samples.
Private commit is private bytes. Tree sums include OpenLink and WebView2 and
exclude the debug console host. CPU is mean percent of one logical processor
across stable intervals. WebView2 was absent from both tray samples.

| Scope | Baseline commit | Candidate commit | Baseline private working set | Candidate private working set | Mean CPU before / after |
| --- | ---: | ---: | ---: | ---: | ---: |
| Connected tray | 6.801 | 7.016 | 5.148 | 5.344 | 0 / 0.262 |
| Files, app process | 6.930 | 7.129 | 5.230 | 5.414 | 0.071 / 0.214 |
| Files, WebView2 | 184.238 | 179.523 | 124.836 | 120.984 | 1.420 / 1.551 |
| Files, tree | 191.168 | 186.652 | 130.066 | 126.398 | 1.490 / 1.764 |

Tray private bytes grew by 0.215 MiB. The CPU delta came from two nonzero
intervals out of 15. All other tray intervals and both tray medians were zero.
There was no active browser or directory lease in this state. Single short
samples do not establish a persistent change. Median tray app handles were
339 and 342. Three additional cycles of restoring, connecting to Files and
closing yielded 344/344/343 and 343/346/347 handles respectively, with
20/20/19 and 20/20/20 threads. All restores retained the connection. These
counts do not measure Tokio tasks. The candidate phone's background PSS with
the two desktop builds was 85.286 and 85.225 MiB (six samples each with
instrumentation). That comparison isolates the desktop change only.

Only the candidate can display a document catalog. At 1,200 entries the tree
median was 187.992 MiB private commit and 126.812 MiB private working set,
peaking at 216.602 and 153.828 MiB. After eight refreshes, a theme change,
selection and a resize, medians were 208.121 and 145.969 MiB. The native
process held 373 handles and 20 threads at both points. Most of the increase
was in WebView2. This short run cannot distinguish renderer retention from
growth over longer sessions. Three separate live engine reads took 1.80,
1.98 and 1.73 s during a build. PDF and thumbnail responses were 12,379 and
2,863 bytes. No background thumbnail cache is maintained.

### Native Windows transfers after the long-path correction

Tested 998e312 on 2027-01-01 with the isolated debug Tauri build and the
side-by-side debug app on a fresh API 37 emulator using host graphics and
four virtual CPUs. No build ran during this check. This is a different AVD
configuration from the paired desktop comparison. The pre-explorer baseline
has no corresponding SAF transfer operation. Do not infer relative speed.

In target/perf/explorer-3b2c7e80, 110 files (2,223,489 bytes) and 22
subdirectories took 47.807 s to upload and 23.727 s to return through
the native folder dialogs. Times run from native confirmation to observing
completion and include enumeration and publication. Relative directory
and SHA-256 manifests matched on all three sides. The smaller five-file
probe also passed. The junction probe delivered no files.

The following are observed maxima in short sampling windows, not guaranteed
whole-operation peaks. MiB values exclude the debug console. Use the raw
processes.csv files in that run to separate the native host and WebView2.

| Sample | Host private bytes | Host private working set | Tree private bytes | Tree private working set |
| --- | ---: | ---: | ---: | ---: |
| Recursive upload | 14.52 | 10.33 | 270.95 | 117.59 |
| Recursive download | 19.16 | 12.73 | 261.90 | 117.13 |
| After cancellation | 16.30 | 11.78 | 259.06 | 117.95 |
| Resumed 96 MiB upload | 20.95 | 16.38 | 260.86 | 121.80 |
| 96 MiB download | 19.06 | 14.38 | 244.94 | 125.20 |

After cancellation the native host showed 705 median handles and 28 threads,
against 707 and 36 during recursive upload. Its median private working set
was 11.73 MiB after cancellation. This does not demonstrate full return to
idle. No forced memory reclamation was used. The upload reused 16 MiB and
transmitted the remaining 80 MiB in 130.809 s including revalidation and
finalization (0.61 MiB/s). The 96 MiB return took 56.112 s (1.71 MiB/s)
and its SHA-256 matched the original. Speed varied considerably. A single emulated
run is insufficient to attribute this slowdown to the checkpoint protocol.

### Galaxy A26 wireless checks

The A26 ran API 37 and the isolated debug app. Data used the phone's
hotspot. USB carried instrumentation and independent fixture checks.
Three complete reads of 1,200 unique children took 2.328, 2.385 and
2.254 seconds. In the revocation rerun they took 2.447, 2.322 and 2.301
seconds. The two raster responses were 12,379 and 2,863 bytes.

The isolated Windows development application transferred 110 files
(2,223,489 bytes) and 22 directories using the native dialogs. Upload
took 20.473 seconds and download took 17.810 seconds from picker confirmation
to observed completion. Short samples reached 285.36 and 276.03 MiB tree
private commit and 123.87 and 125.42 MiB private working set respectively.
The mixed Explorer drop added one sibling file. Both folder round trips
matched relative paths, empty directories and SHA-256. The 96 MiB process
death test reused 79 MiB and verified the final hash. These development
measurements are separate from release-profile idle results.

USB charging, the hotspot and instrumentation prevent a reliable estimate
of battery drain attributable to OpenLink. No isolated power reading was taken.

### Matched release-profile desktop samples on the A26 hotspot

Compared c187385 with the application code at 998e312. Both used a separate
Tauri identity, ephemeral pairing keys, an explicit Wi-Fi listener, advertising
off and WebView2 automation. The same side-by-side Android debug package
and synthetic grant were used for both. These are optimized desktop builds,
not signed production packages. Memory is median MiB. CPU is mean percent
of one core. Open samples used Files transfers for 12 seconds, then the
window was released for 15 seconds. Neither run forced memory reclamation.

| Metric | Baseline | Candidate |
| --- | ---: | ---: |
| Connected tray private commit | 5.883 | 6.012 |
| Connected tray private working set | 4.492 | 4.605 |
| Tray handles / threads | 338 / 22 | 333 / 22 |
| Tray CPU | 0.000% | 0.000% |
| Open tree private commit | 226.012 | 246.438 |
| Open tree private working set | 90.230 | 91.340 |
| WebView2 private commit | 220.00 | 240.35 |
| WebView2 private working set | 85.68 | 86.75 |
| Open tree CPU | 0.312% | 0.737% |
| Android background PSS, six samples | 100.786 | 99.538 |

In sample six, the largest WebView2 process accounted for 19.78 MiB
of the commit increase with a 0.10 MiB increase in its private working
set. The candidate's CPU samples over 1% were in WebView2. Both open
runs had median CPU of zero. These short runs show a commit regression
and intermittent activity. They cannot establish a sustained CPU change.
The phone numbers measure the same app under different desktop peers.

Across three window recreation cycles, tray handles were 338, 354, 357
on the baseline and 336, 352, 353 on the candidate. With the 1,200-item
catalog open, the candidate tree used 266.43 MiB private commit and
122.65 MiB private working set. After eight refreshes the medians were
257.23 and 136.86 MiB. Native median handles stayed at 385.

On a separate 384 MiB test, cancellation retained 51 MiB. Retrying sent
333 MiB in 11.712 s (28.43 MiB/s). The return took 11.667 s (32.91 MiB/s).
Times include verification and publication from native picker confirmation
through observed completion. The final SHA-256 matched. Sampled tree peaks
for private commit / private working set were 270.35 / 123.90 MiB during
upload and 272.95 / 124.42 MiB during download. Immediately after cancellation
the medians were 258.87 / 113.36 MiB with 689 native handles, above the
pre-dialog idle sample. Native dialogs load additional shell components.
This does not establish complete recovery after cancellation.
