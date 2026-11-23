# Kith changes for OpenWorkplace

Written 2026-11-22. This is the work plan for the changes Kith needs before and while OpenWorkplace is built on it. The
owner asked for this work to be done in Kith first (`requirements.md`, "Kith changes"). Each change is made in a
separate worktree and branch of `/Users/carter/Code/kith`, never in the main checkout.

**Baseline (as first written).** Kith v0.3.0 (`ff34a00`) plus the owner's then uncommitted work, called **the
in-progress work** here: a one-time code alone no longer signs in (§2.3); CORS on discovery, JWKS, token and userinfo
(§7.1.1); `agent` devices (§1.3.3); admin AAL2 (§7.10); phone sign-in by QR code (now §7.15); IPv6 limits by /64; the
visitor's address behind CloudFront.

**Re-baselined (2026-11-22, later) against branch `openworkplace-phase1` at `ce3a519`**, in the worktree
`/Users/carter/Code/kith-openworkplace` (273 Rust tests passing). The in-progress work is now commit `40a2b54` on Kith's
`main`, and the branch merges it with work done since v0.3.0: resource hierarchy, typed values (entity references
among them) and assumable roles (spec §4.2.1, §4.2.2, §4.3.1, with `authz.json` cases in Rust, JS and Python);
step-up per permission with RFC 9470 challenges (§4.3.2, §7.3.1); verified domains and names in a verified domain
(§7.8.3, §7.8.4); profile and whoami (§7.14); email sign-in links (§7.8.5); phone sign-in (§7.15); the account page's
authenticator setup (§7.11); and an AWS IAM importer. The version is still 0.3.0 and nothing is tagged. Section
numbers in this plan follow the merged spec: §7.14 is now profile and whoami, §7.15 phone sign-in, §7.16 the "not yet
implemented" list. Each item below has a **Status** line; the summary table's last column says the same in short.
Since that re-baseline, K2 is done on the same branch.

