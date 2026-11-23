# Kith changes for Kin

Written 2026-11-22. This is the work plan for the changes Kith needs before and while Kin is built on it. The owner
asked for this work to be done in Kith first (`requirements.md`, "Kith changes"). Each change is made in a separate
worktree and branch of `/Users/carter/Code/kith`, never in the main checkout.

**Baseline.** Kith v0.3.0 (`ff34a00`) plus the owner's uncommitted work (21 files, +1063 −115, 5 new files), called
**the in-progress work** here: a one-time code alone no longer signs in (§2.3); CORS on discovery, JWKS, token and
userinfo (§7.1.1); `agent` devices (§1.3.3); admin AAL2 (§7.10); phone sign-in by QR code (§7.14); IPv6 limits by
/64; the visitor's address behind CloudFront. Read with `git diff`; nothing was changed.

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
of share rows in Kin's database.

## Summary

| Id | Change | Size | Depends on | Needed by | In-progress work covers it |
|----|--------|------|------------|-----------|----------------------------|
| K1 | Release 0.4.0 with the in-progress work | small | none | **M1 start** | fully, except the version and tag |
| K2 | `kith-core` builds for wasm32 without Cedar, with time passed in | medium | K1 | **M1 start** | no |
| K3 | Vault format v1: RFC 9180 HPKE, binary forms, derived keys, vendored ratchet | medium | K2 | **M1 start** | no |
| K4 | Signed key shares | medium | K3 | **M1 start** | no |
| K5 | Passkey RP ID at the registrable domain; PRF stays with the app | small | K1 | **before the first passkey** | no |
| K6 | Add and remove a device from an app's origin | medium | K1, K5 | M1 | partly (CORS layer) |
| K7 | Resource-server conveniences in `kith-core` | small–medium | K2 | **M1 start** (K22) | no |
| K8 | Limits and invitation tickets for a public hub | medium | K1 | M1 launch | partly (per-visitor limits) |
| K9 | Browser recovery and device removal on the account page | medium | K6 | M1 launch | no |
| K10 | A Kith hub container image | small–medium | K1 | first production release | no |
| K11 | `kith-graphql` for Rust, and GraphQL vectors | medium | K7 | Kin's GraphQL surface | no |
| K12 | Hub state in Postgres | large | K1 (trait); K8 (the rest) | **M1 start** (store trait and grant tables); M1 launch (the rest) | no |
| K13 | Runtime client administration | medium | K1 | per-tenant webmail origins | partly (admin AAL2) |
| K14 | Sign-in ceremony on the app's origin | medium | K5, K13 | installed iOS app | no |
| K15 | Resource parents, entity references, schemas, partial evaluation | medium–large | K7 | **M1 start** (parents); Drive (M4) (the rest) | no |
| K16 | Organisation hooks for sealed data | medium | K3, K4 | M2 orgs | partly (agent devices) |
| K17 | Delegated administration (spec §10) | large | K12 | delegated chartering, tenant sub-admins | no |
| K18 | Third-party API clients | large | K13 | third-party apps, agents | no |
| K19 | RustCrypto generation upgrade | large | K2–K4 | after M1 | no |
| K20 | Hub page theming and translation | medium | K1 | "skinnable" sign-in | no |
| K21 | DNS names for hosted domains | medium | K1 | `_kith` as default proof | no |
| K22 | Object grants: grant log, operations, replica and evaluator (spec §11) | large | K7, K12, K15, K23 | **M1 start** | no |
| K23 | Hub charters: tenant hubs certified by a root | medium | K1 | **M1 start** | no |
| K24 | Verifying many hubs in `kith-core`, and a Rust feed follower | medium | K2, K23 | **M1 start** | no |
| K25 | Many tenant hubs in one hub process | large | K12, K23 | hosted tenant hubs beyond a handful | no |

---

## The changes

### K1. Release 0.4.0 with the in-progress work

**Why.** Kin needs a pin it can ship (R9). v0.3.0 lets a one-time code alone start a session on `/oauth/login` and
`/v1/auth/verify` (`kith.md` §9.1 item 2, §10; decision 2; §9.2 R1; `critique.md` X2).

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

**Meanwhile.** Pin `rev = ff34a00` with `min_aal: Some(2)` on the `kin-web` client, the `humans-need-aal2` forbid in
Kin's policies, and the backend-for-frontend sign-in, which needs no CORS (`kith.md` §6.2, §9.1).

### K2. `kith-core` builds for wasm32 without Cedar, with time passed in

**Why.** Accounts are sealed by default (owner decision; R14), so the browser's engine worker must open rings (the skip
ratchet) and verify key logs to trust other people's device keys and signatures (R7, R16; `e2ee.md` D19, §4.2 gaps 2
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
  `util::now()`:
  ```rust
  pub fn new_inception_at(manage: SignerPolicy, next_rotation: &SignerPolicy, devices: Vec<Device>, now: i64) -> Event;
  pub fn next_event_at(state: &KeyState, body: EventBody, now: i64) -> Event;
  impl SessionKey { pub fn create_at(did: &str, device: &Device, signer: DeviceSigner, ttl: i64, now: i64) -> Result<Self>; }
  // and PrivateAlias::prove_at, revoke::Entry::new_at, beacon::Heartbeat::new_at
  ```
  `util::now()` reads `SystemTime` natively and `js_sys::Date::now()` on wasm32 with `js`. On wasm32 without `js` it
  does not exist, so a missing clock is a compile error, not a trap. The same variants later let the hub inject a
  clock in tests (roadmap "Tests").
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

