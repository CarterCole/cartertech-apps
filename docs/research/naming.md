# Kin: naming research (suite name, technical name, app names)

Research report, 2026-11-22. The research was stopped early at the owner's request. Every check that was not done is marked **unchecked**.

Marks, as in the other reports:

- **[V]**: verified in this session. I read the primary source or ran the lookup myself.
- **[S]**: taken from a search-result summary or a secondary page.
- **[R]**: recalled, not checked.

Raw data is in `/private/tmp/claude-501/-Users-carter-Code-ai-cartertech-apps/214ae93d-e8e3-4d4c-bca8-11aa3c66603d/scratchpad/naming/data/`: `rdap.json`, `fetch.json`, `classify.json`, `registries.json`, `underscored.csv` and the fetched homepages in `html/`. The scratchpad can be cleared, so copy anything worth keeping.

## 0. Summary

- **Most squatted:** suite, apps, office, hub and workspace.
  - In each case nearly every short TLD is taken. Several are parked or for sale, or held defensively by a large brand. Microsoft holds four of the six `office.*` names; Intuit holds `apps.com`; Meta holds `workplace.com`; Citrix holds `workspace.app`.
  - The same words are also taken on crates.io, npm and GitHub.
  - Used as a DNS label, they fail the IETF domain-verification draft's "service confusion" test. A record at `_apps-challenge` or `_workspace-challenge` does not say which provider it belongs to.
- **Least squatted:** the "kin" compounds.
  - **kinwork, kinset and kinhall** are free on crates.io (all four crate names checked for kinwork and kinset; only the bare name for kinhall) and on npm. Two or three of their six TLDs are still unregistered.
  - **kinhall** is also free as a GitHub name and a Docker Hub namespace, but it was only screened (section 1.5).
  - **kinfold** is not a good choice. At least three unrelated 2026 products use it, and so do an active npm package and a GitHub org.
- **No published ranking of these generic words exists.**
  - The studies I found rank brands, or the keywords attackers add to brands. Akamai's top keywords are support, com, login, help, secure, www, account, app, verify and service.
  - None ranks workspace, suite, office and similar words. The ranking below rests on my own measurements.
- **App names:** Mail, Calendar, Contacts, Drive, Docs, Sheets, Slides, Notes, Tasks, Meet, Chat, Forms, Whiteboard.
  - Avoid: Word, Excel, PowerPoint, Pages, Numbers, Keynote, OneNote, Outlook, Teams, Loop, Keep.
  - Avoid "Writer" (a live US mark held by Writer, Inc.).
- **Top three names:**
  1. Keep **Kin**.
  2. **Kinwork**.
  3. **Kinhall**, subject to the checks left undone.

## 1. Squatting, measured

### 1.1 Method

All lookups ran on 2026-11-22 [V].

- **Domains:** RDAP, queried at each registry's own server from the IANA bootstrap file.
  - Verisign for .com and .net, PIR for .org, Google Registry for .dev and .app.
  - .io is not in the IANA bootstrap file. It was queried at `rdap.identitydigital.services`.
  - An RDAP 404 means not registered. It does not prove the name can be registered: registries hold reserved and premium names that also return 404.
- **Homepages:** every registered domain was fetched with `curl -L`, a 12 s timeout, HTTPS first and then HTTP. Live NS and A records came from `dig`.
- **Parking signatures:** name servers at sedoparking.com, afternic.com, dan.com, brandbucket.com, eftydns.com and giantpanda.com.
  - **GoDaddy:** a page whose only content is `window.location.href="/lander"`. I followed `/lander`: when it redirects to `forsale.godaddy.com/forsale/<domain>` the name is for sale. When it returns 200, it is a GoDaddy parking page.
  - **Spaceship:** the page title "<domain> for sale | Spaceship.com".
  - **Efty:** "domain name is for sale. Inquire now".
  - **MarkMonitor:** its holding page.
- **Registries:**
  - crates.io: `/api/v1/crates/<name>`, plus the result count of a search for the word.
  - npm: the registry document for the package name, and `/-/org/<scope>/package`, which returns 404 "Scope not found" when the scope is free.
  - GitHub: `api.github.com/users/<name>`, unauthenticated.
  - Docker Hub: `/v2/users/<name>/` and `/v2/orgs/<name>/`.
  - Homebrew: `formulae.brew.sh/api/formula|cask/<name>.json`.
