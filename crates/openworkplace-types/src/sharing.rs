//! The client's side of shared mailboxes (`docs/shared-mailboxes.md`, section 6): the
//! operations, key shares and inbound records a device signs, what it checks before it
//! signs them, and the keys it accepts. The web client and the server's tests use this
//! one code; the server itself only checks what arrives.
//!
//! Nothing here takes the server's word for who may do what: the tenant's grant log is
//! followed and verified ([`follow`]), a person's keys are verified against their
//! identity ([`Person::recipients`]), and a share is accepted only from the identity
//! itself or a steward the verified log names ([`Keyring::accept`]). Which identity an
//! address belongs to *is* the server's word, so a person is added only after their
//! [`identity_fingerprint`] was compared.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use kith_core::grants::{
    Asker, Entry, Heartbeat, NoDirectory, NodeRef, OpBody, RekeyReason, Replica, ReplicaConfig,
    RightsTable, SignedOp, Subject, Target,
};
use kith_core::kel::{Event, KeyState, verify_log};
use kith_core::keys::VerifyOptions;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::shared::{InboundRecord, mailbox_node};
use crate::vault::ring::{GroupKeyring, TemporalKey};
use crate::vault::rkey::{self, HighWater, ReceiveKey, Recipient};
use crate::vault::share::{
    Access, DeviceScope, History, OpenedKey, ShareCheck, ShareKey, ShareLedger, ShareOpts, Sharer,
    seal_share, share_key_id,
};
use crate::vault::{ExchangeKey, Signer, hpke::X25519Secret, wrap::KeyId};
use crate::{AccountId, ObjectId};

/// The right that reading a shared mailbox takes.
pub const READ: &str = "Mailbox.mayReadItems";
/// The right that sharing it takes: its holders are the stewards.
pub const SHARE: &str = "Mailbox.mayShare";
/// Sending with only the identity in `From`.
pub const SEND_AS: &str = "Identity.maySendAs";
/// Sending with the identity in `From` and oneself in `Sender`.
pub const SEND_ON_BEHALF: &str = "Identity.maySendOnBehalf";
/// The right to grant sending as an identity.
pub const SHARE_IDENTITY: &str = "Identity.mayShare";
/// How old the server's confirmation of a sharing log may be, in seconds. Wider than the
/// server's own 120 s, since a browser's clock may be a few minutes off.
const LOG_MAX_AGE: i64 = 600;

/// Why a client did not do something with a shared mailbox.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SharingError {
    /// The sharing log does not verify, or does not extend the one seen before.
    #[error("the sharing log was refused: {0}")]
    Log(String),
    /// Somebody's keys do not verify.
    #[error("the keys of that person were refused: {0}")]
    Keys(String),
    /// A key share was refused.
    #[error("a key share was refused: {0}")]
    Share(String),
    /// This device does not hold the key the change needs.
    #[error("this browser does not hold the mailbox's current key")]
    MissingKey,
    /// Signing or sealing failed.
    #[error("the change could not be made: {0}")]
    Make(String),
}

fn made(e: impl std::fmt::Display) -> SharingError {
    SharingError::Make(e.to_string())
}

fn keys(e: impl std::fmt::Display) -> SharingError {
    SharingError::Keys(e.to_string())
}

fn log_refused(e: impl std::fmt::Display) -> SharingError {
    SharingError::Log(e.to_string())
}

/// A code for an identity, for two people to compare: the first 16 octets of SHA-256 of
/// the DID, which is itself derived from the identity's first keys.
pub fn identity_fingerprint(did: &str) -> String {
    let hash = Sha256::digest(did.as_bytes());
    let hex = HEXLOWER.encode(hash.get(..16).unwrap_or(&hash));
    hex.as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A key log, verified, which must be `did`'s.
pub fn verified_identity(did: &str, log: &[Event]) -> Result<KeyState, SharingError> {
    let state = verify_log(log, &VerifyOptions::default()).map_err(keys)?;
    if state.did != did {
        return Err(keys("the key log is of another identity"));
    }
    Ok(state)
}

// ------------------------------------------------------------------ what is sent

/// A sealed key share, with what the server needs to know about it. The statement
/// inside, which only its recipient reads, says the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// The body of one change to a shared mailbox (`ring`, `members`, `rekey`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct Change {
    /// Signed grant operations.
    pub ops: Vec<SignedOp>,
    /// Sealed key shares.
    pub shares: Vec<ShareUpload>,
    /// A new inbound-key record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inbound: Option<InboundRecord>,
}

