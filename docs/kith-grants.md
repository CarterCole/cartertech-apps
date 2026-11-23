# 11. Object grants, resource trees and chartered hubs

> Status: draft for discussion, written in Kin's repository and meant to become Kith's `spec/11-object-grants.md`.
> Nothing here is implemented and there are no vectors. It follows two decisions of Kin's owner on 2026-11-22
> (`requirements.md`): Kith stores per-object shares as grants, and each customer runs its own Kith hub on its own
> domain, certified by the CarterTech organisation. The Kith work it needs is K22 to K25 in `kith-changes.md`.
> Revised for the owner's later decision that sealed data is encrypted per device, with no account ring
> (`requirements.md`, "Encryption per device, like Signal"): §11.6 to §11.8, §11.11, §11.14 to §11.16 and §11.19.

Three things are missing from §4, §8 and §10:
- **Per-object access.** Nothing says "this folder is shared with Ada as Editor". §9.10 lists per-object grants and
  hierarchy as not covered, `Engine::authorize` gives resources no parents, and §10's delegated sets "are meant to be
  small". Millions of nodes and tens of thousands of sharing changes a day cannot live in a root the quorum signs.
- **A tree.** Sharing a folder shares what is in it. Moving a folder changes who can reach everything below it.
- **More than one hub.** A resource server trusts one issuer. A hosted service whose customers each run a hub must
  trust a family of hubs certified by one root, and know what each one may say.

This chapter adds **object grants** ("subject S holds rights R on node N, under conditions C"), written as signed
**operations** and sequenced by the hub of N's tenant into a hash-chained **grant log** with §8.8's heartbeats; the
**nodes** grants attach to, with their parents, in the same log; an **evaluator** in `kith-core` that follows logs into
a local replica and decides with no network call; and **hub charters**, by which a root org certifies tenant hubs.

**Words.** Here **grant** means an object grant; a §10 grant is a **set grant**, a §3.2 grant a **session grant**.

```
 root org KEL (CarterTech) ── policy_root ──▶ root DAG: policies, sets (§8)
                                               └─ hubs: "https://accounts.example.com" ─▶ charter {org: did:kith:acme…,
                                                                                            may: [tokens, grants], …}
 Acme org KEL ── devices: hub-issuer [issue] · hub-log [sequence] · hub-revoker [revoke]
             └── policy_root ──▶ Acme DAG: Role::admin, Group::finance, guardrail forbids

 Acme grant log, sequenced by accounts.example.com:   #4180 ─prev─▶ #4181 ─prev─▶ #4182
     entries signed by hub-log, each operation by its actor: grant.put Mailbox::"mbx_7Q" → did:kith:ada… editor
     heartbeat {seq: 4182, head, beacon} every few seconds

 Kin (resource server): one replica per tenant ◀── event stream + catch-up ── every chartered hub
     decide(token, action, target) = walk the node chain → context.grant → Cedar (audience engine, tenant forbids)
```

## 11.1 Tenants, nodes and items

- A **tenant** is an org (§8.6) with a chartered hub (§11.2). Its resources form one tree whose root is the node
  `Tenant::"<org did>"`, owned by the org.
- A **node** is anything that can carry a grant, a restriction or other nodes: an account, a mailbox, a sender
  identity, a calendar, an address book, a task list, a drive, a folder, a document, and a file once it is shared
  directly. Every node except the tenant root has exactly one parent.
  - A node is named `{"type": "<Type>", "id": "<id>"}`; Cedar sees `<Type>::"<id>"`. The resource server chooses ids,
    unique within the tenant, at most 255 bytes. JMAP `Id` characters (`A-Za-z0-9_-`) are RECOMMENDED.
  - The authorisation tree need not be the display tree. Kin hangs every mailbox directly under its account, since
    mailbox shares are set per mailbox (RFC 4314, `draft-ietf-jmap-mail-sharing`), and nests folders as FileNode does.
- An **item** is content inside nodes: an email (in one or more mailboxes), an event, a card, a task, a file with no
  grant of its own. Items never appear in a grant log.

**Who holds what.** The grant log holds every node and its parent. The resource server holds every item and its
containers. Moving an item between nodes is the resource server's own write, authorised by a decision on both nodes
(§11.10). Moving a node is an operation in the log. A file that gains a direct grant is first registered as a node
under its folder; from then on its moves are log operations too.

Why: items outnumber nodes by one to three orders of magnitude and never carry grants of their own. Logging their
placement would put the hub on the mail-delivery and upload paths and fill replicas with churn that changes nobody's
access. Node edges do change access (a folder moved into a shared folder is visible to everyone the target is shared
with), so they are in the log, ordered with the grants, signed, and visible to every verifier. §11.17 has the
alternatives.

## 11.2 Chartered hubs

### 11.2.1 Charters

A root org certifies a hub with a **charter block** (§8.1), filed in a new root member `hubs`: a Merkle map (§8.2)
from issuer to charter link.

```json
{"kind": "hub_charter", "v": 1, "issuer": "https://accounts.example.com", "org": "did:kith:acme…",
 "domains": ["example.com"], "rp_id": "example.com", "audiences": ["api://kin"], "may": ["tokens", "grants"],
 "admin_role": "Role::admin", "submitters": ["did:kith:kin…"], "max_aal": 3, "exp": 1830000000, "note": "Acme"}
```

| field | meaning |
|-------|---------|
| `issuer` | the hub's OIDC issuer, exactly as its tokens' `iss` |
| `org` | the tenant org. Its KEL holds the hub's keys (§11.2.2), its policy root its sets and guardrails, its grant log its tree |
| `domains` | registrable domains the tenant may use for its hub, mail and web origins. The issuer's host MUST be within one |
| `rp_id` | the hub's WebAuthn RP ID, within `domains` |
| `audiences` | the audiences the hub may mint access tokens for |
| `may` | `tokens` (issue access and ID tokens), `grants` (sequence a grant log). Not empty |
| `admin_role` | the set of the tenant org whose members administer its tree (§11.7). Default `Role::admin` |
| `submitters` | resource servers that may submit operations for a signed-in user and read the whole log (§11.8). Default none |
| `max_aal` | the highest `aal` a verifier accepts from this hub |
| `exp` | optional. Unix seconds |

