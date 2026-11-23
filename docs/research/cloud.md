# Cloud deployment for Kin: cheap, easy, secure, with Terraform

Research report, written 2026-11-22. Topic: requirement R12 ("easy to deploy to the cloud and be as cheap,easy
as possible while stll secure ... digitalocean ... aws, azure, deploy with terraform"), with R11 (Docker image),
R14 (end-to-end encryption), R18, R20 and R21 (message bus, serverless, hosting modes) where they bear on it.

## 0. How to read this

Every claim carries one of these marks.

| Mark | Meaning |
|---|---|
| **[W]** | I read the primary source on the web in this session (2026-11-22). The URL is in section 12 |
| **[R]** | I read a local file in this session (`file:line`) |
| **[S]** | Taken from a search-result summary or a forum thread in this session; the primary source was not read, or is not authoritative |
| **[M]** | Recalled from memory, not checked today. Treat as a lead |
| **[A]** | My assumption or design proposal |

Prices are list prices in USD, before tax, read on 2026-11-22. AWS prices are `us-east-1` from the AWS Price
List bulk API (files published 2026-11-04 to 2026-11-21). Azure prices are `eastus` from the Azure Retail Prices
API. DigitalOcean prices are from `docs.digitalocean.com` (pages dated up to 2026-11-17) and
`www.digitalocean.com/pricing`. A month is 730 hours for AWS and Azure; DigitalOcean bundled plans cap at 672
hours, so its monthly prices are flat.

Sizing assumption used in every cost table **[A]**: one organisation, up to 25 mailboxes, 20 GB of blobs, a 5 GB
database, 5,000 outbound messages a month, under 100 GB of egress. Kin does not exist yet, so its memory use is
a budget, not a measurement: 300 MB for the server, 300 MB for Postgres, 250 MB for the OS and Docker (section
10, requirement A1).

I did not create any cloud resource. Nothing here was tested on a live Droplet, instance or VM.

Two agents wrote this report in the same session. The first drafted sections 0 to 5.13; the second re-checked
the claims later decisions rest on, corrected 5.9 and 5.12, and wrote 5.14 and sections 6 to 12. "I" means
whichever of the two read the source; the marks mean the same throughout.

## 1. The findings that decide the architecture

1. **None of the three target clouds lets a new pay-as-you-go account deliver mail directly.** DigitalOcean
   blocks outbound TCP 25, 465 and 587 on all Droplets **[W]**. AWS blocks outbound 25 by default and lifts it
   by form, with many public refusals **[W]**. Azure blocks outbound 25 for every subscription type except
   Enterprise Agreement and MCA-E, with no request path for the others **[W]**. The Terraform default must
   therefore send through a relay, and "direct delivery" is an opt-in the operator turns on after the provider
   has lifted the block.
2. **On DigitalOcean a relay must be reached on a port other than 25, 465 and 587, or over HTTPS.** The
   application needs a configurable relay port (2525, 2587, 2465) and should have an HTTP API transport.
3. **A relay reads every outbound message.** That is in tension with R14. Section 2.5 gives a third mode, an
   "egress node" the operator owns on a provider that allows port 25, which keeps third parties out for about
   5 euros a month.
4. **Inbound mail works on a plain VM on all three, and on almost no container platform.** DigitalOcean App
   Platform refuses SMTP ports **[W]**; AWS App Runner is closed to new customers **[W]**; ECS Express Mode,
   Lambda Web Functions and Lambda MicroVMs take HTTPS only **[W]**. Azure Container Apps and Fly.io can take
   raw TCP on 25 **[W]**. A small VM is also the cheapest thing on every provider.
5. **Reverse DNS is automatable on all three for IPv4 and on none for IPv6.** DigitalOcean derives the PTR
   from the Droplet name **[W]**; AWS has `aws_eip_domain_name` **[W]**; Azure has `reverse_fqdn` on the
   public IP **[W]**. IPv6 PTR is a support case on AWS, unsupported on Azure, and irrelevant on DigitalOcean,
   which blocks SMTP over IPv6 **[W]**. Kin should receive on IPv6 and send on IPv4 only, unless told
   otherwise.
6. **Highly available managed Postgres is cheap only on AWS.** RDS Multi-AZ `db.t4g.micro` is $23.36 a month
   **[W]**. Azure's Burstable tier does not support high availability, so the floor is two General Purpose
   nodes at about $260 **[W]**. DigitalOcean stops offering standby nodes on new Standard Edition clusters on
   30 November 2026; Advanced Edition starts at $130 a node **[W]**.
7. **Kin's sign-in depends on a Kith hub, and the hub is a single-instance service today**: plain HTTP,
   `hub.sqlite` and JSON key files in a data directory (`/Users/carter/Code/kith/crates/kith-hub/src/lib.rs:404-441,
   1587-1589`; `crates/kith-hub/Cargo.toml:24`) **[R]**. Every layout below has a `kith` container and a
   volume for it, and the highly available layout is blocked on the hub (risk K1).
8. **The owner's Lambda remark is correct.** The Lambda function timeout is now 1,800 seconds (30 minutes),
   and 5,400 seconds for asynchronous invocations on Lambda Managed Instances **[W]**. It does not make Lambda
   a mail server: nothing in Lambda accepts TCP 25. It does make a "serverless" hosting mode for the HTTP side
   workable (section 4.5).
9. **Rollback to an older image needs the application's help.** The `sqlx` migrator refuses a database that
   has a migration the binary does not know (`ignore_missing: false` by default, `MigrateError::VersionMissing`)
   **[W]**. Pinning digests is not enough; Kin needs its own schema-compatibility marker (8.4, A15).
10. **Docker's default seccomp profile blocks io_uring** **[W]**, and user namespaces cannot be combined with
    host networking **[W]**. The hardened container (6.2) therefore constrains the runtime Kin may use (A10).
11. **Only AWS and Azure can give Kin a DNS credential limited to named records** (Route 53 condition keys on
    record names and types; Azure DNS role assignments on single record sets) **[W]**. DigitalOcean token scopes
    are per resource type for the whole team **[W]**. So on AWS and Azure Kin publishes and rotates its own DKIM,
    TLSA and MTA-STS values; on DigitalOcean a second apply or a paste does (5.9).
12. **Certificate and blocklist monitoring is Kin's job.** Let's Encrypt stopped sending expiry emails on
    4 June 2025 and offers 45-day and 6-day profiles **[W]**; Spamhaus does not accept free queries from "large
    shared hosting environments" **[W]**, so the status page needs a Data Query Service key (8.7).
13. **Templates that others wrote get the client address wrong.** The Stalwart templates for Coolify, Dokploy
    and CapRover publish mail ports three different ways, and CapRover's asks the user to paste a script to get
    real client addresses **[W]**. Kin should ship its own templates with host networking (7.6).

## 2. Mail facts per provider

### 2.1 The three targets

| | DigitalOcean Droplet | AWS EC2 | AWS Lightsail | Azure VM |
|---|---|---|---|---|
| Outbound TCP 25 | Blocked. "SMTP ports 25, 465, and 587 are blocked on all Droplets" (Droplet limits). The block applies to all Droplets and "includes traffic passing through a Reserved IP" (support page, dated 2026-04-07) **[W]** | Blocked by default "to public IPv4 addresses and IPv6 addresses"; allowed to RFC 1918, RFC 6598 and the VPC's own range **[W]** | "By default, AWS blocks outbound traffic on port 25 on all Lightsail instances" **[W]** | "The Azure platform blocks outbound SMTP connections on TCP port 25 for deployed VMs", for all subscription types except Enterprise Agreement and MCA-E (page dated 2026-03-27) **[W]** |
| Outbound 465 and 587 | Blocked since 6 March 2025 (release note) **[W]** | Not restricted (the restriction text names port 25 only) **[W]** | Not restricted **[M]** | Relaying on authenticated port 587 "isn't restricted in Azure, regardless of the subscription type" **[W]** |
| History | Port 25 blocked "for all new accounts" from 22 June 2022; 465 and 587 added 6 March 2025 **[W]** | | | The older text that let pay-as-you-go subscriptions ask for an exemption is gone from the page **[W]** |
| How it is lifted | Not documented. A Marketplace listing for a mail server says "DigitalOcean usually has Port 25 closed ... you should contact DigitalOcean's support" **[W]**. Forum threads report case-by-case review and refusals **[S]** | Web form "Request to remove email sending limitations", one request per Region; "might take up to 48 hours"; must describe the use case and the plan to stop unwanted mail **[W]**. The article's own comment thread has more than a dozen reports of form-letter refusals for new and personal accounts **[W]** | Same form, signed in as the root user **[W]** | Enterprise Agreement, MCA-E: not blocked. Enterprise Dev/Test: a self-service diagnostic exempts the subscription; VMs must be deallocated and restarted. Everything else: no path; "we encourage you to use an authenticated SMTP relay service" **[W]** |
| Inbound TCP 25 | The docs do not say which direction is blocked. Reports describe an egress filter (outgoing SYNs unanswered) **[S]**, and a full mail server is sold in the Marketplace **[W]**. Treat as open, and have the setup check prove it | Open, subject to the security group. "AWS doesn't block inbound traffic on the Network Load Balancer" **[W]** | Open, subject to the instance firewall **[M]** | Open, subject to the network security group **[M]** |
| PTR for IPv4 | Automatic from the Droplet name when the name is an FQDN. "You cannot manually create PTR records." "Reserved IPs do not support PTR (rDNS) records" **[W]** | Self-service on an Elastic IP: `aws ec2 modify-address-attribute --allocation-id ... --domain-name ...`, Terraform `aws_eip_domain_name`. The forward A record must exist first. The address is locked to the account while the record exists **[W]** | Only through the request form: "you can't add or remove rDNS restrictions on Lightsail instances" **[W]** | `ReverseFqdn` on the public IP resource (`azurerm_public_ip.reverse_fqdn`). Azure accepts it only if forward DNS already resolves to that address or to a name in the subscription; checked when set, not afterwards. Not settable in the portal **[W]** |
| PTR for IPv6 | Generated "only for the first IPv6 address assigned to the Droplet" **[W]** | "For IPv6 addresses, create an AWS Support case" **[W]** | No **[M]** | "Azure currently supports reverse DNS only for public IPv4 address resources" **[W]** |
| SMTP over IPv6 | "SMTP traffic over IPv6 is blocked at the network level" **[W]** | Outbound 25 to IPv6 blocked by default, same form **[W]** | Same **[M]** | Same block as IPv4 **[M]** |
| IPv6 for the VM | A /124 (16 addresses) per Droplet; not on custom images; not inside the VPC **[W]** | Dual-stack VPC, a /64 per subnet, no charge for IPv6 addresses **[M]** | Dual-stack and IPv6-only bundles **[W]** | Dual-stack VNet; a Standard IPv6 public IP **[M]** |
| Stable IPv4 | The Droplet's own address lasts for the life of the Droplet, and survives a resize **[W]**. A Reserved IP is free while assigned and $5 a month while not, but carries no PTR and no SMTP **[W]** | Elastic IP, $0.005 an hour whether attached or not ($3.65 a month) **[W]** | Static IP, free while attached, $0.005 an hour detached **[W]** | Standard static public IP, $0.005 an hour ($3.65 a month). Basic SKU can no longer be created **[W]** |
| DNS hosting and DANE | Free. A, AAAA, CAA, CNAME, MX, NS, PTR, SRV, TXT. No DNSSEC, so no TLSA and no DANE; CAA parameters such as `accounturi` are not accepted **[W]** | Route 53: $0.50 a zone **[W]**; TLSA, SVCB, HTTPS, SSHFP and DS record types **[W]**; DNSSEC signing **[M]** | Lightsail DNS zones **[M]** | Azure DNS: $0.50 a zone, $0.40 per million queries **[W]**; DS and TLSA records "if the zone is signed with DNSSEC" **[W]** |

Consequences for Terraform:

- On DigitalOcean the mail identity is the Droplet itself. The module must name the Droplet `mail.example.com`
  to get the PTR, must not put a Reserved IP in front of it, and must never replace the Droplet for a routine
  change (`lifecycle { ignore_changes = [user_data, image] }`), because a new Droplet is a new address.
- On AWS and Azure the address is a separate resource (Elastic IP, public IP) with `prevent_destroy`, so the
  VM can be replaced under it.
- The PTR on AWS and Azure depends on the forward record. When the zone is hosted elsewhere the PTR cannot be
  set in the first apply. The module takes `set_reverse_dns = true` only after the A record resolves, or does
  it in the same apply when it also manages the zone.

### 2.2 Container platforms and SMTP

| Platform | Raw TCP in on 25 | Outbound 25 | Scale to zero | Verdict |
|---|---|---|---|---|
| DigitalOcean App Platform | No: "You cannot open SMTP ports on App Platform containers." amd64 images only, no volumes, traffic passes through Cloudflare's CDN **[W]** | No | Yes, for HTTP ("Inactivity Sleep") **[W]** | HTTP only. The CDN in the path also means a third party terminates TLS |
| DigitalOcean Kubernetes | Yes, a `LoadBalancer` Service with a TCP rule; $12 a node for a regional load balancer **[W]** | Blocked like Droplets (nodes are Droplets) **[M]** | No | Works; costs more than one Droplet |
| AWS ECS on Fargate | Yes behind a Network Load Balancer, or on the task's own public address (not stable) **[M]** | Blocked like EC2 (the block is on the network interface) **[W]** | No (nothing wakes a task on a TCP connect) | 0.25 vCPU and 0.5 GB on ARM is $7.21 a month, but a stable address needs a $16.43 load balancer **[W]** |
| AWS App Runner | HTTP only **[M]** | | | "No longer open to new customers"; AWS points to ECS Express Mode **[W]** |
| AWS ECS Express Mode | "Public or private HTTPS applications" behind a shared Application Load Balancer **[W]** | | | HTTP only |
| AWS Lambda functions | No listener. Timeout 1,800 s; streamed responses to 200 MB **[W]** | Blocked like EC2, and only from inside a VPC **[W]** | Yes | HTTP side only, see 4.5 |
| AWS Lambda Web Functions | "Serverless HTTP servers"; Node.js or Python, zip packages; request timeout 3 to 900 s; 2 vCPU and 2 GB per environment **[W]** | | Yes | New in 2026. No Rust path documented on the pages I read |
| AWS Lambda MicroVMs | "Clients connect to the running MicroVM through its dedicated HTTPS endpoint"; HTTP, WebSockets, SSE; maximum lifespan 28,800 s (8 hours) **[W]** | | Suspend and resume | A sandbox, not a server |
| AWS Lightsail containers | HTTPS endpoint only **[M]** | | No | No |
| Azure Container Apps | Yes. TCP ingress with `exposedPort` "from 1 to 65535 (can't be 80 or 443)"; external TCP needs an environment in a virtual network; five extra ports per app **[W]** | "Sending email on Port 25 is unsupported for all other Azure Platform-as-a-Service (PaaS) resources" **[W]** | Yes: a TCP scale rule with `minReplicas: 0` is documented **[W]**. Whether the first connection is held while a replica starts, I did not verify | The only target-cloud container platform that could take mail. Postgres still runs all month |
| Azure Kubernetes Service, EKS | Yes, a `LoadBalancer` Service **[M]** | Blocked like VMs | No | EKS control plane is $0.10 an hour, $73 a month **[W]** |
| Fly.io (not a target) | Yes: "inbound email is completely OK with a regular TCP [[services]] block and dedicated IP" (staff, June 2026) **[W]** | "No per-account blocking of outbound port 25", but "we don't currently offer customer-configurable PTR records" (staff, August 2026) **[W]** | Yes: `auto_stop_machines` and `auto_start_machines` work on `[[services]]` with `protocol = "tcp"`; a cold start "takes about 2 seconds or more" **[W]** | The one place a container scales to zero and still answers on 25 |
| Railway (not a target) | No: the TCP proxy assigns its own host and port, for example `shuttle.proxy.rlwy.net:15140` **[W]** | "SMTP is only available on the Pro plan and above" **[W]** | Yes | Cannot be an MX |
| Render (not a target) | No: a web service is reached only over HTTP; private services take any port but are not public **[W]** | **[M]** restricted on free plans | Free tier only | Cannot be an MX |

### 2.3 Blocklists and address reputation

- The Spamhaus Policy Blocklist lists "end-user IP address ranges from which email should never be sent
  directly to the final destination". Networks add their own ranges and Spamhaus adds more. A single address
  can be excluded through `check.spamhaus.org` if it is static, runs a mail server, has matching forward and
  reverse DNS and is assigned to the requester; the exclusion lasts a year and is undone if spam is seen
  **[W]**. Whether a given cloud range is listed today has to be checked per address; I did not check any.
- DigitalOcean's own documentation says its ASN 393406 "is listed on UCEPROTECT" and that "DigitalOcean does
  not pay for delisting" **[W]**. UCEPROTECT level 3 lists whole networks; few large receivers use it **[M]**.
- AWS: "AWS works with ISPs and internet anti-spam organizations to reduce the chance that your email sent
  from these addresses will be flagged as spam", for Elastic IPs with a reverse record **[W]**.
- Azure: "there's no guarantee that external domains accept the incoming emails from the VMs", and such
  rejections "aren't covered by Azure support" **[W]**.
- Spamhaus refuses DNSBL queries that arrive through large public or cloud resolvers; AWS-hosted users are told
  to use its free Data Query Service **[S]**. Kin's own blocklist checks (inbound filtering and the status
  page) need a Data Query Service key or a local recursive resolver. This is a requirement on the application
  (O7).

### 2.4 Other providers people will ask about

| Provider | Outbound 25 | How lifted | PTR | Notes |
|---|---|---|---|---|
| Hetzner Cloud | "We block ports 25 and 465 by default on all cloud servers." 587 is open **[W]** | After a month and a first paid invoice "you can create a limit request"; decided case by case; enforced per account **[W]** | IPv4 and IPv6, by API (`hcloud_rdns`) **[M]** | Terraform provider `hetznercloud/hcloud` 1.70.2 **[W]**. Plans "from" about 5.49 euros a month on the site today **[S]** |
| OVHcloud | Open by default. Outgoing mail is scanned (Vade); an address found spamming has "port 25 of your server" blocked at the network, with self-service unblocking **[W]** | Not needed | IPv4 and IPv6 **[M]** | The least friction for direct delivery |
| Vultr | "Outbound traffic on port 25 is blocked on all new Vultr Compute Instances"; 465 and 587 open **[W]** | Support ticket with the use case **[W]** | IPv4 and IPv6 **[M]** | |
| Akamai (Linode) | Outbound 25, 465 and 587 restricted "for some new accounts created after November 5th, 2019" **[W]** | Support ticket; they ask for rDNS and forward DNS to be set first **[W]** | IPv4 and IPv6 **[M]** | |
| Scaleway | Ports 25, 465 and 587 blocked by default **[S]** | A switch, "Enable SMTP", in the security group after identity verification **[S]** | IPv4 and IPv6 **[M]** | Its docs were behind a bot challenge today; I did not read them |

All five allow a determined operator to deliver directly; none of the owner's three targets does without a
support decision. That is why section 2.5 proposes them as egress nodes rather than as a fourth module.

### 2.5 Relays, and what a relay costs

| Relay | Price (read today) | Ports | Limits and notes |
|---|---|---|---|
| Amazon SES | $0.10 per 1,000 messages and $0.12 per GB of attachments. Optional plans: Essentials $0.16, Pro $0.22 plus $105 a month, Enterprise $0.23 plus $500 a month, per 1,000. Dedicated IP $24.95 a month. Inbound $0.10 per 1,000 plus $0.09 per 1,000 256 KB chunks **[W]** | STARTTLS on 25, 587, 2587 **[W]**; implicit TLS on 465, 2465 **[M]** | New accounts are in a sandbox: 200 messages per 24 hours, 1 a second, verified recipients only, until production access is granted **[W]**. Also has an HTTPS API that an EC2 instance role can call with no stored credential **[M]** |
| Azure Communication Services Email | $0.00025 a message and $0.00012 per MB **[W]** | SMTP on 587 with a Microsoft Entra application as the credential **[W]** | Custom domains start at 30 messages a minute and 100 an hour per subscription; raised on request, "higher quotas are only available for verified custom domains" **[W]**. 100 an hour is too low for an organisation on day one |
| Postmark | Free 100 a month. Basic $15 for 10,000, then $1.80 per 1,000. Pro $16.50. Dedicated IP from $50 **[W]** | "25, 2525, or 587" **[W]** | Stores message content for a retention period by default **[M]**. Its terms are written for application mail; check them for person-to-person mail **[M]** |
| Mailgun | Free 100 a day. Basic $15 for 10,000. Foundation $35 for 50,000. Scale $90 for 100,000 **[W]** | "25, 465, 587, and 2525" **[W]** | |
| Mailjet | Free 6,000 a month, 200 a day. Essential $19 and Premium $29 for 15,000 **[W]** | 25, 587, 465, 2525 **[S]** | |
| Scaleway Transactional Email | Not read (403). Free allowance then per 1,000 **[M]** | 25, 587, 2587; 465, 2465 **[S]** | European operator, useful where data residency matters |

What a relay costs beyond money:

| Area | Effect |
|---|---|
| Privacy | The relay receives the full content and envelope of every outbound message. With R14 the message Kin hands over is plaintext whenever the recipient is an ordinary mail user, which is most of the time. The recipient's own MX also sees it, so the relay is one more reader, not the first. Several relays keep content or event logs for days **[M]**. The relay becomes a data processor for the operator's users |
| DKIM | Kin can and should sign before relaying, with `d=` the user's domain, so DMARC passes on DKIM alignment whatever the relay does. Relays usually add their own signature as well. The relay must not rewrite the body or signed headers; SES, Postmark and Mailgun pass a raw message through unchanged when it is submitted over SMTP **[M]** |
| SPF | The envelope sender is the relay's bounce domain unless a custom return path is set up (SES "custom MAIL FROM", an MX and a TXT on a subdomain). Without it SPF passes for the relay's domain, not aligned; DMARC still passes on DKIM |
| Bounces | The relay receives the bounce and reports it by webhook or notification, not as a DSN to Kin. Kin needs either a custom return path that points back at itself or a webhook endpoint per relay |
| Deliverability control | Reputation is the relay's shared pool unless a dedicated address is bought. Good for a small sender on day one; no control when a neighbour misbehaves. The relay can suspend the account on complaint rates |
| Limits | The SES sandbox and the ACS hourly quota both need a human request before real use |
| Standards | Outbound MTA-STS and DANE enforcement, REQUIRETLS and TLS reporting are the relay's behaviour, not Kin's. R3 ("latest standards") holds for outbound only in direct mode |