/// Which of the past a device is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Past {
    /// Nothing before the current key.
    Nothing,
    /// From the first key published at or after this time, in Unix seconds.
    Since(i64),
    /// Everything the sharer holds.
    Everything,
}

impl Past {
    /// The history a [`crate::vault::share::HistoryGrant`] records for this choice.
    pub fn history(self) -> History {
        match self {
            Past::Nothing => History::NONE,
            Past::Since(since) => History::recent(since),
            Past::Everything => History::ALL,
        }
    }
}

/// An inbound record as the mailbox's state lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Published {
    /// The signed record.
    pub record: InboundRecord,
    /// When the server took it, in Unix seconds.
    pub published_at: i64,
}

// ------------------------------------------------------------------ people

/// A person's public keys, as `GET /api/directory` and the pending list give them.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    /// Their identity.
    pub did: String,
    /// An address of theirs, where the answer names one.
    #[serde(default)]
    pub address: Option<String>,
    /// Their key log.
    pub key_log: Vec<Event>,
    /// Their signed receive-key records.
    pub receive_keys: Vec<ReceiveKey>,
    /// Their signed device scope records.
    #[serde(default)]
    pub device_scopes: Vec<DeviceScope>,
}

/// What a device may reach by the newest of its scope records: everything without one,
/// and nothing if that record does not verify.
pub fn access_of(owner: &KeyState, device: &str, records: &[DeviceScope], now: i64) -> Access {
    let newest = records
        .iter()
        .filter(|r| r.device == device)
        .max_by_key(|r| r.n);
    match newest {
        None => Access::All,
        Some(record) => record
            .access_at(owner, now, &Access::All)
            .unwrap_or_else(|_| Access::Only(BTreeSet::new())),
    }
}

impl Person {
    /// The identity, verified, and the receive keys of its devices that may read `node`:
    /// whom a share of that mailbox is sealed to. `did` is who was asked for.
    pub fn recipients(
        &self,
        did: &str,
        replica: &Replica,
        node: &NodeRef,
        now: i64,
    ) -> Result<Vec<Recipient>, SharingError> {
        if self.did != did {
            return Err(keys("the answer is for another identity"));
        }
        let state = verified_identity(did, &self.key_log)?;
        let listed = rkey::recipients(&state, &self.receive_keys, &mut HighWater::default(), now)
            .map_err(keys)?;
        Ok(listed
            .into_iter()
            .filter(|r| r.receive_only || r.n > 0)
            .filter(|r| {
                let access = access_of(&state, &r.device, &self.device_scopes, now);
                replica.device_allows(&access, &Target::Node(node))
            })
            .collect())
    }
}

// ------------------------------------------------------------------ the log

/// `GET /api/grant-log/{org}`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantLog {
    /// The organisation.
    pub org: String,
    /// Every entry.
    pub entries: Vec<Entry>,
    /// The hub's newest confirmation.
    pub heartbeat: Heartbeat,
    /// The key logs the entries cite.
    pub key_logs: HashMap<String, Vec<Event>>,
}

/// The newest entry a device has seen of a log, so that a shorter or other log is
/// refused later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogHead {
    /// Its number.
    pub seq: u64,
    /// Its digest.
    pub digest: String,
}

