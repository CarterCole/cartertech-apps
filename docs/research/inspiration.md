# What to take from HEY, Mailcow and Nextcloud

Research report for the Kin project. Written 2026-11-22. Topic: the three products the owner
named as inspiration in messages 4 and 5 (Nextcloud, HEY, Mailcow): what to take, what to avoid,
and how.

## 0. How to read this report

**Evidence marks.** Every important claim carries one of these:

| Mark | Meaning |
|------|---------|
| **[V]** | Verified: I read the primary source in this session (page, source file, DNS answer, IETF draft). The source ID follows, e.g. [V H5]. |
| **[S]** | Secondary source read in this session (a third party reporting the fact). |
| **[R]** | Recalled from training data, not verified in this session. Treat as a lead. |
| **[I]** | My inference from verified facts. |

Source IDs (H = HEY, M = Mailcow, N = Nextcloud, I = IETF) are listed in section 10.

**Release labels.** No release plan was given to me, so I use these labels and the synthesis
agent can remap them. This is an assumption.

| Label | Contents |
|-------|----------|
| **v0.1** | Mail core: SMTP in and out, JMAP, web client, custom domains with the DNS check, admin, Docker image. |
| **v0.2** | Mail triage and workflow features, migration tools, more admin. |
| **v0.3** | Drive: files, folders, sharing through Kith, versions, trash. |
| **v0.4** | Calendar, tasks, contacts, notes. |
| **v0.5+** | Realtime collaboration, federation, extension marketplace, end-to-end encryption hardening. |

**Assumptions I had to make.**

1. The task list names a HEY feature called "sign-offs". I could not find one. It is absent from
   HEY's sitemap (86 URLs, 40 of them feature pages), its changelog (/new/), the roughly 95
   articles listed on the eight category pages of its help centre, the CLI reference and the
   MCP tool list [V H2, H13, H15, H16, H17]. The nearest real feature is **Name Tags** (a
   150-character text-only signature). I describe that instead and flag the gap in open
   questions.
2. `requirements.md` gained owner messages 8 to 14 while I worked (CryptPad as end-to-end
   inspiration, app manifests and offline sync, git-like version history, queue fan-out to
   websockets, GraphQL, server-sent events and serverless, several hosting modes). They are
   outside my brief, but section 5.4 records what these three products do in those areas,
   because it was cheap to capture.
3. I did not log in to any product. The Mailcow demo publishes its credentials, but everything
   I needed was in the source tree, which is more exact than a screenshot.
4. GitHub's unauthenticated API was rate limited from this address, so repository facts come
   from raw file fetches and the public HTML pages. I did not use the signed-in `gh` session,
   to keep the owner's account out of outbound requests.

## 1. Summary

**HEY** is a hosted, closed mail service whose value is a small set of opinionated workflows on
top of a per-sender routing table. Almost all of it reduces to four data structures we need
anyway: a per-sender rule (screened in or out, which box, bundled, notify), a per-thread user
state (handled time, renamed subject, sticky note, snooze), exclusive piles (Reply Later, Set
Aside) and derived views (attachment library, bundles, focus views). Most of it now has a
standard carrier: RFC 9979 (May 2026) registers `$memo`, `$hasmemo`, `$muted`, `$followed`,
`$notify`, `$new`, and the mailbox attributes `Snoozed`, `Scheduled` and `Memos` [V I1]. So
notes to self, mute, per-thread notification and send-later need no private data types, and
snooze needs only a wake-up time. Sender rules, rename, merge and clips need private ones.
HEY's apps are a lesson in shipping one UI everywhere: a server-rendered web app, a web-view
shell with native navigation on phones, and what its update feed shows to be an Electron
wrapper on desktop [V H22; I from H20]. HEY's
2026 additions (a Go CLI and TUI, a hosted MCP server with 45 tools, each marked read, write or
sensitive) are the best existing model for an agent-safe mail API [V H15, H16]. HEY refuses
IMAP, import and end-to-end encryption; we should refuse none of those.

**Mailcow** is the reference for what a mail administrator expects. It is 18 containers
[V M5], needs 6 GiB RAM plus 1 GiB swap by its own documentation [V M2], and exposes 240 API
paths in an OpenAPI 3.1 document [V M10]. Its DNS check dialog is exactly the "setup check" the
owner asked for, and I read its source: a four-column table (Name, Type, Correct Data, Current
State), a green check or red cross per record, a superscript for optional records, and a zone
file download [V M9]. It does not verify domain ownership, does not probe ports or TLS, and
re-queries only on open. Our version should do all three. Its users' standing complaints are the
RAM footprint, the dated SOGo webmail, and no JMAP: issue #7314 "Support JMAP" is open since
2026-07-02 with the answer that Mailcow is tied to Dovecot, which has no JMAP plans [V M18].
That is our opening.

**Nextcloud** is the reference for files and sharing, and a warning about platform shape. Take:
the share model (typed shares, five permission bits, attributes, expiry, password, pending
acceptance) [V N4, N7], team folders with allow and deny rules that inherit [V N9], the version
retention curve [V N10], the unified search and dashboard provider contracts [V N19], webhook
listeners with a filter language [V N17], and Open Cloud Mesh, which is now an IETF working
group document (draft-ietf-ocm-open-cloud-mesh-08, 2026-11-16) using HTTP Message Signatures
[V N15]. Avoid: in-process apps that are "not isolated against each others and are considered
trusted" [V N21], an app API that breaks apps on every major release, three majors a year
[V N3], a request-per-PHP-process runtime that needs Redis, cron and FPM tuning to feel fast
[V N22], and two encryption systems neither of which covers the whole product. Its end-to-end
encryption design (v2.1) is worth reading closely because it already has the owner's "org hook":
an optional central recovery key that all data is also encrypted to, with a prominent client
warning [V N13]. It also shows the cost: no server search, previews, versions, trash or group
sharing inside encrypted folders, and a 2024 paper that broke the earlier design three ways
[V N13, N14].

**The thirteen decisions this report recommends** are in section 7. The three that matter most:

1. Build the HEY features as standard JMAP mailboxes and registered keywords first, private
   types second. A user who points any JMAP client, or an IMAP client such as Thunderbird, at
   Kin still sees Reply Later and Set Aside as folders and notes as messages.
2. Make the domain setup check a first-class object with states, live probes and a provider
   push, not a static table. It is the first screen every organisation sees.
3. Do not copy Nextcloud's app model. Extensions run out of process (WASM components or
   webhook services) with Kith-issued, scoped tokens. Nextcloud itself is moving that way with
   AppAPI and ExApps [V N16].

---

## 2. HEY

Hosted service by 37signals. Proprietary. Prices shown on 2026-11-22: HEY for You 99 USD per
year with 100 GB; HEY for Domains 12 USD per user per month, first user 10 USD; HEY for Families
179 USD per year for up to four additional people; two-character addresses 999 USD per year,
three-character 349 USD per year [V H10].

### 2.1 The apps page: platforms, build, offline, updates

| Platform | What ships | How it is built | Minimum OS | Evidence |
|----------|-----------|-----------------|------------|----------|
| Web | app.hey.com | Server-rendered Rails with Hotwire (Turbo plus Stimulus). hotwired.dev states the frameworks were "created by the team at 37signals to power HEY". No client-side framework. | Safari 17.2, Firefox 125, Chrome 120, Edge 120, Opera 106 | [V H22, H25] |
| Desktop PWA | Install from Chrome, Safari ("Add to Dock") or Edge | The same web app | as above | [V H17 art. 938] |
| macOS | Two DMGs: Apple Silicon and Intel | Electron wrapper [I]. The update feed `https://www.hey.com/desktop/latest-mac.yml` is an electron-updater manifest: `version: 1.3.10`, zip and dmg entries with sha512, 127 to 140 MB each. | macOS 12 | [V H1, H20, H25] |
| Windows | Microsoft Store listing `hey-mail/9pf08ljw7gw2` | Same wrapper [I] | Windows 10, 64-bit only | [V H1, H25] |
| Linux | Snap `hey-mail`, 1.3.9 stable (released 2026-10-21), base core20, strict confinement, licence "Proprietary" | Same wrapper [I] | Ubuntu 16.04 or later for snapd | [V H21] |
| iOS and Android | Two apps each: HEY Email and HEY Calendar | Hotwire Native: a native shell with native navigation, web views for content, "bridge components" where web content drives native controls, fully native screens for the highest-traffic parts. 37signals says every new mobile app it starts has Turbo as a core library even when most of the app will be native, and names HEY Calendar as such a case. | iOS 17.2; Android 10 with WebView or Chrome 120 | [V H1, H22, H25] |
| Terminal | `hey` CLI and `hey tui`, v1.6.0 | Go (Makefile, golangci-lint, STYLE.md "the Go style"), MIT licence. Preinstalled on Omarchy 4.1. | macOS, Linux, WSL2, Windows PowerShell | [V H16] |
| AI assistants | Hosted MCP server `https://mcp.hey.com/mcp` v0.2.9, 45 tools; local `hey mcp` | OAuth against HEY; per-connection Read, Write, Send switches | n/a | [V H15] |

**What works offline** [V H13, H17]:

- Web and desktop: nothing is documented. The UI is rendered on the server, so it needs a
  connection [I].
- Android: "Offline Paper Trail" saves the last 30 days of Paper Trail mail on the device.
- iOS: the composer was rebuilt to be "better offline".
- Both phone apps have a Settings option "Re-sync" for when the app and the browser disagree,
  which implies a local cache with its own sync state [I].
- Search history is stored on the device only.

**How updates ship** [V H22, H13]:

- Web screens reach the phone apps the moment the server deploys: "Your Android and iOS clients
  see updates as soon as you deploy. All without new submissions to the app stores."
- Native navigation is driven by a **path configuration**: a JSON file with `settings` and
  `rules` (regular expressions on URL paths mapped to behaviour such as "open as modal"). It is
  bundled in the binary and also fetched from the server, versioned per platform
  (`..._v1.json`, `..._v2.json`), so the server can change app behaviour without a store release.
- Native screens and bridge components still go through store review.
- Desktop: electron-updater feed for macOS. The Apple Silicon build had to be downloaded by
  hand; the Intel build does not auto-update to it [V H13].

**What to take.** The split, not the technology. Our client is Rust compiled to WASM, so the
equivalent is: one WASM UI that runs in the browser, inside a Tauri or web-view shell on desktop
and phones, with a small native bridge for push, share sheets, widgets and the keychain. HEY
proves a mail product can ship five platforms with small teams that way. The path-configuration
idea maps to a server-served route manifest (this also answers owner message 9 about app
manifests). What HEY's approach cannot give is real offline use, which the owner now asks for;
a WASM client with a local store can.

### 2.2 How the service is built

- A Rails monolith [S H24]. MySQL, with Redis and Elasticsearch reported in 2020 from the
  founder's own posts [S H24]. 37signals moved its applications from AWS (EKS) to its own
  hardware in 2023 with a deploy tool first called mrsk, now Kamal [V H22].
- **"At-work" encryption**: "every content field in our database is encrypted with its own key,
  which is then encrypted with a master key", so operators see metadata but not content during
  maintenance [V H9]. Access by staff needs a stated justification and is reviewed weekly by a
  second group [V H9]. Reviewed by Trail of Bits (June 2020, encryption) and Doyensec (Q3 2020,
  application); reports are published [V H9].
- **No end-to-end encryption, by decision**: "We accept that end-to-end encryption is not a
  realistic goal for mainstream email service" [V H9]. This is the position requirement R14
  rejects.
- Two-factor is mandatory for paying customers and cannot be turned off once set; TOTP and
  WebAuthn; no SMS; recovery codes [V H9, H17 art. 867].
- Outbound: ARC signing on forwards, outbound spam detection that quarantines accounts, a
  sending limit that turns an over-limit send into a draft [V H12, H13, H16].

### 2.3 HEY's data model, as its own CLI and MCP server expose it

This is the most useful artefact for us, because it shows the real nouns behind the marketing
names [V H15, H16].

| HEY noun | What it is | Fields seen |
|----------|-----------|-------------|
| **topic** | A thread | `topic_id`, `subject`, `status`, `started_by`, `participants`, `created_at`, `active_at`, `is_forged_sender`, `sender_warning`, `screened_in` |
| **entry** | One item in a thread: a message, a note, or a share notice | `message_id`, `kind`, `from`, `created_at`; HTML export tags each as `<article data-entry-id data-kind data-created-at>` |
| **posting** | A thread's placement in one user's box. All organising actions take posting IDs, reading takes topic IDs. | `posting_id`, `topic_id`, `kind` (`bundle` for a bundle row), `seen`, `muted`, `observed_at`, `active_at`, `bubbled_up`, `bubble_up_at`, `includes_attachments`, `includes_calendar_invites`, `visible_entry_count`, `note`, `box_group_id` |
| **box** | A destination. Kinds: `imbox`, `feedbox`, `trailbox`, `laterbox`, `asidebox`, plus bubble up. A posting is in exactly one. | `id`, `kind`, `name` |
| **clearance** | The Screener's record for one sender | `clearance_id`, `status`, `from`, `message_id`, `received_at` |
| **contact** | A person or service | `contact_id`, `name`, `address`, `kind`, `name_tag`, `screener_status`, `aliases`, private note (HTML), photo, delivery box, bundled flag |
| **label, collection, workflow (with stages), clip, snippet** | Organising objects | see section 2.4 |
| **recording** | Anything on a calendar | `recording_type` such as `Calendar::Event`, plus to-dos, habits, journal entries and time tracking; `occurrence_id` for one day of a series |

Ordering rules worth copying exactly [V H15]: the Imbox, Reply Later and Set Aside list unseen
threads first, then the rest, each part by `observed_at` (when the user last handled the thread),
newest first. The Feed and Paper Trail list by `active_at`, newest first. Bubble Up lists in the
order threads return. The row date is the received date, not the sort key [V H17 art. 759].

Move semantics [V H16]: moving to any box except the Imbox marks the threads seen. A thread that
cannot be replied to is silently not moved to Reply Later. Moving a Reply Later thread to the
Imbox removes Reply Later, keeps its seen state, and leaves a seen thread in Previously Seen.

### 2.4 Product ideas, one by one

"JMAP carrier" says how the feature can be stored with standard objects. "Std" means standard
RFC 8621 objects or IANA-registered keywords and mailbox attributes are enough; "Ext" means we
need our own data type or method. The keyword and attribute definitions come from **RFC 9979**
("Registration of Further IMAP/JMAP Keywords and Mailbox Name Attributes", May 2026,
Informational) and the IANA registry snapshot of 2026-06-01 in the shared `rfc/` folder
[V I1]. The sibling report `jmap.md` (its section 9) designs the JMAP shapes for several of
these features; where it does, this report defers to it and only adds what HEY's behaviour
requires.

#### 2.4.1 The Screener (first-contact consent)

Behaviour [V H2, H15, H16, H17 art. 722, H13]:

1. The spam filter runs first. Mail that passes, from an address the account has never
   decided on, waits in The Screener. It is not in any box.
2. Each waiting sender shows name, address, when their newest message arrived, and (on tap) a
   preview with recipients and timestamps.
3. **Yes** screens the sender in. Default destination is the Imbox; an arrow beside Yes offers
   The Feed or Paper Trail. Approving delivers everything that sender has waiting. Variants:
   "Screen in and reply", "Screen in to Imbox and mark seen".
4. **No** screens the sender out. Their mail stops arriving in any box, now and later. Nothing is
   sent back: "To them it's no different than if you never responded to their email."
5. **Screener History** lists every decision and reverses it. Screening someone back in shows
   what they sent in the last 90 days. Screened Out mail is deleted after 90 days, Spam after
   90, Trash after 30.
6. **Domain rule**: from a contact page, the `@domain` button offers "Automatically screen them
   to the Imbox", "Automatically screen them out", "I'll screen them individually". Not
   available for large shared domains such as gmail.com.
7. **Bypass**: contacts added by hand or imported as vCard are approved in advance. A Speakeasy
   code in the subject bypasses (2.4.15). Forwarded-in mail from a connected address still
   lands in the Screener first.
8. **Clear**: "punt" by trashing everything waiting without deciding on anyone.
9. Marking as spam from the Screener (an opt-in called Spam Corps) also screens the sender out.
10. Forgery: mail that spoofs an address you screened in goes to Spam, not the Imbox. Threads
    carry `is_forged_sender` and a `sender_warning`.
11. For AI tools the server withholds everything a pending sender wrote: "From senders you
    haven't screened in, your assistant sees who's waiting, but never what they wrote."

| Aspect | Assessment |
|--------|-----------|
| Data needed | `SenderRule { address or domain, state: pending / approved / denied, deliverTo, bundled, notify, decidedAt }` per account, and a holding place for pending mail. |
| JMAP carrier | **Ext** for the rule. The holding place is a normal Mailbox with a private role. The rule can also be seen as a property of the sender's ContactCard (JSContact allows vendor properties), and delivery as a server-generated Sieve rule testing the sender against an address book [R: Sieve external lists]. |
| Cost | Small once sender rules exist (they are needed for 2.4.2 anyway): one delivery-time lookup, one queue view, one history view. |
| Risk | Identity must mean "DMARC-aligned and authenticated", or a forger inherits an approval. Organisations may not want mail from unknown customers held back: it must be a per-account setting with an organisation default. |
| Verdict | **v0.1** as a setting (off by default for organisation accounts and migrated mailboxes, offered at sign-up for personal accounts). The sender-rule table itself is v0.1 regardless. |

#### 2.4.2 Imbox, The Feed, Paper Trail

Behaviour [V H2, H3, H17 art. 759, 761, 840, H14]:

- Three destinations. The user picks one per sender on the contact's "Delivering to" menu:
  Imbox, The Feed, Paper Trail, or Screened Out. "HEY doesn't decide, you do. HEY won't move
  anything anywhere until you tell it to." There is no classifier.
- Changing a sender's destination moves their existing mail too ("It can take a few minutes").
  A single thread can be moved without changing the rule.
- A message that is a reply in a thread you already have goes to the Imbox even if its sender
  routes elsewhere. Service notifications that carry `In-Reply-To` or `References` therefore
  leak into the Imbox; HEY's advice is to bundle those senders.
- Delivery rules are per contact; a whole domain cannot be routed to The Feed.
- **The Feed**: every item rendered open, newest first; no read or unread; "see less" collapses a
  long newsletter; it remembers where you left off and the menu shows when there is something
  new; recycled after 90 days by default.
- **Paper Trail**: rows, no read or unread; bundling allowed.
- **Imbox**: two groups, "New For You" and "Previously Seen". A new message in a seen thread
  moves the thread back up. No archive exists; sent mail appears in Previously Seen. No unread
  counts anywhere, by design.

| Aspect | Assessment |
|--------|-----------|
| JMAP carrier | **Std** for storage: three Mailboxes (Imbox is role `inbox`; Feed and Paper Trail are ordinary mailboxes with a private role marker). `$seen` for New For You. **Ext**: the per-sender routing rule, and one per-thread timestamp ("handled at") for HEY's sort order. |
| Verdict | **v0.1**. It is the cheapest high-value idea in HEY. Unlike HEY, keep an Archive mailbox and unread counts available as settings: "you cannot archive" is HEY's most disputed choice (it has a help article titled "Can I Archive Emails?") [V H17]. |

#### 2.4.3 Reply Later, Focus and Reply, Reply to Everyone

- **Reply Later** is a box. A pile sits at the bottom of the Imbox. Key `l`. [V H2, H16]
- **Focus and Reply** shows only Reply Later threads, all open on one page, each with a reply
  editor beside it. Replying removes the thread from the queue; anything skipped stays for next
  time; removing a thread returns it to the Imbox [V H2].
- **Reply to Everyone** (bulk reply): select several threads, write one reply. The CLI shows the
  mechanics: a preview step resolves each thread to its latest replyable entry and the exact To,
  Cc and Bcc; send returns a delivery ID, a delayed state and an undo handle [V H16].

JMAP carrier: **Std**. A Mailbox with a private role, so any JMAP or IMAP client sees a folder
called Reply Later. Verdict: pile **v0.1**; the focus view and bulk reply **v0.2**.

#### 2.4.4 Set Aside

