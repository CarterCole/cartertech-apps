# Bring-your-own-domain onboarding and DNS checks

Research report for the "Kin" mail and workspace project. Date of research: 2026-11-22.

## 0. How to read this report

**Verification legend.** Every important claim carries one of these marks.

| Mark | Meaning |
|------|---------|
| [V] | Verified in this session by reading the primary source (RFC text, Internet-Draft text, vendor documentation page, crate source or registry, or a live DNS / HTTP query made today). |
| [V-s] | Verified in this session through a fetch-and-summarise tool or a search result that quoted the primary page. Treat as probably right; re-read before relying on it for code. |
| [R] | Recalled from training data, not re-read today. May be stale. |
| [P] | A proposal or judgement of this report, not a fact. |

**Placeholders used throughout.** None of these names is a decision; they are example values.

| Placeholder | Example | Meaning |
|-------------|---------|---------|
| `{domain}` | `example.com` | The customer's domain. |
| `{op}` | `kin.example` | The operator's service domain. Hosts such as `mx1.{op}`, `jmap.{op}`, `_spf.{op}` live here. |
| `{hz}` | `kin-dns.example` | The operator's hosted-records zone: a separate registrable domain that customers' CNAMEs point into. |
| `{key}` | `f3k7q2m4xzp5t6w2r7n4v5c3ya` | The domain key: 16 random bytes, base32 lower case without padding (26 characters), unique per (tenant, domain) claim. Names the customer's subtree in `{hz}`. |
| `{token}` | 52 base32 characters | The ownership token: 32 random bytes, base32 lower case without padding, unique per (tenant, domain) claim. |
| `{did}` | `did:kith:<52 base32 chars>` | A tenant's registered Kith organisation identity, used only by the alternative ownership proof. The format is `did:kith:<base32-lower-nopad(SHA-256(inception event))>` [V: `/Users/carter/Code/kith/spec/01-identity.md:19`]. |
| `{mx}` | `mail.example.org` | The host name of a self-hosted box: its A record, PTR, EHLO name and certificate name (section 9.1). |

**Assumptions** (the task said not to ask questions).

1. A tenant is a row in Kin's database whose administrators are Kith identities, as kith.md section 4.2 models it (`tenant_member (tenant_id, principal_id, role)`) [V kith.md]. A tenant *may* register an organisation DID; nothing requires one. Admins authenticate with Kith access tokens (RFC 9068), and Kin authorises admin actions with Cedar policies evaluated by Kith's engine.
2. There are two deployment shapes and the design must serve both.
   - **Hosted operator**: many tenants, many domains, the operator runs MX hosts and can run a hosted-records zone.
   - **Single-box self-host**: the published Docker image, one operator, usually one to five domains, no hosted-records zone, often behind a consumer-grade DNS host.
3. JMAP is the primary client protocol. An IMAP and SMTP-submission gateway may exist; the records that only matter for it are marked optional.
4. No code was compiled or run for this report. Notes about crate APIs come from reading source at the tagged release, as cited.
5. The owner asked that the project "should also publish a docker image so its easy for people to startup and run or play with". Section 9 (server-side prerequisites) and the `inline` publication mode of section 4.1 exist to serve that.
6. Owner decisions confirmed on 2026-11-22 apply: Apache-2.0 for Kin, so AGPL code is out (every crate recommended here is MIT, Apache-2.0 or BSD-3-Clause [V, section 2.3]); new accounts are sealed by default (section 12, R14).
7. Mail modes are mail.md's: `sandbox` (quick-start default), `relay`, `direct` (mail.md section 9.1). They are a different axis from this report's publication modes, `delegated` and `inline`.

---

## 1. Decisions and recommendations

Each row gives the recommendation, the strongest alternative, and why the alternative loses. Details and sources are in the sections named in the last column.

