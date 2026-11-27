//! Shared mailboxes (`docs/shared-mailboxes.md`): each tenant's org and its copy of the
//! grant log, key rings with their inbound records and sealed shares, and which address
//! an `Identity` node names. Nothing here is trusted by itself: the caller verifies
//! bindings, signatures and the grant log. Who may read or change a row is decided from
//! the grant log, not here.

use async_trait::async_trait;
use openworkplace_types::{AccountId, AccountScope, MailboxId, TenantId};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::postgres::{Keys, bump, log, signed, unsigned};
use crate::{CrossTenant, Error, PgStore, Result};

/// A tenant's org, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgRow {
    /// The tenant.
    pub tenant: TenantId,
    /// The org's `did:kith`.
    pub org_did: String,
    /// `server` or `admins`: who holds the org's keys.
    pub custody: String,
    /// `admins_only` or `cartertech_share`: the choice for admin-held keys.
    pub recovery: String,
    /// The server's tag over the row.
    pub binding: Vec<u8>,
}

/// One entry of the server's copy of a grant log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEntry {
    /// Its number, from 1.
    pub seq: u64,
    /// Its digest.
    pub digest: String,
    /// The signed entry, as JSON.
    pub entry: String,
}

/// The key state of a shared mailbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RingRow {
    /// The current lineage.
    pub lineage: u32,
    /// The newest epoch with a published inbound key.
    pub epoch: u64,
    /// One more for every change.
    pub revision: u64,
    /// A reader or device lost access: new mail waits for a new lineage.
    pub rekey_due: bool,
    /// Why.
    pub reason: Option<String>,
}

/// A stored inbound-key record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundRow {
    /// Its lineage.
    pub lineage: u32,
    /// Its epoch.
    pub epoch: u64,
    /// The signed record, as JSON.
    pub record: String,
    /// Unix seconds.
    pub published_at: i64,
}

/// A sealed share to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewShare {
    /// The lineage whose key it carries.
    pub lineage: u32,
    /// The first epoch it opens.
    pub from_epoch: u64,
    /// The recipient identity.
    pub did: String,
    /// The recipient device.
    pub device: String,
    /// The receive key it is sealed to.
    pub key_id: [u8; 8],
    /// `join`, `lineage` or `history`.
    pub purpose: String,
    /// For a recent history, since when (Unix seconds).
    pub since: Option<i64>,
    /// The version of the grant it serves.
    pub grant_version: Option<String>,
    /// SHA-256 of `share`.
    pub digest: [u8; 32],
    /// The sealed share.
    pub share: Vec<u8>,
    /// Who uploaded it.
    pub uploader_did: String,
    /// With which device.
    pub uploader_device: String,
}

/// A stored share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareRow {
    /// Its number, unique in the tenant.
    pub no: i64,
    /// What was uploaded.
    pub share: NewShare,
}

/// A change to a shared mailbox's keys, made in one transaction.
#[derive(Debug, Clone, Default)]
pub struct SharingChange {
    /// The revision the caller checked against: none means there is no ring yet.
    pub expect: Option<u64>,
    /// The ring's new lineage and epoch, if they change. Starting a lineage clears
    /// `rekey_due`.
    pub ring: Option<(u32, u64)>,
    /// Inbound records to add.
    pub inbound: Vec<InboundRow>,
    /// Shares to add.
    pub shares: Vec<NewShare>,
    /// Shares to remove.
    pub remove: Vec<i64>,
}

/// An `Identity` node's address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityNodeRow {
    /// The node id.
    pub node: String,
    /// The account.
    pub account: AccountId,
    /// The address's mailbox.
    pub mailbox: MailboxId,
}

/// The rows of shared mailboxes. Every method but [`SharedStore::orgs`] acts for the
/// one tenant it is given.
#[async_trait]
pub trait SharedStore: CrossTenant {
    /// Every tenant that has an org.
    async fn orgs(&self) -> Result<Vec<OrgRow>>;

    /// The tenant's org.
    async fn tenant_org(&self, tenant: TenantId) -> Result<Option<OrgRow>>;

    /// Give a tenant its org. It has one for good: [`Error::OrgExists`].
    async fn insert_org(&self, row: &OrgRow) -> Result<()>;

    /// Change the recovery choice, with the row's new binding.
    async fn set_org_recovery(
        &self,
        tenant: TenantId,
        recovery: &str,
        binding: &[u8],
    ) -> Result<()>;

    /// The binding of `did` as an administrator of the tenant, if it is listed.
    async fn tenant_admin(&self, tenant: TenantId, did: &str) -> Result<Option<Vec<u8>>>;

