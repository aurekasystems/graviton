# Evaluation: Reusable Cores for Encryption, Erasure Coding and Distribution

> Version 0.1, November 2026. Desk evaluation (documentation, licenses, release history, architecture), no benchmarks or prototype code yet. Measured against [threat-model.md](threat-model.md) and [architecture-desktop.md](architecture-desktop.md).

## TL;DR

**No existing system can be reused as the Graviton core.** Every complete system either violates a hard requirement (restore without coordinator, tier-aware placement, untrusted nodes) or cannot be embedded in a Rust/Tauri client.

**Recommendation: build our own distribution layer in Rust, on top of proven libraries, and reuse `rustic_core` (restic repository format in Rust) for the snapshot/dedup/encryption layer.**

```
┌──────────────────────────────────────────────────────────┐
│ Snapshot layer     rustic_core (restic repo format)       │  reuse
│   chunking, dedup, encryption, snapshots, index files    │
├──────────────── custom rustic backend ───────────────────┤
│ Distribution layer (own code, graviton-core)              │  build
│   erasure coding    reed-solomon-simd                     │
│   placement         tier-aware k-of-n policy              │
│   repair            shard health + re-encode              │
│   storage proofs    BLAKE3 / bao-tree Merkle challenges   │
├──────────────────────────────────────────────────────────┤
│ Transport          HTTP over Headscale (prototype)        │  libraries
│                    iroh (Peoples), OpenDAL/S3 (Cloud)     │
└──────────────────────────────────────────────────────────┘
```

**The Friends prototype should be built on:** Rust, `rustic_core` behind a custom "Graviton backend", `reed-solomon-simd` for 6-of-12 style encoding, a minimal Rust storage-node daemon reachable over the Headscale tailnet, and BLAKE3 for shard hashing. Garage is a candidate for running Aureka's own Cloud tier later, not for the client.

