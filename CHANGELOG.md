# Changelog

All notable changes are listed here. Versions follow [SemVer](https://semver.org/).

## [Unreleased]

## [0.4.0-alpha.1]

See the [release notes](docs/release-notes/v0.4.0-alpha.1.md).

- Use an approved front or rear Android camera in the desktop preview or the optional Windows 11 virtual camera.
- Negotiate hardware-dependent capture modes and show target, incoming and rendered frame rates.
- Enable supported zoom, exposure and flashlight controls in eligible capture modes.
- Prevent stale camera output after decoding resets or frame expiry.

## [0.3.0-alpha.1]

See the [release notes](docs/release-notes/v0.3.0-alpha.1.md).

### Added

- Browse authorized Android photos, videos and albums from Windows with Gallery.
- View full-size photos on demand and play compatible videos through a seekable connection.
- Download individual items, selections and albums through the existing Files workflow.
- Per-device Gallery permission on Android, including selected-media access where supported.

## [0.2.0-alpha.1]

Release notes: [docs/release-notes/v0.2.0-alpha.1.md](docs/release-notes/v0.2.0-alpha.1.md).

### Added

- Notification replies through the notification's own `RemoteInput` reply action, with opaque,
  single-use, per-revision reply ids. The PC reports "submitted", never "delivered".
- Media controls: active media sessions with title, artist, album, artwork and progress; play,
  pause, previous, next and seek as supported by each player; player selection. New Media page
  (Ctrl+6) and a now-playing row on Overview.
- Ring phone for up to 30 seconds from Overview, Devices and the command palette, with the
  phone's actual state (ringing, suppressed by silent mode or Do Not Disturb, stopped) and a
  Stop ringing action on both devices.
- New per-device permissions, off by default on both devices: Reply to notifications, Media
  controls, Ring phone and Screen mirroring.
- View-only Android screen mirroring on Windows with per-session Android consent, H.264,
  fullscreen, adaptive quality and bounded queues. Frame rate and latency depend on hardware
  and network conditions.
- Protocol: capabilities `replies`, `media`, `ring`, `screen`; optional `feature_state` flags and
  `notification.reply`; messages `notification_reply(_result)`, `media_state`,
  `media_artwork`, `media_control(_result)`, `ring_request`, `ring_stop`, `ring_state`.
  0.1 peers keep working and receive none of them.

### Fixed

- Restore album artwork in the desktop media viewer and authorize the matching IPC commands.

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
