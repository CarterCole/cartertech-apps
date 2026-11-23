# Realtime document collaboration: Wave versus the modern options

Research date: 2026-11-22. Scope: requirement R13 (realtime collaboration, "something like
google wave ... or a better more modern solution"), read together with R14 (sealed by default,
confirmed by the owner today), R16 (offline edits that merge), R17 (version history "like git"),
R15 (manifests), R18 to R21 (fan-out, GraphQL, server-sent events and serverless, hosting
modes), R5 (PDFs and folders) and R7 (Rust, WASM client).

How to read the claims:

- **[V]** verified in this session by reading the primary source (URL or file:line given).
- **[M]** measured in this session; harness and raw output are in Appendix A.
- **[R]** recalled from training data, not re-verified today. Treat as probably right.
- **[I]** my inference or design proposal.

This report continues one that an earlier agent wrote and could not hand over; the workflow
kept that text unchanged at `collab.first-agent.md` in the same folder. Its research and
measurements are kept here. I re-checked the claims the decisions rest on (Appendix A lists
what was re-read) and changed the design where the owner's confirmed decisions or the sibling
reports required it.

**Owner decisions taken as given** (`requirements.md`, "Decisions the owner confirmed",
2026-11-22) [V]:

1. Sealed by default. An organisation can switch on "a visible compliance key or a hosted mode"
   to get server-side search, compliance logging and IMAP.
2. Apache-2.0; AGPL components are out.
3. "JavaScript editor islands are fine: ProseMirror via Tiptap and PDF.js, sandboxed inside the
   Rust/WASM app. Everything else stays Rust/WASM, including the CRDT and sync core (yrs)."

**Sibling reports read** (same folder): `cryptpad.md` (sections 2 and 10 in full), `kith.md`,
`jmap.md`, `client.md`, `conventions.md`, `product.md`; the e2ee agent's unpublished drafts
`scratch-e2ee/part1.md`, `part4.md`, `part5.md` (as of 14:13); the storage agent's drafts
`scratch-storage/part1.md` and `part2.md`; AWS pages the hosting agent saved under
`scratch-hosting/txt/`. Not yet published when I finished (checked at 14:34 and again before
writing the final file): `versioning.md`, `offline.md`, `realtime.md`, `e2ee.md`, `storage.md`,
`hosting.md`, `api.md`, `cloud.md`. Where this report depends on them it says what it assumes.

**What changed from the first draft**

| Change | Why |
|---|---|
| The CRDT is `yrs` everywhere: in the engine worker, on the server and, through a Rust binding Kin writes, inside the editor island. No `yjs` ships | Owner decision 3. No yrs binding for ProseMirror exists [V crates.io search]; `y-prosemirror` 1.3.7 is 2,192 lines of JavaScript to port [M] |
| A collaborative document's FileNode blob is its **open-format rendition** (Markdown for notes); the CRDT state is a vendor property beside it | `product.md` 5.6 makes a note a Markdown file any tool can open; the first draft made the blob a binary CRDT snapshot |
| Keys follow the e2ee draft: a document is a collection ring, shares are sealed to a person's account epoch key, not to each device | `scratch-e2ee/part4.md` 4.3, decisions D5 and D6 |
| Record format follows the house style (fixed-width big-endian fields, suite registry) and carries the full 32-byte chain hash | `conventions.md` 3.4; e2ee draft 5.2. The first draft's 8-byte `seen_hash` let a relay search for two histories with the same truncated hash in about 2^32 work (birthday bound on 64 bits) |
| Modes use the owner's words: sealed, compliance key, hosted. "Ship readable first, seal later" is dropped as the plan | Owner decision 1 |
| HTTP `POST` plus server-sent events is the first binding, WebSocket second | `client.md` decision 6; serverless limits verified (4.3.10) |
| Which report owns which decision is stated (table below) | Brief for this continuation |

---

## 0. Answer

**Do not use Wave's technology. Keep four of its ideas.** Wave's realtime engine is
server-side operational transformation: the hosting server reads every operation, transforms it
against concurrent history, validates it, applies it and rebroadcasts the transformed result,
and its federation signs deltas between providers, not between users. Its own architecture
paper says the protocols "do not provide end-to-end authentication or encryption between end
users" [V]. That cannot coexist with "the server has nothing decoded", which the owner has now
confirmed as the default. The better modern solution is a **CRDT whose updates are opaque blobs
to the server**: clients merge; the server only authenticates, orders, stores and fans out
sealed, signed updates and sealed snapshots. This is the construction Proton Docs runs in
production (Yjs updates encrypted and signed per update, squashed by clients) [V], the one
CryptPad is moving to [V `cryptpad.md` 2.7], and the one a USENIX Security 2026 paper proves
sound in general: an end-to-end encrypted broadcast channel plus any strongly convergent
reconciliation mechanism [V].

**Recommended stack.** The Yjs data model implemented by **`yrs`** (the Rust port; MIT; 0.28.2
released 2026-11-19 [V]) everywhere: in the client's engine worker, inside the sandboxed editor
island, and on the server for the hosted mode and for agents. The editors are JavaScript
islands, as the owner allowed: ProseMirror through Tiptap 3 for rich documents, and CodeMirror 6
for Markdown and plain text if the owner extends the allowance to it (D21). Kin writes the
binding between `yrs` and those editors in Rust; nothing equivalent exists. Behind them sits a
small relay protocol that never needs to know which CRDT is inside. Keys come from Kith vault
keyrings as the e2ee design arranges them; integrity comes from per-record device signatures
and a hash chain the clients check, which is Wave federation's best idea carried over to end
users. Loro (Rust-native, MIT, 1.18.0 [V]) is the strongest alternative and the one to
re-evaluate in a year; it loses on WASM size (2,384 KB against 331 KB [M]), on editor bindings
and on how its history-trimming snapshots behave when the server cannot read them.

**The four Wave ideas worth keeping:** a hash-chained, signed operation history; one home relay
per document with remote participants (federation without a global server); robots, as agents
that are ordinary keyed participants; playback, as a client-side walk of a signed snapshot
chain. The idea to drop: one data model for mail and documents.

**What it costs.** No server-side merge, search, preview or conversion in sealed mode (the
compliance-key and hosted modes restore them for organisations that choose them); a JavaScript
editor inside the Rust client; one new piece of code with real risk, the `yrs` editor binding;
and the limit every browser end-to-end design has, that the server delivers the code.

### Which report owns which decision

| Topic | Owner | What this report contributes |
|---|---|---|
| Key hierarchy, AEAD suites, sealing, recovery, org hooks in general | `e2ee.md` | How a document uses its ring; the log framing (4.3.2); a request for a `rights` field in reader entries (4.3.4) |
| Version store and API, retention buckets, legal hold, erasure, git verdict | `versioning.md` | When a document makes a version, what a document version contains, the relay tail and its retention, restore and playback semantics (8.4) |
| Mutation queue, per-type conflict policy, manifests in both readings, local quotas | `offline.md` | The document outbox and merge (8.3); the document-type entry for the suite manifest (8.7) |
| Push channel, bus adapters, WebSocket edge, load balancers, costs | `realtime.md` | The relay's three verbs, its ordering and gap-fill rules, record sizes and rates (4.3.10) |
| Hosting modes, serverless | `hosting.md` | What the relay needs in each mode (4.3.10) |
| GraphQL | `api.md` | What a resolver may return about documents (8.8) |
| Client shell, engine worker, local store, other islands | `client.md` | The editor island, its sandbox and its bridge (5.2) |
| CRDT, relay protocol, editor binding, document types, office and PDF approach, document federation | this report | |

---

## 1. Decisions

