//! A shared mailbox's key ring as the server sees it: whether a new lineage is due
//! (section 6.5), and the one inbound key mail is sealed to (section 7).

use std::collections::BTreeSet;

use kith_core::grants::{Asker, NodeRef, Replica, Target};
use openworkplace_store::RingRow;
use openworkplace_types::AccountScope;
use openworkplace_types::meta::RingEpoch;
use openworkplace_types::shared::{InboundRecord, mailbox_node};
use openworkplace_types::vault::rkey::Recipient;
use openworkplace_types::vault::share::Access;
use openworkplace_types::vault::wrap::KeyId;
use serde::{Deserialize, Serialize};
use tokio::time::{Duration, Instant};

use super::{GrantError, Grants};
use crate::directory::{DirectoryError, Recipients};

/// The right that reading a shared mailbox takes.
pub(super) const READ: &str = "Mailbox.mayReadItems";
/// The right that sharing it takes: its holders are the stewards.
pub(super) const SHARE: &str = "Mailbox.mayShare";

/// The longest a decision's heartbeat may age (spec 11.10).
const BOUND: i64 = 120;

/// What is remembered of a ring outside the database (`crate::Marks`), which could
/// otherwise lose the sign that a revoked device holds its key.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct RingMark {
    /// The newest lineage seen.
    lineage: u32,
    /// The devices, with their identities, that were given or made a key of it.
    holders: BTreeSet<(String, String)>,
    /// The newest lineage and epoch sealed to: never gone back on.
    sealed: Option<(u32, u64)>,
}

impl RingMark {
    fn hold(&mut self, lineage: u32, holders: impl IntoIterator<Item = (String, String)>) {
        if lineage > self.lineage {
            self.lineage = lineage;
            self.holders.clear();
        }
        if lineage == self.lineage {
            self.holders.extend(holders);
        }
    }
}

fn ring_mark(scope: AccountScope) -> String {
    format!("ring-{}", scope.account)
}

/// Whether `did` holds `right` on `node` now, at the highest assurance: whether the
/// grant exists, not whether a session meets its conditions.
pub(super) fn holds(replica: &Replica, did: &str, node: &NodeRef, right: &str, now: i64) -> bool {
    let asker = Asker {
        did,
        home_org: None,
        aal: 3,
        sets: &[],
    };
    replica
        .effective(&asker, &Target::Node(node), now)
        .rights
        .contains(right)
}

