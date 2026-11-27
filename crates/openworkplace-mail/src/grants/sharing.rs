//! Changes to who may do what (`docs/shared-mailboxes.md`, sections 5 and 6). Each
//! change is one request: the server checks all of it against the log as it would be,
//! has the hub sequence the operations (all or none), and only then keeps the shares and
//! records. A request sent again, after a failure between the two, is completed.
//!
//! The server cannot open a share. It checks that its uploader may share, that it is
//! sealed to a registered key of an active device which has a grant and whose scope
//! allows the mailbox, and that it was not uploaded before. The recipient checks the
//! signed statement inside (`kith_core::vault::share::open_share`).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use kith_core::grants::{
    Entry, KeyPos, NoDirectory, NodeRef, OpBody, Refusal, Replica, SignedOp, Subject, Target,
};
use kith_core::kel::KeyState;
use openworkplace_store::{InboundRow, NewShare, SharingChange};
use openworkplace_types::shared::{InboundRecord, mailbox_node};
use openworkplace_types::vault::rkey::{self, HighWater};
use openworkplace_types::vault::share::{Access, History, HistoryGrant, Scope, share_key_id};
use openworkplace_types::{AccountId, AccountScope, TenantId};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::ring::{READ, SHARE, holds};
use super::{Asking, GrantError, Grants, HubKeys, Refused, forbidden, invalid};

/// The largest sealed share.
const MAX_SHARE: usize = 4096;
/// The most shares of one request.
const MAX_SHARES: usize = 1000;
/// The rights a person may delegate on their identity or a shared one.
const DELEGABLE: [&str; 2] = ["Identity.maySendAs", "Identity.maySendOnBehalf"];

/// A sealed key share, with what the server needs to know about it. The statement
/// inside, which only its recipient reads, must say the same.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareUpload {
    /// The recipient identity.
    pub did: String,
    /// The recipient device.
    pub device: String,
    /// Hex id of the receive key it is sealed to.
    pub key_id: String,
    /// `join`, `lineage` or `history`.
    pub purpose: String,
    /// The lineage whose key it carries.
    pub lineage: u32,
    /// The first epoch it opens.
    pub from_epoch: u64,
    /// For a recent history, since when.
    #[serde(default)]
    pub since: Option<i64>,
    /// The `id` of the operation that made the grant it serves.
    #[serde(default)]
    pub grant_version: Option<String>,
    /// The sealed share, base64url.
    pub share: String,
}

/// What one change request holds.
#[derive(Debug, Clone, Default)]
pub struct SharingRequest {
    /// Signed grant operations.
    pub ops: Vec<SignedOp>,
    /// Sealed shares.
    pub shares: Vec<ShareUpload>,
    /// A new inbound-key record.
    pub inbound: Option<InboundRecord>,
    /// With [`Route::Shares`], the history a device of the caller's identity is given.
    pub history_grant: Option<HistoryGrant>,
}

/// Which change is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// A shared mailbox's first ring.
    Ring,
    /// New members, or a new epoch.
    Members,
    /// A new lineage, with any removals.
    Rekey,
    /// Shares alone: a device catching up.
    Shares,
}

fn hub_refused(r: Refused) -> GrantError {
    match r.code.as_str() {
        "forbidden" => GrantError::Forbidden(r.detail),
        "conflict" | "id_reused" => GrantError::Conflict(r.detail),
        "unknown_node" => GrantError::NotFound("node"),
        _ => GrantError::Invalid(r.detail),
    }
}

fn kith_refused(r: &Refusal) -> GrantError {
    hub_refused(Refused {
        code: r.code().into(),
        detail: r.to_string(),
    })
}

/// Whether every one of these operations is in the log already, as it is here.
fn sequenced(replica: &Replica, ops: &[SignedOp]) -> bool {
    !ops.is_empty()
        && ops.iter().all(|op| {
            replica
                .op_seen(&op.id)
                .is_some_and(|(_, digest)| op.digest().is_ok_and(|d| d == *digest))
        })
}

