//! The Postgres store, against a real server. Runs only when
//! `OPENWORKPLACE_TEST_DATABASE_URL` is set (`scripts/test-db.sh`). Each test makes and
//! drops its own database.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::time::Duration;

use openworkplace_store::{
    BlobStore, ChangeKind, ChangeOp, DirBlobStore, Error, MessageQuery, NewMessage, PgStore, Store,
    StoredReceiveKey, sweep,
};
use openworkplace_types::meta::{Account, AuthVerdicts, RawObject, Role, SealedPart};
use openworkplace_types::seal::{self, PartKind};
use openworkplace_types::vault::ExchangeKey;
use openworkplace_types::vault::hpke::X25519Secret;
use openworkplace_types::vault::wrap::KeyId;
use openworkplace_types::{AccountId, BlobId, EmailAddress, MailboxId, ObjectId};
use serde_bytes::ByteBuf;
use sqlx::{AssertSqlSafe, Connection, PgConnection};

struct Db {
    store: PgStore,
    admin: String,
    name: String,
}

impl Db {
    async fn new() -> Option<Db> {
        let Ok(admin) = std::env::var("OPENWORKPLACE_TEST_DATABASE_URL") else {
            eprintln!("skipped: OPENWORKPLACE_TEST_DATABASE_URL is not set");
            return None;
        };
        let name = format!("store_{}", ObjectId::random().unwrap());
        let mut c = PgConnection::connect(&admin).await.unwrap();
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut c)
            .await
            .unwrap();
        let base = admin.rsplit_once('/').unwrap().0;
        let store = PgStore::connect(&format!("{base}/{name}"), 8)
            .await
            .unwrap();
        store.migrate().await.unwrap();
        // Migrating again changes nothing.
        store.migrate().await.unwrap();
        Some(Db { store, admin, name })
    }

    async fn drop(self) {
        self.store.close().await;
        let mut c = PgConnection::connect(&self.admin).await.unwrap();
        sqlx::query(AssertSqlSafe(format!("DROP DATABASE {}", self.name)))
            .execute(&mut c)
            .await
            .unwrap();
    }

    async fn account(&self) -> Account {
        let tenant = self.store.create_tenant().await.unwrap();
        self.store.create_account(tenant).await.unwrap()
    }

    /// An account with an identity, at key revision 1. The store checks none of it.
    async fn bound(&self) -> Account {
        let a = self.account().await;
        self.store
            .create_identity(a.id, "did:kith:x", "[]", &[0; 32])
            .await
            .unwrap();
        a
    }
}

fn addr(s: &str) -> EmailAddress {
    s.parse().unwrap()
}

/// A sealed message for `account`, wrapped to `keys`, filed in `mailboxes`.
fn message(account: AccountId, keys: &[&ExchangeKey], mailboxes: &[MailboxId]) -> NewMessage {
    let public: Vec<[u8; 32]> = keys.iter().map(|k| k.public()).collect();
    let raw = seal::seal(account, PartKind::Raw, b"raw", &public).unwrap();
    let sum = seal::seal(account, PartKind::Summary, b"sum", &public).unwrap();
    let doc = seal::seal(account, PartKind::Document, b"doc", &public).unwrap();
    let part = |s: &seal::Sealed| SealedPart {
        object_id: s.object_id,
        sealed: ByteBuf::from(s.bytes.clone()),
    };
    NewMessage {
        account,
        received_at: 1_795_000_000_000,
        size: 3,
        delivered_to: "bob@example.com".into(),
        auth: AuthVerdicts::default(),
        keywords: vec![],
        mailbox_ids: mailboxes.to_vec(),
        raw: RawObject {
            object_id: raw.object_id,
            blob_id: BlobId::of(&raw.bytes).unwrap(),
            sealed_size: raw.bytes.len() as u64,
        },
        summary: part(&sum),
        document: part(&doc),
        recipients: public.iter().map(KeyId::of).collect(),
        keys_revision: 1,
        wraps: [raw.wraps, sum.wraps, doc.wraps].concat(),
    }
}

