# Kith integration recipe for Kin

Research date: 2026-11-22. Subject: Kith **v0.3.0** (tag `v0.3.0` = commit `ff34a0039ca7279b090c7c208d262da977f8bb46`, released 2026-11-11), read from a local clone of the tag, plus the uncommitted working tree of the main checkout (read-only, via `git diff`) and `cartertech-root`.

Legend used on every important claim:

- **[V]** verified in this session: I read the cited file at the tag, ran the experiment described, or fetched the cited URL.
- **[R]** recalled from training, not re-verified.
- **[P]** proposal or inference of mine.

File references are `path:line` at tag v0.3.0. `core/` = `crates/kith-core/src/`, `hub/` = `crates/kith-hub/src/`, `cli/` = `crates/kith-cli/src/`. Four hub files (`lib.rs`, `oidc.rs`, `admin.rs`, `store.rs`) are modified in the main checkout's working tree, so line numbers there differ.

Everything I compiled or ran used a clone of the tag in my scratch area with its own `CARGO_HOME` and target directories. Toolchain: rustc 1.96.0, Apple M4 Max. Experiment sources are listed in Appendix A.

---

## 0. Verdict

Kith v0.3.0 can be Kin's only **identity, authentication, token and policy-evaluation** layer today. It cannot yet be the place where **runtime grants live**: per-object sharing, object hierarchy and delegated (tenant) administration are either explicitly "not covered" or draft in the spec (§9.10, §10) and absent from the code. The integration that works with the released code, and that follows how Kith is designed, is:

| Concern | Lives in | Mechanism |
|---|---|---|
| Who a request is, how strongly they signed in | Kith hub | RFC 9068-profile access token: `sub`, `aal`, `amr`, `dev`, `act`, `cap` |
| Org-level groups and roles (operator, staff) | Kith bundle or org policy DAG | `groups`, `roles` claims, computed by the hub at issue time |
| What an owner, reader, writer, tenant admin, delegate may do | Kith (Cedar policies, static, shipped with Kin) | `kith_core::authz::Engine::authorize` |
| Who owns what, who shared what with whom, folder tree, tenant membership, address ownership | Kin's Postgres | rows turned into **resource attributes and request context** at decision time |
| Short-lived "act as me" for agents | Kith delegation JWT → `act` + `cap` | RFC 8693 exchange at the hub, at most 24 h |
| Device loss, sign-out | Kith KEL + hub | refresh and SSO die at once; access tokens within 15 min |

### Decision table

| # | Decision | Recommendation | Strongest alternative, and why it loses | Confidence |
|---|---|---|---|---|
| 1 | How to depend on Kith | Git dependency pinned by `rev` (the tag's commit) on `kith-core`; `kith-hub` only behind an `embedded-hub` cargo feature of the server binary | Vendoring or a submodule path dependency: more update friction, no gain. crates.io is not an option: nothing is published (§1) | high |
| 2 | Which Kith version | Ask for a tagged release that contains the unreleased fix "a one-time code alone no longer signs in" and CORS; until then pin v0.3.0 and apply the two mitigations in §9.1 | Depending on the uncommitted working tree: not reproducible | medium |
| 3 | Audience | One audience per **deployment** for the whole suite (default `api://kin`, configurable, unique per deployment). Separate apps by action names and scopes | One audience per app: JMAP is one endpoint and one session; a Kith OIDC client has exactly one audience; there is no RFC 8707 `resource` parameter and no token-for-token exchange (§2.4) | high |
| 4 | Mechanism for user-created shares | App-side share rows passed to Cedar as attributes under static Kith policies | Org bundle updates (signed ceremony, eventual, cached 15 min in tokens, public DAG) and delegation tokens (24 h cap, "act as" semantics, not audience-bound): both are the wrong tool (§4.1) | high |
| 5 | Encoding of shares for Cedar | Strings only: `resource.ownerId`, `resource.acl.<right>: Set<String>` on the resource; Kin's facts about the caller in `context.caller` (`did`, `subjects`, `adminOf`, `kind`) | Entity references (`{"__entity": …}`): work in v0.3.0 Rust (I ran them) but are nowhere in Kith's spec or vectors, cost 6× more per element, and §9.7's projection as drafted would not keep them | medium |
| 6 | Folder hierarchy | Closure table in Postgres; flatten the effective ACL (inheritance and overrides) in SQL; pass the result as attributes | `resource in Folder::"x"`: `Engine::authorize` gives resources no parents, so it is never true (I ran it; spec §9.10 says the same). Needs a Kith change first | high |
| 7 | Granularity of checks | One decision per container (Mailbox, Calendar, AddressBook, Node) per JMAP method call; SQL filters for rows; a batch evaluator for pages | Per-row `Engine::authorize` in a loop: 30 to 70 µs per call measured, and 1.6 µs more per group or role in the engine's bundle | high |
| 8 | Hub placement | Embedded as a library for the demo and the all-in-one image; an external hub for production. Same code path either way (OIDC over HTTP) | Always a sidecar `kith hub serve`: needs a supervisor, two ports or an in-container proxy, a generated `clients.json`; keeps dependency isolation, which the cargo feature also gives | medium |
| 9 | Browser sign-in for the Rust/WASM app | Backend-for-frontend: Kin's server is the OIDC client (code + PKCE), keeps tokens server-side, gives the browser a `HttpOnly` session cookie | SPA as a public OAuth client: v0.3.0 has no CORS on `/oauth/token` (405 on preflight, measured), no DPoP, refresh tokens with no lifetime cap; RFC 10017 (BCP 212) "strongly recommends" BFF for apps that handle personal data | high |
| 10 | Test tokens | `HubSigner::generate()` as a test issuer (0.01 s per test); an in-process `Hub` only for end-to-end tests | Always an in-process hub: 1 to 2 s per `Hub::open` in debug builds (RSA key generation) | high |
| 11 | Mail address ↔ identity | Kin is the authority for addresses in domains it hosts (address table → principal). `alias_link` + WebFinger is an optional, user-initiated public proof. Verified contacts only for external addresses | Verified contact as the binding: circular for a mailbox Kin itself hosts, one holder per address (wrong for shared addresses) | high |
| 12 | Domain verification record | Kin's own random-token TXT by default; a Kith back-link (`_kith.<domain>` TXT naming the tenant's org DID, plus the KEL link) accepted as an equivalent proof | Kith back-link as the only proof: forces every tenant to keep an org identity's keys alive for no v1 benefit (§8.3) | medium |

---

## 1. Dependency

### 1.1 What exists

| Fact | Source |
|---|---|
| Workspace members: `kith-core`, `kith-hub`, `kith-cli` (binary `kith`). Version 0.3.0, `edition = "2021"`, `license = "Apache-2.0"` | `Cargo.toml:1-8` [V] |
| No `rust-version`, no `rust-toolchain` file. CI uses `stable` | `Cargo.toml`, `.github/workflows/ci.yml` [V] |
| No `publish`, `repository` or `readme` keys. The release workflow builds archives and a Homebrew formula only; there is no `cargo publish` step | `.github/workflows/release.yml` [V] |
| `kith-core`, `kith-hub`, `kith-cli` do not exist on crates.io | `https://crates.io/api/v1/crates/kith-core` etc. → "crate does not exist", 2026-11-22 [V] |
| The name `kith` on crates.io belongs to an unrelated crate ("A TUI for accessing Teleport databases", 0.1.4, 2025-05-19) | `https://crates.io/api/v1/crates/kith` [V] |
| `kith-core` has no cargo features. `kith-hub` has one, `aws` (SES and SMS delivery for verified contacts) | `crates/kith-core/Cargo.toml`, `crates/kith-hub/Cargo.toml` [V] |
| Normal dependency closure: 150 crates for `kith-core`, 249 for `kith-hub` | `cargo tree -e normal --prefix none` on the tag [V] |

I did not query GitHub for the repository's visibility (outbound requests must not carry the owner's name). The local remote is `git@github.com:CarterCole/kith.git`, and the release workflow says the release "has to be on a public repository" for Homebrew. **Assumption:** the repository is public and reachable by a git dependency from CI.

### 1.2 Recipe

```toml
# Kin workspace Cargo.toml
[workspace.dependencies]
kith-core = { git = "https://github.com/CarterCole/kith", rev = "ff34a0039ca7279b090c7c208d262da977f8bb46" } # v0.3.0
kith-hub  = { git = "https://github.com/CarterCole/kith", rev = "ff34a0039ca7279b090c7c208d262da977f8bb46" }
cedar-policy = "=4.13.0"   # what Kith 0.3.0 locked and ran its vectors against
axum = "0.8"
tokio = { version = "1", features = ["full"] }

# Kith's own workspace sets these; profile overrides do not reach dependents.
[profile.dev.package.num-bigint-dig]
opt-level = 3
[profile.dev.package.rsa]
opt-level = 3
[profile.dev.package.sha2]
opt-level = 3
[profile.dev.package.hmac]
opt-level = 3
```

```toml
# kin-server/Cargo.toml
[features]
default = ["embedded-hub"]
embedded-hub = ["dep:kith-hub"]
[dependencies]
kith-core.workspace = true
kith-hub = { workspace = true, optional = true }
```

A git dependency by tag works: I built a separate workspace against `git = "file://…/kith-v0.3.0", tag = "v0.3.0"`; cargo resolved `kith-core v0.3.0 (…?tag=v0.3.0#ff34a003)` and workspace inheritance (`version.workspace`, `*.workspace = true` dependencies) resolved correctly [V]. Use `rev` in the manifest because tags can move; `Cargo.lock` pins the commit either way.

Kith's `Cargo.lock` is ignored by dependents. A fresh resolve of `cedar-policy = "4.13"` picks 4.15.0 today.

### 1.3 Dependencies to align with

Latest versions fetched from the crates.io API on 2026-11-22 [V].

| Crate | Kith requirement | Locked in v0.3.0 | Latest | Crosses Kith's public API? | What Kin must do |
|---|---|---|---|---|---|
| `cedar-policy` | `"4.13"`, default features (`ipaddr`, `decimal`, `datetime`) | 4.13.0 | 4.15.0 (2026-11-16), MSRV 1.89 | Yes: `Engine::with_policy_set(Bundle, PolicySet)` (`core/authz.rs:210`) | Exactly one 4.x in the graph. Pin `=4.13.0`, or run Kith's `spec/test-vectors/authz.json` in Kin's CI against whatever resolves |
| `axum` | `"0.8"` | 0.8.9 | 0.8.9 | Yes: `kith_hub::router(Arc<Hub>) -> axum::Router` (`hub/lib.rs:1366`) | axum 0.8 in the crate that embeds the hub |
| `tokio` | `"1"`, `full` | 1.54.1 | 1.54.1 | Hub handlers call `tokio::spawn` (`hub/oidc.rs:1356`) | A tokio runtime |
| `reqwest` | `"0.12"`, `rustls-tls`, `json`, `blocking` | 0.12.28 | **0.13.5** | No (`Hub.http` is private) | Use 0.12 in the embedding binary, or accept two HTTP stacks |
| `hickory-resolver` | `"0.26"`, **kith-cli only** | 0.26.3 | 0.26.3 | No. Not a dependency of core or hub | Free choice. `kith_core::resolve` is network-free (`core/resolve.rs:8-11`) |
| `rusqlite` | `"0.40"`, `bundled` (kith-hub) | 0.40.2, `libsqlite3-sys` 0.38.2 | 0.43.0 | No | `libsqlite3-sys` declares `links = "sqlite3"` [R]: no second copy in the graph, so no `sqlx` `sqlite` feature and no other rusqlite version in the binary that embeds the hub |
| `serde_json` | `"1"` + `float_roundtrip` | 1.0.151 | 1.0.154 | Yes (`Value` everywhere) | Nothing. Feature unification turns `float_roundtrip` on for Kin too; spec §4.2 needs it |
| RustCrypto generation | `sha2 0.10`, `p256`/`k256 0.13`, `ed25519-dalek 2`, `x25519-dalek 2`, `chacha20poly1305 0.10`, `rand 0.8`, `rsa 0.9` | as required | `sha2 0.11.1`, `p256`/`k256 0.14.0`, `ed25519-dalek 3.0.0`, `x25519-dalek 3.0.0`, `chacha20poly1305 0.11.0`, `rand 0.10.4`, `rsa 0.10.0` | No (wrapped in `keys::SecretKey`, `PublicKey`) | Duplicates if Kin uses the new generation. Kin inherits two advisories (§9.1) |

**MSRV.** Not declared. The floor is set by dependencies: `cedar-policy` 4.13 declares `rust-version = "1.89"` [V, crates.io], `hickory-resolver` 0.26 declares 1.88 (CLI only) [V]. Treat Kith 0.3.0 as "Rust 1.89 or later".

### 1.4 `wasm32-unknown-unknown`

Command run in the clone, as asked: `cargo check -p kith-core --target wasm32-unknown-unknown --locked`.

**Result: fails (exit 101).** One error [V]:

```
error: the wasm*-unknown-unknown targets are not supported by default, you may need to enable the "js" feature.
   --> …/getrandom-0.2.17/src/lib.rs:346:9
error: could not compile `getrandom` (lib) due to 1 previous error
```

`getrandom` 0.2.17 arrives through `rand_core` 0.6.4, which every RustCrypto crate in `kith-core` uses (`cargo tree -i getrandom@0.2.17`) [V].

