# OpenWorkplace design (first slice)

This records how the research in `docs/research/` and the owner's decisions in
[requirements.md](requirements.md) turn into code. Where an older report disagrees with a
later decision, the decision wins.

## First slice (milestone M1a)

> Run the server, create a tenant, an account and a device, send it mail over SMTP, then
> list and open that mail from the device. The server and its storage hold no readable
> content. Remote content in the message is never fetched.

Done when `scripts/smoke.sh` passes: it sends a message with a tracking pixel and a unique
canary string, reads it back with the device's key, shows the pixel as blocked, and finds
the canary nowhere in the database or the blob directory. It also shows that an unsigned or
foreign receive key is refused and that mail is deferred once the device is revoked.

Then M1b (web client, passkey sign-in, JMAP, DNS setup check, Docker image), M1c (shared
mailboxes through Kith grants, outbound mail).

## Crates

| Crate | Job | Runs in the browser |
|---|---|---|
| `openworkplace-types` | ids, the sealed message record (summary and document), the readable metadata; sealed file records and parts | yes |
| `openworkplace-sanitizer` | HTML mail to a safe render tree; lists remote content, loads none | yes |
| `openworkplace-dns` | record generator, ownership proof, setup check against a resolver trait | no (resolver), records yes |
| `openworkplace-store` | Postgres rows, blob store (directory or S3), change log | no |
| `openworkplace-mail` | SMTP receive and STARTTLS, parse, authenticate, verify recipient keys, seal, store; follow grant logs and decide from them | no |
| `openworkplace-outbound` | Submission checks, the queue's workers, SMTP client, MX, DKIM, bounces | no |
| `openworkplace-server` | the `openworkplace` binary: HTTP API, SMTP listener, admin CLI | no |
| `openworkplace-web` | The web client (Leptos): sign in, add the browser as a device, read and send mail, files | yes |

## Decisions that shape the code

| Topic | Decision |
|---|---|
| Identity and permissions | Kith (`openworkplace-phase1`): tokens carry `dev`; grants live in Kith; the server follows chartered hubs through `kith_core::hubs`. M1a authorizes only the account's own identity; shared containers use Kith grants in M1c. |
| Sealing | Kith vault v1 (`kith_core::vault`): each object sealed once under its own content key, the key wrapped with HPKE to every recipient key (devices, recovery kit, org recovery reader, audit certs). No account root key. Sender and subject are sealed. |
| Ingest | Authenticate, parse, seal and store before answering `250`. Plaintext exists only in memory. An account with no recipient key gets `451`, never unreadable or unsealed mail. |
| Stored message | Three sealed objects: `raw` (the RFC 5322 bytes, the truth), `doc` and `summary` (deterministic CBOR, JMAP property names). |
| Readable metadata | account, mailboxes, received time, size, keywords, envelope recipient, sender authentication results, object ids, wraps. Nothing from headers or body. |
| Folder = address | Each delivery address has a mailbox; mail is filed there and in Inbox. The envelope recipient is kept. |
| API | JMAP. Sealed accounts use a vendor capability (`https://apps.cartercole.net/ns/jmap/sealed`) rather than `urn:ietf:params:jmap:mail`. |
| Remote content | Never loaded by the server or by rendering. Approval and a proxy come with the web client. |
| Storage | Postgres 17 or later; blobs in a directory by default, S3-compatible as an option. |
| Tenants | A hosted multi-tenant service: forced row-level security under a restricted runtime role (see "Tenant isolation"). |
| Naming | Crates `openworkplace-*`, settings `OPENWORKPLACE_*`, DNS labels `_openworkplace-challenge` and `openworkplace-r1`, `-r2`, `-e1`, `-e2` DKIM selectors. |
| Style | Rust 2024, `unsafe` forbidden, no `unwrap`, `expect`, indexing or `panic` outside tests, errors are enums with stable codes, settings from the environment with `*_FILE` secrets. |

## Recipient keys

An account is bound to one Kith identity (`did:kith`). `openworkplace-mail`'s `Directory`
decides, at RCPT and again at ingest, which keys its mail is sealed to, using
`kith-core`'s verification.

| Source | Accepted when |
|---|---|
| Signing device | Its newest receive-key record valid now (spec 6.3.2): signed by the device's own key, the device active in the key log, the chain whole from `n = 1`. Without a record it gets nothing, even if the log names an `xkey` for it (stricter than Kith, which uses that as key 0). |
| Receive-only device (recovery kit, org recovery reader, audit cert) | Its `xkey` in the verified key log, which the manage policy signed. Kith refuses records for these, so none is registered. |

- **Registration** (`device add`) refuses unsigned records, another signer or identity, a
  revoked, unknown or receive-only device, a rollback, a gap, a second record with one
  number, and a newest record that has expired. Registering the same record again changes
  nothing. Older links of a chain may have expired.
- **Key log** updates (a file, or `GET /v1/kel/{did}` of the configured hub) must verify to
  the bound identity and extend the log held. Shorter and forked logs are refused, so a
  log imported from a file ahead of the hub's leaves the account stale until the hub has it.
- **Revocation.** With a hub, a log is fetched again when half the bound old, and when it
  was not confirmed within `OPENWORKPLACE_KEY_LOG_MAX_AGE_SECS` (120 s) delivery answers
  `451`. With file imports only, **a revocation takes effect only when someone imports the
  newer log.**
- **No valid key**, or anything that does not verify, answers `451`. A commit fails if the
  keys changed after the message was sealed.
- **The database is not trusted.** It holds copies, verified on every use. The bindings of
  account to identity and of address to account carry an HMAC made with the key in
  `OPENWORKPLACE_BINDING_KEY_FILE`, which is not in the database, so writing rows cannot
  add a recipient or move an address to another account.
