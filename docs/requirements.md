# Owner requirements

The owner's messages, verbatim and in the order received on 2026-11-22. Spelling is
theirs. Everything under "Reading" is an interpretation, not the owner's words.

## Message 1 (the kickoff)

> ok we are gonna make our own open source google suite of apps from the most important
> and used to least important https://www.zoho.com/mail/ is another inspiration.
> https://www.zoho.com/mail/mailsuite-apps.html?src=mpd-menu
>
> 1) support your dns (you point at us, dns verification and setup check)
> 2) use all the latest standards and make it modern https://www.rfc-editor.org/info/rfc8621/
> 3) be sure we block trackign pixes calling out unles they approve
> 4) documents like pdfs and folders wth share mechanics
> 5) calendar, todo, contacts, notes
>
> i think we perfer rust compiled to wasm and maybe we have postgres backend storage or
> s3 bucket? then email is like json and the folder is the address it came into but we
> probally want some binary format, we also want to use kith for all the permissions tree
> and delegation and stuff https://github.com/CarterCole/kith
>
> fast modern, skinable and extendable open source alternative with a good api

## Message 2

> it should also publish a docker image so its easy for people to startup and run or play with

## Message 3

> it should be easy to deploy to the cloud and be as cheap,easy as possible while stll
> secure https://docs.digitalocean.com/products/ is a target as well as aws, azure,
> deploy with terraform

## Message 4

> https://nextcloud.com/ is another thing to crib off of

## Message 5

> more inspo https://www.hey.com/apps/ https://mailcow.email/

## Message 6

> can we use something like google wave for realtime document collaboration? or is there
> a better more modern solution?

## Message 7

> E2e encryption so server doesnt have anything decoded. (its a setting allow hooks for
> orgs to turn it on if they want so they can do compliance logging or such)

## Message 8

> Cryptpad can also give inspiration for the end to end

## Message 9

> we also want like app mainfests and offline support that can sync and resolve diff once
> back online

## Message 10

> verision history tracking perhaps through something like git

## Message 11

> or like aws queues or amqp queues to fan out the messages into websockets

## Message 12

> i also like graphql a lot because api kinda comes for free

## Message 13

> or server sent events? they just extended how long lambdas can run. serverless is an advantage

## Message 14

> or perhaps it has modes / diffrent hosting techniqes

## Reading

| # | Requirement | Notes |
|---|-------------|-------|
| R1 | An open-source suite, built app by app from most used to least used | Mail first. Inspirations: Google Workspace, Zoho Mail suite, Nextcloud, HEY, Mailcow |
| R2 | Custom domains: the customer points DNS at us; we verify ownership and check the setup | Mailcow's DNS check dialog is the nearest existing thing |
| R3 | Latest standards, modern | JMAP (RFC 8620, RFC 8621) is the primary protocol |
| R4 | Tracking pixels and remote content never call out unless the user approves | An enforced guarantee, not best effort |
| R5 | Documents such as PDFs, and folders, with sharing mechanics | |
| R6 | Calendar, to-do, contacts, notes | |
| R7 | Rust; the web client is Rust compiled to WASM | |
| R8 | Storage: Postgres and/or an S3-compatible bucket | An email is a JSON-like document in a binary format; its default folder is the address it came in to |
| R9 | Kith handles the permissions tree, sharing and delegation | https://github.com/CarterCole/kith, v0.3.0, Apache-2.0 |
| R10 | Fast, modern, skinnable, extendable, with a good API | |
| R11 | Publishes a Docker image that is easy to start and play with | |
| R12 | Easy, cheap and secure cloud deployment with Terraform | Targets: DigitalOcean, AWS, Azure |
| R13 | Realtime document collaboration | "Something like Google Wave", or a better modern solution |
| R14 | End-to-end encryption: the server has nothing decoded | A setting. Orgs get hooks to turn access on for compliance logging and the like. Reading: sealed by default; an org can opt in to decoding. Unconfirmed. CryptPad is a named inspiration (AGPL-3.0: ideas, not code) |
| R15 | App manifests | Reading: installable web-app manifests, one per app, as HEY's apps install. Possibly also a manifest that declares each app or plugin to the suite. Unconfirmed |
| R16 | Offline support that syncs and resolves differences once back online | With R14 the server cannot merge sealed data, so merging happens on the client |
| R17 | Version history, "perhaps through something like git" | Reading: content-addressed snapshots with parent links, for files and documents at least. Whether it is git itself, a git-like signed DAG, or CRDT history is open |
| R18 | Realtime fan-out to WebSockets through a message bus, "like aws queues or amqp queues" | Reading: a pluggable backplane between server instances. The default must need no extra service (R12: cheap and easy); AMQP and AWS SNS/SQS are adapters |
| R20 | Server-sent events as a realtime transport; serverless hosting is an advantage | SSE is JMAP's standard push channel. The owner says AWS recently extended how long Lambda functions can run: unverified |
| R21 | Hosting modes: "perhaps it has modes / diffrent hosting techniqes" | Reading: one codebase and one image, several hosting modes (single box, cluster, serverless), with the same handlers behind different adapters |
| R19 | GraphQL, "because api kinda comes for free" | Reading: a GraphQL surface beside JMAP (R3), both generated from one definition of each data type. Kith's policy actions are already GraphQL-shaped. Sealed data (R14) limits what a server-side resolver can return |