| Blocker | Kind | Fix | Verified |
|---|---|---|---|
| `getrandom` 0.2 without `js` | compile | The **downstream** crate adds `getrandom = { version = "0.2", features = ["js"] }`; feature unification does the rest. No patch to Kith | [V] A `cdylib` depending on `kith-core` by git tag plus that line builds for the target. With the same line added in a copy of the clone, `cargo check -p kith-core --target wasm32-unknown-unknown` passes (the lockfile gains one edge, so `--locked` must be dropped) |
| `kith_core::util::now()` uses `std::time::SystemTime::now()` (`core/util.rs:22-27`) | **runtime** | None without a Kith change (inject a clock, or `js_sys::Date` under `cfg(target_arch = "wasm32")`) | [V] I exported `util::now()` from a wasm build and called it in Node 25: `trapped: unreachable`. Functions that call it: `SessionKey::create`, `session_token`, `delegate` (`core/session.rs:162-205`), `new_inception`, `next_event` (`core/kel.rs:187-201`), `PrivateAlias::prove`, `Entry::new`, `Heartbeat::new` |
| `dag::FsStore` uses `std::fs` (`core/dag.rs:124-153`) | runtime | Use `MemStore` | [V] by reading |
| Size | cost | Do not link Cedar into the client | [V] `verify_access_token` + `Engine` only, `opt-level = "z"`, LTO, stripped: 2,548,516 bytes raw, 785,292 gzip -9, 541,591 brotli |

What does work in wasm: `verify_access_token` and `Engine::authorize` take `now` as an argument or do not need a clock; both ran in Node from the wasm build [V].

**Recommendation.** Do not link `kith-core` into the WASM client. With the BFF flow (§6) the client needs no token verification and no Cedar. If client-side crypto is wanted later (vault, alias linking), Kith needs a clock abstraction first.

---

## 2. Resource-server recipe

`kith-core` has no HTTP client, no JWKS cache and no claims-to-principal helper in Rust (the JS package has `createVerifier` and `principalFromClaims`; `packages/js/src/token.ts:82,170`) [V]. Kin writes about 60 lines. The code below is taken from an experiment that ran end to end against an embedded v0.3.0 hub [V].

### 2.1 (a) Fetch and cache the JWKS

- URL: `{issuer}/.well-known/jwks.json` (`hub/lib.rs:1373`; `jwks_uri` in discovery, `hub/oidc.rs:505`).
- Shape: `{"keys":[{"kty":"OKP","crv":"Ed25519","x":…,"kid":…,"alg":"EdDSA","use":"sig"},{"kty":"RSA","n":…,"e":…,"kid":…,"alg":"RS256","use":"sig"}]}` (`core/token.rs:132-138`, `hub/oidc.rs:293-295`, `hub/lib.rs:550-557`). Access tokens use the EdDSA key; the RSA key signs ID tokens.
- `kid` is the RFC 7638 thumbprint (`core/token.rs:121`). The key is `hub-key.json` in the data directory; there is no rotation mechanism (`hub/lib.rs:401-409`).
- The response carries no `Cache-Control` (measured) [V].

```rust
struct Jwks { url: String, http: reqwest::Client, cached: RwLock<Option<(Value, Instant)>> }

impl Jwks {
    async fn get(&self, force: bool) -> anyhow::Result<Value> {
        if !force {
            if let Some((v, at)) = self.cached.read().unwrap().clone() {
                if at.elapsed() < Duration::from_secs(600) { return Ok(v); }
            }
        }
        let v: Value = self.http.get(&self.url).send().await?.error_for_status()?.json().await?;
        *self.cached.write().unwrap() = Some((v.clone(), Instant::now()));
        Ok(v)
    }
}
```

Refetch once when a token names a `kid` the cache lacks (rate-limit that to once a minute). In embedded mode `hub.jwks()` (`hub/lib.rs:550`) returns the same value with no HTTP.

### 2.2 (b) Verify the access token

```rust
pub fn verify_access_token(token: &str, jwks: &Value, issuer: &str, audience: &str, now: i64) -> Result<AccessClaims>
// core/token.rs:155
```

What it checks (`core/token.rs:155-227`) [V]:

| Check | Detail |
|---|---|
| `typ` | `at+jwt`, case-insensitive, `application/` prefix allowed |
| `alg` | `EdDSA` only |
| `kid` | present, non-empty, in the JWKS; signature verifies with that key |
| `iss`, `aud` | equal to the arguments. `aud` is one string: a list fails to deserialize (`AccessClaims.aud: String`) |
| `sub`, `jti` | non-empty |
| `aal` | 1, 2 or 3 |
| `org`, `pol` | `org` non-empty if present; `pol` needs `org` and a non-empty `root` |
| times | 60 s leeway each way (`LEEWAY`, `core/session.rs:28`); expired once `exp + 60 <= now`; `iat` and `nbf` not in the future |

56 shared cases pin this in `spec/test-vectors/tokens.json` [V]. An ID token presented as a bearer is refused: `invalid token: expected typ at+jwt` (measured) [V].

What it does **not** check, so Kin must: revocation, device still active, `client_id`, `scope`, replay of `jti`, and whether `sub` is a Kin account at all (§2.6).

Deviations from RFC 9068 that matter if a generic validator or API gateway sits in front [V, RFC 9068 §2.1 and §2.2 read this session]:

- RFC 9068 says conforming servers "MUST include RS256" among supported algorithms. Kith access tokens are EdDSA only.
- RFC 9068 lists `client_id` as REQUIRED. Kith sets it only for OIDC-issued tokens (`hub/oidc.rs:1102`); tokens from token exchange and challenge login have none (measured).
- No `auth_time` or `acr` in access tokens (the ID token has both, `hub/oidc.rs:1108-1118`).

**Revocation and freshness.** Two modes:

