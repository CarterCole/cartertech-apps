# CryptPad deep-dive: how it works, what to take, what to avoid

Research date: 2026-11-22. Scope: the dedicated CryptPad study for the "Kin" design
(mail-first, self-hostable, multi-tenant suite in Rust/WASM, with Kith identities and the
Kith vault). The general end-to-end encryption and realtime collaboration surveys are
separate reports (`e2ee.md`, `collab.md`); neither existed when this report was written,
so nothing here depends on them.

CryptPad is AGPL-3.0-or-later. This report takes design ideas only. No CryptPad code was
copied, and section 9 lists the places where an idea cannot be reused without their code.

## 0. Method, sources and how to read the claims

Every important claim carries one of these tags:

- **[V]** verified in this session by reading the cited primary source.
- **[R]** recalled from memory and not re-verified. Treat as a lead, not a fact.
- **[I]** my inference or assessment from verified facts.

Source code was read from shallow clones made today. Citations use these short names and
give `file:line` at the listed commit.

| Short | Repository | Commit (date) | Version | Licence |
|---|---|---|---|---|
| `CP` | github.com/cryptpad/cryptpad | `cbeb1b76` (2026-11-10) | 2026.10.1 | AGPL-3.0-or-later |
| `SRV` | github.com/cryptpad/server | `bad94a63` (2026-11-09) | cryptpad-server 1.0.7 | AGPL-3.0-or-later |
| `CC` | github.com/cryptpad/chainpad-crypto | `a9cb410e` (2025-05-15) | 0.3.0 | AGPL-3.0-or-later |
| `CHP` | github.com/cryptpad/chainpad | `782a6824` (2026-10-14) | 5.3.2 | LGPL-2.1 (AGPL up to 5.2.7) |
| `CNF` | github.com/cryptpad/chainpad-netflux | `937df42c` (2025-11-28) | 1.3.1 | LGPL-2.1 |
| `CLM` | github.com/cryptpad/chainpad-listmap | `77ad230d` (2026-10-14) | 1.2.1 | AGPL-3.0-or-later |
| `NFW` | github.com/cryptpad/netflux-websocket | `0cd0bb47` (2026-05-15) | 1.3.2 | LGPL-2.1 |
| `SSO` | github.com/cryptpad/sso | `075b8170` (2026-11-05) | plugin 1.0.x | AGPL-3.0 |
| `BP` | github.com/cryptpad/blueprints (blueprints.cryptpad.org) | `6bfe6763` (2024-12-06) | white paper 1.1.0, for CryptPad 5.1.0 | no licence file found |
| `DOC` | github.com/cryptpad/documentation (docs.cryptpad.org) | `1718474d` (2026-06-17) | describes 2025.12/2026.2 | CC BY 4.0 |
| `BLOG` | github.com/cryptpad/blog (blog.cryptpad.org) | `c2c805df` (2026-11-10) | | |
| `WEB` | github.com/cryptpad/website (cryptpad.org) | `e80af5a8` (2026-10-13) | | |
| `X2T` | github.com/cryptpad/onlyoffice-x2t-wasm | `17bd0351` (2026-11-03) | | AGPL (derived from ONLYOFFICE core) |
| `HELM` | github.com/cryptpad/helm | `3916eb1f` (2026-11-16) | | AGPL-3.0 |

Local clone root (scratch, may be cleaned up):
`/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-cryptpad/src/<repo>`

Unmerged branches of `CP` inspected at their tips: `blocknote-yjs` `52bdcd47` (2026-11-20),
`notes-app` `ae6e3e99` (2026-11-06), `yjs-app` `32b7c6f6` (2026-10-23), `revocation`
`3b5d3e99` (2023-04-17), `crypto-agility` `bc8ef4c4` (2025-10-28), `recovery-hash`
`121fa309` (2026-10-12).

