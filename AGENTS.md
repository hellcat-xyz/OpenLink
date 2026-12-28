# OpenLink development guidelines

Use this file for repository-wide Codex guidance. Keep `.kiro/` as historical context and preserve the local skills under `.agents/skills/`.

## Git

- Write short, natural, imperative subjects. Prefer 3–7 words and fewer than 50 characters. Skip conventional-commit prefixes (`feat:`, `fix:`, `chore:`), milestone identifiers, and boilerplate. Examples include “Improve frame pacing” and “Fix album artwork”.
- Keep each commit focused on one meaningful change. Add a body only when it provides necessary technical context. Omit AI attribution.
- Never push, tag, publish, or rewrite Git history without explicit authorization. Preserve published history and existing valid changes.

## Engineering

- Prioritize responsiveness and low CPU, RAM, GPU, and battery use, especially at idle. Allocate expensive resources on demand and release them promptly. Prefer native APIs and hardware acceleration where supported.
- Preserve the Rust backend and low-memory tray lifecycle. The memory saver releases the window and WebView2 while the engine stays active. See [architecture](docs/ARCHITECTURE.md) and [decisions](docs/DECISIONS.md), especially D-27.
- Keep protocol logic in the Rust core and pure Kotlin core. The desktop UI uses generated, typed Tauri IPC for backend access. Keep wire changes, both implementations, and shared fixtures in sync. Follow the [protocol specification](protocol/specification.md) and [contribution guide](CONTRIBUTING.md).
- Preserve backward compatibility where practical. Reuse existing components and APIs. Avoid unnecessary dependencies, abstractions, and rewrites. Document the purpose and license of any new runtime dependency in [decisions](docs/DECISIONS.md).

## Privacy and security

- Keep normal use independent of accounts, telemetry, analytics, ads, subscriptions, centralized servers, mandatory internet, root, and ADB. Keep device communication direct, mutually authenticated, and encrypted. Avoid automatic third-party requests and bundle assets locally.
- Require explicit, revocable, per-device consent for sensitive capabilities. Grant least-privilege OS and IPC permissions. Preserve pinned TLS verification, platform key storage, protocol limits, and untrusted-input handling. Use synthetic test data and keep secrets and private contents out of logs, fixtures, and commits. Follow the [threat model](docs/THREAT_MODEL.md) and [security policy](SECURITY.md).
- Never access the owner's permanent Android signing key. Use debug or unsigned artifacts for development. Release signing is owner-only. See [release procedures](docs/RELEASING.md).

## UI and design

- Preserve OpenLink's Raycast-inspired design system and its own identity. Reuse existing primitives and tokens, Geist fonts, and the free MIT-licensed Hugeicons Stroke Rounded set. Keep layouts responsive, compact, and consistent across dark, light, and system themes.
- Keep copy useful and controls functional. Support keyboard navigation, visible focus, accessible labels, and reduced motion. Inspect the rendered interface across relevant themes and window sizes for UI changes.
- Use applicable [local frontend skills](.agents/skills/) for design, React performance, composition, and accessibility review. Apply React guidance to the Tauri app and skip Next.js and server-rendering guidance.

## Workflow and verification

- Read the existing implementation, relevant decisions, and [development status](docs/DEVELOPMENT_STATUS.md) first. Keep investigations and updates concise. Reuse valid research and test evidence and run incremental builds and focused regressions appropriate to the change.
- Verify changed behavior at runtime through its normal entry points. Cover failure cases for security-sensitive changes. See the [build and test commands](README.md#building-from-source).
- Measure performance before and after optimization under comparable conditions. Report what was actually run and distinguish estimates, emulator results, and physical hardware verification. Never invent results or report estimated network queueing as glass-to-glass latency.
- Record significant changes, verified results, and open issues concisely in [development status](docs/DEVELOPMENT_STATUS.md). Link detailed reports when available.
