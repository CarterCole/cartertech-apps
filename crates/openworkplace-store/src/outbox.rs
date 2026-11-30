//! The outbound queue in Postgres (`docs/research/mail.md` section 5.1): uploads,
//! submissions, one row per recipient with `SKIP LOCKED` leases, the bounces owed, and
//! DKIM keys. Content arrives here sealed with the server's outbound key; the store
//! cannot read it.
//!
//! Lock order: a write that touches an account locks the account first (its change
//! counter), then delivery rows. A claim locks delivery rows only, and skips locked ones.

use std::time::Duration;

use async_trait::async_trait;
use openworkplace_types::{
    AccountId, AccountScope, BlobId, EmailId, MailboxId, ObjectId, SubmissionId, TenantId, ThreadId,
};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::postgres::{Keys, bump, log, signed, unsigned};
use crate::{CrossTenant, Error, NewMessage, PgStore, Result};

/// The most deliveries one claim takes, and so one SMTP transaction's recipients.
pub const MAX_CLAIM: u32 = 100;
/// Leases lost without a recorded outcome before a delivery is set aside.
const MAX_LEASE_LOSSES: i32 = 3;
/// The most submissions one listing returns.
const MAX_LIST: u32 = 100;

/// An uploaded message, sealed.
#[derive(Debug, Clone)]
pub struct Upload {
    /// Ciphertext.
    pub sealed: Vec<u8>,
    /// Octets of the plaintext.
    pub size: u64,
    /// As the uploader said.
    pub media_type: String,
}

/// A recipient to queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRecipient {
    /// The normalized address.
    pub address: String,
    /// The address as written, for the envelope.
    pub rcpt: String,
    /// Its domain, lower case.
    pub domain: String,
}

/// Who submitted, when it was not the account itself: a delegate, or a member of a
/// shared mailbox. What they may send is checked again before it leaves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// Their own account.
    pub scope: AccountScope,
    /// Their identity.
    pub did: String,
    /// The device they submitted with.
    pub device: String,
    /// Sent on behalf of the address's owner, naming the actor in `Sender`.
    pub on_behalf: bool,
}

/// A message to queue, already sealed.
#[derive(Debug, Clone)]
pub struct NewSubmission {
    /// Chosen by the caller, who seals the content to it.
    pub id: SubmissionId,
    /// The sending address's mailbox.
    pub identity: MailboxId,
    /// The upload it was made from, which it consumes.
    pub upload: ObjectId,
    /// The envelope sender.
    pub mail_from: String,
    /// Octets of the plaintext message.
    pub size: u64,
    /// The sealed message as it is to be sent.
    pub content: Vec<u8>,
    /// Its sealed header section.
    pub headers: Vec<u8>,
    /// How long delivery is tried.
    pub expires_in: Duration,
    /// At least one, no address twice.
    pub recipients: Vec<NewRecipient>,
    /// Who submitted it, if not the account itself.
    pub actor: Option<Actor>,
    /// A draft it was written as and its revision, in the account that holds it:
    /// removed with the submission if it is the same account's and unchanged.
    pub draft: Option<(ObjectId, u32)>,
}

/// How many recipients an account may send to.
#[derive(Debug, Clone, Copy)]
pub struct RateLimit {
    /// In any hour.
    pub per_hour: u32,
    /// In any 24 hours.
    pub per_day: u32,
}

/// Where a delivery stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryState {
    /// Waiting for its next attempt.
    Queued,
    /// A worker has it.
    Leased,
    /// Workers lost it too often; it waits to expire or for an operator.
    Frozen,
    /// Filed in a mailbox here.
    Delivered,
    /// Accepted by another server.
    Relayed,
    /// Kept by sandbox mode: nothing left this server.
    Captured,
    /// Refused for good.
    Failed,
    /// Not delivered in time.
    Expired,
    /// Withdrawn by the sender.
    Canceled,
}

impl DeliveryState {
    const ALL: [DeliveryState; 9] = [
        DeliveryState::Queued,
        DeliveryState::Leased,
        DeliveryState::Frozen,
        DeliveryState::Delivered,
        DeliveryState::Relayed,
        DeliveryState::Captured,
        DeliveryState::Failed,
        DeliveryState::Expired,
        DeliveryState::Canceled,
    ];

    /// The stored word.
    pub fn as_str(self) -> &'static str {
        match self {
            DeliveryState::Queued => "queued",
            DeliveryState::Leased => "leased",
            DeliveryState::Frozen => "frozen",
            DeliveryState::Delivered => "delivered",
            DeliveryState::Relayed => "relayed",
            DeliveryState::Captured => "captured",
            DeliveryState::Failed => "failed",
            DeliveryState::Expired => "expired",
            DeliveryState::Canceled => "canceled",
        }
    }

    /// Whether another attempt may follow.
    pub fn is_open(self) -> bool {
        matches!(
            self,
            DeliveryState::Queued | DeliveryState::Leased | DeliveryState::Frozen
        )
    }

    fn parse(s: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|v| v.as_str() == s)
            .ok_or(Error::Invalid("stored delivery state"))
    }
}

/// The transport security of an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsState {
    /// Cleartext.
    None,
    /// Encrypted; the certificate did not verify.
    Unverified,
    /// Encrypted to a certificate that verified for the host.
    Verified,
}