- **Nothing goes back.** The longest log, the newest record of each device and the newest
  scope accepted are remembered outside the database ([below](#key-state)), so a database
  put back to an earlier state, or rewritten, does not revive a revoked device, an earlier
  key or a wider scope, also after a restart. An older log is replaced by the one
  remembered; a shorter or different record chain defers the account's mail.
- **Revoked devices lose their wraps.** When the server takes up a log that revokes a
  device (a delivery, a request of the account, `identity update`), it deletes the wraps of
  that device's keys, except a key an active device also holds. Mail that only revoked
  devices could open is then gone for good. A database put back brings the rows back; the
  next process to look deletes them again.

What someone who can **write to the database** can still do: delete or break rows (mail is
deferred or lost), or add back wraps of a revoked device while a process runs (what that
device could already read).

### Key state

`OPENWORKPLACE_KEY_STATE_DIR` (default `key-state` in the blob directory; Compose's data
volume, which is not the database's) holds one small file per account, shared mailbox and
scoped device, written before the keys it concerns are used. The server and admin commands
share it, as the same operating-system user.

- **Back it up apart from the database, and never put an old copy back with an old
  database**: that is the rollback it exists to notice. Losing it forgets what was seen;
  the server then trusts the database as it finds it.
- After a deliberate restore of an older database, accounts whose records are behind defer
  mail (`451`, `untrusted_keys`). Stop the server and delete their
  `identity-ACCOUNT.json` files only after checking that no revocation is lost.
- A file that cannot be read or written defers what depends on it (`key_state`).
- It does not help against someone who can write this directory. Two servers on separate
  directories each remember only what they saw.

What a **compromised server** (its process, host or binding key) can do: it receives every
inbound message in plaintext before sealing it, so it can read or copy new mail, seal it
to any key, ignore these checks, alter or drop it. These keys do not let it open mail
already stored, which needs a device's private key. Whoever runs `identity bind` chooses
whose keys read an account's mail, so check the DID with its owner.

Addresses made before migration `0002` have no binding and defer mail until `address add`
is run for them again; keys registered before it are dropped.

## Tenant isolation

Row-level security is the backstop against a query that forgets its tenant (`storage.md`
sections 7.6 and 8.6). It is not the permission model, which is Kith's.

### In the database (migration `0003`)

- Every table of tenant data has the tenant's number (`tenant` itself is keyed on its id),
  `ENABLE` and `FORCE ROW LEVEL SECURITY`, and one policy, `tenant_isolation`, for reading
  and writing.
- The policy reads the setting `openworkplace.tenant` (the tenant's UUID). Unset or empty
  names no tenant: nothing is seen, nothing is written. Anything that is not a UUID is an
  error.
- The store begins every transaction with `BEGIN; SET LOCAL openworkplace.tenant = '…'`,
  reads included, so no session state is left for a transaction pooler to give to someone
  else. Queries still name the tenant themselves.
- Foreign keys are checked without the policies (Postgres does so); they all include the
  tenant, except `account.tenant_no`, which the policy covers.

### In the code

`Store` methods take the tenant: a `TenantId`, or an `AccountScope` (tenant and account),
so a call without one does not compile. An account that is not the named tenant's does not
exist. The few things done without a tenant are the trait `CrossTenant`:

| Need | Path | Gives out |
|---|---|---|
| SMTP: where an address delivers | `openworkplace_route(address)` | for that exact address: tenant, account, address mailbox, whether Inbox too, binding tag |
| SMTP: whether a domain is hosted | `openworkplace_hosts_domain(domain)` | yes or no |
| Admin commands, which name an account | `openworkplace_account_tenant(account)` | its tenant |
| Blob sweep | `openworkplace_claim_abandoned_objects(age, n)` | tenant and object id of abandoned reservations, which it marks; at most 1000 |
| Creating a tenant | an insert under the new tenant's own name | nothing |
| Web sign-in: whose is this identity | `openworkplace_identity_accounts(did)` | for that exact identity: tenant, account, binding tag; at most 16 |
| Queue workers: who has something to do | `openworkplace_outbound_work(n)` | tenant ids only, in random order; at most 1000 |
| DKIM signing and DNS records | `openworkplace_dkim_keys(domain)` | for that exact domain: slot, public key, sealed private key |

These functions (migrations `0003` to `0005`) are `SECURITY DEFINER`, owned by the migrating role, with
`search_path = pg_catalog, pg_temp`, bodies bound to their tables when created, and no
`EXECUTE` for `PUBLIC`. `FORCE` binds their owner too, so that role alone has extra
policies: read `tenant`, `account`, `account_identity`, `address` and `object`, and move an
object that is not live to `deleting`. The sweeper then drops each row in a transaction of that row's tenant.

This replaces the "maintenance role with `BYPASSRLS`" of `storage.md` section 7.6: no
connection bypasses the policies, and a managed Postgres without superuser or `BYPASSRLS`
will do.

### Two roles

| Role | Used by | Setting | May |
|---|---|---|---|
| Owner | `openworkplace migrate` only | `OPENWORKPLACE_DATABASE_OWNER_URL_FILE` | own the tables; needs neither superuser nor `BYPASSRLS` |
| Runtime | `serve` and every other command | `OPENWORKPLACE_DATABASE_URL_FILE` | only what the store uses (listed in `openworkplace-store/src/isolation.rs`) |

The operator creates both roles. `migrate` applies the migrations and grants the runtime
role (named by `OPENWORKPLACE_DATABASE_RUNTIME_ROLE`, else whoever the runtime URL
connects as) its privileges, revoking others on these tables. It refuses a runtime role
that is the owner, a member of it or a superuser. Run it before `serve` and after every
upgrade; `serve` no longer migrates. It holds a session lock, so give it a direct
connection, not a transaction pooler's.

`serve` and the admin commands refuse to start (`unsafe_database`) if the runtime role is
or can become a superuser or a role with `BYPASSRLS`, `REPLICATION`, `CREATEROLE` or access
to the server's files or programs; owns a table or its schema, or is a member of the role
that does; may `TRUNCATE` a table; has a second permissive policy applying to it; or if a
table with a `tenant_no` does not force row-level security, or the schema is behind.
`/readyz` repeats the check: `"isolation": false` and `503`.

### What it does not protect against

The runtime role chooses the setting. A compromised server process, or SQL injection,
can name any tenant it knows, call these functions, and so reach every tenant's rows
within the role's privileges. Unique indexes span tenants, so the role can learn that an
address is taken. Role attributes and policies are what is checked, not the text of
`tenant_isolation`.

### For later migrations and operations

- A new table of tenant data needs `tenant_no`, both `ALTER TABLE` statements, the policy,
  and its privileges in `isolation.rs`. Tests and the start-up check catch a missing one.
- The owner is bound by the policies: a migration that changes data sees **no rows** unless
  the owner is a superuser. It must lift `FORCE` for its tables and restore it in the same
  transaction, or work tenant by tenant.
- The same holds for backups: `pg_dump` as the owner fails; use a superuser or a dedicated
  backup role with `BYPASSRLS`, which the application never uses.
- The definer policies name the owner at the time of `0003`. Moving ownership to another
  role means moving them too.

## SMTP listener

One MX listener (`mail.md` section 4). Every figure is a default of `SmtpConfig`; the
server has no setting for them yet.

### TLS

- STARTTLS (RFC 3207) with rustls and ring, TLS 1.2 and 1.3 only, no client certificate.
  Offered only when `OPENWORKPLACE_TLS_CERT_FILE` and `OPENWORKPLACE_TLS_KEY_FILE` are
  set, and not again inside TLS (`503`). Never required. A non-loopback bind needs the
  certificate or `OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC=true`.
- **Command injection (CVE-2011-0411 class).** If anything follows `STARTTLS` in what has
  been received, the connection is closed with no reply. Bytes arriving later are read by
  the handshake, which they break. After the handshake the session starts from nothing:
  new buffer, no EHLO, no transaction, a new `EHLO` required. Only the abuse counters
  carry over.
- `Received` says `with ESMTPS` and `tls <cipher> (<version>)` (RFC 8314 section 4.3), and
  the sealed arrival record holds the cipher.
- The certificate files are read again on `SIGHUP` and every 60 seconds; changed files
  replace the certificate for new handshakes. A pair that does not parse or match is
  logged, and the one in use stays.

### Limits

| Limit | Default | Reply |
|---|---|---|
| Connections in all | 100 | `421 4.3.2`, closed |
| Connections per client (IPv4 address or IPv6 /64) | 10 | `421 4.7.0`, closed |
| Connections per network (IPv4 /24 or IPv6 /48) | 30 | `421 4.7.0`, closed |
| New connections per client | 60 at once, then 60 a minute | `421 4.7.0`, closed |
| New connections per network | 240 at once, then 240 a minute | `421 4.7.0`, closed |
| A whole command line, however slowly typed (RFC 5321 section 4.5.3.2.7) | 5 min | `421 4.4.2`, closed |
| TLS handshake | 60 s | closed |
| Session age, after which no further command is taken | 1 h | `421 4.4.2`, closed |
| Pause during DATA (RFC 5321 section 4.5.3.2.5) | 3 min | `421 4.4.2`, closed |
| One message's DATA | 10 min | `421 4.4.2`, closed |
| DATA rate, in each 60 s window on its own | 500 octets/s | `421 4.4.2`, closed |
| Messages in memory | 16 | `451 4.3.2` at DATA |
| Of those, per client | 4 | `451 4.7.0` at DATA |
| Of those, per network | 8 | `451 4.7.0` at DATA |
| Recipients per transaction | 100 | `452 4.5.3` |
| `RCPT` commands per session | 1000 | `421 4.7.0`, closed |
| Unknown recipients per session | 5 | `421 4.7.0`, closed |
| Refused commands (`5xx`) per session | 20 | `421 4.7.0`, closed |
| Commands other than `RCPT` and `QUIT` since the start or the last accepted message | 100 | `421 4.7.0`, closed |

A refused connection costs nothing of the rate. Rates are counted in the process, for at
most 20,000 clients and as many networks; past that some are forgotten. Behind something
that hides the sender's address (a proxy, or Docker's port forwarding on some systems) all
senders count as one client.

## Kith dependency

Until Kith's `openworkplace-phase1` branch is pushed and tagged, the workspace depends on it
by path: `../../kith-openworkplace` (the local worktree). Replace this with a git
dependency on the tag before anyone else builds the project; CI and the Docker build need
it too.

## Second slice (M1b): sign in and read mail in the browser

> Open the web app, create a passkey account, add this browser as a device, receive mail
> and read it in the browser, with remote content blocked. Done when a headless-Chrome test
> with a virtual passkey does exactly that against the running server and Docker image.

| Part | Decision |
|---|---|
| Hub | The trial and Docker image embed `kith-hub` (feature `embedded-hub`) on the app's own origin, with browser sign-up on. An external hub (`accounts.cartercole.net`) needs Kith K6 (browser device joins across origins) and comes later. |
| Sign-in | The server is the OIDC client of the hub (code flow with PKCE, a backend for frontend). The browser holds only a `HttpOnly`, `SameSite=Strict` session cookie; state-changing requests also need a same-origin check. |
| This browser as a device | The client makes a signing key and an X25519 receive key, joins them to the identity through the hub's join flow (§7.13: the person approves with their passkey), and uploads a signed receive-key record, which the server verifies against the key log as for any device. |
| Session bound to a device | The session counts for mail only after the browser signs a server nonce with its device key and the device is active in the key log. The API returns key wraps for that device only. |
| Accounts | In trial mode the first sign-in creates the account, binds it to the identity and gives it an address on the trial domain. Otherwise an administrator creates it. |
| API | JMAP: session, `Mailbox/get`, `Email/query` (by mailbox, newest first), `Email/get` with a `sealed` property (object ids and this device's wraps), and blob download, under `https://apps.cartercole.net/ns/jmap/sealed`. |
| Client | `openworkplace-web`, Leptos rendered in the browser. It decrypts with Kith's vault in WASM, sanitizes with `openworkplace-sanitizer`, and shows the result in a sandboxed `iframe` without scripts under a strict Content-Security-Policy. Remote content is listed, never loaded. |
| Build | `cargo` and the `wasm-bindgen` CLI (the version in `Cargo.lock`), no bundler; the server serves the built files. |

Known limits of this slice: device keys are bytes in the page's memory, not
non-extractable WebCrypto keys ([Keys](#keys-in-the-browser)); a new browser sees only mail
that arrives after it joins; no offline replica, one hub. More under "Web client" (writing
and sending came after this slice).

## Web client

`crates/openworkplace-web`, built by `scripts/build-web.sh` into static files that the
server serves from `OPENWORKPLACE_WEB_DIR`.

| Part | How |
|---|---|
| Shared with the server | Opening and checking the sealed parts (`openworkplace_types::open`), the binding message (`openworkplace_types::binding`), and reading a raw message into sanitized body parts (`openworkplace_sanitizer::message`) are one code, used by the command line and the browser. |
| Logic | What the server says, what the browser's keys sign and how a message is shown are in modules without browser calls, tested natively. The interface, a small `js/glue.js` (fetch, IndexedDB, a cross-tab lock) and `js/pdf-host.js` (the PDF frame) exist only on wasm32. |
| Signing | A join is signed only after the event is checked to add exactly this browser to the signed-in identity; the binding message is built here. A join counts once the key log, verified in the browser, lists the key. |
| Receive keys | A record is valid 30 days; the next one, with a new key, is registered on a visit within 7 days of the end. A private key is stored before its record is sent. Old keys stay. |
| Showing mail | The sanitizer's output, with links made inert, goes into `iframe sandbox="" srcdoc` with its own `default-src 'none'` policy, under the page's. Remote references are listed with tracking pixel and tracker labels; links are listed with their full addresses and open only when chosen. |
| PDF preview | PDF.js, vendored, in `iframe sandbox="allow-scripts"` with its own policy ([files.md](files.md#pdf-preview)): the one JavaScript island so far. |
| Skins | Colours, radius and fonts are CSS custom properties; light and dark follow the system. |
| Proof | `scripts/web-smoke.mjs`: headless Chrome with a virtual passkey signs up, joins, receives the sample and an SMTP message and reads them; with a second account in a second browser profile it composes, replies, reply-alls and forwards, sees delivery states and a bounce, finds what was sent only sealed in the database, blobs and log, and a draft in no browser storage. The two then share a mailbox (below). No browser sends a request to another host (DevTools Network domain). |

### Keys in the browser

`js/glue.js` keeps the device's signing key, its receive keys and the shared mailboxes'
ring keys in IndexedDB, each record sealed with AES-256-GCM under a wrapping key that
WebCrypto made **non-extractable** and that is stored beside them as a key object. The
record's name is authenticated, so records cannot be swapped.

| Protects against | Does not protect against |
|---|---|
| Reading key bytes out of the database: a storage dump, a backup tool or extension that copies IndexedDB values without running the app's code, a bug that echoes stored values | A script running on the app's origin (it may use the wrapping key), a compromised server, or someone with the whole browser profile and the means to use it (the browser keeps the wrapping key's bytes there, protected only as it protects that profile) |

**Why not non-extractable signing and receive keys.** Kith's vault signs and agrees on keys
synchronously (`vault::Signer::sign`, `vault::hpke::X25519Secret::dh`), and WebCrypto
answers only asynchronously. **Kith change needed:** asynchronous forms of both traits
through everything that calls them (key events, receive-key records, grant operations,
shares, wrap opening), or a two-step form that returns the bytes to sign or the peer keys
to agree with and takes the results back. Then new browsers make Ed25519 and X25519 keys
non-extractable from the start, and existing ones import their bytes that way once.

**Migration.** On its first visit after the upgrade a browser seals what it holds
(database version 2) and stays the same device; nothing is asked of the person. An earlier
client cannot open the new database, so rolling the web client back leaves those browsers
unable to use their keys until it is rolled forward again. Plain copies written before may
stay in the browser's storage files until it compacts them. A record that no longer opens
is reported, and the person is offered to start again with new keys; nothing is
overwritten without that.

### Writing and sending

| Part | How |
|---|---|
| Screens | Compose, and Reply, Reply all and Forward on an open message, in the reading pane. From is one of the server's identities (`Identity/get`); To, Cc, Bcc, subject, a plain text body and attached files. Sandbox mode is said on the screen. |
| The message | Built in the browser (`compose`, tested natively with property tests). An address exists only once checked (ASCII dot-atom local part; a domain in other letters becomes A-labels), names and the subject lose controls and bidirectional overrides and are atoms, a quoted string or RFC 2047 words, identifiers that are not plain are dropped, and the body is 7bit or quoted-printable. `Date` and `Message-ID` are the server's. |
| Replying | `Reply-To`, else `From`; one's own message goes to its recipients again. Reply all copies in To and Cc without the account's own addresses. `In-Reply-To`, and `References` as the original's (or its one `In-Reply-To`) plus its id, at most 20. |
| Quoting (R4) | Plain text walked out of the sanitizer's render tree, never the original's HTML: no element, attribute, link destination or image reference goes along. Elements hidden by their own `display:none` are left out. Text that is itself an address stays text. The person sees all of it before sending. |
| Sending | Upload, then `EmailSubmission/set`. The upload is remembered with the draft, so sending an unchanged draft again after an unknown outcome sends once. The saved draft is removed with it. |
| Attachments | `multipart/mixed` built in the browser: base64 parts under RFC 2231 names, the text quoted-printable so that no line of it is a boundary. A received message's files are listed and saved to disk, never shown in the page; a forward takes them along. |
| Delivery | There is no push: while a recipient is on its way (or a bounce is due) the client asks again, from 1 s to 30 s apart. Sent rows and the open message show queued, retrying, captured, relayed (and cleartext), delivered, failed, expired; bounces are labelled in the Inbox and opened from the sent message. |
| Drafts | Saved a moment after each change, sealed to the account's devices, with their attachments ([drafts.md](drafts.md)); the Drafts mailbox lists them. One is open at a time. What is not saved yet is in memory only: the browser asks before the page is left, and discarding takes two steps. Nothing writes a draft to browser storage; form fields ask for no autofill. |
| Keyboard | `c`, `r`, `a`, `f`, and Ctrl or ⌘ + Enter to send. Single keys never act in a field, and all can be turned off (WCAG 2.1.4; kept in `localStorage`). Enter in a field sends nothing. |

The server is trusted to serve this program: a compromised server can serve another one
that reads the keys. Nothing yet lets a person check the files they were given.

### Shared mailboxes

| Part | How |
|---|---|
| One code | What a device signs, seals, checks and keeps is `openworkplace_types::sharing` (wasm32), used by the web client and by the server's tests: operations, inbound records, shares by history choice, the first ring, adding a member, rekeying, following the grant log, verifying a person's keys and accepting shares. What the interface decides (`openworkplace_web::team`) is tested natively. |
| Screens | An account list above the mailboxes; **Shared mailboxes** with one's identity fingerprint, the organisation (the custody choice with its warning), creating a mailbox, members with role and sending rights, adding one, removing, devices waiting for keys. A due, missing or lost key is explained above the mailbox's mail, with the button for a manager. |
| Trust | The sharing log is replayed and verified in the browser, and refused if shorter than or different from what the browser saw before. Stewards, remaining readers and grant versions come from it, not from the server's summaries; node ids are computed in the browser. A person's keys are verified against their identity. A share is taken only from the identity itself or a steward in the log. |
| Adding | The address-to-identity answer is the server's word, so the person compares a fingerprint (the first 128 bits of SHA-256 of the DID) and ticks that it matches; the keys are sealed only to that identity. |
| Removing | One change revokes and starts a new lineage, shared to every remaining reader whose keys verify; others are listed as waiting. "Access only" revokes alone, which defers mail until a manager replaces the key. |
| Keys kept | Opened ring keys, the share ledger, log heads and each mailbox's organisation, in IndexedDB beside the device keys, changed under a cross-tab lock. |
| Sending | **From** lists one's own addresses and, for each right held on another, "send as" or "on behalf" (`Identity/get`, `sealedRights`). On behalf adds `Sender`. A reply in one's own mail goes to a shared address that wrote it; inside the shared mailbox that address is oneself. A permission withdrawn while writing is said, and nothing else is chosen unseen. |

Added to the server for this: `GET /api/directory?did=` (a manager has to give the
remaining readers a new key, and knows them only by DID), the device scope records beside
`GET /api/shares` (the share check takes them), and `sealedRights` in `Identity/get`.

Known limits of shared mailboxes in the browser:

- No screen delegates one's own address, sets device scopes, leaves a mailbox, or manages
  send-only delegates of a mailbox one does not read.
- No weekly epoch or 30-day lineage schedule: a new epoch starts only when a member is added
  with no past (or a recent one older than every key), a new lineage only when due, lost or
  on removal.
- Keys are taken, and a due key noticed, only when the app is refreshed (there is no push).
  A rekey waits for a manager to press the button.
- The browser cannot know what history another person's device was given, so it relies on
  the server to hold a sharer to it. A pinned log head lives in this browser only.
- Fingerprints are compared by eye; confirmations are not remembered.
- A recovery kit is given keys as other receive-only devices are, but no screen opens them
  with a kit. This is not covered by a test.

Known limits:

- **Keys.** Any script on the origin can use and read them
  ([Keys in the browser](#keys-in-the-browser)); the browser may evict
  that storage (the app does not ask for persistent storage), and then the browser joins
  as a new device and cannot read earlier mail. Signing out keeps the keys, so on a shared
  computer they stay until site data is cleared. The lost device stays in the key log
  until revoked; nothing in the app revokes or lists devices.
- **Receive keys** are renewed only when the app is opened (or reloaded). After 30 days
  away, mail is deferred until the next visit if no other device has a key.
- **Reading.** No inline (`cid:`) images (they are listed as files), attachment
  previews, remote-image loading, search,
  marking as read, threads or paging beyond "Show older messages"; new mail is listed only
  on request. A message's links cannot be clicked inside the frame.
- **Writing.** Plain text only (the editor islands come later). No quoted HTML or
  "forward as attachment", inline images, signatures, display name for the sender,
  address completion, undo or cancel of a send, or marking as answered. A save that
  fails is tried again only after the next change. What drafts do not do yet is in
  [drafts.md](drafts.md#left-out). The browser's own spelling service may see what is
  typed. A delivery report is found only among the newest 250 messages of the Inbox, and
  states only for the newest 100 submissions of the last 30 days.
- **Verification.** The browser checks that sealed parts belong together, not who made
  them; the authentication results shown are the server's. The key log it checks comes
  from the same server.
- No offline use (the manifest only makes the app installable), no translation, tested in
  Chrome only. The module is about 4.1 MB (1.45 MB gzipped), and the first PDF preview
  fetches about 2 MB of PDF.js more; the server does not compress.

## Web app and JMAP

The server side of M1b. The HTTP API is in [web-api.md](web-api.md).

| Part | How |
|---|---|
| Listener | `OPENWORKPLACE_APP_LISTEN` serves health, files and, with the hub, the app. Beyond loopback it needs an https `OPENWORKPLACE_PUBLIC_URL` or `OPENWORKPLACE_APP_ALLOW_INSECURE_PUBLIC=true`. It speaks plain HTTP/1.1; TLS is a proxy's. [Limits](#web-listener-limits). |
| Headers | A strict CSP and the usual headers on the app's own responses. The PDF frame's files under `/pdfjs/` differ as [files.md](files.md#pdf-preview) says. Hub responses pass unchanged, with the hub's per-page policy. |
| Hub | `kith-hub` behind the feature `embedded-hub`, in the same process, called without a socket for the token, JWKS and key logs. Its data (SQLite, signing keys, logs) is a directory made with mode 0700. Only the routes in [What the hub exposes](#what-the-hub-exposes) are served. |
| Sign-in | Code flow with PKCE; the sign-in's `state`, `nonce` and verifier are derived from a secret in a short-lived cookie. ID tokens are EdDSA, checked against the JWKS. |
| Sessions | Rows in `web_session` under row-level security, 12 hours, found by `TENANT.SECRET`; only the secret's hash is stored. Binding to a device replaces the secret. |
| Mail routes | Every request checks that the bound device is still in the key log (seen within half of `OPENWORKPLACE_KEY_LOG_MAX_AGE_SECS`), and returns wraps only for receive keys that device signed. |
| CSRF | `SameSite=Strict`, a custom header, and `Sec-Fetch-Site` and `Origin` must be this origin. |
| Trial | A first sign-in creates a tenant and account, binds it to the identity and adds a random address on `OPENWORKPLACE_TRIAL_DOMAIN`. |

A database writer could forge a session row and read what the database holds anyway
(metadata and ciphertext); it still cannot open mail or add a recipient key.

Not built: `/readyz` runs the isolation check for whoever can reach the listener (within
the request limit); an account removed from the hub keeps its session until it expires if
its log stays; no JMAP push, `/changes`, or `Email/set`.

### Health check

`openworkplace healthcheck` asks `/readyz` of the server running with the same settings
(the health listener if `OPENWORKPLACE_HTTP_LISTEN` is set, else the web listener, a
wildcard address on loopback) and exits 1 unless it answers `200`. The Docker image runs
it every 30 s. It does not try SMTP. Docker only marks the container unhealthy; it
restarts nothing for that.

### Web listener limits

`OPENWORKPLACE_APP_LIMITS` changes them, as `name=count/seconds` for a quota (`0`: off) and
`name=number` otherwise, separated by commas. A quota allows that many at once and refills
evenly; over it the answer is `429` `rate_limited` with `Retry-After`. A client is an IPv4
address or an IPv6 /64.

| Counted | Per client (name, default) | Per account (name, default) |
|---|---|---|
| Every request | `requests` 1200/60 | |
| Starting or finishing a sign-in (`/auth/…`, the hub's passkey sign-in) | `signin` 60/600 | `account-signin` 30/600 |
| Starting a sign-up, checking its recovery key, opening an invitation | `signup` 30/3600 | |
| Reading and binding the session | `session` 300/60 | `account-session` 120/60 |
| Publishing a key log | `keylog` 60/3600 | |
| Uploads | `upload` 600/3600 | `account-upload` 200/3600 |
| File parts | `file-part` 8192/3600 | `account-file-part` 4096/3600 |
| Messages sent (`EmailSubmission/set`), besides the [recipient limits](#envelope) | `send` 600/3600 | `account-send` 120/3600 |
| Sample messages | `sample` 60/3600 | `account-sample` 20/3600 |

| Limit | Name, default | Then |
|---|---|---|
| Sessions of an account at once | `sessions-per-account` 20 | the oldest ends |
| Connections in all | `connections` 512 | `503`, closed |
| Connections per client (not behind a proxy) | `connections-per-client` 64 | `503`, closed |
| The head of a request, and an idle connection | `header-seconds` 15 | closed |
| One request, its body included | `request-seconds` 60 | `408`, closed |
| One upload | `upload-seconds` 600 | `408`, closed |
| A connection's age, after which it takes no further request | `connection-seconds` 900 | closed |

Behind a reverse proxy set `OPENWORKPLACE_APP_BEHIND_PROXY=true`: the client is then the
last `X-Forwarded-For` entry, which that proxy appends, for these limits and the hub's. Set
it only when every request comes through the proxy, or a client names itself.

Counts live in the process: they start again with it, and two servers count apart. At most
50,000 are kept; past that some are forgotten. The hub's own limits apply besides (sign-up
5 an hour, sign-in 20 a minute, per address). Clients behind one address translator share
its quotas. A response a client reads slowly is bounded only by the connection's age and
the upload time after it.

### Who may sign up

`OPENWORKPLACE_SIGNUP` is `open` or `invite`; unset, it is `open` in trial mode and
`invite` otherwise. With `invite`, `openworkplace invite create` (`--days`, 7, at most 90)
prints a link. Opening it gives the browser a cookie that the hub's sign-up page and steps
require; the step that makes the identity uses the invitation up, so one link makes one
identity. Only the code's hash is stored (table `signup_invitation`, the server's, under no
tenant). An invitation makes an identity, not an account: outside trial mode an
administrator still binds the account (`identity bind`). There is no list or withdrawal
yet; delete the row, or let it expire.

### What the hub exposes

Of the embedded hub only the routes its pages and the web client use are passed on:
discovery and keys, sign-up, passkey sign-in and sign-out, the account page and its TOTP
set-up, key logs, joining a device, signing in with a phone, and the proof-of-work the
sign-up page sends. Every other path of the hub answers `404`: among them its token
endpoint (the server calls it in process), client registration, terminal enrolment,
challenge and token routes, profiles, grants, blocks and the operator's API. So the Kith
command line cannot sign in or enrol against this hub.

`PUT /v1/kel/{did}` is passed on only for an identity the hub already holds a log of (to
publish a revocation or a new device) or that an account here is bound to. A log made
elsewhere therefore reaches the hub after `identity bind`, not before. Someone who has an
identity can still grow its log, within the request limit and the hub's size limit.

## Outbound mail

The server side of sending (`mail.md` sections 5, 6 and 9; decisions D5 to D11, D15,
D18 to D21 and D24). The compose screen is under "Writing and sending" in "Web client". The
API is in [web-api.md](web-api.md#sending-mail).

### What is sealed

Outbound mail is not end-to-end encrypted: SMTP needs the server to read it. The server
holds it in plaintext only in memory.

| Kept | Form | How long |
|---|---|---|
| Upload | XChaCha20-Poly1305 under the key in `OPENWORKPLACE_OUTBOUND_KEY_FILE` | until submitted, at most 1 h |
| Queued message (`Bcc` stripped) | same | until every recipient is final, then deleted in that transaction |
| Its header section, for bounces | same | until no report is owed; a bounce that cannot be filed is given up after a day |
| Remote reply texts | same (a peer may quote the message) | with the submission, 30 days after it is queued once finished |
| DKIM private keys | same | until removed |
| Sent copy and bounces | sealed to the account's devices, by the ingest path | as any mail |
| Readable | envelope sender and recipients, sizes, times, states, reply codes, hosts, TLS state | with the submission |

Each ciphertext is bound to its purpose, tenant, account and row. Deleted rows persist in
Postgres's dead tuples and WAL until vacuumed and recycled, as ciphertext; someone with
those **and** the outbound key can recover them. A compromised server reads all outbound
mail, and with the key signs for every hosted domain.

### Envelope

`MailService::may_send_as(account, address)` says whether an address (with any `+tag`) is
the account's own, which is all a person needs to send from their own account. Anyone
else, a member of a shared mailbox included, also needs a grant on the address's
`Identity` node ([Shared mailboxes](#shared-mailboxes-and-send-as)). `From` is parsed strictly (one plain mailbox, so no
receiver can read another author); `MAIL FROM` is the author (D9, personal stream);
`Bcc` and server-only fields are removed; recipients are checked addresses, so nothing a
client sends can add to a command line or header. Limits: 36 MiB (D24), 100 recipients per
message, 100 per hour and 500 per day per account, counted under the account's row lock.

A submission commits in one transaction: the sealed Sent copy, the queue rows and the
removal of the upload, so a repeated request sends nothing twice.

### Queue

One row per recipient (D15). A worker claims the due recipients of one submission and
domain (all domains in relay mode) with `FOR UPDATE SKIP LOCKED` and a 20-minute lease;
tenants are served in random order, eight batches at once. Three lost leases freeze a
delivery. Retries after an answer: 2, 5, 10, 15, 30 min, 1 h, 2 h, then every 4 h;
unreachable: 5, 15, 30 min, 1 h, 2 h, then 4 h; both within a fifth either way. Delay
reports at 4 and 24 hours, expiry (`4.4.7`) after 5 days. A crash after the peer's final
reply and before it is recorded sends again (RFC 1047). Bounces (RFC 3464 in
`multipart/report`, D19) are filed straight into the sender's mailbox, never sent.

Tables `upload`, `submission`, `delivery` and `dkim_key` force row-level security like the
others.

### Delivery and modes

Recipients on a hosted domain are delivered through the ingest path in every mode, sealed
to their devices; an unknown one fails. For other domains:

| Mode (`OPENWORKPLACE_MAIL_MODE`) | What happens |
|---|---|
| `sandbox` (default, D21) | Recorded as `captured`, with the DKIM selectors it was signed with. No DNS lookup, no connection. |
| `relay` | STARTTLS or implicit TLS, always, with a verified certificate; `AUTH PLAIN` inside TLS only. A refused sign-in or TLS failure waits and never bounces. |
| `direct` | MX by RFC 5321 section 5.1 (implicit MX, null MX, aliases followed); loopback, private and reserved addresses are never contacted; STARTTLS when offered, the certificate checked and the outcome recorded; one cleartext retry after a failed handshake unless `OPENWORKPLACE_OUTBOUND_REQUIRE_TLS`. |

### DKIM

`rsa-sha256` (2048 bits, signed with ring) and `ed25519-sha256`, `relaxed/relaxed`, the
header set and oversigning of `mail.md` section 5.5, `t=` and a 7-day `x=`, slots
`openworkplace-r1` and `-e1`, signed at each attempt. Destinations under `yahoodns.net`
get RSA only (D8). Keys are made by `dkim generate`, or at start for the trial domain, and
published by `dns records`. A domain's selectors have one owner; the lookup by domain
crosses tenants because trial accounts, each a tenant, share one domain.

### Not built

- **TLS policy:** no MTA-STS, DANE, REQUIRETLS or TLS reports on sending (D10).
  Opportunistic delivery can be stripped to cleartext by an active attacker.
- **Direct mode:** IPv4 only; no per-destination concurrency, backoff or pause; no
  connection reuse; no `mail doctor` preflight; no check that the domain's DNS records are
  published before sending (the report's rule for hosted tenants).
- **Domains:** ownership is not verified; whoever runs the admin commands assigns
  addresses and keys. No key rotation into the second slots.
- **Submission:** no ports 465 or 587 (D18), no `Email/set`, drafts, delayed send,
  `/query`, `/changes` or push; no SMTPUTF8 addresses or header text.
- **Reports:** incoming bounces from other servers arrive as ordinary mail and are not
  matched to submissions; no DMARC or TLS aggregate reports (D20), forwarding or ARC (D6).
- **Abuse:** the limits count recipients only; no domain warm-up, suspension or
  authentication-rejection handling.
- The Sent copy's thread is its own; local recipients see authentication results `none`.

## Shared mailboxes and send-as

Steps 1 to 6 and 8 of [shared-mailboxes.md](shared-mailboxes.md#12-build-order), on the
server; the API is in [web-api.md](web-api.md#shared-mailboxes-and-send-as).

| Where | What |
|---|---|
| `openworkplace-types::shared` | node ids and the signed inbound-key record (wasm32) |
| migration `0006_shared.sql`, `openworkplace-store` | the org, the stored grant log, rings, inbound records, sealed shares, device scopes, history grants; all under row-level security |
| `openworkplace-mail::grants` | the follower, the decision (Kith's two Cedar engines), checks of every change, rekey detection, the key mail is sealed to |
| `openworkplace-mail` | ingest seals a shared mailbox's mail once, to the ring's inbound key; a person's mail is not sealed to a device limited by a scope |
| `openworkplace-outbound` | `submit_as`; permission checked again before each delivery attempt |
| `openworkplace-server` | the routes, JMAP with several accounts, trial org custody, `org` commands |

### The log

One replica per tenant org, looked at every 5 s, before a decision if older, and after
each write. Nothing is decided when the newest heartbeat is over 120 s old, when an entry
is skipped, or when the hub's log is shorter than or forks from the entries stored here;
after a restart those are replayed first. A fork or skip stays until the process is
restarted (and the stored log is looked into); a shorter log is followed again once the
hub's reaches the stored one.

**Replay and today's settings.** Kith replays a log with the key states each entry cites,
but judges set memberships, submitters and administrators as they are now, which could
skip old operations. This server depends on none: the replicas get an empty directory and
no submitter, and set subjects and submitters are refused before sequencing.
`openworkplace-mail/tests/grants.rs` revokes the actor's device, rotates the org's manage
key and restarts, and every operation stays. Anything later that grants to sets, lists a
submitter or uses Kith's administrator role must first make Kith record those at each
position.

### Where this differs from the design

| Design | Built | Why |
|---|---|---|
| Rows stored as pending, then activated | The request is checked, sequenced, then stored in one transaction; sent again it completes | The operations are idempotent, and a ring behind the log defers mail |
| Org signs the first admin's grant on `Account::"shared"` (section 4) | No grant on the container; `tenant_admin` lists who may ask the org to sign, bound with the binding key | The later decision: admins hold rights only over mailboxes they are added to |
| Browser signs the creator's manager grant (6.1) | The org signs it when the mailbox is made | The creator holds no right to sign it with |
| Person container owned by the person, identity created by the org (6.6) | The org makes the container; the person signs the `Identity` node into it | In Kith the org is not the owner under an owned node, so it cannot create there; this keeps its key out of personal identities |

### Not built, and limits

- **Admin-held org keys** (step 9): the choice is a recorded setting with no effect.
- **Cross-tenant restriction** (step 9): grants to people of other tenants are always
  allowed. External hubs and chartered tenants (G7) are not followed.
- Which devices were given a ring's key, the newest lineage and the newest key sealed to
  are remembered in the [key state](#key-state), so deleting share rows does not hide a
  device revocation and a ring does not go back (a revoked *grant* is in the signed log in
  any case). A key shared by a server without that state, or before this was added and
  already deleted, is not known.
- A device with no history grant on record counts as holding all history.
- The hub rereads a whole log for each heartbeat, replicas are rebuilt at start, and
  every ring is checked each round: fine for a trial, not for large logs.
- A delegate's uploads share the owner's upload quota. A bounce for a shared mailbox
  that waits for a new key is given up after a day, like any bounce that cannot be filed.
- Admins find people by address (`GET /api/directory`), in any tenant, rate limited.
- Shared addresses outside trial mode: only on the domain of the administrator's own
  address; there is no domain verification.

## Files

Documents and folders (R5) with version history (R17). The design is
[files.md](files.md); the API is in [web-api.md](web-api.md#files).

| Where | What |
|---|---|
| `openworkplace-types::files` | sealed name and info records, sealing and opening content in parts (wasm32) |
| migration `0008_files`, `openworkplace-store` | the tree, versions, parts, wraps and folder shares, under row-level security; a change commits only on the file state and keys it was made from |
| `openworkplace-server` (`web/app/files`) | the JMAP capability, part upload and download, shared folders |
| `openworkplace-web` (`files`, `preview`, `app/files`) | the screens |

| Decision | Why |
|---|---|
| A shared folder is a container account with its own ring and a `Mailbox` node in the owner's person container | reuses the shared-mailbox grants, keys, shares and rekey as they are; Kith's hub knows no other family |
| Files stay in the owner's account; sharing wraps content keys again | sealing contexts never change |
| PDF previews are PDF.js in a sandboxed frame of opaque origin ([files.md](files.md#pdf-preview)), replacing the `hayro` crate | the owner approved the island; the module shrinks from 9.2 MB to 4.1 MB, a hostile file is parsed outside the app, text can be selected, and CJK character maps come along; the cost is vendored JavaScript to keep current |

## Known gaps in the first slice

- **Recipient keys** (see "Recipient keys"): an administrator imports records (devices
  cannot upload them, and the Kith CLI cannot make them); one hub, no witnesses, and logs
  are fetched only when mail or a command needs them, so a revoked device's wraps are
  deleted only then. The binding key cannot be rotated.
- **Hub charters and DPoP** are not enforced by the server yet; grants are
  ([Shared mailboxes](#shared-mailboxes-and-send-as)).
- **No spam filtering.**
- **SMTP abuse.** Enough networks can still fill the connections or message slots: two
  /24s or /48s sending just above the minimum rate hold all 16 message slots for up to 10
  minutes, and four can hold all 100 connections for up to an hour. Not built: shorter
  timeouts under load, a greeting delay, per-hour limits on messages across sessions, and
  settings for these figures.
- **TLS** is opportunistic only: no MTA-STS or DANE publication is served, no implicit-TLS
  or submission ports, one certificate for every name.
- **Tenant isolation** is not yet tested behind a real transaction pooler (PgBouncer must
  allow protocol-level prepared statements, `max_prepared_statements`); there are no
  per-tenant limits or `statement_timeout`.
- S3 and threading are not built.

## Status

M1a, M1b, M1c, the first slice of Files and the first hardening pass are done and merged;
attachments and drafts ([drafts.md](drafts.md)) are done. `scripts/smoke.sh` passes, and
`scripts/web-smoke.mjs` passes against the server run from source and, with attachments and
drafts, against a fresh Compose stack's Docker image
(`WEB_SMOKE_URL=http://localhost:8080 WEB_SMOKE_SMTP=2525 node scripts/web-smoke.mjs`):
sign-up with a passkey, the browser joined as a device, mail read, composed, replied and
sent (sandbox mode), drafts saved and attachments sent and downloaded, shared mailboxes
with members, history, removal, rekey and send-as, and files with upload, versions,
previews (PDF.js included) and folder sharing, with two accounts and three browsers.
Against a running stack it does not look inside the database and blobs, and upgrading a
volume from an earlier version to this one has not been tried.

Outbound mail is tested against a fake SMTP server on loopback only; it has not delivered
to a real one.
