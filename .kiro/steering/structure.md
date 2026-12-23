---
inclusion: always
---

# OpenLink — Repository Structure

```
OpenLink/
├─ Cargo.toml                 Rust workspace (members: crates/*, apps/desktop/src-tauri)
├─ crates/
│  ├─ openlink-core/          Networking engine. No Tauri dependency.
│  │  ├─ src/protocol/        Wire types, decoding, validation, codec config (pure, no I/O)
│  │  ├─ src/session/         Per-connection state machine and liveness
│  │  ├─ src/transport/       Listener, TCP (M1 loopback), TLS + verifiers (M2)
│  │  ├─ src/{identity,trust,pairing,discovery}/   M2
│  │  ├─ src/engine.rs        Public facade (M2)
│  │  └─ tests/               Integration tests over loopback
│  └─ openlink-cli/           Developer tool: dev server, ping client, later pairing/diagnostics. Never shipped to users.
├─ apps/
│  ├─ desktop/                Tauri 2 app (M3)
│  │  ├─ src/                 React frontend: components/, features/<feature>/, lib/
│  │  └─ src-tauri/           Tauri glue only: commands, event bridge, tray, OS integration
│  └─ android/                Gradle project
│     ├─ core/                Pure Kotlin/JVM: protocol, framing, client session, TLS client, reconnect policy
│     └─ app/                 Android app: services, Keystore, NSD, permissions, Compose UI
├─ protocol/
│  ├─ specification.md        Normative wire protocol
│  └─ fixtures/v1/            Shared conformance vectors (valid/, invalid/, frames/)
├─ spikes/                    Feasibility experiments (workspace members, never shipped), e.g. s1-tls
├─ scripts/                   Developer and CI scripts (PowerShell), e.g. interop.ps1
├─ docs/                      ARCHITECTURE, DECISIONS, THREAT_MODEL, DEVELOPMENT_STATUS
├─ .kiro/steering/            Agent steering (product, tech, structure, security, design-system)
├─ .kiro/specs/<milestone>/   requirements.md, design.md, tasks.md per milestone
├─ .agents/skills/            Installed agent skills (do not modify)
└─ .github/workflows/         CI (M1: Rust + Kotlin + interop; later: desktop, Android builds)
```

## Boundaries

- Protocol logic exists in exactly two places: `crates/openlink-core/src/protocol` and `apps/android/core`. Desktop glue and Android UI code never build or parse wire messages.
- `openlink-core` does not depend on Tauri, Windows UI APIs or the frontend. Platform services come in through small traits.
- `apps/android/core` does not depend on Android APIs, so it runs on the JVM.
- The frontend talks only to Tauri commands/events defined in `src-tauri`; it never opens sockets.

## Where things go

| Adding… | Location |
|---|---|
| A protocol message | Spec § + fixtures + `openlink-core/src/protocol` + `android/core` protocol package, in one change |
| A feature (e.g. battery) | `openlink-core/src/<feature>/`, `src-tauri` commands, `src/features/<feature>/`, `android/app` feature package |
| A UI primitive | `apps/desktop/src/components/` |
| A decision with alternatives | `docs/DECISIONS.md` |
| Milestone work | `.kiro/specs/<milestone>/` and the checklist in `docs/DEVELOPMENT_STATUS.md` |

Spec folders: `m1-communication-foundation`, `m2-secure-connectivity`, `m3-application-foundations`, `m4-core-features`, `m5-production-readiness`. Create each when its milestone starts.
