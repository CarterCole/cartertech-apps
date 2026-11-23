# Installed web apps, Web Locks and OPFS, and WebAuthn PRF: what the sealed web client can rely on

Follow-up research for "Kin" (working name), written 2026-11-22. Topic: critique.md §4.2 (`browser-platform-keys`).
It checks the browser behaviour behind four design choices: one icon per app or one suite app; whether WebAuthn PRF
re-entry can be the default unlock; the origin and RP ID layout; and whether user content needs its own registrable
domain.

## 0. How to read this

| Mark | Meaning |
|---|---|
| **[T]** | Tested in this session on this machine (iOS 27.0 Simulator with Safari 27.0, or headless Chrome 158). Evidence files are named |
| **[V]** | Verified today at the primary source named beside it (WebKit or Chromium source, bug tracker, Apple SDK header, vendor documentation) |
| **[V sibling]** | Verified by a sibling report in this folder, not re-read |
| **[S]** | Secondary source (vendor blog with its own measurements, community report, search summary); primary not found or not read |
| **[R]** | Recalled, not re-checked today |
| **[A]** | Assumption or design proposal of this report |

`$G` = `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-gap-2-browser-platform-keys`.
Raw logs are in `$G/results/` (`log.jsonl` holds every probe report the test pages sent), screenshots in `$G/shots/`,
downloads in `$G/dl/`, the test site in `$G/site/`, scripts in `$G/scripts/`.

**Deviations from the brief.** The brief named `scratch-platform/REPORT.md`; the workflow's rules allow writes only to
`scratch-gap-2-browser-platform-keys/` and this file, so the work is there. The iOS Simulator MCP tool asked the
owner for access and got no answer, so the simulator was driven by a small XCUITest "action runner" built with
`xcodegen` and `xcodebuild` into `$G/uitest/` plus `xcrun simctl`, on a **new simulator created for this work**
(`gap2-platform-test iPhone 18 Pro`, iOS 27.0, UDID `A66050C0-07FA-4B59-885D-EF7D0C7AA7A2`). Section 11 lists every
side effect outside the scratch folder.

### 0.1 Answers at a glance

