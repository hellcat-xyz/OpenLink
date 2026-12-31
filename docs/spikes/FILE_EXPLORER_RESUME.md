# Remote file explorer handoff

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