/// Verify `org`'s sharing log and replay it. `held` is the newest entry seen before.
pub fn follow(
    log: &GrantLog,
    org: &str,
    held: Option<&LogHead>,
    now: i64,
) -> Result<Replica, SharingError> {
    if log.org != org {
        return Err(log_refused("it is another organisation's"));
    }
    let mut config = ReplicaConfig::default();
    config.policy.require_beacon = false;
    let mut replica = Replica::new(org, RightsTable::mail(), config);
    for entry in &log.entries {
        let applied = replica
            .apply_entry(&log.key_logs, &NoDirectory, entry)
            .map_err(log_refused)?;
        if !applied.skipped.is_empty() || applied.seq != entry.seq {
            return Err(log_refused("an entry does not apply in full"));
        }
        if let Some(held) = held
            && held.seq == entry.seq
            && entry.digest().map_err(log_refused)? != held.digest
        {
            return Err(log_refused("it differs from the one seen before"));
        }
    }
    if held.is_some_and(|h| replica.seq() < h.seq) || log.heartbeat.seq < replica.seq() {
        return Err(log_refused("it is shorter than the one seen before"));
    }
    if now.saturating_sub(log.heartbeat.ts) > LOG_MAX_AGE {
        return Err(log_refused(
            "it is old, or this computer's clock is far ahead",
        ));
    }
    let org_log = log
        .key_logs
        .get(org)
        .ok_or_else(|| log_refused("the organisation's keys are missing"))?;
    let state = verified_identity(org, org_log).map_err(log_refused)?;
    replica
        .apply_heartbeat(
            &state,
            &log.heartbeat,
            &|_| Err(kith_core::Error::Invalid("no beacon is expected".into())),
            now.max(log.heartbeat.ts),
        )
        .map_err(log_refused)?;
    Ok(replica)
}

/// The newest entry of a followed log.
pub fn head_of(replica: &Replica) -> Option<LogHead> {
    replica.head().map(|(seq, digest)| LogHead { seq, digest })
}

/// The rights `did` holds on `node` now, if its conditions are met at the highest
/// assurance: what the grant says, which the server decides again for each request.
pub fn rights_of(replica: &Replica, did: &str, node: &NodeRef, now: i64) -> BTreeSet<String> {
    let asker = Asker {
        did,
        home_org: None,
        aal: 3,
        sets: &[],
    };
    replica.effective(&asker, &Target::Node(node), now).rights
}

/// A grant to one identity, as the log has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Granted {
    /// Who.
    pub did: String,
    /// The rights, while its conditions hold.
    pub rights: BTreeSet<String>,
    /// The role it was given as.
    pub role: Option<String>,
    /// The id of the operation that last set it.
    pub version: String,
}

/// The grants on `node` itself that hold now, by identity.
pub fn grants_on(replica: &Replica, node: &NodeRef, now: i64) -> Vec<Granted> {
    let mut out: Vec<Granted> = replica
        .grants_on(node)
        .filter(|g| g.cond.holds(3, now))
        .filter_map(|g| match &g.subject {
            Subject::Did { did } => Some(Granted {
                did: did.clone(),
                rights: g.rights.clone(),
                role: g.role.clone(),
                version: g.version.clone(),
            }),
            Subject::Set { .. } => None,
        })
        .collect();
    out.sort_by(|a, b| a.did.cmp(&b.did));
    out
}

/// The stewards of a mailbox or shared folder: who may share it, and so whose shares
/// and keys count. They hold a grant on it, or own it or a node it lies in (a person's
/// shared folder lies in their own container).
pub fn stewards(replica: &Replica, node: &NodeRef, now: i64) -> Vec<String> {
    let mut out: Vec<String> = grants_on(replica, node, now)
        .into_iter()
        .map(|g| g.did)
        .chain(
            replica
                .chain(node)
                .into_iter()
                .flatten()
                .filter_map(|n| n.owner.clone()),
        )
        .filter(|did| rights_of(replica, did, node, now).contains(SHARE))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The rights of a mailbox role, as Kith defines it.
pub fn role_rights(role: &str) -> Vec<String> {
    RightsTable::mail()
        .role_rights("Mailbox", role)
        .map(|r| r.into_iter().collect())
        .unwrap_or_default()
}

// ------------------------------------------------------------------ signing

/// The device that signs, which is the session's.
pub struct Signing<'a> {
    /// Its identity.
    pub did: &'a str,
    /// Its id in the key log.
    pub device: &'a str,
    /// Its signing key.
    pub signer: &'a dyn Signer,
    /// The time, in Unix seconds.
    pub now: i64,
}