**Meanwhile.** Nothing good. The contingency (`critique.md` X1 c) is a Kin-maintained branch with the same formats.
Kin's server uses native `kith-core` either way.

### K3. Vault format v1: RFC 9180 HPKE, binary forms, derived keys, vendored ratchet

**Why.** R14. The format must be frozen before any account data is stored (`e2ee.md` D27, phase E0). The vault's seal
is "HPKE-shaped", not RFC 9180, and has no suite id (D7); encodings are JSON and base64url; random 96-bit nonces sit
directly under the snapshot key, which is fine for one message per revision and not for an epoch of 100,000 objects;
there is no way to grant history; no vectors; `skip_ratchet` 0.3.0 has had no release since 2023-07-19 (`e2ee.md` §4.2
gaps 3, 4, 6, 7, 9, 10, 16; §16 K2, K5, K6, K7; risk 7; `kith.md` §4.6, R17).

**Spec, chapter 6.**
- §6.2: a revision is an **epoch**. A writer MAY encrypt many objects under one revision but MUST NOT use a snapshot
  key as an AEAD key for more than one message: per-object keys are derived from it or wrapped under it. Revisions
  advance when a reader is added "from now on" or on a schedule; every removal starts a new lineage (`e2ee.md` §4.4).
  "Advance on every write" stays as one allowed policy.
- §6.3: sealing is RFC 9180 HPKE base mode with suite DHKEM(X25519, HKDF-SHA256) `0x0020`, HKDF-SHA256 `0x0001`,
  ChaCha20Poly1305 `0x0003`. Every sealed value names its suite. `info` is `"kith vault v1 "` plus a purpose; the AAD
  binds group, lineage, revision and recipient. X-Wing (`0x647a`) is reserved, not implemented, until its draft is
  final (`e2ee.md` D7, risk 8).
- New §6.6 Encodings: binary `TemporalKey` (version, lineage, revision, the fixed-length ratchet state that `e2ee.md`
  §5.7 counts at 98 bytes, the group as length-prefixed UTF-8) and binary `Sealed` (`kem‖kdf‖aead‖enc‖ct`). JSON forms
  remain for display only.
- New §6.7 History: a lineage's first temporal key may be sealed under the next lineage's key, so a reader added with
  history can walk back (`e2ee.md` §4.6).
- New §6.8 Conformance: `vault.json`.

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
- `derive` also lets Kin derive an epoch's inbound key pair rather than wrap a random one (`e2ee.md` §4.3 level 3);
  which of the two Kin uses is for its format review.
- Vendor `skip_ratchet` 0.3.0 into `vault/ratchet.rs`, keeping its licence notice in `NOTICE` (check it is
  Apache-2.0 compatible). The vectors pin its output, so the copy cannot drift.

