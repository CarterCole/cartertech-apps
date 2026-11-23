# Kin: product scope and priority order

Research report, 2026-11-22. Topic: what the suite should contain, in what order, and why.

## How to read this report

Every important claim carries one of three marks:

- **[V]** verified: I read the primary source in this session (2026-11-22). The source list in section 14 gives the URL or file.
- **[S]** secondary: taken from a search-engine summary or a secondary article in this session. The primary page was not read.
- **[R]** recalled from training knowledge. Not checked in this session. Treat as a lead, not a fact.

Assumptions I had to make (no questions were asked, per the brief):

1. "Kin" is the working name; "Kith" is the owner's identity and authorization system. Kith facts come from the local checkout at `/Users/carter/Code/kith` (version 0.3.0, Apache-2.0), read-only [V].
2. The licence of Kin is Apache-2.0 (the brief says so in item 9 of the topic list).
3. "Multi-tenant" means one deployment hosts several organizations, each with its own domains, users, policies and branding, isolated from each other.
4. "First usable release" means: one person or a small organization can move a real domain's mail to it and work in the web client every day. It does not mean feature parity with Gmail.
5. Protocol detail (SMTP, DKIM, JMAP method semantics), storage layout, the WASM client stack and the Kith integration are other agents' topics. This report states product requirements on them and stops there.

## 0. Summary of findings

- **The owner's order is nearly right. Two changes are needed.** Usage evidence puts mail first by a wide margin, then files and calendar at about the same level, then contacts and notes, then tasks last (section 4). Contacts cannot wait until fifth place, because mail compose, sender trust and remote-content approval all need an address book. Tasks should be last, not fourth: it is the least used app in every data set I found, and its standard is being rewritten this month.
- **The admin console, search and the first-run wizard are part of the mail release, not later apps.** Stalwart, mailcow, Mailu, Mox and Mail-in-a-Box all have a web admin; docker-mailserver and Maddy have none, and their documentation sends the user to a shell for every account.
- **The Docker image is the on-ramp, and it has to work without DNS.** 90.5% of container-using self-hosters use Docker; 85.6% of self-hosters avoid running email at all (selfh.st 2026, n=6,221) [V]. A "play" mode that needs no domain, no port 25 and no TLS is the difference between being tried and being bookmarked.
- **The closest competitor is Stalwart 1.1 plus the Bulwark webmail.** Both are AGPL-3.0. Stalwart keeps multi-tenancy, branding, account undelete, SCIM and a dashboard in a paid edition; compliance is a paid add-on [V]. It ships no webmail of its own [V]. An Apache-2.0 suite with multi-tenancy in the open core, a first-party web client and Kith-driven sharing occupies a position nobody holds today.
- **Standards status decides part of the order.** JMAP Mail and Contacts are RFCs. JMAP Calendars is at draft 34 with JSCalendar 2.0 in last call. JMAP FileNode is at draft 22 with "more work happening". Tasks was voted out of JSCalendar at IETF 127 on 2026-11-19 and a new task-list draft appeared the day before [V]. No standard exists for notes [V].

## 1. Zoho Mail suite and Zoho Workplace

### 1.1 What the two inspiration pages say

**https://www.zoho.com/mail/** [V]

| Element | Concrete content |
|---|---|
| Positioning | "Custom domain email hosting with award-winning spam protection, enterprise-grade encryption, and 24×7 support. Trusted by 550,000+ businesses worldwide." |
| Three problems it claims to solve | Unreachable support (answer: human support by email, phone, chat). No control over data location (answer: pick from 10+ data centres). Inflating costs (answer: mix plans per seat). |
| Proof points | 99.9% uptime SLA; 10+ data centres; in business since 1996; 24x7 support on paid plans; a list of compliance badges. |
| Feature blocks | Custom `@yourcompany.com` email with "SPF, DKIM, BIMI, and DMARC ... all built in". Native desktop and mobile apps with offline access. Spam and phishing blocker. TLS, S/MIME, AES-256 at rest. Admin: role-based access, custom security policies, audit logs, eDiscovery. Retention, backup, recovery. AI: draft replies and thread summaries ("Zia"), and "Connect Zoho Mail to AI apps via Zoho Mail MCP". |
| "Go live in 3 steps" | 1. Choose a plan. 2. Connect your domain: "Register a new domain through Zoho, or connect your existing domain with guided DNS setup." 3. Migrate: a free tool moves "emails, contacts, and calendars from Google Workspace, Microsoft 365, or any IMAP provider"; a migration handbook covers "setup, data transfer, user onboarding, and hybrid-migration options". |
| FAQ | SPF, DKIM, DMARC "built in and configurable from the admin console". Offline use in native apps. |

The landing page is organized around three things the owner also asked for: a custom domain with guided DNS, migration, and an admin console. Zoho now also sells an MCP connection on its front page.

**https://www.zoho.com/mail/mailsuite-apps.html** [V]

- Page title: "Zoho Mail - Email with Calendar, Tasks, and Notes". Meta description: "feature packed business email with contacts, calendar, tasks, notes, and bookmarks".
- Section order on the page: Mail, Calendar, ToDo, Notes, Contacts.
- Headline: "Calendar, ToDo, Notes, and Contacts bundled with your inbox."
- The one integration statement: "Contextually create events, tasks, and notes from any content in an email or from posts."

| App | What the page says it does |
|---|---|
| Calendar | Create and track events. "Smart Add": type the occasion, date and time and the event is created. Colours per event. Reminders by email or popup. |
| ToDo | Tasks and sub-tasks, due dates and deadlines, notifications and email reminders. One-time and recurring tasks in a group. Assign a group member by @mention. |
| Notes | Sticky notes in a chosen colour. Create a note by hand or from selected text in an email. Insert pictures and attachments. Share a note as an email. |
| Contacts | One place for contacts. Organization address book. Auto-fill when composing. |

### 1.2 Every app in the Zoho Mail suite and Zoho Workplace

Sources: the features, Streams, mobile, ToDo, Workplace and pricing pages, and three help pages [V]. "In mail" means the app lives in the mail web app's left-hand switcher.

| App | What it does | How it is tied to the rest |
|---|---|---|
| **Mail** | Webmail with custom domains, email and domain aliases, groups, filters, advanced search, out of office, signatures, scheduled send, share drafts, "Scrub" (bulk archive by rule), "watch mail" (reminder on a thread), attachment viewer, email recall, mail merge, huge attachments (250 MB to 1 GB by plan), S/MIME, PGP. | The host of every other mail-suite app. An email or a selection inside it can become an event, a task or a note. |
| **Streams** | A team "wall" inside mail. Share an email with people or a group by @mention and discuss it in comments instead of forwarding. Like, comment, private comment. Post tasks, events and notes to the wall. Start a group chat or group email from a post. | The collaboration layer over mail, tasks, notes and calendar. Has its own mobile app. |
| **Calendar** | Events, Smart Add, reminders, group calendars, resource booking, appointment scheduling (a public request form), device sync. | In mail. Events created from email content. Mobile: inside the Zoho Mail app and a separate Zoho Calendar app. |
| **ToDo** | Tasks, subtasks with their own assignees, priorities, labels and categories, start and due dates, reminders, recurring tasks (daily, weekly, monthly, yearly), group tasks, board and list views, attachments under 10 MB. "Unified view" pulls tasks from Mail, CRM, Projects, People and Connect. | In mail. "Add mail as a task" and "Link task to mail" are named plan features. |
| **Notes** | Personal notes, group notes, sticky notes shown when the mailbox opens, share notes, attachments, reminders on a note, comments and invitees on a note. | In mail. "Add Mail as Notes" and "Link Note to Mail" are named plan features. Mobile access is through the Streams app. |
| **Contacts** | Personal contacts, organization address book, autofill. A "Card Scanner" mobile app saves a business card into contacts. | In mail. |
| **Bookmarks** | Save URLs with title and description, collections, tags, reminders, share to a group. Browser extensions for Chrome and Firefox. | In mail. Has a REST API module. |
| **Admin console** | See 1.3. | Separate web app (`mailadmin.zoho.com`) and a Mail Admin mobile app (password reset, storage, mail moderation). |
| **eProtect / eDiscovery** | Default and custom retention policies, investigations, searches across the organization or chosen accounts, holds that override policy, exports, audit log of every action in the portal. | Mail Premium and Workplace Professional only. Retention storage is counted separately (50 or 100 GB per user). |
| **WorkDrive** | Files: team folders, 10 GB upload limit, preview of "200+ file formats", content search, external links with password and expiry, several links per file, sub-folder sharing, desktop sync for Windows, macOS and Ubuntu, admin dashboard. | Workplace plans only. Mail-only plans say "File storage N/A". |
| **Writer, Sheet, Show** | Document, spreadsheet and presentation editors. | Workplace plans only. |
| **Cliq** | Chat, channels, calls. | Free edition in every plan, full edition in Workplace. |
| **Meeting** | Video meetings. | Workplace plans. |
| **Connect** | Intranet: forums, groups, town halls. | Workplace Professional. |
| **Vault** | Password manager. | Workplace plans. |
| **Directory** | SSO, MFA, provisioning, conditional access. | All paid plans. |
| **CPaaS (Email)** | Transactional mail over SMTP or API, analytics, suppression list, webhooks. | All paid plans. |
| **Trident** | Native desktop app for macOS and Windows: mail, calendar, chat, calls, meetings. | All paid plans. |
| **Developer Space** | Extensions ("eWidget" apps in a right-hand panel), REST API, Connectors (stored OAuth to third parties), incoming and outgoing webhooks. | Inside mail settings. Extensions are published through Zoho Marketplace. |

What a plan contains tells you what Zoho thinks a mail buyer needs [V]:

| Plan | Mail | Calendar | ToDo, Notes, Contacts, Bookmarks | Files | Office editors | Compliance |
|---|---|---|---|---|---|---|
| Mail Free (5 users, one domain, web and mobile only, no IMAP/POP/ActiveSync) | 5 GB | yes | yes | no | no | no |
| Mail Lite | 5 or 10 GB | yes | yes | no | no | no |
| Mail Premium | 50 GB | yes | yes | no | no | retention, eDiscovery, S/MIME |
| Workplace Standard | 30 GB | yes | yes | 100 GB per team | yes | no |
| Workplace Professional | 100 GB | yes | yes | 1 TB per team | yes | retention, eDiscovery |

Reading: the minimum Zoho bundle is mail + calendar + tasks + notes + contacts. Files and editors are the step up. Compliance is the premium tier.

### 1.3 The Zoho admin console, item by item

From https://www.zoho.com/mail/admin-console.html [V].

| Area | Functions |
|---|---|
| Dashboard | Traffic statistics, user summary, storage report, security status, plan and licence overview. |
| Domains | Add several domains, hosting status, MX, SPF, DKIM, BIMI records, domain aliases, catch-all address, domain-wide disclaimer (footer), buy, renew or transfer a domain. |
| Users | Add by hand or CSV import, aliases, admin-set signatures and vacation responders, delegate one mailbox to another user. |
| Groups | Group addresses and shared inboxes, moderators, who may send to the group, per-group anti-spam. |
| Spam control | SPF, DKIM, DMARC, DNSBL verification with reject or quarantine. Spam patterns. Allow and block lists by sender, domain, IP. Quarantine with admin release. Custom inbound and outbound rules. Spam reports. |
| Security and compliance | Threat protection, password policy, suspicious-login alerts, banners on matching mail ("smart alerts"), SAML, retention, mobile device management, SIEM export, eDiscovery search, data subject requests. |
| Organization | Custom login URL such as `mail.yourcompany.com`, logo on the login page and in the console, organization profile, welcome templates, announcements. |
| Reports | Mailbox, compliance, suspicious-login and traffic reports, scheduled delivery. |
| Admin roles | Super admin, admin, custom roles and privileges. A toolkit for port checks, header analysis and domain lookups. |
| Migration | Mail, contacts, calendars, files. Routing models: "Split, Dual, or Split+Dual delivery". |

### 1.4 Zoho migration facts worth copying

From https://www.zoho.com/mail/migration/ [V]:

- Three paths: one-click for Google Workspace, Microsoft 365, Exchange and Amazon WorkMail; server-to-server over IMAP or POP for anything else; a downloadable wizard for local PST and EML files.
- Transfers: mail with folder structure, read status, contacts, calendars, tasks and notes. Does not transfer: provider labels with no equivalent, add-ons, filters and rules, vacation responders, signatures.
- Re-running is safe: "Zoho Mail de-duplicates; nothing is copied twice." Selective by folder, user and date range.
- Speed guidance: "Roughly 15 minutes per gigabyte per mailbox", in batches of about 10 users.
- Coexistence: "Split delivery routes mail for specific users or domains to each provider ... Dual delivery sends a copy to both ... Most organizations run one of these for a week or two".
- The seven-step order they teach: plan and domain, users, split or dual delivery, run migration, check reports, point MX, then SPF, DKIM and DMARC.

### 1.5 Integration patterns in Zoho that Kin should adopt

1. One app switcher in the mail window for mail, calendar, tasks, notes, contacts (and files). The apps are views of one account, not separate products.
2. "Create from email": an event, a task or a note from a message or from selected text, with a link back to the message.
3. Share an email or a draft with a person or group and discuss it in place. This replaces forwarding. It needs the sharing model of section 7.
4. Folder sharing with three levels: Read, Write, Delegate [V].
5. An attachment viewer that lists every attachment by type.
6. An organization address book that feeds autocomplete.
7. A right-hand panel as the one place where extensions render.
8. Admin as its own surface with roles, not a settings tab.

## 2. The other suites

### 2.1 Hosted suites, briefly

| Suite | Apps it lists | Notable for this project | Mark |
|---|---|---|---|
| **Google Workspace** | Product menu order: Gmail, Drive, Meet, Chat, Calendar, Tasks, Admin Console, Docs, Sheets, Slides, Forms, Sites, Keep, Gemini, Gemini Notebook, Studio, Vids, Pics, AppSheet, Voice. Management: Admin, Endpoint, Vault, Work Insights. | Google's own menu puts mail first and files second. A Gmail MCP server exists with per-tool quota costs. Gmail API quotas were cut for new projects on 2026-05-01 (section 8). | [V] |
| **Microsoft 365** | Outlook, Word, Excel, PowerPoint, OneNote, Teams, OneDrive. Business Basic: 50 GB mailbox with custom domain, 1 TB OneDrive per user. | Exchange Web Services is being blocked in Exchange Online from 2026-10-01; Graph is the only supported route for import. | [V] |
| **Fastmail** | "All plans include Email, Calendar, Contacts, Files." Individual plan: 50 GB for mail, calendar and contacts plus 10 GB for files, $5 a month paid yearly. | The JMAP reference vendor. Mail features it sells: Masked Email, undo send, scheduled send, pin, snooze, private memos on messages, mute, rules, offline, "folders or labels", light and dark themes with a colour choice, multi-level undo. No plugin system ([R] for that last point). | [V] |
| **Proton** | Mail, VPN, Drive, Pass, Lumo AI, Meet, Calendar, Docs, Sheets, Authenticator, Wallet; Standard Notes and SimpleLogin "powered by Proton". "Proton Workspace" is the business bundle. | "Over 100 million people and businesses have signed up." Tracker blocking is on by default: known trackers removed, other remote images loaded through a proxy, tracking parameters stripped from links, a badge counts what was blocked. Easy Switch imports and then keeps syncing from Gmail. | [V] |
| **Tuta** | Mail, Calendar, Contacts. | End-to-end encryption with post-quantum algorithms. Custom domains. The home page lists no files app. | [V] |
| **mailbox (mailbox.org)** | Mail, Drive, Meet, Office. Light plan (1 EUR): 2 GB mail, calendar and address book. Standard (4 EUR): 20 GB mail, 10 GB Drive, Office, Meet. | The cheapest tier is mail + calendar + contacts. Files arrive one tier up. Same shape as Zoho. | [V] |
| **Infomaniak kSuite** | Mail, kMeet, kChat, Calendar, Contacts, kPaste, kDrive, Docs, Grids, Points, SwissTransfer, Euria AI, "Custom Brand". | Branding is sold as a product. | [V] |
| **Thundermail (Thunderbird)** | Email, Calendar, Contacts, plus Appointment (booking links) and Send (encrypted large files). $6 a month: 30 GB mail, 60 GB Send storage, 15 addresses, 3 custom domains. Beta by waitlist. | A mail-first bundle whose two add-ons are booking pages and large-file transfer, not a drive. | [V] |
| **HEY** | Mail, Calendar. | Blocks trackers and names the sender who is tracking. Now advertises a CLI, a TUI and agent access. | [V] |