- The root's own hub has a charter too, naming the root org, so every hub is checked the same way.
- A root SHOULD charter a hub only once the tenant org resolves from `https://<domain>` for every listed domain
  (§5.1.1: an `alias_link` in the org's KEL, and `_kith.<domain>` naming the org).
- A charter only extends trust. A missing or unloadable charter means the issuer is not trusted, and nothing more, so
  charters need no completeness proof (the argument of §10.4).
- A root MAY delegate chartering with a set grant (§10) whose `may` includes `charters`; that delegate's sub-root MAY
  then hold a `hubs` member, an exception to §10.3's list. Not needed while the root's quorum signs each charter.
- The challenge fields proposed for §10 (`valid_until`, `answer_within`) apply to charters once they are specified.

### 11.2.2 Hub keys in the tenant org's KEL

Two new device capabilities (§1.5):

| cap | the device may sign |
|-----|---------------------|
| `issue` | access and ID tokens for the issuer whose charter names this org |
| `sequence` | the org's grant-log entries, checkpoints and grant heartbeats (§11.9), and removal-only operations (§11.8) |

- The hub's token key is added to the tenant org with `add_device`, as `hub-revoker` is (§8.6). Rotating it is adding a
  device and revoking the old one; the root is not asked. Neither cap can authenticate the org.
- ID tokens MUST be `EdDSA`, since an RSA key cannot be a device. The hub keeps its JWKS for ordinary relying parties,
  but a verifier of this chapter trusts the org's KEL, not a JWKS fetched over TLS.

### 11.2.3 Verifying a token from a hub never seen before (normative)

A resource server configured with a root org `R`:
1. Decodes the token without trusting it, and looks `iss` up in the `hubs` map of `R`'s current root and of its valid
   delegated sub-roots. No charter, or one whose `may` lacks `tokens`: refuse with `hub:unchartered`.
2. Checks `R`'s revocation follower: its freshness allows decisions (§8.8), and no `hub` revocation names the issuer
   (§11.2.6). The charter's `exp` has not passed.
3. Fetches the charter `org`'s KEL from the issuer's `/v1/kel/{did}` or any mirror, and replays it (§1.6).
4. Finds an active device with `issue` whose key, as an OKP JWK, has the RFC 7638 thumbprint the token names as
   `kid`. None: refuse with `hub:key`. Verifies the signature with that key.
5. Applies §3.5, with `aud` among the charter's `audiences`, `org` present and equal to the charter's `org`, and `aal`
   at most `max_aal`.
6. Checks that this hub may speak for `sub` (§11.2.4).
7. Treats `groups` and `roles` as the tenant org's sets (§10.8), never as the root's.

Rule 7 matters. A tenant can name a set `Role::god`. A resource server MUST NOT make a tenant's sets parents of the
principal in an engine that holds the root's or an audience's policies. Tenant sets reach a decision in two ways
only: as grant subjects qualified by their org (§11.3), and in the tenant's own guardrail engine (§11.10).

A new hub costs one charter lookup and one KEL fetch; later tokens are local checks.

### 11.2.4 Which hub may speak for a subject

A hub with an `issue` key can sign a token for any `sub`. A verifier accepts a token from hub `H` for subject `S`
only if `H` is `S`'s **home hub**:
- (planned) `S`'s KEL carries a `home {issuer}` event, signed by its manage policy, naming `H`. A later `home` event
  replaces it. A browser sign-up writes it right after inception, with the same passkey;
- until then: the resource server's own record binds `S` to the tenant whose charter is `H`, or `S` accepted an
  invitation through `H`. A token for an unbound `S` is refused.

A KEL with no `home` event is homed at the root's own hub.

### 11.2.5 What a tenant hub may and may not do

| A tenant hub MAY | A tenant hub MUST NOT, and verifiers refuse it |
|------------------|-----------------------------------------------|
| sign in its home subjects, with passkeys under its `rp_id`, and mint tokens for its charter's audiences | mint tokens for subjects homed elsewhere, for other audiences, with another `org`, or above `max_aal` |
| sequence its tenant's grant log: nodes under its `Tenant` root, and grants on them to subjects of any tenant | sequence operations on nodes outside its tree. They are invalid (§11.9) |
| publish its own org policy: sets, and guardrail forbids over its own nodes | widen access through policy. A tenant permit has no effect on an audience's decisions (§11.10) |
| refuse, delay or withhold operations on its own nodes | forge an operation. Each carries the signature of its actor or of a submitter its charter lists (§11.8) |
| run its own revocation chain and heartbeats | charter other hubs, or speak for the root's sets |

### 11.2.6 Revoking a charter

- The revocation chain (§8.7) gains `hub {issuer}`: void that issuer's charter. A revoke device MAY sign it, since it
  only removes trust.
- Within the root follower's freshness, a verifier then refuses tokens from that issuer, stops following that org's
  grant log, and denies every node of that tenant to everyone, users of other hubs included, until a new charter is
  committed. The tenant's data stays where it is.
- Dropping the charter from the root (a new `policy_root`) does the same, eventually. A `hub` revocation stays in
  force until a root compacts it with `revocations_through` (§8.6); a later root may hold a new charter for the issuer.

## 11.3 Subjects

| `subject` | matches a principal that | for |
|-----------|--------------------------|-----|
| `{"did": "<did>"}` | is that `sub`. People, services and agents alike | Ada; my assistant; a service account |
| `{"set": "Group::finance", "org": "<did>"}` | is in that set of that org (§4.3, §10.5): from a token whose `org` is that org and whose issuer is chartered for it, or recomputed from that org's slice | "the finance group, read only" |
| `{"org": "<did>"}` | is homed at a hub chartered for that org | "everyone at Acme" (general access: Organization) |
| `{"link": "<link id>"}` | presented that link's token (§11.5) | "anyone with this link" |

- A set subject names its org, so `Group::finance` at Acme and at Beta never mix. Token memberships are up to 15
  minutes old (§3.5); a verifier that follows the set's org SHOULD recompute them from its slice (§8.9).

## 11.4 Rights, roles and rights tables

- A **right** is `<Family>.<name>`: `Mailbox.mayReadItems`, `FileNode.mayRead`, `Identity.maySendAs`. A **family** is
  a node type rights attach to. A grant's rights apply to nodes of that family at and below the grant's node, so a
  grant on an account with `Mailbox.*` rights reaches every mailbox in it.
- A **role** is a named preset of one family's rights. Grants store rights; `role` labels them for people and for
  conflict messages. Effective access is the union over every source.
- A **rights table** lists the families, their rights and roles, the share right, the rights an administrator holds,
  the rights an item needs in every one of its containers (`all`), and the right each Cedar action needs:

```json
{"kind": "rights", "profile": "kith-rights/jmap-1",
 "families": {
   "Mailbox": {
     "rights": ["mayReadItems", "mayAddItems", "mayRemoveItems", "maySetSeen", "maySetKeywords",
                "mayCreateChild", "mayRename", "mayDelete", "maySubmit", "mayShare"],
     "all": ["maySetSeen", "maySetKeywords"], "share": "mayShare", "create": "mayCreateChild",
     "remove": "mayDelete", "admin": ["mayShare"],
     "roles": {"viewer": ["mayReadItems"],
               "editor": ["mayReadItems", "mayAddItems", "mayRemoveItems", "maySetSeen", "maySetKeywords"],
               "manager": ["editor", "mayCreateChild", "mayRename", "mayDelete", "mayShare"]}},
   "Identity": {
     "rights": ["maySendAs", "maySendOnBehalf", "mayShare"], "share": "mayShare", "admin": ["mayShare"],
     "roles": {"send_as": ["maySendAs"], "on_behalf": ["maySendOnBehalf"]}}},
 "actions": {"Email.get": "Mailbox.mayReadItems", "Email.query": "Mailbox.mayReadItems",
             "Email.setSeen": "Mailbox.maySetSeen",
             "Identity.sendAs": "Identity.maySendAs", "Identity.sendOnBehalf": "Identity.maySendOnBehalf"}}
```

- A role may include a lower role by name. Kith ships one profile, `kith-rights/jmap-1`, from the IETF definitions: Mailbox (RFC 8621 §2 and
  `draft-ietf-jmap-mail-sharing`), AddressBook (RFC 9610), Calendar (`draft-ietf-jmap-calendars`), FileNode
  (`draft-ietf-jmap-filenode`). An audience adds families and actions with an extension table its org publishes in its
  policy root. Kin adds `Identity`, a comment right and `Document`. One role ladder serves every family: Viewer,
  Commenter, Editor, Manager. Owner is not a grant (§11.6).
- An action missing from the table needs a right nobody holds: only other permits can allow it.
- RFC 9670: `myRights` on a node is its effective rights in its own family, unqualified. `shareWith` is the node's
  direct grants to `did` and `set` subjects; a JMAP write of `shareWith` becomes `grant.put` and `grant.revoke`
  operations. `ShareNotification` objects come from applied operations whose subject is the reader, with the old and
  new rights from the replica before and after.

## 11.5 Grants and conditions

A grant is keyed by `(node, subject)`: a node holds at most one grant per subject. Its state, as a replica keeps it:

```json
{"node": {"type": "Mailbox", "id": "mbx_7Q"}, "subject": {"did": "did:kith:ada…"},
 "rights": ["Mailbox.mayAddItems", "Mailbox.mayReadItems", "Mailbox.mayRemoveItems",
            "Mailbox.maySetKeywords", "Mailbox.maySetSeen"],
 "role": "editor", "flags": [],
 "cond": {"exp": 1798000000, "min_aal": 2, "history_from": 1795400000},
 "by": "did:kith:carter…", "version": "01JDA3Q4Z6M8R1K7T2V5X9B0CD", "seq": 4182, "keys": "attached"}
```

| condition | the grant counts only |
|-----------|-----------------------|
| `nbf`, `exp` | between these Unix times, by the verifier's clock (§8.8) |
| `min_aal` | when the principal's `aal` is at least this |
| `history_from` | for items and versions dated from this time on: Object History's rule (no version to someone who could not read it while it was current) becomes the grant's own |

- Flags narrow what the rights allow: `no_download`, `no_reshare`. They reach Cedar (§11.10).
- `version` is the id of the operation that last set the grant. `keys` is its key state (§11.11).
- Conditions are declarative, not Cedar expressions, so the reverse index (§11.12) and the hub's checks stay cheap.
  Arbitrary conditions belong in guardrail forbids.

A **link** is a grant to a `link` subject. It carries `auth`: the base64url SHA-256 of a 256-bit token that the
client derives from the secret in the URL's fragment and an optional password. Kith never sees a password, nor a hash
a person could guess. A sealed link also carries `pk`, the X25519 key the folder's ring is sealed to.

## 11.6 Effective access (normative)

- `chain(N)` is N, its parent, and so on to the tenant root. It MUST be at most 64 nodes long. A node whose chain does
  not reach the tenant root has no grants and no owner.
- `owner(N)` is the `owner` of the nearest node on `chain(N)` that has one. The tenant root's owner is the org. Kin
  sets owners on accounts (the person) and on drives (the org).

```
effective(P, target, t):
    chains := [chain(target)]                        if target is a node
              [chain(c) for c in target.containers]  if target is an item
    for each chain C:
        R, F, cut := ∅, ∅, false
        for M in C, starting at the target's end:
            F := F ∪ M.flags                              node flags inherit through boundaries
            if not cut:
                for g in grants(M) with matches(g.subject, P) and holds(g.cond, P, t):
                    R := R ∪ g.rights;  F := F ∪ g.flags
                if M.boundary: cut := true                grants above a boundary stop here
        if P matches owner(C[0]):      R := every right of every family;  owner := true
        if P ∈ the tenant's admin_role: R := R ∪ the admin rights of every family;  admin := true
        R_C, F_C := R, F
    rights := { r : r ∉ all and r ∈ some R_C }  ∪  { r : r ∈ all and r ∈ every R_C }
    flags  := ⋃ F_C
```

- A decision needs one right of the target's family (§11.4).
- Inheritance is additive: a grant lower down adds rights and never removes one. There are no deny entries.
- A **boundary** node (a limited-access folder, `node.restrict {boundary: true}`) stops grants from above. Its owner
  and the tenant's administrators still reach it.
- Node flags (`no_download`, `no_external`, `no_links`, `editors_share`) inherit downward and cannot be cleared below.
- Administrators manage sharing and ownership on every node, and read no content through grants (an organisation
  reads through an audit cert its signed policy lists, `kith-changes.md` K16).
- `matches` is §11.3. A `link` subject matches only when the resource server verified that link's token on this
  request.

## 11.7 Who may change what (normative)

The hub checks every operation against its own state when it sequences it, and a verifier checks it again against its
replica (§11.9). With `X` the actor and `E = effective(X, N)`:

| operation | allowed when |
|-----------|--------------|
| `grant.put` on `N` with rights `R` | the family's share right is in `E` (Managers, and Editors where `editors_share` is set); `R ⊆ E`, so nobody grants what they lack; `R` holds the share right only if `X` is the owner, an administrator or a Manager; the node's flags allow the subject (`no_external` refuses subjects outside the tenant); the tenant's guardrails allow `Grant.put` (§11.10) |
| `grant.revoke` | the share right is in `E`; or `X` is the subject, leaving a share; or `X` set the current version |
| `link.put`, `link.revoke` | as `grant.put` and `grant.revoke`, and `no_links` is not set |
| `node.create` under `P` | `X` holds the family's `create` right on `P`, or owns or administers it |
| `node.move` from `P` to `Q` | `X` holds the `remove` right on `P` and the `create` right on `Q`, or owns or administers both; `Q` is neither `N` nor below `N` |
| `node.delete` | the family's `remove` right on the parent, owner or administrator. No child nodes remain |
| `node.restrict` | owner or administrator. A Manager may add flags, not a boundary |
| `owner.offer`, `owner.accept` | the owner offers, the named subject accepts. An administrator may set an owner directly |
| `keys.attach`, `node.rekeyed` | the share right is in `E`, or `X` is a steward of the node's ring |

- Grants are independent once made, as in Drive: when Bob loses access, the people he added keep theirs.
- Delegated administration composes with grants. Give a set the Manager role on a drive with a grant, and let a
  delegate decide who is in the set with a set grant (§10).
- A delegated principal (§3.3, `act`) is decided as the delegator, narrowed by `cap`, with `context.actor` set. A
  standing assistant is not a delegation: grant the assistant's own DID `Identity.maySendAs` on the boss's sender
  identity, and mailbox rights on the boss's account. Neither is capped at 24 hours.

## 11.8 Operations

An operation is a signed JSON object:

```json
{"v": 1, "org": "did:kith:acme…", "id": "01JDA3Q4Z6M8R1K7T2V5X9B0CD", "iat": 1795400000,
 "op": "grant.put", "by": "did:kith:carter…",
 "node": {"type": "Mailbox", "id": "mbx_7Q"}, "subject": {"did": "did:kith:ada…"},
 "rights": ["Mailbox.mayAddItems", "Mailbox.mayReadItems", "…"], "role": "editor",
 "cond": {"exp": 1798000000, "min_aal": 2}, "base": null,
 "sigs": [{"signer": "did:key:z6Mk…", "alg": "Ed25519", "sig": "…"}]}
```

- `id` is 128 bits the client chooses, unique within the org (a ULID will do). It is the idempotency key.
- Digest: `base64url(SHA-256(canonical JSON without sigs))`. Signing message:
  `kith grant op v1\norg: <org>\nid: <id>\ndigest: <digest>`. `org` binds the operation to one log.
- Signers: an active device of `by` with the `session` cap. Or, when `via` names one of the charter's `submitters`, an
  active device of `via`; the operation then also carries `evidence: {iss, jti}` of the access token the user
  presented to that resource server. A tenant MAY refuse submitted operations in its own policy.
- `iat` is the signer's claim. A hub refuses an operation more than 300 s in the future or older than its
  `max_op_age` (default 30 days).
- `base` makes a change conditional (§11.14): the `version` the actor saw, or `null` for "no grant yet". Without
  `base` the change is unconditional.

| `op` | members | removes access only |
|------|---------|---------------------|
| `node.create` | `node`, `parent`, `owner?`, `ring?` (a shared container's ring id, §11.11) | no |
| `node.move` | `node`, `parent`, `base_parent` | no |
| `node.delete` | `node` | yes |
| `node.restrict` | `node`, `boundary?`, `flags?` (the new set) | when it only adds |
| `grant.put` | `node`, `subject`, `rights`, `role?`, `flags?`, `cond?`, `base?` | no |
| `grant.revoke` | `node`, `subject`, `base?` | yes |
| `link.put` / `link.revoke` | `link`, `node`, `rights`, `auth`, `pk?`, `cond?` / `link` | no / yes |
| `keys.attach` | `node`, `subject`, `version`, `lineage` | no |
| `node.rekeyed` | `node`, `ring?`, `lineage`, `reason` (`revoked`, `device`, `cert`, `schedule`, `shared`) | no (keys only) |
| `owner.offer` / `owner.accept` | `node`, `to` / `node` | no |

A removal-only operation MAY be signed by the org's `sequence` device with `by` set to the org. The hub uses this to
retire grants past their `exp` and to remove nodes whose resource is gone.

## 11.9 The grant log, heartbeats and checkpoints

An **entry**:

```json
{"v": 1, "org": "did:kith:acme…", "seq": 4182, "prev": "<digest of #4181>", "ts": 1795400003,
 "ops": [ <operation>, … ], "sigs": [ … ]}
```

- As §8.7: `seq` starts at 1, `prev` is the previous entry's digest, the digest is over canonical JSON without `sigs`.
  Signing message: `kith grant log v1\norg: <org>\nseq: <seq>\ndigest: <digest>`. Signer: one `sequence` device of
  the org, or its manage policy.
- One request's operations land in one entry, or none do.
- Two entries for one `seq` are duplicity: the log is `forked` (§8.8).
- **Heartbeats** are §8.8's, for this log: `{v, org, seq, head, ts, beacon, sigs}`, signing message
  `kith grant heartbeat v1\norg: <org>\nseq: <seq>\ndigest: <digest>`, signed by a `sequence` device, with the same
  levels. A hub SHOULD send one every 15 s, on the same event stream as its revocation heartbeats.
- **Checkpoints** let a verifier start without replaying from 1: `{v, org, seq, head, root, ts, sigs}`, signing
  message `kith grant checkpoint v1\norg: <org>\nseq: <seq>\ndigest: <digest>`. `root` is the CID of a block
  `{"kith": "kith-grants/1", "nodes": …, "grants": …, "subjects": …, "links": …}` whose members are Merkle maps
  (§8.2): node key to node, node key to its grants, subject key to the nodes that name it, link id to link. The
  contents follow from the log, so the CID does too; the vectors pin it.

**Applying an entry (normative).** A verifier checks the entry's signature against the org's current key state, then
applies its operations in order:
1. An operation that removes access only always applies.
2. Any other operation applies only if its signatures verify (§11.8) and §11.7 allows it against the replica as it
   stands, its node is in this tenant's tree, and its node is new (`node.create`) or known. An invalid one is skipped
   and reported as `grants:invalid_op` with its `seq` and `id`.
3. An invalid `node.move` detaches the node in this verifier's view: until a valid move, its subtree has no chain to
   the root, and so no grants.

**Property (normative, tested).** Withholding an entry makes a verifier `behind`, and skipping an invalid operation
never allows more than the valid operations do. A hub's `sequence` key alone can order, delay, withhold and remove.
It cannot grant: granting takes an actor's device, or a submitter the root listed.

A verifier does not re-check operations before the checkpoint it started from (that checkpoint is the hub's word), nor
operations whose signing device was revoked after they were applied. Unlike §10.2 statements, operations are never
re-signed.

## 11.10 Deciding (normative)

A resource server keeps a **replica** per tenant: its nodes, grants, links and reverse index at some `seq`, with the
log's freshness. Replicas live in memory and load lazily, per tenant, from the newest checkpoint and the log tail held
in the resource server's own storage.

To decide `action` on `target` for a token verified by §11.2.3:
1. **Freshness.** Each of these MUST allow decisions (§8.8): the root's revocation follower, the revocation follower
   of the token's org, and the grant log and revocation follower of the target's tenant. Otherwise deny with
   `freshness:<feed>:<level>`. `context.kith` reports the worst of them.
2. §8.9 step 2 for the token, against its own org's revocations.
3. `E := effective(P, target, now)` (§11.6), and `right := table.actions[action]`.
4. The **audience engine** holds the audience's policies, from its org's root (for Kin, the root), with only the
   root's sets as the principal's parents. The resource's parents are `chain(target)`, by K15's `Resource.parents`.
   The evaluator sets `context.grant`, overwriting anything the caller passed:

   ```json
   {"grant": {"granted": true, "right": "Mailbox.mayReadItems", "role": "editor", "owner": false,
              "admin": false, "flags": [], "link": false, "external": false, "tenant": "did:kith:acme…"}}
   ```

   `granted` is `right ∈ E.rights`. `external` is true when the principal is not homed in the target's tenant.
5. The **tenant engine** holds the tenant org's policies plus one added `permit(principal, action, resource);`, with
   the principal's memberships in the tenant's sets when it is homed there. So it denies exactly when a tenant forbid
   applies, and a tenant permit changes nothing.
6. Allow only if the audience engine allows, the tenant engine allows, and neither reports an evaluation error.

The audience's policy set MUST contain the one permit that turns grants into access:

```cedar
@id("kith:grant")
permit(principal, action, resource) when { context has grant && context.grant.granted };
```

Guardrails are ordinary forbids:

```cedar
@id("no-download")
forbid(principal, action == Action::"FileNode.download", resource)
  when { context has grant && context.grant.flags.contains("no_download") && !context.grant.owner };

@id("legal-stays-inside")
forbid(principal, action, resource in Drive::"legal")
  when { context has grant && context.grant.external };
```

The evaluator always sets `context.grant`, so `when { context has grant && … }` cannot error and skip the forbid.

**Cost.** The walk is a few hash lookups on a chain of 2 to 8 nodes: microseconds (estimate). An engine call costs 30
to 70 µs as shipped, 18 to 22 µs per row in a batch (`kith.md` §3.4, measured). No network call.

**How long a revoked grant is honoured.** Take a `grant.revoke`, a `link.revoke` or a `node.move` out of a shared
folder, sequenced at `t₀`. A verifier honours the old access until it applies that entry, and never after
`t₀ + max_staleness` of its grant-log policy: a heartbeat proven after `t₀` names a `seq` at or past the entry, so the
verifier holds it or is `behind`; and a verifier with no heartbeat proven after `t₀` stops deciding by
`t₀ + max_staleness`. Resource servers SHOULD set `fresh_for: 30, max_staleness: 120` for grant logs. Over the event
stream the usual delay is the stream's latency. Token lifetimes do not enter into it, since nothing per object is in a
token; memberships behind set subjects follow §11.3.

A tenant's hub is on that tenant's critical path: `max_staleness` after its last heartbeat, every node of the tenant is
denied, and its users' tokens run out within 15 minutes anyway. A hosted tenant hub needs more than one instance (K12).

**Following many hubs.** A resource server follows the root's revocation chain and, per tenant, the org's KEL,
revocation chain, policy root and grant log. All of it is signed, so any transport does: one follower per deployment
fanning entries out on its bus (R18), one multiplexed stream from a hub serving many orgs (§11.15), or a webhook into a
serverless deployment's queue.

## 11.11 Sealed nodes: grants and per-device keys

A grant on a sealed node lets the resource server serve ciphertext and accept writes. Reading also needs keys, and
those are wrapped to devices: each object is encrypted once and its content key wrapped separately to every recipient
key, with no account ring (§6.3, planned as K3; `requirements.md`, "Encryption per device, like Signal"). Grants and
keys are bound, not merged.
- **Personal nodes** (an account's own mailboxes, folders, calendars) have no ring. Each object's content key is wrapped
  to every recipient key of the owner: each active device's current receive key (§6.3.2), the recovery kit, and the
  org recovery readers and audit certs that the tenant's signed settings name for that account (K16). Nothing about
  these keys enters the log.
- **Shared containers.** A node more than one person reads has a ring (§6.2) whose readers are devices: every active
  device of every subject with a read right, their recovery kits, and the covering org recovery readers and audit
  certs. Objects' content keys are wrapped under the ring's epoch key, or sealed once to its epoch inbound key by a
  writer without the ring, such as the ingest server. A node becomes a container when first shared: a steward's client
  appends `node.rekeyed {node, ring, lineage: 0, reason: "shared"}`, re-wraps the node's objects under the ring and
  deletes their per-device wraps. A node below a container with no grants of its own uses the container's ring; one
  shared with more people gets its own ring, wrapped under its parent's (cryptree, `e2ee.md` §4.3).
- **The grant authorises, the share delivers.** A share (§6.3.1, planned as K4) delivers a ring key to one device or
  receive-only device, and names in `grant` the `version` of the grant it delivers keys for. A client accepts a ring key
  only if that grant exists and was not revoked as of the share's epoch, the recipient is a device of the grant's
  subject (or of a member of its set), and the sharer is a steward: a device of an identity that holds the node's share
  right, or of its owner.
- **Keys stay out of the log.** Shares change with every device added or rotated and every lineage, so the resource
  server stores them, not the hub. The log records authority only: `keys.attach {node, subject, version, lineage}`
  says a steward sealed that grant's keys to the subject's devices of the time, and turns `keys: "pending"` into
  `"attached"`. An operation made without keys (an administrator's grant, a submitted operation, an offline intent)
  stays `pending` until a steward's client delivers them; a submitter is not a steward. The subject's later devices
  get keys by history sync (K6) or from any steward, with no log entry.
- **History.** `cond.history_from` bounds the lineages and epochs a steward seals to the subject's devices, and each
  device gets only those within its own window: a phone added with "recent" history gets the last 90 days' lineages
  even when the grant allows more.
- **Removal.** `grant.revoke`, or removing one of a reader's devices, a recovery kit or an audit cert, removes access at
  the server within §11.10's bound and cannot take keys back. The container's `rekey` state becomes `due`; a steward's
  client starts a new lineage sealed to the remaining devices and appends `node.rekeyed {node, lineage, reason}`, after
  which the resource server refuses objects sealed under an older lineage. Until then, writes under the old lineage
  are protected by the server alone. Each new lineage costs one share per remaining device (7.5 MB at 15,000 devices,
  estimate), so removals in a large container SHOULD be batched to at most one new lineage per hour. A personal node
  needs no re-key: the resource server deletes the removed device's wraps and writers stop wrapping to it.

**Who can see a grant.** Node ids are opaque and node names are sealed, but the log shows the graph: who shares which
kind of node with whom, and when.
- The whole log: the tenant's hub, members of the charter's `admin_role` and of an `audit` role in the tenant org,
  and the charter's `submitters`. Readers authenticate with a session token (§3.3) whose `aud` is
  `<issuer>/v1/grants/<org>`. Checkpoint blocks go to the same readers.
- A subject sees the grants that name it. A holder of a node's share right sees every grant on the node and its
  ancestors ("others with access"). Anyone else with access sees only their own rights.
- A grant log MUST NOT be published to unauthenticated readers or on public IPFS (§8.12).
- A cross-tenant grant shows the subject's DID to the hub of the node's tenant.
- Per-device keys show the resource server something the log does not: which devices hold keys to which node and
  object, by key id (§6.3).

## 11.12 Listing

- **Shared with me.** The reverse index maps each subject key to the nodes that name it. The union over the
  principal's subject keys, across every tenant's replica, is RFC 9670's list of shared accounts and the "Shared with
  me" view. A resource server keeps one cross-tenant index, fed by its replicas.
- **Everything P can read in a tenant**: those nodes and the nodes P owns, with their descendants of the family not
  cut by a boundary. The resource server filters items by container (`WHERE container_id = ANY($1)`). One `effective`
  call per container decides a page of items and gives JMAP `myRights`.
- Grants need no partial evaluation; guardrails on item attributes are confirmed per page with the batch evaluator.
- Size: about 100 bytes per node and 200 per grant (estimate): 40 MB for 300,000 nodes and 50,000 grants.

## 11.13 Cross-tenant grants

- A grant lives in the log of its node's tenant, whoever the subject is. Beta shares a folder with Ada of Acme: Beta's
  hub sequences it, with Ada's DID or `{set, org: <Acme>}` as subject. Ada signs in at her home hub; the resource
  server verifies her token under Acme's charter and decides on Beta's replica. Beta's hub never sees her token.
- When Ada re-shares Beta's folder as its Manager, her own device signs; Beta's hub fetches her KEL from any mirror.
- Whether a tenant shares outside itself is up to its guardrails (forbids on `Grant.put` using `context.grant.external`)
  and the `no_external` flag. Personal accounts at the root's own hub are one more tenant.
- A grant to a person outlives their job: when Ada leaves Acme, a grant to her DID stands, and a grant to Acme's
  finance group stops matching her. Share with an org or its sets when the relationship is the organisation's.
- Revoking Acme's charter ends Ada's sign-ins, and with them her use of Beta's grant. Beta's log is untouched.

## 11.14 Offline changes and conflicts

- A device signs operations offline and queues them; their ids make resubmission safe. The hub decides each against
  the state when it sequences it. One the actor may no longer perform comes back `forbidden`, a sync issue.
- Changes are compare-and-swap: `grant.put` carries `base` and `node.move` carries `base_parent`. If someone changed
  the grant or moved the node meanwhile, the answer is `conflict` with the current state, and the person chooses. Kith
  never merges two permission changes.
- Removals do not conflict. A `grant.revoke` without `base` always applies, so a revocation made offline beats an
  upgrade made meanwhile. The client shows it as pending until it is sequenced.
- A sealed share needs the recipient's current devices and receive keys, so a share made offline is queued as an
  intent; the operation and the shares are made at reconnection.
- A device revoked while offline cannot submit its queue: its signatures no longer verify.

## 11.15 Hub API and library

| endpoint | does |
|----------|------|
| `POST /v1/grants/{org}/ops` | `{ops: [...]}`, at most 256 operations. Validates, sequences them in one entry, and answers with that entry, so the submitter's replica applies it at once. The same id with the same digest answers the original entry; with another digest, `409 id_reused`. Key shares never travel here (§11.11) |
| `GET /v1/grants/{org}?after=N&limit=M` | entries |
| `GET /v1/grants/{org}/events` | server-sent events `entry` and `heartbeat`. A hub serving many orgs also serves `GET /v1/grants/events?orgs=…` |
| `GET /v1/grants/{org}/heartbeat`, `…/checkpoint` | the newest heartbeat; the newest checkpoint |
| `POST /v1/grants/{org}/slice` | `{node}` or `{subject}`: the grants on a node and its ancestors, or naming a subject, with the checkpoint's proof blocks and the entries after it |
| `GET /v1/grants/{org}/history?node=…&subject=…` | the operations that touched them, with `seq` and time |

- Errors: `{"error", "op", "detail"}` with `forbidden`, `conflict` (with `current`), `invalid`, `stale_op`,
  `unknown_node`, `cycle`, `id_reused`, `not_chartered`, `rate_limited`.
- The log is the audit history: append-only, hash-chained, signed per entry and per operation; anchoring heads (§8.10)
  stops backdating. Kin's audit chain (`versioning.md` §4.7) refers to it by `(org, seq)`. A bundle-file hub has none.

Hub store, part of K12's `HubStore`, and `kith-core`'s feature `grants` (needs `authz`; no I/O, as `revoke`):

```rust
pub trait GrantStore: Send + Sync {
    /// Append one entry holding `ops`, atomically. Idempotent by op id.
    fn append(&self, org: &str, ops: &[SignedOp], key: &dyn Signer, now: i64) -> Result<Entry>;
    fn entries_after(&self, org: &str, after: u64, limit: usize) -> Result<Vec<Entry>>;
    fn op(&self, org: &str, id: &str) -> Result<Option<(u64, SignedOp)>>;
    fn history(&self, org: &str, node: Option<&NodeRef>, subject: Option<&Subject>, after: u64, limit: usize) -> Result<Vec<(u64, i64, SignedOp)>>;
    fn put_checkpoint(&self, cp: &Checkpoint) -> Result<()>;
    fn checkpoint(&self, org: &str) -> Result<Option<Checkpoint>>;
}

pub mod grants {
    pub struct NodeRef { pub kind: String, pub id: String }                   // {"type", "id"}
    pub enum Subject { Did(String), Set { org: String, set: String }, Org(String), Link(String) }
    pub struct Cond { pub nbf: Option<i64>, pub exp: Option<i64>, pub min_aal: Option<u8>, pub history_from: Option<i64> }
    pub enum OpBody { NodeCreate { .. }, NodeMove { .. }, NodeDelete { .. }, NodeRestrict { .. }, GrantPut { .. },
                      GrantRevoke { .. }, LinkPut { .. }, LinkRevoke { .. }, KeysAttach { .. }, NodeRekeyed { .. },
                      OwnerOffer { .. }, OwnerAccept { .. } }                 // members as in §11.8
    pub struct SignedOp { pub v: u32, pub org: String, pub id: String, pub iat: i64, pub by: String,
                          pub via: Option<String>, pub evidence: Option<Evidence>, pub body: OpBody, pub sigs: Vec<Sig> }
    impl SignedOp {
        pub fn signing_message(&self) -> Result<Vec<u8>>;
        pub fn sign(&mut self, by: &dyn Signer) -> Result<()>;               // K3's Signer: LocalSigner or a WebCrypto key
        pub fn verify(&self, actor: &KeyState, via: Option<&KeyState>) -> Result<()>;
        pub fn removes_only(&self) -> bool;
    }
    pub struct Entry { pub v: u32, pub org: String, pub seq: u64, pub prev: Option<String>, pub ts: i64, pub ops: Vec<SignedOp>, pub sigs: Vec<Sig> }
    pub struct Checkpoint { pub v: u32, pub org: String, pub seq: u64, pub head: String, pub root: String, pub ts: i64, pub sigs: Vec<Sig> }
    pub struct RightsTable { /* §11.4 */ }                                    // jmap(), from_json(), extend()
    pub struct Asker<'a> { pub did: &'a str, pub home_org: &'a str, pub aal: u8,
                           pub sets: &'a [(String, String)], pub link: Option<&'a str> }   // (org, set); a verified link id
    pub enum Target<'a> { Node(&'a NodeRef), Item { kind: &'a str, id: &'a str, containers: &'a [NodeRef] } }
    pub struct Effective { pub rights: BTreeSet<String>, pub flags: BTreeSet<String>, pub owner: bool, pub admin: bool, pub via: Vec<Via> }
    pub enum Refusal { Forbidden(String), Conflict(Value), Invalid(String), UnknownNode, Cycle, StaleOp }

    impl Replica {
        pub fn new(org: &str, table: RightsTable, admin_role: &str, policy: FreshnessPolicy) -> Self;
        pub fn from_checkpoint(store: &dyn BlockGet, cp: &Checkpoint, org: &KeyState, table: RightsTable, admin_role: &str, policy: FreshnessPolicy) -> Result<Self>;
        pub fn apply_entry(&mut self, org: &KeyState, kels: &dyn KelResolver, e: &Entry) -> Result<Applied>;   // lists skipped ops
        pub fn apply_heartbeat(&mut self, org: &KeyState, h: &Heartbeat, beacons: &dyn BeaconVerifier, now: i64) -> Result<()>;
        pub fn freshness(&mut self, now: i64) -> Freshness;
        pub fn check(&self, op: &SignedOp, actor: &Asker, now: i64) -> std::result::Result<(), Refusal>;   // §11.7: hub and followers
        pub fn effective(&self, who: &Asker, target: &Target, now: i64) -> Effective;                       // §11.6
        pub fn naming(&self, subject: &Subject) -> impl Iterator<Item = &NodeRef>;                          // §11.12
        pub fn descendants(&self, node: &NodeRef, family: &str) -> Vec<&NodeRef>;
        pub fn checkpoint_root(&self, store: &dyn BlockPut) -> Result<String>;
    }
    pub struct Decide<'a> { pub audience: &'a Engine, pub tenant: &'a Engine, pub replica: &'a mut Replica, pub feeds: &'a mut [&'a mut Follower] }
    pub fn authorize(d: Decide, token: &hubs::Verified, action: &str, target: &Target, ctx: &Value, now: i64) -> Result<AuthzDecision>;
    pub fn authorize_many(d: Decide, token: &hubs::Verified, checks: &[(&str, Target)], ctx: &Value, now: i64) -> Result<Vec<AuthzDecision>>;
}

pub mod hubs {
    pub struct Charter { /* §11.2.1 */ }
    pub struct Verified { pub claims: AccessClaims, pub charter: Charter }
    pub trait HomeOf { fn home(&self, did: &str) -> Option<String>; }         // §11.2.4
    impl HubSet {
        pub fn new(root: KeyState, policy: FreshnessPolicy) -> Self;
        pub fn set_root(&mut self, store: &dyn BlockGet, head: &PolicyHead) -> Result<()>;
        pub fn add_org(&mut self, state: KeyState) -> Result<()>;           // after the caller fetched and replayed its KEL
        pub fn verify_access_token(&self, token: &str, audience: &str, home: &dyn HomeOf, now: i64) -> Result<Verified>;   // §11.2.3
        pub fn follower(&mut self, org: &str) -> Option<&mut Follower>;     // the root's and each tenant's revocations
    }
}
```

The fetching (KELs, blocks, event streams, catch-up, reconnects) goes in a small `kith-feed` crate on `reqwest`, the
Rust counterpart of JS's `HubFeed`. `kith-core` stays free of I/O and builds for wasm32 (K2), so a client can check a
node slice offline.

## 11.16 Browsers: RP IDs and embedding

- Passkeys unlock nothing. They sign in and approve adding a device; sealed data is opened by per-device keys
  (§11.11), and no PRF is used (`requirements.md`, "How sealed data is unlocked").
- Each tenant hub sets `rp_id` to the tenant's registrable domain (`example.com` for `accounts.example.com`), so the
  tenant's own Kin origin (`mail.example.com`) can use the same passkeys to sign in and approve devices (K5, K6).
- Kin's hosted origin (`mail.cartercole.net` or `apps.cartercole.net`) serves personal accounts. Passkeys made so far
  at the root hub are bound to `accounts.cartercole.net`: they sign in at the hub, but cannot approve a device on the
  hosted origin. New ones are bound to `cartercole.net` (owner's decision; each device records its RP ID). A tenant's
  passkeys do not work on the hosted origin, since related origins allow only a short list, so tenant users use their
  tenant's origin.
- Embedding: hub pages send `frame-ancestors 'none'` and a `SameSite=Lax` cookie, so an embedded Kin signs in at the top
  level or in a pop-up. Kin's pages set `frame-ancestors` to the tenant's registered embedders, never `*`. A framed Kin
  gets storage partitioned by top-level site, so each embedding site is a separate Kith device for sealed data, with
  its own receive key and its own history sync (K6); cookies need `Partitioned`, and WebAuthn needs the embedder's
  `allow="publickey-credentials-get"` (from the specifications, not tested here).

## 11.17 Alternatives considered

| Alternative | Why it loses |
|-------------|--------------|
| Grants in the org's policy DAG, committed by `policy_root` | The org's quorum signs every change (Touch ID at the owner's root); no push and no freshness bound; §8.12's privacy problem. Kept for what changes rarely: policies, sets, charters |
| Kith also holds every item's placement (Zanzibar's parent tuples) | Puts the hub on mail delivery and upload, and fills replicas with edges that change nobody's access (§11.1). Zanzibar can, as a service called over the network |
| The resource server holds the whole tree and passes ancestors (K15 alone) | Folder moves and boundaries change access to whole subtrees, which the owner put in Kith; they would escape the audit log and every other verifier |
| Share rows in Kin's database (`kith.md` §4.1, the earlier plan) | Overruled by the owner. No actor signatures, no cross-tenant authority, no revocation bound |
| A separate grant service beside the hub | One more deployable and key, while the hub already authenticates users and holds the org's KEL and revocations. Anything holding a `sequence` key and the store can be split out later |
| Cedar template-linked policies, one per grant | `Engine` owns one fixed policy set; a million links slow every call; nothing to list from |
| Capability tokens per share (UCAN, Biscuit) | Revocation needs an online check anyway; holders cannot be listed |
| A check service called per request (SpiceDB, OpenFGA) | A round trip per decision, nothing offline, nothing a sealed client can verify |

## 11.18 Phasing

**Smallest version for Kin's first milestone** (hosted sealed mail, shared mailboxes, send-as delegation):
- nodes `Tenant`, `Account`, `Mailbox`, `Identity`; mailboxes sit under accounts, so mail needs no `node.move`;
- subjects `did` and same-tenant `set`; conditions `exp` and `min_aal`; no links, boundaries or flags;
- operations `node.create`, `node.delete`, `grant.put`, `grant.revoke`, `keys.attach`, `node.rekeyed`;
- the grant log, heartbeats, event stream and catch-up; no checkpoints (replay from 1 while logs are small);
- the Mailbox rights and Kin's `Identity` extension, compiled in and pinned by vectors;
- charters, the `issue` and `sequence` caps, the `hub` revocation, `HubSet`, `kith-feed`; the home rule from Kin's
  account records (§11.2.4);
- the two-engine evaluator on K7 and K15's parents; `grants.json` and `hubs.json` in Rust.

Before it: the root hub at `accounts.cartercole.net` runs in org mode (`--policy-org`; `cartertech-root/CEREMONY.md`
step 10 is pending), since a bundle-file hub has no org and no grant log.

**Then**, with files (M4): FileNode trees, `node.move`, boundaries and flags, links, checkpoints and slices with proofs,
calendars and address books. Before any cross-tenant guest: the `home` event. With hosted tenants beyond a handful:
many orgs in one hub process (K25). Later: set grants that charter hubs, challenged charters, JS and Python
evaluators, and partial evaluation for guardrails.

**Migration.** Kin stores no data yet, so nothing moves. Shares imported from Google Drive, Nextcloud or IMAP ACLs
during a customer's migration (`product.md` §8) become batches of submitted `grant.put` operations, marked by `via`.
Kith hubs from before this chapter keep working as single-org hubs with no grant log.

## 11.19 Not yet implemented, vectors and open questions

Nothing in this chapter is implemented. Vectors to add, written by `KITH_WRITE_VECTORS=1` as the others are:
- `test-vectors/grants.json`:
  - logs: valid entries with the replica after each; a fork; a gap; an entry signed without `sequence`; an operation
    with a forged actor signature, and one whose actor lacked the right (both skipped); an invalid move (detached);
  - decisions, with `context.grant` and reasons: a direct grant; inheritance from account to mailbox and down folders;
    a boundary, and the owner and an administrator past it; `exp`, `nbf`, `min_aal`; a set subject from the right org,
    and the same set name from another (no match); a link with and without its token; `no_download`; a flag not
    clearable below; an email in two mailboxes with an `all` right; a move that changes access; a cycle refused; a
    tenant permit that changes nothing and a tenant forbid that denies;
  - authority: granting more than one holds; `editors_share`; `base` conflicts; a revocation without `base` after an
    upgrade; resubmission and `id_reused`; a checkpoint root CID; `stale` and `behind` denying; `keys.attach` and
    `node.rekeyed` from a steward (applied) and from someone without the share right (skipped);
  - the withholding property: removing each entry, or each operation, in turn never allows more.
- `test-vectors/hubs.json`: a token verified through an `issue` device; an unchartered issuer; a revoked and an expired
  charter; a `kid` with no `issue` device; `aud` outside the charter; `org` mismatch; `aal` above `max_aal`; a subject
  not homed there; a tenant's `Role::god` that does not become the root's.

Open questions for Kin's owner:
1. Are tenant hubs run by CarterTech on the tenants' domains, by the tenants, or both? Hosted ones make K25 and their
   availability CarterTech's work.
2. Does CarterTech's quorum sign each charter (a Touch ID per tenant, recommended at launch), or a registrar under a
   set grant? Do charters take the challenged-delegation fields from the start?
3. Record a subject's home hub in its own KEL (a `home` event, recommended before cross-tenant guests), or only in
   Kin's account records?
4. May a hub sequence operations Kin submits for a user (third-party JMAP clients setting `shareWith`), or must every
   grant carry the granter's own device signature?
5. Is 120 s an acceptable bound on honouring a revoked grant, or do some actions need a synchronous check?
6. Cross-tenant sharing, including with personal CarterTech accounts: on, off, or a per-tenant allow-list?
7. May §10 (set grants) stay out of phase 1? With tenants as their own orgs and managers as grants, M1 needs only its
   follower code, though `requirements.md` records §10 as moving into phase 1.
8. `mail.cartercole.net` or `apps.cartercole.net`, and may new root-hub passkeys be bound to `cartercole.net`?