    /// Whether the tenant lists any administrator.
    async fn has_admin(&self, tenant: TenantId) -> Result<bool>;

    /// List an administrator.
    async fn add_admin(&self, tenant: TenantId, did: &str, binding: &[u8]) -> Result<()>;

    /// The stored grant log after `after`, in order.
    async fn grant_entries(&self, tenant: TenantId, after: u64) -> Result<Vec<StoredEntry>>;

    /// Keep an entry. The same one twice is no change; another one with its number is
    /// [`Error::Forked`].
    async fn add_grant_entry(&self, tenant: TenantId, entry: &StoredEntry) -> Result<()>;

    /// Record which address an `Identity` node names. The same again is no change.
    async fn add_identity_node(
        &self,
        scope: AccountScope,
        node: &str,
        mailbox: MailboxId,
    ) -> Result<()>;

    /// The tenant's `Identity` node of this id.
    async fn identity_node(&self, tenant: TenantId, node: &str) -> Result<Option<IdentityNodeRow>>;

    /// The `Identity` nodes of an account.
    async fn identity_nodes(&self, scope: AccountScope) -> Result<Vec<IdentityNodeRow>>;

    /// A shared mailbox's key state, if it has a ring.
    async fn ring(&self, scope: AccountScope) -> Result<Option<RingRow>>;

    /// The accounts of the tenant that have a ring.
    async fn rings(&self, tenant: TenantId) -> Result<Vec<AccountId>>;

    /// Mark a new lineage as due, if it is not yet; new mail then waits.
    async fn mark_rekey_due(&self, scope: AccountScope, reason: &str) -> Result<()>;

    /// The inbound records, oldest lineage and epoch first.
    async fn inbound_records(&self, scope: AccountScope) -> Result<Vec<InboundRow>>;

    /// Every share of the mailbox that was not rejected.
    async fn ring_shares(&self, scope: AccountScope) -> Result<Vec<ShareRow>>;

    /// Apply a change in one transaction, advancing the ring's revision.
    /// [`Error::RecipientsChanged`] if the ring is not as `expect` says,
    /// [`Error::ShareExists`] for a share or record already held. Returns the new
    /// revision.
    async fn change_sharing(&self, scope: AccountScope, change: &SharingChange) -> Result<u64>;

    /// Remove a share its recipient refused; false if there is none such.
    async fn reject_share(
        &self,
        scope: AccountScope,
        no: i64,
        did: &str,
        device: &str,
    ) -> Result<bool>;
}

fn org(row: &PgRow) -> Result<OrgRow> {
    Ok(OrgRow {
        tenant: TenantId(row.try_get::<Uuid, _>("tenant")?.into_bytes()),
        org_did: row.try_get("org_did")?,
        custody: row.try_get("custody")?,
        recovery: row.try_get("recovery")?,
        binding: row.try_get("binding")?,
    })
}

fn lineage(n: i64) -> Result<u32> {
    u32::try_from(n).map_err(|_| Error::Invalid("stored lineage"))
}

fn constraint(e: sqlx::Error, names: &[&str], instead: Error) -> Error {
    match &e {
        sqlx::Error::Database(d) if d.constraint().is_some_and(|c| names.contains(&c)) => instead,
        _ => Error::Database(e),
    }
}

