# Shared mailboxes and send-as (M1c design)

Design only. Checked against OpenWorkplace `39be9fc` (line numbers are that commit's; outbound mail was in
progress, uncommitted) and Kith `openworkplace-phase1` `346092a`. Kith paths are under `crates/` there; `replica.rs`, `mod.rs`,
`decide.rs` and `rights.rs` are in `kith-core/src/grants/`.

## 1. In brief

- A shared mailbox is an **account without an identity**, so mail tables, sealing context and JMAP
  accounts are reused.
- **Rights** are Kith object grants in the tenant org's grant log. OpenWorkplace stores no access rows.
- **Keys** are one Kith ring per shared mailbox. Ingest seals each part once and wraps its key once, to the
  ring's current **epoch inbound key**. Readers' devices get the ring by signed shares.
- Removing a reader starts a new ring lineage in the same grant-log entry as the revocation.
- Send-as and send-on-behalf are grants on `Identity` nodes. They carry no keys.
- **Blocker:** a Kith replica rebuilt after a key change loses grants (gap G1). Fix it first.

Not covered: reading a person's own mail (question 4), audit certs and org recovery readers (K16), set subjects,
temporary devices.

## 2. The tree in the grant log

```text
Tenant::"did:kith:<org>"
├ Account::"shared"            no owner; grant: each tenant admin, Mailbox and Identity manager
│  ├ Mailbox::"a…"             one per shared mailbox; id = account id; ring name = the same id
│  └ Identity::"i…"            its sending address
└ Account::"a<person>"         owner: the person's DID (made when first delegating)
   └ Identity::"i…"            their address
```

- Subjects are `did` only. The hub knows set memberships only for its one policy org (`kith-hub/src/grants.rs:303-327`).
- Grants for readers go **on the `Mailbox` node**. One Kith node covers the account's Inbox, Junk and other folders.
- The ring name equals the node id because device scopes match node ids (`replica.rs:415-423`) and shares match the
  ring name (`kith-core/src/vault/share.rs:386`).
- An identity node id is `"i" + base32(SHA-256(address))[..26]`, so a signing browser can check which address it
  names. It is not the JMAP `IdentityId` (a per-account mailbox number in the outbound work).
- Node ids are unique across types within a tenant (`replica.rs:470-475`).
- Owners are set on person containers only. An owner cannot be changed in Kith today, so the shared container
  has admin grants instead.

Roles are Kith's (`rights.rs:13-40`). Mailbox `viewer` reads; `editor` adds, removes and flags; `manager` also
creates, renames, deletes, shares and submits. Identity: `send_as`, `on_behalf`, `manager`.
A **steward** is anyone with `mayShare` (`replica.rs:632-642`); only a steward records keys or lineages.

## 3. Data model

Migration `0006_shared.sql`, after outbound's `0005`. Every new table has `tenant_no`,
forced row-level security, the `tenant_isolation` policy and a line in `openworkplace-store/src/isolation.rs` (`TABLES`).

| Table or change | Columns (after `tenant_no`) | Purpose |
|---|---|---|
| `account.kind` | `person` (default) or `shared` | a shared account has no `account_identity` |
| `tenant_org` | org_did, custody (`server`, `admins`), binding | MAC-bound like identities, so a database writer cannot swap the org |
| `grant_entry` | seq, digest, entry | the server's copy of the log; refuses a shorter or forked hub log after a restart |
| `ring` | account_no, lineage, epoch, revision, rekey_due, reason | current key state; `revision` bumps on every change |
| `ring_inbound` | account_no, lineage, epoch, record, published_at | signed epoch inbound keys |
| `ring_share` | account_no, share_no, lineage, from_epoch, did, device, key_id, purpose, since, grant_version, share | opaque sealed shares, about 0.8 KB each |
| `device_scope`, `history_grant` | did, device, n, record | Kith records the hub does not keep |
| `identity_node` | node_id, account_no, mailbox_id | maps an `Identity` node to a sending address |
| `message.lineage`, `message.epoch` | nullable | which inbound key a shared message used |
| `change_log.kind` | add `share`, `ring` (keeping `submission`) | lets clients notice new keys |

