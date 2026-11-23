# Realtime document collaboration: Wave versus the modern options

Research date: 2026-11-22. Scope: requirement R13 (realtime collaboration, "something like
google wave ... or a better more modern solution"), read together with R14 (end-to-end
encryption by default, org hooks to turn decoding on), R16 (offline edits that merge), R17
(version history "like git"), R18/R20/R21 (fan-out, SSE, hosting modes), R5 (PDFs and folders)
and R7 (Rust, WASM client).

How to read the claims:

- **[V]** verified in this session by reading the primary source (URL or file:line given).
- **[M]** measured in this session; harness and raw output are in Appendix A.
- **[R]** recalled from training data, not re-verified today. Treat as probably right.
- **[I]** my inference or design proposal.

Sibling reports I read: `kith.md`, `cryptpad.md`, `jmap.md` (in the same folder). Where they
go deeper I point to them instead of repeating.

---

## 0. Answer

**Do not use Wave's technology. Keep four of its ideas.** Wave's realtime engine is
server-side operational transformation: the hosting server reads every operation, transforms it
against concurrent history, validates it, applies it and rebroadcasts the transformed result,
and its federation signs deltas between providers, not between users. Its own architecture
paper says the protocols "do not provide end-to-end authentication or encryption between end
users" [V]. That cannot coexist with "the server has nothing decoded". The better modern
solution is a **CRDT whose updates are opaque blobs to the server**: clients merge; the server
only authenticates, orders, stores and fans out sealed, signed updates and sealed snapshots.
This is the construction Proton Docs runs in production (Yjs updates, encrypted and signed per
update, squashed by clients) [V], the one CryptPad is moving to [V `cryptpad.md` 2.7], and the
one a USENIX Security 2026 paper proves sound in general: an end-to-end encrypted broadcast
channel plus any strongly convergent reconciliation mechanism [V].

**Recommended stack.** The Yjs format: `yjs` inside a sandboxed JavaScript editor island
(ProseMirror through Tiptap for rich text, CodeMirror 6 for plain text and Markdown), `yrs`
(the Rust port, MIT, 0.28.2 released 2026-11-19 [V]) in the Rust client core and on the server,
behind a relay protocol that never needs to know which CRDT is inside. Keys come from Kith
vault keyrings; integrity comes from per-update Ed25519 device signatures and a rolling hash
chain, which is Wave federation's best idea carried over. Loro (Rust-native, MIT, 1.18.0
[V]) is the strongest alternative and the one to re-evaluate in a year; it loses today on editor
bindings, WASM size (2,384 KB against 331 KB, [M]) and on how its history-trimming snapshots
behave when the server cannot read them.

**The four Wave ideas worth keeping:** a hash-chained, signed operation history; one hosting
relay per document with remote participants (federation without a global server); robots, as
agents that are ordinary keyed participants; playback, as a client-side walk of a signed
snapshot chain. The idea to drop: one data model for mail and documents.

---

## 1. Decisions