## Decisions the owner confirmed (2026-11-22, answering questions)

| Question | Answer |
|----------|--------|
| What new accounts get by default | **Sealed by default.** The server stores only ciphertext. An org can switch on a visible compliance key or a hosted mode to get server-side search, compliance logging and IMAP. |
| Licence | **Apache-2.0**, as Kith and pvlt. AGPL crates (sieve-rs, Stalwart's crates) are out; Kin writes its own Sieve engine. |
| Git | **Commit locally as the work progresses. Never push.** |
| Editors | **JavaScript editor islands are fine**: ProseMirror via Tiptap and PDF.js, sandboxed inside the Rust/WASM app. Everything else stays Rust/WASM, including the CRDT and sync core (yrs). |
| Hosted service or self-hosted | **Hosted multi-tenant service first.** Customers point their domains at the operator's servers. Prioritise multi-tenancy, the operator's DNS zone (delegated records), Domain Connect, abuse handling and the serverless modes. The Docker image (R11) and Terraform (R12) still ship. |
| How sealed | **From and Subject are sealed too.** The server sees envelope routing, sizes, dates and flags; search and previews happen on the user's devices. |
| Recovery | **Data is gone** when every device is lost, there is no recovery kit and the org enabled no org recovery reader. Sign-up pushes a recovery kit; orgs can add a recovery reader. |
| Identity hub | **The live CarterTech hub, https://accounts.cartercole.net** (not .com, which only redirects to cartercole.com). Kin signs in through it as an OIDC client. Its passkeys use RP ID accounts.cartercole.net, which can never change; the hub already stores an RP ID per device, so later passkeys can be bound more broadly (kith-changes.md K5). |
| Per-object shares | **Stored by Kith itself as grants** (owner's answer). Kith becomes the single source of who can do what on each object: folders, files, mailboxes, calendars, address books, documents. Kin stores no share rows. This moves Kith's grant store, resource parents and delegated administration (spec §10) into the first phase. |
| Domains, embedding and tenant hubs | Owner, verbatim: "oh then mail.cartercole.net or apps.cartercole.net. we are gonna want to support embeding and they should use their own domains they wlll make their own hubs that the cartertech account signs". Reading: the hosted Kin app runs at mail.cartercole.net or apps.cartercole.net (same registrable domain as the hub, so passkeys can cover both). Customers use their own domains for mail and for the web app, and Kin can be embedded in other sites. Each customer runs its own Kith hub on its own domain, certified (signed) by the CarterTech organisation identity; Kin trusts any hub the CarterTech root has signed. |
| Tenant hubs: who runs them | **CarterTech hosts them**: one hub process serves many tenant hubs, each on the tenant's own domain; a tenant can later move its hub to its own servers (kith-changes.md K25 is needed before the hosted service opens). |
| Revocation bound | **120 seconds**: Kin may honour a revoked grant for at most 120 s after the hub records the revocation, then fails closed if it falls further behind (kith-grants.md §11.9, §11.10). |
| Cross-tenant sharing | **On by default; each tenant admin can restrict it** to allowed domains or turn it off. |
| Passkey RP ID for new passkeys | **cartercole.net**, so the hosted apps (apps. or mail.cartercole.net) can sign in and unlock with one passkey. Existing passkeys keep accounts.cartercole.net. Consequence: user content is never served from cartercole.net; it gets its own registrable domain. |
| How sealed data is unlocked | Owner: "dont we use a kith id and we are gona encrypt a version for each device registered?" **Yes: per-device keys, no passkey PRF unlock.** Each registered Kith device (each browser too) holds its own X25519 key; content is sealed once per object and the account ring is wrapped to every device's key. The passkey only signs in and approves adding a device, and the hub checks the origin of every assertion, so binding passkeys to cartercole.net is safe and the ~25 existing cartercole.net sites stay where they are. A new device gets the ring from an existing device, the recovery kit or an org recovery reader. |
| Encryption per device, like Signal | Owner: "i think it should work like signal and encrypt per device. wont they get the wrapped email root and can decode all of them?" and "and then like each audit cert gets a copy too". **Supersedes the account-ring design** in the row above and in e2ee.md (which sealed once per person to an epoch key). Each object is encrypted once; its key is wrapped separately to every recipient key: each registered device of each person with access, the recovery kit, an org recovery reader, and **each audit (compliance) cert the org enabled**. There is no account-wide root key. A device reads only what was wrapped to it (a phone may keep only recent mail). Removing a device or cert stops new wraps and deletes its wraps. Devices rotate their keys. Audit certs are visible to members, added only by signed org policy, and get older mail only under a higher quorum. Shared data uses per-device group keys with a new epoch on removal. New-device history: owner, verbatim: "allow the device adding procedure to sync the old history optionally". **Adding a device offers an optional history sync**: none, recent (for example the last 90 days) or all. The approving device re-wraps the chosen objects' keys to the new device; the recovery kit can do it when no device is left. The server stores only the new wraps. |
| Per-device access scope | Owner, verbatim: "this is better too because i could delegate some device doesnt have access and it just doesnt get an encrypted copy of its own. The devices store their encrypted shared blobs so its not really duplicated data". **Each device can be given access to some containers and not others** (a work laptop gets work folders only, an agent device one mailbox, a phone recent mail). A device without access gets no key wrap, so it cannot decrypt. Content is stored once; each device with access holds only its own wrap (about 95 bytes). Server-side authorization also checks the device, which the session token identifies. Owner: "yes a session should be tied to a device even if its ephemeral": every session and access token names its device (Kith's `dev` claim, spec §3) and grant checks enforce the device's scope; the token should also be bound to the session key (DPoP, `cnf.jkt`) so a stolen token cannot be replayed from elsewhere. |
| Signing in on someone else's computer | Owner: "like i might log in from a random computer". **Temporary devices**: the browser tab makes a throwaway device key held in memory only; the user's phone (or another device) approves it by QR code with a scope and an expiry (for example read mail from the last 30 days, no admin, 2 hours) and wraps only those keys to it; the session names the temporary device, so grant checks hold it to that scope and audit shows who approved it; signing out, closing the tab or the expiry revokes it and wipes the keys. Builds on Kith's phone sign-in (spec §7.15). |
| CarterTech as a PKI root | Owner: "we want cartertech org to be like a pki root and delegate to the other orgs". The CarterTech org identity is the root; it charters tenant orgs (kith-grants.md §11.2). Charters must have what a PKI certificate has: name constraints (the domains a tenant may use, already in §11.2), allowed uses (`may`, already there), **an expiry and renewal**, **a path-length limit**, revocation (already, via the revocation chain), and **sub-delegation**: a chartered org may charter its own sub-orgs within its own constraints, as the root may charter intermediates. |
| Shared mailbox rekey gap | After a removal, mail to a shared mailbox is **deferred** (451) until a remaining member's device issues a new key; nothing is sealed to a key the removed member holds. |
| Tenant org keys on the hosted service | Owner, verbatim: "make it optional for the user at setup and warn them". **At tenant setup the admin chooses** whether only the company's admins hold the org keys (CarterTech cannot take over its sharing; losing them and the recovery key strands it) or CarterTech also keeps a recovery share (easier recovery, but a way into the company's sharing). Both choices come with that warning. |
| Admin rights over shared mailboxes | **Only mailboxes they are added to.** Managing membership takes the org key; reading takes a grant. |
| Delegation | **Send-as only for now.** Reading and filing another person's mail comes later. |
| Kith changes | First answer: Kin carries its own crates. **Superseded minutes later: "actually can you do kith work first".** The Kith changes Kin depends on are made in the Kith repository first, in a separate worktree and branch. Never touch the main Kith checkout, which holds uncommitted work. |

Clarification (the agent who asked the licence question): "Stalwart's crates are out" meant Stalwart's AGPL code. Stalwart Labs' permissively licensed libraries (mail-parser, mail-builder, mail-auth, smtp-proto, calcard; Apache-2.0 OR MIT) are compatible with Apache-2.0 and allowed.

## Decisions taken without asking (the owner can overrule)

- ~~Working name: "Kin"~~. **Name chosen by the owner: "workplace it is", then "openworkplace"** (after rejecting Kin: "i hate kin"). Product: OpenWorkplace; technical name `openworkplace` (checked 2026-11-22: `openworkplace`, `-core`, `-server`, `-cli` free on crates.io; npm free; openworkplace.net, .io, .dev, .app unregistered; .com and .org registered; GitHub org `openworkplace` exists, empty, created 2026-08-03). Caveats from that research: Meta held a "Workplace" brand (now end of life) and Zoho sells "Zoho Workplace", so clear the trademark before launch; and a bare `_workplace-challenge` DNS label does not say whose record it is. Earlier docs still say "Kin"; they are renamed as they are next edited.
- GitHub org CarterCole; identifiers under `com.cartertech`.
