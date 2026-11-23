# The JMAP protocol family: status on 2026-11-22, implementation checklist, extension design

Research topic for the Kin project (self-hostable, multi-tenant mail / files / calendar / tasks / contacts / notes; Rust server, Rust-to-WASM web client, Postgres and/or S3 storage, Kith for identity and authorization). Research date: 2026-11-22.

## 0. How to read this report

| Marker | Meaning |
|---|---|
| `[V file:lines]` | Verified in this session by reading the local plain-text copy under `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/rfc/` (file name without the directory, then line numbers). |
| `[V url]` | Verified in this session by fetching that URL today. |
| `[R]` | Recalled from training data, not re-verified today. Treat as a lead. |
| `[A]` | My own analysis or assumption, not stated by a source. |

Release tiers used in the tables: **R1** first release (mail app), **R1.x** mail follow-ups, **R2** files app, **R3** calendar and contacts, **R4** tasks and notes, **Later** when a concrete need appears, **Never** do not implement.

All spec text is summarized in my own words; identifiers, type signatures and error strings are exact.

## 1. What changed since most people last looked (all verified today)

1. **No 8620bis or 8621bis exists.** The datatracker has no draft with either name; RFC 8620 is updated only by RFC 9404 and RFC 9670, RFC 8621 by nothing `[V https://datatracker.ietf.org/api/v1/doc/relateddocument/?target__name=rfc8620&relationship=updates]`. Pending documents that say "Updates: 8620 (if approved)": blobext-05, conditional-03, filenode-22, mailmaint-oauth-public-08, atwood-jmap-updates-00; mail-sharing-02 says "Updates: RFC8621" `[V draft headers]`.
2. **JMAP for Calendars is still not an RFC.** IESG approved -22 on 2024-11-14; it was pulled from AUTH48 on 2025-05-17 over JSCalendar/iCalendar compatibility, rebased on JSCalendar 2.0, and is now -34 (2026-11-15) sitting in the RFC Editor queue in state "Blocked: Reference Not Received", waiting for `draft-ietf-calext-jscalendarbis` `[V https://datatracker.ietf.org/api/v1/doc/docevent/?doc__name=draft-ietf-jmap-calendars]`. IANA has already registered its capabilities, data types and error codes `[V iana-jmap-registries-2025-05-02.xml]`.
3. **JSCalendar 2.0** (`draft-ietf-calext-jscalendarbis-23`, 2026-11-19, obsoletes RFC 8984) is in IETF Last Call until 2026-11-26. At IETF 127 (2026-11-19) the room agreed to **remove the Task object from it** and publish 2.0 for events only; Task is to be revised inside JMAP for Tasks `[V ietf127-jmap-minutes-2026-11-19.txt; IETF 127 slides "jscalendar & jscontact", slide 11]`.
4. **JMAP for Tasks was restarted from scratch.** `draft-ietf-jmap-tasks-07` (2026-11-19, R. Signes and H. Happel, title "JMAP for Task Lists") replaces the expired 2023 design; it mirrors JMAP Calendars, has no scheduling, and defines `TaskList`, `Task`, `TaskNotification` `[V draft-ietf-jmap-tasks-07.txt:155-180,1.5]`. WG milestone: submit to IESG 2027-03-31 `[V datatracker milestones API]`.
5. **JMAP file storage is `draft-ietf-jmap-filenode-22`** (2026-11-18): typed nodes (`File`, `Directory`, `SymLink`), ACLs only on directories with inheritance, RFC 9670 sharing, optional direct HTTP PUT/PATCH. Its author calls it ready for WG Last Call together with blobext; milestone "submit to IESG" is 2026-11-30 `[V IETF 127 slides "filenode et al"; milestones API]`. Stalwart ships an older revision (-17) `[V https://raw.githubusercontent.com/stalwartlabs/stalwart/main/README.md]`.
6. **New RFCs in 2026:** RFC 9979 (May 2026; 17 IMAP/JMAP keywords and the `Snoozed`, `Scheduled`, `Memos` mailbox roles), RFC 9982 (May 2026; JSContact 2.0, `uid` optional), RFC 10050 (Sep 2026; JSContact profiles), RFC 10051 (Oct 2026; Task Extensions to iCalendar), RFC 10080 (Oct 2026; Expires header) `[V rfc9979.txt, rfc9982.txt, rfc10050.txt, rfc10051.txt, rfc10080.txt headers]`.
7. **New WG documents adopted 2025-2026:** emailpush-05, metadata-05, mail-sharing-02, refplus-02, blobext-05, conditional-03, object-history-04 `[V datatracker document API]`.
8. **Authentication is being standardized next door.** `draft-ietf-mailmaint-oauth-public-08` (WG document, 2026-11-19) profiles OAuth for native clients of JMAP/IMAP/SMTP/CalDAV/CardDAV, defines scopes `urn:ietf:params:oauth:scope:mail|contacts|calendars`, and adds an "Interoperable OAuth Scopes" column to the JMAP Capabilities registry `[V draft-ietf-mailmaint-oauth-public-08.txt:205-340,2716-2920]`. Fastmail already supports it `[V https://www.fastmail.com/dev/]`.
9. **There is still no notes standard.** IETF 126 minutes record the question and three answers: use Object Metadata, use a vendor Note type (Fastmail does), or store notes as files `[V https://datatracker.ietf.org/meeting/126/materials/minutes-126-jmap-202607201430-00.md]`.
10. **The reference test suite is alive.** `fastmail/JMAP-TestSuite` master has 173 test files covering core, mail, submission, MDN, blob, quota, sharing, contacts and calendars, with Stalwart and Cyrus Docker adapters `[V tarball of master fetched today]`.

## 2. Status table

### 2.1 Published RFCs

Dates and categories come from the RFC headers in the local copies `[V]`. Capability URIs are checked against the IANA JMAP registries snapshot (last updated 2025-05-02) `[V iana-jmap-registries-2025-05-02.xml]`.

| Document | Published | Capability URI(s) | Defines | Errata / successor | Tier |
|---|---|---|---|---|---|
| RFC 8620 JMAP core | Jul 2019, PS | `urn:ietf:params:jmap:core` | Session, request/response envelope, result references, standard methods, blobs, push | Updated by RFC 9404, RFC 9670. Errata: 5791 verified; 6603, 6604, 6605, 6606, 6607, 9268 reported (section 2.6) | **R1** |
| RFC 8621 JMAP Mail | Aug 2019, PS | `urn:ietf:params:jmap:mail`, `...:submission`, `...:vacationresponse` | Mailbox, Thread, Email, SearchSnippet, Identity, EmailSubmission, VacationResponse, `EmailDelivery` push type | No errata filed `[V https://www.rfc-editor.org/errata_search.php?rfc=8621]` | **R1** |
| RFC 8887 JMAP over WebSocket | Aug 2020, PS | `urn:ietf:params:jmap:websocket` (defined in the RFC; **absent from the IANA capabilities registry**, the RFC only registered the `jmap` WebSocket subprotocol `[V rfc8887.txt IANA section; registry XML has 0 matches for "websocket"]`) | `wss` transport for requests and push | none | **R1** (the WASM client benefits most) |
| RFC 9007 MDN | Mar 2021, PS | `urn:ietf:params:jmap:mdn` | `MDN/send`, `MDN/parse`, error `mdnAlreadySent` | none | R1.x |
| RFC 9219 S/MIME verification | Apr 2022, PS | `urn:ietf:params:jmap:smimeverify` | `smimeStatus`, `smimeStatusAtDelivery`, `smimeErrors`, `smimeVerifiedAt` on Email/get; filters `hasSmime`, `hasVerifiedSmime`, `hasVerifiedSmimeAtDelivery` | none | Later |
| RFC 9404 Blob management | Aug 2023, PS, updates 8620 | `urn:ietf:params:jmap:blob` | `Blob/upload`, `Blob/get`, `Blob/lookup`; creates the JMAP Data Types registry; error `unknownDataType` | Errata 9307, 9308 reported 2026-11-13 (examples contradict text). To be obsoleted by blobext | **R1** (`Blob/upload`, `Blob/get`); `Blob/lookup` R2 |
| RFC 9425 Quotas | Jun 2023, PS | `urn:ietf:params:jmap:quota` | `Quota` with `/get`, `/changes`, `/query`, `/queryChanges` | none | **R1** |
| RFC 9610 Contacts | Dec 2024, PS | `urn:ietf:params:jmap:contacts` | AddressBook, ContactCard; error `addressBookHasContents` | none | R3 (cheap; consider R1.x for recipient autocomplete) |
| RFC 9553 JSContact 1.0 | May 2024, PS | n/a | `Card` data model | Errata pending; version 3.0 planned via `draft-loffredo-calext-jscontact-eai` `[V IETF 127 minutes]` | R3 |
| RFC 9554 | May 2024, PS | n/a | vCard extensions for JSContact | To be obsoleted by rfc9555bis `[V IETF 127 slides]` | R3 only with vCard import/export |
| RFC 9555 | May 2024, PS | n/a | JSContact to and from vCard | `draft-ietf-calext-rfc9555bis-03` active | R3 via the `calcard` crate |
| RFC 9982 JSContact 2.0 | May 2026, PS, updates 9555 | n/a | `uid` becomes optional; version "2.0"; must not reject cards without uid unless another document says so `[V rfc9982.txt §3]`. JMAP Contacts still forbids duplicate uids per account | none | R3 |
| RFC 10050 | Sep 2026, PS | n/a | JSContact profiles registry | erratum 9201 mentioned at IETF 127 | Later |
| RFC 8984 JSCalendar 1.0 | Jul 2021, PS | n/a | Event, Task, Group | Will be obsoleted by JSCalendar 2.0 | **Never** implement 1.0 as the model; go straight to 2.0 |
| RFC 9661 Sieve | Sep 2024, PS | `urn:ietf:params:jmap:sieve` | SieveScript `/get`, `/set`, `/query`, `/validate`; errors `invalidSieve`, `sieveIsActive` | none | R1.x (user filters) |
| RFC 9670 Sharing | Nov 2024, PS, updates 8620 | `urn:ietf:params:jmap:principals`, `urn:ietf:params:jmap:principals:owner` | Principal, ShareNotification, the `isSubscribed` / `myRights` / `shareWith` framework | none | **R1** (this is where Kith plugs in) |
| RFC 9749 VAPID for WebPush | Mar 2025, PS | `urn:ietf:params:jmap:webpush-vapid` | `applicationServerKey` in session; VAPID JWT on every push | Erratum 9055 reported (delete the PushSubscription StateChange paragraph in §5) | **R1** |
| RFC 9698 JMAPACCESS | Jan 2025, PS | IMAP capability | Lets an IMAP client find the JMAP endpoint | n/a | Never, unless an IMAP gateway ships |
| RFC 9979 keywords and mailbox attributes | May 2026, Informational | n/a | `$autosent`, `$canunsubscribe`, `$followed`, `$hasattachment`, `$hasmemo`, `$hasnoattachment`, `$imported`, `$istrusted`, `$MailFlagBit0..2`, `$maskedemail`, `$memo`, `$muted`, `$new`, `$notify`, `$unsubscribed`; roles `snoozed`, `scheduled`, `memos` | none | **R1** |
| RFC 9228 Delivered-To | Apr 2022, Experimental (Independent stream) | n/a | `Delivered-To:` trace header syntax and stacking order | none | **R1** (delivery pipeline) |
| RFC 10051 | Oct 2026, PS | n/a | VTODO extensions | n/a | R4 input for import/export |

### 2.2 Active JMAP working-group drafts

State strings are the datatracker states today `[V https://datatracker.ietf.org/api/v1/doc/document/?group__acronym=jmap&type=draft]`; "next step" is from the IETF 127 minutes and slides `[V]`.

| Draft | Rev, date | State and next step | Capability URI | Defines | Known implementations | Tier |
|---|---|---|---|---|---|---|
| `draft-ietf-jmap-calendars` | -34, 2026-11-15 | RFC Editor queue, blocked on jscalendarbis; focused re-WGLC of the JSCalendar 2.0 changes | `urn:ietf:params:jmap:calendars`, `urn:ietf:params:jmap:principals:availability`, `urn:ietf:params:jmap:calendars:parse` | Calendar, CalendarEvent, CalendarEventNotification, ParticipantIdentity, `Principal/getAvailability`, `CalendarEvent/parse`; errors `calendarHasEvent`, `noSupportedScheduleMethods`, `expandDurationTooLarge`, `cannotCalculateOccurrences` | Stalwart (-32), Cyrus, Fastmail internal (public JMAP calendar access not yet offered `[V fastmail.com/dev]`) | R3 |
| `draft-ietf-jmap-tasks` | -07, 2026-11-19 | WG document; rewritten this week; depends on a Task object that is leaving JSCalendar 2.0 | `urn:ietf:params:jmap:tasks`, `urn:ietf:params:jmap:tasks:parse` | TaskList, Task (JSCalendar Task plus `id`, `baseTaskId`, `taskListIds`, `sortOrder`, `useDefaultAlerts`), TaskNotification, `Task/parse` | crate-jmap (older revision) | R4; do not advertise the IETF URN yet (section 11, D4) |
| `draft-ietf-jmap-filenode` | -22, 2026-11-18 | WG document; WGLC expected with blobext | `urn:ietf:params:jmap:filenode` | FileNode `/get /changes /set /copy /query /queryChanges`; errors `nodeHasChildren`, `unsupportedEntry`; registries for node types and roles | Stalwart (-17), Fastmail (in progress), clients Bulwark, Flectar, ihasmail | **R2** |
| `draft-ietf-jmap-blobext` | -05, 2026-11-18 | WG document; contested as too complex at IETF 127 | `urn:ietf:params:jmap:blob2` (keeps `...:blob`) | `Blob/set`, `Blob/get`, `Blob/lookup`, `Blob/convert` (images, archives, compression, deltas); errors `unknownFormat`, `blobHasReference`, `conversionFailed` | Fastmail in progress | Later; R2 only if the files UI needs thumbnails or zip download from the server |
| `draft-ietf-jmap-conditional` | -03, 2026-11-15 | WG document; "just WGLC it" | `urn:ietf:params:jmap:conditional` | `ifUnchangedBy: Id[PatchObject\|null]` and `atomic: Boolean` on every `Foo/set`; errors `atomicFailure`, `cannotApplyAtomically` | Cyrus | **R2** (FileNode points to it for safe replace); cheap enough for R1 |
| `draft-ietf-jmap-object-history` | -04, 2026-11-15 | WG document; not ready; absorbed undelete | `urn:ietf:params:jmap:object-history` | `includeReplaced`, `includeDestroyed`, `historyAfter/Before/Skip` on `/get`; destroyed-object query; restore via `/set` | none stated | Later (design storage so it stays possible) |
| `draft-ietf-jmap-emailpush` | -05, 2026-11-15 | WG document; chairs to issue WGLC; milestone was 2026-10-31 | `urn:ietf:params:jmap:emailpush` | `EmailPush` and `EmailCount` push objects; `PushSubscription.emailPush` / `.emailCount` | Stalwart; Bulwark uses it | R1.x (mobile notifications without a fetch) |
| `draft-ietf-jmap-metadata` | -05, 2026-10-28 | WG document; needs more implementations | `urn:ietf:params:jmap:metadata` | `metadata` and `privateMetadata` properties keyed by namespace (IANA name or vendor domain); filter conditions; `maySetMetadata` right | Stalwart; Cyrus (unmerged); two client libraries | **R1** as the third-party extension point (section 9) |
| `draft-ietf-jmap-mail-sharing` | -02, 2026-07-29 | WG document; WGLC to be issued | `urn:ietf:params:jmap:mail:share` | `Mailbox.shareWith: Id[MailboxRights]\|null`, `MailboxRights.mayShare` (IMAP ACL "a") | Stalwart (deployed for years), Cyrus (constant present) | **R1** |
| `draft-ietf-jmap-refplus` | -02, 2026-06-21 | WG document; no second implementer; "no action" | `urn:ietf:params:jmap:refplus` | Result references inside `/set` objects and filters; JSONPath | Stalwart author only | Never for now |
| `draft-ietf-jmap-smime-sender-extensions` | -05, 2026-11-18 | WG document (alt syntax now main); milestone 2026-12-31 | `urn:ietf:params:jmap:smime-advanced` | Server-side S/MIME signing, encryption, decryption | Isode `[R]` | Later / Never |

### 2.3 Active individual drafts

| Draft | Rev, date | Status | What | Tier |
|---|---|---|---|---|
| `draft-atwood-jmap-updates` | -00, 2026-11-15 | Individual; not presented at IETF 127 (no time) | `urn:ietf:params:jmap:i18n` (`locale`, `localizations`, `language` argument); text-handling guidance (NFC, truncation); asks that all JMAP HTTP resources report RFC 9457 problem details | Later; adopt the guidance now |
| `draft-gulbrandsen-jmap-ai` | -00, 2026-11-02 | Individual; "discuss on the list" | A read-only JMAP profile for LLM agents: read-only credentials, every account `isReadOnly: true`, `accountReadOnly` on writes, minimum limits | Later. Design token scopes so a read-only token already produces this behaviour |
| `draft-coffey-jmap-undelete` | -00, 2026-10-28 | Superseded: merged into object-history-04 `[V slides]` | `DeletedItem`, `DeletedItem/restore` | Never |
| `draft-signes-jmap-tasklists` | -00, 2026-11-18 | Became `draft-ietf-jmap-tasks-07` one day later (identical apart from header `[V diff]`) | see tasks | n/a |
| `draft-melnikov-jmap-smime-sender-extensions-alt` | -07, 2026-06-24 | Folded into the WG document | n/a | n/a |
| `draft-gondwana-email-big-files` | -01, 2026-11-19 | Individual (not JMAP-specific) | `Content-External` header: attachments by verified link | Later; relevant when Files and Mail meet |
| crate-jmap drafts `draft-atwood-jmap-cid`, `-did`, `-chat` | not on the datatracker `[V datatracker search for "atwood" returns only jmap-updates, mimi, mls]` | Repository-only specifications | Content ids, account-to-DID binding (`urn:ietf:params:jmap:did`), chat | Watch `-did` because Kith uses DIDs; these URNs are **not registered** and must not be advertised under `urn:ietf:` |

### 2.4 Expired, parked or replaced (do not build on these)

