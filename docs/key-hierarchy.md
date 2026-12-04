# Key Hierarchy

> Version 0.1, December 2026. M1 spec, part of [prototype-plan.md](prototype-plan.md). Implements rules K1–K4 and the account keyring / organization recovery key from [architecture-risks.md](architecture-risks.md) section 9.6 (decision 7, confirmed 2026-12-02). Uses the formats in [protocol-shards.md](protocol-shards.md). Walkthrough: [data-path.md](data-path.md).

## TL;DR

- **One secret to recover:** the random **account root key** (ARK, 256 bit). The printed recovery kit holds only the ARK and a format version (K3). No password, no node list.
- Each library has a random **library secret** (LS). Everything a library needs is derived from it or stored encrypted next to it. The restic master key is random (made by rustic at init) and stored wrapped; rustic is opened with it directly, so there is **no scrypt on the normal path** (spike finding 5).
- Devices get libraries through **wraps to their own public key** (K1). A stolen device exposes the libraries it was given, not the account.
- **Reading and writing are separate (K4).** Encryption decides who can read; ed25519 signatures checked by nodes decide who can write, publish refs or request deletion. A library's member list is signed by its admin key.
- **Repair/verify capability (K2)** is a separate random key. It reads the catalog (where shards are, their hashes) and can repair, but cannot decrypt any content.
- Discovery after total device loss: ARK → account key → **locator** → any known node → account keyring → libraries.

## 1. Overview

```
 Recovery kit (paper)                     Device (OS keystore)
 ┌──────────────────┐                     ┌──────────────────────────────┐
 │ ARK (256 bit)    │                     │ device signing key (ed25519) │
 │ format version   │                     │ device KEM key (X25519 …)    │
 └────────┬─────────┘                     │ cached: ARK (primary only),  │
          │ derive                        │         LS per library        │
          ▼                               └──────────────┬───────────────┘
 ┌──────────────────────────────┐                        │ unwrap
 │ account key (ed25519) ──► locator                     │
 │ keyring key (XChaCha20)       │                        │
 └────────┬─────────────────────┘                        │
          │ decrypts                                      │
          ▼                                               ▼
 ┌──────────────────────────────┐       ┌───────────────────────────────┐
 │ Account keyring (object)     │       │ Library keyset (object)        │
 │  per library: LS, admin key, │       │  LS wrapped per device         │
 │  library id, name, node hints│       │  (+ org recovery key, company) │
 └────────┬─────────────────────┘       └───────────────┬───────────────┘
          └───────────────────┬──────────────────────────┘
                              ▼
               Library secret LS (256 bit)
     ┌──────────────┬─────────┴────────┬──────────────────────┐
     │ derive       │ derive           │ derive               │ library vault (random, encrypted)
     ▼              ▼                  ▼                      ▼
 naming key    content key     escape-hatch password   restic master key (64 B)
 (object ids)  (commits,       (stock restic key file) K2 repair/verify key
               catalog names)                          admin signing key
```

## 2. Primitives

| Purpose | Primitive | Crate (prototype) |
|---|---|---|
| Hashing, KDF, keyed hash, Merkle tree | BLAKE3 (`derive_key`, `keyed_hash`), bao | `blake3`, `bao-tree` |
| Signatures | ed25519 | `ed25519-dalek` |
| Public-key wrapping | HPKE (RFC 9180), base mode, KEM see open question 1, HKDF-SHA256, ChaCha20-Poly1305 | `hpke` |
| Graviton objects | XChaCha20-Poly1305, random 24-byte nonce | `chacha20poly1305` |
| Engine content | restic format: AES-256-CTR + Poly1305-AES; scrypt only in restic key files | `rustic_core` |
| Randomness | OS CSPRNG | `getrandom` |

All derivations use `BLAKE3::derive_key(context, input_key)` with contexts `"aureka graviton 2026-12 <purpose>"`; below they are written as `KDF("<purpose>", key)`.

## 3. Account root key (ARK)

- 32 bytes from the OS CSPRNG, created at account setup. Never derived from a password.
- Stored on the user's **primary device(s)** in the OS keystore (Windows Credential Manager / DPAPI in the prototype) and on paper (recovery kit, §8). Secondary devices do not need it.
- Derived keys:

| Key | Derivation | Used for |
|---|---|---|
| account key (ed25519 seed) | `KDF("account signing", ARK)` | signs the account ref under the locator; acts as caller identity during recovery |
| keyring key | `KDF("account keyring", ARK)` | encrypts the account keyring object |
| locator | `KDF("locator", account public key)` | public lookup key on nodes (protocol-shards.md §8.3) |

