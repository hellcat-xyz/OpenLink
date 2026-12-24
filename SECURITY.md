# Security policy

OpenLink is pre-release software (0.1.0). Only the latest commit on the default branch receives
fixes.

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub's **Report a vulnerability** button
(Security › Advisories) on this repository, not in a public issue. Include the affected
component (desktop, Android, protocol), the version or commit, and steps to reproduce. Use
synthetic data in reports; never send real notification, clipboard or file contents.

You will get an acknowledgement when the report is read. There is no bug bounty.

## Scope

In scope: the wire protocol and its implementations, pairing, trust storage, TLS verification,
file transfer (name handling, integrity, finalization), clipboard and notification handling, and
the desktop IPC surface.

Out of scope: attacks that need an already compromised PC or phone account, Android's own
restrictions (for example redacted one-time codes), and Windows Firewall configuration.

The design and the threats it addresses are in [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md)
and [protocol/specification.md](protocol/specification.md).
