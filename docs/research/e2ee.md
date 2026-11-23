# End-to-end encryption and the organisation compliance hooks

Research report for "Kin" (working name), written 2026-11-22. Topic owner: the E2EE architecture of the whole
suite and the mechanism by which an organisation can turn access on. Sections 0 to 6 were drafted by a first
research agent; a second agent wrote sections 7 to 18 and brought section 1 in line with them.

## 0. How to read this

Marks used on every important claim:

| Mark | Meaning |
|---|---|
| **[V]** | Verified in this session by reading the primary source named beside it (a URL fetched today, or `file:line` in a local checkout) |
| **[V, secondary]** | Read today, but in a search result or a secondary page, not at the primary source |
| **[R]** | Recalled from training data, not re-read today. Treat as probably right, check before it becomes a commitment |
| **[A]** | An assumption or a design proposal of this report |
| **[E]** | An estimate (arithmetic from stated inputs, not a measurement) |

Local sources are cited as `kith:<path>:<line>` (checkout at `/Users/carter/Code/kith`, tag `v0.3.0`, commit
`ff34a00`), `pvlt:<path>:<line>` (`/Users/carter/Code/ai/opensourcepiiserver`, workspace version 0.2.0) and
`drive-mind:<path>:<line>` (`/Users/carter/Code/ai/drive-mind`). Sibling reports read: `jmap.md` and
`conventions.md` (by the first agent); `kith.md`, `mail.md`, `product.md`, `cryptpad.md`, `cloud.md`,
`collab.md` and `client.md` (both revised while this was written; their current revisions build on this
report's drafts), the storage agent's drafts, and the updated `requirements.md` with the owner's answers (by the
second agent). `dns.md`, `storage.md`, `tracking.md`, `ecosystem.md`, `offline.md`, `versioning.md`,
`realtime.md`, `api.md` and `hosting.md` did not exist yet; where this report touches their topics (R15 to R21)
it states the constraint sealing imposes and leaves their choices to them.

Things that could not be done: read the PDFs of two cryptanalysis papers (ePrint returns 403 to scripted
clients), so their details rest on the abstracts, the CVE records and the authors' project page; use the GitHub
API (rate-limited from this address), so GitHub facts come from `raw.githubusercontent.com` files and rendered
repository pages; find WAICT at the IETF (the datatracker has no document or group of that name), so its status
comes from the `waict-wg` GitHub organisation and Mozilla's announcement.

### 0.1 The requirement and its readings

The owner's words (requirements.md, message 7): "E2e encryption so server doesnt have anything decoded. (its a
setting allow hooks for orgs to turn it on if they want so they can do compliance logging or such)". Message 8
adds: "Cryptpad can also give inspiration for the end to end".

| Reading | What "it" is | What changes |
|---|---|---|
| **A (confirmed)** | Sealed is the default. "Turn it on" = an organisation turns *access* on | Sealed mode is built first-class; hosted features are an opt-in reader. This report is written for A |
| **B** | End-to-end encryption is the setting; the default is a server that can read; organisations that turn E2EE on get hooks so compliance logging still works | Same mechanisms, different default and build order: hosted mode ships first and carries the standard JMAP/IMAP surface; sealed mode and the SDK come second. Nothing in the format changes, because section 1 makes "hosted" a recipient list, not a second storage format |
| **C** | "Hooks" are event hooks (webhooks, an audit stream), not key access | Only the metadata audit stream and the client event hooks of section 8.6 are needed; the key-escrow options are dropped. The org learns who did what and when, never content |

**The owner confirmed reading A on 2026-11-22**: "Sealed by default. The server stores only ciphertext. An org
can switch on a visible compliance key or a hosted mode to get server-side search, compliance logging and IMAP."
(requirements.md, "Decisions the owner confirmed"). The same answer confirms Apache-2.0 (so AGPL crates such as
`sieve-rs` are out and Kin writes its own rule engine) and allows sandboxed JavaScript editor islands. Readings
B and C stay satisfied by the same format: B is an organisation choosing hosted mode (H4 in section 8), C is H0
and H5.

---

## 1. The recommendation in one page

**One sentence.** Every object is stored sealed under a per-object key; that key is wrapped to a *keyring* (a
Kith vault group keyring) whose readers are listed in a signed, hash-chained membership log; "sealed",
"organisation can read", "organisation key service" and "hosted" are four *reader lists* over the same bytes,
not four storage modes.

```
 did:kith identity ── KEL ── devices: {signing key, xkey (X25519, later +X-Wing)}          Kith v0.3.0
        │                                  ▲ seal temporal key (HPKE)                        (exists)
        ▼                                  │
 ACCOUNT RING  (Kith GroupKeyring: lineage, revision used as an epoch; skip ratchet)
   epoch record (signed, chained): inbound public key · wrapped inbound private key · readers[]   NEW
        │                 ▲ server seals each inbound message key to the epoch inbound public key (HPKE)
        │                 ▲ other users seal shares to it (one seal per person, not per device)
        ├── mail objects: CEK ──HPKE or symmetric wrap──▶ epoch key;  raw + doc + summary sealed under CEK
        └── COLLECTION RINGS (folder, calendar, address book, notebook, document): own lineage/epoch
               child ring key wrapped under parent epoch key (cryptree); objects: CEK wrapped under ring
 readers of a ring (always visible to every member, always signed):
   owner devices │ recovery kit │ other people │ public links │ org compliance agent │ org key service │ host agent
```

