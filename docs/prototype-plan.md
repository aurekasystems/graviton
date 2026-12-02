# Friends Prototype: Plan and Milestones

> Version 0.1, December 2026. Plan, no code yet. Builds on [threat-model.md](threat-model.md), [evaluation-core.md](evaluation-core.md), [architecture-risks.md](architecture-risks.md) (v0.2) and [architecture-desktop.md](architecture-desktop.md).

## TL;DR

The first prototype proves the core promise on machines we control: **a backup that is encrypted on the device, erasure-coded across 3–4 Friends nodes, survives nodes going offline, is repaired when a node is lost, and restores without any coordinator.** On Windows it comes with a **small, polished tray app** that shows the protection status and lets the user start a backup and restore files.

- **Network:** 4 machines in a Headscale tailnet (e.g. Mithra, a NAS, two Friends). Nodes are addressed by **public key** (rule D9); the tailnet is only the transport.
- **Client:** Rust (`graviton-core`) on top of `rustic_core`, own distribution layer: encrypt, then erasure-code with `reed-solomon-simd` (start with **4-of-8, 2 shards per node**, so any 2 of 4 nodes may be offline).
- **Node:** `graviton-node`, a small HTTP shard store that answers **BLAKE3 Merkle challenges** (bao-tree) and never deletes on request, only after a signed, delayed tombstone.
- **Frontends:** a CLI for development and tests, and a **Tauri 2 tray app for Windows** that talks to a background agent.
- **Not in the prototype:** Cloud and Peoples tiers, coordinator, credits, sync, files on demand, Android, sharing.

Rough effort for one developer: **9–12 weeks** including spike and specs (section 5). Estimates are guesses until the spike is done.

## 1. Goal and success criteria

The prototype succeeds when the following demo runs end to end, scripted and repeatable:

1. Back up a folder of about 50 GB (mixed: photos, documents, one large VM image) from Mithra to 4 nodes.
2. Switch off any 2 nodes. Restore the whole folder and single files. Byte-identical result.
3. Flip bytes in a shard on one node. `check` reports the node; restore still succeeds and never returns corrupted data.
4. Delete one node's data entirely ("Friend moved away"), add a replacement node. `repair` restores full redundancy (8 of 8 shards) without the owner's content key, using the repair capability (K2).
5. On a fresh Windows machine with **only the printed recovery kit** and the address of one node: find the repository and restore. No coordinator, no copied config.
6. After a restore, run **stock `restic check` and `restic restore`** on the reassembled repository (rule D7, escape hatch).
7. The tray app shows each of these states correctly (protected, degraded, backing up, restore progress, error) and lets a non-technical user start a backup and restore a file in under a minute.

## 2. Scope

| In | Out (later milestone) |
|---|---|
| Friends tier only, 3–5 nodes we control | Cloud tier (OpenDAL/S3, Garage), Peoples tier |
| Headscale tailnet as transport, nodes identified by ed25519 key | iroh, NAT traversal outside the tailnet |
| Snapshot backup of folders, single device writes | Sync (commits, heads, merge), multi-device writing |
| Restore of snapshots and single files | Files on demand (Windows Cloud Files API) |
| Repair and verify capability (K2), delegable to the NAS | Repair agent on the Cloud tier |
| Recovery kit (K3) with recovery code | Shamir among Friends, hardware tokens, org recovery key |
| Windows tray app (Tauri 2) | macOS/Linux tray polish, Android app |
| CLI for all operations | Coordinator, credits, reputation, matchmaking |
| Unsigned builds for our own machines | Code signing, auto-update, installer polish |

**Formats are built for the full system even if the prototype uses a small part.** Shard headers, node ids, signed references and the key hierarchy follow the specs from M1, so prototype data does not force a format break later. Prototype repositories are still declared **throwaway**: no user data that exists only there.

## 3. Components