Decided (2026-11-28): repository key instead of per-file keys, see [section 6](#6-decision-per-file-keys-vs-repository-key).

## 1. Requirements (from the threat model)

| # | Criterion | Source |
|---|---|---|
| R1 | Client-side encryption, random keys, no convergent encryption, encrypted metadata | Guarantee 1 |
| R2 | Integrity detectable on restore | Guarantee 2 |
| R3 | Erasure coding with **placement control**: losing any one tier is survivable | Guarantee 3 |
| R4 | Restore works **without the coordinator** (and without any single provider) | Guarantee 4 |
| R5 | Repair: detect missing shards and redistribute | Prototype step 3 |
| R6 | Storage proofs (Merkle challenges, third-party verifiable) | Guarantee 5 |
| R7 | Nodes can be untrusted (Peoples): no node can read, forge or silently drop data | Section 3 |
| R8 | License compatible with AGPL-3.0-only client/node | README |
| R9 | Embeddable in a Rust core (agent, CLI, Tauri) | architecture-desktop |
| R10 | Healthy maintenance | – |
| R11 | Windows support (agent as Windows service) | architecture-desktop |

## 2. Candidates at a glance

Legend: ✅ fits, ⚠️ partial / with work, ❌ does not fit.

| Candidate | Lang / License | R1 Crypto | R3 EC + placement | R4 No coordinator | R5 Repair | R6 Proofs | R7 Untrusted nodes | R9 Rust embed | R10 Health | R11 Windows |
|---|---|---|---|---|---|---|---|---|---|---|
| **Tahoe-LAFS** | Python / GPLv2+ or TGPPL | ✅ | ⚠️ EC yes, no tier policy | ✅ | ⚠️ client-driven | ❌ leases only | ⚠️ | ❌ | ❌ declining | ⚠️ |
| **Garage** | Rust / AGPL-3.0 | ❌ server-side | ❌ replication only | – | ✅ (within cluster) | ❌ | ❌ trusted cluster | ⚠️ server, not a library | ✅ | ⚠️ |
| **restic** | Go / BSD-2 | ✅ | ❌ | ✅ | ❌ | ❌ | ⚠️ storage only | ❌ | ✅ | ✅ |
| **rustic / rustic_core** | Rust / Apache-2.0 OR MIT | ✅ | ❌ (pluggable backend) | ✅ | ❌ | ❌ | ⚠️ storage only | ✅ | ⚠️ small team | ✅ |
| **Kopia** | Go / Apache-2.0 | ✅ | ❌ (ECC only for bitrot) | ✅ | ❌ | ❌ | ⚠️ storage only | ❌ | ✅ | ✅ |
| **Storj (uplink + satellite)** | Go / MIT (uplink), AGPL-3.0 (satellite, node) | ✅ | ⚠️ RS, geofencing, no tiers | ❌ satellite holds metadata | ✅ satellite | ✅ audits | ✅ | ❌ | ✅ | ✅ |
| **Sia (renterd)** | Go / MIT | ✅ | ⚠️ | ⚠️ | ✅ | ✅ | ✅ | ❌ | ✅ | ✅ |
| **rclone** | Go / MIT | ⚠️ crypt | ❌ no EC | ✅ | ❌ | ❌ | ⚠️ | ❌ | ✅ | ✅ |
| **reed-solomon-simd** (crate) | Rust / MIT | – | ✅ EC primitive | – | – | – | – | ✅ | ✅ | ✅ |

## 3. Complete systems

### 3.1 Tahoe-LAFS

The closest conceptual match: client-side encryption, capabilities (read/write/verify caps), erasure coding with zfec (default 3-of-10, "servers of happiness"), encrypted directory nodes for metadata, and storage servers that only see ciphertext. Restore works with just a capability and reachable servers.

Why not as the core:

- **Python**, not embeddable in a Rust agent or Tauri app. We would ship and supervise a Python runtime on every client, including Windows, where Tahoe has historically been the least polished platform.
- **No placement policy.** Server selection uses a permuted ring per file; there is no notion of tiers or failure domains. Guaranteeing "any one tier may fail" would require deep changes to the uploader.
- **No storage proofs.** Servers are checked by leases and client-side `deep-check`; there are no challenge/response audits against untrusted nodes. Repair is client-driven (`deep-check --repair`).
- **Maintenance is declining.** The last release is 1.20.0 (December 2024). In January 2026 Least Authority announced it would shut down the community servers it had been funding (test grid, new website), citing lack of funding and no transition plan (ticket #4192, March 2026).
- License (GPLv2+) would be compatible with AGPL-3.0 via "or later", so licensing is not the blocker.

**Verdict:** reference design. Borrow: capability model (separate read / verify caps, useful for third-party audits), "servers of happiness" as the placement success criterion, encrypted directory nodes.

### 3.2 Garage

Rust, AGPL-3.0, S3-compatible object store for self-hosting at small to medium scale (v2.3.0, April 2026, actively developed, NLnet funded). Zone-aware placement is a genuine strength.

Why not as the core:

- **Replication only, no erasure coding.** Storage overhead of 2× or 3× instead of 2× for 6-of-12 with much higher fault tolerance.
- **Trusted cluster model.** All nodes share a cluster secret and are administered together. Strangers' nodes (Peoples) or friends' machines cannot join a Garage cluster safely.
- Encryption is server-side (SSE-C at most); our encryption has to happen before data reaches it anyway.
- It is a server, not a client library.

**Verdict:** not for the client. **Strong candidate for the Cloud tier** if Aureka runs its own S3 nodes in AT/DE/CH: one Garage cluster with zones per location, accessed by the client like any other S3 endpoint. AGPL is no issue for us as operator.

### 3.3 restic

Go, BSD-2, very healthy (0.19.1, July 2026), excellent Windows support. Mature repository format: content-defined chunking, deduplication, AES-256 + Poly1305 with random nonces, encrypted index and snapshots, pack files. Backends are dumb file stores, so restore never needs a coordinator.

Why not as the core: Go, not embeddable in Rust; no erasure coding, placement, repair or proofs. The backend is a single location.

**Verdict:** its **repository format** is the most valuable reusable asset in this evaluation, and it is available in Rust (next section). Bonus: if Graviton reassembles a restic-format repository on restore, users can fall back to the standard `restic` / `rustic` tools, which strengthens guarantee 4.

### 3.4 rustic / rustic_core

Rust reimplementation of restic, repository-compatible, Apache-2.0 OR MIT (compatible with AGPL-3.0), `rustic_core` is a library crate (0.13 in 2026), runs on Windows. Backends are pluggable through a trait (list / read / partial read / write / remove of repository files), which is exactly where a distribution layer can be inserted.

Risks:

- **Small maintainer team** and 0.x API with breaking changes between minor versions. Mitigation: pin the version, keep our code behind our own backend trait, and keep the option to fork (license allows it).
- **Prune needs delete.** The threat model wants nodes without delete rights for the owner's credentials (ransomware). The distribution layer must implement deletion as delayed, signed tombstones rather than immediate removal.
- **Partial reads.** rustic reads byte ranges of pack files. Erasure coding must therefore work in fixed-size stripes so a range can be served by decoding only the affected stripes.

**Verdict:** **reuse as the snapshot layer.**

### 3.5 Kopia

Go, Apache-2.0, healthy, good Windows support and a GUI. Similar to restic (content-addressed, encrypted, deduplicated). Its Reed-Solomon "ECC" option protects against bitrot inside one storage location; it does not distribute shards.

**Verdict:** reference only; not embeddable, no Rust implementation. restic/rustic wins because of the Rust library.

### 3.6 Storj (uplink, storage node, satellite)

The most complete system for untrusted nodes: client-side encryption, Reed-Solomon (e.g. 29-of-80), audits, repair, per-subnet placement rules and geofencing. uplink is MIT, satellite and storage node are AGPL-3.0, all in Go.

Why not:

- **The satellite is the metadata authority.** Object metadata and piece locations live there; without the satellite, restore is not possible. This contradicts guarantee 4 at its core.
- Running our own satellite means operating a large Go service with a database; it is designed for Storj's own network, not for three tiers with friends.
- Not embeddable in Rust.

**Verdict:** no. Borrow: audit design (random stripe challenges, containment for unresponsive nodes), repair thresholds (repair when available pieces drop below a threshold, not at the first loss), one-piece-per-/24-subnet rule for Peoples.

### 3.7 Sia (renterd)

Go, MIT, erasure coding, storage proofs and repair. Built around a blockchain with storage contracts and payments in Siacoin. **Rejected** because of the "no blockchain" decision; architecture is inseparable from it.

### 3.8 rclone

Go, MIT, great for backends (70+ providers) and has a `crypt` overlay, but no erasure coding and no placement. Useful as a user tool, not as a core. In Rust, **OpenDAL** (Apache-2.0, Apache Software Foundation) covers S3 and many providers and is the better choice for the Cloud tier transport.

## 4. Libraries for the own distribution layer

| Purpose | Choice | License | Notes |
|---|---|---|---|
| Erasure coding | **reed-solomon-simd** (3.x) | MIT | Leopard-RS based, O(n log n), SIMD on x86 and ARM, up to 32768 shards, actively maintained. Alternative: `reed-solomon-erasure` (MIT, GF(2^8), max 256 shards, older). |
| Shard hashing, Merkle proofs | **blake3** + **bao-tree** | CC0 / Apache-2.0; MIT / Apache-2.0 | Verified streaming and range proofs: a node answers a challenge with the requested chunk range plus a proof against a root the owner stores. |
| Encryption (own objects, placement catalog) | RustCrypto `chacha20poly1305` (XChaCha20-Poly1305) | MIT / Apache-2.0 | Random keys and nonces; for anything not inside the restic format. |
| Transport, Friends prototype | HTTP (e.g. `axum` / `reqwest`) over the Headscale tailnet | MIT | Simplest possible; WireGuard already encrypts and authenticates hosts. |
| Transport, Peoples | **iroh** (1.0, June 2026) | MIT / Apache-2.0 | QUIC with NAT hole punching and relays, dial by public key. Removes the Headscale dependency once strangers join. |
| Transport, Cloud | **OpenDAL** | Apache-2.0 | S3 (Garage, Infomaniak, Hetzner, AWS) and others through one API. Supports open question 3. |
| Signatures (ledger, tombstones, node identity) | `ed25519-dalek` | BSD-3 | Compatible with iroh node keys. |

All are compatible with AGPL-3.0-only and build on Windows, macOS and Linux.

## 5. How the recommended stack maps to the open questions

- **Index without SPOF (open question 1):** in the restic format the index and snapshots are themselves encrypted repository files, so they are erasure-coded and distributed like any data. What remains is a small **placement catalog** (which shard of which file is on which node), which is itself encrypted and distributed, plus a tiny **root pointer** (repository key + node list + catalog location) kept by the user and, later, Shamir-shared among Friends. For the Friends prototype, "ask every known node for shards of file X" is an acceptable fallback that needs no catalog at all.
- **Restore without coordinator (guarantee 4):** the client needs only the root pointer and reachable nodes. The coordinator is used for matchmaking and credits, never on the restore path.
- **Tier placement (guarantee 3):** owned entirely by our placement code. Rule for the example 6-of-12 with 3/5/4: every tier holds at most n − k = 6 shards. The rule is testable as a pure function.
- **Storage proofs (guarantee 5):** the owner keeps a BLAKE3 root per shard (in the catalog); a verifier with the root (a "verify capability", Tahoe-style) can challenge without being able to decrypt.

## 6. Decision: per-file keys vs. repository key

The README states "a random key per file". The restic format instead uses **one random repository master key** with a random nonce per blob. This still satisfies the actual goal (no convergent encryption, no confirmation attacks, because chunk IDs and the index are encrypted and only the key holder can compute them), but it is not literally per-file.

| Option | Effect |
|---|---|
| **A. Accept repository key** (chosen) | Reuse rustic_core as is. Dedup within one user's repository keeps storage cost low. Requirement is reworded to "random keys and nonces, no convergent encryption, no cross-user dedup". |
| B. Keep per-file keys | Drop rustic_core and write our own chunk store; roughly the snapshot/dedup part of the work comes back on our plate. Only needed if sharing individual files with others becomes a feature. |

**Decided 2026-11-28: option A.** README and threat model are updated accordingly, including the key model (separate repositories per device and for sensitive data, share repositories for single files).

Per-file sharing can still be added later on top of option A by re-encrypting shared files into a separate object with its own key.

## 7. What the Friends prototype should be built on

1. **`graviton-core`** (Rust): implements a `rustic_core` backend that stripes each repository file, encodes it with `reed-solomon-simd` (configurable k-of-n, start with 4-of-8 across 3–5 nodes), hashes every shard with BLAKE3 and places shards by a tier-aware policy (all nodes in tier "Friends" for now, the policy code already tier-aware).
2. **`graviton-node`** (Rust): minimal shard store (put / get / list / challenge), no delete for the owner except delayed signed tombstones, reachable over the Headscale tailnet.
3. **CLI**: `backup`, `restore`, `check` (shard availability + Merkle challenge), `repair`.
4. **Tests from the threat model:** stop nodes until k remain, flip bytes in shards, restore with no coordinator running, verify a restored repository with stock `restic check`.

Not in the prototype: iroh, OpenDAL / Garage, credits, reputation, Shamir.

## 8. Next steps

1. ~~Confirm option A in section 6~~ (done).
2. Spike (1–2 days): `rustic_core` with a custom backend that just writes files to two local directories, to validate the backend trait, partial reads and pruning behavior before committing to it.
3. Write the shard format and node protocol spec (`docs/protocol-shards.md`).
4. Friends prototype as above.

## Sources

- Tahoe-LAFS release 1.20.0: https://lists.tahoe-lafs.org/pipermail/tahoe-dev/2024-December/010111.html
- Least Authority infrastructure shutdown: https://lists.tahoe-lafs.org/pipermail/tahoe-dev/2026-January.txt, ticket #4192: https://www.tahoe-lafs.org/trac/tahoe-lafs/ticket/4192
- Garage: https://git.deuxfleurs.fr/Deuxfleurs/garage, LWN "A look at MinIO alternatives: Ceph and Garage" (June 2026): https://lwn.net/Articles/1077739/
- restic 0.19.1: https://restic.net/blog/2026-07-05/restic-0.19.1-released/
- rustic_core: https://github.com/rustic-rs/rustic_core, https://docs.rs/crate/rustic_core/0.13.0
- Kopia: https://github.com/kopia/kopia
- Storj uplink: https://github.com/storj/uplink
- reed-solomon-simd: https://github.com/AndersTrier/reed-solomon-simd
- iroh 1.0: https://iroh.computer/blog/v1