| Hub mode | What exists | What Kin does |
|---|---|---|
| Bundle file (`--bundle`, the demo) | No revocation feed. Access tokens live 900 s (`TOKEN_TTL`, `hub/lib.rs:79`). A revoked device ends the hub session and its refresh tokens at once (`hub/oidc.rs:768-773`, `1232-1239`) | Accept up to 15 min + 60 s of staleness, or cut it: the BFF refreshes at the hub before each sensitive call; in embedded mode call `hub.resolve(&sub)` (`KelResolver for Hub`, `hub/lib.rs:1010-1017`) and check `state.device(dev).is_some()` |
| Org (`--policy-org`, the owner's real setup) | Signed revocation chain and heartbeats (spec §8.7, §8.8). Rust API: `kith_core::revoke::{Follower, FreshnessPolicy, Request, authorize}` (`core/revoke.rs:210`, `397`) | Write a feed loop (Rust has none; JS has `HubFeed`): `GET /v1/revocations/{org}?after=N`, SSE `GET /v1/revocations/{org}/events` (`hub/org.rs:353-388`), verify with the org's `KeyState` from `GET /v1/kel/{org}` + `verify_log`, then `Follower::apply_entry` / `apply_heartbeat`. Per request: `freshness(now).allows_decisions()`, `is_principal_revoked(sub)`, `is_token_revoked(jti)`, `is_device_revoked(sub, dev)` |

Three traps in org mode [V]:

1. `revoke::authorize` rebuilds a Cedar engine from the slice on **every call** (`slice.engine_without(..)` parses each policy, `core/pdag.rs:392-400`) and takes `&mut Follower`. Use the follower's cheap predicates and keep a cached engine.
2. `FreshnessPolicy::default()` is `fresh_for: 120, max_staleness: 900, require_beacon: true` (`core/revoke.rs:167-171`), but `HubConfig::new` sets `beacon: BeaconSource::None` (`hub/lib.rs:159`; the CLI default is `drand`, `cli/main.rs:471`). An embedded hub with default config signs heartbeats without a beacon, a default follower ignores them, the view is `stale` and everything is denied.
3. A resource server configured with an org must drop memberships from other orgs: `claims.for_org(org)` (`core/token.rs:77-83`). Tokens from a bundle-file hub have no `org` and lose all groups and roles under `for_org`.

### 2.3 (c) Principal, Resource, Context, engine

```rust
// core/authz.rs:93-108, 120-125
pub struct Principal { pub id: String, pub attrs: Map<String, Value>, pub groups: Vec<String>, pub roles: Vec<String>,
                       pub actor: Option<String>, pub caps: Option<Vec<Capability>> }
pub struct Resource  { pub kind: String, pub id: String, pub attrs: Map<String, Value> }
pub struct AuthzDecision { pub allowed: bool, pub reasons: Vec<String>, pub errors: Vec<String> }

impl Engine {                                                    // core/authz.rs:202-353
    pub fn new(bundle: Bundle) -> Result<Self>;
    pub fn with_policy_set(bundle: Bundle, policies: PolicySet) -> Result<Self>;
    pub fn from_json(json: &str) -> Result<Self>;
    pub fn attributes(&self, id: &str, attrs: &Map<String, Value>) -> Map<String, Value>;
    pub fn memberships(&self, id: &str, attrs: &Map<String, Value>) -> Result<Memberships>;
    pub fn authorize(&self, principal: &Principal, action: &str, resource: &Resource, context: &Value) -> Result<AuthzDecision>;
}
```

The principal is exactly what the hub asserted (spec §3.5). What Kin's database knows about the caller goes into the **context**, and what it knows about the object into the resource (§4.3):

```rust
fn principal(c: &AccessClaims) -> Principal {                         // spec 3.5, nothing added
    let mut attrs = c.attrs.clone();
    attrs.insert("aal".into(), json!(c.aal));          // attrs = attrs + aal + amr
    attrs.insert("amr".into(), json!(c.amr));
    Principal { id: c.sub.clone(), attrs, groups: c.groups.clone(), roles: c.roles.clone(),
                actor: c.act.as_ref().map(|a| a.sub.clone()), caps: c.cap.clone() }
}

let mut mailbox = Resource::new("Mailbox", &row.id);                  // attributes from Kin's DB
mailbox.attrs.insert("ownerId".into(), json!(row.owner_did));
mailbox.attrs.insert("acl".into(), row.effective_acl_json());        // {"mayReadItems": ["u:did:kith:…", "g:…"], …}
let ctx = json!({
    "caller": { "did": c.sub, "subjects": account.subjects(),         // ["u:<did>", "g:<team>", …]
                "adminOf": account.admin_of, "kind": account.kind, "link": "" },
    // No client_id: the token came from a device key directly (token exchange, challenge login).
    "client": { "firstParty": c.client_id.as_deref().is_none_or(|id| id == "kin-web"), "scopes": scopes },
});                                                                   // `actor` is added by the engine
let d = engine.authorize(&principal(&c), "Mailbox.readItems", &mailbox, &ctx)?;
if !d.allowed || !d.errors.is_empty() { return Err(Forbidden); }      // fail closed on evaluation errors
```

`account` is Kin's row for `c.sub`. For a delegated token that is the **delegator**: a delegated request is decided as the delegator, narrowed by `cap`, with the actor in `context.actor` (spec §3.3, §4.4).

Why context and not extra principal attributes: under §9.7 a resource server keeps only declared attributes. Principal attributes are declared once for the whole org (`attributes`, §9.1), shared by every API; the context of each action belongs to the audience's own schema. Kin's facts belong in Kin's schema. Both variants ran against v0.3.0 [V].

What `authorize` does (`core/authz.rs:325-353`) [V]:

1. If `principal.caps` is `Some`, the action and `resource.uid_string()` (`Type::"id"`, the id as a JSON string) must match one capability (`caps_allow`, `core/session.rs:115`); otherwise deny with reason `delegation:cap`.
2. Builds an entity list per call: one `Group` and one `Role` entity for **every set in the engine's bundle**, the `User` entity (parents = `groups` as `Group::…` and `roles` as `Role::…`), and the resource entity with `parents: []`.
3. Context: the JSON object given, with `actor` added when `principal.actor` is set.
4. `Authorizer::is_authorized` with no schema.

Rules Kin must follow:

- **Always add `aal` and `amr` to `attrs`.** I ran a `forbid … when { principal.amr.contains("agent") }` against a principal built without `amr`: the condition errors, Cedar skips the forbid, the permit wins, and the request is **allowed** with the error only in `decision.errors` [V]. Write forbids as `unless { principal has x && … }` (the shape spec §8.8 prescribes) and treat a non-empty `errors` as a deny.
- **Policy ids.** `Engine::new` gives positional ids (`policy0`, …); the `@id("…")` annotation is not used (reasons printed `policy0` in every run) [V]. For readable audit reasons, split with `kith_core::pdag::policy_entries(src)` (`core/pdag.rs:143`), parse each with `Policy::parse(Some(PolicyId::new(&e.id)), &e.text)`, and use `Engine::with_policy_set`.
- **Keep the engine's bundle empty of sets.** Kin's engine needs policies only: `Engine::new(Bundle { version: 1, policies, ..Default::default() })`. `principal in Role::"kin-operator"` still works, because membership is carried by the principal's parents, not by the set entity existing (I ran `principal in` against a group the bundle does not define) [V]. This also keeps per-call cost flat (§3.4).

### 2.4 Every claim

`AccessClaims`, `core/token.rs:31-71` [V]. Header: `{"typ":"at+jwt","kid":"<thumbprint>","alg":"EdDSA"}`. A real token from my run:

```json
{ "iss": "http://localhost:47110", "sub": "did:kith:j7l5uafopz3ehpvojmraymmanktufiilo5vfrhq52fzhumg6lfmq",
  "aud": "api://kin", "iat": 1795376701, "exp": 1795377601, "jti": "56CAufNbIfiXGiu46em2Rg",
  "client_id": "kin-web", "scope": "openid profile email groups offline_access kin.mail",
  "groups": ["strong-auth"], "roles": [],
  "attrs": { "aliases": [], "aal": 2, "work": 0 },
  "aal": 2, "amr": ["hwk", "user", "mfa"], "dev": "dev_40GzDDQP" }
```

| Claim | JSON shape | Present when | Where set |
|---|---|---|---|
| `iss` | string, the hub issuer with no trailing `/` | always | `hub/lib.rs:944` |
| `sub` | string. `did:kith:` + 52 chars of lower-case base32. For a pairwise OIDC client: base64url of an HMAC (43 chars) | always | `hub/lib.rs:945`, `hub/oidc.rs:372-384`, `1101` |
| `aud` | **one string** | always | `hub/lib.rs:946` |
| `iat`, `exp` | integers; `exp = iat + 900` | always | `hub/lib.rs:79`, `948` |
| `jti` | string, 22 chars (128 random bits, base64url) | always | `core/util.rs:30-35` |
| `client_id` | string | OIDC code and refresh grants only | `hub/oidc.rs:1102` |
| `scope` | string, space-separated, **as requested** | OIDC grants only | `hub/oidc.rs:1103` |
| `org` | string, the org's DID | hub in org mode only | `hub/lib.rs:952` |
| `pol` | `{"root": "<CID>", "rev": <integer ≥ 0>}` | with `org` | `core/token.rs:22-29`, `hub/lib.rs:953` |
| `groups`, `roles` | arrays of set **names** (no `Group::` prefix), sorted, the full closure (nested and rule-based included) | always (may be empty) | `core/authz.rs:320` |
| `attrs` | object. Directory attributes for the DID, then `aliases: [string]`, `aal: int`, `work: int` from the hub (these override the directory), then upstream-provider attributes filling gaps | always | `hub/lib.rs:900-931`, `core/authz.rs:233-239` |
| `aal` | integer 1 to 3 | always | |
| `amr` | array of: `swk`, `hwk`, `user`, `wallet`, `otp`, `fed`, `mfa`, `delegated` (unreleased tree adds `agent`) | always | `hub/lib.rs:750-873`, `1191-1194`, `1223` |
| `dev` | string, device id. In a delegated token it is the **delegator's** device | device-based sign-ins | `hub/lib.rs:959`, `1223` |
| `act` | `{"sub": "<actor DID>"}`; the type allows nested `act`, the hub never nests | delegated tokens | `core/token.rs:14-19`, `hub/lib.rs:933-942` |
| `cap` | `[{"action": "<name or prefix* or *>", "resource": "<Type::\"id\" or prefix* or *>"}]`; `resource` defaults to `*` | delegated tokens | `core/session.rs:89-104` |
| `cnf` | reserved for DPoP; **never set** (`cnf: None`) | never | `hub/lib.rs:962` |

Not top-level in an access token:

- **`work`** is `attrs.work`. It is a top-level claim only in ID tokens, with the `work` scope (`hub/oidc.rs:1082-1084`).
- **`email`** is `attrs.email`, and only if the bundle's `directory` or an upstream provider supplies it. A verified contact "never goes into … an access token's `attrs`" (spec §7.8.2); it appears as `email` + `email_verified` in the ID token and userinfo with the `email` scope. An identity made by browser sign-up has no name and no email (spec §7.11; my token above).
- **`auth_time`, `acr`, `sid`, `nonce`, `azp`** are ID-token claims only.

Known gap, relevant to third-party clients: "OIDC access tokens carry every `attrs` value, `groups` and `roles` whatever the scope" (`docs/roadmap.md`, review of November 2026) [V].

### 2.5 Audiences

How they work [V]:

- An audience is an opaque string compared for equality (`core/token.rs:158`). `api://…` is a naming convention from the examples; nothing parses it.
- An OIDC client gets exactly one: `Client.audience`, default the `client_id` (`hub/oidc.rs:153-155`, `255-259`).
- A **dynamically registered** client cannot choose: "its `audience` is its `client_id`" (spec §7.2; `hub/oidc.rs:1536-1550` builds the client without one).
- Token exchange and challenge login take any `audience` string from the caller (`hub/lib.rs:1109`, `1172`). I obtained a token with `aud: "api://anything-at-all"` [V]. The roadmap lists this: "The hub mints tokens for any `audience`. It needs a registry of resource servers".
- There is no RFC 8707 `resource` parameter and no access-token-for-access-token exchange (subject token types are `…:session` and `…:delegation` only, `hub/lib.rs:1178-1230`).

**Recommendation: one audience for the suite, unique per deployment.**

- Default `api://kin`; setting `KIN_AUDIENCE`. Two Kin deployments that trust the same hub (staging and production against the owner's hub) must not share an audience, or tokens replay between them.
- Per-app separation by action names (`Mailbox.*`, `Calendar.*`, `Node.*`, `Tenant.*`) and, for third-party clients, by the `scope` claim checked in policy.
- Alternative, one audience per app, loses: a JMAP session spans mail, calendars, contacts and files through one endpoint; each OIDC client has one audience; nothing exchanges one access token for another.

### 2.6 A valid token is not a Kin account

`PUT /v1/kel/{did}` takes any valid key event log from anyone, with no credential and regardless of `--signup` (`hub/lib.rs:1062-1071`, `559-590`). In my run an identity registered that way exchanged a session-chain token for an access token with `aud: "api://kin"` in two requests [V]. Kin must map `sub` to a provisioned account in its own database and deny everything else, before Cedar is consulted.

### 2.7 Status of spec §9 (schemas and namespaces)

| Item | Status | Source |
|---|---|---|
| The chapter | "draft for discussion. The reference code does not implement this chapter yet, and there are no test vectors." Cedar behaviour checked against 4.13 | `spec/09-schemas.md:3-5` [V] |
| `attributes`, `schemas` bundle members | Tolerated by the checker, ignored by `Bundle` and the hub | `core/bundle.rs:37-47`, `core/authz.rs:59-70` [V] |
| Resource parents, relationships | "Not covered": "`resource in Folder::"x"` validates and is never true" | `spec/09-schemas.md` §9.10 [V] |
| Per-object grants signed by an owner | "Not covered" | §9.10 [V] |
| Reserved type names | With a schema, no audience may have a type called `User`, `Group` or `Role` (§9.2). Name Kin's types `Principal`, `Team`, `Mailbox`, `Node`, … | [V] |
| Capabilities scoped to one API | Only with §9.7. Today "a capability written as `Invoice.*` is honoured at every resource server" | §9.7 [V] |

What Kin should do now [P]: write a Cedar schema for its own types and actions in the Kin repository and validate Kin's static policies against it in CI with `cedar_policy::Validator` in strict mode (I did this for a File/Folder schema against 4.13.0; it works [V]). Use the empty namespace, which is §9.8's migration path.

---

## 3. Policy model

### 3.1 Bundle format

`core/authz.rs:41-70`, spec §4.1 [V]. The example is the spec's, with its sample domain replaced by `example.com`.

```json
{
  "version": 1,
  "groups": {
    "finance":     { "description": "…", "members": ["did:kith:ada…", "group:finance-contractors"] },
    "staff":       { "rule": "principal has email && principal.email like \"*@example.com\"" },
    "strong-auth": { "rule": "principal has aal && principal.aal >= 2" }
  },
  "roles": {
    "billing-reader": { "members": ["group:finance"] },
    "billing-admin":  { "rule": "principal in Group::\"finance\" && principal in Group::\"strong-auth\"" }
  },
  "directory": { "did:kith:ada…": { "attrs": { "email": "ada@example.com", "department": "finance" } } },
  "policies": "permit(principal in Role::\"billing-reader\", action == Action::\"Query.invoices\", resource); …"
}
```

| Element | Meaning |
|---|---|
| Explicit member | a principal id in `members` |
| Nested | `group:<name>` or `role:<name>` in `members` |
| Dynamic | `rule`: a Cedar expression over `principal`. Compiled to exactly one policy, `permit(principal, action == Action::"kith:member", resource == <Kind>::"<name>") when { <rule> };` (`core/authz.rs:214-222`); a rule that parses to more than one policy is rejected |
| Roles | Same structure as groups (`SetDef`), a separate namespace, entity type `Role` |
| `directory` | admin-assigned attributes per principal |
| `policies` | one Cedar source string; static policies only, no templates or links |
| Membership | fixpoint, at most `|groups| + |roles| + 1` rounds; an evaluation error means "not a member" (`core/authz.rs:270-321`, spec §4.3) |
| Checker | `kith_core::bundle::check(text) -> Report` (`core/bundle.rs:52`): duplicate keys, unknown members, undefined sets, unparsable policies |

Where bundles come from: a file the hub hot-reloads on mtime or length change (`hub/lib.rs:492-534`), or the org's signed policy DAG (`policy_root` event, spec §8.6). The hub puts only `groups`, `roles` and `attrs` into tokens. **Policies are not in tokens**; a resource server loads its own.

### 3.2 How entities reach Cedar

`core/authz.rs:194-200`, `241-255`, `331-336` [V].

| Entity | Attributes | Parents |
|---|---|---|
| `Group::"<name>"`, `Role::"<name>"`, one per set in the engine's bundle | none | none |
| `User::"<principal.id>"` (the type is fixed) | `cedar_map(principal.attrs)` | `Group::<g>` for each of `principal.groups`, `Role::<r>` for each of `principal.roles` |
| `<resource.kind>::"<resource.id>"` | `cedar_map(resource.attrs)` | **always empty** (`core/authz.rs:335`) |
| Action entities | none exist, so there are no action groups; `action in [A, B]` works by equality | |

Value conversion (`cedar_value`, `core/authz.rs:142-153`; pinned by `spec/test-vectors/cedar-values.json`): nulls dropped, integral floats become Longs, other numbers become Strings, arrays become Sets, objects become records.

### 3.3 Can a resource have parents? Attributes?

**Parents: no.** `Resource` has no parents field and `authorize` passes none. I ran `permit(principal, action == Action::"File.list", resource in Folder::"f1")` for a non-owner: denied [V]. Spec §9.10 states the same.

**Attributes: yes**, any JSON through `Resource.attrs`. What I ran against v0.3.0 [V]:

| Pattern | Policy fragment | Result |
|---|---|---|
| String owner | `resource.ownerId == context.caller.did` (also ran as `principal.did`, with `did` added to the principal's attrs) | works |
| Set of strings | `resource.readers.contains(principal.did)` | works |
| Record of sets, one per right | `resource.acl has mayReadItems && resource.acl.mayReadItems.containsAny(context.caller.subjects)` | works |
| Ancestors as an attribute | `resource.ancestors.contains(Folder::"f1")` | works |
| Entity reference attribute | `resource.owner == principal`, with the JSON value `{"__entity": {"type": "User", "id": "did:kith:ada"}}` | works |
| Set of mixed entity references | `principal in resource.mayRead` with `User` and `Group` references; the group need not be defined in the bundle | works |
| Owner as a plain string compared to `principal` | `resource.owner == principal` | false, no error |

The entity-reference forms work because `cedar_value` passes objects through and Cedar's JSON entity format understands `__entity`. Kith's spec, its vectors and all three implementations never mention `__entity` (grep over `spec/`, `crates/`, `packages/` finds nothing) [V], and §9.7's projection as drafted lists String, Long, Bool, Set and record only. Hence decision 5: strings now.

### 3.4 Cost of `Engine::authorize`

Release build, Apple M4 Max, cedar-policy 4.13.0, single thread [V]. Each call builds the entity JSON, parses it, computes the closure, then evaluates.

| Case | µs per call |
|---|---|
| 4 policies, empty-set bundle, string ACL with 2 entries | 32 |
| 9-policy Kin-style set (§4.3), record-of-sets ACL, caller facts in principal attrs | 40 |
| The same set with caller facts in `context.caller` (the recommended form) | 47 |
| 10 policies, 3 sets in the bundle, entity-reference attributes | 66 to 68 |
| Same, string ACL with 100 entries | 127 (about 1 µs per entry) |
| Same, entity-reference ACL with 100 entries | 648 (about 6 µs per entry) |
| Engine bundle with 1,000 sets | 1,565 |
| Engine bundle with 10,000 sets | 15,833 |

The last two rows are the trap: `set_entities()` (`core/authz.rs:241-250`) recreates every group and role of the engine's bundle on every call, about 1.6 µs each. Keep the engine's bundle free of sets (§2.3).

**Thousands of row-level checks in one request?** With `Engine::authorize` as shipped: 1,000 checks cost 30 to 70 ms, 5,000 cost 150 to 350 ms, on a fast core. A batch evaluator that mirrors `authorize` but builds the entity store once (raw `cedar-policy`, same policies) measured **18 to 22 µs per row including the build**: 50 rows 1.1 ms, 500 rows 9 ms, 5,000 rows 91 to 94 ms [V]. So: possible, not free. Design so it is rarely needed (decision 7).

### 3.5 Partial evaluation and residuals

- **In Kith: none.** No call to a partial-evaluation API anywhere; `cedar-policy = "4.13"` with default features (`Cargo.toml:28`). Spec §4.5 calls it "the planned approach"; the roadmap lists "Partial-evaluation pushdown of row-level filters into SQL" as a gap and as milestone 5 [V].
- **In the pinned Cedar: yes, experimental.** `cedar-policy` 4.13.0 and 4.15.0 both have `partial-eval` and `tpe` (type-aware partial evaluation) behind the `experimental` umbrella (crates.io feature lists) [V]. API in 4.13.0 (`src/api/tpe.rs`): `PolicySet::tpe(&PartialRequest, &PartialEntities, &Schema) -> Result<TpeResponse, _>`, `TpeResponse::decision()`, `residual_policies()`, `PolicySet::query_resource`, `is_authorized_batched(&Request, &Schema, &mut dyn EntityLoader, max_iters)`.
- I ran it [V]: schema for `User`, `Group`, `Role`, `Folder`, `File`; principal known, resource unknown. Residuals for `File.read`:

```cedar
@id("inherit")    permit(principal, action, resource) when { resource in Folder::"finance-root" };
@id("share-read") permit(principal, action, resource) when { resource.readerUsers.contains(User::"did:kith:bob") || (User::"did:kith:bob" in resource.readerGroups) };
@id("owner")      permit(principal, action, resource) when { resource.owner == User::"did:kith:bob" };
```

  Policies that could not apply (wrong role, satisfied forbid) dropped out. These are directly translatable to SQL. Requirements: a schema, strict-validated policies, and the `tpe` feature enabled by Kin (`cedar-policy = { version = "=4.13.0", features = ["tpe"] }`).

**Recommendation [P].** Do not build on TPE for v1: experimental API, needs a schema Kith does not carry yet. Write the SQL list filters by hand as a superset of what the policies allow, then confirm each returned page with the batch evaluator. Add a CI test that runs TPE over Kin's policies and compares the residual shapes with the hand-written filters, so drift is caught.

---

## 4. Sharing and delegation

### 4.1 The mechanism for user-created shares

**Recommendation: app-side share rows, passed to Cedar as resource attributes and request context, under static policies evaluated by Kith's engine.**

Grounding in Kith's design:

- Spec §4.2's entity model makes object resources carry their own facts: "`<GraphQLType>::"<id>"` object resources. Attributes are the object's scalar fields." §4.5 defines row-level decisions as `"<Type>.read"` on the object.
- Kith's own example policy is this pattern: `permit(principal, action == Action::"Invoice.read", resource) when { principal has email && resource has ownerEmail && resource.ownerEmail == principal.email };` (`README.md`, `examples/policy/bundle.template.json`). The data source owns the relationship; the policy states the rule.
- Spec §4.7 on relationship stores: a Zanzibar-style store "could sit beside Cedar as an entity source for `in` relationships". Kin's share table is that source.

Why the other two lose:

| Candidate | Why not |
|---|---|
| **Org policy bundle updates** | A root "MUST satisfy the manage policy, so the org's admin quorum signs every grant" (§8.6). In the owner's real org a change is: edit JSON, `kith bundle check --strict`, `kith policy publish` with Touch ID, commit (`cartertech-root/README.md`, "Changing it") [V]. "Grants reach verifiers eventually" (§8 intro). Memberships are baked into tokens for 15 min (§4.3). In file mode "the hub never takes writes" (§7.9); in org mode "the admin API (§7.10) never writes policy" (§10.9). A public DAG "reveals group membership and directory attributes" (§8.12). Per-object grants are "not covered" (§9.10), and delegated sets "are meant to be small: who edits the blog, not every customer" (§10.6) |
| **Delegation tokens** | "a verifier MUST refuse a grant whose `exp - iat` is over 24 hours" (§3.2); a delegation cannot outlive its grant (§3.3; `core/session.rs:32`, `254-265`). I ran a 30-day delegation: `401 invalid token: grant lifetime too long` [V]. The delegate acts **as** the delegator (`sub` = delegator, `act.sub` = actor), which is not "shared with". Re-delegation is "future work" (§3.3). The delegation's `aud` is the hub (`hub/lib.rs:1211`), so it is not bound to Kin's API. Each issue needs a device signature from the delegator |

Consequences of the recommendation: revoking a share is deleting a row, effective on the next request. Shares never enter a token, so the 15-minute cache does not apply to them.

A third variant I considered, Cedar **template-linked policies** (one link per share), loses for now: the bundle format holds static policy text only, `Engine` owns a fixed `PolicySet` in a private field, and links would need resource parents to express inheritance.

### 4.2 Data model sketch [P]

```sql
principal      (id uuid pk, did text unique, kind text)            -- kind: person | service | link
account        (id uuid pk, tenant_id, owner_principal uuid)       -- rebindable to a new DID (§9.2, recovery)
tenant_member  (tenant_id, principal_id, role text)                -- role: member | admin
team           (id text pk, tenant_id, name)                       -- JMAP Principal type "group"
team_member    (team_id, principal_id)
share          (resource_type, resource_id, subject text,          -- "u:<did>" | "g:<team id>"
                rights text[], granted_by, created_at, expires_at)
node_ancestor  (node_id, ancestor_id, depth)                       -- closure table for Drive
node           (id, parent_id, inherit bool default true, …)
address        (addr citext pk, tenant_id, kind, target)           -- primary | alias | shared | list
```

Identifier notes:

- Store the DID in one column and use a surrogate key everywhere else. "Kith" is a working name and "formats will change until v1" (`spec/README.md:9`); the roadmap's open question 1 is whether `did:kith` becomes a did:webvh profile [V].
- The 52-character suffix of a `did:kith` is lower-case base32, which satisfies JMAP's `Id` syntax (`A-Za-z0-9_-`, 1 to 255 octets; RFC 8620 §1.2 [V]). It can serve as the JMAP Principal id with no lookup.
- Keep Kin's teams out of `Principal.groups` and `roles`: there they would become `Group::"<name>"` entities in the same namespace as the org's sets (a team named `hub-admin` would be one). Teams travel as subject keys in `context.caller.subjects` (`g:<team id>`); org-level groups from the token can be offered as share targets under a distinct prefix (`o:<group>`).

### 4.3 Policies sketch

All of this ran against `kith_core::authz::Engine` v0.3.0: 17 cases, about 47 µs per call [V] (`exp/src/bin/ctx.rs`).

```cedar
@id("owner")
permit(principal, action, resource)
  when { resource has ownerId && context has caller && resource.ownerId == context.caller.did };

@id("mailbox-read")
permit(principal, action in [Action::"Mailbox.readItems", Action::"Email.get", Action::"Email.query"], resource)
  when { resource has acl && resource.acl has mayReadItems && context has caller
         && resource.acl.mayReadItems.containsAny(context.caller.subjects) };

@id("send-as")
permit(principal, action == Action::"Identity.sendAs", resource)
  when { resource has acl && resource.acl has maySendAs && context has caller
         && resource.acl.maySendAs.containsAny(context.caller.subjects) };

@id("tenant-admin")
permit(principal, action in [Action::"Tenant.manageUsers", Action::"Tenant.manageAddresses", Action::"Tenant.manageGroups"], resource)
  when { context has caller && resource has tenant && context.caller.adminOf.contains(resource.tenant) };

@id("operator")
permit(principal in Role::"kin-operator", action == Action::"Instance.manage", resource);

@id("humans-need-aal2")
forbid(principal, action, resource)
  unless { principal has aal && context has caller && (principal.aal >= 2 || context.caller.kind != "person") };

@id("delegates-never-send")
forbid(principal, action in [Action::"EmailSubmission.create", Action::"Identity.sendAs"], resource)
  when { context has actor };

@id("third-party-scopes")
forbid(principal, action in [Action::"Mailbox.readItems", Action::"Email.get", Action::"Email.query"], resource)
  unless { context has client && (context.client.firstParty || context.client.scopes.contains("kin.mail.read")) };

@id("link-read")
permit(principal, action in [Action::"Node.read", Action::"Node.download"], resource)
  when { context has caller && context.caller.kind == "link" && resource has links
         && resource.links.contains(context.caller.link) && context has linkOk && context.linkOk };
```

Three sources of facts, kept apart:

| Where | Who says it | Examples |
|---|---|---|
| `principal` (attributes, `Group`, `Role` parents) | the hub, in the token | `aal`, `amr`, `work`, org roles such as `kin-operator` |
| `resource` | Kin's database | `ownerId`, `tenant`, `acl`, `links` |
| `context` | Kin, about this request | `caller` (`did`, `subjects`, `adminOf`, `kind`), `client` (`firstParty`, `scopes`), `linkOk`; the engine adds `actor` |

Both forbids that guard everything are written `unless { … context has … }`, so a request built without the context is denied, not allowed (ran: "no caller in context" → denied by both) [V].

`resource.acl` is RFC 9670's `shareWith` transposed: a record keyed by right, each value the set of subject keys that hold it. One policy per right, one `containsAny` per decision. The right names are per data type, as RFC 9670 §4 requires ("Appropriate permissions are domain specific and must be defined per data type") [V]:

| Data type | Rights | Source |
|---|---|---|
| Mailbox | `mayReadItems`, `mayAddItems`, `mayRemoveItems`, `maySetSeen`, `maySetKeywords`, `mayCreateChild`, `mayRename`, `mayDelete`, `maySubmit` | RFC 8621 §2 [V] |
| AddressBook | `mayRead`, `mayWrite`, `mayShare`, `mayDelete` | RFC 9610 [V] |
| RFC 9670's own example (TodoList) | `mayRead`, `mayWrite`, `mayAdmin` | RFC 9670 §4.1 [V] |
| Calendar, FileNode | per `draft-ietf-jmap-calendars-34` (in the RFC Editor queue) and `draft-ietf-jmap-filenode-22` (WG document) | datatracker, 2026-11-22 [V]; rights not read |

The operator role name should be a setting: in the owner's org the role is `god` (`cartertech-root/policy/cartertech.json`) [V].

JMAP `myRights` (the rights map returned to clients): evaluate each right's action through the batch evaluator so that what the UI shows is what the server enforces.

### 4.4 Mapping (a) to (j)

Status column: **impl** = in v0.3.0 and exercised by me or by Kith's tests; **draft** = specified, not implemented; **missing** = neither.

| | Need | Kith primitive | Kin side | Status in v0.3.0 |
|---|---|---|---|---|
| a | Per-user ownership | Cedar policy `owner`; `sub` from the token | `ownerId` attribute from the account row | **impl** (ran) |
| b | Share a mailbox, calendar, address book or folder with a user or group, RFC 9670 rights | Cedar policies per right; token `groups` for org-level groups | `share` rows → `resource.acl`; teams → `context.caller.subjects` | Engine: **impl** (ran). Storage and distribution of shares in Kith: **missing** ("not covered", §9.10) |
| c | Inheritance down a folder tree, with overrides | none: no resource parents | Closure table; effective ACL = shares on the node and its ancestors up to the nearest `inherit = false`; flatten in SQL. No negative entries in v1; Cedar `forbid` stays for org guardrails | Hierarchy in Kith: **missing** (§9.10; `core/authz.rs:335`) |
| d1 | Inbox delegation to an assistant (standing) | none suitable | Share rows on the boss's mailboxes; the assistant uses their own token; JMAP lists the boss's account as shared | Kin-side; engine **impl** |
| d2 | "Send as", "send on behalf of" | Cedar action `Identity.sendAs` / `Identity.sendOnBehalf` | Grants on the RFC 8621 Identity object → `resource.acl.maySendAs`; "on behalf" adds a `Sender:` header | Kin-side; engine **impl** (ran) |
| d3 | An agent or tool acting as the user for a task | Delegation JWT → `POST /oauth/token` exchange → token with `act`, `cap`, `amr: ["delegated"]`, `aal` of the actor, `dev` of the delegator | Default forbid on sending and admin actions `when { context has actor }`; audit `act.sub` | **impl** (ran: read allowed, send denied by the forbid). Limits: ≤ 24 h; no re-delegation (future, §3.3); creation only by CLI (`kith delegate`, `cli/main.rs:1747-1760`), no browser flow; capabilities not scoped to an API (§9.7 **draft**); the delegated token's memberships are evaluated at the actor's `aal` |
| e | Tenant administration delegated to a customer's admin | §10 grants: `{to, sets: ["Role::acme-*"], may: ["members"], redelegate}` and delegated roots | v1: `tenant_member.role = admin` → `context.caller.adminOf`; policy `tenant-admin` | §10: **draft**. Implemented from it: only the `org`/`pol` provenance claims and `kith policy why` (§10 status line, §10.12). Hub supports one `policy_org` (`hub/lib.rs:111`) |
| f | Public links with expiry and password | none. The principal type is fixed to `User` | `link` rows (random token, `expires_at`, argon2 password hash); Kin validates, then asks Cedar with a synthetic principal `link:<id>`, `context.caller.kind = "link"` and `context.linkOk` | Kin-side; engine **impl** (ran). Anonymous or capability principals in Kith: **missing** |
| g | Service accounts, API keys, agents | An identity with a software device key (`caps: ["session"]`); session chain → token exchange with `audience=api://kin`. Token: `aal: 1`, `amr: ["swk"]` | Bind the DID to a service account (`context.caller.kind = "service"`); a tenant admin approves it | Session-chain exchange: **impl** (ran). `agent` device kind (`amr: agent`, AAL1, `session` only): **unreleased working tree**. Static API keys, `client_credentials`: **missing** |
| h | Per-app scopes for third-party clients admitted by the org | `scope` is copied into the access token unvalidated beyond requiring `openid` (`hub/oidc.rs:587-590`, `1103`); consent is remembered per identity, client and scope; unknown scopes show as "Scope: name" (`hub/pages/consent.html:50`); `client_id` claim | Scope vocabulary (`kin.mail.read`, `kin.mail.send`, `kin.calendars`, …) enforced by a forbid on `context.client.scopes` unless `context.client.firstParty` (policy `third-party-scopes`, ran) | Pass-through: **impl** (my token carried `kin.mail`). Admission: clients file + restart, or RFC 7591 with the operator's token: **impl**. Request-and-approve queue, `POST /v1/admin/clients` (§7.2.1): **draft**. A registered client cannot get `aud: api://kin`: **missing**. Per-audience claim release: **missing** (roadmap) |
| i | Revocation | KEL `revoke_device`; hub session end; revocation chain (org mode) | Rows for shares and tenant roles | See §4.5 |
| j | End-to-end encrypted shared folders | `kith_core::vault` | Not in v1 | See §4.6 |

### 4.5 Revocation: what, how, how fast

| Revoked thing | How | Takes effect at Kin |
|---|---|---|
| A share, a tenant role, a team membership (Kin rows) | delete the row | next request |
| A device | `revoke_device` in the KEL, signed by the manage policy or the device itself (`core/kel.rs:405-412`) | Hub: SSO session unusable and refresh refused at once. Issued access tokens: until `exp`, at most 900 s + 60 s. Embedded Kin can check `hub.resolve()` per request: immediate |
| A hub session | `GET /oauth/logout`; admin `DELETE /v1/admin/sessions/{sid}` or `…/identities/{did}/sessions` (`hub/admin.rs:177-210`) | Codes and refresh tokens die at once; back-channel logout token to clients that registered a URI, "best effort and not retried" (§7.6); access token ≤ 15 min |
| A bundle membership, file mode | edit the file | Hub reloads on change; holders of live tokens keep the old groups until the next issue (≤ 15 min) |
| A membership, org mode | new `policy_root` (eventual), or a `member {id, set}` revocation, which needs the manage policy (`core/revoke.rs:117-121`) | Hub: next issue. A follower: on receipt. Token `groups` are "a cache"; a verifier "MUST recompute memberships from a slice" (§8.7) |
| A principal, a token (`jti`), a device via the org | `principal`, `token`, `device` revocations; a revoke-only device may sign these (§8.7) | Followers only: on receipt of the entry (SSE push), bounded by the heartbeat (15 s default, `hub/lib.rs:160`) and the follower's staleness budget |
| A third-party client's consent | admin `DELETE /v1/admin/grants/{did}/{client_id}` (`hub/admin.rs:264-275`) | Refresh tokens die; no user-facing page yet (§7.14) |
| A delegation | expiry (≤ 24 h); revoke the delegator's device (the token's `dev`) or the actor (org mode: `hub/lib.rs:1218`) | Hub refuses the next exchange; issued tokens ≤ 15 min |

### 4.6 The vault (j)

API, `core/vault.rs` (305 lines, 4 unit tests) [V]:

```rust
ExchangeKey::generate() / from_bytes([u8; 32]) / to_bytes() / public_did_key() -> String   // X25519, did:key:z6LS…
seal(to_xkey: &str, aad: &[u8], plaintext: &[u8]) -> Result<SealedBox>;  open(key, aad, &SealedBox) -> Result<Vec<u8>>
GroupKeyring::new(group) / advance() -> u64 / snapshot_key() -> [u8; 32] / temporal_key() -> TemporalKey / rekey()
GroupKeyring::encrypt(&self, plaintext) -> Result<Envelope>
GroupKeyring::share_with(&self, member: &KeyState) -> Result<Vec<SealedBox>>               // one box per device with an xkey
TemporalKey::key_at(revision) -> Option<[u8; 32]> / decrypt(&Envelope) / open_share(&ExchangeKey, group, member_did, &SealedBox)
```

Maturity:

| Aspect | State | Source |
|---|---|---|
| Key schedule | Skip ratchet via `skip_ratchet` 0.3 (last release 2023-07-19, crates.io [V]); join-later, skip-ahead, re-key tested | `core/vault.rs:237-305` |
| Sealing | X25519 + HKDF-SHA256 + ChaCha20-Poly1305, "HPKE-shaped"; "production should switch to RFC 9180 HPKE proper" | `core/vault.rs:75-76` |
| Sender authentication | none ("the vault's `SealedBox` has no sender authentication") | roadmap |
| Conformance vectors | none ("no shared vectors yet for … vault") | roadmap |
| Hub support | no endpoints or storage for keyrings or sealed boxes; no steward implementation | route table `hub/lib.rs:1366-1466` |
| Browser users | A browser sign-up device has `xkey: None` (`hub/signup.rs:217-226`), so `share_with` yields nothing for it | [V] |
| JS / WASM | none; `now()` traps in wasm, though the vault functions themselves do not call it | §1.4 |
| Files | `Envelope` is JSON with a base64url ciphertext, whole plaintext in memory; no chunking or streaming | `core/vault.rs:151-158` |
| WNFS | "integrate with rs-wnfs rather than reimplement it" is the plan (§6.5), milestone 6, not started | spec, roadmap |

**Recommendation.** No E2EE in v1. Keep the storage layout compatible (content-addressed blobs, per-folder key id column), and revisit when Kith has device exchange keys for passkey users and vectors.

---

## 5. Hub embedding

### 5.1 It embeds

```rust
pub struct HubConfig { pub issuer, pub data_dir, pub bundle_path, pub rp_id, pub origins, pub clients: Vec<oidc::Client>,
    pub upstreams, pub registration_token, pub policy_org, pub beacon, pub heartbeat_secs, pub login_limit, pub register_limit,
    pub totp_limit, pub behind_proxy, pub admin_token, pub admin_role, pub signup: bool, pub signup_limit, pub join_limit,
    pub work_limit, pub contacts }                                          // hub/lib.rs:94-141
impl HubConfig { pub fn new(issuer: impl Into<String>, data_dir: impl Into<PathBuf>) -> Self }   // :145
impl Hub { pub fn open(cfg: HubConfig) -> anyhow::Result<Arc<Self>> }                            // :399
pub fn router(hub: Arc<Hub>) -> Router                                                           // :1366
pub async fn serve(cfg: HubConfig, addr: &str) -> anyhow::Result<()>                             // :1468
pub async fn heartbeat_loop(hub: Arc<Hub>)                                                       // hub/org.rs:265
pub fn set_brand(name: &str)                                                                     // hub/pages.rs:21
```

`Hub::open` (`hub/lib.rs:399-481`) creates the data directory, generates or loads `hub-key.json` (Ed25519), `hub-rsa-key.json` (RSA-2048), `hub-secret.json`, `hub-revoker.json`, opens `hub.sqlite` (WAL), and loads and re-verifies **every** KEL from `kels/` into memory. `serve` adds two background tasks, the heartbeat loop and a 60-second store sweep (`hub/lib.rs:1471-1482`); an embedder spawns them itself.

What I ran, on one port, over real HTTP [V]:

```rust
let mut cfg = HubConfig::new("http://localhost:47110", data_dir.join("hub"));
cfg.signup = true;
cfg.clients = vec![Client {
    client_id: "kin-web".into(), name: Some("Kin".into()),
    redirect_uris: vec!["http://localhost:47110/auth/callback".into()],
    post_logout_redirect_uris: vec!["http://localhost:47110/".into()],
    audience: Some("api://kin".into()),
    consent: Consent::Implied,
    id_token_signed_response_alg: "EdDSA".into(),      // no RSA signing of ID tokens
    ..Default::default()
}];
kith_hub::pages::set_brand("Kin");
let hub = Hub::open(cfg)?;
tokio::spawn(kith_hub::org::heartbeat_loop(hub.clone()));
// + a 60 s loop calling hub.store.sweep(now())

let app = Router::new()
    .route("/", get(spa_shell))
    .route("/auth/callback", get(spa_shell))
    .route("/api/mailbox", get(api_mailbox))
    .with_state(api)
    .fallback_service(kith_hub::router(hub.clone()));      // everything else is the hub's
axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
```

Results: `GET /` served Kin's shell; discovery, `/signup`, `/whoami`, `/oauth/*`, `/v1/*` were the hub's; a software passkey signed up, ran code + PKCE, and the access token (`aud: api://kin`) opened Kin's API [V].

Constraints an embedder must know [V]:

| Constraint | Source | Consequence |
|---|---|---|
| The hub must sit at an origin root: `consent_url` is `/oauth/consent?…`, redirects go to `/whoami`, `/signup`; pages link to absolute paths | `hub/oidc.rs:802-804`, `hub/lib.rs:1352-1364`, `hub/pages/*.html` | No `nest("/id", …)`. Use `fallback_service`, a separate port, or a separate host |
| Paths the hub owns | `hub/lib.rs:1366-1466` | Kin avoids `/oauth/*`, `/v1/*`, `/whoami`, `/login`, `/signup`, `/enroll/*`, `/join/*`, `/ipfs/*`, `/.well-known/{openid-configuration,oauth-authorization-server,jwks.json}`. Kin's `/.well-known/jmap` and `/.well-known/webfinger` do not collide |
| `ClientIp` reads `ConnectInfo<SocketAddr>`; without it every client is `"local"` | `hub/lib.rs:1022-1047` | Serve with `into_make_service_with_connect_info` |
| Clients are fixed at `Hub::open`; `Store::put_client` is `pub(crate)` | `hub/oidc.rs:366-369`, `hub/store.rs:468` | Adding a client at runtime means the HTTP registration endpoint or re-opening the hub |
| `Hub::open` is synchronous: blocking I/O and RSA key generation | `hub/lib.rs:399-481` | Call it before the runtime starts or in `spawn_blocking` |
| State is one SQLite connection behind a `Mutex`; KELs in a `HashMap`; challenges, sign-ups, enrollments and joins in memory | `hub/store.rs:59-61`, `hub/lib.rs:249-258` | One hub instance per data directory. No horizontal scaling |
| Pages are compiled in; only the brand name changes (≤ 40 letters, digits, spaces) | `hub/pages.rs:8-28` | The hub's pages cannot be skinned |

Same-origin embedding also means a script-injection bug in Kin's app could drive hub endpoints with the `kith_session` cookie (`Path=/; HttpOnly; SameSite=Lax`, `hub/oidc.rs:759-762`). Acceptable for a demo on localhost. In production put the hub on its own origin.

### 5.2 Routes

From `hub/lib.rs:1366-1466` and `hub/oidc.rs:497-538` [V].

| Purpose | Method and path | Notes |
|---|---|---|
| Discovery | `GET /.well-known/openid-configuration`, `GET /.well-known/oauth-authorization-server` | `grant_types_supported`: `authorization_code`, `refresh_token`, `urn:ietf:params:oauth:grant-type:token-exchange`. `code_challenge_methods_supported`: `S256`. `scopes_supported`: `openid profile email phone groups work offline_access linked_account`. `acr_values_supported`: `urn:kith:acr:aal1..3`. No DPoP metadata (measured) |
| JWKS | `GET /.well-known/jwks.json` | EdDSA + RS256 keys |
| Authorize | `GET /oauth/authorize` | `response_type=code` only; PKCE S256 required for every client; `scope` must include `openid`; honours `prompt=none|login|consent`, `max_age`, `acr_values` |
| Login page post | `POST /oauth/login` | `{request_id, challenge_id, did or handle, factors}`; 20 per minute per address |
| Consent | `GET, POST /oauth/consent` | skipped for `consent: implied` clients |
| Token | `POST /oauth/token` (also `/v1/oauth/token`) | `authorization_code`, `refresh_token`, token exchange. Client auth: `client_secret_basic`, `client_secret_post`, `none` |
| Userinfo | `GET, POST /oauth/userinfo` | OIDC-issued tokens only |
| Registration (RFC 7591) | `POST /oauth/register` | Only with `registration_token` set; bearer = that token; random `client_id`; audience = `client_id`; consent explicit. No RFC 7592 |
| Logout | `GET /oauth/logout` | RP-initiated; back- and front-channel notices |
| Upstream providers | `GET /oauth/upstream/{id}/start`, `…/callback` | Telegram, Facebook presets |
| Token exchange (RFC 8693) | `POST /oauth/token` with `grant_type=urn:ietf:params:oauth:grant-type:token-exchange` | `subject_token_type` `urn:kith:params:oauth:token-type:session` or `…:delegation`; `actor_token` for delegation; `audience`; optional `totp` |
| Challenge login | `POST /v1/auth/challenge {did}` → `{challenge_id, message, expires_at}`; `POST /v1/auth/verify {challenge_id, audience, factors}` → token response | factors: `signature`, `webauthn`, `totp`. No CORS |
| Identity | `GET, PUT /v1/kel/{did}`, `GET /v1/did/{did}` | PUT is unauthenticated |
| Sign-up | `GET /signup`, `POST /v1/signup`, `/v1/signup/check`, `/v1/signup/{id}/key`, `/v1/signup/{id}/sig` | only with `cfg.signup` |
| Account page | `GET, POST /whoami`, `GET /login` (redirect), `GET /` | |
| Devices | `POST /v1/enroll…`, `GET /enroll/{id}`; `POST /v1/join`, `/v1/join/invite`, `/v1/join/{id}/{claim,device,approve,pop}`, `GET /join/{id}`, `/join/{id}/qr.svg` | |
| TOTP, co-signer | `POST /v1/totp/enroll`, `/v1/totp/confirm`, `DELETE /v1/totp`, `POST /v1/cosigner`, `/v1/cosign` | |
| Contacts | `POST, GET, DELETE /v1/contacts`, `POST /v1/contacts/confirm`, `PUT /v1/contacts/public`, `GET /v1/contacts/lookup` | 501 unless delivery is configured |
| Work | `POST /v1/work`, `GET /v1/work/{did}` | |
| Org, policy, revocations | `GET /v1/hub`, `POST /v1/hub/revoker`, `PUT /v1/blocks`, `GET /v1/blocks/{cid}`, `GET /ipfs/{cid}`, `GET /v1/policy/{org}`, `POST /v1/policy/{org}/slice`, `GET, POST /v1/revocations/{org}`, `GET …/heartbeat`, `GET …/events` | |
| Admin | `GET /v1/admin/{stats,identities,sessions,clients}`, `GET /v1/admin/grants/{did}`, the matching `DELETE`s | admin token, or a hub token in the admin role (`hub-admin` by default) |

### 5.3 A zero-configuration single-container demo

The user request that started this run adds: publish a Docker image so people can start it and play with it. For the identity part, that is what the embedded hub above provides. Checklist:

| Need | How | Note |
|---|---|---|
| A secure context for passkeys | The browser must open `http://localhost:<port>`. Not `127.0.0.1`, not a LAN address | Spec §7.9: "the hub must be reached as `http://localhost:PORT`, not `127.0.0.1`" [V]. WebAuthn needs a secure context, which `localhost` is [R] |
| Issuer = what the browser sees | `KIN_PUBLIC_URL`, default `http://localhost:8080`; the docs say `docker run -p 8080:8080` | `HubConfig.origins` defaults to the issuer's origin and passkey assertions are checked against it (`hub/lib.rs:150`, `814`). `-p 9000:8080` without the variable breaks sign-in |
| Redirect URIs | `http://localhost:8080/auth/callback` | Redirects must be https, loopback http, or a private-use scheme (`hub/oidc.rs:107-140`). A plain-http LAN hostname is refused at `Hub::open` |
| First user | `cfg.signup = true`; the person creates a passkey account at `/signup`; Kin makes the first account it sees the instance operator | Kin-side rule [P] |
| Rate limits behind Docker NAT | Raise or disable `cfg.signup_limit` (default 5 per hour per client address) and `cfg.login_limit` in demo mode | Every browser arrives from the bridge gateway address, so the sixth account in an hour is refused. `max: 0` turns a limit off (`hub/lib.rs:86-87`, `177-180`) |
| The first-party client | Built in code, as above: `audience`, `consent: implied` | |
| Background tasks | spawn the heartbeat loop and the sweep | |
| Persistence | One volume for the hub directory: `hub-key.json`, `hub-rsa-key.json`, `hub-secret.json`, `hub-revoker.json`, `hub.sqlite` (+ `-wal`, `-shm`), `kels/`, `revocations/` (observed) | Losing the keys invalidates every token; "both the log (`kels/`) and the handle (`hub.sqlite`) are needed to sign in" (§7.11) |
| No bundle | none needed; the hub starts with an empty engine (`hub/lib.rs:456-464`) | |
| Remote demo over plain HTTP | Does not work with passkeys. Document `ssh -L 8080:localhost:8080`, or ship an HTTPS option | |

Settings the image should expose for the identity part [P]:

| Variable | Default | Meaning |
|---|---|---|
| `KIN_PUBLIC_URL` | `http://localhost:8080` | The origin the browser uses. Becomes the embedded hub's issuer, RP id host and the client's redirect URI |
| `KIN_KITH_ISSUER` | unset | Set it to use an external hub; the embedded one is then not started |
| `KIN_KITH_CLIENT_ID` | `kin-web` | Kin's OIDC client at that hub (the hub's clients file must give it `audience` = `KIN_AUDIENCE`) |
| `KIN_AUDIENCE` | `api://kin` | The `aud` Kin accepts |
| `KIN_KITH_ORG` | unset | Pin an org: memberships only from tokens whose `org` matches (`AccessClaims::for_org`) |
| `KIN_OPERATOR_ROLE` | `kin-operator` | The org role that operates the instance (`god` in the owner's org) |
| `KIN_DATA` | `/data` | Volume; the embedded hub uses `/data/kith` |

Build notes: the embedded hub brings `rusqlite` with bundled SQLite and `ring` (through `rustls`), so the build stage needs a C toolchain. Kith's release workflow builds and tests `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu` only (`.github/workflows/release.yml`) [V]; a glibc base image for both architectures stays inside what Kith tests. A musl build is untested by Kith.

What stays open for a public deployment: sign-up is all-or-nothing. With `signup` on, anyone who reaches the hub can create identities ("only rate limited per address", roadmap); with it off, `PUT /v1/kel` still accepts them. Kin's invitation flow must therefore gate **accounts**, not identities (§2.6).

---

## 6. Browser client

### 6.1 The three ways to get an access token for `api://kin`

| Flow | How | Works for a browser app in v0.3.0? |
|---|---|---|
| OIDC code + PKCE | `/oauth/authorize` → hub login page (username-less passkey) → code → `/oauth/token` → `access_token` with `aud` = the client's `audience`, `id_token`, and `refresh_token` if `offline_access` was asked | Yes, if the code is redeemed **server-side** or from the hub's own origin. A cross-origin `fetch` to `/oauth/token` is blocked: preflight answered `405`, no `Access-Control-Allow-Origin` on any path (measured) [V]. CORS exists only in the unreleased working tree (§10) |
| `KithClient.loginWithPasskey` (`packages/js/src/client.ts:98-110`) | `POST /v1/auth/challenge {did}` then `POST /v1/auth/verify {challenge_id, audience, factors:[webauthn]}` | Only from a page on the hub's origin: no CORS, and the page's origin must be in `cfg.origins` and inside the passkey's RP id. Needs the DID and device id up front (not username-less). No refresh token, no SSO cookie: one passkey ceremony every 15 minutes |
| Token exchange with a session chain | A device signs a grant for an ephemeral session key (≤ 24 h); the session key signs single-use session tokens; each is exchanged for a 15-minute access token for any audience | In principle the best fit (the session key is proof of possession, no refresh tokens). In practice: no CORS; `kith-core` has only a software passkey signer (`DeviceSigner::Passkey` wraps `soft_assert`, `core/session.rs:142-151`), no real-WebAuthn signer; `SessionKey::create` calls `now()`, which traps in wasm (§1.4); the JS client has no grant code |

`packages/js` is not needed by a Rust/WASM client. Its browser entry (`@kith/auth/client`, `packages/js/src/client.ts`) is plain WebAuthn plus `fetch` and is a useful reference for the `navigator.credentials` calls. Its Cedar engine imports the Node build of `@cedar-policy/cedar-wasm` (`packages/js/src/authz.ts:7`); the roadmap notes that the package "exports raw `.ts`" with no build and that "its root entry is Node-only" [V].

### 6.2 Recommendation: backend for frontend

Kin's server is the OIDC client. The WASM app never sees a token.

1. `GET /auth/login` on Kin → 302 to `{issuer}/oauth/authorize?response_type=code&client_id=kin-web&redirect_uri=…&scope=openid offline_access&state=…&nonce=…&code_challenge=…&code_challenge_method=S256`.
2. The hub signs the user in (passkey), redirects to `/auth/callback?code=…&state=…&iss=…` (`iss` per RFC 9207, `hub/oidc.rs:777-786`).
3. Kin's server redeems the code at `/oauth/token` (server-to-server, no CORS), verifies the ID token and access token, creates its own session, and sets `__Host-kin_session` (`HttpOnly; Secure; SameSite=Strict`; without `Secure` and the prefix on `http://localhost`).
4. JMAP calls from the WASM app are same-origin with the cookie plus a CSRF defence (custom header and `Sec-Fetch-Site` check).
5. The server keeps the access token and refresh token per session and refreshes before expiry. Each refresh re-evaluates groups and roles and fails if the device was revoked (`hub/oidc.rs:1217-1266`), which bounds staleness at 15 minutes.
6. Third-party and native clients send `Authorization: Bearer <at+jwt>` to the same endpoints.

Why: RFC 10017 (BCP 212, "OAuth 2.0 for Browser-Based Applications", August 2026) says of the BFF pattern: "This architecture is strongly recommended for business applications, sensitive applications, and applications that handle personal data." (§6.1.4.3) [V]. A mail client renders hostile HTML, so keeping tokens out of script reach matters more here than in most apps.

Set `min_aal: Some(2)` on the `kin-web` client (`hub/oidc.rs:162-164`, enforced at `988-1001`): a passkey with user verification is AAL2 by default, and it closes the v0.3.0 hole where a TOTP code alone could complete `/oauth/login` (§9.1).

Register a `backchannel_logout_uri` so that hub-side sign-out and admin session ends reach Kin (§7.6; must be https or loopback http).

### 6.3 Refresh

| Property | v0.3.0 | Source |
|---|---|---|
| Issued | only with scope `offline_access` | `hub/oidc.rs:1156-1169` |
| Rotation | every use; the old token is refused ("unknown or used refresh token", measured) | `hub/oidc.rs:1223-1228` [V] |
| Lifetime | 30 days, **reset on every rotation**; no absolute cap; no reuse detection or family revocation | `REFRESH_TTL`, `hub/oidc.rs:55`, `1165`; roadmap |
| Dies when | the device is revoked, the linked account is unlinked, hub logout, admin session end, consent withdrawn | `hub/oidc.rs:1232-1253`, `1298-1305` |
| Hub SSO cookie | `kith_session`, 12 h, `HttpOnly; SameSite=Lax` | `hub/oidc.rs:52-53`, `759-762` |
| Silent re-authorization | `prompt=none` with the cookie returned a code with no page (303, measured) | [V] |

RFC 10017 §6.3.2.3 requires, for refresh tokens given to browser-based clients, that the server "MUST NOT, upon issuing a rotated refresh token, extend the lifetime of the new refresh token beyond the lifetime of the initial refresh token" [V]. The hub does extend it. With a BFF the refresh token is not in the browser, so this is a hardening item rather than a blocker.

### 6.4 Step-up

- `acr_values=urn:kith:acr:aal2|aal3` on `/oauth/authorize`; the least strict listed value wins and is combined with the client's `min_aal` (`hub/oidc.rs:602-605`, `483-493`). With an AAL2 session, asking for `aal3` rendered the login page with `min_aal: 3`; with `prompt=none` the answer was `login_required` (measured) [V].
- `max_age=N` reuses a session only if it authenticated within N seconds (`hub/oidc.rs:606`, `627`); `prompt=login` always asks.
- The ID token carries `acr` (`urn:kith:acr:aalN`), `amr`, `auth_time`. The access token carries `aal` and `amr` only.
- A browser passkey device is declared `aal: 2` (`hub/signup.rs:222`). AAL3 needs a `hardware` device with a per-use activation factor (spec §1.3.3), which a browser user cannot enroll. So for people, step-up in practice means **recency**, not a higher level: use `max_age` or `prompt=login`, and have the BFF keep `auth_time` from the ID token, because bearer-only clients cannot show it (no `auth_time` in access tokens, and no RFC 9470 challenge support).

### 6.5 DPoP and sender-constraining

None. `cnf` is always `None` (`hub/lib.rs:962`); spec §3.5 lists "DPoP (RFC 9449) binding" under "Planned"; §7.14 lists "DPoP-bound tokens" as not implemented; the discovery document has no `dpop_signing_alg_values_supported` (measured) [V]. Access tokens and refresh tokens are bearer tokens. Chain tokens (session tokens) are proof-of-possession by construction, but they are exchanged for bearer access tokens.

---

## 7. Test and development tokens

All three ways below are in one test file that compiles and passes against v0.3.0 (3 tests) [V].

| Way | Needs | Time per test (debug) | Use for |
|---|---|---|---|
| 1. `HubSigner::generate()` as a test issuer; hand its `jwks()` to the code under test | `kith-core` only | 0.01 s | Almost everything: arbitrary `sub`, groups, roles, `aal`, `act`, `cap`, expiry, wrong audience |
| 2. In-process hub: `Hub::open`, `hub.put_kel`, `hub.issue(&Authn { … }, aud, None)` | `kith-hub`, a temp dir | 2.2 s (RSA key generation; faster with the profile overrides of §1.2) | Groups and roles computed from a real bundle, rules included |
| 3. Session chain exchanged at `/oauth/token` through `kith_hub::router(hub).oneshot(req)` | as 2, plus `tower` | 1.2 s | End-to-end: device keys, the token endpoint, delegation |

```rust
use kith_core::token::{verify_access_token, AccessClaims, Actor, HubSigner};
use kith_core::session::Capability;
use kith_core::util::{now, random_id};

const ISS: &str = "http://localhost:47120";
const AUD: &str = "api://kin";

struct TestIssuer(HubSigner);

impl TestIssuer {
    fn new() -> Self { TestIssuer(HubSigner::generate()) }               // core/token.rs:119
    fn jwks(&self) -> serde_json::Value { self.0.jwks() }                // core/token.rs:132
    fn token(&self, sub: &str, groups: &[&str], roles: &[&str], edit: impl FnOnce(&mut AccessClaims)) -> String {
        let iat = now();
        let mut attrs = serde_json::Map::new();
        attrs.insert("aal".into(), 2.into());
        let mut c = AccessClaims {
            iss: ISS.into(), sub: sub.into(), aud: AUD.into(), iat, exp: iat + 900, jti: random_id(),
            client_id: Some("kin-web".into()), scope: Some("openid".into()), org: None, pol: None,
            groups: groups.iter().map(|g| g.to_string()).collect(),
            roles: roles.iter().map(|r| r.to_string()).collect(),
            attrs, aal: 2, amr: vec!["hwk".into(), "user".into()], dev: Some("dev_test".into()),
            act: None, cap: None, cnf: None,
        };
        edit(&mut c);
        self.0.issue(&c).unwrap()                                        // core/token.rs:124
    }
}

#[test]
fn tenant_admin_only() {
    let hub = TestIssuer::new();
    let admin = hub.token("did:kith:ada", &["staff"], &["tenant-admin"], |_| {});
    let c = verify_access_token(&admin, &hub.jwks(), ISS, AUD, now()).unwrap();
    assert_eq!(c.roles, ["tenant-admin"]);

    let delegated = hub.token("did:kith:ada", &[], &[], |c| {
        c.act = Some(Actor { sub: "did:kith:agent".into(), act: None });
        c.cap = Some(vec![Capability::new("Mailbox.*")]);
    });
    let c = verify_access_token(&delegated, &hub.jwks(), ISS, AUD, now()).unwrap();
    assert_eq!(c.act.unwrap().sub, "did:kith:agent");

    let expired = hub.token("did:kith:ada", &[], &[], |c| c.exp = now() - 3600);
    assert!(verify_access_token(&expired, &hub.jwks(), ISS, AUD, now()).is_err());
}
```

The in-process variants:

```rust
let mut cfg = kith_hub::HubConfig::new(ISS, dir.join("data"));
cfg.bundle_path = Some(dir.join("bundle.json"));
let hub = kith_hub::Hub::open(cfg)?;                                           // hub/lib.rs:399
hub.put_kel(&st.did, log)?;                                                    // :559
let authn = kith_hub::Authn { st: st.clone(), dev: Some("laptop".into()), aal: 2,
    amr: vec!["hwk".into(), "user".into()], auth_time: now(), alias: None, attrs: Default::default() };  // :218-231
let token = hub.issue(&authn, AUD, None)?["access_token"].as_str().unwrap().to_string();   // :976
let claims = verify_access_token(&token, &hub.jwks(), ISS, AUD, now())?;       // roles and groups from the bundle

// or change the claims first:
let mut claims = hub.access_claims(&authn, AUD, None)?;                        // :894
claims.scope = Some("kin.mail.read".into());
let token = hub.signer.issue(&claims)?;                                        // Hub.signer is pub, :246

// or the real exchange:
let session = SessionKey::create(&st.did, st.device("laptop").unwrap(), DeviceSigner::Key(&laptop.secret), 3600)?;
let proof = session.session_token(ISS, json!({}))?;
// POST /oauth/token  grant_type=urn:ietf:params:oauth:grant-type:token-exchange
//                    subject_token=<proof>  subject_token_type=urn:kith:params:oauth:token-type:session  audience=api://kin
```

Make the issuer, audience and JWKS source injectable in Kin's resource-server code so way 1 needs no network. For local development, the Docker image's embedded hub plus a `kin dev token --sub … --role …` command that signs with the embedded hub's key covers the manual case [P].

---

## 8. Identity, mail addresses and domains

### 8.1 What Kith offers

| Mechanism | What it proves | Properties | Source |
|---|---|---|---|
| Public alias: `alias_link {alias}` in the root's KEL + a back-link on the alias side | Both sides consent: the root names `mailto:ada@example.com`, and the host names the root | Signed by the manage policy; permanent and public in a mirrored log; resolution fails closed on ambiguity | spec §5.1, §5.1.1; `core/kel.rs:420-431`; `core/resolve.rs` |
| Back-link forms | WebFinger at `https://{host}/.well-known/webfinger?resource=acct:u@h` with a link `rel: "urn:kith:root"`, `href: "did:kith:…"`, property `urn:kith:hub`; DNS TXT at `_kith.{host}`: `did=did:kith:…;hub=https://…`; did:web `alsoKnownAs` | **DNS vouches only for the host's own aliases (`https://{host}`, `did:web:{host}`), "not for accounts at the host".** A `mailto:` alias resolves through WebFinger only | §5.1.1 table; `core/resolve.rs:132-167` |
| Verified contact | The identity received a 6-digit code at the address | Private by default; one identity per address at a time ("whoever proves control of an address last holds it"); stale after 365 days; released only as an ID-token claim and a signed attestation, never in `attrs` | §7.8.2; `hub/contacts.rs` |
| Directory attribute | The org (or whoever edits the bundle) says `email = …` | Goes into `attrs.email`; a bundle change per user | §4.1 |
| Private alias | An unlinkable `did:key` with a hiding commitment in the KEL, provable on demand | Not relevant to hosted mail | §5.2 |

### 8.2 How a hosted address should relate to a `did:kith`

**Recommendation: Kin is the authority for addresses in the domains it hosts.**

- The binding is a row: `address → {tenant, kind, target principal or list}`, written by a tenant admin, who is authorized because the tenant proved control of the domain (§8.3). Kin looks up addresses by `sub`; nothing about addresses needs to be in the token.
- JMAP `Principal.email` and `Identity.email` come from that table.
- **Optional public proof.** A user who wants `ada@example.com` to resolve to their root for anyone signs `alias_link mailto:ada@example.com`, and Kin serves the WebFinger back-link for hosted domains. The catch is in §5.1.1: the lookup goes to `https://example.com/.well-known/webfinger`, the domain's own web origin, not to the mail host. The customer must route or proxy that path to Kin. There is no DNS indirection for WebFinger [R, RFC 7033] and Kith defines none.
- **Verified contacts** are for addresses Kin does not host: a recovery or notification address at another provider.

Why not the alternatives:

| Alternative | Problem |
|---|---|
| `alias_link` as the binding | Needs the user's manage key for every address (a passkey ceremony), cannot be done by an admin, publishes address ↔ DID forever in a mirrored log (the hub itself keeps provider links out of the log for that reason, §7.11), and reassigning `info@` needs the previous holder to unlink |
| Verified contact as the binding | Circular: the code is delivered to a mailbox Kin hosts, so it proves what Kin already decides. One holder per address is wrong for shared mailboxes and lists. Needs the hub's delivery to be wired to Kin's SMTP |
| `email` in the bundle directory | A bundle write per user; a signed `policy_root` per user in org mode |

One consequence worth stating: because an account is bound to a DID by a Kin row, a tenant admin can **rebind** a mailbox to a new DID when a user loses their only passkey. Kith alone cannot recover such an identity from a browser (§9.2).

### 8.3 Kin's "domain verified by DNS" and Kith's DNS back-links

They are the same kind of record with different claims.

| | Kin's verification | Kith's back-link (§5.1.1) |
|---|---|---|
| Record | a TXT under an underscore label | TXT at `_kith.<domain>`: `did=did:kith:…;hub=https://…` (`core/resolve.rs:23`, `190-210`) |
| Claim | "tenant T may host mail for this domain" | "the DNS of this host names root X as the identity of `https://<domain>`" |
| Complete when | Kin sees the record | **Both** directions hold: the record, and `alias_link https://<domain>` in X's KEL. "Either alone proves nothing" |
| Verifiable by | Kin only | anyone |
| Key custody | none | X's manage keys must stay alive |
| DNSSEC | Kin's choice | not validated (roadmap, "Alias back-links") |

The owner's own domains already carry Kith back-links: the org KEL links `https://cartercole.com` and `https://cartercole.net`, and `dns/kith-backlinks.sh` writes `_kith.<domain>` TXT records naming the org (`cartertech-root/CEREMONY.md` steps 8 and 9; step 9 was "pending" on 2026-11-15) [V].

If Kin records an org DID for a tenant, the DNS half alone already proves DNS control **to Kin**: only someone who controls the zone can make it name that tenant's DID. The KEL half adds public, third-party verifiability.

**Recommendation.**

1. Default proof: Kin's own random token (for example `_kin-challenge.<domain> TXT "kin-domain-verification=<token>"`), no keys to keep.
2. Accept as an equivalent proof: a Kith back-link whose `did=` is the org DID the tenant registered, checked in both directions with `kith_core::resolve` (`lookups("https://<domain>")` → `from_txt` → fetch and `verify_log` the KEL → `links_back` → `unique`). About 50 lines plus a TXT lookup. The owner's own deployment then needs no extra record.
3. Make the back-link the default once §10 exists, because a grant's `to` would be the tenant's org DID.

The alternative, Kith back-link as the only proof, loses today: every tenant would need an org identity whose keys outlive staff changes; a browser-made identity has one passkey as its manage key and "there is no recovery from a browser" (roadmap, "Browser accounts"); nothing in v0.3.0 consumes a tenant org DID; and the record would still not make mail addresses resolvable.

The setup check Kin shows (MX, SPF, DKIM, DMARC, the verification record) can list the Kith back-link and the WebFinger route as optional rows.

---

## 9. Gaps and risks

### 9.1 In Kith, not production ready, and Kin would depend on it

| # | Gap | Evidence | Effect on Kin | Mitigation now |
|---|---|---|---|---|
| 1 | The project calls itself "a draft spec with a working reference implementation. It is not production ready." "Formats will change until v1." "Kith" is a working name; whether `did:kith` becomes a did:webvh profile is open | `README.md:207-210`, `spec/README.md:9`, roadmap open questions 1 and 4 [V] | Stored DIDs, `urn:kith:*`, `_kith` records and token formats may change | Surrogate keys; DID in one column; issuer, audience and claim mapping behind one module |
| 2 | **In v0.3.0 a TOTP code alone starts a session** on `/oauth/login` and `/v1/auth/verify`. Fixed only in the unreleased tree | `CHANGELOG.md` "Unreleased" (working tree); `hub/lib.rs:837-842` at the tag [V] | An identity that enrolled TOTP can be entered by guessing codes (5 tries per 15 min) | `min_aal: 2` on Kin's client; the `humans-need-aal2` forbid; ask for a release |
| 3 | Hub state: one SQLite connection behind a mutex; all KELs in memory, re-verified at start; in-memory challenges, sign-ups, joins; every lock is `.unwrap()`ed, so one panic poisons it | `hub/store.rs:59-61`, `119-122`; `hub/lib.rs:249-258`, `428-435`; roadmap "Hub exposure" [V] | Single instance only; no HA; restart loses in-progress sign-ins | External hub for production; embedded only for the all-in-one image |
| 4 | Unauthenticated, unlimited `PUT /v1/kel`, `PUT /v1/blocks`, `GET /v1/hub`; rate limits only on login, registration, TOTP, sign-up, join, work, contacts | `hub/lib.rs:1062-1071`; roadmap [V] | Disk and memory exhaustion through the embedded router | Put a rate-limit and body-size layer in front of the fallback service |
| 5 | Hub speaks plain HTTP; no audit log; 500 responses include internal error text | spec §7.9; roadmap [V] | TLS and audit are Kin's or the proxy's job | Terminate TLS in front; log at Kin |
| 6 | Access tokens: bearer only (no DPoP); every `attrs`, `groups`, `roles` regardless of scope; no `auth_time`; `client_id` absent outside OIDC; EdDSA only | §2.2, §2.4 [V] | Third-party tokens over-share; no proof of recency for bearer clients; generic RFC 9068 validators may refuse them | BFF for first party; treat third-party clients as a later phase |
| 7 | Audiences: any string is minted; no registry; no RFC 8707; registered clients cannot target an API | §2.5 [V] | Third-party clients cannot get `aud: api://kin` without a hub restart | Configured clients only |
| 8 | Refresh tokens: no reuse detection, no absolute lifetime | `hub/oidc.rs:1165`; roadmap [V] | Not BCP 212 conformant for public browser clients | BFF |
| 9 | Browser accounts: one passkey is the manage key; no recovery from a browser; no device removal on the account page; no name or email; sign-up is open or closed, nothing between | spec §7.11 "Limits"; roadmap "Browser accounts" [V] | A lost passkey is a lost identity. For mail this is the main product risk | Account ↔ DID rebinding by a tenant admin; encourage a second device through `/whoami` "Add a device" |
| 10 | No CORS in v0.3.0 | measured; §10 [V] | Public-client SPA flow impossible cross-origin | BFF |
| 11 | Engine: no resource parents; no batch call; cost linear in the bundle's sets; positional policy ids; private `PolicySet`; no Rust `Principal` from claims | §2.3, §3 [V] | Kin writes a shim | §2.3, §3.4 |
| 12 | A skipped forbid when its condition errors (Cedar semantics), with no schema to catch it | §2.3 experiment; spec §8.8, §9 intro [V] | A missing attribute can fail open | `unless { has … }` forbids; deny on `errors`; validate against Kin's schema in CI |
| 13 | §9 schemas and §10 delegated administration are drafts; object hierarchy and per-object grants "not covered"; delegation capabilities and delegation tokens are not bound to one API | §2.7, §4 [V] | Sharing, tenants and hierarchy are Kin-side | §4 |
| 14 | Dependency advisories inherited through `kith-core`: `rsa` 0.9.10, RUSTSEC-2023-0071 (Marvin), now `patched = [">= 0.10.0"]`, and `rsa` 0.10.0 was published 2026-11-08, so the roadmap's "No patched version exists" is out of date; `crypto-bigint` 0.5.5, RUSTSEC-2026-0387, patched `>= 0.7.6` | RustSec advisory DB files, crates.io [V]; roadmap | `cargo audit` on Kin reports both | Set the client's ID-token algorithm to `EdDSA` so the hub never RSA-signs for Kin; track Kith's RustCrypto upgrade |
| 15 | `kith-core` is monolithic: a resource server compiles the vault, beacons, OpenTimestamps, RSA, BLS (150 crates); no wasm story | §1 [V] | Build time, audit surface | Accept; propose features |
| 16 | Vault is primitives only | §4.6 [V] | No E2EE in v1 | Defer |
| 17 | Hub pages cannot be themed or translated | `hub/pages.rs` [V] | "Skinnable" stops at the sign-in pages | Accept for v1; the brand name is settable |
| 18 | Embedded org mode defaults produce heartbeats no default follower accepts | §2.2 trap 2 [V] | Everything denied | Set `cfg.beacon`, or `require_beacon: false` on a trusted private link |
| 19 | A v0.3.0 reader cannot parse a KEL that contains an `agent` device (unknown enum variant, `core/kel.rs:29-40`) once the unreleased kind ships | working-tree diff of `core/kel.rs` [V] | A Kin pinned to 0.3.0 against a newer hub rejects such identities | Keep Kin and the hub on the same Kith version |
| 20 | Not on crates.io; the crate name `kith` is taken there | §1.1 [V] | Git dependency only; Kin itself cannot be published to crates.io with a git dependency | Fine for an application |

### 9.2 What Kin needs that Kith lacks: proposed roadmap items

Ordered by how much Kin is blocked without them.

| # | Proposed item | Where | Why Kin needs it |
|---|---|---|---|
| R1 | Cut a release with the unreleased work: TOTP-alone fix, CORS (§7.1.1), `agent` devices, admin role needs AAL2 | whole repo | A pin Kin can ship |
| R2 | `Resource { parents: Vec<(String, String)> }` and extra entities in `Engine::authorize`; spec §4.2 text and vectors in all three implementations | `core/authz.rs`, spec §4.2, §9.10 | `resource in Folder::"x"`; removes Kin's flattening |
| R3 | `Engine::authorize_many(&Principal, &[(action, &Resource)], ctx)` building entities once; do not rebuild set entities per call | `core/authz.rs:241-250`, `325-353` | Row-level pages; `myRights` |
| R4 | `impl From<&AccessClaims> for Principal` (the JS `principalFromClaims`), and policy ids from `@id` in `Engine::new` | `core/token.rs`, `core/authz.rs:203-206` | Removes the easiest mistake (§2.3) |
| R5 | Entity-reference values specified: §4.2, §9.7 projection, `cedar-values.json` | spec, vectors | Typed ACLs (`Set<User>`) instead of strings |
| R6 | Audience registry: registered resource servers, per-client allowed audiences, RFC 8707 `resource`, per-audience claim release; registered clients able to target an API audience; §7.2.1 admission queue | `hub/oidc.rs`, spec §7.2.1, roadmap "Audiences" | Third-party API clients admitted by an org |
| R7 | `auth_time` in access tokens; RFC 9470 step-up challenge values documented | `core/token.rs`, `hub/lib.rs:894-964` | Recent-authentication checks for bearer clients |
| R8 | Refresh-token family with reuse detection and an absolute lifetime; DPoP | `hub/oidc.rs:1217-1266` | BCP 212; public clients |
| R9 | Sign-up gating: invitation tickets or an embedder hook; credentials or limits on `PUT /v1/kel` | `hub/signup.rs`, `hub/lib.rs:1062` | Public deployments |
| R10 | Browser account lifecycle: recovery with the recovery key from a browser, device removal, a second passkey prompt, name and verified email at sign-up | spec §7.11, §7.13, §7.14 | Mail users lose devices |
| R11 | A store trait with a Postgres backend; KELs and in-progress flows in the store | `hub/store.rs`, `hub/lib.rs:249-258` | More than one hub instance; Kin's storage is Postgres |
| R12 | §10 delegated administration (grants, delegated roots, `assign` device cap), then multi-org or per-tenant orgs | spec §10, milestone 8 | Tenant admins as a signed chain instead of Kin rows |
| R13 | §9 schemas with `kith bundle check` validation; a decision on the reserved names `User`, `Group`, `Role` | spec §9, open question 1 | Publish-time validation of Kin's policies; capabilities scoped to Kin |
| R14 | Delegations bound to an audience; a browser flow to create and list them; longer-lived, renewable delegation for agents | spec §3.3, §3.4 | Agents that act for a user |
| R15 | Account resolution for hosted mail domains: a DNS-level pointer from `_kith.<domain>` to a WebFinger endpoint or to an org that vouches for accounts | spec §5.1.1 | `mailto:` aliases without touching the customer's web server |
| R16 | Clock abstraction and cargo features in `kith-core` (`verify`, `authz`, `vault`, `dag`, `beacon`); `getrandom/js` under `cfg(wasm32)` | `core/util.rs:22-27`, `crates/kith-core/Cargo.toml` | WASM clients; smaller resource-server builds |
| R17 | Vault: exchange keys for passkey users, HPKE (RFC 9180), sender authentication, vectors, chunked content, hub storage for sealed keys | spec §6, `core/vault.rs` | E2EE shared folders |
| R18 | Page theming and localisation for the hub | `hub/pages.rs` | "Skinnable" sign-in |
| R19 | A Rust revocation feed client (the JS `HubFeed`) | `packages/js/src/revoke.ts` → Rust | Org-mode resource servers |
| R20 | RustCrypto generation upgrade (`rsa` 0.10, `p256`/`k256` 0.14, `crypto-bigint` ≥ 0.7.6) | `Cargo.toml` | Clears both advisories |

Outside Kith but touching identity: legacy mail clients. RFC 8620 §8.2 says Basic authentication is "NOT RECOMMENDED" and that services using it should require "a unique 'app password'" per client [V]. IMAP and SMTP submission clients need either SASL OAUTHBEARER (RFC 7628 [V, title only]) with Kith access tokens or app passwords, and Kith has no long-lived bearer credential. If Kin supports those protocols, app passwords would be a second credential store beside Kith. That is a decision for the owner.

---

## 10. Where the main checkout's working tree differs from v0.3.0

`HEAD` of the main checkout **is** v0.3.0 (`ff34a00`). On top of it: 21 modified files (+1063 −115) and 5 untracked files (`hub/cors.rs`, `hub/handoff.rs`, `hub/pages/handoff.html`, `hub/pages/phone.js`, `tests/handoff.rs`; 1,269 lines) [V, `git diff --stat`, `git status`]. From the diff and the "Unreleased" changelog entry:

| Change | Matters to Kin because |
|---|---|
| **A one-time code alone no longer signs in** (spec §2.3): TOTP is checked only after another factor of the same request verified | Security fix; §9.1 item 2 |
| **CORS** (new §7.1.1, `cors::layer` on the router): discovery and JWKS allow any origin; `/oauth/token` and `/oauth/userinfo` allow the web origin of any registered redirect URI | Makes a cross-origin public-client SPA possible. Not needed for the BFF |
| **Agent devices**: `DeviceKind::Agent`, always AAL1, `session` cap only, enforced by the key log; logins carry `amr: agent`; `kith device add --kind agent` | The right device kind for Kin service accounts; lets a policy require or exclude agents. Also the compatibility trap of §9.1 item 19 |
| **Admin role needs AAL2** (`ADMIN_MIN_AAL`) | Hardening of the hub admin API |
| **Sign in with your phone** (new §7.14): QR code on the login and account pages, `/v1/handoff…` routes, session capped at AAL2 | Better demo experience on a desktop whose passkey lives on a phone; adds routes under `/v1/handoff` and `/handoff/{id}` to the list in §5.1 |
| Rate limits count an IPv6 /64; client address behind CloudFront (`--cloudfront-secret`) | Deployment detail |
| `Store::delete_totp` and TOTP-session bookkeeping removed | Internal |

None of it changes the `kith-core` functions the resource-server recipe uses.

---

## Appendix A. Experiments

All under `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-kith/`. The scratchpad can be cleared; the results are in this report.

| Path | What it shows |
|---|---|
| `kith-v0.3.0/` | The clone of the tag (untouched) |
| `wasm-check.log` | `cargo check -p kith-core --target wasm32-unknown-unknown --locked`: the `getrandom` error |
| `kith-wasm-exp/` | Copy of the clone with the one-line `getrandom/js` change: the check passes |
| `exp-wasm/` | Downstream `cdylib` on `kith-core` by git tag: builds for wasm; sizes; `run-wasm.mjs` shows `check -> 1`, `clock -> trapped: unreachable` |
| `exp/src/bin/authz.rs` | Entity-reference semantics, `resource in Folder`, forbid fail-open, delegation caps, `Engine::authorize` cost against bundle size |
| `exp/src/bin/strings.rs` | String-encoded shares, batch evaluation cost |
| `exp/src/bin/acl.rs` | The policy set of §4.3 with caller facts as principal attributes, 18 cases |
| `exp/src/bin/ctx.rs` | The policy set of §4.3 as printed (caller facts in `context.caller`), 17 cases |
| `exp/src/bin/embed.rs`, `embed-run.log` | Embedded hub on port 47110: sign-up, code + PKCE, refresh, `prompt=none`, step-up, CORS probe, unauthenticated KEL, service-account exchange, arbitrary audience, delegation, 30-day delegation refused. The server stopped with the process; nothing was left listening |
| `exp/tests/tokens.rs` | The three ways to mint test tokens: 3 passed |
| `exp-tpe/` | Cedar 4.13.0 type-aware partial evaluation with a schema: residuals of §3.5 |
| `web/` | RFC texts fetched for the citations |

Selected output of the embedded run:

```
GET /                                   -> 200 OK "KIN SPA SHELL"
GET /.well-known/openid-configuration   -> 200 OK issuer="http://localhost:47110" … registration_endpoint=None
sign-up                                 -> 200 OK did=did:kith:j7l5… handle=h_tpH5…
POST /oauth/login                       -> 200 OK … cookie attrs: "Path=/; HttpOnly; SameSite=Lax; Max-Age=43200"
POST /oauth/token (authorization_code)  -> 200 OK keys=["access_token","token_type","expires_in","id_token","scope","refresh_token"]
GET /api/mailbox (bearer)               -> 200 OK {"read":{"allowed":true,…},"send":{"allowed":true,…}}
GET /api/mailbox (ID token as bearer)   -> 401 Unauthorized invalid token: expected typ at+jwt
   the old refresh token again          -> 400 Bad Request "unknown or used refresh token"
GET /oauth/authorize prompt=none + cookie -> 303 See Other code issued without a page: true
GET /oauth/authorize acr_values=aal3    -> 200 OK … login page asks for min_aal=3
OPTIONS /oauth/token (preflight)        -> 405 Method Not Allowed allow-origin=None
PUT /v1/kel/{did} (no credentials)      -> 200 OK
SERVICE TOKEN {"sub":"did:kith:o3uk…","aud":"api://kin",…,"groups":[],"roles":[],"attrs":{"aliases":[],"aal":1,"work":0},"aal":1,"amr":["swk"],"dev":"bot"}
token exchange for an unregistered audience -> 200 OK aud="api://anything-at-all"
DELEGATED TOKEN {"sub":"did:kith:j7l5…",…,"aal":1,"amr":["delegated"],"dev":"dev_40GzDDQP","act":{"sub":"did:kith:o3uk…"},"cap":[{"action":"Mailbox.*","resource":"Mailbox::\"mbx_1\""}]}
GET /api/mailbox (delegated)            -> 200 OK {"actor":"did:kith:o3uk…","read":{"allowed":true,…},"send":{"allowed":false,"reasons":["policy1"],…}}
a 30-day delegation                     -> 401 Unauthorized "invalid token: grant lifetime too long"
hub data dir: ["hub-key.json","hub-revoker.json","hub-rsa-key.json","hub-secret.json","hub.sqlite","hub.sqlite-shm","hub.sqlite-wal","kels","revocations"]
```

## Appendix B. External sources fetched this session

| Source | Used for |
|---|---|
| `https://crates.io/api/v1/crates/{kith-core,kith-hub,kith-cli,kith}` | nothing published; name taken |
| `https://crates.io/api/v1/crates/<name>` for cedar-policy, axum, tokio, hickory-resolver, reqwest, rusqlite, rand, ed25519-dalek, p256, k256, sha2, rsa, getrandom, skip_ratchet, x25519-dalek, chacha20poly1305, and `…/cedar-policy/{4.13.0,4.15.0}` | versions, MSRV, features |
| `https://raw.githubusercontent.com/rustsec/advisory-db/main/crates/rsa/RUSTSEC-2023-0071.md`, `…/crypto-bigint/RUSTSEC-2026-0387.md` | advisories and patched versions |
| `https://www.rfc-editor.org/rfc/rfc9068.txt` | access-token profile: required claims, RS256 |
| `…/rfc9670.txt`, `…/rfc9610.txt`, `…/rfc8621.txt`, `…/rfc8620.txt` | JMAP sharing model, rights, `Id` syntax, authentication note |
| `…/rfc10017.txt` (BCP 212, August 2026) | browser-based apps: BFF, refresh-token rules |
| `…/rfc9470.txt`, `…/rfc9700.txt`, `…/rfc7628.txt` | titles and step-up parameters |
| `https://datatracker.ietf.org/api/v1/doc/document/?name=…` | status of `draft-ietf-oauth-v2-1-17` (WG document), `draft-ietf-jmap-calendars-34` (RFC Editor queue), `draft-ietf-jmap-filenode-22` (WG document), and that the browser-based-apps draft became RFC 10017 |

## Appendix C. Assumptions

1. The Kith repository is public and usable as a git dependency from CI (not checked online, by rule).
2. Kin's API is JMAP over one endpoint, with a Rust server that can hold sessions (needed for the BFF).
3. One trusted hub per Kin deployment. Accepting tokens from several hubs, or verifying chain tokens with no hub, is not designed here.
4. Benchmarks are single-threaded on an Apple M4 Max; expect server cores to be slower by a small factor.
5. `libsqlite3-sys` `links = "sqlite3"`, WebAuthn's treatment of `http://localhost` as a secure context, and the absence of a DNS indirection in WebFinger are recalled, not re-read.
