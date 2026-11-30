//! OpenWorkplace storage: the [`Store`] of readable metadata and sealed records, with
//! its Postgres implementation, and the [`BlobStore`] of sealed raw objects, with a
//! directory implementation. There is no S3 implementation yet.
//!
//! Write order (`docs/research/storage.md` section 3.3): an intent row for each object
//! is committed ([`Store::reserve_objects`]), then the bytes are written and made durable
//! ([`BlobStore::put`]), then one transaction creates the references
//! ([`Store::commit_delivery`]). A crash anywhere leaves at most an unreferenced object
//! that is named in the database, which [`sweep`] removes.
//!
//! Tenants are kept apart twice (`docs/design.md`, "Tenant isolation"): every method of
//! [`Store`] names the tenant it acts for, and row-level security holds the database
//! role the store connects as to that tenant's rows. [`migrate`] runs as the schema's
//! owner; [`PgStore`] runs as a restricted role, which [`PgStore::verify_isolation`]
//! checks. What cannot name a tenant beforehand is in [`CrossTenant`].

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
mod drafts;
mod error;
mod files;
mod invitations;
mod isolation;
mod outbox;
mod postgres;
mod shared;

use std::time::Duration;

use async_trait::async_trait;
use openworkplace_types::meta::{
    Account, AuthVerdicts, Mailbox, MessageRecord, ObjectWrap, RawObject, RingEpoch, SealedPart,
};
use openworkplace_types::vault::wrap::KeyId;
use openworkplace_types::{
    AccountId, AccountScope, BlobId, EmailAddress, EmailId, MailboxId, ObjectId, TenantId,
};
use serde::{Deserialize, Serialize};

pub use blob::{BlobStore, DirBlobStore};
pub use drafts::{DraftRow, DraftSave, DraftStore, DraftWrapRow};
pub use error::{Error, Result};
pub use files::{
    FileCommit, FileDone, FileNodeRow, FileOp, FilePartRow, FileStore, FileTree, FileVersionRow,
    FileWrapRow, FolderShare, KeyGuard, NewPart,
};
pub use isolation::migrate;
pub use outbox::{
    Actor, Batch, DelayNotices, DeliveryRecord, DeliveryState, MAX_CLAIM, NewDkimKey, NewRecipient,
    NewSubmission, Next, NoticeKind, Outbox, Outcome, RateLimit, Report, StoredReply,
    SubmissionRecord, TlsState, Upload,
};
pub use postgres::PgStore;
pub use shared::{
    IdentityNodeRow, InboundRow, NewShare, OrgRow, RingRow, ShareRow, SharedStore, SharingChange,
    StoredEntry,
};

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
    /// The server's tag over the address and the account, as stored. The store does
    /// not check it.
    pub binding: Option<Vec<u8>>,
}

impl Route {
    /// The account with its tenant.
    pub fn scope(&self) -> AccountScope {
        AccountScope {
            tenant: self.tenant,
            account: self.account,
        }
    }
}

/// An account's identity as stored. None of it is trusted: the caller checks the
/// binding and verifies the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredIdentity {
    /// The `did:kith`.
    pub did: String,
    /// The key log, as JSON.
    pub log: String,
    /// The server's tag over the account and the identity.
    pub binding: Vec<u8>,
    /// One more for every change of the log or the receive-key records.
    pub revision: u64,
}

/// A signed receive-key record to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredReceiveKey {
    /// The device that signed it.
    pub device: String,
    /// Its sequence number.
    pub n: u32,
    /// The record, as JSON.
    pub record: String,
}

/// A message to commit, already sealed, with its raw object already stored.
#[derive(Debug, Clone)]
pub struct NewMessage {
    /// The account, of the tenant the commit names.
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
    /// The keys the caller verified and sealed to, at least one.
    pub recipients: Vec<KeyId>,
    /// The [`StoredIdentity::revision`] they were computed at.
    pub keys_revision: u64,
    /// For each of the three objects, one wrap per key in `recipients`.
    pub wraps: Vec<ObjectWrap>,
    /// For a shared mailbox, the ring epoch whose inbound key is the one recipient;
    /// `keys_revision` is then the ring's revision.
    pub ring: Option<RingEpoch>,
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

/// An account an identity is bound to, as stored. Not trusted: the caller checks the
/// binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityAccount {
    /// The account with its tenant.
    pub scope: AccountScope,
    /// The server's tag over the account and the identity.
    pub binding: Vec<u8>,
}

/// A signed-in browser. The store knows its secret only by its SHA-256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSession {
    /// The account.
    pub account: AccountId,
    /// The identity that signed in.
    pub did: String,
    /// The device of that identity the session is bound to, once it proved its key.
    pub device: Option<String>,
}

