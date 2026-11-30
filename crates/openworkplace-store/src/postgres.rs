//! [`Store`] on PostgreSQL 17 or later.
//!
//! Every query runs in a transaction that first names its tenant with `SET LOCAL`
//! (`openworkplace.tenant`), which row-level security reads, so no session state is left
//! behind for a transaction pooler to hand to someone else. Queries also say the tenant
//! themselves. Only the methods of [`CrossTenant`] differ: each is one call of a database
//! function, or the creation of a tenant under its own name.
//!
//! Every write to an account starts by advancing its change counter, which locks the
//! account row: writers of one account are serialized, so counter order is commit order
//! (`storage.md` section 7.2). Durability of a commit is the server's: run Postgres with
//! `synchronous_commit` and `fsync` on (the defaults).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use async_trait::async_trait;
use openworkplace_types::mail::Verdict;
use openworkplace_types::meta::{
    Account, AuthVerdicts, Mailbox, MessageRecord, ObjectWrap, RawObject, RingEpoch, Role,
    SealedPart,
};
use openworkplace_types::vault::wrap::KeyId;
use openworkplace_types::{
    AccountId, AccountScope, BlobId, EmailAddress, EmailId, MailboxId, ObjectId, TenantId, ThreadId,
};
use serde_bytes::ByteBuf;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow};
use sqlx::{AssertSqlSafe, ConnectOptions, PgConnection, PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::{
    Change, ChangeKind, ChangeOp, Committed, CrossTenant, Error, IdentityAccount, MessageQuery,
    NewDkimKey, NewMessage, Page, Result, Route, Store, StoredIdentity, StoredReceiveKey,
    WebSession,
};

/// The Postgres store.
#[derive(Debug, Clone)]
pub struct PgStore {
    pub(crate) pool: PgPool,
}

/// A transaction that sees one tenant.
type Tx = Transaction<'static, Postgres>;

/// An account's keys inside the database.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Keys {
    pub(crate) tenant: i32,
    pub(crate) account: i64,
}

fn object_id(bytes: Vec<u8>) -> Result<ObjectId> {
    <[u8; 16]>::try_from(bytes)
        .map(ObjectId)
        .map_err(|_| Error::Invalid("stored object id"))
}

pub(crate) fn unsigned(n: i64) -> Result<u64> {
    u64::try_from(n).map_err(|_| Error::Invalid("stored number"))
}

pub(crate) fn signed(n: u64) -> Result<i64> {
    i64::try_from(n).map_err(|_| Error::Invalid("number"))
}

fn verdict(s: &str) -> Result<Verdict> {
    [
        Verdict::Pass,
        Verdict::Fail,
        Verdict::Softfail,
        Verdict::Neutral,
        Verdict::None,
        Verdict::Temperror,
        Verdict::Permerror,
        Verdict::Policy,
    ]
    .into_iter()
    .find(|v| v.as_str() == s)
    .ok_or(Error::Invalid("stored verdict"))
}

/// The row numbers of an account of the transaction's tenant.
async fn keys(tx: &mut PgConnection, account: AccountId) -> Result<Keys> {
    let row = sqlx::query(
        "SELECT tenant_no, no FROM account \
         WHERE tenant_no = openworkplace_tenant_no() AND id = $1",
    )
    .bind(Uuid::from_bytes(account.0))
    .fetch_optional(tx)
    .await?
    .ok_or(Error::NotFound("account"))?;
    Ok(Keys {
        tenant: row.try_get("tenant_no")?,
        account: row.try_get("no")?,
    })
}

/// An account's mailboxes, by id.
async fn list_mailboxes(tx: &mut PgConnection, keys: Keys) -> Result<Vec<Mailbox>> {
    sqlx::query(
        "SELECT b.id, b.parent_id, b.role, b.name, b.delivery_address, \
         count(m.id) AS total, \
         count(m.id) FILTER (WHERE NOT ('$seen' = ANY (m.keywords))) AS unread \
         FROM mailbox b \
         LEFT JOIN message_mailbox mm ON mm.tenant_no = b.tenant_no \
           AND mm.account_no = b.account_no AND mm.mailbox_id = b.id \
         LEFT JOIN message m ON m.tenant_no = mm.tenant_no AND m.account_no = mm.account_no \
           AND m.id = mm.email_id \
         WHERE b.tenant_no = $1 AND b.account_no = $2 \
         GROUP BY b.tenant_no, b.account_no, b.id ORDER BY b.id",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .fetch_all(tx)
    .await?
    .iter()
    .map(|row| {
        Ok(Mailbox {
            id: MailboxId(row.try_get("id")?),
            parent_id: row.try_get::<Option<i32>, _>("parent_id")?.map(MailboxId),
            role: row
                .try_get::<Option<&str>, _>("role")?
                .and_then(Role::parse),
            name: row.try_get("name")?,
            delivery_address: row.try_get("delivery_address")?,
            total_emails: unsigned(row.try_get("total")?)?,
            unread_emails: unsigned(row.try_get("unread")?)?,
        })
    })
    .collect()
}

/// Advance the account's change counter, locking its row until the transaction ends.
pub(crate) async fn bump(tx: &mut PgConnection, keys: Keys) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "UPDATE account SET modseq = modseq + 1 WHERE tenant_no = $1 AND no = $2 RETURNING modseq",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .fetch_one(tx)
    .await?)
}

pub(crate) async fn log(
    tx: &mut PgConnection,
    keys: Keys,
    modseq: i64,
    kind: &str,
    object: i64,
    op: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO change_log (tenant_no, account_no, modseq, kind, object, op) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(modseq)
    .bind(kind)
    .bind(object)
    .bind(op)
    .execute(tx)
    .await?;
    Ok(())
}

