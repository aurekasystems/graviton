# Architecture Risk Review: What Must Be Right Before Users Store Data

> Version 0.2, December 2026 (v0.1 November 2026; v0.2 adds section 9 and decisions 4–7). Desk review, no prototype code. Builds on [threat-model.md](threat-model.md) and [evaluation-core.md](evaluation-core.md). Question asked: is there an architectural weakness in the current plan that could never be fixed once users store data? Two requirements were added for this review: **OneDrive/kDrive-like sync** (continuous multi-device sync, files on demand, version history, sharing) and **Android as a must-have platform**.

## TL;DR

**Verdict: proceed with `rustic_core`, but only after a short list of design changes in our own layers.** Switching to Kopia would not remove any of the real risks and would make Android and in-browser decryption harder.

- The irreversible decisions are **not** the backup library or the language. They are the **formats and protocols we write ourselves**: the shard format, the object naming in the distribution layer, the key hierarchy, the recovery kit and the node protocol. None of them is specified yet, so nothing is locked in today.
- `rustic_core` is a small project (bus factor roughly 1–2, still 0.x), but the format it writes is the **restic format: published design document, two independent implementations (Go and Rust), backwards compatible for years**. If rustic dies, the data stays readable with restic. That is a maintenance risk, not an architectural one.
- **Three gaps would become permanent if built as currently sketched:**
  1. **Repair needs the owner.** The placement catalog is encrypted with the repository key, so only the owner's device can find and repair shards. A laptop that is offline for months lets its data decay while Peoples nodes churn. Fix: a separate **repair/verify capability** in the key hierarchy from day 1.
  2. **The recovery kit contains mutable data.** A root pointer with a node list goes stale. A printed recovery kit must still work in ten years. Fix: discovery from the key alone.
  3. **Sync and sharing need a "library" as the unit of key, write access and sharing**, plus signed, rollback-protected mutable references. The snapshot-only model has neither. This **reframes, but does not overturn**, the repository-key decision (see section 5).
- **v0.2, further risks (section 9):** files on demand needs at least two tiers online per opened file, so a local metadata cache, hedged reads and an optional hot replica on Cloud are needed for acceptable latency. On Android, Headscale would occupy the only VPN slot, so **nodes must be addressed by public key, not tailnet address** (new rule D9), and Android uses userspace transport. Key recovery needs an **account keyring** and, for SMEs, an **organization recovery key from library creation**. Cross-tier credits and initial upload are policy questions and stay reversible.
- The core stays swappable if the distribution layer is a **format-agnostic object store** (section 6). Then rustic, restic or Kopia can sit on top of it, and a later change of core is a migration of one layer instead of a rewrite.

## 1. Reversible vs. irreversible decisions

"Irreversible" here means: changing it after launch requires every user to re-download and re-upload their data, re-issue printed recovery material, or upgrade nodes we do not control (Friends, Peoples).

| Decision | Reversible? | Why |
|---|---|---|
| Implementation library (`rustic_core`, Kopia, own code) | **Yes**, at a cost | Swappable if the data format stays readable and our layers do not depend on its internals. |
| Language of the core (Rust vs Go) | **Yes**, at a high cost | Rewrite, but no data migration. |
| Chunking parameters, pack size, compression | **Yes** | Affect dedup and efficiency only; new data can use new values. |
| EC parameters (k, n, tier split) **if stored per object** | **Yes** | Repair re-encodes object by object. **Irreversible if implicit or global.** |
| Placement policy, repair thresholds, audit frequency | **Yes** | Pure client/coordinator logic. |
| Credits, reputation, billing (coordinator) | **Yes** | Central, private, not on the restore path. |
| **Content format** (how files become encrypted blobs, trees, snapshots) | **No** | All stored data is in it. Changing it means re-encrypting and re-uploading everything. |
| **Key hierarchy** (what key encrypts what, who can unlock, how sharing works) | **No** | Determines what can ever be shared, delegated or revoked without re-encryption. |
| **Shard format** (stripe layout, header, codec id, hash algorithm) | **No** | Lives on nodes we do not control; old nodes stay for years. |
| **Object naming / addressing in the distribution layer** | **No** | Every catalog entry, proof and node index refers to it. |
| **Placement catalog and recovery kit format** | **No** | The recovery kit may be printed on paper. |
| **Node protocol** (put/get/challenge/tombstone, authentication) | **No**, unless versioned | Friends and Peoples nodes upgrade on their own schedule. |
| **Write and delete authorization** (who may tombstone what) | **No** | Ransomware protection and shared libraries both depend on it. |
| **End-to-end encryption itself** | **No, deliberately** | Rules out server-side search, thumbnails, previews and online office editing forever. Web access must decrypt in the browser. |
| License (AGPL-3.0-only vs or-later) | **No**, once outside contributions arrive without a CLA | Not architecture, but equally hard to undo. |

