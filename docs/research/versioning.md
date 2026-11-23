# Version history for Kin: git, something like git, or something else

Research date: 2026-11-22. Scope: requirement R17 ("verision history tracking perhaps through something like
git"), read together with R14 (sealed by default, confirmed by the owner today), R16 (offline edits that merge),
R13 (realtime documents), R5 (files and folders with sharing), R8 (Postgres and object storage), R9 (Kith), and
where they touch history: R15 (manifests), R18 (fan-out), R19 (GraphQL), R20 (SSE, serverless), R21 (hosting
modes).

How to read the claims:

| Mark | Meaning |
|---|---|
| **[V]** | Verified in this session by reading the primary source named beside it: a file the previous agent on this brief saved today and I re-read, a crate's own source in the local cargo cache, a local man page, or a URL I fetched |
| **[M]** | Measured today on this machine (Apple M4 Max, 16 cores, 64 GB, rustc 1.100.0, git 2.56.0). Harness and raw output in Appendix A |
| **[S]** | Seen in a search-result summary only, not read at the primary source |
| **[R]** | Recalled from training data, not re-checked today. Treat as a lead |
| **[I]** | My inference or design proposal |

Abbreviations for local sources: `sv:` = this report's scratch directory
`/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-versioning/`;
`sv:web/…` are copies of primary documents (READMEs, specs, source files, licences) fetched today from GitHub,
the IETF, the AT Protocol site and Ink & Switch; `sv:crates/…` are crates.io sparse-index entries and the
`Cargo.toml` of each `.crate`; `sv:gh/…` are GitHub release, tag and commit feeds; `cargo:` = crate source in
`sv:exp/cargo-home/registry/src/index.crates.io-1949cf8c6b5b557f/`; `rfc/` = the shared
`research/rfc/` folder.

Sibling reports read and built on: `collab.md` (its final version, which hands this report the version API,
retention, erasure and the git verdict, its §0 and §8.4), `e2ee.md`, `kith.md`, `conventions.md`, `jmap.md`,
`client.md`, `api.md`, `realtime.md`, `inspiration.md`, `product.md`, `cryptpad.md` and `mail.md`, all finished,
and the draft of `storage.md` (`scratch-storage/part1.md`, `part2.md`), still being written; `offline.md` had
not appeared. Section 14 lists where I agree with them and the four places I propose a change.

---

## 0. The answer

**Something like git, not git, and not one git-like repository for everything.** Keep Postgres as the system
of record and borrow git's ideas exactly where they pay: every version of every object is an immutable,
sealed, content-addressed object with parent links, signed by the Kith device that wrote it, and old versions
are kept by not deleting them yet. Files get versions as manifests over content-defined chunks, so a new
version stores only what changed (measured: one edited paragraph in a 16 MB `.docx` with images stores 2 to 6%
new data, against 100% for the fixed 1 MiB blocks the current drafts use); folders get point-in-time
restore and a ransomware "rewind" from temporal rows; collaborative documents keep the signed snapshot DAG that
`collab.md` already specifies; contacts, events, tasks and destroyed mail use the shape of the IETF JMAP
Object History draft (old generations kept for a window, restore through `/set`), and an account operation
log makes every move, flag change and delete undoable; sharing, policy and settings changes go into a signed
hash chain. Real git is the wrong store: it has no per-path read permission, it loses delta compression,
deduplication, revocation and metadata privacy the moment content is encrypted (git-crypt's and
git-remote-gcrypt's own documentation say so), its merges need plaintext, and a mailbox does not fit a
commit-per-change model (measured: one flag change in a one-million-record Merkle search tree rewrites
15 blocks and 5.9 KB). What git would have bought, the design delivers anyway: history lists, diffs in the
client, restore, branches for documents, folder rewind, tamper-evident signed history, and an export that
ordinary `git clone` can read.

### Decisions

| # | Decision | Recommendation | Strongest alternative | Why the alternative loses | Confidence |
|---|---|---|---|---|---|
| D1 | Where history lives | **Option C**: Postgres is the system of record; versions are immutable sealed objects addressed by hash; Merkle structures only for folder checkpoints, the document snapshot DAG and the audit chain (section 5) | Option A: one signed content-addressed repository per account, AT Protocol style, Postgres as a derived index | Write amplification on mail (15 blocks per flag change at 1M records [M]), one writer per repository while Kin has a server plus N offline devices, and JMAP still needs every Postgres index, so A = B plus a tree | high |
| D2 | Real git | **Not a store. An export**: a read-only `git-remote-kin` helper and a browser "download as git bundle", both built client-side for sealed data with `gix-*` plumbing | A git repository per user or per shared folder, Forgejo style | No path-level read ACL; encryption breaks delta, dedup and revocation; plaintext merges; SHA-1 still the default; repacks, locks and millions of directories to operate (section 1) | high |
| D3 | File content storage | **Manifest over content-defined chunks**: FastCDC v2020 with a gear table derived from the ring key, 64 / 256 / 1,024 KiB (min / avg / max), each chunk sealed alone, chunks packed into ~16 MiB pack objects | Whole-file version objects with 1 MiB STREAM framing (`e2ee.md` D16, `storage.md` composites) | An insertion or a re-zipped office file makes 90 to 100% of the bytes new under fixed blocks, 0.1 to 6% under CDC [M]; e2ee.md already names chunk dedup as the missing step | medium-high |
| D4 | Chunk keys and ids | Keyed-deterministic per **ring and lineage** (`D_l` from `K(l,0)`), chunk keys listed inside the sealed manifest, so a version is readable exactly by whoever can open its manifest | Keyed-deterministic CEK per whole file per ring and epoch (`e2ee.md` 5.4) | Deduplicates identical files only, not versions; resets at every "from now on" epoch, which an org turning on its compliance reader triggers for a whole drive | medium (needs the same crypto review e2ee.md asks for) |
| D5 | Version identity | A version's content address is the CIDv1 (raw, sha2-256) of its **sealed** manifest bytes, as `collab.md` addresses snapshots; the plaintext `dm-unixfs-1` CID and the whole-file SHA-256 live inside the manifest | JMAP `blobId` = plaintext CIDv1 (`storage.md` draft D5) | Tells the bucket owner which known files a tenant holds; `conventions.md` §4.2 and `e2ee.md` 9.1 forbid it for sealed data | high |
| D6 | Folder history | **Temporal node-state rows** (`created`, `replaced`) plus forward-only rewind; signed Merkle checkpoints derived from them for export and anti-rollback | WNFS-style Merkle tree as the source of truth | Every write rewrites the path to the root and concurrent writers must merge trees; JMAP still needs relational queries | high |
| D7 | Documents and notes | As `collab.md` D16 and D20: a version is a **save point**, the rendition stored as the FileNode's blob (so an ordinary file version) plus a signed snapshot reference in a per-document DAG; named versions pinned; restore as a forward edit; later, **branches as forked relay streams merged by applying the `yrs` update diff** | CRDT-native full history (Loro, Automerge) | Memory and size grow with every change; history cannot be trimmed under sealing without losing offline merges (`collab.md` 3.4) | medium-high |
| D8 | Contacts, events, tasks | Keep old sealed generations for 30 days; expose with the **Object History -04** shape under a vendor URL until it settles (`jmap.md` D2) | A per-record CRDT | Records need server-side invariants (scheduling, uniqueness) that CRDTs do not give (`collab.md` D15) | high |
| D9 | Mail | Messages are immutable; history = draft generations, **an operation log with before/after metadata** (universal undo), destroyed-message recovery through Object History | Per-message version history | Nothing in a delivered message changes except metadata, which the log already records | high |
| D10 | Sharing, policy, settings | Signed, hash-chained audit entries in `pvlt`'s log format, cross-referenced to ring epoch records and Kith policy roots | A transparency log (Trillian-style Merkle log) | Needs a second service; nothing in v1 needs third-party inclusion proofs | medium |
| D11 | Authorship | Every client-written version is signed by a Kith device key inside the seal; server-written versions by the host agent; the server records the token's device too | Trust the server's record of who wrote what | In sealed mode the server is not trusted with integrity; `collab.md` D5 already signs every update | high |
| D12 | Retention | Nextcloud's thinning ladder, a count cap (200), a space cap (50% of free quota), named versions kept, legal hold over everything; history **not** charged to the user's quota | Keep everything | Storage grows without bound; Object History -04 §8.1 says charging history to quota is "NOT RECOMMENDED" [V] | high |
| D13 | Erasure | "Content-addressed, not content-required": links are hashes, any node's bytes may be absent; delete = drop rows now, GC bytes after a grace period, compact packs, rotate backup keys | Rewriting history (git `filter-repo`) | Changes every descendant id and invalidates signatures; impossible for copies already on devices | high |
| D14 | Merge machinery | One `Merge` registry shared by offline sync and history: base kept by the client, per-type merge functions (Irmin style), jj-style first-class conflicts for record fields that must not be lost silently, last writer wins with the loser kept in history elsewhere, conflicted copies for files; `offline.md` picks per type | Last writer wins everywhere | Silently loses one side of every concurrent edit | high |
| D15 | API | Object History -04 methods for listing and restoring; a vendor `versions` capability for named and pinned versions, document snapshots and `FileNode/rewind`; the same types in GraphQL | A separate REST history API | Generic JMAP clients and the jmap.md rules for vendor extensions favour extending standard methods | medium |
| D16 | Export and backup | CAR v1 per account rooted at a signed checkpoint (AT Protocol MST node format, DAG-CBOR, SHA-256) | A tarball of decrypted files | Not verifiable, not incremental, and sealed data must stay sealed in backups | medium |
| D17 | Does a new collaborator see old versions? | **"From now on" by default** (consistent with `e2ee.md` 8.1 rule 3 and Object History -04 §8.2); the owner may grant history per share | History for every editor (Google Docs) | Gives away more than the owner may intend; owner decision (section 15) | medium |

---

## 1. Git itself

### 1.1 The object model, and what packfiles actually do

- **Objects.** A blob is bytes; a tree is a sorted list of (mode, name, object id); a commit names one tree, its
  parents, author, committer and message, optionally a signature; a tag names an object. The id is a hash of
  the type, length and content [R]. SHA-1 is still the default. Git 3.0 "will change the default hash
  algorithm to "sha256" for newly initialized repositories", with no release date, and also changes the
  default ref storage to `reftable` and the default branch to `main` [V `sv:web/git-BreakingChanges.adoc:80-171`].
  SHA-256 repositories work today: jj 0.45.1 started writing commit signatures in SHA-256 Git repositories
  "under the `gpgsig-sha256` header, as Git does" [V `sv:web/jj-CHANGELOG.md:487-491`]. Current release
  v2.55.1 (2026-11-03), master at v2.56 [V `sv:gh/git__git.releases.atom`, `sv:web/git-VERSION-GEN:3`].
  Rust becomes mandatory to build Git in 3.0 [V BreakingChanges:185-215].
- **Packfiles and deltas.** Loose objects are zlib-deflated files. `git pack-objects` sorts objects "by type,
  size and optionally names and compared against the other objects within `--window`", stores an object as a
  delta when that saves space, and limits chains by `--depth`; defaults 10 and 50, maximum depth 4095
  [V `man git-pack-objects`, git 2.56.0]. Files above `core.bigFileThreshold` (default 512 MiB) are "stored
  deflated in packfiles, without attempting delta compression" and treated as binary, so `git diff` and
  `git log` do not diff them [V `man git-config`].

**Measured: git's deltas against content-defined chunking [M].** The same synthetic version pairs that the
chunking experiment uses (Appendix A.1), written with `git hash-object -w` and packed with
`git pack-objects --window=10 --depth=50` (no commits made). Percentages are the bytes stored for the version
that is not kept whole (git's delta, or for the chunkers the new chunks of version 2), as a share of the file
size.

| Version pair | Size | git delta | FastCDC 16/64/256 KiB | FastCDC 64/256/1024 KiB | Fixed 1 MiB |
|---|---|---|---|---|---|
| `.docx`, text only, one paragraph edited (whole document deflated) | 175 KB | 100% (no delta found) | 100% | 100% | 100% |
| `.docx` 16.2 MB, 10 images, one paragraph edited | 16.2 MB | **0.67%** (108,267 B delta) | 2.09% | 5.82% | 100% |
| `.pptx`-like 87 MB, 60 media files, one slide's text | 87.2 MB | **0.12%** (104,803 B) | 0.46% | 1.21% | 100% |
| 64 MiB binary, 5 KB inserted at 10% | 67.1 MB | 0.007% (4,678 B) | 0.11% | 0.97% | 90.63% |
| 64 MiB binary, one byte prepended | 67.1 MB | 0.006% (3,844 B) | 0.29% | 0.59% | 100% |
| Markdown 2.2 MB, one paragraph | 2.27 MB | 0.04% (887 B) | 2.95% | 13.13% | 53.85% |

What this says:

1. **Byte-level deltas beat chunking** on office files, by about 3x against a 64 KiB average chunk and 9x to
   10x against a 256 KiB average, because a delta can copy any run of bytes while a chunk store can only reuse
   whole chunks.
2. **Both fail on a small, fully deflated document**: after the edit point the deflate stream differs
   everywhere. Only a format-aware store (inflate the ZIP members, store them separately) would help; for a
   175 KB file it is not worth it.
3. **Git delta needs both plaintexts in memory at pack time**, chooses bases by heuristics, and builds chains up
   to 50 deep. Under R14 the server never has plaintext, so deltas could only be made in a client, and every
   pruned version that is somebody's delta base forces re-deltification. Chunking is decided at write time,
   needs no other version, and survives deleting any version. That trade is why section 4.2 picks chunks.
4. Git kept the **larger** version whole and stored the other as a delta (its size-ordered window), which
   here was usually the newer one; nothing guarantees that the version users read most is the cheap one to
   read.

### 1.2 Large files

| Mechanism | State | What it gives | Limits for Kin |
|---|---|---|---|
| **Git LFS** | v3.8.1 (2026-10-22), active [V `sv:gh/git-lfs__git-lfs.releases.atom`] | Pointer files in git, content on an HTTP store, file locking API [R] | A second protocol and server; the pointer reveals size and SHA-256 of the plaintext [R] |
| **Partial clone, promisor remotes** | In git; "Many promisor remotes can be configured and used" [V `sv:web/git-partial-clone.adoc:188-198`] | `--filter=blob:none` clones fetch blobs lazily | A performance feature, not an access-control boundary: the server still has every object [I] |
| **Large Object Promisors** | A design document in git's tree: a promisor remote "used to store only large blobs", on object storage through a remote helper; "aims to especially improve things on the server side"; "we don't pretend to fully replace Git LFS" [V `sv:web/git-lop.adoc:1-60`] | Big blobs on S3 without LFS pointers | Work in progress; plaintext |
| **git-annex** | Haskell, AGPL [R] | Git tracks keys, content lives in special remotes | Licence; a second model |

### 1.3 Encryption

| Tool | State | How it works | What it cannot do |
|---|---|---|---|
| **git-crypt** | 0.8.0 (2025-09-24) [V `sv:gh/AGWA__git-crypt.releases.atom`] | Clean/smudge filters encrypt chosen files deterministically, "semantically secure under deterministic chosen-plaintext attack" so git can tell whether a file changed; it "leaks no information beyond whether two files are identical or not" [V `sv:web/git-crypt-README.md:88-93`] | "does not encrypt file names, commit messages, symlink targets, gitlinks, or other metadata"; "does not hide when a file does or doesn't change, the length of a file"; "does not support revoking access ... (there's no support for rotating the key)"; "Even the smallest change to an encrypted file requires git to store the entire changed file" [V lines 98-125] |
| **git-remote-gcrypt** | 1.5 (2022-08-21); commits until 2026-08 [V `sv:gh/spwhitton__git-remote-gcrypt.*`] | A remote helper: each packfile encrypted with a fresh random key, a signed encrypted manifest lists packfile hashes and keys, re-encrypted to all participants on each push [V `sv:web/gcrypt-README.rst:139-141,200-216`] | With a git URL or sftp backend it requires "uploading the entire repository history with each push ... it can easily get to the point that continued usage of git-remote-gcrypt is impractical" [V lines 160-172]; no server-side GC, no dedup across packs, membership is all or nothing |

Both are honest about it: **git can carry ciphertext, but then it is a dumb, ever-growing file store with no
revocation**, which is exactly what Kith's rings (lineage on removal, epoch for "from now on") exist to avoid.

### 1.4 Running git as a multi-tenant server

- **Granularity.** One repository per user mixes everything a user can see, but a shared folder belongs to
  several users; one repository per shared folder turns a drive with thousands of shared folders into thousands
  of repositories and still cannot express "this subfolder is shared with Bob" without nesting (submodules)
  [I].
- **No path-level read permission.** Fetch transfers the object graph reachable from the requested refs; a
  user who may read a commit may read every tree and blob under it. Partial clone and sparse checkout reduce
  transfer, not access [I, from the protocol in 1.2]. Kith decides access per object (`kith.md` decision 6:
  folder ACLs flattened in SQL); git cannot follow.
- **Operations at scale.** Repositories are directories on a POSIX filesystem (loose objects, packs, refs);
  S3 needs a custom object database (libgit2 has pluggable ODB and refdb backends [R]). Each repository needs
  periodic maintenance (`git gc` / `git maintenance`: repack, prune, expire) that costs CPU and IO per
  repository; GitHub (Spokes) and GitLab (Gitaly) built whole fleets of tooling for this [R]. Concurrent
  writers coordinate through `.lock` files on refs; `reftable` (the Git 3.0 default) makes multi-ref updates
  atomic and uses "geometric compaction after every write" [V BreakingChanges:122-166].
- **Renames** are not recorded; they are guessed at diff time by similarity [R]. jj adds explicit copy tracking
  in its backend (`TreeValue::File { id, executable, copy_id }`) [V `sv:web/jj-core_src_backend.rs:399-416`].
- **Binary diffs and merge drivers.** Binary files get no textual diff (and none above the 512 MiB threshold);
  custom merge drivers are defined "in the .git/config file, not in the gitattributes file" [V
  `man gitattributes`], i.e. per installation, not shipped inside the repository: a server merging Kin's types
  would need its own configuration, and it would need plaintext.

### 1.5 The Rust options

| Crate | Version (date) | Licence | State | wasm32-unknown-unknown [M] |
|---|---|---|---|---|
| `gix` (gitoxide) | 0.90.0 (2026-10-22), MSRV 1.88; CLI v0.61.0 (2026-10-23); commits today [V `sv:crates/gix.sparse`, `sv:gh/GitoxideLabs__gitoxide.*`] | MIT OR Apache-2.0 | Clone, fetch, status, blame (plumbing), commit, checkout, objects, refs, index, config: yes. **Push and rebase: not implemented** [V `sv:web/gitoxide-README.md:40-63`]. Merge: blobs with drivers and diff3/zdiff, trees, commits with recursive merge bases [V `sv:web/gitoxide-crate-status.md:425-447`]. SHA-256 behind the `sha256` feature of `gix-hash` [V Cargo.toml] | **Fails**: `gix-sec` calls `libc::geteuid` and `Metadata::uid` [M `sv:exp/logs/gix.log`] |
| `gix-object` 0.66.1, `gix-hash` 0.28.1, `gix-pack` 0.77.0, `gix-diff` 0.70.0, `gix-merge` 0.23.0, `gix-odb` 0.87.0 | all 2026-10-22 | MIT OR Apache-2.0 | Plumbing; `gix-pack` has a `wasm` feature and declares wasm32 targets in its QA metadata [V `sv:web/gitoxide-gix-pack_Cargo.toml:42-43,115-118`] | **Pass** [M] |
| `git2` | 0.21.0 (2026-05-18) on `libgit2-sys` 0.18.8+1.9.7 (2026-08-21); libgit2 2.0.0-rc.1 out (2026-10-14) [V] | MIT OR Apache-2.0 (libgit2 GPL-2.0 with linking exception [R]) | Mature C library | **Fails**: libgit2's C sources need `time.h` [M `sv:exp/logs/git2.log`] |

So a browser can build git objects and packs with `gix-object` and `gix-pack` (useful for the export in D2),
but not run a git client.

### 1.6 What real git would buy, and who does it

- **Interop**: `git clone` a folder, use every diff, blame and bisect tool, mirror to any forge [R].
- **Precedents.** Radicle keeps issues and patches as "collaborative objects" under `refs/cobs/<type>/<id>` and
  signs each peer's refs in `refs/rad/sigrefs`; releases 1.7.0 and 1.7.1 came in March 2026, followed by a
  "Disclosure of Vulnerability in Signed References" dated 2026-03-30 [S radicle.xyz, docs.rs radicle-cob].
  Forgejo 17.0 (2026-10-15) hosts many git repositories per instance and is GPLv3+ [S forgejo.org]. Jujutsu
  uses git as its storage backend [V]. Irmin has a git-compatible backend [V `sv:web/irmin-README.md:106-107`].
  `prollytree` versions a key-value store in git [V `sv:web/prollytree-README.md:12-20`].
- **The lesson from them**: projects that store in git do so for code-shaped data and for interop with git
  tooling. Radicle's own signed-refs disclosure shows that bolting signatures and multi-party semantics onto
  git refs is subtle even for a team that does nothing else.

### 1.7 Verdict on git

Do not use git as Kin's version store. It fails R14 (encryption destroys its compression and gives no
revocation), R9 (no per-path read control), R16 for sealed data (merges need plaintext), and the mail workload.
Use it as an **export format**: a read-only `git-remote-kin` helper (native, `gix-*` plumbing) and a "download
history as a git bundle" action in the web client, both decrypting on the user's device (section 10.6).

---

## 2. Git-like models: content-addressed Merkle DAGs with snapshots

### 2.1 Overview

Versions, dates and licences from the crates.io sparse index and each crate's `Cargo.toml`, project activity
from GitHub feeds, licences of non-Rust projects from the repository page or LICENSE file, all saved today
[V `sv:crates/`, `sv:gh/`, `sv:web/lic-*`]. wasm32 = `cargo check --target wasm32-unknown-unknown` [M].

| System | What it is | Licence | Health, November 2026 | Rust / wasm32 | What Kin takes |
|---|---|---|---|---|---|
| **WNFS** (rs-wnfs) | Versioned, content-addressed file system on IPLD: a public tree and an encrypted private forest | Apache-2.0 | `wnfs` 0.3.0 (2025-10-21); README: "This repository isn't actively developed at the moment, but we do have some maintainers"; last commits are docs (2026-11-16) and a dependency fix (2026-06-15) that is unreleased | Rust plus `wnfs-wasm`; **0.3.0 no longer resolves**: `cid` 0.10.1 needs `core2 ^0.4`, every version of which is yanked [M `sv:exp/logs/wnfs.log`] | Key structure (temporal vs snapshot keys) and blind merge semantics; not the crate (2.2) |
| **Peergos** | End-to-end encrypted P2P storage on IPFS: a CHAMP of encrypted chunks under random labels, cryptree access control [V `sv:web/peergos-README.md:122,163-164`] | AGPL-3.0 | Commits on 2026-11-22 | Java | Ideas only (licence) |
| **IPFS UnixFS and MFS** | UnixFS: dag-pb files and directories (HAMT for large ones); MFS: a mutable root over UnixFS in Kubo, with history only if old roots are kept [R] | MIT (Kubo's repository page) | Kubo 0.43.1 (2026-09-15); UnixFS spec edits 2026-09 [V `sv:gh/ipfs__*`] | Go; small Rust crates | The file identity CID (`dm-unixfs-1`, `conventions.md` §4) and CAR export |
| **Perkeep** | Personal content-addressed store: immutable blobs; "mutable information is represented by storing immutable, timestamped, GPG-signed blobs representing a mutation request"; any past state by "ignoring mutations after a certain point" [V `sv:web/perkeep-overview.md:94-101`] | Apache-2.0 | v0.12 (2025-11-11) after five years; commits 2026-11-16 | Go | The operation-log view of mutable objects |
| **restic / rustic** | Backups: CDC chunks (Rabin, random polynomial per repository, `chunker_polynomial` in the config), SHA-256 ids, chunks packed in pack files with an index, snapshots of trees; `forget` then `prune` [V `sv:web/restic-design.rst:13-83,153-206`, `restic-forget.rst:19-23`] | BSD-2-Clause; rustic Apache-2.0 OR MIT | restic 0.20.0 (2026-11-19); rustic 0.12.0, `rustic_core` 0.14.0 (2026-11-17) | Go; Rust (`rustic_core`, not tested on wasm) | Packs plus index, the two-step forget/prune, `--keep-*` policy vocabulary |
| **borg** | Backups: id = keyed MAC of the plaintext (HMAC-SHA256 or keyed BLAKE3); chunkers `fastcdc` (default in the 2.0 docs, "the Gear table is cryptographically derived from secret key material"), `buzhash` with a per-repository seed against "chunk size based fingerprinting attacks", and `rabin-aes` ("strongest available protection against chunk-size fingerprinting attacks") [V `sv:web/borg-data-structures.rst:186-203,519-580,640-643`] | BSD-3-Clause [R] | 1.4.6rc1 (2026-11-16), 2.0.0b25 (2026-09-28) | Python and C | Keyed chunk ids and a keyed chunker |
| **casync** | rsync plus content-addressed chunk stores | LGPL-2.1 | Last release 2017; last commit 2025-09 | C | Nothing new |
| **Jujutsu** | VCS with stable change ids, an operation log, first-class conflicts, pluggable commit backends (git is the main one) | Apache-2.0 | 0.47.1 (2026-11-05); crates split in 2026: `jj-core` since 0.45 (2026-09), `jj-git-backend`, `jj-default-index` and others since 0.47; MSRV 1.97.1 | `jj-core` 0.47.1 **passes** [M] | Operation log with view merges; the `Merge<T>` conflict algebra; not the engine (2.4) |
| **Pijul** | Patch-theory VCS: changes commute, conflicts are states | GPL-2.0-or-later | `pijul` 1.0.0-beta.26 (2026-10-30), still beta [V `sv:crates/pijul.sparse`] | Rust | Excluded by licence (Kin is Apache-2.0, AGPL and GPL out, owner-confirmed) |
| **Dolt / Noms** | SQL database with fork, clone, branch, merge, push on prolly trees [V `sv:web/dolt-README.md:3-13`]; Noms was its ancestor | Apache-2.0 | Dolt 2.7.6 (2026-11-21); Noms archived, last commit 2021 | Go | The prolly-tree idea |
| **`prollytree`** | "A probabilistic B-tree with Merkle properties ... Git-versioned key-value store with branching, three-way merge, cryptographic proofs" [V `sv:web/prollytree-README.md:12`] | Apache-2.0 | 0.4.1 (2026-08-27) | Rust; **passes** without default features [M] | Alternative structure for checkpoints |
| **AT Protocol repository** | Per account: signed commits over a Merkle search tree of records, exported as CAR (2.5) | Spec; Rust implementations below | Active (releases 2026-11-21) [V] | `atrium-repo` 0.2.0 (MIT) **passes**; `rsky-repo` 0.1.4 (Apache-2.0) and `jacquard-repo` 0.12.2 (MPL-2.0) **fail** on `mio`/`tokio` networking features [M] | MST node format and CAR for checkpoints and export |
| **`merkle-search-tree`** | An MST for anti-entropy between replicas (page ranges for diffing) [V `cargo:merkle-search-tree-0.8.0/src/tree.rs`] | Apache-2.0 | 0.8.0 (2024-08-21), commits 2026-08 | **Passes** [M] | Device-to-device anti-entropy, later |
| **Hypercore / Autobase** | Hypercore: "secure, distributed append-only log" with signed Merkle trees, `clear` and `truncate` [V `sv:web/hypercore-README.md:5-17,301-322`]. Autobase: writers append to their own cores, a causal DAG is "linearized into an eventually consistent order", with checkpoints "after which the ordering ... will never change" when a majority of indexers write [V `sv:web/autobase-README.md:3,61-72`] | MIT / Apache-2.0 | hypercore 11.40.4 (2026-11-12); autobase 7.28.2 (2026-09-08) | JS; Rust `hypercore` 0.16.0 | Indexer checkpoints as a model for "this history is final" |
| **iroh-blobs, iroh-docs, Willow** | iroh-blobs: "request-response protocol based on BLAKE3 verified streaming" over ranges [V `sv:web/iroh-blobs-README.md:5-9`]. iroh-docs: replicas of entries keyed by key and author, value = BLAKE3 hash, signed by a namespace key (write capability) and an author key, synced by "range-based set reconciliation" [V `sv:web/iroh-docs-README.md:13-30`]. Willow: a three-dimensional (subspace, path, time) model with prefix pruning, Meadowcap capabilities [R] | MIT OR Apache-2.0 | iroh 1.5.0 (2026-11-19); iroh-blobs 0.105.0 (2026-11-13); iroh-docs 0.101.0 (2026-06-15, no release since); iroh-willow 0.0.1 (2025-02), dormant; willow-rs "Announce move to codeberg" (2025-10-23); `willow-data-model` 0.8.0 and `meadowcap` 0.6.0 (2026-08-10) [V] | Rust; iroh-blobs **passes** without default features [M] | Range-based set reconciliation for federation; prefix pruning as an erasure-friendly model |
| **Irmin** | "A Distributed Database Built on the Same Principles as Git", with "custom merge functions" and a Git-compatible backend [V `sv:web/irmin-README.md:6,33-37,106-108`] | ISC | 3.11.0 (2025-06-19), commits 2026-11-18 | OCaml | The merge-function registry (section 6) |
| **lakeFS** | Git-like branches over object storage for data lakes | **Business Source License 1.1 since v1.87.0**: "Changed lakeFS's license from Apache 2.0 to the Business Source License 1.1"; production use limited to internal use of the unmodified work [V `sv:web/lakefs-CHANGELOG.md:11-16`, `lic-treeverse_lakeFS_master_LICENSE`] | 1.88.0 (2026-10-01) | Go | Excluded (licence) |
| **Xet** (xet-core) | Hugging Face's chunk-deduplicated storage behind the Hub: gear-hash CDC with a 64 KiB target (8 KiB minimum, 128 KiB maximum), chunks packed in "xorbs" of at most 64 MiB or 8,192 chunks, shards for reconstruction metadata [V `cargo:xet-core-structures-1.8.1/src/xorb_object/constants.rs:5-29`] | Apache-2.0 | hf-xet 1.8.0 "Direct-to-S3 xorb uploads (experimental)" (2026-10-30); crates 1.8.1 (2026-11-10) | Rust; the README says the client crates "must compile cleanly for `wasm32-unknown-unknown`" and CI enforces it [V `sv:web/xet-README.md:232`]; `xet-data` and `xet-core-structures` **pass** [M] | Packs of chunks plus per-file reconstruction terms; direct-to-bucket pack upload |
| **Oxen** | "Data version control system for large datasets", Merkle trees with metadata caches [V `sv:web/oxen-README.md:32-52`] | Apache-2.0 | 0.68.2 (2026-11-22) | Rust; heavy dependencies, not tried on wasm | Ideas for very large directories |
| **git-annex** | Git tracks content keys; content in "special remotes" | AGPL-3.0+ [R] | [R] | Haskell | Nothing |
| **Plain Postgres** | Version rows, temporal tables, event sourcing (2.8) | PostgreSQL | 17 to 19 | — | The system of record |

### 2.2 WNFS in detail

- **Public tree.** Directory and file nodes as IPLD blocks; each node links its `previous` versions. Public
  merge is a join-semilattice: if one node is in the other's history, the newer wins; otherwise directories
  merge key-wise and conflicting files tie-break on "the lower CID"; the merge node links back to all merged
  nodes [V `sv:web/wnfsspec-spec_public-wnfs.md:55-77`].
- **Private forest.** All private nodes are ciphertext blocks in one HAMT keyed by 2048-bit RSA name
  accumulators that commit to the node's path i-numbers and a revision secret, so a third party can verify a
  write's path without reading it [V `sv:web/wnfsspec-spec_private-wnfs.md:30-36,329-359,380-391`]. Blocks
  "SHOULD be smaller than 256 kilobytes ... useful for reducing metadata leakage" (line 34).
- **Keys and history.** Every revision of a node has its own skip ratchet. The **temporal key** is "derived
  from the skip ratchet for that node, incremented to the relevant revision number. This limits the reader to
  reading from their earliest ratchet and forward"; the **snapshot key** grants "a single revision snapshot
  ... but no other revisions forward or backward" (lines 272-305). `previous` backlinks are encrypted CID
  lists that "MUST NOT refer to values ... from newer revisions" (lines 199-207). In code,
  `PrivateNodeHistory` walks back only to a `past_ratchet` the caller already holds, with a "discrepancy budget"
  to bound the search [V `sv:web/wnfs-src-wnfs_src_private_previous.rs:39-107`].
- **Merge.** The private forest "forms a join-semilattice"; merging is additive (keep the superset of children,
  union the CID lists in buckets) and "MAY be performed by a third party that doesn't have read access", which
  leaves several "conflicting" writes at one revision for the reader to tie-break, "as simple as choosing the
  smallest CID" [V spec lines 484-507]. `wnfs` exposes `reconcile` and `reconcile_latest` [V
  `sv:web/wnfs-src-wnfs_src_public_directory.rs:868-959`, `..._private_node_node.rs:384-425`].
- **What matters for Kin.** The temporal-key/snapshot-key split is the same primitive Kith's vault already has
  (`TemporalKey::key_at`, `kith.md` 4.6), and the "blind merge" is the right shape for a server that cannot
  read. Two properties work against Kin: the forest is additive, so a merged-in old replica brings back
  deleted entries (erasure needs every replica to drop the blocks), and per-write revisions do not survive
  concurrent writers and a server that seals inbound data (`e2ee.md` D6). The crate cannot be depended on as
  published, and the project is in maintenance; Kith's plan to "integrate with rs-wnfs rather than reimplement
  it" (`kith.md` 4.6) should be revisited.

### 2.3 Chunk stores, content-defined chunking and what was measured

- **FastCDC v2020** is a gear-hash rolling cut with "normalized chunking" (two masks around the average) and
  a scan that rolls two bytes at a time [V `cargo:fastcdc-5.0.0/src/v2020/mod.rs`, CHANGELOG 5.0.0]. `fastcdc`
  5.0.0 (MIT, 2026-08-22) offers `with_level_and_seed` (XORs a 64-bit seed into the gear table) and a public
  `cut_gear(source, min, avg, max, masks…, gear, gear_ls)` that takes **any 256-entry table** [V mod.rs:38-44,
  268, 318-330]. A table derived from a secret by HKDF is what borg does; the 64-bit XOR seed is weaker.
- **Deduplication between versions [M]** (Appendix A.1). New bytes needed for version 2:

| Change | Fixed 1 MiB | Fixed 256 KiB | FastCDC 16/64/256 KiB | **FastCDC 64/256/1024 KiB** | FastCDC 256 KiB/1/4 MiB |
|---|---|---|---|---|---|
| `.docx` text only, 1 paragraph | 100% | 100% | 100% | 100% | 100% |
| `.docx` 16 MB with images, 1 paragraph | 100% | 100% | 2.09% | **5.82%** | 12.30% |
| `.pptx`-like 87 MB, one slide | 100% | 100% | 0.46% | **1.21%** | 2.67% |
| 64 MiB, append 64 KB | 0.10% | 0.10% | 0.10% | **0.10%** | 0.90% |
| 64 MiB, insert 5 KB at 10% | 90.63% | 90.63% | 0.11% | **0.97%** | 1.13% |
| 64 MiB, prepend 1 byte | 100% | 100% | 0.29% | **0.59%** | 1.73% |
| 64 MiB, overwrite 3 × 4 KB | 4.69% | 1.17% | 0.51% | **2.58%** | 4.47% |
| 64 MiB, delete 1 MB at 50% | 52.42% | 51.62% | 0.19% | **0.41%** | 3.29% |
| Markdown 2.2 MB, 1 paragraph | 53.85% | 53.85% | 2.95% | **13.13%** | 38.51% |
| Chunks for 64 MiB | 64 | 256 | 844 | **211** | 54 |

  Office files are ZIP archives whose members are deflated independently, so an edit changes one member's
  bytes and shifts every later offset; fixed blocks then miss everything after the edit, CDC finds the
  untouched members again.
- **Speed [M]** (one thread, data in memory): FastCDC cutting runs at about 3.0 GiB/s whatever the chunk size;
  SHA-256 over a 1 GiB buffer 2.49 GiB/s, BLAKE3 2.20 GiB/s (the M4's SHA-256 instructions make SHA-256 no
  slower than BLAKE3 here); cut plus per-chunk hash about 1.2 to 1.3 GiB/s. Hashing choice does not matter for
  speed, so `conventions.md`'s SHA-256-everywhere rule costs nothing.
- **Other parameters in the wild**: borg 2.0 docs default `fastcdc,19,23,21` (512 KiB / 2 MiB / 8 MiB) [V
  borg-data-structures.rst:367,572-580]; Xet 8 / 64 / 128 KiB [V]; restic's packs default to 16 MiB [R].
- **Pruning** in all of them is two-step: drop the snapshot (cheap), then a separate pass finds unreferenced
  chunks and **repacks** packs that hold dead chunks ("collecting packs for deletion and repacking") [V
  `sv:web/restic-forget.rst:76-145`].

### 2.4 Jujutsu: could `jj-lib` be the engine?

What it offers, read in the code and docs today:

- A **`Backend` trait** with `read_file`/`write_file`, `read_tree`/`write_tree`, `read_commit`/`write_commit`
  (with an optional signing callback), copy records and `gc(heads, keep_newer)`; a `concurrency()` hint that
  "a cloud-backed backend may want to set ... to 100 or so" [V `sv:web/jj-core_src_backend.rs:794-940`].
- **Commits with conflicts inside**: `root_tree: Merge<TreeId>`, an odd-length list read as
  `A + (C − B) + (E − D)`, simplified algebraically so rebasing a conflicted commit does not nest conflicts;
  stable `change_id` across rewrites [V backend.rs:182-213, `sv:web/jj-docs_technical_conflicts.md:1-80`].
- **An operation log**: each operation points to a view (heads, bookmarks, working-copy commits) and parent
  operations; if two processes or machines wrote concurrently, the next load does "a 3-way merge of the view
  objects based on their common ancestor", recording conflicts (a bookmark "moved from A to B or C") instead
  of failing; operations and views are content-addressed, and the head is a set of files named by id, so
  writing needs no lock [V `sv:web/jj-docs_technical_concurrency.md:60-140`].

Why it is not Kin's engine [I]: jj versions **one tree of files**; Kin versions millions of independent objects
with JMAP states, per-object ACLs and server-side retention. A custom `Backend` over sealed blobs would work in
the client (`jj-core` builds for wasm32 [M]), but every merge needs the plaintext trees and files in that
client, the working-copy and index machinery is useless to a mail or calendar app, and the crates are 0.x with
breaking releases about monthly and MSRV 1.97.1. **Take two ideas, not the library**: the lock-free operation
log whose divergent heads are merged at read time (section 6.6, for offline devices), and `Merge<T>` as the
representation of an unresolved conflict (6.4). A "open this folder as a jj repository" power feature could
come later through the git export.

### 2.5 Merkle search trees, prolly trees and AT Protocol repositories

- **AT Protocol repository v3** [V `sv:web/atproto-repository.txt`]: a commit is `{did, version: 3, data (MST
  root), rev (TID, a logical clock), prev (virtually always null), sig}`, signed over the DAG-CBOR bytes of the
  unsigned commit with the account's current key (lines 97-113). The MST hashes each key with SHA-256 and
  counts leading zeros "in 2-bit chunks, giving a fanout of 4"; its shape "is deterministic based on the
  current key/value content" (lines 119-126). "Record deletion is supported without leaving a trace or
  'tombstone'" (line 63); repositories "are intended to store up to single-digit millions records" (line 81);
  export is CAR v1 with the commit as first root (lines 167-183); diffs are "CAR slices" verified by
  "operation inversion" (lines 201-233); implementations "should limit the number of TreeEntries per Node"
  against key mining (line 241); and an "optional in-repo mechanism for storing multiple versions of the same
  record" is left to implementations (line 247). There is **one writer per repository**, the account's PDS.
- **Prolly trees** (Dolt, `prollytree`) cut nodes by a rolling hash over entries instead of by key hash, which
  bounds node sizes and resists key mining [R for the mechanism; V for the crate's claims].
- **Write amplification, measured [M]** (Appendix A.4): an MST built with `atrium-repo` 0.2.0, keys shaped like
  `app.kin.email/<13-char TID>`, 13-byte records, then 1,000 random single-record updates:

| Records | Top layer | Live blocks / bytes | Per update: new blocks | Per update: new bytes |
|---|---|---|---|---|
| 10,000 | 7 | 12,650 / 0.91 MB | 8.66 | 3,299 |
| 100,000 | 7 | 126,648 / 9.2 MB | 8.65 | 5,061 |
| 1,000,000 | 13 | 1,266,712 / 93 MB | 14.65 | 5,918 |

  Every update rewrites one node per layer down to the record. The 1M run happened to contain one key at layer
  13 (checked independently in Python, Appendix A.4), so every path crosses 14 nodes, including empty
  intermediate ones that the spec requires; a typical 1M tree would have about 11 layers. Either way, a flag
  change costs roughly 6 KB of new immutable blocks plus a signed commit, where Postgres updates one row and
  appends one change-log row. Multiply by tens of thousands of flag changes a day on a busy mailbox, and the
  difference decides section 5.

### 2.6 iroh, Willow and range-based set reconciliation

Range-based set reconciliation (iroh-docs, Willow) computes the union of two sets of signed entries in a few
round trips, whatever their history, which is the right primitive for two Kin deployments (or a device and a
relay) to agree on which immutable objects each has [R for the algorithm, V for iroh-docs' use]. Willow's
prefix pruning, where a newer entry at a path removes older entries below it [R], is the most
erasure-friendly design in this list: deletion is part of the data model, not an afterthought. Neither is
needed for v1; both are noted for federation (section 12, phase H6).

### 2.7 Irmin, Xet, Oxen

- **Irmin**: the useful idea is that each stored type carries its own three-way merge function, composed
  structurally (maps of mergeable values merge key-wise) [V README; R for the API detail]. Section 6 adopts it.
- **Xet**: the closest existing system to D3: CDC chunks, packed in large objects, files described by
  reconstruction terms over pack ranges, built to run in a browser [V]. It is tied to Hugging Face's CAS
  service and deduplicates globally (which leaks across tenants); Kin copies the shape, not the code.
- **Oxen**: Merkle trees over dataset directories with "vnode" buckets so a directory of a million files does
  not produce a million-entry node [R]; worth reading if Kin's drive gets folders of that size.

### 2.8 The plain alternatives

| Option | What it is | Fit |
|---|---|---|
| **Version rows** | Keep each superseded generation as a row (or a row pointing to a sealed object) with `created` and `replaced` times | Exactly what Object History -04 needs (`replaced` timestamps, per-object `version`, destroyed objects) [V rfc/draft-ietf-jmap-object-history-04.txt:322-388]. **Adopted** |
| **Temporal tables** | SQL:2011 periods. PostgreSQL 18 added `WITHOUT OVERLAPS` temporal keys [S]; whether 19 ships `UPDATE/DELETE FOR PORTION OF` is contradicted between sources [S] | Not needed: history here is transaction time kept by the application in the same transaction, with no extension (the storage draft allows only `btree_gin`) |
| **Event sourcing** | State is a fold over an append-only event log | Right for settings and policy (Kith's policy DAG already is one) and for the mail operation log; wrong as the only representation of mail (rebuilds, snapshots, GDPR deletes inside immutable events) |

---

## 3. History that a CRDT already has

`collab.md` §3 compares the libraries (versions, licences, size, speed) and chose the Yjs format: `yjs` in the
editor island and `yrs` in the Rust core. This section adds what each library's **history API** actually
does, read in the crate sources in the local cargo cache today, and the product precedents.

### 3.1 The libraries

| | Automerge 0.12.0 | Loro 1.18.0 | yrs 0.28.2 (Yjs 13.6.33) | eg-walker / Diamond Types |
|---|---|---|---|---|
| History model | Every change is hash-linked to its dependencies, with actor, sequence, `timestamp()` and `message()` [V `cargo:automerge-0.12.0/src/change.rs:52-98`]. "Automerge never deletes anything" (Patchwork) [V `sv:web/pw-vc-08.txt`] | An op log of changes (ops sharing id, timestamp and commit message), addressed by version vectors and **frontiers** [V `cargo:loro-1.18.0/src/lib.rs:208-240`] | A state vector plus a delete set; `Snapshot { delete_set, state_map }` describes a past state [V `cargo:yrs-0.28.2/src/state_vector.rs:174-196`] | The event graph of original index-based operations is the history (`collab.md` 3.3) |
| Heads / version | `get_heads()` → `Vec<ChangeHash>` [V automerge.rs:1506] | `oplog_frontiers()`, `state_frontiers()`, `oplog_vv()`, `frontiers_to_vv()` [V lib.rs:1124-1290] | `snapshot()` on a transaction [V transaction.rs:40-50] | — |
| View a past state | `*_at(…, heads)` reads (`text_at`, `get_at`, `keys_at`, `marks_at`, …) and `hydrate(Some(heads))` [V read.rs:55-262, automerge.rs:1633]; `isolate(heads)` pins a view while changes keep arriving [V autocommit.rs:433-439] | `checkout(frontiers)` puts the document in **detached** mode: not editable, imports go to the op log only, until `checkout_to_latest`/`attach` [V lib.rs:407-500] | `encode_state_from_snapshot(snapshot)` returns `Error::Gc` **unless the document was created with `skip_gc: true`**; the default is GC on [V store.rs:152-160, doc.rs:501-504] | — |
| Fork | `fork()`, `fork_at(heads)` [V autocommit.rs:356-369] | `fork()`, `fork_at(frontiers)`: "will only contain the history before the specified frontiers" [V lib.rs:172-184] | Copy the encoded state (no history) | — |
| Diff | `diff(before_heads, after_heads) -> Vec<Patch>` [V automerge.rs:1420] | `diff(a, b) -> DiffBatch`, `apply_diff`, `revert_to(version)` (which fails if the target is before a shallow start) [V lib.rs:1925-1980] | Compare two decoded states in the application | — |
| Trim history | None: "No history trimming at all" (`collab.md` 3.4) | `ExportMode::ShallowSnapshot(frontiers)` ("only contains the history since the target frontiers"), `StateOnly`, `SnapshotAt`, `Updates`, `UpdatesInRange` [V `cargo:loro-internal-1.18.0/src/encoding.rs:58-76`]; peers can then only sync from after the cut (`collab.md` 3.4) | GC is the default: deleted content becomes `ItemDeleted`, deleted types become `GC` structs that "only denote the existence of a struct" [V `sv:web/yjs-README.md:1405-1430`]; `gc(delete_set)` forces it [V transaction.rs:1361-1368] | — |
| Messages, time, author | Per change, persisted | `set_next_commit_message`, `set_next_commit_timestamp`; `set_record_timestamp(true)` is "a runtime configuration ... not serialized into updates or snapshots"; `set_change_merge_interval` coalesces [V lib.rs:255-350, 822-850] | None in the CRDT; the relay envelope carries sender and time (`collab.md` 4.3.2) | — |
| Undo | Not in the public API (`collab.md`) | `UndoManager` [V lib.rs:4464] | `UndoManager`, groups changes within `capture_timeout_millis` (500 ms default) by tracked origin [V undo.rs:780-809] | — |

Yjs 14 replaces this snapshot API: commit "snapshots: replace the v13 snapshot API with ContentIds and
past-state…" in v14.0.0-rc.30 (2026-11-14) [V `sv:gh/yjs__yjs.commits.atom`]. Version snapshots that Kin
stores must therefore be **encoded states**, not Yjs `Snapshot` objects, so the format survives the move to 14.

**What this means for Kin.** With GC on (the default, and what `collab.md` relies on for compaction), a Yjs
document carries no history at all; past states exist only as the sealed snapshot blobs the relay keeps. That
is the right trade: the fine-grained tail of updates covers the last 30 days (playback, per-edit undo across
sessions), snapshots cover the long term, and nothing has to keep every keystroke for years.
`collab.md` D16 already took this road; this report supplies the version records, retention and API.

### 3.2 Ink & Switch on version control for documents

Patchwork is active (`@inkandswitch/patchwork@0.11.0`, 2026-11-22) [V `sv:gh/inkandswitch__patchwork.releases.atom`].
Its lab notebook (11 entries, February to July 2024, saved today in `sv:web/pw-vc-*.txt`) [V]:

- **Dynamic history** (entry 03): "Auto-save every character", "Offer flexible views of the history", "Allow
  users to mark important milestones"; most needs are met by grouping "by author and edit time".
- **Edit groups and diffs** (04, 05): reviewers want changes explained and grouped, shown in place.
- **Simple branching** (06): branches only from main and back to main; unnamed by default; "When you merge the
  branch, it's deleted"; branches can be created retroactively from the current edit session.
- **AI bots** (07): a bot's edits go on a branch for review.
- **History and diffs with Automerge** (08): full history gives exact diffs, and branch/merge is "cloning
  documents and then merging them back together"; they worked with the Automerge team on attribution.
- **Upwelling** (cited in 02): "drafts" as lightweight private branches on multi-author documents.

Kin takes the product shape (milestones, author and time grouping, main-only branches, bot edits on branches)
and implements it on the snapshot DAG: a **branch is a forked relay stream** that starts from a snapshot of
main; merging applies the branch's Yjs update diff (`encodeStateAsUpdate(branch, stateVector(main))`) to main,
which a CRDT accepts without conflicts [I, from the Yjs update model in `collab.md` 3.4].

### 3.3 Product precedents

| Product | What a version is | Retention and limits | Restore and branches | Source |
|---|---|---|---|---|
| **Google Docs, Sheets, Slides** | Automatic versions, sometimes grouped or merged; **named versions** are not merged | 40 named versions per document, 15 per spreadsheet; personal-account owners can delete unnamed history; named versions kept | "Restore this version"; "Make a copy" of a version; history visible only with **edit** permission | [V support.google.com/docs/answer/190843] |
| **Google Drive, other files** | Each upload | "A version might be permanently deleted after 30 days or if there are 100 newer versions", unless **Keep forever** | Manage versions; delete a version | [V support.google.com/drive/answer/2409045] |
| **Word** | Track Changes records insertions, deletions and formatting as revisions with author and time; Compare makes a redline from two files | — | Accept or reject per change | [R] |
| **Notion** | A version every 10 minutes while editing, plus one 2 minutes after the last edit | Free 7 days, Plus 30, Business 90, Enterprise any number | Restore makes it current, and is itself reversible; restoring a database brings back pages and properties but not page text | [V notion.com/help/duplicate-delete-and-restore-content] |
| **Figma** | Checkpoints, including "Branch created", "Updated from main", "Branch merged" | — | **Branches** on Education (K-12), Organization, Government and Enterprise plans: a copy of main, updates from main, review, merge with conflict resolution, archived branches | [V help.figma.com, Guide to branching] |
| **Dropbox** | File versions | 30 days (Basic, Plus, Family), 180 (Professional, Essentials, Business, Standard), 365 (Business Plus, Advanced, Enterprise); add-ons extend, not retroactively | **Rewind** a folder or the whole account to a moment inside version history; "the rewind will just be added to your history"; can itself be undone; does not bring back permanently deleted files | [V help.dropbox.com version-history-overview, delete-restore/rewind] |
| **Nextcloud** | A version on every change, thinned: 1 per 2 s in the first 10 s, per 10 s in the first minute, per minute in the first hour, per hour in the first day, per day for 30 days, per week after | At most 50% of free space; the two newest always kept; **named** versions never deleted; expiry job every 30 minutes; trash 30 days | Restore; no branches, no diff | [V `inspiration.md` 4.2.6, from the Nextcloud admin manual] |
| **Proton Drive** (end-to-end encrypted) | File versions | Free: up to 10 versions for up to 7 days, fixed; paid: up to **200 versions for up to 10 years**, adjustable (7, 30, 180, 356 days, 10 years); Proton Docs and Sheets keep their own history in the editor | Restore | [V proton.me/support/version-history] |
| **Google Wave** | Every delta, hash-chained | — | **Playback**: step through the wave's history | `collab.md` §2 |
| **CryptPad** | Patches with checkpoints every 50; snapshots are named pointers to a message hash | Trimming history destroys snapshots; history counts against quota | Playback by replaying patches | `cryptpad.md` 2.4, 2.5 |

What the precedents agree on, and Kin copies:

1. **Automatic versions are coarse and thinned; named versions are exempt.** Every product with history does
   this. No mainstream product shows keystroke-level history beyond a short window.
2. **Restore never rewrites history**: it creates a new version (Dropbox: "added to your history"; Notion:
   reversible). Kin's restore and rewind are forward edits (D6, D7).
3. **History is an editor's view** (Google: edit permission needed), and an encrypted product can still offer
   200 versions for 10 years (Proton) with the server holding only ciphertext.
4. **Retention is a plan lever** (Dropbox 30/180/365 days, Notion 7/30/90, Proton 7 days to 10 years). Kin
   makes it a tenant setting with deployment caps.
5. **Branching is rare and premium** (Figma's organisation plans, Patchwork's research). Kin offers it for
   documents only, later (phase H6 in section 12).

---

## 4. What version history means for each kind of data

### 4.1 Summary

| Data | A "version" is | Made when | Mechanism | Default retention (section 9) | Restore | Concurrent or offline edits |
|---|---|---|---|---|---|---|
| **Binary files** (PDF, images, office files, anything uploaded) | A sealed, signed **manifest** listing content-defined chunks | Each upload or save of a node by a client | `node_version` rows; chunks in packs (4.2, 8.2) | Thinning ladder to 365 days, at most 200 versions, named versions kept | `FileNode/set` with the old version's `blobId`: a new version with `origin = restore` | A save based on an old head is refused (`If-Match` / `ifInState`); the client keeps both as a **conflicted copy** with both parents recorded |
| **Folders** | The set of node states (parent, sealed name, current version, trashed) valid at an instant | Implied by every node change | `file_node_history` rows with `created` / `replaced`; daily signed checkpoint (4.3, 8.4) | As files; trash 30 days | `FileNode/rewind` of a subtree to a time, as forward changes; undelete through Object History restore | Per-node three-way merge of (parent, name); cycles and name clashes resolved by rule (6.3) |
| **Collaborative documents and notes** | A **save point**: the rendition as the FileNode's blob (a file version) plus a signed `0x10` reference to a sealed `yrs` snapshot with its parents | When a version is named, when the last editor leaves, at most every 10 minutes, before a restore or import (`collab.md` 8.1, 8.4) | `node_version` rows for the rendition, relay `doc_snapshot` rows for the snapshot (4.4, 8.5) | Fine-grained tail 30 days; save points on the ladder; named kept | A client loads the old snapshot and writes the difference as a normal edit | CRDT merge; never a content conflict |
| **Contacts, events, tasks** | A sealed **generation** of the record (JSContact, JSCalendar) | Each successful `/set` | `object_version` rows (4.5, 8.6) | 30 days | `/set` with the old values; `restore` for destroyed records (Object History -04 §5) | Client three-way merge per property against the base it kept (6.3) |
| **Mail** | Messages are immutable; versions exist for **drafts**, and every metadata change is an **operation** | Draft save; every move, flag, keyword, delete | `Email` rows; operation log with before/after (4.6, 8.7) | Destroyed messages 30 days, drafts 7 days, operations 30 days | Object History restore; undo = apply the inverse operation | Per-property last writer wins; keyword and mailbox sets merge element-wise |
| **Sharing, policy, settings** | An **entry** in a signed hash chain | Every grant, revocation, ring epoch, policy or settings change, admin action | Audit chain (4.7, 8.8) plus ring epoch records (`e2ee.md` 5.7) and Kith policy roots | Org policy; default 90 days (`e2ee.md` 8.8), WORM where the bucket supports it | Apply the old setting again as a new entry | Serialised by the server |

### 4.2 Binary files

**Write path (client, sealed by default)** [I]:

1. Cut the plaintext with FastCDC v2020, profile 1 = 64 / 256 / 1,024 KiB, using a 256-entry gear table derived
   from the ring's dedup secret `D_l` (8.2), so cut points are unpredictable to anyone without the ring key,
   as borg does [V 2.1]. Files under 64 KiB are one chunk.
2. For each chunk compute `chunk_id = HMAC-SHA-256(k_id, plaintext)`, `k_id` derived from `D_l` (a keyed id, borg's `id_hash`); ask the
   server which ids it lacks (`missing_chunks`); seal only those, each as one AEAD unit with a
   keyed-deterministic key and salt (8.2), Padmé-padded.
3. Pack new sealed chunks into pack objects of about 16 MiB (at most 64 MiB, the storage draft's object cap)
   and upload them to object ids the server reserved first (`storage.md` rule 1, "intent before bytes"); in
   serverless mode the upload goes straight to the bucket with a presigned PUT (R20).
4. Build the manifest: chunk list with lengths and per-chunk keys, plaintext size, media type, the
   `dm-unixfs-1` CID and whole-file SHA-256 computed in the same pass (`conventions.md` §4.2), parents (the
   version this edit started from), client time. Sign it with the device key, seal it as a small object under
   a fresh CEK wrapped to the ring's current epoch.
5. `commit_version`: one Postgres transaction that inserts the `node_version` row, increments chunk reference
   counts, records pack locators, and moves the node's head, **conditional on the head still being the
   parent** (FileNode's `If-Match` on `blobId`, already required by the draft, `collab.md` 4.3.5).

**Why these numbers.** Profile 1 stores 1.2% of an edited 87 MB presentation and 5.8% of an edited 16 MB
document, against 0.5% and 2.1% for a 64 KiB average, with a quarter of the chunks (211 instead of 844 per
64 MiB) [M 2.3]. At 256 KiB a terabyte is about 4 million chunk rows instead of 16 million, and each chunk's
104-byte header plus 16-byte tag is 0.05% overhead. The trade can be revisited per media type later (profile ids are in the
manifest).

**What fixed blocks cost.** The designs in `e2ee.md` (D16: 1 MiB STREAM chunks, dedup of identical whole files
only) and `storage.md` (64 MiB composites) store every version of a large file at full size; `e2ee.md` says
so itself and names keyed-deterministic chunk keys as the later fix ("Every version of a large file costs its
full size until chunk deduplication exists", `e2ee.md` §13, R17 row). With fixed 1 MiB blocks, an
edit to the 16 MB `.docx` stores the whole 16 MB again [M]. A user who saves that 16 MB document 50 times keeps
about 800 MB of history at fixed blocks and about 60 MB at profile 1 [E from the measured 5.8% per save].

**Staging.** If the crypto review of chunk-equality leakage (4.8) is not done by the first drive release,
ship **profile 0**: one chunk per file (identical to `e2ee.md`'s per-version stream object, no dedup) with
the same manifest, rows and API. Switching to profile 1 later is a new profile id in new manifests, not a
migration.

**Range reads.** A plaintext range maps to chunk indices through the manifest's offsets; each chunk is at most
1 MiB and is fetched with one HTTP `Range` on its pack, so random access is as fine-grained as `e2ee.md`'s
1 MiB STREAM chunks.

**Thumbnails and renditions** are parts of a version (`e2ee.md` 9.1: made by the uploading client); a version's
thumbnail lives and dies with it.

### 4.3 Folders: point-in-time restore, undelete, ransomware rewind

- **State, not trees.** Every change to a node's position, sealed name, current version or trash flag copies
  the node's current state into `file_node_history` (`replaced = now`) and starts a new state in the same
  transaction. The folder as it was at time T is the set of states with `created <= T < replaced` under its
  subtree as of T (8.3). No Merkle tree is rewritten per change.
- **Undelete** of a node is Object History's `restore` (`FileNode/set {restore: {id: null}}`), which brings
  the node back with its id and versions (Object History -04 §5.1).
- **Rewind** (`FileNode/rewind`, 10.3) computes, for every node in the subtree, the difference between its
  state at T and now, and applies the reverse as ordinary changes: moves back, renames back, untrash, and for
  each file a new version that points at the manifest that was current at T (`origin = rewind`, the chunks are
  already stored, so a rewind of a whole drive moves no content). Nodes created after T go to the trash, not
  away. Like Dropbox's Rewind, the rewind is "added to your history" and can itself be rewound [V 3.3].
  A dry run returns the plan first.
- **Ransomware.** Under sealed storage the server cannot look at content, but it sees the symptom: many
  versions written by one device in a short time, often with renames [I]. Alert the owner and offer a rewind
  to just before the burst. Revoking the device (Kith KEL) stops further damage; the versions it wrote are
  attributable by signature (D11).
- **Integrity of the tree.** A daily **checkpoint** per ring (a shared folder or a personal drive) is a
  Merkle search tree over `node id → (current version id, parent id, sealed-name hash, state modseq)`, signed
  by the deployment and optionally countersigned by an owner device (8.4). Clients that remember the last
  checkpoint detect rollback or omission, and export ships the checkpoint as the CAR root (D16).

### 4.4 Collaborative documents and notes

`collab.md` owns the relay, the record format, when a document makes a version and what restore does (its
§8.4 splits the work with this report); this section fixes how those versions are stored, listed and kept.

- **A version is a save point** (`collab.md` D16, D20, 8.4): the open-format **rendition** (Markdown, text, or
  self-contained HTML) written as the FileNode's blob, plus a signed `0x10` snapshot-reference record naming
  the sealed `yrs` snapshot, its parent snapshots and the chain hash it covers. Save points happen when a
  version is named, when the last editor leaves (30 seconds idle), at most every ten minutes in a long session,
  before a restore and before an external import (`collab.md` 8.1, 8.4).
- **So every save point is an ordinary FileNode version** (4.2): the rendition goes through the same manifest,
  chunk and retention machinery as any file, and Object History -04 lists document versions with no
  Kin-specific code, as `collab.md` 8.4 hoped. The `node_version` row of a save point also names its snapshot
  (`doc_snapshot`, 8.5), which a Kin client uses to restore from CRDT state instead of from the rendition.
- **Named versions** are `0x11` records that name or pin an existing snapshot, the label sealed (`collab.md`
  4.3.2); the matching FileNode version is pinned too, so retention keeps both, and the relay keeps the tail a
  pinned version needs (`collab.md` 4.3.5).
- **Restore** is a forward edit by a client, computed with `kin-doc-pm` (`collab.md` 8.4, D19); **diff** is
  computed in the client from two decoded versions (a document diff, or `similar` / `imara-diff` over the
  renditions). Per-author attribution comes from record signatures, per-character attribution only with
  Yjs 14 (`collab.md` 8.4).
- **Playback**: the fine-grained tail of 30 days (`collab.md` 4.3.5) serves stepping by edit and by author.
- **Branches** (later, phase H6): a draft is a separate FileNode whose relay stream starts from a snapshot of
  main at the fork point, recorded as `kinDoc.branchOf = (doc id, snapshot CID)`. Merge = apply the branch's
  `yrs` update diff to main; discard = trash the draft. Main-only branches, unnamed by default, as Patchwork
  found sufficient [V 3.2]; agents and bots write on branches by default (Patchwork entry 07).
- **Suggestions (track changes)** wait for Yjs 14 attributions in `yrs` (`collab.md` 4.3.8).
- **Notes** are Markdown documents (`collab.md` 8.6, D20), so a note's history is its file history, and
  until the relay ships, `client.md`'s first-release rule (last writer wins plus a conflicted copy) produces
  ordinary file versions too.

### 4.5 Contacts, events, tasks

- A version is a **generation** of the sealed record. `e2ee.md` already gives each object generation its own
  CEK (4.3, level 5), so keeping history is mostly not deleting the old generation yet: the `object_version`
  row keeps its object id, `created`, `replaced`, and the server deletes it when it expires (8.6).
- Every sealed generation carries `base`, the hash of the generation it was edited from. That is the merge base
  for offline edits (6.2) and an audit trail of who changed what.
- **Undo** inside a session is the client's (`client.md` 3.6: each pending operation stores its inverse patch);
  after the session, the user picks a generation from history and saves it again.
- **Calendar specifics**: a recurring event's overrides (`recurrenceOverrides`) are one object; its history is
  the object's history. Scheduling messages (iTIP) that went out are mail and are not undone by restoring an
  old generation; the client must warn when a restore changes attendees or times [I].

### 4.6 Mail

- **Messages are immutable.** The raw RFC 5322 bytes are the archival form (`storage.md` draft D2) and never
  change; what changes is metadata: `mailboxIds`, `keywords`, and destroy.
- **The operation log is the history.** The storage draft already keeps an append-only `change_log` per
  account for JMAP `/changes` (D12). Kin adds, per entry, the actor (device or server component), the
  **before and after values of the metadata touched**, and an undo group (8.7). Under sealing those values
  are readable metadata anyway (`e2ee.md` D4: `mailboxIds` and `keywords` are in the readable set), so this
  leaks nothing new.
- **Universal undo**: "undo the last N actions" or "undo everything this filter did" is the inverse of logged
  operations, applied as new operations with `inverse_of` set. The client's toast-undo (`client.md` 3.6)
  covers seconds; the log covers 30 days, including actions from other devices and server-side rules.
- **Recently deleted**: Object History -04's `Email/query {onlyDestroyed: true, destroyedAfter: …}` followed by
  `Email/get {includeDestroyed: true}` and `Email/set {restore: …}`; a restored Email keeps its `blobId`,
  `threadId` and id [V rfc/draft-ietf-jmap-object-history-04.txt:660-776, 957-1025].
- **Drafts**: each save creates a new Email (JMAP has no in-place body edit); keep superseded drafts as
  destroyed versions for 7 days so "restore an earlier draft" works [I].
- **Harmful content**: the server may refuse to keep history for a removed phishing message and refuse its
  restore with `forbidden` (Object History -04 §8.5) [V lines 1322-1328].
- **Legal hold** (`e2ee.md` 8.7, `product.md` eDiscovery scope) suspends deletion and shredding for the held
  scope; the log records the hold.

### 4.7 Sharing, policy and settings: a signed chain

- **What goes in**: share grants and revocations, ring epoch and lineage changes (by reference to the signed
  epoch record, `e2ee.md` 5.7), org hooks turned on or off (`e2ee.md` 8.5), admin actions, legal holds,
  erasure requests and their completion, retention-policy changes, settings changes.
- **Format**: `pvlt`'s signed log, which `conventions.md` §3.1 recommends for "anything signed that people
  read": RFC 8785 canonical JSON, `entry_hash = SHA-256(PREFIX ‖ "log-entry" ‖ 0x00 ‖ JCS(entry))`, each entry
  carrying the previous hash, segments signed with Ed25519 (8.8). Reason codes from a fixed list, never free
  text ("free text is where PII leaks", `conventions.md` 3.1).
- **Who signs**: the deployment key signs segments; client-asserted events (a share) carry the device-signed
  grant by hash, so an auditor can check both that the server logged it and that a device authorised it.
- **Settings history** is this chain: "what was the retention policy on 1 March" is a query over it.
- **Storage**: recent months in Postgres, older segments in a bucket with Object Lock where the store supports
  it (`storage.md` draft 3.2 puts the audit log there; its compatibility table in 3.5 finds Object Lock in
  SeaweedFS and RustFS, not in R2 or Garage), so WORM is an option, not a requirement.

### 4.8 Encryption and history

The ring model is `e2ee.md`'s (section 4 there): a ring has lineages (new on every removal) and epochs
(advanced when a reader is added "from now on", and on a schedule); `K(l, e)` is the ring key at lineage `l`,
epoch `e`; a reader given the ratchet at epoch `e` can derive every later epoch and no earlier one
(`kith.md` 4.6, `vault.rs:215-220`). Versions plug into it as follows [I unless marked].

**Can a newly added collaborator read old versions?**

| Grant | Keys given | Old versions | Server-side rule |
|---|---|---|---|
| **From now on** (default, `e2ee.md` 8.1 rule 3) | The ratchet at a new epoch `e+1` | Unreadable: manifests and snapshots before `e+1` are wrapped under epochs the reader cannot derive | The server also hides them: Object History -04 §8.2 says the server "MUST NOT return a historical version to a user who could not have read that version at the time it was current" [V lines 1260-1279]; store `history_from` per grant |
| **With history** (owner's choice per share, `e2ee.md` 8.8) | The lineage's first temporal key and the history links to earlier lineages (`e2ee.md` 4.6) | Readable back to what the granter could read | `history_from = -∞` for that grant. This is a deliberate retroactive disclosure, which the -04 text does not contemplate; another reason to ship it under a vendor URL until the draft settles (10.1) |
| **Viewer of the current version only** | A per-version key: the manifest CEK of the current version, sealed to the viewer, re-sealed on each new version | None | Like Google Docs, where history needs edit permission [V 3.3] |

**Can a removed collaborator read new versions?** No. Removal starts a new lineage; new manifests are wrapped
under it and new chunks are keyed by the new lineage's dedup secret, so neither the manifest nor the chunks of
a new version open with old keys. Old versions they already had, they keep; the server stops serving them at
once (Kith policy), and "deep re-encrypt" of retained versions is an explicit per-folder job (`e2ee.md` 4.5).
Chunks that a new version shares with old ones are stored again under the new lineage on first write after the
removal (dedup restarts per lineage), so no new content is readable with old keys. A **restore** of an old
version re-points the node at content the removed member could already read, so it discloses nothing new; the
restoring client re-wraps that manifest's CEK to the current epoch so that readers added since can open it
(`e2ee.md` 9.1: "Restore points the node at an old blob").

**How keys rotate per version.** Versions do not advance the ratchet: two offline devices would both claim the
next revision, and the ingest server holds no ratchet (`e2ee.md` D6, 4.4). Each version records `(ring,
lineage, epoch)` in clear, is sealed under a fresh CEK wrapped to `K(l, e)`, and the server refuses a commit
under an epoch older than the ring's newest (`e2ee.md` 5.7 rule 3); an offline client re-wraps its CEK, 107
bytes, and retries (`e2ee.md` §13, R16 row).

**What the skip ratchet gives.** Forward-only access in time: "from 1 December onward" is a cryptographic
statement (`e2ee.md` 4.4), the same object WNFS uses per revision [V 2.2]. Kin uses it per epoch, not per
version, so its O(log n) skipping is not needed; a hash chain would do (`e2ee.md` 4.4).

**Chunk deduplication under sealing** (D4). The dedup secret is per ring **and lineage**,
`D_l = HKDF(K(l, 0), "chunk-dedup" ‖ ring ‖ lineage)` (8.2), so it survives "from now on" epochs (turning on an org's compliance reader
advances the epoch of every ring in scope, and a per-epoch secret would make every file's next version a full
copy). Chunk keys are listed inside the manifest, which is wrapped to the epoch, so a from-now-on reader reads
exactly the versions written after its epoch, including chunks shared with older versions. A writer that
cannot derive `D_l` (a from-now-on reader writing) seals its chunks with random keys and ids: no dedup, no
leak. **What the server learns** beyond `e2ee.md`'s readable set: which versions share which chunks inside one
ring and lineage, chunk counts and padded chunk sizes. It learns no chunk content, cannot test a guessed file
without `D_l` (ids are keyed), and cannot predict cut points (keyed gear table). Content-defined chunking
under encryption has a published attack literature on chunk-size fingerprinting [R: Truong, Merz, Scarlata,
Günther and Paterson, 2025, on Borg, Restic, Tarsnap and others], which is why borg grew `rabin-aes`
chunkers [V 2.1]; profile 1 must pass the same crypto review `e2ee.md` D20 requires before 1.0, and profile 0
is the fallback (4.2).

### 4.9 Deletion against immutable history

How the others reconcile history with erasure:

| System | How old content goes away | Limits |
|---|---|---|
| **git** | Rewrite history (`filter-repo`) so nothing references the content, expire reflogs, `gc --prune` [R] | Every descendant commit id changes, signatures break, every clone must cooperate |
| **WNFS** | Stop storing the blocks; the private forest merge is additive (keep the superset), so any replica that still has a block brings it back [V spec 4.5] | No deletion in the data model |
| **AT Protocol** | Delete the record: it leaves the MST "without leaving a trace or 'tombstone'"; old blocks are garbage-collected [V line 63] | Copies already sent over the firehose are out of reach |
| **restic, borg** | `forget` removes snapshots, `prune` repacks to drop unreferenced chunks [V] | Until prune, the data is there |
| **CryptPad** | `TRIM_HISTORY` by an owner; the server archives the rest, "Trimming history destroys snapshots" (`cryptpad.md` 2.4) | Owners only |
| **Yjs** | GC drops deleted content at once (3.1) | Then no history at all |
| **Willow** | Prefix pruning: a newer entry deletes older entries below its path [R] | Designed in, the only one here |
| **Hypercore** | `clear` drops stored blocks locally; `truncate` shortens the log [V] | The signed tree still commits to the cleared data |

**Kin's rules** [I]:

1. **Content-addressed, not content-required.** Every history link is a hash; any version's bytes may be
   absent, and readers say "pruned" (Object History -04 already tells clients that history "MUST NOT" be
   assumed "complete or contiguous" [V lines 405-414]). Signatures cover hashes, so pruning content never
   invalidates a later signature, and a pruned hash reveals nothing about sealed content.
2. **Delete is immediate for users, eventual for bytes.** Deleting a version, an object or an account removes
   rows and references in one transaction; bytes go after the GC grace period (at least the
   point-in-time-recovery window, `storage.md` rule 3); packs with dead space are compacted; the server can do
   all of this without keys because it only moves ciphertext.
3. **Backups**: database and bucket backups are encrypted with a backup key that rotates monthly; destroying
   the key of the oldest generation at its expiry bounds how long erased data survives in backups. Publish the
   bound (default 35 days) [I].
4. **Crypto-shredding** where keys are server-held: zero the wrapped CEK (`e2ee.md` 5.5: "a zeroed wrap is
   reported as `shredded`"). For sealed data whose keys live on member devices, deletion of the ciphertext is
   the effective erasure; what a member already downloaded cannot be recalled, and the UI says so
   (`e2ee.md` 4.5).
5. **Redaction in signed logs**: audit and operation entries hold opaque ids, never content, names or hashes
   of small values that could be guessed. An actor is an account surrogate id; the id-to-identity mapping is a
   deletable row, so erasing a person leaves a verifiable chain of anonymous entries.
6. **Retention limits** (an org that must delete after N years) run through the same pruning job (section 9);
   **legal hold** overrides both retention and erasure for the held scope, and is itself an audit entry.
7. **Harmful content** may skip history entirely (Object History -04 §8.5).

---

## 5. One repository for everything? The unification question

### 5.1 The options

- **Option A, a repository per account.** Every record (email metadata, contact, event, file node, document
  head) is a DAG-CBOR block in a Merkle search tree or prolly tree; commits are signed by Kith device keys;
  Postgres is a derived index; devices sync by tree diff; export is a CAR file. This is AT Protocol's design
  (2.5) with multiple writers added.
- **Option B, Postgres as the source of truth.** Version tables and content-addressed blobs, with git-like
  structures only under the file tree and documents.
- **Option C, in between** (recommended). B's system of record, plus three Merkle structures where they buy
  something no row can: the per-document snapshot DAG (`collab.md`), signed per-ring **checkpoints** that make
  a ring's state verifiable, exportable and diffable (8.4), and the signed audit chain (4.7). Individual
  versions are immutable sealed objects addressed by hash in all three cases.

### 5.2 Evaluation

| Criterion | A: repository per account | B: Postgres only | C: Postgres plus checkpoints |
|---|---|---|---|
| **Mailbox with 10^6 messages, many small writes** | Each flag change rewrites about one MST node per layer: 14.65 blocks and 5,918 bytes per change at 10^6 records [M 2.5], plus a signed commit, plus garbage to collect | One row update plus one change-log row; the storage draft's design keeps flag changes HOT-friendly by not indexing modseq on every row (`storage.md` draft D12) | As B; checkpoints are computed in a batch at most daily, so 10,000 flag changes cost one batch rewrite of the affected paths, not 10,000 |
| **Size limit** | AT Protocol targets "single-digit millions" of records per repository [V] | None in practice | None |
| **Several devices committing while offline** | AT Protocol has one writer per repository. Kin would need branches per device, merges of MSTs (key-wise, easy) and of same-key edits (per type, hard), signed merge commits, and the server's own writes (inbound mail) as yet another writer | JMAP's model: the server serialises, clients send conditional writes and merge on conflict | As B. Checkpoints are written by the server, never merged |
| **End-to-end encryption: what the structure leaks** | Keys must be opaque ids; values are hashes of sealed blocks. The tree reveals record count and per-key churn, the same as rows | Rows reveal the same | Same as B. Checkpoints add nothing the rows do not show |
| **Integrity against a malicious server** | Strong: the account's signed root commits to everything | Weak: the server can omit or roll back rows | Medium-strong: per-version device signatures (D11) plus signed checkpoints that clients compare with what they remember; a fork shows up the first time two devices compare notes, as in `collab.md` 4.3.4 |
| **The server answering JMAP queries** | Needs the full Postgres index anyway (mailbox membership, sort by date, threads, quotas); A = B plus a tree to keep consistent | Native | Native |
| **Complexity and risk** | Novel for mail; no JMAP server works this way; MST GC; CAR import contamination warnings in the AT Protocol spec (line 243) | The Cyrus, Fastmail and Stalwart lineage | B plus a derived, rebuildable structure |
| **Incremental path** | All or nothing | Yes | Yes: start as B, add checkpoints, promote them to a per-account signed repository later if federation needs it |

### 5.3 How each option meets the rest of the system

| Concern | A | B | C |
|---|---|---|---|
| **JMAP state string** | A commit id. Must map to a modseq anyway to answer `/changes` cheaply | Opaque (account epoch, modseq) per type (`jmap.md` D11) | As B |
| **`/changes`** | Diff of the MST at `sinceState` against head: possible, but only while old tree nodes are retained (≥ 30 days of garbage) | Read the change log from the modseq (`jmap.md` D11, `storage.md` D12) | As B |
| **Offline sync** | Fetch blocks and merge trees | `/changes`, then conditional writes with client-side three-way merge (`collab.md` D15, `client.md` 3.6) | As B; checkpoints let a returning device verify it saw a consistent history |
| **Version history** | Walk commits back, if history is kept (AT Protocol keeps none: `prev` is "virtually always null") | Version rows | Version rows; snapshot DAG for documents |
| **Audit** | The commit chain itself | Separate log | Signed chain (4.7) |
| **Backup and export** | CAR of the repository | Dump and tarball | CAR rooted at a signed checkpoint, incremental by checkpoint diff (D16) |
| **Federation between deployments** | Repository sync, AT Protocol style | Bespoke | CAR slices between checkpoints, or range-based set reconciliation over immutable objects (2.6), later |

### 5.4 Recommendation

**Option C.** A buys whole-account integrity and easy export at the price of mail-scale write amplification, a
multi-writer protocol nobody has built, and a second copy of every index; C gets most of the integrity from
per-version signatures and signed checkpoints, and the export from CAR files over the same sealed objects.

What would make A worth revisiting: Kin federating accounts between deployments as AT Protocol does, or a
product promise that the user, not the operator, holds the signed root of their account. Both can be added on
top of C by having a device countersign each checkpoint (8.4), which is the first step of A, without changing
any stored object.

**Incremental path**: phase H1 version rows, the operation log and the audit chain; H3 file manifests and
packs; H5 checkpoints, CAR export and git export; H6 countersigned checkpoints and federation (section 12).

---

## 6. The three-way merge machinery shared with offline sync

`offline.md` (in progress) owns the sync loop; `client.md` 3.6 owns the client's pending-operation queue. This
section defines the part that history and offline sync share: bases, merge functions, conflict shapes.
All of it runs **in the client**: with sealed data the server cannot merge (`e2ee.md` §13, R16 row) [I throughout].

### 6.1 Where merges happen

| Situation | Base | Ours | Theirs | Who merges |
|---|---|---|---|---|
| A record edited offline, then a conditional write fails (`stateMismatch`, or the conditional draft's per-object precondition) | The generation the edit started from, stored with the pending operation | The pending patch applied to the base | The server's current generation | The client, then a new conditional write |
| A file saved on two devices | The parent version named in both manifests | Local version | Server head | Nobody: conflicted copy (binary) |
| A folder reorganised on two devices | Each node's state when the device last synced | Local node states | Server node states | The client, node by node, then conditional writes |
| A collaborative document | Not needed | — | — | The CRDT, always clean |
| A document branch merged into main | The fork snapshot | Branch | Main | The CRDT, always clean |
| A version restored on top of later changes | The version being restored replaces content | — | — | No merge: restore is a forward edit |

### 6.2 Finding the merge base

- **Stored base (the normal case).** The client keeps the base generation (or its hash) with each pending
  operation, as `client.md` 3.6's two-layer design already keeps "server truth" apart from pending changes.
  No graph search is needed.
- **Walking parents (when the base is gone).** Every sealed generation carries `base` (4.5) and every file
  manifest carries `parents` (8.2). The lowest common ancestor is found by walking back from both sides in
  order of version number (version numbers are account modseqs, so they are monotonic and work as
  generation numbers); Object History -04 `/get` with `includeReplaced` fetches older generations while
  they are retained. If the base was pruned, the merge degrades to a two-way merge, which marks every
  differing property as a conflict.
- **Documents** need none: a Yjs update merges with any replica (`collab.md` 3.4).

### 6.3 Merge functions per type, in the Irmin style

One registry maps each data type and property to a strategy; composite values merge structurally.

| Strategy | Rule (`b` base, `o` ours, `t` theirs) | Used for |
|---|---|---|
| `scalar` | `o == b → t`; `t == b → o`; `o == t → o`; else **conflict** | Event start, end, title, status; contact names; task due date |
| `lww` | As `scalar`, but a real conflict resolves to the later write by hybrid logical clock, without asking | Colours, sort order, `isSubscribed`, read state |
| `set-add-wins` / `set-remove-wins` | Element-wise three-way on the set; on add/remove disagreement the named side wins | `keywords`, `mailboxIds` (with the rule that the result is never empty: fall back to Inbox), categories |
| `map-by-key(inner)` | Merge keys independently with `inner`; a key added on both sides merges with base = absent | JSContact `emails`, `phones`, `addresses`; JSCalendar `participants`, `alerts`, `locations`, `recurrenceOverrides` |
| `text3` | Three-way merge of short text by lines, then words (`diffy`-style merge [R]); overlapping edits → conflict | Short descriptions; long text is better as a linked document (6.5) |
| `tree-node` | `parentId` and `name` as `scalar`; a move that would make a cycle is rejected (the server validates); a name clash is renamed `name (2)` | FileNode, Mailbox hierarchy |
| `binary` | Any concurrent change is a conflict | File content |

Which strategy each property gets is `offline.md`'s call (`collab.md` D15). `client.md` 3.6's current rule for
tasks, events and contacts, "a property changed on both sides keeps the later local change and records the
other in the object's history", is `lww` plus the record generations of 4.5, and works unchanged here. This
report suggests `scalar`, a visible conflict, only where a silent loss hurts: an event's start, end,
recurrence and participants, where losing one side means a missed meeting.

App manifests (R15) declare these per type, so a plugin's own data merges the same way as built-in data:

```json
{ "types": { "Task": { "history": "generations", "retention": "records",
                       "merge": { "default": "scalar",
                                  "properties": { "keywords": "set-add-wins", "progress": "lww",
                                                  "description": "text3" } } } } }
```

### 6.4 How conflicts are represented

- **Records, where the strategy says `scalar`: first-class conflicts, as jj does.** jj stores an unresolved
  merge as an odd-length list of terms, read as `A + (C − B)` and simplified algebraically, and lets the user
  resolve later (2.4). Kin stores, inside the sealed record body, a `kin:conflict` value: the base generation
  hash and the competing values of each conflicted property with their author and time (8.6). The record shows
  one value (ours, or the server-order winner) and a badge; resolving writes a new generation without the
  conflict. Third-party JMAP clients see an ordinary record. Nothing blocks sync. Under `lww` the losing value
  is not flagged but stays retrievable from the record's history for 30 days.
- **Files: conflicted copies.** Every sync product does this (Nextcloud: "name (conflicted copy 2018-04-10
  093612).ext" [V via `inspiration.md` 4.2.7]); a third-party client could not render anything else. The copy
  is a new node whose first version records the shared parent, so "compare with the original" works.
- **Folder names**: renamed automatically, logged as an operation, undoable.
- **Why not conflicted copies for records too**: two copies of a meeting or a contact are worse than one record
  with a visible "two versions" badge; duplicates leak into invitations and address autocompletion.

### 6.5 Composing with the CRDT

A collaborative document is a FileNode whose blob is a rendition and whose state is a CRDT leaf (`collab.md`
8.1, D20): at the tree level its content merge is always clean, and only its metadata (name, parent, trash)
goes through `tree-node`. Edits that other tools make to the rendition are merged into the CRDT by a text or
block diff (`collab.md` 8.1), so even a file written outside Kin never forces a conflicted copy. A record
property that holds long text (an event's agenda, a task's notes) can be a **linked document** (`collab.md`
8.6): the record stores the document id, the text merges character by character in the CRDT, and the record's
own merge never sees it.

### 6.6 Operation logs on devices

The server's change log is the authoritative operation log, so Kin does not need jj's lock-free merging of
divergent operation heads for its JMAP data. That design is the right one for a **desktop sync client** that
mirrors a drive folder (two processes, sleeping laptops, a folder synced by something else): content-addressed
operations and views, head files named by id, three-way merge of views on load (2.4) [I].

---

## 7. Rust building blocks

Versions and publish dates from the crates.io sparse index (`pubtime`), licences from each crate's
`Cargo.toml`, both saved today [V `sv:crates/`]. "wasm32" is `cargo check --target wasm32-unknown-unknown`
with stable rustc 1.100.0 and `getrandom`'s `wasm_js` backend [M `sv:exp/results.txt`, logs in `sv:exp/logs/`].
A check proves the crate type-checks for the target; it does not prove that C dependencies link or that the
code runs in a browser.

| Crate | Version (published) | Licence | wasm32 | Role in Kin |
|---|---|---|---|---|
| `fastcdc` | 5.0.0 (2026-08-22) | MIT | pass | **Use** `v2020::cut_gear` with a keyed table (2.3) |
| `gearhash` | 0.1.4 (2026-09-06) | MIT OR Apache-2.0 | pass | Not needed if `fastcdc` is used |
| `sha2`, `hmac`, `hkdf` (RustCrypto) | current [R]; `sha2` 0.11 built natively for the bench [M] | MIT OR Apache-2.0 | not checked here; pure Rust [R] | **Use**: ids, keys, everything Kin defines (`conventions.md` 3.4) |
| `blake3` | 1.8.7 (2026-08-20) | CC0-1.0 OR Apache-2.0 (OR with LLVM exception) | pass | Not for Kin formats; present through `skip_ratchet` |
| `bao`, `bao-tree` | 0.13.1 (2025-04-07), 0.17.0 (2026-10-22) | CC0/Apache-2.0; MIT OR Apache-2.0 | `bao-tree` pass (no default features) | Not needed: each chunk is verified by its own AEAD tag and keyed id |
| `cid` | 0.11.3 (2026-04-27) | MIT | pass | **Use** for CIDs in manifests, checkpoints, CAR |
| `multihash` + `multihash-codetable` | 0.19.5, 0.2.2 (2026-04-27) | MIT | pass | **Use** |
| `ipld-core` | 0.4.3 (2026-02-16) | MIT OR Apache-2.0 | pass | **Use** |
| `serde_ipld_dagcbor` | 0.7.0 (2026-08-03) | MIT OR Apache-2.0 | pass | **Use** for manifests, snapshot records, checkpoints (`conventions.md` 3.4) |
| `serde_ipld_dagjson` | 0.2.2 (2026-04-08) | MIT OR Apache-2.0 | pass | Reading Kith policy blocks only |
| `iroh-car` | 0.5.1 (2024-10-25) | MIT OR Apache-2.0 | pass | Test oracle for Kin's own CAR v1 writer (the format is a varint header plus blocks) |
| `rs-car` | 0.5.0 (2025-03-12) | MIT OR Apache-2.0 | pass | Second oracle |
| `atrium-repo` | 0.2.0 (2026-10-27) | MIT | pass | Differential oracle for Kin's checkpoint MST; used for the benchmark in 2.5 |
| `rsky-repo` | 0.1.4 (2026-10-14) | Apache-2.0 | **fail** (`mio`) | Server-only, if at all |
| `jacquard-repo` | 0.12.2 (2026-09-05) | MPL-2.0 | **fail** (`tokio` features) | No (MPL file-level copyleft, and fails) |
| `merkle-search-tree` | 0.8.0 (2024-08-21) | Apache-2.0 | pass | Possible device-to-device anti-entropy, later |
| `prollytree` | 0.4.1 (2026-08-27) | Apache-2.0 | pass (no default features) | Alternative checkpoint structure; watch |
| `gix-object`, `gix-hash`, `gix-pack`, `gix-diff`, `gix-merge`, `gix-odb` | 0.66.1, 0.28.1, 0.77.0, 0.70.0, 0.23.0, 0.87.0 (2026-10-22) | MIT OR Apache-2.0 | pass | **Use** for git export (bundle in the browser, `git-remote-kin`) |
| `gix` | 0.90.0 (2026-10-22) | MIT OR Apache-2.0 | **fail** (`gix-sec`) | Native export tool only |
| `git2` / `libgit2-sys` | 0.21.0 (2026-05-18) / 0.18.8+1.9.7 (2026-08-21) | MIT OR Apache-2.0 | **fail** (C) | Avoid |
| `jj-lib`, `jj-core` | 0.47.1 (2026-11-05), MSRV 1.97.1 | Apache-2.0 | `jj-core` pass | Ideas only (2.4) |
| `wnfs` and family | 0.3.0 (2025-10-21) | Apache-2.0 | **dependency resolution fails** (yanked `core2`) | Avoid as published |
| `skip_ratchet` | 0.3.0 (2023-07-19) | Apache-2.0 | pass | Through Kith's vault; `e2ee.md` gap 16 says vendor or fork |
| `loro` | 1.18.0 (2026-11-16) | MIT | pass | Not chosen (`collab.md` D2); history API in 3.1 |
| `automerge` | 0.12.0 (2026-09-16) | MIT | pass | Not chosen; history API in 3.1 |
| `yrs` | 0.28.2 (2026-11-19) | MIT | pass | **Use** (`collab.md`); documents' snapshots |
| `diamond-types` | 1.0.0 (2022-08-25) | ISC | pass | No (out of date on crates.io, plain text only) |
| `similar` | 3.2.1 (2026-10-24) | Apache-2.0 | pass | **Use** for word and character diffs of versions in the UI |
| `imara-diff` | 0.2.0 (2025-06-14) | Apache-2.0 | pass | **Use** for fast line diffs of large text versions (gitoxide uses it [R]) |
| `diffy` | 0.5.2 (2026-08-31) | MIT OR Apache-2.0 | not tried | Candidate for `text3` merges [R: it has a three-way merge] |
| `dissimilar` | 1.0.11 (2026-03-15) | Apache-2.0 | not tried | Alternative character diff |
| `fast_rsync` | 0.2.0 (2023-03-31) | Apache-2.0 | pass | Not needed with CDC |
| `qbsdiff`, `bsdiff` | 1.4.4 (2025-08-24), 0.2.1 (2025-03-31) | MIT, BSD-2-Clause | not tried | No: deltas need both plaintexts (1.1) |
| `xet-core-structures`, `xet-data` | 1.8.1 (2026-11-10) | Apache-2.0 | pass | Reference design only |
| `iroh-blobs` | 0.105.0 (2026-11-13), MSRV 1.91 | MIT OR Apache-2.0 | pass (no default features) | Not needed; federation later perhaps |
| `iroh-docs` | 0.101.0 (2026-06-15) | MIT OR Apache-2.0 | not tried | Watch for range-based reconciliation |
| `willow-data-model`, `meadowcap` | 0.8.0, 0.6.0 (2026-08-10) | MIT OR Apache-2.0 | not tried | Watch |
| `rustic_core` | 0.14.0 (2026-11-17), MSRV 1.91.0 | Apache-2.0 OR MIT | not tried | Reference for pack, index and prune code |
| `zstd` | 0.14.4 | MIT (the C library is BSD or GPL-2.0 [R]) | check passes; linking C on wasm32 not tried | Snapshot compression (`collab.md`) |
| `pijul`, `libpijul` | 1.0.0-beta.26 (2026-10-30), 1.0.0-beta.11 | GPL-2.0-or-later | not tried | **Excluded** (licence) |
| `liboxen` | 0.68.2 (2026-11-22) | Apache-2.0 (licence file) | not tried | No (weight) |

Gaps Kin writes itself, all small and all in a `kin-history` crate that, like `pvlt-format`, "does no I/O,
reads no clock and draws no randomness" (`conventions.md` 3.1): the keyed gear table, chunk ids and keys, the
manifest codec, the CAR v1 writer, the checkpoint MST (AT Protocol v3 node format, checked against
`atrium-repo` and the AT Protocol test vectors), the retention planner and the merge registry.

---

## 8. The data model for versions

Everything here is a proposal [I]. It reuses `e2ee.md`'s notation and constructions (its section 5: `‖`,
big-endian integers, `lp()`, 16-byte ids, `PREFIX = "KINS-v1" ‖ 0x00`, the 104-byte object header, the seal,
the 107-byte wrap, `kith-sig`) and `conventions.md`'s rules (DAG-CBOR bodies with integer keys, SHA-256 and
HKDF-SHA-256 for everything Kin defines, a normative `docs/FORMAT.md` and vectors with `must_fail` cases before
code). New labels below are new uses and so get new strings.

### 8.1 Common types

```cddl
id16       = bstr .size 16
hash32     = bstr .size 32                 ; SHA-256
cid        = #6.42(bstr)                   ; a DAG-CBOR link (tag 42, CIDv1 bytes with the 0x00 prefix)
version-id = cid                           ; CIDv1, codec raw (0x55), sha2-256, over the SEALED bytes of a
                                           ; manifest, record generation or snapshot (conventions.md 4.2)
ring-ref   = [ring: id16, lineage: uint, epoch: uint]
time-ms    = uint                          ; Unix milliseconds
signer     = tstr                          ; "did:kith:…#<device id>", active in that DID's KEL
kith-sig   = { 1: signer, 2: tstr, 3: bstr, ? 4: any }   ; as e2ee.md 5.7
```

### 8.2 File versions: chunks, packs, manifests

**Chunker profiles.**

| Profile | Cutting | Unit sealed | Deduplication |
|---|---|---|---|
| 0 | None: the whole file is one unit | One `e2ee.md` stream object (kind `0x02`, 1 MiB AEAD chunks) | None (or `e2ee.md`'s whole-file deterministic CEK, once reviewed) |
| 1 | FastCDC v2020, normalisation level 1, min 65,536 / avg 262,144 / max 1,048,576 bytes, keyed gear table | One small object per chunk (kind `0x03`, below) | Per ring and lineage |

**Keys for profile 1.** `K(l, 0)` is the ring's key at lineage `l`, revision 0 (held by every reader with
history and by the ring's stewards).

```
D_l      = HKDF-SHA-256(IKM = K(l, 0), salt = "", info = PREFIX ‖ "chunk-dedup" ‖ 0x00 ‖ ring_id ‖ u32(l))
GEAR     = HKDF-SHA-256-Expand(PRK = HKDF-Extract("", D_l), info = PREFIX ‖ "chunk-gear", L = 2048)
           read as 256 big-endian u64;  GEAR_LS[i] = GEAR[i] << 1          (fastcdc v2020's two tables)
k_id     = HKDF-SHA-256(IKM = D_l, salt = "", info = PREFIX ‖ "chunk-id")
chunk_id = HMAC-SHA-256(k_id, plaintext)                                   32 bytes, a keyed id (borg's id_hash)
K_c      = HKDF-SHA-256(IKM = D_l, salt = "", info = PREFIX ‖ "chunk-key"  ‖ 0x00 ‖ chunk_id)
salt_c   = HKDF-SHA-256(IKM = D_l, salt = "", info = PREFIX ‖ "chunk-salt" ‖ 0x00 ‖ chunk_id)[0..24]
```

A writer that cannot derive `D_l` (a "from now on" reader) uses the public FastCDC table, random `chunk_id`,
random `K_c` and random `salt_c`: no deduplication, nothing derivable by others.

**Sealed chunk** = `e2ee.md` 5.3 header with `kind = 0x03` (new: single shot, Padmé padding),
`object_id = chunk_id[0..16]`, `key_generation = 0`, `chunk_size = 0`, `salt = salt_c`, `commitment = ck`;
then `AEAD(K = K_c)` over `u32(len) ‖ data ‖ zero padding to padme(4 + len)`, sealed exactly as `e2ee.md` 5.2
with label `"object"`. Identical plaintext in one ring and lineage gives identical bytes, so a retry or a second
writer is idempotent. At 256 KiB the 104-byte header plus 16-byte tag is 0.05%; Padmé adds at most about 3% at
this size [E].

**Pack object** (one bucket object, `storage.md` key layout `v1/<tenant>/<oo>/<object id>`):

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | magic `"KINP"` |
| 4 | 1 | version `0x01` |
| 5 | 3 | reserved, zero |
| 8 | 16 | pack id (random) |
| 24 | … | sealed chunks, back to back |
| end − 8 − n | n | trailer: DAG-CBOR `[* [chunk_id prefix (16 bytes), offset, length]]` |
| end − 8 | 4 | `u32(n)` |
| end − 4 | 4 | magic `"KINT"` |

Target 16 MiB, never above 64 MiB (the storage draft's object cap). The trailer lets an operator rebuild the
chunk index from the bucket alone; it reveals only what the `chunk` table already shows.

**Manifest** (sealed as one small object, part label `"manifest"`, under a fresh CEK wrapped to `K(l, e)` of
the current epoch, `e2ee.md` 5.5):

```cddl
file-manifest = {
  1: 1,                      ; format version
  2: id16,                   ; node id
  3: uint,                   ; plaintext size in bytes
  4: tstr,                   ; media type
  5: tstr,                   ; content CID under conventions.md's dm-unixfs-1 profile (CIDv1, base32)
  6: hash32,                 ; SHA-256 of the whole plaintext
  7: uint,                   ; chunker profile (0 or 1)
  8: [* chunk-ref],          ; in file order; offsets are running sums of lengths
  9: [* version-id],         ; parents: none for the first version, one for an edit, two when a copy is merged back
  10: time-ms,               ; client time of the save
  ? 11: version-id,          ; thumbnail or rendition part of this version
  ? 12: tstr,                ; label given at creation (a named save)
  ? 13: { * tstr => any },   ; app extension data, namespaced by the app manifest (R15)
}
chunk-ref       = [ id: bstr .size 32, len: uint, key: bstr .size 32 ]   ; key = K_c, listed so from-now-on readers can read
signed-manifest = [ bstr .cbor file-manifest, kith-sig ]                 ; the sealed plaintext
```

`version-id` = the CIDv1 (raw, sha2-256) of the sealed manifest object, header included: a ciphertext
address, safe to show the server (D5). Members verify `kith-sig` against the signer's KEL and the ring's member
list at that epoch.

### 8.3 Tables for files and folders

```sql
-- One row per version of a file node: server-visible metadata only.
CREATE TABLE node_version (
  account_id    bigint      NOT NULL,
  node_id       bigint      NOT NULL,
  version_no    bigint      NOT NULL,      -- account modseq at commit; Object History "version"
  version_id    bytea       NOT NULL,      -- 8.2: binary CIDv1 of the sealed manifest (36 bytes)
  manifest_blob bigint      NOT NULL,      -- the sealed manifest in storage's blob table
  parent_ids    bytea[]     NOT NULL DEFAULT '{}',
  ring_id       bytea       NOT NULL,
  lineage       integer     NOT NULL,
  epoch         bigint      NOT NULL,
  size_padded   bigint      NOT NULL,
  new_bytes     bigint      NOT NULL,      -- sealed bytes this version stored for the first time
  chunk_ids     bytea       NOT NULL,      -- distinct 32-byte ids, concatenated, for reference counting
  author_device text        NOT NULL,      -- from the access token; the sealed signature is what members trust
  origin        smallint    NOT NULL,      -- 0 save, 1 restore, 2 rewind, 3 conflict copy, 4 server (import, drop)
  created       timestamptz NOT NULL,
  replaced      timestamptz,               -- null: the node's current version
  pinned        boolean     NOT NULL DEFAULT false,
  label_blob    bigint,                    -- sealed label of a named version
  hold          boolean     NOT NULL DEFAULT false,
  expires       timestamptz,               -- planned discard; Object History objectHistory.expires
  PRIMARY KEY (account_id, node_id, version_no)
);
-- Not unique: a restore makes an old manifest current again as a new history entry.
CREATE INDEX node_version_by_content ON node_version (account_id, version_id);
CREATE INDEX node_version_due ON node_version (expires) WHERE expires IS NOT NULL;

-- Chunks and packs. Deduplication scope: tenant, ring, lineage.
CREATE TABLE chunk (
  tenant_id  bigint  NOT NULL,
  ring_id    bytea   NOT NULL,
  lineage    integer NOT NULL,
  chunk_id   bytea   NOT NULL,
  pack_id    uuid    NOT NULL,
  off        bigint  NOT NULL,
  len        integer NOT NULL,             -- sealed length
  refcount   integer NOT NULL,
  zero_since timestamptz,
  PRIMARY KEY (tenant_id, ring_id, lineage, chunk_id)
);
CREATE TABLE pack (
  pack_id    uuid        PRIMARY KEY,
  tenant_id  bigint      NOT NULL,
  object_id  uuid        NOT NULL,         -- bucket object, written after this intent row (storage rule 1)
  bytes      bigint      NOT NULL,
  live_bytes bigint      NOT NULL,
  state      smallint    NOT NULL,         -- 0 pending, 1 live, 2 compacting, 3 deleting
  created    timestamptz NOT NULL
);

-- History companion of storage's file_node table: the old row is copied here, in the same transaction,
-- whenever parent, sealed name, current version or trash state changes.
CREATE TABLE file_node_history (
  account_id  bigint      NOT NULL,
  node_id     bigint      NOT NULL,
  created     timestamptz NOT NULL,        -- when this state began
  replaced    timestamptz NOT NULL,        -- when it ended
  modseq_from bigint      NOT NULL,
  modseq_to   bigint      NOT NULL,
  parent_id   bigint,
  name_blob   bigint,                      -- sealed name (e2ee.md 9.1)
  name_tag    bytea,                       -- keyed tag for sibling-uniqueness checks
  version_no  bigint,
  trashed     boolean     NOT NULL,
  ring_id     bytea       NOT NULL,
  PRIMARY KEY (account_id, node_id, created)
);
```

A folder at time T:

```sql
-- Every node state valid at :t, current rows included; then walk down from :root.
WITH RECURSIVE at_t AS (
  SELECT node_id, parent_id, version_no, trashed FROM file_node
   WHERE account_id = :a AND created <= :t
  UNION ALL
  SELECT node_id, parent_id, version_no, trashed FROM file_node_history
   WHERE account_id = :a AND created <= :t AND replaced > :t
), tree AS (
  SELECT * FROM at_t WHERE node_id = :root
  UNION ALL
  SELECT c.* FROM at_t c JOIN tree p ON c.parent_id = p.node_id
)
SELECT * FROM tree;
```

(`file_node.created` here means the start of the current state; the storage draft's table needs that column.)

### 8.4 Checkpoints and export

```cddl
checkpoint = {
  1: 1,
  2: tstr,                 ; scope: "ring:<hex ring id>" (a drive or shared folder), "docs:<account>",
                           ;        "records:<account>"
  3: uint,                 ; account modseq (or relay seq) up to which the tree is exact
  4: time-ms,
  5: cid,                  ; MST root: AT Protocol repository v3 node format, DAG-CBOR, SHA-256, fanout 4
  6: cid / null,           ; previous checkpoint of this scope
  7: uint,                 ; number of entries
}
; MST keys:   "n/<base32 node id>", "d/<base32 doc id>", "r/<type>/<base32 id>"
; MST values: CID of a head block
head-block = { 1: version-id, 2: uint, ? 3: id16, ? 4: bstr }   ; current version, modseq, parent node, name tag
signed-checkpoint = [ bstr .cbor checkpoint, bstr .size 64, ? kith-sig ]   ; deployment Ed25519 signature,
                                                                            ; optional owner-device countersignature
oplog-digest = { 1: 1, 2: tstr, 3: uint, 4: uint, 5: hash32, 6: hash32 / null }
; account, first modseq, last modseq, SHA-256 over the canonical entries, previous digest; signed like a
; checkpoint. Mail uses daily digests instead of an MST (5.2: flag churn).
```

- **When**: daily per scope with changes, before every export, and on demand. Computed from the change log by
  a batch update of the previous tree (all changed keys at once), so cost follows changes, not churn.
- **Clients** keep the last checkpoint per scope they read and check that the next one chains to it, and that
  the head blocks of objects they know match their own record: rollback or omission by the server is caught
  the first time two devices compare (as `collab.md` 4.3.4 does for documents).
- **Export (D16)**: CAR v1 whose first root is the signed checkpoint; blocks in streamable order (checkpoint,
  MST nodes, head blocks, then sealed manifests, sealed chunks as `raw` blocks addressed by the CID of their
  sealed bytes, sealed records and snapshots), plus one index block mapping `chunk_id` to chunk CID. An
  incremental export is the CAR slice of blocks new since the previous checkpoint, AT Protocol style.
  Decryption needs the ring keys, so a backup stays sealed.

### 8.5 Document versions

`collab.md` 4.3.2 defines the records; this report adds no field to them. What a version consists of:

| Part | Where | Defined by |
|---|---|---|
| Rendition | The FileNode's blob at the save point: an ordinary file version (8.2, 8.3) | `collab.md` 8.1 (D20) |
| Snapshot | A sealed object in `e2ee.md`'s stream framing holding a `yrs` v2 state update, zstd, Padmé. Kin stores encoded states, never Yjs `Snapshot` objects (3.1) | `collab.md` 4.3.2 |
| Snapshot reference | Record kind `0x10`, relay-visible part `{1: snapshot CID, 2: covers_seq, 3: chain hash, 4: [parent snapshot CIDs], 5: rendition CID or null, 6: pinned}`; label and state vector sealed | `collab.md` 4.3.2 |
| Name or pin | Record kind `0x11`, `{1: snapshot CID, 2: pinned}`, label sealed | `collab.md` 4.3.2 |

All CIDs are CIDv1 over the ciphertext with sha2-256 (`collab.md` 4.3.2, `conventions.md` 4.2), the same kind
of address as a file version's `version-id` (8.1). Columns this report adds, for retention and the API [I]:

```sql
ALTER TABLE node_version ADD COLUMN doc_snapshot bytea;   -- snapshot CID of a save point, null for plain files
ALTER TABLE doc_snapshot ADD COLUMN hold boolean NOT NULL DEFAULT false,
                         ADD COLUMN expires timestamptz,
                         ADD COLUMN branch_of bytea;      -- fork snapshot CID of a draft (4.4), null on main
```

The pruning job (9.2) treats a save point as one unit: when the rendition's `node_version` row goes, its
snapshot goes with it unless another retained version or a branch still names that snapshot.

### 8.6 Record generations (contacts, events, tasks)

```cddl
; Inside every sealed record body, beside the JSContact or JSCalendar properties
kin-record-meta = {
  "kin:base": version-id / null,                   ; the generation this edit started from
  ? "kin:conflict": {
      "base": version-id,
      "props": { * tstr => [+ conflict-side] }     ; JSON pointer of the property → competing values
  }
}
conflict-side = { "by": signer, "at": time-ms, "value": any }
```

```sql
CREATE TABLE object_version (
  account_id      bigint      NOT NULL,
  type            smallint    NOT NULL,     -- ContactCard, CalendarEvent, Task, Mailbox, AddressBook, ...
  object_id       bigint      NOT NULL,
  version_no      bigint      NOT NULL,     -- account modseq
  generation_blob bigint      NOT NULL,     -- the sealed generation (its own CEK, e2ee.md 4.3 level 5)
  version_id      bytea       NOT NULL,
  author_device   text        NOT NULL,
  created         timestamptz NOT NULL,
  replaced        timestamptz,              -- null: current
  destroyed       boolean     NOT NULL DEFAULT false,
  hold            boolean     NOT NULL DEFAULT false,
  expires         timestamptz,
  PRIMARY KEY (account_id, type, object_id, version_no)
);
```

### 8.7 The operation log

Extra columns on the storage draft's `change_log` (D12 there), so the same rows serve `/changes`, undo and
history:

```sql
ALTER TABLE change_log
  ADD COLUMN actor      text,      -- account surrogate + device, or "server:<component>" (a rule, ingest, retention)
  ADD COLUMN op         smallint,  -- fixed list: create, destroy, move, keywords, rename, restore, rewind,
                                   --             pin, label, rule-action, retention-delete, shred
  ADD COLUMN before     jsonb,     -- readable metadata only: mailboxIds, keywords, parentId, trashed, version_no
  ADD COLUMN after      jsonb,
  ADD COLUMN undo_group bigint,    -- set by the client for one user action
  ADD COLUMN inverse_of bigint;    -- for an undo, the modseq it reverses
```

Never names, subjects, addresses or content: under sealing those are not readable, and in hosted mode they
would make the log a second copy of the mailbox.

### 8.8 Audit entries

`pvlt`'s signed-log format (`conventions.md` 3.1), with Kin's prefix and label:

```json
{"v":1,"seq":1042,"at":"2026-11-22T14:03:11.250Z","tenant":"t_k3x","actor":"a_7q2","action":"share.grant",
 "target":["n_8vb"],"detail":{"right":"edit","history":false,"ring":"9f2c…","lineage":2,"epoch":5,
 "grant":"<hex SHA-256 of the signed key-grant>"},"prev":"<hex>"}
```

`entry_hash = SHA-256(PREFIX ‖ "audit-entry" ‖ 0x00 ‖ JCS(entry))`; a segment record
`{first_seq, last_seq, last_hash}` is signed with the deployment's Ed25519 key every minute or 1,000 entries.
`action` and every `detail` value come from fixed lists; `actor` and `target` are surrogate ids whose mapping
to people is a deletable row (4.9 rule 5).

### 8.9 What JMAP sees

| Kin value | JMAP |
|---|---|
| `version_no` | `objectHistory.version` (Object History -04 §3.1) |
| `created`, `replaced`, `expires` | the previous entry's `replaced`, this entry's `replaced`, `expires` |
| `version_id` of a file version | the historical FileNode entry's `blobId`; downloading it returns the sealed manifest, and the client SDK fetches chunks through `chunkUrl` (10.2). In hosted mode the server may also serve the reassembled content |
| `pinned`, label, origin, author | vendor `Version` properties (10.2) |
| (`node_id`, `version_no`) | the vendor `Version` id, one per history entry |
| checkpoint | vendor `Checkpoint/get` (10.2) and the CAR export |

`version_id` is a content address: after a restore the same `version_id` appears in a second history entry,
which is why the JMAP `Version` id is built from the object and the version number instead.

---

## 9. Retention and pruning rules

### 9.1 Defaults

Tenants choose inside deployment caps; a collection may only tighten (`e2ee.md` 8.8's precedence rule) [I].

| Data | Keep | Thinning | Caps | Exempt |
|---|---|---|---|---|
| File versions | Up to **365 days** (deployment cap configurable to 10 years, as Proton offers) | All versions for 1 hour; then the newest per hour for 24 hours; per day for 30 days; per week after | **200** versions per file (Proton's paid limit); non-current bytes at most **50% of free quota** (Nextcloud); the newest two always kept | Named versions (at most 100 per file); legal hold |
| Trash (destroyed nodes, with their versions) | **30 days** (Google's shared-drive figure in `product.md`, Nextcloud's default, Notion's data-retention default [S]) | — | Trash at most 50% of remaining quota (Nextcloud) | Legal hold |
| Document save points (rendition version plus snapshot) | As file versions | Same ladder; a snapshot goes with its rendition version | 200 unnamed per document | Named versions; snapshots a branch was forked from |
| Document fine-grained tail | **30 days** after a covering snapshot (`collab.md` 4.3.5) | — | The relay's 8 MiB uncompacted-tail quota (`collab.md` 4.3.5) | Tails under a named version |
| Records (contacts, events, tasks, mailboxes, calendars) | **30 days** of generations; destroyed records 30 days | None | — | Legal hold |
| Mail | Destroyed messages **30 days**; superseded drafts **7 days**; operations **30 days** | — | — | Legal hold |
| Audit chain | **90 days** (`e2ee.md` 8.8 default), org may extend to years | — | — | Never pruned while on hold |
| Checkpoints | Last 7 daily, then weekly for 90 days | — | — | Checkpoints referenced by an export job |

**Quota.** History does not count against the user's quota (Object History -04 §8.1: counting it is "NOT
RECOMMENDED", because deleting would free nothing until history expires [V lines 1247-1258]). It counts
against a **history allowance** (the 50% rule above) that the thinning job enforces. A restore counts as new
data, as the draft says.

**Advertised policy.** Object History -04 has one `maxHistoryDuration` per account, but Kin's durations differ
by type (30 days for records, up to 365 for files). Advertise the shortest guaranteed duration (2,592,000
seconds) and give the real horizon per version in `objectHistory.expires`; suggest a per-type value on the
JMAP list (section 15).

### 9.2 The pruning job

Runs every 30 minutes (Nextcloud's interval) per account with pending work, as a single-box task, a cluster
worker (`FOR UPDATE SKIP LOCKED` queue, as the storage draft's workers) or a scheduled serverless function
(R20, R21). It reads metadata only, so it works on sealed accounts.

```
for each object with versions:
    keep  = {current} ∪ newest(2) ∪ pinned ∪ held ∪ within(1 hour)
          ∪ newest-per-bucket(hour for 24 h, day for 30 d, week until max age)
    drop  = versions − keep, plus the oldest unpinned members of keep while count > 200
            or history bytes > allowance
    for v in drop:
        if v.expires is null:  v.expires = now + 24 h          -- clients see it coming (objectHistory.expires)
        elif v.expires < now:  delete v in one transaction:
                                 remove the row; decrement each chunk in v.chunk_ids;
                                 set zero_since on chunks that reach 0
chunk GC:      chunks with refcount = 0 and zero_since < now − max(7 days, PITR window)
               → mark dead; pack.live_bytes −= len; delete the chunk row
pack compaction: packs with live_bytes / bytes < 0.5, or more than 64 MiB dead
               → copy live sealed chunks into a new pack (no keys needed), switch locators in one
                 transaction, delete the old pack object after the grace period
audit (weekly): recompute refcounts from node_version.chunk_ids and compare; report drift; never delete
```

Properties this keeps, from the storage draft's consistency rules: no object is deleted while a row refers to
it; every object that exists is named by a row first; GC never lists the bucket; the grace period is at least
the database's point-in-time-recovery window, so a restored database never refers to deleted bytes
(`scratch-storage/part2.md` 3.3).

### 9.3 Erasure and holds

| Request | Effect now | Effect on bytes | Bound |
|---|---|---|---|
| User deletes a version | Row gone; it disappears from history | Chunks it alone used: GC after grace | Grace (7 days or the PITR window) |
| User empties the trash, or deletes an account | Rows and references gone | GC, compaction | Grace plus backup retention (35 days) |
| Erasure request (a data subject, an org) | As above for the named scope, including history, renditions, thumbnails, operation-log metadata; audit entries keep surrogate ids, the id→person row is deleted | As above | Published bound, default 35 days including backups |
| Legal hold | Blocks every deletion and shred for the held scope, retention included (`e2ee.md` 8.7) | Nothing is collected | Until released (an audit entry) |
| Shred (hosted mode, server-held keys) | Zero the wrapped CEKs (`e2ee.md` 5.5) | Ciphertext in the bucket and its backups is unreadable at once; database backups still hold the old wraps until they expire | Immediate for the live system; 35 days for database backups, unless backups are encrypted per generation and that key is destroyed (4.9 rule 3) |

---

## 10. The API for listing, comparing and restoring versions

### 10.1 What the standards already define

- **JMAP File Storage (`draft-ietf-jmap-filenode-22`) defines no versions.** The word appears only about
  Unicode and WebDAV references [V `rfc/draft-ietf-jmap-filenode-22.txt`, grep]. It does give the hook Kin
  needs for safe writes: a direct `PUT` must support `If-Match` with the current `blobId` as the strong ETag
  (`jmap.md` 6.7, `collab.md` 4.3.5).
- **JMAP Object History (`draft-ietf-jmap-object-history-04`, WG document, 2026-11-15)** defines history for
  any data type [V `rfc/draft-ietf-jmap-object-history-04.txt`]:
  - capability `urn:ietf:params:jmap:object-history` with `maxHistoryDuration` and `supportedTypes` (lines
    152-196);
  - `Foo/get` gains `includeReplaced`, `includeDestroyed`, `historyAfter`, `historyBefore`, `historySkip`,
    `historyLimit`; each entry carries `objectHistory {version, replaced, hasOlder, expires}`; entries are
    full copies, not patches (lines 198-457, 1047-1052);
  - a historical version's blob "MUST be downloadable for as long as the server returns that version", and a
    non-current version "does not count as a reference to the blob" for garbage collection (lines 429-436);
  - `Foo/query` gains `onlyDestroyed`, `destroyedAfter`, `destroyedBefore` (lines 660-739);
  - `Foo/set` gains `restore` (a map of destroyed ids to an optional patch), processed before creates; to
    restore an earlier version of a live object "the client uses a normal Foo/set update with the values from
    that version" (lines 789-955);
  - access control: history must respect the rights at the time the version was current (lines 1260-1279);
    retention should be visible to users, and "destroy" should not be called irreversible (lines 1302-1320).
  - `draft-coffey-jmap-undelete-00` was merged into it (`jmap.md` 2.3).
- Nothing defines **named or pinned versions, document snapshots, a subtree rewind, or verifiable
  checkpoints**. Those need a vendor extension.

**Decision.** Implement -04's methods and semantics exactly, advertised under a vendor URL that names the
revision, `https://kin.example/ns/jmap/object-history-04` (the domain is `jmap.md`'s placeholder), because
`jmap.md` D2 ships unstable drafts that way; switch to the IETF URN at working-group last call. Supported
types: `Email`, `Mailbox`, `Identity`, `ContactCard`, `AddressBook`, `CalendarEvent`, `Calendar`, `Task`,
`TaskList`, `FileNode`, `SieveScript`.

### 10.2 The vendor capability `https://kin.example/ns/jmap/versions`

Account capability:

```json
{ "maxVersionsPerObject": 200, "maxNamedVersionsPerObject": 100,
  "historyAllowanceBytes": 26843545600, "supportsRewind": true,
  "chunkUrl": "https://mail.example.com/jmap/chunk/{accountId}/{chunkId}",
  "exportUrl": "https://mail.example.com/jmap/export/{accountId}/{scope}" }
```

With both capabilities in `using`, every entry returned with `objectHistory` also carries
`versionInfo: {versionId, authorId, origin, isPinned, labelBlobId, docSnapshot}` (`docSnapshot`: the snapshot
CID of a document save point, null for plain files). New things:

| Item | Shape |
|---|---|
| Type **`Version`** | `id` (`"V"` + lower-case base32 of the object id and version number, `jmap.md` D15: one id per history entry), `objectType` (`"FileNode"` or a record type; a document's versions are its FileNode's), `objectId`, `versionNo`, `created`, `replaced`, `authorId` (a Principal id), `origin` (`save`, `restore`, `rewind`, `conflict`, `server`), `size` (padded), `blobId`, `parentIds`, `isPinned`, `labelBlobId` (sealed accounts) or `label` (hosted), `expires`, `isOnHold` (server-set) |
| `Version/get`, `/changes`, `/query`, `/queryChanges` | Standard. Filters: `objectType`, `objectId`, `ancestorId` (every version under a folder), `isPinned`, `authorId`, `after`, `before`; sort by `created` |
| `Version/set` | `update` of `isPinned` and the label only; `destroy` deletes a version (refused under hold, `forbidden`); no `create`: versions come from writing the object, and for documents from save points (4.4) |
| **`FileNode/rewind`** | Arguments `accountId`, `ancestorId`, `at` (UTCDate), `dryRun` (default `true`), `ifInState`. Response `oldState`, `newState` (null on a dry run), `plan` `{move, rename, untrash, trash: Id[], revert: Id[Id]}` (node → version id), `notRewound: Id[SetError]`. Implemented as forward changes (4.3) |
| **`Checkpoint/get`** | Signed checkpoints by scope (8.4), so a client can check what it was shown |
| `chunkUrl` | `GET` with `Range` returns sealed chunk bytes; the server resolves `chunkId` to a pack range |
| `exportUrl` | Streams a CAR v1 file rooted at a fresh checkpoint (8.4) |

Comparing two versions is **a client operation**: the client opens both (manifests and chunks, or two
snapshots) and diffs them (`similar`, `imara-diff`, or the CRDT's own diff). A readable (hosted) account may
later add a server-side text diff; the API above does not depend on it.

### 10.3 Examples

List a file's last 20 versions:

```json
["FileNode/get", {"accountId": "A", "ids": ["n8vb"],
  "properties": ["blobId", "size"],
  "includeReplaced": true, "historyLimit": 20}, "0"]
```

```json
["FileNode/get", {"accountId": "A", "state": "s912", "notFound": [], "list": [
  {"id": "n8vb", "blobId": "Bq4f…", "size": 16170000,
   "objectHistory": {"version": 911, "replaced": "2026-11-21T16:02:10.250Z", "hasOlder": true,
                     "expires": "2026-12-21T00:00:00Z"},
   "versionInfo": {"versionId": "Vq8vbaa7h", "authorId": "P3", "origin": "save", "isPinned": false,
                   "labelBlobId": null, "docSnapshot": null}},
  {"id": "n8vb", "blobId": "Bz2k…", "size": 16190000,
   "objectHistory": {"version": 912, "replaced": null, "hasOlder": true, "expires": null},
   "versionInfo": {"versionId": "Vq8vbaa7i", "authorId": "P3", "origin": "save", "isPinned": false,
                   "labelBlobId": null, "docSnapshot": null}}]}, "0"]
```

Restore the older one (a normal update, Object History -04 §5). The server sees that the `blobId` is a
retained version of this node, records a new version with `origin: "restore"` that points at the same
manifest, and needs no content upload; in a sealed account the restoring client first re-wraps that
manifest's CEK to the ring's current epoch (107 bytes, `e2ee.md` 5.5) so readers added since can open it:

```json
["FileNode/set", {"accountId": "A", "ifInState": "s912",
  "update": {"n8vb": {"blobId": "Bq4f…"}}}, "0"]
```

Name the restored version in a second request, using the `Version` id from
`Version/query {filter: {objectId: "n8vb"}, sort: [{property: "created", isAscending: false}], limit: 1}`:

```json
["Version/set", {"accountId": "A",
  "update": {"Vq8vbaa7j": {"isPinned": true, "labelBlobId": "B7k…"}}}, "0"]
```

A `Version` id names the history entry (node and version number); a `blobId` names the content, which a
restore makes current again, so one `blobId` can appear in several entries.

Rewind a shared folder to before a burst of changes, first as a dry run:

```json
["FileNode/rewind", {"accountId": "A", "ancestorId": "nRoot", "at": "2026-11-20T08:00:00Z",
  "dryRun": true}, "0"]
```

Recently deleted mail, straight from the draft (§4.1 there):

```json
[["Email/query", {"accountId": "A", "onlyDestroyed": true,
   "destroyedAfter": "2026-11-01T00:00:00Z", "limit": 50}, "0"],
 ["Email/get", {"accountId": "A", "#ids": {"resultOf": "0", "name": "Email/query", "path": "/ids"},
   "properties": ["subject", "from", "receivedAt"], "includeDestroyed": true}, "1"]]
```

(Under sealing `subject` and `from` come back as sealed parts, `e2ee.md` 7.4.)

### 10.4 GraphQL (R19)

`api.md` owns GraphQL. It already generates, for every versioned type, a `versions(first:, after:)` connection
of `Version { id, parents, author, deviceId, createdAt, size, blobId, label, sealed }` and a
`restoreVersion(id)` mutation that writes a new head with the old version as parent (its §9, R17 row); the
type descriptors carry a `versioned` flag (its §11). In its conventions (`<Type>.<verb>` Cedar actions, A7;
`first`/`last` at most 100, A13; sealed content in a `sealed` envelope, A11), this report adds:

```graphql
extend type Version {
  replacedAt: DateTime  expiresAt: DateTime  isPinned: Boolean!  isOnHold: Boolean!
  origin: VersionOrigin!  docSnapshot: ID          # snapshot CID of a document save point
}
enum VersionOrigin { SAVE RESTORE REWIND CONFLICT SERVER }
extend type Mutation {
  pinVersion(id: ID!, pinned: Boolean!): Version!                   @auth(action: "Version.update")
  labelVersion(id: ID!, labelBlobId: ID): Version!                  @auth(action: "Version.update")
  deleteVersion(id: ID!): Boolean!                                  @auth(action: "Version.destroy")
  rewindFolder(folderId: ID!, at: DateTime!, dryRun: Boolean = true): RewindPlan!
                                                                    @auth(action: "FileNode.rewind")
}
```

Under sealing a resolver returns the label only inside the `sealed` envelope (`labelBlobId`), never as text
(`e2ee.md` 7.10, `collab.md` 8.8).

### 10.5 Push and fan-out (R18, R20)

A committed version changes the `FileNode` and `Version` states; a document snapshot record changes the
document's relay sequence. Both reach clients through JMAP `StateChange` over SSE or WebSocket and through the
relay, with the backplane carrying only `(account, modseq)` hints (`collab.md` 4.3.10, `storage.md` draft D14).
No new transport, and nothing stateful: `commit_version` is one short transaction, which fits a serverless
function; pack uploads go straight to the bucket by presigned URL.

### 10.6 Git export (D2)

- **`git-remote-kin`** (native, read-only remote helper, `gix-object` and `gix-pack`): `git clone kin::https://host/acct/folder`
  decrypts on the user's machine with the user's device keys and writes ordinary git objects: one commit per
  group of versions (same author, within 5 minutes), trees from `file_node_history`, documents as their
  Markdown rendition, binary files as blobs, history limited to what is retained. Push is not offered.
- **"Download history as a git bundle"** in the web client: the same mapping, built in a worker with the
  `gix-*` plumbing crates that pass the wasm32 check [M].
- Hosted (readable) accounts may serve the same over HTTPS from the server.

---

## 11. Interface sketch

Three crates [I]. `kin-history` is pure (no I/O, no clock, no randomness: `conventions.md` 3.1), compiles for
the server and the WASM client, and carries the vectors. `kin-store` (server) implements the traits on
Postgres and the blob store. The client SDK (`e2ee.md` 7.7) drives the write path.

```rust
// ---- kin-history: formats and algorithms, shared by server and client ----------------------------
pub mod chunk {
    pub struct Profile { pub id: u8, pub min: u32, pub avg: u32, pub max: u32 }   // 1 = 64/256/1024 KiB
    pub const PROFILE_1: Profile = Profile { id: 1, min: 65_536, avg: 262_144, max: 1_048_576 };
    pub struct DedupKey([u8; 32]);                       // D_l, derived by the caller from K(l, 0)
    pub struct Gear { gear: Box<[u64; 256]>, gear_ls: Box<[u64; 256]> }
    impl Gear { pub fn derive(k: &DedupKey) -> Self; pub fn public() -> Self }
    /// Cut points over a buffer, or incrementally over a stream (StreamCDC-style) for large files.
    pub fn cuts<'a>(data: &'a [u8], p: &Profile, g: &'a Gear) -> impl Iterator<Item = (usize, usize)> + 'a;
    pub fn chunk_id(k: &DedupKey, plaintext: &[u8]) -> [u8; 32];                    // HMAC-SHA-256
    pub fn chunk_key(k: &DedupKey, id: &[u8; 32]) -> ([u8; 32], [u8; 24]);           // K_c, salt_c
    pub fn seal_chunk(ring: &[u8; 16], key: &[u8; 32], salt: &[u8; 24], plaintext: &[u8]) -> Vec<u8>;
    pub fn open_chunk(ring: &[u8; 16], key: &[u8; 32], sealed: &[u8]) -> Result<Vec<u8>, FormatError>;
}
pub mod manifest {
    pub struct ChunkRef { pub id: [u8; 32], pub len: u32, pub key: [u8; 32] }
    pub struct FileManifest { pub node: [u8; 16], pub size: u64, pub media_type: String,
        pub content_cid: String, pub sha256: [u8; 32], pub profile: u8, pub chunks: Vec<ChunkRef>,
        pub parents: Vec<[u8; 32]>, pub saved_at_ms: u64, pub label: Option<String> }
    impl FileManifest {
        pub fn encode(&self) -> Vec<u8>;                          // deterministic DAG-CBOR, 8.2
        pub fn decode(bytes: &[u8]) -> Result<Self, FormatError>; // rejects unknown versions, non-canonical CBOR
        pub fn range(&self, start: u64, end: u64) -> Vec<(usize, std::ops::Range<u64>)>;  // chunk index, slice
    }
}
pub mod merge {
    pub enum Merged<T> { Clean(T), Conflict { base: Option<T>, sides: Vec<T> } }   // jj's A + (C − B)
    pub enum Strategy { Scalar, Lww, SetAddWins, SetRemoveWins, MapByKey(Box<Strategy>), Text3, TreeNode, Binary }
    pub struct TypeRules { pub default: Strategy, pub properties: Vec<(String, Strategy)> }  // from app manifests (R15)
    pub fn merge3(rules: &TypeRules, base: Option<&Value>, ours: &Value, theirs: &Value) -> Merged<Value>;
}
pub mod retention {
    pub struct Policy { pub max_age: Duration, pub max_count: u32, pub ladder: Vec<(Duration, Duration)>,
                        pub allowance_bytes: u64 }
    pub struct VersionMeta { pub no: u64, pub created: Timestamp, pub replaced: Option<Timestamp>,
                             pub pinned: bool, pub hold: bool, pub new_bytes: u64, pub expires: Option<Timestamp> }
    pub enum Action { Keep, Schedule(Timestamp), Delete }
    pub fn plan(versions: &[VersionMeta], now: Timestamp, p: &Policy) -> Vec<(u64, Action)>;   // 9.2
}
pub mod checkpoint {
    pub fn mst_root(entries: impl Iterator<Item = (String, Cid)>, store: &mut impl BlockSink) -> Cid; // AT Protocol v3 nodes
    pub fn mst_update(root: Cid, changes: &[(String, Option<Cid>)], store: &mut impl BlockStore) -> Cid;
    pub fn car_v1(roots: &[Cid], blocks: impl Iterator<Item = (Cid, Vec<u8>)>, out: &mut impl std::io::Write);
}

// ---- kin-store: the server side ---------------------------------------------------------------------
#[async_trait]
pub trait VersionStore {
    /// Intent rows for packs about to be uploaded (storage rule 1); presigned targets in serverless mode.
    async fn reserve_packs(&self, acct: AccountId, n: u32) -> Result<Vec<PackSlot>>;
    async fn missing_chunks(&self, acct: AccountId, ring: RingLineage, ids: &[ChunkId]) -> Result<Vec<ChunkId>>;
    /// One transaction: version row, chunk refcounts and locators, head move conditional on `parent`.
    async fn commit_version(&self, acct: AccountId, c: CommitVersion) -> Result<VersionNo, CommitError>;
    async fn history(&self, acct: AccountId, node: NodeId, q: HistoryQuery) -> Result<Vec<VersionRow>>;
    async fn set_pin(&self, acct: AccountId, v: VersionKey, pinned: bool) -> Result<()>;
    async fn set_label(&self, acct: AccountId, v: VersionKey, label: Option<BlobId>) -> Result<()>;
    async fn delete_version(&self, acct: AccountId, v: VersionKey) -> Result<()>;
    async fn tree_at(&self, acct: AccountId, root: NodeId, at: Timestamp) -> Result<Vec<NodeStateRow>>;
    async fn rewind(&self, acct: AccountId, root: NodeId, at: Timestamp, dry_run: bool) -> Result<RewindPlan>;
}
pub struct CommitVersion { pub node: NodeId, pub parent: Option<VersionNo>, pub ring: RingRef,
    pub manifest_blob: BlobId, pub version_id: [u8; 32], pub chunk_ids: Vec<ChunkId>,
    pub new_chunks: Vec<(ChunkId, PackId, u64, u32)>, pub size_padded: u64, pub origin: Origin }
pub enum CommitError { HeadMoved { current: VersionNo }, StaleEpoch, OverAllowance, Forbidden }

#[async_trait]
pub trait PackStore {                   // fs, s3, pg backends, as storage's blob store
    async fn put(&self, slot: &PackSlot, bytes: Bytes) -> Result<()>;
    async fn read(&self, pack: PackId, off: u64, len: u32) -> Result<Bytes>;   // HTTP Range on S3
    async fn delete(&self, pack: PackId) -> Result<()>;
}

#[async_trait]
pub trait HistoryJobs {                 // run by the scheduler of the hosting mode (R21)
    async fn prune(&self, acct: AccountId) -> Result<PruneReport>;           // 9.2
    async fn collect_chunks(&self, tenant: TenantId) -> Result<u64>;
    async fn compact_packs(&self, tenant: TenantId) -> Result<u64>;
    async fn checkpoint(&self, scope: Scope) -> Result<SignedCheckpoint>;    // 8.4
    async fn audit_refcounts(&self, tenant: TenantId) -> Result<DriftReport>; // reports, never deletes
}
```

Vectors before code (`conventions.md` 3.2): `gear` (table bytes for fixed `D_l`), `cuts` (cut points of
the deterministic stream used by `drive-mind`'s golden files), `chunk-id`, `chunk-seal` and `must_fail`
tampering cases (swapped ring, truncated padding, wrong key), `manifest` (bytes and version id), `mst`
(AT Protocol's published MST vectors plus Kin's keys), `car`, `retention` (plans for synthetic histories),
`merge3` (per strategy).

---

## 12. Build order

Release labels as in `inspiration.md` and `product.md` (v0.1 mail core, v0.2 mail workflow, v0.3 drive,
v0.4 calendar, tasks, contacts, notes, v0.5 collaboration); document phases as in `collab.md` §9 [I].

| Phase | Ships with | Deliver | Depends on | Done when |
|---|---|---|---|---|
| **H0** | before any data is stored | `docs/FORMAT.md` sections for manifests, sealed chunks, packs, document versions, checkpoints, operation-log columns and audit entries; Python reference and vectors (11); `kin-history` crate | `conventions.md` §3, `e2ee.md` §5 | Rust and Python reproduce every vector; every `must_fail` case fails |
| **H1** | v0.1 | Operation log with before/after and undo groups; "undo" across devices for 30 days; recently deleted mail through the Object History -04 shape under the vendor URL; audit chain for admin, share and policy events; trash retention job | storage's `change_log`, `jmap.md` D1 | "Undo the last 20 actions" works from a second device; a restored Email keeps its id, `threadId` and `blobId`; the audit chain verifies from genesis |
| **H2** | v0.2 | Superseded drafts kept 7 days; retention settings per tenant; legal hold on rows; erasure workflow with the published bound | H1 | A hold stops a retention delete; an erasure leaves no row after the grace period (tested with a short window) |
| **H3** | v0.3 | File versions: manifests, packs, profile 0 first and profile 1 once reviewed; thinning ladder, caps, named versions; trash; `file_node_history`; `FileNode/rewind`; conflicted copies; version list, restore and compare in the UI; thumbnails per version; Object History for FileNode and the vendor `Version` API, which `collab.md` phases 1 and 2 use for save points and named versions | `e2ee.md` E4 (files), storage's blob store | 50 saves of the 87 MB test deck stay under 150 MB with profile 1 [E from 1.2% per save]; a rewind of a 10,000-node folder plans in under a second; a property test with random histories never collects a referenced chunk |
| **H4** | v0.4 | Record generations for contacts, events, tasks (30 days); Object History for those types; the merge registry with per-type rules from app manifests; first-class record conflicts | H1, `offline.md`'s sync loop | Two offline devices editing different properties of one event merge cleanly; the same property shows one record with a two-version badge |
| **H5** | v0.5 | Save-point retention tied to snapshots (8.5) once `collab.md` phase 2 ships; signed checkpoints for rings, documents and records; CAR export; git export (browser bundle, `git-remote-kin`) | `collab.md` phases 1 and 2 | A drive exported as CAR imports into an empty deployment and verifies against its checkpoint; `git clone kin::…` reproduces the folder's retained history |
| **H6** | later | Document branches (drafts); suggestions on Yjs 14; owner-countersigned checkpoints; federation by CAR slices or range-based set reconciliation | Yjs 14 stable; a federation design | A branch merges into main with no conflicts; a second deployment mirrors a shared folder's history |

If the review of chunk-level deduplication is not finished for v0.3, H3 ships profile 0 and switches later
without migrating anything (4.2).

---

## 13. Where history meets the newer requirements

| Requirement | What history needs from it, or gives it |
|---|---|
| R15 app manifests | Each app declares per data type its history model (`generations`, `snapshots`, `crdt`, `none`), retention class and merge rules (6.3). Plugin data stored through JMAP Object Metadata (`jmap.md` 9.9) changes its host object, so it is versioned with that object |
| R16 offline | Section 6: stored bases, per-type merge functions, first-class conflicts for records, conflicted copies for files. A commit under a stale epoch is refused and re-wrapped (`e2ee.md` §13, R16 row) |
| R18 fan-out | Version commits are ordinary state changes; the backplane carries `(account, modseq)` hints only (10.5) |
| R19 GraphQL | Extra `Version` fields and four mutations (10.4) on top of `api.md`'s generated `versions` connection and `restoreVersion` |
| R20 SSE and serverless | `commit_version` is one short transaction; packs go straight to the bucket by presigned PUT; pruning, GC, compaction and checkpoints are scheduled functions; history changes reach clients as `StateChange` over SSE |
| R21 hosting modes | Single box: Postgres, packs in a directory, an in-process scheduler (the storage draft's `fs` backend). Cluster: packs on S3, jobs on a `SKIP LOCKED` queue. Serverless: the same handlers, packs on S3, jobs on a cron trigger. One code path |

---

## 14. Consistency with the sibling reports

**Agreements I build on.**

- `collab.md`: D16 and D20 (a version is a save point: the rendition as the FileNode blob plus a signed
  snapshot reference in a per-document DAG), its §8.4 split of the work (it defines document versions and
  restore; this report stores, lists and keeps them), D6 (compaction, 30-day tail, 8 MiB tail quota), D15
  (records stay JMAP objects merged on the client), D18 (stateless relay), D22 (record format in house style).
  Its wish that save points appear as Object History FileNode versions is met by 4.4.
- `api.md`: A7 action names, A8 ids, A11 sealed envelopes, and its generated `versions` connection with
  `restoreVersion` (§9, R17 row); 10.4 only adds fields and mutations.
- `realtime.md`: already agrees with 10.5 (hints only on the backplane).
- `e2ee.md`: epochs rather than per-write revisions (D6), "from now on" as the default (8.1 rule 3),
  history as a separate grant (8.8), versions as a signed DAG with sealed labels (9.1), blob ids from
  ciphertext (9.1), crypto-shredding by zeroing wraps (5.5), legal hold over retention (8.7).
- `conventions.md`: DAG-CBOR and SHA-256, `docs/FORMAT.md` first, vectors with `must_fail`, `dm-unixfs-1` as
  the file's identity (kept, inside the manifest), `pvlt`'s signed log for audit.
- `jmap.md`: D2 (unstable drafts behind vendor URLs; applied to Object History -04), D11 (modseq states;
  this is why "a state is a commit id" is rejected in 5.3), D3 (notes as files, compatible with 4.4), 3.4
  (vendor extension rules).
- `client.md` 3.6: pending operations with inverse patches and undo groups, conflict policy by type.
- `storage.md` drafts: Postgres as the system of record, an immutable blob store, intent before bytes,
  reference counts with a mark-and-sweep audit that never deletes, GC grace at least the PITR window, the
  change log, the 64 MiB object cap, and blob locators with offset and length "so that packed segments need no
  schema change" (3.6 there).
- `inspiration.md` 4.2.6: Nextcloud's thinning curve and named versions as the user-facing model.

**Changes I propose.**

1. **Chunk-level deduplication for drive files** (D3, D4), where `e2ee.md` D16 and 5.4 deduplicate whole files
   per ring and epoch, and the storage draft stores files over 64 MiB as composites of 64 MiB objects. Reason:
   measured 90 to 100% re-storage per edit under fixed blocks, 0.1 to 6% under CDC (2.3); `e2ee.md` itself
   lists chunk keys as the later fix (R17 row of its section 13). Profile 0 is `e2ee.md`'s design unchanged,
   so nothing is lost if the review says no.
2. **Deduplication scope per lineage, not per epoch** (D4): a per-epoch secret resets deduplication for every
   ring an org's compliance reader joins. The manifest lists chunk keys, so epoch confinement still holds.
3. **`blobId` for sealed accounts is a ciphertext address** (D5), as `e2ee.md` 9.1 already says against the
   storage draft's D5.
4. **Kith's plan to integrate rs-wnfs** (`kith.md` 4.6, Kith roadmap milestone 6) should be dropped or reduced
   to the specification's ideas: `wnfs` 0.3.0 no longer resolves from crates.io and the project says it is
   not actively developed (2.2); Kith's own keyrings already supply what Kin needs.

**Notes**: `client.md` 3.6 and `collab.md` 8.6 now agree (last writer wins plus a conflicted copy until the
relay ships, CRDT documents after); both produce ordinary file versions here (4.4).

---

## 15. Risks, assumptions, open questions

### Risks

1. **Chunk-equality leakage under sealing.** Keyed CDC still shows the server which versions share chunks,
   and chunk-size fingerprinting attacks on encrypted CDC are published [R]. Mitigations: keyed gear table,
   keyed ids, Padmé, dedup only inside one ring and lineage; review before 1.0 (`e2ee.md` D20); profile 0 as
   the fallback.
2. **Object History -04 is moving.** It absorbed undelete this autumn and is "not ready" (`jmap.md` 2.2).
   Shipping it under a vendor URL with the revision in the name contains the churn. Its single per-account
   `maxHistoryDuration` and its access-control MUST (no retroactive history) do not fit Kin's per-type
   retention and "with history" grants; both are worth raising on the JMAP list.
3. **A GC bug deletes live data.** The most damaging failure in any chunk store. Mitigations: reference counts
   change only in the transaction that changes the reference; the grace period covers PITR; the weekly audit
   recomputes and never deletes; a property test runs random histories against the pruner in CI.
4. **Storage cost of history** if users keep many large versions: caps (200 versions, 50% allowance) and the
   ladder bound it; profile 0 costs full size per version.
5. **Client cost of chunking** large files in the browser: FastCDC is about 3 GiB/s natively [M] and slower in
   WASM [R]; SHA-256 through WebCrypto is native but asynchronous per call. Use `StreamCDC`-style incremental
   cutting in a worker and 256 KiB-scale calls; measure in the client spike.
6. **Yjs 13 to 14**: snapshot API replaced in rc.30 (3.1). Storing encoded states, not Yjs `Snapshot`
   objects, keeps stored versions readable across the move.
7. **Rewind under concurrent writers**: a rewind is a batch of conditional changes; a node changed between
   plan and apply is reported in `notRewound`, not overwritten.
8. **Erasure promises against backups and devices**: Kin can bound its own copies (35 days); it cannot recall
   what members downloaded. The product must say so (`e2ee.md` 4.5).
9. **Dependencies**: `skip_ratchet` 0.3.0 is from 2023 and WNFS is in maintenance (2.2); `jj-*` and `gix-*`
   are 0.x with frequent breaking releases; `fastcdc` is one maintainer [R].
10. **AT Protocol MST shape attacks**: keys chosen to inflate the tree (spec line 241). Kin's checkpoint keys
    are server-assigned ids, so users cannot mine them; still cap entries per node.

### Assumptions

- Sealed by default (owner decision, 2026-11-22), so every server-side history feature works on metadata only.
- Postgres is present in every hosting mode (as `collab.md` assumes).
- Apache-2.0; GPL and AGPL code is out (owner decision), which excludes Pijul, Peergos and git-annex.
- A tenant's deduplication never crosses rings, accounts or tenants (`storage.md` draft D7, `e2ee.md` 9.1).
- Version timestamps shown to users are server receive times; client times inside manifests are informative.
- Retention defaults in section 9 are proposals; nobody has chosen plan tiers.

### Questions only the owner can answer

1. Should a new collaborator see a folder's or document's earlier versions **by default**, or only when the
   owner ticks "include history" (the recommended default, D17)?
2. Retention defaults and limits: 365 days and 200 versions for files, 30 days for records and deleted mail?
   Is a 10-year option wanted, as Proton sells?
3. Should history count against a user's quota (the draft advises not), or only against a separate history
   allowance?
4. Is a **git export** (`git clone` of a folder's history) worth building, and for whom?
5. Is chunk-level deduplication worth its leakage (4.8), or should sealed drives store each version whole
   (profile 0) until a review says otherwise?
6. Legal hold and eDiscovery: needed in the first drive release, or later (`product.md` places them late)?
7. Should a suspected ransomware burst **only alert**, or also freeze further writes from that device?
8. What erasure bound can be published: 35 days including backups?

### Needs more research

- The 2025 attacks on keyed CDC and the fixes borg adopted (`rabin-aes`, `toeplitz-aes`), to choose the keyed
  chunker for profile 1.
- ZIP-aware chunking for OOXML and ODF (chunk each archive member's inflated content), which could
  deduplicate small fully-deflated documents that no chunker helps today (1.1), but only if the archive can be
  rebuilt byte for byte on download (the same deflate implementation and settings), which is not guaranteed.
- Whether CDC over successive Yjs v2 snapshots deduplicates enough to make version snapshots cheaper.
- WASM throughput of FastCDC and SHA-256 in Chrome, Firefox and Safari, inside the client spike.
- The AT Protocol MST test vectors, to adopt them for Kin's checkpoints.

---

## 16. Sources and verification

Fetched or read on 2026-11-22. Files under `sv:` were saved today by the previous agent on this brief from
the primary source named; I re-read the parts cited.

| Topic | Source | Status |
|---|---|---|
| Git 3.0 changes, SHA-256 default, reftable, Rust | `sv:web/git-BreakingChanges.adoc` (git.git master), `sv:web/git-VERSION-GEN` | V |
| Git releases | `sv:gh/git__git.releases.atom` | V |
| Pack window and depth, `bigFileThreshold`, merge drivers | Local man pages of git 2.56.0 (`git-pack-objects`, `git-config`, `gitattributes`) | V |
| Partial clone, Large Object Promisors | `sv:web/git-partial-clone.adoc`, `sv:web/git-lop.adoc` | V |
| git-crypt, git-remote-gcrypt | `sv:web/git-crypt-README.md`, `sv:web/gcrypt-README.rst`, release feeds | V |
| Git LFS release | `sv:gh/git-lfs__git-lfs.releases.atom` | V |
| gitoxide status, features, wasm metadata | `sv:web/gitoxide-README.md`, `gitoxide-crate-status.md`, `gitoxide-gix-pack_Cargo.toml`, feeds | V |
| git2, libgit2 | `sv:crates/git2*`, `sv:gh/libgit2__libgit2.tags.atom` | V |
| Radicle COBs, signed refs, 2026 releases | radicle.xyz, docs.rs `radicle-cob`, via web search | S |
| Forgejo 17.0 | forgejo.org, via web search | S |
| Jujutsu backend, op log, conflicts, changelog | `sv:web/jj-core_src_backend.rs`, `jj-docs_technical_concurrency.md`, `jj-docs_technical_conflicts.md`, `jj-docs_git-compatibility.md`, `jj-CHANGELOG.md` | V |
| WNFS specs and source | `sv:web/wnfsspec-spec_private-wnfs.md`, `wnfsspec-spec_public-wnfs.md`, `wnfs-README.md`, `wnfs-src-*.rs`, `wnfs-wnfs_CHANGELOG.md` | V |
| Peergos, Perkeep, Irmin, Dolt, prollytree, Oxen, Xet, iroh-blobs, iroh-docs, Hypercore, Autobase READMEs | `sv:web/*-README.md`, `perkeep-overview.md` | V |
| Licences of non-Rust projects | `sv:gh/*.html` licence badges, `sv:web/lic-*` | V |
| lakeFS licence change | `sv:web/lakefs-CHANGELOG.md`, `sv:web/lic-treeverse_lakeFS_master_LICENSE` | V |
| restic design and forget/prune | `sv:web/restic-design.rst`, `restic-forget.rst` | V |
| borg ids and chunkers | `sv:web/borg-data-structures.rst` (master, the 2.0 line) | V |
| casync | `sv:web/lic-systemd_casync_main_README.md`, feeds | V |
| AT Protocol repository, data model, sync | `sv:web/atproto-repository.txt` (atproto.com/specs/repository) and siblings | V |
| Ink & Switch Patchwork notebook | `sv:web/pw-vc-index.txt`, `pw-vc-01.txt` to `pw-vc-11.txt` | V |
| Keyhive causal encryption, pre-alpha status | `sv:web/keyhive-causal.md`, `keyhive-README.md` | V |
| Yjs GC, snapshots, versions | `sv:web/yjs-README.md`, `sv:web/yjs-npm.json`, `sv:gh/yjs__yjs.*` | V |
| Automerge, Loro, yrs, fastcdc, Xet, atrium-repo, merkle-search-tree, jj-core APIs | Crate sources in `sv:exp/cargo-home/registry/src/…` (versions as in section 7) | V |
| Crate versions, dates, licences | `sv:crates/*.sparse` (index.crates.io) and `*.Cargo.toml` (static.crates.io) | V |
| Project activity | `sv:gh/*.atom` (GitHub release, tag and commit feeds) | V |
| JMAP Object History -04, FileNode -22 | `rfc/draft-ietf-jmap-object-history-04.txt`, `rfc/draft-ietf-jmap-filenode-22.txt`; datatracker metadata in `sv:dl/` | V |
| Google Docs version history | https://support.google.com/docs/answer/190843 | V |
| Google Drive file versions | https://support.google.com/drive/answer/2409045 | V |
| Dropbox version history and Rewind | https://help.dropbox.com/delete-restore/version-history-overview, https://help.dropbox.com/delete-restore/rewind | V |
| Figma branching | https://help.figma.com/hc/en-us/articles/360063144053-Guide-to-branching | V |
| Notion page history | https://www.notion.com/help/duplicate-delete-and-restore-content | V |
| Proton Drive version history | https://proton.me/support/version-history | V |
| Nextcloud versions and trash | `inspiration.md` 4.2.6 (Nextcloud admin manual) | V (by sibling) |
| PostgreSQL 18/19 temporal features | Web search: neon.com, postgresql.org release-note pages, tapoueh.org | S, conflicting |
| Notion trash retention default | Web search summary of notion.com help pages | S |
| Word track changes and compare; git internals beyond the man pages; git-annex; Willow internals; CDC attack paper | — | R |
| Measurements | Appendix A | M |

---

## Appendix A. Experiments

All under `sv:exp/`. Machine: Apple M4 Max, 16 cores, 64 GB; rustc 1.100.0 (stable); git 2.56.0. Cargo ran
with its own `CARGO_HOME` and target directories inside `sv:exp/`; nothing outside the scratch directory was
touched. The dedup, speed and wasm runs were set up by the previous agent on this brief today; I re-read their
scripts and raw outputs, and ran A.4 and A.5 myself.

### A.1 Deduplication between versions

- Data: `sv:exp/mkdata.py` (seeded, deterministic): ZIP files shaped like `.docx` (deflated
  `word/document.xml`, styles, optional incompressible media) and like a `.pptx` with 60 media files, with one
  paragraph or one slide's text replaced; a 64 MiB random buffer with append, insert, prepend, in-place and
  delete edits; a 2.2 MB Markdown-like text with one paragraph replaced.
- Program: `sv:exp/dedupbench/src/main.rs` (`fastcdc` 5.0.0 `v2020::FastCDC`, `blake3` 1.8.7): chunk both
  versions, count the bytes of version-2 chunks whose hash is not among version-1 chunks.
- Raw output: `sv:exp/dedup-results.txt`; table in 2.3.

### A.2 Chunking and hashing speed

`dedupbench speed`: 1 GiB pseudo-random buffer in memory, one thread. Raw output `sv:exp/speed-results.txt`:
FastCDC cut-only 3.01 to 3.03 GiB/s for all three profiles; BLAKE3 2.20 GiB/s and SHA-256 (`sha2` 0.11)
2.49 GiB/s over the whole buffer; cut plus BLAKE3 per chunk 1.20 to 2.14 GiB/s (the fixed-size case needs no
cutting); SHA-256 per chunk, with cuts already computed, 2.40 to 2.67 GiB/s.

### A.3 wasm32 compile checks

`sv:exp/gen.py` writes one empty crate per candidate under `sv:exp/wasmcheck/<name>/` with the exact version
pinned (`=x.y.z`) and the three `getrandom` generations' browser features; `sv:exp/run.sh` runs
`cargo +stable check --target wasm32-unknown-unknown` with `RUSTFLAGS='--cfg getrandom_backend="wasm_js"'`.
Results (`sv:exp/results.txt`): pass for `blake3`, `fastcdc`, `cid`, `multihash`, `ipld-core`,
`serde_ipld_dagcbor`, `serde_ipld_dagjson`, `iroh-car`, `rs-car`, `similar`, `imara-diff`, `loro`,
`automerge`, `yrs`, `gix-object`, `gix-hash`, `gix-pack` (with `wasm`), `gix-diff`, `gix-merge`, `gix-odb`,
`skip_ratchet`, `atrium-repo`, `merkle-search-tree`, `prollytree` (no default features), `bao-tree` (no default
features), `iroh-blobs` (no default features), `xet-core-structures`, `xet-data`, `gearhash`,
`diamond-types`, `fast_rsync`, `zstd`, and `jj-core` (log `sv:exp/logs/jj-core.log`). Fail: `gix` (`gix-sec`
uses Unix uids), `git2` (libgit2 C needs `time.h`), `wnfs` (dependency resolution: `core2 ^0.4` yanked),
`rsky-repo` (`mio`), `jacquard-repo` (`tokio` features not supported on wasm). Logs in `sv:exp/logs/`.

### A.4 Merkle search tree write amplification

- Program: `sv:exp/mstbench/src/main.rs`, `atrium-repo` 0.2.0 `mst::Tree` over a counting in-memory block
  store; keys `app.kin.email/<13-character sortable id>`; each record a 13-byte DAG-CBOR map; the store is
  compacted to live blocks every 100,000 inserts; then 1,000 updates of pseudo-random records, counting the
  blocks and bytes written. Built offline from the local cache (`cargo build --release --offline`).
- Raw output: `sv:exp/mstbench/results.txt` (run time 60 s for all three sizes):

```
records=   10000 depth=Some(7)  live_blocks=12650   live_bytes=911962   | per flag change: blocks=8.66  bytes=3299
records=  100000 depth=Some(7)  live_blocks=126648  live_bytes=9199241  | per flag change: blocks=8.65  bytes=5061
records= 1000000 depth=Some(13) live_blocks=1266712 live_bytes=93187305 | per flag change: blocks=14.65 bytes=5918
```

- Cross-check: `sv:exp/mstbench/levels.py` recomputes each key's layer (leading zero 2-bit groups of SHA-256,
  as the AT Protocol spec defines) in Python: the maximum layers are 7, 7 and 13, and the 1M key set has
  exactly one key at layer 13, which explains the longer paths in that run.

### A.5 Git packfile deltas

- Program: `sv:exp/gitexp/run.sh`: for each version pair, `git init --bare`, `git hash-object -w` both files,
  `git pack-objects --window=10 --depth=50`, then `git verify-pack -v` for each object's stored size and delta
  depth. No commits, so no author identity; `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1` keep any
  user configuration out.
- Raw output: `sv:exp/gitexp/results.txt`:

```
docx12    v1=16163793 v2=16163809 pack=16261031 | v2 whole (16160385 packed), v1 delta 108267 (100614 packed)
pptx80    v1=87184266 v2=87184388 pack=87293630 | v2 whole, v1 delta 104803 (93159 packed)
md2       v1=2272086  v2=2271981  pack=1038334  | v1 whole (1037650 packed), v2 delta 887 (652 packed)
insert64  v1=67108864 v2=67113864 pack=67136157 | v2 whole, v1 delta 4678
prepend64 v1=67108864 v2=67108865 pack=67131089 | v2 whole, v1 delta 3844
docx300k  v1=175129   v2=175263   pack=335237   | both whole, no delta
```

(The table in 1.1 divides the delta by the larger version's size; which object git keeps whole depends on its
size ordering.)
