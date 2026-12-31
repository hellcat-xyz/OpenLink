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