**Vectors.** New `spec/test-vectors/vault.json`: ratchet states and `K(l, e)` for fixed seeds at revisions 0, 1,
65,535, 65,536 and the 2^26 limit; `derive` outputs; HPKE known answers for the suite (the base-mode cases of RFC 9180
Appendix A.2 plus Kith's `info` strings, with a fixed ephemeral key); `must_fail` cases: a revision past the gap, wrong
group, lineage or revision in the AAD, an unknown suite id, a truncated `enc`, a re-targeted recipient. Written by
`KITH_WRITE_VECTORS=1 cargo test -p kith-core --test vault_vectors`; run natively and on wasm32 (K2). Kin's Python
reference runs the same file (`e2ee.md` E0 gate).

**Test first.** The RFC 9180 known answers fail against today's seal (its HKDF labels differ), then pass.

**Docs.** Roadmap: drop "The vault uses an HPKE-shaped construction" and "vault" from "no shared vectors yet";
README crates table; the model picture in `spec/README.md`; `CLAUDE.md` vector table.

**In-progress work.** No. **Size** medium. **Depends on** K2.

**Meanwhile.** Kin stores no sealed account data. It can write `docs/FORMAT.md` and `kin-seal` against this spec text
and the RFC 9180 vectors.

### K4. Signed key shares

**Why.** R14, R5, R9. `SealedBox` has no sender authentication, so the server or a stranger can plant a key share. That
is the class of Nextcloud's CVE-2023-28999 (`e2ee.md` §4.2 gap 5, §5.7, §16 K3; roadmap "Smaller protocol points").
R9 says Kith owns sharing (`e2ee.md` D19).

**Spec.** New §6.3.1 Signed shares. A share is a statement `{group, lineage, from_revision, to, by, iat}` plus the
temporal key, signed (§1.3) by an active device of `by` that holds the `session` cap, then sealed with HPKE to the
recipient (sign then encrypt). The recipient is named inside the signature, so a share cannot be re-targeted. The
recipient verifies the signature against `by`'s key log (§1.6) and refuses a device that is revoked in the state it
holds. `to` may be a device `xkey` from a key log or any X25519 key the caller trusts: Kin seals to a person's epoch
inbound key, not to each device (`e2ee.md` D5).

**Code.**
```rust
pub struct ShareStatement { pub group: String, pub lineage: u32, pub from_revision: u64, pub to: String, pub by: String, pub iat: i64 }
pub trait Signer { fn signer_id(&self) -> String; fn sign(&self, msg: &[u8]) -> Result<Sig>; } // LocalSigner; WebCrypto keys
pub fn seal_share(key: &TemporalKey, st: &ShareStatement, by: &dyn Signer, to: &[u8; 32]) -> Result<Vec<u8>>;
pub fn open_share(bytes: &[u8], me: &dyn hpke::X25519Secret, sharer: &KeyState) -> Result<(ShareStatement, TemporalKey)>;
impl GroupKeyring { pub fn share_with(&self, member: &KeyState, by: &dyn Signer, now: i64) -> Result<Vec<Vec<u8>>>; }
```
The signature input is the canonical JSON of the statement with the digest of the key bytes, by Kith's conventions
(`spec/README.md`). The unsigned `share_with` goes (CHANGELOG). Kin's `KeyShare` record (`e2ee.md` §5.7) carries these
bytes as an opaque field (D5).

**Vectors.** A `shares` section in `vault.json`: valid shares, and `must_fail` for unsigned, wrong recipient, signer
not a device, revoked device, tampered ciphertext, a statement for another group or lineage.

**Docs.** Roadmap: drop "the vault's `SealedBox` has no sender authentication"; spec §6.3; CHANGELOG.

**In-progress work.** No. **Size** medium. **Depends on** K3.

**Grants.** `ShareStatement` gains an optional `grant`: the version (operation id) of the object grant the share
delivers keys for (`kith-grants.md` §11.11).

**Meanwhile.** Nothing for stored data. If the owner wants Kith to supply only primitives (question 3), Kin signs its
own §5.7 records with device keys and K4 shrinks to fixing `share_with`.

### K5. Passkey RP ID at the registrable domain; PRF stays with the app

**Why.** R14, R15, and the hosted-first decision. To re-enter a sealed account on a new browser or installed app,
Kin's own origin runs a WebAuthn ceremony with the PRF extension, using the passkey the hub registered. An RP ID never
changes after the first passkey. Tested: a passkey made at `id.example.test` with RP ID `example.test` gives the same
PRF output at `app.example.test` in Chrome and Safari, and opaque origins are refused (`gap-2` §0.1 question 5, P2,
P3; `critique.md` C11, F5; `e2ee.md` §10.4, K11; `offline.md` D7).

**In Kith.** Configuration already allows it (`HubConfig.rp_id` and `origins` are public; `--rp-id`, `--origin`).
This change documents and checks it.
- Spec §7.9 "RP id": run the hub at `id.<domain>` with `--rp-id <domain>` so apps on `<domain>` and its subdomains
  can use the same passkeys. List an app origin with `--origin` only when the hub should accept its assertions (K6,
  K14). Every host under the RP id can ask for assertions, so every one must serve only code the operator trusts
  (`gap-2` P3, P4).
- Spec §2.4: a hub's pages MUST NOT request the `prf` or `hmac-secret` extension. The output is a secret of the app
  that runs the ceremony; Kin derives a re-entry key from it (`gap-2` §7.2).
- `Hub::open` (`crates/kith-hub/src/lib.rs`) refuses an `rp_id` that is neither the issuer's host nor a parent domain
  of it on a label boundary, and an origin whose host is outside the `rp_id`, naming both in the error.

**Tests first** (`crates/kith-hub/tests/signup.rs`): a hub at `https://id.example.test` with `rp_id = example.test`
signs up and signs in a software passkey; an assertion whose origin is `https://app.example.test` is accepted only
when that origin is listed; `rp_id = other.test` fails `Hub::open`.

**Docs.** Roadmap "What works" (OpenID Connect); README usage block (`kith hub serve --issuer https://id.example.com
--rp-id example.com`).

**In-progress work.** No. The phone sign-in (§7.14) runs on the hub's origin and is not affected.

**Size** small. **Depends on** K1.

**Tenant hubs.** Each tenant hub sets `rp_id` to the tenant's registrable domain, so Kin on the tenant's own domain gets
PRF from the same passkeys. The root hub's existing passkeys are bound to `accounts.cartercole.net`; new ones should be
bound to `cartercole.net` so Kin's hosted origin (`mail.` or `apps.cartercole.net`) can use them (`kith-grants.md`
§11.16).

**Meanwhile.** Set it by hand; the one hard rule is to set `rp_id` before the first real passkey. Kin gets PRF with
its own `credentials.get` after the hub sign-in: two gestures on a new browser (K14 removes one).

### K6. Add and remove a device from an app's origin

**Why.** R14, R15, R16. Each browser profile, and on iOS each installed web app, is its own storage container and so
its own Kith device, holding a non-extractable Ed25519 key and an X25519 `xkey` that the account ring is sealed to
(`e2ee.md` §10.4; `gap-2` §0.1 question 1, P1; `offline.md` D7). Browser passkey devices get `xkey: None`
(`hub/signup.rs:225`, `hub/join.rs:362`). A lost browser must be revocable, and the account page cannot remove a device
(roadmap "Browser accounts"; `e2ee.md` §16 K4; `kith.md` R10).

