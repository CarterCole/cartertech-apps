# House style for a new repository (working name "Kin")

Conventions extracted from the owner's existing projects, so the new project reads like the others.
Research date: 2026-11-22. Seven local repositories were read (read-only). Versions, images and
registry facts were checked against primary sources the same day.

The request that triggered this run: the project **publishes a Docker image so people can start it and play
with it easily**. Section 5 (Docker) is therefore the most detailed, and it found three things that break a
straight copy of the existing Docker files (5.3).

## 0. How to read this

**Source markers.** Every claim carries one.

| Marker | Meaning |
|---|---|
| **[R]** | Read in this session at the cited file and line |
| **[W]** | Checked online in this session, 2026-11-22, at the cited URL |
| **[C]** | Recomputed in this session |
| **[M]** | Recalled from memory, not checked |
| **[A]** | My assumption or proposal, not something the repositories state |

**Repository aliases.**

| Alias | Path | What | Licence |
|---|---|---|---|
| `pvlt` | `/Users/carter/Code/ai/opensourcepiiserver` | Rust PII vault, Postgres + S3, Docker. Closest prior art | Apache-2.0 |
| `kith` | `/Users/carter/Code/kith` | Identity and authorization: spec, Rust core/hub/CLI, JS, Python | Apache-2.0 + NOTICE |
| `cms` | `/Users/carter/Code/opensourceheadlesscms` | Rust headless CMS, SQLite/Postgres, React admin, Docker | AGPL-3.0-only |
| `llmrouter` | `/Users/carter/Code/opensourcellmrouter` | Rust LLM proxy with plugins, TUI, embedded dashboard | MIT |
| `drive-mind` | `/Users/carter/Code/ai/drive-mind` | Go, files as CIDs, signed catalog | MIT |
| `mosaic` | `/Users/carter/Code/ai/mosaic` | Rust photo mosaics, with a WASM browser build | MIT |
| `immutable` | `/Users/carter/Code/ai/immutable` | TypeScript/Node, Filecoin storage site | MIT (package.json) |

**Not checked, on purpose.** The task forbids outbound requests that carry the owner's name or the project's
name. So I did not query GHCR or crates.io for the owner's packages, and did not check whether `kin` is free
as a crate or image name. What the release workflows *would* publish is read from the workflow files; whether
each published artifact exists today is stated only where a local document says so.

**When the repositories disagree, `pvlt` wins** in my recommendations: it is the newest (first commit
2026-11-16, 21 commits), the one the task calls the closest prior art, and the only one that states its rules
in writing (`docs/PLAN.md`, `docs/DECISIONS.md`). The older Rust services (`kith`, `cms`, `llmrouter`) follow a
more conventional style. The table in 1.1 shows both.

---

## 1. Rust conventions

### 1.1 Two generations, side by side

| Aspect | `pvlt` (Nov 2026) | `kith` | `cms` | `llmrouter` | `mosaic` |
|---|---|---|---|---|---|
| Layout | workspace, `crates/pvlt-*` (5 crates) | workspace, `crates/kith-*` (3) + `packages/js`, `packages/python` | single crate + `frontend/` | single crate | root crate + members `web`, `ffi` |
| Edition / resolver | 2024 / `"3"` | 2021 / `"2"` | 2021 | 2024 | 2024 |
| MSRV | `rust-version = "1.94"`, CI job checks it | none | none | none | none |
| Lints | `[workspace.lints]`: `unsafe_code = "forbid"`, `missing_docs = "warn"`, clippy `unwrap_used`, `expect_used`, `indexing_slicing`, `dbg_macro`, `panic`, `todo` all `deny` | none; one `#![allow(clippy::result_large_err)]` | none | none | none |
| rustfmt | defaults, `cargo fmt --all --check` in CI | not enforced in CI | defaults, enforced | `max_width = 120`, `use_small_heuristics = "Max"`, enforced | none |
| Errors | hand-written enums, `Display` + `Error`, stable `code()`; **no thiserror, no anyhow** | `thiserror` 2 (core), `anyhow` 1 (hub, CLI) | `thiserror` 1 + `anyhow` 1 | `thiserror` 2 + `anyhow` 1 | `anyhow` |
| Logging | `tracing` 0.1 + `tracing-subscriber` (`env-filter`), stderr, no ANSI | `eprintln!` and `println!`; no `tracing` dependency | `tracing` + subscriber | `tracing` + OpenTelemetry 0.32 (OTLP) | `indicatif` progress |
| Async | `tokio` 1 with an explicit feature list; runtime built by hand in `main` | `tokio` `full` | `tokio` `full`, `#[tokio::main]` | `tokio` `full` | `rayon` |
| HTTP | `axum` 0.8 (`default-features = false`), `hyper` 1, `hyper-util`, `tower` 0.5, own TLS accept loop | `axum` 0.8 | `axum` 0.8 (`multipart`, `ws`), `tower-http` 0.5 | `axum` 0.8.9, `tower-http` 0.6 | none |
| TLS | `rustls` 0.23 + `aws-lc-rs`, TLS 1.3 only, in process | none ("the hub has no TLS of its own") | none (proxy in front) | none | n/a |
| Config | environment only, `PVLT_*`, secrets from `*_FILE` | `clap` flags with `env = "KITH_*"` | TOML file + env overrides for secrets | TOML file, keys named by env var | `clap` |
| CLI parsing | hand-written, `USAGE` constant, **no clap** | `clap` 4 (`derive`, `env`) | flag check by hand | hand-written: `watch`, `tui`, or a config path | `clap` 4 derive |
| SQL | `sqlx` 0.9, Postgres only | `rusqlite` 0.40 bundled | `sqlx` 0.9, SQLite + Postgres | none | none |
| Async traits | native `fn … -> impl Future + Send` | sync traits | `async-trait` | `async-trait` | n/a |
| Time / ids | `time` 0.3, `uuid` 1, `getrandom` 0.4 | `i64` seconds, `rand` 0.8 | `chrono`, `uuid` v4/v7 | `rand` 0.8 | n/a |

Sources **[R]**: `pvlt:Cargo.toml:1-26`, `pvlt:crates/pvlt-server/Cargo.toml:24-57`,
`kith:Cargo.toml:1-44`, `kith:crates/kith-hub/src/lib.rs:44`, `cms:Cargo.toml:1-86`,
`llmrouter:Cargo.toml:1-66`, `llmrouter:rustfmt.toml:1-5`, `mosaic:Cargo.toml:1-41`,
`pvlt:.github/workflows/ci.yml:28-31,46-52`, `kith:.github/workflows/ci.yml:47-50`,
`cms:.github/workflows/ci.yml:27-34`, `llmrouter:.github/workflows/ci.yml:21-28`.

### 1.2 `pvlt` in detail (the style to copy)

**Workspace** **[R]** `pvlt:Cargo.toml:1-26`:

```toml
[workspace]
resolver = "3"
members = ["crates/pvlt-format", "crates/pvlt-mem", "crates/pvlt-core", "crates/pvlt-policy", "crates/pvlt-server"]

[workspace.package]
version = "0.2.0"
edition = "2024"
rust-version = "1.94"
license = "Apache-2.0"

[workspace.lints.rust]
unsafe_code = "forbid"
missing_docs = "warn"

[workspace.lints.clippy]
unwrap_used = "deny"
expect_used = "deny"
indexing_slicing = "deny"
dbg_macro = "deny"
panic = "deny"
todo = "deny"

[profile.release]
overflow-checks = true
```

- Each crate has `[lints] workspace = true`. The one crate that needs `unsafe` overrides locally and adds
  `unsafe_op_in_unsafe_fn = "deny"` and `clippy::undocumented_unsafe_blocks = "deny"`
  (`pvlt:crates/pvlt-mem/Cargo.toml:17-29`) **[R]**.
- `missing_docs = "warn"` plus `clippy … -- -D warnings` in CI makes a doc comment on every public item
  mandatory in practice (`pvlt:.github/workflows/ci.yml:29`) **[R]**.
- Test files and `#[cfg(test)]` modules opt out at the top:
  `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]`
  (`pvlt:crates/pvlt-server/tests/api.rs:3-8`, `pvlt:crates/pvlt-server/src/config.rs:432`) **[R]**.
- Dependency versions are written per crate; there is no `[workspace.dependencies]` in `pvlt`. `kith` has
  one (`kith:Cargo.toml:10-33`) **[R]**.
- Crates are prepared for crates.io: `description`, `keywords.workspace`, `categories`, `readme`, a
  `LICENSE` and a short `README.md` per crate, `version = "…"` on every path dependency
  (`pvlt:crates/pvlt-core/Cargo.toml:1-11,27-28`) **[R]**.

**Crate split.** "The split follows review boundaries, not tidiness" (`pvlt:docs/PLAN.md:49`). Seven crates
were collapsed to five on 2026-11-19 because "nothing else uses them" (`PLAN.md:47-50`) **[R]**.

| Crate | Owns | Must not | Source |
|---|---|---|---|
| `pvlt-format` | byte formats, canonical JSON, signatures | "touch the network, disk, clock or an async runtime" | `PLAN.md:70` |
| `pvlt-mem` | the only `unsafe` | know what the keys are for | `PLAN.md:71` |
| `pvlt-policy` | policy language, evaluator, rate limiter: pure logic | hold keys or do I/O | `PLAN.md:72` |
| `pvlt-core` | engine, `KeyStore` and `ObjectStore` traits, in-memory fakes | know about HTTP | `PLAN.md:73` |
| `pvlt-server` | binary `pvlt`: axum routers, TLS, config, CLI; modules `pg`, `bucket`, `tokens` | contain crypto or policy logic | `PLAN.md:74` |

Binary name is the project name, set with `[[bin]] name = "pvlt"` in the `-server` crate
(`pvlt:crates/pvlt-server/Cargo.toml:13-15`); `kith` does the same from `kith-cli`
(`kith:crates/kith-cli/Cargo.toml:8-10`) **[R]**.

**Errors** **[R]**.

- Library error enums are small, `Copy`, `#[non_exhaustive]`, carry only `&'static str` details, and have a
  stable `code()`: `VaultError { Sealed, NotFound, Conflict(&'static str), Shredded, OpenFailed,
  Invalid(&'static str), Unavailable(&'static str), Integrity(&'static str) }`
  (`pvlt:crates/pvlt-core/src/error.rs:9-46`).
- The rule is about content: "No variant carries a key, a value, a subject or a scope" (`error.rs:5`), and
  for the format crate "No variant carries input bytes, key material or plaintext"
  (`pvlt:crates/pvlt-format/src/error.rs:3`).
- One place maps errors to HTTP. Body is `{"error": "<code>", "message": "<static text>"}`; "A message is
  always a fixed string chosen in the code, never text from a driver or from the request"
  (`pvlt:crates/pvlt-server/src/error.rs:1-4,36-68`). 410 for "destroyed on purpose", 429 with `Retry-After`.
- Commands return `Result<(), String>` and `main` returns `ExitCode`; usage errors exit 2
  (`pvlt:crates/pvlt-server/src/main.rs:76-156`).
- Config errors "name a variable, never its value" (`pvlt:crates/pvlt-server/src/config.rs:88-90`).

**Logging** **[R]** `pvlt:crates/pvlt-server/src/main.rs:77-84`: `tracing_subscriber::fmt()` with
`EnvFilter::try_from_default_env()` falling back to `"info"`, writer `stderr`, `.with_ansi(false)`. Macros are
called fully qualified with structured fields: `tracing::info!(admin, version = rec.version, hash = %…,
"policy set")`. Audit events use `target: "audit"` (`main.rs:28-36`). Rule: "Never log plaintext, keys or
token values" (`pvlt:CONTRIBUTING.md:16`). `/metrics`, OpenAPI and fuzz targets are planned in `PLAN.md` but
do not exist in the tree (grep for `utoipa`, `/metrics`; no `fuzz/` directory) **[R]**.

**Configuration** **[R]** `pvlt:crates/pvlt-server/src/config.rs`:

- "Settings, all from the environment so a container needs no config file. Secrets come from files
  (`*_FILE`, for Docker and Kubernetes secrets)" (`config.rs:1-3`).
- A testable `Env` wrapper: `Env::from_process()`, `Env::from_pairs(&[(&str, &str)])`, with typed readers
  `require`, `secret`, `database_url`, `s3(prefix)`, `addr`, `number`, `flag`, `flag_or`
  (`config.rs:104-255`). Empty values count as unset (`config.rs:123-128`).
- `secret(name)` reads `NAME_FILE`, trims the trailing newline, refuses an empty file, and in a default
  build refuses the plain variable (`config.rs:135-159`).
- A database URL with a password is refused unless it comes from `_FILE` (`config.rs:161-177`,
  `url_has_password` at `262-277`).
- Booleans are exactly `0|false|1|true`; anything else is an error (`config.rs:247-254`).
- `Debug` for `Config` and `S3Config` is written by hand to leave secrets out (`config.rs:77-86`,
  `pvlt:crates/pvlt-server/src/bucket.rs:39-51`).

**Feature flags** **[R]**. Few, each documented in a comment above it:

- `dev-insecure`: "Every insecure convenience lives behind one Cargo feature"; off by default; "the release
  image never enables it"; a build with it warns at every start and `/readyz` reports `"insecure": true`
  (`pvlt:docs/DECISIONS.md:15-24`, `pvlt:crates/pvlt-server/Cargo.toml:17-22`).
- CI proves the default binary lacks it by grepping for a marker string that only that feature compiles in,
  and proves the check still works by finding it in a `dev-insecure` build
  (`pvlt:.github/workflows/ci.yml:32-42`, `pvlt:crates/pvlt-server/src/lib.rs:37-44`).
- `gcm-siv` (optional suite) in `pvlt-format`; `aws` in `kith`; `cev-local`, `cuda` in `llmrouter`.
- Custom Cargo profiles through `inherits` exist in `mosaic` (`[profile.release-ffi]`,
  `mosaic:Cargo.toml:36-41`) **[R]**.

**Listeners** **[R]**. A hand-written accept loop over `tokio-rustls` and `hyper-util`, TLS 1.3 only,
`aws-lc-rs` provider, 10 s handshake timeout, stop on a `watch` channel, SIGTERM and Ctrl-C
(`pvlt:crates/pvlt-server/src/tls.rs:23-152`). Two routers on two sockets: data (`0.0.0.0:8443`) and admin
(`127.0.0.1:8444`, loopback by default) (`config.rs:396-397`). `/healthz` "touches nothing"; `/readyz`
returns one boolean per dependency and 503 when not ready, and "never writes"
(`pvlt:crates/pvlt-server/src/routes.rs:38-85`).