| # | Question | Answer | Status |
|---|---|---|---|
| 1 | Do two Home Screen web apps of one origin (different manifest `id` and `scope`) share storage with each other and with Safari tabs on current iOS? | **No, nothing is shared.** Each installed app is its own container: localStorage, IndexedDB, OPFS, cookies (script-set and `HttpOnly`), Cache Storage, service-worker registrations and Web Locks are all separate, from each other and from Safari tabs. **Cookies are not copied at install on iOS** (macOS's Add to Dock copies them once). Every web clip gets its own `Storage/`, `Cookies/`, salt and ITP database on disk. Safari tabs share one partition among themselves | **Tested** (iOS 27.0 Simulator, Safari 27.0); macOS **documented**; physical iPhone **unverified** |
| 2 | Are installed web apps exempt from Safari's seven-day deletion, and what does `persist()` return? | The seven-day rule counts **Safari's** days of use; a Home Screen app keeps its own counter, and WebKit says it does not expect first-party data in such an app to be deleted. OPFS is covered by the rule like IndexedDB. **`persist()` returned `false` in a Safari tab and `true` in both installed apps**, and stayed `true` after a cold relaunch. Headless Chrome tab: `false` | Seven-day rule **documented** (not time-testable); `persist()` **tested** |
| 3 | What happens to a held Web Lock and an open OPFS sync access handle when the leader is backgrounded, frozen or discarded? | A **hidden or frozen leader keeps both**, and followers wait indefinitely. `steal: true` moves the lock but **not the file**: the new leader cannot open the database. A **discarded, crashed, killed or navigated-away** leader releases both, and a follower took over in 5 to 12 ms (iOS process kill), under 1 s (Chrome urgent discard), under 3 s (Chrome renderer crash). Chrome never freezes a page that holds a Web Lock but will discard it. On iOS devices WebKit suspends background tabs quickly, so a hidden leader that does not hand over blocks every other tab. **"Leadership follows visibility" works: a hidden leader yielded in about 1 ms and the visible tab led within 26 to 58 ms** | **Tested** (Chrome 158, iOS 27.0 Simulator); device suspension **documented** |
| 4 | Which authenticators support PRF today? | **Apple Passwords** (iCloud Keychain) on iOS 18+ and macOS 15+: yes, at create and get, two salts, also inside a Home Screen app (tested). **Google Password Manager** on Android and desktop Chrome: yes. **Windows Hello**: only on Windows 11 24H2/25H2 with the February 2026 update, with Chrome/Edge 147+ or Firefox 148+. **Android WebView**: no. **1Password**: yes in its browser extension, gaps elsewhere. **Bitwarden** as a passkey provider: partial and platform-dependent. **Security keys** (`hmac-secret`): Chrome, Edge, Firefox yes; Safari only from 26.4, with an open bug for Bio keys | Apple **tested**; Chrome plumbing **tested** (virtual authenticator); others **documented** or **secondary** per row in section 6 |
| 5 | Can a passkey made at `id.example.test` with RP ID `example.test` be used with PRF from `app.example.test`? Can opaque-origin documents call `navigator.credentials.get`? | **Yes**, with the **same PRF output** from `id.`, `app.`, the apex and any other subdomain, online or offline, in Chrome and Safari. **Opaque origins cannot**: sandboxed frames and `CSP: sandbox` documents are refused in both engines (for a top-level sandboxed caller Safari 27 raises an IPC message-check fault and the page reloads, instead of rejecting). **But `sandbox` with `allow-same-origin`, and any non-sandboxed same-site page, get the PRF output** | **Tested** (Chrome 158 with a virtual authenticator; Safari 27.0 in the Simulator with a real platform passkey) |

### 0.2 Decisions

| # | Decision | Recommendation | Strongest alternative, and why it loses | Confidence |
|---|---|---|---|---|
| P1 | One icon per app, or one installed suite app | **One installable suite app** ("Kin", one manifest `id`, one scope covering every module) as the only install offer in v1; modules are routes inside it; manifest `shortcuts` for Compose, New event and so on where supported | One manifest per app (`offline.md` D1). On iOS and iPadOS every icon is a separate container (tested): its own sign-in (no cookie copy), Kith device, replica, push subscription, quota, `persist()` grant and engine; cross-app features (attach from Files, contact completion) need the other app's data inside each container. It costs nothing on Chromium, where same-origin apps share storage, but Apple platforms decide | Medium-high |
| P2 | PRF as the default unlock | **PRF as the default re-entry and container-enrolment path** where the user's passkey returns PRF at registration; **device-bound key stays the default per-session unlock**; "unlock with passkey" (PRF every cold start) is an opt-in policy. Request `prf.eval` at create (Apple returned results at create, tested) and record per credential whether PRF works | PRF as the default per-session unlock: Windows Hello before February 2026, Android WebView, several credential managers and the Edge password manager give no PRF output; it adds a user-verification prompt to every cold start of every container; and the output reaches page script anyway | Medium |
| P3 | Origin and RP ID layout | **Keep C11/F5**: hub at `id.<domain>`, app at `<domain>` (or `app.<domain>`), `rp_id = <domain>` fixed before the first passkey. Add a rule: **every host under `<domain>` serves only Kin's own code**. Consider running the sign-in ceremony on the app origin and forwarding the assertion to the hub (Kith's `cfg.origins` is a list), which also removes the out-of-scope redirect from iOS standalone apps | RP ID `id.<domain>` plus Related Origin Requests listing the app origins: narrower exposure, but every ceremony needs `https://id.<domain>/.well-known/webauthn`; **offline it worked only while that file sat in Chrome's HTTP cache, and failed with `no-store`** (tested), so offline PRF unlock becomes cache-dependent; it also needs Chrome 128+, Safari 18+, Firefox 152+ | High (mechanism), medium (trade-off) |
| P4 | Does user content need its own registrable domain? | **Yes.** Serve mail frames, previews, attachments and third-party app frames from a separate registrable domain (for the hosted service, consider a Public Suffix List entry so tenants' content is not same-site with each other). Keep `Content-Security-Policy: sandbox` without `allow-same-origin` and `Content-Disposition: attachment` as a second layer; never delegate `publickey-credentials-get` to a frame | Same registrable domain with `CSP: sandbox` on every user-content response (C11 option b). It works only while every route, error page, redirect target and future preview carries the header; one miss gives a same-site page that can request an assertion and the PRF output behind an ordinary passkey prompt. A separate domain makes the browser's RP ID check refuse it (`SecurityError`, tested) | High |
| P5 | Engine leadership lifecycle | **Leadership follows visibility** (`client.md` §3.4 point 3), confirmed: on `visibilitychange` to hidden the leader closes the database (`pause_vfs()`), releases the lock; a visible page requests it. **Never use `steal`** with `opfs-sahpool`. Close the database on hide in installed apps too. Treat `InvalidStateError` (WebKit) and `NoModificationAllowedError` (Chrome) the same | Keep the leader until it unloads: a hidden Safari tab on a device is suspended with the lock and file handles held, so the visible tab waits until the hidden one is killed or closed | Medium-high |
| P6 | `persist()` | Call it at first launch in an installed app (granted on iOS, tested); show its result; in a Safari tab expect `false` (tested) and offer install; in Chrome rely on the engagement and install heuristics | Treat `persist()` as reliable everywhere: it returns `false` in Safari tabs and in a fresh Chrome profile | High |

---

## 1. What was run

| Item | Value |
|---|---|
| Host | macOS 27.2.1 (26B131), Xcode 27.2 (27B52), Node 25.1.0, Python 3.15.2, OpenSSL 4.1.0 |
| iOS | Simulator runtime iOS 27.0 (24A434), new device "gap2-platform-test iPhone 18 Pro"; MobileSafari 27.0 (8625.1.29.10.29); Home Screen web apps open in the `com.apple.webapp` app 8625.1.29.10.29 (XCUITest saw it in the foreground), with their web content hosted by `SafariViewService` **[T]** (`xcrun simctl listapps`, `ps`) |
| Chrome | Google Chrome 158.0.8127.37, `--headless=new`, throwaway profiles in `$G/results/chrome-prof-*` |
| TLS | Local CA and server certificate made with OpenSSL (`$G/certs/`); the CA was added to the test simulator only (`xcrun simctl keychain … add-root-cert`); Chrome got `--ignore-certificate-errors-spki-list=<server SPKI>` |
| Names | Chrome: `example.test`, `id.`, `app.`, `usercontent.` subdomains, `other.test`, `example-usercontent.test`, all mapped to 127.0.0.1:8443 with `--host-resolver-rules` (port 443 mapped too, so the related-origins fetch reached the server). Simulator: `localhost`, and `*.example.localhost` and `*.other.localhost`, which macOS resolves to loopback **[T]** (`dscacheutil`) |
| Server | `$G/scripts/server.py`: dual-stack HTTPS on 8443 serving `$G/site/`, `POST /log` into `$G/results/log.jsonl`, cookie set/echo endpoints, per-host `/.well-known/webauthn`, path prefixes that add `CSP: sandbox …`, and a plain-HTTP twin on 8080 for the UI runner's own log lines |
| Drivers | Chrome: raw CDP over WebSocket (`$G/scripts/cdp.mjs` and the `*-chrome*.mjs`, `ror-offline*.mjs`, `discard-*.mjs` scripts). iOS: `$G/scripts/drive.sh` runs `$G/uitest/UITests/DriverTests.swift`, which interprets actions such as `tapid:safari:MoreMenuButton`, `icon:PMail`, `tap:springboard:Use Passkey`; Face ID was enrolled and matched with `notifyutil` (`com.apple.BiometricKit.enrollmentChanged`, `com.apple.BiometricKit_Sim.pearl.match`) |
| Pages | `/probe/`, `/mail/`, `/calendar/` (storage probe; `/mail/` and `/calendar/` have manifests with `id` `/mail/` and `/calendar/`, non-overlapping scopes, `display: standalone`, their own icons and service workers); `/lock/node.html` and `/lock/yield.html` (Web Lock leader with an OPFS sync access handle in a dedicated worker, heartbeats to the log); `/webauthn/` (create/get with PRF), `/webauthn/frame.html`, `frames.html`, `sandbox-auto.html` (frame matrix) |

Not run: a physical iPhone, Mac Safari web apps (Add to Dock), Android, Windows, Firefox (not installed), iOS 26.x.

---

## 2. Question 1: Home Screen web apps and storage on iOS

### 2.1 Procedure **[T]**

1. Safari tab at `/probe/?run=r1`, then `/mail/?run=r1`, then `/calendar/?run=r1`: each wrote a marker into
   localStorage, IndexedDB, OPFS (sync access handle in a worker), a script cookie, an `HttpOnly` cookie set by the
   server, Cache Storage, and took a Web Lock it holds forever plus a shared test lock `probe:common` if free.
2. Share → View More → **Add to Home Screen** for `/mail/` ("PMail") and `/calendar/` ("PCal"). The sheet showed the
   manifest's `short_name`, the `start_url` and **"Open as Web App" switched on by default** (`$G/shots/02-a2hs-sheet.png`).
3. Safari tab `/probe/?run=r2`: post-install markers.
4. Launched PMail, then PCal, from the Home Screen; each read everything, then wrote its own markers.
5. Safari tab `/probe/?run=r3`; relaunched PMail (warm), then terminated `com.apple.webapp` and relaunched it (cold).

### 2.2 Results **[T]**

What each context saw before writing its own markers (`$G/results/ios-summary.json`, `log.jsonl`):

| Storage | Safari tabs (r2, r3) | PMail app (first launch) | PCal app (first launch, PMail running in background) | PMail warm and cold relaunch |
|---|---|---|---|---|
| localStorage | every tab's markers | **none** | **none** | only its own |
| IndexedDB | every tab's | **none** | **none** | only its own |
| OPFS | `tab_*` files | **empty** | **empty** | `app_mail_mark.txt` only |
| `document.cookie` | every tab's | **none** | **none** | only its own |
| Cookies the server received (incl. `HttpOnly`) | every tab's | **none, although set in Safari before install** | **none** | only its own |
| Cache Storage | every tab's | **none** | **none** | only its own |
| Service-worker registrations | `/mail/` and `/calendar/` | its own `/mail/` only | its own `/calendar/` only | its own |
| Web Locks held (`navigator.locks.query()`) | locks of all live tabs | **none**; took `probe:common` although Safari tabs held it | **none**; took `probe:common` although PMail held it | its own; empty after the cold start |
| `persist()` | `false` → `false` | `false` → **`true`** | `false` → **`true`** | `persisted()` still `true` |
| `estimate().quota` | 41,231,686,042 B | same | same | same |

On disk (`$G/results/ios-storage-layout.txt`): Safari's data lives under
`Containers/Data/Application/<Safari>/Library/WebKit/com.apple.mobilesafari/WebsiteData/`; each web clip has
`Library/WebClips/<UUID>.webclip/{Storage,Cookies,Info.plist,ApplicationManifest,icon.png}`, and its `Storage/` holds
its own `Default/<salted origin hash>/…/FileSystem`, `___IndexedDB`, `salt` and `observations.db` (the tracking-
prevention database). The same origin gets a different salted hash in each container. A page added without a
manifest (`/webauthn/`) still became a full-screen web app with its own container **[T]**.

Process view: the Home Screen apps ran in `SafariViewService` with their own `com.apple.WebKit.Networking` process,
separate from Safari's **[T]** (`ps` under the simulator's `launchd_sim`).

