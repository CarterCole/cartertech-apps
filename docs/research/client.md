# Kin web client architecture: Rust/WASM, sync, skins, plugins

Research date: 2026-11-22. Scope: the browser client for "Kin" (working name), one shell hosting mail first, then files, calendar, tasks, contacts, notes.

Evidence labels used throughout:

- **[M]** measured in this session on this machine (builds and headless Chrome 158 runs in the scratch area).
- **[V]** verified in this session by reading the primary source (URL or local file given).
- **[S]** seen in a search result or a secondary source in this session; not read at the primary source.
- **[R]** recalled from training data; not re-checked. Treat as a lead, not a fact.

Scratch area with every build, script and raw result: `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-client` (called `$S` below).

Assumptions I had to make (no questions were asked):

1. Browser floor is "Baseline 2024 plus OPFS": Chrome/Edge 123+, Firefox 125+, Safari 17.5+. Features newer than that are used as progressive enhancement only.
2. The Kin binary serves the client's static files (conventions.md §8.2); in a serverless hosting mode they come from a bucket behind a CDN on the **same hostname** as the API. The browser talks JMAP to Kin with a same-origin `HttpOnly` session cookie (kith.md decision 9, backend for frontend); bearer tokens are for third-party and native clients.
3. **Accounts are sealed by default** (owner decision, `requirements.md` "Decisions the owner confirmed"): the server stores ciphertext, so the client decrypts, indexes, searches and renders. Formats and the key hierarchy belong to e2ee.md; this report covers where keys and plaintext live in the browser (§8.8).
4. The project licence is Apache-2.0 like Kith (`/Users/carter/Code/kith/LICENSE`); MPL-2.0 dependencies are flagged where they appear.
5. JavaScript editor islands are allowed (owner decision, same table): Tiptap on ProseMirror, and PDF.js, sandboxed inside the Rust/WASM app. Everything else is Rust/WASM, including the CRDT and sync core (`yrs`).

What changed in this revision, compared with the earlier draft of sections 0 to 4 (the reasons are in the rows named):

- Decision 6 (transport): WebSocket first when the session offers it, HTTP plus server-sent events otherwise. The earlier objection (no `Authorization` header on a browser WebSocket) disappears with the cookie session, and jmap.md D10 already chose WebSocket for this client. collab.md D18 keeps HTTP plus SSE first for its document relay; one `Transport` trait serves both.
- Decision 12 (sign-in): backend for frontend, matching kith.md decision 9. Kith v0.3.0 has no CORS on `/oauth/token` and no DPoP (measured there), so the public-client design is not buildable today.
- Decision 9 (remote content): the mail frame never touches the network, even after approval; the engine fetches approved images through the server's proxy (jmap.md §9.1) and hands the frame bytes.
- §3.6 conflicts: notes are CRDT documents (collab.md D15); tasks, events and contacts use compare-and-swap with a client-side three-way merge.
- New measurements: `wasm-opt` savings (§1.8) and a mail-frame experiment (§1.9). The frame experiment changed the frame design: with `allow-scripts`, a `<meta http-equiv=refresh>` inserted into the frame navigated it to the tracker despite the CSP.

---

## 0. Decisions at a glance

| # | Decision | Recommendation | Strongest alternative, and why it loses | Confidence |
|---|----------|----------------|------------------------------------------|------------|
| 1 | UI framework | **Leptos**, client-side rendered. Start on 0.8.23, move to 0.9 when it is final (rc1 is out and builds unchanged) | Dioxus 0.7.10: better tooling and first-party headless components, but 45% larger compressed WASM in the same app, about 2x the script time per scroll frame, `new Function` in its JS glue, and a feature-gating bug without its own CLI [M] | medium-high |
| 2 | UI language | Rust/WASM for the UI, with five named pieces of JavaScript: the editor island (Tiptap 3 on ProseMirror, with the `yrs` replica and binding compiled from Rust inside it, collab.md D7, D8, D19), the PDF.js viewer island, the mail-frame bootstrap, the service worker, the plugin SDK | TypeScript UI (Solid or React) over a Rust/WASM engine: richer component and editor ecosystem and a larger contributor pool; loses on the owner's stated requirement, a second toolchain and the npm supply chain | medium |
| 3 | Build tooling | Plain `cargo` plus a `cargo xtask` that links `wasm-bindgen-cli-support` as a library (version locked by `Cargo.lock`), then optionally `wasm-opt` (decision 16), brotli, hashing, SRI values and a precache manifest. Trunk only as an optional dev server | Trunk alone: one HTML page and one main WASM is its model; five artifacts (shell, engine worker, sanitizer, service worker, mail frame) need a custom pipeline anyway. `cargo-leptos` states "client-side rendering mode not supported" [V] | high |
| 4 | Local store | **SQLite compiled to WASM on OPFS** (`rusqlite` over `sqlite-wasm-rs`, `opfs-sahpool` VFS, FTS5) in a dedicated worker | IndexedDB in a SharedWorker (what Fastmail ships [V]): simpler tab coordination, but hand-built secondary and full-text indexes and no code shared with a native shell | medium-high |
| 5 | Multi-tab | One engine per browser profile, hosted in a dedicated worker of the **leader tab**, elected with Web Locks; other tabs proxy over BroadcastChannel or a MessagePort; an optional SharedWorker only routes | Whole engine in a SharedWorker: not possible with OPFS sync handles (absent in SharedWorker, and a SharedWorker cannot spawn a dedicated worker in Chrome 158 [M]) | high |
| 6 | Sync transport | A `Transport` trait with two implementations: JMAP over WebSocket (RFC 8887, calls and push on one socket) when the session advertises `urn:ietf:params:jmap:websocket`, authenticated by the session cookie with an `Origin` check; otherwise HTTP `POST` for calls plus the event source read with `fetch` streaming. In serverless mode cloud.md pushes over WebSocket through API Gateway, about 400 times cheaper than an event source held open in Lambda | SSE-only, as the earlier draft had it: simpler, but jmap.md D10 chose WebSocket for this client, and with the cookie session the browser's missing `Authorization` header on the handshake (RFC 8887 §4.1 [V]) no longer matters. collab.md D18 keeps HTTP+SSE first for its document relay; the same trait serves both | medium-high |
| 7 | Threads | No WASM threads, no SharedArrayBuffer, no cross-origin isolation. Several single-threaded WASM instances in workers | `wasm-bindgen-rayon` style threads: needs nightly Rust and COOP/COEP on every page, which breaks the mail frame and third-party embeds | high |
| 8 | Mail rendering | Sanitize in Rust (ammonia plus a CSS sanitizer, tracking.md) in a sanitizer worker; render in `<iframe sandbox="allow-scripts">` (opaque origin) whose document is served with its own CSP header, from the user-content host (cloud.md's `usercontent_hostname`) when the deployment has one; a hash-pinned bootstrap inserts the HTML through an inert `DOMParser` document and a second-line element filter (§5) | Same-origin `srcdoc` iframe without scripts (Close, Open-Xchange [V]): inherits the shell's CSP, and WebKit bug 218086 forces `allow-scripts` on Safari, leaving CSP as the only gate [V]. Plain `innerHTML` insertion in the frame: lets `meta refresh` and `link rel=prerender` reach the tracker despite the CSP [M §1.9] | medium-high |
| 9 | Remote content | The frame never touches the network: CSP `default-src 'none'; img-src blob: data:`. After approval the engine fetches each listed resource through the server proxy with the session cookie (by index for hosted accounts, jmap.md §9.1; with ingest-minted tickets from the sealed summary for sealed accounts, e2ee.md D23) and transfers the bytes; the frame makes the blob URLs itself | Approval switches the frame to a CSP that allows the proxy origin: the opaque-origin frame sends no cookie, so the proxy needs capability URLs, and approved images are not kept for offline use | high |
| 10 | Skinning | Design Tokens Community Group 2025.10 files (format, colour and resolver modules; a W3C Community Group report, not a W3C Standard [V]) compiled to CSS custom properties in cascade layers; `light-dark()`, `color-mix()`; plain CSS files with `stylance` for scoping | Tailwind v4: fast to write, but themes become utility-class churn and it adds a second build tool | medium-high |
| 11 | Plugins | Sandboxed iframes with a capability API over `postMessage` JSON-RPC, plus host-rendered declarative cards; WIT as the interface definition; server side gets webhooks and WASM component filters | WASM components in the client: browsers do not run components natively, so `jco` output is JavaScript that must be sandboxed anyway | medium |
| 12 | Sign-in | Backend for frontend, as kith.md decision 9: Kin's server is the OIDC client (code + PKCE at the Kith hub, passkey there) and gives the browser `__Host-kin_session` (`HttpOnly; Secure; SameSite=Strict`); no token ever reaches script. CSRF defence: a custom request header on every API call, because Safari sends no `Sec-Fetch-*` headers [V web-features `fetch-metadata`] | SPA as a public client with tokens in the engine worker (this report's earlier choice): Kith v0.3.0 answers the CORS preflight on `/oauth/token` with 405, has no DPoP and does not cap refresh-token lifetime (all measured in kith.md §6); RFC 10017 "strongly recommends" BFF for apps handling personal data | high |
| 13 | Dates, numbers, plurals | Browser `Intl` through `js-sys`; Fluent for messages; `jiff` in the calendar chunk, with TZif data fetched per zone instead of bundled (§9.4) | ICU4X: 173 KB brotli for one date formatter with all locales, against about 1 KB for the `Intl` binding [M]. Temporal: not in Safari [V web-features] | high |
| 14 | First-load budget | 300 KB brotli for each app's main-thread WASM, 450 KB for the engine worker, sanitizer lazy at about 215 KB | n/a | medium |
| 15 | Splitting the suite | One WASM binary per app (mail, calendar, drive, contacts, tasks, notes, settings) sharing the `kin-shell` crate; each app is its own page and installable PWA scope; the engine is shared through the leader tab. `#[lazy]` splitting only inside an app, later | One SPA with `wasm-split` per route: instant app switches, but depends on `wasm_split_cli_support` 0.2.x integrated by hand (cargo-leptos does not serve client-only apps [V]), and every app's code would sit in one build | medium |
| 16 | `wasm-opt` | Optional per artifact: the xtask runs `wasm-opt -Oz` and ships whichever file is smaller **after brotli** | Always run it: on top of `opt-level="z"` and fat LTO it saved at most 2.2% of brotli bytes and made 4 of 8 files larger after brotli [M §1.8] | high |
| 17 | App-shell hardening | CSP without `unsafe-inline` or `unsafe-eval` (only `wasm-unsafe-eval`), Trusted Types enforced with a `default` policy defined before the WASM starts, because Leptos builds templates through `template.innerHTML` [V tachys source] and web-sys has no Trusted Types bindings [V] | Report-only Trusted Types: enforcement is Baseline since 2026-02-24 [V], and sealed accounts make a same-origin script injection far more costly | medium-high |
| 18 | Skinning format | Themes are DTCG 2025.10 token files plus a DTCG resolver document for light, dark and high-contrast; one Rust crate (`kin-theme`) validates contrast and compiles to CSS for the server, the build and the client | A Kin-only JSON of CSS variables: simpler to parse, but no exchange with design tools and no standard mode mechanism | medium-high |
| 19 | Plugin isolation | Plugin frames are opaque-origin sandboxes served by Kin under `/_plugins/{id}/{version}/` (from the user-content host when there is one), each with a CSP generated from the manifest's `network.allowedDomains` (Figma's model [V]); capabilities checked by the host per call | One subdomain per plugin: real per-plugin origins and storage, but wildcard DNS and certificates for every self-hosted install (R11) | medium |
| 20 | Dark mode for HTML mail | The host decides the frame's `color-scheme` (inside the frame `prefers-color-scheme` follows it [M §1.9]); mail that supports dark gets dark; designed light mail gets a contrast-checked colour adaptation from the sanitizer, with "show original" per sender | Invert the frame with a CSS filter: cheap, but inverts brand colours and photos and breaks contrast | medium |
| 21 | Accessible list pattern | APG `grid` for the message list with roving focus and `aria-rowcount`/`aria-rowindex`; `feed` for the thread; `tree` for folders | `listbox`: simpler, but rows carry several actionable cells (select, star, sender) | medium-high |

---

## 1. What was measured here

### 1.1 Toolchain on this machine [M]

| Item | Finding |
|------|---------|
| `rustc` default | 1.96.0 (2026-05-25), with `wasm32-unknown-unknown` installed |
| Other toolchains | `1.100.0` (2026-11-09) and `nightly` 1.101.0 (2026-10-02) are installed, but **neither has the wasm32 target**, so 1.96.0 is the only one that builds the client today |
| `wasm-bindgen` CLI | 0.2.127 (released 2026-08-08). Current is 0.2.130 (2026-10-30) [V crates.io] |
| `wasm-opt` | not installed. Sizes in §1.3 to §1.6 are without it. Later in this session I built `wasm-opt` 0.133.0 (binaryen version 133) from crates.io into the scratch area (`cargo install wasm-opt --version 0.133.0 --root $S/tools-bin`, 49 s); its results are in §1.8 |
| `dx` | `/opt/homebrew/bin/dx` is **Deno's `dx`** (`deno 2.9.8`), not the Dioxus CLI. Any script that calls `dx serve` will run the wrong program here |
| `trunk`, `cargo-leptos`, `wasm-pack`, `wasm-tools`, `twiggy` | not installed |
| C compiler for WASM | Apple clang 21 compiles `--target=wasm32-unknown-unknown` objects. Apple `ar` then writes an **empty 96-byte archive**, and linking fails with undefined `sqlite3_*` symbols. Setting `AR_wasm32_unknown_unknown=/opt/homebrew/opt/llvm@22/bin/llvm-ar` fixes it |
| Compressors | brotli 1.2.1, gzip, zstd 1.5.7 |
| Browser | Google Chrome 158.0.8127.37, driven headless over the DevTools protocol from Node 25 (no npm packages) |

MSRV conflicts with the default 1.96.0 toolchain, as reported by crates.io today [V]: `trunk` 0.22.2 needs 1.96.1, `wasmtime` 51.0.0 needs 1.97, `mail-parser` 1.0.1 needs 1.98. The new repository should pin `rust-toolchain.toml` to 1.100 and add the wasm32 target to it.

### 1.2 The benchmark app

One routed app, written twice against the same shared data module (`$S/shared/data.rs`): three routes (`/`, `/message/:id`, `/settings`), and on `/` a virtual list over 10,000 generated rows (36 px rows, 8 rows of overscan, `role="grid"` with `aria-rowcount` and `aria-rowindex`). Sources: `$S/bench-leptos/src/main.rs`, `$S/bench-dioxus/src/main.rs`.

Build: `cargo build --release --target wasm32-unknown-unknown`, profile `opt-level="z"`, `lto=true`, `codegen-units=1`, `panic="abort"`, `strip=true`; then `wasm-bindgen --target web --no-typescript`. `wasm-bindgen = "=0.2.127"` is pinned in each `Cargo.toml` so that the crate matches the installed CLI; cargo then resolved `js-sys`/`web-sys` 0.3.104 and `wasm-bindgen-futures` 0.4.77 on its own.

**Both frameworks build and run with the installed wasm-bindgen CLI 0.2.127 and plain cargo.** Two things had to be worked around for Dioxus:

1. With `default-features = false, features = ["web","router","macro","html","signals","hooks","launch"]` the app compiles, but routing never touches the URL: the browser history provider sits behind the `document` feature (`dioxus-web-0.7.10/src/document.rs:94`).
2. With the `lib` feature set (which includes `document`) but without `devtools`, `dioxus-web` 0.7.10 **fails to compile**: `no method named location found for struct web_sys::Window` at `dioxus-web-0.7.10/src/history.rs:96`. Only the `devtools` feature enables `web-sys/Location`. Adding `web-sys = { version = "0.3", features = ["Location"] }` to the app works around it.

### 1.3 Sizes, without wasm-opt [M]

Bytes. "raw" is the `_bg.wasm` after wasm-bindgen. Brotli is `-q 11`, gzip is `-9`.

| Build | raw WASM | brotli | gzip | JS glue raw | JS glue brotli |
|-------|---------:|-------:|-----:|------------:|---------------:|
| Leptos 0.8.23, `opt-level="z"` | 301,206 | **96,896** | 115,320 | 43,240 | 6,587 |
| Leptos 0.8.23, `opt-level="s"` | 356,208 | 104,481 | 127,977 | 44,265 | 6,680 |
| Leptos 0.8.23, `opt-level=3` | 548,528 | 122,341 | 163,726 | 44,265 | 6,677 |
| Leptos 0.8.23, `z` + `--cfg erase_components` | 323,698 | 104,290 | 124,457 | 43,238 | 6,576 |
| Leptos 0.9.0-rc1, `z`, same source unchanged | 307,913 | 98,917 | 117,853 | 43,219 | 6,589 |
| Dioxus 0.7.10, `z` (features `web,router,launch,lib`) | 433,108 | **140,195** | 171,020 | 72,657 | 9,458 |
| Dioxus 0.7.10, `s` | 432,019 | 136,628 | 168,947 | 57,112 | 8,056 |

Readings:

- Leptos is 31% smaller raw and 31% smaller in brotli than Dioxus for the same app (96.9 KB against 140.2 KB).
- `z` beats `s` by 7% in brotli for Leptos; for Dioxus the two are within 3%. `opt-level=3` costs 26% more brotli than `z`.
- `erase_components` made the binary 7.6% **larger** here. It is a compile-time aid, not a size tool.
- The WASM that cargo emits is 1.2 to 1.7 MB before wasm-bindgen strips its descriptors. Never ship or measure that file.
- Zstandard level 19 is 6% worse than brotli 11 on these files (103,058 against 96,896 for Leptos).

For scale, the official js-framework-benchmark data (Chrome 158 run, published 2026-11-22; I parsed `webdriver-ts-results/src/results.ts` from the repository [V]) lists compressed implementation size for its table app: Leptos 0.7.0 48.8 KB, Sycamore 0.9.0-beta.2 47.2 KB, Yew 0.23.0 56.8 KB, Dioxus 0.7.2 114.9 KB, React 19.2 51.4 KB, Vue 3.5 23.3 KB, Svelte 5 9.7 KB, Solid 1.9 4.5 KB.

### 1.4 Runtime, headless Chrome 158, 1280x800 [M]

The script sets `scrollTop` 600 times, 600 px per frame (16.7 rows per frame, so half the window is replaced every frame), awaits `requestAnimationFrame` each time, and reads `Performance.getMetrics` before and after. CPU throttling is the DevTools `Emulation.setCPUThrottlingRate`. Two runs per cell; ranges shown. Raw data: `$S/bench-results-1.jsonl`, driver: `$S/tools/bench.mjs`.

| Metric | Leptos 0.8.23 | Dioxus 0.7.10 |
|--------|---------------|---------------|
| Script time per frame, no throttle | 0.36 to 0.41 ms | 0.57 to 0.99 ms |
| Script time per frame, 4x throttle | 0.90 to 1.11 ms | 2.09 to 2.18 ms |
| Script time per frame, 6x throttle | 1.45 to 1.54 ms | 2.64 to 2.77 ms |
| Layout + style per frame, 6x throttle | 2.3 to 2.5 ms | 2.1 to 2.2 ms |
| Frame interval p50 / p95 / p99, 6x | 16.7 / 18.0 / 18.6 ms | 16.7 / 18.2 / 18.9 ms |
| Worst frame, 6x | 20.6 ms | 30.4 ms |
| Frames over 34 ms, any run | 0 | 0 |
| Navigation start to WASM ready, 1x / 4x / 6x | 40 / 74 to 89 / 97 to 112 ms | 23 to 42 / 79 to 91 / 107 to 122 ms |
| WASM linear memory with 10,000 rows held | 2.44 MiB | 2.62 MiB |
| Route change by clicking a row | URL and view update, back restores the list | same (after the `document` feature fix) |

Limits of this test: it is an Apple Silicon desktop with emulated throttling, not a phone; the server is localhost; frame intervals are vsync-quantized, so they only show dropped frames. What it does establish: at this row complexity both frameworks leave more than 10 ms of a 16.7 ms frame free even at 6x throttle, and Leptos spends roughly half the script time of Dioxus.

### 1.5 Worker-side crates: do they build for wasm32, and what do they cost? [M]

A `cdylib` crate (`$S/bench-worker`) with one feature per dependency, same release profile, no wasm-opt.

| Feature added to a 12.9 KB base | Crate versions | raw WASM | brotli |
|---------------------------------|----------------|---------:|-------:|
| base (`wasm-bindgen` only) | 0.2.127 | 12,872 | 5,120 |
| JMAP `Email/get` parsing with serde | serde_json 1.0.154 | 73,264 | 28,899 |
| HTML sanitizer | ammonia 4.2.5, html5ever 0.40.1 | 731,366 | **214,416** |
| Streaming HTML rewriter | lol_html 3.0.3 | 409,797 | 182,584 |
| SQLite with FTS5 | rusqlite 0.41.1, sqlite-wasm-rs 0.5.5 (SQLite 3.53.0) | 855,328 | **337,814** |
| SQLite + OPFS pool VFS | + sqlite-wasm-vfs 0.2.0 | 895,107 | 351,013 |
| JSON + sanitizer + SQLite/OPFS together | | 1,633,193 | 564,827 |
| `Intl.DateTimeFormat` through js-sys | js-sys 0.3.104 | 17,099 | 6,430 |
| ICU4X date-time formatter, any locale | icu 2.4.0 | 785,616 | **172,586** |
| Time zones with bundled tz database | jiff 1.0.2, `tzdb-bundle-always` | 408,761 | 105,278 |
| Fluent message formatting | fluent-bundle 0.16.0 | 148,809 | 55,354 |
| Cedar policy evaluation | cedar-policy 4.15.0 | 1,546,978 | 348,885 |

Version constraint found while building: `sqlite-wasm-rs` 0.6.x and `sqlite-wasm-vfs` 0.3.0 require `wasm-bindgen ^0.2.128`, and `rusqlite` 0.42 and 0.43 require `sqlite-wasm-rs >=0.6.3` (read from the crates.io sparse index [V]). **The newest SQLite stack therefore does not resolve against the installed 0.2.127 CLI.** The table uses the newest set that does (`rusqlite` 0.41.1, `sqlite-wasm-rs` 0.5.5, `sqlite-wasm-vfs` 0.2.0). Upgrading the CLI to 0.2.130, or linking `wasm-bindgen-cli-support` from an xtask, removes the constraint.

### 1.6 SQLite on OPFS in a dedicated worker [M]

`$S/bench-worker/dist-opfs`: a module worker loads the WASM, installs the `opfs-sahpool` VFS, opens `mail.db`, creates an `email` table with a `(mailbox, received_at DESC)` index and an external-content FTS5 table (`unicode61 remove_diacritics 2`), inserts rows in transactions of 10,000, then queries. The page is reloaded and the database reopened to check persistence.