Academic source read in full for its CryptPad part: Knabenhans, Maradni, Troncoso,
"End-to-End Encrypted Collaborative Documents", USENIX Security 2026
(https://www.usenix.org/system/files/usenixsecurity26-knabenhans.pdf), Appendix D
"Modelling CryptPad". Text extraction is at
`/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-cryptpad/papers/usenix26-paper.txt`.

Limits of this study: the GitHub API was rate-limited for this network, so issue data comes
from fetched issue pages (a small sample), not from a full export. Nothing was run: all
statements about behaviour come from reading code and documents, not from testing.

### 0.1 What changed in 2025-2026 that older write-ups miss

- **The server was rewritten.** Since 2026.10.0 (October 2026) the server is a separate
  package, `cryptpad-server`, with front, core and storage node types that can run on
  several machines. It went into production on cryptpad.fr on 2026-03-04 because the old
  single-node server had made the flagship "basically unusable on a daily basis" at peak
  hours. [V `CP` CHANGELOG.md:47-60; `SRV` README.md; `BLOG` posts/status-2026-03.md]
- **Office apps moved from OnlyOffice to Euro-Office 9.3** (a European fork of OnlyOffice
  that XWiki co-founded) in 2026.10.0. [V `CP` CHANGELOG.md:62-70;
  `CP` www/common/onlyoffice/README.md]
- **CryptPad is adopting Yjs.** The Rich Text app (CKEditor 4, end-of-life since 2023) is
  being replaced by "CryptPad Notes" on BlockNote, and the unmerged branches implement it
  with a Yjs document, not ChainPad. [V `BLOG` posts/status-2025-11.md; `CP` branch
  `blocknote-yjs` www/common/yjs-provider.js]
- **Project lead change.** David Benqué leaves at the end of November 2026; Fabrice
  Mouhartem (cryptography and security) is acting lead. [V `BLOG`
  posts/status-2026-autumn.md]
- **Security record.** A 2FA bypass and a sandbox XSS in 2024.12.0; a websocket flood
  denial of service (CVE-2025-51846) used against cryptpad.fr on 2026-01-28; a sanitizer
  bypass (CVE-2026-26028); 2026.10.1 fixes an issue scored CVSS 4.0 7.3.
  [V `BLOG` posts/2024.12.0-security-issues.md, posts/2026.2-security-issues.md;
  `CP` CHANGELOG.md:22]

### 0.2 Twelve findings that matter most

1. A document is a server-opaque, append-only log of authenticated ciphertexts. Read
   access is a symmetric key, write access is a shared Ed25519 signing key whose public
   half the server holds, so the server rejects unauthorised writes without reading
   anything. This is the idea worth keeping. (1.3, 1.5)
2. All of that key material hangs off an 18-byte seed in the URL fragment, mixed with an
   optional password by one SHA-512 call. Good for public links, poor as the only sharing
   primitive. (1.2, 5)
3. Keys never change. There is no revocation, no forward secrecy and no per-user write
   attribution. "Remove from team" deletes keys in the removed user's own client.
   CryptPad documents this. (3.5, 5.3)
4. Clients do not verify write signatures on history. They trust the server's check.
   (1.5, 6.2)
5. ChainPad is neither classic OT nor a CRDT. It is a hash-chained, longest-chain-wins
   patch log with client-side rebase. Each edit costs a diff and a SHA-256 over the whole
   document, and editing stops when the connection drops. (2)
6. CryptPad's own newest editor uses Yjs, and its office apps already bypass ChainPad. (2.7)
7. The account is a password-derived pointer ("login block") to one more encrypted
   document. A forgotten password is unrecoverable; 2FA is a server-side gate, not
   cryptography; SSO accounts without an extra password are decryptable by the operator.
   (3.1, 3.9, 3.10)
8. The threat model is an honest-but-curious server. Code delivery is unauthenticated; the
   project scores a malicious server as out of scope. (6)
9. The two-origin sandbox is real defence in depth against script injection and has
   already contained reported bugs. (6.1)
10. Operators get quotas, retention, moderation by identifier and little else. Nothing
    resembles compliance access. (7)
11. Storage is flat files, one per document, with full-document checkpoints every 50
    patches. A reported team log reached 3.8 GB for 23 MB of content. (2.5, 8.3)
12. The project is alive but small and grant-dependent: about 9 people, about EUR 600k a
    year, 30% recurring client revenue. (9.3)

---

## 1. The model

### 1.1 Vocabulary

- **Pad / document**: any collaborative object. Rich text, code, kanban, a user's drive, a
  shared folder, a team roster and a mailbox are all "documents" of the same kind.
- **Channel**: the server-side object behind a document, named by a channel id. Standard
  channels have 32 hex characters (16 bytes); the admin broadcast channel has 33; ephemeral
  channels (cursors) have 34 and are never stored; blobs (uploaded files) have 48 (24
  bytes). [V `SRV` common/constants.js:9-12; `SRV` storage/channel-manager.js:148-153]
- **Hash**: the URL fragment. It is the capability.
- **History keeper**: the server-side pseudo-member of every channel that stores messages
  and replays them to joining clients. [V `DOC` dev_guide/general.rst:169]

### 1.2 The hash is a capability

The fragment after `#` is never sent to the server, so it can carry secrets. Formats, all
handled by one parser [V `CP` src/common/common-hash.js:175-187, 244-452]:

| Version | Example | What it carries |
|---|---|---|
| 0 | `/pad/#67b8...ccd7XAYSuJYYqa9NfmInyHci7LNy` | 32-hex channel id followed by a 24-character key. No read-only links |
| 1 | `/code/#/1/edit/<b64 channel>/<editKeyStr>/`, `/1/view/<b64 channel>/<viewKeyStr>/` | Adds view-only. Channel id is in the URL |
| 2 | `/code/#/2/code/edit/<editKeyStr>/[p/]`, `/2/<app>/view/<viewKeyStr>/[p/]`, `/file/#/2/file/<fileKeyStr>/[p/]` | Adds passwords. The channel id is derived, not carried. Current default |
| 3 | `/code/#/3/code/edit/<32-hex channel>/` | "Safe link": channel id only, no key. Resolved from the visitor's own drive |
| 4 | `/login/#/4/login/newpad=<base64 JSON>/` | Not a document link: options for a new pad or a login redirect |

Path segments after the key are options [V common-hash.js:189-259, 313-331]:

- `p/`: a password is required (the password is never in the URL).
- `embed/` and `present/`: display flags (hide the toolbar; show rendered output only).
  They are not separate capabilities: a "present" link is a view link with a flag.
- `hash=<message hash>/`: open a specific version from history.
- `auditor=<Curve25519 secret key>/`: lets a form auditor decrypt responses.
- An 86-character segment is a base64 Ed25519 secret key added as an owner of the pad.
  This is the "view once and self-destruct" link: the recipient's client uses it to delete
  the pad after loading it. [V common-hash.js:233-243; `BP` whitepaper chapters/pads.tex:212-218]

So the real capability types are: **edit**, **view**, **file**, **form auditor** and
**ephemeral owner**. The user guide lists View, Present, Edit, and View-once
[V `DOC` user_guide/share_and_access.rst:23-28].

Safe links exist because key-bearing URLs leak through browser history, history sync,
extensions, screen sharing and screenshots. With the default setting, the address bar
shows the keyless version 3 link and the Share menu produces the real one.
[V `DOC` user_guide/user_account.rst:163-166; common-hash.js:81-95]

### 1.3 Key derivation

Version 2, editable document [V `CC` crypto.js:196-279]:

```
seed            = 18 random bytes                          (editKeyStr: 24 chars, base64 with "/"->"-")
H1              = SHA-512( utf8(password) || seed )         (password first; absent if none)
(signKey, validateKey) = Ed25519 keypair from seed H1[0..32)
viewSeed        = H1[32..64)                                (viewKeyStr: 43 chars)
H2              = SHA-512( utf8(password) || viewSeed )
channel id      = H2[0..16)                                 (32 hex chars)
cryptKey        = H2[16..48)                                (XSalsa20-Poly1305 key)
secondary signing keypair = Ed25519 from seed H2[32..64)    (derivable by viewers)
secondaryKey    = SHA-512( signKey )[0..32)                 (derivable by editors only)
```

- A **view link** carries `viewSeed`, which yields the channel id, the symmetric key and
  the public verification key path, and nothing that leads back to the signing key.
- An **edit link** carries `seed`, which yields everything.
- The secondary signing pair lets view-link holders sign something (form participants
  sign their answers with it). `secondaryKey` is a symmetric key only editors can derive
  (shared folders encrypt edit links with it; forms derive the response-decryption key
  from it).
- `cryptKey` and the secondary signing seed overlap by 16 bytes. CryptPad lists this as a
  defect to fix in a future scheme version. [V `BP` document/recommendations/fix_bit_overlap_in_viewcryptor2.md]

Files [V `CC` crypto.js:281-310]: `H = SHA-512(password || 18-byte seed)`, blob id =
`H[0..24)` (48 hex chars), key = `H[24..56)`. No signing key, because a blob is written
once.

Message format for a document [V `CC` crypto.js:35-41, 112-155]:

```
inner  = base64(nonce24) + "|" + base64( secretbox(plaintext, nonce24, cryptKey) )
wire   = base64( Ed25519_sign(utf8(inner), signKey) )        (64-byte signature, then inner)
checkpoints are prefixed in clear:  "cp|" + <id> + "|" + wire
```

Primitives: XSalsa20-Poly1305, X25519, Ed25519 and SHA-512 from TweetNaCl.js; scrypt for
login; SHA-256 inside ChainPad. [V `BP` whitepaper chapters/notation.tex; `CC`
package.json] TweetNaCl was upgraded to 1.0.3 in 2025.3.1 [V `CP` CHANGELOG.md:649].

Three things to notice [I]:

1. The password is stretched by a single SHA-512. Anyone who has the link and can fetch
   the channel (it is unauthenticated unless an access list is on) can test password
   guesses offline at hash speed. The password protects against a leaked link only when
   it is strong.
2. Keys are produced by slicing hash outputs at fixed offsets, with no domain-separation
   labels. The overlap above is the kind of mistake this invites. CryptPad's own
   recommendation is a consumer-style expander.
3. The seed is 144 bits. CryptPad notes that 256 bits would be the safer length if a seed
   must outlive an algorithm change. [V `BP` review/agility.md:233-240]

### 1.4 What the server stores and sees

Per document, one newline-delimited JSON file [V `SRV` storage/storage/file.js:53-93;
`SRV` storage/channel-manager.js:236-246; `DOC` admin_guide/maintenance.rst:37-43]:

```
datastore/<first 2 hex>/<channel>.ndjson            line 1: metadata object
                                                    then:   [0, <sender session id or null>, "MSG", <channel>, <ciphertext>, <server time ms>]
datastore/<first 2 hex>/<channel>.metadata.ndjson   log of metadata commands
... .ndjson.offset, .placeholder, .linked           index cache, tombstone, linked-document list
```

Metadata is plaintext and server-readable [V `SRV` storage/metadata.js:10-40;
`SRV` storage/history-manager.js:291-311]:

| Field | Meaning |
|---|---|
| `channel`, `created` | id and creation time |
| `validateKey` | Ed25519 public key that every stored message must be signed with |
| `owners`, `pending_owners` | Ed25519 public keys of accounts or teams |
| `expire` | absolute expiry time; set only at creation |
| `restricted`, `allowed` | access list switch and the allowed public keys |
| `mailbox` | per owner, the owner's mailbox address encrypted under the pad key, so a viewer can ask an owner for edit rights |
| `selfdestruct`, `deleteLines`, `linked` | view-once flag; per-line deletion (forms); parent document of a linked channel |

What the operator can observe [V unless marked]:

- IP address and user agent of every connection (the docs say so:
  `DOC` user_guide/security.rst:27-31).
- Time and size of every patch, and which messages are checkpoints, hence the document's
  size over time. The USENIX paper models exactly this leakage. [V paper, Appendix D.1]
- Which websocket session joined which channels. One session opens the user's drive, mailbox,
  teams and documents, so the server can link them. [I from `SRV` core/index.js:169-190]
- The **pin list**: for every account public key, the list of channel ids in that user's
  drive. [V `DOC` dev_guide/general.rst:77-79; `SRV` storage/pin-manager.js:82-115, 142-144]
- Owners' public keys per document, so "which account owns which documents".
- Blob sizes and upload times.

What it cannot see: content, titles, folder structure, display names, usernames (the
login name is never sent, except for invited and SSO users, see 3.10), contact lists,
team membership (teams look like accounts). [V `BP` whitepaper chapters/cryptdrive.tex:46-48,
chapters/teams.tex:28-31]

The first client to join a channel that does not exist writes its metadata, including
`validateKey` and `owners`. [V `SRV` storage/history-manager.js:153-166, 399-405] This is
trust on first write. CryptPad calls the consequence "channel squatting": after a pad is
destroyed, anyone who kept its link can recreate a pad at the same address. Since then a
placeholder file makes the server answer `EDELETED` for a destroyed channel, but the
server skips that check when the joining client sets a `forcePlaceholder` flag in the
metadata it sends (the password-removal path uses it), so the guard stops accidents, not
a modified client [I].
[V `BP` prototypes/revocation.md:772-793; `SRV` storage/history-manager.js:377-386;
`CP` www/common/cryptpad-common.js:1538]

### 1.5 What the server validates without reading content

- **Write access.** For each incoming message the server checks the Ed25519 signature
  against `metadata.validateKey` and drops the message if it fails. A channel with no
  `validateKey` accepts anything. [V `SRV` storage/channel-manager.js:186-222;
  `SRV` core/index.js:233-260]
- **Ownership.** Destroy, clear, trim history and metadata changes need an RPC signed by a
  key in `owners`. A pending owner may only add itself. [V `SRV` core/rpc.js:251-275;
  `SRV` storage/commands/metadata.js:81-123]
- **Access list.** If `restricted` is set, joining and history requests succeed only when
  the session has authenticated (by a signed RPC) with a key in `owners` or `allowed`.
  When the list changes, sessions that no longer qualify are disconnected with
  `ERESTRICTED`. [V `SRV` storage/history-manager.js:225-275;
  `SRV` storage/commands/metadata.js:199-239; `SRV` core/index.js:91-101, 350-424]
  A developer comment at that last location notes that the way a session is marked
  authenticated carries a "risk of replay attacks" and should become a dedicated command.
- **Expiry, quotas, upload size.** [V `SRV` storage/history-manager.js:192-223;
  `SRV` storage/commands/upload.js:12-56]

What it does not do:

- **No replay protection.** A reader can re-send an old, validly signed patch or
  checkpoint. CryptPad lists this as an open problem. [V `BP`
  document/recommendations/prevent_replay_of_old_patches.md]
- **Clients skip signature checks on history.** The decrypt function strips the 64-byte
  signature without verifying it when the message comes from the history keeper; the
  code comment says the check is slow and "already checked server-side".
  [V `CC` crypto.js:126-143; `CNF` chainpad-netflux.js:284-288, 362-366] The USENIX paper
  flags this: "for security, the users should re-verify the signature themselves, rather
  than trusting the server to do so". [V paper, footnote 8] Consequence [I]: the write
  signature protects against other users only while the server is honest. Anyone who
  holds the view key and can write to storage (the operator plus one reader, or a reader
  who breaches the server) can forge history.

---

## 2. ChainPad

### 2.1 The algorithm

ChainPad works on one string. Its units [V `CHP` readme.md:258-350; `CHP` client/Message.js:28-29, 88-96;
`CHP` client/ChainPad.js]:

- **Operation**: `{offset, toRemove, toInsert}`.
- **Patch**: a list of operations plus `parentHash`, the SHA-256 of the document the
  patch applies to.
- **Message** (a "block"): `[type, patch, lastMsgHash]`, type 2 = patch, 4 = checkpoint.
  `lastMsgHash` is the SHA-256 of the previous message, so messages form a hash chain
  from an all-zero root.
- **Authoritative document** (`authDoc`): the result of the best chain known so far.
- **Uncommitted work**: one patch from `authDoc` to what the user sees.

Loop [V `CHP` client/ChainPad.js:167-220, 409-456, 504-747]:

1. The application hands ChainPad the whole new content. ChainPad diffs it against
   `authDoc` (`fast-diff`) and that diff becomes the uncommitted patch.
   [V ChainPad.js:918-923; `CHP` client/Diff.js:62-64]
2. On a random timer (0 to 600 ms, mean 300 ms) it sends the uncommitted patch as a
   message that names the current head. Only one message may be unacknowledged at a time.
   [V ChainPad.js:42, 60-71, 136]
3. On receiving a message it stores it by hash, finds the best descendant, and if that
   chain is **longer** than the current one (tie: **lower hash wins**) it reverts back to
   the common ancestor and applies the winning chain. This is the "reorganization" the
   readme borrows from Bitcoin. [V ChainPad.js:569-598, 710-723; readme.md:337-350]
4. When the applied patch is someone else's, the local uncommitted patch is transformed
   over it (the OT step). When one's own committed patch is reverted by a reorganization,
   its content returns to the uncommitted work and is sent again.
   [V ChainPad.js:409-456; readme.md:287-291, 319-324]
5. Transform rules for text are simple and lossy by design: overlapping deletes merge, a
   concurrent edit inside a deleted range is truncated. A JSON-aware transformer exists
   for structured documents; an invalid result discards the local change
   ("big hammer"). [V `CHP` client/transform/TextTransformer.js:28-58; ChainPad.js:437-445]

How it differs:

- **From classic OT** (Jupiter, Google Docs, Wave): there the server transforms and orders
  operations and must read them. In ChainPad the server only relays and stores; ordering
  comes from the chain; the transform function runs on one's own pending work only, so
  it cannot cause divergence and needs no TP1/TP2 proof. The readme says so directly.
  [V readme.md:287-291] It is closer to "rebase my change onto the new tip and resubmit"
  than to OT. In deployment the server's arrival order decides which of two sibling
  patches wins, because every client receives them in the same order.
  [V `DOC` dev_guide/client/chainpad.rst:17]
- **From a CRDT**: a CRDT merges updates in any order and after any amount of offline
  divergence. ChainPad needs one linear chain. A patch made against an old state can only
  enter by being rebased by its author while online.
- CryptPad's own descriptions vary: the white paper says "own protocol based on OT and
  directed acyclic graphs"; the old architecture document calls it a CRDT "based on
  Nakamoto Blockchains". [V `BP` whitepaper chapters/pads.tex:21; `CP` docs/ARCHITECTURE.md:43-46]
  The USENIX paper notes there is no convergence proof for it. [V paper, Appendix D.1]

### 2.2 Checkpoints

Every 50 patches the next sender emits a **checkpoint**: a patch that deletes and
re-inserts the entire document. [V ChainPad.js:37-39, 189-203; `DOC`
dev_guide/client/chainpad.rst:29-34] The checkpoint marker is outside the encryption, so
the server can find checkpoints. A joining client with no cache receives history from
the **second most recent** checkpoint onward; the server keeps a small index of
checkpoint offsets and message-hash offsets for this. [V `SRV`
storage/history-manager.js:67-72; `SRV` storage/hk-util.js:41-62] The client prunes
messages older than the previous checkpoint from memory. [V ChainPad.js:644-678]

A message "hash" on the wire is just the first 64 characters of the ciphertext string.
Clients store the last one they saw (`lastKnownHash`) and reconnect from it; if the
server no longer has it they get `EUNKNOWN` and reload from checkpoints.
[V `SRV` storage/hk-util.js:19-39; `CNF` chainpad-netflux.js:229-232, 353]

### 2.3 Realtime over Netflux

Netflux is a tiny JSON-array protocol over one WebSocket [V `NFW` netflux-client.js:153-194,
253, 360-441; `DOC` dev_guide/general.rst:150-191]:

```
client -> server   [seq, "JOIN", channel]   [seq, "MSG", channel-or-peer, content]   [seq, "LEAVE", channel]   [seq, "PING"]
server -> client   [seq, "ACK"]   [seq, "JACK", channel]   [seq, "ERROR", ...]
                   [0, sender, "MSG", target, content]   [0, user, "JOIN"|"LEAVE", channel]   [0, "", "IDENT", id]
```

History is requested by a direct message to the history keeper:
`["GET_HISTORY", channel, {txid, lastKnownHash, metadata, priority}]`; also
`GET_HISTORY_RANGE` (for the history browser) and `GET_FULL_HISTORY`. The stream ends with
`{state: 1, channel, txid}`. [V `CNF` chainpad-netflux.js:581-595; `SRV`
storage/history-manager.js:277-415, 417-551]

In the browser one SharedWorker holds the single WebSocket and the account for all tabs.
[V `DOC` dev_guide/client/architecture.rst:20-34] Cursors and presence go through
34-character ephemeral channels that are relayed and not stored.
[V `SRV` storage/channel-manager.js:148-153]

### 2.4 History: trimming, playback, snapshots

- **Trimming.** An owner sends `TRIM_HISTORY` with a checkpoint hash; the server rewrites
  the file from that point and archives the rest. Without an owner nobody can trim.
  [V `SRV` storage/channel-manager.js:611-657] The UI offers it per document
  ("Delete history" in Properties) and for the drive in settings.
  [V `DOC` user_guide/apps/general.rst:176-180; user_guide/user_account.rst:198]
- **Playback.** The client pulls ranges of old messages and replays them in a second
  ChainPad instance with pruning off. The UI steps by edit, by author and by editing
  session; server timestamps and sender session ids on each line make that possible.
  A version can be shared as a link, and that link exposes all versions.
  [V `DOC` user_guide/apps/general.rst:74-106]
- **Snapshots.** A snapshot is a named pointer `{title, time}` keyed by a message hash,
  stored in the document's own metadata. Viewing one replays the chain up to that hash.
  Trimming history destroys snapshots. [V `CP` www/common/inner/snapshots.js:49-68;
  `CP` www/common/sframe-app-framework.js:144-161; general.rst:182-183]

### 2.5 Limits

| Limit | Evidence |
|---|---|
| Cost per edit grows with document size | Each local change diffs the full old and new strings and hashes the full document with a JavaScript SHA-256 [V `CHP` ChainPad.js:918-923; `CHP` client/Patch.js:236, 341]. Structured apps first serialise the whole object to sorted JSON [V `CLM` chainpad-listmap.js:36-37, 701-703, 744-748] |
| History grows by a full copy every 50 patches | Checkpoints contain the whole document [V 2.2]. A reported team drive log was 3.8 GB for about 23 MB of files; index computation took 94% of server time; the fix was manual truncation [V github.com/cryptpad/cryptpad/issues/1310, fetched today] |
| History counts against quota | The properties dialog shows content versus history share and asks owners to delete history to save space [V `DOC` user_guide/apps/general.rst:176-180] |
| No offline editing | On disconnect the app goes to a locked `DISCONNECTED` state; the cache allows reading only [V `CP` www/common/sframe-app-framework.js:53, 180-189, 701-703; `CP` CHANGELOG.md:2936]. A maintainer said in 2021 that offline prototypes were not deployed [V issue 332] |
| One patch in flight per client; losers rebase and resend | [V ChainPad.js:136; readme.md:50-53] With many simultaneous typists more patches lose the race [I] |
| Lost updates are accepted | The white paper: "some changes are lost during conflict resolution" [V pads.tex:46-48] |
| A whole account is one document | Drive, contacts, team keys and settings live in one JSON document under ChainPad [V `DOC` dev_guide/client/chainpad.rst:77]. Until 2025.3.0 every drive and shared folder was loaded before any document opened [V `CP` CHANGELOG.md:682]. Teams per user default to 5 "for performance reasons" [V `CP` src/common/common-constants.js:29-32; `DOC` user_guide/collaboration.rst:172-174] |
| Any editor can stall or reset a document | Junk patches cannot be rejected by a server that cannot read them [V `CP` docs/ARCHITECTURE.md:228-234]; a replayed old checkpoint resets the document [V `BP` prevent_replay_of_old_patches.md] |

### 2.6 Office documents do not use ChainPad for content

Sheets, documents and presentations run the OnlyOffice (now Euro-Office) editor in the
browser, with CryptPad code standing in for OnlyOffice's document server. Edits are the
editor's own change messages, sent on a separate realtime channel (`rtChannel`); locks
are simulated; a small ChainPad document carries only metadata (which channel, which
checkpoint, who holds the save lock). Every 100 changes a client uploads the whole
document as an encrypted blob and a fresh channel starts. Only logged-in users can
upload, so a document edited only by guests cannot checkpoint.
[V `CP` www/common/onlyoffice/inner.js:68-71, 403-423, 845-880, 1125-1185, 1451-1567]

2026.10.0 added "linked documents": the server records which channels and blobs belong
to a main document so that deletion, pinning and access rights follow the parent. The
release notes describe it as "a new way to store data for apps that do not rely on
Chainpad". [V `CP` CHANGELOG.md:53-56; `SRV` storage/commands/metadata.js:47-63;
`BLOG` posts/status-2026-autumn.md]