**Decision: outbound mode.**

| | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|
| Default | `outbound_mode = "relay"`, with the relay chosen and its credential entered in Kin's setup wizard after the apply, not in Terraform. On AWS the module can prepare SES (domain identity, DKIM, custom MAIL FROM) and grant the instance role `ses:SendRawEmail`, so no credential exists at all | Direct delivery by default, with instructions to ask the provider to open port 25 | The first apply would produce a server that cannot send, on all three targets, for days or for ever |
| For operators who will not accept a third-party reader | An egress node: a second, very small VM on a provider that allows port 25 (2.4), running the same image with `--roles egress` in `direct` mode, with its own address, PTR and SPF entry. The main server stays in `outbound_mode = "relay"` and submits to it over mutual TLS on a port the home cloud does not block. Cost about 5 euros a month. The module for it comes after the three targets | Ask for the block to be lifted on the home cloud | Not available at all on Azure pay-as-you-go; undocumented on DigitalOcean; often refused on AWS |
| When the provider has lifted the block | `outbound_mode = "direct"`; the module then also sets the PTR and adds the address to SPF | | |

`relay` and `direct` are two of the three mail modes in `mail.md` 9.1 **[R]**. The third, `sandbox` (nothing
leaves the machine), is the quick-start image's default and is never what Terraform deploys.

## 3. Service menus and prices

### 3.1 DigitalOcean

| Part | Service | Smallest useful size | Price | Notes |
|---|---|---|---|---|
| Compute | Basic Droplet, regular CPU | 512 MiB / 1 vCPU / 10 GiB / 500 GiB transfer | $4.00 | **[W]**. x86-64 only **[M]** |
| | | 1 GiB / 1 vCPU / 25 GiB / 1,000 GiB | $6.00 | **[W]** |
| | | 2 GiB / 1 vCPU / 50 GiB / 2,000 GiB | $12.00 | **[W]** the default |
| | | 2 GiB / 2 vCPU / 60 GiB / 3,000 GiB | $18.00 | **[W]** |
| | | 4 GiB / 2 vCPU / 80 GiB / 4,000 GiB | $24.00 | **[W]** |
| | v5 configurations (new in 2026) | per resource: shared vCPU $0.0158219/h, memory $0.0040411 per GiB-hour, boot disk $0.000137 per GiB-hour; no monthly cap; public IPv4 "billed separately", "currently $0.00" | | **[W]**. Cannot be switched to or from a bundled plan. Not the default: the price is less predictable |
| | App Platform container | 1 shared vCPU / 512 MiB | $5.00 | **[W]** no SMTP |
| | Kubernetes | Droplet prices for nodes; control plane free **[M]** | | |
| Postgres | Managed, Standard Edition, single node | 1 GiB / 1 vCPU, 10 GiB | $15.15 | **[W]** daily backups and 7 days of point-in-time recovery; LUKS at rest; no superuser |
| | | 2 GiB / 1 vCPU, 30 GiB | $30.45 | **[W]** |
| | | 4 GiB / 2 vCPU, 60 GiB | $60.90 | **[W]** |
| | Standby node | same price as the primary | | **[W]** from 15 October 2026 for new accounts and 30 November 2026 for all accounts, new Standard Edition clusters are limited to plans of at most 4 GiB of RAM and "cannot ... add standby or read-only nodes" |
| | Advanced Edition | 8 GiB / 2 vCPU dedicated, 50 GiB minimum | $130 a node, storage $0.115 per GiB | **[W]** the only edition with standby nodes for new clusters after 30 November 2026. Shared-CPU Advanced plans from 8 GiB were announced for 15 October; their prices were not on the page |
| Object storage | Spaces | subscription: 250 GiB stored, 1,024 GiB out | $5.00, then $0.02 per GiB stored, $0.01 per GiB out | **[W]** S3-compatible, partial: SSE-C, versioning and bucket policies by API only, no bucket-level encryption setting. Per-bucket keys with `read` or `readwrite` grants. 800 operations a second per bucket. Free transfer to Droplets in the same region |
| | Spaces Cold Storage | | $0.007 per GiB, $0.01 per GiB retrieved, 30-day minimum | **[W]** a fit for backups |
| Block storage | Volumes | 1 GiB to 16 TiB | $0.10 per GiB | **[W]** "encrypted with LUKS"; survives the Droplet |
| Static address | Reserved IP | | free assigned, $5 unassigned | **[W]** not usable for mail (2.1) |
| Load balancer | Regional | 1 node | $12 (HTTP type, also forwards TCP, PROXY protocol) or $15 (network type, keeps the source address, no PROXY protocol) | **[W]** Let's Encrypt on the balancer needs the zone at DigitalOcean; passthrough is the mode Kin needs |
| DNS | | | free | **[W]** no DNSSEC |
| Firewall | Cloud Firewall | | free | **[W]** 50 rules a firewall; stateful; applied by tag; no logs |
| Secrets | Secrets Manager | 25 secret-months and 100,000 reads a month free, then $0.40 and $0.05 per 10,000 | | **[W]** public preview since 2 November 2026; control panel and `doctl` only; a Droplet has no identity to read it with |
| Backups | Droplet backups | weekly 20% or daily 30% of the Droplet price; or by use, $0.01 to $0.04 per GiB | | **[W]** whole-disk images |
| | Snapshots | | $0.06 per GB | **[W]** |
| Monitoring | Monitoring and alerts | | free | **[W]** agent on the Droplet |
| | Uptime | one check free, then $1 each | | **[W]** |
| Egress | Droplet transfer pool | 500 GiB to 6,000 GiB by plan, pooled across the team | $0.01 per GiB over | **[W]** inbound free |
| Registry | Container Registry | 500 MiB, one repository | free | **[W]** not needed; images come from GHCR |
| Admin access | Droplet Console | | free | **[W]** it is SSH from DigitalOcean: "your cloud firewall ... must accept SSH traffic". There is no agent-based session manager |
| Metadata | `169.254.169.254/metadata/v1/` exposes `user-data`, `vendor-data`, `tags/` | | | **[W]** "You cannot modify user data after a Droplet is created" |
| Disk encryption | Volumes and managed databases: LUKS at rest **[W]**. The Droplet's own disk: not documented either way | | | |

### 3.2 AWS (`us-east-1`)

| Part | Service | Smallest useful size | Price a month | Notes |
|---|---|---|---|---|
| Compute | EC2 `t4g.micro` (ARM, 2 vCPU, 1 GiB) | | $6.13 | **[W]** $0.0084 an hour |
| | EC2 `t4g.small` (ARM, 2 vCPU, 2 GiB) | | $12.26 | **[W]** the default |
| | EC2 `t4g.medium` (ARM, 2 vCPU, 4 GiB) | | $24.53 | **[W]** |
| | EC2 `t3.small` (x86, 2 vCPU, 2 GiB) | | $15.18 | **[W]** |
| | Lightsail bundle with IPv4 | 0.5 GB $5, 1 GB $7, 2 GB $12, 4 GB $24 | | **[W]** hourly rates of $0.00672, $0.0094, $0.01612, $0.03225 over 744 hours. IPv6-only bundles are $3.50, $5, $10, $20. Disk and a transfer allowance are included **[M]** |
| | Fargate, ARM | 0.25 vCPU, 0.5 GB | $7.21 | **[W]** $0.03238 per vCPU-hour, $0.00356 per GB-hour |
| | Lambda | | $0.0000133334 per GB-second on ARM, $0.20 per million requests; 400,000 GB-seconds and a million requests free each month | **[W]** |
| | EKS control plane | | $73.00 | **[W]** |
| Postgres | RDS `db.t4g.micro`, Single-AZ | | $11.68 plus $0.115 per GB of gp3 | **[W]** |
| | RDS `db.t4g.micro`, Multi-AZ | | $23.36 plus $0.23 per GB | **[W]** |
| | RDS `db.t4g.small` | | $23.36 Single-AZ, $47.45 Multi-AZ | **[W]** |
| | Aurora Serverless v2 | 0.5 ACU running all month | $43.80 ($0.12 per ACU-hour) | **[W]** can pause to zero capacity **[M]** |
| | Lightsail database | 1 GB | $15, high availability $30 | **[W]** |
| Object storage | S3 Standard | | $0.023 per GB; $0.005 per 1,000 writes, $0.0004 per 1,000 reads | **[W]** encrypted at rest by default **[M]** |
| Block storage | EBS gp3 | | $0.08 per GB; snapshots $0.05 per GB | **[W]** encryption is a setting, per volume or per Region default **[M]** |
| Static address | Any public IPv4, in use or idle | | $3.65 | **[W]** $0.005 an hour. IPv6 is free **[M]** |
| Load balancer | Network Load Balancer | | $16.43 plus $0.006 per NLCU-hour, plus $3.65 for each zone's public IPv4 | **[W]** TCP and TLS listeners; keeps the client address; PROXY protocol v2 optional **[M]** |
| | Lightsail load balancer | | $18 | **[W]** HTTP and HTTPS only **[M]** |
| DNS | Route 53 | | $0.50 a zone (first 25); queries about $0.40 per million **[M]** | **[W]** |
| Secrets | SSM Parameter Store, standard | | free **[M]** | SecureString under the AWS-managed key |
| | Secrets Manager | | $0.40 a secret, $0.05 per 10,000 calls | **[W]** |
| | KMS customer key | | $1 a key, $0.03 per 10,000 requests | **[W]** |
| Monitoring | CloudWatch | alarm $0.10; custom metric $0.30; logs $0.50 per GB ingested, $0.03 per GB stored | | **[W]** |
| Egress | Data transfer out | first 100 GB a month free, then $0.09 per GB | | **[W]** |
| NAT | NAT gateway | | $32.85 plus $0.045 per GB | **[W]** avoid it: give the instance a public address instead |
| Admin access | Systems Manager Session Manager | | free for EC2 **[M]** | no inbound port at all. Lightsail has no instance role and no Session Manager **[M]** |
| Mail | SES | | 2.5 | |
| New accounts | "Up to $200 in AWS Free Tier credits", free plan for 6 months | | | **[W]** the old 12-month free tier is gone for new accounts |

### 3.3 Azure (`eastus`)

| Part | Service | Smallest useful size | Price a month | Notes |
|---|---|---|---|---|
| Compute | `Standard_B2pts_v2` (ARM, 2 vCPU, 1 GiB) | | $6.13 | **[W]** $0.0084 an hour |
| | `Standard_B2ats_v2` (AMD, 2 vCPU, 1 GiB) | | $6.86 | **[W]** |
| | `Standard_B1s` (1 vCPU, 1 GiB) | | $7.59 | **[W]** |
| | `Standard_B1ms` (1 vCPU, 2 GiB) | | $15.11 | **[W]** the default. The v2 burstable families have no 2 GiB size |
| | `Standard_B2pls_v2` (ARM, 2 vCPU, 4 GiB) | | $24.53 | **[W]** |
| | `Standard_B2s` (2 vCPU, 4 GiB) | | $30.37 | **[W]** |
| | Container Apps, consumption | | $0.000024 per vCPU-second active, $0.000003 per GiB-second; 180,000 vCPU-seconds, 360,000 GiB-seconds and 2 million requests free each month | **[W]** |
| | AKS, Standard tier | | $73.00 | **[W]** the price list also shows a "FreeTierInfrastructureCost" meter at $0.05 an hour from 2026-10-01; I did not find what it applies to |
| Postgres | Flexible Server, Burstable `B1ms` | 1 vCore, 2 GiB | $12.41 plus $0.115 per GiB | **[W]** |
| | Flexible Server, Burstable `B2s` | | $49.64 | **[W]** |
| | High availability | General Purpose or Memory Optimized only: "Burstable: Not supported" for zone-redundant and same-zone | 2 x $129.94 (`D2ads_v5`) | **[W]** |
| Object storage | Blob Storage, hot, LRS | | $0.0208 per GB; $0.05 per 10,000 writes, $0.004 per 10,000 reads | **[W]** ZRS $0.026; cool $0.0152. Not the S3 API (3.4) |
| Block storage | Managed disk, Standard SSD E4 (32 GiB) | | $2.40 | **[W]** E6 64 GiB $4.80; Premium P4 $5.28. Encrypted at rest with platform keys by default **[M]** |
| Static address | Standard static IPv4 | | $3.65 | **[W]** |
| Load balancer | Standard Load Balancer | first 5 rules | $18.25 plus $0.005 per GB | **[W]** layer 4, keeps the client address **[M]** |
| DNS | Azure DNS | | $0.50 a zone, $0.40 per million queries | **[W]** |
| Secrets | Key Vault, Standard | | $0.03 per 10,000 operations | **[W]** read by the VM's managed identity |
| Monitoring | Log Analytics | first 5 GB a month free, then $2.30 per GB | | **[W]** |
| Egress | Data transfer out | first 100 GB a month free, then $0.087 per GB | | **[W]** |
| Networking | New virtual networks default to private subnets (API versions after 31 March 2026); a VM needs an explicit outbound method | | | **[W]** a public IP on the VM is one |
| Admin access | `az vm run-command`, serial console, Bastion **[M]** | | | |
| Mail | Azure Communication Services Email | | 2.5 | |

### 3.4 What Azure Blob not speaking S3 means

Azure Blob Storage has containers and block blobs, shared-access signatures instead of presigned URLs, Entra
tokens or account keys instead of SigV4, and block lists instead of multipart uploads **[M]**. An abstraction
written against the S3 API alone would lock Azure users into running a gateway.

**Decision: object storage crate.**

| | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|
| Crate | `object_store` 0.14.2 (published 2026-09-15, MSRV 1.85), features `aws`, `azure`, `fs` (and `gcp`, `http` exist) **[W]**, behind Kin's own trait. It is already the house choice (`conventions.md:269, 348`) **[R]** | `opendal` 0.59.5 (2026-10-18, MSRV 1.91), with `services-s3`, `services-azblob`, `services-fs` and some 60 more **[W]** | Larger surface than Kin needs, a newer compiler floor, and a second idiom next to the owner's existing code. Keep it in mind for one thing only: it has an `services-opfs` backend that could serve the WASM client's offline store |
| Contract | Use only what all backends share: put, conditional create, get, ranged get, head, delete, list by prefix, copy, multipart, and a signed URL where the backend has one. Keys are content addresses, so a retried put is harmless and no backend's conditional-write behaviour is load-bearing **[A]** | Use S3 features freely (object lock, S3 Select, bucket notifications) | Not on Spaces, not on Azure |
| Credentials | Take them from the platform where it has an identity: the EC2 instance role through IMDSv2, the Azure managed identity. `object_store` supports both **[M]**. Only DigitalOcean needs a stored key | Static keys everywhere | Puts a long-lived secret in Terraform state on two clouds that do not need one |