**Tests** **[R]**. Names are sentences
(`a_complete_set_loads_and_secrets_come_from_files_without_the_newline`, `config.rs:504`). Integration tests
sit in `crates/<crate>/tests/*.rs` with a shared `tests/common/mod.rs`. Engine and HTTP tests run on
in-memory fakes that implement the real traits (`MemKeyStore`, `MemObjectStore`,
`pvlt:crates/pvlt-core/src/memory.rs:135,1214`). `proptest` for properties
(`pvlt:crates/pvlt-format/tests/properties.rs`). "Crypto, access-control and audit changes need a test that
fails without the change" (`pvlt:CONTRIBUTING.md:15-16`). The workspace has 393 `#[test]` or `#[tokio::test]`
attributes, 58 of them `#[ignore]`d database tests (counted with grep) **[C]**.

**Rules `kith` writes down** (`kith:CLAUDE.md:53-62`) **[R]**: "Never trust a claim you did not verify: times
come from signed but untrusted input, so use `saturating_*` on them. Parsers of external bytes return errors,
never panic." Contact addresses in examples use `example.com`.

### 1.3 Current versions of what `pvlt` pins

All **[W]** from `https://crates.io/api/v1/crates/<name>`, compared with **[R]**
`pvlt:crates/*/Cargo.toml`.

| Crate | `pvlt` requires | Newest stable on crates.io | Licence | MSRV of newest |
|---|---|---|---|---|
| `axum` | 0.8 | 0.8.9 (2026-04-14) | MIT | 1.80 |
| `sqlx` | 0.9 | 0.9.1 (2026-11-18) | MIT OR Apache-2.0 | **1.94.0** |
| `object_store` | 0.14 | 0.14.2 | MIT/Apache-2.0 | 1.85 |
| `tokio` | 1 | 1.54.1 | MIT | 1.85 |
| `rustls` | 0.23 | 0.23.46 (0.24 is `0.24.0-dev.3`) | Apache-2.0 OR ISC OR MIT | 1.71 |
| `tokio-rustls` | 0.26 | 0.26.6 | MIT OR Apache-2.0 | 1.71 |
| `hyper` / `hyper-util` / `tower` | 1 / 0.1 / 0.5 | 1.12.0 / 0.1.21 / 0.5.3 | MIT | 1.63 / 1.85 / 1.64 |
| `reqwest` | 0.13 | 0.13.5 | MIT OR Apache-2.0 | 1.85 |
| `tracing` / `tracing-subscriber` | 0.1 / 0.3 | 0.1.44 / 0.3.23 | MIT | 1.65 |
| `aws-config` / `aws-sdk-*` | 1.8 / 1.111 | 1.13.3 / `aws-sdk-s3` 1.161.0 | Apache-2.0 | **1.94.1** |
| `biscuit-auth` | 6 | 6.0.0 (7.0 is alpha.4) | Apache-2.0 | none stated |
| `ed25519-dalek` / `sha2` | 3 / 0.11 | 3.0.0 / 0.11.1 | BSD-3-Clause / MIT OR Apache-2.0 | 1.85 / 1.88 |
| `time` / `uuid` / `zeroize` | 0.3 / 1 / 1.8 | 0.3.55 / 1.29.3 / 1.9.2 | MIT OR Apache-2.0 | 1.88 / 1.89 / 1.85 |
| `thiserror` / `anyhow` / `clap` (not in `pvlt`) | n/a | 2.0.21 / 1.0.104 / 4.6.9 | MIT OR Apache-2.0 | 1.77 / 1.68 / 1.85 |
| `cedar-policy` (in `kith`: 4.13) | n/a | 4.15.0 (2026-11-16) | Apache-2.0 | 1.89 |

Stable Rust is **1.100.0**, dated 2026-11-12 **[W]**
`https://static.rust-lang.org/dist/channel-rust-stable.toml`. `pvlt`'s MSRV of 1.94 is exactly what `sqlx`
0.9 and the AWS SDK demand. The local toolchain on this machine is 1.96.0 **[R]** (`rustc --version`).

MSRV pressure for a mail project **[W]**: `mail-parser` 1.0.1 (2026-11-02) declares `rust-version = "1.98"`;
`trunk` 0.22.2 needs 1.96.1; `cargo-deny` 0.22.0 needs 1.95.

### 1.4 Recommendations

| Decision | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|
| Layout | Workspace, `crates/kin-*`, split on review boundaries: `kin-format` (bytes and canonical encodings; no I/O, clock or async), `kin-core` (logic, store traits, in-memory fakes), `kin-server` (binary `kin`; axum; modules `pg`, `bucket`), `kin-web` (WASM client, `publish = false`). Start small; `pvlt` merged crates that had one user | One crate (`cms`, `llmrouter`) | The WASM client must be its own `cdylib` crate anyway (`mosaic:web/Cargo.toml:9-10`), and a no-I/O format crate is what makes cross-language vectors and review possible |
| Edition, resolver | 2024, `resolver = "3"` | 2021 (`kith`, `cms`) | The three newest Rust repos use 2024; nothing needs 2021 |
| MSRV | Declare `rust-version` and keep the `msrv` CI job. Value = highest MSRV among direct dependencies: 1.94 today, 1.98 if `mail-parser` 1.x is used | No MSRV (`kith`, `cms`, `llmrouter`) | `pvlt`'s first CI run failed on it (commit `1d3b8ef`, "Fix the first CI run: MSRV 1.94 …") **[R]**; published crates need it |
| Lints | Copy `pvlt`'s `[workspace.lints]` block unchanged | clippy defaults with `-D warnings` (`kith`) | A mail server parses hostile bytes all day. Denying `unwrap`, `expect`, indexing and `panic` outside tests is the cheap structural form of "parsers return errors, never panic" |
| Dependencies | `[workspace.dependencies]` as in `kith` | per-crate versions (`pvlt`) | Kin will have more crates sharing more dependencies; one table stops drift. This is the one place I prefer `kith` |
| rustfmt | Defaults, no `rustfmt.toml`, `cargo fmt --all --check` in CI | `max_width = 120` + `use_small_heuristics = "Max"` (`llmrouter`) | One repo uses it, and its own comment says it exists to match code already written (`llmrouter:rustfmt.toml:1-3`) |
| Errors | Typed enums per library crate under `pvlt`'s content rules (stable `code()`, static messages, no user content, one HTTP mapping). Allow `thiserror` 2 for the derive. No `anyhow` in libraries; `Result<(), String>` or `anyhow` only in `main` | Fully hand-written, zero macro crates (`pvlt`) | Kin's error surface (JMAP method errors, SetError types, SMTP replies) is many times a vault's. The rule that matters in `pvlt` is what an error may carry, not the absence of a derive; `thiserror` is already in three of the owner's repos |
| Logging | `tracing` 0.1 + `tracing-subscriber` `env-filter`, stderr, no ANSI, default `info`, structured fields, never message bodies, addresses of third parties, keys or tokens | add OpenTelemetry now (`llmrouter`) | Optional; add behind a setting later as `llmrouter` did (`[telemetry]`, off by default) |
| Async runtime | `tokio` 1 with an explicit feature list; build the runtime in `main` so sync subcommands do not need it (`main.rs:86`) | `features = ["full"]`, `#[tokio::main]` | Works, but pulls unused features into a binary that should stay small |
| HTTP | `axum` 0.8 with explicit features, `hyper` 1, `tower` 0.5; reuse `pvlt`'s `tls.rs` accept loop | `axum::serve` behind a proxy only (`cms`) | Kin needs its own `rustls` configuration anyway for SMTP STARTTLS; one TLS path is simpler than two |
| Store traits | Native `fn … -> impl Future<Output = …> + Send`, generic `App<K, O, …>` (`pvlt:crates/pvlt-core/src/objects.rs:102`) | `async-trait` with `dyn` (`cms`, `llmrouter`) | Fakes and real stores stay monomorphic and need no boxing. Use `async-trait` only where a registry of trait objects is wanted (plugins) |
| Server settings | Environment only, `KIN_*`, secrets `KIN_*_FILE`, through a copy of `pvlt`'s `Env`. Tenant, domain and account settings are rows, not config | TOML file + env overrides (`cms.example.toml`) | A second file to mount into the container; the `cms` still needed an env override for every secret (`cms:src/main.rs:92-104`) |
| CLI | `clap` 4 derive for subcommands and their flags only (`kin serve`, `kin init`, `kin healthcheck`, `kin domain check …`); settings still come from `Env` | hand-written `USAGE` (`pvlt`) | Kin's operator CLI is larger; generated per-command help is documentation. `clap` is already in `kith` and `mosaic` |
| Insecure conveniences | Keep the single-feature rule and the CI marker check for anything that weakens security. Do **not** put the plain-HTTP listener there (see 5.5, decision D8) | Everything in `dev-insecure` as in `pvlt` | The published image must serve a first run on `http://localhost`; three of the owner's four Rust servers (`kith` hub, `cms`, `llmrouter`) already listen in plain HTTP by design |
| Time, ids, randomness | `time` 0.3, `uuid` 1, `getrandom` 0.4 directly, `hex`, `base64` 0.22 | `chrono`, `rand` | Follows `pvlt`; `time` formats RFC 3339 without a second date library |

---

## 2. Postgres and S3 in `pvlt`

### 2.1 What is used

| Need | Choice | Source |
|---|---|---|
| SQL driver | `sqlx` 0.9, `default-features = false`, features `runtime-tokio`, `tls-rustls-aws-lc-rs`, `postgres`, `migrate`, `macros`, `uuid`, `time`, `json` | `pvlt:crates/pvlt-server/Cargo.toml:30` **[R]** |
| Query style | `sqlx::query("…literal…").bind(…)`, checked at run time. No `query!` macros, no `.sqlx` directory, no database at build time | `PLAN.md:97`; grep finds no `query!` **[R]** |
| Dynamic SQL | None in the store. `sqlx` 0.9 refuses it unless wrapped in `AssertSqlSafe`; only test helpers do that | `PLAN.md:361-362` **[R]** |
| Pool | `PgPoolOptions::new().max_connections(n).acquire_timeout(5 s).connect(url)`; the binary passes 16 | `pvlt:crates/pvlt-server/src/pg/store.rs:533-541`, `main.rs:234-245` **[R]** |
| Migrations | `sqlx::migrate!("./migrations")`, embedded at compile time, run at start by `serve` and `init`; "Safe to call on every start and from several instances at once: the migrator takes a lock" | `pg/store.rs:553-560` **[R]** |
| Migration files | `crates/pvlt-server/migrations/0001_init.sql` … `0007_seal_kms.sql`, forward only, four-digit prefix, each opens with a prose header "schema version N: what and why" | `migrations/0002_ledger.sql:1-5` **[R]** |
| Object store | `object_store` 0.14, features `aws`, `fs`; `AmazonS3Builder` with `with_allow_http`, `with_virtual_hosted_style_request(!path_style)`, optional endpoint; presign through its `Signer` | `pvlt:crates/pvlt-server/src/bucket.rs:72-127` **[R]** |
| Backends | `Bucket::s3(&S3Config)`, `Bucket::local_dir(&Path)` (development builds only), `Bucket::in_memory()` | `bucket.rs:72-108` **[R]** |
| AWS SDK | Only for KMS (`aws-config` 1.8, `aws-sdk-kms` 1.111). S3 never goes through it | `Cargo.toml:56-57` **[R]** |
| Not used | `tokio-postgres`, `deadpool`, `aws-sdk-s3`, any ORM, `testcontainers` (named in `PLAN.md:101`, never added) | manifests **[R]** |

`ObjectStore` is the project's own trait in `pvlt-core` (`ping`, `put_path`, `get_path`, `delete_path`,
`list_prefix`, `head_path`, `get_range`, `presign_put`, `presign_get`), implemented by `Bucket` and by
`MemObjectStore` (`pvlt:crates/pvlt-core/src/objects.rs:102-…`, `bucket.rs:133-234`) **[R]**. `SplitStore<D, L>`
lets logs live in a second bucket (`objects.rs:257`).

### 2.2 Schema style

**[R]** `pvlt:crates/pvlt-server/migrations/0001_init.sql`.

- "The database enforces what it can, so a bug in the vault cannot put a malformed or resurrected row in"
  (`0001_init.sql:7`).
- Tenant id (`domain_id bytea`, 16 bytes) leads every primary key: `PRIMARY KEY (domain_id, fact_id)`.
- Exact lengths as checks: `CHECK (octet_length(subject_hmac) = 32)`.
- Enumerations are `text` with a check: `state text NOT NULL DEFAULT 'active' CHECK (state IN ('active',
  'shredded'))`.
- A Rust `u32` is `bigint` with `CHECK (x BETWEEN 1 AND 4294967295)`.
- `timestamptz NOT NULL DEFAULT now()`; `uuid` for caller-visible ids; `bytea` for hashes and wrapped keys.
- Constraints are named (`facts_pkey`, `facts_object_id_key`, `facts_subject_key_fkey`) because the Rust
  maps a violated constraint name to a typed error (`insert_error`, `pg/store.rs:67-93`).
- Cross-column invariants as checks: `CHECK ((state = 'shredded') = (shredded_at IS NOT NULL))`.
- Immutability by trigger: `pvlt_forbid_changing_shredded()`, `pvlt_ledger_append_only()`, raising
  `integrity_constraint_violation` (`0001_init.sql:110-125`, `0002_ledger.sql:30-46`).
- Singleton tables: `singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton)`.
- Partial indexes with a comment saying who reads them: `CREATE INDEX facts_due ON facts (expires_at) WHERE
  state = 'active' AND expires_at IS NOT NULL` (`0001_init.sql:107-108`).
- Later files change checks by `DROP CONSTRAINT` then `ADD CONSTRAINT` (`0005_blobs.sql:19-27`).

Baseline: "the vault's baseline is PostgreSQL 17, and it also runs on older and newer majors"; tested on 15,
16, 17, 18; "No gate on the host's Postgres version" (`pvlt:docs/DECISIONS.md:48-56`) **[R]**. Today
PostgreSQL 19.0 is current (released 2026-11-19), 18 is at 18.7, 17 at 17.12, and 14 reached end of life on
2026-11-12 **[W]** `https://www.postgresql.org/versions.json`.

### 2.3 Transaction patterns

**[R]** `pvlt:docs/PLAN.md:142-157` ("The key store is the sequencer") and `pg/store.rs`.