/// A share of `key` for one recipient, as the server takes it.
pub fn seal_upload(
    by: &Sharer<'_>,
    key: &TemporalKey,
    to: &Recipient,
    opts: &ShareOpts,
) -> Result<ShareUpload, SharingError> {
    let share = seal_share(&ShareKey::Container(key), to, by, opts).map_err(made)?;
    let purpose = serde_variant(&opts.purpose);
    Ok(ShareUpload {
        did: to.did.clone(),
        device: to.device.clone(),
        key_id: HEXLOWER.encode(&to.key_id.0),
        purpose,
        lineage: key.lineage,
        from_epoch: key.revision,
        since: opts.history.since,
        grant_version: opts.grant.clone(),
        share: BASE64URL_NOPAD.encode(&share),
    })
}

/// The wire name of a share's purpose.
fn serde_variant(purpose: &crate::vault::share::Purpose) -> String {
    use crate::vault::share::Purpose;
    match purpose {
        Purpose::Join => "join",
        Purpose::Lineage => "lineage",
        Purpose::History => "history",
    }
    .to_owned()
}

/// A reader of a mailbox whose devices are to be given a new key.
#[derive(Debug, Clone)]
pub struct Reader {
    /// The version of their grant.
    pub version: String,
    /// Their devices' receive keys.
    pub recipients: Vec<Recipient>,
}