| # | Decision | Recommendation | Strongest alternative | Why the alternative loses | Confidence |
|---|---|---|---|---|---|
| D1 | Concurrency model | CRDT, merged on clients | OT with a server that only orders and clients that rebase (ChainPad, `prosemirror-collab`, SPORC) | Needs one total order per document: no merge of long offline branches, one patch in flight, no second relay. CryptPad's own limits list shows the cost [V `cryptpad.md` 2.5] | high |
| D2 | CRDT library | Yjs format: `yjs` 13.6.x in the editor, `yrs` 0.28.x in Rust | Loro 1.18 | 7x the WASM code [M]; ProseMirror and CodeMirror bindings at 0.4.4 and 0.3.3 [V]; a shallow snapshot cannot merge edits made before its cut [V]; no production E2EE deployment known | medium-high |
| D3 | Sync protocol | Own sealed relay: append, read-since, subscribe; snapshot plus tail | `y-sync` / Hocuspocus | `SyncStep2` makes the server compute a diff from the decoded document [V]. Loro's `%ELO` extension is close but experimental and unsigned [V] | high |
| D4 | Keys | One Kith keyring per document or shared folder; lineage bumps on removal; per-sender subkeys | MLS (RFC 9420) or Keyhive's BeeKEM | Keyhive and Subduction are pre-alpha, "DO NOT use in production" [V]; MLS needs a strict commit order and a delivery service; Kith already has the primitive | medium |
| D5 | Integrity | Ed25519 device signature on every stored update, server rolling hash, clients acknowledge the hash they saw | AEAD only | Any member could forge another member's edits; no attribution for audit, which is the stated reason for the org hook | high |
| D6 | Compaction | Clients write sealed snapshots; relay accepts by compare-and-swap; tail kept for a retention window | Sedimentree (Subduction) | Better for multi-relay sync of encrypted history, but pre-alpha [V]; revisit for federation | high |
| D7 | Rich-text editor | ProseMirror via Tiptap 3 core (MIT) with `y-prosemirror`, in a sandboxed iframe island | Lexical with `@lexical/yjs` (what Proton Docs ships [V]) | Plugin ecosystem is React-first; weaker schema, which matters for DOCX and ODT export; nothing it does better for us | medium |
| D8 | Where the CRDT lives | `yjs` in the island owns the live document; `yrs` in the Rust core merges, compacts, exports, indexes | `yrs`/`ywasm` only | No editor binding targets `ywasm`; its observer API is "incompatible with yjs" [V] | high |
| D9 | Rust-native editor | No | `taino-edit` 0.7.0, element-hq Matrix rich text editor | First released 2026-05-21, about 22 downloads a month, no collaboration [V]; the Matrix editor is a chat composer "in an early stage" [V] | high |
| D10 | PDFs | PDF.js 6.5 in a sandboxed island; edits saved as a new sealed version | EmbedPDF (PDFium in WASM, Apache-2.0 [V]) | Younger, one vendor; better at redaction and signing fields, so keep as phase-two option | medium |
| D11 | Office files | Client-side preview plus import and export for native documents; full-fidelity editors as optional plug-ins | Bundle ONLYOFFICE/Euro-Office client-side as CryptPad does | AGPL-3.0 with extra terms that are in active dispute [V]; cannot ship inside an Apache-2.0 image | medium |
| D12 | Spreadsheets, later | IronCalc engine (Rust, MIT OR Apache-2.0, XLSX reader and writer [V]) | Univer (Apache-2.0 core) | Collaboration and XLSX import/export are in its commercial server SDK [V] | medium |
| D13 | Whiteboard, later | Excalidraw (MIT [V]) | tldraw | Licence forbids production use without a key [V] | high |
| D14 | Federation | Home relay per document, foreign users' clients connect to it with their `did:kith`; OCM for the share notice | Matrix rooms as transport | Per-event overhead and state resolution; no gain over a relay that already orders opaque blobs | medium |
| D15 | Tasks, calendar, contacts | Stay on JMAP objects with compare-and-swap and client-side three-way merge. Notes are documents | Everything on the CRDT relay | Records need invariants and server-side scheduling that CRDTs do not give (Loro's own "when not to use CRDTs" [V]) | high |
| D16 | Version history | Git-like DAG of signed sealed snapshots, each with a sealed open-format rendition | CRDT-native full history (Loro, Automerge) | Costs memory and blocks redaction; coarse history is what users see in every mainstream product | medium |
| D17 | Org compliance hook | An org service principal added as a visible keyring member by signed org policy; metadata audit always on | Server escrow of every key | That is not "the server has nothing decoded" | high |
| D18 | Transport and fan-out | Stateless relay; Postgres assigns order; WebSocket preferred, SSE plus POST as fallback and for serverless | Sticky in-memory rooms (Hocuspocus style) | Needs the decoded document in memory and session affinity; conflicts with R14 and R21 | high |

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
- **Failure.** Wikipedia's summary of the retrospectives: a "complicated user interface
  resulting from a product that merged features of email, instant messengers and wikis but
  ultimately failed to do anything significantly better than the existing solutions" [V]. The
  invitation-only rollout that kept people from bringing their colleagues is [R]. Kith's own
  note adds the structural lesson: "the open implementation lagged the hosted one"
  [V `/Users/carter/Code/kith/docs/prior-art.md:72-74`].
- **What Apache Wave left:** Wave in a Box (a Java server with federation and a GWT client),
  the whitepapers, and the SwellRT fork [V Wikipedia]. No maintained code.
- **Descendants.** ShareJS and then ShareDB: Joseph Gentle wrote "Around 2010 I worked on
  Google Wave" and "I reimplemented the OT model in ShareJS"; ten years later the same author
  wrote "The big problem with OT is that dependancy on a centralized server" and built Diamond
  Types and Eg-walker [V josephg.com/blog/crdts-are-the-future, 2020-09-26]. ShareDB is alive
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
text only). The real choice is Yjs/yrs, Loro or Automerge.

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
   `mergeUpdates` across both. All matched. A small test, not a conformance suite.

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
`FileNode/set` rejects cycles), and offline moves replay as conditional writes. A tree CRDT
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
| y-websocket 3.1.0; `@y/websocket-server` 0.1.5 | Client and reference server | Readable mode only |
| Hocuspocus 4.9.0 (MIT) | Tiptap's server; holds decoded documents | Readable mode only; we would write the same thing with `yrs` |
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
| **Proton Docs** (2024-07) and **Sheets** (2025-12) | Yjs with Lexical (`@lexical/yjs`); editor in a sandboxed iframe on its own origin | Encrypted "document updates" grouped in commits | Per-document content key (AES-256 session key, HKDF with a 32-byte salt to an AES-GCM key) | Each update is signed with the author's address key and encrypted; AAD is `version.authorAddress.timestamp` | A client locks the document over the API, decrypts and verifies the commit, runs `Y.mergeUpdates`, re-encrypts and posts a squash commit. Trigger: more than 500 updates for a document, 250 for a sheet; keeps half | [V] `ProtonMail/WebClients` main: `applications/docs-editor/package.json`, `packages/docs-core/lib/UseCase/{EncryptMessage,SquashDocument,SquashAlgorithm}.ts`, `Types/SquashingConstants.ts`, `Crypto/deriveGcmKey.ts`. GPL-3.0: read for design only |
| **CryptPad** | ChainPad (hash-chained patch log with client rebase); Yjs in the unmerged Notes app | Append-only log of ciphertexts per channel; full-document checkpoint every 50 patches | Symmetric key and an Ed25519 write key derived from the URL fragment; keys never change, no revocation | Server holds the public write key and drops unsigned messages; clients do not re-verify history | Checkpoints; owner can trim | [V] chainpad readme; docs.cryptpad.org; `cryptpad.md` for the full study |
| **Secsync** (Nik Graf) | Yjs or Automerge | Snapshots, updates, ephemeral messages; integer version per update | XChaCha20-Poly1305; key exchange out of scope | Ed25519 per client; per-client clock; snapshot references its parent | Client snapshots; new snapshot on key rotation | [V] README. Beta, last release 0.5.0 on 2024-06-04 |
| **Skiff** | CRDT with ProseMirror [R] | - | - | - | - | Acquired by Notion 2024-02-09, shut down 2024-08-09 [V]. The lesson is the six months' notice |
| **Anytype** (`any-sync`, MIT, Go) | Per-object DAG of signed, encrypted changes; property-level merge | "store and relay encrypted bytes, but they cannot read space contents" | Space keys; ACL changes go through a consensus node | "cryptographically signing every change" | Snapshots in the DAG [R] | [V] README, sync.any.org |
| **Standard Notes**, **Notesnook** | No realtime co-editing; whole-note encrypted sync | Ciphertext | Password-derived | - | - | [R]. Proton Docs "was built as a joint project with the team from Standard Notes" [V search result] |
| **Excalidraw** | Per-element versions | Ciphertext | AES-GCM key in the URL fragment | None | Full scene | [V blog via search] |
| **Nextcloud E2EE** | None. In the browser "E2EE folders are currently read-only" | Ciphertext | - | Broken three ways under a malicious server in 2024; sharing inside E2EE folders was disabled as mitigation | - | [V] Nextcloud 35 user manual; ePrint 2024/546 |