- **Coinages tested in full:** kinfold, kinwork, kinset and toft (an Old English word for a homestead plot).
- **Coinages screened only:** kinhold, kinhall, kinstead, kinroom, kinlet, kinapps, kinsuite and kinden.

### 1.2 Domains

Key:

- **P** real product or organisation
- **S** for sale
- **K** parked
- **D** defensive holding by a brand
- **R** redirect elsewhere
- **N** no response or no DNS
- **C** "coming soon" or placeholder
- **free** RDAP 404

| Word | .com | .net | .org | .io | .dev | .app |
|---|---|---|---|---|---|---|
| workspace | P (furniture maker) | K (Sedo NS and page) | P (sign-in app) | P (team dashboard) | R (to a GitHub repo) | D/R (Citrix, MarkMonitor) |
| workplace | R (Meta Workplace, end of life) | S (Efty) | P | P (project-management SaaS) | C | N |
| suite | S (Efty "premium domain") | C (GiantPanda NS) | C (GiantPanda NS) | N | P (NetSuite consultancy) | S (Afternic NS, GoDaddy forsale) |
| apps | R (Intuit QuickBooks) | N | D (MarkMonitor holding page) | N | S (Afternic, GoDaddy forsale) | S (Dan.com NS, GoDaddy forsale) |
| office | R/D (Microsoft 365) | D/N (Microsoft, Azure DNS) | P (German "Office download" site) | K ("No forwarding set") | D/N (Com Laude, Azure DNS) | D/N (Com Laude, Azure DNS) |
| works | N | P (personal page) | N | P (artist portfolios) | S (Spaceship) | N |
| cloud | P (Cloud Software Group) | R (Virtuozzo) | P (FinOps waitlist) | K (GoDaddy parking) | free (probably reserved; **unchecked**) | free (probably reserved; **unchecked**) |
| hub | P (fund-accounting software) | S (Afternic, GoDaddy forsale) | N | N | P (HuB Telematica) | K (Sedo NS) |
| one | P (One.com web hosting) | N (Windstream) | P (ONE campaign, behind a bot wall) | P (payments) | C | R (OnePay) |
| kin | P (Kin home insurance) | P (KIN Global events) | N | S (BrandBucket) | P (Google Sites page) | C (101domain placeholder) |
| kinfold | P (Shopify store behind a password) | N (registered 2026) | P ("shared lists, todos and budgets", 2026) | P (private updates app, 2026) | N (registered 2026) | P (community directory, 2026) |
| kinwork | S (Spaceship) | C (Vercel placeholder) | P (occupational-health coaching) | **free** | **free** | N (registered 2026-01) |
| kinset | P (Kinset, a connected-products platform) | N | **free** | **free** | N (registered 2025) | C ("launching soon") |
| toft | P (Danish planning organisation) | S (Afternic, GoDaddy forsale) | K (GoDaddy parking) | N (HTTP 404) | N | N |

**Combinations.**

- All 42 names of the forms `cartertech<word>.com`, `cartertech-<word>.com` and `cartercole<word>.com` are unregistered (RDAP 404), with one exception [V].
- The exception is `cartertechworks.com`. It was registered at GoDaddy on 2017-12-01 by an unknown party and shows a GoDaddy parking lander [V].
- `<word>.cartercole.net` sits in the owner's own zone, so every candidate is available there.

**Screen of other coinages (.com, .io and .dev only).** Every .com is registered; I did not classify those homepages (**unchecked**).

| Name | .io | .dev |
|---|---|---|
| kinhall | free | free |
| kinstead | free | free |
| kinroom | free | free |
| kinapps | free | free |
| kinsuite | free | free |
| kinhold | taken | free |
| kinlet | taken | free |
| kinden | taken | free |

### 1.3 Registries

Columns 2 to 5 are crates.io (`<w>` / `-core` / `-server` / `-cli`). "Taken" means the name exists.

