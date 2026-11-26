//! OpenWorkplace storage: the [`Store`] of readable metadata and sealed records, with
//! its Postgres implementation, and the [`BlobStore`] of sealed raw objects, with a
//! directory implementation. There is no S3 implementation yet.
//!
//! Write order (`docs/research/storage.md` section 3.3): an intent row for each object
//! is committed ([`Store::reserve_objects`]), then the bytes are written and made durable
//! ([`BlobStore::put`]), then one transaction creates the references
//! ([`Store::commit_delivery`]). A crash anywhere leaves at most an unreferenced object
//! that is named in the database, which [`sweep`] removes.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )
)]

mod blob;
mod error;
mod postgres;

use std::time::Duration;

use async_trait::async_trait;
use openworkplace_types::meta::{
    Account, AuthVerdicts, Mailbox, MessageRecord, ObjectWrap, RawObject, RecipientKey, SealedPart,
};
use openworkplace_types::vault::wrap::KeyId;
use openworkplace_types::{AccountId, EmailAddress, EmailId, MailboxId, ObjectId, TenantId};
use serde::{Deserialize, Serialize};

pub use blob::{BlobStore, DirBlobStore};
pub use error::{Error, Result};
pub use postgres::PgStore;

/// Where mail for an address goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// The tenant.
    pub tenant: TenantId,
    /// The account.
    pub account: AccountId,
    /// The address's own mailbox.
    pub address_mailbox: MailboxId,
    /// Whether mail is also filed in Inbox.
    pub also_inbox: bool,
}

/// A message to commit, already sealed, with its raw object already stored.
#[derive(Debug, Clone)]
pub struct NewMessage {
    /// The account.
    pub account: AccountId,
    /// Unix milliseconds.
    pub received_at: i64,
    /// Octets of the raw message.
    pub size: u64,
    /// The envelope recipient.
    pub delivered_to: String,
    /// Sender authentication results.
    pub auth: AuthVerdicts,
    /// JMAP keywords.
    pub keywords: Vec<String>,
    /// The mailboxes to file it in, at least one.
    pub mailbox_ids: Vec<MailboxId>,
    /// The stored raw object.
    pub raw: RawObject,
    /// The sealed summary.
    pub summary: SealedPart,
    /// The sealed document.
    pub document: SealedPart,
    /// For each of the three objects, one wrap per current recipient key of the account.
    pub wraps: Vec<ObjectWrap>,
}

/// What a commit created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Committed {
    /// The account.
    pub account: AccountId,
    /// The new email.
    pub id: EmailId,
    /// The account's change counter after it.
    pub modseq: u64,
}

/// Which messages to list, newest first.
#[derive(Debug, Clone, Copy)]
pub struct MessageQuery {
    /// Only this mailbox's.
    pub mailbox: Option<MailboxId>,
    /// Only those older than this one.
    pub before: Option<EmailId>,
    /// At most this many (capped at 500).
    pub limit: u32,
}

impl Default for MessageQuery {
    fn default() -> Self {
        MessageQuery {
            mailbox: None,
            before: None,
            limit: 50,
        }
    }
}

/// What changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChangeKind {
    /// An email.
    Email,
    /// A mailbox.
    Mailbox,
    /// A recipient key.
    RecipientKey,
}

/// How it changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeOp {
    /// New.
    Created,
    /// Changed.
    Updated,
    /// Gone.
    Destroyed,
}

/// One entry of an account's change log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// The change counter of the write that made it.
    pub modseq: u64,
    /// What changed.
    pub kind: ChangeKind,
    /// An [`EmailId`] or [`MailboxId`] number, or the recipient key id as a number.
    pub object: i64,
    /// How.
    pub op: ChangeOp,
}