### 4.2 What the literature now says

- **Knabenhans, Maradni, Troncoso, "End-to-End Encrypted Collaborative Documents", USENIX
  Security 2026** [V paper text]. Result: "it suffices to combine an edit reconciliation
  mechanism with an end-to-end encrypted asynchronous broadcast primitive", where the broadcast
  can be built from "encrypted cloud storage, symmetrically-encrypted broadcasts, secure
  messaging protocols such as Signal or MLS". The reconciliation mechanism must have strong
  convergence, which Yjs and Automerge are named as having. Their prototype (Signal groups
  plus Automerge) has a median end-to-end latency of "roughly 120ms". Their requirement list
  is a good acceptance checklist: sharing with read < write < admin, archival, deletion,
  asynchronous and concurrent editing, convergence, participant-list unforgeability,
  confidentiality, integrity. On the field: Proton Drive and Apple Notes "claim to support
  end-to-end encrypted collaborative documents, but no public description of the constructions
  underlying these protocols exist".
- **Albrecht, Backendal, Coppola, Paterson, "Share with Care: Breaking E2EE in Nextcloud",
  Euro S&P 2024** [V ePrint 2024/546]: three practical attacks by a malicious server, all on
  key handling around sharing. The lesson for Kin: the part that breaks is **who you seal
  keys to and who sealed a key to you**, not the cipher.
- **Keyhive design notes** [V]: an operation-based CRDT cannot have forward secrecy, because
  members must read history; it can have post-compromise security by re-keying.

### 4.3 The Kin relay [I]

One protocol, two modes. In **sealed** mode (default, R14) the payload is ciphertext only
members can open. In **readable** mode the org has added a service principal to the keyring
(4.3.9). The relay code path is the same.

#### 4.3.1 Roles

```
editor island (JS)        Rust client core (WASM)              relay (Rust)            store
ProseMirror + yjs   <->   keys, seal/open, sign/verify,   <->  authenticate, check  -> Postgres: order, log
(plaintext of this        batching, offline queue,             header, assign seq,     S3: snapshot blobs
 one document only)       compaction (yrs), export             chain hash, fan out
```

#### 4.3.2 Envelope

One record type for everything on the wire and at rest. Integers are unsigned LEB128.

```
Envelope
  ver        1     0x01
  kind       1     0x00 update | 0x01 awareness (never stored) | 0x02 comment-stream update
                   0x10 snapshot reference | 0x20 key-epoch notice
  lineage    var   Kith keyring lineage
  revision   var   Kith keyring revision
  sender    16     first 16 bytes of SHA-256 of the device's Ed25519 public key (resolved through the KEL)
  session    8     random per connection; lets a device keep no counter on disk
  counter    var   0,1,2,... within (sender, session); also the AEAD nonce
  seen_seq   var   highest relay sequence number this device had applied
  seen_hash  8     first 8 bytes of the chain hash at seen_seq
  len        var
  ct         len   ChaCha20-Poly1305(key = K_send, nonce = 0x00000000 || u64be(counter),
                   aad = doc_id || all header bytes above, pt = pad64(body))
  sig       64     Ed25519 over SHA-256(doc_id || everything above); omitted for kind 0x01
```

- `K_doc = TemporalKey::key_at(revision)` for the document's keyring and lineage
  (`/Users/carter/Code/kith/crates/kith-core/src/vault.rs:215-220`).
- `K_send = HKDF-SHA256(ikm = K_doc, salt = doc_id, info = "kin/doc/v1" || kind || sender || session)`.
  A fresh key per sender and session with a counter nonce removes the random-nonce collision
  limit of one shared key.
- Body of an update: a Yjs update, v1 from the editor. Body of a snapshot blob: a Yjs v2
  state update, zstd-compressed, in the same envelope shape stored as a JMAP blob; the
  `0x10` record in the log carries the blob's hash, `covers_seq`, the chain hash at
  `covers_seq`, and the hashes of parent snapshots.
- Overhead: about 123 bytes plus padding. With the measured 110.7-byte update at 50 edits per
  flush, a record is about 270 bytes; the whole 259,778-edit trace is about 1.4 MB of log
  before compaction, against about 48 MB if every keystroke were its own record. **Batch
  local edits and flush at most four times a second.**

#### 4.3.3 What the relay does, without reading anything

1. Authenticates the connection with a Kith access token and resolves `sender` to a device of
   that principal.
2. Authorises by kind: `update` and `snapshot reference` need `mayModifyContent`; `comment`
   needs a comment right; `awareness` needs `mayRead`. Cedar decides, as for any other action.
3. Verifies `sig` for stored kinds. Rejects a record whose `(lineage, revision)` is not the
   document's current one with `stale-epoch`; the client re-seals under the current key and
   resends, which is safe because updates are idempotent.
4. Checks that `counter` increases within `(sender, session)`, and size and rate limits.
5. In one Postgres transaction: `seq = head + 1`, `H(seq) = SHA-256(H(seq-1) || u64be(seq) ||
   SHA-256(envelope))`, insert, update head. `H(0) = SHA-256("kin-doc-chain-v1" || doc_id)`.
   This is Wave's `H(n) = SHA256(H(n-1) + delta)` with a domain separator and no truncation.
6. Publishes `(doc_id, seq)` on the backplane. Subscribers that miss a notice fill the gap by
   sequence number, so the bus may be lossy.