### 2.2 Open-source suites and new entrants

| Project | What it is | Licence | Mark |
|---|---|---|---|
| **Nextcloud Hub** ("Hub 26 Summer", server 35) | Files, Talk, Groupware (Calendar, Contacts, Mail client for external servers), Office ("powered by Euro-Office"; Collabora Online; Thinkfree), Assistant, Flow, Tables, Roundcube. Claims "100% copyleft licensing, no open core tricks." | AGPL-3.0 | [V] |
| **CryptPad** | End-to-end encrypted office suite: Rich Text, Code/Markdown, Document, Presentation, Form, Kanban, Whiteboard, Diagram, plus Drive, Calendar, Teams (a Sheet app also exists [R]). | AGPL-3.0 | [V] |
| **OpenCloud** (descends from ownCloud Infinite Scale [R]) | File management, sharing and collaboration. Go. 6.4k stars; repository created 2025-01-10. | Apache-2.0 | [V] |
| **La Suite Messages** (French state) | "Collaborative inbox": own Python MTA, Django backend, shared mailboxes and shared threads, mbox and IMAP import, OIDC for every account, "No POP3 or IMAP client support, by design", "JMAP-inspired data model". | MIT | [V] |
| **La Suite Docs / Drive** | Collaborative documents (17.0k stars); file sharing. | MIT | [V] |
| **openDesk** (German state) | Calendar, Chat, Contacts, Docs, Email, File storage, IAM, Knowledge, Notes, Projects, Tasks, Video calls, assembled from existing projects. | mixed | [V] |
| **Stalwart** 1.1.1 | Mail and collaboration server in Rust: JMAP Mail, Sieve, Calendars, Contacts, File Storage, Sharing; IMAP4rev2, POP3, SMTP, CalDAV, CardDAV, WebDAV. Web admin and account portal. No webmail. | AGPL-3.0 + proprietary enterprise licence | [V] |
| **Bulwark** | "Webmail for Stalwart Mail Server": mail, calendar, contacts, files over JMAP. Node.js container, or static "Lite" build. Plugins and themes from a directory (32 plugins, 1 theme). 6,665 instances have reported at least once. Repository created 2026-03-13. | AGPL-3.0 | [V] |
| **Euro-Office** | Fork of ONLYOFFICE started by Nextcloud and IONOS; first stable release June 2026. | AGPL-3.0 | [S] |

### 2.3 Self-hosted mail stacks: the installation experience

All versions, commands, ports and volumes below were read from each project's own documentation or repository today [V].

| Stack (latest release, licence) | Commands to a running server | Containers and image | Ports | Volumes | First-run experience | Web admin / webmail | Minimum RAM |
|---|---|---|---|---|---|---|---|
| **Stalwart** v1.1.1 (2026-11-16), AGPL-3.0 + SELv2 | 3: two `docker volume create`, one `docker run ... stalwartlabs/stalwart:v1`. Then `docker logs` to read a temporary password, a wizard, and `docker restart`. | 1 container. Image on Docker Hub and GHCR, amd64, arm64, ARMv7, ARMv6, Debian or `-alpine`. Health check at `/healthz/live`. | 25, 465, 993, 995, 4190, 443, and 8080 bound to 127.0.0.1 for setup | `/etc/stalwart` (config.json), `/var/lib/stalwart` (data) | "Bootstrap mode": serves only a 5-screen wizard on plain HTTP port 8080 (identity, storage, directory, logging, DNS management). Every field has a default; only hostname and domain must be typed. A restart is required. The admin UI then answers only on `https://<hostname>/admin`. The UI and spam rules are downloaded from GitHub on first start. | Admin yes. Webmail no. | not stated |
| **mailcow** 2026-11b, GPL-3.0 | 6 after Docker is installed: `apt install` prerequisites, `git clone`, `./generate_config.sh`, edit `mailcow.conf`, `docker compose pull`, `docker compose up -d`. | 18 services in one Compose file: unbound, MariaDB, Redis, ClamAV, Rspamd, PHP-FPM, SOGo, Dovecot, Postfix, postfix-tlspol, memcached, nginx, acme, netfilter, watchdog, dockerapi, olefy, ofelia. | 25, 80, 110, 143, 443, 465, 587, 993, 995, 4190 | Docker named volumes | `https://${MAILCOW_HOSTNAME}/admin`, default login `admin` / `moohoo`. | Admin yes. Webmail yes (SOGo, with calendar and contacts). | 6 GiB + 1 GiB swap; 20 GiB disk |
| **Mailu** 2024.06.72, MIT | 4 to 5: generate `docker-compose.yml` and `mailu.env` with the web setup utility, `mkdir /mailu`, `docker compose up -d`, `flask mailu user add`, `flask mailu admin add`. | Several services, chosen in the setup utility (count not verified). | the usual mail and web ports, by selection [R] | one host directory, `/mailu` | A hosted configuration generator, then CLI to create the admin. The command prints a one-time setup link to set a password or register a passkey. | Admin yes. Webmail optional (Roundcube or SnappyMail [R]). | 1 GB + 1 GB swap; 3 GB with ClamAV |
| **docker-mailserver** v17.0.0 (2026-11-05), MIT | 4: `wget compose.yaml`, `wget mailserver.env`, `docker compose up -d`, `docker exec -ti mailserver setup email add user@example.com`. | 1 container (`ghcr.io/docker-mailserver/docker-mailserver`). | 25, 143, 465, 587, 993 | 4 bind mounts: mail-data, mail-state, mail-logs, config | No UI. "You have two minutes" to add the first account or the container restarts. TLS, DKIM and DNS are separate manual steps. | Neither. | not stated |
| **Mail-in-a-Box** v77 (2026-09-26), CC0 | 1 on a fresh Ubuntu 22.04 machine: `curl -s https://mailinabox.email/setup.sh \| sudo -E bash`. Not a container. | none | 22, 25, 53 (tcp and udp), 80, 443, 465, 993, 995, 4190 | `$STORAGE_ROOT` on the host | Console questions (email address, hostname, password). Wants to be the authoritative DNS server: two glue records `ns1.box.<domain>` and `ns2.box.<domain>` at the registrar. Control panel at `https://<ip>/admin` with a certificate warning and a status-check page. The guide says "you cannot modify the box after installation". | Admin yes. Webmail yes (Roundcube); Nextcloud for contacts and calendar. | 512 MB (1 GB recommended) |
| **Mox** v0.0.17 (2026-08-19), MIT | 2 to 3: `useradd`, download the binary, `./mox quickstart you@example.com`. | Single Go binary. A Docker image exists but is "not recommended" and needs host networking. | 25, 465, 587, 993, 143, 80, 443 [R for the exact list] | `config/`, `data/` | The quickstart writes config files, generates passwords, runs DNS checks and prints every DNS record to add, plus a systemd unit. `mox localserve` runs a complete local instance on the standard ports + 1000 with no privileges, accepts all mail, for testing. | Admin yes. Webmail yes (early; plain-text compose). | not stated |
| **Maddy** v0.9.8 (2026-11-19), GPL-3.0 | 2: `docker volume create maddydata`, `docker run -e MADDY_HOSTNAME -e MADDY_DOMAIN ... foxcpp/maddy:0.7`. The docs (which still show the 0.7 tag) add: "It will fail on first startup. Copy TLS certificate to /data/tls/fullchain.pem ... Run the server again." Accounts: `maddy creds create` and `maddy imap-acct create`. | 1 container. | 25, 143, 465, 587, 993 | `/data` | None. Config file. | Neither. | not stated |
| **iRedMail** (no tagged releases on GitHub), GPL-3.0 | 3 on a fresh Debian or Ubuntu machine: install `gzip dialog`, unpack the tarball, `bash iRedMail.sh`. Not a container. | none | 25 and the usual mail and web ports | `/var/vmail` by default | A text-mode dialog: storage path, account backend (OpenLDAP, MariaDB, PostgreSQL), first domain, admin password, optional components (Roundcube, SOGo, Fail2ban). The install page opens by recommending "iRedMail Enterprise Edition" and the "iRedMail Easy" deployment and support platform. | Admin yes (basic free panel [R]). Webmail yes. | 4 GB |
| *Poste.io* (for comparison; proprietary, free and Pro images) | 1: `docker run --net=host -v /your-data-dir/data:/data -h mail.example.com -t analogic/poste.io`. | 1 container. 26.5 M Docker Hub pulls. | host networking | `/data` | Web wizard on first visit [R]. | Both [R]. | not stated |

Docker Hub pull counts today, as a rough measure of how much the container route is used [V]: `nextcloud` 1,046,693,754; `collabora/code` 126 M; `onlyoffice/documentserver` 104 M; `analogic/poste.io` 26.5 M; `roundcube/roundcubemail` 23.4 M; `nextcloud/all-in-one` 16.3 M; `mailserver/docker-mailserver` 12.7 M; `opencloudeu/opencloud-rolling` 4.4 M; `stalwartlabs/stalwart` 3.7 M; `foxcpp/maddy` 0.56 M. mailcow and Mailu publish on GHCR, which shows no counts.

GitHub stars today [V]: docker-mailserver 19.8k, Stalwart 16.1k, Mail-in-a-Box 15.5k, mailcow 13.9k, Mailu 7.6k, Maddy 6.1k, Mox 6.0k, iRedMail 1.9k.

### 2.4 What people praise and complain about

Quotes are from Hacker News threads of 2025 and 2026, read through the Algolia API today [V]. They are individual opinions, not survey results.

| Stack | Praise | Complaints |
|---|---|---|
| Stalwart | "one process instead of postfix plus dovecot plus rspamd glued together with my own mediocre unit files". "I have auto dns configured and let stalwart handle all the dns stuff. Never had any issues." "JMAP is a must-have for me now." Storage is pluggable; it "works incredibly well in Docker". | "Can't wait for webmail next!" "I just wish there would be more pure JMAP email clients." "The documentation needs a lot of work, especially since a lot of it is outdated" (2025). Reverse-proxy and certificate hand-off confused several people. "Stalwart is very corpo, hard to configure" (2026-11). Wanted features sit in the paid edition: "I can't justify paying $50/year for those". Outside contributions are limited to bug fixes and translations by vouched contributors (README) [V]. |
| mailcow | "just install mailcow via docker. The hard bits usually involve setting DNS up correctly". "handles DKIM/DMARC perfectly". | Weight: "Mailcow and miab push a huge stack onto you in a way that feels hard to modify". 6 GiB RAM minimum and no support for NAS devices, LXC or OpenVZ (docs) [V]. Host firewalls conflict with Docker's rules (docs) [V]. |
| Mail-in-a-Box | "a good admin panel". "I haven't done any maintenance for at least 3 years". | Tied to one Ubuntu release and a dedicated machine; takes over DNS; cannot be customized (docs) [V]. One commenter who appears to maintain it calls it "a maintenance headache". |
| docker-mailserver | "one of the very few options that were actually easy to administer". "Documentation is very very clear". | No UI at all. Slow release cadence was noted in mid-2026 (v16 then followed in August, v17 in November) [V]. |
| Mailu | "as long as you do the SPF and DKIM things, it seems to work pretty well". | One user: "deployed stalwart as my replacement for mailu and iv never had such an easy time". Stable branch is still named 2024.06 [V]. |
| Maddy | "instead of suffering through postfix". | "I believe it's not maintained anymore" (February 2026; releases resumed, v0.9.8 on 2026-11-19 [V]). First start fails until a certificate is copied in (docs) [V]. |
| Mox | Quickstart prints every DNS record; "perfect deliverability" reported by one long-time user. | Version 0.0.x; Docker discouraged by the author; JMAP and CalDAV are still on the roadmap [V]. |
| iRedMail | A known, scriptable installer. | "Free iredmail version is very basic, barely useful". |
| All of them | | Deliverability dominates every thread: blocked port 25, IP reputation, mail landing in spam. The common workaround: receive yourself, send through a relay. "I delegate the sending part to a bigger third party. The MX still points to a server I control." |

Background numbers: among the Tranco top-1M domains with MX records, self-run mail servers fell from 44.6% in 2016 to 22.4% in July 2026, while Google Workspace (21.8%) and Microsoft 365 (16.8%) together receive mail for 38.6% (RIPE Labs, 2026) [V]. Of 458,467 domains that publish DMARC, 46.9% enforce it; the most common record, on 58,064 domains, is `v=DMARC1; p=none;` [V].

### 2.5 Lessons for Kin's own installation

1. **One process and one image is the praised shape.** The 18-container design draws the "huge stack" complaint and a 6 GiB memory floor.
2. **A wizard with defaults beats a config generator.** Stalwart asks for two values. mailcow, Mailu and docker-mailserver hand the user files to review or edit.
3. **Print the DNS records and check them.** Mox, Stalwart and Mail-in-a-Box generate every record; Mox and Mail-in-a-Box also check them. docker-mailserver and Maddy leave DKIM and DNS as separate manual steps.
4. **The public URL is the classic trap.** Stalwart's admin refuses to sign in on any address but `https://<hostname>`; OpenCloud needs `OC_URL` reachable from both browser and container [V]. Kin with Kith as an OIDC issuer will have the same problem and must make one setting, the public URL, drive everything.
5. **Offer an outbound relay field in the wizard.** It is the one thing that makes self-hosted sending work for people with blocked ports or cold IPs.
6. **A local test mode exists in only one stack (Mox `localserve`), and Bulwark has a hosted demo on sample data.** Neither is a one-command, zero-configuration container. That gap is Kin's opening.
7. **Never ship a default password.** mailcow still documents `admin` / `moohoo`. Stalwart and Mailu print a one-time secret or link.
8. **Do not download parts of the product at first start.** Stalwart fetches its web UI from GitHub and fails with a 404 behind a firewall [V].

## 3. The Docker image: product requirements

The user's request for this run is that the project "should also publish a docker image so its easy for people to startup and run or play with". This section turns that into requirements. The mechanism belongs to other agents.

### 3.1 Evidence

| Fact | Source | Mark |
|---|---|---|
| Docker is used by 90.5% of self-hosters who use containers (5,454 of 6,028); 71.9% prefer containers outright and 24.0% "depends". | selfh.st 2026 survey, 6,221 responses, published 2026-11-12 | [V] |
| 81.8% prefer "a separate containerized database for each app". | same | [V] |
| 85.6% do not self-host email. Of the 897 who do, 84.6% send, 82.5% receive, 61.2% run their own client. | same | [V] |
| 78.7% of personal setups serve five people or fewer. | same | [V] |
| 86.3% already use a custom domain for their services. | same | [V] |
| Identity providers in use: authentik 17.6%, Pocket ID 13.7%, Authelia 9.2%, Keycloak 3.5%. | same | [V] |
| MinIO's community repository is archived (last push 2026-04-24). Its community Docker images were withdrawn in October 2025. | GitHub API [V]; image withdrawal [S] | |
| The `postgresql_embedded` crate (0.22.0, 2026-10-21, licence "(Apache-2.0 OR MIT) AND PostgreSQL") installs and runs PostgreSQL from inside an application. | crates.io API | [V] |
| Kith has no Dockerfile or Compose file. Its packaging is release archives and a Homebrew formula. The hub "has no TLS of its own" and the project calls itself "not production ready". | local checkout | [V] |

### 3.2 Recommendation

Publish **one image with two entry modes**, and one Compose file.