**Consequence:** the risk concentrates in about six formats and protocols we design ourselves. The evaluation chose libraries carefully, but these six have not been specified yet. That is good news (nothing is locked) and the main work item before the prototype.

## 2. rustic_core vs Kopia on the irreversible points

| Point | rustic_core (restic format) | Kopia (Go) |
|---|---|---|
| **Format spec** | Published restic design document, repository versions 1 and 2. | Defined by code; no independent spec. |
| **Independent implementations** | Two: restic (Go) and rustic (Rust). Data readable by either. | One. |
| **Format stability** | restic format stable for about ten years, v2 (compression) added compatibly. | Several format/index revisions (`repository upgrade`), handled well, but by one project. |
| **Maintainer health** | Small team, 0.x API, breaking changes between minor versions. Bus factor ~1–2. | Healthy, larger community, still 0.x. |
| **What happens if the project dies** | Data still readable with restic; we can fork rustic_core (Apache-2.0 OR MIT). | Data readable only with the last Kopia release or a fork in Go. |
| **Concurrent writers** | rustic advertises lock-free operation and two-phase pruning (prune in parallel to backup, `--keep-delete`). restic itself uses locks. | Epoch-based index manager designed for many clients writing in parallel without locks, with a cleanup safety margin. Kopia's strongest point. |
| **Multi-user** | One master key per repository, several key files (passwords) can unlock it. | Same model. Kopia's multi-user "repository server" holds the key on the server, which **violates our threat model**. |
| **Key rotation / revocation** | Not supported (master key fixed). | Not supported (master key fixed). |
| **Fit for a format-agnostic object store** | Backend trait: list / read / partial read / write / remove of named files. In-process. | `blob.Storage`: get / put / delete / list named blobs. Needs Go, or our store exposed via S3/REST. |
| **Android** | Rust cross-compiles to Android; called from Kotlin via UniFFI. No extra process. | gomobile library possible, but Kopia is not built as a library; a sidecar binary on Android is fragile (see section 4). |
| **Browser (web access, shared links)** | Rust compiles to WebAssembly; decrypting a shared file in the browser is realistic. | Go to WebAssembly works but produces large bundles. |

**Result:** Kopia's real advantages (maturity, concurrent-writer design) are implementation qualities, which are reversible. On every irreversible point, the restic format is equal or better, mainly because two independent implementations exist. **No switch to Kopia.** We borrow Kopia's epoch/safety-margin idea for garbage collection with several writers (section 5).

The rustic maintenance risk is handled by: pinning versions, keeping rustic types out of our public APIs (behind our own traits), and budgeting for a fork. Restoring with stock `restic` stays a standing test case, so the escape hatch is proven continuously, not assumed.

## 3. Sync (OneDrive/kDrive-like) on top of a snapshot format

### What sync needs that backup does not