#### 4.3.4 What clients check

- AEAD and signature of every record; the signer must be a member with write access at that
  epoch according to the keyring's signed member list.
- Their own recomputed chain hash. Every record carries `(seen_seq, seen_hash)`; a mismatch
  with the local chain means the relay showed two clients different histories. Clients keep
  the last `(seq, hash)` they saw and refuse a rollback. This gives fork consistency: the
  relay can withhold, but it cannot reorder, drop from the middle, or show different documents
  to different people without being caught the first time any record crosses between them.
- A snapshot reference: the chain hash it names must match, and any client that holds
  everything up to `covers_seq` checks that the snapshot's state vector is at least its own.
  If not, it uploads a correct snapshot and raises an alert.

What remains possible: the relay can refuse service; a member with write access can write
garbage (signed, so attributable, and reversible from history).

#### 4.3.5 Compaction and garbage collection

- A client compacts when the tail has 512 records or 1 MiB, or when it is the last editor and
  32 records are outstanding after 30 seconds of quiet. Proton's rule for comparison: 500
  updates, keep half [V].
- It uploads the sealed snapshot blob, then appends a `0x10` record. Writing the document's
  `blobId` is a compare-and-swap on the old value; JMAP FileNode already specifies this for
  direct writes ("The server MUST support If-Match", the entity tag being the `blobId`) [V
  `rfc/draft-ietf-jmap-filenode-22.txt:1484-1500`].
- The relay may delete log records with `seq <= covers_seq` once the retention window has
  passed (default 30 days) and no named version pins them. Because a Yjs snapshot merges with
  any older replica (3.4), a client that was offline for longer loses nothing.
- Compaction changes no keys.

#### 4.3.6 Joining, leaving, rotating

| Event | Keyring | Document |
|---|---|---|
| Add a collaborator with history | A member device seals the temporal key it holds to each of the new member's device exchange keys (`GroupKeyring::share_with`, vault.rs:201-209). A member can pass on at most the history it can itself read | Nothing; the joiner fetches the latest snapshot and the tail |
| Add a collaborator without earlier versions | Advance `revision`; share the temporal key at the new revision | Write a snapshot under the new revision; relay moves the current epoch; older snapshots stay unreadable to the joiner |
| Remove a collaborator, or revoke a device | `rekey()`: new lineage, fresh ratchet, sealed to the remaining members (vault.rs:185-189) | Write a snapshot under the new lineage as one compare-and-swap that must cover the head. The relay then rejects the old epoch. The removed party keeps what it already had |
| Scheduled rotation | New lineage every N days (org setting) | As above. Limits what one leaked key exposes |

#### 4.3.7 Presence and cursors

`kind 0x01`: the y-protocols awareness state (name, colour, cursor as a Yjs relative position),
sealed with the same keys, unsigned, never stored, padded to a fixed 192 bytes, at most five a
second. The relay learns who is connected to which document and when they are active. It
would know that from the connections anyway. Padding and batching are there because message
sizes and per-keystroke timing are a side channel.

#### 4.3.8 Comments, suggestions, public links

- **Comments** live in a second stream (`kind 0x02`): a small Yjs document of threads whose
  anchors are relative positions into the main document. A separate stream lets the relay
  enforce "may comment but not edit" from the header alone. JMAP's `FileNodeRights` has no
  comment right (`mayRead`, `mayAddChildren`, `mayRename`, `mayDelete`, `mayModifyContent`,
  `mayShare` [V draft lines 488-526]); Kin needs a vendor right for it.
- **Suggestions (track changes).** Yjs 14 brings attributions and changesets and
  `@y/prosemirror` 2 maps them to marks, but both are pre-release (`@y/y` 14.0.0-rc.30,
  `@y/prosemirror` 2.0.0-15) [V]. Until they ship, do not build a private track-changes
  format; offer comments first.
- **Public links** as in CryptPad and Excalidraw: the key travels in the URL fragment, which
  browsers do not send. A view link carries a snapshot key; an edit link also carries a
  one-purpose signing key that the owner has registered with the relay.

#### 4.3.9 Modes and the org hook (R14)

| Mode | Who holds document keys | What the server can do |
|---|---|---|
| **Sealed** (default) | Member devices only. Key stewardship is done by member and admin devices, never by the hub | Order, store, fan out, enforce rights by header, quotas, metadata audit (who opened or wrote which document, when, how many bytes), legal hold of ciphertext |
| **Readable** (org opt-in) | Members plus an org service principal: a Kith identity of kind `agent` (the kind exists: `kith device add --kind agent`, README line 84 [V]) whose exchange key the deployment holds, preferably in a KMS | Everything above plus content audit and DLP, full-text search, previews and thumbnails, server-side export and conversion, WOPI office editors, server-side agents |

- The hook is **membership, not a back door**. Kith's spec already lists the hub as a possible
  key steward ("The steward is the hub, a group admin's device, or a threshold of admins",
  `spec/06-vault.md` section 6.4 [V]). A hub that stewards keys can read. So: sealed mode
  forbids hub stewardship; readable mode is exactly "the org makes its service a member".
- The switch is a signed change in the org's policy bundle, which the org's KEL commits to
  [V Kith README]. Clients seal to the service only when that policy says so and show it in
  the share list ("Readable by <org> compliance service").
- Turning it on does not expose old content by itself; member devices re-seal current keys to
  the service the next time they open each document. Turning it off is a removal: re-key.
- Much "compliance logging" needs no decoding: access logs, share events and signed
  authorship of every update are available in sealed mode.
- The service is just another relay client linking `yrs`. No second code path.

#### 4.3.10 Transport and fan-out (R18, R20, R21)

The relay keeps no document in memory, so it has three stateless verbs:

| Verb | WebSocket binding (preferred) | HTTP binding (fallback, serverless) |
|---|---|---|
| append | binary frame | `POST /collab/v1/{doc}/records` with a batch |
| read since | request frame | `GET /collab/v1/{doc}/records?after={seq}` |
| subscribe | the socket | Server-Sent Events, or a streaming fetch |

- Order and durability come from Postgres, not from the bus. The default backplane is
  Postgres `LISTEN/NOTIFY` carrying `(doc_id, seq)`; NATS, AMQP and SNS/SQS are adapters
  behind the same trait. Awareness records go over the bus only.
- Small records stay inline in Postgres; snapshot blobs and anything over a few kilobytes go
  to the S3-compatible store through the normal blob path.
- In a serverless deployment the same handlers sit behind an API gateway's WebSocket or behind
  POST plus SSE. Presence degrades to a lower rate there; editing does not.

### 4.4 What sealing costs, and the mitigation

| Lost on the server | Mitigation |
|---|---|
| Merging | Not needed: clients merge |
| Export and conversion | Client-side: Markdown and HTML from the editor schema, DOCX with `docx-rs` 0.4.22 or npm `docx` 9.16.0 (both MIT), PDF with Typst 0.15.1 (Apache-2.0, Rust, compiles to WASM) or the browser's print |
| Full-text search | A client-built index stored as a sealed blob per user; or readable mode |
| Previews, thumbnails, link cards | The client that saves a version also uploads a sealed thumbnail |
| Server-side agents, mail-to-document, automations | The agent must be made a member and given a key |
| Recovery | A user who loses every device loses access unless another member or an org escrow member re-shares |
| Trust in delivered code | A web client receives its code from the server it is supposed not to trust. CryptPad says so in its README; Nextcloud's manual says "E2EE is less secure in the browser, requiring you to fully trust the administrator" [V]. Mitigate with signed, reproducible client bundles, a service worker that pins the app shell, and native clients. Say it plainly in the documentation |
| Metadata | The server still sees who shares what with whom, sizes and timing |

### 4.5 What Kith must provide before sealed documents can ship

All verified in the local checkout at `/Users/carter/Code/kith` (v0.3.0); `kith.md` section
4.6 and 9.2 reach the same list.

| Gap | Evidence | Why collaboration needs it |
|---|---|---|
| Browser devices have no exchange key | `crates/kith-hub/src/signup.rs:225` and `join.rs:362`: passkey devices are created with `xkey: None` | Nothing can be sealed to a web user |
| Browser devices have no key that can sign a stream of updates | A passkey needs a user gesture per signature | The client needs a software device key (Ed25519) and an X25519 key registered in the KEL, held as non-extractable WebCrypto keys or in WASM, with a passkey-derived wrap for a second browser. This sits beside the backend-for-frontend login that `kith.md` recommends; it does not replace it |
| Shares are not authenticated | `docs/roadmap.md:420`: "the vault's `SealedBox` has no sender authentication" | A relay could plant a key it knows and have victims encrypt to it. This is the Nextcloud class of break. Shares must be signed by a device that policy allows to share |
| HPKE-shaped, not RFC 9180 | `docs/roadmap.md:310`; `vault.rs:75-76` | Interoperability and review |
| No vault in JS or WASM; `kith-core` does not build for wasm32 as shipped | `kith.md` 1.4: `getrandom` 0.2 needs the `js` feature; `util::now()` traps | The vault must run in the browser core |
| No group public key | Keyrings are symmetric; only a member can wrap to a group | "Share with the finance group" by a non-member needs a group exchange key |
| No hub storage or API for sealed shares | `kith.md` 4.6 | Somewhere to leave a sealed key for an offline recipient |
| Dynamic groups need an online steward | `spec/06-vault.md` 6.4: "the one place where crypto enforcement needs an online party" | In sealed mode that steward is an admin's device, so access for a late joiner can be pending until one is online. State this in the UI |

A staged path that changes no formats [I]: ship the relay and envelope first with document
keys that the deployment also holds under a KMS key (readable mode by construction), then
stop keeping the server's copy when the rows above are closed. The log, snapshot and client
code are the same on both sides of that switch.

---

## 5. The editor in a Rust/WASM client

### 5.1 Options

| Option | State on 2026-11-22 [V] | Verdict |
|---|---|---|
| **ProseMirror** (`prosemirror-view` 1.43.0, MIT) through **Tiptap** (`@tiptap/core` 3.35.0, MIT) | Largest ecosystem; `y-prosemirror` 1.3.7, `@tiptap/y-tiptap` 3.3.1; used by Nextcloud Text. Tiptap's comments, version history and AI are paid platform features [V tiptap.dev via search]; we do not need them | **Rich documents and notes** |
| **Lexical** 0.53.0 (MIT) with `@lexical/yjs` | What Proton Docs ships, sealed, at scale | Sound second choice |
| **CodeMirror 6** (`@codemirror/view` 6.43.15, MIT) with `y-codemirror.next` 0.3.6 | The standard for code and Markdown | **Plain text and Markdown** |
| BlockNote 0.57.0 | MPL-2.0 core; the DOCX and PDF exporters and multi-column are "GPL-3.0 OR PROPRIETARY" | Use only the core, if at all; CryptPad chose it for Notes |
| Milkdown 7.23.0 (MIT) | Markdown-first ProseMirror | Possible for notes; smaller community |
| Slate 0.147.4 (MIT), Quill 2.0.3 (BSD-3, last release 2024-11) | React-bound; stagnant | No |
| `ywasm`/`yrs` only, editor bound from Rust | No editor binding targets it; observers "incompatible with yjs" [V parity table] | No |
| **Rust-native: `taino-edit`** 0.7.0 | "Native Rust WYSIWYG rich-text editor framework for Leptos and Dioxus"; first release 2026-05-21, one owner, no collaboration, no stated IME support | Not credible yet |
| **Rust core driving contenteditable: element-hq/matrix-rich-text-editor** | Rust model with WASM and mobile bindings; scope is a chat composer; "still in an early stage" | Proof that the pattern works; not a document editor |
| `leptos-tiptap` 0.10.0, `tiptap-rs` 0.1.7 | Thin wrappers over the JavaScript Tiptap | Shows the island is the normal answer in Rust frameworks |
| **EditContext API** | Chrome and Edge 121+; Firefox no (bug 1904161); Safari no (WebKit 269922); still marked experimental [V MDN browser-compat-data 8.1.10] | Cannot be the only input path |
| Canvas-rendered (egui 0.37, Vello with Parley 0.13, Makepad, GPUI) | Text layout in Rust is good now; input methods, selection, screen readers and mobile keyboards are not solved on the web without EditContext | Not for text documents |

