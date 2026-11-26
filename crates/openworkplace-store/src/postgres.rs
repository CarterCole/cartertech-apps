//! [`Store`] on PostgreSQL 17 or later.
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
    Account, AuthVerdicts, Mailbox, MessageRecord, ObjectWrap, RawObject, Role, SealedPart,
};
use openworkplace_types::vault::wrap::KeyId;
use openworkplace_types::{
    AccountId, BlobId, EmailAddress, EmailId, MailboxId, ObjectId, TenantId, ThreadId,
};
use serde_bytes::ByteBuf;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow};
use sqlx::{ConnectOptions, PgConnection, PgPool, Row};
use uuid::Uuid;

use crate::{
    Change, ChangeKind, ChangeOp, Committed, Error, MessageQuery, NewMessage, Result, Route, Store,
    StoredIdentity, StoredReceiveKey,
};

/// The Postgres store.
#[derive(Debug, Clone)]
pub struct PgStore {
    pool: PgPool,
}

/// An account's keys inside the database.
#[derive(Debug, Clone, Copy)]
struct Keys {
    tenant: i32,
    account: i64,
}

fn object_id(bytes: Vec<u8>) -> Result<ObjectId> {
    <[u8; 16]>::try_from(bytes)
        .map(ObjectId)
        .map_err(|_| Error::Invalid("stored object id"))
}

fn unsigned(n: i64) -> Result<u64> {
    u64::try_from(n).map_err(|_| Error::Invalid("stored number"))
}

fn signed(n: u64) -> Result<i64> {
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

/// Advance the account's change counter, locking its row until the transaction ends.
async fn bump(tx: &mut PgConnection, keys: Keys) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "UPDATE account SET modseq = modseq + 1 WHERE tenant_no = $1 AND no = $2 RETURNING modseq",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .fetch_one(tx)
    .await?)
}