```
 Windows (Mithra)                                    Friends nodes (tailnet)
┌──────────────────────────────┐                ┌──────────────────────────┐
│ graviton-tray  (Tauri 2)     │                │ graviton-node            │
│  tray icon + flyout window   │                │  HTTP: put/get range/    │
│  status · backup · restore   │                │  list/challenge/tombstone│
└──────────────┬───────────────┘                │  ed25519 node identity   │
               │ JSON-RPC over named pipe       │  shards on local disk    │
┌──────────────▼───────────────┐   HTTP over    └──────────────────────────┘
│ graviton-agent               │   Headscale       × 4 (Mithra, NAS,
│  scheduler, job queue,       ├──────────────►        Friend A, Friend B)
│  progress events             │
├──────────────────────────────┤
│ graviton-core (library)      │  also used by graviton-cli
│  rustic_core backend         │
│  object layer (D1)           │
│  stripe + EC (reed-solomon-  │
│  simd) + BLAKE3/bao          │
│  placement, catalog, refs    │
│  keyring, recovery kit       │
└──────────────────────────────┘
```

### 3.1 graviton-core

- **rustic_core backend.** Implements rustic's backend trait (list, read, partial read, write, remove). Every repository file becomes an **opaque immutable object** in our object layer (D1). rustic types stay behind our own traits (D6).
- **Object layer.** put object, get byte range, list by prefix, tombstone, put/get signed reference. Encrypt-then-EC is automatic because restic files are already ciphertext (D3); our own objects (catalog, keyring) are encrypted with XChaCha20-Poly1305 before encoding.
- **Striping and EC.** Objects split into stripes of fixed size per object (e.g. 1 MiB), each stripe encoded 4-of-8 with `reed-solomon-simd`. Shard header per D2: format version, object id, storage class, codec id, k, n, stripe size, shard index, hash algorithm.
- **Small objects** (refs, catalog pointer, tiny index files) use the **replicated** storage class: full copy on 3 nodes instead of EC (architecture-risks section 3).
- **Placement.** Pure, tested function: at most 2 shards per node for 4-of-8 on 4 nodes; tier-aware signature already (all nodes are tier "Friends" for now).
- **Catalog.** Which shard is on which node id, plus the BLAKE3/bao root per shard. Encrypted with the **repair/verify key** (K2), not the content key, and stored as a replicated object.
- **Signed references (D4).** Catalog pointer and snapshot head: signed by the device key, monotonic counter, client remembers the highest counter seen and rejects rollbacks.
- **Keys (K1, K3).** Random library master key, wrapped for the device key (X25519). Account root key wraps the library keys (assumes decision 7). Recovery kit = account root key as recovery code + format version, **no node list**. Discovery via a locator derived from the key that nodes index.
- **Resumable API (D8).** Every upload step idempotent, progress persisted in a local SQLite state file. Not needed for Windows, but cheap now and required for Android later.

### 3.2 graviton-node

- HTTP (axum) on the tailnet interface only. Every request carries the caller's node or device id and a signature; nodes keep an **allow-list of Friends keys**. Handshake with protocol version and capabilities (D5).
- Endpoints: `PUT shard`, `GET shard (byte range)`, `LIST by prefix`, `POST challenge`, `POST tombstone`, `GET/PUT ref`, `GET locator`.
- **Challenges:** verifier sends shard id, random chunk ranges and a nonce; node returns the ranges plus bao proof within a deadline. Verifier checks against the stored root.
- **No delete on request.** Tombstones must be signed by a key in the library's writer list (K4) and take effect after a grace period (prototype: 7 days, configurable). Protects against ransomware on the owner's device.
- Storage: plain files in a directory, one file per shard, plus a SQLite index. Quota per library.
- Runs on Windows, Linux and as a Docker container (for the NAS).

### 3.3 graviton-cli

`init`, `node add/list/remove`, `backup`, `snapshots`, `restore`, `check` (availability + challenges), `repair`, `recovery-kit print`, `recover` (from recovery code). Used for scripted tests and on headless nodes.

### 3.4 graviton-agent

Background process that owns the keys, runs scheduled backups, periodic checks and repair, and serves JSON-RPC to the tray app over a **Windows named pipe** (decides the open IPC question in architecture-desktop.md for the prototype; reversible). In the prototype it runs as a per-user process started by the tray app at login, not yet as a Windows service. Keys are stored in Windows Credential Manager (DPAPI).

## 4. Tray app (Windows)

Michael's requirement: **simple, but it has to look good.** The model is the OneDrive/kDrive flyout, not a full settings application.

### 4.1 Behaviour