The changelog shows how fragile this has been: "Fix bug resulting in corrupted documents"
(2024.12.0), "Office documents corruption on server issues" (2025.9.0), "office apps
corruption fix" (2026.5.1). [V `CP` CHANGELOG.md:795-800, 483, 177]

### 2.7 CryptPad's own move to a CRDT

The unmerged `blocknote-yjs` branch (two days old at the time of writing) contains
`www/common/yjs-provider.js` and a `notes` app [V `CP` branch `blocknote-yjs`]:

- Each local Yjs update is base64-encoded and sent on an `rtChannel`; remote messages go
  through `Y.applyUpdate`. Awareness (cursors) uses the cursor channel.
  [V yjs-provider.js:249-269, 140-158]
- After 20 messages and 3 seconds of quiet, one client takes a save lock, clones the
  document into a new `Y.Doc`, uploads `Y.encodeStateAsUpdate(clone)` as an encrypted
  blob, and everyone tears down the editor and reloads from that blob on a new channel.
  [V yjs-provider.js:49, 191-246, 283-307; branch www/notes/inner.js:117-164]

Assessment [I]: this uses Yjs as a merge engine inside the existing "channel plus
checkpoint blob" design. Because each checkpoint starts a new Yjs document with new
identifiers, an update made against the previous epoch cannot be merged into the next
one. It therefore does not yet give offline editing, and the editor resets at every
checkpoint. It is work in progress and may change.

The older `yjs` branch (2023) and the blueprints page "Offline-First Editing with CRDTs"
show the direction was set in 2023. [V `BP` prototypes/crdt.md, prototypes/index.md]

---

## 3. Accounts and login without server-side secrets

### 3.1 Key derivation at login

[V `CP` src/common/common-credential.js:54-63; `CP` www/common/common-login.js:28-80, 293-331;
scrypt-async 1.2.0 source for the parameter order]

```
bytes = scrypt( password,
                salt = lowercase(username) || instance loginSalt,
                N = 2^8, r = 1024, p = 1, dkLen = 192 )        about 32 MiB of memory
bytes[0..18)     legacy drive seed          (pre-2018 accounts only)
bytes[18..34)    legacy drive channel       (legacy)
bytes[34..66)    legacy Curve25519 seed     (legacy)
bytes[66..98)    legacy Ed25519 seed        (legacy)
bytes[98..130)   login-block Ed25519 seed   -> block public key = block address
bytes[130..162)  login-block symmetric key
```

- `loginSalt` is an instance setting that defaults to empty and cannot be changed once
  users exist. [V `CP` src/common/common-credential.js:49-52; `DOC`
  admin_guide/installation.rst:356-376; `BP` encourage_non-default_instance_salt.md]
- Minimum password length is 8; the code comment says 14 would be a decent default.
  [V common-credential.js:13-14]
- The white paper's figure gives different byte ranges for the two signing seeds than
  the code. The code is authoritative. [V `BP` whitepaper figures/login_mechanisms.tex:45-55
  versus common-login.js:32-52]

### 3.2 The login block

- Address: `/block/<first 2 chars>/<url-safe base64 of the block public key>`.
  [V `CP` src/common/outer/login-block.js:124-131]
- Content: `0x00 || nonce24 || secretbox(JSON)`, where the JSON is
  `{User_hash: "<edit hash of the drive document>", edPublic: "<account public key>"}`.
  The server stores it with a signature over its SHA-512.
  [V login-block.js:62-105; common-login.js:523-525]
- The long-term account keys (one Ed25519 pair, one Curve25519 pair) are random, created
  at registration and stored inside the drive document, not derived from the password.
  [V common-login.js:201-216, 271-278]
- A password change writes a new block at the new address, proves continuity by signing
  the old public key with the old private key, and removes the old block.
  [V login-block.js:107-118, 178-196] The current code also copies the drive into a
  **new** drive document with a fresh key and deletes the old one.
  [V `CP` www/common/cryptpad-common.js:2087-2290] The white paper and the developer guide
  still say only the block changes; the guide carries an editorial note that this is
  wrong. [V `BP` cryptdrive.tex:37-44; `DOC` dev_guide/general.rst:128-131] Either way the
  long-term keys and all document keys stay the same, so a password change does not lock
  out someone who already copied the drive [I].
- The session is kept by storing the block address and its symmetric key in
  `localStorage` on the main origin (`Block_hash`). [V `DOC` dev_guide/general.rst:133-142]

Properties [V `BP` cryptdrive.tex:46-48; `DOC` user_guide/user_account.rst:4-7]: the server
never sees the username or password; usernames are not unique (two accounts may share a
name with different passwords); the server cannot tell whether a username exists.

Cost of this design [I]: the block's address is a deterministic function of username,
password and salt, so whoever holds the block store can test guesses offline at one
scrypt evaluation each. CryptPad's recommendation "More entropy for login keys" says the
same in other words: weak passwords give full access to the account.
[V `BP` document/recommendations/more_entropy_for_login_keys.md]

### 3.3 The user object and CryptDrive

The account is a JSON object synchronised as one ChainPad document through
chainpad-listmap, which turns a JavaScript Proxy into patches over the sorted-JSON
string. [V `CLM` README.md; chainpad-listmap.js:36-37, 701-703] It holds the long-term
keys, the display name, the drive tree, contacts, team keys, mailbox addresses and
positions, settings and calendars. [V common-login.js:271-278; `DOC`
dev_guide/client/architecture.rst:53-63]

Drive shape [V `DOC` dev_guide/general.rst:86-115]:

```
drive.root        nested folders; leaves are numeric ids
drive.filesData   id -> {title, href (edit link), roHref (view link), channel, atime, ctime, password, owners, ...}
drive.sharedFolders, drive.trash, drive.template, tags
```

The drive stores links, not content. Storing a document means saving its keys.

**Pins.** Because a drive is indistinguishable from any document, the client also sends
the server the list of channel ids it wants kept, signed with the account key. The server
keeps this as an append-only log of `PIN`, `UNPIN` and `RESET` lines per public key, uses
it to exempt documents from inactivity deletion (90 days by default) and sums the sizes
of pinned channels and blobs for the quota. [V `SRV` storage/pin-manager.js:82-115, 142-144;
`SRV` config/config.example.js:91-99; `BP` cryptdrive.tex:50-67]

Search in the drive is a client-side substring match over titles, file names, tags and
folder names. There is no content search. [V `CP` src/common/user-object.js:699-775]

### 3.4 Shared folders

