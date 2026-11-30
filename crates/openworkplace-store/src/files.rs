//! Files (`docs/files.md`): each account's tree, versions, content parts, key wraps and
//! shared folders. Names and content are sealed.
//!
//! A change is made from the tree as the caller read it: [`FileStore::commit_files`]
//! applies it only if the account's file state is still that one, so whatever the caller
//! checked about the tree still holds, and only if the keys it wrapped to are still the
//! current ones. Who may make it is for the caller to decide from the grant log.

use std::collections::BTreeSet;

use async_trait::async_trait;
use openworkplace_types::{AccountId, AccountScope, FileNodeId, ObjectId, TenantId};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::postgres::{Keys, signed, unsigned};
use crate::{Error, PgStore, Result};

/// A file or folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileNodeRow {
    /// Its id, which its creator chose.
    pub id: FileNodeId,
    /// The folder it is in; none at the top.
    pub parent: Option<FileNodeId>,
    /// A folder, not a file.
    pub directory: bool,
    /// A file's current version.
    pub version: Option<u32>,
    /// The sealed name's object id.
    pub name_object: ObjectId,
    /// The sealed name.
    pub name: Vec<u8>,
    /// When it was put in the trash, in Unix seconds.
    pub trashed: Option<i64>,
    /// Unix seconds.
    pub created: i64,
    /// Unix seconds.
    pub modified: i64,
}

/// One version of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileVersionRow {
    /// The file.
    pub node: FileNodeId,
    /// Its number, from 1.
    pub no: u32,
    /// The sealed description's object id.
    pub info_object: ObjectId,
    /// The sealed description.
    pub info: Vec<u8>,
    /// The content's object id.
    pub content: ObjectId,
    /// The sealed length of each part. Set by the store.
    pub parts: Vec<u64>,
    /// The version it restored, if it did.
    pub restored_from: Option<u32>,
    /// Who wrote it.
    pub by_did: String,
    /// With which device.
    pub by_device: String,
    /// Unix seconds.
    pub created: i64,
}

/// A content key wrapped to one recipient key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileWrapRow {
    /// The object.
    pub object: ObjectId,
    /// The recipient key.
    pub key_id: [u8; 8],
    /// The wrap.
    pub wrap: Vec<u8>,
    /// For a shared folder, the lineage and epoch of the ring key wrapped to.
    pub ring: Option<(u32, u64)>,
}

/// A shared folder, or one being made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderShare {
    /// The account that carries its keys and grants.
    pub container: AccountId,
    /// Whose files it is part of, in the same tenant.
    pub owner: AccountId,
    /// The folder.
    pub node: FileNodeId,
    /// The owner's identity.
    pub owner_did: String,
    /// Everything under the folder is wrapped to the container's ring.
    pub active: bool,
}

/// An account's files as they are.
#[derive(Debug, Clone, Default)]
pub struct FileTree {
    /// The change counter.
    pub state: u64,
    /// Every node, by id.
    pub nodes: Vec<FileNodeRow>,
    /// The account's shared folders.
    pub shares: Vec<FolderShare>,
}

/// One part of one version's content, to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilePartRow {
    /// The blob object holding it.
    pub object: ObjectId,
    /// Its length.
    pub size: u64,
}

/// The keys a change wrapped to, which must still be current when it is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyGuard {
    /// The account's own recipient keys, at this revision of its key log.
    Identity {
        /// The account.
        account: AccountId,
        /// The revision.
        revision: u64,
    },
    /// A shared folder's ring, at this revision and with no new lineage due.
    Ring {
        /// The container account.
        container: AccountId,
        /// The revision.
        revision: u64,
    },
}

