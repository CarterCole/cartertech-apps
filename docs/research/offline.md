# App manifests, offline use, and resolving differences once back online

Research report for "Kin" (working name), written 2026-11-22. Topic: the owner's message 9, "we also want
like app mainfests and offline support that can sync and resolve diff once back online" (R15, R16), read
together with sealed-by-default storage (R14), realtime documents (R13), version history (R17), fan-out and
SSE (R18, R20) and hosting modes (R21).

## 0. How to read this

| Mark | Meaning |
|---|---|
| **[V]** | Verified in this session by reading the primary source named beside it (a file downloaded into `scratch-offline/dl/`, a local RFC or draft, or a URL fetched today) |
| **[V sibling]** | Verified by a sibling report in this folder (named), not re-read by me. I re-read only the ones a decision rests on |
| **[M sibling]** | Measured by a sibling report (`client.md` or `collab.md`) on this machine today |
| **[S]** | Seen in a search result or a secondary write-up today, primary source not read |
| **[R]** | Recalled from training data, not re-checked today. Treat as a lead |
| **[A]** | An assumption or a design proposal of this report |
| **[E]** | An estimate: arithmetic from stated inputs, not a measurement |

Paths: `$O` = `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-offline`
(downloads in `$O/dl`, helper scripts in `$O/scripts`); `rfc/` = the shared `research/rfc` folder. Browser support
comes from MDN browser-compat-data **8.1.10, built 2026-11-19** (`$O/dl/bcd/data.json`, queried with
`$O/scripts/bcd2.py`) **[V]**, which is the newest release and current to within days.

Sibling reports read and built on: `client.md` (sections 1 to 4 exist; its section 3 is the sync engine this
report extends), `collab.md` (complete), `cryptpad.md`, `jmap.md`, `kith.md`, `product.md`, `inspiration.md`,
`conventions.md`, and the end-to-end encryption drafts in `scratch-e2ee/part1.md` to `part6.md` (cited as
`e2ee:Dn` for its decisions and `e2ee:§n` for sections). `e2ee.md`, `storage.md`, `versioning.md`,
`realtime.md`, `api.md` and `hosting.md` did not exist when I finished.

Changes since my brief was written, which this report follows:

- The owner confirmed **sealed by default**; an organisation can switch on a visible compliance key or a hosted
  mode for server-side search, compliance logging and IMAP (`requirements.md`, "Decisions the owner
  confirmed"). `client.md` assumption 3 ("end-to-end encrypted mail is out of scope for v1") is therefore
  superseded; everything below assumes sealed accounts are the normal case.
- The owner accepted **JavaScript editor islands** (Tiptap/ProseMirror, PDF.js) and asked that everything else,
  "including the CRDT and sync core (yrs)", stay Rust/WASM. Section 9.6 applies that rule to the service worker.

The previous agent on this brief left only downloads. I reused all of them and fetched four more items:
the Etebase Rust source (`$O/dl/etebase-src/`), `draft-ietf-httpapi-idempotency-key-header-09`
(`$O/dl/ietf/idem-09.txt`), WebKit's storage-policy post, and two search queries about Safari and Firefox.

### 0.1 Decisions at a glance

| # | Decision | Recommendation | Strongest alternative, and why it loses | Confidence |
|---|---|---|---|---|
| D1 | How several installable apps ship from one deployment | **One origin per tenant; one Web App Manifest per first-party app** with its own `id` and a non-overlapping `scope` (`/mail/`, `/calendar/`, `/files/`, `/tasks/`, `/contacts/`, `/notes/`, `/docs/`), a launcher at `/home/` (never `/`), and **one service-worker registration per app scope** | One origin per app on subdomains, which web.dev recommends **[V]**. Loses for Kin: six replicas, six sync connections, six sign-ins and six device-key enrolments per user; six hostnames and certificates for every custom tenant domain; cross-app features (attachments from Files, contact completion, invitations) need cross-origin plumbing. The local-first engine wants one replica | Medium-high |
| D2 | Native and store presence | **PWA everywhere first; Tauri 2 shells for desktop**, later mobile, that bundle the same WASM UI and run the sync engine natively (rusqlite on a real file, OS keystore). Microsoft Store through a PWABuilder MSIX; Google Play through a Trusted Web Activity **only for the project's own hosted service**; self-hosters get the Tauri apps with a "server address" screen | Capacitor or Electron. Capacitor runs the engine in the web view (OPFS limits, no native engine); Electron ships Chromium per app (HEY's desktop builds are 127 to 140 MB **[V inspiration.md]**) | Medium |
| D3 | The second meaning of "app manifest" | **`kin-app.json`, one per app, the single source of truth**: identity, names, icons, routes, navigation, JMAP data types and capabilities, permissions (OAuth scopes and Cedar actions), offline needs, contributions, extension points, settings schema, translations. The build generates the Web App Manifest, the service-worker precache and route table, the CSP, the scope registry and the per-app sync scopes from it | A hand-written `manifest.webmanifest` plus a separate plugin manifest: two sources that drift | High |
| D4 | Third-party apps | Contribute **into** first-party shells through sandboxed iframes on a separate user-content origin; never installable on the tenant origin; outbound network only to origins listed with a stated reason (Figma's `networkAccess` shape), compiled into the frame's CSP | Third-party PWAs on the tenant origin: they would share the origin's storage, keys and sync engine | High |
| D5 | Service worker | A **small generated JavaScript file per app** (precache, navigation fallback, static routes, push display) that never holds tokens and never talks JMAP (`client.md` §4 rule), plus a **Rust/WASM module loaded only inside push and notification handlers** to open sealed summaries | A service worker written in Rust/WASM: a service worker's script must be JavaScript anyway, `import()` is not allowed in service workers **[R]**, and compiling WASM on every service-worker start sits on the navigation path | Medium (owner's Rust-only rule) |
| D6 | Local storage | As `client.md`: SQLite on OPFS in the leader tab's worker. Call `persist()` after the first sign-in and at install; size budgets from `estimate()`; tell Safari tab users to install, because a non-installed site loses everything after seven days of Safari use without interaction **[V sibling client.md]** | IndexedDB-first: see `client.md` §3.3 | High |
| D7 | Keys while offline | Three unlock tiers: **device-bound** (default; non-extractable key-encryption key in IndexedDB), **passkey PRF** (gesture; works offline with a platform authenticator), **passphrase** (Argon2id). Each installed Safari web app is its own storage container and therefore its own Kith device; a PRF-wrapped copy of the device key on the server lets a container re-enrol from the passkey | A server-held key wrap that needs a round trip to unlock (Proton's web model **[R]**): no offline start | Medium |
| D8 | Mutation queue | A durable op log written in the **same SQLite transaction** as the optimistic view; ordering per target object plus explicit dependencies, **no global head-of-line blocking**; squash only into ops not yet sent; a batch is immutable once it has an idempotency key | One FIFO for everything (PowerSync's upload queue, where later writes wait behind a failing one **[V]**): one poisoned op freezes all sync | High |
| D9 | Replay after an unknown outcome | A vendor JMAP capability `https://kin.example/ns/jmap/idempotency`: a request-level key (also accepted as the HTTP `Idempotency-Key` header of `draft-ietf-httpapi-idempotency-key-header-09` **[V]**), dedupe records **per method call, committed in the same transaction as that call's effects**, 7-day retention. Without it (third-party servers), reconcile by observation using natural keys (Message-ID, `uid`, `clientObjectId`, parent and name) | Observation only: works, but every unknown create costs a query and races with a still-running original request | High |
| D10 | Never send twice | The server allows **one live EmailSubmission per draft `emailId`**; the client never retries a submission without either a valid idempotency key or an `EmailSubmission/query` on `emailIds` showing none exists; the transit seal is made at send time | Trusting the network layer or Message-ID dedupe at the recipient: duplicates reach external recipients | High |
| D11 | Concurrency control on JMAP | `ifUnchangedBy` (`draft-ietf-jmap-conditional-03` **[V]**) carrying the exact pre-image of the patched paths, mandatory for every sealed object and for contacts, events, tasks and file content; never `ifInState` on mail; `atomic` for multi-object invariants | `ifInState`: guards the whole type, "leads to frequent spurious rejections" (the draft's own words **[V]**) | High |
| D12 | Merging under end-to-end encryption | **Per type** (section 6): mail = split (readable metadata on plain patches; immutable sealed content; drafts versioned, keep both); files = split (readable tree with server invariants, sealed names with keyed name tags, immutable sealed content versions); calendar, contacts, tasks = sealed versioned objects with compare-and-swap and client three-way merge, the base kept as the op's inverse patch; notes and documents = yrs CRDT on the document relay | Every object a small CRDT document: automatic merges, but no server-checked invariants, unbounded tombstones, a CRDT schema per type and poor JMAP fit | Medium-high |
| D13 | Clocks | Server order decides last-writer-wins; a hybrid logical clock only orders a device's own ops and labels edits; iTIP `sequence` is computed at sync time, never at edit time; attendee replies apply by (`scheduleSequence`, `scheduleUpdated`) | Hybrid logical clocks as the authority: a device with a wrong clock wins every tie | High |
| D14 | Delete against edit | **Delete wins, content survives**: the deletion is applied; a concurrent content edit (draft text, file bytes, contact fields, task notes) is kept in trash, history or a new draft, and the user is told | Edit resurrects the object (surprising after an explicit delete), or silent loss (what plain last-writer-wins does to an update of a destroyed record) | Medium |
| D15 | Mutations the server rejects after reconnecting | A durable **Sync issues** list: what, why (mapped from the SetError), and actions (save a copy, retry, discard, request access); dependants cascade into the same entry; never silent | Toasts only: lost when the window closes | High |
| D16 | Testing | A deterministic simulation harness in Rust (server model, N client engines, a seeded scheduler for delivery, loss, duplication and crashes) driven by `proptest`, model-checked small configurations with `stateright`, merge functions fuzzed with `bolero`, partition tests in headless Chrome and WebKit, and a Jepsen-style history checker before 1.0 | Example-based integration tests: they miss the interleavings that cause lost updates | Medium-high |
| D17 | Background Sync, Periodic Sync, Background Fetch | **Not in v1.** All three are Chromium-only **[V BCD]**, and the service worker holds no tokens (D5). Background sending and prefetch live in the Tauri shells | Use them on Chromium only: a second code path for one engine family, needing tokens in the service worker | Medium-high |
| D18 | Version skew | The server advertises `minClientBuild` in a vendor capability; queued ops carry a format version and are migrated, never dropped; sibling apps' service workers are updated together; the newest build leads the shared engine (`client.md` §3.4) | Force-reload on every deploy: loses unsynced work if done carelessly | Medium-high |

### 0.2 What only the owner can decide

1. **Install granularity.** One icon per app (recommended, D1, and what HEY does with HEY Email and HEY
   Calendar **[V inspiration.md]**), or one "Kin" app that holds every module (Fastmail's and the new Outlook's
   shape)?
2. **Offline by default?** New Outlook turns offline on by default and keeps 30 days **[V]**; Fastmail requires
   the user to enable it and to have ticked "Keep me logged in" **[V]**. Recommended: on by default in installed
   apps and native shells, a one-click opt-in in a plain browser tab.
3. **Cold-start lock.** Is a device-bound key (no gesture on cold start, like most mail apps) acceptable as the
   default, or must opening Kin offline require a passkey or PIN (D7)?
4. **Sealed accounts and timers.** May calendar alerts and snooze wake-ups use a server-readable schedule of
   times only (no titles), so that they fire when no Kin page is open (section 3.3)? Otherwise they fire only
   while Kin is open, or in the native shells.
5. **Native shells and stores.** Tauri desktop in the first release? Mobile store apps when? Store apps for
   self-hosted deployments (a server-address screen) or for the hosted service only (section 1.5)?
6. **Delete against edit** (D14): confirm "delete wins, content survives".
7. **Custom tenant domains** must be chosen before users install: an installed web app cannot migrate across
   sites (section 1.3). Is "reinstall after a domain change" acceptable?
8. **Retention promises**: how long may a device stay offline and still sync incrementally (proposed: change
   log kept 90 days, idempotency records 7 days; beyond that a full resync, which never loses queued work)?

---

## 1. App manifests, reading one: the Web App Manifest

### 1.1 Where the specifications stand

| Document | Status on 2026-11-22 | What it holds | Source |
|---|---|---|---|
| **Web Application Manifest** | W3C **Working Draft, 18 November 2026**, Web Applications WG; editors from Apple, Google and Thinktecture. The status section still warns that it "is not stable" and has not reached Candidate Recommendation | Core members only: `background_color`, `dir`, `display`, `icons`, `id`, `lang`, `name`, `orientation`, `scope`, `short_name`, `shortcuts`, `start_url`, `theme_color` | **[V]** `$O/dl/spec/appmanifest-tr.txt:1-80`, `appmanifest-ed.txt` member list |
| **Manifest App Information** | W3C **Group Note**, 21 August 2023 | `categories`, `description`, `iarc_rating_id`, `screenshots` (with `platform`, `form_factor`) for stores and richer install dialogs | **[V]** `$O/dl/spec/manifest-app-info.txt` |
| **Manifest Incubations** (WICG) | "An unofficial proposal": "features which Chromium has shipped but do not have commitments / implementations from other user agents" | `display_override` (with the `tabbed`, `window-controls-overlay` and IWA-only `unframed` modes), `tab_strip`, `share_target` (from Web Share Target), `note_taking`, `protocol_handlers`, `file_handlers`, `scope_extensions` with `/.well-known/web-app-origin-association`, `migrate_from` and `migrate_to` | **[V]** `$O/dl/spec/manifest-incubations.txt:1-1200` |
| `launch_handler` | Its own WICG specification ("Web App Launch Handler API") | `client_mode`: `auto`, `navigate-new`, `navigate-existing`, `focus-existing` | **[R]** spec; support **[V BCD]** |
| **MiniApp Manifest** | W3C **Discontinued Draft, 11 August 2026** | `app_id`, `version {code, name}`, `platform_version`, `pages`, `window`, `widgets`, `req_permissions {name, reason}` | **[V]** `$O/dl/spec/miniapp-manifest.txt:1-12` |
| `widgets`, `edge_side_panel` | Microsoft-only (Windows 11 widgets board, Edge side panel) | Adaptive-card widgets | **[R]** not in BCD |

The `id` rule matters for everything below: the identity "takes the form of a URL, which is same origin as
the start URL", a manifest with an `id` that matches no installed app "SHOULD [be treated] as a description of
a distinct application, even if it is served from the same URL", and processing falls back to `start_url`
when `id` is absent **[V]** (`appmanifest-tr.txt:912-965`). So distinct `id`s give distinct apps on one origin,
and **an `id` must never change once shipped**.

### 1.2 The members that matter, and who supports them

From BCD 8.1.10 unless marked. "Cr" = Chrome desktop (Edge follows within a release or two), "CrA" = Chrome for
Android, "Mac" = Safari on macOS (Add to Dock), "iOS" = Safari on iOS and iPadOS (Home Screen), "Fx" = Firefox
desktop, "FxA" = Firefox for Android. Numbers are the first version.

| Member | Purpose | Cr | CrA | Mac | iOS | Fx / FxA | Kin use |
|---|---|---|---|---|---|---|---|
| `id` | App identity | 96 | 96 | 17 | 16.4 | no / no ("parses, but has no effect") | One per app: `/mail/`, `/calendar/`, ... Never changes |
| `scope` | Navigation scope | 53 | 53 | 17 | 11.3 | no / 79 | Equal to the app's path; no nesting |
| `start_url` | Launch URL | 39 | 39 | 17 | 11.3 | no / 79 | `/mail/inbox` (no personal data in the URL) |
| `display` | `fullscreen`, `standalone`, `minimal-ui`, `browser` | 39 (all four) | 39 | 17 (`standalone`, `browser`) | 11.3 (`standalone`, `browser`) | no / 47 | `standalone` |
| `display_override` | Fallback chain with extension modes | 89 | 89 | no | no | no | `["window-controls-overlay"]` for Mail's title-bar search on desktop Chromium (WCO 105) |
| `tabbed` mode, `tab_strip` | Tabs inside one app window | 126, **ChromeOS only** ("Launch: Completed (ChromeOS)") | no | no | no | no | Optional for Docs; never relied on |
| `shortcuts` | Jump-list entries | 96 (Windows only from 85) | 84 | **17.4** | no | no | Compose, New event, New task, New note: at most four per app |
| `share_target` | Receive shares from the OS | 89 | 76 | no | no | no | Mail (share to a new message), Files (share into a folder), Notes |
| `protocol_handlers` | `mailto:`, `webcal:`, `web+…` | 96 | no | no | no | no | `mailto` → Mail compose, `webcal` → Calendar subscribe. `navigator.registerProtocolHandler` also works in Chrome desktop 13 and Firefox 2, not Safari **[V BCD]** |
| `file_handlers` | Open files from the OS | 102 | no | no | no | no | `.eml` → Mail import, `.ics` → Calendar, `.vcf` → Contacts, `.md` → Notes |
| `launch_handler` | Reuse or replace a window | 110 | 110 | no | no | no | `focus-existing` for Mail and Calendar; `navigate-new` for Docs |
| `scope_extensions` | Treat other origins as in scope | **138** (BCD); the Chrome Status entry, last edited 2025-08, still says "in development, desktop 139" **[V both]** | 138 | no | no | no | Not needed with one origin per tenant |
| `migrate_from`, `migrate_to` | Move an installed app to another origin, **same site only** | 149 (Chrome Status: "proposed, desktop 150") | no | no | no | no | Moving `acme.kin.example` → `kin.acme.test` is cross-site and cannot use it (section 1.3) |
| `note_taking.new_note_url` | OS "new note" action | 95 (ChromeOS **[R]**) | no | no | no | no | Notes app |
| `screenshots`, `categories`, `description` | Richer install dialog, stores | `description` 88; `screenshots` **[R]** (richer install UI) | **[R]** | no | no | no | Two screenshots per app; required by PWABuilder and stores |
| `icons` | Icons with `purpose` | 39 | 39 | 17 (only without `apple-touch-icon`) | 15.4 (same note) | no / 79 | SVG `any`, PNG 192 and 512 `maskable`, SVG `monochrome`; plus `apple-touch-icon` |
| `theme_color`, `background_color` | Title bar, splash | 46 | 46 | 17 / no | 15 / no | no / 79 | From the skin's design tokens |
| `localized_members` | Per-locale names and icons | 148 | no | no | no | no | Generated, harmless elsewhere. WebKit "Closed Without a Position" on manifest localization **[V Chrome Status]** |
| `serviceworker` | Install a service worker from the manifest | 70, non-standard | | | | | Do not use |

Behaviour outside the manifest that decides the design:

- **iOS 26: every site added to the Home Screen opens as a web app** unless the user turns off "Open as Web App";
  the manifest is optional, as it has been on macOS since 2023 **[V]** (`$O/dl/web/webkit-s26.txt:79-86`).
- **An installed Safari web app is its own storage container.** Apple's support page says a Mac web app keeps
  its history, cookies, website data and settings apart from Safari, much like a separate Safari profile **[V]**
  (`$O/txt/apple-webapps-mac.txt`, page dated 2026-05-27). WebKit's Safari 17 notes add that Add to Dock copies
  the site's cookies into the new app and no other local storage **[V]** (`$O/txt/webkit-s17.txt:309`). Whether two
  Home Screen web apps of the same origin share one container on iOS is **not verified**; a search found only
  the older WebKit bug "Add to homescreen apps don't share storage with Safari" **[S]**. Design for one
  container per installed app on Apple platforms.
- **Web Push and the Notification API on iOS work only inside Home Screen web apps**, and "the app's manifest
  must have a non-default `display` value" **[V BCD notes]**. Declarative Web Push (a push that shows a
  notification without service-worker code, with optional service-worker rewriting and the declarative payload
  as fallback) ships in iOS and iPadOS 18.4 for Home Screen web apps and in macOS 15.5 **[V]**
  (`$O/dl/web/webkit-declpush.txt:49-70`, `webkit-s184.txt:73`).
- **Badging**: Chrome desktop 81 on Windows and macOS (ChromeOS 91, never Linux), not Chrome for Android; Safari
  17 for installed apps on macOS; iOS 16.4 for Home Screen apps **[V BCD notes]**.
- **Install prompts**: `beforeinstallprompt` is Chromium-only and non-standard **[V BCD]**. The Web Install API
  (`navigator.install()`) and an `<install>` element are behind flags in Chrome 154 **[V BCD]**; WebKit's
  position on both is "Oppose" **[V Chrome Status]**. Kin needs per-browser install instructions.
- **Firefox**: on desktop no manifest member is marked supported **[V BCD]**, but since Firefox 143 users on
  Windows can pin any site to the taskbar as a "web app" (a Labs feature in 142; Microsoft Store builds from 150)
  **[S]** Mozilla support and Connect posts. Firefox for Android installs with the basic members **[V BCD]**.
- **Service Worker static routing** (`InstallEvent.addRoutes`), which lets the browser skip the service worker
  for chosen requests, is in Chrome 123 and Safari 27 **[V BCD]**; WebKit announced it for Safari 27 at WWDC26
  **[V]** (`$O/txt/webkit-wwdc26.txt:449-450`).

### 1.3 Several installable apps from one deployment

Three shapes: (A) one origin per tenant with one manifest per app on non-overlapping paths; (B) one origin per
app (`mail.`, `calendar.` subdomains); (C) a single app that contains every module. web.dev's guidance, by
Google's PWA team, ranks "separate origins: recommended; same origin, non-overlapping paths: not recommended;
same origin, overlapping and nested paths: strongly not recommended", and names "separate chat, mail, and
calendar apps" as its example **[V]** (`$O/txt/webdev-multipwa.txt:166-347`). Its reasons are real; for Kin they
weigh differently, because Kin is a local-first suite whose apps share one data set and one sync engine.

| Concern | (A) One origin, per-app manifests | (B) Subdomain per app | (C) One app |
|---|---|---|---|
| Distinct installs | Yes: distinct `id` and `scope` give distinct apps **[V spec]** | Yes | No: one icon |
| Service worker | One registration per app scope (`/mail/sw.js`, scope `/mail/`). Shared hashed assets in `/_app/<build>/` are fetched through the controlling page's service worker wherever their URL is **[R]** | One per origin | One |
| Storage | Shared on Chromium: one SQLite replica, one quota, one engine for every app window. Chrome prompts to wipe local data when one app is uninstalled, "and this will affect data for the other apps on the origin as well" **[V web.dev]**. Separate per installed app on Safari (section 1.2) | Separate everywhere: N replicas of contacts, N engines, N quotas | Shared |
| Permissions | Per origin: one grant serves all apps; a block blocks all; OS-level permissions are still per app **[V web.dev]** | Per app | One |
| Notification and badge attribution | Correct when scopes do not nest and each app has its own service-worker registration and push subscription. With nesting, "notifications and badges coming from the inner app will be erroneously attributed to the outer app" **[V web.dev]**. Never register a service worker at `/` | Correct | One app |
| Single sign-on | One session cookie for every app on Chromium. Each Safari container signs in once (macOS copies cookies at Add to Dock **[V]**) | One sign-in per subdomain (parent-domain cookie or a silent OIDC round per origin) | One |
| SharedWorker, BroadcastChannel, Web Locks | One partition, so `client.md`'s leader election spans every app window on Chromium | Separate per app | Shared |
| Link capture | Fine with non-overlapping scopes; nested scopes capture each other's links **[V web.dev]** | Fine | n/a |
| Custom tenant domain (R2) | **One hostname** and one certificate per tenant | Six or more hostnames and certificates per tenant | One |
| End-to-end encryption | One device enrolment per browser profile on Chromium; one per installed app on Safari | One per app origin, everywhere | One |
| Cross-app features | Same-origin calls: attach from Files in Mail, contact completion, invitation handling | Cross-origin messaging or server round trips | Built in |

**Recommendation: (A).** Layout per tenant origin:

```
https://<tenant host>/home/       launcher app (scope /home/, never "/")
                      /mail/  /calendar/  /files/  /contacts/  /tasks/  /notes/  /docs/
                      /_app/<build-id>/…   shared WASM, CSS, fonts (immutable, content-hashed)
                      /jmap/…  /auth/…     API and sign-in (never cached by a service worker)
https://<tenant>.<user-content domain>/…   sandboxed mail frames and third-party app frames (other origin)
```

Rules that come with it:

1. **Tenants never share an origin.** A tenant is `<tenant>.<deployment domain>` or a custom host. Two tenants on
   one origin would share storage, quota and permissions in the browser, and a plugin approved by one tenant
   could read the other's cache **[A]**.
2. **A custom domain must be in place before users install.** `migrate_from` only works "within the same site"
   and needs the old origin's `web-app-origin-association` to say `allow_migration` **[V]**
   (`manifest-incubations.txt:1093-1190`). Moving from `acme.kin.example` to `work.acme.test` is cross-site, so
   users reinstall, the local replica is rebuilt, and each device enrols again (its keys lived in the old
   origin's storage). The admin console should warn before a domain change and serve a "This app moved" page
   on the old origin.
3. **Prefer a neutral host name** such as `work.acme.test` over `mail.acme.test`: it hosts every app. MX and
   other mail records are unrelated to the web origin.
4. **Update all sibling apps together.** Each app's service worker updates on its own schedule, but all of them
   drive one shared engine. When one detects a new build it calls `update()` on every registration from
   `navigator.serviceWorker.getRegistrations()`; the newest build takes the engine's leadership and older windows
   show "Reload to update" (`client.md` §3.4, point 5).
5. **Data that lives per origin is shared on purpose**: `Clear-Site-Data` at sign-out wipes every app, which is
   what sign-out should do.

Why (C) loses: it gives up separate icons, separate notification identities in the OS and separate share and
file targets, which is most of what installing apps is for. It remains the fallback if the owner prefers one
"Kin" icon (question 1).

### 1.4 How the leaders ship installable apps

| Product | Web | Desktop | Mobile | Offline | Source |
|---|---|---|---|---|---|
| **HEY** | Server-rendered Rails with Hotwire; installable as a PWA in Chrome, Safari, Edge | Electron-style wrapper (electron-updater feed, 127 to 140 MB builds), Microsoft Store, Snap | Hotwire Native, two apps per platform (HEY Email, HEY Calendar) | Little: Android keeps 30 days of Paper Trail; web needs a connection | **[V inspiration.md §2.1]** |
| **Proton** | One origin per app (`mail.`, `calendar.`, `drive.`) **[R]** | Mail and Calendar desktop app for Windows and macOS since 2024-03-14 **[V]** (`$O/dl/apps/proton-desktop.txt:132-141`), Electron **[R]** | Mail rebuilt with a shared Rust core (about 80% shared code) and native UI, with a full offline mode, 2025-09-25 **[V]** (`proton-new-apps.txt:132-157`) | Mobile only | as cited |
| **Google Workspace** | One origin and one PWA per app (`mail.google.com`, `calendar.google.com`, `drive.google.com`) **[R]** | Drive for desktop (native) **[R]** | Native apps | Gmail offline only in Chrome, and not in Incognito windows; Outbox folder; sync only while Chrome is open; days of mail to sync are configurable **[V]** (`gmail-offline.txt`) | as cited |
| **Microsoft 365** | Outlook on the web (mail, calendar, people in one app) **[R]** | New Outlook for Windows: offline on by default; folders "Default and favorites"; 7, 30 (default), 90 or 180 days; read-only people; event editing offline in "Targeted Release" **[V]** (`outlook-offline.txt:165-230`) | Native | As listed | as cited |
| **Zoho** | Web apps per product | "Zoho Mail Desktop Lite" for macOS (Intel and ARM), Windows (exe, msi) and Linux (deb, rpm) **[V]** (`zoho-desktop.txt`); Electron **[R]** | Native | Not documented here | as cited |
| **Nextcloud** | One server origin; per-app web manifests from the theming app **[R]** | Sync client in Qt 6 **[V]** (`nc-desktop-readme.md:51`); Talk desktop in Electron **[V]** (`nc-talk-desktop.md:28,109`) | Native | Files only: virtual files, conflicted copies **[V inspiration.md §4.2.7]** | as cited |
| **Fastmail** | One web app on JMAP; offline in the browser since 2025-08-26, beta from 2024-12-16 **[V]** | Desktop app for Windows, macOS and Linux **[V]** (`fastmail-download.txt`) | iOS and Android apps | Recent bodies plus opened messages by default, "all" optional; attachments only when opened; needs "Keep me logged in" **[V]** (`fm-works.txt`, `fm-help.txt`) | as cited |

The pattern: every leader keeps one web code base and wraps it; real offline arrived in 2024-2025 at Fastmail
(web), Notion (2025) and Proton (mobile, Rust core). Proton's mobile rewrite is the closest
architectural precedent for Kin: a Rust core shared across platforms under end-to-end encryption.

### 1.5 Store presence

| Store | Mechanism | What it needs | Trap for Kin |
|---|---|---|---|
| **Google Play** | Trusted Web Activity (Chrome Custom Tabs in full screen) | Digital Asset Links: `/.well-known/assetlinks.json` on each origin naming the app's signing-certificate fingerprint; Bubblewrap or PWABuilder to build **[R]**; Chrome's TWA guides include multi-origin TWAs and "Offline-first Trusted Web Activities" **[V]** (`twa.txt`) | The origins are fixed when the app is built and each must publish `assetlinks.json` for that app. A project-published TWA cannot serve arbitrary self-hosted tenant domains. Use it only for the project's hosted service |
| **Microsoft Store** | MSIX generated by PWABuilder; "no code changes are required"; reserve the name in Partner Center **[V]** (`msstore.txt:39-65`) | Store-ready manifest (icons, screenshots, description) | Same origin binding as above; fine for the hosted service. A Tauri MSIX is the self-hosted answer |
| **Apple App Store** | A native app; a web wrapper must clear 4.2 "Minimum Functionality", which turns away apps that are little more than a repackaged website **[V]** (guidelines updated 2026-10-16, `apple-review.txt:337-340`) | Apps that browse the web must use WebKit, with alternative engines only by entitlement in the EU and Japan (2.5.6) **[V]** | **WKWebView exposes service workers only to apps with App-Bound Domains (at most 10) or the browser entitlement** **[V BCD note]**, and has **no Push API and no Notification API** **[V BCD]**: push must be native (APNs). WebAssembly and OPFS sync handles work in WKWebView (WASM since 11, OPFS 15.2) **[V BCD]**. Rule 4.7 governs HTML5 "plug-ins" inside an app: an index of them with universal links, reporting and blocking, and no exposure of native platform APIs to them without Apple's permission **[V]** (`apple-review.txt:381-392`), which binds third-party Kin apps inside an iOS shell |

The consequence for a native shell: **bundle the UI inside the app and talk to the user's server over JMAP**.
Loading the tenant's web origin inside WKWebView would lose service workers for any server outside ten fixed
domains, and push anyway needs native code.

### 1.6 Tauri 2 for a Rust/WASM interface

| | Tauri 2 | Capacitor | Electron | Hotwire Native |
|---|---|---|---|---|
| Version | `tauri` 2.12.7 (2026-11-18); 3.0.0-alpha.6 published **[V crates.io]** | Docs at v8, v9 listed; "An OutSystems Company" **[V]** (`capacitor.txt`) | n/a | iOS 1.3.1 (2026-08-14), Android 1.4.0 (2026-11-03) **[V]** |
| Web view | System: WebView2 (Chromium) on Windows, WKWebView on macOS and iOS, webkit2gtk on Linux, the Android System WebView **[V]** (`tauri-wv.txt`) | System | Bundled Chromium | System |
| Where Kin's engine runs | **Natively**, in the Rust backend: rusqlite on a real file, OS keychain, background threads | In the web view (OPFS, WASM) or rewritten as native plugins | Node or WASM in the renderer | Server-rendered pages |
| Plugins relevant here | notification (local), biometric (iOS, Android), stronghold, sql, updater, deep-link, http, fs, store; community `mobile-sharetarget`, `sharesheet`; docs for "Multi-Window on Mobile" and "File Associations on Mobile" **[V]** (`tauri-plugins.txt`). **No official push plugin** **[V, absent from the list]** | Push, share, filesystem plugins **[R]** | Everything Node offers | Bridge components |
| Fit | Same language as the engine; the UI crate stays WASM in the web view; IPC carries the same `kin-proto` messages as the worker protocol, which `client.md` already treats as the stable seam | JavaScript plugin model | Large downloads, a second runtime | Not a local-first client |

What Tauri gives Kin concretely:

1. The **Leptos UI unchanged** (WASM in the web view), the **engine compiled natively** (no OPFS, no
   single-connection VFS, no tab leader election), and the same protocol between them.
2. **No service worker needed**: the shell is in the app bundle (`tauri://localhost`-style custom scheme on
   Apple platforms and Linux **[R]**); updates arrive through the Tauri updater. An old shell can still be older
   than the server, so the same `minClientBuild` rule applies (section 3.1).
3. **True background work** on desktop: a tray process can keep the push connection, send the outbox and
   prefetch, which the web cannot do without a page open (D17).
4. **Keys in the OS keystore** with biometric unlock, the high-assurance path that `e2ee:D18` asks for.

Costs: one native build per platform, code signing and notarisation, store review on mobile, our own APNs and
FCM plugins, and web-view differences (WebKitGTK lags). **Recommendation**: PWAs first (they cover every
platform including phones once installed); a Tauri desktop shell in the phase after mail offline; Tauri mobile
only when push, share and background limits have been prototyped. Capacitor loses because the engine would stay
in the web view; Electron loses on size and a second runtime; Hotwire Native fits server-rendered apps.

---

## 2. App manifests, reading two: declaring each app to the suite's shell

### 2.1 Prior art

All keys below were read today in the downloaded documentation unless marked.

| System | Format | What it declares | Take | Leave |
|---|---|---|---|---|
| **Nextcloud `info.xml`** | XML with an XSD | `id`, `name`, `summary`, `version`, `licence`, `category`, `dependencies` (`nextcloud min-version`/`max-version`, `php`, `database`, `lib`), `background-jobs`, `repair-steps` (`pre-migration`, `post-migration`, `install`, `uninstall`), `commands`, `settings` (`admin`, `admin-section`, `personal`, `personal-section`), `navigations`, `activity`, `collaboration`, `sabre` (DAV, address-book and calendar plugins), `fulltextsearch`, `two-factor-providers`, `trash`, `versions` **[V]** (`$O/dl/prior/nc-info.xsd`, `nc-info.txt`) | Version-range dependencies; navigation entries; settings sections; migration steps run at install and upgrade | Wiring by PHP class names; no permission model: every app is fully trusted server code |
| **Chrome extension manifest v3** | JSON | `manifest_version`, `version`, `icons`, `action`, `background.service_worker`, `content_scripts`, `permissions`/`optional_permissions`, `host_permissions`/`optional_host_permissions`, `content_security_policy`, `web_accessible_resources`, `externally_connectable`, `oauth2`, `commands`, `options_ui`, `side_panel`, `minimum_chrome_version`, `default_locale` **[V]** (`chrome-manifest.txt`); `_locales/<lang>/messages.json` with `__MSG_key__` **[R]** | Required against optional permissions; host permissions as an allow-list; a CSP field; default locale with message keys | Broad host patterns |
| **VS Code `package.json`** | JSON | `engines.vscode`, `activationEvents`, `extensionKind`, `capabilities` (`untrustedWorkspaces`, `virtualWorkspaces`), and about forty `contributes.*` points: `commands`, `menus`, `configuration` (a JSON Schema), `keybindings`, `views`, `viewsContainers`, `customEditors`, `languages`, `localizations`, `walkthroughs`, `authentication`, `languageModelTools` and more; `%key%` placeholders resolved from `package.nls.json` **[V]** (`vscode-contrib.md`, `vscode-manifest.md`) | Static contribution points with lazy activation; settings as JSON Schema; `%key%` localisation; **capability declarations for restricted modes**, which map directly onto Kin's sealed and hosted modes | `activationEvents` as a second list to keep in step (newer VS Code infers most of them) |
| **Figma plugin manifest** | JSON | `id`, `api`, `main`, `ui`, `documentAccess`, `editorType`, `menu`, `relaunchButtons`, `parameters`, `permissions`, `capabilities`, and `networkAccess {allowedDomains, reasoning, devAllowedDomains}`, where `reasoning` is required for broad patterns **[V]** (`figma-manifest.txt:38-241`) | **Outbound network as an allow-list with a reason shown to people**, and separate development-only domains. This is the natural enforcement point for R4 (nothing calls out unless approved) | — |
| **Zoho Desk extension** (`plugin-manifest.json`) | JSON | `locale` plus `translations/<locale>.json`, `whiteListedDomains`, `cspDomains`, `modules.widgets[].location` (for example `desk.ticket.detail.rightpanel`), `connectors` (OAuth connections with `scope`), `config` parameters (`mandatory`, `secure`, `userdefined`), `storage` **[V]** (`zoho-desk-manifest.txt`). The Zoho Mail eWidget page returned 404; `product.md` describes eWidgets as small web apps in a right-hand panel built with Zoho Sigma or the `zet` CLI **[V sibling]** | Named UI locations; secret configuration fields | — |
| **Slack app manifest** | JSON or YAML | `_metadata.major_version` (2), `display_information`, `features` (bot user, slash commands, shortcuts, `unfurl_domains`), `oauth_config.scopes`, `settings` (`event_subscriptions`, `interactivity`, `org_deploy_enabled`, `socket_mode_enabled`, `token_rotation_enabled`), `outgoing_domains`, `functions`, `workflows`, `function_runtime` **[V]** (`slack-manifest.txt`) | A versioned manifest format; scopes in the manifest; an organisation-wide deployment flag | — |
| **Microsoft Teams app manifest** | JSON, schema up to **v1.30** in the current documentation **[V]** | `id`, `version`, `developer`, `staticTabs`, `configurableTabs`, `bots`, `composeExtensions`, `permissions`, `devicePermissions`, `validDomains`, `webApplicationInfo`, `authorization.permissions.resourceSpecific`, `localizationInfo`, `extensions`, `copilotAgents`, `defaultInstallScope`, `supportedChannelTypes` **[V]** (`teams-manifest.txt`) | **Resource-specific consent**: an app is granted rights on one team or chat, not the tenant. In Kin: a grant on one mailbox, folder or calendar, which is exactly a Kith policy on one resource | The size of the schema |
| **Google Workspace add-on** (`appsscript.json` and deployments) | JSON | `oauthScopes`, `urlFetchWhitelist`, `addOns.common` (`homepageTrigger`, `universalActions`, `layoutProperties`), `addOns.gmail` (`contextualTriggers`, `composeTrigger` with `draftAccess`), `addOns.calendar` (`eventOpenTrigger`, `eventUpdateTrigger`, `currentEventAccess`, `conferenceSolution`), `addOns.drive` (`onItemsSelectedTrigger`, `onFileScopeGrantedTrigger`), `addOns.docs` (`linkPreviewTriggers`), `granularOauthPermissionSupport` **[V]** (`gws-manifest.txt`, `gas-manifest.txt`) | **Context-bound access** (`draftAccess`, `currentEventAccess`): an add-on opened on one message gets that message, not the mailbox; per-host trigger points | Apps Script specifics |
| **W3C MiniApp manifest** | JSON | `req_permissions {name, reason}`, `platform_version {min_code, target_code}`, `pages`, `widgets` | Permission plus reason | **Discontinued Draft (2026-08-11)** **[V]**: do not build on it |
| **Matrix widgets** | URL plus a postMessage API | Runtime capability negotiation (`requestCapability`, for example screenshots or receiving events); "Widgets are not yet in the Matrix spec" **[V]** (`matrix-widget-api.md`) | A request and grant handshake at run time, which matches `client.md` decision 11 (sandboxed iframes speaking JSON-RPC) | An unspecified protocol |

### 2.2 Rules for Kin's manifest

1. **One file per app, `kin-app.json`, validated by a published JSON Schema (draft 2020-12), with a
   `manifestVersion`.** JSON, because the Web App Manifest, VS Code, Chrome and Teams all are, and the build
   tooling and third parties already speak it.
2. **One source of truth.** Everything derivable is generated by `cargo xtask dist` (`client.md` §2.6): the Web
   App Manifest, the service worker's precache list and route table, the CSP of each app document and plugin
   frame, the OAuth scope registry entries, the Cedar action declarations, the per-app sync scope, the settings
   screens, the Fluent bundles, the store listing text.
3. **Declarative and lazy.** Contributions are declared statically and the code behind them loads on first use.
4. **Permissions are tuples**: an OAuth scope (what a token may do), a set of Cedar actions (what policy
   evaluates), the keyrings the engine will open on the app's behalf (sealed data), and outbound network
   origins; each with a human reason; each `required` or optional; grantable on one resource (Teams) or one
   context (Workspace add-ons).
5. **Offline needs are declared per data type**, so each storage container (a browser profile on Chromium, an
   installed app on Safari, a native shell) syncs only what its apps need (section 3.3).
6. **The same schema for first and third parties.** First-party apps run as modules of the shell on the tenant
   origin; third-party apps run in sandboxed frames on the user-content origin (D4). Trust comes from the
   package signature and the organisation's approval list, never from what the manifest says about itself.
7. **Identifiers**: a reverse-DNS `id` (`com.cartertech.kin.mail`) that never changes, separate from the URL
   path used as the Web App Manifest `id`.
8. **Translations in Fluent** (`l10n/<locale>.ftl`), the format `client.md` decision 13 picked, referenced as
   `%key%` from the manifest (VS Code's convention).

### 2.3 The fields

The complete schema and a worked example are in section 10.1; this table gives each field's job and what is
generated from it.

| Field | Meaning | Generates |
|---|---|---|
| `manifestVersion`, `id`, `version`, `kind`, `publisher` | Format version; reverse-DNS identity; semver; `first-party` or `third-party`; publisher name, URL and `did:kith` | Package index, update checks, signature verification |
| `name`, `shortName`, `description`, `defaultLocale`, `l10n` | Localised strings by `%key%`; locale list | Web App Manifest `name`, `short_name`, `description`, `lang`, `localized_members`; store text |
| `icons`, `theme` | Icon set with `purpose`; colours as design-token references | Manifest `icons`, `theme_color`, `background_color`; `apple-touch-icon` link; Tauri icon set |
| `routes` | `base` path, `start` route, route table with view names | Manifest `scope`, `start_url`, `id`; service-worker navigation fallback; router table |
| `navigation` | Entries for the app bar and the launcher, each optionally a `shortcut` | Manifest `shortcuts` (first four marked), launcher tiles, command palette |
| `install` | `installable`, `display`, `displayOverride`, `launch.clientMode`, `screenshots`, `categories` | Manifest `display`, `display_override`, `launch_handler`, `screenshots`, `categories` |
| `handlers` | `protocols` (`mailto`, `webcal`), `files` (media types and extensions), `share` (target and parameter mapping) | Manifest `protocol_handlers`, `file_handlers`, `share_target`, `note_taking`; Tauri file associations and deep links |
| `data` | JMAP data types with access (`read`, `readwrite`, `create`), required and optional capability URIs, push types | Capability negotiation at start; `PushSubscription.types`; the engine's sync plan |
| `permissions` | `{id, scope, actions[], keyrings[], reason, required, grant: "account" \| "resource" \| "context"}` | OAuth scope registry, Cedar schema fragment, consent screen |
| `network` | `allowedOrigins[]`, `reason`, `devOrigins[]` (third-party only; first-party apps make no outbound calls except to the tenant origin) | Frame CSP `connect-src`, `img-src`; R4 audit list |
| `offline` | `precache` globs; `sync` rules per type with windows and budgets; `userOptions`; `pinnable` types; `requiresPersist`; `background` tasks for native shells | Service-worker precache list; engine sync scope; Settings → Offline screen |
| `contributes` | Contributions into other apps' extension points | Shell registry; lazy loaders |
| `extensionPoints` | Slots this app offers, each with the context object it passes and the permission a contributor needs | Contribution validation; developer docs |
| `settings` | JSON Schema with `x-kin-scope` (`user`, `org`, `device`) and `x-kin-lockable` | Settings UI; validation; organisation policy keys |
| `requires` | Kin version range and other apps it depends on | Install and upgrade checks |
| `entry` | First-party: WASM module and CSS; third-party: frame URL on the user-content origin and its integrity hash | Loader; Subresource Integrity |
| `modes` | Which of `sealed`, `hosted` the app supports, and what degrades in each | Feature flags per account; admin console warnings |

### 2.4 Permissions, scopes and policies

`kith.md` already settled the vocabulary: one audience per deployment, apps separated by Cedar action names
(`Mailbox.*`, `Calendar.*`, `Node.*`, `Tenant.*`) and third-party clients separated by the `scope` claim checked
in policy, for example a `forbid` on `Mailbox.readItems`, `Email.get`, `Email.query` "unless ...
`context.client.firstParty || context.client.scopes.contains("kin.mail.read")`" **[V sibling kith.md:332,536-538]**.
The manifest's permission tuple maps onto that one to one:

| Manifest permission | OAuth scope | Cedar actions | Keyrings opened by the engine (sealed mode) | Grant |
|---|---|---|---|---|
| `mail.read` | `kin.mail.read` | `Mailbox.readItems`, `Email.get`, `Email.query` | account ring; shared-mailbox rings | account |
| `mail.send` | `kin.mail.send` | `EmailSubmission.create`, `Identity.sendAs` | none (the engine seals) | account |
| `mail.message.current` (context) | `kin.mail.read` | `Email.get` on one id | the CEK of that one message | context: the message the user opened it on |
| `files.read` | `kin.files.read` | `Node.read`, `Node.download` | folder rings named in the grant | resource: one folder |
| `calendar.freebusy` | `kin.calendar.freebusy` | `Calendar.readFreeBusy` **[A]** | none (free/busy is readable or org-computed) | account |

The keyring column is the part only Kin has: in sealed mode a third-party app never receives keys. It asks the
engine, over the frame's capability API, for decrypted objects of the types and resources it was granted, and
the engine refuses anything else. An organisation can forbid any permission for every app in its Kith policy
root, and Cedar enforces the scope on the server for whatever does reach it.

### 2.5 The offline section

`offline.sync` is a list of rules the engine unions over every app present in a storage container:

| Key | Values | Example |
|---|---|---|
| `type` | A JMAP data type | `Email` |
| `select` | `all`, or a filter: `{"inMailboxRole": "inbox"}`, `{"receivedWithinDays": 30}`, `{"pinned": true}`, `{"opened": true}`, `{"flagged": true}` | `{"receivedWithinDays": 30}` |
| `parts` | `ids`, `metadata`, `summary`, `content`, `attachments` | `["content"]` |
| `budget` | Per form factor; `"auto"` means a share of `estimate()` | `{"desktop": "500MB", "mobile": "150MB"}` |
| `priority` | Fetch order across apps (lower first) | `10` |
| `evict` | `lru`, `never` (pinned), `afterDays` | `lru` |

`offline.userOptions` exposes a few of those as choices with defaults (section 3.3); `offline.pinnable` names
the types the user may mark "available offline"; `offline.requiresPersist` makes the shell call
`navigator.storage.persist()` at install; `offline.background` lists what a native shell may do with no window
open (`send-outbox`, `prefetch`, `alerts`).

### 2.6 Extension points and settings

Extension points follow Zoho's named locations and Workspace's context-bound access. First-party points:

| Point | Context passed to the contribution | Permission needed |
|---|---|---|
| `mail.message.toolbar`, `mail.message.sidebar` | Message id; decrypted headers only if `mail.message.current` was granted | `mail.message.current` |
| `mail.compose.toolbar` | Draft id; read and write of the draft body through the engine | `mail.compose.current` |
| `calendar.event.panel`, `calendar.conference` | Event id; event details if granted | `calendar.event.current` |
| `files.previewer` | Media type and a stream of the decrypted bytes | `files.read` on that file |
| `contacts.card.section` | Card id | `contacts.card.current` |
| `shell.command`, `shell.search` | Query text | none, or the types searched |
| `settings.page` | Settings object for the app | the app's own settings |

Settings are a JSON Schema whose properties carry `x-kin-scope` and `x-kin-lockable`. User settings are stored
as sealed JMAP objects per user; organisation settings live in the Kin settings block of the organisation's Kith
policy root (`e2ee:§5.10`), which is signed and quorum-approved, so a locked setting shows "Set by your
organisation" (the pattern `product.md` found in Bulwark **[V sibling]**).

### 2.7 One source of truth: generating the Web App Manifest

| `kin-app.json` | Web App Manifest | Rule |
|---|---|---|
| `routes.base` | `id`, `scope` | `id` = `scope` = base path (`/mail/`). Never changes once shipped |
| `routes.start` | `start_url` | Inside `scope`; no query parameters that identify the user or tenant |
| `name`, `shortName`, `description` (default locale) | `name`, `short_name`, `description` | `short_name` ≤ 12 characters, checked by the build |
| other locales | `localized_members` (`name_localized`, `short_name_localized`) **[R exact names]** | Chromium 148 only; harmless elsewhere |
| `icons` | `icons` | SVG `any`, PNG 192/512 `maskable`, SVG `monochrome`; the build also writes `apple-touch-icon` |
| `theme` | `theme_color`, `background_color` | Resolved from the skin's tokens per light and dark scheme |
| `install.display`, `install.displayOverride` | `display`, `display_override` | `standalone`; WCO only for Mail and Calendar |
| `install.launch.clientMode` | `launch_handler.client_mode` | |
| `navigation[shortcut]` | `shortcuts` (≤ 4) | Each with a 96 px icon |
| `handlers.protocols` | `protocol_handlers` | `url` must be inside `scope` |
| `handlers.files` | `file_handlers` | `action` inside `scope` |
| `handlers.share` | `share_target` | `POST` with `multipart/form-data` for files; the service worker receives it (section 3.1) |
| `install.screenshots`, `install.categories` | `screenshots`, `categories` | |
| `kind: third-party` | nothing | Third-party apps are never installable on the tenant origin |

The same build step emits the service worker's tables (section 3.1), the Tauri configuration (window, deep
links, file associations, icons) and the store packages, so a rename or a new handler is one edit.

### 2.8 Third-party apps: trust

- **Package**: a signed archive (`kin-app.json`, assets, WASM or JavaScript). The signature is by a device of the
  publisher's `did:kith` over the SHA-256 of the canonical package, verified against the publisher's key event
  log, the same machinery as every other Kith signature.
- **Approval**: an organisation lists approved app ids and versions in its policy root; users may add apps only
  where policy allows. Unknown publishers are refused in sealed accounts by default **[A]**.
- **Isolation**: a sandboxed frame on `<tenant>.<user-content domain>`, CSP compiled from `network`, a
  capability API over `postMessage` (`client.md` decision 11), no storage shared with the shell, no keys.
- **Inside an iOS shell**, Apple's rule 4.7 applies to these apps: an index with universal links, reporting and
  blocking, age gating, and no native APIs exposed without Apple's permission **[V]**. Plan for a reduced
  third-party surface in the iOS app.

---

## 3. Offline

### 3.1 The service worker for a WASM app shell

What it caches is code only. Data lives in the engine's SQLite database and blob cache (`client.md` §3.3);
tokens and session cookies never enter Cache Storage.

| Request | Handling | Why |
|---|---|---|
| `/_app/<build>/…` (WASM, JS glue, CSS, fonts, icons) | Precached at install into `kin-shell-<build>`; cache-first; served `Cache-Control: public, max-age=31536000, immutable` | Content-hashed, so a cached file is never stale |
| Navigations inside the app's scope (`/mail/…`) | Serve the app's `index.html` **from the same build cache** as the assets, then revalidate in the background | Offline start; the HTML and the WASM always come from one build, so they cannot skew |
| `/jmap/…`, `/auth/…`, `/upload/…`, `/download/…`, event source | Network only, never cached | The engine owns data; credentials never sit in caches |
| `POST /<app>/share` (share target) | Store the shared files in OPFS through the asynchronous API, then `303` to `/<app>/compose?share=<id>` | `share_target` with files posts `multipart/form-data` to the service worker |
| `/download/local/<id>` | Stream a file from OPFS with `Content-Disposition` | `client.md` §4 large downloads, where `showSaveFilePicker` is missing (Chromium-only **[V BCD]**) |
| `push`, `notificationclick` | Sections 3.4 and 9.6 | |

Where the browser supports **static routing** (Chrome 123, Safari 27 **[V BCD]**), the install handler declares
the asset and API rules so those requests bypass the service worker entirely; the fetch handler remains for
the others and for older browsers.

**Install and update flow.**

1. The xtask writes `asset-manifest.json` (every file, its hash and size) and generates each app's
   `sw.js` from `kin-app.json` with the precache list and routes embedded (section 2.7).
2. `install`: open `kin-shell-<build>`, add every listed file, verify sizes. Failure aborts the install, so a
   half-cached build is never activated. First-load cost is the budgets of `client.md` decision 14: about
   300 KB plus 450 KB brotli, with the sanitizer (about 215 KB) precached too so that mail opens offline.
3. The new worker **waits**. The page sees `registration.waiting` and shows "Update ready" only when no
   operation is in flight; it never calls `skipWaiting()` by itself mid-session, because a lazily split WASM chunk
   from the old build may still be needed by an open window.
4. On "Reload": the engine confirms its queue is durable (it always is: section 4.1), tells every window on
   BroadcastChannel, the waiting worker calls `skipWaiting()` and `clients.claim()`, and every window of every
   Kin app on the origin reloads into the new build.
5. `activate` deletes an old build's cache only when no window still reports that build id; the last two builds
   are kept. Sibling apps' registrations are told to `update()` at the same time (section 1.3, rule 4).

**Version skew between a cached client and a newer server.** JMAP already gives most of what is needed:

- Every response carries `sessionState`; when it changes the client refetches the session **[V sibling
  client.md §3.2]**, and with it `capabilities` and `accountCapabilities`.
- The client lists in `using` only capabilities it understands; a request naming one the server does not offer
  fails as a whole with a request-level error (RFC 8620 §3.6.1, `unknownCapability` **[R name]**), and the
  client replans without it.
- "The client MUST ignore any properties it does not understand" (RFC 8620, `rfc/rfc8620.txt:500,613,713`
  **[V]**). Patches touch only the paths a client names, so an older client cannot erase a newer property by
  updating an object.
- **Sealed objects are the exception**: a client rewrites the whole sealed payload. Its decoder must keep
  unknown fields and write them back (in Rust: a `#[serde(flatten)]` map of extras on every sealed type), or an
  old client silently deletes new data. Make this a rule with a test (section 8).

What JMAP lacks is a way to tell a client it is too old. Add a vendor capability
`https://kin.example/ns/jmap/client` (the placeholder domain convention of `jmap.md` §3.4) with
`{"minClientBuild": "2026.11.3", "currentClientBuild": "2026.11.9", "opFormats": [1, 2]}`. A client below
`minClientBuild` keeps reading, stops sending mutations, keeps its queue and asks to update; the server accepts
queued operations in any listed `opFormat` for at least the deprecation window (30 days **[A]**). The queue
migrates its stored operations on upgrade and never drops them (section 4.1).

### 3.2 Storage: OPFS and IndexedDB, quotas, eviction

`client.md` §3.3 chose SQLite on OPFS (`opfs-sahpool`, one connection, dedicated worker) with a small IndexedDB
store beside it for keys; I agree and add only what offline needs.

| Engine | Quota for an origin | Eviction | `persist()` | Notes |
|---|---|---|---|---|
| Chrome, Edge | Up to 60% of the disk **[V sibling client.md, MDN]** | Least recently used origin first, all of an origin's data or none **[V sibling client.md]** | Granted silently by heuristics: "site engagement", "installed or bookmarked", "permission to show notifications"; otherwise "silently denied", and it can be asked again **[V]** (`$O/dl/misc/webdev-persist.txt:153-164`) | Storage Buckets (Chrome 122 **[V BCD]**) allow a best-effort bucket for caches beside a persistent one; Chromium-only, not needed in v1 |
| Firefox | Best effort: the smaller of 10% of the disk or 10 GiB **[V sibling client.md]**; persistent: up to 50% of the disk **[R]** | LRU by origin | **Prompts the user** **[V web.dev]** | Ask after a user action ("Make available offline"), never at load |
| Safari 17+ in the browser | Up to 60% of the disk for an origin, 80% overall; other WebKit apps 15% and 20% **[V]** (WebKit, "Updates to Storage Policy", 2023-08-10) | LRU by origin, the whole origin; **script-written storage of a site without user interaction in seven days of Safari use is deleted** **[V sibling client.md]** | Granted by heuristics, being opened as a Home Screen web app among them **[V WebKit]** | A tab user who does not open Kin for a week of browsing loses the cache *and any unsynced work* |
| Safari Home Screen and Dock web apps | Same quotas as the browser **[V WebKit]** | Own container; outside the seven-day rule **[S]** | Likely granted (above) | Each installed app is its own container (section 1.2) |
| WKWebView apps (a Tauri shell on macOS and iOS) | 15% and 20% of the disk **[V WebKit]** | App-managed | n/a | The native engine stores in a real file instead |

Rules that follow:

1. Call `persist()` after the first successful sign-in, again when the user enables offline or pins something,
   and at install. Show the result: "This device may delete Kin's offline copy when space runs low" when it is
   not granted.
2. Size the body and file budgets from `navigator.storage.estimate()`, never from a constant; on
   `QuotaExceededError` shrink the LRU caches and retry (`client.md` §3.9).
3. **Never let user work exist only locally for long.** The queue flushes as soon as the network allows; in a
   Safari tab the app shows "Install Kin to keep your offline copy" after the first offline edit.
4. Treat a vanished store as a cold start. The keys survive in IndexedDB only if IndexedDB survived; when the
   whole origin was evicted, the device re-enrols (section 3.4), which the PRF-wrapped copy makes quick.

### 3.3 What each app keeps offline

The complete policy table is section 10.3. The principles behind it:

1. **Metadata for everything, content by window, pins for the rest.** The same rule Fastmail (by default the
   bodies of recent messages and of messages opened on the device, everything optional, attachments only once opened **[V]**), the new Outlook
   (folders and days, 30 by default **[V]**) and Gmail (days to sync **[V]**) use, and what `client.md` §3.5 set as
   defaults. Kin keeps those numbers.
2. **Small personal collections are kept whole**: calendars (one year back, two years forward; `client.md` §3.5
   says one year either side, and planning ahead such as yearly events argues for two), contacts, tasks, notes. Fastmail reports that 10,000 contacts take a few megabytes **[V sibling client.md]**.
3. **Each pinned item records why it is offline.** Notion's model: an `offline_action` row per reason (toggled,
   favourite, recently visited, inherited from a parent), and a page leaves the offline set only when its last
   reason is gone **[V]** (`$O/dl/sync/notion-offline.txt:56-80`). Kin's table is
   `offline_reason(type, id, reason, origin_id, added_at)` with reasons `pinned`, `favorite`, `recent`,
   `inherited`, `policy`, `draft`, `outbox`. Pinning a folder adds `inherited` rows for its descendants, and new
   children of a pinned folder are added when they sync.
4. **The cache stores sealed objects as the server holds them.** Mail chunks, file chunks and sealed records
   arrive already encrypted under per-object keys (`e2ee:§5.3`), so the blob cache keeps the ciphertext and the
   engine decrypts on read. Only what the device derives (the SQLite index, decrypted summaries, the full-text
   index) needs local encryption (section 3.4). This makes "encrypt the cache" nearly free for the bulk of bytes.
5. **Large files go by chunk.** 1 MiB sealed chunks (`e2ee:§5.3`) make a pinned 2 GB file resumable by range;
   uploads use the chunked path of `client.md` §4 and record finished chunks in the queue.
6. **Timers need a server, or a running client.** Snooze wake-ups and calendar alerts fire from the server's
   push. In sealed accounts the server cannot read an event's time. Options: a server-readable **alert schedule**
   (fire times and an opaque id, no title) so a content-free push arrives on time and the service worker fills in
   the title locally; or alerts only while Kin is open, and in the native shells' local notifications. Fastmail
   lists missing reminder notifications among its offline limits **[V]**. Owner question 4.

### 3.4 Encrypting the local cache, and keys while offline

What is on the device:

| Layer | Content | Protected by |
|---|---|---|
| Device keys | The Kith device's Ed25519 signing key and X25519 `xkey` (`e2ee:§4.3` level 1) | Non-extractable WebCrypto keys in IndexedDB (X25519 `deriveBits`, Ed25519 `sign`, cross-browser since 2024-2025 **[V sibling e2ee part3]**), or key bytes wrapped under the key-encryption key below |
| Ring states | Temporal keys of the account ring and the collection rings the device reads, received as HPKE key shares (`e2ee:§5.7`) | Wrapped under the local cache key |
| Local cache key | 256-bit key for SQLite pages (`sqlite3mc` through `sqlite-wasm-rs` **[V README]**) and for any derived blobs | Wrapped under the key-encryption key (KEK) |
| Blob cache | Server ciphertext, unchanged | Its own per-object keys |

Unlock tiers (the organisation chooses the minimum; the user may choose stronger):

| Tier | KEK | Cold start offline | Protects against | Cost |
|---|---|---|---|---|
| 0 **device-bound** (default **[A]**) | Non-extractable AES-GCM `CryptoKey` in IndexedDB (`client.md` §3.8) | No gesture | Other origins, a casual look at the profile, sign-out residue | Anyone who can run the browser profile reads the cache |
| 1 **passkey** | HKDF of a WebAuthn **PRF** output for a fixed salt | One user-verifying gesture. Platform authenticators and security keys work offline; a phone used as a key over the hybrid transport needs the network **[R]** | Adds "must have the authenticator and pass user verification" | PRF: Chrome 116, Safari and iOS 18, Firefox 139 desktop and 149 Android; not the Android WebView **[V BCD]**. WebAuthn Level 3, which holds `prf`, became a W3C Recommendation on 2026-08-25 **[V sibling e2ee part3]** |
| 2 **passphrase** | Argon2id of a passphrase | Typing it | A thief without the passphrase, *if* it is strong; offline guessing against a copied profile is possible | A speed bump, not a vault. Recommend disk encryption beside it |

Idle lock (tiers 1 and 2) drops the unwrapped keys from WASM memory after an organisation-set time; the service
worker then shows content-free notifications only.

Consequences of per-container storage on Apple platforms: every installed Safari web app holds its own keys,
so **each container is a Kith device**. Enrolment must be cheap: the first device stores a copy of the device
key bytes wrapped under the passkey PRF (a sealed object only the passkey can open), so a new container, or a
container whose storage was evicted, enrols with one passkey gesture instead of an approval from another
device. This is the PRF use `e2ee:D19` asks Kith to support; it remains a design proposal **[A]**. It has one
consequence for the first table: escrow needs the device key as bytes (generated in WASM, held wrapped), not as
a non-extractable WebCrypto key, so in tier 0 it is the KEK, not the device key, that is non-extractable.

Revocation cannot be enforced while offline: a revoked device still reads its cache until it reconnects. On
reconnect the server refuses the device and the client locks or wipes according to tenant policy (`client.md`
§3.8). Say this in the security documentation.

### 3.5 Starting and unlocking with no server

1. The OS launches the app; the service worker serves `index.html` and the shell from `kin-shell-<build>`.
2. The page wins or joins the engine's Web Lock (`client.md` §3.4); the leader's worker opens the OPFS database.
3. The engine obtains the KEK for the tier, unwraps the cache key and the device keys, opens the ring states.
4. The UI renders from SQLite. No network call stands between launch and the first list.
5. The engine probes the network (session fetch with a short timeout; `navigator.onLine` is only a hint,
   `client.md` §3.2).
6. Online with a valid session: resume push, run `/changes` for every type, replay the queue (section 4).
   Session expired: a banner "Sign in again to sync 12 changes", the queue kept. Device revoked: lock or wipe.

Offline, people can read everything cached, compose and queue mail, organise, create and edit events, contacts,
tasks, notes and documents, and work on pinned files. They cannot search outside the cache, open uncached
content, see free/busy, look up the directory, or share with someone new (sharing needs the recipient's current
epoch record, `e2ee:§4.5`): those actions are queued as intents where that is safe, and refused with a reason
where it is not.

### 3.6 Several tabs, windows and apps

`client.md` §3.4 covers tabs: one engine per storage partition, hosted by the Web Lock leader, with followers
proxying over BroadcastChannel. Offline adds four rules:

1. **On Chromium every Kin app window of the origin shares that one engine**, whatever app scope it belongs to.
   Mail and Calendar in two windows use one replica and one push connection.
2. **On Safari each installed app is its own partition with its own engine.** The union of its apps' `offline.sync`
   rules decides what it replicates, so the Calendar container does not download the mail archive. Two
   containers are simply two devices to the sync protocol.
3. **Leadership changes never lose an outcome.** An operation is marked `inflight` in SQLite before its request
   leaves; a new leader treats every `inflight` row as an unknown outcome (section 4.2).
4. **Optimistic state is published to every window** in the same BroadcastChannel event that announces the row
   change, so an edit in one window shows in the others before the server answers.

---

## 4. Sync, and resolving the difference once back online

This section extends `client.md` §3.2 (the JMAP sync loop) and §3.6 (two layers: server truth and pending
operations, Fastmail-style squashing, the outbox states). The wire protocol is summarised in section 10.4.

### 4.1 The mutation queue

Requirements: **durable** (survives a closed tab, a crash, a leader change, an upgrade), **ordered** where order
matters and only there, and **safe to replay** any number of times.

| Rule | Detail | Source of the idea |
|---|---|---|
| One transaction | Enqueueing an op and updating the optimistic view rows happen in one SQLite transaction | `client.md` §3.6 |
| Stable identity | Every op gets a random 16-byte `op_id` at creation; every create carries a client-chosen natural key (section 4.2) | Replicache's per-client mutation ids, Zero's advice to generate ids on the client and pass them into mutations **[V]** (`$O/dl/sync/zero-llms.txt`) |
| Squash only what has not left | A second edit merges into a `queued` op; an edit that returns the record to server truth deletes the op; a create stays in its place in the log, and a later edit that references a not-yet-created record becomes a separate dependent update. **Never squash into an op already sent** | Fastmail's hybrid log, including its forward-reference case **[V]** (`$O/dl/web/fm-sync.txt`) |
| Order per object, plus explicit dependencies | FIFO per target object; cross-object dependencies (mailbox before the message moved into it, folder before its files, draft before its submission) recorded as `deps`; independent objects proceed in parallel | Against PowerSync's single queue, where later writes wait behind a failing one and the client stops advancing to new checkpoints until the queue drains **[V]** (`powersync-writes.txt:105`, `powersync-consistency.txt:111-115`) |
| Immutable batches | The scheduler builds a JMAP request from ready ops, assigns a fresh idempotency key, stores the exact request bytes and marks the ops `inflight`, in one transaction, **then** sends. Retries resend the same bytes under the same key | `draft-ietf-httpapi-idempotency-key-header-09`: a key "MUST NOT be reused with another request with a different request payload" **[V]** |
| Independent methods | Unrelated objects go in separate `Foo/set` calls within the request, because a failed `ifUnchangedBy` rejects its whole method **[V conditional-03 §3.2]** | |
| Acknowledgement | One transaction applies the response: map creation ids (rewriting local ids in queued ops and rows), mark ops `acked`, store returned objects and states as truth, recompute views, record issues | `client.md` §3.2 creation ids |
| Retry classes | Transient (network, HTTP 5xx, 429, `serverUnavailable`): exponential backoff from 1 s with jitter, capped at 5 min, unlimited while online. `stateMismatch`: rebase (4.4) and a new batch. `requestTooLarge`: split. Permanent SetErrors: a Sync issue (section 7.7) | |
| Per principal | Ops belong to one signed-in `did:kith`; another user signing in never replays them; signing out with pending ops asks first | |
| Format versions | Each op carries `fmt`; upgrades migrate queued ops in place, never drop them (section 3.1) | |

### 4.2 Making a replay safe when the outcome is unknown

The case: the request left the device and no response came back (the connection dropped after the body was
sent, a timeout, the tab was closed, the leader changed). JMAP `/set` has no idempotency key and the server
assigns ids (RFC 8620 §5.3), so a blind resend of a create makes a duplicate. Linear's engine has exactly this
gap: a transaction whose window closed before the response is reloaded at the next start and sent again, and
because not every transaction is idempotent, users can then see errors such as a delete of a model that no
longer exists **[V]** (`$O/dl/sync/linear-reverse.md:1225`, a third-party study whose header quotes people at
Linear endorsing it).

**Kin's own server: an idempotency extension.** Capability `https://kin.example/ns/jmap/idempotency`
(placeholder domain, as `jmap.md` §3.4), session value `{"retentionSeconds": 604800, "maxKeyLength": 64}`.

- The client puts `"idempotencyKey": "<base64url of 16 random bytes>"` on the JMAP Request object, which RFC 8620
  lets future specifications extend while servers "MUST ignore any other properties [they do] not understand"
  **[V]** (`rfc/rfc8620.txt:940-943`), so the client relies on it only when the capability is present. Over HTTP
  it also sends `Idempotency-Key: "<key>"`, the Structured Field String of
  `draft-ietf-httpapi-idempotency-key-header-09` (HTTPAPI WG, 2026-11-21) **[V]** (`$O/dl/ietf/idem-09.txt`).
- The server records, **per method call and in the same database transaction as that call's effects**,
  `(account, key, call index) → (request fingerprint, response, created ids)`. On a repeat it returns the recorded
  response for each recorded call and executes the rest. Per call, because JMAP processes method calls
  sequentially without atomicity between them, so a request can stop after call 1 committed; in the same
  transaction, because a record written after the commit is lost by a crash in between.
- Same key, different fingerprint: a request-level error, HTTP 422 as the draft says; original still running:
  HTTP 409, and the client waits and retries; responses from records carry `"kin:replayed": true` **[A]**.
- Effects outside the database (SMTP delivery, iMIP invitations, webhooks) are driven from committed rows keyed
  by object id, so they happen once per committed object.

**Any JMAP server, or a Kin server after the retention: reconcile by observation.**

| Op | Resend blindly? | Reconciliation |
|---|---|---|
| Update carrying `ifUnchangedBy` with the pre-image of its paths | Yes | If the first attempt applied, the precondition now fails (`stateMismatch`, optionally `failed: [id]` **[V conditional-03 §3.3]**); fetch: if the server holds the op's post-image, mark it acked; otherwise rebase (4.4) |
| Update without conditional support | Yes: a PatchObject only sets values, so applying it twice equals once | It may overwrite a change made by someone else in the gap: that is last-writer-wins, as without offline |
| Destroy | Yes | `notDestroyed` with `notFound` means done |
| Create | **No** | Find it by its natural key, then map the id: **Email** by `Message-ID` (the client sets it, `client.md` §3.2) with `Email/query` and a `header` filter; **CalendarEvent**, **ContactCard**, **Task** by `uid` (client-generated); **Mailbox** and **FileNode** by parent and name (FileNode also by `blobId`); **Kin sealed types** by a vendor property `clientObjectId`, unique per account and type, a duplicate create answered with `alreadyExists` and `existingId` **[A]**. Not found: wait out the server's request timeout from the first send (60 s **[A]**), because the original may still be running, query once more, then resend |
| `Email/import` | No | As create; a server that forbids duplicates answers `alreadyExists` with `existingId` **[V sibling jmap.md §5.5]** |
| Blob upload | Yes | A duplicate upload leaves an unreferenced blob that the server collects |
| `EmailSubmission` create | **Never without proof** | Section 4.3 |
| Document relay append | Yes | Yjs updates are "commutative and idempotent" **[V sibling collab.md §3.4]**; the relay checks the sender's counter (collab.md §4.3.3) |

### 4.3 Sending an email exactly once

1. Compose works offline. The draft is saved locally at once and sealed under the account ring (`e2ee:§6.3`);
   attachments are local blobs. Send moves it to the outbox (`client.md` §3.6: `queued`, `uploading`,
   `draft-created`, `held`, `submitting`, `sent`, `failed`), with the undo window held locally.
2. Online, one request under one idempotency key: (a) `Email/set` create of the draft, if the server does not
   have it yet, with the client's `Message-ID` (or `clientObjectId` for a sealed draft); (b)
   `EmailSubmission/set` create referencing `#draft`, with an explicit envelope, `HOLDFOR` for the server-side
   undo window (`jmap.md` §9.8), and `onSuccessUpdateEmail` that clears `$draft` and moves the message from
   Drafts to Sent (RFC 8621 §7.5 **[V]** `rfc/rfc8621.txt:4520-4555`).
3. The **transit seal is made at this moment, not at compose time**: the egress key rotates daily and internal
   recipients' epoch inbound keys may have advanced (`e2ee:§6.2`). The queue keeps the message sealed under the
   local account ring.
4. Three independent guards against a second send:
   - **Kin's server allows one live EmailSubmission per `emailId`** (pending or final); a second create returns
     `alreadyExists` with `existingId` **[A]**.
   - The idempotency key replays the recorded response.
   - **The client never resends a submission without proof that none exists**: `EmailSubmission/query` with the
     filter `emailIds: [<draft id>]` (RFC 8621 §7.3 **[V]** `rfc8621.txt:4456-4472`), and `Email/get` on the
     draft (no `$draft`, in Sent, means sent).
5. Against a third-party JMAP server only the third guard exists; the remaining window is a submission still
   being processed when the client queries. Document it; wait the request timeout before querying.
6. If the draft was deleted on another device after this device queued the send, the client recreates it from
   its local copy and sends, because the user asked to send; it then says so ("Sent. The draft had been deleted
   on another device").

### 4.4 Rebasing optimistic state after `/changes`

The view is server truth with pending ops applied (`client.md` §3.6). When `Foo/changes` reports an updated
object that has pending ops, the engine fetches it, stores it as truth, and rebases each pending op path by
path. The op's `inverse` holds the pre-image of every path it patches, which is the common ancestor needed for
a three-way merge, so no extra copy of the object is kept:

| For path `p` | Meaning | Action |
|---|---|---|
| `remote[p] == base[p]` | Only this device changed `p` | Keep; the op's precondition on `p` still holds |
| `remote[p] == local[p]` | Both made the same change | Drop `p` from the op |
| otherwise | A real conflict on `p` | The type's policy (section 4.7). Default: the pending local value wins, because it will be the later write; the op's precondition is updated to `remote[p]`, and the value it overwrites is recorded in the object's activity ("Your change to Phone replaced one made on Anna's iPad at 10:42") |

Then the engine recomputes the view from truth plus the remaining ops, as Replicache does: it rewinds to
the last server version, applies the server's patch and replays the pending mutations on top **[V]** (`replicache-how.txt:140`). Two further rules from `client.md`: while an op is
pending, incoming server values for its paths do not change the view (Figma's rule); and
`cannotCalculateChanges` triggers a full id resync that never discards pending ops.

### 4.5 `ifInState`, `ifUnchangedBy` and `atomic`

- **`ifInState`** guards a whole type: "the state string changes whenever _any_ object of that type changes, by
  any client", which "leads to frequent spurious rejections and retries" **[V]**
  (`rfc/draft-ietf-jmap-conditional-03.txt:133-146`). Use it only for singletons when `ifUnchangedBy` is absent.
- **`ifUnchangedBy`** (`draft-ietf-jmap-conditional-03`, 2026-11-15, a working-group document; Cyrus complete,
  Fastmail in development **[V]**, `:749-803`): a map from id to a PatchObject that must change nothing; it may
  name server-set properties such as `blobId`; `null` asserts the object does not exist; `{}` asserts it exists;
  creation ids are allowed; a failure rejects the whole method with `stateMismatch` and leaves state unchanged
  **[V]** (`:236-377`). Kin attaches the op's `inverse` as `ifUnchangedBy` to every update of contacts, events,
  tasks and file content, and `{"sealed/rev": <base revision>}` to every sealed object (section 6).
- **`atomic: true`** applies a whole `Foo/set` or nothing (`atomicFailure`, `cannotApplyAtomically`; Cyrus
  returns the latter only for immediate sends and immediate expunges **[V]** `:766-776`). Use it where an
  invariant spans objects: a name swap, a replace (`FileNode`'s `onExists` text points to exactly this
  combination **[V]** `rfc/draft-ietf-jmap-filenode-22.txt:800-806`).

### 4.6 Which JMAP patch operations commute

From RFC 8620 §5.3 **[V]** (`rfc8620.txt:1890-1940`): keys are JSON Pointers; a pointer "MUST NOT reference
inside an array" (arrays are replaced whole); "all parts prior to the last ... MUST already exist"; no two
patches in one PatchObject may be prefixes of each other; `null` resets or removes and is a no-op when absent.
So **every patch is idempotent**, and two patches from different clients commute exactly when their paths are
disjoint, neither is a prefix of the other, and neither removes a parent the other needs.

| Patch on device A | Patch on device B | Commute? | Policy |
|---|---|---|---|
| `keywords/$seen: true` | `keywords/$flagged: true` | Yes | — |
| `keywords/$seen: true` | `keywords/$seen: null` | No | Last arrival wins (Fastmail's rule **[V]**) |
| `mailboxIds/B: true` (label added) | `mailboxIds/C: true` | Yes | Label semantics: both |
| move A→B: `mailboxIds/A: null`, `mailboxIds/B: true` | move A→C | Yes, **but wrongly**: the message lands in both B and C | Send a move as a whole `mailboxIds` value with the old map as precondition; on conflict the later move wins, with a notice when the other move was to Trash or Junk |
| `name` | `parentId` | Yes, unless the new name collides in the new parent | `alreadyExists` → rename with a suffix |
| `participants/p1/participationStatus` | `participants/p2/participationStatus` | Yes | — |
| `recurrenceOverrides/<id1>` | `recurrenceOverrides/<id2>` | Yes | — |
| `recurrenceRules` (array) | `recurrenceRules` | No | Three-way merge in the client; last writer wins |
| `alerts/a1/trigger/offset` | `alerts: null` | No: the first becomes invalid once its parent is gone | Drop the first; notice |
| `emails/e1/address` (JSContact map) | `emails/e2` | Yes | — |
| any update | destroy | No | D14 (section 4.7) |
| a patch | the same patch again | Yes | This is why updates replay safely |

### 4.7 Conflicts, by data type

The full table, with one policy per case, is section 10.5. The reasoning:

**Mail.** Keywords and mailbox membership are readable metadata even in sealed accounts (`e2ee:D4`), so they use
plain per-key patches. Message content never changes after delivery, so it never conflicts. **Drafts** are
the one mutable content: a sealed versioned object with a compare-and-swap on its revision; when two devices
edited the same draft, the later one to sync is kept as a second draft ("Draft from iPhone, 10:42") and both
show in Drafts, because merging rich text in a draft is rarely worth it. A soft lease (a readable
`editingBy {device, until}` property **[A]**) shows "Being edited on iPhone" on the second device and makes the
case rare. **Delete against edit**: keyword and mailbox changes to a destroyed message are dropped silently (no
user content); a draft edited on one device and deleted on another is kept as a new draft with a notice.

**Files and folders.** The tree is server-authoritative, as `collab.md` §3.3 also concludes. Concurrent renames
of one node: last writer wins, the losing name goes into the activity, **no conflicted copy** (I disagree here
with `client.md` §3.6, which keeps a losing rename or move as a conflicted copy: copies are for content, names
lose nothing). A rename or move that collides with a sibling's name gets `alreadyExists` and `existingId`
**[V]** (`filenode-22.txt:870-876`); in hosted mode `onExists: "rename"` lets the server pick; in sealed mode the
client picks, because the server cannot invent a sealed name. **Move cycles** (A into B on one device, B into A
on another): the server rejects "a move of a node beneath itself" **[V]** (`filenode-22.txt:900-907`), the client
drops that move and says why. This is the outcome the tree-move CRDT of Kleppmann, Mulligan, Gomes and
Beresford (IEEE TPDS 2021) reaches without a server, by applying moves in one total order and skipping the one
that would form a cycle, and they show Google Drive and Dropbox mishandling concurrent moves **[V abstract]**
(`kleppmann-move.txt`); with a server the total order is free. **Content edit against content edit**: a
compare-and-swap on `blobId`, which is conditional-03's own first example ("Force-with-lease on file content"
**[V]** `:469-495`). The loser is kept beside the original as
`report (conflicted copy, laptop, 2026-11-22 10.42).docx` and both versions stay in history. That is Dropbox's
and Nextcloud's behaviour (Dropbox names the last-saved version as the conflicted copy **[V]**
`dropbox-conflict.txt`; Nextcloud keeps the server version under the original name **[V sibling inspiration.md
§4.2.7]**); Syncthing renames the file with the older modification time and breaks ties by device id **[V]**
(`syncthing-syncing.txt`), which trusts client clocks and is not copied. For Markdown and plain text in Files,
the conflict screen offers a three-way text merge, Obsidian's default for Markdown (a diff-match-patch merge,
with "Create conflict file" as the alternative since 1.9.7 **[V]**
`obsidian-sync.md:23-38`). **Edit against delete**: delete wins and the content survives: an edit to a file
moved to Trash becomes a new version of the trashed file; an edit to a destroyed file becomes a recovered copy
in its old folder; a file created offline in a folder deleted meanwhile goes to the nearest surviving ancestor;
each with a notice. Syncthing makes the same choice: when a deletion wins against a modification, the modified file is
kept as a conflict copy **[V]**.

**Calendar events.** Per-property three-way merge of the JSCalendar object (in the client when sealed; the
server applies plain patches in hosted mode). `recurrenceOverrides` is a map keyed by recurrence id, so edits to
different occurrences commute with each other and with series edits to other properties. When a merge changes
the series' rule or start, overrides whose key no longer matches an occurrence are removed (otherwise they
would become extra occurrences **[R RFC 8984]**) and their content is shown in a notice. **Attendee replies**
never go by arrival order: apply the reply with the highest (`scheduleSequence`, `scheduleUpdated`), the JMAP
Calendars properties for "the most recent iTIP response that has been applied for this participant" **[V]**
(`draft-ietf-jmap-calendars-34.txt:1311-1338`), which encode iTIP's rule that the highest SEQUENCE obsoletes
older replies and DTSTAMP breaks ties **[V]** (RFC 5546 §2.1.5, `$O/dl/misc/rfc5546.txt:682-717`). **SEQUENCE**
must rise when the organiser changes DTSTART, DTEND, DURATION, DUE, RRULE, RDATE, EXDATE or STATUS, and must not
for replies **[V]** (§2.1.4, `:588-639`). In hosted mode the JMAP server increments `sequence` itself unless the
client sets a higher value **[V]** (`calendars-34.txt:1764-1772`), so offline clients must not set it. In sealed
mode the client sets it when it sends the invitation, after rebasing: `max(base, server) + 1`. Two devices that
both rescheduled offline then produce one merged revision and one increment, not two different "sequence 4"
invitations. Per-user properties (alerts, colour, keywords, free/busy status **[R list]**; the draft's §5.4) are separate per
user and never conflict with the organiser's changes.

**Contacts.** JSContact keys its emails, phones and addresses by id **[R RFC 9553]**, so most concurrent edits touch different
paths and commute; a same-path conflict is last-writer-wins with an activity note. The same person added on two
offline devices yields two cards with different `uid`s; offer "Merge contacts" by matching address or number,
never merge automatically **[A]**.

**Tasks.** Per-property merge; status and progress are last-writer-wins. Manual order: JMAP Tasks offers
`sortOrder`, an integer from 0 to 2^31 **[V]** (`draft-ietf-jmap-tasks-07.txt:707-712`), which forces
renumbering neighbours on insert, so concurrent reorders touch many objects. Kin adds a vendor `orderKey`, a
fractional index string, authoritative for Kin clients, and derives `sortOrder` for others **[A]**. Figma's
scheme: each index is a fraction strictly between 0 and 1, kept as a base-95 string, with the server
assigning a unique position when two clients insert between the same pair **[V]** (`figma-fractional.txt:100-112`).
A sealed `orderKey` cannot be fixed by the server, so the client appends random jitter and ties break by object
id. Interleaving of two concurrently inserted runs is acceptable in a task list, which is Figma's judgment for
layers **[V]**. A task must belong to at least one list (`taskListIds`) **[V]** (`tasks-07.txt:700-704`): an
invariant the server enforces on readable membership.

**Notes and documents.** yrs on the document relay (`collab.md` D1 to D8, §8.3); concurrent edits merge with no
conflict screen; an offline outbox of plaintext updates is sealed under the current epoch when sent; a user
removed while offline keeps the edits as a local copy. I disagree with `product.md` M6 ("both versions are kept
and offered for merge"): with a CRDT the merge is automatic and each device's pre-merge state remains in the
version history (`collab.md` §8.4), so the acceptance test should read "never loses text; each device's version
is recoverable from history". An outside edit of the Markdown rendition (WebDAV, `product.md` M6) is turned into
CRDT operations by diffing it against the rendition's base version, so it merges like any other edit.

**Sharing and permissions changed while a device was offline.** Ops on a resource the user can no longer write
come back `forbidden`, or `stale-epoch` from the relay (`collab.md` §4.3.3); they become Sync issues and the
content is kept with "Save a copy to my files". When a ring advanced its epoch or lineage while the device was
away, the client never writes under an older epoch (`e2ee:§5.7` rule 3); if it is still a reader it fetches the
new share, re-seals and resends without asking anyone. A share made offline is queued as an intent and executed
online, because sealing needs the recipient's current epoch record (`e2ee:§4.5`); a revocation made offline is
shown as pending until it runs.

**Deletions and tombstones.** The server keeps destroyed ids in its change log for at least the promised offline
horizon (90 days **[A]**, owner question 8); past it, `cannotCalculateChanges` and a full resync. Soft delete
covers most cases: Trash roles for mail and files, the `DeletedItem` type and restore method of
`draft-coffey-jmap-undelete-00` for the rest, and historical versions from `draft-ietf-jmap-object-history-04`
**[V abstracts]**. Inside documents, yrs keeps the ids of deleted items and the relay compacts the log
(`collab.md` §4.3.5). For sealed objects a destroy leaves a readable tombstone row; crypto-shredding (zeroing the
wrapped key, `e2ee:§5.5`) is a separate, later act.

**Clocks.** Never trust a client clock for authority: the server's order (state strings, relay sequence numbers)
decides last-writer-wins, and compare-and-swap makes the second writer see the first. A hybrid logical clock
(Kulkarni et al., 2014) orders one device's ops across restarts and clock jumps and labels edits. In `uhlc` 0.9 the
logical counter is 4 bits and `update_with_timestamp` refuses a timestamp more than 500 ms ahead of the local
clock by default **[V]** (`uhlc-readme.md`), which is a useful "your clock is wrong" signal but must not reject
server data. iTIP's DTSTAMP and JSCalendar's `updated` are client clocks by standard and serve only as
tie-breakers within one sequence number.

---

## 5. How the best products do it

`client.md` §3.1 already covers Fastmail's, Superhuman's, Notion's (SQLite on OPFS) and Figma's engines; this
table adds the rest and keeps only what bears on offline merging.

| Product | Local store and queue | Conflict model | What Kin takes | Source |
|---|---|---|---|---|
| **Fastmail** (JMAP) | IndexedDB in a SharedWorker acting as a local JMAP server; a log of `[type, account, id]` with create, update or destroy, each changed record storing a patch back to its last known server state | Last write wins, and every update is a patch, so edits to different properties both survive | The hybrid log and its squashing rules; patches against a stored base | **[V]** `$O/dl/web/fm-sync.txt`; `client.md` §3.1 |
| **Linear** | Whole workspace in IndexedDB; a `__transactions` table of unsent transactions reloaded at start; batches; client-generated UUIDs; a global, monotonically increasing `lastSyncId` | Server total order; last-writer-wins on `UpdateTransaction`; on a delta for a field with a pending local change the transaction's `original` is rebased and the local value kept; rejected transactions roll back | Total server order plus client rebase; the documented non-idempotent replay gap (4.2) is what Kin's idempotency extension closes | **[V]** `$O/dl/sync/linear-reverse.md:456-494, 1007-1010, 1207-1235, 1438-1478` (third-party study) |
| **Apple Notes, Reminders** | CloudKit records; Notes text is reported to use a CRDT-like structure **[R]** | Automatic merge for note text **[R]** | Nothing verifiable: the USENIX Security 2026 paper notes "no public description" of Apple's end-to-end encrypted collaborative constructions **[V sibling collab.md §4.2]** | — |
| **Things Cloud** | Local database per device; a custom web service, after trying Bonjour, MobileMe, Dropbox-style file sync and a git-inspired cross-platform framework they abandoned as over-ambitious (2010-2011); Fractus, their fine-grained text-sync engine; rewritten in Swift (2025-05-19) | Server-side merge of a history-based model; to-do relationships (projects, areas, tags) are the hard part; a to-do completed on one device and deleted on another is their own example of a conflict that needs a decision | Their warning: syncing a relational model through file sync is slow and fragile; relationships, not fields, cause the hard conflicts | **[V]** `$O/dl/apps/things-sync1.txt`, `things-sync2.txt`, `things-swift.txt` |
| **Gmail offline** | Chrome only, not Incognito; "Outbox" folder; days of mail configurable; attachments optional; syncs only while Chrome is open | Server wins | The outbox language; the honesty about when sync happens | **[V]** `$O/dl/apps/gmail-offline.txt` |
| **New Outlook** | Offline on by default; folders "Default and favorites"; 7, 30 (default), 90 or 180 days; outbox; most mail actions offline; calendar edits and contact edits not yet offline | Actions that are not available offline show an error or are reverted | Defaults and the list of what works offline | **[V]** `$O/dl/apps/outlook-offline.txt:165-230` |
| **Notion** | SQLite cache made a persistent store; pages "available offline" tracked with reasons in `offline_page` and `offline_action`; push per page channel; `lastDownloadedTimestamp` per page on reconnect | Pages marked for offline use are moved to a new CRDT data model for conflict resolution | The reasons table (section 3.3); CRDT only where content is edited | **[V]** `$O/dl/sync/notion-offline.txt` (2025-12-11) |
| **Obsidian Sync** | Files | Markdown merged with diff-match-patch; settings JSON merged key by key (local over remote); since 1.9.7 a per-device choice of "Automatically merge" or "Create conflict file" | Offer the choice for plain text in Files | **[V]** `$O/dl/sync/obsidian-sync.md:15-41` |
| **Dropbox** | Files | The last-saved version becomes the conflicted copy, named with "conflicted copy" and the date | The naming | **[V]** `dropbox-conflict.txt` |
| **Nextcloud** | Files; virtual files on macOS and Windows | Server version keeps the name; local becomes `name (conflicted copy <date>)`; no merge | Same, plus history | **[V sibling inspiration.md §4.2.7]** |
| **Syncthing** | Peer-to-peer files, version vectors **[R]** | Older modification time becomes `.sync-conflict-<date>-<time>-<modifiedBy>`; ties by device id; a deletion that wins against a modification keeps the modification as a conflict copy | "Delete wins, content survives"; not the clock-based choice of winner | **[V]** `syncthing-syncing.txt` |
| **Proton** | Mobile: Rust core shared by iOS and Android, full offline mode (2025-09-25); web: no offline **[R]** | Not published | The architecture precedent: one Rust core under end-to-end encryption | **[V]** `proton-new-apps.txt` |
| **EteSync / Etebase** | Collections with a sync token (`stoken`); items with an encrypted revision `{uid, meta, deleted, chunks}` and an `etag` | **Optimistic concurrency under end-to-end encryption**: the item's `etag` is the uid of its last saved revision (`mark_saved` sets `etag = content.uid`); a `transaction` fails as a whole when any one item's check fails; `deps` make a write depend on items it does not change; an `stoken` makes it collection-wide. The revision uid is the AEAD tag of the encrypted metadata, with the deleted flag and the chunk MACs as associated data; content is chunked by a rolling hash (16 to 64 KiB) and the chunk order shuffled | Option (b) of section 6 nearly as is: a client-computed revision id, compare-and-swap on it, dependencies, tombstones as revisions; a replay after success is detectable because the server's etag equals the new revision's uid | **[V]** `$O/dl/etebase-src/encrypted_models.rs:561-610, 818-899`, `online_managers.rs:640-760`; `$O/dl/sync/etebase-items.txt:542-790` |
| **Replicache** | Per-tab client, client groups sharing local data; mutations numbered per client; pull returns `lastMutationIDChanges` | Server-authoritative; rewind, apply the server patch, replay pending mutations; mutators written defensively for the state they find | The rebase model of section 4.4; exactly-once through a per-client high-water mark | **[V]** `replicache-how.txt:127-154` |
| **Zero** (Rocicorp) | Generally available since March 2026 (1.0; 1.12 now) | Mutators run on the client and again on the server, which records that a mutation ran; pending local effects are rolled back when the server's rows arrive; ids should be generated on the client and passed in | Client-generated ids passed into mutations | **[V]** `zero-status.txt`, `zero-writing.txt:55-65`, `zero-llms.txt:24` |
| **PowerSync** | Ordered upload queue in client SQLite; backend applies writes | Causal+ consistency by checkpoints; the client does not advance while its queue is non-empty, so a write stuck in the upload queue also holds back newer synced data | The failure mode to avoid (D8) | **[V]** `powersync-writes.txt`, `powersync-consistency.txt` |
| **ElectricSQL** | Read-path sync only | Four write patterns: online writes, optimistic state, shared persistent optimistic state, through-the-database sync | Confirms writes are the app's job on top of any read sync | **[V]** `electric-writes.txt` |
| **Jazz** | Now presented as a relational database running inside the backend, with a thin client or a local-first client for offline | v2 frames encryption differently from classic Jazz **[V sibling collab.md §3.6]** | Nothing to adopt while it is in flux | **[V]** `jazz.txt:101-348` |
| **Triplit** | AGPL-3.0, last client release 2025-07-31, co-founder joined Supabase | — | Unmaintained | **[V sibling collab.md §3.6]** |
| **automerge-repo** | Storage adapters (IndexedDB, Node FS) and network adapters (WebSocket, MessageChannel, BroadcastChannel) around Automerge documents | CRDT | The adapter split; 3.0 is being rebuilt on Subduction **[V sibling collab.md §3.7]** | **[V]** `automerge-repo.md` |
| **Yjs with y-indexeddb** | `IndexeddbPersistence(docName, ydoc)` persists a document in the browser for offline editing | CRDT | Kin keeps documents in its own SQLite store instead (one store, one key), with the same idea | **[V]** `y-indexeddb.md` |

### 5.1 The literature

| Work | What it says that matters here | Source |
|---|---|---|
| Kleppmann, Wiggins, van Hardenberg, McGranaghan, "Local-first software" (Ink & Switch, April 2019) | Seven ideals: no spinners; not trapped on one device; the network is optional; seamless collaboration; the long now; security and privacy by default; ultimate ownership and control. Kin meets the first, third and sixth with this design; the fifth through open export formats (`collab.md` §8.5) | **[V]** `$O/dl/sync/localfirst.txt:1-27` |
| Kleppmann, Mulligan, Gomes, Beresford, "A highly-available move operation for replicated trees", IEEE TPDS 33(7), 2021 | A tree CRDT with no cycles under concurrent moves, proved in Isabelle/HOL; bugs in Google Drive and Dropbox with concurrent moves | **[V]** `kleppmann-move.txt` |
| Wallace, "Realtime Editing of Ordered Sequences" (Figma blog, 2017-03-06) | Order by a fraction between 0 and 1 stored as a string; interleaving accepted; duplicate positions avoided by the server | **[V]** `figma-fractional.txt:94-113` |
| Kulkarni, Demirbas et al., hybrid logical clocks (Buffalo tech report 2014-04) | Timestamps close to physical time with a logical counter that preserves happened-before; `uhlc` implements them | **[V]** via `uhlc-readme.md` |
| RFC 6902, JSON Patch | An ordered list of `add`, `remove`, `replace`, `move`, `copy`, `test`, "applied sequentially", the whole patch failing on any error; `test` is a precondition; array positions by index, so concurrent inserts do not commute | **[V]** `$O/dl/misc/rfc6902.txt:158-181, 417-422` |
| RFC 7396, JSON Merge Patch | A partial object; `null` removes; arrays and non-objects are replaced whole ("it is not possible to patch part of a target that is not an object"); cannot set a value to `null` | **[V]** `rfc7396.txt:92-139, 186-193` |
| JMAP PatchObject (RFC 8620 §5.3) | Between the two: an unordered map of JSON Pointer paths to values; no paths into arrays; `null` resets or removes; no prefix overlap. Idempotent and path-local, which is what makes per-path three-way merging tractable | **[V]** `rfc/rfc8620.txt:1890-1940` |
| Knabenhans, Maradni, Troncoso, "End-to-End Encrypted Collaborative Documents", USENIX Security 2026 | An end-to-end encrypted broadcast plus a strongly convergent reconciliation mechanism suffices | **[V sibling collab.md §4.2]** |

---

## 6. The end-to-end encryption twist

A server that cannot read an object cannot apply a PatchObject to it, so for sealed objects merging moves to
the client. Three ways to organise that:

- **(a) Every object is a small CRDT document** with an encrypted update log, the machinery `collab.md` builds
  for documents; merges are automatic.
- **(b) Sealed versioned blobs with optimistic concurrency**: each write replaces the sealed payload under a
  compare-and-swap on a revision id; on conflict the client fetches the new version and merges three ways
  against the common ancestor it kept. Etebase works this way **[V]** (section 5).
- **(c) A split**: server-readable metadata stays on plain JMAP patch semantics, and only the sealed payload uses
  (a) or (b).

### 6.1 The three compared

Estimates use the sealed formats of `e2ee:§5` (a 104-byte header, small objects padded to 256 B, 1 KiB, 4 KiB
and so on, a 16-byte tag) and the measurements of `collab.md` §3.2. A contact is taken as 600 bytes of JSContact
JSON, an event as 1.5 KB **[E]**.

| | (a) CRDT per object | (b) Sealed versioned blob, compare-and-swap, client three-way merge | (c) Split: readable metadata plus a sealed payload |
|---|---|---|---|
| Storage per object at rest | Snapshot (CRDT overhead per map entry, roughly 20 to 40 bytes **[E]**) padded to 1 KiB or 4 KiB, **plus every update since the last compaction**: about 190 to 360 bytes each as a sealed relay record (`collab.md` §4.3.2 envelope, or a padded small object) | One padded version: a contact is about 1.1 KB (104 + 1,024 + 16); a 1.5 KB event pads to the 4 KiB class, about 4.2 KB **[E]**; plus a readable row of about 100 bytes; old versions only as the history policy keeps them | Readable row (100 to 300 bytes) plus the sealed part as (a) or (b) |
| Storage on the device | The same, plus the loaded CRDT state to read or index a record | The cached ciphertext; the **merge base costs nothing extra**: the cached server truth is the base, and each pending op's `inverse` holds the pre-image of the paths it changes (section 4.4) | As (b) |
| 10,000 contacts **[E]** | 10 to 40 MB, growing with edits until each object is compacted by some client | About 12 MB | About 12 to 14 MB |
| Complexity | High: a CRDT schema per type (JSON arrays become sequence CRDTs with different semantics), schema migrations inside CRDT state, a compaction duty per object, and either a second sync protocol beside JMAP or JMAP's `/changes` rebuilt on the relay | Medium: one generic per-path three-way merge, per-type rules (iTIP sequence, recurrence overrides, mailbox moves), a bounded retry loop | Medium: two simple paths, each the simplest possible for its data |
| Server-checked invariants | **None** (the server sees opaque updates): "a task is in at least one list", unique `uid`, no cycles cannot be enforced | Only on readable fields | **Yes**, on the readable part: cycles, name uniqueness through keyed name tags, list membership |
| Failure modes | Merges that are valid CRDT states and wrong records (two primary addresses, an event whose start and duration came from different edits); concurrent map writes decided by client-id order; tombstone growth; a buggy client's garbage merges everywhere and the server cannot refuse it | Livelock under contention (bounded retries, then a `conflict` state); a lost update if any writer skips the compare-and-swap (so the server must refuse unconditional writes to sealed types); last-writer-wins on one field loses a value (recorded in activity and history); the whole object is rewritten for a small change | Whatever is readable leaks; the two parts must be updated in one object write |
| JMAP fit | Poor: `/set` becomes "append update", `/get` returns a snapshot, per-property patches mean nothing | Good: `Foo/set` with `ifUnchangedBy: {"<id>": {"sealed/rev": "<base>"}}` (conditional-03), standard `/changes`, states and push | **Best**: readable properties are ordinary JMAP properties; the sealed payload is one more property |

### 6.2 Recommendation per data type

| Type | Readable part (server can patch and check) | Sealed part | Merge | Why |
|---|---|---|---|---|
| **Email** | The RFC 8621 §4.1.1 metadata set: `id`, `blobId`, `threadId`, `mailboxIds`, `keywords`, `size`, `receivedAt`, plus key references and retention flags (`e2ee:D4`) | Raw message, parsed document, summary: **immutable** | (c): plain patches on metadata; content never merges | Mail content does not change after delivery |
| **Draft** | As Email, plus `clientObjectId` and a soft `editingBy` lease | Draft body | (b), keep both on conflict | Rare; merging rich-text drafts is not worth it |
| **Mailbox** | `parentId`, `role`, `sortOrder`, counts | `name` | (c) | Folder names can be sensitive; the tree is the server's job |
| **FileNode** | `parentId`, type, padded `size`, `blobId`, `role`, `modified` (coarse), **`nameTag` = HMAC of the case-folded NFC name under a key of the folder's ring** | `name`, content chunks, thumbnails | (c): plain patches on the tree; content versions immutable; a content conflict makes a conflicted copy | Cycles and sibling uniqueness stay server-enforced: the server compares `nameTag`s and learns only equality inside one folder **[A]**. Names sealed, tree readable is `e2ee:D16` |
| **CalendarEvent** | `calendarIds`; by opt-in an alert schedule (times only) and free/busy spans | The JSCalendar object | (b), per-property three-way merge plus the iTIP rules of 4.7 | Fields are independent; scheduling needs a decider, which a CRDT does not give (`collab.md` D15) |
| **ContactCard** | `addressBookIds` | The JSContact object | (b) | As above |
| **Task** | `taskListIds` | The task, including `orderKey` | (b) plus fractional order keys | As above |
| **Note, Document** | FileNode metadata | yrs snapshot and update log | (a), on the document relay | Rich text edited on several devices is the CRDT case (`collab.md` §8.6) |
| **Settings, client-side rules, signatures** | ids | values | (b), one object per key | Independent keys |
| **Search index segments** | ids | immutable segments | none: the union of segments | `e2ee:D13` |
| **Epoch records, key shares** | Signed records (`e2ee:§5.7`) | the shares | A server-ordered chain, compare-and-swap on its head | Already specified |

The **revision id** for (b): `rev = base64url(SHA-256(sealed object bytes))[0..22]`, computed by the client and
checkable by the server, which also makes every version content-addressed for R17; each version records its
parent revision(s), so a merge has two parents. The server rule for sealed types: an update must carry
`ifUnchangedBy` on `rev` and name the current head among its parents, or it is refused. After an unknown
outcome the client fetches the object: a head equal to its own new `rev` means the write landed, which is
Etebase's property (its etag is the uid of the last saved revision **[V]**).

### 6.3 When an organisation turns on server access

In hosted mode the server's host agent is a reader of the rings and the data stays ciphertext at rest
(`e2ee:D2`); the owner confirmed hosted mode and a visible compliance key as the organisation's options. What
changes:

1. **The server can merge.** It applies standard JMAP PatchObjects from third-party clients to sealed objects by
   decrypting, patching, re-sealing and writing under the same compare-and-swap, using the same merge crate
   compiled natively. Standard JMAP and IMAP clients work again (and CalDAV, if Kin offers it).
2. **Server-side features return**: content search, rules over content, iTIP sending by the server (which then
   increments `sequence` itself), alerts with titles, document compaction and catch-up by the server
   (`collab.md` readable mode).
3. **More can be readable** if the organisation chooses `readableHeaders` (`e2ee:D4`): more of each object falls
   into the readable part of (c).

What does not change: **Kin's own clients keep one code path.** They always merge locally and write with
compare-and-swap; they learn from session capabilities which features the server offers (a vendor flag such as
`serverSchedules: true` tells the client not to compute `sequence` or send invitations itself **[A]**). The
merge code is one crate (`kin-merge`) used by the client in WASM, by the native shells and by the server's host
agent.

---

## 7. The interface

### 7.1 Sync status

One indicator in the app bar of every app, the same component everywhere, driven by the engine:

| State | Shown as | Copy |
|---|---|---|
| Online, nothing pending | Nothing, or a quiet check on hover | "All changes saved" |
| Sending | A small spinner after 1 s, never before | "Saving 3 changes…" |
| Offline | A cloud with a slash | "Offline. 12 changes saved on this device; they'll sync when you're back online" |
| Needs sign-in | Amber | "Sign in again to sync 12 changes" |
| Storage problem | Amber | "This device is out of space for Kin's offline copy" |
| Sync issues | Red dot with a count | "2 changes couldn't be saved. Review" |

Rules: no spinner between a click and a paint (the UI reads the local store); never block input on sync;
`navigator.onLine` only as a hint (`client.md` §3.2); a per-object "not yet saved to the server" marker on
anything that exists only locally (`client.md` §3.9).

### 7.2 Merge silently, or show two versions?

| Situation | Behaviour |
|---|---|
| Different fields of one object changed on two devices | Merge silently |
| The same field set to the same value | Silently |
| The same field set to different values (last writer wins) | Silently, plus an entry in the object's activity: "Your change to Phone replaced one made on Anna's iPad at 10:42", with "Restore theirs" |
| Concurrent edits of a note or document | Silently (CRDT); version history shows each device's state |
| A draft edited on two devices | Two drafts, a banner in the compose window: "Another version of this draft was saved on iPhone. Compare" |
| A binary file edited on two devices | A conflicted copy beside the original and a notification; "Compare" opens both, "Keep both" is the default |
| Plain text or Markdown in Files | Conflicted copy, with "Merge" offering a three-way text merge |
| Edit against delete | Apply the delete; the content goes to trash, history or a new draft; notify once |
| Recurrence change that orphaned an edited occurrence | Apply the series change; notify with the orphaned occurrence's details |

Never a modal at sync time; conflicts wait until the user looks at the object.

### 7.3 Undo

Each user action is an undo group (`client.md` §3.6). Undo before the op is sent deletes it from the queue and
recomputes; undo after it was sent queues the inverse as a new op with its own precondition. Undo is per
device: it never reaches into another device's history. Restoring an older version uses version history, not
undo.

### 7.4 The mail outbox

- An **Outbox** mailbox appears whenever something is queued: "Outbox (2): will send when you're back online".
- Each message shows its state (`queued`, `held` during the undo window, `sending`, `scheduled for 08:00`,
  `failed` with the reason), and offers "Edit", "Send now" when online, and "Cancel".
- "Undo send" works offline during the local hold and online through the server's hold (`jmap.md` §9.8).
- A message that failed for a permanent reason (recipient rejected, too large, not allowed to send as this
  address) moves back to Drafts with the reason at the top.
- Closing the last Kin window with mail in the outbox warns: "2 messages will send the next time you open Kin
  online" (the web cannot send with no page open; the desktop shell can).

### 7.5 Storage usage

Settings → Offline, per device: whether this device keeps an offline copy; per-app usage bars from the engine's
accounting against `estimate()`; the choices of section 10.3 (mail bodies: none, 7, 30, 90 days or all;
attachments: when opened or also for pinned items; calendars: range; files: pinned only, plus recent); whether
storage is persistent, with the browser's answer; "Remove downloaded files", "Rebuild offline copy" and, for
shared computers, "Don't keep anything on this device" (an in-memory store for the session).

### 7.6 Pinning

"Make available offline" on a mailbox, folder, file, notebook or calendar, with a progress ring and a badge when
done. The details panel lists the reasons it is offline (pinned by you, recent, favourite, part of a pinned
folder) from the `offline_reason` table, so unpinning a folder explains why a file inside stays.

### 7.7 Changes the server rejected

A **Sync issues** list, reached from the red dot and from Settings, durable across restarts:

| Field | Example |
|---|---|
| What | "Move of 3 messages to Projects" |
| Why, mapped from the SetError | `forbidden`: "You no longer have access to the shared mailbox Sales"; `overQuota`: "Your mailbox is full"; `notFound`: "The folder was deleted on another device"; `stale-epoch` after re-keying failed: "You were removed from this document" |
| When and where | "Made offline on this laptop, 21 Nov 16:05" |
| Actions | "Save a copy to my files" (for content), "Retry", "Request access", "Discard" |

Dependants (the messages filed into a mailbox whose creation failed) are grouped under their cause, not listed
one by one. Nothing is discarded without the user's action, except changes with no user content (a flag on a
message that was deleted), which are dropped with a line in the activity log.

---

## 8. Testing

### 8.1 Deterministic simulation of offline and online interleavings

Make the engine's core sans-I/O: a state machine that takes inputs (user ops, server responses, push events,
timers, "crash", "restart") and emits outputs (requests, store writes, UI events), with the clock, randomness,
storage and network behind traits. A simulator in Rust then runs N engines against a server model, or against
the real server crate with an in-memory store, under a seeded scheduler that delays, drops, duplicates and
reorders messages, partitions clients, and crashes and restarts any engine at any step, including between
"request sent" and "response received" and between two SQLite commits.

Properties, checked with `proptest` over random op sequences and schedules, and exhaustively for small
configurations (two clients, three ops each) with `stateright`:

| Property | Statement |
|---|---|
| Convergence | After quiescence every replica's view equals the server's state |
| No lost update | Every user op is applied, or superseded by a later write that is recorded in activity, or listed in Sync issues; never silently gone |
| Idempotent replay | For any crash point and any number of replays, the server state equals the state under exactly-once delivery |
| Exactly-once side effects | At most one EmailSubmission per draft; no two objects with the same natural key from one op |
| Tree invariants | No cycles; unique names per folder; nothing orphaned |
| Session guarantees | A device never sees its state strings go backwards and always reads its own writes |
| Round trip | Unknown fields in sealed payloads survive a write by an older client |
| Epoch monotonicity | No write under an epoch older than the newest the device has seen |

Async server code runs under `turmoil` (network simulation for Tokio) or `madsim` (a deterministic runtime); the
engine's internal handovers (leader change, worker restart) under `loom` or `shuttle`.

### 8.2 Fuzzing the merge functions

`bolero` with `arbitrary` generates objects of each type and three versions (base, local, remote). Properties:
`merge(b, a, b) = a`; `merge(b, b, c) = c`; `merge(b, a, a) = a`; the result validates against the type's schema;
the result is deterministic; no panic. Type-specific: after a recurrence change no override key is orphaned;
`sequence` never decreases; `taskListIds` is never empty; order keys stay unique after jitter.

### 8.3 Partition tests in headless browsers

The Chrome DevTools Protocol harness `client.md` already uses (Chrome 158, no npm) plus WebKit through
Playwright or Safari's WebDriver:

| Fault | How |
|---|---|
| Offline and back | `Network.emulateNetworkConditions` with `offline: true` |
| The unknown outcome | `Fetch.enable` at the response stage: let the request reach the server, then fail the response |
| The leader tab dies mid-request | `Target.closeTarget` while a request is in flight |
| Eviction | `Storage.clearDataForOrigin` between sessions |
| Quota pressure | A quota override for the origin **[R]**, then fill it |
| A service-worker update with ops pending | Deploy build N+1 while ops are queued |
| Clock skew | Virtual time and time-zone overrides (`Emulation.*`) |
| Several apps on one origin | Mail and Calendar windows sharing one engine; Safari containers as separate devices |

### 8.4 A Jepsen-style check of the sync protocol

Real clients (native engine binaries and headless browsers) against a real deployment (two server nodes,
Postgres, the backplane), with a nemesis that kills nodes, partitions clients from servers, pauses Postgres,
skews client clocks and restarts servers mid-request. Every client logs each op's invocation and completion
(`op_id`, natural key, start, end, outcome) into a history. A checker then verifies: no duplicate effect for any
`op_id` or natural key; every acknowledged op is reflected in the final state or explicitly superseded; each
object's accepted versions form a chain in which each version's parent was the head when it was accepted (or an
explicit merge with two parents); session guarantees; convergence. Jepsen (Clojure) can drive the nemesis; a
checker for these properties is a small Rust program (one to two thousand lines **[E]**), since there are no
multi-object transactions to analyse.

---

## 9. Rust/WASM building blocks

Versions, dates and licences from the crates.io API, saved in `$O/dl/crates/*.json` today and summarised with
`$O/scripts/crate.py` **[V]**. "Built here" means a sibling report compiled it for `wasm32-unknown-unknown` on this
machine today.

### 9.1 Storage

| Crate | Version (date) | Licence | `wasm32-unknown-unknown` | Verdict |
|---|---|---|---|---|
| `rusqlite` | 0.43.0 (2026-11-15) | MIT | Through `sqlite-wasm-rs` by default on wasm32 **[V sibling client.md README]**; built here at 0.41.1 **[M sibling client.md]** | **Use**: store, queue, FTS5 |
| `sqlite-wasm-rs` | 0.6.3 (2026-11-10) | MIT | Yes, with `sqlite3mc` or `sqlcipher` features for page encryption **[V README]**; built here at 0.5.5 **[M sibling]**. 0.6 needs `wasm-bindgen` 0.2.128 or later **[V sibling]** | **Use** |
| `sqlite-wasm-vfs` | 0.3.0 (2026-09-20) | MIT | `sahpool` VFS on OPFS **[V README]**; built at 0.2.0 **[M sibling]** | **Use** |
| `idb` | 0.6.5 (2025-12-29) | MIT/Apache-2.0 | "A futures based crate for interacting with IndexedDB on browsers using webassembly" **[V README]** | **Use** for the small key store only |
| `indexed_db_futures` | 0.6.4 (2025-05-11) | MIT | Yes **[R]** | Alternative |
| `indexed-db` | 0.4.2 stable; 0.5.0-alpha.1 (2025-03-29) | MIT OR Apache-2.0 | README: the only IndexedDB crate that works "under the multi-threaded executor of `wasm-bindgen`" **[V]** | Not needed (no WASM threads, `client.md` decision 7). `client.md` lists it as "0.5.0 (2026-05)"; the crates.io data I read shows the alpha above |
| `rexie` | 0.6.2 (2024-08-12) | MIT/Apache-2.0 | Yes | **Avoid**: its author recommends `idb` for new projects **[V README]** |
| `opfs` | 0.3.1 (2026-09-23) | MIT | OPFS on the web with a native fallback **[V README]** | Optional for the blob cache; `web-sys` directly is enough |

### 9.2 Structured data and CRDTs

| Crate | Version (date) | Licence | wasm32 | Verdict |
|---|---|---|---|---|
| `yrs` | 0.28.2 (2026-11-19) | MIT | Built here **[M sibling collab.md]**; 98 KB brotli | **Use** for notes and documents (owner-confirmed core) |
| `loro` | 1.18.0 (2026-11-16) | MIT | Built here; 595 KB brotli **[M sibling]** | Watch; its movable tree is the option for outliners |
| `automerge` | 0.12.0 (2026-09-16) | MIT | Built with `wasm` **[M sibling]** | No |
| `json-patch` | 5.0.0 (2026-11-04) | MIT/Apache-2.0 | Pure Rust **[R]** | Import and export only; the JMAP PatchObject is its own type in `kin-proto` |
| `similar` | 3.2.1 (2026-10-24) | Apache-2.0 | Pure Rust **[R]** | Text diffs for draft comparison and for turning outside Markdown edits into CRDT ops |
| `diff-match-patch-rs` | 0.5.1 (2025-07-12) | MIT OR Apache-2.0 | **[R]** | Only if Obsidian-style patch merges are wanted |

### 9.3 Clocks and ordering

| Crate | Version (date) | Licence | wasm32 | Verdict |
|---|---|---|---|---|
| `uhlc` | 0.9.0 (2026-01-12) | **EPL-2.0 OR Apache-2.0** (take Apache-2.0) | `no_std` mode with `default-features = false` **[V README]**; the default clock is `SystemTime::now()`, which does not work on `wasm32-unknown-unknown` **[R]**, so build with `HLCBuilder` and a `js_sys::Date::now()` clock | Usable; a 60-line in-house HLC is the alternative, and needs no 500 ms drift rule |
| `fractional_index` | 2.0.2 (2024-09-17) | MIT | Pure Rust **[R]**; `FractionalIndex::new_between(a, b)` **[V README]** | Usable; add jitter for sealed keys |
| `lexorank` | 2.0.0 (2023-04-27) | Non-standard licence **[V crates.io]** | — | Avoid |

### 9.4 Testing

| Crate | Version (date) | Licence | Use |
|---|---|---|---|
| `proptest` | 1.12.0 (2026-10-10) | MIT OR Apache-2.0 | Random op sequences and schedules |
| `stateright` | 0.31.0 (2025-07-27) | MIT | Exhaustive model checking of small configurations |
| `bolero` | 0.13.7 (2026-10-03) | MIT | Merge fuzzing (libFuzzer, AFL, Kani back ends **[R]**) |
| `arbitrary` | 1.5.0 (2026-10-06) | MIT OR Apache-2.0 | Generators |
| `turmoil` | 0.7.2 (2026-04-24) | MIT | Network simulation for Tokio servers |
| `madsim` | 0.2.34 (2025-10-11) | Apache-2.0 | Deterministic async runtime (alternative) |
| `shuttle` | 0.9.10 (2026-11-05) | Apache-2.0 | Randomised concurrency testing |
| `loom` | 0.7.3 (2026-11-08) | MIT | Exhaustive concurrency permutations |
| `wasm-bindgen-test` | 0.3.80 (2026-10-30) | MIT OR Apache-2.0 | Engine tests in headless browsers |

### 9.5 `web-sys` bindings for the platform APIs

`web-sys` 0.3.107 (2026-10-30) documentation on docs.rs, checked with `$O/scripts/websys2.py` **[V]**; browser
support from BCD **[V]**.

| API | Browsers | In `web-sys` 0.3.107 | Kin |
|---|---|---|---|
| OPFS `getDirectory` | Chrome 86 (Android 109), Firefox 111, Safari 15.2 | `StorageManager::get_directory`, stable | Yes |
| `FileSystemSyncAccessHandle` (dedicated workers only) | Chrome 102 (Android 109), Firefox 111, Safari 15.2 | Stable; `create_sync_access_handle_with_options` unstable | Through `sqlite-wasm-vfs` |
| `persist()`, `estimate()` | Everywhere (Safari 15.2 and 17) | Stable | Yes |
| Storage Buckets | Chromium 122 only | Absent | No |
| **Web Locks** (`LockManager`, `navigator.locks`) | Chrome 69, Firefox 96, Safari 15.4 | **Unstable**: needs `--cfg=web_sys_unstable_apis` | Leader election (`client.md` §3.4) |
| BroadcastChannel | Everywhere | Stable | Yes |
| SharedWorker | Chrome 5, Chrome Android 148, Firefox 29, Safari 16 | Stable | Optional switchboard |
| **Background Sync** (`SyncManager`) | Chromium 49 only | **Absent** | No (D17) |
| **Periodic Background Sync** | Chromium 80 only, experimental | **Absent** | No |
| **Background Fetch** | Chromium 74 only, experimental | **Absent** | Later, with capability URLs instead of tokens |
| **Badging** (`setAppBadge`, `clearAppBadge`) | Chrome 81 desktop, Safari 17 (installed, macOS), iOS 16.4 (Home Screen); not Chrome Android | **Absent** | A hand-written `#[wasm_bindgen] extern` binding |
| **Launch queue** (`launch_handler`, `file_handlers`) | Chrome 102 desktop | **Absent** | Hand-written binding |
| Push, Notification | Chrome 42, Firefox 44, Safari 16 (macOS 13+), iOS 16.4 in Home Screen apps; neither in WKWebView nor the Android WebView | Stable | In the service worker |
| WebAuthn PRF | Chrome 116, Firefox 139 (Android 149), Safari 18 | `AuthenticationExtensionsPrfInputs`, `…Outputs`, `…Values` present | Unlock tier 1 |

So the brief's assumption is half right: Web Locks needs the unstable flag, and Background Sync, Periodic
Background Sync, Background Fetch, Badging and the launch queue have **no `web-sys` bindings at all**. Each is a
few lines of `wasm-bindgen` extern declarations if wanted.

### 9.6 Should the service worker be Rust/WASM?

**A small generated JavaScript file, with Rust/WASM only where crypto is needed.**

- A service worker's script must be JavaScript; WASM can only be loaded from it. Browsers stop idle service
  workers and start them again for each navigation or push **[R]**, so a WASM service worker instantiates its
  module on the navigation path every time; static routing removes some of that cost on Chrome 123+ and Safari
  27+ only.
- `import()` is not allowed in service workers **[R]**, so code must be imported statically at start. Import the
  small `wasm-bindgen` glue (`--target web`) statically, and call its `init()` only inside the `push` and
  `notificationclick` handlers (the `.wasm` comes from the build cache, compiled inside `waitUntil`). The
  navigation path then stays pure JavaScript. The service worker's CSP must allow `'wasm-unsafe-eval'`.
- What remains in JavaScript is about two hundred generated lines of tables and cache calls with no logic of its
  own; the routes and precache lists come from `kin-app.json`, and the sealed-summary opening is the engine's own
  Rust code compiled to WASM.

This keeps the owner's rule in substance ("everything else stays Rust/WASM"): no hand-written logic in
JavaScript. The strongest alternative, a Rust service worker with a ten-line JavaScript loader, loses on start-up
cost and gains nothing, since the service worker never touches JMAP or the store (`client.md` §4).

---

## 10. Deliverables

### 10.1 The suite app manifest (`kin-app.json`, format 1)

A complete example for Mail. Strings in `%…%` resolve from `l10n/<locale>.ftl`. Domains are placeholders.

```json
{
  "$schema": "https://kin.example/schemas/kin-app/1.json",
  "manifestVersion": 1,
  "id": "com.cartertech.kin.mail",
  "version": "0.4.0",
  "kind": "first-party",
  "publisher": { "name": "Kin project", "url": "https://kin.example", "did": "did:kith:…" },
  "name": "%app-name%",
  "shortName": "%app-short-name%",
  "description": "%app-description%",
  "defaultLocale": "en",
  "l10n": { "format": "fluent", "dir": "l10n", "locales": ["en", "de", "fr", "es", "ja"] },
  "icons": [
    { "src": "icons/mail.svg", "sizes": "any", "purpose": "any" },
    { "src": "icons/mail-maskable-192.png", "sizes": "192x192", "purpose": "maskable" },
    { "src": "icons/mail-maskable-512.png", "sizes": "512x512", "purpose": "maskable" },
    { "src": "icons/mail-mono.svg", "sizes": "any", "purpose": "monochrome" }
  ],
  "theme": { "color": "token:color.brand.mail", "background": "token:color.surface.base" },
  "routes": {
    "base": "/mail/",
    "start": "/mail/inbox",
    "table": [
      { "path": "/mail/:mailbox", "view": "mailbox" },
      { "path": "/mail/m/:emailId", "view": "message" },
      { "path": "/mail/compose", "view": "compose" },
      { "path": "/mail/search", "view": "search" }
    ]
  },
  "navigation": [
    { "id": "inbox", "label": "%nav-inbox%", "route": "/mail/inbox", "icon": "icons/inbox.svg" },
    { "id": "compose", "label": "%nav-compose%", "route": "/mail/compose", "icon": "icons/compose.svg", "shortcut": true },
    { "id": "search", "label": "%nav-search%", "route": "/mail/search", "icon": "icons/search.svg", "shortcut": true }
  ],
  "install": {
    "installable": true,
    "display": "standalone",
    "displayOverride": ["window-controls-overlay"],
    "launch": { "clientMode": ["focus-existing", "auto"] },
    "categories": ["productivity", "email"],
    "screenshots": [
      { "src": "shots/inbox-wide.png", "sizes": "1280x800", "formFactor": "wide", "label": "%shot-inbox%" },
      { "src": "shots/inbox-narrow.png", "sizes": "750x1334", "formFactor": "narrow", "label": "%shot-inbox%" }
    ]
  },
  "handlers": {
    "protocols": [ { "scheme": "mailto", "route": "/mail/compose?to=%s" } ],
    "files": [ { "route": "/mail/import", "accept": { "message/rfc822": [".eml"] }, "launchType": "single-client" } ],
    "share": {
      "route": "/mail/share", "method": "POST", "enctype": "multipart/form-data",
      "params": { "title": "subject", "text": "body", "url": "link",
                  "files": [ { "name": "attachments", "accept": ["*/*"] } ] }
    }
  },
  "data": {
    "types": [
      { "type": "Mailbox", "access": "readwrite" },
      { "type": "Email", "access": "readwrite" },
      { "type": "Thread", "access": "read" },
      { "type": "EmailSubmission", "access": "create" },
      { "type": "Identity", "access": "read" },
      { "type": "ContactCard", "access": "read", "purpose": "%purpose-autocomplete%" }
    ],
    "capabilities": {
      "required": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail", "urn:ietf:params:jmap:submission"],
      "optional": ["urn:ietf:params:jmap:conditional", "urn:ietf:params:jmap:webpush-vapid",
                   "https://kin.example/ns/jmap/idempotency", "https://kin.example/ns/jmap/sealed-mail",
                   "https://kin.example/ns/jmap/client"]
    },
    "push": ["Email", "Mailbox", "EmailDelivery"]
  },
  "permissions": [
    { "id": "mail.read", "scope": "kin.mail.read",
      "actions": ["Mailbox.readItems", "Email.get", "Email.query"],
      "keyrings": ["account", "mailbox:*"], "reason": "%perm-mail-read%", "required": true, "grant": "account" },
    { "id": "mail.write", "scope": "kin.mail.write", "actions": ["Email.set", "Mailbox.set"],
      "keyrings": ["account", "mailbox:*"], "reason": "%perm-mail-write%", "required": true, "grant": "account" },
    { "id": "mail.send", "scope": "kin.mail.send", "actions": ["EmailSubmission.create", "Identity.sendAs"],
      "reason": "%perm-mail-send%", "required": true, "grant": "account" },
    { "id": "contacts.read", "scope": "kin.contacts.read", "actions": ["ContactCard.get", "ContactCard.query"],
      "keyrings": ["addressbook:*"], "reason": "%perm-contacts-read%", "required": false, "grant": "account" }
  ],
  "network": { "allowedOrigins": [], "devOrigins": [], "reason": null },
  "offline": {
    "precache": ["mail.wasm", "mail.css", "sanitizer.wasm", "fonts/*.woff2", "icons/*"],
    "sync": [
      { "type": "Mailbox", "select": "all", "parts": ["metadata"], "priority": 0 },
      { "type": "Identity", "select": "all", "parts": ["metadata"], "priority": 0 },
      { "type": "Email", "select": "all", "parts": ["metadata"], "priority": 10 },
      { "type": "Email", "select": { "any": [ { "receivedWithinDays": 365 } ] }, "parts": ["summary"],
        "formFactor": "mobile", "priority": 15 },
      { "type": "Email", "select": "all", "parts": ["summary"], "formFactor": "desktop", "priority": 15 },
      { "type": "Email",
        "select": { "any": [ { "receivedWithinDays": 30 }, { "flagged": true }, { "draft": true },
                             { "opened": true }, { "pinned": true } ] },
        "parts": ["content"], "budget": { "desktop": "500MB", "mobile": "150MB" }, "evict": "lru", "priority": 20 },
      { "type": "Email", "select": { "opened": true }, "parts": ["attachments"],
        "budget": { "desktop": "1GB", "mobile": "200MB" }, "evict": "lru", "priority": 40 },
      { "type": "ContactCard", "select": "all", "parts": ["metadata"], "priority": 30 }
    ],
    "userOptions": [
      { "id": "bodies", "label": "%opt-bodies%", "choices": ["none", "7d", "30d", "90d", "all"], "default": "30d" },
      { "id": "attachments", "label": "%opt-attachments%", "choices": ["opened", "opened+pinned"], "default": "opened" }
    ],
    "pinnable": ["Mailbox", "Thread"],
    "requiresPersist": true,
    "background": ["send-outbox", "prefetch"]
  },
  "contributes": {
    "shell.command": [ { "id": "mail.compose", "label": "%cmd-compose%", "route": "/mail/compose", "keys": "c" } ],
    "shell.search": [ { "id": "mail.search", "types": ["Email"] } ],
    "settings.page": [ { "id": "mail.settings", "label": "%settings-mail%" } ]
  },
  "extensionPoints": {
    "mail.message.toolbar": { "context": "MessageRef", "requires": "mail.message.current" },
    "mail.message.sidebar": { "context": "MessageRef", "requires": "mail.message.current" },
    "mail.compose.toolbar": { "context": "DraftRef", "requires": "mail.compose.current" }
  },
  "settings": {
    "schema": {
      "$schema": "https://json-schema.org/draft/2020-12/schema",
      "type": "object",
      "properties": {
        "undoSendSeconds": { "type": "integer", "minimum": 0, "maximum": 30, "default": 10,
                             "x-kin-scope": "user", "x-kin-lockable": true },
        "remoteContent": { "enum": ["ask", "trusted-senders", "never"], "default": "ask",
                           "x-kin-scope": "user", "x-kin-lockable": true },
        "offlineBodies": { "enum": ["none", "7d", "30d", "90d", "all"], "default": "30d", "x-kin-scope": "device" }
      }
    }
  },
  "requires": { "kin": ">=0.4 <0.6", "apps": { "com.cartertech.kin.contacts": ">=0.3" } },
  "entry": { "module": "mail.wasm", "styles": ["mail.css"] },
  "modes": {
    "sealed": { "supported": true, "degrades": ["server-search", "server-rules-on-content", "server-alert-titles"] },
    "hosted": { "supported": true }
  }
}
```

The JSON Schema (`kin-app/1.json`), in outline:

| Path | Type and rule |
|---|---|
| `manifestVersion` | const `1`, required |
| `id` | string, reverse-DNS pattern `^[a-z][a-z0-9]*(\.[a-z0-9-]+){2,}$`, required, immutable across versions |
| `version` | SemVer 2.0 string, required |
| `kind` | `first-party` or `third-party`, required |
| `publisher` | object `{name, url, did}`; `did` required for third-party |
| `name`, `shortName`, `description` | `%key%` references or literal strings; `shortName` ≤ 12 characters after resolution |
| `defaultLocale`, `l10n` | BCP 47 tag; `{format: "fluent", dir, locales[]}` |
| `icons[]` | `{src, sizes, purpose: any \| maskable \| monochrome}`; at least one `any` and one 512 px `maskable` if installable |
| `theme` | `{color, background}`: hex or `token:` references |
| `routes` | `{base: "/<segment>/", start, table[{path, view}]}`; `start` inside `base`; `base` unique across installed apps and never `/` |
| `navigation[]` | `{id, label, route, icon, shortcut?}`; at most four with `shortcut` |
| `install` | `{installable, display, displayOverride[], launch {clientMode[]}, categories[], screenshots[]}`; forbidden for third-party |
| `handlers` | `{protocols[{scheme, route}], files[{route, accept{mime: ext[]}, launchType}], share{route, method, enctype, params}}`; every route inside `base`; forbidden for third-party |
| `data` | `{types[{type, access, purpose?}], capabilities {required[], optional[]}, push[]}` |
| `permissions[]` | `{id, scope, actions[], keyrings[]?, reason, required, grant: account \| resource \| context}` |
| `network` | `{allowedOrigins[], devOrigins[], reason}`; first-party must be empty; third-party: https origins only, `reason` required when not empty |
| `offline` | `{precache[], sync[{type, select, parts[], formFactor?, budget?, evict?, priority}], userOptions[], pinnable[], requiresPersist, background[]}` |
| `contributes` | map from extension-point id to an array of contributions |
| `extensionPoints` | map from id to `{context, requires}` |
| `settings.schema` | a JSON Schema 2020-12 object; `x-kin-scope` required on every property |
| `requires` | `{kin: <semver range>, apps: {<id>: <range>}}` |
| `entry` | first-party `{module, styles[]}`; third-party `{url, integrity}` with `url` on the user-content origin |
| `modes` | `{sealed {supported, degrades[]}, hosted {supported, degrades[]}}` |

A third-party package also carries `kin-app.sig`: `{"package": "sha256:<hex>", "signer": "did:kith:…#<device>",
"alg": "Ed25519", "sig": "<base64url>"}`, verified against the signer's key event log (section 2.8).

### 10.2 The Web App Manifest generated from it

What the build writes to `/mail/manifest.webmanifest` for the English default (paths shortened; icons are
served from stable paths, because Chrome shows the user a confirmation when an installed app's name or icons
change **[R]**):

```json
{
  "id": "/mail/",
  "name": "Kin Mail",
  "short_name": "Mail",
  "description": "Mail for your Kin workspace",
  "lang": "en",
  "dir": "auto",
  "start_url": "/mail/inbox",
  "scope": "/mail/",
  "display": "standalone",
  "display_override": ["window-controls-overlay"],
  "theme_color": "#1f6feb",
  "background_color": "#ffffff",
  "icons": [
    { "src": "/mail/icons/mail.svg", "sizes": "any", "type": "image/svg+xml", "purpose": "any" },
    { "src": "/mail/icons/mail-maskable-192.png", "sizes": "192x192", "type": "image/png", "purpose": "maskable" },
    { "src": "/mail/icons/mail-maskable-512.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable" },
    { "src": "/mail/icons/mail-mono.svg", "sizes": "any", "type": "image/svg+xml", "purpose": "monochrome" }
  ],
  "shortcuts": [
    { "name": "Compose", "url": "/mail/compose", "icons": [ { "src": "/mail/icons/compose-96.png", "sizes": "96x96" } ] },
    { "name": "Search", "url": "/mail/search", "icons": [ { "src": "/mail/icons/search-96.png", "sizes": "96x96" } ] }
  ],
  "protocol_handlers": [ { "protocol": "mailto", "url": "/mail/compose?to=%s" } ],
  "file_handlers": [
    { "action": "/mail/import", "accept": { "message/rfc822": [".eml"] }, "launch_type": "single-client" }
  ],
  "share_target": {
    "action": "/mail/share", "method": "POST", "enctype": "multipart/form-data",
    "params": { "title": "subject", "text": "body", "url": "link",
                "files": [ { "name": "attachments", "accept": ["*/*"] } ] }
  },
  "launch_handler": { "client_mode": ["focus-existing", "auto"] },
  "categories": ["productivity", "email"],
  "screenshots": [
    { "src": "/mail/shots/inbox-wide.png", "sizes": "1280x800", "type": "image/png", "form_factor": "wide", "label": "Inbox" },
    { "src": "/mail/shots/inbox-narrow.png", "sizes": "750x1334", "type": "image/png", "form_factor": "narrow", "label": "Inbox" }
  ]
}
```

The same step emits `/mail/sw.js` (precache list and routes), the CSP for `/mail/index.html`, the Tauri window,
deep-link and file-association entries, the MSIX and TWA inputs for the hosted service, and the Fluent bundles.

### 10.3 The offline data policy, per app

Defaults when offline is on (installed apps and native shells by default; one click in a browser tab). Budgets
are caps, scaled down to the device's `estimate()`. Numbers marked as `client.md`'s are its defaults **[V sibling]**;
the rest are proposals **[A]**.

| App | Always on the device | Content by default | User choices | Budget desktop / mobile | Large items | Sealed-mode notes | Not available offline |
|---|---|---|---|---|---|---|---|
| **Mail** | Mailboxes, identities, settings, metadata of every message; sealed summaries of every message on desktop, of the last 12 months on mobile; full-text index of what is cached (plus synced index segments, `e2ee:D13`) | Bodies of the last 30 days, flagged, drafts, opened, pinned threads (`client.md` §3.5) | Bodies: none, 7, 30, 90 days, all; attachments: when opened, or also for pinned | Bodies 500 MB / 150 MB; attachments 1 GB / 200 MB (`client.md`) | Attachments range-read by chunk from the sealed message, cached as ciphertext | A 1 KiB summary per message is about 100 MB per 100,000 messages **[E, e2ee:§6.6]**, hence the mobile window | Search outside the cache; snooze wake-ups (server); images not fetched before (R4); sending (queued) |
| **Calendar** | Calendars, settings, every event from 12 months back to 24 months ahead, recurring series whole | Same | Range back: 3, 12, 24 months, all | Automatic (a few MB) | Event attachments on demand | Alerts need the readable alert schedule, or fire only while Kin is open (owner question 4) | Others' free/busy, room booking, sending invitations (queued) |
| **Contacts** | All personal and shared address books; photos as thumbnails of at most 10 KB | Same | Include full photos | Automatic | — | — | Directory search beyond what is cached |
| **Tasks** | All lists and open tasks; completed tasks of the last 90 days | Same | Keep all completed | Automatic | Attachments on demand | — | — |
| **Notes** | All notebooks: snapshot plus tail of each note | Same; images as thumbnails, full size for opened or pinned notebooks | Full images for all | Images 200 MB / 50 MB | — | Edits queue as sealed updates under the current epoch | — |
| **Files** | The whole tree's metadata, names decrypted locally; thumbnails of folders opened in the last 30 days | Pinned items (with descendants), plus recently opened files | Pin and unpin; size of the recent cache | Recent 2 GB / 500 MB; pinned bounded only by quota, with a warning above 10% of free space | 1 MiB chunks, resumable both ways; downloads streamed to OPFS | Cached chunks stay ciphertext | Unpinned content; creating public links; previews of uncached files |
| **Docs** | Recently opened (14 days) and pinned documents: snapshot plus tail | Same | Pin | Automatic | Embedded images as in Files | As Notes | Documents never opened on this device |
| **Shell** | Accounts, session state, keys (section 3.4), outbox, op log, Sync issues, offline reasons | — | "Don't keep anything on this device" | — | — | — | — |

### 10.4 The mutation-queue protocol

**Client data model** (SQLite, same database as the replica; extends `client.md`'s `pending_op`):

```sql
CREATE TABLE op (
  seq         INTEGER PRIMARY KEY,           -- local enqueue order
  op_id       BLOB NOT NULL UNIQUE,          -- 16 random bytes, fixed for the op's life
  principal   TEXT NOT NULL,                 -- did:kith of the signed-in user
  account     TEXT NOT NULL,
  type        TEXT NOT NULL,                 -- JMAP type
  target      TEXT NOT NULL,                 -- server id or local id ("~L42")
  kind        INTEGER NOT NULL,              -- create, update, destroy, submit, upload, relay, intent
  patch       BLOB,                          -- PatchObject, or a reference to a sealed payload
  inverse     BLOB,                          -- pre-image of every patched path: the merge base
  base_rev    TEXT,                          -- sealed objects: revision the op was made against
  natural_key TEXT,                          -- Message-ID, uid, clientObjectId, parent + nameTag
  deps        BLOB,                          -- op_ids that must be acked first
  batch_key   BLOB,                          -- idempotency key of the carrying request; NULL while queued
  state       INTEGER NOT NULL,              -- queued, inflight, unknown, acked, conflict, rejected
  attempts    INTEGER NOT NULL DEFAULT 0,
  next_try_at INTEGER,
  hlc         BLOB NOT NULL,                 -- local ordering and labels only
  undo_group  INTEGER,
  fmt         INTEGER NOT NULL,              -- op format version
  last_error  TEXT
);
CREATE TABLE batch (key BLOB PRIMARY KEY, created_at INTEGER, first_sent_at INTEGER,
                    request BLOB NOT NULL /* exact bytes */, state INTEGER);
CREATE TABLE id_map (account TEXT, type TEXT, local_id TEXT, server_id TEXT,
                     PRIMARY KEY (account, type, local_id));
CREATE TABLE sync_issue (id INTEGER PRIMARY KEY, op_id BLOB, cause_op BLOB, what TEXT, why TEXT,
                         set_error TEXT, made_at INTEGER, device TEXT, state INTEGER);
CREATE TABLE offline_reason (type TEXT, id TEXT, reason TEXT, origin_id TEXT, added_at INTEGER,
                             PRIMARY KEY (type, id, reason, origin_id));
```

**States**: `queued` → `inflight` → `acked`; `inflight` → `unknown` (no response) → `inflight` again (same batch)
or `acked` (observed) or `queued` (observed absent); `inflight` → `conflict` (`stateMismatch`) → `queued` after
rebase, or stays `conflict` when the type's policy asks the user; `inflight` → `rejected` (permanent SetError,
becomes a Sync issue, dependants follow).

**Client procedure**

1. *Enqueue*: one transaction writes the op, squashes it into a `queued` op on the same target if any, updates
   the view rows, and publishes the change to every window.
2. *Schedule* (on enqueue, reconnect, backoff timer): choose ready ops (state `queued`, deps acked, `next_try_at`
   passed); group by type into separate `Foo/set` calls; respect `maxCallsInRequest` and `maxObjectsInSet`; attach
   `ifUnchangedBy` from each op's `inverse` (or `{"sealed/rev": base_rev}`); then in one transaction create the
   batch with a new key and the exact bytes and mark the ops `inflight`; then send.
3. *Send*: `POST` to `apiUrl` with `Idempotency-Key` and the same key as the request's `idempotencyKey`
   property (WebSocket: the property only), only if the session advertises the idempotency capability.
4. *Response*: one transaction per response: `created` → `id_map` and local-id rewrite; `updated`, `destroyed`
   → `acked`; `notUpdated`/`notCreated`/`notDestroyed` → classify (table below); new states and returned
   objects → truth; views recomputed.
5. *No response*: mark the batch's ops `unknown`. If the key is within `retentionSeconds` of `first_sent_at`,
   resend the stored bytes. Otherwise reconcile by observation (section 4.2) op by op.
6. *Rebase* on `/changes` or `stateMismatch`: section 4.4, then a new batch.

| SetError or condition | Class | Action |
|---|---|---|
| network error, HTTP 5xx, 429, `serverUnavailable` | transient | Backoff 1 s × 2^n with jitter, cap 5 min; same batch |
| `stateMismatch` (`ifUnchangedBy` failed) | conflict | Fetch `failed` ids, rebase, requeue; after 5 rounds on one object, `conflict` |
| `notFound` on destroy | done | `acked` |
| `notFound` on update | edit against delete | D14 policy per type |
| `alreadyExists` with `existingId` on a create | probably our earlier create | Compare natural keys; same → map and `acked`; different → rename or Sync issue |
| `forbidden`, `stale-epoch` | access changed | Re-seal and retry if still a reader, else Sync issue with "Save a copy" |
| `overQuota`, `tooLarge`, `invalidProperties`, `invalidPatch` | permanent | Sync issue |
| `requestTooLarge` | client | Split the batch |
| idempotency key reused (HTTP 422) | bug | Log; new key for a rebuilt batch |
| key in progress (HTTP 409) | transient | Wait 2 s and resend |

**Server obligations**

1. The idempotency capability (section 4.2): per-call records in the effect's transaction; 7-day retention.
2. `urn:ietf:params:jmap:conditional`: `ifUnchangedBy` and `atomic` on every `/set`.
3. Sealed types: refuse an update without `ifUnchangedBy` on `sealed/rev`; the new version names the head among
   its parents.
4. One live `EmailSubmission` per `emailId`.
5. `clientObjectId` unique per account and type; duplicates answered with `alreadyExists` and `existingId`.
6. Change log kept for the promised offline horizon (90 days proposed); `cannotCalculateChanges` after it.
7. The `client` capability with `minClientBuild` and accepted `opFormats`.

**A request on the wire**

```json
POST /jmap/api   Idempotency-Key: "q3mV0sVZ2a1wQe9Kc4b1xA"
{
  "using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail",
            "urn:ietf:params:jmap:conditional", "https://kin.example/ns/jmap/idempotency"],
  "idempotencyKey": "q3mV0sVZ2a1wQe9Kc4b1xA",
  "methodCalls": [
    ["Email/set", {"accountId": "A", "update": {"M1": {"keywords/$seen": true}}}, "0"],
    ["Email/set", {"accountId": "A",
       "ifUnchangedBy": {"M2": {"mailboxIds": {"INBOX": true}}},
       "update": {"M2": {"mailboxIds": {"ARCHIVE": true}}}}, "1"],
    ["ContactCard/set", {"accountId": "A",
       "ifUnchangedBy": {"C7": {"sealed/rev": "Yp3qY2xa0bC9dE1fG2hI3j"}},
       "update": {"C7": {"sealed": {"blobId": "B91…", "rev": "k9QmN0pR1sT2uV3wX4yZ5a",
                                    "parents": ["Yp3qY2xa0bC9dE1fG2hI3j"]}}}}, "2"]
  ]
}
```

A replay of this request inside the retention returns the three recorded responses with `"kin:replayed": true`;
if call 2 had not committed before a crash, it runs now, and its precondition still protects it.

### 10.5 The conflict-resolution table

| Data type | Conflict | Detected by | Policy | The user sees |
|---|---|---|---|---|
| Mail | Different keywords | — | Both apply | Nothing |
| Mail | Same keyword, opposite values | Server order | Last arrival wins | Nothing |
| Mail | Labels added or removed on different mailboxes | — | Both apply | Nothing |
| Mail | Move against move | `ifUnchangedBy` on `mailboxIds` | Later move wins | A notice if the other move was to Trash or Junk |
| Mail | Flag or move against a destroyed message | `notFound` | Delete wins; op dropped | A line in activity |
| Mail | Draft edited on two devices | `sealed/rev` compare-and-swap | Keep both drafts | Banner and both drafts |
| Mail | Draft edited against draft deleted | `notFound` | Edit kept as a new draft | Notice |
| Mail | Send against draft deleted elsewhere | Missing draft | Recreate from the local copy and send | Notice |
| Mail | The same draft sent from two devices | One live submission per `emailId` | Second refused, treated as sent | Nothing |
| Mail | Messages filed into a mailbox deleted elsewhere | Parent `notFound` | Messages stay where they were | Sync issue, grouped |
| Files | Rename against rename | Server order | Last writer wins | Activity entry |
| Files | Rename or move against a sibling with that name | `alreadyExists`, `existingId` | Suffix " (2)"; client-chosen in sealed mode | Notice |
| Files | Move against move to different parents | Server order | Last writer wins | Activity entry |
| Files | Moves that would form a cycle | `invalidProperties` (beneath itself) | Later move dropped | Sync issue |
| Files | Create or move into a folder deleted elsewhere | Parent `notFound` | Nearest surviving ancestor | Notice |
| Files | Content against content | `blobId` compare-and-swap | Conflicted copy beside the original; both versions in history; text files offer a merge | Notification |
| Files | Content against move to Trash | Node in Trash | New version stored on the trashed file | Notice with "Restore" |
| Files | Content against permanent delete | `notFound` | Recovered copy in the old folder | Notice |
| Calendar | Different properties | Per-path three-way merge | Merge | Nothing |
| Calendar | Same property | Server order | Last writer wins | Activity entry |
| Calendar | Overrides of different occurrences | Per key | Merge | Nothing |
| Calendar | Series rule or start change against an edited occurrence | Merge check | Orphaned overrides removed | Notice with their details |
| Calendar | Two attendee replies | `scheduleSequence`, `scheduleUpdated` | Highest wins | Nothing |
| Calendar | Organiser edits on two devices | Compare-and-swap, merge | One revision; `sequence` raised once at send | Nothing |
| Calendar | Edit against cancel or delete | `notFound` | Delete wins; the edit is kept in the notice | Notice |
| Calendar | Offline RSVP against a cancelled event | Event cancelled | RSVP dropped | Notice |
| Calendar | Per-user properties against organiser changes | Separate per user | Both | Nothing |
| Contacts | Different entries (emails, phones) | Per path | Merge | Nothing |
| Contacts | Same entry | Server order | Last writer wins | Activity entry |
| Contacts | Same person added on two devices | Matching address or number | Suggest a merge | Suggestion |
| Contacts | Edit against delete | `notFound` | Delete wins; edited card to Recently deleted | Notice |
| Tasks | Different properties | Per path | Merge | Nothing |
| Tasks | Status set both ways | Server order | Last writer wins | Activity entry |
| Tasks | Concurrent reorders | Fractional keys with jitter | Both positions kept; runs may interleave | Nothing |
| Tasks | Subtask moves that would form a cycle | Server check | Later move dropped | Sync issue |
| Tasks | Edit against delete | `notFound` | Delete wins; content to Recently deleted | Notice |
| Notes, Docs | Concurrent text edits | CRDT | Merge | Nothing; history keeps each version |
| Notes, Docs | Edits against deletion of the note | Node in Trash | Edits applied to the trashed document | Notice with "Restore" |
| Notes, Docs | Edits after the user was removed | `stale-epoch` or `forbidden` | Kept as a local copy | Sync issue with "Save a copy" |
| Notes, Docs | Outside Markdown edit against Kin edits | Diff against the rendition's base | Converted to CRDT ops, merged | Nothing |
| Sharing | Writes after access was lost | `forbidden` | Kept locally | Sync issue with "Save a copy" |
| Sharing | Ring epoch advanced while offline | `stale-epoch` | Re-seal under the new epoch and resend | Nothing |
| Sharing | Share made offline | — | Executed online; fails if the recipient is invalid | Sync issue on failure |
| Sharing | Revocation made offline | — | Executed online | "Pending" until then |
| Any | Offline longer than the change log | `cannotCalculateChanges` | Full resync, pending ops kept, then the rows above | As above |
| Any | Client clock wrong | — | Server order only | Nothing |

### 10.6 Build order

| Phase | Deliver | Depends on | Done when |
|---|---|---|---|
| 0 | Sans-I/O engine core with the op log of 10.4, the two-layer views and squashing; the simulation harness and the properties of 8.1 from the first commit; `kin-app.json` schema 1 and the generator (Web App Manifest, service worker, CSP); the Mail service worker. Server: the idempotency capability, `ifUnchangedBy` and `atomic`, the `client` capability, change-log retention | `client.md` phases for the store and worker | The simulator shows convergence, no lost update and idempotent replay for mail flags and moves with crashes at every step |
| 1 | **Mail offline**, sealed-ready: metadata and body windows, outbox with the three send guards, drafts with keep-both, Sync issues, sync status, Settings → Offline, `persist()`, installable Mail app and the launcher | Phase 0; sealed mail format (`e2ee`) | Airplane-mode suites pass in headless Chrome and WebKit; fault injection cannot produce a double send |
| 2 | **Contacts, Calendar, Tasks**: sealed versioned objects with revision compare-and-swap; `kin-merge` with the per-type rules; iTIP sequence handling; fractional order keys; unknown-field round trip; the alert decision; installable apps | Phase 1 | Merge fuzzing is clean; scheduling interoperates with Stalwart and Cyrus as test oracles (`jmap.md` §7) |
| 3 | **Files**: tree ops with name tags, pinning with reasons, chunked resumable transfer, conflicted copies with versions, share and file handlers | Phase 1 | Cycle and collision tests pass; a 2 GB pinned folder survives a killed tab |
| 4 | **Notes and Docs** on the document relay with its offline outbox (`collab.md` phases 1 and 2) | Phase 0; relay | Two online browsers and one offline browser converge (`collab.md`'s test) |
| 5 | **Native shells**: Tauri desktop with the native engine and background sending; then mobile with native push; store packages (MSIX; a TWA for the hosted service) | Phases 1 to 3 | Outbox sends with no window open; push works on iOS and Android |
| 6 | **Third-party apps**: signed packages, approval lists, sandboxed frames, extension points | Phase 2 | A third-party sidebar reads only the message it was opened on |
| Before 1.0 | The Jepsen-style campaign (8.4); an independent review of the sealed formats (`e2ee:D20`) | All | No anomaly in a week of nemesis runs |

---

## 11. Risks, assumptions, open questions

### 11.1 Risks

1. **Safari's per-app containers.** Installed Safari web apps keep their own storage; whether two Home Screen
   apps of one origin share a container on iOS is unverified. In the worst case every installed app is a
   separate replica and a separate Kith device. Test on real iPhones and Macs in phase 1, before the per-app
   install decision (D1) hardens.
2. **Seven-day eviction in Safari tabs** can delete unsynced work. Mitigated by flushing early and asking tab
   users to install; not removable.
3. **`ifUnchangedBy` is a draft.** Kin implements it server-side; against third-party servers without it, updates
   fall back to unconditional patches (still idempotent) and sealed types cannot be safely written at all.
4. **The idempotency extension is Kin-only.** Third-party JMAP clients on a Kin server do not use it; Kin's
   client against a third-party server falls back to observation, with the small window of section 4.3 for
   sends.
5. **Contention on shared sealed objects.** A busy shared calendar with many writers can make compare-and-swap
   retry often. Bounded retries end in a `conflict` state; if this shows up, split hot objects (per-occurrence
   objects, per-attendee reply objects).
6. **Several service workers driving one engine.** Per-app registrations update independently; the sibling-update
   rule and the leader's build check must be tested with a deploy during pending ops.
7. **PRF gaps.** No PRF in the Android WebView; Windows Hello support for PRF is not verified **[R]**. Tier 1
   cannot be mandatory everywhere.
8. **Sign-in redirects in iOS standalone web apps.** Out-of-scope navigation to the Kith hub's origin may open
   in an in-app browser and fail to return **[R]**. Prototype the BFF sign-in (`kith.md` §6) inside a Home Screen
   app early.
9. **Notification and badge attribution** with several apps on one origin is documented by Chrome's team only
   for nested scopes **[V web.dev]**; verify the per-registration behaviour on Chrome, Edge and Safari.
10. **Mobile storage for sealed summaries**: about 100 MB per 100,000 messages **[E]**; the 12-month mobile window
    is a guess to measure.
11. **No background sending on the web.** Messages queued in a closed browser wait for the next visit; only the
    native shells can do better.
12. **Owner's Rust-only rule** against the JavaScript service worker of section 9.6.

### 11.2 Assumptions made

- Sealed accounts are the default (confirmed by the owner); hosted mode keeps the sealed storage format with
  the host agent as a reader (`e2ee:D2`).
- `client.md`'s store and threading decisions stand (SQLite on OPFS, leader-elected engine, no WASM threads).
- The server is Kin's own, so it can implement the vendor capabilities and `ifUnchangedBy`.
- Tenants each have their own origin; the user-content origin is separate per tenant.
- 90 days of change log, 7 days of idempotency records, a 60 s server request timeout, a 30-day op-format
  deprecation window: all proposals for the owner to confirm.
- Placeholder domains (`kin.example`, `acme.kin.example`, `work.acme.test`) stand in for real ones.

### 11.3 Open questions for the owner

The eight questions of section 0.2: install granularity; offline by default; cold-start lock; timers in sealed
accounts; native shells and stores; delete against edit; custom domains before install; retention promises.

### 11.4 Needs more research

- Same-origin Home Screen apps on iOS 26 and 27: shared container or not (device test).
- Chrome's and Safari's notification attribution with one registration per app scope (device test).
- Whether `localized_members` uses `name_localized` and similar member names exactly as assumed.
- Windows Hello and Android Credential Manager support for the PRF extension in late 2026.
- The real cost of a WASM instantiate inside a push handler on a mid-range Android phone.
- `uhlc` on `wasm32-unknown-unknown` with a custom clock (build it; I did not).
- A measured comparison of option (a) and (b) for a 10,000-contact account (bytes and sync time).

---

## 12. Sources

Downloaded and read in this session (all under `$O/dl/`, `$O` defined in section 0), with their origin:

| File | Origin |
|---|---|
| `spec/appmanifest-tr.txt`, `appmanifest-ed.txt` | w3.org/TR/appmanifest (WD 2026-11-18), w3c.github.io/manifest |
| `spec/manifest-app-info.txt` | w3.org/TR/manifest-app-info (Note 2023-08-21) |
| `spec/manifest-incubations.txt` | wicg.github.io/manifest-incubations |
| `spec/miniapp-manifest.txt` | w3.org/TR/miniapp-manifest (Discontinued Draft 2026-08-11) |
| `bcd/data.json` | npm `@mdn/browser-compat-data` 8.1.10 (2026-11-19) |
| `cs/*.json` | chromestatus.com feature queries |
| `web/webdev-multipwa.html` | web.dev, "Building multiple Progressive Web Apps on the same domain" (updated 2024-09-20) |
| `web/chrome-tabbed.html` | developer.chrome.com, tabbed application mode |
| `web/webkit-s26.*`, `webkit-s26rel.*`, `webkit-s17.*`, `webkit-s174.*`, `webkit-s180.*`, `webkit-s184.*`, `webkit-wwdc26.*`, `webkit-declpush.*`, `webkit-s164push.*`, `webkit-abd.*` | webkit.org release posts (Safari 17 to 27 beta), Declarative Web Push, Web Push for iOS 16.4, App-Bound Domains |
| `web/apple-webapps-mac.html` | support.apple.com, "Use Safari web apps on Mac" (2026-05-27) |
| `web/fm-*.html` | fastmail.com blog (2024-12-16 to 2025-08-26) and help pages |
| `apps/*` | hey.com/apps, proton.me blog, Gmail and Outlook help, Zoho Mail desktop, Nextcloud desktop and Talk READMEs, Things blog and Apple developer article, Tauri docs, Capacitor docs, Hotwire Native, Chrome TWA docs, Microsoft Learn (PWA to Store), App Store Review Guidelines (2026-10-16) |
| `prior/*` | Nextcloud app metadata docs and XSD, Chrome MV3 manifest docs, VS Code docs, Figma plugin manifest, Apps Script and Workspace add-on manifests, Slack and Teams manifest docs, Zoho Desk manifest, matrix-widget-api README, MSC2774 |
| `sync/*` | Etebase docs, Replicache, Zero, PowerSync, ElectricSQL, Jazz, Linear reverse-engineering study, Notion engineering blog (SQLite, offline), Obsidian help, Dropbox help, Syncthing docs, Figma blog (multiplayer, fractional indexing), Kleppmann's publication page, Ink & Switch local-first essay, uhlc, y-indexeddb and automerge-repo READMEs |
| `misc/*` | RFC 6902, RFC 7396, RFC 5546, web.dev persistent storage, MDN Background Sync/Fetch/Periodic Sync, crate READMEs, datatracker JSON for the conditional and idempotency drafts |
| `crates/*.json` | crates.io API |
| `websys/*.html` | docs.rs `web-sys` 0.3.107 |
| `etebase-src/encrypted_models.rs`, `online_managers.rs` | raw.githubusercontent.com/etesync/etebase-rs (master) |
| `ietf/idem-09.txt` | ietf.org/archive/id/draft-ietf-httpapi-idempotency-key-header-09.txt |

Read in the shared `research/rfc/` folder: RFC 8620, RFC 8621, `draft-ietf-jmap-conditional-03`,
`draft-ietf-jmap-filenode-22`, `draft-ietf-jmap-calendars-34`, `draft-ietf-jmap-tasks-07`,
`draft-ietf-jmap-object-history-04`, `draft-coffey-jmap-undelete-00`, the IETF 127 JMAP minutes.

Fetched today without saving: webkit.org/blog/14403 ("Updates to Storage Policy", 2023-08-10); docs.etebase.com
protocol "Items" page (its body reads "TBD", hence the source code); two web searches (Safari Home Screen
storage, Firefox taskbar web apps), cited as **[S]**.

Sibling reports in this folder: `client.md`, `collab.md`, `cryptpad.md`, `jmap.md`, `kith.md`, `product.md`,
`inspiration.md`, `conventions.md`, `requirements.md`, and the drafts `scratch-e2ee/part1.md` to `part6.md`.