/// One page of a message query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The ids, newest first.
    pub ids: Vec<EmailId>,
    /// The index of the first of them among all that match.
    pub position: u64,
    /// How many match.
    pub total: u64,
    /// The account's change counter when they were read.
    pub modseq: u64,
}

/// What changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChangeKind {
    /// An email.
    Email,
    /// A mailbox.
    Mailbox,
    /// The recipient keys: the identity's log or its receive-key records.
    RecipientKey,
    /// An outbound submission.
    Submission,
    /// A shared mailbox's sealed key share.
    Share,
    /// A shared mailbox's key ring.
    Ring,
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
    /// An [`EmailId`] or [`MailboxId`] number, or the new key revision.
    pub object: i64,
    /// How.
    pub op: ChangeOp,
}

/// Everything that is done before a tenant is known, or across tenants. There is
/// nothing else: each method answers one narrow question, through a database function
/// that returns only what is named here.
#[async_trait]
pub trait CrossTenant: Send + Sync + 'static {
    /// Create a tenant.
    async fn create_tenant(&self) -> Result<TenantId>;

    /// Whose an account is, for an administrator who names only the account, and for a
    /// request that names a shared mailbox, whose grant log then decides what the caller
    /// may do. Never for a person's own account in a user's request: that tenant comes
    /// from who is signed in.
    async fn account_scope(&self, account: AccountId) -> Result<AccountScope>;

    /// Where mail for exactly this address goes.
    async fn resolve_address(&self, address: &EmailAddress) -> Result<Option<Route>>;

    /// Whether any address of this domain exists.
    async fn hosts_domain(&self, domain: &str) -> Result<bool>;

    /// The accounts bound to an identity, oldest first, at most 16: for a sign-in,
    /// which names only the identity.
    async fn identity_accounts(&self, did: &str) -> Result<Vec<IdentityAccount>>;

    /// The tenants whose outbound queue has something to do, at most `limit`, in no
    /// fixed order.
    async fn outbound_work(&self, limit: u32) -> Result<Vec<TenantId>>;

    /// The DKIM keys of exactly this domain, by slot, private parts sealed.
    async fn dkim_keys(&self, domain: &str) -> Result<Vec<NewDkimKey>>;

    /// Mark as being deleted the reserved objects older than `older_than` that no commit
    /// took, and return them with those marked earlier, at most 1000. A commit can no
    /// longer take them.
    async fn claim_abandoned_objects(
        &self,
        older_than: Duration,
        limit: u32,
    ) -> Result<Vec<(TenantId, ObjectId)>>;
}

/// The rows of accounts and mail. Every method acts for one tenant, which it is given:
/// another tenant's accounts do not exist for it ([`Error::NotFound`]). Callers
/// authorize; the store does not.
#[async_trait]
pub trait Store: CrossTenant {
    /// Create an account with its Inbox, Junk, Trash, Sent, Drafts and the parent
    /// mailbox `Addresses`.
    async fn create_account(&self, tenant: TenantId) -> Result<Account>;

    /// Create the account of a shared mailbox: it has no identity.
    async fn create_shared_account(&self, tenant: TenantId) -> Result<Account>;

    /// An account.
    async fn account(&self, scope: AccountScope) -> Result<Account>;

    /// Every scope record of a device of the account's identity, as JSON, by number.
    async fn device_scopes(&self, scope: AccountScope, device: &str) -> Result<Vec<String>>;

    /// Keep a verified scope record, numbered above every one held
    /// ([`Error::RecipientsChanged`] otherwise), and advance the key revision, so that
    /// mail being sealed meanwhile is sealed again.
    async fn add_device_scope(
        &self,
        scope: AccountScope,
        device: &str,
        n: u32,
        record: &str,
    ) -> Result<()>;

    /// The history grants given to a device of the account's identity, oldest first.
    async fn history_grants(&self, scope: AccountScope, device: &str) -> Result<Vec<String>>;

    /// Keep a verified history grant.
    async fn add_history_grant(
        &self,
        scope: AccountScope,
        device: &str,
        record: &str,
    ) -> Result<()>;

    /// Give an account a delivery address and create the address's mailbox. An address
    /// has one owner across all tenants. `binding` is kept with it; adding an address
    /// the account already holds without one sets it.
    async fn add_address(
        &self,
        scope: AccountScope,
        address: &EmailAddress,
        also_inbox: bool,
        binding: &[u8],
    ) -> Result<Mailbox>;

    /// Give an account its identity. It has one for good: a second call fails with
    /// [`Error::IdentityBound`].
    async fn create_identity(
        &self,
        scope: AccountScope,
        did: &str,
        log: &str,
        binding: &[u8],
    ) -> Result<()>;

    /// An account's identity.
    async fn identity(&self, scope: AccountScope) -> Result<Option<StoredIdentity>>;