impl Signing<'_> {
    fn sharer(&self) -> Sharer<'_> {
        Sharer {
            did: self.did,
            device: self.device,
            signer: self.signer,
        }
    }

    /// A signed grant operation with a random id.
    pub fn operation(&self, org: &str, body: OpBody) -> Result<SignedOp, SharingError> {
        let id = ObjectId::random().map_err(made)?.to_string();
        let mut op = SignedOp::new(org, &id, self.now, self.did, body);
        op.sign(self.signer).map_err(made)?;
        Ok(op)
    }

    /// The signed record of `key`'s inbound key at its epoch.
    pub fn inbound(&self, org: &str, key: &TemporalKey) -> Result<InboundRecord, SharingError> {
        InboundRecord::new(org, key, self.did, self.device, self.now)
            .and_then(|r| r.sign(self.signer))
            .map_err(made)
    }

    /// Give `subject` the rights on `node`.
    pub fn grant(
        &self,
        org: &str,
        node: NodeRef,
        subject: &str,
        rights: Vec<String>,
        role: Option<&str>,
    ) -> Result<SignedOp, SharingError> {
        self.operation(
            org,
            OpBody::GrantPut {
                node,
                subject: Subject::did(subject),
                rights,
                role: role.map(str::to_owned),
                cond: None,
                base: None,
            },
        )
    }

    /// Withdraw `subject`'s grant on `node`.
    pub fn revoke(
        &self,
        org: &str,
        node: NodeRef,
        subject: &str,
    ) -> Result<SignedOp, SharingError> {
        self.operation(
            org,
            OpBody::GrantRevoke {
                node,
                subject: Subject::did(subject),
            },
        )
    }

    /// Record that the keys of grant `version` have been shared.
    pub fn attach(
        &self,
        org: &str,
        account: AccountId,
        subject: &str,
        version: &str,
        lineage: u32,
    ) -> Result<SignedOp, SharingError> {
        self.operation(
            org,
            OpBody::KeysAttach {
                node: mailbox_node(account),
                subject: Subject::did(subject),
                version: version.into(),
                lineage: lineage.into(),
            },
        )
    }

    /// Record a mailbox's new key lineage.
    pub fn rekeyed(
        &self,
        org: &str,
        account: AccountId,
        lineage: u32,
        reason: RekeyReason,
    ) -> Result<SignedOp, SharingError> {
        self.operation(
            org,
            OpBody::NodeRekeyed {
                node: mailbox_node(account),
                ring: Some(account.to_string()),
                lineage: lineage.into(),
                reason,
            },
        )
    }

    /// `join` shares of `key` to each of `to`.
    pub fn join_shares(
        &self,
        key: &TemporalKey,
        to: &[Recipient],
        grant: Option<&str>,
    ) -> Result<Vec<ShareUpload>, SharingError> {
        let opts = ShareOpts::join(self.now).with_grant(grant.map(str::to_owned));
        to.iter()
            .map(|r| seal_upload(&self.sharer(), key, r, &opts))
            .collect()
    }

    /// A new mailbox's first ring: its key, shared to the creator's own devices.
    pub fn first_ring(
        &self,
        org: &str,
        account: AccountId,
        version: &str,
        ring: &GroupKeyring,
        own: &[Recipient],
    ) -> Result<Change, SharingError> {
        if own.is_empty() {
            return Err(keys("no device of yours has a receive key"));
        }
        let key = ring.temporal_key();
        Ok(Change {
            ops: vec![
                self.rekeyed(org, account, 0, RekeyReason::Shared)?,
                self.attach(org, account, self.did, version, 0)?,
            ],
            shares: self.join_shares(&key, own, None)?,
            inbound: Some(self.inbound(org, &key)?),
        })
    }

    /// The shares that give `to` the current key, and the past asked for, from the keys
    /// `held`: a `join` share of the key at `current` (lineage and epoch), and for a
    /// history one share of each lineage it reaches.
    pub fn key_shares(
        &self,
        held: &Keyring,
        mailbox: &MailboxKeys<'_>,
        past: Past,
        to: &[Recipient],
        grant: Option<&str>,
    ) -> Result<Vec<ShareUpload>, SharingError> {
        let account = mailbox.account.to_string();
        let (lineage, epoch) = mailbox.current;
        let current = held
            .at(&account, lineage, epoch)
            .ok_or(SharingError::MissingKey)?;
        let mut out = self.join_shares(&current, to, grant)?;
        if past == Past::Nothing {
            return Ok(out);
        }
        for (earlier, start) in held.earliest(&account) {
            if earlier > lineage {
                continue;
            }
            let key = match past {
                Past::Nothing => None,
                Past::Everything => Some(start),
                // The first epoch published since then; one only held from later on
                // starts there instead.
                Past::Since(since) => mailbox
                    .published
                    .iter()
                    .filter(|p| p.record.lineage == earlier && p.published_at >= since)
                    .map(|p| p.record.epoch)
                    .chain(mailbox.fresh.filter(|_| earlier == lineage))
                    .min()
                    .and_then(|first| start.at(first.max(start.revision))),
            };
            let Some(key) = key else {
                continue;
            };
            let opts =
                ShareOpts::history(past.history(), self.now).with_grant(grant.map(str::to_owned));
            for r in to {
                out.push(seal_upload(&self.sharer(), &key, r, &opts)?);
            }
        }
        Ok(out)
    }

    /// Add a member: their grant (unless `version` names one the organisation made),
    /// their keys, and any right to send. Giving no past, or a recent one older than
    /// every published key, starts a new epoch first.
    pub fn add_member(&self, held: &Keyring, add: &AddMember<'_>) -> Result<Change, SharingError> {
        let (lineage, epoch) = add.mailbox.current;
        let advance = match add.past {
            Past::Nothing => true,
            Past::Since(since) => !add
                .mailbox
                .published
                .iter()
                .any(|p| p.record.lineage == lineage && p.published_at >= since),
            Past::Everything => false,
        };
        let mut mailbox = add.mailbox;
        let mut change = Change::default();
        if advance {
            let next = epoch.checked_add(1).ok_or(SharingError::MissingKey)?;
            let key = held
                .at(&mailbox.account.to_string(), lineage, next)
                .ok_or(SharingError::MissingKey)?;
            change.inbound = Some(self.inbound(add.org, &key)?);
            mailbox.current = (lineage, next);
            mailbox.fresh = Some(next);
        }
        let version = match add.version {
            Some(version) => version.to_owned(),
            None => {
                let node = mailbox_node(mailbox.account);
                let put = self.grant(
                    add.org,
                    node,
                    add.member,
                    role_rights(add.role),
                    Some(add.role),
                )?;
                let id = put.id.clone();
                change.ops.push(put);
                id
            }
        };
        change
            .ops
            .push(self.attach(add.org, mailbox.account, add.member, &version, lineage)?);
        if let Some((identity, rights)) = &add.send
            && !rights.is_empty()
        {
            change.ops.push(self.grant(
                add.org,
                identity.clone(),
                add.member,
                rights.clone(),
                None,
            )?);
        }
        change.shares = self.key_shares(held, &mailbox, add.past, add.to, Some(&version))?;
        Ok(change)
    }

    /// A shared folder's first ring, which its owner makes (`docs/files.md`): the
    /// folder's node under the owner's container, unless the log has it (`create`), its
    /// first lineage, and the key shared to the owner's own devices.
    #[allow(clippy::too_many_arguments)]
    pub fn folder_ring(
        &self,
        org: &str,
        account: AccountId,
        parent: NodeRef,
        create: bool,
        ring: &GroupKeyring,
        own: &[Recipient],
    ) -> Result<Change, SharingError> {
        if own.is_empty() {
            return Err(keys("no device of yours has a receive key"));
        }
        let key = ring.temporal_key();
        let mut ops = Vec::new();
        if create {
            ops.push(self.operation(
                org,
                OpBody::NodeCreate {
                    node: mailbox_node(account),
                    parent,
                    owner: None,
                },
            )?);
        }
        ops.push(self.rekeyed(org, account, 0, RekeyReason::Shared)?);
        Ok(Change {
            ops,
            shares: self.join_shares(&key, own, None)?,
            inbound: Some(self.inbound(org, &key)?),
        })
    }

    /// [`Signing::rekey`] of a shared folder: the owner, who reads by no grant, keeps
    /// the key on their `own` devices, whether or not anyone else remains.
    #[allow(clippy::too_many_arguments)]
    pub fn folder_rekey(
        &self,
        org: &str,
        account: AccountId,
        lineage: u32,
        reason: RekeyReason,
        revoke: Vec<SignedOp>,
        readers: &[Reader],
        own: &[Recipient],
    ) -> Result<Change, SharingError> {
        if own.is_empty() {
            return Err(keys("no device of yours has a receive key"));
        }
        self.new_lineage(org, account, lineage, reason, revoke, readers, own)
    }

    /// Start lineage `lineage` of a mailbox with a fresh ring that no earlier key
    /// reaches, shared to the readers who remain, with any removals (`revoke`).
    pub fn rekey(
        &self,
        org: &str,
        account: AccountId,
        lineage: u32,
        reason: RekeyReason,
        revoke: Vec<SignedOp>,
        readers: &[Reader],
    ) -> Result<Change, SharingError> {
        self.new_lineage(org, account, lineage, reason, revoke, readers, &[])
    }

    #[allow(clippy::too_many_arguments)]
    fn new_lineage(
        &self,
        org: &str,
        account: AccountId,
        lineage: u32,
        reason: RekeyReason,
        revoke: Vec<SignedOp>,
        readers: &[Reader],
        own: &[Recipient],
    ) -> Result<Change, SharingError> {
        let mut ring = GroupKeyring::new(account.to_string());
        for _ in 0..lineage {
            ring.rekey();
        }
        let key = ring.temporal_key();
        let mut change = Change {
            ops: revoke,
            shares: Vec::new(),
            inbound: Some(self.inbound(org, &key)?),
        };
        change
            .ops
            .push(self.rekeyed(org, account, lineage, reason)?);
        for reader in readers {
            change.shares.extend(self.join_shares(
                &key,
                &reader.recipients,
                Some(&reader.version),
            )?);
        }
        change.shares.extend(self.join_shares(&key, own, None)?);
        if change.shares.is_empty() {
            return Err(keys(
                "no remaining reader has a device that can be given keys",
            ));
        }
        Ok(change)
    }
}