| Draft | Last rev | State | Note |
|---|---|---|---|
| `draft-ietf-jmap-essential-01` | 2025-02-02 | Expired | "Essential profile"; no activity |
| `draft-ietf-jmap-portability-extensions-01` | 2024-09-21 | Expired | `urn:ietf:params:jmap:debug`, `...:backendinfo` |
| `draft-ietf-jmap-portability-guide-00` | 2024-02-20 | Replaced/expired | Migration guide |
| `draft-ietf-jmap-rest-00` | 2024-08-22 | Expired | REST mapping |
| `draft-ietf-extra-email-snooze-00` | 2024-05-02 | Expired, WG state "parked" | `urn:ietf:params:jmap:mail:snooze`, `Email.snoozed`; still the best description of snooze semantics (section 9.4) |
| `draft-gondwana-jmap-imapdata-00` | 2018 | Expired | Historical |
| `draft-baum-jmap-tasks-00`, old `draft-ietf-jmap-tasks-06` | 2021 / 2023 | Replaced | The pre-2026 Tasks design; ignore |

### 2.4a Announced work with no draft yet

From the IETF 125, 126 and 127 minutes and the WG milestone list `[V]`. None of these has a document to implement against; listed so nobody goes looking.

| Topic | Status | Relevance |
|---|---|---|
| Search extensions | No draft of any kind exists. `Email/query` text semantics stay as loosely defined as in RFC 8621 §4.4.1 | Kin defines its own search syntax above the standard filters |
| Saved searches / virtual mailboxes | Proposed at IETF 127; action item to write a draft | Would standardize "smart folders"; until then a client-side saved filter |
| JMAP mail rules (structured filters as an alternative to raw Sieve) | Proposed at IETF 127; two people took the action to write a draft; earlier attempts stalled because providers' rule systems differ | A rules UI needs either this or Sieve generation |
| JMAP server settings / user preferences | Milestone "adopt a document" dated 2026-08-31; Stalwart has a proprietary version | Where UI preferences and skins would sync; today a vendor type or Object Metadata on a well-known object |
| Cross-server calendar scheduling (iMIP replacement) | Discussion only | None for now |
| Collaborative editing, file locking | Mentioned at IETF 126; locking found little interest; atomic swap went into conditional | Files app design |
| JMAP with CBOR or compression dictionaries | Discussed at IETF 125, no decision | None; JSON stays the wire format |
| Notes | Question raised at IETF 126, no draft | Section 3.3 |

### 2.5 Adjacent documents that JMAP work depends on

| Draft | Rev, date | State | Why it matters |
|---|---|---|---|
| `draft-ietf-calext-jscalendarbis` | -23, 2026-11-19 | IETF Last Call until 2026-11-26; Task removal agreed, so another revision is coming | Data model for JMAP Calendars; version property now mandatory; media type unchanged |
| `draft-ietf-calext-jscalendar-icalendar` | -30, 2026-11-19 | IETF Last Call; will absorb `icalendar-jscalendar-extensions` and drop JSTask | iCalendar conversion (needed for iMIP and `.ics` import) |
| `draft-ietf-calext-rfc9555bis` | -03, 2026-11-19 | WG document | vCard conversion fixes; will obsolete RFC 9554 and 9555 |
| `draft-loffredo-calext-jscontact-eai` | -01, 2026-11-19 | Adoption call pending; will become JSContact 3.0 | Internationalized addresses in JSContact |
| `draft-ietf-calext-vcard4-bis` | -01, 2026-11-18 | WG document, WGLC to be issued | vCard 4.0 cleanup |
| `draft-ietf-mailmaint-oauth-public` | -08, 2026-11-19 | WG document | OAuth profile and scopes for JMAP clients (section 4.11) |
| `draft-ietf-mailmaint-pacc` | -04, 2026-10-05 | WG document | Automatic client configuration; Stalwart implements it `[V Stalwart README]` |
| `draft-ietf-mailmaint-autoconfig` | -07, 2026-11-02 | WG document | Documents the Thunderbird-style autoconfig |
| `draft-ietf-mailmaint-pdparchive` | -03, 2026-10-28 | WG document | Export/import archive; defines a minimal Note schema (section 3.3) |
| `draft-ietf-mailmaint-imap-objectid-bis` | -08, 2026-10-19 | WG document | Successor of RFC 8474; only relevant with IMAP |

### 2.6 Errata that change code

All from `https://www.rfc-editor.org/errata_search.php?rfc=N&presentation=records`, fetched today `[V]`.

| Erratum | RFC, section | Status | Effect on an implementation |
|---|---|---|---|
| 5791 | 8620 §2.1 | Verified | The example Session says `maxConcurrentRequest`; the property is **`maxConcurrentRequests`**. The example also lacks a comma. Do not copy the example. |
| 6606 | 8620 §3.3 | Reported | `urn:ietf:params:jmap:core` MUST be in `using`. Decide: reject a request without it with `unknownCapability`/`notRequest`, or tolerate. Recommendation: tolerate on input (several clients omit it `[R]`), never rely on it. |
| 6607 | 8620 §5.3 | Reported | A record created in a request may be updated or destroyed later in the same request using `#creationId` as the key in `update` / `destroy`. Implement. |
| 6605 | 8620 §5.5 | Reported | `position` in a `/query` response is undefined when `ids` is empty; clients must not use it. Return the clamped position anyway. |
| 6603 | 8620 §5.6 | Reported | `upToId` does not require immutable sort/filter; it is an optional optimisation; compare indexes in the **old** results for `removed`. If the server cannot compute it, ignore `upToId`. |
| 6604 | 8620 §5.6 | Reported | Client-side rule (affects the WASM client): if any `removed` id was not in the cache, drop all cached ids after the first gap before splicing `added`. |
| 9268 | 8620 §7.2.2 | Reported 2026-11-03 | `PushVerification.pushSubscriptionId` is an `Id`. |
| 9307 | 9404 §4.3.1 | Reported 2026-11-13 | `Blob/lookup` has no `notFound`; unknown or invisible blobs get an entry with empty arrays per type (the text says so; the example is wrong). |
| 9308 | 9404 §4.1.2, 4.2.2 | Reported 2026-11-13 | `Blob/upload` responses carry `accountId`, `created`, `notCreated` only: no state, no update/destroy maps. |
| 9055 | 9749 §5 | Reported 2026-07-31 | Do not send a StateChange for "PushSubscription" on key rotation; that type has no account and no `/changes`. |
| (unfiled) | 8621 §7.3 | `[A]` | The EmailSubmission sort list names `sentAt` but the property is `sendAt` `[V rfc8621.txt:4233,4513]`. Accept both names as sort properties. |

### 2.7 IANA registries (snapshot)

`https://www.iana.org/assignments/jmap/jmap.xml`, last updated 2025-05-02 `[V iana-jmap-registries-2025-05-02.xml]`.

- **JMAP Capabilities** (policy: Specification Required for intended use "common" or "placeholder", Expert Review otherwise): `core`, `error:` (placeholder), `mail`, `mdn`, `smimeverify`, `submission`, `vacationresponse`, `blob`, `quota`, `sieve`, `principals`, `principals:owner`, `contacts`, `calendars`, `principals:availability`, `webpush-vapid`. Not registered although in use: `websocket`, `calendars:parse`, `mail:share`, `emailpush`, `filenode`, `metadata`, `blob2`, `conditional`, `object-history`, `tasks`, `refplus`, `contacts:parse` (the last is advertised by Stalwart and attributed to RFC 9610, which defines no parse method `[V rfc9610.txt has no "parse"; https://stalw.art/docs/http/jmap/capabilities/]`).
- **JMAP Error Codes** (Expert Review): the 31 codes of RFC 8620, the 12 of RFC 8621, plus `mdnAlreadySent`, `unknownDataType`, `invalidSieve`, `sieveIsActive`, `addressBookHasContents`, `calendarHasEvent`, `noSupportedScheduleMethods`, `cannotCalculateOccurrences`. `serverPartialFail` is the only one marked "limited".
- **JMAP Data Types** (Specification Required; columns "can reference blobs", "can use for state change"): Core, PushSubscription, Mailbox, Thread, Email, EmailDelivery, SearchSnippet, Identity, EmailSubmission, VacationResponse, MDN, Quota, SieveScript, Principal, ShareNotification, AddressBook, ContactCard, Calendar, CalendarEvent, CalendarEventNotification, ParticipantIdentity.
- **IMAP and JMAP Keywords** (updated 2026-06-01) `[V iana-imap-jmap-keywords-2026-06-01.xml]`: `$MDNSent`, `$Forwarded`, `$SubmitPending`, `$Submitted`, `$Junk`, `$NotJunk`, `$Phishing`, `$Important`, `$draft`, `$seen`, `$flagged`, `$answered` (the last four are JMAP-only names for the IMAP system flags), `$recent` (reserved), and the 17 from RFC 9979. `$maskedemail` and `$new` are "limited use"; all others "common".
- **IMAP Mailbox Name Attributes** (updated 2026-06-01) usable as JMAP roles when lower-cased: `all`, `archive`, `drafts`, `flagged`, `important`, `inbox` (JMAP only), `junk`, `memos`, `scheduled`, `sent`, `snoozed`, `subscribed`, `trash`. The registry marks `HasChildren`, `HasNoChildren`, `Marked`, `NoInferiors`, `NonExistent`, `Noselect`, `Remote`, `Unmarked` as not used by JMAP `[V iana-imap-mailbox-name-attributes-2026-06-01.xml]`.

## 3. Which standard carries each app

