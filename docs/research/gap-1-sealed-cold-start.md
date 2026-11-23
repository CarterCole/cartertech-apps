# Sealed-mailbox cold start, search and sanitizer cost in the browser

Follow-up research 4.1 of `critique.md`, run on 2026-11-22. Measuring, not designing.

Everything was built and run inside `research/scratch-gap-1-sealed-cold-start/` (the rules block of the task named that
folder and this report path, so the task text's `scratch-coldstart/REPORT.md` was not created). Nothing under
`/Users/carter/Code` was touched. Network access went only to crates.io (crate downloads and its JSON API, with the
generic User-Agent `dependency-version-check/0.1` and nothing identifying in any request); no npm package was needed and
no corpus was downloaded: every message is generated locally.

Tags on numbers and claims: **[M]** measured here; **[E]** estimated, by arithmetic on measured numbers with the method
stated; **[V]** verified here in a primary source (a report section, a crate's source, crates.io); **[A]** an assumption.

---

## 0. The short version

Desktop numbers are Google Chrome 158.0.8127.37 headless on an Apple M4 Max (macOS 27.2.1), one dedicated module
worker, Rust compiled to `wasm32-unknown-unknown` at `opt-level=3`, SQLite 3.54.1 with FTS5 on OPFS (`opfs-sahpool`).
Mailbox mix: 80% personal mail (text median 4 KiB, 1 to 50 KiB) and 20% newsletters of 85 to 119 KB of HTML. Only
Chromium could be measured: Firefox is not installed here and Playwright's Firefox and WebKit builds are not obtainable
under this task's network rules (section 9).

| 100,000 messages, desktop | Header search works | Body search works | Local database |
|---|---:|---:|---:|
| CPU only (localhost, no network limit) | 13.5 s [M] | 78 s [M] | 774 MB with positions, 485 MB without [M] |
| 50 Mbit/s link | 20.8 s [M] (newest 10,000: 2.7 s) | 2.6 min [M] (newest 10,000: 35 s) | same |
| 10 Mbit/s link | 102 s [M] (newest 10,000: 13 s) | 13.1 min [M] (newest 10,000: 2.9 min) | same |
| Mid-range phone, 10 Mbit/s (4x slower CPU [A]) | about 100 s [E] | about 13 min [E] | same; header part alone about 140 MB [M] |

1. **Queries are not the problem.** Every date-ordered, capped query (sender, subject words, body words, a phrase, one
   box over headers and bodies) returns its first 50 hits in 0.04 to 0.53 ms (median) and at most 0.97 ms cold (p95 at
   most 1.5 ms), at 10,000, 100,000 and 250,000 messages alike [M]. The `ORDER BY rowid DESC LIMIT 50` shape over
   ids that sort by arrival time stops early, so latency does not grow with the mailbox.
2. **The cold start is the problem, and it is two different problems.** Header search is bounded by one HPKE open per
   message: 89 µs of the 134 µs each summary costs in WASM (66%), because every inbound message carries its own X25519
   envelope [M]. Body search is bounded by FTS5 inserts (420 to 590 µs per message, 80% of phase 2) and by the
   download: the parsed documents are 857 MB on the wire per 100,000 messages when they carry HTML, 587 MB when they
   carry only text [M].
3. **The local index is far bigger than `e2ee.md` §6.6 estimated.** FTS5 over bodies costs 77% of the indexed text with
   positions and 43% without (632 and 351 MB per 100,000 messages), not 10 to 20% [M]. The header cache is about
   1.4 KB per message (rows 914 B, header index 340 to 440 B), not the 300 B in `client.md` §3.5 [M]. Synced index
   segments are therefore hundreds of megabytes, not "tens of megabytes".
4. **Sanitizing a 100 KB newsletter costs 1.6 ms and 0.7 MB of heap** in the typed-tree prototype on html5ever and
   cssparser (3.5 ms at `opt-level="z"`); ammonia 4.2.5 costs about the same (1.5 ms, 0.6 MB) [M]. The sanitizer is
   not a budget risk for "open a cached message in 100 ms".
5. **Three cheap changes move the cold start most.** Add a symmetric ring wrap beside each inbound HPKE envelope after
   the first device opens it (2.6 to 4 µs to open instead of about 95 µs [M]; post-quantum X-Wing envelopes would cost
   202 µs and 1,183 bytes each [M]); put a text projection in the document instead of the HTML (31% fewer bytes, no HTML
   parsing while indexing [M]); and keep the Rust crypto crates at `opt-level=3` even if the bundle is built at `z`
   (`z` makes document decryption 3.8 times slower [M]).

What the evidence supports:

| Decision | Recommendation | Strongest alternative and why it loses |
|---|---|---|
| (a) From and Subject | **Sealed by default** (as `e2ee.md` D4) | Readable headers give instant server-side sender and subject search on a new device. They lose because the measured cost of sealing is a bounded, one-time, progressive wait per device (newest 10,000 searchable after 2.7 s, all 100,000 after 20.8 s, on a desktop at 50 Mbit/s; about 100 s on a phone at 10 Mbit/s), whose CPU part re-wrapping envelopes cuts by 2.7x, while readable headers put every correspondent and subject in the database for ever |
| (b) Synced sealed index segments | **Not in the first release**; reserve the `index` part and the format now, ship text-only documents instead | Segments in v1 make second devices faster. They lose for v1 because a body segment for 100,000 messages is about 250 MB compressed (351 MB raw) [M, E], only about 2.3 times less than text-only documents, so a desktop gets body search about 50 s sooner; the larger gain (minutes) is on phones, which (c) keeps off full body indexing anyway, and it costs a new derived sealed object type with its own versioning, merging and planting risks |
| (c) Header-only index on phones | **Yes, by default**, with bodies indexed for a recent window and full indexing as an opt-in on Wi-Fi and power | A full body index on phones gives search parity. It loses on storage (485 to 774 MB per 100,000 messages against a 150 MB mobile body budget), data (587 to 857 MB per 100,000) and time (about 13 minutes at 10 Mbit/s) |
| (d) M1 criterion "search on a 100,000-message mailbox" | Split it: **query p95 ≤ 50 ms** in the engine on the reference phone (≤ 10 ms on a desktop) for each operator, plus **cold-start targets** per device class and link (section 7.4) | A single "response time" number. It loses because query time is already 100 times under any sensible target while the cold start, which users will notice, would go unmeasured |

---

## 1. What was built

All paths below are relative to `research/scratch-gap-1-sealed-cold-start/`.

| Piece | Where | What it does |
|---|---|---|
| `kins-lite` | `crates/kins-lite/` | The sealed object format of `e2ee.md` §5: 104-byte header (§5.3), `ek, ck = HKDF-SHA-256(K, salt24, PREFIX ‖ "object" ‖ 0 ‖ u16(suite) ‖ header[0..48], 64)` with the commitment checked in constant time before decrypting (§5.2), XChaCha20-Poly1305 (suite `0x0001`), the small kind padded to `256·4^k` and the stream kind with 64 KiB chunks and Padmé padding (§5.3), part keys `K_part = HKDF(CEK, "", PREFIX ‖ "part" ‖ 0 ‖ lp(part))` (§5.4), the 95-byte HPKE key envelope (base mode, DHKEM(X25519, HKDF-SHA256), ChaCha20Poly1305, through the `hpke` crate that `e2ee.md` §3.2 picks) and the 107-byte symmetric wrap (§5.5). Schemas `kin-sum` and `kin-doc` as storage.md §4.6's CDDL, DAG-CBOR through `serde_ipld_dagcbor`. Unit tests: round trips, tamper and wrong-key failures, the 1,144-byte sealed summary storage.md reports |
| Corpus generator | `crates/gen/` | Deterministic synthetic mailbox (section 2), sealed exactly as ingest would (`e2ee.md` §6.1 steps 8-9): one random CEK per message, the CEK HPKE-sealed to the epoch inbound key, `sum` as a small object, `doc` as DAG-CBOR → zstd level 3 → stream object. Writes JMAP-shaped pages: `Email/get` with the inline `sealed` property of `e2ee.md` §7.4 (base64url envelope and summary, 1,000 messages a page) and `Blob/get` with `data:asBase64` documents (250 a page), gzip-compressed as a server would send them. Also a native index builder and native stage timings for comparison |
| Engine worker | `crates/worker/`, `web/bench-worker.js` | A dedicated module worker. Phase 1, newest first: parse the page, open each envelope (HPKE), open the summary, decode it, write the `email` row and the header FTS5 row. Phase 2, newest first: open each document, zstd-decompress, decode, take `bodyText` or extract text from `bodyHtml` with the html5ever tokenizer, write the body FTS5 row. Four page fetches in flight while the worker computes. Every stage runs over a whole page before the next starts, so each stage is timed with two clock reads per page. A counting allocator measures the WASM heap, including SQLite's and zstd's allocations, which go through Rust's allocator [V `sqlite-wasm-rs` `src/shim.rs`, `zstd-sys` `src/wasm_shim.rs`] |
| Sanitizer | `crates/sanitizer/`, `crates/san-worker/`, `web/san-worker.js` | A cost prototype of `tracking.md` §4.4's `kin-sanitizer`: html5ever parse (scripting off) into `markup5ever_rcdom`, a walk into a typed arena tree whose tags come from tracking.md's fixed table, typed attributes, every style attribute and `<style>` block tokenised by cssparser into typed declarations and rules, every URL parsed by `url` into side tables, a text projection, and the flat opcode stream for the frame. ammonia 4.2.5 with a mail configuration as a comparison. Not a security implementation |
| Server | `server/server.mjs` | Node static server; corpus pages served gzip-encoded through one token bucket per server, so the limit applies to bytes on the wire; 40 ms before the first byte of each response on limited links |
| Driver | `driver/run.mjs` | Raw DevTools protocol from Node 25 (no npm packages): fresh Chrome profile inside the scratch folder, background networking off, RSS of every Chrome process sampled every 400 ms |

Schema of the local database (the worker's `open_db`): `email(id INTEGER PRIMARY KEY, thread_id, mailbox,
flags, size, sent_at, sender, recipients, subject, attachments, preview)` with an index on `(mailbox, id DESC)`;
`hdr_fts` an external-content FTS5 table over `sender, recipients, subject, attachments` (`unicode61
remove_diacritics 2`, `prefix='2 3'`); `body_fts` a contentless FTS5 table with `contentless_delete=1` over `body`.
"With positions" means `detail=full` on both; "without positions" means `detail=column` on the header index (column
filters such as `from:` still work) and `detail=none` on the body index. The email id is `receivedAt` in microseconds,
as `storage.md` §7.1 proposes, and is the rowid, so rowid order is date order. Pragmas: `journal_mode=TRUNCATE`,
`synchronous=NORMAL`, `cache_size=-8192` (8 MiB, the cap in `client.md` §4), page size 8,192 (the `sqlite-wasm-rs`
default [V `build.rs`]); 10,000 messages per transaction.

Versions [V crates.io API, `crates/Cargo.lock`]: rustc 1.100.0 (2026-11-09); wasm-bindgen 0.2.130 (its CLI was built
from crates.io into `tools-bin/`, which removes the 0.2.127 constraint of `client.md` §1.5, so the newest SQLite stack
resolves); rusqlite 0.43.0, sqlite-wasm-rs 0.6.3 (SQLite 3.54.1 [V `sqlite3.h`]), sqlite-wasm-vfs 0.3.0, rsqlite-vfs
0.2.0; hpke 0.15.1, chacha20poly1305 0.11.0, hkdf 0.13.0, sha2 0.11.1, x25519-dalek 3.0.0, curve25519-dalek 5.0.0;
serde_ipld_dagcbor 0.7.0, ipld-core 0.4.3, serde_json 1.0.154, base64 0.23.1; zstd 0.14.4 over zstd-sys 2.1.3 (zstd
1.5.7, C, compiled with Homebrew LLVM 22 for wasm32), ruzstd 0.9.1; html5ever 0.40.1, markup5ever_rcdom
0.40.1+unofficial, cssparser 0.38.0, url 2.5.9, ammonia 4.2.5. Browser: Google Chrome 158.0.8127.37, headless, page
served with COOP and COEP so that `performance.now()` has fine resolution.

Deviations from the reports, on purpose:

- **The document carries the bodies.** `e2ee.md` §6.1 step 8 says `doc` holds "text and HTML bodies" and §6.6 indexes
  bodies from it; `storage.md` §4.6's CDDL has no body field and serves `bodyValues` by range reads of `raw`. The two
  reports disagree on something that sets the size of every cold start. The benchmark follows `e2ee.md` with two
  extension keys the CDDL allows (`bodyText`, `bodyHtml`), and measures two variants: **docs-full** (decoded text and
  HTML bodies, as received; HTML-only newsletters must be turned into text by the client) and **docs-text** (only text:
  the text/plain part, or the ingest-time text projection that `tracking.md` §4.4's `Rendered.text` already computes).
- Object ids are derived from the email id (the benchmark needs a deterministic id the client can recompute for the
  HPKE `info`); padding of the small kind is `value ‖ 0x80 ‖ zeros` [A] (pvlt's exact framing was not available).
  Neither changes the cost.
- Transport is JMAP-shaped JSON with base64 inside, compressed with gzip, as `e2ee.md` §7.4 implies. JSON parsing and
  base64 decoding cost 1.5 µs per summary and 4.8 µs per document in WASM [M], and gzip brings the wire size within 2%
  of the sealed bytes (1,264 B on the wire per summary for 1,239 B of envelope and summary; 8,553 B per document for
  8,455 B sealed) [M]. A binary endpoint would save server CPU, not client time.

---

## 2. The synthetic mailbox

Generated by `gen corpus corpus/c250k 250000 1` in 17 s on 14 threads [M]; the 10,000 and 100,000 runs use the
newest messages of the same corpus. Ten years of mail, one message every 21 minutes on average.

| Per message | Personal (80.1%) | Newsletter (19.9%) | All |
|---|---:|---:|---:|
| Indexed text (text body or projection) | 6,313 B, 1,056 words | 15,942 B, 2,737 words | 8,232 B, 1,391 words |
| HTML body | half of them, simple, 3.4 KB average | 85-119 KB table layout; inline style attributes are 39% of the bytes; a 4-6 KB `<style>` block with media queries; 60 remote images and 133 tracking links (medians); half also carry a text/plain part | 23 KB average |
| Sealed summary (DAG-CBOR 509 B, padded to 1 KiB) | 1,144 B | 1,144 B | 1,144 B |
| HPKE key envelope | 95 B | 95 B | 95 B |
| docs-full: DAG-CBOR → zstd-3 → sealed | 11.9 KB → 4.7 KB → 5.0 KB | 113 KB → 21.8 KB → 22.4 KB | 32.1 KB → 8.1 KB → 8.5 KB |
| docs-text: DAG-CBOR → zstd-3 → sealed | 8.5 KB → 4.6 KB → 4.8 KB | 18.2 KB → 9.3 KB → 9.7 KB | 10.4 KB → 5.5 KB → 5.8 KB |
| On the wire (gzip JSON): summaries / docs-full / docs-text | | | 1,264 B / 8,553 B / 5,864 B |

All numbers in the table are [M] from `corpus/c250k/meta.json`. For 100,000 messages that is 126 MB of summaries,
857 MB of docs-full and 587 MB of docs-text on the wire [M].

Text is drawn from a vocabulary of 588 hand-written common English and office words followed by 80,000
pronounceable pseudo-words with a Zipf law (s = 1.1), plus numbers, names, order references and quoted replies.
**Calibration** (`tools/calibrate.py`, [M]): 300 synthetic bodies against 300 windows of the same sizes cut from the
English prose of six research reports in this folder's parent: zstd-3 ratio 0.544 against 0.527; 171 against 169
tokens per KiB; 0.53 against 0.51 distinct tokens per token. The synthetic text is as compressible and as varied as
real technical prose. Real personal mail is probably more repetitive (greetings, signatures, quoted history), so real
indexes and documents are probably somewhat smaller than measured here [A]; how much smaller is not known without a
real corpus.

Planted terms with known counts make every query checkable. At 10,000, 100,000 and 250,000 messages: `project` in
2,382 / 23,617 / 59,035 bodies, `harbor` in 42 / 405 / 1,007, `xylophonic` in 0 / 5 / 21, the phrase "quarterly
budget review" in 27 / 242 / 634 and all three words in 201 / 1,844 / 4,648; sender `shopnow` 558 / 5,659 / 13,953,
`zelenko` 5 / 35 / 101; subject `invoice` 184 / 1,842 / 4,715 [M, `corpus/c250k/truth/`]. All 92 FTS5 counts that have
a truth value (header and body queries in every CPU-bound run that counted) matched it exactly [M].

---

## 3. Cold start

"Header search works" is the end of phase 1: every summary opened and indexed. "Body search works" is the end of
phase 2: every document opened and indexed. Both are measured from the moment the worker starts (WASM instantiation,
VFS install and database open included, 80 to 110 ms [M]). Times for the newest N messages come from marks the worker
records as it passes them.

### 3.1 CPU-bound: no network limit

Localhost, no limit, one run at a time [M]. This isolates the browser's work; the next section adds the network.

| Run | Messages | FTS5 detail | Header search ready s | Body search ready s | Newest 10k bodies s | DB MB | OPFS MB | Heap peak MB | WASM memory MB | Renderer RSS max MB |
|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| u-10k-pos | 10,000 | full/full | 1.38 | 6.8 | 6.8 | 81.5 | 85.7 | 34.0 | 35.7 | 276 |
| u-10k-nopos | 10,000 | column/none | 1.37 | 6.3 | 6.3 | 53.9 | 56.2 | 34.0 | 35.7 | 278 |
| u-100k-pos | 100,000 | full/full | 13.52 | 77.6 | 19.0 | 773.8 | 788.1 | 39.7 | 43.4 | 346 |
| u-100k-nopos | 100,000 | column/none | 13.28 | 68.9 | 18.2 | 484.8 | 973.4 | 39.7 | 41.4 | 2,732 (incl. segment copy) |
| u-250k-pos | 250,000 | full/full | 34.42 | 213.5 | 39.9 | 1,937.5 | 1,955.6 | 57.0 | 59.2 | 418 |
| u-250k-nopos | 250,000 | column/none | 33.71 | 181.8 | 38.7 | 1,194.1 | 1,198.7 | 56.9 | 59.2 | 390 |
| u-100k-pos-text | 100,000 | full/full | 13.77 | 70.8 | 18.5 | 773.5 | 773.5 | 23.8 | 29.0 | 294 |
| u-100k-nopos-text | 100,000 | column/none | 13.60 | 61.1 | 17.7 | 484.6 | 484.7 | 23.8 | 29.0 | 282 |
| u-100k-hdronly | 100,000 | full/full | 13.70 | – | – | 141.4 | 141.4 | 22.4 | 26.8 | 230 |
| u-250k-hdronly | 250,000 | full/full | 34.32 | – | – | 354.7 | 354.7 | 46.6 | 59.2 | 277 |
| u-100k-pos-z | 100,000 | full/full | 18.96 | 99.8 | 26.1 | 773.8 | 773.9 | 39.7 | 43.4 | 329 |
| u-100k-pos-ruzstd | 100,000 | full/full | 13.73 | 84.6 | 19.8 | 773.8 | 773.9 | 43.3 | 46.9 | 352 |

All [M]. Run tags are the result files in `results/`; `-text` runs use docs-text, `-hdronly` runs stop after phase 1.

Readings:

- Header search scales linearly at about 134 µs per message: 13.5 s for 100,000 and 34 s for 250,000 [M]. The newest
  10,000 are searchable after 1.4 s in every `opt-level=3` run [M].
- Body search costs 3.8 to 5.2 times as much as header search per message, and the per-message cost grows with the
  index (FTS5 insert 422 µs at 10,000, 523 at 100,000, 598 at 250,000, with positions) because FTS5 merges more and
  bigger segments [M]: 78 s for 100,000 and 213 s for 250,000 with positions [M].
- Dropping positions saves 7 to 15% of the body-indexing time (more as the index grows) and 34 to 38% of the database
  [M]. Text-only documents save another 9 to 11% of the time and 40% of the worker heap [M].
- `opt-level="z"` (the size setting `client.md` ships) is 40% slower in phase 1 and 29% slower overall [M]
  (`u-100k-pos-z`: 19.0 s and 99.8 s).

### 3.2 Where the time goes

Microseconds per message, sum of the stage timers divided by the message count [M]. P1 is phase 1 (summaries), P2 is
phase 2 (documents). "P2 text prep" is almost entirely html5ever text extraction of HTML-only newsletters (10% of the
messages, 0.65 ms each [M]); "FTS5 insert" includes SQLite's own tokenising and every page written to OPFS.

| Run | P1 JSON+b64 | P1 HPKE open | P1 decrypt | P1 DAG-CBOR | P1 prep | P1 SQL insert+commit | P1 wall | P2 JSON+b64 | P2 decrypt | P2 zstd | P2 DAG-CBOR | P2 text prep (HTML) | P2 FTS5 insert+commit | P2 wall |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| u-10k-pos | 1.7 | 89.2 | 5.4 | 0.6 | 0.2 | 30.4 | 128.9 | 4.7 | 18.5 | 19.5 | 3.7 | 64.7 | 422.2 | 540.5 |
| u-10k-nopos | 1.6 | 89.2 | 5.5 | 0.6 | 0.2 | 29.5 | 128.2 | 4.7 | 18.5 | 19.9 | 3.7 | 64.4 | 371.8 | 490.0 |
| u-100k-pos | 1.5 | 89.3 | 5.3 | 0.6 | 0.2 | 36.3 | 134.3 | 4.8 | 18.6 | 19.1 | 3.6 | 66.9 | 523.2 | 641.0 |
| u-100k-nopos | 1.5 | 89.1 | 5.4 | 0.6 | 0.2 | 34.1 | 131.9 | 4.8 | 18.7 | 19.4 | 3.6 | 67.5 | 436.8 | 555.8 |
| u-250k-pos | 1.5 | 90.7 | 5.5 | 0.6 | 0.2 | 37.8 | 137.4 | 4.8 | 18.6 | 19.5 | 3.6 | 66.7 | 597.9 | 716.2 |
| u-250k-nopos | 1.5 | 90.2 | 5.4 | 0.6 | 0.2 | 35.5 | 134.5 | 4.8 | 18.9 | 19.6 | 3.6 | 66.8 | 473.7 | 592.3 |
| u-100k-pos-text | 1.5 | 90.6 | 5.4 | 0.6 | 0.2 | 37.2 | 136.7 | 3.4 | 14.0 | 15.0 | 2.4 | 0.4 | 531.9 | 570.4 |
| u-100k-nopos-text | 1.5 | 91.0 | 5.5 | 0.6 | 0.2 | 35.0 | 134.9 | 3.4 | 14.1 | 13.9 | 2.4 | 0.3 | 437.7 | 475.1 |
| u-100k-pos-z | 3.7 | 130.2 | 13.7 | 1.9 | 0.3 | 37.7 | 188.6 | 14.4 | 71.5 | 21.8 | 8.2 | 158.1 | 529.7 | 808.8 |
| u-100k-pos-ruzstd | 1.5 | 90.5 | 5.4 | 0.6 | 0.2 | 37.0 | 136.3 | 4.8 | 18.7 | 79.1 | 3.8 | 67.6 | 529.4 | 708.5 |

All [M]. "Wall" is the phase's wall time per message (stages plus JavaScript glue and waits).

Native comparison, the same pipeline compiled for aarch64 and run on the same machine (`gen native`, `gen
native-index`, 10,000 messages): HPKE open 41.7 µs, summary open 2.0 µs, document open 9.2 µs, zstd 14.2 µs (ruzstd
64.1 µs), DAG-CBOR 2.9 µs, JSON and base64 3.5 µs per message [M]; at 100,000 messages, native FTS5 body inserts cost
396 µs with positions and 344 µs without, against 523 and 437 µs in WASM, and the native databases came out within
0.5% of the browser's (771.7 and 482.7 MB) [M]. WASM in Chrome costs 2.0 to 2.7 times native for the cryptography, 1.2
to 1.4 times for zstd, DAG-CBOR and JSON, and about 1.3 times for SQLite [M].

Tokenising inside the FTS5 insert: a unicode61-shaped Rust tokeniser pass over the same text (split on
non-alphanumerics, fold case) costs 49 µs per message against 542 µs for the FTS5 insert in the same run
(`u-100k-pos-probe`) [M], so tokenising is about a tenth of the insert; the rest is building and merging FTS5 segments
and writing pages to OPFS.

### 3.3 With the link limited to 50 and 10 Mbit/s

Each limited run had its own server and token bucket; 40 ms before the first byte of every response; four page
requests in flight; corpus pages gzip-encoded [M]. Some limited runs ran at the same time as other runs on this
16-core machine; they are network-bound, so this does not change their result, and the CPU-bound runs of section 3.1
ran one at a time while at most two network-bound runs (each under 10% of one core) were active.

| Run | Link | Messages | Docs | Newest 10k headers s | Header search ready s | Newest 10k bodies s | Body search ready s | Wire MB | Wire time at link rate s | Worker waiting for network s |
|---|---|---:|---|---:|---:|---:|---:|---:|---:|---:|
| t50-10k-pos | 50 Mbit/s, 40 ms | 10,000 | docs-full | 2.6 | 2.6 | 16.5 | 16.5 | 98 | 16 | 10 |
| t50-100k-pos | 50 Mbit/s, 40 ms | 100,000 | docs-full | 2.7 | 20.8 | 35.2 | 158.2 | 983 | 157 | 79 |
| t50-250k-pos | 50 Mbit/s, 40 ms | 250,000 | docs-full | 2.7 | 51.1 | 65.5 | 396.9 | 2,454 | 393 | 180 |
| t50-100k-text | 50 Mbit/s, 40 ms | 100,000 | docs-text | 2.7 | 20.8 | 30.8 | 116.2 | 714 | 114 | 45 |
| t10-10k-pos | 10 Mbit/s, 40 ms | 10,000 | docs-full | 10.7 | 10.7 | 79.1 | 79.1 | 98 | 78 | 72 |
| t10-100k-pos | 10 Mbit/s, 40 ms | 100,000 | docs-full | 12.8 | 101.9 | 171.3 | 787.3 | 983 | 787 | 708 |
| t10-250k-pos | 10 Mbit/s, 40 ms | 250,000 | docs-full | 12.8 | 253.5 | 322.9 | 1,964.5 | 2,454 | 1,964 | 1,749 |
| t10-100k-text | 10 Mbit/s, 40 ms | 100,000 | docs-text | 12.7 | 101.8 | 149.5 | 571.7 | 714 | 571 | 501 |

All [M]. "Wire MB" is what the server sent (gzip bytes); "wire time" is that divided by the link rate.

Readings:

- Both phases are network-bound at both rates on this desktop: the worker spent 86% of phase 1 and 90% of phase 2
  waiting for pages at 10 Mbit/s (88 of 101 s and 620 of 685 s), and 34% and 52% at 50 Mbit/s (7.1 of 20.6 s and 71
  of 137 s) [M]. Total time is within 1% of wire bytes divided by link rate at 100,000 messages and within 5% at
  10,000 [M]: the pipeline keeps the link busy, which is the rule section 6 uses for phones.
- At 50 Mbit/s a desktop has header search over 100,000 messages after 20.8 s (the newest 10,000 after 2.7 s) and
  body search after 2.6 minutes (the newest 10,000 after 35 s) [M]; at 10 Mbit/s after 102 s and 13.1 minutes [M].
  Text-only documents bring body search to 1.9 minutes at 50 Mbit/s and 9.5 minutes at 10 Mbit/s [M].
- At 250,000 messages: header search after 51 s and body search after 6.6 minutes at 50 Mbit/s; after 4.2 minutes and
  33 minutes at 10 Mbit/s [M]. Memory stayed flat through the 33-minute run (heap peak 57 MB, renderer RSS at most
  358 MB) [M].

### 3.4 Local storage

Bytes per message in the local database (`dbstat`) at 100,000 messages; 10,000 and 250,000 are within 8% [M]:

| Part | With positions | Without positions | Notes |
|---|---:|---:|---|
| `email` rows | 914 B | 914 B | sender, first recipients, subject, 256-character preview, attachment names, ids, flags |
| Header index (`hdr_fts`, `prefix='2 3'`) | 436 B | 341 B | `detail=full` against `detail=column` |
| Other header objects | 63 B | 63 B | `(mailbox, id)` index, docsize |
| **Header part, total** | **1,413 B** | **1,318 B** | 141 MB per 100,000 messages |
| Body index (`body_fts`) | 6,315 B | 3,506 B | 77% and 43% of the 8,242 B of indexed text |
| **Whole database** | **7.7 KB** | **4.8 KB** | 774 and 485 MB per 100,000; 1.94 and 1.19 GB per 250,000 |

OPFS held 1 to 5% more than the database pages (pool file headers and the journal's slot) [M]. FTS5's `optimize`
command (`INSERT INTO body_fts(body_fts) VALUES('optimize')`) took 5.2 s at 100,000 and 11.7 s at 250,000 with
positions, did not shrink the file, and made warm queries 1.3 to 3 times faster [M]; it is not needed for correctness.

Against the estimates in the other reports: `e2ee.md` §6.6 expected an index without positions of 10 to 20% of the
text (30 to 60 MB per 100,000 messages); measured, 43% (351 MB) [M]. `client.md` §3.5 expected about 300 B per message
for metadata and index (30 MB per 100,000); measured 1.4 KB for the header part alone [M], because realistic summaries
are bigger than `client.md` §1.6's 150-byte test rows.

### 3.5 Memory

| Run | WASM heap peak (counting allocator) | WASM linear memory | Tab renderer RSS peak |
|---|---:|---:|---:|
| 10,000, docs-full | 34 MB | 36 MB | 276 MB |
| 100,000, docs-full | 40 MB | 43 MB | 346 MB |
| 250,000, docs-full | 57 MB | 59 MB | 418 MB |
| 100,000, docs-text | 24 MB | 29 MB | 294 MB |
| 100,000, headers only | 22 MB | 27 MB | 230 MB |

All [M]. The heap holds the 8 MiB SQLite page cache, FTS5's pending terms, one page of decoded documents (a docs-full
page decodes to about 8 MB of DAG-CBOR) and the content keys kept between the phases (40 bytes plus map overhead per
message, about 14 MB at 250,000). RSS is the whole renderer process of the tab (page, worker, V8 heaps, compiled WASM),
sampled every 400 ms; the 100,000-message run without positions peaked at 2.7 GB only because the segment experiment of
section 3.7 held four copies of a 487 MB database in memory.

### 3.6 Variants

| Variant at 100,000 messages, positions | Header search ready | Body search ready | Note |
|---|---:|---:|---|
| Baseline (`opt-level=3`, C zstd, docs-full) | 13.5 s | 77.6 s | [M] |
| `opt-level="z"` | 19.0 s | 99.8 s | [M]; engine bundle 586 against 776 KB brotli. Rust code slows down, C code (SQLite, zstd) does not: HPKE 130 against 90 µs, document decrypt 72 against 19 µs, HTML text extraction 157 against 67 µs per message; FTS5 insert unchanged |
| ruzstd 0.9.1 instead of C zstd | 13.7 s | 84.6 s | [M]; decompression 79 against 19 µs per document in WASM (native: 64 against 14 µs) |
| docs-text | 13.8 s | 70.8 s | [M]; 714 against 983 MB served |
| FTS5 `automerge=0` during the bulk load, then `optimize` | 12.8 s | 64.7 s, plus 5.0 s of `optimize` | [M]; FTS5 insert 397 against 523 µs per message; the file grows to 972 MB because merged-away segments leave free pages (`VACUUM` would reclaim them); queries before `optimize` stay under 1.7 ms cold |
| 10,000 messages per transaction against 1,000 | | −4% at 10,000 | [M] (`c10k-full-ce40` against `c10k-full-o3`) |
| FTS5 `hashsize` 8 MiB against the default 1 MiB | | no change at 10,000 | [M] (`c10k-full-hash8`) |

### 3.7 The per-message envelope, and what re-wrapping saves

Per-operation cost in the worker: ranges over seven runs of 200 to 2,000 iterations each (`microbench` in `test-t2k`,
`t2k-ce1`, `t2k-ce4`, `t2k-cpu4`, `u-10k-o3-micro`, `u-100k-pos-probe`, `u-2k-xwing-micro`); the tables column is
`u-10k-tables` [M]:

| Operation (WASM, Chrome 158) | µs, default build | µs, x25519 precomputed tables |
|---|---:|---:|
| HPKE open of the 95-byte envelope (`hpke` 0.15.1 `single_shot_open`) | 91.1 to 101.4 | 66.6 |
| of which X25519 Diffie-Hellman | 41.6 to 42.9 | 43.8 |
| of which X25519 base-point multiplication (recipient public key, recomputed per open) | 41.1 to 42.0 | 17.1 |
| Symmetric unwrap of the 107-byte wrap (§5.5) | 2.6 to 4.1 | 2.6 |
| Part key (one HKDF-SHA-256 expand) | 1.2 to 1.4 | 1.3 |
| Open a 1 KiB small object (key schedule, commitment check, XChaCha20-Poly1305) | 5.4 to 7.8 | 5.8 |
| Open a 60 KB stream object | 105 to 113 (about 550 MB/s) | 111 |
| HPKE open of a 1,183-byte X-Wing (ML-KEM-768 + X25519, KEM `0x647a`) envelope, the post-quantum suite `e2ee.md` §5.6 plans | 202 | not built |

So the 95-byte HPKE open is about 95 µs = X25519 Diffie-Hellman 43 µs + recomputing the recipient's public key 41 µs
+ HKDF and ChaCha20-Poly1305 about 10 µs [M]. Turning on `x25519-dalek`'s `precomputed-tables` feature (it is off
because `hpke` depends on it with `default-features = false` [V]) cuts the public-key step to 17 µs and the open to
67 µs; in a cold start at 10,000 messages the HPKE stage fell from 89 to 64 µs per message and phase 1 from 128 to
103 µs (−20%), for 27.5 KB more brotli in the bundle [M] (`u-10k-tables`). Caching the recipient's public key instead
(a decapsulation that takes it as input) would remove the step entirely, leaving about 53 µs [E]. Adding a symmetric
ring wrap after the first open (section 8) brings the step to 2.6 to 4 µs, and phase 1 to about 49 µs per message
[E from M]: 4.9 s instead of 13.4 s for 100,000 messages on this desktop.

**Post-quantum envelopes make this worse.** With X-Wing envelopes (`u-2k-xwing-micro`, the `hpke` crate's `XWing`
KEM), one open costs 202 µs [M] and each envelope is 1,183 bytes instead of 95 [M]; phase 1 would cost about 247 µs
per message (25 s per 100,000 messages on this desktop, about 100 s at k = 4) and the summary pages would grow from
1,264 to about 2,400 bytes per message on the wire (about 240 MB per 100,000) [E]. A symmetric ring wrap after the
first open removes both costs for every later device.

**Synced segment, measured once** (`u-100k-nopos`, the whole no-positions database of 100,000 messages): export
487 MB from the pool in 78 ms, seal it as one stream object with 1 MiB chunks in 0.97 s, open it in 0.87 s (560 MB/s
XChaCha20-Poly1305 in WASM), write it into the pool as a new database in 0.06 s, open it in 0.9 ms, and every query on
it returned the same results [M]. Compressed with zstd, the same database (built natively, 482.7 MB) is 349.7 MB at
level 3 (1.2 s to compress, 0.35 s to decompress natively) and 265.4 MB at level 19; with positions, 771.7 MB
compresses to 613.4 MB at level 3 [M].

### 3.8 Against `e2ee.md` §6.6's arithmetic

| `e2ee.md` §6.6 estimate for 100,000 messages | Measured here |
|---|---|
| Summaries about 100 MB sealed | 126 MB on the wire, including envelopes and JSON [M] |
| Documents 0.5 to 1 GB | 857 MB docs-full, 587 MB docs-text on the wire [M] |
| Index without positions 10 to 20% of text, 30 to 60 MB | 43% of the text: 351 MB body index, 485 MB whole database [M] |
| 1.5 to 3 minutes of transfer at 50 Mbit/s, plus decrypt and index time | 2.6 minutes (158 s) in total at 50 Mbit/s with docs-full, because indexing overlaps the transfer [M] |
| "more on a phone" | about 5 to 8 minutes on Wi-Fi at 50 Mbit/s, about 13 minutes at 10 Mbit/s [E] |
| Synced segments "tens of megabytes" | hundreds of megabytes (section 7.2) [M] |

---

## 4. Query latency

Each query is `SELECT rowid FROM <index> WHERE <index> MATCH ? ORDER BY rowid DESC LIMIT 50` (rowid = arrival time),
timed from JavaScript around the WASM call; "cold" is the first query after closing and reopening the database, then
15 warm repetitions [M]. `list-rows-subject` also joins the 50 `email` rows a list view needs. `all-fields` merges a
header cursor and a body cursor in date order and stops at 50. The no-positions phrase query is the AND of its words;
"cand." is how many candidates, newest first, must be checked to collect 50 true phrase matches, each needing its
document opened (the check here uses the generator's truth file in place of the document).

Cells: cold / median / p95 in ms, hits returned (of at most 50). All [M].

| Query | 10k-pos | 100k-pos | 250k-pos | 10k-nopos | 100k-nopos | 250k-nopos |
|---|---:|---:|---:|---:|---:|---:|
| sender-common | 0.18 / 0.04 / 0.12 (50 hits) | 0.21 / 0.04 / 0.06 (50 hits) | 0.29 / 0.05 / 0.08 (50 hits) | 0.17 / 0.04 / 0.05 (50 hits) | 0.27 / 0.04 / 0.07 (50 hits) | 0.28 / 0.06 / 0.08 (50 hits) |
| sender-rare | 0.04 / 0.03 / 0.04 (5 hits) | 0.06 / 0.04 / 0.17 (35 hits) | 0.07 / 0.04 / 0.06 (50 hits) | 0.05 / 0.03 / 0.04 (5 hits) | 0.06 / 0.04 / 0.05 (35 hits) | 0.07 / 0.04 / 0.04 (50 hits) |
| sender-prefix | 0.05 / 0.04 / 0.04 (13 hits) | 0.07 / 0.05 / 0.06 (50 hits) | 0.10 / 0.06 / 0.07 (50 hits) | 0.05 / 0.04 / 0.04 (13 hits) | 0.08 / 0.05 / 0.06 (50 hits) | 0.10 / 0.06 / 0.07 (50 hits) |
| subject-word | 0.05 / 0.04 / 0.04 (50 hits) | 0.07 / 0.04 / 0.05 (50 hits) | 0.10 / 0.06 / 0.06 (50 hits) | 0.06 / 0.04 / 0.04 (50 hits) | 0.06 / 0.04 / 0.05 (50 hits) | 0.09 / 0.04 / 0.06 (50 hits) |
| subject-two-words | 0.09 / 0.05 / 0.07 (40 hits) | 0.10 / 0.07 / 0.07 (50 hits) | 0.14 / 0.07 / 0.08 (50 hits) | 0.09 / 0.05 / 0.06 (40 hits) | 0.09 / 0.07 / 0.07 (50 hits) | 0.12 / 0.07 / 0.07 (50 hits) |
| list-rows-subject | 0.20 / 0.07 / 0.16 (50 hits) | 0.20 / 0.07 / 0.09 (50 hits) | 0.23 / 0.08 / 0.10 (50 hits) | 0.17 / 0.07 / 0.08 (50 hits) | 0.25 / 0.07 / 0.14 (50 hits) | 0.21 / 0.08 / 0.10 (50 hits) |
| body-common | 0.17 / 0.04 / 0.06 (50 hits) | 0.24 / 0.07 / 0.07 (50 hits) | 0.22 / 0.05 / 0.07 (50 hits) | 0.19 / 0.04 / 0.06 (50 hits) | 0.27 / 0.07 / 0.13 (50 hits) | 0.26 / 0.07 / 0.14 (50 hits) |
| body-mid | 0.10 / 0.04 / 0.04 (42 hits) | 0.10 / 0.05 / 0.06 (50 hits) | 0.10 / 0.04 / 0.05 (50 hits) | 0.07 / 0.04 / 0.06 (42 hits) | 0.12 / 0.04 / 0.07 (50 hits) | 0.14 / 0.05 / 0.06 (50 hits) |
| body-rare | 0.06 / 0.03 / 0.04 (0 hits) | 0.09 / 0.04 / 0.04 (5 hits) | 0.07 / 0.04 / 0.04 (21 hits) | 0.07 / 0.04 / 0.04 (0 hits) | 0.10 / 0.04 / 0.04 (5 hits) | 0.10 / 0.04 / 0.04 (21 hits) |
| body-two-words | 0.14 / 0.10 / 0.11 (12 hits) | 0.37 / 0.22 / 0.30 (50 hits) | 0.36 / 0.23 / 0.23 (50 hits) | 0.14 / 0.10 / 0.12 (12 hits) | 0.37 / 0.22 / 0.30 (50 hits) | 0.40 / 0.23 / 0.26 (50 hits) |
| body-prefix | 0.29 / 0.04 / 0.17 (42 hits) | 0.23 / 0.07 / 0.09 (50 hits) | 0.28 / 0.10 / 0.11 (50 hits) | 0.16 / 0.06 / 1.07 (42 hits) | 0.34 / 0.18 / 0.26 (50 hits) | 0.56 / 0.44 / 0.73 (50 hits) |
| body-phrase | 0.54 / 0.30 / 0.33 (27 hits) | 0.79 / 0.49 / 0.56 (50 hits) | 0.74 / 0.44 / 0.50 (50 hits) | n/a | n/a | n/a |
| body-phrase-no-positions | n/a | n/a | n/a | 0.43 / 0.28 / 0.36 (27 hits) | 0.81 / 0.52 / 0.55 (50 hits) | 0.97 / 0.53 / 0.69 (50 hits, 393 cand.) |
| all-fields-common | 0.23 / 0.06 / 0.10 (50 hits) | 0.24 / 0.07 / 0.10 (50 hits) | 0.27 / 0.07 / 0.09 (50 hits) | 0.21 / 0.06 / 0.07 (50 hits) | 0.27 / 0.07 / 0.08 (50 hits) | 0.30 / 0.09 / 0.10 (50 hits) |
| all-fields-rare | 0.08 / 0.05 / 1.45 (0 hits) | 0.07 / 0.06 / 0.06 (5 hits) | 0.08 / 0.06 / 0.06 (21 hits) | 0.06 / 0.04 / 0.06 (0 hits) | 0.07 / 0.06 / 0.22 (5 hits) | 0.10 / 0.06 / 0.08 (21 hits) |
| no-match | 0.07 / 0.03 / 0.04 (0 hits) | 0.07 / 0.04 / 0.04 (0 hits) | 0.07 / 0.04 / 0.04 (0 hits) | 0.07 / 0.04 / 0.05 (0 hits) | 0.08 / 0.04 / 0.04 (0 hits) | 0.09 / 0.04 / 0.09 (0 hits) |

Readings:

- No query, at any size, took more than 0.97 ms cold or 0.53 ms median; the highest warm p95 was 1.45 ms, single
  outliers among 15 repetitions [M]. Latency does not grow from 10,000 to 250,000 messages because the date-ordered
  scan stops after 50 hits; even the conjunction of a common and a rare word (`budget AND harbor`) stays at 0.22 ms.
- Header queries work identically after phase 1 alone (`queriesAfterSum` in every result file: 0.04 to 0.09 ms) [M].
- Without positions, the index part of a phrase query is as fast (0.52 ms), but finding 50 true matches means opening
  393 candidate documents at 100,000 and 250,000 messages (all 201 at 10,000) [M]. Opening one cached document costs
  about 45 µs in the worker [M, phase 2 stages], so about 18 ms if the documents are local; if they are not (the
  contentless index keeps no text), it means fetching about 3.3 MB, roughly 0.5 s at 50 Mbit/s [E].
- After FTS5's `optimize`, warm queries are 1.3 to 3 times faster [M]; it is optional.

---

## 5. Sanitizer throughput

200 generated newsletters, 87 to 119 KB, mean 104 KB, three passes each, in a dedicated module worker in Chrome 158
[M] (`results/san-san-amm.json`, `results/san-san-amm_z.json`). Peak heap is the counting allocator's high-water mark
during one call, above the heap before it.

| Engine, build | Median ms per newsletter | p95 ms | First call ms | Throughput | Peak heap per call | Bundle, brotli |
|---|---:|---:|---:|---:|---:|---:|
| Typed tree (html5ever + rcdom + cssparser + url), `opt-level=3` | 1.63 (parse 0.67, walk and CSS 0.45, opcode stream 0.35) | 1.86 | 14.2 | 64 MB/s | 0.70 MB (max 0.84) | 257 KB |
| Typed tree, `opt-level="z"` | 3.49 (parse 1.91, walk 0.99, stream 0.42) | 3.97 | 16.0 | 30 MB/s | 0.70 MB | 222 KB |
| ammonia 4.2.5, mail configuration, `opt-level=3` | 1.47 | 1.67 | 7.1 | 71 MB/s | 0.61 MB | 305 KB (both engines) |
| ammonia 4.2.5, `opt-level="z"` | 3.44 | 3.92 | 8.0 | 30 MB/s | 0.61 MB | 256 KB (both engines) |
| Text extraction only (html5ever tokenizer, no tree) | 0.76 (`z`: 1.93) | 0.88 | 2.3 | 137 MB/s | 0.13 MB | in the engine |

Natively on the same machine (`gen sanitize`, aarch64, same 200 files): typed tree 0.93 ms, ammonia 1.01 ms, text
extraction 0.48 ms per newsletter [M], so WASM costs 1.5 to 1.8 times native here.

Per newsletter the prototype produced 990 tree nodes, 60 remote references, 134 links, 60 CSS rules, a 16 KB text
projection and a 98 KB opcode stream, and kept 0.47 MB of heap for the result [M]. The WASM memory of the worker grew
from 1.5 to 2.8 MB during the first engine's 600 calls and not at all over the next 1,200 [M], so one worker can
sanitize many messages before `client.md` §4's 64 MB recycling threshold.

Readings:

- Building the typed tree is not "too large": it is within 11% of ammonia's time (equal at `opt-level="z"`) and needs
  15% more heap, so ammonia was not needed as a stand-in; it was measured beside it. The prototype parses into the
  reference-counted test DOM; `tracking.md`'s custom arena sink should be cheaper, so these numbers are an upper bound
  for that step [A].
- `opt-level="z"` doubles the cost (2.1x) for a 14% smaller bundle. For the sanitizer worker that is still 3.5 ms; for
  the engine (section 3.6) the trade is different.
- Against `client.md` §10.1's "open a cached message: click to body painted ≤ 100 ms", sanitizing takes 2 to 4% of the
  budget on this desktop and an estimated 7 to 21 ms on a phone 4 to 6 times slower [E].
- The bundle (222 KB brotli at `z` with url and cssparser) is inside `client.md`'s 250 KB sanitizer budget and close to
  `tracking.md` §5.1's estimate of about 220 KB gzip [V tracking.md]; measured gzip is 267 KB [M].

---

## 6. From this desktop to a phone

The phone could not be measured: Chrome's DevTools CPU throttling refuses worker targets ("Operation is only supported
for pages, not workers" [M], `results/t2k-cpu4.json`), throttling the page does not slow the worker (stage times
unchanged [M]), and SQLite on `opfs-sahpool` cannot run on a page's main thread (`client.md` §1.6-1.7). So phone
numbers here are the measured desktop CPU times multiplied by **k = 4 for a mid-range phone and k = 6 for a low-end
one [A]** (the factors `client.md` §1.4 already uses as phone proxies), combined with measured wire sizes. The
bandwidth-limited desktop runs (section 3.3) show that the pipeline keeps the link busy, so the time for a phase is
close to the larger of its CPU time and its wire time [M]; the estimates below use that rule [E].

| 100,000 messages | Desktop [M] | Phone, k = 4 [E] | Phone, k = 6 [E] |
|---|---:|---:|---:|
| Phase 1 CPU (headers) | 13.4 s | 54 s | 81 s |
| Phase 1 CPU with re-wrapped envelopes (section 3.7) | 4.9 s [E] | 20 s | 29 s |
| Phase 2 CPU, docs-full with positions | 64 s | 4.3 min | 6.4 min |
| Phase 2 CPU, docs-text with positions | 57 s | 3.8 min | 5.7 min |
| Phase 2 CPU, docs-text without positions | 47.5 s | 3.2 min | 4.8 min |
| Wire: summaries / docs-full / docs-text | 126 / 857 / 587 MB [M] | same | same |
| **Header search ready at 10 Mbit/s** | 102 s [M] | 101 s (network-bound) | 101 s |
| **Header search ready at 50 Mbit/s** | 20.8 s [M] | 54 s (CPU-bound; 20 s with re-wrapped envelopes) | 81 s (29 s) |
| **Body search ready at 10 Mbit/s, docs-full / docs-text (both with positions)** | 13.1 min / 9.5 min [M] | 13 min / 9.5 min | 13 min / 9.5 min |
| **Body search ready at 50 Mbit/s, docs-full / docs-text (both with positions)** | 2.6 min / 1.9 min [M] | 5.2 min / 4.7 min | 7.8 min / 7.1 min |
| Local database: header part / with body index (positions) / (none) | 141 / 774 / 485 MB [M] | same | same |

---

## 7. The four decisions

### 7.1 (a) Sealed From and Subject by default, or readable by default

**Recommendation: sealed by default, as `e2ee.md` D4 already proposes; keep `readableHeaders` as the explicit opt-in.**

Evidence. What sealing costs is phase 1 on each new device, and it is bounded, progressive and one-time:

- 134 µs of WASM per message on the desktop, so 100,000 messages take 13.5 s of CPU [M] and 250,000 take 34 s [M];
  the newest 1,000 are searchable after 0.23 s and the newest 10,000 after 1.4 s [M].
- On a link, the 126 MB of sealed summaries per 100,000 messages dominate: 102 s at 10 Mbit/s [M] (newest 10,000
  after 12.8 s [M]) and 20.8 s at 50 Mbit/s (newest 10,000 after 2.7 s) [M]. A phone at 10 Mbit/s is network-bound
  and lands at about the same 100 s [E].
- Two thirds of the CPU is the per-message HPKE open (section 3.7). Re-wrapping the inbound envelopes under the ring
  key after the first device opens them makes every later cold start's phase 1 about 2.7 times cheaper in CPU (134 →
  49 µs per message [E from M]), which keeps a phone CPU-bound phase 1 near 20 s for 100,000 messages on Wi-Fi [E].
- Readable headers would not remove the download: a sealed client still needs the summaries (preview, attachments,
  verdicts) for its list view and offline use, at 1.4 KB per message on disk [M]. What they remove is the wait before
  the *first* sender or subject search on a new device.

Strongest alternative: readable From, To, Cc and Subject by default (Proton's split, `e2ee.md` §2.1), giving instant
server-side sender and subject search on any device and server-side rules on stored mail. It loses because it buys
back seconds to a couple of minutes, once per device, at the price of putting every correspondent and every subject in
the database, its backups and any legal demand, for the life of the account; and the progressive order means the mail
a user searches most (recent) is searchable within seconds anyway.

Caveat: "one-time" assumes the local database survives. `client.md` §3.9 records that Safari deletes the
script-written storage of an origin after seven days of browser use without interaction, and that eviction is all or
nothing; in a Safari tab, a user who stays away for a week pays the cold start again. Whether installed web apps are
exempt is follow-up 4.2's question, and it matters more for this decision than any number here.

What would change this: if real mailboxes on the reference phone take far longer than the 100 s estimated here (a much
slower phone, or links well under 10 Mbit/s), or if Safari storage turns out to be lost routinely, offer a per-account
"readable sender and subject" choice at sign-up, still not a default.

### 7.2 (b) Synced sealed index segments in the first release, or later

**Recommendation: later. Reserve the `index` part name (`e2ee.md` §5.4 already lists it) and write the segment format
into the format spec, but ship v1 without segments, with text-only documents and a header-first, newest-first
cold start.**

Evidence:

- **Segments are big.** The body index for 100,000 messages is 351 MB without positions and 632 MB with them [M]; the
  whole local database is 485 MB without positions [M]. `e2ee.md` §6.6 assumed 10 to 20% of the text (30 to 60 MB);
  measured, it is 43% without positions and 77% with them, on synthetic text calibrated against real prose
  (section 2). zstd shrinks the whole no-positions database of 482.7 MB to 349.7 MB at level 3 and 265.4 MB at level
  19 [M, native build of the same database]; a segment holding only the body index (the `email` rows and header index
  already come from phase 1) would be about 250 MB at level 3 [E].
- **Against text-only documents, the download saving is about 2x, not 10x.** Body search needs 587 MB of docs-text (or
  857 MB of docs-full) per 100,000 messages [M], against about 250 MB for a compressed body segment [E]: 2.3 times
  less than docs-text, 3.4 times less than docs-full. In time from sign-in: on a desktop at 50 Mbit/s, body search
  after about 1 minute instead of about 2 minutes with docs-text [E]; on a phone at 10 Mbit/s (if it indexes bodies at
  all), after about 5 minutes instead of about 9.5 [E].
- **The real saving is CPU.** Importing a 487 MB sealed database took 0.87 s to decrypt and 0.06 s to write into the
  pool [M], against 47.5 to 64 s of indexing on the desktop [M] and an estimated 3 to 6 minutes on a phone [E].
- **The cost is a new kind of sealed object** that is derived (so a co-member of a shared mailbox could plant a lying
  one, the same reason `storage.md` §4.6 forbids clients from replacing documents), is tied to SQLite's FTS5 on-disk
  format and tokenizer version, must be merged with mail that arrives after it and with deletions, and must follow
  ring lineage changes. None of that is designed yet.

Strongest alternative: ship segments in v1 so that a second device has body search within a minute. It loses for v1
because the measured download saving against a lean document is about 2.3 times, not the order of magnitude
`e2ee.md` §6.6 expected, while the CPU saving matters mostly on phones, where (c) avoids body indexing by default
anyway. The time it saves (about 50 s on a desktop second device, about 4.5 minutes on an opted-in phone [E]) does
not pay for designing, reviewing and testing a new derived object type before the first release.

What would change this: if real mail turns out to index at 10 to 20% of its text (a real corpus test), or if desktop
cold starts on 250,000-message accounts become a common complaint, segments move up; their natural form, measured
here, is a sealed copy of the FTS5 database (or of its `body_fts_*` shadow tables) per time range.

### 7.3 (c) A header-only index on phones

**Recommendation: yes. Phones index headers for all mail and bodies only for a recent window (for example the body
cache window of `client.md` §3.5, 30 days, plus flagged and opened mail); "index all mail on this device" is an
explicit setting that runs on Wi-Fi and power. Desktops index everything by default.**

Evidence:

- The header part of the database is 1.4 KB per message: 141 MB for 100,000 messages and 355 MB for 250,000 [M].
  A full body index adds 3.5 KB (without positions) to 6.3 KB (with) per message: 485 to 774 MB per 100,000 [M].
  `client.md` §3.5 budgets 150 MB for bodies on a phone; a full index is three to five times that.
- Body indexing moves 587 to 857 MB per 100,000 messages over the phone's link [M] and takes about 10 to 13 minutes at
  10 Mbit/s [E], about 3 to 6.5 minutes of CPU at k = 4 to 6 [E].
- Header-only cold start on a phone is about 100 s at 10 Mbit/s and 55 to 80 s on Wi-Fi at 50 Mbit/s (20 to 30 s
  with re-wrapped envelopes) [E], and sender, recipient, subject and attachment-name search then works over all mail
  [M at desktop speed: 0.04 to 0.08 ms per query].

Strongest alternative: the same full index on every device, for one behaviour everywhere. It loses on storage (three to
five times the mobile budget), on data use, and on the battery cost of minutes of CPU, for a feature (full-text over
old bodies) that the user can still get by switching the setting on, or, for hosted accounts, from the server.

Beyond about 100,000 messages even the header cache is large for a small phone (355 MB at 250,000 [M]). Windowing it
is a product choice with a hard edge: sealed mail that is in no local index cannot be searched at all. Trimming the
row first (the 256-character preview is about half of the row's text) is the cheaper lever [E].

### 7.4 (d) A realistic target for "search on a 100,000-message mailbox"

`product.md` M1 says: "Search with each operator of 5.1 returns correct results on a 100,000-message mailbox; a target
response time is set and met." The measurements separate two things that the criterion should name separately.

**Recommendation: replace "a target response time" with these, measured on a named desktop and a named mid-range phone,
for a sealed account of 100,000 messages with this report's size mix:**

| Criterion | Target | Measured or estimated now |
|---|---|---|
| Correctness | Every operator's results equal a reference evaluation (the generator's truth file approach) | All 92 truth-checked counts matched exactly at 10,000, 100,000 and 250,000 [M] |
| Query latency, index built | p95 ≤ 10 ms desktop, ≤ 50 ms phone, engine time to the first 50 date-ordered results, for every single operator and for the one-box query | ≤ 0.97 ms cold, ≤ 0.53 ms median on the desktop [M]; ≤ 6 ms on a phone at k = 6 [E] |
| Header search after first sign-in | Newest 10,000 within 10 s, all within 30 s (desktop, 50 Mbit/s); all within 3 min (phone, 10 Mbit/s) | 2.7 s and 20.8 s [M]; 102 s at 10 Mbit/s on the desktop [M], about 100 s on a phone [E] |
| Body search after first sign-in (desktop) | Newest 10,000 within 60 s; all within 4 min at 50 Mbit/s | 35 s and 2.6 min with docs-full, 31 s and 1.9 min with docs-text [M] |
| Body search on phones | Recent window (about 10,000 messages) within 2 minutes of sign-in on Wi-Fi | not measured; headers plus the newest 10,000 bodies in about 75 s at k = 4 and 50 Mbit/s [E] |
| Resource ceilings | Engine WASM heap ≤ 64 MB during cold start; no quota error at 250,000 messages | heap peak 57 MB and WASM memory 59 MB at 250,000 [M] |

Strongest alternative: one number, for example "results in under 200 ms". It loses because that number is met a
hundred times over today and says nothing about the part users will feel, the minutes between signing in on a new
device and full-text search working.

---

## 8. Findings the design should take now

1. **Re-wrap inbound envelopes.** Each inbound message carries a 95-byte HPKE envelope; opening it costs 89 to 101 µs
   in WASM [M], two thirds of phase 1. `hpke` 0.15.1 recomputes the recipient public key on every decapsulation
   (`src/kem/dhkem.rs:296` [V]) and depends on `x25519-dalek` with `default-features = false`, which turns off its
   precomputed tables [V crates.io dependency list, `x25519-dalek` 3.0.0 features], so the base-point multiplication
   costs as much as the Diffie-Hellman (41 and 43 µs [M]). Two fixes, both cheap: (1) after a device opens an
   envelope, it adds the 107-byte symmetric wrap under the ring key (3.7 µs to open [M]) through the re-wrap
   machinery `e2ee.md` §4.5 already has. Add it beside the HPKE envelope rather than replacing it: `e2ee.md` §7.4 makes
   `origin` "readable by construction" from the envelope type, which a replacement would lose; the server can then send
   later devices the wrap instead of the envelope. (2) Decapsulate with the recipient public key cached, or with
   precomputed tables (section 3.7). The case gets stronger with post-quantum envelopes: an X-Wing open costs 202 µs
   and its envelope is 1,183 bytes [M], which would roughly double both the CPU and the download of phase 1 [E].
2. **Put a text projection in the document, and keep HTML out of it.** docs-text is 31% smaller on the wire than
   docs-full (5.9 against 8.6 KB per message [M]), removes HTML parsing from indexing (0.65 ms per HTML-only
   newsletter [M]) and lowers the worker's heap peak from 40 to 24 MB [M]. HTML then comes from `raw` when a message is
   opened, as `storage.md` §4.1 already does for `bodyValues`. This also settles the `e2ee.md` / `storage.md`
   disagreement about what `doc` contains: neither report's version is quite right for a sealed cold start.
3. **Build the engine small, but not its hot crates.** At `opt-level="z"` the Rust cryptography and parsers run 1.4 to
   3.8 times slower (document decryption 72 against 19 µs per message) while SQLite and zstd, which are C, do not
   change [M, section 3.6]. Per-package profile overrides (`[profile.release.package.chacha20]`, `poly1305`,
   `curve25519-dalek`, `sha2`, `html5ever` at `opt-level=3`) keep most of the size saving and most of the speed [A];
   measure the result with the xtask's size gate.
4. **Correct the size budgets.** `client.md` §3.5 and §10.1 use about 300 B per message for metadata plus index; with
   realistic summaries it is 1.4 KB [M] (the rows alone are 914 B; the 256-character preview and the recipients are most
   of their text).
   `e2ee.md` §6.6's index estimate is low by a factor of 2 to 4 (section 3.4). The engine bundle with SQLite, FTS5,
   OPFS, HPKE, DAG-CBOR, both zstd decoders and the html5ever tokenizer is 776 KB brotli at `opt-level=3` and 586 KB at
   `z` [M], over `client.md`'s 450 KB budget; dropping ruzstd and html5ever (point 2) and building at `s` or `z` is the
   way back under it.
5. **Order the cold start by windows, not by phases.** Indexing the newest 10,000 summaries and then their bodies
   before moving on makes body search over recent mail available after about 8 s instead of 19 s on the desktop at
   100,000 messages (10,000 × (134 + 641) µs) [E from M], at no cost to the total.
6. **Use date order everywhere.** Every query here is `ORDER BY rowid DESC LIMIT 50` over ids that are arrival times;
   none takes more than a millisecond at 250,000 messages [M]. Ranked queries (`ORDER BY rank`) cost 25 ms each at
   100,000 rows in `client.md` §1.6 [V]; keep them out of the default path.
7. **Positions are affordable on desktops.** They add 81% to the body index (6.3 against 3.5 KB per message [M]) and
   13 to 26% to the body-insert time [M], and they make phrases one 0.5 ms query instead of an AND query plus 393
   document opens for 50 verified hits [M, section 4]. Keep `detail=full` on desktops and `detail=column` for headers on
   phones.

---

## 9. What was not measured, and why

- **Firefox and WebKit.** Neither Playwright's Firefox nor its WebKit build is installed (only `@playwright/test`
  1.58.2 without browsers), and `playwright install` fetches them from Playwright's own download host, not from the
  npm registry [A, not re-checked], which the rules do not allow; Firefox is not installed on this Mac. Safari's
  WebDriver needs "Allow remote automation", a settings change this task must not make, and the iOS Simulator would
  write outside the permitted folder. So every browser number here is Chromium. The pipeline uses nothing
  Chromium-specific (dedicated module worker, OPFS sync access handles, `opfs-sahpool`), but WebKit's OPFS and WASM
  performance can differ; `tracking.md` §1.7 and §8.4 already put the other engines into CI.
- **Real phones.** Estimated with k = 4 and 6 (section 6). Thermal throttling, slower storage and memory pressure are
  not in the estimate.
- **Real mail.** The corpus is synthetic (section 2). Index sizes depend on how repetitive real mail is.
- **Attachments' text** (PDF, office files) is not indexed here; `product.md` puts it in "Year one".
- **Concurrency with the UI**: the worker had the CPU to itself; on a phone the main thread competes for it.
- **WASM compile and download**: the engine bundle (776 KB brotli at `opt-level=3`) was served without the link limit;
  at 10 Mbit/s it adds about 0.6 s [E].
- **CJK text** and `Intl.Segmenter` pre-segmentation (`client.md` §3.7) were not exercised.
- **Page-level encryption of the local database** (`client.md` §3.8, `e2ee.md` §6.6 "pages encrypted under a local
  index key"; `sqlite-wasm-rs` has a `sqlite3mc` feature [V]) was not built. At the 550 MB/s measured for
  XChaCha20-Poly1305 in this worker, encrypting the 774 MB database for 100,000 messages two or three times over (FTS5
  rewrites segments as it merges) would add about 3 to 4 s to a 64 s phase 2, roughly 5% [E]; measure it before
  relying on that.

---

## 10. How to reproduce

From `research/scratch-gap-1-sealed-cold-start/` with `CARGO_HOME=$PWD/cargo-home`:

```sh
cd crates && cargo +1.100.0 build -p gen --release
CC_wasm32_unknown_unknown=/opt/homebrew/opt/llvm@22/bin/clang AR_wasm32_unknown_unknown=/opt/homebrew/opt/llvm@22/bin/llvm-ar \
  cargo +1.100.0 build -p worker --release --target wasm32-unknown-unknown
../tools-bin/bin/wasm-bindgen --target web --no-typescript --out-dir ../web/pkg-o3 target/wasm32-unknown-unknown/release/worker.wasm
target/release/gen corpus ../corpus/c250k 250000 1          # 17 s, 3.7 GB
target/release/gen newsletters ../corpus/newsletters 200 7
for p in 18790 18791 18792 18793; do node ../server/server.mjs $p $PWD/../web $PWD/../corpus & done
cd ../driver && ./unthrottled.sh                  # CPU-bound matrix on 18790
./throttled-long.sh B; ./throttled-long.sh C; ./throttled-long.sh D   # 10 and 50 Mbit/s runs on 18791-18793
python3 -I ../tools/tables.py ../results
```

`driver/run.mjs TAG CFG RATE LATENCY CPU PORT` runs one configuration; `tools/summary.py` prints one run in detail.
The generated pages (3.7 GB) were deleted after the runs; `gen corpus` regenerates them byte for byte from seed 1 in
17 s, and `corpus/c250k/meta.json` and `truth/` are kept. Every run's full output is in `results/` and its log line in
`logs/`.

Operational note: the very first test run used the driver's default port 8790, which another local process already
held; the driver sent that process one `GET /__ctl?rate=0&latency=0` (no data from the owner or the project) and then
failed. Every later run used ports 18790 to 18793, and the headless Chrome that first run left behind was stopped
before this report was written.

---

## 11. Sources

Read in this folder's parent, today [V]: `requirements.md`; `critique.md` §4.1, C4, C10; `e2ee.md` §3.2,
§5.1-5.6, §6.1, §6.6, §7.4, §12; `storage.md` §4.1, §4.3, §4.6; `client.md` §1.4-1.7, §3.3, §3.5, §3.7, §3.9, §4,
§10.1; `tracking.md` §1.6-1.7, §4.4, §5.1, §5.3; `product.md` §5.1 and M1. The earlier crate in `scratch-client/bench-worker` (its features
and its `dist-opfs` driver) was read and its approach reused, not its code.

Verified in crate sources downloaded from crates.io today [V]: `hpke` 0.15.1 `src/kem/dhkem.rs:283-296` (decap
computes `sk_to_pk` per call) and its dependency on `x25519-dalek` with default features off; `x25519-dalek` 3.0.0
default features (`precomputed-tables`, `zeroize`) and `From<&StaticSecret> for PublicKey` (`src/x25519.rs:255-259`);
`sqlite-wasm-rs` 0.6.3 `build.rs` (FTS5, DBSTAT, page size 8,192, `sqlite3mc` and `sqlcipher` features) and
`sqlite3/sqlite3.h` (3.54.1); `sqlite-wasm-vfs` 0.3.0 `src/sahpool.rs` (configuration, import, export, pause);
`cssparser` 0.38.0 (`Parser::new(&str)`, no `ParserInput`); `html5ever` 0.40.1 tokenizer interface. Versions and
dates of every crate in section 1 from the crates.io API (`fetch/crates/*.json`).

Measured here [M]: every file in `results/`; the corpus statistics in `corpus/c250k/meta.json`; the calibration
output of `tools/calibrate.py`; native timings from `gen native` and `gen native-index`.

Not verified: the phone factors k = 4 and 6 (an assumption carried over from `client.md`); how real mail's index size
compares with the synthetic corpus.