- A second pile, bottom right of the Imbox, for reference mail (travel details, codes).
  Clicking fans it out. "Set Aside Board" shows previews of everything on one screen. "Done"
  (key `i`) returns a thread to the Imbox. Replying offers "Send and Mark Done". [V H2, H17 art. 777, H13]
- **Groups**: threads in Set Aside can be gathered into unnamed groups by drag and drop. A
  group is only an ID and its members; deleting a group sends its threads to Previously Seen
  [V H13, H16].

JMAP carrier: **Std** (Mailbox; groups as child mailboxes or a small per-thread group ID).
Verdict: pile **v0.1**, board and groups **v0.2**.

#### 2.4.5 Bubble Up (snooze)

- Options: this evening, tomorrow morning, the weekend (Saturday morning), next week, "surprise
  me", a chosen date (morning of that date), or now. Key `z`. Works in bulk. [V H15, H16, H17 art. 766]
- **"If no reply by"** a date: the thread returns only if nobody has answered [V H13].
- A bubbled-up thread stays at the top of the Imbox until it is "popped". Replying offers "Now
  and Pop". A reply arriving on a bubbled-up thread moves it to New For You [V H13].
- A list view shows scheduled threads in the order they return.

JMAP carrier: **Std** for the place and the wake-up mark: the `Snoozed` mailbox attribute ("at
the specified awaken time, the server will automatically move the message back to its original
location ... and may mark it with the `$new` keyword") [V I1]. The wake-up time itself is in
draft-ietf-extra-email-snooze-00 (IMAP, JMAP and Sieve "snooze"; dated 2023-10-23, expired and
parked). `jmap.md` section 9.4 gives its shape: an Email property `snoozed` with `until`,
`moveToMailboxId` and `setKeywords` [V I2, abstract; shape from jmap.md]. **Ext**: the conditional "if no reply by". Verdict: **v0.2**.

#### 2.4.6 Spy-pixel blocking that names the tracker, and the image proxy

Three layers, in HEY's words [V H4]:

1. Known patterns are stripped and named: "When we find one of those pesky pixels, we'll tell
   you exactly who put it in there, and from what email application it came." The page lists 51
   services in four classes (Personal Email Tracker, Sales, Bulk Sender, Email Marketing),
   among them Superhuman, Salesforce, Mailgun, Intercom, HubSpot, Mailchimp, SendGrid, Postmark,
   Klaviyo, Marketo, Mixmax, Streak, Yesware, Mailtrack.
2. Heuristics: "we bulk strip everything that even smells like a spy pixel. That includes 1x1
   images, trackers hidden in code".
3. Proxy: "HEY routes all images through our own servers first, so your IP address never leaks."
   HEY claims 98% coverage from layers 1 and 2.

The proxy is documented as a bot [V H5]:

| Property | Value |
|----------|-------|
| User-Agent | `hey.com/imageproxy Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36` |
| Client hints | `sec-ch-ua: "hey.com/imageproxy";v="1.0", "Not:A-Brand";v="24"`, `sec-ch-ua-mobile: ?0`, `sec-ch-ua-platform: "Linux"` |
| Other headers | `Accept: */*`, `Accept-Language: en-US,en;q=0.9`, `X-Request-Id: <uuid>`; no Referer |
| Source | hostname `gopher.hey.com`; verify by reverse DNS |
| Behaviour | fetches only images referenced in mail a user views; caches; honours Cache-Control, ETag, Last-Modified, Expires; follows redirects; respects 429 without aggressive retry |
| Limits | only `image/*`; SVG blocked "due to script execution risks"; maximum 128 MB |
| Code | "a private fork of willnorris/imageproxy" (a Go project) |

Limits HEY states itself: protection holds "as long as you don't click any links" [V H14 shield
page]. Link redirectors are not rewritten.

**The gap against requirement R4.** HEY's proxy fetches when the user opens the message. An
unknown tracker with a unique URL per recipient still learns that the message was opened and
when; it only loses the IP address and device [I]. R4 says nothing calls out unless the user
approves. So for Kin: no fetch at all by default, not even through the proxy; a per-message and
per-sender approval; then fetch through our proxy. For approved senders, fetching at delivery
time rather than at open time hides the open time as well (the approach Apple's Mail Privacy
Protection made common [R]). The sibling report `tracking.md` owns the detail.

| Aspect | Assessment |
|--------|-----------|
| Take | Naming the tracker (it turns an invisible protection into a visible product feature); the three-layer structure; publishing the proxy's identity so image hosts can allow it; blocking SVG; a size cap. |
| JMAP carrier | **Ext**, small: a computed, read-only property on Email such as `trackers: [{ name, class, count }]` and `remoteContent: blocked / proxied`. Approval is a SenderRule field. |
| Verdict | **v0.1**. It is requirement R4. The pattern list can start from public tracker lists [R]. |

#### 2.4.7 Bundles

One row for all mail from one sender, in the Imbox or Paper Trail (not The Feed). Clicking a
bundle with new mail shows all new messages on one page; with none new, it opens the contact
page. It groups by sender only, never by subject or across senders. The row cannot be moved or
trashed as a unit [V H2, H16, H17 art. 765].

JMAP carrier: the flag lives on the SenderRule (**Ext**); the row is a client-side grouping of
query results, or a server query option. Verdict: **v0.2**.

#### 2.4.8 Collections, and labels

- A **label** is a tag on threads. Labels can be applied automatically per contact
  ("autofiling"), matching From, Cc and Bcc, and on replies as well as first messages [V H13].
- A **Collection** is a named set of threads with a summary. Its page shows the member threads,
  the recent files across all of them, and one linear timeline of every email, reply and
  comment. On HEY for Domains it can be shared with colleagues in the same account in one
  step; they then see every thread, including ones they were not on. Colleagues can add
  internal notes to the collection. Sharing outside the organisation is not possible. Removing
  someone removes their access to threads they were not a recipient of. [V H18, H17 art. 1006]
- HEY's own distinction: a label is "a folder with a bunch of unrelated, separate pieces of
  paper", a collection is "a binder" [V H18].

JMAP carrier: **Std**. Both are Mailboxes (JMAP lets a message be in several). A Collection is a
Mailbox shown as a merged timeline and shared with RFC 9670 `shareWith`; its notes are `$memo`
messages. Verdict: labels **v0.1**; collection view **v0.2**; shared collections **v0.3**, when
Kith sharing lands.

#### 2.4.9 Merging threads

Merge several threads into one page. HEY suggests a title from the longer thread. Nothing
changes for the other parties; replies to any of the original threads arrive in the merged one.
It cannot be undone: "merged threads are monogamous for life", with a confirmation step. Key `g`
[V H2].

JMAP carrier: **Ext**. RFC 8621 thread IDs are assigned by the server and clients cannot change
them. We need a thread-alias table applied at delivery and in `Thread/get`, set through a
private method. Verdict: **v0.2**, and reversible: store the alias, never rewrite the original
thread IDs. HEY's one-way merge is a limitation, not a feature.

#### 2.4.10 Renaming threads

A subject override that only your side sees. The original stays visible when editing. On a
shared account, everyone in the account with access to the thread sees the new name. Messages
already sent keep their subject; nothing is emailed. Limit 1024 bytes; blank becomes "No
subject" [V H2, H16].

JMAP carrier: **Ext**: a per-thread, per-account `displayName`. draft-ietf-jmap-metadata-05
("JMAP Object Metadata": `metadata` and `privateMetadata` properties keyed by namespace) is a
possible standard-track carrier for annotations like this; I rely on `jmap.md` section 9.9 for
its content and did not read the draft myself. Verdict: **v0.2**.

#### 2.4.11 Notes to self, and sticky notes

- **Thread notes**: private notes, with files, placed anywhere in a thread, any number. On HEY
  for Domains a note on a shared thread is visible to every colleague with access, shown as a
  blue block; the CLI returns `visible_to` for a note. A note is never emailed [V H2, H16].
- **Sticky notes**: a short note attached to a row in the Imbox list. It shows only there, not
  on the thread, and stays private even on a shared thread. Key `y`. Stickies can also be put
  on Cover Art [V H2, H17 art. 775, 781].

JMAP carrier: **Std** for thread notes, and this is the cleanest finding of the section. The
registered `$memo` keyword "identifies a message as a note-to-self created by the user regarding
another message in the same thread", stored in a mailbox with the `Memos` attribute, constructed
like a reply to the annotated message, which gets `$hasmemo`. Clients "MUST" present memos "as
annotations attached to the message they're commenting on" [V I1]. A note is therefore an
ordinary message that syncs to every client and exports in MBOX. Stickies are **Ext** (a short
per-thread string). Verdict: notes **v0.1**, stickies **v0.2**.

#### 2.4.12 Clips

Select text in a message and save it to a Clips Library. Text only, any length, any number per
message. Each clip links to its source entry and thread. Deleting a clip does not change the
message. Clipped mail is exempt from recycling. The CLI verifies on creation that the passage
really occurs in the source entry [V H2, H16, H17 art. 771, 805].

JMAP carrier: **Ext**. Recommendation: do not create a Clip type. Store a clip as a Note (the
notes app in requirement R6) with a `source` link (`emailId` plus a quote selector). Verdict:
**v0.4**, with Notes.

#### 2.4.13 All Files (the attachment library)

Every received attachment in one place, filterable by kind (images, PDFs, calendar invites,
documents, spreadsheets, presentations, media, zip files) and by sender, combinable ("images
from Bob"). Each row shows file name, size, thread name and date; the thread link lands on the
exact message. Signature images, social icons and logos are hidden. A Sent view collects sent
attachments. "Download all attachments" for one message [V H2, H13, H16].

JMAP carrier: RFC 8621 can filter mail by `hasAttachment` but cannot query attachments.
**Ext**: an attachment index built at delivery. Recommendation: expose it as read-only nodes of
the drive (draft-ietf-jmap-filenode-22 defines a FileNode type that exposes blobs as a
filesystem [V I4, abstract only]), so "save to Drive" is a reference to a blob we already hold.
Verdict: build the index in **v0.1** (the storage format decides whether it is cheap), ship the
view in **v0.2**.

#### 2.4.14 Sharable links, shared threads, extensions

- **Sharable link**: a public URL for one thread. The viewer sees the whole thread and future
  messages on it, cannot reply. A list of all shared links lets you copy or turn off each
  [V H2, H13].
- **Shared threads** (Domains only): add colleagues to a thread. They see its whole history and
  every future reply and can add private comments. Not available across organisations
  [V H8].
- **Extensions** (Domains only): addresses like `sales@` delivered to several users, or
  forwarded to an outside system. Unlimited and free. When adding a member you choose whether
  they see past mail. Members can send from the extension address. An extension can
  automatically put incoming mail into Workflows. There is also a Catch-all box for unknown
  addresses, which HEY recommends using only temporarily [V H2, H13, H17 art. 789, 819].

JMAP carrier: **Std**: shared Mailboxes with RFC 9670; draft-ietf-jmap-mail-sharing-02 adds
`shareWith` to Mailbox [title verified by me; content from jmap.md]. Verdict: public links **v0.2**; shared threads and group
addresses **v0.3**. These are what Kith delegation is for.

#### 2.4.15 Speakeasy code

One code per account, for example `Red87`. A first-time sender who puts it anywhere in the
subject as a separate word skips the Screener and is highlighted in the Imbox. `yoRed87` and
`Red87abc` do not match. The code can be regenerated; an old code simply stops giving the fast
track [V H2, H17 art. 773].

JMAP carrier: an account setting plus a delivery rule. Verdict: **v0.2**, with the Screener.
Standard sub-addressing (`name+tag@`) does the same job with per-recipient tags and is worth
offering beside it; Mailcow exposes it as a user setting [V M12].

#### 2.4.16 Contact pages and domain pages

A contact page shows every thread with that person, with "Every FROM" and "Every TO" filters,
their files, and controls: Delivering to (box, or Screened Out; Bundled or Separately),
notifications, auto-label, recycling, a private rich-text note, photo, alternative names and
addresses, merge with another contact, hide. A domain page shows every contact, message and
recent file for a domain, with notification and auto-screening settings [V H13, H16, H17 art. 885].

JMAP carrier: ContactCard (RFC 9610) plus the SenderRule; threads come from `Email/query`.
Verdict: rule fields **v0.1**, pages **v0.2**.

#### 2.4.17 Workflows

A workflow belongs to one account and has ordered stages (a new stage is called "Untitled").
A thread is added to a workflow at a stage, moved between stages, or removed. The whole thread
moves. Extensions can add incoming mail automatically. HEY pitches Workflows plus Contact Notes
as "a light CRM" [V H2, H13, H16, H17 art. 929].

JMAP carrier: can be **Std**: a parent Mailbox per workflow, a child Mailbox per stage with
`sortOrder`, and a move is `Email/set` on `mailboxIds`. Any client then sees the stages as
folders, and sharing is RFC 9670. Verdict: **v0.3 or later**. It is a board view over mailboxes.

#### 2.4.18 "Sign-offs": not found; Name Tags instead

No HEY feature has this name (assumption 1). **Name Tags** are HEY's signature: 150 characters,
text only, no images, minimal formatting; one per sending address, including external
addresses; Snippets are the suggested way to keep alternatives [V H13, H17 art. 744]. The CLI
appends the tag to new messages and has `--no-name-tag` [V H16]. JMAP carrier: **Std**
(`Identity.textSignature`). Verdict: **v0.1**, without the 150-character cap.

#### 2.4.19 Cover art

An image (six presets, or an uploaded PNG, JPG or GIF up to 40 MB and under 16,000 by 16,000
pixels) that slides over Previously Seen; tap to reveal. A calendar variant on web and desktop
shows today and tomorrow, a join button within 15 minutes of a call, habits, to-dos and a
countdown [V H2, H17 art. 781]. Verdict: not a feature to build. The skin system (requirement
R10) covers the image; the "calendar glance inside mail" idea is a v0.4 widget.

#### 2.4.20 HEY World

Send a message to `world@hey.com` as the first and only To address from a paid personal account
and it is published at `world.hey.com/<you>/<post-title>`, with "no trackers, cookies, or
javascript". An index page offers email subscription and RSS. Later additions: bio, pinned
posts, subscriber import from CSV (they get a link to confirm), code highlighting [V H19, H13].
Verdict: not in the first releases. It is the right first sample extension for our extension
API: an address hook that turns a submission into a static page.

#### 2.4.21 Smaller ideas worth a line each

| Idea | Behaviour | Carrier | Verdict |
|------|-----------|---------|---------|
| Read Together | Select threads, read them on one scrolling page, print once | view | v0.2 |
| Power Through New | All unseen Imbox threads on one page with inline reply and quick actions; "Mark all as seen" at the end | view | v0.2 |
| Ignore / unfollow a thread | Replies still arrive but never return to New For You. Key `-` | **Std** `$muted` (and `$followed` wins if both are set) [V I1] | v0.1 |
| Notifications off by default | Push only for chosen contacts or threads; one switch for "everything in the Imbox"; no icon badges | **Std** `$notify`, `$followed` [V I1] | v0.1 |
| Undo send | A few seconds of delay; the message is not in its thread until it goes out | EmailSubmission with a hold | v0.1 |
| Send later | Scheduled drafts | **Std** `Scheduled` mailbox attribute [V I1] | v0.2 |
| Snippets | Named reusable text, plain or rich | **Ext** small, or Notes | v0.2 |
| Recycling | Auto-delete by sender, domain or box after 30 days, 90 days or 2 years; on conflict the longer period wins; a new reply resets the clock; per-thread "Don't automatically recycle"; clipped mail exempt; recycled mail sits in Trash for 30 days | **Ext**: retention rule on the SenderRule; RFC 10080 updates the `Expires` header and is in the `rfc/` folder (not read) | v0.2 |
| Big files | An oversized attachment is sent as a download link that never expires and is not tracked | draft-gondwana-email-big-files-01 defines a `Content-External` header so receivers "fetch, verify and keep a linked file" [V I3, abstract] | v0.3 |
| Send as another address | Outside SMTP with username and password; OAuth2 for Gmail and Outlook | Identity plus stored credentials | v0.2 |
| Linked accounts | See several accounts together or one at a time; personal marked with a triangle, work with a square; "redeliver to" moves mail between your accounts | client plus Kith | v0.2 |
| Contact groups | Type a group name in To | ContactCard groups (RFC 9610) | v0.4 |
| Away autoresponder | Per account | **Std** VacationResponse | v0.1 |
| Minimise drafts, write in a new window | Composer docks at the bottom | client | v0.1 |

### 2.5 HEY Calendar

Included with every account; separate phone apps [V H7, H13, H16, H17].

| Element | Behaviour | Maps to |
|---------|-----------|---------|
| Day view | A continuous vertical timeline ("filmstrip"). Events take their real length. A Now line. Blank space is free time, and long free blocks are highlighted. Night hours (22:00 to 06:00, fixed) are collapsed. Overlaps sit side by side. Agenda or timeline toggle on phones. | view |
| Week view | Weeks stacked one after another instead of a month grid: "People think in days and weeks, not months." | view |
| Year view | One screen; only all-day and multi-day events. | view |
| Events | Notifications (several per event), link, notes, location with lookup, invitees by email, countdown, repeat. Repeat choices are limited: weekly, every other week, weekdays, monthly on that date, yearly; an end date or a count. No "first Wednesday of the month". Event colour is the calendar's colour. | JSCalendar Event (RFC 8984) |
| "Sometime this week" | Undated to-dos attached to a week. Unfinished ones float to the next week. No reminders. | JSCalendar Task with a week bucket [I] |
| Habits | Name, icon, colour. One tick per day; visible in day and week views and on the calendar cover. | recurring Task with per-day completion [I] |
| Time tracking | Start a timer from the current point in the timeline, or log past time; lock-screen widgets; export. | Event in a "tracked" calendar [I] |
| Journal | One per account. One rich entry per day with images and links; autosaves. **Cannot be exported.** | a dated Note |
| Day furniture | Name a day ("Day Labels"), set a background photo, circle an event to highlight it, countdowns. | per-day annotation |
| Calendars | Colour-coded sub-calendars; sharing with other HEY users; special "Maybe" and "personal" calendars. | Calendar objects |
| Interop | ICS file import; a read-only ICS feed per calendar ("anyone with this feed URL can see the events"); read-only subscription to outside ICS feeds; invitations handled from the email. | iCalendar, iMIP |
| From mail | "Create event" on a message pre-fills the title from the subject, shows the day to pick a slot, and stores a private link back to the message. | Event with a link to an Email |

In HEY's API everything on a calendar is a **recording** with a type; a repeating event is one
stored series plus written-out days, and a single day is addressed by an `occurrence_id` such as
`4821_2026-09-15` with "apply to current" or "apply to future" [V H16].

**What to take for v0.4**: the stacked-weeks view, "sometime this week" (an honest answer to
tasks without dates), create-event-from-mail with a back link, and one model for events, tasks
and journal entries on one timeline. **Avoid**: no CalDAV and no two-way sync (HEY offers only
ICS files and read-only feeds), repeat rules weaker than iCalendar's, a journal that cannot be
exported.

### 2.6 HEY for Domains and its admin model

- **One domain per account.** "Each HEY for Domains account can host a single domain." More
  domains mean more accounts or outside forwarding [V H8].
- **Setup flow.** The old provider keeps working until "the clearly labeled, final step of
  pointing your MX records over to HEY". Setup takes "10-20 minutes" and you have 30 days to
  finish. Needs TXT, CNAME and MX records. Everyone on the domain must switch. No import
  of old mail [V H8].
- **Records, from public DNS of a HEY for Domains customer (37signals.com) and of hey.com**
  [V H23, queried 2026-11-22]:

  | Purpose | Record |
  |---------|--------|
  | Ownership | apex TXT `hey-verification:<token>` |
  | Inbound | `MX 10 work-mx.app.hey.com.` (personal hey.com uses `home-mx.app.hey.com.`) |
  | DKIM | `heymail._domainkey.<domain> CNAME heymail._domainkey.hey.com.` The key stays with HEY, so HEY can rotate it without the customer touching DNS. |
  | SPF | hey.com itself publishes `v=spf1 include:_spf.hey.com ~all` |
  | DMARC | HEY tells new domains to start with `v=DMARC1; p=none;` and tighten after watching reports [V H17 art. 741]. hey.com runs `p=quarantine`. |
  | MTA-STS | hey.com publishes `v=STSv1; id=20200922120000Z;` |

- **Roles.** Two: user and **Account Manager**. A manager can read and export every user's mail,
  contacts and calendars, manage billing and users, and handle "verifying domain ownership and
  DNS-related records". The original manager cannot be demoted in the product; changing them is
  a support process that may require a court order [V H17 art. 791, 1012].
- **Users.** Removal cannot be undone; the address can be reused; the removed user's mail stays
  in account exports. HEY suggests replacing a departed user with an extension [V H17 art. 824].

**Take**: the staged setup with the MX switch last, the ownership TXT token, DKIM by CNAME
delegation, DMARC beginning at `p=none`. **Avoid**: one domain per tenant, a two-level role
model with an unremovable owner, and a manager who can silently read all mail. Under R14 that
power must be an explicit, logged organisation hook.

### 2.7 HEY's stance on IMAP, import and export

| Topic | HEY's position | Evidence |
|-------|----------------|----------|
| IMAP and POP | None. "HEY doesn't support IMAP or POP." Third-party clients do not work: "HEY treats email in all sorts of special ways, so off-the-shelf 3rd party email apps won't work with HEY." | [V H11] |
| Reading other accounts | Not possible. Forward mail in instead. | [V H2, H11] |
| Import of old mail | None, as a principle: "a fresh start is a blessing, not a curse." Contacts import as vCard. | [V H14, H11] |
| Sending as another address | SMTP with basic authentication; OAuth2 for Gmail and Outlook (Outlook moved to OAuth2 and an API when Microsoft ended basic auth). | [V H2, H13] |
| Export | Mail and attachments as MBOX, contacts as one vCard, calendars as ICS, "as often as you want". The journal is not exportable. Managers can export any user. | [V H12, H17] |
| Leaving | After one paid year the address is kept forever and can forward forever. Forwarding skips spam and can fail DMARC at the receiver; HEY adds ARC. | [V H12] |
| Programmatic access | None until 2026. Now OAuth-based CLI and MCP. | [V H15, H16] |

**Our position should be the reverse on every row but the last two**: JMAP first, IMAP and
SMTP submission for compatibility, import from IMAP on day one (Mailcow's sync jobs show how),
and the same export guarantees. HEY's "special ways" are exactly what section 2.4 maps onto
standard objects, so a standard client loses nothing but the special views.

### 2.8 Keyboard and navigation model

Single keys, no modifier, everywhere outside a text field [V H6]:

| Scope | Keys |
|-------|------|
| Go to | `1` Imbox, `2` The Feed, `3` Paper Trail, `4` Reply Later, `5` Set Aside, `6` Bubble Up, `9` Previously Seen, `0` mail and calendar toggle, `s` or `/` search, `h` or meta+`j` the HEY menu, `?` help |
| Imbox | `w` write (Shift+`w` in a new window), `o` Power Through New, `z` bubbled up |
| On a message | `r` reply now, `l` reply later, `a` set aside, `z` bubble up, `f` forward, `b` label, `v` move, `t` trash, `u` mark unseen, `e` mark seen, `>` see more |
| On a list | `x` select, `j` and `k` or arrows, Enter open, `;` focus the bulk actions menu, then `l`, `a`, `z`, `u`, `i` to Imbox, `p` to Paper Trail, `d` to The Feed, `o` read together, `r` reply together, `b` label, `n` add to collection, `y` sticky, `g` merge, `-` ignore, `t` trash |
| Calendar | `t` today, `d` day, `w` this week, `u` week view, `y` year, `n` new event, `b` habits, `l` time tracking, `j` journal, `k` write in the journal, arrows for previous and next day |
| Any pop-up menu | Enter or Space opens, arrows move, Esc clears the filter text then closes, Tab closes and moves on |

Navigation ideas [V H13, H14, H15]:

- One hub menu instead of a sidebar or folder tree. It holds the six boxes, then collections,
  labels and tools; sections collapse.
- Piles (Reply Later, Set Aside) live at the bottom of the main screen.
- Clicking a row's avatar selects it and raises an action bar on which every action shows its
  shortcut letter.
- Every screen has a URL, and the API can resolve any app URL to its object (`get_by_url`).
- Accessibility: targets WCAG 2.1 AA; axe-core runs inside the system tests on every page a
  test visits; a "skip to main content" link; screen-reader users take part in testing
  [V H14 accessibility page].

**Take all of it**: the single-key scheme (it is Gmail's, extended coherently), shortcut letters
shown on the action bar, the bulk-menu focus key, axe-core in CI, and URL-addressable everything.

### 2.9 The agent surface: the best current model of a "good API" for mail

HEY's MCP server is worth copying nearly verbatim as a design for our agent-facing layer over
JMAP [V H15]:

- 45 tools in three classes: Read (22), Write (20), Sensitive write (3: `send_draft`,
  `screen_in_sender`, `delete_todo`). Each declares MCP hints (`readOnlyHint`,
  `destructiveHint`, `idempotentHint`, `openWorldHint`). Only `send_draft` is open-world.
- Three permissions chosen at connect time: **read**, **write**, **send** (send is off by
  default). "A call the connection's permissions don't cover is refused before anything
  reaches HEY."
- The two tools that affect other people ask the human to confirm every time through MCP form
  elicitation and are **not even listed** to clients that cannot ask (those see 43 tools). If
  the draft changes after the confirmation, it is not sent. The server never retries a send.
- Every object lists the sender-written fields in an `_untrusted` array by path (`from.name`,
  `to[].address`), so a model can tell the sender's words from the user's. Bodies come wrapped
  in an `<email-content>` block. This is prompt-injection defence built into the data shape.
- Content from unscreened senders and spam is withheld, with
  `withheld: { reason, fields, note }`.
- No tool returns attachment content. Results are capped at 100 KB with explicit paging
  (`next_page`, `next_offset`, `truncation.continue`).
- The assistant cannot delete or trash mail and cannot change calendar events.
- Access is revocable in one place (Login and Security, Connected Apps).
- CLI conventions: JSON when piped, a built-in `--jq`, `--ids-only`, `--count`, stable exit
  codes, `--dry-run` on sends, and `hey watch`, which prints one JSON line per change with
  `--since`, `--exit-on-first` and `--run-sync` or `--run-async` hooks [V H16].

Verdict: the permission split and the `_untrusted` marking belong in **v0.1** API design,
because Kith scopes and Cedar policies have to express read, write and send from the start. The
MCP server and CLI can ship in **v0.2**.

### 2.10 What to avoid from HEY

1. **No IMAP, no import, no third-party clients.** It cost HEY the whole migration market and
   contradicts R3.
2. **No end-to-end encryption**, by stated policy [V H9]. Contradicts R14.
3. **Irreversible actions**: merge cannot be undone; user removal cannot be undone; two-factor
   cannot be turned off.
4. **Removed basics**: no archive, no unread counts, no badges, 150-character signatures. Keep
   them as defaults if we like them, never as the only option.
5. **One domain per organisation account** [V H8].
6. **Closed formats inside**: the journal cannot be exported; clips, workflows and stickies are
   not in the MBOX export [I from H12, H17].
7. **A proxy that fetches on open** is weaker than R4 requires (2.4.6).
8. **Server-rendered UI** means no offline use on web or desktop (2.1), which owner message 9
   now asks for.
9. **Per-thread routing surprises**: notifications formatted as replies bypass the sender's
   box [V H17 art. 840]. Route on the sender rule first and treat "it is a reply" as a
   tie-breaker only for threads the user has taken part in [I].

---

## 3. Mailcow

"mailcow: dockerized", by The Infrastructure Company GmbH (Servercow). GPL-3.0 [V M20]. Monthly
releases named YYYY-MM with lettered revisions; the current one is **2026-11b** (2026-11-19)
[V M17]. Three branches: master (stable), nightly, legacy [V M6, M7]. Business model: support
contracts, a managed offering, and a one-time "Stay Awesome License" [V M1]. Public demos at
demo.mailcow.email and nightly-demo.mailcow.email with published credentials [V M1].

### 3.1 The stack: 18 containers

From `docker-compose.yml` on master, fetched 2026-11-22 [V M5], with roles from the
documentation index [V M1]:

| # | Service | Image and version | What it contributes | In our single binary |
|---|---------|-------------------|---------------------|----------------------|
| 1 | postfix-mailcow | ghcr.io/mailcow/postfix 3.10.13 | MTA: SMTP 25, SMTPS 465, submission 587; queue | built-in SMTP server and queue |
| 2 | postfix-tlspol-mailcow | postfix-tlspol 1.14.5 | Resolves MTA-STS and DANE/TLSA policy for outbound TLS ("DANE preferred") | built-in outbound TLS policy resolver |
| 3 | dovecot-mailcow | dovecot 2.3.21.1 | IMAP 143/993, POP3 110/995, ManageSieve 4190, LMTP delivery, Sieve, quota, full-text search (Flatcurve, a Xapian index; replaced Solr in January 2025) | built-in store, JMAP, IMAP, Sieve, search |
| 4 | rspamd-mailcow | rspamd 4.2.3 | Spam scoring, Bayes learning, fuzzy hashes, greylisting, DKIM and ARC signing, rate limits, DMARC | built-in filter pipeline (largest item) |
| 5 | clamd-mailcow | clamd 1.4.7 | Antivirus; optional (`SKIP_CLAMD`) | optional sidecar over the clamd protocol |
| 6 | olefy-mailcow | olefy 1.16 | Office macro analysis through oletools; optional | optional sidecar |
| 7 | sogo-mailcow | SOGo 5.12.13 | Webmail, CalDAV, CardDAV, ActiveSync; optional | built-in web client and groupware |
| 8 | memcached-mailcow | memcached | Cache for SOGo | not needed |
| 9 | mysql-mailcow | MariaDB 10.11 | Configuration, users, quarantine, logs | Postgres |
| 10 | redis-mailcow | Redis 7.4.12 | Spam statistics, DKIM keys, ban lists, logs | Postgres |
| 11 | php-fpm-mailcow | PHP 8.2.36 | The mailcow UI and API; also runs schema migrations at start | built-in admin UI and API |
| 12 | nginx-mailcow | nginx 1.30.7 | TLS termination, UI, autodiscover, autoconfig, MTA-STS policy | built-in HTTP server |
| 13 | acme-mailcow | acme 1.99 | Let's Encrypt for the host name plus `autodiscover.` and `autoconfig.` of every domain; HTTP-01, or DNS-01 through acme.sh providers | built-in ACME client |
| 14 | unbound-mailcow | unbound 1.26.2 | A private validating resolver, because shared resolvers hit DNSBL rate limits and DNSSEC is needed for DANE | built-in resolver, or a required local one |
| 15 | netfilter-mailcow | netfilter 1.67 | fail2ban equivalent: reads container logs, bans networks in an iptables chain | built-in rate limiter and ban list; no iptables |
| 16 | watchdog-mailcow | watchdog 2.13 | Health checks with thresholds, restarts containers, mails the admin | built-in health checks; `/healthz` |
| 17 | dockerapi-mailcow | dockerapi 2.16 | Lets the UI restart and inspect containers through the Docker socket | not needed |
| 18 | ofelia-mailcow | mcuadros/ofelia | Cron for containers (sync jobs, sieve cleanup) | built-in scheduler |

Twelve named volumes hold state: `vmail`, `vmail-index`, `mysql`, `mysql-socket`, `redis`,
`rspamd`, `postfix`, `postfix-tlspol`, `crypt`, `sogo-web`, `sogo-userdata-backup`, `clamd-db`
[V M5]. Mail on disk is compressed with lz4 and encrypted with a single server key pair kept in
`crypt-vol-1`: at-rest encryption only; lose that volume and the mail is unreadable [V M1, M16].

**Reading.** Seven of the 18 exist only to glue the others together (memcached, redis,
dockerapi, ofelia, watchdog, nginx, php-fpm). The parts that carry real engineering are four:
MTA and queue, store and protocols, spam filter, admin UI. Rspamd is the hardest to replace
in-process; the realistic v0.1 is a native pipeline for authentication, DNSBL, rate limits and
a Bayes classifier, with an option to hand scoring to an external rspamd [I].

### 3.2 Installation flow and requirements

Requirements [V M2]:

| Item | Value |
|------|-------|
| RAM | "Minimum 6 GiB + 1 GiB swap (default config)". "8 GiB RAM are recommended for ~5 to 10 users". 15 ActiveSync phones plus about 50 concurrent IMAP connections: plan 16 GiB. |
| Why | "A single SOGo worker can acquire ~350 MiB RAM before it gets purged"; the default starts 20 workers. ClamAV and Flatcurve "can be greedy with RAM". |
| Disk | 20 GiB without mail |
| CPU | 1 GHz; x86_64 or ARM64 |
| Not supported | OpenVZ, Virtuozzo, LXC; any NAS |
| OS | Debian 11 to 13, Ubuntu 22.04 or newer, Alma 8 and 9, Rocky 9; Alpine with adjustments |
| Software | Docker 24.0.0 or newer, Compose 2.0 or newer; git, openssl, curl, awk, sha1sum, grep, cut, jq |
| Inbound ports | 25, 465, 587, 143, 993, 110, 995, 4190, 80, 443 |
| Outbound | 25 and 465 anywhere; DNS 53; GitHub and container registries; ClamAV signatures (rsync 873); fuzzy and map servers of mailcow, rspamd and abuse.ch; ICMP to 1.1.1.1, 8.8.8.8, 9.9.9.9 as a connectivity check |
| Host firewall | Documented as a "Danger": firewalld and ufw conflict with Docker; rules must go in the DOCKER-USER chain |
| Clock | NTP required (TOTP depends on it) |
| PTR | Reverse DNS for IPv4 and IPv6 must equal the mail host name |

Flow [V M4, M6]:

```
cd /opt && git clone https://github.com/mailcow/mailcow-dockerized && cd mailcow-dockerized
./generate_config.sh        # interactive
docker compose pull && docker compose up -d
# then https://<MAILCOW_HOSTNAME>/admin, user admin, password moohoo
```

`generate_config.sh` asks four things: the mail host FQDN (with a warning if it looks wrong),
the time zone (detected), whether to disable ClamAV when RAM is 2.5 GiB or less, and the
branch. It then writes `mailcow.conf` with random database and Redis passwords, every port and
bind address, and about forty switches (`SKIP_LETS_ENCRYPT`, `ACME_DNS_CHALLENGE`, `SKIP_CLAMD`,
`SKIP_OLEFY`, `SKIP_SOGO`, `SKIP_FTS`, `FTS_HEAP=128`, `USE_WATCHDOG`, `API_KEY`, ...), and
generates a snake-oil certificate so the stack can start before ACME succeeds [V M6].

**Take**: one command to a working system; a generated, commented config file; a temporary
certificate so first start never blocks on DNS; a memory check that adapts defaults. **Avoid**:
a fixed default admin password (`admin` / `moohoo`); requiring git and a source checkout to
run a release; fighting the host firewall.

### 3.3 The admin UI, feature by feature

Field names are from the OpenAPI document [V M10] and UI strings from the English language
file [V M11] unless another source is given. Mailcow has three logins: administrator
(`/admin`), domain administrator (`/domainadmin`) and mailbox user (`/`) [V M1].

**Domains** (`add/domain`): `domain` (stored lower-case, IDN as punycode), `description`,
`template`, `aliases` (maximum number), `mailboxes` (maximum number), `defquota` and `maxquota`
(MiB per mailbox, neither may be 0), `quota` (whole domain, MiB), `active`, `gal` (global
address list), `backupmx` with `relay_all_recipients` and `relay_unknown_only`, `tags`,
`rl_value` and `rl_frame` (rate limit), `dkim_selector` and `key_size` (a DKIM key is created
with the domain), `restart_sogo`. Edit tabs add: spam filter (domain allow and deny lists), a
domain-wide footer (HTML and plain variants, placeholders such as `{= from_name =}` and custom
mailbox attributes, exclusions, skip on replies) and MTA-STS [V M12, M15]. Domain templates
exist.

**Mailboxes** (`MailboxAdd`): `local_part`, `domain`, `name`, `authsource` (mailcow, keycloak,
generic-oidc, ldap), `password` (empty for a shared mailbox), `template`, `quota` (MiB, 0 means
unlimited and needs an ACL), `active` with three states (1 active, 0 inactive, 2 login disabled
but mail accepted), up to 26 `tags`, per-protocol switches (`imap_access`, `pop3_access`,
`smtp_access`, `sieve_access`, `eas_access`, `dav_access`, `sogo_access`), `force_pw_update`,
`force_tfa`, `tls_enforce_in`, `tls_enforce_out`, `relayhost`, custom attributes, a recovery
address. Also: last-login display and reset, mailbox rename, quota notification templates.

**Aliases** (`add/alias`): `address`, `goto` (list), or one of three sinks: `goto_null`
(discard), `goto_spam` (learn as spam), `goto_ham` (learn as ham); `active`; `sogo_visible`;
`internal` (reachable only from its own domain and its alias domains); `sender_allowed` (the
destinations may send as the alias); `public_comment`; `private_comment`. A catch-all is an
alias `@domain`.

**Alias domains** (`add/alias-domain`): `alias_domain`, `target_domain`, own rate limit, own
DKIM key. Every address of the target also exists in the alias domain [V M13].

**The sender and receiver model** [V M13]: a mailbox may send as its own address, its aliases,
and those addresses in alias domains. A catch-all does not grant send-as. Administrators can
delegate send-as between mailboxes or switch the sender check off for a domain. This is a
complete rule set worth copying as Cedar policies.

**Groups** (new in 2026-11, "Mailbox Groups") [V M12, M17]: one object gives its members a
distribution address ("Managed by group", optionally internal-only), send-as rights, shared
mailbox access (Read, Write, Full access; folders appear under `Shared/<mailbox>/`), shared
calendars and address books, and a mailbox template with a priority. Groups sync from Keycloak
or LDAP.

**Resources** (`add/resource`): `domain`, `description`, `kind`, `multiple_bookings`, `active`.
Rooms and equipment for calendar booking.

**Quotas**: per mailbox, per-domain default and maximum, per-domain total; quota warning mails
from a Jinja template with `username` and `percent` [V M12].

**Rate limits** (`rl-domain`, `rl-mbox`): a number of messages per second, minute, hour or
day, per domain or mailbox; hits are logged (`logs/ratelimited`) and a hash can be reset
(`rlhash`).

**App passwords** (`add/app-passwd`): `app_name`, password (checked against the policy),
`protocols` (any of imap, smtp, pop3, sieve, dav, eas), `active`. A mailbox with two-factor
turned on must use app passwords in mail clients; its real password is refused there. An app
password never allows a protocol the mailbox itself does not [V M12].

**Two-factor** [V M12]: TOTP, WebAuthn (several keys per user; optional restriction to trusted
vendor attestation roots with `WEBAUTHN_ONLY_TRUSTED_VENDORS`), Yubico OTP. Forced 2FA arrived
in 2026-03 [V M17]. Passwordless WebAuthn login exists for administrators and domain
administrators only, using discoverable credentials. A separate password policy (length, upper
and lower case, digits, special characters) and a forgot-password flow through a backup address
(3 tokens, 15 minutes each by default).

**DKIM page** ("ARC/DKIM keys"): per domain a selector and an RSA key length; states "Key
valid", "Key missing", "Key unused"; bulk "Select domains with missing keys"; duplicate a key
from one domain to others; import a private key; the public record is shown ready to paste;
private-key visibility is a config switch [V M11, M12]. RSA only in the fields I saw.

**DNS check dialog**: section 3.4.

**Quarantine** [V M11, M12]: rspamd-rejected mail is saved to the database ("the sender will
not be given the impression of a delivered mail"), as is a copy of mail filed to Junk. Admin
settings: retention count per mailbox (0 switches the feature off), maximum size in MiB,
maximum age in days, a score above which no notification is sent (default 9999.0), release
format (as an attachment, or the unmodified original), excluded domains, notification sender,
subject and HTML template (Jinja variables `username`, `counter`, `hostname`, `quarantine_acl`,
and per item `qhash`, `id`, `subject`, `score`, `sender`, `created`, `action`), and BCC or
redirect of all notifications. Per user: notification interval (never, hourly, daily, weekly)
and category (Rejected, Junk folder, both). Each item shows sender (SMTP and header), subject,
attachments, a danger level (Neutral, Low, Medium, High) and the rspamd symbols. Actions:
Release, "Learn as spam and delete", delete; notification mails carry quick release and quick
delete links. An item is notified once.

**Sync jobs** (migration) [V M14]: imapsync runs on a schedule. A *sync source* (host, port,
encryption, certificate verification, auth PLAIN, LOGIN, CRAM-MD5 or XOAUTH2) is defined once,
with visibility (all users, some domains, some mailboxes), and reused by jobs. Presets for
Gmail, GMX, WEB.DE, T-Online, iCloud, Yahoo, IONOS, STRATO, and for administrators Microsoft
365 and Google with OAuth2 (user sign-in or client credentials). A job has a destination
mailbox, remote credentials and custom imapsync parameters from an allow list. The list shows
status (Waiting, Running, Inactive), "Last run result" (Success, Wrong username or password,
Can't connect, Problem with encrypted connection, Target mailbox is over quota, OAuth token not
ready, Check log) and the log. A shield icon marks sources whose certificate is not verified.

**Queue manager** [V M11]: lists queued mail with the error text. Actions: Flush queue,
Deliver, Hold, Unhold, Delete all, Show message (`postcat/{qid}`). Old items expire on their
own.

**Logs** (`logs/*`): acme, api, autodiscover, cron, dovecot, netfilter, postfix, ratelimited,
rspamd-history, rspamd-stats, sasl, sogo, ui, watchdog. Fourteen views. `LOG_LINES=9999` kept
per log [V M6].

**API** [V M10, M12]: OpenAPI 3.1.0 served at `/api`; 240 paths under `/api/v1/` in the pattern
`get|add|edit|delete/<object>`; header `X-API-Key`; keys are read-only or read-write, bound to
an IP allow list (or "skip IP check"), individually deactivated or regenerated; two service
keys can be set in `mailcow.conf`; every request is logged; "A key acts as an administrator".
The UI string still says "The API is a work in progress."

**Per-domain administrators** (`add/domain-admin`, `da-acl`) [V M10, M13]: username, password,
list of domains, and 20 ACL switches: `syncjobs`, `quarantine`, `login_as`, `sogo_access`,
`app_passwds`, `bcc_maps`, `pushover`, `filters`, `ratelimit`, `spam_policy`,
`extend_sender_acl`, `unlimited_quota`, `protocol_access`, `smtp_ip_access`, `alias_domains`,
`mailbox_relayhost`, `domain_relayhost`, `domain_desc`, `alias_external_goto`,
`mailbox_groups`. Mailbox users have 15: `spam_alias`, `tls_policy`, `spam_score`,
`spam_policy`, `delimiter_action`, `syncjobs`, `eas_reset`, `sogo_profile_reset`, `pushover`,
`quarantine`, `quarantine_attachments`, `quarantine_notification`, `quarantine_category`,
`app_passwds`, `pw_reset`. When a domain administrator logs in as a user, the administrator's
ACL wins for overlapping modules. Single sign-on from domain administrator to user exists
(`sso/domain-admin`).

**Temporary aliases** (`time_limited_alias`): a user creates a throwaway address with a
`validity` in hours, a `description` and a `permanent` flag; the list shows "Valid until" and
"Time left"; extend or delete [V M10, M11, M12].

**Spam score and lists**: per user a two-value setting "low,high" (example and default
`6,12`): above the first, mail is tagged and moved to Junk (yellow); above the second, it is
rejected at SMTP (red). Allow and deny lists per user and per domain (`policy_wl_*`,
`policy_bl_*`), a user entry overriding the domain's; global regex maps; per-object rspamd
setting overrides (`rsetting`) [V M10, M11, M12].

**Sub-addressing**: for `me+tag@`, the user picks: file into a subfolder named after the tag,
or prefix the subject with `[tag]` [V M12].

**TLS policy** [V M15]: per user, "Enforce TLS incoming" and "Enforce TLS outgoing". Per
destination (admin), a policy map with `dest`, `policy` (none, may, encrypt, dane, dane-only,
fingerprint, verify, secure) and `parameters`. Since 2025-09 outbound mail honours the
recipient's DANE and MTA-STS policy by default, which stops delivery to domains with broken
TLSA records; the override map is the escape hatch. MTA-STS for hosted domains is a tab on the
domain (version, mode none, testing or enforce, max age, MX list); the policy file is generated
dynamically and the `id` bumps on every change.

**Relay hosts and transports** [V M10, M15]: "sender-dependent transports" are a list of smart
hosts (`hostname`, `username`, `password`, with the warning "authentication data ... will be
stored as plain text") selectable per domain or mailbox, with a **Test** button that runs a
real SMTP transaction and shows the dialogue. Transport maps route by destination (`destination`,
`nexthop`, credentials, `is_mx_based`). Also forwarding hosts (`fwdhost`, with or without spam
filtering), recipient maps (rewrite) and BCC maps.

**Backup and restore** [V M8]: `helper-scripts/backup_and_restore.sh backup
(vmail|crypt|redis|rspamd|postfix|mysql|all) [--delete-days n]`, tar plus zstd per volume,
`mariabackup` for the database, `THREADS=n`, `MAILCOW_BACKUP_LOCATION` for unattended runs.
Restore is a numbered menu: pick a backup, pick components. An rspamd backup cannot be restored
across CPU architectures. A second script, `create_cold_standby.sh`, rsyncs everything to a
standby host over SSH. The docs' motto is "#nobackupnopity".

**Update script** [V M7]: `./update.sh` updates itself first and restarts if it changed, checks
connectivity, validates the compose file, saves a diff of local changes, prefetches images,
stops the stack, migrates config options, commits local state to git ("Before update on
<date>"), merges upstream with strategy "theirs", pulls and starts. Flags: `--check`,
`--prefetch`, `--skip-start`, `--gc`, `--ours`, `--force`, `--nightly`, `--stable`, `--legacy`,
`--dev`. Pre- and post-hooks. Major releases show the release notes and ask. The database is
migrated by php-fpm on first start; other services wait up to 5 minutes. **Rollback is not
supported without a database backup** ("An older version cannot use the newer database").

**Identity providers** [V M12]: Keycloak, LDAP or Active Directory, and generic OIDC. For the
first two, a background sync imports users, updates names and templates, and "offboards"
(disables login but keeps accepting mail) when a user is disabled or missing in two complete
runs. Safety: a run changes nothing if the user list was incomplete, and is **blocked** if it
would disable more than a "Change limit" (default 10%) of mailboxes; "Preview" and "Run
without limit" exist. Mailboxes link to the provider's immutable ID, so a recycled email
address cannot take over an old mailbox.

**Netfilter** [V M12]: counts failed logins per network across IMAP, POP3, SMTP AUTH, Sieve,
ActiveSync, DAV, the UI and SOGo, including wrong 2FA codes; bans for a ban time that doubles
on each repeat up to a maximum; IPv4 and IPv6 prefix sizes; allow and deny lists that take
host names. It does **not** count logins with a correct password that policy refuses (a
disabled protocol, a missing app password), "so a misconfigured mail client does not get a
whole network banned". Identity-provider outages are answered with a temporary failure and are
not counted. Regex rules must be anchored at line start so client-controlled text cannot match.

**Watchdog** [V M16]: per-service failure thresholds (nginx 5, unbound 5, redis 5, mysql 5,
sogo 3, postfix 8 by sending a test mail, clamd 15, dovecot 12, php-fpm 5, rspamd 5, olefy 5),
automatic restarts, and notifications for rate-limit hits, bans, ACME problems, and a mail
queue above 30 for a sustained period.

**Look and text** [V M12]: since 2026-10, themes are folders with `theme.css`, optional
`dark.css`, `bootstrap.css` and `theme.json`, driven by CSS variables such as `--mc-primary`;
selected in the UI; plus a logo (with a dark-mode variant), site title, login help text,
announcements, footer and extra app links.

**Client setup**: autodiscover and autoconfig endpoints, and an Apple profile generator [V M9, R].

### 3.4 The DNS check dialog, exactly

Source: `data/web/inc/ajax/dns_diagnostics.php` and the `diagnostics` strings [V M9, M11]. It
opens from a "DNS" button on each domain and is available to administrators and domain
administrators.

**Layout.** A striped table with four columns: **Name**, **Type**, **Correct Data**, **Current
State**. Below it a **Download** button that builds a zone file in the browser, two footnotes,
and the note: "changes made to DNS may take up to 24 hours to correctly have their current
state reflected on this page."

**How it marks a row.**

| Marker | Rendering | Meaning |
|--------|-----------|---------|
| good | green check icon (`bi-check-lg text-success`) | the live record matches |
| missing | red cross icon (`bi-x-lg text-danger`) | used when the host name is a CNAME where an address record is required |
| no match | the live value or values are printed in place of an icon | a record exists but differs |
| optional | superscript 2 | footnote 2: "This record is optional." A missing or wrong optional record is shown as optional, never as an error. |
| derived | superscript 1 | footnote 1: "Value derived from A/AAAA record. This is supported as long as the record points to the correct resource." A CNAME row passes if the name has address records equal to the target's. |

A row with no live record shows only the superscript 2, whether or not the record is optional,
because the state variable starts as "optional" (`$state = state_optional;`, line 296, the same
on the master, nightly and staging branches) and nothing later sets it to "missing" for an empty
answer [V M9]. So a missing MX and a missing DMARC record look alike. That is a real usability
flaw, and I read it from the code, not from a running instance.

**Rows, in order.**

| # | Name | Type | Correct Data | Who sees it | Check |
|---|------|------|--------------|-------------|-------|
| 1 | `<mail host>` | A | server IPv4, obtained by asking `ip4.mailcow.email` | admin only | equality; a CNAME here is an error |
| 2 | `<reversed IPv4>.in-addr.arpa` | PTR | `<mail host>` | admin only | equality |
| 3 | `<mail host>` | AAAA | server IPv6 from `ip6.mailcow.email`, expanded | admin, if IPv6 exists | equality after expansion |
| 4 | `<reversed nibbles>.ip6.arpa` | PTR | `<mail host>` | admin, if IPv6 exists | equality |
| 5 | `_25._tcp.<smtp host>` | TLSA | digest generated from the live certificate | admin only | compares usage, selector, matching type and data |
| 6 | `<domain>` | MX | `<mail host>` | all | equality |
| 7 | `autodiscover.<domain>` | CNAME | `<mail host>` | not for alias domains | equality, or derived |
| 8 | `_autodiscover._tcp.<domain>` | SRV | `<mail host> <https port>` | not for alias domains | target and port |
| 9 | `autoconfig.<domain>` | CNAME | `<mail host>` | not for alias domains | equality, or derived |
| 10 | `mta-sts.<domain>` | CNAME | `<mail host>` | only if MTA-STS is active | equality, or derived |
| 11 | `_mta-sts.<domain>` | TXT | `v=<version>;id=<id>;` | only if MTA-STS is active | case-insensitive equality |
| 12 | `_smtp._tls.<domain>` | TXT | a link to TLS-RPT syntax help | only if MTA-STS is active | none |
| 13 | `<domain>` | TXT (SPF) | a link to SPF syntax help | all; optional | resolves the SPF record recursively (`get_spf_allowed_hosts`) and passes if the server's IPv4 and IPv6 are both allowed; always prints the live record |
| 14 | `_dmarc.<domain>` | TXT | a link to a DMARC assistant | all; optional | none; prints the live record |
| 15 | `<selector>._domainkey.<domain>` | TXT | the full DKIM record | if a key exists | compares only the `p=` value, with a regex that requires `k=rsa` |
| 16+ | `_pop3._tcp`, `_pop3s._tcp`, `_imap._tcp`, `_imaps._tcp`, `_submission._tcp`, `_smtps._tcp`, `_sieve._tcp` | SRV | `<host> <port>` | only when the configured port differs from the default, or `. 0` when the live record already says "not offered" | target and port |

**Zone file download.** `$ORIGIN <domain>.` followed by one line per row in the form
`label IN TYPE value`, host names made absolute with a trailing dot. For SPF, DMARC and TLS-RPT
it writes the live value if one exists; otherwise a commented line with `**TODO**` [V M9].

**What it does not do** [V M9]:

1. No proof of domain ownership. A domain is trusted the moment an administrator types it.
2. No judgement of SPF or DMARC quality beyond "our IPs are allowed". `p=none` and `+all` pass
   silently.
3. No reachability tests: port 25 from outside, STARTTLS, certificate names, whether the
   MTA-STS policy file is actually served, blocklist status.
4. It asks whatever resolver PHP uses, once, when the dialog opens. No authoritative lookups,
   no propagation view, no history, no alert when a record later breaks.
5. One status column carries four meanings, and "missing" hides behind "optional".
6. The server's own IP comes from a third-party service (`ip4.mailcow.email`).
7. The DKIM comparison assumes RSA.

**Recommendation for our setup check** (owned in detail by `dns.md`): keep Mailcow's table and
zone-file export, and add what it lacks.

| Add | Why |
|-----|-----|
| An ownership token first (a TXT such as `kin-verification=<token>`, as HEY does with `hey-verification:` [V H23]); the domain stays "pending" until it resolves. | Multi-tenant safety: nobody can claim a domain they do not control. |
| Explicit states per record: `ok`, `missing`, `mismatch`, `weak`, `not-applicable`; each with a severity (blocks receiving, blocks sending, hurts deliverability, optional). | Fixes Mailcow's overloaded column. |
| A domain-level state machine: `pending-verification`, `verified`, `receiving` (MX points here), `sending` (SPF and DKIM pass), `hardened` (DMARC at quarantine or reject, MTA-STS enforce, TLS-RPT). | Lets the UI say what works now and what the next step is; matches HEY's "switch MX last" flow. |
| Lookups at the authoritative servers as well as a public resolver, with timestamps. | Shows propagation honestly. |
| Live probes from outside the host: connect to port 25, STARTTLS, certificate check, fetch `https://mta-sts.<domain>/.well-known/mta-sts.txt`, send a test message through the loop. | DNS being right does not mean mail flows. |
| DKIM by CNAME to a name we control, as an option. | Key rotation without customer action (HEY does this [V H23]). |
| A background recheck with alerts, and the result stored. | Catches expiry and accidental deletion. |
| Copy buttons, per-provider instructions, and an optional push through DNS provider APIs. | Most failed setups are paste errors [I]. |
| JSON from the same endpoint. | The admin API, Terraform and CI can use it. |

### 3.5 What users praise and complain about

| Theme | Evidence |
|-------|----------|
| **Praise: completeness and maturity.** One install gives mail, groupware, filtering, quarantine and a real admin UI; comparison sites describe it as the more mature and safer choice against newer single-binary servers. | [S M19] |
| **Praise: the update routine** is a single script on a monthly cadence, with security revisions within days (three revisions of 2026-05; a PHP security revision on 2026-11-19). | [V M7, M17] |
| **Complaint: resource use.** 6 GiB minimum by the project's own figures; comparisons put Stalwart at about 128 MB idle in one container. | [V M2] [S M19] |
| **Complaint: SOGo.** The webmail and groupware are a separate product with their own look, their own theming procedure (a 12-step process involving the browser console), their own TOTP, no password policy awareness, and 350 MiB per worker. Skipping SOGo is "experimental, unsupported". | [V M2, M6, M12, M16] |
| **Complaint: no JMAP.** Issue #7314 "Support JMAP using JSON APIs over HTTP", open since 2026-07-02. Replies: "Mailcow is pretty tightly coupled to Dovecot at the moment, and unfortunately Dovecot have no plans to implement JMAP"; it "would only make sense to make a complete rebundle of mailcow with Stalwart". An earlier request, #3133, dates from 2019. | [V M18] |
| **Complaint: upgrades cannot be rolled back** without a database backup, and local changes are merged with git. A typo in the Compose version check broke `update.sh` for Compose v5 users in 2025-12. | [V M7, M17] |
| **Complaint: host integration.** Conflicts with firewalld and ufw; cannot run in LXC or on a NAS; MTU and IPv6 pitfalls. | [V M2, M4] |
| **Complaint: single-node.** No clustering in the product; "cold standby" by rsync is the high-availability story. | [V M8] |
| **Risk: maintainer concentration.** A lead developer announced leaving on 2026-04-24. | [V M17] |

### 3.6 Checklist: admin features our single binary must cover

Priority order. P0 is needed for v0.1, P1 for v0.2, P2 later.

**P0**

- [ ] Domains: create, verify ownership, activate; per-domain limits (mailboxes, aliases,
      default and maximum mailbox quota, total quota); tags; templates.
- [ ] The DNS setup check of section 3.4, with JSON output and zone-file export.
- [ ] DKIM keys per domain: selector, RSA 2048 and Ed25519, rotation with overlap, import; ARC
      sealing on forwards.
- [ ] Mailboxes: create, three activity states (active, login disabled but receiving,
      inactive), quota, per-protocol access switches, forced password change, forced
      two-factor, shared mailboxes without a login.
- [ ] Aliases with multiple destinations; discard sink; catch-all; internal-only flag;
      send-as flag; alias domains.
- [ ] The sender model: who may send as which address, enforced at submission.
- [ ] App passwords scoped by protocol; TOTP and WebAuthn; password policy. (Kith provides the
      identities; the mail protocols still need scoped credentials for non-OIDC clients.)
- [ ] Login abuse protection with allow and deny lists, an unban action, and the rule that
      policy refusals are not counted as failed logins.
- [ ] Spam controls: per-user junk and reject thresholds; per-user and per-domain allow and
      deny lists; learn-spam and learn-ham actions.
- [ ] Quarantine with user digests (never, hourly, daily, weekly), release, learn and delete;
      retention count, size and age limits.
- [ ] Queue manager: list with errors, deliver now, hold, release, delete, view message.
- [ ] TLS: built-in ACME (HTTP-01 and DNS-01); MTA-STS policy hosting per domain; outbound DANE
      and MTA-STS enforcement with a per-destination override map; TLS-RPT.
- [ ] Logs by subsystem with search; an audit log of administrative actions.
- [ ] Admin API with an OpenAPI document; keys with read-only or read-write scope and IP allow
      lists; request log.
- [ ] Roles: instance administrator, organisation (domain) administrator with switchable
      rights, user self-service rights; audited "log in as".
- [ ] `kin backup`, `kin restore` (tested across architectures), `kin upgrade` with a
      pre-flight check, prefetch, automatic pre-upgrade snapshot and a documented rollback.
- [ ] Health endpoint and self-checks with notifications (the watchdog's job).

**P1**

- [ ] Rate limits per domain and per mailbox, with a log of hits.
- [ ] Smart hosts per domain or mailbox with a **Test** button; destination transport maps;
      forwarding hosts; recipient rewrite maps; BCC maps (the compliance copy hook).
- [ ] IMAP import jobs with OAuth2 for Microsoft 365 and Google, provider presets, a status
      column and a readable last-run result.
- [ ] Temporary aliases; sub-addressing behaviour (subfolder or subject tag).
- [ ] Groups: distribution address, send-as, shared mailbox, shared calendar, template.
- [ ] Directory sync (LDAP, OIDC, SCIM) with offboarding that disables login but keeps
      receiving, a change-limit safety stop, and a preview.
- [ ] Domain-wide footer; editable notification templates; forgot-password by backup address.
- [ ] Resources (rooms, equipment) for the calendar.
- [ ] Theming: CSS variables, light and dark, logo, texts, extra links.

**P2**

- [ ] Global regex filter maps; per-object filter setting overrides; antivirus and macro
      scanning through sidecars; push hooks; ActiveSync (probably never).

### 3.7 What to avoid from Mailcow

1. Eighteen processes and a Docker socket in the control plane.
2. A second product for the user interface (SOGo), with its own sessions, themes and limits.
3. Secrets in plain text: relay passwords are stored unencrypted and the UI says so [V M11].
4. One server-held key for all mail at rest [V M16]. R14 needs per-user or per-group keys.
5. An API key that "acts as an administrator" with only read or write as scopes [V M10].
6. Configuration split between a file, a database and PHP overrides, with restarts needed for
   some and not others [V M12].
7. Upgrades without rollback.
8. A DNS check that cannot say "missing" (3.4).

---

## 4. Nextcloud

Nextcloud GmbH and community. Server licence AGPL-3.0-only [V N2]. A PHP application with a
Vue front end; Postgres, MySQL or MariaDB; Apache or nginx with PHP-FPM; PHP 8.3 to 8.5
[V N22].

### 4.1 Product map and how the Hub releases bundle it

**Versions today** [V N1, N2, N3]: the server is at **35.0.3** (2026-11-12). Maintained majors:
35, 34 (34.0.6) and 33 (33.0.11). `master` is 36.0.0 dev. A new major "approximately every
sixteen weeks", a maintenance release "approximately every four weeks", each major supported
for one year.

**"Hub" is the marketing name for a server major plus the first-party apps released with it.**
Since 2025 the name carries a year and a season [V N1]:

| Hub name | Server | Released | Headline items |
|----------|--------|----------|----------------|
| Hub 26 Winter | 33.0.0 | 2026-02-18 | "Reclaim your digital autonomy"; a user-level export and import tool for moving between instances, covering Mail, Contacts, Calendar, Tables and Deck |
| Hub 26 Spring | 34.0.0 | 2026-06-09 | Office "powered by Collabora or Euro-Office"; delegation of calendars, meetings and mailboxes; Gantt charts and dependencies in Deck; Assistant acting across files, mail and forms |
| Hub 26 Summer | 35.0.0 | 2026-09-16 | A Teams app giving each team its own space; Tables; channels and announcements in Talk; comments and footnotes in Text; Assistant "skills" and OCR; new Photos; a desktop Office app |

**The products** [V N1, N26, R for app details]:

| Product | What it is | Notes |
|---------|-----------|-------|
| **Files** | Sync and share: the core | section 4.2 |
| **Talk** | Chat, calls, video conferencing; a "high performance backend" (signalling, TURN) and a recording server are separate services | [V N20] |
| **Groupware** | Mail (an IMAP client app, not a mail server), Calendar (CalDAV), Contacts (CardDAV) | Roundcube is also listed among Nextcloud's products [V N1] |
| **Office** | Now "Nextcloud Office (powered by Euro-Office)", which needs a separate Document Server, with Collabora Online as the supported alternative; a third option, Thinkfree, is listed on the site | [V N1, N26] |
| **Assistant** | Local or hosted AI through a task-processing API; most AI apps are ExApps (containers) | [V N16] |
| **Flow** | Rule-based automation; plus webhooks and a Windmill integration. The earlier "Nextcloud Flow" ExApp is "deprecated since Nextcloud 33" | [V N17] |
| Deck, Notes, Tasks, Forms, Photos, Tables, Collectives, Whiteboard, Text, Teams | First-party apps of varying maturity. Tasks is a CalDAV VTODO client; Notes stores Markdown files in a folder; Deck is a kanban board | [R], names [V N1] |

**Lesson for Kin.** Nextcloud's breadth comes from the app platform, and so does its uneven
quality: a user's forum post from December 2025 says of the featured Tables app "So far
unusable for something real" and calls the app environment "mediocre" [V N23]. Our "app by app, most used first" order (R1) is the
opposite strategy and the right one.

### 4.2 Files and sharing in detail

#### 4.2.1 Share types

From `lib/public/Share/IShare.php` on master [V N4]:

| Constant | Value | Meaning | In the OCS API |
|----------|-------|---------|----------------|
| `TYPE_USER` | 0 | a local user | yes |
| `TYPE_GROUP` | 1 | a local group | yes |
| `TYPE_USERGROUP` | 2 | internal: one member's customised view of a group share | no |
| `TYPE_LINK` | 3 | a public link | yes |
| `TYPE_EMAIL` | 4 | a link mailed to an address | yes |
| (`TYPE_CONTACT`) | 5 | commented out | no |
| `TYPE_REMOTE` | 6 | a user on another server (federated) | yes |
| `TYPE_CIRCLE` | 7 | a team (the app was called Circles) | yes |
| `TYPE_GUEST` | 8 | a guest account | autocomplete |
| `TYPE_REMOTE_GROUP` | 9 | a group on another server | no |
| `TYPE_ROOM` | 10 | a Talk conversation | yes |
| (`TYPE_USERROOM`) | 11 | commented out | no |
| `TYPE_DECK` | 12 | a Deck board | no |
| `TYPE_DECK_USER` | 13 | internal | no |
| `TYPE_SCIENCEMESH` | 15 | "deprecated 33.0.0 The app is abandonned" | no |

Share states: `STATUS_PENDING = 0`, `STATUS_ACCEPTED = 1`, `STATUS_REJECTED = 2` (since 18)
[V N4].

#### 4.2.2 Permission bits

From `lib/public/Constants.php` [V N4]:

| Bit | Name | Meaning for a file | Meaning for a folder |
|-----|------|--------------------|----------------------|
| 1 | `PERMISSION_READ` | read, download | list, read |
| 2 | `PERMISSION_UPDATE` | change content | rename and change entries |
| 4 | `PERMISSION_CREATE` | n/a | add files and subfolders |
| 8 | `PERMISSION_DELETE` | n/a | delete entries |
| 16 | `PERMISSION_SHARE` | reshare | reshare |
| 31 | `PERMISSION_ALL` | everything | everything |

API default is 31 for internal shares and 1 for public ones [V N7]. The folder and file
meanings in the two right-hand columns are [R].

Beyond the bits, **share attributes** carry finer flags as a JSON list of
`{scope, key, value}` (the `enabled` key became `value` in Nextcloud 30) [V N7]:

- `{"scope":"permissions","key":"download","value":false}`: view but not download. Office
  documents still open in a viewer that blocks download.
- `{"scope":"fileRequest","key":"enabled","value":true}`: a **file request**. Uploaders are
  asked for their name and their files land in a subfolder of that name. With
  `{"scope":"shareWith","key":"emails","value":[...]}` one request can go to several addresses.

Other fields on a share [V N4, N7]: `note` to the recipient; `label` (several links per item,
each labelled); `expireDate`; `password`, a password expiration time, and "send password by
Talk" (the recipient must join a call to receive it); `hideDownload`; `token`; `sendMail`;
`status`; a reminder-sent flag; `sharedBy` separate from `shareOwner` (so a reshare records
both).

#### 4.2.3 Link shares, expiry, passwords

- A link is `https://host/s/<15-character token>` [V N8].
- Folder link modes: read only; allow upload and editing; **file drop** (upload only, the
  uploader cannot see existing contents); hide download; password; expiry; note; "add another
  link" for several links with different rights [V N8].
- Administrator policy [V N5]: allow links and mail shares at all; allow public upload;
  "always ask for a password"; "enforce password protection"; exclude groups from creating
  links; a default expiry for internal shares and another for link and mail shares, each
  optionally enforced.
- A subtle point they document [V N5]: with enforcement on, the enforced period is both the
  default and the maximum, counted **from today, not from share creation**, so a user can
  extend a share again and again. A separate default below the maximum needs two `occ` settings
  (`internal_defaultExpDays`, `link_defaultExpDays`).
- A daily job can notify owners of shares expiring within 24 hours [V N5].
- A "direct download" link for one file lives 8 hours [V N7].
- File-drop uploads are not chunked, so their size is limited by server settings [V N5].

#### 4.2.4 Acceptance, resharing, inheritance and conflicts

- **Acceptance.** A recipient chooses, in personal settings, between accepting incoming
  shares automatically (they appear in the root folder) and being asked each time; federated
  shares always arrive as a notification to accept or decline [V N8].
- **Renames do not propagate**: "If the owner renames a shared file or folder, the new name will
  not be reflected on the recipient's side", to avoid overwriting something of the recipient's
  [V N8].
- **Resharing** is gated twice: the administrator's "Allow resharing" switch and the share bit
  (16) on the share [V N5, N4]. A reshare cannot exceed the resharer's own permissions [R].
- **Inheritance.** A share on a folder applies to everything below it. The sidebar's "Others
  with access" lists who reaches an item through a share higher up, who created it and where;
  only the owner or people with the share bit see this [V N8].
- **There is no deny in ordinary shares.** Access is additive. If the same item reaches a user
  through several shares, the effective permissions are combined [R, not verified].
- **Ownership.** "In Nextcloud files are tied to their owners": files added to a shared folder
  belong to the folder's owner, and deleting a user deletes their files and shares. The
  documented workaround is a service account that owns shared folders, and
  `occ files:transfer-ownership` [V N5]. This is the problem team folders solve.
- **Enumeration controls**: autocomplete of user names in the share dialog can be limited to
  the same group, to phone-book matches, or to exact full matches [V N5].

#### 4.2.5 Team folders (formerly Group folders) with advanced ACLs

From the app's README [V N9]:

- Folders created by an administrator and owned by no user. Access is given to groups, users
  or teams, with base permissions Write, Share, Delete and a quota per folder.
- "Team folders are the main storage for teams and have a 1:1 relationship with a team";
  ordinary group folders stay admin-managed.
- Storage: `<data>/__groupfolders/<id>/files|trash|versions`, each folder with its own trash
  and versions; the same layout in object storage.
- **Advanced permissions**: per file or folder inside, each of Read, Write, Create, Delete,
  Share can be set to **allow** or **deny** for a group, user or team.
  - "Any permission not explicitly set will inherit the permissions from the parent folder."
  - Conflict rule: "If multiple configured advanced permissions for a single file or folder
    apply for a single user (such as when a user belongs to multiple groups), the 'allow'
    permission will overwrite any 'deny' permission."
  - Ceiling: "Denied permissions configured for the group folder itself cannot be overwritten
    to 'allow' permissions by the advanced permission rules."
  - Their guidance: write the most restrictive rule for the widest group, then add rules that
    grant more to narrower groups.
  - Who may edit rules is itself delegated per folder.
  - A test command prints the effective permission of a user on a path
    (`occ groupfolders:permissions <id> --user <uid> <path> --test`).
- A documented weakness: "There is no record of when a user or team was added to a group
  folder, and anything related to the team is considered shared knowledge, including previous
  versions and deleted files."
- Exposed over WebDAV at `/remote.php/dav/groupfolders/<user>` and an OpenAPI REST API.

**What this means for Kith.** Nextcloud runs two unrelated permission systems: additive shares
with five bits, and team-folder rules with allow and deny, inheritance and an allow-wins tie
break. A Cedar policy model can express both in one system (permit and forbid policies over a
resource hierarchy). Note the difference: in Cedar, `forbid` always overrides `permit`, the
opposite of the team-folder tie break [R on Cedar; kith.md owns this]. We should keep Cedar's
rule and make the admin UI say so, and copy the "test effective permission" tool.

#### 4.2.6 Activity, versions, trash, tags, comments, favourites

- **Versions** [V N10]. Created on every change. Thinning curve: one version per 2 seconds in
  the first 10 seconds, per 10 seconds in the first minute, per minute in the first hour, per
  hour in the first day, per day in the first 30 days, per week after that. Versions never use
  more than 50% of the user's free space; the oldest go first, the two newest always stay.
  Versions a user has **named** are never deleted. Policy string
  `versions_retention_obligation` takes `auto`, `D, auto`, `auto, D`, `D1, D2` or `disabled`.
  A job expires versions every 30 minutes.
- **Trash** [V N10]. Deleted items go to "Deleted files", with their versions. Default policy
  `auto`: kept at least 30 days, then removed when space is needed; the trash may use up to 50%
  of the remaining quota. Restore goes to the original place, or the root with a unique name if
  the place is gone.
- **Activity** [R; the admin page exists, N5 index]: a per-user stream of file and share events
  with mail digests and an API.
- **Tags** [R]: system-wide "collaborative tags", which can be restricted or invisible; Flow
  can assign them and other rules can react to them [V N17 for the Flow part].
- **Comments** [R; a WebDAV comments API is documented, N19 index] and **favourites** [R], both
  exposed as WebDAV properties and reports.

For owner message 10 (version history "through something like git"): Nextcloud's versioning is
whole-file snapshots plus a time-thinning curve and named versions, with no content
addressing, no branches and no diff. It is cheap and users understand it. The curve and "named
versions are kept" are worth copying whatever the storage design is.

#### 4.2.7 Sync clients and virtual files

- Desktop client for Windows, macOS and Linux; a command-line client; update channels and an
  automatic updater [V N25].
- **macOS**: a File Provider extension, on by default for new accounts. It keeps files or
  folders offline on request, evicts local copies "without deleting items", evicts
  automatically, previews undownloaded files in Finder, supports server-side locks and "edit
  locally" [V N25].
- **Windows**: virtual files through the Cloud Files API placeholders; **Linux**: an
  experimental suffix-based mode [R].
- **Conflicts** [V N25]: when a file changed on both sides, the client keeps the server
  version under the original name and writes the local one as
  `name (conflicted copy 2018-04-10 093612).ext`, then notifies the user. No merge.
- **Client Push** (`notify_push`): a separate daemon that tells clients something changed so
  they stop polling. It needs Redis and is "best effort": "updates might happen without a
  notification being sent" and clients must still poll at a low rate [V N25].
- Clients log in through the **Login Flow**: a one-time web view that returns an app password
  per device, so "a client never stores the password" and each device can be revoked or
  **remotely wiped** (the client polls `/index.php/core/wipe/check` after a 401 or 403)
  [V N21].

For owner message 9 (offline sync that resolves differences): Nextcloud's answer is
conflict-copy files. For documents that is acceptable; for mail, calendar and notes we can do
better, because JMAP state strings and per-property patches allow a real merge.

#### 4.2.8 External storage and primary object storage

- **External storage** backends: Amazon S3, FTP/FTPS, Local, Nextcloud, OpenStack Object
  Storage, SFTP, SMB/CIFS, WebDAV; optionally mountable by users ("beware, as this allows a
  user to make potentially arbitrary connections to other services on your network") [V N24].
  Changes made outside Nextcloud are invisible until a scan refreshes the file cache.
- **Primary object storage** (S3 or Swift): "All metadata (filenames, directory structures,
  etc) is stored in Nextcloud and not in the object store ... the object store only holds the
  file content by unique identifier." Nextcloud needs exclusive use of the bucket; files are
  unreachable from outside Nextcloud; switching an existing instance to it "will make all
  existing files ... inaccessible" [V N24].

This is the design requirement R8 points at (metadata in Postgres, content blobs in S3 by ID),
and Nextcloud confirms it outperforms treating the bucket as a filesystem.

#### 4.2.9 Server-side encryption versus the end-to-end encryption app

**Server-side encryption (SSE)** [V N12]:

| Mode | Who can decrypt | Protects against |
|------|-----------------|------------------|
| Master key | administrators and users | external storage providers |
| User keys (derived from the login password) | users, and a malicious administrator | external storage providers |
| User keys with a recovery key | users, and administrators holding the recovery key | external storage providers |

Stated limits: only file contents are encrypted, not names or folder structure; it "does not
protect data from a compromised Nextcloud server or malicious administrator"; it cannot be
switched off from the web UI; losing keys or the instance secret loses the data; trash contents,
thumbnails and previews are not encrypted [V N12]. The threat model says the same: "a Nextcloud
administrator could still intercept the user password" to decrypt per-user keys [V N21]. For local disks the
documentation recommends disk encryption instead.

**End-to-end encryption app** (protocol v2.1, RFC document in the project's own repository)
[V N13]:

- Per **folder**, chosen by the user. Clients: desktop, Android, iOS, and now the browser.
- **Keys**: each user has an RSA key pair. The server acts as certificate authority and signs
  the certificate from a CSR; trust in other users' keys is trust on first use. The private key
  is stored on the server encrypted with a key derived from a **12-word BIP-39 mnemonic**
  (PBKDF2-HMAC-SHA256, 600,000 iterations, 40-byte salt).
- **Data**: each file has its own 128-bit AES-GCM key; a folder's metadata file (names, file
  keys) is encrypted with a metadata key that is wrapped with RSA-OAEP-SHA-256 for every member
  and signed (CMS, RSASSA-PKCS1-v1_5). On the server, names are random identifiers.
- **Sharing**: with individual users, and since v2.1 with public links. A counter and key
  checksums in the metadata detect rollback and a removed member re-adding themselves.
- **Design goal "Optional central data recovery"**: "Central recovery key per instance can be
  generated", "is not stored on the instance and can be safely exported (e.g. to be stored in a
  physical vault)", "All data will also be encrypted with the central recovery key when
  enabled", and "Users are prominently warned in the UI of their clients if a central data
  recovery key is enabled". **This is the owner's R14 hook, already specified by someone
  else.**
- **Features given up, by their own list**: server-side trash, versioning, search and
  previews; sharing to groups; sharing single files or subfolders; antivirus scanning.
- **Accepted leaks**: the number of files, the name of the top folder, which operation was
  performed.
- **Stated attacker**: full control of the server and of TLS, but not of the first key
  exchange.

**History of problems**:

| When | What | Evidence |
|------|------|----------|
| 2017 onward | Announced as a "techpreview" (the app's copyright line starts in 2017); declared "production-ready" with desktop client 3.0 | [V N12 marketing page, N13] |
| June 2019 | A user reported plaintext files on the server: files in subfolders of an encrypted folder were synced unencrypted by the desktop client | [V N14, forum summary] |
| 2023 | CVE-2023-28997, "Initialization vector reuse in E2EE allows malicious server admin to break, manipulate, access files" (desktop 3.0.0 before 3.6.5; CVSS 6.7). CVE-2023-28999, "Lack of authenticity of metadata keys allows a malicious server to gain access to E2EE folders": "a malicious server administrator can gain full access to an end-to-end encrypted folder. They can decrypt files, recover the folder structure and add new files" (desktop 3.0.0 until 3.8.0, Android 3.13.0 until 3.25.0, iOS 3.0.5 until 4.8.0; CVSS 6.9). CVE-2023-28998 is a third of the same family. | [V N14, CVE records for -28997 and -28999; S for -28998] |
| April 2024 | "Share with Care: Breaking E2EE in Nextcloud" (Albrecht, Backendal, Coppola, Paterson; IEEE EuroS&P 2024; ePrint 2024/546): "three distinct attacks against the E2EE security guarantees" by a malicious server, each with a proof of concept. "The second and third vulnerabilities have been remediated. The first was addressed by temporarily disabling file sharing from the E2EE feature until a redesign of the feature can be made." | [V N14, abstract] |
| 2024 to 2026 | Metadata format v2.0 then v2.1; legacy v1 metadata deprecated | [V N13] |

**Lessons for R14.**

1. Nextcloud's two systems cover different threats and neither covers the suite: SSE trusts the
   server, the E2EE app covers only chosen folders. The owner wants the reverse default.
2. The repeated break was the same one: the server could influence key distribution or
   metadata. Kith's vault (group keys sealed to device keys, with identities the server does not
   issue) is the right foundation precisely because it removes the server from the trust path;
   Nextcloud's server-as-CA with trust on first use is the weak point to avoid.
3. Their list of features lost is the honest price list. Search, previews, antivirus and
   server-side filtering either move to the client or need the organisation hook.
4. The recovery-key design goal is a ready model for the hook: an additional recipient on
   every key wrap, generated and held outside the server, visible to every user.

#### 4.2.10 File locking

- **Transactional locking** (core) prevents simultaneous *saves*, not simultaneous editing;
  it locks parent directories during operations; database-backed by default, Redis or Valkey
  recommended; "Memcached ... is not suitable" [V N11].
- **`files_lock` app**: user-visible locks. Three lock types: user-owned (manual), app-owned
  (an editor holds it during a session), token-owned (native WebDAV `LOCK` and `UNLOCK`).
  Reachable from the web UI, the OCS API, WebDAV and an `X-User-Lock` header; the file owner
  can override [V N11].

#### 4.2.11 Previews and full-text search

- **Previews** [V N24]: images and text by default. PDF, SVG, Office and video providers exist
  but are "disabled by default" for "security and performance concerns" and "considered
  unsupported"; they need ffmpeg, LibreOffice or ImageMagick delegates. The all-in-one image
  adds "Imaginary", a separate service, for HEIC, PDF, SVG, TIFF and WebP [V N20].
- **Search**: the built-in unified search queries each app's provider (4.4). Content search
  needs the Full text search app family with an Elasticsearch or OpenSearch back end [R]; the
  all-in-one image offers it as an optional container [V N20]. The Assistant's "Context Chat"
  indexes content too, and the documentation warns that it "is not affected by the File Access
  Control rules and will respond with indexed information, even when the file is not
  accessible" [V N17]. That is an authorization bypass by design; any index of ours must be
  filtered through Kith at query time.

### 4.3 Federation

**Federated shares** [V N6, N7, N8]:

- A user shares to `user@other-server`. The recipient gets a notification and accepts or
  declines; pending, accept, decline and delete are OCS endpoints under `/remote_shares`.
- A public link page offers "Add to your Nextcloud": the visitor types their own cloud ID and
  the link becomes a federated share after acceptance.
- Administrators switch sending and receiving separately. "Trusted servers" exchange address
  books so names autocomplete, with a red, yellow or green status.
- Password and expiry propagate to the remote side since Nextcloud 22.
- The group-restriction setting does **not** apply to federated sharing.

**Open Cloud Mesh (OCM)** [V N15]:

- **Status**: an IETF working group ("ocm", active, chartered in late 2025). The main document
  is **draft-ietf-ocm-open-cloud-mesh-08**, dated 2026-11-16, intended status Standards Track,
  expiring 2027-05-20. Authors from CERN, Ponder Source and SUNET. Related:
  draft-ietf-ocm-integration-protocol-00 (2026-09-11) and an individual draft on federated
  groups over MLS (draft-nordin-ocm-mls-federated-groups-02).
- **Who implements it**: "CERNBox, Nextcloud, OpenCloud, ownCloud, and Seafile". "Initially
  conceived of in 2015 and ... deployed since 2016."
- **What it does**: it "handles interactions only up to the point where the Receiving Party is
  informed of their access to the Resource. Actual Resource access is subsequently managed by
  other protocols, such as WebDAV."
- **Shape**:
  1. Discovery: `GET https://<fqdn>/.well-known/ocm` returns the API endpoint, version,
     resource types, share types, capabilities and a `jwksUri`.
  2. Establishing contact: direct entry of an address, a public link, or an **invite flow**
     (a token exchanged out of band; acceptance adds each side to the other's address book,
     using JSContact).
  3. Share Creation Notification: `POST /shares` with JSON, over TLS, signed with **HTTP
     Message Signatures (RFC 9421)**; keys are published as a JWK Set; Ed25519 is recommended.
  4. Notifications to `/notifications`: `SHARE_ACCEPTED`, `SHARE_DECLINED`, `SHARE_UNSHARED`,
     `SHARE_CHANGE_PERMISSION`, `REQUEST_RESHARE`, `REQUEST_SHARE`, `USER_REMOVED`,
     `GROUP_REMOVED`, `CONTACT_REMOVED`.
  5. Access: the share names a protocol (`webdav`, `webapp`, or `multi`); a "code flow" lets
     the receiver exchange a code for a token instead of using a long-lived shared secret.
  6. Registries requested from IANA: resource types (`file`, `folder`, `collection`), protocols,
     share types (`user`, `group`), notification types, and **encryption schemes** (initial
     entry `ocm-pgp`).

**Recommendation.** Implement OCM receiving and sending in the drive release line (v0.5+), not
before: the draft changed eight times in a year and the access protocol is WebDAV, which we
would otherwise not need. But design for it now in two ways: publish our server signing keys as
a JWK Set and sign server-to-server requests with RFC 9421 from the start (Kith already has the
keys), and keep "pending, accepted, declined" states on every share. The strongest alternative
is to federate only between Kin servers through Kith delegation. It loses because OCM gives
day-one interoperability with Nextcloud, ownCloud and Seafile, which is where the files are.

### 4.4 The app platform

**Classic apps** [V N19, N3]:

- PHP code in the server's process, in `apps/<id>/` with `appinfo/info.xml` (identity,
  dependencies, the range of server majors supported), `lib/`, `src/` (Vue), `templates/`.
  An `Application` class registers services during bootstrap.
- Extension points: typed events on an event dispatcher (`BeforeUserCreatedEvent`,
  `NodeCreatedEvent`, ...; two older hook systems remain), search providers
  (`\OCP\Search\IProvider`), dashboard widgets (`OCP\Dashboard\IWidget`), two-factor providers,
  Flow operations, reference (link preview) providers, setup checks, declarative settings,
  background jobs, DAV plugins, user-migration exporters, task-processing providers.
- Distribution through the App Store (apps.nextcloud.com), with code signing. "Apps generally
  define their compatibility based on the major version(s) of Nextcloud Server they support",
  so every major release can disable apps until their authors update [V N3].
- **Isolation: none.** The threat model: "Nextcloud Server apps and ExApps are not isolated
  against each others and are considered trusted. They can do database queries to tables of
  other apps, change configuration values and other data." And: "It is for example expected
  behavior that a Nextcloud administrator can execute arbitrary code" [V N21].

**APIs** [V N7, N19]:

- **OCS**: REST endpoints under `/ocs/v2.php/...`, requiring the header `OCS-APIRequest: true`;
  XML by default on older endpoints, JSON with an `Accept` header. Auth by basic credentials,
  app password, session or an OIDC bearer token. A capabilities endpoint describes the server
  and exposes theming values to clients.
- **OpenAPI** is generated from PHP type annotations by `openapi-extractor` (apps for
  Nextcloud 28 or newer). The guidance is a good API style guide in itself: keep one response
  shape per status-code class, never a catch-all error wrapper that makes "every error possible
  on every endpoint", and be explicit about `null` versus `{}` versus `[]`.
- **WebDAV** for files, plus chunked upload, bulk upload, search (`SEARCH`), trash, versions
  and comments collections.
- Status codes inside OCS bodies are their own scheme (100 means success) [V N7]: a wart to
  avoid.

**Events to the outside** [V N17]:

- **Webhook listeners** (bundled app): register a URL for an event class, with a filter over
  the payload `{ event: {class, ...}, user: {uid, displayName}, time }`. Filters use dot paths,
  regular expressions and operators `$e $ne $gt $gte $lt $lte $in $nin $all $exists $mod`,
  combined with `$and $or $not $nor`. Managed through OCS or `occ`; a separate "Orchestration
  Gateway" app adds a UI. Delivery runs from background jobs, by default every 5 minutes
  unless dedicated workers are configured. Registration needs administrator or delegated
  rights.
- **Flow**: rule-based automation for administrators and, if allowed, users. Operations from
  apps: File access control (rule groups that **deny** access when all conditions hold: IP
  range, group, time, tag, MIME type ...), automated tagging, retention, notifications.
- External orchestration: Windmill, n8n, Kestra, Budibase.

**Theming** [V N18]: the always-enabled theming app lets an administrator set name, web link,
slogan, primary colour, background colour, logo, background and login image, legal and privacy
links, header logo and favicon, and "disable user theming". The same through `occ
theming:config`. Values are exposed to clients through the capabilities API so the mobile and
desktop apps recolour themselves. Branded client builds are an enterprise service. Users can
pick their own background and colours unless disabled.

**Unified search** [V N19]: two steps. `GET /ocs/v2.php/search/providers` lists providers with
an ID, name, icon, order and the filters each supports (`term`, `since`, `until`, `person`, and
for files `min-size`, `max-size`, `mime`, `type`). Then
`GET /ocs/v2.php/search/providers/<id>/search?term=...` per provider, in parallel, each
returning `entries[{thumbnailUrl, title, subline, resourceUrl}]` and a cursor. The client
shows partial results as they arrive.

**Dashboard** [V N19]: a widget is a class with `getId`, `getTitle`, `getOrder`,
`getIconClass`, `getUrl` and `load()`. Newer API-only widgets return items as data so mobile
clients can render them [R].

**AppAPI and ExApps** [V N16]: "Previously, Nextcloud only supported applications written in
the PHP programming language." An ExApp is a Docker container in any language that talks to
the server through the AppAPI's OCS interface. The server needs a **Deploy Daemon** to install
and control them: either "HaRP" (a proxy container, the recommended way since it also proxies
traffic to the ExApps) or a Docker socket proxy. AppAPI ships by default since 30.0.1. Most AI
apps are ExApps. The vocabulary (DaemonConfig, DeployConfig, ExAppConfig) shows how much
deployment machinery this adds.

**Reading.** Nextcloud spent ten years on in-process plugins and is now adding out-of-process
ones because the first model does not isolate, does not allow other languages, and breaks on
upgrades. We should start where they are ending, without the Docker dependency: extensions as
(a) outbound webhooks with a filter language, (b) OAuth clients of the JMAP and admin APIs with
Kith scopes, (c) sandboxed WASM components for in-process hooks (mail filters, renderers,
search providers, dashboard items). The provider contracts above are good shapes for (c).

### 4.5 Deployment

**All-in-One (AIO)**, "the official Nextcloud installation method" [V N20]:

```
sudo docker run --init --sig-proxy=false --name nextcloud-aio-mastercontainer \
  --restart always -p 80:80 -p 8080:8080 -p 8443:8443 \
  -v nextcloud_aio_mastercontainer:/mnt/docker-aio-config \
  -v /var/run/docker.sock:/var/run/docker.sock:ro \
  ghcr.io/nextcloud-releases/all-in-one:latest
```

- One **mastercontainer** that holds the Docker socket and creates, updates and backs up
  sibling containers: "inspired by projects like Portainer". Its container and volume names
  must not be changed because updates and backups depend on them.
- A setup web UI on port 8080 (self-signed; must be opened by IP address because of HSTS) or
  8443 (with a real certificate). It validates the domain before proceeding (there is a
  `SKIP_DOMAIN_VALIDATION` escape), and can register a free deSEC dynamic-DNS name and keep it
  updated.
- Brings: Nextcloud, Postgres, Redis, the Client Push daemon, and optional Office (Collabora
  or Euro-Office), Talk back end with TURN (port 3478), Talk recording, Imaginary, ClamAV,
  full-text search, Whiteboard, a Docker socket proxy for ExApps, and "community containers".
- Automates: TLS by Let's Encrypt, daily BorgBackup with restore onto a new instance (it needs
  only the archive and its password), container and app updates after the backup, tuned PHP
  defaults (512 MB per PHP process, 3600 s timeouts, 10 GB public upload limit).
- Other ways to run it: a Compose file, a manual install without socket access, Docker Swarm,
  a Helm chart, rootless Docker. The project "is actively looking for contributors".

**Other packages** [V N1 install page]: a plain archive, a web installer script, community
Docker and snap images and distribution packages; no Windows server. New majors reach the
built-in updater up to a month late on purpose, to stagger upgrades.

**Pain points people report**:

| Pain | Evidence |
|------|----------|
| **Upgrades break apps.** A user in December 2025: "With every update I hope that everything works"; "the app developers have to work on getting it compatible with the new nextcloud version" instead of fixing bugs; "a half working private cloud that has a lot issues comming with every update". A reply from the project side: "Just install maintenance releases (which don't have app compatibility issues and contain all critical security fixes)", since each major is maintained for 12 months. | [V N23] |
| **Operations are fragile.** Another reply speaks of "the complexity and fragility of running and maintaining Nextcloud installations" and notes the front end was "still using Vue 2 which went EOL at the end of 2023". | [V N23] |
| **Performance needs tuning.** The tuning guide's own contents: use system cron, add Redis and APCu, tune PHP-FPM process managers, size OPcache, enable JIT, move off SQLite, enable HTTP/2. Minimum 128 MB RAM per PHP process, 512 MB recommended. | [V N22] |
| **Background jobs.** Three modes: AJAX (the default, "the least reliable": one job per page view), Webcron, system cron (recommended). Webhooks wait up to 5 minutes for the next run. Forum titles from 2026 include cron jobs hanging after the 33 upgrade. | [V N22, N17] [S N23] |
| **Many moving parts for the full product**: Redis, a push daemon, an office document server, a signalling server, a TURN server, a preview service, a search cluster, an ExApp proxy. | [V N20] |
| **Release pace**: three majors a year, each supported one year. | [V N3] |

### 4.6 Security model

- **Brute-force protection** [V N21]: per source IP, across protected endpoints (login,
  password reset, token guessing, and any app action that opts in). Responses slow down
  progressively to a maximum delay of 25 seconds; after 10 attempts within 30 minutes the
  answer is `429`; entries expire after 48 hours; a successful login from the same IP clears
  them. Allow-listing is possible but discouraged. The threat model admits that Tor defeats
  IP-based limits and that the protection is not implemented on all endpoints.
- **App passwords and sessions** [V N21]: per-device passwords, shown once, individually
  revocable; with two-factor on, they are "the only way to configure clients". Remote wipe per
  device token.
- **Two-factor** [V N21]: pluggable providers. Shipped: TOTP (off until enabled), approval on
  an already logged-in device, and backup codes (ten, single use). WebAuthn and others from
  the App Store. Enforcement for everyone or by group, with exclusions.
- **Suspicious login detection**: an app that trains a model on login addresses and warns the
  user about unusual ones; its training is one of the jobs scheduled in the maintenance window
  [V N22 for the job; R for how it works].
- **Admin delegation**, an audit log app and OpenMetrics exist [V, admin manual index].
- **Bug bounty** [V N21]: through HackerOne (linked from the security page today). In
  September 2019 the top reward was doubled to 10,000 USD for remote code execution; at that
  time 222 reports had come in, average first response 12 hours. CVEs are published about
  three weeks after the fixing release [V N1 changelog page].
- **Published threat model** [V N21], which is unusually candid:
  - administrators are "ultimately trusted", and so is every app;
  - on SSRF: Nextcloud "ships with multiple features that perform sending requests to other
    hosts, we do consider this accepted behaviour", with the advice to deploy it in its own
    network segment;
  - "We do not consider user enumeration a security risk";
  - "Due to the usage of the PHP scripting language we do consider Denial of Service not
    something that can at the moment be completely prevented";
  - the audit log "is at the moment missing some logs for things like 'Accessing previews of
    files'";
  - brute-force protection can be circumvented with Tor and "is also not implemented in all
    endpoints";
  - a bypass of the end-to-end encryption's documented properties counts as a security issue
    (this last point is from the fetch tool's summary, not checked against the page text).

**Vulnerability classes worth designing against** (from the above):

1. A malicious or compromised server breaking client-side encryption through key or metadata
   substitution (2023 CVEs, the 2024 paper).
2. A client silently uploading plaintext into an "encrypted" folder (2019).
3. Indexes and AI features that ignore access rules (Context Chat).
4. SSRF through user-configured external storage, federation, link previews and webhooks.
5. Preview generators parsing hostile files (the reason PDF and Office previews are off).
6. In-process third-party code with full database access.
7. IP-only rate limiting.
8. Expiry policies that reset from "today" and can be extended without limit.

### 4.7 What to avoid from Nextcloud

1. The in-process app model and its absence of isolation.
2. API churn that breaks extensions three times a year; plan for a versioned, stable extension
   API and capability negotiation (JMAP's session object already gives us this).
3. A runtime that needs external cron, a cache server and process tuning to perform.
4. Files "tied to their owners": shared spaces need to be first-class objects owned by an
   organisation or team from day one (their fix, team folders, arrived as an add-on with its
   own permission system).
5. Two permission systems with opposite conflict rules.
6. Two encryption systems, each partial.
7. Unified search that fans out to providers with no shared ranking, and content search as a
   separate cluster.
8. OCS's body-level status codes and XML defaults.
9. Conflict copies as the only merge strategy.
10. A mail app that is only an IMAP client, so mail, files and calendar never share one data
    model or one permission system. That gap is the product opportunity for Kin.

---

## 5. Synthesis: what to adopt

Cost scale: **S** a few days, **M** one to three weeks, **L** one to two months, for one
engineer, given the surrounding system exists. Estimates are mine [I].

### 5.1 Things to adopt

**Mail experience (mostly from HEY)**

| # | Adopt | From | Why it is good | Cost | Release |
|---|-------|------|----------------|------|---------|
| 1 | One **sender-rule table**: approved or denied, destination box, bundled, notify, remote content allowed, retention | HEY | One mechanism powers the Screener, the three boxes, bundles, tracker approval and recycling. Every later feature is a column. | M | v0.1 |
| 2 | **Three destinations chosen by the user per sender** (inbox, feed, receipts), no classifier | HEY | Predictable, private, works when the server cannot read content (R14). Suggest from headers such as `List-Unsubscribe`, never move silently. | S | v0.1 |
| 3 | **Screener** as a per-account setting, with history, domain rules and "clear all" | HEY | Consent-based mail is HEY's signature idea and costs little once #1 exists. | S | v0.1 |
| 4 | **Reply Later and Set Aside as real mailboxes**, shown as piles | HEY | Replaces "mark unread" and "star" hacks; visible in any JMAP or IMAP client. | S | v0.1 |
| 5 | **New and previously seen** grouping, sorted by "last handled" | HEY | No mixing of read and unread; needs one timestamp per thread. | S | v0.1 |
| 6 | **Notes to self as `$memo` messages**, `$hasmemo` on the target | HEY, IANA registry | A standard carrier exists; notes sync and export like mail. | S | v0.1 |
| 7 | **`$muted`, `$followed`, `$notify`**; push only for chosen senders and threads | HEY, IANA registry | Quiet by default without private state. | S | v0.1 |
| 8 | **Remote content blocked, trackers named, image proxy with a published identity**, SVG refused, size cap | HEY (stricter) | R4, and it makes privacy visible. | M | v0.1 |
| 9 | **Undo send**, held submission | HEY | Expected; trivial with a held EmailSubmission. | S | v0.1 |
| 10 | **Single-key shortcuts**, letters printed on the action bar, a key to focus the bulk menu, `?` help | HEY | Learnable without documentation. | S | v0.1 |
| 11 | **Export at any time**: MBOX, vCard, ICS; administrators can export a user; forwarding after an account closes | HEY | Trust; also the migration path out, which makes people willing to come in. | S | v0.1 |
| 12 | **Accessibility gate**: WCAG 2.1 AA target, axe-core on every page a UI test visits | HEY | Cheap when done from the first screen, expensive later. | S | v0.1 |
| 13 | **Stacked views**: Focus and Reply, Read Together, Power Through New, bulk reply with preview and undo | HEY | Batch processing of mail is where time is saved. | M | v0.2 |
| 14 | **Snooze** with "only if nobody replied", using the `Snoozed` attribute and `$new` | HEY, IANA registry | The conditional variant is the useful one. | M | v0.2 |
| 15 | **Bundles** (one row per chatty sender) | HEY | Fixes notification floods without filters. | S | v0.2 |
| 16 | **Thread state**: rename, sticky note, reversible merge | HEY | "Their mess isn't your mess". Make merge undoable. | M | v0.2 |
| 17 | **Attachment library** fed by an index built at delivery, exposed as drive nodes | HEY | Finds files without finding mail; joins mail to the drive. | M | index v0.1, view v0.2 |
| 18 | **Public thread links** with a list and a revoke switch | HEY | Sharing a thread without forwarding. | S | v0.2 |
| 19 | **Agent-safe API layer**: read, write and send scopes; sender-written fields marked untrusted; confirm before send; content from unapproved senders withheld; MCP server; CLI with a change feed | HEY | The clearest existing design for letting tools act on mail safely. | M | scopes v0.1, tools v0.2 |
| 20 | **Collections**: a shared label rendered as one timeline with its files on top and internal notes | HEY | Project mail as one page; the first real use of Kith sharing in mail. | M | v0.2 personal, v0.3 shared |
| 21 | **Group addresses with history choice** ("see past mail or only new") and send-as | HEY, Mailcow | The shared-inbox case every organisation has. | M | v0.3 |
| 22 | **Calendar ideas**: stacked weeks, "sometime this week" tasks, create event from a message with a link back, one timeline for events, tasks and a dated journal | HEY | Tasks without dates are the common case. | L | v0.4 |

**Administration and operations (mostly from Mailcow)**

| # | Adopt | From | Why it is good | Cost | Release |
|---|-------|------|----------------|------|---------|
| 23 | **Setup check**: the four-column table and zone-file export, plus ownership token, severity states, authoritative lookups, live probes, monitoring, JSON | Mailcow, HEY | R2. The first screen an organisation sees. | L | v0.1 |
| 24 | **Staged domain onboarding**: verify, DKIM, SPF, DMARC at `p=none`, MX last; nothing breaks until the final step | HEY | Lets a company prepare for weeks and switch in a minute. | S | v0.1 |
| 25 | **DKIM by CNAME delegation** as an option | HEY | Key rotation with no customer action. | S | v0.1 |
| 26 | **Domain limits and templates**; mailbox with three activity states and per-protocol switches | Mailcow | The controls resellers and schools ask for; "login disabled but still receiving" is the right offboarding state. | M | v0.1 |
| 27 | **Alias model**: several destinations, discard and learn sinks, internal-only, send-as flag, alias domains, and the written sender model | Mailcow | Complete and proven; maps directly to policies. | M | v0.1 |
| 28 | **Scoped app passwords**; policy refusals not counted as failed logins | Mailcow | Legacy clients without weakening the main credential; no office-wide bans from one misconfigured phone. | S | v0.1 |
| 29 | **Quarantine with digests** and one-click release, learn, delete | Mailcow | Makes rejects recoverable; users fix false positives themselves. | M | v0.1 |
| 30 | **Queue manager**: per-item deliver, hold, release, delete, view | Mailcow | The tool every postmaster needs on day one. | M | v0.1 |
| 31 | **Admin API with an OpenAPI document**, key scope and IP allow list, request log | Mailcow | Provisioning and Terraform (R12) depend on it. Use Kith scopes instead of all-powerful keys. | M | v0.1 |
| 32 | **First-run generator**: one command, generated secrets, a temporary certificate so start never blocks, memory-aware defaults | Mailcow | Time to first login in minutes (R11). No default password. | S | v0.1 |
| 33 | **Backup, restore and standby as commands**; upgrade with self-check, prefetch and hooks | Mailcow | Operators judge a mail system by its worst day. Add the rollback Mailcow lacks. | M | v0.1 |
| 34 | **MTA-STS as a tab per domain**, policy served dynamically, `id` bumped on change; per-destination TLS overrides | Mailcow | Modern transport security without hand-edited files. | M | v0.1, overrides v0.2 |
| 35 | **Smart host with a Test button** that shows the SMTP dialogue | Mailcow | Cloud IPs often cannot send on port 25; relays must be first-class (R12). | S | v0.2 |
| 36 | **Import jobs** from IMAP with OAuth2 and provider presets, readable results | Mailcow | Migration is the adoption gate HEY refused to open. | L | v0.2 |
| 37 | **Directory sync safety**: change limit, preview, immutable-ID linking, offboarding that keeps receiving | Mailcow | Prevents the "sync emptied the company" incident. | M | v0.2 |
| 38 | **Temporary aliases** and sub-address handling | Mailcow | Cheap privacy features users notice. | S | v0.2 |
| 39 | **Theme folders**: CSS variables, light and dark files, a small manifest; logo, texts and links in the admin UI | Mailcow, Nextcloud | R10 "skinnable" with almost no machinery. Publish the values through the session object so every client recolours (Nextcloud's capabilities idea). | S | v0.1 |

**Files, platform and security (mostly from Nextcloud)**

| # | Adopt | From | Why it is good | Cost | Release |
|---|-------|------|----------------|------|---------|
| 40 | **Share object**: type, permission bits, attribute list, note, label, expiry, password, state pending, accepted or declined, sharer distinct from owner | Nextcloud | A decade of field-tested shape; the attribute list lets us add flags without schema changes. | M | v0.3 |
| 41 | **Link modes**: read, edit, file drop, hide download; several labelled links per item; file requests | Nextcloud | Covers the real use cases of public links. | S | v0.3 |
| 42 | **Sharing policy for administrators**: enforce password and expiry, default separate from maximum, exclude groups, limit name autocomplete | Nextcloud | Fix their flaw: count the maximum from creation. | S | v0.3 |
| 43 | **"Others with access"** and a **"test effective permission"** tool | Nextcloud | Inherited access must be explainable; with Cedar we can show the deciding policy. | S | v0.3 |
| 44 | **Spaces owned by a team or organisation**, never by a person, with inherited allow and deny rules | Nextcloud team folders | Avoids "files die with their owner". One Cedar model instead of two systems. | M | v0.3 |
| 45 | **Version thinning curve**, named versions kept, space cap; trash for 30 days | Nextcloud | Cheap, understood by users, bounded storage. | S | v0.3 |
| 46 | **Metadata in Postgres, content in S3 by ID** | Nextcloud primary storage | Confirms R8; their documentation says it beats using a bucket as a filesystem. | n/a | v0.1 |
| 47 | **Per-device tokens through a login flow**, revocation and remote wipe | Nextcloud | No password on devices; lost-phone story. Kith's device keys make this natural. | M | v0.2 |
| 48 | **Search provider contract**: list providers with declared filters, query each in parallel, uniform entries with cursor | Nextcloud | Lets each app and extension join one search box. Add shared ranking. | M | v0.3 |
| 49 | **Webhook listeners** with a small filter language over a stable event envelope | Nextcloud | The cheapest extension mechanism (R10). Deliver from a durable queue, not a 5-minute cron. | M | v0.2 |
| 50 | **OpenAPI generated from typed handlers**, with their style rules | Nextcloud | Keeps the documentation true. | S | v0.1 |
| 51 | **Progressive login delay then 429**, per IP and per account | Nextcloud | Simple and effective; add the per-account dimension they lack. | S | v0.1 |
| 52 | **A published threat model** | Nextcloud | States what administrators, extensions and the server are trusted with. For R14 this is a product document, not an appendix. | S | v0.1 |
| 53 | **Recovery key as an extra recipient**, generated and stored outside the server, shown to every user; rollback counter and key checksums in signed metadata | Nextcloud end-to-end design | The organisation hook of R14 in a form already specified and attacked in public. | L | design v0.1, ship with E2EE |
| 54 | **Open Cloud Mesh** with HTTP Message Signatures | Nextcloud, IETF | Federation with the installed base of file servers. | L | v0.5+ |
| 55 | **One-container start with a setup UI that validates the domain**, built-in backup and restore onto a fresh instance, optional free dynamic-DNS name | Nextcloud AIO | R11 for people without a domain yet. | M | v0.1 |
| 56 | **Lock types**: user, app, token | Nextcloud files_lock | Needed once editors and sync clients coexist. | S | v0.3 |

### 5.2 Things these products get wrong

1. **Closing the protocol.** HEY: no IMAP, no import, no third-party clients; private data
   that does not export (journal, clips, workflows).
2. **Refusing end-to-end encryption** (HEY), or offering it as a partial add-on that the
   server could subvert (Nextcloud until 2024).
3. **One server key for everything at rest** (Mailcow's `crypt-vol-1`, Nextcloud's master key).
4. **Administrators who can read everything silently** (HEY account managers, Mailcow "login
   as", Nextcloud's trusted admin).
5. **Many processes for one product**: 18 containers (Mailcow); a dozen optional services
   (Nextcloud).
6. **Docker socket in the control plane** (Mailcow dockerapi, Nextcloud AIO mastercontainer
   and ExApp daemons).
7. **A foreign UI bolted on** (SOGo in Mailcow; Roundcube or an IMAP-client app in Nextcloud).
8. **In-process third-party code with no isolation**, and an extension API tied to major
   versions (Nextcloud).
9. **Three majors a year** with one year of support each (Nextcloud).
10. **Upgrades with no rollback** (Mailcow), or that disable apps (Nextcloud).
11. **A DNS check that cannot say "missing"** and does not prove ownership (Mailcow).
12. **Irreversible user actions** (HEY merge, user removal).
13. **Secrets in plain text** (Mailcow relay credentials).
14. **Access rules bypassed by derived data** (Nextcloud Context Chat ignoring file access
    control; team-folder history visible to late joiners).
15. **Expiry and rate limits with obvious holes** (Nextcloud's expiry counted from today;
    IP-only brute-force limits).
16. **Opinions as hard limits** (HEY: no archive, no unread count, 150-character signatures,
    one domain per account).
17. **Conflict copies as the only merge** (Nextcloud clients).
18. **Proxying images at open time and calling it tracker blocking** (HEY): weaker than R4.

### 5.3 How each product handles the owner's requirements

| Requirement | HEY | Mailcow | Nextcloud | Take for Kin |
|-------------|-----|---------|-----------|--------------|
| **Custom-domain DNS setup (R2)** | Hosted wizard. Apex TXT `hey-verification:<token>`, MX to one host, DKIM by CNAME, SPF include, DMARC from `p=none`; MX is the last, labelled step; 30 days to finish; one domain per account [V H8, H23]. | Per-domain DNS dialog: expected versus live for A, PTR, AAAA, TLSA, MX, autodiscover, autoconfig, MTA-STS, SPF, DMARC, DKIM, SRV; zone-file download; no ownership proof; no probes [V M9]. ACME adds each domain's names to the certificate [V M15]. | Not applicable to mail. AIO validates the instance domain before install and can register a free deSEC name [V N20]. | Mailcow's table plus HEY's token and staging, plus states, probes and monitoring (3.4). |
| **Tracker blocking (R4)** | Three layers: named pattern list, heuristics (1x1 images), image proxy for all images; link tracking not handled; fetch happens at open [V H4, H5]. | None in the server. SOGo has its own remote-image setting [R]. | The Mail app blocks remote images until the user allows them and proxies them [R]. | Block everything by default; approve per sender; proxy after approval; name trackers; optional fetch at delivery for approved senders. |
| **Sharing mechanics (R5)** | Mail only: public thread links; shared threads, private comments and shared collections inside one organisation; group addresses [V H2, H8, H18]. | Mail only: group object with distribution address, send-as, shared mailbox (Read, Write, Full), shared calendars; IMAP ACLs [V M12]. | The reference: typed shares, five permission bits, attributes, link modes, expiry, passwords, acceptance, resharing, team folders with allow and deny, federation [V N4 to N9]. | Nextcloud's share object and team spaces, expressed once in Kith and Cedar, applied to mail objects as well (HEY's shared threads and collections). |
| **Extension (R10)** | None until 2026; now a CLI, a change feed and an MCP server over a private API [V H15, H16]. | Config overrides, update hooks, a full admin API, app links [V M7, M10, M12]. | The largest platform: in-process PHP apps, App Store, events, providers, Flow, webhooks, ExApps in containers [V N16, N17, N19]. | Webhooks with filters, OAuth clients with scopes, WASM components against Nextcloud-style provider contracts. No in-process native plugins. |
| **Theming (R10)** | App icons, cover art, light and dark; TUI themes [V H13, H16]. | Theme folders with CSS variables since 2026-10; logo, texts, links; SOGo themed separately and painfully [V M12]. | Theming app: name, slogan, colours, logo, backgrounds, legal links; values sent to clients; user theming can be disabled [V N18]. | CSS-variable theme folders with a manifest; values in the JMAP session so all clients follow. |
| **API quality (R10)** | Private. The MCP tool list is clean, typed by effect, and prompt-injection aware [V H15]. | OpenAPI 3.1, 240 paths, verb-in-path style (`/api/v1/add/domain`), one header key, sessions started by key [V M10]. | OCS (header required, XML legacy, status codes in body), WebDAV, OpenAPI extracted from code, capabilities endpoint [V N7, N19]. | JMAP for data (batching, state, push); a small REST admin API with OpenAPI; HEY's effect classes and untrusted-field marking for the agent layer. |
| **Easy Docker startup (R11)** | Not applicable (hosted). | Clone, run a generator, `docker compose up -d`: 18 containers, 6 GiB RAM; demo instances online [V M2, M4]. | One `docker run` of a mastercontainer that pulls the rest; setup UI on port 8080 [V N20]. | One image, one process, one volume or a Postgres URL plus an S3 URL; a setup UI; a `--demo` mode with sample data in place of a hosted demo. |
| **Cheap cloud deployment (R12)** | Runs on owned hardware since 2023, deployed with Kamal [V H22]. | Any KVM VPS with 6 GiB or more; needs open port 25 and a PTR record; a "verified VPS providers" page; no Terraform that I found [V M2, M17 nav]. | A VM or Kubernetes (Helm); S3 as primary storage; several auxiliary services; no official Terraform that I found [V N20, N24]. | A binary that fits the smallest instance, Postgres and S3 managed or local, and relay support for clouds that restrict port 25 (item 35). The cloud deployment research owns the Terraform design. |
| **End-to-end encryption (R14)** | Refused. Application-level encryption with server-held keys; audited staff access [V H9]. | None. At-rest encryption with one server key; TLS policy controls [V M16, M15]. | Server-side encryption (server holds keys) and a per-folder end-to-end app with an optional central recovery key; search, previews, versions, trash and group sharing are lost inside encrypted folders; broken and redesigned in 2024 [V N12, N13, N14]. OCM reserves an encryption-scheme registry [V N15]. | Kith vault keys as the default for stored data; an organisation recovery recipient as the hook; client-side search and previews; never the server as certificate authority. |
| **Realtime collaboration (R13)** | None. Collaboration is asynchronous: shared threads with internal comments [V H8]. Lists update live [R]. | None. | Text (a collaborative Markdown editor), Office through a separate document server (Euro-Office or Collabora), Whiteboard through a separate server, Talk [V N26, N20]. None of it works inside end-to-end encrypted folders [I from N13]. | Client-side CRDT documents that the server relays without reading, so collaboration and R14 coexist. The collaboration report owns the choice. Avoid the document-server architecture. |

### 5.4 The later owner messages (8 to 14), briefly

| Topic | HEY | Mailcow | Nextcloud | Note for Kin |
|-------|-----|---------|-----------|--------------|
| **Offline and sync** (msg 9) | Web needs a connection; phones cache some data ("Re-sync"), Android stores 30 days of Paper Trail [V H13, H17]. | Left to IMAP and ActiveSync clients. | Desktop and mobile sync with virtual files; conflicts become "conflicted copy" files; push daemon is best-effort and clients still poll [V N25]. | JMAP state strings and `/changes` give exact deltas; per-property patches allow merge instead of conflict copies. |
| **App manifests** (msg 9) | Installable PWA [V H17]; a server-served path configuration that steers the native shells [V H22]. | None. | `appinfo/info.xml` per app with a supported-version range; ExApp manifests; capabilities endpoint [V N3, N16, N19]. | A web app manifest for install, a route manifest for shells, and an extension manifest declaring scopes and the API version it targets. |
| **Version history** (msg 10) | None for mail; drafts only. | None. | Snapshots with a thinning curve, named versions kept, 50% space cap [V N10]. | Whatever the store, keep the curve and named versions as the user-facing model. |
| **Queue fan-out to websockets** (msg 11) | Live UI updates and a JSON change feed (`hey watch`) with catch-up from a timestamp [V H16]. | None (IMAP IDLE). | `notify_push`: a daemon fed by Redis pub/sub, pushing "something changed" hints; explicitly best-effort [V N25]. | Push hints, then pull by state: the client always recovers with `/changes`, so the queue may drop messages safely. That is JMAP's own push design [R]. |
| **GraphQL** (msg 12) | Private HTTP API behind the CLI; MCP tools on top [V H15, H16]. | REST-like, verb in the path, OpenAPI 3.1 [V M10]. | OCS REST, WebDAV, OpenAPI extracted from code [V N7]. None of the three uses GraphQL. | JMAP already gives what people want from GraphQL (choose properties, batch calls, back-references between calls in one request) [R]; the JMAP report owns the comparison. |
| **Server-sent events, serverless** (msg 13) | Long-running servers on owned hardware [V H22]. | Long-running stateful containers; no serverless path [V M5]. | Long-running PHP workers plus daemons; background jobs need cron [V N22]. | JMAP's push channel is an EventSource stream [R]. None of these products can run request-scoped; SMTP itself needs a listening process, so "serverless" can cover the HTTP and job side only [I]. |
| **Several hosting modes** (msg 14) | One: hosted. | One supported: Compose on a KVM host [V M2]. | Many: All-in-One, manual, archive, web installer, snap, Helm, community images [V N1, N20]. | Nextcloud's support burden grows with each mode. Keep one binary whose modes are configuration (embedded or external database, disk or S3), not separate packagings [I]. |
| **CryptPad as inspiration** (msg 8) | n/a | n/a | n/a | Outside these three products; see `cryptpad.md`. |

---

## 6. What needs new data types, and what does not

Requirement R3 says "latest standards". This table is the bridge between HEY's features and
JMAP. "Registered" means defined by RFC 9979 (May 2026) and present in the IANA "IMAP and JMAP
Keywords" or "IMAP Mailbox Name Attributes" registries as of the 2026-06-01 snapshot in the
shared `rfc/` folder [V I1]. `jmap.md` section 9 is the authority for the JMAP shapes; the
sketches below extend its `SenderRule` and snooze designs with the fields HEY's behaviour needs.

### 6.1 Covered by standard objects

| Feature | Standard carrier |
|---------|------------------|
| Inbox, feed, receipts, Reply Later, Set Aside, labels, collections, workflow stages | `Mailbox` (RFC 8621). Private roles are needed for the piles; the registry has no role for them. |
| Seen and unseen | `$seen` |
| Notes to self | `$memo` on the note, `$hasmemo` on the annotated message, mailbox attribute `Memos` (registered) |
| Mute a thread; follow a thread | `$muted`, `$followed` (registered; followed wins if both are set) |
| Notify only for chosen mail | `$notify` (registered) |
| Snooze | mailbox attribute `Snoozed`; `$new` when the message returns (registered). The wake time needs the snooze extension (an expired, parked draft), advertised under our own capability as `jmap.md` 9.4 proposes. |
| Send later | mailbox attribute `Scheduled` (registered) |
| Has attachment | `$hasattachment`, `$hasnoattachment` (registered) |
| Newsletter controls | `$canunsubscribe`, `$unsubscribed` (registered) |
| Verified sender mark | `$istrusted` (registered): set by the server when name and address are verified with high confidence |
| Signature | `Identity.textSignature`, `htmlSignature` |
| Away message | `VacationResponse` |
| Undo send, send later | `EmailSubmission` with `undoStatus` and FUTURERELEASE hold parameters (`jmap.md` 9.8) |
| Sharing a mailbox, collection or calendar | RFC 9670 (JMAP Sharing): `shareWith` and `myRights` |
| Contacts and groups | RFC 9610 with JSContact (RFC 9553) |
| Events, tasks | JSCalendar (RFC 8984); JMAP Calendars and JMAP Tasks are still drafts (`rfc/` holds draft-ietf-jmap-calendars-34 and draft-ietf-jmap-tasks-07; I did not read them) |
| Files and folders | draft-ietf-jmap-filenode-22 ("FileNode", blobs exposed as a filesystem) [V I4, abstract only] |
| Large attachments by link | draft-gondwana-email-big-files-01 (`Content-External`) [V I3, abstract only] |

### 6.2 Needs a private extension

Names are placeholders. Each should live under one vendor capability URI so clients can detect
it in the session object.

| Type | Fields (sketch) | Used by |
|------|-----------------|---------|
| `SenderRule` | `id`, `match` (address or domain), `state` (pending, approved, denied), `deliverTo` (mailbox id), `bundle` (bool), `notify` (bool), `remoteContent` (blocked, allowed), `retentionDays` (null or number), `labels` (mailbox ids to add), `decidedAt`, `decidedBy` | Screener, routing, bundles, tracker approval, recycling, autofiling |
| `ThreadState` (per account, per thread) | `threadId`, `handledAt`, `displayName`, `sticky`, `snoozeUntil`, `snoozeUnlessReplied` (bool), `setAsideGroup`, `keepForever` (bool) | sort order, rename, stickies, conditional snooze, Set Aside groups, recycling exemption |
| `ThreadAlias` | `fromThreadId`, `intoThreadId`, `mergedAt`, `mergedBy` | reversible merge |
| `Email` computed properties | `trackers: [{ name, class, count }]`, `remoteContent: { blocked: n, proxied: n }`, `senderAuth: { dmarc, aligned, forged }` | tracker naming, forged-sender warning |
| `Attachment` (derived, read-only) or virtual FileNodes | `emailId`, `partId`, `blobId`, `name`, `type`, `size`, `kind`, `isSignatureArt`, `senderId`, `receivedAt` | attachment library |
| `Clip` as a Note with a source link | `noteId`, `source: { emailId, quote, prefix, suffix }` | clips |
| `DomainSetup` (admin API, not JMAP) | `domain`, `state`, `verificationToken`, `records: [{ name, type, expected, found[], status, severity, checkedAt, authoritative }]`, `probes: [{ kind, result, at }]` | setup check |

Three small types (`SenderRule`, `ThreadState`, `ThreadAlias`) carry nearly everything HEY does
that the standards do not. `SenderRule` is the same type `jmap.md` 9.2 proposes (`match`,
`remoteContent`, `screen`); the extra fields here are `deliverTo`, `bundle`, `notify`,
`retentionDays` and `labels`. `ThreadState` could instead be carried as private JMAP Object
Metadata on a thread's messages; a typed object is preferable because the server sorts and
filters on `handledAt` and acts on the snooze fields [I].

---

## 7. Decisions and recommendations

Each has the recommendation, the strongest alternative, and why the alternative loses.

**D1. Store HEY-style triage as standard mailboxes and registered keywords, plus the three
private types of section 6.2.**
Alternative: copy HEY's model, one private "posting" per thread per user that holds box, seen,
snooze and notes. It loses because nothing outside our own client could see or change the
state, there would be no IMAP view of the piles, and we would specify and test far more
private surface. Confidence: high.

**D2. Route by user-chosen sender rules, with suggestions but no automatic classifier.**
Alternative: Gmail-style machine classification into categories. It loses on three counts:
unpredictability (HEY's whole pitch is "you decide"), cost, and R14, since a server that cannot
read content cannot classify it. Suggestions from headers (`List-Unsubscribe`, `Precedence`,
authentication results) get most of the benefit. Confidence: high.

**D3. Ship the Screener in v0.1 as a setting, off by default for organisation accounts and
imported mailboxes, offered at sign-up for personal accounts. Trust a sender identity only when
DMARC-aligned.**
Alternative: always on, as HEY does. It loses for sales and support inboxes whose job is to hear
from strangers, and for a mailbox imported with ten years of correspondents who would all be
"first-time senders" unless we seed approvals from the import (which we should do anyway).
Confidence: medium; the default is a product call for the owner.

**D4. Remote content: fetch nothing until the user approves the message or the sender; then
fetch through our proxy with a published identity; name known trackers; refuse SVG; cap size.**
Alternative: HEY's design, proxy everything on open. It loses against R4 as written, because a
unique image URL still reports that and when the message was opened. Confidence: high.

**D5. Make the domain setup check a stateful object with an ownership token, per-record
severity, authoritative lookups, external probes and background monitoring, exposed as JSON.**
Alternative: Mailcow's on-demand comparison table. It loses because it cannot prove ownership
(unsafe for multi-tenant hosting), cannot express "missing", and says nothing about whether mail
actually flows. Keep its table layout and zone-file export. Confidence: high.

**D6. Offer DKIM through a CNAME to a name we control as the default on hosted, multi-tenant
deployments, and plain TXT publication for self-hosters.**
Alternative: TXT only, as Mailcow does. It loses on key rotation, which then needs every
customer to edit DNS. Confidence: medium (self-hosters have no stable provider name to point
at, hence both).

**D7. Administrative and agent access use Kith-issued scoped tokens with read, write and send
as separate grants; no API key that "acts as an administrator".**
Alternative: Mailcow's single header key with read-only or read-write scope and an IP list. It
loses on least privilege and audit, and would bypass Cedar. Keep its request log and IP
restriction as extra conditions. Confidence: high.

**D8. One permission model for mail, files and calendars: Kith and Cedar over a resource tree,
with organisation-owned spaces and Nextcloud's share-object fields (states, attributes, expiry,
password, sharer distinct from owner).**
Alternative: Nextcloud's split between additive shares and separate ACL folders. It loses
because two systems with opposite conflict rules confuse administrators and leave "files tied
to their owners". Confidence: high for the model; the mapping detail belongs to the Kith report.

**D9. Extensions run outside the server's trust boundary: webhooks with a filter language,
OAuth clients with Kith scopes, and sandboxed WASM components for in-process hooks, all against
a versioned API negotiated through the JMAP session.**
Alternative: in-process native plugins, as Nextcloud's classic apps. It loses on isolation
(their own threat model declares all apps trusted), on upgrade breakage, and on language
choice; Nextcloud is itself adding out-of-process apps. Confidence: high.

**D10. For R14, model the organisation hook as an additional recipient on every key wrap: a
recovery or compliance key generated and held by the organisation outside the server, visible
to every member in the client, with each use logged. Never make the server the certificate
authority for user keys.**
Alternative: a server-held master key that decrypts on demand (Nextcloud's server-side
encryption, HEY's "at-work" encryption, Mailcow's volume key). It loses because the server then
holds what R14 says it must not, and the Nextcloud history shows that any server role in key
distribution becomes the attack. Nextcloud's "optional central data recovery" goal is the only
specified precedent for such a hook among the products studied; the sibling report
`cryptpad.md` finds that CryptPad has "nothing" resembling compliance access. Confidence:
medium; depends on what the owner means by "hooks" (see open question 4).

**D11. Design for Open Cloud Mesh now (RFC 9421 signing keys published as a JWK Set; pending,
accepted and declined states on shares) and implement it after the drive ships.**
Alternative: federation only between Kin servers through Kith delegation. It loses on
interoperability with Nextcloud, ownCloud, OpenCloud, CERNBox and Seafile. Implementing now
loses too: the draft is at revision 08 and still moving. Confidence: medium.

**D12. One WASM user interface everywhere, in web-view shells with a thin native bridge and a
server-served route manifest, with a local store for offline use.**
Alternative: separate native applications per platform. It loses on team size; HEY ships five
platforms from one web UI with fully native code only on the highest-traffic screens. HEY's
weakness, no offline, is the part we do differently. Confidence: medium; the client report
owns the detail.

**D13. One container, one process, with a first-run setup UI that validates the domain and DNS,
no default password, built-in backup, restore onto a fresh instance, and upgrade with an
automatic pre-upgrade snapshot.**
Alternatives: a Compose stack with helper scripts (Mailcow) or a master container that drives
Docker (Nextcloud AIO). Both lose on moving parts and on handing the Docker socket to the
application. Take AIO's setup UI and restore story, and Mailcow's config generator.
Confidence: high.

---

## 8. Risks

1. **Spam filtering is the hardest thing to absorb into one binary.** Mailcow leans on rspamd
   and its network services (fuzzy hashes, maps, DNSBLs through a private resolver) [V M2, M16].
   A weaker filter makes the Screener a crutch rather than a feature.
2. **R14 removes server features** that sections 2 and 3 take for granted: content search,
   spam scoring on stored mail, quarantine previews, tracker naming, previews, antivirus. Each
   needs a client-side or delivery-time design. Nextcloud's "accepted feature loss" list is the
   checklist [V N13]. Inbound SMTP mail is plaintext on arrival in any case.
3. **Sender identity.** Screener approvals, `$istrusted` and sender rules are only as good as
   DMARC alignment. Unauthenticated mail needs its own conservative path.
4. **Standards still moving.** The keywords are settled (RFC 9979), but snooze is an expired
   draft; JMAP Calendars, Tasks, FileNode, Object Metadata and Mail Sharing are drafts; OCM is
   a draft. Budget for renames.
5. **Deliverability on cloud addresses.** Port 25 restrictions, PTR control and address
   reputation make "cheap cloud" and "sends mail" pull against each other; relay support must
   be first-class.
6. **Scope.** HEY has about sixty features and Mailcow 240 API paths. Section 5.1 already
   assigns about thirty items to v0.1. The synthesis should cut, not add.
7. **Names.** "Imbox", "The Screener", "Paper Trail", "Bubble Up" and "Speakeasy" are HEY's
   product language and HEY is marked as a trademark on its site [V H1]. Use our own names; I
   did not check registrations [I].
8. **Evidence gaps.** Items marked [R] were not verified: Nextcloud's combination rule for
   overlapping shares, its Windows and Linux virtual-file modes, its full-text search back ends,
   suspicious-login internals, what its Mail app does about remote images, and HEY's 2020 stack
   beyond secondary reports. User-sentiment evidence is thin: one long forum thread for
   Nextcloud, one issue thread plus comparison sites for Mailcow.

## 9. Open questions

For the owner:

1. What did "sign-offs" refer to? HEY has Name Tags (short signatures) but nothing by that
   name that I could find.
2. Should the Screener be on by default for personal accounts? For organisation accounts?
3. HEY removes archive, unread counts and badges on principle. Do we keep them available?
4. For R14, is the organisation hook (a) a recovery key that can decrypt members' data, (b) a
   journal copy taken before encryption, or (c) both? They differ in what the server ever sees.
5. Is IMAP needed in v0.1, or is JMAP plus an import tool enough at first?
6. Will there be a hosted multi-tenant service? Ownership tokens and CNAME-delegated DKIM matter
   mostly there.
7. Is ActiveSync out of scope for good?
8. Is federation with Nextcloud-family servers (Open Cloud Mesh) a goal, or only Kin-to-Kin?
9. Do documents mean our own formats (notes, rich text) or Office files? Office formats pull in
   a document server, as they do for Nextcloud.
10. Are antivirus and macro scanning acceptable as optional sidecar processes?

For more research:

11. The exact conditions under which HEY sends mail from a known thread to the Imbox despite a
    sender rule (2.4.2), observed on a live account.
12. Whether `ThreadState` should be a typed object or private JMAP Object Metadata, to be
    settled with the JMAP report's author.
13. How Nextcloud combines permissions when several shares reach the same user, read from
    `lib/private/Share20`.
14. Nextcloud end-to-end v2.1's recovery-key wire format, to judge whether it can be reused.
15. A measured comparison of rspamd against a minimal in-process filter on a real corpus.

---

## 10. Sources

All fetched 2026-11-22 unless a date is given. "Read" means I read the text in this session.

### HEY

| ID | Source | Status |
|----|--------|--------|
| H1 | https://www.hey.com/apps/ | read |
| H2 | https://www.hey.com/features/ and the 40 pages under /features/ (the-screener, the-imbox, the-feed, paper-trail, reply-later, reply-mode, set-aside, bubble-up, spy-pixel-blocker, bundles, collections, merge-threads, rename-subjects, thread-notes, inbox-notes, clips-highlights, all-files, speakeasy, workflows, cover-art, contact-notes, different-states, read-together, power-through-new, notifications, mute-thread, snippets, sharable-links, shared-threads, extensions, send-as, multi-account, big-files, away-autoresponder, reply-to-everyone, spam-corps, security, hey-calendar, hey-journal, email-the-web) | read |
| H3 | https://www.hey.com/how-it-works/ | read |
| H4 | https://www.hey.com/spy-trackers/ | read |
| H5 | https://www.hey.com/image-proxy/ | read |
| H6 | https://www.hey.com/keyboard-shortcuts/ | read |
| H7 | https://www.hey.com/calendar/ , /calendar/mobile/ | read |
| H8 | https://www.hey.com/domains/ , /domains/get-started/ , /domains/shared-threads/ | read |
| H9 | https://www.hey.com/security/ | read |
| H10 | https://www.hey.com/pricing/ | read |
| H11 | https://www.hey.com/faqs/ | read |
| H12 | https://www.hey.com/forever/ , /forwarding/ | read |
| H13 | https://www.hey.com/new/ (changelog) | read |
| H14 | https://www.hey.com/the-hey-way/ , /flow/ , /shield/ , /accessibility/ , /moving-from-gmail/ | read |
| H15 | https://www.hey.com/ai/ , /ai/tools/ (MCP server reference, version 0.2.9) | read |
| H16 | https://www.hey.com/agents/ ; https://github.com/basecamp/hey-cli README and docs/cli.md (raw files, main branch) | read (cli.md in part) |
| H17 | https://help.hey.com/ category pages and about 60 articles, cited by number (722 Screener, 759 Imbox, 761 Feed, 765 Bundles, 766 Bubble Up, 771 Clips, 773 Speakeasy, 775 Sticky notes, 777 Set Aside, 781 Cover Art, 789 Catch-all, 791 Account managers, 805 Recycling, 819 Extensions, 824 Remove a user, 840, 867 2FA, 885 Contacts, 911 System requirements, 923, 929, 938 PWA, 1006, 1012, calendar 799 to 907) | read |
| H18 | https://www.hey.com/collections/ | read |
| H19 | https://www.hey.com/world/ | read |
| H20 | https://www.hey.com/desktop/latest-mac.yml | read |
| H21 | https://snapcraft.io/hey-mail and https://api.snapcraft.io/v2/snaps/info/hey-mail | read |
| H22 | https://hotwired.dev/ ; https://native.hotwired.dev/ (overview, how it works, path configuration, bridge components, native screens); https://dev.37signals.com/ index, /speeding-up-mobile-development-with-turbo/ , /announcing-hotwire-native/ , /bringing-our-apps-back-home/ | read |
| H23 | DNS answers for 37signals.com and hey.com: MX, TXT, `_dmarc`, `_mta-sts`, `heymail._domainkey` | queried |
| H24 | JavaScript Weekly and Changelog items reporting the founder's 2020 posts on HEY's stack | search snippets only |
| H25 | help.hey.com articles 911 and 830 (system requirements, browsers) | read |

### Mailcow

| ID | Source | Status |
|----|--------|--------|
| M1 | https://docs.mailcow.email/ | read |
| M2 | https://docs.mailcow.email/getstarted/prerequisite-system/ | read |
| M3 | https://docs.mailcow.email/getstarted/prerequisite-dns/ | read |
| M4 | https://docs.mailcow.email/getstarted/install/ | read |
| M5 | `docker-compose.yml`, mailcow/mailcow-dockerized, master (raw) | read (services, images, volumes, ports) |
| M6 | `generate_config.sh`, master | read (prompts and variables) |
| M7 | `update.sh`, master; docs /maintenance/update/ | read |
| M8 | `helper-scripts/backup_and_restore.sh`; docs /backup_restore/ (backup, restore, coldstandby) | read |
| M9 | `data/web/inc/ajax/dns_diagnostics.php`, master (also checked line 296 on nightly and staging) | read in full |
| M10 | `data/web/api/openapi.yaml`, master (OpenAPI 3.1.0, 240 paths) | read (path list, key schemas) |
| M11 | `data/web/lang/lang.en-gb.json`, master | read (diagnostics, quarantine, queue, admin, user keys) |
| M12 | docs /manual-guides/mailcow-UI/ : api, bl_wl, config, design, domain_footer, fido, forgot_password, generic-oidc, groups, idp-sync, netfilter, notification-templates, pushover, spamalias, spamfilter, sub_addressing, tags, tfa | read (some truncated) |
| M13 | docs /models/ : acl, passwd, sender_rcv | read |
| M14 | docs /post_installation/firststeps-sync_jobs_migration/ | read in part |
| M15 | docs: firststeps-ssl, setup-mta-sts, Postfix relayhost, tls_policy_override, custom_transport | read in part |
| M16 | docs: Watchdog thresholds, why_unbound, Dovecot fts and mail-crypt, SOGo | read |
| M17 | https://mailcow.email/ (release posts list, navigation) | read |
| M18 | GitHub issues mailcow/mailcow-dockerized #7314 (open, 2026-07-02) and #3133 (2019) | read |
| M19 | selfhosting.sh and similar comparison pages; LowEndTalk comment | search snippets only |
| M20 | mailcow-dockerized README and LICENSE | read |

### Nextcloud

| ID | Source | Status |
|----|--------|--------|
| N1 | https://nextcloud.com/ (navigation), /changelog/ , /install/ , blog posts nextcloud-hub26-winter, -spring, -summer | read (headlines and lists) |
| N2 | `version.php` on nextcloud/server master; https://github.com/nextcloud/server/releases | read |
| N3 | admin manual, release_schedule | read |
| N4 | `lib/public/Share/IShare.php`, `lib/public/Constants.php`, master | read |
| N5 | admin manual, configuration_files/file_sharing_configuration | read |
| N6 | admin manual, configuration_files/federated_cloud_sharing_configuration | read |
| N7 | developer manual, client_apis/OCS/ocs-share-api, ocs-api-overview, ocs-openapi | read |
| N8 | user manual, files/sharing and federated_cloud_sharing | read |
| N9 | nextcloud/groupfolders README (master) | read |
| N10 | admin manual, file_versioning and trashbin_configuration | read (trash in part) |
| N11 | admin manual, files_locking_transactional; nextcloud/files_lock README | read (README in part) |
| N12 | admin manual, encryption_configuration; user manual, encrypting_files; https://nextcloud.com/encryption/ | read in part |
| N13 | nextcloud/end_to_end_encryption README; nextcloud/end_to_end_encryption_rfc README and RFC.md (v2.1) | read: goals, scope, trust model, threat model, parameters, accepted risks |
| N14 | https://eprint.iacr.org/2024/546 (abstract page); CVE records CVE-2023-28997 and CVE-2023-28999 from cveawg.mitre.org; help.nextcloud.com thread 55491 (2019); CVE-2023-28998 | abstract and the two CVE records read; the 2019 thread summarised by the fetch tool; -28998 from a search snippet |
| N15 | https://www.ietf.org/archive/id/draft-ietf-ocm-open-cloud-mesh-08.txt ; datatracker API for the ocm group and documents | read (sections 1, 3, 5, 6, 7 head, 11.5) |
| N16 | admin manual, exapps_management/AppAPIAndExternalApps; developer manual, exapp_development/Introduction | read in part |
| N17 | admin manual: webhook_listeners, automation_overview, file_workflows (index, access_control) | read in part |
| N18 | admin manual, configuration_server/theming | read |
| N19 | developer manual: digging_deeper/search, dashboard; basics/events; app_development/intro | read in part |
| N20 | nextcloud/all-in-one readme (main) | read (feature list, run command, ports) |
| N21 | admin manual: bruteforce_configuration, two_factor-auth; user manual session_management; developer manual LoginFlow, RemoteWipe; https://nextcloud.com/security/ and /security/threat-model/ ; blog post of 2019-09-13 on bounties | read in part; threat-model quotes checked against the page text; blog summarised by fetch tool |
| N22 | admin manual: system_requirements, server_tuning (headings), background_jobs_configuration | read in part |
| N23 | help.nextcloud.com thread 237205 "My main issue with Nextcloud" (2025-12-11), raw Markdown | read (quotes checked against the text) |
| N24 | admin manual: primary_storage, external_storage_configuration_gui, previews_configuration | read in part |
| N25 | nextcloud/notify_push README; user manual desktop: index, conflicts, macosfileprovider, client_features | read in part |
| N26 | admin manual: office/index, office/euro-office/index | read |

### IETF and IANA

| ID | Source | Status |
|----|--------|--------|
| I1 | RFC 9979, "Registration of Further IMAP/JMAP Keywords and Mailbox Name Attributes" (May 2026, Informational), `rfc9979.txt` in the shared `rfc/` folder; I read its last draft (draft-ietf-mailmaint-messageflag-mailboxattribute-13) and confirmed the RFC has the same section numbers and the sentences quoted; IANA registry snapshots `iana-imap-jmap-keywords-2026-06-01.xml` and `iana-imap-mailbox-name-attributes-2026-06-01.xml` | read: sections 5, 7.2, 7.4, 7.6 to 7.8, 8 |
| I2 | draft-ietf-extra-email-snooze-00 (2023-10-23), in `rfc/` | abstract only; details via jmap.md |
| I3 | draft-gondwana-email-big-files-01, in `rfc/` | abstract only |
| I4 | draft-ietf-jmap-filenode-22, in `rfc/` | abstract only |
| n/a | RFC 8620, 8621, 8984, 9553, 9610, 9670, 9421 | cited from memory for what they define; the JMAP report owns them |