**How each change is done** (Kith's `CLAUDE.md`): test first, watched failing for the right reason; then, together,
the `spec/` section and its "not yet implemented" list, `docs/roadmap.md` ("What works today", "Known gaps",
milestones), `README.md` (usage block, crates table), the route table in `crates/kith-hub/src/lib.rs` if routes
change, `CLAUDE.md`'s vector table if a vector file is added, and `CHANGELOG.md`. Clippy stays clean and
`scripts/test-all.sh` passes. Each item below lists only what is specific to it.

**Sizes** (rough, one person): small = up to 2 days, medium = up to 2 weeks, large = more.

**Numbering.** These K numbers replace the K list in `e2ee.md` §16 and the R list in `kith.md` §9.2. The mapping is in
the last section.

**Grants and tenant hubs (revision of 2026-11-22).** This follows the owner's decision that Kith stores per-object
shares as grants, and the next one, that each customer runs its own hub certified by the CarterTech root
(`requirements.md`). The design is `kith-grants.md`, a draft Kith spec chapter (§11). It adds K22 to K25, moves K7,
the store part of K12, the parents part of K15 and the follower part of K17 into phase 1, and replaces the earlier plan
of share rows in OpenWorkplace's database.

**Per-device encryption (revision of 2026-11-22, later).** This follows the owner's decision that sealed data is
encrypted per device, like Signal, with no account-wide key (`requirements.md`, "Encryption per device, like Signal"),
which supersedes the account ring of `e2ee.md`. It changes K3, K4, K5, K6, K9, K14, K16, K22 and K24; the costs are in
"Per-device encryption: what changed and what it costs".

## Summary

| Id | Change | Size | Depends on | Needed by | Status at `ce3a519` (and after K2) |
|----|--------|------|------------|-----------|----------------------------|
| K1 | Release 0.4.0 with the in-progress work | small | none | **M1 start** | partly: the in-progress work is committed (`40a2b54`) and merged; the version bump, `rusqlite` 0.41, the two notes and the tag remain |
| K2 | `kith-core` builds for wasm32 without Cedar, with time passed in | medium | K1 | **M1 start** | **done** on `openworkplace-phase1` (see K2) |
| K3 | Vault format v1: RFC 9180 HPKE, per-recipient wraps, receive keys, binary forms, vendored ratchet | medium–large | K2 | **M1 start** | **done** at `085ba01` (rings with a leaf per device, binary temporal key, vendored ratchet, epoch inbound keys) |
| K4 | Signed key shares to device keys | medium | K3 | **M1 start** | **done** at `085ba01`, with device access scopes (temporary devices too) and history grants; hub storage of them is K6 |
| K5 | Passkey RP ID at the registrable domain; no PRF | small | K1 | **before the first passkey** | **done** at `831d30a` (`--rp-id` checked, `--earlier-rp-id` so existing passkeys keep theirs); live hub not reconfigured |
| K6 | Add, remove and rotate a device from an app's origin, with optional history sync | medium | K1, K5 | M1 | partly: software joins with an `xkey`, and the CORS layer (exact paths only) to extend |
| K7 | Resource-server conveniences in `kith-core` | small–medium | K2 | **M1 start** (K22) | **done** at `644e36b` (`@id` reasons in all three, claims mapping, `authorize_many`, newest-Cedar CI job) |
| K8 | Limits and invitation tickets for a public hub | medium | K1 | M1 launch | partly: per-visitor limits (IPv6 /64, CloudFront) and limits on login, registration, join and email links |
| K9 | Browser recovery, the recovery kit as a device, and device removal on the account page | medium | K6 | M1 launch | untouched |
| K10 | A Kith hub container image | small–medium | K1 | first production release | untouched |
| K11 | `kith-graphql` for Rust, and GraphQL vectors | medium | K7 | OpenWorkplace's GraphQL surface | untouched |
| K12 | Hub state in Postgres | large | K1 (trait); K8 (the rest) | **M1 start** (store trait and grant tables); M1 launch (the rest) | untouched |
| K13 | Runtime client administration | medium | K1 | per-tenant webmail origins | partly: admin AAL2; §7.2.1 is still a draft |
| K14 | Sign-in ceremony on the app's origin | medium | K5, K13 | installed iOS app | untouched |
| K15 | Resource parents, entity references, schemas, partial evaluation | medium–large | K7 | **M1 start** (parents); Drive (M4) (the rest) | partly: **parents and entity references done** (§4.2.1, §4.2.2); schemas and partial evaluation remain |
| K16 | Organisation hooks: audit certs and recovery readers as recipients | medium | K3, K4 | M2 orgs | partly: `agent` devices |
| K17 | Delegated administration (spec §10) | large | K12 | delegated chartering, tenant sub-admins | untouched |
| K18 | Third-party API clients | large | K13 | third-party apps, agents | untouched (step-up challenges, §4.3.2, are adjacent, not part of it) |
| K19 | RustCrypto generation upgrade | large | K2–K4 | after M1 | untouched |
| K20 | Hub page theming and translation | medium | K1 | "skinnable" sign-in | untouched |
| K21 | DNS names for hosted domains | medium | K1 | `_kith` as default proof | partly: domain proofs at `_kith-challenge` and WebFinger for names in a verified domain; registration, DNSSEC and the pointer remain |
| K22 | Object grants: grant log, operations, replica and evaluator (spec §11) | large | K7, K12, K15, K23 | **M1 start** | **phase 1 mail subset done** at `80abccb` (hub guardrails, Postgres store, CLI, M4 parts left) |
| K23 | Hub charters: tenant hubs certified by a root | medium | K1 | **M1 start** | mostly done at `6a47889` (chains, vectors, hub route, CLI); `issue`/`sequence` caps, home rule, JS/Python remain |
| K24 | Verifying many hubs in `kith-core`, and a Rust feed follower | medium | K2, K3, K23 | **M1 start** | untouched |
| K25 | Many tenant hubs in one hub process | large | K12, K23 | hosted tenant hubs beyond a handful | untouched |
| K26 | Access tokens bound to the session key with DPoP | medium | K1 | temporary devices (K6), before public launch | untouched (`dev` is already in session grants and access tokens) |

---

## The changes

### K1. Release 0.4.0 with the in-progress work

**Status at `ce3a519`.** Partly done. The in-progress work is commit `40a2b54` on Kith's `main`, merged into
`openworkplace-phase1` with the later work (see the re-baseline). Remaining: the version bump to 0.4.0 (still 0.3.0),
dating the CHANGELOG, `rusqlite` 0.41 (still 0.40.2 with `libsqlite3-sys` 0.38.2, so RUSTSEC-2026-0459 stands), the
`agent` compatibility note in "Changed", the `rsa` 0.10 note in the roadmap (it still says "No patched version exists"),
and the tag. The release now carries much more than the in-progress work, so its CHANGELOG is the whole "Unreleased"
section.

**Why.** OpenWorkplace needs a pin it can ship (R9). v0.3.0 lets a one-time code alone start a session on `/oauth/login`
and `/v1/auth/verify` (`kith.md` §9.1 item 2, §10; decision 2; §9.2 R1; `critique.md` X2).

**In Kith.**
- The owner commits the in-progress work. Bump `version` in the workspace `Cargo.toml` to 0.4.0, date the
  "Unreleased" section of `CHANGELOG.md`, tag `v0.4.0`.
- In the same release, update `rusqlite` to 0.41 or later so that `libsqlite3-sys` 0.39+ clears RUSTSEC-2026-0459
  (`critique.md` F6), if it builds without API changes; otherwise as its own patch release.
- CHANGELOG "Changed": a key log that holds an `agent` device does not parse in 0.3.0 (`DeviceKind` has no fallback
  variant), so verifiers and hubs must upgrade together (`kith.md` §9.1 item 19).
- `docs/roadmap.md` "Dependencies": `rsa` 0.10.0 was published on 2026-11-08 and RUSTSEC-2023-0071 now lists it as
  patched (`kith.md` §9.1 item 14), so "No patched version exists" is out of date. The upgrade itself is K19.

**Tests.** The in-progress work brings its own (`hub/tests/oidc.rs`, `hub/tests/handoff.rs`, the agent test in
`core/kel.rs`). Run `test-all.sh`, `cli-flows.sh` and `oidc-demo.sh` before tagging.

**In-progress work.** Covers it fully, apart from the version bump, the tag and the two notes above.

**Size** small. **Depends on** nothing.

**Meanwhile.** Pin a commit of `openworkplace-phase1` (`ce3a519` or later; `ff34a00` before it) with `min_aal: Some(2)`
on the `openworkplace-web` client, the `humans-need-aal2` forbid in OpenWorkplace's policies, and the
backend-for-frontend sign-in, which needs no CORS (`kith.md` §6.2, §9.1).

### K2. `kith-core` builds for wasm32 without Cedar, with time passed in

**Status at `ce3a519`.** Done on `openworkplace-phase1` (see "Done" at the end of this item).

**Why.** Accounts are sealed by default (owner decision; R14), so the browser's engine worker must unwrap content keys,
open container rings (the skip ratchet) and verify key logs and receive-key records (K3) to trust other people's device
keys and signatures (R7, R16; `e2ee.md` D19, §4.2 gaps 2
and 15, §16 K1; `kith.md` §1.4, R16). Today `getrandom` 0.2 without `js` stops the wasm32 build; once that is fixed
the whole crate compiles, but `util::now()` traps with `unreachable` at run time; and the crate pulls Cedar, `rsa` and
`bls12_381` into every build (`kith.md` §1.4, measured).

**In Kith.**
- **Cargo features** in `crates/kith-core/Cargo.toml`. `default = ["authz", "dag", "beacon", "ots"]` keeps today's
  build. Always built: `canon`, `util`, `keys`, `sshsig`, `webauthn`, `policy`, `kel`, `alias`, `session`, `jws`,
  `token`, `resolve`, `vault`. `authz` gates `authz` and `bundle` (`cedar-policy`); `dag` gates `dag`, `pdag`, `revoke`
  and needs `authz`; `beacon` gates `beacon` (`bls12_381`, `rsa`); `ots` gates `ots` (`ripemd`). The exact edges come
  out of building with `--no-default-features` (`kel` uses `alias` and `policy`; `alias` uses `session`).
- Under `[target.'cfg(target_arch = "wasm32")'.dependencies]`: `getrandom = { version = "0.2", features = ["js"] }`.
  A `js` feature adds `js-sys` for the clock.
- **Time as an argument.** Each function that reads the clock gets an `_at` variant; the old name calls it with
  `util::now()`: ```rust pub fn new_inception_at(manage: SignerPolicy, next_rotation: &SignerPolicy, devices:
  Vec<Device>, now: i64) -> Event; pub fn next_event_at(state: &KeyState, body: EventBody, now: i64) -> Event; impl
  SessionKey { pub fn create_at(did: &str, device: &Device, signer: DeviceSigner, ttl: i64, now: i64) -> Result<Self>; }
  // and PrivateAlias::prove_at, revoke::Entry::new_at, beacon::Heartbeat::new_at ``` `util::now()` reads `SystemTime`
  natively and `js_sys::Date::now()` on wasm32 with `js`. On wasm32 without `js` it does not exist, so a missing clock
  is a compile error, not a trap. The same variants later let the hub inject a clock in tests (roadmap "Tests").
- Document that keys Kith does not hold (non-extractable WebCrypto keys) sign key-log events through
  `Event::signing_message()` and `Event::add_sig(Sig)`, which exist.
- No `no_std` requirement (see D2).

**Spec.** `spec/README.md` "Conformance": a **Key holder** profile (key-log replay and the vault, `kel.json` and
`vault.json`), claimed by the Rust implementation natively and on wasm32.

**Vectors.** New `spec/test-vectors/kel.json` (the roadmap lists "no shared vectors yet for KEL events"): logs that
verify (inception, `add_device` with an `xkey`, `revoke_device`, `rotate`, passkey-signed events, an agent device)
with the expected key state (DID, devices, xkeys, revoked ids), and logs that must fail (fork, missing proof of
possession, a revoked signer, an agent at AAL2). Written by `KITH_WRITE_VECTORS=1 cargo test -p kith-core --test
kel_vectors`, which asserts what it writes, as `policy_dag_vectors` does. Run natively and on wasm32 under Node
(`wasm-bindgen-test`), from `scripts/test-all.sh` and `ci.yml`, plus `cargo check -p kith-core --no-default-features
--target wasm32-unknown-unknown` with and without `js`.

**Test first.** The wasm32 vector run fails (first on `getrandom`, then on `unreachable` from `now()`), then passes.

**Docs.** Roadmap "What works" and the "Tests" gap; README crates table (features); `CLAUDE.md` (`kel.json`).

**In-progress work.** No. **Size** medium. **Depends on** K1 (branch from the release).

**Meanwhile.** Nothing good. The contingency (`critique.md` X1 c) is an OpenWorkplace-maintained branch with the same
formats. OpenWorkplace's server uses native `kith-core` either way.

**Done** (commit `7b27da1` on `openworkplace-phase1`). As planned: the four features with `default = ["authz", "dag",
"beacon", "ots"]`, where `dag` needs `authz` and `beacon` (revocation heartbeats carry beacon values); the `_at` forms,
also for `session_token_at` and `delegate_at`; `kel.json` (seven logs that verify, with their key state, among them a
passkey-signed `add_device` and an agent device; twelve that must fail); the key holder profile in `spec/README.md`;
`scripts/wasm-check.sh` in `test-all.sh` and a CI job, running `kel.json` and `tokens.json` under Node. Differences:
- No `js` feature for the clock. On wasm32 the clock-reading forms do not exist at all, so the browser passes
  `Math.floor(Date.now() / 1000)` itself, and the check is one build, not two.
- `token::AccessClaims::principal` is behind `authz`; the shared `present` deserializer and the hex helpers moved to
  `util` (`ots::hex` re-exports them).
- `webauthn::soft_assert` writes clientDataJSON in a fixed member order: Cedar turns on serde_json's
  `preserve_order`, so the software passkey signed different bytes with features off. Only tests and demos use it.
- `Cargo.lock` pins `wasm-bindgen` 0.2.127 to match the installed `wasm-bindgen-test-runner`; CI installs the
  version the lock names.
- Tests: `cargo test --workspace` 279 passed (273 before); with default features off 77 natively and 4 on wasm32;
  JS 243 and Python 234 unchanged.

### K3. Vault format v1: RFC 9180 HPKE, per-recipient wraps, receive keys, binary forms, vendored ratchet

**Status at `085ba01`.** Done on `openworkplace-phase1` (commits `2ff107f`, `e21c024`, `ec333b3`, `085ba01`; 300 Rust
tests): RFC 9180 HPKE (own code over `X25519Secret`, `hpke` 0.12 as an oracle), wraps and recipient lists, sealed
objects, receive-key records with `rkey::recipients`, `Signer`, `TemporalKey::derive`, the old seal removed. The second
part landed with K4: rings keep **one leaf per device** (`GroupKeyring::add_readers` gives one signed `join` share per
device; `new_lineage` removes leaves, starts a lineage and shares it to the rest; no history links, `lineage_start` for
history shares); the binary `TemporalKey` (§6.6.5) is 145 bytes plus the group, since the ratchet state is 130 bytes
with its salt, not 98; `skip_ratchet` 0.3.0 is vendored as `vault/ratchet.rs` (Apache-2.0, `NOTICE`, upstream git
`b5b458c`; `inc_by` is a loop, outputs unchanged, the crate kept as a native test oracle); **epoch inbound keys** are
in (`TemporalKey::inbound_key`), because the per-device plan still needs them for single-seal ingest into shared
mailboxes ("Per-device encryption: what changed and what it costs"). Ring vectors (9 revisions, 8 must-fail) are in
`vault.json`, natively and on wasm32; `CLAUDE.md`'s vector table is updated. Left: publishing an inbound public key
authentically (application or K24), X-Wing.

**Why.** R14. The format must be frozen before any account data is stored (`e2ee.md` D27, phase E0). The owner then
decided that sealed data is encrypted per device, like Signal: each object is encrypted once and its content key is
wrapped separately to every recipient key, with no account-wide root key (`requirements.md`, "Encryption per device,
like Signal"; it supersedes the account ring of `e2ee.md` D5 and §4.3). Today the vault's seal is "HPKE-shaped", not
RFC 9180, and has no suite id (D7); encodings are JSON and base64url; random 96-bit nonces sit directly under the
snapshot key, which is fine for one message per revision and not for an epoch of 100,000 objects; there is no recipient
list; a device's X25519 key cannot rotate without re-adding the device (§1.3.2: "To change one, add a new device"); no
vectors; `skip_ratchet` 0.3.0 has had no release since 2023-07-19 (`e2ee.md` §4.2 gaps 3, 4, 6, 7, 9, 10, 16; §16 K2,
K5, K6, K7; risk 7; `kith.md` §4.6, R17).

**Spec, chapter 6.**
- §6.2 Group keyrings, now for **shared containers** only: a mailbox, folder, calendar, address book or document that
  more than one person reads. A person's own data has no ring (§6.3). A ring's readers are devices, not people (§6.3.1).
  A revision is an **epoch**. A writer MAY encrypt many objects under one revision but MUST NOT use a snapshot key as an
  AEAD key for more than one message: per-object keys are derived from it or wrapped under it. Revisions advance when a
  reader is added "from now on" or on a schedule. Removing any reader (a person, one of their devices, a recovery kit,
  an audit cert) starts a new lineage, the owner's "new epoch on removal"; so does a schedule (RECOMMENDED 30 days), so
  that lineages are time slices a device's history window can select (§6.7). "Advance on every write" stays as one
  allowed policy. An epoch MAY have an inbound key pair derived from `K(l, e)`, so a writer without the ring (the
  ingest server, a sender in another account) seals a content key to the container once.
- §6.3 Recipients and wraps (replaces "Sealing to devices"). An object is encrypted once under its own 32-byte content
  key, which is wrapped with RFC 9180 HPKE base mode separately to each **recipient key**: the current receive key
  (§6.3.2) of every active device of every person with access; each **receive-only device** (a device with `caps: []`,
  which cannot sign in, §1.5: a person's recovery kit, an org recovery reader, an audit cert, K9 and K16); or a
  container epoch's inbound key, which stands for all the ring's readers.
  - Suite DHKEM(X25519, HKDF-SHA256) `0x0020`, HKDF-SHA256 `0x0001`, ChaCha20Poly1305 `0x0003`; every sealed value names
    its suite. X-Wing (`0x647a`) is reserved, not implemented, until its draft is final (`e2ee.md` D7, risk 8). `info`
    is `"kith vault v1 "` ‖ purpose ‖ `0x00` ‖ the caller's context (for OpenWorkplace: container or account, object id,
    key generation), so a wrap moved to another object does not open.
  - A **wrap** is `version(1) ‖ kem(2) ‖ kdf(2) ‖ aead(2) ‖ key_id(8) ‖ enc(32) ‖ ct(48)`: 95 bytes with X25519, 1,183
    with X-Wing, with `key_id = SHA-256(public key)[0..8]` and `ct` the sealed content key. A **recipient list** packs
    wraps behind one suite header and a count: 88 bytes per recipient. Each recipient costs one HPKE seal (about 50 µs
    on a server core, estimate): a person with three devices and a recovery kit is 4 wraps, 380 bytes, per object.
  - Wraps are not signed. A planted or swapped wrap opens to a wrong key, which the object's key commitment rejects,
    and the writer signs the object header. A share of a ring key is signed (§6.3.1), because a planted ring key would
    make its victim *write* to a key someone else holds.
  - A writer wraps to the newest valid receive key of each active device and never to a revoked one. A reader MUST flag
    an object with a key id it cannot attribute to an authorised recipient (`e2ee.md` §5.7 rule 2, for wraps).
  - **What the server sees**: per object, the number of recipients and their key ids, which it can tie to devices
    through the public key logs and receive-key records; so, which device and which audit cert can open what, and since
    when. Not content keys or ring keys. Device counts were public already.
- §6.3.1 Signed shares (K4).
- New §6.3.2 Receive keys and rotation. A device's `xkey` (or its §1.3.2 `keyAgreement` key) is its receive key 0. To
  rotate, the device publishes a **receive-key record** `{v, did, device, n, xkey, nbf, exp, window, prev}` signed by
  its own signing key (`assertionMethod`), outside the key log, so rotating needs no manage-policy signature. A record
  is valid while its device is active and `nbf ≤ now < exp`, if `n` is above every `n` the verifier has seen for that
  device and `prev` is the digest of record `n − 1`. RECOMMENDED: rotate every 30 days, `exp` 180 days.
  - **Forward secrecy on the device.** A device deletes a receive private key once every object wrapped to it is outside
    its `window` (`all`, or a number of days). A phone set to 90 days then holds about four private keys, and a later
    thief cannot open older wraps, even from a copy of the database. A device set to `all` keeps its old keys, so
    rotation protects only what is written after an attacker loses access.
  - `window` also tells the resource server which of the device's wraps to drop. A device whose record lapsed while it
    was offline gets no new wraps and is caught up by history sync on its return (K6).
  - Receive-only devices do not rotate: replacing one is `add_device` and `revoke_device`.
- New §6.6 Encodings: binary `TemporalKey` (version, lineage, revision, the fixed-length ratchet state that `e2ee.md`
  §5.7 counts at 98 bytes, the group as length-prefixed UTF-8), `Wrap` and `RecipientList`. Receive-key records and
  shares are canonical JSON, signed by Kith's conventions (`spec/README.md`). JSON forms of binary values remain for
  display only.
- New §6.7 History. There are no history links under the next lineage's key: each lineage's key is sealed to each
  reader entitled to it (§6.3.1), so a device's window bounds what it can open. A chain would let a phone holding the
  newest lineage walk back through all of them. Giving a new device history is re-wrapping (K6).
- New §6.8 Conformance: `vault.json`.

**Group keys for shared containers: rings with a leaf per device, not MLS yet.** Without a group key, a shared mailbox
of 50 people with three devices each costs 200 wraps per message (19 KB with kits); with one, a single seal to the
epoch inbound key ("Per-device encryption: what changed and what it costs"). The two candidates, each with one leaf per
device:

| | Skip-ratchet ring (Kith `GroupKeyring`) | MLS (RFC 9420) |
|-|-----------------------------------------|----------------|
| Add a device or member | one signed share (about 0.5 KB); nobody else touched | a Commit every member device applies, and a Welcome with the whole ratchet tree: about 0.35 KB per leaf, so 5 MB at 15,000 devices (estimates) |
| Remove a device or member | a new lineage: one share per remaining device, O(n): 75 KB at 150 devices, 7.5 MB at 15,000 | one Commit, O(log n) HPKE: a few KB at either size |
| A device offline for weeks | opens the newest share addressed to it and derives later epochs; no backlog | applies every Commit since it left, in order; a gap means joining again |
| History for a later device | lineage keys sealed to it, per its window | none by design: old epoch secrets are deleted, so stored data needs per-epoch storage keys kept and re-shared beside MLS, which is a ring again |
| "From now on" readers (an audit cert added today) | ratchet forward from an epoch | reads from its join epoch; same |
| Healing after a compromise | new lineage on a schedule plus device receive-key rotation, at O(n) per rotation | each device's Update, at O(log n) |
| Status | in Kith and tested; needs this K3 and K4 | `openmls` 0.9.2, `mls-rs` 0.58.0; post-quantum suites in Last Call (`e2ee.md` §3.1) |

What changed since `e2ee.md` D15 and `collab.md` D4 rejected MLS: the leaves are now devices, not a person's epoch key,
so groups are about three times larger and removals happen per device, where MLS's O(log n) matters; forward secrecy on
the device is now asked for, which MLS Updates give; and the commit-order objection is weaker, since K22's grant log
already orders membership per tenant and `collab.md`'s relay orders document records. What did not change: stored data
needs old keys for years, a new device needs optional history, and an offline device must replay every Commit; MLS
would still need a ring-like storage key per epoch. **Use rings now**, behind a `GroupKeys` trait; revisit MLS for
containers above about 2,000 devices, where even batched re-keys cost megabytes a day, and for documents' live channels.
This is Kith's own §6.3 ("sealed to each active device of each member"), which `share_with` already does unsigned; the
account ring had moved away from it.

**Code.** `crates/kith-core/src/vault.rs` becomes `vault/`:
```rust
pub mod hpke {
    pub struct Suite { pub kem: u16, pub kdf: u16, pub aead: u16 }
    pub const BASE_X25519: Suite = Suite { kem: 0x0020, kdf: 0x0001, aead: 0x0003 };
    /// A private X25519 key Kith may not hold: a WebCrypto key implements `dh` with deriveBits.
    pub trait X25519Secret { fn public(&self) -> [u8; 32]; fn dh(&self, peer: &[u8; 32]) -> Result<[u8; 32]>; }
    pub struct Sealed { pub suite: Suite, pub enc: [u8; 32], pub ct: Vec<u8> }
    impl Sealed { pub fn to_bytes(&self) -> Vec<u8>; pub fn from_bytes(b: &[u8]) -> Result<Self>; }
    pub fn seal(suite: Suite, to: &[u8; 32], info: &[u8], aad: &[u8], pt: &[u8]) -> Result<Sealed>;
    pub fn open(key: &dyn X25519Secret, info: &[u8], aad: &[u8], s: &Sealed) -> Result<Vec<u8>>;
}
pub trait Signer { fn signer_id(&self) -> String; fn sign(&self, msg: &[u8]) -> Result<Sig>; } // LocalSigner; WebCrypto keys
pub mod wrap {
    pub struct KeyId(pub [u8; 8]);                                    // SHA-256(public key)[0..8]
    pub struct Wrap { pub suite: hpke::Suite, pub key_id: KeyId, pub enc: [u8; 32], pub ct: [u8; 48] } // 95 bytes
    impl Wrap { pub fn to_bytes(&self) -> Vec<u8>; pub fn from_bytes(b: &[u8]) -> Result<Self>; }
    pub fn wrap(cek: &[u8; 32], to: &[[u8; 32]], purpose: &str, ctx: &[u8]) -> Result<Vec<Wrap>>;    // one seal each
    pub fn unwrap(ws: &[Wrap], me: &dyn hpke::X25519Secret, purpose: &str, ctx: &[u8]) -> Result<[u8; 32]>; // by key id
    pub fn pack(ws: &[Wrap]) -> Vec<u8>;
    pub fn unpack(b: &[u8]) -> Result<Vec<Wrap>>;
}
pub mod rkey {
    pub enum Window { All, Days(u32) }
    pub struct ReceiveKey { pub did: String, pub device: String, pub n: u32, pub xkey: String, pub nbf: i64, pub exp: i64,
                            pub window: Window, pub prev: Option<String>, pub sig: Sig }
    impl ReceiveKey {
        pub fn sign(self, by: &dyn Signer) -> Result<Self>;
        pub fn verify(&self, owner: &KeyState, now: i64) -> Result<()>;
    }
    pub struct Recipient { pub did: String, pub device: String, pub key: [u8; 32], pub key_id: wrap::KeyId, pub receive_only: bool }
    /// The newest valid receive key of each active device, and each receive-only device. Refuses a rollback against `seen`.
    pub fn recipients(owner: &KeyState, records: &[ReceiveKey], seen: &mut HighWater, now: i64) -> Result<Vec<Recipient>>;
}
impl TemporalKey {
    pub fn to_bytes(&self) -> Vec<u8>;
    pub fn from_bytes(b: &[u8]) -> Result<Self>;
    pub fn derive(&self, revision: u64, info: &[u8]) -> Option<[u8; 32]>; // HKDF-SHA256 over K(lineage, revision)
}
impl GroupKeyring { pub fn lineage_start(&self) -> TemporalKey; }      // revision 0 of this lineage
impl hpke::X25519Secret for ExchangeKey { … }
```
- Kith writes DHKEM and the key schedule itself (about 150 lines) over `X25519Secret`, so non-extractable browser keys
  work: the engine worker does X25519 through WebCrypto and HKDF and the AEAD in WASM (`e2ee.md` §10.3). The `hpke`
  crate is a dev-dependency used as an oracle only.
- The "HPKE-shaped" `seal`, `open` and `SealedBox` are removed. This breaks the format (CHANGELOG; owner question 2).
- `derive` also lets OpenWorkplace derive a container epoch's inbound key pair rather than wrap a random one (`e2ee.md`
  §4.3 level 3); which of the two OpenWorkplace uses is for its format review.
- `Signer` lives here, not in K4, because receive-key records are signed.
- Vendor `skip_ratchet` 0.3.0 into `vault/ratchet.rs`, keeping its licence notice in `NOTICE` (check it is
  Apache-2.0 compatible). The vectors pin its output, so the copy cannot drift.

**Vectors.** New `spec/test-vectors/vault.json`:
- ratchet states and `K(l, e)` for fixed seeds at revisions 0, 1, 65,535, 65,536 and the 2^26 limit; `derive` outputs;
- HPKE known answers for the suite (the base-mode cases of RFC 9180 Appendix A.2 plus Kith's `info` strings, with a
  fixed ephemeral key); wraps and packed recipient lists with their bytes;
- receive-key records: a valid chain of three; `recipients` for a key log with three devices (one revoked, one rotated)
  and a recovery kit, with the expected list;
- `must_fail`: a revision past the gap; wrong group, lineage or revision in the AAD; an unknown suite id; a truncated
  `enc`; a re-targeted recipient; a wrap whose key id matches no key held; a wrap moved to another object (context); a
  receive-key record with a lower `n` after a higher one, the same `n` with another key, expired, signed by a revoked
  device or by another identity's device, or for a receive-only device.

Written by `KITH_WRITE_VECTORS=1 cargo test -p kith-core --test vault_vectors`; run natively and on wasm32 (K2).
OpenWorkplace's Python reference runs the same file (`e2ee.md` E0 gate).

**Test first.** The RFC 9180 known answers fail against today's seal (its HKDF labels differ), then pass. The
receive-key rollback case fails to compile (no such type), then passes.

**Docs.** Roadmap: drop "The vault uses an HPKE-shaped construction" and "vault" from "no shared vectors yet";
README crates table; the model picture in `spec/README.md`; `CLAUDE.md` vector table.

**In-progress work.** No. **Size** medium–large (the recipient list and receive keys add about a week). **Depends on**
K2.

**Meanwhile.** OpenWorkplace stores no sealed account data. It can write `docs/FORMAT.md` and `openworkplace-seal`
against this spec text and the RFC 9180 vectors.

### K4. Signed key shares to device keys

**Status at `085ba01`.** Done on `openworkplace-phase1` (`ec333b3` code and vectors, `085ba01` spec §6.3.1, §6.3.4,
§6.6.6, §6.7.1). `vault::share`: a share carries an object's content key or a container's temporal key from an epoch,
to one recipient device (its key id inside the signature), signed by the granting device (canonical JSON, Kith's
signing-message convention), naming `grant`, `purpose` (`join`, `lineage`, `history`) and the history `scope`, then
sealed with the key over HPKE (about 0.8 KB). `open_share` refuses: unsigned, re-targeted, a revoked signer, a device
without `session`, a kit sharing outside its identity, another identity that is not a steward or names no grant, a key
other than the signed one or for another group or lineage, `iat` in the future, a scope wider than the signer's own,
a key outside either device's access scope, and replays (`ShareLedger`: seen ids, an older lineage offered as
current). `HistoryGrant` as planned. Added for the owner's "per-device access scope" and "signing in on someone else's
computer": `DeviceScope {did, device, n, access: "all" | [containers], iat, exp?, by?}`, set by the manage policy, or
for a temporary device by an approving `session` device within its own access and with an expiry. The unsigned
`share_with`/`share_to`/`open_share` are gone. Vectors: 8 valid shares, 26 must-fail; 3 device scopes, 8 must-fail;
2 history grants, 8 must-fail. Left (planned below): storing and serving scopes, temporary devices and history grants
at the hub (K6), device-aware grant checks (K22), DPoP (K26).

