# Changelog

All notable changes are listed here. The project has not published a release yet.

## [Unreleased]

### Fixed

- Received files are finalized with a single atomic no-replace move; an existing file,
  directory or link is never overwritten, also under concurrent finalization. There is no
  check-then-rename fallback.
- Cancelling a transfer stops the storage worker on both platforms: chunks still queued are
  discarded and no file is finalized after the cancellation. Files committed before it are kept.
- Android: a storage or source failure always ends the transfer instead of hanging on a full
  queue; worker threads are interrupted and joined with a time limit.
- Android: a received file counts as delivered only after MediaStore confirms publication.
- Clipboard: received text is revalidated (permission, newest transfer, connection, expiry,
  session) right before it is applied; an older completion no longer overwrites newer state; a
  failed automatic write falls back to the manual Copy notification (Android) or toast (Windows).
- Windows: the window-ready fallback timer acts only on the window that started it.

### Changed

- Windows: only photos, videos, audio, PDF and plain text open directly from OpenLink; other
  types are available through Show in folder. Received files carry Mark of the Web
  (`Zone.Identifier`, zone 3) on NTFS.

## 0.1.0 (in development)

Initial feature set: QR pairing with SAS confirmation, TLS 1.3 with pinned identities,
automatic reconnection, battery and device information, notification mirroring, clipboard
sharing, bidirectional file transfer, tray mode that releases the window.
