# Research critique: contradictions, corrections, coverage

Completeness critic for the research phase, 2026-11-22.

Inputs: `requirements.md`; the structured summaries of `kith`, `conventions`, `jmap` and `inspiration` (workflow
journals); the summaries of the other thirteen reports; the executive sections of `mail`, `product` and `cryptpad`;
and the sections of the full reports that a conflict needed (listed in section 7). Every correction in section 2 was
checked today at the primary source named next to it. Raw downloads and the one helper script are in
`research/scratch-critique/`. Nothing under `/Users/carter/Code` was modified; Kith was read with
`git --no-optional-locks show v0.3.0:<path>` only.

---

## 0. The short version

1. **The architecture is coherent.** Twenty reports converge on: JMAP as the semantic master; every object sealed in
   one KINS format with "hosted", "org reader" and "key service" as reader lists, not storage modes; Postgres for
   every mutable fact and a bucket for immutable sealed bytes; yrs on a sealed relay for documents; a hint-only bus;
   a backend-for-frontend cookie session; Leptos client with SQLite FTS5 on OPFS; a box-first hosting ladder. The
   disagreements are mostly about defaults, encodings and ordering, and each has a clear resolution below.
2. **Three reports predate the owner's "sealed by default" answer and are now wrong in places:** `kith.md` §4.6
   ("no E2EE in v1"), `product.md` (M0 third-party JMAP client, M1 server search, M3 IMAP sync, M5 CalDAV sync, M6
   "keep both versions", M9 E2EE late) and the first draft of `storage.md`. `e2ee.md` D27 already says so; the
   roadmap must be re-baselined (C13).
3. **Two recommended constructions should not ship as written.**
   - `versioning.md`'s keyed FastCDC with a gear table derived from the ring key belongs to a class with published
     key-recovery attacks (ePrint 2025/558 broke the keyed CDC of Borg, Bupstash, Duplicacy, Restic and Tarsnap). Ship
     one unit per version (profile 0) until a provably secure construction passes the crypto review (C8, F2).
   - `hosting.md`'s rule "write all Kin SQL to the Aurora DSQL subset from the first migration" collides with
     `storage.md`: DSQL's documented DDL has no row-level security and no partitioning, and isolation is fixed at
     Repeatable Read with optimistic concurrency and a 3,000-row cap. Keep Postgres as the only target (C15, F1).
4. **One decision must be taken before the first passkey is registered: the origin layout and the Kith hub's RP ID.**
   Kith's `HubConfig.rp_id` is configurable (default: the issuer's host). With the hub at `id.<domain>` and
   `rp_id = <domain>`, Kin's own origin can run the WebAuthn PRF ceremony that `e2ee.md` needs without related origins.
   Tenant custom domains for webmail cannot, and user content must then live on another registrable domain (C11, F5).
5. **Kith is the critical path.** Sealed accounts in the browser need Kith changes that do not exist at v0.3.0
   (verified: passkey devices get `xkey: None`, no PRF anywhere, the vault is "HPKE-shaped" not RFC 9180, no CORS or
   TOTP fix in a tagged release, `Engine::authorize` gives resources no parents, one SQLite connection). Whether Kith
   takes them, and when, is the owner's most consequential answer after "is there a hosted service" (section 6).
6. **Image:** build on glibc, not musl. Wasmtime lists both musl targets as Tier 3, "Not Production Ready" (verified);
   Kith is tested on glibc only. The play image (`aio`, Postgres inside) and the production image (`slim`) are both
   right; `:latest` should not exist (C2).
7. **Four facts the design leans on changed or were stale:** Azure Communication Services (including Email) is retired
   from 30 September 2028, so `cloud.md`'s Azure relay must change; DigitalOcean blocks 25, 465 and 587 on every
   Droplet with no stated unblock path; Safari 16.4+ does send `Sec-Fetch-Site/Mode/Dest`; the owner's Lambda claim is
   true (1,800 s on the quotas page).
8. **Follow-up research: two tasks**, both measurements that could move defaults: sealed-mailbox cold start and search
   in the browser, and installed-web-app storage plus WebAuthn PRF behaviour (section 4).

---

## 1. Contradictions and resolutions

Each entry names the reports, the disagreement, and the resolution with its reason. Where I checked a primary source
myself, the source is in section 2 or 7.

Checked and found **without** a contradiction: the client framework (every report that names one assumes Leptos;
`conventions.md` and `ecosystem.md` only list Dioxus, Yew and Sycamore as inventory), the CRDT library (yrs 0.28.2
everywhere, Loro as the fallback, Automerge only in `collab.first-agent.md`'s benchmark), the sign-in flow (backend for
frontend with a `__Host-` cookie in `kith`, `client`, `api`, `realtime` and `hosting`; bearer tokens for third parties
in `jmap` and `mail`), and the message archive form (raw RFC 5322 bytes are the truth in `mail.md` D22, `storage.md` and
`e2ee.md`). Crate versions cited across reports agree with crates.io today except where F6, F7 and F13 say otherwise.

### C1. Where the Kith hub runs
- **Between:** `kith.md` decision 8 (embed `kith-hub` for the all-in-one image, external hub in production);
  `conventions.md` (publish a Kith image and add it to Compose); `cloud.md` (hub as its own container on
  `id.<domain>`, embedded only for demo or "preview until a kith image exists"); `ecosystem.md` (assumed embedding);
  `product.md` §3.2 (either, zero extra steps); `hosting.md` (cluster and serverless need a hub that keeps state in a
  database).
- **Resolution:** one `embedded-hub` cargo feature in every image. In the demo and `aio` image it serves the hub at the
  same origin (`http://localhost:8080`, as `kith.md` ran it). In the production box the same process serves the hub on
  its own hostname `id.<domain>` through host-based routing: that meets `cloud.md`'s own-origin rule and needs no Kith
  image, which does not exist. A separate Kith container replaces it once Kith publishes one. The cluster tier waits
  for a Postgres-backed hub store (a Kith change); until then the hub runs on one designated node. Set `rp_id` before
  first boot (C11).

### C2. Image base, libc, build and tags
- **Between:** `conventions.md` (glibc: `rust:1.100-slim-trixie` to `distroless/cc-debian13:nonroot`, no cargo-chef,
  tags `X.Y.Z`, `X.Y`, `latest`); `ecosystem.md` (static musl, `distroless/static-debian13:nonroot` for `slim`,
  `alpine:3.24` + PostgreSQL 18 for `aio` as the default tag, cargo-chef, jemalloc, no `latest`); `product.md` (one
  image name, demo and serve modes, `:1` major tag, "no reliance on `:latest`").
- **Resolution:** glibc. `slim` on `distroless/cc-debian13:nonroot`; `aio` on Debian trixie with PostgreSQL 18 (PGDG
  packages, or the official `postgres:18-trixie` base) plus the same binary; native amd64 and arm64 jobs. Reasons:
  wasmtime (the plugin host of R10) supports `x86_64-unknown-linux-gnu` at Tier 1 and `aarch64-unknown-linux-gnu` at
  Tier 2 but both musl targets only at Tier 3 (verified, F8); Kith is tested on glibc only (`ecosystem.md`); musl's
  allocator needs jemalloc to perform. Alpine's smaller Postgres footprint does not matter for a play image. Tags
  follow `product.md` and `ecosystem.md`: `X.Y.Z`, `X.Y`, `X` from 1.0, `-slim` suffix, no `latest`; `kin:1` is the play
  image unless the owner flips it. cargo-chef is a CI-speed choice, not a policy one.