The ARK is high-entropy, so recovery needs no slow password hash. Losing both the recovery kit and all primary devices loses the account; that is the documented trade-off of decision 7.

## 4. Library secret (LS) and what hangs off it

Created at library creation, 32 bytes random.

**Derived from LS** (cannot be rotated without a new library):

| Key | Derivation | Used for |
|---|---|---|
| naming key | `KDF("object naming", LS)` | object ids (protocol-shards.md §2.1) |
| content key | `KDF("content", LS)` | Graviton objects with content: commit objects, engine names in the catalog |
| escape-hatch password | base32 of `KDF("restic password", LS)` | the one stock restic key file in the repository (`keys/`); lets stock `restic` open a reassembled repository (D7) |

**Random, stored in the library vault** (rotatable):

| Key | Created by | Used for |
|---|---|---|
| restic master key (64 B) | rustic at `init` (repository key file written with the escape-hatch password) | opening the repository with `Credentials::Masterkey`, no scrypt |
| K2 repair/verify key (32 B) | Graviton | catalog encryption; `catalog_key = KDF("catalog naming", K2)` (§5) |
| admin signing key (ed25519) | Graviton | signs the member list (§6) |

The **library vault** is a Graviton object (replicated, kind `vault`) encrypted with `KDF("vault", LS)` and published through the library ref `vault` (signed by the admin key). Rotating K2 or the admin key writes a new vault.

Why the restic key stays random and not derived: rustic creates it at init, and keeping the restic repository a normal restic repository is the escape hatch. Recovery can still reach it two ways: from the vault, or with the escape-hatch password through the restic key file (scrypt, recovery only).

## 5. K2: repair/verify capability