| Mode | Command | What the user gets | What it needs |
|---|---|---|---|
| **Demo** ("play") | `docker run --rm -p 8080:8080 ghcr.io/cartercole/kin:1 demo` | A complete instance in under a minute: a sample organization with three users, a few hundred sample messages (some with tracking pixels, calendar invitations and attachments), sample files and shared folders. A banner says it is a demo. Outgoing mail is captured in a local outbox and never leaves. Sign-in is one click per sample user. | Nothing. No domain, no DNS, no port 25, no TLS, no database to provide. PostgreSQL runs inside the container and the data is discarded on exit unless a volume is mounted. |
| **Serve** (real use) | `curl -O https://.../compose.yaml && docker compose up -d` | Kin plus PostgreSQL. First visit to `http://localhost:8080` (or the public URL) opens the setup wizard through a one-time link printed in the log. | One required setting, `KIN_PUBLIC_URL`. Optional: `KIN_BLOB_STORE=s3://...`; without it blobs go to a mounted volume. |

Requirements, as a checklist:

- [ ] One image name, multi-architecture (amd64 and arm64), published to GHCR on every tagged release, with a major-version tag (`:1`), an exact tag, and no reliance on `:latest`. Stalwart's reasoning for the major tag applies unchanged [V].
- [ ] The image contains the server, the compiled web client, the admin console and the setup wizard. Nothing is downloaded at first start.
- [ ] `demo` mode is one command, takes no configuration, and makes no outbound network connection.
- [ ] `serve` mode needs only a PostgreSQL URL and a public URL. Blob storage defaults to a local directory and can be switched to S3-compatible storage. The Compose file does not include an object store by default.
- [ ] Identity: the image must start without a separately installed Kith hub. Either the hub runs inside the Kin process, or the Compose file adds it as a second service that needs no manual setup. Which one is a Kith-integration decision; the requirement is zero extra steps.
- [ ] An existing OIDC provider (authentik, Pocket ID, Keycloak) can be connected as an upstream sign-in in the wizard: authentik and Pocket ID alone are run by 17.6% and 13.7% of surveyed self-hosters.
- [ ] Ports: 8080 (HTTP for the web client, JMAP and admin) in every mode. In `serve` mode additionally 25 (SMTP in) and, when the server terminates TLS itself, 443. Later, with native-client support: 465 and 993. Each is optional until the feature that needs it is switched on.
- [ ] Volumes: one, `/var/lib/kin` (local blobs, keys, wizard state). Configuration lives in the database, with environment variables only for what is needed before the database is reachable.
- [ ] First run prints a single-use setup URL. No default password exists anywhere.
- [ ] The wizard has four screens at most: administrator account (a passkey, with a password as fallback); public URL and TLS (automatic certificate, bring your own, or "behind a reverse proxy"); first domain (optional, can be skipped); outbound mail (direct, or relay through a provider).
- [ ] After the wizard, a domain page shows every DNS record to publish, a copy button per record, and a live check with a re-check button (section 5.7).
- [ ] A health endpoint for Docker and orchestrators. A documented backup: one database dump plus the blob directory or bucket.
- [ ] An upgrade is `docker compose pull && docker compose up -d`. Schema migrations run on start and refuse to run backwards.
- [ ] The README's first screen is the demo command and a screenshot.