/// What a person's operation must be, before Kith's own rules: theirs, signed by the
/// session's device alone, for one identity.
fn theirs(op: &SignedOp, org: &str, who: &Asking, state: &KeyState) -> Result<(), GrantError> {
    if op.org != org {
        return Err(invalid("an operation is for another organisation"));
    }
    if op.by != who.did || op.via.is_some() {
        return Err(forbidden(
            "an operation must be signed in the session's name",
        ));
    }
    let key = state.device(&who.device).map(|d| d.key.as_str());
    if op.sigs.len() != 1 || op.sigs.iter().any(|s| Some(s.signer.as_str()) != key) {
        return Err(forbidden(
            "an operation must be signed by the session's device",
        ));
    }
    if matches!(op.body.subject(), Some(Subject::Set { .. })) {
        return Err(invalid("grants are made to identities, not to sets"));
    }
    Ok(())
}

impl Grants {
    /// The log as it would be after `who`'s operations, if every one may be made.
    async fn try_out(
        &self,
        replica: &Replica,
        who: &Asking,
        ops: &[SignedOp],
    ) -> Result<Replica, GrantError> {
        let state = self
            .key_state(&who.did)
            .ok_or_else(|| forbidden("the identity has no key log"))?;
        for op in ops {
            theirs(op, &replica.org, who, &state)?;
        }
        if ops.is_empty() || sequenced(replica, ops) {
            return Ok(replica.clone());
        }
        let org = self.key_state(&replica.org).ok_or(GrantError::Stale)?;
        let states: HashMap<String, KeyState> = [state, org]
            .into_iter()
            .map(|s| (s.did.clone(), s))
            .collect();
        let at = replica
            .ts()
            .map_or_else(|| self.now(), |t| t.max(self.now()));
        replica
            .prepare(ops, &states, &NoDirectory, at)
            .map_err(|(_, why)| kith_refused(&why))?;
        let keys = states
            .values()
            .map(|s| (s.did.clone(), KeyPos::of(s)))
            .collect::<BTreeMap<_, _>>();
        let mut entry = Entry::new(&replica.org, replica.head(), ops.to_vec(), at, keys);
        entry
            .sign(self.hub.sequencer())
            .map_err(|_| invalid("the operations could not be tried"))?;
        let mut after = replica.clone();
        let applied = after
            .apply_entry(&HubKeys(self.hub.as_ref()), &NoDirectory, &entry)
            .map_err(|e| invalid(e.to_string()))?;
        if let Some(skipped) = applied.skipped.first() {
            return Err(invalid(skipped.reason.clone()));
        }
        // The hub does not check the device's scope; the server does.
        for op in ops {
            if !after.device_allows(&who.access, &Target::Node(op.body.node())) {
                return Err(GrantError::DeviceScope);
            }
        }
        Ok(after)
    }

    /// Have the hub sequence operations, and follow the log to them.
    async fn submit(
        &self,
        tenant: TenantId,
        org: &str,
        ops: &[SignedOp],
    ) -> Result<(), GrantError> {
        self.hub.sequence(org, ops.to_vec()).map_err(hub_refused)?;
        self.sync(tenant).await?;
        // The change holds only once the replica has it.
        let replica = self.snapshot(tenant).await?;
        if sequenced(&replica, ops) {
            Ok(())
        } else {
            Err(GrantError::Stale)
        }
    }

    /// Sequence operations the org signed itself. The same ones again change nothing.
    pub async fn org_change(&self, tenant: TenantId, ops: &[SignedOp]) -> Result<(), GrantError> {
        let _changes = self.lock_changes(tenant).await;
        let replica = self.snapshot(tenant).await?;
        if sequenced(&replica, ops) {
            return Ok(());
        }
        if ops.iter().any(|op| op.by != replica.org) {
            return Err(invalid("not an operation of the organisation"));
        }
        self.submit(tenant, &replica.org, ops).await
    }