Spaces specifics the trait must tolerate: path-style or virtual-host addressing, region `us-east-1` as a dummy,
no checksum trailer (DigitalOcean's own Terraform backend example sets `skip_s3_checksum = true`) **[W]**.

## 4. Reference architectures

### 4.1 What is the same in all of them

Two or three containers **[A]**, pinned by digest:

| Container | Image | Listens | State |
|---|---|---|---|
| `kin` | `ghcr.io/cartercole/kin@sha256:...` (name from `conventions.md:602` **[R]**) | 25, 465, 443, 80 on the public interface; optional 587 and 993 | Blobs (bucket or volume), ACME account and certificates, DKIM keys |
| Kith hub | Either inside `kin` as a library (`kith.md` decision 8: "embedded ... for the demo and the all-in-one image; an external hub for production") or its own container `ghcr.io/cartercole/kith@sha256:...`, which does not exist yet (`conventions.md:620`, D17). The two sibling reports disagree and both leave it to the owner **[R]** | If separate: 7777, plain HTTP (`kith-hub/src/lib.rs:1587-1589`), on loopback only; `kin` terminates TLS and proxies the hub's hostname to it with the hub's `behind_proxy` set (`lib.rs:126-128`) **[R]** | `hub.sqlite`, `hub-key.json`, `hub-rsa-key.json`, `hub-secret.json`, `kels/` (`lib.rs:404-441`) **[R]**. "Losing the keys invalidates every token" (`kith.md:733`) **[R]** |
| `postgres` | `postgres:18@sha256:...`, volume at `/var/lib/postgresql` (`conventions.md:574, 616`) **[R]** | 5432 on loopback only | The database. Absent in the managed layouts |

Either way the deployment looks the same from outside, and the hub's directory is a volume that must be
backed up with the database. The layouts below draw the hub separately.

**Decision: where the hub runs in a cloud deployment.**

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| Its own container on its own origin, `id.<domain>` (`identity_hostname`, 9.2), plain HTTP on loopback, with `kin` terminating TLS and proxying that hostname. "In production put the hub on its own origin" (`kith.md` 5.1), because a script-injection bug in Kin's app would otherwise reach the hub's `kith_session` cookie **[R]** | The hub embedded in the `kin` process at the same origin (`kith.md` decision 8) | Right for `demo`, wrong for a server with real accounts: the cookie exposure above, and it ties Kin's release to the hub's SQLite store. Until a `kith` image exists (I8), the embedded hub on the separate hostname is the fallback, and the deployment is labelled preview |

Why `kin` is the only public listener: SMTP needs the same certificate as HTTPS, each hosted mail domain needs
a certificate for `mta-sts.<domain>`, and a separate proxy (Caddy, Traefik) would hold the certificates where
the SMTP listener cannot use them without a shared-volume arrangement. One ACME client, one certificate
store, one process that knows every hosted domain. The alternative, Caddy in front, wins only when the
operator already runs a proxy; section 7 covers that case.

**Decision: container networking on the VM.**

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| `kin` uses the host's network (`network_mode: host`), runs as uid 65532 with every capability dropped, and binds low ports because cloud-init sets `net.ipv4.ip_unprivileged_port_start=25` on the host. `postgres` and a separate hub sit on a bridge network and are published on `127.0.0.1` only | A bridge network for everything, ports published with `-p`. Since Docker 20.10 a container may bind low ports with no capability ("default sysctls to allow ping sockets and privileged ports with no capabilities") and `ip6tables` is "enabled by-default" **[W]** | A mail server decides SPF results, rate limits and bans from the client address. Bridge mode keeps that address only while IPv6 is configured end to end; otherwise Docker's userland proxy answers and every IPv6 client appears as the bridge gateway **[M]**. `kith.md:730` records the same effect on the hub's per-address limits **[R]**. Mox's README: "It is important to run with docker host networking, so mox can use the public IPs and has correct remote IP information for incoming connections" **[W]**. One wrong default should not silently disable abuse controls. Host mode also means the metadata hop limit on AWS can stay at 1 |

The trial Compose file in `conventions.md` (bridge network, loopback HTTP) is a different file for a different
purpose and stays as it is.

Public ports:

| Port | Purpose | Default |
|---|---|---|
| 25 | Mail from other servers | open |
| 465 | Submission with implicit TLS (RFC 8314) | open |
| 443 | JMAP, the web client, the proxied Kith hub, MTA-STS policy, autoconfig, ACME TLS-ALPN-01 | open |
| 80 | ACME HTTP-01 and a redirect | open |
| 587 | Submission with STARTTLS | closed; `enable_submission_587` |
| 993 | IMAP over TLS, if Kin ships IMAP | closed; `enable_imap` |
| 22 | SSH | closed; `ssh_allowed_cidrs` |

### 4.2 (a) `single`: one small VM, everything on it

```
                 Internet
                    |
       provider firewall: 25 465 443 80 in
                    |
  +-----------------+------------------------------+
  | VM: Ubuntu LTS, Docker, unattended upgrades    |
  |  kin  --127.0.0.1:7777-->  kith hub (volume)   |
  |   |   --127.0.0.1:5432-->  postgres (volume)   |
  |   +--> data volume: certs, keys, (blobs)       |
  +---+--------------------------+-----------------+
      | HTTPS                    | 2525 / 587 / HTTPS API
      v                          v
  bucket: blobs            outbound relay (or egress node)
  bucket: encrypted backups
```

Monthly cost, default size (2 GiB) and the smallest that can work (1 GiB):

| Item | DigitalOcean | AWS | Azure |
|---|---|---|---|
| VM, default | `s-1vcpu-2gb` $12.00 | `t4g.small` $12.26 | `Standard_B1ms` $15.11 |
| VM, smallest | `s-1vcpu-1gb` $6.00 | `t4g.micro` $6.13 | `Standard_B2pts_v2` $6.13 |
| Disk | 50 GiB included; a 10 GiB Volume for state $1.00 | 30 GB gp3 $2.40 | 32 GiB Standard SSD $2.40 |
| Public IPv4 | included | $3.65 | $3.65 |
| Buckets (20 GB blobs, backups) | Spaces $5.00 | S3 $0.46 | Blob $0.42 |
| DNS zone | $0 | $0.50 | $0.50 |
| Secrets, firewall, session access | $0 | $0 | $0.03 |
| Alerts | $0 | 3 alarms $0.30 | $0 **[M]** |
| Outbound mail, 5,000 messages | a relay: $0 (Mailgun or Mailjet free tier) to $15 | SES $0.50 | ACS $1.28, or SES $0.50 |
| **Total, default** | **$18.00** plus relay | **$20.07** | **$23.39** |
| **Total, smallest** | **$12.00** plus relay | **$13.94** | **$14.41** |

All figures **[W]** except where marked; the arithmetic is mine. Lightsail would be $13.46 for the 2 GB case
($12 bundle with address, disk and transfer, plus S3, Route 53 and SES).

**Decision: AWS compute for the single layout.**

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| EC2 `t4g.small` with an Elastic IP | Lightsail 2 GB bundle, $6.60 a month cheaper | No instance role, so S3 and SES need stored access keys; no Session Manager, so SSH must be reachable; reverse DNS only through a support form **[W]**; no way to grow into RDS in a private subnet without VPC peering **[M]**. "As cheap as possible while still secure" is decided by the second half |

Security review of (a):

| Area | State |
|---|---|
| Exposure | Four TCP ports. Postgres and the hub are published on loopback only, and the provider firewall would stop them even if they were not |
| Admin access | No inbound SSH. AWS: Session Manager. Azure: `az vm run-command` and the serial console. DigitalOcean: SSH only from `ssh_allowed_cidrs`, empty by default, because its console is SSH from DigitalOcean's side **[W]** |
| Patching | `unattended-upgrades` with automatic reboot in a set window; Docker from the distribution so the same mechanism patches it; Kin updates itself to signed patch releases (5.12) |
| Secrets | Generated on the VM at first boot: database password, DKIM keys, ACME account key, hub keys. Never in Terraform |
| At rest | Provider disk encryption on AWS (set explicitly) and Azure (default). On DigitalOcean state lives on a Volume, which is LUKS-encrypted by the provider **[W]** |
| Backups | Nightly, encrypted on the VM to a public key whose private half is not on the VM, to a second bucket |
| Single points of failure | The VM, its disk, its zone. A failed VM means mail is deferred by senders (they retry for days) and users are offline until it is back. Recovery is "new VM, restore", under an hour if rehearsed |
| What it does not have | A second copy of the database between backups (recovery point up to 24 hours unless WAL archiving is turned on); protection from a provider-level account compromise; protection of new mail from an attacker who holds the VM (section 6.3) |

### 4.3 (b) `managed`: the same VM, managed Postgres, blobs in the bucket

The VM keeps `kin` and `kith`. Postgres moves to the provider's service on the private network. The VM's own
state shrinks to the hub's directory, the ACME store and the DKIM keys.

| Item | DigitalOcean | AWS | Azure |
|---|---|---|---|
| VM | $12.00 | $12.26 | $15.11 |
| Disk | Volume 10 GiB $1.00 | 20 GB gp3 $1.60 | 32 GiB $2.40 |
| Public IPv4 | included | $3.65 | $3.65 |
| Postgres | 1 GiB single node $15.15 | `db.t4g.micro` Single-AZ $11.68 + 20 GB $2.30 | Flexible `B1ms` $12.41 + 32 GiB $3.68 |
| Buckets | $5.00 | $0.46 | $0.42 |
| DNS, secrets, alerts | $0 | $0.80 | $0.53 |
| Outbound mail | relay | $0.50 | $1.28 |
| **Total** | **$33.15** plus relay | **$33.25** | **$39.48** |

What the extra $13 to $16 buys: provider-run backups with point-in-time recovery (7 days on DigitalOcean
**[W]**), minor-version patching, storage that grows without a resize, and a database that survives the VM.
What it costs: the database password exists outside the VM (5.5), and on DigitalOcean and Azure the service
has no superuser, so any extension Kin needs must be on the provider's list **[W]**.

Network: DigitalOcean, a VPC and a database firewall rule of type `droplet` or `tag` **[W]**. AWS, RDS in
private subnets with a security group that admits only the instance's group; RDS needs no route out, so no
NAT gateway. Azure, Flexible Server with virtual-network integration and a private DNS zone **[M]**.

### 4.4 (c) `ha`: two or more instances behind a TCP load balancer

```
              +---------- TCP load balancer (25, 465, 443, 80) ----------+
              |                                                           |
        VM 1: kin (all roles)                                 VM 2: kin (all roles)
              |                                                           |
              +------------- managed Postgres, primary + standby ---------+
              +------------- bucket: blobs; bucket: backups --------------+
                         kith hub: one instance (risk K1)
```

| Item | DigitalOcean | AWS | Azure |
|---|---|---|---|
| Two VMs | $24.00 | $24.53 | $30.22 |
| Disks | included | 2 x 20 GB $3.20 | 2 x 32 GiB $4.80 |
| VM public IPv4 (for egress and admin) | included | 2 x $3.65 | $0 (outbound rule on the balancer) |
| Load balancer | regional, 1 node, $12.00 | Network Load Balancer $16.43 + 2 zone addresses $7.30 + capacity units about $1 | Standard $18.25 + address $3.65 |
| Postgres with a standby | Advanced Edition 2 x $130 + 2 x 50 GiB $11.50 = $271.50 (new clusters after 30 November 2026) | `db.t4g.micro` Multi-AZ $23.36 + 20 GB $4.60 | 2 x `D2ads_v5` $259.88 + storage $7.36 |
| Buckets, DNS, alerts, mail | $5.00 + relay | $1.96 | $2.33 |
| **Total** | **about $312** | **about $90** | **about $326** |
| Same, with a single-node database | $56.15 | $75.70 | $75.34 |

AWS is the only target where a real standby is affordable for a small organisation. On DigitalOcean and Azure
the honest offer is the last row: two application instances for rolling upgrades and VM failure, a
single-node managed database that the provider restarts or replaces, and point-in-time recovery. Call that
`ha` only on AWS; on the other two name it `multi` and say what it does not cover.

A cheaper trick for mail alone: two MX records of equal preference pointing at two instances need no load
balancer, because SMTP senders fail over by themselves. HTTPS still needs the balancer or DNS failover, so it
only helps a mail-only deployment.

What must be true of the application before this layout works (these become requirements, section 10):

| # | Property | Why |
|---|---|---|
| S1 | No state on local disk. Blobs in the bucket; everything else in Postgres | Any instance can serve any request and be replaced |
| S2 | ACME account, orders, challenge tokens and certificates in Postgres or the bucket, with one instance holding a lock while it orders | An HTTP-01 or TLS-ALPN-01 validation can land on either instance |
| S3 | The outbound queue is a table with row leases (`FOR UPDATE SKIP LOCKED`), not an in-memory or on-disk spool | Two instances must not both deliver a message, and a dead instance's messages must be picked up |
| S4 | Scheduled work (retries, renewals, reminders, cleanup) runs under a Postgres advisory lock or a leased job row | One runner at a time |
| S5 | Push fan-out crosses instances. Default: Postgres `LISTEN/NOTIFY`. Adapters: AMQP, SNS/SQS (R18) | A change handled by instance 1 must wake an EventSource or WebSocket held by instance 2. No extra service in the default |
| S6 | Rate limits and bans in Postgres or shared through the same backplane | Otherwise an attacker gets N times the budget |
| S7 | The real client address survives the balancer: PROXY protocol v2 on every listener, off by default, on per listener, accepted only from configured source ranges | DigitalOcean's HTTP-type regional balancer uses PROXY protocol; its network type and the AWS and Azure balancers can pass the address natively **[W]** **[M]**. SPF checks, rate limits and logs all need it |
| S8 | Migrations take a lock and are compatible with the previous release (5.12) | Rolling upgrade: for a while both versions run |
| S9 | Graceful shutdown: stop accepting, finish in-flight SMTP transactions and requests, exit on SIGTERM within a bounded time | The balancer drains, then the instance goes |
| S10 | `/readyz` reflects the ability to serve (database reachable, migrations done, certificate present); the balancer checks it on the HTTP port | A TCP-only check on 25 would send mail to an instance that cannot store it |
| S11 | Tokens are verifiable without instance memory (Kith's RFC 9068 access tokens are), and revocation state is in the database | No sticky sessions |
| S12 | The hub is reachable from every instance and is itself replicated, or its outage only blocks new sign-ins | Today it is one process with SQLite (K1) |

### 4.5 (d) Scale to zero and serverless

R20 and R21 ask for this; the facts are less kind than the idea. The design of the hosting modes belongs to
`hosting.md`, which was not available when this was written; this section keeps only what the Terraform default
depends on, and defers to that report where they differ.

**What can accept SMTP and also stop when idle:**

| Option | How it works | Monthly floor | Problems |
|---|---|---|---|
| Fly.io Machine | The Fly proxy holds the address, accepts the TCP connection on 25 and starts the Machine; "about 2 seconds or more", or "a few hundred milliseconds" from suspend **[W]** | Dedicated IPv4 $2, volume $0.15 per GB, stopped Machine $0.15 per GB of root filesystem; running time at $6.70 a month for 1 GB if it never stopped **[W]** | No PTR, so outbound must relay **[W]**. Postgres must also sleep or be external ($38 for the managed Basic plan **[W]**). Not one of the three targets |
| Azure Container Apps | TCP ingress on 25 in a virtual-network environment, TCP scale rule, minimum zero replicas **[W]** | Free grant covers light use **[W]**; Postgres `B1ms` $12.41 runs all month; the environment's own load balancer and address may be billed **[M]** | Outbound 25 unsupported **[W]**. Behaviour of a mail connection that arrives at zero replicas unverified. The database dominates the bill, so it is not cheaper than layout (a) |
| The VM itself | systemd socket activation: systemd owns ports 25 and 443 and starts the containers on first connection | Nothing saved: the VM is billed while idle | Useful for a different reason: no privileged bind, and a restart loses no connection (requirement A9) |

**What cannot accept SMTP but can run the HTTP side on demand (AWS):**

Inbound mail arrives through SES receiving (the domain's MX points at SES), which writes the raw message to
S3 and invokes a function; outbound goes through the SES API. JMAP, GraphQL and the web client run in Lambda
behind an HTTPS endpoint. Postgres is Aurora Serverless v2 paused at zero capacity **[M]** or an external
serverless Postgres.

| Fact | Value | Source |
|---|---|---|
| Lambda timeout | 1,800 s; 5,400 s for asynchronous invocations on Managed Instances | **[W]** |
| Streamed response size | 200 MB | **[W]** |
| An EventSource held open for 8 hours a day, 128 MB, ARM | $1.47 per user a month | **[W]** arithmetic |
| The same connection as an API Gateway WebSocket | $0.0036 per user a month ($0.25 per million connection-minutes), plus $1 per million messages | **[W]** |
| Lambda Web Functions | memory $0.0000036667 per GB-second for the life of the environment, 64 concurrent requests per environment by default, request timeout at most 900 s, Node.js and Python | **[W]**; the runtime page lists `nodejs24.x`, `nodejs26.x` and `python3.15` (preview) only, and endpoints take "HTTPS traffic only, on port 443" **[R]** (`scratch-hosting/txt/doc-web-functions-runtimes.txt`) |
| Rust on Lambda | Lambda Managed Instances document Rust support, default 8 concurrent requests per vCPU, minimum Rust 1.84.0 | **[R]** (`scratch-hosting/txt/doc-lambda-managed-instances-rust.txt`, a copy of the AWS page) |
| SES inbound | $0.10 per 1,000 messages plus $0.09 per 1,000 chunks of 256 KB | **[W]** |
| Aurora Serverless v2 | $0.12 per ACU-hour; 0.5 ACU all month is $43.80 | **[W]** |

Reading: the longer Lambda timeout makes Server-Sent Events possible on Lambda (JMAP's EventSource is built
for reconnection, with `closeafter` and `ping` parameters, RFC 8620 section 7.3 **[M]**), but holding a
connection in a classic function is roughly 400 times the price of holding it in API Gateway's WebSocket
service. A serverless mode should push over WebSocket (RFC 8887) through the gateway and keep EventSource for
the single-box and cluster modes. And SES then reads all inbound mail as well as outbound, which matters for
R14.

**Decision: scale to zero.**

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| Do not build a serverless layout for the first release. Build the application so one is possible (requirements S1 to S5 and A8): handlers that take a message or a request from any source, jobs that run from a tick, a pluggable backplane. Document the Fly.io recipe as experimental once the image exists | A Lambda mode from the start | The cheapest always-on layout is $12 to $20 a month. The serverless building blocks have their own floors (a static address, a database that cannot sleep or takes seconds to wake, a gateway), the inbound path changes from SMTP to an event, and a second code path triples the test matrix before the first one works. The saving is at most $10 a month per deployment |

Hosting modes, as one binary with roles **[A]**: `kin serve --roles smtp-in,submission,http,jobs,egress`
(default: all but `egress`). Single box runs all roles in one process. Cluster runs the same image N times.
An egress node runs `--roles egress`. A later serverless mode wraps the same `http`, `ingest` and `jobs`
entry points in platform adapters.

### 4.6 The default, and moving between layouts

**Decision: what `tofu apply` creates when nothing is said.**

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| Layout (a), `tier = "single"`, 2 GiB VM, blobs in the provider's bucket, encrypted backups to a second bucket, outbound through a relay | Layout (b) as the default | Twice the price for a first try, and a credential that must cross from Terraform to the VM. Layout (a) with blobs already in the bucket is one database move away from (b) |
| Blobs in the bucket even in (a) | Blobs on the VM's disk | The disk fills and must be resized with downtime (about a minute per GB on DigitalOcean **[W]**); backups must copy every blob; moving to (b) or (c) later means a bulk copy. A bucket costs cents on AWS and Azure, and on DigitalOcean the $5 Spaces subscription is already needed for backups |

Upgrade path, none of it losing data:

| Move | Steps | Downtime |
|---|---|---|
| Grow the VM | Change `size`, apply. DigitalOcean resizes in place and keeps the address; AWS stops and starts the instance under the same Elastic IP; Azure deallocates and resizes **[W]** **[M]** | Minutes. Senders retry |
| Disk blobs to bucket (if the operator chose disk) | `kin storage migrate --to <bucket>`: copy while serving, read from both, switch writes, verify counts and hashes, drop the old | None |
| (a) to (b) | Set `tier = "managed"`, apply: creates the database and grants. Then `kinctl db-move`: stop accepting (SMTP answers `451 4.3.2`, HTTP answers 503 with `Retry-After`), `pg_dump` piped to `pg_restore` into the new server, verify row counts, switch `KIN_DATABASE_URL_FILE`, start, keep the old volume for a week | Minutes for a database of a few GB. No mail is lost: a 4xx makes the sender queue it |
| (b) to (c) | Lower DNS TTLs a day ahead. Set `tier = "ha"`, apply: second instance, balancer, standby. Move A and AAAA from the instance to the balancer. On AWS, turning Multi-AZ on is an in-place change; on Azure the server must first move to General Purpose | Seconds for the DNS change; a restart on Azure |
| Between providers | `kin backup create` on the old, `tofu apply` on the new, `kin restore`, switch DNS. Blobs: `kin storage migrate` between buckets beforehand | Minutes |

Every stateful resource (volume, bucket, database, address) carries `prevent_destroy`, and the module never
puts state on the VM's boot disk, so `tofu destroy` of the compute or a mistaken replacement cannot delete
mail.

### 4.7 What the later requirements (R15 to R21) mean for the deployment

| Requirement | Effect on the cloud layout | Source |
|---|---|---|
| R15 app manifests | Installable web apps need HTTPS and a stable origin; one manifest per app under `mail.<domain>`, scoped by path. Nothing to deploy beyond the hostnames of 5.9; the user-content origin must never fall inside a manifest's scope | **[A]** |
| R16 offline sync | Merging happens on the client (`requirements.md`) **[R]**. The server keeps tombstones at least 30 days so an offline client can resync without a full reload (`jmap.md` D11) **[R]**; database sizing and backups include that change log | |
| R17 version history | Kin's history is its own content-addressed objects in the blob bucket, never bucket versioning. Bucket versioning in 5.10 exists for recovery only and expires noncurrent versions after 30 days | **[A]** |
| R18 message-bus fan-out | Postgres `LISTEN/NOTIFY` as a hint in every tier, so no tier adds a service (S5; `scratch-storage/part1.md` decision 14) **[R]**; whatever the transport, it carries ids and state strings only, never content or keys (`e2ee.md` D25) **[R]**. AMQP and SNS/SQS adapters are for operators who already run them; the modules expose `backplane = "postgres"` and, on AWS in the `ha` tier, `"sqs"` | |
| R19 GraphQL | Same 443 listener, same per-token limits (6.1); nothing to deploy | **[A]** |
| R20 server-sent events | Keepalive at most every 30 seconds so every balancer and proxy idle timeout holds (A17); a CDN in front adds its own limit (Cloudflare's request timeout is a fixed 100 seconds, 6.1) **[W]** | |
| R21 hosting modes | `tier = "single"` is the single-box mode, `ha` and `multi` the cluster mode, both the same image with the roles of 4.5; a serverless mode is `hosting.md`'s | |

## 5. Terraform design

### 5.1 Tool and licence

| Fact | Source |
|---|---|
| Terraform is under the Business Source License 1.1. Licensor "International Business Machines Corporation (IBM)"; licensed work "Terraform Version 1.6.0 or later"; production use allowed unless it is "offering the Licensed Work to third parties on a hosted or embedded basis" to compete with IBM's paid versions; each version changes to MPL 2.0 four years after publication | **[W]** `hashicorp/terraform` `LICENSE` |
| Latest Terraform: v1.17.2 (2026-11-11). 1.17.0 added variables in provider requirements and made "Terraform Policy" generally available | **[W]** |
| OpenTofu is MPL 2.0, "a Series of LF Projects, LLC". Latest v1.13.9 (2026-11-05); the 1.13 series "is supported until August 1 2027" | **[W]** |
| The providers are MPL 2.0: `hashicorp/aws`, `hashicorp/azurerm`, `digitalocean/digitalocean` | **[W]** each `LICENSE` |
| Ephemeral resources and write-only attributes: Terraform 1.10 and 1.11; OpenTofu "from v1.11 onwards" | **[W]** |
| S3 backend locking without DynamoDB, `use_lockfile = true`: both. Terraform calls DynamoDB locking deprecated; OpenTofu says it has "no plans to deprecate either" | **[W]** |
| State and plan encryption at rest, with key providers PBKDF2, AWS KMS, GCP KMS, Azure Vault, OpenBao and external: OpenTofu only | **[W]** |

**Decision: which tool.**

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| Write the modules for the language both tools share, `required_version = ">= 1.11"`, and run CI against both OpenTofu 1.13 and Terraform 1.17. Write the documentation with `tofu` first | Terraform only, since the owner said "terraform" | An Apache-2.0 project that tells users to install a source-available tool invites a licence question it does not need, and OpenTofu's state encryption is the best answer to "secrets in state" (5.5). Supporting both costs one CI matrix axis. The BUSL does not restrict a user deploying their own Kin; it would only matter if a hosted Kin service embedded Terraform, which OpenTofu avoids entirely |

Avoid in module code: Terraform-only features (Stacks, `terraform query` and list resources, actions, policy)
and OpenTofu-only ones (provider `for_each`, `.tofu` overrides). State encryption is root-module
configuration, so the examples can carry it in a file only OpenTofu reads.

### 5.2 Provider versions (2026-11-22)

| Provider | Version | Published | Note |
|---|---|---|---|
| `digitalocean/digitalocean` | 2.109.0 | 2026-11-20 | **[W]** Needs two credentials: an API token (`DIGITALOCEAN_TOKEN`) and a Spaces key (`SPACES_ACCESS_KEY_ID`, `SPACES_SECRET_ACCESS_KEY`) to manage buckets **[W]** |
| `hashicorp/aws` | 6.73.0 | 2026-11-11 | **[W]** |
| `hashicorp/azurerm` | 5.14.0 | 2026-11-13 | **[W]** A 5.x major: examples written for 3.x or 4.x need checking |
| `hashicorp/random` | 3.9.1 | 2026-09-11 | **[W]** has `ephemeral "random_password"` |
| `hashicorp/cloudinit` | 2.4.1 | 2026-09-11 | **[W]** |
| `hashicorp/http` | 3.6.3 | 2026-10-21 | **[W]** for reading the instance's published DNS data (5.9) |
| `hashicorp/tls`, `hashicorp/time`, `hashicorp/local` | 4.4.2, 0.14.2, 2.9.1 | | **[W]** `tls` is not used for anything that must stay private |
| `Azure/azapi` | 2.14.0 | 2026-11-17 | **[W]** only if `azurerm` lacks something |
| `hetznercloud/hcloud` | 1.70.2 | 2026-10-26 | **[W]** for the later egress-node module |

Pin with `~>` on the minor (`~> 6.73`), commit `.terraform.lock.hcl` in the examples, and let Dependabot or
Renovate raise them.

Tooling versions today **[W]**: tflint v0.66.0, Trivy v0.76.2, Checkov 3.4.6, Terratest v2.0.0 (module-scoped
tags, 2026-09-23), Packer v1.16.2, SOPS v3.13.3, age v1.3.2 (v1.3.0 added post-quantum recipients).

### 5.3 Repository layout

```
deploy/
  compose/
    compose.yaml              production single-node stack; what `kin host install` writes
    README.md                 "plain Compose on any VPS"
  terraform/
    modules/
      digitalocean/           main.tf network.tf firewall.tf compute.tf storage.tf database.tf
      aws/                    dns.tf monitoring.tf variables.tf outputs.tf versions.tf
      azure/
      shared/
        cloud-init/           one template, used by all three (5.6)
        dns-records/          no provider: turns (domain, host, addresses, keys, mode) into a record list
        sizes/                the size table: micro, small, medium, large per provider
    examples/
      digitalocean-single/    main.tf of about 15 lines, terraform.tfvars.example
      aws-single/  azure-single/  aws-managed/  aws-ha/  ...
      state-s3/  state-azurerm/  state-spaces/     backend snippets
    tests/                    *.tftest.hcl, mock providers (5.13)
  packer/                     later, for marketplace images
  helm/                       later
```

Three modules with one interface (section 9.2), not one module with a `provider` switch: a module cannot
choose its providers at run time, and a user of one cloud should not have to configure credentials for three.
`shared/dns-records` is what keeps the three honest: the same inputs give the same records, and the same list
feeds the provider's DNS resources and the "paste these elsewhere" output.

Registry publication needs one repository per module named `terraform-<provider>-<name>` **[M]**. Start with
Git sources (`source = "github.com/CarterCole/kin//deploy/terraform/modules/aws?ref=v0.1.0"`), and mirror to
registry-named repositories when there is demand. Tag the modules with the application version: module
`v0.3.1` pins the image digest of Kin 0.3.1.

### 5.4 State, for small users

| Situation | Advice |
|---|---|
| One person, one deployment | Local state is acceptable. It must be backed up and treated as a secret. With OpenTofu, turn on state encryption with a passphrase (`key_provider "pbkdf2"`), after which the file is ciphertext and can sit in a private Git repository or a synced folder. Losing the state does not lose mail, only the ability to manage the resources without importing them |
| AWS | `backend "s3"` with `use_lockfile = true`, bucket versioning, default encryption, public access blocked. No DynamoDB table **[W]** |
| Azure | `backend "azurerm"` in a storage account with Entra authentication; blob leases give locking **[M]** |
| DigitalOcean | `backend "s3"` pointed at Spaces with the documented `skip_*` flags and `region = "us-east-1"`; needs Terraform 1.6.3 or later **[W]**. The DigitalOcean page says nothing about locking; assume none and do not run two applies at once |
| A team | Any of the above plus CI as the only thing that applies |

The bucket for state must exist before the first `init`, so each `examples/state-*` directory is a tiny
separate root that creates it with local state.

### 5.5 Secrets

Principle: **a secret the VM can make for itself is made on the VM.** Terraform never sees it.

| Secret | Where it is created | How the VM gets it | In state? |
|---|---|---|---|
| Postgres password, layout (a) | On the VM, by a one-shot container that writes files into a `secrets` volume (`conventions.md` D11 **[R]**) | Already there | No |
| DKIM private keys, ACME account key, TLS keys | By `kin` at first start | Already there | No |
| Kith hub keys | By the hub at first start (`lib.rs:405-423`) **[R]** | Already there | No |
| Backup encryption | The operator makes an age key pair on their own machine and gives Terraform the public half (`backup_age_recipients`) | In `kin.env`; it is public | Public key only |
| First-admin setup token | `random_password` in Terraform; the VM receives only its SHA-256 | User data carries the hash; the operator reads the token from `tofu output -raw setup_url` | Yes, sensitive. Single use, expires 72 hours after first boot, useless afterwards |
| Relay credential | The operator types it into the setup wizard | Stored by Kin | No |
| Bucket access, AWS | None: instance role, scoped policy (5.10) | IMDSv2 | No |
| Bucket access, Azure | None: user-assigned managed identity with a role on the container | IMDS | No. `azurerm_storage_account` still exports account keys into state **[M]**; set `shared_access_key_enabled = false` so they are inert |
| Bucket access, DigitalOcean | `digitalocean_spaces_key` with a per-bucket grant | User data (default), or pasted into the wizard (`deliver_secrets = "manual"`) | **Yes. Unavoidable**: `secret_key` is an exported attribute **[W]** |
| Managed database password, AWS | RDS: `manage_master_user_password = true`, which keeps it in Secrets Manager ($0.40 a month); or `password_wo` from an ephemeral `random_password` **[W]** | The instance role reads the secret | No |
| Managed database password, Azure | `administrator_password_wo` from an ephemeral `random_password`, copied to Key Vault with `value_wo` **[W]** | Managed identity reads Key Vault | No |
| Managed database password, DigitalOcean | Generated by DigitalOcean, exported by `digitalocean_database_cluster` | User data, or wizard | **Yes. Unavoidable**: no write-only attribute exists in the provider documentation today **[W]** |

So on AWS and Azure the state can be free of live secrets. On DigitalOcean it cannot, and the same values sit
in the Droplet's metadata service for the life of the Droplet, because "you cannot modify user data after a
Droplet is created" **[W]**. Mitigations there: OpenTofu state encryption; an `iptables` rule in the
`DOCKER-USER` chain that stops containers reaching `169.254.169.254`; `deliver_secrets = "manual"` for
operators who prefer one paste to that exposure; and rotation through the wizard, not through user data.

**Decision: how secrets reach the VM.**

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| Platform identity where it exists (AWS, Azure); user data on DigitalOcean; nothing else | SOPS with age: encrypt a secrets file to a key, commit it, decrypt on the VM | The VM needs the age private key to decrypt, which is the same delivery problem moved one step. SOPS earns its place when a team keeps secrets in Git, not for a single generated VM. Keep it as documentation for operators who already use it (`carlpett/sops` 1.4.1 **[W]**) |
| | The provider's secret store on all three | AWS and Azure: yes, that is what the identity reads. DigitalOcean's Secrets Manager is a two-week-old preview with no Droplet identity and no Terraform resource I could find **[W]** |

### 5.6 Cloud-init

One template for all providers, under 16 KB so it fits AWS's user-data limit **[M]**. It contains no secret
except, on DigitalOcean, the two noted above. It does five things:

```yaml
#cloud-config
package_update: true
package_upgrade: true
packages: [docker.io, docker-compose-v2, unattended-upgrades, chrony]
write_files:
  - path: /etc/kin/kin.env                     # settings, not secrets
    permissions: "0640"
    content: |
      KIN_DOMAIN=${domain}
      KIN_HOSTNAME=${fqdn}
      KIN_ADMIN_EMAIL=${admin_email}
      KIN_IMAGE=${kin_image}                   # ghcr.io/cartercole/kin@sha256:...
      KIN_OBJECT_STORE_URL=${object_store_url} # s3://bucket, az://account/container, file:///var/lib/kin/objects
      KIN_BACKUP_URL=${backup_url}
      KIN_BACKUP_RECIPIENTS=${age_recipients}
      KIN_OUTBOUND_MODE=${outbound_mode}
      KIN_SETUP_TOKEN_SHA256=${setup_token_sha256}
  - path: /etc/apt/apt.conf.d/52kin-upgrades
    content: |
      Unattended-Upgrade::Automatic-Reboot "true";
      Unattended-Upgrade::Automatic-Reboot-Time "${reboot_time}";
  - path: /etc/ssh/sshd_config.d/10-kin.conf
    content: |
      PasswordAuthentication no
      KbdInteractiveAuthentication no
      PermitRootLogin no
  - path: /etc/docker/daemon.json
    content: |
      {"live-restore": true, "no-new-privileges": true, "icc": false, "log-driver": "journald"}
  - path: /etc/sysctl.d/60-kin.conf
    content: |
      net.ipv4.ip_unprivileged_port_start=25
runcmd:
  - [sysctl, --system]
  - [/usr/local/sbin/kin-mount-data, "${data_device}", /var/lib/kin]   # written above in the real template
  - [docker, run, --rm, -v, /etc/kin:/etc/kin, -v, /etc/systemd/system:/host/systemd,
     -v, /usr/local/sbin:/host/sbin, "${kin_image}", host, install]
  - [systemctl, daemon-reload]
  - [systemctl, enable, --now, kin.service, kin-backup.timer, kin-update.timer]
```

The step that matters is `kin host install`: the image writes its own `compose.yaml`, systemd units and a
small `kinctl` wrapper onto the host. The operational files then always match the image version, the user
data stays small, and a person on any VPS runs the same one command. This is a requirement on the image (I5).

Base image: Ubuntu LTS. 24.04 everywhere; 26.04 has been on DigitalOcean since 1 July 2026 as
`ubuntu-26-04-x64` **[W]** and is the better default once checked on AWS and Azure **[A]**. Docker from the
distribution's packages so `unattended-upgrades` patches it with the rest. The alternative, Docker's own apt
repository, gives a newer engine and needs an extra origin in the unattended-upgrades configuration; nothing
Kin needs is newer than what the distribution ships.

Docker and host firewalls: "Docker and ufw use firewall rules in ways that make them incompatible"; published
ports bypass ufw **[W]**. The module does not configure ufw. The provider's firewall is the firewall.

### 5.7 Published container or baked VM image

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| Stock distribution image, cloud-init, image pulled by digest at first boot | A Packer image with Docker and the Kin image already inside | Faster first boot (one minute against three to five) and no dependency on a registry at boot, but it is an image pipeline per provider and per region, the image is stale the day after it is built, and it still has to update on boot. Build it once it has a second purpose: a DigitalOcean Marketplace 1-Click needs a Packer-built image (section 7) |

### 5.8 Firewall rules

Inbound, all three (DigitalOcean `digitalocean_firewall` applied by tag, AWS security group, Azure network
security group), IPv4 and IPv6:

| Port | Source |
|---|---|
| 25, 465, 443, 80 TCP | any |
| 587, 993 TCP | any, only when enabled |
| 22 TCP | `ssh_allowed_cidrs` only; no rule when the list is empty |
| ICMP echo, and ICMPv6 as needed for path MTU | any |

Outbound: all, by default. `restrict_egress = true` narrows it to 443, 53, 123 and the relay or egress port,
plus 25 in direct mode. A DigitalOcean firewall holds 50 rules and keeps no logs **[W]**, so a ban list cannot
live there; bans are the application's job (6.1).

AWS extras: `metadata_options { http_tokens = "required", http_put_response_hop_limit = 1,
instance_metadata_tags = "enabled" }` **[W]** for the argument names. A hop limit of 1 lets `kin`, on the host
network, reach the instance role and keeps the bridged containers away from it **[M]**.
`credit_specification { cpu_credits = "standard" }` so a busy `t4g` cannot run up a surplus-credit bill;
unlimited is the default for T3 and later **[W]**.

### 5.9 DNS records

When the zone is hosted at the provider (`manage_dns = true`) the module creates these in the existing zone;
when it is not, the same list comes out as `dns_records` and `dns_zone_file` (5.14). The record set itself
belongs to `mail.md` section 6 and the DNS report; this is the deployment view. In a self-hosted deployment the
operator's domain is both the "provider" and the "customer" zone of `mail.md` 6.1 and 6.2, so the records sit
directly in one zone and need no CNAME delegation **[A]**. Owner: **T** = Terraform, **K** = Kin
(instance-derived value).

| Name | Type | Value | Owner | Note |
|---|---|---|---|---|
| `mail`, `id`, `u`, `mta-sts` | A, AAAA | the addresses, TTL 300 | T | AAAA is for inbound; outbound stays on IPv4 (finding 5). `id` and `u` are the hub's and the user-content origins (9.2) |
| `@` | MX | `10 mail.example.com.` | T | |
| `@` | TXT | `v=spf1 mx ~all` in direct mode; `v=spf1 mx include:<relay> ~all` with a relay; the egress node's address in place of the include for an egress node | T | `~all`, not `-all`, for the reason `mail.md` 6.1 gives from RFC 9989 section 7.1 **[R]**. With SES's custom MAIL FROM the return-path subdomain gets its own MX and SPF (`prepare_relay`, 2.5) |
| `kin-r1`, `kin-r2`, `kin-e1`, `kin-e2` under `_domainkey` | TXT | `v=DKIM1; k=rsa; p=...` and `v=DKIM1; k=ed25519; p=...` | K | Four slots, an RSA-2048 and an Ed25519 pair, rotated between them (`mail.md` D8) **[R]**. RSA values exceed 255 bytes and are split into strings; providers differ in who splits **[M]**, so `shared/dns-records` emits both forms |
| `_dmarc` | TXT | `v=DMARC1; p=<dmarc_policy>; rua=mailto:dmarc-reports@<domain>` | T | `none` first, then `quarantine` (`mail.md` 6.1, RFC 9989 section 7.4) **[R]** |
| `_mta-sts` | TXT | `v=STSv1; id=<n>` | K | The id changes when Kin's policy body changes, from `testing` to `enforce` (`mail.md` 6.2 note 3) **[R]** |
| `_smtp._tls` | TXT | `v=TLSRPTv1; rua=mailto:tls-reports@<domain>` | T | |
| `_jmap._tcp`, `_submissions._tcp`; `_submission._tcp` and `_imaps._tcp` when enabled | SRV | `0 1 443 mail.example.com.`, `0 1 465 ...` | T | RFC 8620 and RFC 6186 discovery **[M]** |
| `mail`, `id`, `u`, `mta-sts` | CAA | `0 issue "letsencrypt.org"` | T | On Kin's own names, not the apex: a CAA at `@` would also restrict every other certificate the domain's owner gets for other subdomains **[A]**. `accounturi` and `validationmethods` only where the host accepts parameters; DigitalOcean does not **[W]** |
| `_25._tcp.mail` | TLSA | `3 1 1 <hash>`, current and next | K | Only on a DNSSEC-signed zone (`dnssec = true`): Route 53 and Azure DNS can sign, DigitalOcean cannot **[W]** |
| PTR | | `mail.example.com.` | T | DigitalOcean: the Droplet name. AWS: `aws_eip_domain_name`. Azure: `reverse_fqdn`, set after the A record resolves **[W]** |

**Records that may already exist.** Moving a domain that already sends mail is the common case. A second
`v=spf1` TXT at the apex makes SPF fail with a permanent error, and a second `_dmarc` record makes DMARC
invalid (`mail.md` 6.3 checks for "Exactly one") **[R]**. Route 53 refuses to create a record set that already
exists unless told to overwrite **[M]**; DigitalOcean DNS adds a second TXT value beside the first **[M]**. The
module therefore never overwrites: before creating the apex MX, SPF and DMARC it reads the existing records
where the provider has a data source, and a `precondition` stops the plan with the exact edit to make by hand.
`manage_apex_records = false` keeps the module to the names it owns (`mail`, `id`, `u`, `mta-sts`, the DKIM
selectors, the SRV records) and lists the apex records under `owner = "you"` **[A]**.

**Instance-derived values.** DKIM public keys, TLSA hashes and the MTA-STS id do not exist until the VM has
started, and they must not be made in Terraform (the private halves would be in state). The first draft of
this section had the module read them over HTTPS in the same apply and said a failed read would leave the apply
successful. That is wrong: the `http` data source has a `retry` block (attempts, minimum and maximum delay;
retries on connection errors and on 5xx except 501) **[W]**, but a read that still fails is an error; and a
data source scoped inside a `check` block, whose failures are only warnings, cannot feed resources **[M]**. The
design is therefore **Terraform owns the names, Kin owns the values**:

| Where the zone is | Mechanism | Credential |
|---|---|---|
| Route 53 | Terraform creates the record sets with a placeholder value and `lifecycle { ignore_changes = [records] }`; Kin upserts the real values at first boot and at every rotation | An instance-role statement allowing `route53:ChangeResourceRecordSets` on that hosted zone only, with `ForAllValues:StringEquals` conditions on `route53:ChangeResourceRecordSetsNormalizedRecordNames` (the exact names), `route53:ChangeResourceRecordSetsRecordTypes` (`TXT`, `TLSA`) and `route53:ChangeResourceRecordSetsActions` (`UPSERT`) **[W]** |
| Azure DNS | The same placeholder record sets; `DNS Zone Contributor` assigned on each of those record sets, not on the zone: "Permissions are applied at the record set level" **[W]** | The VM's managed identity |
| DigitalOcean DNS | Token scopes are per resource type for the whole team (`domain:read`, `domain:update`, ...) **[W]**, too broad to hand the VM by default. With `publish_instance_records = true` a later apply reads `https://<fqdn>/.well-known/kin/dns.json` with the `http` data source (retries for about ten minutes) and sets the values; the first apply prints them as pending (5.14). An operator who accepts the scope can paste a token limited to `domain:read` and `domain:update` into the wizard instead | None by default |
| Elsewhere | Kin's setup page and `kin dns export --format zonefile\|json\|terraform`; an `examples/dns-cloudflare` root feeds the same list to the `cloudflare/cloudflare` provider (5.29.0, 2026-11-11) **[W]** | Whatever the operator uses |

With Kin holding the values, DKIM rotation (every six months, `mail.md` D8) and TLSA rollover (publish the next
hash, wait two TTLs, switch, `mail.md` 6.2 note 1) need no operator on AWS and Azure **[R]**. The price is split
ownership (risk K8): `tofu plan` never shows those values, and the module's tests must assert that the policy
and the role scopes name only these records. ACME DNS-01, needed only for wildcard certificates, would add
`_acme-challenge` TXT to the same lists; HTTP-01 and TLS-ALPN-01 need no DNS writes, so it stays out.

### 5.10 Least-privilege storage access

| | Blobs bucket | Backup bucket |
|---|---|---|
| AWS | Instance role: `s3:GetObject`, `PutObject`, `DeleteObject`, `AbortMultipartUpload` on the bucket's objects; `s3:ListBucket` on the bucket. Bucket: public access blocked, versioning on, TLS-only policy, lifecycle that expires old versions after 30 days and aborts stale uploads | Instance role: `s3:PutObject` only. No read, no delete, no list. Versioning on, optional Object Lock. Restore uses a separate role the operator assumes |
| Azure | Managed identity with `Storage Blob Data Contributor` on the one container. Account: shared keys off, public blob access off, TLS 1.2, network rule for the VM's subnet | A custom role with write and no delete; container soft delete and versioning |
| DigitalOcean | `digitalocean_spaces_key` with `grant { bucket = <blobs>, permission = "readwrite" }` **[W]** | A second key, `readwrite` on the backup bucket. There is no write-only grant (`read`, `readwrite`, `fullaccess` are the three) **[W]**, so a stolen VM can delete backups. Versioning plus `noncurrent_version_expiration` softens it **[W]**; a backup target at another provider removes it |

### 5.11 Backups and monitoring

Backups are the application's (`kin backup`, section 8), on a systemd timer written by `kin host install`.
Terraform's part is the bucket, its lifecycle, the credential and the schedule variable. Provider VM backups
(DigitalOcean 20 or 30 percent of the Droplet price; EBS and managed-disk snapshots at $0.05 per GB) are an
optional second layer, `provider_snapshots = false` by default: they are whole-disk images, cannot be
restored on another provider, and are not encrypted to a key the operator holds.

| | Created by the module | Cost |
|---|---|---|
| DigitalOcean | `monitoring = true` on the Droplet; `digitalocean_monitor_alert` for CPU, memory and disk; `digitalocean_uptime_check` on `https://<fqdn>/readyz` with alerts for down and certificate expiry | $0 (one free check) **[W]** |
| AWS | CloudWatch alarms: status check failed (with the EC2 recover action **[M]**), CPU credit balance low; an SNS topic with the admin address | $0.30 |
| Azure | Metric alerts on VM availability and CPU credits; an action group with the admin address | about $0.10 each **[M]** |
| All | Kin's own alerts, sent by mail and optionally to a webhook, and a heartbeat URL it calls after each good backup (O8) | $0 |

A check that runs inside the same provider cannot report that provider's outage. The documentation should
name an external one.

### 5.12 Upgrade and rollback

- Compose never references a tag. `KIN_IMAGE` is `ghcr.io/cartercole/kin@sha256:<digest>`; the module release
  carries the digest for its version; Postgres is pinned the same way.
- `kinctl upgrade --to <digest>`: pull; verify the cosign signature against the project's release workflow
  identity; run `kin migrate --check` from the new image; take a backup tagged `pre-upgrade`; `docker compose
  up -d`; wait for `/readyz`; on failure put the old digest back and alert.
- Terraform drives it without SSH and without replacing the VM: changing `kin_version` changes a tag on the
  VM (`kin-digest:sha256-...`), which the VM reads from its metadata service (DigitalOcean `tags/` **[W]**,
  AWS instance tags in IMDS **[W]**, Azure IMDS tags **[M]**); `kin-update.timer` notices within 15 minutes
  and runs the upgrade. A tag holds the digest comfortably within every provider's length limit **[M]**.
- `auto_update = "patch"` by default **[A]**: the VM follows signed patch releases of its current minor line
  on its own. `"off"` and `"minor"` are the other values.
- Rollback: set the previous version and apply, or `kinctl rollback`. This is only safe if migrations are
  forward-only **and** every release still works against the schema of the next one. Rule for the project:
  expand in release N, switch in N+1, contract in N+2; `kin migrate --check` refuses to start a binary older
  than the schema's recorded minimum. If a release must break that rule its notes say so and rollback means
  restoring the `pre-upgrade` backup.
- That rule needs one more thing from the application: the `sqlx` migrator refuses, by default, to start
  against a database that holds a migration the binary does not know (`ignore_missing: false`,
  `MigrateError::VersionMissing`) **[W]**, so an older digest would never come up after an upgrade. Kin sets
  `set_ignore_missing(true)` and relies on its own `schema_min_binary` marker instead (8.4, A15).
- The digest signal through provider tags assumes the metadata service shows a changed tag without a reboot;
  that is unchecked for DigitalOcean (11.4). The fallback is a small `desired-version.json` that Terraform
  writes to the blob bucket and `kin-update.timer` reads **[A]**.
- Postgres major versions (18 to 19) are a separate, explicit command, `kinctl pg-upgrade` (dump and restore
  into a new volume), never a digest bump.

### 5.13 Testing the modules

| Stage | Tool | Needs cloud credentials | What it proves |
|---|---|---|---|
| Format | `tofu fmt -check -recursive` | No | |
| Validate | `tofu init -backend=false && tofu validate` in every module and example; again with `terraform` | No (downloads providers) | Types, references, required arguments |
| Lint | `tflint --recursive` with the AWS and AzureRM rule sets | No | Invalid instance types, deprecated arguments, unused declarations |
| Policy scan | `trivy config deploy/terraform` | No | Open security groups, unencrypted volumes, public buckets, IMDSv1. Trivy also scans the image and the Compose file, so it is one tool for three jobs. Checkov is the alternative with the larger rule library; it loses on being a second runtime (Python) for the same findings at this size |
| Unit tests | `tofu test` and `terraform test` on `tests/*.tftest.hcl` with `mock_provider` blocks, `command = plan`. Mocking needs Terraform 1.7.0 or later and lets tests run "without creating infrastructure or requiring credentials"; `override_during = plan` makes mocked computed values known at plan time; shared mock data lives in `.tfmock.hcl` files. OpenTofu has `mock_provider`, `mock_resource`, `mock_data`, `override_resource` and `override_data` **[W]** | No | The interface: port 22 is absent by default; the port list; `http_tokens == "required"`; encryption flags; the rendered user data contains the token's hash and not the token; the DNS record list for a given input, record by record; the Route 53 policy and Azure role scopes name only the instance-derived records (5.9); `prevent_destroy` resources exist; the same assertions for all three modules (9.2) |
| Cloud-init | `cloud-init schema --config-file` on the rendered template | No | The file is valid cloud-config |
| First boot | Boot a stock Ubuntu cloud image under QEMU in CI with the rendered user data as a NoCloud seed, then run `kin doctor --local` inside | No (hosted runners expose KVM **[M]**) | Docker installs, the image pulls, the units start, `/readyz` goes green. This is the test that catches most real breakage |
| Stack | `docker compose up` with the built image; deliver a message with `swaks`; read it back over JMAP; ACME against a local Pebble server | No | The product works as a stack |
| Real apply | `tofu test` with `command = apply`, or Terratest v2, nightly per provider, short-lived credentials (GitHub OIDC to AWS and Azure; a scoped token for DigitalOcean), always followed by destroy and a sweeper | Yes | Quotas, API drift, real boot, real addresses. A run costs cents |

What no test can prove without a real account and a real domain: that port 25 is open in either direction,
that the PTR was accepted, that Let's Encrypt issues for the domain, and that large receivers accept the
mail. Those are the status page's job (O7).

### 5.14 The minimal variable set, and what `apply` prints

Four values are required; everything else has a default (the full interface is section 9.2). The example root
module is the whole user-facing surface:

```hcl
# examples/digitalocean-single/main.tf
terraform {
  required_version = ">= 1.11"
  required_providers {
    digitalocean = { source = "digitalocean/digitalocean", version = "~> 2.109" }
    http         = { source = "hashicorp/http", version = "~> 3.6" }
    random       = { source = "hashicorp/random", version = "~> 3.9" }
  }
}

# Credentials come from the environment: DIGITALOCEAN_TOKEN, SPACES_ACCESS_KEY_ID, SPACES_SECRET_ACCESS_KEY.
provider "digitalocean" {}

module "kin" {
  source      = "github.com/CarterCole/kin//deploy/terraform/modules/digitalocean?ref=v0.3.1"
  domain      = var.domain
  admin_email = var.admin_email
  region      = var.region
  size        = var.size
}

output "next_steps"    { value = module.kin.next_steps }
output "dns_records"   { value = module.kin.dns_records }
output "dns_zone_file" { value = module.kin.dns_zone_file }
output "setup_url" {
  value     = module.kin.setup_url
  sensitive = true
}
```

```hcl
# terraform.tfvars.example
domain      = "example.com"       # the mail domain; the server becomes mail.example.com
admin_email = "ops@example.net"   # alerts and ACME contact; must NOT be an address this server hosts
region      = "fra1"              # AWS: "eu-central-1"; Azure: "germanywestcentral"
size        = "small"             # micro | small | medium | large (9.2); small = 2 GiB
```

`admin_email` at the hosted domain is refused by a `precondition` (an alert about a dead server must not be
delivered to that server) **[A]**. A precondition on a `terraform_data` resource is used rather than a
cross-variable `validation` block so the same code runs on both tools **[A]**.

What `tofu apply` prints for DigitalOcean with the zone hosted elsewhere (`manage_dns = false`). Values are
illustrative **[A]**:

```text
Apply complete! Resources: 14 added, 0 changed, 0 destroyed.

Outputs:

dns_records = [ ...14 objects: name, type, ttl, value, owner ("terraform" | "instance" | "you"), status ... ]
next_steps = <<EOT
Kin 0.3.1 is starting on mail.example.com (203.0.113.10, 2001:db8:10::a). First boot takes 3 to 5 minutes.

1. Publish these records at your DNS host now (the same list is in `tofu output -raw dns_zone_file`):
     mail.example.com.             300  A     203.0.113.10
     mail.example.com.             300  AAAA  2001:db8:10::a
     id.example.com.               300  A     203.0.113.10        (sign-in: the Kith hub)
     u.example.com.                300  A     203.0.113.10        (sandboxed message and file views)
     mta-sts.example.com.          300  A     203.0.113.10
       ...and the same AAAA for id, u and mta-sts
     example.com.                 3600  MX    10 mail.example.com.
     _dmarc.example.com.          3600  TXT   "v=DMARC1; p=none; rua=mailto:dmarc-reports@example.com"
     _smtp._tls.example.com.      3600  TXT   "v=TLSRPTv1; rua=mailto:tls-reports@example.com"
     _jmap._tcp.example.com.      3600  SRV   0 1 443 mail.example.com.
     _submissions._tcp.example.com. 3600 SRV  0 1 465 mail.example.com.
     mail.example.com.            3600  CAA   0 issue "letsencrypt.org"   (also on id, u and mta-sts)
   If example.com already has an SPF or DMARC record, edit it instead of adding a second one.
   Pending until you choose a relay in step 3:  example.com. TXT "v=spf1 mx include:<relay> ~all"
   Pending until the server has made its keys:  4 DKIM selectors and the MTA-STS id. The setup page shows
   them with copy buttons, and https://mail.example.com/.well-known/kin/dns.json serves them.
2. Open the setup page. The link works once and expires 72 hours after first boot:
     tofu output -raw setup_url
3. Outbound mail: DigitalOcean blocks TCP 25, 465 and 587 on every Droplet. Choose a relay that accepts
   port 2525 or an HTTPS API in the setup page. Kin signs DKIM itself either way.
4. Reverse DNS: set by DigitalOcean from the Droplet name, mail.example.com. Nothing to do.
5. Afterwards: https://mail.example.com/status shows every check (DNS, TLS, port 25, PTR, blocklists, backups).
EOT
setup_url = <sensitive>
```

On AWS the third step reads instead: "SES is prepared: domain identity, DKIM and the MAIL FROM domain
`ses.example.com`. The account is in the SES sandbox (200 messages per 24 hours, verified recipients only)
until you request production access" **[W]** (2.5), plus a reminder to confirm the SNS e-mail subscription for alarms **[M]**. With `manage_dns = true` on AWS or Azure step 1 shrinks to
"nothing to publish", because the module writes every static record and Kin writes the instance-derived ones
(5.9).

Design rules for the output **[A]**:

- `next_steps` is a plain string built from the same `dns_records` list as the DNS resources, so the first
  screen after `apply` is the whole to-do list and cannot disagree with what was created.
- Nothing secret is printed. `setup_url` is `sensitive`; it carries a single-use token whose SHA-256 is all the
  VM ever receives (5.5).
- A `check "https_ready"` block with a scoped `http` data source on `https://<fqdn>/readyz` turns "not up yet"
  into a warning after apply instead of an error. Check blocks report failures as warnings; their data cannot
  feed resources, which is why the DKIM path in 5.9 does not use one **[M]**.

## 6. Security baseline for the cheap single-VM deployment

The owner has since confirmed that new accounts are **sealed by default**: the server stores only ciphertext,
and an organisation can switch on a visible compliance key or a hosted mode for server-side search,
compliance logging and IMAP (`requirements.md`, "Decisions the owner confirmed") **[R]**. Section 6.3 shows
what that changes for the VM.

### 6.1 Abuse controls belong in the application

The provider firewalls are static allow lists: DigitalOcean's holds 50 rules and keeps no logs **[W]**, and a
host firewall (ufw, firewalld) conflicts with Docker's own rules **[W]**. Mailcow needs a separate `netfilter`
container that reads logs and writes iptables rules (`inspiration.md` 3.1) **[R]**. Kin knows why a client
failed (bad password, unknown recipient, policy refusal), so it decides and enforces bans itself, at
`accept()`, before TLS.

| Control | Key | Default **[A]** | Notes |
|---|---|---|---|
| SMTP connections on 25 | IPv4 /32, IPv6 /64 | 10 concurrent and 60 a minute per key; 500 concurrent in total; beyond that `421 4.7.0` | Session caps, timers and minimum data rate as in `mail.md` T6 **[R]** |
| Authentication failures on 465 and 587 | address and account | 5 in 15 minutes bans the address for 1 hour, doubling up to 24 hours; generic `535 5.7.8` | `mail.md` T15 **[R]** |
| Sign-in on the Kith hub | address | The hub's own limits (login 20 a minute per address, sign-up 5 an hour) | `kith.md` 5.2, 5.3 **[R]**. Kin adds a rate and body-size layer in front of the hub's unauthenticated `PUT /v1/kel` and `PUT /v1/blocks` (`kith.md` 9.1 item 4) **[R]** |
| JMAP and GraphQL | token | token bucket, 20 requests a second, burst 100; `maxConcurrentRequests` 8 advertised in the session | |
| Outbound recipients | account, tenant | The warm-up ramp of `mail.md` 5.9 for new tenants **[R]**; 500 external recipients a day per user after it | A compromised account is the usual source of a blocklisting |
| What never counts as a failure | | Policy refusals (unknown recipient, DMARC) and over-quota answers | Mailcow's rule (`inspiration.md` 3.6) **[R]** |
| Ban store | | Postgres table, cached in memory, invalidated by `NOTIFY`; IPv6 counted by /64 (as the Kith working tree now does, `kith.md` 10) **[R]**; unban and allow list in the admin console; every ban an audit event | Shared by all instances in the HA layout (S6) |

`governor` 0.10.4 is the obvious in-process token-bucket crate **[W]** (crates.io index).

Denial of service:

| Layer | What exists without Kin doing anything | Kin's part |
|---|---|---|
| Volumetric, layers 3 and 4 | AWS Shield Standard protects every account automatically, "at no additional charge" **[W]**. Azure: default infrastructure-level protection; DDoS Network Protection and DDoS IP Protection are paid options for resources in a virtual network **[W]**. DigitalOcean: "free, always-on protection" for applicable resources **[W]** (documentation index entry) | Nothing; no Terraform resource needed |
| Connection floods, slow clients | Kernel SYN cookies **[M]** | The caps above, SMTP command timers, header and size limits (`mail.md` T6) **[R]** |
| HTTP | | Per-token limits; request body caps; long-lived EventSource and WebSocket connections counted per account |
| A CDN in front of 443 | Possible for HTTPS only; it cannot carry 25 or 465 on free plans **[M]**. Nextcloud AIO documents Cloudflare's free-plan limits of 100 MB uploads and a fixed 100-second timeout **[W]** | Not the default: the CDN terminates TLS and sees session cookies, tokens and all metadata, though sealed content stays ciphertext. Supported through `trusted_proxies` and PROXY protocol (S7) |

### 6.2 Containers and host

The Compose service that `kin host install` writes (I5) **[A]**; not run anywhere:

```yaml
services:
  kin:
    image: ghcr.io/cartercole/kin@sha256:<digest>   # never a tag (5.12)
    network_mode: host               # real client addresses for SPF, limits and bans (4.1)
    user: "65532:65532"              # distroless nonroot
    read_only: true
    tmpfs: ["/tmp:size=64m,mode=1777,nosuid,nodev,noexec"]
    cap_drop: [ALL]                  # low ports come from the host sysctl, not a capability
    security_opt: ["no-new-privileges:true"]   # seccomp and AppArmor stay at Docker's defaults
    ulimits:
      core: 0                        # no plaintext in core dumps
      memlock: 67108864              # 64 MiB of mlock()ed key and message pages without CAP_IPC_LOCK
      nofile: 65536
    pids_limit: 512
    mem_limit: 768m
    stop_grace_period: 60s           # finish SMTP transactions on SIGTERM (S9)
    env_file: /etc/kin/kin.env
    volumes: ["/var/lib/kin:/var/lib/kin", "/etc/kin:/etc/kin:ro"]
    restart: unless-stopped
  postgres:
    image: postgres:18@sha256:<digest>
    user: "999:999"                  # the image's postgres uid; data directory owned by it, so no gosu step
    networks: [db]
    ports: ["127.0.0.1:5432:5432"]
    read_only: true
    tmpfs: ["/var/run/postgresql", "/tmp"]
    cap_drop: [ALL]
    security_opt: ["no-new-privileges:true"]
    volumes: ["/var/lib/kin/postgres:/var/lib/postgresql"]   # 18+ layout (conventions.md D13)
networks: { db: {} }
```

| Measure | Setting | Why, and the trade-off | Source |
|---|---|---|---|
| Non-root | uid 65532 from the distroless `nonroot` base | `conventions.md` D4, D6 | **[R]** |
| Low ports with no capability | Host sysctl `net.ipv4.ip_unprivileged_port_start=25` (cloud-init, 5.6) | With host networking the container shares the host's namespace, so the host value applies. In bridge mode Docker has set this sysctl to 0 inside each container since 20.10 ("Add default sysctls to allow ping sockets and privileged ports with no capabilities", moby#41030). Side effect: any unprivileged process on the VM may bind 25 to 1023; acceptable on a single-purpose VM with no other users | **[W]** for the Docker change; **[A]** for the judgement |
| Why not a capability | | A file capability on the binary is not honoured under `no-new-privileges` **[M]**; Docker grants no ambient capabilities to a non-root user **[M]**; an nftables redirect from 25 to 2525 keeps the client address but adds a host firewall beside Docker's | **[M]** **[A]** |
| Capabilities | `cap_drop: [ALL]` for every container | | **[A]** |
| Root filesystem | `read_only: true`, tmpfs `/tmp`; the only writable path is the state volume | Distroless has no shell to abuse anyway | **[A]** |
| Seccomp | Docker's default profile, never `unconfined` | It "disables around 44 system calls out of 300+", including `io_uring_setup`, `io_uring_enter` and `io_uring_register` "due to security vulnerabilities". Kin must therefore not depend on io_uring (A10) | **[W]** |
| AppArmor | `docker-default` on Ubuntu | | **[M]** |
| User namespaces | Not used | "Sharing PID or NET namespaces with the host (`--pid=host` or `--network=host`)" is incompatible with `userns-remap` | **[W]** |
| Rootless Docker | The strongest alternative | Since Engine v29.5 `--net=host` reaches the real host namespace; privileged ports need the same sysctl or `setcap` on `rootlesskit`; source-address propagation depends on the port driver; cgroup limits need delegation **[W]**. It loses for now because it needs Docker's own packages instead of the distribution's, so `unattended-upgrades` needs a second origin (5.6), and because the threat it removes (a container escape becoming root) is already narrowed by the settings above. Revisit when Ubuntu ships Engine 29.5 or later | **[W]** **[A]** |
| Postgres | Bridge network, published on `127.0.0.1` only, own uid, `cap_drop: [ALL]` | Never reachable from outside even if the provider firewall were open. Running the official image directly as uid 999 instead of through its root entrypoint needs a test **[A]** | `conventions.md` D13 **[R]** |
| Patching | Ubuntu 24.04: `unattended-upgrades` "is installed by default" and applies security updates daily; `Automatic-Reboot` defaults to `false`, so the module sets it to `true` with `Automatic-Reboot-Time`; "Starting with Ubuntu 24.04 LTS, needrestart restarts the affected services automatically by default" | needrestart restarts `dockerd` after a Docker package update; `live-restore: true` (5.6) keeps the containers running through it **[M]** | **[W]** |
| Base image | Ubuntu 24.04 LTS on all three | AWS's list of AMIs with SSM Agent preinstalled names Ubuntu Server "18.04, 20.04, 22.04 LTS, 24.04 LTS" and 25.04, not 26.04 (while warning the list is not exhaustive) **[W]**; that settles the open point in 5.6 for now | **[W]** |
| Swap and crash dumps | No swap on disk (zram if memory is short); `apport` disabled; `core: 0` | The sealed-ingest design requires that plaintext "never reaches a disk, a queue, a log or a swap device" (`e2ee.md` 6.1) | **[R]** |
| Time | `chrony` | DKIM `t=` and `x=`, token expiry; `kin doctor mail` checks the offset (`mail.md` 9.1 step 4) | **[R]** |
| SSH | `PasswordAuthentication no`, `KbdInteractiveAuthentication no`, `PermitRootLogin no`; port 22 closed unless `ssh_allowed_cidrs` is set | 6.4 | **[A]** |
| Metadata service | AWS: IMDSv2 only, hop limit 1, so bridged containers cannot reach it (5.8). DigitalOcean: a `DOCKER-USER` rule drops bridged traffic to `169.254.169.254` (5.5) | `kin` itself, on the host network, can read it; it needs the instance role (AWS) and its own user data (DigitalOcean) anyway | **[M]** |

**Decision: process isolation on the VM.**

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| Rootful Docker from the distribution, the container settings above, host networking for `kin` only | The binary as a hardened systemd service (`ProtectSystem=strict`, `AmbientCapabilities=CAP_NET_BIND_SERVICE`, `LoadCredential=`), which is what the NixOS Stalwart module does **[W]**, with Postgres from apt | Fewer moving parts and no daemon, but two release artefacts to build, sign and test, Postgres majors tied to the distribution, and no parity with "plain Compose on any VPS" (7.8). It is the right shape for the NixOS module (7.7) |

### 6.3 What end-to-end encryption changes

With sealing on (the default), per-object content keys are sealed to the account's epoch inbound key or wrapped
under ring keys, and the server holds no key that opens them (`e2ee.md` section 1, D3 and D5) **[R]**. Only
the hosted mode (H4) and an organisation key held by the operator change that: then the server can open that
organisation's data and the at-rest rows below fall back to "everything" (`e2ee.md` D2, D9) **[R]**.

| The attacker holds | Gets | Does not get |
|---|---|---|
| The blob bucket (leaked key, public bucket by mistake) | Ciphertext, object sizes and counts. Object keys are random ids, not addresses (`scratch-storage/part1.md` decision 8) **[R]** | Any content, subject or address |
| A backup | Nothing, if the age identity is off the VM (5.5). With the identity too: the database's readable metadata (addresses, times, sizes, mailbox structure) and the same ciphertext | Content |
| Read access to Postgres (an injection bug, a stolen managed-database password) | Metadata, wrapped keys, blind indexes | Content |
| Root on the running VM | From that moment on: every inbound message from outside, in RAM at ingest before it is sealed; every outbound message to an outside recipient (the egress key, and the relay sees it anyway, 2.5); DKIM, TLS, ACME and hub keys, so it can sign as the domain, get certificates and mint tokens. Worst of all, it can serve a modified web client and collect device keys as users sign in, the "browser trust problem" (`cryptpad.md` 6.2 item 1) **[R]** | Mail and files stored before the compromise, and internal (Kin to Kin) mail, until a user loads a modified client |
| The cloud account | All of the above plus deletion | Backups held at another provider or under another account |

So sealing turns a bucket, backup or database leak from a content breach into a metadata breach, which is
what the cheap layout is most exposed to. It does not change what a live attacker on the VM can do going
forward (`e2ee.md` 6.1: the ingest path "does **not** protect against a server that is malicious or compelled
at the moment of delivery") **[R]**. The VM baseline therefore still matters, and four things are worth doing
on top of it:

- Keep transit logs short, 7 to 14 days (`e2ee.md` 6.10) **[R]**.
- Put the few server secrets that sealing still needs (blind-index keys, the daily egress keys, DKIM keys;
  `e2ee.md`'s R12 row) under a key-encryption key from AWS KMS or Azure Key Vault, read through the platform
  identity; on DigitalOcean, which offers the Droplet no identity, a key file on the Volume **[R]**. That file
  goes only into the age-encrypted backup, never into provider snapshots, which are not encrypted to the
  operator's key: one more reason for `provider_snapshots = false` (5.11) **[A]**. The hosted mode (H4) needs
  its host-agent key in a KMS or HSM (`e2ee.md`, R12 row) **[R]**, so on DigitalOcean that mode is weaker.
- Optionally keep the DKIM RSA key in KMS or Key Vault as a non-exportable signing key, so a thief can sign
  only while holding the VM and every use is logged **[M]**.
- Ship the web client as reproducible, signed bundles with SRI and `Integrity-Policy` (`e2ee.md` D18) **[R]**;
  that is the only mitigation for the modified-client attack, and it belongs to the client's build, not to
  the deployment.

For comparison, Mailcow encrypts all mail at rest with one server key pair in one volume (`inspiration.md`
3.1) **[R]**. Serverless ingest through SES would write raw mail to S3 before any Kin code runs, which
`e2ee.md` D26 allows only as labelled "transit storage" **[R]**; another reason the default stays a VM MX
(4.5).

### 6.4 Admin access without public SSH

| Provider | Default | Break-glass | Source |
|---|---|---|---|
| AWS | Systems Manager Session Manager: the agent is preinstalled on Canonical's Ubuntu AMIs (as a snap), the instance role needs `AmazonSSMManagedInstanceCore`, and the node needs outbound HTTPS to the Systems Manager endpoints; no inbound port | EC2 serial console **[M]** | **[W]** |
| Azure | `az vm run-command invoke` and the serial console; no inbound port **[M]**. Microsoft Entra ID SSH login works on "Ubuntu 16.04 to Ubuntu 26.04" with RBAC and Conditional Access, but still needs a path to port 22 | Azure Bastion Developer: "Free", one VM connection at a time, "isn't suitable for production workloads", select regions only | **[W]** |
| DigitalOcean | No SSH (empty `ssh_allowed_cidrs`). Optional Tailscale: the Personal plan is "$0 Free forever", up to 6 users; the module takes a one-off, pre-approved auth key, which is useless once the Droplet has joined, so its presence in state does not matter **[A]** | The Droplet Console is SSH from DigitalOcean's side: "Your cloud firewall ... must accept SSH traffic", and the agent needs outbound access to `169.254.169.254`. The Recovery Console (VNC) "requires password authentication on the Droplet" | **[W]** |

Azure requires an SSH public key on a Linux VM with password logins off **[M]**. When `ssh_public_keys` is
empty, the module supplies a fixed public key whose private half was never kept, so the requirement is met and
no usable credential exists **[A]**. On DigitalOcean a Droplet created without SSH keys gets a root password by
email **[M]**; the module always attaches at least the operator's key or that same unusable one.

**Decision: admin access.**

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| No inbound SSH by default: Session Manager on AWS, run-command and the serial console on Azure, nothing or a tailnet on DigitalOcean; `ssh_allowed_cidrs` opens port 22 to named addresses only | Key-only SSH open to the internet, with Kin-style banning | A permanent target for scanners and one more credential to manage, when the AWS and Azure tools cost nothing and need no inbound rule. It stays one variable away |

### 6.5 Encryption at rest

| Provider | Disks | Buckets | What the module sets |
|---|---|---|---|
| AWS | EBS encryption is per volume or a per-Region default; "If you enable it for a Region, you cannot disable it for individual volumes" **[W]** | S3 encrypts new objects by default **[M]** | `encrypted = true` on the root and data volumes with the `aws/ebs` key (no charge for the AWS-managed key **[M]**); the Region default is left to the operator because it affects every other workload in the account |
| Azure | Managed disks are encrypted with platform-managed keys "by default"; temporary disks "are not encrypted by SSE, unless you enable encryption at host". Azure Disk Encryption retires on 15 September 2028 and new VMs should use encryption at host **[W]** | Storage service encryption on by default **[M]** | `encryption_at_host_enabled = true`; the subscription may first need the `EncryptionAtHost` feature registered **[M]**, so the module checks and says so |
| DigitalOcean | Volumes are "encrypted with LUKS" **[W]**. The Droplet's own disk: not documented either way (3.1) | Spaces: no bucket-level encryption setting (3.1) **[W]** | All state on a Volume (4.2); Kin's own object encryption (`scratch-storage/part1.md` decision 15) **[R]** |

Kin encrypts its objects itself in every layout, so provider-side encryption is a second layer, never the only
one.

### 6.6 Backups that survive the VM, and a restore that is tested

| Property | How |
|---|---|
| Encrypted to a key that is not on the VM | age (`age` crate 0.12.1 **[W]**), which the owner's `pvlt` already uses for exports and backups (`scratch-e2ee/part3.md`) **[R]**. The operator's recipient comes from `backup_age_recipients`, or from the wizard's key ceremony (8.2) |
| The VM can write but not delete | AWS: `s3:PutObject` only, versioning, optional Object Lock. Azure: a custom role with write and no delete, soft delete and versioning. DigitalOcean cannot express it (`read`, `readwrite`, `fullaccess` only), so versioning plus noncurrent-version expiry, or a backup bucket at another provider (5.10) **[W]** |
| Off-site | `backup_url` may point at a bucket at a different provider or account. The default is a second bucket in the same account and Region, which protects against a lost VM and an operator mistake, not against losing the account |
| Restore is exercised | Two levels, so that no decryption key is ever needed on the VM **[A]**. Nightly, on the VM: the fresh dump is restored into a scratch database in a throwaway container *before* it is encrypted, row counts and a sample of blobs are checked, and after upload the stored object's checksum is compared with the one sent (`kin backup verify` repeats the upload checks weekly). Monthly, prompted by the status page: `kinctl backup drill --identity <file>`, run on the operator's machine or a temporary VM, downloads, decrypts and restores the newest backup end to end and reports through the heartbeat (8.8) |
| Recovery point | 24 hours with the nightly backup. Point-in-time recovery: provider-managed in the `managed` tier (DigitalOcean 7 days **[W]**, 4.3); in `single`, optional WAL archiving later. WAL-G v3.0.10 (2026-11-17, Apache-2.0) can push with only an OpenPGP *public* key on the server ("Set public key value when you need to execute wal-push or backup-push"), which fits the rule above **[W]** |

**Decision: how a backup is proven restorable.**

| Recommendation | Strongest alternative | Why it loses |
|---|---|---|
| Restore the plaintext dump into a scratch database before encrypting it, check the upload's checksum, and leave the decrypting end-to-end drill to the operator monthly | Keep a decryption identity on the VM so a timer can run the full drill unattended | Whoever takes the VM could then read every backup, which undoes the point of encrypting to an off-VM key (6.3) |

### 6.7 Audit logging

| Source | Retention and cost | Kin's part |
|---|---|---|
| Kin's audit log | Postgres, partitioned by month; hash-chained, signed segments exported to the backup bucket (`scratch-storage/part2.md` 3.2 table, audit row) **[R]** | Every admin action, sign-in, share change, key event (DKIM, TLS, hub), backup, restore, upgrade and ban |
| AWS CloudTrail event history | "the past 90 days of management events"; "no CloudTrail charges for viewing the event history" **[W]** | Nothing to create. A trail to S3 costs extra and is optional |
| Azure Activity Log | "Azure retains activity log events for 90 days"; "You aren't charged for entries during this time" **[W]** | Nothing to create |
| DigitalOcean | Team security history **[M]** | |
| Host | journald; optionally CloudWatch Logs ($0.50 per GB, 3.2) or Log Analytics (5 GB free, 3.3) **[W]** | Off by default: it is the most expensive line in a small bill |

### 6.8 Secrets in state, in one place

Unavoidable today: on DigitalOcean the Spaces secret key and, in the `managed` tier, the database password
(5.5) **[W]**; on all three the setup token, which is single-use and expires. Everything else is either created
on the VM or reached through a platform identity. Mitigation for the rest: OpenTofu state encryption (5.1,
5.4) **[W]**.

### 6.9 Baseline checklist

- [ ] Four public ports (25, 465, 443, 80), the rest closed; 587 and 993 only by setting.
- [ ] No public SSH; admin through Session Manager, run-command or a tailnet.
- [ ] Containers non-root, no capabilities, read-only root, default seccomp and AppArmor, `no-new-privileges`.
- [ ] Postgres and the hub on loopback only.
- [ ] Security updates daily, automatic reboot in a window, `live-restore`.
- [ ] Disk encryption explicit on AWS and at host on Azure; state on a LUKS Volume on DigitalOcean.
- [ ] No swap on disk, no core dumps, no message content in logs.
- [ ] Backups encrypted to an off-VM key, written by a credential that cannot delete them, restore verified.
- [ ] Rate limits and bans in the application, IPv6 by /64.
- [ ] Image pinned by digest and signature-checked before every upgrade (5.12).
- [ ] No live secret in Terraform state on AWS and Azure; state encrypted on DigitalOcean.

## 7. Other easy paths

### 7.1 Ranked by value for effort

| Rank | Path | Effort | Value | Verdict |
|---|---|---|---|---|
| 1 | Plain Compose on any VPS, through `kin host install` | Low: it is what cloud-init already runs (5.6) | High: Hetzner, OVH, Vultr and Linode users can deliver directly (2.4) | With the first release |
| 2 | The three Terraform modules | Medium | High: the owner's request | With the first release |
| 3 | Coolify, Dokploy and CapRover templates | Low: one file each | Medium, with traps for the client address (7.6) | Soon after; host networking in every template |
| 4 | DigitalOcean 1-Click (Droplet image) | Medium: a Packer pipeline (5.7) | Medium: discoverability on the cheapest target, but outbound mail still needs a relay | After the Terraform module |
| 5 | NixOS module | Medium, and a nixpkgs maintainer | Medium-low: a small, technical audience that values the native hardening | A flake module in the repository; nixpkgs when someone will maintain it |
| 6 | Helm chart | Medium-high | Low for small organisations; needed for the `ha` tier on Kubernetes and for hosters | With the `ha` tier |
| 7 | Fly.io recipe | Low | Low-medium: the only scale-to-zero SMTP (4.5), no PTR | Documented as experimental |
| 8 | AWS Marketplace AMI | High: seller registration, scanning, image refresh | Low | Not before 1.0 |
| 9 | Azure (Microsoft) Marketplace VM offer | High: Partner Center, VHD pipeline | Low | Not before 1.0 |
| — | Railway, Render, App Platform, App Runner, Lightsail containers | | Cannot be an MX (2.2) | Do not offer |

### 7.2 When the operator already runs a reverse proxy

Section 4.1 makes `kin` the only public listener. If ports 80 and 443 already belong to Caddy, Traefik or nginx:

| Option | Effect | Verdict |
|---|---|---|
| TLS passthrough by SNI (Traefik TCP router with `tls.passthrough`, Caddy with the layer-4 module, nginx `stream` with `ssl_preread`) plus PROXY protocol v2 to Kin | Kin keeps its own certificates, ACME (HTTP-01 forwarded, or TLS-ALPN-01 through the passthrough), and the real client address (S7) | **Recommended** **[M]** for the exact directives |
| The proxy terminates TLS and forwards HTTP; Kin gets its SMTP certificates by DNS-01 or HTTP-01 forwarded for its names | Two ACME clients and two certificate stores; client address through `X-Forwarded-For` from a trusted address | Works; documented second |
| Kin reads the proxy's certificate files | Couples Kin to another program's storage layout and renewal timing | Not supported |

### 7.3 Marketplace images

| Marketplace | How a listing is made | Rules that matter | Verdict |
|---|---|---|---|
| DigitalOcean 1-Click | Build a Droplet, run DigitalOcean's `cleanup.sh` and `img_check.sh`, snapshot it with Packer, submit through the Vendor Portal; a listing can offer a Managed Database at creation; Kubernetes 1-Clicks go through a separate repository **[W]** | The catalogue index lists mail-related apps: IceWarp (a self-hosted suite), CloudMailin, EmailEngine and ThorMail **[W]**; an existing mail listing tells buyers port 25 is usually closed **[W]** (2.1) | Worth it after the module: the image is the 5.7 Packer image plus first-boot `kin host install` |
| AWS Marketplace AMI | Seller registration; AMI or CloudFormation delivery **[W]** | AMIs "must not contain critical or high-severity unpatched vulnerabilities", must not be "older than two years", no password authentication, no hardcoded secrets, must not ask for AWS credentials (use an IAM role), no authorised SSH keys, and SSH must be reachable for AWS's scanning **[W]** | Kin's design already meets the content rules; the cost is an image pipeline and continuous rescans. Later |
| AWS Lightsail | A fixed list of blueprints from AWS **[W]**; I found no way for a third party to add one **[A]** | | A launch script on the Ubuntu blueprint, documented; no blueprint |
| Microsoft Marketplace VM offer | Partner Center account, one OS VHD, plans (free or BYOL possible), preview audience **[W]** | | Later |

### 7.4 Helm chart

Only for the `ha` tier and for people who already run Kubernetes. What it must get right **[A]**: a
`LoadBalancer` Service carrying 25, 465 and 443 as TCP with `externalTrafficPolicy: Local` (or PROXY protocol
on the provider's balancer) so the client address survives **[M]**; a `Deployment` of N replicas (S1 to S12);
`readinessProbe` on `/readyz`, `livenessProbe` on `/livez` (8.1); secrets from Kubernetes `Secret`s mounted as
files (`*_FILE`); no Postgres in the chart by default (an external URL or an operator chart such as
CloudNativePG **[M]**). Nextcloud AIO ships a Helm chart in its repository **[W]**; I found no official chart
repository for Stalwart or Mailcow under the obvious names **[W]** (GitHub API probe), though Stalwart's README
claims "Kubernetes, Apache Mesos and Docker Swarm support" **[W]**. On DigitalOcean Kubernetes the nodes are
Droplets with the same port-25 block (2.2) **[M]**.

### 7.5 Container platforms

Covered in 2.2: Fly.io can be an MX and scale to zero but has no PTR; Railway's TCP proxy assigns its own
host and port; Render's web services are HTTP only; App Platform refuses SMTP ports **[W]**. Railway and
Render remain usable for a web-only demo (`kin demo`), which listens on no mail port by design (I9).

### 7.6 Coolify, Dokploy, CapRover

| | Coolify | Dokploy | CapRover |
|---|---|---|---|
| Licence | Apache-2.0 **[W]** | Apache-2.0 except a `/proprietary` directory under a separate licence **[W]** | Apache-2.0 **[W]** |
| Template format | A Compose file with comment headers and magic variables (`SERVICE_URL_<NAME>_<PORT>`); "360+ one-click services" **[W]** | `blueprints/<id>/docker-compose.yml`, `template.toml` (`[variables]`, `[[config.domains]]`, `env`, `mounts`) and `meta.json` **[W]** | A Compose file with `captainVersion: 4` and a `caproverOneClickApp` section; `$$cap_` variables; only some Compose keys are honoured **[W]** |
| Its Stalwart template today | `stalwartlabs/stalwart:v1.1.0` (one patch release behind), mail ports published with `ports:` on a bridge network **[W]** | `latest-alpine`, mail ports only `expose`d, so they are not reachable from outside until the user adds mappings **[W]** | Default version `v0.15.4`, before 1.0 (the current release is v1.1.1, `product.md` 2.3) **[R]**; tells the user to paste a pre-deploy script that sets `PublishMode = "host"` on every port "for Real IP detection" **[W]** |
| What it shows | Bridge publishing loses IPv6 client addresses unless IPv6 is configured end to end (4.1) **[M]** | HTTP-only routing by default | Swarm's routing mesh hides client addresses unless ports are published in host mode |

Kin's templates should use `network_mode: host` (or Swarm `mode: host` publishing), pin a version that a
release job updates, and run the setup page's client-address check (8.7) on first start. The three Stalwart
templates are evidence that templates written by others drift and get the address wrong.

### 7.7 NixOS

nixpkgs has `services/mail/stalwart.nix` and `maddy.nix`, no Mox module **[W]**. The Stalwart module's shape is
the model: `services.stalwart.{enable, stateVersion, openFirewall, settings, dataDir, user, group,
credentials}`, secrets through systemd `LoadCredential=`, and `AmbientCapabilities = [ "CAP_NET_BIND_SERVICE"
]`, `CapabilityBoundingSet`, `ProtectSystem = "strict"` **[W]**. A Kin module would add
`database.createLocally` (a local Postgres through `services.postgresql`) and run the binary natively, not the
image. Keep it as a flake module in Kin's repository (`nixosModules.default`) until someone will maintain it in
nixpkgs **[A]**.

### 7.8 Plain Compose on any VPS

The same three steps as cloud-init (5.6), by hand: install Docker, write `/etc/kin/kin.env`, run
`docker run --rm ... ghcr.io/cartercole/kin@sha256:... host install`, then `systemctl enable --now kin`. The
README gives the provider table of 2.4 so that a reader picks a host where port 25 can be opened. This path is
also the fallback for every provider Kin has no module for.

### 7.9 What Mailcow, Stalwart, Mox, Nextcloud AIO and Mail-in-a-Box offer here

| | Ways to deploy | Cloud and host advice in their docs | Backup and update | What users say |
|---|---|---|---|---|
| **Mailcow** | A Compose stack from a git clone: `generate_config.sh`, then `docker compose up`; 18 containers; no official Helm chart or marketplace image found | Firewalld and ufw conflict with Docker, rules go in `DOCKER-USER`; a Hetzner firewall recipe; a Hetzner Cloud IPv6 interface fix; "disable cloud-init network changes"; PTR for IPv4 and IPv6 required; 6 GiB RAM **[W]** | `helper-scripts/backup_and_restore.sh backup (vmail\|crypt\|redis\|rspamd\|postfix\|mysql\|all)` with `--delete-days`; `update.sh --check`, `--prefetch`, `--gc`; rollback "Only together with a backup of the database" **[W]** | Praise for completeness and the update routine; complaints about weight ("a huge stack"), host-firewall fights and no rollback (`inspiration.md` 3.5, `product.md` 2.4) **[R]** |
| **Stalwart** | One container (Docker Hub and GHCR, many architectures), a bare-metal `install.sh`, community templates for Coolify, Dokploy and CapRover (7.6), a nixpkgs module (7.7); README claims Kubernetes, Mesos and Swarm support **[W]** | Multi-tenancy, sharded storage and live telemetry are in the paid Enterprise edition **[W]** | Bootstrap wizard on port 8080; health at `/healthz/live` (`product.md` 2.3) **[R]** | "works incredibly well in Docker"; reverse-proxy and certificate hand-off confuse people; "very corpo, hard to configure" (`product.md` 2.4) **[R]** |
| **Mox** | A single binary; `mox quickstart` writes the config, generates passwords, prints every DNS record and a systemd unit; Docker is "not recommended" and needs host networking **[W]** | Hosting mail "on the cheapest or largest cloud providers" is "typically not a good idea"; the quickstart checks the machine's addresses against "a few often-used blocklists" **[W]** | `mox backup <destdir>`, then `mox verifydata` with the *new* binary on the copy as a dry run before an upgrade; update notices through a daily DNS TXT lookup of `_updates.xmox.nl`, with the changelog delivered to the postmaster mailbox **[W]** | "perfect deliverability" from one long-time user; version 0.0.x (`product.md` 2.4) **[R]** |
| **Nextcloud AIO** | A mastercontainer holding the Docker socket that creates and updates the rest; also a Compose file, a manual install without the socket, a Helm chart, rootless Docker **[W]** | Domain validation before setup; Cloudflare-proxy limits documented **[W]** | Daily BorgBackup from its interface, integrity check and repair, restore onto a new instance "you only need the archive and the password"; update notifications daily **[W]** | Upgrades break apps; operations feel fragile (`inspiration.md` 4.5) **[R]** |
| **Mail-in-a-Box** | A setup script for "a fresh Ubuntu 22.04 LTS 64-bit machine"; not a container; "There are no user-configurable setup options" **[W]** | Runs its own authoritative DNS (nsd) with DNSSEC, DANE TLSA, MTA-STS and SSHFP records set automatically **[W]** | duplicity backups; a daily health check of running services, open ports, certificate validity and DNS records **[W]** | "I haven't done any maintenance for at least 3 years"; tied to one Ubuntu release; "a maintenance headache" (`product.md` 2.4) **[R]** |

What Kin should copy: Mox's upgrade dry run on a backup copy with the new binary and its DNS-based update
notice (no HTTP phone-home); Mail-in-a-Box's daily checks of services, ports, certificates and DNS; Nextcloud
AIO's "archive plus password restores the whole instance"; Mailcow's `--check` and `--prefetch`. What to avoid:
the Docker socket in the control plane (AIO, Mailcow's `dockerapi`), owning the whole machine (Mail-in-a-Box),
and rollback that needs a hand-restored database (Mailcow).

## 8. Day-one operations the application must provide

Requirement ids in brackets refer to section 10.

### 8.1 Health and readiness (O1)

| Endpoint | Meaning | Used by |
|---|---|---|
| `GET /livez` | The process answers; event loops are not stuck. Never checks the database | Docker `HEALTHCHECK` through `kin healthcheck` (`conventions.md` D7) **[R]**, Kubernetes liveness |
| `GET /readyz` | Database reachable, migrations at the expected version, a valid certificate for the MX name, queue workers running. Never a remote MX (`mail.md` 9.2) **[R]**. Answers 503 while draining after SIGTERM | Load balancers (S10), `kinctl upgrade`, the uptime check (5.11) |
| `GET /healthz` | Alias of `/readyz` for tools that expect it | |
| `?verbose` | One line per check, as the Kubernetes API server does | Operators; detail only with an admin token |

The names follow Kubernetes, whose API server deprecated `healthz` "since Kubernetes v1.16" in favour of `livez`
and `readyz` **[W]**. Status codes carry the result; bodies are informational.

### 8.2 First-run setup wizard (O2)

Reached only through the single-use `setup_url` (5.5, 5.14). At most four screens, matching `product.md` 3.2
**[R]**: the first administrator (a passkey on the Kith hub); the public URL and TLS (pre-filled from the
deployment); outbound mail (relay presets with ports 2525 and 2587 shown first on DigitalOcean, SES or ACS
prepared by the module on AWS and Azure, or direct once port 25 is open); and the backup key, when
`backup_age_recipients` was left empty: Kin generates an age identity, shows it once as a download and a
printable recovery sheet, asks the operator to type back its last six characters, then keeps only the public
recipient. Then the domain page with every record, copy buttons and a live check (`product.md` 3.2, `mail.md`
6.3) **[R]**. A lost or expired link is replaced with `kinctl setup-url`, which needs root on the host.

### 8.3 One-command backup and restore (O3)

| Command | What it does |
|---|---|
| `kin backup create` | `pg_dump --format=custom`, the hub's directory (`kith.md` 5.3 lists its files) **[R]**, the configuration and VAPID keys (`jmap.md` 10.6) **[R]**, DKIM and ACME state, and a manifest of blob ids with digests; all age-encrypted to the configured recipients and uploaded. Blobs are copied incrementally to the backup bucket, never re-uploaded, since object ids are never reused (`scratch-storage/part2.md` rule 4) **[R]** |
| `kin backup list`, `kin backup verify` | 6.6 |
| `kin restore --from <url> --identity <file>` | Into an empty instance: database, hub directory, keys, then blob references checked against the bucket; refuses to run over a non-empty database without `--force` |
| `kin storage migrate --to <url>` | Disk to bucket or bucket to bucket while serving (4.6) |

The timer (`kin-backup.timer`, written by `kin host install`) runs `create` nightly, with its pre-encryption
restore check, and `verify` weekly; the end-to-end `kinctl backup drill` is the operator's, monthly (6.6). Each
success calls the heartbeat (8.8); each failure alerts.

### 8.4 Upgrades, migrations and rollback (O4)

The procedure is in 5.12. What the application has to supply for it:

- Migrations embedded and run at start under the migrator's lock, forward-only, with a prose header each
  (`conventions.md` 2.5) **[R]**.
- **Rollback needs a setting the default migrator does not have.** `sqlx`'s `Migrator` starts with
  `ignore_missing: false`, and then refuses a database that has an applied migration the binary does not know
  (`MigrateError::VersionMissing`) **[W]** (sqlx 0.9.1 source). An older binary therefore will not start after
  an upgrade. Kin calls `set_ignore_missing(true)` and enforces compatibility with its own marker instead: each
  release records `schema_min_binary` in a table, and `kin migrate --check` refuses a binary older than that
  (A15).
- Expand in release N, switch in N+1, contract in N+2 (5.12). A release that must break the rule says so in a
  machine-readable release manifest, and `kinctl upgrade` then refuses automatic rollback and requires the
  `pre-upgrade` backup.
- A dry run as Mox does it: `kinctl upgrade --dry-run` restores the latest backup into a scratch database and
  runs the new image's migrations against it before touching the live one **[A]**, after Mox's `verifydata`
  **[W]**.

### 8.5 Metrics (O5)

`/metrics` in the Prometheus text format on a separate listener bound to `127.0.0.1:9464` by default (the
uptime and alert path uses `/readyz`, not metrics) **[A]**. Crates: `metrics` 0.24.6 with
`metrics-exporter-prometheus` 0.18.3, or `prometheus-client` 0.26.0; OpenTelemetry (`opentelemetry` 0.33.1,
`opentelemetry-otlp` 0.33.1) behind a setting, off by default, as `conventions.md` 1.4 recommends **[W]** **[R]**.

| Series (prefix `kin_`) | Why |
|---|---|
| `smtp_sessions_total{listener,result}`, `smtp_messages_total{direction,result}` | Inbound health, refusals by reason |
| `queue_depth{state}`, `queue_oldest_seconds`, `delivery_attempts_total{result}` | A stuck relay shows here first |
| `jmap_requests_total{method,status}`, `request_duration_seconds` | API health |
| `push_connections{transport}` | EventSource and WebSocket load (R18, R20) |
| `cert_expiry_seconds{name}` | Let's Encrypt no longer emails about expiry (8.7) |
| `backup_last_success_timestamp`, `backup_bytes` | 8.3 |
| `bans_active`, `ratelimit_rejections_total{key}` | 6.1 |
| `db_pool_in_use`, `db_query_errors_total`, `blob_store_errors_total{op}` | Dependencies |
| `build_info{version,digest,schema}` | Which digest is running (5.12) |

### 8.6 Logs (O6)

JSON lines on stderr (`KIN_LOG_FORMAT=json`, the image default; `text` for development), collected by journald through Docker's `journald` driver (5.6). Fields: `ts`, `level`,
`target`, `msg`, `tenant`, `account` (internal id), `request_id`, `remote_ip` (truncated to /24 and /48 after
the retention window), `smtp_session`, `duration_ms`. Never message content, subjects, third-party addresses
beyond the envelope, keys or tokens (`conventions.md` 1.4) **[R]**. Transit records (envelope, size, peer, TLS
result) are kept 14 days by default and then deleted (6.3) **[A]**.

### 8.7 The status page (O7)

`https://<fqdn>/status`, behind an admin sign-in, and the same data as JSON for the admin API and for
monitoring. Run on demand, hourly for cheap checks and daily for the rest:

| Check | How | Severity |
|---|---|---|
| DNS records of every hosted domain | `mail.md` 6.3, through a validating resolver and the authoritative servers **[R]**; compared with `dns.json` | fail, warn, info as there |
| TLS | Expiry of every certificate Kin holds; chain; MTA-STS policy fetch; TLSA matches the live key | warn at 21 days, fail at 7 |
| Port 25 outbound | Connect to a well-known MX and read the `220` (`mail.md` 9.1 step 1) **[R]** | info in relay mode, fail in direct mode |
| Port 25 inbound | Cannot be proven from inside. The page asks the operator to send one message from an outside account and shows it arriving, with the client address Kin saw: a private or bridge address means the address path is wrong (`mail.md` 9.2) **[R]** | fail if never seen |
| PTR | Forward-confirmed reverse DNS of each egress address equals the EHLO name | fail in direct mode |
| Blocklists | Spamhaus through a Data Query Service key: the free public mirror is for "non-commercial use by small and medium sized organisations", and "Queries originating from large shared hosting environments are not accepted" **[W]**, which is where a cloud VM's resolver sits. Without a key the check is skipped and says so | warn or fail per list |
| Backups | Age of the last good backup and of the last good verify | fail after 48 hours |
| Version | Running digest, the newest signed release of the line, schema version | info |

Let's Encrypt ended its expiry emails on 4 June 2025 and recommends third-party monitoring; it also now offers a
`tlsserver` profile with 45-day certificates and a `shortlived` one of about 6 days, besides the 90-day
`classic` default **[W]**. Certificate monitoring is therefore Kin's job, and with TLSA `3 1 1` pinning (5.9)
renewals must keep the key (`mail.md` 6.2 note 1) **[R]**.

### 8.8 Alerts and a heartbeat (O8)

| Event | Default threshold **[A]** |
|---|---|
| Certificate expiry | 21 and 7 days |
| Backup or verify failed, or none for 48 hours | immediately |
| Queue older than 1 hour, or relay refusing | immediately |
| Disk above 80 percent, memory above 90 percent | 15 minutes |
| DNS drift, a blocklist listing, PTR mismatch | daily check |
| An upgrade failed and was rolled back | immediately |

Channels: mail to `admin_email` through the configured outbound path, a webhook (JSON, compatible with ntfy and
Slack-style incoming hooks), and a heartbeat URL called after each good backup and hourly, for a dead-man's
switch at an external monitor. A check inside the same provider cannot report that provider's outage (5.11).

### 8.9 The command surface

Inside the image, `kin`: `serve [--roles ...]`, `demo`, `healthcheck`, `host install`, `migrate --check`,
`backup create|list|verify`, `restore`, `storage migrate`, `doctor [mail|dns|tls|all] [--local]` (`--local`
skips every check that needs the internet, for CI, 5.13), `dns export
[--format zonefile|json|terraform]`, `version --json`. On the host, `kinctl` (written by `kin host install`):
`status`, `logs`, `upgrade [--to <digest>] [--dry-run]`, `rollback`, `setup-url`, `backup ...`,
`backup drill --identity <file>` (6.6), `db-move` (4.6) and `pg-upgrade`. Every command that changes state
writes an audit event (6.7).

### 8.10 Decisions in this section

| Decision | Recommendation | Strongest alternative | Why it loses |
|---|---|---|---|
| Health endpoints | `/livez` and `/readyz` with Kubernetes semantics, `/healthz` as an alias | One `/health` (the `cms` style in `conventions.md` 5.1) **[R]** | A balancer must not send mail to an instance that is alive but cannot store it (S10); one endpoint cannot say both |
| Metrics exposure | Loopback listener; scraped on the host or over a tailnet | `/metrics` on 443 behind a bearer token | One more public endpoint to protect, for data most small operators never scrape. Available by setting |
| Where update news comes from | The signed release manifest (I10) next to the image in GHCR, read by `kin-update.timer`: the same host the VM already pulls from | Mox's daily DNS TXT lookup **[W]** | Leaks a little less (a DNS query instead of an HTTPS request), but needs a DNSSEC-signed zone the project runs, and still needs the registry to fetch the update |
| Log format | The house stack (`tracing` with `tracing-subscriber`, stderr, no ANSI, structured fields) with its JSON formatter in the image, and the text formatter for local development. This differs from `conventions.md` 1.4 only in the formatter **[R]** | The text formatter everywhere, as `pvlt` does (`tracing_subscriber::fmt()`, `conventions.md` 1.2) **[R]** | The status page, `kinctl logs` filters and any log shipper need fields, not prose |

## 9. The recommendation

### 9.1 Default architecture per provider, and what it costs

What `tofu apply` creates with only the four required variables (layout (a), `tier = "single"`, 4.2):

| | DigitalOcean | AWS (`us-east-1` prices) | Azure (`eastus` prices) |
|---|---|---|---|
| VM | Basic Droplet `s-1vcpu-2gb`, named `mail.<domain>` (that name is the PTR) | EC2 `t4g.small` (ARM), IMDSv2 only, `cpu_credits = "standard"` | `Standard_B1ms`, encryption at host |
| OS | Ubuntu 24.04 LTS, Docker from the distribution, `unattended-upgrades` with reboot at 04:30 | same | same |
| Address | The Droplet's own IPv4 and an IPv6 /124; no Reserved IP | Elastic IP with `aws_eip_domain_name`; IPv6 from the subnet (no charge **[M]**) | Standard static IPv4 with `reverse_fqdn`; a Standard IPv6 address (the Retail Prices API lists no IPv6 meter under "IP Addresses" for `eastus` **[W]**) |
| State | 10 GiB Volume (LUKS) at `/var/lib/kin` | 30 GB gp3, `encrypted = true` | 32 GiB Standard SSD |
| Containers | `kin` (host network), `kith` hub (loopback), `postgres:18` (loopback), all pinned by digest | same | same |
| Blobs | Spaces bucket, per-bucket `readwrite` key | S3 bucket, instance role, public access blocked | Blob container, managed identity, shared keys off |
| Backups | Second Spaces bucket, versioned | Second S3 bucket, `PutObject`-only role, versioned | Second container, write-no-delete role, soft delete |
| Firewall | Cloud Firewall: 25, 465, 443, 80 | Security group: same | NSG: same |
| Admin | No SSH; optional Tailscale | Session Manager | run-command, serial console |
| DNS (when the zone is there) | DigitalOcean DNS; DKIM and MTA-STS id by a second apply or by paste | Route 53; Kin writes DKIM, TLSA and MTA-STS id through a role limited to those names | Azure DNS; the same through record-set roles |
| Outbound mail | A relay chosen in the wizard, on 2525 or an HTTPS API | SES prepared: identity, DKIM, MAIL FROM, `ses:SendRawEmail` on the role | A relay chosen in the wizard (ACS, or SES on 587) |
| Monitoring | Droplet metrics, 3 alerts, 1 uptime check with certificate alert | 3 CloudWatch alarms, SNS to `admin_email` | 2 metric alerts, an action group |
| **Monthly, default** | **$18.00** plus the relay ($0 on a free tier to $15) | **$20.07** | **$23.39** |
| **Monthly, `size = "micro"`** | **$12.00** plus the relay | **$13.94** | **$14.41** |

Line items and sources are in 4.2 (prices read 2026-11-22 **[W]**, sums mine). The AWS and Azure totals include a
$0.50 hosted zone, paid only when the zone is hosted at the provider (the module never creates one). Larger tiers, same variables:

| `tier` | DigitalOcean | AWS | Azure |
|---|---|---|---|
| `managed` (4.3) | $33.15 plus relay | $33.25 | $39.48 |
| `ha` on AWS, `multi` elsewhere (4.4) | `multi`: $56.15 with a single-node database; a real standby is $312 | `ha`: about $90 with Multi-AZ | `multi`: $75.34; a real standby is $326 |

Move between them with `tier` and the commands of 4.6; no move loses mail.

**Decisions in one place.**

| Decision | Recommendation | Section |
|---|---|---|
| Default layout | One VM, Compose, Postgres in a container, blobs in a bucket | 4.6 |
| Outbound mail | Relay by default; direct only after the provider lifts the block; an owned egress node for operators who will not accept a third-party reader | 2.5 |
| Public listener | `kin` alone, host networking, built-in ACME | 4.1 |
| Kith hub | Its own container on its own origin, `id.<domain>`, proxied by `kin`; the embedded hub only in `demo` | 4.1, 11 (K1) |
| Tool | Modules in the language both tools share; documentation leads with OpenTofu | 5.1 |
| Repository | `deploy/terraform/modules/{digitalocean,aws,azure}` with one interface and a provider-free `shared/dns-records` | 5.3 |
| Secrets | Made on the VM; platform identity on AWS and Azure; DigitalOcean's two unavoidable ones in user data | 5.5 |
| Image | The published container pulled by digest; Packer only for marketplace images | 5.7 |
| DNS | Terraform owns record names, Kin owns instance-derived values | 5.9 |
| Upgrades | Digest pins, signature check, pre-upgrade backup, automatic rollback, `auto_update = "patch"` | 5.12 |
| Testing | `fmt`, `validate`, `tflint`, `trivy config`, mocked `tofu test`, a QEMU first-boot test, nightly real applies | 5.13 |
| Isolation | Rootful Docker, non-root containers without capabilities, default seccomp | 6.2 |
| Admin access | No public SSH | 6.4 |
| Other paths | Plain Compose first, then PaaS templates and the DigitalOcean 1-Click; marketplaces after 1.0 | 7.1 |

### 9.2 The module interface

One interface for the three modules. "All" means the same name, type and meaning in each.

**Variables.**

| Variable | Type | Default | Where | Meaning |
|---|---|---|---|---|
| `domain` | string | required | all | The mail domain (`example.com`) |
| `admin_email` | string | required | all | Alerts, ACME account contact, SES notifications. Must not be at `domain` |
| `region` | string | required | all | Provider region or location |
| `size` | string | `"small"` | all | `micro` (1 GiB), `small` (2 GiB), `medium` (4 GiB), `large` (8 GiB), mapped per provider in `shared/sizes`: DigitalOcean `s-1vcpu-1gb`, `s-1vcpu-2gb`, `s-2vcpu-4gb`, `s-4vcpu-8gb`; AWS `t4g.micro` to `t4g.large`; Azure `Standard_B2pts_v2`, `Standard_B1ms`, `Standard_B2pls_v2`, `Standard_B2ps_v2`. Prices for `micro` to `medium` are in 3.1 to 3.3 **[W]**; the `large` rows are **[M]** |
| `tier` | string | `"single"` | all | `single`, `managed`, `ha` (AWS) or `multi` (DigitalOcean, Azure) |
| `hostname` | string | `"mail"` | all | The VM's label; FQDN `mail.<domain>`, which is also the EHLO name and the PTR |
| `identity_hostname` | string | `"id"` | all | The Kith hub's own origin (`kith.md` 5.1: "In production put the hub on its own origin") **[R]** |
| `usercontent_hostname` | string | `"u"` | all | The sandboxed origin for message HTML, previews and extension views (`cryptpad.md` 10.2 item 15, `jmap.md` 4.9) **[R]**. A separate registrable domain is better; a subdomain is the cheap default **[A]** |
| `manage_dns` | bool | `false` | all | Create records in an existing zone at the provider. The module never creates or deletes the zone |
| `dns_zone` | string | `domain` | all | Zone name, if different |
| `manage_apex_records` | bool | `true` | all, with `manage_dns` | Create the apex MX, SPF and DMARC; refused by a precondition if the zone already has its own (5.9) |
| `instance_dns_writes` | bool | `true` | AWS, Azure | Let Kin set DKIM, TLSA and MTA-STS id values in the record sets Terraform created (5.9) |
| `publish_instance_records` | bool | `manage_dns` | DigitalOcean (and AWS, Azure when `instance_dns_writes = false`) | Read `/.well-known/kin/dns.json` on a later apply and create those records |
| `set_reverse_dns` | bool | `manage_dns` | AWS, Azure | Set the PTR; needs the A record resolving first (2.1) |
| `dmarc_policy` | string | `"none"` | all | `none`, `quarantine` or `reject`. `none` with `rua` first, as `mail.md` 6.1 recommends **[R]**; the status page proposes the next step after 30 days |
| `outbound_mode` | string | `"relay"` | all | `relay` or `direct` (2.5). `direct` adds the address to SPF and refuses to apply unless the provider is known to allow port 25 for this account (the operator asserts it with `port25_unblocked = true`) |
| `prepare_relay` | string | `"ses"` on AWS, `"none"` elsewhere | AWS, Azure | `ses`, `acs` or `none`: create the relay's domain identity, DKIM and return-path records and the identity's send permission |
| `relay_host`, `relay_port` | string, number | `null` | all | Pre-fill the wizard; the credential is never a Terraform input |
| `blob_storage` | string | `"bucket"` | all | `bucket` or `disk` (4.6) |
| `backplane` | string | `"postgres"` | all; `"sqs"` on AWS in `ha` | Cross-instance push fan-out (S5, 4.7) |
| `kin_version` | string | the module's release | all | A version listed in the module's release manifest; resolves to digests for `kin`, `kith` and `postgres` |
| `kin_image` | string | `null` | all | Full image reference with digest, overriding `kin_version` (for testing) |
| `auto_update` | string | `"patch"` | all | `off`, `patch` or `minor` (5.12) |
| `backup_age_recipients` | list(string) | `[]` | all | age recipients for backups. Empty: the wizard's key ceremony (8.2) |
| `backup_url` | string | the module's second bucket | all | Another bucket, possibly at another provider |
| `backup_time`, `backup_retention_days` | string, number | `"03:15"`, `30` | all | Schedule and bucket lifecycle |
| `provider_snapshots` | bool | `false` | all | The provider's whole-disk backups as a second layer (5.11) |
| `reboot_time` | string | `"04:30"` | all | `Automatic-Reboot-Time` (6.2) |
| `ssh_allowed_cidrs` | list(string) | `[]` | all | Port 22 opens only for these |
| `ssh_public_keys` | list(string) | `[]` | all | Empty: an unusable key is attached (6.4) |
| `tailscale_auth_key` | string, sensitive | `null` | DigitalOcean | One-off, pre-approved key; joins the tailnet at first boot (6.4) |
| `enable_submission_587`, `enable_imap` | bool | `false` | all | Open 587 and 993; IMAP only matters for organisations that turned on the compliance or hosted mode (6) |
| `restrict_egress` | bool | `false` | all | Outbound limited to 443, 53, 123, the relay port, and 25 in direct mode (5.8) |
| `ipv6` | bool | `true` | all | AAAA for inbound; outbound mail stays on IPv4 (finding 5) |
| `data_volume_gb` | number | `10` DigitalOcean, `30` AWS, `32` Azure | all | |
| `alert_emails` | list(string) | `[admin_email]` | all | Provider alerts |
| `alert_webhook_url`, `heartbeat_url` | string | `null` | all | Kin's own alerts and dead-man's switch (8.8) |
| `deliver_secrets` | string | `"userdata"` | DigitalOcean | `userdata` or `manual` (5.5) |
| `tags` | map(string) | `{}` | all | Added to every resource that takes tags |
| `vpc_uuid`, `project_name` | string | `null` | DigitalOcean | Use an existing VPC or project |
| `vpc_id`, `subnet_id`, `availability_zone`, `architecture` | string | `null`, `null`, first zone, `"arm64"` | AWS | Existing network; `x86_64` switches to `t3` sizes |
| `resource_group_name`, `bastion_developer` | string, bool | `null`, `false` | Azure | Existing resource group; free Bastion Developer (6.4) |

**Outputs.**

| Output | Type | Meaning |
|---|---|---|
| `fqdn`, `web_url`, `identity_url` | string | `mail.example.com`, `https://mail.example.com`, `https://id.example.com` |
| `ipv4`, `ipv6` | string | The public addresses |
| `setup_url` | string, sensitive | The single-use first-run link (5.5) |
| `dns_records` | list(object) | `{ name, type, ttl, value, owner, status }`; `owner` is `terraform`, `instance` or `you`; `status` is `created`, `pending` or `publish` |
| `dns_zone_file` | string | The same list as a zone-file fragment, to paste at any DNS host |
| `dns_pending` | list(string) | Names whose values are still waiting for the instance |
| `reverse_dns` | object | `{ ipv4 = "mail.example.com", status = "set" \| "needs forward record" \| "automatic" }` |
| `outbound` | object | `{ mode, port25_outbound = "blocked by provider" \| "open", relay_prepared, note }` |
| `buckets` | object | `{ blobs, backups }` names |
| `admin_access` | string | The exact command: `aws ssm start-session --target i-...`, `az vm run-command invoke ...`, or the Tailscale name |
| `kin_image` | string | The pinned reference with digest |
| `cost_estimate_usd` | number | List price per month for the chosen size and tier at the module's release date, labelled as such **[A]** |
| `next_steps` | string | The text of 5.14 |

`tests/interface.tftest.hcl` runs the same assertions against all three modules with mocked providers, so the
interface cannot drift (5.13). Mocked providers need no credentials ("without creating infrastructure or
requiring credentials", Terraform 1.7.0 and later; OpenTofu has `mock_provider`, `mock_resource` and
`override_resource` too) **[W]**.

## 10. Requirements on the application and the image

Ids are referenced from the sections given. S1 to S12 are in 4.4 and are not repeated.

**Application.**

| # | Requirement | Why (section) |
|---|---|---|
| A1 | Memory budget: `kin` under 300 MB resident for one organisation of 25 mailboxes; the whole stack fits a 1 GiB VM (smallest) and is comfortable in 2 GiB (default). Sealed-by-default accounts move search to the client, which helps | 0, 4.2 |
| A2 | One public-URL setting drives every absolute URL: JMAP session URLs, the OIDC issuer and redirect URIs, ACME names | `product.md` 2.5 item 4, `jmap.md` 10.1, `kith.md` 5.3 |
| A3 | Built-in ACME: HTTP-01 and TLS-ALPN-01; certificates for the FQDN, the identity and user-content hosts, and `mta-sts.<domain>` only for domains whose ownership is verified; key reuse across renewals (TLSA `3 1 1`); profile selectable, `classic` by default; account and certificates in Postgres or the bucket (S2). `instant-acme` 0.8.5 and `rustls-acme` 0.15.4 are current **[W]** | 4.1, 8.7 |
| A4 | Listeners 25, 465, 443, 80 (587, 993 by setting) on the host network; refuses to run as uid 0; on `EACCES` for a low port the error names `net.ipv4.ip_unprivileged_port_start` | 4.1, 6.2 |
| A5 | Client-address sanity: in `direct` mode, peers from private or bridge ranges switch off IP-based policy and raise an alert; PROXY protocol v2 only from `trusted_proxies` | `mail.md` 9.2, S7 |
| A6 | Outbound transports: SMTP to a relay on any port with implicit TLS or STARTTLS (2525, 2587, 2465 for DigitalOcean); the SES v2 API signed with the instance role; the ACS Email API with the managed identity **[M]**; mutual-TLS submission to an owned egress node; `direct` | 1, 2.5 |
| A7 | Secrets: every secret setting has a `*_FILE` form; missing secrets are generated at first boot into `/var/lib/kin/secrets` (mode 0600); none is ever logged; DKIM private keys are stored under a key-encryption key from a file, KMS or Key Vault | 5.5, `mail.md` 9.2 |
| A8 | Handlers independent of transport: request to response, message to acknowledgement, tick to done, so a serverless adapter is a wrapper | 4.5 |
| A9 | Inherited listening sockets (`LISTEN_FDS`; `listenfd` 1.0.2 **[W]**), `sd_notify` readiness (`sd-notify` 0.5.0 **[W]**), drain on SIGTERM (S9) | 4.5, 6.2 |
| A10 | No io_uring: Docker's default seccomp profile blocks it **[W]**; Tokio's default driver is fine | 6.2 |
| A11 | Memory hygiene: `zeroize`, `mlock` within `RLIMIT_MEMLOCK`, a start-up warning when core dumps or unencrypted disk swap are enabled, no content in logs | 6.2, 6.3 |
| A12 | Platform identities for storage and mail: IMDSv2 role on AWS, managed identity on Azure, a key file only on DigitalOcean; `object_store` 0.14.2 with `aws`, `azure`, `fs` | 3.4, 5.10 |
| A13 | Publishes `/.well-known/kin/dns.json` for the primary domain (public data only); optional DNS writers for Route 53, Azure DNS and DigitalOcean that only upsert values in record sets that already exist | 5.9 |
| A14 | Rate limits and bans in Postgres, IPv6 by /64, unban and allow list, audit events | 6.1 |
| A15 | Migrations forward-only under a lock, `set_ignore_missing(true)` on the sqlx migrator, a `schema_min_binary` marker, `kin migrate --check`, expand-switch-contract over three releases | 5.12, 8.4 |
| A16 | Writes only to `/var/lib/kin` and `/tmp`, so the root filesystem can be read-only | 6.2 |
| A17 | Keepalive at most every 30 seconds on EventSource and WebSocket: a Network Load Balancer's TCP idle timeout defaults to 350 seconds and is fixed at 350 on TLS listeners (`scratch-realtime/dl/aws-nlb-idle.md`, a copy of the AWS page) **[R]**; DigitalOcean's balancer times out idle HTTP after 60 seconds by default and WebSockets after one hour **[W]** | 4.4 |
| A18 | The setup token arrives as a SHA-256 only, is single-use and expires 72 hours after first boot | 5.5 |
| A19 | The wizard, the status page and `kin doctor` of section 8, with JSON output from the same code | 8.2, 8.7 |

**Image.**

| # | Requirement | Why |
|---|---|---|
| I1 | `linux/amd64` and `linux/arm64`: the default AWS size and Azure's cheapest are ARM | 3.2, 3.3, `conventions.md` D2 |
| I2 | `gcr.io/distroless/cc-debian13:nonroot` base pinned by digest; cosign keyless signature on the index digest, SBOM, provenance | `conventions.md` D4, D15; 5.12 |
| I3 | `HEALTHCHECK` through `kin healthcheck`, which calls `/livez` | `conventions.md` D7; 8.1 |
| I4 | The web client is inside the binary; nothing is downloaded at first start | `conventions.md` D9, `product.md` 2.5 item 8 |
| I5 | `kin host install` writes `compose.yaml` (6.2), `kin.service`, `kin-backup.timer`, `kin-update.timer` and `kinctl` onto the host, idempotently, matching the image version; `--uninstall` removes them and nothing else | 5.6, 7.8 |
| I6 | The command surface of 8.9 | 8 |
| I7 | Each release names the digests of `postgres` and `kith` it was tested with; Postgres 18 with its volume at `/var/lib/postgresql` | `conventions.md` D13 |
| I8 | A Kith hub image, `ghcr.io/cartercole/kith`, exists before the first production release; until then the hub is embedded and the deployment is labelled preview | `conventions.md` D17, `kith.md` decision 8 |
| I9 | `demo` listens on no mail port, refuses custom domains and opens no outbound connection | `product.md` M0 and risk 8 |
| I10 | A machine-readable release manifest per release: version, the three digests, schema range, `rollback_safe`, minimum module version. The module and `kinctl upgrade` read it | 5.12, 8.4 |
| I11 | OCI labels `org.opencontainers.image.{version,revision,source}`; `kin version --json` prints version, digest and schema range | 5.12 |

**Operations** (section 8): O1 health and readiness; O2 the wizard; O3 backup and restore; O4 upgrade and
rollback; O5 metrics; O6 logs; O7 the status page; O8 alerts and heartbeat.

## 11. Risks, assumptions and open questions

### 11.1 Risks

| # | Risk | Effect | Mitigation |
|---|---|---|---|
| K1 | The Kith hub is one process with SQLite, in-memory sign-in flows and keys in files (`kith.md` 9.1 item 3) **[R]** | No `ha` tier for sign-in; a hub restart drops sign-ins in progress; its directory must be in every backup | One hub per deployment; S12; Kith roadmap item R11, a Postgres store (`kith.md` 9.2) **[R]** |
| K2 | Providers keep tightening SMTP (DigitalOcean added 465 and 587 in March 2025, 2.1) | A working relay port could close | Relay over HTTPS APIs as well as SMTP; the status page tests the path daily |
| K3 | A relay reads all outbound plaintext, which sits badly with R14 | Privacy promise weaker than it sounds | Say so in the wizard; offer the egress node (2.5) |
| K4 | On DigitalOcean two secrets are in state and in the metadata service for the Droplet's life | A state leak exposes the bucket key | OpenTofu state encryption, `deliver_secrets = "manual"`, rotation through the wizard (5.5) |
| K5 | DigitalOcean stops standby nodes for new Standard Edition clusters on 30 November 2026 **[W]** | HA on DigitalOcean costs $271.50 a month for the database alone | Name the tier `multi` there and say what it does not cover (4.4) |
| K6 | SES starts in a sandbox; ACS allows 100 messages an hour on a custom domain **[W]** | First real sends fail or stall | The wizard checks the relay's state and shows the request link |
| K7 | Third-party templates drift and lose the client address (7.6) | Abuse controls silently off | Kin's own templates, and the first-start address check (8.7) |
| K8 | `instance_dns_writes` and `ignore_changes` split record ownership between Terraform and Kin | Confusing drift reports; a wrong policy could let Kin touch other records | Record names fixed in IAM conditions and record-set role scopes; tests assert the policy documents (5.13) |
| K9 | Certificate lifetimes keep shrinking (45 days on `tlsserver`, at most 47 days announced) **[W]** | Any ACME failure becomes an outage sooner | Renewal at a third of the lifetime, alerts at 21 and 7 days, external certificate monitoring (8.7) |
| K10 | Nothing here was applied on a real account | Unknown unknowns in quotas, timing, cloud-init | The QEMU first-boot test and nightly real applies (5.13) before the modules are called stable |

### 11.2 Assumptions

- Sizing: one organisation, 25 mailboxes, 20 GB of blobs, 5 GB of database, 5,000 outbound messages a month,
  under 100 GB of egress (0).
- Kin's memory use is a budget (A1), not a measurement.
- List prices in USD, `us-east-1` and `eastus`, read 2026-11-22; taxes, credits and reserved pricing ignored.
- Ubuntu 24.04 on all three, Docker from the distribution.
- The image names `ghcr.io/cartercole/kin` and `ghcr.io/cartercole/kith` (`conventions.md` D1, D17).
- Module repository `github.com/CarterCole/kin`, path `deploy/terraform` (5.3).

### 11.3 Questions only the owner can answer

1. Will there be a hosted Kin service? It changes three things here: the Terraform BUSL clause could matter if
   that service embeds Terraform (5.1), Spamhaus's free tier does not cover commercial use (8.7), and
   marketplace listings become worth their cost (7.3).
2. The Kith hub in production: its own container on `id.<domain>` (this report, `conventions.md` D17), or
   embedded in `kin` (`kith.md` decision 8)?
3. Should the wizard name a default relay, or present a neutral list? Every relay reads the mail it sends.
4. Is an egress-node module (Hetzner or OVH) worth building as a fourth module?
5. `auto_update = "patch"`: may a server update itself by default?
6. User content on a subdomain (`u.<domain>`) or on a separate registrable domain, as the large providers do?
7. Is Tailscale acceptable as the recommended admin path on DigitalOcean, given it is a third-party
   coordination service?

### 11.4 Needs more research

1. What an Azure Container Apps TCP app does with a connection that arrives at zero replicas (4.5).
2. ACS Email through the REST API with a managed identity, which would remove the Entra application secret (A6).
3. Whether DigitalOcean encrypts a Droplet's boot disk at rest (6.5), and whether its metadata `tags/` reflect
   tag changes without a reboot (5.12; the fallback is a desired-version object in the bucket).
4. Whether a Droplet created without SSH keys still gets an emailed root password (6.4).
5. Running the official Postgres image directly as uid 999 with a read-only root (6.2).
6. Which Ubuntu release first ships Docker Engine 29.5 or later (rootless with host networking, 6.2).
7. DKIM signing through AWS KMS and Azure Key Vault: RSA works through their sign APIs **[M]**; Ed25519
   support in either is unchecked.

## 12. Sources

All fetched 2026-11-22 in this session, by me or by the agent whose drafts sections 0 to 5.13 are. **[W]** in
the text refers to these. Local copies are under `scratch-cloud/dl`, `dl2` and `dl3`.

**Mail policy and addresses (section 2).**
DigitalOcean: `docs.digitalocean.com/support/why-is-smtp-blocked/`; `.../products/droplets/details/limits/`,
`.../features/`, `.../pricing/`; `.../release-notes/droplets/`;
`ideas.digitalocean.com/documentation/p/release-note-smtp-ports-465-and-587-are-now-blocked-on-droplets`;
`.../products/networking/{dns,ipv6,reserved-ips,load-balancers,firewalls,vpc}/details/{features,limits,pricing}/`;
community questions on SMTP restrictions (`www.digitalocean.com/community/questions/...`); the IceWarp catalogue
page `docs.digitalocean.com/products/marketplace/catalog/icewarp/`.
AWS: `docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-resource-limits.html`;
`repost.aws/knowledge-center/ec2-port-25-throttle` and `.../lightsail-port-25-throttle`;
`docs.aws.amazon.com/AWSEC2/latest/UserGuide/elastic-ip-addresses-eip.html`;
`docs.aws.amazon.com/vpc/latest/userguide/vpc-eips.html`; the Lightsail networking FAQ;
`docs.aws.amazon.com/Route53/latest/DeveloperGuide/ResourceRecordTypes.html`.
Azure: `learn.microsoft.com/en-us/azure/virtual-network/troubleshoot-outbound-smtp-connectivity`;
`.../azure/dns/dns-reverse-dns-for-azure-services`; `.../azure/dns/dnssec`; `.../azure/dns/dns-zones-records`;
`.../azure/virtual-network/ip-services/default-outbound-access`.
Others: `docs.hetzner.com/cloud/servers/faq/`; `techdocs.akamai.com/cloud-computing/docs/send-email`;
`docs.vultr.com/support/products/compute/why-is-smtp-blocked`; OVHcloud anti-spam best practices
(`help.ovhcloud.com/csm/en-dedicated-servers-antispam-best-practices`); Scaleway
`www.scaleway.com/en/docs/instances/how-to/send-emails-from-your-instance/` (blocked by a bot check).
Spamhaus: `www.spamhaus.org/organization/dnsblusage/`.

**Container platforms and serverless (2.2, 4.5).**
`docs.digitalocean.com/products/app-platform/details/{limits,pricing}/`;
`docs.aws.amazon.com/apprunner/latest/dg/what-is-apprunner.html`;
`docs.aws.amazon.com/AmazonECS/latest/developerguide/express-service-overview.html`;
`docs.aws.amazon.com/lightsail/latest/userguide/amazon-lightsail-container-services.html`;
`learn.microsoft.com/en-us/azure/container-apps/{ingress-overview,ingress-how-to,networking,scale-app}`;
`docs.fly.io/llms.txt`, `docs.fly.io/launch/autostop-autostart`, `docs.fly.io/about/pricing`,
`community.fly.io/t/inbound-smtp-server-ports-25-465-587-on-a-fly-app/28000`,
`community.fly.io/t/outbound-port-25-direct-to-mx-smtp-blocked-by-default-on-new-accounts/28537`;
`docs.railway.com/networking/tcp-proxy.md`, `.../outbound-networking.md`; `render.com/docs/web-services.md`,
`.../private-services.md`; Lambda: `docs.aws.amazon.com/lambda/latest/dg/{gettingstarted-limits,
configuration-response-streaming,durable-functions,lambda-managed-instances,web-functions,web-functions-http,
microvms,microvms-networking,microvms-launching}.html`; the Web Functions runtime page and the Managed
Instances Rust page as copied by the hosting agent (`scratch-hosting/txt/doc-web-functions-runtimes.txt`,
`doc-lambda-managed-instances-rust.txt`) **[R]**.

**Relays (2.5).** `docs.aws.amazon.com/ses/latest/dg/{smtp-connect,request-production-access,
send-email-authentication-dkim-bring-your-own,mail-from}.html`;
`learn.microsoft.com/en-us/azure/communication-services/concepts/service-limits`;
`.../quickstarts/email/send-email-smtp/smtp-authentication`;
`postmarkapp.com/developer/user-guide/send-email-with-smtp`;
`documentation.mailgun.com/docs/mailgun/user-manual/sending-messages/send-smtp`; the relays' pricing pages.

**Prices (3, 4, 9).** The AWS Price List bulk API (`pricing.us-east-1.amazonaws.com/offers/v1.0/aws/<service>/
current/us-east-1/index.json` for EC2, EBS, RDS, S3, ELB, Lightsail, Lambda, ECS, EKS, API Gateway, SES,
Route 53, CloudWatch, Secrets Manager, Systems Manager, KMS, VPC, data transfer); the Azure Retail Prices API
(`prices.azure.com/api/retail/prices`); `www.digitalocean.com/pricing` and the `docs.digitalocean.com/products/
*/details/pricing/` pages for Droplets, Managed PostgreSQL, Spaces, Volumes, Backups, Snapshots, App Platform,
Kubernetes, Monitoring, Uptime, Secrets Manager, Container Registry and bandwidth;
`docs.digitalocean.com/release-notes/upcoming/dbaas-plan-changes/`;
`learn.microsoft.com/en-us/azure/postgresql/flexible-server/concepts-high-availability`.

**DigitalOcean operations.** `docs.digitalocean.com/products/spaces/{how-to/manage-access,reference/
s3-compatibility,reference/terraform-backend,how-to/configure-bucket-policies}/`;
`.../support/how-do-i-back-up-spaces-buckets/`; `.../products/droplets/how-to/{connect-with-console,
access-metadata,provide-user-data,resize}/`; `.../products/droplets/details/private-droplets/`;
`.../products/secrets-manager/` (overview, limits, pricing); `.../products/microvms/`;
`docs.digitalocean.com/reference/api/scopes/`; `docs.digitalocean.com/llms.txt` (DDoS protection entry);
`raw.githubusercontent.com/digitalocean/marketplace-partners/master/README.md`.

**Terraform and OpenTofu (5).** `raw.githubusercontent.com/hashicorp/terraform/main/LICENSE`;
`.../opentofu/opentofu/main/LICENSE`; the 1.17 and 1.13 changelogs; `opentofu.org/docs/intro/whats-new/`,
`opentofu.org/faq/`, `opentofu.org/docs/language/state/encryption/`,
`.../ephemerality/{ephemeral-resources,write-only-attributes}/`, `.../settings/backends/s3/`;
`developer.hashicorp.com/terraform/language/{manage-sensitive-data/ephemeral,backend/s3}`;
`developer.hashicorp.com/terraform/language/tests/mocking` (via `hashicorp/web-unified-docs`);
`raw.githubusercontent.com/opentofu/opentofu/main/website/docs/cli/commands/test/index.mdx`; provider
licences and registry metadata (`registry.terraform.io/v1/providers/<ns>/<name>`) for digitalocean, aws,
azurerm, random, cloudinit, http, tls, time, local, azapi, hcloud, sops and cloudflare (5.29.0, 2026-11-11);
provider documentation: AWS `instance`, `eip_domain_name`, `db_instance`, `ssm_parameter`,
`secretsmanager_secret_version`; azurerm `public_ip`, `postgresql_flexible_server`, `key_vault_secret`;
DigitalOcean `droplet`, `record`, `spaces_key`, `spaces_bucket`, `database_cluster`, `database_firewall`,
`uptime_check`, `monitor_alert`, provider index; `random` ephemeral `password`; `http` data source
(`raw.githubusercontent.com/hashicorp/terraform-provider-http/main/docs/data-sources/http.md`). Release feeds
on GitHub for Terraform, OpenTofu, tflint, Trivy, Checkov, Terratest, Packer, SOPS and age.

**DNS permissions (5.9).** `docs.aws.amazon.com/Route53/latest/DeveloperGuide/specifying-rrset-conditions.html`;
`learn.microsoft.com/en-us/azure/dns/dns-protect-zones-recordsets`.

**Docker and the host (4.1, 5.6, 6.2).** `docs.docker.com/engine/security/`;
`docs.docker.com/engine/release-notes/20.10/` (moby#41030); `docs.docker.com/engine/daemon/ipv6/`;
`docs.docker.com/engine/network/packet-filtering-firewalls/`; from `github.com/docker/docs`:
`content/manuals/engine/security/{seccomp.md,userns-remap.md,rootless/_index.md,rootless/tips.md,
rootless/troubleshoot.md}`; `documentation.ubuntu.com/server/how-to/software/automatic-updates/`.

**Security services (6).** `docs.aws.amazon.com/systems-manager/latest/userguide/{ami-preinstalled-agent,
session-manager-prerequisites}.html`; `docs.aws.amazon.com/ebs/latest/userguide/encryption-by-default.html`;
`docs.aws.amazon.com/waf/latest/developerguide/ddos-standard-summary.html`;
`docs.aws.amazon.com/awscloudtrail/latest/userguide/view-cloudtrail-events.html`;
`learn.microsoft.com/en-us/azure/virtual-machines/{disk-encryption,disk-encryption-overview}`;
`learn.microsoft.com/en-us/azure/bastion/bastion-sku-comparison`;
`learn.microsoft.com/en-us/azure/ddos-protection/ddos-protection-overview`;
`learn.microsoft.com/en-us/azure/azure-monitor/platform/activity-log`;
`learn.microsoft.com/en-us/entra/identity/devices/howto-vm-sign-in-azure-ad-linux`; `tailscale.com/pricing`;
`github.com/wal-g/wal-g` (`docs/README.md`, latest release v3.0.10, `LICENSE.md`).

**Certificates, health, crates (8).** `letsencrypt.org/2025/01/22/ending-expiration-emails/`;
`letsencrypt.org/docs/profiles/`; `letsencrypt.org/docs/rate-limits/`;
`kubernetes.io/docs/reference/using-api/health-checks/`;
`raw.githubusercontent.com/launchbadge/sqlx/main/sqlx-core/src/migrate/migrator.rs` (sqlx 0.9.1); the crates.io
sparse index (`index.crates.io`) for `metrics`, `metrics-exporter-prometheus`, `prometheus-client`,
`opentelemetry`, `opentelemetry-otlp`, `age`, `sd-notify`, `listenfd`, `governor`, `instant-acme`,
`rustls-acme`, `object_store`, `opendal`, `tracing-subscriber`, `sqlx`.

**Other easy paths and peer projects (7).** Marketplaces:
`docs.aws.amazon.com/marketplace/latest/userguide/{ami-products,product-and-ami-policies,
seller-registration-process}.html`;
`docs.aws.amazon.com/lightsail/latest/userguide/compare-options-choose-lightsail-instance-image.html`;
`learn.microsoft.com/en-us/partner-center/marketplace-offers/marketplace-virtual-machines`. Platforms:
`github.com/coollabsio/coolify` (`README.md`, `LICENSE`, `templates/compose/stalwart.yaml` on `v4.x`);
`github.com/Dokploy/dokploy` (`LICENSE.MD`) and `github.com/Dokploy/templates` (`README.md`,
`blueprints/stalwart/`); `github.com/caprover/caprover` (`LICENSE`) and `github.com/caprover/one-click-apps`
(`README.md`, `public/v4/apps/stalwart.yml`); `github.com/NixOS/nixpkgs` (`nixos/modules/module-list.nix`,
`nixos/modules/services/mail/stalwart.nix`). Peers: mailcow documentation (`mailcow-dockerized-docs`:
prerequisites, install, backup, update); `github.com/mjl-/mox` README; `github.com/mail-in-a-box/mailinabox`
README; `github.com/nextcloud/all-in-one` readme; `github.com/stalwartlabs/stalwart` README, Dockerfile and
`install.sh`; GitHub API probes for Helm chart repositories.

**Sibling reports read [R].** `requirements.md`; `conventions.md` 1.4, 2.5, 5, 6; `kith.md` 0, 5, 9, 10;
`mail.md` 5.8 to 6.3, 9, 10; `product.md` 2.3 to 3.2, 12, 13; `inspiration.md` 3.1, 3.2, 3.5 to 3.7, 4.5,
4.6; `cryptpad.md` 6.2, 6.3, 8; `jmap.md` 10, 11; `e2ee.md` 1, 6.1, 6.10 and its requirement table
(final, read at the end of this session; it in turn cites this report's 2.5, 3.1 and 5.5, consistently);
drafts of `storage.md` (`scratch-storage/part1.md`, `part2.md`), which may change before that report is final;
the draft `e2ee.md` parts in `scratch-e2ee/` where the final report says the same. `hosting.md`, `dns.md`,
`realtime.md` and the other reports in progress were not available when this was written; section 4.5 defers
to `hosting.md` for hosting modes.