| Word | crate `<w>` | `-core` | `-server` | `-cli` | npm `<w>` | npm `@<w>` scope | GitHub | Docker Hub | Homebrew |
|---|---|---|---|---|---|---|---|---|---|
| workspace | taken (2019) | free | free | taken (2026) | taken | exists | user | org | free |
| workplace | free | free | free | free | taken | exists | user | org | free |
| suite | taken (owner offers to transfer it free) | free | free | free | taken | exists | user | free | free |
| apps | taken | free | free | free | taken (Heroku) | exists | reserved by GitHub (redirects to Marketplace) | org | free |
| office | taken (owner offers it; points to calamine) | free | free | free | taken | 3 packages | user | free | free |
| works | free | free | free | free | taken | 1 package | 404 (may be reserved; **unchecked**) | taken | free |
| cloud | taken (2026) | free | free | free | taken | exists | 404 (may be reserved; **unchecked**) | taken | free |
| hub | taken | free | free | free | taken | 7 packages | user (Hub Culture) | org | formula `hub` taken (GitHub CLI wrapper) |
| one | taken | free | free | free | taken (One, a React framework, active) | 5 packages | user | free | free |
| kin | taken (bearcove, placeholder 0.0.0, 2026-03) | free | free | free | taken (2022, idle) | 6 packages | org "Kin", 20 repos, Rails and Terraform work | free | formula `kin` taken (PBXProj tool) |
| kinfold | free | free | free | free | taken (active, updated 2026-11-22) | 5 packages | org (2026, empty) | free | free |
| kinwork | free | free | free | free | **free** | **free** | org (2015, empty) | taken | free |
| kinset | free | free | free | free | **free** | exists, empty | user (empty) | **free** | free |
| toft | free | free | free | free | taken (empty placeholder) | exists | user (empty) | taken | free |
| kinhall (screen) | free | not checked | not checked | not checked | free | free | **free** | **free** | **unchecked** |

**Search crowding.** Total crates.io results for each word [V]:

- one: 96,996
- works: 88,864
- workspace: 33,081
- apps: 33,033
- suite: 19,307
- cloud: 10,496
- hub: 3,897
- office: 1,319
- kin: 1,131
- workplace: 46
- toft: 1
- kinfold, kinwork, kinset: 0

**Notes on the "taken" entries.**

- Who runs the "kin" GitHub org is an inference. Its repositories suggest the Kin insurance company (**unchecked**).
- A taken GitHub name with no repositories can sometimes be released through GitHub's name-squatting policy. I did not check this (**unchecked**).

### 1.4 DNS labels

- **IANA underscore registry (RFC 8552), checked [V]:** none of the 15 candidate words, nor `kith`, appears as `_<word>` or as a prefix of a registered label.
  - The registry has 75 entries, including `_acme-challenge`, `_splitdns-challenge`, `_nnu-verification` and `_for-sale` (RFC 10023).
  - `_kin-challenge` and `_kith` are unregistered, as dns.md already noted.
- **IETF domain-verification draft,** `draft-ietf-dnsop-domain-verification-techniques-13` [V]:
  - Section 6.2 recommends the label `_<PROVIDER_RELEVANT_NAME>-challenge`.
  - Section 9.3 (service confusion) says "Both the Application Service Provider and the service being authenticated and authorized should be unambiguous from the Validation Record".
  - This is the main technical argument against generic words. `_apps-challenge`, `_cloud-challenge`, `_hub-challenge`, `_one-challenge`, `_workspace-challenge` and `_suite-challenge` do not name a provider, and another vendor could plausibly pick the same label.