### C3. Container ports and the client address
- **Between:** `mail.md` §9.2 (25, 465, 587, 443, 80); `ecosystem.md` (8080, 8443, 2525, 4465, 5587 inside the
  container); `cloud.md` (host networking, uid 65532, host sysctl `ip_unprivileged_port_start=25`); `product.md`
  (8080 in every mode, 25 and 443 in serve mode).
- **Resolution:** listen ports are settings. The image defaults to the high ports, which work as non-root under Docker
  and Kubernetes; Compose maps 25 to 2525 and so on; the Terraform layout keeps host networking on the standard ports
  through the sysctl. Keep `mail.md`'s rule: in `direct` mode, refuse IP-based policy when the peer address is a private
  or bridge address, and accept PROXY protocol v2 from a named front proxy.

### C4. Where the sealed document and summary of a message live
- **Between:** `storage.md` (kin-doc and kin-sum as `bytea` in Postgres) and `e2ee.md` §6.1 step 9 (all three parts to
  the bucket).
- **Resolution:** `storage.md`, with a size cut-over (documents above a threshold such as 64 KiB go to the bucket). It
  saves two PUTs per message and keeps every listing off the bucket; the cost is about 5 GiB of Postgres per million
  messages. The sealed format does not change, only where the bytes sit. `e2ee.md` should record the agreement, the
  recovery footer and the derived object id (`storage.md` asks for all three).

### C5. When per-recipient work happens on inbound mail
- **Between:** `mail.md` P1 (file per recipient after the 250) and `e2ee.md` D3 / `storage.md` (all per-recipient
  work, including sealing, before the 250; one sealed raw object per recipient account in v1).
- **Resolution:** before the 250. Sealing by default leaves no other place that avoids a readable spool, and `mail.md`
  D11 already puts every decision before the final reply. Design the shared per-transaction object (one CEK,
  per-recipient key envelopes, a small per-recipient prefix object for `Delivered-To`) as the v2 path for large
  internal fan-out.

### C6. JMAP id scheme
- **Between:** `ecosystem.md` §4.19 (UUIDv7, base64url, 22 characters); `storage.md` §7.1 (email id = `receivedAt` in
  microseconds with a +1 bump, thread id = first email's id, other ids from a per-account counter, a type letter plus
  base32); `jmap.md` D15 (a time-descending component).
- **Resolution:** `storage.md`. No sequences on hot paths (poolers and RDS Proxy pin on `nextval`), id order equals the
  default sort, the letter prefix follows RFC 8620's own advice. UUIDv7 stays for tenant and account public ids. The
  per-account counter row would be a hot spot under optimistic concurrency, one more reason not to target DSQL (C15).

### C7. What a blob id names
- **Between:** `conventions.md` (identify files by the plaintext dm-unixfs-1 CID, to match drive-mind); `storage.md`
  (blobId = dm-unixfs-1 CID over the stored sealed bytes); `versioning.md` (a version's address is the raw CIDv1 of its
  sealed manifest; plaintext CID inside); `e2ee.md` D16 (ids derived from ciphertext).
- **Resolution:** a JMAP blobId always names sealed bytes. For mail raw objects and single-unit file versions it is the
  CID of the sealed stream object (`storage.md`). For chunked file versions it is the CID of the sealed manifest
  (`versioning.md`). Define the manifest form from day one, even when it lists one unit, so chunking can arrive later
  without changing blob semantics. The plaintext dm-unixfs-1 CID and whole-file SHA-256 live only inside sealed
  metadata: drive-mind compatibility is kept on the client, and the server gets no confirmation-of-file oracle.

### C8. How file versions are chunked
- **Between:** `e2ee.md` D16, `storage.md` and `conventions.md` (fixed 1 MiB STREAM chunks, dm-unixfs-1 leaves) and
  `versioning.md` (keyed FastCDC with a gear table derived from the ring key, chunks packed into 16 MiB objects; it
  measured 1.2 to 5.8% new data per edit).
- **Resolution:** ship profile 0 (one unit per version) in v1. The keyed construction is the class broken in ePrint
  2025/558, which recovers the chunking key of five deployed schemes from weak known- or chosen-plaintext access, and
  in ePrint 2025/532 (F2). A secret gear table is the same idea as Borg's keyed buzhash table. Revisit with 2025/558's
  provably secure construction after the independent crypto review `e2ee.md` D20 already requires.

### C9. Encodings of signed records, and a duplicated sharing log
- **Between:** `e2ee.md` §5.7 (CDDL, deterministic DAG-CBOR for epoch, reader and share records) and `versioning.md`,
  `storage.md`, `dns.md`, `conventions.md` (RFC 8785 JSON hash chains for audit, the destroy ledger, domain history,
  and in `versioning.md` also for sharing, policy and settings).
- **Resolution:** two encodings, each with one job. Records that clients verify cryptographically (epochs, readers,
  shares, snapshot references) use DAG-CBOR as `e2ee.md` specifies. Operator audit chains (admin actions, domain
  history, destroy ledger) use RFC 8785 JSON as `pvlt` does. Sharing has one authoritative log, `e2ee.md`'s signed epoch
  chain; the audit chain references its entries by CID instead of recording sharing a second time.

### C10. How mail HTML reaches the screen
- **Between:** `client.md` §5.2 and §13 (DOMParser plus a second-line element filter, frame CSP with
  `style-src 'unsafe-inline'`, frame served from `u.<domain>`); `tracking.md` (no sender HTML reaches the browser: a
  typed render tree built by a fixed-table bootstrap, `style-src 'none'` with styling through CSSOM, frame document from
  the shell origin); `ecosystem.md` §4.29 (ammonia and lol_html as the engines).
- **Resolution:** `tracking.md`. It has the measurements: 6 auto-firing vectors still leak under sandbox plus strict
  CSP, and a plausible ammonia mail configuration leaks 7. `kin-sanitizer` on html5ever and cssparser, ammonia only as a
  differential oracle. Which origin serves the frame document follows C11. Firefox and WebKit remain unmeasured; the
  three-engine release gate in `tracking.md` covers that.

### C11. Origins, the passkey RP ID and user content
- **Between:** `offline.md` D1 (one origin per tenant); `e2ee.md` open question 9 (serve the web client only from the
  provider's origin); `client.md` and `cloud.md` (user content on `u.<domain>`); `tracking.md` (frame from the shell
  origin, a separate registrable domain only when hardened); `e2ee.md` K11 and `client.md` (PRF at Kin's origin needs
  WebAuthn related origins or a separate Kin-origin "vault passkey").
