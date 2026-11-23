
==========================================================================================
## dns  (dns.md)

SUMMARY: The report is finished: one file (about 246 KB), sections 0 to 15. The previous agent's drafts (sections 0 to 8) are merged in order. I added section 9 (what a self-hoster's server must pass), section 10 (Rust building blocks), section 11 (data model and API), section 12 (fit with R14 to R21), and open questions, risks and sources. Section 1 was rewritten so that it matches the finished report and the reports completed alongside it. Section 1.1 lists each point of agreement and disagreement.

Changes made to stay consistent with kith.md, mail.md and cloud.md:
- **Ownership proof:** a random 256-bit token at `_kin-challenge`, written as `token=... expiry=never` (the IETF draft's form), stays published and is re-checked. A Kith `_kith` record naming the tenant's DID is accepted as an equal proof. Kin tenants are database rows that need not have a DID.
- **DKIM:** four CNAME slots (`kin-r1`, `kin-r2`, `kin-e1`, `kin-e2`), rotated every 180 days.
- **Records:** MX priorities 10 and 10; SPF `include:_spf.{op}`; reports to `dmarc-reports@`; DMARC must exist before a new domain may start sending.
- **Naming:** the "direct" publication mode is renamed `inline`, so it cannot be confused with mail.md's `direct` mail mode.

Disagreements kept on purpose:
- DMARC stage 1 uses `t=y`.
- A domain is released 30 days after ownership is lost, not 14.
- TLS reports go to an HTTPS address, not by e-mail.

New findings checked today:
- **Port 25:** DigitalOcean blocks ports 25, 465 and 587. AWS, Azure, Google Cloud, Hetzner, Vultr, Linode, Scaleway and Oracle block port 25 too. So a self-hoster needs a relay on port 2525 or over HTTPS, or a separate egress server.
- **DKIM2:** its best-practice draft says selector names "SHOULD NOT be reused". Fixed CNAME slots do reuse them. Mitigations: signatures expire before a slot is reused, dated selectors in inline mode, and an opt-in delegated selector zone.
- **hickory:** the bundled root keys include both current ones. Its default address filter misses IPv4-mapped IPv6, NAT64 and similar ranges, so the filter must be extended.
- **mail-auth:** when a name has several records it returns the first one that parses, so the checker must count duplicates itself. It has no parser for the MTA-STS policy file.
- **Certificates:** HTTP-01 and TLS-ALPN-01 both work when the customer only adds a CNAME. Let's Encrypt allows 50 certificates per domain per week, counted across everyone who issues for that domain. Renewals through ARI are exempt from all limits.

API: a JMAP vendor capability (`Domain`, `DomainRecord`, `DomainCheck`, `DkimKey`, `DnsCredential`, `HostCheck`) and a GraphQL surface built from the same type definitions. Both use the same Kith actions (`Domain.create`, `Domain.applyDns`, and so on). There is no separate REST mirror. The Postgres tables follow conventions.md. Domain history is an append-only, hash-chained log.

The api, hosting, realtime, offline and versioning reports were not finished when this one was, so their choices are not reflected.

RECOMMENDATIONS:
 - [high] Ownership proof: Persistent TXT at _kin-challenge.{domain}: "token=<32 random bytes, base32> expiry=never", one token per (tenant, domain) claim, re-checked for the life of the domain. Accept a _kith back-link naming the tenant's registered org DID as an equivalent proof (the DNS half decides). A unique index allows one holder per name; adding a domain never reveals another holder; RDAP re-registration forces a fresh dated challenge.
 - [high] Publication mode: Two modes behind one record generator. Delegated: the customer CNAMEs DKIM, DMARC, MTA-STS, TLS-RPT and the optional hosts into per-domain names under {key}.{hz}, and the operator changes the values. Inline: real values in the customer's zone, written through dns-update with a scoped API token or by hand. Hosted operators default to delegated, the Docker image to inline.
 - [medium] DKIM record design and rotation: Four CNAME slots kin-r1, kin-r2 (RSA-2048) and kin-e1, kin-e2 (Ed25519); sign with RSA always and Ed25519 except for destinations on the RSA-only list; rotate every 180 days with 48 h pre-publication, 14 days retiring and 7 days revoked; never activate an unverified slot. Inline mode with an API token uses dated selectors; offer an opt-in NS-delegated kin._domainkey selector zone later.
 - [high] SPF and DMARC: v=spf1 include:_spf.{op} ~all with a flat include, merged into any existing record and never a second one. DMARC is required before a new domain may send: p=none with rua=mailto:dmarc-reports@{domain}, then p=quarantine; t=y, then p=quarantine; np=reject as the resting state; p=reject opt-in. In delegated mode _dmarc is a CNAME, so each stage is a button.
 - [high] Checking records: Query every authoritative name server directly with a hickory-net Client (UdpClientStream::builder, TcpClientStream::exchange, recursion off, DO bit, TCP retry). Cross-check two public DoT resolvers with no local cache. Validate DNSSEC with the embedded hickory Recursor (DnssecPolicy::ValidateWithStaticKey). Apply the full rubric with exact messages and machine-readable fixes. Extend the SSRF address filter with IPv4 multicast, 198.18/15, ::ffff:0:0/96, NAT64, 6to4, Teredo and the operator's own ranges.
 - [high] On-demand certificates for mta-sts, autoconfig, ua-auto-config and mail hosts: instant-acme 0.8.5 plus Kin's own orchestrator. TLS-ALPN-01 first; HTTP-01 as the fallback and the only option behind load balancers, CDNs or serverless. One certificate per host name. Issue only for names in verified domains that resolve to the service now; ARI renewals; a token bucket for 300 orders per 3 h; per-identifier back-off. CAA at the CNAME target with accounturi and validationmethods (RFC 8657), on a DNS host that accepts CAA parameters; a second ACME CA as fallback.
 - [high] Server prerequisites for self-hosters: kin doctor mail (mail.md 9.1) runs the host.* rubric: one name for A/AAAA, PTR, EHLO and certificate; forward-confirmed PTR (mail-auth verify_iprev); outbound and inbound 25; STARTTLS and certificate; CAA; open-relay test; block lists through the embedded resolver; clock under 5 s; resolver integrity. Leaving sandbox is refused while a fail remains. On port-25-blocking platforms the wizard proposes relay on port 2525 or HTTPS, or an egress node (cloud.md 2.5). IPv6 sending is off unless a PTR exists.
 - [medium] Outside vantage point: An opt-in connect-back probe service that connects only to the source address of the HTTPS request, on a fixed port list. It returns banners, the certificate chain, the relay-test outcome and the address it saw, plus an optional loop-test mailbox. It is rate-limited, signs its answers and keeps logs for 24 hours.
 - [medium] Data model: Domain lifecycle (pending, verified, lapsing, suspended, released, expired) kept separate from derived capabilities (receive, send, dmarcStage, mtaSts, dane, hardened). Tables in conventions.md style: domain, domain_record, check_run, check_result, dkim_key, hosted_record, dns_credential, dns_write, host_certificate, and a hash-chained domain_event for history (R17). Evidence goes to the bucket.
 - [medium] API shape: JMAP vendor capability https://kin.example/ns/jmap/domains on the tenant's organisation account: Domain, DomainRecord, DomainCheck, DkimKey, DnsCredential, HostCheck with standard methods plus Domain/verify, plan, apply, export (zone, json, csv, terraform), shareSetup, history and DkimKey/rotate. Push over EventSource or WebSocket makes the setup page live. GraphQL is generated from the same structs, with one error vocabulary and Cedar actions Domain.read, Domain.create, Domain.applyDns, and so on. No REST mirror besides protocol-defined endpoints.
 - [high] MTA-STS, TLS-RPT and DANE: Host MTA-STS and TLS-RPT for customers through per-domain CNAMEs (sts-id, sts-web and tlsrpt under {key}.{hz}) with testing for 14 clean days, then enforce. Send TLS reports to HTTPS. Sign the MX zone and publish TLSA 3 1 1 for the current and next key; report DANE as active only when the customer's zone is signed.
 - [high] Making setup easy: For the hosted service, the Domain Connect synchronous flow with one signed template; the token record uses the default TXT conflict mode None. For self-hosters, DNS-provider API tokens through dns-update with a plan-and-confirm diff. Always offer copy-and-paste rows, a zone-file, JSON or CSV export and a read-only 'send to my DNS admin' link. No customer zone hosting in version 1.
OPEN QUESTIONS:
 - Should every Kin tenant get a Kith organisation DID? If so, the _kith back-link could become the default ownership proof.
 - What is the final product name? _kin-challenge, the kin- selector prefix and the {hz} zone name become permanent in customer zones, so they should be chosen and registered with IANA before launch.
 - Who operates DNS for the hosted-records zone and the DNSSEC-signed MX zone, which providers, and will Kin ever run its own authoritative servers (needed for the opt-in DKIM selector zone)?
 - Will the project run a public connect-back probe for self-hosters, accepting that it learns which addresses run Kin, or only ship the probe software?
 - In hosted mode, should DKIM start with fixed CNAME slots (recommended) or with the NS-delegated selector zone that never reuses selector names?
 - Is the project willing to sign Domain Connect onboarding agreements with GoDaddy, Cloudflare, IONOS and others, and in what order?

==========================================================================================
## e2ee  (e2ee.md)

SUMMARY: The report (203 KB, sections 0–18) merges the first agent's sections 0–6 in order. Sections 7–18 are new: JMAP surface, SDK and bridge, org hooks and settings matrix, the other apps, the browser, threat model, readable-metadata list, cost per requirement R1–R21, build order, risks, Kith changes, open questions and sources. Section 1 now has decisions D1–D27.

The owner confirmed today (requirements.md) that accounts are sealed by default, and that an org can turn on a visible compliance key or hosted mode. The design keeps one sealed format. Hosted mode, an org reader, a key service, recovery and public links are all entries in a signed, hash-chained reader list over the same ciphertext. Members' clients verify that list and refuse to write under an unauthorised reader.

- **JMAP and clients:** sealed accounts get a vendor capability that profiles RFC 8621. Metadata methods work unchanged; text filters are refused; create, copy, import and submission take client-sealed forms. Third-party clients use a Rust SDK (WASM/TypeScript/UniFFI) or a local bridge serving JMAP, IMAP, SMTP, CalDAV, CardDAV and WebDAV on loopback.
- **Org hooks:** six, none on by default: H0 metadata audit, retention and legal hold; H1 transit journal and DLP; H2 org reader agent; H3 org key service; H4 hosted mode; H5 client events. H2 starts "from now on" under quorum-signed org policy. The server rejects epoch records that lack a required reader.
- **Settings:** a tighten-only matrix from deployment to org to user to collection.
- **Other apps:** calendars use busy blobs and alarm tokens. Files get a ring per shared subtree and blob ids derived from ciphertext. Tracker blocking uses tickets minted at ingest. The collab relay is adopted, plus a `rights` field in reader entries, which `collab.md` asked for.
- **Browser:** the web tier is labelled honestly. Strict CSP and Trusted Types (now in all three engines), keys in the engine worker, a software device per browser plus PRF re-entry, a WAICT manifest emitted now, native apps as the high-assurance tier.
- **Build order:** E0 (format, vectors, Kith vault changes) comes before any data is stored, so it is on M1's critical path. This disagrees with kith.md's "No E2EE in v1" and the storage draft. The revised client.md and collab.md already agree.

RECOMMENDATIONS:
 - [high] Storage format and what 'hosted' means: One native sealed format for every app (the pvlt-style 104-byte header, a per-object key with key commitment, STREAM chunks, padding). Hosted mode is the deployment's host agent added as a reader. There is no plaintext storage path.
 - [high] Key hierarchy and sharing: Device xkey, then account ring (Kith skip-ratchet ring, revision used as epoch, lineage on removal), then an epoch inbound HPKE key pair, then collection rings, then a per-object CEK. Seal shares once per person to their epoch inbound key, not to each device.
 - [high] Inbound mail and readable metadata: Authenticate, scan, run ingest rules and thread in RAM. Seal raw, doc and summary, HPKE-seal the CEK to the inbound key, and only then answer 250. Readable fields are the RFC 8621 metadata set plus key references, verdict keywords and blind-index threading (full list in section 12).
 - [high] JMAP surface of a sealed account: A vendor capability that profiles RFC 8621. Standard method and type names; a 'sealed' property with the key envelope, part blob ids and an inline summary. Text filters and header sorts are refused, and an explicit envelope with transit/internal key envelopes is required on submission. Sealed accounts do not advertise urn:ietf:params:jmap:mail.
 - [high] Third-party clients and legacy protocols: A Rust SDK (WASM/TypeScript, UniFFI) exposing decrypted RFC 8621, JSCalendar and JSContact shapes, and a local bridge on loopback for JMAP, IMAP, SMTP, CalDAV, CardDAV and WebDAV, enrolled as its own Kith device. Server IMAP only for hosted accounts. SMTP submission allowed, with the copy marked 'not end-to-end'. App passwords are send-only on sealed accounts.
 - [high] Organisation hooks: Six composable hooks, none on by default: H0 metadata audit, retention and legal hold; H1 transit journal and DLP; H2 org reader agent ('visible compliance key'); H3 org key service; H4 hosted mode; H5 client events. H2 goes on 'from now on' under a quorum-signed settings block in the org policy root, with history only under a higher quorum. The server rejects epoch records missing a required reader. Members and internal correspondents see the readers. Custody is 'org' for org-managed accounts and 'member' for personal ones.
 - [medium] Settings matrix: Deployment sets bounds, the org chooses within them, the user within the org, and a collection may only tighten. Two marked exceptions: per-share history grants and per-calendar readable times. Org blocks and deployment bounds are signed, so clients compute the effective values.
 - [high] Public links: A link is a reader principal. An X25519 key is derived from a 256-bit secret in the URL fragment (plus Argon2id of an optional password) and listed in the ring or sealed onto one file version. Downloads are gated by the hash of a derived token; expiry, counters and view-once are enforced by the server. This supersedes the symmetric link of the first draft.
 - [medium] Calendars, contacts, files under sealing: Calendar times are sealed by default, readable per calendar for rooms. Free/busy comes from a sealed busy blob; reminders are local notifications plus jittered alarm tokens for web push; iTIP is built by the client. Contacts autocomplete in the client. Files get a ring per shared subtree, blob ids derived from ciphertext, and thumbnails made by the client. Kin states that it cannot virus-scan sealed files.
 - [medium] Tracker blocking (R4) on sealed mail: Ingest-minted proxy tickets. Ingest lists remote URLs in RAM and seals each with an HMAC ticket into the summary. The image proxy fetches only ticketed URLs, and only on approval. Internal end-to-end mail uses SSRF-limited owner requests.
 - [high] Browser: Label the web tier honestly. Use SRI, Integrity-Policy, strict CSP with 'wasm-unsafe-eval' and Trusted Types. Keep keys in the engine worker behind non-extractable WebCrypto keys and render untrusted content in sandboxed origins. Each browser is a software Kith device; a PRF-derived xkey is the re-entry path. Emit a WAICT manifest now and enforce it when browsers ship it. Native apps are the high-assurance tier.
 - [high] Build order: E0: format spec, Python reference and vectors, and Kith vault changes K1–K7 and K12 (wasm32 split, RFC 9180 HPKE, signed shares, browser xkeys) before any account data is stored. E1: sealed mail in M1, with a plaintext-canary test in CI. Org hooks follow in M2, bridge and native apps in M3, then files, calendar and documents. Independent cryptography review before 1.0.
OPEN QUESTIONS:
 - Should a SaaS deployment offer hosted mode (H4) at all, or present itself as sealed-only and leave hosted mode to self-hosters and orgs that run their own agent?
 - Custody default for organisation-managed accounts: 'org' (recommended) or 'member'?
 - Is 'no recovery kit and no org recovery means the data is gone' acceptable as the stated rule?
 - Should From and Subject ever be readable by default for orgs that want server-side sender search, or only by explicit org choice?
 - Alarm tokens on by default (web and push reminders; alarm times visible to the server) or off?
 - Are client event hooks (H5) wanted at all, given that 'opened' events record reading behaviour?

==========================================================================================
## cloud  (cloud.md)

SUMMARY: The report is complete: the first agent's drafts (sections 0 to 5.13) merged with the missing parts. Those are 5.14 (the minimal variables and what apply prints), 4.7 (what R15 to R21 mean for deployment), 6 (security baseline), 7 (other easy paths), 8 (day-one operations), 9 (default per provider and the module interface), 10 (requirements on the app and image), 11 (risks and questions) and 12 (sources). The drafts promised a source list in section 11 that was never written; it is now section 12. Two of the drafts' claims were wrong and are corrected. First, 5.9 said a failed read of the instance's DKIM data would still let the apply succeed; it would not. Second, 5.12's rollback cannot work without help from the app.

What decides the design:
- None of the three clouds lets a new account send on port 25. Every Terraform layout therefore sends through a relay by default. On AWS the module sets up SES so no credential is stored.
- The cheapest secure layout is one 2 GiB VM running Compose with Postgres in a container, files in the provider's bucket and age-encrypted backups to a second bucket. It costs $18 plus the relay on DigitalOcean, $20.07 on AWS and $23.39 on Azure per month.
- A real database standby is affordable only on AWS (about $90 a month for the whole HA layout).
- DNS: Terraform creates the record names and Kin fills in the values that only exist after first boot (DKIM keys, TLSA, MTA-STS id). AWS and Azure can limit Kin's DNS rights to exactly those records. DigitalOcean cannot, so it needs a second apply or a paste.
- Hardening: Kin runs on the host network as a non-root user with no capabilities, Docker's default seccomp profile (which blocks io_uring) and a read-only root. There is no public SSH.
- Rolling back to an older image needs `sqlx`'s `ignore_missing` setting plus Kin's own schema-compatibility marker.
- Sealed-by-default storage turns a stolen bucket, backup or database into a metadata leak only. It does not protect against someone who controls the running VM: new mail arrives in plaintext and the web client could be swapped.
- Day one needs `/livez` and `/readyz`, a single-use setup link and wizard, a nightly backup, a status page and alerts. The status page has to watch certificate expiry, because Let's Encrypt stopped emailing in 2025, and blocklists, which need a Spamhaus query key.
- Other paths, by value for effort: plain Compose on any VPS, then Coolify, Dokploy and CapRover templates using host networking, then a DigitalOcean 1-Click. Marketplaces come after 1.0.

Nothing was applied on a real cloud account. The last check found the e2ee report finished and it agrees with this one; hosting.md was still unwritten, so 4.5 defers to it.

RECOMMENDATIONS:
 - [high] Default layout created by the Terraform modules: tier = "single": one 2 GiB VM (DigitalOcean s-1vcpu-2gb, AWS t4g.small, Azure B1ms) on Ubuntu 24.04 running Compose, with Postgres 18 in a container on loopback, blobs in the provider's bucket and age-encrypted backups to a second bucket. Upgrade path to managed Postgres and then two instances with no mail lost.
 - [high] Outbound mail: outbound_mode = "relay" by default, with the relay chosen in the setup wizard. On DigitalOcean it must use port 2525 or an HTTPS API. On AWS the module prepares SES (domain identity, DKIM, MAIL FROM, a send permission on the instance role, no stored key). "direct" only after the provider lifts its block. Operators who refuse a third-party reader can use an egress node they own (about 5 euros a month).
 - [high] Terraform structure and tool: Three modules (digitalocean, aws, azure) with one interface: four required variables (domain, admin_email, region, size), the same outputs including next_steps and dns_zone_file, and a provider-free shared/dns-records module. Write code that both tools accept (>= 1.11), test on OpenTofu 1.13 and Terraform 1.17, and write the docs for tofu first.
 - [high] Secrets: Make every secret the VM can make on the VM (database password, DKIM, ACME and hub keys). Use the instance role on AWS and the managed identity on Azure, so no live secret is in state. On DigitalOcean deliver the Spaces key (and the managed database password) in user data, use OpenTofu state encryption and offer a manual paste. The setup token goes to the VM only as a hash.
 - [medium] DNS records when the zone is hosted at the provider: Terraform creates the record names and the static records. Kin writes the values that only exist after first boot (four DKIM selectors, TLSA, MTA-STS id): on AWS through a Route 53 policy limited to those exact names, types and UPSERT, on Azure through roles on single record sets. On DigitalOcean a second apply reads /.well-known/kin/dns.json, or the operator pastes. The module never overwrites an existing apex SPF or DMARC record, and CAA goes only on Kin's own hostnames.
 - [high] Container and host hardening: Rootful Docker from Ubuntu's packages. kin runs on the host network as uid 65532 with cap_drop ALL, no-new-privileges, a read-only root, default seccomp and AppArmor, no core dumps and a memlock limit. Low ports open through the host sysctl ip_unprivileged_port_start=25. Postgres and the hub listen on loopback only. Automatic reboots in a set window, live-restore, no swap on disk.
 - [high] Admin access: No inbound SSH by default: Session Manager on AWS, run-command and the serial console on Azure, nothing or Tailscale (a one-off auth key) on DigitalOcean. ssh_allowed_cidrs opens port 22 to named addresses only.
 - [high] Upgrades and rollback: Pin images by digest and check the cosign signature before upgrading. Take a pre-upgrade backup, gate on /readyz and roll back automatically on failure. auto_update = "patch". Migrations expand, switch and contract over three releases, and the app calls sqlx set_ignore_missing(true) and keeps its own schema_min_binary marker. A release manifest records digests and whether rollback is safe. Postgres major upgrades are a separate command.
 - [medium] Kith hub placement in cloud deployments: Run the hub as its own container on its own origin, id.<domain>, plain HTTP on loopback, proxied by kin. The embedded hub is for demo only (or labelled preview until a kith image exists). The HA tier waits on a Postgres-backed hub store.
 - [medium] Backups: Nightly kin backup: pg_dump plus the hub directory, keys and a blob manifest, encrypted with age to an operator key that is not on the VM. Blobs are copied incrementally. The credential can write but not delete on AWS and Azure; DigitalOcean relies on versioning. Each night the dump is test-restored before encryption; the operator runs a full restore drill monthly. WAL-G for point-in-time recovery later.
 - [high] Day-one operations built into the application: /livez and /readyz with Kubernetes meaning. A single-use setup URL and a wizard of at most four screens, including the backup-key step and the relay. A status page covering DNS, TLS expiry, MTA-STS, TLSA, port 25 out, a guided port-25-in test that shows the client address, PTR, Spamhaus through a DQS key, backups and version. Alerts by mail and webhook, plus a heartbeat URL. Prometheus metrics on loopback and JSON logs to journald with no message content.
 - [medium] Serverless and other easy paths: No serverless layout in v1. Write handlers that do not depend on the transport, and offer Fly.io only as an experimental recipe. Order of the other paths: plain Compose via kin host install, then Coolify, Dokploy and CapRover templates using host networking, then a DigitalOcean 1-Click built with Packer, a NixOS flake module, a Helm chart with the HA tier, and AWS and Azure marketplaces after 1.0.
OPEN QUESTIONS:
 - Will there be a hosted Kin service? That makes Terraform's BUSL clause relevant if the service embeds Terraform, breaks Spamhaus's free-tier terms, and makes marketplace listings worth their cost.
 - Kith hub in production: its own container on id.<domain> (recommended here and in conventions.md D17), or embedded in kin (kith.md decision 8)?
 - Should the setup wizard name a default relay provider, or show a neutral list, given that every relay reads the mail it sends?
 - Is an egress-node module (Hetzner or OVH, port 25 open) worth building as a fourth module?
 - May a server update itself to signed patch releases by default (auto_update = "patch")?
 - Should user content be served from a subdomain (u.<domain>) or a separate registrable domain?

==========================================================================================
## storage  (storage.md)

SUMMARY: I finished the storage report: one 160 KB file. The earlier agent's sections 0 to 3 are merged in and revised, and sections 4 to 13 are new. The design starts from the owner's confirmed default that every account is sealed.

- **Division of stores.** Postgres holds every mutable, counted or transactional fact. An object store (a directory, S3-compatible, Azure Blob, or Postgres for tests) holds immutable sealed bytes in e2ee.md's KINS format; "hosted" just means the server's agent is one of the key readers.
- **Archive form.** The raw RFC 5322 message is the truth, with Kin's trace headers on top.
- **Binary format.** Deterministic DAG-CBOR with no floats and integers within ±2^53. Keys use JMAP property names; the schema is in CDDL; documents are zstd-compressed before sealing.
  - I measured it in Rust: 5,485 B, 2,807 B after zstd, encode 4.8 µs, decode 2.1 µs.
  - All binary formats end up within 8% of each other once compressed. Zero-copy formats save nothing behind decryption.
- **Where the parts live.** The sealed document and summary go in Postgres, the raw message in the bucket. This disagrees with e2ee.md §6.1, which puts all three in the bucket; Postgres saves two PUTs per message and keeps every listing off the bucket.
- **Blob ids.** CIDv1 (dm-unixfs-1, SHA-256) of the sealed bytes, never of the plaintext. Parts of a message get computed slice ids, with no rows. Bucket keys are random object ids.
- **Write order.** An intent row is written first, then the object, then the reference commit. Reference counts with audits handle cleanup.
- **Deduplication.** Only identical sealed bytes, per tenant, never across tenants.
- **"The folder is the address".** Server-managed address mailboxes sit beside Inbox; the envelope recipient is kept for ever.
- **Ids and change tracking.** Email id is receivedAt in microseconds. The modification sequence is per account and taken under the account row lock, so it follows commit order. The change log is kept 90 days.
- **Serverless and poolers.** SQL rules checked against the RDS Proxy and PgBouncer docs. Push uses hints only and never NOTIFY inside a write transaction.
- **Restores.** A recovery footer on server-sealed mail, a destroy ledger, and an epoch bump on restore.
- **Sizes.** About 5.0 to 6.0 KB of Postgres per message, roughly 4.6 to 5.6 GiB per million. About 73 GiB of objects per million.

Two corrections for e2ee.md: deterministic file encryption needs a derived object id, and the recovery footer needs its agreement. The report also gives the full table list, write path and read path.

RECOMMENDATIONS:
 - [high] System of record and object store: Postgres holds every mutable, counted, filtered or transactional fact. The object store (backends: fs, S3, Azure Blob, pg) holds only immutable sealed bytes, with nothing mutable in the bucket in v1. Every content object is sealed in e2ee.md's KINS format, with no plaintext mode; 'hosted' means the host agent is a reader of the keyring.
 - [high] Message document format: Deterministic DAG-CBOR with no floats, integers within ±(2^53−1) and JMAP property names as keys. Schema in CDDL (kin-doc, kin-sum, arrival as in §4.6), zstd-3 before sealing, encoded with serde_ipld_dagcbor 0.7. By default, leave ARC-* and DKIM-Signature headers in the raw message only (listed in headersOmitted).
 - [medium] Where the sealed parts of a message live: raw: one KINS stream object in the bucket, 64 KiB chunks, one per recipient account in v1. kin-doc (Padmé-padded) and kin-sum (1 KiB class): bytea columns in Postgres email_content. The doc keeps its own blobId, served from the row, and an Email/get option returns it inline.
 - [high] Blob identifier and part ids: blobId = CIDv1 under dm-unixfs-1 (sha2-256; raw leaf up to 1 MiB, balanced dag-pb above, 64 MiB segments for larger files) computed over the stored sealed bytes. Plaintext digests exist only inside sealed metadata. Part ids are slice ids: 's' + base32 of the base CID plus 1 to 4 (offset, length, transfer-encoding) steps, at most 131 characters. A sealed server maps them to ciphertext chunk ranges.
 - [high] Object keys, write order, garbage collection: Bucket key v1/<tenant>/<2 hex>/<random 128-bit object id>, with no metadata. Write an intent row in an 'object' table, then PUT with crc64nvme (fallbacks: crc32c, SigV4 signed payload, Content-MD5, verify-after-write), then commit the references. Use transactional reference counts, with weekly and monthly audits that only alert. gc_grace must be at least the PITR window.
 - [high] Deduplication scope: Deduplicate only identical sealed bytes, keyed per tenant: retries, copies and internal mail that reuses the sender's sealed blobs. Plaintext equality is used only inside one keyring for files (keyed-deterministic content keys), and that also needs a derived header object_id. Never deduplicate across tenants. Quota charges the full sealed size per account.
 - [high] 'The folder is the address': Give each provisioned address a server-managed address mailbox (readable name, vendor deliveryAddress) under one 'Addresses' parent, and also file mail in Inbox (per-address alsoInbox, default true). Store the envelope recipient for ever: readable delivered_to, a sealed arrival record and a Delivered-To header. Plus-address tags never create mailboxes; a catch-all is one mailbox; Bcc and lists follow the RCPT; sent mail is optionally filed under the sending address; exports produce mail/Addresses/<address>/.
 - [high] Ids and change tracking: Email id = receivedAt in microseconds, bumped +1 on collision, so id order is receivedAt order. Thread id = id of its first email. Other ids come from an account counter; no sequences on hot paths. The account row lock serialises modseq per account, so it follows commit order. State strings encode (epoch, modseq, time). change_log is partitioned monthly and kept 90 days. Mailbox/changes reads the mailbox table directly (modseq plus a modseq that ignores counts).
 - [high] SQL that works under poolers and serverless hosts, isolation and push: Use one explicit transaction per unit of work, with `SET LOCAL kin.tenant_no` inside BEGIN and FORCE ROW LEVEL SECURITY on tenant_no. Request handlers never use LISTEN, advisory locks, SQL PREPARE, temp tables or nextval, and statements stay under 16 KB. Push is hint-only after commit through a per-process notifier; NOTIFY runs in its own transaction or is replaced by bus adapters (AMQP, SNS/SQS, NATS).
 - [medium] Search: Sealed accounts: no server index. Text filters return unsupportedFilter and the client uses SQLite FTS5. Hosted accounts: email_fts with a tsvector built from tokens made in Rust and a btree_gin index on (account_no, tsv), plus email_index for sorting; both are dropped when an account leaves hosted mode. Version 2: per-account Tantivy indexes whose segments are sealed objects.
 - [medium] Durability, restores and history: Server-sealed inbound objects carry a recovery footer (95-byte key envelope plus ids, sealed under a deployment recovery key; about 376 B). Keep a signed destroy ledger in a bucket that is never restored, and bump account epochs on restore. History follows the JMAP Object History draft: destroyed emails keep their id for 30 days, records are copied on write into record_version, file versions form a DAG with parent links that holds refcounts. Offer both client export and sealed export.
 - [medium] Multi-recipient inbound and the smallest deployment: v1: one sealed raw object per recipient account, with all per-recipient work done before the 250 (this differs from mail.md P1). v2 option: one object per SMTP transaction with per-recipient envelopes. Smallest install is Postgres plus a directory: all-in-one image with Postgres 18, compatible with Postgres 17, CI on 17/18/19; the compose s3 profile uses Garage, SeaweedFS or RustFS, not MinIO.
OPEN QUESTIONS:
 - For one inbound message to many local recipients: is one sealed object per recipient acceptable in v1, or do announcements to thousands of staff need the shared per-transaction object early?
 - Should mail to an alias also land in Inbox by default (alsoInbox true, the recommendation), or should address mailboxes replace Inbox as the owner first suggested?
 - What history retention defaults: 30 days for destroyed mail and 90 days for record versions, with legal hold unlimited?
 - In hosted mode, may Postgres hold plaintext search and sort indexes, or should hosted search wait for sealed Tantivy segments?
 - What point-in-time-recovery window should be used? It also sets gc_grace, how long deleted blobs linger.
 - Will e2ee.md adopt the recovery footer, the derived object_id for deterministic file encryption, and doc/sum in Postgres with doc keeping its blob id?

==========================================================================================
## client  (client.md)

SUMMARY: Web client design for Kin, 2026-11-22. UI: Leptos, client-side rendered behind a static HTML shell. The previous agent measured Leptos and Dioxus building the same routed 10,000-row app with only cargo and wasm-bindgen 0.2.127: 96.9 KB against 140.2 KB brotli, and about half the script time per scroll frame. The suite ships one WASM binary per app (mail, calendar, drive...) sharing a kin-shell crate, with one installable manifest per app.

The engine (JMAP sync, SQLite with FTS5 on OPFS, outbox, keys of sealed accounts) runs in a dedicated worker of a leader tab elected with Web Locks. It talks to the UI through a postcard protocol, kin-proto, sketched in §13.

Revisions forced by owner decisions and finished reports:
- Accounts are sealed by default, so the client decrypts, sanitizes and searches.
- Sign-in becomes a backend-for-frontend cookie session (kith.md decision 9: Kith v0.3.0 has no CORS on its token endpoint and no DPoP), so no token reaches script.
- The transport is WebSocket (RFC 8887) when the session offers it, else HTTP POST plus server-sent events.
- Notes become CRDT documents; tasks, events and contacts use compare-and-swap with a three-way merge.
- Tiptap/ProseMirror and PDF.js run as sandboxed islands, and compose uses the editor island from the start.

New measurements:
- With sandbox="allow-scripts" and a strict CSP, an injected `<meta http-equiv=refresh>` or `<link rel=prerender>` still reached a tracker, and `preconnect` and `iframe` opened connections. Only parsing into an inert DOMParser document plus a second-line element filter stopped all four. So the no-remote-content guarantee (R4) rests on the sanitizer and the frame bootstrap, with CSP as the backstop.
- Blob URLs made by the parent fail inside the opaque-origin frame; blob URLs the frame makes itself load.
- `prefers-color-scheme` inside the frame follows the iframe element's `color-scheme`, so the host decides whether a message's own dark styles apply.
- wasm-opt -Oz saves at most 2.2% of brotli bytes and makes 4 of 8 files larger.

Approved remote images: the engine fetches them through the server's proxy (by index, or with e2ee.md's ingest-minted tickets for sealed mail) and hands the frame bytes, so the frame never touches the network.