/// One thing a commit does.
#[derive(Debug, Clone)]
pub enum FileOp {
    /// Add a node, a file with its first version.
    Create(FileNodeRow, Option<FileVersionRow>),
    /// Add a version of a file, which becomes current. Content it does not share with an
    /// earlier version must have been uploaded whole by the version's writer.
    Version(FileVersionRow),
    /// Replace a node's sealed name.
    Rename {
        /// The node.
        node: FileNodeId,
        /// The new sealed name's object id.
        name_object: ObjectId,
        /// The new sealed name.
        name: Vec<u8>,
        /// Unix seconds.
        at: i64,
    },
    /// Put a node in another folder.
    Move {
        /// The node.
        node: FileNodeId,
        /// The folder; none for the top.
        parent: Option<FileNodeId>,
        /// Unix seconds.
        at: i64,
    },
    /// Put a node in the trash, or take it out.
    Trash {
        /// The node.
        node: FileNodeId,
        /// When, or none to restore.
        at: Option<i64>,
    },
    /// Remove nodes for good: a whole subtree, with every version.
    Destroy(Vec<FileNodeId>),
    /// Replace the wraps of objects with these.
    Rewrap(Vec<ObjectId>),
    /// A shared folder's content is wrapped to its ring: it is shared from now.
    Activate(AccountId),
    /// Forget a shared folder's link, leaving the folder.
    Unlink(AccountId),
}

/// A change to an account's files, made in one transaction.
#[derive(Debug, Clone, Default)]
pub struct FileCommit {
    /// The state the caller read.
    pub expect: u64,
    /// The keys wrapped to.
    pub guards: Vec<KeyGuard>,
    /// What to do, in order.
    pub ops: Vec<FileOp>,
    /// The wraps of objects the ops introduce or rewrap.
    pub wraps: Vec<FileWrapRow>,
}

/// What a commit did.
#[derive(Debug, Clone, Default)]
pub struct FileDone {
    /// The new state.
    pub state: u64,
    /// Blob objects nothing refers to any more, marked for removal.
    pub gone: Vec<ObjectId>,
}

/// A part to be uploaded.
#[derive(Debug, Clone)]
pub struct NewPart<'a> {
    /// The content it is part of.
    pub content: ObjectId,
    /// Its number, from 0.
    pub idx: u32,
    /// The blob object that will hold it.
    pub object: ObjectId,
    /// Its length.
    pub size: u64,
    /// Who uploads.
    pub did: &'a str,
    /// With which device.
    pub device: &'a str,
}

/// The rows of files.
#[async_trait]
pub trait FileStore: Send + Sync + 'static {
    /// The account's tree and shared folders.
    async fn file_tree(&self, scope: AccountScope) -> Result<FileTree>;

    /// The folders the account shares, or is making shared: [`FileTree::shares`] alone,
    /// with no lock and nothing else read.
    async fn folder_shares(&self, scope: AccountScope) -> Result<Vec<FolderShare>>;

    /// Every version of each of `nodes`, oldest first.
    async fn file_versions(
        &self,
        scope: AccountScope,
        nodes: &[FileNodeId],
    ) -> Result<Vec<FileVersionRow>>;

    /// The wraps of `objects`.
    async fn file_wraps(
        &self,
        scope: AccountScope,
        objects: &[ObjectId],
    ) -> Result<Vec<FileWrapRow>>;

    /// Reserve a part of an upload, before its bytes are written. Fails with
    /// [`Error::PartExists`] if the part is there or the content belongs to a version or
    /// another uploader, and [`Error::OverQuota`] past `quota` octets of parts.
    async fn reserve_part(&self, scope: AccountScope, part: &NewPart<'_>, quota: u64)
    -> Result<()>;

    /// A reserved part's bytes are written.
    async fn part_written(&self, scope: AccountScope, object: ObjectId) -> Result<()>;

    /// Give up a reservation whose bytes could not be written.
    async fn drop_part(&self, scope: AccountScope, object: ObjectId) -> Result<()>;

    /// A written part of a content some version refers to.
    async fn file_part(
        &self,
        scope: AccountScope,
        content: ObjectId,
        idx: u32,
    ) -> Result<Option<FilePartRow>>;

    /// The file a content object is a version of, if any is.
    async fn file_of_content(
        &self,
        scope: AccountScope,
        content: ObjectId,
    ) -> Result<Option<FileNodeId>>;

    /// Make a change. Fails with [`Error::StateChanged`] or [`Error::RecipientsChanged`]
    /// if it was made from what no longer holds.
    async fn commit_files(&self, scope: AccountScope, commit: &FileCommit) -> Result<FileDone>;

    /// A new container account with its link to a folder of `share.owner`, not yet
    /// active; its id is returned. `share.container` is ignored.
    async fn create_folder_share(&self, tenant: TenantId, share: &FolderShare)
    -> Result<AccountId>;

    /// The shared folder whose container `account` is, if it is one.
    async fn folder_share(
        &self,
        tenant: TenantId,
        account: AccountId,
    ) -> Result<Option<FolderShare>>;
}