| # | Decision | Recommendation | Strongest alternative | Why the alternative loses | Confidence |
|---|---|---|---|---|---|
| D1 | Concurrency model | CRDT, merged on clients | OT with a server that only orders and clients that rebase (ChainPad, `prosemirror-collab`, SPORC) | Needs one total order per document: no merge of long offline branches, one patch in flight, no second relay. CryptPad's own limits list shows the cost [V `cryptpad.md` 2.5] | high |
| D2 | CRDT library | The Yjs data model through `yrs` 0.28.x, and only `yrs` (owner decision 3) | Loro 1.18 | 7x the WASM code [M]; ProseMirror and CodeMirror bindings at 0.4.4 and 0.3.3 [V]; a shallow snapshot cannot merge edits made before its cut [V]; no production end-to-end encrypted deployment known | high |
| D3 | Sync protocol | Own sealed relay: append, read-since, subscribe; snapshot plus tail | `y-sync` / Hocuspocus | `SyncStep2` makes the responder compute a diff from the decoded document [V]. Loro's `%ELO` extension is close but experimental and unsigned [V] | high |
| D4 | Keys | Per the e2ee draft: one collection ring per document, a child of its folder's ring; shares sealed once to the person's account epoch key; epoch +1 for "from now on" readers, lineage +1 on any removal; per-(device, session) record keys derived from the ring key | MLS (RFC 9420) for the live channel, which the e2ee draft suggests in its 4.9 | The stored log must be readable by members added later and by devices that were offline for days; MLS deletes old epoch secrets by design. One key schedule for live and stored records keeps one code path. Keyhive and Subduction are pre-alpha, "DO NOT use in production" [V] | medium-high |
| D5 | Integrity | Ed25519 device signature on every stored record; the relay's rolling chain hash; every record carries the full 32-byte chain hash of the prefix its sender had applied; clients refuse rollbacks | Per-record lists of causal predecessor hashes (`cryptpad.md` 10.3) | With one home relay, one 40-byte pointer commits to the whole prefix. Predecessor lists matter only when several relays accept writes for one document, which is deferred to federation (D14) | high |
| D6 | Compaction | Clients write sealed snapshots; the relay accepts one only if it covers more than the current one; the tail is kept for a retention window | Sedimentree (Subduction) | Better for multi-relay sync of encrypted history, but pre-alpha [V]; revisit for federation | high |
| D7 | Rich-text editor | ProseMirror through Tiptap 3 core (MIT), in a sandboxed island (owner decision 3) | Lexical with `@lexical/yjs`, which Proton Docs ships [V] | The owner chose Tiptap. Also: weaker schema, which matters for DOCX and ODT export, and its Yjs binding is JavaScript too | high |
| D8 | Where the CRDT runs | Two `yrs` replicas per open document on a device: the authoritative one in the engine worker (store, seal, relay, compact, export, index) and one inside the island beside the editor; they sync as peers by update bytes | The island holds only the editor and sends editor steps to the engine | Every keystroke would cross an asynchronous boundary, across tabs when the engine runs in the leader tab (`client.md` decision 5), and view and engine would need their own rebase protocol. Proton also runs Yjs on both sides of its sandbox [V] | high |
| D9 | Rust-native editor | No | `taino-edit` 0.7.0; newer entrants (`canvist` 0.2.1, `gpdoc` published today) | No collaboration, IME or accessibility story worth betting on; `taino-edit` gets about 465 downloads in 90 days [V crates.io] | high |
| D10 | PDFs | PDF.js 6.5 in a sandboxed island (owner decision 3); edits saved as a new sealed version | EmbedPDF (PDFium in WASM, Apache-2.0 [V]) | Younger, one vendor; better at redaction and signature fields, so keep it as the phase-two option | medium-high |
| D11 | Office files | Client-side preview plus import and export for Kin's own documents; Collabora Online over WOPI as an optional container in hosted mode only | Bundle the ONLYOFFICE or Euro-Office editor client-side, as CryptPad does | AGPL-3.0 with additional terms that are in dispute [V]; the owner ruled AGPL out | high |
| D12 | Spreadsheets, later | IronCalc engine (Rust, MIT OR Apache-2.0, XLSX reader and writer [V]) | Univer (Apache-2.0 core) | Collaboration and XLSX import and export sit in its commercial server SDK [V] | medium |
| D13 | Whiteboard, later | Excalidraw (MIT [V]) | tldraw | Licence forbids production use without a key [V] | high |
| D14 | Federation | Home relay per document; collaborators from other deployments connect their own clients with their `did:kith`; Open Cloud Mesh for the share notice | Matrix rooms as transport | Per-event overhead and state resolution; no gain over a relay that already orders opaque records | medium |
| D15 | Tasks, calendar, contacts | Stay JMAP objects, merged per property on the client when sealed (`offline.md` owns the policy). Notes are documents | Everything on the CRDT relay | Records need invariants and server-side scheduling that CRDTs do not give (Loro's own "When not to use CRDTs" [V]) | high |
| D16 | Version history | A document version is a save point: a rendition plus a signed snapshot reference in a per-document DAG, listed through `versioning.md`'s version API. The fine-grained tail serves playback for 30 days | Full CRDT history (Loro, Automerge) | Memory, no redaction, and coarse versions are what users see in every mainstream product | medium |
| D17 | Organisation access | The owner's "visible compliance key" is an org agent added as a reader of document rings from an epoch onward by signed org policy; "hosted mode" makes the deployment's host agent a reader. Both show in every member list. Metadata audit is always on | Server escrow of every key | That is not "the server has nothing decoded" | high |
| D18 | Transport and fan-out | Stateless relay; Postgres assigns order; HTTP binding (`POST` plus server-sent events resumed by sequence number) first, WebSocket binding on `realtime.md`'s socket second; the bus carries hints only | Sticky in-memory rooms (Hocuspocus style) | Needs the decoded document in memory and session affinity; conflicts with R14 and R21 | high |
| D19 | Editor binding | Kin writes `kin-doc-pm` (a Rust port of `y-prosemirror`'s sync, cursor and undo logic) and `kin-doc-cm` (of `y-codemirror.next`); the same crates run in the island, the engine and the server; CI checks them against `y-prosemirror` plus `yjs` as a test oracle | Port `y-prosemirror` to `ywasm`'s JavaScript API | Keeps the logic in JavaScript, `ywasm`'s observers are "incompatible with yjs" [V], and imports, restores and server-side agents would need a second implementation | medium |
| D20 | What the file tree holds | A FileNode whose blob is the open-format rendition (Markdown, plain text, or HTML for rich documents), with the collaboration state as a vendor property; edits made to the rendition by other tools are merged into the CRDT | The blob is the CRDT snapshot (first draft) | Non-Kin clients, WebDAV, backups and FileNode versions would hold bytes only Kin can read; `product.md` wants notes to stay Markdown files | medium |
| D21 | Markdown and plain-text editor | CodeMirror 6 (MIT) as a second editor island; **needs the owner's yes**, since the confirmed list names Tiptap and PDF.js | ProseMirror with a one-block plain-text schema and decorations | Stays inside the confirmed list, but CodeMirror is built for exact text, and ProseMirror's Markdown round trips rewrite users' files | medium |
| D22 | Record format | House style: magic, version, kind, fixed-width big-endian fields; the e2ee suite registry; SHA-256 and HKDF-SHA-256; DAG-CBOR for structured parts; vectors before code | The first draft's LEB128 varint header (about 123 bytes, about 147 with a full-length chain hash) | A second encoding style in one codebase to save about 33 bytes per record, which compaction removes anyway | high |

---
## 2. What Google Wave was, technically

Primary sources: the Wave whitepapers and draft specifications preserved in the Apache
Subversion repository, fetched today from
`https://svn.apache.org/repos/asf/incubator/wave/whitepapers/` (operational-transform,
google-wave-architecture, federation/wavespec.rst, conversation/convspec.rst) [V].

### 2.1 Data model

| Term | Definition (from the specifications) [V] |
|---|---|
| Wave | "a collection of wavelets". Wave id = (domain, id string); the domain names the provider where the wave originated |
| Wavelet | "a collection of named documents and participants, and the domain of operational transformation". Wavelet id = (domain, id string); the domain names the provider that **hosts** it. Different wavelets of one wave may have different participants and different hosts |
| Document | An XML-like tree of elements, attributes and text, plus stand-off **annotations**: key-value pairs over arbitrary ranges, used for formatting, links and spelling suggestions |
| Blip | "a document containing a conversational message" |
| Conversation manifest | The document that defines thread structure: threads, replies, inline replies anchored at a point in a blip |
| Private reply | A separate wavelet with a restricted participant list |
| User-data wavelet | Per-user state such as read/unread; hosted by the user's own provider and never federated |

### 2.2 Operational transformation

- **Lineage.** "The starting point for Wave OT was the paper 'High-latency, low-bandwidth
  windowing in the Jupiter collaboration system'" (Nichols, Curtis, Dixon, Lamping, UIST 1995)
  [V operational-transform.html].
- **Document operations** are streams of components applied in one linear pass: `retain`,
  `insert characters`, `insert element start`, `insert element end`, `delete characters`,
  `delete element start`, `delete element end`, `replace attributes`, `update attributes`,
  `annotation boundary`. A whole document is "a single document operation that can be applied
  to the empty document" [V].
- **Transformation** takes two streaming operations and emits two; **composition** `B∙A`
  satisfies `(B∙A)(d) = B(A(d))`. Both run in one linear pass [V].
- **Wave's change to Jupiter:** "requiring the client to wait for acknowledgement from the
  server before sending more operations". While waiting, the client composes its pending
  operations. The benefit is that "the server only needs to have a single state space, which is
  the history of operations it has applied. When it receives a client's operation, it only needs
  to transform the operation against the operation history, apply the transformed operation,
  and then broadcast it." The stated trade-off: a client sees another client's typing in chunks
  about one round trip apart [V].

### 2.3 Federation

- An "open extension to the XMPP Internet Messaging protocol": PubSub (XEP-0060) events for
  everything except wavelet updates, which travel as Message stanzas; TLS is mandatory between
  providers [V wavespec.rst].
- The provider named in the wavelet id is **authoritative**: it "is responsible both for
  operational transformation and application of wavelet operations to the wavelet and for
  sharing the updates". Other providers hold cached copies; a remote user's operation is
  forwarded to the host, transformed there and echoed back [V architecture].
- **Hash-chained history.** Every applied delta has a consecutive version number and a
  rolling hash: "The initial hash value H(0) is the wavelet-name. The hash value H(n) is
  computed as SHA256( H(n-1) + delta )[0..20]" where the delta is the protocol buffer encoding
  of `ProtocolAppliedWaveletDelta` [V wavespec.rst:415-421]. History requests name a start and
  end `(version, history-hash)` pair.
- **Signed deltas.** Submissions carry a `ProtocolSignedDelta`; the signer is identified by
  the SHA-256 of its DER certificate chain, fetched with signer-get and signer-post requests.
  This stops a malicious host from inventing operations from another provider's user. But:
  "All the signing and verification is done by the wave providers, not the client software of
  the end users", and "The client-server and federation protocols do not provide end-to-end
  authentication or encryption between end users" [V architecture].

### 2.4 Robots and gadgets

Robots were automated participants with a wave address; the host called them over HTTP when
the wavelet changed and they answered with operations. The last Robots API was 2.0 ("active
robots"). Gadgets were embedded mini-applications with state shared among participants. Over
150 extensions existed [V en.wikipedia.org Google_Wave raw wikitext, citing the Wave developer
blog]. The mechanics of gadget state are [R].

### 2.5 Why it was fast, why it failed, what is left

- **Fast** because of an optimistic client (local edits apply at once), composition of pending
  operations into one, a server with a single state space, and linear-time stream transforms
  [V operational-transform.html]. Typing appeared character by character.
- **Timeline** [V Wikipedia wikitext; Apache incubator status page]: announced 2009-05-28;
  preview to 100,000 users September 2009; open to all 2010-05-19; development stopped
  2010-08-04; service ended April 2012; entered the Apache Incubator 2010-12-01; "The Wave
  project retired on 2018-01-15", never having graduated.
- **Failure.** Wikipedia's summary of the retrospectives, paraphrased: the interface was
  complicated because the product merged email, instant messaging and wikis, and it did none
  of them clearly better than the tools people already had [V]. The
  invitation-only rollout that kept people from bringing their colleagues is [R]. Kith's own
  note adds the structural lesson: "the open implementation lagged the hosted one"
  [V `/Users/carter/Code/kith/docs/prior-art.md:72-74`].
- **What Apache Wave left:** Wave in a Box (a Java server with federation and a GWT client),
  the whitepapers, and the SwellRT fork [V Wikipedia]. No maintained code.
- **Descendants.** ShareJS and then ShareDB: Joseph Gentle worked on Google Wave around 2010
  and reimplemented its OT model in ShareJS; ten years later he named OT's dependence on a
  central server as its main problem and went on to build Diamond Types and Eg-walker
  [V josephg.com/blog/crdts-are-the-future, 2020-09-26, paraphrased]. ShareDB is alive
  (8.0.0, 2026-11-12, MIT [V npm]). Google Docs' editor is OT with a central server [R].

### 2.6 Why Wave's OT needs a server that reads, and what that means for sealing

1. The server must **transform**: positions, lengths, element boundaries and annotation
   ranges of an incoming operation are rewritten against every concurrent operation in history.
   That needs the plaintext of both.
2. The server must **validate** operations against document schemas before applying them
   [V architecture: "It also validates the operations before applying them"].
3. The server **broadcasts the transformed operation**, which did not exist on any client, so
   no client could have encrypted or signed it.
4. Federation signatures are provider-to-provider. A user cannot check what the host did.

OT can be turned around so that the server only orders ciphertexts and every client rebases
its own pending work (SPORC, OSDI 2010 [R]; `prosemirror-collab`'s central authority [R];
ChainPad, where "transform is only carried out upon the user's Uncommitted Work" [V chainpad
readme]). That is compatible with sealing, and it is what CryptPad does. The price is a single
total order per document: one patch in flight per client, no merging of branches that
diverged offline, and no second relay. The Eg-walker paper states the general point: "OT
algorithms are slow to merge files that have diverged substantially due to offline editing"
[V arXiv 2409.14252]. R16 asks for exactly that merge. A CRDT's updates commute, so the relay
needs no total order for correctness, only for convenience.

---

## 3. The landscape, November 2026

### 3.1 CRDT libraries

All versions, dates and licences read today from crates.io, the npm registry and the
repositories [V]. Stars and last push from the GitHub API [V].

| Library | Version (date) | Licence | Health | Rust / wasm32 | Rich text | History, time travel | Undo | Tree / move |
|---|---|---|---|---|---|---|---|---|
| **Yjs** (JS) | `yjs` 13.6.33 (2026-09-23) stable; `@y/y` 14.0.0-rc.30 on the `beta` tag | MIT | 23,098 stars, pushed 2026-11-16; v14 has been in RC since at least 2026-03 | JS | `Y.Text` with formatting attributes; `Y.XmlFragment` tree for ProseMirror. v14 adds attributions and changesets (suggestions) [V FOSDEM 2026 talk listing; README] | Only with `gc: false` plus `Y.snapshot`; otherwise deleted content is dropped | `Y.UndoManager`, local-only, scoped by origin | No native move in 13.6 (the "move branch" in the parity table [V]); folder trees via a community library |
| **yrs** (y-crdt) | 0.28.2 (2026-11-19) | MIT | 2,207 stars, pushed 2026-11-20; maintainers Sypytkowski, Jahns, Waidhofer | Native Rust; builds for `wasm32-unknown-unknown` [M]. On wasm `UndoManager::new()` and `Options::default()` are compiled out; pass a `Clock` [V `yrs-0.28.2/src/undo.rs:121,804`] | Same as Yjs, binary-compatible | `Snapshot`, with `skip_gc` | `undo::UndoManager` | `YArray: move` yes; weak links behind the `weak` feature [V] |
| **Automerge** | crate 0.12.0, npm `@automerge/automerge` 3.5.0 (both 2026-09-16) | MIT | 6,747 stars, pushed 2026-11-22; two full-time maintainers [V README] | Rust core; `wasm` feature builds [M]. README: the Rust API "is low level and not well documented" [V] | Marks (Peritext) and embedded blocks [V changelog 3.5.0] | Full history always; `fork_at`, diff, author metadata, `maskAuthor` [V 2026-11 newsletter] | None in the public API [V docs.rs item list]; third-party `automerge-repo-undo-redo` | No move operation [V docs.rs]; a 2023 paper plans one |
| **Loro** | crate and npm 1.18.0 (2026-11-16) | MIT | 6,312 stars, pushed 2026-11-18; format stable since 1.0 [V] | Native Rust; builds for wasm32 with no flags [M] | Fugue sequence plus a Peritext-style rich-text CRDT [V README] | `checkout(frontiers)`, forks, shallow snapshots "like Git shallow clone" [V] | `UndoManager`, local, with cursor transformation [V] | Movable tree (Kleppmann et al. algorithm plus fractional index) and movable list [V] |
| **Diamond Types** | crate 1.0.0 (2022-08-25); repository `master` is 2.0.0, unpublished | ISC | 1,859 stars, pushed 2026-09-02; README: the published crate "is quite out of date" [V] | Rust; wasm packages from 2023 | "only supports plain text editing" [V] | Full event graph | no | no |
| **Eg-walker** | Paper: Gentle and Kleppmann, EuroSys 2025, arXiv 2409.14252; reference implementation in TypeScript, pushed 2025-05-27 | - | Algorithm, not a product | - | Plain text | Inherent | - | - |
| **Collabs** | `@collabs/collabs` 0.13.4 (2023-09-06) | Apache-2.0 | Stale; repo last pushed 2025-03-25 | TypeScript only | Yes | - | - | - |
| **json-joy** | 18.30.0 (2026-09-08) | **AGPL-3.0-only** for the `json-joy` package [V `packages/json-joy/package.json`]; the monorepo root says Apache-2.0 | One main author | TypeScript only | Peritext implementation | - | - | - |
| **Cola** | 0.5.1 (2025-07-06) | MIT | 567 stars; repo now `noib3/cola`, pushed 2026-01-13 | Rust | Plain text only; tracks positions, the app holds the text [V] | no | no | no |
| y-octo | 0.3.0 (2026-11-21) | MIT (crates.io) | AFFiNE's Yjs-compatible Rust implementation | Rust | as Yjs | - | - | - |

Ruled out at once: json-joy (AGPL, no Rust), Collabs (stale), Cola and Diamond Types (plain
text only). The real choice was Yjs/yrs, Loro or Automerge. The owner has since fixed it at
`yrs` (decision 3); the evidence below is kept because it supports that choice and because Loro
is the fallback if `yrs` stalls.

### 3.2 Measurements [M]

Machine: Apple M4 Max, rustc 1.96.0, native `--release`. Trace: the `automerge-paper` editing
trace (259,778 single-character edits producing a 104,852-character document), from
`josephg/editing-traces`. One library transaction per edit unless stated. Heap is live bytes
from a counting global allocator after loading the encoded document into a fresh instance.

| | yrs 0.28.2 | loro 1.18.0 | automerge 0.12.0 |
|---|---|---|---|
| Replay, 1 edit per transaction | 3,297 ms | 158 ms | 2,281 ms |
| Update size, 1 edit per update | 31.6 B | 90.9 B | 108.6 B |
| All updates, 1 edit each | 8.20 MB | 23.60 MB | 28.21 MB |
| Update size, 50 edits per update | 110.7 B (2.2 B/edit) | 141.4 B (2.8 B/edit) | 172.2 B (3.4 B/edit) |
| All updates, 50 edits each | 575 KB | 735 KB | 895 KB |
| Full snapshot | v1 376,753 B (gzip 109,347); **v2 159,932 B (gzip 69,214)** | 229,556 B (gzip 181,415); shallow at head 63,337 B (gzip 54,012) | 129,111 B (already compressed) |
| Load snapshot | 2.5 to 2.9 ms | 0.19 ms lazy, plus 0.10 ms first full read | 239.7 ms; 64.6 ms when history was 50 edits per change |
| Live heap after load | 2.25 MB | 0.31 MB (0.54 MB after reading the text) | 41.6 MB; 1.41 MB when history was 50 edits per change |
| Merge two snapshots without a document | `merge_updates_v1`: 2.0 ms | - | - |

WASM code size, `wasm32-unknown-unknown`, `opt-level="z"`, fat LTO, one codegen unit,
`panic=abort`, stripped, no `wasm-opt`; a `cdylib` that edits text, exports, imports and
undoes (plus XML for yrs; marks, tree and shallow snapshot for Loro; sync for Automerge):

| | raw | gzip -9 | brotli -q 11 |
|---|---|---|---|
| Baseline (allocator and `fmt`) | 15.5 KB | 6.5 KB | 5.6 KB |
| yrs 0.28.2 | 331 KB | 123 KB | 98 KB |
| automerge 0.12.0 (`wasm` feature) | 1,532 KB | 507 KB | 367 KB |
| loro 1.18.0 | 2,384 KB | 842 KB | 595 KB |

What the numbers say:

1. **An uncompacted per-keystroke log is 80 to 270 times the document.** A relay that stores
   every update must batch and compact. Batching 50 edits per update cuts the yrs log from
   8.2 MB to 575 KB; a v2 snapshot resets it to 160 KB.
2. **yrs replay of single-edit transactions is slow (12.7 µs each) and irrelevant** at human
   typing speed; what users feel is snapshot load, 2.7 ms.
3. **Automerge's memory tracks the number of changes**, not the amount of text: 41.6 MB when
   every keystroke is a change, 1.4 MB when 50 are batched.
4. **yrs 0.28 defaults to 53-bit client ids**, which inflates v1 encoding (376 KB against the
   227 KB that Loro's 2024 benchmark page reports for older yrs [V]). Use v2 encoding for
   snapshots. The `small-client` feature restores 32-bit ids "for compatibility with older
   versions of yrs (v0.26 and below) and yjs (pre v14)" [V `yrs-0.28.2/src/lib.rs:15-17`].
5. **Interop check [M]:** `yjs` 13.6.33 wrote a ProseMirror-shaped `XmlFragment` (formatting,
   attributes, a map); `yrs` 0.28.2 with default features read v1 and v2, edited it and wrote
   diffs; `yjs` 13.6.33 applied those diffs (client ids of 52 and 53 bits), re-encoded and
   `mergeUpdates` across both. All matched. A small test, not a conformance suite. Since
   `yjs` no longer ships in the product (D2), its role changes: `yjs` with `y-prosemirror` is
   the oracle against which Kin's Rust binding is tested (D19, 5.4), not a production peer.

Loro's own published comparison (JS/WASM, older versions) for bundle size: yjs 84,017 bytes
(25,105 gzipped), ywasm 938,991 (284,616), loro 2,919,363 (894,460), automerge 1,696,176
(591,049) [V loro-docs `pages/docs/performance/index.md`]. My Loro figure is consistent.

### 3.3 Algorithms worth knowing

| Result | What it changes | Where it ships |
|---|---|---|
| **Eg-walker** (Gentle, Kleppmann; EuroSys 2025) | Stores the event graph (original index-based operations with parents) instead of CRDT state; builds a transient CRDT only to merge concurrent spans. Abstract: "an order of magnitude less memory in the steady state, and loading a document from disk is orders of magnitude faster" than CRDTs, and merging long branches "orders of magnitude faster" than OT [V] | Diamond Types (plain text). Loro "is not a strict implementation" but "heavily inspired" [V loro-docs] |
| **Fugue** (Weidner, Kleppmann; arXiv 2305.00583, v3 2025-10-21) | Defines "maximal non-interleaving" for concurrent inserts at one position and gives an algorithm that satisfies it [V] | Loro's text; Yjs (YATA) and RGA can interleave in corner cases |
| **Peritext** (Litt, Lim, Kleppmann, van Hardenberg; essay 2021-11, CSCW 2022) | Rich-text marks anchored to gaps before or after characters, so each mark type decides whether it grows at its edges. Block structure and tables are explicitly left out [V inkandswitch.com/peritext] | Automerge marks; Loro's rich text; json-joy |
| **Yjs rich-text model** | Formatting attributes are items in the sequence; block structure is a tree of `Y.XmlElement`. Works with every major editor; concurrent format changes at boundaries and block moves (delete plus insert) are its weak spots [R] | Yjs, yrs |
| **Tree move** (Kleppmann et al., "A highly-available move operation for replicated trees", 2021) | Concurrent moves without cycles by undo, apply, redo in timestamp order | Loro's `LoroTree` [V]. Not in Yjs 13 or Automerge |

For Kin: the **folder tree needs no CRDT**. The server is the authority for structure (JMAP
`FileNode/set` rejects cycles), and offline moves replay as conditional writes (the conflict
policy is `offline.md`'s). A tree CRDT
matters only inside a document (outliners), which is a reason to keep Loro in reach, not a
reason to pick it now.

### 3.4 Behaviour when the server cannot read updates

| | Yjs / yrs | Loro | Automerge |
|---|---|---|---|
| Update properties | "commutative and idempotent": any order, any number of times [V Yjs README]. Out-of-order updates wait internally | Imports with missing dependencies stay pending [V] | Changes are hash-linked; out-of-order changes queue |
| Stock sync needs plaintext on the server | Yes: `SyncStep2` is `encodeStateAsUpdate(doc, stateVector)` computed by the responder [V y-protocols PROTOCOL.md] | `%LOR` rooms yes; `%ELO` rooms no [V] | Yes for the Bloom-filter sync protocol; Subduction exists to remove that [V] |
| Compaction a client can do | `mergeUpdates` over raw updates, or encode the loaded document; result is itself an update | `export(Snapshot)` or `shallow-snapshot` | `save()` |
| Can a stale offline replica always merge with the compacted state? | **Yes.** A snapshot is a merged update; garbage-collected content leaves id ranges behind | Full snapshot yes. Shallow snapshot: "Peers can only sync if they have versions after the shallow snapshot point" [V] | Yes, history is always complete |
| So garbage collection under sealing | Safe: drop old updates once a snapshot covers them | Either keep all history, or accept that old offline branches are lost at a cut | No history trimming at all |
| Ready-made sealed protocol | None official; Secsync (beta, last release 2024-06 [V]) and Proton's private one | `%ELO`: AES-GCM records with plaintext `(peerId, start, end)` headers, "currently experimental" [V protocol-e2ee.md] | Keyhive + Subduction, pre-alpha [V] |

This row set is the main technical reason for D2. With Yjs semantics the relay can forget
history without ever stranding a client.

### 3.5 OT survivors

| | Status [V] | Sealed-server fit |
|---|---|---|
| ShareDB | 8.0.0 (2026-11-12), MIT, 6,565 stars; JSON OT with a central server | No: the server transforms |
| ot.js | npm `ot` 0.0.15 from 2014-11-26 | Dead |
| ChainPad | 5.3.2 (2026-10-14), LGPL-2.1 since 5.2.8 | Yes, with the limits in 2.6; CryptPad is leaving it for Yjs |
| `prosemirror-collab` 1.3.1, `@codemirror/collab` 6.1.1 | Maintained, MIT | Server only orders steps, so sealing is possible; online-only rebasing [R] |

### 3.6 "Sync engine" products

None of these is a fit for sealed documents; they are listed because the owner will meet them.

| Product | State [V unless marked] | Why not here |
|---|---|---|
| Liveblocks | `@liveblocks/client` 3.25.2, Apache-2.0; repository is "Apache-2.0, AGPL-3.0" mixed | Hosted service is the product; server reads content |
| PartyKit | `partykit` 0.0.115 (2025-05-21); "Current development of this project is in cloudflare/partykit" | Cloudflare Durable Objects only |
| Jazz | `jazz-tools` 2.0.0-beta.0 (2026-11-22), MIT. Now "a relational database with tables, blobs, durable streams, collaborative rich text"; classic Jazz was end-to-end encrypted, v2's encryption story is "framed differently" [V jazz.tools blog via search] | In flux; TypeScript-first |
| ElectricSQL | `@electric-sql/client` 1.5.28, Apache-2.0 | Postgres read-path sync of plaintext rows |
| Zero (Rocicorp) | `@rocicorp/zero` 1.12.0, Apache-2.0 | Server-authoritative query sync |
| PowerSync | `@powersync/web` 2.7.0, Apache-2.0 | Same class |
| Triplit | `@triplit/client` 1.0.50 (2025-07-31), AGPL-3.0-only; co-founder joined Supabase 2025-10-08 [V supabase.com blog] | Unmaintained |
| Evolu | `@evolu/common` 8.30.0, MIT | End-to-end encrypted SQLite sync for single-user data; no realtime co-editing [R] |

### 3.7 Protocols

| Protocol | Status on 2026-11-22 [V] | Use to Kin |
|---|---|---|
| y-sync (`y-protocols` 1.0.7) | Three messages: SyncStep1 (state vector), SyncStep2 (missing updates), Update; awareness beside it. Also in `yrs::sync` | Use the awareness format; replace the sync handshake |
| y-websocket 3.1.0; `@y/websocket-server` 0.1.5 | Client and reference server | Not used: the server must decode |
| Hocuspocus 4.9.0 (MIT) | Tiptap's server; holds decoded documents | Not used. Hosted mode needs no special server either: the host agent is an ordinary relay client |
| y-sweet 0.9.1 (2025-09-16, MIT) | Rust `yrs` server with S3 persistence; quiet for 14 months | Reference for S3 layout |
| Automerge sync, automerge-repo | npm `latest` is 2.6.0-alpha.3; 3.0 alpha "rebuilt on Subduction" [V 2026-11 newsletter]; Rust `samod` 0.16.0 "experimental" | Watch |
| Keyhive, Subduction | `keyhive_core` 0.12.2 (2026-11-18), `subduction_core` 0.21.0. Keyhive: capability graph (Keyline), BeeKEM group keys, causal encryption. README: "pre-alpha", "DO NOT use this release in production", no audit [V] | The most relevant research. Borrow ideas; do not depend on it |
| Loro Protocol | `loro-protocol` crate 0.3.0, `loro-websocket` 0.6.2, MIT. Multiplexed rooms `%LOR`, `%EPH`, `%ELO`, `%YJS`, `%YAW`; 256 KiB fragments [V] | Good prior art for framing |
| Braid-HTTP | `draft-toomim-httpbis-braid-http-05` (2026-11-02), an individual draft, not adopted by HTTPbis; split the same day into seven companion drafts at -00 | Not a standard; nothing to implement |
| Matrix | Specification v1.19 | See 7.1 |
| AT Protocol | IETF working group `atp` ("Authenticated Transfer") active since 2026-07-22; `draft-holmgren-at-repository-04` (2026-11-02) is still an individual draft | Public signed repositories; not a private-collaboration design |
| Open Cloud Mesh | IETF working group `ocm`; `draft-ietf-ocm-open-cloud-mesh-08` (2026-11-16), Standards Track | See 7.1 |
| MLS (RFC 9420) | `openmls` 0.9.2 (2026-10-22, MIT), `mls-rs` 0.58.0 | Possible later replacement for the keyring; see D4 |

---

## 4. End-to-end encrypted collaboration

### 4.1 How others do it

| System | Merge | What the server holds | Keys | Integrity | Compaction | Sources |
|---|---|---|---|---|---|---|
| **Proton Docs** (2024-07) and **Sheets** (2025-12) | Yjs with Lexical (`@lexical/yjs`); editor in a sandboxed iframe on its own origin | Encrypted "document updates" grouped in commits | Per-document content key (AES-256 session key, HKDF with a 32-byte salt to an AES-GCM key) | Each update is signed with the author's address key and encrypted; AAD is `version.authorAddress.timestamp` | A client locks the document over the API, decrypts and verifies the commit, runs `Y.mergeUpdates`, re-encrypts and posts a squash commit. Trigger: 500 document updates in a commit, 250 for a sheet, 50 in development builds; keeps half (`SQUASH_FACTOR = 0.5`). Yjs runs on both sides of the sandbox: the editor iframe (`docs-editor` depends on `yjs` and `@lexical/yjs`) and the core library that squashes (`docs-core` depends on `yjs`) | [V] `ProtonMail/WebClients` main: `applications/docs-editor/package.json` and README ("presented by Docs in a sandboxed iframe"), `packages/docs-core/package.json`, `lib/UseCase/{EncryptMessage,SquashDocument,SquashAlgorithm}.ts`, `lib/Types/SquashingConstants.ts` (re-fetched today), `Crypto/deriveGcmKey.ts`. GPL-3.0: read for design only |
| **CryptPad** | ChainPad (hash-chained patch log with client rebase); Yjs in the unmerged Notes app | Append-only log of ciphertexts per channel; full-document checkpoint every 50 patches | Symmetric key and an Ed25519 write key derived from the URL fragment; keys never change, no revocation | Server holds the public write key and drops unsigned messages; clients do not re-verify history | Checkpoints; owner can trim | [V] chainpad readme; docs.cryptpad.org; `cryptpad.md` for the full study |
| **Secsync** (Nik Graf) | Yjs or Automerge | Snapshots, updates, ephemeral messages; integer version per update | XChaCha20-Poly1305; key exchange out of scope | Ed25519 per client; per-client clock; snapshot references its parent | Client snapshots; new snapshot on key rotation | [V] README. Beta, last release 0.5.0 on 2024-06-04 |
| **Skiff** | CRDT with ProseMirror [R] | - | - | - | - | Acquired by Notion 2024-02-09, shut down 2024-08-09 [V]. The lesson is the six months' notice |
| **Anytype** (`any-sync`, MIT, Go) | Per-object DAG of signed, encrypted changes; property-level merge | "store and relay encrypted bytes, but they cannot read space contents" | Space keys; ACL changes go through a consensus node | "cryptographically signing every change" | Snapshots in the DAG [R] | [V] README, sync.any.org |
| **Standard Notes**, **Notesnook** | No realtime co-editing; whole-note encrypted sync | Ciphertext | Password-derived | - | - | [R]. Proton Docs "was built as a joint project with the team from Standard Notes" [V search result] |
| **Excalidraw** | Per-element versions | Ciphertext | AES-GCM key in the URL fragment | None | Full scene | [V blog via search] |
| **Nextcloud E2EE** | None. In the browser "E2EE folders are currently read-only" | Ciphertext | - | Broken three ways under a malicious server in 2024; sharing inside E2EE folders was disabled as mitigation | - | [V] Nextcloud 35 user manual; ePrint 2024/546 |

### 4.2 What the literature now says

- **Knabenhans, Maradni, Troncoso, "End-to-End Encrypted Collaborative Documents", USENIX
  Security 2026** [V paper text, paraphrased]. Result: combining an edit-reconciliation
  mechanism with an end-to-end encrypted asynchronous broadcast primitive is sufficient, and the
  broadcast can be built from encrypted cloud storage, symmetrically encrypted broadcasts, or a
  secure messaging protocol such as Signal or MLS. The reconciliation mechanism must have strong
  convergence, which Yjs and Automerge are named as having. Their prototype (Signal groups
  plus Automerge) has a median end-to-end latency of about 120 ms. Their requirement list
  is a good acceptance checklist: sharing with read < write < admin, archival, deletion,
  asynchronous and concurrent editing, convergence, participant-list unforgeability,
  confidentiality, integrity. On the field: Proton Drive and Apple Notes claim end-to-end
  encrypted collaborative documents, but the authors found no public description of how they
  are built.
- **Albrecht, Backendal, Coppola, Paterson, "Share with Care: Breaking E2EE in Nextcloud",
  Euro S&P 2024** [V ePrint 2024/546]: three practical attacks by a malicious server, all on
  key handling around sharing. The lesson for Kin: the part that breaks is **who you seal
  keys to and who sealed a key to you**, not the cipher.
- **Li et al., "Data-strophy", ACM CCS 2026 (ePrint 2026/1994)**: three integrity attacks on
  Proton Docs and Sheets, two of them with an honest server [V abstract only, via `cryptpad.md`
  App. B]. Read the full paper before the relay spec is frozen and turn each attack into a test;
  the defences here are per-record device signatures, signed and content-checked snapshots
  (4.3.4) and the chain hash.
- **Keyhive design notes** [V]: an operation-based CRDT cannot have forward secrecy, because
  members must read history; it can have post-compromise security by re-keying.


### 4.3 The Kin relay [I]

One protocol for all three of the owner's modes. The payload is always ciphertext; what differs
between sealed, compliance-key and hosted is only who appears on the document ring's reader
list (4.3.9). The relay has one code path.

#### 4.3.1 Roles

```
editor island (sandboxed iframe)         engine worker (Rust/WASM, client.md 3)      relay (Rust, stateless)      stores
Tiptap/ProseMirror or CodeMirror   <->   yrs replica: the device's copy of record  <-> authenticate, authorise,  -> Postgres: order, chain,
+ kin-doc-pm / kin-doc-cm (WASM)         keys, seal/open, sign/verify, batching,      check header and epoch,     log, heads, pins
+ yrs replica of this one document       outbox in SQLite on OPFS, compaction,        assign seq, chain hash,     object storage: sealed
(plaintext of one document only;         renditions, export, search index             fan out a hint              snapshots, renditions
 no keys, no tokens, no network)
```

The two `yrs` replicas on one device sync as peers (D8, 5.2). The relay never holds a decoded
document, so any instance can serve any document and nothing is sticky (R21).

#### 4.3.2 Record format

One record type for the log on the wire and at rest. Notation, prefix and suite registry are the
e2ee draft's (`scratch-e2ee/part5.md` 5.1 and 5.2: `PREFIX = "KINS-v1" ‖ 0x00`, `u8`...`u64`
big-endian, suite `0x0001` = XChaCha20-Poly1305); framing follows `conventions.md` 3.4 (magic,
version, kind, fixed-width big-endian fields, unknown version or kind rejected).

| Offset | Size | Field | Notes |
|---|---|---|---|
| 0 | 4 | `magic` | `"KINL"` |
| 4 | 1 | `version` | `0x01` |
| 5 | 1 | `kind` | `0x01` update; `0x02` awareness (never stored); `0x03` comment-stream update; `0x10` snapshot reference; `0x11` version label; `0x20` epoch notice |
| 6 | 2 | `suite` | e2ee registry; `0x0001` by default |
| 8 | 4 | `lineage` | Kith keyring lineage |
| 12 | 8 | `epoch` | Kith keyring revision, used as the epoch (e2ee draft 4.4) |
| 20 | 16 | `device` | `SHA-256(device Ed25519 public key)[0..16]`; the relay resolves it to `did#device` through the KEL |
| 36 | 8 | `session` | Random per sealing session, so a device keeps no counter on disk |
| 44 | 8 | `counter` | 0, 1, 2 ... within `(device, session)`, across all kinds (awareness included); also the nonce, so it is never reused |
| 52 | 8 | `seen_seq` | Highest relay sequence number this device had applied when it sealed the record |
| 60 | 32 | `seen_hash` | Chain hash at `seen_seq`, in full |
| 92 | 4 | `clear_len` | Length of a relay-visible DAG-CBOR part; 0 except for kinds `0x10`, `0x11`, `0x20` |
| 96 | `clear_len` | `clear` | See below |
| ... | 4 | `ct_len` | |
| ... | `ct_len` | `ct` | AEAD output, tag included |
| ... | 64 | `sig` | Ed25519; absent for kind `0x02` |

```
ctx    = doc_id(16) ‖ ring_id(16)                 from the document row; bound, never stored
K(l,e) = the ring's snapshot key at lineage l, epoch e (kith vault.rs 176-178), used only to derive
K_rec  = HKDF-SHA-256(IKM = K(l,e), salt = session,
                      info = PREFIX ‖ "doc-log" ‖ 0x00 ‖ u16(suite) ‖ ctx ‖ device)
nonce  = 0x00 × 16 ‖ u64(counter)                  24 bytes for suite 0x0001
aad    = PREFIX ‖ ctx ‖ every header byte before ct
ct     = AEAD(K_rec, nonce, aad, u8(body_type) ‖ body ‖ padding)
sig    = Ed25519(device key, SHA-256(PREFIX ‖ "doc-log-sig" ‖ 0x00 ‖ ctx ‖ every byte before sig))
```

- **Body types.** `0x01` a `yrs` update in v1 encoding (what editing emits), `0x02` v2. A
  snapshot is not a record body; it is a sealed object in the e2ee draft's stream framing
  (`part5.md` 5.3), holding a `yrs` v2 state update compressed with zstd and padded with Padmé.
- **`clear` for kind `0x10`** (the relay needs these to serve "latest snapshot plus tail" and to
  collect garbage): `{1: snapshot object CID, 2: covers_seq, 3: chain hash at covers_seq,
  4: [parent snapshot CIDs], 5: rendition object CID or null, 6: pinned}`. The sealed body holds
  the state vector, an optional label and the rendition's media type. CIDs follow
  `conventions.md` 4.2: CIDv1, sha2-256, over the ciphertext, never the plaintext. **`0x11`**
  names or pins an existing snapshot (`{1: snapshot CID, 2: pinned}`, label sealed). **`0x20`**
  announces a new ring epoch (`{1: SHA-256 of the e2ee epoch record, 2: lineage, 3: epoch}`).
- **Padding.** Bodies are padded to the next multiple of 64 bytes up to 4 KiB, Padmé above.
  This departs from the e2ee draft's "small" framing (classes of 256 · 4^k bytes, a per-object
  content key, a 104-byte header with a key commitment), which it lists for "CRDT updates" too.
  Per-keystroke-batch records are the bulk of the log: for a one-edit update that framing, with
  a per-object key wrap (107 bytes) and a signature, comes to about 550 bytes against about 245
  here. A key commitment is not needed: every member at an epoch holds the same `K(l,e)`, and
  the signature binds the ciphertext to its author.
- **Size.** Header 100 bytes with both length fields, tag 16, signature 64: 180 bytes plus
  padding. Measured `yrs` updates are 31.6 bytes for one edit and 110.7 bytes for fifty [M], so
  a record is about 245 bytes while typing (one or two edits per flush) and 308 bytes at fifty
  edits. The whole 259,778-edit trace costs about 1.6 MB of log at fifty edits per record and
  about 63 MB at one. **Batch local edits and flush at most four times a second**; one hour of
  continuous typing is then about 3.5 MB before compaction.

#### 4.3.3 What the relay does, without reading anything

1. Authenticates the request with a Kith access token (RFC 9068) and resolves `device` to an
   active device of that principal through the key event log.
2. Authorises by kind with Cedar, as for any Kin action: `update`, `snapshot reference` and
   `version label` need `mayModifyContent`; `comment` needs a comment right (Kin's vendor right,
   4.3.8); `awareness` needs `mayRead`.
3. Verifies `sig` for every stored kind. Rejects an unknown `version`, `kind` or `suite`.
4. Rejects a record whose `(lineage, epoch)` is not the document's current one with
   `staleEpoch` and the current values. The client re-seals and resends; updates are idempotent,
   so a resend is harmless. Clients seal at send time, never earlier (8.3), so offline work does
   not depend on an epoch that may have moved.
5. Checks that `counter` increases within `(device, session)`, a 64 KiB record limit (content
   larger than that goes as a blob), rate limits, and the tail quota of 4.3.5.
6. In one Postgres transaction: `seq = head + 1`;
   `H(seq) = SHA-256(H(seq-1) ‖ u64(seq) ‖ SHA-256(record))`; insert; move the head.
   `H(0) = SHA-256(PREFIX ‖ "doc-chain" ‖ 0x00 ‖ doc_id)`. This is Wave's
   `H(n) = SHA256(H(n-1) + delta)` [V wavespec.rst:415-421] with a domain separator and no
   truncation.
7. Publishes the hint `(doc_id, seq)` on the backplane. A subscriber that misses a hint fills the
   gap by sequence number from Postgres, so the bus may lose or repeat messages (`realtime.md`
   owns the bus; the storage draft makes `NOTIFY` a hint in the same way,
   `scratch-storage/part1.md` decision 14).

#### 4.3.4 What clients check

- The AEAD tag and the signature of every record. The signer's device must be active in its
  DID's key event log, and the DID must be a reader of the ring at that epoch according to the
  ring's signed epoch record (e2ee draft 5.7).
- **Write rights.** The epoch record lists readers with a role, not with rights. **Request to
  `e2ee.md`:** add `8: rights` (`read`, `comment`, `write`, `share`) to the `reader` map, signed
  by the steward like the rest. Clients then reject records from a reader without `write`
  without trusting the relay. Until that exists, write rights are the relay's Cedar decision:
  enforced, attributable through the signature, but not verifiable by clients.
- **Their own recomputed chain hash.** Every record carries `(seen_seq, seen_hash)`. A mismatch
  with the local chain means the relay showed two clients different histories. Clients keep the
  newest `(seq, hash)` they have seen and refuse any view that does not extend it. This gives
  fork consistency (the SUNDR and SPORC property [R]): the relay can withhold records, but it
  cannot reorder them, drop them from the middle, or show two people different documents
  without being caught the first time any record crosses between them. It needs the full hash:
  with 64 bits a relay that controls ordering can search for two histories that agree on the
  truncated value in about 2^32 tries.
- **Snapshot references.** The chain hash a reference names must match, and the reference must
  be signed by a reader with write access. A state vector says which edits a snapshot covers,
  not that their content is right, so any client that holds the previous snapshot and every
  record up to `covers_seq` recomputes the merged state and compares the document content (the
  decoded tree or text) and the state vector with the snapshot's; on a mismatch it uploads a
  correct snapshot and shows an alert naming the signer. Clients that join later trust the
  newest snapshot that some full-tail holder has not contested, which is the residual risk;
  Acumen (OSDI 2026) proposes verifiable snapshots for exactly this [V abstract only, via
  `cryptpad.md` App. B].

The relay keeps `(seq, chain_hash)` for every sequence number even after it deletes old
records (40 bytes each), so a device that comes back after months can still have its
`seen_hash` checked.

What remains possible: the relay can refuse or delay service; a member with write access can
write garbage, which is signed, attributable and reversible from history.

#### 4.3.5 Compaction and garbage collection

- **When.** A client compacts when the tail since the last snapshot exceeds the larger of
  256 KiB and the snapshot's own size, or 2,048 records, or when it is the last editor and 32
  records are outstanding after 30 seconds without input. A new reader then loads at most about
  twice the document. Proton's rule, for comparison: squash at 500 updates, 250 for a sheet,
  keep half [V `SquashingConstants.ts`].
- **How.** Upload the sealed snapshot object, then append a `0x10` record. The relay accepts it
  only if `covers_seq` is above the current snapshot's and the named chain hash is right; this
  is the compare-and-swap. Of two clients racing, the later one fails and drops its snapshot.
- **Tail quota.** The relay refuses appends once the uncompacted tail exceeds 8 MiB and asks for
  a snapshot first (`snapshotRequired`). Any writer can produce one. This stops the CryptPad
  failure of a 3.8 GB log for 23 MB of content [V `cryptpad.md` 2.5].
- **Deletion.** Records with `seq <= covers_seq` of the newest snapshot may be deleted once the
  tail retention window has passed (default 30 days) and no pinned version needs them. Because a
  `yrs` snapshot merges with any older replica (3.4), a device that was offline for longer loses
  nothing. Which old snapshots survive is `versioning.md`'s retention rule (8.4).
- Compaction changes no keys.

#### 4.3.6 Joining, leaving, rotating

Ring operations are the e2ee draft's (`part4.md` 4.4 and 4.5); this table says what the
document does at each.

| Event | Ring | Document |
|---|---|---|
| Add a collaborator with history | Same lineage and epoch. A steward seals the lineage's epoch-0 temporal key once to the person's account epoch key (e2ee D5) | Nothing. The joiner fetches the latest snapshot and the tail |
| Add a collaborator "from now on" | Epoch +1 | A member device writes a `0x20` notice and a snapshot under the new epoch; earlier snapshots stay unreadable to the joiner |
| Remove a person, revoke or lose a device | Lineage +1, sealed to the remaining readers | A member device writes the `0x20` notice and a snapshot under the new lineage as one step; the relay then refuses the old lineage. The removed party keeps what it already had |
| The parent folder's ring changes lineage | The document ring is a child of the folder ring (cryptree); it must start a new lineage too before anyone writes again (e2ee draft rule 3 in 5.7, and its lazy cascade in 4.5) | Done by the first member client that opens the document |
| Scheduled rotation | Lineage +1 on the org's schedule (the e2ee draft proposes 90 days) | As for a removal |

A person added to a group whose steward is offline sees the document listed but cannot open it
until a steward's device seals the key ("waiting for a key"). The e2ee draft describes the same
state for every collection (4.8); the UI must say it.

#### 4.3.7 Presence and cursors

`kind 0x02`: the y-protocols awareness state (name, colour, cursor as a `yrs` sticky index),
sealed with the same keys, unsigned, never stored, padded to a fixed 192 bytes, at most five a
second. The relay learns who is connected to which document and when they are active, which it
would know from the connections anyway. Padding and batching are there because message sizes
and per-keystroke timing are a side channel.

#### 4.3.8 Comments, suggestions, public links

- **Comments** live in a second stream (`kind 0x03`): a small `yrs` document of threads whose
  anchors are sticky indexes into the main document. A separate stream lets the relay enforce
  "may comment but not edit" from the header alone. JMAP's `FileNodeRights` has no comment
  right (`mayRead`, `mayAddChildren`, `mayRename`, `mayDelete`, `mayModifyContent`,
  `mayShare` [V `draft-ietf-jmap-filenode-22.txt:488-526`]); Kin needs a vendor right for it.
- **Suggestions (track changes).** Yjs 14's attributions and changesets do not help a `yrs`
  product until `yrs` implements them, and they are pre-release anyway (`@y/y` 14.0.0-rc.30
  [V]). Build suggestions in the editor schema instead: insertion and deletion marks carrying an
  author and a time, with accept and reject as ordinary transactions. That works with any CRDT.
  Ship comments first.
- **Public links** follow the e2ee draft (5.9): the link key travels in the URL fragment, which
  browsers do not send, and the server gates downloads with a separate token. An edit link also
  registers a one-purpose "link device" signing key with the relay, so edits through the link are
  attributed to the link (`cryptpad.md` 10.4).

#### 4.3.9 Modes and the organisation hook (R14)

| Mode | Who is on the document ring | What the server can do |
|---|---|---|
| **Sealed** (default, confirmed) | Member devices (through their account rings) and recovery readers only. Stewards are member or admin devices, never the hub | Order, store, fan out, enforce rights by header, quotas, metadata audit (the e2ee draft's H0: who opened or wrote which document, when, how many bytes), legal hold of ciphertext |
| **Compliance key** (org opt-in; the e2ee draft's H2 "org reader agent", and H3a, a key service used only by privileged tools) | Also an org agent identity added from an epoch onward by signed org policy | The org's agent can read, export and journal document content from that epoch on. The hosting operator still cannot, if the agent runs on the org's side |
| **Hosted** (org or deployment opt-in; the e2ee draft's H4) | Also the deployment's host agent | Everything above plus server-side search, previews and thumbnails, conversion, WOPI office editors, server-side agents and mail-to-document |

- The hook is **membership, not a back door**. Kith's spec lists the hub as a possible key
  steward ("The steward is the hub, a group admin's device, or a threshold of admins",
  `spec/06-vault.md` 6.4 [V]); a hub that stewards keys can read, so sealed mode forbids it.
- The switch is a quorum-signed change to the org's policy root (the e2ee draft's settings block,
  5.10), which every member's client verifies and displays ("Readable by Example Org compliance
  service from 1 December").
- Turning it on exposes nothing earlier by itself: the agent receives keys from the new epoch
  onward. Turning it off is a removal, so a new lineage.
- Much "compliance logging" needs no decoding: access logs, share events and signed authorship
  of every record exist in sealed mode.
- The org agent and the host agent are just more relay clients linking `yrs` and `kin-doc-pm`
  natively. No second code path.
- The e2ee draft's H3b (members are not readers; every open asks an org key service to unwrap,
  as in Google's client-side encryption) also works with the relay unchanged, but it limits
  offline editing (R16) to however long the service lets a device cache a key. Its H5 (signed
  client events such as "opened", "exported", "printed") is emitted by the engine, not the
  island.

#### 4.3.10 Transport, fan-out and hosting modes (R18, R20, R21)

Because the relay keeps no document in memory, it has three stateless verbs:

| Verb | HTTP binding (first) | WebSocket binding (second) |
|---|---|---|
| append | `POST /collab/v1/docs/{doc}/records`, a batch of records, answered with their `seq` values | a binary frame |
| read since | `GET /collab/v1/docs/{doc}/records?after={seq}`; `GET .../snapshot` for the latest reference | a request frame |
| subscribe | One server-sent-events stream per engine for all open documents, `GET /collab/v1/events?docs=...`, each event `id: {doc}:{seq}`, records inline up to 16 KiB, hints above that; resume with `Last-Event-ID` | the socket |

- **Why HTTP first.** `client.md` decision 6 already runs JMAP over `fetch` with server-sent
  events read by streaming `fetch`, because a browser cannot set `Authorization` on a WebSocket
  handshake [V `client.md`]. The relay reuses that path. The WebSocket binding comes when
  `realtime.md` defines the shared socket (JMAP over WebSocket, RFC 8887, plus a document
  subprotocol); the frames carry the same records.
- **Order and durability come from Postgres, not from the bus.** The bus carries `(doc_id, seq)`
  hints; awareness records travel over the bus only. The default backplane and its adapters
  (NATS, AMQP, SNS with SQS) are `realtime.md`'s decision; the relay needs only "lossy is fine".
- **Small records stay inline in Postgres**; snapshots and renditions go to object storage
  through the normal blob path.
- **Serverless (R20).** The owner's remark checks out: AWS raised the on-demand Lambda timeout
  to 30 minutes on 2026-11-19 ("doubling the previous 15-minute limit for synchronous,
  asynchronous, and event source mapping (ESM) invocations"), after a 90-minute limit for
  asynchronous invocations on Lambda Managed Instances on 2026-09-09 [V AWS Compute Blog and
  What's New pages saved at `scratch-hosting/txt/lambda-30min-blog.txt`,
  `lambda-90min-whatsnew.txt`]. Lambda Web Functions cap one HTTP request at 900 seconds [V
  `doc-web-functions-configuration.txt`], and response streaming bills the full duration even
  after the client disconnects [V `lambda-streaming.txt`]. So an event stream on Lambda ends
  every 15 or 30 minutes and the client resumes from `Last-Event-ID`; editing correctness does
  not change, because catch-up is by sequence number. Whether a managed WebSocket service is
  cheaper there is `realtime.md`'s and `hosting.md`'s call.

| Hosting mode (R21) | Relay | Ordering | Hint fan-out | Push edge |
|---|---|---|---|---|
| Single box (the Docker image) | In the one process | Postgres | In-process broadcast | Same process |
| Cluster | Any instance, no affinity | Postgres | Postgres `NOTIFY` or a bus adapter | Every instance |
| Serverless | Function handlers | Serverless Postgres | A managed bus | Event streams that reconnect, or a managed WebSocket service |

### 4.4 What sealing costs, and the mitigation

| Lost on the server | Mitigation |
|---|---|
| Merging | Not needed: clients merge |
| Export and conversion | In the client: Markdown and HTML from the editor schema, DOCX with `docx-rs` 0.4.22 or npm `docx` 9.16.0 (both MIT), PDF with Typst 0.15.1 (Apache-2.0, Rust, compiles to WASM) or the browser's print. Hosted mode can do it on the server with the same Rust crates |
| Full-text search | The e2ee draft's client-side index (SQLite FTS5) whose segments are sealed objects synced between devices (D13); server-side search in hosted mode |
| Previews, thumbnails, link cards | The client that writes a rendition also uploads a sealed thumbnail |
| Server-side agents, mail-to-document, automations | The agent must be a reader of the ring (4.3.9) |
| Recovery | A user who loses every device keeps access only through a recovery reader (the e2ee draft's recovery kit, 4.7) or an org recovery agent |
| Trust in delivered code | A web client receives its code from the server it is supposed not to trust. CryptPad says so in its README; Nextcloud's manual says "E2EE is less secure in the browser, requiring you to fully trust the administrator" [V]. Mitigate with signed, reproducible bundles, a service worker that pins the shell, and installed clients; say it plainly (the e2ee draft's D18) |
| Metadata | The server still sees who shares what with whom, sizes and timing |

### 4.5 What must exist before sealed documents can ship

Sealed by default makes these prerequisites, not later work. All were checked in the local
Kith checkout (`/Users/carter/Code/kith`, v0.3.0) by the first draft and again by the e2ee
draft's gap list (`part4.md` 4.2, sixteen items); the ones collaboration depends on:

| Gap | Evidence | Why collaboration needs it |
|---|---|---|
| Browser devices have no exchange key | `crates/kith-hub/src/signup.rs:225` and `join.rs:362`: passkey devices are created with `xkey: None` [V] | Nothing can be sealed to a web user. The e2ee draft proposes an `xkey` from the WebAuthn PRF extension |
| Browser devices have no key that can sign a stream of records | A passkey needs a gesture per signature | A software device key (Ed25519) enrolled once by the passkey, as the e2ee draft's 5.8 proposes |
| Shares are not authenticated | `docs/roadmap.md:420`: "the vault's `SealedBox` has no sender authentication" [V] | A relay could plant a key it knows. Shares must be signed grants (e2ee draft 5.7) |
| HPKE-shaped, not RFC 9180 | `docs/roadmap.md:310`; `vault.rs:75-76` [V] | Interoperability and review |
| No vault in WASM; `kith-core` does not build for wasm32 as shipped | `kith.md` 1.4 | The vault must run in the engine worker |
| No membership log | e2ee draft gap 11 | Clients must see who can read (4.3.4, 4.3.9) |
| Dynamic groups need an online steward | `spec/06-vault.md` 6.4 [V] | "Waiting for a key" states in the UI (4.3.6) |

If this work is late, the honest fallback is to hold collaborative documents back, not to ship
them readable: the owner chose sealed by default. A deployment that runs in hosted mode can turn
them on earlier, because its host agent is a reader by design.

---

## 5. The editor in a Rust/WASM client

The owner has settled the shape: JavaScript editor islands (ProseMirror through Tiptap, and
PDF.js) inside the Rust/WASM app; everything else in Rust, the CRDT and sync core included.
This section records the evidence and then works out what that decision requires, mainly a
`yrs` binding that does not exist yet.

### 5.1 Options

| Option | State on 2026-11-22 [V] | Verdict |
|---|---|---|
| **ProseMirror** (`prosemirror-view` 1.43.0, MIT) through **Tiptap** (`@tiptap/core` 3.35.0, MIT) | Largest ecosystem; used by Nextcloud Text. Its collaboration extensions sit on `y-prosemirror` 1.3.7 and `@tiptap/y-tiptap` 3.3.1, which need `yjs`; Tiptap's comments, version history and AI are paid platform features [V tiptap.dev via search]. Kin uses the core and its own collaboration extension | **Chosen** (owner decision 3) for rich documents |
| Lexical 0.53.0 (MIT) with `@lexical/yjs` | What Proton Docs ships, sealed, at scale | Not chosen. Its binding is JavaScript on `yjs` too |
| **CodeMirror 6** (`@codemirror/view` 6.43.15, MIT) | The standard for code and Markdown; `y-codemirror.next` 0.3.6 binds it to `yjs`, and its main branch has moved to the Yjs 14 API (`@y/y`) [V source] | **Recommended for Markdown and plain text** (D21), subject to the owner's yes |
| BlockNote 0.57.0 | MPL-2.0 core; DOCX and PDF exporters and multi-column are "GPL-3.0 OR PROPRIETARY" | No. CryptPad chose it for its new Notes |
| Milkdown 7.23.0 (MIT) | Markdown-first ProseMirror | Possible base for notes; smaller community |
| Slate 0.147.4 (MIT), Quill 2.0.3 (BSD-3, last release 2024-11) | React-bound; stagnant | No |
| `ywasm` (yrs's JavaScript bindings) under a ported `y-prosemirror` | No editor binding targets it; its observers are "incompatible with yjs" [V parity table] | No; see D19 |
| **Rust-native editors**: `taino-edit` 0.7.0 ("Native Rust WYSIWYG rich-text editor framework for Leptos and Dioxus"), `kode-doc` 0.5.5, `canvist` 0.2.1, `gpdoc` (first published today) | Young, small, no IME or accessibility record; `taino-edit` has 465 downloads in 90 days [V crates.io] | Not credible yet. Re-check in 2027 |
| Rust core driving contenteditable: element-hq/matrix-rich-text-editor | Rust model with WASM and mobile bindings; a chat composer, "still in an early stage" | Proof the pattern works; not a document editor |
| `prosemirror` 0.5.2 (a Rust implementation of ProseMirror's document model and transforms, 2026-06-01), `prosemirror-yjs-html` 0.2.1 (renders ProseMirror-shaped `yrs` documents to HTML, 2026-11-03) | Young; 935 and 73 downloads in 90 days [V crates.io] | Useful references for 5.4 and for renditions; not dependencies to lean on |
| **EditContext API** | Chrome and Edge 121+; Firefox no (bug 1904161); Safari no (WebKit 269922); still marked experimental [V MDN browser-compat-data 8.1.10] | Cannot be the only input path |
| Canvas-rendered (egui 0.37, Vello with Parley 0.13, Makepad, GPUI) | Text layout in Rust is good; input methods, selection, screen readers and mobile keyboards are not solved on the web without EditContext | Not for text documents |

A rich-text editor is IME composition, bidirectional text, selection, clipboard, drag and drop,
spell-check, accessibility, mobile keyboards, tables and undo. ProseMirror and CodeMirror have
about a decade each in those. The Rust client hosts an editor; it does not become one.

### 5.2 The island

```
Leptos shell (main thread, client.md decision 1)
  <kin-editor> component
    └─ <iframe sandbox="allow-scripts">, a document on the editor origin served with
         Content-Security-Policy: default-src 'none'; script-src 'sha256-…' 'wasm-unsafe-eval';
           style-src 'sha256-…'; img-src blob: data:; font-src data:; connect-src 'none'
         Tiptap/ProseMirror or CodeMirror (JS) ── editor plugin (JS, thin)
           └─ kin-doc-pm / kin-doc-cm (Rust → WASM): a yrs replica of this one document,
              the binding, the undo manager, cursor positions
         MessagePort, handed over by the shell, connected to the engine worker:
           yrs update bytes both ways, awareness bytes, decrypted image bytes, commands, theme tokens
engine worker (client.md decision 4): the device's yrs replica, keys, relay client, SQLite on OPFS
```

- **What the island can touch.** The plaintext of the one open document, and nothing else: no
  keys, no tokens, no storage (an opaque origin has none) and no network (`connect-src 'none'`,
  which also keeps R4's promise for remote images in documents). This is Proton's arrangement
  ("presented by Docs in a sandboxed iframe" [V]) and `client.md`'s pattern for mail frames
  (decision 8: an opaque-origin iframe whose document carries its own CSP header).
- **Loading.** The shell passes the WASM bytes over `postMessage` and the island instantiates
  them (`'wasm-unsafe-eval'`), so the island needs no fetch. Scripts are pinned by hash. Images
  arrive as bytes from the engine; the island makes its own `blob:` URLs.
- **Two replicas, one device.** On attach the engine sends the document's state as one update;
  the island answers with what the engine lacks (state-vector difference); afterwards both send
  incremental updates, each side tagging its own so it does not echo them. Local typing never
  waits on the engine, which may run in another tab (`client.md` decision 5). Undo runs in the
  island's `yrs` undo manager, scoped to local edits.
- **Input method safety.** Remote updates that arrive while the editor is composing (ProseMirror's
  `view.composing`) are held until the composition ends [I].
- **One editor bundle for compose and documents.** `client.md` puts the mail compose editor (the
  same ProseMirror class of library) on the main thread. Use one editor build for both, and move
  compose into the same sandboxed island when documents ship, so that the largest JavaScript
  dependency in the product is contained in one place. This is a recommendation to `client.md`,
  not a blocker.
- **Lazy.** The island loads only when a document opens; mail pays nothing for it.
- **Skinning (R10).** The island takes the host theme's CSS custom properties as tokens over the
  port.
- **Size.** `yrs` alone is 98 KB brotli in WASM [M]; with the binding and JSON glue the island's
  WASM should stay under about 200 KB brotli [I, to measure]. Tiptap's JavaScript is extra and
  should be measured in the first spike.

### 5.3 Recommendation per document kind

| Kind | Editor | CRDT shape | Rendition (the FileNode blob, D20) | Notes |
|---|---|---|---|---|
| (a) Notes | CodeMirror 6 with live-preview decorations (D21); fallback ProseMirror with a one-block plain-text schema | One `Y.Text` holding the Markdown | `text/markdown`, byte-exact | `product.md` 5.6: a note is a Markdown file in a Notes folder. Editing in Kin must not rewrite the user's Markdown |
| (b) Rich documents | Tiptap/ProseMirror, full schema with tables and images | `Y.XmlFragment`, a `Y.Map` for metadata, comments in a second stream | `text/html`, one self-contained file | Images are sealed blobs referenced by id, never inlined in updates |
| (c) Plain text, Markdown files | CodeMirror 6 | One `Y.Text` | The file itself | Ship first: it exercises the whole relay with the smallest binding |
| (d) Whiteboards, later | Excalidraw 0.18.1 (MIT) in an island | `Y.Map` of elements, last writer wins per element | SVG or PNG export | tldraw's licence forbids production use without a key [V]. The binding is again Kin's, in Rust |
| (e) Spreadsheets, later | IronCalc 0.9.1 engine in Rust (in the engine worker); grid in Rust or an island | `Y.Array` of row ids, `Y.Array` of column ids, `Y.Map` of cells keyed `(rowId, colId)`; each client recalculates | XLSX, written by IronCalc | Univer keeps collaboration and XLSX in its commercial server [V]; HyperFormula is GPL-3.0 [V] |

### 5.4 The binding Kin has to write (D19)

No crate binds `yrs` to ProseMirror or CodeMirror: a crates.io search for "prosemirror" (86
results) and for "yrs prosemirror" turned up model crates and HTML renderers, not a binding
[V 2026-11-22]. What there is to port, both MIT:

| Source | Files | Lines [M] |
|---|---|---|
| `y-prosemirror` 1.3.7 (npm tarball) | `plugins/sync-plugin.js` 1,306; `lib.js` 440 (position mapping, conversions); `plugins/cursor-plugin.js` 267; `plugins/undo-plugin.js` 125; others 54 | 2,192 |
| `y-codemirror.next` (GitHub main, already on the Yjs 14 API) | `y-sync.js` 329; `y-remote-selections.js` 337; `y-undomanager.js` 157; `index.js` 48 | 871 |

How `y-prosemirror` works, and so what the port does: on a local transaction it walks the new
ProseMirror document against the `Y.XmlFragment` and writes the differences, skipping unchanged
nodes through a node-to-type map; on a remote change it rebuilds the changed nodes, replaces the
document content (unchanged nodes are reused by identity, so ProseMirror's view redraws only
what changed) and restores the selection from relative positions [V `sync-plugin.js` 1.3.7:
`_typeChanged` at 592-640, `updateYFragment` at 1145]. It has no check for an active input-method
composition (no `composing` anywhere in the file [V]), so the hold described in 5.2 is new
behaviour for the port.

The split [I]:

| Side | Does |
|---|---|
| JavaScript plugin in the island (a few hundred lines) | Hands each transaction's changed ranges to WASM as ProseMirror JSON; applies the node JSON that comes back for remote changes; draws remote cursors as decorations; routes undo and redo keys to WASM |
| `kin-doc-pm` in Rust | JSON-to-`yrs` diff (the `updateYFragment` logic); `yrs` events to changed-node JSON; absolute ProseMirror positions to and from `yrs` sticky indexes; undo scope and origins; schema checks |

The `yrs` 0.28.2 API has what this needs: `XmlFragmentRef`, `XmlElementRef`, `XmlTextRef` with
formatting attributes, `XmlEvent` and `XmlTextEvent`, `DeepObservable::observe_deep`,
`StickyIndex`, and `UndoManager::with_options` (on wasm, `UndoManager::new()` and
`Options::default()` are compiled out, so the caller supplies a clock)
[V `yrs-0.28.2/src/types/xml.rs`, `sticky_index.rs:45,155`, `undo.rs:121,130,348,804`].

Why the logic belongs in Rust rather than in JavaScript over `ywasm`: the same crate then runs
natively in the engine and on the server, for importing DOCX, HTML or Markdown into a document,
for restoring a version as a forward edit, for the hosted mode's server-side agents, and for
robots that edit documents (7.2). One implementation, tested once.

Testing: replay recorded ProseMirror transaction traces through both `y-prosemirror` with `yjs`
and `kin-doc-pm` with `yrs`, and compare the resulting documents and update streams; then
property tests with random concurrent edits across three peers, checking convergence; fuzz the
JSON boundary. The interop result in 3.2 (`yjs` 13.6.33 and `yrs` 0.28.2 exchanging
ProseMirror-shaped fragments) is what makes `yjs` usable as the oracle. `yjs` is a test
dependency only.

Effort [I]: six to ten engineer-weeks for ProseMirror (sync, cursors, undo, tests), two to three
for CodeMirror. This is the largest new risk in the design (section 10).

---

## 6. Office documents and PDFs

### 6.1 What the others do

| Product | DOCX, XLSX, PPTX, ODT | PDF | Sealed? |
|---|---|---|---|
| **Nextcloud** | Nextcloud Office is Collabora Online: LibreOffice runs on the server and sends rendered tiles; integration is WOPI. Since Hub 26 Spring (2026-06-09) Euro-Office is a second choice [V heise 2026-06-09]. Nextcloud Text is a Tiptap editor for Markdown [R] | PDF.js viewer [R] | No. End-to-end encrypted folders are read-only in the browser [V] |
| **ONLYOFFICE / Euro-Office** | The editor engine (`sdkjs`, `web-apps`) runs in the browser; the document server converts with `x2t` and coordinates co-editing. AGPL-3.0 with section 7 terms on logo and trademarks. Euro-Office is the fork announced 2026-03-27 by Nextcloud and IONOS; ONLYOFFICE alleged licence violations on 2026-03-30 and suspended its Nextcloud partnership; Nextcloud says notices were added and the matter is settled [V onlyoffice.com blog, heise] | Viewer and form filling [R] | Not as shipped |
| **CryptPad** | Runs the Euro-Office 9.3 editor entirely in the browser with `x2t` compiled to WASM; CryptPad code stands in for the document server; a full encrypted checkpoint every 100 changes; three corruption fixes in two years [V `cryptpad.md` 2.6; `cryptpad/onlyoffice-editor` and `onlyoffice-x2t-wasm` READMEs] | Viewer | Yes |
| **Proton** | Docs imports and exports DOCX [R]; Sheets (2025-12) imports CSV and XLS [V press] ; native formats are Yjs documents | Viewer in Drive [R] | Yes |
| **Zoho** | Writer, Sheet, Show: proprietary server-side editors that import and export Office and ODF; Zoho Sign for signatures [R] | Server-side | No |

### 6.2 Which pieces run entirely in the browser

| Piece | Licence, version [V] | In-browser? | Notes |
|---|---|---|---|
| **PDF.js** | Apache-2.0; `pdfjs-dist` 6.5.438 (2026-11-01) | Yes | Viewing, text selection, search; editor for free text, ink, highlight, stamp and drawn or typed signatures; comment sidebar; AcroForm filling; merge, extract, reorder and delete pages; "Digital Signature and Certificate verification" since 6.2.108. It does not create cryptographic signatures. Run with scripting off and local fonts for R4 |
| **EmbedPDF** | Apache-2.0 viewer and engine on a PDFium fork; its `cloudpdf/server` is Fair Core Licence; `@embedpdf/core` 3.3.0 | Yes | Annotate, fill and build forms, sign fields, check signatures, true redaction |
| `pdfium-render` | MIT OR Apache-2.0, 0.9.6; needs a PDFium WASM build | Yes | Rust bindings |
| **hayro** | Apache-2.0 OR MIT, 0.9.0 (2026-11-02) | Yes, pure Rust | Read-only renderer; author: renders "almost any PDF" that Chrome or Firefox render. Fits thumbnails in the Rust core. No selection or annotation UI |
| MuPDF.js | AGPL-3.0-or-later, 1.28.6 | Yes | Licence rules it out |
| `pdf-lib` | MIT, 1.17.1 from 2021 | Yes | Unmaintained |
| `lopdf` 0.47.0 (MIT), `krilla` 0.8.2, Typst 0.15.1 (Apache-2.0) | - | Yes | Rust PDF manipulation and generation; the path to PAdES signing and to PDF export |
| **Collabora Online** | MPL-2.0 | **No**: server renders; WOPI | Collabora shipped an offline desktop "Collabora Office" in 2025-11; a browser-side WASM build was shown in 2023 and I found no supported release [V search; not found is not proof] |
| **ONLYOFFICE / Euro-Office client-side** | AGPL-3.0 plus terms | Yes, with CryptPad's glue and `x2t` WASM | The only proven sealed full-fidelity Office editor |
| **LibreOffice WASM** (ZetaOffice; `zetajs` 1.2.0, MIT, 2025-05-30) | MPL-2.0 engine | Yes | About 50 MB to download even with Brotli, about 800 MB of RAM, needs cross-origin isolation headers [V filestash.app 2026-05-25]. No realtime collaboration |
| **Univer** | Apache-2.0 core, 1.6.0 | Editing yes | "Server SDK adds backend services for real-time collaboration, edit history, and Office file import and export"; commercial [V README] |
| **IronCalc** | MIT OR Apache-2.0, 0.9.1 | Yes, Rust | Engine plus XLSX reader and writer |
| `mammoth` 1.13.0 (BSD-2), `docx` 9.16.0 (MIT), `docx-rs` 0.4.22 (MIT), `calamine` 0.38.0, `rust_xlsxwriter` 0.104.0 | - | Yes | DOCX to HTML preview; DOCX writing; XLSX reading and writing |
| `pandoc-wasm` 1.1.0 | GPL-2.0-or-later | Yes | Licence: optional separate module at most |
| **WOPI** | Protocol | **No by design**: the editor's server fetches the file with a token | Hosted mode only |

### 6.3 Recommendation

1. **Files first (R5).** PDFs and Office files are sealed blobs in the file tree with sharing.
   View PDFs with PDF.js in its sandboxed island (owner decision 3); annotate and fill forms
   there; each save is a new sealed version (a file version in `versioning.md`'s sense).
   Thumbnails from hayro in the Rust core. Run PDF.js with scripting off and bundled fonts, so a
   PDF cannot call out (R4).
2. **Preview Office files client-side**: DOCX through `mammoth`, XLSX through IronCalc or
   `calamine`. PPTX has no good small renderer; offer download.
3. **Kin's own documents and sheets** are the collaborative types of section 5, with import
   from and export to DOCX, ODT, XLSX, Markdown, HTML and PDF done in the client (in hosted
   mode also on the server, with the same crates).
4. **Full Office fidelity is an optional container, not core, and only in hosted mode**:
   Collabora Online over WOPI (MPL-2.0, mature; the server sees plaintext, which an org in
   hosted mode has chosen). This matches `product.md`'s advice to integrate an Office editor
   rather than build one. The client-side ONLYOFFICE or Euro-Office editor that CryptPad uses is
   the only sealed full-fidelity option, but it is AGPL-3.0 with disputed extra terms and the
   owner has ruled AGPL out; Kin should not ship or document it.
5. **PAdES signing** is a later Rust feature (`lopdf` incremental update plus a CMS
   signature); neither PDF.js nor Kin's first release needs it.

Strongest alternative: make LibreOffice WASM the sealed-mode editor. It loses on the 50 MB
download, 800 MB of memory, the lack of co-editing, and its need for cross-origin isolation,
which `client.md` decision 7 rules out for the shell.

---

## 7. Wave's other ideas, judged

### 7.1 Federation

Wave: each wavelet has one hosting provider; other providers mirror it and forward their
users' operations to the host. Sound topology, wrong trust: the host transforms and reads.

For Kin [I]:

- **Home relay per document.** The document lives on its owner's deployment. A collaborator
  from another deployment is a `did:kith` like any other: a self-certifying identity that
  needs no account on the home deployment. Their **client** connects to the home relay,
  proves control of a device in their KEL and joins. No server-to-server operation exchange,
  no transformation, nothing for the home relay to read.
- **The share notice** is the server-to-server part: so that the document appears under
  "Shared with me" on the collaborator's own deployment. That is what Open Cloud Mesh
  standardises: it "handles interactions only up to the point where the Receiving Party is
  informed of their access to the Resource" [V draft-08 abstract]. Draft-08 has discovery at
  a well-known URI, HTTP Message Signatures, a `webapp` protocol by which the sender's
  application is opened for the recipient, and an "OCM Encryption Schemes" registry with one
  entry, `ocm-pgp` [V]. A companion working-group draft uses MLS for federated groups so
  that "files shared with a group can optionally be encrypted" [V
  draft-ietf-ocm-mls-federated-groups-01]. Implementing OCM also gives plain file sharing
  with Nextcloud, ownCloud and CERNBox.
- **Mirroring later.** Because records are sealed, signed and hash-chained, any relay can
  store a copy, as Wave's remote providers did. With a CRDT inside, a second relay is safe.
  That is where Sedimentree-style sync of opaque history becomes useful.
- **Matrix** (spec v1.19 [V]) could carry the records; Matrix-CRDT does Yjs over rooms [V].
  It loses: room state resolution and per-event overhead for a stream that is already
  ordered and opaque, and a second identity system beside Kith.
- **AT Protocol** repositories are public, signed Merkle trees. Kith's policy DAG already
  borrows that shape [V Kith prior-art]. Not a model for private co-editing.

### 7.2 The rest

| Wave idea | Verdict | Kin form |
|---|---|---|
| Hash-chained signed history | **Keep** | 4.3.3 to 4.3.4, with signatures by user devices instead of providers |
| Threaded conversation as a document (blips, inline replies) | Keep for comments; not for mail | Comment threads anchored in documents. Mail stays RFC 5322 and JMAP so it interoperates |
| Playback | Keep, coarse by default | Walk the snapshot chain; fine-grained replay while the tail log is retained. Done in the client |
| Robots | Keep | An agent is a principal with a device key (`kith device add --kind agent` [V Kith README]) that someone adds to a document. It links `yrs` and `kin-doc-pm` natively, speaks the relay protocol, and can expose document tools ("read section", "insert paragraph", "comment") over MCP [R]. In sealed mode nothing can act on a document whose ring it is not on; the org's compliance agent of 4.3.9 is such a robot |
| Gadgets | Later | Sandboxed iframes with a sub-document (`yrs` subdocument or a map) as shared state and a `postMessage` API, declared as a contribution in the suite manifest (R15, 8.7), with no network unless approved (R4) |
| One data model for mail and documents | **Drop** | This is what the retrospectives blame. Share the substrate instead: file tree, blobs, Kith sharing, the sealed formats, change feed, relay |
| Character-by-character live typing | Drop as a goal | Flushing four times a second is enough and leaks less |
| "A spec, a protocol and implementations" | Keep | Publish the record format and relay as a short normative spec with test vectors and a Python reference, as `conventions.md` 3.4 prescribes |

---

## 8. How it fits the suite

### 8.1 Where documents live (D20)

A collaborative document is a **JMAP FileNode** of type `File` (`draft-ietf-jmap-filenode-22`,
which `jmap.md` makes the files protocol). It sits in folders and is listed, moved, shared and
trashed like a PDF.

- **The blob is the open-format rendition**: the Markdown of a note or `.md` file, the text of a
  `.txt` file, a self-contained HTML file for a rich document, XLSX for a sheet later. It is
  sealed like any file in sealed mode. A client that knows nothing of realtime (a JMAP FileNode
  client, WebDAV in hosted mode, a backup tool, the local bridge of the e2ee draft) sees an
  ordinary file.
- **The collaboration state is a vendor property** under a capability such as
  `https://kin.example/ns/jmap/doc` (the placeholder pattern of `jmap.md` 3.4):

```
kinDoc: {
  docId:              Id,                   relay document id
  kind:               "markdown" | "text" | "rich" | "sheet" | "board",
  crdt:               "yrs-1",              CRDT and encoding generation
  schema:             String | null,        editor schema id and version, for "rich"
  ringId:             String,               the document's keyring (e2ee draft 4.3)
  headSeq:            UnsignedInt,          server-set: relay head
  snapshot:           { objectId, coversSeq, chainHash } | null,   server-set from the newest 0x10 record
  renditionCoversSeq: UnsignedInt           which state the blob renders
}
```

- **Save points write the rendition**: when a version is named, when the last editor leaves (30
  seconds idle), and at most every ten minutes during a long session [I]. The write is a
  conditional replace of the blob, `If-Match` on the old `blobId` as the FileNode draft requires
  servers to support (section 5.1: "The server MUST support If-Match ... on PUT and PATCH" [V
  `draft-ietf-jmap-filenode-22.txt:1480-1500`]), and only when the writer's state is newer than
  `renditionCoversSeq`. A losing writer drops its rendition; the next save point catches up.
- **Edits made by other tools are merged, not lost.** When a Kin client finds a blob that no save
  point wrote (its hash matches no rendition record), it imports it: for Markdown and text, a
  text diff (`similar` or `imara-diff`) between the last rendition and the new bytes, applied to
  the `Y.Text` at the head, which merges with concurrent edits and keeps the user's bytes; for
  HTML, a parse into the editor schema and a block-level diff by `kin-doc-pm`, recorded as an
  ordinary edit. In hosted mode the host agent does this on the server.
- **Relay tables** [I]: `doc_head(doc_id, seq, chain_hash, lineage, epoch, snapshot_object,
  covers_seq)`, `doc_record(doc_id, seq, kind, device, chain_hash, record bytea null,
  received_at)` (the record bytes go, the hash stays, 4.3.4), `doc_snapshot(doc_id, object_cid,
  covers_seq, parents cid[], rendition_cid, device, created_at, pinned)`.

Strongest alternative: the first draft's design, where the blob is the CRDT snapshot. It is
simpler (one write per compaction, no import path) but every tool outside Kin, and every file
version, then holds bytes only Kin can read, and it contradicts `product.md`'s "notes are plain
files the user can open with any Markdown tool".

### 8.2 Permissions and keys

| Layer | Mechanism |
|---|---|
| Who may read, write, comment, share | Kith: Cedar policies over the FileNode tree, the same engine as every other Kin action. FileNode `shareWith` is the storage form; rights inherit down folders ("the union of the rights granted ... on the node and on all its ancestors" [V draft section 6]) |
| Who can decrypt | The document's collection ring, a child of its folder's ring (the e2ee draft's cryptree, `part4.md` 4.3 level 4). Sharing a folder shares its ring; a document shared on its own gets a seat on its own ring |
| Enforcement on the relay | Rights by Cedar from the token; epoch from the record header; nothing from content |
| Verification by clients | Signatures, chain, and (once `e2ee.md` adds it) the `rights` field of the signed reader list (4.3.4) |
| Delegation | A Kith delegation gives a token; in sealed mode the delegate also needs a seat on the ring, sealed by a steward |
| Removal | Policy change at once on the relay; a new lineage for future content (4.3.6) |

### 8.3 Offline (R16)

`offline.md` owns the mutation queue and conflict policy for every type; for documents the
CRDT is the policy, and this is the mechanism:

- The engine keeps, in its SQLite store on OPFS (`client.md` decision 4, encrypted as its 3.8
  describes), per document: the latest decoded state, the last applied `seq` and chain hash, and
  an **outbox of local `yrs` updates not yet acknowledged**. Updates are sealed only when sent, so
  the outbox is plaintext under the device's local cache key, never under a ring epoch that may
  have moved.
- On reconnect: read records after the last `seq` (or the newest snapshot if the tail is gone),
  apply, then seal and send the outbox under the current epoch. `yrs` merges whatever happened
  meanwhile; there is no conflict to show.
- If the user was removed while offline, the relay refuses the outbox. The client keeps the
  edits as a private copy and says so ("Your access ended on 3 December; your unsent changes
  are saved as a copy").
- Which documents are kept offline (pinned, recent, all notes) is the manifest's offline policy
  (8.7, `offline.md`).
- Several tabs: each tab's island is a peer of the one engine; nothing else changes.
- File-tree changes made offline are queued JMAP calls with conditions (`ifInState` from RFC 8620,
  or per-object `ifUnchangedBy` from `draft-ietf-jmap-conditional-03` [V `jmap.md`]); a
  conflict becomes a conflicted copy, as in every sync client.

### 8.4 Versions and named snapshots (R17), and the split with `versioning.md`

| Question | Owner | Answer for collaborative documents |
|---|---|---|
| What is a document version? | this report | A **save point**: the rendition blob plus a `0x10` snapshot reference that names its parent snapshots and the chain hash it covers. The references form a signed, content-addressed DAG per document: commits are snapshot references, trees are (rendition, snapshot), tags are `0x11` labels. That is the "something like git" the owner asked for, at the granularity users see |
| When is one made? | this report | At each save point (8.1), before a restore, and before an external import |
| How are versions listed, compared, restored through the API? | `versioning.md` | Through its version API. `draft-ietf-jmap-object-history-04` (2026-11-15) already extends `Foo/get` with `includeReplaced`, `historyBefore` and `historyLimit`, gives each version an `objectHistory` record, and restores through `Foo/set` [V draft sections 3 to 5]. If `versioning.md` adopts it for FileNode, every save point is a FileNode version and any object-history client lists document versions with no Kin-specific code |
| Which automatic versions survive? | `versioning.md` (retention buckets) | Named versions are pinned and exempt. The relay tail behind a pinned version is kept with it |
| How long is fine-grained history kept? | this report | The relay tail: 30 days by default (an org setting), for playback by edit and by author |
| What does restore do? | this report | A **forward edit**: load the old snapshot beside the head, compute the difference with `kin-doc-pm`, and apply it as a normal transaction. History is never rewritten; collaborators see an ordinary change |
| How is a diff shown? | this report | In the client, from the two decoded versions (a document diff from `kin-doc-pm`, or a text diff of the renditions) |
| Who wrote what? | this report | From record signatures (device to DID), not from the CRDT. Per-character attribution would need Yjs 14's attributions in `yrs` |
| Erasure, legal hold, crypto-shredding | `versioning.md` and `e2ee.md` | Constraint from this side: erasing a version deletes its snapshot and rendition objects and the tail up to it; ending a lineage and destroying its keys makes every record of that lineage unreadable |
| Git itself? | `versioning.md` | Not for document bodies: binary CRDT state, sealed, rewritten by compaction. A document's history can be exported later as a bundle of sealed objects (a CAR file) or as a git repository of renditions |

### 8.5 Export to open formats

- On demand in the client: Markdown, HTML, DOCX, ODT later, PDF.
- **At rest, automatically**: the rendition is the FileNode blob (8.1), so the open-format copy
  exists for every document at every save point. It is what a non-Kin tool, a backup or the
  compliance agent reads, and it answers "what if Kin goes away": Skiff's users had six months
  [V].

### 8.6 Notes, tasks, calendar, contacts

| Data | Sync | Why |
|---|---|---|
| Notes | The document relay, as Markdown documents (8.1) | Text edited offline on several devices is the CRDT case. Until the relay ships, `client.md`'s first-release rule applies (last writer wins per note plus a conflicted copy); the switch later is additive because the file stays a Markdown file |
| Long text inside other objects (an event's or task's description) | Plain property; a linked document later if people ask | Rarely edited concurrently |
| Tasks, calendar events, contacts | JMAP objects (JSCalendar, JSContact, the new task-list draft). When sealed, the server cannot apply per-property patches, so the client merges three ways per property against its cached base and writes back conditionally | Fields are independent; conflicts are rare; scheduling, free/busy and uniqueness need a server that decides, which a CRDT does not provide [V Loro "When Not to Use CRDTs"]. `offline.md` owns the per-type rules |
| Order within shared lists | A fractional index per item, last writer wins | No sequence CRDT needed |
| Folder tree | JMAP FileNode | Server-authoritative; moves are validated |
| "Something changed" for all of the above | The same push channel (`realtime.md`) | One fan-out system |

### 8.7 App manifests (R15)

`offline.md` designs the suite manifest and the Web App Manifest generated from it. A
collaborative document type is a contribution to it; the fields it needs [I]:

```json
{
  "contributes": {
    "documentTypes": [{
      "id": "com.cartertech.kin.doc.markdown",
      "fileExtensions": [".md"], "mediaType": "text/markdown",
      "crdt": "yrs-1", "shape": "text",
      "editor": { "island": "islands/markdown/index.html",
                  "wasm": "islands/markdown/kin_doc_cm_bg.wasm",
                  "integrity": "sha256-…" },
      "renditions": ["text/markdown", "text/html", "application/pdf"],
      "offline": { "keep": ["pinned", "recent:30d"], "outbox": "always" }
    }],
    "gadgets": []
  }
}
```

The shell uses it to choose the island for a file, to precache the island and its WASM, and to
check the island's integrity before handing it a document. Gadgets (7.2) are declared the same
way, with their requested capabilities.

### 8.8 GraphQL (R19)

`api.md` owns the GraphQL surface. For documents a resolver can return what the server can
read: FileNode metadata, the `kinDoc` property, the version list, share lists and activity. In
sealed mode it cannot return content, comments or labels, because they are sealed. In hosted
mode the host agent can expose the rendition's text. The relay records themselves are binary and
stay on the relay endpoints, not in GraphQL; a GraphQL subscription "document changed" can ride
the same backplane hints.

---

## 9. Build order

The app order is `product.md`'s (mail, files, calendar with contacts, notes, tasks). Sealed by
default means the e2ee foundation (device keys in browsers, signed shares, rings, the
membership log; 4.5) exists before any of this, because mail needs it first.

| Phase | Deliver | Depends on | Done when |
|---|---|---|---|
| 0 | With the Files app: sealed files and folders with sharing, the PDF.js island, hayro thumbnails, DOCX and XLSX previews | e2ee foundation; Files app | A shared PDF opens, is annotated and saves a new sealed version; the PDF island makes no network request in a test |
| 1 | With the Notes app: **relay v1** (HTTP binding), the record spec with vectors and a Python reference, `kin-doc-cm` and the CodeMirror island (D21), Markdown notes as FileNodes with renditions (8.1), presence, outbox, compaction, external-edit import | Phase 0 | Two browsers and one offline browser converge; the log stays under twice the snapshot; a forged chain hash fails loudly; a note edited by an outside Markdown tool merges without losing either side |
| 2 | **Rich documents**: `kin-doc-pm` with differential tests against `y-prosemirror`, the Tiptap island, images as blobs, the comment stream, save points and named versions through `versioning.md`'s API, restore, client export to Markdown, HTML, DOCX and PDF | Phase 1; `versioning.md` API | A 100-page document loads from its snapshot in under 100 ms on a mid-range phone, download excluded; the binding passes the oracle traces |
| 3 | Organisation modes for documents: the compliance key (org agent on rings from an epoch), hosted mode (host agent: server search, previews, Collabora over WOPI as an optional container), public links, scheduled rotation, client search index segments | e2ee hooks | In sealed mode the relay's database and bucket hold no plaintext; removing a member makes new content unreadable to them in a test; the agent appears in every member list |
| 4 | WebSocket binding on `realtime.md`'s socket; suggestions as schema marks; agents and MCP tools over the relay | `realtime.md` socket | - |
| 5 | Sheets on IronCalc; whiteboard on Excalidraw | Phase 2 | - |
| 6 | Federation: Open Cloud Mesh share notices; foreign `did:kith` clients on the home relay; relay mirroring | OCM draft maturity | A user on deployment B edits a document homed on deployment A |

---

## 10. Risks, assumptions, open questions

### Risks

1. **The `yrs` editor binding is new code** (5.4). It is the one piece nobody has shipped. Mitigate
   with the oracle tests against `y-prosemirror`, a spike in phase 1 on the smaller CodeMirror
   binding, and a time box: if the ProseMirror port is not converging after the estimate, the
   fallback is `yjs` plus `y-prosemirror` inside the island with `yrs` everywhere else, which
   the interop test supports, but which needs the owner to relax decision 3.
2. **The e2ee foundation is a prerequisite** (4.5). Without it there are no sealed documents, and
   the owner has ruled out shipping them readable.
3. **`yrs` is one small team** (Sypytkowski, Jahns, Waidhofer); its alignment with Yjs 14
   (attributions, changesets) is unknown. Pin the encoding generation in `kinDoc.crdt`, keep
   the relay CRDT-agnostic, and keep Loro as the fallback (3.1). `yrs` 0.28 already defaults to
   53-bit client ids, which is the Yjs 14 width; the `small-client` feature is for "yjs (pre
   v14)" [V `yrs-0.28.2/src/lib.rs:15-17`].
4. **Browser-delivered code** weakens every end-to-end claim (4.4).
5. **A member with write access can corrupt a document**, and the relay cannot tell. Version
   history and signed authorship are the remedy.
6. **Log growth** if clients do not compact. The tail quota of 4.3.5 enforces compaction.
7. **Rendition races and lossy imports** (8.1). Two save points can race (the loser retries
   later), and importing an HTML file edited outside Kin into a rich document is lossy. Markdown
   and text imports are exact.
8. **Licence traps**: json-joy (AGPL), BlockNote XL packages (GPL), tldraw (key required),
   HyperFormula (GPL), MuPDF (AGPL), ONLYOFFICE and Euro-Office (AGPL plus disputed terms),
   Univer's server (commercial), `@y/redis` (AGPL or proprietary).
9. **Metadata**: sealed mode still reveals the collaboration graph and activity timing.
10. **Serverless streams** end every 15 or 30 minutes on Lambda and are billed for their whole
    duration (4.3.10). Correct, but possibly costly at scale; `realtime.md` and `hosting.md`
    decide the managed alternative.
11. **My benchmark** is one plain-text trace on one machine; rich-text documents with many format
    changes will behave differently.

### Assumptions I made

- The e2ee draft's hierarchy (rings per collection, account epoch keys, epochs and lineages)
  survives into the published `e2ee.md`. If it changes, 4.3.2's derivation and 4.3.6's table
  change with it; the relay does not.
- `versioning.md` will provide a version API for FileNodes (object-history or a vendor
  extension) into which save points fit.
- Postgres is present in every hosting mode, serverless included.
- A document has one home deployment.
- The owner's allowance of "ProseMirror via Tiptap and PDF.js" lists examples, so CodeMirror is
  a question, not a refusal.

### Open questions for the owner

1. May CodeMirror 6 be a third JavaScript island, for Markdown notes and plain text (D21)? If
   not, notes use ProseMirror with a plain-text schema.
2. Should a new collaborator see earlier versions by default, or only from when they joined?
3. In sealed mode, is "waiting for a key until a steward's device is online" acceptable for
   people who join a dynamic group?
4. How long should the relay keep fine-grained history for playback (proposed: 30 days)?
5. Is per-record authorship (who typed what, when) wanted in audit, or only who saved which
   version? It decides whether to keep the tail's signatures after compaction.
6. Should Kin implement Open Cloud Mesh, which also gives plain file sharing with Nextcloud,
   ownCloud and CERNBox?
7. Which rendition for rich documents: self-contained HTML (proposed), or DOCX, which Office
   tools and Collabora open directly?

### Needs more research

- `yrs`'s plans for Yjs 14 attributions and changesets.
- Loro `%ELO` and Keyhive with Subduction again in six months.
- Tiptap's bundle size with the extensions Kin needs, measured.
- Rich-text benchmarks on a formatting-heavy trace.
- PAdES signing in Rust and WASM.
- The WebAuthn PRF route for browser device keys, with the e2ee and Kith reports' authors.

---

## 11. Sources and verification

Fetched or read on 2026-11-22 unless marked [R].

| Topic | Source | Status |
|---|---|---|
| Wave OT, architecture, federation, conversation model | `https://svn.apache.org/repos/asf/incubator/wave/whitepapers/` (operational-transform.html, google-wave-architecture.html, federation/wavespec.rst, conversation/convspec.rst) | V |
| Apache Wave retirement | `https://incubator.apache.org/projects/wave.html` | V |
| Wave product timeline, robots, gadgets, forks | Wikipedia "Google Wave", raw wikitext | V (secondary) |
| Joseph Gentle on Wave, ShareJS, OT | `https://josephg.com/blog/crdts-are-the-future/` | V |
| Jupiter paper; SPORC; Google Docs internals; `prosemirror-collab` design | - | R |
| Crate versions, dates, licences | `https://crates.io/api/v1/crates/{name}`, `https://index.crates.io/` | V |
| npm versions, dates, licences | `https://registry.npmjs.org/{name}` | V |
| Repository health | `https://api.github.com/repos/{owner}/{repo}` | V |
| yrs features, wasm gates, client ids | `yrs-0.28.2` source in my scratch `cargo-home`; `https://docs.rs/yrs/latest/yrs/all.html` | V |
| Yjs README, parity table, y-protocols | raw.githubusercontent.com `yjs/yjs`, `y-crdt/y-crdt`, `yjs/y-protocols` | V |
| Yjs 14 attributions, `@y/prosemirror` 2 | Web search: FOSDEM 2026 talk listing, BlockNote pull request | V (search summaries) |
| Automerge 3, newsletter 2026-11, API items | `https://automerge.org/blog/automerge-3/`, `/blog/2026-november/`, docs.rs | V |
| Keyhive, Subduction, Sedimentree | raw READMEs and `design/` in `inkandswitch/keyhive`, `inkandswitch/subduction` | V |
| Loro features, docs, benchmarks, protocol, `%ELO` | `loro-dev/loro` README, `loro-dev/loro-docs` pages, `loro-dev/protocol` `protocol-e2ee.md` | V |
| Eg-walker, Fugue | `https://arxiv.org/abs/2409.14252`, `https://arxiv.org/abs/2305.00583` | V (abstracts) |
| Peritext | `https://www.inkandswitch.com/peritext/` | V |
| Proton Docs design | `ProtonMail/WebClients` main, files named in 4.1 | V |
| Proton Sheets launch | Press coverage, 2025-12 | V (search) |
| CryptPad | chainpad readme, docs.cryptpad.org developer guide, `cryptpad/onlyoffice-*` READMEs; `cryptpad.md` | V |
| Secsync, any-sync | READMEs; `https://sync.any.org` | V |
| USENIX Security 2026 paper | Text saved by the CryptPad agent: `scratch-cryptpad/papers/usenix26-paper.txt`; MPG press release 2026-08-17 | V |
| Nextcloud E2EE break | `https://eprint.iacr.org/2024/546` | V |
| Nextcloud E2EE limits | Nextcloud 35 user manual, "Using end-to-end encryption" | V |
| Skiff | TechCrunch 2024-02-09 and others | V (search) |
| Standard Notes, Notesnook, Zoho, Anytype internals | - | R |
| EditContext, `plaintext-only`, Highlight API support | `mdn/browser-compat-data` 8.1.10 | V |
| `taino-edit` | docs.rs, lib.rs, crates.io | V |
| Matrix rich text editor | `element-hq/matrix-rich-text-editor` README | V |
| PDF.js releases | `https://github.com/mozilla/pdf.js/releases` | V |
| EmbedPDF, tldraw, Univer, IronCalc, hayro licences and scope | repository READMEs and LICENSE files | V |
| Euro-Office and the ONLYOFFICE dispute | onlyoffice.com blog 2026-03-30; heise 2026-06-09 | V |
| LibreOffice WASM size and memory | filestash.app 2026-05-25 | V (secondary) |
| Collabora WASM status | Web search only | not found |
| IETF: Braid, OCM, ATP, MIMI, JMAP FileNode | `datatracker.ietf.org` API and draft texts; local `rfc/draft-ietf-jmap-filenode-22.txt` | V |
| Matrix spec version; Matrix-CRDT | `https://spec.matrix.org/latest/`; `YousefED/Matrix-CRDT` README | V |
| Sync-engine products | npm; repository READMEs; supabase.com blog | V |
| Kith vault, roadmap gaps, passkey devices | `/Users/carter/Code/kith/spec/06-vault.md`, `crates/kith-core/src/vault.rs`, `docs/roadmap.md:310,420,477`, `crates/kith-hub/src/signup.rs:225`, `join.rs:362`; `kith.md` | V |
| MCP details; WebCrypto X25519/Ed25519 availability; passkey PRF | - | R |
| Owner's confirmed decisions (sealed by default, Apache-2.0, editor islands, `yrs`) | `requirements.md`, "Decisions the owner confirmed" (file updated 14:26 today) | V |
| Proton Docs squash thresholds; Yjs on both sides of Proton's sandbox | `raw.githubusercontent.com/ProtonMail/WebClients/main/packages/docs-core/lib/Types/SquashingConstants.ts` (re-fetched today); `docs-editor` and `docs-core` `package.json` and READMEs | V |
| `y-prosemirror` mechanics and size | npm tarball `y-prosemirror-1.3.7.tgz`: `src/plugins/sync-plugin.js:592-640,1145`, line counts | V, M |
| `y-codemirror.next` size and Yjs 14 move | `raw.githubusercontent.com/yjs/y-codemirror.next/main/` source files | V, M |
| No existing `yrs` binding for ProseMirror | `https://crates.io/api/v1/crates?q=prosemirror` (pages 1 to 5) and `?q=yrs%20prosemirror`, today | V |
| `yrs` XML, sticky index and undo APIs | `yrs-0.28.2` source: `src/types/xml.rs`, `src/sticky_index.rs:45,155`, `src/undo.rs:121,130,348,804`, `src/branch.rs:522` | V |
| Lambda timeouts, Web Functions request cap, streaming billing | AWS Compute Blog 2026-11-19 and What's New 2026-09-09, Lambda Developer Guide pages; copies saved by the hosting agent under `scratch-hosting/txt/` | V |
| JMAP object history | `rfc/draft-ietf-jmap-object-history-04.txt` (2026-11-15), sections 3 to 5 | V |
| JMAP conditional writes | `rfc/draft-ietf-jmap-conditional-03.txt` (`ifUnchangedBy`, `atomic`); `jmap.md` | V |
| e2ee key hierarchy, suites, record rules | `scratch-e2ee/part1.md`, `part4.md`, `part5.md` (unpublished drafts, read 14:13 to 14:30) | V (draft) |
| Client architecture | `client.md` decisions 1 to 8 | V |
| Notes as Markdown files; app order; "integrate an editor" | `product.md` 5.6 and section 4 | V |
| House format rules | `conventions.md` 3.4 and 4.2 | V |

---

## Appendix A. Experiments

All under
`/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-collab/`.

| What | Files | Command |
|---|---|---|
| Trace replay, sizes, load time, heap | `bench/Cargo.toml`, `bench/src/main.rs`, `traces/automerge-paper.json.gz`; output `bench/results-run1.txt`, `bench/results-run2.txt` | `cargo build --release`, then `crdt-bench traces/automerge-paper.json.gz {yrs,loro,automerge} {1,50}` with `YRS_OBSERVE=1`, `LORO_UPDATES=1`, `AM_UPDATES=1` to count per-update bytes |
| WASM code size | `wasmsize/` (four `cdylib` crates); output `wasmsize/results.txt` | `cargo build --release --target wasm32-unknown-unknown -p w-yrs` and so on; `gzip -9`, `brotli -q 11` |
| Yjs 13 to yrs 0.28 round trip | `interop/js/make.mjs`, `interop/rs/src/main.rs`, `interop/js/check.mjs`; output `interop/interop-result.txt` | `node make.mjs`, run `interop`, `node check.mjs` |
| Size of the binding to port | `ypm/tar/x/package/src/` (`y-prosemirror` 1.3.7 from the npm registry), `ypm/cm_src_*.js` (`y-codemirror.next` main) | `wc -l` |
| Search for an existing binding | `search/cr-prosemirror.json`, `search/cr-pm-{2..5}.json`, `search/cr-pmyrs.json` | crates.io search API |
| Proton constants | `proton2/SquashingConstants.ts` | `curl` from raw.githubusercontent.com |

Builds used a private `CARGO_HOME` and target directory inside the scratch area. Nothing
under `/Users/carter/Code` was modified.

Raw replay output, single-edit transactions:

```
== yrs 0.28.2
apply (1 edits per txn, observer false): 3297.4 ms
snapshot v1: 376753 bytes (gzip 109348) encode 0.32 ms
snapshot v2: 159932 bytes (gzip 69214) encode 0.47 ms
load v1: 2.65 ms, live heap after load: 2245731 bytes
load v2: 2.69 ms, live heap after load: 2245731 bytes
merge_updates_v1(two snapshots): 376753 bytes in 2.09 ms
sum of emitted updates: 8196291 bytes in 259778 updates (31.6 bytes/update)
== loro 1.18.0
apply (1 edits per commit, export each update false): 158.5 ms
snapshot: 229556 bytes (gzip 181415) encode 2.56 ms
all updates: 251414 bytes (gzip 112104) encode 2.80 ms
shallow snapshot at head: 63337 bytes (gzip 54012) encode 0.35 ms
load snapshot: 0.19 ms (+ first full read 0.10 ms), live heap after load 312056 bytes, after read 541115 bytes
load all updates: 6.67 ms, live heap after load 1748223 bytes
load shallow snapshot: 0.15 ms (+ first full read 0.06 ms), live heap after load 204278 bytes, after read 309186 bytes
sum of emitted updates: 23602989 bytes in 259778 updates (90.9 bytes/update)
== automerge 0.12.0
apply (1 edits per commit, save_incremental each false): 2280.8 ms
save: 129111 bytes (gzip 129169) encode 7.72 ms
load: 239.65 ms, live heap after load: 41648961 bytes
sum of emitted updates: 28210421 bytes in 259778 updates (108.6 bytes/update)
```

Fifty edits per transaction:

```
yrs:       575148 bytes in 5196 updates (110.7 bytes/update, 2.2 bytes/edit)
loro:      734676 bytes in 5196 updates (141.4 bytes/update, 2.8 bytes/edit)
automerge: 894965 bytes in 5196 updates (172.2 bytes/update, 3.4 bytes/edit); load 64.63 ms, heap 1414781 bytes
```


### A.2 Claims re-checked in this continuation

Against the data already in the scratch area unless a fetch is named.

| Claim | Re-checked against | Result |
|---|---|---|
| Crate versions, dates, licences (`yrs` 0.28.2 2026-11-19 MIT; `loro` 1.18.0; `automerge` 0.12.0; `y-octo` 0.3.0; `keyhive_core` 0.12.2; `subduction_core` 0.21.0; `samod` 0.16.0; `ironcalc` 0.9.1; `hayro` 0.9.0; `openmls` 0.9.2; `mls-rs` 0.58.0) | `crates/*.json` (crates.io API) | Confirmed |
| npm versions and licences (`yjs` 13.6.33; `@y/y` 14.0.0-rc.30 on `beta`; `y-prosemirror` 1.3.7; `@tiptap/core` 3.35.0; `prosemirror-view` 1.43.0; `@codemirror/view` 6.43.15; `lexical` 0.53.0; `loro-prosemirror` 0.4.4; `loro-codemirror` 0.3.3; `pdfjs-dist` 6.5.438; `sharedb` 8.0.0; `chainpad` 5.3.2 LGPL-2.1; `json-joy` AGPL-3.0-only; `secsync` 0.5.0 of 2024-06-04; `@y/redis` AGPL-3.0 OR PROPRIETARY) | `npm/*.json` (registry) | Confirmed. `@excalidraw/excalidraw` is at 0.18.1 (2026-04-20) |
| Loro shallow snapshots cannot sync with older versions | `loro/pages_docs_concepts_shallow_snapshots.mdx:54`: "Peers can only sync if they have versions after the shallow snapshot point" | Confirmed |
| `SyncStep2` is computed by the responder from the decoded document | `raw/yjs_y-protocols_master_PROTOCOL.md:47-64` | Confirmed |
| Keyhive and Subduction are not for production | `raw/inkandswitch_keyhive_main_README.md:8,22,24`; `raw/inkandswitch_subduction_main_README.md:9` | Confirmed |
| WASM sizes | `wasmsize/results.txt` | Confirmed |
| `ywasm` observers "incompatible with yjs" | `raw/y-crdt_y-crdt_main_README.md:43,45` | Confirmed |
| `yrs` wasm undo gating and 53-bit client ids | `yrs-0.28.2/src/undo.rs:121,804`, `src/lib.rs:15-17` | Confirmed |
| Yjs to `yrs` interop | `interop/interop-result.txt` | Confirmed |
| Proton squash thresholds | Re-fetched `SquashingConstants.ts` | Confirmed: 500, 250 for sheets, 50 in development; keep half |
| FileNode `If-Match` and rights list | `rfc/draft-ietf-jmap-filenode-22.txt:1480-1500, 493-526` | Confirmed |
| OCM draft-08 status | `ietf/ocm-08.txt`: Standards Track, expires 2027-05-20, encryption schemes registry in 11.5.6 | Confirmed |
| Braid drafts | `ietf/braid.json`: `draft-toomim-httpbis-braid-http-05` and six companions at -00, all 2026-11-02, individual submissions | Confirmed |
| `taino-edit` adoption | `crates/taino-edit.json`: 465 downloads in 90 days | Corrected; the first draft's "about 22 a month" used a measure I could not reproduce |

---

## Appendix B. Agreement and disagreement with the sibling reports

| Report | Agrees | Differs, and why |
|---|---|---|
| `cryptpad.md` 10.3 | CRDT, not ChainPad; snapshot plus tail with a marker the server can see; never restart the CRDT at a snapshot; verify snapshots; revision as the "added" epoch and lineage as the "removed" epoch | It proposes that every update name its causal predecessors' hashes. Here one 40-byte pointer to the relay chain does that job while there is one home relay (D5). Its "late updates" rule (accept old-epoch updates from still-authorised devices) is unnecessary because records are sealed at send time (4.3.3 step 4) |
| e2ee drafts (`scratch-e2ee/part1`, `part4`, `part5`, `part8`, `part9`, read up to 14:45) | Rings per collection; shares to account epoch keys (its 9.5 point 1 asked for exactly the change made here); epochs and lineages; HKDF-SHA-256 and the suite registry; signed membership; org access as visible readers (H2, H4); snapshots as its stream objects referenced by the `0x10` record (its 9.5 point 2); its 9.5 adopts this relay | (a) Its 4.9 suggests MLS for a document's live channel; not here (D4). (b) Its 9.5 cites the first draft's compact envelope (about 123 bytes); this report moves to fixed-width fields and a full-length chain hash, about 180 bytes per record. The 24 extra hash bytes are a security fix; the rest is house style. Both stay far below its small-object framing (about 550 bytes for a one-edit update). (c) Its 9.5 point 3 accepts updates sealed under an older epoch from still-authorised devices; here the relay refuses them with `staleEpoch` and the client re-seals, so that nothing written after a removal is sealed under keys the removed member holds. Both refuse removed devices. (d) A `rights` field in reader entries is requested (4.3.4) |
| `client.md` | Leptos; the engine worker owns keys, network and SQLite on OPFS; HTTP and server-sent events before WebSocket; JavaScript islands named and contained | It hosts the compose editor on the main thread; this report recommends one sandboxed editor island for compose and documents (5.2). Its first-release notes rule (last writer wins plus a conflicted copy) holds until the relay ships, then notes move to it (8.6) |
| `product.md` | Notes are Markdown files in a Notes folder (8.1 is built around that); integrate Collabora rather than build an Office editor; app order | It says Kin should "never build" a document editor. Kin assembles one from ProseMirror, Tiptap and `yrs` because R13 asks for realtime collaboration and, under sealed-by-default and Apache-2.0, no integrated editor can provide it (6.3) |
| `jmap.md` | FileNode -22 as the files protocol; vendor capability URLs under a domain the project owns; conditional writes from `conditional-03` | None |
| `conventions.md` | Format document before code, house framing, SHA-256 and HKDF-SHA-256, DAG-CBOR, CIDs over ciphertext, vectors with a Python reference | None; the first draft's varint header was changed to comply (D22) |
| `kith.md` | The Kith gaps of 4.5 | None |
| Storage drafts (`scratch-storage/part1`, `part2`) | `NOTIFY` as a hint with state comparison on reconnect; Postgres plus object storage only | None |