- **DKIM selectors:**
  - Large providers prefix selectors with their own name or a short code: google, selector1/2 (Microsoft), protonmail, s1/s2 (SendGrid), k1/k2 (Mailchimp), mte1/2, ctct1/2, zendesk1/2, fm1-3, purelymail1-3 [S: suped.com list; also dns.md section 3, V].
  - **No published selector list uses any candidate word** [S: suped.com; V: Hanno Böck's scan list, which is default, dkim, domk, k1, key1, key2, mail, s1, selector1, selector2].
  - `kin-r1` and similar selectors are therefore collision-free in practice. `one-r1` or `cloud-r1` would be too, but they say nothing about who signs the mail.

### 1.5 Published evidence on squatted keywords

- **WIPO, 2025 caseload** (published 2026-01-14) [V]: about 6,200 cases, WIPO's highest on record.
  - Most complainants come from the United States, France and the United Kingdom.
  - The announcement does not break cases down by keyword or name type. https://www.wipo.int/en/web/amc/w/news-domain-name-disputes/2026/news_0001
  - Secondary figures [S]: 6,282 cases, up 1.8%; 5,713 of them .com. https://domainnamewire.com/2026/01/15/wipo-handles-record-number-of-domain-disputes-in-2025/
- **Akamai, "The Most Common Combosquatting Keyword Is 'Support'"** (2023-03-29) [V]: drawn from confirmed phishing domains with hyphens.
  - The top 10 are support, com, login, help, secure, www, account, app, verify and service.
  - "app" is 8th. The other candidate words are not in the top 10.
  - A top-50 list is said to be on GitHub, but I did not find it (**unchecked**). https://www.akamai.com/blog/security-research/combosquatting-keyword-analysis-support
- **Palo Alto Unit 42, "Cybersquatting"** (2020-09-01) [V]: 13,857 squatting domains in December 2019, of which 18.59% were malicious and 36.57% suspicious.
  - It ranks brands, not generic words, and none of the candidate words appears. https://unit42.paloaltonetworks.com/cybersquatting/
- **Kintis et al., "Hiding in Plain Sight"** (ACM CCS 2017) [S]: 2.7 million combosquatting domains targeting 268 trademarks, about 100 times more than typosquatting. https://arxiv.org/abs/1708.08519
- **Not consulted (unchecked):** Cisco Talos, DomainTools, Interisle and ICANN reports.

**Conclusion.** No source ranks workspace, workplace, suite, apps, office, works, cloud, hub or one. The one relevant point is that "app" is a top-10 phishing combosquat keyword. That counts against "apps" for anything users must trust in a link or DNS record.

### 1.6 Score and ranking

The score runs from 0 to 10. Each point is one of:

- one of the six TLDs parked, for sale or held defensively;
- each of crates.io `<w>`, npm `<w>`, the npm scope or GitHub taken by an unrelated party;
- the word being generic enough to cause the DNS-label confusion described in section 1.4, or clashing with a famous brand in this market.

The weighting is my judgement.

| Rank, least to most | Word | Score | Verdict |
|---|---|---|---|
| 1 | kinhall | about 2, partial | Cleanest on the screen. .com status and trademarks **unchecked**. |
| 2 | kinwork | 3 | Every crate name free, npm name and scope free, .io and .dev free. .com for sale; GitHub org dormant. |
| 3 | kinset | 4 | Package registries free. A real company, Kinset, uses kinset.com (consumer-product labels). |
| 4 | toft | 5 | Crates free. npm placeholder; .net and .org parked or for sale; an obscure word. |
| 5 | kin | 6 | crates `kin-*` free, but bare `kin` is taken on crates, npm, GitHub and Homebrew. kin.io for sale; Kin Insurance holds .com. |
| 6 | workplace | 6 | Crates free. Meta's "Workplace" brand; .net for sale. |
| 7 | works | 6 | Crates free. Generic label; .dev for sale; three TLDs unresponsive. |
| 8 | kinfold | 6 | Crowded by 2026 start-ups. |
| 9 | one | 7 | Busiest registry word; One.com and OnePay. Generic label. |
| 10 | cloud | 7 | Generic label. Cloud Software Group; .io parked. |
| 11 | hub | 8 | .net for sale, .app parked; the `hub` brew formula; HubSpot and GitHub associations. |
| 12 | workspace | 8 | Google Workspace and Citrix Workspace; .net parked. |
| 13 | apps | 9 | .dev and .app for sale; GitHub name reserved; "app" is a top-10 phishing keyword. |
| 14 | suite | 9 | Four of six TLDs for sale or placeholders. |
| 15 | office | 10 | Microsoft holds four TLDs; trademark risk; .io parked. |

## 2. App-name convention

This section was gathered by a sub-agent from the vendors' own pages on 2026-11-22. Almost every cell was read on the primary page [V]; its source list is reproduced in the appendix.

Key: (G) a generic word, with or without a vendor prefix; (B) a brand or coined word.

| App | Google Workspace | Microsoft 365 | Apple | Zoho Workplace | Proton | Nextcloud | LibreOffice | Collabora | ONLYOFFICE | CryptPad | kSuite | Tuta | Fastmail |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Mail | Gmail (B) | Outlook (B) | Mail | Zoho Mail | Proton Mail | Mail | none | none | Mail | none | Mail | Tuta Mail | Fastmail (B) |
| Calendar | Calendar | Calendar (in Outlook) | Calendar | Zoho Calendar | Proton Calendar | Calendar | none | none | Calendar | Calendar | Calendar | Tuta Calendar | Calendar |
| Contacts | Contacts | People | Contacts | Contacts | Proton Contacts | Contacts | none | none | People | Contacts | Contacts | inside Mail | Contacts |
| Files | Drive | OneDrive (B) | iCloud Drive, Files | WorkDrive (B) | Proton Drive | Files | none | none | Files, Rooms | CryptDrive (B) | kDrive (B) | Tuta Drive (beta) | Files |
| Word processor | Docs | Word (B) | Pages (B) | Writer (B) | Proton Docs | Write, Text | Writer (B) | Writer (B) | Document Editor / Word Processor | Document, Rich Text | Docs | none | none |
| Spreadsheet | Sheets | Excel (B) | Numbers (B) | Sheet | Proton Sheets | Spreadsheet | Calc (B) | Calc (B) | Spreadsheet Editor / Sheets | Sheet | Grids (B) | none | none |
| Presentation | Slides | PowerPoint (B) | Keynote (B) | Show (B) | none | Present | Impress (B) | Impress (B) | Presentation Editor / Slides | Presentation | Points (B) | none | none |
| Notes | Keep (B) | OneNote (B) | Notes | Notes | Standard Notes (B) | Notes | none | none | none | none | none | none | Notes |
| Tasks | Tasks | To Do, Planner | Reminders | ToDo | none | Tasks, Deck | none | none | Projects | Kanban | none | none | none |
| Meetings | Meet | Teams (B) | FaceTime (B) | Zoho Meeting | Proton Meet | Talk | none | none | none | none | kMeet (B) | none | none |
| Chat | Chat | Teams (B) | Messages | Cliq (B) | none | Talk | none | none | none | Chat | kChat (B) | none | none |
| Forms | Forms | Forms | none | Zoho Forms | none | Forms | none | none | Forms | Form | none | none | none |
| Whiteboard | none (Jamboard ended 2024) | Whiteboard | Freeform (B) | none (a feature of Cliq) | none | Whiteboard | none | none | none | Whiteboard | none | none | none |

**Most common generic name per row.**

| Row | Most common generic name |
|---|---|
| Mail | Mail (7 of the 10 suites that have mail) |
| Calendar | Calendar (11 of 11) |
| Contacts | Contacts (9; "People" 2) |
| Files | Drive ("drive" appears in 8 of 11 storage names; "Files" 3) |
| Word processor | Docs and Writer tie at 3 each |
| Spreadsheet | Sheet(s) (4 or 5) |
| Presentation | No majority; brand names dominate. Slides is the best-known generic name. |
| Notes | Notes (4) |
| Tasks | Tasks and To Do tie at 2 each |
| Meetings | Meet (2) |
| Chat | Chat (2) |
| Forms | Forms (6 of 6) |
| Whiteboard | Whiteboard (3 of 4) |

**File nouns.** Users and vendors still say "document", "spreadsheet" and "presentation". Microsoft's style guide prefers "document, workbook, presentation" [V]. Google Books Ngram data (published books, 2022) shows "new document" used about 17 times as often as "new doc" [V].

**Trademarks to avoid** [V: vendor trademark lists plus a USPTO search; EUIPO not checked]:

- **Microsoft:** Excel, PowerPoint, OneNote, Outlook, OneDrive, Microsoft Teams and Microsoft Loop are word marks.
  - "Word" appears only as a logo mark on the October 2026 list, but decades of use make it unsafe.
- **Apple:** Pages, Numbers, Keynote, Freeform, FaceTime, iCloud and iWork are registered.
- **Google:**
  - Its list claims only the prefixed forms (Google Docs, Google Sheets, Google Slides, Google Drive and so on), not the bare words.
  - It has a registered "Meet" logo mark for hardware.
  - Gmail, Google Meet, Google Keep, Google Chat and Google Workspace are registered.
- **Infomaniak:** kDrive and kSuite are registered in the US.
- **Zoho:** Cliq is registered.
- **Third parties holding the generic words:**
  - WRITER: Writer, Inc., Reg. 6592973, for writing software. Avoid "Writer".
  - SLIDES: Slides, Inc., Reg. 5075302, for presentation software. It is on the Supplemental Register, which gives weaker rights.
  - NOTES: HCL, Reg. 2432436, for personal-information-management and email software (the Lotus Notes lineage).
- **This is not legal clearance.**

**Recommended app names.** Each is "Kin X", or just "X" when white-labelled.

| App | Name | Reason |
|---|---|---|
| Mail | **Mail** | The majority generic name, and the one users search for. |
| Calendar | **Calendar** | Unanimous. |
| Contacts | **Contacts** | 9 of 11 suites; "People" is Microsoft's word. |
| Files | **Drive** | The industry noun. Call the items "files" in the UI. "Files" alone is the fallback if Drive feels too Google-like. |
| Word processor | **Docs** | Generic and familiar. Google claims only "Google Docs". Avoid "Writer" (a live third-party mark) and "Word". |
| Spreadsheet | **Sheets** | The most common generic name. Avoid Excel, Numbers and Calc. |
| Presentation | **Slides** | The best-understood generic name. The SLIDES mark is on the weak Supplemental Register; "Presentations" is the safe fallback. Avoid PowerPoint, Keynote, Impress and Show. |
| Notes | **Notes** | Apple, Zoho, Nextcloud and Fastmail all use it bare. Note the HCL mark. |
| Tasks | **Tasks** | Google and Nextcloud use it; it reads better than "To Do" and avoids Microsoft's phrase. |
| Meetings (later) | **Meet** | Two suites; a short verb. |
| Chat (later) | **Chat** | Plain. |
| Forms (later) | **Forms** | Unanimous. |
| Whiteboard (later) | **Whiteboard** | The majority name; Freeform is Apple's. |

Generic names also suit white-labelling: a customer's users see "Acme Mail" or "Acme Docs", with nothing of Kin's to rebrand.

## 3. Recommended technical name and product name

Criteria: least squatted and least confusable; easy to say and type; neutral inside a customer's zone; free on the package registries; no well-known clash; fits beside Kith.

1. **Kin** (technical name `kin`; product "Kin"; crates `kin-core`, `kin-server`, `kin-cli`).
   - **For:**
     - Three letters, and pairs with Kith ("kith and kin").
     - `_kin-challenge` and `kin-r1` are unregistered and unambiguous.
     - Every `kin-*` crate is free, the Docker Hub namespace is free, and all `cartertech*kin*` names are free.
   - **Against:**
     - The bare `kin` is taken on crates.io (a bearcove placeholder), npm, GitHub (an org probably belonging to Kin Insurance; **unchecked**) and Homebrew.
     - kin.io is for sale.
     - It needs its own GitHub org (CarterCole/kin is fine) and an npm scope other than `@kin`.
   - **Trademarks:** **unchecked.** Kin Insurance and the former Kik "Kin" token are outside this market [R].
2. **Kinwork** (`kinwork`).
   - **For:**
     - The cleanest fully checked name: every crate name, npm and the npm scope are free.
     - kinwork.io and kinwork.dev are unregistered; kinwork.com is for sale on Spaceship.
     - Says "work" and keeps the Kith pairing.
   - **Against:**
     - Seven letters.
     - The GitHub org is taken, though dormant since 2015.
     - The Docker namespace is taken.
     - kinwork.org is a coaching business.
   - **Trademarks:** **unchecked.**
3. **Kinhall** (`kinhall`).
   - **For:**
     - On the screen it is free on crates (bare name only), npm, the npm scope, GitHub and Docker Hub, with .io and .dev unregistered.
     - "Hall" suggests a shared place, which suits a suite.
   - **Against:**
     - Only screened. The `-core`, `-server` and `-cli` crates, Homebrew, the use of kinhall.com and trademarks are **unchecked**.
     - Less obvious in meaning than Kinwork.

**Not recommended:**

- **workspace, workplace, suite, apps, office, works, cloud, hub and one,** used as the technical name: all squatted or brand-held, and they make ambiguous DNS labels (section 1.4).
- **kinfold:** crowded.
- **kinset:** Kinset is an existing company.

**Follow-ups before deciding:**

- A USPTO and EUIPO search on the chosen name.
- The full check of kinhall.
- Whether the GitHub name `kinwork` can be released.
- Registering the chosen `_<name>-challenge` label under RFC 8552 once the name is final (dns.md section 6).

## Appendix: sources

| Source | Mark |
|---|---|
| IANA RDAP bootstrap, https://data.iana.org/rdap/dns.json | V |
| Registry RDAP servers: rdap.verisign.com, rdap.publicinterestregistry.org, pubapi.registry.google, rdap.identitydigital.services | V |
| IANA underscore registry, https://www.iana.org/assignments/dns-parameters/underscored-globally-scoped-dns-node-names.csv | V |
| https://www.ietf.org/archive/id/draft-ietf-dnsop-domain-verification-techniques-13.txt (sections 6.2, 9.3, 9.4) | V |
| crates.io API, registry.npmjs.org, api.github.com, hub.docker.com/v2, formulae.brew.sh | V |
| https://www.suped.com/guides/dkim/a-list-of-the-most-common-dkim-selectors-and-how-to-use-them | S |
| https://16years.secvuln.info/scandkim.html | V |
| WIPO, https://www.wipo.int/en/web/amc/w/news-domain-name-disputes/2026/news_0001 | V |
| Domain Name Wire, https://domainnamewire.com/2026/01/15/wipo-handles-record-number-of-domain-disputes-in-2025/ | S |
| Akamai, https://www.akamai.com/blog/security-research/combosquatting-keyword-analysis-support | V |
| Unit 42, https://unit42.paloaltonetworks.com/cybersquatting/ | V |
| Kintis et al., https://arxiv.org/abs/1708.08519 | S |
| Google products and trademark list: https://workspace.google.com/products/ , https://about.google/brand-resource-center/trademark-list/ | V |
| Microsoft trademark list, October 2026: https://cdn-dynmedia-1.microsoft.com/is/content/microsoftcorp/microsoft/mscle/documents/presentations/Trademarks_List_FY27Q2.pdf | V |
| Microsoft support pages: https://support.microsoft.com/en-us/office | V |
| Microsoft style guide: https://learn.microsoft.com/en-us/style-guide/a-z-word-list-term-collections/f/file | V |
| Apple: https://www.apple.com/icloud/ , https://www.apple.com/iwork/ , https://www.apple.com/legal/intellectual-property/trademark/appletmlist.html | V |
| Zoho: https://www.zoho.com/workplace/ , https://www.zoho.com/workplace/pricing.html | V |
| Proton: https://proton.me/ , https://proton.me/business/plans | V |
| Nextcloud: https://nextcloud.com/hub/ , https://nextcloud.com/office/ , https://apps.nextcloud.com/ | V |
| LibreOffice: https://www.libreoffice.org/discover/libreoffice/ | V |
| Collabora: https://www.collaboraonline.com/collabora-online/ | V |
| ONLYOFFICE: https://www.onlyoffice.com/ and its /word-processor, /sheets, /slides and /workspace pages | V |
| CryptPad: https://cryptpad.org/apps/ | V |
| Infomaniak: https://www.infomaniak.com/en/ksuite | V |
| Tuta: https://tuta.com/ | V |
| Fastmail: https://www.fastmail.com/features/ | V |
| USPTO trademark search, https://tmsearch.uspto.gov , and TSDR records sn90114609 (WRITER), sn86732133 (SLIDES), sn74693975 (NOTES), sn97044496 (Google "Meet" design) | V |
| Google Books Ngram JSON | V |
