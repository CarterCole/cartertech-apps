# Kin's API: GraphQL beside JMAP, defined once, authorized by Kith

Research date: 2026-11-22. Scope: the brief in `briefs/api.md` (GraphQL tools, Kith's GraphQL authorization and a
Rust counterpart, JMAP and GraphQL together, sync, end-to-end encryption, extensibility, operations, developer
experience), plus the later requirements R15 to R21 where they touch the API.

Evidence labels used on every important claim:

- **[V]** verified in this session: I read the primary source (a file at `path:line`, or a page saved under the
  scratch directory, named below).
- **[M]** measured: I built or ran it in this session; the code and logs are in the scratch directory.
- **[R]** recalled from training data and not re-checked. Treat it as a lead, not a fact.
- **[P]** a proposal or inference of mine.

Paths: `$W` = `scratch-api/web` (pages and metadata fetched for this report; the crates.io, npm and GitHub
snapshots are dated 2026-11-22), `$X` = `scratch-api/exp` (my experiments), both under
`/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/`.
Kith references are to tag `v0.3.0` (`ff34a00`), which I extracted with `git archive` into `$X/kith-v0.3.0`. The
GraphQL-related Kith files (spec chapters 4 and 9, `packages/js/src/graphql.ts`, `packages/python/src/kith/graphql.py`,
`examples/`, `spec/test-vectors/authz.json`) are identical in the main checkout's working tree (`git diff --stat
v0.3.0` lists only `kel.rs` and spec chapters 1, 2 and 7) **[V]**.

A previous agent on this brief collected crate, npm and GitHub metadata and about 1,200 pages into `$W` before it
was cut off. I reused all of it, re-read the sources each decision rests on, and added three experiments: WASM
builds of async-graphql and juniper (`$X/wasmsize`), and a Rust implementation of Kith's GraphQL mapping run
against kith-core v0.3.0 (`$X/kithgql`).

---

## 0. The answer

**Yes to GraphQL, but "free" has to mean something different in Kin than it does in Hasura or Supabase.**
Those tools derive an API from database tables and enforce permissions in Postgres. In Kin the tables hold
mostly metadata and ciphertext (the owner confirmed sealed-by-default), permissions are Kith's Cedar policies,
and the semantics a client needs (state strings, `/changes`, patches, creation ids) are JMAP's. So the API comes
for free in Kin by a different route: every data type is defined once in Rust, and a generator emits the Postgres
table, the JMAP methods, the GraphQL types, queries, mutations and subscriptions, the Cedar action names and
schema, JSON Schema and OpenAPI, the MCP tools and the client's local-store schema. GraphQL is then a second,
generated surface over the same service layer as JMAP. It serves third-party developers, scripts, dashboards and
AI agents with typed queries over everything the server can read (all metadata, plus content for organisations
that switch on hosted mode). Kin's own client and standard mail clients keep JMAP, which is better at sync,
push, binary data and offline. Under end-to-end encryption the same GraphQL schema also runs inside the SDK and
the local bridge over the decrypted replica: I built it, and async-graphql 7.2.1 compiles for
`wasm32-unknown-unknown` with no imports and costs 141 to 184 KB brotli **[M]**. Use async-graphql, pinned at
7.2.1, with its dynamic-schema API as the generator's target, plus a Kith extension that I implemented against
kith-core v0.3.0 and that passes all seven of Kith's own JavaScript GraphQL tests **[M]**; that extension belongs
upstream in Kith. The largest risks are async-graphql's thin maintenance (no commit since 2026-04-21) and letting
GraphQL grow into a second hand-written API that drifts from JMAP.

### 0.1 Decisions at a glance

| # | Decision | Recommendation | Strongest alternative, and why it loses | Confidence |
|---|---|---|---|---|
| A1 | Which API is primary | JMAP is the semantic master and the first-party client's only protocol; GraphQL is a generated projection of the same objects, ids, states, errors and actions; a small REST surface for send and admin (`product.md` §10.3); MCP and webhooks beside them | GraphQL primary with JMAP as a compatibility layer: GraphQL has no sync, push, blob or patch semantics, so Kin would rebuild JMAP inside GraphQL and still owe standard clients real JMAP (§3.1) | high |
| A2 | Source of truth for data types | A Rust derive (`#[derive(KinObject)]`) producing a static `TypeDescriptor`; `cargo xtask schema` writes SQL, SDL, Cedar schema, JSON Schema, OpenAPI, MCP tool list and client-store SQL into `spec/generated/`, checked in and diffed in CI (§11) | A schema file (TypeSpec, a Lexicon-style JSON, Smithy): needs a second toolchain and has no Rust, JMAP or Postgres emitters; TypeSpec's GraphQL emitter is 0.5.0 and four months old **[V]** | medium-high |
| A3 | GraphQL engine | `async-graphql` 7.2.1 + `async-graphql-axum` 7.2.1 (axum ^0.8.1), schema built at runtime with `async_graphql::dynamic` from the descriptors; features `dynamic-schema`, `dataloader` | `juniper` 0.18.0: better maintained in 2026, but no runtime schemas, no extension hooks, no complexity limits, no federation (§1.5); keep it as the fallback engine | medium |
| A4 | Database-generated GraphQL (Hasura, PostGraphile, pg_graphql, Supabase, seaography) | Do not use. Borrow ideas only | They read plaintext columns and enforce permissions in Postgres or their own metadata; Kin's rows are sealed and Kith decides. pg_graphql is not offered by RDS, Aurora, Azure Flexible Server, DigitalOcean, Cloud SQL, AlloyDB or Crunchy Bridge **[V]** | high |
| A5 | Kith enforcement in Rust | A `kith-graphql` crate: an async-graphql `Extension` for root fields, introspection and `__typename`; a `Guard` for `@auth` fields with the parent row as resource; row helpers for `@auth` types; a start-up check against the Cedar schema (spec §9.7). Fail closed when Cedar reports evaluation errors | Do it in each resolver by hand: the default deny of root fields is then a convention, not a mechanism | high |
| A6 | Where that crate lives | Upstream in Kith (`crates/kith-graphql`), with a new `spec/test-vectors/graphql.json` that JS, Python and Rust all run; Kin keeps only its context provider and SQL filters | In Kin: Kith's spec promises identical behaviour across its middlewares (§4.5), which only Kith's own test suite can guarantee | medium-high |
| A7 | Cedar action names | Protocol-neutral `<Type>.<verb>` (`Email.query`, `Email.update`, `Task.create`), shared by JMAP methods, GraphQL root fields (through `@auth(action:)`) and MCP tools | Kith's default `Query.<field>`: a JMAP method has no field name, and a delegation cap could not say "everything about Email, on any protocol" | medium |
| A8 | Ids | One opaque, globally unique, type-prefixed id per object (`jmap.md` D15), used verbatim as JMAP `Id` and GraphQL `Node.id` | Relay-style base64 of (type, account, id): two ids per object, and GitHub had to migrate every client off its first global id format **[V]** | medium-high |
| A9 | Sync through GraphQL | Expose JMAP's model: `state` on every list, generated `<type>Changes(sinceState)` and `<type>QueryChanges` fields, and a `stateChanged` subscription that carries hints, not data | Live queries or AppSync-style delta tables: polling costs, and AWS itself now tells DataStore users to move to Apollo Client and switch conflict resolution off **[V]** | high |
| A10 | GraphQL transports | GraphQL over HTTP (September 2026 edition), `graphql-transport-ws` over WebSocket, GraphQL over SSE (distinct-connections mode) as a small Kin adapter; no multipart uploads | WebSocket only: no serverless story (R20) and no plain-HTTP fallback | high |
| A11 | Sealed data in GraphQL | One schema in both places. Readable metadata as fields; content grouped in a nullable `content` object; a `sealed` envelope object; the same schema executed by the SDK and the local bridge over the decrypted replica | Two schemas (server and local): two code paths, and third-party code written against one breaks on the other | medium-high |
| A12 | Extensibility | v1: no server-side plugin code; plugin data through JMAP Object Metadata, readable in GraphQL; plugin types and actions declared in a manifest (R15) and registered at run time under a namespace; federation subgraphs only later | Federation from day one: the router is Elastic-licensed (Apollo) or a second service (Cosmo, Hive), and the vendor-neutral Federation specification is at Stage 0 **[V]** | medium |
| A13 | Abuse controls | Depth 12, document 32 KiB, aliases 30, a node-count cost model with `first`/`last` capped at 100, cost-based rate limits with RateLimit headers, introspection for authenticated callers, DataLoaders in every generated resolver, trusted documents for first-party and MCP operations | Persisted-only for everyone: kills the "API for free" exploration that GitHub, Shopify and Linear allow | medium-high |
| A14 | CSRF | Bearer tokens in `Authorization` for every non-browser client; for the web client's cookie session (`kith.md` D9, `client.md` D12), accept only `application/json` POSTs, refuse GET mutations, require a custom header on anything else, and check `Origin` on WebSocket upgrades | Rely on SameSite cookies alone: does not cover same-site subdomains of customer domains | high |
| A15 | Developer experience | GraphiQL behind sign-in, generated reference docs, `graphql_client` and `gql.tada`/GraphQL Code Generator recipes, a generated MCP server on `rmcp` 3.11 (MCP 2026-07-28), Standard Webhooks signatures | A hand-written SDK per language: years of work that codegen gives away | medium-high |

### 0.2 How this fits the other reports

- **`product.md` §10.3** chose JMAP as the one full API, with a small REST surface, webhooks and MCP, and no
  private API for the web client. I keep all of that and add GraphQL as a *generated public* surface, which the
  owner asked for in message 12. The web client still uses only public APIs: JMAP.
- **`client.md`** builds the web client on JMAP (over WebSocket per RFC 8887 when the session advertises it,
  otherwise HTTP `POST` plus the event source) and SQLite on OPFS (decisions 4 and 6), and says the web client
  does not use GraphQL (its R19 row). Nothing here changes that; the local GraphQL of §5 is an optional, lazily loaded module
  for plugins and third-party code.
- **`kith.md`** decision 7 (one Cedar decision per container per JMAP call, SQL filters for rows, a batch
  evaluator for pages) applies unchanged to GraphQL resolvers (§2.6). Decision 5 (string-only ACL attributes,
  caller facts in `context.caller`) shapes the context provider of §2.4.
- **`kith.md` D9 and `client.md` D12** both now choose a backend-for-frontend cookie session for the web
  client, with an `X-Kin-Request` header on every API call and an `Origin` check on WebSocket upgrades
  (`client.md` §8.5). The GraphQL endpoint must apply the same rules to cookie-authenticated requests (§7.12);
  third parties use bearer tokens.
- **`e2ee.md`** (published while I wrote this; I first read its drafts) says in §7.10 that a server-side
  resolver over a sealed account returns readable metadata and sealed bytes only, and that the SDK and the bridge
  can serve the same schema locally. §5 follows it, including its field list (§12) and its sealed JMAP profile
  (§7.2 to §7.4).
- **`realtime.md`** (published while I wrote this) owns the bus and the hub (D1 to D5, D15). It already treats
  `graphql-transport-ws` as a third WebSocket subprotocol of its hub, carrying the same doorbells (§5.11); §4.3 and
  §9 follow its heartbeat interval and adapters.
- **`offline.md`** (published while I wrote this): D3 makes `kin-app.json` the single app manifest, D9 defines the
  idempotency key and D11 requires per-object `ifUnchangedBy` preconditions and forbids `ifInState` on mail. GraphQL
  adopts all three (§6.2, §7.11, §4.2, §11.2, §12).
- **`storage.md`** §7.11 (one type registry shared by JMAP, GraphQL and the change log; calendars, contacts, tasks
  and notes in one `record` table) is where the descriptors' type codes and storage mapping land (§11.2).
- **`versioning.md`** §10.4 defines the GraphQL `Version` type and its mutations; I adopt it with one naming fix (§9).
- **`ecosystem.md`** reports the same async-graphql health finding (no release since January, no push since April).
- **`jmap.md`** D11 (modseq state strings), D13 (a shared `jmap-types` crate), D15 (type-prefixed ids) and §9.9
  (Object Metadata for plugin data) are inputs to the type-definition mechanism of §11.
- **`inspiration.md` §5.4** says JMAP already gives what people want from GraphQL. For the first-party client I
  agree. For third-party reach I do not: the APIs developers cite in 2026 (GitHub, Shopify, Linear, GitLab) are
  GraphQL, and its tooling (typed codegen, playgrounds, MCP gateways) is what "a good API" means to most of them.
- **`conventions.md`** (sqlx with literal SQL, embedded migrations, `kin-*` crate layout, edition 2024) is
  respected: the generator writes literal SQL files and the new crates are `kin-schema`, `kin-schema-derive` and
  `kin-graphql`, plus `kith-graphql` upstream.
- **One disagreement with Kith's shipped middlewares.** Both take a Cedar decision's `allowed` flag and ignore its
  `errors` (`packages/js/src/graphql.ts:120-123`, `packages/python/src/kith/graphql.py:79-80`) **[V]**. Cedar
  skips a `forbid` whose condition errors, so a request can be allowed with an error attached (`kith.md` §2.3
  reproduced this). The Rust middleware of §2 denies when `errors` is non-empty; the JS and Python packages
  should do the same.

---

## 1. What "the API comes for free" means, and the tools that deliver it

### 1.1 Three different promises

| Kind | How the API appears | Where permissions live | Examples |
|---|---|---|---|
| **Database-derived** | Introspect tables, views, foreign keys and functions; generate CRUD types, filters, pagination and subscriptions | Postgres grants and row-level security, or the engine's own role metadata | Hasura, Nhost, PostGraphile, pg_graphql, Supabase, seaography |
| **Declarative model** | Write types (with relations and access rules) in a modelling language; the tool creates the tables and the API | Expressions in the model | Exograph, Firebase SQL Connect, Jazz, Convex, AT Protocol Lexicons |
| **Code-first** | Annotate host-language types; the library derives the schema and dispatches to resolvers you write | Your code (guards, middleware) | async-graphql, juniper, Strawberry, Pothos |

Kin cannot take the first kind, for four reasons that each stand alone:

1. **Sealed storage.** Content columns hold ciphertext (`e2ee.md` §12). A database-derived API
   would publish ciphertext columns and could filter on none of them.
2. **Authorization is Kith's.** Those engines enforce Postgres RLS or their own permission metadata. Kin would
   maintain two policy systems and keep them equivalent forever.
3. **JMAP semantics are not table CRUD.** State strings, `/changes` with tombstones, `/queryChanges`, PatchObject
   and `ifInState` (RFC 8620 §5.1 to §5.6) are behaviour, not columns.
4. **Managed Postgres.** The owner's targets are DigitalOcean, AWS and Azure. Of the managed services whose
   extension lists I checked, only Supabase and Neon offer pg_graphql (§1.3).

So "free" for Kin is the second and third kinds combined, inside Rust: a declarative descriptor per type (§11),
compiled into code-first GraphQL.

### 1.2 The tools, one by one

Health is judged from release and commit feeds fetched today (`$W/A/*.atom`, `$W/A/*LICENSE*`).

| Tool | What it is | Licence | Health, late 2026 | Permissions model | Fits a Rust server on plain managed Postgres? |
|---|---|---|---|---|---|
| **Hasura v2** (graphql-engine) | Haskell server that introspects Postgres and serves CRUD GraphQL, live queries and streaming subscriptions | Apache-2.0 **[V]** `$W/A/gh_hasura_graphql-engine_LICENSE.txt` | Patched: v2.51.9 and v2.50.10 on 2026-11-19; LTS line v2.50 planned to be supported until December 2028 **[V]** `hasura_v2_versioning.html`. Allow lists, introspection control, API limits and multiple JWT secrets are Enterprise Edition features **[V]** `hasura_v2_ee.html` | Per-role row filters, column lists and presets in Hasura metadata; session variables from JWT claims | A separate service with its own permission language; needs `pgcrypto` in the metadata database **[V]** `hasura_v2_pgreq.html`. No |
| **Hasura v3 / DDN** | Rust engine (`package.license = "Apache-2.0"` **[V]** `gh_hasura_v3_Cargo.toml:6`) driven by OpenDD metadata, talking to data connectors over the NDC protocol | Engine Apache-2.0; authoring through Hasura DDN | Metadata is meant to be authored in Hasura's cloud; private data planes require an enterprise contract **[V]** `hasura_v3_private_ddn.html`. `ndc-postgres` last released v3.1.0 on 2025-08-01 **[V]**. Hasura presents PromptQL as the successor to GraphQL for AI work **[V]** `hasura_blog_promptql.html` | `TypePermissions` (allowed fields per role) and `ModelPermissions` (row filters) **[V]** `hasura_v3_perms.html` | No: three services, cloud-centred tooling, and the vendor's focus has moved |
| **Nhost** | Hosted and self-hostable bundle: Postgres, Hasura v2, auth, storage, functions | MIT **[V]** | Very active (commits and releases on 2026-11-20 and 21). Building **Constellation**, a Go replacement for Hasura CE's request path, labelled alpha **[V]** `nhost_constellation_README.md` | Hasura's | No, for the same reasons as Hasura |
| **PostGraphile v5** | Node.js server (Grafast planner) that builds GraphQL from a Postgres schema | MIT **[V]** | 5.0.0 on 2026-03-24, 5.2.1 current **[V]** `npm_postgraphile_full.json`; Node 22 or later **[V]** `pgl_requirements.html`; live queries planned for a later V5 release **[V]** `postgraphile-v5-live-queries.html` | Postgres roles and RLS, with JWT claims set as settings | Works on any Postgres, but a Node service whose authorization is RLS. No |
| **pg_graphql** | Postgres extension in Rust (pgrx 0.19.2, PG 14 to 18) that answers GraphQL inside the database | Apache-2.0 **[V]** | v1.6.3 on 2026-11-02 **[V]** | Grants decide which types and fields exist; RLS decides rows; introspection off by default **[V]** `pg_graphql_docs_security.md` | Not available on the owner's targets (§1.3). No |
| **Supabase** | Postgres plus PostgREST (v16.6), pg_graphql, auth (MIT), Realtime (Elixir), Storage | Apache-2.0 for the platform repository **[V]** | Very active; self-hosted v0.8.4 on 2026-11-05; Realtime v2.174.0 on 2026-11-20 **[V]** | RLS throughout | A platform to adopt, not a library; RLS again. No |
| **Grafbase** | Rust federation gateway and platform | MPL-2.0 **[V]** | Acquired by The Guild; platform sunset; gateway in maintenance mode and due to be archived by the end of May 2026; last commit 2026-05-11 **[V]** `gh_grafbase_grafbase_README.md` | Gateway-level | Dead end |
| **Exograph** | Rust server generating Postgres tables and GraphQL from `.exo` models, with `@access` boolean expressions | Business Source License 1.1, forbidding use to offer a backend as a service; becomes Apache-2.0 on 2028-02-28 **[V]** `gh_exograph_exograph_LICENSE.txt:10-23` | v0.29.1 on 2026-04-28; dependency bumps since **[V]** | `@access(expr)` on types and fields **[V]** `exo_access2.html` | Not open source today; an interesting precedent for model-to-tables-and-API in Rust |
| **Tailcall** | Rust GraphQL runtime composing REST, gRPC and GraphQL | MIT OR Apache-2.0 (crates); see health | `github.com/tailcallhq/tailcall` returned GitHub's not-found page today; the npm package's last release is 1.6.14 on 2026-01-22; the company's public work is ForgeCode, a coding agent **[V]** `tailcall_repo.html`, `npm_tailcall_full.json`, `tailcall_org.html` | Gateway-level | No |
| **WunderGraph Cosmo** | Federation router (Go), control plane, studio, schema registry | Apache-2.0 **[V]** `gh_wundergraph_cosmo_README.md:88-90` | Very active: router 0.375.0 on 2026-11-19 **[V]**. Cosmo Streams (formerly EDFS) feeds subscriptions from Kafka, NATS or Redis so subgraphs stay stateless **[V]** `cosmo_edfs.html` | Router-level authorization directives; MCP gateway | Only if Kin ever federates (§6); its event-driven subscriptions are the closest precedent for R18 |
| **AWS AppSync** | Managed GraphQL on AWS, resolvers in JavaScript or VTL, plus AppSync Events (managed WebSocket pub/sub) | Proprietary service | Active. $4.00 per million operations, $2.00 per million real-time updates, $0.08 per million connection-minutes **[V]** `appsync_pricing.html` | `API_KEY`, `AWS_LAMBDA`, `AWS_IAM`, `OPENID_CONNECT`, `AMAZON_COGNITO_USER_POOLS` **[V]** `appsync_authz.html` | Not self-hostable; at most a push adapter (R18), which the realtime research owns |
| **Apollo Router and Federation** | Rust router and the Federation 2 composition libraries | Router: Elastic License 2.0 **[V]** `gh_apollographql_router_LICENSE.txt`; federation packages: ELv2 or an MIT-compatible licence per package **[V]** | Router v2.19.1 on 2026-11-16; federation 2.14.5 on 2026-11-20 **[V]**. Enterprise features need a GraphOS licence fetched from Apollo Uplink **[V]** `apollo_router_license_doc.html` | Router directives; GraphOS policies | ELv2 is not an open-source licence; a self-hosted Apache-2.0 suite should not require it |
| **GraphQL Composite Schemas** (now "GraphQL Federation") | The vendor-neutral specification for composing subgraphs | MIT **[V]** | Renamed on 2026-09-21; README marks it Stage 0 (Preliminary); still changing on 2026-11-12 (`@interfaceObject`, field selection maps) **[V]** `gh_graphql_composite-schemas-spec_README.md`, `_commits.atom` | Out of scope of the spec | Watch it; do not build on it yet |

