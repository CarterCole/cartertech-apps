# Mail transport and authentication standards

Research report for the "Kin" mail server (MX, submission, outbound MTA). Compiled 2026-11-22.

Scope: what an internet mail server must implement in late 2026 to interoperate, be secure and get mail delivered; the exact inbound and outbound pipelines; the DNS a hosted domain must publish; threats to design against; and what the Docker "start and play" image means for mail transport.

## 0. How to read this report

Every important claim carries a verification tag:

| Tag | Meaning |
|---|---|
| **[V]** | Verified in this session by reading the primary source (URL or local file named next to it). |
| **[V2]** | Read in this session, but only in a secondary source (vendor blog, search summary). Primary not read. |
| **[R]** | Recalled from training data. Not re-verified. Treat as a lead, not a fact. |
| **[A]** | Assumption or design judgement made by this report. |

Local copies of the standards are in `$RFC` = `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/rfc/` (list in section 12). RFC status, "obsoletes" and "updates" values come from `https://www.rfc-editor.org/rfc-index.xml` fetched 2026-11-22 [V]. Draft states come from `https://datatracker.ietf.org/doc/<name>/doc.json` and `https://www.rfc-editor.org/queue2.xml` fetched 2026-11-22 [V].

Examples use `customer.example` (a hosted tenant domain) and `provider.example` (the operator of a Kin installation).

Assumptions made because no questions could be asked [A]:

1. Kin is licensed permissively (Kith is Apache-2.0: `/Users/carter/Code/kith/LICENSE:1` [V]). An AGPL dependency is therefore treated as a blocker. If the owner chooses AGPL for Kin, section 8 changes (Sieve).
2. One Kin installation serves many tenants and many domains from one shared set of MX hostnames and one shared pool of egress IP addresses, with optional dedicated pools.
3. The runtime is Tokio + rustls. rustls supports TLS 1.2 and 1.3 only [R], which is what RFC 8996 (BCP, deprecates TLS 1.0/1.1) asks for [V: rfc-index].
4. The raw RFC 5322 octets of every message are kept byte-exact. The owner's "structured binary document" is a derived index beside it (reason in section 9, decision D22).

## 1. Executive findings

1. **DMARCbis is published.** RFC 9989 (DMARC), RFC 9990 (aggregate reporting) and RFC 9991 (failure reporting), all Proposed Standard, May 2026. They obsolete RFC 7489 and RFC 9091. Organizational-domain discovery is now a DNS tree walk (at most 8 queries), not the Public Suffix List. `pct`, `rf` and `ri` are removed; `np`, `psd` and `t` are added. Receivers "MUST NOT reject incoming messages solely on the basis of a p=reject policy". [V: `$RFC/rfc9989.txt` header, §4.7, §4.10, §7.4, App. C]
2. **ARC is being retired.** `draft-ietf-dmarc-arc-to-historic-01` (DMARC WG, 21 Oct 2026, "Obsoletes: 8617 (if approved)") says "The ARC experiment is over" and "New ARC deployments are discouraged". RFC 8617 is still Experimental today. Google's sender guidelines and forwarding page no longer mention ARC at all; Yahoo, Microsoft and Apple still ask forwarders to add it. [V: `$RFC/draft-ietf-dmarc-arc-to-historic-01.txt` §3.6, §4; provider pages in section 3]
3. **DKIM2 is the successor and it changes architecture, not just a header.** `draft-ietf-dkim-dkim2-spec-09` (DKIM WG, 1 Nov 2026, nine revisions since March 2026). Each hop signs the SMTP envelope (`mf=`, `rt=`), so signing must happen at delivery time; the MAIL FROM domain must equal or be a subdomain of the signing domain `d=`; DSNs travel back along the chain. Not deployable as a requirement yet. The `mail-auth` crate 0.15.1 already implements draft-08. [V: `$RFC/draft-ietf-dkim-dkim2-spec-09.txt` §7, §10, §16; crates.io]
4. **The core specs are about to be reissued.** `draft-ietf-emailcore-rfc5321bis-44`, `-rfc5322bis-12` and `-as-31` are all in the RFC Editor queue (not yet RFCs). The Applicability Statement makes STARTTLS and 8BITMIME "MUST be supported" and PIPELINING, SMTPUTF8, DSN formats and enhanced status codes "SHOULD". Build against the bis text. [V: datatracker, queue2.xml, `$RFC/draft-ietf-emailcore-as-31.txt` §2.4]
5. **The big four receivers now reject, not just junk.** Google: rules since 1 Feb 2024, "Starting November 2025, Gmail is ramping up its enforcement ... temporary and permanent rejections". Microsoft consumer mail: reject with `550; 5.7.515` from 5 May 2025. Apple: "All requirements must be met ... If not, the email will be rejected". Yahoo: since Feb 2024. Common denominator: SPF and DKIM both passing, DMARC published and aligned, forward-confirmed reverse DNS, TLS, complaint rate under 0.3%, RFC 8058 one-click unsubscribe for bulk. [V: section 3]
6. **Ed25519 DKIM is still not verified by Gmail, Microsoft 365, Yahoo or iCloud** (19-provider test, April 2026 [V2]), and Yahoo states "If a mail message has multiple DMARC-aligned signatures and they do not all pass, Yahoo does not guarantee that it will pass DMARC" [V]. Dual signing therefore needs a per-destination signature profile (D8).
7. **SMTP smuggling (CVE-2023-51764/-51765/-51766) is a parser rule.** Only `<CRLF>.<CRLF>` ends DATA; bare CR or LF must never be treated as a line ending, and must never be relayed. RFC 5321 already said so; 5321bis adds nothing new. [V: postfix.org/smtp-smuggling.html; `$RFC/draft-ietf-emailcore-rfc5321bis-44.txt` §2.3.8, §4.1.1.4]
8. **Rust building blocks exist under permissive licences**, with one gap. `mail-auth` 0.15.1 (SPF, DKIM, DKIM2, DMARC per RFC 9989, ARC behind a feature), `mail-parser` 1.0.1, `mail-builder` 2.0.1, `smtp-proto` 0.2.5, `hickory-resolver` 0.26.3, `rustls` 0.23.46, `rspamd-client` 0.7.0 are Apache-2.0/MIT style. `sieve-rs` 0.7.3 is AGPL-3.0-only. Stalwart itself (v1.1.1, 16 Nov 2026) is AGPL-3.0 plus a proprietary enterprise licence, and lists multi-tenancy as an enterprise feature. [V: crates.io API, GitHub raw README]
9. **TLS baseline moved.** TLS 1.3 is now RFC 9846 (July 2026, obsoletes 8446). RFC 9852 (BCP, July 2026) requires TLS 1.3 for new protocols. RFC 10015 deprecates obsolete TLS 1.2 key exchanges. [V: rfc-index]
10. **Gmail is ending POP fetching of other accounts** ("no longer supports new users" after Q1 2026, existing users "until January 2027") and tells users to "Set up automatic forwarding ... with your other email provider". Forwarding to Gmail must work well; a POP3 server is not worth building. [V: support.google.com/mail/answer/16604719]
11. **A Docker image cannot be a working internet MTA by default.** Most clouds block or throttle outbound TCP/25 [V2], containers rarely have a PTR record, and Docker NAT can hide client IPs. The image needs three explicit mail modes: sandbox (capture all outbound), relay (smarthost), direct (full MTA after a preflight). (section 10)
12. **A hosted domain needs eight DNS names**, five of which can be CNAMEs into the provider's zone so that keys and policies rotate without the customer touching DNS again. (section 6)

## 2. Status of every standard (as of 2026-11-22)

Status column values are copied from the RFC Editor index [V] unless marked. "v1" = needed in the first release: **Y** yes, **P** partial (scope given), **L** later, **N** no.

### 2.1 Core protocol and message format

| Item | Document | Status | Obsoletes / updates | v1 | Notes |
|---|---|---|---|---|---|
| SMTP | RFC 5321 (Oct 2008) | Draft Standard | obsoletes 2821; updates 1123; updated by 7504 | Y | Still the RFC in force. |
| SMTP revision | `draft-ietf-emailcore-rfc5321bis-44` (31 Jul 2025) | I-D in RFC Editor queue since 2025-03-18 (IESG state "RFC Ed Queue"); intended Internet Standard | will obsolete 5321, 1846, 7504, 7505 | Y | Implement against this text. Changes are mostly editorial (App. E): EHLO extra text is now MUST NOT, 452 is the "too many recipients" code, null MX and 521/556 are folded in, new extension registry model. No new smuggling text. [V: `$RFC/draft-ietf-emailcore-rfc5321bis-44.txt` App. E, §4.2.4.2, §4.5.3.1.10] |
| Message format | RFC 5322 (Oct 2008) | Draft Standard | obsoletes 2822; updates 4021; updated by 6854 | Y | |
| Message format revision | `draft-ietf-emailcore-rfc5322bis-12` (13 Jun 2024) | I-D in RFC Editor queue since 2025-03-18 (blocked on its cluster); intended Internet Standard | will obsolete 5322; update 3864, 4021 | Y | Adds a "Trace" column to header registries; tightens obs-syntax. |
| Applicability statement | `draft-ietf-emailcore-as-31` (9 Nov 2026) | I-D in RFC Editor queue (entered 2026-11-04); intended Proposed Standard | — | Y | §2.4.1: STARTTLS and 8BITMIME "MUST be supported". §2.4.2: PIPELINING, SMTPUTF8, RFC 3464/6533/6522 DSN formats, enhanced status codes "SHOULD". §6.5: "SMTP-senders MUST use confidentiality if it is available and accepted by the receiver." §3.2.1: `FOR` clause in Received only for single-recipient copies. [V: `$RFC/draft-ietf-emailcore-as-31.txt`] |
| Registry cleanup | `draft-ietf-emailcore-iana-cleanup-04` (18 Nov 2026) | WG draft | — | N | Watch only. |
| 521 / 556 reply codes | RFC 7504 | Proposed Standard | updates 1846, 5321 | Y | Absorbed by 5321bis. |
| Null MX | RFC 7505 | Proposed Standard | — | Y | `MX 0 .`; sender side fails with 556 / 5.1.10; receiver rejects senders with null MX using 550 / 5.7.27. Absorbed by 5321bis. |
| Group syntax in From | RFC 6854 | Proposed Standard | updates 5322 | P | Parse; never generate. AS §3.3 says support is patchy. |
| Expires header | RFC 10080 (Oct 2026) | Proposed Standard | updates 4021 | L | New. "Message creators can then indicate when a message expires". Cheap to honour in the client later. [V: `$RFC/rfc10080.txt` abstract] |

### 2.2 MIME and internationalization

| Item | Document | Status | Obsoletes / updates | v1 | Notes |
|---|---|---|---|---|---|
| MIME parts 1, 2, 3, 5 | RFC 2045, 2046, 2047, 2049 | Draft Standard | obsolete 1521, 1522, 1590 | Y | `mail-parser` 1.0.1 lists all of these as conformed [V: README]. |
| MIME part 4 | RFC 2048 | obsoleted | by RFC 4288 (itself obsoleted by RFC 6838, BCP 13) and RFC 4289 (BCP 13) | N | Registration procedure only. |
| Parameter continuations and charsets | RFC 2231 | Proposed Standard | updates 2045, 2047, 2183 | Y | Needed for attachment file names. |
| Content-Disposition | RFC 2183 | Proposed Standard | — | Y | |
| UTF-8 headers | RFC 6532 | Proposed Standard | obsoletes 5335; updates 2045 | Y | |
| SMTPUTF8 | RFC 6531 | Proposed Standard | obsoletes 5336 | Y | Receive and send. Protocol names in Received: `UTF8SMTP`, `UTF8SMTPA`, `UTF8SMTPS`, `UTF8SMTPSA` [V: `$RFC/rfc6531.txt` §4.3 table]. |
| Internationalized DSN/MDN | RFC 6533 | Proposed Standard | obsoletes 5337; updates 3461, 3464, 3798, 6522 | P | Generate `message/global-delivery-status` only when the original was SMTPUTF8. |
| Authentication for EAI | RFC 8616 | Proposed Standard | updates 6376, 7208, 7489 | Y | Convert U-labels to A-labels before SPF/DKIM/DMARC DNS queries. |
| SMTPUTF8 address rules | `draft-ietf-mailmaint-smtputf8-syntax-07` (16 Nov 2026), `draft-ietf-mailmaint-interoperable-addresses-03` (19 Nov 2026) | WG drafts, intended Proposed Standard | — | P | Use the "interoperable addresses" draft as the rule for which addresses Kin lets tenants *create*; accept the wider set inbound. [V: abstracts] |

### 2.3 SMTP service extensions

| Extension | Document | Status | v1 | Decision |
|---|---|---|---|---|
| PIPELINING | RFC 2920 | Internet Standard (STD 60) | Y | Server and client. EHLO, DATA, VRFY, EXPN, TURN, QUIT, NOOP "can only appear as the last command in a pipelined command group"; server "MUST NOT flush or otherwise lose the contents of the TCP input buffer" [V: `$RFC/rfc2920.txt` §3.1, §3.2]. |
| SIZE | RFC 1870 | Internet Standard (STD 10) | Y | Advertise a fixed limit; reject over-size at MAIL with 552 5.3.4. |
| 8BITMIME | RFC 6152 | Internet Standard (STD 71) | Y | Required by the AS draft. |
| CHUNKING (BDAT) | RFC 3030 | Proposed Standard | Y | Receive and send. BDAT has explicit lengths, so it has no end-of-data ambiguity. After a failed BDAT the server "MUST be prepared to accept and discard additional BDAT chunks already in the pipeline" [V: `$RFC/rfc3030.txt` §2]. |
| BINARYMIME | RFC 3030 | Proposed Standard | N | Do not advertise. Accepting it creates an obligation to re-encode for next hops that lack it. |
| ENHANCEDSTATUSCODES | RFC 2034 (PS), RFC 3463 (Draft Standard), RFC 5248 (BCP 138), RFC 7372 (PS, auth codes 5.7.20-5.7.26) | — | Y | Use the IANA registry values in section 4.6 [V: iana.org smtp-enhanced-status-codes-3.csv]. |
| DSN | RFC 3461 (Draft Standard, extension), RFC 3464 (Draft Standard, format), RFC 6522 (STD 73, multipart/report; obsoletes 3462) | — | P | Generate RFC 3464 DSNs always. Advertise `DSN` on submission (465/587) only; **not** on port 25 (D19). |
| STARTTLS | RFC 3207 | Proposed Standard; updated by RFC 7817 | Y | Required by the AS draft. Server "MUST discard any knowledge obtained from the client" after the handshake [V: `$RFC/rfc3207.txt` §4.2]. |
| Submission | RFC 6409 | Internet Standard (STD 72); updated by 8314 | Y | |
| Implicit TLS for submission and access | RFC 8314 | Proposed Standard; updated by RFC 8997 | Y | Port 465 "submissions" with implicit TLS; TLS 1.2 or later; STARTTLS on 587 kept "for this transition period" [V: `$RFC/rfc8314.txt` §3.3, §4]. Defines the `tls` clause for Received (§4.3). |
| AUTH | RFC 4954 | Proposed Standard | Y | Submission ports only, only after TLS. PLAIN over TLS is the mandatory mechanism [V: `$RFC/rfc4954.txt` §4]. |
| SASL PLAIN | RFC 4616 | Proposed Standard | Y | For app passwords. |
| SASL OAUTHBEARER | RFC 7628 | Proposed Standard | Y | Carries a Kith RFC 9068 access token. On failure return the `openid-configuration` URL so clients can discover the hub (profile in `draft-ietf-mailmaint-oauth-public-08`, WG draft, intended Informational: RFC 8414 metadata + RFC 7591 dynamic registration + PKCE + RFC 9207 + OAUTHBEARER) [V: draft lines 291-325, 399-412]. |
| SASL XOAUTH2 | none (Google/Microsoft convention) | not a standard | Y | Same token, different framing. Many clients only speak this [R]. |
| SASL SCRAM-SHA-256(-PLUS) | RFC 5802, RFC 7677, RFC 9266 (channel binding for TLS 1.3) | Proposed Standard | L | Only meaningful for password credentials. App passwords are high-entropy random strings, so PLAIN over TLS is adequate [A]. |
| REQUIRETLS | RFC 8689 | Proposed Standard | Y | `REQUIRETLS` MAIL parameter and `TLS-Required: No` header. Server advertises it only in the EHLO after STARTTLS [V: `$RFC/rfc8689.txt` §2, §3]. Small once the outbound TLS policy engine exists. |
| LIMITS | RFC 9422 (Feb 2024) | Proposed Standard | Y | Advertise `LIMITS RCPTMAX=100 MAILMAX=100`; honour the peer's values when sending. `RCPTDOMAINMAX` is per *session*, not per transaction [V: `$RFC/rfc9422.txt` §4.3], so do not use it for tenant splitting (step R7 in section 4). |
| FUTURERELEASE | RFC 4865 | Proposed Standard | Y | Submission only (`HOLDFOR`, `HOLDUNTIL`). JMAP `EmailSubmission` exposes it via `submissionExtensions` and `sendAt` [V: `$RFC/rfc8621.txt` lines 366-384, 4233]. |
| DELIVERBY | RFC 2852 | Proposed Standard | N | Rare. |
| MT-PRIORITY | RFC 6710 | Proposed Standard | N | Use internal queue classes instead. |
| VRFY / EXPN | RFC 5321 | — | N | Not advertised. Answer `502 5.5.1`. |
| ETRN, TURN, BURL, RRVS, NO-SOLICITING | RFC 1985, 5321, 4468, 7293, 3865 | — | N | |
| Client identity | `draft-storey-smtp-client-id-21` | individual draft | N | |

### 2.4 Message authentication