A shared folder is its own listmap document with its own edit and view links, optional
password and owners. Inside it, each entry's **edit link is encrypted with the folder's
`secondaryKey`** (derivable only from the folder's edit seed) while the view link is
stored as is. Someone with the folder's view link sees all children read-only; someone
with the edit link can edit all children. [V `CP` src/common/user-object.js:40-84, 86-118]

Caveats from the documentation: a shared folder counts against the quota of everyone who
has it; it cannot be turned back into a normal folder; owned documents are kept twice
(in the folder and in the owner's drive) so that the owner keeps control.
[V `DOC` user_guide/share_and_access.rst:118-120, 149-153; user_guide/user_account.rst:190]

### 3.5 Teams

A team is a bundle of documents and keys stored in each member's user object
[V `CP` src/worker/modules/team.js:660-780, 1253-1266]:

- a team drive (listmap document; `hash` for editors, `roHash` for viewers);
- a team Ed25519 key pair, which is the team's identity toward the server for pins,
  ownership and access lists. The server cannot tell a team from a user.
  [V `BP` whitepaper chapters/teams.tex:28-31]
- a chat channel, a team mailbox, and the **roster**.

The roster is an append-only log of commands (`ADD`, `RM`, `DESCRIBE`, `CHECKPOINT`,
metadata and invitation commands). Each entry is encrypted to the team's Curve25519 key
with the author's own Curve25519 key inside, wrapped in an ephemeral layer, and signed
with a team signing key so the server accepts it. Every client replays the log and
applies role rules itself: owners may do anything; admins may add or remove admins,
members and viewers; members may only downgrade or remove themselves. A roster
checkpoint (full state) is written every 25 messages by an admin or owner.
[V `CP` src/worker/components/roster.js:10, 57-142, 173-330; `CC` crypto.js:634-704, 763-814]

Roles [V `DOC` user_guide/collaboration.rst:215-235; `BP` teams.tex:36-58]:

| Role | View | Edit | Manage members | Manage team |
|---|---|---|---|---|
| Viewer | yes | | | |
| Member | yes | yes | | |
| Admin | yes | yes | yes | |
| Owner | yes | yes | yes | yes |

Key distribution: an invitation is a mailbox message carrying the team's data. A viewer's
copy omits the drive edit hash, the team's private signing key and the chat edit key.
Promotion sends a `TEAM_EDIT_RIGHTS` message with the missing keys; demotion asks the
member's client to delete them. [V team.js:1253-1266, 1341-1354, 1445-1456, 1468-1486;
`CP` src/worker/components/mailbox-handlers.js:452-585]

What this does not give, in CryptPad's own words [V `DOC` user_guide/security.rst:117-135]:

- "The team communication is encrypted with static keys. This implies that a former team
  member still has the keys." Exploiting it "requires to modify the client source code".
- Members with edit access "may share this access to other users both inside and outside
  the team".
- Team signing keys are not rotated on removal, so access lists that name a team do not
  exclude former members. [V `BP` prototypes/revocation.md:50-53;
  `BP` document/recommendations/team_key_revocation.md]

### 3.6 Contacts and the mailbox

Each account has a Curve25519 pair and one or more **mailboxes**: ordinary channels with
random ids to which anyone may append. [V `CP` src/worker/modules/mailbox.js:13-49]

Sealing [V `CC` crypto.js:400-516; `BP` whitepaper chapters/mailbox.tex]:

```
inner  = nonce || senderPublic || box(message, nonce, recipientPublic, senderPrivate)
outer  = nonce' || ephemeralPublic || box(inner, nonce', recipientPublic, ephemeralPrivate)
wire   = base64( [Ed25519 signature, if the mailbox requires a signing key] outer )
```

The recipient learns and authenticates the sender; an observer of the mailbox cannot
tell who wrote, because the outer layer uses a throwaway key. Delivery uses an
unauthenticated RPC (`WRITE_PRIVATE_MESSAGE`) that stores the line with a null sender id,
so the session is not recorded either. [V `SRV` storage/channel-manager.js:285-388;
`SRV` core/rpc.js:235-249]

Message types show what the mailbox is for [V `CP` src/worker/components/mailbox-handlers.js]:
contact requests and answers, `SHARE_PAD`, `REQUEST_PAD_ACCESS` / `GIVE_PAD_ACCESS`,
`ADD_TO_ACCESS_LIST`, `ADD_OWNER` / `RM_OWNER`, team invitations and role changes,
`FORM_RESPONSE`, comment replies and mentions, admin broadcasts, support tickets, and
since 2026.5.0 chat notifications.

Contacts: becoming contacts exchanges Curve25519 public keys and mailbox addresses
through profile links and requests. One-to-one chat uses a channel keyed from the
static Diffie-Hellman secret of the two accounts. [V `CC` crypto.js:356-379;
`DOC` user_guide/collaboration.rst:112-161] Verifying a contact means comparing public
keys by hand; profiles are unsigned and CryptPad lists contact verification as missing.
[V `DOC` user_guide/security.rst:51-60; `BP` document/recommendations/contact_verification.md]

### 3.7 Ownership and access lists

- **Owners** are public keys in metadata, set at creation. Owners can enable the access
  list, set or change the password, add or remove owners, trim history and destroy.
  A document created without owners can never be destroyed by anyone; it just expires
  after 90 days unpinned. [V `DOC` user_guide/share_and_access.rst:209-228]
- **Ownership transfer** is two-step: an owner adds the candidate as pending owner and
  sends an `ADD_OWNER` mailbox message; the candidate accepts by adding their own key.
  An owner can then remove themselves. [V `SRV` storage/commands/metadata.js:103-123;
  `SRV` storage/metadata.js:190-336]
- **Access list**: see 1.5. It needs registered users (a public key to list) and an honest
  server. Before 2026.5.0 lock-out was not immediate and cached content stayed visible
  after refresh. [V `CP` CHANGELOG.md:232; `BP` prototypes/revocation.md:48-58]

CryptPad's own user stories record that the model confuses people: "I have no idea what
'owner' means", "I did not choose to be an owner when I created the document", "lose
track of who has access to the folder". [V `BP` document/user-stories/ownership.md,
ownership-2.md, uncertain-folder-membership.md]

### 3.8 Destruction, expiry, self-destruction

- **Destroy**: the server moves the channel to an archive directory, leaves a placeholder
  so the address cannot be reused, and disconnects members. Archived data is deleted
  after 15 days by default; until then an administrator can restore it.
  [V `SRV` storage/channel-manager.js:541-609; `SRV` config/config.example.js:101-114]
- **Expiry**: a lifetime chosen at creation, stored in metadata, enforced by a scheduled
  server task. It cannot be changed later. [V `SRV` storage/history-manager.js:168-181;
  `SRV` storage/metadata.js:406-408]
- **View once and self-destruct**: the recipient's client deletes the pad with the
  ephemeral owner key in the link. The server does not enforce it.
  [V `BP` pads.tex:212-222; `BP` enforce_self-destructing_links.md] A 2026.2.1 fix reads
  "BurnAfterRead links don't always delete the correct channels". [V `CP` CHANGELOG.md:331]

### 3.9 Two-factor authentication

TOTP only. The client sends the TOTP secret and a recovery secret to the server, which
stores them next to the login block and from then on refuses to serve the block without
a session token obtained by a valid code. Sessions last 7 days by default. An
administrator can make 2FA mandatory and can disable it for a user who sends recovery
data. [V `SRV` storage/mfa-manager.js:207-305, 379-428; `CP` www/common/inner/mfa.js:215, 282-290;
`SRV` config/config.example.js:34-50; `DOC` admin_guide/admin_panel.rst:130-133, 257-260]

It is access control by the server, not cryptography [I]: the block is still decryptable
with username and password alone by anyone who can read the block store. In 2024.12.0 a
URL-encoding trick skipped the check entirely. [V `BLOG` posts/2024.12.0-security-issues.md]
On `main` the recovery secret is stored as sent; the `recovery-hash` branch changes that
to a hash. [V `CP` branch `recovery-hash` www/common/inner/mfa.js diff]

Passkeys are an open request (issue 1311). [V issue list fetched today]

### 3.10 SSO

An optional plugin adds OIDC and SAML. The server stores, per SSO identity, a random
"block seed" and returns it after SSO login; the client uses that seed as the scrypt
"username" and an optional CryptPad password as the password.
[V `SSO` storage.js:20; `SSO` sso-utils.js:102-108; `CP` www/ssoauth/main.js:46-49]

- With no extra password, the operator holds everything needed to derive the login block
  keys. The plugin README says the personal password is what keeps the drive "secret from
  SSO Administrators". [V `SSO` README.md]
- With the extra password the account is end-to-end encrypted again, and unrecoverable
  again.
- For SSO and invited users the username and public key are stored in a server-side user
  directory. [V common-login.js:531-533; `DOC` admin_guide/admin_panel.rst:158-166]
- Not supported: managing SSO users, mapping IdP groups to teams, sharing with an SSO
  user who has not logged in yet. [V `SSO` README.md "Features not supported"]

### 3.11 Recovery

There is none. "Administrators of a CryptPad instance cannot recover or reset user
passwords." The only workaround needs a still-logged-in session: export the drive's keys
and restore them into a new account. [V `DOC` FAQ.rst:41-51; user_guide/user_account.rst:4, 75-76]

The 2023 proposal is social secret sharing: split the key of a small recovery document
among contacts with a threshold of 3. It is a design note, not a feature.
[V `BP` prototypes/secretsharing.md] Guests are worse off: a guest's drive is a pad whose
only key sits in the browser's `localStorage`, so clearing site data loses every
document that was not bookmarked. [V `CP` www/common/outer/local-store.js:36-48, 154-160]

---

## 4. Files and apps

### 4.1 Encrypted uploads

File format [V `CP` www/file/file-crypto.js:12-64, 161-220]:

```
2 bytes   big-endian length L of the metadata box (max 65535)
L bytes   secretbox( JSON metadata, nonce = 0, key )          metadata: {name, type, thumbnail?, owners?}
then      secretbox( chunk_i, nonce = i + 1, key )            chunk_i = 128 KiB of plaintext -> 131088 bytes
```

The nonce is a 24-byte big-endian counter; the key is unique per file, so counters never
repeat. Size on the server is the plaintext size plus 16 bytes per chunk plus the
metadata box, so sizes leak almost exactly.

Upload flow [V `CP` www/common/outer/upload.js:18-167; `SRV` storage/commands/upload.js:12-56]:

1. The client derives a fresh blob id and key (1.3), checks the id is unused, and computes
   the encrypted size.
2. `UPLOAD_STATUS` (signed RPC): the server checks the declared size against the upload
   limit (20 MB default, a higher "premium" limit is configurable) and the account's
   remaining quota.
3. Chunks go by HTTP POST to `/upload-blob/<2 hex>/<id>` as base64 in JSON, each with a
   signature over a rolling server cookie. (HTTP upload replaced websocket chunks in
   2025.6.0.) [V `CP` CHANGELOG.md:566]
4. `UPLOAD_COMPLETE` or `OWNED_UPLOAD_COMPLETE` moves the staged file to
   `blob/<2 hex>/<id>` and records the owner.

Limits and weaknesses:

- The browser holds the whole plaintext and the whole ciphertext in memory.
  [V upload.js:170, 82-87, 112-113] Uploads are for documents and images, not for large
  media. Guests cannot upload at all. [V `DOC` user_guide/user_account.rst:19-25]
- There is no streaming playback. `media-tag` uses HTTP Range requests only to read the
  metadata box first, then downloads the whole blob if it is under the user's automatic
  download limit. [V `CP` www/common/media-tag.js:420-433, 787]
- [I] The format has no final-chunk marker and no total length inside the authenticated
  data. The decrypt loop stops when the bytes run out. A server could therefore drop
  trailing chunks, and the client would accept a shorter file as complete. I found no
  advisory about this; it is my reading of file-crypto.js:111-150. The standard fix is a
  STREAM-style last-chunk flag.

### 4.2 Quotas without reading content

- The unit of accounting is the public key (account or team), not a person.
- Quota use = sum of on-disk sizes of the channels and blobs in that key's pin list,
  including history. Default limit 50 MB; per-key overrides and named plans come from the
  admin panel or from an external accounts service (how cryptpad.fr sells plans).
  [V `SRV` common/core.js:14; `SRV` common/env.js:191-197; `SRV` storage/commands/quota.js:158-265;
  `DOC` admin_guide/admin_panel.rst:168-190]
- A shared folder is pinned by every member, so it counts against all of them.
  [V `DOC` user_guide/share_and_access.rst:118-120]
- Unpinned documents are deleted after 90 days of inactivity. Idle accounts can be
  expired too: the example configuration leaves that off unless `accountRetentionTime` is
  set, while the admin guide lists 365 days as the default. The two sources disagree.
  [V `SRV` config/config.example.js:91-124; `DOC` admin_guide/installation.rst:126-130]

### 4.3 media-tag and thumbnails

- `<media-tag src="/blob/xx/<id>" data-crypto-key="cryptpad:<key>">` is a custom element.
  The script fetches the blob, decrypts it and renders by MIME type: images, audio, video,
  PDF (pdf.js), plain text, or a download button. The allow-list of types is fixed.
  [V `CP` www/common/media-tag.js:36-75]
- Markdown-based apps block remote images and other remote content "to prevent potential
  tracking"; images must be media-tags from the drive. [V `DOC` user_guide/security.rst:94-103]
  This is the same guarantee Kin wants for mail (requirement R4).
- Thumbnails are made in the browser (canvas for images, pdf.js for PDFs, html2canvas for
  pads). For files the thumbnail travels inside the encrypted metadata box; for pads it
  is kept in local browser storage. The feature is off by default for performance.
  [V `CP` www/common/common-thumbnail.js:41-46, 151-174, 227-245, 301;
  file-crypto.js:167-172; `DOC` user_guide/user_account.rst:191] CryptPad notes that a
  destroyed image's thumbnail can survive in a folder's history.
  [V `BP` thumbnails_of_destroyed_documents.md]

### 4.4 Office editors in the browser

- Sheet, Document and Presentation load the Euro-Office (formerly OnlyOffice) web editors
  inside the sandbox and feed them from CryptPad channels (2.6). There is no document
  server. [V `CP` www/common/onlyoffice/README.md; inner.js]
- Conversion between office formats and the editor's internal binary format runs in the
  browser with `x2t`, OnlyOffice's C++ converter compiled to WebAssembly with Emscripten.
  [V `X2T` README.md] The editors plus converter are large: OnlyOffice 8.3 needed about
  830 MB of extra disk on the server. [V `CP` CHANGELOG.md:654]
- The office frames get a weaker Content-Security-Policy (`'unsafe-eval'` and
  `'unsafe-inline'` for scripts), which is why office documents cannot be embedded in
  other sites. [V `SRV` http-server/defaults.js:47-53; `SRV` http-server/headers.js:8-13;
  `DOC` admin_guide/admin_panel.rst:123-128]
- Several editor versions stay installed side by side because old documents open with the
  version that last checkpointed them, and upgrades are one-way.
  [V `DOC` admin_guide/installation.rst:256-265; `CP` CHANGELOG.md:685]