impl TlsState {
    /// The stored word.
    pub fn as_str(self) -> &'static str {
        match self {
            TlsState::None => "none",
            TlsState::Unverified => "unverified",
            TlsState::Verified => "verified",
        }
    }

    fn parse(s: &str) -> Result<Self> {
        [TlsState::None, TlsState::Unverified, TlsState::Verified]
            .into_iter()
            .find(|v| v.as_str() == s)
            .ok_or(Error::Invalid("stored TLS state"))
    }
}

/// An SMTP-style answer about a recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredReply {
    /// The reply code.
    pub code: u16,
    /// The enhanced status code, or empty.
    pub status: String,
    /// The sealed text, if there is one.
    pub text: Option<Vec<u8>>,
}

/// One recipient of a submission.
#[derive(Debug, Clone)]
pub struct DeliveryRecord {
    /// The normalized address.
    pub address: String,
    /// The address as written.
    pub rcpt: String,
    /// Its domain.
    pub domain: String,
    /// Where it stands.
    pub state: DeliveryState,
    /// Attempts made.
    pub attempts: u32,
    /// Unix milliseconds of the next attempt, while one may follow.
    pub next_attempt: Option<i64>,
    /// The last answer.
    pub reply: Option<StoredReply>,
    /// The host of the last attempt.
    pub mx: Option<String>,
    /// Its transport security.
    pub tls: Option<TlsState>,
    /// The DKIM selectors the last attempt was signed with.
    pub signed: Vec<String>,
}

/// A submission with its recipients.
#[derive(Debug, Clone)]
pub struct SubmissionRecord {
    /// Its id.
    pub id: SubmissionId,
    /// The sending address's mailbox.
    pub identity: MailboxId,
    /// The sealed copy in Sent.
    pub email: EmailId,
    /// That copy's thread.
    pub thread: ThreadId,
    /// The envelope sender.
    pub mail_from: String,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Whether the sealed content is still held.
    pub has_content: bool,
    /// Whether the sealed header section is still held.
    pub has_headers: bool,
    /// The raw blobs of the bounces filed for it, oldest first.
    pub dsn_blobs: Vec<BlobId>,
    /// By address.
    pub deliveries: Vec<DeliveryRecord>,
    /// Who submitted it, if not the account itself.
    pub actor: Option<Actor>,
}

/// Deliveries of one submission that one worker holds.
#[derive(Debug, Clone)]
pub struct Batch {
    /// The sender.
    pub account: AccountId,
    /// The submission.
    pub submission: SubmissionId,
    /// The envelope sender.
    pub mail_from: String,
    /// The sealed message.
    pub content: Vec<u8>,
    /// Unix milliseconds.
    pub created_at: i64,
    /// The recipients claimed.
    pub deliveries: Vec<DeliveryRecord>,
    /// What an outcome must name.
    pub lease: ObjectId,
    /// Who submitted it, if not the account itself.
    pub actor: Option<Actor>,
}

/// What follows an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// No more attempts; the state is final.
    Done(DeliveryState),
    /// Try again after this long, but not past expiry.
    Retry(Duration),
}

/// The result of one recipient's attempt.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// The normalized address.
    pub address: String,
    /// What follows.
    pub next: Next,
    /// The answer.
    pub reply: StoredReply,
    /// The host spoken to.
    pub mx: Option<String>,
    /// The transport security.
    pub tls: Option<TlsState>,
    /// The DKIM selectors signed with.
    pub signed: Vec<String>,
}

/// When a delayed delivery is reported (`mail.md` section 5.2).
#[derive(Debug, Clone, Copy)]
pub struct DelayNotices {
    /// Age of the first notice.
    pub first: Duration,
    /// Age of the second.
    pub second: Duration,
}

/// What a report says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// Delivery failed for good.
    Failed,
    /// Delivery is late.
    Delayed,
}

impl NoticeKind {
    fn as_str(self) -> &'static str {
        match self {
            NoticeKind::Failed => "failed",
            NoticeKind::Delayed => "delayed",
        }
    }
}

/// A bounce owed to a sender.
#[derive(Debug, Clone)]
pub struct Report {
    /// The sender.
    pub account: AccountId,
    /// The submission.
    pub submission: SubmissionId,
    /// Where it goes: the envelope sender.
    pub mail_from: String,
    /// The sealed header section of what was sent.
    pub headers: Vec<u8>,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Unix milliseconds.
    pub expires_at: i64,
    /// What happened.
    pub kind: NoticeKind,
    /// To whom.
    pub deliveries: Vec<DeliveryRecord>,
}

/// A DKIM key to keep.
#[derive(Debug, Clone)]
pub struct NewDkimKey {
    /// `r1`, `r2`, `e1` or `e2`.
    pub slot: String,
    /// As published.
    pub public_key: Vec<u8>,
    /// Sealed.
    pub private: Vec<u8>,
}

/// The outbound queue. Every method acts for one tenant, which it is given.
#[async_trait]
pub trait Outbox: CrossTenant {
    /// Keep an upload for `lifetime`. When the account then holds more than `quota`
    /// octets or 20 uploads, its oldest go.
    async fn add_upload(
        &self,
        scope: AccountScope,
        id: ObjectId,
        upload: &Upload,
        lifetime: Duration,
        quota: u64,
    ) -> Result<()>;