**Strongest alternative: a single all-in-one image for production too** (the database always inside the container, as in Poste.io's single container, or an orchestrating master container like Nextcloud AIO, which needs the Docker socket). It loses for three reasons. The prevailing pattern among self-hosters (81.8%) is one database container per application, which is exactly what a two-service Compose file gives; a database hidden inside the application image is outside that norm and outside their backup habits [V for the figure; the inference is mine]. A bundled database makes major PostgreSQL upgrades the project's problem inside the image. And the orchestrating variant needs the Docker socket mounted into the container, as Nextcloud AIO's run command shows [V]. The embedded database is right for the demo, where data loss is acceptable, and wrong for someone's mail.

**Second alternative: Compose only, no demo mode.** It loses because it still requires a file download, a public URL decision and a wizard before anything is visible. The survey says most self-hosters will not run mail at all; they must be able to see the product before they decide to.

## 4. Which apps people actually use, and the order to build them

### 4.1 Evidence

**A. Web traffic rank of each app, same vendor, same month.** Chrome User Experience Report, global list for October 2026 (the `202610.csv` snapshot in the zakird/crux-top-lists repository) [V]. CrUX ranks origins by page loads in Chrome and publishes only a bucket. Smaller is busier. It does not see mobile apps.

| Vendor | Top 1,000 | Top 5,000 | Top 10,000 | Top 50,000 | Top 100,000 | Top 500,000 | Top 1,000,000 |
|---|---|---|---|---|---|---|---|
| Google | mail, drive, docs, calendar, meet, photos | keep, contacts, chat, admin | | tasks | | | |
| Microsoft | outlook (four origins) | onedrive, word, excel, m365 | powerpoint | onenote, admin | to-do | planner | |
| Zoho | | | (crm) | mail | workplace | calendar, workdrive, writer, sheet, cliq, mailadmin | |
| Proton | | | | mail, drive | | lumo | calendar, pass, meet |
| Yahoo | mail | | | | calendar | | |
| Fastmail, Tuta | | | | | | app.fastmail.com, app.tuta.com | |

Within every vendor the order is the same: mail at the top; files and document editors next, level with or just above calendar; notes and contacts one bucket down; tasks at the bottom, one to two orders of magnitude below mail.

**B. Android install counts on Google Play today** [V]. These include pre-installed copies, so they show reach, not daily use.

| Function | Google | Microsoft | Others |
|---|---|---|---|
| Mail | Gmail 10B+ | Outlook 1B+ | Proton Mail 10M+, Zoho Mail 5M+, Tuta 1M+, Fastmail 100K+ |
| Files | Drive 10B+ | OneDrive 5B+ | Dropbox 1B+, Nextcloud 1M+, Proton Drive 1M+, Zoho WorkDrive 100K+ |
| Calendar | Calendar 10B+ | (inside Outlook) | Proton Calendar 1M+ |
| Contacts | Contacts 5B+ | (inside Outlook) | DAVx5 100K+ |
| Notes | Keep 1B+ | OneNote 1B+ | Zoho Notebook 5M+, Nextcloud Notes 100K+ |
| Tasks | Tasks 10M+ | To Do 10M+ | Tasks.org 500K+ |

Tasks apps sit two to three orders of magnitude below mail and files, at both big vendors.

**C. Time spent, measured.** Microsoft 365 telemetry for commercial customers, 28 days to March 2023: 57% of time communicating (Teams meetings 23%, Teams chat 19%, email 15%) and 43% creating (Excel 18%, Word 10%, PowerPoint 8%, OneNote 7%) [V]. Chat and meetings are out of scope for Kin. Of what remains in scope, email and document work are the two large blocks. Calendar time is not broken out.

**D. What the cheapest mail plan contains** (section 1.2 and 2.1) [V]. Zoho Mail Lite, Fastmail, mailbox Light, Tuta and Thundermail all bundle mail + calendar + contacts. Only Fastmail includes files at the bottom tier, and it gives them a fifth of the mail quota. Zoho, mailbox and Proton put files in the next tier or a separate product.

**E. What self-hosters run** (selfh.st 2026, n=6,221) [V]. Nextcloud 27.0% for files, the top dedicated platform. Email self-hosted by 14.4%. Notes: Obsidian 28.1%, Joplin 7.7%, Nextcloud Notes 6.2%, all Markdown-based. No mail server appears in the 35 most-named favourite applications.

**F. Nextcloud's own app repositories by GitHub stars** [V], a proxy for interest inside one open-source suite: Talk 2,228; Deck (kanban) 1,440; Bookmarks 1,227; Calendar 1,198; Mail 1,061; Notes 745; Photos 726; Tasks 714; Text 667; Contacts 649.

**G. Where mail is read.** Litmus, October 2026, 1.7 billion opens: Apple 75.84% (inflated by Mail Privacy Protection), Gmail 17.02%, Outlook desktop 3.49%, Yahoo 2.25%, Thunderbird 0.13% [V]. Most reading happens in native clients. A mail service that only its own web client can reach is cut off from them.

### 4.2 Ranking

| Rank | App | Basis |
|---|---|---|
| 1 | **Mail** | First in every data set (A, B, C, D). |
| 2= | **Files and documents** | Same bucket as mail for Google; one bucket below for Microsoft; equal to mail for Proton (A). Largest self-hosted category (E). |
| 2= | **Calendar** | Same bucket as files for Google (A, B). In every minimum mail bundle (D). Weak as a standalone web destination for Zoho and Proton (A). |
| 4 | **Contacts** | One bucket below calendar on the web (A), 5B+ installs (B). Low as a destination, high as a dependency. |
| 5 | **Notes** | Level with contacts on the web (A); 1B+ installs at both vendors (B). |
| 6 | **Tasks** | Last in A and B at both vendors. |

Not apps, but they need a place:

- **Admin console.** Used by a few people, but nothing else works without it. `admin.google.com` draws more Chrome traffic than `tasks.google.com`, and `mailadmin.zoho.com` is in the same bucket as `calendar.zoho.com` [V]. It ships with mail, in the first usable release.
- **Search.** A feature of every app, and the most-sold feature of mail (Fastmail: "Search that really finds stuff"; Zoho: "Advanced Search"; WorkDrive: "Universal content search") [V]. Full-text mail search is a must for the first release. One search box across apps is a year-one item.
- **Document viewer.** Needed from the first mail release, because attachments must open without downloading. It grows with the files app.
- **Document editor.** Large demand (43% of Microsoft 365 time is "creating"), but an editor is a product of its own. Collabora and ONLYOFFICE images have over 100 million pulls each because suites embed them rather than build them [V]. Kin should integrate one later and never build one. Notes get a Markdown editor, which is small.

### 4.3 Reconciling with the owner's list

| Owner's item | Evidence rank | Recommended place |
|---|---|---|
| Mail with custom domains | 1 | First. Includes the admin console, the domain setup check, search, the attachment viewer. |
| Tracker and remote-content blocking | a mail feature | Inside the first mail release, on by default. |
| Documents and folders with sharing | 2= | Second app. |
| Calendar | 2= | Third app, together with the full contacts app. |
| To-do | 6 | Last app. |
| Contacts | 4 | Split. A small address book (collected addresses, autocomplete, sender approval for remote content) ships inside the first mail release. The full app ships with calendar. |
| Notes | 5 | Fourth app, before to-do. |

**Recommended order: mail, files, calendar with contacts, notes, tasks.**

Two departures from the owner's order, with reasons:

1. *Contacts is split and pulled forward.* Compose needs autocomplete. The remote-content rule "show images from senders I approved" needs somewhere to store the approval. Invitations need attendees. JMAP for Contacts is a finished standard (RFC 9610), so there is no reason to wait [V].
2. *Notes before tasks.* Notes are used more (A, B). Once the files app exists, notes are Markdown files with an editor, which is cheap. Tasks depend on a standard that changed shape this week: the IETF 127 session on 2026-11-19 agreed to remove tasks from JSCalendar, and a replacement task-list draft was posted on 2026-11-18 [V]. Building tasks last lets that settle.

**Strongest alternative: calendar and contacts before files** (the order Fastmail, Tuta, mailbox and Thundermail embody). It is a serious option. It loses, narrowly, for four reasons. (1) The owner's stated differentiator is sharing driven by Kith, and files is where a sharing model meets its hardest cases: inheritance, links, external people, ownership. Doing files second tests the riskiest dependency early. (2) Usage evidence does not separate files from calendar. (3) The highest-frequency calendar interaction for a mail user, an invitation arriving by email, can be covered inside mail: show the event, answer yes, no or maybe by email, keep the event in a single built-in calendar. (4) Files unlocks "send a large attachment as a link", a mail feature users ask for at exactly the point where attachments hit the size limit.

What would flip this: if the first real users are teams leaving Google Workspace or Zoho rather than individuals and self-hosters, group scheduling becomes a hard requirement and calendar should move ahead of files. Confidence: medium.

## 5. Feature tiers for each app

Three tiers per app. **Must**: needed for the first usable release of that app. **Year one**: users will expect it within twelve months of that app's first release. **Differentiator**: where Kin can be better than the field. Standards are named where one exists, with its status today.

### 5.1 Mail

Standards status: JMAP Core and Mail are RFC 8620 and RFC 8621. Sieve over JMAP is RFC 9661. Mailbox sharing is `draft-ietf-jmap-mail-sharing-02`, agreed ready for working-group last call on 2026-11-19. Snooze is `draft-ietf-extra-email-snooze-00`. Keywords for mute, memo, follow, masked email and unsubscribe, and the mailbox attributes Snoozed, Scheduled and Memos, are in `draft-ietf-mailmaint-messageflag-mailboxattribute-14` [V for all].

| Area | Must | Year one | Differentiator |
|---|---|---|---|
| **Threading** | Conversation view from JMAP `Thread`. Actions apply to a whole conversation or one message. | Mute a conversation (`$muted`). Per-user choice of threaded or flat list. | |
| **Search** | Full-text over headers and body. Operators that map one-to-one to RFC 8621 `FilterCondition`: `from:`, `to:`, `cc:`, `bcc:`, `subject:`, `body:`, `has:attachment`, `in:<mailbox>`, `-in:`, `before:`, `after:`, `larger:`, `smaller:`, `is:unread`, `is:starred` and other keywords, `header:`. Combine with AND, OR, NOT. The query is in the URL. | Text extracted from PDF and office attachments. `filename:`. Highlighted snippets (`SearchSnippet`). Saved searches shown beside folders (an IETF draft on "virtual mailboxes" was requested on 2026-11-19 [V]). | One search box over mail, files, events and contacts, filtered by what the signed-in person may see. |
| **Filters and rules** | A rule builder: conditions on sender, recipient, subject, list id, words; actions move, label, mark read, star, forward, delete. Rules are stored as Sieve. | Raw Sieve editing. Run a rule over existing mail. "Create a rule from this message". Import of Gmail filter XML. | Follow the "mail rules" JMAP draft the working group commissioned on 2026-11-19 [V] so other clients can edit the same rules. |
| **Addresses** | Several domains per organization. Aliases. Catch-all. Plus-addressing (`user+tag@`). Send-as identities, each with its own signature (JMAP `Identity`). | Domain aliases. Group addresses. Shared mailboxes. Delegation: read, write, send as, send on behalf. Masked addresses with the Fastmail-style metadata (`forDomain`, `description`, `createdBy`) so password managers can create them [V for the API shape]. | The owner's idea, done compatibly: every address gets its own mailbox automatically (see "Address as folder" below). A per-address off switch. |
| **Sending** | Rich text and plain text. Attachments to 25 MB. Inline images. Drafts autosave. **Undo send**: hold 5 to 30 seconds, cancel through `EmailSubmission.undoStatus` (`pending` to `canceled`) [V]. | **Scheduled send** with a Scheduled mailbox. Templates. Large files sent as links from the files app. Read-receipt requests answered only on a click. | Receive-side support for the "big files" draft (`Content-External` header, `draft-gondwana-email-big-files-01`) [V], so a linked file is fetched, verified and kept like an attachment. |
| **Triage** | Archive, delete, move, star, mark unread, report spam. | **Snooze** (Snoozed mailbox). Pin. Follow-up reminder if no reply. Private memo on a message (`$memo`). Categories for newsletters and notifications. | A "first-time sender" screen tied to the address book, which also sets the remote-content decision. |
| **Signatures and absence** | Signature per identity. Vacation responder with start and end dates (JMAP `VacationResponse`). | Organization-wide footer. Admin-set responder for an absent user. | |
| **Keyboard** | Gmail-compatible set (`j`, `k`, `e`, `r`, `a`, `f`, `c`, `/`, `#`, `s`, `x`, `g` then `i`) and `?` for help [R for the exact Gmail set]. | Command palette. Remappable keys. | |
| **Labels and folders** | Both, from one model. A JMAP message can be in several mailboxes at once, so a "label" and a "folder" are the same object. The user picks the behaviour: moving (folder) or tagging (label). Fastmail sells exactly this choice ("Get organized with folders or labels") [V]. | Nested labels, colours, hide or show per label. | |
| **Spam and abuse** | Junk mailbox. "Spam" and "Not spam" train the filter. Block and allow a sender. A warning banner when DMARC fails or the display name imitates a known contact. | Admin quarantine and release. Per-domain policy. Outbound rate limits and compromised-account detection. Attachment-type policy. | |
| **Privacy** | See "Remote content" below. One-click unsubscribe button when the message carries `List-Unsubscribe` headers (RFC 8058). | A per-message report: what was blocked and why. Tracking parameters stripped from links. | A testable guarantee: opening any message causes zero requests to third parties unless approved, enforced by content security policy and proven by an automated corpus test. |
| **Import** | IMAP pull with folder mapping. Upload of mbox and EML. Google Takeout archive with labels mapped. | Continuous fetch from the old account during a transition. Microsoft 365 through Graph. PST through a converter. Contacts and calendars in the same flow. | Export and import in the IETF portability archive format (`draft-ietf-mailmaint-pdparchive-03`) [V]. |
| **Reach** | Responsive web client installable as an app, with web push for new mail. | **IMAP4rev2 and SMTP submission** with automatic client configuration, so Apple Mail, Outlook and Thunderbird work. | |
| **Encryption** | TLS in transit. Storage encryption as deployed. | S/MIME and OpenPGP: verify, decrypt, sign, encrypt, with key discovery. | End-to-end encrypted shared mailboxes on Kith's vault keys. |

**Remote content (the owner's requirement 3).** What others do [V unless marked]:

| Product | Default | Mechanism |
|---|---|---|
| Gmail | Images shown automatically | Fetched through Google's proxy; "Ask before displaying external images" is an option. Google states "Sometimes, senders may know whether you've opened an email". |
| Proton Mail | Tracker blocking on | Known trackers removed; other images pre-loaded through a proxy with a generic IP; tracking parameters removed from links; a badge counts both. |
| Apple Mail | Mail Privacy Protection | Content pre-fetched through relays regardless of opening [R]. Litmus says it now affects 55 to 60% of all opens [V]. |
| HEY | Blocking on | Blocks known trackers and names the sender. |
| Mox webmail | User choice per message | "HTML rendering of messages, with/without external resources (tracking images)". |
| Thunderbird | Remote content blocked, per-sender exceptions | [R] |

Recommendation for Kin:

1. Default: no remote resource of any kind loads. Images, fonts, stylesheets, frames, media and link prefetches are all blocked. The message renders with placeholders and one bar: "Remote content blocked: Show once / Always for this sender / Always for this domain".
2. Approvals are stored on the contact (person) or as a domain rule, so they follow the user to every device and client.
3. Approved content is fetched by the server and served from Kin's own origin. The browser never contacts the sender's host. The sender sees the server's address, not the reader's.
4. Known tracker patterns stay blocked even for approved senders, and tracking parameters are stripped from links.
5. An organization can set the default and lock it.
6. The server never pre-fetches at delivery. A fetch happens only after approval and when the message is opened.

Strongest alternative: load everything through a proxy by default, as Gmail and Proton do. It makes mail look right with no click, and it hides the reader's address. It loses because the owner's requirement is that nothing calls out without approval, and because a fetch at open time still tells the sender when the message was read.

**Address as folder (the owner's storage idea), as a product behaviour.** Recommendation: a message delivered to `shop@example.com` is placed in the Inbox *and* in an automatic mailbox named for that address. In JMAP that is two entries in `mailboxIds`. The address mailbox behaves as an automatic label; the Inbox stays the place where new mail arrives. Strongest alternative: file the message only under its address, as the owner literally described. It loses because every other client, and every notification mechanism, watches the Inbox; mail filed elsewhere would look lost in Apple Mail or Thunderbird. Users who want the strict behaviour get a setting: "skip the Inbox for this address". Confidence: medium; this is the owner's call (section 13).

### 5.2 Files

Standards status: JMAP File Storage is `draft-ietf-jmap-filenode-22` (2026-11-18); the working group minutes of 2026-11-19 say "More work happening" [V]. WebDAV (RFC 4918) is the access protocol native clients already speak.

| Area | Must | Year one | Differentiator |
|---|---|---|---|
| **Basics** | Upload (resumable, drag and drop, whole folders), download (file, or folder as an archive), create folder, rename, move, copy, star. | Offline access in the installed web app. Upload by email to a folder address. | |
| **Preview** | In the browser: PDF, images, plain text, Markdown, audio, video. | Office formats (docx, xlsx, pptx, odt and relatives) through server-side conversion. Thumbnails. Text extraction for search. | PDF annotation and form filling stored as a new version. |
| **Versions and trash** | Trash with 30-day restore (Google's shared-drive figure [V]). Previous versions kept on overwrite, with restore. | Named versions. Retention per shared drive. Admin restore after the trash is emptied. | |
| **Quotas** | Per user and per organization. Usage shown. Uploads refused with a clear message when full. | Per shared drive. Largest-files view. | |
| **Sharing** | People and groups with roles. Links with audience, role, password and expiry. Inheritance from folders. "Shared with me". The full model is section 7. | Shared drives owned by the organization. Access requests. Ownership transfer. External guests. Download blocking for viewers. Upload-only links. | Sharing decisions evaluated by Kith policies, with a "why does this person have access" explanation on every item. |
| **Activity** | Per-item history: who uploaded, renamed, moved, shared. | Organization audit log with export. Notifications on changes to a watched folder. | |
| **Sync and access** | WebDAV endpoint, so the operating system's file manager and existing sync tools work. | JMAP FileNode for third-party clients. A desktop sync client. | Selective sync with on-demand files. |
| **Mail integration** | Save an attachment to files. Attach from files. | Send as link above a size threshold. Attachment viewer listing every attachment in the mailbox by type (Zoho's "attachment viewer" [V]). | |
| **Editing** | Markdown and plain text in place. | Office editing through an optional Collabora Online container over WOPI. | |

### 5.3 Calendar

Standards status: `draft-ietf-jmap-calendars-34` (2026-11-15); JSCalendar 2.0 (`draft-ietf-calext-jscalendarbis-23`) is in last call; conversion to and from iCalendar is `draft-ietf-calext-jscalendar-icalendar-30` [V]. CalDAV (RFC 4791) and CalDAV scheduling (RFC 6638) are what native clients speak. There is no server-to-server scheduling standard; the working group opened a conversation on an "iMIP replacement" on 2026-11-19 and noted that cross-organization free/busy has in practice been "replaced with Calendly style" booking [V].

| Area | Must | Year one | Differentiator |
|---|---|---|---|
| **Calendars** | Several calendars per person, each with a name and colour. Day, week, month and agenda views. Drag to create and move. | Overlay of other people's calendars. Per-calendar default reminders. | |
| **Events** | Title, time, place, description, all-day, attachments. **Time zones** on every event; floating events; display in the viewer's zone. | Quick-add from a typed sentence (Zoho's "Smart Add" [V]). Travel time. Private events on a shared calendar. | |
| **Recurrence** | Daily, weekly, monthly, yearly rules with interval, weekday sets, end by date or count. **Exceptions**: change or delete one occurrence; "this and following" (the JMAP draft has a section for exactly this [V]). | Import of unusual rules without loss. | |
| **Invitations** | Send and receive over email with iTIP and iMIP: request, reply, cancel, update. Accept, decline or tentative from the message itself. Attendee status shown to the organizer. | Propose a new time. Forwarded invitations. Rooms and resources as bookable principals. | |
| **Free/busy** | Within the organization (`Principal/getAvailability` [V]). A "find a time" grid. | Publish free/busy at a secret URL. | |
| **Reminders** | Web push and email. Snooze and dismiss (`alerts` in the JMAP draft [V]). | Daily agenda email. | |
| **Sharing** | Share a calendar with a person or group at "see free/busy only", "see all details", "make changes", "manage sharing". These map to `mayReadFreeBusy`, `mayReadItems`, `mayWriteAll` or `mayWriteOwn`, `mayShare` [V]. | Delegation: act for another person, including replying to their invitations (`mayRSVP` [V]). Public read-only calendar link. | Same roles, same dialog and same policy engine as files. |
| **Feeds** | Import and export of `.ics` files. | Subscribe to remote ICS feeds with periodic refresh. Holiday calendars. | |
| **Booking pages** | | A public page offering open slots, with buffers and limits, that creates the event and invites the booker. Zoho ("Appointment Scheduling") and Thundermail ("Appointment") both bundle this [V]. | Booking pages that read availability across several people. |
| **Native clients** | | CalDAV with scheduling, so Apple Calendar, Thunderbird and DAVx5 sync. | |

### 5.4 Tasks

Standards status: unsettled. `draft-ietf-jmap-tasks-07` (2026-11-19) defines `TaskList`, `Task` and `TaskNotification`. On the same day the working group voted to remove tasks from JSCalendar, and `draft-signes-jmap-tasklists-00` (2026-11-18) is to succeed the adopted draft [V]. Native clients use CalDAV `VTODO`.

| Area | Must | Year one | Differentiator |
|---|---|---|---|
| **Lists and tasks** | Several lists. Task with title, notes, due date, done. Reorder by drag. "My day" style view of what is due. | Start date, priority, estimated effort, labels. Board view by status. | |
| **Structure** | Subtasks one level deep. | Nested subtasks, dependencies. | |
| **Recurrence and reminders** | Repeat daily, weekly, monthly, yearly; next occurrence created on completion. Reminder by web push or email. | Location-free smart dates typed in words. | |
| **Collaboration** | Share a list with a role. | Assign a task to a person; assignee sees it in their own list. Comments. | |
| **Mail and calendar** | Create a task from a message, with a link back (Zoho: "Add mail as a task", "Link task to mail" [V]). Tasks with dates visible on the calendar. | A unified view of tasks and flagged messages. | |
| **Native clients** | | CalDAV `VTODO` sync (Tasks.org, Apple Reminders). | |

### 5.5 Contacts

Standards status: finished. JMAP for Contacts is RFC 9610 (`AddressBook`, `ContactCard`); the card format is JSContact, RFC 9553; conversion with vCard is RFC 9555 [V that the documents exist and are referenced by Fastmail and Stalwart]. CardDAV is RFC 6352.

| Area | Must (inside the first mail release) | Year one (the full app) | Differentiator |
|---|---|---|---|
| **Data** | Name, several email addresses, phone, organization, note, photo. Automatically collected correspondents kept apart from saved contacts. | All vCard 4 fields. Several address books. Groups and labels. Birthdays on the calendar. | |
| **Use in mail** | Autocomplete ranked by how often and how recently the person was written to. Remote-content approval stored on the contact. | Contact card beside a message showing recent conversations and shared files (Fastmail: "automatically surfaces recent conversations and upcoming meetings" [V]). | |
| **Directory** | Everyone in the organization is searchable. | Shared address books with roles. Distribution lists. | Directory entries come from Kith identities, so a contact card can show verified aliases. |
| **Import and export** | vCard import and export. | Merge duplicates. Import from Google and Microsoft in the migration flow. | |
| **Native clients** | | CardDAV sync. | |

### 5.6 Notes

Standards status: none. The IETF portability-archive draft says so in terms: "there is no existing JSON format for notes to build on", because iCalendar's VJOURNAL was not carried into JSCalendar; it defines its own minimal `Note` object [V].

Recommendation: a note is a Markdown file in the user's files, in a Notes folder. Notebooks are folders. Sharing a note is sharing a file. This matches what self-hosters already use (Obsidian 28.1%, Joplin 7.7%, Nextcloud Notes 6.2%) [V], gives sync and export for free through WebDAV, and needs no new protocol. Strongest alternative: a dedicated note object with rich text, colours and pinning, as in Google Keep or Zoho Notes. It loses because it has no standard, no third-party client, and duplicates storage, sharing and search. Colour, pin and reminder can live in file metadata.

| Area | Must | Year one | Differentiator |
|---|---|---|---|
| **Writing** | Markdown editor with live formatting, checklists, links, code blocks, images pasted in. Autosave with versions. | Tables, attachments, note-to-note links with backlinks. | Notes are plain files the user can open with any Markdown tool. |
| **Organizing** | Notebooks (folders), tags, pin, full-text search. | Daily note. Templates. Reminders on a note. | |
| **Capture** | Create a note from a message or from selected text, with a link back (Zoho: "Add Mail as Notes" [V]). | Share-to-Kin from a phone. Web clipper. | |
| **Sharing** | Through the files model: people, groups, links. | Comments on a note. Two people editing at once without losing text. | |
| **Portability** | Export is the files themselves. | Import from Joplin, Obsidian folders, Google Keep (Takeout), Evernote export. Export as the portability-archive `Note` object. | |

### 5.7 Custom domains and the admin console

Part of the first usable release.

| Area | Must | Year one | Differentiator |
|---|---|---|---|
| **Add a domain** | Enter the name. Kin shows one ownership record: a TXT record at an underscore-prefixed name with a random token unique to this organization, as `draft-ietf-dnsop-domain-verification-techniques-13` recommends (`_<service>-challenge.<domain> TXT "<token>"`) [V]. The domain activates only after the record is seen. | Verification by CNAME for delegated setups. Subdomains. Domain aliases. Internationalized names. | |
| **Records** | A table of every record to publish (MX, SPF, DKIM, DMARC, and the service-discovery records), each with host, type, value and a copy button. | Automatic publication through the DNS provider's API. Stalwart does this for Cloudflare, Route 53, Google Cloud DNS and RFC 2136 servers [V]. DKIM key rotation. | Kin does not need to host the customer's zone to automate it. |
| **Setup check** | A live check per record with states: missing, wrong (showing found and expected), correct. A re-check button. A warning when a second SPF record exists or MX still points elsewhere, two of the common problems Stalwart's installation guide lists [V]. | Scheduled re-checks with an alert when something regresses. A staged DMARC plan: `none` with reports, then `quarantine`, then `reject`. Viewing of DMARC and TLS reports. | The check runs as an end-to-end test: a probe message is sent in and out and the authentication results are shown. |
| **People** | Create, suspend, delete users. Reset credentials. Aliases. Groups. Quotas. | CSV import. Invitation links. Directory sync through SCIM. Self-service recovery. | Admin rights delegated with Kith grants: a person can manage one group's membership without being an administrator. |
| **Roles** | Instance operator, organization administrator, user. | Domain administrator, helpdesk (reset only), auditor (read only). | |
| **Operations** | Outbound queue view with retry and delete. Recent delivery log per message. Storage usage. | Audit log of admin actions. Reports. Webhooks on events. Outbound relay settings per domain. | |
| **Branding** | Product name, logo, primary colour. | Custom web address per organization (`mail.example.com`) with its own certificate. Login page image and text. Footer and legal links. | Per-organization branding in the open-source edition. Stalwart sells this [V]. |
| **Migration mode** | | Per domain: off, split delivery, dual delivery (section 8). | |

On "you point your DNS at us". There are two meanings. Fastmail offers both and says hosting the customer's nameservers "is the easiest, most commonly used option", while "MX only" suits people whose website is elsewhere [V]. Recommendation: records at the customer's DNS host first (must), provider-API automation second (year one), and no authoritative DNS service. Strongest alternative: be the nameserver, as Fastmail and Mail-in-a-Box do. It loses because running authoritative DNS for customers is a second product with its own uptime duty, and provider APIs deliver the same automation.

### 5.8 Search, across apps

| Tier | Content |
|---|---|
| Must | Mail full-text with operators (5.1). File name search. |
| Year one | Text inside attachments and files. One box searching mail, files, events, contacts and notes, with results grouped by type and filtered by permission. Search within a shared drive. |
| Differentiator | Results that respect Kith policy at query time, including for delegated and shared mailboxes. |

### 5.9 Viewer and editor

| Tier | Content |
|---|---|
| Must (with mail) | In-browser viewing of PDF, images and text attachments. Rendering stays inside Kin's origin; a PDF cannot load remote resources. |
| Year one (with files) | Office formats converted for viewing. Markdown editing. Optional Collabora Online container for editing office files. |
| Not planned | Building a word processor, spreadsheet or slide editor. |

## 6. Standards status at a glance

The owner asked for "the latest standards, modern throughout". This table shows how finished each one is on 2026-11-22, because a product plan should lean on finished standards first. Statuses come from the IETF datatracker API, the draft texts and the IETF 127 JMAP/CALEXT minutes of 2026-11-19 [V]. The RFC numbers are those cited by Stalwart's README and Fastmail's developer page, or present as files in the shared research directory [V].

| App or function | Data model and API | Status | Protocol native clients use today |
|---|---|---|---|
| Mail | JMAP Mail, RFC 8621 | RFC | IMAP4rev2 (RFC 9051), SMTP |
| Mail rules | Sieve (RFC 5228), JMAP for Sieve (RFC 9661) | RFCs. A simpler "mail rules" draft was commissioned on 2026-11-19 | ManageSieve (RFC 5804) |
| Mailbox sharing | `draft-ietf-jmap-mail-sharing-02`: adds `shareWith` and `mayShare` to Mailbox | Going to working-group last call | IMAP ACL |
| Sharing framework | JMAP Sharing, RFC 9670: `Principal` (individual, group, resource, location, other) and `ShareNotification` | RFC | WebDAV ACL (RFC 3744) |
| Contacts | JMAP Contacts, RFC 9610; JSContact, RFC 9553 | RFCs. A "JSContact 3.0" merge of errata was agreed on 2026-11-19 | CardDAV (RFC 6352) |
| Calendar | `draft-ietf-jmap-calendars-34`; JSCalendar 2.0 `draft-ietf-calext-jscalendarbis-23` | Drafts. JSCalendar "in Last Call" | CalDAV (RFC 4791, RFC 6638), iTIP and iMIP by email |
| Files | `draft-ietf-jmap-filenode-22` | Draft. "More work happening" | WebDAV (RFC 4918) |
| Tasks | `draft-ietf-jmap-tasks-07`, to be succeeded by `draft-signes-jmap-tasklists-00` | Being rewritten; tasks voted out of JSCalendar | CalDAV VTODO |
| Notes | none | No standard | files over WebDAV |
| Blobs, quotas, push | RFC 9404, RFC 9425, RFC 8887 (WebSocket), RFC 9749 (WebPush with VAPID) | RFCs | |
| Snooze | `draft-ietf-extra-email-snooze-00` | Working-group draft | |
| Extra keywords and mailbox roles | `draft-ietf-mailmaint-messageflag-mailboxattribute-14` | Working-group draft | |
| Data portability | `draft-ietf-mailmaint-pdparchive-03` | Working-group draft | |
| Sign-in for third-party clients | `draft-ietf-mailmaint-oauth-public-08`; `draft-ietf-oauth-client-id-metadata-document-03` | Working-group drafts. Fastmail supports both; Stalwart supports the second [V] | |
| Client auto-configuration | `draft-ietf-mailmaint-pacc-04`, `draft-ietf-mailmaint-autoconfig-07` | Working-group drafts. Stalwart implements both [V] | |
| Access for AI agents | `draft-gulbrandsen-jmap-ai-00` (a read-only JMAP profile) | Individual draft, "discuss on the list" | Model Context Protocol, current revision 2026-07-28 [V] |

Consequence for the plan: mail and contacts rest on finished standards. Calendar and files rest on drafts that Stalwart already implements and Fastmail is waiting on ("We will be opening up JMAP access as well, as soon as the specification is finalized") [V]. Tasks rests on a draft being replaced. Kin should implement the drafts behind its own versioned capability names until each becomes an RFC.

## 7. Sharing mechanics

### 7.1 How six products and one draft standard do it

| Dimension | Google Drive [V] | Dropbox [V] | OneDrive and SharePoint [V] | Nextcloud [V] | Proton Drive [V] | Zoho WorkDrive [V for the plan page; help pages read through a fetch tool] | JMAP FileNode draft-22 [V] |
|---|---|---|---|---|---|---|---|
| **Who can be given access** | User, group, whole domain, anyone (API `type`: `user`, `group`, `domain`, `anyone`). Also a Chat space or a meeting's attendees. | Person by email; team. | Person, security group; link scoped to organization, anyone, or named people, including guests. | User, group, public link, email address, federated user on another server, circle (team), Talk conversation (`shareType` 0, 1, 3, 4, 6, 7, 10). | Person by email; public link. | Member, group; external link. | Principal id (a person or group from JMAP Sharing). |
| **Roles** | Viewer, Commenter, Editor (API `reader`, `commenter`, `writer`), plus Owner. | Owner (exactly one), Editor ("Can edit"), Viewer ("Can view"; viewers can comment and re-share). | "Can view", "Can edit", "Can't download", "Can review". SharePoint levels underneath: Full Control, Design, Edit, Contribute, Read, Limited Access. | A bit mask: 1 read, 2 update, 4 create, 8 delete, 16 share; 31 is everything. | Viewer, Editor. | File: View, View and comment, Edit, Share. Folder: View, View and comment, Edit, Organize. | Six booleans: `mayRead`, `mayAddChildren`, `mayRename`, `mayDelete`, `mayModifyContent`, `mayShare`. |
| **Link audiences** | "Restricted", "Your organization", "Anyone with the link". | "Link for viewing", "Link for editing". | One "hero link" per item whose audience is "Only people added", "People in your organization", or "Anyone". Extra named links, including "Specific people". | Public link; several per item with different rights. | Public link with Viewer or Editor. | External links; several per file. | None defined. |
| **Link options** | Role. Discoverable in search or not (`allowFileDiscovery`). | Password and expiry on paid plans. Link settings apply only to people arriving by the link. | Password and expiry on extra links. Changing the hero link's audience does not change its URL. | Password, expiry date, note to recipient, label, upload-only ("file drop"), allow editing. | Password, expiry. An anonymous Editor can upload to a folder and delete only their own uploads; the owner's quota is charged. | Password, expiry, per-link permissions. | None defined. |
| **Expiry of a person's access** | Yes, up to one year, work and school accounts only, and on folders only for Viewers. | not found | On links. | On links. | On links. | Yes. | None defined. |
| **Inheritance** | A folder's sharing applies to everything inside. "You cannot give someone less access to a specific file than they have to its parent folder." Exception: "limited access" folders (API `inheritedPermissionsDisabled`). | Shared folder members see the contents [R for nested rules]. | Everything inherits from the site down until someone sets "unique permissions". Sharing one item with a person who lacks access breaks inheritance on that item automatically. Effective access is the highest of all sources. | Shares apply to the subtree. An "Others with access" panel lists who has access through a parent. | Folder shares cover contents. | "Sub-folder level sharing"; a higher role from another source wins. | "Inherited rights are a floor. A shareWith entry on a descendant can grant a user more rights on that subtree, but it cannot take away rights granted higher up." Only folders carry an access list; a file takes its parent's rights. |
| **Organization-owned space** | Shared drives. Roles: Manager, Content manager, Contributor, Commenter, Viewer. Files belong to the drive: "you're still the creator but no longer the owner". Every member sees every file unless a folder has limited access. | Team folders [R]. | SharePoint sites and their document libraries. | Team folders [R]. | no | Team Folders. Roles: Admin, Organizer, Editor, Commenter, Viewer. | Not defined; an account can be a group's. |
| **Restrictions an owner can set** | Stop editors from re-sharing. Stop chosen roles from downloading, copying and printing. Shared-drive settings include blocking sharing outside the organization and stopping Content managers from sharing folders. | Viewer cannot edit. Download disabling [R]. | "Can't download". Tenant-level sharing policies. | "Hide download"; admin-wide sharing rules [R]. | Password, expiry. | Password; download limits [R]. | A server may refuse any share "as a matter of policy". |
| **Ownership transfer** | Owner invites a person the item is already shared with; they become "pending owner" and must accept; the old owner becomes Editor. Inside an organization no acceptance is needed; admins can transfer in bulk. | Owner can make another member the owner [V]. | Site ownership by group membership. | Transfer-ownership setting [R]. | "You remain the owner", including of files others upload. | not found | Not defined. |
| **Access requests and approvals** | A request goes to the creator, then to Managers. Separate "approvals" feature (Enterprise plans): reviewers approve or reject, the file can be locked. | not found | Access requests to site owners [R]. | Recipient can accept or decline an incoming share. | not found | not found | `ShareNotification` tells a person that something was shared with them or unshared. |
| **Limits** | 600 individual addresses per file. | not found | none seen | none seen | Three Editor links on the free plan. | 10 GB per upload. | none |

Five observations.

1. **Role names have converged.** Viewer, Commenter and Editor appear at Google, Dropbox, Proton and Zoho with the same meaning. Microsoft says the same things with "Can view", "Can review", "Can edit".
2. **Link audiences have converged on three.** Only invited people; anyone in the organization; anyone with the link. Google and Microsoft use nearly the same words.
3. **Inheritance is additive almost everywhere.** Google forbids giving less access below a shared folder. The JMAP draft says inherited rights "are a floor". SharePoint is the exception with breakable inheritance, and Google has now added one narrow escape hatch (limited-access folders).
4. **Organization ownership is a separate container**, not a flag: shared drives, team folders, sites.
5. **The standard covers less than the products.** JMAP FileNode has people, groups and six rights on folders. It has no links, no expiry, no comment right, no per-file access list, no ownership transfer. Kin needs its own extension for those.

### 7.2 The model to implement

Recommendation: **an additive, role-based model with links as first-class objects**, expressed in JMAP rights where the standard has them and in a Kin extension where it does not, with every decision made by Kith.

**Objects**

| Object | Definition |
|---|---|
| **Principal** | A person, a group, the whole organization, or a guest (an outside person identified by a verified email address, with no mailbox). Groups may be static or defined by a rule; Kith supports both [V]. |
| **Container** | *Personal files* (owned by one person) or a *shared drive* (owned by the organization, with members). The same idea applies to other apps: a mailbox, a calendar, an address book, a task list. |
| **Share** | One record: item, principal, role, optional expiry, who created it, optional note. |
| **Link** | A named URL for an item with its own audience, role, optional password, optional expiry and optional download block. An item can have several. |
| **Policy flags** on a container or item | "Only managers can share". "Viewers cannot download". External sharing: off, allowed domains only, on. These are restrictions, not negative access entries. |

**Roles**, lowest to highest. One vocabulary for every app.

| Role | Can | FileNode rights (draft-22) | Calendar rights (draft-34) | Mailbox rights (RFC 8621 + mail-sharing draft) |
|---|---|---|---|---|
| **Uploader** (files only) | Add files without seeing what is there | `mayAddChildren` | | |
| **Free/busy** (calendar only) | See busy times, no details | | `mayReadFreeBusy` | |
| **Viewer** | Read and download | `mayRead` | `mayReadItems` | `mayReadItems` |
| **Commenter** | Viewer, plus comment | `mayRead` + a Kin comment right | | |
| **Editor** | Viewer, plus add, change, rename, move, delete | adds `mayAddChildren`, `mayModifyContent`, `mayRename`, `mayDelete` | `mayWriteAll` (or `mayWriteOwn`), `mayUpdatePrivate`, `mayRSVP` | `mayAddItems`, `mayRemoveItems`, `maySetSeen`, `maySetKeywords` |
| **Manager** | Editor, plus share and change settings | adds `mayShare` | adds `mayShare`, `mayDelete` | adds `mayShare`, `mayCreateChild`, `mayRename`, `mayDelete` |
| **Owner** | Everything, including deleting the container and transferring ownership. One per personal item; the organization for a shared drive. | account owner (never listed in `shareWith`) | account owner | account owner |

Acting *as* another person (sending from their address, answering their invitations) is not a role on an item. It is **delegation**, and the word in the interface is "Delegate". Zoho ("Delegate mailboxes"), Gmail (the API's `settings.delegates`) and Exchange all use that word for mailbox access [V for Zoho and Gmail].

**Rules**

1. **Additive inheritance.** A share on a folder applies to everything beneath it. A share lower down can add access and cannot remove it. This is the JMAP draft's rule and Google's rule.
2. **Effective role is the highest** from any source: direct share, group membership, parent folder, organization-wide access, link. Microsoft and Zoho state this rule explicitly [V].
3. **Every source is shown.** The sharing dialog lists direct shares and, separately, "access from a parent folder" with the folder named. Google exposes `inheritedFrom`; Nextcloud has "Others with access" [V].
4. **General access has three settings**: Restricted (only people added), Organization, Anyone with the link. Each non-restricted setting has a role.
5. **Links are separate from people.** Revoking a link never removes a person. A link can require a password, expire, block download, or be upload-only.
6. **Expiry on any share**, not just links. No one-year cap.
7. **Shared drives own their files.** Members get a role on the drive. Removing a member removes their access to everything in it. A file moved in changes owner to the organization.
8. **Access requests.** A person who opens a link without access can ask; managers get a notification and choose a role.
9. **Ownership transfer** is offered and accepted, except when an administrator does it for a departing user.
10. **Sharing a single file** is allowed, although the JMAP draft only lets folders carry an access list. This needs a Kin extension object; the draft's rights still describe the result.
11. **Guests** sign in with their email address and a one-time code or passkey. They see only what was shared with them.
12. **Every change is logged**: who shared what with whom, at which role, and when it was opened through a link.

Expected in year one, not in the first files release: limited-access folders (a folder that stops inheritance from above, visible only to managers and people added directly), approval workflows, and federation with other servers.

**Vocabulary to use in the interface and documentation**

| Use | Do not use | Reason |
|---|---|---|
| Share, Shared with me, People with access | Permissions, ACL, grants | The first set is what Google, Dropbox and Proton users already read. "Grant" has a specific, different meaning in Kith (delegated administration, spec §10) [V]. |
| Viewer, Commenter, Editor, Manager, Owner | Read, write, admin, co-owner | Converged vocabulary; "Manager" is Google's shared-drive word and avoids "admin", which means the console. |
| General access: Restricted / Organization / Anyone with the link | Public, private, internal | Matches Google and Microsoft. |
| Link | Public share, external link | A link is not always public. |
| Shared drive | Team folder, space, group folder | It is owned by the organization, and it is not a folder inside someone's files. Strongest alternative: "Team folder" (Zoho, Dropbox, Nextcloud). It loses because it reads as a folder shared with a team, which Kin also has. |
| My files | Home, personal drive | Proton and Google wording. |
| Delegate, delegation | Proxy, impersonate | Matches mail vendors and Kith's own term (spec §3.3) [V]. |
| Guest | External user | Shorter; Microsoft's term. |

**How this meets Kith.** A proposal for the Kith research to confirm or correct; I read the specification but not the code.

| Kin concept | Kith mechanism [V that the mechanism exists in the spec] |
|---|---|
| Role of a person on an item | A Cedar decision. The item's shares become entity relationships (the person is a member of the set "editors of item X"); parent folders are the item's parents in the entity hierarchy, which gives additive inheritance for free. |
| Group as a grantee | Kith groups, including groups defined by a rule (§4.1, §4.3). |
| Organization-wide restrictions | `forbid` policies in the organization's bundle, for example no external sharing on a drive. |
| Delegate (act as someone) | Delegation tokens with capabilities, `{action, resource}` with prefix globs. They only narrow what the delegator can do (§3.3). |
| "Managers of this shared drive may add members" | Kith grants (§10: one identity decides the members of some sets). The spec marks this chapter "not implemented yet". |
| End-to-end encrypted folders | Kith vault: group keyrings on a skip ratchet. A member who joins at revision *n* reads from *n* onward, and removal means re-keying (§6). A later differentiator. |
| Revoking a share quickly | Kith's pushed revocation list with a freshness bound per verifier (§8). |

Risk to flag: Kith's own roadmap lists as unfixed that OIDC access tokens carry every attribute, group and role regardless of scope [V]. Per-item shares cannot travel in tokens at all; there are too many. Kin will need to evaluate policies against shares held in its own database.

**Strongest alternative: full access-control lists with deny entries and breakable inheritance** (the NTFS and SharePoint model). It expresses more. It loses because the people-facing products have all moved away from it, because the JMAP draft cannot represent it, and because "who can see this file" stops being answerable by reading one dialog.

## 8. Migration and coexistence

### 8.1 What each source allows today

| Source | Route | Facts | Mark |
|---|---|---|---|
| **Gmail, Google Workspace** | Google Takeout | The user downloads an archive containing mbox, `.ics` and `.vcf` files. Gmail labels are carried in each message's `X-Gmail-Labels` header [R]. The open-source `vandelay` tool has a `takeout` importer that scans a directory for `.mbox`, `.ics` and `.vcf` and maps system labels to roles [V]. | mixed |
| | IMAP | Password sign-in was switched off on 2025-03-14 "with the exception of app passwords". Gmail IMAP extensions under capability `X-GM-EXT-1`: `X-GM-LABELS`, `X-GM-MSGID`, `X-GM-THRID`, `X-GM-RAW`; special-use folders `\All`, `\Sent`, `\Drafts`, `\Junk`, `\Trash`, `\Flagged`, `\Important`. | [V] |
| | IMAP with OAuth, or the Gmail API | The scope `https://mail.google.com/` ("includes any usage of IMAP, SMTP, and POP3") and `gmail.readonly` are *restricted* scopes; an app that requests them must pass Google's verification. A project left in "Testing" gets refresh tokens that expire in 7 days. | [V] |
| | Gmail API quotas | For projects created on or after 2026-05-01: 6,000 quota units per user per minute, 1,200,000 per project per minute, and a billing threshold of 80,000,000 units per project per day, with charges "planned ... later in 2026". `messages.get` costs 20 units, or 60 in `raw` or `full` format; `messages.list` 5; `history.list` 2. | [V] |
| | Derived | At 60 units a message, one user's mailbox imports at no more than 100 messages a minute, 144,000 a day. A 200,000-message mailbox takes at least 33 hours. One project can pull about 1.3 million raw messages a day before charges. | computed |
| **Microsoft 365, Outlook.com** | Microsoft Graph | The only supported route. Exchange Web Services: "on October 1, 2026, we will start blocking EWS requests to Exchange Online". `vandelay`'s notes add that an administrator can re-enable it per app until 2027-04-01. Graph gives MIME through `/messages/{id}/$value` [R], change tracking through delta links, and throttles with HTTP 429 and `Retry-After`. A mailbox import and export API exists (`createImportSession`, `exportItems`); it moves items in Exchange's own format, not MIME [R]. | [V] except as marked |
| **Any IMAP server** | IMAP | The universal route. `imapsync` (2.314) is the tool administrators know; it becomes usable against Kin when Kin has IMAP. | [V] |
| **Any JMAP, CalDAV, CardDAV, WebDAV server** | `vandelay` | "the JMAP analogue of imapsync generalised to every JMAP data type". Sources: JMAP, IMAP, CalDAV, CardDAV, WebDAV, ManageSieve, Maildir++, Google Takeout, Exchange on-premises (EWS), Exchange Online (Graph). Target: any JMAP server. Licence: Apache-2.0 or MIT. Re-runs converge. | [V] |
| **Files** | mbox, EML, Maildir | Plain formats; EML is one RFC 5322 message per file. | [R] |
| | PST | Zoho handles PST with a downloadable desktop wizard, not in the browser. | [V] |
| | ICS, VCF | iCalendar and vCard files. Conversion to JSCalendar and JSContact is specified (`draft-ietf-calext-jscalendar-icalendar-30`; RFC 9555). The JMAP calendar draft has a `CalendarEvent/parse` method for iCalendar. | [V] |
| | Portability archive | `draft-ietf-mailmaint-pdparchive-03`: a pax tar of EML files plus JSON for contacts, events, tasks and notes, and Sieve scripts. | [V] |

Two consequences.

1. **Because Kin speaks standard JMAP, a capable migration tool already exists.** If Kin passes `vandelay`'s expectations of a JMAP target, an administrator can import from ten kinds of source on the day mail ships, with no Kin code. This is a reason to keep the JMAP surface strictly standard.
2. **An open-source project cannot ship a working "Sign in with Google" importer.** The Gmail scopes are restricted; each operator would need their own Google project, and in testing mode tokens die after a week. The dependable Gmail paths for a self-hoster are an app password over IMAP, or a Takeout upload. A hosted Kin service could complete Google's verification and offer one-click import.

### 8.2 Split and dual delivery

Definitions, as Google and Zoho use them [V]:

- **Split delivery**: incoming mail for a domain is delivered to one of two systems depending on the recipient. Some people have moved, others have not.
- **Dual delivery**: each message is delivered to both systems. The primary server (the one in MX) delivers locally and forwards a copy.

What Kin needs in order to play either part:

| Kin is | Needs |
|---|---|
| The new system, not yet in MX (the old one forwards to Kin) | Accept mail for the domain from the old system's addresses without treating it as forged or as spam. |
| The new system, in MX, with some users still on the old one (split) | A per-domain "unmigrated recipients go to host H" route. Addresses unknown to Kin are relayed, not bounced. |
| The primary of a dual delivery | Deliver locally and forward a copy to host H, keeping the original envelope sender, with loop protection. |
| Either | The domain's SPF record lists both systems; both sign with DKIM under their own selectors. |

Product form: a **migration mode** per domain in the admin console with three settings (off, split, dual), a host to relay to, and a list of who has moved. Year-one feature.

### 8.3 The "import my old account" flow

For one person, started from settings or from the first-run welcome screen.

1. **Choose the source.** Gmail or Google Workspace; Microsoft 365 or Outlook.com; iCloud, Yahoo, Fastmail or another IMAP server; a file (Takeout archive, mbox, a zip of EML, ICS, VCF).
2. **Connect.** OAuth where the operator has configured it. Otherwise an app password, with a link to the provider's page that creates one. Server settings are discovered from the address.
3. **Preview before copying.** Folder and label list with message counts and total size; how each maps to Kin (Gmail labels to labels; special folders to their roles); what else can come (contacts, calendars); a date-range choice; a time estimate; a warning if it will not fit the quota.
4. **Copy in the background.** The job survives restarts, shows progress per folder, and can be paused. It keeps original dates, read, starred and answered states, and labels. Running it again copies only what is new; duplicates are detected by message id and content hash. Zoho promises exactly this [V].
5. **Stay connected during the move.** Keep fetching new mail from the old account and mark it (the `$imported` keyword is being registered for this [V]). Offer to send from the old address through the old provider. Proton sells this as "Leave Gmail at your own pace" [V].
6. **Report.** Counts per folder, a list of anything skipped with the reason, and a retry button.
7. **Finish.** Stop fetching, remove stored credentials, and show the remaining steps: update the address on important accounts, set forwarding at the old provider.

For an organization, the same engine runs per user from the admin console with a CSV of accounts, in batches, alongside the migration mode of 8.2. Zoho's guidance of about 15 minutes per gigabyte and batches of ten users is a reasonable planning figure until Kin has its own [V].

What does not migrate anywhere: server-side rules and filters, vacation responders, signatures (Zoho lists the same exclusions [V]). Kin should import Gmail's exported filter file and Sieve scripts where it can, and say plainly what it skipped.

**Strongest alternative: document external tools only** (`imapsync`, `vandelay`) and build no importer. It loses because every hosted competitor makes import step three of onboarding, and Zoho puts it on the front page [V]. A product people cannot move into is a demo. The external tools remain the right answer for administrators moving hundreds of mailboxes.

## 9. Skinnable and extendable

### 9.1 How the existing systems do it

| Product | Look and feel | Extension mechanism | Where extension code runs | Distribution | Mark |
|---|---|---|---|---|---|
| **Roundcube** | Skins. A skin is a folder `skins/<name>/` with `meta.json`, a thumbnail, CSS and a full set of HTML templates with fixed file names. Users choose a skin in settings. A plugin that draws anything needs templates and CSS per skin. | Plugins. A PHP class that extends `rcube_plugin`; `init()` registers callbacks with `add_hook(...)`. 76 documented hooks, grouped by task: `startup`, `authenticate`, `message_load`, `message_part_after`, `message_check_safe`, `message_compose`, `attachment_upload` and so on. Enabled by listing the folder name in `$config['plugins']`. | Inside the server process, plus JavaScript in the page. | `plugins.roundcube.net`, installed with Composer. | [V] |
| **Nextcloud** | A built-in theming app: name, web link, slogan, primary colour, background colour, logo, background and login image, legal links, favicon, and a "Disable user theming" switch. Also `occ theming:config`. | Apps: PHP code loaded into the server, from an app store. A second kind, "ExApps", is documented in the developer manual. | Inside the server process. | `apps.nextcloud.com`. | [V] |
| **Zoho Mail** | "Custom Login" URL and "White Labeling" are plan features. | "Developer Space": eWidget extensions (small web apps shown in a right-hand panel), built in Zoho Sigma or with the `zet` command line (`zet init`, `run`, `validate`, `pack`) from a plugin manifest. "Connectors" store OAuth access to third parties. Incoming and outgoing webhooks. A REST API. | In the browser, in the panel. | Zoho Marketplace after review. | [V] |
| **Gmail / Google Workspace** | User-chosen theme and density [R]. | Google Workspace add-ons: "customized user interfaces that are directly integrated into Google Workspace applications", built with Apps Script or as a hosted service (a Node.js quickstart exists). A separate kind for the editors. | On Google's or the developer's servers; the interface is described to the host, not drawn by the add-in [R]. | Google Workspace Marketplace. | [V] |
| **Outlook** | | Web add-ins: "a manifest ... JavaScript and HTML code", which "run in the context of a browser or webview control in a sandbox". They attach to reading and composing of messages and appointments, as buttons that open a task pane or run a function, or on events. Older COM and VSTO add-ins "aren't supported in the new Outlook on Windows". | Sandboxed web view. | Microsoft Marketplace, or side-loaded by a user or administrator. | [V] |
| **Thunderbird** | Themes are a kind of add-on [R]. | Extensions with a `manifest.json` in the browser-extension style (`manifest_version`, `background` page). | Inside the client. | Thunderbird's add-on site [R]. | [V] |
| **Fastmail** | Light and dark, with a colour choice. | None. Integration is through open protocols, OAuth for third-party apps, API tokens, and one published JMAP extension (Masked Email) that password managers call. | | | [V] |
| **Bulwark** | Themes from its directory. Administrators can lock a setting per domain or group; users see "Set by your organisation". | Plugins: "a typed JMAP client, a handful of interface slots and a manifest". "Each plugin lists what it can read and change." Hooks such as an "avatar transform hook". | In the browser. | `extensions.bulwarkmail.org`: 32 plugins and 1 theme. Rules: OSI licence, public repository, automated scan and human review, no minified code, no telemetry. | [V] |
| **SOGo** | Colour palette set in a configuration file [R]. | None [R]. | | | [R] |

### 9.2 What people actually customize

Administrators, by what vendors sell or lock:

- Logo, product name and colours. Nextcloud's theming fields; Zoho "White Labeling"; Infomaniak sells "Custom Brand"; Stalwart reserves "Branding and customisation" and "Multi-tenant branding" for its paid edition [V].
- The web address. Zoho: "Use the URL mail.yourdomain.com to log in" [V].
- The login page: logo and background image (Zoho, Nextcloud) [V].
- Standard signatures, footers and templates per domain or group (Zoho "domain disclaimer"; Bulwark per-domain signatures and templates) [V].
- Defaults that users may not change (Bulwark locks; Nextcloud "Disable user theming") [V].
- Notification mail: Zoho Cliq lists a "Custom Email" address for notifications as a plan feature [V].

Users:

- Light or dark, and an accent colour. Fastmail sells it; Litmus puts dark-mode use above 25% of readers [V].
- Layout: reading pane to the right or below. Mox's webmail offers "top/bottom vs left/right, adjustable widths/heights" [V].
- Density, and whether mail is threaded [R].

What people install when an extension directory exists (Bulwark's download counts, the only public data found) [V]: Impersonation Notice 2.3k; PGP end-to-end 2.1k; Calendar Agenda 1.9k; Gravatar Avatars 1.9k; Spam Score 1.8k; External Link Warning 1.7k; External Recipient Warning 1.1k; also S/MIME, Jitsi Meet, Block Domain. Five of the seven with published counts are security notices or encryption. They are candidates for built-in features, not extensions.

### 9.3 The model for Kin

**Skins: design tokens, not templates.**

- A theme is a small data file: colour roles (surface, text, accent, danger), type scale, corner radius, spacing density. The client turns it into style variables. Light, dark and high-contrast variants are part of one theme.
- An organization sets brand name, logo, favicon, accent colour, login image and text, legal links, and the signature footer. It can lock any user preference.
- A user chooses theme, density and layout (reading pane right, below or off).
- An organization can serve the client from its own hostname with an automatically issued certificate. The login page is branded by hostname.
- Strongest alternative: template-level skins as in Roundcube. It loses because a skin then has to be updated for every interface change and for every plugin; Roundcube's own documentation shows a parallel `plugins/` tree inside each skin for that purpose [V].

**Extensions: sandboxed, declared, and scoped by Kith.**

| Part | Design |
|---|---|
| Package | A manifest (identity, version, author, licence), the permissions requested, the interface slots used, and a bundle of web code. |
| Slots | A banner above a message. A button on a message, in the composer, on a file, on an event. A side panel (the Zoho eWidget, Outlook task pane and Gmail sidebar are the same idea). A settings page. |
| Events | A message is opened. A draft is about to be sent (the extension may warn or block within a time limit). An attachment is added. An event is created. |
| Isolation | The extension runs in a sandboxed frame on its own origin. It cannot read the page, the session or other extensions. Network access is limited to hosts named in the manifest. |
| Data access | Through a typed JMAP client handed to it by the host, limited to the granted scopes (Bulwark's shape). The token behind it is a Kith delegation token, which by design can only narrow what the user may do [V]. A "read the open message" permission is distinct from "read all mail". |
| Server side | Webhooks for events, Sieve for mail flow. No code is loaded into the server process. |
| Distribution | Installed by an organization administrator from a signed package or a directory. Enabled per organization. Permissions shown before install. |

Strongest alternative: in-process server plugins, as in Roundcube and Nextcloud. They can change anything. They lose because Rust has no stable plugin interface, a plugin crash or leak would be the server's, one tenant's plugin would run in every tenant's process, and the new Outlook supports only sandboxed web add-ins, not the older in-process kind [V]. A later differentiator, if demand appears: server-side extensions as sandboxed WebAssembly modules with the same permission model.

Sequence: tokens and branding with the admin console; user themes with the first mail release; the extension platform after files and calendar exist, so that slots cover all apps. Build the most-installed "extensions" (impersonation, external-recipient and link warnings) into the product.

## 10. "A good API"

### 10.1 What developers expect in 2026

| Expectation | Evidence | What Kin should offer |
|---|---|---|
| **One protocol that can sync, not just fetch** | Fastmail exposes mail and contacts over JMAP; Stalwart adds calendars, files and sharing. Graph has delta links ("state tokens that are opaque to the client"); Gmail has `history.list` [V]. | JMAP is the API. The session URL is the entry point. Cross-origin requests are allowed for registered origins, as at Fastmail [V]. |
| **OAuth for apps other people install** | Fastmail: authorization-code flow; support for the "OAuth Profile for Open Public Clients" and for Client ID Metadata Documents so native apps need not pre-register; scopes are the JMAP capability names (`urn:ietf:params:jmap:core`, `...:mail`, `...:submission`, `...:vacationresponse`, `...:contacts`, and a vendor URL for masked email) [V]. | Kith is the authorization server. Scopes are JMAP capability URIs, one per data type. Read-only variants are a Kin addition. |
| **A token for my own script** | Fastmail: API tokens for JMAP, app passwords "for everything else". Stalwart: API keys and app passwords "with labels, IP restrictions and expiration" [V]. | Personal API tokens with scopes, expiry and optional address limits. App passwords for IMAP and DAV when those exist. |
| **Service accounts** | Graph application permissions such as `MailboxItem.ImportExport.All`; Google service accounts with domain-wide delegation [V]. | Organization-level service identities. Kith already has non-human "agent" devices whose sign-ins are marked `amr: agent` [V]. |
| **Push** | Graph change notifications to webhooks, Event Hubs or Event Grid, with lifecycle notices and a cap of 1,000 subscriptions per mailbox. Gmail `watch` to Pub/Sub, renewed at least every 7 days [V]. | For clients: JMAP event stream and web push. For servers: HTTPS webhooks. |
| **Webhooks with useful payloads** | Postmark's inbound webhook parses the message and includes fields such as `MailboxHash` (the plus-address tag) and `StrippedTextReply`. Zoho and Stalwart have webhooks; Mox has incoming and outgoing ones for delivery events [V]. | Signed webhooks per organization: message received, delivery succeeded, delayed or failed, share created, user created. Retries with a delivery log. |
| **A trivial way to send one message** | Resend and Postmark: one POST. Mox ships a "webapi" for the same reason: to send "with only HTTP/JSON, not requiring detailed knowledge" of message formats and SMTP [V]. | A small REST surface beside JMAP: send a message, read its delivery status. |
| **Idempotency** | Resend: `Idempotency-Key` header, up to 256 characters, remembered for 24 hours. The IETF header draft is at version 09 (2026-11-21) [V]. | `Idempotency-Key` on the REST send call. In JMAP, creation ids and `ifInState`. |
| **Clear rate limits** | Graph answers 429 with `Retry-After`. Gmail publishes a cost per method. The IETF RateLimit header draft is at version 12 (2026-11-20). Fastmail returns the standard JMAP `rateLimit` error [V]. | Published limits per token. 429 with `Retry-After` and the draft RateLimit headers. |
| **An OpenAPI description and SDKs** | Zoho documents 15 REST modules. Resend's examples cover Node.js, PHP, Python, Ruby, Go, Rust, Java, C# and a CLI [V]. | OpenAPI for the REST send surface and the admin API, with generated clients. For JMAP, name the existing libraries (Stalwart's `jmap-client` for Rust is Apache-2.0 [V]). |
| **A door for AI agents** | Zoho advertises a Mail MCP on its front page. Google runs a Gmail MCP server with nine tools and per-tool costs (`search_threads`, `get_thread`, `create_draft`, `list_drafts`, `list_labels`, label and unlabel for messages and threads). HEY advertises agent access. An IETF draft proposes a read-only JMAP profile for agents [V]. | A built-in MCP endpoint. Read and draft tools by default; sending and deleting behind a separate scope. Authorization as the MCP specification of 2026-07-28 requires: the server is an OAuth 2.1 resource server and "MUST implement OAuth 2.0 Protected Resource Metadata (RFC9728)"; Client ID Metadata Documents are preferred and dynamic registration is "deprecated" [V]. |
| **A sandbox** | Mox `localserve`; Bulwark's demo [V]. | The demo mode of the Docker image. |

### 10.2 Mail APIs people point to

| API | What it gets right | What hurts | Mark |
|---|---|---|---|
| **Fastmail JMAP** | An open standard. One documentation page takes a developer from token to first call. Scopes equal capabilities. Masked Email shows how to add a vendor extension cleanly: a capability URL, one data type, standard `/get` and `/set`. | Calendars are still CalDAV-only, waiting for the standard. | [V] |
| **Microsoft Graph** | One API for mail, calendar, contacts and files. Delta queries and change notifications. | Throttling. Forced migrations: EWS is being switched off. | [V] |
| **Gmail API** | History-based sync and push. | Restricted scopes need verification. Quotas for new projects were reduced in May 2026 and usage above a daily threshold will be billed. | [V] |
| **Nylas** | One API over Google, Microsoft and IMAP accounts, with "grants" and webhooks. | A paid intermediary holding the credentials [R]. | [V] for the feature list |
| **Postmark** | Inbound mail delivered as parsed JSON with the reply text separated. Separate message streams. | Sending-focused; not a mailbox API [R]. | [V] for the fields |
| **Resend** | Small surface, idempotency keys, examples in eight languages and a CLI. It now also has inbox endpoints (send a draft, reply to a thread). | Young [R]. | [V] |

### 10.3 Recommendation

**JMAP is the one full API. A small REST surface exists only for sending and for administration. Webhooks and an MCP endpoint sit beside them. Everything authenticates through Kith.**

1. JMAP for every data type, standard where a standard exists, Kin capability names where not. No private API for the web client: the client uses exactly what third parties get. This is the strongest guarantee that the API is good.
2. Scopes are capability URIs. Tokens are Kith access tokens. Third-party apps register through Client ID Metadata Documents; nothing is pre-registered by hand.
3. REST, described in OpenAPI: `POST /v1/messages` to send, delivery status, and the admin operations (domains, users, groups, DNS check results).
4. Webhooks, signed and retried.
5. MCP endpoint, on by default in the demo, off by default in production until an administrator enables it.
6. Limits, errors and idempotency as in 10.1.
7. One "first call" page with `curl` examples that work against the demo image.

Requirements this places on Kith, for the Kith research to check: authorization-server metadata (RFC 8414), protected-resource metadata (RFC 9728), resource indicators (RFC 8707), Client ID Metadata Documents, and scope-limited tokens. The Kith README shows dynamic registration (RFC 7591) and an OIDC provider with PKCE; its roadmap lists scope-limited claims as an open defect [V].

**Strongest alternative: REST first, with JMAP as an extra** (the shape of Zoho, Graph and Gmail). More developers know REST. It loses because it doubles the surface to design, document and secure; because sync, batching and push would have to be reinvented; and because the web client would then be the only real user of JMAP, or of REST, and the other would rot. The narrow REST surface answers the real complaint, "I only want to send an email with curl", without that cost.

## 11. Licences and positioning

### 11.1 The field

Licences were read from the GitHub API or the licence file today [V] unless marked. "Paid part" describes what is not in the free code.

| Project | Scope | Licence | Paid part |
|---|---|---|---|
| Stalwart | Mail, calendar, contacts, files server (Rust) | AGPL-3.0, plus a proprietary enterprise licence | Enterprise edition: multi-tenancy, branding, account undelete, SCIM, AI spam classifier, read replicas, sharding, dashboard, alerts. Add-ons: compliance (retention, legal hold, eDiscovery, journaling), lawful interception. EUR 2.00 per mailbox per year at 25 to 499 mailboxes, minimum 25; USD 5 a month sponsors receive a licence [V]. |
| Bulwark | JMAP webmail for Stalwart | AGPL-3.0 | None ("there is no paid edition") [V]. |
| mailcow | Mail stack with SOGo | GPL-3.0 | Support [R]. |
| Mailu | Mail stack | MIT | None. |
| docker-mailserver | Mail stack | MIT | None. |
| Mail-in-a-Box | Mail appliance | CC0-1.0 | None. |
| Mox | Mail server (Go) | MIT | None. |
| Maddy | Mail server (Go) | GPL-3.0 | None. |
| iRedMail | Mail stack | GPL-3.0 | An "Enterprise Edition" and a deployment platform [V that they are promoted]. |
| Cyrus IMAP | Mail, calendar, contacts server with JMAP | BSD-style (Carnegie Mellon) | None. |
| Apache James | Mail server with JMAP (Java) | Apache-2.0 | None. |
| Twake Mail (`tmail-flutter`) | JMAP client | AGPL-3.0 | Vendor services [R]. |
| Roundcube | Webmail | GPL-3.0 | None. |
| SOGo | Groupware | GPL-2.0 | Vendor support [R]. |
| grommunio | Exchange-compatible groupware | AGPL-3.0 | Subscriptions [R]. |
| Nextcloud | Files and groupware | AGPL-3.0 | Enterprise subscription; "no open core tricks" [V]. |
| ownCloud Infinite Scale | Files (Go) | Apache-2.0 | Enterprise offering [R]. |
| OpenCloud | Files (Go) | Apache-2.0 | Support [R]. |
| Seafile | Files | GPL-2.0 with an OpenSSL exception (the `haiwen/seafile` repository) | Professional edition [R]. |
| CryptPad | Encrypted office suite | AGPL-3.0 | Hosted plans. |
| Collabora Online | Office editor | MPL-2.0 | Enterprise builds [R]. |
| ONLYOFFICE Docs | Office editor | AGPL-3.0 | Commercial editions [R]. |
| La Suite Docs, Drive, Messages | Documents, files, shared inbox | MIT | None; state-funded. |
| Proton web clients; Tuta | Clients of closed services | GPL-3.0 | The services. |
| Radicale; Baikal | CalDAV and CardDAV servers | GPL-3.0 | None. |
| Vikunja | Tasks | AGPL-3.0 | Hosted plan [R]. |
| pdf.js | PDF viewer | Apache-2.0 | None. |
| Kith | Identity and authorization | Apache-2.0 | None [V, local]. |

The pattern: every project that is a *complete* mail-and-groupware suite is copyleft (Stalwart, Nextcloud, mailcow with SOGo, grommunio). The permissively licensed projects are each one piece: mail servers without a suite (Mox, James, Mailu, docker-mailserver), files without mail (OpenCloud, ownCloud Infinite Scale), or a shared inbox without JMAP or IMAP (La Suite Messages).

### 11.2 Where an Apache-2.0, JMAP-native, Rust and WASM, Kith-authorized suite is distinct

| Position | Why nobody else holds it today |
|---|---|
| **The only permissively licensed full suite.** A hoster, an integrator or a company embedding it has no source-disclosure duty. | Every full suite is AGPL or GPL. |
| **Multi-tenancy, per-tenant branding, undelete and audit in the open code.** | Stalwart sells exactly these [V]. Nextcloud has no tenant concept [R]. |
| **Server, web client and admin in one image, from one project.** | Stalwart has no webmail; the usual pairing is Stalwart plus Bulwark, two projects and a Node.js container [V]. mailcow is 18 containers [V]. |
| **One sharing model across mail, files, calendar, contacts, tasks and notes, decided by a policy engine that can explain itself.** | Kith provides Cedar policies, rule-defined groups, delegation that only narrows, delegated administration and pushed revocation [V]. Competitors use per-app access lists. |
| **Privacy by default that can be tested.** Remote content never loads without approval; the claim is enforced by the browser's content security policy and checked by a corpus test. | Gmail and Proton proxy by default; Stalwart leaves it to the client. |
| **Tried in one command.** | No mail stack has a zero-configuration demo container (section 2.5). |
| **Easy to leave.** Strict JMAP, so `vandelay` and any JMAP client work; export in the IETF portability format when it settles. | A trust argument the closed services cannot make. |
| **Open to contributors.** | Stalwart accepts only bug fixes and translations, from vouched contributors [V]. |

Honest counterweights:

1. Stalwart is ahead by years on the server, ships weekly, and has a full-time team funded by its paid edition [V]. Kin wins on product shape and licence, not on protocol coverage.
2. Apache-2.0 lets a large hoster offer Kin without contributing. That is the price of the first row of the table and it is the owner's decision.
3. The Rust-and-WASM client is a bet with one cautionary precedent: Stalwart's web admin was written in Rust with Leptos; that repository (last pushed April 2026) is archived, and its README says the interface was replaced by "a rewrite from scratch", which is a TypeScript repository [V]. The reasons were not stated in what I read.
4. Kith is at version 0.3.0 and calls itself not production ready [V]. Kin's security rests on it.

## 12. Proposed roadmap

Milestones are in priority order. Each has a scope and a definition of done that can be checked by a test or a demonstration. No dates are proposed; that needs staffing information I do not have.

How the tiers of section 5 map: the **first usable release** is M0 plus M1. **Year one** for mail is M2 and M3. Each later app's "must" column is its own milestone, and its "year one" column follows it.

### M0. Demo image and walking skeleton

Scope: organizations and users in the data model from the first table. Sign-in through Kith. JMAP session, and read and query for mailboxes, threads and messages on seeded data. Web client with mailbox list, message list and reading pane. Demo mode. A release pipeline that publishes the image.

Done when:

- [ ] On a machine with only Docker installed, `docker run --rm -p 8080:8080 ghcr.io/cartercole/kin:<tag> demo` shows a working inbox in a browser with no further input.
- [ ] In demo mode the container opens no outbound connection. A CI job proves it by running with outbound traffic blocked.
- [ ] A tagged commit publishes images for amd64 and arm64. The published Compose file reaches the setup wizard on a clean machine.
- [ ] A third-party JMAP client lists and reads the demo mailbox using a token from the demo.
- [ ] The README opens with the demo command and a screenshot.

### M1. Mail: first usable release

Scope: the "must" column of 5.1. The small address book of 5.5. Invitations shown and answered inside a message. Attachment viewer for PDF, images and text. Setup wizard. One domain with the record table and live check of 5.7. Users and aliases. Outbound relay option. Import from IMAP, mbox, EML and a Takeout archive.

Done when:

- [ ] Mail sent from Kin to Gmail and to Outlook.com shows SPF, DKIM and DMARC as passing in the received headers, and mail from both arrives in Kin.
- [ ] Remote content: an automated browser opens every message of a corpus of at least 1,000 marketing and tracking emails and records zero requests to any host other than Kin's. After "Always for this sender", images load from Kin's origin only.
- [ ] Undo send cancels a submission inside the hold window; a test proves the message never leaves.
- [ ] Search with each operator of 5.1 returns correct results on a 100,000-message mailbox; a target response time is set and met.
- [ ] The domain check reports missing, wrong and correct for each record against a test zone, including the "two SPF records" and "MX points elsewhere" cases.
- [ ] A 10 GB Takeout archive imports with labels mapped; running the import again adds nothing.
- [ ] Every action in the mail client can be done from the keyboard, and `?` lists the keys.
- [ ] The setup wizard takes a new operator from first start to first received message without a shell.

### M2. Organizations, domains and the admin console

Scope: several organizations on one instance. Several domains per organization. Roles: operator, organization administrator, user. Groups, catch-all, quotas. API tokens. Branding by organization and hostname. Audit log. Queue view. Scheduled re-checks of DNS. Sign-in through an existing OIDC provider. Bulk import from the console. Migration mode with split and dual delivery.

Done when:

- [ ] An isolation test suite exercises every JMAP method, every admin call, search and blob download as a user of organization A against data of organization B and finds no read or write.
- [ ] A new organization goes from creation to a verified domain and a first received message using only the console.
- [ ] Two organizations show different names, logos and colours on their own hostnames, including the login page.
- [ ] Every administrative change appears in the audit log and can be exported.
- [ ] Split delivery: mail for a recipient marked "not moved" is relayed to the old host and not bounced, shown in a two-server test. Dual delivery: both systems receive each message once.

### M3. Mail: year-one features and native clients

Scope: Sieve with the rule builder. Vacation responder scheduling. Templates. Scheduled send. Snooze, pin, mute, memos. Shared mailboxes and delegation. Masked addresses. IMAP4rev2, SMTP submission and client auto-configuration. Continuous fetch from an old account. Import from Microsoft 365 through Graph. Webhooks. The REST send call. The MCP endpoint.

Done when:

- [ ] Apple Mail, Thunderbird and one Android client configure themselves from an email address and sync for a week without error.
- [ ] `imapsync` copies a mailbox into Kin and back out with no differences reported.
- [ ] A rule made in the builder is stored as Sieve and reopens unchanged; a hand-written script the builder cannot show is kept intact and labelled as advanced.
- [ ] A delegate sends from a shared address; the audit log names the person who sent.
- [ ] An MCP client with a read scope is refused when it tries to send or delete.
- [ ] A webhook receiver gets a signed "message received" event, and a failed delivery is retried and visible in a log.

### M4. Files with sharing

Scope: the "must" column of 5.2 and the whole of 7.2 except the items marked year one. Personal files and shared drives. Links. WebDAV. Mail integration: save to files, attach from files, send as link.

Done when:

- [ ] The share matrix passes: every role, for every action, through every source of access (direct, group, parent folder, organization-wide, link), in personal files and in a shared drive. Each decision is made by Kith, and the "why" explanation names the same source.
- [ ] After a share or link is revoked, the next request is refused within a stated time bound, agreed with the Kith design.
- [ ] The WebDAV endpoint mounts in the file managers of macOS, Windows and one Linux desktop, and passes a WebDAV conformance suite.
- [ ] A 5 GB upload interrupted halfway resumes and completes.
- [ ] A link with a password and an expiry works for a signed-out visitor and stops working at expiry.
- [ ] Composing a message with a 1 GB file offers "send as link" and the recipient can download it.
- [ ] Previews of PDF, images, text and Markdown cause no request outside Kin.

### M5. Calendar and contacts

Scope: the "must" columns of 5.3 and the "year one" column of 5.5. CalDAV and CardDAV.

Done when:

- [ ] Invitation round trips with Google Calendar and with Outlook, in both directions: invite, accept, decline, update, cancel, and one changed occurrence of a repeating event.
- [ ] A corpus of recurrence rules, including daylight-saving changes and exceptions, expands to the same dates as a reference implementation.
- [ ] Apple Calendar and Contacts, Thunderbird and DAVx5 sync both ways.
- [ ] A free/busy grid for ten people meets a set response-time target.
- [ ] Calendar and address-book sharing pass the same share matrix as files.
- [ ] A vCard file of 5,000 contacts imports, and duplicates are merged on request.

### M6. Notes

Scope: the "must" column of 5.6.

Done when:

- [ ] A note is a Markdown file that can be opened and edited over WebDAV by an outside editor.
- [ ] Two devices editing the same note offline never lose text: both versions are kept and offered for merge.
- [ ] "Create note from message" keeps a link that opens the message.
- [ ] A shared note obeys file roles.
- [ ] A folder of Obsidian notes and a Joplin export import with their structure.

### M7. Tasks

Scope: the "must" column of 5.4, behind an internal interface that does not commit to a task standard.

Done when:

- [ ] Lists, due dates, repeating tasks, reminders and subtasks work in the web client.
- [ ] "Create task from message" keeps a link back.
- [ ] A shared list supports assignment, and the assignee sees the task.
- [ ] Tasks.org and Apple Reminders sync through CalDAV.
- [ ] The JMAP surface follows whichever task draft the working group has adopted at that time, and the choice is recorded.

### M8. Themes and the extension platform

Scope: section 9.3.

Done when:

- [ ] Theme tokens are documented, and two themes made outside the core team load without code changes.
- [ ] Three first-party extensions are built using only the public extension interface and install from a signed package.
- [ ] An extension without a permission cannot obtain the data it guards; negative tests prove it.
- [ ] Extensions are enabled per organization.

### M9. Organization and compliance features

Scope: retention policies, legal hold, eDiscovery search and export, journaling. SCIM. Office editing through Collabora Online. Booking pages. Limited-access folders. Export in the portability-archive format. End-to-end encrypted shared folders on Kith's vault. Desktop sync client.

Done when, per feature:

- [ ] A hold prevents deletion by the user and by a retention policy, and every action in the eDiscovery tool is in the audit log.
- [ ] An export of one account opens in an independent reader of the portability format.
- [ ] A booking page creates an event and sends a standard invitation that Google Calendar and Outlook accept.
- [ ] A removed member of an encrypted folder cannot read anything written after removal.

## 13. Decisions, risks and open questions

### 13.1 Decisions

| # | Decision | Recommendation | Strongest alternative | Why it loses | Confidence |
|---|---|---|---|---|---|
| 1 | Order of apps | Mail, files, calendar with contacts, notes, tasks | Mail, calendar and contacts, files (the Fastmail order) | Files tests Kith sharing earliest; usage does not separate files from calendar; invitations can be handled inside mail meanwhile | Medium |
| 2 | Contacts | Split: small address book in the first mail release, full app with calendar | Fifth, as the owner listed | Compose, sender approval and invitations need it from day one; the standard is finished | High |
| 3 | Notes or tasks first | Notes | Tasks, as the owner listed | Notes are used more and are cheap once files exist; the task standard is being replaced | Medium |
| 4 | Admin console, search, viewer | In the first mail release | Config files and a CLI first | Stacks without a console send every task to a shell; the Docker goal needs a wizard | High |
| 5 | Docker packaging | One image, two modes (zero-configuration demo; serve with external PostgreSQL), one Compose file | All-in-one production image | Database belongs in its own container for upgrades and backups; orchestrating images need the Docker socket | High |
| 6 | Remote content | Blocked by default; approve per message, sender or domain; fetch approved content through the server | Proxy everything by default (Gmail, Proton) | The owner's requirement is no call-out without approval; a fetch at open still reveals the open | High |
| 7 | Address as folder | Inbox plus an automatic per-address mailbox | Address mailbox only | Other clients and notifications watch the Inbox | Medium |
| 8 | Labels or folders | One model (JMAP multi-mailbox), user chooses the behaviour | Folders only, or labels only | Gmail migrants need labels, Outlook migrants need folders; the standard gives both | High |
| 9 | Native-client protocols | IMAP, SMTP submission, CalDAV, CardDAV within year one of each app | JMAP only, as La Suite Messages chose | Litmus attributes 75.84% of opens to Apple's mail clients (inflated by Mail Privacy Protection) and 3.49% to desktop Outlook; those clients speak IMAP, not JMAP. Migration tools need IMAP too | Medium |
| 10 | Sharing model | Additive inheritance, five roles, links as objects, restrictions as policy flags | Access-control lists with deny and breakable inheritance | Products have converged away from it; the JMAP draft cannot express it | High |
| 11 | Vocabulary | Share, Viewer, Commenter, Editor, Manager, Owner, Shared drive, Link, Delegate, Guest | Team folder, permissions, grants | Converged wording; "grant" already means something else in Kith | High |
| 12 | Notes format | Markdown files in the files app | A dedicated rich note object | No standard, no outside clients, duplicated sharing | Medium |
| 13 | Custom domains | Records at the customer's DNS with a live check; provider-API automation in year one | Host the customer's nameservers | A second product with its own uptime duty | High |
| 14 | Migration | Built-in importer, plus strict JMAP so `vandelay` works | External tools only | Every competitor makes import part of onboarding | High |
| 15 | Skins and extensions | Design tokens; sandboxed extensions with a manifest and Kith-scoped tokens | Template skins; in-process plugins | Break on upgrades; unsafe across tenants; no stable Rust plugin interface | High |
| 16 | API | JMAP for everything; a small REST surface for sending and admin; webhooks; MCP | REST first | Doubles the surface; reinvents sync | High |
| 17 | Document editing | Integrate Collabora Online later; build only a viewer and a Markdown editor | Build editors | A separate multi-year product | High |
| 18 | Open-core line | None: tenancy, branding, undelete and audit are in the Apache-2.0 code | Stalwart's split | It is the clearest available differentiation | Medium (owner's call) |

### 13.2 Risks

1. **Kith is not production ready** (version 0.3.0, by its own statement) [V]. Per-item sharing at scale is not something its tokens can carry. The hub has no container packaging and no TLS of its own. Kin's milestones M0 and M4 depend on it.
2. **The standards for calendar, files and tasks are still drafts** and were revised this month. Implementations will have to follow changes.
3. **Self-hosters mostly refuse to run mail** (85.6%) [V]. If Kin's first users are self-hosters, files may draw more of them than mail does. The demo mode and an outbound relay option reduce this; they do not remove it.
4. **Breadth.** Six apps, an admin console, an importer and four native-client protocols is a large surface for a new project, against a competitor that releases weekly.
5. **Without IMAP in the first release**, people who read mail in Apple Mail or Outlook cannot adopt it. The plan accepts this for M1 and fixes it in M3.
6. **Gmail import is constrained by Google**: restricted scopes, 7-day tokens in testing mode, quotas of about 100 raw messages a minute per user through the API, and announced billing [V].
7. **The Rust and WASM web client** has one discouraging precedent (Stalwart's rewrite) [V]. Product risks specific to it: accessibility, load time on phones, and the extension sandbox boundary.
8. **Demo mode could be mistaken for a real install.** It must refuse custom domains, show a permanent banner and never listen on port 25.
9. **Apache-2.0 invites reuse without contribution**, including by hosters.
10. **Evidence limits.** CrUX sees only Chrome page loads on the web. Play counts include pre-installed apps. The selfh.st respondents are hobbyists: 84.3% self-host for personal use only [V]. The ranking in section 4 is robust in its order, not in its distances.
11. **No default S3-compatible store to recommend to self-hosters.** MinIO's community edition is archived [V]. Local blob storage must be a first-class option.

### 13.3 Open questions for the owner

1. Who is the first user: an individual or household self-hosting, or a team leaving Google Workspace or Zoho? This decides files-or-calendar second.
2. Are IMAP, CalDAV and CardDAV in scope, and how early?
3. Address as folder: Inbox plus an address mailbox (recommended), or the address mailbox alone?
4. Will there be a hosted Kin service? It changes the Google import path, DNS automation, abuse handling and billing features.
5. Where are images published: GHCR only, or Docker Hub too, and under which name?
6. Is "Kin" the final name? It appears in the image name, DNS record names and JMAP capability URIs, all hard to change later.
7. Does the Kith hub run inside the Kin process, as a second container, or as an external service shared with other applications?
8. How far should end-to-end encryption go? It conflicts with server-side search, filtering and the remote-content proxy.
9. Who handles outbound abuse when several organizations share one instance's sending reputation?
10. Is an optional Collabora Online container (MPL-2.0) acceptable for office editing?
11. Web app only on phones, or native mobile apps later?
12. May outside guests hold a Kith identity without a mailbox?

Questions that need more research, not the owner: which IMAP and WebDAV conformance suites to adopt as gates; current Thunderbird and Apple Mail support for JMAP; real import throughput over Gmail IMAP; whether `vandelay` can be used as a library.

## 14. Sources

All fetched 2026-11-22. **[V]** means I read the page or file.

**Zoho** [V]: zoho.com/mail/ ; zoho.com/mail/mailsuite-apps.html?src=mpd-menu ; zoho.com/mail/features.html ; /mail/streams.html ; /mail/admin-console.html ; /mail/ediscovery.html ; /mail/mobile/ ; /mail/migration/ ; /mail/custom-domain-email.html ; /mail/help/bookmarks.html ; /mail/help/notes.html ; /mail/help/api/overview.html ; /mail/help/developer-space.html ; /mail/help/developer-platform.html ; zoho.com/workplace/ ; zoho.com/workplace/pricing.html ; zoho.com/todo/ . WorkDrive help articles "team-folder-roles-and-permissions" and "share-files-and-folders-directly-with-team-members-and-groups" on help.zoho.com were read through a fetch tool that summarizes; treat quotations from them as near-verbatim.

**Hosted suites** [V]: workspace.google.com/features/ ; learn.microsoft.com/en-us/microsoft-365/admin/admin-overview/what-is-microsoft-365-for-business ; fastmail.com/features/ , /pricing/ , /dev/ ; fastmail.help article "Custom domains with Fastmail" ; proton.me/ ; proton.me/easyswitch ; proton.me/support/email-tracker-protection ; proton.me/support/drive-shareable-link ; tuta.com ; mailbox.org/en/ ; infomaniak.com/en/ksuite ; thundermail.com ; hey.com/features/spy-pixel-blocker/ ; support.google.com/mail/answer/145919 .

**Open-source suites and clients** [V]: nextcloud.com/hub/ ; docs.nextcloud.com (theming; OCS Share API; user manual on sharing) ; cryptpad.org and docs.cryptpad.org/en/user_guide/applications.html ; bulwarkmail.org ; extensions.bulwarkmail.org ; opendesk.eu/en ; README of suitenumerique/messages ; docs.opencloud.eu (Docker quick start) ; README of nextcloud/all-in-one.

**Self-hosted mail** [V]: README of stalwartlabs/stalwart ; stalw.art/docs/install/platform/docker ; stalw.art/compare/ ; stalw.art/pricing/ ; stalw.art/blog/ ; READMEs of stalwartlabs/webadmin, vandelay and proxy ; docs.mailcow.email (install; prerequisites) and mailcow's docker-compose.yml ; mailu.io/master/compose/setup.html and requirements.html ; docker-mailserver usage page and compose.yaml ; mailinabox.email/guide.html ; xmox.nl/install/ and /features/ ; maddy.email/docker/ ; docs.iredmail.org/install.iredmail.on.debian.ubuntu.html ; poste.io/doc/getting-started .

**Usage data** [V]: selfh.st/survey/2026-results/ and its data file r2.selfh.st/surveys/annual/2026.json ; raw.githubusercontent.com/zakird/crux-top-lists (global list, October 2026) ; Google Play listing pages for 25 apps ; hub.docker.com repository API ; api.github.com repository search and releases ; litmus.com/email-client-market-share ; microsoft.com/en-us/worklab/work-trend-index/will-ai-fix-work ; labs.ripe.net article "Two providers, a stubborn plateau, and a very long tail" ; Hacker News through hn.algolia.com, stories 45672336, 50245945, 49328911 and comment searches.

**Sharing** [V]: support.google.com/drive/answer/2494822 and /2494892 and /9387535 ; support.google.com/a/users/answer/12380484 ; developers.google.com/workspace/drive/api (permissions resource; roles guide) ; help.dropbox.com/share/set-folder-permissions and /set-link-permissions ; learn.microsoft.com/en-us/sharepoint/shareable-links-anyone-specific-people-organization and /understanding-permission-levels ; learn.microsoft.com/en-us/graph/api/driveitem-createlink .

**Migration** [V]: developers.google.com/workspace/gmail/imap/imap-extensions ; /gmail/api/reference/quota ; /gmail/api/auth/scopes ; developers.google.com/identity/protocols/oauth2 ; support.google.com/cloud/answer/13464325 ; support.google.com/a/answer/14114704 , /2685650 , /9228551 ; techcommunity.microsoft.com "Retirement of Exchange Web Services in Exchange Online" ; learn.microsoft.com/en-us/graph/import-exchange-mailbox-item ; imapsync.lamiral.info .

**Extensions and API** [V]: Roundcube wiki pages Plugin-API, Skins, Plugin-Hooks ; developers.google.com/workspace/add-ons/overview ; learn.microsoft.com/en-us/office/dev/add-ins/outlook/outlook-add-ins-overview ; developer.thunderbird.net/add-ons/mailextensions ; learn.microsoft.com/en-us/graph/throttling , /change-notifications-overview , /delta-query-messages ; developers.google.com/workspace/gmail/api/guides/push ; postmarkapp.com/developer/webhooks/inbound-webhook ; resend.com/docs/dashboard/emails/idempotency-keys ; developer.nylas.com/docs/v3/email/ ; modelcontextprotocol.io/specification (versioning; authorization).

**Standards** [V]: datatracker.ietf.org API listings for jmap, mailmaint, calext, oauth and httpapi drafts ; draft texts from ietf.org/archive/id/ for jmap-filenode-22, jmap-calendars-34, jmap-tasks-07, signes-jmap-tasklists-00, jmap-mail-sharing-02, mailmaint-pdparchive-03, mailmaint-messageflag-mailboxattribute-14, gulbrandsen-jmap-ai-00 ; local copies in the shared research directory of RFC 8621, RFC 9670, draft-ietf-extra-email-snooze-00, draft-gondwana-email-big-files-01, draft-ietf-dnsop-domain-verification-techniques-13 and the IETF 127 JMAP/CALEXT minutes dated 2026-11-19 ; crates.io API for `postgresql_embedded`.

**Kith** [V, local, read-only]: `/Users/carter/Code/kith/README.md` ; `spec/03-tokens-and-delegation.md` ; `spec/04-authorization.md` ; `spec/06-vault.md` ; `spec/10-delegated-administration.md` ; `docs/roadmap.md` ; `Cargo.toml`.

**[S] secondary, not read at the source**: withdrawal of MinIO community Docker images in October 2025; Euro-Office's origin and release date.

**[R] recalled, unverified**: the `X-Gmail-Labels` header in Takeout; Apple Mail Privacy Protection mechanics; Thunderbird's remote-content default; Gmail's shortcut set and density options; SOGo theming; paid offerings marked [R] in section 11; Graph's `$value` MIME endpoint; Mox's exact port list; several cells marked [R] in the tables.

Could not be fetched: microsoft.com product pages (blocked automated clients); Apple's Mail Privacy Protection page (timeout); zoho.com/mail/help/mcp/ (403); Dropbox team-folder and download-restriction pages (not attempted).