### 4.5 Forms

A form is a pad (the questions) plus a separate response channel
[V `BP` whitepaper chapters/pads.tex:138-181; `CP` src/common/common-hash.js:651-670;
`CP` src/worker/components/form.js:31-100]:

| Role | Holds | Can |
|---|---|---|
| Author | edit seed | edit questions; derive the response key pair; read responses |
| Participant | view seed | read questions; sign a response with the view-derived signing key; encrypt it to the form's public key; cannot read other responses |
| Auditor | view seed plus the response private key (in the link's `auditor=` segment) | read responses; cannot edit questions |

Responses use the mailbox sealing (3.6). An anonymous response is sent with a throwaway
key; a participant can later replace it by proving knowledge of that key. Respondents may
delete their own line. [V form.js:11-29, 71-97; `SRV` storage/channel-manager.js:390-426]
File upload in forms is a long-standing open request because guests have no quota.
[V issue 790; `BP` document/user-stories/delegated-upload-quotas.md]

[I] The response private key is derived by taking the first 32 characters of a base64
string as key bytes (common-hash.js:656), which gives 192 bits of entropy rather than
256. Harmless in practice, and a good example of why ad hoc derivations should be
replaced by one labelled KDF.

### 4.6 The other apps

| App | Editor library | Data in ChainPad |
|---|---|---|
| Rich text | CKEditor 4 (end-of-life) with a DOM-to-JSON serialiser and DiffDOM | JSON of the DOM |
| Code / Markdown | CodeMirror 5; previews with marked, mermaid, markmap, MathJax, Asciidoctor | text plus metadata |
| Slides | Markdown rendered as slides | text |
| Kanban | jKanban (modified) | JSON |
| Whiteboard | fabric.js | JSON of the canvas |
| Diagram | draw.io 29 | the draw.io XML converted to JSON |
| Calendar | TUI Calendar, ical.js for .ics import and export | one listmap document per calendar |
| Form | own code | JSON plus response channel |

[V `CP` package.json dependencies; `CP` www/lib listing; www/pad/inner.js:31, 53;
www/whiteboard/inner.js:22; www/kanban/inner.js:22; www/calendar/inner.js:21;
www/diagram/util.js:117-119]
Calendars support recurrence and reminders and are shared like any pad; there is no
CalDAV, CardDAV or WebDAV anywhere in the code. [V grep; `DOC` user_guide/collaboration.rst:42-110]
There is no mail, no contacts app in the address-book sense, and no tasks app (the old
"todo" and "poll" apps are hidden). [V `CP` www/common/application_config_internal.js]

An "Integration API" (2025.3.0) lets another platform embed a CryptPad editor for a
document that the platform stores. The host supplies the file and a session key, and
"needs to store a session key and make it available to all users". That script is MIT
licensed. [V `CP` www/cryptpad-api.js:1-14; `CP` CHANGELOG.md:696] In that mode the host
platform holds the document in the clear [I].

---

## 5. Sharing mechanics, compared with a Google-Drive-style model

### 5.1 What exists

| Mechanism | How it works | Who enforces |
|---|---|---|
| Link | Copy an edit, view, present or embed link; optionally add a pad password | Cryptography (possession of the seed) |
| Share with contacts | The same link, sent as a `SHARE_PAD` mailbox message; the password travels with it so the recipient is never asked | Cryptography plus the mailbox |
| Share with a team | A member adds the pad to the team drive; all members get the view or edit link by role | Cryptography |
| Shared folder | A document that contains its children's links (3.4) | Cryptography |
| Access list | Allowed public keys in metadata | The server |
| Owners | Public keys in metadata; may destroy, set password, manage lists | The server |
| Request edit rights | A viewer sends `REQUEST_PAD_ACCESS` to the owner's mailbox, whose address is stored encrypted in the pad metadata | Owner's client |

[V `DOC` user_guide/share_and_access.rst; `DOC` user_guide/security.rst:35-46;
`CP` src/worker/components/mailbox-handlers.js:261-388]

### 5.2 Against what a Drive-style product needs

| Need | Google-Drive-style | CryptPad | Gap |
|---|---|---|---|
| Share with a named person | ACL entry for an identity | Send them the key; optionally also add their key to the access list | Works; identity is a public key, names are not unique |
| Roles | viewer, commenter, editor, owner | view, edit, owner. Comment-only access was a long-standing request (issue 681, closed January 2026; I did not check how it was resolved) | Edit is all-or-nothing; no per-user write right |
| See who has access | Yes | No. Only the access list and owners are visible. Link holders are unknown | Stated in CryptPad's own user stories |
| Remove one person | Delete the ACL entry | Not possible for someone who holds a key. Options below | Fundamental |
| Link sharing on/off, link expiry | Switch | Password change breaks old links; expiry only for the whole pad, set at creation | |
| Share with a group, track group changes | Group ACL | Team drive; keys are static | No re-keying on membership change |
| Transfer ownership | Yes | Two-step owner add, then self-removal | Works |
| Prevent re-sharing | Policy | Impossible: any key holder can pass the key on | CryptPad lists "traitor tracing" as a long-term idea |
| Audit log of access | Yes | None (session ids and server timestamps per patch only) | |
| Search shared content | Yes | Titles only, client-side | |
| Notify by email | Yes | No email at all (issue 1047 open); in-app notifications only | Server does not know addresses |

### 5.3 Revocation: what is and is not possible

Once someone has the symmetric key, they can decrypt everything they can fetch.
CryptPad's own summary of the options and their costs [V `BP` prototypes/revocation.md:29-58]:

1. **Copy and destroy.** Make a new document and destroy the old one. All links break and
   history is lost.
2. **Change the password.** The client reads the current content, creates a **new
   channel** derived from the same seed and the new password, copies owners, access list
   and expiry, and destroys the old channel. History and snapshots are lost. Contacts who
   received the pad through CryptPad must be given the new password out of band. Safe
   links, which name the channel, break. [V `CP` www/common/cryptpad-common.js:1411-1605]
3. **Access list.** The server stops serving the channel to anyone not listed. Removed
   users keep what they already downloaded and their key; the protection lasts as long as
   the server is honest and uncompromised. Guests cannot be listed. Teams on the list are
   not re-keyed when a member leaves.
4. **Remove from team.** Roster entry removed and a `KICKED_FROM_TEAM` message sent; the
   removed client forgets the keys. Nothing is re-encrypted (3.5).

There is no key rotation anywhere: not for documents, teams, mailboxes or accounts. The
2023 proposal would add per-access capability keys, moderator roles, a signed
hash-linked "moderators log" of ADD / REMOVE / ROTATE events, and key delivery through
per-document mailboxes. Its prototype branch has not moved since April 2023.
[V `BP` prototypes/revocation.md; `CP` branch `revocation`]

### 5.4 UX consequences worth learning from

- **Links are keys, and users paste links everywhere.** CryptPad had to invent safe links
  and warn about history sync, screenshots and screen sharing (1.2).
- **"Owner" is optional and separate from "creator".** A document created without owners
  can never be deleted on demand (3.7).
- **Passwords are remembered when sharing inside CryptPad** and required when sharing by
  link, so the same pad behaves differently for different recipients.
- **Two words for deletion.** "Remove" from a drive just forgets the link; "destroy"
  deletes for everyone. CryptPad proposes renaming. [V revocation.md:892-903]
- **Storage is charged to whoever pins**, so a shared folder costs every member.
- **No account means no persistence.** Guests lose pads after 90 days of inactivity and
  have no upload.

---

## 6. The browser trust problem

### 6.1 The sandbox: two origins

Every app page is split [V `DOC` dev_guide/general.rst:4-33;
`DOC` dev_guide/client/architecture.rst]:

- **Outer**: the top-level page on the main origin. No visible UI. Holds document keys,
  talks to the worker, performs encryption and decryption.
- **Worker**: a SharedWorker on the main origin. Holds the account (drive, long-term
  keys, team keys), the single WebSocket, and background sync for all tabs.
- **Inner**: a full-window iframe on a second origin (the "sandbox" domain). Renders the
  whole UI and runs the third-party editors. It receives only the decrypted content of
  the current document and public profile data, by `postMessage`. "It is in fact
  impossible to recover the keys of the current document from the inner iframe."
- **Secure iframe**: a second sandboxed iframe that shows the Share, Access and Properties
  dialogs and the file picker, which must display links and passwords. The two iframes
  cannot reach each other.

Headers [V `SRV` http-server/defaults.js:7-63]: `default-src 'self' <main>`;
`script-src 'self' resource: <main>` (no inline script, no eval, except office frames);
`frame-src 'self' blob: <sandbox>`; `connect-src` limited to the two origins and the
websocket; `img-src 'self' data: blob: <main>`; `frame-ancestors` restricted unless
embedding is enabled; plus `Cross-Origin-Embedder-Policy: require-corp`,
`X-Content-Type-Options: nosniff`, `Referrer-Policy: same-origin`.

What it buys: script injection in the UI or in an editor library cannot read keys and
cannot call out to other hosts. Two reported bugs were contained this way: the 2024.12.0
link-bouncer XSS ran in the sandbox origin, and the 2026 sanitizer bypass
(CVE-2026-26028) was "blocked by our content security policy".
[V `BLOG` posts/2024.12.0-security-issues.md, posts/2026.2-security-issues.md]

What it costs: two domains or subdomains and one certificate covering both; a mandatory
reverse-proxy setup; "CryptPad cannot run in a subfolder"; a 51-test self-diagnosis page
(`/checkup/`) because misconfiguration is common. [V `DOC` admin_guide/installation.rst:282-321;
`CP` www/checkup/main.js]

### 6.2 What an actively malicious server could do

CryptPad's position is explicit. "The users must consequently trust the server to provide
the correct application since no security guarantees can be established otherwise. We
therefore assume that the server is 'honest-but-curious'." [V `BP` document/threatmodel.md:12-19]
The user guide lists, as things you must trust the instance for: to "run the same code as
the one published on GitHub", to "not block your network messages", and to follow its
policies. [V `DOC` user_guide/security.rst:9-23] The security policy tells reporters to
score the service provider as a passive adversary. [V `WEB` security.md "Attack vector"]
The readme calls a modified client "an active attack". [V `CP` readme.md "Privacy / Security"]

Concretely, a server that deviates could:

1. **Serve modified JavaScript** to everyone or to chosen users and collect keys or
   plaintext. Nothing pins or signs the client. [V 6.3]
2. **Withhold, reorder, replay or roll back messages.** Clients take the longest chain
   they are shown; nothing detects a rollback to an older checkpoint or two users being
   shown different histories. [I from 2.1 and 1.5]
3. **Forge history together with any reader**, because clients do not check write
   signatures on history (1.5).
4. **Ignore access lists, ownership, expiry and deletion**, all of which it enforces alone.
5. **Swap public keys in transit between users** when they become contacts, since
   profiles are unsigned. CryptPad notes that profile spoofing "requires an active
   server-side attacker". [V `BP` review/agility.md:255-258, 285]
6. **Test password guesses offline** against the login block store (3.2) and bypass 2FA,
   which it implements itself (3.9).
7. **Truncate files** at chunk boundaries (4.1) [I].
8. For SSO accounts without a CryptPad password, **derive the account keys** (3.10).

Passive capabilities (logging IPs, linking channels per session, reading pin lists and
sizes) are within the stated threat model and covered in 1.4. CryptPad's user stories
name them plainly: "Police informant: see who edited a document over its history";
countermeasure: "we cannot protect metadata ... use Tor".
[V `BP` document/user-stories/police-informant.md]

### 6.3 Integrity mechanisms

- A 2018 experiment signed a manifest of Subresource Integrity hashes for all scripts.
  [V `BLOG` posts/Signing-CryptPad.md] It is not in the current tree: no `integrity=`
  attributes, no signed manifest, no pinning service worker. [V grep of `CP` at HEAD]
- The blueprints list three options as a long-term item, "Reduce trust on server":
  a client distributed through another channel (app store, extension), trust on first
  use with update prompts, and signed code. None is implemented.
  [V `BP` document/recommendations/reduce_trust_on_server.md]
- Certificate Transparency and HSTS are mentioned as partial help against DNS-level
  attacks. [V `BP` document/user-stories/malicious-js-dns-variant.md]

---

## 7. Admin and organisation features

### 7.1 What an operator has

Admin panel [V `DOC` admin_guide/admin_panel.rst; `SRV` core/commands/admin.js:656-727;
`SRV` common/admin-decrees.js:180-431]:

- **Instance**: name, description, logo, accent colour, enabled apps, home-page notice.
  Settings are stored as an append-only log of "decrees".
- **Accounts**: close registration; single-use invitation links; a "user directory" that
  records name and public key for invited and SSO users only; mandatory 2FA; add or
  remove administrators by public key.
- **Storage**: default quota; custom quota per public key; upload size limits; retention
  times for inactive documents, archives and idle accounts.
- **Database tools by identifier**: given an account public key, a report with first and
  last pin activity, online status, plan, quota, usage and the pin list; given a document
  id or URL, a report with size, metadata and metadata history, created and last
  modified times, open status. Both can be **archived** (with a reason) and **restored**.
- **Broadcast**: maintenance notice, survey link, custom message to all users.
- **Support**: an encrypted help-desk. Users open tickets that include account
  identifiers, public keys, quota and browser details. A support team shares a key pair
  that can be rotated when the team changes. Staff can answer as "The Support Team".
  [V `DOC` admin_guide/help-desk.rst; `DOC` user_guide/support.rst]
- **Monitoring**: connections, open channels, registered users, disk usage, per-command
  timing; optional telemetry to the developers.

### 7.2 Moderation when the operator cannot read

Moderation is by identifier. A user or third party reports a link or a document id (the
support form has a "Report abuse" category); the operator archives the document or the
account. A reported share link contains the key, so the operator can read that one
document [I]. Without a report the operator sees only sizes and timing. Accounts are hard to ban: an
account is a public key, registration needs no email, and usernames are not unique.
[V `DOC` admin_guide/admin_panel.rst:197-250; `DOC` user_guide/support.rst:36-41]

### 7.3 Anything resembling compliance access

Nothing by design. The nearest things:

- `logIP`: "Depending on where your instance is hosted, you may be required to log IP
  addresses of the users who make a change to a document." It logs, per new session, the
  connection id, the user's public key and the IP. Metadata only.
  [V `SRV` config/config.example.js:56-65; `SRV` core/index.js:407-409]
- Reports and archive/restore by identifier (7.1).
- SSO without a CryptPad password, where the operator can derive account keys (3.10).
  This is not presented as a compliance feature.
- The Integration API, where the embedding platform holds documents in the clear (4.6).
- A user story acknowledges the tension: access timestamps should be "changeable on a
  per-instance basis, so that, e.g., companies deploying CryptPad can prioritize
  accountability over anonymity". Marked not done.
  [V `BP` document/user-stories/access-history-2.md]

### 7.4 What an organisation cannot do

- Reset a password or recover a departed or forgetful employee's data.
- Read, export, place on legal hold, scan (antivirus, data-loss prevention) or index any
  content.
- See who has access to a document, or stop a key holder from re-sharing it.
- Remove a person's access to documents they hold keys for, short of destroying the
  documents.
- Take over ownership of a leaver's documents (owner keys live in the leaver's drive).
- Provision or de-provision from a directory, or map directory groups to teams.
- Send email notifications.
- Run server-side search.