    /// An unexpired upload of the account.
    async fn upload(&self, scope: AccountScope, id: ObjectId) -> Result<Option<Upload>>;

    /// Whether the account may send to `recipients` more now. For refusing early;
    /// [`Outbox::commit_submission`] decides.
    async fn within_limit(
        &self,
        scope: AccountScope,
        recipients: usize,
        limit: RateLimit,
    ) -> Result<bool>;

    /// In one transaction: file the sealed Sent copy, queue the submission and its
    /// recipients and consume the upload. [`Error::UploadGone`] if the upload is not
    /// there (so a repeated request sends nothing twice), [`Error::RateLimited`] if the
    /// recipients would pass the account's limit. Returns the Sent copy's id.
    async fn commit_submission(
        &self,
        scope: AccountScope,
        sent: &NewMessage,
        submission: &NewSubmission,
        limit: RateLimit,
    ) -> Result<EmailId>;

    /// These submissions of the account, or its newest ones: at most 100.
    async fn submissions(
        &self,
        scope: AccountScope,
        ids: Option<&[SubmissionId]>,
    ) -> Result<Vec<SubmissionRecord>>;

    /// Withdraw the recipients still waiting. `false`, changing nothing, if a worker
    /// holds one, one has been delivered, or none is waiting. [`Error::NotFound`] if
    /// the account has no such submission.
    async fn cancel_submission(&self, scope: AccountScope, id: SubmissionId) -> Result<bool>;

    /// Expire what is past its time, take back lost leases, forget expired uploads, give
    /// up reports older than a day and drop submissions finished over 30 days ago.
    /// Returns how many deliveries were set aside as frozen.
    async fn tidy_outbound(&self, tenant: TenantId) -> Result<u64>;

    /// Lease the due recipients of one submission for `lease`: those of one domain, or,
    /// with `all_domains`, all of them.
    async fn claim_deliveries(
        &self,
        tenant: TenantId,
        lease: Duration,
        all_domains: bool,
    ) -> Result<Option<Batch>>;

    /// Record the outcomes of a batch, for the recipients its lease still holds. Content
    /// is deleted once no recipient is open.
    async fn record_outcomes(
        &self,
        tenant: TenantId,
        batch: &Batch,
        outcomes: &[Outcome],
        notices: DelayNotices,
    ) -> Result<()>;

    /// Take one report owed, for `lease`.
    async fn claim_report(&self, tenant: TenantId, lease: Duration) -> Result<Option<Report>>;

    /// In one transaction, file the sealed bounce and mark its recipients reported.
    async fn commit_report(
        &self,
        tenant: TenantId,
        report: &Report,
        bounce: &NewMessage,
    ) -> Result<EmailId>;

    /// Keep new DKIM keys of a domain. [`Error::KeyExists`] if a slot has one.
    async fn add_dkim_keys(
        &self,
        tenant: TenantId,
        domain: &str,
        keys: &[NewDkimKey],
    ) -> Result<()>;
}

const DELIVERY_COLUMNS: &str = "address, rcpt, domain, state, attempts, \
    (extract(epoch FROM next_attempt) * 1000)::bigint AS next_ms, reply_code, reply_status, \
    reply_text, mx, tls, signed";

fn delivery(row: &PgRow) -> Result<DeliveryRecord> {
    let state = DeliveryState::parse(row.try_get("state")?)?;
    let code: Option<i32> = row.try_get("reply_code")?;
    let reply = match code {
        Some(code) => Some(StoredReply {
            code: u16::try_from(code).map_err(|_| Error::Invalid("stored reply code"))?,
            status: row
                .try_get::<Option<String>, _>("reply_status")?
                .unwrap_or_default(),
            text: row.try_get("reply_text")?,
        }),
        None => None,
    };
    Ok(DeliveryRecord {
        address: row.try_get("address")?,
        rcpt: row.try_get("rcpt")?,
        domain: row.try_get("domain")?,
        state,
        attempts: u32::try_from(row.try_get::<i32, _>("attempts")?)
            .map_err(|_| Error::Invalid("stored number"))?,
        next_attempt: state
            .is_open()
            .then(|| row.try_get("next_ms"))
            .transpose()?,
        reply,
        mx: row.try_get("mx")?,
        tls: row
            .try_get::<Option<&str>, _>("tls")?
            .map(TlsState::parse)
            .transpose()?,
        signed: row.try_get("signed")?,
    })
}

/// The actor columns of a submission row.
fn actor(row: &PgRow) -> Result<Option<Actor>> {
    let (Some(tenant), Some(account)) = (
        row.try_get::<Option<Uuid>, _>("actor_tenant")?,
        row.try_get::<Option<Uuid>, _>("actor_account")?,
    ) else {
        return Ok(None);
    };
    Ok(Some(Actor {
        scope: AccountScope {
            tenant: TenantId(tenant.into_bytes()),
            account: AccountId(account.into_bytes()),
        },
        did: row.try_get("actor_did")?,
        device: row.try_get("actor_device")?,
        on_behalf: row.try_get("on_behalf")?,
    }))
}

async fn deliveries_of(
    tx: &mut PgConnection,
    keys: Keys,
    submission: i64,
) -> Result<Vec<DeliveryRecord>> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {DELIVERY_COLUMNS} FROM delivery WHERE tenant_no = $1 AND account_no = $2 \
         AND submission = $3 ORDER BY address"
    )))
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(submission)
    .fetch_all(tx)
    .await?
    .iter()
    .map(delivery)
    .collect()
}