/// A shared mailbox's keys as its state describes them.
#[derive(Debug, Clone, Copy)]
pub struct MailboxKeys<'a> {
    /// The account.
    pub account: AccountId,
    /// The ring's lineage and epoch.
    pub current: (u32, u64),
    /// The published inbound records.
    pub published: &'a [Published],
    /// An epoch of the current lineage being published by this change.
    pub fresh: Option<u64>,
}

/// A member to add.
pub struct AddMember<'a> {
    /// The mailbox's organisation.
    pub org: &'a str,
    /// The mailbox's keys now.
    pub mailbox: MailboxKeys<'a>,
    /// Who.
    pub member: &'a str,
    /// `viewer` or `editor`.
    pub role: &'a str,
    /// The version of a grant the organisation already signed (a manager's).
    pub version: Option<&'a str>,
    /// The identity node and the rights to send as it.
    pub send: Option<(NodeRef, Vec<String>)>,
    /// Which of the past.
    pub past: Past,
    /// Their devices' receive keys.
    pub to: &'a [Recipient],
}

// ------------------------------------------------------------------ the keys held

/// The mailbox keys a device has accepted, which it keeps: a share is accepted once, and
/// the server never has the keys.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Keyring {
    keys: Vec<TemporalKey>,
    ledger: ShareLedger,
    /// Digests of the shares accepted, so that one listed again is passed over.
    seen: BTreeSet<String>,
    /// The newest entry seen of each organisation's sharing log.
    pub heads: BTreeMap<String, LogHead>,
    /// The organisation each mailbox was first seen in.
    pub orgs: BTreeMap<String, String>,
}