| Item | Document | Status | v1 | Notes |
|---|---|---|---|---|
| SPF | RFC 7208 | Proposed Standard; updated by 7372, 8553, 8616 | Y | 10 DNS-querying terms limit, "void lookups" SHOULD be limited to two [V: `$RFC/rfc7208.txt` §4.6.4]. No revision in progress (no SPF drafts on the datatracker in 2025-2026 [V]). |
| DKIM | RFC 6376 | Internet Standard (STD 76); updated by 8301, 8463, 8553, 8616 | Y | |
| DKIM crypto update | RFC 8301 | Proposed Standard | Y | "rsa-sha1 MUST NOT be used for signing or verifying"; signers "MUST use RSA keys of at least 1024 bits" and "SHOULD use RSA keys of at least 2048 bits"; verifiers must handle 1024 to 4096 bits and "MUST NOT consider signatures using RSA keys of less than 1024 bits as valid" [V: `$RFC/rfc8301.txt` §3.1, §3.2]. |
| DKIM Ed25519 | RFC 8463 | Proposed Standard | Y | Key record `v=DKIM1; k=ed25519; p=<base64 of 32-byte key>` [V: `$RFC/rfc8463.txt` App. A.2]. |
| DKIM2 | `draft-ietf-dkim-dkim2-spec-09` (1 Nov 2026), `-dkim2-dns-03` (2 Nov 2026), `-dkim2-bcp-01` (9 Sep 2026); `draft-gondwana-dkim2-authres-02` (18 Nov 2026) | DKIM WG drafts; spec intended Standards Track | P | Design for it now, ship behind an experimental flag (D7). New headers `DKIM2-Signature` and `Message-Instance`; algorithms RSA-SHA256, Ed25519-SHA256 and ML-DSA-44; keys live in the same `_domainkey` records as DKIM1. |
| Post-quantum DKIM1 | `draft-buck-dkim-pq-dkim1-00` (2 Nov 2026) | individual draft | N | Watch. |
| DMARC | RFC 9989 (May 2026) | Proposed Standard; obsoletes 7489, 9091 | Y | Evaluate per 9989. |
| DMARC aggregate reports | RFC 9990 (May 2026) | Proposed Standard; obsoletes 7489 | Y | XML namespace `urn:ietf:params:xml:ns:dmarc-2.0`; new elements `discovery_method` (`psl` or `treewalk`) and `testing` [V: `$RFC/rfc9990.txt` §3.1.1.5, App. A]. Parse both old and new schema. |
| DMARC failure reports | RFC 9991 (May 2026) | Proposed Standard; obsoletes 7489; updates 6591 | N | Do not send (privacy). Parse if received. |
| Old DMARC | RFC 7489 | Informational, obsoleted | — | Many receivers still run 7489 logic; Yahoo's FAQ still cites it [V]. |
| ARC | RFC 8617 | Experimental; `draft-ietf-dmarc-arc-to-historic-01` proposes Historic | P | Verify for diagnostics, seal on forward, never trust by default (D6). |
| Authentication-Results | RFC 8601 | Proposed Standard; obsoletes 7601 | Y | "MUST delete any discovered instance of this header field that claims ... to have been added within its trust boundary" [V: `$RFC/rfc8601.txt` §5]. |
| BIMI | `draft-brand-indicators-for-message-identification-15` (31 Oct 2026) plus `draft-svg-tiny-ps-abrotman-13`, `draft-brotman-ietf-bimi-guidance-16`, `draft-adams-bimi-reporting-12` | individual drafts, no WG, not RFCs | N | Record `default._bimi.<domain> TXT "v=BIMI1; l=<https SVG>; a=<https PEM>"`, optional `avp=`; requires DMARC at quarantine or reject [V: `$RFC/draft-brand-indicators-for-message-identification-15.txt` §4.3, §7]. Offer a DNS helper later. |

### 2.5 Transport security

| Item | Document | Status | v1 | Notes |
|---|---|---|---|---|
| TLS 1.3 | RFC 9846 (July 2026) | Proposed Standard; obsoletes 8446, 5246 and others | Y | |
| TLS recommendations | RFC 9325 (BCP 195), RFC 8996 (BCP 195), RFC 9852 (BCP, July 2026), RFC 9851 ("TLS 1.2 is in Feature Freeze"), RFC 10015 (July 2026) | — | Y | TLS 1.2 and 1.3 only. |
| Server identity | RFC 9525 (obsoletes 6125), RFC 7817 (email specifics) | Proposed Standard | Y | DNS-ID only; no Common Name fallback. |
| MTA-STS | RFC 8461 | Proposed Standard | Y | Both directions. "senders who implement MTA-STS validation MUST NOT allow MTA-STS Policy validation to override a failing DANE validation" [V: `$RFC/rfc8461.txt` §2]. |
| TLS-RPT | RFC 8460 | Proposed Standard | Y | Publish and ingest in v1; send daily reports in v1 if time allows, else first follow-up. |
| DANE for SMTP | RFC 7672 (with 7671, 6698) | Proposed Standard | Y | Outbound validation in v1 (needs a DNSSEC-validating resolver). Inbound: publish TLSA for the provider's MX hosts. |
| DNSSEC | RFC 9364 (BCP 237) | BCP | P | Provider zone must be signed for TLSA to count. Customer zones: optional, reported in the setup check. Microsoft: outbound DANE since March 2022, inbound DANE GA announced 28 Oct 2024 [V2]. |
| Combining DANE and MTA-STS | `draft-frickl-mta-sts-dnssec-policy-02` | individual, expired | N | |

### 2.6 Hygiene, reporting, lists

| Item | Document | Status | v1 | Notes |
|---|---|---|---|---|
| List-* headers | RFC 2369, RFC 2919 (List-Id) | Proposed Standard | Y | |
| One-click unsubscribe | RFC 8058 | Proposed Standard | Y | Sender: one HTTPS URI in `List-Unsubscribe`, `List-Unsubscribe-Post: List-Unsubscribe=One-Click`, both covered by a valid DKIM signature. Receiver: "MUST NOT perform a POST on the HTTPS URI without user consent"; no cookies; no redirects [V: `$RFC/rfc8058.txt` §3, §4]. |
| Abuse reports (ARF) | RFC 5965 (updated by 6650), RFC 6650, RFC 6449 (Informational) | Proposed Standard | Y | Ingest only. |
| MDN (read receipts) | RFC 8098 (STD 85), RFC 9007 (JMAP) | Internet Standard / PS | P | Parse and expose. Never send automatically (owner requirement 3). |
| Automatic responses | RFC 3834 | Proposed Standard | Y | `Auto-Submitted: auto-replied` on DSNs and auto-replies ("These should be changed to use auto-replied" for non-delivery reports) [V: `$RFC/rfc3834.txt` §5.2]. |
| Delivered-To | RFC 9228 | Experimental | Y | Added at delivery "at the current top"; a repeat for the same address "typically indicates a handling loop" [V: `$RFC/rfc9228.txt` §4]. Carries the owner's "default folder = the address it came in to". |
| Trace fields | RFC 5321 §4.4, RFC 5322 §3.6.7, RFC 3848 (Draft Standard, `with` types), RFC 8314 §4.3 (`tls` clause) | — | Y | |
| VERP | none; `draft-nurpmeso-smtp-verp-03` is an individual draft | not standardized | P | Own token format (D9). |
| SRS | none | not standardized | P | Own token format (D9). |
| Greylisting | RFC 6647 | Proposed Standard (applicability statement) | P | Off by default, selective (D12). |
| Domain control validation | `draft-ietf-dnsop-domain-verification-techniques-13` (22 Jun 2026) | DNSOP WG draft, intended BCP | Y | TXT at `_<provider>-challenge.<domain>` with a unique token; verify through a DNSSEC-validating resolver [V: `$RFC/draft-ietf-dnsop-domain-verification-techniques-13.txt` §6.1, §6.2, §9.7]. |
| Client autoconfiguration | RFC 6186 (SRV), `draft-ietf-mailmaint-autoconfig-07` (intended Informational), `draft-ietf-mailmaint-pacc-04` (intended Proposed Standard) | PS / WG drafts | L | Other agents cover client setup. |

### 2.7 Filtering

| Item | Document | Status | v1 | Notes |
|---|---|---|---|---|
| Sieve base | RFC 5228 | Proposed Standard; obsoletes 3028; updated by 5229, 5429, 6785, 9042 | P | Tests `address`, `envelope`, `header`, `size`, `exists`, `allof`/`anyof`/`not`; actions `keep`, `fileinto`, `redirect`, `discard`, `stop`. |
| Extensions needed first | RFC 5229 variables, 5230 + 6131 vacation, 5232 imap4flags, 5233 subaddress, 5429 reject/ereject, 3894 copy, 5231 relational, 5173 body, 5260 date/index, 5490 mailbox, 9042 mailboxid, 8579 special-use, 7352 duplicate, 5235 spamtest | Proposed Standard | P | `mailboxid` and `special-use` matter because Kin mailboxes are ids, not paths. `duplicate` is the standard loop/duplicate guard. |
| Extensions later | RFC 5293 editheader, 5435/5436 enotify, 6609 include, 5703 MIME tests, 6134 extlists, 5183 environment, 5463 ihave, 8580 fcc, 6785 imapsieve, 9671 processcalendar (Oct 2024) | Proposed Standard | L | RFC 9671 becomes relevant when the calendar app lands. |
| ManageSieve | RFC 5804 | Proposed Standard | L | Optional gateway on 4190. |
| JMAP for Sieve | RFC 9661 (Sep 2024) | Proposed Standard | Y | Primary management interface. |

### 2.8 Legacy access protocols

| Item | Document | Status | When | Notes |
|---|---|---|---|---|
| IMAP4rev2 | RFC 9051 | Proposed Standard; obsoletes 3501 | Second milestone | Gateway must also answer IMAP4rev1 clients. |
| Must-have set | In rev2 already: ENABLE (5161), IDLE (2177), LITERAL- (7888), MOVE (6851), UIDPLUS (4315), UNSELECT (3691), ESEARCH (4731), SEARCHRES (5182), LIST-EXTENDED (5258), LIST-STATUS (5819), SPECIAL-USE attributes (6154), NAMESPACE (2342), SASL-IR (4959), STATUS=SIZE (8438). Add: CONDSTORE + QRESYNC (7162), OBJECTID (8474), ID (2971), COMPRESS=DEFLATE (4978), UTF8=ACCEPT (9755, Mar 2025, obsoletes 6855), QUOTA (9208), APPENDLIMIT (7889), JMAPACCESS (9698, Jan 2025) | Proposed Standard | Second milestone | `draft-ietf-mailmaint-imap-extensions-suggestions-02` (WG, Informational) names as "most effective": COMPRESS, CONDSTORE/QRESYNC, ESEARCH, ID, IDLE, LITERAL+, MOVE, OBJECTID, SPECIAL-USE, UIDPLUS, and as "further": MULTISEARCH, NOTIFY, REPLACE. It says "New server implementations should target IMAP4rev2" [V: draft §3-§5]. OBJECTID maps one to one onto JMAP ids. |
| Nice to have | SORT/THREAD (5256), WITHIN (5032), SAVEDATE (8514), PREVIEW (8970), BINARY (3516), NOTIFY (5465), MULTISEARCH (7377), REPLACE (8508), PARTIAL (9394), UIDBATCHES (10022, July 2026) | Proposed Standard | Later | |
| Skip | ACL (4314), METADATA (5464), CATENATE, URLAUTH, UIDONLY (9586, Experimental), MESSAGELIMIT (9738, Experimental) | — | — | Sharing goes through Kith and JMAP Sharing (RFC 9670), not IMAP ACL. |
| OBJECTID revision | `draft-ietf-mailmaint-imap-objectid-bis-08` (19 Oct 2026) | WG draft | watch | |
| POP3 | RFC 1939 (STD 53), 2449, 5034 | Internet Standard | Never | Recommendation: do not build it (D17). |

## 3. Sender and receiver requirements of Gmail, Yahoo, Microsoft and Apple (2024-2026)

All four pages were fetched on 2026-11-22. Quotes are verbatim from the fetched text.

### 3.1 What each provider requires

| | Google (personal Gmail) | Yahoo (Yahoo, AOL) | Microsoft (outlook.com, hotmail.com, live.com) | Apple (icloud.com, me.com, mac.com) |
|---|---|---|---|---|
| Source | `support.google.com/a/answer/81126`, FAQ `support.google.com/a/answer/14229414` [V] | `senders.yahooinc.com/best-practices/`, `/faqs/` [V] | TechCommunity post 4399730, published 2 Apr 2025, updated 30 Apr 2025 [V via WebFetch]; `support.microsoft.com/.../fix-ndr-error-550-5-7-515-in-outlook-com` [V] | `support.apple.com/en-us/102322`, "Published Date: February 25, 2025" [V] |
| Who is "bulk" | "close to 5,000 messages or more" to personal Gmail within 24 hours, counted per primary domain; status never expires | "We will not specify a volume threshold" | "domains sending more than 5,000 emails per day" | "bulk email", no number |
| All senders | SPF or DKIM; "valid forward and reverse DNS records"; TLS; spam rate "below 0.3%"; RFC 5322 format; one address in From; valid Message-ID | SPF or DKIM; spam rate below 0.3%; valid forward and reverse DNS; "Comply with RFCs 5321 and 5322" | — | SPF and DKIM; DMARC policy published; reverse DNS; RFC 5321 and 5322 compliance |
| Bulk senders | SPF **and** DKIM; DMARC record ("can be set to none"); From aligned with the SPF or the DKIM domain | SPF **and** DKIM; "Publish a valid DMARC policy with at least p=none - DMARC must pass"; From aligned with SPF or DKIM domain | "SPF: Must Pass", "DKIM: Must Pass", DMARC "At least p=none and align with either SPF or DKIM (preferably both)" | as left; "All requirements must be met in order to send a bulk email. If not, the email will be rejected." |
| Future tightening | "It's likely that DMARC alignment with both SPF and DKIM will eventually be a sender requirement." | — | — | — |
| DKIM key | "1024 bits or longer"; 2048 recommended | "1024 bits or greater"; 2048 recommended | — | — |
| PTR | "The sending IP address must match the IP address of the hostname specified in the Pointer (PTR) record." | "valid, meaningful, non-generic reverse DNS"; "should reflect your domain name" | — | "Publish reverse DNS with your domain" |
| TLS | "Use a TLS connection for transmitting email" | — | — | — |
| Complaint rate | keep below 0.10%, "avoid ever reaching a spam rate of 0.30% or higher"; no mitigation above 0.3% until 7 consecutive days below it | below 0.3% | "List Hygiene & Bounce Management" recommended | "Periodically remove inactive subscribers" |
| Unsubscribe | Marketing and subscribed mail "must support one-click unsubscribe" (`List-Unsubscribe-Post: List-Unsubscribe=One-Click` plus an HTTPS `List-Unsubscribe`) and a visible body link; honour within 48 hours (recommended) | "functioning list-unsubscribe header, which supports one-click unsubscribe"; RFC 8058 POST "highly recommended"; "Honor unsubscribes within 2 days" | "Functional Unsubscribe Links" recommended | "Offer an unsubscribe link, so that the recipient can unsubscribe immediately." |
| Forwarders | "Change the envelope sender to reference your forwarding domain"; add `X-Forwarded-For:` or `X-Forwarded-To:`; do not modify signed content. **No mention of ARC** on either page | "If you forward emails, implement ARC" | FAQ recommends ARC for forwarding and lists | "Add ARC headers to forwarded emails." |
| Feedback | Postmaster Tools; `Feedback-ID: a:b:c:SenderId` header, must be covered by DKIM [V: `support.google.com/a/answer/6254652`]. Postmaster Tools v2 API replaced v1 and dropped the domain/IP reputation dashboards [V2] | Complaint Feedback Loop: "only supports DKIM-signed email and is a domain based service"; ARF reports; "An active CFL is needed for all DKIM domains" | SNDS and the Junk Mail Reporting Program [V: `sendersupport.olc.protection.outlook.com/snds/`] | "We don't offer a feedback loop (FBL)."; no allow list |
| Other | Stream separation "Consider using a unique domain or IP address to forward messages"; IDN per Unicode TR39 §5.2 | "Don't send bulk/marketing email from the same IPs you use to send user mail"; multiple-signature caveat (see below) | Safe-sender lists are not honoured for non-compliant mail | "segment marketing and transactional email streams" |

### 3.2 Dates and reply codes

| Date | Event | Source |
|---|---|---|
| 1 Feb 2024 | Google and Yahoo requirements take effect; gradual enforcement | [V] both pages |
| June 2024 | Google: one-click unsubscribe deadline 1 June; bulk senders above 0.3% lose mitigation. Yahoo: "Enforcement of the List-Unsubscribe policy will begin in June 2024" | [V] |
| 2 Apr 2025 | Microsoft announces rules for senders above 5,000/day | [V via WebFetch] |
| 5 May 2025 | Microsoft rejects non-compliant mail: `550; 5.7.515 Access denied, sending domain [SendingDomain] does not meet the required authentication level.` (the original plan was Junk first; the 29-30 April update changed it to reject) | [V via WebFetch]; NDR page [V] |
| 9 Sep 2025 | La Poste (laposte.net) makes authentication mandatory for all mail | [V2] |
| Nov 2025 | "Starting November 2025, Gmail is ramping up its enforcement on non-compliant traffic. Messages that fail to meet the email sender requirements will experience disruptions, including temporary and permanent rejections." | [V] Google FAQ |
| After Q1 2026 / Jan 2027 | Gmail stops POP fetching from other accounts for new / existing users and recommends forwarding | [V] `support.google.com/mail/answer/16604719` |
| Aug 2026 | M3AAWG Sender Best Common Practices v4.0: senders "must" have an SPF record on the 5321 domain, DKIM, DMARC, DMARC pass, one PTR per IP matching forward DNS, RFC 8058 one-click; "Consider 6 weeks of warm-up as an average"; smallest IPv6 allocation per customer is a /64 | [V, text extracted crudely from the PDF at `m3aawg.org/.../m3aawg-sender-best-common-practices-aug-27-2026.pdf`] |

Gmail reply codes for non-compliance [V: FAQ]:

| Code | Meaning |
|---|---|
| 4.7.23 / 5.7.25 | No PTR, or PTR forward lookup does not match the sending IP |
| 4.7.27 / 5.7.27 | SPF did not pass |
| 4.7.29 / 5.7.29 | Not sent over TLS |
| 4.7.30 / 5.7.30 | DKIM did not pass |
| 4.7.31 | No DMARC record or no policy in it |
| 4.7.32 | From not aligned with the SPF or DKIM organizational domain |
| 5.7.26 | Unauthenticated mail (guidelines page) |
| 4.7.28 | Quota exceeded: stop for 10 minutes, resume on a single connection, add connections one at a time |
| 550-5.7.1 | "does not meet IPv6 sending guidelines regarding PTR records and authentication" |

Note that Google reuses 5.7.27, 5.7.29 and 5.7.30 with meanings that differ from the IANA registry (null MX, ARC failure, REQUIRETLS) [V: both sources]. The outbound classifier must key on (remote operator, code), not on the code alone.

Yahoo statement that affects dual DKIM signing [V: FAQ]: "Yahoo evaluates all DKIM signatures and uses the results to determine DMARC alignment, to calculate reputation, and ascertain CFL fulfillment. If a mail message has multiple DMARC-aligned signatures and they do not all pass, Yahoo does not guarantee that it will pass DMARC."

### 3.3 What this means for a new hosting provider's outbound mail

1. **Treat the bulk rules as the floor for every tenant domain, at any volume.** A tenant cannot send until SPF, DKIM and DMARC for its domain verify in public DNS. Align both SPF and DKIM on every message (Google says this "will eventually be a sender requirement"; RFC 9989 §8 lists both as MUST for "full participation" [V]). Consequence: the envelope sender lives in the tenant's domain (D9).
2. **Every egress IP has exactly one PTR, the PTR name resolves back to that IP, and EHLO uses that name.** IPv6 egress stays off until the same is true for the v6 address. Check at startup and daily.
3. **Always offer and attempt TLS.** Gmail rejects cleartext (4.7.29 / 5.7.29).
4. **Complaint rate is a per-tenant budget.** Warn at 0.1%, throttle at 0.3% (Google and Yahoo thresholds). Carry a tenant identifier in a DKIM-signed `Feedback-ID` so Google's aggregate data and ARF reports can be attributed.
5. **Provider-level feedback needs a provider-level signature.** Yahoo's CFL and Google's FBL attribute by DKIM domain. A hosted service should add one extra, non-aligned DKIM signature with `d=<provider signing domain>` and enrol that domain once, in addition to the tenant's aligned signatures [A, the usual ESP pattern [R]].
6. **Bulk features must emit RFC 8058 headers and honour the POST within two days.** Person-to-person mail does not need them (Google FAQ: transactional mail is excluded).
7. **Forwarding is a first-class path** because Gmail now tells its users to forward instead of POP-fetch: rewrite the envelope sender, never touch signed content, do not forward spam, add `X-Forwarded-To`, and add an ARC set for the three providers that still ask for it.
8. **Error-aware backoff.** 4.7.28-style throttling means: pause the destination 10 minutes, restart with one connection, add one at a time. 4.7.2x/5.7.2x authentication codes mean a configuration fault: stop sending for that tenant domain and alert, do not retry blindly.
9. **Warm-up is real.** New IPs and new domains start with low caps and ramp over about six weeks, spread over the day, with deferral and complaint monitoring (M3AAWG; Google "Avoid introducing sudden volume spikes").
10. **Separate streams.** Person-to-person, bulk, system/transactional, and forwarded mail go out through different IP pools (Yahoo, Apple, Google all say so).

As a receiver, the same documents imply users expect Kin to: verify SPF, DKIM and DMARC and honour policy; show a one-click unsubscribe control for mail that carries valid RFC 8058 headers; and send DMARC aggregate reports (RFC 9989 §8: receivers "SHOULD send aggregate reports on at least a daily basis").

## 4. Inbound pipeline specification

Listeners:

| Port | Service | TLS | AUTH | Purpose |
|---|---|---|---|---|
| 25 | SMTP (MX) | STARTTLS offered, not required | never offered | Mail from the internet to hosted domains only |
| 465 | "submissions" | implicit TLS (RFC 8314 §3.3) | required before MAIL | Preferred submission port |
| 587 | submission | STARTTLS required before AUTH | required before MAIL | Compatibility; can be disabled |

Design rule for the whole section: **every decision that can refuse a message is made before the final `250` to DATA/BDAT, and after that `250` Kin never generates a bounce for mail it received from outside.** RFC 9989 §7.2 gives the reason ("fraudulent messages caught and rejected ... would then result in the annoying generation of such failure reports") and 5321bis §6.2 says bounces for hostile content "SHOULD NOT be sent" [V].

### 4.1 Ordered steps on port 25

DNS work (PTR, forward confirmation, DNSBL, SPF) starts as early as its inputs exist and runs concurrently; the step where the *result is consumed* is what the order below fixes.