- **Resolution:** one registrable domain per deployment. The app at `<domain>` (hosted: `<tenant>.<provider-domain>`),
  the hub at `id.<domain>`, and `rp_id = <domain>` set before the first passkey is registered, because a credential's
  RP ID never changes. WebAuthn lets an origin use any registrable suffix of its own host as the RP ID, so Kin's origin
  then runs the PRF ceremony with the same passkey and no related-origins file (F5). Consequences: (a) webmail on tenant
  custom domains needs a separate vault passkey per origin, so it comes later; mail itself on custom domains is
  unaffected; (b) every same-site page can ask for assertions under that RP ID, so user content goes on a separate
  registrable domain, or every user-content response carries `Content-Security-Policy: sandbox` and
  `Content-Disposition: attachment` (opaque origins cannot call WebAuthn).

### C12. Notes and offline conflicts
- **Between:** `jmap.md` and `product.md` (notes are Markdown FileNodes; M6 keeps both versions and offers a merge)
  and `collab.md`, `client.md`, `offline.md` (notes are yrs documents whose FileNode blob is the Markdown rendition).
- **Resolution:** `collab.md`'s model. M6's criterion becomes "concurrent offline edits merge without loss"; edits
  made outside Kin (WebDAV) are merged back into the CRDT as a diff, as `collab.md` describes.

### C13. The roadmap against "sealed by default"
- **Between:** `product.md` M0 (a third-party JMAP client reads the demo mailbox), M1 (server search on 100,000
  messages), M3 (Apple Mail and Thunderbird sync over IMAP), M5 (CalDAV/CardDAV sync), M9 (E2EE late) and `kith.md` §4.6
  ("no E2EE in v1") against `e2ee.md` D11, D12 and D27 (sealed accounts do not advertise `urn:ietf:params:jmap:mail`;
  IMAP and DAV only for hosted accounts or through the local bridge; format, vectors and Kith vault changes before any
  account data is stored), confirmed by the owner.
- **Resolution:** re-baseline the milestones. E0 (format spec, Python reference, vectors, Kith vault changes) precedes
  M0's data model freeze. Demo and seed accounts run in hosted mode (host agent as a reader), which makes the
  third-party JMAP check and the "one click per sample user" demo possible. M1 search is client-side with a measured
  target (follow-up 1). M3 and M5 criteria apply to hosted accounts and to the bridge.

### C14. Default bus and adapter order
- **Between:** `realtime.md` (in-process broadcast on a box; batched Postgres NOTIFY outside write transactions plus a
  2-second sweep in a cluster; adapters Valkey, NATS, AMQP, SNS+SQS); `cloud.md` §9 (`backplane` default `postgres`,
  but `sqs` on AWS in the HA tier); `storage.md` (NOTIFY in its own transaction or AMQP, SNS/SQS, NATS adapters).
- **Resolution:** `realtime.md`. Postgres in every tier including AWS HA; Valkey is the first adapter; AMQP and
  SNS+SQS are behind the same trait and ship when the owner wants them (section 6). The bus carries doorbells only
  (`e2ee.md` D25).

### C15. Which database the serverless mode uses
- **Between:** `hosting.md` H14 and §7.4 (Aurora DSQL, all Kin SQL held to a DSQL-compatible subset from the first
  migration) and `storage.md` (FORCE ROW LEVEL SECURITY with `SET LOCAL kin.tenant_no`, a monthly-partitioned change
  log, the per-account row lock, `tsvector` with `btree_gin` for hosted search) and `conventions.md` (immutability
  triggers).
- **Resolution:** do not constrain Kin's SQL to DSQL. DSQL's documented DDL has no `CREATE POLICY` or row-level
  security, no partitioning, no triggers and no extensions; LISTEN/NOTIFY and temporary tables are absent; isolation is
  Repeatable Read only, with optimistic concurrency and 3,000 rows per transaction (F1). `storage.md`'s tenant isolation
  and retention design do not run there. If a serverless mode is built, it uses Aurora Serverless v2 or ordinary
  Postgres. The cheapest AWS layout is then the box (about $18 to $20 a month), not the $9 hybrid.

### C16. Serverless in v1, and Azure Container Apps
- **Between:** `cloud.md` (no serverless layout in v1; Fly.io only as an experiment; Container Apps needs research) and
  `hosting.md` (build order box, cluster, AWS hybrid, AWS full serverless, Azure Container Apps module).
- **Resolution:** v1 is the box, then the cluster. Serverless modes only after the owner commits to an AWS-hosted
  service (section 6, question 1); Container Apps after that. Handlers stay transport-independent, as both reports ask.

### C17. Azure outbound mail
- **Between:** `cloud.md` 2.5 and 3.3 (Azure Communication Services Email as Azure's relay, $1.28 for 5,000 messages)
  and `hosting.md` (ACS is retiring).
- **Resolution:** `hosting.md`; verified (F4). Azure uses SES over 587 or another relay; ACS is not offered.

### C18. Box prices
- **Between:** `cloud.md` ($18.00 DigitalOcean plus relay, $20.07 AWS, $23.39 Azure) and `hosting.md` ($17.00, $18.31,
  $21.16).
- **Resolution:** the gap is line items (a $1 DigitalOcean volume, 30 GB gp3, a DNS zone, alarms and SES in
  `cloud.md`). Use `cloud.md`'s itemised table as the one cost model.

### C19. Time crate
- **Between:** `conventions.md` (`time` 0.3, from pvlt) and `ecosystem.md` (`jiff` 1.0.2 with `jiff-sqlx`).
- **Resolution:** `jiff`: the calendar needs IANA zones and DST-correct arithmetic, and the client uses it already.
  `time` stays as a transitive dependency.

### C20. App passwords for legacy clients
- **Between:** `mail.md` D18 ("PLAIN with Kith-issued app passwords"), `kith.md` (Kith has no static credential; app
  passwords would be a second store outside Kith) and `e2ee.md` D12 (app passwords send-only on sealed accounts).
- **Resolution:** app passwords are Kin-held, scoped and revocable; submission-only on sealed accounts; IMAP only on
  hosted accounts. Kith factors at v0.3.0 are WebAuthn, TOTP and federated sign-in only (F9).

### C21. Administrator sign-in fallback and demo sign-in
- **Between:** `product.md` §3.2 (wizard: "a passkey, with a password as fallback"; demo: "one click per sample user")
  and Kith v0.3.0 (no password factor; a TOTP code alone signs in, which is a bug fixed only in the uncommitted tree;
  passkeys need `http://localhost` or HTTPS).
- **Resolution:** no passwords. The fallback is an upstream OIDC provider (Kith's federated factor) or a recovery kit.
  The demo's one-click sign-in needs a demo-only issuance path (Kith's `HubSigner` or agent devices, which `kith.md`
  already uses in tests) and hosted-mode demo accounts (C13).

### C22. Transport order and the resume cursor
- **Between:** `collab.md` (HTTP POST plus SSE first, WebSocket later; one SSE stream per engine resumed by
  `Last-Event-ID` = document seq); `client.md` (WebSocket preferred when the session offers it); `hosting.md`
  (`Last-Event-ID` = account modseq); `realtime.md` (both first-class, fallback to SSE).
- **Resolution:** build SSE plus POST first (it works everywhere, serverless included); then the `kin.v1` WebSocket,
  which the client prefers when advertised. One stream per engine carries (subject, cursor) doorbells for all subjects,
  so no single scalar can be the resume point: on reconnect the client re-reads each subject's cursor (`/changes`,
  relay read-since). `Last-Event-ID` is only an optimisation for the account state.