| Step | 10,000 rows | 100,000 rows |
|------|------------:|-------------:|
| WASM init in the worker | 8 ms | 7 ms |
| Install VFS, first run / after reload | 36 / 6 ms | 36 / 6 ms |
| Open + schema, first run / after reload | 18 / 9 ms | 16 / 10 ms |
| Insert all rows with FTS | 43 ms | 435 ms |
| 200 list pages of 50 rows (`ORDER BY received_at DESC LIMIT/OFFSET`) | 14 to 26 ms | 22 to 34 ms |
| 100 FTS5 queries, `ORDER BY rank LIMIT 50` | 244 to 257 ms | 2,529 to 2,590 ms |
| Size on OPFS | 2.8 MB | 30.6 MB |
| After reload | "existing rows 10000" | "existing rows 100000" |

Readings: page queries cost about 0.1 ms and do not grow with the table. Ranked full-text queries on broad terms cost 25 ms each at 100,000 rows because `ORDER BY rank` scores every hit; mail search should order by date and cap the scan. About 305 bytes per row including the full-text index, for rows with roughly 150 bytes of text.

### 1.7 What a SharedWorker can and cannot do in Chrome 158 [M]

Probe at `$S/sw-test`. The same module ran once as a SharedWorker and once as a dedicated worker.

| Capability | SharedWorker | Dedicated worker |
|------------|--------------|------------------|
| wasm-bindgen module loads and runs | yes | yes |
| `FileSystemFileHandle.createSyncAccessHandle` | **undefined** | works |
| Async OPFS (`createWritable`) | yes | yes |
| `new Worker(...)` from inside | **`Worker` is undefined** | works (nested worker also gets sync handles) |
| IndexedDB, Web Locks, BroadcastChannel | yes | yes |
| `fetch`, `EventSource`, `WebSocket`, `crypto.subtle` | yes | yes |
| `Intl.Segmenter` | yes | yes |
| `DOMParser` | no | no |

Consequences: SQLite on `opfs-sahpool` cannot live in a SharedWorker in Chrome, and a SharedWorker cannot start a dedicated worker to hold it. HTML cannot be parsed with the browser's parser off the main thread, so a worker-side sanitizer has to bring its own parser.

### 1.8 What `wasm-opt` buys after rustc's size settings [M]

`wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals --enable-reference-types --enable-multivalue`, binaryen version 133, on the files already built in §1.3 and §1.5 (each run under 1 s). Brotli `-q 11`. Raw results: `$S/wasm-opt-results.txt`.

| File | raw before → after | brotli before → after | brotli change |
|------|-------------------:|----------------------:|--------------:|
| Leptos 0.8.23 benchmark app | 301,206 → 282,265 (−6.3%) | 96,896 → 95,769 | **−1.2%** |
| Dioxus 0.7.10 benchmark app | 433,108 → 398,126 (−8.1%) | 140,195 → 137,057 | −2.2% |
| SQLite + FTS5 + OPFS worker | 895,107 → 847,816 (−5.3%) | 351,013 → 346,038 | −1.4% |
| ammonia sanitizer | 731,366 → 670,849 (−8.3%) | 214,416 → 228,587 | **+6.6%** |
| JSON + sanitizer + SQLite/OPFS | 1,633,193 → 1,525,387 (−6.6%) | 564,827 → 578,889 | +2.5% |
| ICU4X date formatter | 785,616 → 769,871 (−2.0%) | 172,586 → 175,534 | +1.7% |
| jiff with bundled tz data | 408,761 → 382,524 (−6.4%) | 105,278 → 107,111 | +1.7% |
| Fluent | 148,809 → 138,251 (−7.1%) | 55,354 → 55,879 | +0.9% |

Reading: with `opt-level="z"`, fat LTO and one codegen unit, `wasm-opt` removes 2 to 8% of raw bytes but at most 2.2% of compressed bytes, and four of eight files compress worse afterwards. Users download compressed bytes; raw size affects compile time and memory only slightly. `wasm-opt` is therefore not a size lever for this toolchain. The xtask keeps it as a per-artifact option and ships whichever output is smaller after brotli (decision 16).

### 1.9 The mail frame in Chrome 158: what leaks, what loads, what it sees [M]

Set-up, `$S/mailframe/` (`server.py`, `bootstrap.js`, `parent.html`, `driver.mjs`, results in `results.json`):

- The parent page creates `<iframe sandbox="allow-scripts" src="/frame.html">`. Without `allow-same-origin` the frame has an opaque origin (it reported `self.origin === "null"`).
- The frame document is served with `Content-Security-Policy: default-src 'none'; script-src 'sha256-…'; style-src 'unsafe-inline'; img-src blob: data:; font-src blob: data:; media-src blob:; base-uri 'none'; form-action 'none'; frame-ancestors <app origin>`, plus `X-DNS-Prefetch-Control: off` and `Referrer-Policy: no-referrer`. Its only script is an inline bootstrap pinned by hash.
- The bootstrap receives HTML by `postMessage` and inserts it in one of three ways: `body.innerHTML`; a `<template>` whose content is adopted; or `DOMParser` (an inert document) followed by a second-line filter that removes `script, link, meta, base, iframe, frame, frameset, object, embed, form, svg, math, template, noscript, portal, fencedframe` and every `on*`, `srcset` and `ping` attribute, and then adopts the nodes.
- One canary TCP listener per case records bare connections (`conn`) and HTTP requests (`req`).

| Case | Insertion | Canary saw |
|------|-----------|-----------|
| `<img src>`, frame served **without** CSP (canary check) | innerHTML | req |
| `<img src>` | innerHTML | nothing |
| `<meta http-equiv="refresh" content="0; url=…">` | innerHTML | **req: the frame navigated to the tracker** |
| same | template + adopt | **req** |
| same | DOMParser + second-line filter | nothing |
| `<link rel="prerender">` | innerHTML | **req** |
| `<link rel="preconnect">` | innerHTML | **conn** |
| `<iframe src>` | innerHTML | **conn** (the request itself was blocked by CSP) |
| prerender + preconnect + iframe together | DOMParser + second-line filter | nothing |
| `<img src>`, `sandbox=""` (no scripts) | none possible | nothing; the bootstrap cannot run, so nothing renders |

Other results from the same run:

| Question | Result |
|----------|--------|
| Can a blob URL made by the parent (app origin) be used inside the opaque frame? | **No**: the image fails to load |
| Can the frame make its own blob URL from a transferred `ArrayBuffer`? | Yes (`blob:null/…`, image decoded 8×4); the transfer left the sender's buffer at length 0. `data:` URLs also load |
| Does a `ResizeObserver` in the frame report content height? | Yes: 1,234 px for a 1,234 px block; 150 → 893 px when a later image decoded. `documentElement.scrollHeight` never drops below the frame's own viewport (150 px by default), so the bootstrap must measure a wrapper element |
| What does `prefers-color-scheme` match inside the frame? | `dark` only when the iframe element has `color-scheme: dark`; `light` with `color-scheme: light`, `light dark` or none, whatever the page preferred. Caveat: the page preference was emulated with DevTools `Emulation.setEmulatedMedia`, which may not feed the used value of `light dark`; rely only on the explicit `dark` and `light` results |
| `SharedArrayBuffer` in the frame | undefined (no cross-origin isolation), as expected |
| Largest element height Chrome lays out | 33,554,428 px; any larger request is clamped to it |

These agree with the tracking agent's 136-vector harness (`scratch-tracking/results/summary.json`, Chrome 158; its conclusions belong to tracking.md). In a sandbox **without** `allow-scripts` plus a strict CSP, that harness still saw connections from `iframe`, `frame`, `preconnect` and `dns-prefetch preconnect`, and a full request from `link rel=prerender`; `meta refresh` fired only without the sandbox. This run adds the case Kin needs: once `allow-scripts` is set, the sandbox no longer stops `meta refresh`. (By my reading of the HTML standard, `allow-scripts` also lifts the "sandboxed automatic features" flag that blocks declarative refresh [R].) The frame document's CSP is therefore a backstop for subresource fetches, not the guarantee. The guarantee is the sanitizer plus the bootstrap's second-line filter, and the tracking corpus has to gate every release (§5.2).

---

## 2. Framework decision

### 2.1 The four main candidates

Versions and dates are from the crates.io API today [V]. Stars, issue counts and last push are from the GitHub API today [V]. "CPU score" is my unweighted geometric mean of the nine CPU benchmarks' medians relative to `vanillajs-keyed`, computed from the official js-framework-benchmark results file for the Chrome 158 run (the site itself uses a weighted mean, so its figure differs slightly) [V data, my arithmetic].