impl std::fmt::Debug for Keyring {
    /// Never the keys.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keyring")
            .field("keys", &self.keys.len())
            .finish_non_exhaustive()
    }
}

/// Whether a device can open a message of a shared mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// It holds the key.
    Open,
    /// It holds later keys only.
    Before,
    /// No key that late has arrived.
    Waiting,
}

fn digest(share: &[u8]) -> String {
    BASE64URL_NOPAD.encode(&Sha256::digest(share))
}

impl Keyring {
    /// Whether this share was accepted already.
    pub fn accepted(&self, share: &[u8]) -> bool {
        self.seen.contains(&digest(share))
    }

    /// Open a share of `account`'s ring with the receive key it is sealed to, check it
    /// ([`crate::vault::share::open_share`]) and keep its key.
    pub fn accept(
        &mut self,
        account: AccountId,
        share: &[u8],
        receive: &[ExchangeKey],
        check: &ShareCheck<'_>,
    ) -> Result<(), SharingError> {
        let refused = |why: String| SharingError::Share(why);
        let id = share_key_id(share).map_err(|e| refused(e.to_string()))?;
        let me = receive
            .iter()
            .find(|k| KeyId::of(&k.public()) == id)
            .ok_or_else(|| refused("it is sealed to a key this browser does not have".into()))?;
        // Admitted to a copy: a share that is refused leaves no trace.
        let mut ledger = self.ledger.clone();
        let opened = crate::vault::share::open_share(share, me, check, &mut ledger)
            .map_err(|e| refused(e.to_string()))?;
        let OpenedKey::Container(key) = opened.key else {
            return Err(refused("it is not a mailbox's key".into()));
        };
        if key.group != account.to_string() {
            return Err(refused("it is another mailbox's key".into()));
        }
        self.ledger = ledger;
        self.seen.insert(digest(share));
        if !self.keys.contains(&key) {
            self.keys.push(key);
        }
        Ok(())
    }

