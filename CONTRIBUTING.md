# Contributing

Issues and pull requests are welcome. OpenLink is maintained by one person, so small, focused
changes are reviewed fastest.

## Before you open a pull request

- Keep the change to one purpose. Discuss larger features or new dependencies in an issue first;
  every new runtime dependency needs a license from the allowed list and an entry in
  [docs/DECISIONS.md](docs/DECISIONS.md).
- Add or update tests for behavior changes, including failure cases for anything that touches
  transport, verification, pairing, trust storage or file writes.
- Protocol changes update [protocol/specification.md](protocol/specification.md) and the
  fixtures in [`protocol/fixtures/v1`](protocol/fixtures/v1) in the same change, in both the Rust
  and the Kotlin implementation.
- Run the checks from [Building from source](README.md#building-from-source): Rust format, lint
  and tests, `npm run typecheck`, `gradlew :core:test :app:assembleDebug`, and
  `scripts\interop.ps1`.
- Use synthetic test data only. Never commit keys, keystores, `local.properties` or real
  notification, clipboard or file contents.

## Rules that are not negotiable

No accounts, servers, telemetry or third-party network requests; no weakened TLS or
certificate verification, not even in tests; no secrets in logs. See
[SECURITY.md](SECURITY.md) for reporting vulnerabilities.

By contributing you agree that your contribution is licensed under the [MIT license](LICENSE).