**Device scopes and server-side authorization.** The key half alone does not stop a resource server serving
ciphertext or accepting writes from a device outside its scope. Sessions are already tied to a device, even an
ephemeral one (owner: "a session should be tied to a device even if its ephemeral"): the session grant names it in
`dev` (spec §3.2) and access tokens carry `dev` (§3.5). Spec §6.3.4 now says a resource server checking a grant on a
container MUST compare the token's `dev` with the device's scope and refuse a token without `dev` for a scoped node.
That needs: K22's evaluator taking `dev` and the device's verified scope (from K24's cache); K7's claims mapping
keeping `dev`; and K26, so a stolen access token cannot be replayed from another device.

**Why.** R14, R5, R9. `SealedBox` has no sender authentication, so the server or a stranger can plant a key share. That
is the class of Nextcloud's CVE-2023-28999 (`e2ee.md` §4.2 gap 5, §5.7, §16 K3; roadmap "Smaller protocol points").
R9 says Kith owns sharing (`e2ee.md` D19). With per-device encryption a container's ring key goes to every device of
every reader, and again at every lineage and history sync, so there are many more shares, each a chance to plant a key.

**Spec.** New §6.3.1 Signed shares.
- A share delivers a ring key to **one recipient key**: a device's current receive key (K3 §6.3.2) or a receive-only
  device. Never to a person-level key: the per-person epoch inbound key of `e2ee.md` D5 went with the account ring.
- The statement is `{group, lineage, from_epoch, to: {did, device, key_id}, by, purpose, grant?, iat}`, with `purpose`
  `join` (a new reader, or a reader's new device, from now on), `lineage` (a new lineage for the remaining readers) or
  `history` (an older lineage, to a device added with history, K6). With the temporal key it is signed (§1.3) by an
  active device of `by`, then sealed with HPKE to `to` (sign then encrypt). The recipient is named inside the
  signature, so a share cannot be re-targeted.
- The recipient verifies the signature against `by`'s key log (§1.6), refuses a device that is revoked in the state it
  holds, and refuses a share whose `key_id` is not one of its own receive keys.
- Signers: a device with the `session` cap; or a receive-only device of the same identity, signing only to that
  identity's devices (the recovery kit rebuilding a new device, K9).
- A share is about 0.5 KB (estimate). `share_with` returns one per recipient of a member: each active device's current
  receive key and each receive-only device. This is the per-device sealing Kith's §6.3 already describes, now signed.
- **History grants.** When a device is added with history (K6), the approving device (or the kit) signs a statement
  `{did, device, scope, since?, by, iat}`, `scope` being `none`, `recent` or `all`. The resource server stores it with
  the re-wraps; the new device checks that what it receives matches; audits show who gave which device which history.

**Code.**
```rust
pub struct ShareTo { pub did: String, pub device: String, pub key_id: wrap::KeyId }
pub enum SharePurpose { Join, Lineage, History }
pub struct ShareStatement { pub group: String, pub lineage: u32, pub from_epoch: u64, pub to: ShareTo, pub by: String,
                            pub purpose: SharePurpose, pub grant: Option<String>, pub iat: i64 }
pub fn seal_share(key: &TemporalKey, st: &ShareStatement, by: &dyn Signer, to: &[u8; 32]) -> Result<Vec<u8>>;
pub fn open_share(bytes: &[u8], me: &dyn hpke::X25519Secret, sharer: &KeyState) -> Result<(ShareStatement, TemporalKey)>;
impl GroupKeyring {
    /// One signed share per recipient (from `rkey::recipients`) of one member.
    pub fn share_with(&self, member: &[rkey::Recipient], from_epoch: u64, purpose: SharePurpose, by: &dyn Signer, now: i64) -> Result<Vec<Vec<u8>>>;
}
pub enum Scope { None, Recent, All }
pub struct HistoryGrant { pub did: String, pub device: String, pub scope: Scope, pub since: Option<i64>, pub by: String, pub iat: i64, pub sig: Sig }
impl HistoryGrant { pub fn sign(self, by: &dyn Signer) -> Result<Self>; pub fn verify(&self, owner: &KeyState) -> Result<()>; }
```
The signature input is the canonical JSON of the statement with the digest of the key bytes, by Kith's conventions
(`spec/README.md`). `Signer` is K3's. The unsigned `share_with` goes (CHANGELOG). OpenWorkplace's `KeyShare` record
(`e2ee.md` §5.7) carries these bytes as an opaque field (D5).

**Vectors.** A `shares` section in `vault.json`: valid shares to a device and to a recovery kit, and a history grant;
`must_fail` for unsigned, a key id that is not the recipient's, signer not a device of `by`, revoked device, tampered
ciphertext, a statement for another group or lineage, and a kit signing a share to another identity's device.

**Docs.** Roadmap: drop "the vault's `SealedBox` has no sender authentication"; spec §6.3; CHANGELOG.

**In-progress work.** No. **Size** medium. **Depends on** K3.

**Grants.** `ShareStatement` gains an optional `grant`: the version (operation id) of the object grant the share
delivers keys for. Shares are not in the grant log: they change with every device and lineage, so the resource server
stores them (`kith-grants.md` §11.11).

**Meanwhile.** Nothing for stored data. If the owner wants Kith to supply only primitives (question 3), OpenWorkplace
signs its own §5.7 records with device keys and K4 shrinks to fixing `share_with`.

### K5. Passkey RP ID at the registrable domain; no PRF

**Status at `831d30a`.** Done on `openworkplace-phase1` (309 Rust tests, 247 JS, 238 Python). `Hub::open` refuses an
`rp_id` that is not the issuer's host or a parent of it on a label boundary (or is a top-level name, or a parent of an IP
address) and an origin outside the `rp_id`, naming both. Passkeys keep the RP id they were made with: login and join
approvals check each passkey against the RP id its device records (a device that recorded none tries the current one
and each `--earlier-rp-id`), and the login, account, phone and join pages ask the browser for passkeys of each RP id in
turn, the one that last worked in that browser first. Assertions are still accepted only from `--origin`s, so a page on
another host of the domain is refused unless listed. Spec §2.4 forbids `prf` and `hmac-secret`; §7.9 has the RP id
rules. `kith hub serve` adds `http://localhost` to the default origins only when the RP id is `localhost` (it would
otherwise refuse every production hub). Tests in `tests/signup.rs`: sign-up and sign-in at `id.example.test` with
`rp_id = example.test`, an `app.example.test` assertion refused until listed, bad RP ids and origins refused, an old
passkey still signing in after the RP id moves up, no page mentioning PRF. **For the live hub** (not done here): restart it
with `--rp-id cartercole.net --earlier-rp-id accounts.cartercole.net` and the origins it serves today; check first that
its existing passkey devices record `accounts.cartercole.net` (any that record none are covered by `--earlier-rp-id`).
List `https://mail.cartercole.net` or `https://apps.cartercole.net` with `--origin` only when K6 or K14 needs it.

**Why.** R15, the hosted-first decision, and the owner's unlock decision: passkeys only sign in and approve adding a
device, and nothing is unlocked with PRF, since sealed data is opened by per-device keys (`requirements.md`, "How
sealed data is unlocked"; K3, K6). OpenWorkplace's own origin still runs WebAuthn ceremonies with the passkeys the hub
registered, to approve a new device (K6) and to sign in (K14). An RP ID never changes after the first passkey. Tested:
a passkey made at `id.example.test` with RP ID `example.test` asserts at `app.example.test` in Chrome and Safari, and
opaque origins are refused (`gap-2` §0.1 question 5, P2, P3; `critique.md` C11, F5; `offline.md` D7). The same test
showed equal PRF output on both origins, which OpenWorkplace no longer uses.

**In Kith.** Configuration already allows it (`HubConfig.rp_id` and `origins` are public; `--rp-id`, `--origin`).
This change documents and checks it.
- Spec §7.9 "RP id": run the hub at `id.<domain>` with `--rp-id <domain>` so apps on `<domain>` and its subdomains
  can use the same passkeys. List an app origin with `--origin` only when the hub should accept its assertions (K6,
  K14). Every host under the RP id can ask for assertions, so every one must serve only code the operator trusts
  (`gap-2` P3, P4).
- Spec §2.4: a hub's pages MUST NOT request the `prf` or `hmac-secret` extension, and no Kith key is derived from a
  passkey. Data keys belong to devices (§6.3).
- `Hub::open` (`crates/kith-hub/src/lib.rs`) refuses an `rp_id` that is neither the issuer's host nor a parent domain
  of it on a label boundary, and an origin whose host is outside the `rp_id`, naming both in the error.

**Tests first** (`crates/kith-hub/tests/signup.rs`): a hub at `https://id.example.test` with `rp_id = example.test`
signs up and signs in a software passkey; an assertion whose origin is `https://app.example.test` is accepted only
when that origin is listed; `rp_id = other.test` fails `Hub::open`.

**Docs.** Roadmap "What works" (OpenID Connect); README usage block (`kith hub serve --issuer https://id.example.com
--rp-id example.com`).

**In-progress work.** No. The phone sign-in (§7.15) runs on the hub's origin and is not affected.

**Size** small. **Depends on** K1.

**Tenant hubs.** Each tenant hub sets `rp_id` to the tenant's registrable domain, so OpenWorkplace on the tenant's own
domain can use the same passkeys to approve devices and sign in. The root hub's existing passkeys are bound to
`accounts.cartercole.net`; new ones are bound to `cartercole.net` (owner decision) so OpenWorkplace's hosted origin
(`mail.` or `apps.cartercole.net`) can use them (`kith-grants.md` §11.16).

**Meanwhile.** Set it by hand; the one hard rule is to set `rp_id` before the first real passkey. Until K6, a new
device is approved on the hub's page.

### K6. Add, remove and rotate a device from an app's origin, with optional history sync

**Status at `ce3a519`.** Partly done, as before: software joins with an `xkey` (v0.3.0) and the CORS layer of §7.1.1,
which matches exact paths only. `POST /v1/join` still takes no `did`, there is no revoke request, no receive-key routes,
and the account page cannot remove a device.

**Why.** R14, R15, R16 and the per-device decision. Each browser profile, and on iOS each installed web app, is its own
storage container and so its own Kith device, holding a non-extractable Ed25519 key and an X25519 receive key that
content keys and ring keys are wrapped to (K3; `e2ee.md` §10.4; `gap-2` §0.1 question 1, P1; `offline.md` D7). Browser
passkey devices get `xkey: None` (`hub/signup.rs:225`, `hub/join.rs:362`). Adding a device is now also where it gets its
history; owner, verbatim: "allow the device adding procedure to sync the old history optionally" (none, recent or all;
`requirements.md`). A lost browser must be revocable, and the account page cannot remove a device (roadmap "Browser
accounts"; `e2ee.md` §16 K4; `kith.md` R10). A rotated receive key (K3) needs somewhere to be published.

**Today.** `POST /v1/join {device: {key, xkey, name, kind: "software", aal: 1}}` exists, but a hub session must claim
the request on the hub's origin, approval happens on the hub's page, `/v1/*` answers no CORS, there is no request for
`revoke_device`, and nowhere to publish a receive-key record.

**Spec §7.13.**
- `POST /v1/join` takes an optional `did`. With it the hub builds the event at once (`waiting_for_approval`) and no
  claim is needed: the manage signers' approvals are what authorize. Optional `caps`, a subset of `["session",
  "alias"]`, or `[]` for a receive-only device (K3, K9).
- The new device's proof of possession also covers `history: {scope: "none" | "recent" | "all", since?}` and its
  `window`, so the approver sees exactly what was asked and a server cannot widen it; `GET /v1/join/{id}` returns them.
  Both devices show a short code derived from the new device's keys, and the approver confirms that they match before
  approving, since its history will be wrapped to that key.
- New §7.13.1 Removing a device: `POST /v1/join/revoke {did, device_id, reason?}` opens a request for `revoke_device`,
  approved by the manage policy or signed by the device itself (the key-log rule, `core/kel.rs:417-421`), through the
  same `GET /v1/join/{id}`, `approve` and `pop` routes. Once it is in the key log, the resource server stops wrapping to
  the device, deletes its wraps and shares, and marks every container the person reads for a new lineage.
- New §7.13.2 History sync (normative steps; clients do them, not the hub). Once `add_device` is in the key log:
  1. the approving device signs a history grant (K4) for the scope asked, or a narrower one;
  2. it re-wraps to the new device's receive key the content keys of the chosen personal objects (from `since`, or all;
     one HPKE open and one seal each), and seals the chosen older lineages of each container it reads (`history`
     shares);
  3. every container's current epoch is sealed to the new device whatever the scope (`join` shares, by this device or
     by any steward of the container), so the new device reads what is written from now on;
  4. the resource server stores only the new wraps and shares, and the grant.
  When no device is left, the recovery kit does steps 1 to 3 (K9). Cost: "all" for 100,000 messages is about 30 s in a
  browser worker and 9.5 MB of wraps (estimate; "Per-device encryption: what changed and what it costs").
- New §7.13.3 Receive keys: `PUT /v1/kel/{did}/rkeys` stores a receive-key record (K3 §6.3.2) after checking its
  signature, its device and its `n`; `GET /v1/kel/{did}/rkeys` returns the newest record of each active device, to any
  origin, as the key log is; K24's event stream carries new records. Records live in the hub's store (K12's trait) and
  in any mirror, since they are signed.
- §7.1.1: these routes answer CORS for the origins of registered redirect URIs, without credentials; `GET
  /v1/kel/{did}` and `GET /v1/kel/{did}/rkeys` answer any origin, as JWKS does (a key log is public).
- Security note: an origin in `cfg.origins` can obtain passkey assertions, so listing it trusts it to approve
  key-log changes, and with them which device receives history.

- New §7.13.4 **Temporary devices** (owner: "like i might log in from a random computer"; `requirements.md`,
  "Signing in on someone else's computer"). The browser makes a throwaway Ed25519 and X25519 key in memory only and
  starts a phone sign-in (§7.15) asking for a temporary device with an access scope and an expiry (at most, say, 12
  hours). The phone shows the computer's address, the scope and the expiry, and on approval signs a `DeviceScope`
  with `by` and `exp` (K4, §6.3.4), within its own access. Hub record: a temporary device is not a key-log event
  (it would grow every log by one entry per sign-in, and a key log is public); the hub stores `{did, device, key,
  xkey, scope, exp, approved_by}` signed by the phone, serves it beside the receive keys (`GET /v1/kel/{did}/temp`),
  and resource servers treat it as an active device of `did` until `exp` or revocation. The session grant's `dev`
  names it. The phone then seals only the scoped containers' current temporal keys to it (`join` shares), and no
  history unless asked. Revocation: sign-out, closing the tab (best effort, `pagehide` beacon) or `exp`; sign-out
  posts `POST /v1/kel/{did}/temp/{id}/revoke` signed by the temporary key or any `session` device, the hub stops
  serving the record and the resource server deletes its shares. Because its keys never leave memory, the lineages
  it held need no new lineage on expiry unless the computer is suspected; a revocation for cause does start one.
  Open question: whether kith-core's `KeyState` gains an overlay of temporary devices or callers pass them
  separately (the share checks already take the scope separately).

**Code.** `crates/kith-hub/src/join.rs` (request kinds add and revoke; `did` on start; `history` and `window` in the
proof of possession); a `temp.rs` for temporary devices and `DeviceScope` records (stored, served, revoked); a new `rkeys.rs`; `cors.rs` (path prefixes, not only exact paths); the route table in `lib.rs`
and its crate doc table. The account page (`/whoami`) gets a "Remove" button per device on the same request, which
closes the roadmap gap.

**Tests first** (`crates/kith-hub/tests/join.rs`): a software device with an `xkey` joins with `did` given and one
soft-passkey approval whose origin is a listed app origin; the same is refused for an unlisted origin; a join whose
`history` was changed after the proof of possession was signed is refused; a revoke request removes a device and the
next sign-in with it fails; a receive-key record is stored and served, one with a lower `n` is refused, and a revoked
device's records are no longer served; a CORS preflight from a redirect-URI origin gets 204, from any other 403.

**Docs.** Roadmap "Browser accounts" and "Joining devices"; README usage; spec §7.16 list.

**In-progress work.** Partly: its `cors.rs` is the mechanism to extend. Software joins with an `xkey` are in v0.3.0.

**Size** medium. **Depends on** K1, K5.

**Meanwhile** (works on v0.3.0, costs a page hop). OpenWorkplace's server opens the join for the browser's WebCrypto key
and `xkey`, sends the user to the hub's `/join/{id}` page to claim and approve with the passkey, then posts the proof of
possession signed by the new key. OpenWorkplace asks for the history scope on both devices, has the new device sign it,
runs the history sync itself, and stores receive-key records (they are signed, so any store will do). For a lost device,
OpenWorkplace refuses tokens whose `dev` names it, deletes its wraps and starts new lineages.

### K7. Resource-server conveniences in `kith-core`

**Status at `644e36b`.** Done on `openworkplace-phase1` (309 Rust tests, 247 JS, 238 Python). `Engine::new` names each
policy by its `@id` (positional when absent; a duplicate id or a template is refused) in Rust, JS and Python, and
reasons come sorted. `impl From<&AccessClaims> for Principal` maps `sub`, `attrs` plus `aal` and `amr`, `groups`,
`roles`, `assumed`, `act.sub` and `cap`, as JS `principalFromClaims` and Python `claims.principal()` do; `step_up` works
from it unchanged. `Engine::authorize_many(&p, &[(action, &resource)], &ctx)` builds the principal and context once on
group and role entities prebuilt at construction; each result equals a single call, except that a row whose request
cannot be built is a denial with its error instead of failing the batch. JS `authorizeMany` and Python `authorize_many`
match. Measured (release, 21 sets, 1,000 rows): 31 µs a single call, 12 µs a row batched. `authz.json` gains `reasons`
on every top-level decision and a `batch` suite (claims as principals, a positional `policy2`, a capability refusal, an
`entities:conflict` row), run by all three. Spec §4.1 (ids) and new §4.2.3 (claims mapping and batches, normative); CI
job `cedar-latest` runs `kith-core`'s tests after `cargo update --recursive cedar-policy`. Not done: `dev` is not
mapped into the principal (device scope is checked beside the decision, spec §4.6 list).

**Why.** R5, R9, R10, R19. OpenWorkplace evaluates grants (K22) once per container and confirms pages of rows.
`Engine::new` ignores `@id`, so audit reasons are `policy0`, `policy1`; there is no Rust `principalFromClaims`; every
call rebuilds every group and role entity (about 1.6 µs each); there is no batch call (`kith.md` §2.3, §3.4, decision
7, R3, R4; `api.md` §2.5, §2.6).

**In Kith.**
```rust
impl From<&AccessClaims> for Principal { … }   // sub; attrs plus aal and amr (§4.2); groups; roles; act.sub → actor; cap → caps
impl Engine {
    pub fn authorize_many(&self, p: &Principal, checks: &[(&str, &Resource)], ctx: &Value) -> Result<Vec<AuthzDecision>>;
}
```
`Engine::new` keeps each policy's `@id` as its id (positional when absent); set entities are built once, at
construction. Spec §4.2 states the claims-to-principal mapping normatively. `authz.json` gains cases whose expected
`reasons` are `@id` names and a batch case equal to N single calls; JS and Python report `@id` reasons too. A CI job
runs the vectors against the newest `cedar-policy` 4.x, since dependents resolve their own (`critique.md` F13).

**Grants.** K22's evaluator is built on `authorize_many` and the claims mapping, so K7 moves into phase 1.

**In-progress work.** No. **Size** small–medium. **Depends on** K2 (feature `authz`).

**Meanwhile.** `Engine::with_policy_set` for named reasons, OpenWorkplace's own claims mapping (`kith.md` §2.3), one
decision per container.

### K8. Limits and invitation tickets for a public hub

**Status at `ce3a519`.** Partly done: per-visitor limits (IPv6 by /64, the CloudFront viewer address) and limits on
login, registration, join, TOTP and email sign-in links. `PUT /v1/kel`, `PUT /v1/blocks` and `GET /v1/hub` still have
none, and there are no tickets.

**Why.** The hosted-first decision; R12. `PUT /v1/kel`, `PUT /v1/blocks` and `GET /v1/hub` have no limits and
re-verify whole logs for anyone; sign-up is open to all or off (`kith.md` §2.6, §5.3, §9.1 items 4 and 9, R9; roadmap
"Hub exposure"; `cloud.md` abuse table).

**In Kith.** Per-address limits and body-size caps on those routes, and bounded in-memory maps (spec §7.9). Sign-up
by ticket: `HubConfig.signup` becomes `Open | Tickets | Off`; `POST /v1/admin/signup-tickets {ttl, note}` returns a
single-use ticket, stored hashed; `/signup?ticket=…` (spec §7.11, §7.10 table). Tests in `tests/signup.rs` and a new
`tests/limits.rs`. Docs: roadmap "Hub exposure", "Browser accounts"; README (`--signup tickets`).

**In-progress work.** Partly: IPv6 counted by /64 and CloudFront's viewer address make per-visitor limits work.

**Size** medium. **Depends on** K1.

**Meanwhile.** A rate-limit and body-size layer in front of the hub; OpenWorkplace gates accounts, not identities
(`kith.md` §2.6).

### K9. Browser recovery, the recovery kit as a device, and device removal on the account page

**Status at `ce3a519`.** Untouched. Email sign-in links (§7.8.5) give a second way in at AAL1, but not a way to change
the manage policy, so they are no recovery.

**Why.** The owner's recovery decision; R14. A browser identity's only manage key is one passkey and "there is no
recovery from a browser" (roadmap; spec §7.11 "Limits"; `kith.md` §9.1 item 9, R10). For a sealed account, Kith's
recovery key gets the identity back and OpenWorkplace's recovery kit gets the data back (`e2ee.md` §4.7); both are
needed. With per-device encryption the kit is a recipient like a device: it receives a wrap of every personal object and
a share of every container lineage the person reads, so it can rebuild a new device when none is left
(`requirements.md`: "the recovery kit can do it when no device is left").

**In Kith.**
- **The kit is a receive-only device** of the identity (`kind: software`, `aal: 1`, `caps: []`; K3), so every writer
  can verify its key from the public key log and only the manage policy can add or remove it. Its X25519 key and
  signing key are derived from the kit's generated 256-bit secret (24 words or a file; `e2ee.md` §4.7) with separate
  HKDF labels, the signing key with an enrolment counter so it can be enrolled again. It cannot sign in. It signs only
  its proof of possession and, during recovery, history grants and shares to its own identity's devices (K4).
- **The kit's secret never reaches a hub page.** OpenWorkplace's engine worker makes it, shows it once and enrols the
  device through K6 from OpenWorkplace's origin; a hub that saw the secret could read the account.
- **Recovering.** A `/recover` page: load the recovery key file or words (the §7.11 derivation), make a new passkey,
  sign the `rotate` with the recovery key in the browser, `PUT /v1/kel`. A `rotate` that revokes every device revokes
  the kit too; the recovering app then enrols it again with the same X25519 key (so its key id and wraps still match)
  and runs history sync from it (K6 §7.13.2). The resource server keeps a revoked receive-only device's wraps for a
  grace period (RECOMMENDED 30 days) for this reason, then deletes them.
- After sign-up, offer a second device (§7.13 invite, with the history choice).
- The account page's "Remove" button (K6) is the device removal; a resource server following the key log deletes the
  device's wraps (K24).

Spec new §7.17 Recovering in a browser; §7.16 list. Tests in `tests/signup.rs` with software keys (a receive-only
device with `caps: []` cannot sign in; a `rotate` that revokes everything, then the kit enrolled again with the same
`xkey`), and `scripts/signup-demo.sh` in headless Chrome. Docs: roadmap "Browser accounts"; README.

**In-progress work.** No. **Size** medium. **Depends on** K6 (shares its request code).

**Meanwhile.** OpenWorkplace binds accounts to DIDs by row, so an operator or tenant admin can rebind a mailbox to a new
identity, and the recovery kit opens the data (`kith.md` §8.2; `e2ee.md` §4.7). OpenWorkplace enrols the kit as K6's
"Meanwhile" enrols a browser: the hub's join page approves it and sees only its public keys.

### K10. A Kith hub container image

**Status at `ce3a519`.** Untouched (`packaging/` has archives, Homebrew and .deb packages, no image).

**Why.** R11, R12; `cloud.md` I8 ("before the first production release"); `conventions.md` D17; `critique.md` C1.

**In Kith.** `packaging/docker/Dockerfile` (glibc build, `distroless/cc-debian13:nonroot`, `critique.md` C2), a `/data`
volume, `KITH_*` variables for every `kith hub serve` flag, and a release job pushing `ghcr.io/cartercole/kith:X.Y.Z`
for amd64 and arm64, referenced by digest. Spec §7.9; README "Running with Docker".

**In-progress work.** No. **Size** small–medium. **Depends on** K1.

**Meanwhile.** OpenWorkplace's `embedded-hub` feature serves the hub on `id.<domain>` by host routing; deployments are
labelled preview (`critique.md` C1).

### K11. `kith-graphql` for Rust, and GraphQL vectors

**Status at `ce3a519`.** Untouched.

**Why.** R19, R9. A Rust middleware (an async-graphql `Extension` for root fields, guards for `@auth` fields, row
helpers, a start-up schema check, deny on Cedar errors) exists as OpenWorkplace's experiment and passes Kith's seven JS
GraphQL tests; no shared vector pins GraphQL behaviour (`api.md` A5, A6, §2.2–2.4, §2.7).

**In Kith.** `crates/kith-graphql` (async-graphql 7.2.1); `spec/test-vectors/graphql.json` from the seven JS cases plus
interfaces and unions, subscriptions, and errors as deny; JS and Python fixed to fail closed on evaluation errors
(`packages/js/src/graphql.ts:120-123`), to row-check interfaces and unions, and to wrap `subscribe`. Spec §4.5 (the Rust
row; "errors deny" normative); `CLAUDE.md` vector table; README crates table.

**In-progress work.** No. **Size** medium. **Depends on** K7. **Disputed** (D8).

**Meanwhile.** Not needed until OpenWorkplace builds its GraphQL surface.

### K12. Hub state in Postgres

**Status at `346092a`** (worktree `kith-openworkplace`, branch `openworkplace-phase1`). **Phase 1 done**
(commit `346092a`). `kith_hub::store`: the queries written once over a `Db` trait (`Conn`: `exec`, `rows`, `batch`;
each call one transaction), with `SqliteDb` (default, `hub.sqlite`) and `PgDb` (feature `postgres`, on by default,
`postgres` 0.19, MIT/Apache-2.0; `FOR UPDATE` on read-modify-write rows; a scoped thread per transaction from async
code). Versioned migrations in `meta.schema` (1: the hub's state, 2: `grant_entries`), under an advisory lock on
Postgres; a newer schema is refused. `SqlGrantStore`: grant logs in the database, keyed `(org, seq)`, old
`grants/*.json` imported once. Switch: `HubConfig::database_url`, `kith hub serve --database-url` /
`KITH_DATABASE_URL` (`postgres://…` or `sqlite:<path>`). Tests: Postgres ones `#[ignore]`d without `KITH_TEST_POSTGRES`;
`KITH_TEST_HUB_POSTGRES` runs every hub (and CLI) test on Postgres, a new database per hub: 336 passed against
Postgres 17. Spec §7.9. **Left (phase 2):** key logs, hub keys, blocks and revocation chains are still files, and
challenges, enrollments, sign-ups, joins, handoffs, grant replicas and heartbeats are in memory, so a hub is still one
instance; no TLS to Postgres, no pool, no bounded KEL cache, locks still `unwrap()` outside the store; CI does not
run the Postgres suite.

**Why.** R20, R21, R12, and the hosted-first decision, which prioritises serverless modes. One SQLite connection
behind a mutex, every key log in memory and re-verified at start, and in-memory challenges, sign-ups and joins mean
one hub instance, no failover and no Lambda (`kith.md` §5.1, §9.1 item 3, R11; `hosting.md` K1; `cloud.md` K1;
`critique.md` C1, X4).

**In Kith.** `trait HubStore` over everything `Store` holds plus key logs, handles and in-flight flows; `SqliteStore`
and a `PgStore` behind a `postgres` feature (sqlx, as OpenWorkplace uses); key logs through a bounded cache; hub keys
from files or the environment; fallible locks instead of `.unwrap()`. Spec §7.9. The hub's tests run against both stores
in CI.

**In-progress work.** No; its phone handoffs add one more in-memory map to move.

**Grants.** Grant logs live in the hub's store (K22) at hosted scale, and a tenant's hub is on that tenant's critical
path. Phase 1: the `HubStore` trait with the grant and charter tables (`GrantStore`, `kith-grants.md` §11.15), on SQLite
and Postgres. Phase 2, before public launch: the rest of the hub's state, so a hosted hub runs as more than one
instance.

**Size** large. **Depends on** K1 for the phase 1 part, and K8 for the rest. **Timing** settled by grants (D9).

**Meanwhile.** One hub per deployment, on the box or the edge instance (`hosting.md` §8.6), in every backup.

### K13. Runtime client administration

**Status at `ce3a519`.** Partly done: the admin API needs AAL2. §7.2.1 is still a draft; `POST /v1/admin/clients` does
not exist.

**Why.** Hosted-first decision. Clients are fixed at `Hub::open` (`Store::put_client` is `pub(crate)`), a registered
client cannot choose its audience, and per-tenant webmail origins each need a redirect URI (`kith.md` §5.1, §4.4 h;
`critique.md` C11).

**In Kith.** The §7.2.1 draft made real: `POST /v1/admin/clients` under a chosen id; `PATCH` for redirect URIs,
audience (from a configured list) and `min_aal`; the request queue. Spec §7.2.1 from draft to normative, §7.10 table;
tests in `tests/oidc.rs`.

**In-progress work.** Partly: the admin API now needs AAL2. **Size** medium. **Depends on** K1.

**Tenant hubs.** OpenWorkplace is an OIDC client of every tenant hub, with redirect URIs on the tenant's own domains; a
tenant hub registers it when chartered.

**Meanwhile.** One OpenWorkplace client with one callback origin; OpenWorkplace hands the session on to tenant
subdomains itself.

### K14. Sign-in ceremony on the app's origin

**Status at `ce3a519`.** Untouched.

**Why.** R15, R14. A standalone iOS web app that navigates to `id.<domain>` may open an in-app browser and not come
back (`offline.md` risk 8; `gap-2` risk 5). There is no PRF to collect in the same gesture any more: data keys are per
device (K3, K5).

**In Kith.** A username-less `POST /v1/auth/challenge` (no `did`); a token-endpoint grant for confidential clients,
`urn:kith:params:oauth:grant-type:webauthn` with `{challenge_id, did or handle, webauthn}`, returning ID, access and
refresh tokens as the code grant does; origin patterns (`https://*.<rp_id>`) for tenant subdomains. Spec §2.3, §7.5;
tests in `tests/oidc.rs`.

**In-progress work.** No. **Size** medium. **Depends on** K5, K13.

**Meanwhile.** Sign in at the hub and come back by redirect.

### K15. Resource parents, entity references, schemas, partial evaluation

**Status at `ce3a519`.** Partly done. `Resource.parents` and `related` entities, and `__entity` references among typed
values, are in (§4.2.1, §4.2.2, `authz.json` in Rust, JS and Python), so **the phase 1 part is done**: K22's evaluator
only has to fill `parents` with the node chain. Schemas (§9) and partial evaluation remain for phase 4.

**Why.** R5 (folders), R9. `Engine::authorize` gives resources no parents, so `resource in Folder::"x"` is never
true; entity-reference values are unspecified; §9 schemas are a draft; there is no partial evaluation (`kith.md` §3.3,
§3.5, decisions 5 and 6, R2, R5, R13; spec §9.10; roadmap milestone 5).

**In Kith.** `Resource.parents: Vec<(String, String)>` plus extra entities in `Engine::authorize`; `__entity` values in
§4.2 and `cedar-values.json`; `authz.json` cases in Rust, JS and Python; §9.10 updated. Then §9 schemas with `kith
bundle check` validation, and residual policies through Cedar's `tpe` for SQL pushdown.

**Grants.** The parents part moves into phase 1: K22's evaluator fills `Resource.parents` with the node chain so that
guardrails can say `resource in Drive::"x"`. Entity references, schemas and partial evaluation stay in phase 4; grants
need no partial evaluation for listing (`kith-grants.md` §11.12).

**In-progress work.** No. **Size** medium (parents, references), large (schemas, partial evaluation). **Depends on**
K7.

**Meanwhile.** A closure table and flattened string ACLs; hand-written SQL filters confirmed by batch checks
(`kith.md` §3.5, decisions 5 and 6).

### K16. Organisation hooks: audit certs and recovery readers as recipients

**Status at `ce3a519`.** Partly done, as before: `agent` devices.

**Why.** R14 (org hooks): `e2ee.md` §5.10, §8.4, §16 K8–K10. Owner: "and then like each audit cert gets a copy too";
audit certs are visible to members, added only by signed org policy, and get older history only under a higher quorum
(`requirements.md`).

**In Kith.**
- An optional `settings` member in the `policy_root` block, mapping app ids to settings-block CIDs (§8.3, §8.6; a
  `policy-dag.json` case).
- **Audit certs and org recovery readers are receive-only devices** (K3) of the org or of an org agent identity, an
  `agent` or `hardware` device whose `xkey` lives in an HSM or is split by threshold (§1.3.3). A settings entry names
  each: `{id, did, device, purpose: "audit" | "recovery", covers: {sets, apps}, from, history_from?}`. Writers wrap
  every covered object to it from `from` on (one more 95-byte wrap and HPKE seal per object), and every covered
  container seals each lineage to it.
- **Visible.** Members' clients list every cert and reader that can open an object, and show each change of the
  settings block with the admins who signed it (`e2ee.md` §8.3).
- **Added only by signed org policy.** Adding one is a new settings block, committed by `policy_root` under the org's
  manage policy. Removing one is a block without it: writers stop wrapping to it, the resource server deletes its wraps
  and shares, and covered containers start new lineages.
- **Older history under a higher quorum.** A `history_from` earlier than `from` counts only with a separate statement
  signed by admins' devices that meet the block's `audit_history` quorum (M of N). A block that changes that quorum must
  satisfy the previous block's, so the everyday manage quorum cannot lower it. Then the org recovery reader re-wraps
  older content keys to the cert for accounts in org custody; in member custody the member's own device does,
  visibly.
- An org SHOULD issue a new audit cert each period (a year, say) and keep the old private key offline, since a cert
  does not rotate like a device.
- §6.4: a hub never stewards a ring of a sealed org; steward agents are listed readers (`e2ee.md` §4.8).

**Vectors.** `policy-dag.json`: a settings block with a cert; a `history_from` without, and with, the higher quorum; a
block that lowers the quorum under the everyday one (refused).

**In-progress work.** Partly: `agent` devices are the kind the org reader agent uses. **Size** medium. **Depends on**
K3, K4.

**Meanwhile.** Org settings in OpenWorkplace's database, unsigned. Orgs are M2.

### K17. Delegated administration (spec §10)

**Status at `ce3a519`.** Untouched. §10 is still a draft.

**Why.** R9, R2: admins as a signed chain, and a way for a tenant to prove it controls an org DID (`kith.md` §4.4 e,
§8.3, R12, R19; `dns.md` §4.2 item 4, its owner question 1).

**Revised for grants.** Tenants are now their own orgs with their own hubs (K23), so a tenant's admins are its own
`Role::admin`, and drive and mailbox managers are object grants (K22). §10 is then needed only for chartering by a
delegated registrar and for sub-administrators inside a tenant, so it stays in phase 3. Its other parts moved: the Rust
`HubFeed` to K24 and more than one org per hub to K25. `requirements.md` records §10 as moving into phase 1; this
plan recommends otherwise (D10, `kith-grants.md` question 7).

**In Kith.** Milestone 8 (spec §10: set grants, delegated roots, `delegation.json` in all three implementations, the
admin write API), plus the `charters` value of `may` (`kith-grants.md` §11.2.1).

**In-progress work.** No. **Size** large. **Depends on** K12.

**Meanwhile.** The root's quorum signs each charter; a tenant's admins are its org's `Role::admin`.

### K18. Third-party API clients

**Status at `ce3a519`.** Untouched. Step-up per permission (§4.3.2) gives resource servers RFC 9470 challenges, which
K18's DPoP and audience work should keep.

**Why.** R10, R19, and R9 for agents acting for a user. The hub mints tokens for any audience; tokens carry every
attribute whatever the scope; refresh tokens roll forward with no cap and no reuse detection; access tokens have no
`auth_time` and no DPoP; delegations are not bound to an API and only the CLI makes them (`kith.md` §2.4, §2.5,
§6.3–6.5, §9.1 items 6–8, R6–R8, R14).

**In Kith.** An audience registry with per-audience claims and RFC 8707 `resource`; refresh-token families with reuse
detection and an absolute lifetime (RFC 10017 §6.3.2.3); `auth_time`; DPoP; delegations with an `aud` and a browser
flow. Several pull requests.

**In-progress work.** No. **Size** large. **Depends on** K13.

**Meanwhile.** First-party sign-in through the backend for frontend only.

### K19. RustCrypto generation upgrade

**Status at `ce3a519`.** Untouched.

**Why.** R12, R7. RUSTSEC-2026-0387 (`crypto-bigint` 0.5.5 through `p256`/`k256` 0.13) and RUSTSEC-2023-0071 (`rsa` 0.9,
patched in 0.10.0); one copy of each crypto crate in OpenWorkplace's WASM bundle (`e2ee.md` §16 K12; `kith.md` R20, §9.1
item 14; roadmap "Dependencies").

**In Kith.** `p256`/`k256` 0.14, `crypto-bigint` 0.7.6+, `rsa` 0.10, `ed25519-dalek`/`x25519-dalek` 3,
`chacha20poly1305` 0.11, `sha2` 0.11, `rand` 0.10, and `reqwest` 0.13 alongside. Every vector passes unchanged.

**In-progress work.** No. **Size** large. **Depends on** K2–K4. **Disputed** (D6).

**Meanwhile.** OpenWorkplace's crypto crates use Kith's generation, so the bundle holds one copy; `EdDSA` ID tokens keep
the hub from RSA-signing for OpenWorkplace.

### K20. Hub page theming and translation

**Status at `ce3a519`.** Untouched.

**Why.** R10 ("skinnable"). Pages are compiled in and only the brand name changes (`kith.md` §5.1, R18).
**In Kith.** CSS variables and a logo from configuration; strings in locale files (spec §7.4, §7.9). **Size** medium.
**Meanwhile.** The brand name only.

### K21. DNS names for hosted domains

**Status at `ce3a519`.** Partly done. Verified domains (§7.8.3) prove a domain with a TXT record at
`_kith-challenge.<domain>`, a CNAME or a file, and the hub answers WebFinger for names in a verified domain (§7.8.4).
Remaining: the RFC 8552 registration, DNSSEC validation (still none), and the `_kith` pointer to a WebFinger host; `kith
resolve` reaches a hub only if the domain redirects its WebFinger.

**Why.** R2. `_kith` is not in IANA's underscore registry; DNS answers are not DNSSEC-validated; a `mailto:` alias
resolves only through the customer's own WebFinger (`kith.md` §8.2, §8.3, R15; `dns.md` §4.2 and its follow-up). **In
Kith.** Register `_kith` (RFC 8552) once the name is final; optional DNSSEC validation in the resolver; a pointer from
`_kith.<domain>` to a WebFinger host or a vouching org (spec §5.1.1). **Size** medium. **Meanwhile.** OpenWorkplace's
`_openworkplace-challenge` token by default; the Kith back-link as an alternative proof (`dns.md`).

### K22. Object grants: grant log, operations, replica and evaluator (spec §11)

**Status at `80abccb`** (worktree `kith-openworkplace`, branch `openworkplace-phase1`). **Phase 1 mail subset done**
(commits `1cdd442`, `1ce1624`, `89e1ba9`, `80abccb`). `kith_core::grants` (wasm-safe; Cedar decision in
`grants::decide` behind `authz`): `SignedOp` (`node.create`, `node.delete`, `grant.put`, `grant.revoke`, `keys.attach`,
`node.rekeyed`; signed by the actor's `session` device, a charter submitter via `via`+`evidence`, or the tenant org's
manage policy; the org's `sequence` device for removals only), `Entry` and `Heartbeat` (new `sequence` cap,
`KeyState::may_sequence`), `Replica` (apply/hold/fork, skip invalid ops, `check`, `prepare`, `effective` with roles,
`nbf`/`exp`/`min_aal`, owner, admin role, `all` rights for items, `device_allows` on node ids, `naming`), `RightsTable`
(`kith-rights/jmap-1` Mailbox + `Identity` extension), `decide::authorize`/`authorize_many` over the audience
(`kith:grant`) and tenant (`kith:tenant` permit) engines with `Engine::authorize_each`, refusing `freshness:grants:*`
(default `fresh_for` 30, `max_staleness` 120), `device:missing`, `device:scope`; `Guardrails` for `Grant.put` forbids
(cross-tenant on by default). Hub: `GrantStore` (in memory + JSON file per org), sequencer key and
`POST /v1/hub/sequencer`, `POST /v1/grants/{org}/ops` (idempotent, refusal codes), `GET /v1/grants/{org}`,
`…/heartbeat`, `…/events`, `…/history` (readers: org, submitters, admin/audit roles), heartbeats on the revocation
tick. `grants.json`: 7 entries, 9 skipped ops, 5 logs and 16 hub cases, 12 effective cases, 15 decisions (25 checks);
natively and on wasm32 (no Cedar there). `cargo test --workspace` 323 passed. **Left:** hub-side guardrails (tenant
engine from the org's policy root), actor sets beyond the hub's policy org, the home rule, per-subject log views,
device scopes on op signers, fetching remote actors' KELs, the Postgres `GrantStore` (K12), `kith-feed`,
`kith grants log|show|history`, JS/Python evaluators, and everything §11.18 puts in M4 (moves, boundaries, flags,
links, checkpoints, slices).

**Why.** The owner's decision: Kith is the single source of who may do what on each object (R5, R9). Today
`Engine::authorize` gives resources no parents, there is no grant store, delegations last at most 24 hours, and §10 is
a draft (`kith.md` §3.3, §4.1, §4.4).

**In Kith.** `kith-grants.md` becomes `spec/11-object-grants.md`. Phase 1 builds its M1 subset (§11.18): nodes
`Tenant`, `Account`, `Mailbox`, `Identity`; subjects `did` and `set`; conditions `exp` and `min_aal`; operations
`node.create`, `node.delete`, `grant.put`, `grant.revoke`, `keys.attach`, `node.rekeyed`, each signed by its actor's
device or by a chartered submitter; the hash-chained grant log signed by a `sequence` device, with §8.8 heartbeats;
the rights profile `kith-rights/jmap-1` (Mailbox) plus OpenWorkplace's `Identity` extension.
- `kith-core`, feature `grants`: `SignedOp`, `Entry`, `Replica` (apply, check, effective, reverse index),
  `authorize` and `authorize_many` over two engines (the audience's policies with the `kith:grant` permit, and the
  tenant's forbids), `context.grant` reserved like `context.kith`.
- `kith-hub`: `GrantStore` on K12's trait; `POST /v1/grants/{org}/ops`, `GET /v1/grants/{org}`, `…/events`,
  `…/heartbeat`, `…/history`; the hub runs `Replica::check` before it sequences.
- CLI: `kith grants log|show|history <org>`, for operators and audits.

Later (M4, files): `node.move`, boundaries, flags, links, checkpoints and slices with proofs, FileNode, Calendar and
AddressBook rights.

**Per-device keys.** Keys stay out of the grant log (`kith-grants.md` §11.11). Shares change with every device added or
rotated and every lineage, so the resource server stores them. The log holds authority only: `grant.put` carries no
shares; `keys.attach {node, subject, version, lineage}` is a steward's signed record that it sealed that grant's keys to
the subject's devices of the time (later devices get theirs by history sync, K6, with no log entry); `node.rekeyed
{node, ring?, lineage, reason}` records a new lineage after a revoked grant, a removed device, kit or audit cert, or a
schedule, and with lineage 0 makes a node a shared container.

**Device scopes.** The evaluator takes the token's `dev` and that device's verified `DeviceScope` (K4, spec §6.3.4):
a grant on a scoped node allows a request only if the device's scope lists the node's container, and a request
without `dev` is refused for such a node. `grants.json` gains a case where Ada's work laptop is allowed on the work
mailbox and refused on her personal one.

**Vectors.** New `spec/test-vectors/grants.json` (`kith-grants.md` §11.19), Rust first; JS and Python per question 5.

**Test first.** A shared mailbox: Carter grants Ada `editor`; Ada's `Email.get` is allowed, Bob's denied; after
`grant.revoke` Ada is denied once the entry is applied, and a follower that misses the entry is `behind` and denies.
After one of Ada's devices is revoked, a steward's `node.rekeyed` is accepted and a non-steward's is skipped.

**Size** large. **Depends on** K7, K12 (store trait), K15 (parents), K23.

**Meanwhile.** Nothing: OpenWorkplace stores no access rows (the key shares it stores grant nothing). Until K22 lands,
OpenWorkplace's sharing is off.

### K23. Hub charters: tenant hubs certified by a root

**Status at `6a47889`** (`openworkplace-phase1`, commits `e3f215a`, `caebeeb`, `6a47889`). Mostly done, with the PKI
addendum. Charters are standalone signed documents (`kith_core::charter`), not a `hubs` map in the root DAG: a hub
publishes its chain leaf first like a TLS chain, sub-charters cross orgs, and verification needs no DAG, so it runs on
wasm32 (spec §11.2.11). A charter has `by`, `org`, `issuer`, `domains`, `rp_id`, `audiences`, `may` (`tokens`, `grants`,
`charters`), `path_len`, `max_aal`, `nbf`/`exp`, `admin_role`, `submitters`; unknown fields are malformed.
`verify_chain_at` checks shape, issuer, links, root, signatures (current manage policy of each `by`), each charter against
its parent (path length, names on label boundaries, no wider uses/audiences/`max_aal`), validity, and revocation
(`charter {id}`, `hub {issuer}`, from any org on the path; a stale follower refuses). Renewal due at a third of the
lifetime left. Hub: `--charter`, `GET /.well-known/kith-charter`, checked at start. CLI: `kith charter
issue|renew|verify|revoke` (issue asks the hub to witness each domain, §7.8.3), `kith revoke charter|hub`. Spec:
`spec/11-object-grants.md` §11.2 (numbering kept from `kith-grants.md`). Vectors: `charters.json`, 8 verify, 37
must-fail, 7 token checks. Remaining: `issue`/`sequence` device caps and `kid` checks with `kith hub keys --org`
(§11.2.2), the home rule (§11.2.4), JS/Python verifiers, the hub following its own chain's revocations, chartering by a
§10 registrar.

**Why.** The owner's decision: customers use their own domains and run their own hubs, which the CarterTech account
signs; OpenWorkplace trusts any hub the root has signed. Today a resource server trusts one issuer by its JWKS over TLS.

**In Kith.** `kith-grants.md` §11.2:
- spec §8.3: a `hubs` root member, issuer to `hub_charter` block (`org`, `domains`, `rp_id`, `audiences`, `may`,
  `admin_role`, `submitters`, `max_aal`, `exp`);
- spec §1.5: device caps `issue` (sign the hub's tokens) and `sequence` (sign grant logs); a token's `kid` must be the
  RFC 7638 thumbprint of an `issue` device of the charter's org;
- spec §8.7: revocation kind `hub {issuer}`, which a revoke device may sign;
- the home rule (§11.2.4): from the resource server's account records in phase 1; a `home {issuer}` KEL event before
  cross-tenant guests (an unknown event kind breaks older readers, as `agent` devices do: K1's note);
- CLI: `kith policy charter <issuer> --org <did> …` (adds a charter and publishes a root) and `kith hub keys --org`
  (adds the hub's `issue` and `sequence` devices, like `kith policy add-revoker`).

**Prerequisite (owner action).** The root hub runs in org mode (`--policy-org`; `cartertech-root/CEREMONY.md` step
10), since a bundle-file hub has no org to hold charters or a grant log.

**Vectors.** New `spec/test-vectors/hubs.json` (§11.19).

**Size** medium. **Depends on** K1.

**Meanwhile.** None worth building: OpenWorkplace trusts the root hub alone.

### K24. Verifying many hubs in `kith-core`, and a Rust feed follower

**Status at `1a5b102`** (worktree `kith-openworkplace`, branch `openworkplace-phase1`). **Hub set and follower done;
recipients cache not started.** `kith_core::hubs` (feature `dag`, natively): `HubSet::new(HubSetConfig { root,
audience, revocations_at, grant_policy (120 s), … }, root_log)`; `verify_or_discover` meets a hub from a token's `iss`
(chain document, a revocation `Follower` per chartering org, JWKS, the tenant's KEL, the grant log with a reader
token), with a 60 s negative cache; `verify_access_token` and `check` do no I/O and fail closed per hub
(`charter:revoked|expired|freshness`, `freshness:grants:<level>`, `token:dev`, `token:invalid`, `hub:*`); `poll`
follows revocations, grant logs and heartbeats and refreshes keys (300 s) and chains (3600 s); `replica`, `feeds` for
`grants::decide`. `Transport` trait; `hubs::http::HttpTransport` (feature `http`, blocking `reqwest`, per-issuer
routes, reader tokens). Tests: 4 offline (several hubs, a foreign root, a revoked hub, an expired charter, a stale
hub alone) and `kith-hub/tests/hubset.rs` against three real hubs over HTTP. Spec §11.2.3.1. **Left:** event
streams (it polls), K25's multiplexed stream, the recipients cache (device sets, receive keys, audit certs),
`hubs.json` vectors, wasm32 (the revocation `Follower` needs `dag`), set memberships when following ops (no
`Directory`), the `issue`-cap `kid` check, and chartered hubs putting `org` in tokens without a policy root.

**Why.** OpenWorkplace serves many tenants and must verify tokens and follow revocation chains, policy roots and grant
logs from hubs it has never seen, with no network call per request (`kith-grants.md` §11.2.3, §11.10). The Rust
`HubFeed` was in K17.

**In Kith.** `kith_core::hubs::HubSet` without I/O (charters from the root's slice, org key states, one revocation
follower per org, `verify_access_token` by §11.2.3), and a new `kith-feed` crate on `reqwest`: KEL and block fetching,
event streams with catch-up and reconnects, one multiplexed stream per many-org hub, all verified before they reach a
`Follower` or a `Replica`. Builds for wasm32 without `kith-feed` (K2).

**Recipients.** With per-device encryption, OpenWorkplace's ingest and every writer wrap to each device of each reader,
so they need current device sets with no network call per message. `kith-feed` also follows the key logs and receive-key
records (K6) of the people a deployment serves, on the same streams (one multiplexed stream per many-org hub, K25), and
`kith-core` keeps a verified cache of `rkey::recipients` (K3) per DID, plus each tenant's audit certs and recovery
readers from its policy root (K16). A device revocation reaches the cache within the stream's freshness bound (120 s, as
the owner set for grants); until then a writer may still wrap to the removed device, and the resource server deletes
those wraps with the rest.

**Vectors.** `hubs.json`; a feed test against a live hub in `crates/kith-hub/tests/`, including a device revoked and a
receive key rotated while followed.

**Size** medium. **Depends on** K2, K23 (and K3 for the recipients cache).

**Meanwhile.** None.

### K25. Many tenant hubs in one hub process

**Status at `ce3a519`.** Untouched.

**Why.** If CarterTech hosts tenant hubs on the tenants' domains (`kith-grants.md` question 1), one process per tenant
does not scale past a handful. Today a hub has one issuer, one RP ID and one `policy_org`.

**In Kith.** Virtual hubs: issuer, RP ID, keys, clients and org chosen by `Host`, sharing one Postgres (K12) and one
process; `GET /v1/grants/events?orgs=…` and the revocation equivalent multiplexed. Spec §7.9.

**Size** large. **Depends on** K12, K23.

**Meanwhile.** One hub container per tenant (K10), each with its own store.

---

### K26. Access tokens bound to the session key with DPoP

**Status.** Untouched. Spec §3.5 lists it under "Planned". Session grants and access tokens already carry `dev`.

**Why.** The owner: "a session should be tied to a device even if its ephemeral". `dev` in a bearer token names the
device but does not prove the request comes from it: a token copied off a temporary device (K6 §7.13.4) or from a log
works anywhere until it expires, and a device scope (K4, §6.3.4) is only as strong as that binding.

**In Kith.** RFC 9449: the token endpoint accepts a `DPoP` proof signed by the session key and issues access tokens
with `cnf.jkt`, the RFC 7638 thumbprint of the session key, beside `dev`; `token_type` is `DPoP`. `kith-core` gains
`dpop::verify(proof, method, url, access_token, jkt, now)` (the `htm`, `htu`, `iat`, `jti` and `ath` checks, with a
replay cache trait), on wasm32 too, and `AccessClaims` exposes `cnf.jkt`; the JS and Python resource-server packages
check proofs. A resource server MUST require DPoP for tokens with `cnf.jkt`, and SHOULD require it for any token
whose `dev` is a temporary device. Hub nonces (`DPoP-Nonce`) for the token endpoint. Refresh tokens are bound the
same way.

**Vectors.** `tokens.json` gains DPoP proofs: valid, wrong `htm`/`htu`, stale `iat`, replayed `jti`, wrong `ath`, a
key whose thumbprint is not `cnf.jkt`; Rust, JS and Python.

**Size** medium. **Depends on** K1. **Needed by** temporary devices (K6) and before public launch.

## Build order

**Phase 1: OpenWorkplace's first milestone cannot start without these.** M1 is a hosted, sealed-by-default mail service
with passkey sign-in, shared mailboxes and send-as delegation, on tenant hubs certified by the CarterTech root. Sealing
needs the format frozen and running in the browser before the first account stores data; sharing needs Kith's grants,
since the owner decided Kith stores them and OpenWorkplace stores no share rows.

Status at `ce3a519`, plus K2 (`7b27da1`), marked **done**, **partly** or **untouched**:

1. **K1** release 0.4.0 (**partly**). The in-progress work is committed and merged; left: the version bump, `rusqlite`
   0.41, the `agent` and `rsa` notes, the dated CHANGELOG and the tag. Tag from `openworkplace-phase1` once it is
   merged to `main`, so 0.4.0 carries everything listed in the re-baseline, K2 included. The owner also switches the
   root hub to org mode (K23's prerequisite).
2. **K5** RP ID rule and no PRF (**done** at `831d30a`). The live hub still has to be restarted with
   `--rp-id cartercole.net --earlier-rp-id accounts.cartercole.net`; until then new passkeys keep the old RP ID.
3. **K2** wasm32 build and key-log vectors (**done**). K3, K4, K7 and K24 now start from a crate that builds for the
   browser and has `kel.json`.
4. **K3** vault format v1, then **K4** signed shares, device scopes and history grants (**done** at `085ba01`). The longest item left on the
   critical path, and the format must be frozen before any account stores data. `vault.json` runs on wasm32 the way
   `kel.json` does.
5. **K7** batch authorisation and claims mapping (**done** at `644e36b`); **K15** parents (**done**: `Resource.parents`,
   `related` entities and entity references are in, §4.2.1 and §4.2.2, so K15 leaves phase 1). K7 must now map the
   assumed role and keep step-up refusals (§4.3.1, §4.3.2).
6. **K23** charters (**untouched**), then **K24** `HubSet`, `kith-feed` and the recipients cache (**untouched**).
   Verified domains (§7.8.3) are ready for checking a charter's `domains`.
7. **K12** store trait with grant and charter tables, SQLite and Postgres (**untouched**), in parallel with K23.
8. **K22** object grants, M1 subset (**untouched**), once K7, K12 (trait) and K23 are in; its K15 dependency is met.

So phase 1 is now K1 (finish), K5, K3, K4, K7, K23, K24, K12 (trait) and K22. Of the parts that moved in for grants,
only K15's parents are done.

Gate for leaving phase 1: `kel.json` (passing natively and on wasm32 since K2) and `vault.json` (wraps, receive keys,
shares) pass natively and on wasm32, and OpenWorkplace's Python reference agrees on `vault.json`; `grants.json` and
`hubs.json` pass in Rust; a test tenant hub chartered by a test root serves a shared mailbox and send-as through the
evaluator, and a revocation is honoured no longer than `max_staleness`.

Phase 1 roughly doubles in size with K22 to K24 and the moved parts of K7, K12 and K15.

Per-device encryption (owner's decision, `requirements.md`) enlarges K3, K4 and K24 and moves no item between phases;
until K6, OpenWorkplace publishes receive-key records and runs history sync itself.

**Phase 2: during M1, before public launch.** K6 as OpenWorkplace's engine worker starts, with temporary devices
and K26 (DPoP) before sign-in on someone else's computer is offered. K8 and K10 before the hosted
service is open to the public (K10 also before the first external tenant hub), the rest of K12 so hosted hubs run on
more than one instance, K13 so tenant hubs register OpenWorkplace's client, and K9 before general availability, since
losing a single passkey is the main account risk. K25 before more than a handful of hosted tenant hubs.

**Phase 3: M2 (organisations, cluster).** K16, then K17 (set grants, delegated chartering).

**Phase 4: when an app needs it.** K11 before OpenWorkplace's GraphQL surface; K14 when installed iOS apps ship; the
rest of K15 (entity references, schemas, partial evaluation) and K22's file parts before Drive (M4); the `home` event
(K23) before cross-tenant guests; K18 for third-party clients and agents; K19 after phase 1; K20; K21. Dependencies are
in the summary table.

## Per-device encryption: what changed and what it costs

The owner decided that sealed data is encrypted per device, like Signal (`requirements.md`, "Encryption per device,
like Signal"). `e2ee.md` (D3, D5, §4.3) sealed once per person: an account ring wrapped to each device, with inbound
mail and other people's shares sealed to the ring's epoch inbound key. It rejected per-device sealing because a new
device would need every old key re-sealed and the server would have to track device lists. The owner accepted both:
the re-sealing is the optional history sync (K6), and device lists come from the public key logs.

| | Account ring (`e2ee.md`) | Per device (now) |
|-|--------------------------|------------------|
| A person's own object | content key sealed once, to the account epoch key | content key wrapped to each device, the recovery kit and each covering org recovery reader and audit cert (K3) |
| Shared container | ring sealed once per person, to their epoch key | ring sealed to each device of each reader (K4) |
| New device | one seal: the account ring | what is written from now on; older data only by history sync, as chosen |
| Root keys | the account ring opens everything the person can read | none per account; a container's ring opens that container; a kit, an org reader or an audit cert opens what was wrapped to it |

**Assumptions** (estimates unless stated): a stored wrap is 95 bytes with X25519 (K3; 1,183 with X-Wing); a signed ring
share is about 0.5 KB; an HPKE seal takes about 50 µs on a server core and about 150 µs in a browser worker; each person
has three devices and a recovery kit; a message is 50 KB.

**Key material stored per message**

| Case | Account ring | Per device, no group key | Per device, group key |
|------|--------------|--------------------------|-----------------------|
| One person, 3 devices | 95 B | 4 wraps, 380 B; 570 B with an org recovery reader and one audit cert | not used |
| Shared mailbox, 50 people × 3 devices | 95 B, plus 25 KB of shares per lineage | 200 wraps (150 devices, 50 kits), 19 KB: 9.5 MB a day at 500 messages | 95 B, plus 100 KB of shares per lineage |
| All-staff message to 5,000 people, one stored ciphertext | 5,000 seals, 475 KB | 20,000 wraps, 1.9 MB (1.4 MB with an org recovery reader instead of kits) | a ring for the list: 95 B, but 10 MB of shares per lineage and a new lineage for each of about 40 device removals a day |

- A personal message carries about 1% in keys. A shared-mailbox message without a group key carries 38%, which is why
  shared containers have rings.
- For the all-staff message, what matters is storing one ciphertext that 5,000 mailboxes reference: 5,000 copies would
  be 250 MB. A ring for a mailing list does not pay off; for an org-wide drive with thousands of objects it does.
- With X-Wing each wrap is 12 times larger: 4.7 KB per personal message, 237 KB per shared-mailbox message without a
  ring, 24 MB for the all-staff message. A post-quantum suite goes first where wraps are few: ring shares and
  receive-only devices.
- An account with 100,000 messages holds 38 to 57 MB of wraps (4 to 6 per message), against 9.5 MB with the ring.

**Ingest cost** (HPKE seals per inbound message). One person: 4 to 6, about 0.3 ms, against 1; small beside DKIM checks
and spam scanning. Shared mailbox: 1 with a ring (plus one per audit cert that gets per-message wraps), 200 without,
about 10 ms. All-staff: 20,000, about 1 s of one core, against 5,000. The ingest server reads each recipient's verified
receive keys from K24's cache, with no network call. A browser sealing to 5,000 people must first fetch and verify about
15,000 receive-key records, which costs more than the seals.

**History sync** (K6). "All" for an account with 100,000 messages: 100,000 unwraps and 100,000 wraps, about 30 s in a
browser worker and 9.5 MB uploaded, plus one share per container lineage (20 containers with monthly lineages over five
years: 1,200 shares, 0.6 MB). "Recent" (90 days, say 10,000 messages): about 3 s and 1 MB.

**What a stolen device exposes**

| | Account ring | Per device |
|-|--------------|------------|
| Past personal data | everything: the ring from the start of its lineage, and the history links to older lineages | what was wrapped to it while it still holds the receive key: its window (90 days on a phone set to "recent"), or everything on a device set to "all" |
| Past shared data | every container ring, as a child of the account ring or sealed to its epoch key | the lineages of its containers that fall within its window |
| Until it is revoked | everything new | everything new wrapped to it; the same |
| After revocation | nothing new once every ring has a new lineage (the lazy cascade) | no new wraps, its wraps deleted, new lineages for its containers |
| With a database copy taken earlier | everything in the copy, opened with the stolen ring | only wraps to receive keys the device still held: rotation (K3) makes older copies useless |

In the ring design every device held a root key. Here only a device set to "all" comes close, and the recovery kit, org
recovery readers and audit certs are roots by purpose.

**Remaining risks**
- **Roots remain.** A recovery kit, an org recovery reader or an audit cert opens everything wrapped to it, and a
  container ring opens its container. Kits stay offline; org readers and certs belong in an HSM or behind a threshold,
  and an org can issue a new cert each year (K16).
- **Removal cost grows with devices.** A new lineage for a container read by 15,000 devices is 7.5 to 10 MB of shares.
  Removals are batched to at most one new lineage per container per hour, the server refuses removed devices meanwhile,
  and MLS stays the fallback (K3).
- **Metadata.** Per object the server sees how many recipients and which key ids, and ties them to devices through
  public key logs and receive-key records: which device can read what, each device's window and enrolment date, and
  which objects each audit cert can read. Device counts were public already.
- **A dishonest server** can withhold a device's newest receive-key record, so writers keep wrapping to the older key
  until it expires (`exp`, 180 days), and can drop wraps (denial of service). It cannot add a reader to an object a
  client sealed. At ingest it could add a wrap, but it holds that plaintext anyway (`e2ee.md` §6.1); clients flag key
  ids they cannot attribute (K3).
- **Deleting wraps is not erasure.** A copy taken before deletion still opens with the device's key; only the device
  deleting the receive key (rotation) ends that.
- **Lapsed devices.** A device offline past its record's `exp` misses wraps and needs history sync from another device;
  a person whose only device lapsed needs the kit.

## Where the reports disagree

| # | Items | Disagreement | Recommendation |
|---|-------|--------------|----------------|
| D1 | K2–K4 | `kith.md` §4.6 says "No E2EE in v1"; `e2ee.md` D27 and `critique.md` C13 put sealing in M1 | Settled by the owner: sealed by default. K2–K4 are in phase 1 |
| D2 | K2 | `e2ee.md` K1 asks for a separate `no_std` crate; `kith.md` R16 asks for cargo features | Cargo features on `kith-core`. Smaller change, same module paths; `wasm32-unknown-unknown` has `std`; `kith.md` §1.4 showed the crate compiles for wasm32 once `getrandom` has `js`, and only the clock traps. Split later if size demands it |
| D3 | K5, K6 | `e2ee.md` §10.4 and K4 put a PRF-derived `xkey` on the passkey device in the key log; `gap-2` P2 and `offline.md` D7 have PRF wrap a re-entry key that OpenWorkplace stores, with the account ring sealed to its public half | Settled by the owner: no PRF (`requirements.md`, "How sealed data is unlocked"). Each browser is a software device with its own receive key (K6), and nothing is derived from a passkey |
| D4 | K5 | `e2ee.md` K11 needs WebAuthn related origins or a separate OpenWorkplace "vault passkey"; `critique.md` F5 and `gap-2` (tested) need neither when the RP ID is the registrable domain | F5, now for sign-in and device approval only. (Related origins also made offline PRF depend on Chrome's HTTP cache, `gap-2` P3; moot without PRF) |
| D5 | K4 | `e2ee.md` §5.7 puts key shares inside OpenWorkplace's CBOR records; `e2ee.md` D19 and R9 say Kith owns sharing; `e2ee.md` risk 1 lets OpenWorkplace use only Kith's ratchet, key log and policy root | Kith defines the signed share, now addressed to a device's receive key, with its canonical-JSON signature; OpenWorkplace's record embeds the bytes. Owner question 3 |
| D6 | K19 | `e2ee.md` puts the RustCrypto upgrade (its K12) in phase E0 | After phase 1. It churns every crypto API; the wasm build only verifies P-256 signatures, and OpenWorkplace avoids the hub's RSA path with EdDSA ID tokens |
| D7 | K10 | `kith.md` decision 8 embeds the hub; `cloud.md` and `conventions.md` D17 want its own container | `critique.md` C1: embedded on `id.<domain>` until K10 ships, its own container after |
| D8 | K11 | `api.md` §2.7 builds `kith-graphql` in OpenWorkplace first and moves it to Kith before OpenWorkplace's first public release | Build it in Kith, as the owner asked, but after phase 1 |
| D9 | K12 | `hosting.md` wants serverless and a hub without local state; `critique.md` C16 puts serverless after the box and the cluster | Settled by grants: the store trait and grant tables are phase 1, the rest of the hub's state phase 2 |
| D10 | K17 | `requirements.md` records §10 as moving into phase 1 with the grant store | Keep §10 in phase 3. Tenants are their own orgs (K23) and managers are object grants (K22), so M1 needs only §10's follower code, now in K24 (`kith-grants.md` question 7) |
| D11 | K15, K22 | `product.md` §7.2 and `kith.md` §4.4 c make parent folders entity parents supplied by OpenWorkplace; the owner's decision puts who may do what in Kith | Kith's grant log holds every node and its parent; OpenWorkplace holds only items and their containers (`kith-grants.md` §11.1) |
| D12 | K3, K4 | `e2ee.md` D3, D5 and D15 and `collab.md` D4 seal once per person to an account epoch key and keep MLS out; the owner chose per-device encryption with group keys for shared data | Settled by the owner for content keys. For shared containers: skip-ratchet rings with a leaf per device now, behind a trait; MLS reconsidered for containers above about 2,000 devices and for live document channels (K3, "Group keys") |

## Questions only the owner can answer

1. Tag 0.4.0 right after committing the in-progress work, with one worktree and branch per K item cut from that
   commit?
2. May the vault break its format and API (RFC 9180 HPKE replaces `SealedBox`; content keys are wrapped per recipient;
   `share_with` signs and seals to each device's receive key; a revision becomes an epoch)? Does anything besides
   OpenWorkplace depend on it? `e2ee.md` D5 says `drive-mind` seals with `share_with`.
3. Should Kith own the signed share that OpenWorkplace embeds (recommended), or supply only primitives and let
   OpenWorkplace sign its own records?
4. Cargo features on `kith-core` (recommended) or a separate vault crate? Will Kith be published to crates.io (the name
   `kith` is taken there)? Is the GitHub repository public, so OpenWorkplace's CI can fetch it by git?
5. Must the new behaviour reach JS and Python too, or may the vault and the batch API stay Rust-only with shared
   vectors, as the vault is today?
6. Is it acceptable that an app origin listed in `cfg.origins` can approve key-log changes with the user's passkey
   (K6)? And which registrable domain is the hosted hub's RP ID? That needs the final product domain.
7. Is serverless hosting wanted at launch? The grant store already puts K12's trait and Postgres tables on M1's
   critical path; serverless would add the rest of K12.
8. Open, ticket-only or closed sign-up on the hosted hub (K8)?
9. Will the roadmap's open questions (a did:webvh profile; the name "Kith") be decided before OpenWorkplace stores DIDs
   and customers put `_kith` records in their zones?
10. Answered: Kith stores the grants. The questions the grant design raises are `kith-grants.md` §11.19: who runs
    tenant hubs (K25), who signs charters, a `home` event in KELs, submitted operations, the revocation bound,
    cross-tenant sharing, §10's timing (D10), and the hosted origin's name.
11. Per-device encryption. (a) The default history choice for a new device: "recent" (90 days) on phones and "all" on
    desktops, shown and changeable (recommended), or always ask? (b) Is the recovery kit a recipient of shared
    containers too (recommended: yes, so a person who loses every device gets shared history back without a co-member
    online)? (c) Which quorum may give an audit cert older history: how many admins of how many, and is a notice period
    to members wanted first? (d) For containers read by thousands of devices (an all-staff drive), accept batched
    re-keys of about 10 MB of shares each, or adopt MLS there?

## Mapping from the research reports' numbering

| Report | Their id → this plan |
|--------|----------------------|
| `e2ee.md` §16 | K1→K2; K2→K3; K3→K4; K4→K6 (and D3); K5, K6, K7→K3; K8, K9, K10→K16; K11→K5, K14; K12→K19 |
| `kith.md` §9.2 | R1→K1; R2, R5, R13→K15; R3, R4→K7; R6→K13, K18; R7, R8, R14→K18; R9→K8; R10→K6, K9; R11→K12; R12, R19→K17; R15→K21; R16→K2; R17→K3, K4, K6; R18→K20; R20→K19 |
| others | `hosting.md`/`cloud.md` risk K1→K12; `cloud.md` I8→K10; `api.md` A5, A6→K11; `gap-2` P2, P3, question 4→K5, K14 |
| `kith-grants.md` | §11.1 to §11.15→K22; §11.2→K23; §11.2.3, §11.10 (following many hubs)→K24; hosted tenant hubs→K25; §11.11→K4's `grant` member, K22's per-device keys; §11.16→K5 |
| `requirements.md` | "How sealed data is unlocked"→K5, K6; "Encryption per device, like Signal"→K3, K4, K6, K9, K16, K22, K24 |

## Addendum: CarterTech as a PKI root (owner decision)

K23 (charters) must add, beyond kith-grants.md §11.2: a validity period with renewal before expiry; a path-length limit on how deep chartering may go; sub-delegation, so a chartered org may charter its own sub-orgs within its own name constraints and allowed uses; and verification that walks the chain from a hub's charter up to the CarterTech root, refusing an expired, revoked or over-long chain. See requirements.md, "CarterTech as a PKI root".