| Need | Snapshot backup today | Gap |
|---|---|---|
| Several devices writing the same folder | One writer per snapshot, snapshots independent | Needs a **commit history with parents** (a DAG) and a **merge** step. |
| Conflict handling | None | Three-way merge of directory trees against the common parent commit; conflicting files kept as copies (as kDrive and Seafile do). |
| Fast propagation of small edits | Each backup writes pack + tree blobs + index + snapshot | **Write amplification**: one small edit could become 4 objects × 12 shards = ~48 node writes. |
| Change notification between devices | None | Push channel (coordinator or Friends), plus polling of signed heads as fallback. |
| Files on demand (Windows Cloud Files API, macOS File Provider, Android DocumentsProvider) | Single-file restore exists, index loaded in memory | Needs a local index cache and fast range reads; hydrate from Friends/Cloud first, Peoples last. |
| Version history | Snapshots | Fits directly: every sync commit is a snapshot. |
| Sharing with other people | Not designed | Needs a unit of sharing with its own key and write rights (section 5). |
| Deletes and ransomware | Old snapshots survive | Sync propagates deletes and encrypted files instantly, so history with **node-side no-delete** is mandatory. Already in the plan (signed, delayed tombstones). |

### Can one storage model serve both?

**Yes, and it is a proven design:** Seafile syncs with git-like commits over content-addressed, client-side-encrypted directory trees, one key per library. The restic format already has the lower half (content-defined chunks, encrypted blobs, encrypted trees, packs, index). What we add on top is our own small layer:

- **Commit object**: restic tree id + parent commit id(s) + device id + time, encrypted, signed by the writing device.
- **Heads**: one mutable reference per device per library ("my latest commit"). One writer per head, so no distributed locking is ever needed. A library's state is the merge of all device heads.
- For every commit we also write a normal restic snapshot file. Stock restic then still sees a usable history, so the escape hatch from section 2 also covers sync data.

Backup of non-synced data (whole machine, NAS, server) stays plain snapshots in its own repositories. **Backup and sync share the content format and the distribution layer; only the head/commit layer differs.**

This is a recommendation to validate, not a certainty. The spike (section 8) has to show that rustic_core lets us write trees and blobs without its snapshot logic and tolerates our extra objects. If it does not, the fallback is our own content format for sync libraries on the same distribution layer. That fallback is affordable **only** if the distribution layer is format-agnostic, which is the main reason for rule D1 below.

### Write amplification

Not a format problem, but it decides whether sync feels instant or is unaffordable:

- Debounce and batch commits (for example every few seconds of quiet).
- **Small-object policy** in the distribution layer: objects below a threshold (heads, commits, small trees, index deltas) are **replicated** to a few Friends/Cloud nodes instead of erasure-coded across all tiers, and later **repacked** into large erasure-coded objects. Only large, settled objects go to Peoples.
- This needs a per-object "storage class" in the object header from day 1 (rule D2).

### Garbage collection with several writers

A laptop offline for three months may later commit a tree that references blobs it believes exist (dedup against its stale index) while another device has pruned them. Result: silent data loss in a new commit. Kopia's safety-margin design and rustic's two-phase prune address this partially. Our rule: **a device may only dedup against blobs it has confirmed present after its last index refresh; GC only deletes after a grace period longer than the longest allowed offline time, and a device offline longer than that refreshes its index before writing.** Implementation detail, reversible, but it must be in the spec.

## 4. Android

Android is the platform where background work is most restricted. What this means:

- **Client yes, node no.** Doze, app standby, battery and data limits make a phone useless as a storage node that has to answer audits. A phone **must never count toward k** or toward a tier. At most it can be an opportunistic cache (charging + Wi-Fi), outside the durability math.
- **Background sync and photo backup** run through WorkManager jobs and short foreground services. Android 15 limits `dataSync` foreground services to about six hours per day. The core must therefore work in **resumable, short bursts**: every upload step idempotent, progress persisted, no long-lived in-memory session. This is a rule for the core API, not only for the app.
- **Metered networks**: the core needs a "budget" input (allowed bytes, Wi-Fi only) and must prefer uploading to Cloud/Friends first, spreading to Peoples later (or have the Cloud tier do it, see section 5, repair capability).
- **Files on demand**: Android's Storage Access Framework (`DocumentsProvider`) plays the role of Cloud Files API / File Provider. Same core requirement: fast single-file reads from a local index cache.
- **Erasure coding on the phone**: encoding is cheap with SIMD (reed-solomon-simd supports ARM NEON), but uploading n shards costs n/k times the data volume over mobile networks (2× for 6-of-12). Option for later: phone uploads to the Cloud tier, which encodes and spreads. That only works without breaking end-to-end encryption because shards are encoded from ciphertext (encryption happens before EC). Keep this ordering fixed (rule D3).
- **Rust vs Go on Android**: `rustic_core` + our layers compile to an Android library and are called from Kotlin through UniFFI, in-process. Tauri 2 mobile can host the UI, but background work must live in Kotlin WorkManager code calling the Rust core, not in the web view. Kopia would need gomobile bindings for a codebase not designed as a library, or a bundled binary run as a child process. The latter is exactly how syncthing-android worked, and it was discontinued in December 2024, citing Google Play publishing becoming "between hard and impossible" plus lack of maintenance. **Android is a strong argument for staying with Rust.**

## 5. Hard-blocker check against the threat model and the tier principle

| Concern | Blocker? | Finding |
|---|---|---|
| **Index as single point of failure** | No, if the recovery kit is fixed | Index and snapshots are repository objects, distributed like data. Remaining problem: the planned root pointer contains a node list and catalog location, which change. **Rule K3**: the recovery kit holds only the key material and a format version; discovery works from a **locator derived from the key** (for example a keyed hash) that nodes index, plus copies of the current catalog pointer on Friends and Cloud nodes. |
| **Repair needs plaintext or the key?** | **Yes, as currently sketched** | EC repair itself works on ciphertext (download k shards, re-encode the missing ones), so no plaintext is needed. But finding shards needs the placement catalog, which is encrypted with the repository key, so only the owner can repair. With Peoples churn, data decays while the owner's device is offline. **Rule K2**: separate **repair/verify capability** (Tahoe-style), able to read placement and shard hashes, audit and re-encode, but not to decrypt content. Delegable to the Aureka Cloud tier, a Friend's always-on node or the user's own NAS. Must be in the catalog format from day 1. Leaks object sizes and shard locations to the repair agent, which is acceptable for an "honest but curious" party. |
| **Storage proofs on encrypted packs** | No | Merkle challenges (BLAKE3/bao-tree) run over shard bytes, which are ciphertext. Every EC shard is distinct, so one Sybil operator cannot store one copy for several identities. Verifier needs only shard roots, which the repair/verify capability provides. |
| **Peoples churn** | No, but sets expectations | With 6-of-12 split 3/5/4 and the Cloud tier lost, 6 of the remaining 8 must be online, so most Peoples nodes have to be up at the same time. At 50 % node uptime that succeeds only about half the time at any given moment. "Survivable" means **durable, not instantly available**: the restore may have to wait and collect shards over hours. Lazy repair (Storj-style threshold) keeps repair traffic affordable. All of this is per-object parameters, reversible if rule D2 holds. |
| **Rollback of mutable data** | **Yes, if not designed in** | Heads and the catalog pointer are mutable. An untrusted node can serve an old, validly signed version. **Rule D4**: mutable references are signed, carry a monotonic counter, are stored only on Friends/Cloud nodes (never Peoples-only), and the client remembers the highest counter it has seen. |
| **Ransomware / malicious delete** | No | Already planned: no immediate delete, only delayed, signed tombstones. With sync, **who may sign a tombstone** becomes a question of library membership (rule K4). |
| **Coordinator dependency for sync** | No | Sync notifications may use the coordinator. Without it sync slows down (heads are polled from Friends/Cloud), restore keeps working. Guarantee 4 is about access, not sync speed. |
| **Device compromise with sync** | Inherent | A synced library's key is on every device of the user. One compromised device exposes the library. Same for any end-to-end-encrypted sync product. Separate libraries for sensitive data remain the mitigation. |

### Does this re-open the repository-key decision?