| App (owner's order) | Standard to implement | Maturity | Data format | Sharing model | Notes |
|---|---|---|---|---|---|
| Mail | RFC 8620 + RFC 8621 (+ 8887, 9404, 9425, 9749, 9979) | Stable since 2019 | RFC 5322 message exposed as `Email` | `draft-ietf-jmap-mail-sharing-02` adds `shareWith` to Mailbox; `Mailbox.myRights` and `isSubscribed` are already in RFC 8621 | Filters: RFC 9661 Sieve |
| Files, folders, sharing | `draft-ietf-jmap-filenode-22` (+ RFC 9404 blobs; conditional-03 for atomic replace; metadata-05 for xattrs) | Draft, close to WGLC; one production server (Stalwart) on an older revision | Blob per file; `FileNode` inode-like records | `shareWith: Id[FileNodeRights]` on directories only, inherited down the tree, union semantics, "discoverable" rule `[V draft-ietf-jmap-filenode-22.txt:474-577,1629-1750]` | Rights: `mayRead`, `mayAddChildren`, `mayRename`, `mayDelete`, `mayModifyContent`, `mayShare`. No public-link sharing in the draft: that is ours to design |
| Calendar | `draft-ietf-jmap-calendars-34` + `draft-ietf-calext-jscalendarbis-23` | Approved, blocked in the RFC Editor queue on JSCalendar 2.0 | JSCalendar 2.0 Event | `shareWith: Id[CalendarRights]` with `mayReadFreeBusy`, `mayReadItems`, `mayWriteAll`, `mayWriteOwn`, `mayUpdatePrivate`, `mayRSVP`, `mayShare`, `mayDelete` `[V draft-ietf-jmap-calendars-34.txt:750-1020]` | Scheduling (iTIP/iMIP) is built in |
| Tasks | `draft-ietf-jmap-tasks-07` | Brand-new rewrite; object model in flux | JSCalendar Task (being re-homed) | Per TaskList, same shape as calendars | No scheduling, no availability |
| Contacts | RFC 9610 + RFC 9553 / RFC 9982 | Stable | JSContact Card | `shareWith: Id[AddressBookRights]` with `mayRead`, `mayWrite`, `mayShare`, `mayDelete` `[V rfc9610.txt:160-296]` | The server must refuse to grant a right the sharer does not hold |
| Notes | **No standard** | n/a | n/a | n/a | See 3.3 |
| Identity, groups, share targets | RFC 9670 `Principal` | Stable | n/a | n/a | Map Kith identities to Principal objects (3.2) |

### 3.1 The RFC 9670 sharing framework in one table `[V rfc9670.txt]`

| Element | Definition |
|---|---|
| `Principal` | `id`, `type` (`individual`, `group`, `resource`, `location`, `other`), `name`, `description`, `email`, `timeZone`, `capabilities: String[Object]` (server-set; per-capability data such as `accountId` and `mayShareWith`), `accounts: Id[Account]\|null` |
| Methods | `Principal/get`, `/changes`, `/set`, `/query`, `/queryChanges` (filters `accountIds`, `email`, `name`, `text`, `type`, `timeZone`). A directory-backed server may always answer `cannotCalculateChanges`. `Principal/set`: reject anything not allowed with `forbidden`; SHOULD let users update their own `name`, `description`, `timeZone` |
| `ShareNotification` | `id`, `created`, `changedBy {name, email, principalId}`, `objectType`, `objectAccountId`, `objectId`, `oldRights`, `newRights`, `name`. Server-created only; `/set` supports destroy only (create/update rejected with `forbidden`); `/query` filters `after`, `before`, `objectType`, `objectAccountId`; sort `created` |
| Account capability `urn:ietf:params:jmap:principals` | `{ currentUserPrincipalId: Id\|null }` |
| Account capability `urn:ietf:params:jmap:principals:owner` | `{ accountIdForPrincipal: Id, principalId: Id }`; only ever an account capability, never a session capability |
| Shareable types must define | `isSubscribed: Boolean`, `myRights: String[Boolean]`, `shareWith: Id[String[Boolean]]\|null`; the owner is never in `shareWith` |
| Session rule (this is the "updates 8620" part) | The Session MUST list only accounts that belong to the user or in which the user is subscribed to at least one record. StateChange MUST NOT be sent for accounts with no subscribed record |

### 3.2 Mapping to Kith `[A]`

- One Kith identity (`did:kith:...`) maps to one `Principal` (`type: individual`); Kith groups map to `type: group`; rooms/resources to `resource`/`location`. Principal ids must be JMAP `Id`s (1-255 chars from `A-Za-z0-9_-`), so a DID cannot be used verbatim (colons); store a mapping and expose the DID in a vendor Principal capability object.
- `shareWith` writes become Cedar policy writes in Kith; `myRights` reads are Cedar evaluations. The JMAP rights names are fixed by each data type's spec, so define one Cedar action per JMAP right (for example `Mailbox::mayReadItems`).
- Delegation ("act as another user") appears in JMAP as extra accounts in the Session with `isPersonal: false`, not as a new mechanism.

### 3.3 Notes: what implementers do

| Implementer | Approach | Evidence |
|---|---|---|
| Cyrus IMAP (and so Fastmail) | Vendor capability `https://cyrusimap.org/ns/jmap/notes`; methods `Note/get`, `Note/set`, `Note/changes`; properties `id`, `title`, `body`, `isHTML`, `isFlagged`, `lastSaved`; each note is stored as an RFC 5322 message carrying `X-Uniform-Type-Identifier: com.apple.mail-note` in a mailbox with special-use `\XNotes`, which keeps Apple Notes over IMAP working | `[V https://raw.githubusercontent.com/cyrusimap/cyrus-imapd/master/imap/jmap_notes.c lines 34-66, 186-189, 235-310; jmap_api.h line 49]` |
| Fastmail | "We implement JMAP Notes"; also suggested that files in a private area are a generic answer | `[V IETF 126 minutes]` |
| Stalwart | No Note type: `crates/jmap/src` has addressbook, calendar, contact, email, file, identity, mailbox, principal, push, quota, sieve, submission, thread, vacation and no notes module | `[V https://github.com/stalwartlabs/stalwart/tree/main/crates/jmap/src]` |
| Nextcloud Notes (non-JMAP) | Plain text files in file storage; the pain point named at IETF 126 is wanting app-private storage that does not show up as a user folder | `[V IETF 126 minutes]` |
| RFC 9979 `$memo` / `$hasmemo` / `Memos` role | Per-message annotations stored as messages in the same thread, not free-standing notes | `[V rfc9979.txt §5, §8.3]` |
| PDPArchive draft | Minimal Note schema: `@type: "Note"`, `uid`, `created`, `updated`, `title`, `body`, `contentType` (`text/plain`, `text/html`, `text/markdown`), `links` (attachments by `blobId`) | `[V draft-ietf-mailmaint-pdparchive-03.txt:3123-3232]` |

Recommendation and alternative are in section 11, D3.

### 3.4 How to design a vendor extension correctly

Rules that come from RFC 8620 `[V rfc8620.txt:455-475, 573-580, 4276-4442, 4444-4498]`:

1. **Capability identifier.** A vendor capability MUST be a URL whose domain the vendor owns, and SHOULD resolve to documentation. `urn:ietf:params:jmap:<suffix>` is the IANA sub-namespace: use it only for registered capabilities or for WG documents you deliberately track. Real-world practice: Fastmail `https://www.fastmail.com/dev/maskedemail` `[V fastmail.com/dev]`; Cyrus `https://cyrusimap.org/ns/jmap/{core,mail,contacts,calendars,notes,backup,quota,sieve,performance,debug,usercounters,jscalendarbis}` `[V jmap_api.h:41-52]`; Stalwart `urn:stalwart:jmap` `[V stalw.art capabilities page]`, which is a URN and so does not follow the rule. For Kin: `https://<a domain the project owns>/ns/jmap/<name>`, one capability per feature, each URL serving its own specification page. Placeholder used below: `https://kin.example/ns/jmap/...`.
2. **Opt-in.** The client must list the capability in `using`. For a request that does not list it the server must behave as if the extension did not exist: no extra properties in responses, extra arguments rejected as `invalidArguments`, vendor types unknown. Build this into the dispatcher as a per-request capability set that property serializers and argument parsers consult.
3. **Where capability data goes.** Server-wide limits in `capabilities[uri]`; per-account permissions and limits in `accounts[id].accountCapabilities[uri]`. An account lists the capability if and only if the user may use its methods there.
4. **Data type names.** A type name shows up in `StateChange.changed[accountId]`, `PushSubscription.types`, the event-source `types` parameter, `WebSocketPushEnable.dataTypes`, `Blob/lookup.typeNames`, `Quota.types`, `ShareNotification.objectType`. The IANA Data Types registry is Specification Required; private names are allowed and clients must ignore names they do not know `[V rfc9404.txt capability text]`. There is no vendor prefix convention. Cyrus uses a bare `Note`. `[A]` Pick names unlikely to collide with a future IETF type, or mirror the shape of the emerging IETF type on purpose so that a later switch is a capability rename.
5. **Method names** follow `Type/verb`; use the six standard verbs with standard semantics wherever possible so generic client code works.
6. **Errors.** New method-level or SetError types can be registered (Expert Review, lightweight). Unknown method-level error types are treated by clients as `serverFail` `[V rfc8620.txt:1216-1218]`, so prefer existing codes plus extra properties on the error object.
7. **Extending existing types.** Add properties only under the capability. Prefer names and shapes that already exist in a draft or in Cyrus (`deliveredTo`, `snoozed`) over inventing new ones.
8. **Keywords.** The IMAP and JMAP Keywords registry accepts vendor-specific "limited use" registrations by Expert Review; no prefix is mandated `[V rfc5788.txt §3]`. Keywords are lower-cased on output in JMAP.
9. **Registering.** A "limited" capability registration needs no published specification; the expert only checks for collisions. If Kin's extensions prove useful, register them or bring them to the JMAP list (`jmap@ietf.org`).
10. **Prefer the IETF-track escape hatch for third-party data:** JMAP Object Metadata lets anyone attach namespaced JSON to existing objects without a new capability per vendor (section 9.9).

## 4. RFC 8620 implementation checklist

Line references are to `rfc8620.txt` `[V]` unless stated otherwise. Checkboxes are requirements; "trap" marks things that are easy to get wrong.

### 4.1 Data types and encoding (lines 200-366)

- [ ] `Id`: string of 1-255 octets from `A-Za-z0-9`, `-`, `_`. Server-assigned, immutable, unique per type per account. Defensive allocation: no leading dash or digit, not digits-only, no ids differing only by ASCII case, never the sequence `NIL`. The RFC's own suggestion is to prefix every id with one letter (287-318). `[A]` Use a lower-case base32 body behind a one-letter type prefix (`m` mailbox, `e` email, `t` thread, `b` blob ...); this satisfies every rule at once.
- [ ] `Int`: -2^53+1 to 2^53-1. `UnsignedInt`: 0 to 2^53-1 (320-327). Reject out-of-range numbers with `invalidArguments`.
- [ ] `Date`: RFC 3339 `date-time`, upper-case `T` and `Z`, fractional seconds omitted when zero. `UTCDate`: same with offset `Z` (343-353).
- [ ] All request and response bodies are I-JSON (RFC 7493): UTF-8, no duplicate member names (355-366). Trap: `serde_json` accepts duplicate keys silently; add a duplicate-key check or a custom visitor for the top-level and arguments objects.
- [ ] Type notation: `A[B]` is a JSON object with keys of type A and values of type B; `A[]` an array; `A|B` a union; property attributes `server-set`, `immutable`, `default` (229-270).

### 4.2 Accounts (375-423)

- [ ] An account is a collection of data, not a user. One credential may see many accounts (own, shared, group).
- [ ] If the server ever has to break id or state guarantees for an account, it MUST present this as the account being deleted and re-created under a new account id (404-411). Keep an "account epoch" so this is possible.

### 4.3 Session resource (477-721)

`GET` (authenticated) on the session URL returns:

| Property | Type | Rules |
|---|---|---|
| `capabilities` | `String[Object]` | Keys are capability URIs. MUST contain `urn:ietf:params:jmap:core`. Clients ignore unknown properties |
| `accounts` | `Id[Account]` | Per RFC 9670: only own accounts and accounts with a subscribed record |
| `primaryAccounts` | `String[Id]` | Capability URI to default account id; an entry MAY be missing; `core` SHOULD NOT appear |
| `username` | `String` | Or the empty string |
| `apiUrl` | `String` | Absolute URL for API POSTs |
| `downloadUrl` | `String` | RFC 6570 level 1 template; MUST contain `{accountId}`, `{blobId}`, `{type}`, `{name}`; put `{type}` in the query string |
| `uploadUrl` | `String` | Template; MUST contain `{accountId}` |
| `eventSourceUrl` | `String` | Template; MUST contain `{types}`, `{closeafter}`, `{ping}` |
| `state` | `String` | Changes whenever any other Session property changes; echoed as `sessionState` in every API response |

`Account`: `name: String`, `isPersonal: Boolean`, `isReadOnly: Boolean`, `accountCapabilities: String[Object]`.

Core capability object (511-571), all `UnsignedInt` except the last:

| Field | Suggested minimum | Enforced where |
|---|---|---|
| `maxSizeUpload` | 50,000,000 | Upload endpoint (HTTP 413) |
| `maxConcurrentUpload` | 4 | Upload endpoint |
| `maxSizeRequest` | 10,000,000 | API endpoint, request-level `limit` error |
| `maxConcurrentRequests` | 4 | API endpoint and WebSocket combined (RFC 8887 §4.3.2), request-level `limit` error |
| `maxCallsInRequest` | 16 | Request-level `limit` error |
| `maxObjectsInGet` | 500 | Method error `requestTooLarge` |
| `maxObjectsInSet` | 500 | Combined create + update + destroy count; method error `requestTooLarge` |
| `collationAlgorithms` | `String[]` | RFC 4790 registry ids, for example `i;ascii-numeric`, `i;ascii-casemap`, `i;unicode-casemap` |

- [ ] Response header `Cache-Control: no-cache, no-store, must-revalidate` on the Session (716-721).
- [ ] Trap: the property is `maxConcurrentRequests` (plural); the RFC's example is wrong (erratum 5791).
- [ ] Trap behind a reverse proxy or in Docker: all four URLs are absolute, so the server needs a configured public base URL (section 10).

### 4.4 Service discovery (818-835, 4065-4081)

- [ ] DNS: `_jmap._tcp.<domain>` SRV giving host and port (normally 443); the session is then `https://<host>[:<port>]/.well-known/jmap`, following redirects.
- [ ] `/.well-known/jmap` on the mail domain itself SHOULD resolve or redirect to the session; if it cannot, it MUST NOT be attacker-controllable.
- [ ] For custom domains ("point your DNS at us"): the setup check should verify the SRV record and that `https://<customer-domain>/.well-known/jmap` or the SRV target answers. `[A]`
- [ ] Emerging third discovery path, PACC (`draft-ietf-mailmaint-pacc-04`, WG document; Stalwart implements it): the client fetches `https://ua-auto-config.{domain}/.well-known/user-agent-configuration.json` (TLS 1.3 required), which contains among others `"jmap": {"url": "https://.../session"}`, and checks it against a digest published in a TXT record at `_ua-auto-config.{domain}` (which may be a CNAME into the provider's zone) `[V draft-ietf-mailmaint-pacc-04.txt:285-350,748-780,920-935,1126-1160]`. For hosted custom domains this means two more optional DNS records in the setup check: a CNAME for `ua-auto-config` and a CNAME for `_ua-auto-config`.
- [ ] Clients in the wild probe `/.well-known/jmap`, `/jmap/session` and `/jmap` without credentials (Bulwark does `[V https://bulwarkmail.org/docs/getting-started/configuration/stalwart-setup]`); answer 401 with `WWW-Authenticate` on all session paths.

### 4.5 Request and response envelopes (847-1047)

- [ ] `POST apiUrl`, `Content-Type: application/json`, body one `Request`: `using: String[]`, `methodCalls: Invocation[]`, `createdIds: Id[Id]` (optional). Unknown top-level properties are ignored (940-943).
- [ ] `Invocation` = `[name: String, arguments: String[*], methodCallId: String]`.
- [ ] `Response`: `methodResponses: Invocation[]`, `createdIds` (only if the request had it; must contain the passed-in entries plus new ones), `sessionState: String`.
- [ ] Method calls are processed sequentially in order; responses are appended in processing order; one call may emit several responses, all with the caller's call id (865-880, 903-906).
- [ ] Calls from different concurrent requests may interleave: no cross-method isolation is promised inside a request (1533-1538).
- [ ] An omitted argument takes its declared default; otherwise `null` where the type allows it (1037-1047).
- [ ] `Core/echo` returns its arguments unchanged (1540-1560).
- [ ] User-visible strings: pick language from `Accept-Language`, set `Content-Language` (1493-1523).

### 4.6 Errors

**Request level** (HTTP error plus RFC 7807 problem details body; RFC 7807 is now RFC 9457) (1079-1135):

| `type` | When | Extra |
|---|---|---|
| `urn:ietf:params:jmap:error:unknownCapability` | `using` names a capability the server does not support | n/a |
| `urn:ietf:params:jmap:error:notJSON` | Content type is not `application/json`, or body is not I-JSON | n/a |
| `urn:ietf:params:jmap:error:notRequest` | Valid JSON that does not match the `Request` type | n/a |
| `urn:ietf:params:jmap:error:limit` | `maxSizeRequest`, `maxCallsInRequest` or `maxConcurrentRequests` exceeded | MUST carry `limit: "<name of the limit>"` |

The RFC's examples use status 400; it mandates no specific codes. `limit` is defined in the text but is not in the IANA error registry `[V registry XML]`. Over WebSocket the same object is sent with `@type: "RequestError"` and `requestId` (RFC 8887 §4.3.4).

**Method level** (`["error", {"type": ...}, callId]`; never an HTTP error; no state change unless `serverPartialFail`; later calls still run) (1137-1218):

| `type` | When |
|---|---|
| `serverUnavailable` | Temporary internal resource problem; retry later |
| `serverFail` | Unexpected error; no changes made; SHOULD carry `description` |
| `serverPartialFail` | Some changes happened; client must resync. Avoid |
| `unknownMethod` | Method name not recognised (including a method whose capability is not in `using`) |
| `invalidArguments` | Wrong type, invalid value, missing required argument, both `foo` and `#foo` present; MAY carry `description` |
| `invalidResultReference` | A `#`-argument failed to resolve |
| `forbidden` | ACL or policy violation |
| `accountNotFound` | Unknown `accountId` (also for accounts that exist but the caller cannot see; the test suite checks this `[V JMAP-TestSuite README]`) |
| `accountNotSupportedByMethod` | Account exists but lacks this type or method |
| `accountReadOnly` | State-changing method on a read-only account |
| `requestTooLarge` | `/get` ids or `/set` operations over the limit |
| `cannotCalculateChanges` | `/changes`, `/queryChanges` |
| `stateMismatch` | `/set`, `/copy`, `Email/import` when `ifInState` (or `ifFromInState`) fails |
| `fromAccountNotFound`, `fromAccountNotSupportedByMethod` | `/copy`, `Blob/copy` (first only) |
| `anchorNotFound`, `unsupportedSort`, `unsupportedFilter` | `/query` |
| `tooManyChanges` | `/queryChanges` |

Unknown error types must be treated by clients as `serverFail`.

**SetError** (`type: String`, `description: String|null`) (2084-2164):

| `type` | Applies to | Extra properties |
|---|---|---|
| `forbidden` | create, update, destroy | n/a |
| `overQuota` | create, update | n/a |
| `tooLarge` | create, update | n/a |
| `rateLimit` | create | n/a |
| `notFound` | update, destroy | n/a |
| `invalidPatch` | update | n/a |
| `willDestroy` | update | Optional behaviour: server may skip an update of something destroyed in the same call |
| `invalidProperties` | create, update | SHOULD carry `properties: String[]` listing all bad properties. Also used for dangling foreign keys and for changed server-set properties |
| `singleton` | create, destroy | n/a |
| `alreadyExists` | `/copy` (and by reference elsewhere) | MUST carry `existingId: Id` |

A more specific error defined by a method MUST be used in place of `invalidProperties` when its condition holds (2154-2157).

### 4.7 Result references (1220-1491)

- [ ] An argument named `#foo` holds `ResultReference {resultOf: String, name: String, path: String}`.
- [ ] Resolution: find the **first** response in this request whose call id equals `resultOf`; its name must equal `name`; evaluate `path` against its arguments object.
- [ ] `path` is JSON Pointer (RFC 6901) **plus one extension**: when the current value is an array, a reference token that is exactly `*` maps the rest of the pointer over every element and concatenates; if an element's result is itself an array it is flattened one level into the output (1278-1298). Examples: `/ids`, `/list/*/threadId`, `/list/*/emailIds`.
- [ ] Any failure rejects the whole method with `invalidResultReference`; `foo` and `#foo` together give `invalidArguments`.
- [ ] Trap: RFC 6901 escaping (`~0`, `~1`) still applies; numeric tokens index arrays; `-` is not meaningful for reads.
- [ ] Trap: result references and creation-id references (`"#abc"` as a string value) are unrelated mechanisms that share a prefix (1487-1491).
- [ ] Because a method can emit several responses (for example `Foo/copy` then the implicit `Foo/set`), "first response with that call id" matters.

### 4.8 Standard methods

**`Foo/get`** (1587-1665)

- [ ] Arguments: `accountId: Id`, `ids: Id[]|null`, `properties: String[]|null`.
- [ ] `ids: null` means all records, only for types that allow it and only when the count is within `maxObjectsInGet`.
- [ ] `id` is always returned. Unknown property name gives `invalidArguments`.
- [ ] Response: `accountId`, `state`, `list`, `notFound`. Order of `list` is free. A duplicated id appears once. `notFound` is `[]` when `ids` was null or empty.
- [ ] `state` covers all records of the type in the account, not just those returned; it MUST change when data changes and SHOULD stay the same otherwise.
- [ ] Error: `requestTooLarge`.

**`Foo/changes`** (1667-1838)

- [ ] Arguments: `accountId`, `sinceState: String`, `maxChanges: UnsignedInt|null` (if given must be > 0, otherwise `invalidArguments`).
- [ ] Response: `accountId`, `oldState`, `newState`, `hasMoreChanges`, `created`, `updated`, `destroyed`.
- [ ] Coalescing: created then updated: report in `created` only (MAY also be in `updated`); updated then destroyed: `destroyed` only; created then destroyed: omit entirely (MAY appear in `destroyed`, or in both).
- [ ] Total ids across the three arrays must not exceed `maxChanges`; when there are more, return an intermediate `newState` with `hasMoreChanges: true`; if no intermediate state can be produced, return `cannotCalculateChanges`.
- [ ] Across intermediate states never report "created" after "updated"/"destroyed" for the same id, and never "destroyed" before "created"/"updated".
- [ ] Servers SHOULD be able to answer from any state handed out in the last 30 days.
- [ ] Trap: `newState` after the last page must equal what `Foo/get` returns now; if the data moved during paging, the final page reports `hasMoreChanges: true` again.

**`Foo/set`** (1855-2174)

- [ ] Arguments: `accountId`, `ifInState: String|null`, `create: Id[Foo]|null`, `update: Id[PatchObject]|null`, `destroy: Id[]|null`.
- [ ] `ifInState` mismatch aborts the whole method with `stateMismatch`.
- [ ] `PatchObject`: keys are JSON Pointers with an implicit leading `/`. Rules, each violation gives SetError `invalidPatch`: no pointer may step into an array; every path segment except the last must already exist; no key may be a prefix of another key. Value `null` means reset to default or remove (no-op if absent). A whole object is a valid patch.
- [ ] Server-set properties may be sent in create/update only if equal to the current value; otherwise `invalidProperties`.
- [ ] Each create/update/destroy is atomic individually; the method is not atomic as a whole. A failure goes into `notCreated` / `notUpdated` / `notDestroyed` and processing continues.
- [ ] The final state must be valid; the server may reorder operations and pass through invalid intermediate states (example: swapping two unique names in one call).
- [ ] Unknown id in update/destroy gives SetError `notFound`.
- [ ] Creation ids: one map for the whole request, not per type; `"#<creationId>"` may be used wherever an id of a record created earlier in the request is expected, including as a key in `update`/`destroy` (erratum 6607); reuse of a creation id maps to the most recent creation; creates in one call must be ordered so that references resolve.
- [ ] Response: `accountId`, `oldState: String|null`, `newState`, `created: Id[Foo]|null` (only properties the client did not send: server-set and defaulted ones), `updated: Id[Foo|null]|null` (only properties that changed beyond what was asked), `destroyed: Id[]|null`, `notCreated`, `notUpdated`, `notDestroyed` (each `Id[SetError]|null`).
- [ ] Errors: `requestTooLarge`, `stateMismatch`.
- [ ] Trap: `created`, `updated` and friends are `null`, not `{}`, when empty (the test suite caught Cyrus on this for `Email/import` `[V JMAP-TestSuite ROADMAP.md]`).

**`Foo/copy`** (2191-2337)

- [ ] Arguments: `fromAccountId`, `ifFromInState`, `accountId` (MUST differ from `fromAccountId`), `ifInState`, `create: Id[Foo]` (each object MUST have `id` = source id; other properties override), `onSuccessDestroyOriginal: Boolean` (default false), `destroyFromIfInState`.
- [ ] Response: `fromAccountId`, `accountId`, `oldState`, `newState`, `created`, `notCreated`.
- [ ] With `onSuccessDestroyOriginal`, after emitting the copy response the server makes one implicit `Foo/set` (destroy of the successfully copied originals, `ifInState` = `destroyFromIfInState`) and appends that response with the same call id. Copy and destroy are not atomic together.
- [ ] SetError `alreadyExists` with `existingId`. Method errors: `fromAccountNotFound`, `fromAccountNotSupportedByMethod`, `stateMismatch`.

**`Foo/query`** (2339-2629)

- [ ] Arguments: `accountId`; `filter: FilterOperator|FilterCondition|null`; `sort: Comparator[]|null`; `position: Int` (default 0); `anchor: Id|null`; `anchorOffset: Int` (default 0); `limit: UnsignedInt|null`; `calculateTotal: Boolean` (default false).
- [ ] `FilterOperator {operator: "AND"|"OR"|"NOT", conditions: [...]}`. `NOT` means none of the conditions match. A `FilterCondition` MUST NOT have a property called `operator`.
- [ ] `Comparator {property: String, isAscending: Boolean = true, collation: String}`; extra properties are allowed per type (Email uses `keyword`). Ties after all comparators: order is server-defined but MUST be stable between calls. Default collation must be Unicode-aware and SHOULD be case-insensitive. Non-strings: false before true, lower number first, earlier date first.
- [ ] `position` negative: add to the total, clamp at 0. Position at or beyond the total: empty `ids`, not an error.
- [ ] `anchor` given: ignore `position`; find the anchor in the filtered, sorted list, add `anchorOffset`, clamp at 0; not found gives `anchorNotFound`. No anchor: ignore `anchorOffset`.
- [ ] `limit`: negative gives `invalidArguments`; the server may clamp to its own maximum (also when null) and then returns the applied `limit` in the response.
- [ ] Response: `accountId`, `queryState`, `canCalculateChanges`, `position`, `ids`, `total` (present only when `calculateTotal` is true), `limit` (only when the server set or changed it).
- [ ] `queryState` MUST change when the matching ids or their order change; MAY change more often; need not change when unrelated properties change.
- [ ] Errors: `anchorNotFound`, `unsupportedSort`, `unsupportedFilter`.

**`Foo/queryChanges`** (2639-2818)

- [ ] Arguments: `accountId`, `filter`, `sort`, `sinceQueryState`, `maxChanges: UnsignedInt|null`, `upToId: Id|null`, `calculateTotal`.
- [ ] Response: `accountId`, `oldQueryState`, `newQueryState`, `total` (only if requested), `removed: Id[]`, `added: AddedItem[]` with `AddedItem {id: Id, index: UnsignedInt}`, sorted by ascending index.
- [ ] `removed` holds every id that was in the old results and is not in the new, plus (when filter or sort use a mutable property) every id whose position may have changed; those reappear in `added` with their new index. The server may over-report removals.
- [ ] `upToId`: omit changes after the client's last cached id when the server can compute that; otherwise ignore it (erratum 6603).
- [ ] Errors: `tooManyChanges` (more than `maxChanges` entries in `removed` + `added`), `cannotCalculateChanges`.
- [ ] Client algorithm (for the WASM client): splice out `removed`; if any removed id was not cached, invalidate everything after the first gap (erratum 6604); splice in `added` in order; truncate or extend to `total`.

### 4.9 Binary data (3229-3453)

- [ ] A `blobId` names immutable octets only; file name and media type live in the referencing object.
- [ ] Any blob in an account can be referenced by any object in that account. The server may hand back a different blobId for the same bytes when an object is created/updated, and must then report the changed property.
- [ ] Unreferenced blobs: SHOULD count against a separate quota (per user in shared accounts) of at least one maximum-size object; on over-quota upload delete oldest unreferenced first; otherwise keep at least 1 hour; re-upload may return the same id and SHOULD reset expiry; never delete a blob during the method call that removed its last reference.
- [ ] Unreferenced blobs MUST be visible only to their uploader, even in shared accounts.
- [ ] Upload: authenticated `POST` to the expanded `uploadUrl`; success returns JSON `{accountId, blobId, type, size}` where `type` echoes the request `Content-Type`. Identical content may return an existing id. HTTP errors SHOULD carry problem details. Useful statuses per the jmap.io guide: 400, 401 (with `WWW-Authenticate`), 413, 415, 429 `[V jmapio-server-implementation-guide.txt]`.
- [ ] Download: authenticated `GET` on the expanded `downloadUrl`; set `Content-Type` from `{type}`; if `Content-Disposition` is sent its filename MUST be `{name}`; recommended `Cache-Control: private, immutable, max-age=31536000`.
- [ ] `Blob/copy`: arguments `fromAccountId`, `accountId`, `blobIds: Id[]`; response `fromAccountId`, `accountId`, `copied: Id[Id]|null`, `notCopied: Id[SetError]|null` (create errors plus `notFound`); method error `fromAccountNotFound`.
- [ ] `[A]` Security for the web client: serve downloads from a separate origin (or with `Content-Security-Policy: sandbox` and `X-Content-Type-Options: nosniff`), because `{type}` is caller-controlled and RFC 8621 §9.2 warns about same-origin blob downloads enabling service-worker persistence.

### 4.10 Push (3455-4028)

**StateChange**: `{"@type": "StateChange", "changed": Id[TypeState]}` where `TypeState` maps type name to the current `Foo/get` state. Changes may be coalesced; pushes may be lost; clients resync with `/changes`.

**PushSubscription** properties (3591-3672):

| Property | Type | Rules |
|---|---|---|
| `id` | `Id` | immutable, server-set |
| `deviceClientId` | `String` | immutable; client-chosen; no raw device id |
| `url` | `String` | immutable; MUST start with `https://` |
| `keys` | `{p256dh: String, auth: String}\|null` | immutable; URL-safe base64; when present every push MUST be encrypted per RFC 8291 |
| `verificationCode` | `String\|null` | null/omitted on create |
| `expires` | `UTCDate\|null` | server may set or shorten |
| `types` | `String[]\|null` | null means all types |

- [ ] `PushSubscription/get`: no `accountId`, no `state`; `ids` may be null; returns only subscriptions created with the same credentials; `url` and `keys` are never returned (explicit request for them gives method error `forbidden`).
- [ ] `PushSubscription/set`: no `accountId`, no `ifInState`, no `oldState`/`newState`.
- [ ] Verification flow: on create, immediately POST `{"@type": "PushVerification", "pushSubscriptionId": Id, "verificationCode": String}` to `url`; send nothing else until the client writes the code back with `PushSubscription/set` update; a wrong code gives SetError `invalidProperties`. The code needs enough entropy to defeat guessing. Do not retry a rejected verification (RFC 9749 §6).
- [ ] Each push POST: `Content-Type: application/json` (before encryption), mandatory `TTL` header, optional `Urgency` and `Topic` (RFC 8030 §5). On HTTP 429 reduce the push rate.
- [ ] Expiry: tie the subscription to the credentials (to the refresh token under OAuth) and destroy it when they are revoked; for non-expiring credentials set an expiry; the maximum allowed lifetime MUST be at least 48 hours and SHOULD be at least 7 days; extending `expires` needs no re-verification.
- [ ] On destroy, erase URL and keys from storage.
- [ ] Limits (security considerations, 4135-4177): cap subscriptions per user and their creation rate; resolve the URL and refuse non-public addresses (SSRF).
- [ ] With RFC 9749: sign every push (including the verification) with a VAPID JWT (RFC 8292) using the key that was advertised as `applicationServerKey` when the subscription was created; on key rotation change the session state; destroy subscriptions on the old key after an optional grace period.

**Event source** (3949-4028): authenticated `GET` on the expanded `eventSourceUrl`, `text/event-stream`.

- [ ] `types`: comma-separated type names or `*`.
- [ ] `closeafter`: `state` (end the response after one state event) or `no`.
- [ ] `ping`: seconds; when non-zero send an event named `ping` with data `{"interval": <seconds actually used>}` whenever that long passes without an event; `0` disables. The server may clamp, but its minimum must not exceed 30 and its maximum must not be below 300. Ping events do not set an event id.
- [ ] Event name `state`, data = StateChange. SHOULD set an event `id` that encodes the whole visible state, and on reconnect use `Last-Event-ID` to replay missed changes at once.

### 4.11 Authentication expectations

- [ ] Every HTTP request is authenticated; how credentials are obtained is out of scope of RFC 8620 (485-486, 427-429).
- [ ] Basic authentication is NOT RECOMMENDED; if offered, use per-client app passwords (4051-4063).
- [ ] What clients actually send in 2026: `Authorization: Bearer <token>` (Fastmail API tokens and OAuth access tokens `[V fastmail.com/dev]`; aerc `jmap+oauthbearer://` `[V aerc-jmap(5)]`), and Basic with username and password (aerc `jmap://`, the JMAP-TestSuite adapters, Bulwark's connection test `[V]`; Ltt.rs `[R]`).
- [ ] The emerging interoperable flow (`draft-ietf-mailmaint-oauth-public-08` `[V]`): RFC 9728 protected-resource metadata on the JMAP endpoint, advertised via `WWW-Authenticate: ... resource_metadata="..."` on 401; RFC 8414 authorization-server metadata with `registration_endpoint`, `authorization_endpoint`, `token_endpoint`, `scopes_supported`, `response_types_supported` including `code`, `grant_types_supported` including `authorization_code` and `refresh_token`, `token_endpoint_auth_methods_supported` including `none`, `code_challenge_methods_supported` including `S256`, `authorization_response_iss_parameter_supported: true`; RFC 7591 dynamic client registration; authorization code + PKCE; RFC 9207 `iss`; RFC 8707 resource indicators recommended; refresh-token rotation; scopes `urn:ietf:params:oauth:scope:mail`, `...:contacts`, `...:calendars`. The draft maps each JMAP capability to the scopes that unlock it (for example `core`, `blob`, `quota`, `principals`, `websocket`, `webpush-vapid` are unlocked by any of the three). It is for native clients only; browser clients are explicitly excluded.
- [ ] Fastmail additionally uses the JMAP capability URIs themselves as OAuth scope names (`urn:ietf:params:jmap:core`, `...:mail`, `...:submission`, `...:vacationresponse`, `...:contacts`, `https://www.fastmail.com/dev/maskedemail`), accepts OAuth Client ID Metadata Documents in place of dynamic registration, and enables CORS on the API `[V fastmail.com/dev]`.
- [ ] A token whose scopes do not cover a capability should yield a Session without that capability (Stalwart does this `[V stalw.art capabilities page]`).
- [ ] WebSocket: credentials are presented on the HTTP request that opens the socket and stay in force for its lifetime; on expiry either answer requests as unauthenticated or close with 1008 (RFC 8887 §4.1-4.2 `[V rfc8887.txt]`). Browsers cannot set an `Authorization` header on a WebSocket: the WASM client needs a cookie, a short-lived ticket in the URL, or a subprotocol-carried token `[A]`.

### 4.12 Security considerations that turn into code (4039-4218)

- [ ] HTTPS only; TLS 1.2 minimum, 1.3 SHOULD.
- [ ] Strict validation of every argument; `invalidArguments` and stop (1525-1531).
- [ ] Enforce all advertised limits; bound JSON nesting depth and string sizes during parsing.
- [ ] Push: verification, SSRF check, per-user caps, encryption when a third-party push service is involved.
- [ ] Do not leak existence: data the user cannot access is treated as nonexistent (`notFound`, `accountNotFound`) (also RFC 8621 §9.5).
- [ ] Service discovery records can be spoofed without DNSSEC; keep `/.well-known/jmap` under server control.
- [ ] Push timing leaks traffic patterns; allow coalescing delay.

### 4.13 WebSocket transport, RFC 8887 `[V rfc8887.txt]`

- [ ] Session capability `urn:ietf:params:jmap:websocket: {url: "wss://...", supportsPush: Boolean}`.
- [ ] Handshake over TLS with `Sec-WebSocket-Protocol: jmap` in request and response; HTTP/1.1 Upgrade or HTTP/2 extended CONNECT.
- [ ] Text frames only, one JSON object per message. Client to server: `Request` with `@type: "Request"` and optional `id`; `WebSocketPushEnable {"@type", dataTypes: String[]|null, pushState?: String}`; `WebSocketPushDisable`. Server to client: `Response` with `@type: "Response"` and `requestId` (mandatory if the request had `id`); `RequestError` (problem details plus `@type`, `requestId`); `StateChange` with optional `pushState`.
- [ ] Requests may be processed out of order across messages (in order within one request). `maxConcurrentRequests` covers API and socket together.
- [ ] Binary frames: ignore or close with 1003. Unparseable client text gives a `RequestError` of type `notJSON` with `requestId: null`.
- [ ] On `WebSocketPushEnable` with a `pushState`, send everything that changed since that token.
- [ ] Uploads and downloads stay on HTTP.

## 5. RFC 8621 implementation checklist

Line references are to `rfc8621.txt` `[V]`.

### 5.1 Capability objects (253-413)

| Capability | Session `capabilities` value | Account `accountCapabilities` value |
|---|---|---|
| `urn:ietf:params:jmap:mail` | `{}` | `maxMailboxesPerEmail: UnsignedInt\|null` (>= 1, null = unlimited); `maxMailboxDepth: UnsignedInt\|null`; `maxSizeMailboxName: UnsignedInt` (octets, >= 100); `maxSizeAttachmentsPerEmail: UnsignedInt` (sum of unencoded attachment sizes); `emailQuerySortOptions: String[]`; `mayCreateTopLevelMailbox: Boolean` |
| `urn:ietf:params:jmap:submission` | `{}` | `maxDelayedSend: UnsignedInt` (seconds, 0 = no delayed send); `submissionExtensions: String[String[]]` (EHLO keyword to list of arguments, for example `"FUTURERELEASE": ["<max interval>", "<max date-time>"]`, `"SIZE"`, `"DSN"`, `"DELIVERYBY"`, `"MT-PRIORITY"`; hide transport keywords such as PIPELINING, CHUNKING, STARTTLS) |
| `urn:ietf:params:jmap:vacationresponse` | `{}` | `{}` |

- [ ] Types per capability: mail = Mailbox, Thread, Email, SearchSnippet; submission = Identity, EmailSubmission; vacationresponse = VacationResponse.
- [ ] Push is mandatory: servers MUST support RFC 8620 §7 push for these types, plus the pseudo-type `EmailDelivery` whose state MUST change when a new Email is added to the store and SHOULD NOT change for other edits (428-446). It has no methods.
- [ ] `maxMailboxesPerEmail: null` is label semantics; `1` is strict folder semantics. This one number is the "labels versus folders" decision (section 9.6).

### 5.2 Mailbox (474-869)

| Property | Type | Attributes and rules |
|---|---|---|
| `id` | `Id` | immutable, server-set |
| `name` | `String` | Net-Unicode, >= 1 character, <= `maxSizeMailboxName` octets; unique among siblings (same `parentId`); server MAY reject names by policy |
| `parentId` | `Id\|null` | default null; forest, no loops |
| `role` | `String\|null` | default null; lower-cased IMAP mailbox name attribute from the IANA registry; one role per mailbox; **at most one mailbox per role per account**; no role is mandatory |
| `sortOrder` | `UnsignedInt` | default 0; 0 <= n < 2^31 |
| `totalEmails`, `unreadEmails` | `UnsignedInt` | server-set; unread = neither `$seen` nor `$draft` |
| `totalThreads`, `unreadThreads` | `UnsignedInt` | server-set; quality rule for `unreadThreads`: threads with at least one email in this mailbox and at least one unread email anywhere in the thread, treating trash-only emails as a separate thread (emails only in trash are ignored for other mailboxes; emails not in trash are ignored for the trash mailbox) |
| `myRights` | `MailboxRights` | server-set |
| `isSubscribed` | `Boolean` | stored per user; SHOULD default false in shared accounts, true for mailboxes the user creates |

`MailboxRights` (IMAP ACL letters): `mayReadItems` (l+r), `mayAddItems` (i), `mayRemoveItems` (t+e), `maySetSeen` (s; needs the right in all of an email's mailboxes), `maySetKeywords` (w; same all-mailboxes rule), `mayCreateChild` (k), `mayRename` (x), `mayDelete` (x), `maySubmit` (p). `draft-ietf-jmap-mail-sharing-02` adds `mayShare` (a) and `Mailbox.shareWith`.

Methods:

- [ ] `Mailbox/get`: standard; `ids` may be null.
- [ ] `Mailbox/changes`: standard plus response `updatedProperties: String[]|null`; non-null only when nothing but `totalEmails`, `unreadEmails`, `totalThreads`, `unreadThreads` changed since the old state; meant to be fed into `Mailbox/get` through a back-reference. Implementation hint from the jmap.io guide: keep a separate "non-count" modseq per mailbox `[V jmapio-server-implementation-guide.txt]`.
- [ ] `Mailbox/query`: standard plus `sortAsTree: Boolean` (parents before children, siblings by comparator) and `filterAsTree: Boolean` (include only if all ancestors match). FilterCondition: `parentId: Id|null`, `name: String` (contains), `role: String|null`, `hasAnyRole: Boolean`, `isSubscribed: Boolean`. Sort MUST support `sortOrder` and `name`.
- [ ] `Mailbox/queryChanges`: standard.
- [ ] `Mailbox/set`: standard plus `onDestroyRemoveEmails: Boolean` (default false). Destroy errors: `mailboxHasChild` (always, children must go first), `mailboxHasEmail` (when the argument is false). With true, emails are removed from the mailbox and destroyed if that was their last mailbox.
- [ ] Emails with the IMAP `\Deleted` flag are invisible to JMAP and excluded from all counts (1371-1376). Only relevant with an IMAP gateway.
- [ ] Trap: uniqueness of sibling names and of roles must be checked against the final state of the `/set`, so a swap in one call works (RFC 8620 §5.3).

### 5.3 Thread (1102-1154)

- [ ] `Thread {id: Id, emailIds: Id[]}`; `emailIds` sorted by `receivedAt` ascending, ties stable (sort by id). Every Email belongs to exactly one Thread.
- [ ] Methods: `Thread/get` (standard), `Thread/changes` (standard).
- [ ] `threadId` on Email is immutable. To merge threads later the server must destroy the affected Emails and re-create them with new ids.
- [ ] Access control: a Thread only lists emails the user may read; with none readable it does not exist (5113-5118).

**Suggested threading algorithm** (not mandated): two messages share a thread when (1) some message id appears in both, looking at `Message-ID`, `In-Reply-To` and `References` of each, **and** (2) their subjects are equal after removing reply/forward prefixes (`Re:`, `Fwd:`), list tags in square brackets, and white space (1109-1132). The jmap.io guide's concrete form `[V jmapio-server-implementation-guide.txt]`: a lookup table keyed by `hash(message-id) || hash(normalized subject)` to `threadId`, with a `lastSeen` date for garbage collection; normalization strips anything in square brackets, every leading word followed by a colon, and all white space. On delivery look up every id in the three headers; reuse the thread if found, otherwise mint a new one; insert all of the message's ids.

### 5.4 Email properties

**Metadata** (1311-1425)

| Property | Type | Attributes |
|---|---|---|
| `id` | `Id` | immutable, server-set (not the Message-ID) |
| `blobId` | `Id` | immutable, server-set; the raw RFC 5322 octets |
| `threadId` | `Id` | immutable, server-set |
| `mailboxIds` | `Id[Boolean]` | values MUST be true; at least one at all times |
| `keywords` | `String[Boolean]` | default `{}`; values MUST be true |
| `size` | `UnsignedInt` | immutable, server-set; octets of the raw message |
| `receivedAt` | `UTCDate` | immutable; default = creation time on the server (IMAP internal date) |

Keywords: 1-255 ASCII characters in %x21-7E excluding `( ) { ] % * " \`; case-insensitive, **returned lower-case**. IMAP system flags map to `$draft`, `$seen`, `$flagged`, `$answered`; `\Recent` is not exposed; `\Deleted` is not a keyword. Registered keywords in the current registry (lower-cased for JMAP): `$forwarded`, `$phishing`, `$junk`, `$notjunk`, `$mdnsent`, `$important`, `$submitpending`, `$submitted`, and from RFC 9979 `$autosent`, `$canunsubscribe`, `$followed`, `$hasattachment`, `$hasmemo`, `$hasnoattachment`, `$imported`, `$istrusted`, `$mailflagbit0`, `$mailflagbit1`, `$mailflagbit2`, `$maskedemail`, `$memo`, `$muted`, `$new`, `$notify`, `$unsubscribed`. Rules attached by RFC 9979 `[V rfc9979.txt]`: `$hasattachment`/`$hasnoattachment` are mutually exclusive and `Email.hasAttachment` MUST agree with them; `$memo`/`$hasmemo` mutually exclusive; flag-colour bits are meaningful only with `$flagged` and must be cleared when it is; if both `$followed` and `$muted` occur in a thread, treat it as followed; clients clear `$new` on interaction.

**Header field forms** (1427-1768)

| Form | Type | Allowed for |
|---|---|---|
| Raw | `String` | Any header. Octets after the colon up to the CRLF; invalid UTF-8 replaced by U+FFFD; NUL dropped |
| Text | `String` | `Subject`, `Comments`, `Keywords`, `List-Id`, and any header not defined in RFC 5322 or RFC 2369. Unfold, strip leading SP, decode RFC 2047 words (not ones violating placement rules), NFC-normalize |
| Addresses | `EmailAddress[]` (`{name: String\|null, email: String}`) | `From`, `Sender`, `Reply-To`, `To`, `Cc`, `Bcc`, `Resent-From`, `Resent-Sender`, `Resent-Reply-To`, `Resent-To`, `Resent-Cc`, `Resent-Bcc`, and unknown headers. Group info discarded; a trailing comment may supply the name; best-effort parsing, `email` may be malformed |
| GroupedAddresses | `EmailAddressGroup[]` (`{name: String\|null, addresses: EmailAddress[]}`) | Same list as Addresses |
| MessageIds | `String[]\|null` | `Message-ID`, `In-Reply-To`, `References`, `Resent-Message-ID`, unknown headers. Angle brackets and CFWS removed; null on parse failure |
| Date | `Date\|null` | `Date`, `Resent-Date`, unknown headers |
| URLs | `String[]\|null` | `List-Help`, `List-Unsubscribe`, `List-Subscribe`, `List-Post`, `List-Owner`, `List-Archive`, unknown headers |

**Header properties** (1770-1914)

- [ ] `headers: EmailHeader[]` (`{name, value}` in message order, original capitalization, Raw values); immutable.
- [ ] Dynamic property syntax `header:{Name}[:as{Form}][:all]`. Name is any printable ASCII except colon, matched case-insensitively. Without `:as...` the form is Raw. Without `:all` the value is that of the **last** instance, or null; with `:all` it is an array in message order, or `[]`. If both suffixes are present the order is `:asForm:all`. Example: `header:Resent-To:asAddresses:all` has type `EmailAddress[][]`.
- [ ] A forbidden form (for example `header:From:asDate`) rejects the whole `Email/get` or `Email/parse` with `invalidArguments` (2419-2422).
- [ ] The response key must repeat the request's capitalization exactly (2424-2426).
- [ ] Convenience properties (all immutable): `messageId` = `header:Message-ID:asMessageIds`; `inReplyTo`; `references`; `sender`, `from`, `to`, `cc`, `bcc`, `replyTo` (asAddresses, `EmailAddress[]|null`); `subject` (asText); `sentAt` (`header:Date:asDate`, default on creation: now).

**Body parts** (1916-2151). `EmailBodyPart`:

| Property | Type | Rule |
|---|---|---|
| `partId` | `String\|null` | Unique within the Email; null if and only if `multipart/*` |
| `blobId` | `Id\|null` | Content **after** transfer-decoding; null if and only if `multipart/*`. Two parts with identical decoded bytes may share an id |
| `size` | `UnsignedInt` | Decoded octets |
| `headers` | `EmailHeader[]` | Raw |
| `name` | `String\|null` | `Content-Disposition` `filename` (RFC 2231), else `Content-Type` `name` (RFC 2047) |
| `type` | `String` | Content-Type without parameters; default `text/plain`, or `message/rfc822` inside `multipart/digest` |
| `charset` | `String\|null` | Charset parameter; null if the header exists and is not `text/*`; implicit `us-ascii` otherwise |
| `disposition` | `String\|null` | Without parameters |
| `cid` | `String\|null` | Content-Id without angle brackets |
| `language` | `String[]\|null` | Content-Language |
| `location` | `String\|null` | Content-Location |
| `subParts` | `EmailBodyPart[]\|null` | Only for `multipart/*` |
| `header:...` | as above | Same dynamic syntax on parts |

Email body properties (all immutable):

- [ ] `bodyStructure: EmailBodyPart`: full MIME tree, not descending into `message/rfc822` or `message/global`.
- [ ] `bodyValues: String[EmailBodyValue]`: `partId` to `{value: String, isEncodingProblem: Boolean = false, isTruncated: Boolean = false}`; value is charset-decoded with CRLF turned into LF.
- [ ] `textBody`, `htmlBody: EmailBodyPart[]`: `text/plain`, `text/html`, `image/*`, `audio/*`, `video/*` parts to show in sequence, preferring plain or HTML respectively.
- [ ] `attachments: EmailBodyPart[]`: depth-first list of parts that are either non-multipart and in neither body list, or inline media not in both lists. Never contains `subParts`.
- [ ] `hasAttachment: Boolean` (server-set): SHOULD be true when `attachments` has an item without `Content-Disposition: inline`; server MAY ignore embedded images.
- [ ] `preview: String` (server-set): at most 256 characters; may change over time without the Email counting as changed.

**Body decomposition algorithm** (suggested, 2153-2307; original JavaScript at lines 2160-2271). Restated:

```text
is_inline_media(t)  := t starts with image/ or audio/ or video/

walk(parts, multipart_type, in_alternative, html?, text?, attachments):
    text_len := len(text) or -1 ; html_len := len(html) or -1
    for (i, part) in parts:
        is_inline := part.disposition != "attachment"
                     and (part.type in {text/plain, text/html} or is_inline_media(part.type))
                     and (i == 0
                          or (multipart_type != "related"
                              and (is_inline_media(part.type) or part.name is empty)))
        if part.type starts with multipart/:
            sub := subtype of part.type
            walk(part.subParts, sub, in_alternative or sub == "alternative", html?, text?, attachments)
        else if is_inline:
            if multipart_type == "alternative":
                text/plain -> text ; text/html -> html ; anything else -> attachments
                continue
            if in_alternative:
                if part.type == text/plain: html? := none      (local to this call and deeper calls)
                if part.type == text/html:  text? := none
            push part to text if present ; push part to html if present
            if (text absent or html absent) and is_inline_media(part.type): push to attachments
        else:
            push part to attachments
    if multipart_type == "alternative" and text present and html present:
        if nothing was added to text but something to html: copy the new html entries to text
        if nothing was added to html but something to text: copy the new text entries to html

start: walk([bodyStructure], "mixed", false, html := [], text := [], attachments := [])
```

`[A]` Port note: in the `multipart_type == "alternative"` branch the reference code pushes to `text`/`html` without checking for "none"; a nested alternative below a part that already cleared one list would dereference null there. Guard both pushes. The RFC's worked example (a list-processed message) must come out as `textBody = [A, B, C, D, K]`, `htmlBody = [A, E, K]`, `attachments = [C, F, G, H, J]`; make that a unit test (2273-2307).

### 5.5 Email methods

**`Email/get`** (2309-2426): standard plus

| Argument | Type, default | Meaning |
|---|---|---|
| `bodyProperties` | `String[]`, default `["partId","blobId","size","name","type","charset","disposition","cid","language","location"]` | Properties returned for every EmailBodyPart |
| `fetchTextBodyValues` | `Boolean`, false | Include `text/*` parts of `textBody` in `bodyValues` |
| `fetchHTMLBodyValues` | `Boolean`, false | Same for `htmlBody` |
| `fetchAllBodyValues` | `Boolean`, false | Same for every `text/*` part of `bodyStructure` |
| `maxBodyValueBytes` | `UnsignedInt`, 0 | Truncate each value to this many octets (0 = never); never split a UTF-8 sequence; SHOULD NOT cut inside an HTML tag; set `isTruncated` |

- [ ] When `properties` is null or omitted the default is **not** "all" but exactly: `id, blobId, threadId, mailboxIds, keywords, size, receivedAt, messageId, inReplyTo, references, sender, from, to, cc, bcc, replyTo, subject, sentAt, hasAttachment, preview, bodyValues, textBody, htmlBody, attachments`.
- [ ] Expected to be fast (index-only): `id, blobId, threadId, mailboxIds, keywords, size, receivedAt, messageId, inReplyTo, sender, from, to, cc, bcc, replyTo, subject, sentAt, hasAttachment, preview`. This list is the minimum set of columns to denormalize out of the message blob.

**`Email/changes`** (2494-2499): standard; return newer changes first when paging.

**`Email/query`** (2501-2792): standard plus `collapseThreads: Boolean` (default false): after filtering and sorting, keep only the first email of each thread. `total` with a lone `inMailbox` filter should be instant (equals `totalEmails` or `totalThreads`).

FilterCondition (20 properties; all given properties must match; an empty condition matches everything):

| Property | Type | Semantics |
|---|---|---|
| `inMailbox` | `Id` | In this mailbox |
| `inMailboxOtherThan` | `Id[]` | In at least one mailbox not in the list |
| `before` | `UTCDate` | `receivedAt` < value |
| `after` | `UTCDate` | `receivedAt` >= value |
| `minSize` | `UnsignedInt` | `size` >= value |
| `maxSize` | `UnsignedInt` | `size` < value |
| `allInThreadHaveKeyword` | `String` | Every email in the thread has it |
| `someInThreadHaveKeyword` | `String` | At least one has it |
| `noneInThreadHaveKeyword` | `String` | None has it |
| `hasKeyword` | `String` | This email has it |
| `notKeyword` | `String` | This email lacks it |
| `hasAttachment` | `Boolean` | Equals the property |
| `text` | `String` | MUST search From, To, Cc, Bcc, Subject; SHOULD search bodies; MAY search more |
| `from`, `to`, `cc`, `bcc`, `subject` | `String` | Text in that header |
| `body` | `String` | Text in a body part; MAY skip non `text/*`, `message/*` parts |
| `header` | `String[]` | One or two elements: header name, optional text to find in its value; with one element the header merely has to exist |

Text matching is deliberately loose, but SHOULD: decode RFC 2047 words first; ignore HTML markup, `<head>`, CSS and script while indexing `alt` and `title`; be case-insensitive; treat quoted strings (single or double quotes, with backslash escapes for `'`, `"`, `\`) as phrases; treat white-space-separated tokens as AND; MAY stem (2664-2706).

Sort properties: MUST `receivedAt`. SHOULD `size`, `from` (name, else email, of the first From address, else empty), `to` (same for To), `subject` (base subject per RFC 5256 §2.1), `sentAt`, `hasKeyword`, `allInThreadHaveKeyword`, `someInThreadHaveKeyword` (these three need an extra `keyword` property on the Comparator). Everything supported must be listed in `emailQuerySortOptions`.

**`Email/queryChanges`** (2807-2814): standard plus `collapseThreads`.

**`Email/set`** (2816-2948): standard. Covers draft creation, keyword and mailbox changes, destroy. Creation constraints (violations SHOULD give `invalidProperties`; the server MAY repair instead):

- [ ] No `headers` property on the Email or on any part; headers are set one property each.
- [ ] No two properties for the same header (for example `from` and `header:From`).
- [ ] No forbidden parsed form.
- [ ] No `Content-*` header on the Email itself, only on parts.
- [ ] `bodyStructure` excludes `textBody`, `htmlBody` and `attachments`.
- [ ] `bodyStructure` parts must not repeat a header already set on the Email.
- [ ] `textBody`, if given: exactly one part of type `text/plain`. `htmlBody`, if given: exactly one part of type `text/html`.
- [ ] In a part: `partId` XOR `blobId`; a `partId` must be a key of `bodyValues`; with `partId` omit `charset` and `size`; with `blobId`, `size` is ignored; never a `Content-Transfer-Encoding` header.
- [ ] `EmailBodyValue.isEncodingProblem` and `isTruncated` must be false or absent.
- [ ] The server generates `Message-ID` and `Date` when missing and may add other headers. The result may be an invalid RFC 5322 message (drafts); strictness is applied at submission.
- [ ] Response `created` entries contain `id`, `blobId`, `threadId`, `size`.
- [ ] Extra SetErrors: `blobNotFound` (create; MUST carry `notFound: Id[]`), `tooManyKeywords`, `tooManyMailboxes` (create and update).
- [ ] Destroy removes from all mailboxes. "Delete to trash" is a `mailboxIds` update. Emptying trash should only unlink emails that are also elsewhere.
- [ ] Keywords and mailboxes can be patched one key at a time: `"keywords/$seen": true`, `"mailboxIds/<id>": null`.
- [ ] Rights: `maySetSeen` / `maySetKeywords` must hold in all of the email's mailboxes; `mayAddItems` / `mayRemoveItems` per mailbox touched.

**`Email/copy`** (2950-2965): standard `/copy`; only `mailboxIds`, `keywords`, `receivedAt` may be set; server MAY reject duplicates with `alreadyExists`; `created` has `id`, `blobId`, `threadId`, `size`.

**`Email/import`** (2975-3097): arguments `accountId`, `ifInState`, `emails: Id[EmailImport]` with `EmailImport {blobId: Id, mailboxIds: Id[Boolean] (at least one), keywords: String[Boolean] = {}, receivedAt: UTCDate = time of the most recent Received header, else now}`. Response `accountId`, `oldState`, `newState`, `created: Id[Email]|null` (`id`, `blobId`, `threadId`, `size`), `notCreated`. MUST accept RFC 6532 (EAI) headers. SetErrors: `alreadyExists` (+`existingId`) if duplicates are forbidden, `invalidProperties`, `overQuota`, `invalidEmail`. If the server repairs the message the returned `blobId` differs from the input. Method error `stateMismatch`.

**`Email/parse`** (3099-3226): arguments `accountId`, `blobIds: Id[]`, `properties` (default `messageId, inReplyTo, references, sender, from, to, cc, bcc, replyTo, subject, sentAt, hasAttachment, preview, bodyValues, textBody, htmlBody, attachments`), `bodyProperties`, the three `fetch*BodyValues` flags, `maxBodyValueBytes`. Response `accountId`, `parsed: Id[Email]|null`, `notParsable: Id[]|null`, `notFound: Id[]|null`. In parsed objects `id`, `mailboxIds`, `keywords`, `receivedAt` are null; `threadId` may be given if computable. Used to open attached messages.

### 5.6 SearchSnippet (3786-3906)

- [ ] `SearchSnippet {emailId: Id, subject: String|null, preview: String|null}`; no `id` property.
- [ ] `subject`/`preview`: escape `&`, `<`, `>` as HTML entities and wrap matches in `<mark></mark>`; `preview` at most 255 octets; null when that field did not match; both null if snippets cannot be computed.
- [ ] `SearchSnippet/get`: arguments `accountId`, `filter` (as for `Email/query`), `emailIds: Id[]`; response `accountId`, `list`, `notFound: Id[]|null`; no state. Errors `requestTooLarge`, `unsupportedFilter`.

### 5.7 Identity (3983-4073)

| Property | Type | Attributes |
|---|---|---|
| `id` | `Id` | immutable, server-set |
| `name` | `String` | default `""` |
| `email` | `String` | immutable; `*@example.com` means any local part at that domain |
| `replyTo`, `bcc` | `EmailAddress[]\|null` | default null |
| `textSignature`, `htmlSignature` | `String` | default `""`; HTML is a body fragment |
| `mayDelete` | `Boolean` | server-set; destroy with false gives `forbidden` |

- [ ] Methods: `Identity/get` (`ids` may be null), `Identity/changes`, `Identity/set`. Create error `forbiddenFrom` when the user may not send from that address.
- [ ] Several identities may share an address.
- [ ] For Kin: identities are the JMAP face of "which addresses may this principal send from" on verified custom domains; the check belongs in Kith policy `[A]`.

### 5.8 EmailSubmission (4129-4638)

| Property | Type | Attributes and rules |
|---|---|---|
| `id` | `Id` | immutable, server-set |
| `identityId` | `Id` | immutable |
| `emailId` | `Id` | immutable; need not be a draft |
| `threadId` | `Id` | immutable, server-set |
| `envelope` | `Envelope\|null` | immutable. `Envelope {mailFrom: Address, rcptTo: Address[]}`, `Address {email: String, parameters: Object\|null}` (parameter name to value or null; xtext/unitext decoded) |
| `sendAt` | `UTCDate` | immutable, server-set: release time under FUTURERELEASE, else creation time |
| `undoStatus` | `String` | `pending`, `final`, `canceled`; the client may set `canceled` while `pending` |
| `deliveryStatus` | `String[DeliveryStatus]\|null` | server-set; per recipient `{smtpReply: String, delivered: "queued"\|"yes"\|"no"\|"unknown", displayed: "unknown"\|"yes"}` |
| `dsnBlobIds`, `mdnBlobIds` | `Id[]` | server-set; whole `multipart/report` messages, oldest first |

- [ ] Envelope derivation when null: `mailFrom` = the `Sender` address if present, else `From`; reject (SHOULD) when there are several addresses or several such headers, otherwise take the first address of the last header; if the Identity does not allow that address use the Identity's `email`. `rcptTo` = deduplicated To + Cc + Bcc.
- [ ] `smtpReply` normalization for multi-line replies: replace the hyphen after the code with a space on continuation lines, strip the common prefix from later lines, join with spaces. Synthetic replies must look like `<3-digit code> <enhanced status> <text>`.
- [ ] A DSN with action `delivered` sets `delivered: "yes"`, `failed` sets `"no"`; an MDN with disposition `displayed` sets `displayed: "yes"`.
- [ ] The server MUST strip `Bcc` from the transmitted message.
- [ ] Destroying the Email afterwards does not cancel sending; destroying the EmailSubmission does not affect delivery. Servers may auto-destroy submissions and may forbid manual destroy.
- [ ] Methods: `/get`, `/changes`, `/query` (filters `identityIds: Id[]`, `emailIds: Id[]`, `threadIds: Id[]`, `undoStatus: String`, `before`, `after` on `sendAt`; sort MUST support `emailId`, `threadId`, and the name written as `sentAt` in the RFC), `/queryChanges`, `/set`.
- [ ] `EmailSubmission/set` extra arguments: `onSuccessUpdateEmail: Id[PatchObject]|null` and `onSuccessDestroyEmail: Id[]|null`, keyed by EmailSubmission id or `#creationId`. After the set, the server makes **one** implicit `Email/set` and appends its response under the same call id.
- [ ] Standard errors with extras: `tooLarge` MUST carry `maxSize: UnsignedInt`; unknown `emailId`/`identityId` gives `invalidProperties`.
- [ ] Create SetErrors: `invalidEmail` (SHOULD carry `properties`), `tooManyRecipients` (MUST carry `maxRecipients`), `noRecipients`, `invalidRecipients` (MUST carry `invalidRecipients: String[]`), `forbiddenMailFrom`, `forbiddenFrom`, `forbiddenToSend` (MAY carry a user-facing `description`).
- [ ] Update SetError: `cannotUnsend` (defined at line 4636; not in the IANA registry `[V]`).
- [ ] Security: enforce From against the Identity (SHOULD), and always enforce MAIL FROM restrictions (MUST) (5126-5167).

### 5.9 VacationResponse (4787-4882)

- [ ] Exactly one object per account, `id: "singleton"`. Properties: `isEnabled: Boolean`, `fromDate: UTCDate|null`, `toDate: UTCDate|null`, `subject: String|null`, `textBody: String|null`, `htmlBody: String|null`.
- [ ] Methods `/get`, `/set` (create and destroy give SetError `singleton`).
- [ ] MUST follow RFC 3834; jmap.io guidance `[V]`: no replies to list mail (any `List-*` header), to `MAILER-DAEMON`, `LISTSERV`, `majordomo`, `*-request`, `owner-*`, or to `Auto-Submitted: auto-replied`; one reply per sender per vacation period, reset when the vacation is edited; set `Auto-Submitted: auto-replied`, `In-Reply-To`, `References`.
- [ ] With RFC 9661: if the vacation is realized as a Sieve script it must be visible through `SieveScript/get`, may be (de)activated, and must not be editable or destroyable through `SieveScript/set` (`forbidden`) `[V rfc9661.txt §4]`.

### 5.10 Security items specific to mail (4884-5167)

- [ ] Document and make switchable any charset or content-type sniffing; keep UTF-7 style conversions off by default.
- [ ] Truncation (`maxBodyValueBytes`) can change the meaning of links; rescan or cut at safe points if the server filters URLs.
- [ ] HTML display rules for the client: allow-list sanitizer using the rendering engine's own parser, `<iframe sandbox>`, strict CSP that blocks script and remote loads, referrer policy, `crossorigin=anonymous` on remote loads, `rel=noopener` on links. This is the standards-side basis for the owner's "no remote content without approval" requirement (section 9.1).
- [ ] Render each body part separately; never concatenate decrypted and plain parts (EFAIL).
- [ ] Partial access: anything the user cannot read does not exist; duplicate-detection errors can leak existence, so consider not enforcing uniqueness across parts of an account the caller cannot see.

## 6. Extension checklists (short form)

### 6.1 RFC 9404 Blob management `[V rfc9404.txt]`

- [ ] Account capability `urn:ietf:params:jmap:blob`: `maxSizeBlobSet: UnsignedInt|null`, `maxDataSources: UnsignedInt` (>= 64), `supportedTypeNames: String[]`, `supportedDigestAlgorithms: String[]` (lower-case, for example `sha`, `sha-256`). Session value `{}`.
- [ ] `Blob/upload`: `accountId`, `create: Id[UploadObject]`; `UploadObject {data: DataSourceObject[], type: String|null}`; each source is exactly one of `data:asText`, `data:asBase64`, or `{blobId, offset: UnsignedInt|null, length: UnsignedInt|null}`. Result `created[id] = {id, type, size}` and `notCreated`. MUST add each created id to the request's `createdIds` so `#creationId` works later even if the client sent no `createdIds`.
- [ ] `Blob/get`: standard get plus `offset`, `length`; properties `data:asText`, `data:asBase64`, `data` (text if valid UTF-8, else base64), `digest:<algorithm>`, `size`; result flags `isEncodingProblem`, `isTruncated`; default properties `data` and `size`.
- [ ] `Blob/lookup`: `accountId`, `typeNames: String[]`, `ids: Id[]`; result `list: [{id, matchedIds: String[Id[]]}]`; unknown type gives `unknownDataType`; unknown or invisible blobs get empty arrays.

### 6.2 RFC 9425 Quotas `[V rfc9425.txt]`

- [ ] `Quota {id, resourceType: "count"|"octets", used, hardLimit, scope: "account"|"domain"|"global", name, types: String[], warnLimit?, softLimit?, description?}`.
- [ ] Hide types whose capability the request did not list in `using`; omit quotas with no visible type.
- [ ] `Quota/get` (`ids` may be null), `Quota/changes` (extra `updatedProperties: String[]|null`, set when only `used` changed), `Quota/query` (filters `name`, `scope`, `resourceType`, `type`; sort `name`, `used`), `Quota/queryChanges`.

### 6.3 RFC 9661 Sieve `[V rfc9661.txt]`

- [ ] Session capability carries `implementation: String`; account capability: `maxSizeScriptName` (>= 512), `maxSizeScript`, `maxNumberScripts`, `maxNumberRedirects`, `sieveExtensions: String[]`, `notificationMethods: String[]|null`, `externalLists: String[]|null`.
- [ ] `SieveScript {id, name: String|null (unique per account), blobId, isActive: Boolean (server-set)}`; at most one active script.
- [ ] `SieveScript/set` extras: `onSuccessActivateScript: Id`, `onSuccessDeactivateScript: Boolean` (processed first). Errors `invalidSieve`, `sieveIsActive`, `alreadyExists`, `tooLarge`, `overQuota`.
- [ ] `SieveScript/query` (filters `name`, `isActive`), `SieveScript/validate {accountId, blobId}` returning `error: SetError|null`.
- [ ] Licence note for a Rust implementation: the `sieve-rs` crate is AGPL-3.0-only `[V https://crates.io/api/v1/crates/sieve-rs]`.

### 6.4 RFC 9007 MDN `[V rfc9007.txt]`

- [ ] `MDN/send {accountId, identityId, send: Id[MDN], onSuccessUpdateEmail}` returning `sent`, `notSent`; `MDN/parse {accountId, blobIds}` returning `parsed`, `notParsable`, `notFound`. Error `mdnAlreadySent` when the email already has `$mdnsent`.

### 6.5 RFC 9610 Contacts `[V rfc9610.txt]`

- [ ] Account capability: `maxAddressBooksPerCard: UnsignedInt|null`, `mayCreateAddressBook: Boolean`.
- [ ] `AddressBook {id, name, description, sortOrder, isDefault (server-set), isSubscribed, shareWith, myRights {mayRead, mayWrite, mayShare, mayDelete}}`; `/get`, `/changes`, `/set` with `onDestroyRemoveContents` and `onSuccessSetIsDefault`; error `addressBookHasContents`.
- [ ] `ContactCard` = JSContact Card + `id`, `addressBookIds: Id[Boolean]`; Media objects may use `blobId` in place of a `data:` URI. One uid per account. `/get`, `/changes`, `/query` (filters `inAddressBook`, `uid`, `hasMember`, `kind`, `createdBefore/After`, `updatedBefore/After`, `text`, `name`, `name/given`, `name/surname`, `name/surname2`, `nickname`, and more), `/queryChanges`, `/set`, `/copy`.

### 6.6 JMAP Calendars -34 (outline) `[V draft-ietf-jmap-calendars-34.txt]`

- [ ] Account capability: `maxCalendarsPerEvent`, `minDateTime`, `maxDateTime`, `maxExpandedQueryDuration`, `maxParticipantsPerEvent`, `mayCreateCalendar`.
- [ ] Types: `Calendar` (with `color`, `isVisible`, `isDefault`, `includeInAvailability`, default alerts, `timeZone`, `shareWith`, `myRights`), `CalendarEvent` (JSCalendar 2.0 Event + `id`, `baseEventId`, `calendarIds`, `isOrigin`, `isDraft`, `useDefaultAlerts`, `utcStart`, `utcEnd`), `CalendarEventNotification`, `ParticipantIdentity`.
- [ ] `CalendarEvent/get` with null `properties` must include `id`, `calendarIds`, `isDraft`, `isOrigin` (the test suite is strict on this `[V ROADMAP.md]`).
- [ ] Known ambiguity: patching the first `recurrenceOverrides/<id>` when the property is absent is an invalid patch under RFC 8620 §5.3 `[V ROADMAP.md]`.

### 6.7 FileNode -22 (outline) `[V draft-ietf-jmap-filenode-22.txt]`

- [ ] Account capability: `maxFileNodeDepth`, `maxSizeFileNodeName` (>= 100), `forbiddenNameChars`, `supportedNodeTypes` (must include `Directory`, `File`), `fileNodeQuerySortOptions` (must include `id`, `name`), `mayCreateTopLevelFileNode`, `webTrashUrl`, `caseInsensitiveNames`, `webUrlTemplate`, `webWriteUrlTemplate`.
- [ ] Common properties: `@type` (immutable), `id`, `parentId`, `name` (NFC Net-Unicode, no `/`, not `.` or `..`, unique among siblings), `created`, `modified`, `accessed`, `changed` (server-set).
- [ ] Directory: `isSubscribed`, `myRights`, `shareWith`, `role` (registry: `root`, `home`, `temp`, `trash`, `documents`, `downloads`, `music`, `pictures`, `videos`; one directory per role per account). File: `blobId`, `size`, `mediaType`, `executable`. SymLink: `target: String[]`.
- [ ] `FileNode/get` extra `fetchParents`; `FileNode/set` extras `onDestroyRemoveChildren`, `onExists: null|"replace"|"rename"`, `compareCaseInsensitively`; `FileNode/copy` may copy within one account and copies subtrees; `FileNode/query` extra `depth` and filters `isTopLevel`, `parentId`, `ancestorId`, `descendantId`, `nodeType`, `role`, `hasAnyRole`, `blobId`, `isExecutable`, date ranges, `minSize`, `maxSize`, `name`, `nameMatch`, `mediaType`, `mediaTypeMatch`, `body`, `text`; sorts `id`, `name`, `tree`, `nodeType` and more.
- [ ] Optional direct HTTP write: `PUT`/`PATCH` on `webWriteUrlTemplate`, strong ETag = current blobId, `If-Match` mandatory to support, 412/409/415/507 semantics.
- [ ] A referenced blob must never be garbage-collected while its FileNode exists.

### 6.8 Email push -05 (outline) `[V draft-ietf-jmap-emailpush-05.txt]`

- [ ] Account capability: `filterConditions: String[]|null`, `maxFilterDepth: UnsignedInt|null` (>= 1), `countProperties: String[]|null`.
- [ ] `PushSubscription.emailPush: Id[EmailPushConfig]|null` with `{filter, properties: String[] (priority order), urgency}`; `PushSubscription.emailCount: Id[EmailCountConfig]|null`.
- [ ] Push objects `EmailPush {"@type", accountId, emails: Email[], state, emailCount}` and `EmailCount {"@type", accountId, count, updated}`; respect the 4096-octet Web Push payload floor; sent only to PushSubscription URLs, not over EventSource or WebSocket; only for delivered mail, not for JMAP-created or imported mail.

### 6.9 Object Metadata -05 (outline) `[V draft-ietf-jmap-metadata-05.txt]`

- [ ] Account capability: `dataTypes: String[DataTypeMetadataInfo]` with `{namespaces: String[], supportsVendorNamespaces: Boolean, supportsPrivate: Boolean, maxDepth: UnsignedInt|null}`.
- [ ] Adds `metadata: String[Object]` (shared) and `privateMetadata: String[Object]` (per user) to each listed type; keys are registered names (no dot) or lower-case vendor domain names; values are JSON objects; a `Binary` value is `{"@type": "Binary", "base64": ...}`.
- [ ] Patchable at any depth below a namespace; metadata-only changes advance the type's state but must not touch server-maintained timestamps; `Foo/changes` gains `ignoreMetadataOnlyChanges`; filters such as `metadataExists` and text-match conditions; not part of the `Email/get` default list; `Email/import` and `Email/parse` are excluded.

Metadata filter names for the record: `metadataExists`, `privateMetadataExists`, `metadataTextContains`, `privateMetadataTextContains`, `metadataTextEquals`, `privateMetadataTextEquals`; the write right is `maySetMetadata` `[V draft-ietf-jmap-metadata-05.txt:650-885]`.

## 7. Conformance testing

| Suite or tool | What it covers | How to run against our server | Licence | Verified |
|---|---|---|---|---|
| **fastmail/JMAP-TestSuite** (GitHub, branch `master`) | 173 `.t` files: `t/core` 6, `t/Email` 64, `t/Mailbox` 29, `t/Thread` 7, `t/EmailSubmission` 4, `t/Identity` 4, `t/VacationResponse` 3, `t/SearchSnippet` 2, `t/MDN` 2, `t/Blob` 8, `t/Quota` 3, `t/Principal` 3, `t/AddressBook` 8, `t/ContactCard` 9, `t/Calendar` 7, `t/CalendarEvent` 10. Ships the specs it tests in `specs/` (including calendars-28, filenode-14, emailpush-03, metadata-02, mail-sharing-02) | Perl 5.14+. `cpanm --installdeps .` then `JMAP_SERVER_ADAPTER_FILE=<config>.json prove -Ilib -r t/` (add `-j4` for parallel). An adapter is one Perl class with `any_account` (required), `pristine_account` (fresh empty account per test; without it a large share of tests skip) and `pool_account_pair` (two mutually visible accounts; without it cross-account `/copy` tests skip). The generic `Simple` adapter takes static credentials: `{"adapter":"Simple","authentication_uri":"http://localhost/.well-known/jmap","credentials":[{"accountId":"...","username":"...","password":"..."}]}`. Adapters authenticate with HTTP Basic. `JMTS_TELEMETRY=1` logs requests | **No licence file and no licence statement anywhere in the repository** (searched the whole tarball). Legally all rights reserved: run it as an external tool pinned to a commit, do not vendor or copy tests, and ask Fastmail for a licence | `[V tarball of master, README.md, docs/writing-a-server-adapter.md, ROADMAP.md, cpanfile]` |
| JMAP::Tester 0.113 and JMAP::Tester::WebSocket 0.006 (CPAN, author RJBS) | The Perl JMAP client the suite is built on | Dependency of the above | `perl_5` (Artistic or GPL) | `[V https://fastapi.metacpan.org/v1/release/JMAP-Tester]` |
| **Stalwart** as a differential oracle | A complete production server for mail, sieve, blob, quota, websocket, VAPID, sharing, contacts, calendars, filenode, metadata, emailpush, mail-sharing | `docker run stalwartlabs/stalwart:latest` (the test suite's `dev/stalwart` compose file uses port 8090 and an `init.sh` that creates `example.test` through the admin API). Replay the same request against both servers and diff normalized responses | AGPL-3.0-only OR Stalwart Enterprise Licence; v1.1.1 is current | `[V Stalwart README, crates/main/Cargo.toml, release redirect]` |
| Stalwart's own tests | Not available as a runnable external suite: the repository root on `main` has no `tests/` directory any more (HTTP 404) and the workspace lists no test crate | n/a | n/a | `[V https://github.com/stalwartlabs/stalwart/tree/main, Cargo.toml]` |
| **Cyrus** as a second oracle | Mail, contacts, calendars, sharing, conditional; many Fastmail vendor extensions | `docker run -p 8080:8080 -p 8001:8001 ghcr.io/cyrusimap/cyrus-docker-test-server:latest` (the published image lags master by months; the suite's ROADMAP lists known Cyrus deviations so they are not mistaken for our bugs) | BSD-style (CMU); 3.12.4 is the current release | `[V JMAP-TestSuite README and ROADMAP.md; cyrus COPYING; release redirect]` |
| `jmap-client` crate 0.4.3 (Stalwart Labs) | Rust client: core, mail, WebSocket, EventSource, Sieve (written against sieve draft-14) | Write Rust integration tests with it; async and blocking | Apache-2.0 OR MIT | `[V crates.io API, README]` |
| crate-jmap family (`jmap-types`, `jmap-server`, `jmap-mail-server`, `jmap-base-client`, ... all 0.6.2, MarkAtwood/crate-jmap) | Backend-agnostic server and client kit for core, mail, WebSocket, sharing, MDN, sieve, contacts, calendars, tasks, filenode, conditional, metadata. Contains `jmap-testjig` (in-memory server) and `jmap-interop` (client tests against a Stalwart container), both unpublished | Use `jmap-base-client` + typed clients as a second, independent Rust client in tests | MIT OR Apache-2.0. Very young: first published 2026-05-02, 13 versions, a few hundred to ~1,700 downloads per crate, MSRV 1.91 | `[V crates.io API for each crate; README]` |
| `jmapc` "JMAP compiler" | Validates JMAP request JSON against the specification and generates typed clients (Go, Rust, TypeScript) | Could lint our documentation examples and fixtures | MIT | `[V jmap.io software list]`; not inspected further |
| Bulwark webmail integration tests | Playwright tests of a real client against Stalwart in Docker; also has a built-in mock JMAP server | Point Bulwark (with `STALWART_FEATURES=false`) at our server and run its UI suite as an end-to-end smoke test | AGPL-3.0-only | `[V bulwark README; bulwarkmail.org docs]` |
| Cyrus Cassandane | Large Perl corpus of JMAP behaviour tests tied to the Cyrus harness | Reading material for edge cases, not runnable against us | BSD-style | `[R]` |
| Apache James JMAP RFC 8621 integration tests | Scala contract tests tied to James | Reading material | Apache-2.0 | `[R]` |

What the reference suite checks that is easy to miss `[V JMAP-TestSuite README.md, ROADMAP.md]`:

- A call without `accountId` must fail with `invalidArguments`; an unknown `accountId` with `accountNotFound`; an account that exists but is outside the caller's session must also give `accountNotFound` for every method, so existence cannot be probed.
- A fresh state may answer `/changes` either with changes or with `cannotCalculateChanges`; only a never-issued state must error.
- `created`/`notCreated` and similar members must be `null` when empty, not `{}`.
- `Email/query` must honour `hasAttachment` consistently with `Email/get`.
- `queryChanges` must not report removals without advancing `newQueryState`.
- `EmailSubmission/get` must find a submission that `/set` just created (or the server must be explicit that it destroys them immediately).
- `Identity/set` must exist when the submission capability is advertised.
- The registered error name is `calendarHasEvent` (singular).

Recommended test stack is in section 11, D12.

## 8. Clients to interoperate with in 2026

The list of shipping JMAP software is taken from `https://jmap.io/software/` as fetched today `[V]`; anything about behaviour is marked individually.

| Client | Platform, licence | Speaks | Auth | Notes and quirks |
|---|---|---|---|---|
| Fastmail web and mobile apps | Proprietary | Fastmail only | n/a | Not a target, but its server (Cyrus) defines de-facto vendor property names such as `deliveredTo`, `snoozed`, `trustedSender` (section 9) |
| **Bulwark Webmail** 1.21.3 | Next.js web, AGPL-3.0-only | Mail, calendars, contacts, FileNode, Sieve, quota, vacation, identities, web push with the emailpush filter | Basic against the JMAP endpoint; OAuth/OIDC in some editions | Built for Stalwart. Probes `/.well-known/jmap`, `/jmap/session`, `/jmap` without credentials. Needs CORS when on another origin. Admin and self-service features call Stalwart-only methods under `urn:stalwart:jmap`; `STALWART_FEATURES=false` hides them for other servers `[V bulwark README; bulwarkmail.org/docs/getting-started/configuration/stalwart-setup via fetch summary]` |
| **Twake Mail** (tmail-flutter 0.40.2, Linagora) | Android, iOS, web; AGPL-3.0 `[V LICENSE file]` | Mail only; states no plan for calendar/contacts extensions | OIDC or Basic `[R]` | Says it works with any JMAP server, but is developed against Apache James / tmail-backend, whose vendor capabilities (`com:linagora:params:...`, `urn:apache:james:params:...`) unlock most extras `[V README for the first part; R for the capability names]` |
| **Ltt.rs** | Android, Apache-2.0 | Mail, submission; WebPush with VAPID (its author wrote RFC 9749) | Basic `[R]` | Built on the Java `jmap-mua` library; relies heavily on `/changes` and `/queryChanges` caching; README lists Cyrus, James, Stalwart as servers `[V README]`. Expect it to fall back to full re-query on `cannotCalculateChanges` `[R]` |
| **aerc** | Terminal (Go), MIT `[V LICENSE file]` | RFC 8620 + 8621 | `jmap://` Basic or `jmap+oauthbearer://` bearer token | Source URL is the session resource itself. Needs `urn:ietf:params:jmap:mail`, and `...:submission` to send. Optional on-disk state cache keyed by JMAP state strings. Uses the event source with a configurable `ping` (`server-ping`). `use-labels = true` hides the `archive`-role mailbox behind an "all mail" view and treats mailboxes as labels; deletes by moving to the `trash` role mailbox `[V aerc-jmap(5)]` |
| **meli** / melib 0.9.0 | Terminal (Rust), EUPL-1.2 OR GPL-3.0-or-later | Mail | Basic or bearer `[R]` | `[V crates.io for version and licence]` |
| **Mailtemi** | iOS, Android; proprietary | JMAP Email and Contacts; identities for send-as | not stated | Markets itself for Stalwart and Fastmail users; desktop version planned `[V mailtemi.com via fetch summary; jmap.io list]` |
| Boogie | iPhone, iPad, Mac, Watch; proprietary | Mail, calendar, contacts | includes "Sign in with Fastmail" (OAuth) | Claims testing on every release against Stalwart and Fastmail `[V jmap.io list]` |
| Flectar Mail | Rust; Linux, macOS, Windows, Android, iOS; AGPL-3.0 | JMAP Mail **and File Storage**, plus IMAP/SMTP, calendars, contacts | n/a | One of the few native FileNode clients `[V jmap.io list]` |
| ihasmail | TypeScript/React web, AGPL-3.0 | Mail, calendars, contacts, files, Sieve; JMAP only | n/a | Stalwart-oriented `[V jmap.io list]` |
| Others listed as shipping | Allodia (GPLv3), Aria (KMP), Cypht (PHP), Frappe Suite (AGPL), Group-Office, JMAP Demo Webmail (MIT), JMAP Webmail (MIT), Mailo (KDE, GPLv3), MailSalon, Mailwell (macOS), Parula, Pimsync, Sterna Mail (Android, GPLv3), WMail (iOS) | Mostly mail | n/a | `[V jmap.io list]` |
| Mimestream | macOS | **Planned**, not shipping | n/a | `[V jmap.io list, "Planned"]` |
| **Thunderbird** | Desktop, Android, iOS | **Not shipping.** Listed under "Requested" on jmap.io; bug 1322991 still open | n/a | Roadmap pages put desktop JMAP as a 2027 priority tied to Thundermail, with exploration on iOS and Android `[search-engine summary of roadmaps.thunderbird.net, not fetched directly]` |
| K-9 Mail, Evolution, Geary, Claws, Nextcloud Mail, SnappyMail, RainLoop | n/a | **No JMAP** (listed as "Requested") | n/a | `[V jmap.io list]` |

Cross-client expectations worth designing for `[A]`, derived from the above:

1. Session at `/.well-known/jmap` reachable with Basic and with Bearer; 401 carries `WWW-Authenticate` for both schemes.
2. CORS on session, API, upload, download, event-source and OAuth token endpoints (web clients such as Bulwark Lite and JMAP Webmail run on other origins; Fastmail enables CORS on its API `[V]`).
3. Mailboxes with roles `inbox`, `drafts`, `sent`, `trash`, `junk`, `archive` present in every new account. No role is mandatory in the RFC, but aerc keys behaviour on `trash` and `archive`, and every client locates the inbox by role.
4. Working `/changes` for Mailbox, Email, Thread with long-lived states; working `Email/queryChanges` at least for "one `inMailbox`, sort by `receivedAt` descending, with and without `collapseThreads`".
5. EventSource with `ping`; PushSubscription with VAPID for Android/iOS clients.
6. Tolerate requests that omit `urn:ietf:params:jmap:core` from `using`.
7. Stable, opaque, URL-safe ids; several clients put blob ids in file names (aerc's cache uses the last two characters of the blob id as a directory name `[V aerc-jmap(5)]`), so keep blob ids well-distributed at the tail and free of case-only differences.

## 9. Extension points for product features JMAP does not define

Principle `[A]`: use what is registered first (keywords, roles, standard properties), then the shapes Cyrus/Fastmail and the parked drafts already use, and only then new vendor types. Vendor capability URLs below use the placeholder domain `kin.example`.

### 9.1 Remote content and tracker report with approval state

What the standards give: `bodyValues` returns the HTML as sent; RFC 8621 §9.2 puts blocking in the client (sandboxed iframe, CSP, sanitizer) `[V rfc8621.txt:4916-5051]`. Nothing in JMAP describes remote resources or records a user's decision. Third-party clients receive raw HTML and do their own blocking; the server cannot enforce the owner's rule for them, only for Kin's own client and for anything fetched through a Kin proxy.

Design `[A]`:

- Capability `https://kin.example/ns/jmap/remote-content`.
- Server-computed, immutable Email property `remoteContent` (not in the default property list), computed once at ingest from the HTML parts:

```json
{
  "remoteContent": {
    "count": 7,
    "trackers": 2,
    "resources": [
      { "kind": "image", "url": "https://img.example.net/logo.png", "partId": "2", "tracker": false },
      { "kind": "image", "url": "https://t.example.org/o/abc.gif", "partId": "2", "tracker": true,
        "reason": "1x1" }
    ]
  }
}
```

  `kind` values: `image`, `stylesheet`, `font`, `media`, `frame`, `form`, `link-prefetch`. Keep the list bounded (cap entries, set `isTruncated`).
- Mutable per-user Email property `remoteContentPolicy: "block" | "allow" | "allowNoTrackers" | null` (null = inherit from sender trust and account default). Patchable through `Email/set`; stored per user in shared mailboxes, like `isSubscribed`.
- `Email/query` FilterCondition additions `hasRemoteContent: Boolean`, `hasTrackers: Boolean`.
- A fetch proxy outside JMAP proper: when content is approved the client loads `https://<download origin>/proxy/{accountId}/{emailId}/{n}`, the server fetches without cookies, referrer or client IP, caches the bytes as a blob, and never fetches anything not listed in `remoteContent.resources`. This keeps the recipient's address private even after approval and gives one enforcement point.
- Optional vendor argument on `Email/get`, `sanitizeHtml: Boolean`, that returns `bodyValues` with remote URLs rewritten to the proxy or neutralized according to policy. Leave the standard behaviour untouched when the argument is absent.

Strongest alternative: store the report and the decision in JMAP Object Metadata under the vendor namespace. It loses because the report is server-derived and must be read-only, metadata is excluded from `Email/import`/`Email/parse` and from the default properties, and metadata queries are text matches without typed filters `[V draft-ietf-jmap-metadata-05.txt §3, §3.6]`.

### 9.2 Per-sender trust

Registered building block: keyword `$istrusted`, set by the server at delivery when sender name and address are verified with high confidence `[V rfc9979.txt §7.4]`. Cyrus exposes a vendor Email property `trustedSender` backed by the `$IsTrusted` flag and an annotation `[V cyrus jmap_mail.c:9114-9128]`. Neither models a user's own decision about a sender.

Design `[A]`: a vendor data type under `https://kin.example/ns/jmap/sender-trust` with the six standard methods:

```text
SenderRule
  id: Id (immutable; server-set)
  match: String            exact address "a@b.example" or domain "@b.example"
  remoteContent: "allow" | "allowNoTrackers" | "block" | null
  screen: "accept" | "reject" | null       (first-contact screening, optional)
  created: UTCDate (server-set)
  lastUsedAt: UTCDate|null (server-set)
```

Uniqueness of `match` per account; duplicates rejected with `alreadyExists` + `existingId`. Because it is an ordinary JMAP type it syncs through `/changes`, pushes through StateChange and works offline in the WASM client. Tie-in with contacts: a ContactCard can carry the same decision through metadata, but keep the rule table authoritative.

Alternative: derive trust from "sender is in my address book" only. Loses because it conflates knowing someone with approving their tracking images, and gives no place for domain-wide rules.

### 9.3 The address a message arrived at

Facts:

- RFC 8621 has no `deliveredTo` property and no envelope information on Email `[V rfc8621.txt metadata section 1311-1425]`.
- Fully standard access already exists if the delivery agent stamps a header: `Delivered-To` is not defined in RFC 5322 or RFC 2369, so every parsed form is allowed. Clients can request `header:Delivered-To:asAddresses:all` and filter with `"header": ["Delivered-To", "someone@example.com"]` `[V rfc8621.txt:1499,1603,2650-2656]`.
- RFC 9228 (Experimental) specifies `Delivered-To: <addr-spec>`, one field per delivery event, each new one added at the top like a trace field, also for internal address rewrites; a repeated address indicates a loop; it notes the privacy cost of disclosing addresses `[V rfc9228.txt §4]`.
- Cyrus (so Fastmail) exposes `deliveredTo: String|null` on Email, taken from the **first `X-Delivered-To` header**, and an `Email/query` filter `deliveredTo`, both under `https://cyrusimap.org/ns/jmap/mail` `[V cyrus imap/message.c:5256-5259; imap/jmap_mail.c:2655,7872,9180-9192]`. The jmap.io server guide likewise lists `deliveredTo` among indexed address fields `[V jmapio-server-implementation-guide.txt]`.
- Conventions elsewhere `[R]`: Postfix writes `Delivered-To:` (final recipient after rewriting, also its loop detector) and `X-Original-To:` (the RCPT TO as received); Gmail writes `Delivered-To:`; Exchange uses `X-MS-Exchange-Organization-OriginalEnvelopeRecipients`-style headers. The `for <addr>` clause of `Received:` is unreliable and is omitted for multi-recipient transactions.

Design `[A]`:

1. At SMTP/LMTP delivery, record per delivered copy: the envelope recipient as received (`originalRecipient`), the address after alias/catch-all/plus-address resolution (`resolvedRecipient`), and the envelope sender. Store them as columns, not as something re-parsed from headers.
2. Stamp `Delivered-To:` at the top of the stored message per RFC 9228 (one field per rewrite step). This is what gives third-party clients standard access.
3. Under `https://kin.example/ns/jmap/delivery` expose immutable, server-set Email properties `deliveredTo: String|null` (same name and type as Cyrus, value = `originalRecipient`), `envelopeFrom: String|null`, and filter `deliveredTo: String` plus sort option `deliveredTo` in `emailQuerySortOptions`.
4. Bcc case: this is the only place the recipient learns which of their addresses a Bcc reached; never expose another recipient's envelope address in a shared mailbox copy.

### 9.4 Snooze

Standard pieces: mailbox role `snoozed` and keyword `$new` are registered by RFC 9979, which states that the role only names the storage location and does not define the mechanism `[V rfc9979.txt §7.7, §8.1]`. The mechanism lives in the expired, parked `draft-ietf-extra-email-snooze-00`: capability `urn:ietf:params:jmap:mail:snooze`; Email property `snoozed: SnoozeDetails|null` with `SnoozeDetails {until: UTCDate, moveToMailboxId?: String, setKeywords?: String[Boolean]}`; at `until` the server moves the email out of the snoozed mailbox to `moveToMailboxId` or the inbox and applies the keyword changes `[V draft-ietf-extra-email-snooze-00.txt §2, §4]`. Cyrus implements `snoozed` and a `snoozedUntil` sort `[V cyrus jmap_mail.c:241-248,9142-9150]`.

Design: implement exactly those semantics and shapes, but advertise them under `https://kin.example/ns/jmap/snooze` because the IETF URN is unregistered and its draft is parked. Create the `snoozed`-role mailbox lazily. On wake set `$new` and bump nothing else (ids and `receivedAt` are immutable). The draft's "immutable, replace the copy" rules exist for IMAP UID semantics; without an IMAP store treat `snoozed` as a normal mutable property `[A]`.

### 9.5 Pin

No pin concept exists in JMAP. Fastmail's "pin" is `$flagged`: the jmap.io guide treats `$flagged` as a virtual mailbox precisely so "pinned on top" and "pinned only" queries are fast `[V jmapio-server-implementation-guide.txt]`. Standard query support: sort comparator `{"property": "hasKeyword", "keyword": "$flagged", "isAscending": false}` or `someInThreadHaveKeyword` ahead of `receivedAt` `[V rfc8621.txt:2738-2783]`. Flag colours: `$mailflagbit0..2` `[V rfc9979.txt §3]`.

Design: pin = `$flagged`. If the product needs "starred" and "pinned" as separate ideas, add one vendor keyword (lower-case, for example `$pinned`), register it as "limited use", and reuse the same comparator. Alternative of a vendor Boolean property loses: keywords already patch, sync, sort and filter everywhere.

### 9.6 Labels versus folders

JMAP models both with one type: an Email is in one or more Mailboxes, ids do not change on move, and `maxMailboxesPerEmail` says whether multi-membership is allowed `[V rfc8621.txt:271-276,481-483,1331-1337]`. `null` gives Gmail-style labels; `1` gives IMAP-style folders. Clients cope with both (aerc has an explicit labels mode `[V]`).

Design: `maxMailboxesPerEmail: null`. "Move" in the UI is a patch that removes one mailbox id and adds another; "label" adds without removing. Mailbox hierarchy (`parentId`) still gives folders-in-folders. The only cost of labels is with a future IMAP gateway, where one email in three mailboxes appears as three messages.

### 9.7 Per-address mailboxes ("its default folder is the address it came in to")

Design `[A]`: at delivery put the email in a Mailbox that represents the recipient address, created on first use, **and** in the `inbox`-role mailbox (label semantics make this free). Mark address mailboxes with a vendor Mailbox property under the delivery capability, `deliveryAddress: String|null` (server-set), and group them under one parent mailbox so third-party clients show a tidy tree. Reasons: third-party clients find new mail only through `role: "inbox"` and through `EmailDelivery` push; an account whose inbox stays empty looks broken in every client in section 8. If the owner wants address folders to replace the inbox entirely, that is an owner decision (section 13) and means non-Kin clients need a per-account setting that restores inbox delivery.

Masked or per-service addresses: register nothing new; set `$maskedemail` on such mail `[V rfc9979.txt §7.5]`. If Kin later offers generated aliases, Fastmail's `MaskedEmail` type (`https://www.fastmail.com/dev/maskedemail`: `id`, `email`, `state` of `pending|enabled|disabled|deleted`, `forDomain`, `description`, `lastMessageAt`, `createdAt`, `createdBy`, `url`, create-only `emailPrefix`; methods `/get`, `/set`) is implemented by password managers already `[V fastmail.com/dev]`. Mirroring its shape under our own capability URL keeps their integration work small.

### 9.8 Scheduled send and undo send

Fully covered by RFC 8621 plus RFC 4865; no vendor extension is needed.

- Advertise `maxDelayedSend` (seconds) and `"FUTURERELEASE": ["<max-interval>", "<max-date-time>"]` in `submissionExtensions` `[V rfc8621.txt:360-390; rfc4865.txt:82-151]`.
- The client schedules by creating an EmailSubmission whose `envelope.mailFrom.parameters` contains `"HOLDUNTIL": "<date-time>"` or `"HOLDFOR": "<seconds>"`. The server sets `sendAt` and `undoStatus: "pending"`.
- Cancel or undo: `EmailSubmission/set` update `{"undoStatus": "canceled"}`; if too late, SetError `cannotUnsend`.
- Undo-send window: hold every submission for a per-account number of seconds even without HOLDFOR, keeping `undoStatus: "pending"` until release, then `final` `[A]`.
- Keep scheduled messages in a mailbox with role `scheduled` `[V rfc9979.txt §8.2]`; use `onSuccessUpdateEmail` to move the draft there and remove `$draft`; on release move it to `sent`.
- Trap: a client that omits `envelope` cannot pass HOLDUNTIL. Kin's client must always send an explicit envelope for scheduled mail. A vendor argument such as `sendAt` on create would be simpler but non-standard; do not add it.

### 9.9 Third-party extensibility ("extendable, with a good API")

Adopt `urn:ietf:params:jmap:metadata` (WG draft -05) with `supportsVendorNamespaces: true` and `supportsPrivate: true` on Email, Mailbox, FileNode, CalendarEvent, ContactCard. Plugins and skins then store their own JSON under their own domain name on existing objects, sync it through the normal methods, and need no server change. Kin's built-in features use explicit vendor capabilities (9.1 to 9.7) because they need typed validation, server-set fields and typed queries. Alternative of building a private key-value "annotations" API loses to the WG document, which Stalwart ships and Cyrus has implemented `[V IETF 127 minutes]`.

### 9.10 Summary table

| Feature | Standard pieces used | Vendor addition | Precedent |
|---|---|---|---|
| Remote content report and approval | none (client-side guidance only) | Email `remoteContent` (server-set), `remoteContentPolicy` (per-user), filters, fetch proxy | none found |
| Per-sender trust | `$istrusted` (provider-verified) | `SenderRule` type | Cyrus `trustedSender` |
| Arrival address | `Delivered-To` header (RFC 9228) via `header:` properties and `header` filter | Email `deliveredTo`, `envelopeFrom`; filter and sort | Cyrus/Fastmail `deliveredTo` |
| Snooze | role `snoozed`, `$new` | Email `snoozed {until, moveToMailboxId, setKeywords}` | parked IETF draft; Cyrus |
| Pin | `$flagged`, `hasKeyword` sort, flag-colour bits | optional `$pinned` keyword | Fastmail |
| Labels/folders | `mailboxIds`, `maxMailboxesPerEmail: null` | none | core spec |
| Per-address mailboxes | Mailbox + dual membership with inbox | Mailbox `deliveryAddress` | none found |
| Scheduled / undo send | EmailSubmission, FUTURERELEASE, `undoStatus`, role `scheduled` | none | core spec |
| Mute / follow thread, notify, unsubscribe state | `$muted`, `$followed`, `$notify`, `$canunsubscribe`, `$unsubscribed` | none | RFC 9979 |
| Plugin data | Object Metadata draft | none | Stalwart, Cyrus |

## 10. Docker image: JMAP-specific consequences

The triggering request for this workflow is that the project publishes a Docker image so people can start it and play with it easily. Protocol-level implications `[A]`:

1. **Absolute URLs.** `apiUrl`, `downloadUrl`, `uploadUrl`, `eventSourceUrl` and the WebSocket `url` are absolute. The container cannot know its public name, so one setting (public base URL) must drive all five, with a sane default such as `http://localhost:8080`, and optional derivation from `Forwarded`/`X-Forwarded-*` only when a trusted-proxy setting is on.
2. **Plain HTTP for local play.** The RFC requires HTTPS, but every local harness uses HTTP on localhost: the reference suite's Stalwart adapter targets `http://localhost:8090`, its Cyrus one `http://localhost:8080` `[V JMAP-TestSuite README]`. Offer an explicit "insecure local mode" bound to loopback by default. Browsers treat `http://localhost` as a secure context, so service workers and Web Push in the WASM client still work there, and stop working on a LAN IP without TLS.
3. **First-run seed.** For "start and play": create a demo domain, one user, default role mailboxes, a few sample messages, and print the session URL and credentials. A client is usable only after the Session lists an account with `urn:ietf:params:jmap:mail` and an `inbox`.
4. **Admin API for test harnesses.** The reference suite gets most of its value from `pristine_account`, which the Stalwart and Cyrus adapters implement by creating a user through an admin HTTP API per test `[V docs/writing-a-server-adapter.md]`. Ship such an endpoint in the image (guarded by a bootstrap admin secret) and a ready-made adapter config, so "run the conformance suite against the image" is one command in CI and for contributors.
5. **`/.well-known/jmap`** must work on the image's port without extra proxy rules, and should return 401 with both `Basic` and `Bearer` challenges.
6. **Push in a container.** EventSource and WebSocket need proxy read timeouts longer than the ping interval; document a compose file with the right proxy settings. PushSubscription needs outbound HTTPS and a persisted VAPID key pair (generate on first run into the data volume; changing it invalidates every subscription, RFC 9749 §5).
7. **Outbound SMTP is usually blocked** where people try images. Demo mode should accept `EmailSubmission` and deliver locally or to a bundled mail catcher, reporting `deliveryStatus` honestly (`delivered: "unknown"` when relayed nowhere).

## 11. Decisions and recommendations

| # | Decision | Recommendation | Strongest alternative and why it loses | Confidence |
|---|---|---|---|---|
| D1 | Protocol scope of the first release | RFC 8620, RFC 8621 (all three capabilities), RFC 8887, RFC 9404 (`Blob/upload`, `Blob/get`), RFC 9425, RFC 9670 (`Principal` read + `ShareNotification`), mail-sharing-02, RFC 9749, RFC 9979 keywords and roles, metadata-05. Then R1.x: RFC 9661, emailpush-05, RFC 9007. | "Core + mail only, extensions later": loses because sharing (the Kith integration), push for mobile clients, and quota are structural; retrofitting `shareWith`/`myRights` and per-user state after the storage schema is fixed is costly | High |
| D2 | How to ship IETF drafts that are not RFCs yet | For WG documents at or near last call (calendars, filenode, mail-sharing, emailpush, metadata, conditional) advertise the IETF URN, document the implemented revision, and track revisions in CI against Stalwart. For unstable ones (tasks-07, object-history, blobext) ship behind a vendor URL or not at all | "Vendor URL for everything until RFC": loses because no existing client would use it and Stalwart, Cyrus and their clients already use the IETF URNs; calendars is even registered at IANA already. Risk accepted: filenode changed its data model between -14 and -22 | Medium |
| D3 | Notes | Store notes as files: `FileNode` Files with `mediaType: "text/markdown"` in a Directory marked as a notebook through Object Metadata (roles are a closed IANA registry, so do not invent a role value), with pin/tags/color in metadata. Notes inherit sharing, quota, search, history and export from the files app, which ships two apps earlier. Keep property names of the PDPArchive Note schema in mind for import/export | A vendor `Note` type with standard methods modelled on the PDPArchive schema or on Cyrus' `Note` (what Fastmail does): gives a tailored API, but duplicates sharing, search, history and quota, and no other client understands it either. Revisit if the product wants block-structured notes | Medium |
| D4 | Tasks | Build the data model on JSCalendar Task semantics, expose it with the method and property names of tasks-07, but under a vendor capability URL until the WG document settles after the Task object's move out of JSCalendar 2.0 (IESG milestone 2027-03-31) | Advertise `urn:ietf:params:jmap:tasks` now: loses because the previous Tasks draft was thrown away entirely this month and the Task object itself is being re-homed; an early adopter would be pinned to a revision nobody else implements | High |
| D5 | Where built-in product features live in the API | Registered keywords and roles first; explicit vendor capabilities with typed properties and types (section 9); Object Metadata only for third-party data | Put everything in Object Metadata: loses on typing, server-set fields, query power and import/parse coverage | High |
| D6 | Arrival address | Persist the envelope recipient at delivery, stamp `Delivered-To` per RFC 9228, expose `deliveredTo` with Cyrus' name and type under our capability, plus address mailboxes with dual inbox membership | Header-only (no property): works for reading through `header:` properties but gives no indexed filter/sort and depends on parsing | High |
| D7 | Labels or folders | `maxMailboxesPerEmail: null` | `1` (folders): simpler IMAP mapping, but forbids the per-address-mailbox-plus-inbox design and Gmail-style import fidelity | High |
| D8 | Snooze, pin, scheduled send | Snooze = parked-draft shape under a vendor URL; pin = `$flagged`; scheduled and undo send = pure RFC 8621 + FUTURERELEASE | Vendor methods such as `Email/snooze` or `sendAt` on create: lose because property-patch designs sync through `/changes` for free and match existing servers | High |
| D9 | Authentication surface | Bearer access tokens (RFC 9068 JWTs from Kith) as the primary scheme; implement RFC 9728 resource metadata and the mailmaint OAuth profile (dynamic registration, PKCE, the three interoperable scopes) for third-party native clients; additionally accept JMAP capability URIs as scope names (Fastmail practice); Basic with per-client app passwords as an opt-in for legacy clients and test tools; a session without a capability when the token's scopes do not cover it | Basic-only: simplest and what the test adapters use, but NOT RECOMMENDED by RFC 8620 §8.2 and bypasses Kith's delegation model | High |
| D10 | Push transports | All three: EventSource (required by RFC 8621 §1.5 via RFC 8620 §7), PushSubscription with VAPID and RFC 8291 encryption, WebSocket push. Kin's WASM client uses WebSocket for requests and push | WebSocket only: breaks aerc-style clients and mobile background delivery | High |
| D11 | State strings and change tracking | Per account and type a 64-bit modseq; `state` = opaque encoding of (account epoch, modseq); tombstones kept >= 30 days; separate "non-count" modseq on Mailbox for `updatedProperties`; per-mailbox membership log with added/removed modseq for fast `Email/query` and `queryChanges` (the jmap.io design) | Content-hash states: cannot answer `/changes`, forcing `cannotCalculateChanges` and full resyncs | High |
| D12 | Conformance testing | CI job 1: fastmail/JMAP-TestSuite at a pinned commit against the Docker image, through a small adapter using our admin API (not vendored, because the repository has no licence). CI job 2: Rust integration tests with `jmap-client` (Apache-2.0/MIT). CI job 3: differential runs against `stalwartlabs/stalwart` for extensions the suite does not cover (filenode, metadata, emailpush). Turn the worked examples of RFC 8620/8621 into unit tests | Own tests only: loses a third party's reading of the specs across 173 files and the suite's knowledge of where the spec allows two answers | High |
| D13 | Protocol-layer code: build or reuse | Own `jmap-types`-style crate shared by server and WASM client (serde types, result-reference resolver with the `*` extension, PatchObject, capability-gated property serialization). Reuse `mail-parser`/`mail-builder` (Apache-2.0/MIT) for MIME, `calcard` (Apache-2.0/MIT) for JSCalendar/JSContact conversion, `jmap-tools` (Apache-2.0/MIT) for pointer/patch helpers if it fits. Spike crate-jmap's `jmap-server`/`jmap-mail-server` before committing | Adopt crate-jmap's server kit wholesale: attractive (all 26 mail methods' validation, MIT/Apache) but six months old, 0.x, one maintainer, few users; Stalwart's `jmap-proto` is AGPL and unpublished | Medium |
| D14 | JSCalendar and JSContact versions | Implement JSCalendar 2.0 (jscalendarbis) and accept JSContact 1.0 and 2.0 cards, emitting 2.0 | RFC 8984 (1.0) as the model: it is being obsoleted and JMAP Calendars -34 normatively references 2.0 | High |
| D15 | Ids | One-letter type prefix + lower-case base32; for Email ids a time-descending component so index order approximates newest-first (jmap.io advice); blob ids content-addressed (hash) per account | UUID strings: valid but may start with a digit and differ only by case if not normalized, both discouraged by RFC 8620 §1.2 | Medium |

## 12. Files downloaded for local grep

Directory: `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/rfc/` (shared with other research agents; the list below is what this topic fetched). All are plain text from `https://www.rfc-editor.org/rfc/rfcN.txt` or `https://www.ietf.org/archive/id/<draft>.txt`, fetched 2026-11-22.

JMAP family RFCs: `rfc8620.txt`, `rfc8621.txt`, `rfc8887.txt`, `rfc9007.txt`, `rfc9219.txt`, `rfc9404.txt`, `rfc9425.txt`, `rfc9610.txt`, `rfc9661.txt`, `rfc9670.txt`, `rfc9749.txt`, `rfc9698.txt`.

Data formats: `rfc8984.txt` (JSCalendar 1.0), `rfc9553.txt`, `rfc9554.txt`, `rfc9555.txt`, `rfc9982.txt` (JSContact 2.0), `rfc10050.txt`, `rfc10051.txt`, `rfc7986.txt`, `rfc7529.txt`, `rfc9073.txt`, `rfc9074.txt`, `rfc9253.txt`.

Mail keywords, roles, delivery: `rfc9979.txt`, `rfc5788.txt`, `rfc6154.txt`, `rfc8457.txt`, `rfc9228.txt`, `rfc8474.txt`, `rfc10080.txt`, `rfc8058.txt`, `rfc9477.txt`, `rfc5256.txt`, `rfc9051.txt`.

Dependencies of the core: `rfc6901.txt` (JSON Pointer), `rfc6570.txt` (URI templates), `rfc7493.txt` (I-JSON), `rfc3339.txt`, `rfc9457.txt` (problem details), `rfc8615.txt`, `rfc6186.txt`, `rfc6764.txt`, `rfc8246.txt`, `rfc8030.txt`, `rfc8291.txt`, `rfc8292.txt`.

Submission and reports: `rfc6409.txt`, `rfc4865.txt` (FUTURERELEASE), `rfc2852.txt`, `rfc3461.txt`, `rfc3464.txt`, `rfc8098.txt`, `rfc5429.txt`, `rfc5804.txt`.

JMAP drafts: `draft-ietf-jmap-calendars-34.txt`, `draft-ietf-jmap-tasks-07.txt`, `draft-signes-jmap-tasklists-00.txt`, `draft-ietf-jmap-filenode-22.txt`, `draft-ietf-jmap-blobext-05.txt`, `draft-ietf-jmap-conditional-03.txt`, `draft-ietf-jmap-object-history-04.txt`, `draft-ietf-jmap-emailpush-05.txt`, `draft-ietf-jmap-metadata-05.txt`, `draft-ietf-jmap-mail-sharing-02.txt`, `draft-ietf-jmap-refplus-02.txt`, `draft-ietf-jmap-smime-sender-extensions-05.txt`, `draft-melnikov-jmap-smime-sender-extensions-alt-07.txt`, `draft-atwood-jmap-updates-00.txt`, `draft-coffey-jmap-undelete-00.txt`, `draft-gulbrandsen-jmap-ai-00.txt`, `draft-ietf-jmap-essential-01.txt`, `draft-ietf-jmap-portability-extensions-01.txt`, `draft-ietf-jmap-portability-guide-00.txt`, `draft-ietf-jmap-rest-00.txt`, `draft-gondwana-jmap-imapdata-00.txt`, `draft-baum-jmap-debug-00.txt`, `draft-baum-jmap-backend-info-00.txt`.

Adjacent drafts: `draft-ietf-calext-jscalendarbis-23.txt`, `draft-ietf-calext-jscalendar-icalendar-30.txt`, `draft-ietf-calext-icalendar-jscalendar-extensions-10.txt`, `draft-ietf-calext-rfc9555bis-03.txt`, `draft-ietf-calext-jscontact-cryptographic-key-01.txt`, `draft-loffredo-calext-jscontact-eai-01.txt`, `draft-ietf-calext-vcard4-bis-01.txt`, `draft-ietf-extra-email-snooze-00.txt`, `draft-ietf-mailmaint-oauth-public-08.txt`, `draft-ietf-mailmaint-pacc-04.txt`, `draft-ietf-mailmaint-autoconfig-07.txt`, `draft-ietf-mailmaint-pdparchive-03.txt`, `draft-ietf-mailmaint-imap-objectid-bis-08.txt`, `draft-gondwana-email-big-files-01.txt`, `draft-degennaro-mta-hooks-02.txt`.

Registry and guidance snapshots (not RFCs): `iana-jmap-registries-2025-05-02.xml`, `iana-imap-jmap-keywords-2026-06-01.xml`, `iana-imap-mailbox-name-attributes-2026-06-01.xml`, `jmapio-server-implementation-guide.txt` (text of `https://jmap.io/server/`), `ietf127-jmap-minutes-2026-11-19.txt`.

Working files (API dumps, errata pages, slide PDFs, the test-suite tarball, READMEs) are in `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-jmap/`.

## 13. Assumptions, risks, open questions

### Assumptions made (no questions were asked)

- Kin has no IMAP gateway in the first releases; advice that exists only for IMAP coexistence (immutable snooze copies, `\Deleted`, OBJECTID alignment, JMAPACCESS) is deprioritized.
- Kith can act as an OAuth authorization server with dynamic client registration and can evaluate per-object rights fast enough to compute `myRights` on every `/get`.
- The project controls a domain under which vendor capability URLs can be published; `kin.example` is a placeholder.
- "First release" means the mail app only, following the owner's app order.

### Risks

1. Calendars: JSCalendar 2.0 is still moving (Task removal decided three days ago; documents being merged during last call). Anything built on -34/-23 will need a revision pass before the RFCs appear.
2. Tasks: the draft was replaced this week and its object model has no stable home.
3. FileNode: changed shape substantially between -14 and -22; depends on blobext and metadata for optional parts; blobext's scope is contested. Stalwart and the clients built for it are on -17.
4. `fastmail/JMAP-TestSuite` has no licence; depending on it in CI is fine in practice but it cannot be redistributed in our repository or image without clarification.
5. Client ecosystem: the JMAP client population is real but small and Stalwart-centric; Thunderbird, K-9 and Apple Mail do not speak JMAP. A product that is JMAP-only depends on its own client for most users.
6. Several clients (Bulwark, ihasmail) lean on Stalwart-specific behaviour under `urn:stalwart:jmap`; "works with Stalwart" does not imply "works with any conformant server".
7. Server-side enforcement of remote-content blocking is impossible for third-party clients that render raw `bodyValues`.
8. Unregistered IETF URNs in the wild (`websocket`, `calendars:parse`, `contacts:parse`, `mail:share`, `emailpush`, `filenode`, `metadata`): clients key on them anyway; a later registration could differ in detail.
9. Reported-but-unverified errata (6603 to 6607) reflect the spec editor's intent; implementations differ on whether `core` must be in `using`.
10. Details in section 8 marked `[R]` or taken from search summaries (Thunderbird roadmap, Ltt.rs and Twake authentication, James vendor capability names) were not read from primary sources today.

### Open questions for the project owner

1. Should mail land **only** in the per-address mailbox, or in both that mailbox and the inbox? The first breaks every third-party JMAP client's idea of an inbox unless a per-account switch exists.
2. Is the project licence compatible with AGPL dependencies? This decides whether `sieve-rs` is usable for RFC 9661 or a Sieve engine must be written or found elsewhere.
3. Which domain will host vendor capability URLs and their specification pages?
4. Is "pin" the same thing as "flag/star" in the product, or a separate state?
5. Notes: plain Markdown documents (fits the files approach) or block-structured, database-like notes (argues for a dedicated type)?
6. Is third-party client support a goal for the first release (which pulls in Basic/app passwords, CORS, EventSource, the OAuth profile) or only Kin's own WASM client?
7. Should remote content, once approved, be fetched through a Kin proxy (privacy, cacheable, one enforcement point, server bandwidth) or directly by the browser?
8. Does multi-tenancy mean one JMAP account namespace per tenant domain with tenant-scoped Principals (recommended: `Principal/query` never crosses tenants), or cross-tenant sharing as well?
9. How long must change history be kept? RFC 8620 suggests answering `/changes` for states up to 30 days old; object-history-style undelete would need a longer, user-visible retention policy.