**Today.** `POST /v1/join {device: {key, xkey, name, kind: "software", aal: 1}}` exists, but a hub session must claim
the request on the hub's origin, approval happens on the hub's page, `/v1/*` answers no CORS, and there is no request
for `revoke_device`.

**Spec §7.13.**
- `POST /v1/join` takes an optional `did`. With it the hub builds the event at once (`waiting_for_approval`) and no
  claim is needed: the manage signers' approvals are what authorize. Optional `caps`, a subset of `["session",
  "alias"]`.
- New §7.13.1 Removing a device: `POST /v1/join/revoke {did, device_id, reason?}` opens a request for `revoke_device`,
  approved by the manage policy or signed by the device itself (the key-log rule, `core/kel.rs:417-421`), through the
  same `GET /v1/join/{id}`, `approve` and `pop` routes.
- §7.1.1: these routes answer CORS for the origins of registered redirect URIs, without credentials; `GET
  /v1/kel/{did}` answers any origin, as JWKS does (a key log is public).
- Security note: an origin in `cfg.origins` can obtain passkey assertions, so listing it trusts it to approve
  key-log changes.

**Code.** `crates/kith-hub/src/join.rs` (request kinds add and revoke; `did` on start); `cors.rs` (path prefixes, not
only exact paths); the route table in `lib.rs` and its crate doc table. The account page (`/whoami`) gets a "Remove"
button per device on the same request, which closes the roadmap gap.

**Tests first** (`crates/kith-hub/tests/join.rs`): a software device with an `xkey` joins with `did` given and one
soft-passkey approval whose origin is a listed app origin; the same is refused for an unlisted origin; a revoke request
removes a device and the next sign-in with it fails; a CORS preflight from a redirect-URI origin gets 204, from any
other 403.

**Docs.** Roadmap "Browser accounts" and "Joining devices"; README usage; spec §7.15 list.

**In-progress work.** Partly: its `cors.rs` is the mechanism to extend. Software joins with an `xkey` are in v0.3.0.

**Size** medium. **Depends on** K1, K5.

**Meanwhile** (works on v0.3.0, costs a page hop). Kin's server opens the join for the browser's WebCrypto key and
`xkey`, sends the user to the hub's `/join/{id}` page to claim and approve with the passkey, then posts the proof of
possession signed by the new key. For a lost device, Kin refuses tokens whose `dev` names it and starts a new lineage.

### K7. Resource-server conveniences in `kith-core`

**Why.** R5, R9, R10, R19. Kin evaluates grants (K22) once per container and confirms pages of rows.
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

**Meanwhile.** `Engine::with_policy_set` for named reasons, Kin's own claims mapping (`kith.md` §2.3), one decision per
container.

### K8. Limits and invitation tickets for a public hub

**Why.** The hosted-first decision; R12. `PUT /v1/kel`, `PUT /v1/blocks` and `GET /v1/hub` have no limits and
re-verify whole logs for anyone; sign-up is open to all or off (`kith.md` §2.6, §5.3, §9.1 items 4 and 9, R9; roadmap
"Hub exposure"; `cloud.md` abuse table).

**In Kith.** Per-address limits and body-size caps on those routes, and bounded in-memory maps (spec §7.9). Sign-up
by ticket: `HubConfig.signup` becomes `Open | Tickets | Off`; `POST /v1/admin/signup-tickets {ttl, note}` returns a
single-use ticket, stored hashed; `/signup?ticket=…` (spec §7.11, §7.10 table). Tests in `tests/signup.rs` and a new
`tests/limits.rs`. Docs: roadmap "Hub exposure", "Browser accounts"; README (`--signup tickets`).

**In-progress work.** Partly: IPv6 counted by /64 and CloudFront's viewer address make per-visitor limits work.

**Size** medium. **Depends on** K1.

**Meanwhile.** A rate-limit and body-size layer in front of the hub; Kin gates accounts, not identities (`kith.md`
§2.6).

### K9. Browser recovery and device removal on the account page

**Why.** The owner's recovery decision; R14. A browser identity's only manage key is one passkey and "there is no
recovery from a browser" (roadmap; spec §7.11 "Limits"; `kith.md` §9.1 item 9, R10). For a sealed account, Kith's
recovery key gets the identity back and Kin's recovery kit gets the data back (`e2ee.md` §4.7); both are needed.

**In Kith.** A `/recover` page: load the recovery key file or words (the §7.11 derivation), make a new passkey, sign
the `rotate` with the recovery key in the browser, `PUT /v1/kel`. After sign-up, offer a second device (§7.13
invite). Spec new §7.16 Recovering in a browser; §7.15 list. Tests in `tests/signup.rs` with software keys, and
`scripts/signup-demo.sh` in headless Chrome. Docs: roadmap "Browser accounts"; README.

**In-progress work.** No. **Size** medium. **Depends on** K6 (shares its request code).

**Meanwhile.** Kin binds accounts to DIDs by row, so an operator or tenant admin can rebind a mailbox to a new
identity, and the recovery kit opens the data (`kith.md` §8.2; `e2ee.md` §4.7).

### K10. A Kith hub container image

**Why.** R11, R12; `cloud.md` I8 ("before the first production release"); `conventions.md` D17; `critique.md` C1.

**In Kith.** `packaging/docker/Dockerfile` (glibc build, `distroless/cc-debian13:nonroot`, `critique.md` C2), a `/data`
volume, `KITH_*` variables for every `kith hub serve` flag, and a release job pushing `ghcr.io/cartercole/kith:X.Y.Z`
for amd64 and arm64, referenced by digest. Spec §7.9; README "Running with Docker".

**In-progress work.** No. **Size** small–medium. **Depends on** K1.

**Meanwhile.** Kin's `embedded-hub` feature serves the hub on `id.<domain>` by host routing; deployments are labelled
preview (`critique.md` C1).

### K11. `kith-graphql` for Rust, and GraphQL vectors

**Why.** R19, R9. A Rust middleware (an async-graphql `Extension` for root fields, guards for `@auth` fields, row
helpers, a start-up schema check, deny on Cedar errors) exists as Kin's experiment and passes Kith's seven JS GraphQL
tests; no shared vector pins GraphQL behaviour (`api.md` A5, A6, §2.2–2.4, §2.7).

**In Kith.** `crates/kith-graphql` (async-graphql 7.2.1); `spec/test-vectors/graphql.json` from the seven JS cases plus
interfaces and unions, subscriptions, and errors as deny; JS and Python fixed to fail closed on evaluation errors
(`packages/js/src/graphql.ts:120-123`), to row-check interfaces and unions, and to wrap `subscribe`. Spec §4.5 (the Rust
row; "errors deny" normative); `CLAUDE.md` vector table; README crates table.

**In-progress work.** No. **Size** medium. **Depends on** K7. **Disputed** (D8).

**Meanwhile.** Not needed until Kin builds its GraphQL surface.

### K12. Hub state in Postgres

**Why.** R20, R21, R12, and the hosted-first decision, which prioritises serverless modes. One SQLite connection
behind a mutex, every key log in memory and re-verified at start, and in-memory challenges, sign-ups and joins mean
one hub instance, no failover and no Lambda (`kith.md` §5.1, §9.1 item 3, R11; `hosting.md` K1; `cloud.md` K1;
`critique.md` C1, X4).

**In Kith.** `trait HubStore` over everything `Store` holds plus key logs, handles and in-flight flows; `SqliteStore`
and a `PgStore` behind a `postgres` feature (sqlx, as Kin uses); key logs through a bounded cache; hub keys from files
or the environment; fallible locks instead of `.unwrap()`. Spec §7.9. The hub's tests run against both stores in CI.

**In-progress work.** No; its phone handoffs add one more in-memory map to move.

**Grants.** Grant logs live in the hub's store (K22) at hosted scale, and a tenant's hub is on that tenant's critical
path. Phase 1: the `HubStore` trait with the grant and charter tables (`GrantStore`, `kith-grants.md` §11.15), on SQLite
and Postgres. Phase 2, before public launch: the rest of the hub's state, so a hosted hub runs as more than one
instance.

**Size** large. **Depends on** K1 for the phase 1 part, and K8 for the rest. **Timing** settled by grants (D9).

**Meanwhile.** One hub per deployment, on the box or the edge instance (`hosting.md` §8.6), in every backup.

### K13. Runtime client administration

**Why.** Hosted-first decision. Clients are fixed at `Hub::open` (`Store::put_client` is `pub(crate)`), a registered
client cannot choose its audience, and per-tenant webmail origins each need a redirect URI (`kith.md` §5.1, §4.4 h;
`critique.md` C11).

**In Kith.** The §7.2.1 draft made real: `POST /v1/admin/clients` under a chosen id; `PATCH` for redirect URIs,
audience (from a configured list) and `min_aal`; the request queue. Spec §7.2.1 from draft to normative, §7.10 table;
tests in `tests/oidc.rs`.

**In-progress work.** Partly: the admin API now needs AAL2. **Size** medium. **Depends on** K1.

**Tenant hubs.** Kin is an OIDC client of every tenant hub, with redirect URIs on the tenant's own domains; a tenant
hub registers it when chartered.

**Meanwhile.** One Kin client with one callback origin; Kin hands the session on to tenant subdomains itself.

### K14. Sign-in ceremony on the app's origin

**Why.** R15, R14. A standalone iOS web app that navigates to `id.<domain>` may open an in-app browser and not come
back (`offline.md` risk 8; `gap-2` risk 5). Signing in at the app's origin also returns PRF in the same gesture
(`gap-2` P3 variant and its owner question 4).

**In Kith.** A username-less `POST /v1/auth/challenge` (no `did`); a token-endpoint grant for confidential clients,
`urn:kith:params:oauth:grant-type:webauthn` with `{challenge_id, did or handle, webauthn}`, returning ID, access and
refresh tokens as the code grant does; origin patterns (`https://*.<rp_id>`) for tenant subdomains. Spec §2.3, §7.5;
tests in `tests/oidc.rs`.