A rich-text editor is IME composition, bidirectional text, selection, clipboard, drag and
drop, spell-check, accessibility, mobile keyboards, tables and undo. ProseMirror and
CodeMirror have about a decade each in those. Writing that in Rust is a multi-year project
with no user-visible gain. The Rust client should treat the editor as a component it hosts.

### 5.2 The island

```
<kin-editor> custom element in the Leptos/Dioxus app
  └─ <iframe sandbox="allow-scripts" src="editor origin">     (Proton does the same: "presented
       ProseMirror or CodeMirror + yjs + y-binding              ... in a sandboxed iframe" [V])
       postMessage(transferable ArrayBuffer):
         out: update bytes, awareness bytes, "export this", selection info
         in:  remote update bytes, remote awareness, theme tokens, commands
Rust core (WASM): everything else
```

- The island sees the plaintext of the one open document and nothing else: no keys, no
  tokens, no network (`connect-src 'none'`, which also serves R4).
- The Rust core treats Yjs updates as bytes. It links `yrs` (98 KB brotli [M]) for the jobs
  that need to understand them: merging a tail into a snapshot, checking a snapshot's state
  vector, headless export, building the search index.
- Pairing today: `yjs` 13.6.x with `y-prosemirror` 1.3.x in the island; `yrs` 0.28.x in Rust.
  Decide by test whether to enable `small-client`; my round trip passed without it [M]. Put
  cross-language update fixtures in CI.
- The island is lazy-loaded, so the mail app pays nothing for it.
- Skinning (R10): the island takes CSS custom properties from the host theme.

### 5.3 Recommendation per document kind

| Kind | Editor | CRDT shape | Notes |
|---|---|---|---|
| (a) Notes | Tiptap/ProseMirror with a small schema | One `Y.XmlFragment` | A note is a small document; same machinery |
| (b) Rich documents | Tiptap/ProseMirror, full schema with tables and images | `Y.XmlFragment`, a `Y.Map` for metadata, comments in a second stream | Images are sealed blobs referenced by id, never inlined in updates |
| (c) Plain text, Markdown | CodeMirror 6 | One `Y.Text` | Ship this first; it exercises the whole relay with the smallest editor |
| (d) Whiteboards, later | Excalidraw 0.18 (MIT) in an island | `Y.Map` of elements, last writer wins per element | tldraw's licence forbids production use without a key [V] |
| (e) Spreadsheets, later | IronCalc 0.9.1 engine in the Rust core; grid UI in Rust or its own widget | `Y.Array` of row ids, `Y.Array` of column ids, `Y.Map` of cells keyed by `(rowId, colId)`; each client recalculates | Univer keeps collaboration and XLSX in its commercial server [V]; HyperFormula is GPL-3.0 [V] |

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
| **LibreOffice WASM** (ZetaOffice; `zetajs` 1.2.0, MIT, 2025-05-30) | MPL-2.0 engine | Yes | "around 50MB even after Brotli compression", about 800 MB of RAM, needs cross-origin isolation headers [V filestash.app 2026-05-25]. No realtime collaboration |
| **Univer** | Apache-2.0 core, 1.6.0 | Editing yes | "Server SDK adds backend services for real-time collaboration, edit history, and Office file import and export"; commercial [V README] |
| **IronCalc** | MIT OR Apache-2.0, 0.9.1 | Yes, Rust | Engine plus XLSX reader and writer |
| `mammoth` 1.13.0 (BSD-2), `docx` 9.16.0 (MIT), `docx-rs` 0.4.22 (MIT), `calamine` 0.38.0, `rust_xlsxwriter` 0.104.0 | - | Yes | DOCX to HTML preview; DOCX writing; XLSX reading and writing |
| `pandoc-wasm` 1.1.0 | GPL-2.0-or-later | Yes | Licence: optional separate module at most |
| **WOPI** | Protocol | **No by design**: the editor's server fetches the file with a token | Readable mode only |

### 6.3 Recommendation

1. **Files first (R5).** PDFs and Office files are sealed blobs in the file tree with sharing.
   View PDFs with PDF.js in the sandboxed island; annotate and fill forms there; each save is a
   new sealed version. Thumbnails from hayro in the Rust core.
2. **Preview Office files client-side**: DOCX through `mammoth`, XLSX through IronCalc or
   `calamine`. PPTX has no good small renderer; offer download.
3. **Native documents and sheets are Kin's own types**, with import from and export to DOCX,
   ODT, XLSX, Markdown, HTML and PDF done in the client.
4. **Full Office fidelity is a plug-in, not core.** In readable mode: Collabora Online over
   WOPI (MPL-2.0, mature, the server sees plaintext, which that org has chosen). In sealed
   mode: the Euro-Office or ONLYOFFICE client-side editor as a separately distributed AGPL
   component in an iframe, following CryptPad. Do not put it in the Apache-2.0 image; the
   owner should take licence advice first, given the live dispute.
5. **PAdES signing** is a later Rust feature (`lopdf` incremental update plus a CMS
   signature); neither PDF.js nor Kin's v1 needs it.