impl Grants {
    /// Why a device of `did` may no longer hold the current keys of `node`, if so.
    pub(super) async fn lost(
        &self,
        replica: &Replica,
        node: &NodeRef,
        did: &str,
        device: &str,
    ) -> Result<Option<&'static str>, GrantError> {
        if !holds(replica, did, node, READ, self.now()) {
            return Ok(Some("revoked"));
        }
        let Some(state) = self.key_state(did) else {
            return Ok(Some("device"));
        };
        if state.device(device).is_none() {
            return Ok(Some("device"));
        }
        let access = self.directory.device_access(&state, device).await?;
        let inside = access == Access::All || replica.device_allows(&access, &Target::Node(node));
        Ok((!inside).then_some("device"))
    }

    /// Why the ring needs a new lineage now, if it does.
    pub(super) async fn due(
        &self,
        replica: &Replica,
        scope: AccountScope,
        ring: &RingRow,
    ) -> Result<Option<&'static str>, GrantError> {
        let node = mailbox_node(scope.account);
        if ring.rekey_due {
            return Ok(Some("due"));
        }
        let Some(state) = replica.node(&node) else {
            return Ok(Some("revoked"));
        };
        if state.rekey_due {
            return Ok(Some("revoked"));
        }
        if state.lineage != Some(u64::from(ring.lineage)) {
            return Ok(Some("lineage"));
        }
        // Everyone who was given a key of this lineage must still be able to read.
        let mut holders: BTreeSet<(String, String)> = self
            .shared
            .ring_shares(scope)
            .await?
            .into_iter()
            .map(|row| row.share)
            .filter(|s| s.lineage == ring.lineage)
            .map(|s| (s.did, s.device))
            .collect();
        // And whoever published a key of it, who knows it too.
        for row in self.shared.inbound_records(scope).await? {
            if row.lineage != ring.lineage {
                continue;
            }
            let Ok(record) = serde_json::from_str::<InboundRecord>(&row.record) else {
                return Ok(Some("record"));
            };
            holders.insert((record.by.did, record.by.device));
        }
        // Rows can be deleted from the database; who was seen to hold the key stays.
        let mark = self.note_holders(scope, ring.lineage, holders)?;
        if mark.lineage > ring.lineage {
            return Ok(Some("lineage"));
        }
        for (did, device) in &mark.holders {
            if let Some(why) = self.lost(replica, &node, did, device).await? {
                return Ok(Some(why));
            }
        }
        Ok(None)
    }

    pub(super) fn note_holders(
        &self,
        scope: AccountScope,
        lineage: u32,
        holders: BTreeSet<(String, String)>,
    ) -> Result<RingMark, DirectoryError> {
        Ok(self
            .directory
            .marks()
            .raise(&ring_mark(scope), |mark: &mut RingMark| {
                mark.hold(lineage, holders)
            })?)
    }

    /// Check one ring, and record that a new lineage is due if it is. Returns whether.
    pub async fn check_rekey(&self, scope: AccountScope) -> Result<bool, GrantError> {
        let _changes = self.lock_changes(scope.tenant).await;
        self.check_rekey_held(scope).await
    }

    /// [`Grants::check_rekey`] while changes are already held off.
    pub(super) async fn check_rekey_held(&self, scope: AccountScope) -> Result<bool, GrantError> {
        let replica = self.snapshot(scope.tenant).await?;
        let Some(ring) = self.shared.ring(scope).await? else {
            return Ok(false);
        };
        match self.due(&replica, scope, &ring).await? {
            None => Ok(false),
            Some(why) => {
                if !ring.rekey_due {
                    self.shared.mark_rekey_due(scope, why).await?;
                    tracing::info!(account = %scope.account, reason = why, "a new key is due");
                }
                Ok(true)
            }
        }
    }

    /// The one key mail to a shared mailbox is sealed to: the newest published inbound
    /// key, only while the log is confirmed, the ring is current and the record's
    /// publisher is still a steward. Otherwise the mail waits.
    pub async fn ring_recipient(&self, scope: AccountScope) -> Result<Recipients, DirectoryError> {
        match self.ring_key(scope).await {
            Ok(found) => Ok(found),
            Err(GrantError::Stale) => Err(DirectoryError::Stale),
            Err(GrantError::RekeyRequired) => Err(DirectoryError::RekeyDue),
            Err(GrantError::Directory(e)) => Err(e),
            Err(GrantError::Store(e)) => Err(e.into()),
            Err(GrantError::NotFound(_)) => Err(DirectoryError::NoRecipient),
            Err(e) => {
                tracing::warn!(account = %scope.account, "a shared key was refused: {e}");
                Err(DirectoryError::Untrusted("inbound key record"))
            }
        }
    }

    async fn ring_key(&self, scope: AccountScope) -> Result<Recipients, GrantError> {
        if self.check_rekey(scope).await? {
            return Err(GrantError::RekeyRequired);
        }
        let ring = self
            .shared
            .ring(scope)
            .await?
            .ok_or(GrantError::NotFound("key ring"))?;
        let record = self
            .shared
            .inbound_records(scope)
            .await?
            .into_iter()
            .find(|r| r.lineage == ring.lineage && r.epoch == ring.epoch)
            .ok_or(GrantError::NotFound("inbound key"))?;
        let record: InboundRecord = serde_json::from_str(&record.record)
            .map_err(|_| super::invalid("stored inbound record"))?;
        let mut followed = self.ready(scope.tenant).await?;
        let now = self.now();
        let age = followed.replica.freshness(now).age.unwrap_or(BOUND);
        self.verify_inbound(&followed.replica, scope, &record, ring.lineage, ring.epoch)
            .await?;
        let at = (ring.lineage, ring.epoch);
        let mark = self
            .directory
            .marks()
            .raise(&ring_mark(scope), |mark: &mut RingMark| {
                mark.sealed = mark.sealed.max(Some(at));
            })
            .map_err(DirectoryError::from)?;
        if mark.sealed > Some(at) {
            return Err(super::invalid("the ring went back"));
        }
        let key = record
            .public_key()
            .map_err(|_| super::invalid("inbound key"))?;
        let left = u64::try_from(BOUND.saturating_sub(age)).unwrap_or(0);
        Ok(Recipients {
            keys: vec![Recipient {
                did: record.by.did,
                device: record.by.device,
                key,
                key_id: KeyId::of(&key),
                n: 0,
                receive_only: false,
            }],
            revision: ring.revision,
            ring: Some(RingEpoch {
                lineage: ring.lineage,
                epoch: ring.epoch,
            }),
            fresh_until: Instant::now().checked_add(Duration::from_secs(left)),
        })
    }

    /// Check an inbound record against the log and the publisher's key log.
    pub(super) async fn verify_inbound(
        &self,
        replica: &Replica,
        scope: AccountScope,
        record: &InboundRecord,
        lineage: u32,
        epoch: u64,
    ) -> Result<(), GrantError> {
        let node = mailbox_node(scope.account);
        if record.org != replica.org || record.node != node.id {
            return Err(super::invalid("the inbound record is for another mailbox"));
        }
        if record.lineage != lineage || record.epoch != epoch {
            return Err(super::invalid(
                "the inbound record is not for the current lineage and epoch",
            ));
        }
        if replica.node(&node).and_then(|n| n.lineage) != Some(u64::from(lineage)) {
            return Err(super::invalid("not the node's current lineage"));
        }
        let state = self
            .key_state(&record.by.did)
            .ok_or_else(|| super::forbidden("the publisher has no key log"))?;
        record
            .verify_signature(&state)
            .map_err(|e| super::forbidden(e.to_string()))?;
        if !holds(replica, &record.by.did, &node, SHARE, self.now()) {
            return Err(super::forbidden("the publisher is not a steward"));
        }
        let access = self
            .directory
            .device_access(&state, &record.by.device)
            .await?;
        if !replica.device_allows(&access, &Target::Node(&node)) {
            return Err(GrantError::DeviceScope);
        }
        Ok(())
    }
}
