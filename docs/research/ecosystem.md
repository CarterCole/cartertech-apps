# The Rust server-side ecosystem and Docker distribution for Kin

Research date 2026-11-22. Scope: the brief `briefs/ecosystem.md` (mail building blocks, Stalwart, the server stack, quality gates,
Docker and the zero-configuration problem, the local toolchain, a workspace dependency table and a `deny.toml`), extended to
the crates that requirements R15 to R21 now call for (GraphQL, message buses, serverless adapters, CRDTs, IPLD, git-like
history), for which only versions, licences and wasm32 support are recorded here. `api.md`, `realtime.md`, `hosting.md`,
`collab.md` and `versioning.md` own those topics.

This run continues an earlier agent that was cut off before writing anything. Its crates.io, GitHub, registry and
advisory data in `$E/data` are reused; every claim a decision rests on was re-checked or re-run today, and a second probe
workspace, a static-musl build, a licence-policy run and several container tests were added.

`$E` = `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-ecosystem`.

---

## 0. How to read this

| Marker | Meaning |
|---|---|
| **[V]** | Verified against the primary source in this research run: crates.io API JSON, a file in the source repository, a registry API, the RustSec database. The local copy is named in section 12 |
| **[C]** | Computed or executed here: a build, a resolution, a `cargo-deny` run, a container test. Logs are under `$E` |
| **[R]** | Taken from another report in this research set, which verified it there (file and section named) |
| **[M]** | Recalled from memory, not checked today |
| **[A]** | Assumption or proposal of mine |

Versions are "latest stable on crates.io on 2026-11-22" unless stated. Licences are the crates.io `license` field of that
version. MSRV is its `rust-version` field; "-" means none declared.

The owner's decisions that bind this report (`requirements.md`, confirmed 2026-11-22) [R]: **Apache-2.0; AGPL crates
(sieve-rs, Stalwart's crates) are out; Kin writes its own Sieve engine; new accounts are sealed by default (the server
stores ciphertext); the CRDT and sync core is `yrs`; JavaScript editor islands (Tiptap/ProseMirror, PDF.js) are
allowed.**

---

## 1. Decisions at a glance

