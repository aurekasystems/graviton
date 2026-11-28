# Threat and Trust Model

> Version 0.1, draft. This document defines what Graviton guarantees and whom it protects against. Every further decision must be measured against it.

## 1. Assets

| Asset | Protection goal |
|---|---|
| File contents | Confidentiality, integrity, recoverability |
| Metadata (names, folder structure, timestamps) | Confidentiality, integrity |
| User key material | Confidentiality, recoverability |
| Index (which shard lives where) | Availability, integrity; confidentiality where possible |
| Credits / reputation | Integrity (unforgeable) |

## 2. Guarantees

1. **Confidentiality:** No storage node, coordinator or Aureka employee can read contents or metadata. Encryption happens exclusively on the user's device, with random keys and random nonces, using one random master key per repository and no cross-user deduplication (no convergent encryption, so no confirmation attacks of the form "is file X stored here?").
2. **Integrity:** Any tampering with a shard is detected on restore (authenticated encryption, hash tree over the shards).
3. **Recoverability:** A backup remains recoverable as long as at least *k* of *n* shards are reachable, and the placement scheme ensures that the **total loss of any one tier** (Friends, Peoples or Cloud) is survivable.
4. **Independence:** No single provider, including Aureka, can prevent access to backups through account lockout, insolvency or shutdown. *(Depends on open question 1, the index.)*
5. **Verifiability:** Whether a node still holds its shards can be checked via time-limited Merkle challenges, including by third parties.

**Not guaranteed:** anonymity towards the coordinator (it knows accounts and node IPs), hiding the total size of a backup, protection of an already compromised endpoint.

### Key model (decided 2026-11-28)

- **One random master key per repository** (restic repository format), random nonces per blob, chunk IDs and index encrypted. No convergent encryption and no cross-user deduplication, so confirmation attacks stay impossible.
- **Why not per-file keys:** they would still have to be wrapped by a master key, so compromising that key exposes everything either way. Per-file keys add complexity without changing what an attacker with the master key can read.
- **Limiting blast radius:** separate repositories (each with its own key) per device and for especially sensitive data.
- **Sharing single files** (later): via dedicated share repositories with their own key, never by handing out the main repository key.
- **Key recovery:** Shamir *t*-of-*m* of the repository key among Friends remains an idea, see 5.5.

## 3. Adversaries and trust assumptions

| Actor | Trust | Assumption / protection |
|---|---|---|
| **Own device** | Fully trusted | If compromised (malware), everything in plaintext there is lost. Explicitly out of scope, except: backups taken before the compromise stay unchanged (versioning, no delete rights on shards). |
| **Friends** | Partially trusted | Curious but cooperative. May see shards (encrypted), never a whole key. May go offline or lose contact. |
| **Peoples** | Untrusted | May lie, delete data, fake storage, split into many identities (Sybil), collude. Defenses: audits, reputation, spreading across many nodes and networks, limiting shards per node/network. |
| **Cloud providers** | Partially trusted | Keep up availability, but may lock accounts, hand over data (authorities) or go insolvent. Only see ciphertext. |
| **Coordinator / Aureka** | Partially trusted ("honest but curious") | Runs the credit ledger and matchmaking. Must not be able to read contents. If it fails, restore must still be possible. Tampering with the ledger must be detectable through signatures. |
| **Network attacker** | Untrusted | Can eavesdrop and disrupt. Defenses: transport encryption (WireGuard/Headscale in the prototype); shards are encrypted anyway. |
| **Authorities / legal process** | – | May demand disclosure of shards or account data. Only ciphertext can be disclosed. Liability question open (see 5.4). |

## 4. Explicitly out of scope (for now)

- Protection against an attacker who controls the endpoint *and* enough Friends key shares.
- Traffic analysis (who backs up how much, when).
- Global adversaries controlling all three tiers simultaneously.

## 5. Open questions and how they relate to the model

1. **Index without SPOF:** Guarantee 4 depends on it. Options: distribute the index itself, encrypted and erasure-coded like a normal backup, and keep only a small "root pointer" with the user + Friends; or Tahoe-LAFS-style capabilities. Must be discoverable without the coordinator.
2. **Credits across tiers:** Affects ledger integrity. Cross-tier settlement increases the incentive for Sybil attacks in Peoples to "earn" cloud storage.
3. **Cloud only Aureka, or third parties (Infomaniak, Hetzner, S3):** Multiple providers strengthen guarantee 4 (no dependency on Aureka) but increase integration and contract effort.
4. **Liability for third-party encrypted data (AT/EU, e.U.):** Affects Friends and especially Peoples node operators, and Aureka as intermediary. Check hosting safe harbour (DSA / Austrian ECG). **Clarify with a lawyer before Peoples.**
5. **Key recovery:** Candidate: Shamir *t*-of-*m* among Friends. Trade-off: *t* too low = Friends can collude; *t* too high = key lost when contact is lost. Alternatives/additions: paper recovery key, hardware token.

## 6. Implications for the Friends prototype

- Encryption and erasure coding entirely on the client.
- Shards on 3–5 own nodes via Headscale; no assumptions about strangers needed.
- Index initially local + stored as an encrypted object on the nodes (first approximation of question 1).
- Derive test cases directly from section 2: shut down nodes, tamper with shards, run without the coordinator.