Strongest alternative: make LibreOffice WASM the sealed-mode editor. It loses on the 50 MB
download, 800 MB of memory and the lack of co-editing.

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
| Robots | Keep | An agent is a principal with a device key (`--kind agent`) that someone adds to a document. It speaks the relay protocol and can expose document tools over MCP [R]. In sealed mode nothing can act on a document it was not given a key for; the org compliance service of 4.3.9 is such a robot |
| Gadgets | Later | Sandboxed iframes with a sub-document as shared state and a `postMessage` API, declared in the app manifest (R15), with no network unless approved (R4) |
| One data model for mail and documents | **Drop** | This is what the retrospectives blame. Share the substrate instead: file tree, blobs, Kith sharing, sealed envelope, change feed, relay |
| Character-by-character live typing | Drop as a goal | Flushing four times a second is enough and leaks less |
| "A spec, a protocol and implementations" | Keep | Publish the envelope and relay as a short normative spec with test vectors, as Kith does |

---

## 8. How it fits the suite

### 8.1 Where documents live

- A collaborative document is a **JMAP FileNode** of type File with a Kin media type (to be
  named with `conventions.md`; placeholder `application/vnd.cartertech.kin.doc`). It sits in
  folders, is listed, moved, shared and trashed like a PDF.
- Its `blobId` is the latest sealed snapshot. A client that knows nothing about realtime can
  still download, back up and restore the document through plain JMAP.
- The live tail is reached through a capability announced in the JMAP session object
  (relay URL and limits). Metadata the server may see (size, modified time, who has access)
  is ordinary FileNode data, so GraphQL (R19) and JMAP expose it for free; content is not.
- Tables [I]: `doc_head(doc_id, seq, chain_hash, lineage, revision, snapshot_blob,
  covers_seq)`, `doc_record(doc_id, seq, kind, sender, envelope bytea, received_at)`,
  `doc_snapshot(doc_id, blob_hash, covers_seq, parents[], author, created_at, pinned,
  sealed_label)`.

### 8.2 Permissions and keys

| Layer | Mechanism |
|---|---|
| Who may read, write, comment, share | Kith: Cedar policies over the FileNode tree, the same engine as every other Kin action. FileNode `shareWith` is the storage form; rights inherit down folders ("the union of the rights granted ... on the node and on all its ancestors" [V draft section 6]) |
| Who can decrypt | A Kith keyring per shared subtree: sharing a folder shares one keyring; a document shared on its own gets its own. Document keys hang off the parent's key, as in the WNFS design Kith plans to adopt [V spec 6.5] |
| Enforcement on the relay | Rights by Cedar from the token; epoch from the record header; nothing from content |
| Delegation | A Kith delegation gives a token; in sealed mode the delegate also needs the key, sealed by the delegator's device |
| Removal | Policy change at once on the relay; re-key (new lineage) for future content |

### 8.3 Offline (R16)

- The Rust core keeps the snapshot, the applied tail and an outbox of unsent plaintext updates
  in the browser's private file system or IndexedDB, wrapped with a device key.
- On reconnect: read records after the last sequence number (or the newest snapshot if the
  tail is gone), apply, then seal and send the outbox under the current epoch. Yjs merges
  whatever happened meanwhile.
- If the user was removed while offline, the relay refuses the outbox. The client keeps the
  edits as a local copy and says so.
- File-tree changes made offline are queued JMAP calls with state conditions, replayed in
  order; a conflict becomes a "conflicted copy", as in every sync client.

### 8.4 Versions and named snapshots (R17)

- Every snapshot record names its parent snapshots, so versions form a signed,
  content-addressed DAG: commits without the working tree. A named version is a pinned
  snapshot with a sealed label; pinning exempts it and its tail from garbage collection.
- Restore is a forward edit: load the old version beside the live one and replace the content
  in a normal transaction. History is never rewritten, and collaborators see a normal change.
- Diff between versions is computed in the client from the two decoded documents. Per-author
  attribution inside a version needs Yjs 14.
- Git itself is the wrong tool for the document body (binary CRDT state, sealed), but the
  shape is the same and the chain can be exported as a bundle of sealed blobs.

### 8.5 Export to open formats

- On demand in the client: Markdown, HTML, DOCX, ODT later, PDF.
- **At rest, automatically:** when a version is named, and at most hourly otherwise, the
  saving client also writes a sealed rendition (HTML or Markdown with assets) next to the
  CRDT snapshot. It is what a non-Kin tool, a backup or the compliance service reads, and it
  is the answer to "what if Kin goes away": Skiff's users had six months [V].

### 8.6 Notes, tasks, calendar, contacts

| Data | Sync | Why |
|---|---|---|
| Notes | The document relay | Rich text edited offline on several devices is the CRDT case |
| Long text inside other objects (an event's or task's description) | Optional linked document | Same |
| Tasks, calendar events, contacts | JMAP objects (JSCalendar, JSContact, Tasks). When sealed, the server cannot apply per-property patches, so the client reads, merges three ways per property against its cached base, and writes back conditionally (`ifInState`, `draft-ietf-jmap-conditional`), retrying on conflict | Fields are independent; conflicts are rare; scheduling, free/busy and uniqueness need a server that decides, which a CRDT does not provide [V Loro "When Not to Use CRDTs"] |
| Order within shared lists | A fractional index per item, last writer wins | No sequence CRDT needed |
| Folder tree | JMAP FileNode | Server-authoritative; moves are validated |
| "Something changed" for all of the above | The same backplane and push channel (JMAP push over SSE or WebSocket) | One fan-out system |

---

## 9. Build order