`object_wrap` is unchanged: one row per object, whose `key_id` is the inbound key's.
One new `SECURITY DEFINER` function, `openworkplace_orgs()`, lists (tenant, org DID, binding) so the server
can follow every log at start. An account's tenant already has a function (`openworkplace_account_tenant`).

**Inbound key record.** Kith leaves its publication to the application (spec 06 lines 67-69, 469). Until Kith
defines it (G5), `openworkplace-types` does, in Kith's conventions:

```json
{"v":1,"org":"did:kith:…","node":"a…","lineage":1,"epoch":0,"key":"did:key:z6LS…",
 "by":{"did":"did:kith:…","device":"dev_…"},"iat":1795000000,"sig":{…}}
```

Signed message: `openworkplace inbound key v1\norg: <org>\nnode: <node>\nlineage: <n>\nepoch: <n>\ndigest:
<b64u SHA-256 of the canonical JSON without sig>`. Valid when the signer is an active `session` device, `by` is a
steward in the replica, its device scope covers the node, and the lineage is the node's current one.

## 4. The tenant org and the first admin

The org is a `did:kith`. Its **manage policy** may sign any operation as owner of the tenant root, and the hub
signs the log with a `sequence` device (`mod.rs:486-501, 561`).

| | Trial (embedded hub) | Hosted production |
|---|---|---|
| Manage keys | the server: one key file per tenant, mode 0600, beside the hub data, plus the committed next-rotation key | the tenant's admins: manage = their passkeys (1 of N), rotation = an offline recovery key. The server never holds them |
| First admin | the signed-in user who chooses "Create a team" in their own trial tenant | whoever proves the domain (DNS token) and creates the org in their browser |
| Sequencer | server signs `add_device` with `Hub.grants.sequencer` | admin signs; hub co-signs via `POST /v1/hub/sequencer` |
| Hub | embedded, uncharted, many orgs | until K25: one chartered hub per tenant (`kith-hub/src/grants.rs:356-367`) |

Bootstrap, once per tenant:

1. `kel::new_inception(manage, next, [])`, signed (`kith identity event v1…`), then `Hub::put_kel`.
2. `add_device` of the sequencer key, caps `["sequence"]`, signed by manage and by the sequencer.
3. Operations signed by manage, in one `Hub::sequence_ops(org, ops)`: `node.create Account::"shared"` under the
   tenant root; `grant.put` on it, subject the first admin, rights = both families' `manager`.
4. Insert `tenant_org` with its binding.

Every operation signs `kith grant op v1\norg: <org>\nid: <id>\ndigest: <digest>` (`SignedOp::sign`; a passkey
signs `signing_message()` as a WebAuthn assertion).

In the trial the server can therefore grant rights to anyone. It still cannot open stored mail: keys come only
from a steward's device. Moving to admin custody is a manage `rotate`, after G1.

## 5. Who signs what

| Signed by | What |
|---|---|
| Org manage (server in trial, admin passkey hosted) | bootstrap; `node.create` of `Mailbox`, `Identity` and person containers |
| Admin or manager's **browser device key** | `grant.put`, `grant.revoke`, `keys.attach`, `node.rekeyed`; inbound records; shares to others |
| Any reader's browser device key | shares to their own devices; history grants |
| Person's passkey (identity manage) | device scopes |
| Delegator's browser device key | `Identity` grants |
| Hub sequencer | log entries and heartbeats |
| Server | no grant authority (trial: it also holds org manage) |

The browser builds every operation itself from ids it has checked, and signs nothing the server hands over whole
(the rule already used for joins and binding).

Org-signed node creation is needed because a manager who is not an owner cannot create an `Identity` (G2).

## 6. Flows

Each write is **one request**. The server checks all of it, sequences the operations (all or none), then activates
the rows it stored as pending. A retry with the same operation ids returns the same entry
(`kith-hub/src/grants.rs:396-417`), so a crash between the hub's store and Postgres is repaired by resending.

### 6.1 Create a shared mailbox