### C23. Whether history counts against quota
- **Between:** `storage.md` (quota charges the full sealed size per account), `versioning.md` (history is charged to a
  separate allowance) and `cryptpad.md` §10.2 item 13 (history included and shown to the user).
- **Resolution:** an owner choice (section 6). The evidence leans to `versioning.md`'s separate allowance shown to the
  user, as `cryptpad.md` asks.

### C24. Smaller disagreements with an easy answer
- DMARC staging, TLS-RPT destination, release hold (`dns.md` against `mail.md`): take `dns.md`. RFC 9989 defines
  `t=y` as applying the next lower policy, so `p=quarantine; t=y` is a valid middle stage; RFC 8460 allows an HTTPS
  report address.
- Default filing (`e2ee.md` §6.1 step 1 names "the address folder") against `jmap.md`, `product.md` and `storage.md`
  (Inbox plus the address mailbox, `alsoInbox` true): take the latter; third-party clients find new mail by the inbox
  role.
- `api.md` ("JMAP is the first-party client's only protocol") against `collab.md` (`POST /collab/v1/docs/{doc}/records`
  and a binary relay stream): the relay is a deliberate non-JMAP endpoint; list it in the API inventory.
- Configuration (`conventions.md`: settings only from `KIN_*` variables) against `product.md` (configuration in the
  database, variables only before the database is reachable): both, by kind. Bootstrap settings and secrets come from
  the environment; tenant and runtime settings live in the database.
- "Stalwart's crates are out" (owner) against `ecosystem.md` and `mail.md` building on Stalwart Labs' `mail-parser`,
  `mail-builder`, `mail-auth` and `smtp-proto`: the licences are Apache-2.0 OR MIT (verified today), so the reading
  "AGPL crates such as sieve-rs and Stalwart's AGPL crates" permits them. The wording is ambiguous and the cost of the
  other reading is large, so it is an owner question (section 6).

---

## 2. Corrected facts