/// The rows of tenants, accounts and mail. Callers authorize; the store does not.
#[async_trait]
pub trait Store: Send + Sync + 'static {
    /// Create a tenant.
    async fn create_tenant(&self) -> Result<TenantId>;

    /// Create an account with its Inbox, Junk, Trash, Sent, Drafts and the parent
    /// mailbox `Addresses`.
    async fn create_account(&self, tenant: TenantId) -> Result<Account>;

    /// An account.
    async fn account(&self, account: AccountId) -> Result<Account>;

    /// Give an account a delivery address and create the address's mailbox. An address
    /// has one owner across all tenants.
    async fn add_address(
        &self,
        account: AccountId,
        address: &EmailAddress,
        also_inbox: bool,
    ) -> Result<Mailbox>;

    /// Where mail for exactly this address goes.
    async fn resolve_address(&self, address: &EmailAddress) -> Result<Option<Route>>;

    /// Whether any address of this domain exists.
    async fn hosts_domain(&self, domain: &str) -> Result<bool>;

    /// Add a recipient key. Adding the same public key again updates its record.
    async fn add_recipient_key(&self, account: AccountId, key: &RecipientKey) -> Result<()>;

    /// The keys new objects are wrapped to: those that have not expired.
    async fn recipient_keys(&self, account: AccountId) -> Result<Vec<RecipientKey>>;

    /// Remove a key and delete every wrap made to it. Says whether there was one.
    async fn remove_recipient_key(&self, account: AccountId, key: KeyId) -> Result<bool>;

    /// An account's mailboxes, by id.
    async fn mailboxes(&self, account: AccountId) -> Result<Vec<Mailbox>>;

    /// Record, durably, the objects about to be written to the blob store.
    async fn reserve_objects(&self, objects: &[(AccountId, ObjectId)]) -> Result<()>;

    /// In one transaction, create these messages (all of one tenant), their wraps and
    /// memberships, mark their raw objects live and advance the change counters. Either
    /// all exist afterwards or none.
    ///
    /// Fails with [`Error::NoRecipientKey`] or [`Error::RecipientsChanged`] if the wraps
    /// are not exactly for the account's current keys, and with [`Error::ObjectGone`]
    /// if a raw object is not reserved.
    async fn commit_delivery(&self, messages: &[NewMessage]) -> Result<Vec<Committed>>;

    /// Messages, newest first.
    async fn messages(&self, account: AccountId, query: MessageQuery)
    -> Result<Vec<MessageRecord>>;

    /// One message.
    async fn message(&self, account: AccountId, id: EmailId) -> Result<Option<MessageRecord>>;

    /// The wraps of these objects, all of them or only those for one key.
    async fn wraps(
        &self,
        account: AccountId,
        objects: &[ObjectId],
        key: Option<KeyId>,
    ) -> Result<Vec<ObjectWrap>>;

    /// Changes after `since`, oldest first. A page never ends inside one write, so it
    /// may exceed `limit`; the next page starts after the last `modseq` returned.
    async fn changes(&self, account: AccountId, since: u64, limit: u32) -> Result<Vec<Change>>;

    /// Mark as being deleted the reserved objects older than `older_than` that no commit
    /// took, and return them with those marked earlier. A commit can no longer take them.
    async fn claim_abandoned_objects(
        &self,
        older_than: Duration,
        limit: u32,
    ) -> Result<Vec<(TenantId, ObjectId)>>;

    /// Drop the row of a claimed object whose bytes are gone.
    async fn forget_object(&self, tenant: TenantId, object: ObjectId) -> Result<()>;
}

/// The age a reservation reaches before [`sweep`] should take it (`storage.md` section
/// 3.3).
pub const PENDING_GRACE: Duration = Duration::from_secs(24 * 60 * 60);

/// Remove abandoned objects: bytes first, then their rows. Returns how many.
pub async fn sweep(store: &dyn Store, blobs: &dyn BlobStore, older_than: Duration) -> Result<u64> {
    let mut removed = 0;
    for (tenant, object) in store.claim_abandoned_objects(older_than, 1000).await? {
        blobs.delete(tenant, object).await?;
        store.forget_object(tenant, object).await?;
        removed += 1;
    }
    Ok(removed)
}