    /// Sequence a person's own operations, which the caller has checked to be ones the
    /// route takes. The same ones again change nothing.
    pub async fn own_change(
        &self,
        tenant: TenantId,
        who: &Asking,
        ops: &[SignedOp],
    ) -> Result<(), GrantError> {
        let _changes = self.lock_changes(tenant).await;
        let replica = self.snapshot(tenant).await?;
        self.try_out(&replica, who, ops).await?;
        if sequenced(&replica, ops) {
            return Ok(());
        }
        self.submit(tenant, &replica.org, ops).await
    }

    /// Delegate or withdraw sending (`grant.put` on an `Identity`), or revoke a grant,
    /// one's own on a shared mailbox included. No keys change hands; a revoked reader of
    /// a mailbox makes a new key lineage due.
    pub async fn change_grants(&self, who: &Asking, ops: &[SignedOp]) -> Result<(), GrantError> {
        let org = ops
            .first()
            .map(|op| op.org.clone())
            .ok_or_else(|| invalid("no operations"))?;
        let tenant = self
            .tenant_of(&org)
            .await?
            .ok_or(GrantError::NotFound("organisation"))?;
        for op in ops {
            let kind = op.body.node().kind.as_str();
            match &op.body {
                OpBody::GrantPut { rights, .. } if kind == "Identity" => {
                    if !rights.iter().all(|r| DELEGABLE.contains(&r.as_str())) {
                        return Err(forbidden(
                            "only sending may be delegated; the organisation key signs a manager",
                        ));
                    }
                }
                OpBody::GrantRevoke { .. } if kind == "Identity" || kind == "Mailbox" => {}
                _ => {
                    return Err(invalid(
                        "only grants on identities, and revocations, are taken here",
                    ));
                }
            }
        }
        let _changes = self.lock_changes(tenant).await;
        let replica = self.snapshot(tenant).await?;
        self.try_out(&replica, who, ops).await?;
        if !sequenced(&replica, ops) {
            self.submit(tenant, &org, ops).await?;
        }
        for op in ops {
            if op.body.node().kind == "Mailbox"
                && let Ok(account) = op.body.node().id.parse::<AccountId>()
            {
                let scope = AccountScope { tenant, account };
                self.check_rekey_held(scope).await?;
            }
        }
        Ok(())
    }

    /// What each route takes.
    async fn allowed(
        &self,
        route: Route,
        scope: AccountScope,
        replica: &Replica,
        request: &SharingRequest,
    ) -> Result<(), GrantError> {
        let node = mailbox_node(scope.account);
        let identities: Vec<String> = self
            .shared
            .identity_nodes(scope)
            .await?
            .into_iter()
            .map(|n| n.node)
            .collect();
        let mut rekeys = 0;
        for op in &request.ops {
            let on = op.body.node();
            let mine = *on == node || (on.kind == "Identity" && identities.contains(&on.id));
            if !mine {
                return Err(invalid("an operation is on another node"));
            }
            let fits = match &op.body {
                OpBody::GrantPut {
                    subject, rights, ..
                } => {
                    if rights.iter().any(|r| r.ends_with(".mayShare")) {
                        return Err(forbidden("the organisation key signs a new manager"));
                    }
                    if let Subject::Did { did } = subject
                        && *on == node
                        && holds(replica, did, &node, READ, self.now())
                        && !rights.iter().any(|r| r == READ)
                    {
                        return Err(forbidden(
                            "take reading away by revoking the grant and granting again",
                        ));
                    }
                    route != Route::Shares
                }
                OpBody::KeysAttach { .. } => route != Route::Shares && *on == node,
                OpBody::GrantRevoke { .. } => route == Route::Rekey,
                OpBody::NodeRekeyed { ring, .. } => {
                    rekeys += 1;
                    if ring.as_ref().is_some_and(|r| *r != node.id) {
                        return Err(invalid("the ring is named after its mailbox"));
                    }
                    matches!(route, Route::Ring | Route::Rekey) && *on == node
                }
                _ => false,
            };
            if !fits {
                return Err(invalid("an operation this request does not take"));
            }
        }
        if rekeys != usize::from(matches!(route, Route::Ring | Route::Rekey)) {
            return Err(invalid("a new lineage takes exactly one node.rekeyed"));
        }
        if matches!(route, Route::Ring | Route::Rekey) && request.inbound.is_none() {
            return Err(invalid("a new lineage needs its inbound record"));
        }
        if request.history_grant.is_some() && route != Route::Shares {
            return Err(invalid("a history grant goes with shares alone"));
        }
        Ok(())
    }