| # | Report | Claim | Correction | Source (checked 2026-11-22) |
|---|---|---|---|---|
| F1 | `hosting.md` §7.4, H14, K2 | Kin can run on Aurora DSQL if it avoids triggers, PL/pgSQL, temporary tables, `nextval` and LISTEN; whether DSQL takes `storage.md`'s row-level security is unknown | DSQL now supports PL/pgSQL (functions, procedures, `DO`) and `CREATE SEQUENCE`/identity columns, so two of those exclusions are stale. Its documented DDL and `ALTER TABLE` syntax contain no `CREATE POLICY` or row-level security and no partitioning (the migration guide says to remove manual partitioning); no `CREATE TRIGGER`, no extensions; LISTEN/NOTIFY are not among supported utility commands; isolation is fixed at Repeatable Read; one DDL statement and at most 3,000 modified rows per transaction. `storage.md` decision 21 (FORCE RLS with `SET LOCAL`) and the partitioned change log cannot run on DSQL | AWS Aurora DSQL User Guide: `working-with-postgresql-compatibility-supported-sql-features.html`, `working-with-plpgsql.html`, `alter-table-syntax-support.html`, `create-table-syntax-support.html`, `working-with-postgresql-compatibility-migration-guide.html` |
| F2 | `versioning.md` (file storage, risks) | Keyed FastCDC with a gear table derived from the ring key; attacks on keyed CDC "recalled, not re-checked" | Verified and worse than recalled. ePrint 2025/558 (Truong, Merz, Scarlata, Günther, Paterson) gives efficient key-recovery attacks on the keyed CDC of Borg, Bupstash, Duplicacy, Restic and Tarsnap under weak known- or chosen-plaintext access, end-to-end attacks on Borg, Restic and Tarsnap, and a provably secure replacement. ePrint 2025/532 (Alexeev, Percival, Zhang) extracts chunking parameters. A key-derived gear table is in the attacked class | https://eprint.iacr.org/2025/558 ; https://eprint.iacr.org/2025/532 |
| F3 | `client.md` decision 12 and §13 | CSRF needs a custom header "because Safari sends no `Sec-Fetch-*` headers" | Safari sends `Sec-Fetch-Site`, `Sec-Fetch-Mode` and `Sec-Fetch-Dest` since 16.4; only `Sec-Fetch-User` is missing, which is why web-features shows the group as not Baseline. A Fetch Metadata check on the API and the WebSocket upgrade works in all three engines; keep the custom header as a second layer | MDN browser-compat-data `http/headers/Sec-Fetch-{Site,Mode,Dest,User}.json` |
| F4 | `cloud.md` 2.5, 3.3, A6 | Azure's outbound relay is ACS Email | Microsoft announced on 23 September 2026 the retirement of Azure Communication Services as a standalone offering, effective 30 September 2028; ACS Email is listed as retired, with onboarding limits from 23 October 2026 | learn.microsoft.com, ACS "retirement and breaking changes guide" |
| F5 | `e2ee.md` K11, `client.md` §8 | Running the PRF ceremony at Kin's origin needs WebAuthn related origins or a separate Kin-origin passkey | Not when the hub and Kin share a registrable domain: Kith's `HubConfig.rp_id` is a public field (default: the issuer's host) and `cfg.origins` is a list, so a hub at `id.<domain>` with `rp_id = <domain>` issues passkeys that Kin's `<domain>` origin can use. Related origins are needed only for app origins on other registrable domains. The default `rp_id` (the issuer host) would lock this out, and RP IDs cannot change after registration | Kith v0.3.0 `crates/kith-hub/src/lib.rs:101,148-154`; `crates/kith-core/src/webauthn.rs:81-82` |
| F6 | `ecosystem.md` §3, `client.md` §13.2 | Kith's `rusqlite` 0.40 cannot share a workspace with the client's `rusqlite` 0.41 | Only `kith-hub` depends on `rusqlite`; `kith-core` does not. A client that depends on `kith-core` or a split vault crate is unaffected; the conflict arises only if the client shares a workspace with a server that enables the embedded hub. Versions have moved: `rusqlite` 0.43.0 (2026-11-15), `sqlite-wasm-rs` 0.6.3. RUSTSEC-2026-0459 is patched in `libsqlite3-sys` 0.39 and later; Kith's lockfile has 0.38.2 (affected) | Kith v0.3.0 `crates/kith-core/Cargo.toml`, `crates/kith-hub/Cargo.toml`, `Cargo.lock`; crates.io API; rustsec.org/advisories/RUSTSEC-2026-0459 |
| F7 | `ecosystem.md` §6 | async-graphql has had "no release since 2026-01-20" | The last stable, 7.2.1, is from 2026-01-20, but 8.0.0-rc.5 was published 2026-04-21; `api.md`'s "nothing since 2026-04-21, 8.0 stuck at RC" is the accurate statement. The conclusion (pin 7.2.1, keep juniper 0.18.0 as fallback) stands | crates.io API, `async-graphql` and `juniper` |
| F8 | `ecosystem.md` §5 | musl is wasmtime's "lowest support tier" | Precisely: `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` are Tier 3, "Not Production Ready", missing CI testing and a full-time maintainer, and wasmtime's musl artifacts are dynamically linked. `x86_64-unknown-linux-gnu` is Tier 1, `aarch64-unknown-linux-gnu` Tier 2. This decides C2 | wasmtime `docs/stability-tiers.md` (main) |
| F9 | `mail.md` D18 | Submission uses "PLAIN with Kith-issued app passwords" | Kith v0.3.0 has no static or app-password credential; its sign-in factors are WebAuthn, TOTP and federated only. App passwords are Kin's own store (as `mail.md` §11.2 question 3 already suspects) | Kith v0.3.0 `crates/kith-hub/src/lib.rs:351-371`; `kith.md` risks |
| F10 | `cloud.md` 2.5 | On DigitalOcean, `direct` mode becomes possible "after the provider lifts its block" | DigitalOcean's page says 25, 465 and 587 are blocked on all Droplets by default, including traffic through a Reserved IP, recommends a third-party email service, and describes no way to lift it. Treat DigitalOcean as relay-only (2525, 2587, 2465 or an HTTPS API) or use an egress node elsewhere | docs.digitalocean.com/support/why-is-smtp-blocked/ (page last verified 7 April 2026) |
| F11 | `mail.md` §1 item 3, §8.1 | `mail-auth` 0.15.1 implements DKIM2 draft-08 | Still true for the release, but `mail-auth`'s main branch (unreleased 0.16.0) moved to draft-09 today; licence unchanged (Apache-2.0 OR MIT) | GitHub `stalwartlabs/mail-auth` commits and `Cargo.toml` on main |
| F12 | `requirements.md` R20 | The Lambda run-time extension is "unverified" | Verified: the Lambda quotas page lists a function timeout of 1,800 seconds (30 minutes); Web Functions cap a request at 900 seconds. `hosting.md`, `realtime.md` and `collab.md` were right | docs.aws.amazon.com/lambda/latest/dg/gettingstarted-limits.html |
| F13 | `kith.md`, `ecosystem.md` | Pin `cedar-policy` exactly to 4.13.0 "to match Kith" | Kith declares `cedar-policy = "4.13"` (caret) and only its own lockfile holds 4.13.0; as a git dependency Kith's lockfile is ignored and Kin's decides. The current release is 4.15.0 (2026-11-16). An exact pin is a testing-parity choice, not a build requirement | Kith v0.3.0 `Cargo.toml`; crates.io API |

**Checked and confirmed as the reports state them** (no correction needed): RFC 9989, DMARC, Proposed Standard, May
2026, obsoleting RFC 7489 and 9091; RFC 10017 is a BCP (August 2026); RFC 9846 is TLS 1.3 (July 2026); RFC 9980
(post-quantum OpenPGP, June 2026); draft revisions and states of `jmap-calendars-34` (RFC Editor queue),
`jscalendarbis-23` (in Last Call), `jmap-filenode-22`, `jmap-tasks-07`, `jmap-conditional-03`,
`jmap-object-history-04`, `mailmaint-oauth-public-08`, `httpapi-idempotency-key-header-09`, `dkim2-spec-09`,
`emailcore-rfc5321bis-44` (RFC Editor queue), `hpke-hpke-06` (RFC Editor queue), `hpke-pq-05`, `ocm-open-cloud-mesh-08`;
Let's Encrypt's 50 new certificates per registered domain per week and ARI renewals exempt from all limits; Trusted
Types in Chrome 83, Firefox 148 and Safari 26; `Integrity-Policy` in Chrome 138, Safari 26 and Firefox 145 (partial);
GraphQL over HTTP's 294 Partial Success; `calcard`, `sieve` and `jmap-tools` repositories archived while `mail-parser`,
`mail-builder`, `mail-auth` and `smtp-proto` are active and dual-licensed; crate versions cited for leptos 0.8.23
(0.9.0-rc1 out), yrs 0.28.2, jiff 1.0.2, hickory-resolver 0.26.3, instant-acme 0.8.5, sqlx 0.9.1, object_store 0.14.2,
wasmtime 51.0.0, html5ever 0.40.1, ammonia 4.2.5, serde_ipld_dagcbor 0.7.0, fastcdc 5.0.0, wasm-bindgen 0.2.130.

**Kith facts confirmed in the source** (HEAD is the `v0.3.0` tag, commit `ff34a00`, with uncommitted changes including
an untracked `cors.rs`): browser sign-up and invite-join create passkey devices with `xkey: None`
(`signup.rs:225`, `join.rs:362`); no `prf` or related-origins code anywhere; `Engine::authorize` builds the resource
entity with an empty parents list (`authz.rs:335`); the hub store is one SQLite connection behind a `Mutex`
(`store.rs:59-61`); a TOTP factor alone adds AAL 1 and counts as a sign-in factor (`lib.rs:837-842`); lockfile pins
`rusqlite` 0.40.2, `libsqlite3-sys` 0.38.2, `getrandom` 0.2.17, `rsa` 0.9.10, `crypto-bigint` 0.5.5, `cedar-policy`
4.13.0, `reqwest` 0.12.28, and pulls a second `rustls` (0.21.12) through the optional AWS SDK features.

---

## 3. Requirement coverage

| Req | Covered by | Enough to design from? | Gap |
|---|---|---|---|
| R1 Suite, app by app | `product.md` (order, tiers, roadmap), `inspiration.md`, `mail.md` | Yes | `product.md`'s milestones predate "sealed by default"; re-baseline them (C13). Staffing and dates unknown |
| R2 Custom domains, verification, setup check | `dns.md`, `mail.md` §6, `inspiration.md` (Mailcow dialog), `cloud.md` (Terraform DNS) | Yes | Owner choices only: final name for permanent labels, who runs the hosted-records zone, Domain Connect agreements, a public connect-back probe |
| R3 Latest standards, JMAP | `jmap.md`, `mail.md`, `offline.md`, `api.md` | Yes | Sealed accounts do not advertise `urn:ietf:params:jmap:mail` (`e2ee.md` D11), so conformance suites run against hosted accounts; the vendor-capability domain is not chosen |
| R4 No remote content without approval | `tracking.md` (measured corpus, guarantee G0), `client.md`, `e2ee.md` D23, `jmap.md`, `inspiration.md` | Yes | Firefox and WebKit unmeasured; third-party IMAP and JMAP clients bypass the guarantee; prefetch at delivery is an owner default |
| R5 PDFs, folders, sharing | `jmap.md` (FileNode-22, RFC 9670), `product.md` §7, `inspiration.md`, `e2ee.md` §9.1, `kith.md`, `versioning.md`, `storage.md`, `cryptpad.md` §10.4, `collab.md` (PDF.js) | Yes | Kith has no per-object grants, so shares are Kin rows evaluated by Kith's engine; revocation time bound undefined; WebDAV for sealed drives only through the bridge |
| R6 Calendar, to-do, contacts, notes | `jmap.md`, `product.md`, `e2ee.md` §9.2-9.4, `offline.md`, `collab.md` | Yes | Calendar times sealed by default limits server-side scheduling; CalDAV and CardDAV for sealed accounts only via the bridge; the Tasks standard was rewritten this week (vendor URL) |
| R7 Rust, web client in Rust/WASM | `client.md` (measured), `conventions.md`, `ecosystem.md`, `offline.md`, `collab.md` | Yes | JavaScript beyond the approved editor islands: the generated service worker, the frame bootstrap and the Trusted Types policy script need the owner's agreement; the yrs-to-ProseMirror binding is 6 to 10 engineer-weeks of new code |
| R8 Postgres and/or S3, binary mail document, folder = address | `storage.md`, `mail.md` D22, `conventions.md`, `e2ee.md`, `versioning.md` | Yes | `e2ee.md` must accept doc/sum in Postgres, the recovery footer and the derived object id (C4); sizes come from one synthetic message |
| R9 Kith for permissions and delegation | `kith.md` (experiments), `api.md` (`kith-graphql`), `e2ee.md` §4 and §16, `dns.md` | Yes, as analysis | Depends on Kith changes nobody has committed to (section 6, question 2) and on the owner accepting share rows in Kin's Postgres |
| R10 Fast, skinnable, extendable, good API | `client.md` (budgets, DTCG themes, WIT plugins), `api.md`, `product.md` §9-10, `inspiration.md`, `offline.md` (`kin-app.json`) | **No** | "Fast" on a sealed mailbox is unproven: cold start, client search at 100,000 messages and sanitizer throughput in WASM are arithmetic only (follow-up 1). Server plugins are deferred (`api.md`) |
| R11 Docker image to start and play | `conventions.md`, `ecosystem.md`, `product.md` §3, `mail.md` §9, `kith.md`, `cloud.md` | Yes, after C1, C2, C3 | Demo sign-in and seeded sample data under sealing were designed by no report (C13, C21); Kith publishes no image |
| R12 Cheap, secure Terraform on DigitalOcean, AWS, Azure | `cloud.md`, `hosting.md`, `dns.md` (port blocks), `realtime.md` | Yes | Nothing applied on a real account; Azure relay must change (F4); one cost model (C18); the default relay provider is an owner choice |
| R13 Realtime collaboration | `collab.md`, `cryptpad.md`, `e2ee.md` §9.5, `versioning.md`, `realtime.md` | Yes | The ProseMirror binding is unshipped code (largest new risk); CodeMirror island needs the owner's yes |
| R14 E2EE, sealed by default, org hooks | `e2ee.md`, `cryptpad.md`, `inspiration.md` (Nextcloud recovery key), `storage.md`, `client.md`, `kith.md` | Yes | Kith vault changes on M1's critical path; independent crypto review; browser key durability and PRF availability (follow-up 2); lawful-intercept obligations are a legal question |
| R15 App manifests | `offline.md` (per-app Web App Manifests plus `kin-app.json`), `client.md`, `api.md` | Yes | Whether same-origin Home Screen apps on iOS share storage is unverified; the worst case multiplies replicas and Kith devices (follow-up 2) |
| R16 Offline sync and conflict resolution | `offline.md`, `collab.md`, `versioning.md` (merge registry), `e2ee.md` D24, `client.md` | Yes | The idempotency extension is Kin-only and conditional-03 is a draft; "delete wins, content survives" needs the owner's confirmation |
| R17 Version history, git-like | `versioning.md`, `collab.md`, `cryptpad.md` §10.3, `storage.md` | Yes | The keyed-CDC construction must not ship (C8, F2); quota treatment of history is open (C23) |
| R18 Fan-out over a bus, AMQP/AWS adapters | `realtime.md` (measured), `cloud.md`, `storage.md`, `collab.md` | Yes | Whether the AMQP or SNS+SQS adapter must ship in the first cluster release |
| R19 GraphQL | `api.md` (implemented the Kith mapping in Rust), `realtime.md`, `dns.md` | Yes | async-graphql maintenance (8.0 at RC since April); server GraphQL is limited to metadata on sealed accounts |
| R20 SSE, serverless advantage | `realtime.md`, `hosting.md`, `collab.md`, `jmap.md` | Yes | SSE held by a function costs about $4.32 per connection-month, so serverless push goes through AppSync Events; SSE through DigitalOcean App Platform and CloudFront unverified |
| R21 Hosting modes | `hosting.md`, `cloud.md`, `realtime.md`, `storage.md`, `e2ee.md` D26 | Yes, after C15 | Cluster and serverless need a Postgres-backed Kith hub; the serverless database is Postgres-family, not DSQL |

---

## 4. Follow-up research

Two tasks. Each could change a default the design would otherwise fix by guesswork. Everything else is either known
well enough to decide, or an owner question.

### 4.1 `sealed-cold-start`: sealed-mailbox cold start, search and sanitizer cost in the browser

> You are measuring, not designing. Kin is an open-source mail and office suite: Rust server, Rust/WASM web client.
> Accounts are end-to-end sealed by default, so the server cannot search mail: the browser downloads sealed message
> summaries and parsed documents, decrypts them in a WASM worker, and indexes them in SQLite FTS5 stored on the Origin
> Private File System. The design team needs real numbers before choosing defaults.
>
> Read first, in `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/`:
> `requirements.md`; `e2ee.md` §5.3-5.5 (sealed object format) and §6.6 (search design and its arithmetic estimates);
> `storage.md` §4 (DAG-CBOR document and summary, zstd level 3, 1 KiB padded summaries); `client.md` §1.5-1.6 (the
> measured SQLite-on-OPFS stack and its version constraints) and the existing crate in `scratch-client/bench-worker`;
> `tracking.md`'s sanitizer sections (the `kin-sanitizer` design on html5ever and cssparser).
>
> Build, in a new folder `scratch-coldstart/` beside those files, a benchmark that runs in a dedicated module worker:
> synthetic messages generated locally (do not download corpora) with a realistic size spread (summaries padded to
> 1 KiB; bodies of 1 to 50 KB of text, median about 4 KB; some HTML newsletters of about 100 KB), sealed with
> XChaCha20-Poly1305 (or ChaCha20-Poly1305) and zstd as the reports describe, served from a local HTTP server with
> bandwidth throttled to 50 and 10 Mbit/s. Measure in headless Chromium and Firefox (WebKit too if Playwright can drive
> it; say so if not):
> 1. Time to "sender and subject search works" (summaries only) and to "body search works" for 10,000, 100,000 and
>    250,000 messages, split into download, decrypt, decompress, DAG-CBOR decode, tokenise and FTS5 insert; peak memory
>    of the worker; OPFS size; with and without FTS5 positions.
> 2. Query latency for date-ordered, capped searches (sender, subject words, body words, a phrase) at those sizes.
> 3. Sanitizer throughput: milliseconds and peak memory per 100 KB newsletter for html5ever plus cssparser producing a
>    typed tree in WASM (use ammonia 4.2.5 as a stand-in if building the tree is too large, and say so).
> 4. From the numbers, state which of these the evidence supports: (a) sealed From and Subject by default, or readable
>    by default; (b) synced sealed index segments in the first release rather than later; (c) a header-only index on
>    phones; (d) a realistic target for the "search on a 100,000-message mailbox" release criterion.
>
> Rules: work only inside the new folder; do not modify anything under `/Users/carter/Code`; only fetch from crates.io
> and the npm registry, with a generic User-Agent, and never put the owner's name, email address, local paths or the
> project's name in an outbound request. Mark every number as measured or estimated. Write the report to
> `scratch-coldstart/REPORT.md` and return its path with a short summary.

### 4.2 `browser-platform-keys`: installed-app storage and WebAuthn PRF behaviour

> You are checking browser platform behaviour that decides how a sealed web client keeps its keys. Kin's web client
> holds per-browser device keys (non-extractable WebCrypto keys in IndexedDB), runs one engine per browser in a leader
> tab elected with Web Locks, stores mail in SQLite on OPFS (`opfs-sahpool`, one connection), and proposes one
> installable Web App Manifest per app on one origin (`/mail/`, `/calendar/` and so on). Re-entry after storage loss is
> planned through the WebAuthn PRF extension: an X25519 key derived from the PRF output. The identity hub (Kith) issues
> passkeys whose RP ID is configurable; the plan is hub at `id.<domain>`, app at `<domain>`, RP ID `<domain>`.
>
> Read first, in `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/`:
> `requirements.md`; `offline.md` decision D1, its Safari risks and open questions; `e2ee.md` §10.3-10.5 and K11;
> `client.md` §3 (leader tab, Web Locks, OPFS) and its open research items; `critique.md` C11 and F5.
>
> Answer, with primary sources (WebKit and Chromium release notes and bug trackers, Apple, Google, Microsoft and Yubico
> developer documentation, passkeys.dev) and, where possible, live tests on local pages served from `localhost` or a
> `*.test` name with a locally created certificate, using the iOS Simulator available in this environment and headless
> Chromium:
> 1. On current iOS Safari, do two Home Screen web apps installed from the same origin with different manifest `id`s
>    and scopes share localStorage, IndexedDB, OPFS, cookies and Web Locks with each other and with Safari tabs?
> 2. Are installed web apps exempt from Safari's seven-day deletion of script-writable storage, and what does
>    `navigator.storage.persist()` return in a Safari tab and in an installed app?
> 3. What happens to a held Web Lock and an open OPFS sync access handle when the leader tab or installed app is
>    backgrounded, frozen or discarded (iOS Safari; Chrome tab discarding)? Does a follower take over cleanly?
> 4. Which authenticators support the PRF extension today: iCloud Keychain in Safari and Chrome on iOS and macOS, Google
>    Password Manager on Android and desktop Chrome, Windows Hello, Android WebView, 1Password, Bitwarden, security keys
>    with `hmac-secret`?
> 5. Confirm that a passkey created at `id.example.test` with RP ID `example.test` can be used, with PRF, from
>    `app.example.test`; and that a sandboxed opaque-origin iframe, or a document served with `Content-Security-Policy:
>    sandbox`, cannot call `navigator.credentials.get`.
> State what each answer means for: one icon per app against one installed suite app; whether PRF re-entry can be the
> default unlock; the origin and RP ID layout; whether user content needs its own registrable domain.
>
> Rules: no real accounts, no sign-ins to real services, no changes to system or security settings of this Mac (adding a
> test root certificate to the Simulator with `simctl` is fine); do not modify anything under `/Users/carter/Code`;
> never put the owner's name, email address, local paths or the project's name in an outbound request. Write to a new
> folder `scratch-platform/` beside those files, report in `scratch-platform/REPORT.md`, and return its path with a
> short summary marking each answer as tested, documented or unverified.

---

## 5. Cross-cutting decisions for the design phase

| # | Decision | Options the reports support | Where the evidence leans | Reports |
|---|---|---|---|---|
| X1 | Build order with sealing | (a) E0 (format spec, Python reference, vectors, Kith vault changes) before any account data, sealed from M1; (b) plaintext v1, migrate later; (c) as (a) with a Kin-owned vault crate if Kith lags | (a), with (c) as the contingency; demo and seed accounts in hosted mode | `e2ee`, `kith`, `product`, `storage`, `client`, `collab` |
| X2 | Kith changes and who carries them | Upstream into Kith (tag with CORS and the TOTP fix; vault split for wasm32 with RFC 9180 HPKE, signed shares, browser xkeys and PRF; `Resource.parents`; batch authorize; dynamic client registration; Postgres-backed hub; image; `rusqlite` 0.41+, `reqwest` 0.13) or Kin-local shims and forks | Upstream the vault work before E0 freezes; shim `Resource.parents` (closure table) and batch evaluation locally; ask for the tagged release now | `kith`, `e2ee`, `client`, `cloud`, `hosting`, `ecosystem`, `api` |
| X3 | Origins and passkey RP ID | Provider origin only; one origin per tenant; tenant custom domains; user content on a subdomain or on a separate registrable domain | One registrable domain per deployment, hub at `id.<domain>`, `rp_id = <domain>` fixed before the first passkey; per-tenant subdomains for a hosted service; custom-domain webmail later; user content on a separate registrable domain | `e2ee`, `client`, `offline`, `cloud`, `tracking`, `kith` |
| X4 | Kith hub per mode | Embedded library; separate container; Postgres-backed hub | Embedded feature everywhere, served on `id.<domain>` in the box; separate container once Kith ships one; cluster waits for the database store | `kith`, `conventions`, `cloud`, `hosting`, `ecosystem`, `product` |
| X5 | Image, libc, tags, ports | glibc distroless/cc against static musl; Postgres in the play image only; tags with or without `latest`; standard or high ports | glibc; `aio` play image and `slim` production image; no `latest`; high ports in the image, standard ports on the Terraform host network | `conventions`, `ecosystem`, `product`, `mail`, `cloud` |
| X6 | Storage layout | Doc and summary in Postgres or the bucket; per-recipient raw before 250 or per-transaction; UUIDv7 or counter ids; blob id over plaintext or ciphertext | `storage.md` on all four, with C7's blob-id rule and a size cut-over for large documents | `storage`, `e2ee`, `mail`, `ecosystem`, `conventions`, `versioning` |
| X7 | File chunking and dedup | Profile 0 (one unit per version); keyed FastCDC with packs; a provably secure keyed CDC | Profile 0 in v1, manifest-shaped identity from day one; secure keyed CDC only after the crypto review | `versioning`, `storage`, `e2ee` |
| X8 | Signed record encodings | DAG-CBOR everywhere; RFC 8785 JSON everywhere; split by role | Split: DAG-CBOR for client-verified crypto records, RFC 8785 JSON for operator audit chains; one sharing log | `e2ee`, `versioning`, `storage`, `dns`, `conventions` |
| X9 | Serverless database and v1 hosting scope | DSQL subset from the first migration; Aurora Serverless v2; box and cluster only in v1 | Postgres only (17/18, CI on 19); box then cluster in v1; serverless on Aurora or Postgres only if a hosted AWS service is confirmed | `hosting`, `storage`, `cloud`, `realtime` |
| X10 | Mail rendering and R4 defaults | Typed render tree with `style-src 'none'`; DOMParser with `'unsafe-inline'`; prefetch at delivery on or off; rewrite for third-party clients | `tracking.md`'s pipeline; prefetch and third-party rewriting are owner defaults | `tracking`, `client`, `ecosystem`, `product`, `inspiration` |
| X11 | Search on sealed accounts | Client FTS5 only; readable From and Subject by default; synced sealed index segments in v1; hosted mode with a plaintext `tsvector` or sealed Tantivy segments | Client FTS5 in v1; header readability and segment sync decided after follow-up 1; hosted mode may keep a labelled plaintext index | `e2ee`, `storage`, `client`, `api`, `product` |
| X12 | Third-party clients on sealed accounts | Local bridge (JMAP, IMAP, SMTP, DAV on loopback); server IMAP and DAV only for hosted accounts; "PGP at rest" mode | Bridge plus hosted-mode server protocols; Kin-held app passwords, submission-only on sealed accounts | `e2ee`, `jmap`, `mail`, `product`, `kith` |
| X13 | Realtime transports and bus | SSE first or WebSocket first; Postgres doorbells or a broker by default; AppSync Events on serverless | SSE plus POST first, then `kin.v1` WebSocket preferred by the client; Postgres doorbells; adapters Valkey, NATS, AMQP, SNS+SQS; per-subject cursors on resume | `realtime`, `collab`, `hosting`, `cloud`, `api`, `client` |
| X14 | API surface and action names | JMAP master with generated GraphQL (async-graphql 7.2.1, juniper fallback); Kith's default `Query.<field>` or protocol-neutral `<Type>.<verb>` actions; MCP read-only by default | `api.md` on all three; list the collab relay as a non-JMAP endpoint | `api`, `jmap`, `dns`, `kith`, `collab`, `inspiration` |
| X15 | Collaborative editor binding | Rust port of y-prosemirror (`kin-doc-pm`); JavaScript over `ywasm`; yjs inside the island | `collab.md` D19 with an early convergence gate against y-prosemirror plus yjs as oracle; Loro and yjs-in-island as named fallbacks | `collab`, `versioning`, `offline` |
| X16 | Outbound mail defaults per platform | `sandbox` in the image; `relay` in Terraform; `direct` after `kin doctor mail`; relay provider named or neutral list; egress node | As stated, with DigitalOcean relay-only on 2525, 2587, 2465 or HTTPS, and no ACS on Azure | `mail`, `dns`, `cloud`, `hosting` |

---

## 6. Questions only the owner can answer

Most consequential first.

1. **Will there be a hosted multi-tenant Kin service, and on which cloud, or is the first year a self-hosted product?**
   It decides whether serverless modes, Domain Connect agreements, the hosted-records DNS zone, abuse handling,
   Spamhaus terms, per-tenant origins and marketplace work exist at all.
2. **Will Kith take the changes on Kin's critical path, and when?** The vault split for wasm32 with RFC 9180 HPKE,
   signed shares and exchange keys (with PRF) for browser passkeys; a tagged release with CORS and the TOTP-only fix;
   `Resource.parents`; dynamic client registration; a Postgres-backed hub; a container image. If not soon, may Kin carry
   its own vault crate? And is it acceptable that per-object share rows live in Kin's Postgres and are evaluated by
   Kith's Cedar engine, with Kith storing no grants?
3. **Does "Stalwart's crates are out" include Stalwart Labs' permissively licensed libraries** (`mail-parser`,
   `mail-builder`, `mail-auth`, `smtp-proto`, and `calcard` frozen at 0.3.14), or only AGPL code? If it includes them,
   Kin writes its own MIME parser, SPF/DKIM/DMARC/ARC and SMTP codec.