#[tokio::test]
async fn addresses_and_mailboxes() {
    let Some(db) = Db::new().await else { return };
    let s = &db.store;
    let a = db.account().await;
    let b = db.account().await;
    let boxes = s.mailboxes(a.id).await.unwrap();
    assert_eq!(boxes.len(), 6);
    assert!(boxes.iter().any(|m| m.role == Some(Role::Inbox)));

    let made = s
        .add_address(a.id, &addr("Sales@Example.com"), true, &[1; 32])
        .await
        .unwrap();
    assert_eq!(made.name, "sales@example.com");
    assert_eq!(made.delivery_address.as_deref(), Some("sales@example.com"));
    let parent = boxes.iter().find(|m| m.name == "Addresses").unwrap();
    assert_eq!(made.parent_id, Some(parent.id));

    // One owner per address, across tenants.
    for account in [a.id, b.id] {
        let again = s
            .add_address(account, &addr("sales@example.COM"), true, &[2; 32])
            .await;
        assert!(matches!(again, Err(Error::AddressTaken)));
    }
    assert_eq!(s.mailboxes(b.id).await.unwrap().len(), 6);

    let route = s
        .resolve_address(&addr("SALES@example.com"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((route.account, route.tenant), (a.id, a.tenant));
    assert_eq!(route.binding.as_deref(), Some(&[1; 32][..]));
    assert_eq!(route.address_mailbox, made.id);
    assert!(
        s.resolve_address(&addr("x@example.com"))
            .await
            .unwrap()
            .is_none()
    );
    assert!(s.hosts_domain("Example.com").await.unwrap());
    assert!(!s.hosts_domain("example.org").await.unwrap());
    assert!(matches!(
        s.account(AccountId([0; 16])).await,
        Err(Error::NotFound(_))
    ));
    db.drop().await;
}

#[tokio::test]
async fn delivery_listing_wraps_changes_and_key_removal() {
    let Some(db) = Db::new().await else { return };
    let s = &db.store;
    let a = db.bound().await;
    let (phone, kit) = (ExchangeKey::generate(), ExchangeKey::generate());
    let before = s.account(a.id).await.unwrap().modseq;

    // Two messages in the same millisecond get different ids.
    let first = message(a.id, &[&phone, &kit], &[MailboxId(1), MailboxId(2)]);
    let second = message(a.id, &[&phone, &kit], &[MailboxId(1)]);
    s.reserve_objects(&[(a.id, first.raw.object_id), (a.id, second.raw.object_id)])
        .await
        .unwrap();
    let done = s
        .commit_delivery(&[first.clone(), second.clone()])
        .await
        .unwrap();
    assert_eq!(done[0].id.0, 1_795_000_000_000_000);
    assert_eq!(done[1].id.0, 1_795_000_000_000_001);
    assert!(done[1].modseq > done[0].modseq && done[0].modseq > before);

    let list = s.messages(a.id, MessageQuery::default()).await.unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, done[1].id);
    let got = s.message(a.id, done[0].id).await.unwrap().unwrap();
    assert_eq!(got.mailbox_ids, [MailboxId(1), MailboxId(2)]);
    assert_eq!(got.raw, first.raw);
    assert_eq!(got.summary, first.summary);
    assert_eq!(got.document, first.document);
    let junk = MessageQuery {
        mailbox: Some(MailboxId(2)),
        ..Default::default()
    };
    assert_eq!(s.messages(a.id, junk).await.unwrap().len(), 1);
    let older = MessageQuery {
        before: Some(done[1].id),
        ..Default::default()
    };
    assert_eq!(s.messages(a.id, older).await.unwrap()[0].id, done[0].id);
    let boxes = s.mailboxes(a.id).await.unwrap();
    assert_eq!((boxes[0].total_emails, boxes[0].unread_emails), (2, 2));
    // Another account sees none of it.
    let other = db.account().await;
    assert!(s.message(other.id, done[0].id).await.unwrap().is_none());
    assert!(
        s.wraps(other.id, &[first.raw.object_id], None)
            .await
            .unwrap()
            .is_empty()
    );

    let objects = [
        got.raw.object_id,
        got.summary.object_id,
        got.document.object_id,
    ];
    assert_eq!(s.wraps(a.id, &objects, None).await.unwrap().len(), 6);
    let key = openworkplace_types::vault::wrap::KeyId::of(&phone.public());
    assert_eq!(s.wraps(a.id, &objects, Some(key)).await.unwrap().len(), 3);

    let changes = s.changes(a.id, before, 1000).await.unwrap();
    assert!(changes.iter().any(|c| c.kind == ChangeKind::Email
        && c.op == ChangeOp::Created
        && c.object == done[0].id.0));
    // A page keeps each write whole.
    let page = s.changes(a.id, before, 1).await.unwrap();
    assert_eq!(page.len(), 3);
    assert!(page.iter().all(|c| c.modseq == done[0].modseq));
    assert!(
        s.changes(a.id, done[1].modseq, 10)
            .await
            .unwrap()
            .is_empty()
    );

    db.drop().await;
}

#[tokio::test]
async fn a_refused_commit_leaves_nothing() {
    let Some(db) = Db::new().await else { return };
    let s = &db.store;
    let (a, b) = (db.account().await, db.account().await);
    let key = ExchangeKey::generate();

    // No identity yet.
    let m = message(a.id, &[&key], &[MailboxId(1)]);
    s.reserve_objects(&[(a.id, m.raw.object_id)]).await.unwrap();
    assert!(matches!(
        s.commit_delivery(std::slice::from_ref(&m)).await,
        Err(Error::NoRecipientKey)
    ));
    s.create_identity(a.id, "did:kith:x", "[]", &[0; 32])
        .await
        .unwrap();
    assert!(matches!(
        s.create_identity(a.id, "did:kith:y", "[]", &[0; 32]).await,
        Err(Error::IdentityBound)
    ));
    // No recipient.
    let mut nobody = m.clone();
    nobody.recipients.clear();
    nobody.wraps.clear();
    assert!(matches!(
        s.commit_delivery(&[nobody]).await,
        Err(Error::NoRecipientKey)
    ));
    // Not reserved.
    let loose = message(a.id, &[&key], &[MailboxId(1)]);
    assert!(matches!(
        s.commit_delivery(&[m.clone(), loose]).await,
        Err(Error::ObjectGone)
    ));
    // Across tenants.
    let far = message(b.id, &[&key], &[MailboxId(1)]);
    assert!(matches!(
        s.commit_delivery(&[m.clone(), far]).await,
        Err(Error::CrossTenant)
    ));
    // No such mailbox.
    let mut lost = m.clone();
    lost.mailbox_ids = vec![MailboxId(999)];
    assert!(s.commit_delivery(&[lost]).await.is_err());
    // A missing wrap, and keys that changed after sealing.
    let mut short = m.clone();
    short.wraps.pop();
    assert!(matches!(
        s.commit_delivery(&[short]).await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(s.replace_key_log(a.id, 1, "[1]").await.unwrap(), 2);
    assert!(matches!(
        s.replace_key_log(a.id, 1, "[2]").await,
        Err(Error::RecipientsChanged)
    ));
    let record = StoredReceiveKey {
        device: "d".into(),
        n: 1,
        record: "{}".into(),
    };
    assert!(matches!(
        s.add_receive_keys(a.id, 1, std::slice::from_ref(&record))
            .await,
        Err(Error::RecipientsChanged)
    ));
    assert!(s.receive_keys(a.id).await.unwrap().is_empty());
    assert_eq!(s.add_receive_keys(a.id, 2, &[record]).await.unwrap(), 3);
    assert_eq!(s.receive_keys(a.id).await.unwrap(), ["{}"]);
    let identity = s.identity(a.id).await.unwrap().unwrap();
    assert_eq!((identity.log.as_str(), identity.revision), ("[1]", 3));
    assert!(matches!(
        s.commit_delivery(std::slice::from_ref(&m)).await,
        Err(Error::RecipientsChanged)
    ));
    assert!(
        s.messages(a.id, MessageQuery::default())
            .await
            .unwrap()
            .is_empty()
    );
    db.drop().await;
}

#[tokio::test]
async fn the_sweeper_takes_only_abandoned_objects() {
    let Some(db) = Db::new().await else { return };
    let s = &db.store;
    let a = db.bound().await;
    let key = ExchangeKey::generate();
    let root = std::env::temp_dir().join(format!("openworkplace-sweep-{}", db.name));
    let blobs = DirBlobStore::open(&root).unwrap();

    let kept = message(a.id, &[&key], &[MailboxId(1)]);
    let lost = message(a.id, &[&key], &[MailboxId(1)]);
    for m in [&kept, &lost] {
        s.reserve_objects(&[(a.id, m.raw.object_id)]).await.unwrap();
        blobs
            .put(a.tenant, m.raw.object_id, b"sealed".to_vec())
            .await
            .unwrap();
    }
    s.commit_delivery(std::slice::from_ref(&kept))
        .await
        .unwrap();

    assert_eq!(
        sweep(s, &blobs, Duration::from_secs(3600)).await.unwrap(),
        0
    );
    // Claimed but not yet removed: a late commit loses, and the next sweep finishes.
    assert_eq!(
        s.claim_abandoned_objects(Duration::ZERO, 10).await.unwrap(),
        [(a.tenant, lost.raw.object_id)]
    );
    assert!(matches!(
        s.commit_delivery(std::slice::from_ref(&lost)).await,
        Err(Error::ObjectGone)
    ));
    assert_eq!(
        sweep(s, &blobs, Duration::from_secs(3600)).await.unwrap(),
        1
    );
    assert!(blobs.get(a.tenant, lost.raw.object_id).await.is_err());
    assert!(blobs.get(a.tenant, kept.raw.object_id).await.is_ok());
    assert_eq!(sweep(s, &blobs, Duration::ZERO).await.unwrap(), 0);
    std::fs::remove_dir_all(root).unwrap();
    db.drop().await;
}