| Pattern | How | Where |
|---|---|---|
| Postgres orders everything; the bucket is only a store | "Postgres gives the ordering for everything. The bucket is a store of ciphertext and a copy of the logs" | `PLAN.md:144-145` |
| Create | `PUT` the object first, then one transaction inserts the row and re-checks the parent with `FOR SHARE`. If the insert loses a race, the object is "unkeyed waste for the sweeper" | `PLAN.md:147-149` |
| Orphan sweeper | Deletes objects under the tenant prefix that no live row points to, after a grace period (default 3600 s) | `PLAN.md:390-393`, `RUNNING.md:41` |
| Two-phase destructive change | Tx 1 records a signed `pending` log entry; publish to the bucket; tx 2 applies and marks `applied`. "A crash at any point leaves a `pending` entry that startup re-applies; every step is idempotent" | `PLAN.md:152-155` |
| Row locks, not isolation levels | `SELECT … FOR UPDATE` on the rows to change, `FOR SHARE` on the parent an insert depends on; `self.pool.begin()` … `tx.commit()`; default isolation | `pg/store.rs:727-763`, `373-374` |
| Append-only chain | Read head (`ORDER BY seq DESC LIMIT 1`), compare with what the caller saw, insert; a unique violation means "ledger moved" and maps to `StoreError::Conflict` | `pg/store.rs:246-290` |
| Consistent read | One SQL statement returns the row, its parents and their states, "so it reads one snapshot" | `PLAN.md:349` |
| Group commit | One writer task per tenant batches waiting appends into one transaction | `PLAN.md:162-164` |
| Types forbid misuse | "no `KeyStore` method takes a `Plaintext` or an unwrapped key, so writing one in clear does not compile" | `PLAN.md:206-207` |

Stated as not done, so there is nothing to copy: statement timeouts, a separate database role for
migrations, pool tuning (`PLAN.md:359`, `RUNNING.md:349-350`) **[R]**.

### 2.4 How tests get a database and a bucket

| Resource | Mechanism | Source |
|---|---|---|
| Postgres, local | `scripts/test-db.sh start\|url\|stop`: one `docker run` of `postgres:17-alpine` on `127.0.0.1:54329`, `--tmpfs` data, `fsync=off`, `full_page_writes=off`, `max_connections=200`. `PVLT_TEST_PG_IMAGE` selects another major | `pvlt:scripts/test-db.sh:1-34` **[R]** |
| Gating | Tests carry `#[ignore = "needs PVLT_TEST_DATABASE_URL; run scripts/test-db.sh start"]`, so `cargo test` is green with no server. Run with `-- --include-ignored` | `pvlt:crates/pvlt-server/tests/pg_store.rs:1-8,43-44` **[R]** |
| Isolation | `TestDb::new()` creates a database per test (`pvlt_t_<pid>_<counter>_<nanos>`), runs the migrations, and `finish()` drops it `WITH (FORCE)`. `snapshot()` clones with `CREATE DATABASE … TEMPLATE` to stand in for a restored backup | `pvlt:crates/pvlt-server/tests/common/mod.rs:55-162` **[R]** |
| Constraint tests | `refused_with(pool, sql)` returns SQLSTATE and constraint name, so a statement cannot fail for the wrong reason | `tests/common/mod.rs:39-49` **[R]** |
| Deadlock guard | `within(fut)`: 120 s timeout around tests that could hang | `tests/common/mod.rs:32-37` **[R]** |
| Postgres, CI | `services: postgres: image: postgres:17` with `pg_isready` health options; `PVLT_TEST_DATABASE_URL` set; `cargo test --workspace --locked -- --include-ignored` | `pvlt:.github/workflows/ci.yml:10-18,31` **[R]** |
| Bucket, tests | `Bucket::in_memory()` and `Bucket::local_dir()` through one `behaves_like_a_bucket` function; engine tests on `MemObjectStore` | `pvlt:crates/pvlt-server/tests/bucket.rs:50-75` **[R]** |
| Bucket, real | Only in `scripts/smoke.sh`: the real binary against Postgres, a MinIO container and a `local-kms` container, started with `--pull=never`. Not part of CI | `pvlt:scripts/smoke.sh:1-10,63-65,293`; no smoke step in `ci.yml` **[R]** |
| Compose | Not used for tests | **[R]** |

### 2.5 Recommendations