4. **How sealed is "sealed by default"?** Should From and Subject stay sealed (no server-side sender search, no
   notification text without an unlocked device), the default custody for organisation accounts be `org`, and is "no
   recovery kit and no organisation recovery means the data is gone" an acceptable stated rule?
5. **What is the final product name and the project-owned domain?** They become permanent DNS labels in customer zones
   (`_kin-challenge`, the `kin-` DKIM selectors), JMAP vendor-capability URLs, the image name and, through the RP ID, the
   identity of every passkey.
6. **May the web client be served only from the deployment's registrable domain**, with customers' own domains used for
   mail but not for webmail at first, so that one passkey covers sign-in and unlock?
7. **For sealed accounts, is a local bridge the acceptable way to use Apple Mail, Thunderbird, DAV clients and
   standard JMAP clients**, with server IMAP and DAV only in hosted mode?
8. **Beyond the approved editor islands, are three small JavaScript pieces acceptable:** a generated service worker,
   the hash-pinned mail-frame bootstrap and the Trusted Types policy script?
9. **Remote content defaults:** fetch approved images at delivery for "always" senders, or only when opened? And should
   hosted accounts offer rewriting of remote content in the IMAP copy, which breaks DKIM and S/MIME on that copy?
10. **Must the AMQP or SNS+SQS fan-out adapter ship in the first cluster release**, or is Postgres, then Valkey, enough?