Two smaller observations from the same data: Hive Router and Hive Gateway (The Guild) document a full
gateway security kit (CSRF prevention, demand control, max depth, aliases, tokens, persisted documents) **[V]**
`hive_router.html`, which is a useful checklist for §7; and seaography is covered with the Rust libraries below.

### 1.3 Managed Postgres and pg_graphql

I searched each provider's published extension list (saved under `$W/A/ext_*.html`; each page lists `pgvector`,
`postgis` and `pgcrypto`, so they are the real lists) **[V]**:

| Service | pg_graphql offered |
|---|---|
| Amazon RDS for PostgreSQL | no |
| Amazon Aurora PostgreSQL | no |
| Azure Database for PostgreSQL Flexible Server | no |
| DigitalOcean Managed PostgreSQL | no |
| Google Cloud SQL for PostgreSQL | no |
| Google AlloyDB | no |
| Crunchy Bridge | no |
| Neon | yes |
| Supabase | yes |

### 1.4 What I measured

**async-graphql and juniper on `wasm32-unknown-unknown`** (`$X/wasmsize`, `$X/sizes.txt`). Release profile with
`opt-level = "z"`, fat LTO, one codegen unit, `panic = "abort"`, symbols stripped; no `wasm-opt` (not installed),
so a production build would be some 10 to 20% smaller **[R]**. Every module has **zero imports** (it needs no
JavaScript glue and no host functions) and executes correctly in Node 25's WebAssembly engine **[M]**.

| Build | What it contains | Raw | gzip -9 | brotli -q 11 | Schema build + execute, per run |
|---|---|---|---|---|---|
| `base` | `serde_json` only (the floor) | 60,235 | 27,682 | 24,167 | n/a |
| `agsmall` | async-graphql 7.2.1, one field | 606,021 | 189,434 | **141,045** | 0.09 ms |
| `agdyn` | 7.2.1 dynamic schema built from a three-type descriptor table | 661,034 | 209,791 | **155,650** | 0.15 ms |
| `agmail` | 7.2.1 derive schema shaped like mail: 14 types, Node interface, Relay connections, input objects, a mutation, depth and complexity limits | 880,753 | 254,842 | **180,408** | 0.26 ms |
| `agmail8` | the same with async-graphql 8.0.0-rc.5 | 871,962 | 253,449 | **183,553** | 0.20 ms |
| `jnsmall` | juniper 0.18.0, one field | 361,097 | 131,059 | **105,715** | 0.05 ms |

Bytes; timings on an Apple M4 Max under Node 25.1.0, averaged over 200 runs, and they include building the
schema each time. For comparison, graphql-js is 41,754 bytes gzipped (16.11.0) and 60,819 (17.1.0) as JavaScript
**[V]** `$W/D/bundlephobia/`, and the `@cedar-policy/cedar-wasm` 4.15.0 web build is 1,464,410 bytes gzipped
**[V]** `$W/D/wasm_gzip_sizes_measured.txt`.

The mail schema returned the sealed message's `subject` as `null` while its `sealed` flag was `true`, and the
mutation returned a `stateMismatch` set error for a stale `ifInState` **[M]**; both behaviours are designed in §3
and §5.

**Kith's GraphQL mapping in Rust** (`$X/kithgql`, §2.4): 8 of 8 checks pass, the seven tests of
`packages/js/src/graphql.test.ts` re-run against async-graphql plus one more; a request with four Cedar decisions
takes 0.25 ms in a release build **[M]**.

### 1.5 The Rust libraries

From the crates.io API snapshots in `$W/crate_*.json` and `$W/C/crates/`, repository feeds in `$W/gh/` and
`$W/D/gh/`, and the crate sources downloaded for the experiments (`$X/cargo-home/registry/src/`) **[V]**:

| Crate | Version (date) | Licence | Health | What matters for Kin |
|---|---|---|---|---|
| `async-graphql` | **7.2.1** (2026-01-20); 8.0.0-rc.5 (2026-04-21) | MIT OR Apache-2.0 | 35.2 M downloads, 4.5 M recent. Repository pushed last on **2026-04-21**; 260 open issues **[V]** `$W/gh/api_async-graphql.json`. A November 2025 issue asked whether it was still maintained; the author added a second maintainer **[V]** `$W/D/gh/ag_issue_1762.html`. 8.0 has sat at release candidate for seven months | Static (derive) and **dynamic** schemas; `Extension` hooks (`request`, `subscribe`, `prepare_request`, `parse_query`, `validation`, `execute`, `resolve`) **[V]** `extensions/mod.rs:383-446`; `Guard` evaluated inside the resolver with `self` and the arguments in scope **[V]** `async-graphql-derive-7.2.1/src/object.rs:948-964`; `DataLoader` (`load_one`, `load_many`) **[V]** `dataloader/mod.rs:193-304`; `limit_depth`, `limit_complexity`, `limit_recursive_depth`, `limit_directives`, `disable_introspection`, `disable_suggestions`, `enable_federation` **[V]** `schema.rs:80-250` (`limit_aliases` only in 8.0 **[V]**); WebSocket protocols `graphql-transport-ws` and the legacy `graphql-ws` **[V]** `http/websocket.rs:23`; `multipart/mixed` subscriptions (Apollo's protocol) **[V]** `http/multipart_subscribe.rs`; multipart uploads; an APQ extension. No SSE transport and no `@defer`/`@stream`. wasm32: 7.2.0 broke it, 7.2.1 fixed it **[V]** `ag_issue_1787.html`, `ag_issue_1788.html`; measured working above |
| `async-graphql-axum` | 7.2.1 | MIT OR Apache-2.0 | as above | Requires `axum ^0.8.1` **[V]** `$W/E/aga-7.2.1-deps.json` |
| `juniper` | **0.18.0** (2026-10-30) | BSD-2-Clause | Active: releases of every integration on 2026-10-30, six performance commits on 2026-11-09 **[V]** `$W/D/gh/graphql-rust_juniper.commits.atom` | Code-first, async and sync execution, subscriptions through `juniper_graphql_ws` 0.6.0, axum through `juniper_axum` 0.4.0; README claims the October 2021 specification **[V]**. I found no runtime schema API, no extension or middleware hooks, no complexity analysis and no federation support in its source (`$X/cargo-home/.../juniper-0.18.0/src`) **[V]** |
| `seaography` | 1.1.4 (2025-02-14); 2.0.0-rc.9 (2026-06-18) | MIT OR Apache-2.0 | Commit on 2026-11-20 **[V]** | Generates a CRUD GraphQL schema from SeaORM 2.0 entities on async-graphql's dynamic engine (it depends on `async-graphql ~7.0.17` with `dynamic-schema`) **[V]** `gh_seaography_Cargo.toml:26`. Proof that the dynamic engine carries generated schemas; wrong model for Kin (table CRUD, offset/cursor filters of its own) |
| `sea-orm` | 2.0.4 (2026-09-27) | MIT OR Apache-2.0 | Active | Not needed: `conventions.md` chose `sqlx` with literal SQL |
| `cynic` | 3.14.0 (2026-07-12) | **MPL-2.0** | Active; repository moved to Codeberg **[V]** | Typed client queries from Rust structs checked against an SDL; file-level copyleft is acceptable for SDK users but not ideal for an SDK Kin ships |
| `graphql_client` | 0.16.0 (2026-01-15) | Apache-2.0 OR MIT | Steady | Codegen from `.graphql` documents; works in WASM **[R]**; the better fit for a Kin-published Rust SDK |
| `graphql-ws-client` | 0.13.0 (2026-03-29) | Apache-2.0 | Steady | `graphql-transport-ws` client for Rust |
| `apollo-compiler` | 1.33.1 (2026-10-20); 2.0.0-beta.2 | MIT OR Apache-2.0 | Active | Parser and validator; useful in CI for schema diffs and for validating trusted documents |
| `rmcp` | 3.11.0 (2026-11-17) | Apache-2.0 | Very active | Implements MCP `2026-07-28`, including stateless Streamable HTTP **[V]** `$W/C/rmcp/README.md:16-41` |
| `utoipa` / `schemars` | 6.0.0 (2026-09-22) / 1.2.3 (2026-10-12) | MIT OR Apache-2.0 / MIT | Active | OpenAPI 3.1 and JSON Schema emission for the REST surface and MCP tool schemas |
| `cedar-policy` | 4.15.0 (2026-11-16); Kith pins 4.13 | Apache-2.0 | Active | Through `kith-core` |

**Recommended Rust stack [P]:** `async-graphql = { version = "=7.2.1", default-features = false, features =
["dynamic-schema", "dataloader"] }` and `async-graphql-axum = "=7.2.1"`; the schema assembled at start-up with
`async_graphql::dynamic` from the type descriptors (§11); the Kith extension of §2; a hand-written SSE adapter
(about 60 lines over `Schema::execute_stream` and axum's `Sse`); `apollo-compiler` in CI; `rmcp` for MCP;
`utoipa` and `schemars` for OpenAPI and JSON Schema; `graphql_client` in any Rust SDK Kin publishes.

Why pinned 7.2.1 and not 8.0: the RC has not moved since April, it removes features (CBOR, BSON, several
validators and integrations) **[V]** `async-graphql-CHANGELOG.md:8-50`, and my measurement shows no size gain for
Kin's shape of schema (183.6 KB against 180.4 KB brotli) **[M]**. Revisit when 8.0.0 is final; its `limit_aliases`
is the one feature to want, and §7 shows how to get it on 7.2.1.

Why async-graphql despite the maintenance risk: it is the only Rust engine with runtime schemas (needed for the
generator and for plugins), request extensions (needed for Kith's default deny), built-in limits, DataLoader and
federation. Containment [P]: Kin's code touches only the dynamic builder, `Extension`, `Guard`, `DataLoader` and
`Schema::execute`/`execute_stream`, all behind `kin-graphql`; generated code is the bulk of the GraphQL layer, so
moving to juniper or to a fork means rewriting one adapter crate. Budget a fork if 2027 brings no 8.0 release.

---

## 2. How Kith expects GraphQL to be authorized, and the Rust counterpart

### 2.1 The mapping, exactly

Spec §4.5 (`spec/04-authorization.md:132-168`) and the two implementations, `kithGraphQL(schema, {engine})` in
`packages/js/src/graphql.ts:101-166` and `KithMiddleware(engine)` in `packages/python/src/kith/graphql.py:54-135`
**[V]**:

| What | Cedar action | Cedar resource | Cedar context | When |
|---|---|---|---|---|
| Every root field of `Query`, `Mutation`, `Subscription` | `"<Root>.<field>"`, or the `action` of an `@auth(action: "…")` on that field (`graphql.ts:137`) | `Operation::"<Root>.<field>"` (always the field coordinate, even when the action is overridden, `graphql.ts:146`) | the field's arguments, plus `operationType` (`query`, `mutation`, `subscription`) and `field` (`"<Type>.<field>"`) (`graphql.ts:144`) | Always: **default deny** |
| An object field marked `@auth` (or listed in `fields`, or every field with `mode: "all"`) | `"<Type>.<field>"` or the directive's `action` | the parent object, converted by `toResource(typeName, parent)` | same as above | When marked |
| Every object of a type marked `@auth` at type level (or listed in `rowLevel`) | `"<Type>.read"` | the object | `operationType` and `field` only (`graphql.ts:155`) | After the field's resolver returns: lists are filtered; a denied single object becomes `null` plus a `FORBIDDEN` error (`onDeny: "null"` drops the error) |

The resource conversion (`defaultToResource`, `graphql.ts:71-77`; Python `default_to_resource`, `graphql.py:44-47`):
type name as the entity type, `id` (or `_id`) as the entity id, and every string, number and boolean property as
an attribute. Spec §4.2 adds the value rules every implementation must apply: drop nulls, stringify non-integer
numbers, treat `2.0` as the integer 2, and never let an id's characters change what it names
(`04-authorization.md:83-92`) **[V]**; kith-core implements them in `cedar_value` (`crates/kith-core/src/authz.rs:142-153`) **[V]**.

Other rules **[V]**:

- **No principal** → `UNAUTHENTICATED`, unless an `anonymous` principal is configured (`graphql.ts:140-143`).
- `__typename` is always allowed, because client libraries add it to every selection set (`04-authorization.md:145-147`).
- Introspection (`__schema`, `__type`) is open by default; `introspection: "authenticated"` requires a principal
  or the anonymous one (`04-authorization.md:148-150`, `graphql.ts:79-95`, `108-112`).
- Errors: `GraphQLError("Not authorized: <action>", {extensions: {code: "FORBIDDEN", action}})` (`graphql.ts:97-99`).
- **Delegation first** (§4.4, `04-authorization.md:126-130`): when the principal carries `caps`, the action and the
  resource's `Type::"id"` text must match a capability, or the answer is deny with reason `delegation:cap`
  (`authz.rs:326-330`); otherwise `context.actor` is set and Cedar decides. Capability matching is a glob where a
  trailing `*` is a prefix match (`crates/kith-core/src/session.rs:102-117`) **[V]**.
- **The directive**: `directive @auth(action: String) on FIELD_DEFINITION | OBJECT` (`graphql.ts:32-35`).
- **Scaling** is planned through partial evaluation pushed down into SQL (`04-authorization.md:162-168`); not
  implemented in v0.3.0 (`kith.md` §3.5).

**What "default deny" means here.** Only root fields are denied by default. A field below the root is reachable
once its root field was allowed, unless its type or the field carries `@auth`. So a schema whose types forget
`@auth` leaks rows through any allowed root field. Kith's spec §9.4 (draft) makes this checkable: a generator
derives every implied action, and a middleware given a schema block must refuse to start when the GraphQL
schema implies an action the block does not declare (`spec/09-schemas.md:149-181`, `306-309`) **[V]**.

### 2.2 What the conformance vectors require

`spec/test-vectors/authz.json` (46 lines) holds one bundle, **6 membership cases** and **14 decisions** **[V]**.
They pin: explicit, nested and rule-based groups; roles of groups; an AAL-dependent dynamic role
(`billing-admin` needs `finance` and `strong`); the fixpoint (`vip` depends on a role that depends on groups);
context conditions (`context.amount < 10000`); a row-level permit on `resource.ownerEmail == principal.email`;
a float attribute (`12.5`) and a `null` in a resource that must not break the decision; an integral float
(`aal: 2.0`, `amount: 500.0`) treated as an integer; a resource id with non-ASCII, quotes, a backslash and an
emoji; and four delegation cases (a cap allows, a cap is missing, a cap is present but a `forbid` on
`context has actor` wins, and a non-ASCII resource prefix that must not match its ASCII look-alike). Rust, JS and
Python each run them (`authz.rs:449-478`, `packages/js/src/authz.test.ts:6`, `packages/python/tests/test_vectors.py:8`) **[V]**.

**What they do not pin is GraphQL.** No vector mentions a GraphQL operation. GraphQL behaviour is fixed only by
each package's own tests against the shared `examples/graphql/schema.graphql`, `examples/graphql/data.json` and
`examples/policy/bundle.template.json`: seven tests in `packages/js/src/graphql.test.ts:37-99` and their
Python twins in `packages/python/tests/test_graphql.py` **[V]**. A Rust port therefore has to re-run those tests
by hand, which is what I did.

### 2.3 Known gaps in the shipped middlewares

From Kith's own roadmap **[V]** `docs/roadmap.md`:

| Gap | Line | Consequence for Kin |
|---|---|---|
| The row check looks only at the named return type, so interfaces and unions skip it | 424-425 | `node(id:)` returns `Node`, so a JS server would not row-check it. The Rust design checks rows in the loaders, by concrete type |
| `subscribe` is not wrapped, only `resolve` | 425 | Subscription root fields are not authorized at subscribe time in JS. Rust: a guard at stream creation plus a re-check per event (§2.4) |
| Code-first schemas without `astNode` carry no `@auth` | 425-426 | Irrelevant for a generated schema: the generator passes actions explicitly |
| A non-array iterable is treated as one object; Python ignores `@auth` on `extend type` | 202-203 | Rust filters `Vec<T>` explicitly |
| The middleware does not consult a revocation follower | 303, 319 | Kin checks revocation before building the principal (`kith.md` §2.2) |
| `errors` ignored (my finding, §0.2) | `graphql.ts:120-123` | Rust denies on errors |

### 2.4 The Rust counterpart

Components [P], all verified to compile and run against async-graphql 7.2.1 and kith-core v0.3.0 **[M]**
(`$X/kithgql/src/kith_graphql.rs`, 162 lines; test program `$X/kithgql/src/main.rs`, 158 lines):

| Kith rule | async-graphql mechanism | Why this mechanism |
|---|---|---|
| Root fields, default deny | `KithExtension: ExtensionFactory` (works for derive and dynamic schemas alike: both build a `ResolveInfo` per field, `dynamic/resolve.rs:236` **[V]**); its per-request `Extension::resolve` hook acts on top-level fields (`info.path_node.parent.is_none()`), builds the context from `info.field.arguments` with variables resolved (captured in `prepare_request`), and calls `Engine::authorize` on `Operation::"<Root>.<field>"` | An extension sees every field of every operation, so a root field cannot be forgotten. Guards are per object and could be |
| Subscriptions | Before the stream is created: a type-level guard on the `Subscription` root (derive API), or the same check at the top of the generated subscription resolver (dynamic API). After: the extension's `resolve` hook runs again for **every event** | async-graphql's derive puts the guard before `create_field_stream` and calls the `resolve` hook per message (`async-graphql-derive-7.2.1/src/subscription.rs:306-360`); the dynamic path also builds a `ResolveInfo` per event (`dynamic/subscription.rs:252`) **[V]**. The per-event check also cuts off a revoked or downgraded session mid-stream |
| `@auth` fields | Derive API (tested): `KithField::new("Invoice.internalNotes", &self.0)` as a field guard. Dynamic API (Kin's generated schema): the generator wraps the field's resolver closure with the same check, taking the parent from `ctx.parent_value.try_downcast_ref::<Row>()` | The guard expression is spliced into the generated resolver after argument extraction, so `self` (the parent row) and the arguments are in scope **[V]** (`object.rs:948-964`); the dynamic API hands every resolver its parent value (used in my `agdyn` build **[M]**). The extension cannot do this: it never sees the parent value |
| `@auth` types (rows) | `Kith::filter_rows(ctx, "Invoice", field, rows)` and `Kith::check_row(...)` called by the generated resolvers and loaders, on full rows before projection | By the time an extension's `resolve` hook returns, the field is already a projected `Value` holding only selected fields; Cedar needs the row's attributes whether selected or not |
| `__typename`, introspection | In the extension: pass `__typename`; for `__schema`/`__type` apply `Introspection::Authenticated` | Same semantics as JS and Python |
| Fail closed | `allowed && errors.is_empty()`; an `Err` from `authorize` is a deny | §0.2 |
| Start-up check | Walk `Schema::registry()` (or the descriptors) and refuse to start when a root field or `@auth` field implies an action absent from Kin's Cedar schema | Spec §9.7's MUST, ahead of Kith implementing §9 |
| Audit | `on_decision(principal, action, resource, allowed, reasons)` callback, as in JS | Feeds Kin's audit log |

The core of the tested code, trimmed (the full file is in `$X/kithgql/src/kith_graphql.rs`):

```rust
use async_graphql::extensions::{Extension, ExtensionContext, ExtensionFactory,
                                NextPrepareRequest, NextResolve, ResolveInfo};
use async_graphql::{Context, Error, ErrorExtensions, Guard, Name, Request, ServerError,
                    ServerResult, Value, Variables};
use kith_core::authz::{Engine, Principal, Resource};
use serde_json::{json, Map, Value as Json};

pub struct Caller(pub Option<Principal>);            // request data: who is calling
pub trait ToResource { fn to_resource(&self) -> Resource; }   // emitted per type by the generator

pub struct Kith {
    pub engine: Engine,
    pub anonymous: Option<Principal>,
    pub introspection: Introspection,                 // Open | Authenticated
    pub actions: HashMap<String, String>,             // "<Root>.<field>" -> @auth(action:)
    pub on_decision: Option<Box<dyn Fn(&Principal, &str, &Resource, bool, &[String]) + Send + Sync>>,
}

impl Kith {
    pub fn decide(&self, p: &Principal, action: &str, r: &Resource, ctx: &Json) -> bool {
        let d = self.engine.authorize(p, action, r, ctx);          // kith-core authz.rs:325
        let (ok, reasons) = match &d {
            Ok(d) => (d.allowed && d.errors.is_empty(), d.reasons.clone()),   // fail closed
            Err(e) => (false, vec![format!("error: {e}")]),
        };
        if let Some(f) = &self.on_decision { f(p, action, r, ok, &reasons); }
        ok
    }
    /// Row level: "<Type>.read" on each full row; lists are filtered.
    pub fn filter_rows<T: ToResource>(&self, ctx: &Context<'_>, ty: &str, field: &str, rows: Vec<T>)
        -> Result<Vec<T>, Error> { /* principal or UNAUTHENTICATED; decide per row */ }
    /// Row level, one object: denied is null + FORBIDDEN.
    pub fn check_row<T: ToResource>(&self, ctx: &Context<'_>, ty: &str, field: &str, row: Option<T>)
        -> Result<Option<T>, Error> { /* ... */ }
}

/// Field level: #[graphql(guard = "KithField::new(\"Invoice.internalNotes\", &self.0)")]
pub struct KithField<'a, T: ToResource> { action: &'static str, parent: &'a T }
impl<'a, T: ToResource + Sync> Guard for KithField<'a, T> {
    async fn check(&self, ctx: &Context<'_>) -> async_graphql::Result<()> {
        let kith = ctx.data_unchecked::<Arc<Kith>>();
        let p = kith.ctx_principal(ctx)?;                            // UNAUTHENTICATED if none
        let mut c = Map::new();
        for (name, v) in ctx.field().arguments()? {                  // variables already resolved
            c.insert(name.to_string(), v.into_json().unwrap_or(Json::Null));
        }
        c.insert("operationType".into(), json!(Kith::op_type(ctx)));
        c.insert("field".into(), json!(ctx.field().name()));
        if kith.decide(p, self.action, &self.parent.to_resource(), &Json::Object(c)) { Ok(()) }
        else { Err(forbidden(self.action)) }
    }
}

/// Root fields, introspection, __typename. ExtensionFactory::create runs once per request.
pub struct KithExtension(pub Arc<Kith>);
struct KithRequest { kith: Arc<Kith>, vars: Mutex<Variables> }

#[async_graphql::async_trait::async_trait]
impl Extension for KithRequest {
    async fn prepare_request(&self, ctx: &ExtensionContext<'_>, request: Request,
                             next: NextPrepareRequest<'_>) -> ServerResult<Request> {
        *self.vars.lock().unwrap() = request.variables.clone();
        next.run(ctx, request).await
    }
    async fn resolve(&self, ctx: &ExtensionContext<'_>, info: ResolveInfo<'_>,
                     next: NextResolve<'_>) -> ServerResult<Option<Value>> {
        if info.name == "__typename" { return next.run(ctx, info).await; }
        if info.name == "__schema" || info.name == "__type" { /* Introspection policy */ }
        if info.is_for_introspection || info.path_node.parent.is_some() { return next.run(ctx, info).await; }
        let Some(p) = self.kith.principal(ctx.data_opt::<Caller>()) else { return deny(unauthenticated()) };
        let key = format!("{}.{}", info.parent_type, info.name);             // "Query.invoices"
        let action = self.kith.actions.get(&key).cloned().unwrap_or_else(|| key.clone());
        let vars = self.vars.lock().unwrap().clone();
        let mut c = Map::new();
        for (name, v) in &info.field.arguments {
            let v = v.node.clone().into_const_with(|n: Name| vars.get(&n).cloned()
                .ok_or_else(|| ServerError::new(format!("variable {n} not defined"), None)))?;
            c.insert(name.node.to_string(), v.into_json().unwrap_or(Json::Null));
        }
        c.insert("operationType".into(), json!(match info.parent_type {
            "Mutation" => "mutation", "Subscription" => "subscription", _ => "query" }));
        c.insert("field".into(), json!(key));
        if !self.kith.decide(p, &action, &Resource::new("Operation", &key), &Json::Object(c)) {
            return deny(forbidden(&action));
        }
        next.run(ctx, info).await
    }
}
```

**Result of the run [M]** (`$X/target-native/release/kithgql`), with Kith's own example bundle, schema and data:

| Check (from `graphql.test.ts` unless marked) | Result |
|---|---|
| Unauthenticated `{ me { did } }` is rejected with `UNAUTHENTICATED` | ok |
| Billing reader (ada, AAL 1) sees `inv_1`, `inv_2`, `inv_3` with `internalNotes: null` and a `FORBIDDEN` error | ok |
| Billing admin (AAL 2) sees internal notes, pays 1,200; paying 25,000 **passed as a variable** is `FORBIDDEN` (the variable case is mine: it proves arguments reach the Cedar context after variable substitution) | ok |
| Staff member bob sees only `inv_2`; `invoice(id: "inv_1")` is `null` plus `FORBIDDEN` | ok |
| Delegated ada with caps `Query.*`, `Invoice.read`, `Mutation.*`: `me.actor` is the assistant, three invoices, payment forbidden by `no-delegated-mutations` | ok |
| `__typename` is always allowed, also unauthenticated and inside rows | ok |
| Introspection open by default; with `Authenticated`, `__schema` and `__type` need a principal; `__typename` still works | ok |
| (mine) A delegated token whose caps cover `Query.*` but not `Invoice.read` gets an empty list | ok |

The context provider [P]. Kith's mapping fixes `operationType` and `field` and the arguments; `kith.md` §2.3 puts
Kin's facts about the caller in `context.caller` (`did`, `subjects`, `adminOf`, `kind`) and the client in
`context.client` (`firstParty`, `scopes`). The Rust `Kith` gets one more member,
`context: Box<dyn Fn(&ExtensionContext<'_>) -> Map<String, Json> + Send + Sync>`, merged into every decision.
Spec §9.4 forbids arguments named `operationType`, `field`, `actor` or `kith`; Kin's generator should also
reserve `caller` and `client`.

### 2.5 Action names for Kin

Kith's default root action is the field coordinate (`Query.invoices`). Kin has two protocols over one service, so
I recommend protocol-neutral names, set on every generated root field with `@auth(action:)` [P]:

| Operation | JMAP method | GraphQL root field | MCP tool | Action |
|---|---|---|---|---|
| Read by id | `Email/get` | `Query.emails(accountId, ids)`, and `node`/`nodes` after dispatch | `email_get` | `Email.get` |
| Query | `Email/query` | `Query.emailSearch(...)` (a connection) | `email_search` | `Email.query` |
| Changes | `Email/changes` | `Query.emailChanges(sinceState)` | — | `Email.changes` |
| Query changes | `Email/queryChanges` | `Query.emailSearchChanges(...)` | — | `Email.queryChanges` |
| Create / update / destroy | `Email/set` (each of `create`, `update`, `destroy` decided separately) | `Mutation.createEmails`, `updateEmails`, `destroyEmails` | `email_update`, … | `Email.create`, `Email.update`, `Email.destroy` |
| Subscribe to changes | push `StateChange` | `Subscription.stateChanged(types)` | `subscriptions/listen` | `StateChange.subscribe` |
| Row check | (inside `/get`, `/query`) | type `Email @auth` | (inside tools) | `Email.read` |

Why: a delegation for an AI agent can then say `{"action": "Email.*"}` and mean the same thing on JMAP, GraphQL and
MCP; Kin's JMAP layer needs action names anyway and has no GraphQL field to borrow; and policy authors read one
vocabulary. The constraint to respect: when two GraphQL fields share an action, spec §9.4 requires their arguments
to agree. The generator guarantees it by deriving every surface's arguments from the same method definition, and
`node`/`nodes` keep their own action (`Node.get`, a permissive operation gate) followed by the type's row check.
The strongest alternative, Kith's default names, loses on the three points above; its advantage (no
`@auth(action:)` noise in the SDL) is cosmetic in a generated schema.

**Two gates, not one** [P], which is how `kith.md` decision 7 and Kith's GraphQL mapping fit together:

1. **The operation gate**, Kith's mapping verbatim: action `Email.query` on `Operation::"Query.emailSearch"`, with
   the arguments in context. It answers "may this principal, through this client, with these caps and this AAL,
   run this operation at all". Policies here look at `context.client.scopes`, `principal.aal`, `context.actor`.
2. **The data gate**, in the shared service layer that JMAP and GraphQL both call: action `Email.query` on the
   container (`Mailbox::"<id>"` with its flattened ACL attributes), once per container touched, as `kith.md` §2.3
   shows; rows are then filtered by SQL and confirmed by the batch evaluator (§2.6). The row-level `Email.read` of
   Kith's mapping is implemented by that SQL-plus-confirmation path, so it costs one decision per page, not one per
   row.

Example policies for the two gates [P] (strings-only ACLs as `kith.md` decision 5 recommends):

```cedar
@id("op-mail-read")
permit(principal, action in [Action::"Email.get", Action::"Email.query", Action::"Email.changes",
                             Action::"Email.queryChanges"], resource is Operation)
when { context has client && context.client.scopes.contains("kin.mail") };

@id("data-mailbox-read")
permit(principal, action in [Action::"Email.get", Action::"Email.query"], resource is Mailbox)
when { context has caller && resource has acl && resource.acl has mayReadItems &&
       resource.acl.mayReadItems.containsAny(context.caller.subjects) };

// The per-row confirmation of a page: the service puts the containers it was allowed into the context.
@id("row-email-read")
permit(principal, action == Action::"Email.read", resource is Email)
when { context has caller && context.caller has readableMailboxes && resource has mailboxIds &&
       resource.mailboxIds.containsAny(context.caller.readableMailboxes) };

@id("no-agent-destroy")
forbid(principal, action == Action::"Email.destroy", resource)
when { context has actor };
```

These policies parse under kith-core v0.3.0 and decide as described in eight cases (scope present and absent,
caller in and out of the ACL, row in and out of a readable mailbox, destroy with and without an actor) **[M]**
`$X/kithgql/src/bin/policies.rs`. The reasons come back as positional ids (`policy0`, …) because `Engine::new`
ignores `@id`, as `kith.md` §2.3 found; use `Engine::with_policy_set` for readable audit reasons.

### 2.6 Scaling row checks

Measured costs from `kith.md` §3.4: `Engine::authorize` costs 30 to 70 µs per call; a batch evaluator that builds
the entity store once costs 18 to 22 µs per row including the build; 500 rows take 9 ms **[V, from kith.md]**. My
run adds the end-to-end figure: a GraphQL request with one root decision and three row decisions takes 0.25 ms
**[M]**. For Kin's lists [P]:

1. The service layer turns the container decision into a SQL filter (`mailbox_id = ANY($1)` over the containers the
   caller may read), a superset of what the policies allow.
2. The page (at most 100 rows, §7.7) is confirmed with the batch evaluator, so `Email.read` holds per row exactly
   as Kith's mapping says.
3. Later, when Kith ships partial evaluation (`kith.md` §3.5: experimental `tpe` in cedar-policy 4.13), a CI test
   compares the residual policies with the hand-written filters.

### 2.7 Upstream or in Kin

**Upstream, in Kith** [P]: a `crates/kith-graphql` crate (async-graphql 7.2 behind a feature, so `kith-core` stays
free of it) holding `Kith`, `KithExtension`, `KithField`, the row helpers, the start-up check and the `@auth`
directive registration; and a new `spec/test-vectors/graphql.json` with the seven existing cases (operations,
expected data and error codes) that the JS, Python and Rust suites all run, plus cases for the gaps of §2.3
(interfaces, subscriptions, errors as deny). Reasons: §4.5 promises identical behaviour across implementations,
the owner maintains Kith, and every Kith user with a Rust GraphQL server needs the same code.

**In Kin**: the context provider (`caller`, `client`), the container-level data gate, the SQL filters, the
sealed-field rules of §5 and the action table emitted by the generator.

Sequence: build it in Kin's workspace for the first milestone so Kin is not blocked on a Kith release, then move
it to Kith together with the vectors before Kin's first public release, and depend on it by `rev` as `kith.md`
decision 1 recommends for `kith-core`.

---

## 3. JMAP and GraphQL together

### 3.1 Three ways to have both

| Option | What it means | For | Against | Verdict |
|---|---|---|---|---|
| **(a) JMAP primary, GraphQL as a second surface** over the same service layer, written by hand | JMAP methods are the product; GraphQL resolvers call the same services | Standards first (R3); the client and standard JMAP clients get full fidelity | Two hand-written surfaces drift: every new type, filter or error must be added twice and kept equivalent | Right semantics, wrong mechanism |
| **(b) GraphQL primary, JMAP for mail clients** | The service is designed as GraphQL; a translation layer speaks JMAP | Developers know GraphQL; tooling everywhere | GraphQL has no standard for change tracking, push, binary data, patches, creation ids or result references, so the translation layer must invent all of JMAP's state model behind GraphQL and then re-expose it; JMAP clients would see whatever subset survived. Also contradicts R3 and `client.md`'s JMAP sync engine | Reject |
| **(c) Both generated from one definition of each type** | A descriptor per type yields storage, JMAP methods, GraphQL, Cedar actions, OpenAPI, MCP and the client store | No drift; a new type costs one definition; authorization is identical by construction | A generator to build and maintain; the risk of a lowest-common-denominator API; escape hatches needed for methods that are not CRUD (`Email/parse`, `SearchSnippet/get`, `EmailSubmission/set`, `Blob/*`) | **Adopt, with (a)'s semantics** |

**Recommendation [P]: (c) with JMAP as the semantic master.** The service layer implements JMAP's behaviour
(state strings, `/changes`, `/queryChanges`, PatchObject, `ifInState`, `SetError`s); GraphQL is a projection of
the same objects with the same ids, states, errors and Kith actions. Custom methods are written once as service
functions and registered on both surfaces by hand-written but thin adapters.

### 3.2 Precedents for "define a type once"

| Precedent | Source of truth | What is generated | Permissions | Lesson for Kin | Source |
|---|---|---|---|---|---|
| **AT Protocol Lexicons** | JSON schemas named by reverse-DNS NSIDs; primary types `query` (HTTP GET), `procedure` (POST), `subscription` (WebSocket event stream), `record` (stored object) and `permission-set` | Typed clients and servers (`@atproto/lex-cli`), validation, docs | `permission-set` bundles auth permissions that map to OAuth scopes | One schema names data *and* methods *and* their permissions; namespacing by domain for third parties. An IETF working group (ATP) is chartered and active | **[V]** `$W/C/atproto/spec-lexicon.mdx:56-64`, `spec-nsid.mdx`, `dt-group-atp.json` |
| **Firebase SQL Connect** (renamed from Data Connect) | GraphQL SDL with `@table`, `@col`; operations written ahead of time | Postgres tables on Cloud SQL, typed SDKs (web, Android, iOS, Flutter), query subscriptions for real time | `@auth(level: PUBLIC / USER / USER_EMAIL_VERIFIED / NO_ACCESS …)` per operation, `@check`, `@redact` | Shipping only predefined operations is a workable security model for first-party apps (trusted documents) | **[V]** `$W/C/firebase/docs_data-connect.txt`, `…authorization-and-security.txt`, `…realtime.txt` |
| **Supabase** | The Postgres schema itself | PostgREST REST, pg_graphql GraphQL, TypeScript types (`supabase gen types`), Realtime change feeds | RLS | Generation from storage is fast to start and binds the API to the table layout | **[V]** `$W/C/supabase/guides_api_rest_generating-types.mdx`, `…row-level-security.mdx` |
| **Jazz (v2)** | `schema.ts`: tables, relations and permissions | `jazz.app.json` for clients and `jazz.permissions.json`, read by backends only, so no client bundle carries the policies; migrations; live queries; row history | Policies in the schema | Split generated artefacts by audience: policies never ship to clients | **[V]** `$W/C/jazz/v2-docs_schemas_defining-tables.md:11-27`, `v2-docs_how-jazz-works.md` |
| **Convex** | `defineSchema`/`defineTable` with validators (`v.string()`, `v.id("users")`) | A typed `api` object, server function types, MCP | Code in functions | Validators double as types and as runtime checks. Licence FSL-1.1-Apache-2.0 | **[V]** `$W/C/convex/docs-schemas.md:23-40`, `LICENSE.md` |
| **Microsoft Graph** | CSDL (OData) metadata | Kiota SDKs in many languages; delta queries with `@odata.nextLink`/`@odata.deltaLink` state tokens; change notifications; JSON batching; upload sessions | Scopes per resource | A uniform delta protocol across every resource type is what makes "sync" cheap for integrators | **[V]** `$W/C/msgraph/concepts_delta-query-overview.md:35-52`, `csdl-head.xml` |
| **Google API discovery and AIPs** | Protobuf with annotations | Discovery documents, client libraries | IAM | Field behaviour annotations (`REQUIRED`, `OUTPUT_ONLY`, `IMMUTABLE`, AIP-203) and a client-chosen `request_id` for idempotency (AIP-155) belong in the descriptor | **[V]** `$W/C/google/aip-0203.md:36`, `aip-0155.md:17-55`, `discovery-tasks-v1.json` |
| **Smithy** | Smithy IDL: resources with identifiers and lifecycle operations (`create`, `put`, `read`, `update`, `delete`, `list`) | OpenAPI, clients and servers, including `smithy-rs` | Traits | The resource-lifecycle model is JMAP's `/get`, `/set`, `/query` under other names. `smithy-rs` declares all its interfaces unstable; the toolchain is JVM-based. Smithy 1.75.0 on 2026-11-12 | **[V]** `$W/C/smithy/resource.rst:366-389`, `smithy-rs-README.md:9` |
| **TypeSpec** | TypeSpec language | OpenAPI 3, JSON Schema, Protobuf, a GraphQL emitter (`@typespec/graphql` 0.5.0, first published 2026-07-17), MCP experiments (`typespec-mcp` 0.0.0-104) | Decorators | Mature for OpenAPI (1.0 GA on 2025-05-06, compiler 1.18.0); no Rust server emitter, and its GraphQL emitter is young | **[V]** `$W/C/typespec/*.slim.json`, `typespec-compiler-1.0-times.json` |
| **Protobuf + gateways** | `.proto` | gRPC, REST through grpc-gateway, Connect, OpenAPI through `protoc-gen-connect-openapi`, validation through protovalidate | Out of band | A binary IDL with many emitters; field numbers give safe evolution. GraphQL bridges for protobuf are thin and mostly stale (`$W/C/proto/*.commits.atom`) | **[V]** `$W/C/proto/grpc-gateway-README.md`, `protovalidate-README.md` |
| **Stalwart's registry** (AGPL-3.0: ideas only) | A JSON schema with `objects`, `schemas`, `fields`, `forms`, `lists`, `enums`, `dashboards`, `layouts`, and a `permissionPrefix` per object | Rust structs marked as generated and not to be edited, JMAP exposure, admin UI forms | Permission names derived per object | The closest precedent in Kin's exact problem space: one schema → Rust types + JMAP + permissions + admin UI | **[V]** `$W/C/stalwart/registry-schema-structs.rs:7`, `schema-dl/schema_oss.json.gz` |
| **Exograph** (BSL) | `.exo` models | Postgres tables and GraphQL | `@access(expr)` | Model-to-tables-and-API in Rust works; licence rules it out | **[V]** §1.2 |

What all the successful ones share: the definition is the code's own type system or sits next to it, every
artefact is generated (none hand-maintained), and permissions are part of the definition. Kin's mechanism in §11
follows that, with a Rust derive as the definition.

### 3.3 Concept by concept

| JMAP (RFC 8620 unless noted) | GraphQL | Mapping in Kin [P] |
|---|---|---|
| **Id** (§1.2): 1 to 255 octets of base64url characters, server-assigned, immutable; scoped by account and type | Relay `Node.id` is globally unique and opaque; `node(id:)` refetches (`$W/D/pages/relay_goi_spec.txt`) **[V]** | Kin ids are globally unique and type-prefixed (`jmap.md` D15), so the same string serves both. `node(id)` dispatches on the prefix, loads the row, then applies the row check; every node also carries `accountId`. Clients must treat ids as opaque: GitHub's documentation warns integrators whose code decoded its first id format that the switch breaks them **[V]** `$W/D/pages/github_migrating_node_ids.md` |
| **`/get` with `properties`** (§5.1) | The selection set | Equivalent. `properties: null` (all) has no GraphQL analogue and is not needed |
| **`/query`** (§5.5): `filter` (FilterCondition and FilterOperator `AND`/`OR`/`NOT`), `sort` (Comparator list), `position` or `anchor` + `anchorOffset`, `limit`, `calculateTotal`, `collapseThreads`; returns `queryState`, `canCalculateChanges`, `total` | Relay connections: `first`/`after`/`last`/`before`, `edges { cursor node }`, `pageInfo { hasNextPage hasPreviousPage startCursor endCursor }` (`$W/D/pages/relay_connections_spec.txt`) **[V]** | A generated `<Type>Connection` with `nodes`, `edges`, `pageInfo`, plus `totalCount` (computed only when selected: `ctx.look_ahead()` exists in async-graphql, `context.rs:686` **[V]**, and sets `calculateTotal`), `queryState` and `canCalculateChanges`. Cursors are opaque encodings of (`queryState`, position, last id). `anchor: ID` and `anchorOffset: Int` are offered as extra arguments, since a mail client jumps to a message, not to a cursor. Filters become input objects with `and`/`or`/`not` lists |
| **`/queryChanges`** (§5.6): `sinceQueryState`, `upToId`, returns `removed` and `added` (id + index) | Nothing standard | A generated `<type>SearchChanges` field returning the same shape; most GraphQL clients will simply re-run the query |
| **`/set`** (§5.3): `create` (creation ids), `update` (PatchObject paths such as `keywords/$seen`), `destroy`, `ifInState`; results `created`, `updated`, `destroyed`, `notCreated`, `notUpdated`, `notDestroyed` with `SetError` types; `oldState`/`newState` | Mutations with input objects; no patch standard; the common convention returns errors as data (Shopify's `userErrors`) | Generated `create<Types>`, `update<Types>`, `destroy<Types>` mutations taking lists, with typed patch inputs (`addKeywords`, `removeKeywords`, `addMailboxIds`, …) compiled into PatchObjects, a per-object `ifUnchangedBy` precondition (`offline.md` D11; `ifInState` is not offered on mail), and a payload carrying `newState`, the created nodes, and `SetError`s as data. A creation id (`clientId`) can be referenced only within the same mutation field |
| **Result references** (§3.7, `#ids` with `resultOf` and a JSON pointer path) | Nested selection along relationships; no way to pipe one root field's output into another's arguments | The generator emits relationship fields from references in the descriptor (`Email.thread`, `Thread.emails`, `Email.mailboxes`, `Mailbox.emails`), which covers the read chains people use (query → get → thread → get). Cross-call writes with back-references (`#tmp` of an earlier create) stay JMAP-only |
| **State strings, `/changes`** (§5.2), **push `StateChange`** (§7.1) | Subscriptions are a transport; semantics are the application's | `state` on lists and types; generated `<type>Changes(sinceState, maxChanges)` returning `created` and `updated` as objects (GraphQL saves JMAP's second `/get`), `destroyed` ids, `hasMoreChanges`, `newState`; a `stateChanged` subscription with RFC 8620's shape (§4) |
| **Binary data** (§6): upload URL, download URL template, `Blob/copy`; RFC 9404 `Blob/upload` | No binary transport. The community multipart request spec (`operations` + `map` fields; v2.0.0 from 2018) **[V]** `$W/D/pages/graphql_multipart_spec_readme.md` is CSRF-prone (§7.10, §7.12) | GraphQL never carries bytes. `Email.download` and `Blob.url` return short-lived signed URLs; uploads use JMAP's upload endpoint (or a resumable upload session, §7.10) and GraphQL takes the returned `blobId` |
| **Errors**: request-level problem details, method-level errors (`unknownMethod`, `invalidArguments`, `forbidden`, `accountNotFound`, `stateMismatch`, …), `SetError`s | `errors[]` with `path` and `extensions.code`; HTTP status per GraphQL over HTTP (§7.6) | Method errors become `extensions.code` values with the same names in upper snake case (`STATE_MISMATCH`, `ACCOUNT_NOT_FOUND`); `SetError`s stay data |
| **Session and capabilities** (§2): per-account capabilities and limits | Introspection describes types, not per-account support | `Query.session` returns the JMAP session's capabilities and limits; `Account.capabilities` says which types an account supports (a sealed account lacks `urn:ietf:params:jmap:mail`, `e2ee.md` §7.2) |
| **Batching**: up to `maxCallsInRequest` method calls in one request | Many root fields in one operation; HTTP-level batching is not standardised (a proposal is open, §7.5) | Same limits applied to root-field count |

### 3.4 What each is better at, and what the first-party client uses

**JMAP is better at**: exact incremental sync with tombstones and query deltas; push through EventSource,
WebSocket and Web Push (RFC 8620 §7, RFC 8887, RFC 9749); binary data; mutation semantics (patches,
preconditions, creation ids across calls, back-references); interoperability with existing mail clients and
servers; and being an IETF standard for mail, contacts, calendars, files and sharing. A reply in the jmapio/jmap
discussion on JMAP versus GraphQL for non-mail APIs makes the same point from the JMAP side: GraphQL suits mostly
read-only, highly connected data, while an ordinary database-backed application with typed records gets
generic resync, push and consistent mutations from JMAP **[V]** `$W/D/pages/jmap_discussion_370.txt` (paraphrased).

**GraphQL is better at**: developer familiarity and tooling (playgrounds, typed codegen in every language,
schema-driven docs); arbitrary traversal across types in one round trip; field-level deprecation; reporting and
dashboards; and, in 2026, AI agents, for which GraphQL-to-MCP gateways exist from Apollo, WunderGraph, The Guild
and Grafbase (§8.3).

**The first-party client uses JMAP** [P], as `client.md` already designs: its local-first engine needs `/changes`
and push, and GraphQL would add a second protocol to the WASM bundle with no gain. Linear is the precedent for
the split: its public API is GraphQL, the same API its own apps use, while its clients replay an ordered
log of sync actions from a checkpoint (delta sync) into a local database **[V]** `$W/D/pages/linear_graphql.txt`,
`linear_delta_sync.txt`.

---

## 4. Sync through GraphQL

### 4.1 What exists in 2026

| Mechanism | Status on 2026-11-22 | Source |
|---|---|---|
| **GraphQL specification** | The September 2026 edition is out (cut 2026-11-12): directives on directive definitions, empty selection sets, OneOf validation, editorial work. No `@defer`, `@stream` or subscriptions changes; OneOf input objects arrived in September 2025 | **[V]** `$W/B/graphql-spec-changelogs-September2026.md`, `…September2025.md:90`; `@defer` appears 0 times in `spec-graphql-org-September2026.html` |
| **GraphQL over HTTP** | First edition (September 2026) launched with the spec: `application/graphql-response+json`, POST required and GET optional, mutations over GET refused with 405, status 294 (Partial Success) for data plus errors, a CSRF note | **[V]** `$W/D/pages/graphql_over_http_Sept2026.txt` |
| **Subscriptions over WebSocket** | The `graphql-transport-ws` subprotocol: `connection_init` (with an optional payload, used for authentication), `connection_ack`, `ping`/`pong`, `subscribe`, `next`, `error`, `complete`; close codes such as 4403 Forbidden and 4429 for a second init. Now also an RFC document in the GraphQL over HTTP repository. `graphql-ws` 6.4.3 (2026-11-17); `subscriptions-transport-ws` is deprecated | **[V]** `$W/B/graphql-over-http-rfcs-GraphQLOverWebSocket.md:9-200`, `npm-subscriptions-transport-ws-full.json` |
| **Subscriptions over SSE** | The GraphQL over SSE protocol: distinct connections mode (one SSE response per operation, fine on HTTP/2) and single connection mode (a reserved stream plus operation POSTs, for HTTP/1). `graphql-sse` 2.6.4 (2026-11-18) | **[V]** `$W/B/graphql-over-http-rfcs-GraphQLOverSSE.md`, `graphql-sse-PROTOCOL.md` |
| **`multipart/mixed`** | Apollo's subscription and incremental-delivery format; async-graphql supports it | **[V]** `$W/B/async-graphql-src-http-multipart_subscribe.rs` |
| **`@defer` / `@stream`** | Spec PR #1110 at stage RFC 2 (Draft), updated 2026-10-19. graphql-js 17.0.0 (2026-06-15, now 17.1.0) ships them behind `experimentalExecuteIncrementally()`, pending the specification. The WG explicitly says incremental delivery is not for real-time change | **[V]** `$W/B/rfcs-graphql-org-1110.html`, `graphql-js-website-pages-docs-defer-stream.mdx`, `graphql-wg-rfcs-DeferStream.md` |
| **Live queries** | Hasura v2 multiplexes live queries into batched SQL refetches (100 per batch by default) and offers cursor-based streaming subscriptions; PostGraphile V5 has none yet; `@n1ru4l/graphql-live-query` re-executes on invalidation of ids or schema coordinates; Firebase SQL Connect lets clients subscribe to a predefined query | **[V]** `hasura_v2_livequery.html`, `hasura_v2_streaming.html`, `postgraphile-v5-live-queries.html`, `envelop-plugin-use-live-query.html`, `docs_data-connect_realtime.txt` |
| **AppSync Delta Sync** | A base query, a delta query against a journal table with TTL, and a subscription; conflict detection with versions. Amplify Gen 2 does not support DataStore, and AWS's guide moves DataStore apps to Apollo Client and then tells them to disable conflict resolution and `_version` tracking | **[V]** `aws-appsync-tutorial-delta-sync.html`, `$W/D/pages/amplify_feature_matrix.md:107-119`, `amplify_gen1_migrate_from_datastore.html` |
| **Offline mutation queues** | Apollo Client 4.3.8 has none built in **[R]**; `apollo-link-queue` (last release 2021), `offix-client` (2020), `@wora/apollo-offline` (2021) and `apollo3-cache-persist` (2024-03) are stale; urql's Graphcache 9.0.2 has an `offlineExchange` (persisted cache, optimistic results, replay); Relay has the third-party `react-relay-offline` 7.0.0 (2025-10) | **[V]** `$W/B/npm-*.json`, `urql-docs-graphcache-offline.md` |
| **RxDB GraphQL replication** | Pull with a checkpoint and a limit, push of rows carrying the assumed master state (the server returns conflicts), and a pull stream over a subscription. RxDB 17.6.0 (2026-10-05), Apache-2.0 core with premium plugins | **[V]** `$W/B/rxdb-replication-graphql.html`, `npm-rxdb-extract.json` |

Reading of the table: GraphQL has transports for real-time, but no standard for *what* to deliver, nor for
deltas, conflicts or offline. Every working system (Linear, AppSync, RxDB, Microsoft Graph) defines its own
checkpoint-and-changes protocol, and the largest vendor that built one into a GraphQL client (AWS) is retiring it.
JMAP already is such a protocol, standardised. So Kin should expose JMAP's model through GraphQL rather than invent
another [P].

### 4.2 JMAP's state model as GraphQL fields

Generated per type [P]:

```graphql
"An opaque JMAP state string (RFC 8620 section 1.6). Equal strings mean nothing changed."
scalar State

type EmailChanges {
  oldState: State!
  newState: State!
  hasMoreChanges: Boolean!
  created: [Email!]!          # objects inline: JMAP needs a second /get for these
  updated: [Email!]!
  destroyed: [ID!]!
}

type MailboxChanges {
  oldState: State!  newState: State!  hasMoreChanges: Boolean!
  created: [Mailbox!]!  updated: [Mailbox!]!  destroyed: [ID!]!
  "RFC 8621 section 2.2: non-null when only the counts changed."
  updatedProperties: [String!]
}

type StateChange {            # RFC 8620 section 7.1, flattened
  accountId: ID!
  changed: [TypeState!]!
}
type TypeState { type: DataType!  state: State! }

extend type Query {
  emailChanges(accountId: ID!, sinceState: State!, maxChanges: Int = 500): EmailChanges!
      @auth(action: "Email.changes")
  mailboxChanges(accountId: ID!, sinceState: State!, maxChanges: Int = 500): MailboxChanges!
      @auth(action: "Mailbox.changes")
}
extend type Subscription {
  "Hints only. Fetch the data with the matching <type>Changes field."
  stateChanged(accountIds: [ID!], types: [DataType!]): StateChange!
      @auth(action: "StateChange.subscribe")
}
```

The client algorithm, which is JMAP's and RxDB's at once:

1. Subscribe to `stateChanged` first, buffering events.
2. For each type kept locally, call `<type>Changes(sinceState: stored)` until `hasMoreChanges` is false; apply
   `created`/`updated`, delete `destroyed`, store `newState` in the same transaction as the data.
3. On `CANNOT_CALCULATE_CHANGES` (RFC 8620's `cannotCalculateChanges`), re-list ids and diff, keeping the old
   cache meanwhile (`client.md` §3.2).
4. On each `stateChanged` event whose state differs from the stored one, repeat step 2 for that type.
5. Writes go through `update<Types>` with a per-object `ifUnchangedBy` (the pre-image of the patched paths, from
   `draft-ietf-jmap-conditional-03`), which `offline.md` D11 makes mandatory for every sealed object and for contacts,
   events, tasks and file content; mail patches carry no precondition and never `ifInState`, which guards a whole
   type. A rejected precondition tells the client to fetch changes and merge, which for sealed objects means the
   three-way merge of `e2ee.md` §9.4.

Mapped onto RxDB's GraphQL replication: its pull query is `<type>Changes` (the checkpoint is the state string),
its push mutation is `update<Types>` with a per-object `ifUnchangedBy` (RxDB's assumed master state is exactly that pre-image), and its pull stream is `stateChanged`. An RxDB user can
therefore sync Kin data with RxDB's stock GraphQL plugin and three query builders [P].

Why hints and not data in the subscription [P]: the event stays the same for every consumer (so the message bus
of R18 carries `(account, type, state)` tuples, never content); it is safe under end-to-end encryption; it
survives dropped events, because the next `<type>Changes` call recovers everything; and it lets one bus message
fan out to JMAP EventSource, JMAP WebSocket, Web Push and GraphQL subscribers alike. This is also the rule
`inspiration.md` §5.4 drew from Nextcloud's push daemon. Cosmo Streams shows the same architecture at the router:
subscriptions fed by Kafka, NATS or Redis while services stay stateless **[V]** `$W/A/cosmo_edfs.html`.

### 4.3 Transports for GraphQL subscriptions

| Transport | Use | Notes |
|---|---|---|
| `graphql-transport-ws` over WebSocket | Long-running servers (single box, cluster) | A cookie-session browser authenticates the upgrade with its cookie, and the server checks `Origin` (`client.md` §8.5 does the same for JMAP over WebSocket). A bearer-token client puts the token in the `connection_init` payload, since browsers cannot set `Authorization` on a WebSocket handshake. Built into async-graphql |
| GraphQL over SSE, distinct connections | Serverless and HTTP/2 deployments (R20), proxies that dislike WebSockets | A Kin adapter over `Schema::execute_stream`: `event: next` per result, `event: complete` at the end, an SSE comment every 25 s as keep-alive (`realtime.md` D15). Same bus-fed hint stream as JMAP's EventSource |
| `multipart/mixed` | Apollo clients | Free in async-graphql; document it, do not promote it |

No live queries and no `@defer`/`@stream` in v1 [P]: the first costs a refetch per change per subscriber and is
not standardised; the second is still a draft and is about latency, not sync.

---

## 5. GraphQL under end-to-end encryption

### 5.1 What a server-side resolver can return

The owner confirmed that accounts are sealed by default and that an organisation can switch on a visible
compliance key or a hosted mode for server-side search, compliance logging and IMAP (`requirements.md`, decisions
of 2026-11-22). `e2ee.md` §12 lists what stays readable, field by field **[V]**:
for mail, `id`, `blobId`, `threadId`, `mailboxIds`, `keywords`, `size`, `receivedAt`, `origin`, the verdict keywords
and `$hasattachment`; mailbox structure, counts, rights and sharing, but sealed names (a `nameTag` keeps sibling
names unique); for files, the tree shape, padded sizes, times and the version DAG shape; for documents, sequence
numbers and senders. Everything else is sealed, including subjects, senders, recipients and bodies, unless an
organisation opts into `readableHeaders`. On the JMAP side, sealed accounts are served under a profile capability
(`…/sealed-mail`) that keeps the standard method names, refuses content filters with `unsupportedFilter`, and adds
an Email `sealed` object holding the key envelope, part blob ids and an inline sealed summary (`e2ee.md` §7.2 to
§7.4) **[V]**.

So, on the server, Kin's GraphQL can answer every structural question (which messages, in which mailboxes, with
which flags, since which state, of what size, shared with whom) and return sealed bytes for the rest. That is a
useful API for sync, dashboards, quota tools, retention tooling and agents acting on metadata. It cannot search,
sort or filter by content for a sealed account.

### 5.2 One schema, two executors

Schema pattern [P], the same SDL on the server and locally:

```graphql
type Email implements Node @auth {
  id: ID!
  accountId: ID!
  blobId: BlobId!
  thread: Thread!
  mailboxes: [Mailbox!]!
  keywords: [String!]!
  size: Int!
  receivedAt: UTCDate!
  origin: EmailOrigin!                 # INGEST | CLIENT | SMTP_SUBMISSION | IMPORT
  "Null when this resolver cannot decrypt: the server, for a sealed account with no host or org reader agent."
  content: EmailContent
  "The sealed envelope. Present in every mode: hosted data is ciphertext at rest too (e2ee.md D2)."
  sealed: SealedObject
  download: BlobLink!                  # signed URL; ciphertext for sealed accounts
}
```

Readable metadata are plain fields. All sealed properties sit in one nullable `content` object
(`EmailContent { from to cc subject sentAt preview bodyStructure … }`, §12), and the envelope in a `sealed`
object. On the server, a sealed account yields `content: null` and a filled `sealed`; a hosted-mode account yields
both, because the host agent is a reader of the ring and decrypts on read (`e2ee.md` D2, H4). In the SDK's local
executor, `content` is filled from the decrypted replica in every mode.

Why grouping beats nullable flat fields: one `null` per message instead of a dozen; no flood of per-field errors;
codegen gives clients one optional object to test; and the rule is mechanical for the generator (a field goes into
`content` exactly when the descriptor marks it sealed). It also avoids the null-propagation trap that the GraphQL
working group is still debating (`@semanticNonNull` is GAP-49, a draft; the `SemanticNonNull` type is RFC #1065 at
strawman; error behaviours are RFC #1163 at proposal) **[V]** `$W/D/pages/graphql_gap_49.txt`,
`graphql_rfc_1065.txt`, `graphql_rfc_1163.txt`. Content filters (`text`, `from`, `subject`, …) stay in the
`EmailFilter` input; on the server they return `UNSUPPORTED_FILTER` for sealed accounts, matching JMAP's
`unsupportedFilter`.

**The local executor** [P]: the SDK (`kin-sdk`, `e2ee.md` §7.7) embeds `kin-graphql` with a second
set of resolvers over the local SQLite replica (`client.md` §3.3). Queries read local rows; mutations write to the
outbox (`client.md` §3.6) and return the optimistic result with the local `newState`; `<type>Changes` and
`stateChanged` report local changes, so a plugin can stay live without the network. The descriptors (§11) emit
both resolver sets, so they cannot disagree on shape.

Costs **[M]** (§1.4): 141 KB brotli for async-graphql with a trivial schema, 180 to 184 KB for a mail-shaped one,
0.1 to 0.3 ms to build the schema and execute a query in V8. Against `client.md`'s budgets (300 KB for the main
thread, 450 KB for the engine worker), that is too much for the first load and fine as a lazily fetched module
that loads only when a plugin or embedded tool asks for GraphQL [P]. Cedar does not need to come along: the local
replica holds only what the user may read, so the local executor serves the user's own data; what a *plugin* may
see is decided by the host's capability grants (`client.md` decision 11), not by re-running Kith policies in the
browser. That is fortunate, because `cedar-wasm` is 1.46 MB gzipped **[V]**. A native bridge can link
`cedar-policy` directly if it wants per-app policies.

### 5.3 Who does this already

| System | What it does | Lesson | Source |
|---|---|---|---|
| **Skiff** (E2EE mail, acquired by Notion in 2024, open-sourced under CC BY-NC-SA 4.0) | GraphQL API with `encryptedSubject { encryptedData }`, `encryptedSessionKey`, and client-only fields `decryptedSubject @client`, `decryptedSessionKey @client` resolved by Apollo type policies that decrypt with the user's private key | The closest precedent: one GraphQL schema with server fields for ciphertext and client fields for plaintext. Its weakness is that the plaintext shape exists only as client-side Apollo configuration, so third parties could not use it; Kin's local executor fixes that. Licence: ideas only | **[V]** `$W/D/pages/skiff_front_email.graphql`, `skiff_typePolicy_Email.ts`, `gh/lic/skiff-org_skiff-apps.LICENSE`, `techcrunch_skiff_notion.txt` |
| **Anytype** | The desktop app serves a local HTTP API on `localhost:31009` over its decrypted local data; apps get an API key, or pair through a challenge that shows a 4-digit code in the desktop app; an MCP server (MIT) sits on top; API v2 is in pre-release | Proves the local-bridge model for third parties and agents, with pairing instead of passwords. Core under the Any Source Available License | **[V]** `$W/D/pages/anytype_api_auth.txt`, `gh/lic/anyproto_*` |
| **Proton Mail Bridge** | Local IMAP and SMTP servers over decrypted mail; tokens in the OS keychain; pinned TLS to Proton | The model `e2ee.md` §7.8 adopts for standard clients. GPL-3.0 | **[V]** `$W/D/pages/proton_bridge_security_model.txt` |
| **pantalaimon** | An E2EE-aware Matrix reverse proxy daemon: plain Matrix clients talk to it locally and it encrypts and decrypts | A protocol-preserving local proxy. Apache-2.0 | **[V]** `$W/D/pages/pantalaimon_README.md` |
| **signal-cli** | A daemon with JSON-RPC over a socket, TCP or HTTP | A local API over an E2EE account. GPL-3.0 | **[V]** `$W/D/pages/signal_cli_jsonrpc.adoc` |
| **Bitwarden CLI** | `bw serve` starts a local REST server (port 8087, bound to localhost by default) for the vault | Default loopback binding with an explicit opt-out | **[V]** `$W/D/pages/bitwarden_cli_help.txt:945-952` |
| **1Password** | SDKs and local integrations authorised by prompts in the desktop app; Connect servers cache an encrypted copy in the customer's infrastructure | User approval per integration, on the device | **[V]** `$W/D/pages/1password_sdk_concepts.txt`, `1password_connect_concepts.txt` |
| **GraphQL over a local schema** | Apollo `SchemaLink` and local resolvers, urql's `@urql/exchange-execute` (1,475 bytes gzipped), Relay Resolvers and live fields | The client-side GraphQL executor is an established pattern, in JavaScript | **[V]** `$W/D/pages/apollo_link_schema.txt`, `$W/D/bundlephobia/_urql_exchange-execute_3.0.0.json`, `$W/B/relay-docs-resolvers-live-fields.mdx` |
| **Ceramic ComposeDB** | GraphQL over a decentralised replicated store | Deprecated in favour of `ceramic-one`: a warning against making GraphQL the storage abstraction | **[V]** `$W/D/pages/ceramic_future_recall.html` |

I found nobody who runs the *same* GraphQL schema both on a server over sealed data and locally over the decrypted
replica. Skiff came closest.

### 5.4 Is it sound?

Yes, with four rules [P]:

1. **One schema, two consistency models, said out loud.** Server answers are authoritative; local answers are a
   replica's view plus pending writes. Every response carries the `state` it reflects, and mutations return
   whether they were applied (`APPLIED`) or queued (`QUEUED`). A plugin that needs certainty waits for the
   outbox to drain.
2. **Keys never leave the SDK or the bridge.** The local executor is a library or a loopback service; no remote
   party can query it.
3. **Version skew is explicit.** The SDK reports its schema version; the server's `Query.session` reports its own;
   the generator's golden SDL files make the difference reviewable (§7.14).
4. **Local authorization is per app, not per policy.** Plugins and local apps get capability grants (scopes, the
   rings they may read); the bridge lists them like devices, as `e2ee.md` §7.8 requires.

### 5.5 How third-party developers would use it

| Mode | For | How |
|---|---|---|
| **Server GraphQL** | Server-side integrations, dashboards, admin and retention tools, agents that act on metadata; full content for hosted-mode organisations | `POST https://<host>/graphql` with a Kith access token (or a delegation token for an agent) |
| **In-process SDK** | Apps that hold their own device key: a desktop app, a mobile app, a server-side service enrolled as a Kith `agent` device | `kin_sdk::Client::graphql().execute(query)` in Rust; `@kin/sdk` (WASM, lazily loaded GraphQL module) in TypeScript; `uniffi` bindings for Swift and Kotlin (`e2ee.md` §7.7) |
| **Local bridge** | Existing tools in any language, scripts, local AI agents | `http://127.0.0.1:<port>/graphql` (plus JMAP, IMAP, SMTP, DAV, MCP) served by the bridge; each app pairs once (a code shown by the bridge, as Anytype does) and gets its own revocable token; `Host` checked against DNS rebinding; cross-origin browser requests refused |

---

## 6. Extensibility

### 6.1 The options

| Option | What it gives | Status | For Kin |
|---|---|---|---|
| **Federation subgraphs** (Apollo Federation 2) | Third-party services contribute types and fields through `@key` entities; a router plans queries | Apollo's router is ELv2 **[V]**; Cosmo (Apache-2.0) and Hive implement federation too **[V]**; async-graphql can act as a subgraph (`enable_federation`, `entity_resolver`, `Object::key`) **[V]** `schema.rs:169`, `dynamic/schema.rs:133-150`, `dynamic/object.rs:130` | Later, for enterprises that run their own services next to Kin. It costs a router in every deployment |
| **The vendor-neutral Federation specification** (formerly Composite Schemas) | A standard for subgraph and supergraph directives, composition and distributed execution | Stage 0 (Preliminary) **[V]**; ChilliCream's Fusion and Hive track it **[V]** `$W/A/chillicream_fusion*.html`, `gh_composite_ROADMAP.md` | Wait for it before choosing a federation dialect |
| **Schema stitching** | Merge remote schemas at a gateway | Mature but superseded by federation in practice **[R]** | No |
| **Dynamic schemas at run time** | Add types and fields to a running schema | async-graphql's `dynamic` module **[V]**; seaography builds whole schemas this way **[V]** | Yes: Kin's schema is built this way anyway (§11) |
| **Namespacing** | Keep third-party names from colliding | Convention only in GraphQL; AT Protocol uses reverse-DNS NSIDs **[V]**; JMAP vendor capabilities use URLs (`jmap.md` §3.4) | Yes: plugin types are prefixed and grouped under a namespace field |

### 6.2 Recommendation

In order [P]:

1. **v1: no server-side plugin code.** That is `product.md` §9.3's model: sandboxed client plugins, webhooks and
   Sieve. Plugin *data* attaches to existing objects through JMAP Object Metadata (`jmap.md` §9.9), which the
   generator exposes in GraphQL as `metadata(namespace: String!): JSON` on every type that supports it, sealed by
   the same rules as the object (`e2ee.md` §7.3: plugin values on sealed objects are themselves sealed).
2. **With the extension platform (`product.md` M8): manifest-declared types (R15).** A plugin's `kin-app.json`
   (`offline.md` D3, D4) declares its namespace (reverse DNS, as NSIDs do), its record types as Kin descriptors in
   JSON, the actions they imply and the scopes it requests. Kin validates the descriptors, registers the types into the dynamic schema under the
   namespace, and stores their records as generic sealed objects in a plugin table. GraphQL access is through a
   namespace field: `extensions { com_example_crm { contact(id:) { … } } }`, so plugin names can never collide with
   Kin's.
3. **Later: federation subgraphs** for organisations that run their own services, once the vendor-neutral
   specification reaches a draft, with Kin's server acting as a subgraph and an Apache-licensed router.

### 6.3 A plugin's permissions as Kith policies

[P], within Kith v0.3.0 as it is:

- **Action names carry the namespace**: `x.com.example.crm.Contact.read`, `x.com.example.crm.Contact.update`.
  Kith actions are plain strings and capability matching is a prefix glob (`session.rs:102-113`) **[V]**, so a
  capability `{"action": "x.com.example.crm.*"}` delegates exactly the plugin's surface.
- **Installation produces policies, not code**: the admin console turns the manifest's requested scopes into
  static Cedar policies scoped to the plugin's client identity, for example
  `permit(principal, action in [...], resource) when { context.client.appId == "com.example.crm" && ... }`, and the
  plugin calls Kin with a Kith delegation token whose `cap` lists only those actions (at most 24 hours, `kith.md`
  §0).
- **When Kith ships spec §9** (audience schemas and namespaces, draft), each plugin becomes its own Cedar namespace
  and capabilities such as `{"action": "Crm::*"}` are scoped per API by the resource server (`09-schemas.md` §9.7
  step 4) **[V]**; the prefix convention above migrates mechanically.

---

## 7. Operating a public GraphQL API safely

Settings are proposals [P]; the evidence column says where they come from.

| # | Control | Kin setting | Mechanism | Evidence |
|---|---|---|---|---|
| 7.1 | Document size and tokens | Reject bodies over 32 KiB and documents over 4,000 tokens before parsing | `Extension::parse_query` sees the query text before parsing **[V]** `extensions/mod.rs:410-419` | GraphQL Armor defaults: 15,000 characters, 1,000 tokens **[V]** `$W/D/pages/armor_plugin_*.md` |
| 7.2 | Depth, recursion, directives, aliases | Depth 12, recursive depth 32, 10 directives, 30 aliases | `limit_depth`, `limit_recursive_depth`, `limit_directives` in 7.2.1; aliases through a `validation` extension until 8.0's `limit_aliases` **[V]** | Armor: depth 6, aliases 15, directives 50 **[V]**. Kin needs more depth than Armor's 6: each connection adds `edges.node`, and mail nests account, mailbox, email, thread, email |
| 7.3 | Cost | A node-count model: each connection multiplies by its `first`/`last` (required, at most 100), each object costs 1; limit 10,000 nodes per query for users, lower for anonymous | A `validation` extension computing cost from the descriptors. Needed because async-graphql's dynamic fields carry no per-field complexity function (`compute_complexity: None`, `dynamic/object.rs:192`) **[V]** | GitHub: `first`/`last` within 1 to 100 and at most 500,000 nodes per call; points per query **[V]** `github_graphql_rate_limits.md:168-174`. IBM's `@cost`/`@listSize` directives are a 2021 draft last touched in 2023 **[V]** `ibm_cost_spec.txt` |
| 7.4 | Rate limits | Cost-based leaky bucket per (tenant, principal, client); `429` with `Retry-After`; `RateLimit` and `RateLimit-Policy` headers from the IETF draft | Middleware in front of the executor, fed by 7.3's cost | GitHub 5,000 points per hour **[V]**; Shopify 100 to 2,000 points per second by plan, leaky bucket **[V]** `shopify_graphql_admin_rate_limits.md`; Linear 2,500 requests per hour per user plus complexity **[V]** `linear_rate_limiting.txt`; `draft-ietf-httpapi-ratelimit-headers-12` **[V]** |
| 7.5 | Batching | One operation per HTTP request; no JSON-array batching | async-graphql accepts batches; turn them off at the axum layer | GraphQL over HTTP has no batching yet; a proposal (PR #307) is open **[V]** `$W/D/gh/goh_pr_307.html` |
| 7.6 | HTTP semantics and errors | Conform to GraphQL over HTTP, September 2026: `application/graphql-response+json`; 400 for unparsable, 422 for invalid documents, 405 for GET mutations, 401/403 for request-level auth failures, 200 for success, 294 for partial success (data plus errors). Error codes in `extensions.code`: `UNAUTHENTICATED`, `FORBIDDEN`, `NOT_FOUND`, `STATE_MISMATCH`, `CANNOT_CALCULATE_CHANGES`, `UNSUPPORTED_FILTER`, `OVER_QUOTA`, `RATE_LIMITED`, `COST_EXCEEDED`; mutation failures per object as `SetError` data | A response adapter over async-graphql's `Response` | **[V]** `graphql_over_http_Sept2026.txt:184-269`. Note the spec's own caution that 294 is unregistered and intermediaries may treat it differently from 200 |
| 7.7 | Pagination limits | `first`/`last` required on every connection, at most 100; default page 50 | Generated argument validation | GitHub 1 to 100 **[V]**; GitLab maximum page size 100 **[V]** `gitlab_graphql_index.md:349-358`; Linear defaults to 50 **[V]** |
| 7.8 | Introspection | On for authenticated principals (Kith's `Authenticated` mode); field suggestions off for anonymous callers | §2.4; `disable_suggestions` | pg_graphql turns introspection off by default **[V]**; Hasura sells introspection control in its Enterprise Edition **[V]**. The schema is public anyway (it is generated and open source), so authenticated introspection is enough |
| 7.9 | Trusted documents | Kin's own surfaces (MCP tools, the admin console if it uses GraphQL, first-party automation) run registered documents only, by hash; third parties may send arbitrary documents within 7.1 to 7.4 | A `parse_query` extension that maps `documentId` to text, and a per-client flag "registered only" | Firebase SQL Connect exposes predefined operations only **[V]**; Apollo MCP Server builds tools from operation files and persisted query manifests **[V]** `$W/C/gqlmcp/apollo-define-tools.mdx:8-28`. The GraphQL over HTTP persisted-documents appendix is still an open PR (#264) **[V]**. APQ is a cache, not a security feature **[R]** |
| 7.10 | File uploads | No uploads through GraphQL. Uploads go to JMAP's upload endpoint (or `Blob/upload`); large files through a resumable upload session; GraphQL mutations take `blobId` | `Mutation.createUploadSession(accountId, size, type): UploadSession { url, expiresAt }`, modelled on Microsoft Graph's `createUploadSession` | **[V]** `$W/C/msgraph/api-reference_v1.0_api_driveitem-createuploadsession.md`; `draft-ietf-httpbis-resumable-upload-15` **[V]**; the multipart request spec turns uploads into CORS-simple requests (§7.12) |
| 7.11 | Idempotency | `create*` and `send*` mutations take `idempotencyKey: String`; a retry returns the first result; reuse with different arguments is `IDEMPOTENCY_KEY_MISMATCH`, a concurrent duplicate `IDEMPOTENCY_IN_PROGRESS`. The key is the one `offline.md` D9 defines for JMAP (vendor capability `…/idempotency`, also the HTTP `Idempotency-Key` header): dedupe records per method call, committed in the same transaction as the call's effects, kept 7 days. A GraphQL mutation field is one method call | The same dedupe table as JMAP | Shopify's `@idempotent(key:)` became mandatory on inventory and refund mutations in API version 2026-04, with a 24-hour window and these two error kinds **[V]** `shopify_changelog_idempotency_mandatory.md`, `shopify_idempotency.md:56-84`; Google AIP-155 `request_id` **[V]**; `draft-ietf-httpapi-idempotency-key-header-09` **[V]**. Together with `offline.md` D9 this closes the JMAP retry hazard `client.md` §3.2 describes |
| 7.12 | CSRF and cross-site WebSockets | Bearer tokens in `Authorization` are not sent by browsers on their own, so third-party clients are not exposed. Kin's web client uses a cookie session (`kith.md` D9, `client.md` D12 and §8.5), so for cookie-authenticated requests: accept only POST with `Content-Type: application/json`; refuse GET for mutations (405, as the HTTP spec requires); require the `X-Kin-Request: 1` header that `client.md` already puts on every API call (the HTTP spec's example of such a header is `GraphQL-Require-Preflight`); check `Origin` on every WebSocket upgrade; cookies `SameSite=Strict`, `Secure`, `HttpOnly`, `__Host-` prefix | axum middleware | GraphQL over HTTP §6.2.3 names `multipart/form-data` and `application/x-www-form-urlencoded` as CSRF risks and the custom-header mitigation **[V]**; Apollo Server's `csrfPrevention` requires `Apollo-Require-Preflight` or `X-Apollo-Operation-Name` on GET and multipart requests **[V]** `apollo_server_cors.txt` |
| 7.13 | N+1 | Every generated relationship resolver goes through a per-request `DataLoader` keyed by (account, id), and loaders apply the data gate of §2.5 | async-graphql `DataLoader::new(loader, spawner)`, `load_one`, `load_many` **[V]** | Standard practice; in Kin the loader is also where row authorization lives, so it cannot be skipped |
| 7.14 | Versioning and deprecation | Versionless schema; `@deprecated(reason:)` with at least six months' notice and a changelog; breaking-change detection in CI by diffing the generated SDL (apollo-compiler); a capability-gated directive for clients that talk to self-hosted servers of different versions, like GitLab's `@gl_introduced(version:)` | Golden SDL files from the generator | GitLab tags fields with the milestone that introduced them and returns `null` instead of an error from older backends **[V]** `gitlab_graphql_styleguide.md:15-60`; Shopify instead releases dated API versions quarterly **[V]** `shopify_versioning.md`. A self-hosted product meets many server versions in the wild, so GitLab's model fits Kin better than Shopify's |
| 7.15 | Timeouts | 10 s per query execution, 30 s hard limit; subscriptions idle out after 5 minutes without pings | tokio timeouts around `execute` | GitLab 30 s **[V]** |
| 7.16 | Logging | Log operation name, document hash, cost, duration, decision counts; never variables or results | `Extension::execute` | `conventions.md` logging rules |

---

## 8. Developer experience

### 8.1 Playground and documentation

- **GraphiQL**, served at `/graphql` to signed-in browsers only (it is a static page that calls the endpoint with
  the user's session). async-graphql 7.2.1 bundles a GraphiQL source page (React 18) **[V]** `http/graphiql_v2_source.rs`;
  8.0 moves to GraphiQL 5 **[V]** changelog; the npm `graphiql` package is at 6.0.1 **[V]**, so Kin should serve its
  own pinned build rather than the bundled HTML.
- **Reference documentation from the schema**: SpectaQL 3.0.9 or Magidoc 9.0.0 generate static sites from SDL;
  graphql-voyager 2.1.0 draws the graph **[V]** `$W/D/npm/*.latest.json`. Descriptions come from the Rust doc
  comments on the descriptor, so docs, SDL and code say the same thing.
- **A "first call" page** with `curl` against the demo image (`product.md` §10.3, item 7), for GraphQL as well as
  JMAP.

### 8.2 Generated SDKs

Kin publishes the SDL and lets standard codegen do the rest, plus one maintained Rust crate [P]:

| Language | Tool | Licence, version |
|---|---|---|
| Rust | `graphql_client` 0.16.0 for a Kin-published crate; `cynic` 3.14.0 as the user's alternative | Apache-2.0 OR MIT; MPL-2.0 **[V]** |
| TypeScript | `gql.tada` 1.11.5 (types inferred from documents, no build step) or GraphQL Code Generator 8.0.0 | MIT **[V]** |
| Swift, Kotlin | Apollo iOS and Apollo Kotlin | MIT **[R]** |
| Everything | `kin-sdk` for sealed data (§5.5), which embeds the same schema | Apache-2.0 [P] |

### 8.3 An MCP server generated from the schema

- **Precedents**: Apollo MCP Server 2.2.1 (2026-11-18, MIT, Rust on `rmcp` 3.8 and `apollo-compiler`
  2.0.0-beta.1) turns operation files and persisted-query manifests into tools, derives each tool's `inputSchema`
  from the operation's variables, and offers optional `introspect`, `search`, `validate` and `execute` tools
  **[V]** `$W/C/gqlmcp/apollo-Cargo.toml`, `apollo-define-tools.mdx:8-28`; WunderGraph Cosmo, The Guild's Hive and
  Grafbase ship comparable gateways **[V]** `$W/C/gqlmcp/`.
- **MCP itself**: the 2026-07-28 revision removed sessions and the `initialize` handshake (every request carries its
  protocol version and capabilities), added `server/discover`, replaced resource subscriptions with
  `subscriptions/listen`, and moved tasks into an extension **[V]** `$W/C/mcp/2026-07-28-changelog.md`. A stateless
  protocol suits Kin's serverless mode (R20). `rmcp` 3.11.0 implements it **[V]**.
- **Kin's design** [P]: tools are generated from the descriptors, one per operation (`email_search`, `email_get`,
  `email_update`, `task_create`, …), each executing a *registered* GraphQL document (7.9) so an agent cannot craft
  an expensive query; input and output schemas come from the descriptors' JSON Schema; destructive tools carry
  `destructiveHint` and sit behind a separate scope, read and draft tools are the default (`product.md` §10.1);
  each call runs under the agent's Kith delegation token, so `cap` narrows it (§2.5). Over sealed accounts the
  server-side MCP sees metadata only; content tools run in the bridge (`e2ee.md` §7.10).

### 8.4 Webhooks

[P] Thin events: `{type, accountId, dataType, oldState, newState, ids}` and nothing else, so a webhook never
carries content (safe under R14) and the receiver fetches what it needs with `<type>Changes`. Signed with the
Standard Webhooks scheme (`webhook-id`, `webhook-timestamp`, `webhook-signature`, HMAC-SHA256) **[R]**
(`standardwebhooks` 1.3.0 on npm **[V]**); GitHub (`X-Hub-Signature-256`) and Linear (`Linear-Signature` with a
`Linear-Timestamp` header) do the same with their own header names **[V]** `github_webhook_validation.md`,
`linear_webhooks.txt`. Retries with backoff and a delivery log per organisation (`product.md` §10.1).

### 8.5 Public GraphQL APIs people praise or regret

| API | What it shows | Source |
|---|---|---|
| **GitHub** | GraphQL beside REST for years; points-based limits (5,000 per hour per user), a 500,000-node cap and `first`/`last` of at most 100; in September 2025 it added *resource limits* that cap one query's execution cost, and a **REST** API for Projects, which had been GraphQL-only; it is migrating clients to a second global id format | **[V]** `github_graphql_rate_limits.md`, `github_changelog_resource_limits.html` (2025-09-01), `github_changelog_rest_projects.html` (2025-09-11), `github_migrating_node_ids.md` |
| **Shopify** | The strongest commitment: REST Admin API legacy since 2024-10-01, new public apps GraphQL-only since 2025-04-01; calculated query cost with a leaky bucket; quarterly versions; idempotency as a directive, mandatory for some mutations from 2026-04 | **[V]** `shopify_admin_rest.md`, `shopify_graphql_admin_rate_limits.md`, `shopify_versioning.md`, `shopify_changelog_idempotency_mandatory.md` |
| **Linear** | Public GraphQL API equal to the internal one, introspection on, personal keys and OAuth; clients sync through a separate delta-sync protocol; 2,500 requests per hour plus complexity limits | **[V]** `linear_graphql.txt`, `linear_delta_sync.txt`, `linear_rate_limiting.txt` |
| **GitLab** | Versionless GraphQL with a multi-version compatibility directive for self-managed instances; complexity 200 (anonymous) and 250 (authenticated); 100-node pages; 30 s timeout; global ids may change, under a deprecation cycle | **[V]** `gitlab_graphql_index.md:349-376`, `gitlab_graphql_styleguide.md`, `gitlab_api_resources.md` |
| **Fastmail** | Chose JMAP and uses it for everything, including its own apps; one generic sync mechanism per new data type | **[V]** `fastmail_jmap_blog.html`, `jmap_discussion_370.txt` |

The pattern [P]: the GraphQL APIs that age well add cost-based limits, opaque ids and errors-as-data early, and
keep a plain-HTTP door for simple jobs (GitHub's REST, Shopify's webhooks). The regrets are about unbounded queries
(GitHub's 2025 limits), id formats (GitHub's migration) and missing idempotency (Shopify's 2026 change). Kin's
§7 adopts each of those from day one, and keeps JMAP plus a small REST surface as its plain doors.

---

## 9. The newer requirements, where they touch the API

| Requirement | What it means for the API [P] |
|---|---|
| **R15 app manifests** | `offline.md` D3 makes `kin-app.json`, one per app, the single source of truth (identity, routes, JMAP data types and capabilities, permissions as OAuth scopes and Cedar actions, extension points), generating the Web App Manifest and the rest, and rejects a separate plugin manifest; D4 lets third-party apps contribute into first-party shells. The API follows: a first-party `kin-app.json` names its data types by the Rust descriptors' names, and a third-party one carries its types as descriptors in the JSON form `kin-schema` exports (§11.1), from which the server derives the plugin's GraphQL namespace, its Kith policies and its delegation caps (§6.2, §6.3) |
| **R16 offline** | The first-party client syncs over JMAP (`client.md` §3). Third-party offline clients sync over GraphQL with the state model of §4.2, or embed the SDK, whose local GraphQL keeps working offline (§5.2). Sealed records merge on the client with `ifUnchangedBy` and a three-way merge (`offline.md` D11, D12; `e2ee.md` §9.4, D24) |
| **R17 version history** | `versioning.md` §10.4 defines the GraphQL side, generated from the same definitions as JMAP: a `Version` type (`versionNo`, `created`, `author`, `origin`, `size`, `blobId`, `parents`, `isPinned`, `label`/`labelBlobId`, `expires`, `isOnHold`), `versions` connections on `FileNode` and `Document`, and the mutations `restoreVersion`, `pinVersion`, `labelVersion`, `deleteVersion` and `rewindFolder`; under sealing the resolver returns `labelBlobId`, never `label`. I agree, with one naming fix for the generator: that section uses a `DateTime` scalar and `ifInState: String`, this report uses `UTCDate` and `State` (RFC 8620's names); the generator should emit one set. The DAG shape is readable metadata (`e2ee.md` §12; `collab.md` §8.1's `doc_snapshot` rows carry `parents`, `device` and `created_at`), and `collab.md` §8.8 keeps the binary relay records out of GraphQL. Mail has no versions; drafts may later |
| **R18 fan-out through a bus** | GraphQL subscriptions consume the same bus messages as JMAP push: doorbells of `(subject, cursor)`, never content or keys (`realtime.md` D1, `e2ee.md` D25). The bus is `realtime.md`'s: in-process broadcast on one box, Postgres `NOTIFY` in a cluster, Valkey or Redis as the first external adapter, AMQP and SNS+SQS after (D2 to D5; `cloud.md` S5). `realtime.md` §5.11 already treats `graphql-transport-ws` as a third WebSocket subprotocol of its hub, beside `kin.v1` and `jmap`. A subscriber's filter (`accountIds`, `types`) is applied at the instance holding the connection; authorization was decided at subscribe time and is re-checked per event (§2.4) |
| **R19 GraphQL** | This report |
| **R20 SSE and serverless** | GraphQL over SSE (§4.3) and stateless MCP (§8.3) both run as plain request-response or streamed responses. AWS raised Lambda's timeout to 30 minutes for on-demand functions and to 90 minutes for asynchronous invocations on Lambda Managed Instances, according to the announcements the hosting research saved **[V]** `scratch-hosting/txt/lambda-30min-blog.txt`, `lambda-90min-whatsnew.txt` (the hosting report owns the details). For GraphQL that means an SSE subscription must end before the platform limit (send `complete` at 25 minutes) and the client reconnects with its stored state, which loses nothing because events are hints. Building the schema per cold start is cheap: 0.1 to 0.3 ms for build plus execute in WASM **[M]** |
| **R21 hosting modes** | The GraphQL layer is mode-agnostic: the same generated schema and resolvers over the same service traits, with transports chosen by mode (WebSocket and SSE on long-running servers; SSE and stateless HTTP on serverless). Nothing in GraphQL needs sticky sessions, because tokens verify without instance memory (`cloud.md` S11) and subscription state is the bus |

---

## 10. Recommended architecture

```
                 third-party apps, scripts,             Kin web client        standard JMAP clients
                 dashboards, AI agents                  (Rust/WASM)           (and IMAP via the bridge)
                        |            |                        |                        |
            GraphQL (HTTP, WS, SSE)  MCP (rmcp, stateless)   JMAP (HTTP, WS, SSE)     JMAP
                        |            |                        |                        |
 +----------------------+------------+------------------------+------------------------+-----------+
 | kin-server (axum 0.8)                                                                           |
 |  kin-graphql: async-graphql 7.2.1 dynamic schema, built from descriptors                        |
 |     + kith-graphql: KithExtension (root fields), KithField guards, row helpers, start-up check   |
 |     + limits (size, depth, aliases, cost), DataLoaders, error and HTTP adapter, SSE adapter     |
 |  kin-mcp: tools generated from descriptors, each running a registered GraphQL document          |
 |  kin-jmap: generic /get /set /query /changes /queryChanges over JmapObject, plus custom methods  |
 |  REST: send + admin (OpenAPI by utoipa)                     webhooks: thin, Standard Webhooks    |
 +-----------------------------------------------+-------------------------------------------------+
                                                 |
 +-----------------------------------------------v-------------------------------------------------+
 | service layer (one implementation per type, shared by every surface)                            |
 |   data gate: Kith Engine::authorize per container; SQL superset filter; batch confirm per page  |
 |   state: modseq per account and type, tombstones (jmap.md D11)                                  |
 |   sealed rules: metadata readable, content in sealed objects (e2ee.md §7, §12)                  |
 +---------------------------+-------------------------------+-------------------------------------+
                             |                               |
                   Postgres (sqlx, generated DDL)     object store (blobs)        bus (LISTEN/NOTIFY | AMQP | SNS/SQS)

 kin-schema: #[derive(KinObject)] -> TypeDescriptor (static) -> cargo xtask schema -> spec/generated/*
 kin-sdk (native, WASM, uniffi): same descriptors, local SQLite replica, local GraphQL executor;
 the bridge serves it on 127.0.0.1 with per-app pairing.
```

Rules that keep it honest [P]:

1. No GraphQL resolver contains business logic; it calls a service function that JMAP also calls.
2. Every surface uses the same ids, state strings, error codes and Kith actions.
3. Every generated artefact is checked in and reviewed as a diff; CI fails when the descriptors and the files
   disagree.
4. Service-layer tests run through both JMAP and GraphQL adapters (one test, two transports), so drift shows up
   as a failing test, not as a bug report.

---

## 11. The type-definition mechanism

### 11.1 Shape

[P] Three crates:

- **`kin-schema`**: the descriptor types (`TypeDescriptor`, `FieldDescriptor`, `MethodDescriptor`, `Sealing`,
  `FilterOp`, `SortSpec`, `ContainerSpec`), the registry, and the generators (SQL, SDL, Cedar schema, JSON
  Schema, OpenAPI, MCP tool list, client-store SQL, TypeScript declarations). Compiles for wasm32 too: the client
  uses the same descriptors for its local store and local GraphQL.
- **`kin-schema-derive`**: `#[derive(KinObject)]` reads `#[kin(...)]` attributes and emits
  `impl KinObject for T { const DESCRIPTOR: &'static TypeDescriptor = &…; }`, typed `TFilter`, `TSort` and
  `TPatch` structs, `ToResource` (for Kith), and serde plus DAG-CBOR codecs (`conventions.md` §3.4).
- **`kin-graphql`**: builds the async-graphql dynamic schema from the registry at start-up and wires resolvers to
  the service traits; the same crate builds the local executor in the SDK.

`cargo xtask schema` writes `spec/generated/{schema.graphql, kin.cedarschema, openapi.json, jsonschema/*.json,
mcp-tools.json, client-store.sql, type-registry.sql}` and proposes SQL migrations; migrations are reviewed and committed by hand,
because data migrations cannot be generated. CI regenerates and fails on any diff. Oxide publishes a crate for the same job on OpenAPI documents,
`dropshot-api-manager` 0.9.1, described as managing OpenAPI documents generated by Dropshot **[V]**
`$W/C/crates/dropshot-api-manager.json`; that it checks them into the repository is my recollection **[R]**.

Why a derive [P]: the Rust type is the code path, so the definition cannot drift from the code; attributes are
checked by the compiler; and the descriptor is still exported as JSON (like Lexicons and Stalwart's schema) for
non-Rust tools. The strongest alternative is a schema file in a neutral language (TypeSpec or a Lexicon-style JSON
document) from which Rust types are generated; it loses because Kin would then own a Rust emitter, a JMAP emitter
and a Postgres emitter for that language, and every developer would edit two languages for one change. A
reflection crate such as `facet` (0.46.5 stable, 0.50.0-rc.7) could replace the custom derive's structural half
later **[V]** `$W/C/crates/facet.json`; it is pre-1.0 and changing, so not yet.

### 11.2 Worked example: Task

Task follows `jmap.md` D4 (JSCalendar Task semantics, tasks-07 names, a vendor capability until the working group
settles) and `e2ee.md` §9.4 (sealed like events, merged on the client). Under `e2ee.md` §12 a task's content is
sealed: only ids, the list, server times and sizes are readable. That is exactly what makes the example useful.

**The Rust definition** [P]:

```rust
use kin_schema::prelude::*;

/// A to-do item. JSCalendar Task semantics with the property names of draft-ietf-jmap-tasks-07.
#[derive(Debug, Clone, KinObject)]
#[kin(
    name = "Task",                                     // JMAP type, GraphQL type, Cedar entity type
    id_prefix = 'K',                                   // jmap.md D15
    capability = "https://kin.example/ns/jmap/tasks",  // vendor URL until the WG document settles
    table = "task",
    container(ty = "TaskList", field = "task_list_id"),// rights and sharing live on the list
    methods(get, changes, set, query, query_changes),  // copy and import are not offered
    default_sealing = Sealed,                          // R14: content unless marked `clear`
    versioned = false,
)]
pub struct Task {
    #[kin(id, clear)]                                      pub id: Id,
    #[kin(clear, container, filter(eq, any))]              pub task_list_id: Id,
    #[kin(clear, server_set, sort)]                        pub created: UtcDate,
    #[kin(clear, server_set, sort)]                        pub updated: UtcDate,
    #[kin(immutable)]                                      pub uid: String,
    #[kin(text)]                                           pub title: String,
    #[kin(text)]                                           pub description: Option<String>,
    #[kin(filter(eq, any), sort)]                          pub progress: Progress,
    #[kin(filter(range), sort)]                            pub due: Option<LocalDateTime>,
    #[kin(filter(range), sort, range(0..=9))]              pub priority: u8,
    #[kin(filter(contains), patch(map))]                   pub keywords: BTreeSet<String>,
    #[kin(patch(map))]                                     pub alerts: BTreeMap<String, Alert>,
}

#[derive(Debug, Clone, Copy, KinEnum)]
pub enum Progress { NeedsAction, InProcess, Completed, Failed, Cancelled }
```

`#[kin(text)]` puts a field in the full-text index (local, or the host agent's index in hosted mode); `filter(...)`
on a sealed field makes the filter available locally and in hosted mode (answered from the host agent's index), and
`UNSUPPORTED_FILTER` on the server for a sealed account; `patch(map)` allows JMAP patch paths such as `keywords/urgent`.

**1. Postgres.** `storage.md` §7.11 stores calendars, contacts, tasks and notes in one shared `record` table
(type code, collection, sealed bytes, a blind `uid_mac`, modseq), so for Task the generator emits a type-registry
row and indexes, not a table; types with tables of their own (mail, files) get generated DDL the same way, reviewed
by a human:

```sql
-- generated: spec/generated/type-registry.sql (storage.md §7.11: type code, JMAP name, GraphQL name)
INSERT INTO kin_type (type_code, jmap_name, graphql_name, capability, id_prefix, sealing)
VALUES (21, 'Task', 'Task', 'https://kin.example/ns/jmap/tasks', 'K', 'sealed');

-- rows live in storage.md's shared table:
--   record(tenant_no, account_no, type, collection_id, id, sealed bytea, uid_mac, t_start, t_end, modseq, ...)
-- collection_id is the TaskList; t_start/t_end stay NULL for tasks unless server reminders are allowed
-- (storage.md §7.11). In hosted mode the host agent keeps its filter and search index elsewhere (e2ee.md §8).
CREATE INDEX record_task_by_list ON record (tenant_no, account_no, collection_id, modseq) WHERE type = 21;
```

**2. JMAP** (generated impls; the generic handlers live in `kin-jmap`):

```rust
impl JmapObject for Task {
    const TYPE: &'static str = "Task";                 // Task/get, Task/changes, Task/set, Task/query, Task/queryChanges
    const CAPABILITY: &'static str = "https://kin.example/ns/jmap/tasks";
    type Filter = TaskFilter;  type Sort = TaskSort;  type Patch = TaskPatch;
    const SERVER_SET: &'static [&'static str] = &["id", "created", "updated"];
    const IMMUTABLE: &'static [&'static str] = &["uid"];
    const PATCH_PATHS: &'static [&'static str] = &["keywords/*", "alerts/*"];
}
// registered as: dispatcher.register::<Task>(Methods::GET | CHANGES | SET | QUERY | QUERY_CHANGES)
```

**3. GraphQL** (`spec/generated/schema.graphql`; the running schema is built from the same descriptor):

```graphql
"A to-do item. JSCalendar Task semantics with the property names of draft-ietf-jmap-tasks-07."
type Task implements Node @auth {                      # row level: Task.read
  id: ID!
  accountId: ID!
  taskList: TaskList!
  created: UTCDate!
  updated: UTCDate!
  content: TaskContent                                 # null on the server for sealed accounts
  sealed: SealedObject                                 # the envelope, in every mode
}
type TaskContent {
  uid: String!  title: String!  description: String
  progress: Progress!  due: LocalDateTime  priority: Int!
  keywords: [String!]!  alerts: [Alert!]!
}
enum Progress { NEEDS_ACTION IN_PROCESS COMPLETED FAILED CANCELLED }

input TaskFilter {
  inTaskList: [ID!]  updatedAfter: UTCDate  updatedBefore: UTCDate
  progress: [Progress!]  dueAfter: LocalDateTime  dueBefore: LocalDateTime
  minPriority: Int  hasKeyword: String  text: String          # content filters: local or hosted only
  and: [TaskFilter!]  or: [TaskFilter!]  not: TaskFilter
}
input TaskSort { property: TaskSortProperty!  isAscending: Boolean = true }
enum TaskSortProperty { CREATED UPDATED PROGRESS DUE PRIORITY }

input TaskCreate { clientId: String!  taskListId: ID!  content: TaskContentInput  sealed: SealedInput }
input TaskUpdate { id: ID!  patch: TaskPatch  sealed: SealedInput   # sealed accounts replace the sealed record
                   ifUnchangedBy: JSON }                              # offline.md D11: mandatory for tasks
input TaskPatch  { title: String  description: String  progress: Progress  due: LocalDateTime
                   priority: Int  addKeywords: [String!]  removeKeywords: [String!] }

type TaskConnection { nodes: [Task!]!  edges: [TaskEdge!]!  pageInfo: PageInfo!
                      totalCount: Int  queryState: State!  canCalculateChanges: Boolean! }
type TaskEdge { cursor: String!  node: Task! }
type TaskChanges { oldState: State!  newState: State!  hasMoreChanges: Boolean!
                   created: [Task!]!  updated: [Task!]!  destroyed: [ID!]! }
type TaskSetPayload { newState: State!  created: [CreatedTask!]!  updated: [ID!]!  destroyed: [ID!]!
                      notCreated: [SetError!]!  notUpdated: [SetError!]!  notDestroyed: [SetError!]! }
type CreatedTask { clientId: String!  task: Task! }

extend type Query {
  tasks(accountId: ID!, ids: [ID!]!): [Task]!                                  @auth(action: "Task.get")
  taskSearch(accountId: ID!, filter: TaskFilter, sort: [TaskSort!],
             first: Int, after: String, last: Int, before: String,
             anchor: ID, anchorOffset: Int): TaskConnection!                   @auth(action: "Task.query")
  taskChanges(accountId: ID!, sinceState: State!, maxChanges: Int = 500): TaskChanges!  @auth(action: "Task.changes")
  taskSearchChanges(accountId: ID!, filter: TaskFilter, sort: [TaskSort!],
                    sinceQueryState: State!, maxChanges: Int, upToId: ID): QueryChanges!  @auth(action: "Task.queryChanges")
}
extend type Mutation {
  createTasks(accountId: ID!, create: [TaskCreate!]!, idempotencyKey: String): TaskSetPayload!   @auth(action: "Task.create")
  updateTasks(accountId: ID!, update: [TaskUpdate!]!): TaskSetPayload!                     @auth(action: "Task.update")
  destroyTasks(accountId: ID!, ids: [ID!]!): TaskSetPayload!                               @auth(action: "Task.destroy")
}
```

**4. Cedar** (`spec/generated/kin.cedarschema`, empty namespace per Kith spec §9.8, and the action table the
start-up check uses):

```cedarschema
entity Operation;
entity TaskList = { ownerId: String, acl?: { mayReadItems?: Set<String>, mayWriteItems?: Set<String>,
                                             mayRemoveItems?: Set<String>, mayAdmin?: Set<String> } };
entity Task = { id: String, accountId: String, taskListId: String };       // readable fields only
type Request = { operationType: String, field: String, actor?: String,
                 caller?: { did: String, subjects: Set<String>, kind: String },
                 client?: { firstParty: Bool, scopes: Set<String> } };
action "Task.get", "Task.query", "Task.changes", "Task.queryChanges", "Task.create", "Task.update", "Task.destroy"
  appliesTo { principal: User, resource: [Operation, TaskList], context: Request };
action "Task.read" appliesTo { principal: User, resource: Task, context: Request };
```

**5. JSON Schema and OpenAPI** (`spec/generated/jsonschema/Task.json`, also `components.schemas.Task` in
`openapi.json`; Task gets no REST routes, only the components, which JMAP documentation and MCP reuse):

```json
{ "$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://kin.example/schema/Task.json",
  "title": "Task", "type": "object",
  "properties": {
    "id": { "type": "string", "pattern": "^K[a-z2-7]{16,40}$", "readOnly": true },
    "taskListId": { "type": "string" },
    "created": { "type": "string", "format": "date-time", "readOnly": true },
    "updated": { "type": "string", "format": "date-time", "readOnly": true },
    "uid": { "type": "string" },
    "title": { "type": "string" }, "description": { "type": ["string", "null"] },
    "progress": { "enum": ["needs-action", "in-process", "completed", "failed", "cancelled"] },
    "due": { "type": ["string", "null"] }, "priority": { "type": "integer", "minimum": 0, "maximum": 9 },
    "keywords": { "type": "object", "additionalProperties": { "const": true } }
  },
  "required": ["id", "taskListId", "uid", "title"], "x-kin-sealed": ["uid", "title", "description",
  "progress", "due", "priority", "keywords", "alerts"] }
```

**6. MCP tools** (`spec/generated/mcp-tools.json`; served by `kin-mcp` on `rmcp` 3.11):

| Tool | Runs | Scope | Hints |
|---|---|---|---|
| `task_search` | registered document `TaskSearch` (filter, sort, `first` at most 50) | `kin.tasks.read` | read-only |
| `task_get` | `TaskGet` | `kin.tasks.read` | read-only |
| `task_create` | `TaskCreate`, with a generated `idempotencyKey` | `kin.tasks.write` | — |
| `task_update` | `TaskUpdate` | `kin.tasks.write` | — |
| `task_destroy` | `TaskDestroy` | `kin.tasks.delete` | `destructiveHint: true` |

On a sealed account the server's tools see metadata only, so `task_search` with a text filter answers
`UNSUPPORTED_FILTER`; the bridge's MCP server runs the same tools over the local executor.

**7. Client local store** (`spec/generated/client-store.sql`, executed by the engine worker, `client.md` §3.3):

```sql
CREATE TABLE task(account TEXT, id TEXT, task_list_id TEXT, updated INTEGER,
                  progress INTEGER, due INTEGER, priority INTEGER,     -- decrypted, for local filters and sorts
                  doc BLOB,                                            -- the decrypted record
                  base BLOB,                                           -- last server version, for three-way merge
                  PRIMARY KEY(account, id)) WITHOUT ROWID;
CREATE INDEX task_by_list ON task(account, task_list_id, due);
CREATE VIRTUAL TABLE task_fts USING fts5(title, description, content='', contentless_delete=1);
-- type_state(account, 'Task', state, has_all) as in client.md §3.3; pending_op rows carry TaskPatch
```

**8. Kith row resource** (generated `ToResource`): `Resource::new("Task", &id)` with attributes `id`, `accountId`,
`taskListId`, the readable fields only, so a policy cannot depend on content the server cannot read.

What the developer writes by hand for Task: the service functions that are not generic (none for Task; for Email,
`Email/parse`, `SearchSnippet/get`, `EmailSubmission/set`), and the Cedar policies.

---

## 12. GraphQL schema outline for mail

[P] Generated from the mail descriptors, then trimmed here for reading. Conventions: ids are Kin ids (the same
string as in JMAP); every root field carries `@auth(action:)`; readable metadata are plain fields; sealed content
sits in `content`; method errors become `extensions.code`; set errors are data.

```graphql
directive @auth(action: String) on FIELD_DEFINITION | OBJECT

scalar UTCDate        # RFC 3339 in UTC (RFC 8620 section 1.4)
scalar State          # opaque JMAP state string
scalar BlobId
scalar Base64Url
scalar JSON           # header values by form, Object Metadata values

interface Node { id: ID! }

type Query {
  node(id: ID!): Node                                              @auth(action: "Node.get")
  nodes(ids: [ID!]!): [Node]!                                      @auth(action: "Node.get")
  session: Session!                                                @auth(action: "Session.get")

  mailboxes(accountId: ID!, filter: MailboxFilter, sort: [MailboxSort!]): [Mailbox!]!   @auth(action: "Mailbox.query")
  emails(accountId: ID!, ids: [ID!]!): [Email]!                    @auth(action: "Email.get")
  emailSearch(accountId: ID!, filter: EmailFilter, sort: [EmailSort!], collapseThreads: Boolean = false,
              first: Int, after: String, last: Int, before: String,
              anchor: ID, anchorOffset: Int): EmailConnection!     @auth(action: "Email.query")
  threads(accountId: ID!, ids: [ID!]!): [Thread]!                  @auth(action: "Thread.get")
  identities(accountId: ID!): [Identity!]!                         @auth(action: "Identity.get")
  emailSubmissions(accountId: ID!, filter: EmailSubmissionFilter,
                   first: Int, after: String): EmailSubmissionConnection!   @auth(action: "EmailSubmission.query")
  vacationResponse(accountId: ID!): VacationResponse               @auth(action: "VacationResponse.get")
  quotas(accountId: ID!): [Quota!]!                                @auth(action: "Quota.get")

  mailboxChanges(accountId: ID!, sinceState: State!, maxChanges: Int = 500): MailboxChanges!  @auth(action: "Mailbox.changes")
  emailChanges(accountId: ID!, sinceState: State!, maxChanges: Int = 500): EmailChanges!      @auth(action: "Email.changes")
  threadChanges(accountId: ID!, sinceState: State!, maxChanges: Int = 500): ThreadChanges!    @auth(action: "Thread.changes")
  emailSearchChanges(accountId: ID!, filter: EmailFilter, sort: [EmailSort!], collapseThreads: Boolean = false,
                     sinceQueryState: State!, maxChanges: Int, upToId: ID): QueryChanges!      @auth(action: "Email.queryChanges")
}

type Mutation {
  createMailboxes(accountId: ID!, create: [MailboxCreate!]!, idempotencyKey: String): MailboxSetPayload!  @auth(action: "Mailbox.create")
  updateMailboxes(accountId: ID!, update: [MailboxUpdate!]!): MailboxSetPayload!                     @auth(action: "Mailbox.update")
  destroyMailboxes(accountId: ID!, ids: [ID!]!, onDestroyRemoveEmails: Boolean = false): MailboxSetPayload!  @auth(action: "Mailbox.destroy")
  updateEmails(accountId: ID!, update: [EmailUpdate!]!): EmailSetPayload!                            @auth(action: "Email.update")
  destroyEmails(accountId: ID!, ids: [ID!]!): EmailSetPayload!                                       @auth(action: "Email.destroy")
  "Drafts: `clear` for hosted accounts; `sealed` (built by the SDK, e2ee.md §7.5) for sealed ones."
  createEmails(accountId: ID!, create: [EmailCreate!]!, idempotencyKey: String): EmailSetPayload!   @auth(action: "Email.create")
  sendEmail(accountId: ID!, submission: EmailSubmissionCreate!, idempotencyKey: String): EmailSubmissionPayload!  @auth(action: "EmailSubmission.create")
  cancelSubmission(accountId: ID!, id: ID!): EmailSubmissionPayload!                                 @auth(action: "EmailSubmission.update")
  setVacationResponse(accountId: ID!, input: VacationResponseInput!): VacationResponse!              @auth(action: "VacationResponse.update")
  createUploadSession(accountId: ID!, size: Int!, type: String!): UploadSession!                     @auth(action: "Blob.upload")
}

type Subscription {
  "Hints only: fetch data with the matching *Changes field (section 4.2)."
  stateChanged(accountIds: [ID!], types: [DataType!]): StateChange!                                   @auth(action: "StateChange.subscribe")
}

type Session { username: String!  accounts: [Account!]!  capabilities: JSON!  state: State! }
type Account implements Node { id: ID!  name: String!  isPersonal: Boolean!  isReadOnly: Boolean!
                               capabilities: [String!]!  sealed: Boolean! }

type Mailbox implements Node @auth {
  id: ID!  accountId: ID!
  name: String                                   # null when sealed (e2ee.md §7.3); address folders keep theirs
  sealedName: Base64Url  nameTag: Base64Url
  parent: Mailbox  role: MailboxRole  sortOrder: Int!
  totalEmails: Int!  unreadEmails: Int!  totalThreads: Int!  unreadThreads: Int!
  myRights: MailboxRights!  isSubscribed: Boolean!
  shareWith: [ShareGrant!]                       @auth(action: "Mailbox.readShares")
  deliveryAddress: String                        # Kin extension (jmap.md D6, section 9.7)
  emails(filter: EmailFilter, sort: [EmailSort!], first: Int, after: String): EmailConnection!
  metadata(namespace: String!): JSON             # Object Metadata (jmap.md section 9.9)
}

type Email implements Node @auth {
  id: ID!  accountId: ID!  blobId: BlobId!
  thread: Thread!  mailboxes: [Mailbox!]!  keywords: [String!]!
  size: Int!  receivedAt: UTCDate!  origin: EmailOrigin!
  content: EmailContent                          # null on the server for sealed accounts
  sealed: SealedObject                           # the envelope, in every mode (e2ee.md D2)
  download: BlobLink!
  snippet: SearchSnippet                         # only inside emailSearch with a text filter (hosted or local)
  metadata(namespace: String!): JSON
}

type EmailContent {
  messageId: [String!]  inReplyTo: [String!]  references: [String!]
  sender: [EmailAddress!]  from: [EmailAddress!]  to: [EmailAddress!]  cc: [EmailAddress!]
  bcc: [EmailAddress!]  replyTo: [EmailAddress!]
  subject: String  sentAt: UTCDate  preview: String!  hasAttachment: Boolean!
  bodyStructure: EmailBodyPart!
  textBody: [EmailBodyPart!]!  htmlBody: [EmailBodyPart!]!  attachments: [EmailBodyPart!]!
  bodyValue(partId: String!, maxBytes: Int): EmailBodyValue
  header(name: String!, form: HeaderForm = RAW, all: Boolean = false): JSON
  deliveredTo: [String!]                         # Kin extension (jmap.md D6)
  remoteContent: RemoteContentReport             # jmap.md section 9.1 (R4)
}

type SealedObject { v: Int!  ring: Base64Url!  lineage: Int!  epoch: Int!  keyGeneration: Int!
                    keyEnvelope: Base64Url!  parts: [SealedPart!]!  summary: Base64Url
                    sealedSize: Int!  signer: String  sig: Base64Url }        # e2ee.md section 7.4

type Thread implements Node @auth { id: ID!  accountId: ID!  emails(first: Int, after: String): EmailConnection! }

type EmailConnection { nodes: [Email!]!  edges: [EmailEdge!]!  pageInfo: PageInfo!
                       totalCount: Int  queryState: State!  canCalculateChanges: Boolean!  position: Int! }
type EmailEdge { cursor: String!  node: Email! }
type PageInfo { hasNextPage: Boolean!  hasPreviousPage: Boolean!  startCursor: String  endCursor: String }

input EmailFilter {                              # RFC 8621 section 4.4.1
  inMailbox: ID  inMailboxOtherThan: [ID!]  before: UTCDate  after: UTCDate  minSize: Int  maxSize: Int
  hasKeyword: String  notKeyword: String
  allInThreadHaveKeyword: String  someInThreadHaveKeyword: String  noneInThreadHaveKeyword: String
  hasAttachment: Boolean
  text: String  from: String  to: String  cc: String  bcc: String  subject: String  body: String
  header: [String!]                              # content filters: hosted accounts, or the local executor
  and: [EmailFilter!]  or: [EmailFilter!]  not: [EmailFilter!]
}
input EmailSort { property: EmailSortProperty!  isAscending: Boolean = false  keyword: String  collation: String }
input EmailUpdate { id: ID!  patch: EmailPatch! }          # no precondition on mail (offline.md D11)
input EmailPatch { addKeywords: [String!]  removeKeywords: [String!]  setKeywords: [String!]
                   addMailboxIds: [ID!]  removeMailboxIds: [ID!]  setMailboxIds: [ID!] }   # compiled to PatchObject
input EmailCreate @oneOf { clear: EmailCreateClear  sealed: EmailCreateSealed }

type EmailSetPayload { oldState: State  newState: State!
                       created: [CreatedEmail!]!  updated: [ID!]!  destroyed: [ID!]!
                       notCreated: [SetError!]!  notUpdated: [SetError!]!  notDestroyed: [SetError!]! }
type SetError { id: String!  type: SetErrorType!  description: String  properties: [String!] }
enum SetErrorType { FORBIDDEN OVER_QUOTA TOO_LARGE RATE_LIMIT NOT_FOUND INVALID_PATCH WILL_DESTROY
                    INVALID_PROPERTIES SINGLETON ALREADY_EXISTS MAILBOX_HAS_CHILD MAILBOX_HAS_EMAIL
                    BLOB_NOT_FOUND TOO_MANY_KEYWORDS TOO_MANY_MAILBOXES STATE_MISMATCH }

type BlobLink { url: String!  expiresAt: UTCDate!  type: String!  size: Int! }
type UploadSession { url: String!  expiresAt: UTCDate!  maxChunkSize: Int! }
type StateChange { accountId: ID!  changed: [TypeState!]! }
type TypeState { type: DataType!  state: State! }
enum DataType { MAILBOX THREAD EMAIL EMAIL_DELIVERY EMAIL_SUBMISSION IDENTITY VACATION_RESPONSE QUOTA }
enum EmailOrigin { INGEST CLIENT SMTP_SUBMISSION IMPORT }
```

Omitted for length but generated the same way: `Identity`, `EmailSubmission` (with `undoStatus`, `sendAt`,
`deliveryStatus`), `VacationResponse`, `Quota`, `MailboxRights`, `ShareGrant`, `EmailAddress`, `EmailBodyPart`,
`SearchSnippet`, `MailboxChanges` (with `updatedProperties`), `ThreadChanges`, `QueryChanges`.

---

## 13. Build order

Aligned with `product.md` §12 (M0 to M8) and `e2ee.md` §14 [P]:

| Step | When | What | Done when |
|---|---|---|---|
| 1 | M0 | `kin-schema` and `kin-schema-derive` with Mailbox, Thread, Email, Identity descriptors; type-registry rows, DDL proposals and JMAP property tables generated; golden files in CI | JMAP `/get`, `/changes`, `/query` for mail run off descriptors; CI fails on a stale generated file |
| 2 | M0 | `kith-graphql` in Kin's workspace (§2.4), with the eight checks of §2.4 as tests | The JS test suite's seven cases pass in Rust (already true for the prototype **[M]**) |
| 3 | M1 | Read-only GraphQL: `Query` (node, mailboxes, emails, emailSearch, threads, identities, session, `*Changes`), connections, limits of §7, DataLoaders, GraphQL over HTTP conformance, GraphiQL behind sign-in | A third party can sync mail metadata with `emailChanges`; the same service tests pass through JMAP and GraphQL |
| 4 | M1 | `stateChanged` over `graphql-transport-ws` and SSE, fed by the push bus | One bus message reaches a JMAP EventSource and a GraphQL subscriber |
| 5 | M2 | Mutations: update and destroy, then create (sealed input), `sendEmail`; idempotency keys; cost-based rate limits; trusted documents | MCP and the admin console run only registered documents |
| 6 | M2 | `kin-mcp` generated from descriptors; webhooks | An agent with a delegation token limited to `Email.query` can search and cannot update |
| 7 | before the first public release | Move `kith-graphql` upstream with `spec/test-vectors/graphql.json`; JS and Python adopt fail-closed and the interface fix | Three implementations pass one vector file |
| 8 | M3 | Local executor in `kin-sdk` and the bridge (loopback GraphQL with pairing); SDK codegen recipes | A plugin queries decrypted mail locally with the same document it would send to a hosted server |
| 9 | M4 to M7 | Files, calendars, contacts, notes, tasks: each a descriptor plus service code; GraphQL, MCP and Cedar come generated; versions for files and documents (R17) | Adding Task (§11.2) touches no GraphQL code by hand |
| 10 | M8 | Extension manifests (R15) with namespaced types and actions; dynamic registration; federation subgraph mode as an option | A plugin's types appear under `extensions { … }` with Kith caps derived from its manifest |

---

## 14. Risks and open questions

### 14.1 Risks

1. **async-graphql's maintenance.** No commit since 2026-04-21, 8.0 stuck at RC, 260 open issues; one secondary
   maintainer since late 2025 **[V]**. Mitigation: pin 7.2.1, keep Kin's use to the dynamic builder, `Extension`,
   `Guard`, `DataLoader` and execution, contribute fixes, and keep juniper as the fallback; generated code means the
   switch is one adapter crate.
2. **Two APIs drift** if anyone writes GraphQL by hand. Mitigation: §10's rules and dual-transport tests.
3. **Sealed by default limits server-side GraphQL** to metadata, which may disappoint developers who expect content
   search. Mitigation: say so in the first paragraph of the API docs; ship the SDK and bridge executors; hosted mode
   for organisations that need server-side content queries.
4. **Abuse of a multi-tenant GraphQL endpoint.** Mitigation: §7 from the first release, with cost accounting per
   tenant.
5. **Kith's GraphQL mapping has gaps** (no GraphQL vectors, interfaces and subscriptions unchecked in JS, errors
   ignored) **[V]**. Mitigation: §2.7.
6. **Specification churn**: `@defer`/`@stream`, the Federation spec, persisted documents and batching are all
   unfinished **[V]**. Kin uses none of them in v1.
7. **CSRF** now that both `kith.md` and `client.md` choose a cookie session for the web client: the GraphQL
   endpoint must enforce the same `X-Kin-Request` header rule and `Origin` checks as JMAP (`client.md` §8.5, decision 12) or it
   becomes the weak door.
8. **Version skew** between third-party apps, SDK versions and self-hosted servers. Mitigation: §7.14's
   directive and the session's capability list.

### 14.2 Questions only the owner can answer

1. Is GraphQL a supported public API from the first mail release, or marked experimental until M2 (my
   recommendation: read-only and experimental in M1)?
2. Do you accept protocol-neutral action names (`Email.query`) instead of Kith's default (`Query.emails`) for
   every Kin policy and capability?
3. Should `kith-graphql` live in Kith (my recommendation) or in Kin?
4. Should the local bridge expose GraphQL and MCP on loopback by default, or only when the user turns it on?
   Local AI tools would read decrypted mail through it.
5. For hosted-mode organisations, should server-side GraphQL offer full-text content search (it needs a
   server-side index for those accounts)?
6. Is a federation story for enterprises wanted at all, or are plugins through manifests enough?

### 14.3 Assumptions I made

- `kin.example` stands for the domain that will host vendor capability URLs and schema `$id`s, as in `jmap.md`.
- The first-party client keeps JMAP as `client.md` designs; nothing here asks it to change.
- Task's readable fields follow `e2ee.md` §12's rule that whatever is not listed is sealed.
- The cost and limit numbers in §7 are starting points to tune with real traffic, not measured values.

---

## 15. Sources and files

Primary sources read in this session, with their saved copies:

- Kith v0.3.0: `spec/04-authorization.md`, `spec/09-schemas.md`, `spec/test-vectors/authz.json`,
  `packages/js/src/graphql.ts`, `packages/js/src/graphql.test.ts`, `packages/js/src/authz.ts`,
  `packages/python/src/kith/graphql.py`, `packages/python/src/kith/authz.py`, `examples/graphql/`,
  `examples/policy/bundle.template.json`, `crates/kith-core/src/authz.rs`, `crates/kith-core/src/session.rs`,
  `crates/kith-core/src/token.rs`, `docs/roadmap.md` (local checkout, read-only; extracted copy in `$X/kith-v0.3.0`).
- async-graphql 7.2.1 and 8.0.0-rc.5, async-graphql-derive 7.2.1, juniper 0.18.0: crate sources in
  `$X/cargo-home/registry/src/index.crates.io-1949cf8c6b5b557f/`; changelog `$W/async-graphql-CHANGELOG.md`;
  repository metadata `$W/gh/api_async-graphql.json`; issues `$W/D/gh/ag_issue_*.html`.
- crates.io metadata: `$W/crate_*.json`, `$W/A/crates_*.json`, `$W/C/crates/*.json`, `$W/D/crates/*.json`,
  `$W/E/aga-7.2.1-deps.json`; npm metadata: `$W/B/npm-*.json`, `$W/C/npm/`, `$W/D/npm/`.
- Tool landscape: `$W/A/` (Hasura, Nhost, PostGraphile, pg_graphql, Supabase, Grafbase, Exograph, Tailcall,
  Cosmo, AppSync, Apollo, Hive, the Federation spec, managed Postgres extension lists).
- GraphQL specifications and protocols: `$W/B/spec-graphql-org-September2026.html`,
  `$W/B/graphql-spec-changelogs-September2026.md`, `$W/D/pages/graphql_over_http_Sept2026.txt`,
  `$W/B/graphql-over-http-rfcs-*.md`, `$W/B/rfcs-graphql-org-1110.html`, `$W/D/pages/graphql_gap_49.txt`,
  `$W/D/gh/goh_pr_264.html`, `goh_pr_307.html`.
- Sync and offline: `$W/B/` (AppSync, Amplify, Apollo, urql, Relay, RxDB, Hasura, PostGraphile, live queries),
  `$W/D/pages/linear_delta_sync.txt`, `$W/C/msgraph/`.
- Define-once precedents: `$W/C/` (AT Protocol, Firebase, Supabase, Jazz, Convex, Microsoft Graph, Google, Smithy,
  TypeSpec, Protobuf, Stalwart).
- Local-first and E2EE GraphQL: `$W/D/pages/skiff_*`, `anytype_*`, `proton_bridge_*`, `pantalaimon_README.md`,
  `signal_cli_jsonrpc.adoc`, `bitwarden_cli_help.txt`, `1password_*`, `ceramic_future_recall.html`.
- Operations and DX: `$W/D/pages/github_*`, `shopify_*`, `linear_*`, `gitlab_*`, `armor_plugin_*`, `ibm_cost_spec.txt`,
  `apollo_server_cors.txt`, `$W/D/ietf/`, `$W/C/gqlmcp/`, `$W/C/mcp/`, `$W/C/rmcp/`.
- RFC 8620: `$W/C/jmap/rfc8620.txt`.
- Other reports read: `requirements.md`, `kith.md`, `jmap.md`, `client.md`, `product.md`, `conventions.md`,
  `inspiration.md`, `collab.md`, `e2ee.md` (and its drafts), `cloud.md` (S5, S11), `realtime.md` (D1 to D15, §5.11),
  `offline.md` (D3, D9, D11), `storage.md` (§7.11, §8.1), `versioning.md` (§10.4), `ecosystem.md` (its R19 rows), the
  hosting research's saved Lambda pages; `mail.md` and `cryptpad.md` skimmed for API-relevant parts.

Experiments (all reproducible from the scratch directory):

- `$X/wasmsize/` (workspace with `base`, `agsmall`, `agdyn`, `agmail`, `agmail8`, `jnsmall`), built with
  `CARGO_HOME=$X/cargo-home CARGO_TARGET_DIR=$X/target cargo build --release --target wasm32-unknown-unknown`;
  sizes in `$X/sizes.txt`; runner `$X/run.mjs` (Node 25.1.0).
- `$X/kithgql/` (async-graphql 7.2.1, kith-core v0.3.0 by path, cedar-policy 4.13.0), built with
  `CARGO_TARGET_DIR=$X/target-native cargo build --release`; run `$X/target-native/release/kithgql` (the eight GraphQL
  checks of §2.4) and `$X/target-native/release/policies` (the eight policy decisions of §2.5).
- Toolchain: rustc 1.96.0, Apple M4 Max.