async fn log(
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
    /// Connect, with at most `max_connections`. Statements are not logged.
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

    /// Bring the schema up to date with the migrations built into this crate.
    pub async fn migrate(&self) -> Result<()> {
        sqlx::migrate!("./migrations").run(&self.pool).await?;
        Ok(())
    }

    /// Close every connection.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    async fn keys(&self, account: AccountId) -> Result<Keys> {
        let row = sqlx::query("SELECT tenant_no, no FROM account WHERE id = $1")
            .bind(Uuid::from_bytes(account.0))
            .fetch_optional(&self.pool)
            .await?
            .ok_or(Error::NotFound("account"))?;
        Ok(Keys {
            tenant: row.try_get("tenant_no")?,
            account: row.try_get("no")?,
        })
    }

    async fn select(
        &self,
        account: AccountId,
        query: MessageQuery,
        id: Option<EmailId>,
    ) -> Result<Vec<MessageRecord>> {
        let keys = self.keys(account).await?;
        sqlx::query(MESSAGES)
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(query.mailbox.map(|m| m.0))
            .bind(query.before.map(|e| e.0))
            .bind(i64::from(query.limit.min(500)))
            .bind(id.map(|e| e.0))
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|row| record(account, row))
            .collect()
    }

    async fn commit_one(
        tx: &mut PgConnection,
        keys: Keys,
        modseq: i64,
        m: &NewMessage,
    ) -> Result<EmailId> {
        // The keys must not have changed since the caller verified them, and the wraps
        // must be exactly for those, for each of the three objects.
        let revision: Option<i64> = sqlx::query_scalar(
            "SELECT revision FROM account_identity WHERE tenant_no = $1 AND account_no = $2",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_optional(&mut *tx)
        .await?;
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
                 summary_object, summary, doc_object, doc, modseq) \
                 VALUES ($1, $2, $3, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, \
                 $16, $17, $18) ON CONFLICT (tenant_no, account_no, id) DO NOTHING",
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
impl Store for PgStore {
    async fn create_tenant(&self) -> Result<TenantId> {
        let id = Uuid::now_v7();
        sqlx::query("INSERT INTO tenant (id) VALUES ($1)")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(TenantId(id.into_bytes()))
    }

    async fn create_account(&self, tenant: TenantId) -> Result<Account> {
        let id = Uuid::now_v7();
        let mut tx = self.pool.begin().await?;
        let tenant_no: i32 = sqlx::query_scalar("SELECT no FROM tenant WHERE id = $1")
            .bind(Uuid::from_bytes(tenant.0))
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::NotFound("tenant"))?;
        let account: i64 =
            sqlx::query_scalar("INSERT INTO account (tenant_no, id) VALUES ($1, $2) RETURNING no")
                .bind(tenant_no)
                .bind(id)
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
        })
    }

    async fn account(&self, account: AccountId) -> Result<Account> {
        let row = sqlx::query(
            "SELECT t.id AS tenant, a.modseq FROM account a JOIN tenant t ON t.no = a.tenant_no \
             WHERE a.id = $1",
        )
        .bind(Uuid::from_bytes(account.0))
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound("account"))?;
        Ok(Account {
            id: account,
            tenant: TenantId(row.try_get::<Uuid, _>("tenant")?.into_bytes()),
            modseq: unsigned(row.try_get("modseq")?)?,
        })
    }

    async fn add_address(
        &self,
        account: AccountId,
        address: &EmailAddress,
        also_inbox: bool,
        binding: &[u8],
    ) -> Result<Mailbox> {
        let keys = self.keys(account).await?;
        let mut tx = self.pool.begin().await?;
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
            tx.commit().await?;
            return self
                .mailboxes(account)
                .await?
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

    async fn resolve_address(&self, address: &EmailAddress) -> Result<Option<Route>> {
        let row = sqlx::query(
            "SELECT t.id AS tenant, a.id AS account, d.mailbox_id, d.also_inbox, d.binding \
             FROM address d \
             JOIN tenant t ON t.no = d.tenant_no \
             JOIN account a ON a.tenant_no = d.tenant_no AND a.no = d.account_no \
             WHERE d.address = $1",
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
        Ok(
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM address WHERE domain = $1)")
                .bind(domain.to_ascii_lowercase())
                .fetch_one(&self.pool)
                .await?,
        )
    }

    async fn create_identity(
        &self,
        account: AccountId,
        did: &str,
        key_log: &str,
        binding: &[u8],
    ) -> Result<()> {
        let keys = self.keys(account).await?;
        let mut tx = self.pool.begin().await?;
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

    async fn identity(&self, account: AccountId) -> Result<Option<StoredIdentity>> {
        let keys = self.keys(account).await?;
        sqlx::query(
            "SELECT did, key_log, binding, revision FROM account_identity \
             WHERE tenant_no = $1 AND account_no = $2",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_optional(&self.pool)
        .await?
        .map(|row| {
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
        account: AccountId,
        revision: u64,
        key_log: &str,
    ) -> Result<u64> {
        let keys = self.keys(account).await?;
        let mut tx = self.pool.begin().await?;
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

    async fn receive_keys(&self, account: AccountId) -> Result<Vec<String>> {
        let keys = self.keys(account).await?;
        Ok(sqlx::query_scalar(
            "SELECT record FROM receive_key WHERE tenant_no = $1 AND account_no = $2 \
             ORDER BY device, n",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn add_receive_keys(
        &self,
        account: AccountId,
        revision: u64,
        records: &[StoredReceiveKey],
    ) -> Result<u64> {
        let keys = self.keys(account).await?;
        let mut tx = self.pool.begin().await?;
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

    async fn mailboxes(&self, account: AccountId) -> Result<Vec<Mailbox>> {
        let keys = self.keys(account).await?;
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
        .fetch_all(&self.pool)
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

    async fn reserve_objects(&self, objects: &[(AccountId, ObjectId)]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for (account, object) in objects {
            let done = sqlx::query(
                "INSERT INTO object (tenant_no, object_id, account_no, state) \
                 SELECT tenant_no, $2, no, 'pending' FROM account WHERE id = $1",
            )
            .bind(Uuid::from_bytes(account.0))
            .bind(object.0.as_slice())
            .execute(&mut *tx)
            .await?;
            if done.rows_affected() != 1 {
                return Err(Error::NotFound("account"));
            }
        }
        tx.commit().await?;
        Ok(())
    }

    async fn commit_delivery(&self, messages: &[NewMessage]) -> Result<Vec<Committed>> {
        let mut ordered = Vec::with_capacity(messages.len());
        for (i, m) in messages.iter().enumerate() {
            ordered.push((self.keys(m.account).await?, i, m));
        }
        if ordered
            .windows(2)
            .any(|w| matches!(w, [a, b] if a.0.tenant != b.0.tenant))
        {
            return Err(Error::CrossTenant);
        }
        // Lock accounts in one order everywhere, so deliveries cannot deadlock.
        ordered.sort_by_key(|(keys, i, _)| (keys.account, *i));
        let mut tx = self.pool.begin().await?;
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
        account: AccountId,
        query: MessageQuery,
    ) -> Result<Vec<MessageRecord>> {
        self.select(account, query, None).await
    }

    async fn message(&self, account: AccountId, id: EmailId) -> Result<Option<MessageRecord>> {
        Ok(self
            .select(account, MessageQuery::default(), Some(id))
            .await?
            .pop())
    }

    async fn wraps(
        &self,
        account: AccountId,
        objects: &[ObjectId],
        key: Option<KeyId>,
    ) -> Result<Vec<ObjectWrap>> {
        let keys = self.keys(account).await?;
        let objects: Vec<Vec<u8>> = objects.iter().map(|o| o.0.to_vec()).collect();
        sqlx::query(
            "SELECT object_id, wrap FROM object_wrap WHERE tenant_no = $1 AND account_no = $2 \
             AND object_id = ANY ($3) AND ($4::bytea IS NULL OR key_id = $4) \
             ORDER BY object_id, key_id",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(objects)
        .bind(key.map(|k| k.0.to_vec()))
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|row| {
            Ok(ObjectWrap {
                object_id: object_id(row.try_get("object_id")?)?,
                wrap: ByteBuf::from(row.try_get::<Vec<u8>, _>("wrap")?),
            })
        })
        .collect()
    }

    async fn changes(&self, account: AccountId, since: u64, limit: u32) -> Result<Vec<Change>> {
        let keys = self.keys(account).await?;
        sqlx::query(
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
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|row| {
            Ok(Change {
                modseq: unsigned(row.try_get("modseq")?)?,
                kind: match row.try_get::<&str, _>("kind")? {
                    "email" => ChangeKind::Email,
                    "mailbox" => ChangeKind::Mailbox,
                    "recipient-key" => ChangeKind::RecipientKey,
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

    async fn claim_abandoned_objects(
        &self,
        older_than: Duration,
        limit: u32,
    ) -> Result<Vec<(TenantId, ObjectId)>> {
        // The row lock and the state decide the race with a late commit: only one of
        // them moves the row out of 'pending'.
        sqlx::query(
            "WITH old AS (SELECT tenant_no, object_id FROM object WHERE state <> 'live' \
               AND (state = 'deleting' \
                    OR created_at <= clock_timestamp() - make_interval(secs => $1)) \
               ORDER BY created_at LIMIT $2 FOR UPDATE SKIP LOCKED) \
             UPDATE object o SET state = 'deleting' FROM old, tenant t \
             WHERE o.tenant_no = old.tenant_no AND o.object_id = old.object_id \
               AND t.no = o.tenant_no RETURNING t.id AS tenant, o.object_id",
        )
        .bind(older_than.as_secs_f64())
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|row| {
            Ok((
                TenantId(row.try_get::<Uuid, _>("tenant")?.into_bytes()),
                object_id(row.try_get("object_id")?)?,
            ))
        })
        .collect()
    }

    async fn forget_object(&self, tenant: TenantId, object: ObjectId) -> Result<()> {
        sqlx::query(
            "DELETE FROM object o USING tenant t WHERE t.no = o.tenant_no AND t.id = $1 \
             AND o.object_id = $2 AND o.state = 'deleting'",
        )
        .bind(Uuid::from_bytes(tenant.0))
        .bind(object.0.as_slice())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