async fn new_mailbox(
    tx: &mut PgConnection,
    keys: Keys,
    modseq: i64,
    parent: Option<i32>,
    role: Option<Role>,
    name: &str,
    delivery_address: Option<&str>,
) -> Result<i32> {
    let id: i32 = sqlx::query_scalar(
        "UPDATE account SET next_mailbox = next_mailbox + 1 \
         WHERE tenant_no = $1 AND no = $2 RETURNING next_mailbox - 1",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO mailbox (tenant_no, account_no, id, parent_id, role, name, delivery_address, \
         modseq) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(id)
    .bind(parent)
    .bind(role.map(Role::as_str))
    .bind(name)
    .bind(delivery_address)
    .bind(modseq)
    .execute(&mut *tx)
    .await?;
    log(tx, keys, modseq, "mailbox", i64::from(id), "created").await?;
    Ok(id)
}

fn record(account: AccountId, row: &PgRow) -> Result<MessageRecord> {
    let mailbox_ids: Vec<i32> = row.try_get("mailbox_ids")?;
    let raw_blob: Vec<u8> = row.try_get("raw_blob")?;
    let text = |column: &str| -> Result<String> { Ok(row.try_get::<String, _>(column)?) };
    let part = |object: &str, sealed: &str| -> Result<SealedPart> {
        Ok(SealedPart {
            object_id: object_id(row.try_get(object)?)?,
            sealed: ByteBuf::from(row.try_get::<Vec<u8>, _>(sealed)?),
        })
    };
    Ok(MessageRecord {
        account,
        id: EmailId(row.try_get("id")?),
        thread_id: ThreadId(row.try_get("thread_id")?),
        mailbox_ids: mailbox_ids.into_iter().map(MailboxId).collect(),
        received_at: row.try_get("received_at")?,
        size: unsigned(row.try_get("size")?)?,
        keywords: row.try_get("keywords")?,
        delivered_to: text("delivered_to")?,
        auth: AuthVerdicts {
            spf: verdict(&text("spf")?)?,
            dkim: verdict(&text("dkim")?)?,
            dmarc: verdict(&text("dmarc")?)?,
        },
        ring: match (
            row.try_get::<Option<i64>, _>("lineage")?,
            row.try_get::<Option<i64>, _>("epoch")?,
        ) {
            (Some(lineage), Some(epoch)) => Some(RingEpoch {
                lineage: u32::try_from(lineage).map_err(|_| Error::Invalid("stored lineage"))?,
                epoch: unsigned(epoch)?,
            }),
            _ => None,
        },
        raw: RawObject {
            object_id: object_id(row.try_get("raw_object")?)?,
            blob_id: BlobId::from_bytes(&raw_blob).map_err(|_| Error::Invalid("stored blob id"))?,
            sealed_size: unsigned(row.try_get("raw_sealed_size")?)?,
        },
        summary: part("summary_object", "summary")?,
        document: part("doc_object", "doc")?,
        modseq: unsigned(row.try_get("modseq")?)?,
    })
}

/// Advance the key revision from `revision`, and log the change. The account row is
/// locked by [`bump`], so a delivery sees it either before or after.
async fn revise(tx: &mut PgConnection, keys: Keys, revision: u64) -> Result<u64> {
    let modseq = bump(tx, keys).await?;
    let new: i64 = sqlx::query_scalar(
        "UPDATE account_identity SET revision = revision + 1 \
         WHERE tenant_no = $1 AND account_no = $2 AND revision = $3 RETURNING revision",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(signed(revision)?)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::RecipientsChanged)?;
    log(tx, keys, modseq, "recipient-key", new, "updated").await?;
    unsigned(new)
}

/// `$3` is a mailbox or null, `$4` an upper id bound or null, `$6` an exact id or null.
const MESSAGES: &str = "SELECT m.*, ARRAY(SELECT mm.mailbox_id FROM message_mailbox mm \
       WHERE mm.tenant_no = m.tenant_no AND mm.account_no = m.account_no AND mm.email_id = m.id \
       ORDER BY mm.mailbox_id) AS mailbox_ids \
     FROM message m WHERE m.tenant_no = $1 AND m.account_no = $2 \
     AND ($3::int IS NULL OR EXISTS (SELECT 1 FROM message_mailbox mm \
       WHERE mm.tenant_no = m.tenant_no AND mm.account_no = m.account_no AND mm.email_id = m.id \
       AND mm.mailbox_id = $3)) \
     AND ($4::bigint IS NULL OR m.id < $4) \
     AND ($6::bigint IS NULL OR m.id = $6) \
     ORDER BY m.id DESC LIMIT $5";

impl PgStore {
    /// Connect as the application's restricted role, with at most `max_connections`.
    /// Statements are not logged. Call [`PgStore::verify_isolation`] before use.
    pub async fn connect(url: &str, max_connections: u32) -> Result<Self> {
        let options: PgConnectOptions =
            url.parse::<PgConnectOptions>()?.disable_statement_logging();
        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(Duration::from_secs(10))
            .connect_with(options)
            .await?;
        Ok(PgStore { pool })
    }

    /// The database role this store's statements run as.
    pub async fn role(&self) -> Result<String> {
        Ok(sqlx::query_scalar("SELECT current_user::text")
            .fetch_one(&self.pool)
            .await?)
    }

    /// Close every connection.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    /// Begin a transaction that sees `tenant` and nothing else. The setting ends with
    /// the transaction. `SET` takes no parameter; a UUID's text cannot leave the quotes.
    pub(crate) async fn begin(&self, tenant: TenantId) -> Result<Tx> {
        let begin = format!(
            "BEGIN; SET LOCAL openworkplace.tenant = '{}'",
            Uuid::from_bytes(tenant.0)
        );
        Ok(self.pool.begin_with(AssertSqlSafe(begin)).await?)
    }

    /// [`PgStore::begin`], and the account's row numbers. Fails for an account that is
    /// not the tenant's.
    pub(crate) async fn open(&self, scope: AccountScope) -> Result<(Tx, Keys)> {
        let mut tx = self.begin(scope.tenant).await?;
        let keys = keys(&mut tx, scope.account).await?;
        Ok((tx, keys))
    }

    async fn select(
        &self,
        scope: AccountScope,
        query: MessageQuery,
        id: Option<EmailId>,
    ) -> Result<Vec<MessageRecord>> {
        let (mut tx, keys) = self.open(scope).await?;
        let rows = sqlx::query(MESSAGES)
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(query.mailbox.map(|m| m.0))
            .bind(query.before.map(|e| e.0))
            .bind(i64::from(query.limit.min(500)))
            .bind(id.map(|e| e.0))
            .fetch_all(&mut *tx)
            .await?;
        tx.commit().await?;
        rows.iter().map(|row| record(scope.account, row)).collect()
    }

    async fn new_account(&self, tenant: TenantId, shared: bool) -> Result<Account> {
        let id = Uuid::now_v7();
        let mut tx = self.begin(tenant).await?;
        let tenant_no: i32 = sqlx::query_scalar("SELECT no FROM tenant WHERE id = $1")
            .bind(Uuid::from_bytes(tenant.0))
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::NotFound("tenant"))?;
        let account: i64 = sqlx::query_scalar(
            "INSERT INTO account (tenant_no, id, kind) VALUES ($1, $2, $3) RETURNING no",
        )
        .bind(tenant_no)
        .bind(id)
        .bind(if shared { "shared" } else { "person" })
        .fetch_one(&mut *tx)
        .await?;
        let keys = Keys {
            tenant: tenant_no,
            account,
        };
        let modseq = bump(&mut tx, keys).await?;
        for (role, name) in [
            (Some(Role::Inbox), "Inbox"),
            (Some(Role::Junk), "Junk"),
            (Some(Role::Trash), "Trash"),
            (Some(Role::Sent), "Sent"),
            (Some(Role::Drafts), "Drafts"),
            (None, "Addresses"),
        ] {
            new_mailbox(&mut tx, keys, modseq, None, role, name, None).await?;
        }
        tx.commit().await?;
        Ok(Account {
            id: AccountId(id.into_bytes()),
            tenant,
            modseq: unsigned(modseq)?,
            shared,
        })
    }

    pub(crate) async fn commit_one(
        tx: &mut PgConnection,
        keys: Keys,
        modseq: i64,
        m: &NewMessage,
    ) -> Result<EmailId> {
        // The keys must not have changed since the caller verified them, and the wraps
        // must be exactly for those, for each of the three objects.
        // A shared mailbox's ring must be as it was, with no new lineage due.
        let revision: Option<i64> = match m.ring {
            None => {
                sqlx::query_scalar(
                    "SELECT revision FROM account_identity \
                     WHERE tenant_no = $1 AND account_no = $2",
                )
                .bind(keys.tenant)
                .bind(keys.account)
                .fetch_optional(&mut *tx)
                .await?
            }
            Some(ring) => {
                let row = sqlx::query(
                    "SELECT r.revision, r.rekey_due, r.lineage, r.epoch FROM ring r \
                     JOIN account a ON a.tenant_no = r.tenant_no AND a.no = r.account_no \
                     WHERE r.tenant_no = $1 AND r.account_no = $2 AND a.kind = 'shared'",
                )
                .bind(keys.tenant)
                .bind(keys.account)
                .fetch_optional(&mut *tx)
                .await?;
                match row {
                    None => None,
                    Some(row) => {
                        if row.try_get::<bool, _>("rekey_due")?
                            || row.try_get::<i64, _>("lineage")? != i64::from(ring.lineage)
                            || row.try_get::<i64, _>("epoch")? != signed(ring.epoch)?
                            || m.recipients.len() != 1
                        {
                            return Err(Error::RecipientsChanged);
                        }
                        Some(row.try_get("revision")?)
                    }
                }
            }
        };
        let expected: BTreeSet<Vec<u8>> = m.recipients.iter().map(|k| k.0.to_vec()).collect();
        let Some(revision) = revision.filter(|_| !expected.is_empty()) else {
            return Err(Error::NoRecipientKey);
        };
        if unsigned(revision)? != m.keys_revision {
            return Err(Error::RecipientsChanged);
        }
        let objects = [m.raw.object_id, m.summary.object_id, m.document.object_id];
        let mut wrapped: BTreeMap<ObjectId, BTreeSet<Vec<u8>>> = BTreeMap::new();
        for w in &m.wraps {
            let key = w.key_id().map_err(|_| Error::Invalid("wrap"))?;
            if !objects.contains(&w.object_id)
                || !wrapped
                    .entry(w.object_id)
                    .or_default()
                    .insert(key.0.to_vec())
            {
                return Err(Error::Invalid("wrap list"));
            }
        }
        if wrapped.len() != objects.len() || wrapped.values().any(|k| *k != expected) {
            return Err(Error::Invalid("wrap list"));
        }
        if m.mailbox_ids.is_empty() {
            return Err(Error::Invalid("message without a mailbox"));
        }

        let claimed = sqlx::query(
            "UPDATE object SET state = 'live', size = $4 WHERE tenant_no = $1 AND account_no = $2 \
             AND object_id = $3 AND state = 'pending'",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(m.raw.object_id.0.as_slice())
        .bind(signed(m.raw.sealed_size)?)
        .execute(&mut *tx)
        .await?;
        if claimed.rows_affected() != 1 {
            return Err(Error::ObjectGone);
        }

        let mut id = m
            .received_at
            .checked_mul(1000)
            .ok_or(Error::Invalid("receive time"))?;
        loop {
            let inserted = sqlx::query(
                "INSERT INTO message (tenant_no, account_no, id, thread_id, received_at, size, \
                 keywords, delivered_to, spf, dkim, dmarc, raw_object, raw_blob, raw_sealed_size, \
                 summary_object, summary, doc_object, doc, modseq, lineage, epoch) \
                 VALUES ($1, $2, $3, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, \
                 $16, $17, $18, $19, $20) ON CONFLICT (tenant_no, account_no, id) DO NOTHING",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(id)
            .bind(m.received_at)
            .bind(signed(m.size)?)
            .bind(&m.keywords)
            .bind(&m.delivered_to)
            .bind(m.auth.spf.as_str())
            .bind(m.auth.dkim.as_str())
            .bind(m.auth.dmarc.as_str())
            .bind(m.raw.object_id.0.as_slice())
            .bind(m.raw.blob_id.to_bytes())
            .bind(signed(m.raw.sealed_size)?)
            .bind(m.summary.object_id.0.as_slice())
            .bind(m.summary.sealed.as_slice())
            .bind(m.document.object_id.0.as_slice())
            .bind(m.document.sealed.as_slice())
            .bind(modseq)
            .bind(m.ring.map(|r| i64::from(r.lineage)))
            .bind(m.ring.map(|r| signed(r.epoch)).transpose()?)
            .execute(&mut *tx)
            .await?;
            if inserted.rows_affected() == 1 {
                break;
            }
            id = id.checked_add(1).ok_or(Error::Invalid("receive time"))?;
        }

        for w in &m.wraps {
            sqlx::query(
                "INSERT INTO object_wrap (tenant_no, account_no, object_id, key_id, email_id, \
                 wrap) VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(w.object_id.0.as_slice())
            .bind(w.key_id().map_err(|_| Error::Invalid("wrap"))?.0.to_vec())
            .bind(id)
            .bind(w.wrap.as_slice())
            .execute(&mut *tx)
            .await?;
        }
        log(tx, keys, modseq, "email", id, "created").await?;
        let mailboxes: BTreeSet<i32> = m.mailbox_ids.iter().map(|m| m.0).collect();
        for mailbox in mailboxes {
            sqlx::query(
                "INSERT INTO message_mailbox (tenant_no, account_no, mailbox_id, email_id) \
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(mailbox)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE mailbox SET modseq = $4 WHERE tenant_no = $1 AND account_no = $2 AND id = $3",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(mailbox)
            .bind(modseq)
            .execute(&mut *tx)
            .await?;
            log(tx, keys, modseq, "mailbox", i64::from(mailbox), "updated").await?;
        }
        Ok(EmailId(id))
    }
}

#[async_trait]
impl CrossTenant for PgStore {
    async fn create_tenant(&self) -> Result<TenantId> {
        let id = Uuid::now_v7();
        let tenant = TenantId(id.into_bytes());
        // Under its own name, the new tenant's row is one the policy allows.
        let mut tx = self.begin(tenant).await?;
        sqlx::query("INSERT INTO tenant (id) VALUES ($1)")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(tenant)
    }

    async fn account_scope(&self, account: AccountId) -> Result<AccountScope> {
        let tenant: Option<Uuid> = sqlx::query_scalar("SELECT openworkplace_account_tenant($1)")
            .bind(Uuid::from_bytes(account.0))
            .fetch_one(&self.pool)
            .await?;
        Ok(AccountScope {
            tenant: TenantId(tenant.ok_or(Error::NotFound("account"))?.into_bytes()),
            account,
        })
    }

    async fn resolve_address(&self, address: &EmailAddress) -> Result<Option<Route>> {
        let row = sqlx::query(
            "SELECT tenant, account, mailbox_id, also_inbox, binding \
             FROM openworkplace_route($1)",
        )
        .bind(address.as_str())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|row| {
            Ok(Route {
                tenant: TenantId(row.try_get::<Uuid, _>("tenant")?.into_bytes()),
                account: AccountId(row.try_get::<Uuid, _>("account")?.into_bytes()),
                address_mailbox: MailboxId(row.try_get("mailbox_id")?),
                also_inbox: row.try_get("also_inbox")?,
                binding: row.try_get("binding")?,
            })
        })
        .transpose()
    }

    async fn hosts_domain(&self, domain: &str) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT openworkplace_hosts_domain($1)")
            .bind(domain.to_ascii_lowercase())
            .fetch_one(&self.pool)
            .await?)
    }

    async fn identity_accounts(&self, did: &str) -> Result<Vec<IdentityAccount>> {
        sqlx::query("SELECT tenant, account, binding FROM openworkplace_identity_accounts($1)")
            .bind(did)
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|row| {
                Ok(IdentityAccount {
                    scope: AccountScope {
                        tenant: TenantId(row.try_get::<Uuid, _>("tenant")?.into_bytes()),
                        account: AccountId(row.try_get::<Uuid, _>("account")?.into_bytes()),
                    },
                    binding: row.try_get("binding")?,
                })
            })
            .collect()
    }

    async fn outbound_work(&self, limit: u32) -> Result<Vec<TenantId>> {
        let found: Vec<Uuid> =
            sqlx::query_scalar("SELECT tenant FROM openworkplace_outbound_work($1)")
                .bind(i32::try_from(limit).unwrap_or(i32::MAX))
                .fetch_all(&self.pool)
                .await?;
        Ok(found
            .into_iter()
            .map(|t| TenantId(t.into_bytes()))
            .collect())
    }

    async fn dkim_keys(&self, domain: &str) -> Result<Vec<NewDkimKey>> {
        sqlx::query("SELECT slot, public_key, private FROM openworkplace_dkim_keys($1)")
            .bind(domain.to_ascii_lowercase())
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|row| {
                Ok(NewDkimKey {
                    slot: row.try_get("slot")?,
                    public_key: row.try_get("public_key")?,
                    private: row.try_get("private")?,
                })
            })
            .collect()
    }

    async fn claim_abandoned_objects(
        &self,
        older_than: Duration,
        limit: u32,
    ) -> Result<Vec<(TenantId, ObjectId)>> {
        sqlx::query("SELECT tenant, object FROM openworkplace_claim_abandoned_objects($1, $2)")
            .bind(older_than.as_secs_f64())
            .bind(i32::try_from(limit).unwrap_or(i32::MAX))
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|row| {
                Ok((
                    TenantId(row.try_get::<Uuid, _>("tenant")?.into_bytes()),
                    object_id(row.try_get("object")?)?,
                ))
            })
            .collect()
    }
}