async fn ring_of(tx: &mut PgConnection, keys: Keys) -> Result<Option<RingRow>> {
    sqlx::query(
        "SELECT lineage, epoch, revision, rekey_due, reason FROM ring \
         WHERE tenant_no = $1 AND account_no = $2",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .fetch_optional(tx)
    .await?
    .map(|row| {
        Ok(RingRow {
            lineage: lineage(row.try_get("lineage")?)?,
            epoch: unsigned(row.try_get("epoch")?)?,
            revision: unsigned(row.try_get("revision")?)?,
            rekey_due: row.try_get("rekey_due")?,
            reason: row.try_get("reason")?,
        })
    })
    .transpose()
}

#[async_trait]
impl SharedStore for PgStore {
    async fn orgs(&self) -> Result<Vec<OrgRow>> {
        sqlx::query("SELECT tenant, org_did, custody, recovery, binding FROM openworkplace_orgs()")
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(org)
            .collect()
    }

    async fn tenant_org(&self, tenant: TenantId) -> Result<Option<OrgRow>> {
        let mut tx = self.begin(tenant).await?;
        let row = sqlx::query(
            "SELECT t.id AS tenant, o.org_did, o.custody, o.recovery, o.binding \
             FROM tenant_org o JOIN tenant t ON t.no = o.tenant_no \
             WHERE o.tenant_no = openworkplace_tenant_no()",
        )
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        row.as_ref().map(org).transpose()
    }

    async fn insert_org(&self, row: &OrgRow) -> Result<()> {
        let mut tx = self.begin(row.tenant).await?;
        sqlx::query(
            "INSERT INTO tenant_org (tenant_no, org_did, custody, recovery, binding) \
             VALUES (openworkplace_tenant_no(), $1, $2, $3, $4)",
        )
        .bind(&row.org_did)
        .bind(&row.custody)
        .bind(&row.recovery)
        .bind(row.binding.as_slice())
        .execute(&mut *tx)
        .await
        .map_err(|e| constraint(e, &["tenant_org_pkey", "tenant_org_did"], Error::OrgExists))?;
        tx.commit().await?;
        Ok(())
    }

    async fn set_org_recovery(
        &self,
        tenant: TenantId,
        recovery: &str,
        binding: &[u8],
    ) -> Result<()> {
        let mut tx = self.begin(tenant).await?;
        let set = sqlx::query(
            "UPDATE tenant_org SET recovery = $1, binding = $2 \
             WHERE tenant_no = openworkplace_tenant_no()",
        )
        .bind(recovery)
        .bind(binding)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        if set.rows_affected() != 1 {
            return Err(Error::NotFound("org"));
        }
        Ok(())
    }

    async fn tenant_admin(&self, tenant: TenantId, did: &str) -> Result<Option<Vec<u8>>> {
        let mut tx = self.begin(tenant).await?;
        let found = sqlx::query_scalar(
            "SELECT binding FROM tenant_admin \
             WHERE tenant_no = openworkplace_tenant_no() AND did = $1",
        )
        .bind(did)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(found)
    }

    async fn has_admin(&self, tenant: TenantId) -> Result<bool> {
        let mut tx = self.begin(tenant).await?;
        let any = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM tenant_admin \
             WHERE tenant_no = openworkplace_tenant_no())",
        )
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(any)
    }

    async fn add_admin(&self, tenant: TenantId, did: &str, binding: &[u8]) -> Result<()> {
        let mut tx = self.begin(tenant).await?;
        sqlx::query(
            "INSERT INTO tenant_admin (tenant_no, did, binding) \
             VALUES (openworkplace_tenant_no(), $1, $2) ON CONFLICT (tenant_no, did) DO NOTHING",
        )
        .bind(did)
        .bind(binding)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn grant_entries(&self, tenant: TenantId, after: u64) -> Result<Vec<StoredEntry>> {
        let mut tx = self.begin(tenant).await?;
        let rows = sqlx::query(
            "SELECT seq, digest, entry FROM grant_entry \
             WHERE tenant_no = openworkplace_tenant_no() AND seq > $1 ORDER BY seq",
        )
        .bind(signed(after)?)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        rows.iter()
            .map(|row| {
                Ok(StoredEntry {
                    seq: unsigned(row.try_get("seq")?)?,
                    digest: row.try_get("digest")?,
                    entry: row.try_get("entry")?,
                })
            })
            .collect()
    }

    async fn add_grant_entry(&self, tenant: TenantId, e: &StoredEntry) -> Result<()> {
        let mut tx = self.begin(tenant).await?;
        sqlx::query(
            "INSERT INTO grant_entry (tenant_no, seq, digest, entry) \
             VALUES (openworkplace_tenant_no(), $1, $2, $3) \
             ON CONFLICT (tenant_no, seq) DO NOTHING",
        )
        .bind(signed(e.seq)?)
        .bind(&e.digest)
        .bind(&e.entry)
        .execute(&mut *tx)
        .await?;
        let held: String = sqlx::query_scalar(
            "SELECT digest FROM grant_entry \
             WHERE tenant_no = openworkplace_tenant_no() AND seq = $1",
        )
        .bind(signed(e.seq)?)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        if held != e.digest {
            return Err(Error::Forked);
        }
        Ok(())
    }

    async fn add_identity_node(
        &self,
        scope: AccountScope,
        node: &str,
        mailbox: MailboxId,
    ) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        sqlx::query(
            "INSERT INTO identity_node (tenant_no, node_id, account_no, mailbox_id) \
             VALUES ($1, $2, $3, $4) ON CONFLICT (tenant_no, node_id) DO NOTHING",
        )
        .bind(keys.tenant)
        .bind(node)
        .bind(keys.account)
        .bind(mailbox.0)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn identity_node(&self, tenant: TenantId, node: &str) -> Result<Option<IdentityNodeRow>> {
        let mut tx = self.begin(tenant).await?;
        let row = sqlx::query(
            "SELECT n.node_id, a.id, n.mailbox_id FROM identity_node n \
             JOIN account a ON a.tenant_no = n.tenant_no AND a.no = n.account_no \
             WHERE n.tenant_no = openworkplace_tenant_no() AND n.node_id = $1",
        )
        .bind(node)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        row.as_ref().map(identity_row).transpose()
    }

    async fn identity_nodes(&self, scope: AccountScope) -> Result<Vec<IdentityNodeRow>> {
        let (mut tx, keys) = self.open(scope).await?;
        let rows = sqlx::query(
            "SELECT n.node_id, a.id, n.mailbox_id FROM identity_node n \
             JOIN account a ON a.tenant_no = n.tenant_no AND a.no = n.account_no \
             WHERE n.tenant_no = $1 AND n.account_no = $2 ORDER BY n.mailbox_id",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        rows.iter().map(identity_row).collect()
    }

    async fn ring(&self, scope: AccountScope) -> Result<Option<RingRow>> {
        let (mut tx, keys) = self.open(scope).await?;
        let ring = ring_of(&mut tx, keys).await?;
        tx.commit().await?;
        Ok(ring)
    }

    async fn rings(&self, tenant: TenantId) -> Result<Vec<AccountId>> {
        let mut tx = self.begin(tenant).await?;
        let found: Vec<Uuid> = sqlx::query_scalar(
            "SELECT a.id FROM ring r JOIN account a \
               ON a.tenant_no = r.tenant_no AND a.no = r.account_no \
             WHERE r.tenant_no = openworkplace_tenant_no() ORDER BY a.no",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(found
            .into_iter()
            .map(|a| AccountId(a.into_bytes()))
            .collect())
    }

    async fn mark_rekey_due(&self, scope: AccountScope, reason: &str) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        // The account's row first, as every writer: a delivery sees this before or after.
        let modseq = bump(&mut tx, keys).await?;
        let revision: Option<i64> = sqlx::query_scalar(
            "UPDATE ring SET rekey_due = true, reason = $3, revision = revision + 1 \
             WHERE tenant_no = $1 AND account_no = $2 AND NOT rekey_due RETURNING revision",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(reason)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(revision) = revision else {
            // Due already, or no ring: nothing changes.
            return Ok(());
        };
        log(&mut tx, keys, modseq, "ring", revision, "updated").await?;
        tx.commit().await?;
        Ok(())
    }

    async fn inbound_records(&self, scope: AccountScope) -> Result<Vec<InboundRow>> {
        let (mut tx, keys) = self.open(scope).await?;
        let rows = sqlx::query(
            "SELECT lineage, epoch, record, \
             extract(epoch FROM published_at)::bigint AS published FROM ring_inbound \
             WHERE tenant_no = $1 AND account_no = $2 ORDER BY lineage, epoch",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        rows.iter()
            .map(|row| {
                Ok(InboundRow {
                    lineage: lineage(row.try_get("lineage")?)?,
                    epoch: unsigned(row.try_get("epoch")?)?,
                    record: row.try_get("record")?,
                    published_at: row.try_get("published")?,
                })
            })
            .collect()
    }

    async fn ring_shares(&self, scope: AccountScope) -> Result<Vec<ShareRow>> {
        let (mut tx, keys) = self.open(scope).await?;
        let rows = sqlx::query(
            "SELECT * FROM ring_share WHERE tenant_no = $1 AND account_no = $2 \
             AND NOT rejected ORDER BY share_no",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        rows.iter().map(share_row).collect()
    }

    async fn change_sharing(&self, scope: AccountScope, change: &SharingChange) -> Result<u64> {
        let (mut tx, keys) = self.open(scope).await?;
        let modseq = bump(&mut tx, keys).await?;
        let held = ring_of(&mut tx, keys).await?;
        if held.as_ref().map(|r| r.revision) != change.expect {
            return Err(Error::RecipientsChanged);
        }
        let revision: i64 = match (&held, change.ring) {
            (None, Some((lineage, epoch))) => sqlx::query_scalar(
                "INSERT INTO ring (tenant_no, account_no, lineage, epoch) \
                 SELECT $1, no, $3, $4 FROM account \
                 WHERE tenant_no = $1 AND no = $2 AND kind IN ('shared', 'folder') \
                 RETURNING revision",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(i64::from(lineage))
            .bind(signed(epoch)?)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::NotFound("shared account"))?,
            (None, None) => return Err(Error::NotFound("ring")),
            (Some(old), new) => {
                let (lineage, epoch) = new.unwrap_or((old.lineage, old.epoch));
                // Neither ever goes back.
                if (lineage, epoch) < (old.lineage, old.epoch) && lineage <= old.lineage {
                    return Err(Error::Invalid("ring lineage or epoch"));
                }
                let rekeyed = lineage > old.lineage;
                sqlx::query_scalar(
                    "UPDATE ring SET lineage = $3, epoch = $4, revision = revision + 1, \
                     rekey_due = rekey_due AND NOT $5, \
                     reason = CASE WHEN $5 THEN NULL ELSE reason END \
                     WHERE tenant_no = $1 AND account_no = $2 RETURNING revision",
                )
                .bind(keys.tenant)
                .bind(keys.account)
                .bind(i64::from(lineage))
                .bind(signed(epoch)?)
                .bind(rekeyed)
                .fetch_one(&mut *tx)
                .await?
            }
        };
        for r in &change.inbound {
            sqlx::query(
                "INSERT INTO ring_inbound (tenant_no, account_no, lineage, epoch, record) \
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(i64::from(r.lineage))
            .bind(signed(r.epoch)?)
            .bind(&r.record)
            .execute(&mut *tx)
            .await
            .map_err(|e| constraint(e, &["ring_inbound_pkey"], Error::ShareExists))?;
        }
        for no in &change.remove {
            sqlx::query(
                "DELETE FROM ring_share WHERE tenant_no = $1 AND account_no = $2 \
                 AND share_no = $3",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(no)
            .execute(&mut *tx)
            .await?;
        }
        for s in &change.shares {
            let no: i64 = sqlx::query_scalar(
                "INSERT INTO ring_share (tenant_no, account_no, lineage, from_epoch, did, \
                 device, key_id, purpose, since, grant_version, digest, share, uploader_did, \
                 uploader_device) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, \
                 $13, $14) RETURNING share_no",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(i64::from(s.lineage))
            .bind(signed(s.from_epoch)?)
            .bind(&s.did)
            .bind(&s.device)
            .bind(s.key_id.as_slice())
            .bind(&s.purpose)
            .bind(s.since)
            .bind(&s.grant_version)
            .bind(s.digest.as_slice())
            .bind(s.share.as_slice())
            .bind(&s.uploader_did)
            .bind(&s.uploader_device)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| constraint(e, &["ring_share_once"], Error::ShareExists))?;
            log(&mut tx, keys, modseq, "share", no, "created").await?;
        }
        log(&mut tx, keys, modseq, "ring", revision, "updated").await?;
        tx.commit().await?;
        unsigned(revision)
    }

    async fn reject_share(
        &self,
        scope: AccountScope,
        no: i64,
        did: &str,
        device: &str,
    ) -> Result<bool> {
        let (mut tx, keys) = self.open(scope).await?;
        let modseq = bump(&mut tx, keys).await?;
        // The row goes; its digest need not be remembered, as the recipient refuses it
        // again.
        let gone = sqlx::query(
            "DELETE FROM ring_share WHERE tenant_no = $1 AND account_no = $2 AND share_no = $3 \
             AND did = $4 AND device = $5",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(no)
        .bind(did)
        .bind(device)
        .execute(&mut *tx)
        .await?;
        if gone.rows_affected() != 1 {
            return Ok(false);
        }
        log(&mut tx, keys, modseq, "share", no, "destroyed").await?;
        tx.commit().await?;
        Ok(true)
    }
}

fn identity_row(row: &PgRow) -> Result<IdentityNodeRow> {
    Ok(IdentityNodeRow {
        node: row.try_get("node_id")?,
        account: AccountId(row.try_get::<Uuid, _>("id")?.into_bytes()),
        mailbox: MailboxId(row.try_get("mailbox_id")?),
    })
}

fn share_row(row: &PgRow) -> Result<ShareRow> {
    Ok(ShareRow {
        no: row.try_get("share_no")?,
        share: NewShare {
            lineage: lineage(row.try_get("lineage")?)?,
            from_epoch: unsigned(row.try_get("from_epoch")?)?,
            did: row.try_get("did")?,
            device: row.try_get("device")?,
            key_id: row
                .try_get::<Vec<u8>, _>("key_id")?
                .try_into()
                .map_err(|_| Error::Invalid("stored key id"))?,
            purpose: row.try_get("purpose")?,
            since: row.try_get("since")?,
            grant_version: row.try_get("grant_version")?,
            digest: row
                .try_get::<Vec<u8>, _>("digest")?
                .try_into()
                .map_err(|_| Error::Invalid("stored digest"))?,
            share: row.try_get("share")?,
            uploader_did: row.try_get("uploader_did")?,
            uploader_device: row.try_get("uploader_device")?,
        },
    })
}