---

## 8. Deployment

### 8.1 Requirements

- Two domains or subdomains (main and sandbox), one TLS certificate for both; cannot run
  in a subfolder. [V `DOC` admin_guide/installation.rst:9-12, 282-321]
- Recommended minimum: Debian 12, 2 GB RAM, 2 CPUs, 20 GB disk; Node.js LTS; Nginx
  recommended in front. [V installation.rst:14-46, 309-331]
- The built-in web server is described as fine "for small to midsize instances (up to
  3000 concurrent users)"; beyond that Nginx should serve static files. The advanced
  Nginx example is a 21 KB file. [V installation.rst:312-328; `CP` docs/]
- A random `loginSalt` should be set before the first account and can never change.
- Office editors are a separate, licence-gated install step (`install-office.sh`).

### 8.2 Docker and Kubernetes

An official image exists since 5.4.0 (July 2023), for amd64 and arm64, though the docs
say "we still prefer the recommended installation method". The image is Node on
Debian-slim, runs as uid 4001, with a read-only root filesystem in the compose file and
volumes for `blob`, `block`, `data`, `datastore`, `customize`, `config` and the office
editors. The entry point runs `npm run build` at every start and can download the office
editors when an environment variable accepts their licence. The compose file sets the
open-file limit to 1,000,000. A Helm chart is maintained and was updated for the new
server on 2026-11-16. [V `CP` Dockerfile, docker-compose.yml, docker-entrypoint.sh,
readme.md; `DOC` installation.rst:177-241; `HELM` commit log] An open issue reports the
2026.2.2 image crashing on start. [V issue 2266 in the fetched list]

### 8.3 Storage layout (no database)

[V `SRV` common/constants.js:20-33; `SRV` storage/storage/file.js:53-93;
`SRV` storage/storage/blob.js:36-56, 124-126; `SRV` storage/pin-manager.js:142-144;
`DOC` admin_guide/maintenance.rst:18-59]

| Path | Content |
|---|---|
| `datastore/<xx>/<channel>.ndjson` (+ `.metadata.ndjson`, `.offset`, `.placeholder`, `.linked`) | one append-only file per document |
| `blob/<xx>/<id>` (+ `.metadata.ndjson`), `blob/<xxx>/<owner key>/<xx>/<id>` | encrypted files; ownership proofs |
| `data/blobstage/` | uploads in progress |
| `block/<xx>/<public key>` | login blocks |
| `data/pins/<xx>/<public key>.ndjson` | pin logs |
| `data/archive/` | soft-deleted data awaiting eviction |
| `data/tasks/` | scheduled expirations |
| `data/decrees/decree.ndjson` | admin settings log |
| `data/logs/` | server logs |

Backup is copying these directories; the docs note the copy "will make metadata
available (e.g. file creation/modification dates)". Repair of a corrupted document is
done by deleting lines from its file by hand. [V maintenance.rst:59-72]

### 8.4 Scaling limits

- Until 2026.10 one Node process (plus worker subprocesses) owned all channels. In late
  2025 "we have reached a ceiling for the single-node architecture"; in early 2026 the
  flagship was unusable at peak. [V `BLOG` posts/status-2025-11.md, posts/status-2026-03.md,
  posts/CryptPad-Funding-Status-2026.md]
- Hot spots were signature verification in JavaScript (a native libsodium plugin was added
  in 2024 and is now the default) and scanning document files to rebuild the checkpoint
  and hash-offset index (`COMPUTE_INDEX`). [V `DOC` installation.rst:480-502;
  `CP` CHANGELOG.md:163; issue 1310]
- The new server splits roles: **front** nodes terminate WebSockets, **core** nodes route
  and validate, **storage** nodes own a share of the files; nodes talk over internal
  WebSockets authenticated with a shared key; channels map to storage nodes by id. It is
  still file-based. [V `SRV` README.md; `SRV` config/infra.example.js; `SRV` index.js:139-146]
- Scale of the flagship in January 2026: more than 10,000 registrations in the month,
  3 million pad opens from 367,000 IP addresses. [V `BLOG` posts/CryptPad-Funding-Status-2026.md]

### 8.5 Upgrade experience

Quarterly releases. The procedure is `git fetch` the tag, `npm ci`,
`npm run install:components`, re-run the office installer, restart, then visit
`/checkup/`. Administrators must read the notes of every release they skip. 2026.10.0 was
a heavy one: reverse-proxy changes (one port instead of two), configuration split into
`config.js` and `infra.js`, plugin upgrades in lock-step (SSO 1.0.0); it shipped late and
was followed within weeks by 2026.10.1 with a high-severity security fix.
[V `CP` CHANGELOG.md:7-45, 132-165; `BLOG` posts/status-2026-autumn.md]
Security fixes are not listed in release notes and are disclosed 90 days later, so
operators must upgrade without knowing what was fixed. [V `WEB` security.md]

---

## 9. Licence, funding and health

### 9.1 Licences

| Component | Licence | Note |
|---|---|---|
| cryptpad (client, apps, scripts) | AGPL-3.0-or-later | REUSE-annotated [V `CP` LICENSE, REUSE.toml] |
| cryptpad-server | AGPL-3.0-or-later | [V `SRV` package.json] |
| chainpad-crypto, chainpad-listmap, sso plugin, helm chart | AGPL-3.0 | [V package.json / LICENSE files] |
| chainpad, chainpad-netflux, netflux-websocket | **LGPL-2.1** | ChainPad was AGPL up to 5.2.7 [V `CHP` readme.md:11] |
| `www/cryptpad-api.js` (Integration API loader) | MIT | [V SPDX header] |
| Euro-Office / OnlyOffice editors, x2t-wasm | AGPL-3.0 (upstream) | Installed separately, licence must be accepted [V `CP` docker-compose.yml:16-20; `X2T` README.md] |
| Documentation | CC BY 4.0 | [V `DOC` LICENSE] |
| Blueprints site and white paper | no licence file in the repository | Cite and paraphrase only |

"If you wish to use this technology in a proprietary product, please contact
sales@cryptpad.org": XWiki sells exceptions, so it holds or licenses the copyrights.
[V `CP` readme.md "License"]

### 9.2 What Kin (Apache-2.0) can and cannot take

Ideas, algorithms and protocol designs are not covered by copyright; code, comments,
test vectors and documentation text are. Work from this report and public
specifications, not by porting their functions.

**Safe as ideas** (generic or long published elsewhere): capability secrets in URL
fragments; encrypt-then-sign with a server-held verification key; append-only encrypted
log with periodic snapshots; a sealed, sender-hiding inbox; a signed membership log with
client-checked role rules; a second origin for untrusted rendering; quota by ciphertext
size; chunked authenticated file encryption; a password-derived wrapper around random
long-term keys.

**Flagged: cannot be reused as an idea alone.**

1. **Wire or URL compatibility with CryptPad** (opening CryptPad links, reading its
   channels, speaking Netflux to its server). The exact byte offsets, framing and quirks
   are specified only by the AGPL and LGPL source; the white paper is incomplete and
   differs from the code in places (appendix A). Compatibility would mean implementing
   from their code. Recommendation: none. If migration from CryptPad is ever wanted,
   import the files produced by CryptPad's own "Download my CryptDrive" export, which
   involves no protocol.
2. **Office editors without a document server.** This needs the AGPL editors themselves
   plus a shim that imitates the editors' private, undocumented server protocol (locks,
   change messages, save flow). CryptPad's shim is about 175 KB of AGPL JavaScript that
   tracks editor internals release by release, and it has a history of document
   corruption (2.6). Writing an equivalent without reading theirs is not realistic, and
   bundling the editors puts AGPL components into the Kin image. Recommendation: keep
   office-format editing out of the core; if wanted later, make it a separately licensed
   optional component, or use a permissively or MPL-licensed engine. Which engine is a
   question for another study [not researched here].
3. **x2t in WebAssembly for conversion.** Same licence position as the editors.
4. **A Rust port of ChainPad** would be a derivative of an LGPL library. Not wanted
   anyway (section 10.3).
5. **Names**: "CryptPad" and "CryptDrive" are theirs; their instance directory even
   forbids look-alike domains. [V `DOC` admin_guide/admin_panel.rst:343]

Using `cryptpad-api.js` to embed an external CryptPad instance as an editor would be
licence-clean on the embedding side, but the instance remains AGPL software that someone
must run and offer source for, and the host then holds the documents in the clear.

### 9.3 Funding and governance

CryptPad is a product team inside XWiki SAS (Paris), not a foundation. Roadmap and
releases are decided by that team. [V `CP` readme.md "Team"; `BP` whitepaper introduction]

Budget, from the project's own annual post [V `BLOG` posts/CryptPad-Funding-Status-2026.md]:

| Year | Revenue | Costs | Staff (FTE) | Recurring client revenue |
|---|---|---|---|---|
| 2023 | EUR 615k | EUR 628k | 6.4 | 11.5% |
| 2024 | EUR 644k | EUR 582k | 7.2 | 17% |
| 2025 | EUR 608k | EUR 620k | 8 | 30% |
| 2026 (expected) | EUR 730k | EUR 733k | 9 | 39% |
| 2027 (expected) | EUR 653k | EUR 741k | 9 | 55% (the post projects a EUR 95k shortfall) |

- 2025 sources: research projects EUR 388k (NLnet / NGI, BPI France), cryptpad.fr
  subscriptions EUR 121k (1,540 paying accounts), donations EUR 29k, enterprise and cloud
  EUR 41.5k, French research tax credit EUR 28.5k.
- Stated need: quadruple subscriptions and donations in two to three years. "Tackling Big
  Tech is tough with a budget of 600k and a staff of only 9 people."
- Current grants: NGI0 Commons Fund for the scalable server and for CryptPad Notes (both
  from November 2025); BPI France for the office module and embedding API; the EU "ELFA"
  consortium (with NextGraph and BlockNote), whose CryptPad work starts in mid-2027.
  [V `BLOG` posts/status-2025-11.md, posts/status-2026-autumn.md; nlnet.nl project pages]
