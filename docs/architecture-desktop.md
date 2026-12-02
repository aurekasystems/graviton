# Desktop Client: Architecture Sketch

> Draft. No implementation yet. The client becomes concrete only after the Friends prototype (CLI).

## Decision

**Tauri** (Rust core + web UI). Reasons:

- Cryptography, erasure coding and networking in Rust; one codebase for Linux, macOS and Windows.
- Small binaries and low memory footprint compared to Electron, which matters for a permanently running background service.
- The UI can reuse web technology from the Sovereign Suite.

The structure follows **kDrive** (Infomaniak): background sync service, tray icon, settings window, optional file-manager integration. **Not a fork**, only the UX concept as a reference.

## Components

```
┌───────────────────────────────────────────────┐
│  Tauri app (UI process)                       │
│  ├─ Tray icon + menu (status, pause, open)    │
│  ├─ Settings (web UI)                         │
│  │   folders, tiers/nodes, keys,              │
│  │   bandwidth, schedule                      │
│  └─ Restore wizard                            │
└───────────────┬───────────────────────────────┘
                │ local IPC (socket / named pipe)
┌───────────────▼───────────────────────────────┐
│  graviton-agent (Rust, background service)    │
│  ├─ Watcher (file changes, snapshots)         │
│  ├─ Chunking + encryption (rustic_core)       │
│  ├─ Erasure coding (k-of-n)                   │
│  ├─ Placement (distribution across tiers)     │
│  ├─ Transport (Headscale/WireGuard, later     │
│  │   S3 for cloud nodes)                      │
│  ├─ Index (encrypted, local + distributed)    │
│  ├─ Repair (redistribute missing shards)      │
│  └─ Audit responses (Merkle challenges)       │
└───────────────┬───────────────────────────────┘
                │
┌───────────────▼───────────────────────────────┐
│  graviton-core (Rust library)                 │
│  Shared by agent, CLI and Tauri app           │
└───────────────────────────────────────────────┘

Optional: file-manager integration
  Windows Cloud Files API / macOS File Provider
  (Swift app extension) / Linux: FUSE or full sync
  See architecture-risks.md, section 9.1
```

## Principles

- **The agent runs without the UI.** The Tauri app is only control and display. Backups continue when the window is closed, and the agent can also run headless (server, NAS).
- **One core, several frontends.** `graviton-core` contains all logic; agent, CLI (for the prototype) and desktop app are thin shells.
- **Keys never leave the agent in plaintext.** Stored in the OS keychain (Keychain, Credential Manager, Secret Service).
- **Throttled by default.** Bandwidth and storage contribution for Peoples are capped and schedulable.
- **Storage node role is optional.** The same agent can also store other users' shards (Friends/Peoples); can be switched off.

## Order

1. `graviton-core` + CLI for the Friends prototype.
2. `graviton-agent` (per-user process in the prototype, later a service: systemd, launchd, Windows service).
3. Tauri app with tray and settings. A Windows tray flyout is already part of the Friends prototype, see [prototype-plan.md](prototype-plan.md) section 4.
4. File-manager integration last, only if needed.

## Open

- IPC protocol (e.g. JSON-RPC over local socket vs. gRPC).
- Code signing and auto-update (Tauri updater, macOS notarization).
- Whether restore is exposed as a "virtual drive" (like kDrive Lite Sync) or only as a wizard.