fn object(bytes: Vec<u8>) -> Result<ObjectId> {
    <[u8; 16]>::try_from(bytes)
        .map(ObjectId)
        .map_err(|_| Error::Invalid("stored object id"))
}

fn number(n: i32) -> Result<u32> {
    u32::try_from(n).map_err(|_| Error::Invalid("stored number"))
}

fn int(n: u32) -> Result<i32> {
    i32::try_from(n).map_err(|_| Error::Invalid("number"))
}

const SHARE: &str = "SELECT c.id AS container, o.id AS owner, s.node_id, s.owner_did, s.active \
     FROM folder_share s \
     JOIN account c ON c.tenant_no = s.tenant_no AND c.no = s.account_no \
     JOIN account o ON o.tenant_no = s.tenant_no AND o.no = s.owner_no";

fn share_row(row: &sqlx::postgres::PgRow) -> Result<FolderShare> {
    Ok(FolderShare {
        container: AccountId(row.try_get::<Uuid, _>("container")?.into_bytes()),
        owner: AccountId(row.try_get::<Uuid, _>("owner")?.into_bytes()),
        node: FileNodeId(row.try_get("node_id")?),
        owner_did: row.try_get("owner_did")?,
        active: row.try_get("active")?,
    })
}

/// The folder shares the account owns.
async fn owned(tx: &mut PgConnection, keys: Keys) -> Result<Vec<FolderShare>> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "{SHARE} WHERE s.tenant_no = $1 AND s.owner_no = $2 ORDER BY s.node_id"
    )))
    .bind(keys.tenant)
    .bind(keys.account)
    .fetch_all(tx)
    .await?
    .iter()
    .map(share_row)
    .collect()
}

