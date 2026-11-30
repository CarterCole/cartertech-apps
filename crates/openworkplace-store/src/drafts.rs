//! Drafts (`docs/drafts.md`): sealed records of unsent messages, the sealed files
//! attached to them, and their key wraps.
//!
//! A save names the revision it replaces, and applies only if the keys it wrapped to
//! are still the current ones. Whether it carries the right wraps is for the caller.

use std::collections::BTreeSet;

use async_trait::async_trait;
use openworkplace_types::{AccountScope, ObjectId};
use sqlx::{PgConnection, Row};

use crate::files::{KeyGuard, check_guard};
use crate::postgres::{Keys, signed, unsigned};
use crate::{Error, PgStore, Result};

/// A content key wrapped to one recipient key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftWrapRow {
    /// The object whose key it is.
    pub object: ObjectId,
    /// The recipient key.
    pub key_id: [u8; 8],
    /// The wrap.
    pub wrap: Vec<u8>,
}

/// A saved draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftRow {
    /// Its id, which its writer chose.
    pub id: ObjectId,
    /// Counts the saves, from 1.
    pub revision: u32,
    /// The sealed record's object id.
    pub object: ObjectId,
    /// The sealed record.
    pub record: Vec<u8>,
    /// When it was saved, in Unix seconds.
    pub saved: i64,
    /// Each attached file's content object and sealed length.
    pub attachments: Vec<(ObjectId, u64)>,
    /// The wraps of the record's and the attachments' keys.
    pub wraps: Vec<DraftWrapRow>,
}

/// A save of a draft.
#[derive(Debug, Clone)]
pub struct DraftSave {
    /// The draft.
    pub id: ObjectId,
    /// The revision it replaces; none makes the draft.
    pub base: Option<u32>,
    /// The new record's object id.
    pub object: ObjectId,
    /// The new sealed record.
    pub record: Vec<u8>,
    /// Every file the draft has now.
    pub attachments: BTreeSet<ObjectId>,
    /// Wraps of the new record and of files the draft did not have.
    pub wraps: Vec<DraftWrapRow>,
    /// The keys the wraps were made to.
    pub guard: KeyGuard,
    /// Unix seconds.
    pub at: i64,
    /// The most drafts the account may have.
    pub most: usize,
}

/// Drafts of one tenant's accounts. Callers authorize; the store does not.
#[async_trait]
pub trait DraftStore: Send + Sync + 'static {
    /// Every draft, newest first.
    async fn drafts(&self, scope: AccountScope) -> Result<Vec<DraftRow>>;

    /// The files draft `id` has; none if there is no such draft.
    async fn draft_files(
        &self,
        scope: AccountScope,
        id: ObjectId,
    ) -> Result<Option<BTreeSet<ObjectId>>>;

    /// Reserve the object a file of `size` sealed octets will be written as.
    /// [`Error::PartExists`] if the content is held, [`Error::OverQuota`] over `quota`.
    async fn reserve_attachment(
        &self,
        scope: AccountScope,
        content: ObjectId,
        object: ObjectId,
        size: u64,
        quota: u64,
    ) -> Result<()>;

    /// The bytes of a reserved file are durable.
    async fn attachment_written(&self, scope: AccountScope, object: ObjectId) -> Result<()>;

    /// Give up a reservation whose bytes could not be written.
    async fn drop_attachment(&self, scope: AccountScope, object: ObjectId) -> Result<()>;

    /// The object and sealed length of a file a draft has.
    async fn attachment(
        &self,
        scope: AccountScope,
        content: ObjectId,
    ) -> Result<Option<(ObjectId, u64)>>;

    /// Save a draft and return its new revision. [`Error::StateChanged`] if `base` is
    /// not the current one, [`Error::RecipientsChanged`] if the keys changed,
    /// [`Error::ObjectGone`] if a file is not there to take, [`Error::OverQuota`] if
    /// the account has too many drafts.
    async fn save_draft(&self, scope: AccountScope, save: &DraftSave) -> Result<u32>;

    /// Remove a draft that still has `revision`; whether it did.
    async fn delete_draft(&self, scope: AccountScope, id: ObjectId, revision: u32) -> Result<bool>;
}