### 2.3 Documentation

- Mac web apps: "A web app functions independently of Safari. It shares no browsing history, cookies, website data,
  or settings with Safari." **[V sibling]** (Apple Support, "Use Safari web apps on Mac", `scratch-offline/txt/apple-webapps-mac.txt:25`).
- Safari 17: "When a user adds a website to their Dock, Safari will copy the website's cookies to the web app … Safari
  does not copy over any other kind of local storage." **[V]** (`$G/dl/webkit-safari17/page.txt:525`). On iOS 27 no
  cookie was copied **[T]**.
- Standalone web apps have "the same origin quota and overall quota as when it is opened in a browser app" **[V]**
  (WebKit, "Updates to Storage Policy", 2023-08-10, `$G/dl/webkit-storage-policy/page.txt:106`).
- Chromium: installed apps of one origin share that origin's storage with the browser profile **[V sibling]**
  (`offline.md` §1.3, web.dev).

### 2.4 What it means

- **Each installed Kin app on iOS and iPadOS is a separate browser as far as Kin is concerned**: separate sign-in
  (the session cookie set in Safari or in another app is absent), separate Kith device and key store, separate SQLite
  replica, push subscription, quota and `persist()` grant, and separate Web Lock namespace (so each runs its own
  engine, and none can coordinate with another). `offline.md` §1.2 and risk 1 assumed this and asked for a test; it
  holds, and is stricter than assumed because cookies are not copied.
- This is why P1 recommends one suite app. A user who installs Mail and Calendar as two icons would sign in twice,
  enrol two devices, grant notifications twice and hold two replicas; Calendar could not complete contacts unless
  contacts are also synced into its container.
- If the owner keeps one icon per app: make container enrolment one gesture (P2), scope each container's sync to its
  apps (`offline.md` §3.6 rule 2), and accept per-container sign-in.

---

## 3. Question 2: the seven-day rule and `persist()`

### 3.1 Documentation

- "ITP … deleting all of a website's script-writable storage after seven days of Safari use without user interaction
  on the site": IndexedDB, LocalStorage, media keys, SessionStorage, service-worker registrations and cache **[V]**
  (WebKit, "Full Third-Party Cookie Blocking and More", 2020-03-24, `$G/dl/webkit-itp-2020/page.txt:136-146`).
- Home Screen apps: "Web applications added to the home screen are not part of Safari and thus have their own counter
  of days of use. Their days of use will match actual use of the web application which resets the timer. We do not
  expect the first-party in such a web application to have its website data deleted." **[V]** (same post, line 150).
  The per-clip `observations.db` seen in 2.2 is consistent with a separate counter **[T]**.
- OPFS is included: a WebKit engineer answered "The ITP policy applies to all script writable storage types (when ITP
  is enabled)" on the question of OPFS **[V]** (WebKit bug 276998, 2024-11-29).
- Persistent mode: "WebKit currently grants a request based on heuristics like whether the website is opened as a Home
  Screen Web App"; an origin "might be excluded from eviction if it has active page at the time of eviction, or its
  storage is in persistent mode" **[V]** (`$G/dl/webkit-storage-policy/page.txt:114,129`). The post does not say that
  persistent mode exempts an origin from the seven-day rule; nothing found says it does **[V]**.
- Reports that `persist()` always returns `false` in Safari 17 and in Mac Dock web apps are open **[V]** (WebKit bug
  271401, status NEW). Mac Dock apps were not tested here.

### 3.2 Tested

`persist()` in a Safari 27 tab: `false` (three times). In both installed apps: `true`, and `persisted()` stayed `true`
after a cold relaunch **[T]**. Chrome 158 headless, fresh profile: `persisted()` `false`, `persist()` `false` **[T]**
(`$G/results/chrome-webauthn.json`).

The seven-day deletion itself was not tested: the simulator uses the host clock, which this work must not change.

### 3.3 What it means

- In a Safari tab, Kin's replica, its non-extractable device keys and any unsynced work can vanish after seven days of
  Safari use without a visit. Installed apps are effectively exempt and get persistent storage. The client should
  say so in a tab ("Install Kin to keep your offline copy", `offline.md` §3.2 rule 3) and never leave work only local.