**In-progress work.** No. **Size** medium. **Depends on** K5, K13.

**Meanwhile.** Sign in at the hub, then one `credentials.get` at Kin's origin for PRF.

### K15. Resource parents, entity references, schemas, partial evaluation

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

### K16. Organisation hooks for sealed data

**Why.** R14 (org hooks): `e2ee.md` §5.10, §8.4, §16 K8–K10.

**In Kith.** An optional `settings` member in the `policy_root` block, mapping app ids to settings-block CIDs (§8.3,
§8.6; a `policy-dag.json` case). §6.4: a hub never stewards a ring of a sealed org; steward agents are listed readers
(`e2ee.md` §4.8). §1.3.3: an `agent` or `hardware` device whose `xkey` lives in an HSM or is split by threshold.

**In-progress work.** Partly: `agent` devices are the kind the org reader agent uses. **Size** medium. **Depends on**
K3, K4.

**Meanwhile.** Org settings in Kin's database, unsigned. Orgs are M2.

### K17. Delegated administration (spec §10)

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

**Why.** R12, R7. RUSTSEC-2026-0387 (`crypto-bigint` 0.5.5 through `p256`/`k256` 0.13) and RUSTSEC-2023-0071 (`rsa`
0.9, patched in 0.10.0); one copy of each crypto crate in Kin's WASM bundle (`e2ee.md` §16 K12; `kith.md` R20, §9.1
item 14; roadmap "Dependencies").