App shell: CSP plus enforced Trusted Types through a default policy (Leptos builds templates with innerHTML; web-sys has no Trusted Types bindings), SRI and Integrity-Policy.

Skins: DTCG 2025.10 tokens with resolver modes, compiled to light-dark() CSS.

Plugins: opaque-origin iframes with a CSP generated from the manifest, plus host-rendered cards, both described in WIT.

The report also covers push, the APG accessibility patterns, Fluent with Intl, budgets, the crate layout, and the theme and plugin sketches.

RECOMMENDATIONS:
 - [medium] UI framework and build: Leptos, client-side rendered (0.8.23, move to 0.9 when it is final), with a static HTML shell. Build with plain cargo and a cargo xtask that links wasm-bindgen-cli-support at the version in Cargo.lock; scripts/build-web.sh wraps it.
 - [medium] Splitting the suite: One WASM binary per app sharing the kin-shell crate; each app is its own page and installable manifest scope. The engine is shared through the leader tab. Use #[lazy]/wasm-split only inside an app, later.
 - [medium] Local store and multi-tab: SQLite (rusqlite over sqlite-wasm-rs, opfs-sahpool VFS, FTS5) in a dedicated worker of a leader tab elected with Web Locks; followers proxy over a MessagePort or BroadcastChannel. Use a separate client Cargo workspace until Kith moves to rusqlite 0.41 or later, and pin an SQLite of 3.54 or later.
 - [high] Sign-in and API authentication: Backend for frontend (kith.md decision 9): Kin's server is the OIDC client at the Kith hub and sets a __Host-kin_session cookie (HttpOnly, Secure, SameSite=Strict). Every API call carries a custom CSRF header, because Safari sends no Sec-Fetch-* headers.
 - [medium] Sync transport: A Transport trait. Use JMAP over WebSocket (RFC 8887) when the session advertises it, authenticated by the session cookie with an Origin check on the upgrade. Otherwise use HTTP POST plus the event source read with fetch streaming. Repair every gap with /changes.
 - [medium] Rendering untrusted mail: Sanitize in a recyclable worker with one kin-sanitizer crate shared with server ingest. Render in iframe sandbox="allow-scripts" (opaque origin) whose document carries its own CSP header, served from the user-content host (u.<domain>) when one exists. A hash-pinned bootstrap parses into an inert DOMParser document, applies a second-line element filter, then adopts the nodes. The tracking corpus in three engines gates every release.
 - [high] Remote content after approval (R4): The frame never touches the network: default-src 'none'; img-src blob: data:. The engine fetches approved resources through Kin's proxy (by index for hosted accounts, with ingest-minted tickets for sealed accounts, e2ee.md D23), caches them in OPFS and transfers the bytes. The frame makes its own blob URLs.
 - [medium] App-shell hardening: Strict CSP with only 'wasm-unsafe-eval'. Enforce Trusted Types with a default policy defined in kin-boot.js: allowlist the shape of Leptos template strings and the worker and module URLs. Add SRI on every script and on the WASM fetch, Integrity-Policy: blocked-destinations=(script), and a WAICT manifest in report mode.
 - [medium] Skinning: Themes are DTCG 2025.10 token files plus a DTCG resolver document (light, dark and high-contrast contexts). A kin-theme crate validates contrast and compiles them to light-dark() custom properties in cascade layers, also emitting kith-hub's nine variables. Component CSS uses stylance CSS modules, with no style strings in templates.
 - [medium] Plugins: Two tiers described by one WIT package: sandboxed opaque-origin iframe plugins speaking JSON-RPC over a MessagePort, each with a CSP generated from manifest network.allowedDomains (Figma's model); and host-rendered cards fed by plugin servers. *.current capabilities are scoped to a user gesture. Plugins are Kith OAuth clients, allowed by Cedar tenant policy. Server side gets signed webhooks and WASM filter components only where the server can read the message.
 - [high] Size optimisation and budgets: opt-level z, fat LTO, one codegen unit, panic=abort. Run wasm-opt only where the output is smaller after brotli. The xtask fails the build above 300 KB brotli per app's main-thread WASM, 450 KB for the engine and 250 KB for the sanitizer; CI runs the CDP scroll and startup tests, nightly runs on a real phone.
 - [medium] Accessibility and internationalization: APG grid for the virtualized message list (the focused row is always rendered), feed for threads, tree for folders. A configurable keymap with a single-key off switch (WCAG 2.1.4). Fluent for messages, Intl through js-sys for formatting, and jiff in the calendar chunk with TZif data fetched per zone.
OPEN QUESTIONS:
 - Owner: is a page load of a few hundred milliseconds when switching between apps acceptable, in exchange for independent per-app bundles and per-app installs?
 - Owner: on the web, should sealed accounts default to 'stay unlocked on this device' (notifications show sender and subject) or 'unlock with passkey' each session?
 - Owner: in dark mode, should designed HTML mail have its colours adapted by default, or be shown as the original on a light card?
 - Owner: should the project run a community plugin index in year one, or allow only tenant-installed signed packages?
 - Owner: may CodeMirror 6 join Tiptap and PDF.js as a third editor island (collab.md D21)?
 - Kith/e2ee: will the hub support WebAuthn related-origin requests (or a separate vault passkey), so that PRF unlock can run from Kin's origin?

==========================================================================================
## tracking  (tracking.md)

SUMMARY: The complete report is written, 160 KB in one file. There was no draft to merge. I worked from the previous agent's 136-vector corpus, reading the harness code to interpret each configuration. I extended it this session, all in headless Chrome 158:
- DNS-level runs: NetLog with real resolution of .test names.
- A script-enabled opaque-frame harness with innerHTML and DOMParser bootstraps.
- A test of CSSOM styling under style-src 'none'.
- A rerun of the parent-built-frame check.

Results:
- With no protection, 98 of 115 auto-firing vectors reach the network.
- iframe sandbox alone: 94.
- Sandbox plus a strict CSP, delivered by meta, by header, by the header sandbox directive or inherited from the page: 6 still leak:
  - link rel=prerender: a full GET carrying User-Agent and Accept-Language.
  - preconnect and dns-prefetch+preconnect: TCP connections.
  - iframe and frame src: speculative TCP connections.
  - dns-prefetch: a DNS lookup.
- The CSP spec says prefetch, prerender and resource hints fall under default-src; Chrome does not enforce it.
- A scripts-enabled frame fed by innerHTML adds meta refresh.
- CSP blocked all 88 attribute, CSS and SVG vectors that fired under the sandbox.
- ammonia 4.2.5 configured strictly stops all 136. A plausible mail configuration leaks 7 through two gaps: url() nested in image-set/cross-fade is not scheme-filtered, and srcset/background are not treated as URL attributes.

The design defines guarantee G0: no DNS, TCP or HTTP activity from message content, to any host including Kin's, before approval. It has five layers:
- (a) Sanitizing at ingest, in RAM, before sealing.
- (b) The same Rust crate in WASM emitting a typed render tree that cannot hold a URL.
- (c) An opaque sandbox allow-scripts frame with a constant header CSP (including sandbox and style-src 'none'). A fixed-table bootstrap builds it via CSSOM, and it never gets network access.
- (d) A proxy that fetches only ticketed URLs, once, and stores the bytes with the message. Its SSRF guard comes from the IANA registries.
- (e) Tracker heuristics and an own Apache-2.0 list that stay active after approval.

Approval choices are once, sender, domain or never. "Always" needs DMARC pass or aligned DKIM. Content from "always" senders is fetched when mail arrives.

The JMAP model adopts jmap.md's capabilities with refinements and gives the doc.remote schema storage.md asked for. Where this differs from client.md, ecosystem.md and product.md, the report says why. The test plan includes a browser-as-oracle completeness check and a CI canary in three engines.

RECOMMENDATIONS:
 - [high] What the browser receives for an HTML message: Never sender HTML: kin-sanitizer emits a typed render tree with no URL-bearing variant, posted as an opcode stream and built by a fixed-table bootstrap (allowlisted tags and attributes only, styling through CSSOM only, images as frame-minted blob: URLs, anchors carrying only an index).
 - [medium] Rendering surface and its policy: Opaque-origin iframe with sandbox="allow-scripts" only. Its constant document is served with: CSP 'sandbox allow-scripts; default-src none; script-src sha256 of the bootstrap; img-src blob: data:; style-src none; form-action none; base-uri none; frame-ancestors the shell; Trusted Types', Referrer-Policy no-referrer and a Permissions-Policy that denies every feature. Serve it from the shell origin and precache it; use a separate registrable domain only in hardened deployments. Never loosen the policy on approval.
 - [high] Sanitizer engine: Write kin-sanitizer on html5ever 0.40.1, cssparser 0.38.0 and url 2.5.9, parsing with scripting disabled and dropping svg and math with their subtrees. Use ammonia 4.2.5 only as a differential test oracle and as a source of allowlists.
 - [high] Where sanitizing runs: Both: at ingest in RAM before sealing (remote-content report, tracker verdicts, previews, proxy tickets), and in the client, where it is authoritative for display, re-run on any sanitizer or tracker-list version change, and used for sender-encrypted and offline mail.
 - [high] Default and approval choices: Nothing loads by default. Offer load once, always for this sender, always for this domain, and never. Known trackers stay blocked after approval. Fetch every approved resource in one batch, never lazily and never on interaction.
 - [medium] When approved content is fetched: For 'load once', fetch at approval. For 'always' senders, fetch when the message arrives: at ingest for hosted accounts; in sealed accounts, by the background sync engine, or at ingest only if the user opts a rule in as server-readable.
 - [high] Proxy design: kin-rcproxy: fetch only URLs that carry an ingest-minted HMAC ticket (e2ee.md D23), once per message and resource, and store the bytes with the message (sealed in sealed accounts). Send no cookies, Referer, client hints, Accept-Language or conditional requests, and one published User-Agent. Resolve once with hickory-resolver and pin the address. The deny set is built from the IANA special-purpose registries plus multicast, NAT64, 6to4, Teredo and 168.63.129.16. Allow ports 80/443 only, at most 3 re-checked redirects, size and time caps. Accept PNG, JPEG, GIF and WebP only, re-encoded; refuse SVG.
 - [high] Trust for 'always' rules: Offer and apply 'always' only when Kin's Authentication-Results shows dmarc=pass for the From domain (RFC 9989), or no DMARC policy plus an aligned DKIM pass. Check at the offer and every time the rule applies. ARC never substitutes. Expose the result as Email.authenticatedFrom.
 - [high] Tracker intelligence: Keep Kin's own Apache-2.0 list (spec/trackers/*.toml), seeded with attribution from MailTrackerBlocker and Simplify (BSD-3) and from Trocker and DuckDuckGo's tracking parameters (Apache-2.0). Combine it with structural heuristics: size up to 2x2, hidden by CSS, the recipient address or its hashes in the URL, high-entropy tokens, learned hosts. Offer EasyPrivacy only as an optional operator download, and exclude Disconnect and DuckDuckGo Tracker Radar.
 - [high] Link handling: Anchors carry only an index (href='#kin-l-n'); the frame posts clicks to the parent. A gate then: unwraps known redirectors locally (SES /CL0/<encoded>, Google /url?q=, Safe Links, Proofpoint), strips utm_* and the listed parameters, and shows the registrable domain plus text/destination mismatch warnings. It opens with noopener,noreferrer and resolves opaque redirects only on request.
 - [medium] JMAP data model: Adopt jmap.md's remote-content and sender-trust capabilities, with these refinements: a RemoteContent/fetch method (tickets for sealed accounts) returning blobIds; Email.authenticatedFrom; SenderRule gaining prefetch, serverReadable, requireAuth and source, and refusing 'allow'; the doc.remote CDDL schema in the sealed doc record for storage.md. Expose the same types in GraphQL.
 - [high] How to prove the guarantee: Make the section-1 harness a release gate in Playwright Chromium, Firefox and WebKit plus a periodic Safari job:
- per-vector hostnames and TCP canaries, and DNS observation through NetLog;
- interaction driving;
- zero events before approval, exactly one proxied fetch per non-tracker reference after it.
Add golden, invariant, fuzz and ammonia-differential tests; a browser-as-oracle completeness test on 1,000+ real messages; raw-configuration engine canaries; and a kin selftest privacy command in the Docker image.
OPEN QUESTIONS:
 - Should prefetch at delivery for 'always' senders be on by default (recommended), or off as product.md proposes?
 - Should hosted accounts offer 'protect my other mail apps', rewriting remote URLs in the IMAP copy, which breaks DKIM and S/MIME on that copy?
 - Should an explicit 'load everything, trackers included' choice exist at all?
 - Which project-owned domain will host the vendor capability URLs and the proxy's published identity page and User-Agent?
 - May an organisation force-allow remote content over a user's 'never' rule, for example for internal newsletters?
 - Should Kin display BIMI logos, which requires a per-domain fetch by the server at delivery?

==========================================================================================
## ecosystem  (ecosystem.md)

SUMMARY: The full ecosystem report is written to ecosystem.md (2,010 lines). It reuses the earlier agent's data and adds a second probe workspace that matches the proposed dependency table. That probe resolves, type-checks on rustc 1.100 and passes the proposed deny.toml.

1. **Stalwart.** Stalwart 1.1.1 is unusable as a base: every source file is AGPL-3.0-only OR LicenseRef-SEL, or SEL only. Multi-tenancy is an Enterprise feature, and the SELv2 licence needs a paid, domain-bound key. In October 2026 Stalwart moved calcard, sieve and jmap-tools into that monorepo and archived their repos, so calcard 0.3.14 is the last permissive release. Kin should use mail-parser, mail-builder, mail-auth and smtp-proto with exact pins, pin calcard =0.3.14 and be ready to fork. Stalwart stays only as a test oracle in CI.
2. **Server stack.** tokio 1.54.1, axum 0.8.9, rustls 0.23.46 on aws-lc-rs, and instant-acme for certificates. sqlx 0.9.1 on Postgres only, with tests using one database per test cloned from a template. object_store 0.14.2 for buckets. SHA-256, CIDv1 and DAG-CBOR for content addressing. jiff 1.0 for time, which disagrees with conventions.md's `time` crate because a calendar needs time zones. cedar-policy =4.13.0 to match Kith. wasmtime 51 for plugins; WASI 0.3 support is on by default in its WASI crate.
3. **Kith conflicts.** Embedding Kith 0.3.0 adds three RustSec advisories; RUSTSEC-2026-0459 (bundled SQLite) is new to this report set. It also adds a second HTTP/TLS stack (reqwest 0.12 with ring). Its rusqlite 0.40 cannot share a Cargo workspace with the client's rusqlite 0.41 because of cargo's `links` rule. This was reproduced here.
4. **Licence policy.** The deny.toml allows ten licences globally, plus named exceptions for MPL-2.0 (the CSS crates behind ammonia and lol_html) and BSL-1.0. It bans AGPL/GPL crates, OpenSSL, libgit2-sys and bincode, and allows Kith as a git source.
5. **Docker.** One static musl binary per architecture, built natively. Verified: it links and runs on distroless/static. `slim` runs on distroless/static, and `aio` (the default tag) is alpine:3.24 plus PostgreSQL 18.7. Alpine's PostgreSQL adds 42.8 MB installed (17.3 MB download); initdb takes 2.0 s, start 0.12 s. musl is wasmtime's lowest support tier and Kith only tests glibc, so CI must test the built images. Inside the container the ports are 8080, 8443, 2525, 4465 and 5587. Docker allows non-root low ports, Kubernetes does not. The Dockerfile passes BuildKit's check, the Compose file validates, and all action commit pins match their tags.
6. **R15–R21 crates.** Inventoried with versions, licences and wasm32 support. async-graphql has stalled (no release since 2026-01-20).

Side effect: rust:1.100-alpine3.24 (about 1 GB), alpine:3.24 and distroless/static were pulled into the local Docker image store; `docker image rm` removes them.

RECOMMENDATIONS:
 - [high] Server foundation: Write Kin's own server on Stalwart's permissive libraries (mail-parser 1.0.1, mail-builder 2.0.1, mail-auth 0.15.1, smtp-proto 0.2.5) plus hickory-resolver and rustls. Run Stalwart only beside it in CI, as a JMAP and FileNode oracle.
 - [high] Frozen Stalwart crates: Pin calcard = "=0.3.14" (and jmap-tools =0.1.8 if used) and keep a fork-ready copy of the last permissive tag. Pin mail-parser, mail-builder and mail-auth exactly. Never copy code from the Stalwart monorepo.
 - [high] Rust toolchain: Pin rust-toolchain.toml to 1.100.0 with the wasm32-unknown-unknown target and the clippy, rustfmt and llvm-tools-preview components. Set rust-version = "1.98" in [workspace.package] and inherit it in every member.
 - [high] TLS crypto provider: Use rustls 0.23.46 with aws-lc-rs 1.19 everywhere and call install_default() first thing in main. Use the AWS SDK with default-https-client and never its rustls feature. Use async-nats with default-features = false.
 - [high] Data layer and tests: Use sqlx 0.9.1 on Postgres only, with run-time checked query() calls and sqlx::migrate! at start. In tests, use one Postgres server and a database per test cloned from a migrated template. Put object_store 0.14.2 (aws, azure, built-in memory and local backends) behind Kin's own trait, with s3s 0.17 as the fake.
 - [high] Kith alignment and the links conflict: Pin cedar-policy = "=4.13.0". Ask Kith to move to rusqlite >= 0.41, reqwest 0.13 and the RustCrypto 0.14 generation. Until then, keep the WASM client in its own Cargo workspace, or on rusqlite 0.40.
 - [medium] Licence policy: Adopt the validated deny.toml from section 10.2 of the report.
 - [high] Content addressing and serialization: Use SHA-256 (sha2 0.11.1), CIDv1 (cid 0.11.3, multihash-codetable 0.2.2) and DAG-CBOR (serde_ipld_dagcbor 0.7.0) for stored records, and serde_json for the wire. No blake3; ban bincode.
 - [medium] Time library: Use jiff 1.0.2 with jiff-sqlx 1.0.0 for Kin's own code, instead of conventions.md's time 0.3.
 - [medium] Image libc and bases: Build one static musl binary per architecture in rust:1.100-alpine3.24, with jemalloc as the allocator. Ship slim on distroless/static-debian13:nonroot and aio on alpine:3.24 + postgresql18, with base images pinned by digest. CI runs the test suites inside the built images; keep a glibc cc-debian13 target as the fallback.
 - [medium] Zero-configuration docker run: Make aio the default tag. When KIN_DATABASE_URL is unset it runs initdb (builtin C.UTF-8 locale) and starts PostgreSQL 18 itself on a Unix socket. Use Compose with slim + postgres:18 for real installs. Reject postgresql_embedded, PGlite/Oliphaunt and a SQLite backend.
 - [medium] Build, publish and run: Use a multi-stage Dockerfile with cargo-chef 0.1.78 and one native amd64 and one arm64 job, each pushing by digest, then one manifest job. Add BuildKit SBOM and provenance (mode=max) and a cosign keyless signature, with actions pinned to the verified commits. Listen on 8080, 8443, 2525, 4465 and 5587 inside the container, mapped by Compose and Helm. Tags: X.Y.Z, X.Y, X from 1.0, edge, nightly and sha-, plus a -slim suffix. Ship cargo-about licence notices in the image.
OPEN QUESTIONS:
 - Should Kin's binary embed the Kith hub for the one-container trial (kith.md), or should Kith publish its own image for Compose (conventions.md D17)? This report assumed embedding.
 - Is MPL-2.0 acceptable for the four CSS crates (cssparser, cssparser-macros, dtoa-short, selectors) that ammonia and lol_html pull in? Unmodified use is compatible with Apache-2.0, but they are the only weak copyleft in the server.
 - Accept a static musl binary over glibc (against conventions.md D4), with CI testing the shipped images on both architectures?
 - Should the bare major tag (kin:1) be the play image (aio, chosen here, as product.md's demo command implies) or the production image (slim)?
 - Publish to GHCR only, or also mirror to Docker Hub, which needs an account and a long-lived token?
 - Will Kith take the dependency upgrades (rusqlite >= 0.41, reqwest 0.13, RustCrypto 0.14 generation) that remove three advisories and the links conflict?

==========================================================================================
## collab  (collab.md)

SUMMARY: Answer: don't use Google Wave's technology. Wave ran operational transformation on the server: the server reads, transforms and rebroadcasts every operation. That can't work with sealed by default, which the owner confirmed on 2026-11-22. Use a CRDT whose updates the server cannot read. Clients merge. A stateless relay authenticates, orders (Postgres), stores and fans out signed, sealed records and snapshots. Keep four Wave ideas: hash-chained signed history (now checked by clients), one home relay per document, robots as keyed agent participants, and playback. Drop Wave's single data model for mail and documents.

Stack (follows the owner's decisions): yrs 0.28.2 (MIT) everywhere, in the engine worker, on the server and inside the sandboxed editor island. Tiptap/ProseMirror handles rich documents and PDF.js handles PDFs. CodeMirror 6 for Markdown and plain text needs the owner's yes. No binding between yrs and ProseMirror exists, so Kin must port y-prosemirror (2,192 lines of JavaScript) to Rust. Test it against y-prosemirror plus yjs as an oracle. This is the largest new risk, estimated at 6 to 10 engineer-weeks. Loro is the fallback.

Relay records use fixed-width fields with about 180 bytes of overhead. Each (device, session) gets its own key derived from the Kith ring key. Every record carries an Ed25519 device signature and the full 32-byte chain hash of what its author had seen, which gives fork consistency. The first draft's 8-byte hash could be broken with about 2^32 work. Clients compact the log into sealed snapshots, accepted only if they cover more; other clients check snapshot content; a tail quota caps the log. Keys follow the e2ee draft: a document is a collection ring; adding a reader moves the epoch, removing one starts a new lineage. Organisation access means visible ring membership: a compliance key (H2) or hosted mode (H4).

A document is a FileNode whose blob is its open-format rendition (Markdown for notes). The CRDT state sits beside it as a vendor property, and edits made by other tools are merged in. Versions are save points in a signed per-document DAG, listed through versioning.md's API; JMAP object-history fits. Transport starts with HTTP POST plus server-sent events, WebSocket later. Lambda's on-demand timeout went to 30 minutes on 2026-11-19, so serverless streams reconnect and resume by sequence number. Office files: preview and export in the client; Collabora over WOPI only in hosted mode; ONLYOFFICE is out (AGPL).

RECOMMENDATIONS:
 - [high] Concurrency model for realtime documents: CRDT merged on clients behind a relay that only orders, stores and fans out sealed records; do not use Wave-style server OT
 - [high] CRDT library: The Yjs data model through yrs 0.28.x everywhere (engine worker, editor island, server), as the owner decided; keep Loro 1.18 as the fallback and keep the relay CRDT-agnostic
 - [medium] Editor binding and where the CRDT runs on a device: Write kin-doc-pm (Rust port of y-prosemirror's sync, cursor and undo logic) and kin-doc-cm (of y-codemirror.next); run them in the island beside a second yrs replica that syncs with the engine's replica as a peer; test against y-prosemirror plus yjs as an oracle in CI
 - [high] Editors: Tiptap 3 core on ProseMirror in a sandboxed opaque-origin iframe (connect-src 'none', WASM bytes passed in) for rich documents; CodeMirror 6 for Markdown notes and plain text if the owner agrees; one editor bundle shared with mail compose
 - [high] Relay protocol and integrity: Own stateless relay with append, read-since and subscribe; Ed25519 device signature on every stored record; Postgres-assigned seq and rolling SHA-256 chain hash; every record carries the full 32-byte chain hash of the prefix its sender applied; clients refuse rollbacks and content-check snapshots
 - [high] Record format: Fixed-width big-endian log records ('KINL', about 180 bytes overhead) using the e2ee suite registry (XChaCha20-Poly1305), per-(device, session) keys derived by HKDF from the ring key K(l,e), counter nonces, 64-byte padding; snapshots as e2ee stream objects referenced by a signed 0x10 record; vectors and a Python reference before code
 - [medium] Keys and organisation modes: One collection ring per document (child of its folder ring), shares sealed once to each person's account epoch key; epoch +1 for from-now-on readers, lineage +1 on removal; compliance key = org reader agent (e2ee H2), hosted = host agent (H4), both visible in member lists; relay refuses stale-epoch records and clients re-seal
 - [high] Compaction and retention: Clients compact when the tail exceeds max(256 KiB, snapshot size) or 2,048 records; the relay accepts a snapshot only if it covers more than the current one; an 8 MiB tail quota forces compaction; fine-grained tail kept 30 days; (seq, chain_hash) kept forever
 - [medium] What the file tree stores for a collaborative document: FileNode blob = the open-format rendition (Markdown, text, HTML; XLSX later), written at save points by If-Match; CRDT state (docId, ring, head, snapshot ref) as a vendor property; merge outside edits to the rendition back into the CRDT
 - [medium] Version history for documents (R17), split with versioning.md: A version is a save point: rendition plus a signed snapshot reference naming parent snapshots and the covered chain hash (a git-like DAG per document), listed and restored through versioning.md's API (JMAP object-history-04 fits); restore is a forward edit; playback from snapshots plus the retained tail
 - [high] Transport, fan-out and hosting modes: HTTP POST plus one server-sent-events stream per engine resumed by Last-Event-ID = seq first; WebSocket binding on realtime.md's socket second; bus carries (doc_id, seq) hints only; on serverless, streams reconnect every 15 or 30 minutes
 - [high] PDFs and Office files: PDF.js in a sandboxed island with scripting off; client-side DOCX/XLSX previews and exports; Collabora Online over WOPI only as an optional hosted-mode container; do not ship ONLYOFFICE/Euro-Office
OPEN QUESTIONS:
 - May CodeMirror 6 be a further JavaScript island for Markdown notes and plain text? If not, notes use ProseMirror with a one-block plain-text schema.
 - Should a newly added collaborator see earlier versions by default, or only from when they joined?
 - In sealed mode, is a 'waiting for a key until a steward's device is online' state acceptable for people who join dynamic groups?
 - How long should the relay keep fine-grained history for playback (proposed: 30 days)?
 - Is per-record authorship (who typed what, when) wanted in audit, or only who saved which version? This decides whether to keep the tail's signatures after compaction.
 - Should Kin implement Open Cloud Mesh, which also gives plain file sharing with Nextcloud, ownCloud and CERNBox?

==========================================================================================
## offline  (offline.md)

SUMMARY: The report is finished: offline.md, 1,756 lines, sections 0 to 12, built on client.md §3, collab.md, cryptpad.md and the e2ee drafts. It covers installable apps, the suite app manifest, offline storage and keys, sync and conflicts, prior art, the E2EE twist, UI, testing and Rust/WASM crates, and ends with both manifest schemas, the offline policy table, the queue protocol, the conflict table and a build order.

Recommendations that shape the architecture:
- **Install model:** one origin per tenant, with one Web App Manifest per app on its own path (/mail/, /calendar/ and so on). Each app gets its own service worker; the launcher lives at /home/, never at "/". This goes against web.dev's subdomain advice, because Kin wants one local copy of the data, one sync connection and one device-key enrolment per browser.
- **kin-app.json:** one manifest per app is the single source of truth. The build generates the Web App Manifest, service-worker tables, CSP, scopes, sync rules and settings screens from it.
- **Safe resend:** a vendor JMAP idempotency extension, with dedupe records written in the same transaction as each method call's effects. Writes use ifUnchangedBy from conditional-03, which I read today.
- **Never send twice:** three guards. The server allows one live submission per draft; the client checks EmailSubmission/query before any resend; the transit seal is made at send time.
- **Merging under E2EE:** chosen per data type. Mail and files split readable metadata from immutable sealed content. Calendar, contacts and tasks use sealed versioned objects with a revision check and a three-way merge on the client (Etebase's model). Notes and documents use yrs.
- **Hosted mode** lets the server run the same merge code, so Kin's own client keeps one code path.
- **Service worker:** small generated JavaScript, with Rust/WASM loaded only inside push handlers. This bends the owner's Rust-only rule.
- **Background Sync, Periodic Sync, Background Fetch:** left out of v1. They are Chromium-only and web-sys has no bindings for them.

Biggest risks:
- Each installed Safari web app gets its own storage. That multiplies local copies and Kith device enrolments; whether two same-origin Home Screen apps share one container is unverified.
- Safari deletes a non-installed site's storage, including unsynced work, after seven days of browsing without a visit.
- Conditional-03 is still a draft; the idempotency extension exists only on Kin's own server.
- Without a page open, the web cannot send or fire reminders.
- An installed web app cannot move to a domain on another site: users must reinstall.

Only the owner can decide: one icon per app or a single Kin app; offline on by default; whether opening Kin offline needs a passkey or PIN; server-readable alert times in sealed accounts; native shells and stores; "delete wins, content survives"; custom domains before install; how long offline sync is promised.

I disagree with two sibling reports: client.md makes losing renames into conflicted copies, and product.md M6 keeps two versions of a note.

RECOMMENDATIONS:
 - [medium] How several installable apps ship from one deployment: One origin per tenant; one Web App Manifest per first-party app with a distinct id and non-overlapping scope (/mail/, /calendar/, /files/, /contacts/, /tasks/, /notes/, /docs/); launcher at /home/ never '/'; one service-worker registration per app scope; custom tenant domain chosen before users install
 - [high] Second meaning of 'app manifest': kin-app.json per app (JSON + JSON Schema 2020-12) as the single source of truth: identity, l10n (Fluent), icons, routes, navigation, JMAP types and capabilities, permissions as (OAuth scope, Cedar actions, keyrings, reason, grant scope), offline sync rules, contributions, extension points, settings schema; the build generates the Web App Manifest, SW tables, CSP and scope registry
 - [high] Third-party apps: Run only inside first-party shells in sandboxed iframes on a separate user-content origin, signed by a did:kith publisher and approved in the org's Kith policy root; never installable on the tenant origin; outbound network compiled to CSP from a declared allow-list
 - [medium] Native shells and store presence: PWAs first; Tauri 2 desktop shell (engine native: rusqlite file, OS keystore, tray background sending), then Tauri mobile with own APNs/FCM plugins; MSIX via PWABuilder and a TWA only for the hosted service
 - [medium] Service worker language: Generated JavaScript (precache, navigation fallback, static routes, push display) holding no tokens and never talking JMAP; Rust/WASM initialised only inside push/notificationclick handlers to open sealed summaries
 - [high] Mutation queue: Durable op log in the same SQLite transaction as the optimistic view; per-object FIFO plus explicit deps (no global head-of-line blocking); squash only unsent ops; immutable batches whose exact bytes and idempotency key are stored before sending; ops carry inverse pre-images, natural keys, principal and format version
 - [high] Replay safety after unknown outcomes: Vendor capability https://kin.example/ns/jmap/idempotency: request property plus HTTP Idempotency-Key (draft-09), per-method-call dedupe records committed with each call's effects, 7-day retention; fallback reconciliation by natural keys (Message-ID, uid, clientObjectId, parent+name) with updates guarded by ifUnchangedBy
 - [high] Never send an email twice: Server allows one live EmailSubmission per emailId; client never resends a submission without a valid idempotency key or EmailSubmission/query on emailIds proving none exists; transit seal made at send time
 - [high] Concurrency control: ifUnchangedBy (draft-ietf-jmap-conditional-03) with the exact pre-image of patched paths on contacts, events, tasks and file content, mandatory on sealed types via sealed/rev; separate Foo/set calls for unrelated objects; atomic for multi-object invariants; never ifInState on mail
 - [medium] Merging under end-to-end encryption: Per type: mail = readable metadata on plain patches + immutable sealed content (drafts versioned, keep both); files = readable tree with server invariants and keyed nameTags + immutable sealed content versions and conflicted copies; calendar/contacts/tasks = sealed versioned objects with content-hash revisions, compare-and-swap and client three-way merge (iTIP sequence computed at send, replies by scheduleSequence/scheduleUpdated, fractional order keys); notes/docs = yrs on the relay. Hosted mode runs the same kin-merge crate on the server; the client keeps one code path
 - [medium] Delete against edit, and rejected mutations: Delete wins, content survives (edited content kept in trash, history or a new draft with a notice); a durable Sync issues list with what, why (mapped SetError), and actions (save a copy, retry, request access, discard), dependants grouped
 - [high] Testing: Sans-I/O engine core with a deterministic Rust simulator from the first commit (proptest, stateright; crashes between send and response and between commits), bolero merge fuzzing, CDP and WebKit partition tests, Jepsen-style history checking before 1.0
OPEN QUESTIONS:
 - One icon per app (recommended) or one 'Kin' app holding every module?
 - Offline on by default in installed apps and native shells, and opt-in in a browser tab?
 - Is a device-bound key with no gesture on cold start acceptable as the default, or must offline start require a passkey or PIN?
 - In sealed accounts, may calendar alerts and snooze wake-ups use a server-readable schedule of times only (no titles)?
 - Tauri desktop in the first release? When mobile store apps? Store apps for self-hosted deployments (a server-address screen) or for the hosted service only?
 - Confirm 'delete wins, content survives' for delete-against-edit conflicts

==========================================================================================
## versioning  (versioning.md)

SUMMARY: Answer: something like git, but not git itself, and not one git-like repository holding everything. Postgres stays the system of record (Option C). Every version of every object is an immutable, sealed, content-addressed object with parent links, signed by the Kith device that wrote it. Old versions are kept simply by not deleting them yet.

- **Files**: each version is a sealed manifest listing chunks. The chunks are cut by keyed FastCDC (64/256/1024 KiB) and packed into objects of about 16 MiB. Measured: an edited 16 MB .docx stores 5.8% new data and an 87 MB deck 1.2%. The fixed 1 MiB blocks in the e2ee and storage designs store 100% again.
- **Folders**: history rows with start and end times give point-in-time restore and a forward-only "rewind" (the ransomware case). Daily signed Merkle-search-tree checkpoints catch a server rolling back or hiding changes, and serve as the root of CAR exports.
- **Documents**: collab.md's save points (the rendition as an ordinary FileNode version, plus a signed snapshot reference).
- **Contacts, events, tasks and deleted mail**: the shape of the IETF JMAP Object History draft (-04), served under a vendor URL until the draft settles.
- **Mail**: an operation log with before and after values, giving universal undo.
- **Sharing, policy, settings**: a pvlt-style signed hash chain.

Git is rejected as the store. It has no per-path read permission. Encryption destroys its delta compression, deduplication and revocation, as git-crypt's and git-remote-gcrypt's own documentation say. Its merges need plaintext. A mailbox does not fit commit-per-change: one flag change in a one-million-record Merkle search tree rewrote 15 blocks (5.9 KB). Git stays as an export, built with gitoxide plumbing that compiles for wasm32.

Encryption: new readers get "from now on" by default; removing someone starts a new lineage. The deduplication secret is per ring and lineage, and chunk keys sit inside the epoch-wrapped manifest. Erasure: links are hashes and content may be absent; bytes are garbage-collected after a grace period at least as long as the database's point-in-time-recovery window; backup keys rotate; erased data is gone within 35 days. Retention: Nextcloud's thinning ladder, 200 versions per file, history capped at 50% of free quota, named versions kept, legal hold over everything. History is not charged to the user's quota.

Biggest risks:
- Chunk-equality and chunk-size fingerprinting leakage under end-to-end encryption. It needs a crypto review; one-unit-per-file storage is the fallback.
- The Object History draft is still changing, and its rule against showing old versions to newly added readers conflicts with "share with history" grants.
- A garbage-collection bug deleting live data.
- Yjs 14 replaces its snapshot API.
- Unmaintained skip_ratchet and WNFS.

Owner decisions: whether new collaborators see history by default, retention tiers (including a 10-year option), quota treatment, whether chunk deduplication's leakage is acceptable, git export, legal-hold timing, and the published erasure bound.

RECOMMENDATIONS:
 - [high] Where version history lives (unification question): Option C: Postgres is the system of record. Versions are immutable sealed objects addressed by ciphertext CID. Merkle structures are used only for the per-document snapshot DAG, signed per-ring checkpoints (AT Protocol v3 Merkle-search-tree node format, DAG-CBOR, SHA-256) and the audit chain. A device can later countersign checkpoints if federation needs a per-account repository.
 - [high] Real git as the store: Do not use git as the store. Offer it as an export: a read-only git-remote-kin helper and a browser 'download history as git bundle', both decrypting on the user's device and built with gix-object and gix-pack, which compile for wasm32.
 - [high] Storage of file versions: Each version is a manifest over content-defined chunks: FastCDC v2020 using fastcdc 5.0 cut_gear with a gear table derived from the ring key, 64/256/1024 KiB, each chunk sealed alone and Padmé-padded, packed into objects of about 16 MiB (64 MiB maximum). Ship profile 0 (one unit per file, the e2ee.md design) if the crypto review is not done in time.
 - [medium] Deduplication keys under end-to-end encryption: Derive a dedup secret D_l from K(l,0) per ring and lineage. Chunk ids are HMAC-SHA-256 under it; chunk keys and salts are keyed-deterministic. Chunk keys are listed inside the manifest, which is wrapped to the current epoch. Writers without D_l use random keys. Dedup never crosses rings or tenants.
 - [high] Version identity and JMAP blobId for sealed accounts: A version's content address is the CIDv1 (raw, sha2-256) of its sealed manifest bytes. The plaintext dm-unixfs-1 CID and whole-file SHA-256 live inside the manifest. The JMAP Version id is (object, version number).
 - [high] Folder history, undelete and ransomware recovery: Keep a file_node_history row (start and end time) for every change to a node's parent, sealed name, current version or trash flag. Point-in-time queries give the folder at any moment. FileNode/rewind applies forward changes only, with a dry run, and moves no content. Alert on bursts of writes from one device.
 - [high] Documents and notes: Adopt collab.md's save points: the rendition is stored as the FileNode blob, so each save point is an ordinary file version listed through Object History, plus a signed 0x10 snapshot reference. Named versions are 0x11 records and the matching file version is pinned. Restore is a forward edit. Branches come later as forked relay streams merged by applying the yrs update diff.
 - [high] Records, deleted mail and undo: Implement JMAP Object History -04 exactly (includeReplaced and includeDestroyed on /get, onlyDestroyed on /query, restore on /set) under a vendor URL naming the revision. Keep old sealed generations 30 days. Add actor, before and after values and undo groups to the change log for universal undo of moves, flags and deletes.
 - [medium] Retention and quota: Thinning ladder: everything for 1 hour, then hourly for 24 hours, daily for 30 days, weekly up to 365 days (deployment cap configurable to 10 years). At most 200 versions per file. Non-current bytes at most 50% of free quota. Named versions kept; trash 30 days; records 30 days. Legal hold overrides everything. History is charged to a separate allowance, not the user's quota.
 - [high] Erasure against immutable history: Links are hashes and any node's bytes may be absent. Deletion removes rows at once. Bytes go after a GC grace period at least as long as the point-in-time-recovery window, followed by pack compaction. Backup keys rotate monthly, for a published bound of 35 days. Hosted mode can shred by zeroing wrapped keys. Audit entries hold only surrogate ids, and the id-to-person mapping is a row that can be deleted.
 - [high] Merge machinery shared with offline sync: One merge registry in kin-history: the client stores the merge base with each pending operation, and merge functions are declared per type and property (scalar, lww, set-add-wins, map-by-key, text3, tree-node, binary). Use last-writer-wins with the losing value kept in history by default (client.md's rule; offline.md decides per type). Use jj-style first-class conflicts only for event start, end, recurrence and participants. Files get conflicted copies.
 - [high] Signed history and audit: Sign every client-written version with a Kith device key inside the seal. Keep sharing, policy and settings changes in pvlt's hash-chained, canonical-JSON log with Ed25519-signed segments, using reason codes from a fixed list. Clients check signed checkpoints to detect a server rolling back or omitting history.
OPEN QUESTIONS:
 - Should newly added collaborators see a folder's or document's earlier versions by default? The recommendation is no ('from now on'), with history granted per share.
 - Retention defaults and plan tiers: 365 days and 200 versions for files, 30 days for records and deleted mail? Is a 10-year option wanted?
 - Should version history count against the user's quota, or only against a separate history allowance as recommended?
 - Is chunk-level deduplication worth its chunk-equality leakage, or should sealed drives store each version whole until a crypto review approves it?
 - Is a git export (git clone of a folder's history, browser git bundle) worth building, and for which users?
 - Must legal hold and eDiscovery ship with the first drive release, or later?

==========================================================================================
## realtime  (realtime.md)

SUMMARY: The complete report is written; the earlier agent left no draft, so I wrote it from its crate, price and docs data. I also extended its benchmark to TLS, SSE and in-process fan-out.

Direct answer: AWS or AMQP queues are the wrong default for fanning out to WebSockets. A queue gives each message to one consumer. Fan-out needs publish/subscribe: on AWS, SNS feeding one SQS queue per server instance; in AMQP 0.9.1, a fanout or topic exchange with one exclusive, auto-delete, server-named classic queue per instance (quorum queues cannot be exclusive). Kin needs neither by default, because Postgres already holds order (a sequence number per document, JMAP state per account), durability and catch-up. The bus is only a lossy doorbell: "subject X reached cursor N".

Defaults:
- Single box: an in-process broadcast channel (measured 5 to 8 million deliveries a second).
- Cluster: Postgres NOTIFY, sent in batches by one notifier per instance and never inside a write transaction, plus a 2-second sweep of recently changed rows. This matters because PostgreSQL 19.0 still lets only one NOTIFY-ing commit through at a time; the 2026 commit Recall.ai credits only stopped waking listeners that don't care.
- Adapters, in order: Valkey (managed on all three clouds for $9 to $15 a month), NATS, AMQP (lapin), SNS+SQS.

Server-sent events are first-class. One hub serves SSE (JMAP's own push channel, plus collab.md's document stream) and WebSocket. The WebSocket offers RFC 8887 for third-party clients and `kin.v1`, which keeps RFC 8887 JSON in text frames and carries document frames as binary. Clients fall back from WebSocket to SSE; that fallback is needed because Azure Front Door does not support SSE at all.

The owner's Lambda claim is verified: 30-minute on-demand timeout (2026-11-19), 90 minutes on Managed Instances (2026-09-09), Web Functions capped at 15 minutes and Node/Python only. But an SSE stream held by a function costs $4.32 per connection-month, 400 times API Gateway WebSocket and 1,250 times AppSync Events. So a serverless mode should publish to AppSync Events.

Azure Web PubSub ($48.30 a month per 1,000 connections) loses to Kin's own hub running in Container Apps. At a million connections a self-run hub costs $150 to $190 a month plus traffic, against $7,900 on AppSync Events.

Measured idle memory: about 6 KB per plain WebSocket, 14 KB with TLS, 32 KB per SSE stream, and 134 KB with the library's default buffers.

Risks: NOTIFY misuse, sweep correctness, unverified SSE on DigitalOcean App Platform, and egress from heartbeats.

RECOMMENDATIONS:
 - [high] What crosses the bus: Publish/subscribe doorbells (subject, cursor) only, plus sealed awareness bodies; order, durability and catch-up come from Postgres. Background work (outbound mail, indexing, webhooks) uses a real queue (Postgres SKIP LOCKED or SQS), separately.
 - [high] Bus on a single box: In-process tokio::sync::broadcast, with nothing to configure.
 - [high] Default bus for a cluster: Postgres: one notifier task per instance sends NOTIFY in batches (at most every 10 ms, synchronous_commit=off), never inside an application transaction or a trigger. Every instance also sweeps rows changed in the last 10 s every 2 s. One direct listener connection per instance.
 - [high] First external bus adapter: Valkey/Redis pub/sub (redis crate 1.8.2; SSUBSCRIBE on clusters), then NATS (async-nats 0.53.0) for self-hosters.
 - [medium] The owner's AMQP and AWS queues: Build them as adapters after Valkey. AMQP: lapin, a topic exchange, and one exclusive server-named queue per instance capped with x-max-length and a TTL. AWS: SNS feeding one SQS queue per instance, plus a janitor for queues of dead instances. Keep cloud.md's backplane variable but default it to postgres and list valkey before sqs.
 - [high] Client transports: One hub, two transports. WebSocket: kin.v1 (RFC 8887 JSON in text frames plus binary document frames, 256 KiB per frame), jmap for third-party clients, and graphql-transport-ws for api.md. SSE: the JMAP event source and collab.md's document stream, with POST for uploads. Automatic fallback to SSE.
 - [medium] Realtime in a serverless AWS mode: Functions publish to AppSync Events after each commit, using capability channel names. Do not hold SSE in Event Functions beyond tiny deployments. Build API Gateway WebSocket only if RFC 8887 must run through a managed socket.
 - [medium] Managed edges on Azure and DigitalOcean: None in v1. Run Kin's hub in Container Apps (at least one replica) or on Droplets or App Platform. Build a Web PubSub adapter only for an Azure Functions-only mode.
 - [high] Routing each document to one instance (affinity): Not in v1. Keep per-document subjects so a router for large documents (over about 50 sessions) can be added later.
 - [medium] Authorization and revocation on long-lived connections: Check Kith/Cedar on every subscribe. Revocation publishes a control doorbell, and every hub also re-checks all its subscriptions every 5 minutes and on reconnect. Cookie sessions require an Origin check; third-party browser clients get single-use 30-second tickets. On managed edges, channel names are HMAC capabilities tied to an access epoch, bumped on revocation.
 - [high] Slow clients, buffers and heartbeats: Bounded queue per connection with a policy per traffic class (merge state changes, send a gap marker and resync for records, keep only the latest presence), and close at a write deadline. Use 4 KiB tungstenite buffers. Heartbeat every 25 s (at most 30, per cloud.md A17), configurable upward behind an NLB. Encode each message once and flush once per wakeup.
 - [medium] Hosting modes: Box: in-process bus plus hub. Cluster: Postgres doorbell plus a hub on every instance, or on a separate realtime role. Serverless: no bus, AppSync edge. Hybrid: the always-on mail box runs the realtime role while the API runs as functions. Handlers just call Realtime::changed after commit.
OPEN QUESTIONS:
 - Should the first cluster release ship only the Postgres bus (with Valkey next), or must the AMQP or SNS+SQS adapter the owner mentioned ship in the first release regardless of need?
 - Is an AWS serverless mode with AppSync Events as the realtime edge wanted, or is the hybrid mode enough? (hosting.md decides the modes; in the hybrid mode the always-on mail box also holds the sockets.)
 - Should third-party browser apps be allowed on the realtime API via single-use tickets, or only first-party and native clients?
 - Are large read-only audiences on one document (public links with hundreds of viewers) in scope for v1? They are the case that would justify routing each document to one instance.
 - Needs more research: whether PostgreSQL 20 removes the NOTIFY heavyweight lock; AppSync Events' exact operation accounting, custom domains and authorizer caching; SSE behaviour through App Platform and through CloudFront in front of Lambda function URLs; Container Apps billing for a replica that only holds connections.

==========================================================================================
## api  (api.md)

SUMMARY: Yes to GraphQL, but in Kin "the API comes for free" can't mean Hasura/Supabase-style generation from tables. Rows are sealed ciphertext by default, Kith's Cedar policies decide access, JMAP defines the sync semantics, and none of RDS, Aurora, Azure Flexible, DigitalOcean, Cloud SQL, AlloyDB or Crunchy Bridge offers pg_graphql. The free route: define each data type once as a Rust derive (`kin-schema`). A generator then emits storage registry rows and DDL, JMAP methods, the GraphQL schema, Cedar actions and schema, JSON Schema and OpenAPI, MCP tools and the client's SQLite store. All of it is checked in and diffed in CI.

JMAP stays the semantic master and the first-party client's protocol. GraphQL is a generated projection with the same ids, state strings, errors and Kith actions, aimed at third parties, scripts, dashboards and agents. Sync through GraphQL exposes JMAP's model: `<type>Changes(sinceState)` and a hint-only `stateChanged` subscription over graphql-transport-ws or SSE, fed by realtime.md's bus. No live queries, no @defer.

Under E2EE there is one schema. Readable metadata are plain fields, content sits in a nullable `content` object, and a `sealed` envelope is always present. The SDK and the loopback bridge run the same schema over the decrypted replica. async-graphql 7.2.1 builds for wasm32 with zero imports and costs 141–184 KB brotli (measured).

Engine: async-graphql 7.2.1 pinned, using its dynamic schema. I implemented Kith's GraphQL mapping (an extension for root fields, a guard for @auth fields, row helpers, fail-closed on Cedar errors) against kith-core v0.3.0. It passes all seven of Kith's JS GraphQL tests plus one extra check, and the example two-gate policies decide correctly in eight cases. It should move upstream into Kith together with a GraphQL vector file. Action names should be protocol-neutral (`Email.query`), shared by JMAP, GraphQL and MCP.

Main risks:
- async-graphql has had no push since 2026-04-21, and 8.0 has been stuck at RC for months. Keep juniper as the fallback.
- GraphQL could drift from JMAP if anyone writes it by hand.
- Sealed-by-default limits server-side GraphQL to metadata.
- Multi-tenant abuse needs cost limits.
- Cookie-session CSRF.

Owner decisions:
- Is GraphQL supported from M1 or experimental?
- Protocol-neutral action names?
- Should `kith-graphql` live in Kith?
- Bridge GraphQL/MCP on loopback by default?
- Server-side content search for hosted orgs?
- Is a federation story wanted?

RECOMMENDATIONS:
 - [high] Which API is primary: JMAP is the semantic master and the first-party client's only protocol; GraphQL is a generated public projection of the same objects, ids, state strings, errors and Kith actions; small REST for send and admin; MCP and webhooks beside them
 - [medium] Source of truth for data types: A Rust derive (#[derive(KinObject)]) producing a static TypeDescriptor; cargo xtask schema writes SDL, Cedar schema, JSON Schema/OpenAPI, MCP tools, client-store SQL and type-registry rows into spec/generated/, diffed in CI; descriptors exported as JSON for plugins and kin-app.json
 - [medium] GraphQL engine: async-graphql =7.2.1 with async-graphql-axum 7.2.1, schema built at runtime with async_graphql::dynamic from descriptors, isolated in a kin-graphql adapter crate; juniper 0.18 as fallback; revisit when 8.0.0 is final
 - [high] Database-generated GraphQL tools: Do not adopt Hasura (v2 or DDN), Nhost, PostGraphile, pg_graphql, Supabase, seaography or Apollo Router; borrow ideas only
 - [high] Rust Kith GraphQL enforcement and its home: kith-graphql crate: an Extension that default-denies root fields as Operation::"<Root>.<field>" (with variables resolved), field guards or wrapped dynamic resolvers for @auth fields, row helpers for @auth types, per-event re-check for subscriptions, a start-up check against the Cedar schema, deny on non-empty Cedar errors; move it upstream into Kith with a new spec/test-vectors/graphql.json run by JS, Python and Rust
 - [medium] Cedar action names and gates: Protocol-neutral <Type>.<verb> actions (Email.query, Email.update, Task.create) set via @auth(action:) and shared by JMAP, GraphQL and MCP; two gates: Kith's operation gate (scopes, caps, AAL) and the service layer's per-container data gate with SQL superset filter plus batch confirmation per page
 - [high] Sync through GraphQL: Expose JMAP's model: state on lists, generated <type>Changes(sinceState) returning objects inline, <type>SearchChanges, a hint-only stateChanged subscription, per-object ifUnchangedBy preconditions (offline.md D11), no live queries, no @defer/@stream in v1
 - [high] Transports: GraphQL over HTTP September 2026 edition (application/graphql-response+json, 294 for partial success), graphql-transport-ws as a subprotocol of realtime.md's hub, and a small GraphQL-over-SSE adapter for serverless; subscriptions consume the same bus doorbells as JMAP push
 - [medium] GraphQL under end-to-end encryption: One schema in all places: readable metadata as fields, sealed content in a nullable content object, sealed envelope always present; the SDK and the loopback bridge (per-app pairing) execute the same schema over the decrypted replica, loaded lazily in the browser
 - [high] Public API safety controls: 32 KiB/4,000-token documents, depth 12, aliases 30 (validation extension until 8.0), node-count cost model with first/last required and capped at 100, cost-based leaky-bucket rate limits with RateLimit headers, authenticated introspection, DataLoaders that also enforce the data gate, trusted documents for MCP and first-party callers, idempotencyKey shared with offline.md D9, uploads via JMAP or resumable sessions, X-Kin-Request and Origin checks for cookie sessions, GitLab-style version-gating directive
 - [high] Developer experience: GraphiQL behind sign-in (own pinned build), schema-generated docs, graphql_client for a Kin Rust SDK and gql.tada/GraphQL Codegen recipes, an MCP server on rmcp 3.11 (MCP 2026-07-28, stateless) whose tools run registered GraphQL documents, read-only by default, and thin webhooks signed Standard-Webhooks style
 - [medium] Extensibility: v1: no server plugin code; plugin data via JMAP Object Metadata exposed as metadata(namespace:); later, third-party kin-app.json manifests declare namespaced descriptors and x.<ns>.* actions registered into the dynamic schema with caps derived from the manifest; federation subgraphs only after the vendor-neutral Federation spec leaves Stage 0
OPEN QUESTIONS:
 - Is GraphQL a supported public API from the first mail release, or experimental and read-only until M2 (recommended: experimental in M1)?
 - Do you accept protocol-neutral Cedar action names (Email.query, Task.create) instead of Kith's default Query.<field> names for all Kin policies and delegation caps?
 - Should the kith-graphql Rust crate and a shared spec/test-vectors/graphql.json live in Kith (recommended) or in Kin?
 - Should the local bridge expose GraphQL and MCP on loopback by default, given that local AI tools would read decrypted mail through it?
 - For hosted-mode organisations, should server-side GraphQL offer full-text content search (requires the host agent's server-side index)?
 - Is a federation/subgraph story for enterprises wanted at all, or are kin-app.json plugin manifests enough?

==========================================================================================
## hosting  (hosting.md)

SUMMARY: I checked the Lambda change on AWS's own pages today. On 19 Nov 2026 AWS raised the timeout for on-demand Lambda Event Functions from 15 to 30 minutes, for synchronous, asynchronous and event-source calls. The Compute Blog post, the quotas page and the timeout page all agree. Other changes: Managed Instances got 90-minute asynchronous calls on 9 Sep 2026. Durable functions can run for up to a year, and the Rust SDK reached 1.0.0 on 19 Nov 2026. Streamed responses can reach 200 MB, and API Gateway REST APIs can stream for 15 minutes. Web Functions (12 Oct 2026) run Node.js and Python only.

I could not confirm:
- whether function-URL streams have a cap of their own;
- whether writing to a stream after the client disconnects returns an error;
- any date for Rust on Web Functions;
- Rust in the durable-functions runtime list.

SSE stays a first-class push channel in the box and cluster, beside WebSocket. On Lambda, though, an open stream costs $1.44 per user-month at 8 hours a day, uses a concurrency slot and keeps billing after the client leaves. Serverless Kin should push through AppSync Events ($0.004 per user-month) plus Web Push, which Chrome and Edge allow only for visible notifications. Azure Front Door does not carry SSE at all.

Modes, in build order:
1. Box (the published image).
2. Cluster (needs a Kith hub that keeps its state in a database).
3. AWS hybrid: Lambda, AppSync, SES outbound and DSQL, plus a $7.36 t4g.nano SMTP edge running the same image.
4. AWS full serverless with SES receiving: $1.50 a month idle, but no refusal during the SMTP session, no sealing before 250, and customer MX records locked to SES.
5. Azure Container Apps.

DigitalOcean gets box and cluster only.

Cheapest working setups:
- **AWS:** the hybrid with DSQL, about $9 a month for 1 to 10 users; the box is $18.31.
- **DigitalOcean:** the box, $17, with a relay on port 2587.
- **Azure:** the box, $21.16, with SES over 587. ACS Email is retiring.

At 1,000 users the hybrid (about $140) and the box (about $152) are close.

Biggest risks:
- The file-backed Kith hub.
- DSQL's PostgreSQL subset, which is not yet tested against Kin's SQL.
- Denial of wallet: attackers or spam driving up usage-based bills.
- SES rewriting Message-ID.
- CloudFront origin access control breaks bearer tokens and requires body hashes, so the function URL stays public behind a secret header.

Only the owner can decide:
- hosted service versus self-hosting;
- whether SES may read inbound mail in plaintext;
- whether an AWS-only serverless mode is acceptable;
- the DSQL subset;
- Kith hub storage;
- project ownership (it decides LocalStack licensing);
- whether to build an Azure Container Apps module.

RECOMMENDATIONS:
 - [high] Hosting modes and build order: Build box first (the published image), then cluster, then the AWS hybrid (serverless core plus a tiny SMTP edge), then AWS full serverless (SES receiving), then an Azure Container Apps module. DigitalOcean gets box and cluster only.
 - [high] Lambda form factor and HTTP adapter: Use on-demand Event Functions on arm64 with the OS-only provided.al2023 runtime, serving the same axum router through lambda_http::run_with_streaming_response; keep the Lambda Web Adapter as a documented fallback; do not target Web Functions or Managed Instances.
 - [medium] Push transport per mode: Box and cluster: one hub serving RFC 8887 WebSocket on the session cookie plus the JMAP event source read with fetch, 25 s pings, Last-Event-ID = account modseq. AWS serverless: AppSync Events channels fed by publishes after commit, with Kin-minted edge tickets and capability channel names, plus closeafter=state SSE for standard JMAP clients. Never hold long SSE streams in Lambda.
 - [high] Web Push: Use Web Push in every mode for user-visible notifications only (new mail, reminders, invitations), deciding at ingest whether to notify and sending a sealed summary the service worker decrypts.
 - [high] Inbound mail on AWS serverless: Default to a tiny always-on SMTP edge (the same image as kin --roles smtp-in on a t4g.nano, $7.36/month) that decides and seals before 250 and writes sealed objects plus a queue message; offer SES receiving only as the zero-idle option, stated as a plaintext processor in the admin console.
 - [medium] SES receiving pipeline (when used): One active rule set with a catch-all rule; S3 action into an unversioned SSE-KMS bucket with a 1-day lifecycle; S3 event to SQS (with DLQ) to the Rust ingest function; re-evaluate SPF/DKIM/DMARC (RFC 9989) and ARC; drop unknown recipients, never bounce; delete raw object after sealing; create customer identities at runtime via the SES API with BYODKIM behind the provider's selector CNAMEs.
 - [high] Outbound via SES: Use the SES v2 raw-send API with Kin's tenant DKIM signature excluding Message-ID, Date, Return-Path and Bounces-To; store SES's message id for threading and rely on server idempotency keys rather than Message-ID lookups.
 - [medium] Serverless database: Plan for Aurora DSQL in serverless mode, writing all Kin SQL to a DSQL-compatible subset from the first migration (no triggers, PL/pgSQL, temp tables, nextval or LISTEN in handlers; bounded transactions; retry on SQLSTATE 40001), enforced by a CI lint and a scheduled run on a real cluster; Aurora Serverless v2 express configuration as fallback; Postgres 18 in box and cluster.
 - [medium] AWS front door: CloudFront with an S3 origin for the web client and a function URL origin with NONE auth plus a secret header CloudFront adds and Kin checks first; reserved concurrency; flat-rate plan (Pro $15) at scale. Do not use origin access control for the function URL.
 - [medium] Browser sessions in serverless mode: Keep browser sessions as database rows in every mode: the __Host-kin_session cookie is an opaque id and the row holds the Kith tokens sealed under a server key.
 - [medium] Azure: Run the box image on Azure Container Apps (TCP ingress for 25/465 in a VNet environment, minimum one replica, 25 s pings) with Postgres Flexible Server and SES or another relay over 587; do not use Functions Flex custom handlers or ACS Email as defaults; keep Front Door off the push path.
 - [medium] Testing all modes without cloud accounts: Use the official AWS Emulator (CC0) in embedded mode for Rust adapter tests, floci or MiniStack (MIT) as Docker services, cargo lambda watch for the runtime loop, Azurite for Azure storage, mailpit for SMTP capture, per-mode compose files, and a scheduled real DSQL run; use LocalStack only if Kin qualifies for its non-commercial open-source licence.
OPEN QUESTIONS:
 - Is Kin primarily self-hosted, or also a hosted multi-tenant service the owner runs on AWS? This decides whether the AWS hybrid and full-serverless modes matter in the first year.
 - May the zero-idle AWS mode use SES as a plaintext processor of all inbound mail (disclosed in the admin console), or must the serverless mode always include the $7.36 SMTP edge?
 - Is an AWS-only serverless mode acceptable, given that SES receiving, AppSync Events and DSQL have no equivalents on Azure or DigitalOcean?
 - May every Kin SQL statement be held to the DSQL-compatible subset from the first migration (no triggers, PL/pgSQL, temporary tables or nextval in handlers; retry on 40001; bounded transactions)?
 - Should the Kith hub move its state into Postgres so it can run statelessly in the cluster and on Lambda?
 - Is the Kin project owned by a company? It decides eligibility for LocalStack's free open-source licence, though the AWS Emulator and floci make it unnecessary.

==========================================================================================
## gap-1-sealed-cold-start  (gap-1-sealed-cold-start.md)

SUMMARY: Built and ran a sealed-mailbox cold-start benchmark in research/scratch-gap-1-sealed-cold-start/. A Rust generator seals a 250,000-message synthetic mailbox the way e2ee.md §5-6 describes: one CEK per message, HPKE-sealed through the hpke crate; 1 KiB XChaCha20-Poly1305 summaries; documents as DAG-CBOR, then zstd-3, sealed as stream objects; JMAP-shaped gzip pages. The text was calibrated against real prose. A Rust/WASM dedicated module worker opens the mailbox and indexes it in SQLite 3.54.1 FTS5 on OPFS (opfs-sahpool). A Node server limits the link to 50 or 10 Mbit/s, and a raw-CDP driver runs headless Chrome 158 on an M4 Max. Only Chromium could be measured: Firefox is not installed, and Playwright's browser builds and Safari automation fall outside the task's rules. Numbers below are measured unless noted.

Queries are not the problem. Every date-ordered LIMIT 50 query (sender, subject, body, phrase, all fields) takes at most 0.97 ms cold and 0.53 ms median at 10k, 100k and 250k messages.

The cold start is the problem.
- **Header search:** 134 µs per message, 66% of it the per-message HPKE open (89 µs). The hpke crate recomputes the recipient public key on every open and builds x25519 without its precomputed tables. For 100k messages it is ready after 13.5 s with no network limit, 20.8 s at 50 Mbit/s and 102 s at 10 Mbit/s.
- **Body search:** limited by FTS5 inserts (420-600 µs per message) and by the download (857 MB per 100k with HTML in the documents, 587 MB with text only). For 100k messages it is ready after 78 s with no network limit, 2.6 min at 50 Mbit/s and 13.1 min at 10 Mbit/s (1.9 and 9.5 min with text-only documents). At 250k: 6.6 min and 33 min.
- **Local database:** 7.7 KB per message with positions, 4.8 KB without, 1.4 KB for headers only, which is 2-5 times the reports' estimates. A compressed body segment for 100k messages is about 250 MB, not tens of MB.

Sanitizer: the html5ever + cssparser typed tree takes 1.6 ms and 0.7 MB of heap per 104 KB newsletter (3.5 ms at opt-level z); ammonia takes 1.5 ms.

Phone figures are estimates (4-6x the desktop CPU time), because DevTools cannot throttle workers.

The evidence supports:
- (a) sealed From and Subject by default
- (b) no synced index segments in v1
- (c) a header-only index on phones by default
- (d) splitting the M1 criterion into query p95 (≤10 ms desktop, ≤50 ms phone) plus explicit cold-start targets.

Also: add symmetric ring wraps beside inbound envelopes (2.6-4 µs to open against about 95 µs; X-Wing envelopes would cost 202 µs and 1,183 B each), put a text projection in the document instead of HTML, and keep the crypto crates at opt-level 3.

RECOMMENDATIONS:
 - [medium] (a) From and Subject on sealed accounts: sealed or readable by default: Sealed by default, as e2ee.md D4 proposes; keep readableHeaders as an explicit per-account opt-in, not a default
 - [medium] (b) Synced sealed index segments in the first release or later: Later. Reserve the 'index' part and write the segment format into the spec now, but ship v1 without segments, with text-only documents and a header-first, newest-first cold start
 - [high] (c) Header-only index on phones: Yes, by default. Index headers for all mail and bodies only for a recent window; make 'index all mail on this device' an opt-in that runs on Wi-Fi and power. Desktops index everything
 - [medium] (d) Target for the M1 criterion 'search on a 100,000-message mailbox': Split it into three parts. Correctness: results match a truth file. Query latency: p95 ≤10 ms (desktop) and ≤50 ms (reference phone) engine time to the first 50 date-ordered results for every operator and for the one-box query. Cold start: headers for the newest 10k within 10 s and all within 30 s (desktop, 50 Mbit/s), all within 3 min (phone, 10 Mbit/s); bodies for the newest 10k within 60 s and all within 4 min (desktop, 50 Mbit/s); WASM heap ≤64 MB
 - [high] Inbound HPKE key envelopes on the cold-start path: After a device first opens an inbound envelope, add a 107-byte symmetric ring wrap beside it (keep the HPKE envelope so 'origin' stays readable by construction) and serve the wrap to later devices. Also decapsulate with a cached recipient public key or enable x25519-dalek's precomputed-tables feature
 - [high] What the sealed 'doc' part carries (e2ee.md and storage.md disagree): Carry the decoded text, or an ingest-time text projection for HTML-only mail, and not the HTML; read HTML from 'raw' when a message is opened
 - [medium] Engine WASM build profile: Build at opt-level z or s for size, with per-package overrides at opt-level 3 for chacha20, poly1305, curve25519-dalek, sha2 and html5ever; drop ruzstd
 - [medium] Order of the cold start: Process by windows (the newest 10k summaries, then their bodies, then the next window) instead of all summaries first
OPEN QUESTIONS:
 - Owner: is a header-only full-text default on phones acceptable, with recent-window bodies and opt-in full indexing on Wi-Fi and power?
 - Owner: given that Safari may delete local storage after 7 days without use, do you confirm sealed From and Subject by default, with only a per-account 'readable sender and subject' option?
 - Design: should e2ee.md and storage.md be amended so the 'doc' part carries a text projection and no HTML, with HTML read from 'raw' when a message is opened?
 - Design and crypto review: may clients add a 107-byte symmetric ring wrap beside each inbound HPKE envelope (a format change) so later devices skip the HPKE and X-Wing cost?
 - Owner: which reference desktop and mid-range phone should the M1 search criteria be measured on?
 - Owner: may a follow-up measure Firefox and WebKit (Playwright browser downloads, Safari remote automation, or the iOS Simulator) and check index-size ratios on a consented real mail export?

==========================================================================================
## gap-2-browser-platform-keys  (gap-2-browser-platform-keys.md)

SUMMARY: I ran live tests on a new iOS 27.0 Simulator (Safari 27.0, WebKit 8625.1.29) and in headless Chrome 158, using a local HTTPS test site with its own test certificate authority. The simulator was driven by a small XCUITest runner because the Simulator MCP tool's access request got no answer. Evidence, scripts and screenshots are in scratch-gap-2-browser-platform-keys/. Each answer is marked tested, documented or unverified.

Q1 (tested on iOS 27.0, not on a physical iPhone): two Home Screen web apps from one origin, each with its own manifest id and scope, share nothing with each other or with Safari tabs. That covers localStorage, IndexedDB, OPFS, cookies (including HttpOnly), Cache Storage, service-worker registrations and Web Locks. Unlike macOS Add to Dock, iOS does not copy cookies at install. On disk, each web clip has its own Storage/, Cookies/, salt and ITP database.

Q2: the seven-day deletion rule (documented) counts Safari's days of use. Home Screen apps keep their own day counter, and OPFS is covered by the rule. persist() (tested) returned false in a Safari tab, true in both installed apps, and stayed true after a cold relaunch.

Q3 (tested in Chrome and the simulator; suspension on real devices is documented): a hidden or frozen leader keeps both the lock and the OPFS handle. steal moves the lock but not the file. When the leader is discarded, crashes, is killed or navigates away, a follower takes over in 5 ms to 3 s. Chrome never freezes a page that holds a Web Lock, but it will discard one. Handing leadership over when a tab is hidden worked in Safari: the visible tab led within 26–58 ms.

Q4: mixed status. Apple Passwords: PRF tested, at create and get, including inside an installed app. Google Password Manager: secondary source. Windows Hello: only since the Feb 2026 update, secondary source. Android WebView: no, per browser-compat-data. 1Password and Bitwarden: secondary sources, vary by platform. Security keys: Safari only from 26.4, per the Apple SDK headers.

Q5 (tested in both engines): the RP ID example.test passkey works from every subdomain, with identical PRF output, and also offline. Opaque-origin documents are refused. Same-site pages that are not sandboxed, or are sandboxed with allow-same-origin, do receive the PRF output.

Recommendations:
- One installed suite app instead of one icon per app.
- PRF as the default way back in after storage loss, but not the per-session unlock.
- Keep RP ID = <domain>, and serve only Kin's own code on every subdomain.
- User content on its own registrable domain.
- The leader hands over when hidden, and steal is never used.

RECOMMENDATIONS:
 - [medium] One icon per app, or one installed suite app: Ship one installable suite app (one manifest id, scope covering every module, modules as routes, manifest shortcuts where supported) as the only install offer in v1.
 - [medium] Whether PRF re-entry can be the default unlock: Make PRF the default re-entry and container-enrolment path when the user's passkey returns PRF at registration: request prf.eval at create and store a PRF-wrapped re-entry private key server-side, as Bitwarden does. Keep the device-bound key as the default per-session unlock. Offer PRF at every cold start only as an opt-in policy. Always keep device approval and the recovery kit as fallbacks.
 - [high] Origin and RP ID layout: Keep C11/F5: hub at id.<domain>, app at <domain>, rp_id = <domain>, fixed before the first passkey is registered. Add the rule that every host under <domain> serves only Kin's own code. Ask Kith to accept assertions made on the app origin, so sign-in never leaves an installed app.
 - [high] Does user content need its own registrable domain: Yes. Serve mail frames, previews, attachments and third-party frames from a separate registrable domain; for the hosted service, consider a Public Suffix List entry. Keep CSP sandbox (without allow-same-origin) and Content-Disposition: attachment as a second layer. Never delegate publickey-credentials-get to frames.
 - [medium] Engine leadership lifecycle (Web Locks plus opfs-sahpool): Leadership follows visibility. On hidden, the leader closes the database, calls pause_vfs and releases the lock; a visible page requests the lock. Never use steal. Close the database on hide in installed apps too. Treat InvalidStateError (WebKit) and NoModificationAllowedError (Chrome) the same.
 - [high] navigator.storage.persist() strategy: Call persist() at first launch in installed apps and show the result. In Safari tabs, expect false and prompt the user to install. Never let work exist only locally.
OPEN QUESTIONS:
 - Owner: accept one installed suite app ('Kin') instead of one icon per app, given that each iOS icon is a separate container with its own sign-in and device enrolment?
 - Owner: PRF as the default re-entry/enrolment path, with 'stay unlocked on this device' as the default per-session unlock and PRF-every-session as an opt-in policy?
 - Owner: a separate registrable domain for user content in every deployment that can have one, and a Public Suffix List entry for the hosted service's user-content domain?
 - Owner/Kith: should Kith accept passkey assertions made on the app origin (rp_id = <domain>), so sign-in never navigates an installed iOS app out of scope?
 - Research: repeat the storage, lock and PRF tests on a physical iPhone (iOS 27) and on macOS Safari Dock web apps, including persist() there (WebKit bug 271401 reports false).
 - Research: what happens on out-of-scope navigation from a standalone iOS app to id.<domain> (which data store it uses, and whether it returns).