#[async_trait]
impl Store for PgStore {
    async fn create_account(&self, tenant: TenantId) -> Result<Account> {
        self.new_account(tenant, false).await
    }

    async fn create_shared_account(&self, tenant: TenantId) -> Result<Account> {
        self.new_account(tenant, true).await
    }

    async fn account(&self, scope: AccountScope) -> Result<Account> {
        let (mut tx, keys) = self.open(scope).await?;
        let row = sqlx::query("SELECT modseq, kind FROM account WHERE tenant_no = $1 AND no = $2")
            .bind(keys.tenant)
            .bind(keys.account)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Account {
            id: scope.account,
            tenant: scope.tenant,
            modseq: unsigned(row.try_get("modseq")?)?,
            shared: row.try_get::<&str, _>("kind")? == "shared",
        })
    }

    async fn device_scopes(&self, scope: AccountScope, device: &str) -> Result<Vec<String>> {
        let (mut tx, keys) = self.open(scope).await?;
        let records = sqlx::query_scalar(
            "SELECT record FROM device_scope WHERE tenant_no = $1 AND account_no = $2 \
             AND device = $3 ORDER BY n",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(device)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(records)
    }

    async fn add_device_scope(
        &self,
        scope: AccountScope,
        device: &str,
        n: u32,
        record: &str,
    ) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        let revision: i64 = sqlx::query_scalar(
            "SELECT revision FROM account_identity WHERE tenant_no = $1 AND account_no = $2 \
             FOR NO KEY UPDATE",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::NotFound("identity"))?;
        revise(&mut tx, keys, unsigned(revision)?).await?;
        let top: Option<i64> = sqlx::query_scalar(
            "SELECT max(n) FROM device_scope WHERE tenant_no = $1 AND account_no = $2 \
             AND device = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(device)
        .fetch_one(&mut *tx)
        .await?;
        if top.is_some_and(|top| i64::from(n) <= top) {
            return Err(Error::RecipientsChanged);
        }
        sqlx::query(
            "INSERT INTO device_scope (tenant_no, account_no, device, n, record) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(device)
        .bind(i64::from(n))
        .bind(record)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn history_grants(&self, scope: AccountScope, device: &str) -> Result<Vec<String>> {
        let (mut tx, keys) = self.open(scope).await?;
        let records = sqlx::query_scalar(
            "SELECT record FROM history_grant WHERE tenant_no = $1 AND account_no = $2 \
             AND device = $3 ORDER BY no",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(device)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(records)
    }

    async fn add_history_grant(
        &self,
        scope: AccountScope,
        device: &str,
        record: &str,
    ) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        sqlx::query(
            "INSERT INTO history_grant (tenant_no, account_no, device, record) \
             VALUES ($1, $2, $3, $4)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(device)
        .bind(record)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn add_address(
        &self,
        scope: AccountScope,
        address: &EmailAddress,
        also_inbox: bool,
        binding: &[u8],
    ) -> Result<Mailbox> {
        let (mut tx, keys) = self.open(scope).await?;
        let modseq = bump(&mut tx, keys).await?;
        let taken: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM address WHERE address = $1)")
                .bind(address.as_str())
                .fetch_one(&mut *tx)
                .await?;
        if taken {
            // The account's own address from before bindings gets one.
            let mailbox: i32 = sqlx::query_scalar(
                "UPDATE address SET binding = $4 WHERE address = $1 AND tenant_no = $2 \
                 AND account_no = $3 AND binding IS NULL RETURNING mailbox_id",
            )
            .bind(address.as_str())
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(binding)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::AddressTaken)?;
            let mailboxes = list_mailboxes(&mut tx, keys).await?;
            tx.commit().await?;
            return mailboxes
                .into_iter()
                .find(|m| m.id.0 == mailbox)
                .ok_or(Error::NotFound("mailbox"));
        }
        let parent: i32 = sqlx::query_scalar(
            "SELECT id FROM mailbox WHERE tenant_no = $1 AND account_no = $2 \
             AND role IS NULL AND parent_id IS NULL AND delivery_address IS NULL \
             AND name = 'Addresses'",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_one(&mut *tx)
        .await?;
        let mailbox = new_mailbox(
            &mut tx,
            keys,
            modseq,
            Some(parent),
            None,
            address.as_str(),
            Some(address.as_str()),
        )
        .await?;
        sqlx::query(
            "INSERT INTO address (address, domain, tenant_no, account_no, mailbox_id, also_inbox, \
             binding) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(address.as_str())
        .bind(address.domain())
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(mailbox)
        .bind(also_inbox)
        .bind(binding)
        .execute(&mut *tx)
        .await
        .map_err(|e| match &e {
            // Another transaction took it after the check above.
            sqlx::Error::Database(d) if d.constraint() == Some("address_global") => {
                Error::AddressTaken
            }
            _ => Error::Database(e),
        })?;
        tx.commit().await?;
        Ok(Mailbox {
            id: MailboxId(mailbox),
            parent_id: Some(MailboxId(parent)),
            role: None,
            name: address.as_str().to_owned(),
            delivery_address: Some(address.as_str().to_owned()),
            total_emails: 0,
            unread_emails: 0,
        })
    }

    async fn create_identity(
        &self,
        scope: AccountScope,
        did: &str,
        key_log: &str,
        binding: &[u8],
    ) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        let modseq = bump(&mut tx, keys).await?;
        let made = sqlx::query(
            "INSERT INTO account_identity (tenant_no, account_no, did, key_log, binding) \
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT (tenant_no, account_no) DO NOTHING",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(did)
        .bind(key_log)
        .bind(binding)
        .execute(&mut *tx)
        .await?;
        if made.rows_affected() != 1 {
            return Err(Error::IdentityBound);
        }
        log(&mut tx, keys, modseq, "recipient-key", 1, "created").await?;
        tx.commit().await?;
        Ok(())
    }

    async fn identity(&self, scope: AccountScope) -> Result<Option<StoredIdentity>> {
        let (mut tx, keys) = self.open(scope).await?;
        let row = sqlx::query(
            "SELECT did, key_log, binding, revision FROM account_identity \
             WHERE tenant_no = $1 AND account_no = $2",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        row.map(|row| {
            Ok(StoredIdentity {
                did: row.try_get("did")?,
                log: row.try_get("key_log")?,
                binding: row.try_get("binding")?,
                revision: unsigned(row.try_get("revision")?)?,
            })
        })
        .transpose()
    }

    async fn replace_key_log(
        &self,
        scope: AccountScope,
        revision: u64,
        key_log: &str,
    ) -> Result<u64> {
        let (mut tx, keys) = self.open(scope).await?;
        let new = revise(&mut tx, keys, revision).await?;
        sqlx::query(
            "UPDATE account_identity SET key_log = $3 WHERE tenant_no = $1 AND account_no = $2",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(key_log)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(new)
    }

    async fn receive_keys(&self, scope: AccountScope) -> Result<Vec<String>> {
        let (mut tx, keys) = self.open(scope).await?;
        let records = sqlx::query_scalar(
            "SELECT record FROM receive_key WHERE tenant_no = $1 AND account_no = $2 \
             ORDER BY device, n",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(records)
    }

    async fn add_receive_keys(
        &self,
        scope: AccountScope,
        revision: u64,
        records: &[StoredReceiveKey],
    ) -> Result<u64> {
        let (mut tx, keys) = self.open(scope).await?;
        let new = revise(&mut tx, keys, revision).await?;
        for r in records {
            sqlx::query(
                "INSERT INTO receive_key (tenant_no, account_no, device, n, record) \
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(&r.device)
            .bind(i64::from(r.n))
            .bind(&r.record)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(new)
    }

    async fn mailboxes(&self, scope: AccountScope) -> Result<Vec<Mailbox>> {
        let (mut tx, keys) = self.open(scope).await?;
        let mailboxes = list_mailboxes(&mut tx, keys).await?;
        tx.commit().await?;
        Ok(mailboxes)
    }

    async fn reserve_objects(
        &self,
        tenant: TenantId,
        objects: &[(AccountId, ObjectId)],
    ) -> Result<()> {
        let mut tx = self.begin(tenant).await?;
        for (account, object) in objects {
            let keys = keys(&mut tx, *account).await?;
            sqlx::query(
                "INSERT INTO object (tenant_no, object_id, account_no, state) \
                 VALUES ($1, $2, $3, 'pending')",
            )
            .bind(keys.tenant)
            .bind(object.0.as_slice())
            .bind(keys.account)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn commit_delivery(
        &self,
        tenant: TenantId,
        messages: &[NewMessage],
    ) -> Result<Vec<Committed>> {
        let mut tx = self.begin(tenant).await?;
        let mut ordered = Vec::with_capacity(messages.len());
        for (i, m) in messages.iter().enumerate() {
            ordered.push((keys(&mut tx, m.account).await?, i, m));
        }
        // Lock accounts in one order everywhere, so deliveries cannot deadlock.
        ordered.sort_by_key(|(keys, i, _)| (keys.account, *i));
        let mut done = Vec::with_capacity(ordered.len());
        for (keys, i, m) in ordered {
            let modseq = bump(&mut tx, keys).await?;
            let id = Self::commit_one(&mut tx, keys, modseq, m).await?;
            done.push((
                i,
                Committed {
                    account: m.account,
                    id,
                    modseq: unsigned(modseq)?,
                },
            ));
        }
        tx.commit().await?;
        done.sort_by_key(|(i, _)| *i);
        Ok(done.into_iter().map(|(_, c)| c).collect())
    }

    async fn messages(
        &self,
        scope: AccountScope,
        query: MessageQuery,
    ) -> Result<Vec<MessageRecord>> {
        self.select(scope, query, None).await
    }

    async fn message(&self, scope: AccountScope, id: EmailId) -> Result<Option<MessageRecord>> {
        Ok(self
            .select(scope, MessageQuery::default(), Some(id))
            .await?
            .pop())
    }

    async fn message_by_blob(
        &self,
        scope: AccountScope,
        blob: BlobId,
    ) -> Result<Option<MessageRecord>> {
        let (mut tx, keys) = self.open(scope).await?;
        let id: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM message WHERE tenant_no = $1 AND account_no = $2 AND raw_blob = $3 \
             ORDER BY id LIMIT 1",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(blob.to_bytes())
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        match id {
            Some(id) => self.message(scope, EmailId(id)).await,
            None => Ok(None),
        }
    }

    async fn message_page(
        &self,
        scope: AccountScope,
        mailbox: Option<MailboxId>,
        position: i64,
        limit: u32,
    ) -> Result<Page> {
        /// `$3` is a mailbox or null.
        const MATCHING: &str = "FROM message m WHERE m.tenant_no = $1 AND m.account_no = $2 \
             AND ($3::int IS NULL OR EXISTS (SELECT 1 FROM message_mailbox mm \
               WHERE mm.tenant_no = m.tenant_no AND mm.account_no = m.account_no \
               AND mm.email_id = m.id AND mm.mailbox_id = $3))";
        let (mut tx, keys) = self.open(scope).await?;
        // Holds off writers of this account, so the three reads agree.
        let modseq: i64 = sqlx::query_scalar(
            "SELECT modseq FROM account WHERE tenant_no = $1 AND no = $2 FOR NO KEY UPDATE",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_one(&mut *tx)
        .await?;
        let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) {MATCHING}")))
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(mailbox.map(|m| m.0))
            .fetch_one(&mut *tx)
            .await?;
        let position = if position < 0 {
            total.saturating_add(position).max(0)
        } else {
            position
        };
        let ids: Vec<i64> = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT m.id {MATCHING} ORDER BY m.id DESC OFFSET $4 LIMIT $5"
        )))
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(mailbox.map(|m| m.0))
        .bind(position)
        .bind(i64::from(limit.min(500)))
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Page {
            ids: ids.into_iter().map(EmailId).collect(),
            position: unsigned(position)?,
            total: unsigned(total)?,
            modseq: unsigned(modseq)?,
        })
    }

    async fn create_session(
        &self,
        scope: AccountScope,
        token_hash: &[u8; 32],
        did: &str,
        lifetime: Duration,
    ) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        sqlx::query(
            "DELETE FROM web_session WHERE tenant_no = $1 AND account_no = $2 \
             AND expires_at <= clock_timestamp()",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO web_session (tenant_no, account_no, token_hash, did, expires_at) \
             VALUES ($1, $2, $3, $4, clock_timestamp() + make_interval(secs => $5))",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(token_hash.as_slice())
        .bind(did)
        .bind(lifetime.as_secs_f64())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn session(&self, tenant: TenantId, token_hash: &[u8; 32]) -> Result<Option<WebSession>> {
        let mut tx = self.begin(tenant).await?;
        let row = sqlx::query(
            "SELECT a.id AS account, s.did, s.device FROM web_session s \
             JOIN account a ON a.tenant_no = s.tenant_no AND a.no = s.account_no \
             WHERE s.tenant_no = openworkplace_tenant_no() AND s.token_hash = $1 \
             AND s.expires_at > clock_timestamp()",
        )
        .bind(token_hash.as_slice())
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        row.map(|row| {
            Ok(WebSession {
                account: AccountId(row.try_get::<Uuid, _>("account")?.into_bytes()),
                did: row.try_get("did")?,
                device: row.try_get("device")?,
            })
        })
        .transpose()
    }

    async fn set_session_nonce(
        &self,
        tenant: TenantId,
        token_hash: &[u8; 32],
        nonce: &[u8; 32],
        lifetime: Duration,
    ) -> Result<()> {
        let mut tx = self.begin(tenant).await?;
        let set = sqlx::query(
            "UPDATE web_session SET nonce = $2, \
             nonce_expires = clock_timestamp() + make_interval(secs => $3) \
             WHERE tenant_no = openworkplace_tenant_no() AND token_hash = $1 \
             AND expires_at > clock_timestamp()",
        )
        .bind(token_hash.as_slice())
        .bind(nonce.as_slice())
        .bind(lifetime.as_secs_f64())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        if set.rows_affected() != 1 {
            return Err(Error::NotFound("session"));
        }
        Ok(())
    }

    async fn take_session_nonce(
        &self,
        tenant: TenantId,
        token_hash: &[u8; 32],
    ) -> Result<Option<[u8; 32]>> {
        let mut tx = self.begin(tenant).await?;
        // The row lock makes a second taker wait, and then find no nonce.
        let row = sqlx::query(
            "SELECT nonce, nonce_expires > clock_timestamp() AS fresh FROM web_session \
             WHERE tenant_no = openworkplace_tenant_no() AND token_hash = $1 \
             AND expires_at > clock_timestamp() AND nonce IS NOT NULL FOR UPDATE",
        )
        .bind(token_hash.as_slice())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        sqlx::query(
            "UPDATE web_session SET nonce = NULL, nonce_expires = NULL \
             WHERE tenant_no = openworkplace_tenant_no() AND token_hash = $1",
        )
        .bind(token_hash.as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        if !row.try_get::<bool, _>("fresh")? {
            return Ok(None);
        }
        <[u8; 32]>::try_from(row.try_get::<Vec<u8>, _>("nonce")?)
            .map(Some)
            .map_err(|_| Error::Invalid("stored nonce"))
    }

    async fn bind_session(
        &self,
        tenant: TenantId,
        token_hash: &[u8; 32],
        new_token_hash: &[u8; 32],
        device: &str,
    ) -> Result<()> {
        let mut tx = self.begin(tenant).await?;
        let bound = sqlx::query(
            "UPDATE web_session SET token_hash = $2, device = $3 \
             WHERE tenant_no = openworkplace_tenant_no() AND token_hash = $1 \
             AND expires_at > clock_timestamp()",
        )
        .bind(token_hash.as_slice())
        .bind(new_token_hash.as_slice())
        .bind(device)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        if bound.rows_affected() != 1 {
            return Err(Error::NotFound("session"));
        }
        Ok(())
    }

    async fn trim_sessions(&self, scope: AccountScope, keep: u32) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        sqlx::query(
            "DELETE FROM web_session WHERE tenant_no = $1 AND token_hash IN (\
               SELECT token_hash FROM web_session WHERE tenant_no = $1 AND account_no = $2 \
               ORDER BY created_at DESC, token_hash OFFSET $3)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(i64::from(keep))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn delete_session(&self, tenant: TenantId, token_hash: &[u8; 32]) -> Result<()> {
        let mut tx = self.begin(tenant).await?;
        sqlx::query(
            "DELETE FROM web_session WHERE tenant_no = openworkplace_tenant_no() \
             AND token_hash = $1",
        )
        .bind(token_hash.as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn delete_wraps(&self, scope: AccountScope, ids: &[KeyId]) -> Result<u64> {
        let (mut tx, keys) = self.open(scope).await?;
        let ids: Vec<Vec<u8>> = ids.iter().map(|id| id.0.to_vec()).collect();
        let mut deleted = 0;
        // Mail, files and drafts keep their wraps apart; a revoked key leaves them all.
        for statement in [
            "DELETE FROM object_wrap WHERE tenant_no = $1 AND account_no = $2 \
             AND key_id = ANY ($3)",
            "DELETE FROM file_wrap WHERE tenant_no = $1 AND account_no = $2 \
             AND key_id = ANY ($3)",
            "DELETE FROM draft_wrap WHERE tenant_no = $1 AND account_no = $2 \
             AND key_id = ANY ($3)",
        ] {
            deleted += sqlx::query(statement)
                .bind(keys.tenant)
                .bind(keys.account)
                .bind(&ids)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        }
        tx.commit().await?;
        Ok(deleted)
    }

    async fn wraps(
        &self,
        scope: AccountScope,
        objects: &[ObjectId],
        key: Option<KeyId>,
    ) -> Result<Vec<ObjectWrap>> {
        let (mut tx, keys) = self.open(scope).await?;
        let objects: Vec<Vec<u8>> = objects.iter().map(|o| o.0.to_vec()).collect();
        let rows = sqlx::query(
            "SELECT object_id, wrap FROM object_wrap WHERE tenant_no = $1 AND account_no = $2 \
             AND object_id = ANY ($3) AND ($4::bytea IS NULL OR key_id = $4) \
             ORDER BY object_id, key_id",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(objects)
        .bind(key.map(|k| k.0.to_vec()))
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        rows.iter()
            .map(|row| {
                Ok(ObjectWrap {
                    object_id: object_id(row.try_get("object_id")?)?,
                    wrap: ByteBuf::from(row.try_get::<Vec<u8>, _>("wrap")?),
                })
            })
            .collect()
    }

    async fn changes(&self, scope: AccountScope, since: u64, limit: u32) -> Result<Vec<Change>> {
        let (mut tx, keys) = self.open(scope).await?;
        let rows = sqlx::query(
            "SELECT modseq, kind, object, op FROM change_log \
             WHERE tenant_no = $1 AND account_no = $2 AND modseq > $3 AND modseq <= COALESCE( \
               (SELECT modseq FROM change_log WHERE tenant_no = $1 AND account_no = $2 \
                AND modseq > $3 ORDER BY modseq OFFSET $4 LIMIT 1), 9223372036854775807) \
             ORDER BY modseq, kind, object",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(signed(since)?)
        .bind(i64::from(limit.clamp(1, 10_000) - 1))
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        rows.iter()
            .map(|row| {
                Ok(Change {
                    modseq: unsigned(row.try_get("modseq")?)?,
                    kind: match row.try_get::<&str, _>("kind")? {
                        "email" => ChangeKind::Email,
                        "mailbox" => ChangeKind::Mailbox,
                        "recipient-key" => ChangeKind::RecipientKey,
                        "submission" => ChangeKind::Submission,
                        "share" => ChangeKind::Share,
                        "ring" => ChangeKind::Ring,
                        _ => return Err(Error::Invalid("stored change")),
                    },
                    object: row.try_get("object")?,
                    op: match row.try_get::<&str, _>("op")? {
                        "created" => ChangeOp::Created,
                        "updated" => ChangeOp::Updated,
                        "destroyed" => ChangeOp::Destroyed,
                        _ => return Err(Error::Invalid("stored change")),
                    },
                })
            })
            .collect()
    }

    async fn forget_object(&self, tenant: TenantId, object: ObjectId) -> Result<()> {
        let mut tx = self.begin(tenant).await?;
        sqlx::query(
            "DELETE FROM object WHERE tenant_no = openworkplace_tenant_no() \
             AND object_id = $1 AND state = 'deleting'",
        )
        .bind(object.0.as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a connection says the tenant is.
    async fn setting(store: &PgStore) -> Option<String> {
        sqlx::query_scalar("SELECT current_setting('openworkplace.tenant', true)")
            .fetch_one(&store.pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_tenant_setting_ends_with_its_transaction() {
        let Ok(url) = std::env::var("OPENWORKPLACE_TEST_DATABASE_URL") else {
            eprintln!("skipped: OPENWORKPLACE_TEST_DATABASE_URL is not set");
            return;
        };
        // One connection, so each statement meets what the one before left on it.
        let store = PgStore::connect(&url, 1).await.unwrap();
        assert_eq!(setting(&store).await, None);
        let tenant = TenantId([0xab; 16]);
        for end in ["commit", "rollback", "drop"] {
            let mut tx = store.begin(tenant).await.unwrap();
            let inside: String =
                sqlx::query_scalar("SELECT current_setting('openworkplace.tenant')")
                    .fetch_one(&mut *tx)
                    .await
                    .unwrap();
            assert_eq!(inside, Uuid::from_bytes(tenant.0).to_string());
            match end {
                "commit" => tx.commit().await.unwrap(),
                "rollback" => tx.rollback().await.unwrap(),
                _ => drop(tx),
            }
            assert_eq!(setting(&store).await.as_deref(), Some(""), "{end}");
        }
        store.close().await;
    }
}