**In Kith.** `p256`/`k256` 0.14, `crypto-bigint` 0.7.6+, `rsa` 0.10, `ed25519-dalek`/`x25519-dalek` 3,
`chacha20poly1305` 0.11, `sha2` 0.11, `rand` 0.10, and `reqwest` 0.13 alongside. Every vector passes unchanged.

**In-progress work.** No. **Size** large. **Depends on** K2–K4. **Disputed** (D6).

**Meanwhile.** Kin's crypto crates use Kith's generation, so the bundle holds one copy; `EdDSA` ID tokens keep the hub
from RSA-signing for Kin.

### K20. Hub page theming and translation

**Why.** R10 ("skinnable"). Pages are compiled in and only the brand name changes (`kith.md` §5.1, R18).
**In Kith.** CSS variables and a logo from configuration; strings in locale files (spec §7.4, §7.9). **Size** medium.
**Meanwhile.** The brand name only.

### K21. DNS names for hosted domains

**Why.** R2. `_kith` is not in IANA's underscore registry; DNS answers are not DNSSEC-validated; a `mailto:` alias
resolves only through the customer's own WebFinger (`kith.md` §8.2, §8.3, R15; `dns.md` §4.2 and its follow-up).
**In Kith.** Register `_kith` (RFC 8552) once the name is final; optional DNSSEC validation in the resolver; a pointer
from `_kith.<domain>` to a WebFinger host or a vouching org (spec §5.1.1). **Size** medium.
**Meanwhile.** Kin's `_kin-challenge` token by default; the Kith back-link as an alternative proof (`dns.md`).

### K22. Object grants: grant log, operations, replica and evaluator (spec §11)

**Why.** The owner's decision: Kith is the single source of who may do what on each object (R5, R9). Today
`Engine::authorize` gives resources no parents, there is no grant store, delegations last at most 24 hours, and §10 is
a draft (`kith.md` §3.3, §4.1, §4.4).