Lower priority, but still the owner's: one installed icon per app or one suite app; whether version history counts
against quota and the retention defaults; whether a default outbound relay provider is named in the setup wizard;
whether CodeMirror may be a third editor island; whether a hosted service may use SES as a plaintext inbound processor.

---

## 7. What I read and checked

**Read:** `requirements.md` in full; the structured results for `kith`, `conventions`, `jmap` and `inspiration`
(parsed from the two workflow journals into `scratch-critique/journal-summaries.txt`); the thirteen summaries in the
task; `mail.md` §1, §9-11; `product.md` §0, §3.2, §12-13; `cryptpad.md` §0.2, §10; `e2ee.md` §1, §4.1-4.2, §6.1-6.8;
`storage.md` §7.1; `ecosystem.md` §4.19-4.20; `hosting.md` §7.4 and its cost lines; `cloud.md`'s cost table and
`backplane` variable; `client.md` decision 12, §1.5-1.6 and the frame CSP lines; `collab.md` D19, the binding rationale
and the relay endpoint table; `tracking.md`'s `authenticatedFrom` text; `offline.md` D1; the canonical-JSON lines of
`conventions.md`, `storage.md`, `versioning.md` and `dns.md`; RFC 9989 §4.7 (`t` tag) from `research/rfc/`.