    /// Change a shared mailbox's grants and keys, as `who`.
    pub async fn share(
        &self,
        route: Route,
        scope: AccountScope,
        who: &Asking,
        request: &SharingRequest,
    ) -> Result<(), GrantError> {
        if request.shares.len() > MAX_SHARES {
            return Err(invalid("too many shares"));
        }
        let _changes = self.lock_changes(scope.tenant).await;
        let replica = self.snapshot(scope.tenant).await?;
        let node = mailbox_node(scope.account);
        // To someone without a grant, there is no such mailbox.
        if replica.node(&node).is_none() || !holds(&replica, &who.did, &node, READ, self.now()) {
            return Err(GrantError::NotFound("mailbox"));
        }
        if !replica.device_allows(&who.access, &Target::Node(&node)) {
            return Err(GrantError::DeviceScope);
        }
        self.allowed(route, scope, &replica, request).await?;
        let retry = sequenced(&replica, &request.ops);
        // Sharing keys of a lineage that is to be replaced helps nobody.
        let due = self.check_rekey_held(scope).await?;
        if due && matches!(route, Route::Members | Route::Shares) {
            return Err(GrantError::RekeyRequired);
        }
        let ring = self.shared.ring(scope).await?;
        match (&ring, route) {
            (Some(_), Route::Ring) if !retry => {
                return Err(GrantError::Conflict("the mailbox has a ring".into()));
            }
            (None, Route::Members | Route::Rekey | Route::Shares) => {
                return Err(GrantError::Conflict("the mailbox has no ring yet".into()));
            }
            _ => {}
        }
        let after = self.try_out(&replica, who, &request.ops).await?;

        // The ring afterwards.
        let current = ring.as_ref().map(|r| (r.lineage, r.epoch));
        let lineage = after
            .node(&node)
            .and_then(|n| n.lineage)
            .and_then(|l| u32::try_from(l).ok())
            .ok_or_else(|| invalid("the mailbox has no lineage"))?;
        let epoch = match (&request.inbound, current) {
            (Some(record), _) => record.epoch,
            (None, Some((_, epoch))) => epoch,
            (None, None) => 0,
        };
        match (route, current) {
            (Route::Ring, _) if lineage != 0 => {
                return Err(invalid("the first lineage is 0"));
            }
            (Route::Rekey, Some((old, _))) if lineage <= old && !retry => {
                return Err(invalid("a rekey starts a later lineage"));
            }
            (Route::Members | Route::Shares, Some((old, at))) => {
                if lineage != old {
                    return Err(GrantError::RekeyRequired);
                }
                if epoch < at {
                    return Err(invalid("an epoch never goes back"));
                }
            }
            _ => {}
        }

        let mut change = SharingChange {
            expect: ring.as_ref().map(|r| r.revision),
            ring: Some((lineage, epoch)).filter(|new| Some(*new) != current),
            ..SharingChange::default()
        };
        if let Some(record) = &request.inbound {
            if record.by.did != who.did || record.by.device != who.device {
                return Err(forbidden(
                    "an inbound record is published by the session's device",
                ));
            }
            self.verify_inbound(&after, scope, record, lineage, epoch)
                .await?;
            let json = serde_json::to_string(record).map_err(|_| invalid("inbound record"))?;
            let held = self
                .shared
                .inbound_records(scope)
                .await?
                .into_iter()
                .find(|r| r.lineage == lineage && r.epoch == epoch);
            match held {
                Some(held) if held.record == json => {}
                Some(_) => {
                    return Err(GrantError::Conflict(
                        "another inbound record is published for this epoch".into(),
                    ));
                }
                None => change.inbound.push(InboundRow {
                    lineage,
                    epoch,
                    record: json,
                    published_at: 0,
                }),
            }
        }
        if let Some(grant) = &request.history_grant {
            self.check_history_grant(who, grant).await?;
        }

        let held = self.shared.ring_shares(scope).await?;
        let mut new_lineage_shared = false;
        let mut digests = BTreeSet::new();
        for upload in &request.shares {
            let share = self
                .check_share(&after, scope, who, upload, (lineage, epoch))
                .await?;
            if let Some(grant) = &request.history_grant
                && share.did == grant.did
                && share.device == grant.device
                && share.purpose == "history"
                && history(&share.purpose, share.since).wider_than(&grant.history())
            {
                return Err(forbidden(
                    "a share reaches further back than its history grant",
                ));
            }
            new_lineage_shared |= share.lineage == lineage;
            if !digests.insert(share.digest) {
                return Err(invalid("a share is given twice"));
            }
            if held.iter().any(|h| h.share.digest == share.digest) {
                if retry {
                    continue;
                }
                return Err(openworkplace_store::Error::ShareExists.into());
            }
            change.shares.push(share);
        }
        if matches!(route, Route::Ring | Route::Rekey) && !new_lineage_shared {
            return Err(invalid(
                "share the new lineage's key with at least one device",
            ));
        }
        // What was shared with those who may no longer read goes.
        if route == Route::Rekey {
            for row in &held {
                let s = &row.share;
                if self.lost(&after, &node, &s.did, &s.device).await?.is_some() {
                    change.remove.push(row.no);
                }
            }
        }

        if !request.ops.is_empty() && !retry {
            self.submit(scope.tenant, &replica.org, &request.ops)
                .await?;
        }
        if let Some(grant) = &request.history_grant {
            let json = serde_json::to_string(grant).map_err(|_| invalid("history grant"))?;
            for account in self.directory.identity_scopes(&who.did).await? {
                self.store
                    .add_history_grant(account, &grant.device, &json)
                    .await?;
            }
        }
        if change.ring.is_some()
            || !change.inbound.is_empty()
            || !change.shares.is_empty()
            || !change.remove.is_empty()
        {
            self.shared.change_sharing(scope, &change).await?;
        }
        self.check_rekey_held(scope).await?;
        Ok(())
    }