- **Tray icon** with state overlay: protected (default), backing up (animated), degraded (yellow, fewer nodes than needed for full redundancy but restorable), at risk (red, fewer than k shards reachable for some data, or a failed challenge), paused (grey).
- **Left click** opens a frameless **flyout window** (about 380 × 560 px) anchored above the tray icon, closes when it loses focus. **Right click** opens a small native menu: Back up now, Pause for 1 h / until tomorrow, Open settings, Quit.
- **Windows 11 look:** Mica/acrylic background (`window-vibrancy`), rounded corners, Segoe UI Variable, follows system light/dark mode and accent color. Works on Windows 10 with a solid fallback background.
- **Toast notifications** only for things the user must know: backup failed twice, a node unreachable for more than 3 days, a challenge failed, restore finished.
- Starts with Windows (autostart entry), single instance.

### 4.2 Screens

The flyout has three tabs plus a settings window.

**Status (default)**

- Large status line with icon, e.g. "Protected: survives the loss of any 2 of 4 nodes" or "Degraded: Friend B offline for 2 days, repair runs tonight".
- Last backup (time, size, files changed), next scheduled backup, "Back up now" button with progress bar while running.
- Node list: name, owner, online dot, stored size, last successful challenge.

**Backup**

- Backed-up folders with size and an "Add folder" button.
- Schedule (hourly / daily at time / manual) and bandwidth limit.
- History: list of snapshots with time and size.

**Restore**

- Snapshot timeline (newest first) with search box over file names (from the local metadata cache, no network needed for browsing).
- Tree view to pick files and folders; "Restore to original location" (with overwrite prompt) or "Restore to…".
- Progress with shards fetched per node, so the demo visibly shows restore with nodes offline.

**Settings window** (separate, normal window): add node via pairing string (node id + tailnet name, shown by `graviton-node pair`), print recovery kit, repair delegation (owner or NAS), about/logs.

### 4.3 Technology

- **Tauri 2** with the built-in tray API and `tauri-plugin-positioner` (tray-relative positioning), `tauri-plugin-autostart`, `tauri-plugin-notification`, `tauri-plugin-single-instance`.
- Frontend: **Svelte + TypeScript** with a small hand-made component set in a Fluent-like style (no heavy UI framework, keeps the bundle small). If the Sovereign Suite already has a web UI stack, use that instead; to align before M5.
- The tray app holds **no keys and no core logic**; it only renders agent state and sends commands (architecture-desktop.md principle "the agent runs without the UI").
- Design pass: one round of mockups (static HTML in the same stack) for Michael's review before wiring it to the agent.

## 5. Milestones

Each milestone ends with something runnable and a short demo note in the repository.

### M0 Spike (2–3 days, from architecture-risks section 8)

- rustic_core with a custom backend writing to two local directories; partial reads; prune behaviour.
- Write trees/blobs and an own commit object without rustic's snapshot command; stock restic tolerates the extra objects.
- One `aarch64-linux-android` build of the dependency tree (cargo-ndk).
- Index memory for a repository with about one million blobs.
- **Exit:** go/no-go for rustic_core, written up in `docs/spike-results.md`.

### M1 Specs (1 week)

- `docs/protocol-shards.md`: shard header (D2), object ids, stripe layout, node protocol with handshake and versioning (D5), node ids (D9), challenge format, tombstones.
- `docs/key-hierarchy.md`: library key, device wrapping, account root key, repair/verify capability, write capability, recovery kit and locator (K1–K4).
- **Exit:** Michael has reviewed both; prototype code starts only after that. These are the irreversible parts.

### M2 Core and node, local (2–3 weeks)

- Cargo workspace: `graviton-core`, `graviton-node`, `graviton-cli`.
- Object layer, striping, EC, shard header, placement function, BLAKE3/bao roots, catalog, signed refs.
- `graviton-node` with put/get/list/challenge/tombstone and signed requests.
- Integration tests with 4 nodes as local processes on different ports.
- **Exit:** CLI backup and restore against 4 local nodes, with 2 nodes killed.

### M3 Friends network (1–2 weeks)

- Headscale tailnet with Mithra, NAS (Docker) and two Friends machines; node pairing; address book node id → tailnet name.
- Real-world measurements: throughput per Friend upstream, time for 50 GB initial backup and full restore.
- Key-derived locator and recovery from recovery code on a fresh machine (demo step 5).
- **Exit:** demo steps 1, 2 and 5 over the real network.