- Holder can: decrypt the catalog (object ids, sizes, EC parameters, shard locations, bao roots), read and challenge shards, re-encode missing shards from any k others, upload them, write its own catalog segments and ref `catalog/<agent id>`, and tombstone **shards** it has replaced.
- Holder cannot: decrypt any engine object or Graviton content object, learn file or object names (`engine_name_ct` is encrypted with the content key), sign commits or heads, tombstone **objects**.
- Delegation: the owner gives the repair agent K2 (HPKE-wrapped to the agent's KEM key) and adds the agent's signing key to the member list with role `repair`. In the prototype the agent is a separate node container; later the Cloud tier (decision 2).
- Revocation: remove the agent from the member list (nodes stop accepting its writes immediately), rotate K2 (new vault, catalog re-encrypted on next compaction).
- Leaks to the agent: object sizes, counts and shard locations. Accepted for an "honest but curious" party (architecture-risks, K2).

## 6. K4: write capability and the member list

Signing keys decide what nodes accept. Encryption is never used for that.

```
MemberList {
  lib, counter,
  admin: public key,                    // current admin
  admin_chain: [ {old, new, sig_by_old} ], // rotations since genesis
  members: [ { key, role: writer | repair | account, label, added } ]
}  signed by the current admin key, purpose "members"
```

- **Library id** = `KDF("library id", genesis admin public key)`. A node receiving the first member list for a library checks that the genesis key (the first element of `admin_chain`, or `admin` if empty) hashes to the library id. No trust on first use; any later list must have a higher counter and a valid chain.
- Roles: `writer` (devices: shards, objects, own head and catalog refs, object tombstones), `repair` (§5), `account` (the account key: same rights as writer, used only during recovery until a new device key is enrolled).
- The **admin key** is held by the owner's primary devices and in the account keyring, so recovery restores it.
- Removing a device from the list stops its writes, ref updates and tombstones on all nodes as soon as they receive the new list.

## 7. Devices: enrollment and wrapping (K1)

Each device has:

- a **signing key** (ed25519), whose public key is the device id;
- a **KEM key pair** for HPKE (see open question 1);

both created on the device and kept in the OS keystore (prototype: Windows Credential Manager, DPAPI-protected; later Android Keystore, macOS Keychain).

A **library keyset** (replicated Graviton object, kind `keyset`, one current version per library, published through the library ref `keyset` signed by the admin key) contains one entry per recipient:

```
KeysetEntry { recipient: device id | org recovery key id, kem_id, enc, wrapped_LS }
```

`wrapped_LS` is LS sealed with HPKE to the recipient's KEM public key, with `info = "graviton/v1/keyset" ‖ library id`.

**Enrolling a device** (prototype: second machine or a fresh VM): the device shows its public keys as a pairing string; a primary device adds a keyset entry for it and adds its signing key to the member list as `writer`. A device only gets the libraries it is enrolled in.

**Organization recovery key** (decision 7, company libraries only): an extra keyset recipient **from library creation**, marked visibly in the UI, never on private libraries. The format supports it now; the prototype does not implement the admin side.

## 8. Account keyring, recovery kit and locator (K3)

### 8.1 Account keyring

A replicated Graviton object (kind `keyring`), encrypted with the keyring key, pointed to by the account ref under the locator:

```
Keyring {
  format, counter,
  libraries: [ { lib, name, LS, admin_signing_key, org: bool, node_hints: [node_id] } ]
}
```

It holds the library secrets directly (the ARK "wraps the keys of all libraries", architecture-risks 9.6). Node hints are a convenience; they live here, not in the kit.

### 8.2 Recovery kit

Printed once at setup (mandatory, decision 7) and shown again on request. Contents:

- **Recovery code**: `version (1 B) ‖ ARK (32 B) ‖ checksum (2 B, first bytes of BLAKE3)`, written as Crockford base32 in groups of four: 56 characters in 14 groups. The checksum catches typos before any network access.
- Human text: what this is, that it opens all libraries of the account, where to keep it, and that the recovering person needs the address of **one** node (a Friend's).
- No node list, no library list, no password (K3).

### 8.3 Recovery, step by step (demo step 5)

1. User types the recovery code on a fresh machine and the address of one node. The client checks the checksum and version → ARK.
2. Derive account key and keyring key; compute the locator.
3. Handshake with the node (protocol-shards.md §7.2), `GET /v1/locators/{locator}` → account ref. Verify signature and locator binding.
4. Fetch the keyring object (from that node or the nodes in `hints`), decrypt it → list of libraries with LS and admin key.
5. Per library: fetch member list and refs from the nodes in the library's hints, verify them, derive naming and content keys, read the vault (restic master key, K2).
6. Restore works now, using the account key as caller (role `account`).
7. Enroll the new machine: create device keys, add a keyset entry and a member-list entry (signed with the admin key), publish. From now on it acts as a normal device.

No coordinator, no copied configuration. If the vault cannot be read for some reason, step 5 falls back to the escape-hatch password and the restic key file.

## 9. Lifecycle

| Event | What happens | Reversible? |
|---|---|---|
| Device lost or stolen | Remove from member list (stops writes and deletes at once), remove its keyset entry. It can still read what it already had and, with LS, shards it can obtain; **full read revocation = re-encrypt into a new library** (decision 1). | yes |
| Repair agent replaced | Remove from member list, rotate K2. | yes |
| Admin key rotation | New member list with `admin_chain` entry signed by the old key. Library id stays. | yes |
| Recovery code lost, device still there | Print a new kit (same ARK). For real rotation: new ARK, re-encrypt keyring, new locator. | yes |
| Recovery code and all primary devices lost | Account lost. | no |
| ARK compromised | New ARK and keyring; libraries are safe only if LS is rotated too (new libraries). | partly |

## 10. Local key storage (prototype, Windows)

- Device signing and KEM keys, ARK (primary devices), LS per enrolled library, restic master key cache: Windows Credential Manager, protected by DPAPI for the user account.
- The agent process owns all keys; the tray app holds none (architecture-desktop.md).
- rustic's local cache contains only encrypted index and snapshot files; its location is chosen by the agent.

## 11. Open points

1. **Post-quantum wraps.** Content is encrypted symmetrically (AES-256, XChaCha20), which is considered safe against quantum computers. The **wraps** (keysets, K2 delegation) use a KEM, and a node could store them today and break them later ("harvest now, decrypt later"). Proposal: hybrid **X25519 + ML-KEM-768** as the KEM from the start (`kem_id` field allows it), if a reviewed Rust implementation is ready in time; otherwise X25519 in the prototype and hybrid before any real user data. The account path (ARK, keyring) is purely symmetric and not affected.
2. **Recovery code format.** Crockford base32 in groups (proposed, language-neutral) or 24 words (BIP-39 style; there is no official German word list).
3. **Does the ARK live on primary devices, or only on paper?** Proposed: on primary devices (convenient enrollment of new devices, matches 9.6). Paper-only is safer against device theft but makes adding a device require the kit.