- Risk: in 2024 the team signed an open letter because NGI funding had vanished from the
  EU's draft 2025 work programme. [V `BLOG` posts/lettre-ouverte-commission-europeene-ngi.md]

### 9.4 Activity and health in 2025-2026

- Releases: 2025.3.0, 2025.3.1, 2025.6.0, 2025.9.0, 2026.2.0, 2026.2.1, 2026.2.2, 2026.5.0,
  2026.5.1, 2026.10.0, 2026.10.1. Quarterly cadence with slips: the winter 2025 release
  moved to February 2026 and the summer 2026 release merged into autumn.
  [V `CP` CHANGELOG.md headings; `BLOG` posts/status-2025-11.md, posts/status-2026-09.md]
- Repository on 2026-11-22: 8.1k stars, 880 forks, 316 open issues, 57 open pull
  requests, about 19,000 commits. [V github.com/cryptpad/cryptpad fetched today]
- Team per release: 8 or 9 named team members and 3 to 6 outside contributors.
  [V CHANGELOG contributor lists]
- Usage: cryptpad.fr grew more than 50% in 2025; known installations went from 1,100 to
  2,000; Mexico's education ministry put CryptPad in a high-school programme, which is
  what overloaded the flagship in early 2026. Murena (/e/OS) runs a customised instance.
  [V `BLOG` posts/CryptPad-Funding-Status-2026.md, posts/status-2026-03.md,
  posts/cryptpad-overview-2025.md]
- People: the lead developer of many years left at the end of 2022; a support and
  community engineer left in early 2026 (French-language support was dropped); the
  project lead leaves in November 2026. [V `BLOG` posts/stepping-down.md,
  posts/status-2026-03.md, posts/status-2026-09.md, posts/status-2026-autumn.md]
- External review: a security audit commissioned by Germany's BSI for the openDesk
  project (reported 2026) produced one CVE; "most reported vulnerabilities did not fall
  in the scope of our threat model". Academic attention: the USENIX Security 2026 paper
  uses CryptPad as an instantiation of its framework. [V `BLOG`
  posts/2026.2-security-issues.md, posts/status-2026-09.md] I did not find a published
  full audit report, nor a formal analysis of CryptPad's protocol beyond that appendix.
- Technical debt the team names itself: CKEditor 4 (end-of-life 2023), the icon font from
  2016 (replaced 2025), RequireJS-era modules being bundled since 2025, hard-coded
  cryptography (a crypto-agility branch and a hybrid post-quantum experiment exist; the
  experiment found parts "unbearably slow" in JavaScript).
  [V `BLOG` posts/status-2025-11.md, posts/status-2026-09.md; `CP` CHANGELOG.md:461, 693]

### 9.5 Roadmap as stated

1. CryptPad Notes (BlockNote, Yjs) replacing Rich Text: "the next big feature".
2. ELFA / SuperStack consortium work from mid-2027.
3. UI, UX and mobile improvements; office module and embedding API.
4. Long-standing, unscheduled: revocation and key rotation, contact verification, account
   recovery by social secret sharing, verified client, post-quantum migration, a
   command-line or headless client (a community prototype appeared in September 2026).
   [V `BLOG` posts/status-2026-autumn.md, posts/CryptPad-Funding-Status-2026.md; `BP`;
   issue 939]

---

## 10. Mapping to the Kin design

### 10.1 The structural difference

CryptPad refuses to know who its users are, so every feature had to be built from "a
secret in a URL" and "a public key the server has seen". Kin starts with Kith: named
identities (`did:kith`), devices that each hold a signing key and an X25519 exchange key,
group membership decided by Cedar, and a vault of ratcheted group keys sealed to devices.
That changes the default answer to almost every question:

| Question | CryptPad | Kin with Kith |
|---|---|---|
| How does a person get read access? | Receives the document seed | A member's device seals the group's temporal key to each of the person's devices |
| How does the server check a write? | One shared signing key per document | The author's device key, checked against the key event log and a Cedar decision |
| How is access removed? | It is not | Policy change, then a new lineage sealed to the remaining members |
| Where do capability URLs belong? | Everywhere | Public links only |
| What if a password is forgotten? | Data is gone | Another device, the manage policy or a recovery signer re-enrols; keys are re-sealed |
| What does the server know? | Public keys, channels, sizes, timing | Also principals, groups and policies. Kin does not share CryptPad's anonymity goal; say so plainly |

Kith facts used below come from the spec (06-vault.md, 01-identity.md) and from
`kith-core/src/vault.rs:132-235`, read in this session: a `GroupKeyring` has a `lineage`,
a `revision` and a skip ratchet; `encrypt` produces an `Envelope {group, lineage,
revision, nonce, ct}` under the current revision's key with ChaCha20-Poly1305 and a
random nonce; `share_with` seals the temporal key to every active device with an exchange
key; `rekey` starts a new lineage.

### 10.2 Idea-by-idea mapping

| # | CryptPad idea | Verdict | In Kin |
|---|---|---|---|
| 1 | Document = opaque append-only log; server validates writers by signature | **Adopt** | Each update is a Kith envelope plus a signature by the author's device key over (document id, lineage, revision, predecessor hashes, ciphertext hash). The server checks the signature, that the device is active in the author's log, and Cedar `mayModifyContent`. Clients verify the same signature on everything, history included |
| 2 | Read key and write key are different capabilities | **Adopt, strengthen** | Read = holding the temporal key. Write = a per-device signature plus policy. This gives per-user write revocation and authorship, which a shared signing key cannot |
| 3 | Capability URL in the fragment, with view, edit and password variants | **Adopt for public links only** | See 10.4 |
| 4 | Safe links: keep keys out of the address bar | **Adopt** | After a link is opened, replace the URL with a keyless form and keep the secret in origin storage |
| 5 | Checkpoints that the server can recognise without reading | **Adapt** | Encrypted CRDT snapshots in object storage, flagged in plaintext metadata with the update range they cover. The server serves "latest snapshot plus tail". Never reset the CRDT at a snapshot (2.7) |
| 6 | The account is one more encrypted document behind a small login block | **Replace** | Kith's key event log is the account; there is no password-derived root. Where a password is offered, it unlocks one software device, behind a memory-hard KDF or a PAKE, and is never the only signer |
| 7 | Drive = a document of links; shared folder = a document of child links with edit links under a second key | **Adapt** | A folder is a keyring; a child's keyring is sealed to the parent's. Rights follow JMAP `shareWith` on the directory, evaluated by Cedar. Names are encrypted per node, so the server can list and page a folder without one giant document |
| 8 | Team roster: signed command log, roles enforced by every client, periodic checkpoint | **Adopt** | Kith groups. Membership changes must be signed, hash-linked events that clients verify before they seal keys to a new member. Otherwise the server can add itself to a group |
| 9 | Team = a key pair the server cannot tell from a user | **Drop** | Groups are first-class principals. Kin wants directory sync, group ACLs and audit |
| 10 | Mailbox: sealed, sender-hiding, append-only inbox for shares and notifications | **Split** | Key delivery is the vault's sealed envelopes, stored per device. Notification is JMAP `ShareNotification` (or ordinary mail for external recipients). Keep the pattern itself for anonymous inbound: forms, file requests, abuse reports, and mail sealed to the recipient on arrival |
| 11 | Owners as public keys in metadata; server-enforced destroy and trim | **Simplify** | Every object has an owning account. Destroy, trim and share are Cedar actions. No optional ownership |
| 12 | Access list enforced by the server on top of key possession | **Adopt as the default** | Every fetch is authenticated and authorised. A key is necessary and never sufficient |
| 13 | Quota by pinned ciphertext, per public key | **Adapt** | Sum of ciphertext bytes per account in Postgres, history included and shown to the user. A shared item is charged once, to its owner |
| 14 | Expiring documents and view-once links | **Adopt** | Expiry is server-enforced policy on the object or on the link. View-once must be enforced by the server (counter on the link grant), which CryptPad never did |
| 15 | Two-origin sandbox, strict CSP, keys in a worker | **Adopt** | Keys and network in the Rust/WASM core on the main origin; mail HTML, previews and third-party app views in a sandboxed second origin with `default-src 'none'`-style CSP. This is also how "no remote content without consent" (R4) becomes an enforced guarantee |
| 16 | Remote content blocked in rendered Markdown; images only via encrypted media elements | **Adopt** | Same rule for mail and notes |
| 17 | Forms: participants write, auditors read, authors edit | **Adopt later** | Responses sealed to a results keyring; "auditor" is membership of that keyring |
| 18 | Encrypted support desk with a rotatable team key | **Adopt** | The admin group's keyring; rotation is `rekey` |
| 19 | Instance self-check page | **Adopt** | Extends naturally to the DNS and mail checks in R2 |
| 20 | ChainPad | **Do not adopt** | CRDT, see 10.3 |
| 21 | Flat files, one per document | **Do not adopt** | Postgres plus object storage, see 10.5 |
| 22 | Office editors emulating a document server in the browser | **Do not adopt in core** | 9.2 |
| 23 | TOTP as a server-side gate on an encrypted blob | **Do not adopt** | Authentication is by device key (passkeys and hardware keys in Kith); second factors are signers, not gates |
| 24 | SSO by server-held seed | **Do not adopt** | SSO authenticates a session; decryption still needs a device key. If an organisation wants operator access, it gets a visible escrow principal (10.6) |

### 10.3 Realtime documents: CRDT, not ChainPad

The evidence supports replacing ChainPad:

1. ChainPad needs one linear order and a live connection. The owner asks for offline
   editing that merges on reconnect (R16). ChainPad cannot provide it (2.5).
2. Its cost per edit grows with document size, and its history grows by a full copy every
   50 edits (2.5).
3. CryptPad's own new editor uses Yjs, and its office apps left ChainPad years ago (2.6, 2.7).
4. The USENIX 2026 framework reduces an end-to-end encrypted document system to "an
   encrypted asynchronous broadcast channel plus any reconciliation mechanism with strong
   convergence", names CRDTs as meeting that property, and warns that OT convergence
   proofs are fragile. [V paper, sections 2.2 and Appendix D.1]
5. CRDT updates commute and are idempotent, so the server may store and fan them out in
   any order and more than once. That suits queues and server-sent events (R18, R20).
   ChainPad relies on every client receiving messages in the same order over one socket.
   [V `DOC` dev_guide/client/chainpad.rst:17]

What to keep from ChainPad and its surroundings:

- **Hash-linked history.** Each ChainPad patch commits to the state it applies to. Keep the
  property in a form that suits a CRDT: every signed update names the hashes of its
  causal predecessors, giving a Merkle graph of changes. That is the "something like git"
  the owner asked for (R17), it lets a client detect a server that drops or rewrites
  history, and named versions become signed tags on a set of heads. CryptPad's snapshots
  are the same idea with weaker guarantees (2.4).
- **Snapshot plus tail** loading, with the snapshot marker visible to the server.
- **One sender-side queue per document** with acknowledgement, and "settled" state shown
  to the user.

What to change:

- Do not start a new CRDT document at each snapshot. Compact by state, keep identifiers,
  and keep enough tail for clients that were offline.
- Verify snapshots: a snapshot must be signed by an authorised writer and commit to the
  heads it covers, or one editor can replace the document. In CryptPad any editor can
  (2.5, last row).
- Map keys to the vault as epochs [I]: use the keyring **revision** as the epoch that
  advances when someone is added (the newcomer's temporal key starts there, so they
  cannot read earlier updates, which is the "hide history from new members" feature
  CryptPad only proposed) and the **lineage** as the epoch that changes when someone is
  removed. Write a fresh snapshot under the new epoch at each change so newcomers see the
  current document. Sharing with history is then an explicit choice: seal an earlier
  temporal key as well.
- Two details to settle with the Kith vault [I]: (a) `Envelope` carries no author and no
  signature, so the device signature is an outer layer Kin must define; (b) `encrypt`
  uses a random 96-bit nonce under one revision key, so a busy document must either
  advance revisions regularly or derive per-author subkeys with counters. CryptPad avoids
  the question by using 192-bit random nonces with a key that never changes.
- Late updates [I]: an update encrypted under an older epoch and signed by a device that
  is still authorised should be accepted and folded into the next snapshot; one signed by
  a removed device is rejected. CryptPad never had to decide this because it has neither
  offline edits nor removal.

Which CRDT library is the other report's question. From this study only: CryptPad chose
Yjs because BlockNote and ProseMirror bind to it.

### 10.4 Public links