    fn reaching(&self, account: &str, lineage: u32, epoch: u64) -> Option<&TemporalKey> {
        self.keys
            .iter()
            .find(|k| k.group == account && k.lineage == lineage && k.revision <= epoch)
    }

    /// The key of `account` at `epoch` of `lineage`, if one held reaches it.
    pub fn at(&self, account: &str, lineage: u32, epoch: u64) -> Option<TemporalKey> {
        self.reaching(account, lineage, epoch)?.at(epoch)
    }

    /// The private key that mail sealed at `epoch` of `lineage` was sealed to.
    pub fn inbound_key(&self, account: &str, lineage: u32, epoch: u64) -> Option<ExchangeKey> {
        self.reaching(account, lineage, epoch)?.inbound_key(epoch)
    }

    /// Whether mail sealed at `epoch` of `lineage` can be opened, or why not.
    pub fn reach(&self, account: &str, lineage: u32, epoch: u64) -> Reach {
        if self.reaching(account, lineage, epoch).is_some() {
            Reach::Open
        } else if self
            .keys
            .iter()
            .any(|k| k.group == account && (k.lineage, k.revision) > (lineage, epoch))
        {
            Reach::Before
        } else {
            Reach::Waiting
        }
    }

    /// For each lineage held of `account`, the key that reaches furthest back.
    pub fn earliest(&self, account: &str) -> Vec<(u32, TemporalKey)> {
        let mut found: BTreeMap<u32, &TemporalKey> = BTreeMap::new();
        for key in self.keys.iter().filter(|k| k.group == account) {
            let held = found.entry(key.lineage).or_insert(key);
            if key.revision < held.revision {
                *held = key;
            }
        }
        found.into_iter().map(|(l, k)| (l, k.clone())).collect()
    }

    /// Whether a published record names another key than the one held for its epoch:
    /// mail would be sealed to someone else's key.
    pub fn contradicts(&self, record: &InboundRecord) -> bool {
        self.reaching(&record.node, record.lineage, record.epoch)
            .is_some_and(|key| !record.matches(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_stable_and_differs() {
        let one = identity_fingerprint("did:kith:a");
        assert_eq!(one.len(), 39);
        assert_eq!(one, identity_fingerprint("did:kith:a"));
        assert_ne!(one, identity_fingerprint("did:kith:b"));
    }

    #[test]
    fn roles_are_kiths() {
        assert_eq!(role_rights("viewer"), [READ]);
        let editor = role_rights("editor");
        assert!(editor.iter().any(|r| r == READ));
        assert!(editor.iter().all(|r| r != SHARE));
    }

    #[test]
    fn a_keyring_says_why_mail_cannot_be_opened() {
        let account = AccountId([1; 16]).to_string();
        let mut ring = GroupKeyring::new(account.clone());
        ring.advance();
        let mut held = Keyring::default();
        assert_eq!(held.reach(&account, 0, 0), Reach::Waiting);
        held.keys.push(ring.temporal_key());
        assert_eq!(held.reach(&account, 0, 0), Reach::Before);
        assert_eq!(held.reach(&account, 0, 1), Reach::Open);
        assert_eq!(held.reach(&account, 0, 9), Reach::Open);
        assert_eq!(held.reach(&account, 1, 0), Reach::Waiting);
        assert!(held.inbound_key(&account, 0, 0).is_none());
        assert!(!format!("{held:?}").contains("ratchet"));
        // Kept and read back.
        let kept = serde_ipld_dagcbor::to_vec(&held).expect("encodes");
        let back: Keyring = serde_ipld_dagcbor::from_slice(&kept).expect("decodes");
        assert_eq!(back.reach(&account, 0, 1), Reach::Open);
    }
}