**Checked online** (generic User-Agent, nothing identifying in any request): crates.io API for 37 crates; GitHub API for
eight `stalwartlabs` repositories and the `mail-auth` commit log, and the main-branch `Cargo.toml` of four of them;
rfc-editor.org JSON for RFC 9846, 9980, 9989 and 10017; datatracker `doc.json` for sixteen drafts; MDN
browser-compat-data for `Sec-Fetch-*`, `TrustedTypePolicy` and `Integrity-Policy`; the GraphQL-over-HTTP specification;
AWS Lambda quotas; five Aurora DSQL user-guide pages; Microsoft Learn's ACS overview and retirement guide; DigitalOcean's
SMTP page; Let's Encrypt's rate-limit page; wasmtime's stability tiers; RustSec RUSTSEC-2026-0459; IACR ePrint 2025/532
and 2025/558.

**Checked locally, read-only:** the Kith repository at `/Users/carter/Code/kith` with `git --no-optional-locks`
(`log`, `describe`, `status --short`, `show v0.3.0:<path>`, `grep v0.3.0`): `Cargo.toml`, `Cargo.lock`, the two crate
manifests, `kith-hub/src/{lib,signup,join,store}.rs`, `kith-core/src/{authz,webauthn}.rs`.

**Not checked, on purpose:** whether the Kith repository is public and whether the names `kin` and `kin-*` are free on
crates.io and GHCR, because those requests would carry the owner's or the project's name.
