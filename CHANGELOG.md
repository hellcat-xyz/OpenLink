# Changelog

All notable changes are listed here. Versions follow [SemVer](https://semver.org/).

## [Unreleased]

## [0.1.0-alpha.1] - 2026-12-24

First public alpha. Release notes: [docs/release-notes/v0.1.0-alpha.1.md](docs/release-notes/v0.1.0-alpha.1.md).

### Added

- QR pairing with a six-digit confirmation code; TLS 1.3 with pinned device identities;
  automatic reconnection; per-device permissions and revocation.
- Battery and device information; notification mirroring with optional Windows notifications
  and dismissal; clipboard sharing in both directions; bidirectional file transfer with SHA-256
  verification; tray mode that releases the window.
- Android release signing configured from outside the repository (`docs/RELEASING.md`). The
  APK is signed with the permanent release key (scheme v3, RSA 4096, certificate SHA-256
  `958167c050dcb2692ad15c7d866008c9d400628a6fb53ef2c378f73f33268def`); the Windows installer is
  not code-signed.

### Fixed

- Received files are finalized with a single atomic no-replace move; an existing file,
  directory or link is never overwritten, also under concurrent finalization.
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