| # | Decision | Recommendation [P] | Strongest alternative | Why the alternative loses | Section |
|---|----------|--------------------|-----------------------|---------------------------|---------|
| 1 | Ownership proof | A persistent TXT record at `_kin-challenge.{domain}`: `"token={token} expiry=never"`, the exact shape of the IETF domain-control draft (sections 6.1.2 and 6.3). One random 256-bit token per (tenant, domain) claim, bound to that claim in Kin's database, re-checked for the life of the domain. A Kith back-link at `_kith.{domain}` naming the tenant's registered organisation DID is accepted as an equivalent proof, and becomes the default once Kith's delegated administration ships (kith.md 8.3). | The `_kith` DID record as the only or default proof. | A Kin tenant is a database row and need not have an organisation DID (kith.md decision 12); Kith's record formats "may change until v1" (kith.md 9.1); and a DID in DNS links all of a tenant's domains to each other in public. The draft's rule that persistent validation be bound to an account is met by the stored claim. | 4.2 |
| 2 | Where verification records live | Underscore-prefixed labels only. Nothing new at the apex except MX and the SPF TXT, which have to be there. | A token TXT at the apex (Zoho, Google, Proton, iCloud, Purelymail, Migadu, Microsoft all do this). | Apex TXT sets grow without bound and are returned whole with every SPF lookup; RFC 7208 section 3.4 advises keeping the answer under 512 octets. Underscore labels also say which service the record is for. | 4.2 |
| 3 | Publication mode | Two modes behind one record generator. **Delegated**: the customer publishes CNAMEs into `{hz}` and the operator changes the targets. **Inline**: the records hold their real values in the customer's zone, written by a DNS-provider API or by hand. Hosted operators default to delegated; the Docker self-host defaults to inline. | Delegated only. | A self-hoster would have to run an authoritative DNS server and delegate a zone to it just to rotate a DKIM key. That is a new single point of failure for one box. | 4.1 |
| 4 | DKIM | Four CNAME selector slots, two per algorithm, as mail.md D8 specifies: `kin-r1`, `kin-r2` (RSA-2048) and `kin-e1`, `kin-e2` (Ed25519), each pointing to `kin-xN.dkim.{key}.{hz}`. Sign with RSA always and with Ed25519 too, except for destinations on mail.md's "RSA only" list. Rotate every 180 days, pre-publish 48 hours, keep the old key 14 days, never activate a slot whose CNAME is not verified. Inline mode with an API token uses fresh dated selectors instead. | TXT keys pasted into the customer's zone (Zoho, Google, Postmark). | No rotation without a human. 2048-bit keys need two TXT strings and are a top source of setup errors. ML-DSA-44 keys for DKIM2 are 1312 octets and cannot be hand-managed. Fixed slots do conflict with the DKIM2 BCP draft's "Selector names SHOULD NOT be reused once retired"; section 4.5 gives the mitigation and an opt-in selector zone that removes it. | 4.5 |
| 5 | SPF | `v=spf1 include:_spf.{op} ~all`. The include target is a flat list of `ip4:` and `ip6:` terms, so it costs the customer exactly one of their ten lookups. Merge into an existing record; never create a second one. | `redirect=_spf.{op}`, or a macro record (`exists:%{i}._spf.{op}`). | `redirect` hands the whole policy to the operator and breaks the moment the customer adds another sender. Macros make every receiver query the operator for every message and are hard to debug. `-all` loses to `~all` because of the early-rejection problem RFC 9989 section 7.1 describes. | 4.4 |
| 6 | DMARC | Required before the domain may send (mail.md 3.3). Start at `p=none` with aggregate reports to `dmarc-reports@{domain}`. Path: none for at least 30 days, then `quarantine; t=y`, then `quarantine` with `np=reject`. `p=reject` is opt-in. In delegated mode `_dmarc` is a CNAME so each step is a button, not a DNS edit. | A static TXT the customer edits at every step. | Each step needs a DNS change, so most domains never leave `p=none`. RFC 9989 section 7.4 says domains whose users post to mailing lists SHOULD NOT publish `p=reject`, so `quarantine` is the right resting state for a mailbox host. | 4.6 |
| 7 | MTA-STS and TLS-RPT | Host both for the customer. `_mta-sts`, `mta-sts` and `_smtp._tls` are CNAMEs into per-domain names in `{hz}`. Certificates for `mta-sts.{domain}` are issued on demand. Roll out `testing` for 14 clean days, then `enforce`. | Tell customers to host the policy file themselves (Microsoft 365's position). | Almost nobody does. RFC 8461 section 8.2 defines exactly this delegation. | 4.7, 4.8 |
| 8 | DANE | Sign the MX hosts' zone and publish `3 1 1` TLSA records for the current and next key. Report DANE per customer domain as active only when the customer's own zone is signed. Never require it. | MTA-STS only. | DANE is the only downgrade-resistant option that needs no certificate authority, and it costs the customer nothing. | 4.9 |
| 9 | Checking records | Find the zone's name servers and query each one directly, with a TCP retry. Cross-check against two public validating resolvers over DNS-over-TLS. Validate DNSSEC locally. | Ask one or two public resolvers only. | Public resolvers serve cached answers, including cached "no such record" answers, so a user who has just fixed a record keeps seeing a failure. They also hide which name server is out of date. | 5 |
| 10 | Making setup easy | In order: Domain Connect synchronous flow for the hosted service; DNS-provider API tokens through the `dns-update` crate for self-hosters; then copy-and-paste rows, a zone-file snippet and a "send to my DNS admin" link. | Build OAuth integrations with each DNS provider. | Each provider needs its own app review and most small providers have no OAuth. Domain Connect reaches GoDaddy, IONOS, Cloudflare and others with one template; `dns-update` already covers more than 70 providers. | 6 |
| 11 | Hosting the customer's whole zone | Not in version 1. | Offer name-server delegation like Fastmail. | It means becoming a DNS host: a zone editor, DNSSEC signing, anycast, abuse handling. CNAME delegation gets most of the benefit. product.md 5.7 reaches the same verdict. | 6.6 |
| 12 | Monitoring and grace | Full re-check every 6 hours and on any SOA serial change. When ownership is lost: confirm for one hour, stop outbound mail after 72 hours, release the domain after 30 days. Inbound mail keeps flowing for as long as MX points at the service. | Suspend everything as soon as a check fails. | DNS hosts have outages and people make edits. Dropping inbound mail on a transient failure loses customer data. | 7 |
| 13 | On-demand certificates | `instant-acme` with a small orchestrator of our own. TLS-ALPN-01 first; HTTP-01 as the fallback and as the only option behind a load balancer, CDN or in serverless mode. One certificate per host name, ARI renewals, a gate (the name belongs to a verified domain and resolves to the service now), and a CAA record at the CNAME target that names the operator's ACME account (RFC 8657). A second ACME CA as fallback. | `rustls-acme`. | It takes a fixed list of names when it is configured and is built around one listener; it has no gate for "is this name allowed". | 10.3, 10.4 |
| 14 | Resolver inside the Docker image | Embed a validating recursive resolver (`hickory-resolver` 0.26.3 or later with the `recursor` and `dnssec-aws-lc-rs` features; it bundles both root keys, 20326 and 38696) and let the operator point at an external one instead. Extend its address filter (section 10.6). | Ship Unbound as a second process. | It breaks the single-binary goal. It stays the fallback: hickory's validator received a large batch of security fixes in September 2026. | 10.1 |
| 15 | API shape | A JMAP capability (`https://kin.example/ns/jmap/domains`) with `Domain`, `DomainRecord`, `DomainCheck`, `DkimKey` and `DnsCredential`, so the setup page updates through JMAP push; and a GraphQL surface generated from the same type definitions, with the same Cedar actions behind both. No separate REST mirror. | A REST API only, or JMAP only. | The web client is a JMAP client already, and a REST loop would poll. The owner wants GraphQL (R19); generating it from the same structs keeps the two from drifting, and a third surface would only add cost. | 11 |
| 16 | Server prerequisites for self-hosters | `kin doctor mail` (mail.md 9.1) runs the `host.*` rubric of section 9.3: PTR and forward confirmation, EHLO name, port 25 both ways, certificate, CAA, open relay, block lists, clock, resolver integrity. Leaving `sandbox` is refused while any `fail` remains. On platforms that block port 25 the wizard proposes `relay`, and the relay transport must support port 2525 or an HTTPS API because DigitalOcean, Linode and Scaleway also block 465 and 587. | Document the prerequisites and let people find out. | "It does not deliver" is the first impression of a self-hoster (mail.md R5); every item is cheap to test. | 9 |
| 17 | Outside view for self-hosters | An opt-in connect-back probe that connects only to the source address of the request, on a fixed list of ports, and returns banners, certificates, the relay test and the address it saw. | Ask the admin to test from another machine. | Most first-time self-hosters have no second network, and the open-relay test must not depend on a manual step. | 9.5 |
| 18 | Data model | A lifecycle state (`pending`, `verified`, `lapsing`, `suspended`, `released`, `expired`) separate from derived capabilities (`receive`, `send`, `hardened`), a unique index that allows one holder per name across tenants, and a hash-chained history per domain. | One linear state machine (`pending`, `verified`, `receiving`, `sending`, `hardened`, as inspiration.md 3.4 sketches). | A domain can send without receiving (external delivery) or receive while sending is blocked; a single line of states cannot say that. | 11, 12 |

### 1.1 Where this report and the other reports meet

| Topic | Other report | This report | Resolution |
|-------|--------------|-------------|------------|
| Ownership label and value | mail.md 6.1: `_kin-challenge` with `"kin-verify=<token>"`; kith.md 8.3: `_kin-challenge` with `"kin-domain-verification=<token>"`, Kith back-link accepted; inspiration.md 3.4: `kin-verification=<token>`; product.md 5.7: `_<service>-challenge` with a random token | Same label, method and back-link rule | Consistent. The value is fixed here as `token={token} expiry=never`, the IETF draft's form; the three earlier values were examples. |
| DKIM slots and rotation | mail.md D8 and 5.5: four slots, 6-month rotation, RSA-only list for Yahoo | Adopted | Consistent. |
| MX priorities | mail.md 6.1: equal priorities 10 and 10 | Adopted (10 and 20 only for a standby site) | Consistent. |
| SPF include name, DMARC report address | mail.md: `_spf.provider.example`, `dmarc-reports@` | Adopted | Consistent. |
| DMARC before sending | mail.md 3.3 item 1: no sending until SPF, DKIM and DMARC verify; mail.md 6.3: "fail if absent (sending to large receivers is disabled)" | `send` requires DMARC (section 11.3) | Follows 3.3, the stricter of mail.md's two statements; in delegated mode the `_dmarc` CNAME is in the default template, so it costs nothing. |
| DMARC `t=y` | mail.md 6.1: do not rely on `t=y` for staging, because receivers still on RFC 7489 ignore it | Stage 1 uses `t=y` | **Disagree, mildly.** Both reports agree on the fact. Here stage 1 is entered only after stage 0's exit test, so an old receiver applying full quarantine is acceptable, and RFC 9989 receivers get the gentler test. |
| MTA-STS and TLS-RPT targets | mail.md 6.2: one shared `_mta-sts` and `_smtp._tls` record for all tenants; per-domain names offered as an option in note 3 | Per-domain names (`sts-id.{key}.{hz}`, `tlsrpt.{key}.{hz}`) | Uses mail.md's option: each domain moves from `testing` to `enforce` on its own schedule, and removing a domain is one subtree delete. |
| Release after ownership loss | mail.md 6.3: released after 14 days without MX and ownership record | 30 days | **Disagree.** Outbound already stops at 72 hours, so the longer period costs nothing and covers a DNS host's incident or an admin's holiday. |
| Mode names | mail.md 9.1 mail mode `direct` | Publication mode renamed from "direct" to `inline` | Avoids two meanings of one word. |
| Domain states | inspiration.md 3.4: one linear state machine | Lifecycle plus capabilities | Decision 18. |
| Zone hosting | product.md 5.7: no authoritative DNS service | Same | Consistent. |
| Self-host records and automation | cloud.md 5.9: "Terraform owns the names, Kin owns the values" (placeholder record sets plus a credential scoped to exactly those names); `v=spf1 mx ~all`; CAA on Kin's own names, not the apex | Inline mode with a DNS API token (section 6.3); the same SPF for a single box (section 4.14) | Consistent. |
| TLS-RPT destination | cloud.md 5.9: `rua=mailto:tls-reports@<domain>` for a self-hosted domain | `https:` first (section 4.8), as mail.md 6.2 also lists it | **Disagree, mildly.** A report about failing to deliver to a domain should not depend on delivery to that domain. `mailto:` can be a second destination. |
| Relays and port 25 | cloud.md 1 and 2.5: DigitalOcean blocks 25, 465 and 587; relays on 2525 or HTTPS; an egress node as the R14-friendly alternative | Same (section 9.2) | Consistent. |
| Cedar action names | kith.md: `Type.verb` (`Tenant.manageAddresses`) | `Domain.create`, `Domain.applyDns`, ... | Consistent. |
| Discovery | jmap.md 4.4: add PACC (`_ua-auto-config`, `ua-auto-config`) as optional records | Added (section 4.10) | Consistent. |

---

## 2. Status snapshot: what is current on 2026-11-22

Everything in this table was checked today. Several items are newer than the model's training data.

### 2.1 Standards

| Topic | Status | Source |
|-------|--------|--------|
| DMARC | **RFC 9989** (May 2026, Standards Track) obsoletes RFC 7489 and RFC 9091. **RFC 9990** is aggregate reporting, **RFC 9991** is failure reporting. | [V] https://www.rfc-editor.org/rfc/rfc9989.txt |
| DMARC tags | Added: `np`, `psd`, `t`. Removed: `pct`, `rf`, `ri`. `t=y` asks receivers to apply one level below the stated policy. Policy discovery uses a DNS tree walk of at most 8 queries instead of the Public Suffix List. | [V] RFC 9989 sections 4.7, 4.10, A.6, C.5 |
| DMARC and `p=reject` | "domains that host users who might post messages to mailing lists SHOULD NOT publish ... p=reject"; a domain that wants reject SHOULD run `p=none` for at least a month, then `p=quarantine` for as long. Domains at `p=reject` MUST sign with DKIM and MUST NOT rely on SPF alone. | [V] RFC 9989 section 7.4 |
| External DMARC report destinations | The receiver looks up `{policy domain}._report._dmarc.{destination host}` TXT and needs a record that starts `v=DMARC1`. A wildcard `*._report._dmarc.{host}` is allowed. | [V] RFC 9990 section 4 |
| Domain control validation over DNS | `draft-ietf-dnsop-domain-verification-techniques-13` (22 June 2026, intended BCP, state "I-D Exists", expires 24 December 2026). Recommends a TXT record at `_<provider>-challenge.<domain>`, token metadata as `token=... expiry=...` (`expiry=never` for persistent validations), and says persistent validation must be bound to an account. | [V] https://www.ietf.org/archive/id/draft-ietf-dnsop-domain-verification-techniques-13.txt |
| Domain Connect | Now an IETF working group, DCONN. `draft-ietf-dconn-domainconnect-04` (7 October 2026, Standards Track); the OAuth flow moved to `draft-ietf-dconn-domainconnect-async-00` (18 June 2026). | [V] datatracker, draft text |
| Mail autoconfiguration | `draft-ietf-mailmaint-autoconfig-07` (2 November 2026, Informational). New required URL: `https://autoconfig.{domain}/.well-known/client-autoconfig.xml`. Has a JMAP server type. Defines a fallback through the MX host's domain. | [V] draft text |
| PACC (verified auto-configuration) | `draft-ietf-mailmaint-pacc-04` (5 October 2026, Standards Track): JSON at `https://ua-auto-config.{domain}/.well-known/user-agent-configuration.json` over TLS 1.3, its SHA-256 digest in a TXT at `_ua-auto-config.{domain}` (`v=UAAC1; a=sha256; d=...`); both names can be delegated to the provider by CNAME. | [V] draft text, sections 5.2.1 to 5.2.2.4 |
| BIMI | `draft-brand-indicators-for-message-identification-15` (31 October 2026), still an individual draft, not an RFC. | [V] datatracker |
| DKIM2 | Working-group drafts: `draft-ietf-dkim-dkim2-spec-09` and `draft-ietf-dkim-dkim2-dns-03` (both 2 November 2026). Key records stay at `<selector>._domainkey.<domain>`; key types are `rsa`, `ed25519`, `mldsa44`; a new Domain Policy Record sits at `_domainkey.<domain>` itself. `draft-ietf-dkim-dkim2-bcp-01` (9 September 2026, intended BCP) section 3.5: "New keys SHOULD be published under a new selector" and "Selector names SHOULD NOT be reused once retired". | [V] draft text |
| ARC | Being reclassified as Historic (`draft-ietf-dmarc-arc-to-historic`), as stated by the `mail-auth` README. Not independently checked on the datatracker. | [V] for the README statement |
| ACME `dns-persist-01` | `draft-ietf-acme-dns-persist-03` (16 November 2026). Record: `_validation-persist.{domain}` TXT `"letsencrypt.org; accounturi=...; policy=wildcard; persistUntil=..."`. Let's Encrypt staff said on 25 June 2026 that it will not be deployed until an open draft issue is resolved; no production date was found. | [V] draft, Let's Encrypt blog of 18 February 2026; [V-s] community thread |
| ACME `dns-account-01` | `draft-ietf-acme-dns-account-label-05` (20 November 2026), in IESG Evaluation. Label `"_" base32(SHA-256(<account URL>)[0:10]) "._acme-challenge"`. | [V] datatracker, draft text |
| IANA underscore registry | `_dmarc` now cites RFC 9989. `_kith` and `_kin-challenge` are **not** registered. | [V] https://www.iana.org/assignments/dns-parameters/underscored-globally-scoped-dns-node-names.csv |

### 2.2 Let's Encrypt

| Fact | Source |
|------|--------|
| Default (`classic`) certificates become 64 days on 10 February 2027 and 45 days on 16 February 2028. The `tlsserver` profile has issued 45-day certificates since 13 May 2026. The `shortlived` profile issues roughly 6-day (160-hour) certificates and has been generally available since 15 January 2026. | [V] https://letsencrypt.org/2025/12/02/from-90-to-45 , https://letsencrypt.org/2026/10/07/64-day-certs , https://letsencrypt.org/docs/profiles/ |
| Authorisation reuse falls from 30 days to 10 days (February 2027) and 7 hours (February 2028); `tlsserver` already uses 7 hours. | [V] same |
| Rate limits (page updated 5 August 2026): 300 new orders per account per 3 hours (refills 1 per 36 s); 50 certificates per registered domain per 7 days, counted globally across accounts; 5 per exact set of identifiers per 7 days; 5 authorisation failures per identifier per account per hour; an identifier is paused after 1,152 consecutive failures; up to 100 identifiers per certificate; 10 new accounts per IP address per 3 hours. Renewals through ARI are "exempt from all rate limits". | [V] https://letsencrypt.org/docs/rate-limits/ , https://letsencrypt.org/2026/02/24/rate-limits-45-day-certs |
| HTTP-01 "allows hosting providers to issue certificates for domains CNAMEd to them"; it follows up to 10 redirects, to ports 80 and 443 only. | [V] https://letsencrypt.org/docs/challenge-types/ |
| CAA lookups follow CNAMEs, and the search climbs the original name's tree until a non-empty set is found. | [V] https://letsencrypt.org/docs/caa/ ; RFC 8659 section 3 ("chasing aliases"), re-read today |

### 2.3 Rust crates

Versions are from crates.io (API at the start of the session, sparse index later). [V]

| Crate | Latest | Notes |
|-------|--------|-------|
| `hickory-resolver` | 0.26.3 (2026-09-10), MSRV 1.88, MIT OR Apache-2.0 | 0.26.0 (2026-04-16) merged `hickory-recursor` into this crate behind the `recursor` feature. DNSSEC behind `dnssec-aws-lc-rs` or `dnssec-ring`; DoT, DoH, DoQ, DoH3 behind `tls-*`, `https-*`, `quic-*`, `h3-*` [V: `crates/resolver/Cargo.toml`]. |
| `hickory-proto` | 0.26.3 | Message encoding only since 0.26; network code moved out. Bundles root trust anchors 20326 and 38696 [V: `crates/proto/src/dnssec/trust_anchor.rs:31-32`]. |
| `hickory-net` | 0.26.3 | New in 0.26. Holds transports (`UdpClientStream`, `TcpClientStream`) and the `client` module. |
| `hickory-client` | 0.25.2 stable; 0.26.0-alpha.1 was the last | **Discontinued.** "No future releases of the hickory-client crate are expected." Use `hickory_net::client`. |
| `hickory-server` | 0.26.3 | Authoritative server library. |
| `mail-auth` | 0.15.1 (2026-10-30), Apache-2.0 OR MIT | SPF, DKIM, DMARC (cites RFC 9989, 9990, 9991), ARC, DKIM2 draft -08, `MtaStsRecord`, `TlsRptRecord`, `verify_iprev`. Uses hickory-resolver 0.26 or DNS-over-HTTPS. |
| `instant-acme` | 0.8.5 (2026-02-24), Apache-2.0 | ARI (RFC 9773), profiles, external account binding. |
| `rustls-acme` | 0.15.4 (2026-08-11), Apache-2.0 OR MIT | TLS-ALPN-01 or HTTP-01. |
| `tokio-rustls-acme` | 0.10.0 (2026-11-19) | A fork of the above. |
| `rcgen` | 0.14.10 (2026-08-28), MSRV 1.88, MIT OR Apache-2.0 | Certificate generation, for the TLS-ALPN-01 challenge certificate. |
| `x509-parser` | 0.18.1 (2026-02-05), MIT OR Apache-2.0 | Certificate inspection; instant-acme's optional ARI helper uses it. |
| `ipnet` | 2.12.2 (2026-09-06), MIT OR Apache-2.0 | Address filters. |
| `dns-update` | 0.6.2, Apache-2.0 OR MIT | RFC 2136 plus "over 70" DNS-provider APIs, one RRset-oriented interface. |
| `cloudflare` 0.14.0, `aws-sdk-route53` 1.138.0, `google-dns1` 7.0.0+20251211, `hcloud` 0.27.0, `dnsimple` 8.0.0 | | Per-provider SDKs, if a deeper integration is ever wanted. |
| `icann-rdap-client` | 1.0.1 (2026-10-06), MSRV 1.97.1, MIT OR Apache-2.0 | RDAP client for expiry detection. |
| `idna` 1.1.0 (MIT OR Apache-2.0), `psl` 2.1.261 (re-released daily) and `publicsuffix` 2.3.0 (MIT/Apache-2.0), `domain` 0.12.3 (BSD-3-Clause) | | Names and public suffixes. |

**hickory-dns 0.26.2 (2026-09-03) is a security release.** Its notes say it "fixes a large number of security vulnerabilities", most in DNSSEC validation, denial of service and parser panics, and list more than fifteen advisories including forged proofs of non-existence. 0.26.3 fixes regressions from it. Pin `>= 0.26.3`. [V: https://github.com/hickory-dns/hickory-dns/releases]

Kith itself already depends on `hickory-resolver = "0.26"` [V: `/Users/carter/Code/kith/Cargo.toml:33`].

---

## 3. How the leaders do it

Sources for each provider are listed at the end of its subsection. "Live DNS" means a `dig` query made today against 1.1.1.1.

### 3.1 Zoho Mail (the owner's stated inspiration)

| Aspect | What Zoho does |
|--------|----------------|
| Ownership methods | Four. (1) One-click through Domain Connect for IONOS, GoDaddy and Cloudflare. (2) TXT at the apex: `zoho-verification=zb********.zmverify.zoho.com`. (3) CNAME: host `zb********` pointing to `zmverify.zoho.com`. (4) HTML file at `/zohoverify/verifyforzoho.html` containing a 13-digit code, which Zoho says it does not recommend. [V] |
| Does the token stay? | No. "It is recommended to delete the TXT records ... once the verification is successfully completed." A one-off check. [V] |
| MX | `mx.zoho.com` 10, `mx2.zoho.com` 20, `mx3.zoho.com` 50. The top-level domain changes with the data centre (`zoho.eu`, and so on). [V] |
| SPF | `v=spf1 include:zohomail.com -all`, or `include:one.zoho.com` when several Zoho services send. The page also shows a `~all` form. `spf.zohomail.com` is a flat list of `ip4:` terms. [V, live DNS] |
| DKIM | The admin picks a selector name and a key length of 1024 or 2048 bits, pastes a **TXT** record at `<selector>._domainkey`, clicks Verify, then enables it. Several selectors can exist and can be assigned to groups of users. No CNAME, so no automatic rotation. [V] |
| DMARC | A three-phase guide: `p=none`, then `p=quarantine`, then `p=reject`, with `pct` to ramp. `pct` no longer exists in RFC 9989. The console has a DMARC report viewer. [V] |
| Status | A Verify button per record type; a public lookup tool ("Toolkit"); a "Send to your DNS admin" action that e-mails the record values to someone else. [V] |
| Existing mail | Create users first, consider a temporary catch-all, then replace MX; "ensure that only Zoho Mail's MX records are active". Separate pages cover dual delivery and e-mail routing. [V] |
| Expiry | A documented section: when the domain expires, verification becomes invalid, addresses stop, and after renewal the admin must re-verify and reconfigure MX. [V] |
| Domain Connect | Template `zoho.com.zmail_hosting` version 6: a verification CNAME, three MX records, an `SPFM` record, three DKIM TXT records, a DMARC TXT. Zoho's template is deployed at GoDaddy and at Cloudflare (both returned HTTP 200 to the template query today). [V] |
| Rough edges | Host names differ per data centre. DKIM is manual and still offers 1024 bits. The verification record sits at the apex. The HTML method proves web control, not DNS control. |

Sources: https://www.zoho.com/mail/help/adminconsole/domain-verification.html (last updated 8 October 2026), `.../configure-email-delivery.html`, `.../spf-configuration.html`, `.../dkim-configuration.html`, `.../dmarc-policy.html`; https://raw.githubusercontent.com/Domain-Connect/Templates/master/zoho.com.zmail_hosting.json

### 3.2 Google Workspace

| Aspect | What Google does |
|--------|------------------|
| Ownership | TXT at the apex (or at the subdomain being added): `google-site-verification=...`. The help page says "Once verified, the TXT record can be safely removed." HTML-file and meta-tag methods are not offered for Workspace because they "can be used by malicious actors to create fraudulent Google Workspace accounts". [V] |
| Deadline | Verify within 9 days of a trial; an unverified account without billing is deleted within 21 days. [V] |
| MX | One record: `smtp.google.com`, priority 1. Accounts from before 2023 may still use the five `ASPMX.L.GOOGLE.COM` records; both work. [V] |
| SPF | `v=spf1 include:_spf.google.com ~all`. `_spf.google.com` is now a flat list of `ip4:` and `ip6:` terms. [V, live DNS] |
| DKIM | A **TXT** record at `google._domainkey`, 2048 bits, or 1024 "if your domain host doesn't support 2048-bit keys". New accounts wait 24 to 72 hours before the key can be generated. The page has a section on hosts that cannot take a 2048-bit key in one 255-character string. No CNAME, no automatic rotation. [V] |
| DMARC | Documented with `p=` examples; "Allow 48 hours after setting up SPF and/or DKIM before setting up DMARC." [V] |
| Status | A setup tool with per-registrar steps for Route 53, Bluehost, Cloudflare, GoDaddy, Hostinger, IONOS, Namecheap, Shopify, Squarespace, Wix and WordPress, and a "Come back here and confirm" step. Nearly every page says changes "can take up to 72 hours". [V] |
| Existing mail | Split delivery (two systems, by recipient), dual delivery (a copy to each), and a catch-all address, all as routing settings. [V] |
| Rough edges | Manual DKIM TXT with a 255-character problem. The "72 hours" wording. The apex TXT. DKIM signing for the customer's domain is off until an admin turns it on [R]. |

Sources: https://support.google.com/a/answer/60216 , `/16018515` (updated 10 November 2026), `/174125`, `/10684623`, `/174124`, `/11613097`, `/10032169`, `/2685650`.

### 3.3 Microsoft 365

| Aspect | What Microsoft does |
|--------|---------------------|
| Ownership | Three manual methods: a TXT record; "If you can't add a TXT record, add an MX record" (with a high priority number so it does not take mail); or a text file at the web root such as `http://mydomain.com/ms39978200.txt`. Plus an automatic path through Domain Connect. The TXT value has the form `MS=ms########` [R]. [V for the methods] |
| MX | Host `@`, priority 0, TTL 3600, value shown in the admin centre (historically `<domain-with-dashes>.mail.protection.outlook.com` [R]). "Exchange Online only supports TTL values less than 6 hours." [V] |
| SPF | `v=spf1 include:spf.protection.outlook.com -all`. The page says to merge into an existing record. [V] |
| DKIM | Optional. Two **CNAME** records: `selector1._domainkey` and `selector2._domainkey`. Since May 2025 new domains point to `selectorN-<domain-with-dashes>._domainkey.<tenant-prefix>.<letter>-v1.dkim.mail.microsoft`; older domains point to `selectorN-<domain-with-dashes>._domainkey.<tenant>.onmicrosoft.com`. One selector is active, the other is used after the next rotation. `New-DkimSigningConfig -KeySize` defaults to 1024. [V] |
| DANE | Opt-in per domain with `Enable-DnssecForVerifiedDomain`, which returns a new MX name such as `contoso-com.o-v1.mx.microsoft` in a DNSSEC-signed zone; Exchange Online provisions the TLSA records. `mx.microsoft` has a DS record. [V, live DNS] |
| MTA-STS | "MTA-STS policy files aren't something that Exchange Online can host on behalf of customers." Customers are pointed at Azure static hosting. [V] |
| Autodiscover | CNAME `autodiscover` to `autodiscover.outlook.com`. [V] |
| Existing mail | Add users before MX. Either remove the old MX or give it a lower priority. With Domain Connect "the registrar might offer to automatically delete the existing MX record". [V] |
| Rough edges | DKIM is opt-in and defaults to 1024 bits in PowerShell. Two DKIM target formats exist that "can't coexist for the same selector". MX is tenant-specific. No hosted MTA-STS. The Domain Connect template carries eight non-mail records (`sip`, `lyncdiscover`, `enterpriseregistration`, and so on). |

Sources: https://learn.microsoft.com/en-us/microsoft-365/admin/setup/add-domain , `.../get-help-with-domains/create-dns-records-at-any-dns-hosting-provider`, https://learn.microsoft.com/en-us/defender-office-365/email-authentication-dkim-configure , https://learn.microsoft.com/en-us/purview/how-smtp-dane-works , `.../enhancing-mail-flow-with-mta-sts`; template `microsoft.com.o365.json`.

### 3.4 Fastmail

| Aspect | What Fastmail does |
|--------|--------------------|
| Ownership | No separate token is documented. Three modes: name servers hosted at Fastmail ("the easiest, most commonly used option"), MX only, or neither. [V] |
| MX | `in1-smtp.messagingengine.com` 10, `in2-smtp.messagingengine.com` 20. Optional wildcard `*.{domain}` MX for subdomain addressing, with the note "An A record hides the wildcard subdomain MX record." Regional MX hosts exist for data residency. [V] |
| SPF | `v=spf1 include:spf.messagingengine.com ?all` in the docs (neutral, not soft-fail). The include is flat. [V, live DNS] |
| DKIM | Three **CNAME** records: `fm1._domainkey`, `fm2._domainkey`, `fm3._domainkey` to `fmN.{domain}.dkim.fmhosted.com`. The target embeds the customer's domain; there is no opaque id. [V, live DNS] |
| DMARC | `v=DMARC1; p=none;` [V] |
| Discovery | SRV: `_submissions._tcp` 0 1 465 `smtp.fastmail.com`; `_imaps._tcp` 0 1 993; `_pop3s._tcp` 10 1 995; `_jmap._tcp` 0 1 443 `api.fastmail.com`; `_autodiscover._tcp` 0 1 443; `_carddavs._tcp` and `_caldavs._tcp` 0 1 443; and `0 0 0 .` records for `_submission`, `_imap`, `_pop3`, `_carddav`, `_caldav` to say "not offered without TLS". [V] |
| TTL | "All entries have a 1 hour TTL." [V] |
| Rough edges | An internationalised domain must be converted to Punycode by the user before adding it. `messagingengine.com` is not DNSSEC-signed, so there is no DANE. [V, live DNS] |

Sources: https://www.fastmail.help/hc/en-us/articles/360060591153-Manual-DNS-configuration , `/360058753394-Custom-Domains-with-Fastmail`, `/1500000280261`.

### 3.5 Proton Mail

| Aspect | What Proton does |
|--------|------------------|
| Ownership | TXT at `@`: `protonmail-verification=<40 hex characters>`. Suggests TTL 300. [V, live DNS] |
| MX | `mail.protonmail.ch` 10, `mailsec.protonmail.ch` 20. "Be sure to delete any existing MX records, or that Proton Mail's MX records have the lowest priority number." [V, live DNS] |
| SPF | `v=spf1 include:_spf.protonmail.ch ~all`. The include has one nested include. [V, live DNS] |
| DKIM | Three **CNAME** records: `protonmail._domainkey`, `protonmail2._domainkey`, `protonmail3._domainkey` to `protonmailN.domainkey.<52-character id>.domains.proton.ch`. "We will generate a new 2048-bit key every six months." A domain that used the old manual TXT must delete it first. [V, live DNS] |
| DMARC | Shown in the wizard; "We recommend using `p=quarantine` policy for most domains." [V] |
| Transport security | For its own domains Proton delegates by CNAME: `_mta-sts.proton.me` to `_mta-sts.protonmail.ch` and `_smtp._tls.proton.me` to `_smtp._tls.protonmail.ch` (`v=TLSRPTv1; rua=https://reports.proton.me/reports/smtptls`). `protonmail.ch` is signed and `_25._tcp.mail.protonmail.ch` has two `3 1 1` TLSA records. [V, live DNS] |
| Status | A tab per record type with a green tick, and an e-mail when the DKIM names are ready. [V] |
| Rough edges | Apex TXT. DKIM values only appear after verification. The help pages give the values only as screenshots. |

Sources: https://proton.me/support/custom-domain , https://proton.me/support/anti-spoofing-custom-domain .

### 3.6 Migadu, Purelymail, mailbox.org

| Aspect | Migadu | Purelymail | mailbox.org |
|--------|--------|------------|-------------|
| Ownership | Apex TXT `hosted-email-verify=<8 characters>` [V, live DNS on migadu.com] | Apex TXT, value per account. The docs explain why: "If ... you deleted your Purelymail account but forgot to remove your DNS records, needing to add this record would prevent somebody else from using your domain for email." [V] | TXT key [R] |
| MX | `aspmx1.migadu.com` 10, `aspmx2.migadu.com` 20 [V] | `mailserver.purelymail.com`, priority 50 [V] | `mxext1.mailbox.org` 10, `mxext2` 10, `mxext3` 20 [R; the hosts resolve today] |
| SPF | `include:spf.migadu.com -all`; that include has four nested includes [V, live DNS] | `v=spf1 include:_spf.purelymail.com ~all` [V] | `include:mailbox.org` [R] |
| DKIM | Three CNAMEs `key1/2/3._domainkey` to `keyN.{domain}._domainkey.migadu.com` [V, live DNS] | Three CNAMEs `purelymail1/2/3._domainkey` to `key1/2/3.dkimroot.purelymail.com`. The same three keys serve every customer. [V] | Selectors `MBO0001` and `MBO0002` are RSA, `MBO0003` and `MBO0004` are Ed25519 [V, live DNS]; customers CNAME them [R] |
| DMARC | TXT | CNAME `_dmarc` to `dmarcroot.purelymail.com`, which holds `v=DMARC1; p=reject; ruf=...` for everyone [V, live DNS] | TXT |
| Other | Wildcard MX for subdomain addressing; optional Migadu-hosted DNS; SRV `_autodiscover._tcp`, `_imaps._tcp` [V] | "Deliver Mail To" setting: Purelymail, External Server, or Relay. Cloudflare records must be "DNS only". "Can't you add records for me? Unfortunately, no." [V] | Zone is DNSSEC-signed with `3 1 1` TLSA on its MX hosts [V, live DNS] |

Sources: https://purelymail.com/docs/domainDocs ; https://migadu.com/guides/subdomain_addressing/ (Migadu's DNS setup instructions are only in its admin panel); live DNS.

### 3.7 iCloud Mail custom domains and Cloudflare Email Service

**iCloud** [V]: TXT at `@` with a personal value; SPF `"v=spf1 include:icloud.com ~all"`; MX `mx01.mail.icloud.com.` and `mx02.mail.icloud.com.`, both priority 10; a single DKIM CNAME `sig1._domainkey` to `sig1.dkim.{domain}.at.icloudmailadmin.com.`; TTL 3600. The setup asks for the addresses already in use on the domain *before* the DNS change. Limits: five domains, ten addresses per person per domain. A Domain Connect template exists (`icloud.com.custom_email_domain`, version 2). Rough edges: one DKIM selector only; `icloud.com` redirects to `_spf.icloud.com`, which has three nested includes [live DNS]. Sources: https://support.apple.com/en-us/102374 , `/102540`.

**Cloudflare Email Service** (Email Routing and Email Sending; docs updated 17 November 2026) [V]: only for zones on Cloudflare DNS, so Cloudflare writes the records itself and then **locks** them ("Locked records ... cannot be edited or deleted from DNS > Records until they are unlocked"). Routing: MX `route1/2/3.mx.cloudflare.net`, SPF `v=spf1 include:_spf.mx.cloudflare.net ~all`, DKIM TXT at `cf2024-1._domainkey`. Sending: everything on a `cf-bounce` subdomain (three MX, an SPF TXT, DKIM at `cf-bounce._domainkey`) plus `_dmarc` `v=DMARC1; p=reject;`, added "only if the domain has no DMARC record" and left unlocked. Source: https://developers.cloudflare.com/email-routing/setup/email-routing-dns-records/ .

### 3.8 Sending services: the DKIM-by-CNAME patterns

| Service | Records | Rotation | Status model |
|---------|---------|----------|--------------|
| Amazon SES | Easy DKIM: three CNAMEs `<token>._domainkey.{domain}` to `<token>.dkim.amazonses.com` (Domain Connect template: `%dkimSelectorN%.%dkimZone%.amazonses.com`). 2048 bits by default. The DKIM records are also the domain verification. Custom MAIL FROM subdomain: MX 10 `feedback-smtp.<region>.amazonses.com` plus SPF `include:amazonses.com`. "Deterministic Easy DKIM" reuses the same tokens in other regions. [V] | By SES, behind the CNAMEs. [R] | Pending for up to 72 hours, then failed. [V] |
| Postmark | DKIM is a **TXT** at `<timestamp>pm._domainkey.{domain}`. Return-Path is a CNAME `pm-bounces.{domain}` to `pm.mtasv.net`. [V] | Manual but modelled: the Domains API exposes `DKIMHost`, `DKIMPendingHost`, `DKIMRevokedHost`, `SafeToRemoveRevokedKeyFromDNS`, `DKIMUpdateStatus`. [V] | `SPFVerified`, `WeakDKIM`, `DKIMVerified`, `ReturnPathDomainVerified`. [V] |
| Mailgun | SPF `v=spf1 include:mailgun.org ~all`; MX `mxa.mailgun.org` and `mxb.mailgun.org`, both 10; a tracking CNAME to `mailgun.org`. "Automatic Sender Security": two CNAMEs `pdk1._domainkey` and `pdk2._domainkey` to `pdkN._domainkey.<id>.dkim1.mailgun.com`. [V-s] | 2048-bit keys rotated every 120 days by default; minimum interval 5 days. [V-s] | Verified or unverified; 24 to 48 hours. [V-s] |
| Resend | DKIM TXT `resend._domainkey` = `p=<key>`; on a `send` subdomain, MX 10 `feedback-smtp.<region>.amazonses.com` and SPF `include:amazonses.com`; optional inbound MX. "For domains created after August 2026, Resend may generate CNAME records instead" for the SPF-related records. [V] | Not documented. | `not_started`, `pending`, `verified`, `partially_verified`, `partially_failed`, `failed` (not detected within 72 hours), `temporary_failure` (a verified domain lost a record; re-checked for 72 hours). [V] |

Resend also documents the **second-claimant** case: "A domain can only be active on one Resend team at a time." A second team gets `403 The example.com domain has been registered already`, can start a *claim*, receives a TXT record, and has 7 days; on success Resend "release[s] the domain from the previous team". Claim statuses: `pending`, `verified`, `completed`. [V: https://resend.com/docs/dashboard/domains/claim.md]

### 3.9 Comparison and lessons

| Provider | Ownership record | Stays published? | DKIM | DKIM records | Hosted DMARC | Hosted MTA-STS | SPF include cost (lookups) |
|----------|------------------|------------------|------|--------------|--------------|----------------|----------------------------|
| Zoho | Apex TXT, CNAME, HTML file, Domain Connect | Told to delete | TXT | 1 or more | No | Not documented | 1 |
| Google Workspace | Apex TXT | May delete | TXT | 1 | No | Not documented | 1 |
| Microsoft 365 | TXT, MX, file, Domain Connect | Not stated | CNAME | 2 | No | No, by statement | 1 |
| Fastmail | None; NS or MX | n/a | CNAME | 3 | No | Not documented | 1 |
| Proton | Apex TXT | Not stated | CNAME | 3 | No | Not documented | 2 |
| Migadu | Apex TXT | Not stated | CNAME | 3 | No | Not documented | 5 |
| Purelymail | Apex TXT | Implied yes | CNAME (shared keys) | 3 | Yes, fixed `p=reject` | Not documented | not measured |
| iCloud | Apex TXT | Not stated | CNAME | 1 | No | Not documented | 4 or more |
| SES | The DKIM CNAMEs | Yes | CNAME | 3 | No | n/a | 1 |
| Resend | DKIM TXT | Yes, re-checked | TXT | 1 | No | n/a | 1 |

Lessons this design takes from the survey [P]:

1. **Every provider that rotates DKIM without the customer uses CNAMEs, with two or three slots.** Those that use TXT (Zoho, Google, Postmark) leave rotation to a human.
2. **Opaque per-customer identifiers in CNAME targets** (Proton, SES, Mailgun, Microsoft) are safer than targets derived from the domain name (Fastmail, Migadu, iCloud) or shared by all customers (Purelymail): a CNAME left behind after a customer leaves cannot be re-attached to anyone else.
3. **Nobody in the mailbox-provider group documents hosting MTA-STS for customer domains, and Microsoft says outright that it will not.** RFC 8461 section 8.2 describes exactly how a provider can. This is a real differentiator.
4. **The apex TXT record is the common habit and the common regret.** `proton.me` and `mailbox.org` each return an apex TXT set too long to print in one line.
5. **Resend's status vocabulary is the most useful**: it separates "never checked", "checking", "verified", "one capability verified", and "was verified, now missing, in a 72-hour grace period".
6. **Asking for the existing addresses before the MX change** (iCloud) and **"send these instructions to my DNS admin"** (Zoho) are cheap features that remove real failure modes.
7. **Include targets differ a lot in cost.** Google, Microsoft, Zoho, Fastmail and Cloudflare now publish flat lists; Migadu's and iCloud's cost four or five of the customer's ten lookups.

---

## 4. Recommended record set and label naming

Everything in this section is a proposal [P] unless marked otherwise.

### 4.1 Two publication modes

| | Delegated mode | Inline mode |
|---|----------------|-------------|
| Who it is for | A hosted operator with many tenants. | The Docker self-host; anyone who will not or cannot use CNAME delegation. |
| What the customer publishes | CNAMEs for DKIM, DMARC, MTA-STS and TLS-RPT that point into the operator's hosted-records zone `{hz}`. MX, SPF and the ownership TXT are ordinary records. | Every record with its real value. |
| Who changes values later | The operator, by changing records in `{hz}`. The customer never edits DNS again. | A DNS-provider API token (through `dns-update`), or the admin by hand with reminders. |
| DKIM rotation | Automatic. | Automatic with an API token; manual otherwise. |
| What the operator must run | An authoritative zone for `{hz}`. It need not be a server the project writes: a zone at any DNS provider with an API, or any server that accepts RFC 2136 updates, driven through `dns-update`. | Nothing extra. |
| Failure mode to plan for | If `{hz}` stops answering, every customer's DKIM fails. Run it on at least two independent name-server sets and sign it with DNSSEC. | None beyond the customer's own DNS host. |

The record generator takes `(domain, tenant, mode, enabled apps, operator config)` and returns a list of expected records. The checker in section 5 compares the list with what DNS says. "Enabled apps" lets each app declare the records it needs (section 12, R15).

The mode names are deliberately not mail.md's mail modes (`sandbox`, `relay`, `direct`, mail.md 9.1): a self-hoster typically runs `inline` publication with `relay` or `direct` mail.

`{hz}` should be a registrable domain of its own, as Fastmail (`fmhosted.com`), Apple (`icloudmailadmin.com`), Proton (`domains.proton.ch`) and Microsoft (`dkim.mail.microsoft`) do. That keeps customer-pointed records away from the service's web origin and lets the zone be signed and moved independently.

CNAME **targets** in this design contain no underscore. Microsoft, Migadu and Mailgun do use underscores in targets [V], so they mostly work, but some DNS control panels validate a CNAME target as a host name and reject them [R].

### 4.2 Ownership

**The record.**

```
_kin-challenge.example.com.   3600 IN TXT "token=ujmmovf2vn55tgyeq3kd6r2x5wnh7pzb4cfa3sdl2tq6vyxk4e7m expiry=never"
```

Each choice follows `draft-ietf-dnsop-domain-verification-techniques-13`, re-read today [V]:

| Choice | Value | Draft |
|--------|-------|-------|
| Owner name | `_kin-challenge.{domain}`, the draft's `_<provider>-challenge` shape | 6.2 |
| Value | `token=` first, then `expiry=never`: "if the record should never expire (for instance, persistent validations that are checked periodically ...) ... the 'expiry' key SHALL be set as 'expiry=never'" | 6.1.2, 6.3 |
| Token | 32 random bytes, base32 lower case without padding (52 characters). The draft asks for "adequate entropy" and recommends base32 for DNS because it is case-insensitive and host-name safe | 6.1.1, 6.1.1.1 |
| Binding | Stored with the (tenant, domain) claim; only that claim accepts it. A new token is issued whenever an expired claim is restarted. "Persistent validation is only appropriate for applications where the Application Service Provider keeps the validation bound to a specific User account" | 3 |
| Several claimants | Several TXT records may share the label; the verifier needs "at least one record" that matches | 6.1 |
| Stays published | Yes. It is re-checked for the life of the domain, and removing it starts the lapsing path of section 7.3. The help text says so, as the draft requires: "clear instructions for how to perform revocations through the removal of a Validation Record, including details on the frequency at which re-validation is performed" | 6.3 |

The label is operator configuration with `_kin-challenge` as the default. It is copied into each domain row when the claim is created and never re-read (section 11.4), so renaming the product or white-labelling an operator cannot invalidate an existing proof.

**Why a random token, and not the tenant's DID, by default.** Kith already defines a DNS back-link: "a TXT record at `_kith.{host}` reading `did=did:kith:…`, optionally followed by `;hub=https://hub.example`. It vouches for the host's own aliases, `https://{host}` and `did:web:{host}`" [V: `/Users/carter/Code/kith/spec/05-aliases.md:59-61`]. One record could then prove the domain to Kin and to Kith. It loses as the default for three reasons:

1. A Kin tenant is a database row and need not have an organisation DID (assumption 1; kith.md decision 12 [V kith.md]).
2. Kith's formats "will change until v1" (kith.md 9.1, item 1 [V]); a label in thousands of customer zones should not depend on them.
3. A DID in DNS ties all of a tenant's domains together in public.

A random token is not weaker. It is public once published, but it is accepted only for the claim it was issued to, and only someone who controls the zone can publish it. The draft lists "a random token" first among valid constructions [V section 6.1.1].

**The Kith alternative** (proof method `kith`). Accepted when the tenant has a registered organisation DID:

```
_kith.example.com.   3600 IN TXT "did=did:kith:<52 base32 chars>;hub=https://hub.kin.example"
```

1. Read the TXT RRset at `_kith.{domain}` from every authoritative name server (section 5). Parse with `kith_core::resolve::from_txt`, which skips fields it does not know [V: `/Users/carter/Code/kith/crates/kith-core/src/resolve.rs:190-208`] and is "network-free" [V: same file, line 8], so Kin feeds it answers from its own engine.
2. Pass when exactly one DID is named and it is the tenant's registered organisation DID. Several different DIDs: `ambiguous`, which fails a new claim and puts an existing holder into the lapsing path. Kith's own resolver refuses to choose between roots too: "resolution MUST fail" [V: `spec/05-aliases.md`, resolution step 4].
3. The DNS half decides for Kin. kith.md 8.3 says so: "the DNS half alone already proves DNS control **to Kin**" [V]. The other half, `alias_link { alias: "https://{domain}" }` in the organisation's key event log checked with `links_back`, is shown as the `own.alias` row and is required only before a feature lets *other* instances rely on the binding. kith.md 8.3 item 2 checks both halves; this report does not, because the event needs the organisation's *manage* policy [V: `spec/01-identity.md:249`], possibly a quorum of signers, and tying verification to those keys is the very cost kith.md gives for not making the back-link the only proof.
4. How a tenant proves to Kin that it controls an organisation DID is a Kith-side question (kith.md 9.2, R12). Until that exists, an operator binds an organisation DID to a tenant by hand, and only such tenants can use this method.

**One-time freshness challenge.** The same label with a dated expiry seven days ahead, `"token=<new token> expiry=2026-11-29"`. It is demanded, in addition to the persistent proof, when RDAP shows that the domain was registered again after the tenant verified it (section 7.4), and can be removed once it passes.

**Scope.**

| Case | Rule |
|------|------|
| A subdomain in the same zone as a verified parent, same tenant | Covered by the parent's record. This matches DMARC: a signature with `d=example.com` aligns with a From address at `sub.example.com` under relaxed alignment. |
| A subdomain that is a separately delegated zone (it has its own NS records) | Needs its own `_kin-challenge.sub.example.com` record. Whoever runs that zone decides. |
| A different tenant wants a subdomain | It must publish its own proof at the subdomain. The more specific record wins; the parent's tenant is told. |
| A public suffix in the ICANN section (`co.uk`) | Refused. The draft: providers "SHOULD NOT allow verification of ownership for domains which are public suffixes in the 'ICANN' division" [V: section 9.9]. |
| Special-use names (`.test`, `.localhost`, `.invalid`, `.local`, `.onion`) | Refused, except in the developer mode of section 9.4. |

**Protection against takeover.**

1. **One holder at a time.** A unique index on the domain name over the states `verified`, `lapsing` and `suspended` (section 11.4).
2. **No oracle.** Adding a domain never reveals whether another tenant holds it. The claimant sees ordinary `pending` until its own DNS proof passes. (Resend and Google reveal this up front [V for Resend].)
3. **Transfer follows DNS.** If DNS now proves tenant B and no longer proves holder A, A enters the lapsing path at once and is notified; when A's loss is confirmed (three failed checks over at least an hour) B becomes the holder. If DNS proves both, nothing moves.
4. **Data never follows the domain.** B gets the name with empty mailboxes. A keeps its stored mail; its addresses at the domain stop working. The draft's section 9.13: re-validation by a different user must not be "treated as 'reactivation' in a way that grants access to potentially sensitive resources" [V].
5. **Hosted records are keyed by `{key}`, which is per claim.** Removing or releasing a domain deletes its records in `{hz}`, so any CNAME the old customer forgot now points at nothing. A later tenant gets a new `{key}`.
6. **Certificates are issued only for verified domains** (section 10.3).
7. **No recovery by e-mail to a lapsed domain.** Once a domain leaves `verified`, addresses in it must not be usable for password reset or as a Kith verified contact. Kith's roadmap already notes the gap: "a domain that changed owners keeps attesting for the old holder until someone else proves it or it goes stale" [V: `/Users/carter/Code/kith/docs/roadmap.md:288`].
8. **Re-registration detection** through RDAP forces a fresh challenge (section 7.4). Without it, a new registrant who copies the old zone file would re-publish the old proof; the draft calls this "Reintroduction of Validation Records" [V: section 9.11]. This applies equally to a token and to a `_kith` record.

**Rejected methods.** HTML file and meta tag (they prove control of a web server, and Google's own help says they "can be used by malicious actors" [V]). An MX "code" record (Microsoft's fallback; it puts a junk MX in the zone). Verification by "MX already points here" alone (Fastmail's implicit model; it gives the domain to whichever tenant typed the name first).

**Follow-up for the project and for Kith.** Neither `_kin-challenge` nor `_kith` is in IANA's "Underscored and Globally Scoped DNS Node Names" registry [V]. The draft says application owners SHOULD use the registry [V: section 6.2]. Register both (TXT) under RFC 8552 once the product name is final: the label will sit in customers' zones for years, and "Kin" is a working name.

### 4.3 MX

```
example.com.   3600 IN MX 10 mx1.kin.example.
example.com.   3600 IN MX 10 mx2.kin.example.
```

| Point | Recommendation | Reason |
|-------|----------------|--------|
| Host names | Stable, generic names under `{op}`: `mx1.{op}`, `mx2.{op}`. With regions: `mx1.eu.{op}`, and so on. | The names are in every customer's zone for ever, so they must never encode a machine. Regional names serve data residency, as Fastmail's and Zoho's do [V]. |
| Priorities | Equal: 10 and 10, as mail.md 6.1 specifies. Both hosts run the same filtering, so there is no weaker "backup", and equal preference spreads the load because senders randomise among hosts of equal preference (5321bis section 5.1, via mail.md 6.1 [V]). Use 10 and 20 only when the second site is a standby. | iCloud (10 and 10) and mailbox.org use equal priorities; Zoho, Fastmail, Proton and Migadu use 10 and 20 [V]. Both work; the generator takes priorities from operator config. |
| Self-host | One MX, priority 10, with the same name as the server's HELO name and PTR. | Section 9. |
| Target type | Always a host name with A or AAAA records. Never a CNAME, never an IP address. | RFC 2181 section 10.3: the name in an MX record "must not be an alias" [V]. |
| TTL | 3600. Suggest 300 for the day before and after a migration cut-over. | Fastmail, Microsoft and iCloud all use one hour [V]. |
| Other MX records | In hosted mode there must be none. In split-delivery mode the extra hosts must be declared in Kin first. | Zoho, Proton and Microsoft all warn about leftover MX records [V]. |
| Zone of the MX hosts | DNSSEC-signed, with TLSA records. | Section 4.9. |

### 4.4 SPF

```
example.com.   3600 IN TXT "v=spf1 include:_spf.kin.example ~all"
_spf.kin.example.   IN TXT "v=spf1 ip4:192.0.2.0/24 ip6:2001:db8:25::/48 -all"
```

**Include, redirect, or macros.**

| Form | Lookups it costs the customer | Verdict |
|------|-------------------------------|---------|
| `include:_spf.{op}` where the target is only `ip4:` and `ip6:` terms | 1 | **Recommended.** Composes with the customer's other senders. Google, Microsoft, Zoho, Fastmail and Cloudflare all publish flat targets today [V, live DNS]. |
| `include:` of a target that itself includes others | 2 to 5 | Avoid. Migadu's costs 5, iCloud's at least 4 [V, live DNS]. |
| `redirect=_spf.{op}` | 1 | Only for a domain that sends through nothing else and wants the operator to own the whole policy. `redirect` is ignored when an `all` term is present, and "if no SPF record is found ... the result is a permerror" [V: RFC 7208 section 6.1]. |
| Macro, for example `exists:%{i}._spf.{op}` | 1 | Rejected. Every receiver would query the operator's DNS for every message; results depend on the operator's DNS at delivery time; almost nobody can debug it. |

**Limits that the checker enforces** [V: RFC 7208 section 4.6.4].

- At most 10 terms that cause DNS queries (`include`, `a`, `mx`, `ptr`, `exists`, `redirect`) across the whole evaluation; more is `permerror`.
- At most 2 "void lookups" (answers that are empty or NXDOMAIN); more is `permerror`.
- Each `mx` term may resolve at most 10 address records.
- Exactly one record starting with `v=spf1`; two or more is `permerror` [V: section 4.5].
- Several strings in one TXT record are joined with no space [V: section 3.3].
- Keep the whole apex TXT answer near 450 octets or less [V: section 3.4].

**The qualifier.** `~all`, not `-all`. RFC 9989 section 7.1: a hard fail "could cause a message to be rejected early in the SMTP transaction, before any DMARC processing takes place", so mail that would have passed DMARC on DKIM is lost, and such rejections "will never appear in aggregate DMARC reports" [V]. With DMARC in place `~all` loses nothing.

**Merging with an existing record.** The merge works on the record's parsed terms, never by pasting strings together, and every term keeps its original spelling (section 10.2).

1. No `v=spf1` record: propose `v=spf1 include:_spf.{op} ~all`.
2. One record that already has `include:_spf.{op}`: nothing to do.
3. One record without it: insert `include:_spf.{op}` immediately before the first `all` mechanism or `redirect=` modifier; if there is neither, append it and add `~all`. Keep every other term and its order.
4. Two or more records: propose one record whose terms are the union, in first-seen order, duplicates removed, ending in the least strict `all` found (`?all` before `~all` before `-all`). Domain Connect's merge rule is the same: "soft failure SHOULD be preferred over hard failure" [V: draft-ietf-dconn-domainconnect-04, section 9.4]. Tell the user to delete the old records.
5. After any merge, evaluate the result and count lookups. Over 10: show the cost of each include and ask which sender is no longer used. Do not flatten other providers' includes into IP lists; they change without notice.

Example shown to the user:

```
Found:    v=spf1 include:_spf.google.com include:servers.mcsv.net -all
Replace:  v=spf1 include:_spf.google.com include:servers.mcsv.net include:_spf.kin.example -all
Lookups:  3 of 10
```

A mailbox host does not need a separate bounce subdomain. The envelope sender is the user's own address, so SPF at the apex is already aligned with the From domain.

### 4.5 DKIM

**Delegated mode.**

```
kin-r1._domainkey.example.com.  3600 IN CNAME kin-r1.dkim.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
kin-r2._domainkey.example.com.  3600 IN CNAME kin-r2.dkim.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
kin-e1._domainkey.example.com.  3600 IN CNAME kin-e1.dkim.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
kin-e2._domainkey.example.com.  3600 IN CNAME kin-e2.dkim.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
```

and, in `{hz}`, at any moment something like:

```
kin-r1.dkim.<key>.kin-dns.example.  3600 IN TXT "v=DKIM1; k=rsa; p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A..." "...IDAQAB"
kin-r2.dkim.<key>.kin-dns.example.  (no record: the idle RSA slot)
kin-e1.dkim.<key>.kin-dns.example.  3600 IN TXT "v=DKIM1; k=ed25519; p=11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo="
kin-e2.dkim.<key>.kin-dns.example.  (no record: the idle Ed25519 slot)
```

| Decision | Recommendation | Reason and sources |
|----------|----------------|--------------------|
| CNAME or TXT | CNAME in delegated mode. | Section 3.9, lesson 1. |
| Number of slots | Four, two per algorithm, as mail.md D8 and 5.5 specify [V mail.md]. At rest each algorithm has one active slot and one idle slot; a rotation pre-publishes in the idle slot. The two algorithms rotate independently, and an emergency rotation always finds a free slot. | Fastmail, Proton, SES, Migadu and Purelymail use three; Microsoft and Mailgun two; mailbox.org four, two per algorithm (`MBO0001` to `MBO0004`) [V]. Three slots shared by both algorithms also work, but then the two rotations have to take turns. |
| Selector names | `kin-r1`, `kin-r2`, `kin-e1`, `kin-e2`. The prefix is operator config. | Provider-prefixed so they cannot collide with another sender's selectors. mail.md 5.5 uses the same names [V]. |
| Target names | `kin-r1.dkim.{key}.{hz}` and so on. | `{key}` is the "Intermediary Unique Token" of the draft's section 7, which warns that without it "an attacker could leverage a 'dangling CNAME'" [V]. Every record of a domain sits under `{key}.{hz}`, so removing a domain is one subtree delete. |
| Algorithms | Sign with RSA-2048 (`rsa-sha256`) always, and with Ed25519 (`ed25519-sha256`) as a second signature except for destinations on mail.md's "RSA only" list, which ships with Yahoo's MX suffix. Publish both keys from day one. | RFC 8301: "Signers SHOULD use RSA keys of at least 2048 bits" [V]. RFC 8463: "Signers SHOULD implement and verifiers MUST implement the Ed25519-SHA256 algorithm" [V]. Yahoo: "If a message has multiple DMARC-aligned signatures and they do not all pass, Yahoo does not guarantee that it will pass DMARC" (mail.md 3.2 [V]). Microsoft 365 and Yahoo are reported not to verify Ed25519 and Gmail is disputed (third-party tests, 2026) [V-s], so RSA is what passes DMARC today. Google requires at least 1024 bits and recommends 2048 [V]. |
| RSA 4096 | No. | The record no longer fits a 512-octet UDP answer. |
| Rotation period | 180 days by default (mail.md 5.5's six months), configurable from 30 to 365. | Proton rotates every six months, Mailgun every 120 days by default [V, V-s]; M3AAWG publishes rotation guidance [R]. |
| Extra selector tags | None. No `t=y`, no `t=s`, no `h=`. | `t=s` breaks subdomain senders signing with the parent domain. |
| Future | A third pair, `kin-m1` and `kin-m2`, for ML-DSA-44 keys once DKIM2 is published; added by a new template version. | DKIM2 keeps `<selector>._domainkey` and adds `k=mldsa44` with a 1312-octet key [V: draft-ietf-dkim-dkim2-dns-03, section 4.2]. That is about 1,750 base64 characters in seven TXT strings: only feasible when the operator hosts the record. |

**Key lifecycle.** One state machine per key; a slot holds at most one key that is not `destroyed` (enforced by a unique index, section 11.4).

| State | Meaning | Leaves when |
|-------|---------|-------------|
| `generated` | Key pair exists, private half in the key store. | The public key is written to the slot's record. |
| `published` | Record is in DNS; not yet used. | It has been visible from every `{hz}` name server and from two public resolvers for 48 hours, **and** the customer's CNAME for this slot passed its check within the last 24 hours. |
| `active` | Used for signing. | A successor of the same algorithm becomes `active`. |
| `retiring` | No longer used; record still published so mail in transit verifies. | 14 days have passed. (Retry queues run for about five days; delayed and forwarded mail adds more.) |
| `revoked` | Record replaced by `v=DKIM1; p=` (empty key means revoked, RFC 6376). | 7 days have passed. |
| `destroyed` | Record removed, private key deleted. The slot is free. | End. |

Rules that prevent the classic outages:

- Never make a key `active` in a slot whose customer CNAME is missing or wrong. If a customer published only some of the four CNAMEs, sign with what is verified and show "rotation is blocked".
- An emergency rotation (suspected key compromise) skips the 48-hour wait and shortens `retiring` to zero; the old record becomes `p=` at once.
- In delegated mode the customer's CNAME TTL does not matter to rotation, because the CNAME never changes.

**Selector reuse and the DKIM2 BCP.** `draft-ietf-dkim-dkim2-bcp-01` section 3.5, read today [V]: "New keys SHOULD be published under a new selector rather than by replacing the key material published under an existing selector", and "Selector names SHOULD NOT be reused once retired, to avoid any ambiguity between a message legitimately signed under the old key and one that is being replayed or forged after the key material has changed." Fixed slots satisfy the first sentence (a new key goes into the idle slot, and the old selector keeps verifying) and break the second (a slot is reused 21 days after its key stopped signing). mail.md records this as its risk R6 [V]. Every provider in section 3 that rotates through fixed CNAMEs reuses selector names the same way. Mitigations, in order:

1. **Signatures expire before a name is reused.** Kin signs with `x=` seven days ahead (mail.md 5.5 [V]), and a slot is reused no sooner than 14 + 7 = 21 days after its key stopped signing. Every signature made with the old key has expired by then, so the ambiguity the draft describes can only arise at a verifier that ignores `x=`, which RFC 6376 permits: signatures "MAY be considered invalid" after `x=` [V `rfc6376.txt:1332-1333`].
2. **Inline mode with a DNS API token uses dated selectors** (`kin-r-20261122`), a new name for every key, so nothing is ever reused. mail.md 5.5: "Self-hosters with a DNS API can use dated TXT selectors instead" [V].
3. **An opt-in selector zone** for hosted operators who run their own authoritative servers. The customer publishes two NS records for `kin._domainkey.{domain}`, and selectors become `20261122r.kin`, `20261122e.kin` ("Periods are allowed in selectors and are component separators", RFC 6376 section 3.1 [V]). That gives unlimited fresh selectors without capturing other senders' selectors such as `google._domainkey`, which is what sinks the whole-`_domainkey` delegation below. The costs: the operator serves one small zone per customer domain (with `hickory-server` or Knot; managed DNS providers charge per zone), and some DNS control panels may refuse NS records on an underscore name [R]. Revisit it as the default when the DKIM2 BCP is published.

**Inline mode.** The same four selector names hold TXT records with the keys themselves, or dated selectors when an API token is available. With a token the lifecycle above runs unchanged. Without one, Kin still generates the successor on schedule, shows "publish this record" as a task, waits for the check to pass, and only then activates it. Postmark's API models the same thing with `DKIMPendingHost`, `DKIMRevokedHost` and `SafeToRemoveRevokedKeyFromDNS` [V]. A manually managed domain defaults to a 365-day period.

**Rejected alternative: delegate all of `_domainkey.{domain}`** to the operator with NS records or a DNAME. One record would cover every selector for ever, but it would also capture the selectors of the customer's other senders (`google._domainkey`, `k1._domainkey`, and so on), and DNAME is not offered by most managed DNS hosts [R].

### 4.6 DMARC

**Stages.**

| Stage | Record value | Stay at least | Move on when |
|-------|--------------|---------------|--------------|
| 0 Monitor | `v=DMARC1; p=none; rua=mailto:dmarc-reports@example.com` | 30 days | Reports cover at least 14 days and at least 98% of the domain's own mail volume is aligned by DKIM or SPF; every legitimate source seen is aligned. |
| 1 Test | `v=DMARC1; p=quarantine; t=y; np=reject; rua=...` | 14 days | No new unaligned legitimate source. |
| 2 Enforce (resting state) | `v=DMARC1; p=quarantine; np=reject; rua=...` | | |
| 3 Reject (opt-in) | `v=DMARC1; p=reject; np=reject; rua=...` | | Only on the admin's request, behind a warning. |

Why these choices [V for every RFC statement]:

- **Start at none.** RFC 9989 section 5.1.4: "Domain Owners usually start with `p=none`". Section 7.4 asks for "at least a month" before quarantine.
- **`t=y` instead of `pct`.** `pct` is removed; `t=y` means the owner "is currently testing" and expects "one level below the specified policy" (RFC 9989 section 4.7, appendix A.6). A receiver still on RFC 7489 ignores `t` and quarantines in stage 1; that is acceptable because stage 0's exit test has already been met. mail.md 6.1 draws the opposite conclusion from the same fact; section 1.1 records the difference.
- **Rest at quarantine.** Section 7.4: "domains that host users who might post messages to mailing lists SHOULD NOT publish ... p=reject". A mailbox host's users are exactly those users. Proton recommends quarantine too [V].
- **`np=reject` early.** It applies only to subdomains that do not exist (NXDOMAIN), so it cannot hurt real mail, and it shuts the easiest spoofing route. Old receivers ignore the unknown tag.
- **No `ruf`.** Failure reports carry message content and few receivers send them. RFC 9989 section 11.6 calls their addresses "more attractive targets".
- **No `pct`, `rf`, `ri`.** Removed (appendix C.5.2). The checker flags them in records it finds.
- **Relaxed alignment** (the default) so that subdomains and the parent can share a signing domain.
- **Reject requires DKIM.** Section 7.4: domains at `p=reject` "MUST NOT rely solely on SPF ... and MUST apply valid DKIM signatures". Kin always signs, so the UI gate for stage 3 is "all four DKIM CNAMEs verified".

**Where reports go.**

| Situation | `rua` | Extra record needed |
|-----------|-------|---------------------|
| MX points at the service | `mailto:dmarc-reports@{domain}`, a reserved system address that feeds the report parser | None: the address is inside the domain. |
| MX is elsewhere (send-only, or before cut-over) | `mailto:{key}@rua.{op}` | `{domain}._report._dmarc.rua.{op}. TXT "v=DMARC1"` in the operator's zone, created per verified domain [V: RFC 9990 section 4]. |

Do not publish the wildcard `*._report._dmarc.rua.{op}`. It works (Red Sift's `inbox.ondmarc.com` answers `v=DMARC1;` for any domain [V, live DNS]) but it lets anyone aim reports for their own spam domains at the operator. RFC 9990 names that flood as the reason the check exists [V].

**Managed DMARC (delegated mode).**

```
_dmarc.example.com.          3600 IN CNAME dmarc.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
dmarc.<key>.kin-dns.example.  300 IN TXT   "v=DMARC1; p=none; rua=mailto:dmarc-reports@example.com"
```

The stage buttons in the admin console change the TXT in `{hz}`. Purelymail and the hosted-DMARC vendors already delegate `_dmarc` by CNAME [V: Purelymail; EasyDMARC's Domain Connect template]. Purelymail's version pins every customer to `p=reject`; this one is per domain and staged. A customer who prefers to own the record publishes a TXT instead and the checker accepts either. If the customer leaves and forgets the CNAME, the target disappears and the domain simply has no DMARC policy, which fails open.

A subdomain used for mail inherits the parent's record through the tree walk; publish a record at a subdomain only for a different policy.

### 4.7 MTA-STS

```
_mta-sts.example.com.  3600 IN CNAME sts-id.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
mta-sts.example.com.   3600 IN CNAME sts-web.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.

sts-id.<key>.kin-dns.example.    300 IN TXT   "v=STSv1; id=20261122T101500Z"
sts-web.<key>.kin-dns.example.   300 IN CNAME sts.eu.kin.example.
sts.eu.kin.example.              300 IN A     192.0.2.80
sts.eu.kin.example.             3600 IN CAA   0 issue "letsencrypt.org"
```

Policy served at `https://mta-sts.example.com/.well-known/mta-sts.txt`:

```
version: STSv1
mode: testing
mx: mx1.kin.example
mx: mx2.kin.example
max_age: 86400
```

What RFC 8461 requires, and so what the service must do [V for each]:

| Requirement | Section |
|-------------|---------|
| "the Policy Domain must point the `_mta-sts` record, via CNAME, to the `_mta-sts` record maintained by the provider" and point the policy host at the provider. | 8.2 |
| The policy endpoint "must still present a certificate valid for the Policy Host (`mta-sts.user.example`), and not for that host at the provider's domain". So one certificate per customer domain. | 8.2, 3.3 |
| HTTP 200 only; "HTTP 3xx redirects MUST NOT be followed"; media type `text/plain`; a suggested size cap of 64 kilobytes and a one-minute timeout. | 3.3, 3.2 |
| `id` is 1 to 32 letters and digits. `max_age` is at most 31557600. The TXT must begin `v=STSv1`, case-sensitive; if the number of such records is not one, there is no policy. | 3.1, 3.2 |
| `mx:` patterns are exact names or `*.suffix`, matching one left-most label only; internationalised names use A-labels. | 3.2, 4.1 |
| To change a policy, update the HTTPS body first, then the TXT `id`. | 8.1 |
| To stop: publish `mode: none` with a small `max_age`, bump the `id`, and keep serving until every earlier policy has expired. | 8.3 |

**Rollout.**

| Step | Mode | `max_age` | Condition to advance |
|------|------|-----------|----------------------|
| 1 | `testing` | 86400 | 14 days with TLS-RPT reports and no failure that is the service's fault. |
| 2 | `enforce` | 604800 | 30 days. |
| 3 | `enforce` | 1209600 | Resting state. RFC 8461 expects "weeks or greater". |

**Preconditions the generator checks before offering MTA-STS.** Every MX record of the domain is one of the operator's hosts, or the admin has listed the extra hosts; every MX host presents a certificate that is publicly trusted and matches its name. If a customer runs a third-party filter in front of the service, the policy must list the filter's hosts and the service cannot vouch for their certificates.

**The migration trap.** A domain that arrives with an MTA-STS policy from its previous provider in `enforce` mode will have senders refuse delivery to the new MX hosts until the cached policy expires. The pre-flight check (section 4.15) looks for an existing policy and, if one exists, the cut-over plan starts with "add the new MX hosts to the old policy, or set it to `testing`, then wait out its `max_age`".

**Leaving.** When a domain is removed, the service serves `mode: none` with `max_age: 86400` for as long as the longest `max_age` it previously served, then deletes the `{hz}` records.

The `CAA` record at the final CNAME target matters: CAA lookups follow aliases [V: RFC 8659 section 3; Let's Encrypt CAA page], so the CA sees the operator's CAA set for `mta-sts.{domain}` and stops there. A restrictive CAA record at the customer's apex therefore cannot block issuance. Section 10.3 adds `accounturi` and `validationmethods` (RFC 8657) to this set, so that only the operator's ACME account can obtain certificates for names that point here. In inline mode `mta-sts.{domain}` has no CNAME, so the customer's own CAA applies and `host.caa` checks it (section 9.3).

### 4.8 TLS-RPT

```
_smtp._tls.example.com.        3600 IN CNAME tlsrpt.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
tlsrpt.<key>.kin-dns.example.  3600 IN TXT   "v=TLSRPTv1; rua=https://tlsrpt.kin.example/v1/f3k7q2m4xzp5t6w2r7n4v5c3ya"
```

- RFC 8460 section 3: the record is at `_smtp._tls`; `rua` may be `mailto:` or `https:`; exactly one record starting `v=TLSRPTv1` [V].
- Use `https:`. A report about failing to deliver to the domain should not itself be mailed to the domain. Proton uses an HTTPS endpoint too [V, live DNS].
- There is no external-destination check for TLS-RPT, so the endpoint must authenticate nothing and trust nothing: accept only well-formed reports whose `policy-domain` is a verified domain, rate-limit per source, cap the body size.
- Inline mode: the same TXT at `_smtp._tls.{domain}`.

### 4.9 DANE

```
_25._tcp.mx1.kin.example.  3600 IN TLSA 3 1 1 <SHA-256 of the current public key>
_25._tcp.mx1.kin.example.  3600 IN TLSA 3 1 1 <SHA-256 of the next public key>
```

- TLSA records live at the **MX host's** name, in the operator's zone. Customers publish nothing.
- "DANE TLS can authenticate message delivery to the intended next-hop domain only when the MX records are obtained securely via a DNSSEC-validated lookup" [V: RFC 7672 section 2.2.1]. So DANE protects a customer domain only if **the customer's own zone is DNSSEC-signed** and the operator's MX zone is signed. The RFC notes that senders MAY still use the provider's TLSA records for unsigned customer zones, without protection against MX tampering.
- Usage `3 1 1` is what Microsoft recommends and what Proton and mailbox.org publish [V]. Usages 0 and 1 are treated as unusable for SMTP [V: Microsoft's DANE page, citing the RFC].
- Keep the server key stable across certificate renewals and publish the next key in advance; with 45-day certificates anything else means a TLSA change every month. Do not pin a Let's Encrypt intermediate with `2 1 1`; intermediates change [R].
- The setup check reports DANE per domain as one of: *active* (customer zone signed, TLSA present and matching), *available* (TLSA present, customer zone unsigned: "turn on DNSSEC at your DNS host to use it"), or *off*. It is never a failure.

### 4.10 Client autodiscovery

| Mechanism | Record in the customer's zone | Per-customer certificate? | Recommendation |
|-----------|-------------------------------|---------------------------|----------------|
| JMAP (RFC 8620 section 2.2) | `_jmap._tcp.{domain}. SRV 0 1 443 jmap.{op}.` The session is then `https://jmap.{op}/.well-known/jmap` [V]. | No | **Recommended record.** Fastmail publishes exactly this [V]. |
| Mail Autoconfig (draft-ietf-mailmaint-autoconfig-07) | None needed. If the domain itself has no config, the client takes the highest-priority MX host, derives its domain, and fetches `https://autoconfig.{that domain}/.well-known/client-autoconfig.xml` (steps 3.1 and 3.2; section 6.2 is "Configuration location for domain hosters") [V]. | No | **Serve `https://autoconfig.{op}/.well-known/client-autoconfig.xml`** with a `jmap` server entry first, then IMAP and SMTP if the gateway exists. The format has `<incomingServer type="jmap">`, CalDAV and CardDAV entries [V]. Return one static answer for every address; the draft warns against revealing which addresses exist [V: section 4.1.2]. |
| Mail Autoconfig at the customer's name | `autoconfig.{domain}. CNAME autoconfig.{key}.{hz}.` | Yes (URL 1.1 is HTTPS and required) | Optional. Only for clients that do not do the MX step. |
| PACC, `draft-ietf-mailmaint-pacc-04` (Standards Track, 5 October 2026) | `ua-auto-config.{domain}. CNAME pacc-web.{key}.{hz}.` and `_ua-auto-config.{domain}. CNAME pacc.{key}.{hz}.`; in `{hz}`, `pacc.{key}.{hz}. TXT "v=UAAC1; a=sha256; d=<base64 SHA-256 of the JSON>"` [V: draft sections 5.2.2.2 and 5.2.2.4] | Yes, served over TLS 1.3 [V: draft section 7.4] | Optional now; recommended once clients ship it. Stalwart implements it (jmap.md 4.4 [V]). Both names must be delegated together: "Delegating only one of the two names leaves the document and its digest under the control of different parties" [V]. The JSON document lists `jmap` first. |
| SRV for submission and IMAP (RFC 6186, RFC 8314) | `_submissions._tcp` `0 1 465 smtp.{op}.`; `_imaps._tcp` `0 1 993 imap.{op}.`; and `0 0 0 .` at `_submission._tcp`, `_imap._tcp`, `_pop3._tcp`, `_pop3s._tcp` to say "not offered" [V: RFC 6186 examples; Fastmail]. | No | Optional; only if the IMAP and submission gateway is enabled. RFC 8314 section 5.1 tells clients to confirm with the user when the SRV target is in another domain and the answer is not DNSSEC-signed [V]. |
| Microsoft Autodiscover | `_autodiscover._tcp.{domain}. SRV 0 1 443 autodiscover.{op}.` (Fastmail and Migadu publish this [V]) or a CNAME at `autodiscover.{domain}`. | SRV form: no | Optional and low priority; only for classic Outlook against the IMAP gateway [R]. |
| Apple devices | None. A signed `.mobileconfig` profile downloaded from the web client [R]. | No | Later. |

### 4.11 BIMI

Optional, version 2. The draft (revision 15, not an RFC) puts a TXT at `default._bimi.{domain}`: `v=BIMI1; l=<https URL of an SVG>; a=<https URL of a mark certificate>` and adds `lps=` and `avp=` tags [V]. Receivers must skip BIMI when the DMARC policy is `p=none`, when `sp=none`, or when `p=quarantine` carries a `pct` below 100 [V: section 7.1]. So BIMI can only be offered from stage 2 of section 4.6. In delegated mode it would be `default._bimi.{domain} CNAME bimi.{key}.{hz}` with the service hosting the files, which is what EasyDMARC's template does [V]. Gmail and Apple also require a paid mark certificate [R].

### 4.12 CalDAV and CardDAV, if a DAV gateway is added

```
_caldavs._tcp.example.com.   3600 IN SRV 0 1 443 dav.kin.example.
_caldavs._tcp.example.com.   3600 IN TXT "path=/dav/cal"
_carddavs._tcp.example.com.  3600 IN SRV 0 1 443 dav.kin.example.
_carddavs._tcp.example.com.  3600 IN TXT "path=/dav/card"
_caldav._tcp.example.com.    3600 IN SRV 0 0 0 .
_carddav._tcp.example.com.   3600 IN SRV 0 0 0 .
```

RFC 6764 defines the four service labels, the `path=` TXT key and the `/.well-known/caldav` and `/.well-known/carddav` fallbacks [V]. `dav.{op}` must answer those well-known paths with a redirect.

### 4.13 Subdomains, wildcards, catch-all, parked domains

| Topic | Recommendation |
|-------|----------------|
| A subdomain as a mail domain (`team.example.com`) | Add it as its own domain. If the parent is verified for the same tenant and there is no zone cut, it needs only two records: MX at `team` and an SPF TXT at `team`. It signs with `d=example.com` and inherits the parent's DMARC. Fastmail likewise treats a subdomain as its own domain [V]. |
| Subdomain addressing (`anything@user.example.com`) | Optional feature. Needs `*.example.com. MX` records. A wildcard does not apply to a name that has any record of its own: Fastmail warns "An A record hides the wildcard subdomain MX record" [V]. The checker lists existing names that the wildcard will not cover. |
| Wildcards found in the customer's zone | Detected by querying a random label. Any expected-absent check (for example "no stray `_dmarc` record") must not be fooled by a wildcard answer. Section 5.3. |
| Catch-all | A mailbox routing feature, not a DNS record. It fits the owner's idea that a message's default folder is the address it arrived at. It must be off by default: it accepts dictionary spam and hides typos. |
| A domain that sends and receives no mail (parked) | Offer a "no-mail" record set: `MX 0 .` (RFC 7505: "A domain that advertises a null MX MUST NOT advertise any other MX RR" [V]); `TXT "v=spf1 -all"` (the RFC suggests this for domains that send no mail [V]); `_dmarc TXT "v=DMARC1; p=reject; np=reject"`. Do not use null MX on a domain that appears in a From or envelope address; receivers may reject its mail [V: RFC 7505 section 4.2]. |

### 4.14 The complete record set

Tiers: **required** to turn the domain green; **recommended**, shown as a second group; **optional**, collapsed. The capability column says what the record unlocks (section 11.3).

| # | Tier | Unlocks | Host | Type | Value (delegated mode) | Purpose |
|---|------|---------|------|------|------------------------|---------|
| 1 | Required | Everything | `_kin-challenge` | TXT | `token={token} expiry=never` | Ownership (or `_kith` TXT `did={did};hub=https://hub.{op}` with the `kith` method) |
| 2 | Required | `receive` | `@` | MX | `10 mx1.{op}.` | Inbound |
| 3 | Required | `receive` | `@` | MX | `10 mx2.{op}.` | Inbound |
| 4 | Required | `send` | `@` | TXT | `v=spf1 include:_spf.{op} ~all` (merged) | SPF |
| 5 | Required | `send` | `kin-r1._domainkey` | CNAME | `kin-r1.dkim.{key}.{hz}.` | DKIM, RSA |
| 6 | Required | `send` | `kin-r2._domainkey` | CNAME | `kin-r2.dkim.{key}.{hz}.` | DKIM, RSA |
| 7 | Required | `send` | `kin-e1._domainkey` | CNAME | `kin-e1.dkim.{key}.{hz}.` | DKIM, Ed25519 |
| 8 | Required | `send` | `kin-e2._domainkey` | CNAME | `kin-e2.dkim.{key}.{hz}.` | DKIM, Ed25519 |
| 9 | Required | `send` | `_dmarc` | CNAME | `dmarc.{key}.{hz}.` (or the customer's own TXT) | DMARC, managed |
| 10 | Recommended | `hardened` | `_mta-sts` | CNAME | `sts-id.{key}.{hz}.` | MTA-STS id |
| 11 | Recommended | `hardened` | `mta-sts` | CNAME | `sts-web.{key}.{hz}.` | MTA-STS policy host |
| 12 | Recommended | `hardened` | `_smtp._tls` | CNAME | `tlsrpt.{key}.{hz}.` | TLS reports |
| 13 | Recommended | discovery | `_jmap._tcp` | SRV | `0 1 443 jmap.{op}.` | JMAP discovery |
| 14 to 19 | Optional | discovery | `_submissions._tcp`, `_imaps._tcp`, and the four "not offered" names | SRV | section 4.10 | Legacy clients |
| 20 | Optional | discovery | `autoconfig` | CNAME | `autoconfig.{key}.{hz}.` | Autoconfig at the customer's name |
| 21 | Optional | discovery | `ua-auto-config` | CNAME | `pacc-web.{key}.{hz}.` | PACC document host |
| 22 | Optional | discovery | `_ua-auto-config` | CNAME | `pacc.{key}.{hz}.` | PACC digest |
| 23 | Optional | branding | `mail` | CNAME | `web.{key}.{hz}.` | Branded web client host (needs an on-demand certificate) |
| 24 to 29 | Optional | DAV | DAV names | SRV, TXT | section 4.12 | DAV gateway |
| 30 | Optional | `hardened` | `default._bimi` | CNAME | `bimi.{key}.{hz}.` | BIMI |

In **inline mode** row 4 on a single box is `v=spf1 mx ~all` (plus the relay's include in `relay` mode, or the egress node's address), as cloud.md 5.9 writes it [V cloud.md]; rows 5 to 8 are TXT records holding keys (or dated selectors), row 9 is `TXT "v=DMARC1; p=none; rua=mailto:dmarc-reports@{domain}"`, row 10 is `TXT "v=STSv1; id=..."`, row 11 is an A, AAAA or CNAME record to the server, row 12 is `TXT "v=TLSRPTv1; rua=https://{server}/tlsrpt/v1"`, and row 22 is the `v=UAAC1` TXT itself.

Thirteen records for a fully set-up domain is in line with the survey (Fastmail's manual page lists more than twenty [V]). It is the reason section 6 matters.

### 4.15 A domain that already has mail somewhere else

**Pre-flight snapshot**, taken when the domain is added and shown as "what we found":

- MX hosts, mapped to a known provider where possible (`*.google.com`, `*.mail.protection.outlook.com`, `*.zoho.*`, `*.messagingengine.com`, `*.protonmail.ch`, and so on).
- The SPF record with each include's lookup cost.
- DKIM selectors, by probing a list of well-known names (`google`, `selector1`, `selector2`, `k1`, `s1`, `s2`, `fm1` to `fm3`, `protonmail` to `protonmail3`, `zoho`, `default`, `mail`, `dkim`). DNS cannot list selectors, so this is best effort.
- DMARC record and stage. Any MTA-STS policy (fetched and parsed), TLS-RPT, BIMI.
- TTLs of the MX and SPF records.

**Plan shown to the admin.**

| Step | What changes | Mail impact |
|------|--------------|-------------|
| 1 | Publish the ownership record. | None. |
| 2 | Create mailboxes and aliases. Ask for the list of addresses in use now, as iCloud does [V]. | None. |
| 3 | Add the DKIM CNAMEs and merge the SPF include. | None; both providers can now send. |
| 4 | Optional pilot: the old system forwards chosen users' mail to a routing address `user@{key}.in.{op}`. | Pilot users only. |
| 5 | If an MTA-STS policy exists: add the new MX hosts to it or set it to `testing`; wait out its `max_age`. | None. |
| 6 | Lower the MX TTL to 300 a day ahead. The checker confirms the lower TTL is being served. | None. |
| 7 | Replace the MX records. | New mail arrives at the service. Senders with a cached MX keep using the old host for up to the old TTL. |
| 8 | For 72 hours keep the old mailboxes forwarding or being fetched. | |
| 9 | Clean up: remove the old provider's SPF include and, a week later, its DKIM selectors; start the DMARC and MTA-STS stages; restore the MX TTL. | |

**Split delivery**, as a per-domain setting `delivery_mode`:

| Mode | Meaning |
|------|---------|
| `hosted` | The service is the only MX. Unknown recipients are rejected during SMTP (or go to a catch-all). |
| `split` | The service is MX. Recipients it does not know are relayed to a configured host. This is Google's "split delivery" and Purelymail's "Relay" [V]. |
| `external` | MX is elsewhere; the service only sends, or receives through forwarding to the routing address. Purelymail's "External Server" [V]. The MX check becomes informational, DMARC reports use the external address, MTA-STS is not offered. |

---

## 5. The verification engine

### 5.1 Three views of DNS, one verdict

| View | How | What it decides |
|------|-----|-----------------|
| **Authoritative** | Find the zone's name servers; ask each one directly, recursion off. | The verdict for every record: present, wrong, missing, or still spreading across the name servers. |
| **Public** | Ask two public validating resolvers (for example Cloudflare and Quad9) over DNS-over-TLS. | Whether the rest of the internet can see it yet, and for how much longer a stale answer will be cached. |
| **Validating** | Resolve through a local validating resolver. | The zone's DNSSEC status: secure, insecure, or bogus. |

Why not public resolvers only (the strongest alternative): they answer from cache. A resolver that was asked for `_kin-challenge.example.com` before the record existed may keep saying "no such record" for the zone's negative-caching time, which is "the minimum of the SOA.MINIMUM field and SOA's TTL" [V: RFC 2308 section 5]. The user fixes the record, presses Verify, and is told it is still missing. The IETF draft says the same: verifiers "MAY ... just directly query authoritative name servers to avoid caching" [V: draft-ietf-dnsop-domain-verification-techniques-13, section 6.4]. Public resolvers also cannot show that one of four name servers is out of date.

Why not authoritative only: it cannot tell the user that receivers will not see the change for another 40 minutes, it does not notice a broken DNSSEC chain (authoritative servers answer happily while every validating resolver returns SERVFAIL), and for the delegated records it does not prove that the operator's own `{hz}` zone resolves.

### 5.2 Algorithm

1. **Normalise the name.** Lower-case; strip a trailing dot; convert to A-labels with UTS-46 processing (`idna` crate); refuse empty labels, labels over 63 octets, names over 253; check the Public Suffix List.
2. **Find the enclosing zone** of each name to be checked by asking for its SOA; the owner of the SOA in the answer or authority section is the zone apex. Usually every record is in the customer's main zone, but `_domainkey.example.com` or `mail.example.com` may be a separately delegated zone.
3. **List the name servers twice**: from the parent (the delegation) and from the zone itself (the apex NS set). Record any difference.
4. **Resolve the name-server names** to addresses. Drop every address in a private, loopback, link-local, carrier-NAT, documentation, multicast or reserved range (section 5.4). Keep at most one IPv4 and one IPv6 address per name-server name and at most 13 names.
5. **Query each address** for each record: UDP with EDNS0, payload size 1232, DO bit set, RD clear. If the answer has TC set, retry over TCP ("Authoritative server implementations MUST support TCP" [V: RFC 7766 section 5]). Timeout 3 seconds, one retry. Never send ANY queries; servers may answer them with a subset or a synthesised HINFO record [V: RFC 8482 section 4].
6. **Classify each answer**: `match`, `mismatch`, `nodata`, `nxdomain`, `cname` (with its target), `servfail`, `refused`, `not_authoritative` (AA clear: a lame server), `timeout`.
7. **Combine**:

   | Across the name servers | Result |
   |-------------------------|--------|
   | All `match` | `pass` |
   | At least one `match`, the rest `nodata`, `nxdomain` or an older value | `pending` ("visible on 3 of 4 name servers") |
   | None `match`, at least one definite answer | `fail`, with the most specific diagnosis |
   | Only errors and timeouts | `error`. An `error` never counts as a failure for state changes. |

8. **CNAME handling.** For a delegated record the expected answer from the customer's servers *is* a CNAME; compare its target with the expected name after normalising both. Separately, follow the whole chain through the public view to confirm it ends at the expected TXT. For a chain the service does not own, follow at most 8 hops, applying the address filter at each.
9. **Public view.** Ask both public resolvers for the same records. If the authoritative verdict is `pass` and a public resolver still returns the old data, report "correct; public resolvers will catch up within N minutes", where N is the TTL left on the cached answer (the resolver returns the remaining TTL) or the zone's negative-caching time.
10. **DNSSEC.** Resolve the apex SOA through the validating view. `secure`: a chain of signatures from the root. `insecure`: provably no DS at some point above. `bogus`: validation failed. A bogus zone fails the whole domain (rubric `zone.dnssec`).
11. **Wildcard probe.** Query a random label, `kinprobe-<16 hex>.{domain}`, for TXT, CNAME and MX. Any answer means a wildcard. In a signed zone a wildcard answer also shows itself: "If the number of labels in an RRset's owner name is greater than the Labels field of the covering RRSIG RR, then the RRset ... [was] created as a result of wildcard expansion" [V: RFC 4035 section 5.3.4].
12. **Store** every per-server answer with its time. The stored evidence is what support and dispute handling will need.

### 5.3 Pitfalls and what the engine does about each

| Pitfall | What goes wrong | Handling |
|---------|-----------------|----------|
| Propagation | A DNS host's own name servers update at different times. | Step 7's `pending` state with a per-server count. |
| TTL | The old record is cached by the world for its TTL. | Report the TTL and the wait. Warn before a migration if the MX TTL exceeds an hour. |
| Negative caching | "No such record" is cached too. | Authoritative queries are immune; the public-view message quotes the zone's negative-caching time. |
| CNAME chains | A CNAME to a CNAME to a TXT; loops; a CNAME to a name that does not exist. | Hop limit 8; loop detection; "points to a name that does not exist" as its own diagnosis. |
| Apex flattening and proxying | Cloudflare returns addresses instead of the CNAME for a proxied or flattened record, and a TXT query at a proxied CNAME does not return the target's TXT [V-s: Cloudflare DNS docs]. | If the name servers are Cloudflare's and the expected CNAME is absent but A records in Cloudflare's ranges are present, say exactly that (rubric `dkim.{slot}.proxied`). Purelymail's docs carry the same warning [V]. |
| Wildcards | `*.example.com` answers for `_dmarc`, `_mta-sts`, `autoconfig` and everything else. Seen today: `_domainconnect.wix.com` returns a wildcard CNAME chain. | Step 11. A record that equals the wildcard probe's answer is treated as absent. Parsers must reject content that is not the expected format. |
| TXT strings | One TXT record is one or more strings of at most 255 octets. Users split in the wrong place, add spaces, or lose the second half. | Join the strings with no separator before parsing, as SPF, DKIM, MTA-STS and TLS-RPT all require [V]. Compare lengths to catch truncation. |
| Duplicate SPF | Two `v=spf1` records are a `permerror`. | Rubric `spf.single`, with a merged record. The checker counts the records itself: `mail-auth`'s default `parse_records` returns the first record that parses (section 10.2). |
| Stray quotes and invisible characters | The value arrives as `"\"v=spf1 ...\""`, or with typographic quotes, or a zero-width space from a web page. | Detect and name the problem; never silently accept. |
| Case | DNS names are case-insensitive; `v=DMARC1`, `v=STSv1` and `v=TLSRPTv1` are case-sensitive [V: RFC 9989 section 4.8, RFC 8461 section 3.1, RFC 8460 section 3]. Base64 key data is case-sensitive. | Compare names case-insensitively, values exactly, and say "must be in capitals" when that is the fault. |
| Trailing dots and appended domains | The panel treats `mx1.kin.example` as relative and publishes `mx1.kin.example.example.com`; or the user types `_kin-challenge.example.com` as the host and gets `_kin-challenge.example.com.example.com`. | When a check fails, also query the doubled name and the doubled target. If found, the message names the exact mistake. |
| Internationalised names | The user types `bücher.example`; DNS holds `xn--bcher-kva.example`. Fastmail makes users convert by hand [V]. | Accept either form, store the A-label, show both. MTA-STS `mx:` lines use A-labels [V]. Warn on mixed scripts. |
| DNSSEC | A stale DS record at the registrar makes the zone bogus; authoritative servers still answer. | The validating view. Also compare the parent's DS set with the child's DNSKEY set to say which is wrong. |
| The AD bit | A resolver's "authenticated data" flag is only trustworthy over a channel an attacker cannot rewrite. | Validate locally; use the public resolvers' AD bit only over TLS. The draft: providers "MUST use a trusted DNSSEC validating resolver" [V: section 9.7]. |
| Split horizon | The zone gives different answers to different networks. | Cannot be detected from one place. Authoritative plus two public views narrows it; the message for a disagreement says "your DNS gives different answers to different networks". |
| Wrong DNS host | The domain's name servers are at one company and the user adds records at another (usually the registrar). Zoho documents this [V]. | When nothing is found, the message names the DNS host derived from the NS records: "add the records at X, not at your registrar". |
| Large answers | An apex TXT set over 512 octets needs EDNS or TCP. | Measure the answer size; rubric `spf.size`. |
| Lame or dead name servers | One NS in the set does not serve the zone. | `zone.delegation` warns; the dead server is left out of the verdict. |

### 5.4 Safety of a service that looks up names users supply

A domain checker sends DNS queries, and a few HTTP and SMTP requests, to places chosen by whoever types a name. The controls:

| Risk | Control |
|------|---------|
| Name-server records that point at internal addresses (`10.0.0.53`, `127.0.0.1`, `169.254.169.254`) | Filter every address before sending anything. hickory's recursor ships such a list, `RECOMMENDED_SERVER_FILTERS`, 22 networks covering loopback, RFC 1918, carrier NAT, link-local, test networks, class E and the IPv6 equivalents, applied through `RecursorOptions::deny_server` [V: hickory-dns v0.26.3, `crates/resolver/src/recursor/mod.rs:853`]. `ResolverOpts::deny_answers` filters addresses in answers [V]. Use the same list for the direct queries, extended with the networks section 10.6 found missing (IPv4 multicast, `198.18.0.0/15`, IPv4-mapped IPv6, NAT64, 6to4, Teredo, the operator's own ranges). |
| Being used to flood someone's name server | Per-destination-address rate limit (10 queries per second), per-domain check budget (about 60 queries), global concurrency cap. |
| Manual "Verify" hammering | One full check per domain per 10 seconds; 30 per tenant per hour from the button; identical concurrent checks share one run. |
| Slow or huge answers; referral bombs; DNSSEC work bombs | Timeouts; a 64 KB cap on TCP answers; hop and depth limits; a per-check CPU budget for validation. hickory 0.26.2 fixed a batch of such issues; stay on 0.26.3 or later [V]. |
| HTTP fetches (the MTA-STS policy of a domain being migrated, a BIMI logo, an autoconfig file) | This is true server-side request forgery territory. Resolve first, filter the addresses, connect to the vetted address, port 443 only, no redirects, 64 KB cap, 10-second timeout, no cookies, no client certificates. RFC 8461 already forbids following redirects for the policy [V]. |
| SMTP probes to the current MX hosts of a domain being migrated | Public addresses only, port 25 only, read the banner and STARTTLS, send QUIT. Never send mail. |
| Hostile content in TXT records | TXT data is untrusted text. Length-limit it, escape it everywhere it is shown, never interpret it beyond the expected grammar. |
| Finding out who is a customer | The add-domain call gives no hint that a domain is already held (section 4.2). The public "doctor" endpoint, if there is one, returns only what public DNS already says. |
| Log and metric cardinality | Do not label metrics with customer domains. |

### 5.5 DNS over HTTPS and DNS over TLS

- For the **public view**, use DNS-over-TLS to the public resolvers. It authenticates the resolver, so its AD bit means something, and it hides customers' domain names from the network path. `hickory-resolver` has `ResolverConfig::tls(&CLOUDFLARE)`, `::https(...)` and the `QUAD9` and `GOOGLE` server groups [V: `crates/resolver/src/config.rs`].
- For the **authoritative view**, plain UDP and TCP are the only universal option; encrypted transport to authoritative servers (RFC 9539) is opportunistic and rare.
- `mail-auth` can run entirely over DNS-over-HTTPS (`dns-doh` feature), which is what makes it usable from the WASM client [V]. A browser-side "quick check" in the web client could use that for instant feedback, with the server's verdict remaining the one that counts.
- Block-list lookups must **not** go through public resolvers (section 7.5).

### 5.6 The rubric

Result values: `pass`, `info` (nothing to do), `warn` (works, should be improved), `fail` (broken), `pending` (correct on some name servers, not all), `error` (could not be checked; retried), `skipped`.

In the messages, `{…}` are filled in. Every failing result also carries a machine-readable `fix`: `{action: add / replace / delete / merge, host, type, value, ttl}` so the UI can render a copy button, a Domain Connect link, or an API call.

#### A. The name and its zone

| ID | Pass | Warn | Fail | Message and fix |
|----|------|------|------|-----------------|
| `name.syntax` | Valid host name | | Not a domain name | "'{input}' is not a domain name we can use. Enter the domain only, for example example.com, with no http:// and no path." |
| `name.idn` | ASCII, or valid IDNA | Mixed scripts | Invalid IDNA | Info: "In DNS this name is written {alabel}. Some DNS control panels need that form." Fail: "'{input}' uses characters domain names do not allow ({reason})." |
| `name.public_suffix` | Not a suffix | Private-section suffix | ICANN-section suffix | "'{name}' is a public suffix that many people register names under. Add the name you registered, for example {example}." |
| `name.special_use` | Ordinary name | | `.test`, `.local`, `.invalid`, and so on | "'{name}' is reserved for testing and cannot receive mail from the internet." |
| `zone.exists` | Delegated | | NXDOMAIN from the parent | "'{domain}' does not exist in DNS. Check the spelling. If you registered it in the last few minutes, wait and try again." |
| `zone.delegation` | Every name server answers with authority | Some do not | None do | Warn: "{n} of {m} name servers did not answer for {domain} ({list}). Records may appear missing from some places." Fail: "None of the name servers for {domain} answered. Nothing can be checked, and mail to this domain fails, until your DNS host fixes this." |
| `zone.ns_match` | Parent and zone agree | They differ | | "Your registrar lists these name servers: {parent}. The zone itself lists: {child}. They should match. Ask your DNS host which set is right." |
| `zone.in_sync` | Same SOA serial everywhere | Different after 10 minutes | | "Your name servers are not in step yet ({a}: {serial_a}; {b}: {serial_b}). This usually clears within minutes." |
| `zone.dnssec` | Secure | | Bogus | Insecure is `info`: "DNSSEC is off for this domain. That is fine. Turning it on at your DNS host protects against forged answers and enables DANE." Fail: "DNSSEC for {domain} is broken: {detail}. Resolvers that check DNSSEC, including Google's and Cloudflare's, cannot resolve your domain at all. At your registrar, remove the DS record or replace it with the one your DNS host shows. No other check can pass until this is fixed." |
| `zone.apex_alias` | No CNAME at the apex | | CNAME at the apex | "{domain} is an alias (CNAME) to {target}. A name that is an alias cannot also have MX or TXT records, so it cannot receive mail. Replace the CNAME with A and AAAA records or your DNS host's ALIAS feature." |
| `zone.wildcard` | None | | | Info: "This zone answers for any name (wildcard {type} to {value}). The checks allow for it." |
| `zone.registration` | More than 30 days left | 30 days or fewer | On hold, in redemption, pending delete | Warn: "The registration of {domain} ends on {date}. If it lapses, mail stops and someone else can register the name. Renew it at {registrar}." Fail: "{domain} is on hold at the registry ({status}). Contact {registrar} now." Skipped when the registry has no RDAP service. |
| `zone.dns_host` | | | | Info: "DNS for this domain is hosted at {provider} ({ns}). Add the records there." If the registrar differs: "Changes made at {registrar} will have no effect." |

#### B. Ownership

| ID | Pass | Warn | Fail | Message and fix |
|----|------|------|------|-----------------|
| `own.present` | This claim's token (or, with the `kith` method, the tenant's DID) found on every name server | | Not found anywhere | Pending: "Found on {k} of {n} name servers. Waiting for the rest." Fail: "We could not find the ownership record. Add a TXT record with host `{label}` and value `{value}`. Checked {n} name servers at {time}." |
| `own.matches` | A record at the label holds this claim's token (or names the tenant's DID) | Only a token from an earlier, expired claim of this tenant | Only values that are not this claim's | Warn: "The record at {label}.{domain} holds an old code from {date}. Replace it with `{value}`." Fail: "The record at {label}.{domain} does not contain this domain's code. If you copied it from another account or another domain, replace it with `{value}`." The message never says whose value it found (section 4.2, rule 2). With the `kith` method: "_kith.{domain} names a different identity (ending {tail}). Replace the value with `{value}`." |
| `own.single` (`kith` method) | One identity | | Two or more | "_kith.{domain} names more than one identity. Delete the records you do not want and keep `{value}`." With the token method several records are normal (section 4.2) and this row is `info`. |
| `own.location` | | | Right value, wrong place | At the apex: "We found the value on {domain} itself. It belongs on the host `{label}`. Move it." Doubled: "The record was created as {label}.{domain}.{domain}. Your DNS host adds the domain for you; enter only `{label}` as the host." Quoted: "The value has an extra pair of quotation marks around it. Remove them." |
| `own.alias` (`kith` method) | Identity lists the domain as an alias | Not yet listed | | "DNS names your identity, but your identity has not yet listed https://{domain} as an alias. Approve it in Kith to finish." |
| `own.fresh` | Not required, or challenge present | | Required and missing | "{domain} was registered again on {date}, after it was verified here. To confirm it is still yours, add a TXT record with host `{label}` and value `token={t} expiry={d}`. You can delete it once this check passes." |

#### C. MX

| ID | Pass | Warn | Fail | Message and fix |
|----|------|------|------|-----------------|
| `mx.present` | MX records exist | | None | "{domain} has no MX records, so mail for it has nowhere to go. Add: MX 10 mx1.{op} and MX 20 mx2.{op}." If the domain has an A record: "... so mail is being tried against your web server at {ip}." |
| `mx.ours` | The MX set is exactly the expected one | Ours are present but another host has a lower number | None of ours, or others alongside ours | Fail, none: "Mail for {domain} goes to {found}, not to this service. Replace those MX records with: {records}." Fail, extra: "Mail is still also sent to {extra}. Remove those MX records, or mail will be split between two systems." Warn: "Our servers are listed, but {other} has a higher priority (a lower number), so nearly all mail goes there." In `external` mode all of these are `info`. |
| `mx.priority` | 10 and 20 as issued | Different numbers, right order | Reversed | "Both servers are listed, with priorities {found}. Use 10 for mx1.{op} and 20 for mx2.{op}." |
| `mx.target` | A host name with addresses | | An alias, an IP address, a doubled name, a name that does not exist | Doubled: "The MX record points to {target}. Your DNS host added your domain to the end. Enter the server name with a final dot: `mx1.{op}.`" Alias: "{target} is an alias; MX records must point to a real host name. Use `mx1.{op}.`" |
| `mx.null` | No null MX | | `MX 0 .` present | "The record 'MX 0 .' tells the world this domain accepts no mail. Delete it." |
| `mx.ttl` | 300 to 86400 | Outside that | | "The MX records are cached for {ttl} seconds. Before moving mail, lower this to 300 so the change takes effect quickly." |

#### D. SPF

| ID | Pass | Warn | Fail | Message and fix |
|----|------|------|------|-----------------|
| `spf.present` | One record | | None | "No SPF record. Add a TXT record on {domain} (host `@`) with value `v=spf1 include:_spf.{op} ~all`." |
| `spf.single` | Exactly one | | Two or more | "{n} SPF records found. Only one is allowed; with more than one, receivers treat SPF as failed for all your mail. Replace them with this single record: `{merged}`. Then delete the others." |
| `spf.syntax` | Parses | | Does not parse | "The SPF record has an error at `{term}`: {reason}. Receivers treat the whole record as broken. Suggested record: `{fixed}`." |
| `spf.authorises` | Evaluating it for one of our sending addresses gives `pass` | | It does not | "The SPF record does not authorise this service to send for {domain}. Change it to: `{merged}`." |
| `spf.order` | Our include is before `all` | | It is after `all` | "`include:_spf.{op}` comes after `{all}`. Everything after `all` is ignored. Use: `{fixed}`." |
| `spf.lookups` | 8 or fewer | 9 or 10 | More than 10 | "This SPF record needs {n} DNS lookups. The limit is 10; above it receivers treat SPF as failed. Cost of each entry: {table}. Remove senders you no longer use." |
| `spf.void` | 0 to 2 | | More than 2 | "{n} entries in the SPF record point at names that no longer exist ({list}). More than two makes SPF fail. Remove them." |
| `spf.all` | `~all` or `-all` | `?all`, or no `all` and no `redirect` | `+all` | Fail: "The record ends in `+all`, which lets every server on the internet send as you. Change it to `~all`." Warn: "The record does not say what to do about other servers. End it with `~all`." For `-all`, `info`: "`-all` can make some receivers reject forwarded mail before they look at DKIM. `~all` is the safer choice once DMARC is on." |
| `spf.ptr` | No `ptr` | `ptr` present | | "`ptr` is slow and discouraged by the SPF standard. Remove it." |
| `spf.size` | Apex TXT answer under 450 octets | Over | | "The TXT records on {domain} add up to {n} bytes. Above about 450, some receivers cannot fetch them reliably. Old verification records you can probably delete: {list}." |
| `spf.redirect` | | `redirect=` together with `all` | | "The record has both `redirect=` and `all`; the redirect is ignored." |

#### E. DKIM (one row set per slot: `kin-r1`, `kin-r2`, `kin-e1`, `kin-e2`)

| ID | Pass | Warn | Fail | Message and fix |
|----|------|------|------|-----------------|
| `dkim.{slot}.present` | CNAME found | | Nothing at the name | "DKIM record {slot} is missing. Add a CNAME with host `{slot}._domainkey` and target `{slot}.dkim.{key}.{hz}`." |
| `dkim.{slot}.target` | Target is the expected name | | Another target | "`{slot}._domainkey` points to `{found}`. It should point to `{expected}`." With the doubled-name and near-miss ("this looks like a typing mistake") variants. |
| `dkim.{slot}.type` | CNAME | | A TXT record instead | "`{slot}._domainkey` holds a TXT record. It needs to be a CNAME so that keys can be renewed for you. Delete the TXT record and add the CNAME: {record}." |
| `dkim.{slot}.proxied` | Plain DNS | | Proxied or flattened | "`{slot}._domainkey` is proxied or flattened by your DNS host, so the key cannot be read. In Cloudflare, set the record to 'DNS only' and turn off CNAME flattening for it." |
| `dkim.{slot}.resolves` | The chain ends in the expected key from public DNS | | It does not | Operator alert. User sees: "Your record is correct. There is a problem on our side and we are working on it." |
| `dkim.rotation` | All four slots verified | One to three | | "{k} of 4 DKIM records are in place. Your mail is signed, but keys cannot be renewed until all four exist." |
| `dkim.roundtrip` | A test message signed with each active key verifies against public DNS | | It does not | "A test signature with selector {slot} did not verify ({result})." |
| `dkim.{slot}.key` (inline mode) | Published key equals the server's | | Different, or cut short | Different: "The key at `{slot}._domainkey` is not the key this server signs with. Replace the value with: `{value}`." Short: "The key at `{slot}._domainkey` is cut off ({len} of {full} characters). Your DNS host limits one string to 255 characters. Enter it as two quoted strings: `{chunked}`." |
| `dkim.{slot}.strength` (inline mode) | RSA 2048 or Ed25519 | RSA 1024 to 2047 | RSA under 1024 | "This key is {bits} bits. Receivers reject keys under 1024 and Google recommends 2048. Generate a new key here and publish it." |
| `dkim.other` | | | | Info: "We also found DKIM keys from {provider} ({selectors}). Keep them for as long as that service sends mail for you." |

#### F. DMARC

| ID | Pass | Warn | Fail | Message and fix |
|----|------|------|------|-----------------|
| `dmarc.present` | A record applies | | None | "No DMARC record. Apple asks every sender for one and Google, Yahoo and Microsoft ask bulk senders, and without one anyone can put your domain in a From address. Add a CNAME with host `_dmarc` and target `dmarc.{key}.{hz}`, or your own TXT record starting `v=DMARC1; p=none`." A new domain cannot start sending until this passes (section 11.3, following mail.md 3.3). For a domain that already sends, it is a critical alert and mail continues (section 7.3). |
| `dmarc.single` | One | | Two or more | "{n} DMARC records found at _dmarc.{domain}. When there is more than one, receivers ignore all of them. Keep one: `{value}`." (RFC 9989 section 4.10: multiple records "are all discarded" [V].) |
| `dmarc.syntax` | Parses | Unknown or removed tags | Does not start with `v=DMARC1` | Fail: "A DMARC record must begin with `v=DMARC1` in capitals. Found: `{start}`." Warn: "`{tags}` were removed from DMARC by RFC 9989 and newer receivers ignore them. To test a stricter policy use `t=y`." |
| `dmarc.policy` | `quarantine` or `reject` | `none` for more than 60 days with clean reports | | Warn: "Your mail has passed checks for {n} days. You can start protecting the domain. [Start test stage]" For `reject`, `info`: "With `p=reject`, messages your users send to mailing lists may be refused by other receivers." |
| `dmarc.reports` | `rua` present and deliverable | No `rua` | `rua` at another organisation that has not authorised it | Warn: "The record asks for no reports, so problems stay invisible. Add `rua=mailto:dmarc-reports@{domain}`." Fail: "Reports are addressed to {host}, which has not agreed to receive them for {domain}, so receivers will not send them. {host} must publish: `{domain}._report._dmarc.{host} TXT \"v=DMARC1\"`." |
| `dmarc.subdomains` | `sp` absent or not weaker than `p` | `sp=none` with a stronger `p` | | "Subdomains are left unprotected (`sp=none`). Remove `sp=none` unless a subdomain sends mail that fails checks." |
| `dmarc.ready` (gate for stage changes) | Reports show the stage's exit condition is met | Not yet | | "Not ready yet: {pct}% of your mail is aligned ({need}% needed). Sources that fail: {table}." |

#### G. MTA-STS, TLS-RPT, DANE

| ID | Pass | Warn | Fail | Message and fix |
|----|------|------|------|-----------------|
| `sts.record` | One valid `v=STSv1` record through the CNAME | | Two or more, or malformed | Absent is `info`: "MTA-STS is not set up. It makes other mail servers insist on encryption when delivering to you. Add two CNAMEs: {records}." Fail: "_mta-sts.{domain} has {n} records. Only one is allowed. Keep the CNAME to `sts-id.{key}.{hz}`." |
| `sts.host` | `mta-sts.{domain}` resolves to the service | | `_mta-sts` exists but the host does not point here | "`_mta-sts` is set, but `mta-sts.{domain}` does not point to this service, so senders cannot fetch your policy. Add a CNAME with host `mta-sts` and target `sts-web.{key}.{hz}`." |
| `sts.certificate` | Valid certificate for `mta-sts.{domain}` | Expires within 10 days | Issuance failed | Pending: "A certificate for mta-sts.{domain} is being issued. This usually takes under a minute." Fail: "We could not get a certificate for mta-sts.{domain}: {problem}." Rate-limited: "Certificates under {domain} have reached the certificate authority's limit of 50 a week, which counts every certificate anyone issues under {domain}. We will retry on {date} or through our second certificate authority." Proxied: "mta-sts.{domain} is proxied by your DNS host, so no certificate can be issued for it. Set it to 'DNS only'." |
| `sts.fetch` | HTTP 200, `text/plain`, parses | | Anything else | "The policy at https://mta-sts.{domain}/.well-known/mta-sts.txt could not be used: {reason}." |
| `sts.mx_match` | Every MX record matches an `mx:` line | Mismatch in `testing` | Mismatch in `enforce` | "Your MTA-STS policy (mode: enforce) lists {policy_mx}, but your MX records are {mx}. Servers that follow the policy will refuse to deliver your mail. {fix}" |
| `sts.foreign` | No policy from elsewhere | A policy served by another provider | The same, in `enforce`, while MX is about to change | "This domain already publishes an MTA-STS policy through {host} (mode {mode}, cached for {days} days). Before you change MX, add `mx: mx1.{op}` and `mx: mx2.{op}` to that policy or set it to testing, then wait {days} days." |
| `tlsrpt.record` | One valid record | | Two or more, or malformed | Absent is `info`. Fail: "_smtp._tls.{domain} must hold exactly one record that begins `v=TLSRPTv1`." |
| `dane.status` | | | | Info, one of: "DANE is active for this domain." / "DANE is available. Turn on DNSSEC at {provider} to use it." / "DANE is not in use." |

#### H. Discovery (all `info` or `warn`; never `fail`)

| ID | Pass | Warn | Message |
|----|------|------|---------|
| `srv.jmap` | `_jmap._tcp` points to `jmap.{op}` port 443 | Missing or elsewhere | "Mail apps that support JMAP can set themselves up from the address alone if you add: `_jmap._tcp SRV 0 1 443 jmap.{op}.`" |
| `srv.legacy` | Expected SRV set | Points at a previous provider | "`{name}` still points to {old}. Mail apps will try to connect there. Change it to {new} or delete it." |
| `autoconfig` | The MX-based lookup returns the service's file | An `autoconfig.{domain}` from a previous provider answers first | "autoconfig.{domain} still serves settings for {old}. Delete that record or point it to `autoconfig.{key}.{hz}`." |
| `pacc` | Both PACC names point into `{key}.{hz}` and the served document's SHA-256 equals the digest in the TXT | Only one of the two names delegated, or a previous provider's records | "Mail apps that support verified auto-configuration need two records: `ua-auto-config` CNAME `pacc-web.{key}.{hz}` and `_ua-auto-config` CNAME `pacc.{key}.{hz}`. Add both or neither: one alone makes the check fail in every app." |

### 5.7 From results to a domain status

| Domain health | Rule |
|---------------|------|
| `setup` | Ownership not yet `pass`. |
| `ready` | Ownership `pass`; every required check `pass`. |
| `ready_with_advice` | As above, with a `warn` in the recommended tier. |
| `needs_attention` | Ownership `pass`; a required check is `fail` or has been `pending` for more than an hour. |
| `at_risk` | Ownership `fail` after having passed, or `zone.dnssec` or `zone.registration` is `fail`. |

Capabilities are reported separately, as Resend's `partially_verified` does [V]: `receive` (MX); `send` (SPF, a verified DKIM slot for each active key, and DMARC); the DMARC stage; the MTA-STS mode; DANE status; and `hardened`. Section 11.3 has the exact rules.

---

## 6. Making it easy

Thirteen records is too many to ask of most people. In order of preference the service should (1) apply them itself with the user's one-time consent, (2) apply them with a token the user provides, (3) make copying them hard to get wrong.

### 6.1 Finding out where the DNS is hosted

Two signals, both from the zone itself.

**Domain Connect discovery** is the standards route and answers "can this be one click?". Query `_domainconnect.{domain}` TXT; the value is the host and path of the provider's settings endpoint [V: draft-ietf-dconn-domainconnect-04, section 7.1]. Live answers today:

| Zone hosted at | `_domainconnect` answer |
|----------------|-------------------------|
| GoDaddy | CNAME to `_domainconnect.gd.domaincontrol.com`, TXT `"domainconnect.api.godaddy.com"` |
| Cloudflare | TXT `"api.cloudflare.com/client/v4/dns/domainconnect"` |
| IONOS | TXT `"api.domainconnect.ionos.com"` |
| Simply.com | TXT `"domainconnect.simply.com"` |

The answer must be validated: `_domainconnect.wix.com` returns a wildcard CNAME chain that is not a Domain Connect endpoint at all [V, live DNS]. The draft agrees: reject any record that does not form a valid URL [V: section 7.1].

**Name-server suffixes** answer "which instructions do I show?". The table is data, kept in a file and updated without a release. Suffixes are from memory [R] except where marked.

| NS name pattern | DNS host | Best path |
|-----------------|----------|-----------|
| `*.ns.cloudflare.com` | Cloudflare | Domain Connect (synchronous) [V]; or API token |
| `ns*.domaincontrol.com` | GoDaddy [V] | Domain Connect (synchronous and asynchronous) [V] |
| `ns*.ui-dns.com`, `.de`, `.org`, `.biz` | IONOS | Domain Connect [V: listed provider] |
| `ns-*.awsdns-*.com`, `.net`, `.org`, `.co.uk` | Amazon Route 53 | API credentials |
| `ns-cloud-*.googledomains.com` | Google Cloud DNS, or a legacy Google Domains zone | API, or manual |
| `ns*.digitalocean.com` | DigitalOcean | API token |
| `*.ns.hetzner.com`, `.de` | Hetzner | API token (new console API) |
| `ns-*.gandi.net` | Gandi LiveDNS | API token |
| `dns*.registrar-servers.com` | Namecheap | Manual; API only for qualifying accounts |
| `ns*.vercel-dns.com` | Vercel | Domain Connect [V: listed provider] |
| `ns*.wordpress.com` | WordPress.com | Domain Connect [V: listed provider] |
| `ns*.squarespacedns.com`, `ns*.wixdns.net`, `ns*.name.com`, `*.porkbun.com`, `ns*.dnsimple.com`, `*.azure-dns.*`, `ns*.linode.com`, `*.ovh.net`, `ns*.desec.io` | as named | Manual, or API where `dns-update` has a driver |

The registrar (from RDAP) is shown only to say "your DNS is **not** hosted there" when it differs from the DNS host.

### 6.2 Domain Connect

**Status.** No longer a private GoDaddy-led specification: it is being standardised in the IETF DCONN working group as `draft-ietf-dconn-domainconnect-04` (7 October 2026, intended Standards Track; authors from DENIC, GoDaddy and Cloudflare), with the OAuth flow split into `draft-ietf-dconn-domainconnect-async-00` [V]. The project site describes it as "adopted by 1,200+ service providers and 300+ DNS providers" (its own count) [V: https://www.domainconnect.org/].

**DNS providers listed as live** on https://www.domainconnect.org/dns-providers/ today [V]: IONOS, Cloudflare, Domain Chief, FENO, Glauca Digital, GoDaddy, NameSilo, Plesk, Simply.com, Vercel, WordPress.com. The public template repository holds 2,962 templates [V: GitHub tree of `Domain-Connect/Templates`]. Mail services with templates include Zoho, Google (verification and Gmail setup), Microsoft 365, iCloud, Amazon SES, Resend, Titan, ImprovMX and Forward Email [V].

**How the synchronous flow works** [V: draft sections 7, 8].

1. Read `_domainconnect.{domain}` TXT.
2. `GET https://{value}/v2/{domain}/settings` returns JSON with `providerId`, `providerName`, `urlSyncUX`, `urlAPI`, and optionally `urlAsyncUX` and `nameServers`. GoDaddy's live answer includes `"urlSyncUX":"https://dcc.godaddy.com/manage"` and a `urlAsyncUX`; Cloudflare's has `urlSyncUX` only.
3. `GET {urlAPI}/v2/domainTemplates/providers/{providerId}/services/{serviceId}`: 200 means the provider has the template, 404 means it does not. (Checked today: Zoho's template returns 200 at both GoDaddy and Cloudflare.)
4. Send the user's browser to `{urlSyncUX}/v2/domainTemplates/providers/{providerId}/services/{serviceId}/apply?domain=...&host=...&groupId=...&redirect_uri=...&state=...&<variables>&sig=...&key=...`.
5. The DNS provider signs the user in, shows the records and any conflicts, applies them on consent, and redirects back.
6. The service runs its own checks. It never trusts the redirect as proof.

**Signing** [V: sections 6.4, 8.3.2.1]. If the template names a `syncPubKeyDomain`, every apply request must be signed. Sort the URL-encoded parameters, join with `&`, sign with RS256 by default, append `sig` and `key`. The public key is published as TXT fragments (`p=<n>,a=RS256,d=<base64>`) at `{key}.{syncPubKeyDomain}`.

**The asynchronous flow** is OAuth: `{urlAsyncUX}/v2/domainTemplates/providers/{providerId}?domain=...&client_id=...&scope=<template ids>&redirect_uri=...`, a token from `{urlAPI}/v2/oauth/access_token`, then apply and revert calls with the token [V: async draft section 6]. It allows changes later without the user present, which is what DKIM rotation in inline mode would want. But the project's own guide says "a very limited number of DNS Providers support the asynchronous flow" and Cloudflare "only supports the Domain Connect synchronous flow" [V].

**Template format** [V: draft section 6]. A JSON file named `{providerId}.{serviceId}.json` with `providerId`, `providerName`, `serviceId`, `serviceName`, `version`, `syncPubKeyDomain`, `syncRedirectDomain`, `description`, `variableDescription`, and `records`. Record fields: `type` (A, AAAA, CNAME, MX, TXT, SRV, NS, and the computed type `SPFM`), `host`, `pointsTo`, `data`, `ttl`, `priority`, `groupId`, `essential`, `txtConflictMatchingMode` and `txtConflictMatchingPrefix`; for SRV `service`, `protocol`, `port`, `weight`, `target`; for `SPFM`, `spfRules`. Variables are `%name%`.

`SPFM` matters: "SPF records SHOULD NOT be included in templates"; the DNS provider merges `spfRules` into whatever SPF record exists [V: section 9.4]. That gives the merge of section 4.4 for free.

A template for the hosted service (delegated mode). `groupId` lets the flow apply the harmless groups first and `mx` at cut-over; Zoho's template is grouped the same way [V].

```json
{
  "providerId": "kin.example",
  "providerName": "Kin",
  "serviceId": "mail",
  "serviceName": "Kin Mail",
  "version": 1,
  "syncPubKeyDomain": "kin.example",
  "syncRedirectDomain": "app.kin.example",
  "description": "Verifies the domain and sets up mail with Kin.",
  "variableDescription": "token: the ownership code shown in Kin. key: the per-domain key shown in Kin.",
  "records": [
    { "groupId": "verify", "type": "TXT",   "host": "_kin-challenge", "data": "token=%token% expiry=never", "ttl": 3600 },
    { "groupId": "auth",   "type": "SPFM",  "host": "@", "spfRules": "include:_spf.kin.example" },
    { "groupId": "auth",   "type": "CNAME", "host": "kin-r1._domainkey", "pointsTo": "kin-r1.dkim.%key%.kin-dns.example", "ttl": 3600 },
    { "groupId": "auth",   "type": "CNAME", "host": "kin-r2._domainkey", "pointsTo": "kin-r2.dkim.%key%.kin-dns.example", "ttl": 3600 },
    { "groupId": "auth",   "type": "CNAME", "host": "kin-e1._domainkey", "pointsTo": "kin-e1.dkim.%key%.kin-dns.example", "ttl": 3600 },
    { "groupId": "auth",   "type": "CNAME", "host": "kin-e2._domainkey", "pointsTo": "kin-e2.dkim.%key%.kin-dns.example", "ttl": 3600 },
    { "groupId": "auth",   "type": "CNAME", "host": "_dmarc", "pointsTo": "dmarc.%key%.kin-dns.example", "ttl": 3600, "essential": "OnApply" },
    { "groupId": "tls",    "type": "CNAME", "host": "_mta-sts", "pointsTo": "sts-id.%key%.kin-dns.example", "ttl": 3600 },
    { "groupId": "tls",    "type": "CNAME", "host": "mta-sts", "pointsTo": "sts-web.%key%.kin-dns.example", "ttl": 3600 },
    { "groupId": "tls",    "type": "CNAME", "host": "_smtp._tls", "pointsTo": "tlsrpt.%key%.kin-dns.example", "ttl": 3600 },
    { "groupId": "mx",     "type": "MX",    "host": "@", "pointsTo": "mx1.kin.example", "priority": 10, "ttl": 3600 },
    { "groupId": "mx",     "type": "MX",    "host": "@", "pointsTo": "mx2.kin.example", "priority": 10, "ttl": 3600 },
    { "groupId": "discover", "type": "SRV", "name": "@", "service": "_jmap", "protocol": "_tcp",
      "priority": 0, "weight": 1, "port": 443, "target": "jmap.kin.example", "ttl": 3600 }
  ]
}
```

The MX and SPF values are fixed and only `%token%` and `%key%` vary, which is what the project's guidance asks for ("The records in your template should be as static as possible"). The ownership record has no `txtConflictMatchingMode`, so it takes the default `None`: "the record does not conflict with any other TXT record" [V: draft section 10.4]. Applying the template therefore never deletes another claimant's token, and a second apply for the same tenant leaves an old token in place, which is harmless (section 4.2: "at least one record" must match). Whether a `_dmarc` CNAME should replace an existing DMARC TXT without asking is a judgement call; `essential: OnApply` and the provider's conflict screen leave it to the user.

**Onboarding as a service provider** [V: https://www.domainconnect.org/getting-started/ and Cloudflare's page].

1. Write the template; run the project's linter (it has a `-cloudflare` rule set).
2. Open a pull request against `github.com/Domain-Connect/Templates`.
3. Publish the signing key in DNS.
4. Contact each DNS provider separately to have the template onboarded. "At the moment, this is done by contacting them"; "Some DNS Providers may require contractual terms and further template review". Cloudflare asks by e-mail for the template links, the public-key host names, a logo and the default proxy status, and can restrict the template to a test account first.

**Verdict.**

- **Implement the synchronous flow for the hosted service.** One template reaches GoDaddy, IONOS, Cloudflare and the rest; Zoho, Microsoft, Google, Apple and Resend all use it. Budget weeks of elapsed time for step 4, per provider.
- **It does not help self-hosters.** A template is signed by its owner and onboarded by name at each DNS provider. A self-hosted instance has different MX hosts and no onboarded template; a project-wide template with a free-form MX variable is exactly the "variable phishing" case the draft's security section warns about [V: section 11.1 title]. Self-hosters get section 6.3 instead.
- **Skip the asynchronous flow for now.** Too few providers. In delegated mode nothing needs changing after the first apply anyway.

### 6.3 DNS-provider API integrations

Use the `dns-update` crate (0.6.2, Stalwart Labs) rather than one SDK per provider. Its README lists RFC 2136 with TSIG "and over 70 cloud, registrar, and self-hosted DNS provider APIs", including all eight providers the brief names, and exposes three idempotent RRset calls [V: https://raw.githubusercontent.com/stalwartlabs/dns-update/main/README.md]:

```rust
async fn set_rrset(name, type, ttl, records: Vec<DnsRecord>, origin) -> Result<()>
async fn add_to_rrset(name, type, ttl, records: Vec<DnsRecord>, origin) -> Result<()>
async fn remove_from_rrset(name, type, records: Vec<DnsRecord>, origin) -> Result<()>
```

| Provider | `dns-update` constructor [V] | Credential to ask for | Notes |
|----------|------------------------------|-----------------------|-------|
| Cloudflare | `new_cloudflare` | API token limited to DNS edit on one zone [R] | Create records unproxied. Also has Domain Connect. Dedicated crate: `cloudflare` 0.14.0. |
| Amazon Route 53 | `new_route53` | IAM key allowed `ChangeResourceRecordSets` and `ListResourceRecordSets` on one hosted zone [R] | Dedicated crate: `aws-sdk-route53` 1.138.0. |
| Google Cloud DNS | `new_google_cloud_dns` | Service-account key | Dedicated crate: `google-dns1`. |
| DigitalOcean | `new_digitalocean` | Personal access token | |
| Hetzner | `new_hetzner` | Token from the new console | The old DNS API was shut down in May 2026 and old tokens do not work with the replacement [V-s]. Confirm which API the driver speaks before relying on it. |
| Gandi | `new_gandiv5` | LiveDNS token | |
| Namecheap | `new_namecheap` | API key | Needs an allow-listed IPv4 address and an account with 20 domains or 50 dollars of balance or spend; `setHosts` replaces every record in the zone, so a client must send the full set every time [V-s]. Recommend the manual path for Namecheap unless the user insists. |
| GoDaddy | `new_godaddy` | API key | API access to DNS has been restricted to larger accounts [R, not re-verified]. Prefer Domain Connect for GoDaddy. |

`dns-update` also has drivers for deSEC, DNSimple, IONOS, Porkbun, OVH, Linode, Vultr, Scaleway, Netlify, Vercel, Azure DNS, PowerDNS and others [V].

Rules for using a customer's DNS credential [P]:

1. Store it in the key store (Kith's vault or Kin's own, mail.md 11.2 question 5), referenced by id from `dns_credential` (section 11.4), never in the main database in clear.
2. Show a diff ("these 11 records will be added; this MX record will be replaced") and require a click.
3. Use `add_to_rrset` wherever the name may hold other people's data (the apex TXT set). Use `set_rrset` only on names the service owns outright (`kin-r1._domainkey` and the other selector names, `_mta-sts`, `mta-sts`, `_smtp._tls`) and, with explicit confirmation, on the apex MX set at cut-over.
4. Remember every value written. Never delete a record the service did not create.
5. After every write, run the normal checks. The API's "OK" is not evidence.

The same crate drives the **operator's** hosted zone `{hz}` in delegated mode: point it at a managed DNS zone through that provider's driver, or at BIND, Knot or PowerDNS through `new_rfc2136_tsig`. That means version 1 needs no authoritative server of its own. A `HostedZone` trait with those two back ends leaves room for an embedded `hickory-server` later.

### 6.4 Copy-and-paste, done properly

- One row per record. Separate copy buttons for **Host**, **Type**, **Value**, **Priority**, **TTL**. Never one string the user must pick apart.
- Show the host in the form the detected DNS host wants: the bare label (`kin-r1._domainkey`) where the panel appends the domain (Zoho notes GoDaddy, Wix, Squarespace and Namecheap do [V]), the full name with a final dot where it does not. A toggle shows the other form.
- A provider-specific note beside the rows when one applies: "In Cloudflare, set Proxy status to DNS only."
- A status chip on each row, updated by push as checks run: not found, found on 2 of 4 name servers, correct.
- Group by purpose with a plain heading: "Prove the domain is yours", "Receive mail", "Send mail that is trusted", "Encrypt mail in transit", "Help apps set themselves up".
- For a domain with existing mail, hide the MX rows behind the cut-over step so nobody pastes them on day one.
- Say what was measured, not "up to 72 hours": "Your DNS host published the last change in 40 seconds. Other networks may see the old answer for up to 58 minutes."
- **Send to my DNS admin**: a link to a read-only page showing the records and their live status. It needs no account, expires, and can change nothing. Zoho mails the values [V]; a live page is better because the admin sees the check turn green.
- Internationalised names: show both forms and say which one to paste.

### 6.5 Zone-file export

Offer the records as an RFC 1035 master-file fragment, as JSON, and as CSV. Many DNS hosts import zone files. Fully qualified names with final dots remove the "appended domain" class of error.

```
$ORIGIN example.com.
$TTL 3600
_kin-challenge        IN TXT   "token=<52 base32 characters> expiry=never"
@                     IN MX    10 mx1.kin.example.
@                     IN MX    10 mx2.kin.example.
; SPF: merge into your existing record if you have one
@                     IN TXT   "v=spf1 include:_spf.kin.example ~all"
kin-r1._domainkey     IN CNAME kin-r1.dkim.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
kin-r2._domainkey     IN CNAME kin-r2.dkim.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
kin-e1._domainkey     IN CNAME kin-e1.dkim.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
kin-e2._domainkey     IN CNAME kin-e2.dkim.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
_dmarc                IN CNAME dmarc.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
_mta-sts              IN CNAME sts-id.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
mta-sts               IN CNAME sts-web.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
_smtp._tls            IN CNAME tlsrpt.f3k7q2m4xzp5t6w2r7n4v5c3ya.kin-dns.example.
_jmap._tcp            IN SRV   0 1 443 jmap.kin.example.
```

In inline mode the exporter splits long TXT values into quoted strings of at most 255 octets.

### 6.6 Delegating a subdomain or the whole zone to the service's name servers

| Option | What it gives | Verdict |
|--------|---------------|---------|
| Whole zone (Fastmail's "easiest, most commonly used option" [V]; Migadu offers it too [V]) | Zero records to copy; the service fixes everything. | **Not in version 1.** The service becomes the customer's DNS host: a record editor for their website, DNSSEC signing and key roll-over, anycast, abuse handling, and an outage that takes down the customer's website as well as their mail. Revisit only with a proven authoritative server (Knot, NSD or PowerDNS) and staff to run it. |
| A subdomain, `mail.example.com NS ...` | Everything under it is automatic. | Rarely wanted: addresses become `user@mail.example.com`. Worth supporting only as a by-product of whole-zone hosting. |
| Only `_domainkey.example.com` | Unlimited DKIM selectors from two NS records. | Rejected (section 4.5): it captures other senders' selectors. |

CNAME delegation into `{hz}` already gives the main benefit, changing values without the customer, for every record except MX and SPF, and those two never change.

---

## 7. Continuous monitoring

Verification is not an event. Records are edited, DNS hosts are changed, registrations lapse. Everything here is a proposal [P] unless marked.

### 7.1 Re-check cadence

| Domain state | What runs | How often |
|--------------|-----------|-----------|
| `pending`, first hour | Ownership and required records | After 15 s, 30 s, 1 min, 2 min, then every 5 min. Also at once on a Verify click and on return from Domain Connect. |
| `pending`, up to 72 hours | Same | Every 15 minutes |
| `pending`, 72 hours to 14 days | Same | Hourly. Then stop and mark `expired`; one click restarts it. (Resend and SES give up at 72 hours [V]. Polling a pending domain is cheap, so be more patient.) |
| `verified` | SOA serial of the zone, one query | Every 15 minutes. A changed serial triggers a full check. |
| `verified` | Full check: all three views, every record | Every 6 hours, with jitter. Not every DNS host changes its serial on every edit [R], so the serial is a trigger, never a guarantee. |
| `verified` | Registration data (RDAP) | Weekly; daily in the last 30 days before expiry. |
| `verified` | Domain block lists | Daily. |
| A required check just failed | That check | After 5 min, 15 min, 1 hour, then hourly. |

Scale check: 10,000 domains, 13 records, 4 name servers, every 6 hours is about 24 queries per second in total. The limit that matters is per destination: many customers share the same DNS host's servers, so cap queries per name-server address (10 per second) and spread runs.

### 7.2 Drift and alerts

**What counts as drift**: an expected record changed or vanished; an unexpected MX record appeared; the SPF record stopped authorising the service; the name servers changed (the domain moved to another DNS host, the moment records most often get lost); a DS record appeared or disappeared; the registrar changed; the zone became bogus.

**Hysteresis.** Alert after two consecutive failures five minutes apart seen on every name server. Change state after three failures spread over at least an hour. A result of `error` (could not check) never counts.

**Channels.**

- A banner in the admin console and a JMAP push to open clients.
- E-mail to each admin's contact address **outside the affected domain**. If the domain's MX is broken, mail to the domain is the one channel that will not work. Collect such an address at setup.
- A webhook (`domain.check.changed`, `domain.state.changed`) for operators and resellers.
- A weekly digest for `warn`-level results. Nobody wants a page for "TTL is long".

**A name-server change** gets its own flow: re-run the pre-flight snapshot against the new DNS host, list which of the expected records made it across, and offer the easy path for the new host (Domain Connect or API) to restore the rest.

### 7.3 What happens to mail when records break

| What broke | Inbound mail | Outbound mail | Timeline |
|------------|--------------|---------------|----------|
| Ownership record gone, or it names nobody recognisable; MX still points here | Accepted and delivered as usual | Unchanged for 72 hours, then refused at submission with a clear error | Detected, confirmed after 1 hour (`lapsing`, alert), `suspended` at 72 hours, `released` at 30 days |
| Ownership record now names another tenant | Accepted until the transfer | Stopped as soon as the loss is confirmed (1 hour) | Then the transfer rule of section 4.2 |
| Registry reports hold, redemption or pending delete; or the domain was re-registered | Accepted if it arrives | Stopped at once | Fresh challenge required to resume |
| Zone is DNSSEC-bogus | Whatever still arrives is accepted | Continues, with a warning that replies will bounce | Critical alert at once |
| MX no longer points here (hosted mode) | Nothing arrives | Continues | Warn after 1 hour. After 30 days ask: make it send-only, or remove it? |
| Extra MX hosts appeared | Accepted | Unaffected | Warn |
| SPF no longer authorises the service | Unaffected | Continues; DKIM still satisfies DMARC | Warn |
| Some DKIM CNAMEs missing | Unaffected | Continues, signed through the remaining verified slots | Warn: "rotation blocked". No key is ever activated in an unverified slot. |
| All DKIM CNAMEs missing | Unaffected | Continues. Mail passes DMARC on SPF alone and fails when forwarded. | Critical alert. In managed-DMARC mode offer one click to drop to `p=none` until fixed. |
| `_dmarc` CNAME removed | Unaffected | Unaffected | Warn |
| MX set no longer matches the MTA-STS policy | **Senders that honour `enforce` refuse to deliver** | Unaffected | In delegated mode the service republishes the policy in `testing` mode with a new `id` at once, then alerts. Compliant senders re-fetch when the `id` changes. |
| `mta-sts` host or its certificate broken | New senders deliver without MTA-STS; senders with a cached policy are unaffected while MX is unchanged [V: RFC 8461 section 3.3] | Unaffected | Alert |

Principles: **inbound mail is never refused because of a DNS finding**, since the sender already found the service through the customer's MX and dropping the message helps nobody. **Outbound stops only when the right to use the name is in doubt**, not when deliverability is merely poor. Nothing is deleted on any of these paths.

### 7.4 Expiry and re-registration

- **Source.** RDAP, found through IANA's bootstrap file `https://data.iana.org/rdap/dns.json`. Today it lists 1,203 top-level domains in 592 service groups (published 2026-11-20). `com`, `net`, `org`, `uk`, `fr`, `nl`, `ca`, `au`, `dev`, `app`, `ai`, `xyz`, `info` are there; `de`, `io`, `co`, `eu`, `us`, `ch`, `me` are **not** [V, fetched today]. For those the check is `skipped`; DNS signals still apply.
- **Crate.** `icann-rdap-client` 1.0.1 [V: version only; API not reviewed].
- **What to read** [R for the field names]: the `expiration`, `registration` and `last changed` events, the status list (hold, redemption period, pending delete), the registrar's name.
- **Alerts** at 30, 14, 7 and 1 days before expiry. Zoho's help has a whole section on what breaks when a domain expires [V]; telling the customer in time is the cheapest fix there is.
- **Re-registration.** If the `registration` date is later than the time the tenant verified the domain, or the domain disappeared from its parent zone and came back, set `fresh_challenge_required`. Outbound stops until the one-time challenge of section 4.2 passes.
- **DNS-only signals** for registries without RDAP: NXDOMAIN from the parent; name servers switched to a registrar's parking or "expired" servers; the zone's content replaced wholesale.

### 7.5 Block lists and reputation

| Subject | Lists and signals | Cadence |
|---------|-------------------|---------|
| The customer's domain | Domain block lists (Spamhaus DBL, SURBL, URIBL [R]); DMARC aggregate reports, which the service already receives | Daily, and when a bounce names a list |
| The sending IP addresses (the operator's, or the self-hoster's one) | IP block lists (Spamhaus ZEN, Barracuda, SpamCop, and so on [R]) | Hourly for operators; at start-up and daily for a self-host |

Mechanics and rules:

- A block list is queried as `<reversed address or domain>.<list zone>`; an A answer in `127.0.0.0/8` means listed. "IPv4-based DNSxLs MUST contain an entry for 127.0.0.2 for testing purposes" and "MUST NOT contain an entry for 127.0.0.1" [V: RFC 5782 section 5]. Test both before trusting any list: a dead list that answers for everything, or for nothing, is common.
- **Spamhaus's terms** [V: https://www.spamhaus.org/blocklists/dnsbl-fair-use-policy/]: the public mirrors are free only for "non-commercial use by small and medium sized organisations"; queries must come "from a recursive resolver run on your own network or from a public resolver which supports ECS"; "Queries originating from large shared hosting environments are not accepted", for which the remedy is a free Data Query Service key; commercial use needs a subscription.
  - A hosted operator needs the paid feed.
  - The Docker image should use its own resolver for these lookups and offer a setting for a query key.
  - Spamhaus answers blocked queries with special `127.255.255.x` codes [R]. Treat any answer outside the list's documented codes as "could not check", never as "listed".
- **When the domain is listed**: alert the admin, cap that domain's outbound rate, and look for a compromised mailbox. **When an IP is listed**: an operator alert; move traffic.
- Larger reputation feeds (Google Postmaster Tools, Microsoft SNDS, Yahoo's complaint loop) are operator-level integrations for later [R]. Google's published thresholds are worth showing admins now: keep the spam-complaint rate below 0.3%, and bulk senders (5,000 or more messages a day to Gmail) must have SPF, DKIM and DMARC [V: https://support.google.com/a/answer/81126].

---

## 8. Timers and thresholds in one place

All values are proposals and should be configuration.

| Item | Value |
|------|-------|
| Record TTL the instructions suggest | 3600 s |
| MX TTL suggested around a migration | 300 s |
| Direct query timeout and retries | 3 s, 1 retry |
| EDNS payload size | 1232 |
| CNAME hop limit | 8 |
| Queries per name-server address | 10 per second |
| Manual Verify | 1 per domain per 10 s; 30 per tenant per hour |
| Pending polling | 15 s to 5 min in the first hour; 15 min to 72 h; hourly to 14 days |
| Full re-check of a verified domain | Every 6 h |
| SOA serial poll | Every 15 min |
| Failures before an alert | 2, five minutes apart |
| Failures before a state change | 3, over at least 1 hour |
| Outbound suspended after ownership loss | 72 h |
| Domain released after ownership loss | 30 days |
| One-time challenge lifetime | 7 days |
| DKIM rotation period | 180 days (30 to 365); 365 for manually managed domains |
| DKIM pre-publication | 48 h |
| DKIM retirement (old key stays published) | 14 days, then `p=` for 7 days |
| DMARC stage 0 minimum | 30 days, 14 of them with reports, 98% aligned |
| DMARC stage 1 minimum | 14 days |
| MTA-STS `testing` minimum | 14 days at `max_age` 86400 |
| MTA-STS `enforce` | `max_age` 604800 for 30 days, then 1209600 |
| MTA-STS wind-down after removal | `mode: none`, `max_age` 86400, served for the longest `max_age` previously served |
| Certificate renewal | When ARI says so; otherwise at two thirds of the lifetime |
| RDAP poll | Weekly; daily within 30 days of expiry |
| Expiry warnings | 30, 14, 7, 1 days |
| HTTP fetch limits (policy files and similar) | 64 KB, 10 s, no redirects |

---

## 9. Server-side prerequisites for a self-hosted instance

Sections 4 and 5 prove that the customer's zone is right. They do not prove that the box can receive or send mail. For the hosted operator these are operations problems, solved once. For someone who runs the published Docker image they are the first thing that goes wrong, and the setup check has to cover them.

mail.md section 9.1 already fixes the frame, and this section keeps it:

- Three mail modes: **`sandbox`** (the quick-start default; nothing leaves the machine), **`relay`** (outbound through one authenticated smarthost) and **`direct`** (a full MTA).
- A preflight, `kin doctor mail`, with eight items: outbound 25, PTR and EHLO, block lists, clock, a validating resolver, inbound reachability with the real client address, certificates, IPv6 PTR.

What follows turns those eight items into rubric rows in the format of section 5.6, adds the checks mail.md does not list, and records the platform facts the messages depend on. The DNS publication modes of section 4.1 (`delegated`, `inline`) are a separate axis from these mail modes. A self-hoster normally runs `inline` with mail mode `relay` or `direct`.

### 9.1 One name for the box: hostname, A and AAAA, PTR, EHLO, certificate

Every receiver-side rule about the sending host comes down to one name, here `{mx}` (for example `mail.example.org`), that is consistent in six places:

| # | Where | Must hold | Source |
|---|-------|-----------|--------|
| 1 | `{mx}` A and AAAA | The box's public addresses. No CNAME at `{mx}` if it is also an MX target (RFC 2181 section 10.3). | [V] RFC 2181 |
| 2 | PTR of each egress address | Exactly one PTR, naming `{mx}`. M3AAWG's August 2026 sender BCP asks for one PTR per IP address, matching forward DNS (as summarised in mail.md 3.2). Gmail: "The sending IP address must match the IP address of the hostname specified in the Pointer (PTR) record"; failures come back as 4.7.23 or 5.7.25. | [V] mail.md 3.1, 3.2 |
| 3 | The EHLO argument | `{mx}`. RFC 5321 section 4.1.4: the client "MUST, if possible, ensure that the domain parameter to the EHLO command is a primary host name". The same section says a server "MUST NOT refuse to accept a message" only because the name does not match the address, but large receivers apply their own PTR rules on top. | [V] `rfc5321.txt:2474-2488` |
| 4 | SPF for the HELO identity | `{mx}. TXT "v=spf1 a -all"`, as mail.md section 6.2 publishes for the operator's hosts. RFC 7208 recommends checking the HELO identity as well. | [V] mail.md 6.2; [R] RFC 7208 section 2.3 |
| 5 | MX of every hosted domain | Points at `{mx}` (single-box), section 4.3. | [P] |
| 6 | TLS certificate | Publicly trusted, valid for `{mx}`, presented on port 25 (STARTTLS) and 465. The MTA-STS policy's `mx:` lines name `{mx}`, so senders that enforce MTA-STS check exactly this certificate. With DANE, the key also matches the published TLSA `3 1 1`. | [V] RFC 8461 section 4.1; section 4.9 |

**Who sets the PTR.** The owner of the IP address, not the customer's DNS host, so the instructions depend on the platform. [V] marks the pages fetched today.

| Platform | How the PTR is set | Conditions | Source |
|----------|-------------------|------------|--------|
| AWS EC2 | Reverse DNS on an Elastic IP, in the console or with the port-25 request form | "you must set a corresponding forward DNS record (record type A) that resolves to an Elastic IP address in your account"; GovCloud only through Support | [V] https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/Using_Elastic_Addressing_Reverse_DNS.html , https://repost.aws/knowledge-center/ec2-port-25-throttle |
| Azure | The `ReverseFqdn` property of the public IP | Azure "only allows you to create a reverse DNS record if a forward DNS lookup resolves to the same public IP address" or to a name in the same subscription; "currently supports reverse DNS only for public IPv4 address resources"; not for App Service | [V] https://learn.microsoft.com/en-us/azure/dns/dns-reverse-dns-for-azure-services |
| Google Cloud | A custom PTR on the VM's primary network interface | Domain ownership must be verified first; IPv6 PTR only on a dual-stack or IPv6 subnet; not for load-balancer front ends | [V] https://cloud.google.com/compute/docs/instances/create-ptr-record |
| DigitalOcean | The Droplet's name becomes its PTR; name the Droplet `{mx}` | Moot for direct mail: ports 25, 465 and 587 are blocked (9.2) | [R] |
| Hetzner | rDNS per address in the console or API | | [R] |
| Home connections | Usually a generic name set by the ISP and not editable on consumer plans; often listed in Spamhaus PBL | Use `relay` mode | [R] |

### 9.2 Port 25: which platforms block it

The quotations are from the providers' own pages, fetched on 2026-11-22.

| Platform | Outbound 25 by default | Other ports | How to lift it | Source |
|----------|------------------------|-------------|----------------|--------|
| AWS EC2 and Lambda | Blocked. "Traffic over port 25 is blocked to public IPv4 addresses and IPv6 addresses"; "AWS blocks outbound traffic on port 25 for all EC2 instances and Lambda functions on elastic network interfaces" | Not restricted | Request form, per Region, up to 48 hours. A Lambda function must first be attached to a VPC with a NAT gateway. "AWS doesn't block inbound traffic on the Network Load Balancer." | [V] https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-resource-limits.html , https://repost.aws/knowledge-center/ec2-port-25-throttle |
| AWS Lightsail | Blocked | | Request through AWS | [R] (the fetched page was empty) |
| Azure VMs | Blocked, except in Enterprise Agreement and MCA-E subscriptions. Enterprise Dev/Test: blocked, removable through a portal diagnostic | 587 to authenticated relays "isn't restricted in Azure, regardless of the subscription type" | Change subscription type. PaaS: only App Service or Functions with VNet integration, or ASE v3 | [V] https://learn.microsoft.com/en-us/troubleshoot/azure/virtual-network/troubleshoot-outbound-smtp-connectivity |
| Google Cloud | Blocked "when the destination is external to your VPC network"; "some projects do not have this restriction" | 465 and 587 unrestricted | None documented | [V] https://docs.cloud.google.com/compute/docs/tutorials/sending-mail |
| DigitalOcean Droplets | **"SMTP ports 25, 465, and 587 are blocked on Droplets ... This block applies to all Droplets by default and includes traffic passing through a Reserved IP address"** (last verified 7 April 2026) | 465 and 587 blocked too | None offered; DigitalOcean recommends a third-party e-mail service | [V] https://docs.digitalocean.com/support/why-is-smtp-blocked/ |
| Hetzner Cloud | "we block ports 25 and 465 by default on all cloud servers" | 587 open | A limit request once the account is a month old and the first invoice is paid; "case-by-case" | [V] https://docs.hetzner.com/cloud/servers/faq/ |
| Akamai (Linode) | Restricted on ports 25, 465 and 587 "for some new accounts created after November 5th, 2019" | Same ports | Support ticket | [V] https://techdocs.akamai.com/cloud-computing/docs/send-email |
| Vultr | Blocked "on all new Vultr Compute Instances" | 465 and 587 usable | Support ticket | [V] https://docs.vultr.com/support/products/compute/why-is-smtp-blocked |
| Scaleway | "remote SMTP ports (25, 465, and 587) are blocked" | Same ports | Tick "Enable SMTP" in the security group, after identity verification | [V] https://www.scaleway.com/en/docs/instances/how-to/send-emails-from-your-instance/ |
| Oracle Cloud | Tenancies created after 23 June 2021 cannot send to TCP 25 on the internet | | Service-limits request | [V] OCI "VCN Troubleshooting" page, section "Outbound SMTP Is Blocked" |
| OVHcloud | No default block found; port 25 of a server is blocked at network level when the anti-spam system sees spam from it | | Unblock procedure on the same page | [V] https://docs.ovhcloud.com/en/guides/bare-metal-cloud/dedicated-servers/antispam-best-practices |
| Home ISPs | Outbound 25 commonly blocked; inbound often blocked; addresses dynamic and on policy lists; carrier-grade NAT makes inbound impossible | | Business plans sometimes | [R] |

Consequences for the image [P]:

1. On any platform in this table, the first-run wizard proposes `relay` mode unless `host.out25` passes.
2. `relay` mode must allow port 2525 or an HTTPS sending API as the relay transport. On DigitalOcean, Linode new accounts and Scaleway the usual 465 and 587 are blocked as well. cloud.md reaches the same conclusion and lists relays that accept 2525 (Postmark: "25, 2525, or 587"; Mailgun: "25, 465, 587, and 2525") [V cloud.md 2.5]. An HTTPS-API relay is an adapter behind the same `relay` trait.
3. A relay reads every outbound message, which is in tension with R14. cloud.md 2.5 proposes an **egress node** instead: a second small VM on a provider that allows port 25, running the same image in `direct` mode with `--roles egress`. The `host.*` rows that concern sending (`host.ptr`, `host.fcrdns`, `host.helo`, `host.out25`, `host.dnsbl`, `host.ipv6`) then run on the egress node, and the main box reports them as its own.
4. Inbound 25 is usually open on clouds [R; AWS NLB statement V], so `relay` mode can still receive directly when the box has a public address. cloud.md finding 5 recommends receiving on IPv6 but sending on IPv4 only, because IPv6 PTR records are a support case on AWS, unavailable on Azure, and DigitalOcean blocks SMTP over IPv6 [V cloud.md]; `host.ipv6` enforces that default.
5. The messages name the platform when the address belongs to a known cloud (detected from the probe's view of the address, 9.5, or from the instance metadata service when the operator allows it) and link the lift procedure.

### 9.3 The rubric: `host.*` checks

Same conventions as section 5.6. `sandbox` mode reports every row as `skipped`.

| ID | Pass | Warn | Fail | Message and fix |
|----|------|------|------|-----------------|
| `host.mode` | | | | Info: "Mail mode: {mode}. {explanation}" (`sandbox`: "nothing leaves this machine"; `relay`: "outgoing mail goes through {relay}") |
| `host.public_ip` | Configured public address equals the address the probe saw (9.5) | No probe run; or behind NAT with a port forward | Configured address is private (RFC 1918, CGNAT, ULA) in `direct` mode | Fail: "This server's address {ip} is private. Mail servers on the internet cannot reach it. Set `public_ipv4` to the address the internet sees, or use relay mode." |
| `host.name` | `{mx}` is a name with A (and AAAA if IPv6 is on) equal to the public addresses | Only one address family matches | No A record, a CNAME, or an address that is not this box | "The host name {mx} resolves to {found}, but this server's public address is {ip}. Add `{mx}. A {ip}` at your DNS host." |
| `host.ptr` | Each egress address has exactly one PTR | Two or more PTR records | None | "The address {ip} has no reverse DNS (PTR) record. Large receivers, Gmail among them, refuse mail from such addresses (error 4.7.23 or 5.7.25). Set the reverse DNS of {ip} to {mx} at {platform}: {how}." |
| `host.fcrdns` | PTR name resolves back to the address (`mail-auth` `verify_iprev` returns `Pass`) | | `Fail` or `PermError` | "The reverse DNS of {ip} is {ptr}, but {ptr} does not resolve back to {ip}. Make {ptr} point to {ip}, or change the reverse DNS to {mx}." |
| `host.helo` | EHLO name = PTR name = `{mx}`, and `{mx}` has `v=spf1 a -all` | SPF for `{mx}` missing | EHLO name differs from the PTR name | "This server introduces itself as {helo}, but its address resolves to {ptr}. Set `smtp.hostname = {ptr}` or change the reverse DNS." |
| `host.ipv6` | IPv6 egress off, or on with AAAA, PTR and SPF `ip6:` coverage | | IPv6 egress on without a PTR | "Outgoing mail over IPv6 from {ip6} has no reverse DNS. Gmail refuses such mail. Turn IPv6 sending off (`smtp.ipv6_egress = false`) or set the PTR." (mail.md 3.2: 550-5.7.1 IPv6 rule [V]) |
| `host.out25` | TCP 25 to two configured well-known MX hosts returns `220` within 10 s | One of two | Timeout on both (blocked); or `554` banner (address refused) | Timeout: "Outgoing connections on port 25 are blocked here. {platform_note} Use relay mode, or ask {platform} to lift the block: {link}." Banner 554: "{peer} refuses connections from this address: '{banner}'. Check block lists (`host.dnsbl`)." |
| `host.relay` (relay mode) | Connects to the relay on its port, TLS, AUTH accepted | | Any step fails | "Cannot log in to the relay {relay}:{port}: {step} failed ({detail})." No message is sent. |
| `host.in25`, `host.in465`, `host.in443`, `host.in80` | The probe connected from outside and read the expected banner or handshake | Not tested (probe off) | Probe could not connect | "Mail servers cannot reach this server on port 25 from the internet ({detail}). Open port 25 in {firewall} and forward it to this machine." For 80 and 443: "Certificates cannot be issued for {names}." |
| `host.client_ip` | The probe's own address appears as the client address in the session log | | A private or bridge address appears instead | "Connections reach the mail service as if from {seen}, not from their real address. SPF, block-list and rate-limit checks would be wrong, and a 'trusted network' rule would turn this server into an open relay. Run the container with `network_mode: host`, or send PROXY protocol v2 from your front proxy." (mail.md 9.2 [V]) |
| `host.open_relay` | Every relay attempt by the probe is refused at RCPT with 5xx | | Any attempt is accepted | Critical. "This server accepted mail for {target} from the internet without a login. It is an open relay and will be abused within hours. Outgoing mail is stopped until this is fixed." The test set is mail.md's T2: `<x@probe-domain>`, `<x%probe-domain@{domain}>`, `<@{domain}:x@probe-domain>` [V mail.md 7]. The target is the probe's own domain, so an open relay delivers the test to the probe and to nobody else. |
| `host.starttls` | `STARTTLS` advertised on 25 and the handshake succeeds from outside with TLS 1.2 or 1.3 | | Not advertised, or the handshake fails | "Port 25 does not offer encryption. Gmail rejects mail sent without TLS (4.7.29 / 5.7.29) and senders using MTA-STS will not deliver here." |
| `host.cert` | Chain to the Web PKI roots, name matches `{mx}`, more than 14 days left; key matches TLSA if TLSA exists | 14 days or fewer left; TLSA lists only the next key | Expired, wrong name, self-signed in `direct` mode, or no TLSA matches | "The certificate for {mx} {problem}. {fix}" Fix for no certificate: "Allow ports 80 or 443 from the internet so one can be issued, or give a DNS API token." |
| `host.caa` | No CAA, or CAA permits the configured CA | | CAA forbids it | "The CAA record on {name} allows only {cas}. Certificates for {mx} come from {ca}. Add `{zone}. CAA 0 issue \"{ca_domain}\"`." In `inline` mode this also covers `mta-sts.{domain}` (no CNAME, so the customer's CAA applies; section 4.7). |
| `host.dnsbl` | No configured list lists an egress address | Listed on an informational list, or the list could not be queried | Listed on a blocking list | "{ip} is listed by {list} ({reason}). {list_specific_fix}" PBL: "This address range is marked as not meant to send mail directly. Use relay mode." |
| `host.resolver` | The validating view returns `Secure` for a signed test name and `Bogus` for a deliberately broken one | | Signed name not `Secure`, or the broken one resolves | "DNS answers here are altered or not checked ({detail}). DNSSEC and DANE are disabled until this is fixed. If your network forces DNS through its own resolver, allow outbound DNS (UDP and TCP 53)." |
| `host.dns53` | A query to a root server address returns an authoritative referral | | Answers come back but not from the root (interception) | Same message as `host.resolver`. Section 5's authoritative view cannot work behind DNS interception. |
| `host.clock` | Offset under 5 s against two NTP servers | 5 to 60 s, or only an HTTPS `Date` comparison was possible (one-second resolution) | Over 60 s | "This server's clock is off by {offset}. Signed mail, sign-in tokens and DNSSEC checks depend on it. Fix time synchronisation on the host (the container uses the host's clock)." |
| `host.reputation` | | | | Info: "This address started sending {days} days ago. New addresses are throttled by large receivers for about six weeks (M3AAWG). Keep volume low at first." |
| `host.loop` (optional) | A test message sent to the probe's mailbox arrives with SPF, DKIM and DMARC `pass` and TLS 1.2+ | Arrived with a non-`pass` result | Did not arrive in 10 minutes | "The test message reached the outside world {result}. {detail}" This is product.md 5.7's "end-to-end test" differentiator. |

Thresholds behind the choices:

- **Clock.** 5 s is mail.md's threshold. Things that break with a wrong clock: Kith access tokens (JWT `exp` and `nbf`), DKIM `t=` (RFC 6376: "Implementations MAY ignore signatures that have a timestamp in the future" [V `rfc6376.txt:1320`]) and `x=`, DNSSEC signature validity windows (a clock hours off turns fresh signatures bogus) [R], certificate `notBefore`. Measure with a 48-byte SNTP request (RFC 4330) to two configurable servers. Fall back to the `Date` header of two HTTPS responses where UDP 123 is filtered.
- **Block lists.** Query from the embedded recursive resolver, never through a public resolver. That is what Spamhaus's terms require of free use ("from a recursive resolver run on your own network") [V, section 7.5]. Test `127.0.0.2` before trusting a list and treat unexpected codes as "could not check", as section 7.5 says. Defaults: Spamhaus ZEN and SpamCop as blocking lists, others informational; the operator can add a Spamhaus DQS key [R for the list names].
- **Well-known MX targets for `host.out25`.** Configurable. By default two large receivers' MX hosts. The probe reads the banner, sends `EHLO` and `QUIT`, at most once per start-up and per manual run. Never `MAIL FROM`.

### 9.4 Developer mode

`sandbox` is mail.md's quick-start default. For the domain machinery it means:

- Special-use names are accepted (`.test`, `.localhost`, `.invalid`, `.internal`, `example.*`), which section 4.2 otherwise refuses. Banner: "Developer mode: these domains are not reachable from the internet."
- Every `host.*` row is `skipped`, and the DNS rubric runs against whatever the configured resolver says.
- The address filter of section 5.4 stays on, with one exception the operator names explicitly: `dns.allow_private_servers = ["10.0.0.53"]`. That lets a compose file ship a small authoritative server (Knot or hickory-server) holding the demo zone, so the whole setup check, green ticks included, can be shown on a laptop.
- Certificates are self-signed. No ACME account is created.
- Leaving `sandbox` for `relay` or `direct` runs `kin doctor mail` and refuses the switch while any `fail` remains. `--force` exists, is logged, and shows a permanent banner.

### 9.5 The connect-back probe

`host.in*`, `host.client_ip`, `host.open_relay`, `host.starttls` (outside view) and `host.loop` need a vantage point outside the box. Nothing inside the container can tell whether port 25 is reachable from the internet. Mailcow already relies on an outside service for less: it learns its own address from `ip4.mailcow.email` (inspiration.md 3.4 [V]).

Proposal [P]:

| Property | Design |
|----------|--------|
| What it is | A small stateless service, `kin-probe`, run by the project and by any operator who wants one. The instance config names the probe; the default is the project's, and `none` is allowed. |
| Request | `POST https://probe4.{project}/v1/check` and `probe6` for IPv6, with `{ "ports": [25, 465, 443, 80], "relay_test": true, "nonce": "..." }`. No account. |
| Who it connects to | **Only the source address of the HTTPS request**, and only to ports from a fixed list. It never takes a target from the request body, so it cannot be used as a port scanner or to attack a third party. |
| What it does | Reads the SMTP banner; EHLO; STARTTLS; records the certificate chain; runs the relay attempts (RCPT only, then `RSET` and `QUIT`, except that an accepted relay test continues to DATA so the probe can prove delivery); TLS handshake on 443; HTTP request for `/.well-known/kin-probe/{nonce}` on 80. |
| Answer | The address it saw (which is also public-IP discovery), per-port results, the certificate chain, relay outcome, timings. Signed with the probe's key so a man in the middle cannot fake a pass. |
| Loop test | Optional. The probe issues a one-time address `loop-{nonce}@{probe domain}`; the instance sends a test message to it; the probe answers the poll with the Authentication-Results it computed (with `mail-auth`). |
| Limits | 10 checks per source address per hour; 30 s total. Logs keep the source address for 24 hours, for abuse handling only. |
| Privacy | The probe learns that an address runs Kin and which host name it uses. That is why it is opt-in: the first-run wizard asks, with the default probe's operator named. |

The strongest alternative is to tell the admin to test from another machine (`nc -v {mx} 25`, an online port checker). It loses because most first-time self-hosters do not have a second network to test from, and the open-relay test in particular should never be left to a manual step.

### 9.6 Mapping to mail.md's preflight

| mail.md 9.1 item | Rows here |
|------------------|-----------|
| 1. Outbound 25 returns 220 | `host.out25` (or `host.relay`) |
| 2. PTR, forward confirmation, EHLO name | `host.ptr`, `host.fcrdns`, `host.helo`, `host.name` |
| 3. Block lists | `host.dnsbl` |
| 4. Clock offset under 5 s | `host.clock` |
| 5. Validating resolver | `host.resolver`, `host.dns53` |
| 6. Inbound 25, 465, 443 with the real client address | `host.in*`, `host.client_ip`, `host.public_ip` |
| 7. Certificates for the MX host name and the MTA-STS host | `host.cert`, `host.caa`, and `sts.certificate` (section 5.6) |
| 8. IPv6 egress PTR | `host.ipv6` |
| Added here | `host.open_relay`, `host.starttls`, `host.loop`, `host.reputation`, `host.mode` |

`kin doctor mail` on the command line and `Host/check` in the API (section 11) run the same code and return the same result objects as the domain checks, so the admin console shows server health and domain health in one list.

---

## 10. Rust building blocks

Section 2.3 lists versions. This section says which API does which job, what each crate leaves undone, and what Kin writes itself. Facts marked [V] come from source files fetched today at the tags named (hickory-dns `v0.26.3`; `mail-auth` `main`, which is 0.16.0-pre, one minor ahead of the 0.15.1 release; instant-acme and rustls-acme READMEs and `lib.rs`). No code was compiled.

### 10.1 One engine, three views

| View (section 5.1) | Crate and type | Settings | Why this type |
|--------------------|----------------|----------|---------------|
| Authoritative, one name server at a time | `hickory-net` 0.26.3: `UdpClientStream::builder(addr, provider).with_timeout(Some(3 s)).with_max_retries(1).build()`, wrapped by `Client::from_sender(stream)`; TCP with `TcpClientStream::exchange(addr, None, timeout, None, provider)` [V: `crates/net/src/udp/udp_client_stream.rs:50,423-434`, `crates/net/src/tcp/tcp_client_stream.rs:50-69`, `crates/net/src/client/mod.rs:105-116`] | A hand-built `DnsRequest`: recursion desired off, EDNS payload 1232 with the DO bit, one question | A `Resolver` caches, merges servers and hides the header. The checker needs the raw answer from each server: AA, TC, RCODE, authority section, TTLs. `hickory-client` is discontinued and `hickory_net::client` replaces it (section 2.3). |
| Public | `hickory-resolver` 0.26.3 `Resolver::builder_with_config(ResolverConfig::tls(&CLOUDFLARE), provider)` and the same with `QUAD9` [V: `config.rs:86`, constants at `config.rs:945-973`, `resolver.rs:120`] | `options_mut().cache_size = 0` (the point is to see the public resolver's cache, not ours), `validate = true` | Remaining TTLs come back from the public resolver, which gives the "will catch up in N minutes" message of section 5.2 step 9. |
| Validating | `hickory-resolver` with feature `recursor`: `Recursor::new(&root_hints, DnssecPolicy::ValidateWithStaticKey(DnssecConfig::default()), None, options, provider)`, then `resolve(query, Instant::now(), true)` returning a `Message` [V: `recursor/mod.rs:142-180, 342-375, 697-760`] | `RecursorOptions.deny_server` = the extended list in 10.6; `recursion_limit` 24 (default) | Validates from the root itself, so a Docker host behind any resolver, honest or not, still gets a correct verdict. Every returned `Record` carries `proof` (`is_secure()`, `is_insecure()`, `is_indeterminate()`) [V: `resolver.rs:850,877`; `recursor/mod.rs:473`]. |

Sketch of the authoritative query, with the names verified above and the message-building calls left as prose:

```rust
use hickory_net::{client::Client, udp::UdpClientStream, runtime::TokioRuntimeProvider};

async fn ask(server: SocketAddr, name: Name, rtype: RecordType) -> Result<ServerAnswer, NetError> {
    let stream = UdpClientStream::builder(server, TokioRuntimeProvider::default())
        .with_timeout(Some(Duration::from_secs(3)))
        .with_max_retries(1)
        .build();
    let (client, bg) = Client::<TokioRuntimeProvider>::from_sender(stream);
    tokio::spawn(bg);
    // Build a DnsRequest: one Query(name, rtype), recursion_desired = false,
    // EDNS0 with max payload 1232 and the DNSSEC OK bit; send with DnsHandle::send.
    // If the response has TC set, repeat over TcpClientStream::exchange(...).
    // Return header flags, rcode, answers, authority, additionals and the elapsed time.
    todo!()
}
```

**DNSSEC details that matter** [V unless marked]:

- Trust anchors: hickory-proto 0.26.3 bundles both root keys, `20326` (KSK-2017) and `38696` (KSK-2024) (`crates/proto/src/dnssec/trust_anchor.rs:31-32,173-177`). The root key roll-over therefore does not break validation. There is no RFC 5011 automatic update ("TODO RFC5011", `recursor/mod.rs`), so a future root key needs a new release of the image. `DnssecConfig.trust_anchor` takes a file for operators who manage their own.
- NSEC3: `nsec3_soft_iteration_limit` (above it: insecure) and `nsec3_hard_iteration_limit` (above it: bogus) are settable (`recursor/mod.rs:748-760`). Keep the defaults; RFC 9276 asks for zero extra iterations.
- The 0.26.2 security release fixed forged proofs of non-existence and work bombs (section 2.3). Pin `>= 0.26.3` in `Cargo.toml` and in `cargo-deny`.
- Unbound remains the fallback (decision 14). The engine already speaks to resolvers through a trait, so swapping is a configuration change.

### 10.2 Parsing mail-authentication records with `mail-auth`

`mail-auth` (Apache-2.0 OR MIT) parses one TXT record with `TxtRecordParser::parse(&[u8])`, character strings already joined [V: `src/dns/txt.rs:61-71`]. That is the entry point for the checker: it feeds records fetched by its own engine, one at a time.

| Record | Type in `mail-auth` [V] | What the checker still has to do itself |
|--------|-------------------------|-------------------------------------------|
| SPF | `spf::SpfRecord { directives: Box<[Directive]>, exp, redirect, ra, rp, rr }`; `Directive { qualifier, mechanism }` (`src/spf/mod.rs:151-271`) | (1) **Count the records.** The default `parse_records` "returns the first record that parse accepts" (`src/dns/txt.rs:82-91`), and neither `SpfRecord` nor `DmarcRecord` overrides it, so two SPF records would not show as an error. Call `parse` per record. (2) **Static cost analysis**: per-include lookup counts and void lookups. The verifier stops after 10 lookups or 20 seconds (`LookupLimit`, `src/spf/verify.rs:745-765`); no void-lookup counter appears in `verify.rs` on `main`, so `spf.void` is the checker's own. (3) **Merging**: keep the customer's original terms and order, which needs a term tokenizer over the raw text, not a re-serialised `SpfRecord`. |
| SPF evaluation | `MessageAuthenticator::verify_spf(SpfParameters::mail_from(ip, ...))` | Used for `spf.authorises`, with the engine's answers pre-loaded through `DnsCache` so the result reflects the authoritative view. |
| DKIM key | `dkim::DomainKey { p, f }`. `DomainKey` does override `parse_records` and sets a `R_MULTIPLE_RECORDS` flag when a selector has several records (`src/dkim/parse.rs:319-331`) | RSA modulus length for `dkim.N.strength`; byte comparison of the published key with the server's key for `dkim.N.key`; truncation detection. |
| DMARC | `dmarc::DmarcRecord { adkim, aspf, fo, np, p, psd, rua: Vec<Uri{uri, max_size}>, ruf, sp, t }` (`src/dmarc/mod.rs:45-79`) | Removed tags (`pct`, `rf`, `ri`) are not fields, so the linter for `dmarc.syntax` needs its own tag tokenizer. Count records per `dmarc.single`. External `rua` authorisation lookup (RFC 9990 section 4). |
| MTA-STS TXT | `MtaStsRecord { id }`; "Parsing requires a `v=STSv1` tag and an `id` tag; other tags are ignored" (`src/mta_sts.rs:23-33`) | Count records (RFC 8461: exactly one). |
| MTA-STS policy file | None. `mail-auth` parses only the TXT records | Kin's own parser for the RFC 8461 section 3.2 `key: value` body (`version`, `mode`, `mx`, `max_age`), about a hundred lines, with the 64 KB cap and the `mx` pattern rules of section 4.7. |
| TLS-RPT | `TlsRptRecord { rua: Vec<ReportUri> }`, `ReportUri::{Mail, Http}`; requires `v=TLSRPTv1` first and at least one `mailto:` or `https:` URI (`src/mta_sts.rs:36-58`) | Count records. |
| iprev (PTR, forward confirmation) | `MessageAuthenticator::verify_iprev(ip)` returning `IprevResult::{Pass, Fail, TempError, PermError, None}` (`src/iprev.rs:37-110`) | Used by `host.fcrdns`. |
| DNSSEC status | `DnssecStatus::{Secure, Insecure, Bogus, Indeterminate}` on every `RecordSet`, but "The built-in backends do not validate DNSSEC and always report `Indeterminate`" (`src/dns/mod.rs:140-158`) | Fill `mail-auth`'s `DnsCache` from the validating view so DMARC and DKIM evaluations see the real status. |

The browser build: `mail-auth` compiles to WebAssembly with `--no-default-features --features dns-doh,rust-crypto` [V: README]. The web client can parse and lint a record while the admin types it, and run a DoH lookup for instant feedback. The server's verdict is the one that counts, because DoH from a browser sees one public resolver's cache.

### 10.3 ACME: which challenge works when the customer only adds a CNAME

The customer publishes `mta-sts.{domain} CNAME sts-web.{key}.{hz}` (and perhaps `autoconfig`, `ua-auto-config`, `mail`), and the service needs a publicly trusted certificate for exactly that name (RFC 8461 section 8.2 [V]).

| Challenge | Works with only the CNAME? | Conditions | Source |
|-----------|---------------------------|------------|--------|
| HTTP-01 | **Yes.** "It allows hosting providers to issue certificates for domains CNAMEd to them." | Port 80 at the CNAME's final address answers `/.well-known/acme-challenge/<token>`; Let's Encrypt follows up to 10 redirects, to ports 80 and 443 only, and validates from several vantage points. No wildcards. | [V] https://letsencrypt.org/docs/challenge-types/ (updated 12 February 2026) |
| TLS-ALPN-01 | **Yes**, for the same reason: the CA connects to the address the name resolves to | TCP 443, ALPN `acme-tls/1`, SNI exactly the name, a self-signed certificate with the **critical** `acmeIdentifier` extension holding the SHA-256 of the key authorisation; TLS 1.2 or higher. Fails if TLS is terminated in front of Kin (a cloud load balancer, a CDN, a proxied Cloudflare record). | [V] `rfc8737.txt` sections 3 and 4; Let's Encrypt page above |
| DNS-01 | **No**, unless the customer also delegates `_acme-challenge.mta-sts.{domain}` (a CNAME into `{hz}`). One more record per host name. | Needed only for wildcard names | [V] Let's Encrypt page: "you can use CNAME records or NS records to delegate answering the challenge" |
| dns-account-01 | No, same reason; but the delegation is per ACME account: `"_" base32(SHA-256(<ACCOUNT_URL>)[0:10]) "._acme-challenge"`, so it can coexist with the customer's own ACME setup | Draft `-05`, in IESG Evaluation | [V] `draft-ietf-acme-dns-account-label-05.txt:255-310` |
| dns-persist-01 | No: a persistent `_validation-persist.{name}` TXT naming the account. Not deployed by Let's Encrypt | Draft `-03` | [V] section 2.1 |

**Recommendation** [P]:

1. **TLS-ALPN-01 first.** Kin terminates TLS itself on 443 for the policy host, so it can answer `acme-tls/1` handshakes from a `rustls` `ResolvesServerCert` that looks at the ClientHello's SNI and ALPN [R for the trait details]. It needs no port 80.
2. **HTTP-01 as the fallback**, and the only option where TLS ends at a load balancer or CDN (an AWS ALB, CloudFront, Azure Application Gateway; the serverless mode of section 12). In those set-ups port 80 must reach Kin.
3. **DNS-01 only for the operator's own names** in `{op}` and `{hz}`, written through `dns-update`, where the operator controls DNS and may want wildcards.
4. **Lock issuance to the operator's account with CAA at the CNAME target** (RFC 8657 [V `rfc8657.txt` sections 3 and 4]):

   ```
   sts.eu.kin.example.  CAA 0 issue "letsencrypt.org; accounturi=https://acme-v02.api.letsencrypt.org/acme/acct/<id>; validationmethods=tls-alpn-01,http-01"
   sts.eu.kin.example.  CAA 0 issue "<fallback CA>; accounturi=<fallback account URL>"
   ```

   Because CAA lookups chase aliases and stop at the first non-empty set (RFC 8659 section 3, re-read today [V]), this set governs every customer name that CNAMEs to the target: no other ACME account can get a certificate for `mta-sts.{customer}` while the CNAME points here, and the customer's own apex CAA is never consulted. It needs a DNS host for the operator's zone that accepts CAA parameters; DigitalOcean DNS does not (cloud.md 2.1 [V cloud.md]).

**Crates.**

| Need | Crate | Verdict |
|------|-------|---------|
| ACME protocol | `instant-acme` 0.8.5: ARI (RFC 9773), profiles, external account binding, key roll-over, revocation, "multiple orders concurrently", P-256 or ML-DSA-44 account keys; `ChallengeType::{Http01, Dns01, TlsAlpn01, DeviceAttest01}` [V: README, `src/types.rs:876-888`] | **Use.** |
| TLS-ALPN-01 challenge certificate | `rcgen` 0.14.10 [V version] with its ACME identifier extension helper [R for the exact function name] | Use. |
| Certificate inspection | `x509-parser` 0.18.1 [V version]; also instant-acme's `x509-parser` feature, which extracts the ARI `CertificateIdentifier` [V README] | Use. |
| All-in-one | `rustls-acme` 0.15.4 and its fork `tokio-rustls-acme` 0.10.0: `AcmeConfig::new(["example.com"])` takes the domain list when the config is built and folds acquisition into one `Incoming` stream; its `acme` module "is incomplete ... and not covered by any stability promises" [V: `src/lib.rs` docs] | Reject for customer names (decision 13). Acceptable for a tiny tool with fixed names, but one engine for all names is simpler. |

**The orchestrator** (Kin's own code, about 1,500 lines [P]):

| State of a host name | Leaves when |
|----------------------|-------------|
| `wanted` | The gate passes: the name belongs to a domain in `verified` (or `lapsing`) state, and the authoritative view shows it resolving to the service right now. |
| `ordering` | An order is created under a per-account token bucket (10.4). |
| `validating` | The challenge is answered. On failure: back off (15 min, 1 h, 6 h) and never retry an identifier more than 4 times an hour, to stay under the CA's limit of 5 failures per identifier per account per hour. |
| `issued` | ARI's suggested window opens; or, without ARI, two thirds of the lifetime has passed. |
| `renewing` | Same as `ordering`, with `replaces` set so the order counts as an ARI renewal. |
| `abandoned` | The gate fails three times in a row (the customer removed the CNAME). The certificate is kept until it expires, and `sts.certificate` reports it. |

Certificates and private keys live in Postgres, encrypted, so any node can serve them and answer challenges. In a cluster one node holds a lease (an advisory lock per host name) on each order.

### 10.4 Certificate-authority limits and what they force

Let's Encrypt, from its rate-limit page (updated 5 August 2026), re-read today [V]:

| Limit | Value | Consequence for Kin [P] |
|-------|-------|-------------------------|
| New orders per account | 300 per 3 hours, refilling one every 36 s; overrides on request | A token bucket in the orchestrator; a hosted operator asks for an override before launch. Without one, onboarding 1,000 domains with three host names each (3,000 orders) takes about 27 hours: 300 at once, then 100 an hour. |
| New certificates per registered domain | 50 per 7 days, **global across all accounts**, refilling one every 202 minutes; overrides on request | The customer's other certificates count too. A customer that issues many certificates for its own subdomains can exhaust the budget and block `mta-sts.{domain}`. The fallback CA covers this, and the message for `sts.certificate` names the cause. The operator's own `{op}` is also one registered domain: give MX and API hosts long-lived names and renew through ARI. |
| Same exact set of identifiers | 5 per 7 days | Never "fix" a failure by re-issuing. Store and reuse. |
| Authorisation failures per identifier per account | 5 per hour; paused after 1,152 consecutive failures | The gate exists so that failures are rare; the back-off above keeps under the hourly limit. |
| New accounts | Refilling one every 18 minutes per IPv4 address; no overrides | One account per operator (plus one at the fallback CA), never one per tenant. |
| Identifiers per certificate | Up to 100 | Kin uses one host name per certificate, so one customer's missing CNAME never blocks another name's renewal. |
| Renewals through ARI | "exempt from all rate limits" | Implement ARI from day one (instant-acme has it). |

Lifetimes are shrinking (section 2.2): default certificates go to 64 days on 10 February 2027 and 45 days on 16 February 2028, and authorisation reuse drops to 10 days and then 7 hours. So every renewal revalidates, and a failed renewal is an early sign that the customer has removed the CNAME; the orchestrator reports it to monitoring (section 7).

A second ACME CA is configured as the fallback and is named in the CAA set above. Google Trust Services and ZeroSSL both offer ACME with external account binding [R]; the choice is the operator's.

### 10.5 Other crates

| Need | Crate | Note |
|------|-------|------|
| DNS-provider APIs and RFC 2136 | `dns-update` 0.6.2 | Section 6.3. Also drives `{hz}`. |
| RDAP | `icann-rdap-client` 1.0.1 (MSRV 1.97.1 [V: sparse index]) | Section 7.4. Its MSRV is higher than hickory's 1.88; it sets the workspace floor if adopted. |
| Public Suffix List | `psl` 2.1.261, re-released daily | `name.public_suffix`. Ship the list in the image and refresh it weekly from the published file. |
| IDNA | `idna` 1.1.0 (UTS-46) | `name.idn`; confusables via `unicode-security`, as mail.md T8 [V mail.md]. |
| Address filters | `ipnet` 2.12.2 | 10.6. |
| Authoritative server, later | `hickory-server` 0.26.3 | For the opt-in DKIM selector zone of section 4.5 and a self-run `{hz}`. Not needed in version 1. |
| SNTP | none chosen | The 48-byte request of RFC 4330 is a few dozen lines; no dependency is needed for `host.clock`. |

### 10.6 The address filter, corrected

Section 5.4 reuses hickory's `RECOMMENDED_SERVER_FILTERS`. Reading the list itself today [V: `recursor/mod.rs:853-880`] shows 22 networks, and a few that matter for a service which connects to addresses that users influence are **missing**:

| Missing network | Why it matters |
|-----------------|----------------|
| `224.0.0.0/4` (IPv4 multicast) | Not a unicast destination; the IPv6 multicast range is in the list, the IPv4 one is not. |
| `198.18.0.0/15` (benchmarking) | Often routed inside data-centre networks. |
| `::ffff:0:0/96` (IPv4-mapped IPv6) | `::ffff:127.0.0.1` and `::ffff:10.0.0.1` reach IPv4 loopback and private space on dual-stack sockets. |
| `64:ff9b::/96`, `64:ff9b:1::/48` (NAT64) | On a NAT64 network these translate to arbitrary IPv4 addresses, private ones included. |
| `2002::/16` (6to4), `2001::/32` (Teredo) | Embed IPv4 addresses. |
| The operator's own networks | The service's own public ranges (its database, metrics, admin endpoints) are public addresses and pass every generic filter. |

Kin's filter is `RECOMMENDED_SERVER_FILTERS` plus these, applied with `RecursorOptions.deny_server`, `ResolverOpts.deny_answers` and before every direct query, HTTP fetch and SMTP probe. Worth proposing upstream.

### 10.7 What Kin writes itself

1. The check engine: three views, the per-server comparison, the rubric, the evidence store (section 5).
2. The record generator for both publication modes, including the SPF merger and the zone-file, JSON and CSV exporters (sections 4 and 6).
3. The SPF static analyser (cost per term, void lookups, the merge).
4. The MTA-STS policy-file parser, policy server and roll-out logic (section 4.7).
5. The DKIM key lifecycle and the `{hz}` writer (section 4.5).
6. The ACME orchestrator (10.3) on top of `instant-acme`.
7. The Domain Connect client: settings discovery, template probe, signed apply URL (section 6.2).
8. The `host.*` checks and the connect-back probe (section 9).
9. The RDAP poller and the block-list client (section 7).

---

## 11. Proposed data model and API

Everything in this section is a proposal [P]. Three rules shape it:

1. **One name per concept everywhere.** The JMAP data type, the GraphQL type, the Cedar entity type and the Postgres table describe the same thing under the same name. Kith already names Cedar resources after GraphQL types: "`<GraphQLType>::"<id>"` object resources. Attributes are the object's scalar fields", with row-level actions `"<Type>.read"` (kith.md 4.1, quoting Kith spec sections 4.2 and 4.5 [V]).
2. **One definition generates both APIs.** Each type is one Rust struct. Derives give it a JMAP property serialiser and a GraphQL object, so the two surfaces cannot drift (requirements R19 reading). The api.md report, still in progress, decides the generator; nothing here depends on its choice.
3. **The setup page is a live view.** Checks finish asynchronously, one record at a time. Results are objects with a state, so they reach the browser through the push channel JMAP already has (EventSource, which is SSE, or WebSocket) rather than through polling.

Nothing in this model is sealed (requirement R14). Every expected record and every check result describes public DNS, and the server must read them to do its job. The secrets are elsewhere: DKIM private keys and DNS-provider credentials live in the key store (Kith's vault or Kin's own, mail.md question 5) and are referenced by id, never stored in these tables.

### 11.1 Entities

| Entity (JMAP / GraphQL / Cedar name) | Table | One row per | Exposed to tenants |
|--------------------------------------|-------|-------------|--------------------|
| `Domain` | `domain` | Claim of a name by a tenant. Two tenants may each have a `pending` row for the same name; only one row per name can be in a holder state. | Yes |
| `DomainRecord` | `domain_record` | Expected resource record (section 4.14), with its latest per-record status | Yes, read-only |
| `DomainCheck` | `check_result` | Latest result of one rubric row (section 5.6) for one domain | Yes, read-only |
| `CheckRun` | `check_run` | One execution of the engine, with a pointer to its evidence | Summary only |
| `DkimKey` | `dkim_key` | Signing key in a selector slot (section 4.5) | Yes, read-only; rotation through a method |
| `DnsCredential` | `dns_credential` | DNS-provider token given by the tenant (section 6.3) | Yes; the secret is write-only |
| `HostCheck` | `check_result` with a host subject | Latest result of one `host.*` row (section 9.3) | Operators only |
| (internal) | `hosted_record` | Record in the operator's zone `{hz}` | No |
| (internal) | `host_certificate` | On-demand certificate for one host name (section 10.3) | Status only, through `sts.certificate` and similar checks |
| (internal) | `dns_write` | Record the service wrote into a customer's zone (section 6.3, rule 4) | Yes, as part of `Domain/plan` |
| (internal) | `domain_event` | Append-only history entry (section 12, R17) | Yes, through a history method |

### 11.2 The domain lifecycle

`Domain.state` holds the lifecycle. What the domain can do now is a separate, derived `capabilities` object (11.3), so "verified, can receive, cannot send yet" needs no extra state.

```
              create
                │
                ▼
   ┌──────── pending ───── 14 days, no proof ──────▶ expired ──restart──┐
   │            │                                                       │
   │   proof on every name server, no other holder                      │
   │            ▼                                                       │
   │        verified ◀──────── proof back ──────────┐                   │
   │            │                                   │                   │
   │   loss confirmed (3 failures over ≥ 1 h)       │                   │
   │            ▼                                   │                   │
   │         lapsing ── 72 h ──▶ suspended ─────────┘                   │
   │            │                    │                                  │
   │   DNS names another tenant,     │ 30 days                          │
   │   confirmed                     ▼                                  │
   │            └──────────────▶ released ◀── admin removes ──(any)     │
   └────────────────────────────────────────────────────────────────────┘
                                                      (restart issues a new token)
```

| From | Event | To | Side effects |
|------|-------|----|--------------|
| (none) | `Domain/set` create | `pending` | Token and `{key}` generated; expected records generated; DKIM keys generated and their public halves written to `{hz}` (harmless before verification: the targets are keyed by `{key}`); polling schedule of section 7.1 starts. No certificate, no MTA-STS policy, no mail yet. |
| `pending` | Ownership `pass` on every authoritative server, no other row in a holder state | `verified` | `verified_at` set; certificates may be ordered; capabilities computed. |
| `pending` | Ownership `pass`, another tenant's row is a holder and DNS no longer proves it | `pending` | The holder's row moves to `lapsing` at once (transfer rule, section 4.2 rule 3). |
| `pending` | The holder's loss is confirmed | `verified` | Same transaction: the old holder's row becomes `released` with reason `transferred`. The unique holder index makes a double holder impossible. |
| `pending` | 14 days without proof | `expired` | Polling stops. |
| `expired` | `Domain/verify` | `pending` | New token; the old one is no longer accepted. |
| `verified` | Ownership failure confirmed: three definite failures (not `error`) spread over at least one hour | `lapsing` | Alert; outbound continues (section 7.3). |
| `lapsing` | Ownership `pass` | `verified` | Alert cleared. |
| `lapsing` | 72 hours | `suspended` | Outbound refused at submission. |
| `suspended` | Ownership `pass` and no fresh challenge outstanding | `verified` | |
| `suspended` | 30 days | `released` | MTA-STS wind-down (section 4.7), then `{hz}` records deleted; certificates abandoned; addresses in the domain stop working and can no longer be used for account recovery. Mail already stored stays with the tenant. |
| any holder state | RDAP shows a new registration date, or the registry status is hold, redemption or pending delete | same state, `freshChallengeRequired = true` | Outbound stops until the one-time challenge passes (section 7.4). |
| any | `Domain/set` destroy | `released` | As for the 30-day release. Inbound for the domain is refused from then on. |

`released` and `expired` are terminal for the row. A later claim, by anyone, is a new row with a new token and a new `{key}`, so nothing left behind in DNS can attach to it.

### 11.3 Capabilities and health

| Capability | Value | Rule (results from section 5.6) |
|------------|-------|---------------------------------|
| `receive` | Boolean | `verified` (or `lapsing`, `suspended`) and `mx.ours` is `pass` (in `external` delivery: always false) |
| `send` | Boolean | **Granted** the first time ownership holds, `spf.authorises` passes, a DKIM slot of each active key passes and `dmarc.present` passes. The DMARC requirement follows mail.md section 3.3 item 1 ("A tenant cannot send until SPF, DKIM and DMARC for its domain verify in public DNS"): Apple asks every sender for a DMARC policy, and Google, Yahoo and Microsoft ask bulk senders [V mail.md 3.1]. **Withdrawn** only by the lifecycle (suspension after 72 hours of lost ownership, a transfer, an outstanding fresh challenge), never by a later SPF, DKIM or DMARC regression, which section 7.3 handles with alerts: outbound stops only when the right to use the name is in doubt. |
| `dmarcStage` | 0 to 3 | Stage of section 4.6 currently published |
| `mtaSts` | `none`, `testing`, `enforce` | Mode currently served, if `sts.*` pass |
| `tlsRpt` | Boolean | `tlsrpt.record` `pass` |
| `dane` | `off`, `available`, `active` | `dane.status` |
| `hardened` | Boolean | `dmarcStage >= 2` and `mtaSts == enforce` and `tlsRpt`. inspiration.md 3.4 proposes the same "hardened" step for the Mailcow-style dialog [V]. |

`health` is the one-word summary of section 5.7: `setup`, `ready`, `ready_with_advice`, `needs_attention`, `at_risk` (camelCase on the JMAP and GraphQL wire: `readyWithAdvice` and so on).

### 11.4 Tables

In the house style of conventions.md section 2.2: tenant id first in every primary key, enumerations as `text` with named checks, `timestamptz`, cross-column invariants as checks, partial indexes with a comment saying who reads them [V conventions.md].

```sql
-- 00NN_domains.sql: custom domains, their expected records, check results and DKIM keys.

CREATE TABLE domain (
    tenant_id        uuid        NOT NULL,
    id               uuid        NOT NULL,
    name             text        NOT NULL,   -- A-labels, lower case, no final dot
    display_name     text        NOT NULL,   -- U-label form, for display only
    state            text        NOT NULL DEFAULT 'pending',
    publication      text        NOT NULL,   -- delegated | inline (section 4.1)
    delivery         text        NOT NULL DEFAULT 'hosted',
    split_relay_host text,
    proof_method     text        NOT NULL DEFAULT 'token',
    proof_label      text        NOT NULL,   -- copied from config at creation; never re-read
    token            bytea       NOT NULL,   -- 32 random bytes; shown base32
    hz_key           text        NOT NULL,   -- 26 base32 characters (section 0)
    fresh_token      bytea,
    fresh_until      timestamptz,
    dmarc_stage      smallint    NOT NULL DEFAULT 0,
    dmarc_target     smallint    NOT NULL DEFAULT 2,
    sts_mode         text        NOT NULL DEFAULT 'none',
    sts_target       text        NOT NULL DEFAULT 'enforce',
    sts_policy_id    text,
    health           text        NOT NULL DEFAULT 'setup',
    caps             jsonb       NOT NULL DEFAULT '{}',  -- section 11.3, recomputed after every run
    dns_host         text,                   -- provider id from the name-server table (section 6.1)
    ns_names         text[]      NOT NULL DEFAULT '{}',
    soa_serial       bigint,
    registrar        text,
    registered_at    timestamptz,
    expires_at       timestamptz,            -- registration expiry, from RDAP
    alert_contacts   text[]      NOT NULL DEFAULT '{}',  -- addresses outside this domain (section 7.2)
    created_at       timestamptz NOT NULL DEFAULT now(),
    verified_at      timestamptz,
    lapsing_since    timestamptz,
    suspended_at     timestamptz,
    released_at      timestamptz,
    release_reason   text,
    next_check_at    timestamptz NOT NULL DEFAULT now(),
    modseq           bigint      NOT NULL,   -- feeds the JMAP state string
    CONSTRAINT domain_pkey PRIMARY KEY (tenant_id, id),
    CONSTRAINT domain_hz_key_key UNIQUE (hz_key),
    CONSTRAINT domain_state_check CHECK (state IN
        ('pending', 'verified', 'lapsing', 'suspended', 'released', 'expired')),
    CONSTRAINT domain_publication_check CHECK (publication IN ('delegated', 'inline')),
    CONSTRAINT domain_delivery_check CHECK (delivery IN ('hosted', 'split', 'external')),
    CONSTRAINT domain_proof_method_check CHECK (proof_method IN ('token', 'kith')),
    CONSTRAINT domain_token_len CHECK (octet_length(token) = 32),
    CONSTRAINT domain_name_form CHECK (name = lower(name) AND right(name, 1) <> '.'
                                       AND length(name) BETWEEN 3 AND 253),
    CONSTRAINT domain_dmarc_stage CHECK (dmarc_stage BETWEEN 0 AND 3 AND dmarc_target BETWEEN 0 AND 3),
    CONSTRAINT domain_sts_mode CHECK (sts_mode IN ('none', 'testing', 'enforce')
                                      AND sts_target IN ('none', 'testing', 'enforce')),
    CONSTRAINT domain_split_host CHECK ((delivery = 'split') = (split_relay_host IS NOT NULL)),
    CONSTRAINT domain_verified_at CHECK (state NOT IN ('verified', 'lapsing', 'suspended')
                                         OR verified_at IS NOT NULL),
    CONSTRAINT domain_released_at CHECK ((state = 'released') = (released_at IS NOT NULL))
);

-- Section 4.2 rule 1: one holder per name, across all tenants.
CREATE UNIQUE INDEX domain_one_holder ON domain (name)
    WHERE state IN ('verified', 'lapsing', 'suspended');
-- One open claim per tenant and name; Domain/set create returns alreadyExists otherwise.
CREATE UNIQUE INDEX domain_one_open_claim ON domain (tenant_id, name)
    WHERE state NOT IN ('released', 'expired');
-- Read by the check scheduler.
CREATE INDEX domain_due ON domain (next_check_at) WHERE state NOT IN ('released', 'expired');

CREATE TABLE domain_record (
    tenant_id   uuid    NOT NULL,
    domain_id   uuid    NOT NULL,
    id          uuid    NOT NULL,
    generation  integer NOT NULL,    -- raised whenever the expected set changes
    purpose     text    NOT NULL,    -- ownership | mx | spf | dkim | dmarc | sts_id | sts_host | tlsrpt | srv_jmap | ...
    capability  text    NOT NULL,    -- ownership | receive | send | harden | discover | optional
    tier        text    NOT NULL,
    owner       text    NOT NULL,    -- relative to the domain; '@' for the apex
    rtype       text    NOT NULL,
    value       text    NOT NULL,    -- presentation form, absolute names with a final dot
    ttl         integer NOT NULL DEFAULT 3600,
    match_rule  text    NOT NULL,    -- exact | spf_include | cname_target | txt_token | dmarc_any | dkim_key
    status      text    NOT NULL DEFAULT 'unknown',
    found       text[]  NOT NULL DEFAULT '{}',
    checked_at  timestamptz,
    CONSTRAINT domain_record_pkey PRIMARY KEY (tenant_id, domain_id, id),
    CONSTRAINT domain_record_domain_fkey FOREIGN KEY (tenant_id, domain_id)
        REFERENCES domain (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT domain_record_tier CHECK (tier IN ('required', 'recommended', 'optional')),
    CONSTRAINT domain_record_status CHECK (status IN
        ('unknown', 'ok', 'missing', 'mismatch', 'pending', 'error'))
);

CREATE TABLE check_run (
    tenant_id      uuid        NOT NULL,
    id             uuid        NOT NULL,
    subject_kind   text        NOT NULL,   -- domain | host
    subject_id     uuid        NOT NULL,
    trigger        text        NOT NULL,
    started_at     timestamptz NOT NULL DEFAULT now(),
    finished_at    timestamptz,
    engine_version text        NOT NULL,
    query_count    integer     NOT NULL DEFAULT 0,
    evidence_key   text,                   -- bucket object: every per-server answer, gzip JSON
    CONSTRAINT check_run_pkey PRIMARY KEY (tenant_id, id),
    CONSTRAINT check_run_subject CHECK (subject_kind IN ('domain', 'host')),
    CONSTRAINT check_run_trigger CHECK (trigger IN
        ('schedule', 'manual', 'soa_change', 'domain_connect', 'api_write', 'startup'))
);

CREATE TABLE check_result (
    tenant_id     uuid        NOT NULL,
    subject_id    uuid        NOT NULL,
    check_id      text        NOT NULL,   -- rubric id: 'spf.single', 'dkim.kin-r1.target', 'host.ptr'
    run_id        uuid        NOT NULL,
    status        text        NOT NULL,
    message_code  text        NOT NULL,   -- stable key into the message catalogue
    params        jsonb       NOT NULL DEFAULT '{}',
    fix           jsonb,                  -- {action, host, type, value, ttl, priority}
    record_id     uuid,
    failures      integer     NOT NULL DEFAULT 0,   -- consecutive definite failures (section 7.2)
    since         timestamptz NOT NULL,             -- when status last changed
    modseq        bigint      NOT NULL,
    CONSTRAINT check_result_pkey PRIMARY KEY (tenant_id, subject_id, check_id),
    CONSTRAINT check_result_status CHECK (status IN
        ('pass', 'info', 'warn', 'fail', 'pending', 'error', 'skipped'))
);

CREATE TABLE dkim_key (
    tenant_id       uuid        NOT NULL,
    domain_id       uuid        NOT NULL,
    id              uuid        NOT NULL,
    slot            text        NOT NULL,   -- kin-r1 | kin-r2 | kin-e1 | kin-e2 (section 4.5)
    selector        text        NOT NULL,   -- equals slot in delegated mode; dated in inline mode with an API token
    algorithm       text        NOT NULL,
    state           text        NOT NULL DEFAULT 'generated',
    public_key      bytea       NOT NULL,
    private_key_ref text        NOT NULL,   -- id in the key store; never the key itself
    created_at      timestamptz NOT NULL DEFAULT now(),
    published_at    timestamptz,
    active_at       timestamptz,
    retiring_at     timestamptz,
    revoked_at      timestamptz,
    destroyed_at    timestamptz,
    CONSTRAINT dkim_key_pkey PRIMARY KEY (tenant_id, domain_id, id),
    CONSTRAINT dkim_key_algorithm CHECK (algorithm IN ('rsa-2048', 'ed25519', 'ml-dsa-44')),
    CONSTRAINT dkim_key_state CHECK (state IN
        ('generated', 'published', 'active', 'retiring', 'revoked', 'destroyed')),
    CONSTRAINT dkim_key_destroyed CHECK ((state = 'destroyed') = (destroyed_at IS NOT NULL))
);
-- Section 4.5: a slot holds at most one key that is not destroyed; one active key per algorithm.
CREATE UNIQUE INDEX dkim_key_live_slot ON dkim_key (tenant_id, domain_id, slot) WHERE state <> 'destroyed';
CREATE UNIQUE INDEX dkim_key_one_active ON dkim_key (tenant_id, domain_id, algorithm) WHERE state = 'active';
```

The other tables are small: `hosted_record (hz_key, owner, rtype, value, ttl, domain ids, pushed_serial)` is the single source the `{hz}` writer pushes from; `dns_credential (tenant_id, id, domain_id, provider, secret_ref, created_by, created_at, last_used_at)`; `dns_write (tenant_id, domain_id, id, credential_id, owner, rtype, value, ttl, action, written_at, removed_at)`; `host_certificate (host_name, tenant_id, domain_id, state, ca, not_after, ari_start, ari_end, chain, key_ref, failures, next_attempt_at)`; `domain_event` is in section 12.

Evidence goes to the bucket, not to Postgres: a full run against four name servers with three views produces tens of kilobytes, and only the latest run and the runs where a status changed are worth keeping (90 days by default).

### 11.5 The JMAP capability

**Identifier.** `https://kin.example/ns/jmap/domains`, the placeholder form jmap.md section 3.4 rule 1 prescribes (a URL on a domain the project owns, resolving to the specification) [V jmap.md].

**Which account.** Domains belong to the tenant, not to a person. The tenant's organisation account (`isPersonal: false`) carries the capability in `accountCapabilities` for the principals allowed to manage domains, and only for them (jmap.md rule 3: "An account lists the capability if and only if the user may use its methods there"). This depends on jmap.md's open question 8 about tenant-scoped accounts.

Session capability object:

```json
"https://kin.example/ns/jmap/domains": {
  "publicationModes": ["delegated", "inline"],
  "hostedZone": "kin-dns.example",
  "proofLabel": "_kin-challenge",
  "proofMethods": ["token", "kith"],
  "domainConnect": { "providerId": "kin.example", "serviceIds": ["mail"] },
  "dnsProviders": ["cloudflare", "route53", "googlecloud", "digitalocean", "hetzner", "gandi", "rfc2136"],
  "maxVerifyPerDomainSeconds": 10,
  "maxVerifyPerAccountHour": 30
}
```

Account capability object: `{ "mayCreate": true, "mayApplyDns": true, "mayChangePolicy": true }`, computed from the Cedar decisions in 11.8.

**Types and properties.** "server-set" properties are rejected in `/set` with `invalidProperties`.

| Type | Properties |
|------|-----------|
| `Domain` | `id`; `name` (String, A-labels; settable on create only); `displayName` (server-set); `state` (server-set); `publication` (`delegated` or `inline`; settable; changing it regenerates `DomainRecord`s); `delivery` (`hosted`, `split`, `external`), `splitRelayHost`; `proof` (server-set): `{ method, host, type: "TXT", value, did, freshChallenge: {value, expires} or null }`, where `method` is settable to `kith`; `capabilities` (server-set, 11.3); `health` (server-set); `dmarcStage`, `mtaStsMode` (server-set, what is published) and `dmarcStageTarget`, `mtaStsModeTarget` (settable, what the admin wants; the server advances when the gates of sections 4.6 and 4.7 are met, and `dmarc.ready` says why not yet); `dnsHost` (server-set): `{ id, name, nameServers, domainConnect, apiProvider }`; `registration` (server-set): `{ registrar, expiresAt, status }` or null; `alertContacts` (settable); `counts` (server-set): `{ pass, warn, fail, pending, error }`; `createdAt`, `verifiedAt`, `lastCheckedAt`, `nextCheckAt` (server-set) |
| `DomainRecord` | All server-set: `id`, `domainId`, `purpose`, `capability`, `tier`, `host` (relative), `fqdn`, `type`, `value`, `ttl`, `priority`, `status` (`unknown`, `ok`, `missing`, `mismatch`, `pending`, `error`), `found` (String[]), `seenOn` (`{ok, total}` name servers), `checkIds` (String[]), `hint` (provider-specific note, such as "set Proxy status to DNS only") |
| `DomainCheck` | All server-set: `id`, `domainId`, `checkId`, `status`, `tier`, `messageCode`, `message` (rendered in the language the request asked for), `params`, `fix` (`{action, host, type, value, ttl, priority}` or null), `recordId`, `since`, `runId`; `evidence` only when explicitly requested in `properties` (large) |
| `DkimKey` | All server-set: `id`, `domainId`, `slot`, `selector`, `algorithm`, `state`, `publishedAt`, `activeAt`, `retiringAt`, `revokedAt` |
| `DnsCredential` | `id`, `domainId`, `provider`, `label` (settable); `secret` (create only, write-only, never returned); `createdAt`, `lastUsedAt` (server-set) |
| `HostCheck` | As `DomainCheck`, with `hostName` instead of `domainId`; only in the operator's account |

**Standard methods.** `Domain/get`, `/changes`, `/set`, `/query` (filters `name`, `state`, `health`, `hasFailures`; sorts `name`, `createdAt`, `health`), `/queryChanges`. `DomainRecord/get`, `/changes`, `/query` (filters `domainId`, `tier`, `status`). `DomainCheck/get`, `/changes`, `/query` (filters `domainId`, `status`, `checkIdPrefix`). `DkimKey/get`, `/changes`. `DnsCredential/get`, `/set`. `HostCheck/get`, `/changes`, `/query`.

`Domain/set` create behaves as section 4.2 rule 2 requires: a name that another tenant holds returns an ordinary `pending` domain, never an error, so the API is not an oracle for "who is a customer". A name the same tenant already has an open claim for returns `alreadyExists` with `existingId` (an RFC 8620 SetError type [V `rfc8620.txt:2320`]). Too many creations return `rateLimit` [V `rfc8620.txt:2109`].

**Methods that are not CRUD.**

| Method | Arguments | Response | Notes |
|--------|-----------|----------|-------|
| `Domain/verify` | `accountId`, `ids` | `queued: Id[DateTime]`, `notQueued: Id[SetError]` | Starts a run. Results arrive as `DomainCheck` changes over push. `rateLimit` per section 5.4. |
| `Domain/plan` | `accountId`, `id`, `via` (`api`, `domainConnect`, `manual`) | `planId`, `add`, `replace`, `remove`, `keep`, `conflicts`, each a list of `{host, type, value, ttl, priority, reason}` | The diff of section 6.3 rule 2, including the merged SPF record. |
| `Domain/apply` | `accountId`, `id`, `planId`, `credentialId` or `domainConnect: true`, `groups` | API: per-record results, then an automatic `Domain/verify`. Domain Connect: `{ url }`, the signed synchronous-flow URL to open | Refused unless `planId` is the latest plan, so the admin always confirms what is written. |
| `Domain/export` | `accountId`, `id`, `format` (`zone`, `json`, `csv`, `terraform`) | `{ blobId, type, size }` | Downloaded through the session's `downloadUrl` (section 6.5). The `terraform` format matches cloud.md's `kin dns export --format zonefile\|json\|terraform` [V cloud.md 5.9]. |
| `Domain/shareSetup` | `accountId`, `id`, `expiresIn` | `{ url, expiresAt }` | The read-only "send to my DNS admin" page of section 6.4. |
| `Domain/history` | `accountId`, `id`, `since`, `limit` | List of history entries (section 12, R17) | |
| `DkimKey/rotate` | `accountId`, `domainId`, `algorithm`, `emergency` | The new key's id | `emergency` skips pre-publication (section 4.5). |
| `Host/check` | `accountId` | `queued` | Runs the section 9.3 rubric; operator account only. |

**Push.** `StateChange.changed[accountId]` names `Domain`, `DomainRecord`, `DomainCheck`, `DkimKey` and `HostCheck`, so a client subscribes with EventSource `types=Domain,DomainRecord,DomainCheck` (RFC 8620 section 7.3) or WebSocket push (RFC 8887). The setup page of section 6.4 is then a pure view of these objects: each row's chip changes as soon as its check finishes, with no polling loop.

### 11.6 The GraphQL surface (R19)

The same types and fields, in GraphQL naming, generated from the same structs. Mutations map one to one onto the JMAP methods, so neither surface can do something the other cannot.

```graphql
type Domain {
  id: ID!
  name: String!
  displayName: String!
  state: DomainState!
  publication: PublicationMode!
  delivery: DeliveryMode!
  proof: OwnershipProof!
  capabilities: DomainCapabilities!
  health: DomainHealth!
  dmarcStage: Int!
  dmarcStageTarget: Int!
  mtaStsMode: MtaStsMode!
  mtaStsModeTarget: MtaStsMode!
  dnsHost: DnsHost
  registration: Registration
  records(tier: RecordTier, status: [RecordStatus!]): [DomainRecord!]!
  checks(status: [CheckStatus!], idPrefix: String): [DomainCheck!]!
  dkimKeys: [DkimKey!]!
  lastCheckedAt: DateTime
  nextCheckAt: DateTime
}

enum DomainState { PENDING VERIFIED LAPSING SUSPENDED RELEASED EXPIRED }
enum CheckStatus { PASS INFO WARN FAIL PENDING ERROR SKIPPED }

type Query {
  domains(state: [DomainState!], health: [DomainHealth!], first: Int, after: String): DomainConnection!
  domain(id: ID!): Domain
  hostChecks: [HostCheck!]!
}

type Mutation {
  addDomain(input: AddDomainInput!): Domain!
  updateDomain(id: ID!, input: UpdateDomainInput!): Domain!
  removeDomain(id: ID!): Domain!
  verifyDomain(id: ID!): CheckRun!
  planDomainRecords(id: ID!, via: ApplyVia!): RecordPlan!
  applyDomainRecords(id: ID!, planId: ID!, credentialId: ID, domainConnect: Boolean): ApplyResult!
  exportDomainRecords(id: ID!, format: ExportFormat!): Download!
  shareDomainSetup(id: ID!, expiresIn: Int!): SetupLink!
  rotateDkimKey(domainId: ID!, algorithm: DkimAlgorithm!, emergency: Boolean = false): DkimKey!
  addDnsCredential(input: AddDnsCredentialInput!): DnsCredential!
  checkHost: CheckRun!
}

type Subscription {
  domainChanged(id: ID): DomainChange!   # delivered over SSE or WebSocket
}
```

Errors use one vocabulary on both surfaces: GraphQL `errors[].extensions.code` carries the JMAP SetError type (`forbidden`, `rateLimit`, `invalidProperties`, `alreadyExists`, `notFound`). The `domainChanged` subscription is fed by the same change feed as JMAP push (section 12, R18), and the GraphQL transport over SSE serves the serverless mode of R20.

**No separate REST mirror.** A thin REST mirror for scripts is the obvious extra. With GraphQL and JMAP both available, a third surface is not worth its cost: scripts and the Terraform provider (R12) can POST GraphQL. The HTTP endpoints that remain are the ones protocols define, and they are unauthenticated and read-only or report-only:

| Endpoint | Defined by |
|----------|-----------|
| `https://mta-sts.{domain}/.well-known/mta-sts.txt` | RFC 8461 |
| `https://autoconfig.{op}/.well-known/client-autoconfig.xml` (and at `autoconfig.{domain}`) | draft-ietf-mailmaint-autoconfig-07 |
| `https://ua-auto-config.{domain}/.well-known/user-agent-configuration.json` | draft-ietf-mailmaint-pacc-04 (section 4.10) |
| `POST https://tlsrpt.{op}/v1/{key}` | RFC 8460 report intake |
| The Domain Connect return URL and the shared setup page | Section 6 |
| `https://{mx}/.well-known/kin/dns.json` (public DNS values only: DKIM public keys, TLSA hashes, MTA-STS id) | cloud.md 5.9, read by Terraform's `http` data source on platforms where Kin is not given a DNS credential |

### 11.7 Events

Every change of `Domain.state`, of a capability, or of a check's status is written as one event inside the transaction that makes the change, then published on the bus (section 12, R18):

| Event | When | Consumers |
|-------|------|-----------|
| `domain.state.changed` | Any lifecycle transition (11.2) | JMAP and GraphQL push; alert e-mail to `alertContacts`; operator webhook |
| `domain.capability.changed` | `receive`, `send` or `hardened` flips | Same; the outbound queue (to stop or resume a domain) |
| `domain.check.changed` | A check's status changes | Push only; alerting applies the hysteresis of section 7.2 first |
| `domain.registration.expiring` | 30, 14, 7 and 1 days before expiry | Alert e-mail, operator webhook |
| `host.check.changed` | A `host.*` status changes | Operator console, webhook |

Webhook bodies carry `{type, id, time, tenantId, domainId, data}` and are signed. The signature scheme belongs to api.md.

### 11.8 Kith authorisation

Actions follow Kith's `Type.verb` naming (kith.md 2.5: per-app separation by action names such as `Tenant.*`; kith.md 4.3 policies use `Action::"Tenant.manageAddresses"` [V]). Claiming a domain is therefore `Domain.create`.

| Action | Resource | Who, by default |
|--------|----------|-----------------|
| `Domain.read` | `Domain::"<id>"` | Tenant admins, domain admins, a setup link (read-only) |
| `Domain.create` | `Domain::"new"` with attribute `tenant` | Tenant admins |
| `Domain.update`, `Domain.verify` | `Domain::"<id>"` | Tenant admins, domain admins |
| `Domain.changePolicy` (DMARC and MTA-STS targets) | `Domain::"<id>"` | Tenant admins |
| `Domain.applyDns`, `DnsCredential.create`, `DkimKey.rotate`, `Domain.destroy` | `Domain::"<id>"` | Tenant admins at AAL2 |
| `Domain.shareSetup` | `Domain::"<id>"` | Tenant admins, domain admins |
| `Host.check` | `Instance::"<id>"` | `kin-operator` role |

```cedar
@id("domains-tenant-admin")
permit(principal, action in [Action::"Domain.read", Action::"Domain.create", Action::"Domain.update",
                              Action::"Domain.verify", Action::"Domain.changePolicy", Action::"Domain.applyDns",
                              Action::"Domain.destroy", Action::"Domain.shareSetup",
                              Action::"DkimKey.rotate", Action::"DnsCredential.create"], resource)
  when { context has caller && resource has tenant && context.caller.adminOf.contains(resource.tenant) };

@id("domains-domain-admin")
permit(principal, action in [Action::"Domain.read", Action::"Domain.update", Action::"Domain.verify",
                              Action::"Domain.shareSetup"], resource)
  when { context has caller && context.caller has domainAdminOf
         && context.caller.domainAdminOf.contains(resource.id) };

@id("domains-setup-link")
permit(principal, action == Action::"Domain.read", resource)
  when { context has caller && context.caller.kind == "link" && resource has links
         && resource.links.contains(context.caller.link) };

@id("dns-writes-need-aal2")
forbid(principal, action in [Action::"Domain.applyDns", Action::"DnsCredential.create",
                              Action::"DkimKey.rotate", Action::"Domain.destroy"], resource)
  unless { principal has aal && principal.aal >= 2 };
```

The pattern is kith.md section 4.3's: facts about who administers what come from Kin's rows as `context.caller.adminOf` and `domainAdminOf`, the resource carries `tenant` and `links`, and forbids are written `unless { ... has ... }` so a request built without the attribute is denied [V kith.md]. The "domain administrator" role is product.md section 5.7's year-one role [V].

---

## 12. Fit with the newer requirements (R14 to R21)

Only what touches custom domains and DNS checks. The reports on each requirement (e2ee.md, offline.md, versioning.md, realtime.md, api.md, hosting.md) were still being written when this one was finished; where they decide a general mechanism, it applies here too.

### R14: sealed by default (the owner confirmed it on 2026-11-22)

- **Nothing in this topic can be sealed, and nothing needs to be.** Expected records and check results describe public DNS, and the server must read them to check them.
- **The secrets** (DKIM private keys, DNS-provider tokens, ACME account keys, certificate keys) are server-side by necessity: signing happens at the outbound exit and certificates are served by the server. They live in the key store and are referenced by id (section 11).
- **DMARC aggregate reports and TLS reports** are the one place where tenant data meets this topic. They arrive at `dmarc-reports@{domain}` and the TLS-RPT endpoint, and they list the IP addresses and volumes that sent mail as the domain. The DMARC stage gates of section 4.6 (`dmarc.ready`) need them aggregated on the server. Recommendation [P]: treat reports as system mail, processed on arrival and stored as tenant-scoped operational data, never placed in a user's sealed mailbox, and say so in the privacy notice. The alternative, sealing them and aggregating in the admin's browser, loses because the server could then no longer advance DMARC stages or alert on a new unaligned sender.

### R15: app manifests

- **Installable web apps.** The optional branded host `mail.{domain}` (row 20 of section 4.14) serves the same web client under the customer's name. A web-app manifest is per origin, so installing from `mail.example.com` and from `app.{op}` gives two installed apps [R]. The manifest is generated per host (name, icons from tenant branding); nothing in DNS changes.
- **Manifests that declare apps to the suite.** If each app (or plugin) carries a manifest, let it declare the DNS records and well-known endpoints it needs. The record generator of section 4.1 then builds a domain's expected set as the union over the enabled apps: mail brings MX, SPF, DKIM, DMARC, MTA-STS, TLS-RPT and `_jmap._tcp`; a DAV gateway brings the CalDAV and CardDAV SRV records of section 4.12; files bring none. Proposed manifest fragment [P]:

  ```json
  { "dns": [ { "purpose": "srv_caldavs", "capability": "discover", "tier": "optional",
               "host": "_caldavs._tcp", "type": "SRV", "value": "0 1 443 dav.{op}." } ] }
  ```

  Rules: third-party plugins may add only `optional` records, only under labels they register, never MX, SPF, DMARC or ownership records; and an added record is only *expected*, shown to the admin, never written to the customer's zone without the plan-and-confirm step of `Domain/apply`.

### R16: offline use

- The domain pages work offline as a read-only view of the last `Domain`, `DomainRecord` and `DomainCheck` objects in the client's local store (client.md 3.3, SQLite on OPFS [V client.md]), with the time of the last check shown.
- The few settable properties (`dmarcStageTarget`, `mtaStsModeTarget`, `delivery`, `alertContacts`) are queued and sent with `ifInState` when the client is back. On `stateMismatch` the client re-reads and shows "another administrator changed this" instead of merging. This data is not sealed and has one authority, the server.
- Checks never run offline: they need the server's vantage points. The WebAssembly build of `mail-auth` (section 10.2) still lints a pasted record offline.

### R17: version history

The domain history is small and append-only, so it can be exactly the "git-like" shape R17's reading describes: a hash chain per domain [P].

```sql
CREATE TABLE domain_event (
    tenant_id  uuid        NOT NULL,
    domain_id  uuid        NOT NULL,
    seq        bigint      NOT NULL,
    at         timestamptz NOT NULL DEFAULT now(),
    actor      text        NOT NULL,   -- a DID, 'system', or 'dns:<provider>' for observed changes
    kind       text        NOT NULL,   -- claim | state | records | check | dns_write | dkim | policy | apply
    body       jsonb       NOT NULL,
    prev_hash  bytea,                  -- NULL only for seq = 1
    hash       bytea       NOT NULL,   -- SHA-256(prev_hash || canonical JSON of the row without hash)
    CONSTRAINT domain_event_pkey PRIMARY KEY (tenant_id, domain_id, seq),
    CONSTRAINT domain_event_hash_len CHECK (octet_length(hash) = 32),
    CONSTRAINT domain_event_chain CHECK ((seq = 1) = (prev_hash IS NULL))
);
-- Append-only by trigger, as in pvlt (conventions.md 2.2).
```

What it records: the claim; every lifecycle transition; every new generation of expected records (the full set, so it doubles as a content-addressed snapshot); every check status change with a pointer to its evidence; every record the service wrote into the customer's zone; DKIM key events; DMARC and MTA-STS stage changes; Domain Connect applies. Uses: "what did DNS say on 3 March and what did we expect", disputes between two tenants over a name, support, and compliance. `Domain/history` serves it (section 11.5). Whether this chain later joins a suite-wide history mechanism is versioning.md's call.

### R18: a message bus for fan-out

Two separate flows; neither needs a new service in the default set-up.

| Flow | Default | Adapters | Notes |
|------|---------|----------|-------|
| **Work**: check runs, certificate orders, `{hz}` pushes | Postgres rows leased with `FOR UPDATE SKIP LOCKED`, the queue pattern mail.md chose for outbound mail (D15 [V mail.md]) | Any queue behind the same trait (SQS, AMQP) | Per-name-server rate limits (section 5.4) are token buckets keyed by server address, in Postgres for a cluster or in memory for one box. |
| **Fan-out**: the events of section 11.7 to every server instance, then to WebSocket and SSE clients | Postgres `LISTEN`/`NOTIFY`, carrying only `{type, tenantId, id, modseq}` | AMQP, SNS with SQS, as R18's reading lists | Clients then fetch with `/changes`, so a lost notification costs latency, not correctness. Events for one domain are ordered by `modseq`, and consumers are idempotent. |

The backplane choice itself belongs to realtime.md.

### R19: GraphQL

Section 11.6. One definition per type, one error vocabulary, the same Cedar actions behind both surfaces.

### R20: server-sent events and serverless hosting

- **SSE.** JMAP's push channel is EventSource (RFC 8620 section 7.3), so the live setup page works over SSE with nothing extra. GraphQL subscriptions can use the same transport.
- **Which parts of this topic fit functions** [P]:

| Part | Serverless | Why |
|------|------------|-----|
| JMAP and GraphQL handlers for domains | Yes | Request and response |
| Scheduled checks | Yes | A scheduler starts a function per batch of due domains. A full check is about 60 queries and finishes in seconds, so function time limits do not matter here. Outbound DNS from functions is allowed [R]. |
| The validating recursor | Partly | Its cache dies with each cold start. In serverless mode use the stub resolver with `validate = true` towards a trusted resolver (section 10.1). |
| RDAP, Domain Connect, DNS-provider API writes, `{hz}` writes | Yes | HTTPS calls |
| SMTP probes of a migrating domain's old MX (section 4.15) | **No, by default** | AWS blocks outbound port 25 for Lambda functions unless the function is in a VPC behind a NAT gateway and AWS has approved a request [V, section 9.2] |
| ACME challenges | HTTP-01 only | TLS-ALPN-01 needs Kin to terminate TLS itself; behind API Gateway, an ALB or CloudFront it cannot (section 10.3) |
| Serving `mta-sts.{domain}`, `autoconfig.{domain}`, `ua-auto-config.{domain}`, `mail.{domain}` | Needs per-name certificates at the edge | Either one small always-on container, or the cloud's own multi-tenant custom-domain feature [R] |
| SMTP itself | No | A listener on port 25 is not a function. hosting.md owns this. |

The owner's remark that AWS "just extended how long lambdas can run" was not checked here; nothing in this topic depends on it.

### R21: hosting modes

| | Single box (the Docker image) | Cluster | Serverless |
|---|-------------------------------|---------|------------|
| Publication default | `inline` | `delegated` (the hosted operator) | `delegated` |
| `{hz}` | none | A managed DNS zone through `dns-update`, on two independent providers | Same |
| Resolver | Embedded validating recursor | Embedded recursor per node, or a shared Unbound | Stub resolver with `validate = true` |
| Scheduler | In process | Postgres leases; any node | Cloud scheduler starting functions |
| ACME | TLS-ALPN-01 on the box | TLS-ALPN-01 from shared state in Postgres (every node behind the 443 address must answer), or HTTP-01 | HTTP-01 |
| Server checks (section 9) | `kin doctor mail` at start-up and daily | Per node, plus the egress pool | Per always-on SMTP container |
| Mail mode default | `sandbox` (mail.md 9.1) | `direct` | `direct` or `relay` |

The same handlers run in all three; only the adapters (resolver, queue, certificate store, scheduler) differ, which is R21's reading.

---

## 13. Open questions for the owner

1. **Organisation identities for tenants.** Should every Kin tenant get a Kith organisation DID? If yes, the `_kith` back-link can become the default ownership proof (section 4.2) and the record doubles as Kith's public alias. If no, the random token stays the default for good. kith.md 9.2 R12 is the Kith-side work either way.
2. **The final product name, before launch.** `_kin-challenge`, the selector prefix `kin-` and the `{hz}` zone name will sit in customers' zones for years. Choose them, register `_kin-challenge` (and `_kith`) in IANA's underscore registry, then freeze them.
3. **Who runs DNS for the operator.** The hosted-records zone `{hz}` and the signed MX zone need two independent DNS providers and DNSSEC (mail.md asks the same question, 11.2 item 11). Which providers, and is running Kin's own authoritative servers (for the opt-in DKIM selector zone) ever wanted?
4. **A public connect-back probe** (section 9.5). Will the project run one for self-hosters, accepting that it learns which addresses run Kin, or only ship the software so operators run their own?
5. **DKIM selectors in hosted mode.** Accept fixed slots now (the industry's practice, and this report's recommendation) and revisit when the DKIM2 BCP is published, or start with the NS-delegated selector zone that never reuses names?
6. **Domain Connect agreements.** Onboarding needs a template review and sometimes "contractual terms" with each DNS provider (section 6.2). Is the project willing to sign them, and in what order (GoDaddy, Cloudflare, IONOS)?
7. **Ownership transfers.** Today the design moves a domain to tenant B as soon as DNS proves B and no longer proves A, after one hour of confirmation (section 4.2 rule 3). Should a hosted operator add a human review or a longer hold for large tenants?
8. **New domains and DMARC.** mail.md and this report block a new domain from sending until DMARC verifies. Acceptable for a self-hoster who wants to try sending on day one?
9. **Report data under "sealed by default".** DMARC and TLS reports are processed by the server (section 12, R14). Is stating that in the privacy notice enough?
10. **Retention.** Check evidence for 90 days, domain history for the life of the domain plus how long after release?
11. **BIMI.** Offer it at all? It needs a paid mark certificate for Gmail and Apple [R].
12. **Serverless mode.** Is one always-on container for SMTP and the per-customer TLS hosts acceptable in that mode (section 12, R20)?

### 13.1 Needs more research

1. Which DNS control panels refuse NS records on an underscore name, and which refuse underscores in CNAME targets (sections 4.1 and 4.5).
2. Cloudflare's current behaviour for a CNAME at `kin-r1._domainkey` with the proxy off and CNAME flattening on, tested on a live zone.
3. The `hickory-resolver` validating recursor after the 0.26.2 fixes: a differential run against Unbound over a few thousand real customer-like zones, signed and unsigned, before it becomes the default.
4. Domain Connect onboarding times per provider.
5. RDAP gaps (`de`, `io`, `co`, `eu`, `us`, `ch`, `me` have no RDAP service in IANA's bootstrap file, section 7.4): whether port-43 WHOIS is worth the parsing effort for expiry dates.
6. Residential ISPs' inbound port-25 policies, for the self-host documentation.
7. Ed25519 verification at Gmail, Outlook.com and Yahoo today (shared with mail.md 11.3 item 1).

---

## 14. Risks

| # | Risk | Effect | Mitigation |
|---|------|--------|------------|
| 1 | The hosted-records zone `{hz}` stops answering | Every customer's DKIM, managed DMARC and MTA-STS id fail at once | Two independent name-server sets, DNSSEC, monitoring from outside, long TTLs on stable records (section 4.1) |
| 2 | Fixed DKIM selectors break the DKIM2 BCP's "SHOULD NOT be reused" | Friction with DKIM2 verifiers later | `x=` shorter than the reuse gap; dated selectors in inline mode; opt-in selector zone (section 4.5) |
| 3 | The embedded validating resolver has a bug | False "bogus" verdicts, or missed forgeries | Pin `>= 0.26.3`; a configured Unbound as fallback; a differential test (13.1 item 3); a `bogus` verdict is re-checked through a second resolver before the domain is marked at risk |
| 4 | Let's Encrypt's per-registered-domain limit (50 a week, counted across everyone) is exhausted by the customer's own issuance | No certificate for `mta-sts.{domain}` | A second ACME CA named in the CAA set; ARI renewals; a clear message (section 10.4) |
| 5 | The customer's DNS host proxies or flattens a delegated name | Keys and policies unreadable; challenges fail | Detection rows `dkim.{slot}.proxied` and `sts.certificate` (proxied variant) with provider-specific fixes |
| 6 | Port 25 is blocked on the owner's target clouds | A self-hoster's first message never leaves (DigitalOcean also blocks 465 and 587) | `sandbox` default, `relay` with port 2525 or an HTTPS API, `kin doctor mail` (section 9) |
| 7 | The connect-back probe is abused or raises privacy concerns | Reputation or legal exposure for the project | Connects only to the requester's own address, fixed ports, rate limits, short log retention, opt-in (section 9.5) |
| 8 | Labels chosen under a working name become permanent | A rename leaves `_kin-challenge` and `kin-` selectors in customer zones for ever | Labels are per-domain configuration copied at creation (section 4.2); decide the name first (13 item 2) |
| 9 | Kith's record and token formats change before v1 | The `kith` proof method breaks | The token method is the default; `kith` is an alternative behind one module |
| 10 | Re-registered domains bring back an old proof | A new registrant inherits the old tenant's binding | RDAP re-registration detection and the fresh challenge; DNS-only signals where RDAP is missing (section 7.4) |
| 11 | The DNS engine is used to probe internal networks | Server-side request forgery | The extended address filter (section 10.6) before every query, fetch and SMTP connection; no redirects; size and time caps (section 5.4) |
| 12 | Public resolvers keep serving a cached "no such record" after the authoritative servers pass | Users think the fix did not work | Authoritative verdict first, with the measured remaining cache time in the message (section 5.2 step 9) |
| 13 | Domain Connect onboarding stalls at a provider | One-click setup missing where users expect it | API tokens through `dns-update`, copy-and-paste, zone-file export and the shared setup page remain (section 6) |
| 14 | `mail-auth` semantics differ from what the checker assumes (first record wins in `parse_records`; no void-lookup counter) | Wrong verdicts on duplicate records or void lookups | The checker counts and analyses records itself (section 10.2); unit tests with duplicate and void-lookup fixtures |

---

## 15. Sources

All fetched or read on 2026-11-22. "Previous session" means the first agent on this brief read them earlier today; "this session" means they were re-read or first read while finishing the report. Local copies are under `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-dns/` (`rfc/`, `drafts/`, `web/`, `hickory/`, `dl2/`).

**Standards.** RFC 1035, 2181, 2308, 4033, 4035, 4592, 5321, 5782, 6186, 6376, 6764, 6891, 7208, 7505, 7672, 7766, 8301, 8314, 8460, 8461, 8463, 8482, 8552, 8555, 8657, 8659, 8737, 9276, 9989, 9990, 9991, from https://www.rfc-editor.org/rfc/ (previous session; RFC 5321 section 4.1.4, RFC 6376 sections 3.1 and 3.5, RFC 8657, RFC 8659 section 3 and RFC 8737 re-read in this session). Drafts: `draft-ietf-dnsop-domain-verification-techniques-13` (sections 3, 6.1 to 6.4 re-read in this session), `draft-ietf-dconn-domainconnect-04` (section 10.4 re-read) and `-async-00`, `draft-ietf-mailmaint-autoconfig-07`, `draft-ietf-mailmaint-pacc-04` (this session), `draft-ietf-dkim-dkim2-dns-03`, `draft-ietf-dkim-dkim2-bcp-01` (section 3.5, this session), `draft-ietf-acme-dns-persist-03`, `draft-ietf-acme-dns-account-label-05` (section 3, this session), `draft-brand-indicators-for-message-identification-15`, from https://datatracker.ietf.org/ . IANA: https://www.iana.org/assignments/dns-parameters/underscored-globally-scoped-dns-node-names.csv , https://data.iana.org/rdap/dns.json .

**Providers surveyed** (section 3, previous session): Zoho Mail admin help (`domain-verification.html`, `configure-email-delivery.html`, `spf-configuration.html`, `dkim-configuration.html`, `dmarc-policy.html`); Google Workspace help (`support.google.com/a/answer/60216`, `16018515`, `174125`, `10684623`, `174124`, `11613097`, `10032169`, `2685650`, `81126`); Microsoft Learn (add-domain, DNS records at any provider, DKIM, DANE, MTA-STS); Fastmail help (manual DNS configuration, custom domains); Proton support (custom domain, anti-spoofing); Purelymail docs; Migadu guides; mailbox.org; Apple support `102374`, `102540`; Cloudflare Email Routing DNS records; Amazon SES (Easy DKIM, MAIL FROM, identities); Postmark (DKIM, Domains API, Return-Path); Mailgun (verification, automatic sender security); Resend (domains, claim). Live DNS queries against 1.1.1.1.

**Domain Connect** (previous session): https://www.domainconnect.org/ , `/dns-providers/`, `/getting-started/`; https://github.com/Domain-Connect/Templates (tree and templates for Zoho, Microsoft, Google, iCloud, SES, EasyDMARC and others); Cloudflare's Domain Connect page.

**Certificate authority** (previous session; challenge types and rate limits re-read in this session): https://letsencrypt.org/docs/challenge-types/ (updated 12 February 2026), https://letsencrypt.org/docs/rate-limits/ (updated 5 August 2026), `/docs/caa/`, `/docs/profiles/`, `/2025/12/02/from-90-to-45`, `/2026/10/07/64-day-certs`, `/2026/02/24/rate-limits-45-day-certs`, the ARI and integration-guide pages.

**Clouds** (port 25 pages saved in the previous session and read in this session; PTR pages fetched in this session): https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-resource-limits.html , https://repost.aws/knowledge-center/ec2-port-25-throttle , https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/Using_Elastic_Addressing_Reverse_DNS.html , https://learn.microsoft.com/en-us/troubleshoot/azure/virtual-network/troubleshoot-outbound-smtp-connectivity , https://learn.microsoft.com/en-us/azure/dns/dns-reverse-dns-for-azure-services , https://docs.cloud.google.com/compute/docs/tutorials/sending-mail , https://cloud.google.com/compute/docs/instances/create-ptr-record , https://docs.digitalocean.com/support/why-is-smtp-blocked/ , https://docs.hetzner.com/cloud/servers/faq/ , https://techdocs.akamai.com/cloud-computing/docs/send-email , https://docs.vultr.com/support/products/compute/why-is-smtp-blocked , https://www.scaleway.com/en/docs/instances/how-to/send-emails-from-your-instance/ , Oracle Cloud "VCN Troubleshooting", https://docs.ovhcloud.com/en/guides/bare-metal-cloud/dedicated-servers/antispam-best-practices , https://www.spamhaus.org/blocklists/dnsbl-fair-use-policy/ .

**Crates.** crates.io API and sparse index (versions, licences, MSRV). Source at tags: hickory-dns `v0.26.3` (`crates/resolver/Cargo.toml`, `src/config.rs`, `src/resolver.rs`, `src/recursor/mod.rs`; `crates/net/src/client/mod.rs`, `src/udp/udp_client_stream.rs`, `src/tcp/tcp_client_stream.rs`; `crates/proto/src/dnssec/trust_anchor.rs`) and the release notes at https://github.com/hickory-dns/hickory-dns/releases ; `mail-auth` `main` (`README.md`, `src/dns/txt.rs`, `src/dns/mod.rs`, `src/spf/mod.rs`, `src/spf/verify.rs`, `src/dkim/parse.rs`, `src/dmarc/mod.rs`, `src/mta_sts.rs`, `src/iprev.rs`); `instant-acme` README and `src/types.rs`; `rustls-acme` README and `src/lib.rs`; `dns-update` README.

**Kith** (read-only, local checkout): `/Users/carter/Code/kith/spec/01-identity.md`, `spec/05-aliases.md`, `crates/kith-core/src/resolve.rs`, `docs/roadmap.md`, `Cargo.toml`.

**Other reports in this research set**: `kith.md` (sections 4, 8.3, 9), `mail.md` (sections 3, 5.5, 6, 7, 9, 10, 11), `jmap.md` (sections 3.4, 4.4), `conventions.md` (section 2), `inspiration.md` (section 3.4), `product.md` (section 5.7), `client.md` (section 3.3), `requirements.md`.
