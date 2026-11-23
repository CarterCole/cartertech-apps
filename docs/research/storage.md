# Storage design: Postgres, object storage and the message format

Research report for the project with the working name "Kin". Written 2026-11-22. Sections 0 to 3 were
drafted by an earlier agent on this brief and revised here; sections 4 to 13 are new.

Evidence labels used throughout:

- **[V]** verified in this session by reading the primary source (RFC text, source file, official documentation page, registry API). "[V via X]" means the primary source was read from a copy another research agent downloaded today (path given).
- **[S]** seen only in a search-result snippet in this session. Treat as probable, not confirmed.
- **[R]** recalled from training data and not re-checked. Re-verify before relying on it.
- **[M]** measured in this session by a script in the scratch area (`scratch-storage/exp/`, `scratch-storage/tools/`).
- **[E]** an estimate derived from stated assumptions.
- **[A]** a design proposal of this report.

Local paths are given as `file:line`. All local repositories were read only. `pvlt` is the owner's vault at
`/Users/carter/Code/ai/opensourcepiiserver`; `drive-mind` is `/Users/carter/Code/ai/drive-mind`; `kith` is
`/Users/carter/Code/kith`. `e2ee.md` was published while this report was being written; its sections 1, 5, 6.1,
7.2 to 7.6, 9.1 and 12 were read, and its section numbers are those of the drafts in `scratch-e2ee/` that
the work started from. "e2ee D*n*" is decision *n* of `e2ee.md` §1; "`jmap.md` D*n*" and similar name the
decision tables of those reports.

---

## 0. Decisions at a glance

The owner confirmed on 2026-11-22 that new accounts are **sealed by default**: the server stores only
ciphertext, and an organisation can switch on a visible compliance key or a hosted mode
(`requirements.md`, "Decisions the owner confirmed") **[V]**. Every decision below holds in sealed mode first.