1. Browser: `POST /api/shared {address}`. Server (admin only) makes the account (`kind = shared`), reserves the
   address with its binding, returns `accountId`. The address answers `451` until step 6.
2. Org signs `node.create Mailbox::a` and `node.create Identity::i`, both under `Account::"shared"`.
   Hosted: the admin's passkey, in the browser.
3. Browser: `GroupKeyring::new("a…")`; take `temporal_key()`. For each of its identity's recipients
   (`vault::rkey::recipients`: active devices' receive keys and recovery kits, within scope):
   `seal_share(ShareKey::Container(&tk), r, &me, &ShareOpts::join(now))`
   (signs `kith key share v1\nby: …\nto: …\ndigest: …`).
4. Browser signs `node.rekeyed {node: a, ring: "a…", lineage: 0, reason: "shared"}`, a `grant.put` naming itself
   `manager`, and `keys.attach {version: <that put's id>, lineage: 0}`.
5. Browser signs the inbound record for (0, 0): `tk.inbound_key(0).public()`.
6. `POST /api/shared/{a}/ring {ops, shares, inbound}`.

### 6.2 Add a member, choosing history

1. `GET /api/directory?address=` gives the DID, key log, receive-key records and scopes. The browser verifies them
   and the admin confirms the DID's fingerprint: the address-to-DID mapping is the server's word.
2. Choose history. The steward's own held keys bound it (Kith refuses wider, spec 06 §6.3.1 rule 5).

| Choice | Shares to each of the member's recipients | Ring change |
|---|---|---|
| None | `join`: `tk.at(e+1)` | advance to epoch e+1; publish its inbound record |
| Since T | `join`: current key; `history` (`recent`, since T): for each lineage, `at(first epoch published at or after T)` | advance first if none exists since T |
| All | `join`: current key; `history` (`all`): each lineage's earliest held key | none |

3. Operations: `grant.put` on `Mailbox::a` (`base: null`, role), then `keys.attach` for its id and the current
   lineage. Optionally `grant.put` on `Identity::i`.
4. Every share to another identity names the grant (`ShareOpts::with_grant(put.id)`).
5. `POST /api/shared/{a}/members {ops, shares, inbound?}`.

History rounds to epochs, towards less. A steward's client also advances the epoch weekly when open,
and starts a scheduled lineage every 30 days. Mail between the old and new epoch's publication goes to the old one,
which a "none" member never gets.

An admin whose rights come from the container grant gets shares the same way, naming that grant; no
`keys.attach` is possible on a container without a ring (`replica.rs:602-604`).

### 6.3 A member's new device

No grant-log operation: grants name people, not devices.

1. The device joins and registers its receive key as today.
2. Another device of the same person asks `GET /api/shares/pending` and seals, per mailbox, a `join` share, plus
   `history` shares if chosen, with a signed `HistoryGrant` (`kith history grant v1…`). Own-identity shares need
   no steward and no grant, and are bounded by that device's own history and scope.
3. If no other device holds the keys, a steward does it (6.2 step 4, no operations). A recovery kit can too.
4. `POST /api/shares {shares, historyGrant?}`.

The new device opens shares in lineage order with `open_share`, passing the sharer's key state, the stewards it
computed from the verified log, both device scopes and its `ShareLedger`. It keeps the opened keys and ledger in
IndexedDB, since a share is accepted once. It checks each inbound record against `tk.inbound_key(epoch)`.

### 6.4 Remove a member

1. Steward's browser lists the remaining recipients and verifies their logs.
2. Operations, one batch: `grant.revoke` (mailbox; identity too), `node.rekeyed {lineage: l+1, reason: "revoked"}`.
3. New ring: `GroupKeyring::new(a)` then `rekey()` l+1 times (the ring's private state need not be shared between
   stewards). `seal_share` with `ShareOpts::lineage` and each reader's grant version.
4. Inbound record for (l+1, 0).
5. `POST /api/shared/{a}/rekey {ops, shares, inbound}`. The server refuses a share addressed to anyone without a
   grant, and deletes the removed person's share rows.

The follower applies the entry before the answer, so access ends at once; 120 s is the ceiling.
The removed person keeps downloads and old keys.

Removing an admin revokes the container grant and rekeys **every** shared mailbox they could read. Kith does not
mark child rings due for that (G4).

### 6.5 Rekey due

Not every removal has a steward present. The server sets `ring.rekey_due` when any of these hold:
a replica node says so; a device holding a current-lineage share is revoked in its key log (checked at the existing
120 s bound, by DID, which needs a `Directory` lookup that is not account-scoped); a reader's grant expired,
was revoked (including a container grant, or the reader leaving), or no longer reads. Any steward's client then
does 6.4 without the revoke (`reason: device`, `cert` or `revoked`). Reduce rights by revoking and granting again,
never by a narrower `grant.put` that drops read: Kith flags only revocations.

### 6.6 Send-as and send-on-behalf

1. First time for a person's own address: org signs `node.create Account::"a<person>"` with `owner` = their DID,
   and the `Identity` node under it.
2. The owner (own address) or a manager (shared) signs `grant.put` on `Identity::i`, subject the delegate, rights
   `["Identity.maySendAs"]` or `["Identity.maySendOnBehalf"]`, optional `cond.exp` and `min_aal`.
3. `POST /api/grants {ops}`. Revoke with `grant.revoke`. No shares, no rekey.

Enforcement plugs into outbound mail: `EmailSubmission/set`, and again before the queue sends (the submission must
then record the actor's DID and device), decides `Identity.sendAs` or `Identity.sendOnBehalf`. The submission and
its Sent copy belong to the identity's account, sealed to that account's readers. Send-as writes only the identity
in `From`; on-behalf also adds `Sender:` with the delegate's address.

## 7. Ingest and reading

**Ingest** (`openworkplace-mail`). `Directory::recipients` (`directory.rs:638`) branches on a shared account and
returns one key, only if all hold; otherwise `451`:

- the replica allows decisions, and the node's lineage equals `ring.lineage`;
- the newest inbound record verifies (section 3) and `rekey_due` is false.

`prepare` (`delivery.rs:156-209`) calls the unchanged `seal::seal(shared_account, part, bytes, &[inbound])`: three
objects, three 95-byte wraps, for any number of readers. `commit_one` checks `account_identity.revision`
(`postgres.rs:337-352`); for a shared account it checks `ring.revision` and stores lineage and epoch. Personal
and shared recipients are separate targets.

A database writer cannot forge a record, and a running process never lets lineage or epoch go back.

**Reading.** `Email/get` adds `sealed.ring = {lineage, epoch}`. The client takes a key it holds for that lineage
at or before the epoch, derives `inbound_key(epoch)`, and calls today's `seal::open` with the shared account id.
The sealed format is unchanged.

## 8. Following the log and deciding

**Follower.** One `kith_core::grants::Replica` per tenant org in the server, rights `RightsTable::mail()`.

- Embedded: every 5 s and after each write, read `hub.grants.store.entries_after`, call `hub.beat_grants(org, None)`,
  then `apply_entry` and `apply_heartbeat`. The hub's own loop is spawned only by its standalone `serve`
  (`kith-hub/src/lib.rs:1905`). Set `ReplicaConfig.policy.require_beacon = false`: the default requires a public
  beacon, without which the replica is always stale (`kith-core/src/fresh.rs:36-41`). Same process, same clock.
- Store entries in `grant_entry`; on start replay them, then require the hub to extend them. Any entry the replica
  reports as skipped stops decisions for that tenant and raises an alarm.
- Freshness: 30 s fresh, 120 s maximum, then every grant-based decision denies.
- External hub (later): `hubs::HubSet`, polling, with a reader token and beacons required.

**Writes.** Before `sequence_ops`, the server requires: the session identity is the operation's `by` (or the org);
the signing key is the session's device; that device's scope covers the node (the hub does not check this); the
tenant's sharing restriction (the hub applies no guardrails, spec 11 §11.19); `Replica::prepare` succeeds. The hub's
grant routes stay unserved (`web/app/hub.rs:28-51`).

**Every JMAP call.** After `bound` (`web/app/session.rs:135`: live session, device in the key log):

1. Resolve `accountId`. Today only the session's own is allowed (`jmap.rs:437`). Also allow shared accounts the
   replicas name for this DID (`Replica::naming`), in this or another tenant; run store calls under the owning
   tenant's scope.
2. Own account: no grant. A device whose scope is a list gets **nothing** from it, since personal mail is in no
   node (spec 06 §6.3.4).
3. Shared: `decide::authorize` (`decide.rs:129`) with claims built from the session (`sub`, `dev`, the device's
   `aal`), the verified `DeviceScope` or `All`, an audience engine holding `GRANT_PERMIT`, and a tenant engine with
   `TENANT_PERMIT` plus the tenant's forbid on `context.grant.external` if sharing is restricted.

| Call | Action | Target |
|---|---|---|
| session resource, `Mailbox/get` | `Mailbox.get` | the node; `myRights` from `effective` |
| `Email/query` | `Email.query` | the node |
| `Email/get`, blob download | `Email.get` | item, containers = [node] |
| shares, inbound records | `Email.get` | the node; only shares sealed to the session's device |
| send (later) | `Identity.sendAs` / `sendOnBehalf` | the identity node |

A denial answers as unknown (`accountNotFound`, `404`). `kith-core` needs the `authz` feature in the server; the
replica itself builds for wasm32.

## 9. When a share is missing

| State | Server says | Client does |
|---|---|---|
| Message older than the device's first epoch, and no pending history | `ring` info | "Sent before your access" |
| Granted, no share yet (`keys` pending or new device) | `keysStatus: "waiting"` | "Waiting for a teammate or another of your devices"; entry in pending list |
| Share fails `open_share` or inbound check | accepts `POST /api/shares/{n}/reject` | refuse it, show an error, queue a new one; never use the key |
| Device scope excludes the mailbox | the account is not listed | nothing |
| No steward device or kit holds any key | `keysStatus: "lost"` | old mail is unrecoverable (the owner's rule); a steward may start a new lineage for new mail |

The server cannot check a share's contents (they are sealed). It checks that the uploader may share, that `key_id`
is the named device's registered key, and that scope allows it. The UI warns while fewer than two
people or recovery kits hold a mailbox's keys.

## 10. API changes

- JMAP session: one account per readable shared mailbox, `isPersonal: false`, `isReadOnly` from rights, with
  `{deviceId, node, keysStatus}` under the sealed capability. `Identity/get` lists usable identities.
- `Email/get`: `sealed.ring`. `Mailbox/get`: real `myRights` and `shareWith` (managers only).
- Methods stay read-only; sharing uses these routes (bound session, CSRF header):
  `POST /api/org`; `POST /api/shared`; `GET /api/directory`; `GET /api/shared/{a}/state` (ring, inbound records,
  readers, pending); `POST /api/shared/{a}/{ring,members,rekey}`; `GET /api/shares`; `GET /api/shares/pending`;
  `POST /api/shares`; `POST /api/shares/{n}/reject`; `POST /api/grants`; `PUT /api/device-scopes`;
  `GET /api/grant-log/{org}` (entries, heartbeat, the key logs they need).
- New codes: `forbidden`, `conflict`, `stale_grants`, `rekey_required`, `device_scope`.
- Per-session limits on grant writes and share bytes.

## 11. Gaps in Kith

Status lines in `kith-changes.md`: K22 mail subset done; K24 follower done, recipients cache not started; K4 share
format done, hub storage of scopes, temporary devices and history grants not.

| Id | Gap | Evidence | Smallest change | Until then |
|---|---|---|---|---|
| **G1** | A replay judges old entries by **today's** keys. After the actor's device is revoked, their operations are skipped; after the org rotates manage, org operations are skipped; after the sequencer is revoked, replay fails. Hits the hub's rebuild too | `replica.rs:843-862, 877-955`; `mod.rs:460-501, 561`; `kith-hub/src/grants.rs:372-388`; reproduced with a scratch test | each entry cites, under the sequencer's signature, the key-log position of every signer including the org; followers verify at that position; positions and `ts` never decrease. Residual: a hub holding a revoked key could append before anything newer is logged; org-signed checkpoints would close it | none acceptable. **Blocks** any real use |
| G2 | `Identity` has no create right | `rights.rs:32-40`; `replica.rs:482-488`; reproduced | add `mayCreate` as the family's `create`, in `manager` | org signs creation |
| G3 | Hub knows sets and homes only for its policy org; no guardrails | `kith-hub/src/grants.rs:303-327`; spec 11 lines 554-558 | `HubDirectory` per sequenced org, guardrails from its policy root | `did` subjects; server enforces |
| G4 | Revoking a container grant marks no child ring `rekey_due` | `replica.rs:720-727`; reproduced | mark every ring at or below the revoked node | server computes (6.5) |
| G5 | No signed inbound-key record | spec 06 lines 67-69, 469 | `vault::inbound` with vectors | section 3 record |
| G6 | Hub stores no device scopes or history grants; no temporary devices; no DPoP | spec 06 lines 470-472, 258-261 | K6, K26 | server stores them |
| G7 | External hubs: log readers are only the org, submitters, admins, auditors; no per-member view; follower applies with no directory; one chartered org per hub; browser join is same-origin | `kith-hub/src/grants.rs:356-367, 479-504`; `kith-core/src/hubs.rs:611`; K6, K24, K25 | K25, K6, per-subject log views | embedded hub only |

Also: the hub rereads a whole log for each heartbeat (`kith-hub/src/grants.rs:456-463`); replicas cannot be
snapshotted (`replica.rs:212`).

## 12. Build order

| # | Step | Done when |
|---|---|---|
| 0 | Kith G1 (G2, G4 if cheap) | the three replay cases keep every grant, with vectors |
| 1 | `0005`, `tenant_org`, bootstrap, follower | a test grants and revokes; no heartbeat for 120 s denies; restart gives the same state; a rolled-back hub log is refused |
| 2 | Decision layer and multi-account JMAP | table-driven tests of section 8, including scoped device, revoked grant, other tenant |
| 3 | Inbound record and ring routes | a native test with two identities creates a mailbox; forged, stale and non-steward records are refused |
| 4 | Shared ingest and reading | smoke: mail to `support@` has one wrap per object, opens for the creator, defers when `rekey_due`; canary absent from storage |
| 5 | Members, history, new devices, pending list | tests: none, since, all; own-device re-share; wider history refused |
| 6 | Removal and rekey detection | removed member is denied at once and cannot derive new keys; device revocation sets `rekey_due` within the bound |
| 7 | Web client | headless Chrome, two virtual passkeys: create, add, read, remove; no third-party requests |
| 8 | Identity grants, `Identity/get`, submission checks | delegate sends; revoked within the bound, queued mail too |
| 9 | Cross-tenant restriction, admin-held org keys, external hubs | after G3 and G7 |

## 13. Risks and questions

Risks: a steward must be online for rekeys and for members with no keyed device; a ring key opens its whole range
of mail, a wider loss than one personal key; the server's directory can mislead an admin who skips the fingerprint;
the server serves the web client, so it can serve one that leaks keys; trial org custody lets the server administer
sharing.

Questions for the owner:

1. While a rekey is due, should shared mail be **deferred** (`451`, recommended; senders give up after days) or
   delivered to the old key that a removed reader holds?
2. Hosted: do **only the tenant's admins** hold the org keys (recommended; losing them and the recovery key strands
   the tenant), or does CarterTech keep a recovery share?
3. Should tenant admins hold standing rights over **every** shared mailbox (this design), or only over mailboxes
   they are added to (no container grant; the org key then signs each new manager)?
4. Does delegation include **reading and filing a person's own mail**? That needs a ring and nodes for personal
   mailboxes, and only mail sealed afterwards, or re-wrapped by the person, would be readable.
5. Until Kith has per-member log views, may every person with a grant in a tenant see its **whole sharing log**
   (recommended, so browsers can verify who may hand them keys), or must they trust the server's list?