fn object(bytes: Vec<u8>) -> Result<ObjectId> {
    bytes
        .try_into()
        .map(ObjectId)
        .map_err(|_| Error::Invalid("stored object id"))
}

fn number(n: i32) -> Result<u32> {
    u32::try_from(n).map_err(|_| Error::Invalid("stored revision"))
}

/// Lock the account's row until the transaction ends, so that limits hold.
async fn lock(tx: &mut PgConnection, keys: Keys) -> Result<()> {
    sqlx::query("SELECT no FROM account WHERE tenant_no = $1 AND no = $2 FOR NO KEY UPDATE")
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_one(tx)
        .await?;
    Ok(())
}

/// Let files go: their objects are swept, their rows and wraps go now.
async fn release(tx: &mut PgConnection, keys: Keys, contents: &[Vec<u8>]) -> Result<()> {
    sqlx::query(
        "UPDATE object o SET state = 'deleting' FROM draft_attachment a \
         WHERE a.tenant_no = $1 AND a.account_no = $2 AND a.content = ANY ($3) \
           AND o.tenant_no = a.tenant_no AND o.object_id = a.object_id",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(contents)
    .execute(&mut *tx)
    .await?;
    for statement in [
        "DELETE FROM draft_wrap WHERE tenant_no = $1 AND account_no = $2 \
         AND object_id = ANY ($3)",
        "DELETE FROM draft_attachment WHERE tenant_no = $1 AND account_no = $2 \
         AND content = ANY ($3)",
    ] {
        sqlx::query(statement)
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(contents)
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

async fn contents(tx: &mut PgConnection, keys: Keys, id: ObjectId) -> Result<Vec<Vec<u8>>> {
    Ok(sqlx::query_scalar(
        "SELECT content FROM draft_attachment \
         WHERE tenant_no = $1 AND account_no = $2 AND draft_id = $3",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(id.0.as_slice())
    .fetch_all(tx)
    .await?)
}

/// Remove a draft that still has `revision`, in the caller's transaction, which holds
/// the account's row.
pub(crate) async fn remove(
    tx: &mut PgConnection,
    keys: Keys,
    id: ObjectId,
    revision: u32,
) -> Result<bool> {
    let held: Option<i32> = sqlx::query_scalar(
        "SELECT revision FROM draft WHERE tenant_no = $1 AND account_no = $2 AND id = $3",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(id.0.as_slice())
    .fetch_optional(&mut *tx)
    .await?;
    if held.map(number).transpose()? != Some(revision) {
        return Ok(false);
    }
    let files = contents(tx, keys, id).await?;
    release(tx, keys, &files).await?;
    sqlx::query("DELETE FROM draft WHERE tenant_no = $1 AND account_no = $2 AND id = $3")
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id.0.as_slice())
        .execute(tx)
        .await?;
    Ok(true)
}

#[async_trait]
impl DraftStore for PgStore {
    async fn drafts(&self, scope: AccountScope) -> Result<Vec<DraftRow>> {
        let (mut tx, keys) = self.open(scope).await?;
        // One statement's view would not cover three: the lock keeps saves out.
        lock(&mut tx, keys).await?;
        let rows = sqlx::query(
            "SELECT id, revision, object_id, record, saved_at FROM draft \
             WHERE tenant_no = $1 AND account_no = $2 ORDER BY saved_at DESC, id",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_all(&mut *tx)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let id = object(row.try_get("id")?)?;
            let attachments = sqlx::query(
                "SELECT content, size FROM draft_attachment \
                 WHERE tenant_no = $1 AND account_no = $2 AND draft_id = $3 ORDER BY content",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(id.0.as_slice())
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| {
                Ok((
                    object(r.try_get("content")?)?,
                    unsigned(r.try_get("size")?)?,
                ))
            })
            .collect::<Result<_>>()?;
            let wraps = sqlx::query(
                "SELECT object_id, key_id, wrap FROM draft_wrap \
                 WHERE tenant_no = $1 AND account_no = $2 AND draft_id = $3 \
                 ORDER BY object_id, key_id",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(id.0.as_slice())
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| {
                Ok(DraftWrapRow {
                    object: object(r.try_get("object_id")?)?,
                    key_id: r
                        .try_get::<Vec<u8>, _>("key_id")?
                        .try_into()
                        .map_err(|_| Error::Invalid("stored key id"))?,
                    wrap: r.try_get("wrap")?,
                })
            })
            .collect::<Result<_>>()?;
            out.push(DraftRow {
                id,
                revision: number(row.try_get("revision")?)?,
                object: object(row.try_get("object_id")?)?,
                record: row.try_get("record")?,
                saved: row.try_get("saved_at")?,
                attachments,
                wraps,
            });
        }
        tx.commit().await?;
        Ok(out)
    }

    async fn draft_files(
        &self,
        scope: AccountScope,
        id: ObjectId,
    ) -> Result<Option<BTreeSet<ObjectId>>> {
        let (mut tx, keys) = self.open(scope).await?;
        let there: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM draft \
             WHERE tenant_no = $1 AND account_no = $2 AND id = $3)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id.0.as_slice())
        .fetch_one(&mut *tx)
        .await?;
        let files = contents(&mut tx, keys, id)
            .await?
            .into_iter()
            .map(object)
            .collect::<Result<_>>()?;
        tx.commit().await?;
        Ok(there.then_some(files))
    }

    async fn reserve_attachment(
        &self,
        scope: AccountScope,
        content: ObjectId,
        blob: ObjectId,
        size: u64,
        quota: u64,
    ) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        lock(&mut tx, keys).await?;
        let used: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(size), 0)::bigint FROM draft_attachment \
             WHERE tenant_no = $1 AND account_no = $2",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_one(&mut *tx)
        .await?;
        if unsigned(used)?.saturating_add(size) > quota {
            return Err(Error::OverQuota);
        }
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM draft_attachment WHERE tenant_no = $1 \
               AND account_no = $2 AND content = $3) \
             OR EXISTS (SELECT 1 FROM draft_wrap WHERE tenant_no = $1 AND account_no = $2 \
               AND object_id = $3)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(content.0.as_slice())
        .fetch_one(&mut *tx)
        .await?;
        if taken {
            return Err(Error::PartExists);
        }
        sqlx::query(
            "INSERT INTO object (tenant_no, object_id, account_no, state, size) \
             VALUES ($1, $2, $3, 'pending', $4)",
        )
        .bind(keys.tenant)
        .bind(blob.0.as_slice())
        .bind(keys.account)
        .bind(signed(size)?)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO draft_attachment (tenant_no, account_no, content, object_id, size) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(content.0.as_slice())
        .bind(blob.0.as_slice())
        .bind(signed(size)?)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn attachment_written(&self, scope: AccountScope, blob: ObjectId) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        let done = sqlx::query(
            "UPDATE draft_attachment SET written = true \
             WHERE tenant_no = $1 AND account_no = $2 AND object_id = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(blob.0.as_slice())
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() != 1 {
            return Err(Error::ObjectGone);
        }
        tx.commit().await?;
        Ok(())
    }

    async fn drop_attachment(&self, scope: AccountScope, blob: ObjectId) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        sqlx::query(
            "DELETE FROM draft_attachment WHERE tenant_no = $1 AND account_no = $2 \
             AND object_id = $3 AND draft_id IS NULL",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(blob.0.as_slice())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE object SET state = 'deleting' WHERE tenant_no = $1 AND object_id = $2 \
             AND state = 'pending'",
        )
        .bind(keys.tenant)
        .bind(blob.0.as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn attachment(
        &self,
        scope: AccountScope,
        content: ObjectId,
    ) -> Result<Option<(ObjectId, u64)>> {
        let (mut tx, keys) = self.open(scope).await?;
        let row = sqlx::query(
            "SELECT object_id, size FROM draft_attachment \
             WHERE tenant_no = $1 AND account_no = $2 AND content = $3 \
               AND draft_id IS NOT NULL",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(content.0.as_slice())
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        row.map(|r| {
            Ok((
                object(r.try_get("object_id")?)?,
                unsigned(r.try_get("size")?)?,
            ))
        })
        .transpose()
    }

    async fn save_draft(&self, scope: AccountScope, save: &DraftSave) -> Result<u32> {
        let (mut tx, keys) = self.open(scope).await?;
        lock(&mut tx, keys).await?;
        let held = sqlx::query(
            "SELECT revision, object_id FROM draft \
             WHERE tenant_no = $1 AND account_no = $2 AND id = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(save.id.0.as_slice())
        .fetch_optional(&mut *tx)
        .await?;
        let revision: Option<u32> = held
            .as_ref()
            .map(|r| number(r.try_get("revision")?))
            .transpose()?;
        if revision != save.base {
            return Err(Error::StateChanged);
        }
        check_guard(&mut tx, save.guard).await?;
        // A new record is a new object under a new key.
        let used: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM draft_wrap WHERE tenant_no = $1 AND account_no = $2 \
               AND object_id = $3) \
             OR EXISTS (SELECT 1 FROM draft_attachment WHERE tenant_no = $1 \
               AND account_no = $2 AND content = $3)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(save.object.0.as_slice())
        .fetch_one(&mut *tx)
        .await?;
        if used {
            return Err(Error::Invalid("object id in use"));
        }
        let next = revision.unwrap_or(0).saturating_add(1);
        let next_column = i32::try_from(next).map_err(|_| Error::Invalid("revision"))?;
        if let Some(held) = &held {
            let old: Vec<u8> = held.try_get("object_id")?;
            sqlx::query(
                "DELETE FROM draft_wrap WHERE tenant_no = $1 AND account_no = $2 \
                 AND object_id = $3",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(old)
            .execute(&mut *tx)
            .await?;
        } else {
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM draft WHERE tenant_no = $1 AND account_no = $2",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .fetch_one(&mut *tx)
            .await?;
            if unsigned(count)? >= save.most as u64 {
                return Err(Error::OverQuota);
            }
        }
        sqlx::query(
            "INSERT INTO draft (tenant_no, account_no, id, revision, object_id, record, \
             saved_at) VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (tenant_no, account_no, id) DO UPDATE SET revision = $4, \
             object_id = $5, record = $6, saved_at = $7",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(save.id.0.as_slice())
        .bind(next_column)
        .bind(save.object.0.as_slice())
        .bind(save.record.as_slice())
        .bind(save.at)
        .execute(&mut *tx)
        .await?;
        let had: BTreeSet<Vec<u8>> = contents(&mut tx, keys, save.id)
            .await?
            .into_iter()
            .collect();
        let has: BTreeSet<Vec<u8>> = save.attachments.iter().map(|a| a.0.to_vec()).collect();
        let gone: Vec<Vec<u8>> = had.difference(&has).cloned().collect();
        release(&mut tx, keys, &gone).await?;
        for content in has.difference(&had) {
            // Whole, and no draft's yet; the object is still there to keep.
            let object: Option<Vec<u8>> = sqlx::query_scalar(
                "UPDATE draft_attachment SET draft_id = $4 \
                 WHERE tenant_no = $1 AND account_no = $2 AND content = $3 AND written \
                   AND draft_id IS NULL RETURNING object_id",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(content)
            .bind(save.id.0.as_slice())
            .fetch_optional(&mut *tx)
            .await?;
            let object = object.ok_or(Error::ObjectGone)?;
            let live = sqlx::query(
                "UPDATE object SET state = 'live' \
                 WHERE tenant_no = $1 AND object_id = $2 AND state = 'pending'",
            )
            .bind(keys.tenant)
            .bind(object)
            .execute(&mut *tx)
            .await?;
            if live.rows_affected() != 1 {
                return Err(Error::ObjectGone);
            }
        }
        for w in &save.wraps {
            sqlx::query(
                "INSERT INTO draft_wrap (tenant_no, account_no, draft_id, object_id, key_id, \
                 wrap) VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(save.id.0.as_slice())
            .bind(w.object.0.as_slice())
            .bind(w.key_id.as_slice())
            .bind(w.wrap.as_slice())
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(next)
    }

    async fn delete_draft(&self, scope: AccountScope, id: ObjectId, revision: u32) -> Result<bool> {
        let (mut tx, keys) = self.open(scope).await?;
        lock(&mut tx, keys).await?;
        let removed = remove(&mut tx, keys, id, revision).await?;
        tx.commit().await?;
        Ok(removed)
    }
}