/// Whether `more` recipients stay inside the account's limit.
async fn within(tx: &mut PgConnection, keys: Keys, more: usize, limit: RateLimit) -> Result<bool> {
    let used = sqlx::query(
        "SELECT count(*) FILTER (WHERE s.created_at > clock_timestamp() - interval '1 hour') \
           AS hour, count(*) AS day \
         FROM delivery d JOIN submission s ON s.tenant_no = d.tenant_no \
           AND s.account_no = d.account_no AND s.id = d.submission \
         WHERE s.tenant_no = $1 AND s.account_no = $2 \
           AND s.created_at > clock_timestamp() - interval '24 hours'",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .fetch_one(tx)
    .await?;
    let more = i64::try_from(more).map_err(|_| Error::Invalid("number"))?;
    let over = |used: i64, limit: u32| used.saturating_add(more) > i64::from(limit);
    Ok(!over(used.try_get("hour")?, limit.per_hour) && !over(used.try_get("day")?, limit.per_day))
}

/// Delete what a submission no longer needs: the content once no recipient is open, the
/// headers once no report is owed either.
async fn finalize(tx: &mut PgConnection, keys: Keys, submission: i64) -> Result<()> {
    sqlx::query(
        "UPDATE submission s SET content = NULL WHERE tenant_no = $1 AND account_no = $2 \
         AND id = $3 AND content IS NOT NULL AND NOT EXISTS (SELECT 1 FROM delivery d \
           WHERE d.tenant_no = $1 AND d.account_no = $2 AND d.submission = $3 \
           AND d.state IN ('queued', 'leased', 'frozen'))",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(submission)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE submission s SET headers = NULL WHERE tenant_no = $1 AND account_no = $2 \
         AND id = $3 AND content IS NULL AND headers IS NOT NULL AND NOT EXISTS ( \
           SELECT 1 FROM delivery d WHERE d.tenant_no = $1 AND d.account_no = $2 \
           AND d.submission = $3 AND d.notice IS NOT NULL)",
    )
    .bind(keys.tenant)
    .bind(keys.account)
    .bind(submission)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// The account's row numbers, from its number.
async fn account_of(tx: &mut PgConnection, tenant_no: i32, account_no: i64) -> Result<AccountId> {
    let id: Uuid = sqlx::query_scalar("SELECT id FROM account WHERE tenant_no = $1 AND no = $2")
        .bind(tenant_no)
        .bind(account_no)
        .fetch_one(tx)
        .await?;
    Ok(AccountId(id.into_bytes()))
}

#[async_trait]
impl Outbox for PgStore {
    async fn add_upload(
        &self,
        scope: AccountScope,
        id: ObjectId,
        upload: &Upload,
        lifetime: Duration,
        quota: u64,
    ) -> Result<()> {
        let (mut tx, keys) = self.open(scope).await?;
        // Locks the account, so that two uploads cannot both pass the quota.
        sqlx::query("SELECT no FROM account WHERE tenant_no = $1 AND no = $2 FOR NO KEY UPDATE")
            .bind(keys.tenant)
            .bind(keys.account)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO upload (tenant_no, account_no, id, content, size, media_type, \
             expires_at) VALUES ($1, $2, $3, $4, $5, $6, \
             clock_timestamp() + make_interval(secs => $7))",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id.0.as_slice())
        .bind(upload.sealed.as_slice())
        .bind(signed(upload.size)?)
        .bind(&upload.media_type)
        .bind(lifetime.as_secs_f64())
        .execute(&mut *tx)
        .await?;
        // Newest first: what passes the quota, or the twentieth, goes. The new one stays.
        sqlx::query(
            "DELETE FROM upload WHERE tenant_no = $1 AND account_no = $2 AND id <> $3 \
             AND id IN (SELECT id FROM (SELECT id, expires_at, \
               sum(size) OVER w AS octets, row_number() OVER w AS n FROM upload \
               WHERE tenant_no = $1 AND account_no = $2 \
               WINDOW w AS (ORDER BY created_at DESC, id)) u \
             WHERE u.octets > $4 OR u.n > 20 OR u.expires_at <= clock_timestamp())",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id.0.as_slice())
        .bind(signed(quota)?)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn upload(&self, scope: AccountScope, id: ObjectId) -> Result<Option<Upload>> {
        let (mut tx, keys) = self.open(scope).await?;
        let row = sqlx::query(
            "SELECT content, size, media_type FROM upload WHERE tenant_no = $1 \
             AND account_no = $2 AND id = $3 AND expires_at > clock_timestamp()",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id.0.as_slice())
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        row.map(|row| {
            Ok(Upload {
                sealed: row.try_get("content")?,
                size: unsigned(row.try_get("size")?)?,
                media_type: row.try_get("media_type")?,
            })
        })
        .transpose()
    }

    async fn within_limit(
        &self,
        scope: AccountScope,
        recipients: usize,
        limit: RateLimit,
    ) -> Result<bool> {
        let (mut tx, keys) = self.open(scope).await?;
        let within = within(&mut tx, keys, recipients, limit).await?;
        tx.commit().await?;
        Ok(within)
    }

    async fn commit_submission(
        &self,
        scope: AccountScope,
        sent: &NewMessage,
        s: &NewSubmission,
        limit: RateLimit,
    ) -> Result<EmailId> {
        if sent.account != scope.account || s.recipients.is_empty() {
            return Err(Error::Invalid("submission"));
        }
        let (mut tx, keys) = self.open(scope).await?;
        // The account's row is locked from here, so submissions are counted one by one.
        let modseq = bump(&mut tx, keys).await?;
        if !within(&mut tx, keys, s.recipients.len(), limit).await? {
            return Err(Error::RateLimited);
        }
        let taken = sqlx::query(
            "DELETE FROM upload WHERE tenant_no = $1 AND account_no = $2 AND id = $3 \
             AND expires_at > clock_timestamp()",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(s.upload.0.as_slice())
        .execute(&mut *tx)
        .await?;
        if taken.rows_affected() != 1 {
            return Err(Error::UploadGone);
        }
        let email = Self::commit_one(&mut tx, keys, modseq, sent).await?;
        sqlx::query(
            "INSERT INTO submission (tenant_no, account_no, id, identity, email_id, mail_from, \
             size, content, headers, expires_at, actor_tenant, actor_account, actor_did, \
             actor_device, on_behalf) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, \
             clock_timestamp() + make_interval(secs => $10), $11, $12, $13, $14, $15)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(s.id.0)
        .bind(s.identity.0)
        .bind(email.0)
        .bind(&s.mail_from)
        .bind(signed(s.size)?)
        .bind(s.content.as_slice())
        .bind(s.headers.as_slice())
        .bind(s.expires_in.as_secs_f64())
        .bind(s.actor.as_ref().map(|a| Uuid::from_bytes(a.scope.tenant.0)))
        .bind(
            s.actor
                .as_ref()
                .map(|a| Uuid::from_bytes(a.scope.account.0)),
        )
        .bind(s.actor.as_ref().map(|a| a.did.as_str()))
        .bind(s.actor.as_ref().map(|a| a.device.as_str()))
        .bind(s.actor.as_ref().is_some_and(|a| a.on_behalf))
        .execute(&mut *tx)
        .await?;
        for r in &s.recipients {
            sqlx::query(
                "INSERT INTO delivery (tenant_no, account_no, submission, address, rcpt, domain, \
                 state) VALUES ($1, $2, $3, $4, $5, $6, 'queued')",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(s.id.0)
            .bind(&r.address)
            .bind(&r.rcpt)
            .bind(&r.domain)
            .execute(&mut *tx)
            .await?;
        }
        log(&mut tx, keys, modseq, "submission", s.id.0, "created").await?;
        if let Some((id, revision)) = s.draft {
            // Saved again meanwhile, it stays.
            crate::drafts::remove(&mut tx, keys, id, revision).await?;
        }
        tx.commit().await?;
        Ok(email)
    }

    async fn submissions(
        &self,
        scope: AccountScope,
        ids: Option<&[SubmissionId]>,
    ) -> Result<Vec<SubmissionRecord>> {
        let (mut tx, keys) = self.open(scope).await?;
        let wanted: Option<Vec<i64>> = ids.map(|ids| ids.iter().map(|i| i.0).collect());
        let rows = sqlx::query(
            "SELECT s.id, s.identity, s.email_id, m.thread_id, s.mail_from, \
             (extract(epoch FROM s.created_at) * 1000)::bigint AS created_ms, \
             s.content IS NOT NULL AS has_content, s.headers IS NOT NULL AS has_headers, \
             s.dsn_blobs, s.actor_tenant, s.actor_account, s.actor_did, s.actor_device, \
             s.on_behalf \
             FROM submission s JOIN message m ON m.tenant_no = s.tenant_no \
               AND m.account_no = s.account_no AND m.id = s.email_id \
             WHERE s.tenant_no = $1 AND s.account_no = $2 \
               AND ($3::bigint[] IS NULL OR s.id = ANY ($3)) \
             ORDER BY s.created_at DESC, s.id LIMIT $4",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(wanted)
        .bind(i64::from(MAX_LIST))
        .fetch_all(&mut *tx)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let id: i64 = row.try_get("id")?;
            let blobs: Vec<Vec<u8>> = row.try_get("dsn_blobs")?;
            out.push(SubmissionRecord {
                id: SubmissionId(id),
                identity: MailboxId(row.try_get("identity")?),
                email: EmailId(row.try_get("email_id")?),
                thread: ThreadId(row.try_get("thread_id")?),
                mail_from: row.try_get("mail_from")?,
                created_at: row.try_get("created_ms")?,
                has_content: row.try_get("has_content")?,
                has_headers: row.try_get("has_headers")?,
                dsn_blobs: blobs
                    .iter()
                    .map(|b| BlobId::from_bytes(b).map_err(|_| Error::Invalid("stored blob id")))
                    .collect::<Result<_>>()?,
                deliveries: deliveries_of(&mut tx, keys, id).await?,
                actor: actor(&row)?,
            });
        }
        tx.commit().await?;
        Ok(out)
    }

    async fn cancel_submission(&self, scope: AccountScope, id: SubmissionId) -> Result<bool> {
        let (mut tx, keys) = self.open(scope).await?;
        let modseq = bump(&mut tx, keys).await?;
        let states: Vec<String> = sqlx::query_scalar(
            "SELECT state FROM delivery WHERE tenant_no = $1 AND account_no = $2 \
             AND submission = $3 FOR UPDATE",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id.0)
        .fetch_all(&mut *tx)
        .await?;
        if states.is_empty() {
            return Err(Error::NotFound("submission"));
        }
        let gone =
            |s: &String| matches!(s.as_str(), "leased" | "delivered" | "relayed" | "captured");
        if states.iter().any(gone) || !states.iter().any(|s| s == "queued" || s == "frozen") {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE delivery SET state = 'canceled', notice = NULL, \
             updated_at = clock_timestamp() WHERE tenant_no = $1 AND account_no = $2 \
             AND submission = $3 AND state IN ('queued', 'frozen')",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id.0)
        .execute(&mut *tx)
        .await?;
        finalize(&mut tx, keys, id.0).await?;
        log(&mut tx, keys, modseq, "submission", id.0, "updated").await?;
        tx.commit().await?;
        Ok(true)
    }

    async fn tidy_outbound(&self, tenant: TenantId) -> Result<u64> {
        // Lost leases first, in a transaction that locks delivery rows only.
        let mut tx = self.begin(tenant).await?;
        let frozen: Vec<String> = sqlx::query_scalar(
            "UPDATE delivery SET lease_losses = lease_losses + 1, lease_token = NULL, \
             lease_until = NULL, state = CASE WHEN lease_losses + 1 >= $1 THEN 'frozen' \
             ELSE 'queued' END WHERE tenant_no = openworkplace_tenant_no() \
             AND state = 'leased' AND lease_until <= clock_timestamp() RETURNING state",
        )
        .bind(MAX_LEASE_LOSSES)
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM upload WHERE tenant_no = openworkplace_tenant_no() \
             AND expires_at <= clock_timestamp()",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let frozen = frozen.iter().filter(|s| *s == "frozen").count() as u64;

        // Submissions with something to close, each under its account's lock.
        let mut tx = self.begin(tenant).await?;
        let due = sqlx::query(
            "SELECT DISTINCT s.tenant_no, s.account_no, s.id FROM submission s \
             JOIN delivery d ON d.tenant_no = s.tenant_no AND d.account_no = s.account_no \
               AND d.submission = s.id \
             WHERE s.tenant_no = openworkplace_tenant_no() AND ( \
               (d.state IN ('queued', 'frozen') AND s.expires_at <= clock_timestamp()) \
               OR (d.notice IS NOT NULL \
                   AND d.updated_at <= clock_timestamp() - interval '24 hours')) \
             ORDER BY s.account_no, s.id LIMIT 100",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        for row in due {
            let keys = Keys {
                tenant: row.try_get("tenant_no")?,
                account: row.try_get("account_no")?,
            };
            let id: i64 = row.try_get("id")?;
            let mut tx = self.begin(tenant).await?;
            let modseq = bump(&mut tx, keys).await?;
            // A report that could not be filed within a day is given up.
            sqlx::query(
                "UPDATE delivery SET notice = NULL WHERE tenant_no = $1 AND account_no = $2 \
                 AND submission = $3 AND notice IS NOT NULL \
                 AND updated_at <= clock_timestamp() - interval '24 hours'",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE delivery d SET state = 'expired', notice = 'failed', reply_code = 421, \
                 reply_status = '4.4.7', reply_text = NULL, updated_at = clock_timestamp() \
                 FROM submission s WHERE s.tenant_no = $1 AND s.account_no = $2 AND s.id = $3 \
                 AND s.expires_at <= clock_timestamp() AND d.tenant_no = $1 \
                 AND d.account_no = $2 AND d.submission = $3 \
                 AND d.state IN ('queued', 'frozen')",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            finalize(&mut tx, keys, id).await?;
            log(&mut tx, keys, modseq, "submission", id, "updated").await?;
            tx.commit().await?;
        }

        let mut tx = self.begin(tenant).await?;
        sqlx::query(
            "DELETE FROM submission WHERE tenant_no = openworkplace_tenant_no() \
             AND content IS NULL AND headers IS NULL \
             AND created_at <= clock_timestamp() - interval '30 days'",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(frozen)
    }

    async fn claim_deliveries(
        &self,
        tenant: TenantId,
        lease: Duration,
        all_domains: bool,
    ) -> Result<Option<Batch>> {
        /// A recipient that is due, of a submission still in time.
        const DUE: &str = "d.tenant_no = openworkplace_tenant_no() AND d.state = 'queued' \
            AND d.next_attempt <= clock_timestamp() AND EXISTS (SELECT 1 FROM submission s \
              WHERE s.tenant_no = d.tenant_no AND s.account_no = d.account_no \
              AND s.id = d.submission AND s.expires_at > clock_timestamp())";
        let token = ObjectId::random().map_err(|_| Error::Invalid("random"))?;
        let mut tx = self.begin(tenant).await?;
        let Some(first) = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT d.tenant_no, d.account_no, d.submission, d.domain FROM delivery d \
             WHERE {DUE} ORDER BY d.next_attempt LIMIT 1 FOR UPDATE SKIP LOCKED"
        )))
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(None);
        };
        let keys = Keys {
            tenant: first.try_get("tenant_no")?,
            account: first.try_get("account_no")?,
        };
        let id: i64 = first.try_get("submission")?;
        let domain: String = first.try_get("domain")?;
        let addresses: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT d.address FROM delivery d WHERE {DUE} AND d.account_no = $1 \
             AND d.submission = $2 AND ($3::text IS NULL OR d.domain = $3) \
             ORDER BY d.address LIMIT $4 FOR UPDATE SKIP LOCKED"
        )))
        .bind(keys.account)
        .bind(id)
        .bind((!all_domains).then_some(domain))
        .bind(i64::from(MAX_CLAIM))
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE delivery SET state = 'leased', lease_token = $4, \
             lease_until = clock_timestamp() + make_interval(secs => $5) \
             WHERE tenant_no = $1 AND account_no = $2 AND submission = $3 \
             AND address = ANY ($6)",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id)
        .bind(token.0.as_slice())
        .bind(lease.as_secs_f64())
        .bind(&addresses)
        .execute(&mut *tx)
        .await?;
        let row = sqlx::query(
            "SELECT mail_from, content, actor_tenant, actor_account, actor_did, actor_device, \
             on_behalf, (extract(epoch FROM created_at) * 1000)::bigint AS created_ms \
             FROM submission WHERE tenant_no = $1 AND account_no = $2 AND id = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let deliveries = deliveries_of(&mut tx, keys, id)
            .await?
            .into_iter()
            .filter(|d| addresses.contains(&d.address))
            .collect();
        let account = account_of(&mut tx, keys.tenant, keys.account).await?;
        let batch = Batch {
            account,
            submission: SubmissionId(id),
            mail_from: row.try_get("mail_from")?,
            content: row
                .try_get::<Option<Vec<u8>>, _>("content")?
                .ok_or(Error::Invalid("queued submission without content"))?,
            created_at: row.try_get("created_ms")?,
            deliveries,
            lease: token,
            actor: actor(&row)?,
        };
        tx.commit().await?;
        Ok(Some(batch))
    }

    async fn record_outcomes(
        &self,
        tenant: TenantId,
        batch: &Batch,
        outcomes: &[Outcome],
        notices: DelayNotices,
    ) -> Result<()> {
        let scope = AccountScope {
            tenant,
            account: batch.account,
        };
        let (mut tx, keys) = self.open(scope).await?;
        let modseq = bump(&mut tx, keys).await?;
        let id = batch.submission.0;
        for o in outcomes {
            let (state, retry) = match o.next {
                Next::Done(state) if !state.is_open() => (state, None),
                Next::Done(_) => return Err(Error::Invalid("outcome")),
                Next::Retry(after) => (DeliveryState::Queued, Some(after.as_secs_f64())),
            };
            // A retry past expiry is moved to expiry, when `tidy_outbound` closes it.
            sqlx::query(
                "UPDATE delivery d SET state = $6, attempts = attempts + 1, \
                 next_attempt = CASE WHEN $7::double precision IS NULL THEN d.next_attempt \
                   ELSE least(clock_timestamp() + make_interval(secs => $7), s.expires_at) END, \
                 lease_token = NULL, lease_until = NULL, lease_losses = 0, reply_code = $8, \
                 reply_status = $9, reply_text = $10, mx = $11, tls = $12, signed = $13, \
                 notice = CASE \
                   WHEN $6 = 'failed' THEN 'failed' \
                   WHEN $6 = 'queued' AND ( \
                     (d.notices < 1 AND s.created_at <= clock_timestamp() \
                        - make_interval(secs => $14)) \
                     OR (d.notices < 2 AND s.created_at <= clock_timestamp() \
                        - make_interval(secs => $15))) THEN 'delayed' \
                   WHEN $6 = 'queued' THEN d.notice ELSE NULL END, \
                 notices = CASE \
                   WHEN $6 <> 'queued' THEN d.notices \
                   WHEN s.created_at <= clock_timestamp() - make_interval(secs => $15) THEN 2 \
                   WHEN s.created_at <= clock_timestamp() - make_interval(secs => $14) \
                     THEN greatest(d.notices, 1) \
                   ELSE d.notices END, \
                 updated_at = clock_timestamp() \
                 FROM submission s WHERE s.tenant_no = $1 AND s.account_no = $2 AND s.id = $3 \
                 AND d.tenant_no = $1 AND d.account_no = $2 AND d.submission = $3 \
                 AND d.address = $4 AND d.lease_token = $5",
            )
            .bind(keys.tenant)
            .bind(keys.account)
            .bind(id)
            .bind(&o.address)
            .bind(batch.lease.0.as_slice())
            .bind(state.as_str())
            .bind(retry)
            .bind(i32::from(o.reply.code))
            .bind(&o.reply.status)
            .bind(o.reply.text.as_deref())
            .bind(o.mx.as_deref())
            .bind(o.tls.map(TlsState::as_str))
            .bind(&o.signed)
            .bind(notices.first.as_secs_f64())
            .bind(notices.second.as_secs_f64())
            .execute(&mut *tx)
            .await?;
        }
        finalize(&mut tx, keys, id).await?;
        log(&mut tx, keys, modseq, "submission", id, "updated").await?;
        tx.commit().await?;
        Ok(())
    }

    async fn claim_report(&self, tenant: TenantId, lease: Duration) -> Result<Option<Report>> {
        let mut tx = self.begin(tenant).await?;
        let Some(row) = sqlx::query(
            "SELECT s.tenant_no, s.account_no, s.id, s.mail_from, s.headers, \
             (extract(epoch FROM s.created_at) * 1000)::bigint AS created_ms, \
             (extract(epoch FROM s.expires_at) * 1000)::bigint AS expires_ms \
             FROM submission s WHERE s.tenant_no = openworkplace_tenant_no() \
             AND s.headers IS NOT NULL \
             AND (s.report_lease_until IS NULL OR s.report_lease_until <= clock_timestamp()) \
             AND EXISTS (SELECT 1 FROM delivery d WHERE d.tenant_no = s.tenant_no \
               AND d.account_no = s.account_no AND d.submission = s.id \
               AND d.notice IS NOT NULL) \
             ORDER BY s.created_at LIMIT 1 FOR UPDATE SKIP LOCKED",
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(None);
        };
        let keys = Keys {
            tenant: row.try_get("tenant_no")?,
            account: row.try_get("account_no")?,
        };
        let id: i64 = row.try_get("id")?;
        sqlx::query(
            "UPDATE submission SET report_lease_until = clock_timestamp() \
             + make_interval(secs => $4) WHERE tenant_no = $1 AND account_no = $2 AND id = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id)
        .bind(lease.as_secs_f64())
        .execute(&mut *tx)
        .await?;
        // Failures first; delays have their own report.
        let noticed = sqlx::query(
            "SELECT address, notice FROM delivery WHERE tenant_no = $1 AND account_no = $2 \
             AND submission = $3 AND notice IS NOT NULL",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let failed = noticed
            .iter()
            .any(|r| r.try_get::<&str, _>("notice").is_ok_and(|n| n == "failed"));
        let kind = if failed {
            NoticeKind::Failed
        } else {
            NoticeKind::Delayed
        };
        let mut wanted = Vec::new();
        for r in &noticed {
            if r.try_get::<&str, _>("notice")? == kind.as_str() {
                wanted.push(r.try_get::<String, _>("address")?);
            }
        }
        let deliveries = deliveries_of(&mut tx, keys, id)
            .await?
            .into_iter()
            .filter(|d| wanted.contains(&d.address))
            .collect();
        let report = Report {
            account: account_of(&mut tx, keys.tenant, keys.account).await?,
            submission: SubmissionId(id),
            mail_from: row.try_get("mail_from")?,
            headers: row.try_get("headers")?,
            created_at: row.try_get("created_ms")?,
            expires_at: row.try_get("expires_ms")?,
            kind,
            deliveries,
        };
        tx.commit().await?;
        Ok(Some(report))
    }

    async fn commit_report(
        &self,
        tenant: TenantId,
        report: &Report,
        bounce: &NewMessage,
    ) -> Result<EmailId> {
        if bounce.account != report.account {
            return Err(Error::Invalid("report"));
        }
        let scope = AccountScope {
            tenant,
            account: report.account,
        };
        let (mut tx, keys) = self.open(scope).await?;
        let modseq = bump(&mut tx, keys).await?;
        let id = report.submission.0;
        let addresses: Vec<&str> = report
            .deliveries
            .iter()
            .map(|d| d.address.as_str())
            .collect();
        // Another worker may have filed it after this one's lease ran out.
        let marked = sqlx::query(
            "UPDATE delivery SET notice = NULL WHERE tenant_no = $1 AND account_no = $2 \
             AND submission = $3 AND address = ANY ($4) AND notice = $5",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id)
        .bind(&addresses)
        .bind(report.kind.as_str())
        .execute(&mut *tx)
        .await?;
        if marked.rows_affected() == 0 {
            return Err(Error::NotFound("report"));
        }
        let email = Self::commit_one(&mut tx, keys, modseq, bounce).await?;
        sqlx::query(
            "UPDATE submission SET dsn_blobs = array_append(dsn_blobs, $4), \
             report_lease_until = NULL WHERE tenant_no = $1 AND account_no = $2 AND id = $3",
        )
        .bind(keys.tenant)
        .bind(keys.account)
        .bind(id)
        .bind(bounce.raw.blob_id.to_bytes())
        .execute(&mut *tx)
        .await?;
        finalize(&mut tx, keys, id).await?;
        log(&mut tx, keys, modseq, "submission", id, "updated").await?;
        tx.commit().await?;
        Ok(email)
    }

    async fn add_dkim_keys(
        &self,
        tenant: TenantId,
        domain: &str,
        new: &[NewDkimKey],
    ) -> Result<()> {
        let mut tx = self.begin(tenant).await?;
        let tenant_no: i32 = sqlx::query_scalar("SELECT no FROM tenant WHERE id = $1")
            .bind(Uuid::from_bytes(tenant.0))
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::NotFound("tenant"))?;
        for key in new {
            sqlx::query(
                "INSERT INTO dkim_key (tenant_no, domain, slot, public_key, private) \
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(tenant_no)
            .bind(domain.to_ascii_lowercase())
            .bind(&key.slot)
            .bind(key.public_key.as_slice())
            .bind(key.private.as_slice())
            .execute(&mut *tx)
            .await
            .map_err(|e| match &e {
                sqlx::Error::Database(d) if d.is_unique_violation() => Error::KeyExists,
                _ => Error::Database(e),
            })?;
        }
        tx.commit().await?;
        Ok(())
    }
}