| # | Decision | Recommendation | Strongest alternative, and why it loses |
|---|---|---|---|
| 1 | System of record | **Postgres** holds every mutable, counted, filtered, sorted or transactional fact. An **object store** (directory, S3-compatible bucket or Azure Blob) holds immutable sealed bytes only. Nothing mutable lives in the bucket in version 1 (§3). | A key-value abstraction over many databases (Stalwart). It forbids SQL features, so indexes, counters and search are rebuilt by hand. Stalwart replaced its data layout twice in 17 months (0.12.0 in May 2025, 1.0.0 in October 2026) [V]. |
| 2 | What is archival | The **raw RFC 5322 message**, byte for byte (sealed), plus the mutable state rows. The parsed document and the summary are derived and can be rebuilt by any key holder. The delivery facts travel inside the raw message as trace fields (`Return-Path`, `Delivered-To`, `Received`, `Authentication-Results`) and in the sealed document (§4.1). | A parsed document as the primary form (the owner's first idea). It loses DKIM, S/MIME and PGP verifiability and ties ten years of mail to one parser. |
| 3 | "JSON but binary" | **Deterministic DAG-CBOR**: CBOR (RFC 8949) in the DAG-CBOR strict subset, no floats, integers within ±(2^53 − 1), JMAP property names as keys, schema in **CDDL** (RFC 8610), zstd level 3 before sealing. Measured on a message with a 4,005-byte header section: 5,485 B, 2,807 B after zstd; encode 4.8 µs, decode 2.1 µs [M] (§4). | Protocol Buffers: 5% smaller after zstd and faster, but no canonical bytes to hash or sign, not self-describing, and a poor fit for JMAP's open-ended maps. rkyv (Stalwart): its 72 ns zero-copy access is lost behind decryption and decompression (zstd alone takes 4.6 µs) and its layout is Rust-only [M]. |
| 4 | Where the sealed parts of a message live | `raw` in the object store. The **summary** (1 KiB size class) and the **document** (Padmé-padded, about 2 to 3 KB) in Postgres `bytea` columns of `email_content` (§8.3). | All three in the bucket (e2ee.md §6.1 step 9). That triples the PUTs per message (about $0.03 per mailbox-month on S3 at 100 messages a day, against about $0.01 of Postgres storage) and puts an object GET into every mailbox listing. |
| 5 | Blob hash | **SHA-256**. On this machine it hashes as fast as single-threaded BLAKE3 (2.49 against 2.20 GiB/s [M via scratch-versioning]); it is in WebCrypto, S3 checksums, the HTTP digest registry that RFC 9404 requires, and every CID the owner already produces. | BLAKE3 (Stalwart, iroh). Natively a Merkle tree and faster multithreaded, but absent from all four of those. |
| 6 | Blob identifier | A **CIDv1 string** under the owner's `dm-unixfs-1` profile, computed over the **stored, sealed bytes**: a raw leaf for objects of 1 MiB or less (the digest is then the plain SHA-256 of the object), a balanced dag-pb tree of 1 MiB leaves above. The JMAP `blobId` is that string. The plaintext CID exists only inside sealed metadata (§5). | A hash of the plaintext. Under sealing the server cannot check it, and a database reader could confirm guesses of a file ("does anyone here hold this PDF"). |
| 7 | Ids of parts inside a message | A **slice id**: `s` + base32 of the base CID and one to four (offset, length, transfer-encoding) steps over the plaintext. No rows. A server that cannot decrypt maps the first step to whole ciphertext chunks (§5.5). | A content hash of each decoded part: an index row per part per message, and a sealed server cannot compute it. |
| 8 | Deduplication scope | **Identical sealed bytes only**, keyed per tenant. Plaintext equality is exploited only inside one keyring (keyed-deterministic content keys for files, e2ee D16). Never across tenants (§5.6). | Global or per-tenant plaintext deduplication (Stalwart, Cyrus single-instance store). A cross-customer side channel, incompatible with per-ring keys, and impossible when the server cannot read. |
| 9 | Object key | `v1/<hex tenant>/<2 hex>/<hex object id>` with a **random 128-bit object id**, `application/octet-stream`, no user metadata (pvlt `FORMAT.md` §7, e2ee.md §5.11). | `tenant/account/address/...` (the owner's idea, and what Amazon SES does). Membership is mutable and many-to-many, S3 has no rename, and the key would publish addresses to anyone who can list the bucket. |
| 10 | Consistency between the stores | **Intent row first, object second, reference commit third.** Deletes run the other way after a grace period at least as long as the point-in-time-recovery window. Reference counts in Postgres; mark and sweep only as an audit (§3.3). | Object first, then the row, with a sweeper that lists the bucket (pvlt, recommended in `conventions.md` §2.5). It needs a full LIST of the bucket for every sweep, the slowest and least uniform S3 operation. |
| 11 | One inbound message, several local recipients | Version 1: **one sealed raw object per recipient account**, each with its own content key and its own `Delivered-To` field. Version 2 option: one object per SMTP transaction with one key envelope per recipient (§10.5). | A shared object now: no per-recipient `Delivered-To`, and the recovery footer of decision 18 would list every recipient to every recipient (a Bcc leak). |
| 12 | "The folder is the address" | Each configured receiving address gets a **server-managed address mailbox** under one "Addresses" parent; mail is also filed in Inbox. The envelope recipient is kept for ever. Plus-address details never create mailboxes; a catch-all is one mailbox (§6). | Delivering only into `Inbox/<address>` children: standard clients notify, badge and sync on the Inbox role, so Inbox would look empty. |
| 13 | Ids | Email id = **`receivedAt` in microseconds** (signed 64-bit), unique per account by a +1 µs bump on collision, so id order is `receivedAt` order. Thread id = id of the thread's first email. Mailbox ids from a per-account counter. No sequences on hot paths. UUIDv7 only for tenants, accounts and objects (§7.1). | UUIDv7 everywhere: 8 more bytes in every index entry and no ordering by `receivedAt`. A time-descending id encoding (`jmap.md` D15): unnecessary in Postgres, which scans an index backwards as cheaply as forwards. |
| 14 | Change tracking | One **modification sequence per account**, taken under the account row lock so that modseq order is commit order; per-type state strings encode (epoch, modseq, time of last change); an **append-only change log** partitioned by month and kept 90 days (§7.2). | A `modseq` column indexed on every row (Cyrus). In Postgres every flag change then becomes a non-HOT update touching every index. |
| 15 | Search | Sealed accounts (the default): **client-side** SQLite FTS5 (e2ee D13, `client.md` §3.7); the server refuses text filters. Hosted accounts: Postgres `tsvector` built from tokens made in the application, in a separate `email_fts` table; version 2: one Tantivy index per account whose segments are sealed objects (§7.9). | An external search engine from day one. It breaks the one-command Docker start and cannot read sealed mail anyway. |
| 16 | Push fan-out | **Hints only** (account, modseq), published after commit by a per-process notifier that coalesces them; never `NOTIFY` inside a write transaction, because `NOTIFY` takes a database-wide lock at commit (verified in Postgres master); NOTIFY, AMQP, SNS/SQS and NATS are adapters; clients recover by state comparison (§7.10). | Logical replication: durable and ordered, but a stalled consumer retains WAL without bound and it needs a session connection that serverless hosts do not keep. |
| 17 | Encryption at rest | **Every content object is sealed** in `e2ee.md`'s `KINS` format, which generalises the owner's `pvlt-format` (per-object key, key commitment, STREAM chunks, padding). "Hosted" means the server's host agent is a reader of the keyring, not a second storage path. No plaintext mode (§8). | A plaintext mode for small installs plus bucket-side encryption. Two code paths, no crypto-shredding, and a migration to turn sealing on later. |
| 18 | Recovery of sealed mail | Objects the server seals (inbound mail) end with a **recovery footer**: the owner's 95-byte key envelope and the email's ids, sealed under a deployment recovery key. Acknowledged mail then survives a database restore to an earlier point (§8.5). | Postgres backups only. After a restore to time T, or a failover to an asynchronous replica, mail acknowledged after T exists in the bucket but its only key envelope is gone. |
| 19 | SQL that survives poolers and serverless hosts | One explicit transaction per unit of work; tenant set with `SET LOCAL` inside `BEGIN`; no `LISTEN`, advisory locks, SQL `PREPARE`, temporary tables or `nextval` in request handlers; statements under 16 KB (§7.6). | Session state. RDS Proxy pins the connection for `set_config(…, true)`, `LISTEN`, `nextval` and advisory locks; PgBouncer transaction pooling never supports `SET` or `LISTEN` [V via scratch-hosting, scratch-realtime]. |
| 20 | Version history (R17) | Copy-on-write versions with the JMAP Object History draft's semantics; file and document versions form a DAG with parent links over content-addressed sealed objects; a retained version holds a reference count on its blobs; retention per type (§7.8). | Git itself as the store: it needs plaintext trees and a working directory, and cannot express per-object keys or a server that cannot read. |
| 21 | Tenant isolation | Row-level security on `tenant_no` in every table, set per transaction; per-account keyrings; a prefix per tenant; optional bucket, KMS key and database per tenant for large customers (§8.6). | A schema per tenant: thousands of schemas break migrations, connection pooling and the catalogue cache. |
| 22 | Smallest deployment | **Postgres plus a directory.** One all-in-one image (Postgres 18 inside), one slim image, one compose file whose `s3` profile adds Garage, SeaweedFS or RustFS (§3.7). | A second embedded database for the demo. Doubles the storage code that has to be correct. |

---

## 1. Requirements and assumptions

Requirements taken from the brief and from `requirements.md`: JMAP (RFC 8620, RFC 8621) is the primary
protocol; Rust; storage is Postgres and, or, an S3-compatible bucket; multi-tenant and self-hostable; Kith
decides authorisation; a Docker image people can start and play with; cloud deployment on DigitalOcean, AWS and
Azure with Terraform. How the later requirements touch storage:

| Req. | Owner's words (abridged) | What it asks of storage | Where |
|---|---|---|---|
| R14 | "E2e encryption so server doesnt have anything decoded" (sealed by default, confirmed) | One sealed format for every object; readable metadata kept to the JMAP minimum; parsing, search and previews move to clients for sealed accounts | §4.1, §8 |
| R15 | App manifests | Installed apps per tenant; manifests and static bundles as content-addressed, unsealed, integrity-checked blobs | §7.11 |
| R16 | Offline, sync, resolve differences once back online | Delta sync per type for months offline (90-day change window), client-chosen ids where JMAP allows, idempotent uploads by content address, version DAGs that accept forks | §5, §7.2, §7.8 |
| R17 | "verision history tracking perhaps through something like git" | Immutable, content-addressed versions with parent links; retention and pinning; blobs live while a version is retained | §7.8 |
| R18 | Queues to fan messages out to WebSockets | A durable change log as the source of truth and lossy hints on any bus | §7.10 |
| R19 | GraphQL | Nothing beyond one type registry shared with JMAP; sealed fields are returned as bytes | §7.11 |
| R20 | SSE and serverless | SQL rules that work through transaction poolers; no long-lived database session in request handlers; object store reachable without a local disk | §7.6, §10.7 |
| R21 | Hosting modes | The same schema and object layout on a single box, a cluster and serverless hosts; only the blob backend and the hint transport change | §10.7 |

Assumptions made where the task is silent. Each can be changed without invalidating the design.

| Assumption | Value used | Effect if wrong |
|---|---|---|
| Mean raw message size | 75 KiB (median far lower) | Scales object-store cost linearly. No published primary source was checked for this number. [E] |
| Header section of a typical message | 4 KiB | Drives the size of the parsed document. The synthetic sample in §4.3 has 4,005 bytes, 1,847 without its ARC and DKIM fields. [M] |
| Default mode | Sealed. Hosted and organisation-reader modes are per-account reader lists over the same bytes | Owner-confirmed. If hosted became the default nothing in the storage format changes; only which indexes are filled |
| IMAP | Not in version 1, but nothing in the schema prevents it (`imap_uid`, per-message modseq can be added). For sealed accounts only through the client bridge (e2ee D12) | If IMAP is early for hosted accounts, keep full headers in the document (§4.7) |
| Licence | Apache-2.0, like the sibling projects (`kith:Cargo.toml:8`, `pvlt:Cargo.toml:9`), owner-confirmed | Stalwart's server crates are AGPL-3.0-only or SEL [V], so only ideas can be reused, not code. Its library crates `mail-parser` 1.0.1, `mail-builder` 2.0.1, `calcard` 0.3.14 and `jmap-client` 0.4.3 are Apache-2.0 OR MIT [V crates.io] |
| Postgres version | Compatible with 17, images ship 18, CI tests 17, 18 and 19 | PostgreSQL 19.0 was released 2026-11-19 and 18.7 is the current 18 minor [V postgresql.org/support/versioning]. The vault settled on 17 (`pvlt:docs/DECISIONS.md:50`); `conventions.md` and `cloud.md` drafts use `postgres:18` in images. Nothing here needs an 18-only feature, so 17 stays the compatibility floor for managed services |
| Kith readiness | Sealed mode needs browser device keys that Kith v0.3.0 does not yet provide for passkey users (e2ee.md §4.2, gap 15) | Storage is identical in both modes, so whichever mode ships first uses the same tables and objects |

---

## 2. Prior art

### 2.1 Stalwart (v1.1.1, 2026-11-16)

Sources: source tree at `github.com/stalwartlabs/stalwart` branch `main`, `CHANGELOG.md`, and `stalw.art/docs/storage/overview` and `/storage/blob`. All [V] unless marked.

| Aspect | What Stalwart does | Source |
|---|---|---|
| Stores | Four: **data store** ("every structured record"), **blob store** ("large binary objects"), **search store** (full-text index), **in-memory store** (rate limits, locks, tokens). The blob and search stores default to living inside the data store. | docs `/storage/overview` |
| Data store backends | RocksDB, FoundationDB, PostgreSQL, MySQL/MariaDB, SQLite | `crates/store/src/backend/` |
| Postgres backend | A key-value store. Every subspace is a table `k BYTEA PRIMARY KEY, v BYTEA NOT NULL` with `fillfactor = 85`, or `k BYTEA PRIMARY KEY, v BIGINT` for counters. Blobs on Postgres are a table `t (k, v)`. Only the search tables are typed, with GIN indexes. | `crates/store/src/backend/postgres/main.rs`, `.../postgres/blob.rs` |
| Blob identity | **BLAKE3**, 32 bytes: `BlobHash(blake3::hash(value.as_ref()).into())`. "Identical contents are therefore stored only once", across all accounts. | `crates/types/src/blob_hash.rs`; docs `/storage/blob` |
| JMAP blobId | base32 of: marker byte, 32-byte hash, a **class** (`Reserved{account_id, expires}`, `Linked{account_id, collection, document_id}`, `Embedded{...}`, `Queued{queue_id}`), then an optional **section**: `EncodedRange{offset_start, size, encoding}` with encodings none, quoted-printable, base64, and up to 8 nested containers. A body part is therefore addressed as a byte range of the raw message, not as its own stored object. | `crates/types/src/blob.rs` |
| Blob liveness | Link records in the data store (`BlobOp::Commit{hash}`, `BlobOp::Link{hash, to: Temporary{until} | Document | Id}`), and a purge that scans them. "The deletion itself is performed by the blob purge, which runs daily at 04:00." | `crates/store/src/write/blob.rs`; docs |
| S3 backend | Key is `prefix + base32(key)`. Sends `x-amz-checksum-crc32c` and falls back to `Content-MD5` when the service refuses it. Has a `verifyAfterWrite` option. Uses an in-house `s3` crate; v0.11.8 used `rust-s3 =0.35.0-alpha.2`. | `crates/store/src/backend/s3/mod.rs`; `CHANGELOG.md` |
| Blob codec | A trailer byte: `0x00` plain, or magic `0xa0` with an encrypted bit and a compression code (none, LZ4, zstd). Encryption at rest with AES-256-GCM or ChaCha20-Poly1305 was added in 1.0.3 (2026-11-04), keys derived with HKDF-SHA-256 from a 16-byte salt. | `crates/store/src/write/blob_codec/mod.rs`, `key.rs` |
| Message metadata, before | v0.11.8: `Bincode<T>`, that is `lz4_flex::compress_prepend_size(bincode::serialize(..))`, with `bincode = "1.3.3"`. | `crates/store/src/write/mod.rs` at tag `v0.11.8` |
| Message metadata, after | v0.12.0 (2025-05-26): "Zero-copy deserialization", with a forced migration: "zero-copy deserialization which make the new database layout incompatible with the previous version". Today `rkyv = 0.8.18` with features `little_endian`, `unaligned`. | `CHANGELOG.md`, `UPGRADING/v0_12.md`, `Cargo.toml:79` |
| Metadata shape now | `MessageMetadata { blob_hash, blob_body_offset, preview, messages, parts, headers, ids, addresses, texts, params, strings }`. Parts carry `offset_header`, `offset_body`, `offset_end`. A row is: rkyv structure, then the **header bytes** (zstd with a static dictionary), then a 5-byte trailer. | `crates/email/src/message/metadata/mod.rs`, `row.rs` |
| Compression dictionaries | Static, versioned and compiled in: `resources/zstd/email-v1.dict`, `common-v1`, `calendar-v1`, `contact-v1`, `sieve-v1`, `term-v1`. Level 3. | `crates/store/src/write/compress.rs` |
| Postgres search | Native `tsvector`. "PostgreSQL search: Truncate emails to 650kb for full-text search indexing." | `CHANGELOG.md` (0.15.x) |
| Project state | 1.0.0 (2026-10-26) has "a new database layout, so existing v0.16.x deployments cannot be upgraded in place". 0.16 replaced the configuration layer in an offline, multi-step migration but left user data alone; 0.13 changed the queue serialisation format. Test suites are now private and "new features are developed privately before release". | `CHANGELOG.md`, `UPGRADING/v0_13.md`, `UPGRADING/v0_16.md` |

Lessons. (a) Addressing parts as slices of the raw message works and needs no storage. (b) Keeping the header bytes next to the structure avoids an object fetch for almost every request. (c) A layout-bound binary format bought speed at the price of repeated forced migrations. (d) Real S3-compatible servers misbehave enough that Stalwart added checksum fallback and verify-after-write.

### 2.2 Cyrus IMAP and Fastmail

| Aspect | What it does | Source |
|---|---|---|
| JMAP state | A per-user counter file with one modseq per data type: `highestmodseq, mailmodseq, caldavmodseq, carddavmodseq, notesmodseq, mailfoldersmodseq, ... submissionmodseq`, and a matching `*deletedmodseq` for each. | `imap/mboxname.h` `struct mboxname_counters` [V] |
| `/changes` | Parsed against the deleted-modseq horizon: `jmap_changes_parse(req, &parser, req->counters.maildeletedmodseq, ...)`. A state older than what has been expunged returns `cannotCalculateChanges`. | `imap/jmap_mail.c:7152` [V] |
| Blob id of a message | `'G'` followed by the 40 hex characters of the message GUID, which is its SHA-1. | `imap/jmap_util.c:1404` `jmap_set_blobid` [V] |
| Email id | Legacy: `'M'` plus 24 hex characters of the GUID. Current "compact" form: `'S'` plus the encoded **nanosecond internal date** (`NANOSEC_TO_JMAPID`). | `imap/jmap_util.c:1411-1429`, `jmap_util.h` [V] |
| Thread id | `'T'` (legacy) or `'A'` plus the conversation id. | `imap/jmap_util.c:1544` [V] |
| Blob id of a part | A prefix plus base64url of `M<mailbox id>:<uid>[<partid>]...`. Location-addressed. | `imap/jmap_util.c:895-950` [V] |
| Conversations | A per-user database mapping message ids to conversation ids and holding per-folder counts. It ran on the twoskip format and, since 2025-02-12 at Fastmail, on **twom** (mmap, MVCC, XXH64 checksums). | fastmail.com/blog/introducing-twom (2025-06-13) [V]; mailing-list posts [S] |
| Search | Xapian, **one database per user**, in tiers: new mail is indexed into a small database on tmpfs, a job compacts it to disk when tmpfs passes 50% or in the quiet hours, and the disk tier is recompacted weekly. An `xapianactive` file lists the tiers, writable one first. | fastmail.com/blog/email-search-system (2014-12-01) [V] |

Lessons. (a) One counter per account with a per-type projection is enough for JMAP. (b) An id derived from the receive time makes id order equal `receivedAt` order. (c) Search wants a small hot tier and a compacted cold tier, per user.

### 2.3 Dovecot

| Format | Layout | Lesson | Source |
|---|---|---|---|
| Maildir | One file per message under `cur/`, `new/`, `tmp/`; flags in the file name. | Simple and robust; metadata in names does not scale to labels. | doc.dovecot.org [S] |
| sdbox | One message per file `u.N` in `mailboxes/<mailbox>/dbox-Mails/`. | "Loose objects". | doc.dovecot.org/2.3 dbox page [V] |
| mdbox | Many messages per `storage/m.N` file. A **map index** gives `map_uid`, 16-bit `refcount`, `file_id`, `offset`, `size`. Copy increments the refcount. Expunge only decrements; `doveadm purge` rewrites files. "Index files hold flags and keywords that exist nowhere else." | Packfiles need a locator of (file, offset, length), reference counts and a repack job, and the index is then as precious as the data. | same [V] |
| obox (Dovecot Pro) | One object per mail at `user-hash/user@domain/mailboxes/folder-guid/oid`. Index files are packed into **index bundles**: a large, rarely written base bundle and small diff bundles, each with a unique name, uploaded lazily from a local **metacache**. Mail objects are cached locally by **fscache**, "1-2 GB" suggested. Conflicting bundles are merged with the dsync algorithm. | A design with no database must put the folder in the key so that state can be rebuilt by listing. Kin has Postgres, so it does not need that. The local object cache is worth copying. | doc.dovecot.org/2.3/admin_manual/obox/design [V] |

### 2.4 Gmail, Proton, Tuta

| System | Model | Lesson | Source |
|---|---|---|---|
| Gmail | "A label has a many-to-many relationship with messages and threads." System labels include `INBOX`, `SENT`, `DRAFT`, `SPAM`, `TRASH`, `UNREAD`, `STARRED`. Labels live on messages; a thread shows the union. Sync is by `historyId`: "History records are typically available for at least one week"; an expired id returns HTTP 404 and forces a full sync. | Inbox is a label, not a place. A bounded change history with a "resync from scratch" escape is accepted practice and is exactly JMAP's `cannotCalculateChanges`. | developers.google.com/workspace/gmail/api/guides/labels and /sync [V] |
| Proton Mail | The server cannot read bodies, so content search is client-side: the client downloads and decrypts every message, strips HTML, re-encrypts with AES-GCM and stores it in IndexedDB as a **forward index** that is scanned linearly. The index is per browser. | Zero-access storage moves parsing, indexing and preview generation to the client. | proton.me/blog/engineering-message-content-search (2022-08-31) [V] |
| Tuta | An encrypted search index built and kept on the client. | Same cost, same shape. | tuta.com/blog/first-search-encrypted-data [S] |

### 2.5 File and archive formats

All [R] unless marked. None is decision-critical.

| Format | Shape | Use in Kin |
|---|---|---|
| EML | One RFC 5322 message per file. | The export unit, and what a raw blob already is. |
| mbox (mboxo, mboxrd, mboxcl, mboxcl2; RFC 4155) | Messages concatenated, separated by `From ` lines. Four incompatible quoting conventions. | Export option only, in the mboxrd variant. Never a storage format. |
| Maildir++ | Maildir plus `.folder.subfolder` directories and a `maildirsize` quota file. | None. |
| Apple EMLX | A byte count line, the message, then an XML property list of flags; a separate SQLite "Envelope Index". | Confirms the split: raw message file plus a database index. |
| notmuch | A Xapian index over an untouched Maildir. Tags live only in the index. | Confirms "raw is truth, index is derived", and shows the cost: tags are lost if the index is lost. |
| MSG (MS-OXMSG), PST (MS-PST) | Compound-file and proprietary database formats holding MAPI properties. | Import only, by conversion to RFC 5322. |
| PDPA | `archive.json` plus `/mail/<folder>/folder.json` plus `m1.eml ...`, with JSON structures "defined with CDDL [RFC8610]". | The export layout to follow. `draft-ietf-mailmaint-pdparchive-03` (2026-10-28) [V local copy]. |

### 2.6 Amazon SES inbound to S3

This is the closest existing thing to "the folder is the address". [V docs.aws.amazon.com/ses/latest/dg/receiving-email-action-s3.html and /receiving-email-notifications-contents.html]

- SES "provides you the raw, unmodified email" and writes one object per message. "the default maximum email size (including headers) is 40 MB".
- The key is an optional **object key prefix** chosen by the receipt rule, plus the SES message id: "the message ID is also the Amazon S3 object key".
- A prefix per recipient is achieved by writing one receipt rule per recipient. The object itself does not record the envelope recipient. It appears only in the notification: `receipt.recipients` are "the envelope RCPT TO addresses" and "may differ from those listed by the `destination` field", which is taken from the To and Cc headers.

Lessons. (a) Raw MIME objects under a prefix work as an inbox drop, with no database. (b) The envelope recipient is not in the message, so a system that wants it must store it itself. (c) The moment a message can be in two places, be moved, or be flagged, a key prefix stops being enough.

### 2.7 Object-storage-native databases

| Project | State on 2026-11-22 | What it would give | Why it is not the version 1 metadata store |
|---|---|---|---|
| SlateDB | v0.18.1 (2026-11-07), Apache-2.0, Rust [V GitHub]. An LSM tree whose SSTs and WAL are objects. "SlateDB batches writes" to cut PUT cost; writes return before durability unless `await_durable()` is awaited; "SlateDB fences stale writers" [V README, FAQ]. | Metadata with no database server. | Key-value only, so the Stalwart path. Still 0.x. Fencing needs compare-and-set on the object store [R], which Garage does not have (section 3.5). |
| Turso and libSQL | Turso v0.8.4 (2026-11-20), MIT: "A SQL database in Rust: SQLite-compatible, now also speaking Postgres (experimental)", MVCC, encryption at rest, Tantivy-based full-text search [V README]. libSQL is the older C fork. | One SQLite file per account: natural isolation, per-account export and search. | A second SQL dialect and no cross-account transactions for delivery, shared mailboxes or tenant administration. Worth revisiting for the offline cache in the WASM client, not for the server. |
| One SQLite file per tenant with Litestream | Litestream 0.5.x replicates SQLite to object storage in the LTX format with point-in-time restore [S]. | Simple, cheap, per-tenant backup. | Single writer per file, no row-level security, no `LISTEN`. Close to what Cyrus does with per-user files, but the owner already runs Postgres. |
| Neon | Apache-2.0; last push 2026-08-31 [V GitHub]. Postgres with storage on object storage. | "Postgres on S3" with no change to Kin. | It is a deployment choice, not a design choice. Kin speaks plain Postgres, so it runs on Neon, Aurora or a laptop alike. |
| DuckLake | 1.0 on 2026-04-13; catalog in SQLite, PostgreSQL or DuckDB, data in Parquet [S ducklake.select]. MIT [V GitHub]. | A lakehouse whose catalog is the Postgres Kin already has. | It is for analytics. Recommended later for the cold audit-log archive (section 3.2), not for mail. |

### 2.8 What the prior art agrees on

1. Keep the raw message untouched and address it by a hash (Cyrus, Stalwart, notmuch, SES).
2. Keep a small parsed structure with byte offsets and the header bytes next to the mutable state (Cyrus cache, Stalwart metadata row).
3. One counter per account, a per-type state, and a bounded history (Cyrus, Gmail).
4. Labels are many-to-many and Inbox is one of them (Gmail, JMAP).
5. Search is per account, with a hot tier and a compacted tier (Fastmail), and under zero-access encryption it moves to the client (Proton, Tuta).
6. Do not trust an S3-compatible server until it has been probed (Stalwart).

---

## 3. Postgres, S3 or both

### 3.1 Decision

**Both, with a strict division of labour.**

- **Postgres is the system of record** for everything that changes, is counted, is filtered, is sorted, or takes part in a transaction.
- **The blob store holds immutable byte strings** and nothing else. It has four backends behind one Rust trait: `fs` (a directory), `s3` (any S3-compatible service), `azure` (Azure Blob Storage, which does not speak S3; `object_store` 0.14 has a native client [R]) and `pg` (a `bytea` table, for tests and very small installs).
- Every byte string is sealed (section 8). The store never sees plaintext content, in any mode.
- No mutable object ever lives in the blob store in version 1. That removes any dependence on compare-and-set, which not every S3-compatible server has (section 3.5).

Strongest alternative: metadata on object storage too (SlateDB, or one SQLite file per account replicated by Litestream). It loses for version 1 because JMAP needs multi-row transactions per account (email, memberships, counters, threads, quota and change log move together), cross-account work in one place (delivery to many recipients, shared mailboxes, tenant administration) and a mature answer for row-level isolation, backups and upgrades. The schema below keys every table by account, so moving an account to another Postgres cluster, or one day to its own file, is a copy and not a redesign.

### 3.2 What lives where

| Data | Postgres | Blob store | Notes |
|---|---|---|---|
| Raw RFC 5322 message | Rows in `object` (intent, checksum) and `blob` (digest, size, locator); the key envelope in `email_content` | The bytes, sealed (`KINS` stream, 64 KiB chunks), not compressed in version 1, with a recovery footer | Immutable. One object per message and recipient account, up to 64 MiB. Never inlined in Postgres. |
| Parsed message document (`kin-doc`, section 4.6) | `email_content.doc`: DAG-CBOR, zstd, sealed, Padmé-padded; out of line in TOAST | No | 2,936 B sealed for the synthetic message with full headers, 1,976 B with ARC and DKIM fields left to the raw message [M]. Rebuildable from the raw message by any key holder. |
| Summary (`kin-sum`, section 4.6): first From, first recipients, subject, sent date, preview, attachment list, verdicts | `email_content.sum`: sealed, padded to the 1 KiB class (1,144 B) | No | What a mailbox listing shows. Fetched with the listing, so a listing never touches the object store. |
| Delivery facts (envelope, authentication results, receive time) | Readable: `received_at` (in the email id), `delivered_to`. Sealed: the `arrival` map of the document | Inside the raw message as `Return-Path`, `Delivered-To`, `Received` and `Authentication-Results`; ids and key envelope in the recovery footer (section 8.5) | Nothing about delivery exists only in Postgres. |
| Server-readable list and search index | Hosted accounts only: `email_index` (from, subject, sent date as sortable columns) and `email_fts` | No | Empty for sealed accounts; dropped when an account moves from hosted to sealed. |
| Mailboxes and labels | `mailbox` | No | Counters kept in the row. |
| Mailbox membership | `email_mailbox` (many to many) | No | |
| Flags and keywords | `email.flags` (`bigint` bitmask of registered keywords, copied into `email_mailbox.flags`); `email.kw text[]` for others | No | Readable in every mode: keywords are JMAP metadata (e2ee D4). |
| Threads | `thread`, `thread_ref`, `thread_mailbox` | No | |
| JMAP change log and state | `account` (counters), `change_log` (append-only, partitioned by month) | No | |
| Search index | Sealed accounts: none on the server (client-side FTS5). Hosted accounts: `email_fts` (`tsvector` + GIN) | Sealed accounts may sync sealed index segments (e2ee D13). Hosted version 2: Tantivy segments per account, sealed, as ordinary objects | Rebuildable from raw messages by any key holder. |
| Outbound queue | `submission`, `delivery`, `destination` exactly as `mail.md` §5.1 (workers use `FOR UPDATE SKIP LOCKED`) | The message bytes, as an ordinary sealed blob (under the egress key, e2ee.md §6.2) | The `submission` row holds a reference count on the blob. Inbound mail has no persistent queue: everything per recipient happens before the `250` (section 10.5). |
| Uploaded blobs | `upload` (account, digest, expiry) | The bytes | RFC 8620 section 6: an unreferenced upload must live at least one hour [V]. Default 24 hours. |
| Drive files | `file_node`, `file_version` | The bytes. Above 64 MiB a file is a composite of 64 MiB child blobs. | Never one giant PUT, never S3 multipart (section 5.3). |
| Thumbnails, previews, extracted text | `derived` (source digest, kind, parameters → digest) | The bytes, sealed, under the same layout, flagged as cache | Made by clients for sealed accounts (e2ee.md §9.1), by the server for hosted ones. Not charged to quota. Evicted by age. Rebuildable. |
| Calendars, events, contacts, tasks, notes | One generic `record` table: the sealed JSCalendar or JSContact object (or note metadata) as `bytea`, plus the few readable columns a server function needs (time range for free/busy and reminders only if the account allows it, `uid` blind hash for scheduling) | Attachments, original iCalendar or vCard imports, note bodies as files | Low volume. A server that cannot read them cannot query them, so typed `jsonb` columns are of no use in sealed mode. |
| Collaborative documents | `doc_head`, `doc_record`, `doc_snapshot` as `collab.md` §8.1 proposes: sealed, signed update records in Postgres | Sealed snapshots and renditions as ordinary blobs | Records older than the compaction window are deleted by partition. |
| History versions | `record_version`, `email` rows with `destroyed_at`, `file_version` (section 7.8) | Old content stays as the same blobs, kept alive by reference counts | Retention per type; pinned versions never expire. |
| Sieve-like rules, signatures | Ingest rules readable by the server (e2ee.md §6.5); client rules sealed in `record` | Large scripts as blobs | Kin writes its own rule engine (AGPL `sieve-rs` is out, owner-confirmed). |
| Keys | Wrapped and sealed keys only: key envelopes per object and keyring (95 or 107 bytes), signed epoch records, key shares, blind-index keys wrapped for the server | Never, except inside a recovery footer (section 8.5) | Device keys live on devices; host keys in a KMS or an unseal ceremony (section 8). |
| Audit log | `audit_event`, recent months, partitioned by time | Hash-chained, signed segments in a separate bucket with Object Lock; optionally Parquet through a DuckLake catalog for analysis | Same shape as the vault's signed logs (`opensourcepiiserver/docs/FORMAT.md:233-311`). |
| Postgres backups and WAL | No | A **separate** bucket, written by pgBackRest, WAL-G or Barman | Never share a prefix with blobs. |
| Account exports | `export_job` | A temporary object under `export/`, expired by lifecycle | |

### 3.3 Consistency between the two stores

There is no transaction across Postgres and an object store, so the order of operations is the protocol.

**Rule 1. Intent before bytes.** An `object` row in state `pending`, carrying the random object id, is committed before the first byte is written (§10.1). Therefore every object that can exist in the bucket is named in Postgres, and garbage collection never needs to list the bucket. The content address (`blob` row) is known only when the bytes have been streamed, and is written with the references.

**Rule 2. Bytes before references.** The object is written and its checksum acknowledged before any row refers to the blob. The commit of the referring transaction is the commit point of the whole operation.

**Rule 3. References die before bytes.** A delete removes references in a transaction. The object is removed later, after a grace period, by a job that re-checks under a row lock.

**Rule 4. Objects are immutable and their names are never reused.** A retry writes the same bytes to the same key or a fresh key. Nothing depends on overwrite protection. The one exception is the derived object id of keyed-deterministic file content (§5.4): it names identical bytes, and an upload that finds its row in state `deleting` waits until the row is gone.

Crash windows:

| Crash point | State left behind | Repair |
|---|---|---|
| After the intent row, before the PUT | `pending` row, no object | Sweeper deletes the object (a 404 is fine) then the row once the row is older than the pending grace (24 hours). |
| After the PUT, before the reference commit | `pending` row and an object | Same sweeper. For SMTP the sender got no `250`, so it retries and the retry reuses or replaces the pending row. |
| After the reference commit | Consistent | Nothing. |
| During a delete, after the references are gone | `blob` row with `refcount = 0` and `zero_since` set, object present | GC job: lock the `blob` row, confirm the count is still zero, mark its `object` row `deleting`, delete any remaining key envelopes, delete the object, delete both rows. |
| Postgres restored to an earlier time T | Rows as of T. Objects written after T are unknown to Postgres. Objects deleted after T may be gone. | Keep `gc_grace` at least as long as the point-in-time-recovery window, so nothing referenced at T has been deleted. Objects newer than T are found by one listing of the prefixes written since T and re-attached from their recovery footer (section 8.5). Destroys made after T are replayed from the destroy ledger (section 9.1). |

**Reference counting versus mark and sweep.**

| | Transactional reference count | Mark and sweep |
|---|---|---|
| Cost per GC cycle | Proportional to what died | Proportional to everything alive, in both stores |
| Race with in-flight writes | Handled by the row lock and the `deleting` state | Needs an epoch or a global pause |
| Failure mode | A bug can drift the count | A bug can delete live data in bulk |
| Needs LIST | No | Yes. LIST is the slowest and least uniform S3 operation. |

Recommendation: **reference counts for liveness, mark and sweep as an audit.** The count changes only inside the same transaction as the row that holds the reference (`email_content`, `file_version`, `record_version`, `upload`, `submission`, `derived`, `doc_snapshot`, a manifest or segmented parent). A weekly audit recomputes counts from those tables and compares; a monthly audit lists the bucket (or reads an S3 Inventory report where available [R]) and reports objects with no row and rows with no object. The audit alerts. It never deletes on its own.

Requirements from RFC 8620 section 6 that this satisfies [V]: "an unreferenced blob MUST NOT be deleted for at least 1 hour from the time of upload", and "A blob MUST NOT be deleted during the method call that removed the last reference". The grace period covers both.

### 3.4 S3 features in 2026 and how Kin uses each

| Feature | State on AWS S3 | Use in Kin | Required? |
|---|---|---|---|
| Read-after-write consistency | Strong since December 2020 [R] | The write path reads nothing back, but the read path may follow a commit by milliseconds | Yes |
| `If-None-Match: *` | PutObject, CompleteMultipartUpload and CopyObject. A second writer gets `412 Precondition Failed`; a racing delete can give `409 Conflict` [V]. Announced 2024-08 [S]. | Cheap guard on the PUT of a random key. Detects a bug, not a normal case. | No. Used when the start-up probe finds it. |
| `If-Match: <etag>` | Same three operations, plus conditional `DeleteObject` and `DeleteObjects` in general purpose and directory buckets [V] | None in version 1, because nothing mutable is stored. Needed later for any manifest or leader file on S3. | No |
| Checksums | Ten algorithms: CRC64NVME, CRC32, CRC32C, SHA-1, SHA-256, MD5, XXHash64, XXHash3, XXHash128, SHA-512. If none is given, S3 "automatically chooses the CRC-64/NVME". For multipart, **only the CRC family supports a full-object checksum**; SHA-256 is composite only [V]. | Send `x-amz-checksum-crc64nvme` of the sealed bytes on every PUT and store it in `object.crc64nvme`. A mismatch fails the PUT with `BadDigest`. Scrubbing compares without any key. | Fallback chain: crc64nvme, crc32c, a SigV4 **signed payload** (`x-amz-content-sha256` carries the SHA-256 of the body, which Kin computes anyway and which for objects of 1 MiB or less is the blob id's digest; DigitalOcean documents this header [V via scratch-hosting/agent-db/text/do-spaces-api.txt]), `Content-MD5`, then verify after write. |
| Multipart upload | Parts 5 MiB to 5 GiB, at most 10,000 parts, maximum object 48.8 TiB [V] | **Not used in version 1.** Objects are capped at 64 MiB and larger content is a composite of objects. | No |
| Range reads | Standard HTTP `Range` | Body parts and attachments inside a large message; seeking in drive files. Sealed chunks are 64 KiB, so a range maps to whole chunks. | Yes |
| Object Lock | Governance and compliance modes [R]. SES cannot deliver into a bucket whose default retention is set [V]. | The audit and journal bucket only. Never the blob bucket, because retention conflicts with erasure. | No |
| Versioning | [R] | Optional soft-delete at the bucket level: a delete leaves a noncurrent version that lifecycle expires after N days. | No |
| Lifecycle | "Objects smaller than 128 KB will not transition by default to any storage class" since September 2024. AWS itself recommends "aggregating many small objects into a smaller number of large objects" before archiving [V]. | Expire `export/` and `tmp/` prefixes. Storage-class transitions help only large drive files and, later, packfiles. | No |
| Storage classes (us-east-1, price list of 2026-11-21) [V] | Standard $0.023/GB-month, PUT $0.005 per 1,000, GET $0.0004 per 1,000. Standard-IA $0.0125, PUT $0.01, GET $0.001, retrieval $0.01/GB, 128 KB minimum billable size, 30-day minimum. Glacier Instant Retrieval $0.004, PUT $0.02, GET $0.01, retrieval $0.03/GB, 90-day minimum. | A typical message is under 128 KB, so IA and Glacier IR cost more than Standard for loose mail objects. | No |
| S3 Express One Zone | $0.11/GB-month, PUT $0.00113 per 1,000, GET $0.00003 per 1,000, plus $0.0032/GB uploaded and $0.0006/GB retrieved [V]. Single-digit millisecond latency and append [R]. | A possible landing tier for recent mail. Single zone, so never the only copy. | No |
| Request rate | "at least 3,500 PUT/COPY/POST/DELETE or 11,000 GET/HEAD requests per second per partitioned prefix"; spread keys with "a character from a hash of the key name" [V] | The two hex characters after the tenant id come from the random object id | Follows from the key layout |
| Presigned URLs | SigV4, at most 7 days [R] | Not on the version 1 path. In sealed mode the browser holds the keys, so a presigned GET of ciphertext is safe in principle; it is deferred because the server must still check access and count bytes. A later direct-upload path can copy the vault's design: the client seals and uploads to a **staging key** that the server checks and copies into place (`pvlt:docs/FORMAT.md` §7, the staging id is `SHA-256(PREFIX ‖ "upload-staging" ‖ 0x00 ‖ domain_id ‖ object_id)[0..16]`) [V]. | No |

### 3.5 Compatibility of S3-compatible servers

Checked on 2026-11-22. A blank is "not established".

| Server | Licence and state | Conditional PUT | Checksums | Versioning, Object Lock | Notes |
|---|---|---|---|---|---|
| **AWS S3** | Service | Yes [V] | All ten; CRC64NVME default [V] | Yes, yes [R] | Reference behaviour. |
| **Cloudflare R2** | Service. $0.015/GB-month, class A $4.50 per million, class B $0.36 per million, no egress fee; an IA class at $0.01 with a 30-day minimum [V] | Yes, on PutObject and CompleteMultipartUpload, "checked atomically" [V] | CRC64NVME as full object; CRC32, CRC32C, SHA-1, SHA-256 as composite [V] | No, no [V] | No object tagging, no bucket policy. |
| **Backblaze B2** | Service. $6.95/TB-month, egress free up to 3x stored, class A, B and C calls free [V] | **No as of July 2025**: a Proxmox patch skips the header because B2 "does not allow to set the `If-None-Match` http header" [S]. The 2026 documentation page does not mention it [V]. | Not documented on the S3 page [V] | Yes, yes (linked guides) [V] | Presigned URLs yes. No tagging. |
| **Tigris** | Service | Yes, `If-Match` and `If-None-Match: *` [V] | SHA-256 only, and "Tigris accepts a wrong `x-amz-checksum-sha256`" (under review) [V] | Versioning only on snapshot-enabled buckets; no Object Lock [V] | Verify after write on this one. |
| **Wasabi** | Service. From $7.99/TB-month, **90-day minimum storage duration**, 1 TB minimum charge, no egress or request fees [V] | | | Object Lock yes [R] | The 90-day minimum is hostile to mail churn (spam, trash). |
| **MinIO** | **The open-source repository is archived.** README: "THIS REPOSITORY IS NO LONGER MAINTAINED", pointing to "AIStor Free" and "AIStor Enterprise"; the community edition had already become source-only. AGPL-3.0. Last push 2026-04-24 [V GitHub API and README]. | Yes [S, vendor blog] | | Yes, yes [R] | Do not put `minio/minio` in a new compose file. The owner's vault still does (`opensourcepiiserver/compose.yaml:10-11`). |
| **Garage** | AGPL-3.0, v2.5.0 (2026-10-24) [V] | **No, by design.** Maintainer: "adding this to Garage is not possible with our weak-consistency replication model". Issue 1052 is still open, last updated 2026-11-19. `put.rs` has no precondition handling [V]. | CRC32, CRC32C, CRC64NVME, SHA-1, SHA-256 in source [V] | No versioning ("does not (yet) support object versioning"), no Object Lock [V] | Lifecycle: only abort-incomplete-multipart and expiration. SSE-C and presigned URLs yes. |
| **SeaweedFS** | Apache-2.0, 4.54 (2026-11-16) [V] | Yes, on PutObject and CompleteMultipartUpload (`checkConditionalHeaders`) [V source] | CRC32, CRC32C, CRC64NVME, SHA-1, SHA-256 header constants [V source] | Object Lock headers present; versioned buckets handled in the put path [V source] | |
| **RustFS** | Apache-2.0, 1.0.6 (2026-11-15), no longer a pre-release [V] | Yes (`fill_conditional_writes_opts_from_header` in `rustfs/src/storage/options.rs`) [V source] | | Versioning, Object Lock, lifecycle and KMS listed "Available" in the README [V] | Young: 1.0.0 is weeks old. |
| **Ceph RGW** | LGPL and others | Reported for Squid 19.2.x in Red Hat bug reports [S]. The upstream PUT Object documentation lists no conditional headers [V]. | Not documented on that page [V] | Yes, yes [R] | Test before relying on conditional writes. |
| **DigitalOcean Spaces** | Service; a target of R12 | Not mentioned on the S3-compatibility page [V via scratch-hosting/agent-db/text/do-spaces-s3-compat.txt] | Not documented; SigV4 `x-amz-content-sha256` is [V same source] | Versioning through the API only; lifecycle for expiry and aborting multipart only, no tag-based rules [V same source] | Multipart and presigned URLs (SigV2 and SigV4) supported. Use the signed-payload fallback. |
| **Azure Blob Storage** | Service; a target of R12; not S3-compatible | `Put Blob` honours `If-Match` and `If-None-Match` including `*` [V via scratch-hosting/agent-db/text/azure-blob-conditional.txt] | `Content-MD5` and `x-ms-content-crc64` on writes [R] | Versioning, soft delete and immutability policies [R] | Needs the `azure` backend, not the S3 one. |

Consequences for the design:

1. Version 1 **must not require conditional writes**. Garage and B2 are exactly the stores self-hosters and small operators pick.
2. Version 1 **must not require multipart, versioning, tagging or Object Lock** in the blob bucket.
3. A **start-up probe** writes, reads, range-reads, heads and deletes a test object, tries each checksum header in order, tries `If-None-Match: *` twice on a probe key, tries a batch delete, and records the result per configured store. The server refuses to start on a store that fails the required set and logs the fallbacks it chose. Stalwart's checksum fallback and `verifyAfterWrite` exist for the same reason [V].
4. For the S3 profile of the compose file use **Garage, SeaweedFS or RustFS**, not MinIO.

### 3.6 Cost and latency

Typical mailbox used for the arithmetic [E]: 20,000 messages, 75 KiB mean (1.43 GiB), 100 new messages a day, 40 opened a day, 5 attachment downloads a day.

Per operation:

| Operation | Postgres | Object store | Marginal cost on S3 Standard |
|---|---|---|---|
| Accept and deliver one message to one account over SMTP | 1 short intent transaction, then 1 commit transaction: lock `account`, about 12 row inserts or updates (§10.5) | 1 PUT | $0.000005 |
| Store it for a month (75 KiB) | About 6 KB | 75 KiB | $0.0000016 |
| List 50 messages | 1 index-only scan, 50 heap fetches | None | $0 |
| Open a message: headers, structure, text body | 2 primary-key reads, 1 `blob` read | 1 GET, or none on a local cache hit | $0.0000004 |
| Download a 5 MiB attachment | Same | 1 ranged GET | $0.0000004 plus egress |
| Mark read, move, archive | 1 transaction, 3 to 5 rows | None | $0 |
| Destroy | 1 transaction now; 1 DELETE after the grace period | DELETE is free on S3 [V] | $0 |
| Search | Hosted accounts: GIN probe. Sealed accounts: on the client | None, plus one GET per snippet shown (hosted) | about $0 |
| `Email/changes` | Range scan of `change_log` | None | $0 |

Per month for that mailbox [E]:

| | S3 Standard | R2 | B2 |
|---|---|---|---|
| Storage, 1.43 GiB | $0.035 | $0.023 | $0.011 |
| 3,000 PUTs | $0.015 | $0.0135 | free |
| About 1,350 GETs | $0.0005 | $0.0005 | free |
| Total | about $0.05 | about $0.04 | about $0.01 |

Three things follow.

- **The PUT is the expensive part of a small message.** On S3 Standard one PUT costs as much as storing a 217 KB object for a month. A 20 KiB message costs eleven months of its own storage to write. Only batching at delivery time reduces that (group commit into a segment object), which is a version 2 optimisation. The `blob` locator already carries an offset and a length so that packed segments need no schema change.
- **Cold storage classes do not help loose mail.** See the 128 KB rows in section 3.4.
- **Small sealed parts belong in Postgres, not in the bucket.** Storing the summary and the document as two more objects would add 2 PUTs per message: 6,000 a month for this mailbox, $0.03 on S3 Standard. Keeping the same 20,000 × about 4.5 KB in Postgres costs about 90 MB, $0.0104 a month at the $0.115 per GB-month that RDS gp3, Azure Flexible Server and DigitalOcean managed Postgres all charge [V via scratch-cloud/out/part1-final.md:217,248,281], and removes an object GET from every listing (section 8.3).

Latency. AWS documents that latency-sensitive applications "can achieve consistent small object latencies (and first-byte-out latencies for larger objects) of roughly 100-200 milliseconds" [V]. In-region medians are commonly far lower [R, not measured here]. A local filesystem read is well under a millisecond. So:

- Nothing in a mailbox listing may touch the blob store. This is why the list fields and the header bytes are in Postgres.
- Each application node keeps a **bounded on-disk cache of sealed objects** keyed by digest (Dovecot's fscache idea). Content addressing makes invalidation a non-problem. Caching the sealed form keeps the at-rest guarantee.
- The web client asks for the bodies of the first screen of messages in the same request as the list, and the server fetches them in parallel.

### 3.7 The smallest deployment, and the Docker image

The owner asked for a published Docker image that makes it easy to start and play. Storage decides how easy that can be.

What the smallest deployment needs:

| Need | Smallest answer |
|---|---|
| Database | One Postgres, version 17 or later. Extensions: `btree_gin` only (a trusted contrib extension, so the database owner can create it). |
| Blob store | A directory. Layout identical to the bucket layout, two levels of fan-out, written as temp file, `fsync`, rename, `fsync` of the directory. |
| Search | Sealed accounts: the client's own index. Hosted accounts: Postgres `tsvector`. No extra service. |
| Queue, cache, locks, push | Postgres tables, `SKIP LOCKED`, `NOTIFY` outside write transactions (§7.10). No Redis, no broker. |
| Keys | Content is **always sealed** (section 8). A sealed account needs no server key at all: the keys are on the user's devices. A hosted account needs a host key; with no KMS configured the all-in-one image keeps it in a file in the volume, says so at every start and in `/readyz`, and calls the mode "hosted, key on disk". A demo must not pretend to protect data with a key lying beside it. The vault takes the same line: insecure conveniences live behind one feature that "the release image never enables" (`pvlt:docs/DECISIONS.md:16-24`) [V]. |

Recommended artefacts:

| Artefact | Contents | For |
|---|---|---|
| `kin:<version>` | The server binary on a distroless, non-root base, like the vault's Dockerfile. Needs `KIN_DATABASE_URL`. Blob store defaults to `/var/lib/kin/blobs`. Runs its own migrations at start. | Real deployments, Kubernetes, compose |
| `kin:<version>-aio` | The same binary plus the Postgres 18 server binaries. If no database URL is given it initialises and supervises a private Postgres on a Unix socket inside the volume. One volume: `/var/lib/kin/{pg,blobs,cache,spool}`. | `docker run -p 8080:8080 -v kin:/var/lib/kin kin:<version>-aio` and nothing else |
| `compose.yaml` | `kin` and `postgres:18`, blobs on a volume. A profile `s3` adds Garage or SeaweedFS and switches the blob store. | The documented way to run it for more than a look |

Rules that keep the all-in-one image honest:

- One storage engine. The all-in-one image runs real Postgres, not SQLite, so the demo exercises the same SQL as production. Strongest alternative: an embedded SQLite or Turso mode. It loses because every query, index and migration would exist twice.
- The image prints the result of the blob-store probe and the chosen fallbacks at start.
- A Postgres major upgrade inside a container needs a dump and restore or `pg_upgrade`. Ship a documented `kin admin pg-upgrade` path for the all-in-one image, or state plainly that it is for evaluation.
- Publish for `linux/amd64` and `linux/arm64`, with an SBOM, provenance and a Sigstore signature, as the vault's release already does (`opensourcepiiserver/docs/DECISIONS.md:113-114`).


---

## 4. The message document: binary format and schema

### 4.1 Four layers per message

The owner's idea was "email is like json ... but we probally want some binary format". The design keeps the
raw message as the truth and adds two small structured documents beside it, so that nothing a mailbox listing
or an open message needs is parsed from the raw bytes on the hot path, and so that a client of a sealed account
never has to download a whole message to show it.

| Layer | Content | Built by | Stored | Typical size | Rebuild from |
|---|---|---|---|---|---|
| `raw` | The octets as received, with Kin's trace fields prepended (`Return-Path`, `Delivered-To`, `Received`, `Authentication-Results`, per RFC 5321 §4.4 and RFC 9228). This is `Email.blobId`. | The ingest server for inbound mail; the client for drafts, sent copies and imports | Object store, `KINS` stream with 64 KiB chunks (e2ee.md §5.3), recovery footer on server-sealed objects (§8.5) | 75 KiB mean [E] | Nothing: it is the truth |
| `doc` (`kin-doc`) | The MIME tree with byte offsets into `raw`; the header section bytes (§4.7 trims the bulky ones); per-part type, charset, name, disposition, cid, language, location, decoded size and SHA-256; arrival facts; remote-content report | Same producer, same moment | Postgres `email_content.doc`: DAG-CBOR, zstd-3, sealed as a `KINS` stream with Padmé padding; it keeps a blob id of its own (`e2ee.md` §7.4 `parts.doc`), served from the row | 2,936 B sealed with full headers, 1,976 B trimmed [M] | `raw`, by any key holder |
| `sum` (`kin-sum`) | What one list row shows: first sender, first recipients, subject, sent date, preview, attachment names, verdicts | Same producer | Postgres `email_content.sum`, sealed in the 1 KiB class | 1,144 B sealed | `raw`, by any key holder |
| Readable metadata | Exactly the RFC 8621 §4.1.1 metadata (`id`, `blobId`, `threadId`, `mailboxIds`, `keywords`, `size`, `receivedAt`) plus `deliveredTo` and key references (e2ee D4) | Server | Postgres columns | about 1.5 KB of rows and indexes, excluding the two sealed parts [E] | Partly from the recovery footer |

How each JMAP `Email` property is answered (RFC 8621 §4.1). "Parsed on demand" means `mail-parser` 1.0.1
(Apache-2.0 OR MIT [V crates.io]) runs on the header bytes: in the server for hosted accounts, in the client SDK
for sealed ones.

| Property | Stored in | Derived how |
|---|---|---|
| `id`, `threadId`, `size`, `receivedAt` | `email` columns; `receivedAt` is the id (§7.1) | — |
| `blobId` | `email_content.raw_digest` (the CID of the sealed raw object) | — |
| `mailboxIds` | `email_mailbox` rows | — |
| `keywords` | `email.flags` bits and `email.kw` | bit → registered name |
| `headers`, `header:{name}[:as…][:all]` | `doc.root.headers` (header section bytes) | Parsed on demand; fields §4.7 leaves out come from a range read of the first chunk of `raw` |
| `messageId`, `inReplyTo`, `references`, `sender`, `from`, `to`, `cc`, `bcc`, `replyTo`, `subject`, `sentAt` | Header bytes; the first values also in `sum` | Parsed on demand |
| `bodyStructure` | `doc.root` | `partId` = depth-first position; `blobId` = slice id (§5.5) |
| `bodyValues` | Not stored | Range read of `raw`, then transfer-decoding and charset conversion |
| `textBody`, `htmlBody`, `attachments` | Not stored | The RFC 8621 §4.1.4 selection algorithm over the tree (microseconds) |
| `hasAttachment` | Keyword `$hasattachment` or `$hasnoattachment` (RFC 9979 requires them to agree with the property, `jmap.md` §5.4) and `sum.attachments` | — |
| `preview` | `sum.preview` (at most 256 characters, RFC 8621) | — |
| `deliveredTo` (vendor, `jmap.md` D6) | `email_content.delivered_to`, readable | — |
| `envelopeFrom` (vendor) | `doc.arrival.mailFrom`, sealed (e2ee.md §6.9) | — |
| `remoteContent` (vendor, tracker report) | `doc.remote`, schema owned by `tracking.md` | — |

Option rejected: store only `raw` plus a small index and parse on demand (Dovecot's maildir caches, notmuch).
It works for a server that can read, at the cost of one object GET per open. For a sealed account the server
cannot parse at all, so every client would download every message it lists. The document is about 4% of the
raw size, and the summary about 1.5%.

### 4.2 Candidate encodings

Versions, dates and licences from crates.io, npm and PyPI today [V]; behaviour [R] unless a measurement is cited.

| Format | Self-describing | Canonical bytes | Schema language | Evolution | Partial or zero-copy reads | Rust (latest) | Browser and other languages | Standard | Verdict |
|---|---|---|---|---|---|---|---|---|---|
| **CBOR, DAG-CBOR subset** | Yes | Yes: RFC 8949 §4.2.1; DAG-CBOR strict | CDDL, RFC 8610 | Add optional keys; unknown keys survive | Skips any value by its length prefix | `serde_ipld_dagcbor` 0.7.0 (2026-08-03, MIT/Apache-2.0), `cbor4ii` 1.2.5 (2026-11-16, MIT), `minicbor` 2.3.1 (BlueOak-1.0.0) | Builds for wasm32 (versioning agent: `dagcbor` PASS [M via scratch-versioning/exp/results.txt]); `@ipld/dag-cbor` 11.0.0, `cborg` 7.0.0, Python `cbor2` 6.3.0 | IETF (RFC 8949, RFC 8610); tag 42 for links (IPLD) | **Chosen** |
| MessagePack | Yes | None defined | None | As CBOR | Same as CBOR | `rmp-serde` 1.3.1 (2025-12-23) | `@msgpack/msgpack` 3.1.3 | Community spec | Same size, no canonical form, no schema language, no link type |
| Protocol Buffers | No | No: the language guides warn deterministic serialisation is not canonical across versions or languages [R] | `.proto` | Excellent (field numbers) | No | `prost` 0.14.6 (2026-11-12) | Wide | Google spec | Opaque without the schema; `map<string, bytes>` and open extension keys are awkward; no canonical bytes for CIDs |
| FlatBuffers | No | No | `.fbs` | Good | Zero-copy | `flatbuffers` 25.12.19 | Wide | Google spec | Zero-copy is worthless behind decryption (§4.3) |
| Cap'n Proto | No | Canonical form specified [R] | `.capnp` | Good | Zero-copy | `capnp` 0.28.2 (2026-11-22) | Fewer | Project spec | As FlatBuffers |
| rkyv | No | No; Rust layout | Rust types | Breaks with type changes; Stalwart's 0.12.0 migration [V] | Zero-copy, 72 ns validated access [M] | `rkyv` 0.8.18 | Rust only | None | Ten years of mail tied to one crate's layout |
| postcard | No | Yes for a fixed schema | Rust types (has a written spec) | Positional: append-only | No | `postcard` 1.2.0 (2026-11-21) | Rust only in practice | Project spec | Fine for a private cache (`client.md` §3.3 uses it); not for a decade-long, multi-language store |
| bincode | No | No | Rust types | Positional | No | **Unmaintained**: 3.0.0 (2025-12-16) is a tombstone whose `lib.rs` is "only a compiler error" [V crates.io README] | — | — | Out (Stalwart's pre-0.12 format) |
| Avro | No (schema travels separately or by fingerprint) | Single-object encoding is deterministic per schema [R] | JSON schema | Reader/writer schema resolution | No | `apache-avro` 0.23.0 (2026-11-17) | Wide | Apache | Built for batches with a registry, not for one sealed record |
| BSON | Yes | No | None | As JSON | Partial | `bson` 3.1.0 | Wide | MongoDB spec | Larger, MongoDB-specific types |
| Postgres `jsonb` | Server-side only | No | None | As JSON | Server-side operators | — | — | — | Cannot hold a sealed value; bytes base64-inflated |
| JSON | Yes | RFC 8785 JCS | JSON Schema | As CBOR | No | `serde_json` | Everywhere | IETF | Bytes as base64 or number arrays; 3 times larger raw and 3 to 20 times slower than DAG-CBOR here [M]. Keep for human-read signed records, as `pvlt` and Kith do |
| Arrow, Parquet | Yes | No | Arrow schema | Good | Columnar | `arrow`, `parquet` 60.2.0 (2026-11-21) | Wide | Apache | Columnar batches; right for cold analytics (§4.9), wrong for one record |

### 4.3 Measurements

Rust benchmark `scratch-storage/exp/fmtbench` (rustc 1.100.0, release, Apple M4 Max), the synthetic message of
`exp/docsize.py` (4,005-byte header section with ARC, DKIM and `Authentication-Results`, `multipart/mixed` with
`multipart/alternative` text and HTML parts and a PDF). 100,000 iterations each. [M]

| Encoding | Bytes | After zstd-3 | Encode | Decode | Notes |
|---|---:|---:|---:|---:|---|
| DAG-CBOR (`serde_ipld_dagcbor` 0.7) | 5,485 | 2,807 | 4,769 ns | 2,060 ns | Keys canonical; re-encoding the decoded value, also through a generic `Ipld`, gives identical bytes |
| CBOR (`ciborium` 0.2, struct order) | 5,482 | 2,787 | 746 ns | 4,151 ns | Keys **not** canonical |
| MessagePack named (`rmp-serde` 1.3) | 5,480 | 2,815 | 958 ns | 1,554 ns | |
| JSON (`serde_json`) | 16,685 | 3,962 | 14,000 ns | 43,034 ns | Byte strings become arrays of numbers |
| postcard 1.2 | 4,977 | 2,607 | 586 ns | 980 ns | Positional |
| Protocol Buffers (`prost` 0.14) | 5,022 | 2,659 | 498 ns | 1,420 ns | |
| rkyv 0.8, validated | 5,664 | 2,794 | 310 ns | 701 ns | Validated access without deserialising: 72 ns |
| zstd-3 of the DAG-CBOR bytes | | | 12,213 ns | 4,643 ns | Compress and decompress |
| Same document with ARC-* and DKIM-Signature removed (§4.7): DAG-CBOR | 3,327 | 1,814 | 4,344 ns | 1,918 ns | |

Earlier Python measurement (`exp/docsize.py`, standard library, same message) [M]: compact JSON 5,759 B (2,737 after
zstd), CBOR with readable text keys 5,280 (2,747), one-letter keys 5,001 (2,666), integer keys 4,913 (2,661).

What the numbers say:

1. **The header bytes dominate.** After compression all binary encodings land within 8% of each other
   (2,607 to 2,815 B), and key names cost 3%. Readable JMAP names are nearly free.
2. **Speed does not decide.** DAG-CBOR's 4.8 µs encode is the slowest binary option because it sorts keys, and it
   is still under half of what zstd takes on the same bytes; ingest at 100 messages a second spends 0.05% of one
   core on it.
3. **Zero-copy buys nothing for a sealed, compressed document.** Every byte must pass through AEAD decryption and
   zstd decompression (4.6 µs) before any field is read, so rkyv's 72 ns access saves nothing that matters.
4. **Canonical output is a library property, not a format property.** `ciborium` writes struct fields in
   declaration order; `serde_ipld_dagcbor` sorts them. The format crate must use one encoder and test it.

### 4.4 Determinism, checked against the specifications

- DAG-CBOR [V ipld.io/specs/codecs/dag-cbor/spec/, fetched today]: map keys must be strings; "The keys in every
  map must be sorted in (byte-wise) lexical order, including their major type 3 and length. Therefore, the keys
  are sorted by length first"; definite lengths only; tag 42 is the only tag; floats always 64-bit, no NaN,
  infinities or −0.0; no `undefined`. Decoders "may relax strictness requirements by default".
- `draft-ietf-cbor-serialization-13` (2026-11-15, intended Proposed Standard, updates RFC 8949) [V
  `scratch-storage/ietf/cbor-serialization-13.txt` §5]: deterministic serialisation is RFC 8949 §4.2.1 except for
  NaN encoding, and map keys are "sorted in the bytewise lexicographic order of their deterministic encodings ...
  not the same as Section 3.9 of RFC 7049". Its predecessor `draft-ietf-cbor-cde` (rev 13) is expired and a
  "Parked WG Document" [V datatracker API, states 2 and 39].
- For text-string keys the two orders are the same: the encoded key starts with a header byte that grows with
  the length, so bytewise order of encoded keys is length first. Therefore **a document with only text keys, no
  floats and no tag other than 42 has exactly one encoding** under DAG-CBOR, RFC 8949 §4.2.1 and the IETF draft.
- Kin's profile adds two rules: **no floats anywhere** (times are integer milliseconds, scores integer hundredths)
  and **integers within ±(2^53 − 1)**, because JavaScript `Number` loses precision beyond that, as the IPLD spec
  warns [V same page]. Email ids in microseconds stay below 2^53 until the year 2255 [E].
- Determinism matters for records that two parties must produce independently and then hash: version records and
  manifests (§7.8), epoch records (e2ee.md §5.7), test vectors. The IETF draft itself notes that most signed
  payloads do not need it because the exact bytes travel with the signature (§5.3.1) [V].

### 4.5 Decision

**DAG-CBOR, strict, with the two rules above, readable JMAP property names as keys, CDDL as the schema, zstd-3
before sealing, `serde_ipld_dagcbor` as the encoder.** It is the only candidate that is self-describing (a
decrypted document can be read with any CBOR tool), canonical (it can be addressed by CID, vectored and
compared), standardised with a schema language, native to the owner's other projects (`drive-mind` already
signs DAG-CBOR commit streams; Kith uses the IPLD data model), and available in Rust, WASM, JavaScript, Go and
Python. Strongest alternative: Protocol Buffers, which loses on canonical bytes, on self-description and on
JMAP's open-ended maps; its 5% size advantage after compression does not pay for those.

### 4.6 The schema (CDDL, RFC 8610)

```cddl
; kin-doc v1: the parsed message document. Deterministic DAG-CBOR (section 4.4). Sealed with part key "doc".
; Integers are within +/-(2^53 - 1); no floats. Offsets are into the decrypted raw message.
kin-doc = {
  "v": 1,                          ; schema version; additive changes keep 1
  "parser": uint,                  ; build of the parser that produced it; lower than current => re-derive
  "blob": cid,                     ; tag 42: CID of the stored, sealed raw object (= Email.blobId)
  "size": uint,                    ; octets of the plaintext raw message (= Email.size)
  "receivedAt": int,               ; Unix milliseconds (= Email.receivedAt)
  ? "arrival": arrival,            ; absent for drafts, imports and client-sealed mail
  "root": part,                    ; the message's own part: its headers are the header section
  ? "headersOmitted": [* tstr],    ; lower-case field names left in raw only (section 4.7)
  ? "flags": uint,                 ; bit 0 8bit, 1 smtputf8, 2 bare CR/LF, 3 malformed MIME,
                                   ; 4 PGP/MIME, 5 S/MIME, 6 signed, 7 header section over 64 KiB
  ? "remote": { * tstr => any },   ; remote-content and tracker report, schema in tracking.md
  * tstr => any                    ; extension keys; readers ignore and keep what they do not know
}

part = {
  "headerStart": uint,             ; offset of this part's header section
  "headers": bstr,                 ; that header section exactly as stored, without the blank line
  "bodyStart": uint,               ; offset of the body
  "bodyEnd": uint,                 ; offset just past the body (encoded octets)
  "type": tstr,                    ; lower-case media type, e.g. "text/plain", "multipart/mixed"
  ? "charset": tstr,               ; text parts; lower case; "us-ascii" when absent and text/*
  ? "name": tstr,                  ; decoded filename (RFC 2231, RFC 2047), JMAP EmailBodyPart.name
  ? "disposition": tstr,           ; "inline" / "attachment" / other, lower case
  ? "cid": tstr,                   ; Content-ID without angle brackets
  ? "language": [+ tstr],
  ? "location": tstr,
  ? "encoding": 0..4,              ; transfer encoding: 0 none (7bit, 8bit, binary), 1 quoted-printable,
                                   ; 2 base64, 3 uuencode, 4 unknown (served undecoded)
  ? "size": uint,                  ; decoded octets (JMAP EmailBodyPart.size); leaf parts
  ? "sha256": bstr .size 32,       ; SHA-256 of the decoded octets; leaf parts
  ? "lines": uint,                 ; text parts
  ? "subParts": [+ part],          ; multipart/*: children in order
  ? "message": part,               ; message/rfc822 or message/global: the embedded message's root,
                                   ; offsets relative to the decoded body of this part
  * tstr => any
}

arrival = {
  "via": "smtp" / "lmtp" / "submission" / "internal" / "jmap" / "import",
  "at": int,                       ; Unix milliseconds of the final 250
  ? "mailFrom": tstr,              ; envelope sender; "" for the null reverse-path
  "rcpt": [+ rcpt],                ; this account's envelope recipients in this transaction
  ? "client": { ? "ip": bstr .size 4 / bstr .size 16, ? "helo": tstr, ? "tls": tstr },
  ? "auth": { ? "spf": verdict, ? "dkim": [* { "d": tstr, ? "s": tstr, "result": verdict }],
              ? "dmarc": verdict, ? "dmarcPolicy": tstr, ? "arc": verdict },
  ? "spam": { "score": int, "verdict": "ham" / "spam" / "unscanned", ? "rules": [* tstr] },
  ? "rules": [* tstr],             ; ingest rules that matched (ids, not text)
  * tstr => any
}
rcpt    = { "to": tstr, ? "original": tstr, ? "detail": tstr,
            ? "resolvedBy": "exact" / "alias" / "plus" / "alias-domain" / "catch-all" / "list" }
verdict = "pass" / "fail" / "softfail" / "neutral" / "none" / "temperror" / "permerror" / "policy"

; kin-sum v1: one list row. Deterministic DAG-CBOR, at most 1,007 bytes so that it fits the 1 KiB class.
kin-sum = {
  "v": 1,
  "from": [* addr],                ; at most 2
  ? "to": [* addr],                ; first 3 of To and Cc
  ? "recipients": uint,            ; total of To, Cc and Bcc
  ? "subject": tstr,               ; at most 200 octets, cut at a character boundary
  ? "sentAt": [int, int],          ; Date: Unix seconds and UTC offset in minutes
  ? "preview": tstr,               ; at most 256 characters
  ? "attachments": [* [tstr, tstr, uint]],  ; at most 6: name, media type, decoded size
  ? "auth": uint,                  ; packed: 2 bits each for DMARC, aligned DKIM, SPF, ARC
  ? "spam": int,                   ; score
  ? "listId": tstr,
  ? "remote": uint,                ; count of remote resources; detail in the document
  * tstr => any
}
addr = [tstr, tstr]                ; display name ("" if none), address
cid  = #6.42(bstr)                 ; CID with the 0x00 multibase prefix, as DAG-CBOR requires
```

Rules that go with the schema:

- The document is **written once**, by the producer of the raw message. For sealed accounts a client never
  uploads a replacement in version 1; clients that re-parse with a newer parser keep the result in their local
  cache. This stops a co-member of a shared mailbox from planting a document that disagrees with the raw bytes.
- `headers` of nested parts and of the root are byte-exact. Everything parsed (address lists, dates, decoded
  words) is derived, so a parser fix never needs a data migration.
- Readers MUST reject a document whose `blob` differs from the email's `blobId`, whose offsets run past `size`,
  or whose `v` they do not know; they MUST ignore unknown keys.
- The summary is a cache of the document for listing. A summary that disagrees with its document is rebuilt
  from the document, never the reverse.

### 4.7 Header trimming

ARC and DKIM fields are most of a modern header section and are almost never displayed. In the sample they are
2,158 of 4,005 bytes. Leaving `ARC-Seal`, `ARC-Message-Signature`, `ARC-Authentication-Results`,
`DKIM-Signature` (and the vendor variants such as `X-Google-DKIM-Signature`) to the raw message, and listing them
in `headersOmitted`, shrinks the compressed document from 2,807 to 1,814 bytes and the sealed one from 2,936 to
1,976 [M], which is 1,024 bytes per message in Postgres, about 1 GiB per million messages (§9.4). A request for
`headers` or for an omitted field costs one range read of the first chunk of the raw object (the header section
is at offset 0). Recommendation: trim by default; a deployment that offers IMAP to hosted accounts can keep full
headers because IMAP `FETCH BODY[HEADER]` is common.

### 4.8 Ten years of evolution

| Change | Mechanism |
|---|---|
| New optional field | Add a key. No version bump. Old readers ignore it (rule above); CDDL grows a `?` line |
| Parser improvement (charset table, broken MIME handling) | Bump `parser`. Hosted accounts: a background job re-derives documents oldest first. Sealed accounts: clients re-derive locally on open |
| Incompatible change | `v: 2` beside `v: 1`; both readers kept; no rewrite of stored documents. Never planned |
| New sealing suite or post-quantum keys | The `KINS` header's version and suite fields (e2ee.md §5.2); objects re-sealed only when next written |
| A different format altogether | Derivable from `raw`, which never changes |

Specification work, following the house style (`conventions.md` §3): a `docs/FORMAT.md` section for `kin-doc`
and `kin-sum`, the CDDL in `spec/kin-doc.cddl` checked in CI with the `cddl` crate (0.10.7, MIT, 2026-08-10
[V crates.io]), vectors in `spec/vectors/doc.json` with `must_fail` cases (unsorted keys, a float, an integer
above 2^53, an offset past `size`), and a Python reference built on `cbor2` 6.3.0 [V PyPI].

### 4.9 Cold archives

Arrow and Parquet are for column scans over many records, not for one message. Use them, through a DuckLake
catalogue in the same Postgres (§2.7), for the audit log and DMARC aggregate data once they leave their hot
partitions. Mail archives stay EML in the PDPA layout (§9.2).

---

## 5. Content addressing and the blob id

### 5.1 The hash: SHA-256, re-checked

| Criterion | SHA-256 | BLAKE3 |
|---|---|---|
| Speed on this machine, 1 thread | 2.49 GiB/s | 2.20 GiB/s [M via `scratch-versioning/exp/speed-results.txt`] |
| WebCrypto `digest()` | Yes [R] | No |
| S3 checksum algorithms | Yes (composite for multipart) [V §3.4] | No |
| JMAP `supportedDigestAlgorithms` must come from the HTTP Digest Algorithm registry | `sha-256` registered [R] | Not registered; RFC 9404 §2 [V `rfc/rfc9404.txt:165-170`] |
| Owner's projects | `drive-mind`: "sha2-256 (only hash accepted on import and verify)" [V `drive-mind/docs/design.md:84`]; Kith CIDs sha2-256 (`conventions.md` §4.1) | Only inside Kith's `skip_ratchet` dependency |

BLAKE3's real advantages (a built-in tree, multithreaded speed) are matched by the UnixFS tree for range
verification, and hashing is not the bottleneck at 2.5 GiB/s.

### 5.2 What is hashed when everything is sealed

| Identity | Computed over | Known to | Used for |
|---|---|---|---|
| **Blob id** (ciphertext CID) | The stored, sealed object bytes | Everyone allowed to see the blob, the server included | JMAP `blobId`; integrity checks by anyone without keys (scrubbing, backups, replicas); links in version DAGs and manifests; recognising identical ciphertext |
| **Plaintext digest** (`sha256` of each decoded part in `kin-doc`; a plaintext `dm-unixfs-1` CID in file-version metadata) | Decrypted content | Key holders only, inside sealed metadata | Verifying after decryption; JMAP `Blob/get` `digest:sha-256` answered by the SDK for sealed accounts; interoperation with `drive-mind`; publishing a public share to IPFS (the `dm share` pattern, `drive-mind/docs/design.md:309`) |

A reader checks in that order: the bytes it received hash to the blob id it asked for (no key needed), then the
AEAD tags and key commitment, then the plaintext digest. This is `drive-mind`'s rule for encrypted objects
("the `enc` header never contains the plaintext CID"; `ct_root_cid` over the payload, `design.md:14,188`) [V],
which `conventions.md` §4.2 also recommends.

Consequence to accept: the same plaintext has different blob ids under different content keys. RFC 8620 §6
allows this ("the server may hand back a different blobId for the same bytes", `jmap.md` §4.9).

### 5.3 The CID profile over stored bytes

`dm-unixfs-1`, unchanged [V `drive-mind/docs/design.md:79-93`]: CIDv1, base32 lower case, multihash sha2-256,
fixed 1,048,576-byte chunks, raw leaves never inlined, balanced layout with at most 1,024 links per node, dag-pb
stems with UnixFS `File{filesize, blocksizes}` and links-first field order.

| Object size | Blob id | Example |
|---|---|---|
| ≤ 1 MiB (almost all mail) | CIDv1 `raw` (0x55) of the bytes: the digest is plain SHA-256 | `bafkreigvc7h5jvgjarxeszqipkmyvi5q4775ce2xartm3nmqae3vql3txq` (59 characters) [M `tools/blobid.py`] |
| 1 MiB to 64 MiB (large mail, files) | dag-pb root over 1 MiB leaves of the object (one stem node up to 1 GiB) | `bafybei…`, 59 characters |
| > 64 MiB (files only) | The same tree over the concatenation of **segments**: each segment is exactly 64 MiB of the sealed stream (64 leaves), stored and PUT as its own object, so no S3 multipart upload is needed | Root computed from the stored leaf digests (2 KiB per segment) without re-reading any byte |

How the id is written, and the tree that verifies ranges:

| Option | Verdict |
|---|---|
| **CIDv1, base32 lower case** | Chosen. Names its codec (`raw` or `dag-pb`) and hash, so a reader knows whether it holds a single block or a tree; IPFS tools, CAR files and the owner's `drive-mind` read it; always starts with `b` |
| Raw multihash | Names the hash but not the codec, so a leaf and a tree root of the same digest length are indistinguishable |
| Plain hex SHA-256 | 64 characters, the algorithm implicit, and it starts with a digit 10 times in 16, which RFC 8620 §1.2 advises against for ids; cannot be composed from chunk hashes, so assembling a chunked upload means re-reading every byte |
| BLAKE3 verified streaming (Bao; `bao-tree` 0.17.0, 2026-10-22 [V crates.io], used by iroh) | Verifies any range down to small chunk groups with no stored tree, which is better than storing UnixFS stems; loses for the reasons of §5.1 (WebCrypto, S3 checksums, digest registry, the owner's profile) |

Port `drive-mind`'s golden table (12 cases from 0 bytes to about 1.1 GiB, agreed by two Kubo versions,
`conventions.md` §4.1) into `spec/vectors/` and make the Rust builder pass it. A verifier without keys can fetch
leaf *i* with a range request and check it alone; the server keeps leaf digests in `blob_segment` for that.

### 5.4 Object id and content id are different things

The bucket key uses a random 128-bit object id; the blob id is the content address. Reasons:

1. **Streaming.** SMTP `DATA` and uploads are written while they arrive; the content address is known only at the
   end. A random id lets the PUT start at once.
2. **No reuse race.** With content-derived keys, a garbage collector deleting key K can race an upload that
   believes K already exists. Random keys are never reused (rule 4 of §3.3).
3. **Shredding.** Destroying the key envelope and then the object is a two-step process on a name nobody else
   uses.
4. **A listing reveals nothing.** No content, address or account appears in a key (pvlt `FORMAT.md` §7) [V].

The cost is one primary-key lookup (`blob` by digest) per read, which access control needs anyway.

One correction to carry to `e2ee.md`: its keyed-deterministic content keys for files (§5.4 there: "The
same file sealed twice in the same ring and epoch gives the same ciphertext") also need a **derived object id**,
because the object id is inside the header and the header is the AEAD associated data. Proposed:
`object_id = HKDF-SHA-256(IKM = D, info = PREFIX ‖ "det-oid" ‖ 0x00 ‖ SHA-256(plaintext))[0..16]`. The bucket key
then repeats for repeated content in one ring and epoch; the intent-row protocol keeps that safe, because an
upload that finds the digest's row in state `deleting` waits until the row is gone before it writes.

### 5.5 The JMAP blobId grammar

```
blob-id   = cid-id / slice-id
cid-id    = "b" 58base32          ; multibase base32 lower case of CIDv1 bytes (raw or dag-pb, sha2-256)
slice-id  = "s" 1*base32          ; base32 lower case, no padding, of:
            cid-bytes             ;   36 bytes: 0x01, codec, 0x12 0x20, digest
            u8(n)                 ;   number of steps, 1 to 4
            n * ( uvarint(offset) uvarint(length) u8(encoding) )
encoding  = 0 none / 1 quoted-printable / 2 base64 / 3 uuencode
base32    = %x61-7A / %x32-37     ; a-z, 2-7
```

- Step 1 takes bytes [`offset`, `offset + length`) of the decrypted blob and undoes `encoding`; step *k* applies
  to the output of step *k* − 1. One step covers every part of an ordinary message; a second is needed for a part
  inside an attached message that was itself base64-encoded (Stalwart allows up to 8 nested containers for the
  same reason, `crates/types/src/blob.rs` [V]).
- The base CID is readable inside the slice id (`s` + `afkrei…`), so access control needs no lookup table.
  Example, the PDF of the sample message: `safkreigvc7h5jvgjarxeszqipkmyvi5q4775ce2xartm3nmqae3vql3txqa7xeicq2qawaq`
  (72 characters). Worst case with four steps and 2^34 offsets: 131 characters, inside JMAP's 255 [M].
- Ids start with a letter and use only `a-z2-7`, as RFC 8620 §1.2 advises.
- **Access**: a `cid-id` is visible to account A when a row of A references it or the caller uploaded it to A
  (RFC 8620 §6: unreferenced blobs are visible only to their uploader); a `slice-id` when its base CID is.
- **Serving a slice of a sealed account.** The server cannot decode, so it maps step 1 to whole ciphertext chunks:
  with chunk size C = 65,536 and the plaintext stream `u64(len) ‖ data`, chunks
  `i = ⌊(8 + offset) / C⌋ … j = ⌊(8 + offset + length − 1) / C⌋`, bytes `104 + i·(C + 16)` to
  `104 + (j + 1)·(C + 16) − 1`, returned with the first chunk index in a response header. The client decrypts,
  cuts and decodes. For the sample PDF that is chunks 0 to 3, bytes 104 to 262,311 [M `tools/blobid.py`].
- Hosted accounts get the standard behaviour: the server decrypts, cuts, decodes and serves the part with its
  media type.

### 5.6 Deduplication scope and its side channel

| Scope | What it saves | What it leaks | Verdict |
|---|---|---|---|
| Global, plaintext | Common attachments across all customers | "Does anyone on this service hold this file", by upload speed, by an instant "already uploaded", or by quota | No |
| Per tenant, plaintext | Attachments shared inside a company | The same question between colleagues; impossible for sealed accounts anyway | No |
| Per keyring, keyed-deterministic (files, e2ee D16) | The same file saved twice in one shared folder; stable ids for versions | Equality of two objects to the server and to ring members, who can read them anyway | **Yes, files only** |
| Identical sealed bytes, per tenant | Retries, `Blob/copy`, `Email/copy` within the tenant, internal mail that reuses the sender's sealed blobs (e2ee.md §6.2) | Nothing new | **Yes, always** |
| One SMTP transaction, several local recipients | One copy of an announcement to 2,000 staff | Nothing new to the server | Version 2 option (§10.5) |

Quota charges every account the full sealed size of what it references, whatever was shared, so quota never
reveals deduplication.

### 5.7 Large files and history-friendly chunking

- Version 1: a file version of up to 64 MiB is one sealed stream object (1 MiB `KINS` chunks, e2ee.md §5.3);
  a larger one is the same stream cut into 64 MiB segments (§5.3), each a separate, resumable PUT.
- For version history (R17) a file can instead be a **manifest** (DAG-CBOR, sealed) of separately sealed
  chunks, so that versions share unchanged chunks. The versioning agent measured that fixed 1 MiB chunks re-store
  90.6% of a 64 MiB file after a 5 KB insertion and 100% after a one-byte prepend, against 0.97% and 0.59% for
  FastCDC with 64 KiB / 256 KiB / 1 MiB bounds [M via `scratch-versioning/exp/dedup-results.txt`]. The choice
  belongs to `versioning.md`.
- If content-defined chunks are adopted, storage must **pack** them: 1 GiB in 256 KiB chunks is 4,096 PUTs,
  $0.020 on S3 Standard, close to a month of storing that gigabyte; in 16 MiB packs it is 64 PUTs, $0.0003 [E].
  The `blob` locator already holds `(object_id, obj_offset, obj_length)`, so a pack needs no schema change; a pack
  is rewritten when less than half of it is live.

---

## 6. "The folder is the address it came into"

### 6.1 At the object-store level: no

The key layout `tenant/account/address/...` fails three ways: an email is in several mailboxes and moves between
them, and S3 has no rename; the address would be readable by anyone who can list the bucket or read its access
logs; and a hot address concentrates requests on one prefix. Amazon SES works this way only because it has no
database and one receipt rule per prefix (§2.6). Keys stay opaque (§5.4). The only place an address-shaped
path appears is an export (§6.5) and, in a serverless deployment, SES's transient staging prefix (§10.7).

### 6.2 At the delivery level: the envelope recipient, kept for ever

The envelope recipient is the only reliable signal (headers lie about Bcc and lists). It is kept three times:
readable in `email_content.delivered_to` (the account's own address, which e2ee.md §6.9 judges cheap to leave
readable); sealed in `kin-doc.arrival.rcpt` with the address as received, the detail part and how it was
resolved; and as a `Delivered-To` field (RFC 9228) at the top of the raw message, which gives third-party clients
standard access through `header:Delivered-To` (`jmap.md` §9.3).

### 6.3 At the JMAP level: address mailboxes beside Inbox

The model is ordinary RFC 8621 (labels, one `inbox`-role mailbox, extra mailboxes), so standard JMAP clients
work on hosted accounts as they are, and on sealed accounts through the SDK's local bridge (e2ee D11, D12), which
shows them the same mailboxes.

| Case | Rule [A] |
|---|---|
| Creation | When an administrator provisions an address or alias, the server creates its **address mailbox**: name = the address, `parentId` = the account's server-managed "Addresses" mailbox, `role` null, vendor property `deliveryAddress`, `myRights.mayRename` and `mayDelete` false. Never created by an incoming message |
| Every delivery | Member of Inbox **and** of the address mailbox (labels: `maxMailboxesPerEmail: null`, `jmap.md` D7), plus whatever ingest rules add. Setting per address `alsoInbox` (default true); false gives the owner's literal idea, with a warning that third-party clients find new mail only through the `inbox` role |
| Spam | Junk only, not the address mailbox; "spam sent to sales@" is a filter on `deliveredTo` |
| Plus addressing | `user+tag@` resolves to `user@` (`mail.md` R5 step 2) and lands in that address mailbox; the tag is kept in `arrival.rcpt.detail`. A mailbox is **never** created from a tag (anyone could create mailboxes by sending mail). Optional rule: file into an existing mailbox whose name equals the tag (Fastmail's behaviour [R]) |
| Aliases | Each alias is an address with its own mailbox by default; per alias: own, share the primary's, or none |
| Catch-all | One mailbox "*@domain" for the whole catch-all; the address as received is in the arrival record (e2ee.md §6.9 agrees) |
| Several of the user's addresses in one transaction | One email per account, members of each matching address mailbox; `deliveredTo` = the first RCPT; all RCPTs in `arrival.rcpt` |
| The same message by two routes (direct and through a list) | Two emails in one thread; no merge |
| Bcc | The address mailbox follows the RCPT; the address appears in no header; in a shared account each copy carries only its own recipient |
| Mailing lists | The RCPT is the subscribed address, so the copy lands in that address mailbox; filing by `List-Id` is an ingest rule; `sum.listId` keeps it for display |
| Sent mail | Per identity, "also file sent mail in this address's mailbox" (default on), so an address mailbox holds both directions of its conversations |
| Shared addresses (team@) | Delivered once to the shared account, which has its own Inbox and address mailbox, not to every member |
| Address removed | Its mailbox becomes an ordinary mailbox (`deliveryAddress` null); mail stays |

### 6.4 In the interface

The web client shows an **Addresses** group in the sidebar with unread counts per address, above or below the
ordinary folders; the unified Inbox stays. Replying picks the identity whose address is `deliveredTo`, so mail
that came in to `sales@` is answered from `sales@` without the user choosing. Search and filters offer
"to address". This matches what `client.md` asks for ("the folder tree should be able to group mailboxes by
recipient address and domain").

### 6.5 In an export

The PDPA layout (`draft-ietf-mailmaint-pdparchive-03`: `archive.json`, `mail/<folder>/folder.json`, `m1.eml`…)
puts each mailbox in a directory, so address mailboxes export as `mail/Addresses/sales@acme.test/`: there the
folder literally is the address (§9.2).

---

## 7. Postgres schema design for JMAP

The table list with columns and indexes is in §10.1. This section gives the reasons.

### 7.1 Ids

| Object | Inside Postgres | JMAP string | Allocated by |
|---|---|---|---|
| Tenant | `tenant.no int` (4 bytes in every key) and `tenant.id uuid` (UUIDv7, public) | not exposed by JMAP | admin path (a sequence is fine there) |
| Account | `account.no bigint` and `account.id uuid` (UUIDv7) | `a` + base32 of the 16 bytes (27 characters) | admin path |
| Email | `bigint` = `receivedAt` in µs since 1970; on a collision in the same account, +1 µs until free | `m` + 13 base32 characters (14) | the delivery transaction, under the account row lock |
| Thread | `bigint` = id of the email that started it | `t` + 13 | same |
| Mailbox | `int` from `account.next_no` | `f` + base32 | same |
| Every other per-account object (identities, submissions, file nodes and versions, events, cards, tasks, notes, mailbox ids) | `bigint` from `account.next_no` | type letter + base32 | same |
| Stored object | 16 random bytes | never exposed | the writer |
| Blob | the CID (§5) | the CID or slice string | content |

- **`receivedAt` as the id** gives "id order is `receivedAt` order", so `(tenant_no, account_no, mailbox_id,
  email_id)` is both the membership key and the default sort, and thread `emailIds` ordering (by `receivedAt`,
  ties by id, `jmap.md` §5.3) is the primary-key order. Cyrus's compact ids encode the nanosecond internal date
  for the same reason (`imap/jmap_util.c:1411-1429`) [V]. Imports with old dates simply insert in the past. The
  value is readable metadata anyway.
- `jmap.md` D15 suggests a time-descending component so that "index order approximates newest-first". That
  advice is for key-value stores that scan forwards only; a Postgres B-tree scans backwards at the same cost, so
  the stored order stays ascending and the string stays opaque.
- **No sequences on hot paths.** RDS Proxy pins a connection for "Manipulating sequences using functions such as
  `nextval` and `setval`" [V via `scratch-hosting/agent-db/text/rds-proxy-pinning.txt`]. The account row is
  locked by every write anyway (§7.2), so a counter in it is free.
- Destroyed emails keep their id while their history is retained, because the Object History draft restores an
  object under "the id of the destroyed object" [V `rfc/draft-ietf-jmap-object-history-04.txt:845`]. A
  destroyed email therefore stays in `email` with `destroyed_at` set until it is purged (§7.8), so the
  collision check sees it.

### 7.2 Modification sequences, state strings and the change log

- Every write transaction for an account starts with
  `UPDATE account SET modseq = modseq + 1, next_no = …, state_modseq[t] = …, state_at[t] = clock_timestamp() …
  WHERE tenant_no = $1 AND no = $2 RETURNING modseq`. The row lock serialises writers **per account**, so modseq
  order equals commit order for that account: a client that has seen modseq 100 can never later meet a change
  numbered 100 or less. A global sequence would not give that, because sequence values are taken before commit.
- **State string** for type *T*: base32(`u16 epoch ‖ u64 state_modseq[T] ‖ u32 minutes(state_at[T])`). It
  is a function of the account's state, so equal states give equal strings (RFC 8620 §1.2.2 needs that). The
  epoch is bumped by any restore, import or move of the account (§9.1), which turns every older state into
  `cannotCalculateChanges`.
- **`change_log`** (§10.1): one row per changed object per transaction: `(tenant_no, account_no, modseq, type,
  obj, op, aux, at)`, `op` ∈ created, updated, destroyed, member-added, member-removed (`aux` = mailbox id).
  Range-partitioned by month on `at`, kept **90 days** by default (a laptop offline for a month must not need a
  full resync, R16; Gmail guarantees about a week of history [V §2.4]; `jmap.md` D11 asks for at least 30).
- **`Foo/changes(sinceState)`**: epoch differs → `cannotCalculateChanges`; `sinceState` equals the current state
  → empty; its time is older than the oldest retained partition → `cannotCalculateChanges`; otherwise one index
  range scan on `(tenant_no, account_no, type, modseq)`, grouped per object (created-then-destroyed is dropped,
  created-then-updated is `created`), cut at `maxChanges` with `hasMoreChanges` and an intermediate state.
- **Mailboxes need no log rows for counters.** An account has tens of mailboxes, so `Mailbox/changes` reads the
  `mailbox` table directly: `modseq` (any change) and `nc_modseq` (any change other than the four counts) give
  `updatedProperties` exactly as RFC 8621 §2.2 and the jmap.io guide describe (`jmap.md` §5.2). Destroyed
  mailboxes leave a tombstone row. This removes about two log rows per delivery.

### 7.3 Threads

The jmap.io guide's design (`jmap.md` §5.3): for each id in `Message-ID`, `In-Reply-To` and the last 20 of
`References`, look up `ref = HMAC-SHA-256(BIK_account, PREFIX ‖ "thread" ‖ 0x00 ‖ lp(message-id) ‖
lp(normalised subject))[0..16]` in `thread_ref`; reuse the first thread found, otherwise start one; insert
every ref with `last_seen`. The HMAC under a per-account blind-index key held outside the database is `e2ee.md`'s
§6.4 design extended with the subject, so a database leak shows only equalities. Sealed accounts: the
ingest server computes refs in memory; for client-composed mail the client sends the Message-ID and the thread
it replies in (e2ee.md §6.4). Thread ids are immutable and threads are never merged (RFC 8621 needs destroy
and re-create to merge, `jmap.md` §5.3). `thread_ref` rows not seen for a year are deleted.

### 7.4 Membership, keywords and counters

- `email_mailbox(tenant_no, account_no, mailbox_id, email_id, thread_id, flags)` is the authoritative
  many-to-many table and the listing index. `flags` copies `email.flags` so that "unread in this mailbox" is a
  partial index (`WHERE flags & 1 = 0`), at the price of updating one to three membership rows per flag change.
  Cyrus keeps flags in each mailbox's index record for the same reason [R].
- Registered keywords are bits of `email.flags bigint`: 0 `$seen`, 1 `$flagged`, 2 `$answered`, 3 `$draft`,
  4 `$forwarded`, 5 `$junk`, 6 `$notjunk`, 7 `$phishing`, 8 `$important`, 9 `$hasattachment`,
  10 `$hasnoattachment`, 11 `$muted`, 12 `$followed`, 13 `$mdnsent`, 14 `$canunsubscribe`, 15 `$unsubscribed`,
  16 `$new`, 17 `$memo`, 18 `$hasmemo`, 19 `$autosent`, 20 `$istrusted`, 21 to 23 `$mailflagbit0` to `2`,
  24 `$maskedemail`, 25 `$notify`, 26 `$submitpending`, 27 `$submitted`, 28 `$imported` (registry as listed in
  `jmap.md` §5.4). Anything else goes in `email.kw text[]`, lower-cased, as JMAP returns keywords.
- Counters live in the `mailbox` row and change in the same transaction: `total_emails`, `unread_emails`,
  `total_threads`, `unread_threads`. `unreadThreads` has RFC 8621's trash rule (`jmap.md` §5.2), so the thread
  row keeps `n_unread` counting only non-trash emails, and `thread_mailbox(…, mailbox_id, thread_id,
  newest_email_id, n_emails)` records per mailbox how many of the thread's emails it holds. A thread entering a
  mailbox (`n_emails` 0 → 1) adds to `total_threads`, and to `unread_threads` if `thread.n_unread > 0`; a
  thread's `n_unread` crossing zero updates `unread_threads` of each mailbox it is in (a handful).
- Counters drift only through bugs, so a nightly job recounts a sample and a command recounts an account.

### 7.5 `Email/query` and `Email/queryChanges`

| Query shape | Served by | Notes |
|---|---|---|
| `inMailbox`, sort `receivedAt` descending | `email_mailbox` primary key, scanned backwards | The common case; `calculateTotal` from the mailbox counters |
| + `collapseThreads` | `thread_mailbox (tenant_no, account_no, mailbox_id, newest_email_id)` backwards | One row per thread per mailbox |
| + `notKeyword: $seen` | Partial index on `email_mailbox` `WHERE flags & 1 = 0` | |
| `hasKeyword: $flagged` over all mail | Partial index on `email (tenant_no, account_no, id) WHERE flags & 2 <> 0` | The jmap.io "virtual mailbox" (`jmap.md` §9.5) |
| `inMailboxOtherThan` [Trash, Junk] | `email` primary key backwards with `NOT EXISTS` on those memberships | "All mail" |
| `before`, `after` | id range | Free, because the id is the time |
| `minSize`, `maxSize`, sort `size` | Optional index `(tenant_no, account_no, size)` | Rare |
| Thread keyword filters for `$seen` and `$flagged` | `thread.n_unread`, `thread.n_flagged` | Other keywords take the slow path |
| Sealed accounts: `text`, `from`, `to`, `cc`, `bcc`, `subject`, `body`, `header`; sort by `from`, `to`, `subject`, `sentAt` | Refused with `unsupportedFilter` or `unsupportedSort` | Answered by the client SDK from its local index (e2ee D11, D13) |
| Hosted accounts: the same | `email_index` B-trees and `email_fts` | §7.9 |

`queryChanges`: `mailboxIds` and `keywords` are mutable, so `upToId` cannot be used to stop early (RFC 8620 §5.6
[V `rfc/rfc8620.txt:2717-2760`]). The server reads `change_log` since the old state, puts every email whose
membership in the filtered mailbox or whose relevant keywords changed, or that was destroyed, into `removed`
(RFC 8620 allows extra ids there), and puts those that match now into `added` with their index, counted with an
index-only scan of newer rows in the same mailbox. More than `maxChanges` gives `tooManyChanges`.

### 7.6 Partitioning, row-level security, and rules for poolers and serverless hosts

**Partitioning.** `change_log`, `audit_event` and `doc_record` are range-partitioned by month, so retention is a
`DROP` of a partition, not a `DELETE`. The per-account tables are **not partitioned in version 1**; every primary
key starts with `(tenant_no, account_no)`, which keeps two later paths open: native hash partitioning by
`account_no`, or distribution by `account_no` across nodes (Citus-style), since every unique key contains it.
Strongest alternative: hash-partition from day one. It loses for the small deployments that come first: sixteen
copies of every index and its statistics, longer migrations, and planning overhead, against no benefit below a
few hundred million rows.

**Row-level security.** Every table that holds tenant data carries `tenant_no`, has `ENABLE` and `FORCE ROW LEVEL
SECURITY`, and one policy `USING (tenant_no = current_setting('kin.tenant_no')::int) WITH CHECK (same)`. The
application role is not the owner and has no `BYPASSRLS`; a separate maintenance role with `BYPASSRLS` runs
garbage collection, sweeps and migrations. Two lookups happen before the tenant is known, address routing at `RCPT` and principal-to-account at sign-in; both go through `SECURITY DEFINER` functions that return ids only. Each unit of work is `BEGIN; SET LOCAL kin.tenant_no = 42; …; COMMIT;`
The number is formatted by Rust as an integer, because `SET` takes no bind parameter; `current_setting` without
`missing_ok` raises when the setting is absent, so a forgotten `SET` fails closed. Authorisation proper stays with
Kith: one Cedar decision per container per method call and SQL filters for rows (`kith.md` decisions 6 and 7);
RLS is the backstop against a missing tenant predicate, not the permission model.

**Rules that keep every hosting mode open (R20, R21)**, each checked against a primary source:

| Rule | Why |
|---|---|
| Only transaction-scoped state: `SET LOCAL` inside `BEGIN`, never `SET` or `set_config(…, true)` | RDS Proxy: "RDS Proxy does not pin connections when you use `SET LOCAL` inside an explicit transaction block … This exemption does not apply to `set_config(name, value, true)`, which does cause pinning" [V via `scratch-hosting/agent-db/text/rds-proxy-pinning.txt`]. PgBouncer transaction pooling: `SET/RESET` "Never" [V via `scratch-realtime/dl/pgbouncer-features.html`] |
| No `LISTEN` in request handlers; one dedicated session connection per long-lived process for hints (§7.10) | PgBouncer: `LISTEN` "Never" in transaction pooling; RDS Proxy pins on "Listening on a notification channel" [V same sources] |
| No advisory locks, no SQL `PREPARE`/`EXECUTE`, no temporary tables, no `WITH HOLD` cursors, no `nextval` | All pin RDS Proxy or break PgBouncer transaction pooling [V same sources]. Row locks, protocol-level prepared statements (PgBouncer supports them with `max_prepared_statements` [V]), CTEs and account counters replace them |
| Statements under 16 KB of text: bulk writes bind arrays and use `unnest` | "Any statement with a text size greater than 16 KB causes the proxy to pin the session" [V same source] |
| Short transactions, no user think time inside one | Serverless databases and poolers reclaim idle connections; the account row lock must be brief |

Aurora DSQL is not a target: it has no triggers, decides conflicts optimistically at commit (so the per-account
counter row would make concurrent writes retry), and caps a transaction at 3,000 modified rows and 10 MiB [V via
`scratch-hosting/agent-db/text/dsql-unsupported.txt`, `dsql-quotas.txt`]. Plain PostgreSQL, Aurora PostgreSQL,
Neon, Azure Flexible Server and DigitalOcean managed Postgres all fit.

### 7.7 Quotas

RFC 9425 `Quota` objects with resource types `count` and `octets` at account, domain and global scope
(`jmap.md` D1). The account's usage is two columns of the `account` row, changed in the same transaction as the
references, with the check in the statement (`… SET used_octets = used_octets + $n WHERE … AND used_octets + $n <=
limit_octets`). Charged: the **sealed bytes** an account references (`email_content.sealed_size`: raw plus document; file
versions; retained history), because the server can verify them even for client-written objects whose plaintext
size it cannot check (e2ee.md §7.4 and §7.3, Quota row); they exceed the plaintext by the padding, at most about
12%. Not charged: summaries, derived thumbnails, deduplication savings. Unreferenced uploads count against a separate per-user quota, as RFC 8620 §6 advises [V
`jmap.md` §4.9]. Tenant and domain limits are enforced from a rollup refreshed every few minutes, because one
row per tenant updated by every delivery in a 10,000-user organisation would serialise them. SMTP checks the
account quota at `RCPT` (`mail.md` R9).

### 7.8 Soft delete, undo and version history (R17)

| Kind | What "delete" does | History | Restore |
|---|---|---|---|
| Email | UI delete = move to Trash (a membership change). Trash empties after 30 days (setting). `Email/set destroy` keeps the `email` row with `destroyed_at` and `final_mailboxes`, deletes memberships, keeps the blob reference | Destroyed emails retained `maxHistoryDuration` (default 30 days; legal hold: unlimited) | JMAP Object History (`draft-ietf-jmap-object-history-04`, `includeDestroyed`, `Foo/set` `restore`): same id, same thread [V lines 845-861] |
| Mailbox, contact card, event, task, note, rule | Destroy | `record_version` keeps each replaced or destroyed version (copy-on-write of the sealed bytes, no decryption), with `version` = modseq and `replaced` time; rapid updates by one principal within 10 minutes collapse into one version, which the draft allows ("rapid successive updates may be collapsed into a single version") [V line 408] | `includeReplaced`, `includeDestroyed`, `restore` |
| File | Move to Trash; destroy keeps versions | `file_version` rows are immutable and carry `parents bigint[]`: a **DAG**, like git commits. `FileNode.blobId` is the head's blob. A version holds a reference count on its blob or manifest | Restore a version = write a new version whose content is the old blob (a forward edit, `collab.md` §8.4) |
| Collaborative document | As a file | Signed snapshot DAG (`collab.md` D16, §8.4) | Forward edit |

Offline edits (R16) create forks, not failures: a file version whose parent is not the current head becomes a
second head and the node is marked `conflict`; a client that can read both merges them and writes a version with
two parents. The JMAP surface keeps the FileNode draft's conditional write (the `blobId` is the entity tag,
§5.1 of the draft [V `rfc/draft-ietf-jmap-filenode-22.txt:1481-1500`]) for clients that want "fail if changed",
and a vendor property `parentVersionId` for clients that want "record a fork". The versions form a Merkle DAG
over ciphertext CIDs, signed by device keys, which is the git shape without git (decision 20; `versioning.md` owns
the details). Per the draft, a retained version's blob "MUST be downloadable for as long as the server returns
that version", while it "does not count as a reference" for JMAP's own garbage-collection rules [V lines 430-432]; the reference count held by the version gives exactly that.

Undo in the interface is the client's inverse operation (`client.md` §3.6); undo send is EmailSubmission's
`undoStatus` (`jmap.md` §9.8). Neither needs storage support.

### 7.9 Full-text search

- **Sealed accounts:** no index on the server. Text filters are refused; the SDK searches SQLite FTS5 on the
  device, optionally seeded from sealed index segments other devices published (e2ee D13).
- **Hosted accounts:** `email_fts(tenant_no, account_no, email_id, lang, tsv tsvector)` with a GIN index on
  `(account_no, tsv)`, which needs `btree_gin`, a trusted contrib extension that a database owner can create on
  managed services (PostgreSQL 13 and later [R]). Tokens are produced in Rust (language detection, per-language
  stemming, CJK segmentation, NFKC, case folding, diacritic removal) and stored with `array_to_tsvector(text[])`
  [R]; queries are tokenised by the same code and run as `tsquery` under the `simple` configuration. This gives
  multilingual search without server dictionaries or extensions such as PGroonga, which managed services often
  lack. Text per message is capped at 256 KiB (Stalwart truncates at 650 KB for its Postgres search, §2.1).
  Indexing runs after the `250` from a job table. Attachment text (PDF, DOCX) is a version-2 job in a sandboxed
  worker. `SearchSnippet/get` decrypts the document and body on demand. Size: about 3 to 5 KB per message [E].
- **Version 2:** one Tantivy index per hosted account (`tantivy` 0.27.0, MIT, 2026-10-17 [V crates.io]) whose
  segments are sealed objects with a local cache, in Fastmail's two tiers (a small hot index for new mail,
  compacted into a cold one) [V §2.2].
- When an account leaves hosted mode, its `email_index` and `email_fts` rows are deleted in the same operation
  that removes the host agent from the keyring.

### 7.10 Push fan-out: change log plus hints (R18, R20)

1. The truth is `account.modseq` and `change_log`. Nothing else needs to be durable.
2. After commit, the request handler passes `(tenant_no, account_no, modseq, changed types)` to its process's
   **notifier** over an in-memory channel. Never inside the transaction.
3. The notifier coalesces per account for about 50 ms, delivers to the process's own EventSource, WebSocket and
   relay subscribers, triggers Web Push, and publishes one batch to the **backplane**. Default backplane:
   `NOTIFY` of a packed batch (payloads are limited to under 8,000 bytes [R]) in its own short transaction, a few
   times a second at most. Adapters: AMQP, SNS to SQS, NATS, Redis (R18).
4. Why not `NOTIFY` in the write transaction: `PreCommit_Notify` takes `LockSharedObject(DatabaseRelationId,
   InvalidOid, 0, AccessExclusiveLock)`, a lock "that we hold till after commit", on "database 0", so every
   notifying commit in the instance is serialised [V via `scratch-realtime/dl/pg-async-master.c:1278-1295`].
   Recall.ai traced outages under many concurrent writers to exactly this lock [V via
   `scratch-realtime/dl/recall-notify.txt:94-142`]. The 2026 rework (commit 282b1cde, 2026-01-15) reduces
   needless wake-ups of listeners but keeps the lock [V via `scratch-realtime/dl/pg-commit-282b1cde.patch` and the
   master source].
5. Each long-lived process holds one session connection, outside the transaction pooler, that `LISTEN`s.
   Serverless functions do not listen: they rely on the bus adapter, or poll `account.modseq` (an index-only
   read per subscribed account) as the safety net every client also has.
6. Hints may be lost; clients resynchronise with `/changes` on reconnect, and an EventSource `Last-Event-ID`
   that encodes the states (`jmap.md` §4.10) is answered from the `account` row.

Strongest alternative: logical replication or `wal2json` to a relay. Durable and ordered, but a stalled consumer
retains WAL without bound, and the relay needs a replication slot that managed and serverless Postgres offerings
restrict. The change log already gives durability; hints only need to be fast.

### 7.11 The other applications

| App | Tables | Notes |
|---|---|---|
| Files (R5) | `file_node` (tree, readable shape, sealed names with the blind `name_tag` of `e2ee.md` §7.3 for sibling uniqueness), `file_version` (DAG), `node_ancestor` (closure table, `kith.md` decision 6), `share` rows (`kith.md` §4.2) | Content as blobs; segments and manifests per §5.7 |
| Calendar, contacts, tasks, notes (R6) | `record(tenant_no, account_no, type, collection_id, id, sealed bytea, uid_tag, t_start, t_end, modseq …)` and `collection` | `t_start`, `t_end` only for calendars whose times are readable by choice (rooms, resources; `e2ee.md` D22 seals event times by default); otherwise null |
| Collaborative documents (R13) | `doc_head`, `doc_record`, `doc_snapshot` as `collab.md` §8.1 | `doc_record` partitioned by month; records covered by a snapshot deleted after 30 days unless pinned (`collab.md` §4.3.5) |
| App manifests (R15) | `app_install(tenant_no, app_id, manifest_cid, enabled, settings)` | Manifests and static bundles are **unsealed** public blobs; a CID's SHA-256 digest is also the Subresource Integrity hash (`sha256-` + base64 of the same 32 bytes), so a bundle is pinned by the same id it is stored under |
| GraphQL (R19) | None | One type registry (type code, JMAP name, GraphQL name) shared with the change log; sealed fields are returned as bytes |
| Kith integration (R9) | `principal`, `tenant_member`, `team`, `team_member`, `share`, `address` (`kith.md` §4.2) | `address` maps an address to its account and to its address mailbox (§6) |

---

## 8. Encryption at rest and tenant isolation

### 8.1 One sealed format, three reader lists

`e2ee.md` decides the cryptography (D1, D2, D5): every object is sealed under its own content key; the key is
wrapped to a keyring whose readers are listed in signed epoch records; "sealed", "organisation can read" and
"hosted" are reader lists over the same bytes. Storage follows that exactly. What changes per mode is only what
the server may derive:

| Mode | Readers of the account ring | Server may hold in clear | Server-derived data |
|---|---|---|---|
| Sealed (default, owner-confirmed) | Owner devices, recovery kit | Readable metadata (RFC 8621 §4.1.1), `delivered_to`, blind HMACs | None; clients build indexes, previews, thumbnails |
| Organisation reader | + compliance agent from epoch *n* (e2ee D9) | Same | The organisation's agent builds what it needs on its own systems |
| Hosted | + the deployment's host agent | Same, plus decrypted content in memory | `email_index`, `email_fts`, thumbnails, snippets |

### 8.2 What the owner's vault contributes

`e2ee.md`'s `KINS` format (§5 there) is `pvlt-format` generalised. Read in `pvlt:docs/FORMAT.md` and
`DECISIONS.md` today [V]:

| `pvlt` element | Kin use |
|---|---|
| §2 suites: XChaCha20-Poly1305 by default, AES-256-GCM for browsers through WebCrypto | Same (e2ee.md §5.2) |
| §3 a fresh HKDF-derived key and a stored key commitment per sealed unit, so random-nonce limits never apply | Same |
| §4 the 104-byte header; `object_id` is random and is also the bucket key | Same offsets with `domain_id` → `ring_id`; derived object ids for keyed-deterministic file content (§5.4) |
| §4.1 small objects padded to `256 · 4^k` classes | Summaries (1 KiB), records, key material |
| §4.2 STREAM chunks with Padmé padding | Raw messages (64 KiB chunks), documents, files (1 MiB chunks) |
| §5 107-byte wrapped keys whose context is rebuilt from the row and never stored | Client-sealed content keys, host keys |
| §5 shredding = overwriting a wrap with zeros, reported as `shredded` | Destroying an email or an account |
| §6 blind identifiers (HMAC under a separate key) | Thread refs, the SMTP duplicate guard, file-name uniqueness |
| §7 bucket layout and staging keys for direct uploads | Same |
| §8 hash-chained, signed logs (RFC 8785 JSON, Ed25519) with checkpoints every 60 s or 1,000 entries | The audit log and the destroy ledger (§9.1) |
| §9 backups as an `age`-encrypted JSON Lines stream with a SHA-256 trailer, signed; restore replays the shred ledger | Logical exports of key tables; the replay idea for restores |
| `DECISIONS.md`: insecure conveniences behind one `dev-insecure` feature the release image never enables; production gates | Same for the Kin image |

New beside `pvlt`: HPKE-sealed content keys (95 bytes) so the ingest server can seal to an account without holding
its ring key (e2ee.md §5.6); part keys derived from one content key (`raw`, `doc`, `sum`, e2ee.md §5.4); the
recovery footer (§8.5).

### 8.3 Where the sealed parts live, and one disagreement

`e2ee.md` §6.1 step 9 writes `raw`, `doc` and `sum` as sealed objects "to the bucket", and its §7.4 gives `doc` a blob id of its own and returns the summary inline. This report keeps
`raw` in the bucket and puts `doc` and `sum` in Postgres:

| | All three in the bucket | `doc` and `sum` in Postgres |
|---|---|---|
| PUTs per inbound message | 3 | 1 |
| Mailbox listing of 50 rows | 50 object GETs (or a client cache) | 1 query |
| Opening a message | GET `doc`, then a range GET of `raw` | `doc` arrives with `Email/get`; one range GET of `raw` |
| Monthly cost, mailbox of §3.6 | about $0.03 of extra PUTs | about $0.01 of Postgres storage |
| Postgres size per million messages | about 3 to 4 GiB less | 4.6 to 5.6 GiB (§9.4) |

The confidentiality is identical: both parts are sealed under keys derived from the same content key, and a
database leak yields ciphertext. Strongest counter-argument: Postgres storage and backups grow. At $0.115 per
GB-month the growth costs less than the PUTs it saves, and the listing latency decides it anyway.

### 8.4 Key material in Postgres

| What | Where | Size |
|---|---|---|
| Content key of inbound mail, HPKE-sealed to the account ring's epoch inbound key | `email_content.key_env` with `ring_id`, `lineage`, `epoch` | 95 B (X25519), 1,183 B with X-Wing later (e2ee.md §5.6) |
| Content key wrapped to other rings (a shared mailbox the email was filed into), or client-sealed (symmetric wrap) | `cek_wrap(tenant_no, account_no, obj_type, obj_id, ring_id, lineage, epoch, kind, env)` | 107 B |
| Content key of a file version | `cek_wrap` row (`obj_type` file version) under the ring of the folder that holds it; the folder ring is a Kith skip-ratchet `GroupKeyring` whose temporal key is sealed to each member (`e2ee.md` §4.3, §9.1); sharing a folder that has no ring of its own splits one off and re-wraps its files' keys, never their content | 107 B per file version |
| Epoch records, key shares, history links | The tables behind `e2ee.md`'s `Ring`, `EpochRecord` and `KeyShare` types (§7.3 there), append-only, signed, chained | e2ee.md §5.7 |
| Host keys, blind-index keys, the deployment recovery key | Wrapped under a root held by a KMS or an unseal ceremony, as `pvlt` does | 107 B each |

Filing an email into a mailbox with its own ring needs a new wrap in `cek_wrap`, which in a sealed account only a
client can make; `Email/set` therefore accepts a wrap with the `mailboxIds` change and refuses the change without
one. The lazy re-wrap sweep after a revocation (e2ee.md §4.5) rewrites `cek_wrap` rows, never content.

### 8.5 The recovery footer (proposal; needs the e2ee report's agreement)

Problem: the only copy of an inbound message's key envelope is a Postgres row. If Postgres is restored to an
earlier time T, or fails over to an asynchronous replica that missed the last commits, mail that was already
acknowledged with `250` exists in the bucket but nobody can open it, and the server cannot re-derive anything
because it cannot read it.

Fix: objects the server seals end with a footer, after the last STREAM chunk, read the way `drive-mind`'s `enc`
objects carry theirs (`design.md:188`) [V]:

```
object = header(104) ‖ C_0 ‖ … ‖ C_{n-1} ‖ footer ‖ u32(len(footer)) ‖ "KINF"
footer = a KINS small object (kind 0x01) sealed under the deployment recovery key DRK, label "footer";
         its ring_id field carries the DRK id. Value, deterministic DAG-CBOR with one-letter keys so that it
         fits the 256-byte class (about 210 bytes):
         { "v": 1, "t": bstr .size 16,  ; tenant id        "a": bstr .size 16,  ; account id
           "e": uint,  ; email id        "r": int,  ; receivedAt, ms   "m": [* uint],  ; mailbox ids
           "h": uint,  ; thread id       "g": bstr .size 16,  ; ring id   "l": uint,  ; lineage
           "p": uint,  ; epoch           "k": bstr }  ; the 95-byte HPKE envelope of section 8.4
```

- About 376 bytes plus 8 (the 256-byte class), 0.5% of a 75 KiB message.
- Readers take the payload length from `blob.footer_len`; the server never sends the footer to clients, so a
  shared or forwarded object cannot leak another recipient's account. Version 1 stores one object per recipient
  (§10.5), so a footer names one account anyway.
- A bucket reader without the DRK learns nothing; an operator with the DRK learns what Postgres already holds in
  clear (account, id, time, mailboxes). The content key stays sealed to the user's epoch key.
- Recovery (§9.1): list the prefixes written since T, read each new object's last bytes, open the footer with the
  DRK, recreate `email`, `email_content` (with `key_env`), memberships and the blob row, then bump the account
  epoch. Clients re-derive summaries and documents for those emails, because the server cannot.
- Not in the header: the `KINS` header has a fixed 104 bytes (e2ee.md §5.3). Not a sidecar object: that doubles
  the PUTs.

### 8.6 Tenant isolation

| Layer | Mechanism |
|---|---|
| Database | `tenant_no` in every row and key; `FORCE ROW LEVEL SECURITY` with a per-transaction setting (§7.6); separate roles for the application and for maintenance |
| Keys | Per-account rings (sealed); per-tenant host keys (hosted); a blind-index key per account; nothing shared across tenants |
| Object store | A prefix per tenant; for large customers a bucket per tenant with its own credentials, KMS key and region, selected by `tenant.blob_profile` |
| Deduplication | Never across tenants (§5.6) |
| Compute | Per-tenant rate limits and fair scheduling in the queues (`mail.md` §5.1 rule 3); `statement_timeout` on the application role |
| Exit | Export and deletion by `tenant_no` and prefix; a large tenant moves to its own database by copying its rows (every key carries `tenant_no`) and bumping account epochs |

Strongest alternative: a schema or database per tenant for everyone. Thousands of schemas break migrations,
connection pooling and the catalogue cache; it is offered only as the "own database" option for large tenants.

### 8.7 What sealing takes away from the server

| Server-side function | Hosted | Sealed | Where it goes |
|---|---|---|---|
| Full-text search and snippets | Postgres FTS | No | Client FTS5, synced segments (e2ee D13) |
| Sort and filter by sender, subject, sent date | `email_index` | No | Client; or `readableHeaders` opt-in (e2ee D4) |
| Filing rules after delivery | Yes | Only before sealing (ingest rules) and metadata rules | Client rules (e2ee.md §6.5) |
| Thread assignment | Yes | At ingest only, by blind refs | §7.3 |
| Previews, thumbnails, attachment text | Server | No | Client, stored as sealed derived objects |
| Virus scan of uploaded files | Yes | No (inbound mail is scanned before sealing) | Client-side or none; say so |
| `Email/parse`, `Blob/get` plaintext digests, FileNode `PATCH` | Yes | No | SDK |
| Plaintext deduplication | Within a ring | Within a ring (det-CEK) | §5.6 |
| Export in open formats | Server | No | Client or offline tool (§9.2) |
| Quota, retention, legal hold, backups | Yes | Yes | Metadata is enough |

---

## 9. Durability and operations

### 9.1 Backup and restore

| What | How | Retention |
|---|---|---|
| Postgres, cluster deployments | Continuous WAL archiving plus base backups with pgBackRest, WAL-G or Barman to a **separate** bucket; point-in-time recovery window *W* (default 14 days) | *W* |
| Postgres, single box | `pg_dump --format=custom` plus configuration and keys, `age`-encrypted, as `cloud.md` describes for `kin backup create` | Daily, 30 copies |
| Blob objects | Immutable, so a backup is a copy: replicate `v1/` to a second bucket or provider (S3 replication, `rclone`), never re-uploading a name that exists, because a name always means the same bytes (random ids are never reused; derived ids of §5.4 name identical bytes) | Deletes reach the copy only after `gc_grace` |
| Destroy ledger | Every destroy of an email, file version, account or tenant is appended to a hash-chained, signed log in a **never-restored** bucket, the shape of `pvlt`'s shred ledger (`FORMAT.md` §8) [V] | For ever |
| Keys | Sealed accounts: on devices and the recovery kit (e2ee D8); Postgres holds only envelopes. Hosted keys and the recovery-footer key: under the root in the KMS or unseal ceremony, backed up separately (Shamir shares, as `pvlt`) | For ever |
| Audit log | Hash-chained, signed segments in a bucket with Object Lock (§3.2) | Per policy |

Rules that make a restore correct:

1. **`gc_grace` ≥ *W*.** Nothing referenced at any restorable point has been deleted from the bucket.
2. **Bump the epoch.** Every account in a restored database gets `epoch + 1`, so clients receive
   `cannotCalculateChanges` and resynchronise instead of trusting state strings from a future the database
   forgot (§7.2).
3. **Replay the destroy ledger** for entries after the restore point, so mail a user destroyed (or erased under a
   legal duty) does not come back. `pvlt` does the same after a key-store restore (`FORMAT.md` §8-9) [V].
4. **Re-attach newer objects.** List the tenant prefixes for objects newer than the restore point, open their
   recovery footers (§8.5), and recreate the rows of acknowledged mail. Client-written objects newer than the
   restore point are re-sent by the clients that still hold them (their outbox and cache, `client.md` §3.6).

Restore granularity: a whole deployment (above); one account (restore into a side database, copy that
`(tenant_no, account_no)` across, bump its epoch); one message or file (Object History restore within
`maxHistoryDuration`, no backup involved, §7.8).

### 9.2 Export of a whole account in open formats

| Data | Format | Notes |
|---|---|---|
| Mail | EML files in the PDPA layout (`draft-ietf-mailmaint-pdparchive-03`: `archive.json`, `mail/<folder>/folder.json`, `m1.eml`…, JSON described in CDDL) [V local copy, §2.5]; optionally mboxrd per mailbox | Address mailboxes appear as `mail/Addresses/<address>/` (§6.5); keywords and mailbox memberships in `folder.json` |
| Contacts | vCard 4.0 (RFC 6350), JSContact (RFC 9553) beside it | `calcard` 0.3.14 converts (Apache-2.0 OR MIT [V crates.io]) |
| Calendars, tasks | iCalendar (RFC 5545), JSCalendar beside it | |
| Files | A zip or tar of the tree; optionally a CARv1 of the plaintext `dm-unixfs-1` DAG for IPFS users | Versions as dated copies or the version DAG in a manifest |
| Notes and documents | Markdown or HTML renditions (`collab.md` §8.5), plus the sealed CRDT snapshot for a Kin-to-Kin move | |

Sealed accounts cannot be exported in plaintext by the server, so there are two exports:
**client export** (the SDK or the `kin` command-line tool downloads, decrypts and writes the archive on the
user's machine) and **sealed export** (the server packs objects, key envelopes, epoch records and readable
metadata into one archive; an offline tool opens it with a device key or the recovery kit). The sealed export is
also the move between two Kin deployments: the keys never touch either server. Hosted accounts can be exported
by the server directly.

### 9.3 Migrations

- **Schema**: `sqlx::migrate!` with forward-only files run at start under the migrator's lock (`conventions.md`
  §2.5). Expand and contract: add a nullable column, backfill in batches by `(tenant_no, account_no)`, then add
  the constraint; build indexes `CONCURRENTLY` in a file marked to run outside a transaction [R]; never rewrite a
  large table in one statement.
- **Document format**: `v` and `parser` (§4.8); lazy re-derivation, never a bulk rewrite.
- **Object format**: a new `KINS` version or suite is read beside the old one; objects are re-sealed only when
  next written (e2ee.md §4.5, lazy re-encryption).
- **Moving an account** between databases: copy its rows (every key carries `tenant_no` and `account_no`), keep the
  objects where they are, bump the epoch.

### 9.4 Expected sizes

Postgres, from `tools/pgsize.py` (tuple and index arithmetic, not a measured database) with 2 mailbox memberships
per email, 1.7 emails per thread, 2 thread refs per email [E]:

| Per message | Full headers in the document | ARC and DKIM left in the raw message |
|---|---:|---:|
| `email` row and 2 indexes | 173 B | 173 B |
| `email_content` row with the inline summary | 1,444 B | 1,444 B |
| Sealed document in TOAST | 3,064 B | 2,040 B |
| Memberships and their indexes | 337 B | 337 B |
| Threads and per-mailbox thread rows | 254 B | 254 B |
| Thread refs | 268 B | 268 B |
| `blob`, `object` and the two digest indexes | 455 B | 455 B |
| **Total** | **5,994 B** | **4,970 B** |
| Per million messages | **5.6 GiB** | **4.6 GiB** |
| Change log (about 4 entries per message inside the 90-day window) | +0.44 GiB per million, transient | same |
| Hosted accounts only: `email_index` and `email_fts` | about +3.5 to 5 GiB per million | same |

Rows per million messages: about 1 M `email`, 1 M `email_content`, 2 M `email_mailbox`, 0.6 M `thread`, 1.2 M
`thread_mailbox`, 2 M `thread_ref`, 1 M `blob`, 1 M `object`, plus about 4 M `change_log` rows in the window.

Object store: a 75 KiB message becomes a 78,216-byte object (KINS header, one 16-byte tag per 64 KiB chunk,
Padmé, a 256-byte-class footer): 1.8% overhead, **73 GiB per million messages**. Small messages pay more
(9.2% at 4 KiB) [E, format arithmetic in `tools/pgsize.py`]. Postgres is therefore about 7% of the bytes, and at $0.115 per GB-month
against S3's $0.023 about a quarter of the storage bill (§3.6).

### 9.5 Scrubbing and audits

| Check | Frequency | Action |
|---|---|---|
| Reference counts recomputed from referencing tables | Weekly | Alert, never delete |
| Bucket inventory (or a listing) against `object` rows | Monthly | Alert on objects without rows and rows without objects |
| Random sample of objects re-read and hashed against the blob id; `crc64nvme` compared | Continuous, a budget per day | Re-replicate or alert |
| Mailbox and thread counters recounted for a sample of accounts | Nightly | Repair |
| Restore drill: restore last night's backup to a side database and run the consistency checks | Monthly | Alert |

---

## 10. The concrete proposal

### 10.1 Tables

Every table holding tenant data has `tenant_no int NOT NULL` as the first column of its primary key, `ENABLE`
and `FORCE ROW LEVEL SECURITY`, and the policy of §7.6. Constraint names are explicit and enumerations are
`text` with checks, as `pvlt` does (`conventions.md` §2.2). Only the columns that matter are shown.

```sql
-- Tenancy and Kith (kith.md 4.2 adds principal, tenant_member, team, team_member, share, node_ancestor)
CREATE TABLE tenant  (no int PRIMARY KEY, id uuid NOT NULL UNIQUE, state text NOT NULL,
                      blob_profile text NOT NULL DEFAULT 'default', created_at timestamptz NOT NULL);
CREATE TABLE address (tenant_no int, addr text, account_no bigint NOT NULL, kind text NOT NULL,  -- primary|alias|shared|list|catch-all
                      mailbox_id int, also_inbox bool NOT NULL DEFAULT true, PRIMARY KEY (tenant_no, addr));
CREATE UNIQUE INDEX address_global ON address (lower(addr));             -- one owner per address, all tenants
CREATE TABLE account (
  tenant_no int, no bigint, id uuid NOT NULL UNIQUE, kind text NOT NULL, principal_id uuid,
  mode text NOT NULL DEFAULT 'sealed',               -- sealed | org-reader | hosted
  epoch int NOT NULL DEFAULT 1, modseq bigint NOT NULL DEFAULT 0,
  state_modseq bigint[] NOT NULL, state_at timestamptz[] NOT NULL,     -- indexed by type code
  next_no bigint NOT NULL DEFAULT 1,
  used_octets bigint NOT NULL DEFAULT 0, limit_octets bigint, used_count bigint NOT NULL DEFAULT 0, limit_count bigint,
  bik_wrapped bytea,                                 -- per-account blind-index key, wrapped (107 B)
  PRIMARY KEY (tenant_no, no)) WITH (fillfactor = 70);

-- Mail
CREATE TABLE mailbox (
  tenant_no int, account_no bigint, id int, parent_key int NOT NULL DEFAULT 0, role text, sort_order int NOT NULL,
  name text, sealed_name bytea, name_tag bytea,      -- readable name only for address mailboxes and hosted accounts
  delivery_address text, ring_id bytea, is_subscribed bool NOT NULL,
  total_emails int NOT NULL, unread_emails int NOT NULL, total_threads int NOT NULL, unread_threads int NOT NULL,
  modseq bigint NOT NULL, nc_modseq bigint NOT NULL, destroyed_modseq bigint,
  PRIMARY KEY (tenant_no, account_no, id),
  CONSTRAINT mailbox_sibling_name UNIQUE (tenant_no, account_no, parent_key, name_tag) DEFERRABLE INITIALLY DEFERRED,
  CONSTRAINT mailbox_role UNIQUE (tenant_no, account_no, role) DEFERRABLE INITIALLY DEFERRED);
  -- deferrable so a swap of names or roles inside one Mailbox/set passes (RFC 8620 §5.3, jmap.md §5.2);
  -- a destroyed mailbox nulls name_tag and role, and NULLs never conflict
CREATE TABLE email (
  tenant_no int, account_no bigint, id bigint,       -- id = receivedAt in µs, unique per account
  thread_id bigint NOT NULL, size int NOT NULL, flags bigint NOT NULL DEFAULT 0, kw text[],
  destroyed_at timestamptz, final_mailboxes int[],
  PRIMARY KEY (tenant_no, account_no, id)) WITH (fillfactor = 90);
CREATE INDEX email_thread    ON email (tenant_no, account_no, thread_id, id);
CREATE INDEX email_flagged   ON email (tenant_no, account_no, id) WHERE flags & 2 <> 0 AND destroyed_at IS NULL;
CREATE INDEX email_destroyed ON email (destroyed_at) WHERE destroyed_at IS NOT NULL;   -- purge job
CREATE TABLE email_content (                         -- written once, never updated except key re-wraps
  tenant_no int, account_no bigint, email_id bigint,
  raw_digest bytea NOT NULL, doc_digest bytea NOT NULL,    -- blob ids of the sealed raw object and document
  sum bytea NOT NULL, doc bytea NOT NULL,            -- sealed kin-sum (1,144 B) and kin-doc (TOAST)
  ring_id bytea NOT NULL, lineage int NOT NULL, epoch bigint NOT NULL, key_generation int NOT NULL DEFAULT 0,
  key_env bytea NOT NULL,                            -- 95 B HPKE (ingest) or 107 B wrap (client)
  origin text NOT NULL,                              -- ingest | client | smtp-submission | import (e2ee.md 7.4)
  delivered_to text, signer text, sig bytea, sealed_size bigint NOT NULL,
  PRIMARY KEY (tenant_no, account_no, email_id),
  CONSTRAINT email_content_env_len CHECK (octet_length(key_env) IN (95, 107, 1183)));
CREATE INDEX email_content_raw ON email_content (tenant_no, account_no, raw_digest);  -- blob access, Blob/lookup
CREATE INDEX email_content_doc ON email_content (tenant_no, account_no, doc_digest);  -- serving the doc's blobId
CREATE TABLE email_mailbox (
  tenant_no int, account_no bigint, mailbox_id int, email_id bigint, thread_id bigint NOT NULL, flags bigint NOT NULL,
  PRIMARY KEY (tenant_no, account_no, mailbox_id, email_id));
CREATE INDEX email_mailbox_email  ON email_mailbox (tenant_no, account_no, email_id);
CREATE INDEX email_mailbox_unread ON email_mailbox (tenant_no, account_no, mailbox_id, email_id) WHERE flags & 1 = 0;
CREATE TABLE thread (tenant_no int, account_no bigint, id bigint, n_emails int NOT NULL, n_unread int NOT NULL,
                     n_flagged int NOT NULL, PRIMARY KEY (tenant_no, account_no, id));
CREATE TABLE thread_mailbox (tenant_no int, account_no bigint, mailbox_id int, thread_id bigint,
                     newest_email_id bigint NOT NULL, n_emails int NOT NULL,
                     PRIMARY KEY (tenant_no, account_no, mailbox_id, thread_id));
CREATE INDEX thread_mailbox_newest ON thread_mailbox (tenant_no, account_no, mailbox_id, newest_email_id);
CREATE TABLE thread_ref (tenant_no int, account_no bigint, ref bytea, thread_id bigint NOT NULL, last_seen date NOT NULL,
                     PRIMARY KEY (tenant_no, account_no, ref), CONSTRAINT thread_ref_len CHECK (octet_length(ref) = 16));
CREATE TABLE recent_delivery (tenant_no int, dedup_mac bytea, email_ids bigint[] NOT NULL, at timestamptz NOT NULL,
                     PRIMARY KEY (tenant_no, dedup_mac));          -- SMTP duplicate guard, 24 h (mail.md D15)
-- Hosted accounts only
CREATE TABLE email_index (tenant_no int, account_no bigint, email_id bigint, from_addr text, from_name text,
                     subject_sort text, sent_at timestamptz, PRIMARY KEY (tenant_no, account_no, email_id));
CREATE TABLE email_fts (tenant_no int, account_no bigint, email_id bigint, lang text, tsv tsvector NOT NULL,
                     PRIMARY KEY (tenant_no, account_no, email_id));
CREATE INDEX email_fts_gin ON email_fts USING gin (account_no, tsv);      -- needs btree_gin

-- Change tracking
CREATE TABLE change_log (tenant_no int NOT NULL, account_no bigint NOT NULL, modseq bigint NOT NULL,
                     type smallint NOT NULL, obj bigint NOT NULL, op smallint NOT NULL, aux int,
                     at timestamptz NOT NULL) PARTITION BY RANGE (at);    -- one partition per month
CREATE INDEX change_log_scan ON change_log (tenant_no, account_no, type, modseq);

-- Blobs and objects
CREATE TABLE object (                                -- one row per bucket object; written BEFORE the PUT
  tenant_no int, object_id uuid, store smallint NOT NULL, size bigint, crc64nvme bytea,
  state text NOT NULL,                               -- pending | live | deleting
  created_at timestamptz NOT NULL, PRIMARY KEY (tenant_no, object_id));
CREATE INDEX object_pending ON object (created_at) WHERE state = 'pending';
CREATE TABLE blob (                                  -- the content-addressed view
  tenant_no int, digest bytea, codec smallint NOT NULL,   -- 0x55 raw or 0x70 dag-pb; digest of the CID
  size bigint NOT NULL, footer_len int NOT NULL DEFAULT 0, kind text NOT NULL,
  object_id uuid, obj_offset bigint NOT NULL DEFAULT 0, obj_length bigint,  -- null object_id: segmented
  refcount int NOT NULL DEFAULT 0, zero_since timestamptz,
  PRIMARY KEY (tenant_no, digest), CONSTRAINT blob_digest_len CHECK (octet_length(digest) = 32));
CREATE INDEX blob_zero ON blob (zero_since) WHERE refcount = 0;
CREATE TABLE blob_segment (tenant_no int, digest bytea, seg_no int, object_id uuid NOT NULL, leaves bytea NOT NULL,
                     PRIMARY KEY (tenant_no, digest, seg_no));      -- files over 64 MiB; 64 leaf digests each
CREATE TABLE upload (tenant_no int, account_no bigint, uploader uuid, digest bytea, type text, expires_at timestamptz NOT NULL,
                     PRIMARY KEY (tenant_no, account_no, uploader, digest));   -- RFC 8620 §6 visibility
CREATE TABLE derived (tenant_no int, source bytea, kind text, params text, digest bytea NOT NULL,
                     PRIMARY KEY (tenant_no, source, kind, params));

-- Keys (formats in e2ee.md §5; tables named there as Ring, EpochRecord, KeyShare)
CREATE TABLE cek_wrap (tenant_no int, account_no bigint, obj_type smallint, obj_id bigint, ring_id bytea,
                     lineage int NOT NULL, epoch bigint NOT NULL, kind text NOT NULL, env bytea NOT NULL,
                     PRIMARY KEY (tenant_no, account_no, obj_type, obj_id, ring_id));

-- Other apps
CREATE TABLE file_node (tenant_no int, account_no bigint, id bigint, parent_id bigint, kind text NOT NULL,
                     sealed_name bytea, name_tag bytea, ring_id bytea, head_version bigint, conflict bool NOT NULL DEFAULT false,
                     modseq bigint NOT NULL, destroyed_at timestamptz, PRIMARY KEY (tenant_no, account_no, id));
CREATE TABLE file_version (tenant_no int, account_no bigint, node_id bigint, id bigint, parents bigint[] NOT NULL,
                     blob_digest bytea NOT NULL, size bigint NOT NULL, sealed_meta bytea, author text, sig bytea,
                     created_at timestamptz NOT NULL, pinned bool NOT NULL DEFAULT false,
                     PRIMARY KEY (tenant_no, account_no, node_id, id));
CREATE TABLE record (tenant_no int, account_no bigint, type smallint, collection_id bigint, id bigint,
                     sealed bytea NOT NULL, uid_tag bytea, t_start timestamptz, t_end timestamptz,
                     modseq bigint NOT NULL, destroyed_at timestamptz, PRIMARY KEY (tenant_no, account_no, type, id));
CREATE TABLE record_version (tenant_no int, account_no bigint, type smallint, id bigint, version bigint,
                     replaced_at timestamptz NOT NULL, sealed bytea NOT NULL,
                     PRIMARY KEY (tenant_no, account_no, type, id, version));
-- doc_head, doc_record (partitioned by month), doc_snapshot: as collab.md §8.1
-- submission, delivery, destination: as mail.md §5.1, with blob_key replaced by the blob digest
-- audit_event (partitioned by month), export_job, app_install, push_subscription
```

### 10.2 Object key layout

| Key | Contents |
|---|---|
| `v1/<hex32 tenant id>/<first 2 hex of object id>/<hex32 object id>` | Every sealed object: raw messages, documents served from the bucket in version 2, file contents and segments, snapshots, renditions, thumbnails, sealed index segments. `application/octet-stream`, no user metadata |
| Same shape, staging id of `pvlt` §7 | Direct client uploads (version 2), copied into place after checking |
| `export/<hex tenant>/<job id>/…` | Export archives, expired by a lifecycle rule |
| Separate buckets | `backup` (Postgres base backups and WAL), `ledger` (destroy ledger, never restored), `audit` (Object Lock) |
| Serverless inbound only | SES's own prefix for raw inbound mail, KMS-encrypted, deleted by the ingest function within seconds and by a one-day lifecycle rule (e2ee D26) |

The same layout under a directory root is the filesystem backend (two levels of fan-out, temp file, `fsync`,
rename, `fsync` of the directory).

### 10.3 Blob id format

`b` + base32 of a CIDv1 (sha2-256, `raw` up to 1 MiB, dag-pb above, `dm-unixfs-1` layout) over the stored sealed
bytes; or `s` + base32 of (CID bytes, step count, steps of offset, length and transfer encoding) for a part of a
message (§5.5). Examples: `bafkreigvc7h5jvgjarxeszqipkmyvi5q4775ce2xartm3nmqae3vql3txq`,
`safkreigvc7h5jvgjarxeszqipkmyvi5q4775ce2xartm3nmqae3vql3txqa7xeicq2qawaq`.

### 10.4 Message document schema

`kin-doc` and `kin-sum` in §4.6, deterministic DAG-CBOR (§4.4), zstd-3, sealed with the part keys `doc` and `sum`.

### 10.5 Write path: delivering one inbound message

For an SMTP transaction to recipients of one tenant (`mail.md` R7 keeps one tenant per transaction). Nothing
readable reaches disk; the `250` follows durability (e2ee D3).

| # | Step | Store work |
|---|---|---|
| 1 | `RCPT TO`: resolve each address (`address` table, `mail.md` R5) to account and address mailbox; load the account ring's accepted epoch record (cached) and its quota | Reads only |
| 2 | `DATA` into memory (size limit, `SIZE` 52,428,800 in `mail.md` E4); SPF, DKIM, DMARC, ARC, spam and malware scanning, ingest rules, remote-content report, thread refs (HMAC) | Reads only |
| 3 | Per recipient account: email id = now in µs; prepend `Return-Path`, `Delivered-To`, `Received`, `Authentication-Results`; parse with `mail-parser`; build `kin-doc` and `kin-sum`; CEK = 32 random bytes; object id = 16 random bytes | In memory |
| 4 | Seal `raw` as a stream (64 KiB chunks) under `K_raw`, computing SHA-256 (the blob id) and CRC64NVME as it goes; seal the footer under the DRK; zstd and seal `doc` (stream) and `sum` (small); HPKE-seal the CEK to the epoch inbound key | In memory |
| 5 | **Transaction A, intent**: `INSERT INTO object (tenant_no, object_id, store, state, created_at) VALUES (…, 'pending', now())` for every recipient's object | 1 short transaction |
| 6 | **PUT** each object to `v1/<tenant>/<oo>/<object id>` with `x-amz-checksum-crc64nvme` (or the probed fallback, §3.4) and `If-None-Match: *` where supported; in parallel for several recipients | 1 PUT per recipient |
| 7 | **Transaction B, commit**, per tenant, all recipients together (below) | 1 transaction |
| 8 | Reply `250 2.0.0 Ok`; zeroise buffers; hand `(account, modseq)` to the notifier | — |
| 9 | After the `250`: DMARC aggregate row, Web Push, and for hosted accounts the `email_index` and `email_fts` job | Asynchronous |

```sql
BEGIN;
SET LOCAL kin.tenant_no = 42;
-- for each recipient account (in account_no order, to avoid deadlocks between transactions):
UPDATE account SET modseq = modseq + 1,
       state_modseq[1] = modseq + 1, state_at[1] = clock_timestamp(),     -- Email
       state_modseq[3] = modseq + 1, state_at[3] = clock_timestamp(),     -- Thread
       used_octets = used_octets + $sealed_size, used_count = used_count + 1
 WHERE tenant_no = 42 AND no = $acct AND (limit_octets IS NULL OR used_octets + $sealed_size <= limit_octets)
 RETURNING modseq;                                   -- no row: over quota, answer 452 for this recipient
INSERT INTO email (tenant_no, account_no, id, thread_id, size, flags)
     VALUES (42, $acct, $id, $thread, $size, $flags) ON CONFLICT DO NOTHING RETURNING id;   -- retry with $id + 1
INSERT INTO email_content (…, raw_digest, doc_digest, sum, doc, ring_id, lineage, epoch, key_env, origin,
                           delivered_to, sealed_size) VALUES (…, 'ingest', …);
INSERT INTO thread_ref … ON CONFLICT (tenant_no, account_no, ref) DO UPDATE SET last_seen = current_date;
INSERT INTO thread … ON CONFLICT DO UPDATE SET n_emails = thread.n_emails + 1, n_unread = …;
INSERT INTO email_mailbox (…) SELECT … FROM unnest($mailbox_ids) …;   -- Inbox, address mailbox, rule targets
INSERT INTO thread_mailbox … ON CONFLICT DO UPDATE SET n_emails = …, newest_email_id = greatest(…);
UPDATE mailbox SET total_emails = total_emails + 1, unread_emails = unread_emails + $unread,
       total_threads = total_threads + $new_thread_here, unread_threads = …, modseq = $modseq
 WHERE tenant_no = 42 AND account_no = $acct AND id = ANY($mailbox_ids);
INSERT INTO blob (tenant_no, digest, codec, size, footer_len, kind, object_id, refcount)
     VALUES (42, $digest, 85, $osize, $flen, 'raw-mail', $object_id, 1);
UPDATE object SET state = 'live', size = $osize, crc64nvme = $crc WHERE tenant_no = 42 AND object_id = $object_id;
INSERT INTO change_log (tenant_no, account_no, modseq, type, obj, op, at)
     VALUES (42, $acct, $modseq, 1, $id, 1, clock_timestamp()),          -- Email created
            (42, $acct, $modseq, 3, $thread, $thread_op, clock_timestamp()); -- Thread created or updated
INSERT INTO recent_delivery … ;                      -- duplicate guard (mail.md D15)
COMMIT;
```

Failure handling: a crash before `COMMIT` sends no `250`, so the sender retries; the `pending` object row and
any object are removed by the sweeper after 24 hours. A crash after `COMMIT` but before the `250` makes the
sender retry; the duplicate guard answers `250` without a second copy. A recipient over quota gets a `452` at
`RCPT` already in the normal case; the check here closes the race.

**Version 2 option for many local recipients.** One sealed raw object per transaction, one HPKE envelope per
recipient in `email_content`, no per-recipient `Delivered-To` in the bytes (`deliveredTo` from the row), and no
recovery footer (or one sealed per recipient in a sidecar). Worth it when announcements to thousands of local
recipients matter; it changes no table.

### 10.6 Read path: listing and opening one message

**Kin client, sealed account (default).**

| # | Request | Server work | Client work |
|---|---|---|---|
| 1 | `Email/query {inMailbox: Inbox, sort receivedAt desc, collapseThreads, limit 50}` | Backward scan of `thread_mailbox_newest` (or `email_mailbox`); total from the mailbox counters | — |
| 2 | `Email/get {ids, properties: [id, threadId, mailboxIds, keywords, size, receivedAt, blobId, sealed]}` in the same request by back-reference | 50 primary-key reads of `email` and `email_content`; `sealed.summary` inline (`e2ee.md` §7.4) | Opens each envelope with the epoch key it holds (HPKE open), derives `K_sum`, decrypts and decodes 50 summaries: the list is drawn |
| 3 | Open one: `Email/get {ids: [one], properties: [sealed]}` with a vendor argument `inlineDocument: true` (proposed here) that adds the sealed document bytes to `sealed`, or `Blob/get` on `sealed.parts.doc` | One `email_content` read; the doc's blob id is served from the row (index `email_content_doc`) | Decrypts and parses `kin-doc`; picks `textBody` and `htmlBody` by RFC 8621 §4.1.4 |
| 4 | `GET downloadUrl` for the slice id of the HTML part | Access check (`email_content_raw`); `blob` row → object id; local sealed-object cache or S3 range GET of the chunks covering the part (§5.5) | Verifies the blob id, decrypts the chunks, cuts, undoes quoted-printable or base64, converts the charset, sanitises and renders under the tracker rules |
| 5 | Attachments on demand | Same, larger ranges | Same |

**Standard JMAP client, hosted account.** Steps 1 and 2 are the same queries; the server opens the envelope with
the host agent's ring key and returns `from`, `subject`, `preview` and the rest from the summary. `Email/get` with
`bodyValues` reads the document from the row, fetches the body range from the cache or the bucket, decrypts and
decodes it. Downloads of slice ids are decoded parts with their media type.

Cost: listing touches only Postgres; opening touches the object store once, and not at all on a cache hit.

### 10.7 Hosting modes (R21)

| Mode | Postgres | Blob backend | Hints | Inbound mail | Notes |
|---|---|---|---|---|---|
| All-in-one image | Inside the container, Unix socket | Directory in the volume | In process | Container MX | `docker run` and nothing else (§3.7) |
| Single VM with compose | `postgres:18` container | Directory, or the `s3` profile (Garage, SeaweedFS, RustFS) | `NOTIFY` | Container MX | `cloud.md` reference layout |
| Small cloud | Managed Postgres (RDS, Azure Flexible, DigitalOcean) | S3, Azure Blob or Spaces | `NOTIFY`, or SQS on AWS | VM MX | Probe at start (§3.5) |
| Cluster | Managed or Patroni, a pooler in transaction mode | S3-compatible | `NOTIFY` or a bus adapter | Several MX nodes | §7.6 rules |
| Serverless | Aurora Serverless v2, Neon or similar behind RDS Proxy or PgBouncer | S3 | Bus adapter; no `LISTEN` in functions | SES to S3 to a function, labelled "transit storage" (e2ee D26), or a container MX | Functions follow §7.6; the sealed-object cache is per instance |

The schema, the object layout and the formats are identical in every row; only the adapters change.

---

## 11. Agreement and disagreement with the other reports

| Report | Agrees | Differs, and why |
|---|---|---|
| `e2ee.md` (final) | One sealed format (D1); hosted is a reader (D2); ingest seals before `250` (D3); readable metadata as its §12; blob ids from ciphertext (D16, §9.1); dedup only inside a ring; bus carries ids only (D25); SES ingest labelled (D26) | (1) `doc` and `sum` bytes live in Postgres, not as bucket objects (§8.3); `parts.doc` keeps its blob id, served from the row. (2) Keyed-deterministic files also need a derived object id, or the AEAD header differs (§5.4). (3) Proposed recovery footer on server-sealed objects (§8.5). (4) Mailbox names: adopted its `sealedName` and `nameTag`; address-mailbox names readable as it says. (5) Quota: adopted its "ciphertext bytes" (`sealed_size`) because the server can verify them (§7.7). (6) Proposed an `Email/get` argument that inlines the sealed document, so opening a message is one call (§10.6) |
| `jmap.md` | Ids as letter + base32 (D15); per-account modseq and tombstones (D11); `deliveredTo`, `Delivered-To` stamping and address mailboxes beside Inbox (D6, §9.7); labels (`maxMailboxesPerEmail: null`, D7) | No time-descending email id: Postgres scans backwards as cheaply; ascending `receivedAt` ids give the same listings |
| `mail.md` | Queue tables `submission`, `delivery`, `destination` (§5.1); one tenant per SMTP transaction (R7); duplicate guard (D15); quota at `RCPT` (R9) | `mail.md` P1 files mail per recipient **after** the `250`. With sealing by default the filing, threading and sealing must happen before it, or a server-readable spool would hold the message (e2ee D3). Kept: rules that send mail (`redirect`, vacation) are still queued |
| `conventions.md` | DAG-CBOR for the mail record, SHA-256, `dm-unixfs-1`, random bucket keys, FORMAT.md style, `sqlx`, `object_store` | Write order: intent row, then object, then reference, instead of object first and a listing sweeper (§3.3). Postgres floor 17 with images on 18 instead of 18 only |
| `client.md` | SQLite on OPFS, local FTS5, outbox; the address grouping in the tree | Its local `doc BLOB` is postcard; that is a private cache format, but storing the received DAG-CBOR bytes avoids a second schema for the same document |
| `collab.md` | Relay tables `doc_head`, `doc_record`, `doc_snapshot`; snapshots and renditions as sealed blobs; a signed snapshot DAG for versions | — |
| `kith.md` | Kin's Postgres holds shares, teams, addresses and the folder closure table; one Cedar decision per container | Its §4.6 "No E2EE in v1" is overtaken by the owner's answer (sealed by default); storage was designed so that either order works |
| `cloud.md` | `postgres:18` images, managed Postgres at $0.115 per GB-month, NOTIFY as the default backplane, objects never re-uploaded | NOTIFY only outside write transactions (§7.10). Names of deterministic file objects can repeat, but always for identical bytes, so its incremental backup copy stays correct |
| `versioning.md`, `hosting.md`, `offline.md`, `realtime.md`, `api.md` | Not published when this was written. Storage provides immutable sealed objects addressed by ciphertext CID, version rows with parent arrays, reference counts, retention and pinning, 90 days of change log, pooler-safe SQL and hint-only fan-out | The chunking of files for history (fixed or content-defined) is left to `versioning.md`; §5.7 states what each choice costs in PUTs |

---

## 12. Risks and open questions

### 12.1 Risks

| Risk | Mitigation |
|---|---|
| Postgres grows by 4.6 to 5.6 GiB per million messages because of the sealed parts | Header trimming (§4.7); summaries at the 1 KiB class; the document could move to the bucket later behind its blob id without a schema change |
| Counters and reference counts drift through bugs | Weekly and nightly audits that alert, never delete (§9.5) |
| One account row serialises all writes to that account | Writes are short; a very busy shared account (a support address) can be split into several accounts behind one address list |
| A restore resurrects destroyed data or loses acknowledged mail | `gc_grace` ≥ PITR window, epoch bump, destroy-ledger replay, recovery footers (§9.1) |
| S3-compatible stores misbehave (checksums, conditional writes) | Start-up probe and fallbacks (§3.5); verify after write where nothing else is offered |
| The recovery footer and the derived object id need the e2ee report's agreement | Both are additive; without them the design still works, with the restore gap stated |
| `serde_ipld_dagcbor` has one maintainer group and 0.x versions | The format is specified in CDDL with vectors; `cbor4ii` or `minicbor` can replace the encoder |
| No real mail corpus was measured | Sizes are synthetic or arithmetic; measure on a real corpus in the first spike |

### 12.2 Questions for the owner

1. For one inbound message to many local recipients, is one object per recipient (version 1) acceptable, or do
   announcements to thousands of staff matter early (version 2 option, §10.5)?
2. Should mail to an alias also appear in Inbox by default (`alsoInbox: true`, the recommendation), or should
   address mailboxes replace Inbox, as the first message suggested?
3. History retention: 30 days for destroyed mail and 90 days for record versions as defaults, with legal hold?
4. For hosted accounts, may the database hold plaintext search and sort indexes (`email_index`, `email_fts`)? The
   alternative is search only through a sealed Tantivy index (version 2).
5. The point-in-time-recovery window, which also sets how long deleted blobs linger (`gc_grace`).

### 12.3 Needs more research

- A size and speed run on a real, modern mail corpus (header sizes, MIME shapes, compression with a trained
  zstd dictionary as Stalwart does, `compress_compress.rs:17-38` [V]).
- A Rust `dm-unixfs-1` builder checked against `drive-mind`'s golden table.
- Load tests of the per-account lock and the mailbox counter rows under bursts to one shared mailbox.

---

## 13. Sources and experiments

Primary sources read in this session (beyond those cited in sections 2 and 3): `pvlt:docs/FORMAT.md` (all, 356 lines) and
`pvlt:docs/DECISIONS.md` (all); `drive-mind/docs/design.md:9-346` (profile, `enc` grammar, keys); the published
`e2ee.md` §1, §5.4, §5.11, §6.1, §7.2-7.6, §9.1, §12; `jmap.md` §4.9-5.4, §9.3-9.10, §11; `mail.md` §4.1, §5.1;
`conventions.md` §2-4; `client.md` §3.3-3.9; `collab.md` §4.3, §8.1-8.6; `kith.md` §0, §4.2; `cloud.md` part 1
prices; local RFC copies `rfc8620.txt` (§5.6), `rfc9404.txt`, `draft-ietf-jmap-object-history-04.txt`,
`draft-ietf-jmap-filenode-22.txt` (§5), `draft-ietf-jmap-blobext-05.txt` (abstract);
`ietf/cbor-serialization-13.txt` (§5); ipld.io DAG-CBOR specification (fetched); datatracker states for
`draft-ietf-cbor-cde`; crates.io metadata (saved by the earlier agent) and the `bincode` 3.0.0 README (fetched);
npm and PyPI metadata for `@ipld/dag-cbor`, `cborg`, `cbor-x`, `@msgpack/msgpack`, `cbor2`, `dag-cbor`
(fetched); copies made today by other agents of the Postgres `async.c` master source, the Recall.ai NOTIFY
write-up, Postgres commit 282b1cde, PgBouncer's feature table, AWS RDS Proxy pinning, Aurora DSQL limits,
DigitalOcean Spaces S3 compatibility and Azure Blob conditional headers.

Experiments, all in `scratch-storage/`:

| File | What it does |
|---|---|
| `exp/docsize.py` (earlier agent; re-run today) | Deterministic CBOR encoder checked against RFC 8949 Appendix A, CID vectors, document sizes with four key styles |
| `exp/fmtbench/` (`cargo build --release`, cargo state kept in `exp/cargo-home`) and `exp/fmtbench-results.txt` | Size, compressed size, encode and decode time for DAG-CBOR, CBOR, MessagePack, JSON, postcard, Protocol Buffers and rkyv; canonical-key and round-trip checks |
| `tools/pgsize.py` and `exp/pgsize-results.txt` | Postgres bytes per message for the schema of §10.1, object sizes for the sealed framings |
| `tools/blobid.py` | Example blob ids, slice ids, worst-case lengths, chunk ranges |
| `tools/cratesum.py` | Summary of the saved crates.io metadata |