**Partly. The decision stands, but its unit changes.** "One random master key per repository" stays, but for sync the repository becomes a **library**: the unit of sync, of sharing and of write permission (Seafile model). What needs to be added:

- **K1 Key hierarchy with indirection.** The library master key is never derived from a password. It is wrapped per device and per member (X25519 public-key wrapping in our own keyring object). For rustic we generate a random restic key-file password per device and wrap that. No restic format change needed.
- **K2 Repair/verify capability** separate from the content key (above).
- **K3 Recovery kit** with key material and format version only (above).
- **K4 Write capability separate from read capability.** Nodes accept writes and tombstones only with a signature from a key listed in the library's signed member list. Encryption decides who can read, signatures decide who can write or delete.
- **Revocation is the real limitation.** Neither restic nor Kopia can rotate a master key. Removing a member from a shared library therefore means **re-encrypting the library into a new repository** (the client has the data locally, so this is upload cost, not a redesign). Old data the member already had remains readable to them, which no system can prevent. Sharing a subfolder of a personal library means copying it into a shared library, as Seafile and Tresorit do. **This is a product decision for Michael** (see section 9), not a blocker.

## 6. Design rules that keep the core swappable

**D1 Format-agnostic distribution layer.** The distribution layer stores **opaque, named, immutable objects** plus a small namespace of **signed mutable references**. Operations: put object, get byte range, list by prefix, tombstone, put/get reference. It never parses restic (or any other) content. rustic plugs in in-process through its backend trait; restic or Kopia could plug in through a local REST/S3 shim over the same layer. This one rule turns "replace the core" from a rewrite into a migration.

**D2 Self-describing shards and objects.** Every shard header carries: format version, object id, storage class (replicated or erasure-coded), codec id, k, n, stripe size, shard index, hash algorithm id. Nothing is implied by a global setting. Changing EC parameters or the codec later is then just repair with new parameters.

**D3 Fixed order: encrypt, then erasure-code.** Shards are always made from ciphertext. This keeps repair, audits and server-side spreading (Android offload, Cloud-tier repair) possible without keys.

**D4 Mutable state is minimal, signed and rollback-protected.** Only heads, catalog pointers and member lists are mutable. Single writer per reference, monotonic counter, stored on Friends/Cloud.

**D5 Versioned node protocol from the first message.** Version and capability negotiation in the handshake, unknown fields ignored, old shard formats readable forever by new nodes.

**D6 Our types at the boundary.** `graviton-core` exposes its own types and traits; rustic types do not leak into the agent, CLI, Tauri app, Android bindings or protocol.

**D7 Escape hatch is a test, not a promise.** CI restores a Graviton repository into a plain directory and runs stock `restic check` and `restic restore` on it.

**D8 Resumable, budgeted core API.** Every operation can stop at any point and resume (Android, laptops on battery), and accepts a bandwidth/data budget.

**D9 Nodes are identified by public key.** The catalog, proofs and ledger refer to node ids (ed25519 public keys), never to IP addresses, tailnet names or URLs. Addresses are resolved per transport (Headscale, iroh, S3). See 9.2.

## 7. Migration path if the core is replaced

With D1, D2 and D6 in place:

1. New core writes its format into new objects in the same distribution layer, under the same library keys (or new ones).
2. Old data stays readable through the old core (or stock restic) until it expires by retention or is rewritten in the background.
3. No node upgrade needed: nodes only see opaque objects and shards.

Without D1, replacing the core would also mean replacing the shard format and node software in the field, which in Peoples is close to impossible.

## 8. Changes to the plan

Before the Friends prototype, in this order:

1. **Spike (2–3 days instead of 1–2):** rustic_core custom backend as planned, **plus**: write trees and blobs and our own commit objects without going through rustic's snapshot command; confirm stock restic tolerates the extra objects; build for Android (aarch64) once; measure index memory for a repository with about one million blobs (9.3).
2. **Specs instead of code first:** `docs/protocol-shards.md` (D2, D5, D9), `docs/key-hierarchy.md` (K1–K4, account keyring and organization recovery key from 9.6), recovery kit format (K3), mutable references (D4).
3. **Friends prototype** as planned, but already with the repair/verify capability and signed references, even if only one device writes.
4. Sync (commits, heads, merge) as the step after restore/repair tests, not as an afterthought after Cloud.