- Because the per-browser device key dies with the storage, re-entry must be cheap and must not depend on that
  storage: P2.

---

## 4. Question 3: Web Locks and OPFS sync access handles across background, freeze and discard

### 4.1 Chrome 158 **[T]** (`$G/results/chrome-locks.json`, `chrome-locks2.json`, `chrome-discard-detached.json`)

Two tabs on one origin; the leader holds `navigator.locks.request("engine:…")` and its dedicated worker holds a
`createSyncAccessHandle()` on the database file; the follower waits on the same lock and probes the file every 2 s.

| Scenario | Leader | Follower |
|---|---|---|
| Both alive | lock held, handle open | lock pending; opening the file fails `NoModificationAllowedError` |
| Leader frozen (`Page.setWebLifecycleState frozen`, the state Chrome's freezing produces) for 10 s | stops running; lock and handle stay held | still pending |
| Follower calls `request(…, {steal: true})` while the leader is frozen | — | **gets the lock, cannot open the file** (`NoModificationAllowedError: … another open Access Handle`) |
| Leader unfrozen | still believes it leads (its callback never learns, only the request promise rejects) and keeps the file | two "leaders", only one can write |
| Urgent discard of the leader tab (chrome://discards; DevTools detached first, because a DevTools-attached tab is not discardable) | tab unloaded, "discarded (urgent)" | **lock granted and file opened within 1 s** |
| Leader renderer crash (`Page.crash`) | gone | lock and file within 3 s |
| Leader navigates to another page in the same tab | unloaded | the next page got the lock at once |
| Leader page enters the back/forward cache (cacheable pages) while a follower waits | evicted | follower leads; going back reloads the page with `notRestoredReasons` = `weblocks-contention` |

Chromium source and UI **[V]**: the freezing policy adds `CannotFreezeReason::kHoldingWebLock` whenever
`page_node->IsHoldingWebLock()` is true (`components/performance_manager/freezing/freezing_policy.cc`,
`OnPageIsHoldingWebLockChanged`), and chrome://discards listed the lock holder as not freezable: "recently visible,
holding Web Lock, most recently used". Discard eligibility has no lock-related reason
(`chrome/browser/performance_manager/policies/cannot_discard_reason.h`: visible, recently visible, audible,
notifications, form interactions, user edits, DevTools, **web app window** and others). On desktop, pages in an
installed app window are marked protected ("Do not discard Desktop PWA windows. Preserve native-app experience."),
so they are skipped unless Chrome is discarding protected pages under memory pressure
(`discard_eligibility_policy.cc:318-330`, `page_discarding_helper.cc:174-182`). Chrome's Energy Saver
freezing (Chrome 133+) exempts a group that holds "a Web Lock or an IndexedDB connection that blocks operations outside
the group" **[V]** (`$G/dl/chrome-freezing-energy-saver/page.txt`).

### 4.2 iOS Safari 27 (Simulator) **[T]** (`$G/results/ios-summary.json`, `locks_s1`, `yield`)

| Scenario | Result |
|---|---|
| Leader tab A, then follower tab B opened in front | A got `visibilitychange: hidden` and **kept running and heartbeating for over 60 s** in the simulator; B's lock stayed pending and opening the file failed with **`InvalidStateError`** (WebKit's name, where Chrome says `NoModificationAllowedError`) |
| Safari sent to the Home Screen for 75 s | the leader kept running at a 3 s timer cadence; no process entered a stopped state. **The simulator did not suspend Safari's web processes** |
| Killing the leader's WebContent process (`kill -9`, the effect of a jetsam kill or tab discard; the process was identified with `lsof` on the OPFS file, after a first kill by process age hit the visible follower, which Safari reloaded and which then waited again) | follower: **lock 5 ms and file 10 ms after the kill** |
| Leader navigates in the same tab | `pagehide` with `persisted: false`; the next page got the lock in 8 ms |
| Yield on hidden (`/lock/yield.html`): leader closes the handle and releases the lock on hide; visible page requests | A yielded in under 1 ms when B opened; **B led 26 ms after loading**; switching back, B yielded in 1 ms and **A led 58 ms after becoming visible**; every file open succeeded on the first try |
| Installed app terminated and relaunched | no locks left over; the new page took them at once |

### 4.3 Documented device behaviour

- WebKit suspends background tabs' processes on iOS "as soon as the process has finished the critical work and we drop
  the background/foreground process assertion" **[V]** (WebKit bug 265064, fixed 2024-01); "When a page is backgrounded
  we try to suspend its process if possible" **[V]** (bug 252415). Suspension has broken IndexedDB transactions for years
  **[V]** (bug 202705, still NEW).
- Web Locks are kept by the UI process's registry and released when the holding web process exits
  (`WebLockRegistryProxy::processDidExit` → `clientsAreGoingAway`) **[V]** (WebKit `Source/WebKit/UIProcess/WebLockRegistryProxy.cpp`, main).
  A suspended process has not exited, so its locks stay held: the simulator result, plus suspension on devices.
- Older WebKit bugs where locks survived reloads (239614, 283528) are fixed **[V]**.

### 4.4 What it means

- The `client.md` §3.4 design holds with two amendments: **yield on hidden is required, not an optimisation** (on an
  iPhone, a hidden leader that keeps the lock is suspended with it, and the visible tab waits until iOS kills the
  hidden one or the user closes it), and **`steal` must never be used**: it splits leadership without freeing the file.
- Close the database (checkpoint, `pause_vfs()`, close handles) on every hide, including in installed apps where no
  other context competes: it keeps a suspended process from holding open files and avoids the transaction-abort class
  of bug 202705. Reopening measured 6 to 10 ms in `client.md` §1.6.
- Chrome needs no special handling beyond that: it does not freeze a lock holder, and a discard releases everything.
- If a visible page cannot get the lock within a few seconds, show "Kin is open in another tab" with a way to switch,
  rather than stealing.

---

## 5. Question 5: RP ID across subdomains, PRF output, and sandboxed callers

### 5.1 Chrome 158 **[T]** (`$G/results/chrome-webauthn.json`, `chrome-webauthn2.json`)

Virtual CTAP 2.1 platform authenticator with `hasPrf`, resident keys and user verification.

| Caller | RP ID | Result |
|---|---|---|
| `https://id.example.test` create | `example.test` | OK; `prf.enabled: true` and a result already at create |
| `https://id.example.test`, `https://app.example.test`, `https://example.test`, `https://usercontent.example.test` get, two salts | `example.test` | **OK everywhere; identical `first` and `second` outputs** |
| `https://other.test` and `https://example-usercontent.test` get | `example.test` | `SecurityError` ("not a registrable domain suffix … attempt to fetch the .well-known/webauthn resource … failed") |
| Same-origin frame, no sandbox | `example.test` | OK, same PRF |
| `sandbox="allow-scripts"` frame; frame whose document has `CSP: sandbox allow-scripts` | `example.test` | `NotAllowedError` (permission policy) |
| The same two, with `allow="publickey-credentials-get *"` | `example.test` | `NotAllowedError`: "The current origin is an opaque origin and hence not allowed to access 'PublicKeyCredential' objects." |
| `sandbox="allow-scripts allow-same-origin"`; document with `CSP: sandbox allow-scripts allow-same-origin` (frame or top level) | `example.test` | **OK, same PRF** |
| Top-level document with `CSP: sandbox allow-scripts` or `… allow-popups allow-forms` | `example.test` | `NotAllowedError` (opaque origin) |
| Cross-origin same-site frame `usercontent.example.test` | `example.test` | without `allow`: `NotAllowedError`; **with `allow`: OK, same PRF** |
| Cross-site frame `example-usercontent.test` with `allow` | `example.test` | `SecurityError` |
| Credential with RP ID `id.example.test`; get at `app.example.test` | `id.example.test` | no well-known file: `SecurityError`; file listing `https://app.example.test`: **OK**; at `usercontent.example.test` (not listed): `SecurityError` ("fetching … was successful, but no listed origin matched") |
| Page at `app.example.test` already loaded, then the server stopped (nothing on `*.example.test` answers) (`$G/results/chrome-ror-offline*.json`) | `example.test` | **OK offline** |
| | `id.example.test` via related origins | **OK offline when the well-known was served `max-age=3600`; `SecurityError` offline when served `no-store`** |

`getClientCapabilities()` in Chrome 158 reports `extension:prf: true`, `relatedOrigins: true`, `hybridTransport: true` **[T]**.

### 5.2 Safari 27 in the iOS 27.0 Simulator, real platform passkeys **[T]**

Face ID enrolled and matched through `notifyutil`; the sheet read "Save a passkey? … will be saved in 'Passwords'"
(`$G/shots/05-wa-create.png`). No Apple Account was signed in; the passkeys stayed in the simulator.

| Caller | RP ID | Result |
|---|---|---|
| `https://localhost:8443` create | `localhost` | OK, `attachment: platform`, transports `internal, hybrid`, **PRF result at create** |
| same, get; get with two salts | `localhost` | OK; `first` equal to the create-time value; `second` returned |
| **Installed web app** ("WebAuthn probe", own container) get | `localhost` | **OK, same `first` as in the Safari tab**: passkeys and their PRF secret are shared across containers even though storage is not |
| `https://id.example.localhost:8443` create | `example.localhost` | OK, PRF at create |
| `https://app.example.localhost:8443` get (sheet: "Sign in to 'example.localhost'") | `example.localhost` | **OK, same PRF output** |
| Frame matrix in `app.example.localhost` (each frame tapped first: WebKit refuses unfocused documents with "The document is not focused.") | `example.localhost` | same-origin frame: OK, same PRF; `sandbox=allow-scripts`: `NotAllowedError` "The origin of the document is not the same as its ancestors."; `sandbox=allow-scripts allow-same-origin`: **OK, same PRF**; CSP-sandboxed frame document: `NotAllowedError`; same-site cross-origin frame without `allow`: `NotAllowedError`; **with `allow`: OK, same PRF** |
| Top-level `CSP: sandbox allow-scripts allow-same-origin` | `example.localhost` | **OK, same PRF** |
| Top-level `https://usercontent.example.localhost:8443` | `example.localhost` | **OK, same PRF** |
| Top-level `https://app.other.localhost:8443` | `example.localhost` | `SecurityError` "The origin of the document is not authorized for the provided RP ID." |
| Top-level `CSP: sandbox allow-scripts` (3 attempts) | `example.localhost` | **the call never settles: Safari's UI process records a WebKit `EXC_GUARD` user fault in `WebAuthenticatorCoordinatorProxy::getAssertion` (an IPC message check), and the page comes back in its initial state, consistent with its web process being terminated and the tab reloaded** (`$G/results/fault-reports/safari-opaque-origin-getAssertion-fault.txt`) |

`getClientCapabilities()` in Safari 27 reports `extension:prf: true`, `relatedOrigins: true`, `hybridTransport: true`,
`userVerifyingPlatformAuthenticator: true`, while `isUserVerifyingPlatformAuthenticatorAvailable()` returned `false`
in the simulator even with Face ID enrolled **[T]** (a simulator quirk or an inconsistency; do not gate on it).

Related origin requests were not tested in Safari (they need the well-known file on port 443, which is taken on this
machine); Safari 18 added them **[V]** (`$G/dl/webkit-safari18/page.txt:421`); passkeys.dev (updated 2026-09-21) lists
Chrome/Edge 128+, Safari on iOS 18+ and macOS 15+, Firefox 152+ **[V]** (`$G/dl/passkeys-dev-support/page.html`).

### 5.3 What it means

- **F5 and C11 are confirmed in both engines**: with `rp_id = <domain>` the app origin runs the PRF ceremony with the
  hub's passkey and gets the same 32-byte outputs as the hub would, offline included. No related-origins file is needed.
- **Every non-opaque page under `<domain>` has the same power.** A user-content page, a misconfigured sandbox
  (`allow-same-origin`), or a frame given `publickey-credentials-get` can show an ordinary passkey prompt for
  `<domain>` and read the PRF output, which is the root of Kin's re-entry key. This is the case for P3's rule and P4.
- Opaque origins are refused by both engines, so `CSP: sandbox` (without `allow-same-origin`) is a real second layer.
  Safari's handling of a top-level opaque caller is a message-check fault and a reload rather than a clean rejection; harmless for
  Kin, but evidence that this path is rarely exercised.
- With related origins instead (RP ID `id.<domain>`), the passkey would be out of reach of same-site user content
  (tested), but offline unlock would depend on HTTP-cache state (tested). If ROR is ever used, for custom tenant
  domains, serve `/.well-known/webauthn` with a long `max-age`, warn that offline PRF may fail, and keep the device-
  bound unlock as the offline path.

---

## 6. Question 4: PRF support by authenticator, November 2026

"Create" means `prf` results (or `enabled`) at `navigator.credentials.create()`; "get" means results at
`navigator.credentials.get()`. A client capability flag (`getClientCapabilities()` `extension:prf`) describes the
browser, not the authenticator: Corbado saw Chrome report `true` with credential managers that then returned no PRF
**[S]**. Decide per credential from the registration result and a test get.

| Authenticator or provider | Client | Create | Get | Status and source |
|---|---|---|---|---|
| **Apple Passwords (iCloud Keychain)** | Safari on iOS/iPadOS 18+, macOS 15+ | yes | yes, two salts | **[T]** Safari 27, iOS 27.0 Simulator, in a tab and in a Home Screen app; **[V]** WebKit Safari 18.0 notes ("adds support for the WebAuthn prf extension"); Apple SDK: `ASAuthorizationPlatformPublicKeyCredentialAssertionRequest.prf`, `API_AVAILABLE(macos(15.0), ios(18.0))` (iPhoneOS 27.2 SDK headers). MDN BCD 8.1.10 lists Safari `get` as unsupported, with `impl_url` WebKit bug 259934 (security keys) **[V]**: wrong for platform passkeys |
| Apple Passwords | Chrome on macOS | yes | yes | **[S]** Corbado: Chrome 132+; Yubico (mid-2025): macOS 15 Chrome yes |
| Apple Passwords | Chrome, Firefox, Edge on iOS (WebKit) | as Safari | as Safari | **[S]** Corbado; same engine **[R]** |
| Apple Passwords over hybrid (phone as authenticator for another device) | any | yes from iOS 18.4 | yes from iOS 18.4 | **[S]** Corbado: data-loss bugs as a hybrid source in iOS 18.0-18.3. Not tested |
| **Google Password Manager** | Chrome on Android | yes | yes | **[S]** Corbado ("all passkeys stored in GPM have PRF support"); **[V]** Yubico table (mid-2025): Android Chrome platform yes. No Google document found that states it |
| Google Password Manager | Chrome desktop | yes | yes | **[S]** Corbado, tested on macOS with Chrome 151 |
| Chrome's local "profile authenticator" | Chrome desktop | no | no | **[S]** Corbado |
| **Windows Hello** | Chrome/Edge 116-146 | no | no before Feb 2026; get only after | **[V]** Yubico (mid-2025): "Windows Hello lacks hmac-secret"; **[S]** Corbado and Bitwarden community: KB5077181 (2026-02-10) added it on 24H2/25H2 |
| Windows Hello (24H2/25H2, Feb 2026 update) | Chrome/Edge 147+, Firefox 148+ | yes | yes | **[S]** Corbado. Microsoft's passkey documentation does not mention PRF **[V]** (`$G/dl/ms-passkeys-windows/`); `webauthn.h` carries `hmac-secret`/PRF salt structures but no statement about Windows Hello **[V]** (`$G/dl/ms-webauthn-h/webauthn.h`) |
| Windows 10 | any | no | no | **[S]** Corbado |
| Microsoft Password Manager (Edge's built-in) | Edge 151 | yes | **no** (`NotAllowedError`) | **[S]** Corbado |
| **Android WebView** | `android.webkit.WebView` with Credential Manager | no | no | **[V]** BCD 8.1.10: `webview_android` false for create and get; Android's WebView passkey guide does not mention PRF **[S]** search summary |
| **1Password** | browser extension | yes | yes | **[S]** Corbado (macOS, Chrome 150, identical values); **[V]** 1Password blog (2024-07-18): PRF in the Android and browser-extension betas, iOS 18 "to follow"; **[S]** 2026 forum reports: macOS AutoFill path returned no PRF, extension create response not spec-compliant |
| **Bitwarden** as a passkey provider | various | partial | partial | **[S]** Corbado: none on macOS Chrome 151, 100% Linux Firefox, 29% Android, 0% iOS Safari. Bitwarden uses PRF as a relying party for its own vault in Chromium browsers **[V]** (contributing.bitwarden.com, PRF deep dive) |
| Dashlane, NordPass | Chrome | no | no | **[S]** Corbado |
| Proton Pass, Keeper, Enpass, KeePassDX | Chrome / Android | yes | yes | **[S]** Corbado |
| Samsung Pass | Chrome on Galaxy | no | yes | **[S]** Corbado |
| Third-party providers on iOS | iOS 18+ provider extension API | API exists | API exists | **[V]** Apple SDK: `ASPasskeyAssertionCredentialExtensionInput/Output.prf`, `@available(iOS 18.0, macOS 15.0)` (Swift interface). Whether a vendor implements it is per vendor |
| **Security keys with `hmac-secret`** | Chrome, Edge, Firefox desktop | yes (CTAP 2.2 keys); older keys enable at create and evaluate at get | yes | **[V]** Yubico guide; BCD: Chrome 116, Firefox 139 |
| Security keys | Chrome on Android | USB yes, NFC no | | **[V]** Yubico (mid-2025) |
| Security keys | Safari on macOS and iOS | from 26.4 | from 26.4 | **[V]** Apple SDK: `ASAuthorizationSecurityKeyPublicKeyCredential…prf` `API_AVAILABLE(macos(26.4), ios(26.4))`; WebKit bug 259934 ("Implement PRF extension + hmac-secret") fixed 2025-11-21; bug 311099 (encrypted output returned) fixed in STP 241; **bug 314934 (YubiKey Bio returns null PRF) open**. Before 26.4: no (Yubico) |
| Firefox | desktop | 139 | 139 | **[V]** BCD; Android: create 149, get "no" in BCD, while Mozilla bug 1958716 is fixed for 149 **[S]** |
| Chrome's own plumbing | Chrome 158 desktop | yes | yes | **[T]** virtual authenticator with `hasPrf` (tests the browser, not a real authenticator) |

What it means:

- The big three platform providers (Apple, Google, and Windows Hello after its 2026 update) cover most users with
  current software; Android WebView users, older Windows builds and several credential managers get nothing. PRF can be
  the **default re-entry path for users whose passkey supports it** (P2), detected at registration, never the only
  path. The client must also survive `prf.enabled: true` followed by a missing result (Corbado's Bitwarden case).
- Apple and GPM return PRF results at create **[T Apple; S GPM]**, so enrolment can wrap the device key in the same
  ceremony that registers the passkey.
- A synced passkey gives the same output in every container on an iPhone **[T]** (Safari tab and Home Screen app),
  which is what makes per-container re-enrolment one gesture.

---

## 7. What the answers mean for the four design questions

### 7.1 One icon per app against one installed suite app

Recommendation P1: one suite app. The decisive fact is section 2: on iOS 27 two apps from one origin share nothing,
not even the session cookie. Notifications, badges and share targets then all belong to "Kin", as in Outlook and
Fastmail. Per-app manifests remain possible later on Chromium, where they would share the suite's storage; on Apple
platforms they would create new containers, so they should not be added there without the per-container costs being
accepted. This reverses `offline.md` D1's recommendation and answers its owner question 1 with evidence; the owner
decides.

If one suite app is chosen, its manifest `scope` must contain every module path, and its `id` must never change
(`offline.md` §1.1). The launcher-at-`/home/` rule of `offline.md` §1.3 becomes the suite's start page.

### 7.2 Whether PRF re-entry can be the default unlock

Recommendation P2: PRF is the default **re-entry and enrolment** path where available; the per-session default stays
device-bound. Concretely:

1. At passkey registration (on the hub or, with P3's variant, on the app origin), request `prf: {eval: {first:
   SHA-256("kin xkey v1")}}` and record per credential whether a result came back (Apple, GPM: at create; older security
   keys: only at get).
2. Derive a wrapping key from the PRF output with HKDF and store, server-side, a **PRF-wrapped re-entry private key**
   whose public half the account ring is sealed to; this is Bitwarden's published pattern (a PRF-encrypted private key
   per passkey and the vault key encrypted to the public key, so key rotation does not need every passkey present)
   **[V]** (contributing.bitwarden.com). It refines `offline.md` D7's "PRF-wrapped copy of the device key" **[A]**.
3. A new container or a container whose storage was deleted: one passkey gesture yields the PRF output, unwraps the
   re-entry key, opens the ring, and enrols a fresh non-extractable device key for this container.
4. Fallbacks, always offered: approval from another device, the recovery kit (`e2ee.md` §4.7).
5. Optional policy "unlock with passkey every session" (tier 1) for organisations that want a gesture at cold start.

### 7.3 The origin and RP ID layout

Recommendation P3: C11/F5 stands, now tested in both engines: hub `id.<domain>`, app `<domain>`, `rp_id = <domain>`,
set before the first passkey. Rules that follow from section 5:

- Nothing under `<domain>` may run code Kin did not ship: no user content, no third-party app frames, no marketing site
  run by someone else, no tenant-authored scripts in the hosted service's tenant subdomains (branding is data).
- Because the app origin can run the ceremony itself, Kith can accept assertions whose `clientDataJSON.origin` is the
  app origin (its `cfg.origins` is already a list, `critique.md` F5). Doing sign-in on the app origin avoids sending a
  standalone iOS app out of scope to `id.<domain>` (`offline.md` risk 8), a Kith change worth asking for **[A]**.
- Custom tenant domains for webmail stay later (C11a); if they come, related origins need a cacheable well-known file
  and do not guarantee offline PRF.

### 7.4 Whether user content needs its own registrable domain

Recommendation P4: yes. Same-site user content can do everything Kin's own origin can do with the passkey, PRF output
included, in Chrome and Safari; only opaque origins are refused. A separate registrable domain turns that into a
`SecurityError` that no header mistake can undo. Keep the sandbox header and attachment disposition as defence in
depth; for a self-hosted single-domain deployment that cannot add a second domain, the header becomes the only line,
and the admin console should test it the way CryptPad's self-check does (`client.md` §8.8).

---

## 8. Corrections to sibling reports

| Report | Says | Correction | Evidence |
|---|---|---|---|
| `offline.md` §1.2, §11.1 risk 1, §11.4 | Whether two same-origin Home Screen apps share a container is unverified | Verified: separate containers; also separate from Safari; **no cookie copy at install on iOS** | **[T]** §2 |
| `offline.md` §3.2 table | Home Screen apps outside the seven-day rule **[S]**; `persist()` "likely granted" | WebKit documents a separate day counter **[V]**; `persist()` granted **[T]**; Safari tab `false` **[T]** | §3 |
| `offline.md` D1, owner question 1 | One icon per app recommended | Evidence favours one suite app on Apple platforms (P1) | §2, §7.1 |
| `e2ee.md` §10.4, `client.md` §8.8 | PRF at `get`: MDN lists Safari as unsupported | Safari returns PRF at get for platform passkeys (tested in Safari 27); the BCD row reflects security keys, whose PRF arrived in Safari 26.4 | **[T]** §5.2; **[V]** Apple SDK, WebKit bug 259934 |
| `e2ee.md` K11, `client.md` §8.8 | The ceremony needs related origins or a Kin-origin vault passkey | As F5: not with `rp_id = <domain>`; tested in both engines. Related origins also make offline PRF cache-dependent | **[T]** §5 |
| `client.md` §3.4 and §16.3 | Verify freezing, discarding and iOS behaviour of a lock-holding leader in a spike | Done (section 4): yield on hidden is required; never `steal`; Chrome never freezes lock holders; WebKit error name is `InvalidStateError` | **[T]**, **[V]** |
| `critique.md` C11 (b) | Same-domain user content is acceptable if every response carries `CSP: sandbox` and `Content-Disposition: attachment` | Holds as a mechanism in both engines, but `allow-same-origin` or one unsandboxed route exposes the PRF output; prefer a separate registrable domain (P4) | **[T]** §5 |
| `offline.md` §11.1 risk 7 | Windows Hello PRF unverified | Still not in Microsoft's documentation; measured by others since the February 2026 update **[S]** | §6 |

---

## 9. Risks

1. **Simulator, not device.** Storage partitioning and PRF were tested in the iOS 27.0 Simulator. The simulator did not
   suspend background processes, so device suspension is documented, not observed. Passkeys in the simulator were
   local (no Apple Account); on devices they sync through iCloud Keychain, which should give the same PRF output on every
   device (Corbado's matrix treats it so **[S]**), untested here.
2. **PRF output reaches page script.** Any script running in a page under `<domain>` that the user approves a passkey
   prompt for can read the re-entry secret. That makes P3's "first-party code only" rule and the shell's CSP and Trusted
   Types (`client.md` §8.6) load-bearing for re-entry, not only for the session.
3. **Provider fragmentation.** Credential managers differ per platform and per operation (Corbado's table **[S]**);
   users with Bitwarden on iOS or the Edge password manager get no PRF and fall back to device approval or the kit.
4. **Windows Hello claims rest on secondary sources.** Do not promise PRF on Windows until tested on a real machine.
5. **iOS sign-in inside a standalone app** (out-of-scope navigation to the hub) remains untested; P3's variant avoids it.
6. **WebKit's top-level opaque-origin fault** shows this code path is little exercised; behaviour may change between
   releases. It does not affect Kin if user content is on another registrable domain.

## 10. Questions for the owner, and what needs more research

Owner questions:

1. One installed suite app ("Kin") instead of one icon per app, given that each iOS icon is a separate container (P1)?
2. PRF as the default re-entry path, with "stay unlocked on this device" as the default per-session unlock (P2)?
3. A separate registrable domain for user content in every deployment that can have one, and a Public Suffix List entry
   for the hosted service's user-content domain (P4)?
4. Ask Kith to accept passkey assertions made on the app origin (P3 variant), so sign-in never leaves an installed app?

Needs more research:

- The same storage, lock and PRF tests on a physical iPhone (iOS 27) and on Mac Safari Dock apps (and `persist()` there,
  WebKit bug 271401).
- Out-of-scope navigation from a standalone iOS app to `id.<domain>`: which data store it uses and whether it returns.
- Windows 11 (February 2026 update or later) with Chrome, Edge and Firefox; Android Chrome with GPM; Android WebView.
- Firefox for every test here (not installed on this machine); Safari's related-origin requests with a server on 443.
- Whether Chrome's Android tab freezing applies the same `kHoldingWebLock` exemption (the policy lives in shared code
  **[V]**, Android behaviour untested).

---

## 11. Files, side effects and clean-up

Created outside the scratch folder (all reversible, none on the owner's own devices or profiles):

- Simulator device `gap2-platform-test iPhone 18 Pro` (UDID `A66050C0-07FA-4B59-885D-EF7D0C7AA7A2`) with the test CA in its
  trust store, simulated Face ID enrolled, three Home Screen web apps, three local passkeys and the UI-test runner app.
  It is shut down and left in place for re-checks; remove it with `xcrun simctl delete A66050C0-07FA-4B59-885D-EF7D0C7AA7A2`.
- Three simulated-crash reports written by macOS for the simulator's MobileSafari during the opaque-origin test
  (`~/Library/Logs/DiagnosticReports/ExcUserFault_MobileSafari-2026-11-22-163512.ips`, `-163736.ips`, `-163816.ips`).
- Local ports 8443 and 8080 were used by the test server while it ran; it is stopped.

Evidence in `$G`:

| Path | Content |
|---|---|
| `results/log.jsonl` | Every report from the test pages (probes, lock heartbeats, WebAuthn results, UI-runner lines) |
| `results/ios-summary.json`, `results/ios-storage-layout.txt` | Section 2 and 4.2 data; per-container storage on disk |
| `results/chrome-webauthn.json`, `chrome-webauthn2.json`, `chrome-ror-offline.json`, `chrome-ror-offline-nostore.json` | Section 5.1 |
| `results/chrome-locks.json`, `chrome-locks2.json`, `chrome-discard-reasons.json`, `chrome-discard-detached.json`, `chrome-yield.json` | Section 4.1 |
| `results/fault-reports/safari-opaque-origin-getAssertion-fault.txt` | Excerpt of the Safari fault |
| `shots/01-…14-*.png` | Simulator screenshots (Safari probe, Add to Home Screen sheet, both apps, passkey sheets, frame matrix) |
| `site/`, `scripts/`, `uitest/` | Test pages, server, CDP drivers, UI-test runner (rebuild: `xcodegen generate` then `xcodebuild build-for-testing`) |
| `dl/` | Downloaded sources: WebKit posts (storage policy, ITP 2020, Safari 17, Safari 18), WebKit bugs (259934, 311099, 314934, 265064, 252415, 202705, 239614, 283528, 276998, 271401, 262495, 266559, 280099, 299531), WebKit source (`WebLockRegistryProxy.cpp`, `WebAuthenticatorCoordinatorProxy.cpp`), Chromium source (freezing policy, cannot-freeze and cannot-discard reasons, discard eligibility), Chrome's Energy Saver freezing post, passkeys.dev device support, Yubico PRF pages, Corbado PRF article, 1Password and Bitwarden pages, Google passkey environments page, Microsoft passkey page and `webauthn.h` |

## 12. Sources

Primary, read today **[V]**:

- WebKit: "Updates to Storage Policy" (webkit.org/blog/14403, 2023-08-10); "Full Third-Party Cookie Blocking and More"
  (webkit.org/blog/10218, 2020-03-24); "WebKit Features in Safari 17.0" (blog/14445); "WebKit Features in Safari 18.0"
  (blog/15865); bugs.webkit.org 259934, 311099, 314934, 265064, 252415, 202705, 239614, 283528, 276998, 271401, 262495;
  `Source/WebKit/UIProcess/WebLockRegistryProxy.cpp` and
  `Source/WebKit/UIProcess/WebAuthentication/WebAuthenticatorCoordinatorProxy.cpp` (GitHub WebKit/WebKit main).
- Chromium (chromium.googlesource.com, main): `components/performance_manager/public/freezing/cannot_freeze_reason.h`,
  `components/performance_manager/freezing/cannot_freeze_reason.cc`, `components/performance_manager/freezing/freezing_policy.cc`,
  `chrome/browser/performance_manager/policies/cannot_discard_reason.h`, `page_discarding_helper.cc`,
  `discard_eligibility_policy.cc`; developer.chrome.com "Freezing on Energy Saver" (2025-01-20).
- Apple: iPhoneOS 27.2 SDK, `AuthenticationServices.framework` headers and Swift interface (PRF availability for
  platform, security-key and provider-extension APIs); Apple Support "Use Safari web apps on Mac" (via `offline.md`).
- MDN browser-compat-data 8.1.10: `prf` at `get` for Safari and Safari on iOS is `version_added: false` with
  `impl_url` `https://webkit.org/b/259934` (the security-key bug); Firefox for Android `get` points at Mozilla bug
  1958716, which is fixed for 149. Both entries look stale against the tests and bugs above.
- passkeys.dev Device Support (updated 2026-09-21); Yubico "PRF Extension" and "A Developer's Guide to Deriving Keys with
  WebAuthn PRF" (compatibility table "as of mid-2025"); 1Password blog "encrypt data saved passkeys" (2024-07-18);
  Bitwarden contributing docs, PRF deep dive; Microsoft Learn "Support for passkeys in Windows";
  `microsoft/webauthn` `webauthn.h` (API version 9, 2025-09-11); MDN browser-compat-data 8.1.10 (via
  `scratch-offline/dl/bcd/data.json`).

Secondary **[S]**: Corbado, "Passkeys & WebAuthn PRF for End-to-End Encryption" (updated 2026-09-29, measurements as of
August 2026); Bitwarden community thread "Encryption (PRF) via Windows Hello passkey"; 1Password community threads;
web search summaries noted in the text.

Sibling reports used: `requirements.md`, `offline.md` (D1, D7, §1-3, §11), `e2ee.md` (§10.3-10.5, §16 K11),
`client.md` (§1.6, §3.3-3.9, §8.5-8.8, §16), `critique.md` (C11, F5, §4.2).