| # | Decision | Recommendation | Strongest alternative, and why it loses | Confidence |
|---|---|---|---|---|
| D1 | Storage format | One native sealed format for every app: `pvlt`-style 104-byte header, HKDF-derived per-object key with a key commitment, STREAM chunks, padding (section 5). OpenPGP only at the boundary | OpenPGP as the at-rest format (Proton, Stalwart, Posteo). Loses: headers stay readable unless RFC 9788 wrapping is applied and then ordinary clients show placeholders anyway; no seekable large blobs; no commitment or padding; files, calendars and documents need a second format regardless | High |
| D2 | What "hosted" means | Hosted = the server's own *host agent* is a reader of the ring (H4, section 8). Data is still ciphertext at rest under per-account keys | A separate plaintext storage path. Loses: two code paths, no crypto-shredding, a migration to convert an account | High |
| D3 | Inbound mail | Authenticate, scan, classify, run ingest rules and thread in RAM; seal raw + parsed document + summary under a fresh CEK; HPKE-seal the CEK to the account's epoch inbound key; write; only then answer 250 (6.1) | Encrypt to each device key. Loses: adding a device needs every old key re-sealed; the server must track device lists | High |
| D4 | Readable metadata | Exactly the RFC 8621 §4.1.1 "metadata" set (id, blobId, threadId, mailboxIds, keywords, size, receivedAt) plus key references, verdict keywords and retention flags; the full list is section 12. Sender, subject, recipients, dates sent, previews: sealed by default; a per-deployment/org/account option can leave named headers readable | Proton's split (subject, sender, recipients readable). Loses: the social graph and subjects sit in the database for ever. Kept as the opt-in `readableHeaders` | Medium |
| D5 | Key hierarchy | Device xkey → account ring (Kith vault, per-device sealing) → epoch inbound key pair → collection rings → per-object CEK. Shares are sealed to a person's *epoch inbound key*, not to each device (Keybase's per-user-key shape) | Kith's `share_with` to every device for every ring (the owner's `drive-mind` does this too). Loses: O(devices × rings) seals, a new device cannot read until someone re-seals every ring, and an org reader of the account cannot follow shares | High |
| D6 | Ratchet use | Keep Kith's skip-ratchet keyring; treat `revision` as an **epoch** advanced on "reader added from now on" events and on a schedule; `lineage` on every removal. Objects name `(ring, lineage, epoch)` | Advance per write, as WNFS does. Loses: concurrent writers and the ingest server cannot advance a symmetric ratchet | High |
| D7 | Public-key sealing | RFC 9180 HPKE base mode, X25519/HKDF-SHA256/ChaCha20Poly1305 now; suite ids in every envelope so MLKEM768-X25519 (X-Wing, KEM 0x647a) is added without a format change. Sender authentication by an explicit signature | HPKE Auth mode. Loses: the HPKE revision in the RFC Editor queue removes Auth and AuthPSK | High |
| D8 | Recovery | A generated recovery kit (256-bit secret, 24 words or a file) is an extra reader of the account ring. Org-managed accounts may use org recovery instead. No kit and no org = data is gone when the last device is | Derive the data key from Kith's user-chosen recovery words. Loses: the recovery public key is public, so a 5-word phrase can be guessed offline | High |
| D9 | Organisation access | Six composable hooks, none on by default (section 8): **H0** metadata audit, retention, legal hold (no keys); **H1** transit journal and DLP at the SMTP boundary; **H2** an org reader agent added from epoch N by quorum-signed org policy (the owner's "visible compliance key"); **H3** an org key service that logs every unwrap (Google CSE's model); **H4** hosted mode; **H5** signed client events | Silent escrow ("ghost reader"). Rejected outright: every reader must appear in the signed membership log that members' clients verify | High |
| D10 | Custody | Two custody kinds per account: `member` (only the member's devices can add readers) and `org` (the org's steward can too, visibly). Default `org` for org-managed accounts, `member` for personal ones; an org may allow private members, as Proton for Business does | Org always holds keys. Loses: there would be no account an org provably cannot read | Medium |
| D11 | JMAP | A vendor capability that *profiles* RFC 8621 for sealed accounts (section 7): same methods, types and metadata properties; a `sealed` property carries the key envelope, part blob ids and an inline sealed summary; text filters and header sorts refused; create, copy, import and submission take client-sealed forms. Sealed accounts do not advertise `urn:ietf:params:jmap:mail` | Return nulls under the standard capability. Loses: generic clients would show a broken mailbox instead of "no mail account" | High |
| D12 | Third-party clients | A client SDK (Rust core, WASM + TypeScript bindings, UniFFI for mobile) that exposes decrypted RFC 8621, JSCalendar and JSContact shapes, and a local bridge that serves standard JMAP, IMAP, SMTP, CalDAV, CardDAV and WebDAV on loopback (Proton Bridge and EteSync DAV are the precedents). IMAP to the server only for hosted accounts. SMTP submission allowed for sealed accounts (the server seals the sent copy and marks it "not end-to-end") | "PGP at rest" mode so IMAP+OpenPGP clients work without a bridge. Deferred, not rejected (D1) | High |
| D13 | Search | Client-side index in SQLite FTS5, built from the sealed parsed documents, headers first; **index segments are themselves sealed objects synced through the server** so a second device does not rebuild from scratch | Server-side searchable encryption (token indexes). Loses: leaks query and access patterns and is open to injection attacks | Medium |
| D14 | External recipients | Plain SMTP by default; automatic OpenPGP (RFC 9580, and RFC 9980 ML-KEM-768+X25519) when a key is found by WKD or Autocrypt, done in the client with `pgp` (rPGP) | S/MIME first. Loses: needs an X.509 PKI; deferred | Medium |
| D15 | Group key agreement | Skip-ratchet rings now; hide the ring behind a trait. MLS (OpenMLS) only for realtime sessions and very large groups later; Keyhive/BeeKEM watched, not adopted | MLS everywhere. Loses: MLS deletes old epoch secrets by design, stored data needs them for years | High |
| D16 | Files | 1 MiB STREAM chunks, a ring per shared subtree (cryptree), names sealed, tree shape readable, blob ids derived from ciphertext, thumbnails made by the client; per-ring keyed-deterministic CEKs (the owner's `drive-mind` rule) so identical content dedupes *inside one ring*, off until reviewed (9.1) | Random CEKs only (no dedup at all), or global convergent encryption (confirmation-of-file attacks) | Medium |
| D17 | Collaborative documents | Encrypted CRDT updates and snapshots relayed and ordered by the server: `collab.md`'s relay, with keys sealed per person and snapshots in the sealed object format (9.5) | Server-side operational transform (Wave). Impossible sealed: the server must read operations to transform them | High |
| D18 | Browser | Say plainly that a web client trusts the server that ships its code (10.1). Reproducible, signed bundles with SRI and `Integrity-Policy`; strict CSP with Trusted Types (in all three engines since 2026); keys in the engine worker behind non-extractable WebCrypto device keys; untrusted content in sandboxed second origins (CryptPad's design); WAICT manifests emitted now and enforced when a stable browser ships it (only a Firefox Nightly prototype exists); desktop and mobile apps as the high-assurance tier | Claim full E2EE in the browser. Dishonest: Apple's own ADP page says that turning on web access gives the browser and Apple temporary access to data keys | High |
| D19 | Kith changes needed | Split the vault into a small `no_std` crate that builds for wasm32; real RFC 9180 HPKE with suite ids; signed shares; xkeys for browser users (software devices, and PRF-derived keys on passkeys); a settings member in the org policy root; vectors (section 16) | Reimplement beside Kith. Loses: R9 says Kith owns sharing | High |
| D20 | Before 1.0 | Freeze the format with a Python reference and vectors, then an independent cryptography review (the gate `pvlt` already set for itself) | Ship and review later. Nextcloud's E2EE was broken three ways after two audits | High |
| D21 | Public links | A link is a *reader*: an X25519 key derived from a 256-bit secret in the URL fragment (with Argon2id of an optional password), listed in the ring's readers or sealed onto one file version; downloads gated by the hash of a derived token; expiry, counters and view-once enforced by the server (9.1) | A symmetric link key wrapping the target key (the first draft of 5.9). Loses: after a lineage change only the link's creator can re-wrap, so removing any member breaks every link | High |
| D22 | Calendars | Event times sealed by default (Tuta's line); free/busy from a sealed busy blob the owner's client publishes; reminders as local notifications on native apps and jittered alarm tokens for web push; iTIP built by the client; times readable per calendar for rooms and resources (9.2) | Proton's readable times as the default. Loses: the whole schedule sits in the database; kept as a per-calendar option | Medium |
| D23 | Remote content (R4) under sealing | Ingest-minted proxy tickets: ingest lists remote URLs in RAM and seals each with an HMAC ticket into the summary; the image proxy fetches only ticketed URLs, on the user's approval (13, R4) | A readable list of remote URLs per message (`jmap.md` §9.1 as written). Loses: the URLs, often carrying per-recipient tracking tokens, sit in the database | Medium |
| D24 | Offline (R16) | Clients merge; a write sealed under an epoch that advanced while offline is refused and re-sealed by re-wrapping its CEK only (107 bytes) | Server-side merge or last-writer-wins on sealed blobs. Loses: impossible to merge, and LWW loses edits | High |
| D25 | Bus and push (R18, R20) | In every mode, hosted included, the bus and push channels carry ids and state strings only, never content or keys | Carry payloads for speed. Loses: SNS/SQS or an AMQP broker becomes a plaintext channel | High |
| D26 | Serverless ingest (R20) | SES ingest only as labelled "transit storage" (raw mail KMS-encrypted by SES, sealed and deleted within seconds); a container MX for tenants that need strict sealing | Treat SES ingest as equivalent. Loses: SES writes the raw message to S3 before any Kin code runs | Medium |
| D27 | Build order | Sealed from the first usable mail release (M1), as the owner confirmed; format, vectors and the Kith vault changes before any account data is stored (section 14) | "No E2EE in v1" (`kith.md` §4.6, the storage draft, the first drafts of `client.md` and `collab.md`). Loses: it predates the owner's answer, and moving users later needs a second launch | High |

---

## 2. Prior art: what each server can and cannot see

Statements are paraphrased from the sources; nothing below is a quotation unless marked.

### 2.1 Mail and suites

| System | Design | Server CAN see | Server CANNOT see | Lesson taken | Source |
|---|---|---|---|---|---|
| **Proton Mail** | OpenPGP. Mail from outside is encrypted to the recipient's public key after receipt ("zero-access"); Proton-to-Proton is end to end | Subject lines (Proton says they are not end-to-end encrypted because they sit in the header, for standards compliance); sender, recipients, times; inbound plaintext briefly before encryption | Bodies and attachments at rest | The ingest-seal pattern is proven at scale. Readable subjects and addresses are the price of using OpenPGP as the storage format | **[V]** proton.me/support/proton-mail-encryption-explained; proton.me/blog/zero-access-encryption |
| Proton key transparency | Merkle tree over every address's signed key list, labels hidden by a VRF; an epoch is normally published every 4 hours, 72 hours at most; the tree root is committed into a web-PKI certificate and so into Certificate Transparency logs; superseded entries may be deleted after 90 days | Everything (it runs the log); auditors see VRF outputs only | n/a | KT answers "is this the key for that address". Kith's KEL already answers "are these the keys of that DID". The gap to close later is address → DID | **[V]** proton.me/files/proton_keytransparency_whitepaper.pdf (2024-04-17), text extracted locally |
| Proton search | Off by default. The client downloads, decrypts and indexes. In the browser the index lives in IndexedDB as a *forward* index (message id → cleaned text), each record encrypted with AES-GCM under a locally stored key that is itself encrypted to the user's key; a search scans every message. One index per device and browser, never synced; private windows are not supported; the oldest mail falls out when browser storage runs out; the mobile index is described as a few MB | Nothing about queries | Queries, index | It works, but every device pays the full cold start. Kin should sync sealed index segments (D13) | **[V]** proton.me/support/search-message-content; proton.me/blog/engineering-message-content-search |
| Proton Bridge | Desktop app that signs in, decrypts locally and serves IMAP and SMTP to Outlook, Thunderbird and Apple Mail; for paid accounts | As for the web client | — | The bridge is how a sealed service keeps standard clients. Loopback ports 1143 and 1025 **[R]** | **[V]** proton.me/support/protonmail-bridge-install |
| Proton filters | Sieve at the server. Filters cannot reach message content and see only the encrypted size; tests cover headers, addresses, size, dates and flags; there is no `body` test | Headers | Body | Server-side rules on a sealed store are header rules. Kin does better by running rules *before* sealing | **[V]** proton.me/support/sieve-advanced-custom-filters |
| Proton Calendar | A key per calendar (Curve25519 PGP key locked by a random 32-byte passphrase, the passphrase encrypted to each member's address key); two session keys per event | Start and end time with time zone, recurrence rule and exclusions, the event uid, alarm times (these are signed, not encrypted) | Title, description, location, attendees | The time fields are what a server needs for range queries and reminders: decide deliberately (section 9.2). An invitation arriving by mail from outside is encrypted by the server to the invitee's key | **[V]** proton.me/blog/protoncalendar-security-model (2019, updated 2022) |
| Proton Drive | Address key → share key (locked by a 32-byte passphrase encrypted to each member) → a node key per file and folder (its passphrase encrypted with the parent's node key) → a session key per file. Blocks of at most 4 MB; block hashes chained and signed by the uploader; names encrypted with the parent node key; a public link encrypts the share passphrase under a password that is appended to the URL and never sent to the server | Tree shape, sizes, times (the article claims nothing else) | Names, content | Cryptree works. A signed manifest stops the server forging content | **[V]** proton.me/blog/protondrive-security (2020, updated 2022) |
| Proton Docs | Keystrokes and cursor movement are encrypted as well as content and names | Document existence, timing, sizes | Content, names | Realtime E2EE collaboration is shippable. (Lexical + Yjs underneath **[R]**) | **[V]** proton.me/blog/docs-proton-drive |
| Proton for Business | An admin can sign in to a *non-private* member's mailbox and reset its password. A *private* user's mailbox cannot be read or reset by the admin, and making a user private cannot be undone. Proton itself reads neither | — | — | The two custody kinds of D10 are an existing, understood product shape | **[V]** proton.me/support/proton-for-business-faqs; proton.me/support/private-users |
| **Tuta** | Own protocol, not OpenPGP. TutaCrypt: X25519 + Kyber-1024 hybrid, HKDF-SHA-256, AES-256-CBC with HMAC-SHA-256, Argon2 for the password key; private keys stored on the server under the password key; every account on post-quantum keys since March 2026; no forward secrecy yet | Email addresses of sender and recipients, and the date | Subject, body, attachments, sender and recipient *names*; whole calendars including reminder times; the whole address book; inbox rules; the search index | Sealing subjects costs standard-client compatibility (Tuta has no IMAP **[R]**) and buys the property users expect. Reminders are scheduled on the device | **[V]** tuta.com/encryption; tuta.com/blog/post-quantum-cryptography (dated 2026-08-26) |
| Tuta search | Encrypted index on the client; since August 2026 the whole mailbox is downloaded, kept encrypted on the device and indexed | Nothing about queries | — | Same cold-start cost as Proton | **[V]** tuta.com/blog/tuta-mail-search-is-now-faster (2026-08-23); the storage engine is not stated |
| **Posteo** | "Crypto mail storage": a server-generated key pair whose private half is protected by the password encrypts content, attachments and metadata; mail is decrypted at the moment of access; losing the password loses the mail. Separately, "inbound encryption" to the user's own OpenPGP or S/MIME key (date, time and subject stay readable). Keys are published in DNS with OPENPGPKEY and SMIMEA | Plaintext at delivery and whenever the user is logged in (the password reaches the server) | Stored mail while the user is logged out | Password-derived server-side decryption is a logged-out protection, not E2EE. DANE key publication is in production use | **[V]** posteo.de/en/site/encryption |
| mailbox.org | Inbound PGP encryption of all incoming mail to the user's key; "Guard" keeps PGP keys on the server | Headers; plaintext at delivery | Bodies at rest | Same pattern as Posteo's inbound encryption | **[R]** (the help page moved; 404 today) |
| Mailfence | OpenPGP with a keystore inside the account; password-encrypted messages for outsiders are decrypted on Mailfence's servers | Stored mail (no zero-access claim) | — | A server-side keystore is not E2EE | **[V]** mailfence.com/en/secure-email.jsp |
| **Stalwart** (Rust mail server) | "Encryption at rest": the user registers an OpenPGP or S/MIME public key and delivered messages are encrypted with it. The server holds public keys only, so spam filtering and Sieve must run before encryption; there is no key recovery | The envelope and the addressing headers, in every case | Bodies after delivery | The nearest open-source equivalent of D3, in Rust, with the header gap this report closes | **[V]** stalw.art/docs/encryption/overview (updated 2026-11-16) |
| Skiff (shut down in 2024 after Notion bought it) | A key pair per user with the private key under a password-derived key; a symmetric key per document, shared by public-key wrap; Yjs for documents | Sharing graph, sizes, times | Content, titles | The same hierarchy as D5 | **[R]** (whitepaper repository not found today) |
| **Apple iCloud ADP** | Advanced Data Protection makes 25 categories end to end. **Mail, Contacts and Calendars are excluded**: Mail because it must interoperate with the global email system, the other two because CalDAV and CardDAV have no end-to-end support | File-name and content checksums, sizes and modification times stay under standard protection | Content | The three apps Kin starts with are the three Apple left out. Turning on web access gives the browser and Apple temporary access to data keys | **[V]** support.apple.com/en-us/102651 |

### 2.2 Files, sync, collaboration

| System | Design | Server CAN see | Server CANNOT see | Lesson taken | Source |
|---|---|---|---|---|---|
| **WNFS** (what Kith's vault follows) | A private forest of ciphertext blocks of at most 2^18 − 40 = 262,104 bytes, XChaCha20-Poly1305; a skip ratchet per node; temporal key (the ratchet state) → snapshot key (BLAKE3 `derive_key`); temporal keys wrapped with AES-KWP in the parent directory; names hidden behind RSA accumulators; sharing v1 uses RSA-2048 OAEP "exchange keys", one per device | Block sizes, access pattern | Names, tree shape, content | Kith took the ratchet and the per-device exchange keys and left the forest. Hiding the tree shape is expensive; Kin leaves it readable (D16) | **[V]** github.com/wnfs-wg/spec `spec/private-wnfs.md`, `spec/shared-private-data.md` |
| **Keybase** | Per-user key (PUK) and per-team key (PTK). Each PTK generation is a 32-byte seed boxed to every member's PUK; it rotates when a member leaves or a member's device is revoked, and may do so lazily; each old seed is encrypted under the next generation; old chat is not re-encrypted; public halves go into a signed sigchain | Team membership (sigchain), sizes | Content | D5 (seal to a per-person key) and the lazy re-key rule of section 4.6 | **[V]** book.keybase.io/docs/teams/crypto |
| **Cryptomator** | 68-byte file header (12-byte nonce, 40-byte AES-GCM payload of 8 reserved bytes and a 32-byte content key, 16-byte tag); 32 KiB chunks, each with a 12-byte nonce and 16-byte tag and AAD = chunk number ‖ header nonce; names under AES-SIV with the parent directory id as associated data; directories flattened to `d/<2 chars>/<30 chars>` | File count, approximate sizes, flattened directory ids | Names, content, hierarchy | Chunk AAD must bind position and file; a name must bind its parent | **[V]** docs.cryptomator.org/security/vault/ |
| **Tresorit**, Sync, pCloud, Icedrive, Seafile | Hofmann and Truong, "End-to-End Encrypted Cloud Storage in the Wild: A Broken Ecosystem" (CCS 2024): severe cryptographic flaws in four of the five; a malicious server can inject files, tamper with data and in some cases read it | — | — | Independent designs repeat the same mistakes: unauthenticated keys and metadata. Tresorit was the one not severely broken **[R]** | **[V]** eprint.iacr.org/2024/1616 (abstract page) |
| **Nextcloud E2EE** | A folder metadata file holds per-file keys, encrypted with metadata keys that are shared by RSA | — | — | Albrecht, Backendal, Coppola, Paterson (EuroS&P 2024): three practical attacks by a malicious server, each breaking confidentiality and integrity of all files. The CVEs: IV reuse (CVE-2023-28997); the client misbehaving when the server returns an empty metadata-key list (CVE-2023-28998); metadata keys not authenticated (CVE-2023-28999). Sharing was switched off as the first remedy | **[V]** eprint.iacr.org/2024/546 (abstract); osv.dev CVE records. Paper body not read |
| **MEGA** | A master key derived from the password encrypts all key material with AES-ECB | — | — | Backendal, Haller, Paterson (S&P 2023): RSA private-key recovery in 512 logins (later work: 6), then plaintext recovery, framing and integrity attacks. Root causes the authors name: no integrity protection on stored key ciphertexts, and one master key for every purpose. Their advice: separate derived keys and authenticated key wrapping | **[V]** mega-awry.io |
| **Peergos** | Cryptree with capability links; signed writes; metadata hidden from the server by design | Sizes (padded), timing | Names, tree, social graph | A stronger metadata goal than Kin's, bought with a custom store | **[R]** |
| **Etebase / EteSync** | Collections of items with revisions, encrypted and signed on the client; sharing by invitation | Collection and item ids, sizes, revision times | Content and item metadata (type, name) | The right granularity for calendars, contacts, tasks and notes: a collection key and sealed items. libsodium primitives (XChaCha20-Poly1305, Argon2id) **[R]** | **[V]** docs.etebase.com/overview (model); primitives **[R]** |
| **CryptPad** (named by the owner; AGPL-3.0+, v2026.10.1, so ideas only) | The document key is derived from the URL fragment. Edit links also carry an Ed25519 signing key, and the server is given the public verification key so it can drop unsigned patches without reading them. XSalsa20-Poly1305 for documents, x25519-xsalsa20-poly1305 for mailboxes (TweetNaCl). Login: scrypt(username, password) gives keys that locate and open an encrypted "block" holding the account keys. **Two origins: the outer page holds account keys; the interface runs in an iframe on another origin and receives only the current document.** Mailbox messages are encrypted twice, the outer layer with a one-time key, so the server cannot link sender to recipient | Channel ids, which account pins which channel, IP address, user agent, timing | Content, passwords, who writes to whose mailbox | (1) Server-checked write signatures. (2) The two-origin split is also how Kin should render hostile HTML mail. (3) CryptPad's own docs note that team messages use static keys, so a former member could still decrypt them: re-key on removal. (4) Its editors block remote images | **[V]** docs.cryptpad.org/en/dev_guide/general.html; /en/user_guide/security.html; package.json |
| **Secsync** (Apache-2.0, beta) | Snapshots, updates and ephemeral messages. XChaCha20-Poly1305 with an HMAC commitment tag in front; every message hashed (BLAKE2b) and signed (Ed25519); the server stores updates with an integer version; snapshots chain through a parent proof; key exchange is out of scope | Document id, snapshot id, client public key, counters, sizes, timing | CRDT content, cursors | The relay shape for D17, including the commitment tag and the snapshot chain | **[V]** github.com/nikgraf/secsync README and specification |

### 2.3 Messaging

| System | Design | Lesson taken | Source |
|---|---|---|---|
| **Matrix (Megolm)** | One outbound ratchet per sender and room, shared to each device over Olm. The specification lists its own limits: message replays, no transcript consistency, no backward secrecy, only partial forward secrecy | A shared forward ratchet has the properties of a Kith lineage: no healing until re-key. Matrix's server-side key backup to a recovery key is D8. Per-device key distribution is where "unable to decrypt" errors come from; D5 avoids it | **[V]** gitlab.matrix.org/matrix-org/olm `docs/megolm.md`; backup and cross-signing **[R]** |
| **Signal** | PQXDH (revision 3): X25519 plus a post-quantum KEM (Kyber-1024 in the example) for the initial secret; the specification states that authentication is not quantum-secure. Sealed sender (2018): the server learns the destination but not the sender; a 96-bit delivery token derived from the recipient's profile key gates abuse; IP address and timing still leak | Hybrid KEM for confidentiality now, classical signatures for authentication: the accepted 2026 posture. Hiding the sender inside one deployment is possible later with CryptPad's mailbox trick | **[V]** signal.org/docs/specifications/pqxdh/; signal.org/blog/sealed-sender/ |

### 2.4 "End-to-end encrypted, but the organisation can audit"

| System | Mechanism | Org can see | Provider can see | Members told? | Source |
|---|---|---|---|---|---|
| **Google Workspace client-side encryption** | Content keys are wrapped by an external key service (KACLS) of the customer's choosing. Methods: `wrap`, `unwrap`, `privilegedwrap`, `privilegedunwrap` (for data exported from Google), `rewrap`, `digest`, `status`, `delegate`, `wrapprivatekey`, `privatekeydecrypt`, `privatekeysign`, `privilegedprivatekeydecrypt`. Each call carries two JWTs: an *authentication* token from the customer's identity provider and an *authorization* token from Google | Everything it unwraps; every unwrap is a call it can log | In Gmail the header (subject, timestamps, recipients) gets no extra encryption. Encrypted mail is not scanned for phishing or malware, DLP cannot read it, delegation and AI features are off, attachments are capped at 5 MB | Set by admins. Editions: Frontline Plus, Enterprise Plus, Education Standard and Plus | **[V]** developers.google.com/workspace/cse/reference; support.google.com/mail/answer/13317990; knowledge.workspace.google.com/admin/security/about-client-side-encryption |
| **Microsoft Purview Double Key Encryption** | Two keys, one in Azure and one in a customer-run DKE service; both are needed to read | Everything, through its own key | Nothing of DKE content. Listed as not working on it: mail-flow rules including anti-malware and spam, eDiscovery, content search and indexing, Office for the web including co-authoring, Copilot, SharePoint DLP and search | Label-driven; Microsoft positions it for roughly the most sensitive 5% of data | **[V]** learn.microsoft.com/en-us/purview/double-key-encryption (2026-10-27) |
| **Microsoft Purview Customer Key** | Customer-controlled root keys for encryption *at rest*. The customer explicitly authorises Microsoft 365 to use the keys for eDiscovery, anti-malware, anti-spam and search indexing | Everything | Everything, while authorised; revoking the keys is cryptographic deletion | n/a | **[V]** learn.microsoft.com/en-us/purview/customer-key-overview |
| **Virtru** | Per-object keys held by Virtru's access-control service; an optional customer-hosted "Private Keystore" (also called Customer Key Server) re-wraps keys so that Virtru never holds them in clear | Policies and key exchanges | Without the keystore: keys. With it: neither keys nor content | Policy | Search summary of support.virtru.com and virtru.com **[V, secondary]** |
| **Wire legal hold** | A "legal hold device" is added to the user's device list and receives every message as any device does; the recording service is run by the organisation; the user is asked to accept; conversations with a held participant are marked for everyone | The held user's messages from activation on | Nothing | Yes: the user and every conversation partner | wire.com and support.wire.com via search **[V, secondary]**; the docs.wire.com page is 404 today |
| **Element (Matrix) AuditBot** | A visible bot account joined to rooms; messages in audited rooms are backed up together with their keys; nothing retroactive | Rooms it has joined, from when it joined | — | Visible in the member list | element.io pages via search **[V, secondary]** |
| Proton for Business | See 2.1: admin sign-in to non-private users | Non-private members' mail | Nothing | The member sees a request to become non-private | **[V]** |
| Tuta for business | Admins can reset member passwords and so reach mailboxes; no journaling or eDiscovery interface **[R]** | — | — | — | **[R]** |

**What the enterprise precedents agree on**, and D9 follows: the organisation's access is (1) a key the *organisation* holds, never the provider; (2) either a visible extra recipient (Wire, Element) or a gate that every access must pass (Google, Microsoft DKE, Virtru); (3) paid for with the loss of server-side search, scanning, DLP and co-authoring on that content.

---

## 3. Standards and crates, as of 2026-11-22

### 3.1 Standards

RFC facts are from `rfc-editor.org/rfc/rfcNNNN.json` and the RFC index; draft facts from
`datatracker.ietf.org/doc/<name>/doc.json`; all fetched today **[V]** unless marked.

| Area | Document | Status today | What matters for Kin |
|---|---|---|---|
| Public-key sealing | **RFC 9180** HPKE | Informational, Feb 2022 (CFRG) | KEM 0x0020 DHKEM(X25519, HKDF-SHA256); KDF 0x0001 HKDF-SHA256; AEAD 0x0002 AES-256-GCM, 0x0003 ChaCha20Poly1305 |
| | `draft-ietf-hpke-hpke-06` (2026-10-29) | Standards Track, **in the RFC Editor queue**, will obsolete RFC 9180 | Backwards compatible, but **removes the Auth and AuthPSK modes**; adds single-stage KDFs; implementations must accept `info` of at least 64 bytes and should accept 16,384. Consequence: authenticate senders with a signature, never with HPKE Auth |
| | `draft-ietf-hpke-pq-05` (2026-07-06) | Active WG draft | KEM ids: ML-KEM-768 0x0041 (Nenc 1088, Npk 1184), **MLKEM768-X25519 0x647a** (Nenc 1120, Npk 1216, Nsk 32), MLKEM768-P256 0x0050; KDF ids SHAKE128 0x0010, SHAKE256 0x0011, TurboSHAKE128/256 0x0012/0x0013. Not final |
| | `draft-connolly-cfrg-xwing-kem-11` (2026-09-23) | Active, Independent Submission stream, Informational | X-Wing = X25519 + ML-KEM-768: public key 1216 B, ciphertext 1120 B, private key a 32-byte seed, shared secret 32 B |
| PQ primitives | FIPS 203 (ML-KEM), FIPS 204 (ML-DSA) | Final since August 2024 **[R]** | In PKIX/CMS: RFC 9935, RFC 9936 (ML-KEM, March 2026), RFC 9881, RFC 9882 (ML-DSA, October 2025). TLS: RFC 9954 (hybrid design, July 2026), RFC 10024 (PQ/T hybrid key agreement, August 2026) |
| Group keys | **RFC 9420** MLS; RFC 9750 MLS architecture | Proposed Standard, July 2023; Informational, April 2025 | Section 4.8 |
| | `draft-ietf-mls-extensions-11` (2026-11-02) | Active WG draft | Safe application interface (exported secrets, application data in the group context), AppAck, SelfRemove, last-resort KeyPackages, multi-credentials |
| | `draft-ietf-mls-pq-ciphersuites-08` | In IETF Last Call (2026-11-19) | PQ ciphersuites for MLS are close. `mls-combiner-02` and `mls-partial-02` are expired |
| OpenPGP | **RFC 9580** | Proposed Standard, July 2024; obsoletes 4880, 5581, 6637 | v6 keys, SEIPDv2 (AEAD), Argon2 S2K |
| | **RFC 9980** Post-Quantum Cryptography in OpenPGP | Proposed Standard, **June 2026** | ML-KEM-768+X25519 (algorithm 35, MUST implement) is allowed in **v4 encryption subkeys** and v6; ML-KEM-1024+X448 (36) and ML-DSA-65+Ed25519 (30) are v6 only (§3.5, §4.3.2 read in the text) |
| S/MIME | **RFC 8551** S/MIME 4.0 | Proposed Standard, May 2019; updated by RFC 9788 | Needs X.509; deferred |
| Encrypted mail practice | **RFC 9787** Guidance on End-to-End Email Security | Informational, August 2025 (number confirmed) | Do not present opportunistic encryption as security; rules for Bcc, drafts, replies to encrypted mail |
| | **RFC 9788** Header Protection for Cryptographically Protected Email | Proposed Standard, August 2025 (number confirmed) | `HP-Outer`, header confidentiality policies, legacy display elements: how to hide the subject in PGP/MIME and S/MIME |
| Key discovery | Autocrypt Level 1, version 1.1.0 | Community spec from 2019; no newer level published (docs.autocrypt.org) | Keys ride in an `Autocrypt:` header; opportunistic |
| | `draft-koch-openpgp-webkey-service-22` (WKD, 2026-07-22) | Individual draft, never adopted by a WG; expires 2027-01-23 | Try `https://openpgpkey.<domain>/.well-known/openpgpkey/<domain>/hu/<zbase32(sha1(local))>` first, then the direct form. Kin's DNS check should offer the `openpgpkey` name |
| | RFC 7929 DANE OPENPGPKEY; RFC 8162 SMIMEA | Experimental, 2016 and 2017 | Need DNSSEC; Posteo publishes this way |
| Key transparency | `draft-ietf-keytrans-architecture-12` | In IESG Evaluation (2026-11-16), Informational | Terms and deployment modes |
| | `draft-ietf-keytrans-protocol-06` (2026-11-02) | Active WG draft | Not stable enough to build on in 2026 |
| Envelopes | **RFC 9052** COSE structures; RFC 9053 | Internet Standard, August 2022; Informational | CBOR-native; `COSE_Encrypt` with recipients |
| | `draft-ietf-cose-hpke-27` | Past IETF Last Call, "Waiting for AD Go-Ahead" (2026-10-23) | HPKE recipients in COSE: 27 revisions and not yet an RFC |
| | RFC 7516 JWE; `draft-ietf-jose-hpke-encrypt-22` | Proposed Standard 2015; draft in the RFC Editor queue (2026-11-20) | JSON and base64: too heavy for stored objects |
| AEADs | RFC 8439 ChaCha20-Poly1305; RFC 8452 AES-GCM-SIV | Informational | |
| | `draft-irtf-cfrg-xchacha-03` | **Expired in 2020, never an RFC** | XChaCha20-Poly1305 is a de-facto standard (libsodium, WNFS, `pvlt`, `drive-mind`) |
| | **RFC 10032** AEGIS | Informational, **September 2026** | Fast and committing variants exist; not in WebCrypto; not needed |
| | **RFC 9771** Properties of AEAD Algorithms | Informational, May 2025 | Defines key commitment (CMT-1) and full commitment (CMT-4) in §4.3.3. Neither Poly1305 nor GCM tags commit to the key |
| Streaming | STREAM (Hoang, Reyhanitabar, Rogaway, Vizár, 2015) **[R]**; the age format (C2SP `age.md`) | age: stable community spec | age: 128-bit file key; payload key = HKDF-SHA-256(file key, 16-byte nonce, "payload"); 64 KiB ChaCha20-Poly1305 chunks; recipient types now include `mlkem768x25519` (X-Wing through HPKE) |
| Passkeys | **WebAuthn Level 3** | **W3C Recommendation, 25 August 2026** | Contains the `prf` extension (section 10.4) |
| Push | RFC 8030, RFC 8291, RFC 8292; RFC 9749 (JMAP + VAPID, March 2025) | Proposed Standards | The push service sees size and timing only |
| Browser crypto | WebCrypto Ed25519 and X25519 | Ed25519 `sign`: Chrome 137, Firefox 129, Safari 17; X25519 `deriveBits`: Chrome 133, Firefox 130, Safari 17 **[V]** MDN browser-compat-data (an earlier reading from bug trackers and blink-dev gave the same Chrome and Firefox versions) | Usable for non-extractable device keys (10.4) |
| | "Modern Algorithms in the Web Cryptography API" (ML-KEM, ML-DSA, ChaCha20-Poly1305, X-Wing) | WICG draft; Chrome origin experiment from June 2026; Mozilla and WebKit positions neutral **[V, secondary]** | Not cross-browser: post-quantum and XChaCha run in WASM |

**Key-commitment issue, stated once.** ChaCha20-Poly1305 and AES-GCM do not bind a ciphertext to one key: an
attacker who picks keys can make one ciphertext open under two of them ("invisible salamanders"), and a
password-guessing oracle becomes a *partitioning* oracle. It matters wherever an attacker chooses the key or
the ciphertext: multi-recipient objects, abuse reports, password-protected public links. `pvlt` already fixes
it by deriving a second HKDF output as a stored commitment checked before decryption
(`pvlt:docs/FORMAT.md:48-65`); Secsync does it with an HMAC tag. Kin adopts the `pvlt` construction (section 5.2).

### 3.2 Rust crates

Versions, dates, licences and MSRV from `crates.io/api/v1/crates/<name>` today **[V]**; audit and WASM
statements from each project's README or docs today **[V]** unless marked.

| Crate | Newest stable | Licence | `wasm32-unknown-unknown` | Audit status | Verdict |
|---|---|---|---|---|---|
| `hpke` (rozbb) | 0.15.1 (2026-10-28), MSRV 1.87 | MIT/Apache-2.0 | Pure Rust, `no_std` (README does not name the target) **[A]** | README: no paid audit; Cloudflare reviewed 0.8 internally | **Use.** RFC 9180 plus ML-KEM-768/1024 and X-Wing (default features `x25519`, `mlkem`, `chacha`) |
| `hpke-rs` (Cryspen) | 0.8.1 (2026-11-19) | MPL-2.0 | — | — | Alternative; MPL file-level copyleft is acceptable but unnecessary |
| `x25519-dalek`, `ed25519-dalek`, `curve25519-dalek` | 3.0.0, 3.0.0, 5.0.0 (2026-07-06) | BSD-3-Clause | Yes **[R]** | Quarkslab review of an older line **[R]** | **Use** (through `hpke`) |
| `chacha20poly1305`, `aes-gcm` | 0.11.0 (2026-06-28), 0.11.1 (2026-08-21) | Apache-2.0 OR MIT | Yes **[R]** | One NCC Group audit (2020, funded by MobileCoin), no significant findings | **Use** |
| `aes-gcm-siv` | 0.12.1 | MIT OR Apache-2.0 | Yes | README: never audited | Optional suite only |
| `aead-stream` | 0.6.0 (2026-06-28) | Apache-2.0 OR MIT | Yes | — | Not needed: `pvlt-format` has its own STREAM |
| `hkdf`, `sha2` | 0.13.0, 0.11.1 | MIT OR Apache-2.0 | Yes | — | **Use** |
| `ml-kem`, `x-wing`, `ml-dsa` (RustCrypto) | 0.3.4, 0.1.1, 0.1.2 (October 2026) | Apache-2.0 OR MIT | Yes | Each README: never independently audited | Use behind the suite id, hybrid only |
| `libcrux-ml-kem` (Cryspen) | 0.0.12 (2026-11-19) | Apache-2.0 | — | Formally verified with hax/F* for panic freedom and functional correctness; explicitly not verified for side channels | Candidate replacement for `ml-kem` once it has a 0.1 |
| `openmls` | 0.9.2 (2026-10-22), MSRV 1.91 | MIT | Built in CI, **not tested**; `js` feature | No audit statement in README or SECURITY.md | Later (D15) |
| `mls-rs` (AWS Labs) | 0.58.0 (2026-11-18) | Apache-2.0 OR MIT | **[R]** yes | — | Later (D15) |
| `sequoia-openpgp` | 2.4.2 (2026-10-14) | **LGPL-2.0-or-later** | Only with `crypto-rust` + `allow-experimental-crypto` + `allow-variable-time-crypto`; default backend is Nettle (C) | — | **Do not use**: licence and WASM backend |
| `pgp` (rPGP) | 0.21.1 (2026-11-11), MSRV 1.88 | MIT OR Apache-2.0 | In CI | 2019 assessment (OTF-funded), 2024-03 ETH analysis, 2024-12 Radically Open Security; open: Marvin timing in `rsa` | **Use** for all OpenPGP. RFC 9580 v6, SEIPDv2, RFC 9980 ML-KEM-768+X25519 |
| `age` / `rage` | 0.12.1 (2026-07-14) | MIT OR Apache-2.0 | Feature-gated | — | Use for exports and backups only (as `pvlt` does, `pvlt:docs/FORMAT.md:313-323`) |
| `aws-lc-rs` | 1.19.0 (2026-10-28) | ISC AND (Apache-2.0 OR ISC) | **No.** Supported: `wasm32-unknown-emscripten`, `wasm32-wasip2`, `wasm32-wasip3` | FIPS 140-3 module | Server-side TLS and FIPS deployments only |
| `ring` | 0.17.14 (2025-03-11) | Apache-2.0 AND ISC | With feature `wasm32_unknown_unknown_js` | — | Not needed |
| `skip_ratchet` | 0.3.0 (**2023-07-19**) | Apache-2.0 | Pure Rust | — | Kith depends on it. 1,486 lines, BLAKE3-based, `rand_core` 0.6. Three years without a release: vendor it or own it |
| `wnfs` | 0.3.0 (2025-10-21) | Apache-2.0 | Designed for it | — | Not used |
| `keyhive_core`, `beekem` | 0.12.2 (2026-11-18), 0.9.0 (2026-11-11) | Apache-2.0 | `keyhive_wasm` exists | README: pre-alpha, not for production, no audit, its nonce and commitment construction not independently reviewed | Watch (section 4.8) |
| `pvlt-format` (the owner's) | 0.2.0 | Apache-2.0 | No I/O, pure Rust: should build **[A]** | Self-reviewed; independent review is its own gate 8 (`pvlt:docs/DECISIONS.md:37`) | **Reuse the constructions** (section 5) |
| `coset`; `serde_ipld_dagcbor`; `minicbor` | 0.4.2; 0.7.0; 2.3.1 | Apache-2.0; MIT/Apache-2.0; BlueOak-1.0.0 | Yes | — | DAG-CBOR per `conventions.md` §3.4 |
| `web-sys`, `wasm-bindgen` | 0.3.107, 0.2.130 (2026-10-30) | MIT OR Apache-2.0 | — | — | WebCrypto, IndexedDB, WebAuthn bindings |
| `passkey` (1Password); `webauthn-rs` | 0.6.0; 0.6.2 | MIT OR Apache-2.0; MPL-2.0 | — | — | Server-side WebAuthn; Kith has its own verifier |
| `yrs`, `loro`, `automerge` | 0.28.2, 1.18.0, 0.12.0 | MIT | Yes | — | The collaboration report chooses |
| `sqlite-wasm-rs`; `rusqlite`; `tantivy` | 0.6.3; 0.43.0; 0.27.0 | MIT | first: yes | — | FTS5 index (section 6.6) |
| `mail-parser`, `mail-builder` | 1.0.1 (MSRV 1.98), 2.0.1 | Apache-2.0 OR MIT | Yes **[R]** | — | MIME in the client |
| `sieve-rs` | 0.7.3 | **AGPL-3.0-only** | — | — | **Cannot be used** in an Apache-2.0 project: the rule engine is ours |
| `tauri`; `uniffi` | 2.12.7; 0.32.2 | Apache-2.0 OR MIT; MPL-2.0 | — | — | Desktop wrapper; mobile bindings |

**RustCrypto, aws-lc-rs or ring in WASM.** Only the RustCrypto and dalek crates build for
`wasm32-unknown-unknown` without conditions. `aws-lc-rs` does not target it at all; `ring` does behind a
feature flag and is not needed. Recommendation: RustCrypto + dalek in the shared client core (browser, desktop,
mobile, bridge and server use the same code and the same vectors); `aws-lc-rs` only under `rustls` on the
server. Use WebCrypto through `web-sys` for three things only: non-extractable device keys (Ed25519 `sign`,
X25519 `deriveBits`), bulk AES-256-GCM when suite 0x0003 measures faster for large files, and randomness.

**A dependency cost to plan for.** Kith v0.3.0 is on the previous RustCrypto generation (`sha2` 0.10,
`chacha20poly1305` 0.10, `hkdf` 0.12, `x25519-dalek` 2: `kith:crates/kith-core/Cargo.toml`), while `hpke` 0.15
and `pvlt-format` are on the current one (`sha2` 0.11, `chacha20poly1305` 0.11, `hkdf` 0.13, dalek 3 and 5).
Linking both doubles those crates in the WASM bundle. Kith's roadmap already lists the bump as open work
(`kith:docs/roadmap.md`, "Still open from the October 2026 audit", the `crypto-bigint` item).

---

## 4. The key hierarchy, mapped onto Kith

### 4.1 What Kith's vault provides in v0.3.0 (read in the code)

`kith_core::vault` is one file of 305 lines with four tests **[V]** `kith:crates/kith-core/src/vault.rs`.

| Item | Exactly what exists | Line |
|---|---|---|
| Device exchange key | `ExchangeKey(x25519_dalek::StaticSecret)`; public form `did:key:z…` with multicodec `0xec 0x01`; `generate`, `from_bytes`, `to_bytes`, `public_did_key`, `decode_xkey` | 34-73 |
| Sealed box | `seal(to_xkey, aad, plaintext) -> SealedBox {to, epk, nonce, ct}` (JSON, base64url). Ephemeral-static X25519; key = HKDF-SHA256(salt = epk‖rpk, ikm = shared, info = `"kith-seal-v1"`); ChaCha20-Poly1305 with a random 12-byte nonce | 75-126 |
| Group keyring | `GroupKeyring {group: String, lineage: u32, revision: u64, ratchet}` with `new`, `advance`, `snapshot_key`, `temporal_key`, `rekey`, `encrypt`, `share_with(&KeyState)` | 132-210 |
| Key derivation | `ratchet.derive_key("kith group content key v1 {group} {lineage}")` (BLAKE3 `derive_key` inside `skip_ratchet` 0.3.0) | 128-130, 176-178 |
| Temporal key | `TemporalKey {group, lineage, revision, ratchet}`; `key_at(revision)` refuses anything before its own revision or more than `MAX_REVISION_GAP = 1 << 26` after it; `decrypt`; `open_share` | 39, 142-235 |
| Envelope | `Envelope {group, lineage, revision, nonce, ct}`: ChaCha20-Poly1305 under the snapshot key, random 12-byte nonce, AAD = `"{group}|{lineage}|{revision}"` | 151-162, 191-197 |
| Sharing | `share_with` JSON-serialises the temporal key and seals it to the `xkey` of **every active device** of the member's key state, AAD = `"kith-share|{group}|{member.did}"` | 199-209 |
| Devices | `Device.xkey: Option<String>` in the key event log | `kith:crates/kith-core/src/kel.rs:62-65` |
| Who has an xkey | The CLI makes one for every device kind it creates, agents included (`new_device`). **Passkey devices made in a browser have none**: `xkey: None` at sign-up and in the invite-join path | `kith:crates/kith-cli/src/main.rs:960-981`; `kith:crates/kith-hub/src/signup.rs:225`; `kith:crates/kith-hub/src/join.rs:362` |
| Agents | Device kind `agent`: AAL 1 only, capability `session` only, logins carry `amr: agent` | `kith:spec/01-identity.md:188-194`; `kith:crates/kith-core/src/kel.rs:322-325` |
| Recovery | Recovery keys are **P-256 signing keys** (a downloaded JWK, or PBKDF2-HMAC-SHA-256 of secret words with the fixed salt `kith/recovery/p256/v1`, 600,000 rounds, at least 5 words). They sign the `rotate` event. They decrypt nothing | `kith:crates/kith-core/src/recovery.rs:1-54` |
| Stewards | Specified (§6.4: the hub, an admin's device, or a threshold of admins evaluates membership and re-seals). Not implemented: the hub's only reference to the vault is validating an `xkey` on join | `kith:spec/06-vault.md:61-73`; `kith:crates/kith-hub/src/join.rs:273-276` |

### 4.2 What is missing for this suite

| # | Gap | Evidence | Consequence |
|---|---|---|---|
| 1 | No storage, transport or steward: no hub routes for keyrings, shares or envelopes | grep of `kith-hub/src` | Kin's server stores epoch records and shares; Kin's client is the steward |
| 2 | No JS, TypeScript, Python or WASM build of the vault; `kith-core` as a whole pulls in Cedar, `rsa`, `bls12_381`, `k256`, `p256` | `kith:packages/*` has no vault code; `kith:crates/kith-core/Cargo.toml` | Split the vault (with `kel` verification) into a small crate that builds for wasm32 |
| 3 | No test vectors for the vault | `kith:docs/roadmap.md:436` | Add before anything is stored |
| 4 | Not RFC 9180: an "HPKE-shaped" construction with no suite id or version field beyond the HKDF label | `kith:spec/06-vault.md:55`; `kith:docs/roadmap.md:310` | Move to HPKE with explicit ids (D7) |
| 5 | `SealedBox` has no sender authentication | `kith:docs/roadmap.md:420` | A server or stranger can plant a key share. This is Nextcloud's CVE-2023-28999 class. Shares must be signed (section 5.7) |
| 6 | JSON + base64url encodings | `vault.rs:77-83,151-158,202` | About a third larger than binary; define a binary form |
| 7 | No key commitment; random 96-bit nonces directly under the snapshot key | `vault.rs:191-197` | Fine for one message per revision, not for an epoch holding 100,000 objects. Use the snapshot key only to wrap or derive per-object keys |
| 8 | No streaming or chunked encryption | `encrypt(&self, plaintext: &[u8])` | Large files need STREAM (section 5.3) |
| 9 | No public key for a group: nothing a server or an outsider can seal *to* | whole file | Inbound mail needs one: the epoch inbound key (section 4.4) |
| 10 | No way to grant history: `temporal_key()` returns the current state only; `rekey()` discards the old ratchet | `vault.rs:180-189` | The caller must keep the lineage's first temporal key and link lineages (section 4.6) |
| 11 | No membership log: nothing records who was given which key, with what role | whole file | The signed epoch chain (section 5.7) |
| 12 | Read access only; write authorisation is "UCAN-style delegation … planned" | `kith:spec/06-vault.md:85` | Per-object signatures checked by the server against Kith policy |
| 13 | No recovery recipient | 4.1, Recovery row | Losing every device loses every vault key (section 4.7) |
| 14 | X25519 only | `vault.rs:41-58` | Hybrid suite later; needs a second key under the draft key annotations (`kith:spec/01-identity.md:120-174`, not implemented, `kith:docs/roadmap.md:269`) |
| 15 | No `xkey` for browser passkeys; the WebAuthn PRF extension is not used anywhere | grep for `prf` returns nothing | Section 10.4 |
| 16 | `skip_ratchet` 0.3.0 dates from 2023-07-19 | crates.io | Vendor or fork |

### 4.3 The hierarchy

| Level | Key | Made by | Stored as | Rotates when |
|---|---|---|---|---|
| 0 | Identity: manage and rotation policies | Kith | KEL | Kith `rotate` |
| 1 | **Device keys**: signing key and `xkey` (X25519; later also an X-Wing key) | Each device | Public halves in the KEL; private halves in the OS keystore, a non-extractable WebCrypto key in IndexedDB, or (passkeys) wrapped under a PRF-derived key | Device added or revoked |
| 2 | **Account ring**: a Kith `GroupKeyring` named by a 16-byte ring id; `K(l, e)` = its snapshot key at lineage `l`, epoch `e` | First device at account creation (or the org steward for an org-managed account) | Temporal key sealed (HPKE, signed) to each device xkey of the owner, to the recovery kit, and to any other reader | Lineage: any reader removed, device lost, on a schedule (90 days **[A]**). Epoch: a reader added "from now on" |
| 3 | **Epoch inbound key pair** `(pk, sk)` per `(l, e)`: an HPKE key (X25519 now, X-Wing later) | The steward that creates the epoch | `pk` in the signed epoch record; `sk` wrapped under `K(l, e)` | With every epoch |
| 4 | **Collection rings**: one per shared mailbox, folder, calendar, address book, task list, notebook, collaborative document | The creator's client | The child ring's temporal key wrapped under the parent ring's `K(l, e)` (owner's tree), and sealed to each other reader's *account epoch inbound key* | As level 2 |
| 5 | **Content key (CEK)**, 32 bytes, one per object generation (a message, a file version, an event, a card, a note, a snapshot) | Whoever seals: the ingest server for inbound mail, otherwise a client | Inbound mail: HPKE-sealed to the destination ring's epoch `pk` (95 bytes). Client-written: wrapped under `K(l, e)` (107 bytes). Small objects in a collection may skip the CEK and use `K(l, e)` directly | Object rewritten |
| 6 | **Part keys** from the CEK by HKDF with a part label (`raw`, `doc`, `sum`, `att/3`, `thumb`) | Derived | Not stored | With the CEK |
| 7 | Per-unit AEAD key and commitment from a 24-byte random salt | Derived (`pvlt` §3) | Salt and commitment in the object header | Every seal |

Three properties this buys:

1. **One public-key operation per reader per ring, independent of device count.** Sharing a folder with a person
   is one HPKE seal to their current epoch inbound key. Their devices reach it through the account ring.
2. **A new device costs one seal** (the account ring's temporal key), not one per ring the person is in.
3. **The server always has exactly one key to seal inbound mail to**, however many readers there are.

### 4.4 Revisions as epochs

Kith's spec advances the revision on every write (`kith:spec/06-vault.md:35-36`). That cannot work here: the
ingest server holds no ratchet, and two offline devices would both claim revision `n+1`. Kin therefore uses
the revision as an **epoch**:

| Event | Lineage | Epoch | Seals needed |
|---|---|---|---|
| Reader added with history | same | same | 1 (temporal key from revision 0 of the lineage; only a reader who holds revision 0 can grant it) |
| Reader added "from now on" (a new colleague on a shared mailbox; **an org agent turned on today**) | same | +1 | 1. Existing readers derive the new epoch themselves: nobody else is touched |
| Reader removed; device lost or stolen; scheduled rotation | +1, epoch 0 | — | One per remaining reader |
| Ordinary write | same | same | 0 |

The second row is the reason to keep the skip ratchet and not a plain random key per generation: a reader who
receives the ratchet state at epoch `n` can derive every later epoch and no earlier one (`vault.rs:215-220`),
so "the organisation may read from 1 December onward" is a cryptographic statement, not a promise. With only
a few hundred epochs per ring the ratchet's O(log) skipping is not needed (a hash chain would do); it is kept
because it is Kith's primitive, it is tested, and it is the same object a WNFS node uses
(`kith:spec/06-vault.md:87-88`).

Limits to state: a forward ratchet does not heal. Whoever steals a temporal key reads that lineage until the
next lineage (the property Megolm documents). The answer is lineage rotation on every removal, on every
device revocation and on a timer.

### 4.5 Operations

| Operation | Steps | Cost |
|---|---|---|
| **Create account** | Device makes the ring, epoch `(0, 0)`, inbound key pair; signs the genesis record (ring id = first 16 bytes of its SHA-256); seals the temporal key to its own xkey and to the recovery kit | 2 seals |
| **Add a device** | Kith `add_device` (manage policy signs; the device proves possession). Any existing device then seals the account ring's temporal key from revision 0 of the current lineage, plus the history links, to the new xkey | 1 seal. Nothing per collection |
| **Remove a device (retired, wiped by its owner)** | Kith `revoke_device`. New lineage of the account ring sealed to the remaining devices and readers | N seals, N = readers of the account ring |
| **Remove a device (lost, stolen)** | As above, then a *cascade request* to every collection ring the person can read: each ring's steward starts a new lineage the next time one of its devices is online (Keybase's lazy cascade) | 1 lineage per ring, lazily |
| **Share a collection with a person** | Resolve address → DID; verify their KEL and their newest signed epoch record; seal the collection's temporal key (history or from-now-on) to their epoch inbound key; sign the grant; append to the ring's membership log; Kith policy records the share so the server serves them the ciphertext | 1 seal |
| **Share with a group** | The group is a Kith group with its own ring. Seal the collection's temporal key to the *group ring's* epoch inbound key | 1 seal, whatever the group size |
| **Revoke a share** | New lineage for the collection, sealed to the remaining readers; server ACL updated at once through Kith policy | One seal per remaining reader |
| **Lazy re-encryption after a revocation** | New writes use the new lineage. An old object is re-sealed (fresh CEK, `key_generation + 1`) when it is next modified. A background *re-wrap sweep* in any reader's client re-wraps old CEKs (not content) under the new lineage so the old lineage's keys can be retired. "Deep re-encrypt" is an explicit action for a folder that matters | Sweep: 107 bytes and a few microseconds per object |
| **Public link** | Section 9.1: the link is a reader whose key is derived from a secret in the URL fragment | 1 seal (HPKE to the link's key) |
| **Service account, integration, bot** | A Kith `agent` device (its own `did:kith`, or a device of the org's) with an xkey. It becomes a reader of exactly the rings it needs and appears in each ring's reader list with role `agent` and a stated purpose. Cedar policy can test `amr` for `agent` | 1 seal per ring |

What a removed reader keeps, said plainly: everything already fetched and every CEK already unwrapped. The
vault spec says the same (`kith:spec/06-vault.md:44-47`). Revocation protects what is written afterwards and
stops further downloads; it cannot recall what was read.

### 4.6 History across lineages

When a lineage ends, the steward seals the old lineage's first temporal key under the new lineage's `K(l+1, 0)`
(a 98-byte ratchet state in a small sealed object). A reader who holds the new lineage from epoch 0 walks the
chain back as far as they are entitled; a reader added from epoch 3 of the new lineage cannot open the link.
This is Keybase's "each old seed encrypted under the next generation", restated for ratchets.

### 4.7 Recovery, and what happens when every device is lost

| Setting | Extra reader of the account ring | Every device lost |
|---|---|---|
| `recovery: kit` (default **[A]**) | An X25519 (later hybrid) key derived from a *generated* 256-bit secret, shown once as 24 words and offered as a file; the public half is a reader marked `recovery` | Recover the identity with Kith's recovery key, enrol a new device, enter the kit: the device opens the ring |
| `recovery: org` (org-managed accounts) | The org's recovery agent or steward | An admin approves; the org steward seals the ring to the new device. Visible in the membership log |
| `recovery: none` | Nobody | **All sealed data is permanently unreadable.** The identity can still be rotated and the address keeps receiving mail under a new lineage. The client must say so and offer to delete the unreadable ciphertext |

Why not reuse Kith's recovery words for decryption: the recovery reader's public key is stored on the server,
so every candidate phrase can be tested offline against it. Kith derives the signing key from words with a
salt that is the same for everyone and accepts five words (`recovery.rs:16-21`); that is tolerable for a key
that only signs a rotation, and not for a key that decrypts an archive. The owner's `drive-mind` already took
the route proposed here: the data root key is wrapped to an offline recovery identity and printed once as a
24-word mnemonic (`drive-mind:docs/design.md:217`). Kith's own rule also forbids one key for two primitives
(`kith:spec/01-identity.md:164-165`). Threshold recovery (shares of the kit held by contacts, as Apple's
recovery contacts) fits later: `pvlt` already uses Shamir shares for its unseal (`pvlt:docs/DECISIONS.md:31`).

### 4.8 Stewards, and the cost of dynamic groups

Kith decides membership by Cedar, including rule-based groups, and a "key steward" turns the decision into
keys (`kith:spec/06-vault.md:61-73`). Under E2EE the steward must hold the ring, so **the hub cannot be the
steward of a sealed ring**: it would be a reader.

| Group kind | Steward | Consequence |
|---|---|---|
| A person's own rings | Their devices | None |
| A shared folder, calendar, mailbox | Devices of members with the `share` right | A person added in policy while no steward is online sees the item listed but cannot open it until one is ("waiting for a key"). Keybase and Matrix have the same state |
| An org group defined by a rule ("everyone whose email ends in @acme.test") | An **org-run steward agent**: a headless client with an agent identity that watches membership and seals to newcomers | The agent is a reader of every ring it stewards and is shown as one. Without it, rule-based groups fall back to "an admin's device approves each join" |

### 4.9 Would MLS or Keyhive/BeeKEM fit better?

| Candidate | What it is | Fit | Verdict |
|---|---|---|---|
| **MLS** (RFC 9420; `openmls` 0.9.2, `mls-rs` 0.58.0) | Continuous group key agreement with forward secrecy and post-compromise security, O(log n) updates, a delivery service that orders commits | Built for messages in transit. Old epoch secrets are deleted on purpose; a member added later is not meant to read earlier traffic. Stored mail and files need the opposite: keys that open ten-year-old objects for someone added yesterday. One can bolt storage on (wrap a long-lived collection key under each epoch's exporter secret), but then every device must keep every exporter and the forward secrecy is gone | Not for at-rest keys. Good for (a) the live channel of a collaborative document (cursors, presence, update stream between online devices) and (b) groups of hundreds, where re-keying by one seal per member is too slow. Keep the ring behind a trait so an MLS-backed ring can be added |
| **Keyhive + BeeKEM** (Ink & Switch; `keyhive_core` 0.12.2, `beekem` 0.9.0) | A capability graph that is itself a CRDT, a concurrent TreeKEM variant that tolerates partitions, and "causal encryption" where each chunk's key embeds its predecessors' keys, giving up forward secrecy to keep history readable | The right shape for offline-first collaborative documents (R13, R16, R17): concurrent membership changes with no central ordering, history access that follows the causal graph. It overlaps Kith (its own delegation graph), and its README says pre-alpha, not for production, unaudited, construction not independently reviewed | Watch. Do not adopt in 2026. Kin has a server that can order epoch records, so it does not need BeeKEM's partition tolerance yet |
| **Skip-ratchet rings** (Kith today) | Forward-only hash ratchet per group, lineages for removal | Simple, already in Kith, and "from now on" access is exactly what the compliance hook needs | **Use**, with the additions of 4.2 |

---

## 5. Envelope and key formats

Everything in this section is a proposal **[A]**. It deliberately reuses the constructions the owner has
already specified, implemented and vectored in `pvlt` (`pvlt:docs/FORMAT.md`, crate `pvlt-format`), and adds
the public-key layer `pvlt` does not have. It follows the house rules collected in `conventions.md` §3: a
normative `docs/FORMAT.md` written before the code, a fixed prefix, big-endian fixed-width fields, SHA-256 and
HKDF-SHA-256 for everything Kin itself defines, DAG-CBOR for structured bodies, a Python reference and vectors
with `must_fail` cases.

### 5.1 Notation

As `pvlt:docs/FORMAT.md:14-28`: `a ‖ b` concatenation; `u8`…`u64` big-endian; `lp(x) = u16(len(x)) ‖ x`;
`tuple(a, b, …) = lp(a) ‖ lp(b) ‖ …`; ids are 16 bytes; every key is 32 bytes; all randomness from the OS.
`PREFIX = "KINS-v1" ‖ 0x00` (8 bytes) is the domain-separation prefix. As in `pvlt`, renaming the project does
not change the prefix or the magic bytes.

### 5.2 Suites and the seal

| Suite id | AEAD | Nonce | Use |
|---|---|---|---|
| `0x0001` | XChaCha20-Poly1305 | 24 B | Default everywhere (native and WASM) |
| `0x0002` | AES-256-GCM-SIV | 12 B | Optional |
| `0x0003` | AES-256-GCM | 12 B | WebCrypto-accelerated large blobs; FIPS-only deployments |

Identical to `pvlt:docs/FORMAT.md:34-46`. The seal is `pvlt` §3 unchanged:

```
info = PREFIX ‖ label ‖ 0x00 ‖ u16(suite) ‖ ctx
okm  = HKDF-SHA-256(IKM = K, salt = salt24, info = info, L = 64)
ek   = okm[0..32]      AEAD key for this unit only
ck   = okm[32..64]     key commitment, stored in clear, compared in constant time before any decryption
nonce (single shot): salt24 for 0x0001; salt24[0..12] for 0x0002 and 0x0003
nonce (chunk i):     salt24[0..19] ‖ u32(i) ‖ u8(last)  for 0x0001;  salt24[0..7] ‖ u32(i) ‖ u8(last) otherwise
```

Every AEAD key is used for one object, so random-nonce limits never apply (`pvlt:docs/FORMAT.md:40-43`).
Labels: `"object"` and `"wrap"`, as in `pvlt`.

### 5.3 Object header (104 bytes) and the two framings

| Offset | Size | Field | Value |
|---|---|---|---|
| 0 | 4 | `magic` | `"KINS"` |
| 4 | 1 | `version` | `0x01` |
| 5 | 1 | `kind` | `0x01` small (padded, single shot); `0x02` stream (chunked) |
| 6 | 2 | `suite` | 5.2 |
| 8 | 16 | `ring_id` | The keyring this object belongs to |
| 24 | 16 | `object_id` | Random; also the bucket key |
| 40 | 4 | `key_generation` | Starts at 0; +1 each time the object is re-sealed under a new CEK |
| 44 | 4 | `chunk_size` | 0 for small; plaintext bytes per chunk for stream |
| 48 | 24 | `salt` | Random per seal |
| 72 | 32 | `commitment` | `ck` |

Same offsets as `pvlt:docs/FORMAT.md:87-98` (with `domain_id` → `ring_id`, `dek_generation` →
`key_generation`), so `pvlt-format`'s header parser, STREAM reader and padding code can be generalised over the
prefix instead of rewritten. `ctx = header[0..48]`; the AEAD associated data is the whole header.

- **Small** (`pvlt` "fact", `FORMAT.md:107-121`): `header ‖ AEAD(pad(value))`, padded to the smallest class
  `256 · 4^k` bytes (256 B, 1 KiB, 4 KiB … 4 MiB). Used for summaries, events, cards, tasks, notes, key
  material, CRDT updates.
- **Stream** (`pvlt` "blob", `FORMAT.md:123-153`): plaintext `u64(len) ‖ data ‖ zero padding to padme(8 + len)`
  split into chunks; chunk `i` sits at byte `104 + i · (chunk_size + 16)`, so a client can fetch any range with
  an HTTP `Range` request. Padmé costs at most about 12% (`FORMAT.md:136`). `chunk_size`: 65,536 for mail (the
  `pvlt` default), 1,048,576 for files (the `drive-mind` choice, `drive-mind:docs/design.md:188`), a multiple of
  1,024 up to 16 MiB.

Readers obey the `pvlt` rules: reject an unknown suite or version; never release a chunk before its tag
verifies; fail on a missing final chunk, a short non-final chunk or non-canonical padding.

### 5.4 Content key and part keys

One CEK (32 random bytes) per object generation. An object with several stored parts derives a key per part,
which also stops the server presenting one part as another:

```
K_part = HKDF-SHA-256(IKM = CEK, salt = "", info = PREFIX ‖ "part" ‖ 0x00 ‖ lp(part))
part ∈ "raw" | "doc" | "sum" | "att/<n>" | "thumb" | "name" | "index" | …      (ASCII)
```

Each part is its own sealed object (own `object_id`, own salt) under `K = K_part`.

**Keyed-deterministic CEK for file content (D16, optional per ring).** To keep deduplication and stable
content addresses inside one ring, as `drive-mind` does (`drive-mind:docs/design.md:218`):

```
D      = HKDF-SHA-256(IKM = K(l, e), salt = "", info = PREFIX ‖ "dedup")
CEK    = HKDF-SHA-256(IKM = D, salt = "", info = PREFIX ‖ "det-cek"  ‖ 0x00 ‖ SHA-256(plaintext))
salt24 = HKDF-SHA-256(IKM = D, salt = "", info = PREFIX ‖ "det-salt" ‖ 0x00 ‖ SHA-256(plaintext))[0..24]
```

The same file sealed twice in the same ring and epoch gives the same ciphertext, so the server can dedupe it
and a version DAG can address ciphertext by hash. Cost: the server learns equality of two objects *within one
ring and epoch*. This departs from `pvlt`'s "fresh random salt for every object" rule and must be reviewed as
such. Never used for mail, and never across rings.

### 5.5 Wrapped keys (symmetric), 107 bytes

`pvlt:docs/FORMAT.md:158-171` unchanged: `version(1) ‖ suite(2) ‖ salt(24) ‖ commitment(32) ‖
AEAD(child key)(48)`, sealed with `K` = the parent key, label `"wrap"`, `ctx = wctx`, where `wctx` is rebuilt
by the reader from the row it is reading and never stored.

| Child | Parent | `wctx` |
|---|---|---|
| CEK | `K(l, e)` of the object's ring | `tuple("cek", ring_id, u32(l), u64(e), object_id, u32(key_generation))` |
| Epoch inbound private key (X25519 scalar, or the 32-byte X-Wing seed) | `K(l, e)` | `tuple("epoch-sk", ring_id, u32(l), u64(e), u16(kem_id))` |
| Child ring root secret | Parent ring `K(l, e)` | `tuple("child", parent_ring_id, u32(l), u64(e), child_ring_id, u32(child_lineage))` |
| Local index key, device cache key | Account ring `K(l, e)` | `tuple("local", ring_id, u32(l), u64(e), purpose)` |

`K(l, e)` is Kith's snapshot key at lineage `l`, revision `e` (`vault.rs:176-178`), used here *only* as a
wrapping and derivation key, never directly as an AEAD key. Shredding an object = overwriting its wrapped CEK
with zeros; a zeroed wrap is reported as `shredded` (`pvlt:docs/FORMAT.md:186-187`).

### 5.6 Sealed key (public-key wrap), HPKE base mode

Used when the sealer does not hold the ring's symmetric key: the ingest server for inbound mail, a sender
delivering to another account, an anonymous uploader to a file-drop link, a client submitting mail for relay.

```
enc, ct = HPKE.SealBase(pkR, info, aad = "", pt = 32-byte key)        RFC 9180 §6.1, single shot
info    = PREFIX ‖ "hpke" ‖ 0x00 ‖ lp(purpose) ‖ ctx
  purpose "cek":      ctx = ring_id ‖ u32(l) ‖ u64(e) ‖ object_id ‖ u32(key_generation)
  purpose "share":    ctx = ring_id ‖ u32(l) ‖ u64(first_epoch) ‖ key_id
  purpose "transit":  ctx = submission_id (16 bytes)
```

| Offset | Size | Field |
|---|---|---|
| 0 | 1 | `version` = `0x01` |
| 1 | 2 | `kem_id` (`0x0020` X25519; `0x647a` MLKEM768-X25519 once final) |
| 3 | 2 | `kdf_id` (`0x0001` HKDF-SHA256) |
| 5 | 2 | `aead_id` (`0x0003` ChaCha20Poly1305) |
| 7 | 8 | `key_id` = `SHA-256(pkR)[0..8]` |
| 15 | Nenc | `enc` (32 bytes for X25519; 1,120 for X-Wing) |
| 15 + Nenc | 48 | `ct` |

95 bytes with X25519, 1,183 with X-Wing. The HPKE AEAD is not key-committing, but the payload is a CEK and the
object seal's `ck` commits to it. HPKE base mode does not authenticate the sender: anything that must be
attributable carries a signature (5.7, 5.8).

### 5.7 Signed records (CDDL, RFC 8610; bodies are deterministic DAG-CBOR)

```cddl
ring-id   = bstr .size 16
key-id    = bstr .size 8
did       = tstr                      ; "did:kith:…"
signer    = tstr                      ; "<did>#<device id>", a device active in that DID's KEL
kith-sig  = { 1: signer, 2: tstr, 3: bstr, ? 4: any }    ; signer, Kith alg name, signature, WebAuthn data

role      = "owner" / "member" / "recovery" / "agent" / "keyservice" / "host" / "link"
right     = "read" / "comment" / "write" / "share" / "steward"

authority = {
  1: "self" / "share" / "org-policy" / "deployment",
  ? 2: did,                           ; the organisation
  ? 3: tstr,                          ; CID of the org policy root that carries the rule (Kith §8.6)
  ? 4: tstr,                          ; rule id inside the Kin settings block (5.10)
}

reader = {
  1: did,
  2: role,
  3: tstr,                            ; purpose shown to people: "compliance", "search", "recovery", …
  4: uint,                            ; first epoch readable in this lineage
  5: bool,                            ; true if the history links were also granted
  6: authority,
  7: key-id,                          ; the public key the share was sealed to
  ? 8: [+ right],                     ; default ["read"]; owner devices hold every right; "steward" may
                                      ;   sign the next epoch record; "write" may sign objects and records
}

epoch-record = {
  1: 1,                               ; version
  2: ring-id,
  3: uint,                            ; lineage
  4: uint,                            ; epoch (Kith revision)
  5: [uint, bstr],                    ; inbound key: kem_id, public key
  6: bstr .size 107,                  ; inbound private key wrapped under K(l, e)   (5.5)
  7: [+ reader],                      ; the COMPLETE reader list of this epoch
  8: bstr .size 32 / null,            ; SHA-256 of the previous record of this ring; null in the genesis
  9: bstr / null,                     ; history link: small sealed object with the previous lineage's
                                      ;   first temporal key, under K(l, 0)
  10: uint,                           ; created, Unix seconds
}
signed-epoch-record = [ bstr .cbor epoch-record, kith-sig ]
; ring_id = SHA-256(genesis epoch-record bytes)[0..16]: a ring is self-certifying, like a did:kith

key-grant = {
  1: 1,
  2: ring-id, 3: uint, 4: uint,       ; ring, lineage, first epoch
  5: bstr .size 98,                   ; skip-ratchet state: large ‖ medium ‖ small ‖ medium_ctr ‖ small_ctr
  6: did, 7: key-id,                  ; recipient and the key sealed to
  8: role, 9: tstr,                   ; role, purpose
  10: bstr .size 32,                  ; SHA-256 of the epoch record that lists this reader
  11: uint,                           ; issued
}
key-share = [ [uint, uint, uint],     ; HPKE kem, kdf, aead
              key-id, bstr, bstr ]    ; key id, enc, ct = HPKE-Seal([bstr .cbor key-grant, kith-sig])
```

Rules a client MUST apply (each one answers a published attack on someone else's system):

1. Accept an epoch record only if its signature verifies against a device that is active in the signer's KEL
   and the signer is a steward of the ring under the previous record. (Nextcloud: unauthenticated keys.)
2. Accept a reader entry only if its `authority` checks out: `self` = a device or the recovery key of the ring
   owner; `share` = signed by a steward; `org-policy` = the rule exists in the org policy root reachable from
   the org's KEL (`policy_root`, signed by the org's manage policy, `kith:spec/08-policy-dag.md:153-171`);
   `deployment` = the host agent of a deployment whose mode allows it. Anything else is shown as an
   **unauthorised reader** and the client refuses to write to that epoch.
3. Never write under an epoch older than the newest one seen for that ring (monotonic local state), so a
   server cannot roll a ring back to an epoch a removed reader still holds.
4. Open a key share only if the signed grant inside names this recipient, this key id and an epoch record the
   client has accepted. (Sign-then-encrypt with the recipient inside the signature.)
5. Never accept an empty or shorter reader list as "no change". (Nextcloud CVE-2023-28998.)
6. Reject an object or record signed by a reader whose entry lacks `write` (`comment` for comment streams),
   so write rights are checked by clients and not only by the server's Cedar decision (requested by
   `collab.md` §4.3.4).

### 5.8 Signatures

Records are signed by Kith device keys with Kith's algorithm names (`Ed25519`, `ES256`, `WebAuthn`;
`kith:spec/01-identity.md:36-46`) over a readable, domain-separated message in the style of Kith's key-event
message (`kith:spec/01-identity.md:55-64`), so a passkey prompt or a hardware key can display it:

```
kin ring epoch v1
ring: <hex ring id>
lineage: <n>
epoch: <n>
digest: <base64url SHA-256 of the record bytes>
```

A browser signs hundreds of grants without prompting by enrolling a *software device* with its own Ed25519
key (section 10.4); a passkey signs only the enrolment.

### 5.9 Public link

A public link is a reader principal (role `link`) whose X25519 key is derived from a 256-bit secret carried in the
URL fragment, so any steward can seal later lineages to it and it can be revoked on its own. The derivations,
the server-side record and the file-drop variant are in 9.1. The first draft of this section wrapped the target
key under a symmetric link key; that is superseded, because after a lineage change only the link's creator,
who alone holds the secret, could re-wrap, and removing any member would silently break every link. What a link
password does and does not protect is stated there too.

### 5.10 The Kin settings block in an organisation's policy root

Kith policy blocks are canonical DAG-JSON (`kith:spec/08-policy-dag.md:29-40`). Proposed: one optional root
member, `"settings": {"/": "<cid of a map: app id → settings block>"}` (a Kith change, section 16).

```json
{ "kin": "kin-org-settings/1",
  "e2ee": {
    "modes": ["sealed"], "default": "sealed",
    "custody": "org",
    "readableHeaders": [],
    "recovery": "org",
    "readers": [
      { "id": "compliance-2026", "agent": "did:kith:…", "purpose": "compliance",
        "principals": "Group::staff", "apps": ["mail", "files", "calendar"],
        "history": false, "notBefore": 1796083200, "notice": "blocking" } ],
    "keyService": null,
    "transit": { "journal": null, "dlp": null } },
  "links": { "public": "allowed", "maxDays": 30 } }
```

Because the root is committed by a `policy_root` event that must satisfy the org's manage policy, turning
access on is a quorum-signed, timestamped act that every member's client can verify and display, and Kith's
provenance record says which admins signed (`kith:spec/08-policy-dag.md:153-171`,
`kith:spec/10-delegated-administration.md` §10.8.1).

### 5.11 Storage layout

Bucket keys as `pvlt:docs/FORMAT.md:211-218`: `v1/<hex(tenant_id)>/<hex(object_id)[0..2]>/<hex(object_id)>`,
`application/octet-stream`, no user metadata. The ring id is in the object header (first 104 bytes), which a
reader of the bucket can see; that reveals grouping, not content. Rows in Postgres hold the readable metadata
of section 12 and the 95- or 107-byte key envelope.

### 5.12 Rejected alternatives

| Alternative | Why not |
|---|---|
| COSE_Encrypt with COSE-HPKE recipients as the envelope | The right long-term shape, and 5.7 is laid out so it maps onto it. Today `draft-ietf-cose-hpke-27` is not an RFC after 27 revisions, and COSE has no streaming mode. Revisit at format v2 |
| JWE (with the JOSE-HPKE draft) | JSON and base64 on every stored object |
| OpenPGP packets at rest | D1 |
| The age format for live objects | Text header of roughly 100+ bytes per recipient, a 128-bit file key, no binding to an object id, no padding. Good for exports and backups: `pvlt` uses it there |
| Kith's `SealedBox` and `Envelope` as they are | 4.2, gaps 4 to 8 |
| Sealing every CEK to every device | D3, D5 |
| BLAKE3 for commitments and KDF | Rejected in `pvlt` (`FORMAT.md:350-351`) for a reason that still holds: one KDF, available everywhere. BLAKE3 appears only inside `skip_ratchet`, which Kith already depends on |
| A random key per generation in place of the skip ratchet | Loses "from now on" readers without re-keying everyone (4.4) |

### 5.13 Vectors to write before any code

`derive`, `small`, `stream`, `wrap` (ported from `pvlt` with the new prefix), plus `part`, `det-cek`,
`sealed-key` (HPKE known-answer per suite), `ratchet` (state bytes, `K(l, e)` for fixed seeds), `epoch-record`
(bytes, digest, signature), `key-share`, `link`, and `tamper` cases: swapped part, swapped object id, wrong
ring, re-targeted share, stale epoch, shortened reader list, unknown KEM id.

---

## 6. Mail

### 6.1 The ingest path that leaves nothing decoded at rest

Mail from the outside world arrives over SMTP as plaintext inside TLS. The server necessarily holds it in
memory for a moment; the design goal is that it never reaches a disk, a queue, a log or a swap device in a
form the server can read later. Proton, Stalwart and Posteo's inbound encryption all work this way (section 2.1).

| Step | In RAM | Written |
|---|---|---|
| 1. `RCPT TO` | Resolve address → account, default mailbox (the address folder) and the account ring's newest **accepted** epoch record. Reject unknown recipients here | Nothing |
| 2. `DATA` | The message, bounded by the size limit. No plaintext spool: if memory pressure demands a spool, it is encrypted under a key that exists only in this process | Nothing readable |
| 3. Authenticate | SPF, DKIM, DMARC, ARC → an `Authentication-Results` value | Nothing |
| 4. Scan | Spam and phishing classifier, attachment malware scan (stream to the scanner over a local socket), URL reputation | Aggregate reputation counters keyed by sending IP and domain (not per recipient) |
| 5. Ingest rules | The recipient's server-readable rules (6.5) see the whole message: file into a mailbox, set keywords, reject, redirect, vacation reply | Nothing |
| 6. Thread | Blind index lookups of `Message-ID`, `In-Reply-To`, `References` (6.4) → `threadId` | Blind index entries |
| 7. Remote-content report | The HTML sanitiser lists remote resources and tracker verdicts (requirement R4). It becomes part of the sealed summary; nothing is fetched | Nothing |
| 8. Build parts | `raw` = the exact bytes received (with `Delivered-To` and `Authentication-Results` prepended); `doc` = the parsed document (DAG-CBOR: headers, body structure with byte offsets into `raw`, text and HTML bodies); `sum` = the list-view summary (from, to, subject, sent date, preview, attachment list, auth and spam verdicts, remote-content report), padded to 1 KiB | Nothing yet |
| 9. Seal | CEK ← 32 random bytes. Seal `raw` (stream, 64 KiB chunks), `doc` (stream or small) and `sum` (small) under their part keys. HPKE-seal the CEK to the epoch inbound public key (95 bytes) | Sealed objects to the bucket; one row with the readable metadata of section 12 and the sealed key |
| 10. Acknowledge | Zeroise buffers | Only after the writes are durable does the server answer `250`. Any failure before that is a `4xx`; the sender retries |
| 11. Notify | State change push (6.8) | Nothing |

Process hardening that makes "in memory only" mean something: no swap or encrypted swap, core dumps off,
locked pages for keys and message buffers where practical, `zeroize` on drop, and no message content in logs.
The owner's `pvlt-mem` crate already does the locked, guard-paged arena and core-dump hardening
(`pvlt:crates/pvlt-mem/Cargo.toml`, description).

**What this path does and does not protect.** It protects stored mail against a later database or bucket
leak, a backup that walks away, a curious operator and a demand for stored content. It does **not** protect
against a server that is malicious or compelled *at the moment of delivery*: plaintext exists there. Only
sender-side encryption (OpenPGP from outside, or internal delivery, 6.2) removes that.

### 6.2 Outbound

| Recipient | What the client sends | What the server necessarily sees |
|---|---|---|
| **External, no key known** | The client builds the RFC 5322 message, seals it to the server's *egress key* (HPKE, purpose `transit`; the key rotates daily and lives in memory or a KMS), and names the envelope in `EmailSubmission` | Envelope sender and recipients; the whole message at each delivery attempt, to DKIM-sign and transmit it. Between attempts the queued copy is under the egress key, so the operator **can** read queued outbound mail until it is delivered or bounced, then the key wrap is shredded. Scheduled send lengthens that window to the send time |
| **External, OpenPGP key found** | The client encrypts with `pgp` (rPGP): PGP/MIME (RFC 3156), header protection per RFC 9788 so the subject is hidden, SEIPDv2 when the key allows, ML-KEM-768+X25519 when the recipient publishes such a subkey (RFC 9980). Then as above | Envelope, outer headers (From, To, Date, Message-ID), size |
| **Internal** (same deployment, or another Kin deployment that advertises the capability) | The client seals the CEK directly to each recipient account's epoch inbound key and submits key envelopes plus references to the *same* sealed blobs it stored as its sent copy (7.5). The payload carries no Bcc field (RFC 9787 §9.4.1); the sender's Bcc list lives in a sender-only object | Sender and recipient accounts (it routes), sizes, time. No content, no subject. One stored ciphertext serves sender and all internal recipients |

Key discovery for outside recipients, in order: (1) keys the user has pinned in a contact; (2) Autocrypt
headers seen in earlier mail (read by the client from sealed documents, state kept in a sealed collection);
(3) WKD; (4) DANE OPENPGPKEY where the resolver validates DNSSEC. A browser cannot usually fetch WKD across
origins, so the server proxies the lookup and the client validates the certificate it gets back. That makes
the server a possible key-substitution point for *external* OpenPGP: say so, pin on first use, warn on change,
and follow RFC 9787 in never showing opportunistic encryption as a security guarantee. For recipients inside
Kin the question does not arise: device keys come from the recipient's self-certifying KEL, and the remaining
trust is the address → DID mapping (org-signed directory for org members; Kith alias back-links otherwise;
key transparency later).

Kin should also *publish*: a WKD endpoint for hosted domains (one more DNS name for the setup check of
requirement R2) serving each user's OpenPGP certificate. In 2026 that means a v4 Curve25519 certificate for
interoperability, optionally with an ML-KEM-768+X25519 encryption subkey, which RFC 9980 permits on v4 keys.
The private key is generated in the client and kept as a sealed object in the account ring. Inbound PGP/MIME
is stored like any message (sealed again) and decrypted by the client.

### 6.3 Drafts, sent copies, attachments

| Item | Handling | Leak to note |
|---|---|---|
| Drafts | Sealed by the client under the account ring (symmetric wrap). Autosave is debounced (for example every 30 s and on blur) and padded to size classes | Save cadence and coarse size |
| Sent copy | Sealed by the client before submission; internal recipients share its blobs | None beyond metadata |
| Sent by a legacy SMTP client | The server sees the message anyway; it relays it and then seals a sent copy to the account exactly as in 6.1 | As inbound |
| Inbound attachments | Not split out: the `doc` carries each part's byte range in `raw`, and the client range-reads the chunks it needs and decodes base64 locally | Sizes |
| Saving an attachment to Files | The client re-seals into the folder ring (download and upload). A later optimisation stores large attachments as their own parts so "save" is one key re-wrap | — |
| Outbound attachments | Built into the MIME message in the client | — |

### 6.4 Threading

`threadId` must be readable (JMAP's `Thread/get` and collapsed queries need it). The server assigns it at
ingest with a blind index in the style of `pvlt:docs/FORMAT.md:189-209`:
`HMAC-SHA-256(BIK_account, PREFIX ‖ "msgid" ‖ 0x00 ‖ message-id)`, where the per-account key is held by the
server (in the KMS or sealed store that holds the host keys, not in the database). A database leak then shows
only equalities. The operator, who holds the key, can test a guessed Message-ID; Message-IDs are not secrets.
For client-created mail the client passes the Message-ID in the clear at creation (the server sees it at
egress anyway) and names the thread it is replying in.

### 6.5 Rules and filters

Sieve cannot read sealed mail. Three places remain where a rule can run:

| Where | Can test | Stored | Use for |
|---|---|---|---|
| **Ingest rule** (server, before sealing) | Everything: headers, body, attachments, envelope, spam verdict | **Readable by the server, and labelled so in the interface**: a rule such as "from my bank → Finance" tells the operator that much | Filing, flags, reject, redirect, vacation. This is where almost all filtering belongs |
| **Metadata rule** (server, any time) | Age, mailbox, keywords, size, thread | Readable | Retention, auto-archive, auto-delete |
| **Client rule** (SDK, after decrypting) | Everything | Sealed | Rules the user will not disclose; anything applied to internal end-to-end mail, which ingest never sees in clear. Runs only when a client is online |

`redirect` to an outside address forwards plaintext by definition; the interface says so. Implementation
note: `sieve-rs` is AGPL-3.0-only (crates.io, today), so Kin needs its own rule engine; a JSON rule model
compiled for both server and SDK, with Sieve import and export later (RFC 9661 for the JMAP surface).

### 6.6 Search

No server-side search on a sealed account, and no "searchable encryption" either: a server-side token index
(HMAC of each word → postings) leaks which documents share words and which are fetched after each query, and
published leakage-abuse and injection attacks recover queries from exactly that **[R]**. Search is a client job.

| Element | Design |
|---|---|
| Engine | SQLite FTS5: `rusqlite` natively, SQLite compiled to WASM on the Origin Private File System in a worker in the browser. One engine and one schema on every platform |
| Source | The sealed `sum` (headers) and `doc` (bodies) that ingest already parsed. The client decrypts and tokenises; it never parses MIME or PGP to index |
| Order | Summaries first (search by sender and subject works within seconds of first sync), then bodies newest-first in the background |
| At rest on the device | Pages encrypted under a local index key that is wrapped by the account ring (5.5, `local`) |
| **Synced segments** | Any device may publish immutable index segments (term → message ids, no positions) as sealed objects in the account ring. A new device downloads segments first and verifies phrase matches by opening the candidate documents. This is the difference from Proton and Tuta, where each device rebuilds alone |
| JMAP | `Email/query` text conditions are refused by the server (`unsupportedFilter`); the SDK and the bridge answer them locally |
| Escape hatches | An org reader agent or hosted mode can run a real server-side index (section 8); an account may leave chosen headers readable (section 12) so sender and subject search work on the server. `client.md` §3.7's "try the server first" for scopes outside the local index applies to hosted accounts only |

Sizes and cold start **[E]**, for 100,000 messages with 3 KB of text each (300 MB of text): summaries at
1 KiB each are about 100 MB sealed; parsed documents perhaps 0.5 to 1 GB; an FTS5 index without positions is
roughly 10 to 20% of the text, so 30 to 60 MB. Building from nothing means downloading the documents: at
50 Mbit/s that is 1.5 to 3 minutes of transfer plus decrypt and index time, more on a phone. Fetching synced
segments is tens of megabytes. These are arithmetic, not measurements: benchmark before promising anything.

### 6.7 Spam, phishing and abuse when the operator can read nothing

| Need | How |
|---|---|
| Inbound spam and phishing | Full content classification at ingest (6.1 step 4). Verdict stored as readable keywords (`$junk`, `$phishing`) and inside the sealed summary |
| Retroactive action (a campaign identified an hour later) | Content cannot be rescanned. Optional: keep blind fingerprints for 30 days (HMACs of URL hosts and attachment hashes under a server key) so matching messages can be flagged by metadata. Cost: equality leakage on links and attachments for that window |
| User feedback | "Report spam" sends, by the user's choice, either the message itself or features only (sending domain, DKIM domain, list id, hashed URLs) |
| Knowing the user's correspondents | The server already sees every outbound envelope, so it can keep a blind set of addresses the account has written to at no new cost. The address book itself stays sealed (9.3) |
| Outbound abuse | External mail is visible at egress, so outbound filtering, rate limits and feedback-loop handling work as on any server. Kith's proof-of-work account score can price sign-ups (`kith:docs/roadmap.md`, "Proof of work as an account score") |
| Internal end-to-end abuse | The server cannot scan it. Controls: authenticated senders, rate limits, and *verifiable reports*: a recipient who reports a message hands over its CEK; the key commitment and the sender's signature prove what was sent (message franking, in effect) |
| Illegal content at rest | The operator can act on reports and metadata only: suspend, shred keys, preserve ciphertext. Reports about a public link include the fragment, so the operator can open that one item |

### 6.8 Push without content

JMAP push is content-free by design: a `StateChange` carries only state strings (RFC 8620 §7.1, read in the
cached text). Web Push payloads are encrypted to the browser's subscription key (RFC 8291), so the push
service sees size and timing. A sealed account's notification text is produced on the device: the service
worker (or the iOS notification extension, the Android service) fetches the new sealed summaries, opens them
with the ring key it holds, and shows sender and subject; if it cannot (locked), it shows "New mail". The
email-delivery push draft (`draft-ietf-jmap-emailpush-05`) may carry email properties in the push itself; for
a sealed account those are the readable properties plus the sealed summary bytes, which fit a 4 KB payload.

### 6.9 Vacation responder, invitations, lists, catch-alls

| Feature | Under sealed mode |
|---|---|
| **Vacation responder** | Runs at ingest, so its subject and body are **server-readable by nature** (they are sent to anyone who writes). The per-sender "already replied" memory is a blind HMAC set with an expiry, not a list of addresses |
| **Calendar invitations arriving by mail** | Ingest sees the `text/calendar` part in RAM and seals a *pending invitation* object to the account ring (Proton's server does the equivalent). The client adds it to the right calendar when it is next online. Replies from outside attendees queue the same way. Automatic accept or conflict detection is a client or org-agent job |
| **Group address inside an org** (team@) | A group ring with its own inbound key: mail is sealed once to the group, members read through the group ring. One seal, hidden membership, no fan-out |
| **Distribution list with outside members** | The list expander is an ingest point: the message reaches it in clear (from outside) or transit-sealed (from a member), is relayed to outside members in clear and sealed to inside members. A list address is therefore a server-readable function, and is labelled so |
| **Subscribed mailing lists** | Ordinary inbound mail; an ingest rule on `List-Id` files it |
| **Catch-all** | Address folders are created only for configured addresses and aliases; everything else lands in one catch-all folder with the envelope address inside the sealed summary. Otherwise a spammer creates a folder per guess |
| **The arrival address** | `jmap.md` (D6) proposes readable `deliveredTo` and `envelopeFrom` columns. For a sealed account `envelopeFrom` belongs in the sealed summary (it is the sender). `deliveredTo` is implied by the address folder and is the account's own address; leaving it readable costs little |

### 6.10 What a legal demand can still obtain

Ciphertext and the readable metadata of section 12; transit logs (envelope sender and recipient, time, size,
source IP) for as long as they are kept; and, prospectively, anything visible at ingest and egress, because a
server can be ordered to copy mail as it passes. Sealing at rest does not prevent a prospective order. Only
mail that arrives already encrypted, or internal mail, is out of the server's reach. Keep transit logs short
(for example 7 to 14 days **[A]**) and say what they contain.

---

## 7. What sealed storage does to the protocol

### 7.1 The rule

A JMAP server answers from what it can read. For a sealed account that is the metadata of section 12; everything
else is computed by a party that holds keys: Kin's web client, the SDK inside a third-party app, or the local
bridge. RFC 8621 was written for a server that parses mail: `Email/get` returns parsed headers and bodies,
`Email/query` searches text, `SearchSnippet/get` highlights matches, `Email/parse` opens attached messages, and
`EmailSubmission` derives the SMTP envelope from the From, To, Cc and Bcc headers when the client sends none
**[V]** `rfc8621.txt:4212-4232`. Each of these moves to the client or is refused. Nothing else in JMAP needs to
change: state strings, `/changes`, push and blobs never depended on content.

### 7.2 How a sealed account is advertised

Capability URLs use the placeholder domain of `jmap.md` §3.4 (`https://kin.example/ns/jmap/…`) **[A]**.

| Where | Value **[A]** |
|---|---|
| Session `capabilities` | `"https://kin.example/ns/jmap/sealed": {"formats": [1], "aeadSuites": [1, 3], "kems": [32], "maxInlineSummary": 2048, "egress": [{"keyId": "…", "kem": 32, "pk": "…", "notAfter": "…"}]}`. The egress keys are the daily HPKE keys of 6.2 |
| Sealed account | `accountCapabilities` lists `…/sealed` and one profile per app (`…/sealed-mail`, `…/sealed-submission`; later `…/sealed-calendars`, `…/sealed-contacts`, `…/sealed-files`, `…/sealed-docs`). It does **not** list `urn:ietf:params:jmap:mail` or `urn:ietf:params:jmap:submission` |
| Value of `…/sealed` per account | `{"ring": "<b64url 16 bytes>", "lineage": 3, "epoch": 12, "epochRecordBlobId": "…", "custody": "member", "readableHeaders": [], "readers": [{"did": "…", "role": "recovery", "purpose": "recovery"}]}`. A convenience copy for the banner of 8.3; the signed epoch record (5.7) is authoritative and the client verifies it |
| Hosted account (host agent is a reader) | Lists the standard capabilities, so every JMAP client works, and also `…/sealed`, so Kin's client still verifies and shows the readers |
| Request | `"using": ["urn:ietf:params:jmap:core", "https://kin.example/ns/jmap/sealed-mail"]`. `Mailbox/*`, `Thread/*`, `Email/*`, `Identity/*`, `EmailSubmission/*` and `VacationResponse/*` are then served under the profile of 7.3. A request that names only `urn:ietf:params:jmap:mail` for a sealed account gets `accountNotSupportedByMethod` ("the account does not support this method or data type", **[V]** `rfc8620.txt:1205-1207`) |

**Decision.** A *profile* of RFC 8621 under its own capability, keeping the standard type and method names.
The store, `/changes`, StateChange type names, push and the SDK's generic JMAP code are then shared by sealed
and hosted accounts. Strongest alternative: serve sealed accounts under the standard capability with empty
values. It loses because `preview` is a non-null `String`, `bodyStructure` a non-null `EmailBodyPart` and
`hasAttachment` a `Boolean` (`jmap.md` §5.4), so every generic client would show a mailbox of blank messages
instead of the honest "no mail account here, use the bridge". Second alternative: new type names
(`SealedEmail/get`): clean, but it duplicates every code path and every push type name for no gain.

### 7.3 Method by method

| Method or object | Sealed account | Answered from |
|---|---|---|
| Session, `Core/echo`, upload and download endpoints, `Blob/upload`, `Blob/get`, `Blob/lookup` (RFC 9404) | Unchanged. Bytes are KINS objects (5.3); download returns ciphertext with a Kin media type | Blob store |
| EventSource, WebSocket push, `PushSubscription`, `StateChange`, the `EmailDelivery` pseudo-type | Unchanged: content-free by design (6.8) | State strings |
| `Mailbox/get`, `/changes`, `/set` | Unchanged except the name: `name` is `null`, plus `sealedName` (small sealed object, base64url) and `nameTag` (below). `role`, `parentId`, `sortOrder`, `isSubscribed`, `myRights`, `shareWith` and all four counts stay readable and server-computed. Address folders (`jmap.md` §9.7) keep a readable `name` equal to `deliveryAddress`, which the server knows anyway | Rows |
| `Mailbox/query` | Filters `parentId`, `role`, `hasAnyRole`, `isSubscribed` and sort `sortOrder` work; filter `name` → `unsupportedFilter`, sort `name` → `unsupportedSort` **[V]** `rfc8620.txt:2622-2629` | Rows |
| `Thread/get`, `/changes` | Unchanged | `threadId` (6.4) |
| `Email/get` | The seven metadata properties (`id`, `blobId`, `threadId`, `mailboxIds`, `keywords`, `size`, `receivedAt`) unchanged; vendor `sealed` (7.4). Any header or body property → `invalidArguments` naming it, unless it is in the account's `readableHeaders` | Rows |
| `Email/changes` | Unchanged | Modseq (`jmap.md` D11) |
| `Email/query`, `/queryChanges` | Filters `inMailbox`, `inMailboxOtherThan`, `before`, `after`, `minSize`, `maxSize`, `hasKeyword`, `notKeyword`, the three `*InThreadHaveKeyword`, and `hasAttachment` (from the `$hasattachment` keyword set at ingest, section 12) work; `text`, `from`, `to`, `cc`, `bcc`, `subject`, `body`, `header` → `unsupportedFilter`. Sorts `receivedAt`, `size`, `hasKeyword`, `*InThreadHaveKeyword` work; `from`, `to`, `subject`, `sentAt` → `unsupportedSort`. `collapseThreads` works | Rows |
| `Email/set` update and destroy | Keyword and mailbox patches unchanged. Destroy removes rows and schedules blob collection; *shred* (zero the key envelope, `pvlt:docs/FORMAT.md:186-187`) is a vendor update | Rows |
| `Email/set` create | The standard form (server builds MIME from properties) → `invalidProperties`. The sealed form takes metadata plus `sealed` (7.5) | Client |
| `Email/copy` | Allowed when the call carries vendor `keyEnvelopes: Id[String]` (creation id → envelope sealed to the destination ring); otherwise `invalidArguments` | Client |
| `Email/import` | Importing a plaintext blob is refused (it would put plaintext at rest); the sealed form imports client-sealed objects (7.6) | Client |
| `Email/parse`, `SearchSnippet/get` | `accountNotSupportedByMethod`; the SDK does both | Client |
| `Identity/*` | Unchanged; `textSignature` and `htmlSignature` move to a sealed `sealedSignature` because the client composes | Rows |
| `EmailSubmission/set` create | Explicit `envelope` required; vendor `transit` and `internal` (7.5). `undoStatus`, `sendAt`, FUTURERELEASE holds and `onSuccessUpdateEmail` unchanged | Rows |
| `VacationResponse` | Unchanged, server-readable by nature (6.9), and the interface says so | Row |
| `Quota` (RFC 9425) | Unchanged; counts ciphertext bytes | Rows |
| `SieveScript` (RFC 9661) | Ingest rules only, labelled server-readable (6.5) | Row |
| `Principal`, `ShareNotification` (RFC 9670), `shareWith` | Unchanged: who shares with whom is readable (section 12) | Rows |
| Object Metadata (`draft-ietf-jmap-metadata-05`) | Plugin values attached to sealed objects must themselves be sealed: convention `{"sealed": "<b64url small object>"}` under the plugin's namespace | Client |

New Kin types under `…/sealed`, with the standard verbs **[A]**: `Ring` (`/get`, `/changes`: ring id, owner,
current lineage and epoch, epoch-record blob ids), `EpochRecord` (`/set` create only: the server checks the
signature against the signer's KEL, the hash chain, monotonic epochs and the org's required readers of 8.4, and
otherwise refuses with `forbidden`), `KeyShare` (`/get`, `/set`, `/query` by recipient: the sealed grants of
5.7, held for offline recipients, which closes Kith gap 1 of 4.2).

`nameTag` **[A]**: `HMAC-SHA-256(K_tag, PREFIX ‖ "mbox-name" ‖ 0x00 ‖ parentId ‖ 0x00 ‖ NFC(casefold(name)))[0..16]`,
with `K_tag` a 32-byte key created at ring genesis and stored as a sealed object in the ring. The server
enforces sibling uniqueness on `(parentId, nameTag)`, which RFC 8621 requires and which two offline devices
would otherwise violate, without learning the name. Cost: equal names under one parent are visible as equal,
which uniqueness forbids anyway.

### 7.4 The `sealed` property of an Email

Server-set at ingest, client-set on create, immutable afterwards **[A]**:

```json
"sealed": {
  "v": 1,
  "ring": "<b64url, 16 bytes>",
  "lineage": 3, "epoch": 12, "keyGeneration": 0,
  "keyEnvelope": "<b64url: 95-byte HPKE sealed key (5.6) or 107-byte wrap (5.5)>",
  "origin": "ingest | client | smtp-submission | import",
  "parts": {"raw": "<blobId>", "doc": "<blobId>"},
  "summary": "<b64url: the 1 KiB-class sealed summary, inline so a list page is one round trip>",
  "sealedSize": 70336,
  "signer": "did:kith:…#<device id> | null",
  "sig": "<b64url> | null"
}
```

- `blobId` equals `parts.raw`, so the standard property still names the message; what it names is sealed.
- `origin` tells the reader whether the server ever held the plaintext (`ingest`, `smtp-submission`, `import`)
  or not (`client`). The client shows the two differently. It is readable by construction: an HPKE envelope
  from the ingest server and a symmetric wrap from a client are different objects.
- `size` keeps its RFC 8621 meaning (octets of the raw message): measured at ingest, declared by the client
  otherwise. The server cannot check a declared size; quota uses `sealedSize`.
- `signer` and `sig` (client-created objects only): an Ed25519 or ES256 signature by a Kith device over
  `"kin object v1" ‖ ring ‖ object ids ‖ SHA-256 of each sealed part`. Internal recipients verify it against
  the sender's KEL and check that the From address maps to the signer's DID (6.2); an abuse report reveals the
  CEK and the signature together, which proves what was sent (6.7).
- Fifty summaries inline cost about 50 × 1.4 KB = 70 KB per list page in base64 **[E]**, one request.

### 7.5 Composing and sending

1. The client builds the RFC 5322 message with `mail-builder`. Following RFC 9787 §9.4.1, no Bcc field goes
   into the payload and Bcc recipients are not considered when choosing keys for the others **[V]**
   `rfc9787.txt:1874-1894`. The server's duty to strip Bcc at delivery (`rfc8621.txt:4560-4562`) cannot be
   performed on sealed bytes, so the client does it.
2. CEK; seal `raw` (stream), `doc` and the recipients' `sum` under part keys (5.4); wrap the CEK under the
   account ring's `K(l, e)`; the sender-only facts (the Bcc list, a note) go into a second small object under
   the sender's ring. `Email/set` create in Drafts with `keywords: {"$draft": true}` and `sealed`.
3. Send with `EmailSubmission/set` create: `identityId`, `emailId`, an explicit `envelope` (the server cannot
   derive it from headers it cannot read), and the vendor arguments:
   - `transit`: `{"egressKeyId": "…", "blobId": "<the RFC 5322 bytes HPKE-sealed to that egress key, purpose transit, 5.6>"}`, present when any recipient is external;
   - `internal`: `[{"rcpt": "bob@customer.example", "ring": "…", "lineage": 7, "epoch": 2, "keyEnvelope": "<95 B sealed to Bob's epoch inbound key>"}]`, one entry per internal recipient including each Bcc recipient;
   - `journal`: the extra envelope an org may require (8.7).
4. The server checks the identity and the envelope against Kith policy, creates rows in each internal
   recipient's account that point at the *same* `raw` and `doc` blobs (reference-counted) with the recipient's
   own envelope, queues the transit blob for external recipients (6.2), and runs `onSuccessUpdateEmail` (move
   to Sent, clear `$draft`).
5. What the server cannot check: that an internal envelope opens the same CEK, or that the transit bytes equal
   the sent copy. The first is caught by the recipient (the AEAD fails or the sender's signature does not
   verify); the second is the sender's own business.

### 7.6 Import and migration

| Path | How | What the server sees |
|---|---|---|
| Server-side fetch from an old account (IMAP fetch, "continuous fetch" in `product.md` M3) | The fetcher feeds the ingest path of 6.1: plaintext in RAM, sealed to the account's epoch inbound key; `origin: import` | Every old message, once, in RAM |
| Client-side import of a file (mbox, EML, Takeout archive) | The client or the bridge parses and seals; sealed `Email/import` form | Ciphertext only |
| Export | The SDK writes mbox or EML; an org reader exports for eDiscovery (8.7); `age` archives for backups (as `pvlt` does) | Nothing |

The epoch inbound key is what makes server-side migration possible without breaking the at-rest promise: the
fetcher seals to a public key and never holds a decryption key.

### 7.7 The client SDK: "a good API" for sealed data

A sealed account's useful API is the SDK, because only key holders see content. Proposed crates **[A]**, all
Apache-2.0:

| Crate | Content | Targets |
|---|---|---|
| `kin-seal` | Formats of section 5, HPKE (`hpke` 0.15), wraps, epoch-record and key-share validation, vectors. Also linked by the server's ingest | `no_std` + `alloc`; native and `wasm32-unknown-unknown` |
| `kin-keys` | Ring state on top of the split Kith vault crate (D19); device key providers: OS keystore, non-extractable WebCrypto, PRF-wrapped (10.4), file; the recovery kit | All |
| `kin-sync` | JMAP client on the shared `jmap-types` crate (`jmap.md` D13); local store on SQLite (`rusqlite` natively, `sqlite-wasm-rs` on OPFS in the browser, `client.md` D4); outbox and conflict rules (`client.md` §3.6); the sealed profiles | All |
| `kin-mail` | MIME with `mail-parser` and `mail-builder`; summaries; the shared JSON rule engine (6.5); FTS5 index and synced segments (6.6) | All |
| `kin-sdk` | The façade: decrypted RFC 8621 shapes (`Email` with `subject`, `from`, `bodyValues`, …), JSCalendar, JSContact, files, documents; an event stream | All |
| Bindings | `wasm-bindgen` with generated TypeScript declarations; `uniffi` 0.32.2 for Swift and Kotlin (MPL-2.0, file-level copyleft: acceptable as a dependency, flagged); a C ABI | — |

Rules for SDK users: the SDK runs where keys are allowed to be. A third-party app is enrolled by the user as its
own Kith device (kind `agent` for a service, `software` or `passkey` for an interactive app) and becomes a reader
only of the rings it is granted. It never receives the user's device keys. It appears in the device list and in
each ring's reader list, so its access is as visible as an org's.

### 7.8 The local bridge

A desktop daemon or container that runs the SDK and serves standard protocols on loopback after decrypting.
Proton Bridge is the reference: it starts "local IMAP/SMTP servers", needs an OS keychain, and is updated by a
launcher that "ensures that nobody tampered with the app's files by verifying their signature using a hardcoded
public key" **[V]** `github.com/ProtonMail/proton-bridge` README (GPL-3.0, so ideas only). EteSync DAV does the
same for calendars and contacts: "a local CalDAV and CardDAV server", on `localhost:37358`, with a generated
"DAV specific password" **[V]** `github.com/etesync/etesync-dav` README.

| Aspect | Design **[A]** |
|---|---|
| Identity | Its own Kith device (kind `agent`, purpose `bridge`) under the user's DID, enrolled from an existing device; listed and revocable like any device; a reader of the account ring |
| Protocols | JMAP with the standard capabilities (mail, submission, contacts, calendars, filenode); IMAP4rev2 and rev1 (the IMAP gateway of `mail.md` D17, run against the decrypted replica); SMTP submission; CalDAV and CardDAV; WebDAV for files |
| Ports | Loopback only by default. Suggested 1143 (IMAP) and 1025 (SMTP) as Proton uses **[R]**; one HTTPS port for JMAP and DAV |
| Local credentials | A random password per client app, generated by the bridge; never the user's Kith credential |
| Local store | The full replica in SQLite with page encryption (`client.md` §3.8), its key in the OS keychain; the FTS5 index answers IMAP `SEARCH` and JMAP text filters |
| Sending | Exactly 7.5: the bridge seals the sent copy and builds the transit and internal envelopes |
| Updates | Reproducible builds; signed releases checked by a launcher with a pinned key |
| Local attack surface | Other local users and web pages can reach loopback ports: require the per-app password, check `Host` against DNS rebinding, refuse cross-origin browser requests |
| Org-run bridge (IMAP for many users) | Holding users' keys on an org server is org custody: it is the org reader agent (H2 in 8.2) running an IMAP front end, and it is listed as a reader |

### 7.9 Legacy IMAP and SMTP against a sealed account

| Access | Sealed account | Hosted account (or a deployment-run reader) |
|---|---|---|
| IMAP to the server | **Not offered**: the server cannot produce headers or bodies. Autoconfig points at the bridge | Offered (`mail.md` D17) |
| SMTP submission to the server (465, 587) | Allowed. The server sees the message it is relaying anyway (6.2), seals the sent copy at once as at ingest, and delivers to internal recipients through the ingest path. Those copies carry `origin: smtp-submission` and the client marks them "not end-to-end" | Allowed |
| POP3 | Never (`mail.md` D17) | Never |
| App passwords (`mail.md` question 3) | Send-only on a sealed account: an app password cannot read anything, because there is nothing to read without keys | Read and send |

Tuta takes the same line and states the reason: it does not support IMAP, POP3, SMTP or third-party clients
because it "cannot guarantee end-to-end encryption" that way **[V, secondary]** (search summary of
tuta.com/support and tuta.com/blog/desktop-clients-tutanota). Kin keeps standard clients through the bridge
instead of giving them up.

### 7.10 GraphQL, REST, MCP

The same rule covers the other surfaces (R19, and the REST send call and MCP endpoint of `product.md` M3):
over a sealed account a server-side resolver can return readable metadata and sealed bytes, nothing else.
The useful forms run locally: the SDK can serve a GraphQL schema over the decrypted replica, and the bridge can
host an MCP server for local tools. A local AI tool reading decrypted mail through the bridge reads with the
user's device keys; the bridge lists such clients and asks before granting each. Section 13 gives the cost.

---

## 8. The organisation hooks

The owner's confirmed default (requirements.md, "Decisions the owner confirmed", 2026-11-22): sealed by default;
"An org can switch on a visible compliance key or a hosted mode to get server-side search, compliance logging
and IMAP." This section designs those two and the three neighbours a compliance buyer will ask for.

### 8.1 Rules every hook obeys

1. **Every party that can decrypt is a reader in the signed membership log** of the ring (5.7). A client
   shows the reader list and refuses to write under an epoch that lists an unauthorised reader (5.7 rule 2).
   There is no silent escrow; this is the one property the design exists to keep.
2. **Access needs a signed authority**: `self`, `share`, `org-policy` (a rule in the org's policy root, signed
   by its admin quorum) or `deployment` (the host agent, where the deployment allows hosted mode).
3. **"From now on" is the default.** A new reader gets the ratchet state at a new epoch (4.4), so earlier
   content stays unreadable to it. History is a separate, stronger grant.
4. **Turning a hook off is a lineage change.** What the reader already held stays readable to it; the design
   says so and cannot do better.
5. **Most compliance needs no keys.** Metadata audit, retention and legal hold of ciphertext work on a fully
   sealed account.
6. **Members are told, and so are their internal correspondents**, before content they write becomes readable.

### 8.2 The mechanisms

| | **H0 Metadata audit, retention, hold** | **H1 Transit hooks** | **H2 Org reader agent** ("visible compliance key") | **H3 Org key service** | **H4 Hosted mode** | **H5 Client event hooks** |
|---|---|---|---|---|---|---|
| What it is | Server-side records and rules over the readable metadata of section 12 | Journal copy and DLP verdict at the SMTP boundary, computed in RAM during ingest and egress | An org identity added as a reader of members' rings from epoch N by signed org policy | A reader whose private key never leaves an org-run service; every unwrap is a logged call (Google CSE's model: `unwrap` takes `authentication`, `authorization`, `reason`, `wrapped_key` and returns the key **[V]** developers.google.com/workspace/cse/reference/unwrap) | The deployment's own host agent is a reader (D2) | The client reports signed events the server cannot see |
| Org sees | Who signed in, from where; device changes; who shared what with whom; object ids, sizes, times; submission envelopes; admin actions | Copies of external inbound and outbound mail, sealed to the org's journal key; DLP verdicts | Content of every ring in scope from epoch N (history only if granted) | Every access request: who, which object, why; content only through its own unwraps | Whatever the operator's tools expose: search, export, previews | Signed records such as "opened", "exported", "printed", "downloaded attachment" |
| Operator sees | The same metadata (it produces it) | Nothing new: it already holds transit plaintext in RAM (6.1, 6.2) | Nothing, if the agent runs on org infrastructure with org-held keys. Everything, if the operator hosts the agent with the key: that is H4 under another name, and the reader entry must say so | Wrapped keys only | Everything | The events, if they flow through the server |
| Needs member devices? | No | No | Custody `org`: no (the org steward creates the epoch). Custody `member`: yes, the member's client must create the epoch (D10) | Same as H2 | Same as H2 | Yes (the client produces the events) |
| Internal e2e mail covered? | Metadata only | **No**: it never passes the server in clear | Yes, from epoch N | Yes | Yes | Yes, as events |
| Turned on | Always on; retention and hold are org settings | Immediately, for new traffic | Custody `org`: at once. Custody `member`: when each member's client next comes online | As H2 | As H2 | At the next client start |
| Turned off | Settings change | Immediately | New lineage without the agent; it keeps what it held | As H2 | New lineage without the host agent; the server deletes its keys (unprovable); optional deep re-encrypt (8.5) | Immediately |
| Typical use | Audit log, SIEM export, retention, legal hold | Journaling and DLP of external mail | Journaling of internal mail, eDiscovery, DLP after the fact, leaver hand-over | Break-glass and eDiscovery with a per-access log (H3a); full org custody of every read (H3b) | Server-side search, Sieve on stored mail, IMAP, CalDAV, CardDAV, WebDAV, previews, virus scanning, AI features | Evidence of client-side handling |

H3 has two forms. **H3a**: the key service is one extra reader, used only by privileged tools (eDiscovery, a
leaver's hand-over); members read with their own device keys as usual. **H3b**: the Google CSE form, where member
devices are *not* readers and every read asks the key service to unwrap, authenticated by a Kith access token
plus an authorisation from the Kin server (Google's two-token model, 2.4). H3b gives the org instant revocation
and a log of every read, at the cost of offline use (keys cached for a TTL at most) and of making the key
service's uptime the mailbox's uptime. Google's `privilegedunwrap` returns a key "without checking the original
document or file access control list" for data exported from Google **[V]**
developers.google.com/workspace/cse/reference/privileged-unwrap; Kin's equivalent is H3a.

**Recommendation.** H4 exists from the start as a deployment option, because the walking skeleton runs on it
(section 14, E0 and E1). With the first organisation release (`product.md` M2) ship H0, H1, H2 (the owner's
"visible compliance key") and the org-level choice of H4 (the owner's "hosted mode"); H5 and H3a with the
compliance milestone (M9); H3b only on demand. Default for every new organisation: none of H1 to H5. Strongest alternative: one
"compliance mode" switch that turns on H2 and H4 together. It loses because it hands the operator content an
org may only want its own agent to see, and because H2 alone already gives journaling and eDiscovery.

### 8.3 Telling members, and their correspondents

| Who | What they see **[A]** |
|---|---|
| The member | A persistent indicator per app ("Acme compliance can read mail you receive from 1 Dec 2026 on"), built from the verified reader list, not from a server flag. A notice period: the rule's `notBefore` (5.10) is shown when the policy is committed. `notice: "blocking"` makes the client show it before anything else; acknowledging is notice, not consent, and the policy applies either way |
| An internal sender | Before sealing to a recipient, the sender's client fetches the recipient ring's newest epoch record (it needs the inbound key anyway) and shows its non-owner readers: "Readable by Acme compliance and by Bob". Wire marks conversations with a held participant for everyone (2.4); this is the same rule |
| A person sharing a folder or calendar | The same, for the recipient's account ring, because a share sealed to Bob's inbound key is readable by Bob's org agent |
| External correspondents | No protocol exists to tell them. An org may add a footer; the client does not pretend otherwise |
| A member leaving the org | Their account's readers and custody are listed on the leave screen; personal data export runs from their own client |

### 8.4 Authorisation and audit in Kith

- **The switch** is the settings block of 5.10 inside the org's policy root. A `policy_root` event "MUST satisfy
  the manage policy, so the org's admin quorum signs every grant", and verifiers record which signers made it
  so **[V]** `kith:spec/08-policy-dag.md:153-163`. Turning on a reader is therefore a quorum-signed,
  timestamped act that every member's client verifies before it seals to the new reader.
- **The agent** is an org `did:kith`. Its devices are of kind `agent` ("a non-human actor … holding its own
  key", login `amr: agent`, enrolment refused unless `aal` is 1 and caps are `[]` or `["session"]`) **[V]**
  `kith:spec/01-identity.md:185-195`, or of kind `hardware` when the signing key sits in an HSM (same table).
  Its xkey private half should live in an HSM or KMS, or be split between custodians with Shamir as `pvlt`
  does for its unseal (`pvlt:docs/DECISIONS.md:31`).
- **Who may use the agent**: Cedar policies on the agent's own service (`mayDiscover`, `mayExport`,
  `mayPlaceHold`), with AAL 2 for the operators, and every action in the org's audit log (`product.md` M9
  already requires that for the eDiscovery tool).
- **What the server enforces without reading**: epoch records are readable signed CBOR, so for every ring in an
  org rule's scope the server refuses an `EpochRecord/set` whose reader list lacks the required reader
  (`forbidden`, with `requiredReaderMissing`). It cannot make a member's client create an epoch. For an
  account still sealed to a pre-policy epoch the org chooses: `defer` (inbound mail gets `451` for up to 24 h)
  or `deliver-flagged` (sealed to the old epoch, readable keyword `$kin-uncovered` so the gap is visible to
  compliance staff).
- **Hub stewardship stays off in sealed mode** (`cryptpad.md` §10.6, `collab.md` §4.3.9): a hub that stewards
  a ring is a reader. Where an org wants automatic stewardship for rule-based groups, it runs a steward agent,
  which is listed (4.8).

### 8.5 Turning hooks on and off, and what happens to older data

| Transition | Key operation | Older data | Who must act |
|---|---|---|---|
| Sealed → H2 "from now on" | Epoch +1 with the agent (4.4); one seal per ring to the agent | Unreadable to the agent | Custody `org`: the org steward. Custody `member`: each member's client |
| Sealed → H2 "with history" | The agent receives the lineage's first temporal key and, if granted, the history links (4.6) | Readable back to what the grantor could read | Same, plus a higher quorum and a longer `notBefore` **[A]** |
| H2 → off | New lineage without the agent | The agent keeps what it held; the org's own policy should require it to delete keys, which only an audit can show | The steward |
| Sealed → H4 | As H2, with the host agent | As H2 | As H2 |
| H4 → sealed | New lineage without the host agent; the server deletes its key material | The server knew every CEK it could unwrap, so **re-wrapping does not remove its access to old objects**. Only *deep re-encrypt* (fresh CEK, re-seal, upload, shred the old object) does; it is a background client job, offered per folder and per date range | Member clients |
| Custody `member` → `org` | The member's device adds the org steward as a reader with steward rights | From now on, unless the member grants history | The member: consent by construction |
| Custody `org` → `member` | New lineage without the org steward ("private member", as in Proton for Business, 2.1) | The steward keeps what it held | The org steward or the member's device |
| Agent key rotation | The agent rotates its device in its KEL; the next epoch of each ring is sealed to the new xkey | Unchanged | The steward |

### 8.6 The metadata audit stream and client event hooks

The audit stream (H0) exists in every mode and is the answer to the owner's "compliance logging" for most
buyers, because it needs no decryption.

| Event class | Fields | Source |
|---|---|---|
| Authentication | DID, device id, `amr`, AAL, IP, user agent, result | Kith hub and Kin |
| Devices and keys | Device enrolled or revoked (from the KEL); epoch record committed (ring, lineage, epoch, reader list digest); key share issued (ring, recipient, role) | KEL, `EpochRecord/set`, `KeyShare/set` |
| Sharing | Share granted or revoked (object, grantee, rights); public link created, used, expired | Kith policy, link records |
| Objects | Created, fetched, modified, destroyed, shredded (account, object id, type, size, time) | JMAP and blob layer |
| Mail transport | Envelope sender and recipients, size, time, TLS, authentication results of external mail; submission identity | MTA (6.10) |
| Administration | Settings changes with the policy-root signers, holds placed and released, exports | Admin API |

Delivery: append-only, hash-chained JSON lines, exportable to the org's SIEM by webhook or object store, with a
retention the org sets inside the deployment's bounds.

Client event hooks (H5) cover what only a client knows: "message decrypted and opened", "attachment saved
outside Kin", "exported", "printed", "forwarded". Each record is signed by the device and carries ids, never
content. Two honest limits: a modified client can omit them, so they are evidence and not enforcement; and
"opened" events record reading behaviour, which is personal data in its own right. Default off; every event
class the org enables is listed in the member's indicator.

### 8.7 How the compliance features use the hooks

| Feature | Sealed (H0 only) | With H1 | With H2 or H3a | With H4 |
|---|---|---|---|---|
| **Journaling** | No content | Complete for external mail: ingest and egress seal a copy to the journal key and deliver it to the org's archive or journaling address | Internal mail too: either the agent reads it as a reader, or the org requires a `journal` envelope on every internal submission (7.5) and the server refuses submissions without one. The server cannot check that the envelope opens; the agent verifies asynchronously and reports failures, and the sender's signature makes a cheating client attributable | Server-side, all mail |
| **Legal hold** | Works: the server preserves ciphertext, key envelopes and metadata for the held scope (accounts, mailboxes, date ranges) and blocks deletion and shredding, including retention deletes | Same | Same, and the held content is readable | Same |
| **Retention** | Works: rules on age, mailbox, keywords, size delete or shred | Same | Same | Same |
| **eDiscovery search and export** | Ciphertext plus metadata only, or custodian-assisted collection: the custodian's client produces a signed export | Journal archive is searchable by the org | The agent builds its own index in the org's environment and exports EML, mbox or the portability-archive format | In the server |
| **DLP** | None | Synchronous on external mail: block, quarantine, require encryption | Asynchronous on everything (detect, not prevent); optional pre-send rules in the member's client (a modified client can skip them) | Synchronous on everything |
| **Leaver hand-over** | Only if the leaver's own device re-shares | — | The agent or org recovery (4.7) re-seals rings to a successor | Server-side |

Microsoft states the same trade from the other side: with Double Key Encryption, mail-flow rules including
anti-malware and spam, eDiscovery, content search and indexing, co-authoring, Copilot and DLP stop working on the
protected content (2.4). Kin's H2 brings eDiscovery and journaling back without giving the operator a key.

### 8.8 The settings matrix

Precedence: the deployment sets bounds, the organisation chooses inside them, a user chooses inside the org's
choice, a collection may only tighten (fewer readers, fewer readable fields, shorter limits). Two marked
exceptions loosen for one object at its owner's request. Defaults are this report's recommendation **[A]**.

| Setting | Values | Deployment | Organisation | User (account) | Collection | Default |
|---|---|---|---|---|---|---|
| Modes allowed | sealed, H2, H3, H4 | Sets the allowed set; a "sealed-only" deployment refuses host-agent readers outright | Picks per scope (principals, apps) | Personal accounts pick within deployment bounds; org members none | — | All allowed; none active |
| Default for new accounts | sealed, hosted | Sets | May set `hosted` for its members | — | — | **sealed** (owner decision) |
| Custody | member, org | Allowed set | Default for its accounts; may allow private members | Personal accounts: `member`, fixed | — | `org` for org-managed, `member` for personal |
| Recovery | kit, org, none | Allowed set | May require kit or use org | Chooses within the org's bounds | — | `kit`; `org` for org-managed |
| Readable headers | subset of {from, to, cc, subject, date} | Maximum set | Chooses | May tighten | — | none |
| History for new readers | from-now-on, with-history | Allowed | Per reader rule, higher quorum for history | — | **Exception**: per share, the owner may grant history to a person | from-now-on |
| H1 journal and DLP | off, recipient key and rules | Allowed | Sets | — | — | off |
| H5 client events | off, list of classes | Allowed | Sets | Sees the list | — | off |
| Audit retention, IP logging | days | Maximum | Sets within | — | — | 90 days audit; 14 days transit logs (6.10) |
| Public links | allowed, max days, password required, view-once | Bounds | Bounds | May tighten | May tighten per folder | allowed, 30 days |
| Automatic OpenPGP to outside recipients | on, off | Default | May force | May set | — | on |
| Synced search segments (6.6) | on, off | Default | May disable | May disable | — | on |
| Spam fingerprints kept 30 days (6.7) | on, off | Default | May enable | — | — | off |
| Contacts used for spam allowlisting (9.3) | on, off | Allowed | May disable | Opt-in | — | off |
| Calendar time fields readable (9.2) | sealed, readable | Allowed | May require readable for resource calendars | Chooses | **Exception**: per calendar | sealed |
| Lineage rotation period | days | Maximum | Sets | — | May shorten | 90 |
| Deep re-encrypt when leaving hosted mode | off, on | — | Chooses | — | Per folder | off (re-wrap only), with a warning |
| Keyed-deterministic file CEKs (D16) | off, on | Default off until reviewed | May enable | — | Per ring | off |

The matrix is stored as the settings block of 5.10 (org level), a deployment configuration file, and per-account
and per-collection rows. The client evaluates the effective value from the signed org block and the deployment's
published bounds, which are signed by the deployment's own Kith identity (an org `did:kith` whose KEL the client
pins at first sign-in) **[A]**, so the server cannot quietly loosen a setting. Settings that only the server
enforces (retention, transit-log lifetime, IP logging) remain promises; the audit stream (8.6) is how an org
checks them.

---

## 9. The other apps under end-to-end encryption

The same parts serve every app: rings (section 4), small and stream objects (5.3), part keys (5.4), wraps and
sealed keys (5.5, 5.6), signed records (5.7). What differs is which server features each app loses and how
the client or a narrow piece of readable metadata replaces them.

### 9.1 Files and folders

| Element | Design **[A]** | Readable to the server |
|---|---|---|
| Tree | JMAP FileNode (`draft-ietf-jmap-filenode-22`): `parentId`, `shareWith`, `myRights` readable; `name` sealed (`sealedName` plus a `nameTag` as for mailboxes, 7.3); media type sealed; client-set `created`/`modified` sealed | Tree shape, sharing, server receive times |
| Keys | The account ring by default; a **ring per shared subtree** (as `collab.md` §8.2). Sharing a folder that has no ring of its own splits one off: a new ring, its root wrapped under the parent ring (cryptree), and the subtree's CEKs re-wrapped under it (107 bytes per file, no content re-encryption) | Ring ids per node |
| Content | Stream objects with 1 MiB chunks (5.3); any byte range is fetched with HTTP `Range` and decrypted chunk by chunk. Resumable upload: each S3 part carries whole chunks; five chunks are 5 × 1,048,592 = 5,242,960 bytes, just over S3's 5 MiB part minimum **[E]** | Padded size (Padmé, at most about 12% overhead, `pvlt:docs/FORMAT.md:136`) |
| Versions (R17) | Each version is a new object with its own CEK; the FileNode keeps a version DAG of records `{version id, parents, blob id, size, author device, time, signature}`, labels sealed. Restore points the node at an old blob (the re-wrap sweep of 4.5 keeps old CEKs openable after a lineage change) | DAG shape, sizes, times, authors |
| Deduplication | Only inside one ring and epoch, and only with keyed-deterministic CEKs (5.4, D16, off until reviewed). Never across rings, accounts or tenants. The owner's `drive-mind` uses the same idea per collection, `CEK = HKDF-SHA256(K, "dm/cek/v1" ‖ plaintext_root_cid)` (`drive-mind:docs/addendum-c-delegated-access.md`, C.0 item 1, read today), and `storage.md`'s draft takes the same line (deduplication per account for end-to-end encrypted accounts, `scratch-storage/part1.md` row 7) | Equality of two objects in one ring |
| Blob ids | Derived from the **ciphertext** (or random), never from the plaintext: a plaintext CID in a blob id or header tells the bucket owner which known files a tenant holds (`conventions.md` §4.2, the `drive-mind` rule, `drive-mind:docs/design.md:188`). This constrains the CIDv1 blob identifier proposed in `storage.md`'s draft for sealed accounts | — |
| Previews, thumbnails | Made by the uploading client: images decoded and scaled in WASM or with `createImageBitmap` in a worker; PDF first pages in the sandboxed PDF.js island (`collab.md` D10); video poster frames from a `<video>` element. Stored as part `thumb`, padded to a 16 KiB class. Uploads from clients that cannot render (WebDAV through the bridge: the bridge renders; anonymous file drops: the owner's client back-fills on first open) | Thumbnail size class |
| Virus scanning | **Impossible on sealed files, and Kin says so.** Scanning still happens where plaintext exists: inbound mail attachments at ingest (6.1); asynchronously by an H2 or H4 reader; the uploading client can check a published hash block-list (a malicious uploader will not); the downloading client warns on executable types and opens documents only in sandboxed islands | — |
| Search | Names and extracted text in the client index (6.6), segments synced as sealed objects | Index segment sizes |

**Public links (supersedes the symmetric sketch of 5.9).** `cryptpad.md` §10.4 shows why a link should be a
*reader*, not a bare wrap: a reader survives lineage changes (any steward can seal the new lineage to it) and
can be revoked alone. Design **[A]**:

```
URL         = https://<host>/s/<b64url(link_id, 16 B)>#<b64url(secret, 32 B)>
pwk         = "" | Argon2id(password, salt16, params from the link record)
link_seed   = HKDF-SHA-256(IKM = secret ‖ pwk, salt = "", info = PREFIX ‖ "link-kem"  ‖ 0x00 ‖ link_id)   → X25519 sk
link_sign   = HKDF-SHA-256(IKM = secret ‖ pwk, salt = "", info = PREFIX ‖ "link-sign" ‖ 0x00 ‖ link_id)   → Ed25519 seed (edit links only)
auth_token  = HKDF-SHA-256(IKM = secret ‖ pwk, salt = "", info = PREFIX ‖ "link-auth" ‖ 0x00 ‖ link_id)
```

The server stores `link_pk`, `SHA-256(auth_token)`, the right (`view`, `edit`, `upload`), expiry, a use counter,
view-once and the Argon2id parameters, and serves nothing without `auth_token`. A folder link is a reader of the
folder's ring with role `link`; a file link is an extra envelope on one version (or on each new version, sealed
by the writer's client, when the link "follows updates"). An edit link registers `link_sign`'s public key as a
link device, so edits made through it are signed and attributed to the link. After opening, the client replaces
the address with a keyless form and keeps the secret in origin storage (`cryptpad.md` §10.2, row 4). Revocation
deletes the record and, for folder links, starts a new lineage without the link. A password is a second factor
against someone who has the URL; whoever also holds `link_pk` (the operator, or a database leak) can test
guesses offline at Argon2id's cost, so the interface asks for a long one. The key commitment of 5.2 keeps the
sealed objects themselves from opening under more than one key. An abuse report about a link includes the
fragment, so the operator can open that one item (6.7).

**File drop (upload-only link).** The uploader's browser HPKE-seals each file's CEK to the folder ring's epoch
inbound key and can neither list nor read. The server enforces size and count limits. The owner's client turns
the HPKE envelopes into ordinary wraps and makes thumbnails on first open. Dropped files are unscanned, and the
owner is told.

### 9.2 Calendars

Proton keeps start, end, time zone, recurrence rule, exclusions, uid and alarm times readable so the server
can answer range queries and send reminders; Tuta encrypts whole calendars and schedules reminders on the device
(2.1). JMAP Calendars -34 needs the server for three things: `CalendarEvent/query` by time, `Principal/getAvailability`
(the server expands recurrences and builds `BusyPeriod` objects from events it can read, **[V]**
`draft-ietf-jmap-calendars-34.txt:435-578`), and alerts ("display" alerts may be computed locally by "clients
with a full offline cache of events", or pushed by the server as `CalendarAlert`; "email" alerts MUST be sent by
the server, **[V]** same file, lines 2475-2492 and 3382-3400).

| Need | Sealed calendar design **[A]** | Leak |
|---|---|---|
| Storage | A ring per shared calendar; events as JSCalendar 2.0 small objects (`jmap.md` D14). Readable: ids, `calendarIds`, a `uidTag` (blind index of the iCalendar UID, as for Message-IDs in 6.4) so iTIP replies can be routed | Event count, sizes, edit times |
| Range queries | Time fields sealed by default; `CalendarEvent/query` with `after`/`before` → `unsupportedFilter`. The client syncs whole calendars and expands recurrences locally (a calendar of 10,000 events is a few megabytes **[E]**) | None |
| Readable times (setting, per calendar) | `utcStart`, `utcEnd`, `recurrenceRule` readable, as Proton does. For room and resource calendars, which need server-side conflict checks, and for orgs that want server-side free/busy | The schedule |
| Free/busy | The owner's client publishes a **busy blob**: merged busy periods without titles for a rolling window (for example −7 to +120 days), sealed to a *free/busy ring* whose readers are the principals with `mayReadFreeBusy`; refreshed whenever any of the owner's devices changes or accepts an event. `Principal/getAvailability` on a sealed principal returns vendor `sealedBusy {blobId, coversFrom, coversTo, updated}`; the requester's client opens it and intersects | Blob size, update times |
| Booking pages (`product.md` M9) | The booking link is a public link (9.1) whose key opens a busy blob sealed to it; the visitor's browser computes free slots; the booking arrives as a sealed request (file-drop style, to the calendar ring's inbound key) or as iMIP mail | As above |
| Invitations, internal | The organiser's client seals the event to each attendee's account inbound key as a *pending invitation* object; no email needed. Replies travel the same way | Who invites whom, when |
| Invitations, external | The client builds iTIP (RFC 5546) inside iMIP mail (RFC 6047) and sends it through 7.5. `sendSchedulingMessages: true` is refused (`invalidArguments`) on a sealed calendar; the SDK sends. Inbound REQUEST, REPLY and CANCEL mail is recognised at ingest and sealed as pending objects routed by `uidTag` (6.9) | What any external mail leaks |
| Alerts on native apps | Local notifications scheduled from the decrypted cache | None |
| Alerts on the web and for push | **Alarm tokens**: the client registers `{fireAt, sealedPayload}` with `fireAt` jittered by up to ±2 minutes and the payload (title, time, place) sealed under the account ring; at `fireAt` the server sends a Web Push (RFC 8291) carrying the sealed payload; the service worker opens it if it holds keys, else shows "Reminder". Firing early rather than late follows the draft's load advice (§9.3.3) | Alarm times (roughly event start minus offset), alarm count |
| "Email" alerts | The client pre-seals the reminder as an internal message and registers it with the alarm token; the server releases it at `fireAt` | As above |
| CalDAV | Through the bridge only (EteSync DAV precedent, 7.8). Apple left Calendars out of Advanced Data Protection because CalDAV has no end-to-end support (2.1) | — |

Default: sealed times; alarm tokens on (a setting can turn them off, and then the web client reminds only while
open); busy blobs on for org members.

### 9.3 Contacts

| Need | Design **[A]** |
|---|---|
| Storage | A ring per shared address book; JSContact cards as small objects; ids and sizes readable |
| Autocomplete | Entirely in the client: the decrypted cards (cached in full, `client.md` §3.5) plus recent recipients from the sealed Sent summaries, in the FTS5 index |
| Spam and screening signal at ingest | (1) The blind set of addresses the account has written to, which costs nothing new because the server sees outbound envelopes (6.7). (2) Opt-in: tags `HMAC(K_blind, address)` for contacts, uploaded by the client with the account's blind key. Cost: the operator, who holds `K_blind`, can test any guessed address against the set. Off by default (8.8) |
| Per-sender remote-content trust (`jmap.md` §9.2 `SenderRule`) | Consumed at render time by the client, so sealed; the image proxy works from tickets instead (section 13, R4) |
| The org directory | Readable to members by design (address, name, DID), signed by the org. It is also the answer to key substitution for internal mail: the address → DID mapping comes from a signed directory, not from the server's word (6.2) |
| CardDAV | Through the bridge |

### 9.4 Tasks and notes

- **Tasks**: JSCalendar Task objects under the vendor capability of `jmap.md` D4, sealed like events; due-date
  reminders are alarm tokens. Records are merged on the client: when sealed, "the server cannot apply
  per-property patches, so the client reads, merges three ways per property against its cached base, and
  writes back conditionally" with `ifInState` (`collab.md` §8.6). The client must therefore keep the base
  version of every object it may edit offline (R16).
- **Notes**: documents on the relay, stored as FileNodes (`collab.md` §8.1, `jmap.md` D3), sealed as in 9.5.
- **Order in shared lists**: a fractional index per item, last writer wins (`collab.md` §8.6), sealed with the
  item.

### 9.5 Realtime collaborative documents

`collab.md` §4.3 designs the sealed relay (roles, record format, what the relay checks without reading, chain
hash, compaction, presence, comments, modes, transport), and this report adopts it. Its current revision already
builds on this report's drafts: a joining collaborator's key is sealed once to the person's account epoch key
(D5; `collab.md` §4.3.6), snapshots are stream objects in the format of 5.3, and record keys are derived per
device and session from `K(l, e)` (`K_rec = HKDF-SHA-256(K(l, e), salt = session, info = PREFIX ‖ "doc-log" ‖ …)`,
`collab.md` §4.3.2), so `K(l, e)` is never an AEAD key itself, as 5.5 requires. What this report settles:

1. **Rights in the reader list.** `collab.md` §4.3.4 asks for a `rights` field (`read`, `comment`, `write`,
   `share`) so clients can reject records from a reader without `write` without trusting the relay. Adopted as
   field 8 of `reader` in 5.7, with `steward` as a fifth right, and as rule 6 there.
2. **Late updates**: an update sealed under an older epoch and signed by a device that is still authorised is
   accepted and folded into the next snapshot; one signed by a removed device is refused (`cryptpad.md` §10.3).
3. **Attacks to test against**: the Data-strophy paper reports three integrity attacks on Proton Docs and
   Sheets, two of them with an honest server (Li et al., CCS 2026, ePrint 2026/1994; abstract read by the
   CryptPad study, `cryptpad.md` App. B). Per-update device signatures, the chain hash and verified snapshots
   (`collab.md` D5, §4.3.4) are the defences; the Knabenhans–Maradni–Troncoso requirement list (USENIX
   Security 2026) is the acceptance checklist `collab.md` §4.2 already uses.

The org reader agent and the host agent are ordinary relay clients that link `yrs` (`collab.md` §4.3.9): sealed
documents need no special compliance hook.

---

## 10. The browser problem

### 10.1 The limit, stated plainly

In a web app the server ships the code that handles the keys. A malicious or compelled operator can serve a
modified bundle to one chosen user, once, and collect that user's keys and plaintext; nothing an ordinary origin
can do in November 2026 prevents it, and the user cannot tell. Everyone who ships browser end-to-end encryption
faces this and the honest ones say so: Apple's page says turning on web access gives the browser and Apple
temporary access to the data keys (2.1); CryptPad assumes an "honest-but-curious" server and calls a modified
client "an active attack" (`cryptpad.md` §6.2); Nextcloud's manual says browser E2EE requires you "to fully trust
the administrator" (`collab.md` §4.4). Kin's documentation, sign-up and settings must say the same in one
sentence.

What the web client still protects against: a stolen database, bucket or backup; a curious operator who does not
modify code; script injected through content (hostile mail HTML, documents, plugins); a compromised CDN or
third-party host. What it does not protect against: an operator who changes the code it serves.

### 10.2 Mitigations, what each stops, and their status

Browser support from MDN browser-compat-data (`mdn/browser-compat-data`, main branch, fetched today) **[V]**.

| Mechanism | Stops | Does not stop | Status, 2026-11-22 | Kin action |
|---|---|---|---|---|
| Reproducible builds and published hashes | Undetected divergence between the published source and the release | A server serving something else to one user | Achievable now: pinned toolchain, `--remap-path-prefix`, `SOURCE_DATE_EPOCH`, deterministic `wasm-bindgen` and `wasm-opt` versions (locked by `Cargo.lock` in `client.md` D3's xtask) **[A]** | Build twice in CI on different runners and compare; publish `asset-manifest.json` with SHA-256 of every file, signed by a release key whose public half sits in a Kith KEL |
| Subresource Integrity, and the `Integrity-Policy` header | A tampered file on a CDN or a second host; `Integrity-Policy: blocked-destinations=(script)` refuses any script without an `integrity` value | The origin itself, which serves the HTML that carries the hashes | `Integrity-Policy` with `blocked-destinations=(script)`: Chrome 138, Firefox 145, Safari 26 (Firefox's header and Safari's `blocked-destinations` are marked partial) **[V]** | SRI on every script and stylesheet; WASM fetched with `fetch(url, {integrity})` before `WebAssembly.instantiateStreaming`; send `Integrity-Policy` |
| **WAICT** (Web Application Integrity, Consistency and Transparency) | A server serving unlogged code: sites opt in, the browser checks every resource against a manifest of hashes that must appear in a public transparency log, so a targeted bundle becomes visible and attributable | Code that is logged but malicious (it is then public, which is the point) | Draft specifications at github.com/waict-wg: integrity spec (updated 2026-09-29) and transparency spec (2026-05-27), CC0. Opt-in header `Integrity-Policy-WAICT-v1` with `max-age`, a `manifest` URL and per-category `mode-*` keys (`enforce`, `warn`, `report`); the manifest has `url_hashes` (documents, scripts, workers including service workers, styles, images, fonts, media) and `wasm_hashes`; a failed WebAssembly check throws `CompileError` **[V]** waict-integrity.md via the repository page. Mozilla, Cloudflare, Meta and the Freedom of the Press Foundation are involved; "an early prototype is available behind a pref in Firefox Nightly"; "a work in progress, not a finished solution" (hacks.mozilla.org, 2026-05-05) **[V]**. No stable browser ships it **[V, secondary: search found none]** | Emit a WAICT manifest from the build now (it is a by-product of the asset manifest); send the header in `report` mode; switch to `enforce` when a stable browser ships it; publish manifests to a public log |
| Strict CSP and Trusted Types | Injected script in the shell; `eval`; inline handlers; DOM sinks fed with strings | A malicious origin | `script-src 'self' 'wasm-unsafe-eval'` (the keyword WebAssembly compilation needs: Chrome 97, Firefox 102, Safari 16) **[V]**. `require-trusted-types-for 'script'` and `trusted-types`: Chrome 83, **Firefox 148, Safari 26**, so all three engines in 2026 **[V]** | No `unsafe-inline`, no `unsafe-eval`; Trusted Types enforced in the shell (`client.md` §2.5 notes Leptos needs work here); `connect-src` own origin only; `frame-src` the sandbox origin |
| Two-origin sandbox | Hostile mail HTML, documents, previews and plugins reaching keys or calling out | A malicious origin | In production at CryptPad, where it contained two reported bugs (`cryptpad.md` §6.1) | Already chosen: `client.md` D8 (mail in an opaque-origin frame with its own CSP), D11 (plugins in sandboxed frames). Keys never enter a frame |
| Installed PWA with a pinning service worker | Silent replacement of the app shell between explicit updates | The browser's own service-worker update check, which goes to the origin regardless of the worker's wishes **[R]**, so a determined server still wins | Works everywhere | Use it for speed and offline (R16), show "update available, signed by <release key>" before activating a new version, and do not sell it as a security boundary |
| Signed web bundles (Chrome's Isolated Web Apps) | Per-load code delivery: the app is a signed bundle installed under its own `isolated-app://` origin and updated only with the developer's key | Nothing for users of other browsers | Chrome only, aimed at managed and enterprise installs **[R]**; not a consumer path in 2026 | Watch; revisit if it reaches unmanaged desktops |
| Verifying extension | A server serving code whose hashes are not in the signed release manifest, for users who install it | Users who do not install it | Meta's Code Verify for WhatsApp Web is the precedent **[R]** | Optional "Kin Verify" extension, distributed through browser stores (a channel the operator does not control), checking every script and WASM hash against signed manifests; retire it when WAICT ships |
| Desktop and mobile apps | Per-load code delivery: code comes through a signed updater or an app store | A compromised release key or store | Tauri 2.12.7 (3.2); Proton's launcher verifies app files "using a hardcoded public key" **[V]** (7.8) | The high-assurance client: device keys in the OS keystore (Secure Enclave, TPM, StrongBox), signed updates |
| Non-extractable WebCrypto keys | Copying a device key out of the browser for later use | A script running in the origin *using* the key while it runs | X25519 `deriveBits`: Chrome 133, Firefox 130, Safari 17; Ed25519 `sign`: Chrome 137, Firefox 129, Safari 17 **[V]** | All browser device keys are non-extractable `CryptoKey` objects stored in IndexedDB (10.4) |

### 10.3 Where keys live in the web client

| Place | Holds | Never holds |
|---|---|---|
| IndexedDB (engine worker's origin) | Non-extractable device `CryptoKey`s (Ed25519, X25519); the local wrapping key of `client.md` §3.8 (non-extractable AES-GCM); ring temporal keys only *wrapped* under it | Any raw key |
| Engine worker (the leader tab's dedicated worker, `client.md` D5) | Unwrapped ring keys and CEKs in WASM memory, zeroised on lock; the HPKE decapsulation (X25519 through WebCrypto `deriveBits`, HKDF and the AEAD in WASM) | DOM access |
| Shell (main thread, Leptos) | Decrypted *views* of what is on screen, received from the worker | Ring keys, CEKs, device keys |
| Mail frame and document islands (other origins) | The sanitised content of the one item shown (CryptPad's inner frame receives "only the decrypted content of the current document", `cryptpad.md` §6.1) | Everything else |
| Plugins (sandboxed frames, `client.md` D11) | Decrypted data only for the scopes the user granted, listed per plugin | Keys |
| Service worker | Push display (6.8): with no tab open it unwraps the account ring key from IndexedDB to open the new summaries and show sender and subject; it is the same origin and the same trust as the engine worker, and drops the key after use | Anything persisted unwrapped |

The engine worker's message API is the security boundary inside the origin: it offers "open item X for display"
and "seal and send this", never "export key". An XSS in the shell could still ask it to open items, which is
why the shell's CSP and Trusted Types matter and why untrusted content renders elsewhere.

### 10.4 Kith device keys in a browser

The gap: browser passkey devices are created with `xkey: None` (4.1), and a passkey signs but cannot decrypt.

| Option | How | Pros | Cons | Verdict |
|---|---|---|---|---|
| **Software device per browser profile** | At first sign-in the worker generates non-extractable Ed25519 and X25519 `CryptoKey`s; the passkey signs a Kith `add_device` (kind `software`) for them with one gesture; an existing reader seals the account ring to the new xkey (one seal, D5) | Works in all three engines (10.2); signs without prompting, which grants and CRDT update batches need (5.8; `collab.md` §4.3.2 flushes up to four times a second) | One more device per browser; lost when the origin's storage is evicted, which is all-or-nothing, and Safari deletes script-written storage after seven days without interaction (`client.md` §3.9) | **Use** for every browser; call `navigator.storage.persist()` |
| **PRF-derived xkey on the passkey device** | Evaluate the WebAuthn `prf` extension with a fixed salt (`SHA-256("kin xkey v1")`) at registration and sign-in; HKDF the 32-byte output to an X25519 key; its public half is the passkey device's xkey in the KEL (a Kith change) | A synced passkey (iCloud Keychain, Google Password Manager) gives the same xkey in every browser it reaches, so a fresh browser opens the account ring with one gesture and enrols its own software device without another device | Availability: `prf` at `create` in Chrome 116, Firefox 139 (135 to 138 partial, not on macOS), Safari 18; at `get` Chrome 116 and Firefox 139, while MDN lists Safari as unsupported with WebKit bug 259934, whose scope is security keys over CTAP; platform reports say iCloud Keychain passkeys do return PRF on macOS 15 and iOS 18, but not in Safari's cross-device QR flow **[V]** browser-compat-data; **[V, secondary]** WebKit bug page and Apple developer forum via search. The output is handed to page script, so it is as exposed as a software key while the page runs; it only adds a gesture at cold start. The ceremony must run on an origin inside the passkey's RP ID, which conflicts with a hub-hosted login (`client.md` §3.8, `kith.md` §6.2) unless Kin registers its own "vault passkey" or uses WebAuthn related origins | **Use as the re-entry path** where available |
| Password-derived key | Argon2id over a password | Familiar | An offline guessing oracle (`cryptpad.md` §3.1-3.2); Kith has no passwords | Reject |
| Hub-held key, released after login | The hub stores the key | Easy | The hub becomes a reader of every account | Reject: that is H4 without the label |

Re-entry when neither a synced PRF passkey nor another device is at hand: the recovery kit (4.7). The client says
which of the three a user has before they need it.

`client.md` §8.8 (revised today) proposes attaching a browser-made X25519 key to the browser's device as its
xkey, with an unlock policy per device: "stay unlocked" (a non-extractable wrapping key) or "unlock with passkey"
(a PRF-derived wrapping key, one gesture per session). The unlock policy fits this design unchanged. The one
difference: this report makes the browser a separate `software` device with its own Ed25519 signing key as well,
because a passkey needs a gesture for every signature and grants and document records must be signed without
one; with a signing key needed anyway, one KEL entry per key holder is the cleaner Kith model.

### 10.5 Assurance tiers shown to users

| Tier | Client | Code trust | Label |
|---|---|---|---|
| Web | Browser at the deployment's origin | The deployment, on every load | "Web: protected against data leaks; trusts this server's code" |
| Verified web | Web plus the verifying extension, or WAICT `enforce` once a stable browser ships it | A release key and a public log | "Verified" |
| App | Desktop or mobile app with signed updates | The release key and the OS | "App" |

An org can require the App or Verified tier for the groups that handle its most sensitive material, the way
Microsoft positions Double Key Encryption for a small share of data (2.4). The tier is recorded per device (the Kith
device kind plus the build id the client reports), so Cedar policies can test it; a reported build id is a hint,
not proof, except where a platform attests it (app stores' device attestation) **[A]**.

---

## 11. The threat model

### 11.1 Assets and settings

Assets: message, file, event, card, task, note and document *content*; the *metadata* of section 12; *keys*
(device keys, ring keys, CEKs, the recovery kit, host and agent keys). Settings compared: **S** sealed (no org
hooks; H0 and H1 may be on), **O** an org reader agent or key service run by the org (H2, H3), **H** hosted (H4,
the host agent is a reader). Web-tier caveats from section 10 apply to S and O.

### 11.2 Adversaries

| Adversary | S: sealed | O: org reader or key service | H: hosted |
|---|---|---|---|
| **Network attacker** between client and server | Endpoints, sizes, timing (TLS) | Same | Same |
| Network attacker between Kin and other mail servers | External mail in clear when the peer refuses TLS (`mail.md` D10 allows a cleartext retry unless `required`), unless OpenPGP-encrypted (6.2) | Same | Same |
| **Outbound relay provider** (`cloud.md` §2.5 makes `outbound_mode = "relay"` the default, because the three clouds block port 25) | Every outbound external message, envelope and content, at relay time. Not stored mail, not internal mail | Same | Same |
| **Leaked database, bucket or backup** | Section 12 metadata, ciphertext, blind-index equalities. No content: content keys are not in the database | Same; the agent's key is not in Kin's storage | Same **only if** the host agent's key lives in a KMS or HSM outside the backup; a backup that includes the host key file is a plaintext backup. Rule: never back up host keys with data |
| **Curious operator** (reads what is stored and logged, changes nothing) | Section 12 metadata; transit logs; nothing else | Same | Everything |
| **Malicious or compromised operator** (changes code or configuration) | All future *external* mail, at ingest and egress, where plaintext exists in RAM (6.1, 6.2). Web-tier users: everything, by serving a modified bundle (10.1). App-tier users: nothing of the past; can withhold, delay, drop, replay; cannot plant a reader, roll back an epoch or forge a share without the clients noticing (5.7 rules 1-5), unless it also controls their code. Address → DID substitution for people outside a signed org directory (6.2) | Same, and it cannot obtain an org-run agent's key | Everything |
| **Malicious org admin** | Custody `member`: cannot read; can suspend accounts; can turn H2 on for the future, which members see after the policy's notice. Custody `org`: can add the org reader from now on and, with the higher quorum, with history, and can recover an account to a new device (an `org` recovery event in the membership log). The manage policy's quorum stops one rogue admin; signed policy roots make every change attributable | The org can read what the agent reads, by design | Through the operator's admin tools, if offered |
| **Malicious co-member** (holds a key to a shared ring) | Everything the grant covers, and can copy it out. Cannot forge another member's writes (per-device signatures), cannot exploit multi-key ciphertexts (key commitment, 5.2), cannot read anything written after removal (new lineage). Keeps what was read | Same | Same |
| **Stolen device, unlocked** | Everything its rings cover until the device is revoked | Same | Same |
| **Stolen device, locked** | App tier: protected by the OS keystore (Secure Enclave, TPM, StrongBox) and the device lock. Web tier: non-extractable keys are usable by anyone who can run that browser profile; whether a copied profile keeps them usable depends on the browser and OS **[R]**; the PRF variant needs the passkey gesture. Response: Kith `revoke_device`, then lineage rotation of every ring the person reads (4.5, lazy cascade) | Same | Same |
| **Legal demand to the operator, retrospective** | Ciphertext, section 12 metadata, transit logs for their retention (6.10) | Same; the demand must go to the org for content | Everything |
| **Legal demand to the operator, prospective** | Copies of future external mail at ingest and egress; for web-tier targets, a modified client. Kin cannot prevent either; WAICT logging (10.2) would make the second visible | Same | Everything |
| **Legal demand to the org** | Nothing beyond its H0/H1 data | Whatever its agent can read | Through the operator |
| **Malicious external sender** | Ingest sees plaintext, so spam, phishing and malware scanning keep full strength (6.1, 6.7). HTML exploits and trackers are contained by the sandboxed frame and its CSP (10.2) | Same | Same |
| **Malicious dependency in the client** | Equivalent to malicious code for every user of that build. Mitigations: `cargo-vet` or `cargo-deny`, reproducible builds, JavaScript islands without keys (10.3) | Same | Same |
| **Removed member or revoked device** | Keeps what it already fetched and every CEK it unwrapped; nothing written after the new lineage | Same | Same |
| **Quantum adversary recording today** ("harvest now, decrypt later") | X25519 envelopes and shares recorded now open later, and with them every CEK. The symmetric layer (256-bit keys) holds. Mitigation: suite ids (5.6) so epoch inbound keys and shares move to X-Wing (KEM 0x647a) as soon as `draft-ietf-hpke-pq` is final; signatures stay classical, the posture Signal states for PQXDH (2.3) | Same | Same |

### 11.3 What Kin explicitly does not protect

1. **Traffic analysis**: who exchanges mail, files or edits with whom, when and how much.
2. **The metadata of section 12**, including sharing graphs and reader lists.
3. **Copies outside Kin**: what external senders and recipients keep; mail to outsiders without OpenPGP is
   plaintext on their side.
4. **Plaintext in transit before sealing**: inbound external mail at the moment of delivery, outbound external
   mail at egress, mail submitted by legacy SMTP clients, server-side imports (6.1, 6.2, 7.6, 7.9).
5. **The operator's code in the web tier** (10.1).
6. **Endpoint compromise**: malware on the user's device sees what the user sees.
7. **Availability**: the server can withhold or delete; collaborative documents detect withholding
   (`collab.md` §4.3.4), mail does not.
8. **Deniability**: internal mail is signed by the sender's device on purpose (7.4).
9. **Forward secrecy for stored data**: stored data must stay readable for years; lineage rotation bounds what
   one stolen ring key exposes, it does not give forward secrecy (4.4).
10. **What users do with content**: forwarding, exporting, screenshots, a coerced user.

### 11.4 Published attacks the design must be tested against

| Attack (system) | Defence in this design | Test vector (5.13) |
|---|---|---|
| Unauthenticated key material accepted from the server (Nextcloud CVE-2023-28999; MEGA; the CCS 2024 cloud-storage study) | Signed epoch records and sign-then-encrypt grants that name the recipient (5.7 rules 1, 2, 4) | `re-targeted share`, `unauthorised reader` |
| Empty or shortened key list accepted (Nextcloud CVE-2023-28998) | Rule 5: never treat a shorter reader list as "no change" | `shortened reader list` |
| IV reuse (Nextcloud CVE-2023-28997) | Every AEAD key is used for one object; nonces derived per chunk (5.2) | `stream` vectors |
| One key for several purposes (MEGA) | HKDF labels per purpose and per part (5.2, 5.4); recovery key separate from Kith's signing recovery key (4.7) | `part`, `derive` |
| Ciphertext opening under two keys; partitioning oracles on password links | Stored key commitment checked before decryption (5.2) | `tamper` |
| Swapping parts or objects between messages, rings or generations | `ctx` = header bytes as associated data, part keys (5.3, 5.4) | `swapped part`, `swapped object id`, `wrong ring` |
| Truncating a file at a chunk boundary (CryptPad, `cryptpad.md` §6.2 item 7) | Final-chunk flag and authenticated length (5.3) | `stream` must-fail cases |
| Rolling a ring back to an epoch a removed member still holds | Rule 3: monotonic local epoch state | `stale epoch` |
| Integrity attacks on collaborative documents (Proton Docs, Data-strophy) | Per-update signatures, chain hash, verified snapshots (`collab.md` D5, §4.3.4) | collab's vectors |
| Key substitution through a directory the server controls | Org-signed directory for members; pin on first use and warn on change for others; key transparency later (2.1, 6.2) | — |

---

## 12. The readable metadata, field by field

Everything not listed here is sealed. **R** = readable because the server needs it; **O** = readable only if a
setting of 8.8 turns it on; costs are what the field tells someone who reads the database.

| Area | Field | Why the server needs it | Privacy cost | Default |
|---|---|---|---|---|
| Tenancy | Tenant, account and principal ids; the `did:kith`; devices (the public KEL); hosted addresses, aliases and domains; quotas; roles | Routing, authorisation, delivery, billing | Who has an account, with which addresses and devices | R |
| Keys | Ring id, owner, lineage, epoch; epoch records (inbound public key, wrapped inbound private key, the full reader list with DIDs, roles, purposes and authorities); key envelopes (95 or 107 bytes); key shares (recipient DID, key id, sealed grant); public link records (link id, `link_pk`, hash of `auth_token`, right, expiry, counter) | Delivering keys to offline devices; enforcing required readers (8.4) | The sharing graph: who can read which collection, and since when | R |
| Every object | Object id; kind, suite, `key_generation`, chunk size (the first 48 header bytes); ciphertext size and padded class; server receive and change times; author device and signature on client-written objects; reference counts | Storage, range reads, quota, garbage collection, write authorisation | Sizes and activity patterns; for client writes, which device wrote | R |
| Mail | `id`, `blobId`, `threadId`, `mailboxIds`, `keywords`, `size`, `receivedAt` (RFC 8621's metadata set); `origin` (7.4); verdict keywords `$junk`, `$phishing`; `$hasattachment` | JMAP sync, counts, queries by mailbox, flag and date, quota, threading | Volume per mailbox, read and flag behaviour, sizes, arrival times, which mail the server saw in clear | R |
| Mail | Blind-index entries for `Message-ID`, `In-Reply-To`, `References` (HMAC under the server-held per-account key, 6.4) | Assigning `threadId` at ingest | Equalities only; the key holder can test a guessed Message-ID | R |
| Mail | The arrival address (implied by the address folder, `jmap.md` D6) | Default folder, catch-all | The account's own address, already known | R |
| Mail | `envelopeFrom`, `Authentication-Results`, spam score, `sentAt`, `From`, `To`, `Cc`, `Bcc`, `Subject`, `List-Id`, preview, bodies, attachment names | — | — | Sealed. `From`, `To`, `Cc`, `Subject`, `Date`: **O** via `readableHeaders` |
| Mailboxes | `id`, `parentId`, `role`, `sortOrder`, `isSubscribed`, the four counts, `myRights`, `shareWith`; `nameTag`; the name of address folders | RFC 8621 semantics, delivery into roles, sharing | Folder structure and counts | R; other names sealed |
| Submission and transport | Envelope sender and recipients, size, time, TLS result, delivery status, DSNs; the transit-sealed message until delivery or bounce | Relaying (6.2) | Every external correspondent, and the content of queued external mail to anyone holding the egress key | R for the queue's life, then transit logs for 14 days (8.8) |
| Identities | Address; display name (it is in every outgoing From field) | Sending | Little | R; signatures sealed |
| Rules | Ingest rules, vacation responder | They run before sealing (6.5, 6.9) | Whatever the rule names | R by nature, labelled so |
| Calendars | Calendar and event ids, `calendarIds`, `uidTag`; busy-blob size and update time; alarm `fireAt` times when alarm tokens are on | Sync, iTIP routing, reminders | Event counts; alarm times roughly reveal event times | R; event times **O** per calendar; alarm tokens on by default (8.8) |
| Contacts | Address book and card ids; the blind set of addresses the account has written to | Sync; a spam signal the server already has (6.7) | Equalities testable by the key holder | R; contact tags **O**, off |
| Files | Node id, `parentId`, ring, padded size, server times, version DAG shape (parents, author device), `shareWith`, link records | Tree operations, range reads, quota, versions, sharing | Tree shape, file sizes, edit activity | R; names, media types, client times, content and thumbnails sealed; equality inside a ring **O** (D16) |
| Documents | Document id, sequence numbers, sender device id (16 bytes), session id, counter, lineage and revision, record sizes and times, snapshot records (`covers_seq`, parent hashes), who is connected | Ordering, authorisation by header, compaction, fan-out (`collab.md` §4.3.3) | Who edits which document, when, how much | R; content, cursors and comments sealed |
| Search | Sizes of synced index segments | Storage | Rough index size | R; queries never leave the client |
| Push | Subscription endpoints and keys | Delivering push (RFC 8030, RFC 8291) | Which push services a user uses | R; payloads sealed |
| Audit | Authentication events with IP and user agent; admin actions; the H0 stream of 8.6 | Security, compliance | Location and usage patterns | R, with retention (8.8) |
| Abuse | URL-host and attachment-hash fingerprints for 30 days (6.7) | Retroactive spam action | Link and attachment equality across users for 30 days | **O**, off |

Compared with Proton (2.1), this list seals subjects, senders and recipients of stored mail by default; it
keeps the same tree-shape and size leakage for files as Proton Drive, and seals calendar times that Proton
Calendar leaves readable.

---

## 13. What end-to-end encryption costs each requirement, and how the design limits it

| Req | Cost of sealing | How the design limits it | What remains |
|---|---|---|---|
| R1 Suite, app by app | Every app needs a sealed profile and client-side versions of features a server would do | One format (section 5), one ring model (section 4), one SDK (7.7) shared by all apps; hosted mode as a per-org escape hatch | Each app's client grows: search, rules, merging, previews |
| R2 Custom domains, DNS check, admin | Admins cannot read mailboxes for support, cannot review quarantined mail, cannot run server-side message search | Message trace, delivery logs, quotas and the DNS check are metadata and work unchanged. The setup check gains one record: the WKD name `openpgpkey.<domain>` (6.2), optionally DANE OPENPGPKEY. Admin quarantine review is an H1 variant: quarantined external mail is also sealed to an org quarantine key | Support works from metadata and from what users choose to show |
| R3 Latest standards, JMAP | Standard JMAP clients cannot use a sealed account directly; IMAP, CalDAV, CardDAV and WebDAV cannot serve sealed content | The sealed profile (7.2) keeps standard methods and types; the bridge (7.8) serves the standard protocols locally; hosted accounts keep them on the server | Third-party clients need the bridge |
| R4 No remote content without approval | The server cannot see the URLs in sealed mail, so `jmap.md` §9.1's rule that the proxy "never fetches anything not listed in `remoteContent.resources`" cannot use a readable list | **Ingest-minted proxy tickets** **[A]**: at ingest the sanitiser lists remote resources in RAM (6.1 step 7) and, for each URL `u`, puts `(u, kind, tracker verdict, ticket)` into the sealed summary, with `ticket = HMAC(K_proxy, account ‖ emailId ‖ n ‖ SHA-256(u))[0..16]`. On approval the client sends `(u, ticket)`; the proxy verifies and fetches without cookies, referrer or client address. Blocking itself stays in the client: the frame CSP `default-src 'none'` (`client.md` D9). For client-sealed internal mail there is no ingest ticket: the proxy accepts the account owner's requests with SSRF limits (public addresses only, size and rate caps). This answers the question `client.md` §5.7 leaves to this report and `tracking.md`; the client side is unchanged because the client computes the same resource list itself | The proxy learns a URL when, and only when, the user approves it; proxy caches are per account, never shared |
| R5 Documents, PDFs, folders, sharing | Sharing becomes key distribution; revocation protects only what is written after it; no server-side previews, conversion or virus scanning | Rings per shared subtree, one seal per person (D5), lazy re-key with a re-wrap sweep (4.5), client thumbnails, public links as reader principals (9.1) | Removed readers keep what they had; sealed files are unscanned |
| R6 Calendar, to-do, contacts, notes | Free/busy, range queries, reminders, scheduling and autocomplete were server features | Busy blobs, alarm tokens, client-side iTIP, client autocomplete, three-way merge (9.2 to 9.4) | Alarm times and busy-blob activity leak; free/busy is as fresh as the owner's last online device |
| R7 Rust, WASM client | WASM bundle grows by the crypto core; the Kith vault must build for `wasm32-unknown-unknown` | This is where Rust pays off: one `kin-seal` crate in server, browser, bridge and mobile, checked against one set of vectors. RustCrypto and dalek only, no `aws-lc-rs` or `ring` in the client (3.2). Align Kith's RustCrypto generation to avoid shipping two (3.2) | A few hundred KB of WASM **[E]** |
| R8 Postgres and bucket; the mail as a binary document | The owner's structured document becomes the sealed `doc` part: the server cannot index or query it; global deduplication is gone; plaintext content addresses are forbidden | `mail.md` D22 still holds (the raw bytes are the source of truth, the document is derived); Postgres holds only section 12; blob ids are ciphertext-derived (9.1); deduplication per ring (D16) | Server-side analytics over content are impossible |
| R9 Kith for permissions and sharing | Kith v0.3.0's vault is primitives only; the hub cannot be a steward of a sealed ring | Section 16's Kith changes; Cedar still decides who may fetch what, and the ring decides who can read | Dynamic groups need an online steward (4.8) |
| R10 Fast, modern, good API | Parsing, indexing, search and rules move to the client; server APIs (JMAP, GraphQL, REST, MCP) return only metadata and sealed bytes for sealed accounts | Inline sealed summaries make a list page one round trip (7.4); local FTS5 queries are fast (`client.md` §1.6 measured 0.1 ms per list page and 25 ms per ranked query at 100,000 rows); the SDK and bridge are the content API (7.7, 7.8) | Cold start on a new device (6.6 estimates); third parties build on the SDK, not on a server endpoint |
| R11 Docker image to play with | A server cannot seed sealed sample data before an account ring exists | The demo creates the account at first sign-in in the browser, then delivers sample mail through the ingest path (sealed to the new inbound key). No content key sits beside the data, so the demo does not "pretend to protect data with a key lying beside it" (`storage.md` draft, Keys row). A hosted-mode demo is labelled as such | First run needs a browser sign-in before data appears |
| R12 Cheap, easy, secure cloud with Terraform | Hosted mode (H4) needs a KMS or HSM for the host agent; every mode needs a few server secrets (blind-index keys, egress keys, DKIM keys) | Sealed mode needs **no** server-side content key at all, which makes the default the cheapest secure deployment. AWS KMS and Azure Key Vault for the remaining secrets; on DigitalOcean, whose Secrets Manager is in public preview since 2026-11-02 and which a Droplet has no identity to read (`cloud.md` §3.1), a key file kept out of backups (`cloud.md` §5.5). The default outbound relay (`cloud.md` §2.5) reads outbound external mail; an egress node on a provider that allows port 25 avoids that third party | Secret handling for the few server keys; the relay as a reader of outbound external mail unless an egress node is used |
| R13 Realtime collaboration | No server-side merge, OT, export, conversion or search | `collab.md`'s sealed relay: clients merge with `yrs`, the relay orders, authenticates and fans out opaque records (9.5) | Server-side agents must be visible readers |
| R14 | — | — | — |
| R15 App manifests | Web app manifests: none. Plugin manifests: a server-side plugin (webhook, WASM filter, `client.md` D11) sees only metadata of sealed accounts | Manifests declare scopes in terms of decrypted access ("reads summaries of granted mailboxes"); client-side plugins get data through the sandboxed capability API; a server-side plugin that needs content declares `needsReader` and is installed as a listed agent reader | Server-side plugins are metadata-only unless made readers |
| R16 Offline with merge on reconnect | The server cannot merge or validate content | Merging is on the client: three-way per property for records, CRDT for documents, conflict copies for files (9.4, `collab.md` §8.3). Ring keys are cached wrapped (10.3) so offline work needs no server. A write under an epoch that advanced while offline is refused; re-sealing is a **re-wrap of the CEK only** (107 bytes), not a re-encryption. A write from a device revoked while offline is refused and kept as a local copy | The client must keep base versions of everything it may edit offline |
| R17 Version history, "like git" | The server cannot diff, compact by content or deduplicate across versions | Versions as a signed DAG of records over ciphertext hashes (9.1, `collab.md` §8.4); restore without re-encryption; retention and pruning by metadata on the server; diffs in the client. Later, keyed-deterministic *chunk* keys inside a ring would deduplicate unchanged chunks between versions, at the cost of chunk-equality leakage (needs review) | Every version of a large file costs its full size until chunk deduplication exists |
| R18 Fan-out through a message bus | A bus adapter (SNS/SQS, AMQP, NATS) is a third party that could carry content | Rule for every mode, hosted included: the bus carries ids and state strings only (`(doc_id, seq)`, JMAP state), never content or keys; presence records are sealed (`collab.md` §4.3.7) | The bus provider sees ids and timing |
| R19 GraphQL | Resolvers over sealed accounts can return only metadata and sealed bytes; server-side filters on sealed fields are impossible | The schema exposes `sealed` fields as bytes and the metadata of section 12; the SDK can serve the same schema locally over the decrypted replica, and the bridge on loopback (7.10) | "API for free" holds for metadata; content queries are local |
| R20 Server-sent events, serverless | SSE: none (StateChange is content-free). Serverless mail ingest through Amazon SES: SES writes "the raw, unmodified email" to S3 before any Kin code runs; it encrypts only if a KMS key is set, with the S3 encryption client, and "if you do not specify a KMS key ... SES will not encrypt your emails"; default maximum 40 MB **[V]** docs.aws.amazon.com/ses/latest/dg/receiving-email-action-s3.html. That breaks "nothing readable written before sealing" | Two paths, chosen per tenant: (a) SES with a customer-managed KMS key whose policy lets only the ingest function decrypt, an S3 event that triggers sealing within seconds, deletion of the object, no bucket versioning, a one-day lifecycle expiry as a backstop, and the window disclosed as "transit storage"; (b) an always-on MX for tenants that need strict sealing: `cloud.md` §2.2 and §4.5 find that inbound SMTP works on a plain VM on all three clouds and on almost no container platform (Azure Container Apps with TCP ingress is the exception), and recommend no serverless layout for the first release; `hosting.md` decides the modes. Lambda's 1,800-second timeout (`cloud.md` §4.5) makes SSE possible but changes nothing for sealing | Path (a) leaves raw mail in S3 under an operator-controlled KMS key for seconds |
| R21 Hosting modes | Only where the host agent's key lives (H4) and the ingest window (R20) differ by mode | The same sealed format and the same handlers in single box, cluster and serverless; sealed mode needs no content keys on the server in any mode | — |

---

## 14. Build order

The owner confirmed sealed by default (requirements.md, 2026-11-22). Two sibling texts written before that
answer assume the opposite: `kith.md` §4.6 recommends "No E2EE in v1", and the storage draft treats end-to-end
encryption as "a per-account mode added later". The first drafts of `client.md` and `collab.md` did too; their
current revisions assume sealed by default (`client.md` assumption 3; `collab.md` §9: "the e2ee foundation ...
exists before any of this, because mail needs it first"). **This report disagrees with `kith.md` and the storage
draft on timing, for that reason**, and keeps their designs: the format is the same either way, because hosted
mode is a reader, not a storage path (D2).

| Phase | With product milestone | Deliver | Gate before the next phase |
|---|---|---|---|
| **E0 Foundations** | During M0, before any account data is stored | `docs/FORMAT.md` for section 5, Python reference, vectors with `must_fail` cases (5.13); the `kin-seal` crate; ring, epoch-record and key-share storage and validation on the server; Kith changes K1 to K7 and K12 (section 16), upstream or in a Kin-maintained branch with the same formats. The M0 walking skeleton runs on the sealed format with the host agent as reader, so storage, blobs and JMAP are exercised before browser crypto exists | Vectors pass in Rust native, Rust WASM and Python |
| **E1 Sealed mail** | M1, first usable release | Ingest-seal path with process hardening (6.1); blind-index threading (6.4); Kin's own ingest rule engine (6.5; the owner confirmed AGPL `sieve-rs` is out); the sealed-mail profile and `Ring`, `EpochRecord`, `KeyShare` types (7.2 to 7.5); the web engine worker's crypto: software device enrolment, PRF re-entry, recovery kit (4.7, 10.4); summaries-first sync and FTS5 search (6.6); client rules; compose and send (transit and internal); content-free push (6.8); hosted mode (H4) as a deployment option; the demo image seeded through ingest (13, R11); the WAICT manifest emitted in `report` mode (10.2) | A canary test plants unique strings in test mail and finds none in Postgres, the bucket, logs, swap or core dumps of a sealed account |
| **E2 Organisations** | M2 | The settings block in the org policy root (K8, 5.10, 8.8); custody kinds; org recovery; H0 audit stream, retention and metadata legal hold; H1 transit journal and DLP; server-side required-reader enforcement (8.4); H2 org reader agent as a separate binary the org runs; the org-level choice of hosted mode (H4); the member indicator and correspondent warnings (8.3) | An agent turned on "from now on" cannot open a message received earlier; a policy root without the admin quorum is refused; members' clients show the reader |
| **E3 Year-one mail, native clients** | M3 | The bridge (7.8); desktop app with OS keystore; synced index segments; external OpenPGP with rPGP, WKD and Autocrypt (6.2) and WKD publication; shared mailboxes and group addresses (collection rings with inbound keys, 6.9); delegation (seal to the delegate); server IMAP for hosted accounts (`mail.md` D17); send-only app passwords for sealed accounts | A Thunderbird profile reads and sends a sealed account through the bridge |
| **E4 Files** | M4 | File rings, 1 MiB streams, client thumbnails, version DAG, public links as reader principals, file drop (9.1); WebDAV through the bridge. Keyed-deterministic CEKs only after review | Revoking a link or removing a member makes new content unreadable to them in a test |
| **E5 Calendar, contacts** | M5 | Sealed calendars with busy blobs, alarm tokens, client-side iTIP and `uidTag` routing; contacts with client autocomplete and the correspondent blind set (9.2, 9.3); CalDAV and CardDAV through the bridge | — |
| **E6 Notes, tasks, documents** | M6, M7, and `collab.md` phases 1 to 3 | The relay sealed from its first release (keys per 9.5); tasks with three-way merge | `collab.md` phase 3's done-when: the relay's database contains no plaintext |
| **E7 Compliance** | M9 | H3a key service; H5 client event hooks; eDiscovery on the org agent; required `journal` envelopes for internal mail; deep re-encrypt (8.5) | Every eDiscovery action appears in the org's audit log |
| **E8 Before 1.0** | Release gate | Independent cryptography review of sections 4, 5, 7.5 and 8 (D20; `pvlt` set the same gate for itself, `pvlt:docs/DECISIONS.md:37`); X-Wing for epoch inbound keys and shares once `draft-ietf-hpke-pq` is final; WAICT `enforce` and the verifying extension when browsers allow; MLS only if live document channels need it (4.9) | Review findings closed |

Effort indicator for E0 **[E]**: the owner's `drive-mind` estimated five to seven weeks for its comparable step
(collections, a ratchet port, key slots, re-encryption, then a Kith port with vectors, stewards, delivery and
revocation; `drive-mind:docs/addendum-c-delegated-access.md`, C.0 item 11). Kin's E0 is of the same order and
sits on M1's critical path; that is the price of the confirmed default.

---

## 15. Risks

| # | Risk | Effect | Mitigation |
|---|---|---|---|
| 1 | The Kith vault work (section 16) lands late | M1 slips, or ships without sealing | Kin owns its formats (section 5) and uses only Kith's ratchet, KEL and policy root; a Kin-maintained branch of the vault crate unblocks E1; upstream in parallel |
| 2 | Browser storage eviction (all-or-nothing per origin; Safari's seven-day rule) deletes software device keys | Users locked out of a browser | `persist()`, PRF re-entry, a second device, the recovery kit, native apps (10.4) |
| 3 | A user loses every device and has no recovery kit | Permanent data loss (4.7) | Onboarding requires a kit or a second device before the first import; org recovery for org accounts |
| 4 | Client search cold start on large imports is too slow on phones | Search feels broken | Summaries first, synced segments, the desktop app or bridge as indexer (6.6); measure before promising |
| 5 | Malicious operator in the web tier | Targeted key theft | Stated plainly (10.1); tiers shown (10.5); WAICT and the extension when possible |
| 6 | Design errors in new constructions | Silent loss of confidentiality or integrity | Reuse `pvlt`'s reviewed constructions, vectors before code, the 11.4 test list, the E8 review |
| 7 | `skip_ratchet` 0.3.0 unmaintained since 2023-07-19 | Unfixed bugs in a core dependency | Vendor it (1,486 lines, 3.2) |
| 8 | `draft-ietf-hpke-pq` code points change before publication | Stored envelopes with dead suite ids | Do not store X-Wing envelopes until the RFC; suite ids make the later switch a new epoch |
| 9 | A product feature quietly needs plaintext (admin quarantine review, previews of shared files, AI, conversion) and a server-side path creeps in | A broken promise nobody announced, the pattern `cryptpad.md` §10.6 warns about | Every such feature names its reader (H1, H2, H4) or runs in the client; the E1 canary test runs in CI forever |
| 10 | Generic JMAP clients see no mail account on sealed accounts | Confused users | The bridge, autoconfig pointing at it, and clear documentation (7.9) |
| 11 | An org reader on `member`-custody accounts depends on members' devices | Compliance gaps | `defer` or `deliver-flagged` policy, visible gaps (8.4); `org` custody as the default for org accounts |
| 12 | Serverless SES ingest stores raw mail before sealing | Weaker at-rest promise on that path | Labelled transit storage, or the container MX (13, R20) |
| 13 | Alarm tokens and busy blobs leak schedules | Metadata exposure | Settings, jitter, native local reminders (9.2) |
| 14 | Lawful-intercept duties for providers in some jurisdictions | Legal exposure | Sealing at rest does not stop prospective copying at ingest and egress (6.10); the operator's obligations are a legal question for the owner |

---

## 16. Kith changes this design needs

Numbered for reference from section 14; each row names the `kith.md` roadmap item it matches where one exists.

| # | Change | Why | `kith.md` §9.2 |
|---|---|---|---|
| K1 | Split the vault (with KEL verification and a clock abstraction) into a small `no_std` crate that builds for `wasm32-unknown-unknown` | The browser, bridge and server share it (4.2 gaps 2, 15) | R16 |
| K2 | RFC 9180 HPKE with explicit suite ids in place of the "HPKE-shaped" seal | Review, interoperability, PQ upgrade path (D7) | R17 |
| K3 | Sender-authenticated shares: sign-then-encrypt grants naming the recipient (5.7) | Nextcloud's break class (4.2 gap 5) | R17 |
| K4 | Exchange keys for browser users: software devices enrolled from a browser (the CLI's `device add --kind software` already makes an xkey, `drive-mind` addendum C), and a PRF-derived xkey allowed on passkey devices (10.4) | Nothing can be sealed to a web user today | R17, R10 |
| K5 | Test vectors for the vault, including the 98-byte ratchet state and `K(l, e)` for fixed seeds | Cross-implementation agreement (4.2 gap 3) | R17 |
| K6 | A stable binary form for `TemporalKey` (the 98-byte state of 5.7) | Grants are binary | — |
| K7 | Vendor or maintain `skip_ratchet` | 3.2 | — |
| K8 | An optional `settings` member in the org policy root, pointing at per-app settings blocks (5.10) | The switch for every org hook (8.4) | — |
| K9 | A "sealed" stewardship profile: the hub must not steward rings of sealed orgs; steward agents are listed readers (4.8, 8.4) | The hub would otherwise be a reader | — |
| K10 | Spec text for agents whose xkey lives in an HSM or is split by threshold (kind `agent` or `hardware`) | The org reader agent (8.4) | R14 (related) |
| K11 | Run the passkey ceremony where Kin can read PRF output: a Kin-origin "vault passkey", or WebAuthn related origins (10.4) | PRF output goes to the origin that runs the ceremony | R10 (related) |
| K12 | The RustCrypto generation upgrade | One copy of each crate in the WASM bundle (3.2) | R20 |

Hub storage for keyrings and shares (4.2 gap 1) is **not** required: Kin stores epoch records and key shares
itself (7.3).

---

## 17. Open questions for the owner

1. ~~Default: sealed or hosted?~~ **Answered 2026-11-22: sealed by default.** This report is written for it.
2. Should a SaaS deployment offer hosted mode (H4) at all, or present itself as "sealed-only" and leave hosted
   mode to self-hosters and orgs that run their own agent?
3. Custody default for organisation-managed accounts: `org` (recommended, 8.8) or `member`?
4. Recovery: is "no kit and no org recovery means the data is gone" acceptable as the stated rule (4.7)?
5. Should `From` and `Subject` ever be readable by default for orgs that want server-side sender search, or only
   by explicit org choice (`readableHeaders`, 12)?
6. Alarm tokens on by default (reminders on the web and on push, alarm times visible to the server) or off?
7. Are client event hooks (H5) wanted at all, given that "opened" events record reading behaviour?
8. Is the Google-CSE form (H3b, every read through an org key service) a target for the first enterprise buyers?
9. Should the web client be served only from the provider's origin (one passkey RP ID, one WAICT log) rather than
   from customers' custom domains?
10. Post-quantum timing: X25519 now and X-Wing when `draft-ietf-hpke-pq` is final (recommended), or earlier?
11. Budget and timing for the independent cryptography review before 1.0 (E8).
12. Lawful-intercept obligations in the jurisdictions the hosted service will serve (15, risk 14).

Needs more research: measured cold start of client search on real mailboxes; PRF behaviour across
authenticators and Safari versions; the effect of Safari's storage rules on installed web apps; WAICT's
progress; SES-to-seal latency in practice; Windows Hello and Android passkey PRF support.

---

## 18. Sources

Fetched or read in this session unless marked; local copies under
`/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-e2ee`
(`drafts/`, `dt/`, `rfcjson/`, `crates/`, `readme/`, `prior/`, `pdf/`, `v2/`) and in the shared `rfc/` folder.

**Standards and drafts** (rfc-editor.org JSON and text; datatracker `doc.json`): RFC 8620, RFC 8621, RFC 9180,
`draft-ietf-hpke-hpke-06`, `draft-ietf-hpke-pq-05`, `draft-connolly-cfrg-xwing-kem-11`, RFC 9420, RFC 9750,
`draft-ietf-mls-extensions-11`, `draft-ietf-mls-pq-ciphersuites-08`, RFC 9580, RFC 9980, RFC 8551, RFC 9787,
RFC 9788, `draft-koch-openpgp-webkey-service-22`, RFC 7929, RFC 8162, `draft-ietf-keytrans-architecture-12`,
`draft-ietf-keytrans-protocol-06`, RFC 9052, RFC 9053, `draft-ietf-cose-hpke-27`, RFC 7516,
`draft-ietf-jose-hpke-encrypt-22`, RFC 8439, RFC 8452, `draft-irtf-cfrg-xchacha-03`, RFC 10032, RFC 9771,
RFC 8030, RFC 8291, RFC 8292, RFC 9749, RFC 9935, RFC 9936, RFC 9881, RFC 9882, RFC 9954, RFC 10024,
`draft-ietf-jmap-calendars-34`, `draft-ietf-jmap-filenode-22`, `draft-ietf-jmap-metadata-05`, C2SP `age.md`,
Autocrypt Level 1, WebAuthn Level 3 (W3C Recommendation, 2026-08-25).

**Browser platform**: MDN browser-compat-data, main branch (`http/headers/Integrity-Policy.json`,
`Integrity-Policy-Report-Only.json`, `Content-Security-Policy.json`, `api/TrustedTypePolicy.json`,
`api/CredentialsContainer.json`, `api/SubtleCrypto.json`); github.com/waict-wg and its
`waict-integrity-spec` (`waict-integrity.md`); hacks.mozilla.org/2026/05/trustworthy-javascript-for-the-open-web/;
WebKit bug 259934 and Apple developer forum thread 774112 (through search results only).

**Vendors**: proton.me (encryption explained, zero-access encryption, key transparency white paper of
2024-04-17, message content search and its engineering post, Bridge install, Sieve filters, Calendar security
model, Drive security, Docs, Business FAQ, private users); github.com/ProtonMail/proton-bridge README and
LICENSE; tuta.com (encryption, post-quantum, search posts; IMAP stance through search results); posteo.de;
mailfence.com; stalw.art encryption overview; support.apple.com/en-us/102651; developers.google.com/workspace/cse
(reference, `unwrap`, `privileged-unwrap`); support.google.com/mail/answer/13317990; Workspace client-side
encryption overview; learn.microsoft.com Purview Double Key Encryption and Customer Key; Virtru, Wire, Element
(through search results); docs.aws.amazon.com/ses/latest/dg/receiving-email-action-s3.html;
github.com/etesync/etesync-dav README; docs.etebase.com.

**Designs and code**: github.com/wnfs-wg/spec (`private-wnfs.md`, `shared-private-data.md`);
book.keybase.io/docs/teams/crypto; docs.cryptomator.org/security/vault/; github.com/nikgraf/secsync;
gitlab.matrix.org/matrix-org/olm `docs/megolm.md`; signal.org PQXDH and sealed-sender pages; docs.cryptpad.org;
crates.io API records for every crate in 3.2 and their READMEs.

**Papers** (abstract pages, CVE records or project pages; bodies not read unless noted): Albrecht, Backendal,
Coppola, Paterson, "Share with Care: Breaking E2EE in Nextcloud", EuroS&P 2024 (ePrint 2024/546; CVE-2023-28997,
-28998, -28999 on osv.dev); Backendal, Haller, Paterson, "MEGA: Malleable Encryption Goes Awry", S&P 2023
(mega-awry.io); Hofmann, Truong, "End-to-End Encrypted Cloud Storage in the Wild: A Broken Ecosystem", CCS 2024
(ePrint 2024/1616); Knabenhans, Maradni, Troncoso, "End-to-End Encrypted Collaborative Documents", USENIX
Security 2026 (read in full by the CryptPad study); Li et al., "Data-strophy", CCS 2026 (ePrint 2026/1994,
abstract via `cryptpad.md`).

**Local, read-only**: `/Users/carter/Code/kith` at `v0.3.0` (`spec/01-identity.md`, `spec/03-tokens-and-delegation.md`,
`spec/06-vault.md`, `spec/08-policy-dag.md`, `crates/kith-core/src/vault.rs`, `kel.rs`, `recovery.rs`,
`crates/kith-hub/src/signup.rs`, `join.rs`, `docs/roadmap.md`); `/Users/carter/Code/ai/opensourcepiiserver`
(`docs/FORMAT.md`, `docs/DECISIONS.md`, `crates/pvlt-mem`); `/Users/carter/Code/ai/drive-mind`
(`docs/design.md`, `docs/addendum-c-delegated-access.md`).

**Sibling reports**: `requirements.md`, `kith.md`, `conventions.md`, `jmap.md`, `mail.md`, `product.md`,
`cryptpad.md`, `cloud.md`, `collab.md`, `client.md` (both revised during this session), the storage agent's drafts in `scratch-storage/`.