    /// The history a device of `did` holds: its newest history grant's, or all of it.
    async fn device_history(&self, did: &str, device: &str) -> Result<History, GrantError> {
        let mut newest: Option<HistoryGrant> = None;
        for account in self.directory.identity_scopes(did).await? {
            for record in self.store.history_grants(account, device).await? {
                let grant: HistoryGrant =
                    serde_json::from_str(&record).map_err(|_| invalid("stored history grant"))?;
                if newest.as_ref().is_none_or(|n| grant.iat >= n.iat) {
                    newest = Some(grant);
                }
            }
        }
        Ok(newest.map_or(History::ALL, |g| g.history()))
    }

    async fn check_history_grant(
        &self,
        who: &Asking,
        grant: &HistoryGrant,
    ) -> Result<(), GrantError> {
        if grant.did != who.did || grant.by.device != who.device {
            return Err(forbidden(
                "a history grant is signed by the session's device for its own identity",
            ));
        }
        let state = self
            .key_state(&who.did)
            .ok_or_else(|| forbidden("the identity has no key log"))?;
        let own = self.device_history(&who.did, &who.device).await?;
        grant
            .verify(&state, own)
            .map_err(|e| forbidden(e.to_string()))
    }

    async fn check_share(
        &self,
        after: &Replica,
        scope: AccountScope,
        who: &Asking,
        s: &ShareUpload,
        ring: (u32, u64),
    ) -> Result<NewShare, GrantError> {
        let node: NodeRef = mailbox_node(scope.account);
        let bytes = BASE64URL_NOPAD
            .decode(s.share.as_bytes())
            .ok()
            .filter(|b| b.len() <= MAX_SHARE)
            .ok_or_else(|| invalid("a share is base64url of at most 4096 bytes"))?;
        let key_id: [u8; 8] = HEXLOWER
            .decode(s.key_id.as_bytes())
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| invalid("a key id is 16 hex digits"))?;
        if share_key_id(&bytes).map_or(true, |id| id.0 != key_id) {
            return Err(invalid(
                "a share is not sealed to the key it is listed with",
            ));
        }
        // Everyone given a key has a grant, an active device, and a scope that allows.
        if !holds(after, &s.did, &node, READ, self.now()) {
            return Err(forbidden("a share is addressed to someone without a grant"));
        }
        let state = self
            .key_state(&s.did)
            .filter(|state| state.device(&s.device).is_some())
            .ok_or_else(|| forbidden("a share is addressed to no active device"))?;
        let access: Access = self.directory.device_access(&state, &s.device).await?;
        if !after.device_allows(&access, &Target::Node(&node)) {
            return Err(forbidden(
                "the recipient device's scope excludes the mailbox",
            ));
        }
        let mut registered = false;
        for account in self.directory.identity_scopes(&s.did).await? {
            let keys = self.directory.identity_keys(account).await?;
            let listed =
                rkey::recipients(&state, &keys.records, &mut HighWater::default(), self.now())
                    .map_err(|_| invalid("the recipient's receive keys do not verify"))?;
            registered |= listed.iter().any(|r| {
                r.device == s.device && r.key_id.0 == key_id && (r.receive_only || r.n > 0)
            });
        }
        if !registered {
            return Err(invalid(
                "the key is not the device's registered receive key",
            ));
        }
        if !matches!(s.purpose.as_str(), "join" | "lineage" | "history") {
            return Err(invalid("a share's purpose is join, lineage or history"));
        }
        let past = s.purpose == "history";
        if s.since.is_some() && !past {
            return Err(invalid("only a history share has a since"));
        }
        let (lineage, epoch) = ring;
        let fits = if past {
            s.lineage <= lineage
        } else {
            s.lineage == lineage
        };
        if !fits || (s.lineage == lineage && s.from_epoch > epoch) {
            return Err(invalid(
                "a share is for a lineage or epoch the ring does not have",
            ));
        }
        if s.did != who.did {
            if !holds(after, &who.did, &node, SHARE, self.now()) {
                return Err(forbidden("only a steward shares with others"));
            }
            let version = after
                .grant(&node, &Subject::did(s.did.clone()))
                .map(|g| g.version.as_str());
            if s.grant_version.is_none() || s.grant_version.as_deref() != version {
                return Err(GrantError::Conflict(
                    "a share names the recipient's current grant".into(),
                ));
            }
        }
        if past {
            let own = self.device_history(&who.did, &who.device).await?;
            let wanted = history(&s.purpose, s.since);
            if wanted.wider_than(&own) || own.scope == Scope::None {
                return Err(forbidden(
                    "a share reaches further back than the sharer's own",
                ));
            }
        }
        Ok(NewShare {
            lineage: s.lineage,
            from_epoch: s.from_epoch,
            did: s.did.clone(),
            device: s.device.clone(),
            key_id,
            purpose: s.purpose.clone(),
            since: s.since,
            grant_version: s.grant_version.clone(),
            digest: Sha256::digest(&bytes).into(),
            share: bytes,
            uploader_did: who.did.clone(),
            uploader_device: who.device.clone(),
        })
    }
}

/// The history a share of this purpose reaches.
fn history(purpose: &str, since: Option<i64>) -> History {
    match (purpose, since) {
        ("history", Some(since)) => History::recent(since),
        ("history", None) => History::ALL,
        _ => History::NONE,
    }
}