| Phase | Deliver | Depends on | Done when |
|---|---|---|---|
| 0 | Files: sealed-ready blobs in the FileNode tree, sharing, PDF.js viewer island, hayro thumbnails | Drive app | A shared PDF opens, annotates and saves a new version |
| 1 | **Relay v1** and the envelope spec with test vectors; plain-text and Markdown notes on CodeMirror 6 with `Y.Text`; presence; offline outbox; compaction; `yrs` in the core; cross-language fixtures in CI | Postgres, backplane, Kith tokens | Two browsers and one offline browser converge; the log stays under twice the snapshot; a chain-hash mismatch test fails loudly |
| 2 | Rich documents on Tiptap/ProseMirror in the sandboxed island; images as blobs; comments stream; version list, named versions, restore; client export to Markdown, HTML, DOCX, PDF; sealed renditions | Phase 1 | A 100-page document loads from snapshot in under 100 ms on a mid-range phone, excluding download |
| 3 | **Sealed mode on**: browser device keys, authenticated shares, re-key on removal, scheduled rotation, public links, the org service principal and readable mode, client search index | The Kith items in 4.5 | The relay's database contains no plaintext; removing a member makes new content unreadable to them in a test |
| 4 | Suggestions on Yjs 14; agents over the relay and MCP; previews for DOCX and XLSX | Yjs 14 stable | - |
| 5 | Sheets on IronCalc; whiteboard on Excalidraw; Office plug-ins (Collabora over WOPI in readable mode; Euro-Office or ONLYOFFICE client-side as an optional AGPL component) | Licence decision | - |
| 6 | Federation: OCM share notices; foreign `did:kith` clients on the home relay; relay mirroring | OCM draft maturity | A user on deployment B edits a document homed on deployment A |

If Kith's vault work lands late, phases 1 and 2 still ship in readable mode with the server
holding a wrapped copy of each document key, and phase 3 removes that copy without touching
formats (4.5). If the owner wants sealing from the first collaborative release, phase 3's
Kith items move in front of phase 1.

---

## 10. Risks, assumptions, open questions

### Risks

1. **Kith's vault is not ready** (4.5). Sealed collaboration depends on six changes there.
2. **Yjs 13 to 14 transition.** v14 renames the package, widens client ids and replaces the
   ProseMirror binding; it has been in RC for at least eight months. Pin 13.6 now, tag every
   snapshot with its format, and budget a migration.
3. **Browser-delivered code** weakens every end-to-end claim (4.4).
4. **A member with write access can corrupt a document** and the relay cannot tell. Version
   history and signed authorship are the remedy.
5. **Log growth** if clients do not compact (CryptPad's 3.8 GB log for 23 MB of content [V
   `cryptpad.md`]). Enforce a per-document tail quota on the relay: refuse appends past it
   until a snapshot arrives.
6. **The JavaScript island** contradicts a strict reading of "the web client is Rust compiled
   to WASM". There is no credible Rust editor to offer instead.
7. **Licence traps**: json-joy (AGPL), BlockNote XL packages (GPL), tldraw (key required),
   HyperFormula (GPL), MuPDF (AGPL), ONLYOFFICE and Euro-Office (AGPL plus disputed terms),
   Univer's server (commercial), `@y/redis` (AGPL or proprietary).
8. **Single-vendor dependencies**: Yjs is essentially one maintainer plus the y-crdt team;
   Loro is one small company. The relay being CRDT-agnostic is the hedge.
9. **Metadata**: sealed mode still reveals the collaboration graph and activity timing.
10. **My benchmark** is one trace on one machine; rich-text documents with many format
    changes will behave differently.

### Assumptions I made

- R14 means sealed by default with an org opt-in to decoding, as `requirements.md` reads it.
- The owner accepts a JavaScript editor inside an otherwise Rust client.
- Postgres is present in every hosting mode (single box, cluster, serverless).
- Kin is Apache-2.0, so AGPL and GPL components cannot be linked or bundled.
- A document has one home deployment.

### Open questions for the owner

1. Is a sandboxed JavaScript editor island acceptable under "Rust compiled to WASM"?
2. Must the first collaborative release be sealed, or may it ship readable and seal in phase 3?
3. Should a new collaborator see earlier versions by default?
4. In sealed mode, is "access pending until an admin's device is online" acceptable for
   people who join a dynamic group?
5. May an AGPL office editor be offered as an optional, separately distributed plug-in?
6. How long should the relay keep the fine-grained tail (default proposed: 30 days)?
7. Is per-update authorship (who typed what) wanted in audit, or only who saved which version?
   It decides whether to keep one signature per update.
8. Should Kin implement OCM for plain file sharing with Nextcloud-family servers?

### Needs more research

- Yjs 14's stable date, update-format compatibility with 13, and attribution storage cost.
- Loro `%ELO` and Keyhive/Subduction again in six months.
- Whether `yjs` 13 handles 53-bit client ids everywhere (awareness, undo, snapshots).
- Rich-text benchmarks on a formatting-heavy trace.
- Passkey PRF as the wrap for browser device keys [R], with the Kith report's author.
- PAdES signing in Rust and WASM.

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

---

## Appendix A. Experiments

All under
`/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-collab/`.

| What | Files | Command |
|---|---|---|
| Trace replay, sizes, load time, heap | `bench/Cargo.toml`, `bench/src/main.rs`, `traces/automerge-paper.json.gz`; output `bench/results-run1.txt`, `bench/results-run2.txt` | `cargo build --release`, then `crdt-bench traces/automerge-paper.json.gz {yrs,loro,automerge} {1,50}` with `YRS_OBSERVE=1`, `LORO_UPDATES=1`, `AM_UPDATES=1` to count per-update bytes |
| WASM code size | `wasmsize/` (four `cdylib` crates); output `wasmsize/results.txt` | `cargo build --release --target wasm32-unknown-unknown -p w-yrs` and so on; `gzip -9`, `brotli -q 11` |
| Yjs 13 to yrs 0.28 round trip | `interop/js/make.mjs`, `interop/rs/src/main.rs`, `interop/js/check.mjs`; output `interop/interop-result.txt` | `node make.mjs`, run `interop`, `node check.mjs` |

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