| # | Stage | Check or action | On failure reply (basic, enhanced, text) | Basis |
|---|---|---|---|---|
| C1 | TCP accept | Global connection cap; per-IP cap (default 10); per-/24 and per-/48 cap; accept-rate token bucket | `421 4.3.2 Service busy, try again later` (global) or `421 4.7.0 Too many connections from your network`, then close | 5321bis §4.5.4.2 allows limits; §7.8 |
| C2 | TCP accept | If behind a load balancer: accept PROXY protocol v2 only from configured proxy addresses; otherwise the header is a protocol error | close | [A] |
| C3 | TCP accept | Local IP block list (operator, tenant-independent) | `554 5.7.1 Access denied` as the greeting, then only QUIT is accepted (`503 5.5.1` to anything else) | 5321bis §4.3.2: connection establishment may answer 521, 554, 556 or 450; §4.2.2: 554 as "connection-opening response" [V] |
| C4 | TCP accept | Start: PTR lookup, then A/AAAA of each PTR name to forward-confirm ("iprev", RFC 8601 §3); DNSBL/DNSWL lookups if configured | none yet (inputs to R8, D6, D8) | RFC 8601 §2.7.3, §3 [V] |
| C5 | Greeting | Wait a short interval (default 500 ms, 0 for known-good peers) before `220`. If the client sends bytes first, it is an "early talker" | `554 5.5.1 Protocol error: command before greeting`, close | RFC 2920 §3.1: client must wait for the greeting before pipelining [V]; technique from Postfix postscreen [R] |
| C6 | Greeting | `220 mx1.provider.example ESMTP` with the MX hostname, no software name or version | — | 5321bis §7.5 (information disclosure) [V: section list] |
| E1 | EHLO/HELO | Syntax: a domain or a bracketed address literal. Reject a bare IP, an empty argument, or control characters | `501 5.5.4 Invalid EHLO argument` | 5321bis §4.1.1.1 |
| E2 | EHLO/HELO | Argument equals one of our own hostnames or IPs while the peer is external | `550 5.7.1 EHLO name not permitted` | common practice [R] |
| E3 | EHLO/HELO | Does the EHLO name resolve to the client IP? Is it an address literal? Record as signals only. Reject only when *both* iprev failed and the name does not resolve, and the operator enabled it | (if enabled) `550 5.7.25 Reverse DNS validation failed` | AS draft §2.1 "the SMTP server may refuse", §2.2 [V]; RFC 7372 code [V: IANA] |
| E4 | EHLO reply | Before TLS: `PIPELINING`, `SIZE 52428800`, `8BITMIME`, `SMTPUTF8`, `ENHANCEDSTATUSCODES`, `CHUNKING`, `LIMITS RCPTMAX=100 MAILMAX=100`, `STARTTLS`. After TLS: the same without `STARTTLS`, plus `REQUIRETLS`. Never `AUTH`, `DSN`, `VRFY`, `ETRN`, `BINARYMIME` on port 25 | — | section 2.3; RFC 8689 §2 [V]; "MUST NOT list capabilities ... for which they will return 502" (5321bis §4.2.4.1 [V]) |
| T1 | STARTTLS | Parameters present | `501 5.5.4 Syntax error (no parameters allowed)` | RFC 3207 §4 [V] |
| T2 | STARTTLS | TLS already active | `503 5.5.1 TLS already active` | RFC 3207 §4.2 [V] |
| T3 | STARTTLS | **The read buffer must be empty when `220 2.0.0 Ready to start TLS` is sent.** Bytes pipelined after `STARTTLS<CRLF>` are an injection attempt | close without reply | section 7, threat T7 |
| T4 | STARTTLS | Handshake with TLS 1.2 or 1.3, certificate for the MX hostname, no client certificate requested. Certificate store unavailable | `454 4.7.0 TLS not available due to temporary reason` | RFC 3207 §4 [V] |
| T5 | After TLS | Forget the earlier EHLO and all session state; require a new EHLO | `503 5.5.1 Send EHLO first` | RFC 3207 §4.2 "MUST discard any knowledge obtained from the client" [V] |
| T6 | Policy | TLS is **not** required on port 25 ("A publicly-referenced SMTP server MUST NOT require use of the STARTTLS extension in order to deliver mail locally", RFC 3207 §4 [V]). Exception: a tenant rule "require TLS from sender domain X" | `530 5.7.0 Must issue a STARTTLS command first` at MAIL | RFC 3207 §4 |
| M1 | MAIL FROM | One transaction at a time; EHLO seen | `503 5.5.1 Bad sequence of commands` | |
| M2 | MAIL FROM | Parse reverse-path: local-part at most 64 octets, domain at most 255, path at most 256; no CR, LF, NUL or unquoted space; accept and strip obsolete source routes; `<>` is valid | `501 5.1.7 Bad sender address syntax` | 5321bis §4.5.3.1 [V] |
| M3 | MAIL FROM | Parameters: `SIZE=`, `BODY=7BIT` or `8BITMIME`, `SMTPUTF8`, `REQUIRETLS` (TLS sessions only). Anything else, including `RET`, `ENVID`, `AUTH`, `BODY=BINARYMIME`, `MT-PRIORITY`, `BY` | `555 5.5.4 MAIL FROM parameter not recognized or not implemented` | 5321bis §4.1.1.11, §4.2.2 ("555 MAIL FROM/RCPT TO parameters not recognized or not implemented") [V] |
| M4 | MAIL FROM | `SIZE=` larger than the limit | `552 5.3.4 Message size exceeds fixed maximum message size` | RFC 1870 §6.1 ("552 message size exceeds fixed maximum message size") [V]; IANA X.3.4 [V] |
| M5 | MAIL FROM | Non-ASCII in the address without the `SMTPUTF8` parameter | `553 5.6.7 Non-ASCII address requires SMTPUTF8` | RFC 6531; IANA X.6.7 [V] |
| M6 | MAIL FROM | Sender domain (after A-label conversion) must have an MX, A or AAAA record. NXDOMAIN | `550 5.1.8 Sender domain does not exist` | 5321bis §6.2 permits refusing invalid return addresses with "near-certainty" [V] |
| M7 | MAIL FROM | DNS temporary failure for the sender domain | `451 4.1.8 Sender domain lookup failed, try again` | |
| M8 | MAIL FROM | Sender domain publishes a null MX | `550 5.7.27 Sender address has null MX` | RFC 7505 §4: "SHOULD use a 550 reply code ... and a 5.7.27 enhanced status code" [V]; IANA X.7.27 [V] |
| M9 | MAIL FROM | Start SPF: identity = MAIL FROM, or `postmaster@<EHLO name>` when the reverse-path is null. Do **not** reject here | none (input to D6) | RFC 7208 §2.4, §4.3 ("If the <sender> has no local-part, substitute the string postmaster") [V]; RFC 9989 §7.1 warns that rejecting on SPF before DATA loses a DKIM-aligned pass and hides the message from DMARC reports [V] |
| M10 | MAIL FROM | Rate limits per client IP and per sender domain | `450 4.7.1 Rate limit exceeded, try again later` | |
| R1 | RCPT TO | MAIL seen | `503 5.5.1 Need MAIL command` | |
| R2 | RCPT TO | Parse forward-path as M2; parameters none accepted | `501 5.1.3 Bad recipient address syntax` / `555 5.5.4` | |
| R3 | RCPT TO | **Relay check first.** The recipient domain (A-label, lower case) must be a verified, active hosted domain. Otherwise refuse. Never a 4xx, never accept | `550 5.7.1 Relaying denied` | open relay prevention; RFC 2505 (BCP 30) [R] |
| R4 | RCPT TO | Tenant suspended | `450 4.2.1 Mailbox temporarily disabled` for a grace period (default 7 days), then `550 5.2.1 Mailbox disabled` | IANA X.2.1 [V] |
| R5 | RCPT TO | Resolve the address in this exact order: (1) exact match of the whole local-part against mailboxes, aliases and lists, compared case-insensitively (ASCII lower-casing; NFC plus simple case folding for non-ASCII), stored case preserved; (2) if the domain enables subaddressing: split at the first delimiter (default `+`) and match the base, keep the detail; (3) alias-domain mapping (domain B is an alias of domain A: retry steps 1-2 in A); (4) the domain's catch-all, if any, and flag the delivery `catch_all`; (5) no match | `550 5.1.1 Recipient address rejected: user unknown` | AS draft §4.1: only the final delivery system interprets the local-part, treat case as probably equivalent, never change case in transit [V]; RFC 5233 for `:user`/`:detail` |
| R6 | RCPT TO | Directory harvesting: more than 5 unknown recipients in a session, or more than 20 per IP per hour | `421 4.7.0 Too many invalid recipients`, close | [A] |
| R7 | RCPT TO | **One tenant per transaction.** If this recipient belongs to a different tenant than the first accepted recipient, defer it. The client re-sends it in the next transaction. This is what makes a per-tenant accept/reject decision possible after DATA, where SMTP allows only one reply for all recipients | `452 4.5.3 Too many recipients in this transaction, send separately` | 5321bis §4.5.3.1.10: 452 is the code for recipient limits and clients retry the rest [V]. `LIMITS RCPTDOMAINMAX` is per session, so it is not used [V: RFC 9422 §4.3] |
| R8 | RCPT TO | More than `RCPTMAX` (100) recipients | `452 4.5.3 Too many recipients` | 5321bis §4.5.3.1.8, §4.5.3.1.10 [V] |
| R9 | RCPT TO | Mailbox over quota | `452 4.2.2 Mailbox full`; after 14 days continuously over quota `552 5.2.2 Mailbox full` | IANA X.2.2 [V] |
| R10 | RCPT TO | Recipient's or tenant's block list matches the envelope sender or client IP | `550 5.7.1 Recipient does not accept mail from this sender` | |
| R11 | RCPT TO | Selective greylisting (D12): only when the client has no forward-confirmed PTR, or is listed on a low-confidence DNSBL, and the tuple (IP /24 or /64, MAIL FROM, first RCPT) has not retried within 1 minute to 24 hours | `450 4.7.1 Greylisted, please retry` | RFC 6647 §5: tuple, 1 min-24 h window, entries kept at least a week, shared across MXes, 450 or 421 [V] |
| D1 | DATA | No accepted recipient | `503 5.5.1 No valid recipients` | 5321bis §4.3.2: DATA may fail with 503 or 554 ("no valid recipients") [V] |
| D2 | DATA | Unauthorized pipelining: bytes already buffered after `DATA<CRLF>` before `354` is sent | `503 5.5.0 Protocol synchronization error`, close | RFC 2920 §3.1: DATA must be last in a group [V] |
| D3 | DATA body | Stream to the blob store while reading. End of data is **only** `<CRLF>.<CRLF>`. Un-stuff a leading dot. A bare CR or a bare LF anywhere marks the message `bare_newline` | see D5 | 5321bis §2.3.8, §4.1.1.4 "MUST NOT be treated as equivalent" [V] |
| D4 | BDAT | Each chunk size is known up front. Unknown BDAT after `LAST` gets `503`. `BODY=BINARYMIME` is not offered. Apply the same content checks as DATA once `LAST` arrives | `503 5.5.1`; after an error the client must RSET | RFC 3030 §2 [V] |
| D5 | End of data | Content rules, evaluated after the proper terminator has been read so the stream stays synchronized: total size over the limit (`552 5.3.4 Message too big`); `bare_newline` set (`554 5.6.0 Bare CR or LF in message, see RFC 5321 section 2.3.8`, then close the connection); NUL octet (`554 5.6.0`); a line longer than 65,536 octets (`554 5.6.0 Line too long`); header section over 256 KiB or more than 1,000 header fields (`554 5.6.0`) | as listed | sizes are [A]; RFC line limit is 998+CRLF, lines up to 64 KiB are tolerated but flagged |
| D6 | End of data | Loop detection: 100 or more `Received` fields; or 3 or more `Received` fields written by this installation; or a `Delivered-To` for the target address **together with** one of our own Received fields | `554 5.4.6 Routing loop detected` | 5321bis §6.3 "normally at least 100 Received entries" [V]; RFC 9228 §4 [V]; the "together with" guard stops an attacker from forging `Delivered-To` to block a victim [A] |
| D7 | End of data | Header sanity: exactly one `From` field that parses to at least one mailbox; at most one each of `Date`, `Sender`, `Reply-To`, `To`, `Cc`, `Message-ID`, `Subject` | `554 5.6.0 Message violates RFC 5322 (multiple From header fields)` | RFC 5322 §3.6; RFC 6376 §8.15; RFC 9989 §5.3.1 (DMARC cannot evaluate zero or several Author Domains) [V]; Google "From: headers should include only one email address" [V] |
| D8 | End of data | Remove untrusted instances of headers Kin itself writes: `Authentication-Results` carrying our authserv-id (MUST, RFC 8601 §5), `Return-Path`, `X-Kin-*`, `BIMI-Location`, `BIMI-Indicator`. Keep `ARC-*`, `DKIM-Signature`, `Received`, `Delivered-To` | — | RFC 8601 §5 [V]; BIMI draft §7.8 [V: section title] |
| D9 | End of data | Authentication, all concurrent, total DNS budget 20 s: (a) iprev from C4; (b) SPF from M9, plus HELO identity; (c) DKIM1: verify at most 8 signatures, From-aligned ones first; (d) DKIM2 chain if the feature flag is on and the headers exist, with the envelope; (e) ARC chain validation if present (at most 10 sets evaluated, more is `arc=fail`); (f) DMARC per RFC 9989: Author Domain from the single From field, policy discovery by tree walk, alignment of the SPF-pass domain and each DKIM-pass `d=` | none here | RFC 9989 §5.3, App. B.3.1 [V]; RFC 8617 §4.2.1 "Instance tag values can range from 1-50" [V] |
| D10 | End of data | Write one `Authentication-Results` field with a fixed authserv-id shared by all MX nodes (for example `mx.provider.example`): `iprev=`, `spf=` with `smtp.mailfrom` and `smtp.helo`, one `dkim=` per signature with `header.d`, `header.s`, `header.a` (and `header.b` from RFC 6008 [R]), `arc=`, `dmarc=` with `header.from` and `policy.dmarc` | — | RFC 8601 §2.7 [V]; RFC 9989 §9.1 registers `header.from` and `policy.dmarc` [V] |
| D11 | End of data | Spam and malware verdict: built-in policy engine, then the optional external scanner (section 8.3) with a 10 s timeout. Scanner unavailable: accept, mark `unscanned`, rescan asynchronously | score at or above the reject threshold: `550 5.7.1 Message rejected as spam`; malware: `550 5.7.1 Message contains malware` | reject at SMTP time, never bounce |
| D12 | End of data | Combine (section 4.2) | per section 4.2 | |
| D13 | End of data | Tenant-level and user-level Sieve. `ereject`/`reject` becomes an SMTP refusal when every recipient of the transaction agrees; otherwise that recipient's copy is dropped and logged. `redirect` and `vacation` are queued, not executed inline | `550 5.7.1 <text from the script>` | RFC 5429: ereject "will always favor protocol-level message rejection" [V: abstract, §2.1] |
| D14 | Commit | Prepend `Received` (with `ESMTP`/`ESMTPS`/`UTF8SMTP`/`UTF8SMTPS`, the `tls <cipher>` clause, and `for <rcpt>` only when there is exactly one recipient). Persist the blob and the delivery rows in one database transaction. Only then reply | success: `250 2.0.0 Ok: queued as <id>`; storage failure: `451 4.3.0 Temporary server error` | 5321bis §4.4, AS draft §3.2.1, RFC 8314 §4.3 [V] |
| D15 | Commit | Duplicate guard: same envelope, same Message-ID and same body hash within 24 hours means the sender timed out and retried. Answer `250`, store once | — | RFC 1047 problem, cited by 5321bis §4.5.3.2.6 [V] |
| P1 | After 250 | Per recipient: prepend `Delivered-To: <address the message was delivered to>` and set the JMAP-visible `deliveredTo` property; file into the mailbox chosen by Sieve, else the default rule (owner's idea: a mailbox per receiving address), else Inbox; Junk when quarantined | never an SMTP reply, never a bounce | RFC 9228 §4 [V] |
| P2 | After 250 | Asynchronous: DMARC result row for aggregate reporting, TLS statistics, DSN/ARF/DMARC-report/TLS-report recognition and parsing, indexing, queued auto-replies | — | RFC 9989 §5.3.7 [V] |

Timing: the reply to end-of-data must arrive well inside the sender's 10-minute "DATA Termination" timer (5321bis §4.5.3.2.6 [V]). Target under 15 seconds, hard cap 60 seconds; past the cap, accept without the slow check rather than time out.

Server-side timeouts: 5 minutes waiting for each command (5321bis §4.5.3.2.7 "SHOULD have a timeout of at least 5 minutes" [V]); under connection pressure drop to 30 seconds for sessions that have not yet completed a transaction [A, deliberate deviation under load]. Maximum 20 protocol errors per session, then `421 4.7.0 Too many errors`.

### 4.2 How SPF, DKIM, ARC and DMARC results combine

Evaluation order is SPF, DKIM, (DKIM2), ARC, DMARC. The first three are independent and run in parallel. DMARC consumes the SPF and DKIM results. ARC never changes the DMARC result; it only informs the override rule below. This is the order RFC 9989 App. B.3.1 describes [V].

| Condition | Action | Reply if refused |
|---|---|---|
| DMARC pass | Continue to spam scoring | — |
| No DMARC record for the Author Domain (tree walk found none) | DMARC "none". SPF `fail` with no passing DKIM counts as a strong spam signal, not a refusal | — |
| DMARC fail, effective policy `none` | Deliver; "discovered policies of p=none MUST NOT modify existing mail handling processes" | — |
| DMARC fail, policy `quarantine` (or `reject` with `t=y`) | Deliver to Junk with reason `dmarc` | — |
| DMARC fail, policy `reject`, **no** indirect-flow evidence | Refuse | `550 5.7.1 Email rejected per DMARC policy for <domain>` |
| DMARC fail, policy `reject`, indirect-flow evidence present: a `List-Id`/`List-Post` header, a valid ARC chain whose newest sealer is on the operator's trusted-sealer list, a DKIM2 chain that verifies, or a recipient-configured "I forward from X" rule matching the client | Junk, and record `PolicyOverride` (`mailing_list`, `forwarded` or `trusted_forwarder`) for the aggregate report | — |
| DMARC fail and the Author Domain is a domain hosted on this installation, mail arrived on port 25 | Refuse regardless of the published policy unless the tenant disabled "protect my domain from spoofing" | `550 5.7.1 Unauthenticated mail from <domain> is not accepted here` |
| DNS temporary error during SPF, DKIM key fetch or DMARC lookup | Result `temperror`; deliver with the result recorded. For hosted domains and for domains on the operator's "protected" list: defer | `451 4.7.24 SPF validation error` / `451 4.7.5 Temporary key lookup failure` / `451 4.7.1 DMARC policy lookup failed` |
| Multiple From, or From unparsable | Already refused at D7 | |

Basis: RFC 9989 §5.4 ("SHOULD NOT reject messages solely because of a published policy of reject"), §7.4 ("MUST NOT reject ... solely on the basis of a p=reject policy ... In the absence of other knowledge and analysis, Mail Receivers MUST treat such failing mail as if the policy were p=quarantine"), §7.2 (reply text example `550 5.7.1 Email rejected per DMARC policy for example.com`, and "best done with a 4xy" for deferrals), §5.4 (`PolicyOverride` reporting) [V]. The refusal row satisfies §7.4 because the absence of every indirect-flow indicator is the "other knowledge and analysis".

ARC results are never trusted from an unknown sealer: "Receivers ... should not make delivery decisions based on ARC chain validity without robust reputational trust signals" [V: arc-to-historic draft §4]. The trusted-sealer list ships empty.

### 4.3 Differences on the submission ports (465, 587)

| Step | Rule | Reply |
|---|---|---|
| EHLO | Adds `AUTH PLAIN OAUTHBEARER XOAUTH2`, `DSN`, `FUTURERELEASE <max-interval> <max-datetime>`, `REQUIRETLS`. On 587 `AUTH` appears only after STARTTLS | |
| AUTH | Credentials go to Kith. PLAIN = app password (a Kith-issued, scoped, revocable credential). OAUTHBEARER/XOAUTH2 = RFC 9068 access token whose audience is this mail service | `235 2.7.0 Authentication successful`; `535 5.7.8 Authentication credentials invalid`; `454 4.7.0 Temporary authentication failure`; `504 5.5.4 Unrecognized authentication type`; `530 5.7.0 Authentication required` for MAIL before AUTH [V: IANA, RFC 4954 §6] |
| AUTH abuse | 5 failures per session; throttling per account and per IP | `421 4.7.0 Too many authentication failures`, close |
| MAIL FROM | The authenticated principal must be allowed to use this envelope sender (Kith/Cedar decision: own address, alias, or delegated send-as) | `550 5.7.1 Sender address not permitted for this account` (JMAP analogue `forbiddenMailFrom`) |
| Header From | Same check for the From field after DATA; send-on-behalf adds `Sender:` | `550 5.7.1 From address not permitted` (JMAP analogue `forbiddenFrom`) |
| RCPT TO | Any domain. Per-user and per-tenant quotas (recipients per day, messages per minute) | `450 4.7.1` when a short window is exceeded, `550 5.7.1 Daily sending quota exceeded` for the day cap |
| DATA | Same strict line-ending rule: bare CR/LF is refused, never repaired silently. Add `Date` and `Message-ID` if missing (RFC 6409 §8.2 "MAY add", §8.3 "SHOULD add or replace" [V]); remove `Bcc`; never rewrite From. Outbound spam check. `Received` uses `ESMTPSA` and does **not** record the client's IP address or EHLO name | `554 5.6.0` for malformed content |
| DSN parameters | `RET`, `ENVID`, `NOTIFY`, `ORCPT` accepted and stored with the submission | |
| FUTURERELEASE | `HOLDFOR`/`HOLDUNTIL` stored as `not_before` on the queue entry | |

### 4.4 Authorization points that belong to Kith

| Point | Question asked | Where |
|---|---|---|
| SASL / JMAP authentication | Is this token or app password valid, for which identity, with which scopes? | submission step AUTH |
| Send-as | May principal P send with envelope sender E and From F? | submission MAIL and DATA |
| Domain administration | May P add a domain, rotate DKIM keys, change the catch-all, read the queue of tenant T? | management API |
| Forwarding | May mailbox M redirect mail to an external address (tenant policy)? | Sieve `redirect`, alias creation |
| Queue visibility | A queued message is visible to the sending tenant only | management API |

### 4.5 Rust shape of the inbound stages

```rust
pub enum Verdict {
    Accept,
    Reject { code: u16, enhanced: (u8, u16, u16), text: String, close: bool },
    Defer  { code: u16, enhanced: (u8, u16, u16), text: String },
    Quarantine { reason: QuarantineReason },   // deliver to Junk, never refuse
    Discard { reason: String },                // per-recipient, logged, never silent for the whole message
}

#[async_trait]
pub trait InboundPolicy: Send + Sync {
    async fn on_connect(&self, s: &mut Session) -> Verdict;
    async fn on_ehlo(&self, s: &mut Session, name: &HeloName) -> Verdict;
    async fn on_mail(&self, s: &mut Session, from: &ReversePath, p: &MailParams) -> Verdict;
    async fn on_rcpt(&self, s: &mut Session, to: &ForwardPath) -> RcptVerdict; // carries the resolved mailbox
    async fn on_message(&self, s: &Session, m: &ReceivedMessage, a: &AuthResults) -> Verdict;
}
```

Authentication calls map directly onto `mail-auth` 0.15 (signatures as shown in its README [V]):

```rust
let msg   = AuthenticatedMessage::parse(raw).ok_or(Malformed)?;          // or MessageStream for streaming
let spf   = auth.verify_spf(SpfParameters::mail_from(ip, helo, our_host, mail_from)).await;
let dkim  = auth.verify_dkim(&msg).await;                                // Vec of per-signature results
let dmarc = auth.verify_dmarc(DmarcParameters::new(&msg, &dkim, mail_from_domain, &spf)).await;
let arc   = auth.verify_arc(&msg).await;                                 // crate feature "arc"
let dkim2 = auth.verify_dkim2(&msg, Envelope::new(mail_from, rcpts)).await;
let ar    = AuthenticationResults::new("mx.provider.example")
              .with_spf_result(&spf, &spf_params)
              .with_dkim_results(&dkim, msg.first_from_address())
              .with_dmarc_result(&dmarc);
```

### 4.6 Enhanced status codes used above (IANA registry, fetched 2026-11-22 [V])

`X.1.1` bad destination mailbox; `X.1.8` bad sender's system address; `X.1.10` recipient address has null MX (556); `X.2.1` mailbox disabled; `X.2.2` mailbox full; `X.3.4` message too big for system; `X.4.6` routing loop detected; `X.4.7` delivery time expired; `X.5.3` too many recipients; `X.6.7` non-ASCII addresses not permitted; `X.7.1` delivery not authorized; `X.7.8` authentication credentials invalid; `X.7.20` no passing DKIM signature; `X.7.23` SPF validation failed; `X.7.24` SPF validation error; `X.7.25` reverse DNS validation failed; `X.7.26` multiple authentication checks failed; `X.7.27` sender address has null MX; `X.7.29` ARC validation failure; `X.7.30` REQUIRETLS support required.

## 5. Outbound pipeline specification

### 5.1 Queue model

The queue lives in Postgres (the owner's storage constraint); message bodies are immutable blobs in S3 or Postgres. One row per recipient, because SMTP outcomes are per recipient.

```sql
create table submission (              -- one per accepted outbound message
  id            uuid primary key,      -- also used as ENVID and in bounce tokens
  tenant_id     uuid not null,
  principal     text not null,         -- Kith identity that submitted it
  blob_key      text not null,         -- raw RFC 5322 octets, byte-exact
  blob_sha256   bytea not null,
  size_octets   bigint not null,
  mail_from     text not null,         -- envelope sender, always in the tenant's domain (D9); '' for DSNs
  stream        text not null,         -- 'person' | 'bulk' | 'system' | 'forward' | 'dsn' | 'report'
  smtputf8      boolean not null,
  body_8bit     boolean not null,
  require_tls   smallint not null,     -- 0 default, 1 REQUIRETLS, 2 "TLS-Required: No"
  dsn_ret       text, dsn_envid text,
  not_before    timestamptz,           -- FUTURERELEASE / JMAP sendAt
  created_at    timestamptz not null,
  expires_at    timestamptz not null
);
create table delivery (                -- one per recipient
  id            uuid primary key,
  submission_id uuid not null references submission,
  rcpt          text not null, orcpt text, notify text,
  rcpt_domain   text not null,         -- A-label, lower case
  pool          text not null,         -- egress IP pool
  state         text not null,         -- scheduled | leased | delivered | relayed | failed | expired | canceled | frozen
  attempts      int  not null default 0,
  next_attempt  timestamptz not null,
  lease_owner   text, lease_until timestamptz, lease_count int not null default 0,
  last_code     int, last_enhanced text, last_text text, last_mx text, last_ip inet,
  tls_policy    text, tls_result text  -- feeds TLS-RPT
);
create index on delivery (pool, rcpt_domain, next_attempt) where state = 'scheduled';
create table destination (             -- backoff and concurrency state per (pool, MX group)
  pool text, mx_group text, max_conn int, cur_conn int, paused_until timestamptz,
  fail_streak int, last_error text, primary key (pool, mx_group)
);
```

Rules:

1. Workers claim work with `select ... for update skip locked`, grouped by `(pool, rcpt_domain)`, so one connection carries many messages and many recipients. `LISTEN/NOTIFY` wakes workers on new submissions; the first attempt is immediate.
2. A lease has an expiry. A worker crash returns the rows to `scheduled`. Three lease expiries without a recorded outcome move the delivery to `frozen` and raise an alert (queue-poisoning guard, T4).
3. Scheduling is fair across tenants: weighted round robin over tenants inside each pool, so one tenant's burst cannot starve the rest.
4. DSNs and reports use their own streams with shorter lifetimes, so they never compete with user mail.
5. Recipients of the same submission that share an MX group go in one transaction, up to the peer's `LIMITS RCPTMAX` or 100 ("the SMTP client SHOULD use the command sequence: MAIL, RCPT, RCPT, ..., RCPT, DATA" [V: 5321bis §4.5.4.1]).
6. A connection lost after the final dot and before the reply is a temporary failure and is retried; duplicates are possible and accepted (RFC 1047). The client waits the full 10 minutes for the reply first [V: 5321bis §4.5.3.2.6].
7. The JMAP `EmailSubmission` object is a view of these rows: `undoStatus` (`pending` until the first attempt starts, cancel = `canceled`), `deliveryStatus[rcpt].smtpReply` = `last_code last_enhanced last_text`, `delivered` = `queued`/`yes`/`no`/`unknown`, `dsnBlobIds` for returned DSNs [V: `$RFC/rfc8621.txt` §7].

### 5.2 Per-destination concurrency, retry and expiry

Concurrency is tracked per `(pool, MX group)` where the MX group is the sorted set of MX hostnames (all domains hosted at one provider share its limits).

| Parameter | Default | Basis |
|---|---|---|
| Connections per MX group and pool | start 1, add 1 after each fully successful batch, cap 5 (cap 20 for an operator-maintained list of very large receivers) | Gmail: "increase the number of connections one at a time" [V] |
| Messages per connection | 100 or the peer's `LIMITS MAILMAX` | RFC 9422 [V] |
| On a throttling reply (421, 450/451/452 with 4.7.x, Gmail 4.7.28) | close; pause the destination 10 minutes; resume with 1 connection | Gmail guideline [V] |
| On connect failure to every MX | exponential pause per destination: 5, 15, 30, 60, 120, 240 minutes | 5321bis §4.5.4.1 "SHOULD keep a list of hosts it cannot reach" [V] |
| TCP connect timeout | 30 s per address | [A] |
| Protocol timeouts | greeting 5 min, MAIL 5 min, RCPT 5 min, DATA initiation 2 min, data block 3 min, DATA termination 10 min | 5321bis §4.5.3.2 minimums [V] |

Retry schedule per delivery, with ±20% jitter:

| Failure class | Intervals after each failed attempt | Reasoning |
|---|---|---|
| 4xx reply after connecting (greylisting, rate limit, mailbox full) | 2 min, 5 min, 10 min, 15 min, 30 min, 1 h, 2 h, then every 4 h | Passes greylisting quickly (RFC 6647 minimum window 1 minute [V]); 5321bis allows "more sophisticated and variable strategies ... when the SMTP client can determine the reason" [V]. Stalwart's default list is 2, 5, 10, 15, 30 min, 1 h, 2 h, 24 h, 72 h [V: stalw.art/docs/mta/outbound/schedule] |
| Host unreachable, TLS policy failure, DNS temporary failure | 5 min, 15 min, 30 min, 1 h, 2 h, then every 4 h | 5321bis: "retry interval SHOULD be at least 30 minutes" in general, "two connection attempts in the first hour" [V]; this is slightly more eager in the first half hour |

| Event | Default | Basis |
|---|---|---|
| Delay notice (`Action: delayed`) | at 4 hours and again at 24 hours, only for stream `person`, only if the recipient's NOTIFY permits (absent NOTIFY "may be interpreted as either NOTIFY=FAILURE or NOTIFY=FAILURE,DELAY" [V: RFC 3461 §4.1]) | [A] |
| Expiry, user mail | 5 days | 5321bis §4.5.4.1 "the give-up time generally needs to be at least 4-5 days" [V] |
| Expiry, DSNs and reports | 24 hours | 5321bis: "MAY be appropriate to set a shorter maximum number of retries for non-delivery notifications" [V]; RFC 8460 §5.5 "up to 24 hours" for TLS reports [V] |
| Expiry result | `Action: failed`, `Status: 4.4.7` (delivery time expired) | IANA X.4.7 [V] |

All of these are configuration, as 5321bis requires ("The parameters to the retry algorithm MUST be configurable").

Reply classification:

| Reply | Scope | Action |
|---|---|---|
| 2xx to RCPT then 2xx to end of data | recipient | `delivered` (or `relayed` when the recipient asked for `NOTIFY=SUCCESS` and the peer did not offer DSN [V: RFC 3461 §5.2.2 "the client MUST issue a relayed DSN"]) |
| 5xx to RCPT | recipient | `failed`, permanent |
| 4xx to RCPT | recipient | retry |
| 5xx to MAIL or to end of data | all recipients in the transaction | `failed`. Do not try another MX. "5yz responses to the MAIL command MUST NOT be cached" [V: 5321bis §4.5.4.1] |
| 4xx to MAIL or end of data, 421 at any time | transaction | retry, next MX first |
| 554 or 521 as the greeting, connection refused, timeout | host | try next address, next MX |
| 556 or null MX in DNS | domain | `failed`, `5.1.10` immediately |
| 452 to RCPT after some were accepted | remaining recipients | send what was accepted, re-queue the rest immediately |
| Authentication policy rejections from large receivers (for example Gmail 5.7.26, 5.7.27, 5.7.30, Microsoft 5.7.515) | tenant domain | `failed`, plus suspend bulk sending for that domain and alert the tenant admin: this is a DNS or signing fault, not a recipient fault |

### 5.3 MX selection (RFC 5321 §5, 5321bis §5.1)

1. Convert the domain to A-labels. Query MX. If the name is a CNAME, follow it and continue with the target.
2. NXDOMAIN: permanent failure `5.1.2`. DNS temporary failure: retry later (`4.4.3`).
3. MX `0 .` (null MX): permanent failure `556 5.1.10` without connecting [V: RFC 7505 §4; 5321bis §4.2.4.2].
4. No MX records: implicit MX, the domain's own A/AAAA at preference 0.
5. Sort by preference, lowest first; shuffle hosts of equal preference ("MUST randomize them to spread the load").
6. Resolve each MX to addresses. Accept an MX whose target is a CNAME ("implementations SHOULD still process CNAME responses"). Skip targets with no address.
7. Drop addresses that are loopback, private, link-local, multicast, unspecified, or that belong to this installation (loop and SSRF guard). If nothing usable remains: permanent failure `5.4.4`.
8. Try at least two addresses ("the SMTP client SHOULD try at least two addresses"), at most 5 MX hosts and 2 addresses per host per run [A].
9. Prefer IPv6 only when the egress pool has a v6 address with a forward-confirmed PTR; otherwise IPv4 only. On a policy rejection that names IPv6 (Gmail `550-5.7.1 ... IPv6 sending guidelines` [V]), retry immediately over IPv4.
10. EHLO name = the PTR name of the chosen source address.

All quotes in this list: [V: `$RFC/draft-ietf-emailcore-rfc5321bis-44.txt` §5.1].

### 5.4 TLS policy resolution

The order is fixed: REQUIRETLS overrides first, then DANE, then MTA-STS, then opportunistic TLS.

```rust
pub enum TlsPolicy {
    Dane   { tlsa: Vec<Tlsa>, authenticated: bool },   // authenticated=false when all TLSA records are unusable
    Sts    { mode: StsMode, mx_patterns: Vec<String>, policy_id: String },
    Opportunistic,                                     // TLS if offered, no authentication requirement
    None,                                              // only with "TLS-Required: No" or explicit operator exception
}
async fn resolve_tls_policy(msg: &Submission, domain: &Domain, mx: &MxHost, dns: &ValidatingResolver) -> Result<TlsPolicy, Temporary>;
```

| Step | Rule | On failure | Source |
|---|---|---|---|
| 0 | Message carries `TLS-Required: No`: skip steps 1-2, use opportunistic TLS, cleartext allowed | — | RFC 8689 §3, §4.2.2 [V] |
| 1a DANE applicability | The MX RRset must be DNSSEC "secure". If it is "insecure", DANE is not applicable for the domain, **except** that Kin still uses secure TLSA records of an MX host found through an insecure MX RRset (allowed: "the SMTP client MAY elect to use DANE TLS ... even with MX hosts obtained via an insecure MX RRset"). Log the unexpanded MX name and never report such a delivery as "secure to the domain" | bogus or indeterminate answers: "delivery MUST be delayed" | RFC 7672 §2.1.1, §2.1.2, §2.2.1 [V] |
| 1b TLSA lookup | Query `_25._tcp.<mx host>` TLSA only if the host's address records are secure | lookup error: treat this MX "as unreachable", go to the next MX or defer | RFC 7672 §2.2.1, §2.2.3 [V] |
| 1c Secure TLSA with at least one usable record | TLS is mandatory and the server must match a TLSA record. Usable: usage 3 (DANE-EE) and 2 (DANE-TA). Usage 0 and 1 are treated as unusable. For DANE-EE ignore certificate names and expiry; for DANE-TA also check the name against the MX hostname | no cleartext, no fallback: next MX or defer | RFC 7672 §2.2, §3.1.1, §3.1.3 [V] |
| 1d Secure TLSA, all unusable | TLS mandatory, no authentication | next MX or defer | RFC 7672 §2.2 [V] |
| 2 MTA-STS | Only when DANE did not apply to this delivery. Use the cached policy if younger than `max_age`; fetch when `_mta-sts.<domain>` TXT `id` differs from the cached one or there is no cache. Fetch `https://mta-sts.<domain>/.well-known/mta-sts.txt` with WebPKI validation for `mta-sts.<domain>`, no redirects ("HTTP 3xx redirects MUST NOT be followed"), no HTTP caching, 60 s timeout, 64 KiB cap, `Content-Type: text/plain` | fetch failure with a cached policy: keep using the cache; without one: no policy | RFC 8461 §3.1-§3.3 [V] |
| 2a `mode: enforce` | The MX hostname must match an `mx:` pattern (`*.` matches exactly one left-most label). STARTTLS required. Certificate must chain to a trusted root, be unexpired, and carry a SAN DNS-ID matching the MX hostname | skip the MX; if none qualifies, temporary failure. Before bouncing at expiry, re-check the TXT `id` once more | RFC 8461 §4, §5 [V] |
| 2b `mode: testing` | Deliver as if there were no policy; record the failure for TLS-RPT | — | RFC 8461 §5 [V] |
| 2c Interaction | "senders who implement MTA-STS validation MUST NOT allow MTA-STS Policy validation to override a failing DANE validation." A DANE success is sufficient; MTA-STS is not additionally required | — | RFC 8461 §2 [V] |
| 3 Opportunistic | If the peer offers STARTTLS: handshake, record whether the certificate would have validated, do not require it. If the handshake fails: one retry in cleartext on a new connection, unless the tenant or operator set `outbound_min_tls = required` | with `required`: temporary failure, at expiry a bounce with `5.7.10 Encryption needed` | RFC 3207, RFC 7435, AS draft §6.1.2 [V] |
| 4 REQUIRETLS on the message | The peer must advertise `REQUIRETLS` after STARTTLS, and its identity must verify by DANE or by a WebPKI chain with hostname match where the MX hostname was itself obtained securely (DNSSEC or MTA-STS) | try the other MX hosts; then permanent failure `5.7.30` (peer lacks REQUIRETLS) or `5.7.10` (no TLS session possible); the bounce returns headers only | RFC 8689 §4.2.1 (status codes 5.7.30 and 5.7.10), §5 ("MUST behave as if RET=HDRS was present") [V] |

Certificate validation details: SNI is the MX hostname (RFC 8461 §7.1 MUST [V]). Hostname matching uses DNS-ID only, never the Common Name (RFC 9525; RFC 7817). TLS 1.2 and 1.3. rustls has no built-in DANE: implement `rustls::client::danger::ServerCertVerifier` that matches the presented chain against the TLSA set [A].

DNS requirement: DANE needs a validating resolver. Either embed validation (`hickory-resolver` with a `dnssec-*` feature [V: hickory README "DNSSEC status"]) or talk to a local validating resolver over loopback and trust its AD bit. If neither is available, disable DANE loudly; never treat an unvalidated answer as secure.

### 5.5 DKIM signing

| Aspect | Recommendation | Basis |
|---|---|---|
| Where | At the exit, per delivery attempt, after the envelope is final. The body hash is computed once per message and cached | DKIM2 binds `mf=`/`rt=`, and its BCP draft says "Senders MUST apply DKIM2 signatures to messages only at the last hop before the message leaves their infrastructure" [V: `$RFC/draft-ietf-dkim-dkim2-bcp-01.txt` §3.4] |
| Signatures | (1) `rsa-sha256`, 2048-bit, `d=` the From domain. (2) `ed25519-sha256`, `d=` the From domain, omitted for destinations on the "RSA only" list. (3) hosted-service mode only: `rsa-sha256`, `d=<provider signing domain>`, for feedback loops | section 3.3 item 5; RFC 8463; Stalwart signs with both by default because "Gmail does not support ed25519" [V: support.stalw.art thread 562, maintainer reply, June 2026] |
| "RSA only" list | Shipped default: MX hosts under `yahoodns.net` [R for the suffix]. Reason: Yahoo's multiple-signature statement (section 3.2) combined with `dkim=perm_fail` for Ed25519 in the April 2026 test [V2] | D8 |
| Tags | `v=1; a=…; c=relaxed/relaxed; d=…; s=…; t=<now>; x=<now + 7 days>; h=…; bh=…; b=…`. Never `l=`. No `i=`, `z=`, `q=` | RFC 6376 §8.2 on `l=` [V: §5.4.1 text]; relaxed is preferred for "person-to-person email" [V: RFC 6376 §5.4.1]; `x=` bounds the replay window [A] |
| Headers signed when present | `From`, `Sender`, `Reply-To`, `To`, `Cc`, `Subject`, `Date`, `Message-ID`, `In-Reply-To`, `References`, `MIME-Version`, `Content-Type`, `Content-Transfer-Encoding`, `Content-Disposition`, `List-Id`, `List-Unsubscribe`, `List-Unsubscribe-Post`, `List-Post`, `List-Help`, `List-Subscribe`, `List-Owner`, `List-Archive`, `Feedback-ID`, `Auto-Submitted`, `TLS-Required`, `Resent-Date`, `Resent-From`, `Resent-To`, `Resent-Cc` | RFC 6376 §5.4, §5.4.1 lists the core set [V]; RFC 8058 §4: the two unsubscribe fields "MUST be covered" [V]; Google: sign after adding `Feedback-ID` [V] |
| Oversigned (name listed once more than present, or once when absent) | `From`, `Sender`, `Reply-To`, `To`, `Cc`, `Subject`, `Date`, `Message-ID`, `In-Reply-To`, `References`, `MIME-Version`, `Content-Type` | RFC 6376 §5.4 ("listing Comments twice in the h= tag is sufficient to prevent any number ... from being appended") and §8.15 [V] |
| Never signed | `Return-Path`, `Received`, `Comments`, `Keywords`, `Bcc`, `Authentication-Results`, `ARC-*`, `DKIM-Signature`, `X-*` | RFC 6376 §5.4.1 [V] |
| Keys | One key pair per tenant domain and algorithm. Never shared between tenants. Private keys encrypted at rest | isolation |
| Selectors | Four fixed CNAME slots per domain (two RSA, two Ed25519), for example `kin-r1`, `kin-r2`, `kin-e1`, `kin-e2`, each a CNAME into the provider zone (section 6). Self-hosters with a DNS API can use dated TXT selectors instead | D8 |
| Rotation | Every 6 months: generate the key for the idle slot, publish it in the provider zone, verify it from at least two public resolvers, switch signing, keep the old key published 14 days (longer than `x=`), then publish an empty `p=` for 7 days, then reuse the slot | M3AAWG rotation guidance [R]; DKIM2 BCP draft §3.5 prefers new selector names and says names "SHOULD NOT be reused once retired" [V], which the slot scheme violates: see risk R6 |

Signing calls (`mail-auth` 0.15, README [V]):

```rust
let sig_rsa = DkimSigner::from_key(rsa_key).domain("customer.example").selector("kin-r1")
                 .headers(SIGNED_HEADERS).sign(raw)?;          // returns a header to prepend
let sig_ed  = DkimSigner::from_key(ed_key).domain("customer.example").selector("kin-e1")
                 .headers(SIGNED_HEADERS).sign(raw)?;
// experimental, behind a flag:
let dkim2   = Dkim2Signer::from_key(rsa_key).domain("customer.example").selector("kin-r1")
                 .additional_key(ed_key, "kin-e1")
                 .sign(raw, Hop::real(mail_from, rcpts), None)?;
```

### 5.6 Forwarding: envelope rewrite and ARC sealing

Applies only to mail Kin received and sends on to an external address (alias to external target, Sieve `redirect`, list expansion). Never to mail originated by a Kin user.

1. Do not forward messages classified as spam or that failed DMARC (Google: "Use third-party products or services to identify spam messages, and prevent them from being forwarded" [V]).
2. Do not modify the header or body. Google lists what breaks DKIM on forwards: MIME boundaries, Subject, re-encoding, To/Cc/Date/Message-ID [V].
3. Rewrite the envelope sender to a forward token in the domain of the address that received the message (D9). Google: "Change the envelope sender to reference your forwarding domain" [V]. DKIM2 requires the same domain relationship: the next hop's `mf=` must match "a recipient address in the next lower numbered DKIM2-Signature" [V: dkim2-spec-09 §7.1].
4. Prepend `X-Forwarded-To: <target>` and `X-Forwarded-For: <original recipient> <target>` (Google asks for one of them [V]).
5. Prepend one ARC set: `ARC-Authentication-Results` (a copy of the D10 results), `ARC-Message-Signature`, `ARC-Seal` with `cv=none` for the first set, `cv=pass` or `cv=fail` otherwise; `a=rsa-sha256`; `d=` the forwarding domain; do not seal when the incoming chain already has `cv=fail`. Instance numbers stop at 50 [V: RFC 8617 §4.2.1].
6. When DKIM2 is enabled, add the hop's `DKIM2-Signature` instead of relying on ARC.
7. Stream `forward` uses its own IP pool (Google: "Consider using a unique domain or IP address to forward messages" [V]).

```rust
if arc_result.can_be_sealed() {
    let set = ArcSealer::from_key(rsa_key).domain("customer.example").selector("kin-r1")
                 .headers(["From", "To", "Subject", "DKIM-Signature"])
                 .seal(&msg, &auth_results, &arc_result)?;       // mail-auth, feature "arc"
}
```

### 5.7 Bounce (DSN) generation

| Aspect | Rule | Basis |
|---|---|---|
| When | Only for messages submitted by an authenticated local principal, or forwarded on behalf of a local recipient. Never for mail refused or dropped in the inbound pipeline | section 4 design rule |
| Never | In response to a message whose reverse-path is null. "A queuing strategy MUST NOT send error messages in response to error messages under any circumstances." | 5321bis §4.5.4 [V] |
| Envelope | `MAIL FROM:<>` | 5321bis §4.5.5 [V] |
| Format | `multipart/report; report-type=delivery-status` with three parts: text, `message/delivery-status`, and `text/rfc822-headers` (default) or `message/rfc822` (when `RET=FULL` and the message is under 1 MiB). For SMTPUTF8 originals: `message/global-delivery-status` and `message/global-headers` | RFC 6522, RFC 3464, RFC 6533; "If no RET parameter is supplied, the MTA MAY return either the headers of the message or the entire message" [V: RFC 3461 §4.3] |
| Per-message fields | `Reporting-MTA: dns; <egress host>`, `Original-Envelope-Id: <ENVID, xtext-decoded>`, `Arrival-Date` | RFC 3464 §2.2 [V: field names] |
| Per-recipient fields | `Original-Recipient` (from ORCPT), `Final-Recipient: rfc822; <addr>`, `Action: failed` / `delayed` / `delivered` / `relayed` / `expanded`, `Status: x.y.z`, `Remote-MTA: dns; <mx>`, `Diagnostic-Code: smtp; <full reply>`, `Last-Attempt-Date`, `Will-Retry-Until` (delayed only) | RFC 3464 §2.3 [V: ABNF and examples] |
| Headers | `From: Mail Delivery System <mailer-daemon@<tenant domain>>`, `Auto-Submitted: auto-replied`, `To:` the original envelope sender, a fresh `Message-ID`, `References:` the original Message-ID | RFC 3834 §5.2 [V] |
| Local sender | Deliver the DSN straight into the sender's mailbox (no SMTP hop) and attach it to the `EmailSubmission` (`dsnBlobIds`, `deliveryStatus`) | RFC 8621 §7 [V] |
| Aggregation | One DSN per submission per event type; all failed recipients of one attempt cycle in the same report | [A] |
| DKIM2 readiness | Keep per-hop state so a returned DSN can be checked against the message that was sent, and so a DSN for a forwarded message can be rebuilt without revealing the forward target | dkim2-spec-09 §16.3, §16.4 [V] |

Inbound DSNs for mail Kin sent are recognised in the inbound pipeline (null reverse-path, `multipart/report; report-type=delivery-status`, or heuristics for non-standard bounces) and correlated in this order: the bounce token in the RCPT address, `Original-Envelope-Id`, the embedded `Message-ID`.

### 5.8 Return-Path and VERP design

Rule: **the envelope sender is always an address in the tenant's own domain, never in a shared provider domain.** Reasons: SPF alignment (Google's stated direction; RFC 9989 §8), DKIM2 (`d=` "MUST exactly match the rightmost labels of the domain name of the mf= tag" [V: dkim2-spec-09 §10.8]), and per-tenant reputation.

| Stream | MAIL FROM | Bounce correlation |
|---|---|---|
| `person` (a user writes a message) | the user's sending address, for example `ada@customer.example` | `ENVID=<submission id>` when the peer offers DSN; otherwise the embedded Message-ID. Bounces reach the user's mailbox as ordinary mail and are also parsed |
| `bulk`, `system` (lists, invitations, notifications) | `bounce+<token>@customer.example` | token |
| `forward` | `fwd+<token>@<domain of the address that received the message>` | token; the stored row holds the original envelope sender and the inbound authentication results |
| `dsn`, `report` | `<>` for DSNs; `noreply-reports@<provider reports domain>` for DMARC and TLS reports | — |

Token format [A]: `v1.<base32(delivery id, 80 bits)>.<base32(first 50 bits of HMAC-SHA-256(key, version || delivery id || domain))>`, 29 characters, well inside the 64-octet local-part limit. Properties:

1. An inbound RCPT TO for `bounce+…` or `fwd+…` with a bad MAC or an expired id is refused at RCPT with `550 5.1.1`. That removes backscatter aimed at these addresses.
2. A bounce for a `fwd+` token is relayed to the original sender only if the original message passed SPF or DKIM when it was received; otherwise it is dropped (it would be backscatter to a forged address).
3. `bounce` and `fwd` are reserved local parts on every hosted domain. They are configurable per installation.

The classic SRS0 syntax (`SRS0=HHH=TT=domain=local@forwarder`) [R] is not used: it embeds the original address (privacy, and overflow of the 64-octet local-part for long addresses), and its customary 4-character hash is weak.

### 5.9 Warm-up and reputation separation

Egress pools (each a set of source addresses with unique PTR names):

| Pool | Used for | Notes |
|---|---|---|
| `person` | interactive mail from established tenants | the pool to protect |
| `new` | tenants in their first weeks, and trials | low caps, slow ramp |
| `bulk` | list and campaign features | never shares IPs with `person` (Yahoo, Apple) |
| `system` | password resets, invitations, DSNs, reports | low volume, high value |
| `forward` | forwarded mail | separate reputation (Google) |
| `suspect` | tenants over a complaint or bounce threshold | heavily throttled |
| `dedicated:<tenant>` | optional | own IPv4 and an own IPv6 /64 (M3AAWG: "The smallest allocation that should be given to a customer is a /64" [V]) |

Controls:

1. **Tenant ramp** [A]: external recipients per day start at 50 and double each week while complaint rate stays under 0.1% and hard-bounce rate under 2%, for about six weeks (M3AAWG "Consider 6 weeks of warm-up as an average" [V]). Sending is spread over the day (Google "Send email at a consistent rate. Avoid sending email in bursts." [V]).
2. **IP ramp**: a new address joins a pool with a per-destination daily cap that grows the same way; pool selection is weighted by cap.
3. **Automatic demotion**: complaint rate above 0.3% over a day, or hard bounces above 5%, or a spam-trap/blocklist hit moves the tenant to `suspect` and alerts the operator.
4. **Outbound content check** on every submission; compromised-account heuristics (sudden recipient fan-out, new geography, many unknown recipients).
5. **Domain reputation is already separate** because `d=` and MAIL FROM are the tenant's. What tenants share is the IP pool and the provider's PTR/EHLO domain.

### 5.10 Feedback loops and reports

| Flow | Direction | Handling |
|---|---|---|
| Yahoo CFL (ARF by mail, keyed by DKIM domain) | in | Enrol the provider signing domain. Parse `multipart/report; report-type=feedback-report` (RFC 5965): read `Feedback-Type`, `Original-Mail-From`, `Reported-Domain`, the embedded original headers; recover tenant and submission from `Feedback-ID`, the bounce token or Message-ID; count against the tenant; for `bulk`, unsubscribe the complainant |
| Microsoft JMRP and SNDS | in | JMRP sends ARF per registered IP range; SNDS gives per-IP data. Same parser |
| Google Postmaster Tools v2 | in (API pull) | Aggregated by the right-most four fields of `Feedback-ID: campaign:tenant:stream:SenderId` [V]. No per-message reports |
| Apple | none | "We don't offer a feedback loop" [V] |
| DMARC aggregate reports for hosted domains | in | Tenants publish `rua=mailto:dmarc-reports@customer.example`; that reserved address routes to the ingester. Accept `application/gzip`, `application/zip` (legacy) and `text/xml`; both the RFC 7489 schema and `urn:ietf:params:xml:ns:dmarc-2.0`; caps: 10 MiB compressed, 50 MiB expanded, one XML document per report. Store per (domain, source IP, SPF/DKIM alignment, disposition, count, day) and show "who sends as your domain" |
| DMARC aggregate reports for mail Kin received | out | Daily per policy domain that has `rua`. XML per RFC 9990 with `discovery_method=treewalk` and `testing`; gzip; file name `receiver!policy-domain!begin!end!unique.xml.gz`; Subject `Report Domain: <d> Submitter: <us> Report-ID: <id>`; the report mail itself "MUST conform to the DMARC mechanism" (aligned pass); external report destinations must be authorized by a TXT at `<policy-domain>._report._dmarc.<destination host>` [V: `$RFC/rfc9990.txt` §3.5.2, §4] |
| DMARC failure reports | out | Not sent. RFC 9989 §5.3.9: receivers concerned with privacy "have either chosen to heavily redact ... or not send them at all" [V] |
| TLS-RPT for hosted domains | in | `_smtp._tls` points at an HTTPS collector first and a mailbox second. JSON, gzip, same size caps |
| TLS-RPT for mail Kin sent | out | Daily per policy domain that publishes `_smtp._tls`: counts per policy type (`tlsa`, `sts`, `no-policy-found`) and failure types (`starttls-not-supported`, `certificate-host-mismatch`, `certificate-expired`, `certificate-not-trusted`, `validation-failure`, `tlsa-invalid`, `dnssec-invalid`, `dane-required`, `sts-policy-fetch-error`, `sts-policy-invalid`, `sts-webpki-invalid`). HTTPS POST of `application/tlsrpt+gzip`, or mail as `multipart/report; report-type="tlsrpt"` with `TLS-Report-Domain` and `TLS-Report-Submitter` headers, DKIM-signed with a key whose record carries `s=tlsrpt`. Report mail is delivered "despite any TLS-related failures". Retry for 24 hours [V: `$RFC/rfc8460.txt` §3, §4.3.1-§4.3.3, §5.3, §5.5] |

## 6. What a hosted domain must publish (record syntax recommended for 2026)

Design choice behind the table: all hosted domains use the **same MX hostnames in the provider's zone**. RFC 7672 §3.1.1 notes "with SMTP servers it is simpler still to publish the same MX hostname for all the hosted domains" and §2.2.1 notes that "hosted domains that are not signed may still benefit from the provider's TLSA records" [V]. It also means one TLS certificate, no SNI dependence, and one MTA-STS policy body for everyone.

### 6.1 Records in the customer's zone

`<id>` is a per-domain token issued by Kin. Lines marked CNAME need no later change by the customer when keys or policies rotate.

```dns
; 0. Ownership proof. Required before anything else is activated. Keep it published.
_kin-challenge.customer.example.     300  IN TXT   "kin-verify=<base32 token, 128+ bits>"

; 1. Inbound routing
customer.example.                    3600 IN MX    10 mx1.provider.example.
customer.example.                    3600 IN MX    10 mx2.provider.example.

; 2. SPF: exactly one v=spf1 record at this name
customer.example.                    3600 IN TXT   "v=spf1 include:_spf.provider.example ~all"

; 3. DKIM: four selector slots, delegated
kin-r1._domainkey.customer.example.  3600 IN CNAME kin-r1.<id>.dkim.provider.example.
kin-r2._domainkey.customer.example.  3600 IN CNAME kin-r2.<id>.dkim.provider.example.
kin-e1._domainkey.customer.example.  3600 IN CNAME kin-e1.<id>.dkim.provider.example.
kin-e2._domainkey.customer.example.  3600 IN CNAME kin-e2.<id>.dkim.provider.example.

; 4. DMARC, stage 1 (at least a month), then stage 2
_dmarc.customer.example.             3600 IN TXT   "v=DMARC1; p=none; rua=mailto:dmarc-reports@customer.example"
_dmarc.customer.example.             3600 IN TXT   "v=DMARC1; p=quarantine; np=reject; rua=mailto:dmarc-reports@customer.example"

; 5. MTA-STS, delegated (RFC 8461 section 8.2)
_mta-sts.customer.example.           3600 IN CNAME _mta-sts.provider.example.
mta-sts.customer.example.            3600 IN CNAME mta-sts.provider.example.

; 6. TLS reporting, delegated
_smtp._tls.customer.example.         3600 IN CNAME _smtp._tls.provider.example.
```

| Record | Why this syntax | Source |
|---|---|---|
| Ownership TXT | Name `_<provider>-challenge.<domain>`, RDATA a unique token, checked through a DNSSEC-validating resolver and from more than one vantage point when the answer is not authenticated | `draft-ietf-dnsop-domain-verification-techniques-13` §6.1, §6.2, §9.7 [V] |
| MX | Equal preference spreads load ("MUST randomize"); use 10/20 instead if one site is a standby. No third-party backup MX: it accepts mail Kin would refuse and turns refusals into backscatter | 5321bis §5.1 [V] |
| SPF `~all` | RFC 9989 §7.1: with `-all` "messages that might otherwise pass DMARC due to an aligned DKIM-Authenticated Identifier could be rejected solely due to an SPF fail", before DMARC is evaluated, and such rejections never show in aggregate reports. Under an enforced DMARC policy `~all` loses nothing. Keep the include at or below 2 DNS lookups; the whole record under 10 lookups and 2 void lookups | [V: `$RFC/rfc9989.txt` §7.1; `$RFC/rfc7208.txt` §4.6.4] |
| DKIM CNAMEs | Lets the provider rotate keys without customer action. A selector target holds `v=DKIM1; k=rsa; p=…` or `v=DKIM1; k=ed25519; p=…` | RFC 6376 §3.6.1 [V]; RFC 8463 App. A.2 [V] |
| DMARC stage 1 | `p=none` plus `rua` to collect a month of reports before enforcing | RFC 9989 §7.4: "publishing p=none for at least a month, followed by publishing p=quarantine for an equally long period" [V] |
| DMARC stage 2 | `p=quarantine` is the steady state for domains with human users. `np=reject` covers non-existent subdomains. Do not publish `pct` (removed), `ri`, `rf` (removed). Do not rely on `t=y` for staging: a receiver still running RFC 7489 logic does not know the tag, ignores it and applies the stated policy at once [A, inferred from "unknown tags MUST be ignored"] | RFC 9989 §4.7, App. A.6, App. C.5; §7.4 "domains that host users who might post messages to mailing lists SHOULD NOT publish ... p=reject" [V] |
| DMARC `p=reject` | Offer as an explicit opt-in, with the mailing-list warning. A domain at `p=reject` "MUST NOT rely solely on SPF ... and MUST apply valid DKIM signatures", which Kin does anyway | RFC 9989 §7.4, §8 [V] |
| `rua` at the customer's own domain | No external-destination authorization record is needed because report address and policy domain share an Organizational Domain. `dmarc-reports` is a reserved local part that routes to the ingester | RFC 9990 §4 [V] |
| MTA-STS CNAMEs | "the Policy Domain must point the _mta-sts record, via CNAME, to the _mta-sts record maintained by the provider"; the policy host "must still present a certificate valid for the Policy Host (mta-sts.user.example)" | RFC 8461 §8.2 [V] |
| TLS-RPT CNAME | A TXT lookup through a CNAME; one provider record serves all tenants. Reports name the policy domain, so they can be attributed | RFC 8460 §3 [V]; CNAME use is [A] |

Optional records:

```dns
; DANE works automatically for a customer whose zone is DNSSEC-signed: nothing to publish, the TLSA lives with the MX host.
; Client discovery (RFC 6186, RFC 8620 section 2.2) - optional
_submissions._tcp.customer.example.  IN SRV 0 1 465 submit.provider.example.
_imaps._tcp.customer.example.        IN SRV 0 1 993 imap.provider.example.
_jmap._tcp.customer.example.         IN SRV 0 1 443 jmap.provider.example.
; BIMI (needs DMARC at quarantine or reject, an SVG Tiny PS logo and usually a mark certificate)
default._bimi.customer.example.      IN TXT "v=BIMI1; l=https://assets.customer.example/logo.svg; a=https://assets.customer.example/mark.pem"
; A domain that sends and receives no mail
parked.example.                      IN MX  0 .
parked.example.                      IN TXT "v=spf1 -all"
_dmarc.parked.example.               IN TXT "v=DMARC1; p=reject"
```

### 6.2 Records in the provider's zone (must be DNSSEC-signed)

```dns
mx1.provider.example.                IN A     192.0.2.10
mx1.provider.example.                IN AAAA  2001:db8::10
mx1.provider.example.                IN TXT   "v=spf1 a -all"                 ; SPF for the HELO identity
_25._tcp.mx1.provider.example.       IN TLSA  3 1 1 <sha256 of the current SubjectPublicKeyInfo>
_25._tcp.mx1.provider.example.       IN TLSA  3 1 1 <sha256 of the next key, published before rollover>

out1.provider.example.               IN A     192.0.2.21                      ; egress, PTR 192.0.2.21 -> out1.provider.example.
out1.provider.example.               IN TXT   "v=spf1 a -all"
_spf.provider.example.               IN TXT   "v=spf1 ip4:192.0.2.16/28 ip6:2001:db8:1::/48 ~all"

kin-r1.<id>.dkim.provider.example.   IN TXT   "v=DKIM1; k=rsa; p=<base64, split into 255-octet strings>"
kin-e1.<id>.dkim.provider.example.   IN TXT   "v=DKIM1; k=ed25519; p=<base64 of the 32-octet key>"

_mta-sts.provider.example.           IN TXT   "v=STSv1; id=20261122T000000Z"
mta-sts.provider.example.            IN A     192.0.2.30                      ; serves the policy for any verified Host
_smtp._tls.provider.example.         IN TXT   "v=TLSRPTv1; rua=https://tlsrpt.provider.example/v1/report,mailto:tlsrpt@reports.provider.example"

provider.example.                    IN TXT   "v=spf1 -all"                   ; if the apex itself sends nothing
_dmarc.provider.example.             IN TXT   "v=DMARC1; p=reject; np=reject; adkim=s; aspf=s; rua=mailto:dmarc@reports.provider.example"
```

Policy file served at `https://mta-sts.<any hosted domain>/.well-known/mta-sts.txt` (CRLF line endings, `Content-Type: text/plain`) [V: RFC 8461 §3.2]:

```text
version: STSv1
mode: enforce
mx: mx1.provider.example
mx: mx2.provider.example
max_age: 604800
```

Notes:

1. TLSA `3 1 1` is the form RFC 7672 recommends ("DANE-EE(3) SPKI(1) SHA2-256(1)"; usages 0 and 1 "SHOULD NOT" be published) [V: §3.1, §3.1.3]. Because it pins the key, renew certificates with the same key and roll keys deliberately: publish the new TLSA, wait two TTLs, switch.
2. The MTA-STS policy host needs a publicly trusted certificate for every `mta-sts.<customer domain>`. Issue them on demand with ACME, **only for domains whose ownership TXT verified**, otherwise anyone can make the server request certificates.
3. Start each new domain with `mode: testing` and `max_age: 86400` for two weeks, then `enforce` with `max_age: 604800` or more ("it is expected that this value typically be in the range of weeks or greater" [V: RFC 8461 §3.2]). Because the policy is shared, do this by serving a per-Host policy body, and change the TXT `id` only when the body for that host changes. If per-domain `id` values are wanted, give each domain its own TXT target name (`_mta-sts.<id>.provider.example`).
4. Update order when the MX set changes: policy body first, then the TXT `id` (RFC 8461 §8.1 [V]).

### 6.3 Setup check ("point your DNS at us")

Run on demand and daily, through a validating resolver, against the authoritative servers as well as a public resolver. Each line is pass, warn or fail with the exact expected value shown to the customer.

| Check | Pass condition | Severity if not |
|---|---|---|
| Ownership | TXT at `_kin-challenge` equals the issued token | fail: nothing else is activated; the domain cannot receive or send |
| MX | The MX RRset is exactly the provider's hosts | fail if none; warn on any extra host |
| Null MX conflict | No `MX 0 .` | fail |
| SPF | Exactly one `v=spf1` record; contains the provider include; evaluates with 10 or fewer lookups and 2 or fewer void lookups; no `+all`; no `ptr` | fail (sending disabled) |
| DKIM | Each of the four CNAMEs resolves to the provider target; the active selectors verify a test signature | fail (sending disabled) if the active pair is wrong; warn for idle slots |
| DMARC | Exactly one valid record at `_dmarc`; `rua` present and deliverable | fail if absent (sending to large receivers is disabled); warn at `p=none` after 60 days |
| MTA-STS | TXT resolves through the CNAME; HTTPS fetch succeeds with a valid certificate; every MX matches an `mx:` line | warn |
| TLS-RPT | TXT resolves and parses | warn |
| DNSSEC | Zone is signed and validates | info: "DANE is active for your domain" or not |
| CAA | If CAA exists, it permits the ACME CA used for `mta-sts.<domain>` | warn |
| Drift | A domain whose MX no longer points here and whose ownership TXT is gone for 14 days is released, so it can be claimed again | — |

A domain can be claimed by one tenant only. A subdomain of a claimed domain needs its own proof unless the same tenant owns the parent.

## 7. Threats the mail server must handle by design

Each row gives the mechanism, the rule that goes into the design, and the test that proves it.

| # | Threat | Mechanism | Design rules | Test |
|---|---|---|---|---|
| T1 | **SMTP smuggling** (SEC Consult, 18 Dec 2023; CVE-2023-51764 Postfix, CVE-2023-51765 Sendmail, CVE-2023-51766 Exim) | Service A relays a message containing a non-standard end-of-data sequence such as `<LF>.<LF>` or `<LF>.<CR><LF>` verbatim; service B treats it as `<CR><LF>.<CR><LF>` and reads the rest as a second, attacker-written transaction that passes SPF for A's domains [V: postfix.org/smtp-smuggling.html] | (1) Receiver: only `<CRLF>.<CRLF>` ends DATA; "the sequence <LF>.<LF> ... MUST NOT be treated as equivalent" [V: 5321bis §4.1.1.4]. (2) Any bare CR or bare LF in message content is refused at end of data on every listener, including submission, so Kin can never be service A. (3) After such a refusal the connection is closed. (4) The sender side builds the wire form itself: CRLF only, dot-stuffing, and BDAT whenever the peer offers CHUNKING. (5) Unauthorized pipelining is refused (C5, D2). (6) An operator override "normalize" exists per source network for legacy devices, never as the default | Fuzz corpus of the published vectors: `\n.\n`, `\n.\r\n`, `\r\n.\n`, `\r.\r`, `\r\n\0.\r\n`, each followed by `MAIL FROM`; assert exactly one message or one refusal |
| T2 | **Open relay** | Mail from outside is accepted for a domain that is not hosted, through a "trusted network", a percent/bang-path local-part, or a forged `AUTH=` parameter | (1) Port 25 accepts RCPT only for verified hosted domains (R3). (2) Relaying exists only after SASL authentication on 465/587. (3) No "trusted networks" by default; in particular the Docker bridge subnet is not trusted. (4) Local-parts are opaque: `%`, `!`, `@` inside quotes and source routes are never interpreted. (5) `AUTH=`, `XCLIENT`, `XFORWARD` are not implemented. (6) PROXY protocol only from listed proxies | External test from a second network: `RCPT TO:<x@elsewhere.example>`, `<x%elsewhere.example@customer.example>`, `<@customer.example:x@elsewhere.example>` all end in 550 or local delivery, never relay |
| T3 | **Header and command injection** | CR/LF in a subject, display name, address or custom header submitted over JMAP or an API ends up as an extra header or an extra SMTP command | (1) All outgoing headers are produced by a typed builder that rejects CR, LF and NUL in every value and folds by itself. (2) Envelope addresses are parsed to a structure and re-serialized; raw strings never reach the wire. (3) JMAP `header:` properties are validated per form. (4) EHLO name and reply texts never contain peer-controlled bytes unescaped | Property test: random strings containing `\r\n` in every user-controllable field never produce more wire lines than fields |
| T4 | **Queue poisoning** | One malformed message, one dead destination or one tenant's burst stalls delivery for everyone | Leases with expiry; `frozen` after 3 lost leases; a panic is caught per delivery task; per-destination backoff state; fair scheduling across tenants; separate streams for DSNs and reports; bounded in-memory batches (section 5.1) | Inject a message that makes the worker panic; inject 1M deliveries to an unreachable MX for one tenant; other tenants' latency stays flat |
| T5 | **Decompression bombs** | Gzip or zip in DMARC and TLS reports, IMAP `COMPRESS=DEFLATE`, HTTP bodies with content encoding, archive attachments handed to a scanner | Streaming decompression with an output cap (50 MiB) and a ratio cap (100:1); zip: first entry only, no nesting; MTA-STS body cap 64 KiB (RFC 8461 §3.3 [V]); HTTP fetches without automatic content decoding or with the same caps; RFC 9990 §8.1 "Report Content as an Attack" [V: section title] | 10 KiB gzip expanding to 10 GiB is refused after 50 MiB |
| T6 | **Resource exhaustion** | Slow clients, huge recipient lists, giant headers, many DKIM signatures, DNS amplification through SPF/DMARC, regex bombs in filters | Connection caps (C1); 5-minute command timer shrinking under load; minimum data rate during DATA; body streamed to blob storage, never buffered whole; caps: 100 recipients, 100 messages per session, 50 MiB message, 256 KiB headers, 1,000 header fields, 8 DKIM signatures verified, 10 ARC sets, SPF 10 lookups and 2 void lookups (RFC 7208 §4.6.4 [V]), DMARC tree walk 8 queries (RFC 9989 §4.10 [V]), 20 s total DNS budget per message; Sieve: linear-time regex engine, instruction and redirect limits (4 redirects per message), vacation rate limit | Slowloris harness; message with 500 DKIM signatures; SPF record with nested includes |
| T7 | **STARTTLS stripping and injection** | (a) An active attacker removes `STARTTLS` from the EHLO reply or breaks the handshake so mail goes in cleartext. (b) Bytes sent in cleartext right after `STARTTLS` are processed inside the TLS session (the CVE-2011-0411 class [R]; client-side variant: injected responses, "NO STARTTLS" research 2021 [R]) | (a) DANE and MTA-STS enforcement for domains that publish them; TLS-RPT shows failures; optional `outbound_min_tls = required`; every cleartext delivery is visible in the delivery status. (b) Server: the input buffer must be empty when the `220` to STARTTLS is written, otherwise close (T3 in section 4). Client: after reading the `220`, the receive buffer must be empty before the handshake. Both: forget pre-TLS capabilities and re-issue EHLO (RFC 3207 §4.2 [V]); never offer AUTH before TLS | Send `STARTTLS\r\nMAIL FROM:<a@b>\r\n` in one segment; the MAIL must not be executed |
| T8 | **EAI spoofing and homographs** | Mixed-script or confusable domains and local-parts, right-to-left overrides, invisible characters, display names that look like addresses | (1) Domains are compared and stored as A-labels (`idna` crate, UTS-46); U-labels are shown only if the label passes a UTS-39 restriction-level check (`unicode-security` crate), else show Punycode. Google requires IDN formatting "according to Section 5.2 of Unicode Technical Standard #39" [V]. (2) Authentication uses A-labels (RFC 8616; RFC 9989 §5.3.1 [V]). (3) Mailbox creation is limited to the interoperable-address rules; lookups use NFC; bidi controls, zero-width and unassigned code points are refused in provisioned addresses. (4) Flag senders whose domain is confusable with a hosted domain or a contact's domain. (5) Display-name attacks are a client matter: RFC 9989 §11.4 [V: section title] | Table of confusable pairs (`раypal` vs `paypal`); RLO in local-part |
| T9 | **DKIM replay** | One signed message is captured and re-sent at scale to other recipients; the signature still verifies (RFC 6376 §8.6; `draft-ietf-dkim-replay-problem-00`, expired [V: datatracker]) | (1) Sign at exit, per destination, with `t=` and a 7-day `x=`. (2) Sign and oversign `To`, `Cc`, `Date`, `Message-ID`. (3) The real control is not signing bad content: outbound content check and per-user rate limits. (4) Watch DMARC aggregate reports for passes from unknown IPs. (5) Do not sign forwarded mail with the tenant's originator key; a forward gets a hop signature only. (6) Adopt DKIM2, whose `rt=` binds the recipient and whose `exploded` flag marks intentional fan-out [V: dkim2-spec-09 §15.1] | — |
| T10 | **Mail loops** | Alias A forwards to B which forwards to A; auto-replies answering auto-replies; bounces of bounces | 100 Received fields (5321bis §6.3 [V]); 3 of our own; `Delivered-To` repeat with our own trace (D6); never auto-respond to a null reverse-path, to `Auto-Submitted` other than `no`, to list mail, or more than once per sender per period (RFC 3834; RFC 5230 `:days`); DSNs only with `MAIL FROM:<>` and never about a null-sender message (5321bis §4.5.4 [V]); Sieve `duplicate` (RFC 7352) on by default for forwards; forward tokens expire | Two aliases forwarding to each other deliver one copy and stop |
| T11 | **Deeply nested or ambiguous MIME** | Thousands of nested `multipart` or `message/rfc822` levels, 100,000 parts, duplicate or missing boundaries, RFC 2231 continuation abuse, different parsers disagreeing about structure | Parser limits set explicitly: depth 32, parts 1,000, nested transfer-encoded messages 3 (`mail-parser` exposes these; defaults 64 / 10,000 / 3 [V: README]); content past a limit is kept as an opaque leaf and flagged; the scanner, the indexer and the JMAP body structure all come from the same parse so they cannot disagree; raw bytes are served unchanged to IMAP clients | Fuzzing (`mail-parser` ships fuzz targets, including `limits` [V]); nesting depth 10,000 parses in bounded time and memory |
| T12 | **Backscatter** | Accepting mail and bouncing it later to a forged sender | Refuse during SMTP (section 4); no DSN for inbound mail; signed bounce and forward tokens refused at RCPT when invalid (section 5.8); DSN not advertised on port 25; DKIM2 will formalise this ("a DSN ... will not be backscatter to the forged address of a third party" [V: dkim2-spec-09 §16]) | — |
| T13 | **Report abuse** | DMARC `rua` pointing at a victim; forged reports poisoning dashboards | Verify external destinations (`<domain>._report._dmarc.<host>`, RFC 9990 §4 [V]); rate-limit outgoing reports; accept incoming reports only when the report mail passes DMARC, as RFC 9990 §3.5.2 requires of senders [V]; TLS reports must carry a valid DKIM signature or are ignored (RFC 8460 §3 [V]) | — |
| T14 | **Cross-tenant spoofing** | Tenant A submits mail with tenant B's domain in MAIL FROM or From | Kith authorization at MAIL and at DATA (section 4.3); DKIM keys per domain; signing domain chosen from the authorized From, never from client input alone | Authenticated as A, `MAIL FROM:<x@b.example>` is refused |
| T15 | **Credential attacks on submission** | Password spraying against app passwords | Per-account and per-IP throttles; generic `535 5.7.8`; app passwords are random, scoped to mail, individually revocable; OAUTHBEARER preferred | — |
| T16 | **Server-side content fetches** | A scanner that follows URLs in mail triggers tracking pixels and one-click actions for the user | No component fetches URLs found in messages. If Rspamd is used, its URL-redirector resolution stays off [R for the module name]. The RFC 8058 POST is made by the server only on an explicit user action, without cookies, and never follows redirects | — |

## 8. Rust building blocks

Versions, dates and licences from the crates.io API on 2026-11-22 [V] unless marked.

### 8.1 Libraries

| Need | Crate | Version (published) | Licence | Verdict |
|---|---|---|---|---|
| SPF, DKIM1, DKIM2, DMARC, ARC, Authentication-Results | `mail-auth` | 0.15.1 (2026-10-30); `main` is 0.16.0 | Apache-2.0 OR MIT | **Use.** README lists RFC 9989/9990/9991 as conformed, DKIM2 per `draft-ietf-dkim-dkim2-spec-08` with RSA, Ed25519 and ML-DSA-44, ARC behind the opt-in `arc` feature ("no longer enabled by default"), streaming verification (`MessageStream`), a `DnsCache` trait, crypto back ends `aws-lc-rs` (default) or pure Rust, and a WASM build [V: README and Cargo.toml on GitHub]. The `report` feature that existed up to 0.13.x is gone from 0.14 on [V: crates.io feature lists], so DMARC/TLS/ARF report parsing must come from elsewhere or be written |
| Message parsing | `mail-parser` | 1.0.1 (2026-11-02), MSRV 1.98 | Apache-2.0 OR MIT | **Use.** Zero-copy, fuzzed, configurable limits (depth, parts, nested messages), RFC 8621 §4.1.4 body lists [V: README] |
| Message building | `mail-builder` | 2.0.1 (2026-11-02) | Apache-2.0 OR MIT | Use |
| SMTP command and reply parsing | `smtp-proto` | 0.2.5 (2026-10-01) | Apache-2.0 OR MIT | Use for grammar; "not yet documented" [V: README]. The DATA/BDAT framing and bare-newline rule must be Kin's own code and tests |
| SMTP client with DKIM | `mail-send` | 0.7.0 (2026-11-01) | Apache-2.0 OR MIT | Reference only; the outbound engine needs its own connection logic for DANE, MTA-STS and pooling |
| DNS with DNSSEC validation and TLSA | `hickory-resolver` | 0.26.3 (2026-09-10), MSRV 1.88 | MIT OR Apache-2.0 | Use. DNSSEC validation behind `dnssec-*` features; RFC 6698 listed [V: README] |
| TLS | `rustls` 0.23.46 (2026-11-12), `tokio-rustls` 0.26.6 | — | Apache-2.0 OR ISC OR MIT | Use. DANE needs a custom certificate verifier [A] |
| IDNA, confusables | `idna` 1.1.0, `unicode-security` 0.1.3 | — | MIT OR Apache-2.0 | Use |
| Public Suffix List | `psl` 2.1.261 (2026-11-22) | — | MIT/Apache-2.0 | Only for heuristics and for parsing legacy reports; DMARC itself uses the tree walk |
| Sieve | `sieve-rs` | 0.7.3 (2026-08-18) | **AGPL-3.0-only** | Blocked by assumption 1. Alternative `mailrs-sieve-core` 0.3.0 (Apache-2.0 OR MIT, "no AGPL dependencies", 251 downloads in total) is too young to depend on. Recommendation: own interpreter for the subset in section 2.7 behind a trait (D3) |
| IMAP codec (gateway, later) | `imap-codec` / `imap-types` | 1.0.0 stable, 2.0.0-alpha.10 (2026-11-02) | MIT OR Apache-2.0 | Candidate |
| Rspamd client | `rspamd-client` | 0.7.0 (2026-07-13) | Apache-2.0 | Use for the optional scanner (official Rspamd organisation repository [V]) |
| ClamAV client | `clamav-client` | 2.3.0 (2026-08-24) | MIT | Optional |
| Small new crates for MTA-STS, TLS-RPT, SRS, queue | `mailrs-mta-sts` 2.0.2, `mailrs-tls-rpt` 1.2.2, `mailrs-srs` 1.0.2, `mailrs-outbound-queue` 6.0.0 | 2026 | not checked | A few hundred downloads each [V]. Read for ideas; do not depend on them |
| GPL family (`viaspf`, `viadkim`, `indymilter`) | — | 2024 | GPL-3.0-or-later | Not usable under assumption 1 |

Reference implementation to study, not to embed: **Stalwart** `stalwartlabs/stalwart` v1.1.1 (2026-11-16), "dual-licensed under the GNU Affero General Public License v3.0 ... and the Stalwart Enterprise License v2", with "multi-tenancy, SCIM provisioning, sharded storage and live telemetry" in the enterprise edition [V: README]. Its documented defaults are useful calibration: retry 2, 5, 10, 15, 30 min, 1 h, 2 h, 24 h, 72 h; delay notices at 1 and 3 days; expiry 3 days; separate `dsn` and `report` queues; dual DKIM1 signing by default; DKIM2 opt-in with selectors `v2-ed25519-<date>` and so on [V: stalw.art/docs/mta/...].

### 8.2 What Kin has to write itself

1. The SMTP server state machine and the strict DATA/BDAT reader (section 4).
2. The outbound engine: Postgres queue, per-destination scheduler, MX selection, connection pool.
3. TLS policy: DANE verifier on top of rustls, MTA-STS fetch and cache, TLS-RPT counters and report generator.
4. DMARC aggregate report generator (RFC 9990 XML) and parsers for incoming DMARC XML (two schemas), TLS-RPT JSON and ARF.
5. DSN generator and bounce parser/correlator.
6. Bounce and forward tokens.
7. The Sieve subset.
8. The DNS setup checker.

### 8.3 Spam filtering options that are open source and usable from Rust

| Option | Licence | Integration | Strengths | Weaknesses |
|---|---|---|---|---|
| Built-in policy engine (to write) | Kin's | in-process | Uses what the pipeline already knows: authentication results, iprev, HELO, per-tenant allow/block lists, rate and reputation counters, structural checks, optional DNSBL/DNSWL (RFC 5782; RFC 8904) | No content intelligence at first |
| **Rspamd** 4.3.0 (13 Nov 2026 [V: ChangeLog]) | Apache-2.0 [V: LICENSE.md] | HTTP scan API through `rspamd-client` (async, connection pooling, zstd, envelope data: sender, recipients, IP, HELO [V: client README]) | Mature rules, Bayes, fuzzy hashes, neural module, URL lists; returns score, action and symbols | Separate daemon plus Redis-compatible store [R]; its own SPF/DKIM/DMARC results must be ignored in favour of Kin's |
| SpamAssassin | Apache-2.0 [R] | spamd protocol over TCP | Well known rules | Slow, Perl, less active [R] |
| ClamAV | GPL-2.0 [R] | clamd socket via `clamav-client` | Malware signatures | Memory hungry; signatures only |
| Stalwart's filter | AGPL (code); rules repository Apache-2.0 [V: GitHub org listing] | none as a library | — | Tied to Stalwart's engine |
| Milter protocol | — | Kin as milter client | Opens every existing milter | The Rust milter crates are GPL; the protocol would be re-implemented |

Recommendation: a small `Scanner` trait with two implementations in v1, the built-in engine (always on) and Rspamd over HTTP (off in the play image, on in the production compose file).

```rust
#[async_trait]
pub trait Scanner: Send + Sync {
    async fn scan(&self, env: &Envelope, auth: &AuthResults, raw: &MessageRef) -> Result<ScanResult, ScanError>;
}
pub struct ScanResult { pub score: f32, pub action: ScanAction, pub symbols: Vec<Symbol>, pub rewritten_subject: Option<String> }
pub enum ScanAction { Deliver, Junk, Reject, Defer }
```

DNS block lists: commercial or high-volume use of the major lists needs a paid or keyed feed, and queries through public resolvers are refused [R]. Ship with none enabled.

## 9. What the Docker image means for mail transport

The owner wants a published image so people can "startup and run or play with" the system. Mail is the one part that cannot simply work inside a container on a laptop or a default cloud VM:

| Fact | Consequence |
|---|---|
| Outbound TCP/25 is blocked or throttled on most clouds: Google Cloud blocks it on all VMs, AWS throttles until a request is approved, Azure blocks it for most subscription types, Vultr and UpCloud block new accounts [V2: provider docs and summaries found by search; Azure's page is `learn.microsoft.com/azure/virtual-network/troubleshoot-outbound-smtp-connectivity`] | Direct delivery often cannot work at all |
| Receivers require a PTR that forward-confirms and matches EHLO (section 3) | A container on a home line or a fresh VM fails this |
| A new IP and a new domain have no reputation | First mail to large receivers is throttled or junked |
| Docker's default port publishing can present every client as the bridge gateway address [R] | SPF, iprev, DNSBL and per-IP limits become meaningless, and a "trust the local network" rule becomes an open relay |

### 9.1 Three mail modes, chosen explicitly

| Mode | Default in | Inbound | Outbound | DNS checks |
|---|---|---|---|---|
| `sandbox` | the quick-start image | Ports 25/465 work on localhost and inside the compose network. Any recipient domain is accepted into local test mailboxes | **Nothing leaves the machine.** Every outbound message is captured and shown in an "outbound capture" view in the web client, with the DKIM signatures, the DSN it would produce and the TLS policy it would have applied | skipped; self-signed certificate; banner says sandbox |
| `relay` | — | Real MX if port 25 is reachable from outside | Everything goes to one authenticated smarthost on 587/465. Kin still signs DKIM. SPF must include the relay. DANE/MTA-STS enforcement and IP reputation are the relay's | reduced |
| `direct` | production | Real MX | Full MTA as specified in section 5 | full preflight must pass |

`kin doctor mail` (preflight for `direct`, also available as an API for the admin UI):

1. Outbound TCP/25 to a well-known MX connects and returns a 220.
2. Each egress address has a PTR; the PTR name resolves back to the address; the configured EHLO name equals it.
3. Egress addresses are not on the block lists the operator configured.
4. Clock offset under 5 seconds (DKIM `t=`/`x=`, DKIM2 timestamps, token expiry).
5. A DNSSEC-validating resolver is reachable; otherwise DANE is reported as disabled.
6. Inbound 25, 465 and 443 are reachable from outside, and the session shows the real client address (not a private or bridge address).
7. Certificates exist for the MX hostname and the MTA-STS policy host.
8. IPv6 egress has its own PTR, or IPv6 egress is turned off.

### 9.2 Container specifics

| Topic | Rule |
|---|---|
| Ports | 25 (MX), 465 (submissions), 587 (optional), 443 (JMAP, web client, MTA-STS policy host, ACME), 80 (ACME HTTP-01 only), 993 and 4190 only when the IMAP and ManageSieve gateways exist and are enabled |
| Client address | Document `network_mode: host` for single-host installs, or PROXY protocol v2 from a named front proxy. If the first external connection arrives from a private or bridge address in `direct` mode, log an error and refuse to apply IP-based policy rather than apply it wrongly |
| Trust | No network is trusted for relaying. Submission always needs authentication, also from inside the compose network |
| State | Queue, keys and policy caches live in Postgres and the blob store, so the container is stateless and can be replaced. DKIM private keys are stored encrypted; the key-encryption key comes from a secret, not from the image |
| Shutdown | On SIGTERM: stop accepting (`421 4.3.2 Service shutting down`), finish in-flight transactions, release queue leases, exit within the stop timeout |
| Health | Liveness: process up. Readiness: database reachable and queue workers running. Never tie readiness to remote MX reachability |
| Optional services | Production compose profile adds Rspamd (plus its key-value store) and ClamAV; the play image has only the built-in policy engine |
| Image | Multi-arch (amd64, arm64). Publishing under the owner's CarterCole organisation (for example `ghcr.io/cartercole/kin`) is an assumption for another part of the plan to confirm [A] |

The sandbox default is what makes "play with it" safe: a first-time user can send, forward, bounce and inspect signatures without owning a domain, opening port 25, or sending a single packet to a real mail server.

## 10. Decisions and recommendations

Every decision in this topic, with the strongest alternative and why it loses.

| # | Decision | Recommendation | Strongest alternative | Why the alternative loses | Confidence |
|---|---|---|---|---|---|
| D1 | SMTP extension set for v1 | PIPELINING, SIZE, 8BITMIME, SMTPUTF8, ENHANCEDSTATUSCODES, CHUNKING, STARTTLS, LIMITS, REQUIRETLS on all listeners; AUTH, DSN, FUTURERELEASE on submission only | Add BINARYMIME, DELIVERBY, MT-PRIORITY for completeness | No measurable interop gain; BINARYMIME creates a re-encoding duty; the AS draft names only STARTTLS and 8BITMIME as MUST | high |
| D2 | Library strategy | Build on `mail-auth`, `mail-parser`, `mail-builder`, `smtp-proto`, `hickory-resolver`, `rustls`; write the server, queue and policy engines | Fork or embed Stalwart | AGPL-3.0 plus an enterprise licence; multi-tenancy is in the paid edition; Kin's storage model (Postgres plus S3, structured documents) and Kith authorization differ at the core | high |
| D3 | Sieve engine | Own interpreter for the RFC 5228 base plus the "needed first" extensions, behind a trait; JMAP Sieve (RFC 9661) as the management API | `sieve-rs` | AGPL-3.0-only. If the owner picks AGPL for Kin, reverse this decision: `sieve-rs` is the mature option | medium |
| D4 | DMARC evaluation | RFC 9989 tree walk only; report `discovery_method=treewalk`; accept and ignore `pct`, `ri`, `rf` | Keep PSL-based organizational domains (RFC 7489) | Obsoleted; `mail-auth` already implements 9989. RFC 9989 App. C.3 admits results can differ from PSL receivers in rare layouts; publishing explicit records avoids it | high |
| D5 | Acting on DMARC `p=reject` | Refuse at SMTP time only when no indirect-flow evidence exists; otherwise Junk and record a policy override; always refuse unauthenticated use of hosted domains | Always refuse on `p=reject` (what most large receivers do) | RFC 9989 §7.4 says MUST NOT reject solely on the policy; mailing-list traffic to Kin users would bounce and unsubscribe them | high |
| D6 | ARC | Verify for diagnostics; seal when forwarding; trusted-sealer list empty by default; keep it a removable module (`mail-auth` feature `arc`) | (a) Skip ARC entirely. (b) Trust ARC broadly | (a) Yahoo, Microsoft and Apple still ask forwarders to add ARC, and it costs one call. (b) The IETF draft says not to make delivery decisions on ARC without reputation; the experiment is being closed | high |
| D7 | DKIM2 | Design for it now: sign at exit per transaction, envelope sender inside the signing domain, per-hop state for DSNs. Ship verification and signing behind an experimental flag, default off. Re-evaluate at each draft revision | (a) Ignore until it is an RFC. (b) Enable by default | (a) Retro-fitting "sign at exit with the envelope" into a finished queue is expensive. (b) Nine draft revisions in eight months and no production receiver confirmed [V2]; wire format still moving | high |
| D8 | DKIM1 signing | RSA-2048 always; Ed25519 as a second signature except for destinations on an "RSA only" list (shipped with Yahoo's MX suffix); `relaxed/relaxed`; oversigning; `t=` and 7-day `x=`; four CNAME-delegated selector slots; 6-month rotation; third provider-domain signature in hosted mode | RSA-2048 only, everywhere | Safest for deliverability today, but gives no algorithm agility and makes the later switch a DNS project for every tenant. The per-destination list removes the one documented risk (Yahoo). Publish both keys from day one either way | medium |
| D9 | Envelope sender | Always in the tenant's domain: the user's address for personal mail; `bounce+<signed token>` for bulk and system mail; `fwd+<signed token>` in the receiving alias's domain for forwards | Shared provider bounce domain with classic VERP/SRS0 | Fails SPF alignment (Google: both alignments "will eventually be a sender requirement"), fails DKIM2's `mf=`/`d=` rule, pools all tenants' reputation on one domain, and SRS0 leaks and overflows | high |
| D10 | Outbound TLS policy | REQUIRETLS override, then DANE, then MTA-STS, then opportunistic TLS with one cleartext retry; default `outbound_min_tls = opportunistic`, tenant-selectable `required`; TLS 1.2 and 1.3 only; every cleartext delivery visible to the sender | Default `required` (never cleartext) | rustls cannot speak TLS 1.0/1.1, so remote hosts stuck on old TLS would turn into bounces instead of cleartext deliveries; the AS draft still expects receivers without confidentiality. Operators of a privacy-focused service can flip the default | medium |
| D11 | Refusal point | Everything is decided before the final 250; one tenant per transaction via `452 4.5.3`; no accept-then-bounce | Accept fast, filter after, bounce or drop | Backscatter and silent loss; RFC 9989 §7.2 and 5321bis §6.2 both prefer refusal in session | high |
| D12 | Greylisting | Off by default; selective for clients without forward-confirmed PTR or with a weak block-list hit; RFC 6647 parameters | Greylist all unknown senders | Delays legitimate first contact by minutes to hours; large senders retry from different addresses; modern spam sources retry. The selective form keeps most of the benefit | medium |
| D13 | Bare CR or LF in content | Refuse (`554 5.6.0`) on all listeners, after reading to the proper terminator, then close; per-network "normalize" override | Normalize silently (Postfix's default "normalize" mode) | Changes bytes under existing DKIM signatures and hides broken senders. Postfix chose normalize for backward compatibility with an installed base Kin does not have. Risk: a few legitimate senders still emit bare LF (R4) | medium |
| D14 | Spam filtering | Built-in policy engine always on; Rspamd over HTTP as the optional content scanner behind a `Scanner` trait | Write a full native content filter | Years of rule and corpus work; Rspamd is Apache-2.0 and has an official Rust client | high |
| D15 | Queue | Postgres rows per recipient, `SKIP LOCKED` leases, per-destination state, fair tenant scheduling; schedules in section 5.2; 5-day expiry; delay notices at 4 h and 24 h | Dedicated queue store (embedded key-value store or files) | Second storage system to operate and back up; the owner asked for Postgres and S3; transactional coupling between "message accepted" and "delivery scheduled" is free in one database | high |
| D16 | Hosted-domain DNS | One shared MX host set; SPF include with `~all`; four DKIM CNAMEs; DMARC `none` then `quarantine` with `np=reject`; MTA-STS and TLS-RPT by CNAME; ownership TXT first | Per-tenant MX hostnames and customer-managed TXT records for everything | More records, no key rotation without customer action, SNI-dependent certificates, weaker DANE story | high |
| D17 | Legacy access | IMAP4rev2 plus rev1 gateway as the second milestone with the extension set in section 2.8, OBJECTID and JMAPACCESS mapped to JMAP ids. **No POP3** | Implement POP3 for completeness | Gmail, the largest POP *client*, is ending POP fetch by January 2027 and tells users to forward; POP3 has no folders or flags and maps badly onto a JMAP store; IMAP covers every client that speaks POP3 | high |
| D18 | Submission and SASL | Port 465 implicit TLS as the primary, 587 optional; PLAIN with Kith-issued app passwords, OAUTHBEARER and XOAUTH2 with Kith access tokens; no AUTH on port 25; `Received` for authenticated submission does not expose the client address | Add SCRAM-SHA-256(-PLUS) and LOGIN in v1 | SCRAM only helps for password credentials, which Kin does not have (passkeys and tokens); app passwords are random. LOGIN is obsolete; add it only if a named device needs it | medium |
| D19 | DSN extension | Not advertised on port 25; advertised on submission; RFC 3464 DSNs generated for local senders | Advertise DSN on the MX as well | `NOTIFY=SUCCESS` would make Kin confirm deliveries to any external sender, an address-validity oracle and a privacy leak (owner requirement 3 in spirit) | medium |
| D20 | Reports | Send DMARC aggregate reports daily; do not send failure reports; send TLS-RPT daily; ingest DMARC, TLS-RPT and ARF | Send nothing in v1 | RFC 9989 §8 makes daily aggregate reports a SHOULD for receivers, and they are how other domains fix their mail to Kin users. Cheap once results are stored | medium |
| D21 | Docker default | `sandbox` mail mode in the quick-start image; `relay` and `direct` explicit | Default to `direct` | Fails silently on blocked port 25, missing PTR and hidden client addresses; risks an open relay through a trusted bridge network | high |
| D22 | Storage of the message | Keep the raw RFC 5322 octets immutable and byte-exact as the source of truth; the structured binary document is a derived, rebuildable index | Store only the structured document and regenerate RFC 5322 on demand | DKIM, ARC and DKIM2 verification, S/MIME and OpenPGP, IMAP `BODY[]`, forwarding without breaking signatures, and DSN return-of-content all need the original bytes; JMAP `Email.blobId` is defined as the raw message | high |
| D23 | Internationalized mail | Accept and send SMTPUTF8; store UTF-8 headers; create only "interoperable" addresses; never downgrade in transit (bounce with 5.6.7 if the next hop lacks SMTPUTF8) | ASCII only in v1 | The AS draft says SMTPUTF8 "SHOULD be supported, at least in MTAs"; parsers already handle it; refusing it rejects legitimate mail | high |
| D24 | Size limits | Advertise `SIZE 52428800` (50 MiB) inbound; cap submission at 36 MiB on the wire (about 25 MiB of attachments after base64); both configurable | Unlimited or very large | Memory, storage and abuse; large receivers refuse far smaller messages anyway [R for their exact limits] | low |

## 11. Risks and open questions

### 11.1 Risks

| # | Risk | Effect | Mitigation |
|---|---|---|---|
| R1 | DKIM2 changes again before publication (draft-09 is three weeks old; `mail-auth` implements draft-08) | Wire format churn | Keep it behind a flag; depend only on the two architectural rules (sign at exit, envelope sender inside `d=`) |
| R2 | ARC is declared Historic while three large receivers still ask for it | Either wasted work or lost forwarding deliverability | Keep ARC a thin, removable module; watch `draft-ietf-dmarc-arc-to-historic` and the providers' pages |
| R3 | The Ed25519 picture is based on one secondary test (April 2026) and one Yahoo FAQ sentence | The "RSA only" list may be wrong or incomplete | Before launch, send dual-signed test mail to Gmail, Outlook.com, Yahoo and iCloud and read the Authentication-Results; make the list configurable |
| R4 | Refusing bare LF rejects some legitimate senders | Lost inbound mail | Metric and log per sender; per-network "normalize" override; revisit the default after a month of real traffic |
| R5 | New IPs and domains start with no reputation, and port 25 may be blocked at the host | "It does not deliver" is the first impression of a self-hoster | Sandbox default, relay mode, `kin doctor mail`, clear documentation |
| R6 | Reusing four fixed DKIM selector names conflicts with the DKIM2 BCP draft ("Selector names SHOULD NOT be reused once retired") | Possible friction with DKIM2 verifiers later | Offer `_domainkey` zone delegation (NS) as an alternative for customers who accept it; revisit when the BCP stabilises |
| R7 | RFC 9989 tree walk and RFC 7489 PSL receivers can disagree on the organizational domain | Rare alignment differences for deep subdomains | Sign with `d=` equal to the exact From domain and publish DMARC at every From domain in use |
| R8 | `sieve-rs` is AGPL; writing an interpreter is real work | Schedule | Start with the base language and five extensions; property-test against published examples |
| R9 | Shared MX hosts mean one bad certificate or TLSA rollover breaks DANE/MTA-STS delivery for every tenant at once | Outage | Automated rollover with pre-published TLSA, monitoring through incoming TLS-RPT, `mode: testing` first |
| R10 | Provider rules keep moving (Google signals that both alignments will become mandatory) | Policy drift | Kin already aligns both; re-read the four provider pages quarterly |
| R11 | The GitHub and crates.io APIs rate-limited this session; a few facts come from README files rather than API metadata (Stalwart licence, Rspamd version) | Low | They were read from the repositories' own files |

### 11.2 Questions only the owner can answer

1. **Licence of Kin.** Apache-2.0 like Kith, or AGPL? It decides whether `sieve-rs` (and code borrowed from Stalwart) is usable.
2. **Is Kin primarily a hosted service, a self-hosted product, or both from day one?** It decides how much of section 5.9 (pools, warm-up automation, provider-level DKIM signature, feedback-loop enrolment) is v1.
3. **App passwords.** Legacy IMAP/SMTP clients need a static credential. Does Kith get a "scoped, revocable, non-interactive credential" concept, or does Kin hold these itself? Kith's OIDC spec shows authorization-code, refresh and token-exchange grants [V: `/Users/carter/Code/kith/spec/07-oidc.md:22`], no static credential.
4. **Open client registration.** The emerging native-client OAuth profile (`draft-ietf-mailmaint-oauth-public-08`) relies on RFC 7591 dynamic registration. Kith currently approves client requests through an admin endpoint [V: `spec/07-oidc.md:205`]. Is open registration acceptable for mail clients?
5. **Where do DKIM and TLS private keys live?** In Kith's vault (wrapped, unwrapped in memory by the MTA), or in Kin's own secret store?
6. **Reserved local parts.** `bounce`, `fwd`, `dmarc-reports`, `postmaster`, `abuse` (RFC 2142) become unavailable to users on every hosted domain. Acceptable, and should they be configurable per tenant?
7. **Default outbound TLS floor.** `opportunistic` (recommended for interop) or `required` (privacy-first)?
8. **Default expiry.** 5 days (RFC guidance, recommended) or 3 days (faster failure notice, Stalwart's default)?
9. **Catch-all and the "one mailbox per receiving address" idea.** Should a catch-all create mailboxes automatically for every address seen? It makes address harvesting visible as mailbox spam; a cap or an approval step is advisable.
10. **Does Kin offer bulk/list sending at all in the first year?** If not, one-click unsubscribe generation, the `bulk` pool and complaint automation can wait; the receiver side of RFC 8058 cannot.
11. **Who operates DNS for the provider zone?** DANE needs a DNSSEC-signed provider zone and automated TLSA rollover.

### 11.3 Needs more research

1. Live verification matrix: what Gmail, Outlook.com, Yahoo and iCloud report today for Ed25519, dual signatures, ARC sets and the `tls` Received clause.
2. Current DNSBL licensing terms for a hosted multi-tenant service.
3. The exact Rspamd deployment footprint for the production compose profile.
4. Whether any large receiver has started verifying DKIM2 experimentally (a vendor blog claims "experimental mode in Q4 2026" [V2]; no primary confirmation found).
5. BIMI certificate requirements per mailbox provider (not read in this session).