The JMAP file draft has no public-link sharing (noted in `jmap.md`), so this is Kin's to
define, and it is where CryptPad's capability URLs fit.

Sketch [I]:

```
https://<host>/s/<link id>#<secret>
secret   : 256 random bits (CryptPad uses 144)
KDF      : labelled HKDF outputs, one label per purpose (no slicing of one hash)
link key : X25519 key pair derived from the secret; link id = hash of its public key
grant    : the document's temporal key (or one snapshot key) sealed to the link's public key, stored server-side
write    : optional Ed25519 key from the same secret, registered as a "link device" for anonymous editors
policy   : a Cedar entry for the link principal: role, expiry, use count, password required
password : Argon2id over (password, link id), combined with the secret; the server also demands proof before releasing the grant
```

Differences from CryptPad, each answering a weakness found above:

- The link is a **principal with a sealed grant**, not the document's own seed. Revoking it
  deletes the grant and starts a new lineage; members and other links are unaffected and
  the document keeps its identity. In CryptPad the only way is a password change that
  moves the document (5.3).
- Several links per document, each with its own role, expiry and audit trail. CryptPad's
  revocation proposal wants exactly this "one key per access".
- Passwords get a memory-hard KDF and a server-side gate, instead of one SHA-512 (1.3).
- View-once is enforced by the server.
- Edits through a link are attributed to the link, not to nobody.

### 10.5 Postgres and object storage instead of flat files

| CryptPad (files) | Kin (sketch) [I] |
|---|---|
| `<channel>.ndjson`, one line per message | `doc_update(doc_id, seq, author_device, lineage, revision, deps[], ciphertext, sig, received_at)`, append-only |
| First line and `.metadata.ndjson` | `doc` row plus an audit table of policy and key events |
| Checkpoint messages inside the log | Snapshot objects in the bucket, addressed by ciphertext hash; a pointer row with the covered range |
| Index rebuilt by scanning files (`COMPUTE_INDEX`) | Primary key `(doc_id, seq)`; latest-snapshot pointer |
| Trust-on-first-write channel ids chosen by clients | Server-assigned ids at an authorised create; no squatting |
| Pin logs per public key | Usage is a query over rows and objects per account |
| `blob/<xx>/<id>` written through base64 JSON POSTs | Multipart uploads straight to the bucket; chunked AEAD with a final-chunk flag and the length authenticated |
| Login blocks | None; sealed vault envelopes per device |
| Archive directory and eviction scripts | Soft-delete columns, retention jobs |
| Decree log | Settings table with an audit log |
| Internal WebSockets between front, core and storage nodes | `LISTEN/NOTIFY` by default; a queue adapter for larger deployments (R18) |

CryptPad's operational lessons to carry over: verify signatures with a native library
from day one (they needed a plugin); cap message and block sizes and rate-limit sockets
(CVE-2025-51846; `BP` limit_login_block_size.md); show users how much of their quota is
history and give every owner a compaction button (issue 1310).

### 10.6 Sealed by default, with organisation hooks (R14)

CryptPad offers one mode and no hooks. What it teaches is where escrow creeps in
unannounced: SSO accounts whose keys the operator can derive (3.10), and an embedding API
where the host holds the plaintext (4.6). Kin should make the equivalent choices explicit.

Sketch [I]:

- **Sealed (default).** Only member devices hold temporal keys. The hub evaluates Cedar
  but is not a key steward; a member's device does the sealing after verifying the
  signed membership change. (Kith allows the hub as steward. In sealed mode that would
  let the server read everything, so it must be excluded by configuration.)
- **Sealed with escrow.** The organisation enrols a compliance principal with its own
  devices (ideally hardware-backed, possibly a threshold). Organisation policy, signed
  and visible to every client, requires each keyring to be sealed to it as well. It
  appears in every membership list. This gives recovery for leavers, legal hold and
  export, without the server holding keys.
- **Readable.** The same principal's key is given to a server-side agent, which enables
  server-side search, content scanning and compliance logging. Clients show the mode.

The membership log (row 8 in 10.2) is what makes these honest: a client can always see
who can decrypt.

### 10.7 CryptPad's weaknesses to design out

| Weakness | Evidence in CryptPad | Design response |
|---|---|---|
| No recovery | 3.11: administrators cannot reset; proposal unimplemented since 2023 | Several devices per identity; recovery signers in the Kith manage and rotation policies; an optional recovery key to which the user's keyrings are also sealed; escrow in managed organisations |
| Lost keys and lost links | Guests keep everything in `localStorage`; links are the only handle on unowned pads; safe links needed to stop leaks (1.2, 3.11) | Internal shares are grants, not links. Link secrets are stored once and removed from the address bar |
| Everything hangs on one password | scrypt at about 32 MiB, salt empty by default, minimum 8 characters; the block address is an offline guessing oracle (3.1, 3.2) | No password-derived root. Passkeys and hardware-backed device keys first |
| No revocation, no forward secrecy | Static keys; documented caveats (3.5, 5.3) | Lineage change on removal; epochs on join; device revocation through the key event log |
| No authorship | One signing key per document; the server knows only session ids | Per-device signatures on every update |
| Server trusted for integrity | History signatures unchecked by clients; no replay or rollback detection; first-write metadata; file truncation (1.5, 4.1, 6.2) | Clients verify everything; hash-linked updates and signed heads; server-assigned ids; authenticated lengths |
| Unauthenticated code delivery | Honest-but-curious model; no signing (6.2, 6.3) | Signed, versioned client bundles with integrity manifests and release keys published through Kith; native and wrapped clients that verify them; say clearly what the web client alone cannot promise |
| Slow on big documents and big accounts | Whole-document diff and hash per edit; account as one JSON document; five-team limit (2.5) | CRDT with incremental binary updates; rows per object; lazy loading; Rust core |
| History bloat | Full copy every 50 patches; 3.8 GB example (2.5) | State-based snapshots; retention policy; compaction that keeps named versions |
| Metadata exposure | Exact sizes, timing, session-to-channel links, pin lists, owner keys (1.4) | Accept that the server knows principals and policies; hide the rest where cheap: encrypted names, size padding for small objects, configurable IP logging, sender-hiding inbox for anonymous input |
| No server-side search | Titles and tags only, in the browser (3.3) | A client-side index over decrypted content, kept in origin-private storage and optionally synced as an encrypted object; server-side search only in readable mode. For a mail-first product this is a first-release feature, not a later one |
| Mobile | "It doesn't load" is one of the team's own user stories; no native app and none planned; the web-app plan from 2021 has not shipped (issue 332; `DOC` FAQ.rst:158-172) | One Rust core for web (WASM) and native shells; offline-first storage; device keys in platform keystores |
| No offline editing | 2.5 | CRDT plus a local encrypted store and an outbox |
| No notifications outside the app | Issue 1047: no email | Kin is a mail system; push and mail notifications carry no content in sealed mode |
| Ad hoc cryptography | Hash slicing with an overlap; one hash as password KDF; hard-coded library; no upgrade path for old documents (1.3; `BP` review/agility.md) | One labelled KDF; algorithm identifiers in every envelope; HPKE for sealing; re-encryption is a lineage change |
| Fragile office integration | Corruption fixes across three releases (2.6) | Not in core |
| Confusing ownership and deletion | Their own user stories (3.7, 5.4) | One owner per object; one delete with a trash period |
| Organisation features missing | 7.4 | Kith groups, Cedar policies, the escrow principal, audit tables |
| Flat-file operations | Manual line deletion to repair a document; file-descriptor limits; single node until 2026 (8.3, 8.4) | Database constraints, migrations, backups and replicas |

### 10.8 What CryptPad gets right and is easy to lose

- Honest documentation of trust assumptions and known caveats in the user guide.
- No plaintext in server logs or support tickets by construction.
- Guests can use a shared link with no account.
- A history slider by edit, author and session, and version links.
- The sandbox has contained real bugs.
- Backups are safe to hand to a third party because they are ciphertext.

### 10.9 Assumptions made in this section

- That Kin will accept the server knowing principals, group membership and policies.
  CryptPad's deniability goals ("the server cannot say whether a given username is
  registered") are not carried over.
- That "sealed by default; an organisation can opt in to decoding" is the right reading
  of R14, as in the requirements file.
- That in sealed mode the Kith hub is not a key steward.
- The vault mapping in 10.3 is based on reading the spec and `vault.rs`, not on a
  prototype.

---

## Appendix A. Where the white paper and the code disagree

| Topic | White paper (v1.1.0, for CryptPad 5.1.0) | Code today |
|---|---|---|
| Login byte ranges | Login signing seed from bytes 66..97; long-term signing seed from 98..129 [`BP` figures/login_mechanisms.tex:45-55] | Legacy account signing seed is 66..97; login-block signing seed is 98..129 [`CP` www/common/common-login.js:32-52] |
| Password change | "We only need to re-encrypt the access to the encrypted document" [`BP` cryptdrive.tex:37] | Also copies the drive into a new document with a new key [`CP` www/common/cryptpad-common.js:2180-2200] |
| Who checks signatures | "The server ... checks the signature"; validation can be outsourced to the server [`BP` pads.tex:70-75] | Server checks; clients skip the check for history [`CC` crypto.js:136-140] |
| Threat model | "The server ... cannot actively alter, delete or copy data" (an assumption) [`BP` threat_model.tex:5-6] | Nothing enforces it |
| Mailbox layout | `N || c || PK_A` [`BP` mailbox.tex:16] | `nonce || senderPublic || ciphertext` [`CC` crypto.js:443-447] |
| Reconciliation | "Based on OT and directed acyclic graphs" | A hash chain with longest-chain selection; OT only on local pending work [`CHP` ChainPad.js] |
| Server | chainpad-server, single process | cryptpad-server 1.0.x, multi-node |

All rows [V] by reading both sides.

## Appendix B. Adjacent academic work seen while researching

Not about CryptPad's internals, listed for the other reports:

- Knabenhans, Maradni, Troncoso, "End-to-End Encrypted Collaborative Documents", USENIX
  Security 2026. Framework, proofs, and SignalCD on Signal groups; Appendix D models
  CryptPad, Appendix E sketches MLS. [V read]
- Cottone et al., "Acumen: A Platform for Encrypted and Accountable Collaborative
  Editing", OSDI 2026. CRDT-based, verifiable snapshots, hides earlier history from
  invitees. [V abstract page only]
- Li et al., "Data-strophy: When Your Integrity Goes Wild, So Does Your Data!", ePrint
  2026/1994, ACM CCS 2026. Three integrity attacks on Proton Docs and Sheets, two of them
  with an honest server. [V abstract page only] Relevant because CryptPad shares the
  property that integrity rests on the server and on shared keys.

## Appendix C. Sources

Primary, read in this session:

- Source repositories and commits in the table in section 0.
- https://blueprints.cryptpad.org (repository `cryptpad/blueprints`): white paper chapters
  and figures, threat model, 17 recommendations, prototypes (revocation, secret sharing,
  CRDT), cryptographic agility review, user stories.
- https://docs.cryptpad.org (repository `cryptpad/documentation`): user guide (security,
  share and access, user account, collaboration, apps), admin guide (installation, admin
  panel, maintenance, help-desk), developer guide (general, client architecture,
  ChainPad, database), FAQ.
- https://blog.cryptpad.org (repository `cryptpad/blog`): status posts 2025-08 to 2026
  autumn; funding status 2026; 2025 recap; security posts of 2025-06-18 and 2026-06-24;
  "The Most Secure Way To Use CryptPad" (2024-03-14); "Signing CryptPad" (2018-06-15).
- https://cryptpad.org/security/ (repository `cryptpad/website`, security.md, 2026-10-13).
- https://github.com/cryptpad/cryptpad (repository page), issues 332, 939, 1310 and two
  issue-list pages, fetched 2026-11-22.
- https://nlnet.nl/project/CryptPad-Notes/ and https://nlnet.nl/project/Cryptpad-scaling/
- https://www.usenix.org/system/files/usenixsecurity26-knabenhans.pdf and
  https://www.usenix.org/conference/usenixsecurity26/presentation/knabenhans
- https://www.usenix.org/conference/osdi26/presentation/cottone
- https://eprint.iacr.org/2026/1994
- https://raw.githubusercontent.com/dchest/scrypt-async-js/v1.2.0/scrypt-async.js
  (parameter order of the scrypt call)
- Kith: `/Users/carter/Code/kith/spec/06-vault.md`, `/Users/carter/Code/kith/spec/01-identity.md`,
  `/Users/carter/Code/kith/crates/kith-core/src/vault.rs` (read only).

Not done: no instance was installed or exercised; the public roadmap board (a CryptPad
document) was not read; issue coverage is a sample.