## 9. Further risks (added in v0.2)

Sections 1–8 cover formats, the core library, sync semantics and the repair gap. This section covers the remaining focus areas: files on demand, Android transport and resources, initial upload, cross-tier credits and key recovery. Each item states how reversible it is and what we recommend.

Reversibility scale used below: **Irreversible** (format/protocol, needs re-upload or field upgrades), **Costly** (migration possible, but users notice), **Reversible** (client or coordinator code only).

### 9.1 Files on demand: hydration latency across tiers

When a user opens a placeholder file, the operating system blocks the application until the file is hydrated. With erasure coding, hydration needs **k shards from k different nodes**, and the slowest of them decides the wait.

With the example 6-of-12 split 3/5/4, **no tier holds k shards on its own** (by design). The fastest path without Peoples is Friends + Cloud (3 + 4 = 7 ≥ 6), so opening a file needs **at least two tiers online at the same time**, and Friends sit behind home upstreams (often 10–40 Mbit/s) and CGNAT. Backup restore tolerates minutes; Explorer opening a PDF does not.

Mitigations, in order of cost:

1. **Never hit the network for listings.** Directory listings, sizes and timestamps come from a local metadata cache (SQLite), filled from the library's trees. Only content reads go to nodes.
2. **Hedged reads:** request k + 2 shards in parallel, use the first k. Cheap, hides one slow node.
3. **Pinning and prefetch:** "always keep on this device" per folder (kDrive/OneDrive semantics), prefetch siblings of opened files.
4. **Hot replica storage class:** for sync libraries, keep an additional **full encrypted replica of recently used objects** on one fast location (Aureka Cloud or the user's own NAS). It is ciphertext only and sits **outside the durability math**: durability still comes from the erasure-coded shards, the replica only buys latency. It costs roughly 1× the hot set in storage.

**Reversibility: Reversible**, provided rule D2 holds (storage class and stripe size per object). Stripe size matters here: a small range read must decode only small stripes. Fix the stripe size per object, never globally.

**Platform APIs** (all reversible, but they decide the effort):

| Platform | Mechanism | Effort / risk |
|---|---|---|
| Windows | Cloud Files API (cfapi), as used by OneDrive and kDrive | Callable from Rust (e.g. the `cloud-filter` crate, maturity to be checked). Fits the agent directly. |
| macOS | File Provider (replicated extension) | Must be an **app extension written in Swift**, sandboxed, talking to the agent over XPC/IPC. A separate native build target next to Tauri; notarization required. |
| Linux | No standard placeholder API | FUSE-based virtual drive, or full sync only. |
| Android | Storage Access Framework (`DocumentsProvider`) | Kotlin, calling the Rust core (UniFFI). Other apps open files through it. |

**Recommendation:** files on demand in v1 for **Windows and Android**; macOS second; Linux full sync only. Hot replica on the Aureka Cloud tier as the default for sync libraries, switchable to own NAS.

### 9.2 Android transport: Headscale needs the single VPN slot

The prototype reaches nodes over a Headscale tailnet. On Android a WireGuard/Tailscale tunnel runs through `VpnService`, and **Android allows only one active VPN at a time**. A Graviton app that needs its own tunnel would conflict with a company VPN (relevant for the SME market), with the Tailscale app itself, and with privacy VPNs. Embedding a userspace tailnet client in the app is possible in Go (`tsnet`) but not a mature option in Rust.

Recommendation:

- **Rule D9: nodes are identified by their public key (ed25519), never by tailnet IP or host name.** The placement catalog stores node ids; addresses are resolved separately (tailnet, iroh, S3 endpoint). This part is **irreversible** if it goes wrong, because every catalog entry refers to node identities.
- Android talks to nodes over **userspace transport** (iroh/QUIC with hole punching and relays) or HTTPS to the Cloud tier, never through `VpnService`. Headscale remains a prototype convenience for desktop and nodes.
- Transport choice itself is **Reversible** once D9 holds.

### 9.3 Android resources: index memory, native build, key storage

- **Index memory.** restic-style clients load the repository index into memory. For multi-terabyte repositories with millions of blobs this can reach hundreds of megabytes (to be measured in the spike), which gets an Android process killed and costs mobile data to download. Recommendation: the Android client reads through the **local metadata cache** of the libraries it syncs, not the full index of every repository; the phone's own backup is a separate, small repository. **Reversible** (client design), but the spike must measure it before we promise large libraries on phones.
- **Native build.** `rustic_core` pulls in crates with C code (e.g. zstd). Cross-compiling with the Android NDK (`cargo-ndk`, targets aarch64 and x86_64) is routine but unverified for this dependency tree. Spike item.
- **Key storage.** Library keys on Android are stored wrapped by a hardware-backed **Android Keystore** key, never as raw files. Same principle as OS keychains on desktop.
- **UI shell.** Tauri 2 can host the UI on Android, but WorkManager jobs, the `DocumentsProvider` and foreground services are Kotlin anyway. Recommendation: Kotlin app with the Rust core via UniFFI; reuse web UI parts only where convenient. **Reversible.**

### 9.4 Initial upload and the tier principle

With n/k = 2, a 1 TB initial backup means about 2 TB of upload. At 40 Mbit/s upstream that is roughly 4.6 days. Users who expect sync to be "ready" within hours will give up.

Mitigation: **Cloud-first upload, spread later.** The client uploads ciphertext shards (or the encrypted objects) to the Cloud tier quickly; the Cloud tier then spreads shards to Friends and Peoples using the repair capability (K2), which works on ciphertext only (D3). Friends can also be seeded by USB drive, as already planned.

Trade-off: until spreading is complete, the Cloud tier holds more than n − k shards, so **the tier principle is temporarily violated**. Acceptable as a transient state if the client shows it honestly (e.g. "protection level: Cloud only → fully distributed"). **Reversible** (policy).

### 9.5 Cross-tier credits

Credits live in the coordinator ledger, which is private and not on the restore path, so this is mostly **Reversible**, as long as the **node protocol carries no credit semantics** (nodes prove storage; the coordinator turns proofs into credits).

Risks if credits earned in Peoples can be spent on Cloud storage:

- **Sybil incentive:** fake Peoples capacity turns into real, paid Cloud storage, i.e. into money.
- **Legal:** credits convertible into a paid service may raise voucher/e-money questions. Add this to the lawyer's scope (open question 4 of the threat model).

**Recommendation for v1: no conversion.** Friends are reciprocal and credit-free; Peoples credits are spendable only in Peoples; Cloud is paid in money. Ledger entries are typed by tier, so conversion can be added later with a fixed exchange rate if it turns out to be needed.

### 9.6 Key recovery

K3 fixes the **format** of the recovery kit (key material and version only). Still open is the **mechanism**, and one part of it is a key-hierarchy decision that is hard to change later.

**Account keyring (recommended, Costly to change later):** one **account root key** wraps the keys of all libraries the account may open; the wrapped keys live as an encrypted keyring object in the distribution layer, found via the key-derived locator (K3). Recovery then restores one secret instead of one per library. Devices still receive only the library keys they need, so the per-library blast radius for a stolen device stays as decided; the root key itself is kept offline (recovery kit) and on the user's primary devices.

Recovery mechanisms on top of that, all wrapping the account root key (adding one later is possible as long as one device still holds the key, so these are **Reversible**):

| Mechanism | For | Trade-off |
|---|---|---|
| **Recovery code** (printed, 24 words or base32) | Everyone, **mandatory at setup** | Simple and offline. Lost code + lost devices = data lost. |
| **Shamir t-of-m among Friends** | Private users with Friends | Social recovery. Shares must be re-issued when Friends leave; Friends need a reachable place to keep shares (their node). |
| **Organization recovery key** | SME accounts | An admin key is an extra wrap recipient for **company libraries**. Needed when employees leave or lose devices (NIS2 continuity). Visible to users; never for private libraries. |
| **Hardware token** (FIDO2 PRF / hmac-secret, YubiKey) | Security-conscious users | Additional unlock, not a replacement for the recovery code. |

The organization recovery key is the one item to decide now: company libraries must list it as a recipient **from creation**, otherwise adding it later depends on an employee device still being available.

### 9.7 Summary of further risks

| Risk | Reversibility | Recommendation |
|---|---|---|
| Hydration latency across tiers | Reversible (if D2) | Local metadata cache, hedged reads, pinning, hot replica on Cloud |
| macOS File Provider needs a Swift extension | Reversible | Windows + Android first, macOS second, Linux full sync |
| Android single VPN slot | **Irreversible part:** node addressing | D9: node ids are public keys; Android uses iroh/HTTPS, not `VpnService` |
| Index memory on Android | Reversible | Local metadata cache per library; measure in spike |
| Initial upload takes days | Reversible | Cloud-first upload, spread via repair capability, show protection level |
| Cross-tier credits | Reversible (if node protocol has no credit semantics) | No conversion in v1; ledger typed by tier; lawyer checks voucher question |
| Key recovery | **Costly:** account keyring; org key for company libraries | Account root key + mandatory recovery code; org recovery key for SMEs; Shamir and hardware tokens later |

## 10. Decisions for Michael

1. **Sharing model:** sharing happens per library (shared folders are created as shared libraries; moving data in means re-encryption), revocation by re-encrypting into a new library. Recommended, because both formats force it and Seafile/Tresorit show it is acceptable to users.
2. **Confirmed 2026-12-02 (to be validated in the prototype).** **Who may repair on the user's behalf by default:** Aureka Cloud tier (simplest for SMEs), a Friend/NAS, or owner only (weakest durability). Recommended: Cloud tier by default, user can switch to own NAS.
3. **Android scope for v1:** client only (photo/folder backup, files on demand, sync), never a storage node. Recommended.
4. **Files on demand platforms for v1:** Windows and Android first, macOS (Swift File Provider extension) second, Linux full sync only. Recommended (9.1).
5. **Hot replica for sync libraries:** a full encrypted replica of recently used data on the Aureka Cloud tier by default, outside the durability math, for fast file opening. Recommended; alternative: own NAS, or no replica (slower opening) (9.1).
6. **Cross-tier credits in v1:** no conversion; Peoples credits only spendable in Peoples, Cloud paid in money. Recommended (9.5).
7. **Confirmed 2026-12-02 (to be validated in the prototype).** **Key recovery:** mandatory printed recovery code for every account; organization recovery key as a recipient of all company libraries for SME accounts; Shamir among Friends and hardware tokens later. Recommended (9.6).

## Sources

- rustic vs restic feature comparison (lock-free operations, two-phase prune): https://rustic.cli.rs/docs/comparison-restic.html
- rustic_core: https://github.com/rustic-rs/rustic_core
- restic repository design: https://restic.readthedocs.io/en/stable/100_references.html
- Kopia epoch manager (concurrent index writes, cleanup safety margin): https://pkg.go.dev/github.com/kopia/kopia@v0.23.1/internal/epoch
- syncthing-android discontinued: https://github.com/syncthing/syncthing-android
- Seafile data model (commits over content-addressed trees, encrypted libraries): https://manual.seafile.com/latest/develop/data_model/
- Android foreground service limits for `dataSync`: https://developer.android.com/about/versions/15/behavior-changes-15
- Windows Cloud Files API: https://learn.microsoft.com/en-us/windows/win32/cfapi/build-a-cloud-file-sync-engine
- macOS File Provider: https://developer.apple.com/documentation/fileprovider
- Android `DocumentsProvider`: https://developer.android.com/reference/android/provider/DocumentsProvider
- Android `VpnService` (one active VPN): https://developer.android.com/reference/android/net/VpnService