/// The account's state row, made if missing and locked until the transaction ends.
async fn lock_state(tx: &mut PgConnection, keys: Keys) -> Result<i64> {
    sqlx::query(
        "INSERT INTO file_state (tenant_no, account_no) VALUES ($1, $2) \
         ON CONFLICT (tenant_no, account_no) DO NOTHING",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .execute(&mut *tx)
    .await?;
    Ok(sqlx::query_scalar(
        "SELECT seq FROM file_state WHERE tenant_no = $1 AND account_no = $2 FOR UPDATE",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .fetch_one(tx)
    .await?)
}

pub(crate) async fn check_guard(tx: &mut PgConnection, guard: KeyGuard) -> Result<()> {
    let (sql, account, revision) = match guard {
        KeyGuard::Identity { account, revision } => (
            "SELECT i.revision FROM account_identity i \
             JOIN account a ON a.tenant_no = i.tenant_no AND a.no = i.account_no \
             WHERE a.tenant_no = openworkplace_tenant_no() AND a.id = $1 FOR SHARE OF i",
            account,
            revision,
        ),
        KeyGuard::Ring {
            container,
            revision,
        } => (
            "SELECT r.revision FROM ring r \
             JOIN account a ON a.tenant_no = r.tenant_no AND a.no = r.account_no \
             WHERE a.tenant_no = openworkplace_tenant_no() AND a.id = $1 \
             AND a.kind = 'folder' AND NOT r.rekey_due FOR SHARE OF r",
            container,
            revision,
        ),
    };
    let held: Option<i64> = sqlx::query_scalar(sql)
        .bind(Uuid::from_bytes(account.0))
        .fetch_optional(tx)
        .await?;
    if held == Some(signed(revision)?) {
        Ok(())
    } else {
        Err(Error::RecipientsChanged)
    }
}

/// An object id that no node or version of the account uses yet.
async fn unused(tx: &mut PgConnection, keys: Keys, id: ObjectId) -> Result<()> {
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM file_wrap WHERE tenant_no = $1 AND account_no = $2 \
           AND object_id = $3) \
         OR EXISTS (SELECT 1 FROM file_node WHERE tenant_no = $1 AND account_no = $2 \
           AND name_object = $3) \
         OR EXISTS (SELECT 1 FROM file_version WHERE tenant_no = $1 AND account_no = $2 \
           AND (info_object = $3 OR content_object = $3))",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(id.0.as_slice())
    .fetch_one(tx)
    .await?;
    if used {
        Err(Error::Invalid("object id in use"))
    } else {
        Ok(())
    }
}

/// Add a version row, taking its upload if its content is new.
async fn add_version(tx: &mut PgConnection, keys: Keys, v: &FileVersionRow) -> Result<()> {
    // A restored version shares its objects with an earlier one of the same file.
    if let Some(from) = v.restored_from {
        let same: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM file_version WHERE tenant_no = $1 \
             AND account_no = $2 AND node_id = $3 AND no = $4 AND info_object = $5 \
             AND content_object = $6)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(v.node.0)
        .bind(int(from)?)
        .bind(v.info_object.0.as_slice())
        .bind(v.content.0.as_slice())
        .fetch_one(&mut *tx)
        .await?;
        if !same {
            return Err(Error::Invalid("restored version"));
        }
    } else {
        unused(tx, keys, v.info_object).await?;
        unused(tx, keys, v.content).await?;
        // Every part, written, by this writer, from 0 with no gap.
        let rows = sqlx::query(
            "SELECT p.idx, p.written, p.by_did, p.object_id, o.state FROM file_part p \
             JOIN object o ON o.tenant_no = p.tenant_no AND o.object_id = p.object_id \
             WHERE p.tenant_no = $1 AND p.account_no = $2 AND p.content_object = $3 \
             ORDER BY p.idx FOR UPDATE OF o",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(v.content.0.as_slice())
        .fetch_all(&mut *tx)
        .await?;
        if rows.is_empty() {
            return Err(Error::ObjectGone);
        }
        for (expected, row) in rows.iter().enumerate() {
            if usize::try_from(row.try_get::<i32, _>("idx")?).ok() != Some(expected)
                || !row.try_get::<bool, _>("written")?
                || row.try_get::<&str, _>("by_did")? != v.by_did
                || row.try_get::<&str, _>("state")? != "pending"
            {
                return Err(Error::ObjectGone);
            }
            sqlx::query("UPDATE object SET state = 'live' WHERE tenant_no = $1 AND object_id = $2")
                .bind(keys.tenant)
                .bind(row.try_get::<Vec<u8>, _>("object_id")?)
                .execute(&mut *tx)
                .await?;
        }
    }
    sqlx::query(
        "INSERT INTO file_version (tenant_no, account_no, node_id, no, info_object, info, \
         content_object, size, restored_from, by_did, by_device, created_at) \
         SELECT $1, $2, $3, $4, $5, $6, $7, \
           (SELECT coalesce(sum(size), 0)::bigint FROM file_part WHERE tenant_no = $1 \
             AND account_no = $2 AND content_object = $7), $8, $9, $10, $11",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(v.node.0)
    .bind(int(v.no)?)
    .bind(v.info_object.0.as_slice())
    .bind(&v.info)
    .bind(v.content.0.as_slice())
    .bind(v.restored_from.map(int).transpose()?)
    .bind(&v.by_did)
    .bind(&v.by_device)
    .bind(v.created)
    .execute(tx)
    .await?;
    Ok(())
}

async fn drop_wraps(tx: &mut PgConnection, keys: Keys, objects: &[Vec<u8>]) -> Result<()> {
    sqlx::query(
        "DELETE FROM file_wrap WHERE tenant_no = $1 AND account_no = $2 AND object_id = ANY($3)",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(objects)
    .execute(tx)
    .await?;
    Ok(())
}

/// Remove nodes with their versions, wraps and parts; returns the blob objects to
/// remove.
async fn destroy(tx: &mut PgConnection, keys: Keys, nodes: &[FileNodeId]) -> Result<Vec<ObjectId>> {
    let ids: Vec<i64> = nodes.iter().map(|n| n.0).collect();
    let referred = sqlx::query(
        "SELECT name_object AS a, NULL::bytea AS content FROM file_node \
           WHERE tenant_no = $1 AND account_no = $2 AND id = ANY($3) \
         UNION ALL SELECT info_object, content_object FROM file_version \
           WHERE tenant_no = $1 AND account_no = $2 AND node_id = ANY($3)",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    let mut sealed = BTreeSet::new();
    let mut contents = BTreeSet::new();
    for row in referred {
        sealed.insert(row.try_get::<Vec<u8>, _>("a")?);
        if let Some(content) = row.try_get::<Option<Vec<u8>>, _>("content")? {
            contents.insert(content);
        }
    }
    let contents: Vec<Vec<u8>> = contents.into_iter().collect();
    sealed.extend(contents.iter().cloned());
    let sealed: Vec<Vec<u8>> = sealed.into_iter().collect();
    drop_wraps(tx, keys, &sealed).await?;
    // Versions and folder links go with their nodes; the parent check waits for the end.
    sqlx::query("DELETE FROM file_node WHERE tenant_no = $1 AND account_no = $2 AND id = ANY($3)")
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
    let gone: Vec<Vec<u8>> = sqlx::query_scalar(
        "UPDATE object o SET state = 'deleting' FROM file_part p \
         WHERE p.tenant_no = $1 AND p.account_no = $2 AND p.content_object = ANY($3) \
           AND o.tenant_no = p.tenant_no AND o.object_id = p.object_id \
         RETURNING o.object_id",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(&contents)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM file_part WHERE tenant_no = $1 AND account_no = $2 \
         AND content_object = ANY($3)",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(&contents)
    .execute(tx)
    .await?;
    gone.into_iter().map(object).collect()
}

/// A row that a change must have found.
fn one(done: sqlx::postgres::PgQueryResult) -> Result<()> {
    if done.rows_affected() == 1 {
        Ok(())
    } else {
        Err(Error::NotFound("file"))
    }
}

async fn apply(
    tx: &mut PgConnection,
    keys: Keys,
    op: &FileOp,
    gone: &mut Vec<ObjectId>,
) -> Result<()> {
    match op {
        FileOp::Create(node, version) => {
            unused(tx, keys, node.name_object).await?;
            sqlx::query(
                "INSERT INTO file_node (tenant_no, account_no, id, parent_id, directory, \
                 version, name_object, name, trashed_at, created_at, modified_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NULL, $9, $10)",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(node.id.0)
            .bind(node.parent.map(|p| p.0))
            .bind(node.directory)
            .bind(node.version.map(int).transpose()?)
            .bind(node.name_object.0.as_slice())
            .bind(&node.name)
            .bind(node.created)
            .bind(node.modified)
            .execute(&mut *tx)
            .await
            .map_err(|e| match &e {
                sqlx::Error::Database(d) if d.constraint() == Some("file_node_pkey") => {
                    Error::Invalid("node id in use")
                }
                _ => Error::Database(e),
            })?;
            if let Some(version) = version {
                add_version(tx, keys, version).await?;
            }
        }
        FileOp::Version(v) => {
            add_version(tx, keys, v).await?;
            one(sqlx::query(
                "UPDATE file_node SET version = $4, modified_at = $5 \
                 WHERE tenant_no = $1 AND account_no = $2 AND id = $3 AND NOT directory",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(v.node.0)
            .bind(int(v.no)?)
            .bind(v.created)
            .execute(tx)
            .await?)?;
        }
        FileOp::Rename {
            node,
            name_object,
            name,
            at,
        } => {
            unused(tx, keys, *name_object).await?;
            let old: Vec<u8> = sqlx::query_scalar(
                "SELECT name_object FROM file_node \
                 WHERE tenant_no = $1 AND account_no = $2 AND id = $3",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(node.0)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::NotFound("file"))?;
            drop_wraps(tx, keys, &[old]).await?;
            one(sqlx::query(
                "UPDATE file_node SET name_object = $4, name = $5, modified_at = $6 \
                 WHERE tenant_no = $1 AND account_no = $2 AND id = $3",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(node.0)
            .bind(name_object.0.as_slice())
            .bind(name)
            .bind(at)
            .execute(tx)
            .await?)?;
        }
        FileOp::Move { node, parent, at } => one(sqlx::query(
            "UPDATE file_node SET parent_id = $4, modified_at = $5 \
             WHERE tenant_no = $1 AND account_no = $2 AND id = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(node.0)
        .bind(parent.map(|p| p.0))
        .bind(at)
        .execute(tx)
        .await?)?,
        FileOp::Trash { node, at } => one(sqlx::query(
            "UPDATE file_node SET trashed_at = $4 \
             WHERE tenant_no = $1 AND account_no = $2 AND id = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(node.0)
        .bind(at)
        .execute(tx)
        .await?)?,
        FileOp::Destroy(nodes) => gone.extend(destroy(tx, keys, nodes).await?),
        FileOp::Rewrap(objects) => {
            let objects: Vec<Vec<u8>> = objects.iter().map(|o| o.0.to_vec()).collect();
            drop_wraps(tx, keys, &objects).await?;
        }
        FileOp::Activate(container) => one(sqlx::query(
            "UPDATE folder_share s SET active = true FROM account c \
             WHERE s.tenant_no = $1 AND s.owner_no = $2 AND c.tenant_no = s.tenant_no \
               AND c.no = s.account_no AND c.id = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(Uuid::from_bytes(container.0))
        .execute(tx)
        .await?)?,
        FileOp::Unlink(container) => one(sqlx::query(
            "DELETE FROM folder_share s USING account c \
             WHERE s.tenant_no = $1 AND s.owner_no = $2 AND c.tenant_no = s.tenant_no \
               AND c.no = s.account_no AND c.id = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(Uuid::from_bytes(container.0))
        .execute(tx)
        .await?)?,
    }
    Ok(())
}

#[async_trait]
impl FileStore for PgStore {
    async fn file_tree(&self, scope: AccountScope) -> Result<FileTree> {
        let (mut tx, keys) = self.open(scope).await?;
        // The lock every change takes: the state and what it counts are of one moment.
        let state = lock_state(&mut tx, keys).await?;
        let nodes = sqlx::query(
            "SELECT id, parent_id, directory, version, name_object, name, trashed_at, \
             created_at, modified_at FROM file_node \
             WHERE tenant_no = $1 AND account_no = $2 ORDER BY id",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_all(&mut *tx)
        .await?
        .iter()
        .map(|row| {
            Ok(FileNodeRow {
                id: FileNodeId(row.try_get("id")?),
                parent: row.try_get::<Option<i64>, _>("parent_id")?.map(FileNodeId),
                directory: row.try_get("directory")?,
                version: row
                    .try_get::<Option<i32>, _>("version")?
                    .map(number)
                    .transpose()?,
                name_object: object(row.try_get("name_object")?)?,
                name: row.try_get("name")?,
                trashed: row.try_get("trashed_at")?,
                created: row.try_get("created_at")?,
                modified: row.try_get("modified_at")?,
            })
        })
        .collect::<Result<_>>()?;
        let shares = owned(&mut tx, keys).await?;
        tx.commit().await?;
        Ok(FileTree {
            state: unsigned(state)?,
            nodes,
            shares,
        })
    }

    async fn folder_shares(&self, scope: AccountScope) -> Result<Vec<FolderShare>> {
        let (mut tx, keys) = self.open(scope).await?;
        let shares = owned(&mut tx, keys).await?;
        tx.commit().await?;
        Ok(shares)
    }

    async fn file_versions(
        &self,
        scope: AccountScope,
        nodes: &[FileNodeId],
    ) -> Result<Vec<FileVersionRow>> {
        let (mut tx, keys) = self.open(scope).await?;
        let ids: Vec<i64> = nodes.iter().map(|n| n.0).collect();
        let versions = sqlx::query(
            "SELECT v.node_id, v.no, v.info_object, v.info, v.content_object, v.restored_from, \
             v.by_did, v.by_device, v.created_at, \
             ARRAY(SELECT p.size FROM file_part p WHERE p.tenant_no = v.tenant_no \
               AND p.account_no = v.account_no AND p.content_object = v.content_object \
               ORDER BY p.idx) AS parts \
             FROM file_version v \
             WHERE v.tenant_no = $1 AND v.account_no = $2 AND v.node_id = ANY($3) \
             ORDER BY v.node_id, v.no",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(ids)
        .fetch_all(&mut *tx)
        .await?
        .iter()
        .map(|row| {
            Ok(FileVersionRow {
                node: FileNodeId(row.try_get("node_id")?),
                no: number(row.try_get("no")?)?,
                info_object: object(row.try_get("info_object")?)?,
                info: row.try_get("info")?,
                content: object(row.try_get("content_object")?)?,
                parts: row
                    .try_get::<Vec<i64>, _>("parts")?
                    .into_iter()
                    .map(unsigned)
                    .collect::<Result<_>>()?,
                restored_from: row
                    .try_get::<Option<i32>, _>("restored_from")?
                    .map(number)
                    .transpose()?,
                by_did: row.try_get("by_did")?,
                by_device: row.try_get("by_device")?,
                created: row.try_get("created_at")?,
            })
        })
        .collect();
        tx.commit().await?;
        versions
    }

    async fn file_wraps(
        &self,
        scope: AccountScope,
        objects: &[ObjectId],
    ) -> Result<Vec<FileWrapRow>> {
        let (mut tx, keys) = self.open(scope).await?;
        let objects: Vec<Vec<u8>> = objects.iter().map(|o| o.0.to_vec()).collect();
        let wraps = sqlx::query(
            "SELECT object_id, key_id, wrap, lineage, epoch FROM file_wrap \
             WHERE tenant_no = $1 AND account_no = $2 AND object_id = ANY($3) \
             ORDER BY object_id, key_id",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(objects)
        .fetch_all(&mut *tx)
        .await?
        .iter()
        .map(|row| {
            let ring = match (
                row.try_get::<Option<i64>, _>("lineage")?,
                row.try_get::<Option<i64>, _>("epoch")?,
            ) {
                (Some(l), Some(e)) => Some((
                    u32::try_from(l).map_err(|_| Error::Invalid("stored lineage"))?,
                    unsigned(e)?,
                )),
                _ => None,
            };
            Ok(FileWrapRow {
                object: object(row.try_get("object_id")?)?,
                key_id: row
                    .try_get::<Vec<u8>, _>("key_id")?
                    .try_into()
                    .map_err(|_| Error::Invalid("stored key id"))?,
                wrap: row.try_get("wrap")?,
                ring,
            })
        })
        .collect();
        tx.commit().await?;
        wraps
    }

    async fn reserve_part(
        &self,
        scope: AccountScope,
        part: &NewPart<'_>,
        quota: u64,
    ) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        // Serializes the quota and the ownership of the content.
        lock_state(&mut tx, keys).await?;
        let used: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(size), 0)::bigint FROM file_part \
             WHERE tenant_no = $1 AND account_no = $2",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_one(&mut *tx)
        .await?;
        if unsigned(used)?.saturating_add(part.size) > quota {
            return Err(Error::OverQuota);
        }
        unused(&mut tx, keys, part.content)
            .await
            .map_err(|e| match e {
                Error::Invalid(_) => Error::PartExists,
                e => e,
            })?;
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM file_part WHERE tenant_no = $1 AND account_no = $2 \
             AND content_object = $3 AND (idx = $4 OR by_did <> $5))",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(part.content.0.as_slice())
        .bind(int(part.idx)?)
        .bind(part.did)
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
        .bind(part.object.0.as_slice())
        .bind(keys.account)
        .bind(signed(part.size)?)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO file_part (tenant_no, account_no, content_object, idx, object_id, \
             size, by_did, by_device) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(part.content.0.as_slice())
        .bind(int(part.idx)?)
        .bind(part.object.0.as_slice())
        .bind(signed(part.size)?)
        .bind(part.did)
        .bind(part.device)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn part_written(&self, scope: AccountScope, object: ObjectId) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        one(sqlx::query(
            "UPDATE file_part SET written = true \
             WHERE tenant_no = $1 AND account_no = $2 AND object_id = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(object.0.as_slice())
        .execute(&mut *tx)
        .await?)
        .map_err(|_| Error::ObjectGone)?;
        tx.commit().await?;
        Ok(())
    }

    async fn drop_part(&self, scope: AccountScope, object: ObjectId) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        sqlx::query(
            "DELETE FROM file_part WHERE tenant_no = $1 AND account_no = $2 AND object_id = $3 \
             AND NOT written",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(object.0.as_slice())
        .execute(&mut *tx)
        .await?;
        // The sweeper removes whatever was written, and the row.
        sqlx::query(
            "UPDATE object SET state = 'deleting' WHERE tenant_no = $1 AND object_id = $2 \
             AND state = 'pending'",
        )
        .bind(keys.tenant)
        .bind(object.0.as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn file_part(
        &self,
        scope: AccountScope,
        content: ObjectId,
        idx: u32,
    ) -> Result<Option<FilePartRow>> {
        let (mut tx, keys) = self.open(scope).await?;
        let row = sqlx::query(
            "SELECT p.object_id, p.size FROM file_part p \
             JOIN object o ON o.tenant_no = p.tenant_no AND o.object_id = p.object_id \
             WHERE p.tenant_no = $1 AND p.account_no = $2 AND p.content_object = $3 \
               AND p.idx = $4 AND o.state = 'live'",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(content.0.as_slice())
        .bind(int(idx)?)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        row.map(|row| {
            Ok(FilePartRow {
                object: object(row.try_get("object_id")?)?,
                size: unsigned(row.try_get("size")?)?,
            })
        })
        .transpose()
    }

    async fn file_of_content(
        &self,
        scope: AccountScope,
        content: ObjectId,
    ) -> Result<Option<FileNodeId>> {
        let (mut tx, keys) = self.open(scope).await?;
        let node: Option<i64> = sqlx::query_scalar(
            "SELECT node_id FROM file_version \
             WHERE tenant_no = $1 AND account_no = $2 AND content_object = $3 LIMIT 1",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(content.0.as_slice())
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(node.map(FileNodeId))
    }

    async fn commit_files(&self, scope: AccountScope, commit: &FileCommit) -> Result<FileDone> {
        let (mut tx, keys) = self.open(scope).await?;
        let state = lock_state(&mut tx, keys).await?;
        if unsigned(state)? != commit.expect {
            return Err(Error::StateChanged);
        }
        for guard in &commit.guards {
            check_guard(&mut tx, *guard).await?;
        }
        let mut gone = Vec::new();
        for op in &commit.ops {
            apply(&mut tx, keys, op, &mut gone).await?;
        }
        for w in &commit.wraps {
            sqlx::query(
                "INSERT INTO file_wrap (tenant_no, account_no, object_id, key_id, wrap, \
                 lineage, epoch) VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(w.object.0.as_slice())
            .bind(w.key_id.as_slice())
            .bind(&w.wrap)
            .bind(w.ring.map(|(l, _)| i64::from(l)))
            .bind(w.ring.map(|(_, e)| signed(e)).transpose()?)
            .execute(&mut *tx)
            .await?;
        }
        let state: i64 = sqlx::query_scalar(
            "UPDATE file_state SET seq = seq + 1 WHERE tenant_no = $1 AND account_no = $2 \
             RETURNING seq",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(FileDone {
            state: unsigned(state)?,
            gone,
        })
    }

    async fn create_folder_share(
        &self,
        tenant: TenantId,
        share: &FolderShare,
    ) -> Result<AccountId> {
        let id = Uuid::now_v7();
        let mut tx = self.begin(tenant).await?;
        let owner = sqlx::query(
            "SELECT tenant_no, no FROM account \
             WHERE tenant_no = openworkplace_tenant_no() AND id = $1 AND kind = 'person'",
        )
        .bind(Uuid::from_bytes(share.owner.0))
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::NotFound("account"))?;
        let (tenant_no, owner_no): (i32, i64) = (owner.try_get("tenant_no")?, owner.try_get("no")?);
        let container: i64 = sqlx::query_scalar(
            "INSERT INTO account (tenant_no, id, kind) VALUES ($1, $2, 'folder') RETURNING no",
        )
        .bind(tenant_no)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO folder_share (tenant_no, account_no, owner_no, node_id, owner_did) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(tenant_no)
        .bind(container)
        .bind(owner_no)
        .bind(share.node.0)
        .bind(&share.owner_did)
        .execute(&mut *tx)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(d) if d.constraint() == Some("folder_share_node") => {
                Error::ShareExists
            }
            _ => Error::Database(e),
        })?;
        tx.commit().await?;
        Ok(AccountId(id.into_bytes()))
    }

    async fn folder_share(
        &self,
        tenant: TenantId,
        account: AccountId,
    ) -> Result<Option<FolderShare>> {
        let mut tx = self.begin(tenant).await?;
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{SHARE} WHERE s.tenant_no = openworkplace_tenant_no() AND c.id = $1"
        )))
        .bind(Uuid::from_bytes(account.0))
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        row.as_ref().map(share_row).transpose()
    }
}