| Decision | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|
| Driver | `sqlx` 0.9, Postgres only, the same feature list, run-time-checked literal SQL with binds | `sqlx::query!` with offline data | Needs a live database or a committed `.sqlx` cache at build time. `pvlt` chose against it in writing (`PLAN.md:97`), and the Docker build stays hermetic |
| Second driver | None | `tokio-postgres` + `deadpool` | Appears in none of the seven repos; `sqlx` already gives the pool, TLS and migrations |
| Migrations | `crates/kin-server/migrations/NNNN_name.sql`, embedded with `sqlx::migrate!`, run at start, each with a prose header | A separate migration tool or step | `docker compose up` must work with no manual step; the migrator's lock already makes concurrent starts safe |
| Schema | The rules in 2.2: tenant id first in every key, lengths and enumerations as named checks, immutability by trigger, tests that assert SQLSTATE and constraint name | Validate in Rust only | The house rule is that the database refuses what the code should never write |
| Postgres baseline | One named baseline, others exercised through `KIN_TEST_PG_IMAGE`. Use 18 for a new project **[A]** | 17, to match `pvlt` | `pvlt` chose 17 to sit beside existing application databases. Kin has no installed base; 18 is at its seventh minor. The storage research may overrule this |
| Object store | `object_store` 0.14 behind the project's own `ObjectStore` trait; `S3Config` and `Bucket` copied from `pvlt` | `aws-sdk-s3` 1.161 | Heavier, AWS-shaped, and no memory or directory backend for tests |
| Bucket-less mode | Give the trait a second real implementation that needs no S3 service (a Postgres-backed store, which matches "Postgres and/or S3", or `object_store`'s `fs`) and make it the quick-start default **[A]** | S3 only, with a bundled S3 server | The bundled server `pvlt` uses no longer has a public image (5.3), and a one-box install should not need one |
| Test database | Copy `scripts/test-db.sh` and `TestDb` | `testcontainers` 0.28 | The house keeps `cargo test` green with no Docker, and a database per test in one throwaway server is faster than a container per test |
| Writes that span Postgres and the bucket | Object first, row second, sweeper for orphans; pending-then-applied for destructive changes | Row first, object second | A row that points at nothing is a broken read; an object nobody points at is only waste |

---

## 3. Binary formats

### 3.1 How `docs/FORMAT.md` specifies bytes

**[R]** `pvlt:docs/FORMAT.md` (356 lines, 11 sections).

| Element | Rule | Lines |
|---|---|---|
| Status line | "Status: **draft for review (M0)**, 2026-11-14. Nothing here is frozen until the review in milestone M0 signs it off." | 3 |
| Versioning | "After that, any change needs a new format version or a new suite id, never an edit to v1." | 4 |
| Authority | "This document is normative." RFC 2119 words. "Where the prose and the reference disagree, that is a bug in one of them and blocks the freeze." | 6-8 |
| Name independence | "Renaming the project does not change the magic bytes or labels." | 10 |
| Notation table | `a ‖ b`; `u8/u16/u32/u64` big-endian; `lp(x) = u16(len(x)) ‖ x`; `tuple(a, b, …) = lp(a) ‖ lp(b) ‖ …`; `id` = 16 bytes; `hex(x)` lowercase, no prefix | 14-28 |
| Domain separation | `PREFIX = "PVLT-v1" ‖ 0x00` (8 bytes) in front of every label. "A new use MUST get a new label." | 26, 81 |
| Suites | 2-byte suite id selects the algorithm; "Readers MUST reject an unknown suite id, and MUST reject a suite their deployment disabled" | 30-46 |
| Header | Fixed 104 bytes, offset table: `magic "PVLT"` (4), `version 0x01` (1), `kind` (1), `suite` (2), `domain_id` (16), `object_id` (16), `dek_generation` (4), `chunk_size` (4), `salt` (24), `commitment` (32) | 83-98 |
| Binding | The first 48 header bytes are the key-derivation context; the whole header is the AEAD associated data | 103-105 |
| Canonical forms only | "Non-canonical padding is an error, not a value." Readers MUST check lengths against the computed class | 117-121, 150-151 |
| Streams | STREAM construction, chunk index and a last-chunk flag in the nonce, truncation and reordering detected; "never release plaintext from chunk `i` before chunk `i`'s tag has verified" | 123-156 |
| Bucket layout | `v1/<hex(domain_id)>/<hex(object_id)[0..2]>/<hex(object_id)>`. "No extension, timestamp, subject or fact id appears in the key or in object metadata." | 211-218 |
| Signed logs | JSON under RFC 8785 (JCS), restricted to "ASCII object keys, strings, booleans, `null`, arrays, objects and integers in `0 … 2^53 − 1`"; binary as lowercase hex; hash chain `entry_hash = SHA-256(PREFIX ‖ "log-entry" ‖ 0x00 ‖ JCS(entry))`; Ed25519 | 233-260 |
| No free text in permanent records | "`reason` is a short code from a fixed list …, never free text, because free text is where PII leaks." | 272-273 |
| Test vectors | "Every implementation MUST reproduce each `expected` byte string from its inputs and MUST fail on each `must_fail` case." | 330-346 |
| Rejected alternatives | A closing section listing what was considered and why not (BLAKE3, fact id in the header, plaintext length in the header, random nonces under a long-lived key) | 348-356 |

Design rules outside FORMAT.md that shape the format crate **[R]**:

- "This crate is the format and nothing else. It does no I/O, reads no clock and draws no randomness: every
  salt is an argument" (`pvlt:crates/pvlt-format/src/lib.rs:3-5`). That is what makes vectors reproducible.
- Parsing is "written without indexing so nothing here can panic": a `Reader` with
  `take::<N>() -> Result<[u8; N], Error>` over `split_first_chunk` (`pvlt:crates/pvlt-format/src/bytes.rs:1,23-55`).
- Section numbers of FORMAT.md appear in module docs and comments (`header.rs:1`, `lib.rs:5`).
- Deviations from the requirements are numbered and justified (D1 to D3, `pvlt:docs/DECISIONS.md:76-85`). D1:
  HKDF-SHA-256, not BLAKE3, because "WebCrypto has HKDF-SHA-256 and AES-GCM but not BLAKE3, XChaCha20 or
  GCM-SIV".

### 3.2 Vectors and the reference implementation

| Piece | What | Source |
|---|---|---|
| Reference | `spec/reference/pvlt_ref.py`, 507 lines. "Written for clarity, not speed. Section numbers in comments refer to FORMAT.md." Standard-library HKDF, HMAC and SHA-256 "so the derivation is visible here" | `pvlt_ref.py:1-8` **[R]** |
| Generator | `spec/reference/gen_vectors.py` with PEP 723 inline metadata (`# /// script … dependencies = ["cryptography>=44", "pynacl>=1.5"]`), run as `uv run gen_vectors.py`; no lock file | `gen_vectors.py:1-4` **[R]** |
| Determinism | "every "random" input is derived from a name with SHA-256": `fx(name, n)` = SHA-256 of `pvlt-vector:<name>:<i>` | `gen_vectors.py:27-34` **[R]** |
| Self-test | The generator opens everything it sealed, confirms each `must_fail` case fails, and checks HKDF against RFC 5869 test case 1 | `gen_vectors.py:45-54` **[R]** |
| CI gate | `--check` regenerates in memory and compares with the files; exit 1 on a difference | `gen_vectors.py:318-328`, `ci.yml:43` **[R]** |
| File shape | `{"format": "pvlt-v1", "description": "…", "vectors": [{"name": …, inputs as hex, "expected": …}]}`; failures carry `"must_fail": true, "error": "open_failed"` | `spec/vectors/blind.json:1-11`, `gen_vectors.py:229,289,313-315` **[R]** |
| Size | Seven files: `derive`, `fact`, `blob`, `wrap`, `blind`, `log`, `tamper`. 97 cases in the six list-shaped files, 31 of them `must_fail`, plus the chain in `log.json`. `PLAN.md:16` says 100 and 31 | counted **[C]** |
| Rust | `crates/pvlt-format/tests/vectors.rs` loads `../../spec/vectors/` and counts what ran "so a loop that silently skips everything cannot pass" | `vectors.rs:17-21,70-78` **[R]** |
| Packaging | That test is excluded from the published crate because the vectors live outside it: `exclude = ["tests/vectors.rs"]` | `pvlt:crates/pvlt-format/Cargo.toml:12-13` **[R]** |
| TypeScript | `clients/typescript/test/vectors.test.ts` replays `blob.json` through WebCrypto with `node --test` on `.ts` directly (Node ≥ 22.6, no build step) | `vectors.test.ts:1-20`, `package.json` **[R]** |
| Rule | "A change to a byte format must change `docs/FORMAT.md`, the Python reference in `spec/` and the vectors together." | `pvlt:CONTRIBUTING.md:14-15` **[R]** |

`kith` does the same at protocol level: `spec/test-vectors/*.json` are "what makes three implementations one
protocol", with a table of file, who runs it, and how to regenerate it (`kith:CLAUDE.md:37-51`). Its
generators are fixed-key, fixed-clock scripts (`kith:scripts/token-vectors.mjs:1-11`) and one Rust test that
"asserts the decisions it writes, so rewriting the file cannot bless a changed answer" (`kith:CLAUDE.md:50-51`)
**[R]**.

### 3.3 Serialization libraries

| Repo | Byte formats | Structured data |
|---|---|---|
| `pvlt` | Hand-written. `pvlt-format` depends on no serde derive, no bincode, postcard, CBOR or protobuf (`Cargo.toml:20-32`) | `serde_json::Value`; canonical JSON written by hand in about 100 lines (`log.rs:36-102`, `pub fn jcs(v: &Value) -> Result<Vec<u8>, Error>`), cross-checked against `serde_json_canonicalizer` 0.4 in tests (`PLAN.md:110-112`) |
| `kith` | Hand-written (CID varints, OpenTimestamps) | Canonical JSON: keys sorted by UTF-16 code unit, no whitespace, integers only, floats rejected (`kith:crates/kith-core/src/canon.rs:1-60`); `serde_json` with `float_roundtrip` (`kith:Cargo.toml:14-16`) |
| `drive-mind` | 64-byte header `magic "DMENC1\0\0", version u16, profile_id u16, chunk_size u32, plaintext_size u64, leaf_count u32, pad_len u16, reserved`; footer `trailer_cbor ‖ footer_len u32 ‖ magic "DMFT"` (`drive-mind:docs/design.md:188`) | **DAG-CBOR** for signed commit streams, map keys sorted so "encoding is deterministic" (`drive-mind:internal/catalog/value.go:18`, `internal/blocks/blocks.go:137-143`) |
| `mosaic` | `MAGIC = b"MOSAICLB"`, `VERSION: u32 = 1`, 128-byte header, little-endian, sections ordered so the large blob comes last (`mosaic:src/library.rs:24-27`, `README.md:423-433`) | UTF-8 JSON metadata block addressed by offset and length in the header |

All **[R]**. Common shape: magic bytes, an explicit version, fixed-offset headers, and a reader that rejects
an unknown version with a message that says what to do.

### 3.4 Recommendations

| Decision | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|
| When to write the format | Before the code, as a normative document with a status line and a freeze rule; `kin-format` implements only that document | Let the Rust types define it (serde derive) | Then the format is whatever a dependency version emits. Every owner project with stored bytes specifies them first |
| Where | `docs/FORMAT.md`, with the notation table, offset tables, `MUST`s, and a "Rejected alternatives" section | A chapter under `spec/` | Either fits. `pvlt` used `docs/FORMAT.md` for bytes at rest, and Kin's `spec/` would hold wire behaviour (7.2) |
| Framing | Magic 4 bytes, `version u8`, `kind u8`, fixed-width big-endian fields, `lp()` and `tuple()` for variable parts, unknown version or kind rejected | Self-describing container only | A fixed prefix lets any tool identify and route an object without parsing it; `pvlt`, `drive-mind` and `mosaic` all do it |
| The mail record ("JSON-like, binary") | Deterministic **DAG-CBOR** body after the fixed prefix **[A]**: bytes without base64, one encoding per value (so it can be hashed, signed and addressed by CID), a data model that maps onto JMAP objects, and links to attachments as CIDs. `serde_ipld_dagcbor` 0.7.0 (MIT/Apache-2.0, MSRV 1.81) **[W]** | Canonical JSON (`kith`'s `canon.rs`, `pvlt`'s `jcs`) | Zero new dependencies and human-readable, but binary parts need base64, and the owner asked for a binary form. Keep canonical JSON for anything signed that people read (logs, receipts), as both repos do |
| Other binary encodings | None | `postcard` 1.2, `bincode` 3, `prost`, MessagePack | None has a canonical form shared across languages with existing use in these repos; DAG-CBOR is already in `drive-mind` |
| Vectors | `spec/vectors/*.json` in `pvlt`'s shape with `must_fail` cases, a Python reference under `spec/reference/` run by `uv`, `--check` in CI, Rust test that counts what ran | Rust-only round-trip tests | A round trip proves the code agrees with itself. The WASM client is the same Rust crate, so it is not a second implementation; the Python reference is |
| Hash and KDF | SHA-256 and HKDF-SHA-256 everywhere | BLAKE3 | Rejected in `pvlt` for a reason that applies again: the browser side must compute the same values, and "One KDF everywhere is simpler to review" (`FORMAT.md:350-351`). `drive-mind` accepts only sha2-256 |
| Bucket keys | `v1/<hex(tenant)>/<2 hex>/<hex(object id)>`, `application/octet-stream`, no user metadata | Human-readable paths (address, folder, date) | "a bucket listing reveals nothing" is the stated goal (`FORMAT.md:100-101`); folder and address are row data |

DAG-CBOR details (map keys sorted by length then bytes, no floats that are not finite, tag 42 for links) are
**[M]** and must be checked against the IPLD specification before the format is drafted.

---

## 4. Content addressing

### 4.1 What exists

| Profile | Used for | CID | Leaf / chunking | Source |
|---|---|---|---|---|
| `dm-unixfs-1` (`drive-mind`) | File contents | CIDv1, base32 lower, sha2-256 "only hash accepted" | Fixed 1 MiB raw leaves (codec `raw` 0x55), never inlined. A file ≤ 1 MiB is one raw block and that block's CID is the file's CID. Larger: balanced DAG, at most 1024 links per node, dag-pb (0x70) with a UnixFS `File`, links-first field order, `Name: ""` present | `drive-mind:docs/profile-dm-unixfs-1.md:7-16`, `docs/design.md:77-93`, `internal/profile/profile.go:24-35,77-88` **[R]** |
| same | Directories | UnixFS `Directory`, HAMT (fanout 256) when the exact serialized block would exceed 256 KiB | n/a | `profile-dm-unixfs-1.md:14,31-39` **[R]** |
| same | Metadata | "mode, mtime: never in the CID; they live in the catalog" | n/a | `profile-dm-unixfs-1.md:15` **[R]** |
| DAG-CBOR (`drive-mind`) | Signed catalog commits, directory pages | CIDv1, dag-cbor (0x71), sha2-256 | One block per commit or page | `internal/blocks/blocks.go:137-138` **[R]** |
| DAG-JSON (`kith`) | Policy bundle blocks, Merkle map nodes | "CIDv1, codec `dag-json` (0x0129), multihash sha2-256, multibase base32 lower case. CIDs start with `bagu`." A block is canonical JSON; a link is `{"/": "<cid>"}` | One block per node; leaves hold at most 8 entries, branches have 16 slots | `kith:spec/08-policy-dag.md:29-39`, `kith:crates/kith-core/src/dag.rs:20-44` **[R]** |
| `immutable` | Whole drives as CAR | Built in the browser by a vendored CAR builder (`public/vendor/car-builder.js`) | its chunking settings were not examined | `immutable:README.md`, `package.json` **[R]** |

The profile is "the CID that `ipfs add` would produce with the IPIP-499 `unixfs-v1-2025` settings"
(`profile-dm-unixfs-1.md:3`). Oracle command:
`ipfs add -n -Q --cid-version=1 --chunker=size-1048576 --max-file-links=1024 <file>`
(`profile-dm-unixfs-1.md:24-26`); plain `ipfs add` gives different CIDs. Offset arithmetic:
`leaf index = offset / 1048576`, so one leaf can be fetched by a Range request and verified alone
(`profile-dm-unixfs-1.md:13`) **[R]**.

Recomputed here **[C]**: `CIDv1(raw, sha2-256(""))` is
`bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku`, the `empty` case in
`drive-mind:internal/selftest/golden/files.json`. `CIDv1(dag-json, sha2-256('{"hello":"world"}'))` is
`baguqeerasords4njcts6vs7qvdjfcvgnume4hqohf65zsfguprqphs3icwea`, the test value in
`kith:spec/08-policy-dag.md:37-39`. Bytes are `0x01 ‖ varint(codec) ‖ 0x12 0x20 ‖ digest`, base32 lower, no
padding, prefix `b`.

**Golden table to reuse.** `drive-mind:internal/selftest/golden/files.json` holds 12 cases agreed by two
Kubo versions, over a deterministic byte stream (`xorshift64star-v1`): sizes 0, 1, 2^20−1, 2^20, 2^20+1,
2 MiB, 3 MiB+17, 17 MiB, 2^30−1, 2^30, 2^30+1 and about 1.1 GiB, each with `cid` and `leaf_count`
(`internal/selftest/selftest.go:24,82`) **[R]**.

### 4.2 Recommendations

| Decision | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|
| Identity of a stored file or attachment | The `dm-unixfs-1` CID, with `profile_id` recorded beside it as `drive-mind` does | SHA-256 of the whole file, hex | Not verifiable by range, and not the name `drive-mind` already records. Store the whole-file SHA-256 as an extra fingerprint; `drive-mind` computes it in the same pass (`drive-mind:README.md:17-19`) |
| Conformance | Port `golden/files.json` and the generator into Kin's `spec/vectors/` and make the Rust (and so the WASM) builder pass it | Trust a crate's defaults | The whole point of the profile is that defaults differ: plain `ipfs add` is CIDv0, 256 KiB chunks, 174 links (`profile-dm-unixfs-1.md:28-29`) |
| Builder | A small fixed-size chunker plus dag-pb encoding in `kin-format`, checked against the golden table **[A]** | A general UnixFS crate (`rust-unixfs` 0.6.0, `ipld-dagpb` 0.2.2 exist **[W]**) | Whether any crate can emit the links-first, 1024-link layout was not tested here. The table is the judge either way |
| Structured metadata | DAG-CBOR, CIDv1, sha2-256 | DAG-JSON as in `kith` | Kith's blocks are policy text meant to be read and fetched from gateways. Mail records carry bytes |
| A fourth scheme | None. Reuse the three codecs above | BLAKE3 or a custom hash tree | Breaks deduplication against `drive-mind` and the WebCrypto reasoning in 3.4 |
| Encrypted objects | If objects are encrypted at rest, follow `drive-mind`'s rule that the header never contains the plaintext CID, and record a ciphertext CID over the payload (`design.md:188`) | Plaintext CID as the object key | It tells the bucket owner which known files a tenant holds |

`drive-mind:docs/addendum-c-delegated-access.md` is a finished design for sharing on Kith primitives (a share
is a Kith delegation JWT with capability `{action: "dm:read", resource: 'Share::"<share_id>"'}`; keys sealed
with `vault::seal`; collections keyed by a `GroupKeyring`). It is the closest thing the owner has written to
Kin's "folders with sharing mechanics" and should be read before that part is designed **[R]** (lines 7-21).

---

## 5. Docker

### 5.1 What exists

| | `pvlt` | `cms` | `kith`, `llmrouter`, `drive-mind`, `mosaic` |
|---|---|---|---|
| Dockerfile | 15 lines, two stages | 55 lines, two stages | none |
| Build base | `rust:1.100-slim-bookworm@sha256:7c7d…` | `rust:1.100-slim` (unpinned), plus `pkg-config libssl-dev curl` | |
| Build step | `COPY . .` then `cargo build --release --locked -p pvlt-server` | stub `src/` to cache dependencies, `cargo build --release … \|\| true`, then the real source; no `--locked` | |
| cargo-chef | no | no | |
| Runtime base | `gcr.io/distroless/cc-debian12:nonroot@sha256:9dac…` | `debian:bookworm-slim` + `ca-certificates libssl3 curl` | |
| User | `USER nonroot` | `useradd --system --uid 10001 … cms`, `USER cms` | |
| Port | `EXPOSE 8443` | `EXPOSE 8080` | |
| Healthcheck | none (no shell or curl in the image) | `HEALTHCHECK --interval=30s --timeout=5s --start-period=10s CMD curl -f http://localhost:8080/health \|\| exit 1` | |
| Entry | `ENTRYPOINT ["/usr/local/bin/pvlt"]`, `CMD ["serve"]` | `ENTRYPOINT ["cms-server"]` | |
| Labels | none in the file; added by `docker/metadata-action` at release | same | |
| Web client in image | n/a | **no**: the React admin is not built or copied; `demo.sh` runs `npm run dev` beside the container | |
| `.dockerignore` | `target`, `.git`, `**/node_modules` | none | |
| Comment style | "Base images are pinned by digest (the tag is for people); Dependabot proposes updates." | section banners | |

Sources **[R]**: `pvlt:Dockerfile:1-15`, `pvlt:.dockerignore`, `cms:Dockerfile:1-55`, `cms:demo.sh:35-39`.

**Compose.**

| | `pvlt:compose.yaml` | `cms:docker-compose.yml` |
|---|---|---|
| Header | "An example for trying pvlt locally. It is NOT a production deployment" | none |
| Services | `postgres` (`postgres:17`), `minio` (`minio/minio`, `server /data`), `pvlt` (`build: .`) | `cms` (SQLite), `cms-pg`, `postgres` (`postgres:16-alpine`), `redis` (`redis:7-alpine`) |
| Selection | all services | profiles: `--profile sqlite`, `--profile postgres` |
| Ports | `"8443:8443"` on all host interfaces; admin 8444 not published | `"${CMS_BIND:-127.0.0.1}:8080:8080"`, loopback unless overridden |
| Volumes | `pgdata:/var/lib/postgresql/data`, `objects:/data`, `./secrets:/secrets:ro` | `cms_data:/app/data`, `pgdata`, bind mounts of config and content |
| Secrets | files in `./secrets` named by `*_FILE`; Postgres and MinIO passwords are `change-me` placeholders | `${JWT_SECRET:?…}`, `${POSTGRES_PASSWORD:?…}` must be set; `demo.sh` generates throwaway ones with `openssl rand` |
| Health | none; `depends_on: [postgres, minio]` with no condition | `pg_isready` healthcheck and `depends_on: postgres: condition: service_healthy` |
| Steps before it works | create `./secrets` with six files and a certificate, create the bucket, `pvlt init`, unseal (`RUNNING.md:347-348`) | copy `.env.example` or run `demo.sh` |

Sources **[R]**: `pvlt:compose.yaml:1-36`, `cms:docker-compose.yml:1-72`, `cms:.env.example`, `cms:demo.sh:17-33`.

### 5.2 How images are published

| | `pvlt:.github/workflows/release.yml` | `cms:.github/workflows/publish.yml` |
|---|---|---|
| Trigger | tag `v*` | tag `v*` |
| Gate | job `ci` calls `./.github/workflows/ci.yml` (`workflow_call`); `image` and `crates` both `needs: ci`. "Nothing is published unless CI passes." | `docker` `needs: crates`; no test run in this workflow |
| Permissions | top level `permissions: {}`; the job asks for `contents: read`, `packages: write`, `id-token: write` | job: `contents: read`, `packages: write` |
| Registry | `ghcr.io/${{ github.repository }}`, login with `GITHUB_TOKEN` | same |
| Tags | `type=semver,pattern={{version}}`, `{{major}}.{{minor}}`, `type=raw,value=latest` | identical |
| Architectures | not set, so the runner's: **amd64 only** | `platforms: linux/amd64,linux/arm64`, with no QEMU step in the file |
| Supply chain | `sbom: true`, `provenance: mode=max`, cosign v3 keyless: `cosign sign --yes "${IMAGE,,}@${DIGEST}"` | none |
| Cache | `type=gha`, `mode=max` | same |
| Actions | pinned to commit hashes with the release in a comment | pinned to major tags (`@v4`, `@v5`) |
| Also publishes | crates: checks the tag equals the Cargo version, skips if that version is already on crates.io, `cargo publish --workspace --locked` with `CARGO_REGISTRY_TOKEN` | crate first, same checks |

Sources **[R]**: `pvlt:.github/workflows/release.yml:1-83`, `cms:.github/workflows/publish.yml:1-100`.

What local documents say about the result **[R]** `pvlt:docs/RUNNING.md:344-347`: "a tagged release pushes
the image to `ghcr.io/cartercole/pvlt` (public, amd64 only) and the crates to crates.io. The image has been
smoke-tested from a compose stack and from a downstream deployment's compose project, with fake data". Tags
`v0.1.0`, `v0.2.0`, `v0.3.0` exist locally. I did not query the registry (section 0). Whether the `cms`
arm64 build has ever succeeded is not recorded locally.

Releases are prepared as a branch and pull request named for the version (`release-0.3.0`, commit "Release
0.3.0: auto-unseal through AWS KMS, and pvlt unseal (#12)"), then tagged **[R]** (`git log`, `git branch -a`).
The `pvlt` CI does not build the image, so the Dockerfile first runs at release time; the `cms` CI builds it
on every push without pushing (`cms:.github/workflows/ci.yml:77-91`) **[R]**.

`kith` publishes no image. Its release builds archives for four targets on native runners, including
`aarch64-unknown-linux-gnu` on `ubuntu-22.04-arm`, attaches them and `checksums.txt` to a GitHub release, and
pushes a generated Homebrew formula to a tap (`kith:.github/workflows/release.yml:49-128`,
`kith:packaging/archive.sh`, `kith:packaging/homebrew/formula.sh`) **[R]**.

### 5.3 Facts checked today that break a straight copy

| # | Finding | Evidence |
|---|---|---|
| 1 | **The `minio/minio` image is gone from Docker Hub.** The Hub API answers `{"message":"object not found"}` and an anonymous registry token is refused with `insufficient_scope`; `library/postgres` answers normally through the same calls. The source repository is archived; its README begins "THIS REPOSITORY IS NO LONGER MAINTAINED" and says the community edition is "distributed as source code only". Latest release tag `RELEASE.2025-10-15T17-29-55Z` | **[W]** `https://hub.docker.com/v2/repositories/minio/minio/`, `https://registry-1.docker.io/v2/minio/minio/tags/list`, `https://api.github.com/repos/minio/minio`, `https://raw.githubusercontent.com/minio/minio/master/README.md` |
| | Consequence: `pvlt:compose.yaml:11` (`image: minio/minio`) cannot be pulled on a clean machine, and `pvlt:scripts/smoke.sh:15,63-65` only works where the image is already cached (it runs with `--pull=never`) | **[R]** |
| | Maintained S3-compatible servers with public images today: RustFS 1.0.6 (Apache-2.0, 2026-11-15), SeaweedFS 4.54 (Apache-2.0, 2026-11-16), Versity Gateway v1.11.0 (Apache-2.0), Garage (AGPL-3.0; image `dxflrs/garage` updated 2026-11-22) | **[W]** `https://hub.docker.com/v2/repositories/<name>/`, `https://api.github.com/repos/<owner>/<repo>` |
| 2 | **The distroless base `pvlt` pins is no longer rebuilt.** `gcr.io/distroless/cc-debian12:nonroot` is still the pinned digest `sha256:9dac0a79…`, last uploaded 2026-08-21, and now also carries a `deprecated-public-image-…` tag. `cc-debian13` and `static-debian13` were rebuilt on 2026-11-12 and have `nonroot`, `nonroot-amd64`, `nonroot-arm64` | **[W]** `https://gcr.io/v2/distroless/cc-debian12/tags/list`, `…/cc-debian13/tags/list`, `…/static-debian13/tags/list` |
| | Consequence: Dependabot keeps a digest fresh within a tag; it will not move `debian12` to `debian13`. Build and runtime must move together: the glibc of `rust:…-slim-trixie` is newer than the one in `cc-debian12` **[M]** | |
| 3 | `rust:1.100-slim` on Docker Hub is now Debian 13 (trixie): it has the same digest as `1.100-slim-trixie`, `sha256:6f14b2b4b278ec0d50aa1d69541c304ce0f95e0f6268487aa9924af1c2e9aebe`, updated 2026-11-17. `1.100-slim-bookworm` still exists (2026-11-12) and its digest is the one `pvlt` pins. Today's `cc-debian13:nonroot` index is `sha256:cb87acc574abe719b6e5c547384defa2f7b1f24af9605d3f618cf852495d8be2` | **[W]** `https://hub.docker.com/v2/repositories/library/rust/tags?name=1.100`, `https://gcr.io/v2/distroless/cc-debian13/tags/list` |
| 4 | **The official Postgres image moved its volume in 18.** From 18 on, `PGDATA` is `/var/lib/postgresql/<major>/docker` and the declared volume is `/var/lib/postgresql`. For 17 and below the mount must be `/var/lib/postgresql/data`, and a mount at the parent "WILL NOT PERSIST database data" | **[W]** `https://raw.githubusercontent.com/docker-library/docs/master/postgres/content.md` (lines 99-103) |
| | Consequence: `pvlt`'s `pgdata:/var/lib/postgresql/data` is right for `postgres:17` and wrong for 18 or 19. The same image supports `POSTGRES_PASSWORD_FILE` | same file, line 109 |
| 5 | A GHCR package linked to a repository "inherits the access permissions (but not the visibility)". "When you first publish a package, the default visibility is private", and a package made public cannot be made private again. GitHub recommends the `org.opencontainers.image.source` label; for a multi-arch image the description comes from an annotation on the index | **[W]** `https://raw.githubusercontent.com/github/docs/main/content/packages/learn-github-packages/configuring-a-packages-access-control-and-visibility.md`, `…/working-with-the-container-registry.md` |
| 6 | Native arm64 runners exist as labels `ubuntu-24.04-arm`, `ubuntu-22.04-arm`, `ubuntu-26.04-arm`; `ubuntu-latest` is 24.04 x64 | **[W]** `https://raw.githubusercontent.com/actions/runner-images/main/README.md` |
| 7 | Docker's documentation now leads with a reusable workflow, `docker/github-builder/.github/workflows/build.yml@v1`, that builds one platform per native runner and assembles the manifest, with signed SLSA provenance. QEMU on one runner is the documented fallback | **[W]** `https://raw.githubusercontent.com/docker/docs/main/content/manuals/build/ci/github-actions/multi-platform.md`, `https://raw.githubusercontent.com/docker/github-builder/main/README.md` |
| 8 | `docker/metadata-action` defaults to `flavor: latest=auto`, and pre-release tags only extend `{{version}}`. With `type=raw,value=latest`, as both workflows have, a tag such as `v1.0.0-rc.1` also moves `latest` | **[W]** `https://raw.githubusercontent.com/docker/metadata-action/master/README.md` (lines 402-413, 541-544) |
| 9 | The actions `pvlt` pins are current: `actions/checkout` v7.0.1, `docker/setup-buildx-action` v4.4.1, `docker/login-action` v4.8.0, `docker/metadata-action` v6.2.0, `docker/build-push-action` v7.4.0, `sigstore/cosign-installer` v4.1.3 (cosign v3.1.4), `actions/setup-node` v7.1.0. Newer: `astral-sh/setup-uv` v10.4.0 (pinned v10.3.3), `EmbarkStudios/cargo-deny-action` v2.1.3. Also current: `docker/setup-qemu-action` v4.4.0, `Swatinem/rust-cache` v2.9.3, `actions/attest-build-provenance` v4.2.2 | **[W]** `https://api.github.com/repos/<owner>/<repo>/releases/latest` |

### 5.4 Gaps between the existing files and "start it and play with it"

1. Neither Compose file pulls a published image; both say `build: .`. A first look costs a full Rust
   release build.
2. `pvlt` needs hand-made secrets, a certificate, a bucket, `init` and an unseal before the first request.
3. `pvlt`'s image is amd64 only. On Apple Silicon it runs under emulation; `RUNNING.md:340-342` notes its
   Linux paths "have run only in an amd64 image under emulation on Apple Silicon".
4. The `cms` image does not contain its web client.
5. No image has a healthcheck that works without a shell.
6. The S3 service `pvlt` bundles can no longer be pulled (5.3 #1).
7. Kin's sign-in depends on a Kith hub, and **Kith has no image**. `kith-hub` is a library with
   `HubConfig::new(issuer, data_dir)`, `Hub::open(cfg)`, `pub fn router(hub: Arc<Hub>) -> Router` and
   `pub async fn serve(cfg: HubConfig, addr: &str)` (`kith:crates/kith-hub/src/lib.rs:101,158,403,1477,1587`);
   the `kith hub serve` command wraps it, default address `127.0.0.1:7777`, state in a data directory (a
   SQLite file, key files and key event logs) **[R]**.
   A passkey works on `http://localhost` because browsers treat it as a secure context **[M]**.

### 5.5 Recommendations

| # | Decision | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|---|
| D1 | Registry and name | `ghcr.io/cartercole/kin`, built by `GITHUB_TOKEN`; set the package public after the first push | Docker Hub as well | Needs an account and a long-lived token. Both existing projects use GHCR only. A second `images:` line adds it later |
| D2 | Architectures | `linux/amd64` and `linux/arm64` from the first release | amd64 only (`pvlt`) | Fails the request on Apple Silicon laptops and ARM boards, which is where people try self-hosted software |
| D3 | How to build two architectures | One job per architecture on native runners (`ubuntu-24.04`, `ubuntu-24.04-arm`), push by digest, a third job creates the manifest list, then sign. Uses only actions `pvlt` already pins. `kith` already builds arm64 natively | Docker's `github-builder` reusable workflow (5.3 #7) | Less YAML and it is where Docker is heading, but it is a new dependency running with `id-token: write`, its signature format differs from the `cosign sign` step `pvlt` documents, and I did not test it against GHCR. Revisit when `pvlt` adopts it. QEMU on one runner (`cms`) loses on build time for a large Rust workspace |
| D4 | Base images | `rust:1.100-slim-trixie@<digest>` to `gcr.io/distroless/cc-debian13:nonroot@<digest>`, both pinned, tag kept "for people" | Copy `pvlt`'s bookworm and debian12 pair | The runtime base is deprecated and unpatched since August (5.3 #2) |
| | | | `debian:trixie-slim` with curl (`cms` style) | A shell and curl only to serve the healthcheck; the binary can do that itself (D7) |
| D5 | Dependency caching | None beyond `pvlt`'s plain two stages; add a BuildKit cache mount for local rebuilds if wanted | `cargo-chef` 0.1.78 **[W]** | Release images are built cold on a tag anyway. It adds a build tool to a supply chain kept deliberately small. Neither existing Dockerfile uses it |
| D6 | User and state | `USER nonroot` (uid 65532). State directories copied in with numeric ownership (`COPY --chown=65532:65532`), because a named volume takes its first ownership from the image and distroless has no shell to `chown` **[M]** | Run as root | Against both existing images |
| D7 | Healthcheck | `HEALTHCHECK … CMD ["/usr/local/bin/kin", "healthcheck"]`: a subcommand that requests its own `/healthz` and exits 0 or 1. Mirror it in Compose with `condition: service_healthy` | None (`pvlt`) | Compose cannot order start-up or show a failed start |
| D8 | Plain HTTP in the default image | Allow it by an explicit setting (name it for what it is, for example `KIN_PLAINTEXT_LISTENER=true`), warn at every start, report `"insecure": true` on `/readyz`, and have Compose publish it on `127.0.0.1` only (`cms`'s `${BIND:-127.0.0.1}` pattern). TLS in process when a certificate is configured | Compile it out behind `dev-insecure` and ship a second `-dev` image | That is `pvlt`'s rule and it is structural. But the request is one image people can start, a container cannot tell a loopback mapping from a public one, and the `kith` hub, `cms` and `llmrouter` all listen in plain HTTP by design. **The owner should confirm this**, since `DECISIONS.md:17-24` chose the other way for a vault |
| D9 | Web client | Build the WASM client in the build stage and embed it in the binary, so the image is the whole product | Serve it from a second container or a dev server (`cms`) | A first run with no interface is not a first run |
| D10 | Compose file | `compose.yaml` (the `pvlt` name) that references the **published image by version**, with profiles for optional parts (`cms` pattern) and `build: .` in an override file for contributors | `build: .` only | Minutes of compilation before anything appears |
| D11 | Secrets in the quick start | A one-shot service writes random credentials into a `secrets` volume if they are missing; Postgres reads `POSTGRES_PASSWORD_FILE`, Kin reads `KIN_DATABASE_URL_FILE`. No placeholder passwords in the file. Keep a `scripts/demo.sh` that waits for health and prints the address and first-run sign-in, as `cms:demo.sh` does | `${VAR:?}` variables the user must export (`cms`) | Needs a `.env` step or a wrapper script before `docker compose up` works |
| | | | `change-me` placeholders (`pvlt`) | Placeholders get deployed |
| D12 | Object storage in the quick start | No S3 service by default (2.5, "Bucket-less mode"). An `s3` profile adds a maintained S3-compatible server | Bundle one always (`pvlt`) | 5.3 #1, plus bucket creation and credentials as extra steps |
| D13 | Postgres in the quick start | `postgres:18` with the volume at `/var/lib/postgresql`, and a comment saying why | Copy `pgdata:/var/lib/postgresql/data` | Silently loses data on 18 and later (5.3 #4) |
| D14 | Tags | `X.Y.Z`, `X.Y`, and `latest` through `flavor: latest=auto` | `type=raw,value=latest` (both existing workflows) | A release candidate would move `latest` (5.3 #8) |
| D15 | Supply chain | Keep `pvlt`'s set: SBOM, `provenance: mode=max`, cosign v3 keyless on the index digest, actions pinned by commit, release gated on CI | None (`cms`) | The owner's newest workflow already documents how to verify |
| D16 | Image in CI | Build the image (no push, amd64) on pull requests, as `cms` does | First build at release (`pvlt`) | A broken Dockerfile is found when the tag is already public |
| D17 | Kith in the quick start | Add a Dockerfile and the same `image` job to the `kith` repository, and have Kin's Compose reference `ghcr.io/cartercole/kith:<version>` started with `--signup` | Link `kith-hub` into the Kin binary for a one-container trial | Couples Kin's release to the hub's SQLite store and its dependencies, and blurs the line the other integrations keep: `cms` and `llmrouter` are plain relying parties. Needs the owner's decision, and work in another repository |

**Sketch of the Dockerfile** **[A]**. Not built. It follows `pvlt:Dockerfile` line for line except where
marked.

```dockerfile
# syntax=docker/dockerfile:1
# Base images are pinned by digest (the tag is for people); Dependabot proposes updates.
FROM rust:1.100-slim-trixie@sha256:<digest> AS build
WORKDIR /src
# The browser client needs the wasm target, and a wasm-bindgen that matches the version pinned in kin-web exactly.
RUN rustup target add wasm32-unknown-unknown && \
    cargo install --locked wasm-bindgen-cli --version 0.2.130
COPY . .
RUN scripts/build-web.sh && \
    cargo build --release --locked -p kin-server && \
    cp target/release/kin /kin && mkdir /state

# The default feature set only.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:<digest>
COPY --from=build /kin /usr/local/bin/kin
# A new volume takes its ownership from the image, and this image has no shell to chown with.
COPY --from=build --chown=65532:65532 /state /data
COPY --from=build --chown=65532:65532 /state /secrets
USER nonroot
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s CMD ["/usr/local/bin/kin", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/kin"]
CMD ["serve"]
```

**Sketch of `compose.yaml`** **[A]**. Syntax checked with `docker compose config` (Compose v5.5.0) **[C]**;
the images named do not exist yet and nothing was pulled or run. The Kith hub service is left out until D17
is decided.

```yaml
# An example for trying Kin on one machine. It is NOT a production deployment: it serves plain HTTP on loopback,
# keeps objects in a local volume and makes its own passwords (see docs/RUNNING.md).
name: kin
services:
  # Runs once: writes random credentials into the `secrets` volume if they are not there yet.
  secrets:
    image: ghcr.io/cartercole/kin:0.1.0
    command: ["demo-secrets", "/secrets"]
    volumes: ["secrets:/secrets"]
  postgres:
    image: postgres:18
    depends_on:
      secrets: { condition: service_completed_successfully }
    environment:
      POSTGRES_DB: kin
      POSTGRES_PASSWORD_FILE: /secrets/postgres_password
    # 18 and later keep their data under /var/lib/postgresql; 17 and earlier need /var/lib/postgresql/data.
    volumes: ["pgdata:/var/lib/postgresql", "secrets:/secrets:ro"]
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U postgres -d kin"]
      interval: 5s
      timeout: 5s
      retries: 20
  kin:
    image: ghcr.io/cartercole/kin:0.1.0
    depends_on:
      postgres: { condition: service_healthy }
    # Loopback only. Put a TLS-terminating proxy in front, or set KIN_TLS_CERT and KIN_TLS_KEY, for anything else.
    ports: ["${KIN_BIND:-127.0.0.1}:8080:8080"]
    environment:
      KIN_DATABASE_URL_FILE: /secrets/database_url
      KIN_OBJECT_DIR: /data/objects
      KIN_LISTEN: 0.0.0.0:8080
      KIN_PLAINTEXT_LISTENER: "true"
    volumes: ["secrets:/secrets:ro", "objects:/data"]
    healthcheck:
      test: ["CMD", "/usr/local/bin/kin", "healthcheck"]
      interval: 10s
      timeout: 3s
      retries: 12
  # An S3-compatible bucket in place of the local volume: docker compose --profile s3 up
  s3:
    image: rustfs/rustfs:1.0.6
    profiles: ["s3"]
    volumes: ["s3data:/data"]
volumes: { pgdata: {}, secrets: {}, objects: {}, s3data: {} }
```

The setting names (`KIN_OBJECT_DIR`, `KIN_PLAINTEXT_LISTENER`, `demo-secrets`) are placeholders of mine. The
choice of S3 server for the profile and the smoke test is open: none of the four in 5.3 was run here against
`object_store`.

**Release workflow** **[A]**: copy `pvlt:.github/workflows/release.yml` and change the `image` job into
three: `image-amd64` and `image-arm64` (same steps, `outputs: type=image,push-by-digest=true`, on
`ubuntu-24.04` and `ubuntu-24.04-arm`), then `image-manifest` (`docker buildx imagetools create` with the
tags from `docker/metadata-action`, then `cosign sign` on the index digest). Keep `permissions: {}` at the
top and `needs: ci` on every job. The exact inputs are **[M]** and need a dry run on a pre-release tag.

---

## 6. CI and release

### 6.1 Workflows

| Repo | File | Triggers | Jobs and what they run |
|---|---|---|---|
| `pvlt` | `ci.yml` | `push`, `pull_request`, `workflow_call` | `test` (Postgres 17 service): `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`, again with `--features pvlt-server/dev-insecure`; `cargo test --workspace --locked -- --include-ignored`; the `dev-insecure` marker check; `uv run gen_vectors.py --check`; `node --test` on the TypeScript client; `python3 -m unittest`. `msrv`: `cargo check --workspace --locked` on 1.94. `audit`: `EmbarkStudios/cargo-deny-action` |
| `pvlt` | `release.yml` | tag `v*` | `ci`, then `image` and `crates` (5.2) |
| `kith` | `ci.yml` | `push` to `main`, `pull_request`; `concurrency` cancels superseded runs | `rust` on `ubuntu-latest` and `macos-15`: clippy `-D warnings`, tests. `js`: `npm ci`, `npm test`, `tsc --noEmit` (Node 24). `python`: `uv sync --frozen`, `pytest`. `cli-flows`: real hub and CLI, 20-minute limit. `audit`: `cargo audit`, `npm audit --omit=dev`, `pip-audit`, each `continue-on-error` |
| `kith` | `release.yml` | tag `v*` | version checks for Cargo, `package.json` and `pyproject.toml`; four native builds; GitHub release with checksums; Homebrew tap |
| `cms` | `ci.yml` | `push` to `main`/`master`, `pull_request` | `check` (fmt, clippy, test), `frontend` (`npm ci`, `npm run build`), `audit` (`cargo audit`, `npm audit --audit-level=high`), `docker` (build, no push) |
| `cms` | `publish.yml` | tag `v*` | `crates`, then `docker` |
| `llmrouter` | `ci.yml`, `publish.yml` | `push` to `master`, `pull_request`; tag `v*` | test, clippy, fmt; publish with `rust-lang/crates-io-auth-action@v1` (OIDC, `id-token: write`, no stored token) |
| `drive-mind` | `ci.yml` | `push`, `pull_request` | `go vet`, tests, race tests, static build, `dm selftest` on Ubuntu and macOS; optional self-hosted `parity` job |

Sources **[R]**: the workflow files named, read in full.

House rules visible in the two newest sets (`pvlt`, `kith`) **[R]**:

- "Every action is pinned to a commit; the comment says which release it is. Dependabot proposes updates."
  (`pvlt:ci.yml:6`). `kith` adds how to find a pin: `gh api repos/actions/checkout/commits/v5.1.0 --jq .sha`
  (`kith:ci.yml:4-6`).
- Least privilege: `permissions: { contents: read }` in CI; `permissions: {}` at the top of the release
  workflow, "each job asks for what it needs" (`pvlt:release.yml:8-9`). `persist-credentials: false` on
  checkout in `kith`.
- Every non-obvious line has a comment that says why (`pvlt:ci.yml:23,32-33,40`).
- `--locked` on every cargo command; `Cargo.lock` committed.
- The tag must equal the manifest version, checked in every release workflow (`pvlt:release.yml:70-73`,
  `kith:release.yml:32-42`, `cms:publish.yml:21-29`).
- Re-running a release is safe: "skip when this version is already on crates.io" (`pvlt:release.yml:74-79`).
- Dependabot: `pvlt` covers `github-actions` (grouped into one pull request, with the reason in a comment)
  and `docker`; `cms` covers `cargo`, `npm`, `github-actions`, `docker`, all weekly.

### 6.2 `cargo-deny`

**[R]** `pvlt:deny.toml:1-20`, complete:

```toml
[advisories]
version = 2
ignore = ["RUSTSEC-2026-0387"]   # with a six-line comment: what, why it cannot be updated, why it does not apply, when to revisit

[licenses]
version = 2
allow = ["MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause", "ISC",
         "Unicode-3.0", "Zlib", "CC0-1.0", "MPL-2.0", "OpenSSL", "CDLA-Permissive-2.0"]

[bans]
multiple-versions = "warn"
wildcards = "deny"

[sources]
unknown-registry = "deny"
unknown-git = "deny"
```

- Twelve licences. The only copyleft one is MPL-2.0 (file-level). No GPL, LGPL or AGPL.
- Every ignored advisory has a reason and an exit condition. `cms` states the rule: "Every entry needs a
  reason and an exit condition." (`cms:.cargo/audit.toml:1`) **[R]**.
- `kith` and `cms` run `cargo audit` instead; `kith` lets it report without failing the run and tracks the
  open advisories in `docs/roadmap.md:334-350` **[R]**.

What that list would reject among crates a mail suite might reach for **[W]** (crates.io licence fields):
`sieve-rs` 0.7.3 is `AGPL-3.0-only`; `minicbor` 2.3.1 is `BlueOak-1.0.0`. Passing: `mail-parser` 1.0.1 and
`mail-auth` 0.15.1 (`Apache-2.0 OR MIT`), `hickory-resolver` 0.26.3, `lettre` 0.11.24 (MIT), `ammonia` 4.2.5,
`lol_html` 3.0.3 (BSD-3-Clause), `cedar-policy` 4.15.0, `serde_ipld_dagcbor` 0.7.0, `cid` 0.11.3 (MIT),
`leptos` 0.8.23 (MIT), `rust-embed` 8.14.0 (MIT).

`unknown-git = "deny"` matters for Kith: `kith-core` and `kith-hub` have no crates.io publishing step in
`kith:.github/workflows/release.yml`, and their manifests have no `repository` field. A git dependency on
them fails this policy unless the repository is listed under `[sources] allow-git` **[R]**. `kith-core` also
brings the older RustCrypto line (`sha2` 0.10, `ed25519-dalek` 2, `p256` 0.13) and with it the same
`RUSTSEC-2026-0387` that `pvlt` ignores (`kith:docs/roadmap.md:344-350`) **[R]**.

### 6.3 Security policy

| | `pvlt:SECURITY.md` (10 lines) | `kith:SECURITY.md` (41 lines) | `cms:SECURITY.md` (long) |
|---|---|---|---|
| Opens with | status: "**pre-alpha and has had no independent security review**" | status: "**It is not production ready.**" with a link to known gaps | how to report |
| Channel | GitHub "Report a vulnerability" | email `carter@cartercole.com` | GitHub private reporting |
| Promise | "an acknowledgement within a few days; this is a volunteer project and no fixed fix time is promised" | "an answer within a few days … There is no bounty." | acknowledgement within a few days |
| Scope | what counts, with a pointer to the threat model | the specification counts as much as the code | supported versions, then "Deploying safely" in seven numbered steps and the authentication model |

**[R]**. Threat models are tables of numbered adversaries with a required outcome each (T1 to T10,
`pvlt:REQUIREMENTS.md:156-171`).

### 6.4 Recommendations

| Decision | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|
| CI base | `pvlt:ci.yml` (fmt, clippy twice, tests with a Postgres service, vectors check, MSRV job, cargo-deny), with `kith`'s triggers (`push` to `main` + `pull_request` + `workflow_call`) and `concurrency` block | `pvlt`'s triggers as they are | `on: [push, pull_request]` runs twice for a branch with an open pull request |
| Advisories | `cargo-deny` that fails the build, with documented ignores | `cargo audit` with `continue-on-error` (`kith`) | A report nobody must act on is not a gate. `kith`'s own comment explains the trade; `pvlt`'s method keeps the gate and the escape hatch |
| Licence list | Start from `pvlt`'s twelve unchanged. Add one only with a comment naming the crate that needs it | Widen it up front | The list is the statement of what the project may ship |
| Dependabot | `cms`'s four ecosystems with `pvlt`'s grouping for actions | Actions and Docker only (`pvlt`) | Cargo updates otherwise arrive only as advisories |
| Pinning | Commit hashes with the version in a comment | Major tags (`cms`, `llmrouter`) | "a moved tag cannot change what runs" (`kith:ci.yml:4`) |
| crates.io | Publish `kin-format` and any client crate; decide separately for the server. Use `cargo publish --workspace --locked` with the skip check. Move to trusted publishing (`llmrouter`'s action) once the crates exist | Stored `CARGO_REGISTRY_TOKEN` (`pvlt`, `cms`) | A long-lived secret. A crate's first publish still needs a token **[M]** |
| Security policy | `pvlt`'s shape: status first, GitHub private reporting, scope, pointer to the threat model, plus `carter@cartercole.com` as a second channel | Email only (`kith`) | The two newer repos use private reporting |
| Release steps | Branch `release-X.Y.Z`, pull request "Release X.Y.Z: …", merge, tag `vX.Y.Z` | `release.sh` that bumps, commits, tags and pushes (`llmrouter`) | It pushes to the default branch without review and uses GNU `sed -i` |
| Extra artifacts | Not at first. Add `kith`'s archives and Homebrew formula when there is a `kin` operator CLI worth installing alone | Ship them from the start | The image is the product |

---

## 7. Documentation style

### 7.1 README

| Element | `pvlt:README.md` | `kith:README.md` | `drive-mind:README.md` |
|---|---|---|---|
| First lines | Name, then one paragraph: what it is, how it stores data, the one idea, what it replaces | Name with a tagline, then a blockquote "Working name. A spec, a protocol, and implementations …" | Name, one sentence, then the milestone |
| Status | Blockquote right under the introduction: "**Status: pre-alpha. Do not put real personal data in it.**" followed by what is missing | "**Status:**" paragraph near the end, linking to known gaps | "This repository is at **milestone M0: …** It does not copy, repair, encrypt, mount or share anything yet." |
| What works | `## What works today`: about ten bullets, each one capability with a link to the document that defines it | bullets of capabilities at the top; "What works today" lives in `docs/roadmap.md` | `## What works today`, each bullet ending in how it was verified |
| Use | pointers to `docs/RUNNING.md`, `docs/PLAN.md`, `REQUIREMENTS.md` | `## Install`, `## Try it`, `## Use it` with one long commented command block | `## Quick start`, `## Commands` table |
| Layout | `## Layout`, table `Path \| What` | same table | code block listing packages |
| Build and test | one block with trailing comments | `scripts/*.sh` list with what each exercises | `make` targets |
| Licence | `## License`, two lines | one sentence with a link to `SECURITY.md` | names third-party code and its licence |

**[R]** `pvlt:README.md:1-62`, `kith:README.md:1-215`, `drive-mind:README.md:1-103`. No badges except one
banner image in `llmrouter`. Per-crate READMEs repeat the status banner (`pvlt:crates/pvlt-core/README.md`).

### 7.2 `spec/` versus `docs/`

| Directory | `kith` | `pvlt` |
|---|---|---|
| `spec/` | Normative chapters `01-identity.md` … `10-delegated-administration.md`, a `README.md` with a diagram, the document table, conventions and conformance profiles, and `test-vectors/*.json`. Sections are numbered `§7.13` and cited from code, changelog and commits. Unbuilt parts are marked "(draft, not implemented)" in place | `spec/reference/` (Python reference) and `spec/vectors/` only |
| `docs/` | `roadmap.md`, `prior-art.md`, topic notes | `FORMAT.md` (normative for bytes), `DECISIONS.md`, `PLAN.md`, `RUNNING.md`, `MIGRATING.md`; upper-case names |
| Root | `README.md`, `CHANGELOG.md`, `SECURITY.md`, `CLAUDE.md`, `LICENSE`, `NOTICE` | `README.md`, `REQUIREMENTS.md`, `CONTRIBUTING.md`, `SECURITY.md`, `LICENSE` |

**[R]**. `kith`'s spec says the implementations "must not be the only way to read the spec"
(`kith:spec/README.md:6-7`), and its conventions fix canonical JSON, base64url and digests once for every
chapter (`spec/README.md:93-102`).

### 7.3 `DECISIONS.md`

**[R]** `pvlt:docs/DECISIONS.md` (117 lines). One file, not one file per decision.

1. Opening line: what the list is, its date, and that "Each one is open until the maintainer confirms it."
2. A numbered table `# | Decision | Default taken | Status`. Status is `open`, `**open**` with a note, or
   `**settled**, 2026-11-15. See PLAN.md 3.6.` Numbers match "Open decisions" in `REQUIREMENTS.md` §6.
3. Dated sections, `## Staging versus production (2026-11-15)`, each a few bullets of what was decided and
   why, with open sub-points labelled "Open:".
4. A **production gates** table `# | Gate | Milestone`, each row carrying its current state in bold with a
   date ("**Written and tested on macOS 2026-11-15; Linux is compile-checked only, so not met until it runs
   on Linux.**").
5. `## Deviations from REQUIREMENTS.md`: `D1`, `D2`, `D3`, each naming the requirement section it departs
   from and the reason.
6. A review section listing each finding as "what changed in behaviour", with before and after.

`REQUIREMENTS.md` closes with "Open decisions" (numbered, each with a recommendation) and "Verify before
relying on this document" (`pvlt:REQUIREMENTS.md:518-543`); unverified statements inside it are marked
"**(verify)**" (`REQUIREMENTS.md:14`) **[R]**.

### 7.4 `roadmap.md` and `PLAN.md`

`kith:docs/roadmap.md` (479 lines) **[R]**: five parts in this order.

1. `## What works today (verified by scripts/test-all.sh, scripts/cli-flows.sh, scripts/demo.sh)`: bold
   topic, spec link, what works, and how it was checked, including what it was *not* checked against
   ("Tested against a stand-in provider, not yet against Telegram itself").
2. `## Known gaps in the reference code (not production ready)`: includes "Found in the November 2026
   review, not yet fixed" with each defect stated plainly.
3. `## Still open from the October 2026 audit`.
4. `## Open questions (need a decision)`: numbered, each with a recommendation.
5. `## Suggested next milestones`: table `# | Milestone | Why`; finished rows are struck through and say
   "Done ([spec §7])".

`pvlt:docs/PLAN.md` (505 lines) **[R]**: status line with dates; what blocks the first line of code; the
workspace tree and the owns / must-not table; a dependency table with a note per crate; design rules;
build order by milestone M0 to M7 where each step is annotated "**Done (2026-11-15)**", "**Not done.**" or
"**Done except …**"; "What X does and does not do yet" paragraphs with test counts; a tests table; risks.

### 7.5 `CLAUDE.md`

| Section in `kith:CLAUDE.md` (62 lines) | Content |
|---|---|
| Opening | What the repository is, where the overview, the normative text and the task list are |
| `## Working on the roadmap` | What "work on roadmap" means, and the four documents to update together. "Write the test first and watch it fail for the right reason. Do not commit unless asked." |
| `## Checking a change` | The commands, how long each takes, what each needs, the fixed ports, "run them one at a time" |
| `## Shared conformance vectors` | Table: file, run by, regenerate with |
| `## Conventions` | Four security invariants and the contact-address rule |

`llmrouter:CLAUDE.md` (100 lines): commands, architecture, the request pipeline, key modules, and numbered
recipes ("Adding a new plugin") **[R]**. `pvlt` has none; its equivalents are `CONTRIBUTING.md` and
`PLAN.md`.

The owner's global rules apply to every repository and belong in Kin's file too: repositories live in the
`CarterCole` GitHub organisation, identifiers are `com.cartertech.*` (as in `drive-mind:docs/design.md:37`),
contact address `carter@cartercole.com`, examples use `example.com`, commits use the configured git identity.

### 7.6 `CHANGELOG.md`

Only `kith` has one **[R]** (`kith:CHANGELOG.md:1-60`). Preamble: "entries record what changed in behaviour,
not a promise about compatibility. Versions follow the workspace version in `Cargo.toml`." Then
`## Unreleased`, `## 0.3.0 (2026-11-11)`, each with `### Added`, `### Changed`, `### Fixed`. An entry starts
with a bold noun phrase and the spec section, then says what happens now and what happened before:
"**A one-time code alone no longer signs in** (spec §2.3). `/oauth/login` and `/v1/auth/verify` used to …".

Commit subjects are full descriptive phrases, often with the area first and the spec section last: "Tokens:
bound attenuation blocks before any Datalog runs (#11)", "Joining devices: from a terminal, or a phone by QR
code, approved by the manage policy (spec §7.13)", "Release 0.2.0" **[R]** (`git log`).

### 7.7 Tone and sentence style

Derived from all the documents above **[R]**:

1. State what works, what does not, and what was never run, next to each other. `RUNNING.md` ends with
   `## What is not done`. `README` bullets end with how the thing was verified.
2. State limits beside claims: "That is documented, not hidden." (`PLAN.md:130-131`); "so this narrows the
   window; it does not close it" (`pvlt:crates/pvlt-server/src/secret.rs:6-7`).
3. Dates are ISO and attached to status. Status words are bold: **open**, **settled**, **Done**, **Not done**.
4. Numbers are exact: ports, byte counts, seconds, test counts, repeat counts.
5. Short declarative sentences. No emoji, no exclamation marks, no words of praise.
6. Reasons are given once, where the decision is, and rejected options are recorded.
7. Comments explain why and cite the document: "FORMAT.md section 5", "PLAN.md 3.8", "spec §7.9".
8. Tables for anything with more than two attributes; code fences carry a language tag.
9. Prose wraps near 115 columns in `pvlt` and near 90 in `kith` (measured: 90th percentile line length 112
   and 86) **[C]**.
10. Spelling in prose leans British (behaviour, serialised, licence in `mosaic`); identifiers and standard
    terms stay as the standard spells them (authorization, `license` in manifests).

### 7.8 Licensing

| Repo | Licence | Files | Headers in source |
|---|---|---|---|
| `pvlt` | Apache-2.0 | `LICENSE` at the root and an identical copy in every crate | none |
| `kith` | Apache-2.0 | `LICENSE` (identical to `pvlt`'s) and a four-line `NOTICE`: name, copyright year and holder, "Licensed under the Apache License, Version 2.0. See LICENSE." | none |
| `cms` | AGPL-3.0-only | `LICENSE` | none |
| `llmrouter`, `drive-mind`, `mosaic` | MIT | `LICENSE` or `LICENSE-MIT`; `drive-mind` appends a third-party notice for copied code | only in the one copied file |

**[R]** (`diff` shows the Apache files identical; grep finds no SPDX lines). `pvlt:REQUIREMENTS.md:521` puts
the choice as "Apache-2.0 (recommended; patent grant, permissive) versus AGPL (forces hosted forks to
publish)".

### 7.9 Recommendations

| Decision | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|
| README | `pvlt`'s skeleton: paragraph, status blockquote, `## What works today`, a three-command quick start with Docker first, `## Layout` table, `## Build and test`, `## License` | `kith`'s long command catalogue | Kin's first screen should be the Docker quick start the request asks for |
| Normative text | `spec/` in `kith`'s numbered-chapter form for behaviour (JMAP profile, domain verification records, remote-content rules, sharing), with `spec/vectors/` and `spec/reference/`; `docs/FORMAT.md` for bytes at rest | Everything in `docs/` | Kin has both a wire protocol surface and stored bytes; the owner already separates them this way across the two projects |
| Decisions | One `docs/DECISIONS.md` in `pvlt`'s format, numbered to match "Open decisions" in the requirements | One ADR file per decision | The log is short, dated and cross-referenced by number; splitting it scatters that |
| Status tracking | `docs/roadmap.md` in `kith`'s five-part form | `PLAN.md` with per-step notes | `PLAN.md` suits one build sequence. Kin is a suite of apps released one at a time, which the works / gaps / questions / milestones form fits |
| Requirements | `REQUIREMENTS.md` at the root with goals, non-goals, a numbered threat-model table, milestones `M \| Scope \| Done when`, open decisions, "Verify before relying on this document" | Fold into the README | It is the document every later one cites by section number |
| Operator guide | `docs/RUNNING.md`: status, "What it is, in one paragraph", a settings table `Variable \| Meaning` with defaults in parentheses, first start, then `## What is not done` | Wiki or site | Versioned with the code and linked from the README |
| Agent notes | `CLAUDE.md` in `kith`'s form, plus the owner's global rules | None (`pvlt`) | Kin has the cross-document update rule that `kith`'s file exists to enforce |
| Changelog | `kith`'s format from the first release | GitHub generated notes only | Behaviour changes with before and after are how the owner records security-relevant changes |
| Licence | Apache-2.0 with `LICENSE` and `NOTICE` (as `kith`), copied into each published crate (as `pvlt`), no per-file headers | AGPL-3.0-only (`cms`) | Kin pairs with Kith, publishes crates others will reuse, and the dependency policy already assumes permissive output. AGPL is the choice if the owner wants hosted forks to publish; it would also open the door to AGPL dependencies. **Owner's call** |

---

## 8. Web and front-end conventions

### 8.1 What exists

| Repo | Approach | Build | Source |
|---|---|---|---|
| `mosaic/web` | Rust to WASM through `wasm-bindgen`, hand-written HTML, CSS and ES modules, no framework, **no bundler**, no npm | `cargo build --release --target wasm32-unknown-unknown -p mosaic-web`, then `wasm-bindgen --target web --out-dir www/pkg …`. `wasm-bindgen = "=0.2.127"` with the comment "Must match the installed wasm-bindgen-cli exactly." | `mosaic:web/Cargo.toml:9-24`, `web/build.sh:12-17` **[R]** |
| same | The WASM instance lives in a Web Worker; the page only sends messages. A threaded build (nightly, `-Z build-std`, shared memory) is optional and falls back to the single-threaded one | `web/build.sh:19-30`, `web/www/worker.js:1-9` | **[R]** |
| same | Cross-origin isolation headers for threads: COOP `same-origin`, COEP `require-corp` | `web/serve.py:29-33` | **[R]** |
| same | Cache busting by content hash: every asset is requested as `<name>?v=<hash>`, the HTML is never cached; "a changed hash is a changed cache entry" | `web/deploy.sh:43-58`, `worker.js:10-14` | **[R]** |
| same | Panics routed to the console with `std::panic::set_hook`; errors cross the boundary as `JsError` | `mosaic:web/src/lib.rs:31-40` | **[R]** |
| `kith-hub` pages | Server-rendered HTML templates compiled in with `include_str!`, placeholders `{{STYLE}}`, `{{COMMON_JS}}`, `{{BRAND}}`, `{{NONCE}}`, `{{DATA}}`. "Data is embedded as JSON (with `<` escaped) and read with `textContent`, never interpolated into HTML. Each response gets a CSP nonce." | none: plain files | `kith:crates/kith-hub/src/pages.rs:1-56` **[R]** |
| same | CSP: `default-src 'none'; script-src 'nonce-…'; style-src 'nonce-…'; connect-src 'self'; img-src 'self' data:; form-action 'self'; frame-ancestors 'none'; base-uri 'none'`, plus `Cache-Control: no-store`, `Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff` | | `pages.rs:62-76` **[R]** |
| same | Theme as CSS custom properties on `:root`: `--bg --card --ink --muted --line --accent --accent-ink --danger --ok`, `color-scheme: light dark`, dark values under `prefers-color-scheme: dark`, system font stack. Brand name set once with `set_brand()`, restricted to letters, digits and spaces | | `kith:crates/kith-hub/src/pages/style.css:1-9`, `pages.rs:20-33` **[R]** |
| same | Accessibility basics: `role="status" aria-live="polite"`, `:focus-visible` outlines, labelled inputs, `autocomplete` hints | | `pages/login.html:30`, `style.css:32` **[R]** |
| `llmrouter` | One static page compiled in: `const DASHBOARD_HTML: &str = include_str!("../static/dashboard.html")`, live data over SSE | none | `llmrouter:src/server.rs:36` **[R]** |
| `cms/frontend` | React 18, Vite 8, Tailwind 3, Relay, TypeScript; `npm ci && npm run build`. The only bundler in the seven repos | `relay-compiler && tsc -b && vite build` | `cms:frontend/package.json` **[R]** |
| `kith/packages/js`, `pvlt/clients/typescript` | TypeScript run by Node directly, no build step, tests with `node --test`, `exports` pointing at `.ts` sources | | `kith:packages/js/package.json`, `pvlt:clients/typescript/package.json` **[R]** |
| `immutable/public` | Plain HTML, CSS and JS with vendored libraries | `scripts/vendor.mjs` | **[R]** |

Extension points that exist **[R]**: `llmrouter`'s `Plugin` trait with a registry, enabled by `[plugins.<id>]`
in config or per request, compiled in and run in a fixed order (`llmrouter:src/plugins/mod.rs:1-14`,
`CLAUDE.md` "Adding a new plugin"); `cms`'s `ExtensionPlugin` trait with content hooks and an
`auth_provider()` (`cms:src/core/extension.rs:21-47`). Neither loads code at run time.

API documentation that exists **[R]**: `cms` generates OpenAPI with `utoipa` 6 and serves
`/api/openapi.json` and `/api/docs`; `kith-hub` keeps an endpoint table in its crate documentation
(`kith:crates/kith-hub/src/lib.rs:9-41`) and `CLAUDE.md` requires updating it when routes change.

Current tool versions **[W]**: `wasm-bindgen` and `wasm-bindgen-cli` 0.2.130 (2026-10-30); `trunk` 0.22.2
(MSRV 1.96.1); `wasm-pack` 0.15.1; `leptos` 0.8.23 (0.9.0-rc1 out); `dioxus` 0.7.10; `yew` 0.23.0;
`sycamore` 0.9.4.

### 8.2 Recommendations

Which Rust UI framework to use is outside this topic. The conventions below hold for any of them.

| Decision | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|
| Build tooling | `cargo build --target wasm32-unknown-unknown` plus the `wasm-bindgen` CLI pinned to the exact version in `Cargo.toml`, driven by one script (`scripts/build-web.sh`, after `mosaic:web/build.sh`) | `trunk` 0.22.2 | The common choice, and worth it if the client grows many assets. By default it fetches tool binaries at build time, which sits badly with a build that pins everything by digest; it needs MSRV 1.96.1 |
| Bundler and npm | None | Vite (`cms`) | A second toolchain and lockfile in a project whose client is Rust |
| Delivery | Assets embedded in the `kin` binary and served by it, with content-hashed URLs and long cache lifetimes; the HTML shell is `no-store` | Separate static host or container | One image, one version, no skew between client and server |
| Security headers | `kith-hub`'s CSP as the base, with `script-src` extended only by what WASM needs (`'wasm-unsafe-eval'`) **[M]**; the mail view gets its own stricter policy so remote content cannot load until the user allows it | Framework defaults | The remote-content requirement is a CSP question first |
| Skinning | Themes are sets of CSS custom properties, starting from `kith-hub`'s nine tokens and names, so the hub's sign-in pages and Kin look alike; the brand name is data, validated like `set_brand` | Theme by rebuilding the client | "Skinnable" should not need a compiler |
| Heavy work | Run the WASM engine in a Worker; keep the page thread for UI (`mosaic` pattern). Single-threaded build first | Threads from the start | Needs nightly, a rebuilt `std` and cross-origin isolation on every deployment |
| Extension | Compiled-in traits with a registry and per-tenant configuration, as `llmrouter` does | Run-time plugin loading | No precedent in these repos, and a large trust question for a mail server. Record it as an open decision |
| API description | Generate OpenAPI for the non-JMAP HTTP surface with `utoipa` 6 (as `cms`), keep an endpoint table in the server crate's documentation (as `kith-hub`) | Hand-written reference | Drifts. `pvlt` planned the same (`PLAN.md:99`) and has not built it |
| Errors on the wire | `{"error": "<stable code>", "message": "<fixed text>"}` for plain HTTP routes; JMAP's own error objects for JMAP | Free-form messages | `pvlt`'s rule: a message never echoes the request |

---

## 9. One-page checklist for the new repository

**Repository**

- [ ] `github.com/CarterCole/kin`, default branch `main`; image `ghcr.io/cartercole/kin`; identifiers `com.cartertech.kin`
- [ ] `LICENSE` (Apache-2.0 unless the owner chooses otherwise), `NOTICE`, `README.md`, `REQUIREMENTS.md`, `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `CLAUDE.md`
- [ ] `.gitignore`, `.dockerignore` (`target`, `.git`, `**/node_modules`), `Cargo.lock` committed
- [ ] No per-file licence headers; `carter@cartercole.com` where an address is needed; `example.com` in examples

**Cargo**

- [ ] Workspace, `resolver = "3"`, `edition = "2024"`, `rust-version` set and checked in CI
- [ ] `[workspace.lints]` copied from `pvlt`; `[lints] workspace = true` in every crate; tests opt out at the top of the file
- [ ] `[workspace.dependencies]`; `default-features = false` and explicit features on large crates
- [ ] `crates/kin-format` (no I/O, clock or async), `kin-core`, `kin-server` (binary `kin`), `kin-web`
- [ ] Every public item documented; module docs cite the spec section they implement
- [ ] `[profile.release] overflow-checks = true`

**Code**

- [ ] Typed errors with stable codes and fixed messages; one HTTP mapping; nothing from a request or a secret in an error or a log line
- [ ] `tracing` to stderr, `info` by default, structured fields
- [ ] Settings from `KIN_*`; secrets from `KIN_*_FILE`; hand-written `Debug` on anything holding a secret
- [ ] `/healthz` touches nothing; `/readyz` gives one boolean per dependency and never writes
- [ ] Store traits in `kin-core` with in-memory fakes; Postgres and bucket implementations in `kin-server`
- [ ] Parsers of external bytes return errors and never panic; untrusted times use `saturating_*`

**Data**

- [ ] `docs/FORMAT.md` written and reviewed before the format crate; magic, version, kind; "never an edit to v1"
- [ ] `spec/vectors/*.json` with `must_fail` cases; Python reference under `spec/reference/`; `--check` in CI
- [ ] Migrations `NNNN_name.sql` with a prose header; tenant id first in every key; named checks; tests assert SQLSTATE and constraint name
- [ ] File identity is the `dm-unixfs-1` CID and passes `drive-mind`'s golden table
- [ ] Bucket keys `v1/<tenant>/<2 hex>/<id>`; no metadata, no meaning in the key

**Tests**

- [ ] `cargo test` green with no services; database tests `#[ignore]`d behind `KIN_TEST_DATABASE_URL`
- [ ] `scripts/test-db.sh`; a database per test; `scripts/smoke.sh` runs the real binary and the real image
- [ ] Test names are sentences; a security change comes with a test that fails without it

**Docker**

- [ ] Two stages, bases pinned by digest: `rust:<version>-slim-trixie` to `distroless/cc-debian13:nonroot`
- [ ] The WASM client is built and embedded in the image
- [ ] `USER nonroot`; state directories owned by 65532; `HEALTHCHECK` through `kin healthcheck`
- [ ] `compose.yaml` pulls the published image, publishes on `127.0.0.1`, generates its own secrets, has healthchecks, needs no S3 service, mounts Postgres 18 at `/var/lib/postgresql`
- [ ] First header line of `compose.yaml` says it is an example and not a production deployment
- [ ] The README quick start is three commands or fewer and was run on a clean machine on amd64 and arm64

**CI and release**

- [ ] `ci.yml`: fmt, clippy `-D warnings`, tests with a Postgres service, vectors check, MSRV, cargo-deny, image build without push
- [ ] Actions pinned by commit with the version in a comment; `permissions` minimal; `--locked` everywhere
- [ ] `deny.toml` from `pvlt`; every ignore has a reason and an exit condition
- [ ] `dependabot.yml`: cargo, github-actions (grouped), docker
- [ ] `release.yml` on `v*`: CI first, tag equals version, amd64 + arm64 image, SBOM, provenance, cosign, tags `X.Y.Z`, `X.Y`, `latest` (not for pre-releases)
- [ ] Package visibility set to public after the first push

**Documents**

- [ ] README: paragraph, status blockquote, `## What works today`, quick start, `## Layout`, `## Build and test`, `## License`
- [ ] `docs/DECISIONS.md` table with status and dates; `docs/roadmap.md` with works / gaps / open questions / milestones
- [ ] `docs/RUNNING.md` with a settings table and a `## What is not done` section
- [ ] Every claim of "works" says how it was checked; every unverified statement says so

---

## 10. Reusable pieces

| What | Path | Use in Kin |
|---|---|---|
| Workspace manifest with lints | `/Users/carter/Code/ai/opensourcepiiserver/Cargo.toml` | Copy; rename; add `[workspace.dependencies]` |
| `unsafe` override pattern | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-mem/Cargo.toml` | Only if a crate needs `unsafe` |
| License policy | `/Users/carter/Code/ai/opensourcepiiserver/deny.toml` | Copy unchanged |
| CI workflow | `/Users/carter/Code/ai/opensourcepiiserver/.github/workflows/ci.yml` | Base; add triggers and `concurrency` from `/Users/carter/Code/kith/.github/workflows/ci.yml`, and the image build from `/Users/carter/Code/opensourceheadlesscms/.github/workflows/ci.yml` (lines 77-91) |
| Release workflow | `/Users/carter/Code/ai/opensourcepiiserver/.github/workflows/release.yml` | Base; split the image job per architecture (5.5 D3) |
| Dependabot | `/Users/carter/Code/ai/opensourcepiiserver/.github/dependabot.yml`, `/Users/carter/Code/opensourceheadlesscms/.github/dependabot.yml` | Merge the two |
| Dockerfile | `/Users/carter/Code/ai/opensourcepiiserver/Dockerfile` | Base; move to trixie and debian13; add the WASM step and healthcheck |
| Compose patterns | `/Users/carter/Code/ai/opensourcepiiserver/compose.yaml` (header, `*_FILE`), `/Users/carter/Code/opensourceheadlesscms/docker-compose.yml` (profiles, loopback bind, healthchecks) | Combine as in 5.5 |
| Demo wrapper | `/Users/carter/Code/opensourceheadlesscms/demo.sh` | `scripts/demo.sh`: start, wait for health, print address and first-run sign-in |
| Environment config | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-server/src/config.rs` (`Env`, `secret`, `database_url`, `s3`, tests at 430-708) | Copy the `Env` type and its tests |
| TLS accept loop and shutdown | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-server/src/tls.rs` | Copy for HTTPS; reuse the acceptor for SMTP |
| Error mapping | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-server/src/error.rs`, `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-core/src/error.rs` | Pattern for `code()` and one HTTP mapping |
| Health and readiness | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-server/src/routes.rs` | Copy the shape of `/readyz` |
| Object store | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-server/src/bucket.rs`, `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-core/src/objects.rs` | Trait, `S3Config`, `Bucket`, key layout |
| In-memory stores | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-core/src/memory.rs` | Pattern for fakes behind the same traits |
| Postgres store | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-server/src/pg/store.rs` (connect 533-541, migrate 555-560, `insert_error` 67-93, `append_ledger` 246-290) | Connection, migration, error mapping, append-only chain |
| Schema examples | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-server/migrations/0001_init.sql`, `0002_ledger.sql` | Style of checks and triggers |
| Test database | `/Users/carter/Code/ai/opensourcepiiserver/scripts/test-db.sh`, `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-server/tests/common/mod.rs` | Copy; rename the variable and prefix |
| End-to-end script | `/Users/carter/Code/ai/opensourcepiiserver/scripts/smoke.sh` | Structure (`check`, traps, ports from variables); replace the MinIO container |
| Format document | `/Users/carter/Code/ai/opensourcepiiserver/docs/FORMAT.md` | Template: status, notation, offset tables, vectors, rejected alternatives |
| Reference and vectors | `/Users/carter/Code/ai/opensourcepiiserver/spec/reference/gen_vectors.py`, `pvlt_ref.py`, `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-format/tests/vectors.rs` | Generator skeleton (`fx`, `--check`, self-test) and the Rust replay harness |
| No-panic byte reader | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-format/src/bytes.rs` | Copy |
| Canonical JSON | `/Users/carter/Code/ai/opensourcepiiserver/crates/pvlt-format/src/log.rs` (36-139), `/Users/carter/Code/kith/crates/kith-core/src/canon.rs` | For signed, human-readable records |
| Decision log, plan, operator guide | `/Users/carter/Code/ai/opensourcepiiserver/docs/DECISIONS.md`, `docs/PLAN.md`, `docs/RUNNING.md`, `/Users/carter/Code/ai/opensourcepiiserver/REQUIREMENTS.md` | Templates |
| Roadmap, changelog, agent notes | `/Users/carter/Code/kith/docs/roadmap.md`, `/Users/carter/Code/kith/CHANGELOG.md`, `/Users/carter/Code/kith/CLAUDE.md` | Templates |
| Spec layout | `/Users/carter/Code/kith/spec/README.md`, `/Users/carter/Code/kith/spec/test-vectors/` | Chapter numbering, conventions, conformance profiles |
| Kith access-token verifier with no `kith-core` dependency | `/Users/carter/Code/opensourcellmrouter/src/auth.rs` (JWKS cache 150-282: 10 min maximum age, 30 s minimum refetch, 60 min maximum stale, 5 s timeout; `verify_access_token` 342-411), vectors at `/Users/carter/Code/opensourcellmrouter/testdata/kith-token-vectors.json` | Starting point for Kin as a Kith resource server |
| Kith's own verifier and engine | `/Users/carter/Code/kith/crates/kith-core/src/token.rs:155` `verify_access_token(token, jwks, issuer, audience, now) -> Result<AccessClaims>`; `/Users/carter/Code/kith/crates/kith-core/src/authz.rs:325` `Engine::authorize(&Principal, action, &Resource, context) -> Result<AuthzDecision>`; `/Users/carter/Code/kith/crates/kith-core/src/vault.rs:105,118` `seal`, `open` | If Kin links `kith-core` (see 6.2 on `unknown-git`) |
| "Sign in with Kith" relying party | `/Users/carter/Code/opensourceheadlesscms/src/http/oidc.rs` (726 lines: code flow with PKCE, signed state cookie, JWKS refetch, `min_aal`, role mapping) | Browser sign-in for Kin's web client |
| Hub pages, CSP and theme tokens | `/Users/carter/Code/kith/crates/kith-hub/src/pages.rs`, `/Users/carter/Code/kith/crates/kith-hub/src/pages/style.css` | Security headers and the theme variable names |
| DNS TXT lookup | `/Users/carter/Code/kith/crates/kith-cli/src/names.rs:183-210` (`hickory-resolver` 0.26); record form in `/Users/carter/Code/kith/spec/05-aliases.md:59-61` (`_kith.{host}` TXT `did=did:kith:…[;hub=https://…]`) | Precedent for the domain ownership check |
| WASM build | `/Users/carter/Code/ai/mosaic/web/build.sh`, `/Users/carter/Code/ai/mosaic/web/Cargo.toml`, `/Users/carter/Code/ai/mosaic/web/www/worker.js`, `/Users/carter/Code/ai/mosaic/web/deploy.sh` (43-58) | Build script, version pin, worker pattern, content-hash stamping |
| CID profile and golden table | `/Users/carter/Code/ai/drive-mind/docs/profile-dm-unixfs-1.md`, `/Users/carter/Code/ai/drive-mind/internal/selftest/golden/files.json`, `/Users/carter/Code/ai/drive-mind/internal/selftest/selftest.go`, `/Users/carter/Code/ai/drive-mind/internal/profile/profile.go` | Conformance target for file CIDs |
| DAG-JSON CIDs | `/Users/carter/Code/kith/crates/kith-core/src/dag.rs` (20-44) | Reference for CID bytes in Rust |
| Sharing design on Kith | `/Users/carter/Code/ai/drive-mind/docs/addendum-c-delegated-access.md` | Input to the sharing design |
| Plugin registry | `/Users/carter/Code/opensourcellmrouter/src/plugins/mod.rs` | Pattern for compiled-in extensions |
| Release archives and Homebrew | `/Users/carter/Code/kith/packaging/archive.sh`, `/Users/carter/Code/kith/packaging/homebrew/formula.sh`, `/Users/carter/Code/kith/.github/workflows/release.yml` | Later, for a standalone CLI |

---

## 11. Open questions and limits

**For the owner**

1. Licence: Apache-2.0 (as `kith`, `pvlt`) or AGPL-3.0-only (as `cms`)?
2. May the default image serve plain HTTP when explicitly told to (5.5 D8), or must that stay behind
   `dev-insecure` as in `pvlt`, with a second image for trials?
3. Where does the Kith hub come from in the quick start: a new `kith` image (D17), or the hub linked into
   Kin?
4. Will `kith-core` be published to crates.io? Without that, linking it means a git dependency and an
   `allow-git` entry.
5. arm64 from the first release (D2)?
6. Docker Hub as a second registry?
7. Is "Postgres and/or S3" meant to include a mode with no bucket at all? The quick start in 5.5 assumes yes.
8. Is run-time extension (plugins not compiled in) a goal?

**Not verified**

- The state of the owner's packages on GHCR and crates.io, and whether the names `kin`, `kin-*` are free
  (section 0).
- The Dockerfile and release changes in 5.5 were not built. Only the Compose syntax was checked.
- No S3-compatible server was run against `object_store` here.
- Whether any Rust UnixFS crate reproduces `dm-unixfs-1`; the golden table decides.
- Items marked **[M]**: glibc ordering between trixie and debian12, volume ownership from image content,
  `'wasm-unsafe-eval'`, DAG-CBOR encoding details, first-publish rule for trusted publishing, passkeys on
  `http://localhost`, exact inputs for push-by-digest.
- `drive-mind` has no remote configured locally and `immutable` has no commits; their conventions are read
  from the working tree only.
