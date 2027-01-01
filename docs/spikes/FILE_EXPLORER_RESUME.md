# Remote file explorer handoff

## Physical verification, 2027-01-01

This supersedes the older A26-unavailable notes. Application code is unchanged
since 998e312. On top of 220e72f, 728a96b adds physical interop and fixes
the test race after a restored grant. d814691 updates screenshots and notes.
See [results](../DEVELOPMENT_STATUS.md#physical-galaxy-a26-on-the-phone-hotspot)
and [measurements](../PERFORMANCE.md#galaxy-a26-wireless-checks).

- A26 API 37 over the phone hotspot, debug package only. Owner selected
  Documents/OpenLinkSynthetic. Native provider, SAS pairing, transfer,
  restore, cancellation and revocation tests passed. The first restore
  attempt raced a reset. The test now waits for the control epoch.
- Ignored local evidence under target/perf/explorer- with suffixes 1c01a89d
  (dialogs), b55edef1 (Explorer drops), ea9a211f (process death), 55cea58b
  (reserved names), 04231f54 (UI), 27d40fb1 (public synthetic captures),
  25d2dae7 and 3198f819 (paired release-profile comparison), c6a92359
  (384 MiB verified round trip). Never commit raw captures or test profiles.
- d34a4b4 records performance. After the approved reboot the real provider test
  passed, and the expired synthetic private part was removed on startup.
  d3371ec adds opt-in read-only pairing. 29c4d5c7 verified a read-only drop
  with disabled confirmation and a disconnected drop without auto-send on
  recovery. 170091c adds the Android captures. 351261c3 covers desktop
  permission-off screens and both Overview themes. Earlier active-feature
  captures with the current sidebar were retained. A complete refresh of
  active-feature screenshots and final release review are still pending.
- **Blocked on the Wi-Fi interruption retry.** In 6f6c77a7 the owner toggled
  laptop Wi-Fi during an 896 MiB upload. It stopped at 92 MiB, reconnected
  and displayed the shared root. No destination file was published. The
  harness looked for the child before the root arrived and timed out.
  Its unpair cleanup invalidated the prefix. The owner asked to leave Wi-Fi on.
  Do not disconnect it or change Windows location settings.
- When the owner is ready for another interruption, verify the current USB
  transport, paired test network and synthetic-only grant. Use the isolated
  release-profile target and local target/a26-wifi.cjs with the updated
  transport and fresh run ID. It now waits for the root and reopens it before
  retry. Verify that no destination was published, the resumed count is
  positive and the resulting SHA-256 matches before forgetting the test PC.
  Large disposable payloads were removed. The side-by-side app and small
  synthetic directory remain for retesting. Keep the signed application
  untouched. Do not reuse old transport IDs, sign or publish before gates pass.

## Earlier checkpoint, 2027-01-01

F9 partially verified, F10 documentation updated. This section supersedes
earlier restart-only notes, long-path failures and older next-step lists.
Base c187385 and checkpoint 1528d6d are intact. Gallery and reply fixes
e11ed2b and 7bd7bea, negotiated resume 0b8c3d3, breadcrumb fix e59047f,
Windows path fix 998e312 and evidence ccc2ea3 are on this branch.

- Strict Clippy passed. Rust core and desktop passed 207 tests before the
  path regression, then 12 enabled desktop tests passed including that
  regression. Kotlin passed 71 core and six JVM interop tests. Android
  passed both loopback tests after the debug packages were precompiled.
  The first attempt was killed at startup amid system-wide emulator ANRs.
- The sluggish two-core emulator showed the corrected 815 px breadcrumb
  and keyboard navigation, but PDF rasterization fell back to metadata.
  The earlier PDF and image raster checks passed. The harness timed out
  at 83 files on the slow emulator. Do not use that run as a completion.
- On a fresh API 37 emulator with host graphics and four virtual CPUs,
  998e312 passed two native Windows dialog round trips. The original
  110-file shape included 22 directories, empty subtrees, Unicode, duplicate
  basenames and a path longer than 260 characters. Android and Windows
  manifests matched. Junction traversal was rejected. A cancelled 96 MiB
  upload reused 16 MiB and downloaded with an identical SHA-256.
  Evidence is under target/perf/explorer-4e58f325 and explorer-3b2c7e80.
  See [measurements](../PERFORMANCE.md#native-windows-transfers-after-the-long-path-correction).
- Next use the Galaxy A26 checklist below. Verify Windows Explorer drops
  on an uninterrupted desktop with a synthetic source and a visible test
  destination. Cover mixed selections, duplicate consumption, conflicts,
  cancellation, read-only denial and disconnect. Prior attempts were
  obstructed and did not prove delivery. The desktop was in active use
  at the last check. Do not interfere with owner input.
- Recheck competing source edits, link substitution, actual low space,
  Wi-Fi loss and reboot, plus matched release-profile memory, sustained
  task counts and device power. No A26 was visible. Do not release or
  claim conditional replacement, outbound native drag or full shell integration.

## F0 and F1

Clean branch feat/remote-file-explorer from c187385. The six local performance commits
start at 5cfb4e2 above 5f4fbdf. Calling stays at b069a3f. No release or signing changes.

API 37 disposable emulator, system com.android.externalstorage/.ExternalStorageProvider
owns com.android.externalstorage.documents. Documents directory flags 16716 and
directory MIME observed via shell, which does not prove an app grant. No A26 listed.
Restarting the sandbox-started ADB server on the host resolved emulator unauthorized.
Use D:\Android Studio\jbr, offline Gradle --max-workers=1 -PopenlinkSideBySide=true
(debug .webcamtest only), Cargo -j1. Never replace the existing production package.

[SAF](https://developer.android.com/training/data-storage/shared/documents-files)
requires persisted grants and [tree restrictions](https://developer.android.com/about/versions/11/privacy/storage).
[Document flags](https://developer.android.com/reference/android/provider/DocumentsContract.Document)
vary by item. [DocumentsContract](https://developer.android.com/reference/android/provider/DocumentsContract)
supports descendant checks and changed IDs. [AOSP](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/com/android/internal/content/FileSystemProvider.java)
chooses unique names for create and rename, with no conditional replace primitive.
Reject other authorities before querying. Never derive paths from IDs.
[Outbound shell drag](https://learn.microsoft.com/en-us/windows/win32/shell/clipboard)
would require delayed IDataObject streams and cancellation across process lifetimes.
Defer it and use Download.

Next implement F2 trust persistence, grant validation and Files settings. Follow with
an independent capability on the pinned Gallery transport, using the existing file stream
pipelines. Reuse baseline evidence in docs/PERFORMANCE.md and DEVELOPMENT_STATUS.md.

## F2

Files > Shared folders, verified system authority, persisted grants and atomic per-PC access
alongside trust. Initial side-by-side :app:compileDebugKotlin passed. Exercise the actual picker
and revocation after wiring. F3-F5 edits in progress in DocumentTree, ExplorerWire and engine.

## F3 to F5

2c65bdc contains folder consent. Added explorer_open/reset, OLX1 token isolation, bounded
sequential requests, paged immediate-child queries, read/write checks, opaque lease-local
handles, staging and the existing SHA-256 file pipelines. Same-share moves only. Streamed
file copies verify by rereading the destination. Shared fixtures and the Kotlin suite passed
(69 tests), plus debug and debug test packaging before adding PDF and live interop test.
The initial JVM negative test showed duplicate JSON keys survived parsing. Added a raw
field count to the strict scanner for flat explorer requests and reran successfully.
The Windows directory pin test hit sandbox restrictions on an ancestor of the temp folder.
The same host probe passed. Test now uses the writable workspace.

Next finish F6 to F9 testing. Run cargo test --offline -j 1 -p openlink-core -p openlink-desktop
(target/tests-explorer.log), regenerate bindings, npm run build and node scripts/explorer.test.mjs
from apps/desktop. Rebuild Android with :core:test :app:assembleDebug :app:assembleDebugAndroidTest.
Run SharedFoldersTest with -e e2e explorer after picking OpenLinkSynthetic on the disposable
emulator. Run ignored explorer_device with OPENLINK_TEST_ADB set. No resume, overwrite,
cross-share moves or outbound drag. Large transfer and resource results pending.

## F6 to F9

cee5154 integrates the pinned binary transport, file pipelines and isolated PDF renderer.
Rust core + desktop 198 passed, 2 ignored including the real clipboard and throughput
benchmark. Generated 69 commands. Production build and the Edge interaction test passed
with 1,201 synthetic rows at 1060x700 dark and 800x560 light. PNGs in target/explorer-ui.
The first Edge test lacked listener and clipboard mock state. Fixed test data.
Repeat after the transfer-summary change. Side-by-side grad-explorer3.log succeeded,
including the Settings entry needed for revoking shares after unpairing. OpenLinkSynthetic
is the only permitted emulator fixture. The physical A26 was absent.

## F9 recovery checkpoint

c98f094 adds the Files browser. fad171c updates Android stream checks and makes
Settings accessible without a paired PC. The disposable API 37 image remained
available, with the side-by-side package, one OpenLinkSynthetic persisted grant,
a Catalog containing 1,200 files, preview.png and preview.pdf. SharedFoldersTest
covered grant validation, fresh handle scope, read-only denial, create, read,
rename, copy, move, permanent delete and lost authorization before publication.

The opt-in Rust test paired with Android using a fresh ephemeral identity over
10.0.2.2, verified SHA-256 on 1 KiB and 64 MiB round trips and unpaired
(target/explorer-live.log). The first catalog test stalled after cancellation
despite reconnecting with no partials. The test process was stopped after
verification. The disk reader was waiting for a buffer from the cancelled sender.
Closing both channels before joining fixed the stall. The second run
(target/explorer-recovery.log) passed in 28.66s including repeated catalog reads,
JPEG and PDF preview, cancellation at 2 MiB, reconnect and empty-folder assertion.
The updated production UI build, IPC check and Edge interaction script passed.
Progress mock needed structuredClone to simulate a fresh IPC snapshot.

Next run isolated Tauri process and background measurements, recheck the Rust
suite, retire the emulator, and consolidate the threat review and user docs.

## Reproducing the synthetic run

Use an empty disposable Medium_Phone_API_37.0 AVD on emulator-5554. Start with
-read-only -no-snapshot -cores 2 -memory 2048. Under apps/android build with
gradlew.bat --offline --max-workers=1 -PopenlinkSideBySide=true :core:test
:app:assembleDebug :app:assembleDebugAndroidTest. Check output-metadata.json
for io.github.hellcatxyz.openlink.webcamtest and its .test companion before
installing the two debug APKs. Use adb -s emulator-5554 explicitly.

1. Create only Documents/OpenLinkSynthetic and pick it through Files on the emulator.
   Leave the label unchanged. Use no existing paired PC. For catalog coverage add
   Catalog with 1,200 synthetic children, preview.png and a small preview.pdf.
2. Run shell am instrument -w -e e2e explorer -e class
   io.github.hellcatxyz.openlink.SharedFoldersTest
   io.github.hellcatxyz.openlink.webcamtest.test/androidx.test.runner.AndroidJUnitRunner.
3. Set OPENLINK_TEST_ADB to the full host platform-tools adb.exe path. From the root
   run cargo test --offline -j1 -p openlink-core --test explorer_device -- --ignored
   --nocapture --test-threads=1. Set OPENLINK_TEST_CATALOG=1 for the second run.
   The QR and comparison code stay out of logs. The test exchanges synthetic content,
   unpairs and clears its permissions. Verify the final Android instrumentation result.
4. Use adb -s emulator-5554 emu kill after finishing. Never run the ignored test on
   a normal app profile. Do not install either artifact over a production package.

## Desktop verification

398106b fixed backpressured cancellation. 111198d counts acknowledged transfers,
stores each native drop as one unit and expands Edge coverage. The isolated local
release-profile run used a disposable copy under target/explorer-host, a separate
identifier, memory-only generated identity and loopback-only listener. Initial
harness compile marked the wrong config mutable. First navigation looked under
the Settings nav group. Corrected in the disposable harness and used Ctrl+5.
Run 344e85af paired, opened OpenLinkSynthetic in Files, displayed 1,200 entries,
refreshed five times, previewed PDF, switched to Transfers, closed the window,
sampled tray and background, reopened still connected, unpaired and exited.
See docs/PERFORMANCE.md. No comparison to production hardware is implied.
The isolation adaptations are absent from product source. The optimized test
build took about 11 minutes after building core. Reuse these results for this
revision. Do not reuse a test binary to report future revision measurements.

## Authorization hardening

4baf679 adds 13 shared request examples. 2fbd5bf enforces sequential page offsets
and retires stale handles after move, rename and delete. The app now also requires
the PC to advertise the explorer capability. Android grad-explorer4.log succeeded
with 70 Kotlin tests, debug APK and debug test APK. One Kotlin unused runCatching
result warning in the best-effort partial cleanup. Reinstalled only the checked
.webcamtest packages on emulator-5554 and reran the SharedFoldersTest class.
The runner reported OK (3 tests), with interop gated on a QR argument. The two
standalone methods include actual provider storage refusal at 2^53-1 bytes and
recreation of the same folder label. The separate Rust-driven test passes the QR.

A third test mode uses OPENLINK_TEST_REVOKE=1 with the catalog fixtures. The test-only
Android instrumentation watches two short-lived markers in its own private cache.
The Windows test sends those via run-as for the debug package only. Check for an
empty roots response, denied old handle, and no partial after restoring access.

## F9 and F10

3845861 adds opt-in device tests. aed3208 holds native guards until transfer workers
finish. 8dacb36 uses real read access on Windows. The original zero-access directory
open allowed a rename. Denying write sharing everywhere blocked finalization. Allow
write sharing on the destination directory only, and deny delete sharing throughout.
The synthetic NTFS junction probe and the real no-replace publication regression passed.
The first failed staging probe left a two-byte fixture, subsequently verified and removed.

All three live modes passed on the updated Android and Rust engine builds. Logs under
target are explorer-live-final, explorer-cancel-final and explorer-revocation. The last
mode revoked access after 2 MiB, verified empty roots and denied the stale handle,
then restored permission and verified no partial. Repeat SHA-256 matched both sizes.
The A26 never appeared. Stopped the disposable emulator. adb devices returned empty.
Rust tests-explorer-verified.log had 203 passed and three ignored, including the
separately run device test. The other two require the real clipboard or standalone
throughput benchmark. See docs/PERFORMANCE.md and docs/THREAT_MODEL.md.

### Current checkpoint

Local documentation in cb8f82c. cfe2b63 checks the whole recursive work queue before
adding children and tests that mixed native drops can only be consumed once. Fixed
two nested condition warnings. Final checks on the feature branch passed with
cargo fmt --all -- --check, cargo clippy --offline -j1 -p openlink-core -p
openlink-desktop --all-targets -- -D warnings, and cargo test --offline -j1
-p openlink-core -p openlink-desktop (205 passed, three opt-in tests ignored).
See target/explorer-lint-final.log and target/tests-explorer-complete.log.
Rechecked the 69-command IPC manifest and git diff c187385 --check. No emulator
remains running. The live emulator and optimized Tauri measurements precede
the final Windows guard and queue edits. Keep the validation caveats below.

### Remaining release work

1. Repeat on the A26 using side-by-side debug and an owner-picked synthetic folder,
   also testing process death, reboot, external permission loss, Wi-Fi changes,
   simultaneous phones and vendor flags. No production app replacement.
2. Exercise native drops and recursive upload/download with real Windows dialogs
   in a disposable profile. Check long paths, links, concurrent conflicts and
   interruption after finalization. The automated round trips use native engine
   calls, not the drag/drop or folder picker path. Verify large on-phone copy near
   the metadata request timeout and recheck outcomes after any lost response.
3. Repeat the paired tray and UI comparisons against c187385 under identical
   profiles without automation overhead, with final code and release-equivalent
   APKs. Collect sustained handle and task counts and device power. Re-run the
   full Android regression matrix including the previously known Gallery assertion.
4. Restart from byte zero only. There is no negotiated resume checkpoint or safe
   conditional replace. No native outbound drag, cross-share move or Android folder
   copy. Inspect destinations after interrupted actions before manually retrying.
   Review these limitations before considering a release. No versions changed.

## Continuation after 1528d6d ? negotiated transfers

Retained the 14 explorer commits on c187385 and the separate b069a3f research.
Added optional explorer_resume, receiver-private prefixes and fresh full-content
verification before publication. Eligibility is 8 MiB to 1 GiB, seekable local
storage and a pinned source revision. No replacement or automatic retry of writes.
Kotlin core tests and side-by-side APK builds succeeded. Next run both live prefix
tests, native recursive UI tests and matched isolated desktop measurements.
No A26 appeared on the initial ADB check. See later entries for final evidence.

Windows Rust suite passed 207 tests. Emulator-only tests passed with 1,200
entries, PDF and thumbnail, 64 MiB upload from byte 8,388,608 after cancellation,
download from byte 4,194,304 and matching SHA-256. On revocation after 8 MiB
the old handle failed, no roots were returned and the restored upload started
at zero. The Gallery revision and RemoteInput regressions are fixed in e11ed2b
and 7bd7bea. Next use the two isolated dev-profile builds in target/resume-base
and target/resume-next for the same connected UI measurements.

## Native Windows continuation

Resume code 0b8c3d3 passed live cancellation and reauthorization tests.
The matching debug build and c187385 were measured under target/perf/explorer-
c4feed07 and fc7bb242. See PERFORMANCE.md. Real screenshots showed a clipped
current breadcrumb in the small viewport, corrected in e59047f. The updated
frontend build and Edge interaction assertions passed. Playwright rejected
the test key name Alt+Left after sampling. Use Alt+ArrowLeft.

Native upload dialog accepted 110 synthetic files and 22 subdirectories.
Phone-side find and sha256sum matched the source manifest. adb pull itself
failed beyond MAX_PATH. The original OpenLink download stopped after two files
at that long path. Next verify the pinned verbatim path correction and repeat
the native download against Batch-f291888e on this disposable emulator. The
native test helpers are local only (target/resume-host.cjs and ol-picker.ps1).
Explorer drag was obstructed by other active windows. Pointer movement alone
did not yield a confirmed drop. Do not count it as passing.

## Recovery checks and physical procedure

At 998e312 the focused Windows suite passed 12 tests, including a deep
no-replace commit and a simulated competing filename. The Windows dialog and
API 37 debug app on 0b8c3d3 also tested a 96 MiB process interruption. After
force-stopping only the debug package mid-upload, launching MainActivity
reconnected, retained the picker permission and reused 9 MiB. Android's
SHA-256 matched Windows. A separate native download returned four distinct
files including _CON.txt and _aux.log. This was emulator testing only.

### Galaxy A26 checklist

1. Connect the A26, unlock and approve USB debugging if prompted. Run
   `adb devices -l`, then `adb -s SERIAL shell getprop ro.product.model`.
   Replace SERIAL with the verified Samsung serial throughout. Do not use
   an unqualified install, clear, force-stop or uninstall command.
2. From apps/android with the two release signing environment variables
   unset, run `.\gradlew.bat --offline --max-workers=1 -PopenlinkSideBySide=true :app:assembleDebug`.
   Read app/build/outputs/apk/debug/output-metadata.json and verify the
   applicationId is exactly `io.github.hellcatxyz.openlink.webcamtest`.
   Only install that APK via `adb -s SERIAL install -r app/build/outputs/apk/debug/app-debug.apk`.
   Stop on signature mismatch. Do not replace or remove the signed application.
3. Create a fresh empty synthetic subfolder under Documents. On the phone,
   authorize local networking and pair the debug app with the isolated test
   PC over Wi-Fi. Check the comparison code on both devices. Use Files to
   pick only that subfolder and allow only the test PC. Check that no roots
   appear before consent. Start read-only, test denied writes and enable edits.
4. Drop one file, several files, a folder and a mixed selection from a dedicated
   Explorer test folder. Check the destination, cancellation and skip/keep both,
   select Download into a fresh test directory, and compare relative names,
   empty folders and SHA-256 via Get-FileHash. Include a Unicode name, 1,200
   small files and a 96 MiB synthetic file. Check move, copy, rename, previews
   and confirmed deletion on synthetic copies only.
5. Interrupt each direction after visible progress. Try Wi-Fi off/on, an app
   restart and `adb -s SERIAL shell am force-stop io.github.hellcatxyz.openlink.webcamtest`.
   Relaunch, inspect both folders and reselect the original missing file.
   Verify reused bytes only on eligible seekable files and equal final hashes.
   Change source contents and recheck. Revoke the PC while transferring.
   Verify no further publication, no roots or old handles and no prefix reuse
   after regrant. Test unpairing and removing the folder permission separately.
6. With owner present, reboot normally, unlock and verify the surviving Android
   grants. Recheck the Samsung provider flags and observe any unsupported
   operations. Run scripts/measure-android.ps1 with the explicit serial and
   debug package. Repeat matched idle and transfer samples, record device
   power only with a suitable meter, and revoke the synthetic share afterward.