| Criterion | Leptos | Dioxus | Yew | Sycamore |
|-----------|--------|--------|-----|----------|
| Stable version | 0.8.23 (2026-10-31) | 0.7.10 (2026-07-30) | 0.23.0 (2026-03-10) | 0.9.4 (2026-10-06) |
| Next version | 0.9.0-rc1 (2026-10-31) | 0.8.0-alpha.3 (2026-10-16) | none published | 0.10.0-beta.1 (2026-11-09) |
| Cadence | patch release about monthly (0.8.20 to 0.8.23 between June and October 2026) | six 0.7.x patches April to July 2026, four 0.8 alphas May to October | 0.21 in 2023-09, then nothing until 0.22 in 2025-12; two releases in 2026 | 0.9.2 in 2025-09, then 0.9.3 in 2026-08 |
| MSRV | 1.88 | 1.83 | 1.84 | 1.94 |
| Licence | MIT | MIT OR Apache-2.0 | MIT OR Apache-2.0 | MIT |
| GitHub | 21,569 stars, 115 open issues and PRs, pushed 2026-11-21, 5,836 commits | 39,882 stars, 932 open, pushed 2026-11-22, 7,261 commits | 32,869 stars, 106 open, pushed 2026-11-22 | 3,369 stars, 26 open, pushed 2026-11-19 |
| crates.io downloads, last 90 days | 2,072,229 | 1,473,638 | 465,986 | 21,823 |
| Who maintains it | one primary author (README FAQ is written by him in the first person [V]) plus regular contributors; sponsor-funded | "a small team of fulltime engineers" (README [V]) | volunteer maintainers; the two-year release gap is the signal | one primary author [R] |
| Reactivity | fine-grained signals; a component function runs once and bindings update single DOM nodes [V README] | signals for state, but updates re-run the component and diff a virtual DOM against compiled templates [V Leptos README's description, R] | virtual DOM, component re-render | fine-grained signals |
| CPU score (lower is better; vanilla JS = 1.00) | 1.25 (v0.7.0) | 1.27 (v0.7.2) | 1.49 (v0.23.0; hooks variant 1.88) | 1.30 (v0.9.0-beta.2) |
| Create 10,000 rows, median | 261.9 ms | 259.3 ms | 324.6 ms | 255.5 ms |
| Benchmark app compressed size / first paint | 48.8 KB / 233 ms | 114.9 KB / 536 ms | 56.8 KB / 260 ms | 47.2 KB / 219 ms |
| My app, brotli (section 1.3) | 96.9 KB | 140.2 KB | not built | not built |
| SSR, hydration | yes: streaming SSR with `<Suspense>`, hydration, `leptos_axum` 0.8.10 | yes: `dioxus-fullstack`, streaming, hydration | yes | yes |
| Islands | yes: `islands` feature and `#[island]`; the book reports 24 KB with no islands, 166 KB with one, 274 to 355 KB fully hydrated, all uncompressed [V] | no islands mode [R] | no | no |
| Router | `leptos_router` 0.8.17: nested routes, typed `path!` segments, lazy routes | `dioxus-router`: a `Routable` enum with layouts | `yew-router` 0.20.0 | `sycamore-router` 0.9.4 |
| WASM code splitting | `#[lazy]` and `#[lazy_route]`, built with `cargo leptos ... --split`, behind the `lazy` feature in 0.9 [V book, release notes]. Uses `wasm_split_cli_support` 0.2.5 (2026-11-06) | `#[wasm_split("/path")]` per route, built by `dx` [V release post]; `wasm-split-cli` 0.7.10 | none | none |
| Async | `Resource`, `Suspense`, `Action`; futures on the JS microtask queue through `wasm-bindgen-futures` | `use_resource`, `use_future`, suspense | `use_future`, suspense | resources |
| Workers | nothing built in that we need; plain `web-sys` workers. `leptos_workers` 0.3.0 has 331 downloads in 90 days | nothing built in | `yew-agent` 0.5.0 | nothing |
| Dev loop | CSS hot reload and live reload in `cargo-leptos` [V]; view-macro hot reload exists but its own script says it needs the `nightly` feature [S]; with Trunk, rebuild and reload | `dx serve` with RSX hot reload; Rust hot-patching ("subsecond") behind `--hotpatch`, described as experimental in the README [V] | Trunk rebuild and reload | Trunk rebuild and reload |
| Testing | reactive code runs natively under `cargo test`; `wasm-bindgen-test` 0.3.80 in a headless browser; Playwright end to end (the `cargo leptos end-to-end` command wraps it [V]) | same shape; SSR string snapshots [R] | same | same |
| Headless components | thin. `thaw` 0.4.8 last released 2025-08 with a 0.5.0-beta from 2025-05 never finished; `biji-ui` 0.5.0 and `radix-leptos` 0.9.0 have under 200 downloads in 90 days; `floating-ui-leptos` 0.6.0 (2025-11) for positioning [V crates.io] | first-party "Dioxus Primitives": 28 unstyled components with keyboard and ARIA support, plus a copy-in styled set [V release post]. The crates.io name `dioxus-primitives` is a 0.0.0 placeholder; they are installed through `dx` | small | small |
| Accessibility help from the framework | none specific; you write ARIA by hand | the primitives above | none | none |
| i18n crates | `leptos_i18n` 0.6.3 (2026-11-09), `leptos-fluent` 0.3.1 (2025-12-29) | `dioxus-i18n` 0.6.0 (2026-10-12), Fluent based | few | few |
| Beyond the browser | Tauri 2.12.7 wraps the same WASM UI in the system webview, with the engine crate compiled natively | webview desktop and mobile shells built by `dx`; a native renderer (Blitz 0.3.0-beta.4) that the 0.7 post calls "still considered a work in progress" [V] | Tauri | Tauri |
| CSP posture of generated glue [M] | no `eval`, no `new Function`; imports the `innerHTML` setter (static templates) | contains `new Function(...)` (its `eval` bridge) and `innerHTML` setters in its interpreter | not checked | not checked |
| Builds with only cargo + wasm-bindgen CLI | yes, first try | yes, after the two workarounds in section 1.2 | not tried | not tried |

### 2.2 Other contenders checked

| Crate | Latest (crates.io [V]) | Verdict |
|-------|------------------------|---------|
| `xilem_web` | 0.4.0 (2025-10-29), 226 downloads in 90 days | research project; not a base for a product |
| `mogwai` | 0.8.0 (2026-09-26), 524 downloads | active, tiny community |
| `silkenweb` | 0.10.0 (2025-05-24), 269 downloads | fastest Rust DOM library in the benchmark file (score 1.12) but one maintainer and no ecosystem |
| `dominator` | 0.5.38 (2024-08-22) | stable, slow-moving, score 1.23; no router, no SSR |
| `sauron` | 0.70.0 (2025-01-27) | score 3.05; out |
| `kobold`, `perseus` | last released 2023 | dead |
| `egui` 0.37.0, `slint` 1.19.0, `iced` 0.14.0, `makepad-widgets` 1.0.0, `freya` 0.5.3 | active | they paint to a canvas or a native surface. No DOM means no native text selection, IME, find-in-page, browser accessibility tree or sandboxed iframe for mail. Wrong tool for a mail client |

No newer framework displaces the top two as of 2026-11.

### 2.3 A caution from the closest prior art

Stalwart, the Rust mail server, had a Leptos web admin (`stalwartlabs/webadmin`: Rust, Leptos, `Trunk.toml`, Tailwind). The repository **was archived on 2026-04-22** with a notice that the UI moved to `stalwartlabs/webui`, "a from-scratch rewrite" [V]. The replacement's `package.json` is React 19.3, TypeScript 6.0, Vite 8.3, Tailwind 4.3, fourteen Radix UI packages, `cmdk`, TanStack Query and i18next [V]. I did not find their stated reasons. The plain reading is that a small Rust team found the component and tooling ecosystem on the JavaScript side worth a rewrite. That is the real cost of the Rust/WASM choice and section 2.4 prices it.

### 2.4 The honest alternative: a TypeScript UI over a Rust/WASM core

Shape: the sync engine, store, sanitizer and search stay in Rust in a worker exactly as proposed below; the main-thread UI is Solid or React.

| | TypeScript UI | Rust/WASM UI (Leptos) |
|---|---|---|
| First-load UI code | Solid's benchmark app is 4.5 KB compressed, React's 51.4 KB [V] | 48.8 KB for the same app; 97 KB for my routed list [V, M] |
| Raw DOM speed | Solid 1.11, Svelte 1.19 | Leptos 1.25; the difference is the WASM-to-JS boundary on every DOM call |
| Headless, accessible components | Radix, React Aria, Ark, TanStack Virtual: mature | must be written in-house on native `popover`, `<dialog>`, invoker commands (all Baseline now, section 6.1) |
| Rich-text compose editor | ProseMirror, Tiptap, Lexical | none of comparable quality exists in Rust. A Rust UI still embeds one of these |
| Types across the worker boundary | generated (`tsify` 0.5.8) and drift-prone | one `kin-proto` crate compiled into both sides |
| Toolchain and supply chain | cargo and npm; hundreds of transitive npm packages in the build | cargo only (182 crates in the Leptos lockfile [M]) |
| Contributors | large pool | small pool |
| Reuse in a native shell | UI reused through a webview | same |

Verdict: **stay with Rust/WASM for the UI, because the owner asked for it and because one language across server, engine and UI is a real maintenance win for a small team.** The alternative does not lose on technical merit; it loses on the stated requirement and on supply-chain surface. Be explicit about the JavaScript that will exist anyway, and keep it small, vendored and pinned:

1. the editor island: Tiptap 3 on ProseMirror in a sandboxed frame, with a `yrs` replica, the binding and the undo manager compiled from Rust (`kin-doc-pm`) running inside it (collab.md D7, D8, D19; the owner approved the island). One editor build serves mail compose, notes and documents. Compose uses the island from the first mail release rather than only when documents ship, as collab.md §5.2 suggests, because replying and forwarding put hostile HTML into the editor;
2. the PDF.js viewer island, also sandboxed (collab.md D10, owner-approved);
3. the mail frame bootstrap (about 2 KB, section 5);
4. the service worker (a few KB; a WASM service worker pays compile time on every cold start);
5. the plugin SDK (plugin authors write JavaScript or anything that compiles to WASM).

The islands are vendored as built, checksummed bundles; no npm runs in Kin's own build (conventions.md §8.2).

If the in-house component work in section 9 proves too slow, the fallback is to swap the UI crate for a TypeScript one. The worker protocol in section 13 is the seam that makes that swap possible, so it should be treated as a stable interface from day one.

### 2.5 Recommendation

**Leptos, client-side rendered, with a static HTML shell.** Reasons, in order of weight:

1. Smallest output of the two viable options and the lowest per-frame cost, measured in the same app (section 1).
2. Fine-grained updates suit a mail list: one flag change updates one class on one row, with no diff of the window.
3. Its generated glue has no `eval` path, which matters for the CSP in section 8.6.
4. It builds with nothing but cargo and the wasm-bindgen CLI, so the build can be our own xtask.
5. 0.9 is at rc1, its notes describe it as "mostly compatible", and my app built on it unchanged [V, M].

Why Dioxus loses despite better tooling: the size and frame-cost gap [M]; `new Function` in the glue [M]; a 0.8 line that rewrote "template and rendering internals" in alpha.2 [V], which is churn during our first year; and its best features (hot-patching, splitting, component install) all require the `dx` CLI. Its first-party primitives are the one thing we will miss.

Why not SSR, hydration or islands: after the first visit the service worker serves the shell and the data comes from the local replica, so server rendering has nothing to add; private mail cannot be cached at a CDN; and islands are designed for mostly static pages. A static `index.html` with the frame of the app and skeleton rows gives a first paint before any WASM arrives.

Risks accepted with Leptos: one primary author; a thin component ecosystem; `cargo-leptos` does not serve client-only apps, so splitting needs our own integration of `wasm_split_cli_support`; Trusted Types needs work (section 8.6).

### 2.6 Build tooling

**Plain cargo with a `cargo xtask`.** Steps of `cargo xtask dist`:

1. `cargo build --release --target wasm32-unknown-unknown` for each WASM crate (`kin-web`, `kin-engine-worker`, `kin-sanitizer`).
2. Run wasm-bindgen **as a library** (`wasm-bindgen-cli-support`, pinned in the xtask's `Cargo.toml` to the same version as `wasm-bindgen`). This ends the CLI/crate mismatch class of failure, including the 0.2.127 against 0.2.128 problem in section 1.5.
3. Optionally `wasm-opt -Oz` (the `wasm-opt` crate 0.133.0 was published 2026-11-21 after a gap since 2024 and builds binaryen 133 from source in under a minute [M]). `cargo-leptos` uses `-Oz --enable-bulk-memory --enable-nontrapping-float-to-int` by default [V]. Keep the optimised file only if it is smaller after brotli: in §1.8 it rarely is [M].
4. Content-hash every file, write `asset-manifest.json`, generate the service worker precache list, emit `.br` and `.gz` next to each file.
5. Fail the build when a bundle exceeds its budget (section 10).

`cargo xtask dev` watches, rebuilds with a fast profile, and tells the page to reload. Trunk 0.22.2 can stand in for the UI crate alone, installed as a prebuilt binary since its source needs rustc 1.96.1. conventions.md §8.2 asks for one build script (`scripts/build-web.sh`, after `mosaic`); make it a one-line wrapper around `cargo xtask dist` so both hold.

Strongest alternative: Trunk for everything. It handles wasm-bindgen and wasm-opt versions for you and has a worker asset type [R], but our service worker precache, the multi-crate split and the separately served mail frame document are all outside its model.

Pin `wasm-bindgen` exactly (`=0.2.130`) in the workspace so that a `cargo update` cannot move it without the xtask moving too.

---

## 3. Local-first sync engine

### 3.1 How the fast clients work

| Product | Local replica | Mutations | Sync | Source |
|---------|---------------|-----------|------|--------|
| **Fastmail** (web) | IndexedDB, one object store per JMAP type, in a **SharedWorker** that acts as a local JMAP server to the app and a JMAP client to the real server. Per-store metadata: `hasAllRecords`, `serverState`, `lastModSeq`, `highestPurgedModSeq`. Custom `EmailMailboxes` index keyed `[mailboxId, removedModSeq, addedModSeq]` for list queries, and an `EmailSearch` store keyed `[token, emailId]` for full text | Hybrid log: an ordered list of changed records, each with a compact patch back to the last known server state. A record edited back to server state leaves the log. Conflicts: "Last write wins", "All updates are patches" | `/changes` per type, EventSource push held open by the shared worker. Staged download: all ids, then headers for all, then bodies for pinned and recent | [V] fastmail.com/blog/offline-architecture, /offline-sync, /offline-mail-storage (December 2024) |
| **Superhuman** | WebSQL for metadata and content, CacheStorage for code and attachments (2016 design) | Every action is a "modifier" with a synchronous pure `modify(thread)` and an idempotent async `persist()`. One queue per thread, saved to disk, retried, rolled back by recomputing cache plus remaining modifiers. One process persists for all tabs | Gmail API | [V] blog.superhuman.com/architecting-a-web-app-to-just-work-offline-part-1 |
| **Linear** | Whole workspace in IndexedDB, loaded into an in-memory object graph | Local change applied at once, queued as a transaction | Full bootstrap once, then deltas from a persisted `lastSyncId`; a sync server tails the database log | [S] third-party write-ups and reverse-engineering notes only |
| **Notion** | SQLite WASM on OPFS with the SyncAccessHandle pool VFS, in a dedicated worker of the one "active tab"; a SharedWorker routes other tabs' queries to it; a never-released Web Lock per tab detects tab close | n/a (cache) | Raced against the network on slow devices; WASM loaded asynchronously so it does not block first paint. Result: navigation 20% faster. Earlier multi-tab writes through the other OPFS VFS **corrupted databases** | [V] notion.com/blog/how-we-sped-up-notion-in-the-browser-with-wasm-sqlite |
| **Figma** | Document copy in memory | Applied locally at once; per-property last-writer-wins decided by server order; while a local change is unacknowledged, conflicting server values are ignored; client-generated ids; fractional indexing for order | WebSocket; on reconnect, download a fresh copy and reapply offline edits | [V] figma.com/blog/how-figmas-multiplayer-technology-works |
| **Proton Mail** (web) | Decrypted cache in memory; optional encrypted search index in IndexedDB | Optimistic | Polls an event log by event id | [R] |
| **Tuta** | Offline store only in desktop and mobile apps (encrypted SQLite); web keeps a session cache | Optimistic | Entity event batches | [R] (the blog URL I tried returned 404) |
| **Mailspring** | A C++ sync process per account writes SQLite; the UI observes the database | Tasks queued in the database | IMAP | [R] |
| **Mimestream** | Native macOS app with a local store over the Gmail API | Optimistic | Gmail history ids | [R] |

What they share, and what we copy:

1. The UI reads only from a local store. The network never sits between a click and a paint.
2. A mutation is applied locally first, recorded in a durable queue, and replayed to the server in order.
3. Server truth and pending local changes are kept apart, so a rollback is "recompute the view", not "undo by hand".
4. Sync is delta-based from a persisted cursor, with a full resync path that never discards the cache first.
5. One writer per profile, whatever the number of tabs.

### 3.2 The sync loop on JMAP

Section numbers refer to RFC 8620 unless marked 8621; I confirmed each against the RFC text today [V].

**Session.** Fetch the session resource (section 2). Keep `apiUrl`, `downloadUrl`, `uploadUrl`, `eventSourceUrl`, `state`, and from `urn:ietf:params:jmap:core`: `maxSizeUpload`, `maxConcurrentUpload`, `maxSizeRequest`, `maxConcurrentRequests`, `maxCallsInRequest`, `maxObjectsInGet`, `maxObjectsInSet`. Every API response carries `sessionState` (section 3.4); when it differs from the stored one, refetch the session. This is also how a VAPID key rotation is noticed (RFC 9749 section 5).

**Cold start for mail**, one request, chained with result references (section 3.7):

```json
{"using":["urn:ietf:params:jmap:core","urn:ietf:params:jmap:mail"],
 "methodCalls":[
  ["Mailbox/get",{"accountId":"A"},"m"],
  ["Email/query",{"accountId":"A","filter":{"inMailbox":"INBOX_ID"},
     "sort":[{"property":"receivedAt","isAscending":false}],
     "collapseThreads":true,"position":0,"limit":50,"calculateTotal":true},"q"],
  ["Email/get",{"accountId":"A","#ids":{"resultOf":"q","name":"Email/query","path":"/ids"},
     "properties":["threadId"]},"t"],
  ["Thread/get",{"accountId":"A","#ids":{"resultOf":"t","name":"Email/get","path":"/list/*/threadId"}},"th"],
  ["Email/get",{"accountId":"A","#ids":{"resultOf":"th","name":"Thread/get","path":"/list/*/emailIds"},
     "properties":["id","blobId","threadId","mailboxIds","keywords","size","receivedAt",
                   "from","to","subject","preview","hasAttachment"]},"e"]
 ]}
```

Then, in the background and resumable: (1) page `Email/query` over all mail, newest first, ids only; (2) `Email/get` header properties in batches of `maxObjectsInGet`; (3) bodies for the cache window with `fetchHTMLBodyValues`, `fetchTextBodyValues` and a `maxBodyValueBytes` cap (8621 section 4.2). This is Fastmail's staging [V].

**Sealed accounts** (the default, assumption 3) keep this loop and change its contents. In e2ee.md's draft the readable Email properties are only RFC 8621's metadata set (`id`, `blobId`, `threadId`, `mailboxIds`, `keywords`, `size`, `receivedAt`), plus a `sealed` property that carries a sealed summary of about 1 KiB inline, so that a list page still takes one round trip (e2ee.md §7.4, read as a draft today). So the last `Email/get` above asks for the metadata set plus `sealed`; the engine opens each summary to get sender, subject and preview before writing the row. Consequences for the client: the server can sort only by `receivedAt` (other orders are local SQL); text filters in `Email/query` are refused (e2ee.md §6.6), so search is always local (§3.7); `threadId` is still assigned by the server with a blind index, so threads need no client work.

**Steady state.** For each data type keep the last `state` string in the same SQLite transaction as the data it describes.

| Trigger | Action |
|---------|--------|
| Push `StateChange` (section 7.1): `{"@type":"StateChange","changed":{"A":{"Email":"s9","Mailbox":"s4"}}}` | For each type whose state differs from the stored one, run the delta below. Coalesce events that arrive mid-sync |
| Delta for a type | `Foo/changes {sinceState, maxChanges}` (section 5.2), then in the same request `Foo/get` with `#ids` pointing at `/created` and at `/updated`. Loop while `hasMoreChanges`. Delete `destroyed`. For mailboxes, use `updatedProperties` (8621 section 2.2) to fetch only counts when only counts changed |
| `cannotCalculateChanges` | Re-list ids for the type, diff against the local id set, fetch what is missing, delete what is gone. Keep serving the old cache meanwhile |
| A list view is open and its mailbox is not fully replicated | `Email/queryChanges {sinceQueryState, upToId, maxChanges, calculateTotal}` (section 5.6); apply `removed` then `added`. On `tooManyChanges` or `cannotCalculateChanges`, rerun `Email/query` for the window using `anchor` and `anchorOffset` (section 5.5) |
| A list view is open and its mailbox is fully replicated | No server query at all: the list is a local SQL query, refreshed by the delta above |
| Tab becomes visible, network returns, or 60 s since the last event | Run the delta for all types once (cheap when nothing changed) |

**Transport.** The engine talks to the server through one `Transport` trait with two implementations, chosen from the session resource (decision 6):

1. **WebSocket** (RFC 8887) when the session has `urn:ietf:params:jmap:websocket`: `new WebSocket(url, "jmap")`, one socket for `Request`/`Response` and push. After connecting, send `WebSocketPushEnable {dataTypes: null, pushState}` with the last `pushState` (RFC 8887 section 4.3.5) so the server replays what changed while the socket was down. RFC 8887 section 4.1 requires the handshake request to be authenticated. A browser cannot set `Authorization` on it, but with the backend-for-frontend session (decision 12) the same-origin handshake carries the session cookie; the server must check `Origin` on the upgrade (cross-site WebSocket hijacking) and close with 1008 when the session ends (jmap.md §4.11). jmap.md D10 already makes this the WASM client's transport.
2. **HTTP**: `POST` to `apiUrl` for calls, and the event source (RFC 8620 section 7.3) for push. Use it where WebSocket is not offered, or is cut by a proxy or CDN in front of Kin, and as the fallback everywhere. In serverless mode cloud.md recommends WebSocket through API Gateway rather than an event source held in Lambda, for cost (cloud.md, "Reading" under its Lambda table); collab.md D18 uses this HTTP binding first for its document relay. Read the event source with `fetch` and a streaming body rather than the `EventSource` class, because that gives control over ping timeouts and reconnects. With the cookie session the class would also work, since it sends cookies same-origin. URL template variables: `types` (a list or `*`), `closeafter=no`, `ping=60`. Parse `event: state` and `event: ping`, and send `Last-Event-ID` on reconnect. If the server ends the stream (`closeafter=state`, or a platform time limit), reconnect at once.

On either transport, treat a missed ping as a dead connection. Reconnect with exponential backoff and jitter (1 s doubling to 60 s), and immediately on `online` and on `visibilitychange` to visible. `navigator.onLine` is a hint only; Superhuman built its own detector because it over-reports online [V]. Whatever the transport, a gap is always repaired by `/changes` from the stored state, so lost pushes cost latency, never data (the pattern inspiration.md §5.4 recommends for the message-bus fan-out of R18).

**Mutations.** `Foo/set` with `update` as a `PatchObject` (section 5.3): `{"update":{"E1":{"keywords/$seen":true,"mailboxIds/INBOX_ID":null,"mailboxIds/ARCHIVE_ID":true}}}`. Do not send `ifInState` on mail mutations: it guards the whole type and mail state changes constantly, so almost every call would fail with `stateMismatch`. Property-level patches give last-writer-wins per property, which is what Fastmail and Figma do. For contacts, events and tasks (notes are CRDT documents, §3.6), use per-object preconditions when the server offers `draft-ietf-jmap-conditional-03` (a per-object "If-Match" built on PatchObject [V abstract]).

**Creation ids.** A locally created record gets a temporary id; the `/set` response's `created` map gives the server id; one transaction rewrites the row and every queued operation that referenced it. Within one request, later calls refer to it as `#tmpId` (section 5.3).

**Retries are not idempotent in JMAP.** If the response to an `Email/set` create is lost, a blind retry duplicates the message. Before retrying a create whose outcome is unknown, look for it: the client sets the `Message-ID` on drafts, so `Email/query` on that header finds it; for sends, `EmailSubmission/query` by `emailIds`. A server-side idempotency key would be cleaner and is worth raising with whoever owns the server design.

**Relevant drafts** (JMAP working group page, read today [V]): `calendars-34` is in the RFC Editor queue; `tasks-07`, `filenode-22` (files), `blobext-05` (chunked blobs, obsoletes RFC 9404), `conditional-03`, `emailpush-05`, `object-history-04`, `refplus-02`, `metadata-05`, `mail-sharing-02` are working-group documents; `draft-coffey-jmap-undelete-00` is an individual draft. Published and usable now: RFC 8620, 8621, 8887, 9404 (blobs), 9425 (quotas), 9610 (contacts), 9661 (Sieve), 9670 (sharing), 9749 (VAPID).

### 3.3 Local store: SQLite on OPFS

| | SQLite WASM on OPFS | IndexedDB through Rust crates |
|---|---|---|
| Crates today [V crates.io] | `rusqlite` 0.43.0 (2026-11-15; switches to `sqlite-wasm-rs` on wasm32 by default feature `ffi-sqlite-wasm-rs` [V README]), `sqlite-wasm-rs` 0.6.3 (2026-11-10), `sqlite-wasm-vfs` 0.3.0 (2026-09-20) | `indexed_db_futures` 0.6.4 (2025-05), `idb` 0.6.5 (2025-12), `indexed-db` 0.5.0 (2026-05), `rexie` 0.6.2 (2024-08) |
| Works on wasm32-unknown-unknown | yes, built and run here (section 1.6) with the 0.41/0.5.5/0.2.0 set | yes [R]; not built here |
| Queries | SQL, composite indexes, FTS5 (enabled in the crate's build flags [V `build.rs`]), R-Tree, JSON | key ranges on one index at a time; joins, sorts and full text by hand (Fastmail's two custom stores) |
| Speed | 100,000 rows with full text in 0.43 s; list page 0.1 ms [M] | slower bulk writes; structured clone per record [R] |
| Where it can run | dedicated worker only (sync access handles) [M] | window, dedicated, shared and service workers |
| Cross-origin isolation needed | no, with `opfs-sahpool`. The plain `opfs` VFS needs SharedArrayBuffer and so COOP/COEP [V sqlite.org] | no |
| Concurrency | one connection per database with `opfs-sahpool` [V sqlite.org] | transactions across contexts |
| Cost | 338 KB brotli in the worker bundle [M] | a few KB |
| Shared with a native shell | same schema and queries through `rusqlite` on a real file | none |
| Encryption at rest | page-level through the crate's `sqlite3mc` or `sqlcipher` features [V docs.rs] | per-value, by hand |

VFS facts from sqlite.org [V]: `opfs-sahpool` arrived in SQLite 3.43, is worker-only, needs no COOP/COEP, is "easily the highest OPFS performance", works on "all major browsers released since March 2023", does not support multiple simultaneous connections, and since 3.50 has `pauseVfs()`/`unpauseVfs()` to hand its file handles to another context. The Rust port exposes the same as `OpfsSAHPoolUtil::pause_vfs()` and `unpause_vfs()`, plus `import_db`, `export_db` and `clear_all` [V crate source]. A newer `opfs-wl` VFS (3.53) uses Web Locks but belongs to the SharedArrayBuffer family.

**Recommendation: SQLite on `opfs-sahpool`.** The alternative, IndexedDB in a SharedWorker, is proven on JMAP by Fastmail and has the simplest lifecycle. It loses because every list order, filter and search has to be designed as a hand-maintained index, and because none of that work carries to a desktop or mobile shell. Hide the store behind a `Store` trait regardless.

Fallbacks, in order: (1) no OPFS or no sync handles (some private modes [R]): SQLite on the in-memory VFS, session-only, with a visible "nothing is kept on this device" state; (2) `relaxed-idb` VFS from the same crate, which preloads the whole database into memory and supports only `synchronous=off` [V crate source], acceptable for a headers-only cache under about 50 MB. Do not write a second, native IndexedDB backend.

Schema sketch (the row payload is a binary structured document, matching the owner's server-side idea; `postcard` 1.2.0 is the encoding):

```sql
CREATE TABLE type_state(account TEXT, type TEXT, state TEXT, has_all INTEGER, PRIMARY KEY(account, type));
CREATE TABLE mailbox(account TEXT, id TEXT, parent_id TEXT, name TEXT, role TEXT, sort_order INTEGER,
                     total INTEGER, unread INTEGER, my_rights BLOB, PRIMARY KEY(account, id));
CREATE TABLE email(account TEXT, id TEXT, thread_id TEXT, received_at INTEGER, size INTEGER,
                   flags INTEGER, doc BLOB /* postcard: addresses, subject, preview, keywords, parts */,
                   body_state INTEGER, PRIMARY KEY(account, id)) WITHOUT ROWID;
CREATE TABLE email_mailbox(account TEXT, mailbox_id TEXT, received_at INTEGER, email_id TEXT,
                   thread_id TEXT, unread INTEGER,
                   PRIMARY KEY(account, mailbox_id, received_at DESC, email_id)) WITHOUT ROWID;
CREATE TABLE email_body(account TEXT, email_id TEXT, part_id TEXT, kind INTEGER, content BLOB,
                   PRIMARY KEY(account, email_id, part_id)) WITHOUT ROWID;
CREATE VIRTUAL TABLE email_fts USING fts5(subject, sender, recipients, body,
                   content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2', prefix='2 3');
CREATE TABLE pending_op(seq INTEGER PRIMARY KEY, account TEXT, type TEXT, id TEXT, kind INTEGER,
                   patch BLOB, inverse BLOB, undo_group INTEGER, attempts INTEGER, last_error TEXT);
CREATE TABLE blob_cache(account TEXT, blob_id TEXT, size INTEGER, last_used INTEGER, pinned INTEGER,
                   PRIMARY KEY(account, blob_id));
```

"Default folder is the address it came in to" needs nothing special in the client beyond ordinary JMAP mailboxes; the folder tree should be able to group mailboxes by recipient address and domain.

### 3.4 One engine for many tabs

Constraint, measured in section 1.7: the store must sit in a dedicated worker, and a SharedWorker can neither hold it nor spawn the worker that does. `opfs-sahpool` allows one connection. So exactly one tab owns the engine.

Design:

1. **Leader election with Web Locks** (Baseline since 2022 [V]): every tab requests `navigator.locks.request("kin:engine:" + profile, {mode: "exclusive"}, ...)`. The tab that gets the lock starts the engine worker and holds the lock until it unloads.
2. **Followers proxy.** Requests and events travel on `BroadcastChannel("kin:rpc:" + profile)` (structured clone; fine for row windows of a few KB). Where a SharedWorker exists (Baseline since 2026-05-05, when Chrome for Android 148 shipped it [V web-features]), use it as a switchboard that hands each follower a direct `MessagePort` to the leader's worker, which allows transferable buffers.
3. **Leadership follows visibility.** When the leader tab is hidden and another tab is visible, the leader closes the database, calls `pause_vfs()`, releases the lock, and the visible tab takes over. This keeps the engine out of throttled or frozen background tabs, and matches Notion's "active tab".
4. **Crash and close.** The lock is released when the tab dies; the next waiter becomes leader and replays any request that had no reply. Followers resend after a 2 s heartbeat gap.
5. **Version skew.** Every message carries the protocol version and build id. The newest build always wins leadership; an older tab that cannot speak the leader's protocol shows "Reload to update" and stops issuing mutations.

Strongest alternative: put network, sync and tokens in a SharedWorker and only file I/O in the leader's worker. It keeps push alive regardless of which tab leads, but every database call becomes a cross-thread message and a frozen leader still stalls everything. Rejected for v1.

To verify in a spike before committing: how Chrome's tab freezing and discarding treat a hidden tab that holds a Web Lock and OPFS sync handles, and the same on iOS Safari. `navigator.locks.request(..., {steal: true})` exists as a last resort, but the old worker's file handles are only released when it is terminated.

### 3.5 What is cached

| Data | Default | Size guide |
|------|---------|-----------|
| Mailboxes, identities, settings | all | KB |
| Message metadata and header text, indexed for search | all mail | about 300 bytes per message with full-text index [M]; 100,000 messages = 30 MB |
| Bodies (text and sanitized HTML source), body text indexed | last 30 days, plus flagged, drafts, and anything opened; LRU within a budget (500 MB desktop, 150 MB mobile, user-adjustable; "keep everything" as an option) | Fastmail reports bodies of "hundreds of kilobytes" for some HTML mail [V] |
| Inline images referenced by cached bodies | with the body | |
| Attachments | on demand, LRU file cache in OPFS (1 GB desktop, 200 MB mobile) | |
| Calendar events, contacts, tasks, notes | all (events: full for one year either side, older on demand) | 10,000 contacts are "only a few megabytes" [V Fastmail] |
| Drive | the whole folder tree as metadata; file content on demand or pinned "available offline" | |

### 3.6 Optimistic changes, undo, outbox, conflicts

- **Two layers.** `email` holds server truth. `pending_op` holds ordered local operations, each with its patch and the inverse patch. The values the UI queries are truth with pending operations applied, materialized into the same row's view columns inside the transaction that changes either side. Rollback is: delete the operation, recompute the affected rows.
- **Squashing** as Fastmail does [V]: a second edit to a record already queued merges into the first; an edit that returns a record to server truth removes it from the queue.
- **Undo.** Each user action is an undo group. The toast offers Undo for 5 to 10 s (and `z` after that from an undo stack). Undo applies the inverse locally and, if the operation was already sent, queues the inverse for the server.
- **While an operation is pending**, server values for the same property are stored as truth but do not override the view, which is Figma's rule [V].
- **Failure.** `notUpdated`, `notCreated`, `notDestroyed` carry a `SetError`; drop the operation, recompute, and tell the user what did not happen and why (`overQuota`, `forbidden`, `tooLarge`, `notFound`).
- **Outbox.** A draft is saved locally at once with its attachments as local blobs. States: `queued`, `uploading`, `draft-created`, `held` (undo-send window, default 10 s, works offline), `submitting`, `sent`, `failed`. Sending is `EmailSubmission/set` with `onSuccessUpdateEmail` to move the draft to Sent and clear `$draft` (8621 section 7.5). Where the server reports `undoStatus: "pending"` (8621 section 7), a server-side cancel is also possible.
- **Conflicts by type** (aligned with collab.md D15 and §8.6; offline.md owns the general merge semantics of R16):

| Data | Rule | Works sealed? |
|------|------|---------------|
| Mail keywords and mailbox membership | Per-property `PatchObject`, last writer wins per property | yes: these are readable metadata in e2ee.md's draft (D4) |
| Drafts edited on two devices | Keep both; the later one is marked "conflicted copy" | yes |
| Tasks, events, contacts | Read the server version, merge three ways per property against the cached base (the last synced server version, kept in the row), write back conditionally (`ifInState`, or per-object conditions from `draft-ietf-jmap-conditional-03` where offered), retry on `stateMismatch`; a property changed on both sides keeps the later local change and records the other in the object's history | yes: the client does the merge because the server cannot patch sealed content (collab.md §8.6) |
| Notes and documents | CRDT documents on the document relay: the authoritative `yrs` 0.28.2 replica in the engine, a second replica inside the editor island (collab.md D2, D8); offline edits are an outbox of sealed updates, merged on reconnect. A write sealed under an epoch that advanced while offline is refused and re-sealed by re-wrapping only its content key (e2ee.md D24) | yes |
| Files | Content-addressed blobs; a rename or move that loses is kept as a conflicted copy | yes |
| Folder tree, mailboxes | Server-authoritative; queued calls with state conditions replayed in order (collab.md §8.3) | yes |

### 3.7 Local search

FTS5 in the same database, with `unicode61 remove_diacritics 2` and prefix indexes so that typing "inv" matches at once. A contentless table (`content=''`, `contentless_delete=1`) avoids storing text twice. For CJK, pre-segment text in the worker with `Intl.Segmenter` (present in workers [M], Baseline widely available since 2026-10 [V]) and index the segments. Query syntax (`from:`, `in:`, `has:attachment`, quoted phrases) is parsed in Rust into an FTS5 expression plus SQL predicates. Order by date, not `rank`: ranked queries on broad terms cost 25 ms at 100,000 rows [M].

For hosted accounts, do as Fastmail does: try the server first when online for scopes the local index does not cover (bodies outside the cache window, attachments' text), and merge the results. Say so in the UI when results are local only. Sealed accounts have no server search (e2ee.md §6.6). There, e2ee.md D13 adds sealed index segments that one device publishes and others download, so that a new device does not rebuild the whole index; the engine imports them into the same FTS5 table.

Alternative: `tantivy` 0.27.0. It is a full search engine with its own storage layer and no browser persistence story; too heavy next to FTS5 that we already ship.

### 3.8 Encryption of the cache, sign-out, wipe

Threat model, stated plainly: this protects against another origin, against a casual look at the profile directory, and it makes sign-out a real wipe. It does **not** protect against malware running as the user or against script injected into our own origin. Disk encryption is the operating system's job.

- A random 256-bit database key encrypts SQLite pages (the crate's `sqlite3mc` feature) and cached blobs (`chacha20poly1305` 0.11.0).
- That key is stored only wrapped by a **non-extractable** AES-GCM `CryptoKey` kept in IndexedDB (a `CryptoKey` survives structured clone without exposing its bytes). The engine unwraps it at start and keeps it in WASM memory.
- Sign-out: stop the engine, close the database, `clear_all()` on the VFS and remove the OPFS directory, delete the key store, delete data caches, destroy the JMAP `PushSubscription` and call `pushManager.unsubscribe()`, and tell all tabs over BroadcastChannel. Then navigate to Kin's `/auth/logout`: the server ends its session, revokes the refresh token it holds and redirects to the hub's `end_session_endpoint` (`/Users/carter/Code/kith/spec/07-oidc.md:24`). The server answers the post-logout page with `Clear-Site-Data: "storage"` as a second line.
- Revocation: a Kith refresh token becomes invalid "as soon as the device that logged in is revoked" (`07-oidc.md:362`). With the backend-for-frontend session the server is the one that refreshes. When the hub refuses, the server answers the next API call or socket upgrade with 401 and a reason code; the client locks, and wipes if tenant policy says "wipe on revoke".
- Sealed accounts (assumption 3) make this layer load-bearing, because the cache holds plaintext the server never had. The local database key is then wrapped by the account ring's `local` wrap (e2ee.md §5.5, draft) as well as by the device key. Device key custody and the optional "unlock with passkey" policy are in §8.8.

### 3.9 Quotas and eviction

From MDN, read today [V]: Chrome allows an origin up to 60% of the disk; Firefox the smaller of 10% of the disk or 10 GiB in best-effort mode; Safari about 60% for browser apps. Eviction is least-recently-used by origin and **all or nothing** ("all of its data, not parts of it"). Safari with tracking prevention deletes script-written storage of an origin that has had no user interaction in seven days of browser use. `navigator.storage.persist()` is auto-decided in Chromium and Safari and prompts in Firefox.

Rules that follow: call `persist()` after the first successful sign-in; size the body and attachment budgets from `estimate()`; on `QuotaExceededError` shrink the body cache and retry; treat "the cache is gone" as an ordinary cold start; never let an unsent message or unsynced edit exist only locally without a visible "not yet saved to the server" marker.

---

## 4. Threading model

No shared memory. Each box is its own single-threaded WASM instance (or plain JS), and they talk by messages.

| Context | Runs | Never does |
|---------|------|-----------|
| **Main thread** (`kin-web`, Leptos) | Rendering, input, focus and keyboard handling, routing, command palette matching over at most a few thousand commands, theme application, the host side of the mail frame and of the editor island (compose itself runs in the island) | Network calls to JMAP, JSON parsing of server responses, SQL, sanitizing, search, hashing, anything over about 2 ms |
| **Engine worker** (dedicated, in the leader tab; `kin-engine-worker` over `kin-sync`) | JMAP client over the cookie session (no tokens in the browser, decision 12), sync loop, push stream, SQLite store, FTS, optimistic queue, outbox, ring keys of sealed accounts (§8.8), decryption, fetching approved remote images through the proxy, upload chunking and hashing, thumbnail generation with `OffscreenCanvas` | DOM |
| **Sanitizer worker** (`kin-sanitizer`, a dedicated worker started by the engine on first use) | HTML parse and allow-list filtering, CSS filtering, remote-resource enumeration, quote detection, colour adaptation for dark mode | Network, storage. It is recycled when its memory passes 64 MB, because WASM linear memory never shrinks and one 5 MB newsletter would otherwise keep the engine large |
| **Calendar module** (lazy, in the engine) | Recurrence expansion with `jiff`; TZif data per zone (§9.4) | |
| **Service worker** (small JS) | App shell cache, update flow, push display, share-target and file-handler entry, download streaming | Hold tokens (there are none), make JMAP calls of its own, except fetching one sealed summary when a push payload lacks it (§8.3) |
| **Switchboard** (optional SharedWorker, tiny JS) | Hand out ports between followers and the leader | Hold data |
| **Mail frame** (sandboxed opaque-origin iframe, about 2 KB of JS) | Parse and filter the sanitized HTML once more, make blob URLs for transferred parts, report its height, forward link clicks | Network (its CSP forbids it), anything else |
| **Editor and PDF islands** (sandboxed iframes, vendored JS plus WASM) | Tiptap/ProseMirror with a `yrs` replica (`kin-doc-pm`) that syncs with the engine's authoritative replica over a `MessagePort` (collab.md §5.2, D8); PDF.js | Network (`connect-src 'none'`), keys, storage |
| **Plugin frames** (sandboxed iframes) | Third-party code | Touch the app's DOM or storage |

**Message passing.** One shared crate, `kin-proto`, defines the request and event enums (section 13). Encode with `postcard` into an `ArrayBuffer` and transfer it (`postMessage(buf, [buf])`) on MessagePort paths; BroadcastChannel paths copy. Avoid `serde-wasm-bindgen` object graphs on the hot path: they allocate one JS object per field.

**Keeping the main thread inside 16 ms.**

1. The main thread never holds a mailbox. It holds a *window*: the rows on screen plus overscan, as supplied by the engine. A live query is `Subscribe {query, window}`; scrolling sends `SetWindow`; the engine answers with a `Snapshot` and later `Patch` events.
2. Fixed row height per density setting, so the scroll extent is `total x row height` and no row is measured. In my test a 35-row window replaced at 17 rows per frame cost 0.4 ms of script unthrottled and 1.5 ms at 6x throttle [M].
3. While a window is in flight, draw skeleton rows; never block scroll on data. Prefetch one window ahead in the scroll direction.
4. One `requestAnimationFrame` per frame drains the event queue and writes signals in a batch.
5. Thread view: `content-visibility: auto` with `contain-intrinsic-size` on collapsed messages (Baseline since 2025-09 [V]).
6. Budget checks in CI with Long Animation Frames (Chromium) and Event Timing (Baseline since 2025-12 [V]); section 10.

**100,000 rows and beyond.** At 36 px a 100,000-row list is 3.6 million px tall, inside every engine's limit. Browsers cap element height: Chrome 158 clamps at 33,554,428 px [M §1.9]; Safari is about the same and Firefox about 17.9 million [R]. So above roughly 450,000 rows (Firefox's limit at 36 px rows, with margin) the list must map scroll position to row index by ratio instead of 1:1. Build the mapping function in from the start and switch it on above a threshold.

**Images and attachments.** Avatars are initials or a locally cached image, never a network call during scroll. Attachment thumbnails are made in the worker (`createImageBitmap`, `OffscreenCanvas`, Baseline [V]) and cached. Inline `cid:` images, and approved remote images fetched through the proxy, are sent to the mail frame as transferred buffers and turned into blob URLs *inside* the frame. A blob URL made by the app origin fails to load in the frame's opaque origin, while one the frame makes itself loads [M §1.9].

**Large downloads.** Stream `fetch` bodies in the worker into an OPFS file with the async `createWritable` API, then hand the user a file: `showSaveFilePicker` where it exists (Chromium only [V]), otherwise a service-worker-served download URL that streams from OPFS with `Content-Disposition`.

**Large uploads for the drive.** JMAP's upload endpoint is a single POST and is not resumable. Fetch upload streams are Chromium-only [V], so do not depend on them. Recommended: slice the file (`Blob.slice`, 8 to 16 MB), hash each slice in Rust, upload slices as separate blobs two or three at a time, then ask the server to concatenate them (RFC 9404 `Blob/upload` with blob-reference data sources [R]; `draft-ietf-jmap-blobext-05` makes "build large blobs from chunks" explicit [V abstract]). A slice that fails is retried alone; progress survives a reload because finished slice ids are recorded in `pending_op`. Alternative: the HTTP resumable upload protocol, `draft-ietf-httpbis-resumable-upload-15` (2026-11-02, still an Internet-Draft [V]): `Upload-Complete`, `Upload-Offset`, `PATCH` with `application/partial-upload`. It loses only because it is a second upload mechanism beside JMAP's; if the server implements it, the client side is small.

**Start-up order.** Measured costs are in brackets.

1. The static HTML shell paints the frame of the app, skeleton rows and the tenant theme CSS before any script runs.
2. The app's main WASM compiles with `instantiateStreaming` from the service-worker cache (WASM ready 40 ms after navigation unthrottled, about 100 ms at 6x CPU throttle, on localhost [M §1.4]).
3. The tab asks for the engine lock (§3.4). The leader starts the engine worker: WASM init 8 ms, VFS install 6 ms warm, database open 9 ms warm [M §1.6]. It answers the first `Subscribe` from SQLite (about 0.1 ms per 50-row page [M]), then starts network sync in parallel.
4. After first paint, at idle, the engine fetches the sanitizer worker's WASM (214 KB brotli [M]) into the HTTP cache, so that opening the first message does not wait for a download.

So a warm start paints real rows in roughly the WASM-ready time plus 25 ms of engine start on a desktop. §10 sets the phone budget.

**Scheduling on the main thread.** `scheduler.postTask` and `scheduler.yield` are not Baseline (no Safari), and neither is `requestIdleCallback` (no Safari) [V web-features]. The main thread therefore does all DOM writes in one `requestAnimationFrame` callback per frame, yields with a `MessageChannel` post where a job must be split, and is designed so that it has no job worth splitting. Scroll and touch listeners are passive. `scrollend` (Baseline since 2025-12-12 [V]) triggers the "settled" prefetch of the next window.

**Back-pressure.** Per subscription the engine sends a `Patch` only after the main thread has acknowledged the previous one (`Ack {sub, seq}`, §13), and merges changes in between. A burst of 2,000 changes during sync therefore costs the UI one patch per frame, and followers' BroadcastChannel queues stay short.

**Memory.** The main thread holds windows, not mailboxes. Sanitized HTML travels from the sanitizer worker through the engine and the main thread to the frame as transferred `ArrayBuffer`s; the main thread forwards them without decoding them into its WASM heap, and the frame has its own document and heap. Attachments stream to OPFS files. The engine's SQLite page cache is capped (`PRAGMA cache_size=-8192`, 8 MiB). WASM memory only grows, so any component that handles unbounded input (the sanitizer, MIME parsing of large messages) runs in a worker that can be recycled.

**Picture of the contexts and channels.**

```
 Leader tab                                                       Follower tab
 ┌────────────────────── main thread ───────────────────────┐     ┌── main thread ──┐
 │ kin-web (one binary per app, Leptos)                     │     │ kin-web         │
 │   mail frame     sandbox="allow-scripts", opaque origin  │     └────────┬────────┘
 │   editor / PDF   sandboxed islands, connect-src 'none'   │              │ BroadcastChannel,
 │   plugin frames  sandboxed, CSP from the manifest        │              │ or a MessagePort from
 └──────────────┬───────────────────────────────────────────┘              │ the switchboard
                │ MessagePort: postcard bytes + transferables              │ SharedWorker
 ┌──────────────▼────────── engine worker (kin-engine-worker) ─────────────▼────────┐
 │ kin-sync: session · WebSocket or HTTP+SSE · /changes · outbox · conflicts        │
 │ SQLite on OPFS (opfs-sahpool) · FTS5 · blob cache · ring keys (sealed accounts)  │
 │   └─ sanitizer worker (kin-sanitizer), recycled above 64 MB                      │
 └──────────────────────────────────────────────────────────────────────────────────┘
 Service worker (JS): shell cache · update flow · push → notification · share target · downloads
```

---

## 5. Rendering untrusted mail safely

### 5.1 What has to hold

| Requirement | Source |
|-------------|--------|
| No remote resource is fetched, and no connection is opened, until the user approves; after approval only through Kin's proxy | R4 ("an enforced guarantee"); inspiration.md D4; jmap.md §9.1 |
| Hostile HTML never runs script with access to the app's DOM, storage, session cookie or keys | Sealed by default: the plaintext and the keys are in this browser (assumption 3) |
| The sanitizer runs in the client for every account | Sealed mail cannot be sanitized by the server. Hosted accounts may also get `sanitizeHtml` from the server (jmap.md §9.1), but the client sanitizes anyway, so there is one code path |
| Links are shown and opened honestly | Phishing; tracking parameters (tracking.md) |

The sanitizer's rule set (which tags, attributes, CSS properties, functions and selectors survive, and how each of the 136 vectors is handled) is tracking.md's subject; its harness is in `scratch-tracking/`. This section is about where the sanitizer runs and how its output is shown.

### 5.2 Pipeline

1. The engine has the body: the `doc` part of a sealed message, decrypted in the engine (e2ee.md §7.4), or `bodyValues` for a hosted account.
2. The **sanitizer worker** runs `kin-sanitizer`: html5ever through ammonia for elements and attributes. ammonia's `filter_style_properties` filters `style` attributes by property name only and refuses to work with `<style>` elements ("we don't implement selector sanitizing", `ammonia-4.2.5/src/lib.rs:1745-1762` [V]), so stylesheets go through a separate CSS sanitizer (tracking.md). The worker returns:

```rust
pub struct SanitizedBody {
    pub html: String,                 // no remote URLs left; placeholders carry data-kin-r="n"
    pub resources: Vec<RemoteRef>,    // n, kind (image, background, font…), url, tracker flag, target
    pub inline: Vec<CidRef>,          // cid: parts the body uses
    pub folds: Vec<Fold>,             // quoted text and signatures (§5.6)
    pub colors: ColorProfile,         // declares dark support? author colours? (§5.5)
    pub dir: Option<Dir>,
}
```

   The resource list must number resources exactly as the server's `remoteContent` report does (jmap.md §9.1: the proxy fetches by index `n`). So the same `kin-sanitizer` crate is linked by the server's ingest and compiled to WASM for the client; one algorithm, two targets.
3. **Policy.** The Email's `remoteContentPolicy`, then the sender's `SenderRule` (jmap.md §9.2), then the account default: `block`, `allow` or `allowNoTrackers`.
4. **Fetch on approval.** The engine asks Kin's image proxy for each allowed resource, using the session cookie. For a hosted account that is `/proxy/{accountId}/{emailId}/{n}` (jmap.md §9.1). For a sealed account the engine sends `(url, ticket)`, where the ticket comes from the opened summary: ingest computes `ticket = HMAC(K_proxy, account ‖ emailId ‖ n ‖ SHA-256(url))[0..16]` in memory and seals it with the URL, so the proxy learns a URL only when the user approves it (e2ee.md D23 and §13, which replace jmap.md's readable URL list for sealed mail). The bytes go into the OPFS blob cache, so approved mail also reads offline (R16). SVG is refused and sizes are capped (inspiration.md D4). With `allowNoTrackers`, resources flagged as trackers are skipped.
5. **Render.** The main thread takes a frame from a small pool (§5.4) and posts `{t: "render", html, parts, look}`, transferring each part's `ArrayBuffer`.
6. **Bootstrap** in the frame (hash-pinned, about 2 KB): parse `html` with `DOMParser` into an inert document; run the second-line filter of §1.9; turn each transferred part into a blob URL inside the frame; apply those URLs to the elements marked `data-kin-r` through DOM and CSSOM calls, never by string substitution into HTML; adopt the nodes into a wrapper `<div id="kin-root">`; observe its size; intercept link clicks.

Release gate: the tracking corpus runs against this exact pipeline in headless Chrome, Firefox and WebKit, and any canary hit fails the build.

### 5.3 The frame

| Option | Isolation | Remote-load guarantee | Cost or problem |
|--------|-----------|----------------------|-----------------|
| **A. `sandbox="allow-scripts"` (opaque origin), document served with its own CSP header, content by `postMessage`** | Mail code runs in a unique origin: no access to the app's DOM, storage, cookies or workers | CSP header blocks subresources; sanitizer plus bootstrap filter remove navigations and resource hints, which CSP does not cover [M §1.9] | Needs the hash-pinned bootstrap; `meta` must be stripped by Kin (the sandbox no longer blocks it once scripts are allowed) |
| B. `srcdoc` with `sandbox="allow-same-origin"` and no scripts (Close, Open-Xchange) | Same origin as the app: any script-execution bug is a full compromise | App CSP plus a `<meta>` CSP | WebKit bug 218086 forces `allow-scripts` on Safari, and `allow-scripts` with `allow-same-origin` is no sandbox at all [V earlier draft] |
| C. A separate content hostname (the googleusercontent pattern), not sandboxed | Cross-origin | Its own CSP | A second hostname and certificate per deployment, or one shared content host that every tenant domain frames |
| D. Shadow DOM in the main document | None against script: the sanitizer is the only gate | App CSP only | One sanitizer miss is script in the origin that holds the keys |

**Recommendation: A always, served from the user-content hostname (C) when the deployment has one.** cloud.md gives every Terraform deployment a user-content host, `usercontent_hostname` with default `u.<domain>`, "the sandboxed origin for message HTML, previews and extension views"; it also notes that a separate registrable domain is better and a subdomain the cheap default. So in those deployments the mail frame, the islands and plugin frames are served from `u.<domain>` **and** sandboxed. e2ee.md D18 asks for "untrusted content in sandboxed second origins" (CryptPad's design, cryptpad.md §6.1), and its §10.2 counts this design as meeting that. When no such hostname exists, as in the single-hostname Docker demo (R11), the same frames are served from the app origin, still sandboxed. Under A the frame's origin is opaque wherever its document comes from; the separate hostname adds protection if the `sandbox` attribute is ever lost to a bug in the parent. B loses on Safari; D loses because it puts the last line of defence in the origin that holds the keys.

Element and headers:

```html
<iframe sandbox="allow-scripts" src="/_frame/mail.3f9c1e.html" title="Message from Ana Pérez"
        referrerpolicy="no-referrer" allow="" style="color-scheme: dark"></iframe>
```

No `allow-same-origin`, `allow-popups`, `allow-forms`, `allow-modals`, `allow-downloads` or `allow-top-navigation*`. `allow=""` denies every permission-policy feature. The `csp` attribute (embedded enforcement) is Chromium-only [R], so it is not relied on.

```
Content-Security-Policy: default-src 'none'; script-src 'sha256-<bootstrap>'; style-src 'unsafe-inline';
  img-src blob: data:; font-src blob: data:; media-src blob:; base-uri 'none'; form-action 'none';
  frame-ancestors https://mail.example.com      ('self' when served from the app origin; the tenant's
                                                  app origins when served from u.<domain>)
X-DNS-Prefetch-Control: off
Referrer-Policy: no-referrer
X-Content-Type-Options: nosniff
Cross-Origin-Resource-Policy: same-origin
Cache-Control: public, max-age=31536000, immutable        (the file name carries the build hash)
```

`style-src 'unsafe-inline'` is needed for mail's own `style` attributes and `<style>` blocks; the CSS sanitizer has already removed every `url()`, `@import` and `@font-face` from them. The frame's only script is the bootstrap, pinned by hash, so `script-src` stays closed even though `allow-scripts` is set.

**Links.** The bootstrap listens for `click` and `auxclick` on `a[href]`, calls `preventDefault()`, and posts `{t: "link", href, text}`. The parent strips tracking parameters (tracking.md's list), warns when the link text names a different host from the target, and opens the result with `window.open(url, "_blank", "noopener,noreferrer")`. `mailto:` opens compose. Because navigation never happens inside the frame, `ping` attributes never fire. Forms cannot submit (no `allow-forms`), and the sanitizer drops their controls.

### 5.4 Sizing and layout

- The bootstrap observes `#kin-root` with a `ResizeObserver` and posts `{t: "size", h, w}` at most once per frame. The parent sets `iframe.style.height`. `documentElement` cannot be used, because its scroll height never drops below the frame's own viewport [M §1.9].
- Very long messages: render the first 1 MB of sanitized HTML and offer "Show full message".
- Mail designed at 600 to 800 px: when `scrollWidth > clientWidth`, the bootstrap sets `zoom` (Baseline widely available since 2026-11-14 [V]) on `#kin-root` to `clientWidth / scrollWidth`, with a floor of 0.5; below the floor the frame scrolls horizontally.
- Frame pool: up to three frames are reused across messages, so the cost of creating a frame and running its bootstrap is paid once per pool slot.
- In a thread, collapsed messages are summary rows without a frame; containers carry `content-visibility: auto` (Baseline since 2025-09-15 [V]).
- Find in page: the browser's own find covers iframes in Chromium [R]. Kin's in-message search highlights with the Custom Highlight API inside the frame (Baseline since 2026-03-24 [V]).
- Print: the sandbox has no `allow-modals`, so the frame cannot call `print()` [R]. The parent builds a print view through the same pipeline in a frame created for printing.

### 5.5 Dark mode without breaking the message

Mechanism, measured in §1.9: inside the frame, `prefers-color-scheme` follows the `color-scheme` of the iframe **element**, which the host controls.

| The message… | In a dark UI the client… |
|--------------|-------------------------|
| declares dark support (`<meta name="color-scheme" content="light dark">`, `supported-color-schemes`, or `@media (prefers-color-scheme: dark)` rules that survived sanitizing) | sets the iframe to `color-scheme: dark`; the message's own dark styles apply |
| has no author colours (no `color`, `bgcolor`, `background*` anywhere) | renders it with the theme's text colour on a transparent background (two colour values in the `render` message) |
| is a designed light message | by default adapts colours in the sanitizer: in OKLCH, background colours with L > 0.85 move to the theme's surface lightness and text colours with L < 0.35 move to the theme's text lightness; hue and chroma are kept, and images and mid-tone brand colours are untouched. The sanitizer then checks every text/background pair it can resolve against 4.5:1 and falls back to "original on a light card" if any fails. A per-message "Show original" is remembered per sender |

The colour pass runs once per message and mode, in Rust, and its output is cached with the sanitized body. Strongest alternative: `filter: invert(1) hue-rotate(180deg)` on the frame with images inverted back. It is cheap and common in browser extensions, but it inverts brand colours and the areas around photos, and gives no contrast guarantee.

### 5.6 Quoting and collapsing

- Detection in `kin-sanitizer`: `blockquote[type=cite]` (Apple Mail, Thunderbird), `div.gmail_quote`, `div.yahoo_quoted`, Outlook's `#divRplyFwdMsg` or `#appendonsend` and everything after it, `div.moz-cite-prefix`; text markers such as "On … wrote:" in the major languages and "-----Original Message-----"; signatures after the RFC 3676 `-- ` delimiter line or in `div.gmail_signature` [R for the vendor class names].
- Trimming across a thread: hash the normalised text of each quoted block. If it matches the body of an earlier message in the same thread, collapse it as "trimmed content".
- The sanitizer marks fold roots `data-kin-fold="n"`. The bootstrap, not the mail, inserts the toggle (`<button aria-expanded="false">`) and reports the new height after each toggle.
- `text/plain` messages are rendered in the main document as Leptos text nodes, which cannot carry markup. The renderer reflows `format=flowed` (RFC 3676), styles `>` quote levels and linkifies in Rust (`linkify`). There is no frame and no remote content by construction.

### 5.7 Sealed accounts

The frame does not change. What changes is that approval reveals the approved image URLs to Kin's proxy at that moment, and never to the tracker; for sealed accounts the banner says so. e2ee.md D23 settles how the proxy checks a request without a readable list: tickets minted at ingest travel inside the sealed summary (§5.2 step 4). For client-sealed internal mail there is no ingest ticket, and the proxy accepts the account owner's requests within SSRF limits (public addresses only, size and rate caps; e2ee.md §13). Either way the client computes the same resource list itself (§5.2 step 2). The numbering `n` must therefore come from the one `kin-sanitizer` crate on both sides, and a cross-check that the client's list equals the ingest's list for the corpus belongs in CI.

---

## 6. Skinning

### 6.1 What the platform gives in 2026-11

Status from the web-features data set fetched today (`$S/fetched/web-features.json`, "high" = Baseline widely available, "low" = newly available, with the date it became so) [V].

| Feature | Baseline | Use in Kin |
|---------|----------|-----------|
| Custom properties | high | every token |
| Cascade layers `@layer` | high (2024-09-14) | `kin.reset < kin.base < kin.components < kin.theme < kin.tenant < kin.user` |
| `light-dark()` | high (2026-11-13) | every colour token is one `light-dark()` pair |
| `color-mix()`, OKLab/OKLCH | high (2025-11-09) | derived states (hover, pressed, disabled) from one token |
| Relative colour syntax | low (2024-09-16) | progressive; `color-mix()` is the fallback |
| `contrast-color()` | low (2026-04-10) | not relied on; the theme compiler checks contrast instead |
| Container size queries | high (2025-08-14) | list, reader and panel layouts respond to their pane, not the window |
| Style queries | low (2026-05-19) | no |
| `:has()`, nesting | high (2026-06) | yes |
| `@scope` | low (2026-03-24, Safari 26.4) | later; stylance's hashed class names do the scoping now |
| View transitions, same document | low (2025-10-14, Firefox 144) | list ↔ message, panel changes; off under reduced motion |
| View transitions, cross-document | not Baseline (Chrome 126, Safari 18.2; no Firefox) | app switches between the per-app pages (decision 15) where supported |
| `prefers-reduced-motion`, `prefers-contrast`, `forced-colors`, `color-scheme` | high | §6.2 |
| `dialog`, `inert` | high | modals, background inerting |
| `popover` | low (2025-01-27) | menus, tooltips, pickers |
| Invoker commands (`command`/`commandfor`) | low (2025-12-12) | declarative open and close without JS |
| Anchor positioning | **not Baseline** (Chrome, Safari 27; no Firefox) | positioning computed in Rust (`floating-ui-leptos` 0.6.0 or our own); anchor CSS as enhancement |
| Customizable `<select>` | not Baseline (Chrome 135, Safari 27) | own listbox where styling matters |
| `field-sizing` | low (2026-06-16) | auto-growing fields in compose |
| `text-wrap: balance` | high (2026-11-13) | headings |
| `zoom` | high (2026-11-14) | fitting wide mail (§5.4) |
| `content-visibility` | low (2025-09-15) | thread view |
| `accent-color` | not Baseline (no Chrome for Android in the data) | enhancement for native checkboxes |
| Custom Highlight API | low (2026-03-24) | search-term highlighting without DOM changes |

### 6.2 Tokens: DTCG 2025.10

**Status.** The Design Tokens Community Group published the Format Module, Color Module and Resolver Module **2025.10** as Final Community Group Reports on 28 October 2025. They are "not a W3C Standard nor … on the W3C Standards Track" [V `designtokens.org/TR/2025.10/format/`, read today]. Facts used below [V, same pages]:

- Media type `application/design-tokens+json`; file extensions `.tokens` and `.tokens.json`. A resolver document uses `.resolver.json` and must carry `"version": "2025.10"`.
- A token is an object with `$value`, and optionally `$type` (inherited from the nearest group that sets it), `$description`, `$deprecated` and `$extensions` (vendor data under reverse-domain keys, which tools must preserve). Groups may `$extends` another group.
- References: `{group.token}` in curly braces, and JSON Pointer `$ref`.
- Colour values are objects: `{"colorSpace": "oklch", "components": [L, C, H], "alpha": 1, "hex": "#…"}`; `oklch` takes `[L 0–1, chroma, hue 0–<360]`. Dimensions are `{"value": 4, "unit": "px"|"rem"}`; durations `{"value": 120, "unit": "ms"|"s"}`; `cubicBezier` is `[P1x, P1y, P2x, P2y]`; `fontFamily` is a string or an array of strings. Composite types: `strokeStyle`, `border`, `transition`, `shadow`, `gradient`, `typography`.
- The resolver composes `sets` (ordered token sources) and `modifiers` (named `contexts` with a `default`, for example `light`, `dark`, `lightHighContrast`) in a required `resolutionOrder`.

Choosing the published format means themes can move between Kin and design tools that read DTCG files [R for which tools do]. The resolver's modifiers are exactly the light/dark/high-contrast axis a theme needs.

**Tiers.**

1. Reference tokens, the palette (`palette.sea.500`). These are not emitted to CSS except through aliases.
2. System tokens, the semantic names every component uses: `color.surface.{base,raised,sunken,overlay}`, `color.text.{primary,muted,inverse,link}`, `color.accent.{base,text}`, `color.border.{subtle,strong}`, `color.{danger,warning,success,focus,unread,flag}`, `space.1…8`, `radius.{s,m,l}`, `font.{ui,mono}`, `font.scale`, `density.row`, `motion.{short,standard}`, `elevation.{1,2,3}`.
3. Component tokens, optional overrides: `list.row.height`, `reader.maxWidth`, `compose.toolbar.surface`.

**Compatibility with the Kith hub.** The compiler also emits kith-hub's nine variables (`--bg --card --ink --muted --line --accent --accent-ink --danger --ok`, conventions.md §8.2) as aliases of system tokens, so the hub's sign-in pages take the tenant's theme.

**Modes and preferences.**

- Colour tokens compile to `light-dark()` pairs. Kin's own light/dark switch sets `color-scheme` on `:root`, which flips every pair at once.
- High contrast: the resolver's high-contrast contexts compile under `@media (prefers-contrast: more)` and under an explicit `:root[data-contrast="more"]`.
- `@media (forced-colors: active)`: components fall back to system colours (`Canvas`, `CanvasText`, `LinkText`, `Highlight`, `ButtonText`). Themes cannot override this, by design.
- Density: `:root[data-density="compact"|"comfortable"|"spacious"]` sets `--kin-density-row` to 28, 36 or 44 px (the compact 28 px row still gives 24 px targets for WCAG 2.5.8). The virtual list reads the row height from the computed custom property once per change (§4).
- Font scaling: all sizes are in `rem`, and the user's scale sets `html { font-size: calc(100% * var(--kin-font-scale)) }`, so the browser's own font-size setting still applies (WCAG 1.4.4).
- Reduced motion: `@media (prefers-reduced-motion: reduce)` sets the duration tokens to `0ms` and skips view transitions.

### 6.3 Packaging, validation, loading

**Package.** A directory or a `.kin-theme` zip: `theme.json` (manifest, §14), a resolver document, token files, and optional `assets/`. Assets are a logo in light and dark (SVG reduced to a strict static subset, or PNG/WebP), a maskable 512 px icon and a login background. Fonts are WOFF2 served from Kin's origin only (`font-src 'self'`).

**Validation**, in the `kin-theme` crate shared by the server, the xtask and the client:

1. JSON Schema for the manifest.
2. DTCG parsing with type checks, alias resolution and cycle detection.
3. Every required system token present in every mode.
4. Contrast in each mode: text on its surfaces at least 4.5:1, large text and UI parts (borders of inputs, focus ring) at least 3:1 (WCAG 2.2 SC 1.4.3 and 1.4.11).
5. Size caps: 64 KB of tokens, 512 KB of assets.
6. **No raw CSS from themes.** Every value is re-serialised from its parsed type, so a value cannot smuggle `url()`, `}` or `@import`.

**Loading.**

- The tenant theme is compiled on the server when an administrator saves it and served as `/t/{tenant}/theme-{hash}.css` (allowed by `style-src 'self'`). The HTML shell links it, so the very first paint is branded.
- A user theme is compiled in the engine with the same crate and applied with `new CSSStyleSheet()`, `replaceSync()` and `document.adoptedStyleSheets`, inside `@layer kin.user`. Constructed stylesheets are not subject to `style-src` [R].
- Switching themes is one sheet swap inside a view transition.
- The theme editor shows the contrast report live.

### 6.4 Per-tenant branding

Fields, from product.md §9.3: brand name, logo (light and dark), favicon and app icon, accent colour or a full theme, login image and text, legal links, signature footer, and locks on any user preference.

- The HTML shell, the theme CSS and the web app manifest are generated **per host name**: a custom web domain maps to its tenant on the server, so the first paint, the install prompt (name, icons, `theme_color`) and the hub's sign-in page all carry the brand.
- Each custom web domain is its own origin, so it gets its own OPFS database, service worker and push subscription. Sign-in still happens on the Kith hub by redirect (decision 12), so passkeys are bound to the hub's domain and work from every tenant domain.

### 6.5 User themes

Users choose among the themes the tenant allows, and set an accent override, density, font scale, reading-pane position (right, below, off) and message colours (adapt or original, §5.5). The choices are stored as a vendor JMAP settings object, so they sync to every device, except where the tenant has locked them ("Set by your organisation", as Bulwark does [V product.md §9.1]).

### 6.6 Which CSS approach fits Rust components

| Approach | Version [V crates.io] | How it works | Verdict |
|----------|----------------------|--------------|---------|
| **`stylance`** 0.8.4 (2026-06-15), MIT OR Apache-2.0, with `stylance-cli` | CSS modules: `.module.css` files next to components; a macro gives each class a hashed name as a Rust constant at compile time; the CLI concatenates the files into one sheet | **Chosen.** Plain modern CSS (layers, `light-dark()`, container queries, nesting), compile-time-checked class names, no runtime cost, no npm |
| Plain CSS files with naming rules | — | global sheets per component folder, concatenated by the xtask | fine, but no scoping and no compile-time check |
| `stylers` 0.3.2 (2023-09; 1.0.0-alpha the same month) | scoped CSS inside Leptos macros | stale |
| `stylist` 0.15.1 | CSS-in-Rust injected at run time | run-time cost, and style injection fights the CSP |
| `turf` 0.10.1 (2025-05) | SCSS compiled at build time with scoped names | needs a SCSS compiler; native CSS now has nesting |
| Tailwind v4 | utility classes, generated by the Tailwind CLI scanning Rust sources | **strongest alternative**, used by Stalwart's new UI (§2.3). Loses because it adds a second toolchain (conventions.md §8.2 rules out npm, and the standalone binary is still a separate tool) and because theming by semantic custom properties fights utility classes |

Rule for components: no `style="…"` strings, in templates or bound. In tachys 0.2.19 a whole style string is written with `setAttribute("style", …)` (`src/html/style.rs:287`), which a CSP without `'unsafe-inline'` for styles blocks. Per-property bindings (`style:width=…`) are written with `CSSStyleDeclaration.setProperty` (`style.rs:553`, `renderer/dom.rs:486-492`) [V], which CSP does not govern. A CI check rejects the first form.

---

## 7. Extending

### 7.1 Models

| Model | Who does it | Isolation | With sealed data | On native shells | Verdict |
|-------|-------------|-----------|------------------|------------------|---------|
| **Sandboxed iframe with a capability API over `postMessage`** | Figma: plugin logic in a minimal main-thread sandbox, UI in an iframe opened with `figma.showUI`; requests outside `networkAccess.allowedDomains` "return a content-security policy (CSP) error" [V developers.figma.com/docs/plugins]. Outlook web add-ins, Zoho eWidgets, Bulwark (product.md §9.1 [V]) | Browser origin isolation, plus a CSP generated from the manifest | Works: the host hands the plugin plaintext only through granted capabilities | Works in a webview | **Client tier** |
| **Declarative cards rendered by the host** | Google Workspace add-ons (the interface "described to the host"), Adaptive Cards, Slack Block Kit | No plugin code in the client at all | Only metadata, unless the plugin's server is a reader of the data (e2ee.md §7.7) | Best: rendered natively | **Server tier**, for integrations |
| WASM components (WIT) in the client | `jco` turns a component into JavaScript plus core WASM [R] | Still needs a sandbox, since the output is JavaScript | Works | Works | Not in v1. WIT is used as the interface definition |
| In-process native plugins | Roundcube, Nextcloud | None | n/a | n/a | Rejected (product.md §9.3) |
| Content scripts in the page | Thunderbird MailExtensions | Runs with the page's privileges | n/a | n/a | Rejected |

**Recommendation.** Two tiers, both described by one WIT package (§15): sandboxed iframe plugins in the client, and host-rendered cards fed by the plugin's server. The WIT files generate the TypeScript SDK and the Rust host traits, so the two tiers and the server cannot drift apart. This matches product.md §9.3 ("sandboxed frame on its own origin… network access limited to hosts named in the manifest") and inspiration.md D9. conventions.md §8.2 left run-time plugin loading as an open decision; this is the answer for the client. On the server, no plugin code is loaded into the process in v1.

### 7.2 Extension points

| Slot | What the plugin gets | Typical use | Capability |
|------|----------------------|-------------|-----------|
| `message.action`: toolbar button, context-menu item, palette command | the ids and requested fields of the message the user acted on | "Create ticket", "Save to CRM" | `mail.read.current` |
| `message.banner`: above the body, host-rendered card | same, when a `when` rule matches (sender domain, header present) | invoice detected, impersonation warning | `mail.read.current` |
| `sidebar.panel`: contextual iframe beside the reader, an event or a contact | the open object | CRM sidebar | `*.read.current` |
| `compose.helper`: toolbar action | insert text or HTML (host-sanitized), add an attachment from the provider | templates, file links | `compose.write.current` |
| `compose.beforeSend`: hook | recipients, subject, size; may `warn` or `block` within 5 s | data-loss prevention, external-recipient warning | `compose.read.current` |
| `file.previewer`: iframe for a media type | the blob bytes, by transfer | CAD or DICOM viewer | `files.read.current` |
| `calendar.enricher`: on create and edit | the draft event; may add location or conference data | video-call links | `calendar.write.current` |
| `contact.card` | the open contact | enrichment | `contacts.read.current` |
| `command` | palette entry with a default shortcut | anything | none extra |
| `settings.page` | its own settings frame | configuration | `storage.plugin` |
| `app`: a whole app in the shell at `/apps/{id}`, with a nav entry | its declared capabilities | Kanban, forms | as declared |

Later, and only with explicit approval because each one calls out over the network (R4): avatar resolvers (Bulwark has an "avatar transform hook" [V product.md §9.1]) and search providers. Note that five of the seven most-installed Bulwark plugins are security notices or encryption, which product.md says to build in rather than leave to plugins.

### 7.3 Permissions

- **Declared in the manifest** (§15): capabilities, `network.allowedDomains` with a `reasoning` string (Figma's fields [V]), and extension points.
- **Capability names**: `{app}.{verb}.{scope}`, for example `mail.read.current`, `mail.read.all`, `mail.send`, `compose.write.current`, `calendar.read.all`, `files.read.current`, `contacts.read.all`, plus `identity.basic` (name, address, DID), `storage.plugin` (1 MiB key-value) and `notifications`.
- **`*.current` is user-gesture scoped**, like the WebExtensions `activeTab` permission: it grants access to the object the user is acting on, at that moment. A CRM button therefore never sees the mailbox.
- **Who enforces what.** The host enforces `*.current` itself, since it holds the data in the browser. Anything that reaches the API is enforced by the server. A plugin is a Kith OAuth client (`client_id` from a Client ID Metadata Document, product.md §10.3); its backend gets user-consented tokens whose scopes are JMAP capability URIs, or a Kith delegation token (`act` + `cap`, at most 24 h, kith.md §0) when it acts for the user. Cedar policies decide on top of the scopes.
- **Tenant policy** in Cedar, with string attributes as kith.md decision 5 recommends:

```cedar
permit (principal, action == Kin::Action::"plugin.use", resource)
when {
  resource.pluginId == "com.example.crm" &&
  context.caller.subjects.contains("group:sales") &&
  ["mail.read.current", "identity.basic"].containsAll(resource.capabilities)
};
```

- **Sealed accounts**: a browser plugin receives plaintext only through `*.current` after the user's click. `*.all` on a sealed account means the plugin's backend must be enrolled as its own Kith device and added as a reader of the rings it needs, which every member can see (e2ee.md §7.7, draft).
- **Consent.** Install shows publisher, signature state, capabilities and domains. An update that adds either needs consent again. Every capability use is logged locally, and server-side when it crosses the API.

### 7.4 How plugin frames are isolated and served

- Kin serves each plugin's files at `/_plugins/{id}/{version}/…` from the user-content host when the deployment has one (cloud.md's `usercontent_hostname`, §5.3), otherwise from the app origin. They run inside `<iframe sandbox="allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox">` without `allow-same-origin` (decision 19). Every plugin frame is therefore an opaque origin, with no cookies and no persistent storage of its own; it gets storage through `storage.plugin`.
- Each plugin document is served with a CSP generated from its manifest, in the form `default-src 'none'; script-src https://<kin host>/_plugins/<id>/<version>/; style-src https://<kin host>/_plugins/<id>/<version>/ 'unsafe-inline'; img-src https://<kin host>/_plugins/<id>/<version>/ data: blob:; connect-src <allowedDomains>; frame-ancestors 'self'`. Use the explicit path, not `'self'`: an opaque-origin document is cross-origin to everything, so `'self'` may match nothing, depending on the browser [R]. For the same reason, module scripts and `fetch` from the frame are cross-origin requests with `Origin: null`, and plugin assets must be served with `Access-Control-Allow-Origin: *`.
- Strongest alternative: a subdomain per plugin (`{hash}.plugins.{kin host}`) gives real per-plugin origins and storage, but needs wildcard DNS and a wildcard certificate in every self-hosted install.
- **Channel.** The host creates the frame. The SDK posts `{"kin": "hello", "api": "kin:plugin@0.1"}`, and the host answers by transferring a `MessagePort`, along with the granted capabilities, the theme tokens and the locale. Everything after that is JSON-RPC 2.0 on the port. The host checks `event.source` against the frame's window and validates each call against the grant and the current context; it also caps sizes and rates.
- **UI.** The host owns placement: panel, dialog, or a card height reported by the plugin. Theme tokens are pushed at start and on every change, so plugins can match the skin, as the editor island does (collab.md §5.2). A modal plugin dialog traps focus and closes on Esc, and every plugin frame has a `title`.

### 7.5 Distribution

- **Package**: `.kinplugin` (zip) holding `kin-plugin.json`, the assets, and a detached signature by the publisher's Kith device key, verified against the publisher's key event log (KEL). Kith has KEL-backed keys today; Sigstore is the alternative if publishers lack Kith identities. Server parts are external URLs (cards, webhooks), never code.
- **Index**: a static `index.json` over HTTPS listing id, versions, SHA-256, signature and capabilities. Any tenant can mirror it. A community index can follow, with Bulwark's review rules: OSI licence, public repository, automated scan and human review, no minified code, no telemetry [V product.md §9.1].
- **Install**: by an organisation administrator from an index or by upload, pinned by SHA-256, enabled per organisation or group. Users install their own only where policy allows. Updates are staged, with re-consent on any capability growth.

### 7.6 The server-side counterpart (interfaces only)

- **Webhooks.** Signed with the Standard Webhooks scheme (`webhook-id`, `webhook-timestamp`, `webhook-signature: v1,<base64 HMAC-SHA256>`) [R]. Events from product.md §10.1: `mail.received`, `mail.delivery.succeeded|delayed|failed`, `share.created`, `user.created`, plus `card.action` for card buttons. Payloads carry ids and readable metadata; sealed accounts send no content.
- **Cards.** `POST {plugin.server.cards}` with a signed context (event, object ids, the user's capability-scoped token) returns a card document (§15.4), which the host renders.
- **Delivery filters as WASM components.** WIT world `kin:mail-filter@0.1.0` (§15.5), run in wasmtime with fuel, epoch interruption, a 32 MiB memory cap and a 50 ms budget. They apply only where the server can read the message: hosted accounts, or e2ee.md's "transit hooks at the SMTP boundary" (D9, draft). Sieve (RFC 9661, Kin's own engine per requirements.md) stays the user-facing filter language.

---

## 8. Platform features

Support data in this section is from the web-features data set fetched today [V] unless marked.

### 8.1 Installability and app manifests (R15)

- The web app manifest is **not Baseline**: Chrome 53, Edge, Safari 17 ("Add to Dock"), Safari on iOS 15.4 and Firefox for Android, but **not Firefox on desktop** (web-features `manifest`).
- **One manifest per app**, as R15 reads ("as HEY's apps install"), with a suite manifest beside them. With one WASM binary per app (decision 15), each app is its own page and links its own manifest: scope `/mail/` with `id: "/mail/"`, then `/calendar/`, `/drive/`, `/contacts/`, `/tasks/`, `/notes/`. The suite manifest has scope `/`. Because every app is on the same origin, the installed apps share one OPFS database and one leader election (§3.4), so installing Mail and Calendar separately costs no extra storage or sync.
- The manifest is generated per host name, which gives per-tenant names, icons and colours (§6.4). Members used: `display: standalone`; `display_override: ["window-controls-overlay", "standalone"]` (window controls overlay is Chromium-only); `shortcuts`; `share_target`, `protocol_handlers`, `file_handlers` and `launch_handler` (§8.4).

```json
{
  "id": "/mail/", "name": "Harbor Mail", "short_name": "Mail",
  "start_url": "/mail/", "scope": "/mail/", "display": "standalone",
  "display_override": ["window-controls-overlay", "standalone"],
  "theme_color": "#1d4f6e", "background_color": "#f8f6f1",
  "icons": [{ "src": "/t/acme/icon-512-3fa9.png", "sizes": "512x512", "type": "image/png", "purpose": "any maskable" }],
  "shortcuts": [{ "name": "Compose", "url": "/mail/compose" }],
  "share_target": { "action": "/mail/share", "method": "POST", "enctype": "multipart/form-data",
                    "params": { "title": "title", "text": "text", "url": "url",
                                "files": [{ "name": "files", "accept": ["*/*"] }] } },
  "protocol_handlers": [{ "protocol": "mailto", "url": "/mail/compose?uri=%s" }],
  "file_handlers": [{ "action": "/mail/open", "accept": { "message/rfc822": [".eml"] } }],
  "launch_handler": { "client_mode": ["focus-existing", "auto"] }
}
```

- R15's second reading, a manifest that declares each app or plugin to the suite, is the plugin manifest with `"kind": "app"` (§7.2, §15.1); first-party apps are described the same way. For native shells, a server-served route manifest steers presentation, as HEY's path configuration does (inspiration.md §2.1, D12). offline.md owns the rest of R15.

### 8.2 Service worker strategy for a WASM app

- A small JavaScript service worker; module service workers have been Baseline since 2026-01-13. No WASM in it, except the optional notification-decrypt module of §8.3.
- **Install**: precache the shell and the current app from the xtask's `asset-manifest.json`, in cache `kin-{build}`. Other apps' files are cached on first use, or at idle once their PWA is installed.
- **Fetch routing**:

| Requests | Strategy |
|----------|----------|
| navigations inside an app's scope | that app's `index.html` from the cache (the app shell), network as fallback |
| hashed assets (`/assets/*`, `/_frame/*`) | cache first; they are immutable |
| `/jmap/*`, `/auth/*`, `/proxy/*`, `/download/*`, `/upload/*`, WebSocket and event-source URLs | network only. The engine owns data, and the service worker never caches it |
| `/mail/share` (POST) | handled locally (§8.4) |

- WASM is served from the cache with `Content-Type: application/wasm`, so `instantiateStreaming` works. Chrome caches compiled code for modules compiled with the streaming APIs [R], so a warm start skips most compilation.
- **Updates**: a new worker installs in the background and **waits**; no automatic `skipWaiting`. All tabs must run the same engine protocol (§3.4 rule 5). The toast says "Update available", and names the release key that signed the new `asset-manifest.json` (e2ee.md §10.2). When the user clicks "Update", or when every tab of the old build has closed, the new worker activates and all tabs reload together over BroadcastChannel. This is a convenience and an audit aid, not a security boundary: the browser's own update check always goes to the origin [R, as e2ee.md notes].
- `index.html` is `no-store` at the HTTP layer (conventions.md §8.2).
- Later: the Static Routing API (`event.addRoutes`, Chrome 123 and Safari 27, not Baseline) can let API requests bypass the worker entirely.

### 8.3 Web Push, notifications, badging

Standards [V, files in `$S/fetched/`]:

| Standard | What it gives |
|----------|---------------|
| RFC 8030 | the push protocol; push services need not accept more than 4,096 octets of payload |
| RFC 8291 | payload encryption (`aes128gcm`): at most 3,993 octets of plaintext, and "the length of messages could be revealed unless the padding provided by the content encoding scheme is used" (lines 365-369, 464-467) |
| RFC 8292 | VAPID |
| RFC 8620 §7.2 | JMAP `PushSubscription`, with verification |
| RFC 9749 | the VAPID key in the session (`urn:ietf:params:jmap:webpush-vapid`) |
| RFC 8621 lines 434-446 | the `EmailDelivery` push type, whose state changes only when new mail arrives, "for battery-constrained environments" |
| `draft-ietf-jmap-emailpush-05` | an `EmailPush` object that carries chosen Email properties "to allow a user notification to be displayed without having to make a further network request", plus counts for badges |

Push itself is Baseline since 2025-09-27; on iOS it needs the site to be added to the home screen (iOS 16.4).

**Flow.**

1. After the user clicks "Turn on notifications", the main thread calls `Notification.requestPermission()`, then `registration.pushManager.subscribe({userVisibleOnly: true, applicationServerKey})`, with the key taken from the session.
2. The engine registers it: `PushSubscription/set` with `{deviceClientId, url, keys: {p256dh, auth}, types: ["EmailDelivery", "CalendarEvent"]}`. When the server's `PushVerification` arrives, the service worker passes the code to the engine, and the engine writes it back. A change of session state (a VAPID key rotation) triggers re-subscription.
3. Payloads are padded to fixed buckets (512, 1,024, 2,048, 3,993 octets) so that their length does not reveal content.

**What the service worker does on `push`.**

- If a visible client exists: forward the push to it; the engine syncs, and it asks the worker to show a notification only for messages the user is not already looking at.
- Otherwise it must show a notification, since `userVisibleOnly` requires one [R], and it makes it as useful as the account allows:
  - EmailPush with readable properties (hosted accounts): show sender and subject.
  - EmailPush carrying the sealed summary (e2ee.md §6.8, draft): decrypt it with a small WASM module built from `kin-seal`, if the device's unlock policy is "stay unlocked" (§8.8); otherwise show "New mail".
  - A plain StateChange: show "New mail", or fetch one sealed summary with the session cookie when the device policy allows it.
- **Calendar reminders** for sealed calendars use e2ee.md's alarm tokens (D22): the client registers `{fireAt, sealedPayload}`, with `fireAt` jittered by up to ±2 minutes; at that time the server sends a Web Push carrying the sealed payload, and the service worker opens it if it holds keys, else shows "Reminder".
- Notifications use `tag = threadId`, so a thread updates its notification in place. Actions (Archive, Mark read) open or focus the app with an intent URL (`/mail/m/{id}?intent=archive`), and the engine performs them. The service worker never sends JMAP mutations itself.

**Badging.** `navigator.setAppBadge(n)` from the service worker or the page, fed by EmailPush counts or by the engine. It is **not Baseline**: Chrome 81, Edge 81, Safari 17, iOS 16.4; no Firefox, no Chrome for Android.

### 8.4 Share target, `mailto:` handler, file handling

| Feature | Support [V] | Kin's use |
|---------|-------------|-----------|
| Web Share Target (manifest `share_target`) | Chromium only: Chrome 89 desktop, Chrome for Android 76, Edge | The service worker receives the multipart POST, stores the files in OPFS and answers `303` to `/mail/compose?share={id}` |
| `navigator.registerProtocolHandler("mailto", "/mail/compose?uri=%s")` | Chrome, Edge, Firefox; **not Safari** | "Make Kin your mail app" in settings, after a user gesture |
| Manifest `protocol_handlers` | Chrome 96 desktop, Edge | the same, for the installed app |
| Manifest `file_handlers` with `launchQueue` | Chrome 102 desktop, Edge | `.eml` in Mail, `.ics` in Calendar, `.vcf` in Contacts |
| Manifest `launch_handler` | Chrome 110, Edge | focus the existing window instead of opening a second one |

All five are Chromium-only extras, detected at run time. Safari and Firefox users get the same results through in-app import and the system share sheet of the native shells.

### 8.5 Sign-in: backend for frontend, passkey at the Kith hub

The same design as kith.md §6.2, seen from the client:

1. `/auth/login` redirects to the hub, where the user signs in with a passkey (relying-party id = the hub's domain), and back to `/auth/callback`. Kin's server redeems the code server-to-server and sets `__Host-kin_session` (`HttpOnly; Secure; SameSite=Strict`). The server keeps the access and refresh tokens.
2. The engine worker calls `fetch(apiUrl, {credentials: "same-origin", headers: {"X-Kin-Request": "1"}})` and opens `new WebSocket(wsUrl, "jmap")`; the cookie goes with both. The server requires the custom header on API calls and checks `Origin` on the WebSocket upgrade. It may also check `Sec-Fetch-Site`, but Safari does not send it (web-features `fetch-metadata`: Chrome 80, Firefox 90, no Safari), so the custom header is the check that works everywhere.
3. **Session end.** A 401 makes the engine emit `AuthRequired` and stop network work. Drafts and the outbox stay in the encrypted local store. The UI does a top-level navigation to `/auth/login?return=…`, and `prompt=none` with the hub's SSO cookie re-authorises with no page shown (measured in kith.md §6.3).
4. **Step-up** (adding a device, org settings): a redirect with `max_age` or `prompt=login` (kith.md §6.4).
5. **Native shells** (Tauri, mobile) use the system-browser flow of RFC 8252 with bearer tokens in the OS keychain, and the engine compiled natively.
6. **Serverless mode** (R20, R21) needs a server-side session store, or a sealed stateless cookie; hosting.md decides.

The custom tenant domains of §6.4 change nothing here, because the passkey ceremony always runs on the hub.

### 8.6 CSP and Trusted Types for the app shell

```
Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self';
  connect-src 'self'; img-src 'self' blob: data:; media-src 'self' blob:; font-src 'self'; style-src 'self';
  frame-src 'self' https://u.example.com; manifest-src 'self'; base-uri 'none'; form-action 'self';
  frame-ancestors 'none'; object-src 'none'; require-trusted-types-for 'script'; trusted-types default;
  upgrade-insecure-requests
Integrity-Policy: blocked-destinations=(script)
Cross-Origin-Opener-Policy: same-origin-allow-popups
Cross-Origin-Resource-Policy: same-origin
Referrer-Policy: strict-origin-when-cross-origin
X-Content-Type-Options: nosniff
Permissions-Policy: camera=(), microphone=(), geolocation=(), payment=(), usb=()
```

- The base is kith-hub's policy with `'wasm-unsafe-eval'` added, which conventions.md §8.2 measured as required for WASM. The shell has no inline script; `kin-boot.js` is a file.
- `connect-src 'self'` covers the API, the event source and the WebSocket, because CSP Level 3 lets `'self'` match `wss:` on the same host [R]. `frame-src` names the user-content host (`u.<domain>`, cloud.md) that serves the mail frame, the islands and plugins (§5.3, §7.4). In a single-hostname deployment it is `'self'` alone.
- **Integrity** (e2ee.md D18 and §10.2, which verified the support data): the xtask writes a SHA-384 `integrity` value into every `<script>`, `<link rel="modulepreload">` and stylesheet link. WASM is fetched with `fetch(url, {integrity})` and the `Response` handed to the wasm-bindgen initialiser, which accepts one, so streaming compilation is kept. `Integrity-Policy: blocked-destinations=(script)` (Chrome 138, Firefox 145, Safari 26; partial in the last two, per e2ee.md) refuses any script without an integrity value. The xtask also emits a WAICT manifest from `asset-manifest.json`, served in `report` mode until a stable browser enforces it; only a Firefox Nightly prototype exists (e2ee.md §10.2).
- `same-origin-allow-popups` rather than `same-origin`, so that a plugin's own OAuth popup keeps its opener.
- **Trusted Types** became Baseline on 2026-02-24 (Chrome 83, Firefox 148, Safari 26). Two facts shape the policy: Leptos creates its templates with `template.innerHTML = <static string>` (`tachys-0.2.19/src/renderer/dom.rs:538`, `:563`), and web-sys 0.3.104 has no Trusted Types bindings (no such feature in its `Cargo.toml`) [V both]. So `kin-boot.js` defines a `default` policy before the WASM starts:

```js
trustedTypes.createPolicy("default", {
  // Only Leptos templates reach this: static markup from Kin's own view! macros.
  createHTML(s) {
    if (/<(script|iframe|frame|object|embed|base|meta|link|style)\b|\son[a-z]+\s*=|javascript:|srcdoc/i.test(s))
      throw new TypeError("Trusted Types: rejected HTML");
    return s;
  },
  // Workers and module chunks that the xtask built.
  createScriptURL(u) {
    const url = new URL(u, location.href);
    if (url.origin === location.origin && /^\/(assets|_w)\/[\w.-]+\.m?js$/.test(url.pathname)) return u;
    throw new TypeError("Trusted Types: rejected script URL");
  },
  createScript() { throw new TypeError("Trusted Types: no eval"); },
});
```

- The end-to-end suite runs with the policy enforced and fails on any `securitypolicyviolation` event. Development builds use report-only first, to find sinks. A CI check bans Leptos's `inner_html` property in Kin's own components. Upstreaming a named-policy option to tachys would replace the regular expression with an exact policy.

### 8.7 Cross-origin isolation: not needed

No SharedArrayBuffer and no WASM threads (decision 7), so there is no COEP. The costs are that `performance.measureUserAgentSpecificMemory()` is unavailable, since it requires isolation [R], and that timers are coarser. If threads are ever needed: `Document-Isolation-Policy` is Chromium-only (Chrome 137) and credentialless iframes are Chromium-only too, so either would break the frames on the other engines.

### 8.8 Device keys and unlocking for sealed accounts

This is the client side of e2ee.md. Its decisions D18 and D19 and its §10.3 and §10.4 say: keep keys in the engine worker behind non-extractable WebCrypto keys; give each browser profile its own Kith device with an exchange key (`xkey`); and state plainly that a web client trusts the server that ships its code.

- **Where keys live**, per e2ee.md §10.3: IndexedDB holds only non-extractable `CryptoKey`s and wrapped ring keys. The engine worker holds unwrapped ring keys and content keys in WASM memory while unlocked, zeroised on lock. The shell, the frames and the plugins get decrypted views, never keys. The service worker may unwrap the account ring key briefly to open a push's summary, and then drops it.
- **The device key.** At the first sign-in in a browser profile, the engine generates non-extractable Ed25519 and X25519 `CryptoKey`s. The passkey signs a Kith `add_device` (kind `software`) for them with one gesture, and an existing reader seals the account ring to the new `xkey` (e2ee.md §10.4, "use for every browser"). Support, as verified by e2ee.md §10.2: X25519 `deriveBits` in Chrome 133, Firefox 130 and Safari 17; Ed25519 `sign` in Chrome 137, Firefox 129 and Safari 17. HKDF and the AEAD run in WASM. Kith v0.3.0 gives browser devices `xkey: None` (kith.md §4.6), so this waits on the Kith change in e2ee.md D19. Because storage eviction is all-or-nothing (§3.9), the client calls `navigator.storage.persist()` and tells the user which re-entry path they have: a synced PRF passkey, another device, or the recovery kit.
- **Unlock policy per device.**
  - "Stay unlocked on this device": the wrapping key is usable without a gesture, so a warm start and a push notification can show sender and subject.
  - "Unlock with passkey": a WebAuthn PRF output derives the wrapping key, which needs one user-verified gesture per session.
  - Support for PRF, per e2ee.md §10.4: at `create` in Chrome 116, Firefox 139 and Safari 18. At `get` in Chrome 116 and Firefox 139; browser-compat-data lists Safari as unsupported, although iCloud Keychain passkeys reportedly return PRF on macOS 15 and iOS 18.
  - The ceremony must run on an origin inside the passkey's relying-party id. With sign-in on the hub (§8.5), that needs either a separate "vault passkey" registered for Kin's origin or WebAuthn related-origin requests (a `/.well-known/webauthn` file on the hub that lists Kin's origins) [R]. This is an open item for kith.md and e2ee.md.
- **What this buys, honestly.** A script injected into Kin's origin can still ask the engine for plaintext while the session is open. It cannot take the keys away, so the damage ends with the session. That is why the CSP, the Trusted Types enforcement (§8.6) and the sandboxed frames (§5, §7) matter more for sealed accounts, and why the installed native app is the high-assurance path (e2ee.md D18).
- **CryptPad's split** (cryptpad.md §6.1) puts the whole UI in a sandbox origin with keys in an outer page. Rejected for v1: every surface that renders foreign content is already a sandboxed frame here, and a second origin for the whole UI makes deployment much harder. CryptPad ships a 51-test self-check page because its two-domain setup is commonly misconfigured [V there].

---

## 9. Accessibility and input

### 9.1 Target: WCAG 2.2 AA

WCAG 2.2 (W3C Recommendation since October 2023 [R]) added these criteria at levels A and AA. Each becomes a design rule:

| Criterion | Rule in Kin |
|-----------|-------------|
| 2.4.11 Focus Not Obscured (Minimum) | `scroll-padding-top` equals the sticky header height; toasts sit outside the list and reader areas |
| 2.5.7 Dragging Movements | every drag (to a folder, to a calendar slot) has a keyboard and menu equivalent ("Move to…", `v`) |
| 2.5.8 Target Size (Minimum), 24×24 CSS px | compact density keeps row actions at 24 px or more |
| 3.2.6 Consistent Help | the help entry stays in the same place in every app |
| 3.3.7 Redundant Entry | compose and forms keep entered values across steps |
| 3.3.8 Accessible Authentication (Minimum) | passkeys at the hub need no cognitive test |

Older criteria that shape this design: 2.1.4 Character Key Shortcuts (§9.3), 2.2.1 Timing Adjustable (the undo-toast duration is a setting, and `z` undoes after the toast is gone), 1.4.4 and 1.4.10 (text resizable to 200%, reflow at 320 CSS px, both handled with container queries and `rem`), and 4.1.3 Status Messages (live regions).

**Testing.** axe-core in the end-to-end tests on every page a test visits, as HEY does (inspiration.md §2.8 [V there]). It is vendored into the test harness and not shipped. Manual screen-reader passes each release: NVDA with Firefox and Chrome, VoiceOver with Safari on macOS and iOS, TalkBack with Chrome.

### 9.2 ARIA patterns (WAI-ARIA Authoring Practices)

| Surface | Pattern | Details |
|---------|---------|---------|
| Message list (virtualized) | **grid** | `role="grid" aria-multiselectable="true" aria-rowcount={total}` with a label naming the mailbox. Each row has `role="row" aria-rowindex={n} aria-selected`, with `gridcell`s inside. One roving `tabindex="0"` on the focused row. **The focused row is always rendered**, even when it scrolls out of view. Home, End, PageUp and PageDown move by window, and the engine fetches the target window. State goes into the row's accessible name ("Unread, flagged, Ana Pérez, Renewal, 10:42"), never colour alone. `aria-busy` is set while a window loads |
| Thread view | **feed** | One `article` per message with `aria-posinset`, `aria-setsize` and `aria-labelledby` (sender and date). A collapsed message is a `button` with `aria-expanded`. PageDown and PageUp move between articles. The mail frame carries `title="Message from …"` |
| Folder tree | **tree** | `treeitem` with `aria-level`, `aria-setsize`, `aria-posinset`, `aria-expanded`; type-ahead; the unread count is in the name ("Inbox, 12 unread"). Grouping by recipient address (§3.3) is one more level |
| Calendar month | **grid** (the date-grid pattern) | Weekday `columnheader`s; each day is a `gridcell` holding its events as buttons; arrows move by day, PageUp and PageDown by month |
| Calendar week and day | no APG pattern fits | Events are buttons in day columns, each named with time, title and calendar; arrows move by slot, Enter creates an event. An agenda list view is always one key away as the fully linear alternative |
| Recipient fields | **combobox** with list autocomplete | Recipients are tokens; each token is a button whose name is "Remove …" |
| Command palette | native `<dialog>` holding a combobox and a `listbox` | `aria-activedescendant` on the input |
| Menus | **menu button** | `popover` holding `menu` and `menuitem` |
| Toasts | `role="status"`, or `alert` for errors | The undo action also has a shortcut |
| Compose and notes editor | inside the island | ProseMirror's `contenteditable` with `role="textbox" aria-multiline="true"`; toolbar `role="toolbar"` |
| Dialogs | native `<dialog>.showModal()` | Focus trap, inert background and Esc come from the platform |

Native first: `<dialog>`, `popover`, invoker commands and `inert` remove most of the custom JavaScript that headless component libraries exist for. Anchor positioning is not Baseline, so placement is computed in Rust (§6.1). This is the component work that the TypeScript-UI alternative (§2.4) would have avoided. It amounts to about fifteen components in `kin-ui`.

### 9.3 Keyboard first

- **Default keymap**: Gmail's single keys extended as HEY does (inspiration.md §2.8): `j`/`k`, Enter, `u` back, `e` archive, `#` trash, `r`/`a`/`f`, `c` compose, `/` search, `x` select, `s` star, `?` help, `g` then a letter to go somewhere, `Mod+K` the palette, Esc to close. Action bars show each action's key, as HEY's do.
- **Keymap format**, stored in the synced settings object (§6.5):

```json
{ "version": 1,
  "bindings": { "mail.archive": ["e"], "mail.goto.inbox": ["g i"], "palette.open": ["Mod+k"],
                "mail.reply": ["r"], "mail.trash": ["#", "Delete"] },
  "scopes": { "mail.archive": "list|reader", "palette.open": "global" },
  "singleKeyShortcuts": true }
```

- `singleKeyShortcuts: false` turns off every unmodified single-key binding, which satisfies WCAG 2.1.4. Remapping is per command, and conflicts are rejected when the keymap is saved.
- **Matching**: compare `KeyboardEvent.key` for printable keys. When `key` is not ASCII (a Cyrillic or Greek layout, for example), fall back to `KeyboardEvent.code` read through the US layout, so that `j` still works. Ignore events whose target is editable (`input`, `textarea`, `contenteditable`) or inside an island or plugin frame.
- **One command registry.** Every action is a command with an id, a Fluent title, a default key, a scope, an enabled predicate and a handler. The palette, the menus, the tooltips and the `?` sheet are all generated from it, and plugins add commands to it (§7.2).
- **Fuzzy matching** for the palette, in Rust. `frizbee` 0.13.0 (MIT, 2026-08-13) is a candidate; so is a 100-line subsequence scorer, since palette lists stay under a few thousand entries. `nucleo-matcher` 0.3.1 is MPL-2.0 and was last released in 2024-02 [V crates.io]. `fuzzy-matcher` 0.3.7 was last released in 2020.

### 9.4 Internationalization, right-to-left, time zones

- **Messages: Fluent**, with `fluent-bundle` 0.16.0 (Apache-2.0 OR MIT, 55 KB brotli [M §1.5]). There is one `.ftl` resource set per locale, fetched at start-up for the active locale only and cached by the service worker. A thin `kin-i18n` wrapper exposes the locale as a signal. `leptos-fluent` 0.3.1 exists but was last released 2025-12-29 [V].
  - Strongest alternative: `leptos_i18n` 0.6.3 (2026-11-09), which checks keys at compile time. It loses because it generates code per key and locale, so the binary grows with every language, and a new translation needs a rebuild.
  - ICU MessageFormat 2 is final in CLDR [R], but no mature Rust implementation exists [R].
  - Fluent's tooling (Pontoon, Weblate [R]) and its asymmetric localisation suit volunteer translators.
- **Formatting** goes through `Intl` via `js-sys`: dates, numbers, relative time, lists, display names, and `Intl.Collator` for sorting contacts. `Intl.DateTimeFormat` costs 6.4 KB brotli against 172.6 KB for ICU4X [M §1.5]. `Intl.Segmenter` (Baseline widely available since 2026-10-16) segments CJK text for search (§3.7).
- **Time zones.**
  - Formatting an instant in any IANA zone works through `Intl.DateTimeFormat({timeZone})`.
  - Turning wall time into instants (recurrence expansion, "09:00 in New York" across a DST change) needs tz rules. **Temporal is not Baseline** (Chrome 144, Firefox 139, no Safari).
  - The calendar chunk therefore uses `jiff` 1.0.2. Instead of bundling the whole tz database (105 KB brotli [M]), it builds zones from TZif bytes with `jiff::tz::TimeZone::tzif(name, data)` (`jiff-1.0.2/src/tz/timezone.rs:547` [V]). TZif files are fetched for the zones in use (one to three KB each [R]) and cached in OPFS.
  - Move to Temporal through `js-sys` once Safari ships it.
- **Right-to-left.**
  - `dir` on `<html>` comes from the locale. Layout uses CSS logical properties only (Baseline widely available) and `:dir()` (Baseline widely available since 2026-06).
  - Only directional icons are mirrored.
  - Names, subjects and previews in list rows are wrapped in `<bdi>`, so that an Arabic subject cannot reorder an English row.
  - The mail frame's root gets `dir="auto"`, and the editor island supports per-paragraph direction.
- **Locale choice**: the user setting (synced), then `navigator.languages`, then the tenant default.

---

## 10. Performance budgets

### 10.1 Budgets, and where we stand

The build fails when a size budget is exceeded. Timing budgets warn in CI on every change and are checked on a real phone nightly.

| Metric | Budget | Measured so far | How measured |
|--------|--------|-----------------|--------------|
| One app's main-thread WASM, brotli | ≤ 300 KB | 96.9 KB for the routed benchmark app [M §1.3] | xtask size gate |
| JS glue plus `kin-boot.js`, brotli | ≤ 15 KB | glue 6.6 KB [M] | xtask |
| CSS, brotli | ≤ 30 KB | — | xtask |
| HTML shell with inline skeleton | ≤ 10 KB | — | xtask |
| Engine worker WASM, brotli | ≤ 450 KB | about 380 KB: SQLite + FTS5 + OPFS 351 KB plus JSON 29 KB, before sealing code [M §1.5] | xtask |
| Sanitizer worker, brotli, lazy | ≤ 250 KB | 214 KB for ammonia alone; the CSS sanitizer comes on top [M] | xtask |
| Calendar code in the engine, lazy | ≤ 150 KB | `jiff` with bundled tz 105 KB [M]; less with TZif files on demand (§9.4) | xtask |
| Editor island (JS), lazy | ≤ 250 KB brotli | collab.md measured `yrs` at 98 KB brotli on the Rust side; the island bundle is still to measure | xtask |
| Cold first visit to an interactive inbox, mid-range phone on 4G | ≤ 3.0 s | WASM ready 97 to 112 ms at 6x CPU throttle on localhost [M §1.4]; network and sync not measured | lab: CDP CPU and network throttling; field: opt-in RUM |
| Warm start (service worker plus local data) to first real rows | ≤ 1.0 s on a phone, ≤ 300 ms on a desktop | engine 8 ms + VFS 6 ms + open 9 ms + 0.1 ms per page query [M §1.6] | CDP |
| Open a cached message: click to body painted | ≤ 100 ms | sanitizer throughput not measured yet | `performance.mark`, Event Timing |
| Interaction to Next Paint, p75 | ≤ 200 ms (the "good" threshold [R]) | — | Event Timing API (Baseline since 2025-12-12 [V]) |
| Scrolling the list | script ≤ 4 ms per frame at 4x throttle; p95 frame interval ≤ 18 ms; no frame over 50 ms | 0.90 to 1.11 ms at 4x; p95 18.0 ms and worst 20.6 ms at 6x [M §1.4] | `$S/tools/bench.mjs`; Long Animation Frames in Chromium |
| Main-thread WASM memory, 100,000-message mailbox open | ≤ 32 MB | 2.44 MiB with 10,000 rows held [M] | `memory.buffer.byteLength` |
| Engine worker memory | ≤ 128 MB | — | the same, read in the worker |
| Local database size | — | about 305 bytes per message with the full-text index; 30.6 MB per 100,000 [M §1.6] | `navigator.storage.estimate()` |

### 10.2 How to measure

- **Every pull request**: the xtask's size gates. A headless Chrome run over the DevTools protocol does the §1.4 scroll test and the start-up timings at 1x, 4x and 6x CPU throttling. The scripts in `$S/tools` need no npm packages and can be ported to `chromiumoxide` 0.9.1.
- **Nightly**: a real mid-range Android phone over `adb` with Chrome remote debugging, which turns the throttled-desktop numbers into phone numbers. Firefox and WebKit spot checks run over WebDriver (`fantoccini` 0.22.2).
- **In the field**: opt-in, self-hosted RUM with no third party. It records Largest Contentful Paint, Interaction to Next Paint, Long Animation Frames (Chromium only), time to first rows and sync lag.
- **Memory**: `performance.measureUserAgentSpecificMemory()` needs cross-origin isolation [R], which Kin does not have (§8.7), so read WASM `memory.buffer.byteLength` in each context instead.

### 10.3 Techniques, with their measured effect where known

| Technique | Effect |
|-----------|--------|
| `opt-level="z"`, fat LTO, `codegen-units=1`, `panic="abort"`, `strip=true` | `z` is 7% smaller in brotli than `s` and 21% smaller than `opt-level=3` for Leptos [M §1.3] |
| `wasm-opt -Oz` | at most −2.2% brotli, sometimes larger [M §1.8]: optional (decision 16) |
| `--cfg erase_components` | +7.6% larger [M]: a compile-time aid, not for release |
| Avoid monomorphization bloat | `postcard` rather than `serde_json` on the UI side (JSON parsing lives in the engine); `dyn` in cold paths; `#[inline(never)]` on large generic functions; find the culprits with `twiggy` 0.8.0 (`top`, `dominators`, `monos`), installed in CI |
| Splitting | one binary per app first (decision 15); `#[lazy]` with `wasm_split_cli_support` inside an app later; the sanitizer, calendar code and islands load lazily |
| Streaming compilation | `instantiateStreaming` with `Content-Type: application/wasm`; Chrome then caches the compiled code [R] |
| Compression | brotli 11 precompressed and served statically (zstd 19 is 6% worse on these files [M §1.3]; zstd content-encoding is Baseline only since 2026-02-11 [V]). Compression dictionary transport, for small updates, is Chromium-only [V]: later |
| Preloading | `<link rel="modulepreload">` for the glue and `<link rel="preload" as="fetch" type="application/wasm" crossorigin>` for the WASM, as the benchmark page does [M]; the engine's WASM is preloaded too |
| HTML shell before WASM | a static skeleton (top bar, folder placeholder, twelve skeleton rows) styled by the tenant theme; the WASM replaces it when ready (client-side rendering, no hydration) |
| Fonts | system font stack by default; tenant fonts are optional, WOFF2 with `font-display: swap` |
| Main thread | nothing heavy; fixed row heights; one `requestAnimationFrame` write per frame (§4) |

---

## 11. The later requirements, as they touch the client

| Requirement | What the client does | Owner of the rest |
|-------------|----------------------|-------------------|
| R14 sealed by default | Decrypts, sanitizes, indexes and searches in the engine; keys in the worker only (§8.8); sealed summaries in the list loop (§3.2); proxy tickets (§5.2); push text decrypted on the device or "New mail" (§8.3) | e2ee.md |
| R15 app manifests | One web app manifest per app, plus the suite's, generated per host (§8.1); the plugin manifest with `kind: "app"` declares an app to the suite (§15.1); a route manifest for native shells (inspiration.md D12) | offline.md, cloud.md (hostnames; "the user-content origin must never fall inside a manifest's scope") |
| R16 offline, and resolving differences on reconnect | §3: the local replica, a durable operation queue with inverses, per-property patches, compare-and-swap with a three-way merge for records, CRDTs for notes and documents, conflicted copies for files and drafts, re-sealing under a new epoch (e2ee.md D24). Conflicts reach the UI as `Event::Conflict` (§13), so a change in merge policy does not change the protocol | offline.md (merge semantics), collab.md (documents) |
| R17 version history | A history view per object. Documents use collab.md §8.4's signed snapshot DAG: restore is a forward edit, and the diff is computed in the client from two decoded versions. JMAP objects (contacts, events, files) use `draft-ietf-jmap-object-history-04` ("retrieve historical versions of objects, including objects that have been destroyed… and to restore them with Foo/set" [V abstract]) where the server implements it | versioning.md |
| R18 fan-out through a message bus | Invisible to the client: one push channel per profile, held by the leader's engine (§3.4); every gap repaired with `/changes` from the stored state; backoff with jitter (§3.2). The bus carries ids and state strings only (e2ee.md D25) | realtime.md, cloud.md |
| R19 GraphQL | The web client does not use it. JMAP already gives property selection, batching, back-references and `/changes` sync, and product.md §10.3 requires the client to use exactly what third parties get. Plugins may call a GraphQL surface from their own backends; for sealed accounts it can return metadata only (collab.md §8.1) | api.md |
| R20 SSE and serverless | The HTTP transport reads the event source with `fetch` streaming and reconnects with `Last-Event-ID` whenever a platform ends the stream (§3.2). With no push at all it polls `/changes` every 60 s while visible and relies on Web Push while hidden. In serverless mode cloud.md prefers WebSocket through API Gateway, which the same `Transport` trait serves. The owner's remark about longer Lambda runs (requirements.md: unverified) does not affect the client, which reconnects in any case | cloud.md, hosting.md |
| R21 hosting modes | One static build for every mode. The client discovers everything from `/.well-known/jmap` and the session resource (API, WebSocket, event source, upload and download URLs, the proxy, the relay). It assumes only that the static files, the API and the session cookie share one hostname, so in serverless mode the CDN must route `/jmap/*` and `/auth/*` on the same host. The user-content host is optional (§5.3) | hosting.md, cloud.md |

---

## 12. Crate and module layout

Names follow conventions.md §9 (a `crates/` folder, a `kin-` prefix, `kin-web` for the web client, edition 2024, resolver 3, workspace lints) and reuse the names other reports already proposed: e2ee.md §7.7 (`kin-seal`, `kin-keys`, `kin-sync`, `kin-mail`, `kin-sdk`), collab.md D19 (`kin-doc-pm`, `kin-doc-cm`), and jmap.md D13 (one shared protocol crate for server and client).

```
kin/
├─ crates/
│  ├─ kin-jmap/             JMAP types, request builder with result references, PatchObject, errors,
│  │                        capability-gated serialization (jmap.md D13). Shared with the server. No I/O
│  ├─ kin-proto/            the worker protocol (§13): envelope, requests, responses, events, row types.
│  │                        postcard. No I/O
│  ├─ kin-seal/  kin-keys/  sealed formats, HPKE, rings, device-key providers (e2ee.md §7.7)
│  ├─ kin-sync/             the engine core, sans-io: session, state strings, /changes, /queryChanges,
│  │                        push handling, operation queue, outbox, conflict rules; Store trait with the
│  │                        SQLite implementation (rusqlite natively, sqlite-wasm-rs on wasm32);
│  │                        Transport and Clock traits
│  ├─ kin-mail/             MIME (mail-parser, mail-builder), summaries, FTS5 index and the query parser
│  ├─ kin-sanitizer/        HTML and CSS sanitizer, remote-resource enumeration, dark-mode colour pass,
│  │                        quote marking. Built natively (the server's ingest) and for wasm32
│  ├─ kin-sdk/              the facade: decrypted RFC 8621, JSCalendar and JSContact shapes, events
│  │                        (e2ee.md §7.7); what the engine worker, the native shells and the bridge use
│  ├─ kin-doc-pm/ kin-doc-cm/  the yrs bindings for the editor islands (collab.md D19)
│  ├─ kin-engine-worker/    cdylib for wasm32: worker entry, message loop over kin-proto, browser
│  │                        Transport (fetch, WebSocket, streaming event source), OPFS VFS install and
│  │                        hand-over, blob cache, WebCrypto key provider, push glue
│  ├─ kin-sanitizer-worker/ cdylib: kin-sanitizer behind a minimal message loop
│  ├─ kin-theme/            DTCG 2025.10 parser, resolver, contrast validator, CSS compiler. Used by the
│  │                        xtask, the server (tenant themes) and the engine (user themes)
│  ├─ kin-i18n/             Fluent bundles, locale negotiation, Intl bindings (dates, numbers, lists,
│  │                        relative time, collator, segmenter)
│  ├─ kin-ui/               components: virtual grid, tree, feed, dialog, menu, popover, combobox,
│  │                        toast, command palette, keymap, focus and live-region helpers; stylance CSS
│  ├─ kin-shell/            what every app page shares: top bar, app switcher, search box, command
│  │                        registry, settings, theme application, leader election, the engine client
│  │                        (MessagePort or BroadcastChannel proxy), hosts for the mail frame, the
│  │                        islands and plugins
│  ├─ kin-app-mail/  kin-app-calendar/  kin-app-drive/  kin-app-contacts/  kin-app-tasks/
│  │  kin-app-notes/  kin-app-settings/           one crate of UI per app
│  ├─ kin-web/              the browser binaries, one [[bin]] per app (decision 15):
│  │                        src/bin/mail.rs = kin_shell::run(kin_app_mail::App), and so on
│  ├─ kin-plugin/           manifest types, capability model, JSON-RPC types generated from wit/,
│  │                        index format, signature checks
│  └─ kin-desktop/          later: Tauri 2 shell running kin-sdk natively and kin-web's UI
├─ web/
│  ├─ boot/                 kin-boot.js (Trusted Types policy, WASM start with integrity), HTML shells
│  │                        per app with the inline skeleton
│  ├─ sw/                   sw.js; the optional notification-decrypt WASM (a kin-seal subset)
│  ├─ frame/                mail-frame.html and bootstrap.js (hash-pinned)
│  ├─ islands/              editor island (Tiptap 3, ProseMirror, thin plugin, kin-doc-pm WASM) and the
│  │                        PDF.js island: vendored built bundles with checksums, no npm at build time
│  └─ plugin-sdk/           the TypeScript SDK, types generated from wit/, published separately
├─ wit/                     kin-plugin.wit (the client host API), kin-mail-filter.wit (server)
├─ themes/                  default themes as DTCG files plus resolver documents
├─ xtask/                   dist, dev, size budgets, asset manifest, precache list, SRI and CSP hashes,
│                           WAICT manifest, island checksum checks
└─ scripts/build-web.sh     `cargo xtask dist` (conventions.md §8.2)
```

Inside `kin-sync`:

```
kin-sync/src/
  lib.rs         Engine<S: Store, T: Transport, C: Clock>; the request handler; the event stream
  session.rs     session resource, capabilities, limits, sessionState
  transport.rs   trait Transport { async fn call(&self, req: jmap::Request) -> Result<jmap::Response>;
                                   fn push(&self) -> impl Stream<Item = PushEvent>; }
  changes.rs     the per-type delta loop, cannotCalculateChanges recovery
  live.rs        live queries, windows, queryChanges, row patches
  ops.rs         operation queue, squashing, inverses, undo groups
  outbox.rs      the draft and submission state machine
  conflict.rs    merge rules per type (§3.6)
  blobs.rs       blob cache, chunked and resumable upload, downloads to files
  store/         mod.rs (trait), sqlite.rs, schema.sql, migrate.rs
```

Everything above `kin-engine-worker` and `kin-web` builds and tests natively, so `cargo test` covers sync, merge, sanitizing and theme compilation without a browser. `wasm-bindgen-test` runs only the browser glue.

**One workspace or two.** ecosystem.md compiled the case: a workspace that holds Kith's `rusqlite` 0.40 next to the client's `rusqlite` 0.41 fails to resolve, because only one package may claim the `sqlite3` `links` value, even when the client's use is gated to `wasm32` [C there]. Its order of exits, which I follow:

1. Kith moves to `rusqlite` 0.41 or later (add it to kith.md's request list). That also clears RUSTSEC-2026-0459 (`libsqlite3-sys` below 0.39, SQLite below 3.54).
2. Until then, the crates that link SQLite (`kin-sync`, `kin-mail`, `kin-sdk`, `kin-engine-worker`, `kin-web`, `kin-desktop`) form a second Cargo workspace (`client/`, with its own `Cargo.lock`). It uses the I/O-free shared crates (`kin-jmap`, `kin-proto`, `kin-sanitizer`, `kin-theme`, `kin-seal`) as path dependencies. A second lock file also makes the exact `wasm-bindgen` pin the client needs independent of the server's.

On the client's own SQLite: the measured stack bundles SQLite 3.53.0 (§1.5), below the 3.54 that fixes RUSTSEC-2026-0459's page-cache disclosure through a crafted `-wal` file. Pin a `sqlite-wasm-rs` release that bundles 3.54 or later. That needs `wasm-bindgen` 0.2.128 or later, which the xtask's library approach allows (§2.6).

---

## 13. Worker protocol sketch (`kin-proto`)

Both ends are Rust and link this crate: the main thread's `kin-shell` and the engine worker. The protocol is also the seam that would allow a TypeScript UI later (§2.4). Treat it as a stable interface from the start.

### 13.1 Framing

- One `postMessage` carries `[ArrayBuffer(postcard(Envelope)), ...sidecar]`. The first buffer is always transferred.
- `sidecar` holds the JavaScript values postcard cannot carry: `File` and `Blob` handles (structured-cloned, which copies handles, not bytes), `ArrayBuffer`s of body parts and images (transferred), and `MessagePort`s (transferred). The envelope refers to them as `Sidecar(u8)`.
- **Channels.** The leader tab talks to the engine on the worker's own port. Followers use the switchboard's `MessagePort` where a SharedWorker exists, otherwise `BroadcastChannel("kin:rpc:<profile>")`. BroadcastChannel copies instead of transferring, so followers receive body parts as copies.
- **Versioning.** `PROTOCOL` is bumped on any breaking change. postcard is not self-describing, so enums only ever grow at the end and are never reordered. A peer that decodes an unknown variant answers `Failure::Unsupported`. `build` identifies the exact build: a follower whose build differs from the leader's shows "Reload to update" and stops mutating (§3.4 rule 5).

### 13.2 Types

```rust
pub const PROTOCOL: u16 = 1;

#[derive(Serialize, Deserialize)]
pub struct Envelope { pub v: u16, pub build: u64, pub tab: TabId, pub body: Body }

#[derive(Serialize, Deserialize)]
pub enum Body {
    Request  { id: u32, req: Request },
    Response { id: u32, res: Result<Response, Failure> },
    Event(Event),
    Cancel   { id: u32 },
    Ack      { sub: SubId, seq: u32 },      // flow control for live queries (§13.3)
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Hello { app: AppId, visible: bool, locale: String },
    Visibility { visible: bool },

    // Live queries over local data; the engine keeps them fresh.
    Subscribe   { sub: SubId, query: Query, window: Window },     // -> Event::Snapshot, then Patches
    SetWindow   { sub: SubId, window: Window },
    Unsubscribe { sub: SubId },

    // Reading.
    GetThread  { thread: Id },                                     // -> Response::Thread
    RenderBody { email: Id, remote: RemoteMode, look: FrameLook }, // -> Response::Body
    Search     { sub: SubId, q: String, scope: SearchScope, window: Window },

    // Writing (optimistic).
    Mutate     { ops: Vec<Op>, undo: Option<UndoGroup> },         // -> Response::Accepted at once
    Undo       { group: UndoGroup },
    SaveDraft  { draft: DraftDoc, attachments: Vec<Sidecar> },
    Send       { draft: Id, hold_secs: u16, send_at: Option<UtcMillis> },
    CancelSend { submission: Id },
    SetRemotePolicy { email: Id, scope: TrustScope, policy: RemotePolicy },

    // Files.
    Upload   { file: Sidecar, parent: Id, name: String },          // chunked, resumable (§4)
    Download { blob: Id, name: String, to: DownloadTarget },        // OPFS file, then save

    // Documents: connect an editor island's port to the engine's replica (collab.md §5.2).
    AttachDocument { doc: Id, port: Sidecar },
    DetachDocument { doc: Id },

    // Account and device.
    Settings(SettingsReq),
    Unlock   { method: UnlockMethod },                              // sealed accounts (§8.8)
    Lock,
    SignOut  { wipe: bool },
}

#[derive(Serialize, Deserialize)]
pub enum Response {
    Ok,
    Accepted { ops: Vec<OpId> },
    Thread   { rows: Vec<MessageRow> },
    Body {
        html: Sidecar,                   // UTF-8 bytes, transferred straight on to the frame
        parts: Vec<PartMeta>,            // cid: parts and approved images, as Sidecars
        resources: Vec<RemoteRef>,       // for the banner: count, trackers, hosts
        folds: Vec<Fold>,
        look: ColorProfile,              // what §5.5 decided: native dark, theme colours, adapted
        plain: Option<String>,           // text/plain bodies render in the main document
    },
    Uploaded { id: Id },
    Downloaded { file: Sidecar },
}

#[derive(Serialize, Deserialize)]
pub enum Event {
    Snapshot { sub: SubId, seq: u32, total: u32, offset: u32, rows: Vec<Row> },
    Patch    { sub: SubId, seq: u32, total: u32, ops: Vec<RowOp> },  // Insert, Remove, Update, Move
    Counts   { mailbox: Id, unread: u32, total: u32 },
    Sync     { phase: SyncPhase, pending_ops: u32, transport: TransportKind, last_ok: UtcMillis },
    Online(bool),
    OpFailed { op: OpId, failure: Failure, rolled_back: bool },
    Conflict { kind: ObjKind, id: Id, resolution: Resolution },        // R16: kept, merged, copied
    Progress { task: TaskId, done: u64, total: u64 },
    ResourceReady { email: Id, n: u16, part: Sidecar },                // an approved image arrived
    AuthRequired { reason: AuthReason },
    Locked,                                                            // sealed: keys unavailable
    Leader { tab: TabId, build: u64 },
    VersionSkew { leader_build: u64 },
    QuotaLow { used: u64, quota: u64 },
}

#[derive(Serialize, Deserialize)]
pub struct Failure { pub kind: FailureKind, pub msg: String /* Fluent id */, pub detail: Option<String> }

#[derive(Serialize, Deserialize)]
pub enum FailureKind { Network, Auth, Forbidden, NotFound, OverQuota, TooLarge, Conflict,
                       Locked, RateLimited, Unsupported, Internal }
```

### 13.3 Rules

- **Live queries.** `Subscribe` is answered from SQLite at once with a `Snapshot`; network results arrive later as `Patch`es against the same `seq` chain. A `Window` is `{offset, len}` with `len` no more than 200 rows. The engine sends the next `Patch` for a subscription only after `Ack {sub, seq}` for the previous one, merging changes in between, so the UI receives at most one patch per frame (§4).
- **Mutations** answer `Accepted` before any network traffic. When the server refuses one, `OpFailed` follows with `rolled_back: true` and the `Patch` that restores the rows. The UI never waits on the network to repaint.
- **Cancellation**: `Cancel {id}` for searches, downloads and renders that are no longer on screen.
- **Liveness**: followers resend a request with no reply after 2 s, and when leadership moves (`Leader`). Requests are idempotent per `(tab, id)`: the engine remembers the last 256 per tab.
- **Errors are data**: `Failure.msg` is a Fluent message id, and the UI renders it in the user's language.

Example: opening the inbox, then archiving a message.

```
shell → engine   Request{id:7,  Subscribe{sub:1, query:Mailbox(INBOX, ByReceivedDesc), window:{0,60}}}
engine → shell   Event::Snapshot{sub:1, seq:1, total:4812, offset:0, rows:[…60]}     from SQLite, ~1 ms
engine → shell   Event::Patch{sub:1, seq:2, ops:[Insert{at:0, row}]}                 after /changes
shell → engine   Ack{sub:1, seq:2}
shell → engine   Request{id:8, Mutate{ops:[SetMailboxes{email:E1, add:[ARCHIVE], remove:[INBOX]}], undo:Some(U3)}}
engine → shell   Response{id:8, Accepted{ops:[O19]}}  then  Event::Patch{sub:1, seq:3, ops:[Remove{at:4}]}
                 … the server confirms: nothing more is sent. On refusal: OpFailed{op:O19, rolled_back:true}
                 and Patch{sub:1, seq:4, ops:[Insert{at:4, row}]}
```

---

## 14. Theme format sketch

A theme is DTCG 2025.10 token files, a DTCG resolver document, and a small Kin manifest (§6.2, §6.3). Everything in the DTCG files is standard syntax, as verified above. Only `theme.json` and the `$extensions` key `com.cartertech.kin` are Kin's own.

```
harbor.kin-theme/
  theme.json
  harbor.resolver.json
  tokens/base.tokens.json        palette, spacing, radius, type, motion (mode-independent)
  tokens/light.tokens.json       system colours, light
  tokens/dark.tokens.json        system colours, dark
  tokens/contrast.tokens.json    overrides for high contrast
  assets/logo.svg  assets/logo-dark.svg  assets/icon-512.png
```

`theme.json` (Kin's manifest; the schema URL uses the placeholder domain jmap.md uses):

```json
{
  "$schema": "https://kin.example/schemas/theme-1.json",
  "kinTheme": 1,
  "id": "com.example.harbor",
  "name": "Harbor",
  "version": "1.2.0",
  "author": "Example Ltd",
  "license": "Apache-2.0",
  "resolver": "harbor.resolver.json",
  "modes": {
    "light":         { "theme": "light" },
    "dark":          { "theme": "dark" },
    "light-contrast": { "theme": "lightHighContrast" },
    "dark-contrast":  { "theme": "darkHighContrast" }
  },
  "brand": { "name": "Harbor Mail", "logo": "assets/logo.svg", "logoDark": "assets/logo-dark.svg",
             "icon": "assets/icon-512.png" },
  "requires": { "kin": ">=1.0" }
}
```

`harbor.resolver.json` (DTCG Resolver Module 2025.10):

```json
{
  "$schema": "https://www.designtokens.org/schemas/2025.10/resolver.json",
  "name": "Harbor",
  "version": "2025.10",
  "sets": {
    "base": { "sources": [{ "$ref": "tokens/base.tokens.json" }] }
  },
  "modifiers": {
    "theme": {
      "description": "Colour scheme and contrast",
      "contexts": {
        "light":             [{ "$ref": "tokens/light.tokens.json" }],
        "dark":              [{ "$ref": "tokens/dark.tokens.json" }],
        "lightHighContrast": [{ "$ref": "tokens/light.tokens.json" }, { "$ref": "tokens/contrast.tokens.json" }],
        "darkHighContrast":  [{ "$ref": "tokens/dark.tokens.json" },  { "$ref": "tokens/contrast.tokens.json" }]
      },
      "default": "light"
    }
  },
  "resolutionOrder": [{ "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }]
}
```

`tokens/base.tokens.json` (Format Module 2025.10; `oklch` components are `[L, chroma, hue]`):

```json
{
  "palette": {
    "$type": "color",
    "navy": { "900": { "$value": { "colorSpace": "oklch", "components": [0.24, 0.05, 255] } },
              "600": { "$value": { "colorSpace": "oklch", "components": [0.45, 0.06, 255] } } },
    "sea":  { "500": { "$value": { "colorSpace": "oklch", "components": [0.62, 0.13, 230], "hex": "#2f8fc4" } },
              "300": { "$value": { "colorSpace": "oklch", "components": [0.78, 0.09, 230] } } },
    "sand": { "50":  { "$value": { "colorSpace": "oklch", "components": [0.98, 0.01, 85] } } },
    "white": { "$value": { "colorSpace": "srgb", "components": [1, 1, 1] } }
  },
  "space":  { "$type": "dimension",
              "1": { "$value": { "value": 0.25, "unit": "rem" } },
              "2": { "$value": { "value": 0.5,  "unit": "rem" } },
              "4": { "$value": { "value": 1,    "unit": "rem" } } },
  "radius": { "$type": "dimension", "m": { "$value": { "value": 6, "unit": "px" } } },
  "font":   { "ui":   { "$type": "fontFamily", "$value": ["Inter", "system-ui", "sans-serif"] },
              "mono": { "$type": "fontFamily", "$value": ["JetBrains Mono", "ui-monospace", "monospace"] } },
  "motion": { "short":    { "$type": "duration",    "$value": { "value": 120, "unit": "ms" } },
              "standard": { "$type": "cubicBezier", "$value": [0.2, 0, 0, 1] } }
}
```

`tokens/light.tokens.json` (system tokens are aliases; the Kin extension names the pairs the validator checks):

```json
{
  "color": {
    "$type": "color",
    "surface": { "base":   { "$value": "{palette.sand.50}" },
                 "raised": { "$value": "{palette.white}" } },
    "text":    { "primary": { "$value": "{palette.navy.900}" },
                 "muted":   { "$value": "{palette.navy.600}" } },
    "accent":  { "base": { "$value": "{palette.sea.500}" },
                 "text": { "$value": "{palette.white}" } },
    "focus":   { "$value": "{palette.sea.500}" }
  },
  "$extensions": {
    "com.cartertech.kin": {
      "contrast": [
        { "fg": "color.text.primary", "bg": "color.surface.base",   "min": 4.5 },
        { "fg": "color.text.muted",   "bg": "color.surface.raised", "min": 4.5 },
        { "fg": "color.accent.text",  "bg": "color.accent.base",    "min": 4.5 },
        { "fg": "color.focus",        "bg": "color.surface.base",   "min": 3.0 }
      ]
    }
  }
}
```

The compiler output (abridged), one stylesheet per theme, served as `/t/{tenant}/theme-{hash}.css` or adopted as a constructed sheet (§6.3):

```css
@layer kin.reset, kin.base, kin.components, kin.theme, kin.tenant, kin.user;

@layer kin.theme {
  :root {
    color-scheme: light dark;
    --kin-color-surface-base:   light-dark(oklch(0.98 0.01 85),  oklch(0.21 0.02 255));
    --kin-color-surface-raised: light-dark(oklch(1 0 0),         oklch(0.26 0.02 255));
    --kin-color-text-primary:   light-dark(oklch(0.24 0.05 255), oklch(0.95 0.01 85));
    --kin-color-text-muted:     light-dark(oklch(0.45 0.06 255), oklch(0.78 0.02 85));
    --kin-color-accent-base:    light-dark(oklch(0.62 0.13 230), oklch(0.78 0.09 230));
    --kin-space-1: 0.25rem; --kin-space-2: 0.5rem; --kin-space-4: 1rem; --kin-radius-m: 6px;
    --kin-font-ui: Inter, system-ui, sans-serif;
    --kin-motion-short: 120ms; --kin-motion-standard: cubic-bezier(0.2, 0, 0, 1);
    --kin-density-row: 36px;
    /* kith-hub's nine names (conventions.md §8.2), so the sign-in pages match */
    --bg: var(--kin-color-surface-base); --card: var(--kin-color-surface-raised);
    --ink: var(--kin-color-text-primary); --muted: var(--kin-color-text-muted);
    --line: var(--kin-color-border-subtle); --accent: var(--kin-color-accent-base);
    --accent-ink: var(--kin-color-accent-text); --danger: var(--kin-color-danger); --ok: var(--kin-color-success);
  }
  :root[data-scheme="light"] { color-scheme: light; }
  :root[data-scheme="dark"]  { color-scheme: dark; }
  :root[data-density="compact"]  { --kin-density-row: 28px; }
  :root[data-density="spacious"] { --kin-density-row: 44px; }
  @media (prefers-contrast: more) {
    :root { --kin-color-text-muted: light-dark(oklch(0.30 0.05 255), oklch(0.90 0.01 85)); }
  }
  @media (prefers-reduced-motion: reduce) { :root { --kin-motion-short: 0ms; } }
}
```

Validation rules applied before any of this is served: the manifest schema; the DTCG types; every alias resolves with no cycles; every system token in `kin-theme`'s required list exists in every mode; each `contrast` pair meets its minimum in every mode, plus the built-in pairs, which a theme cannot drop; caps of 64 KB of tokens and 512 KB of assets; the SVG logo is reduced to a static subset with no scripts, links or external references. The emitted values come from the parsed types, so no theme text reaches CSS verbatim.

---

## 15. Plugin API sketch

### 15.1 Manifest, `kin-plugin.json`

```json
{
  "kinPlugin": 1,
  "id": "com.example.crm",
  "kind": "extension",
  "name": "Example CRM",
  "version": "2.3.0",
  "publisher": { "name": "Example Ltd", "did": "did:kith:…", "url": "https://example.com" },
  "license": "Apache-2.0",
  "requires": { "kin": ">=1.2", "api": "kin:plugin@0.1" },
  "entry": { "ui": "ui/index.html" },
  "server": { "cards": "https://crm.example.com/kin/cards", "webhooks": "https://crm.example.com/kin/hooks" },
  "contributes": {
    "commands":       [{ "id": "crm.log", "title": "Log message to CRM", "keys": ["Mod+Shift+l"] }],
    "message.action": [{ "id": "log", "title": "Log to CRM", "icon": "icons/log.svg", "command": "crm.log" }],
    "sidebar.panel":  [{ "id": "contact", "title": "CRM", "when": "view == 'mail.reader'", "ui": "ui/panel.html" }],
    "message.banner": [{ "id": "deal", "card": true, "when": "sender.domain in ['customer.example']" }],
    "compose.beforeSend": [{ "id": "dlp", "timeoutMs": 5000 }]
  },
  "permissions": ["mail.read.current", "compose.read.current", "identity.basic", "storage.plugin", "notifications"],
  "network": { "allowedDomains": ["https://api.crm.example.com"],
               "reasoning": "Looks up the sender in your CRM" }
}
```

`kind` is `extension` or `app`. An `app` adds `"app": {"route": "/apps/kanban", "nav": {"title": "Boards", "icon": "icons/app.svg"}}` and becomes a page in the shell, which is R15's "manifest that declares each app to the suite". `when` expressions use a small fixed grammar evaluated by the host (equality, `in`, `&&`, `||` over a documented context), never code. `network.allowedDomains` follows Figma's semantics (match patterns, required `reasoning` for `*`) [V] and becomes the frame's `connect-src` (§7.4).

### 15.2 The host API in WIT (`wit/kin-plugin.wit`)

```wit
package kin:plugin@0.1.0;

interface types {
  type id = string;
  record address { name: option<string>, email: string }
  enum field { headers, text, html }
  record message-view {
    id: id, thread-id: id, sender: list<address>, to: list<address>, cc: list<address>,
    subject: string, received-at: u64, text: option<string>, html: option<string>,
  }
  record outgoing { draft-id: id, to: list<address>, external: list<address>, subject: string, size: u64 }
  variant host-error { denied(string), not-found, limit-exceeded, unavailable(string) }
  variant verdict { allow, warn(string), block(string) }
}

/// mail.read.current: only the message the user acted on, only the fields asked for
interface mail {
  use types.{field, message-view, host-error};
  current-message: func(fields: list<field>) -> result<message-view, host-error>;
}

/// compose.write.current; the host sanitizes inserted HTML with kin-sanitizer
interface compose {
  use types.{host-error};
  insert-text: func(text: string) -> result<_, host-error>;
  insert-html: func(html: string) -> result<_, host-error>;
}

interface ui {
  toast: func(message: string);
  open-panel: func(panel: string);
  set-height: func(px: u32);
}

/// storage.plugin: 1 MiB per plugin and user, synced as a vendor JMAP object
interface storage {
  use types.{host-error};
  get: func(key: string) -> option<list<u8>>;
  set: func(key: string, value: list<u8>) -> result<_, host-error>;
}

world client-plugin {
  import mail;
  import compose;
  import ui;
  import storage;
  use types.{id, outgoing, verdict};
  export on-message-opened: func(message: id);
  export before-send: func(draft: outgoing) -> verdict;      // called with a 5 s budget
  export run-command: func(command: string);
}
```

### 15.3 The same API on the wire (iframe tier)

The SDK is generated from the WIT: interfaces become method prefixes, kebab-case becomes camelCase, and a variant is a one-key object. The messages are JSON-RPC 2.0 on the transferred `MessagePort`.

```json
→ host   {"jsonrpc":"2.0","id":7,"method":"mail.currentMessage","params":{"fields":["headers","text"]}}
← host   {"jsonrpc":"2.0","id":7,"result":{"id":"Mx1","threadId":"Tq4",
          "sender":[{"name":"Ana Pérez","email":"ana@customer.example"}],"to":[],"cc":[],
          "subject":"Renewal","receivedAt":1795000000000,"text":"…","html":null}}

→ host   {"jsonrpc":"2.0","id":8,"method":"mail.currentMessage","params":{"fields":["html"]}}
← host   {"jsonrpc":"2.0","id":8,"error":{"code":-32001,"message":"denied",
          "data":{"capability":"mail.read.current","reason":"no user action on this message"}}}

host →   {"jsonrpc":"2.0","id":31,"method":"beforeSend",
          "params":{"draft":{"draftId":"D9","to":[],"external":[{"email":"x@other.example"}],"subject":"Q3","size":48211}}}
← plugin {"jsonrpc":"2.0","id":31,"result":{"warn":"1 external recipient"}}
```

Error codes: `-32001` denied, `-32002` not found, `-32003` limit exceeded, `-32004` unavailable; the standard JSON-RPC codes otherwise. The host times out a plugin call after its declared budget. By default a `beforeSend` timeout counts as `allow` with a logged warning, so that a broken plugin cannot stop mail from being sent; a tenant policy can make a named compliance plugin fail closed instead.

### 15.4 Cards (server tier)

A plugin's server answers the host's signed card request with a document the host renders with `kin-ui` components. The vocabulary is fixed: text, key-value, image, buttons, a divider and a form with text, select and date inputs.

```json
{
  "kinCard": 1,
  "header": { "title": "Ana Pérez", "subtitle": "Customer since 2021" },
  "sections": [{
    "widgets": [
      { "type": "keyValue", "label": "Open deal", "value": "Renewal, 12,000 EUR" },
      { "type": "buttons", "items": [
        { "text": "Open in CRM",    "action": { "openUrl": "https://crm.example.com/deals/42" } },
        { "text": "Log this email", "action": { "invoke": "log", "params": { "stage": "renewal" } } } ] }
    ]
  }]
}
```

`openUrl` goes through the same link handling as mail (§5.3). `invoke` posts a signed `card.action` webhook. Images in cards are fetched by the engine, only from the plugin's `allowedDomains`, and shown as blob URLs.

### 15.5 The server-side delivery filter (`wit/kin-mail-filter.wit`)

```wit
package kin:mail-filter@0.1.0;

interface types {
  record header { name: string, value: string }
  record envelope { mail-from: string, rcpt-to: list<string>, client-ip: string, authenticated: bool }
  variant verdict { accept, discard, reject(string), tempfail(string), file-into(string), add-keyword(string) }
}

interface message {
  use types.{header};
  resource msg {
    headers: func() -> list<header>;
    body-text: func(max-bytes: u32) -> option<string>;
    size: func() -> u64;
  }
}

world mail-filter {
  use types.{envelope, verdict};
  use message.{msg};
  import log: func(line: string);
  export filter: func(env: envelope, m: borrow<msg>) -> verdict;
}
```

Run in wasmtime with fuel, epoch interruption, a 32 MiB memory cap and a 50 ms budget. It is available only where the server reads the message (§7.6).

### 15.6 Webhooks

```
POST https://crm.example.com/kin/hooks
webhook-id: msg_2Kx7…
webhook-timestamp: 1795000000
webhook-signature: v1,K5oZfzN95Z9UVu1EsfQmfVNQhnkZ2pj9o9NDN/H/pI4=
Content-Type: application/json

{"type":"mail.received","account":"A1","email":"Mx1","thread":"Tq4","mailboxes":["INBOX"],
 "receivedAt":"2026-11-22T10:42:00Z","sealed":true}
```

The Standard Webhooks header names and the `v1,` HMAC-SHA256 signature are recalled, not re-read here [R]. For a sealed account the payload holds ids and readable metadata only (e2ee.md D25).

---

## 16. Risks and open questions

### 16.1 Risks

| # | Risk | Mitigation |
|---|------|-----------|
| 1 | Leptos has one primary author and a thin component ecosystem; Stalwart moved its admin UI from Leptos to React (§2.3) | About fifteen components written in-house on native `dialog`, `popover` and invoker commands (§9.2); the worker protocol is the seam for a TypeScript UI if needed (§13) |
| 2 | R4 rests on the sanitizer and the bootstrap filter, not on CSP: `meta refresh`, `link rel=prerender`, `preconnect` and `iframe` still reach a tracker under a strict CSP once `allow-scripts` is set [M §1.9] | One `kin-sanitizer` crate for server and client; the second-line filter in the frame; the tracking corpus run in three engines as a release gate (§5.2) |
| 3 | Sealed by default puts plaintext, keys and search in the browser, so a same-origin script injection costs far more, and a server can still ship modified code (e2ee.md §10.1) | Strict CSP, enforced Trusted Types, SRI with `Integrity-Policy`, a WAICT manifest in report mode, sandboxed frames for all foreign content, keys only in the engine worker, the native app as the high-assurance tier (§8.6, §8.8) |
| 4 | The Trusted Types `default` policy is a regular expression over Leptos template strings; a Leptos change in how it builds templates could break it or slip past it | End-to-end tests with enforcement on; upstream a named-policy option to tachys |
| 5 | `opfs-sahpool` allows one connection, and leader hand-over in hidden, frozen or discarded tabs is unproven, especially in iOS Safari (§3.4) | A spike before committing: freezing, discarding and `pauseVfs()` hand-over in Chrome, Firefox and Safari, on desktop and mobile |
| 6 | One binary per app duplicates the shell (perhaps 100 to 150 KB brotli each) and makes an app switch a page load | Cross-document view transitions where supported; the service worker serves pages from cache; revisit `wasm-split` if switching feels slow |
| 7 | Chromium-only features (share target, file and protocol handlers in the manifest, window controls overlay, Long Animation Frames) and badging missing in Firefox | Feature detection; nothing essential depends on them |
| 8 | Web Push on iOS needs a home-screen install; with "unlock with passkey", notifications can only say "New mail" | State it in the settings; native apps for rich notifications |
| 9 | Kith gaps: no exchange key for browser devices, PRF and related origins unplanned, no DPoP (kith.md §4.6, §6.5) | Sealed accounts in the browser wait on e2ee.md D19's Kith changes; the backend-for-frontend session avoids the token gaps |
| 10 | The locally installed wasm-bindgen CLI (0.2.127) cannot build the newest SQLite crates (§1.5). The SQLite bundled by the measured stack (3.53.0) is below the 3.54 that fixes RUSTSEC-2026-0459. Kith's `rusqlite` 0.40 and the client's 0.41 cannot share one workspace (ecosystem.md) | The xtask links `wasm-bindgen-cli-support` at the version in `Cargo.lock` (§2.6); pin a `sqlite-wasm-rs` with SQLite 3.54 or later; a separate client workspace until Kith moves (§12) |
| 11 | The sanitizer's speed and memory on large newsletters in WASM is unmeasured | Measure in the first spike; the worker recycling limit (§4) caps the damage |

### 16.2 Questions only the owner can answer

1. Is it acceptable that moving between apps (mail to calendar) is a page load of a few hundred milliseconds, in exchange for independent, smaller per-app bundles and per-app installs (decision 15)?
2. On the web, should sealed accounts default to "stay unlocked on this device" (notifications show sender and subject) or to "unlock with passkey" each session (§8.8)?
3. For designed HTML mail in dark mode, should the default be to adapt the colours, or to show the original on a light card (§5.5)?
4. Should the project run a community plugin index in the first year, or should plugins be installed only by tenant administrators from signed packages (§7.5)?
5. collab.md D21 asks whether CodeMirror 6 may join Tiptap and PDF.js as a third island, for Markdown and plain text. The client is ready either way.

### 16.3 Needs more research

- Sanitizer throughput and memory in WASM: milliseconds per 100 KB of newsletter HTML, and peak memory.
- Safari and Firefox behaviour for `prefers-color-scheme` inside a frame whose element sets `color-scheme` (§1.9 measured Chrome only, with emulation).
- iOS Safari with Web Locks and OPFS sync handles in background tabs; storage eviction on iOS for installed web apps.
- Leptos 0.9 `#[lazy]` with `wasm_split_cli_support` driven from our own xtask, for splitting inside an app.
- The editor island's real size (Tiptap with ProseMirror and `kin-doc-pm`) against the 250 KB budget.
- Whether a frame's CSP `'self'` matches anything in an opaque-origin document in each engine (§7.4 avoids depending on it).

---

## 17. Sources read in this continuation

Earlier sections cite their own sources; these are the ones read for sections 1.8 to 16.

- Local, measured: `$S/mailframe/` (frame experiment, `results.json`), `$S/wasm-opt-results.txt`, `$S/tools-bin/install.log`.
- Local crate sources in `$S/cargo-home/registry/src/`: `tachys-0.2.19/src/renderer/dom.rs` (templates through `innerHTML`, CSSOM style writes), `tachys-0.2.19/src/html/style.rs`, `ammonia-4.2.5/src/lib.rs` (`filter_style_properties`), `jiff-1.0.2/src/tz/timezone.rs` (`TimeZone::tzif`), `web-sys-0.3.104/Cargo.toml` (no Trusted Types features).
- `$S/fetched/web-features.json` (Baseline status of every platform feature named in §6.1, §8 and §9), `rfc8621.txt` (`EmailDelivery`, lines 434-446), `rfc8291.txt` (payload size and padding), `draft-ietf-jmap-emailpush-05.txt`, `draft-ietf-jmap-object-history-04.txt`.
- Fetched today: `https://www.designtokens.org/TR/2025.10/format/`, `/color/`, `/resolver/` (saved with `.txt` copies in `$S/fetched/`); `https://developers.figma.com/docs/plugins/manifest/` and `/how-plugins-run/`.
- Other reports read: requirements.md (owner decisions), kith.md (§0, §4.6, §6), jmap.md (§4.10 to §4.13, §9, decisions), conventions.md (§8, §9), product.md (§9, §10), inspiration.md (§2.1, §2.8, §5.4, §7), cryptpad.md (§6), collab.md (§0, §1, §5, §8), e2ee.md (§1, §6, §7, §10, §13), cloud.md (Lambda table, R15 row, `usercontent_hostname`), ecosystem.md (the `rusqlite` `links` conflict and RUSTSEC-2026-0459), api.md and realtime.md (checked that they describe this report's decisions 6 and 12 as revised here; they do), and the tracking agent's harness results in `scratch-tracking/results/` (its report, tracking.md, was not yet written). offline.md had not appeared when this report was finished, so §3.6 and §11 follow collab.md and e2ee.md for merge rules.