### M4 Check and repair (1–2 weeks)

- Periodic challenges, node health, lazy repair threshold (repair when fewer than 7 of 8 shards are healthy).
- Repair/verify capability delegated to the NAS: it repairs while Mithra is off.
- Fault injection scripts: kill nodes, flip bytes, wipe a node, replace a node.
- Stock `restic check`/`restore` in CI (D7).
- **Exit:** demo steps 3, 4 and 6.

### M5 Agent and tray app (2–3 weeks)

- `graviton-agent` with scheduler, job queue, progress events, named pipe JSON-RPC.
- Mockups → review with Michael → Tauri tray app as in section 4.
- **Exit:** demo step 7, the whole demo driven from the tray app on Mithra.

### M6 Demo and decision (2–3 days)

- Run the complete demo script, record it (screen capture) and write `docs/prototype-results.md`: what held, what did not, measured numbers.
- Decide the next step: sync layer (architecture-risks section 8, step 4) or Cloud tier.

**Total: about 9–12 weeks** for one developer, assuming the spike gives a "go".

## 6. Test plan (derived from threat-model.md section 2)

| Guarantee | Test |
|---|---|
| Confidentiality | Grep every shard and node database for file names and known plaintext; must find nothing. Node operator view shows only object ids and sizes. |
| Integrity | Bit flips, truncated shards, swapped shards between objects, rolled-back signed reference served by a node: all detected, never restored silently. |
| Recoverability | All combinations of 2 offline nodes out of 4; one node wiped; restore on a fresh machine from the recovery code. |
| Independence | No coordinator exists; the test is that nothing needs one. Restore with only one node address known. |
| Verifiability | Node that deleted half its shards fails challenges within one check cycle; NAS as third-party verifier without the content key. |
| Ransomware | Owner device tries to delete or overwrite shards: refused; tombstone only takes effect after the grace period and can be cancelled. |
| Escape hatch | Stock restic reads the reassembled repository. |

## 7. Assumed decisions (section 10 of architecture-risks.md)

The decisions in architecture-risks.md section 10 are **not yet confirmed**. This plan assumes the recommendations. Where it matters for the prototype:

| # | Decision | Impact on the prototype |
|---|---|---|
| 1 | Sharing per library, revocation by re-encryption | **Low.** No sharing in the prototype, but the key hierarchy spec (M1) is written for libraries. |
| 2 | Repair by default on the Cloud tier | **Medium.** No Cloud tier yet; the NAS plays the delegated repair agent. If Michael prefers "owner only", M4 drops the delegation, and the K2 capability still stays in the format. |
| 3 | Android client only | **Low.** No Android in the prototype; the spike still builds the core for Android once. |
| 4 | Files on demand: Windows + Android first | **None** for the prototype; affects stripe size choices in M1. |
| 5 | Hot replica on Cloud | **None** for the prototype. |
| 6 | No cross-tier credits in v1 | **None.** The node protocol carries no credit semantics either way. |
| 7 | Mandatory recovery code, account keyring, org recovery key | **High.** The recovery kit and account root key are part of M1 and demo step 5. If decided differently, the key hierarchy spec changes before any code is written. |

**Decisions 2 and 7 should be confirmed before M1 ends.**

## 8. Risks for the prototype itself

- **rustic_core API churn** (0.x): pin versions, keep it behind our traits (D6). The spike decides.
- **Friends upstream bandwidth:** 50 GB at 4-of-8 is 100 GB of upload; at 40 Mbit/s that is about 6 hours. Acceptable for the demo; seed nodes on the LAN first if needed.
- **NAS platform:** must run a Docker container (or a static Linux binary). To check which NAS it is.
- **Unsigned Windows binaries** trigger SmartScreen warnings. Fine for our own machines; code signing is a later milestone.
- **Tray app scope creep:** the flyout stays at three tabs. Anything else goes to the settings window or later.

## 9. Open points for Michael

1. Which four machines: Mithra, which NAS (model), which two Friends?
2. Frontend stack for the tray app: Svelte, or whatever the Sovereign Suite uses?
3. Confirm decisions 2 and 7 from architecture-risks.md section 10 (or all seven).