    /// Replace the stored key log, if the revision is still `revision`
    /// ([`Error::RecipientsChanged`] otherwise). Returns the new revision. The caller
    /// has checked that the new log extends the old one.
    async fn replace_key_log(&self, scope: AccountScope, revision: u64, log: &str) -> Result<u64>;

    /// Every stored receive-key record of an account, by device and number.
    async fn receive_keys(&self, scope: AccountScope) -> Result<Vec<String>>;

    /// Add verified receive-key records, if the revision is still `revision`
    /// ([`Error::RecipientsChanged`] otherwise). Returns the new revision.
    async fn add_receive_keys(
        &self,
        scope: AccountScope,
        revision: u64,
        records: &[StoredReceiveKey],
    ) -> Result<u64>;

    /// An account's mailboxes, by id.
    async fn mailboxes(&self, scope: AccountScope) -> Result<Vec<Mailbox>>;

    /// Record, durably, the objects about to be written to the blob store.
    async fn reserve_objects(
        &self,
        tenant: TenantId,
        objects: &[(AccountId, ObjectId)],
    ) -> Result<()>;

    /// In one transaction, create these messages of one tenant, their wraps and
    /// memberships, mark their raw objects live and advance the change counters. Either
    /// all exist afterwards or none.
    ///
    /// Fails with [`Error::NoRecipientKey`] if a message has no recipient or its
    /// account no identity, with [`Error::RecipientsChanged`] if the keys changed since
    /// [`NewMessage::keys_revision`], with [`Error::Invalid`] if the wraps are not
    /// exactly for its recipients, and with [`Error::ObjectGone`] if a raw object is
    /// not reserved.
    async fn commit_delivery(
        &self,
        tenant: TenantId,
        messages: &[NewMessage],
    ) -> Result<Vec<Committed>>;

    /// Messages, newest first.
    async fn messages(
        &self,
        scope: AccountScope,
        query: MessageQuery,
    ) -> Result<Vec<MessageRecord>>;

    /// One message.
    async fn message(&self, scope: AccountScope, id: EmailId) -> Result<Option<MessageRecord>>;

    /// The message whose raw object has this blob id.
    async fn message_by_blob(
        &self,
        scope: AccountScope,
        blob: BlobId,
    ) -> Result<Option<MessageRecord>>;

    /// The ids of an account's messages, or of one mailbox's, newest first: at most
    /// `limit` (capped at 500) from `position`, which counts from the end when negative.
    async fn message_page(
        &self,
        scope: AccountScope,
        mailbox: Option<MailboxId>,
        position: i64,
        limit: u32,
    ) -> Result<Page>;

    /// Open a session of the account that lasts `lifetime`, unbound to any device, and
    /// drop the account's expired ones.
    async fn create_session(
        &self,
        scope: AccountScope,
        token_hash: &[u8; 32],
        did: &str,
        lifetime: Duration,
    ) -> Result<()>;

    /// The unexpired session of this tenant with this secret.
    async fn session(&self, tenant: TenantId, token_hash: &[u8; 32]) -> Result<Option<WebSession>>;

    /// Give the session a nonce, in place of any it had.
    async fn set_session_nonce(
        &self,
        tenant: TenantId,
        token_hash: &[u8; 32],
        nonce: &[u8; 32],
        lifetime: Duration,
    ) -> Result<()>;

    /// Use up the session's nonce: it is given out once, and not after it expired.
    async fn take_session_nonce(
        &self,
        tenant: TenantId,
        token_hash: &[u8; 32],
    ) -> Result<Option<[u8; 32]>>;

    /// Bind an unexpired session to `device` and give it a new secret.
    /// [`Error::NotFound`] if it is gone.
    async fn bind_session(
        &self,
        tenant: TenantId,
        token_hash: &[u8; 32],
        new_token_hash: &[u8; 32],
        device: &str,
    ) -> Result<()>;

    /// End a session, if it is there.
    async fn delete_session(&self, tenant: TenantId, token_hash: &[u8; 32]) -> Result<()>;
    /// End the account's oldest sessions beyond the newest `keep`.
    async fn trim_sessions(&self, scope: AccountScope, keep: u32) -> Result<()>;

    /// Delete every wrap of the account for any of `keys`: how many there were.
    async fn delete_wraps(&self, scope: AccountScope, keys: &[KeyId]) -> Result<u64>;
    /// The wraps of these objects, all of them or only those for one key.
    async fn wraps(
        &self,
        scope: AccountScope,
        objects: &[ObjectId],
        key: Option<KeyId>,
    ) -> Result<Vec<ObjectWrap>>;

    /// Changes after `since`, oldest first. A page never ends inside one write, so it
    /// may exceed `limit`; the next page starts after the last `modseq` returned.
    async fn changes(&self, scope: AccountScope, since: u64, limit: u32) -> Result<Vec<Change>>;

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