**In Kith.** `kith-grants.md` becomes `spec/11-object-grants.md`. Phase 1 builds its M1 subset (§11.18): nodes
`Tenant`, `Account`, `Mailbox`, `Identity`; subjects `did` and `set`; conditions `exp` and `min_aal`; operations
`node.create`, `node.delete`, `grant.put`, `grant.revoke`, `keys.attach`, `node.rekeyed`, each signed by its actor's
device or by a chartered submitter; the hash-chained grant log signed by a `sequence` device, with §8.8 heartbeats;
the rights profile `kith-rights/jmap-1` (Mailbox) plus Kin's `Identity` extension.
- `kith-core`, feature `grants`: `SignedOp`, `Entry`, `Replica` (apply, check, effective, reverse index),
  `authorize` and `authorize_many` over two engines (the audience's policies with the `kith:grant` permit, and the
  tenant's forbids), `context.grant` reserved like `context.kith`.
- `kith-hub`: `GrantStore` on K12's trait; `POST /v1/grants/{org}/ops`, `GET /v1/grants/{org}`, `…/events`,
  `…/heartbeat`, `…/history`; the hub runs `Replica::check` before it sequences.
- CLI: `kith grants log|show|history <org>`, for operators and audits.

Later (M4, files): `node.move`, boundaries, flags, links, checkpoints and slices with proofs, FileNode, Calendar and
AddressBook rights.

**Vectors.** New `spec/test-vectors/grants.json` (`kith-grants.md` §11.19), Rust first; JS and Python per question 5.

**Test first.** A shared mailbox: Carter grants Ada `editor`; Ada's `Email.get` is allowed, Bob's denied; after
`grant.revoke` Ada is denied once the entry is applied, and a follower that misses the entry is `behind` and denies.

**Size** large. **Depends on** K7, K12 (store trait), K15 (parents), K23.

**Meanwhile.** Nothing: Kin stores no share rows. Until K22 lands, Kin's sharing is off.

### K23. Hub charters: tenant hubs certified by a root

**Why.** The owner's decision: customers use their own domains and run their own hubs, which the CarterTech account
signs; Kin trusts any hub the root has signed. Today a resource server trusts one issuer by its JWKS over TLS.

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

**Meanwhile.** None worth building: Kin trusts the root hub alone.

### K24. Verifying many hubs in `kith-core`, and a Rust feed follower

**Why.** Kin serves many tenants and must verify tokens and follow revocation chains, policy roots and grant logs from
hubs it has never seen, with no network call per request (`kith-grants.md` §11.2.3, §11.10). The Rust `HubFeed` was in
K17.

**In Kith.** `kith_core::hubs::HubSet` without I/O (charters from the root's slice, org key states, one revocation
follower per org, `verify_access_token` by §11.2.3), and a new `kith-feed` crate on `reqwest`: KEL and block fetching,
event streams with catch-up and reconnects, one multiplexed stream per many-org hub, all verified before they reach a
`Follower` or a `Replica`. Builds for wasm32 without `kith-feed` (K2).

**Vectors.** `hubs.json`; a feed test against a live hub in `crates/kith-hub/tests/`.

**Size** medium. **Depends on** K2, K23.

**Meanwhile.** None.

### K25. Many tenant hubs in one hub process

**Why.** If CarterTech hosts tenant hubs on the tenants' domains (`kith-grants.md` question 1), one process per tenant
does not scale past a handful. Today a hub has one issuer, one RP ID and one `policy_org`.

**In Kith.** Virtual hubs: issuer, RP ID, keys, clients and org chosen by `Host`, sharing one Postgres (K12) and one
process; `GET /v1/grants/events?orgs=…` and the revocation equivalent multiplexed. Spec §7.9.

**Size** large. **Depends on** K12, K23.

**Meanwhile.** One hub container per tenant (K10), each with its own store.

---

## Build order

**Phase 1: Kin's first milestone cannot start without these.** M1 is a hosted, sealed-by-default mail service with
passkey sign-in, shared mailboxes and send-as delegation, on tenant hubs certified by the CarterTech root. Sealing needs
the format frozen and running in the browser before the first account stores data; sharing needs Kith's grants, since
the owner decided Kith stores them and Kin stores no share rows.

1. **K1** release 0.4.0. The owner commits the in-progress work; everything below branches from that commit. The owner
   also switches the root hub to org mode (K23's prerequisite).
2. **K5** RP ID and PRF rules, in parallel with K2. The RP ID decision must be taken before the first real passkey,
   because it can never change.
3. **K2** wasm32 build and key-log vectors.
4. **K3** vault format v1, then **K4** signed shares (with the `grant` member).
5. **K7** batch authorisation and claims mapping, then **K15** parents only.
6. **K23** charters, in parallel with step 5, then **K24** `HubSet` and `kith-feed`.
7. **K12** store trait with grant and charter tables, SQLite and Postgres, in parallel with K23.
8. **K22** object grants, M1 subset, once K7, K15 (parents), K12 (trait) and K23 are in.

Gate for leaving phase 1: `kel.json` and `vault.json` pass natively and on wasm32, and Kin's Python reference agrees on
`vault.json`; `grants.json` and `hubs.json` pass in Rust; a test tenant hub chartered by a test root serves a shared
mailbox and send-as through the evaluator, and a revocation is honoured no longer than `max_staleness`.

Phase 1 roughly doubles in size with K22 to K24 and the moved parts of K7, K12 and K15.

**Phase 2: during M1, before public launch.** K6 as Kin's engine worker starts. K8 and K10 before the hosted service is
open to the public (K10 also before the first external tenant hub), the rest of K12 so hosted hubs run on more than one
instance, K13 so tenant hubs register Kin's client, and K9 before general availability, since losing a single passkey
is the main account risk. K25 before more than a handful of hosted tenant hubs.

**Phase 3: M2 (organisations, cluster).** K16, then K17 (set grants, delegated chartering).

**Phase 4: when an app needs it.** K11 before Kin's GraphQL surface; K14 when installed iOS apps ship; the rest of K15
(entity references, schemas, partial evaluation) and K22's file parts before Drive (M4); the `home` event (K23) before
cross-tenant guests; K18 for third-party clients and agents; K19 after phase 1; K20; K21. Dependencies are in the
summary table.

## Where the reports disagree

| # | Items | Disagreement | Recommendation |
|---|-------|--------------|----------------|
| D1 | K2–K4 | `kith.md` §4.6 says "No E2EE in v1"; `e2ee.md` D27 and `critique.md` C13 put sealing in M1 | Settled by the owner: sealed by default. K2–K4 are in phase 1 |
| D2 | K2 | `e2ee.md` K1 asks for a separate `no_std` crate; `kith.md` R16 asks for cargo features | Cargo features on `kith-core`. Smaller change, same module paths; `wasm32-unknown-unknown` has `std`; `kith.md` §1.4 showed the crate compiles for wasm32 once `getrandom` has `js`, and only the clock traps. Split later if size demands it |
| D3 | K5, K6 | `e2ee.md` §10.4 and K4 put a PRF-derived `xkey` on the passkey device in the key log; `gap-2` P2 and `offline.md` D7 have PRF wrap a re-entry key that Kin stores, with the account ring sealed to its public half | `gap-2`. No key-log change: no event updates a device, so adding an `xkey` later would mean revoking and re-adding the passkey; it also works for passkeys whose PRF support is unknown. Kith's part shrinks to K5's rule and K6's software devices |
| D4 | K5 | `e2ee.md` K11 needs WebAuthn related origins or a separate Kin "vault passkey"; `critique.md` F5 and `gap-2` (tested) need neither when the RP ID is the registrable domain | F5. Related origins also made offline PRF depend on Chrome's HTTP cache (`gap-2` P3) |
| D5 | K4 | `e2ee.md` §5.7 puts key shares inside Kin's CBOR records; `e2ee.md` D19 and R9 say Kith owns sharing; `e2ee.md` risk 1 lets Kin use only Kith's ratchet, key log and policy root | Kith defines the signed share with its canonical-JSON signature; Kin's record embeds the bytes. Owner question 3 |
| D6 | K19 | `e2ee.md` puts the RustCrypto upgrade (its K12) in phase E0 | After phase 1. It churns every crypto API; the wasm build only verifies P-256 signatures, and Kin avoids the hub's RSA path with EdDSA ID tokens |
| D7 | K10 | `kith.md` decision 8 embeds the hub; `cloud.md` and `conventions.md` D17 want its own container | `critique.md` C1: embedded on `id.<domain>` until K10 ships, its own container after |
| D8 | K11 | `api.md` §2.7 builds `kith-graphql` in Kin first and moves it to Kith before Kin's first public release | Build it in Kith, as the owner asked, but after phase 1 |
| D9 | K12 | `hosting.md` wants serverless and a hub without local state; `critique.md` C16 puts serverless after the box and the cluster | Settled by grants: the store trait and grant tables are phase 1, the rest of the hub's state phase 2 |
| D10 | K17 | `requirements.md` records §10 as moving into phase 1 with the grant store | Keep §10 in phase 3. Tenants are their own orgs (K23) and managers are object grants (K22), so M1 needs only §10's follower code, now in K24 (`kith-grants.md` question 7) |
| D11 | K15, K22 | `product.md` §7.2 and `kith.md` §4.4 c make parent folders entity parents supplied by Kin; the owner's decision puts who may do what in Kith | Kith's grant log holds every node and its parent; Kin holds only items and their containers (`kith-grants.md` §11.1) |

## Questions only the owner can answer

1. Tag 0.4.0 right after committing the in-progress work, with one worktree and branch per K item cut from that
   commit?
2. May the vault break its format and API (RFC 9180 HPKE replaces `SealedBox`; `share_with` signs; a revision becomes
   an epoch)? Does anything besides Kin depend on it? `e2ee.md` D5 says `drive-mind` seals with `share_with`.
3. Should Kith own the signed share that Kin embeds (recommended), or supply only primitives and let Kin sign its own
   records?
4. Cargo features on `kith-core` (recommended) or a separate vault crate? Will Kith be published to crates.io (the name
   `kith` is taken there)? Is the GitHub repository public, so Kin's CI can fetch it by git?
5. Must the new behaviour reach JS and Python too, or may the vault and the batch API stay Rust-only with shared
   vectors, as the vault is today?
6. Is it acceptable that an app origin listed in `cfg.origins` can approve key-log changes with the user's passkey
   (K6)? And which registrable domain is the hosted hub's RP ID? That needs the final product domain.
7. Is serverless hosting wanted at launch? The grant store already puts K12's trait and Postgres tables on M1's
   critical path; serverless would add the rest of K12.
8. Open, ticket-only or closed sign-up on the hosted hub (K8)?
9. Will the roadmap's open questions (a did:webvh profile; the name "Kith") be decided before Kin stores DIDs and
   customers put `_kith` records in their zones?
10. Answered: Kith stores the grants. The questions the grant design raises are `kith-grants.md` §11.19: who runs
    tenant hubs (K25), who signs charters, a `home` event in KELs, submitted operations, the revocation bound,
    cross-tenant sharing, §10's timing (D10), and the hosted origin's name.

## Mapping from the research reports' numbering

| Report | Their id → this plan |
|--------|----------------------|
| `e2ee.md` §16 | K1→K2; K2→K3; K3→K4; K4→K6 (and D3); K5, K6, K7→K3; K8, K9, K10→K16; K11→K5, K14; K12→K19 |
| `kith.md` §9.2 | R1→K1; R2, R5, R13→K15; R3, R4→K7; R6→K13, K18; R7, R8, R14→K18; R9→K8; R10→K6, K9; R11→K12; R12, R19→K17; R15→K21; R16→K2; R17→K3, K4, K6; R18→K20; R20→K19 |
| others | `hosting.md`/`cloud.md` risk K1→K12; `cloud.md` I8→K10; `api.md` A5, A6→K11; `gap-2` P2, P3, question 4→K5, K14 |
| `kith-grants.md` | §11.1 to §11.15→K22; §11.2→K23; §11.2.3, §11.10 (following many hubs)→K24; hosted tenant hubs→K25; §11.11→K4's `grant` member; §11.16→K5 |