| # | Decision | Pick | Strongest alternative, and why it loses | Conf. |
|---|---|---|---|---|
| D1 | Server foundation | Own server on permissive crates (§2, §3) | Embed or fork Stalwart 1.1.1: every source file is `AGPL-3.0-only OR LicenseRef-SEL` or SEL-only, multi-tenancy is an Enterprise (SEL) feature, and the owner ruled AGPL out | high |
| D2 | Stalwart's permissive libraries | Use `mail-parser` 1.0.1, `mail-builder` 2.0.1, `mail-auth` 0.15.1, `smtp-proto` 0.2.5; pin `calcard = "=0.3.14"` and own a fork when it needs a change | Write iCalendar/vCard/JSCalendar/JSContact conversion now. `calcard` is archived and frozen at 0.3.14 (development moved into the AGPL monorepo), but 0.3.14 is Apache-2.0 OR MIT and works | high |
| D3 | Toolchain | `rust-toolchain.toml` = 1.100.0 with the `wasm32-unknown-unknown` target; `rust-version = "1.98"` in the workspace, inherited by every member | Stay on the local default 1.96.0: cannot build `mail-parser` 1.0.1 (needs 1.98) or `wasmtime` 51 (1.97) | high |
| D4 | Runtime and HTTP | `tokio` 1.54.1, `axum` 0.8.9, `tower` 0.5.3, `tower-http` 0.7.1, `hyper` 1.12.0, `hyper-util` 0.1.21 | None credible. `kith_hub::router` returns an axum 0.8 `Router` | high |
| D5 | TLS crypto | `rustls` 0.23.46 with `aws-lc-rs` 1.19.0; install the provider explicitly at start | `ring` 0.17.14 (last release 2025-03-11). It still arrives through Kith's `reqwest` 0.12, so both providers are compiled into a binary that embeds the hub | high |
| D6 | ACME | `instant-acme` 0.8.5 + `rcgen` 0.14.10, certificates and orders in Postgres | `rustls-acme` 0.15.4: owns the challenge server and cache, built for one node, no ARI | medium-high |
| D7 | SQL | `sqlx` 0.9.1, Postgres only, run-time checked literal SQL, `sqlx::migrate!` | `tokio-postgres` 0.7.18 + `deadpool-postgres` 0.14.2 (what Stalwart uses): no migrator, more glue, appears in none of the owner's repos | high |
| D8 | Postgres in tests | One server, a database per test cloned from a migrated template (pvlt's `TestDb`) | `testcontainers` 0.28 (Docker inside `cargo test`); `postgresql_embedded` 0.22 (downloads PostgreSQL from GitHub at test time) | high |
| D9 | Object storage | `object_store` 0.14.2 (`aws`, `azure`, built-in memory and local backends) behind Kin's own trait; `s3s` 0.17 as the in-process fake | `opendal` 0.59.5: more services and a larger API than Kin needs. `aws-sdk-s3` 1.161.0: heavier, no memory backend | high |
| D10 | Hashing and addressing | SHA-256 (`sha2` 0.11.1); CIDv1 (`cid` 0.11.3, `multihash-codetable` 0.2.2); DAG-CBOR (`serde_ipld_dagcbor` 0.7.0) | BLAKE3 (`blake3` 1.8.7): WebCrypto has no BLAKE3, and the WASM client must compute the same identifiers | high |
| D11 | Serialization | `serde_json` for the wire, DAG-CBOR for stored records; `bincode` banned | `postcard` 1.2.0 / `rkyv` 0.8.18 for the stored record: no canonical cross-language form | high |
| D12 | Full-text search | Postgres `tsvector` for orgs that opt out of sealing; SQLite FTS5 in the client for sealed data (client.md) | `tantivy` 0.27.0 now: a second index to keep consistent; ParadeDB `pg_search` is AGPL-3.0 | medium |
| D13 | Time | `jiff` 1.0.2 + `jiff-sqlx` 1.0.0 | `time` 0.3.55 (conventions.md's pick): no IANA time-zone database, which a calendar server needs | medium |
| D14 | Configuration | Environment only (`KIN_*`, secrets in `KIN_*_FILE`), parsed by Kin's own code; `clap` 4.6.9 for subcommands | `figment` 0.10.19 (last release 2024-05-17) or `config` 0.15.27: a second source of truth to mount | high |
| D15 | Background work | Own Postgres queue (`FOR UPDATE SKIP LOCKED` leases) | `apalis` 1.2.0 + `apalis-postgres` 1.2.0 (young 1.x line), `pgmq` 0.33.7 (needs an extension or its SQL install) | high |
| D16 | Plugins | `wasmtime` 51.0.0 with the component model; WASI 0.2 now, 0.3 behind a flag | `extism` 1.41.0: core-module plugins, not components | medium |
| D17 | Quality gates | `cargo-deny` 0.22.0 with the policy in §10, `cargo-nextest`, `cargo-llvm-cov`, pvlt's lint block, `cargo-fuzz` on every parser of external bytes, `proptest`, `insta`, `criterion`; cargo's own unused-dependency lint instead of `cargo-machete` | `cargo-audit` in CI: duplicates `cargo deny check advisories` | high |
| D18 | Image build | Multi-stage Dockerfile with `cargo-chef` 0.1.78, one native job per architecture, push by digest, one manifest job | No `cargo-chef` (conventions.md D5): every pull-request build recompiles about 600 crates per architecture | medium |
| D19 | libc and bases | One static musl binary per architecture; `slim` on `distroless/static-debian13:nonroot`, `aio` on `alpine:3.24` + `postgresql18` | glibc on `distroless/cc-debian13` (conventions.md D4): two binaries for two variants and a Debian `aio` about 100 MB larger. Kept as the fallback if a musl problem appears | medium |
| D20 | Zero configuration | The default image (`aio`) starts its own PostgreSQL 18 when `KIN_DATABASE_URL` is unset | `postgresql_embedded` with `bundled`: a 40 MB archive inside the binary, extracted on first start, and a third-party binary supply chain | medium-high |
| D21 | Ports | Listen on 8080, 8443, 2525, 4465, 5587 inside; Compose and Helm map 80, 443, 25, 465, 587 | Low ports inside the container: works under Docker's defaults (verified), fails under Kubernetes defaults and host networking | medium-high |
| D22 | Licence policy | 10 licences allowed globally, MPL-2.0 and BSL-1.0 only for named crates, copyleft crates banned by name | pvlt's 12, with MPL-2.0 global: one more weak-copyleft dependency could arrive unreviewed | medium |

---

## 2. Mail building blocks

### 2.1 Stalwart Labs crates

| Crate | Version (date) | Licence | MSRV | State | Usable as a library by Kin |
|---|---|---|---|---|---|
| `mail-parser` | 1.0.1 (2026-11-02) | Apache-2.0 OR MIT | **1.98** | Active, repo pushed 2026-11-19 | **Yes.** Zero-copy RFC 5322/MIME parser with limits; mail.md D2 [R] |
| `mail-builder` | 2.0.1 (2026-11-02) | Apache-2.0 OR MIT | - | Active, pushed 2026-11-02 | Yes |
| `mail-auth` | 0.15.1 (2026-10-30); `main` is 0.16.0 | Apache-2.0 OR MIT | - | Active, pushed 2026-11-21 | **Yes**, default features `aws-lc-rs`, `dns-hickory`, `rustls-platform-verifier`; `arc` is opt-in. 0.15.1 depends on `aws-lc-sys` 0.46 directly while `aws-lc-rs` 1.19 uses 0.47, so two copies of AWS-LC are compiled until 0.16.0 ships (its `Cargo.toml` on `main` requires `aws-lc-sys` 0.47) [V `$E/data/gh/mailauth_Cargo.toml`] [C] |
| `mail-send` | 0.7.0 (2026-11-01) | Apache-2.0 OR MIT | - | Active | Reference only (mail.md: the outbound engine needs its own DANE, MTA-STS and pooling) [R] |
| `smtp-proto` | 0.2.5 (2026-10-01) | Apache-2.0 OR MIT | - | Repo not archived, last push 2026-10-01; **an AGPL copy now lives in the monorepo** (below) | Yes for grammar; treat 0.2.5 as possibly the last permissive release |
| `jmap-client` | 0.4.3 (2026-09-28) | Apache-2.0 OR MIT | - | Active | Yes, as a second client in integration tests (jmap.md D12) [R] |
| `calcard` | 0.3.14 (2026-09-15) | Apache-2.0 OR MIT | - | **Archived** (last push 2026-10-26). README: development "has moved to the Stalwart repository … `calcard` 0.3.14 is the last version published from here" [V `$E/data/gh/calcard_README.md`] | Yes, pinned exactly. It depends on `mail-parser` **0.11** and `mail-builder` **1.0**, `chrono` and `chrono-tz`, so it duplicates both mail crates in Kin's graph [V crates.io dependencies] [C] |
| `jmap-tools` | 0.1.8 (2026-08-20) | Apache-2.0 OR MIT | - | **Archived**, same notice ("0.1.8 is the last version published from here") [V] | Only if its JSON Pointer patching fits; jmap.md D13 [R] |
| `sieve-rs` | 0.7.3 (2026-08-18) | **AGPL-3.0-only** | - | **Archived**, same notice [V] | **No** (owner decision). Banned in `deny.toml` |
| `dns-update` | 0.6.2 (2026-11-13) | Apache-2.0 OR MIT | - | Active | Candidate for automatic DNS provisioning (RFC 2136 and provider APIs); dns.md decides |
| `hashify` | 0.3.2 (2026-11-01) | Apache-2.0 OR MIT | 1.88 | Active | Transitive (perfect-hash macros used by `mail-auth`, `calcard`) |
| `stalwart` | 0.16.0 (2026-08-27) | AGPL-3.0-only | - | The server binary's crate name on crates.io | No |

The Stalwart server's internal crates are not usable as libraries [V]:

- In the v1.1.1 source (`$E/data/src_stalwart/stalwart-1.1.1`), the in-tree crates `calcard`, `sieve-rs`, `smtp-proto`,
  `jmap-tools`, `smtp-report`, `s3` and `crypto` declare `license = "AGPL-3.0-only OR LicenseRef-SEL"` and
  `publish = false`. The rest (`jmap-proto`, `store`, `directory`, `common`, `jmap`, `imap`, `smtp`, `dav`, `groupware`,
  `spam-filter`, `registry`, `services`, …) carry no `license` key and every source file has an SPDX header of
  `AGPL-3.0-only OR LicenseRef-SEL` or `LicenseRef-SEL` alone [C: grep of SPDX headers per crate].
- crates.io has no `jmap-proto`, `jmap_proto`, `stalwart-jmap`, `stalwart-mail`, `dav-proto` or `groupware` (HTTP 404).
  The names `store` (0.1.0-alpha.3, 2019, MIT/Apache-2.0) and `directory` (0.0.0, 2018, CC0-1.0) belong to unrelated crates
  [V crates.io].
- The pattern matters more than any one crate: in October 2026 Stalwart Labs moved `calcard`, `sieve` and `jmap-tools`
  into the AGPL/SEL monorepo and archived their repositories, keeps an AGPL `smtp-proto` beside the permissive one, and
  moved DMARC/TLS report parsing out of `mail-auth` (the `report` feature is gone since 0.14, mail.md §8.1 [R]) into the
  AGPL `smtp-report`. `mail-parser`, `mail-builder`, `mail-auth` and `mail-send` are still separate and active today
  [V `$E/data/gh/stalwartlabs_repos.json`]. **Kin should assume any of them could freeze the same way, pin exact versions,
  and be ready to fork the last permissive release.** Never copy code from the monorepo: its copies are AGPL even where
  the archived originals were not.

### 2.2 Alternatives

| Crate | Version (date) | Licence | Health | Verdict |
|---|---|---|---|---|
| `lettre` | 0.11.24 (2026-11-17) | MIT | Active | SMTP **client** only. Default features include `native-tls` [V], so use it (if at all, for the relay mode of mail.md §9.1) with rustls features and `default-features = false` |
| `mailparse` | 0.19.0 (2026-11-21) | 0BSD | Active | Simpler, allocating parser; no reason to prefer it over `mail-parser` |
| `samotop` | 0.13.2 (2022-01-30) | MIT OR Apache-2.0 | Dead | No |
| `mailin` / `mailin-embedded` | 0.6.5 / 0.8.3 (2024-08-31) | MIT OR Apache-2.0 | Stale | No; reading only |
| vSMTP (`vsmtp`, `vsmtp-common`) | 2.2.1 (2023-03-31) | **GPL-3.0-only** | Dead | No; banned |
| `melib` (meli) | 0.9.0 (2026-11-01) | **EUPL-1.2 OR GPL-3.0-or-later** | Active | No; banned |
| `email-lib` (himalaya's `pimalaya` core) | 0.27.0 (2026-02-19) | MIT | Slow | Client-side library; nothing a server needs |
| `async-imap` | 0.12.0 (2026-09-30) | MIT OR Apache-2.0 | Active | IMAP **client** (migration import) |
| `imap-codec` / `imap-types` | 1.0.0 (2023-08-22), 2.0.0-alpha.10 (2026-11-02) | MIT OR Apache-2.0 | Active on the alpha line | **The** candidate for the IMAP gateway (server-side codec); start on 2.0 alphas when that milestone comes; `imap-next` 0.3.4 adds the state machine |
| `imap-proto` | 0.17.0 (2026-09-28) | MIT OR Apache-2.0 | Active | Client-side response parser |
| `eml-codec` | 0.4.2 (2026-11-15) | **GPL-3.0-or-later** | Active | No; banned |
| `viaspf`, `viadkim` | 0.6.0 (2023), 0.2.0 (2024) | **GPL-3.0-or-later** | Slow | No; banned |
| `cfdkim` | 0.3.0 (2023-09-21) | MIT | Dead | No |
| KumoMTA (`rfc5321`, `mailparsing`, `kumo-dkim`) | workspace-internal | Apache-2.0 (repository) [V `$E/data/gh/kumomta_LICENSE`] | Active (2026.09.29 release) | Not published on crates.io (404) [V]. Readable, Apache-2.0 prior art for an SMTP state machine and parser |
| crate-jmap family (`jmap-types`, `jmap-server`, `jmap-mail-server`, …) | 0.6.2 (2026-11-22) | MIT OR Apache-2.0 | One maintainer, first release 2026-05-02, MSRV 1.91 [R jmap.md §7] | The only other JMAP server kit; jmap.md D13 says spike it before committing [R] |
| `jmap` | 0.0.5 (2016-02-22) | MIT | Dead | No |

### 2.3 Verdict

Build on `mail-parser`, `mail-builder`, `mail-auth`, `smtp-proto`, `hickory-resolver` and `rustls`; write the SMTP server
state machine, the queue, the Sieve subset and the DNS checker (mail.md §8.2 lists them) [R]; add `imap-codec` when the
IMAP gateway is built. This agrees with mail.md D2/D3 and jmap.md D13, with one new caveat for jmap.md: `calcard` and
`jmap-tools` are now frozen, so "reuse" means "pin and be ready to own a fork".

---

## 3. Should Kin build on Stalwart?

### 3.1 Architecture of v1.1.1 (2026-11-16)

[V `$E/data/src_stalwart/stalwart-1.1.1`, `README.md`, `crates/main/Cargo.toml`, `crates/store/Cargo.toml`]

| Layer | Crates | Notes |
|---|---|---|
| Protocols | `smtp`, `smtp-proto`, `smtp-report`, `imap`, `imap-proto`, `pop3`, `managesieve`, `jmap`, `jmap-proto`, `dav`, `dav-proto`, `http`, `http-proto`, `scim`, `scim-proto` | 36 workspace members in all |
| Domain | `email`, `groupware`, `spam-filter`, `nlp`, `text-extract`, `calcard`, `sieve`, `crypto` | Groupware covers calendars, contacts, files |
| Platform | `common`, `store`, `directory`, `registry`, `services`, `coordinator`, `telemetry`, `trc`, `types`, `utils`, `s3` | `registry` alone has 1,447 SEL-only source files |
| Store abstraction | `store` features: data stores `rocks` (RocksDB), `foundation` (FoundationDB), `postgres` (`tokio-postgres` + `deadpool`), `mysql`, `sqlite`; blob stores `s3` (own crate), `azure`, filesystem; in-memory `redis`, `keep` (Stalwart's own key-value and event server); search: built-in, Meilisearch, Elasticsearch/OpenSearch, PostgreSQL, MySQL | Key-value shaped; values archived with `rkyv` 0.8.18 (`little_endian`, `unaligned`) |
| Cluster coordination | `coordinator` features `redis`, `keep`, `nats`, `zenoh`, `kafka` | Peer-to-peer or broker. Prior art for R18 |
| Default build | `default = ["rocks", "enterprise", "keep"]` | The Enterprise code is compiled by default; the SEL forbids using it without a licence key (SEL §3.1) |

Feature coverage claimed by the README: JMAP for Mail, Sieve (RFC 9661), Object Metadata (draft -04), Contacts (RFC 9610),
Calendars (draft -32), FileNode (draft -17), Sharing (RFC 9670); IMAP4rev2 and rev1, POP3; CalDAV with scheduling,
CardDAV, WebDAV with ACL; OAuth with device flow, OIDC, LDAP, SCIM 2; clustering with Kafka, Redpanda, NATS or Redis;
"encryption at rest of each user's mailbox with their own OpenPGP key or S/MIME certificate"; an AI spam classifier [V].

### 3.2 Licence terms

- Source files: `AGPL-3.0-only OR LicenseRef-SEL`, or `LicenseRef-SEL` alone for Enterprise code (`scim`, `scim-proto`,
  most of `registry`, and between a third and four fifths of the files in `common`, `jmap`, `store`, `services`, `trc`) [C].
- README: "About 85% of Stalwart's features are free and open source under the AGPL-3.0. The rest make up the
  Enterprise edition … such as multi-tenancy, SCIM provisioning, sharded storage and live telemetry" [V].
- Stalwart Enterprise License 2.0 (last update 2026-03-29) [V `LICENSES/LicenseRef-SEL.txt`]: use only with a paid
  subscription and a licence key bound to a domain (§1.5, §2.2, §3.1); modifications allowed "solely for Licensee's
  internal business use" (§4.1); "not open source" (§4.4); no "derivative works for public distribution"; copying
  "for development and testing purposes" without a subscription is allowed (§4.5).

### 3.3 What embedding or forking would mean for an Apache-2.0 project

| Option | Consequence |
|---|---|
| Link any Stalwart crate | The combined work must be distributed under AGPL-3.0 terms, including the network clause (§13): users of a hosted Kin get the right to its source. Contradicts the owner's licence decision |
| Fork the AGPL half | Kin becomes an AGPL project and loses multi-tenancy, which is SEL-only. Multi-tenancy is a core Kin requirement (R2) |
| Use the Enterprise edition | Not redistributable (§2.3, §4.4); every operator would need a subscription |
| Run Stalwart as a separate process | No licence effect on Kin. Useful as a **differential test oracle** for JMAP and FileNode (jmap.md D12) [R] |

### 3.4 The honest case

**For Stalwart:** years of protocol work that Kin would repeat: SMTP inbound and outbound with DANE, MTA-STS, DKIM2,
ARC; IMAP, POP3, ManageSieve; CalDAV/CardDAV/WebDAV; a mature spam filter; a JMAP server that client authors already test
against (Bulwark, Boogie; jmap.md §8) [R]; weekly releases from a full-time team.

**Against, beyond the licence:** its store is a key-value abstraction tuned for RocksDB and FoundationDB, while Kin's
storage model is Postgres rows plus content-addressed objects (conventions.md §4, R8); its authorization is its own
directory and ACLs, while Kin delegates the permission tree to Kith (R9); new accounts in Kin are sealed by default (R14),
which reshapes search, thumbnails and scanning (§6); and Kin adds a GraphQL surface, CRDT documents and a Rust/WASM
client that Stalwart does not have.

**Cost of the own-server path:** the list in mail.md §8.2 (SMTP server and DATA reader, outbound engine, TLS policy,
reports, DSNs, Sieve subset, DNS checker) [R], plus JMAP core and mail methods (jmap.md §4-5) [R]. The permissive
libraries remove MIME parsing, message building, SPF/DKIM/DMARC/ARC and DNSSEC from that list.

**Verdict: write Kin's server on the permissive libraries; run Stalwart only beside it, in CI, as an oracle.** Confidence
high.

---

## 4. The server stack

Two probe workspaces back this section. `$E/probe` (the earlier agent's) and `$E/probe2` (this run's), whose `server`
member is exactly the dependency table of §10, plus `addons` (the R15-R21 adapters), `web` (a subset of client.md's
stack) and `kithdeps` (the dependency requirements of `kith-core` 0.3.0 and `kith-hub` 0.3.0, mirrored from the
checkout by the earlier agent). `probe2` resolves (1,170 packages in the lock) and type-checks with rustc 1.100.0 in
35 s [C `$E/data/probe2_check.log`]. On `x86_64-unknown-linux-musl` the server set is **594 crates**, the Kith mirror
279, both together **659** [C `cargo tree -e normal,build`].

### 4.1 Async runtime and HTTP server

| Crate | Version (date) | Licence | MSRV | Pick |
|---|---|---|---|---|
| `tokio` | 1.54.1 (2026-10-21) | MIT | 1.85 | **Yes**, explicit feature list, runtime built in `main` (conventions.md §1.4) [R] |
| `axum` | 0.8.9 (2026-04-14) | MIT | 1.80 | **Yes**, `default-features = false` + `http1, http2, json, query, form, tokio, ws, macros, matched-path, original-uri` |
| `tower` | 0.5.3 (2026-01-12) | MIT | 1.64 | Yes |
| `tower-http` | 0.7.1 (2026-08-31) | MIT | 1.65 | Yes (`trace, cors, compression-*, limit, request-id, timeout, set-header, sensitive-headers, catch-panic, fs`). `reqwest` 0.13.5 still depends on 0.6.11, so both are in the graph [C] |
| `hyper` / `hyper-util` / `http` / `http-body-util` | 1.12.0 / 0.1.21 / 1.5.0 / 0.1.5 | MIT, MIT OR Apache-2.0 | 1.63 / 1.85 / 1.57 / 1.61 | Yes, for the own accept loop (TLS for SMTP STARTTLS and HTTPS share one `rustls` configuration) |
| `axum-server` | 0.9.2 (2026-11-11) | MIT | 1.82 | No: pvlt's own accept loop is the house pattern [R conventions.md §1.4] |

Kith's hub exposes `kith_hub::router(Arc<Hub>) -> axum::Router` (kith.md §1.3) [R], so `axum` 0.8 is fixed for the
crate that embeds the hub.

### 4.2 TLS and the crypto provider

| Crate | Version (date) | Licence | MSRV | Notes |
|---|---|---|---|---|
| `rustls` | 0.23.46 (2026-10-14); 0.24.0-dev.3 (2026-11-12) | Apache-2.0 OR ISC OR MIT | 1.71 | From 0.24 the providers ship as separate crates `rustls-aws-lc-rs` and `rustls-ring` instead of cargo features [V `$E/data/gh/rustls_README.md`]: plan one migration |
| `tokio-rustls` | 0.26.6 | MIT OR Apache-2.0 | 1.71 | |
| `aws-lc-rs` / `aws-lc-sys` | 1.19.0 / 0.47.0 (2026-10-28) | ISC AND (Apache-2.0 OR ISC) [+ MIT, BSD-3-Clause, … for `-sys`] | 1.71 | The rustls team "recommends using the rustls-aws-lc-rs crate for its complete feature set and performance" [V README]. Needs a C toolchain; builds and links statically on `aarch64-unknown-linux-musl` [C §8.3] |
| `ring` | 0.17.14 (2025-03-11) | Apache-2.0 AND ISC | 1.66 | Last release 20 months ago |
| `rustls-platform-verifier` | 0.7.1 | MIT OR Apache-2.0 | 1.85 | System roots (distroless and Alpine ship `/etc/ssl/certs`) |
| `webpki-roots` | 1.0.12 | CDLA-Permissive-2.0 | 1.71 | Arrives through `fe2o3-amqp`; allowed by the policy |

**Pick: `aws-lc-rs`.** `reqwest` 0.13 made rustls the default and "crypto provider defaults to aws-lc instead of
_ring_" [V `$E/data/gh/reqwest_CHANGELOG.md` v0.13.0]; `mail-auth`, `hickory-resolver` (`dnssec-aws-lc-rs`) and `sqlx`
(`tls-rustls-aws-lc-rs`) all have aws-lc features. **Caveat:** Kith's hub uses `reqwest` 0.12 with `rustls-tls`, which
selects ring (kith.md §5 build notes) [R], and the AWS and Azure adapters also turn on rustls's `ring` feature [C]. With
both provider features unified into one `rustls`, the process default is ambiguous and must be installed explicitly
(`rustls::crypto::aws_lc_rs::default_provider().install_default()`) before any TLS object is built [M]. Do it first thing
in `main` in every case.

### 4.3 ACME

| Crate | Version (date) | Licence | What it is |
|---|---|---|---|
| `instant-acme` | 0.8.5 (2026-02-24) | Apache-2.0 | RFC 8555 client with ACME Renewal Information (RFC 9773), profiles (draft-ietf-acme-profiles), external account binding, key rollover [V `$E/data/gh/instantacme_README.md`] |
| `rustls-acme` | 0.15.4 (2026-08-11) | Apache-2.0 OR MIT | Certificate management *and* serving: TLS-ALPN-01 by default, HTTP-01 optional [V `rustlsacme_lib.rs:20-24`] |
| `tokio-rustls-acme` | 0.10.0 (2026-11-19) | Apache-2.0 OR MIT | TLS-ALPN-01 only [V README] |
| `rcgen` | 0.14.10 | MIT OR Apache-2.0 | CSR and key generation (`aws_lc_rs` feature) |

**Pick `instant-acme` + `rcgen`.** Kin issues certificates for many customer names (MTA-STS policy hosts, autoconfig,
optionally web hosts; mail.md §6) [R], must share orders, accounts and certificates between instances (rows in
Postgres), needs per-name challenge choice (HTTP-01 when the name points at Kin, DNS-01 through `dns-update` for
wildcards) and should renew on the CA's ARI window. `rustls-acme` loses: it owns the challenge listener and its own cache
directory, which is a one-node design.

### 4.4 DNS

`hickory-resolver` 0.26.3 (2026-09-10, MIT OR Apache-2.0, MSRV 1.88) with `tokio, system-config, dnssec-aws-lc-rs,
tls-aws-lc-rs, rustls-platform-verifier` [C resolves]. Kith uses 0.26 in `kith-cli` only, so there is no constraint
(kith.md §1.3) [R]. `hickory-proto`/`hickory-server` 0.26.3 exist if Kin ever answers DNS itself (not planned).
`dns-update` 0.6.2 for writing records into customers' DNS providers is dns.md's call.

### 4.5 HTTP client

`reqwest` 0.13.5 (2026-09-08, MIT OR Apache-2.0, MSRV 1.85), `default-features = false, features = ["rustls", "http2",
"json", "stream"]`. With the embedded hub the binary also carries `reqwest` 0.12.28 and its `tower-http` 0.6, `hyper-rustls`
and `ring` [C]. Kith's `Hub.http` is private, so the duplication is invisible to Kin's code (kith.md §1.3) [R]; it costs
build time only, and disappears when Kith moves to 0.13.

### 4.6 Postgres access and migrations

| Option | Version (date) | Licence | MSRV | Assessment |
|---|---|---|---|---|
| **`sqlx`** | 0.9.1 (2026-11-18); repository now `transact-rs/sqlx` [V changelog links] | MIT OR Apache-2.0 | **1.94.0** | Pool, TLS (`tls-rustls-aws-lc-rs`), `PgListener` for LISTEN/NOTIFY [M], embedded migrations with a lock, `FromRow`. pvlt uses it with run-time checked `query()` and no `.sqlx` cache [R conventions.md §2.1] |
| `tokio-postgres` + `deadpool-postgres` | 0.7.18 / 0.14.2 | MIT OR Apache-2.0 | 1.85 | Lower level; Stalwart's driver. No migrator; pipelining and binary `COPY` are its strengths |
| `diesel` + `diesel-async` | 2.4.0 / 0.10.0 (2026-11-13) | MIT OR Apache-2.0 | 1.88 | A DSL and schema file; JMAP's dynamic filters and sorts fight it |
| `sea-orm` / `sea-query` | 2.0.4 / 1.0.2 | MIT OR Apache-2.0 | 1.94 / 1.88 | ORM; not needed |
| `cornucopia` / `clorinde` | 1.0.1 / 2.0.0 | MIT/Apache-2.0 | 1.88 / - | SQL-file code generation over `tokio-postgres`; interesting, but a build step with a live database |
| Migrations: `refinery` | 0.10.0 (2026-10-02) | MIT | 1.92 | Second tool for what `sqlx::migrate!` already does |

**Pick `sqlx` 0.9.1, Postgres only, `query()` with binds, `sqlx::migrate!` at start** (conventions.md §2.5) [R].
Compile-time checked `query!` needs either a live `DATABASE_URL` at build time or a committed `.sqlx/` directory produced
by `cargo sqlx prepare` (sqlx-cli 0.9.1, MSRV 1.94.0) and `SQLX_OFFLINE=true` in the Docker build [M]; adopt it later
per module if wanted, never for JMAP's generated queries. `sqlite` is deliberately not a feature (§8.12 (d)).

### 4.7 Testing against Postgres

| Approach | Version | Verdict |
|---|---|---|
| **One server, a database per test cloned from a migrated template** (`CREATE DATABASE t_… TEMPLATE kin_template`) | pvlt's `TestDb` and `scripts/test-db.sh`; CI `services: postgres:18` [R conventions.md §2.4] | **Pick.** Isolation per test, migrations run once per run, `cargo test` stays green without a server (`#[ignore]` + `--include-ignored`) |
| `testcontainers` + `testcontainers-modules` | 0.28.0 (2026-08-06) / 0.15.0, MIT OR Apache-2.0 / MIT, MSRV 1.88 | Loses: Docker inside the test binary, a container per suite |
| `postgresql_embedded` | 0.22.0 (2026-10-21), (Apache-2.0 OR MIT) AND PostgreSQL, MSRV 1.94.0 | Fallback for contributors without Docker. It downloads theseus-rs PostgreSQL archives at run time (or at build time with `bundled`) and caches them in `$HOME/.theseus/postgresql` [V `$E/data/gh/pgembedded_crate_README.md`]: network in the test path |
| `pgtemp` 0.7.1, `pg-embed` 1.0.0 | MIT; MIT/Apache-2.0 | Same idea as `TestDb`, less control |
| PGlite / Oliphaunt (`pglite-oxide` 0.5.1, `oliphaunt` 0.3.2) | MIT AND Apache-2.0 AND PostgreSQL; MIT | No: an embedded handle is **one session** ("Embedded query handles use one PostgreSQL session") [V `$E/data/gh/oliphaunt_embedded.mdx`]; Kin's pool, queue workers and LISTEN need several |
| Schema per test | - | Loses: `search_path` leaks and migrations that name `public` |

`s3s` 0.17.0 with `s3s-fs` (Apache-2.0, **MSRV 1.96.0**) gives an in-process S3 endpoint for the object-store tests,
next to `object_store`'s `InMemory` and `LocalFileSystem` (conventions.md §2.4) [R].

### 4.8 Object storage

| Crate | Version (date) | Licence | MSRV | Notes |
|---|---|---|---|---|
| **`object_store`** | 0.14.2 (2026-09-15) | MIT/Apache-2.0 | 1.85 | `PutMode::Create` and `PutMode::Update(UpdateVersion { e_tag, version })` for conditional writes; S3 conditional puts default to `S3ConditionalPut::ETagMatch` [V `$E/data/gh/objstore_aws_precondition.rs:117-131`, `objstore_lib.rs:485-520`]; multipart upload; `get_range`/`get_opts` range reads; presigned URLs through the `Signer` trait (pvlt uses it) [R]; `InMemory` and `LocalFileSystem` built in; `azure` feature for Azure Blob (R12) |
| `opendal` | 0.59.5 (2026-10-18) | Apache-2.0 | 1.91 | Many services behind one operator API with a capability matrix [V `$E/data/gh/opendal_capability.rs`]; a larger API than Kin needs |
| `aws-sdk-s3` | 1.161.0 (2026-11-18) | Apache-2.0 | 1.94.1 | Complete S3, heavy, no memory backend |
| `rust-s3` | 0.38.0 | MIT | - | Smaller community |
| `s3s` / `s3s-fs` | 0.17.0 (2026-09-24) | Apache-2.0 | 1.96.0 | Fake S3 for tests (§4.7) |

**Pick `object_store` behind Kin's own `ObjectStore` trait** (conventions.md §2.5) [R]. For a self-hosted bucket in
Compose: RustFS 1.0.6, SeaweedFS 4.54 or Versity Gateway 1.11.0 (all Apache-2.0); the `minio/minio` image is gone
(conventions.md §5.3 #1) [R]; Garage is AGPL-3.0 (a separate process, so no effect on Kin's licence).

### 4.9 Hashing and content addressing

| Crate | Version (date) | Licence | MSRV | Role |
|---|---|---|---|---|
| `sha2` | 0.11.1 (2026-10-12) | MIT OR Apache-2.0 | 1.88 | **SHA-256 everywhere** (conventions.md §3.4: WebCrypto parity) [R] |
| `cid` | 0.11.3 (2026-04-27) | MIT | 1.81 | CIDv1 |
| `multihash` / `multihash-codetable` | 0.19.5 / 0.2.2 (2026-04-27) | MIT | 1.81 | Codetable's `sha2` feature uses `sha2` 0.11.1, so no duplicate [C] |
| `multibase` | 0.9.3 (2026-06-29) | MIT | - | base32 lower, prefix `b` |
| `ipld-core` | 0.4.3 (2026-02-16) | MIT OR Apache-2.0 | - | The `Ipld` data model; replaces `libipld` 0.16.0 (2023-01-23, unmaintained in practice) |
| `serde_ipld_dagcbor` | 0.7.0 (2026-08-03) | MIT/Apache-2.0 | 1.81 | Deterministic DAG-CBOR, built on `cbor4ii` 1.2 (MIT) [V dependencies] |
| `serde_ipld_dagjson` | 0.2.2 (2026-04-08) | MIT OR Apache-2.0 | - | DAG-JSON, Kith's policy-bundle codec (conventions.md §4.1) [R] |
| `ipld-dagpb` | 0.2.2 (2025-09-17) | MIT OR Apache-2.0 | - | dag-pb for UnixFS files |
| `rust-unixfs` | 0.6.0 (2026-06-18) | MIT OR Apache-2.0 | - | 3,918 recent downloads; conventions.md recommends a small own chunker checked against drive-mind's golden table [R] |
| `iroh-car` | 0.5.1 (2024-10-25) | Apache-2.0/MIT | 1.70 | CAR files for export; slow-moving |
| `blake3` | 1.8.7 (2026-08-20) | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception | - | Not used (no WebCrypto) |

Checked here: `cid` + `multihash-codetable` produce `bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku` for
CIDv1(raw, SHA-256 of the empty string), the value in drive-mind's golden table [C `$E/wasmcheck`], and `cid`,
`multihash-codetable` (with `sha2`), `multibase`, `ipld-core`, `serde_ipld_dagcbor` and `serde_ipld_dagjson` build for
`wasm32-unknown-unknown` (§5) [C]; `ipld-dagpb`, `rust-unixfs`, `iroh-car` and `blake3` were not tried.

### 4.10 Compression

`zstd` 0.14.4 (2026-11-12, BSD-3-Clause, MSRV 1.64; links libzstd through `zstd-sys`) for stored blobs and `tower-http`'s
`compression-zstd`; `brotli` 9.1.3 (BSD-3-Clause AND MIT) and `flate2` 1.1.11 for HTTP. Static linking on musl verified
(§8.3) [C]. `lz4_flex` 0.14.2 (MIT, pure Rust) only if a fast in-memory codec is needed. Do not compress before
encrypting a sealed object whose size an attacker can probe [A].

### 4.11 Serialization

| Crate | Version (date) | Licence | Verdict |
|---|---|---|---|
| `serde` / `serde_json` | 1.0.229 / 1.0.154 (2026-10-11) | MIT OR Apache-2.0 | **Yes.** Kith turns on `float_roundtrip` through feature unification (kith.md §1.3) [R]; add `raw_value` for JMAP pass-through |
| `serde_ipld_dagcbor` (over `cbor4ii` 1.2.5, MIT) | 0.7.0 | MIT/Apache-2.0 | **Yes** for the stored record (conventions.md §3.4) [R] |
| `ciborium` | 0.2.2 (**2024-01-24**) | Apache-2.0 | Stale; no canonical mode |
| `minicbor` / `minicbor-serde` | 2.3.1 (2026-10-18) | **BlueOak-1.0.0** | Good crate, licence outside the allowlist; not needed |
| `rmp-serde` | 1.3.1 (2025-12-23) | MIT | MessagePack; no use |
| `postcard` | 1.2.0 (2026-11-21) | MIT OR Apache-2.0 | For local caches at most |
| `rkyv` | 0.8.18 (2026-08-05) | MIT | Zero-copy; Stalwart archives its values with it. Possible for a rebuildable local index, never for the canonical record |
| `prost` / `prost-build` | 0.14.6 | Apache-2.0 | Only if gRPC appears (`tonic` 0.14.9, MIT) |
| `bincode` | **3.0.0 (2025-12-16) is a tombstone**: the release contains only a README and a `lib.rs` with a compiler error; "development on bincode has ceased" [V `$E/data/web/bincode_readme.html`]; RUSTSEC-2025-0141 "unmaintained" [V advisory DB] | MIT | **Banned.** The tombstone names `wincode` 0.6.3 (Apache-2.0) as the compatible successor |
| `simd-json`, `sonic-rs` | 0.19.0 / 0.5.12 | Apache-2.0 OR MIT / Apache-2.0 | Only if profiling shows JSON parsing hot |

### 4.12 Full-text search

| Option | Version | Licence | Assessment |
|---|---|---|---|
| **Postgres FTS** (`tsvector`, GIN, `websearch_to_tsquery`, per-language configurations) | PostgreSQL 18 | PostgreSQL | **Pick** for organizations that switch sealing off (requirements.md). Transactional with the rows, one backup, no extra service |
| `tantivy` | 0.27.0 (2026-10-17) | MIT | MSRV 1.88. Better ranking and speed; a per-tenant index stored in the bucket is the later upgrade, not v1 |
| ParadeDB `pg_search` | v0.27.0 (GitHub) | **AGPL-3.0** community edition, commercial enterprise edition [V `$E/data/gh/paradedb_LICENSE`, README §License] | Out: not on crates.io (404), and bundling it in the `aio` image would ship an AGPL component |
| Meilisearch (`meilisearch-sdk` 0.33.0, MIT client) | - | MIT (server) | A separate service; against R12's "cheap and easy" default |
| Client side, sealed data | SQLite FTS5 in the engine worker (client.md D4) [R] | | The only search sealed accounts get |

### 4.13 Cedar, and what Kith v0.3.0 fixes

From kith.md §1.3, which read the v0.3.0 tag [R]:

| Crate | Kith requires | Locked in Kith | Latest | Rule for Kin |
|---|---|---|---|---|
| `cedar-policy` | `"4.13"` | 4.13.0 | 4.15.0 (2026-11-16, MSRV 1.89) | **`cedar-policy = "=4.13.0"`**, exactly one 4.x in the graph; move in step with Kith, or run Kith's `spec/test-vectors/authz.json` in Kin's CI on whatever resolves. `tpe` (partial evaluation) is behind the `experimental` umbrella in both versions |
| `axum` | `"0.8"` | 0.8.9 | 0.8.9 | 0.8 in the crate that embeds the hub |
| `tokio` | `"1"`, `full` | 1.54.1 | 1.54.1 | Feature unification turns `full` on in a binary with the hub |
| `reqwest` | `"0.12"`, `rustls-tls` | 0.12.28 | 0.13.5 | Kin uses 0.13; both compile (§4.5) |
| `hickory-resolver` | `"0.26"`, CLI only | 0.26.3 | 0.26.3 | Free choice |
| `rusqlite` | `"0.40"`, `bundled` | 0.40.2 (`libsqlite3-sys` 0.38.2) | 0.43.0 | **One `links = "sqlite3"` per workspace** (§4.30) |
| `thiserror` | `"2"` | 2.0.x | 2.0.21 | Same major |

### 4.14 JWT and JOSE

Kith access tokens are verified with `kith-core`'s `verify_access_token` (kith.md §2) [R]; Kin needs no JWT crate for
sign-in. For the remaining JOSE uses (VAPID for Web Push, JMAP push): `jsonwebtoken` 12.0.0 (2026-11-13, MIT, MSRV
1.88) with its `aws_lc_rs` backend chosen explicitly (features `aws_lc_rs` and `rust_crypto` [V]; that one of them is
required is [M]), or
`web-push-native` 0.5.0 (MIT OR Apache-2.0) which carries its own VAPID. `josekit` 0.10.4 depends on `openssl ^0.10.68`
[V dependencies] and is excluded by the one-TLS-stack ban. `jwt-simple` 0.15.1 (ISC) is an alternative.

### 4.15 Configuration and command line

Environment only: `KIN_*` variables, secrets as `KIN_*_FILE`, read by a small `Env` type copied from pvlt; tenant and
domain settings are rows (conventions.md §1.4) [R]. `figment` 0.10.19 (last release **2024-05-17**), `config` 0.15.27
(2026-09-30) and `confique` 0.4.1 are not needed. `clap` 4.6.9 (2026-11-20, MIT OR Apache-2.0, MSRV 1.85) with `derive`
and `env` for subcommands: `kin serve`, `kin healthcheck`, `kin migrate`, `kin domain check …`.

### 4.16 Observability

| Crate | Version | Licence | Use |
|---|---|---|---|
| `tracing` / `tracing-subscriber` | 0.1.44 / 0.3.23 | MIT | Always: `env-filter`, `json`, stderr |
| `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp` | 0.33.1 (2026-10-09) | Apache-2.0 | Behind a cargo feature `otel`, off by default (llmrouter's pattern, conventions.md §1.4) [R]. `opentelemetry-otlp` with `http-proto` + `reqwest-client` reuses `reqwest` 0.13 [C] |
| `tracing-opentelemetry` | 0.34.0 | MIT | Bridge |
| `metrics` / `metrics-exporter-prometheus` | 0.24.6 / 0.18.3 | MIT / MIT AND Apache-2.0 | `/metrics` for Prometheus; `prometheus` 0.14.0 (2025-03-27) loses on activity |

### 4.17 Rate limiting

`governor` 0.10.4 (2025-12-16, MIT): keyed GCRA, used from Kin's own tower layer and the SMTP session code. Counters
are per process; limits that must hold across instances (sign-in, sending quotas) live in Postgres. `tower_governor`
0.8.0 (2025-08-14) is a thin HTTP-only wrapper and adds little.

### 4.18 Background jobs

**Own queue in Postgres**: rows with a lease (`UPDATE … WHERE id = (SELECT … FOR UPDATE SKIP LOCKED LIMIT n)`),
per-destination state and fair tenant scheduling, as mail.md D15 specifies [R]. The other jobs (thumbnails, indexing,
DMARC reports, sweeps) use the same table shape. Candidates checked: `apalis` 1.2.0 (2026-11-14) with `apalis-postgres`
1.2.0 (released today; MIT via `license-file`, so crates.io shows "non-standard" [V `$E/data/gh/apalispg_LICENSE`]);
`pgmq` 0.33.7 (PostgreSQL licence; needs the extension or its SQL install); `graphile_worker` 0.14.2 (MIT); `underway`
0.2.0; `sqlxmq` 0.6.0. They lose because mail delivery is the main queue and its semantics (per-recipient rows, per-host
concurrency, DSN timing) are Kin's anyway.

### 4.19 Identifiers

`uuid` 1.29.3 (2026-11-17, Apache-2.0 OR MIT, MSRV 1.89) with `v7`; Postgres 18 has a native `uuidv7()` [M]. JMAP ids
are the base64url form of the 16 bytes (22 characters), which fits RFC 8620's `Id` grammar (jmap.md) [R]. `ulid` 3.0.0
(MIT) is the alternative with no advantage here.

### 4.20 Time

| Crate | Version (date) | Licence | MSRV | Assessment |
|---|---|---|---|---|
| **`jiff`** + `jiff-sqlx` | 1.0.2 (2026-11-21) + 1.0.0 (2026-11-15) | Unlicense OR MIT | 1.85 / 1.94 | **Pick.** First stable 1.x; IANA time zones (system tzdb or bundled), DST-correct arithmetic, RFC 9557 strings. client.md D13 already uses it in the calendar chunk [R], so server and client share one model |
| `time` | 0.3.55 (2026-08-01) | MIT OR Apache-2.0 | 1.88 | conventions.md §1.4's pick (pvlt). No time-zone database: a calendar server would need a second crate. It stays in the graph through `hickory-proto`, `rcgen`, `x509-parser` and `asn1-rs` [C] |
| `chrono` + `chrono-tz` | 0.4.45 + 0.10.4 | MIT OR Apache-2.0 | 1.62 / 1.65 | Arrives with `calcard`; do not use in new code |

This **disagrees with conventions.md**, for the time-zone reason only; outside calendaring the two are equivalent.

### 4.21 iCalendar, vCard, JSCalendar, JSContact

| Crate | Version (date) | Licence | Assessment |
|---|---|---|---|
| **`calcard`** | **=0.3.14** (2026-09-15) | Apache-2.0 OR MIT | **Pick, pinned**: parsing and generation for all four formats, iCalendar↔JSCalendar and vCard↔JSContact conversion, RRULE expansion, IANA zone detection [V README]. Archived (§2.1): fork when a change is needed |
| `icalendar` | 0.17.17 (2026-10-26) | MIT/Apache-2.0 | Builder-oriented iCalendar |
| `rrule` | 0.14.0 (2025-04-20) | MIT OR Apache-2.0 | RRULE only |
| `ical` | 0.11.0 (2024-03-13) | licence file (crates.io "non-standard") | Old parser |
| `vobject` | 0.9.0 (2026-04-01) | MIT | vCard/iCalendar parser |
| `jscalendar` / `jscontact` | 0.1.0 / 0.2.1 | MIT | Type definitions only, little use |

### 4.22 Images (thumbnails, the image proxy)

`image` 0.25.10 (2026-03-10, MIT OR Apache-2.0, MSRV 1.88) with `default-features = false, features = ["jpeg", "png",
"webp", "gif"]`; `fast_image_resize` 6.2.0 (2026-11-20, MIT OR Apache-2.0); `resvg`/`usvg` 0.50.0 (Apache-2.0 OR MIT)
only for SVG *files* the user owns, never for SVG from mail. The proxy for approved remote images (R4) decodes and
re-encodes, which drops metadata and tracking payloads; tracking.md owns its policy.

### 4.23 MIME sniffing

**`infer` 0.22.0** (MIT, magic bytes) plus **`mime_guess` 2.0.5** (MIT, extensions). `tree_magic_mini` 3.2.2 (MIT) needs
either the system shared-mime-info database at run time or its `with-gpl-data` feature, which pulls the GPL
`tree_magic_db` [V features]; banned by name.

### 4.24 PDF

| Crate | Version (date) | Licence | Use |
|---|---|---|---|
| **`hayro`** (+ `hayro-syntax`, `hayro-interpret`) | 0.9.0 (2026-11-02) | Apache-2.0 OR MIT | **Thumbnails**: pure-Rust, read-only parser and renderer, modular [V `$E/data/gh/hayro_README.md`]. MSRV 1.92 |
| **`pdf-extract`** | 0.12.1 (2026-09-16) | MIT | **Text** for search (over `lopdf`) |
| `lopdf` | 0.47.0 (2026-11-04) | MIT | Writing or editing PDFs |
| `pdfium-render` | 0.9.6 (2026-11-21) | MIT OR Apache-2.0 | Fidelity fallback; needs a PDFium shared library (bblanchon/pdfium-binaries `chromium/8165` [V tag]); C++ attack surface, run out of process |
| `pdf_oxide` | 0.3.78 | MIT OR Apache-2.0 | Young |
| `mupdf` / `mupdf-sys` | 0.8.0 | **AGPL-3.0** | Banned |
| `poppler-rs` | 0.26.0 | MIT crate over **GPL** poppler [M] | No |

The browser view is PDF.js (owner decision) [R]. For sealed files the server sees only ciphertext, so these crates run
only at plaintext moments (§6).

### 4.25 Virus-scanning hook

`clamav-client` 2.3.0 (2026-08-24, MIT, MSRV 1.85; `tokio` feature): speaks clamd's `INSTREAM` over TCP or a Unix
socket. ClamAV itself (GPL-2.0) runs as its own container, which has no licence effect on Kin. `clamav-rs` 0.5.5 links
libclamav and is GPL-2.0: banned. Put the call behind mail.md's `Scanner` trait [R].

### 4.26 WASM plugin host

| Crate | Version (date) | Licence | MSRV | Status |
|---|---|---|---|---|
| **`wasmtime`** / `wasmtime-wasi` | 51.0.0 (2026-11-20) | Apache-2.0 WITH LLVM-exception | **1.97.0** | `component-model` and `component-model-async` are **Tier 1**; `wasmtime-wasi` 51's default features are `p1, p2, p3`, where `p3` = `component-model-async` + `component-model-bytes` [V `$E/data/gh/wasmtime_tiers.md`, `wasmtime_wasi_Cargo.toml`]. WASI v0.3.2 is released [V GitHub release tag] |
| Platform tiers | | | | `x86_64-unknown-linux-gnu` Tier 1; `aarch64-unknown-linux-gnu` Tier 2 (missing continuous fuzzing); **`x86_64`/`aarch64-unknown-linux-musl` Tier 3** ("CI testing, full-time maintainer" missing) [V]. Matters for §8.3 |
| `wit-bindgen` | 0.63.0 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | - | Guest bindings |
| `extism` | 1.41.0 (2026-10-09) | BSD-3-Clause | - | Plugin framework on wasmtime with core modules and its own PDK; loses to the standard component model |
| `wasmi` | 2.0.2 (2026-11-19) | MIT/Apache-2.0 | 1.86 | Interpreter; for tiny filters where JIT is unwanted |
| `wasmer` | 7.5.0 | MIT | 1.96 | Loses: smaller component-model support [M] |

**Pick `wasmtime` with WASI 0.2 (`p2`) as the stable interface, `p3` behind a flag**, behind a cargo feature so the
default binary can omit Cranelift. A static musl build compiled a module with Cranelift and ran (§8.3) [C], but musl is
Tier 3 upstream, so Kin's CI must run the plugin tests on the shipped artifact.

### 4.27 OpenAPI

`utoipa` 6.0.0 (2026-09-22, MIT OR Apache-2.0, MSRV 1.88) with `utoipa-axum` 0.3.0 and `utoipa-scalar` 0.4.0 for the
non-JMAP HTTP surface (admin, uploads, OAuth callbacks). `aide` 0.15.1 (2025-08-19) has had only `0.16.0-alpha.4`
(2026-04-14) since and loses. JMAP describes itself through the session object; api.md decides the rest.

### 4.28 MCP

`rmcp` 3.11.0 (2026-11-17, Apache-2.0, MSRV 1.88), the official SDK: "implements the stable MCP 2026-07-28 specification
while remaining fully compatible with the 2025-11-25 release" [V `$E/data/gh/rmcp_README.md:16-18`]. Features `server`,
`transport-streamable-http-server`, `macros`, `schemars` (with `schemars` 1.2.3) resolve and type-check [C].

### 4.29 HTML: sanitizing, rewriting, text

`ammonia` 4.2.5 (2026-11-13, MIT OR Apache-2.0) sanitizes and now parses CSS with `cssparser` 0.38 (**MPL-2.0**);
`lol_html` 3.0.3 (BSD-3-Clause) is a streaming rewriter (for proxying image URLs) that pulls `cssparser` 0.36 and
`selectors` 0.37 (MPL-2.0) [C]. `html2text` 0.17.4 (MIT) produces text/plain parts and search text. The MPL-2.0 crates are
allowed by name only (§10). The client runs `ammonia` in its worker too (client.md D8) [R].

### 4.30 What embedding the Kith hub adds

| Effect | Evidence |
|---|---|
| +65 crates (594 → 659) | [C] |
| Second HTTP stack: `reqwest` 0.12.28, `tower-http` 0.6.11, `hyper-rustls`, `ring` | [C] |
| Older RustCrypto line (`sha2` 0.10, `p256`/`k256` 0.13, `ed25519-dalek` 2, `rand` 0.8, `rsa` 0.9) beside the 0.11/0.14/3/0.10 line | kith.md §1.3 [R]; [C] |
| Three advisories: RUSTSEC-2023-0071 (`rsa` 0.9.10, Marvin; patched ≥ 0.10.0), RUSTSEC-2026-0387 (`crypto-bigint` 0.5.5; patched ≥ 0.7.6), **RUSTSEC-2026-0459** (`libsqlite3-sys` 0.38.2, SQLite < 3.54 page-cache disclosure with a crafted `-wal` file, dated 2026-10-30; patched ≥ 0.39.0) | [V RustSec DB at commit `d1fe6ac3`, 2026-11-22]. kith.md lists the first two; the third is new to this set |
| **Workspace-wide `links` conflict**: a workspace with `rusqlite` 0.40 (Kith) and `rusqlite` 0.41 in the WASM client (client.md D4, even when gated to `cfg(target_arch = "wasm32")`) fails to resolve: "only one package in the dependency graph may specify the same links value" | [C `$E/linkstest`]. Resolves when the client uses `rusqlite` 0.40.2 with `sqlite-wasm-rs` 0.5.5, or `sqlx`'s `sqlite` feature (`libsqlite3-sys >=0.30.1, <0.41.0`), all on `libsqlite3-sys` 0.38.2 [C] |

Ways out of the `links` conflict, best first: Kith moves to `rusqlite` ≥ 0.41 (which also clears RUSTSEC-2026-0459; add it
to kith.md's request list); or the WASM client lives in its own Cargo workspace with its own lock file; or the client
stays on `rusqlite` 0.40 until Kith moves (whether 0.40 works with `sqlite-wasm-rs` at run time was not tested).

---

## 5. Crates for R15 to R21: versions, licences, wasm32

Depth is in the owning reports; this is the inventory for the dependency table and the licence policy. All rows
[V crates.io API, 2026-11-22]. "wasm32 ✓" means `cargo check --target wasm32-unknown-unknown` passed here with rustc
1.96.0 [C `$E/wasmcheck`]; "n/a" means server-only. Every row passes the §10 policy except `git2` (banned) and `loro`
(its `imbl` crates are MPL-2.0+, outside the exceptions) [C].

| Req. | Crate | Version (date) | Licence | MSRV | wasm32 | Notes |
|---|---|---|---|---|---|---|
| R15 | (none needed) `rust-embed` | 8.14.0 (2026-11-11) | MIT | 1.80 | n/a | Embeds the built client, its `manifest.webmanifest` files and the service worker in the binary (conventions.md D9) [R] |
| R16 | **`yrs`** | 0.28.2 (2026-11-19) | MIT | - | ✓ | Owner-confirmed CRDT core (requirements.md, collab.md D2) [R]. Server use only for orgs without sealing (compaction); sealed updates are relayed as opaque bytes |
| R16 | `loro` | 1.18.0 (2026-11-16) | MIT | - | ✓ | Pulls `imbl` 7.0.2 and `imbl-sized-chunks`, both **MPL-2.0+** [C] |
| R16 | `automerge` | 0.12.0 (2026-09-16) | MIT | 1.90.0 | ✓ (`wasm` feature) | |
| R16 | `y-sync` | 0.4.0 (2023-11-17) | non-standard | - | - | Stale; collab.md designs its own framing [R] |
| R17 | IPLD stack (`cid`, `multihash-codetable`, `multibase`, `ipld-core`, `serde_ipld_dagcbor`, `serde_ipld_dagjson`) | §4.9 | MIT / MIT OR Apache-2.0 | 1.81 | ✓ | Content-addressed snapshots with parent links |
| R17 | `gix` | 0.90.0 (2026-10-22) | MIT OR Apache-2.0 | 1.88 | n/a | Only if real git interoperability is wanted (versioning.md decides) |
| R17 | `git2` + `libgit2-sys` | 0.21.0 + 0.18.8+1.9.7 | MIT OR Apache-2.0 (crate) | - | n/a | **Bundles libgit2, whose licence is GPL-2.0 with a linking exception [M]**, under a permissive crate licence that `cargo-deny` cannot see. Banned by name; the ban fires [C] |
| R18 | Postgres `LISTEN`/`NOTIFY` (`sqlx::postgres::PgListener`) | sqlx 0.9.1 | MIT OR Apache-2.0 | 1.94.0 | n/a | The no-extra-service default backplane [M for the API name] |
| R18 | `async-nats` | 0.53.0 (2026-11-17) | Apache-2.0 | 1.89.0 | n/a | Default features include `ring`; use `default-features = false, features = ["aws-lc-rs", "jetstream", "server_2_12"]` [C] |
| R18 | `lapin` | 4.13.0 (2026-11-21) | MIT (`amq-protocol` 10.8: BSD-2-Clause) | 1.89.0 | n/a | AMQP 0.9.1 (RabbitMQ). `default-features = false, features = ["rustls--aws_lc_rs", "rustls-platform-verifier", "tokio"]` resolves [C] |
| R18 | `amqprs` | 2.1.5 (2026-03-19) | MIT | 1.71 | n/a | Alternative AMQP 0.9.1 client |
| R18 | `fe2o3-amqp` | 0.18.4 (2026-10-21) | MIT/Apache-2.0 | 1.85.0 | n/a | AMQP **1.0** (Azure Service Bus, RabbitMQ 4 native AMQP 1.0 [M]); pulls `webpki-roots` (CDLA-Permissive-2.0) |
| R18 | `aws-sdk-sqs` / `aws-sdk-sns` / `aws-sdk-apigatewaymanagement` / `aws-sdk-eventbridge` | 1.122.0 / 1.124.0 / 1.123.0 / 1.130.0 (2026-11-17) | Apache-2.0 | 1.94.1 | n/a | With `aws-config` 1.13.3. **Do not enable the `rustls` feature**: it is the legacy stack and pulls `rustls` 0.21.12, `hyper-rustls` 0.24 and `ring`; use `default-features = false, features = ["default-https-client", "rt-tokio"]` [C]. `apigatewaymanagement` posts to API Gateway WebSocket connections |
| R18 | `azure_messaging_servicebus` | 0.21.0 (**2024-10-15**) | MIT | - | n/a | Stale, from the pre-1.0 SDK line; there is no Service Bus crate on the new `azure_core` 1.x line |
| R18 | `azure_messaging_eventhubs` | 0.16.0 (2026-09-08) | MIT | - | n/a | On `azure_core_amqp` 1.2.0-beta.3 and `fe2o3-amqp` [C] |
| R18 | `azure_core` / `azure_identity` / `azure_storage_blob` | 1.1.0 / 1.0.0 / 1.1.0 | MIT | 1.88 | n/a | Repository active (push 2026-11-21) [V GitHub API] |
| R18 | `redis` / `fred` / `deadpool-redis` | 1.8.2 (2026-11-14; 2.0.0-rc.3) / 10.1.0 (2025-02-27) / 0.23.1 | BSD-3-Clause / MIT / MIT OR Apache-2.0 | 1.88 / 1.75 / 1.88 | n/a | Valkey/Redis pub-sub or streams |
| R18 | `rdkafka` / `rskafka` | 0.40.0 (2026-11-21) / 0.6.0 (2025-03-20) | MIT / MIT OR Apache-2.0 | 1.74 / 1.85 | n/a | `rdkafka` links librdkafka (C, needs cmake for static builds) |
| R18 | WebSockets: `axum` `ws` feature; `tokio-tungstenite` 0.30.0 (MIT); `fastwebsockets` 0.10.0 (Apache-2.0, 2025-01-14) | | | | n/a | `axum`'s built-in support is enough |
| R19 | `async-graphql` + `async-graphql-axum` | 7.2.1 (**2026-01-20**); 8.0.0-rc.5 (2026-04-21) | MIT OR Apache-2.0 | 1.89.0 | n/a | Feature-rich (dataloader, subscriptions, federation). **Health: no release for 10 months, repository last pushed 2026-04-21, 260 open issues** [V GitHub API]. `async-graphql-axum` requires `axum ^0.8.1` [V] |
| R19 | `juniper` + `juniper_axum` | 0.18.0 + 0.4.0 (2026-10-30) | BSD-2-Clause | 1.85 | n/a | Active (push 2026-11-19, 61 open issues) [V]; `juniper_axum` requires `axum ^0.8` [V] |
| R19 | `cynic` / `graphql_client` | 3.14.0 / 0.16.0 | **MPL-2.0** / Apache-2.0 OR MIT | 1.85 / 1.66 | ✓ [M] | Client-side codegen, if the WASM client ever speaks GraphQL |
| R20 | Server-sent events: `axum::response::sse` | axum 0.8.9 | MIT | 1.80 | n/a | Built in [M] |
| R20 | `lambda_runtime` + `lambda_http` | 1.5.0 + 1.3.2 (2026-10-21) | Apache-2.0 | 1.84.0 | n/a | `lambda_http` default features `apigw_rest, apigw_http, apigw_websockets, alb, vpc_lattice, tracing` [V]; takes a `tower` service, so the same `axum::Router` runs on Lambda [M]. Repository pushed 2026-10-26 |
| R20 | `aws_lambda_events` / `cargo-lambda` | 1.2.1 / 1.9.2 | MIT / MIT | 1.84.0 / 1.85.0 | n/a | Event types; build tool |
| R21 | (none) | | | | | One binary; each adapter is a cargo feature, off by default |

Two consequences for the table in §10: the bus, GraphQL and serverless adapters are **optional features** of
`kin-server` (none is in the default build), and the policy needs no new global licence for any of them.

---

## 6. What "sealed by default" changes in this list

The owner confirmed that new accounts store only ciphertext unless an organization switches on a compliance key or a
hosted mode (requirements.md) [R]. Server-side crates that read content therefore run only at a **plaintext moment**:

| Work | Where it can run for a sealed account | Crates |
|---|---|---|
| Spam and virus checks, DKIM/SPF/DMARC/ARC, MIME parsing | On SMTP ingestion, before the message is sealed to the recipient's keys (e2ee.md decides the sealing point) | `mail-auth`, `mail-parser`, `clamav-client`, Rspamd client |
| Search index | Client only (SQLite FTS5, client.md D4) | none on the server |
| Thumbnails, PDF text, image re-encoding | Client only for uploads; on ingestion for mail attachments if the org allows it | `image`, `fast_image_resize`, `hayro` (pure Rust, so a WASM build is plausible [A]); PDF.js in the client [R] |
| Upload virus scanning | Not possible server-side; offer it only in hosted or compliance mode | `clamav-client` |
| CRDT merging and compaction | Client; the server relays opaque updates | `yrs` in the client |
| GraphQL/JMAP resolvers | Return ciphertext blobs and cleartext metadata only | |

Hosted-mode organizations get every server-side feature in §4.

---

## 7. Quality gates

| Tool | Version (date) | Licence | MSRV | Role and setting |
|---|---|---|---|---|
| **`cargo-deny`** | 0.22.0 (2026-11-19) | MIT OR Apache-2.0 | 1.95.0 | Licences, bans, sources, advisories in one gate. Policy in §10, validated [C]. CI: `EmbarkStudios/cargo-deny-action` v2.1.3 (`17aeb3c839e42274e2b8adf721c8c65edfdc74dd` [C git ls-remote]) |
| `cargo-audit` | 0.23.0 (2026-11-10) | Apache-2.0 OR MIT | 1.88 | Redundant with `cargo deny check advisories`; keep for ad-hoc use only |
| **`cargo-nextest`** | 0.9.152 (2026-11-13) | Apache-2.0 OR MIT | 1.91 | Test runner (per-test processes, retries, JUnit). Doctests still need `cargo test --doc` |
| **`cargo-llvm-cov`** | 0.9.2 (2026-11-20) | Apache-2.0 OR MIT | 1.87 | Coverage; needs the `llvm-tools-preview` component; `cargo llvm-cov nextest` |
| Unused dependencies | cargo 1.100 built in | | | **Cargo 1.100 warns on unused dependencies by itself** (`cargo::unused_dependencies`, warn by default); cargo 1.96 does not [C `$E/unusedtest`]. `cargo-machete` 0.10.1 and `cargo-shear` 1.14.1 become optional |
| `clippy` | 1.100 | | | pvlt's `[workspace.lints]` (conventions.md §1.4) plus the additions below; the configuration parses under clippy 1.100 [C `$E/lintprobe`] |
| **`cargo-fuzz`** + `libfuzzer-sys` | 0.13.2 + 0.4.13 | MIT OR Apache-2.0; `(MIT OR Apache-2.0) AND NCSA` | nightly | Coverage-guided fuzzing; the local nightly is 1.101.0 |
| `bolero` / `arbitrary` | 0.13.7 / 1.5.0 | MIT / MIT OR Apache-2.0 | 1.68 / 1.71 | `bolero` runs the same targets as property tests on stable and under libFuzzer or AFL (`afl` 0.18.2) |
| **`proptest`** | 1.12.0 (2026-10-10) | MIT OR Apache-2.0 | 1.88 | Round trips of every format and JMAP patch semantics |
| **`insta`** + `cargo-insta` | 1.49.0 | Apache-2.0 | 1.66 | Snapshots of JMAP responses, SMTP transcripts, DNS check reports (`json`, `redactions`) |
| **`criterion`** | 0.8.2 (2026-02-04) | Apache-2.0 OR MIT | 1.86 | Benchmarks. `divan` 0.1.21 (last release 2025-04-10) loses on activity; `gungraun` 0.20.0 (Valgrind-based, deterministic) is the CI-regression option on Linux |
| `cargo-hack` | 0.6.46 | Apache-2.0 OR MIT | 1.85 | `--each-feature`: needed once the R18-R20 adapters exist as features |
| `cargo-semver-checks` | 0.51.0 | Apache-2.0 OR MIT | 1.93 | For published crates (`kin-format`) |
| `cargo-auditable` | 0.7.7 | MIT OR Apache-2.0 | - | Embeds the dependency list in the binary, so image scanners see Rust crates |
| `cargo-about` | 0.9.3 | MIT OR Apache-2.0 | 1.88 | Generates the third-party licence notices that MIT and BSD require in binary distributions; ship them in the image |
| `cargo-cyclonedx` | 0.5.10 | Apache-2.0 | 1.86 | Crate-level SBOM if the BuildKit (Syft) SBOM is not enough |
| `cargo-msrv` | 0.19.6 | Apache-2.0 OR MIT | 1.94.1 | Not needed: the MSRV is set by the dependencies; a CI job checks it |

Tools whose own licence would matter only if shipped (they are not): `cargo-binstall` 1.28.0 is **GPL-3.0-only**,
`bacon` 3.26.0 is **AGPL-3.0** [V]. Running them as developer tools has no effect on Kin.

Lint block (pvlt's rules first, then additions). The whole block ran under clippy 1.100 on a probe crate:
`indexing_slicing` and `disallowed_methods` fired as errors and `cast_possible_truncation` as a warning [C `$E/lintblock`].

```toml
[workspace.lints.rust]
unsafe_code = "forbid"
missing_docs = "warn"
unreachable_pub = "warn"

[workspace.lints.clippy]
all = { level = "warn", priority = -1 }
unwrap_used = "deny"
expect_used = "deny"
indexing_slicing = "deny"
dbg_macro = "deny"
panic = "deny"
todo = "deny"
# added
await_holding_lock = "deny"
large_futures = "warn"
cast_possible_truncation = "warn"
string_slice = "warn"
disallowed_methods = "deny"
```

```toml
# clippy.toml
disallowed-methods = [
    { path = "std::env::set_var", reason = "not thread-safe; pass configuration explicitly" },
    { path = "std::thread::sleep", reason = "blocks the async runtime; use tokio::time::sleep" },
]
```

Fuzz targets, one per parser of external bytes: SMTP command lines and replies; the DATA/BDAT reader (dot-unstuffing,
bare CR/LF rule); MIME to JMAP `Email` mapping; the HTML sanitizer and URL rewriter; the DAG-CBOR record decoder in
`kin-format`; JMAP request envelopes and result references; the Sieve parser and interpreter; iCalendar and vCard input
through `calcard`; DMARC and TLS-RPT report parsers; the PROXY protocol header. CI runs each for 60 s per pull request and
longer nightly [A]. `mail-parser` is already fuzzed upstream [R mail.md §8.1].

---

## 8. Docker and distribution

### 8.1 Build pipeline

Multi-stage Dockerfile; `cargo-chef` 0.1.78 (2026-08-12, Apache-2.0 OR MIT) caches the dependency layer; BuildKit cache
mounts hold the registry; CI exports the layer cache to GHCR per architecture (`type=registry,mode=max`).

**This disagrees with conventions.md D5** ("None beyond pvlt's plain two stages"). Its reason (release images are built
cold) stops holding once images are built on every pull request (conventions.md D16): the server graph is 594 crates
(659 with the hub), and a release build of a 279-crate subset already took 2 min 30 s on this machine (Apple M4 Max,
OrbStack) [C §8.3]. The
cost is one build tool, installed `--locked` at a pinned version inside the builder stage and never shipped. The
alternative of building on the runner with `Swatinem/rust-cache` v2.9.3 and copying the binary into a thin Dockerfile is
faster still but makes `docker build .` and CI two different paths.

### 8.2 Two architectures

Native runners per architecture, push by digest, one manifest job: `ubuntu-24.04` and `ubuntu-24.04-arm`
(conventions.md D3, §5.3 #6) [R]. `cargo-zigbuild` 0.24.1 and `cross` 0.2.5 (last release **2023-02-04**) lose: native
runners exist, and cross-compiling C dependencies (AWS-LC, zstd, SQLite, jemalloc) is where those tools break. QEMU loses
on time for a Rust workspace this size.

### 8.3 libc and base images

**Verified here** [C `$E/probe-musl/build.log`]: in `rust:1.100-alpine3.24` (host `aarch64-unknown-linux-musl`), a binary
linking every native dependency of the proposed graph (`aws-lc-rs`/`aws-lc-sys` 0.47, `ring` 0.17.14, `zstd`, `rusqlite`
0.40 with bundled SQLite 3.53.2 as kith-hub uses it, `blake3`, `tikv-jemallocator` 0.7.0 as the global allocator,
`wasmtime` 51 with Cranelift, `cedar-policy`) built in release mode (thin LTO, 16 codegen units, stripped) in 2 min 30 s.
`file` reports "ELF 64-bit LSB executable, ARM aarch64, … statically linked"; 17,261,464 bytes. It ran in the builder and
on `gcr.io/distroless/static-debian13:nonroot`, which has no libc, printing `ok … sqlite=3.53.2 …`.

| Option | For | Against |
|---|---|---|
| **Static musl** (pick) | One artifact per architecture for both variants (`slim` on distroless/static, `aio` on Alpine); no glibc coupling between build and runtime images (the bookworm/trixie trap of conventions.md §5.3 #2-3 [R] cannot happen); smallest base; the same file runs as a Lambda `bootstrap` on `provided.al2023` [A] | `wasmtime` lists both musl targets as **Tier 3** [V]; Kith's CI builds and tests glibc only (kith.md §5) [R]; musl's allocator is slow under contention, hence `tikv-jemallocator` [M]; musl's resolver differs from glibc in edge cases (Kin's mail DNS uses hickory anyway) [M] |
| glibc on `distroless/cc-debian13:nonroot` (conventions.md D4) | Kith's and wasmtime's best-tested targets (x86_64-gnu Tier 1, aarch64-gnu Tier 2) [V] | The `aio` variant then needs a Debian base with PGDG packages: `postgresql-18` 18.7 is 36.3 MB installed plus 11.4 MB client and depends on `libicu76` and `postgresql-common` (Perl) [V `$E/data/web/pgdg/Packages`], roughly 100 MB more than Alpine's closure [A]; or two binaries per architecture |

**Pick static musl, with CI running the full test suite inside the built `slim` image on both architectures**, and keep a
glibc `cc-debian13` build target in the Dockerfile as the fallback if a wasmtime or Kith problem shows up on musl. Base
digests as pulled today [V]:

| Image | Digest | Size |
|---|---|---|
| `rust:1.100-alpine3.24` (Hub, updated 2026-11-17) | `sha256:8d0e82abfdf9a38071e07cabc5afba4ddbe077631a80e4e742a760c38beadc33` | builder only |
| `alpine:3.24` (= 3.24.4, 2026-11-08) | `sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf` | 8.7 MB unpacked |
| `gcr.io/distroless/static-debian13:nonroot` | `sha256:aafe993665bf6200db38a02c11a9351e782a84b6a45e7f33b6695638c88e3931` | 0.8 MB compressed, 2.4 MB unpacked |

Other bases measured by the earlier agent (compressed, amd64/arm64) [V `$E/data/web/oci_sizes.txt`]: `distroless/cc-debian13`
10.2/10.5 MB, `distroless/base-debian13` 9.0/9.4 MB, `cgr.dev/chainguard/static` 0.4 MB, `chainguard/glibc-dynamic`
4.6/3.7 MB, `chainguard/wolfi-base` 7.8/6.7 MB, `chainguard/postgres` 115.5/111.1 MB.
`cgr.dev/chainguard/static` would do as well as distroless/static; it loses only on pinning, since Chainguard's free
images are published under `latest` alone [M], while distroless keeps per-Debian-release tags with `nonroot` variants
(conventions.md §5.3 #2) [R].

### 8.4 Size and start-up

| Item | Measured or derived |
|---|---|
| PostgreSQL 18 on Alpine 3.24 | Closure of `postgresql18`: 26 packages, **42.8 MB installed, 17.3 MB to download** (x86_64 index v3.24.4) [C `$E/scripts2/apkclosure.py`]. In a container: `apk add postgresql18 icu-data-en tini` leaves 44.1 MiB installed in 37 packages including the base [C] |
| `initdb` (builtin `C.UTF-8` provider), arm64 | **1,986 ms**; `pg_ctl start` 118 ms; fast stop 108 ms; empty cluster 39 MB on disk; `PostgreSQL 18.7 on aarch64-alpine-linux-musl` [C] |
| theseus-rs archives (`postgresql_embedded`) for 18.7.0 | 40.5 MB (x86_64-gnu), 39.9 MB (aarch64-gnu), 103.5 / 101.7 MB (musl) compressed [V GitHub releases API] |
| Reference binaries | Link test above 17.3 MB; pvlt's server binary 23.6 MB (`docker history pvlt:0.2.0-local`) [V local image] |
| Kin binary | **45 to 70 MB** with the full graph, the hub, wasmtime and the embedded client [A] |
| `slim` image | binary + 2.4 MB |
| `aio` image | binary + about 46 MB unpacked (apk's total for the Alpine base, PostgreSQL, ICU data and tini), about 20 MB more compressed than `slim` [A from the parts] |

### 8.5 Non-root and low ports

Measured on Docker Engine 29.8.2 (OrbStack) [C]: a container gets `net.ipv4.ip_unprivileged_port_start = 0`, so uid
65532 with `--cap-drop ALL` and `no-new-privileges` bound ports 25 and 443; with `--sysctl
net.ipv4.ip_unprivileged_port_start=1024` (the kernel default, which Kubernetes pods and host networking keep [M]) the
same bind failed with `Permission denied`. That this is moby's default since Engine 20.10 is [M].

Rule: **the image listens on 8080 (HTTP), 8443 (HTTPS), 2525 (SMTP), 4465 (submissions), 5587 (submission) by default**;
Compose maps 25, 465, 587, 80, 443 onto them; Helm maps them in the Service. Every listener address is a setting, so an
operator on host networking (mail.md §9.2 recommends it for client addresses) [R] can choose 25 after setting the sysctl
on the host, or use PROXY protocol v2 from a front proxy (`proxy-header` 0.1.3). Never rely on file capabilities:
`no-new-privileges` defeats them [M].

### 8.6 Healthcheck

`HEALTHCHECK CMD ["/usr/local/bin/kin", "healthcheck"]`: a subcommand that calls `http://127.0.0.1:8080/healthz` and exits 0
or 1, because distroless has no shell or curl (conventions.md D7) [R]. Liveness = process up; readiness = database
reachable and queue workers running, never remote MX reachability (mail.md §9.2) [R].

### 8.7 The Dockerfile

Sketch [A]; the static link, the distroless run and the PostgreSQL steps were tested in pieces (§8.3, §8.4), and
`docker buildx build --call=check` on this exact file reports "Check complete, no warnings found" with all three pinned
digests resolving [C `$E/validate`]. The whole file was not built (there is no Kin workspace yet). The last stage is
`aio`, so a plain `docker build .` produces the play image.

```dockerfile
# syntax=docker/dockerfile:1
# One static musl binary per architecture, two runtime targets:
#   slim  distroless/static, no shell; needs KIN_DATABASE_URL            (Compose, Helm, serverless)
#   aio   Alpine + PostgreSQL 18 packages; starts its own database      (docker run and play; the default tag)
# Built natively per architecture (no QEMU). Base images are pinned by digest; the tag is for people.
ARG RUST_IMAGE=rust:1.100-alpine3.24@sha256:8d0e82abfdf9a38071e07cabc5afba4ddbe077631a80e4e742a760c38beadc33
ARG ALPINE_IMAGE=alpine:3.24@sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf
ARG STATIC_IMAGE=gcr.io/distroless/static-debian13:nonroot@sha256:aafe993665bf6200db38a02c11a9351e782a84b6a45e7f33b6695638c88e3931

FROM ${RUST_IMAGE} AS chef
# C toolchain for aws-lc-sys, zstd-sys, jemalloc and the SQLite that kith-hub bundles; wasm-opt for the client.
RUN apk add --no-cache musl-dev gcc g++ make cmake perl linux-headers clang-dev binaryen \
 && rustup target add wasm32-unknown-unknown
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    cargo install --locked cargo-chef --version 0.1.78 \
 && cargo install --locked cargo-about --version 0.9.3
WORKDIR /src

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /src/recipe.json recipe.json
# Dependency layers: rebuilt only when Cargo.lock or a manifest changes.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    cargo chef cook --release --locked --recipe-path recipe.json -p kin-server \
 && cargo chef cook --release --locked --recipe-path recipe.json -p kin-web --target wasm32-unknown-unknown
COPY . .
ARG KIN_VERSION=0.0.0-dev
ARG KIN_REVISION=unknown
ENV KIN_BUILD_VERSION=${KIN_VERSION} KIN_BUILD_REVISION=${KIN_REVISION}
# xtask (client.md D3): wasm-bindgen as a library, wasm-opt, brotli, hashing; the server embeds the result.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    cargo xtask web --release \
 && cargo build --release --locked -p kin-server --bin kin \
 && cargo about generate -o /out/THIRD-PARTY-LICENSES.html about.hbs \
 && install -D -m 0755 target/release/kin /out/kin \
 && install -d /out/data

FROM ${STATIC_IMAGE} AS slim
# A new volume takes its ownership from the image, and this image has no shell to chown with.
COPY --from=builder --chown=65532:65532 /out/data /var/lib/kin
COPY --from=builder /out/kin /usr/local/bin/kin
COPY --from=builder /out/THIRD-PARTY-LICENSES.html /usr/share/doc/kin/THIRD-PARTY-LICENSES.html
ENV KIN_DATA_DIR=/var/lib/kin \
    KIN_HTTP_LISTEN=0.0.0.0:8080 KIN_HTTPS_LISTEN=0.0.0.0:8443 \
    KIN_SMTP_LISTEN=0.0.0.0:2525 KIN_SUBMISSIONS_LISTEN=0.0.0.0:4465 KIN_SUBMISSION_LISTEN=0.0.0.0:5587
USER 65532:65532
VOLUME ["/var/lib/kin"]
EXPOSE 8080 8443 2525 4465 5587
STOPSIGNAL SIGTERM
HEALTHCHECK --interval=30s --timeout=3s --start-period=20s --retries=3 CMD ["/usr/local/bin/kin", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/kin"]
CMD ["serve"]

FROM ${ALPINE_IMAGE} AS aio
# PostgreSQL 18.7 from Alpine main: no JIT, English ICU data only (42.8 MB installed, 17.3 MB to download).
RUN apk add --no-cache postgresql18 icu-data-en tini ca-certificates tzdata \
 && addgroup -g 65532 kin && adduser -D -H -u 65532 -G kin -s /sbin/nologin kin \
 && install -d -o kin -g kin -m 0750 /var/lib/kin
COPY --from=builder /out/kin /usr/local/bin/kin
COPY --from=builder /out/THIRD-PARTY-LICENSES.html /usr/share/doc/kin/THIRD-PARTY-LICENSES.html
# With no KIN_DATABASE_URL, `kin serve` runs initdb once into /var/lib/kin/pg (builtin C.UTF-8 locale), starts
# postgres on a Unix socket only, migrates, serves, and stops postgres with a fast shutdown on SIGTERM.
ENV KIN_DATA_DIR=/var/lib/kin KIN_EMBEDDED_POSTGRES=auto KIN_PLAINTEXT_LISTENER=true \
    KIN_HTTP_LISTEN=0.0.0.0:8080 KIN_HTTPS_LISTEN=0.0.0.0:8443 \
    KIN_SMTP_LISTEN=0.0.0.0:2525 KIN_SUBMISSIONS_LISTEN=0.0.0.0:4465 KIN_SUBMISSION_LISTEN=0.0.0.0:5587
USER 65532:65532
VOLUME ["/var/lib/kin"]
EXPOSE 8080 8443 2525 4465 5587
STOPSIGNAL SIGTERM
HEALTHCHECK --interval=30s --timeout=3s --start-period=40s --retries=3 CMD ["/usr/local/bin/kin", "healthcheck"]
ENTRYPOINT ["/sbin/tini", "--", "/usr/local/bin/kin"]
CMD ["serve"]
```

The `KIN_*` names are placeholders [A]. The data directory follows product.md §3.2 (`/var/lib/kin`) [R]; kith.md §5
proposed `/data` with the hub under `/data/kith` [R]: use `/var/lib/kin/kith`.

### 8.8 Labels, SBOM, provenance, signing

- OCI labels and annotations from `docker/metadata-action` v6.2.0 (`org.opencontainers.image.source`, `.revision`,
  `.version`, `.licenses=Apache-2.0`, `.title`, `.description`); `DOCKER_METADATA_ANNOTATIONS_LEVELS: index` puts the
  description on the multi-architecture index, which is where GHCR reads it (conventions.md §5.3 #5) [R].
- BuildKit attestations: `sbom: true` and `provenance: mode=max` on every build.
- Signature: cosign v3 keyless on the index digest, as pvlt does (conventions.md D15) [R]; `sigstore/cosign-installer`
  v4.1.3 = `756fe2d284c7292c4e9b62c8a28f1e5629c59532` [C]. `actions/attest` v4.2.2 (GitHub attestations, verified with
  `gh attestation verify`) is an addition, not a replacement.
- Inside the image: `THIRD-PARTY-LICENSES.html` from `cargo-about`, and the dependency list embedded by `cargo-auditable`.

### 8.9 Publishing workflow

All action pins below were resolved with `git ls-remote` against the tags today and match [C]:

| Action | Tag | Commit |
|---|---|---|
| `actions/checkout` | v7.0.1 | `3d3c42e5aac5ba805825da76410c181273ba90b1` |
| `docker/setup-buildx-action` | v4.4.1 | `f87e5991a6d7451dcb8d9637bfbc97413f497069` |
| `docker/login-action` | v4.8.0 | `8aa5831fb8d48d8f76594c7ddde61ae58019f550` |
| `docker/metadata-action` | v6.2.0 | `dc802804100637a589fabce1cb79ff13a1411302` |
| `docker/build-push-action` | v7.4.0 | `c3c9e263c25d99ce0380d002d59b67737d91b0dc` |
| `actions/upload-artifact` | v7.0.2 | `cf430e030ddbb5b0abf93d22962f4752f3646cd9` |
| `actions/download-artifact` | v8.0.2 | `9000827ccba6bdab643e8b6fd33ac0654aef8333` |
| `sigstore/cosign-installer` | v4.1.3 | `756fe2d284c7292c4e9b62c8a28f1e5629c59532` |
| `actions/attest` (optional) | v4.2.2 | `1e69f48acb82d1966a394da916b4c1698aa569d6` |
| `Swatinem/rust-cache` (CI jobs) | v2.9.3 | `d1527c8f67ef9af357290475d4af4b0fab8f12e0` |
| `taiki-e/install-action` (CI tools) | v2.90.8 | `fe3acb53a98b62c772db35de75ce0e4595e7ca8c` |

```yaml
# .github/workflows/image.yml (sketch; needs a dry run on a pre-release tag)
name: image
on:
  push: { branches: [main], tags: ["v*"] }
  pull_request:
  schedule: [{ cron: "17 4 * * 1" }]   # weekly rebuild for Alpine and PostgreSQL security updates
permissions: {}
concurrency: { group: "image-${{ github.ref }}", cancel-in-progress: "${{ github.event_name == 'pull_request' }}" }
env: { IMAGE: ghcr.io/cartercole/kin }
jobs:
  build:
    strategy:
      fail-fast: false
      matrix:
        include: [{ arch: amd64, runner: ubuntu-24.04 }, { arch: arm64, runner: ubuntu-24.04-arm }]
    runs-on: ${{ matrix.runner }}
    permissions: { contents: read, packages: write }
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with: { persist-credentials: false }
      - uses: docker/setup-buildx-action@f87e5991a6d7451dcb8d9637bfbc97413f497069 # v4.4.1
      - uses: docker/login-action@8aa5831fb8d48d8f76594c7ddde61ae58019f550 # v4.8.0
        if: github.event_name != 'pull_request'
        with: { registry: ghcr.io, username: "${{ github.actor }}", password: "${{ secrets.GITHUB_TOKEN }}" }
      - id: meta
        uses: docker/metadata-action@dc802804100637a589fabce1cb79ff13a1411302 # v6.2.0
        with: { images: "${{ env.IMAGE }}" }
      # Both targets share the builder stages, so the workspace compiles once per architecture.
      - id: slim
        uses: docker/build-push-action@c3c9e263c25d99ce0380d002d59b67737d91b0dc # v7.4.0
        with:
          target: slim
          platforms: linux/${{ matrix.arch }}
          labels: ${{ steps.meta.outputs.labels }}
          build-args: |
            KIN_VERSION=${{ steps.meta.outputs.version }}
            KIN_REVISION=${{ github.sha }}
          provenance: mode=max
          sbom: true
          cache-from: type=registry,ref=${{ env.IMAGE }}-buildcache:${{ matrix.arch }}
          cache-to: ${{ github.event_name != 'pull_request' && format('type=registry,ref={0}-buildcache:{1},mode=max', env.IMAGE, matrix.arch) || '' }}
          outputs: type=image,name=${{ env.IMAGE }},push-by-digest=true,name-canonical=true,push=${{ github.event_name != 'pull_request' }}
      - id: aio
        uses: docker/build-push-action@c3c9e263c25d99ce0380d002d59b67737d91b0dc # v7.4.0
        with:
          target: aio
          platforms: linux/${{ matrix.arch }}
          labels: ${{ steps.meta.outputs.labels }}
          build-args: |
            KIN_VERSION=${{ steps.meta.outputs.version }}
            KIN_REVISION=${{ github.sha }}
          provenance: mode=max
          sbom: true
          cache-from: type=registry,ref=${{ env.IMAGE }}-buildcache:${{ matrix.arch }}
          outputs: type=image,name=${{ env.IMAGE }},push-by-digest=true,name-canonical=true,push=${{ github.event_name != 'pull_request' }}
      - name: Export digests
        if: github.event_name != 'pull_request'
        env: { SLIM: "${{ steps.slim.outputs.digest }}", AIO: "${{ steps.aio.outputs.digest }}" }
        run: |
          mkdir -p "$RUNNER_TEMP/digests/slim" "$RUNNER_TEMP/digests/aio"
          touch "$RUNNER_TEMP/digests/slim/${SLIM#sha256:}" "$RUNNER_TEMP/digests/aio/${AIO#sha256:}"
      - uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2
        if: github.event_name != 'pull_request'
        with: { name: "digests-${{ matrix.arch }}", path: "${{ runner.temp }}/digests", if-no-files-found: error, retention-days: 1 }
  publish:
    if: github.event_name != 'pull_request'
    needs: build
    runs-on: ubuntu-24.04
    permissions: { contents: read, packages: write, id-token: write }
    strategy:
      matrix:
        include: [{ variant: aio, suffix: "" }, { variant: slim, suffix: "-slim" }]
    steps:
      - uses: actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333 # v8.0.2
        with: { path: "${{ runner.temp }}/digests", pattern: "digests-*", merge-multiple: true }
      - uses: docker/setup-buildx-action@f87e5991a6d7451dcb8d9637bfbc97413f497069 # v4.4.1
      - uses: docker/login-action@8aa5831fb8d48d8f76594c7ddde61ae58019f550 # v4.8.0
        with: { registry: ghcr.io, username: "${{ github.actor }}", password: "${{ secrets.GITHUB_TOKEN }}" }
      - id: meta
        uses: docker/metadata-action@dc802804100637a589fabce1cb79ff13a1411302 # v6.2.0
        env: { DOCKER_METADATA_ANNOTATIONS_LEVELS: index }
        with:
          images: ${{ env.IMAGE }}
          flavor: |
            latest=auto
            suffix=${{ matrix.suffix }},onlatest=true
          tags: |
            type=semver,pattern={{version}}
            type=semver,pattern={{major}}.{{minor}}
            type=semver,pattern={{major}},enable=${{ !startsWith(github.ref, 'refs/tags/v0.') }}
            type=edge,branch=main
            type=schedule,pattern=nightly
            type=sha,format=long,prefix=sha-
      - id: manifest
        working-directory: ${{ runner.temp }}/digests/${{ matrix.variant }}
        run: |
          args=()
          while IFS= read -r t; do args+=(-t "$t"); done < <(jq -r '.tags[]' <<< "$DOCKER_METADATA_OUTPUT_JSON")
          while IFS= read -r a; do args+=(--annotation "$a"); done < <(jq -r '.annotations[]' <<< "$DOCKER_METADATA_OUTPUT_JSON")
          for d in *; do args+=("$IMAGE@sha256:$d"); done
          docker buildx imagetools create "${args[@]}"
          first=$(jq -r '.tags[0]' <<< "$DOCKER_METADATA_OUTPUT_JSON")
          echo "digest=$(docker buildx imagetools inspect "$first" --format '{{json .Manifest}}' | jq -r .digest)" >> "$GITHUB_OUTPUT"
      - uses: sigstore/cosign-installer@756fe2d284c7292c4e9b62c8a28f1e5629c59532 # v4.1.3
      - name: Sign the index (keyless)
        env: { DIGEST: "${{ steps.manifest.outputs.digest }}" }
        run: cosign sign --yes "${IMAGE}@${DIGEST}"
```

The file parses as YAML [C]; it was not run (it needs a repository and GHCR). A release tag must also wait for CI
(`needs: ci` through `workflow_call`, as pvlt does; conventions.md §6.1) [R]; omitted above for length.

### 8.10 Tags

| Tag | Moves on | Example |
|---|---|---|
| `X.Y.Z`, `X.Y` | release tag | `1.4.2`, `1.4` (and `1.4.2-slim`, `1.4-slim`) |
| `X` | release tag, from 1.0 on (disabled for `v0.*`) | `1`, `1-slim`: the tag product.md's demo command uses [R] |
| `latest` / `latest-slim` | non-prerelease release tags only (`latest=auto`; a `v1.0.0-rc.1` does not move it) | conventions.md §5.3 #8 [R] |
| `edge` | every push to `main` | |
| `nightly` | the weekly scheduled rebuild (base and PostgreSQL patches) | |
| `sha-<40 hex>` | every build | immutable reference |

### 8.11 Compose and Helm

```yaml
# compose.yaml: Kin (slim image) + PostgreSQL 18 on one machine. `docker compose --profile s3 up -d` adds a bucket.
name: kin
services:
  secrets:                       # one shot: writes random credentials into the volume if they are missing
    image: ghcr.io/cartercole/kin:${KIN_TAG:-1}-slim
    command: ["demo-secrets", "/run/kin-secrets"]
    volumes: ["secrets:/run/kin-secrets"]
  postgres:
    image: postgres:18-alpine
    restart: unless-stopped
    depends_on: { secrets: { condition: service_completed_successfully } }
    environment:
      POSTGRES_USER: kin
      POSTGRES_DB: kin
      POSTGRES_PASSWORD_FILE: /run/kin-secrets/postgres_password
      POSTGRES_INITDB_ARGS: --locale-provider=builtin --builtin-locale=C.UTF-8 --data-checksums
    # 18 and later keep their data under /var/lib/postgresql (17 and earlier: /var/lib/postgresql/data).
    volumes: ["pgdata:/var/lib/postgresql", "secrets:/run/kin-secrets:ro"]
    healthcheck: { test: ["CMD-SHELL", "pg_isready -U kin -d kin"], interval: 5s, timeout: 3s, retries: 20 }
  kin:
    image: ghcr.io/cartercole/kin:${KIN_TAG:-1}-slim
    restart: unless-stopped
    depends_on: { postgres: { condition: service_healthy } }
    environment:
      KIN_PUBLIC_URL: ${KIN_PUBLIC_URL:-http://localhost:8080}
      KIN_DATABASE_URL: postgres://kin@postgres/kin
      KIN_DATABASE_PASSWORD_FILE: /run/kin-secrets/postgres_password
      KIN_PLAINTEXT_LISTENER: "true"
    ports:
      - "${KIN_BIND:-127.0.0.1}:8080:8080"   # loopback unless a TLS proxy or KIN_TLS_* is configured
      - "25:2525"
      - "465:4465"
    volumes: ["kin-data:/var/lib/kin", "secrets:/run/kin-secrets:ro"]
    read_only: true
    tmpfs: [/tmp]
    cap_drop: [ALL]
    security_opt: ["no-new-privileges:true"]
    stop_grace_period: 30s
    healthcheck: { test: ["CMD", "/usr/local/bin/kin", "healthcheck"], interval: 10s, timeout: 3s, retries: 12 }
  s3:
    image: rustfs/rustfs:1.0.6
    profiles: ["s3"]
    command: ["/data"]
    volumes: ["s3data:/data"]
volumes: { pgdata: {}, kin-data: {}, secrets: {}, s3data: {} }
```

`docker compose config -q` accepts the file [C]; nothing was pulled or started (the Kin images do not exist yet). The
secrets service follows conventions.md D11 and the loopback default D8 [R]; the hardening lines are new. The embedded
Kith hub is the default (kith.md decision 1); a separate Kith service (conventions.md D17) stays the owner's choice [R].

Helm (sketch [A]): a chart published as an OCI artifact next to the image; one `Deployment` of the `slim` image;
Postgres external (managed, or an operator such as CloudNativePG); `Service` ports 25→2525, 465→4465, 587→5587, 443→8443,
80→8080; pod `securityContext` `runAsNonRoot: true`, `runAsUser: 65532`, `fsGroup: 65532`, `seccompProfile:
RuntimeDefault`; container `readOnlyRootFilesystem: true`, `allowPrivilegeEscalation: false`, `capabilities.drop: [ALL]`;
probes `kin healthcheck` (liveness) and `/readyz` (readiness); secrets from `Secret` objects mounted as `KIN_*_FILE`.
Current tool versions: Helm v4.3.2, `azure/setup-helm` v5.1.0, `helm/chart-releaser-action` v1.9.0 [V release tags].

### 8.12 The zero-configuration problem

Requirement (product.md §3.2) [R]: one command, no configuration, nothing downloaded at first start, PostgreSQL inside the
container for the demo; Compose with a separate database for real use.

| Option | How | Image cost | First start | Maintenance | Verdict |
|---|---|---|---|---|---|
| **(a) Bundle PostgreSQL in the image, started by Kin when no database URL is set** | `aio` target above | +42.8 MB installed / +17.3 MB download on Alpine [C] | `initdb` 2.0 s, start 0.12 s (arm64) [C] | One `apk` line; the weekly rebuild picks up minor releases; a major upgrade (18 → 19) needs `pg_upgrade` with both majors' binaries (Alpine ships `postgresql17` and `postgresql18` side by side today [V APKINDEX]) or a dump and restore, run by `kin` on start when `PG_VERSION` differs | **Pick** |
| (b) `postgresql_embedded` 0.22.0 | Kin downloads theseus-rs PostgreSQL at run time, or embeds it with `bundled` | Run-time mode: 0 in the image but a 40 MB download at first start, which product.md forbids. `bundled`: about 40 MB (gnu) or 102 MB (musl) inside the binary, unpacked on first start [V] | Download or unpack, then `initdb` | A third-party build of PostgreSQL in the supply chain; versions arrive when theseus publishes them (18.7.0 on 2026-11-12, 19.0.0 today) [V]; licence `(Apache-2.0 OR MIT) AND PostgreSQL` needs a policy exception | Loses to (a): same database, bigger, less transparent |
| (c) PGlite or another embedded engine | PGlite is a TypeScript/WASM package; Oliphaunt 0.3.2 (`pglite-oxide` successor) embeds PostgreSQL 18 natively | Small | Fast | Embedded handles are one session; Oliphaunt's native server mode accepts drivers but the crate is young (0.3.2, released 2026-10-07) [V] | Loses: Kin's pool, workers and LISTEN need many sessions; too young |
| (d) SQLite as a second backend | `sqlx` `sqlite` | Smallest | Instant | Every query, migration and test twice; no `SKIP LOCKED`, no `LISTEN`/`NOTIFY`, different JSON and full-text functions; one `links = "sqlite3"` per workspace with Kith (§4.30) | Loses: permanent double maintenance for a demo |
| (e) Compose file only | `slim` + `postgres:18` | 0 | `docker compose up` | Lowest | Loses as the only path (no `docker run`); it **is** the production path |

Costs of (a), stated plainly: about 50 MB more in the default image than in `slim`; a PostgreSQL major-upgrade routine
that Kin must own for `aio` users; and a database inside the application container, which product.md calls right for the
demo and wrong for someone's mail [R]. Hence `aio` prints a banner when it runs its own database, and the documentation
points real installs at Compose or Helm with `slim`.

---

## 9. Local environment

Found here [C]: rustc/cargo **1.96.0** (2026-05-25) as the default `stable`, with targets `aarch64-apple-darwin`,
`aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`, `wasm32-unknown-unknown`; a
**1.100.0** toolchain (rustc 2026-11-09) with only the `aarch64-apple-darwin` standard library (no wasm32 target, as
client.md §1.1 also found [R]); nightly 1.101.0 (2026-10-02); `wasm-bindgen` CLI 0.2.127 (current 0.2.130); `zig`
0.15.1; Docker Engine 29.8.2 on OrbStack with buildx 0.37.2 (latest release 0.39.1). Not installed: `cargo-nextest`,
`cargo-deny` (this run used a copy in `$E/tools/bin`), `cargo-llvm-cov`, `cargo-insta`, `cargo-fuzz`, `wasm-opt`, `trunk`,
`wasm-pack`, `sqlx-cli`, `psql`, `cross`, `cargo-zigbuild`. Stable Rust is 1.100.0 (2026-11-12) (conventions.md §1.3)
[R].

| Install | Why |
|---|---|
| `rust-toolchain.toml` with `channel = "1.100.0"`, `components = ["clippy", "rustfmt", "llvm-tools-preview"]`, `targets = ["wasm32-unknown-unknown"]` | The local default cannot build `mail-parser` 1.0.1 or `wasmtime` 51; pinning makes every machine and CI agree |
| `cargo-nextest`, `cargo-deny` 0.22.0, `cargo-llvm-cov`, `cargo-insta` | The gates in §7 |
| `cargo-fuzz` (with the existing nightly) | Fuzz targets |
| `wasm-opt` (binaryen) and either `wasm-bindgen-cli` 0.2.130 or client.md's xtask that links `wasm-bindgen-cli-support` | Client build; client.md D3 [R] |
| Optional: `cargo-hack`, `cargo-about`, `cargo-auditable`, `psql` (Homebrew `libpq`) | Feature matrix, licence notices, debugging |

Not needed: `trunk` (optional dev server only, client.md D3), `wasm-pack`, `cross`, `cargo-zigbuild` (native CI runners),
`cargo-chef` (inside Docker only), `sqlx-cli` (no `query!` macros), `cargo-audit` and `cargo-machete` (covered by
`cargo-deny` and cargo's own lint), Docker Desktop (OrbStack provides the engine).

---

## 10. Proposed workspace dependencies and licence policy

### 10.1 Dependency table

Every non-adapter row is in `$E/probe2/server/Cargo.toml` (copied to `$E/data/probe2_server_Cargo.toml`, reproduced in
Appendix B), which resolves and type-checks with rustc 1.100.0 and passes the policy in §10.2 together with the Kith mirror
and the client subset [C]. Scope: **core** = `kin-format`/`kin-core`, shared with the WASM client; **server** =
`kin-server`; **client** = `kin-web` (client.md's picks, licence-checked only); **feature** = optional cargo feature of
`kin-server`, off by default; **dev** = tests and benchmarks.

| Crate | Version | Features | Licence | Purpose | Scope |
|---|---|---|---|---|---|
| `kith-core`, `kith-hub` | git `rev = "ff34a0039ca7279b090c7c208d262da977f8bb46"` (v0.3.0) | hub behind feature `embedded-hub` (default on) | Apache-2.0 | Identity, tokens, Cedar engine, embedded OIDC hub (kith.md §1.2) [R] | server |
| `cedar-policy` | =4.13.0 | default | Apache-2.0 | Policy evaluation; exactly Kith's version | server |
| `tokio` | 1.54.1 | `rt-multi-thread, macros, net, io-util, time, sync, signal, fs` (no default) | MIT | Runtime | server |
| `tokio-util` | 0.7.20 | `codec, io, rt` | MIT | Framing for SMTP and streams | server |
| `tokio-stream` | 0.1.19 | `sync` | MIT | Push streams | server |
| `futures-util` | 0.3.34 | default | MIT OR Apache-2.0 | Stream combinators | server, core |
| `bytes` | 1.12.2 | default | MIT | Buffers | server |
| `axum` | 0.8.9 | `http1, http2, json, query, form, tokio, ws, macros, matched-path, original-uri` (no default) | MIT | HTTP, JMAP, WebSocket, SSE | server |
| `tower` | 0.5.3 | `util, timeout, limit, load-shed` | MIT | Middleware | server |
| `tower-http` | 0.7.1 | `trace, cors, compression-zstd, compression-gzip, compression-br, limit, request-id, timeout, set-header, sensitive-headers, catch-panic, fs` | MIT | HTTP middleware, static files | server |
| `hyper` | 1.12.0 | `server, http1, http2` | MIT | Own accept loop | server |
| `hyper-util` | 0.1.21 | `server-auto, server-graceful, tokio` | MIT | Graceful shutdown, auto HTTP version | server |
| `http`, `http-body-util` | 1.5.0, 0.1.5 | default | MIT OR Apache-2.0, MIT | Types | server |
| `rustls` | 0.23.46 | default (`aws_lc_rs`) | Apache-2.0 OR ISC OR MIT | TLS for HTTPS, SMTP STARTTLS and implicit TLS | server |
| `tokio-rustls` | 0.26.6 | default | MIT OR Apache-2.0 | Async TLS | server |
| `rustls-pki-types` | 1.16.0 | default | MIT OR Apache-2.0 | Certificate types | server |
| `rustls-platform-verifier` | 0.7.1 | default | MIT OR Apache-2.0 | System trust roots | server |
| `instant-acme` | 0.8.5 | default | Apache-2.0 | ACME with ARI | server |
| `rcgen` | 0.14.10 | `crypto, pem, aws_lc_rs` (no default) | MIT OR Apache-2.0 | Keys and CSRs | server |
| `x509-parser` | 0.18.1 | default | MIT OR Apache-2.0 | Certificate checks in the domain setup check | server |
| `hickory-resolver` | 0.26.3 | `tokio, system-config, dnssec-aws-lc-rs, tls-aws-lc-rs, rustls-platform-verifier` (no default) | MIT OR Apache-2.0 | DNS, DNSSEC, TLSA, MX | server |
| `reqwest` | 0.13.5 | `rustls, http2, json, stream` (no default) | MIT OR Apache-2.0 | Outbound HTTP (MTA-STS, JWKS, image proxy) | server |
| `mail-parser` | 1.0.1 | `full_encoding, serde` | Apache-2.0 OR MIT | MIME parsing | server |
| `mail-builder` | 2.0.1 | default | Apache-2.0 OR MIT | Message building, DSNs | server |
| `mail-auth` | 0.15.1 | default + `arc` | Apache-2.0 OR MIT | SPF, DKIM, DMARC, ARC | server |
| `smtp-proto` | 0.2.5 | default | Apache-2.0 OR MIT | SMTP grammar | server |
| `ammonia` | 4.2.5 | default | MIT OR Apache-2.0 | HTML sanitizer (pulls MPL-2.0 `cssparser`) | server, client |
| `lol_html` | 3.0.3 | default | BSD-3-Clause | Streaming rewriter for remote-content URLs (pulls MPL-2.0 `cssparser`, `selectors`) | server |
| `html2text` | 0.17.4 | default | MIT | Text parts, search text | server |
| `idna`, `psl` | 1.1.0, 2.1.261 | default | MIT OR Apache-2.0, MIT/Apache-2.0 | Domain handling | server |
| `proxy-header` | 0.1.3 | `tokio` | MIT | PROXY protocol v2 (mail.md §9.2) | server |
| `quick-xml` | 0.42.0 | `serialize` | MIT | DMARC reports, later WebDAV | server |
| `sqlx` | 0.9.1 | `runtime-tokio, tls-rustls-aws-lc-rs, postgres, macros, migrate, json, uuid` (no default) | MIT OR Apache-2.0 | Postgres pool, queries, migrations, LISTEN/NOTIFY | server |
| `jiff-sqlx` | 1.0.0 | `postgres` | Unlicense OR MIT | `timestamptz` mapping | server |
| `object_store` | 0.14.2 | `aws, azure` (no default) | MIT/Apache-2.0 | Buckets, conditional writes, multipart, presign | server |
| `sha2` | 0.11.1 | default | MIT OR Apache-2.0 | SHA-256 | core |
| `cid` | 0.11.3 | `serde` | MIT | CIDv1 | core |
| `multihash`, `multihash-codetable` | 0.19.5, 0.2.2 | codetable: `std, sha2` (no default) | MIT | Multihash | core |
| `multibase` | 0.9.3 | default | MIT | base32 text form | core |
| `ipld-core` | 0.4.3 | default | MIT OR Apache-2.0 | IPLD data model | core |
| `serde_ipld_dagcbor` | 0.7.0 | default | MIT/Apache-2.0 | Canonical stored records | core |
| `zstd` | 0.14.4 | default | BSD-3-Clause | Blob compression | server |
| `serde` | 1.0.229 | `derive` | MIT OR Apache-2.0 | Serialization | core |
| `serde_json` | 1.0.154 | `raw_value` | MIT OR Apache-2.0 | JMAP wire format | core |
| `clap` | 4.6.9 | `derive, env` | MIT OR Apache-2.0 | Subcommands | server |
| `tracing`, `tracing-subscriber` | 0.1.44, 0.3.23 | subscriber: `env-filter, json` | MIT | Logs | server |
| `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp`, `tracing-opentelemetry` | 0.33.1, 0.33.1, 0.33.1, 0.34.0 | sdk `rt-tokio`; otlp `http-proto, reqwest-client, trace, metrics` (no default) | Apache-2.0; MIT | Traces and metrics export | feature `otel` |
| `metrics`, `metrics-exporter-prometheus` | 0.24.6, 0.18.3 | exporter no default | MIT; MIT AND Apache-2.0 | `/metrics` | server |
| `governor` | 0.10.4 | default | MIT | Rate limits | server |
| `uuid` | 1.29.3 | `v7, serde` | Apache-2.0 OR MIT | Row ids | core |
| `jiff` | 1.0.2 | `serde` (client adds `js`) | Unlicense OR MIT | Time and zones | core |
| `calcard` | =0.3.14 | default | Apache-2.0 OR MIT | iCalendar/vCard/JSCalendar/JSContact | server |
| `image` | 0.25.10 | `jpeg, png, webp, gif` (no default) | MIT OR Apache-2.0 | Thumbnails, image proxy re-encoding | server |
| `fast_image_resize` | 6.2.0 | default | MIT OR Apache-2.0 | Resizing | server |
| `infer`, `mime_guess` | 0.22.0, 2.0.5 | default | MIT | Content type | server |
| `hayro` | 0.9.0 | default | Apache-2.0 OR MIT | PDF thumbnails | server |
| `pdf-extract` | 0.12.1 | default | MIT | PDF text | server |
| `clamav-client` | 2.3.0 | `tokio` | MIT | Virus-scan hook | server |
| `wasmtime`, `wasmtime-wasi` | 51.0.0 | `runtime, cranelift, std, anyhow, async, component-model, pooling-allocator` (no default); wasi `p2` | Apache-2.0 WITH LLVM-exception | Plugin host | feature `plugins` |
| `utoipa`, `utoipa-axum` | 6.0.0, 0.3.0 | default | MIT OR Apache-2.0 | OpenAPI for the REST surface | server |
| `schemars` | 1.2.3 | default | MIT | JSON Schema (MCP tools, OpenAPI) | server |
| `rmcp` | 3.11.0 | `server, transport-streamable-http-server, macros, schemars` | Apache-2.0 | MCP server | server |
| `thiserror` | 2.0.21 | default | MIT OR Apache-2.0 | Error enums | core |
| `anyhow` | 1.0.104 | default | MIT OR Apache-2.0 | `main` only | server |
| `base64`, `url`, `regex` | 0.23.1, 2.5.9, 1.13.2 | default | MIT OR Apache-2.0 | Utilities | core |
| `zeroize`, `subtle`, `secrecy` | 1.9.2, 2.6.1, 0.10.3 | default | Apache-2.0 OR MIT, BSD-3-Clause, Apache-2.0 OR MIT | Secret hygiene | core |
| `getrandom` | 0.4.3 | default (client: `wasm_js`) | MIT OR Apache-2.0 | Randomness (conventions.md §1.4) | core |
| `moka` | 0.12.16 | `future` | (MIT OR Apache-2.0) AND Apache-2.0 | In-process caches | server |
| `tikv-jemallocator` | 0.7.0 | default | MIT/Apache-2.0 | Global allocator on musl | server |
| `rust-embed` | 8.14.0 | default | MIT | Embedded web client and manifests | server |
| `async-graphql` + `async-graphql-axum` **or** `juniper` + `juniper_axum` | 7.2.1 / 0.18.0 + 0.4.0 | `dataloader, tracing` (no default) / default | MIT OR Apache-2.0 / BSD-2-Clause | GraphQL (R19; api.md decides) | feature `graphql` |
| `async-nats` | 0.53.0 | `aws-lc-rs, jetstream, server_2_12` (no default) | Apache-2.0 | Backplane adapter | feature `bus-nats` |
| `lapin` | 4.13.0 | `rustls--aws_lc_rs, rustls-platform-verifier, tokio` (no default) | MIT | AMQP 0.9.1 adapter | feature `bus-amqp` |
| `aws-config`, `aws-sdk-sqs`, `aws-sdk-sns`, `aws-sdk-apigatewaymanagement` | 1.13.3, 1.122.0, 1.124.0, 1.123.0 | `default-https-client, rt-tokio` (no default; never `rustls`) | Apache-2.0 | AWS backplane, API Gateway WebSockets | feature `bus-aws` |
| `azure_messaging_eventhubs` or `fe2o3-amqp` | 0.16.0 / 0.18.4 | default / `rustls` | MIT / MIT/Apache-2.0 | Azure backplane (realtime.md decides) | feature `bus-azure` |
| `redis` | 1.8.2 | `tokio-comp, streams` (no default) | BSD-3-Clause | Valkey/Redis backplane | feature `bus-redis` |
| `lambda_runtime`, `lambda_http` | 1.5.0, 1.3.2 | http: `apigw_http, apigw_websockets, tracing` (no default) | Apache-2.0 | Serverless mode (R20) | feature `lambda` |
| `yrs` | 0.28.2 | default | MIT | CRDT (owner decision) | client; server feature `crdt-compaction` |
| `leptos` | 0.8.23 | `csr` | MIT | UI (client.md D1) | client |
| `wasm-bindgen`, `js-sys`, `web-sys` | 0.2.130, 0.3, 0.3 | per client.md | MIT OR Apache-2.0 | WASM bindings | client |
| `fluent-bundle` | 0.16.0 | default | Apache-2.0 OR MIT | Messages (client.md D13) | client |
| `proptest`, `insta`, `criterion`, `rstest`, `arbitrary`, `wiremock` | 1.12.0, 1.49.0, 0.8.2, 0.29.0, 1.5.0, 0.6.5 | insta `json, redactions`; arbitrary `derive` | MIT OR Apache-2.0, Apache-2.0, Apache-2.0 OR MIT, MIT OR Apache-2.0, MIT OR Apache-2.0, MIT/Apache-2.0 | Tests and benchmarks | dev |
| `s3s`, `s3s-fs` | 0.17.0 | default | Apache-2.0 | In-process S3 for tests | dev |

Not in the table on purpose: `blake3`, `bincode`, `minicbor`, `ciborium`, `config`/`figment`, `time` and `chrono` as direct
dependencies (both arrive transitively), `tantivy` (later), `mail-send` (reference), `sieve-rs` (AGPL), `josekit`
(OpenSSL), `tree_magic_mini`, `git2`, `loro`/`automerge` (owner picked `yrs`).

Workspace header:

```toml
[workspace]
resolver = "3"
members = ["crates/*"]

[workspace.package]
edition = "2024"
rust-version = "1.98"          # highest direct-dependency MSRV (mail-parser 1.0.1); members inherit it
license = "Apache-2.0"

[profile.release]
lto = "thin"
codegen-units = 16
strip = "symbols"
panic = "unwind"               # keep unwinding: one panicking request must not take the server down

# Kith's own workspace sets these; profile overrides do not reach dependents (kith.md §1.2).
[profile.dev.package.num-bigint-dig]
opt-level = 3
[profile.dev.package.rsa]
opt-level = 3
```

### 10.2 `deny.toml`

Validated with cargo-deny 0.22.0 against `$E/probe2` (server, Kith mirror, client subset, adapters) on 2026-11-22: with
the adapters excluded, `advisories ok, bans ok, licenses ok, sources ok`; with them, the only errors are the intended ban
of `libgit2-sys` (through `git2`) and the MPL-2.0+ `imbl` and `imbl-sized-chunks` that only `loro` brings [C; the file
below is `$E/data/kin_deny.toml`, run as `$E/probe2/deny.toml`]. Licences actually present in that graph (each crate's
whole expression, so `OR` alternatives included): Apache-2.0 (717 crates), MIT (888), Apache-2.0 WITH LLVM-exception
(41), BSD-3-Clause (25), Unicode-3.0 (21), Zlib (19), BSD-2-Clause (17), Unlicense (16), ISC (14), MPL-2.0 (6),
CC0-1.0 (4), MIT-0 (4), BSL-1.0 (3), CDLA-Permissive-2.0 (2), MPL-2.0+ (2), 0BSD (1), GPL-2.0-only (1: `self_cell`,
"Apache-2.0 OR GPL-2.0-only", satisfied by Apache-2.0) [C `$E/data/probe2_licenses.tsv`].

```toml
# cargo-deny 0.22 policy for Kin (Apache-2.0).
[graph]
targets = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "aarch64-apple-darwin",
    "wasm32-unknown-unknown",
]
all-features = false          # CI runs the check a second time with --all-features

[advisories]
yanked = "deny"
unmaintained = "workspace"
unsound = "workspace"
ignore = [
    # Each entry: what, why it does not apply, when it goes away.
    { id = "RUSTSEC-2023-0071", reason = "rsa 0.9 via kith-core; Kin's hub client uses EdDSA ID tokens, so the hub never RSA-signs for Kin. Exit: Kith on rsa >= 0.10" },
    { id = "RUSTSEC-2026-0387", reason = "crypto-bigint 0.5 via kith-core (p256/k256 0.13); no fix on the 0.5 line. Exit: Kith on the 0.14 RustCrypto generation" },
    { id = "RUSTSEC-2026-0459", reason = "SQLite < 3.54 bundled by kith-hub (rusqlite 0.40); the hub opens only files it created in its own data directory. Exit: Kith on rusqlite >= 0.41" },
]

[licenses]
include-dev = true
confidence-threshold = 0.93
allow = [
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "MIT",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "Unicode-3.0",
    "CDLA-Permissive-2.0",    # webpki-roots, webpki-root-certs (Mozilla root list)
    "CC0-1.0",                # base16 (leptos); the other CC0 crates are CC0 OR Apache
]
exceptions = [
    # MPL-2.0 is file-level copyleft: allowed only for these crates, unmodified, never vendored or patched in-tree.
    { allow = ["MPL-2.0"], crate = "cssparser" },          # ammonia 4.2, lol_html 3.0
    { allow = ["MPL-2.0"], crate = "cssparser-macros" },
    { allow = ["MPL-2.0"], crate = "dtoa-short" },
    { allow = ["MPL-2.0"], crate = "selectors" },          # lol_html 3.0
    { allow = ["MPL-2.0"], crate = "colored" },            # s3s-fs test helper, dev only
    { allow = ["BSL-1.0"], crate = "xxhash-rust" },        # leptos server_fn macros
    # Add only if loro is ever adopted: { allow = ["MPL-2.0"], crate = "imbl" }, { … "imbl-sized-chunks" }
]

[licenses.private]
ignore = true

[bans]
multiple-versions = "warn"
wildcards = "deny"
allow-wildcard-paths = true
deny = [
    # One TLS stack.
    { crate = "openssl", use-instead = "rustls" },
    { crate = "openssl-sys", use-instead = "rustls" },
    { crate = "native-tls", use-instead = "rustls" },
    # Copyleft or source-available code that must not arrive transitively.
    { crate = "sieve-rs", reason = "AGPL-3.0-only" },
    { crate = "melib", reason = "EUPL-1.2 OR GPL-3.0-or-later" },
    { crate = "eml-codec", reason = "GPL-3.0-or-later" },
    { crate = "viaspf", reason = "GPL-3.0-or-later" },
    { crate = "viadkim", reason = "GPL-3.0-or-later" },
    { crate = "vsmtp", reason = "GPL-3.0-only" },
    { crate = "mupdf", reason = "AGPL-3.0" },
    { crate = "mupdf-sys", reason = "AGPL-3.0" },
    { crate = "clamav-rs", reason = "GPL-2.0, links libclamav" },
    { crate = "tree_magic_db", reason = "GPL shared-mime-info data behind tree_magic_mini's with-gpl-data feature" },
    { crate = "libgit2-sys", reason = "bundles libgit2 (GPL-2.0 with a linking exception) under a permissive crate licence; use gix" },
    # Unmaintained: 3.0.0 is a tombstone (RUSTSEC-2025-0141).
    { crate = "bincode", use-instead = "serde_ipld_dagcbor, postcard or wincode" },
]

[sources]
unknown-registry = "deny"
unknown-git = "deny"
allow-registry = ["https://github.com/rust-lang/crates.io-index"]
allow-git = ["https://github.com/CarterCole/kith"]   # kith-core, kith-hub (not on crates.io)
```

Differences from pvlt's list (conventions.md §6.2) [R], each deliberate: `MPL-2.0` moves from the global list to named
crates; `OpenSSL` is dropped (nothing in the graph needs it: `ring` 0.17 is `Apache-2.0 AND ISC`); `BSL-1.0` is added for
one crate only. Copyleft and source-available licences that appear nowhere in the allow list and so fail by default:
GPL, LGPL, AGPL, EUPL, MPL (outside the exceptions), SSPL, BUSL, Elastic, the Stalwart Enterprise License
(`LicenseRef-SEL`), BlueOak-1.0.0, PostgreSQL (add `postgresql_embedded` by name only if §8.12 (b) is ever chosen).

---

## 11. Risks and open questions

### 11.1 Risks

| # | Risk | Effect | Mitigation |
|---|---|---|---|
| 1 | Stalwart Labs freezes or relicenses more libraries (`mail-parser`, `mail-auth`, `mail-builder`), as it did with `calcard`, `sieve`, `jmap-tools` in October 2026 | Kin must maintain forks of parsers it relies on | Exact pins; a `vendor/` fork ready from the last permissive tag; watch the four repositories |
| 2 | `calcard` 0.3.14 frozen on `mail-parser` 0.11 and `mail-builder` 1.0 | Duplicate crates; fixes not backported | Fork by the calendar milestone (product.md M5) and move it onto `mail-parser` 1.x |
| 3 | Kith 0.3.0's dependencies (reqwest 0.12, RustCrypto 0.13 line, rusqlite 0.40) | Three advisories ignored, a second TLS stack, the `links` conflict with the client | Requests to Kith: rusqlite ≥ 0.41, reqwest 0.13, the RustCrypto upgrade (kith.md R20) [R] |
| 4 | musl is Tier 3 for wasmtime; Kith tests glibc only | A trap-handling or resolver bug seen only in production images | CI runs the suites inside the built images on both architectures; a glibc build target stays in the Dockerfile |
| 5 | `async-graphql` has stalled (no release since 2026-01-20) | R19 built on an unmaintained core | api.md should weigh `juniper` 0.18 (active, BSD-2-Clause) |
| 6 | `rustls` 0.24 moves providers into separate crates | A coordinated upgrade across `reqwest`, `sqlx`, `hickory`, `mail-auth` | Wait until the stack moves together; one `CryptoProvider` installed in `main` already |
| 7 | MSRV pressure (sqlx 1.94, AWS SDK 1.94.1, s3s 1.96, wasmtime 1.97, mail-parser 1.98; `cargo-binstall` already 1.100) | Toolchain updates every six weeks | Pin the toolchain; bump it on a schedule; MSRV job in CI |
| 8 | Two copies of AWS-LC until `mail-auth` 0.16 ships | Build time | Accept; drop when 0.16 is out |
| 9 | PostgreSQL major upgrades inside `aio` | A demo volume that will not start after an image upgrade | `kin` checks `PG_VERSION` and runs `pg_upgrade` or refuses with instructions; `aio` documented as demo and small installs |
| 10 | Dual rustls providers in the embedded-hub binary | A panic at the first TLS handshake if no provider is installed [M] | `install_default()` first thing in `main`; a test that starts the server with the hub feature |
| 11 | 594 to 659 crates in the server binary | Supply-chain exposure | `cargo-deny` gate, `cargo-auditable`, Dependabot for cargo, `--locked` everywhere |

### 11.2 Questions only the owner can answer

1. Embed the Kith hub in Kin's binary for the one-container trial (kith.md decision 1), or publish a Kith image and add it
   to Compose (conventions.md D17)? This report assumed the former, as kith.md recommends.
2. Accept MPL-2.0 for the four CSS crates behind `ammonia` and `lol_html`? Unmodified use is compatible with Apache-2.0,
   but it is the only weak copyleft in the server.
3. Accept static musl (with CI on the shipped artifacts) over glibc, against conventions.md D4?
4. Should the bare major tag (`kin:1`) be the play image (`aio`, chosen here, as product.md's demo command implies) or the
   production image (`slim`)?
5. GHCR only, or a Docker Hub mirror too (needs an account and a token; conventions.md D1)?

### 11.3 Needs more research

- Build the real workspace with the Dockerfile once it exists: image sizes, start-up time, memory with jemalloc against
  musl's allocator.
- Run the wasmtime component tests on `aarch64-unknown-linux-musl` under load.
- Confirm the dual-provider rustls behaviour in a binary that embeds the hub.
- Whether `rusqlite` 0.40 works with `sqlite-wasm-rs` 0.5.5 at run time (it resolves; it was not run).
- `async-graphql` versus `juniper` on Kin's schema (api.md).

---

## 12. Sources

Fetched or read in this research run (local copies under `$E/data`):

- crates.io API: `https://crates.io/api/v1/crates/<name>` for every crate in Appendix A (`$E/data/crates/*.json`), and
  `https://crates.io/api/v1/crates/<name>/<version>/dependencies` for `async-graphql-axum` 7.2.1, `async-graphql` 7.2.1,
  `juniper_axum` 0.4.0, `lambda_http` 1.3.2, `loro` 1.18.0, `automerge` 0.12.0, `yrs` 0.28.2, `serde_ipld_dagcbor` 0.7.0,
  `cid` 0.11.3, `lapin` 4.13.0, `async-nats` 0.53.0, `rusqlite` 0.41.0, `sqlx-sqlite` 0.9.1, `calcard` 0.3.14, `josekit`
  0.10.4 (`$E/data/deps/`); search `jmap` (`$E/data/crates_search_jmap.json`).
- GitHub: `https://api.github.com/users/stalwartlabs/repos` (`gh/stalwartlabs_repos.json`); Stalwart v1.1.1 source tarball
  (`src_stalwart/`), its `README.md`, `LICENSES/LicenseRef-SEL.txt`, `crates/*/Cargo.toml`; READMEs of `calcard`, `sieve`,
  `jmap-tools`, `smtp-proto`, `mail-parser`, `mail-auth` (and `mail-auth/Cargo.toml` on `main`); `rustls` README;
  `reqwest` CHANGELOG; `tower-http` CHANGELOG; `sqlx` CHANGELOG; `object_store` `lib.rs` and `aws/precondition.rs`;
  `opendal` `capability.rs`; `instant-acme`, `rustls-acme` (`lib.rs`), `tokio-rustls-acme` READMEs; `wasmtime`
  `docs/stability-tiers.md`, `RELEASES.md` (51), `crates/wasi/Cargo.toml`; `rmcp` README; `hayro` README; `paradedb`
  LICENSE and README; `apalis-postgres` LICENSE; `postgresql-embedded` README; theseus-rs `postgresql-binaries` releases;
  oliphaunt docs; PGlite README; KumoMTA LICENSE and `Cargo.toml`; repository metadata for `async-graphql/async-graphql`,
  `graphql-rust/juniper`, `amqp-rs/lapin`, `aws/aws-lambda-rust-runtime`, `Azure/azure-sdk-for-rust`.
- Release tags via `https://github.com/<repo>/releases/latest` (`gh/action_versions.txt`, `gh/misc_versions.txt`) and
  commit pins via `git ls-remote https://github.com/<repo> refs/tags/<tag>` (§8.9).
- Docker Hub tags API for `library/rust` and `library/alpine`; registry pulls of `rust:1.100-alpine3.24`, `alpine:3.24`,
  `gcr.io/distroless/static-debian13:nonroot`; OCI manifest sizes (`web/oci_sizes.txt`).
- Alpine `APKINDEX` for v3.24 main, x86_64 (`web/apk/x324/APKINDEX`); PGDG `Packages` for trixie
  (`web/pgdg/Packages`).
- RustSec advisory database clone at commit `d1fe6ac3eba823a3515e849045f36dc34543885d` (2026-11-22), in
  `$E/cargo-home/advisory-dbs/`.
- `bincode` 3.0.0 README as rendered on crates.io (`web/bincode_readme.html`).

Executed here (logs and workspaces under `$E`): `probe2/` (resolution, `cargo check`, `cargo-deny`), `probe-musl/` (static
build, distroless run), `linkstest/` (`links` conflict), `wasmcheck/` (wasm32 builds, CID vector), `unusedtest/` (cargo's
unused-dependency lint), `lintprobe/` (clippy configuration), the low-port and PostgreSQL timing containers (commands in
§8.4 and §8.5).

Other reports used: `kith.md` §1.2-1.4, §2, §5, §9; `conventions.md` §1.3-1.4, §2, §3.4, §4, §5, §6; `mail.md` §8-10;
`jmap.md` §8, D12-D13; `client.md` §0-1; `collab.md` D2 and the CRDT table; `product.md` §3; `requirements.md`.

---

## Appendix A. Crate inventory

Every crate queried for this report: latest stable version, its release date, the `license` field of that version and its
`rust-version`, from the crates.io API on 2026-11-22 [V `$E/data/crates/*.json`]. A pre-release newer than the stable
version is shown in parentheses. 461 crates; the names at the end were queried and do not exist on crates.io.

| crate | latest stable | released | licence (crates.io `license` field) | MSRV |
|---|---|---|---|---|
| `addr` | 0.15.6 | 2022-08-31 | MIT/Apache-2.0 | - |
| `aes-gcm` | 0.11.1 | 2026-08-21 | Apache-2.0 OR MIT | 1.85 |
| `afl` | 0.18.2 | 2026-05-11 | Apache-2.0 | - |
| `age` | 0.12.1 | 2026-07-14 | MIT OR Apache-2.0 | 1.74 |
| `ahash` | 0.8.12 | 2025-05-08 | MIT OR Apache-2.0 | 1.60.0 |
| `aide` | 0.15.1 (pre 0.16.0-alpha.4, 2026-04-14) | 2025-08-19 | MIT OR Apache-2.0 | - |
| `ammonia` | 4.2.5 | 2026-11-13 | MIT OR Apache-2.0 | 1.85 |
| `amqprs` | 2.1.5 | 2026-03-19 | MIT | 1.71 |
| `anyhow` | 1.0.104 | 2026-07-18 | MIT OR Apache-2.0 | 1.68 |
| `apalis` | 1.2.0 | 2026-11-14 | MIT OR Apache-2.0 | - |
| `apalis-postgres` | 1.2.0 | 2026-11-22 | non-standard | - |
| `apalis-sql` | 0.7.4 (pre 1.0.0-rc.9, 2026-05-06) | 2025-11-18 | MIT | - |
| `arbitrary` | 1.5.0 | 2026-10-06 | MIT OR Apache-2.0 | 1.71.0 |
| `arc-swap` | 1.9.5 | 2026-11-09 | MIT OR Apache-2.0 | - |
| `argon2` | 0.6.0 | 2026-08-27 | MIT OR Apache-2.0 | 1.85 |
| `async-compression` | 0.4.52 | 2026-11-02 | MIT OR Apache-2.0 | 1.83 |
| `async-graphql` | 7.2.1 (pre 8.0.0-rc.5, 2026-04-21) | 2026-01-20 | MIT OR Apache-2.0 | 1.89.0 |
| `async-graphql-axum` | 7.2.1 (pre 8.0.0-rc.5, 2026-04-21) | 2026-01-20 | MIT OR Apache-2.0 | - |
| `async-imap` | 0.12.0 | 2026-09-30 | MIT OR Apache-2.0 | 1.88 |
| `async-nats` | 0.53.0 | 2026-11-17 | Apache-2.0 | 1.89.0 |
| `async-stream` | 0.3.6 | 2024-10-01 | MIT | 1.65 |
| `async-trait` | 0.1.92 | 2026-08-08 | MIT OR Apache-2.0 | 1.71 |
| `async_zip` | 0.0.19 | 2026-08-22 | MIT | - |
| `automerge` | 0.12.0 | 2026-09-16 | MIT | 1.90.0 |
| `aws-config` | 1.13.3 | 2026-11-17 | Apache-2.0 | 1.94.1 |
| `aws-lc-rs` | 1.19.0 | 2026-10-28 | ISC AND (Apache-2.0 OR ISC) | 1.71.0 |
| `aws-lc-sys` | 0.47.0 | 2026-10-28 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | 1.71.0 |
| `aws-sdk-apigatewaymanagement` | 1.123.0 | 2026-11-17 | Apache-2.0 | 1.94.1 |
| `aws-sdk-eventbridge` | 1.130.0 | 2026-11-17 | Apache-2.0 | 1.94.1 |
| `aws-sdk-s3` | 1.161.0 | 2026-11-18 | Apache-2.0 | 1.94.1 |
| `aws-sdk-sns` | 1.124.0 | 2026-11-17 | Apache-2.0 | 1.94.1 |
| `aws-sdk-sqs` | 1.122.0 | 2026-11-17 | Apache-2.0 | 1.94.1 |
| `aws_lambda_events` | 1.2.1 | 2026-10-21 | MIT | 1.84.0 |
| `axum` | 0.8.9 | 2026-04-14 | MIT | 1.80 |
| `axum-extra` | 0.12.6 | 2026-04-14 | MIT | 1.80 |
| `axum-server` | 0.9.2 | 2026-11-11 | MIT | 1.82 |
| `azure_core` | 1.1.0 (pre 1.2.0-beta.2, 2026-11-06) | 2026-07-10 | MIT | 1.88 |
| `azure_identity` | 1.0.0 (pre 1.1.0-beta.2, 2026-11-06) | 2026-05-12 | MIT | - |
| `azure_messaging_eventhubs` | 0.16.0 | 2026-09-08 | MIT | - |
| `azure_messaging_servicebus` | 0.21.0 | 2024-10-15 | MIT | - |
| `azure_storage_blob` | 1.1.0 (pre 1.2.0-beta.1, 2026-11-09) | 2026-09-08 | MIT | 1.88 |
| `bacon` | 3.26.0 | 2026-09-26 | AGPL-3.0 | 1.85 |
| `base64` | 0.23.1 | 2026-08-04 | MIT OR Apache-2.0 | 1.71.0 |
| `bincode` | 3.0.0 | 2025-12-16 | MIT | 1.85.0 |
| `biscuit` | 0.8.0 | 2026-04-05 | MIT | 1.66 |
| `bitcode` | 0.6.9 | 2025-12-18 | MIT OR Apache-2.0 | 1.70 |
| `bitflags` | 2.13.2 | 2026-09-10 | MIT OR Apache-2.0 | 1.56.0 |
| `blake3` | 1.8.7 | 2026-08-20 | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception | - |
| `bolero` | 0.13.7 | 2026-10-03 | MIT | 1.68.0 |
| `bon` | 3.10.3 | 2026-10-23 | MIT OR Apache-2.0 | 1.88.0 |
| `borsh` | 1.8.1 | 2026-08-26 | MIT OR Apache-2.0 | 1.77.0 |
| `brotli` | 9.1.3 | 2026-11-15 | BSD-3-Clause AND MIT | 1.59.0 |
| `bs58` | 0.5.1 | 2024-03-19 | MIT/Apache-2.0 | - |
| `bytes` | 1.12.2 | 2026-11-17 | MIT | 1.57 |
| `bytesize` | 2.7.0 | 2026-08-02 | Apache-2.0 | 1.85 |
| `calamine` | 0.38.0 | 2026-11-02 | MIT | 1.88 |
| `calcard` | 0.3.14 | 2026-09-15 | Apache-2.0 OR MIT | - |
| `caps` | 0.5.6 | 2025-10-17 | MIT/Apache-2.0 | 1.63 |
| `cargo-about` | 0.9.3 | 2026-10-26 | MIT OR Apache-2.0 | 1.88.0 |
| `cargo-audit` | 0.23.0 | 2026-11-10 | Apache-2.0 OR MIT | 1.88 |
| `cargo-auditable` | 0.7.7 | 2026-10-02 | MIT OR Apache-2.0 | - |
| `cargo-binstall` | 1.28.0 | 2026-11-21 | GPL-3.0-only | 1.100.0 |
| `cargo-careful` | 0.4.10 | 2026-04-01 | MIT OR Apache-2.0 | - |
| `cargo-chef` | 0.1.78 | 2026-08-12 | Apache-2.0 OR MIT | - |
| `cargo-cyclonedx` | 0.5.10 | 2026-11-06 | Apache-2.0 | 1.86.0 |
| `cargo-deny` | 0.22.0 | 2026-11-19 | MIT OR Apache-2.0 | 1.95.0 |
| `cargo-dist` | 0.34.0 | 2026-11-02 | MIT OR Apache-2.0 | 1.74 |
| `cargo-fuzz` | 0.13.2 | 2026-06-09 | MIT OR Apache-2.0 | - |
| `cargo-hack` | 0.6.46 | 2026-11-01 | Apache-2.0 OR MIT | 1.85 |
| `cargo-insta` | 1.49.0 | 2026-10-03 | Apache-2.0 | 1.66.0 |
| `cargo-lambda` | 1.9.2 | 2026-08-21 | MIT | 1.85.0 |
| `cargo-leptos` | 0.3.12 | 2026-11-09 | MIT | 1.82.0 |
| `cargo-llvm-cov` | 0.9.2 | 2026-11-20 | Apache-2.0 OR MIT | 1.87 |
| `cargo-machete` | 0.10.1 | 2026-11-16 | MIT | - |
| `cargo-msrv` | 0.19.6 (pre 0.20.0-beta.5, 2026-10-22) | 2026-10-21 | Apache-2.0 OR MIT | 1.94.1 |
| `cargo-mutants` | 27.1.0 | 2026-06-02 | MIT | 1.88 |
| `cargo-nextest` | 0.9.152 | 2026-11-13 | Apache-2.0 OR MIT | 1.91 |
| `cargo-release` | 1.1.7 | 2026-10-21 | MIT OR Apache-2.0 | 1.97 |
| `cargo-sbom` | 0.10.0 | 2025-06-17 | MIT | - |
| `cargo-semver-checks` | 0.51.0 | 2026-10-03 | Apache-2.0 OR MIT | 1.93 |
| `cargo-shear` | 1.14.1 | 2026-11-13 | MIT | 1.95 |
| `cargo-udeps` | 0.1.61 | 2026-04-29 | MIT OR Apache-2.0 | - |
| `cargo-vet` | 0.10.3 | 2026-10-22 | Apache-2.0/MIT | 1.85 |
| `cargo-zigbuild` | 0.24.1 | 2026-11-04 | MIT | 1.88 |
| `cbor4ii` | 1.2.5 | 2026-11-16 | MIT | - |
| `cedar-policy` | 4.15.0 | 2026-11-16 | Apache-2.0 | 1.89 |
| `cedar-policy-core` | 4.15.0 | 2026-11-16 | Apache-2.0 | 1.89 |
| `cfdkim` | 0.3.0 | 2023-09-21 | MIT | - |
| `chacha20poly1305` | 0.11.0 | 2026-06-28 | Apache-2.0 OR MIT | 1.85 |
| `charset` | 0.1.5 | 2024-07-21 | Apache-2.0 OR MIT | 1.47.0 |
| `chrono` | 0.4.45 | 2026-06-04 | MIT OR Apache-2.0 | 1.62.0 |
| `chrono-tz` | 0.10.4 | 2025-07-11 | MIT OR Apache-2.0 | 1.65 |
| `ciborium` | 0.2.2 | 2024-01-24 | Apache-2.0 | 1.58 |
| `cid` | 0.11.3 | 2026-04-27 | MIT | 1.81 |
| `clamav-client` | 2.3.0 | 2026-08-24 | MIT | 1.85.0 |
| `clamav-rs` | 0.5.5 | 2021-05-31 | GPL-2.0 | - |
| `clamav-tcp` | 0.2.1 | 2022-12-02 | MIT | - |
| `clap` | 4.6.9 | 2026-11-20 | MIT OR Apache-2.0 | 1.85 |
| `clorinde` | 2.0.0 | 2026-05-21 | MIT/Apache-2.0 | - |
| `cms` | 0.2.3 (pre 0.3.0-rc.2, 2026-11-09) | 2024-01-08 | Apache-2.0 OR MIT | 1.65 |
| `codspeed-criterion-compat` | 6.1.0 | 2026-11-20 | MIT OR Apache-2.0 | 1.85 |
| `color-eyre` | 0.6.5 | 2025-05-30 | MIT OR Apache-2.0 | 1.65.0 |
| `config` | 0.15.27 | 2026-09-30 | MIT OR Apache-2.0 | 1.88.0 |
| `confique` | 0.4.1 | 2026-11-19 | MIT OR Apache-2.0 | 1.68.2 |
| `cookie` | 0.18.2 | 2026-08-08 | MIT OR Apache-2.0 | 1.56 |
| `cornucopia` | 1.0.1 | 2026-08-14 | MIT/Apache-2.0 | 1.88.0 |
| `criterion` | 0.8.2 | 2026-02-04 | Apache-2.0 OR MIT | 1.86 |
| `cross` | 0.2.5 | 2023-02-04 | MIT OR Apache-2.0 | - |
| `crossbeam` | 0.8.5 | 2026-09-05 | MIT OR Apache-2.0 | 1.61 |
| `css-inline` | 0.25.0 | 2026-11-17 | MIT | 1.88 |
| `cssparser` | 0.38.0 | 2026-09-07 | MPL-2.0 | 1.85 |
| `cynic` | 3.14.0 | 2026-07-12 | MPL-2.0 | 1.85 |
| `dashmap` | 6.2.1 (pre 7.0.0-rc2, 2025-03-05) | 2026-05-17 | MIT | 1.65 |
| `data-encoding` | 2.11.1 | 2026-08-03 | MIT | 1.48 |
| `dav-server` | 0.12.0 | 2026-11-09 | Apache-2.0 | - |
| `deadpool` | 0.13.1 | 2026-08-26 | MIT OR Apache-2.0 | 1.85 |
| `deadpool-postgres` | 0.14.2 | 2026-08-26 | MIT OR Apache-2.0 | 1.85 |
| `deadpool-redis` | 0.23.1 | 2026-08-26 | MIT OR Apache-2.0 | 1.88 |
| `diesel` | 2.4.0 | 2026-11-13 | MIT OR Apache-2.0 | 1.88.0 |
| `diesel-async` | 0.10.0 | 2026-11-13 | MIT OR Apache-2.0 | 1.88.0 |
| `diesel_migrations` | 2.4.0 | 2026-11-13 | MIT OR Apache-2.0 | 1.88.0 |
| `digest` | 0.11.3 | 2026-05-03 | MIT OR Apache-2.0 | 1.85 |
| `dioxus` | 0.7.10 (pre 0.8.0-alpha.3, 2026-10-16) | 2026-07-30 | MIT OR Apache-2.0 | 1.83.0 |
| `dioxus-cli` | 0.7.10 (pre 0.8.0-alpha.3, 2026-10-16) | 2026-07-30 | MIT OR Apache-2.0 | 1.82.0 |
| `directory` | 0.0.0 | 2018-03-14 | CC0-1.0 | - |
| `divan` | 0.1.21 | 2025-04-10 | MIT OR Apache-2.0 | 1.80.0 |
| `dns-update` | 0.6.2 | 2026-11-13 | Apache-2.0 OR MIT | - |
| `docx-rs` | 0.4.22 | 2026-07-21 | MIT | - |
| `ece` | 2.4.2 | 2026-09-15 | MPL-2.0 | - |
| `ed25519-dalek` | 3.0.0 | 2026-07-06 | BSD-3-Clause | 1.85 |
| `email-encoding` | 0.4.3 | 2026-11-10 | MIT OR Apache-2.0 | 1.85 |
| `email-lib` | 0.27.0 | 2026-02-19 | MIT | - |
| `email_address` | 0.2.10 | 2026-11-16 | MIT OR Apache-2.0 | - |
| `eml-codec` | 0.4.2 | 2026-11-15 | GPL-3.0-or-later | 1.87 |
| `encoding_rs` | 0.8.44 | 2026-10-30 | (Apache-2.0 OR MIT) AND BSD-3-Clause | 1.88 |
| `eventsource-stream` | 0.2.3 | 2022-02-17 | MIT OR Apache-2.0 | - |
| `extism` | 1.41.0 | 2026-10-09 | BSD-3-Clause | - |
| `extractous` | 0.3.0 | 2024-12-21 | Apache-2.0 | - |
| `fast_image_resize` | 6.2.0 | 2026-11-20 | MIT OR Apache-2.0 | 1.87.0 |
| `fastwebsockets` | 0.10.0 | 2025-01-14 | Apache-2.0 | - |
| `fe2o3-amqp` | 0.18.4 | 2026-10-21 | MIT/Apache-2.0 | 1.85.0 |
| `figment` | 0.10.19 | 2024-05-17 | MIT OR Apache-2.0 | - |
| `fjall` | 3.1.13 | 2026-10-25 | MIT OR Apache-2.0 | 1.90.0 |
| `flate2` | 1.1.11 | 2026-11-06 | MIT OR Apache-2.0 | 1.67.0 |
| `flume` | 0.12.0 | 2025-12-08 | Apache-2.0/MIT | - |
| `foyer` | 0.22.6 | 2026-09-09 | Apache-2.0 | 1.91.0 |
| `fred` | 10.1.0 | 2025-02-27 | MIT | 1.75 |
| `futures` | 0.3.34 | 2026-08-11 | MIT OR Apache-2.0 | 1.71 |
| `garde` | 0.23.0 | 2026-05-23 | MIT OR Apache-2.0 | 1.87 |
| `getrandom` | 0.4.3 | 2026-06-17 | MIT OR Apache-2.0 | 1.85 |
| `git-cliff` | 2.14.2 | 2026-09-18 | MIT OR Apache-2.0 | 1.88.0 |
| `git2` | 0.21.0 | 2026-05-18 | MIT OR Apache-2.0 | - |
| `gix` | 0.90.0 | 2026-10-22 | MIT OR Apache-2.0 | 1.88 |
| `governor` | 0.10.4 | 2025-12-16 | MIT | - |
| `graphile_worker` | 0.14.2 | 2026-11-10 | MIT | - |
| `graphql_client` | 0.16.0 | 2026-01-15 | Apache-2.0 OR MIT | 1.66.0 |
| `gungraun` | 0.20.0 | 2026-09-26 | Apache-2.0 OR MIT | 1.88.0 |
| `hashify` | 0.3.2 | 2026-11-01 | Apache-2.0 OR MIT | 1.88 |
| `hayro` | 0.9.0 | 2026-11-02 | Apache-2.0 OR MIT | 1.92 |
| `hayro-interpret` | 0.9.0 | 2026-11-02 | Apache-2.0 OR MIT | 1.92 |
| `hayro-syntax` | 0.9.0 | 2026-11-02 | Apache-2.0 OR MIT | 1.92 |
| `headers` | 0.4.2 | 2026-09-24 | MIT | 1.57 |
| `heed` | 0.23.1 | 2026-10-26 | MIT | - |
| `hex` | 0.4.3 | 2021-03-03 | MIT OR Apache-2.0 | - |
| `hickory-client` | 0.25.2 (pre 0.26.0-alpha.1, 2025-06-03) | 2025-05-03 | MIT OR Apache-2.0 | 1.71.1 |
| `hickory-proto` | 0.26.3 | 2026-09-10 | MIT OR Apache-2.0 | 1.88 |
| `hickory-resolver` | 0.26.3 | 2026-09-10 | MIT OR Apache-2.0 | 1.88 |
| `hickory-server` | 0.26.3 | 2026-09-10 | MIT OR Apache-2.0 | 1.88 |
| `hkdf` | 0.13.0 | 2026-03-30 | MIT OR Apache-2.0 | 1.85 |
| `hmac` | 0.13.0 | 2026-03-29 | MIT OR Apache-2.0 | 1.85 |
| `html-escape` | 0.3.1 | 2026-11-08 | MIT | 1.58 |
| `html2text` | 0.17.4 | 2026-10-18 | MIT | 1.85 |
| `html5ever` | 0.40.1 | 2026-09-14 | MIT OR Apache-2.0 | 1.85 |
| `http` | 1.5.0 | 2026-07-29 | MIT OR Apache-2.0 | 1.57.0 |
| `http-body-util` | 0.1.5 | 2026-08-12 | MIT | 1.61 |
| `humantime` | 2.4.0 | 2026-07-02 | MIT OR Apache-2.0 | 1.60 |
| `hyper` | 1.12.0 | 2026-10-06 | MIT | 1.63 |
| `hyper-util` | 0.1.21 | 2026-09-24 | MIT | 1.85 |
| `iai-callgrind` | 0.16.1 | 2025-07-30 | Apache-2.0 OR MIT | 1.74.1 |
| `ical` | 0.11.0 | 2024-03-13 | non-standard | - |
| `icalendar` | 0.17.17 | 2026-10-26 | MIT/Apache-2.0 | 1.88 |
| `idna` | 1.1.0 | 2025-08-21 | MIT OR Apache-2.0 | 1.57 |
| `image` | 0.25.10 | 2026-03-10 | MIT OR Apache-2.0 | 1.88.0 |
| `imap` | 2.4.1 (pre 3.0.0-alpha.15, 2025-02-08) | 2021-01-13 | Apache-2.0/MIT | - |
| `imap-client` | 0.3.1 | 2026-05-17 | MIT | - |
| `imap-codec` | 1.0.0 (pre 2.0.0-alpha.10, 2026-11-02) | 2023-08-22 | MIT OR Apache-2.0 | - |
| `imap-next` | 0.3.4 | 2026-02-18 | MIT OR Apache-2.0 | 1.85 |
| `imap-proto` | 0.17.0 | 2026-09-28 | MIT OR Apache-2.0 | 1.70 |
| `imap-types` | 1.0.0 (pre 2.0.0-alpha.8, 2026-11-02) | 2023-08-22 | MIT OR Apache-2.0 | - |
| `imap_proto` | 0.17.0 | 2026-09-28 | MIT OR Apache-2.0 | 1.70 |
| `indexmap` | 2.14.2 | 2026-09-05 | Apache-2.0 OR MIT | 1.85 |
| `infer` | 0.22.0 | 2026-07-15 | MIT | 1.74 |
| `insta` | 1.49.0 | 2026-10-03 | Apache-2.0 | 1.66.0 |
| `instant-acme` | 0.8.5 | 2026-02-24 | Apache-2.0 | 1.70 |
| `ipld-core` | 0.4.3 | 2026-02-16 | MIT OR Apache-2.0 | - |
| `ipld-dagpb` | 0.2.2 | 2025-09-17 | MIT OR Apache-2.0 | - |
| `iroh-car` | 0.5.1 | 2024-10-25 | Apache-2.0/MIT | 1.70.0 |
| `itertools` | 0.15.0 | 2026-06-16 | MIT OR Apache-2.0 | 1.63.0 |
| `jiff` | 1.0.2 | 2026-11-21 | Unlicense OR MIT | 1.85 |
| `jiff-sqlx` | 1.0.0 | 2026-11-15 | Unlicense OR MIT | 1.94 |
| `jmap` | 0.0.5 | 2016-02-22 | MIT | - |
| `jmap-client` | 0.4.3 | 2026-09-28 | Apache-2.0 OR MIT | - |
| `jmap-server` | 0.6.2 | 2026-11-22 | MIT OR Apache-2.0 | 1.91 |
| `jmap-tools` | 0.1.8 | 2026-08-20 | Apache-2.0 OR MIT | - |
| `jmap-types` | 0.6.2 | 2026-11-22 | MIT OR Apache-2.0 | 1.91 |
| `jose` | 0.0.2 | 2025-04-26 | MIT OR Apache-2.0 | 1.84 |
| `josekit` | 0.10.4 | 2026-11-22 | MIT OR Apache-2.0 | - |
| `jscalendar` | 0.1.0 | 2026-03-04 | MIT | - |
| `jscontact` | 0.2.1 | 2025-01-29 | MIT | - |
| `jsonwebtoken` | 12.0.0 | 2026-11-13 | MIT | 1.88.0 |
| `juniper` | 0.18.0 | 2026-10-30 | BSD-2-Clause | 1.85 |
| `juniper_axum` | 0.4.0 | 2026-10-30 | BSD-2-Clause | 1.85 |
| `just` | 1.59.0 | 2026-10-15 | CC0-1.0 | 1.89.0 |
| `jwt-simple` | 0.15.1 | 2026-11-18 | ISC | 1.89 |
| `kreuzberg` | 4.10.4 | 2026-09-21 | MIT | 1.91 |
| `krilla` | 0.8.2 | 2026-06-04 | MIT OR Apache-2.0 | 1.92 |
| `lambda_http` | 1.3.2 | 2026-10-21 | Apache-2.0 | 1.84.0 |
| `lambda_runtime` | 1.5.0 | 2026-10-21 | Apache-2.0 | 1.84.0 |
| `lapin` | 4.13.0 | 2026-11-21 | MIT | 1.89.0 |
| `leptos` | 0.8.23 (pre 0.9.0-rc1, 2026-10-31) | 2026-10-31 | MIT | 1.88 |
| `lettre` | 0.11.24 | 2026-11-17 | MIT | 1.85 |
| `libfuzzer-sys` | 0.4.13 | 2026-06-04 | (MIT OR Apache-2.0) AND NCSA | - |
| `libgit2-sys` | 0.18.8+1.9.7 | 2026-08-21 | MIT OR Apache-2.0 | - |
| `libipld` | 0.16.0 | 2023-01-23 | MIT OR Apache-2.0 | - |
| `libsql` | 0.10.0 | 2026-10-13 | MIT | - |
| `libsqlite3-sys` | 0.40.0 | 2026-11-11 | MIT | 1.88.0 |
| `lightningcss` | 1.0.0-alpha.72 | 2026-07-20 | MPL-2.0 | - |
| `limbo` | 0.0.22 | 2025-06-19 | MIT | - |
| `lingua` | 1.8.0 | 2026-03-09 | Apache-2.0 | - |
| `linkify` | 0.12.0 | 2026-11-21 | MIT OR Apache-2.0 | - |
| `listenfd` | 1.0.2 | 2025-01-19 | Apache-2.0 | - |
| `lol_html` | 3.0.3 | 2026-10-28 | BSD-3-Clause | 1.85 |
| `lopdf` | 0.47.0 | 2026-11-04 | MIT | 1.88 |
| `loro` | 1.18.0 | 2026-11-16 | MIT | - |
| `lz4_flex` | 0.14.2 | 2026-11-15 | MIT | 1.81 |
| `mail-auth` | 0.15.1 | 2026-10-30 | Apache-2.0 OR MIT | - |
| `mail-builder` | 2.0.1 | 2026-11-02 | Apache-2.0 OR MIT | - |
| `mail-parser` | 1.0.1 | 2026-11-02 | Apache-2.0 OR MIT | 1.98 |
| `mail-send` | 0.7.0 | 2026-11-01 | Apache-2.0 OR MIT | - |
| `mailcrab` | 1.10.0 | 2026-09-17 | Apache-2.0 OR MIT | - |
| `mailin` | 0.6.5 | 2024-08-31 | MIT OR Apache-2.0 | - |
| `mailin-embedded` | 0.8.3 | 2024-08-31 | MIT OR Apache-2.0 | - |
| `mailparse` | 0.19.0 | 2026-11-21 | 0BSD | 1.85.0 |
| `meilisearch-sdk` | 0.33.0 | 2026-04-22 | MIT | - |
| `melib` | 0.9.0 | 2026-11-01 | EUPL-1.2 OR GPL-3.0-or-later | 1.88.0 |
| `memchr` | 2.8.3 | 2026-07-08 | Unlicense OR MIT | 1.61 |
| `metrics` | 0.24.6 | 2026-05-13 | MIT | 1.71.1 |
| `metrics-exporter-prometheus` | 0.18.3 | 2026-04-30 | MIT AND Apache-2.0 | 1.71.1 |
| `miette` | 7.6.0 | 2025-04-27 | Apache-2.0 | 1.70.0 |
| `mimalloc` | 0.1.52 | 2026-05-22 | MIT | - |
| `mime` | 0.3.18 | 2026-11-05 | MIT OR Apache-2.0 | - |
| `mime_guess` | 2.0.5 | 2024-06-29 | MIT | - |
| `minicbor` | 2.3.1 | 2026-10-18 | BlueOak-1.0.0 | - |
| `minicbor-serde` | 0.7.2 | 2026-10-18 | BlueOak-1.0.0 | - |
| `moka` | 0.12.16 | 2026-08-09 | (MIT OR Apache-2.0) AND Apache-2.0 | 1.71.1 |
| `mrml` | 6.0.1 | 2026-04-25 | MIT | - |
| `multer` | 3.1.0 | 2024-05-04 | MIT | - |
| `multibase` | 0.9.3 | 2026-06-29 | MIT | - |
| `multihash` | 0.19.5 | 2026-04-27 | MIT | 1.81 |
| `multihash-codetable` | 0.2.2 | 2026-04-27 | MIT | 1.81 |
| `mupdf` | 0.8.0 | 2026-06-22 | AGPL-3.0 | - |
| `mupdf-sys` | 0.8.0 | 2026-06-22 | AGPL-3.0 | - |
| `nix` | 0.32.0 | 2026-11-14 | MIT | 1.69 |
| `nlp` | 0.1.1 | 2016-01-10 | MIT/Apache-2.0 | - |
| `nom` | 8.0.0 | 2025-01-26 | MIT | 1.65.0 |
| `oauth2` | 5.0.0 | 2025-01-21 | MIT OR Apache-2.0 | 1.65 |
| `object_store` | 0.14.2 | 2026-09-15 | MIT/Apache-2.0 | 1.85 |
| `office2pdf` | 0.11.0 | 2026-11-14 | Apache-2.0 | 1.92 |
| `oliphaunt` | 0.3.2 | 2026-10-07 | MIT | 1.93 |
| `once_cell` | 1.21.4 | 2026-03-12 | MIT OR Apache-2.0 | 1.65 |
| `opendal` | 0.59.5 | 2026-10-18 | Apache-2.0 | 1.91 |
| `openidconnect` | 4.1.0 | 2026-10-31 | MIT | 1.88 |
| `opentelemetry` | 0.33.1 | 2026-10-09 | Apache-2.0 | 1.75.0 |
| `opentelemetry-otlp` | 0.33.1 | 2026-10-09 | Apache-2.0 | 1.75.0 |
| `opentelemetry_sdk` | 0.33.1 | 2026-10-09 | Apache-2.0 | 1.75.0 |
| `p256` | 0.14.0 | 2026-07-03 | Apache-2.0 OR MIT | 1.85 |
| `parking_lot` | 0.13.0 | 2026-10-21 | MIT OR Apache-2.0 | 1.95 |
| `pdf` | 0.10.0 | 2026-03-02 | MIT | - |
| `pdf-extract` | 0.12.1 | 2026-09-16 | MIT | - |
| `pdf-writer` | 0.15.0 | 2026-05-27 | MIT OR Apache-2.0 | - |
| `pdf_oxide` | 0.3.78 | 2026-09-08 | MIT OR Apache-2.0 | 1.88 |
| `pdfium-render` | 0.9.6 | 2026-11-21 | MIT OR Apache-2.0 | 1.61 |
| `percent-encoding` | 2.3.2 | 2025-08-21 | MIT OR Apache-2.0 | 1.51 |
| `pg-embed` | 1.0.0 | 2026-02-24 | MIT/Apache-2.0 | 1.88 |
| `pg_query` | 18.1.0 | 2026-10-27 | MIT | - |
| `pglite-oxide` | 0.5.1 | 2026-06-04 | MIT AND Apache-2.0 AND PostgreSQL | 1.93 |
| `pgmq` | 0.33.7 (pre 0.34.0-alpha.7, 2026-09-14) | 2026-05-20 | PostgreSQL | - |
| `pgp` | 0.21.1 | 2026-11-11 | MIT OR Apache-2.0 | 1.88 |
| `pgtemp` | 0.7.1 | 2025-11-10 | MIT | - |
| `pgvector` | 0.4.2 | 2026-05-22 | MIT OR Apache-2.0 | 1.60.0 |
| `pgwire` | 0.42.3 | 2026-11-13 | MIT/Apache-2.0 | 1.89 |
| `poppler-rs` | 0.26.0 | 2026-02-21 | MIT | 1.92.0 |
| `postcard` | 1.2.0 | 2026-11-21 | MIT OR Apache-2.0 | 1.88 |
| `postgres-protocol` | 0.6.12 | 2026-06-12 | MIT OR Apache-2.0 | 1.85 |
| `postgres-types` | 0.2.14 | 2026-06-12 | MIT OR Apache-2.0 | 1.85 |
| `postgresql_archive` | 0.22.0 | 2026-10-21 | (Apache-2.0 OR MIT) AND PostgreSQL | 1.94.0 |
| `postgresql_embedded` | 0.22.0 | 2026-10-21 | (Apache-2.0 OR MIT) AND PostgreSQL | 1.94.0 |
| `prometheus` | 0.14.0 | 2025-03-27 | Apache-2.0 | 1.81 |
| `proptest` | 1.12.0 | 2026-10-10 | MIT OR Apache-2.0 | 1.88 |
| `prost` | 0.14.6 | 2026-11-12 | Apache-2.0 | 1.85 |
| `prost-build` | 0.14.6 | 2026-11-12 | Apache-2.0 | 1.85 |
| `proxy-header` | 0.1.3 | 2026-09-23 | MIT | 1.66 |
| `psl` | 2.1.261 | 2026-11-22 | MIT/Apache-2.0 | - |
| `publicsuffix` | 2.3.0 | 2024-11-14 | MIT/Apache-2.0 | - |
| `quick-xml` | 0.42.0 | 2026-08-22 | MIT | 1.86 |
| `quick_cache` | 0.7.0 | 2026-06-27 | MIT | 1.85 |
| `rand` | 0.10.4 | 2026-11-15 | MIT OR Apache-2.0 | 1.85 |
| `rayon` | 1.12.0 | 2026-04-14 | MIT OR Apache-2.0 | 1.80 |
| `rcgen` | 0.14.10 | 2026-08-28 | MIT OR Apache-2.0 | 1.88 |
| `rdkafka` | 0.40.0 | 2026-11-21 | MIT | 1.74 |
| `redb` | 5.0.0 | 2026-11-18 | MIT OR Apache-2.0 | 1.90 |
| `redis` | 1.8.2 (pre 2.0.0-rc.3, 2026-11-14) | 2026-11-14 | BSD-3-Clause | 1.88 |
| `refinery` | 0.10.0 | 2026-10-02 | MIT | 1.92 |
| `regex` | 1.13.2 | 2026-11-18 | MIT OR Apache-2.0 | 1.65 |
| `release-plz` | 0.4.3 | 2026-11-02 | MIT OR Apache-2.0 | - |
| `reqwest` | 0.13.5 | 2026-09-08 | MIT OR Apache-2.0 | 1.85.0 |
| `resvg` | 0.50.0 | 2026-11-11 | Apache-2.0 OR MIT | 1.85.0 |
| `ring` | 0.17.14 | 2025-03-11 | Apache-2.0 AND ISC | 1.66.0 |
| `rkyv` | 0.8.18 | 2026-08-05 | MIT | 1.81 |
| `rmcp` | 3.11.0 | 2026-11-17 | Apache-2.0 | 1.88 |
| `rmcp-macros` | 3.11.0 | 2026-11-17 | Apache-2.0 | 1.88 |
| `rmp` | 0.8.15 | 2025-12-23 | MIT | 1.85 |
| `rmp-serde` | 1.3.1 | 2025-12-23 | MIT | 1.85 |
| `rocksdb` | 0.25.0 | 2026-08-16 | Apache-2.0 | 1.88.0 |
| `rrule` | 0.14.0 | 2025-04-20 | MIT OR Apache-2.0 | 1.74.0 |
| `rsa` | 0.10.0 | 2026-11-08 | MIT OR Apache-2.0 | 1.87 |
| `rskafka` | 0.6.0 | 2025-03-20 | MIT OR Apache-2.0 | 1.85 |
| `rstest` | 0.29.0 | 2026-11-22 | MIT OR Apache-2.0 | 1.85.0 |
| `rusoto_s3` | 0.48.0 | 2022-04-25 | MIT | - |
| `rusqlite` | 0.43.0 | 2026-11-15 | MIT | 1.89.0 |
| `rust-embed` | 8.14.0 | 2026-11-11 | MIT | 1.80.0 |
| `rust-s3` | 0.38.0 | 2026-10-04 | MIT | - |
| `rust-stemmers` | 1.2.0 | 2019-11-17 | MIT/BSD-3-Clause | - |
| `rust-unixfs` | 0.6.0 | 2026-06-18 | MIT OR Apache-2.0 | - |
| `rustix` | 1.1.6 | 2026-10-27 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 1.65 |
| `rustls` | 0.23.46 (pre 0.24.0-dev.3, 2026-11-12) | 2026-10-14 | Apache-2.0 OR ISC OR MIT | 1.71 |
| `rustls-acme` | 0.15.4 | 2026-08-11 | Apache-2.0 OR MIT | - |
| `rustls-pki-types` | 1.16.0 | 2026-11-10 | MIT OR Apache-2.0 | 1.60 |
| `rustls-platform-verifier` | 0.7.1 | 2026-09-24 | MIT OR Apache-2.0 | 1.85 |
| `rustls-webpki` | 0.103.17 (pre 0.104.0-alpha.8, 2026-10-20) | 2026-11-12 | ISC | 1.71 |
| `s3s` | 0.17.0 | 2026-09-24 | Apache-2.0 | 1.96.0 |
| `s3s-aws` | 0.17.0 | 2026-09-24 | Apache-2.0 | 1.96.0 |
| `s3s-fs` | 0.17.0 | 2026-09-24 | Apache-2.0 | 1.96.0 |
| `samotop` | 0.13.2 | 2022-01-30 | MIT OR Apache-2.0 | - |
| `schemars` | 1.2.3 | 2026-10-12 | MIT | 1.74 |
| `scraper` | 0.29.0 | 2026-10-21 | ISC | - |
| `sd-notify` | 0.5.0 | 2026-03-09 | MIT OR Apache-2.0 | 1.82 |
| `sea-orm` | 2.0.4 | 2026-09-27 | MIT OR Apache-2.0 | 1.94.0 |
| `sea-query` | 1.0.2 | 2026-08-12 | MIT OR Apache-2.0 | 1.88.0 |
| `secrecy` | 0.10.3 | 2024-10-09 | Apache-2.0 OR MIT | 1.60 |
| `selectors` | 0.43.0 | 2026-11-11 | MPL-2.0 | - |
| `sentry` | 0.49.6 | 2026-11-16 | MIT | 1.89 |
| `sequoia-openpgp` | 2.4.2 | 2026-10-14 | LGPL-2.0-or-later | 1.85 |
| `serde` | 1.0.229 | 2026-07-18 | MIT OR Apache-2.0 | 1.56 |
| `serde_cbor` | 0.11.2 | 2021-08-15 | MIT/Apache-2.0 | - |
| `serde_ipld_dagcbor` | 0.7.0 | 2026-08-03 | MIT/Apache-2.0 | 1.81 |
| `serde_ipld_dagjson` | 0.2.2 | 2026-04-08 | MIT OR Apache-2.0 | - |
| `serde_json` | 1.0.154 | 2026-10-11 | MIT OR Apache-2.0 | 1.71 |
| `serde_path_to_error` | 0.1.20 | 2025-09-15 | MIT OR Apache-2.0 | 1.61 |
| `serde_with` | 3.25.0 | 2026-11-19 | MIT OR Apache-2.0 | 1.88 |
| `sha1` | 0.11.0 | 2026-03-27 | MIT OR Apache-2.0 | 1.85 |
| `sha2` | 0.11.1 | 2026-10-12 | MIT OR Apache-2.0 | 1.88 |
| `sieve` | 0.1.0 | 2018-08-13 | BSD-3-Clause | - |
| `sieve-rs` | 0.7.3 | 2026-08-18 | AGPL-3.0-only | - |
| `simd-json` | 0.19.0 | 2026-10-27 | Apache-2.0 OR MIT | 1.88 |
| `slatedb` | 0.18.1 | 2026-11-07 | Apache-2.0 | - |
| `smallvec` | 1.16.6 (pre 2.0.0-beta.5, 2026-11-13) | 2026-11-18 | MIT OR Apache-2.0 | - |
| `smtp-proto` | 0.2.5 | 2026-10-01 | Apache-2.0 OR MIT | - |
| `snafu` | 0.9.2 | 2026-07-21 | MIT OR Apache-2.0 | 1.65 |
| `socket2` | 0.6.5 | 2026-07-13 | MIT OR Apache-2.0 | 1.70 |
| `sonic-rs` | 0.5.12 | 2026-11-19 | Apache-2.0 | - |
| `sqlite-wasm-rs` | 0.6.3 | 2026-11-10 | MIT | 1.81.0 |
| `sqlparser` | 0.64.0 | 2026-11-09 | Apache-2.0 | - |
| `sqlx` | 0.9.1 | 2026-11-18 | MIT OR Apache-2.0 | 1.94.0 |
| `sqlx-cli` | 0.9.1 | 2026-11-18 | MIT OR Apache-2.0 | 1.94.0 |
| `sqlx-core` | 0.9.1 | 2026-11-18 | MIT OR Apache-2.0 | 1.94.0 |
| `sqlx-db-tester` | 0.7.1 | 2025-10-23 | MIT | - |
| `sqlx-postgres` | 0.9.1 | 2026-11-18 | MIT OR Apache-2.0 | 1.94.0 |
| `sqlxmq` | 0.6.0 | 2025-05-25 | MIT OR Apache-2.0 | - |
| `stalwart` | 0.16.0 | 2026-08-27 | AGPL-3.0-only | - |
| `store` | 0.1.0-alpha.3 | 2019-07-07 | MIT/Apache-2.0 | - |
| `strum` | 0.28.0 | 2026-02-22 | MIT | 1.71 |
| `subtle` | 2.6.1 | 2024-06-24 | BSD-3-Clause | - |
| `tango-bench` | 0.9.0 | 2026-10-16 | MIT | - |
| `tantivy` | 0.27.0 | 2026-10-17 | MIT | 1.88 |
| `tar` | 0.4.46 | 2026-05-18 | MIT OR Apache-2.0 | 1.63 |
| `tempfile` | 3.27.0 | 2026-03-11 | MIT OR Apache-2.0 | 1.63 |
| `testcontainers` | 0.28.0 | 2026-08-06 | MIT OR Apache-2.0 | 1.88 |
| `testcontainers-modules` | 0.15.0 | 2026-02-21 | MIT | 1.88 |
| `thiserror` | 2.0.21 | 2026-09-23 | MIT OR Apache-2.0 | 1.77 |
| `tikv-jemallocator` | 0.7.0 | 2026-05-25 | MIT/Apache-2.0 | - |
| `time` | 0.3.55 | 2026-08-01 | MIT OR Apache-2.0 | 1.88.0 |
| `tiny-skia` | 0.12.0 | 2026-02-02 | BSD-3-Clause | - |
| `tokio` | 1.54.1 | 2026-10-21 | MIT | 1.85 |
| `tokio-postgres` | 0.7.18 | 2026-06-12 | MIT OR Apache-2.0 | 1.85 |
| `tokio-postgres-rustls` | 0.14.0 | 2026-05-21 | MIT | - |
| `tokio-rustls` | 0.26.6 | 2026-09-28 | MIT OR Apache-2.0 | 1.71 |
| `tokio-rustls-acme` | 0.10.0 | 2026-11-19 | Apache-2.0 OR MIT | - |
| `tokio-stream` | 0.1.19 | 2026-07-22 | MIT | 1.71 |
| `tokio-tungstenite` | 0.30.0 | 2026-07-11 | MIT | 1.85 |
| `tokio-util` | 0.7.20 | 2026-10-09 | MIT | 1.85 |
| `toml` | 1.2.2+spec-1.1.0 | 2026-11-21 | MIT OR Apache-2.0 | 1.85 |
| `tonic` | 0.14.9 | 2026-10-29 | MIT | 1.88 |
| `totp-rs` | 6.0.0 | 2026-08-06 | MIT | 1.88 |
| `tower` | 0.5.3 | 2026-01-12 | MIT | 1.64.0 |
| `tower-http` | 0.7.1 | 2026-08-31 | MIT | 1.65 |
| `tower-sessions` | 0.15.0 | 2026-02-01 | MIT | - |
| `tower_governor` | 0.8.0 | 2025-08-14 | MIT OR Apache-2.0 | - |
| `tracing` | 0.1.44 | 2025-12-18 | MIT | 1.65.0 |
| `tracing-opentelemetry` | 0.34.0 | 2026-09-23 | MIT | 1.75.0 |
| `tracing-subscriber` | 0.3.23 | 2026-03-13 | MIT | 1.65.0 |
| `trc` | 1.2.4 | 2024-02-06 | MIT | - |
| `tree_magic_mini` | 3.2.2 | 2025-11-14 | MIT | 1.85 |
| `trunk` | 0.22.2 | 2026-11-18 | MIT/Apache-2.0 | 1.96.1 |
| `turso` | 0.8.4 (pre 0.9.0-pre.6, 2026-11-20) | 2026-11-20 | MIT | - |
| `ulid` | 3.0.0 | 2026-07-16 | MIT | - |
| `underway` | 0.2.0 | 2025-07-16 | MIT OR Apache-2.0 | - |
| `undoc` | 0.28.0 | 2026-11-15 | MIT | 1.88 |
| `unicode-normalization` | 0.1.26 | 2026-10-16 | (MIT OR Apache-2.0) AND Unicode-3.0 | 1.36 |
| `unicode-segmentation` | 1.13.3 | 2026-06-01 | MIT OR Apache-2.0 | 1.85.0 |
| `unsigned-varint` | 0.8.0 | 2023-11-01 | MIT | - |
| `url` | 2.5.9 | 2026-11-20 | MIT OR Apache-2.0 | 1.63 |
| `usvg` | 0.50.0 | 2026-11-11 | Apache-2.0 OR MIT | 1.85.0 |
| `utoipa` | 6.0.0 | 2026-09-22 | MIT OR Apache-2.0 | 1.88 |
| `utoipa-axum` | 0.3.0 | 2026-09-22 | MIT OR Apache-2.0 | 1.88 |
| `utoipa-scalar` | 0.4.0 | 2026-09-22 | MIT OR Apache-2.0 | 1.88 |
| `utoipa-swagger-ui` | 10.0.2 | 2026-10-20 | MIT OR Apache-2.0 | 1.88 |
| `uuid` | 1.29.3 | 2026-11-17 | Apache-2.0 OR MIT | 1.89.0 |
| `validator` | 0.21.0 | 2026-07-27 | MIT | 1.88 |
| `viadkim` | 0.2.0 | 2024-05-17 | GPL-3.0-or-later | 1.67.0 |
| `viaspf` | 0.6.0 (pre 0.7.0-alpha.2, 2024-05-06) | 2023-09-12 | GPL-3.0-or-later | 1.65.0 |
| `vobject` | 0.9.0 | 2026-04-01 | MIT | - |
| `vsmtp` | 2.2.1 | 2023-03-31 | GPL-3.0-only | 1.66.1 |
| `vsmtp-common` | 2.2.1 | 2023-03-31 | GPL-3.0-only | 1.66.1 |
| `wasm-bindgen` | 0.2.130 | 2026-10-30 | MIT OR Apache-2.0 | 1.81 |
| `wasm-bindgen-cli` | 0.2.130 | 2026-10-30 | MIT OR Apache-2.0 | 1.86 |
| `wasm-opt` | 0.133.0 | 2026-11-21 | MIT / Apache-2.0 | - |
| `wasm-pack` | 0.15.1 | 2026-10-30 | MIT OR Apache-2.0 | - |
| `wasmer` | 7.5.0 | 2026-10-01 | MIT | 1.96 |
| `wasmi` | 2.0.2 | 2026-11-19 | MIT/Apache-2.0 | 1.86 |
| `wasmtime` | 51.0.0 | 2026-11-20 | Apache-2.0 WITH LLVM-exception | 1.97.0 |
| `wasmtime-wasi` | 51.0.0 | 2026-11-20 | Apache-2.0 WITH LLVM-exception | 1.97.0 |
| `wasmtime-wasi-http` | 51.0.0 | 2026-11-20 | Apache-2.0 WITH LLVM-exception | 1.97.0 |
| `web-push` | 0.11.0 | 2025-02-22 | Apache-2.0 | 1.80 |
| `web-push-native` | 0.5.0 | 2026-07-26 | MIT OR Apache-2.0 | 1.87.0 |
| `webauthn-rs` | 0.6.2 | 2026-10-31 | MPL-2.0 | 1.89 |
| `webpki-roots` | 1.0.12 | 2026-11-10 | CDLA-Permissive-2.0 | 1.71 |
| `whatlang` | 0.18.0 | 2025-10-16 | MIT | - |
| `wincode` | 0.6.3 | 2026-10-13 | Apache-2.0 | 1.89.0 |
| `winnow` | 1.0.5 | 2026-11-05 | MIT | 1.65.0 |
| `wiremock` | 0.6.5 | 2025-08-24 | MIT/Apache-2.0 | - |
| `wit-bindgen` | 0.63.0 | 2026-10-14 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | - |
| `x509-parser` | 0.18.1 | 2026-02-05 | MIT OR Apache-2.0 | 1.67.1 |
| `y-sync` | 0.4.0 | 2023-11-17 | non-standard | - |
| `yew` | 0.23.0 | 2026-03-10 | MIT OR Apache-2.0 | 1.84.0 |
| `yrs` | 0.28.2 | 2026-11-19 | MIT | - |
| `zeroize` | 1.9.2 | 2026-11-17 | Apache-2.0 OR MIT | 1.85 |
| `zip` | 9.8.1 | 2026-11-20 | MIT | 1.89 |
| `zstd` | 0.14.4 | 2026-11-12 | BSD-3-Clause | 1.64 |
| `zstd-safe` | 8.3.0 | 2026-11-12 | BSD-3-Clause | 1.64 |
| `zune-jpeg` | 0.5.15 (pre 0.5.16-rc3, 2026-10-19) | 2026-03-26 | MIT OR Apache-2.0 OR Zlib | 1.75.0 |

Names queried that do not exist on crates.io (HTTP 404): `aerogramme`, `dav-proto`, `groupware`, `imap-flow`, `jmap-proto`, `jmap_proto`, `kumo-dkim`, `mailparsing`, `pg_search`, `pglite`, `rfc5321`, `stalwart-jmap`, `stalwart-mail`

---

## Appendix B. The validated probe manifests

`kin-server`'s proposed dependency set, exactly as resolved, type-checked (rustc 1.100.0) and licence-checked in
`$E/probe2/server/Cargo.toml` [C]:

```toml
[package]
name = "probe2-server"
version.workspace = true
edition.workspace = true
license.workspace = true
publish.workspace = true
rust-version.workspace = true

# The proposed kin-server dependency set (ecosystem.md section 7).
[dependencies]
tokio = { version = "1.54.1", default-features = false, features = ["rt-multi-thread", "macros", "net", "io-util", "time", "sync", "signal", "fs"] }
tokio-util = { version = "0.7.20", features = ["codec", "io", "rt"] }
tokio-stream = { version = "0.1.19", features = ["sync"] }
futures-util = "0.3.34"
bytes = "1.12.2"
axum = { version = "0.8.9", default-features = false, features = ["http1", "http2", "json", "query", "form", "tokio", "ws", "macros", "matched-path", "original-uri"] }
tower = { version = "0.5.3", features = ["util", "timeout", "limit", "load-shed"] }
tower-http = { version = "0.7.1", features = ["trace", "cors", "compression-zstd", "compression-gzip", "compression-br", "limit", "request-id", "timeout", "set-header", "sensitive-headers", "catch-panic", "fs"] }
hyper = { version = "1.12.0", features = ["server", "http1", "http2"] }
hyper-util = { version = "0.1.21", features = ["server-auto", "server-graceful", "tokio"] }
http = "1.5.0"
http-body-util = "0.1.5"
rustls = "0.23.46"
tokio-rustls = "0.26.6"
rustls-pki-types = "1.16.0"
rustls-platform-verifier = "0.7.1"
instant-acme = "0.8.5"
rcgen = { version = "0.14.10", default-features = false, features = ["crypto", "pem", "aws_lc_rs"] }
x509-parser = "0.18.1"
hickory-resolver = { version = "0.26.3", default-features = false, features = ["tokio", "system-config", "dnssec-aws-lc-rs", "tls-aws-lc-rs", "rustls-platform-verifier"] }
reqwest = { version = "0.13.5", default-features = false, features = ["rustls", "http2", "json", "stream"] }
mail-parser = { version = "1.0.1", features = ["full_encoding", "serde"] }
mail-builder = "2.0.1"
mail-auth = { version = "0.15.1", features = ["arc"] }
smtp-proto = "0.2.5"
ammonia = "4.2.5"
lol_html = "3.0.3"
html2text = "0.17.4"
idna = "1.1.0"
psl = "2.1.261"
proxy-header = { version = "0.1.3", features = ["tokio"] }
quick-xml = { version = "0.42.0", features = ["serialize"] }
sqlx = { version = "0.9.1", default-features = false, features = ["runtime-tokio", "tls-rustls-aws-lc-rs", "postgres", "macros", "migrate", "json", "uuid"] }
jiff-sqlx = { version = "1.0.0", features = ["postgres"] }
object_store = { version = "0.14.2", default-features = false, features = ["aws", "azure"] }
sha2 = "0.11.1"
cid = { version = "0.11.3", features = ["serde"] }
multihash = "0.19.5"
multihash-codetable = { version = "0.2.2", default-features = false, features = ["std", "sha2"] }
multibase = "0.9.3"
ipld-core = "0.4.3"
serde_ipld_dagcbor = "0.7.0"
zstd = "0.14.4"
serde = { version = "1.0.229", features = ["derive"] }
serde_json = { version = "1.0.154", features = ["raw_value"] }
cedar-policy = "=4.13.0"
clap = { version = "4.6.9", features = ["derive", "env"] }
tracing = "0.1.44"
tracing-subscriber = { version = "0.3.23", features = ["env-filter", "json"] }
opentelemetry = "0.33.1"
opentelemetry_sdk = { version = "0.33.1", features = ["rt-tokio"] }
opentelemetry-otlp = { version = "0.33.1", default-features = false, features = ["http-proto", "reqwest-client", "trace", "metrics"] }
tracing-opentelemetry = "0.34.0"
metrics = "0.24.6"
metrics-exporter-prometheus = { version = "0.18.3", default-features = false }
governor = "0.10.4"
uuid = { version = "1.29.3", features = ["v7", "serde"] }
jiff = { version = "1.0.2", features = ["serde"] }
calcard = "=0.3.14"
image = { version = "0.25.10", default-features = false, features = ["jpeg", "png", "webp", "gif"] }
fast_image_resize = "6.2.0"
infer = "0.22.0"
mime_guess = "2.0.5"
hayro = "0.9.0"
pdf-extract = "0.12.1"
clamav-client = { version = "2.3.0", features = ["tokio"] }
wasmtime = { version = "51.0.0", default-features = false, features = ["runtime", "cranelift", "std", "anyhow", "async", "component-model", "pooling-allocator"] }
wasmtime-wasi = { version = "51.0.0", default-features = false, features = ["p2"] }
utoipa = "6.0.0"
utoipa-axum = "0.3.0"
schemars = "1.2.3"
rmcp = { version = "3.11.0", features = ["server", "transport-streamable-http-server", "macros", "schemars"] }
thiserror = "2.0.21"
anyhow = "1.0.104"
base64 = "0.23.1"
url = "2.5.9"
zeroize = "1.9.2"
subtle = "2.6.1"
secrecy = "0.10.3"
getrandom = "0.4.3"
regex = "1.13.2"
moka = { version = "0.12.16", features = ["future"] }
tikv-jemallocator = "0.7.0"
rust-embed = "8.14.0"

[dev-dependencies]
proptest = "1.12.0"
insta = { version = "1.49.0", features = ["json", "redactions"] }
criterion = "0.8.2"
rstest = "0.29.0"
arbitrary = { version = "1.5.0", features = ["derive"] }
wiremock = "0.6.5"
s3s = "0.17.0"
s3s-fs = "0.17.0"
```

The optional adapters (R18-R20), as checked in `$E/probe2/addons/Cargo.toml` [C]:

```toml
[package]
name = "probe2-addons"
version.workspace = true
edition.workspace = true
license.workspace = true
publish.workspace = true

# Optional adapters for R15-R21 (each would be a cargo feature of kin-server, off by default).
[dependencies]
async-graphql = { version = "7.2.1", default-features = false, features = ["dataloader", "tracing"] }
async-graphql-axum = "7.2.1"
juniper = "0.18.0"
juniper_axum = "0.4.0"
async-nats = { version = "0.53.0", default-features = false, features = ["aws-lc-rs", "jetstream", "server_2_12"] }
lapin = { version = "4.13.0", default-features = false, features = ["rustls--aws_lc_rs", "rustls-platform-verifier", "tokio"] }
aws-config = { version = "1.13.3", default-features = false, features = ["rt-tokio", "default-https-client", "behavior-version-latest"] }
aws-sdk-sqs = { version = "1.122.0", default-features = false, features = ["rt-tokio", "default-https-client"] }
aws-sdk-sns = { version = "1.124.0", default-features = false, features = ["rt-tokio", "default-https-client"] }
aws-sdk-apigatewaymanagement = { version = "1.123.0", default-features = false, features = ["rt-tokio", "default-https-client"] }
azure_messaging_eventhubs = "0.16.0"
fe2o3-amqp = { version = "0.18.4", features = ["rustls"] }
redis = { version = "1.8.2", default-features = false, features = ["tokio-comp", "streams"] }
lambda_runtime = "1.5.0"
lambda_http = { version = "1.3.2", default-features = false, features = ["apigw_http", "apigw_websockets", "tracing"] }
yrs = "0.28.2"
loro = "1.18.0"
automerge = "0.12.0"
gix = { version = "0.90.0", default-features = false, features = ["sha1"] }
git2 = { version = "0.21.0", default-features = false }
```
