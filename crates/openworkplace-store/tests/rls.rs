//! Tenant isolation, against a real server. Runs only when
//! `OPENWORKPLACE_TEST_DATABASE_URL` is set (`scripts/test-db.sh`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;

use std::collections::BTreeSet;
use std::time::Duration;

use openworkplace_store::{
    CrossTenant, Error, FileCommit, FileStore, MessageQuery, NewMessage, OrgRow, PgStore,
    SharedStore, SharingChange, Store, StoredEntry, StoredReceiveKey, migrate,
};
use openworkplace_types::meta::{AuthVerdicts, RawObject, SealedPart};
use openworkplace_types::seal::{self, PartKind};
use openworkplace_types::vault::ExchangeKey;
use openworkplace_types::vault::hpke::X25519Secret;
use openworkplace_types::vault::wrap::KeyId;
use openworkplace_types::{
    AccountId, AccountScope, BlobId, EmailAddress, EmailId, MailboxId, ObjectId, TenantId,
};
use serde_bytes::ByteBuf;
use sqlx::{AssertSqlSafe, Connection, PgConnection, Row};
use support::{APP, OWNER, Scratch, connect, execute, role};
use uuid::Uuid;

/// Every table of tenant data, in an order in which their rows may be deleted.
const TABLES: [&str; 34] = [
    "draft_wrap",
    "draft_attachment",
    "draft",
    "folder_share",
    "file_wrap",
    "file_part",
    "file_version",
    "file_node",
    "file_state",
    "identity_node",
    "history_grant",
    "device_scope",
    "ring_share",
    "ring_inbound",
    "ring",
    "grant_entry",
    "tenant_admin",
    "tenant_org",
    "dkim_key",
    "delivery",
    "submission",
    "upload",
    "web_session",
    "change_log",
    "object_wrap",
    "message_mailbox",
    "message",
    "object",
    "receive_key",
    "account_identity",
    "address",
    "mailbox",
    "account",
    "tenant",
];

/// A tenant with a row in every table.
struct Tenant {
    scope: AccountScope,
    /// Its `tenant_no`.
    no: i32,
    address: EmailAddress,
    email: EmailId,
    delivered: NewMessage,
    /// A reservation nothing took.
    pending: ObjectId,
}

fn message(account: AccountId) -> NewMessage {
    let public = [ExchangeKey::generate().public()];
    let raw = seal::seal(account, PartKind::Raw, b"raw", &public).unwrap();
    let sum = seal::seal(account, PartKind::Summary, b"sum", &public).unwrap();
    let doc = seal::seal(account, PartKind::Document, b"doc", &public).unwrap();
    let part = |s: &seal::Sealed| SealedPart {
        object_id: s.object_id,
        sealed: ByteBuf::from(s.bytes.clone()),
    };
    NewMessage {
        ring: None,
        account,
        received_at: 1_795_000_000_000,
        size: 3,
        delivered_to: "bob@example.com".into(),
        auth: AuthVerdicts::default(),
        keywords: vec![],
        mailbox_ids: vec![MailboxId(1)],
        raw: RawObject {
            object_id: raw.object_id,
            blob_id: BlobId::of(&raw.bytes).unwrap(),
            sealed_size: raw.bytes.len() as u64,
        },
        summary: part(&sum),
        document: part(&doc),
        recipients: public.iter().map(KeyId::of).collect(),
        keys_revision: 2,
        wraps: [raw.wraps, sum.wraps, doc.wraps].concat(),
    }
}

async fn tenant(db: &Scratch, store: &PgStore, name: &str) -> Tenant {
    let id = store.create_tenant().await.unwrap();
    let scope = store.create_account(id).await.unwrap().scope();
    let address: EmailAddress = format!("bob@{name}.example").parse().unwrap();
    store
        .add_address(scope, &address, true, &[7; 32])
        .await
        .unwrap();
    store
        .create_identity(scope, "did:kith:x", "[]", &[0; 32])
        .await
        .unwrap();
    let record = StoredReceiveKey {
        device: "d".into(),
        n: 1,
        record: format!("\"{name}\""),
    };
    store.add_receive_keys(scope, 1, &[record]).await.unwrap();
    let hour = Duration::from_secs(3600);
    store
        .create_session(scope, &[1; 32], "did:kith:x", hour)
        .await
        .unwrap();
    let delivered = message(scope.account);
    let pending = ObjectId::random().unwrap();
    store
        .reserve_objects(
            id,
            &[
                (scope.account, delivered.raw.object_id),
                (scope.account, pending),
            ],
        )
        .await
        .unwrap();
    let done = store
        .commit_delivery(id, std::slice::from_ref(&delivered))
        .await
        .unwrap();
    let mut c = connect(&db.url).await;
    let no = sqlx::query_scalar("SELECT no FROM tenant WHERE id = $1")
        .bind(Uuid::from_bytes(id.0))
        .fetch_one(&mut c)
        .await
        .unwrap();
    // One row of the outbound queue's tables.
    for sql in [
        format!(
            "INSERT INTO upload SELECT {no}, no, decode(repeat('01', 16), 'hex'), 'x', 1, 't', \
             now(), now() + interval '1 hour' FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO submission (tenant_no, account_no, id, identity, email_id, mail_from, \
             size, content, headers, expires_at) SELECT {no}, no, 1, 1, {}, 'a@x.example', 1, \
             'x', 'x', now() + interval '1 day' FROM account WHERE tenant_no = {no}",
            done[0].id.0
        ),
        format!(
            "INSERT INTO delivery (tenant_no, account_no, submission, address, rcpt, domain, \
             state, next_attempt) SELECT {no}, no, 1, 'b@y.example', 'b@y.example', 'y.example', \
             'queued', now() + interval '1 day' FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO dkim_key (tenant_no, domain, slot, public_key, private) \
             VALUES ({no}, '{name}.example', 'e1', 'p{name}', 's{name}')"
        ),
        format!(
            "INSERT INTO tenant_org (tenant_no, org_did, custody, recovery, binding) \
             VALUES ({no}, 'did:kith:{name}', 'server', 'admins_only', \
             decode(repeat('05', 32), 'hex'))"
        ),
        format!(
            "INSERT INTO tenant_admin VALUES ({no}, 'did:kith:x', decode(repeat('06', 32), 'hex'))"
        ),
        format!("INSERT INTO grant_entry VALUES ({no}, 1, 'd{name}', '{{}}')"),
        format!(
            "INSERT INTO ring (tenant_no, account_no, lineage, epoch) \
             SELECT {no}, no, 0, 0 FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO ring_inbound (tenant_no, account_no, lineage, epoch, record) \
             SELECT {no}, no, 0, 0, '{{}}' FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO ring_share (tenant_no, account_no, lineage, from_epoch, did, device, \
             key_id, purpose, digest, share, uploader_did, uploader_device) \
             SELECT {no}, no, 0, 0, 'did:kith:x', 'd', decode(repeat('07', 8), 'hex'), 'join', \
             decode(repeat('08', 32), 'hex'), 'x', 'did:kith:x', 'd' \
             FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO device_scope (tenant_no, account_no, device, n, record) \
             SELECT {no}, no, 'd', 1, '{{}}' FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO history_grant (tenant_no, account_no, device, record) \
             SELECT {no}, no, 'd', '{{}}' FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO identity_node (tenant_no, node_id, account_no, mailbox_id) \
             SELECT {no}, 'i{name}', no, 1 FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO file_state (tenant_no, account_no) \
             SELECT {no}, no FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO file_node (tenant_no, account_no, id, directory, name_object, name, \
             created_at, modified_at) SELECT {no}, no, 1, true, \
             decode(repeat('09', 16), 'hex'), 'x', 0, 0 FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO file_version (tenant_no, account_no, node_id, no, info_object, info, \
             content_object, size, by_did, by_device, created_at) SELECT {no}, no, 1, 1, \
             decode(repeat('0a', 16), 'hex'), 'x', decode(repeat('0b', 16), 'hex'), 1, \
             'did:kith:x', 'd', 0 FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO object (tenant_no, object_id, account_no, state, size) SELECT {no}, \
             decode(repeat('{no:02x}', 16), 'hex'), no, 'live', 1 FROM account \
             WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO file_part (tenant_no, account_no, content_object, idx, object_id, \
             size, by_did, by_device) SELECT {no}, no, decode(repeat('0b', 16), 'hex'), 0, \
             decode(repeat('{no:02x}', 16), 'hex'), 1, 'did:kith:x', 'd' FROM account \
             WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO file_wrap (tenant_no, account_no, object_id, key_id, wrap) \
             SELECT {no}, no, decode(repeat('09', 16), 'hex'), decode(repeat('0c', 8), 'hex'), \
             decode(repeat('0d', 95), 'hex') FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO draft (tenant_no, account_no, id, revision, object_id, record, \
             saved_at) SELECT {no}, no, decode(repeat('0e', 16), 'hex'), 1, \
             decode(repeat('0f', 16), 'hex'), 'x', 0 FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO object (tenant_no, object_id, account_no, state, size) SELECT {no}, \
             decode(repeat('{no:02x}', 15) || 'ff', 'hex'), no, 'live', 1 FROM account \
             WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO draft_attachment (tenant_no, account_no, content, object_id, size, \
             draft_id) SELECT {no}, no, decode(repeat('10', 16), 'hex'), \
             decode(repeat('{no:02x}', 15) || 'ff', 'hex'), 1, decode(repeat('0e', 16), 'hex') \
             FROM account WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO draft_wrap (tenant_no, account_no, draft_id, object_id, key_id, wrap) \
             SELECT {no}, no, decode(repeat('0e', 16), 'hex'), decode(repeat('0f', 16), 'hex'), \
             decode(repeat('0c', 8), 'hex'), decode(repeat('0d', 95), 'hex') FROM account \
             WHERE tenant_no = {no}"
        ),
        format!(
            "INSERT INTO folder_share (tenant_no, account_no, owner_no, node_id, owner_did) \
             SELECT {no}, no, no, 1, 'did:kith:x' FROM account WHERE tenant_no = {no}"
        ),
    ] {
        execute(&db.url, &sql).await.unwrap();
    }
    Tenant {
        scope,
        no,
        address,
        email: done[0].id,
        delivered,
        pending,
    }
}

async fn two(db: &Scratch) -> (PgStore, Tenant, Tenant) {
    let store = db.store().await;
    let a = tenant(db, &store, "a").await;
    let b = tenant(db, &store, "b").await;
    (store, a, b)
}

async fn count(c: &mut PgConnection, from: &str) -> i64 {
    sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {from}")))
        .fetch_one(c)
        .await
        .unwrap()
}

async fn run(c: &mut PgConnection, sql: &str) -> sqlx::Result<u64> {
    Ok(sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
        .execute(c)
        .await?
        .rows_affected())
}

fn name_tenant(tenant: TenantId) -> String {
    format!(
        "SET LOCAL openworkplace.tenant = '{}'",
        Uuid::from_bytes(tenant.0)
    )
}

/// The SQLSTATE of a refused statement. 42501 is "insufficient privilege", which a
/// row-level security violation also raises.
fn refusal(result: sqlx::Result<u64>) -> (String, String) {
    match result {
        Err(sqlx::Error::Database(e)) => (e.code().unwrap().into_owned(), e.message().to_owned()),
        other => panic!("not refused: {other:?}"),
    }
}

/// A table's column that tells tenants apart, and tenant `t`'s value of it.
fn owned(table: &str, t: &Tenant) -> String {
    if table == "tenant" {
        format!("no = {}", t.no)
    } else {
        format!("tenant_no = {}", t.no)
    }
}

/// Every row of every table there is, for comparing before and after.
async fn snapshot(db: &Scratch) -> Vec<String> {
    let mut c = connect(&db.url).await;
    let mut all = Vec::new();
    for table in TABLES {
        // An older schema has fewer tables.
        let present: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
            .bind(table)
            .fetch_one(&mut c)
            .await
            .unwrap();
        if !present {
            continue;
        }
        // Without the columns later migrations added, whose values are only defaults here.
        let added = match table {
            "account" => " - 'kind'",
            "message" => " - 'lineage' - 'epoch'",
            _ => "",
        };
        let rows: Vec<String> = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT (to_jsonb(t){added})::text FROM {table} t ORDER BY 1"
        )))
        .fetch_all(&mut c)
        .await
        .unwrap();
        all.extend(rows.into_iter().map(|r| format!("{table} {r}")));
    }
    all
}

/// Give the application role every privilege, so that only the policies are in its way.
async fn grant_everything(db: &Scratch) {
    execute(
        &db.owner_url,
        &format!("GRANT ALL ON ALL TABLES IN SCHEMA public TO {APP}"),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn every_table_of_tenant_data_forces_row_level_security() {
    let Some(db) = Scratch::migrated("rls").await else {
        return;
    };
    let mut c = connect(&db.url).await;
    let rows = sqlx::query(
        "SELECT c.relname::text AS name, c.relrowsecurity AND c.relforcerowsecurity AS forced, \
           EXISTS (SELECT 1 FROM pg_attribute a WHERE a.attrelid = c.oid \
                   AND a.attname = 'tenant_no' AND a.attnotnull) AS keyed, \
           ARRAY(SELECT p.polname::text FROM pg_policy p WHERE p.polrelid = c.oid \
                 AND 0 = ANY (p.polroles)) AS public_policies \
         FROM pg_class c WHERE c.relnamespace = 'public'::regnamespace AND c.relkind IN ('r', 'p') \
         AND c.relname NOT IN ('_sqlx_migrations', 'signup_invitation')",
    )
    .fetch_all(&mut c)
    .await
    .unwrap();
    let mut names = BTreeSet::new();
    for row in rows {
        let name: String = row.get("name");
        assert!(row.get::<bool, _>("forced"), "{name}");
        assert!(name == "tenant" || row.get::<bool, _>("keyed"), "{name}");
        assert_eq!(
            row.get::<Vec<String>, _>("public_policies"),
            ["tenant_isolation"],
            "{name}"
        );
        names.insert(name);
    }
    assert_eq!(names, TABLES.iter().map(|t| (*t).to_owned()).collect());
    // The one table left out is the server's own: nothing in it is a tenant's.
    let tenanted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_attribute WHERE attrelid = 'signup_invitation'::regclass \
         AND attname IN ('tenant_no', 'account_no')",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    assert_eq!(tenanted, 0);
    db.drop().await;
}

#[tokio::test]
async fn without_a_tenant_nothing_is_seen_or_written() {
    let Some(db) = Scratch::migrated("rls").await else {
        return;
    };
    let (store, a, _) = two(&db).await;
    grant_everything(&db).await;
    let before = snapshot(&db).await;
    // The owner is held to the same rule, apart from what the definer functions need.
    let mut owner = connect(&db.owner_url).await;
    for table in ["message", "mailbox", "change_log", "object_wrap"] {
        assert_eq!(count(&mut owner, table).await, 0, "owner: {table}");
    }

    let mut c = connect(&db.app_url).await;
    // Never set on this connection; empty after a transaction that set it; set to empty.
    for setting in ["never", "after a transaction", "empty"] {
        match setting {
            "after a transaction" => {
                run(&mut c, "BEGIN").await.unwrap();
                run(&mut c, &name_tenant(a.scope.tenant)).await.unwrap();
                assert_eq!(count(&mut c, "message").await, 1);
                run(&mut c, "COMMIT").await.unwrap();
            }
            "empty" => {
                run(&mut c, "SET openworkplace.tenant = ''").await.unwrap();
            }
            _ => {}
        }
        for table in TABLES {
            assert_eq!(count(&mut c, table).await, 0, "{setting}: {table}");
            let delete = format!("DELETE FROM {table}");
            assert_eq!(run(&mut c, &delete).await.unwrap(), 0, "{setting}: {table}");
            let column = if table == "tenant" { "no" } else { "tenant_no" };
            let update = format!("UPDATE {table} SET {column} = {column}");
            // An identity column refuses any value before rows are looked at.
            if table != "tenant" {
                assert_eq!(run(&mut c, &update).await.unwrap(), 0, "{setting}: {table}");
            }
        }
        let insert = run(
            &mut c,
            &format!(
                "INSERT INTO change_log (tenant_no, account_no, modseq, kind, object, op) \
                 VALUES ({}, 1, 99, 'email', 1, 'created')",
                a.no
            ),
        )
        .await;
        assert!(
            refusal(insert).1.contains("row-level security"),
            "{setting}"
        );
        let insert = run(&mut c, "INSERT INTO tenant (id) VALUES (gen_random_uuid())").await;
        assert!(
            refusal(insert).1.contains("row-level security"),
            "{setting}"
        );
    }
    // A tenant that does not exist, and a value that is no tenant at all.
    run(
        &mut c,
        "SET openworkplace.tenant = '00000000-0000-0000-0000-000000000000'",
    )
    .await
    .unwrap();
    for table in TABLES {
        assert_eq!(count(&mut c, table).await, 0, "{table}");
    }
    run(&mut c, "SET openworkplace.tenant = 'x'' OR true --'")
        .await
        .unwrap();
    assert!(run(&mut c, "SELECT count(*) FROM message").await.is_err());
    assert_eq!(snapshot(&db).await, before);
    store.close().await;
    db.drop().await;
}

#[tokio::test]
async fn raw_sql_of_one_tenant_cannot_touch_another() {
    let Some(db) = Scratch::migrated("rls").await else {
        return;
    };
    let (store, a, b) = two(&db).await;
    grant_everything(&db).await;
    let before = snapshot(&db).await;
    let mut su = connect(&db.url).await;
    let mut c = connect(&db.app_url).await;

    for table in TABLES {
        let (mine, theirs) = (owned(table, &a), owned(table, &b));
        let own = count(&mut su, &format!("{table} WHERE {mine}")).await;
        assert!(own > 0 && count(&mut su, &format!("{table} WHERE {theirs}")).await > 0);

        let mut tx = c.begin().await.unwrap();
        run(&mut tx, &name_tenant(a.scope.tenant)).await.unwrap();
        // Read.
        assert_eq!(count(&mut tx, table).await, own, "{table}");
        let sees = count(&mut tx, &format!("{table} WHERE {theirs}")).await;
        assert_eq!(sees, 0, "{table}");
        // Delete.
        let gone = run(&mut tx, &format!("DELETE FROM {table} WHERE {theirs}"))
            .await
            .unwrap();
        assert_eq!(gone, 0, "{table}");
        tx.rollback().await.unwrap();

        // Update: another tenant's rows are not there, and none may be given to it.
        if table != "tenant" {
            let mut tx = c.begin().await.unwrap();
            run(&mut tx, &name_tenant(a.scope.tenant)).await.unwrap();
            let sql = format!("UPDATE {table} SET tenant_no = tenant_no WHERE {theirs}");
            assert_eq!(run(&mut tx, &sql).await.unwrap(), 0, "{table}");
            let sql = format!("UPDATE {table} SET tenant_no = {}", b.no);
            let (code, text) = refusal(run(&mut tx, &sql).await);
            assert_eq!(code, "42501", "{table}: {text}");
            assert!(text.contains("row-level security"), "{table}: {text}");
            tx.rollback().await.unwrap();
        }

        // Insert: a copy of one of the other tenant's rows.
        let row: String = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT to_jsonb(t)::text FROM {table} t WHERE {theirs} LIMIT 1"
        )))
        .fetch_one(&mut su)
        .await
        .unwrap();
        let mut tx = c.begin().await.unwrap();
        run(&mut tx, &name_tenant(a.scope.tenant)).await.unwrap();
        let sql = format!(
            "INSERT INTO {table} OVERRIDING SYSTEM VALUE \
             SELECT * FROM jsonb_populate_record(NULL::{table}, $row${row}$row$::jsonb)"
        );
        let (code, text) = refusal(run(&mut tx, &sql).await);
        assert_eq!(code, "42501", "{table}: {text}");
        assert!(text.contains("row-level security"), "{table}: {text}");
        tx.rollback().await.unwrap();
    }

    // A statement with no condition at all reaches only the named tenant.
    let mut tx = c.begin().await.unwrap();
    run(&mut tx, &name_tenant(a.scope.tenant)).await.unwrap();
    for table in TABLES {
        let own = count(&mut su, &format!("{table} WHERE {}", owned(table, &a))).await;
        let gone = run(&mut tx, &format!("DELETE FROM {table}")).await.unwrap();
        // In this order no row goes by a cascade first.
        assert_eq!(gone, u64::try_from(own).unwrap(), "{table}");
    }
    tx.rollback().await.unwrap();
    assert_eq!(snapshot(&db).await, before);
    store.close().await;
    db.drop().await;
}

#[tokio::test]
async fn the_runtime_role_has_only_the_privileges_the_store_uses() {
    let Some(db) = Scratch::migrated("rls").await else {
        return;
    };
    let (store, a, _) = two(&db).await;
    // Even for its own tenant.
    let mut c = connect(&db.app_url).await;
    for sql in [
        "DELETE FROM message",
        "DELETE FROM tenant",
        "DELETE FROM change_log",
        "UPDATE message SET size = 0",
        "UPDATE account SET id = gen_random_uuid()",
        "UPDATE address SET account_no = 0",
        "UPDATE mailbox SET name = 'x'",
        "UPDATE web_session SET did = 'did:kith:y'",
        "UPDATE submission SET mail_from = 'x@y.example'",
        "UPDATE submission SET expires_at = now() + interval '1 year'",
        "UPDATE delivery SET rcpt = 'x@y.example'",
        "DELETE FROM delivery",
        "UPDATE upload SET content = 'x'",
        "DELETE FROM dkim_key",
        "UPDATE account SET kind = 'shared'",
        "DELETE FROM tenant_org",
        "UPDATE tenant_org SET org_did = 'did:kith:z'",
        "UPDATE tenant_org SET custody = 'admins'",
        "DELETE FROM tenant_admin",
        "UPDATE tenant_admin SET did = 'x'",
        "DELETE FROM grant_entry",
        "UPDATE grant_entry SET entry = 'x'",
        "DELETE FROM ring",
        "DELETE FROM ring_inbound",
        "UPDATE ring_inbound SET record = 'x'",
        "UPDATE ring_share SET share = 'x'",
        "DELETE FROM device_scope",
        "UPDATE device_scope SET record = 'x'",
        "DELETE FROM history_grant",
        "UPDATE identity_node SET account_no = 0",
        "UPDATE message SET lineage = 1",
        "UPDATE dkim_key SET private = 'x'",
        "UPDATE web_session SET account_no = 0",
        "UPDATE web_session SET expires_at = now() + interval '1 year'",
        "TRUNCATE message CASCADE",
        "ALTER TABLE message DISABLE ROW LEVEL SECURITY",
        "DROP POLICY tenant_isolation ON message",
        "CREATE TABLE intruder (x int)",
        "SET ROLE openworkplace_test_owner",
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
         VALUES (9, 'x', true, '', 0)",
    ] {
        let mut tx = c.begin().await.unwrap();
        run(&mut tx, &name_tenant(a.scope.tenant)).await.unwrap();
        let (code, text) = refusal(run(&mut tx, sql).await);
        assert_eq!(code, "42501", "{sql}: {text}");
        tx.rollback().await.unwrap();
    }
    // With row security off, a query that policies would narrow is an error.
    run(&mut c, "SET row_security = off").await.unwrap();
    let (code, _) = refusal(run(&mut c, "SELECT * FROM message").await);
    assert_eq!(code, "42501");
    store.close().await;
    db.drop().await;
}

#[tokio::test]
async fn the_store_of_one_tenant_cannot_touch_another() {
    let Some(db) = Scratch::migrated("rls").await else {
        return;
    };
    let (s, a, b) = two(&db).await;
    // Tenant A naming tenant B's account.
    let wrong = AccountScope {
        tenant: a.scope.tenant,
        account: b.scope.account,
    };
    let none = |e: Error| assert!(matches!(e, Error::NotFound("account")), "{e}");
    let objects = [b.delivered.raw.object_id];
    let address: EmailAddress = "new@a.example".parse().unwrap();
    none(s.account(wrong).await.unwrap_err());
    none(
        s.add_address(wrong, &address, true, &[1; 32])
            .await
            .unwrap_err(),
    );
    none(
        s.add_address(wrong, &b.address, true, &[1; 32])
            .await
            .unwrap_err(),
    );
    none(
        s.create_identity(wrong, "did:kith:y", "[]", &[1; 32])
            .await
            .unwrap_err(),
    );
    none(s.identity(wrong).await.unwrap_err());
    none(s.replace_key_log(wrong, 2, "[1]").await.unwrap_err());
    none(s.receive_keys(wrong).await.unwrap_err());
    let record = StoredReceiveKey {
        device: "e".into(),
        n: 1,
        record: "{}".into(),
    };
    none(s.add_receive_keys(wrong, 2, &[record]).await.unwrap_err());
    none(s.mailboxes(wrong).await.unwrap_err());
    none(
        s.messages(wrong, MessageQuery::default())
            .await
            .unwrap_err(),
    );
    none(s.message(wrong, b.email).await.unwrap_err());
    none(s.wraps(wrong, &objects, None).await.unwrap_err());
    none(s.changes(wrong, 0, 10).await.unwrap_err());
    none(s.message_page(wrong, None, 0, 10).await.unwrap_err());
    none(
        s.message_by_blob(wrong, b.delivered.raw.blob_id)
            .await
            .unwrap_err(),
    );
    let hour = Duration::from_secs(3600);
    none(
        s.create_session(wrong, &[2; 32], "did:kith:x", hour)
            .await
            .unwrap_err(),
    );
    // B's message and session are not found from A, by any name.
    let found = s.message_by_blob(a.scope, b.delivered.raw.blob_id).await;
    assert!(found.unwrap().is_none());
    // `two` gave both sessions one hash: each tenant finds only its own.
    let mine = s.session(a.scope.tenant, &[1; 32]).await.unwrap().unwrap();
    assert_eq!(mine.account, a.scope.account);
    // Ending or binding A's leaves B's alone.
    s.set_session_nonce(a.scope.tenant, &[1; 32], &[3; 32], hour)
        .await
        .unwrap();
    assert_eq!(
        s.take_session_nonce(b.scope.tenant, &[1; 32])
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        s.take_session_nonce(a.scope.tenant, &[1; 32])
            .await
            .unwrap(),
        Some([3; 32])
    );
    let fresh = ObjectId::random().unwrap();
    none(
        s.reserve_objects(a.scope.tenant, &[(b.scope.account, fresh)])
            .await
            .unwrap_err(),
    );
    // One bad entry refuses the whole call.
    none(
        s.reserve_objects(
            a.scope.tenant,
            &[(a.scope.account, fresh), (b.scope.account, fresh)],
        )
        .await
        .unwrap_err(),
    );
    let mine = message(a.scope.account);
    let theirs = message(b.scope.account);
    s.reserve_objects(a.scope.tenant, &[(a.scope.account, mine.raw.object_id)])
        .await
        .unwrap();
    s.reserve_objects(b.scope.tenant, &[(b.scope.account, theirs.raw.object_id)])
        .await
        .unwrap();
    let reserved = snapshot(&db).await;
    none(
        s.commit_delivery(a.scope.tenant, &[mine.clone(), theirs.clone()])
            .await
            .unwrap_err(),
    );
    // A's own message that names B's reserved object.
    let mut stolen = mine;
    let own = stolen.raw.object_id;
    stolen.raw.object_id = theirs.raw.object_id;
    for wrap in &mut stolen.wraps {
        if wrap.object_id == own {
            wrap.object_id = theirs.raw.object_id;
        }
    }
    assert!(matches!(
        s.commit_delivery(a.scope.tenant, &[stolen]).await,
        Err(Error::ObjectGone)
    ));
    // Through A's own account nothing of B's comes. (Both emails have one id.)
    let got = s.message(a.scope, b.email).await.unwrap().unwrap();
    assert_eq!(got.account, a.scope.account);
    assert_eq!(got.raw, a.delivered.raw);
    assert!(s.wraps(a.scope, &objects, None).await.unwrap().is_empty());
    assert_eq!(
        s.messages(a.scope, MessageQuery::default())
            .await
            .unwrap()
            .len(),
        1
    );
    // A tenant that does not exist.
    let nowhere = TenantId([9; 16]);
    assert!(matches!(
        s.create_account(nowhere).await,
        Err(Error::NotFound("tenant"))
    ));
    // Another tenant's address is taken, and stays theirs.
    assert!(matches!(
        s.add_address(a.scope, &b.address, true, &[1; 32]).await,
        Err(Error::AddressTaken)
    ));
    assert_eq!(snapshot(&db).await, reserved);

    // Shared mailboxes' rows: another tenant's account does not exist either, and a
    // read by tenant gives only that tenant's.
    none(s.device_scopes(wrong, "d").await.unwrap_err());
    none(s.add_device_scope(wrong, "d", 9, "{}").await.unwrap_err());
    none(s.history_grants(wrong, "d").await.unwrap_err());
    none(s.add_history_grant(wrong, "d", "{}").await.unwrap_err());
    none(
        s.add_identity_node(wrong, "ix", MailboxId(1))
            .await
            .unwrap_err(),
    );
    none(s.identity_nodes(wrong).await.unwrap_err());
    none(s.ring(wrong).await.unwrap_err());
    none(s.mark_rekey_due(wrong, "x").await.unwrap_err());
    none(s.inbound_records(wrong).await.unwrap_err());
    none(s.ring_shares(wrong).await.unwrap_err());
    none(
        s.change_sharing(wrong, &SharingChange::default())
            .await
            .unwrap_err(),
    );
    none(
        s.reject_share(wrong, 1, "did:kith:x", "d")
            .await
            .unwrap_err(),
    );
    let org = s.tenant_org(a.scope.tenant).await.unwrap().unwrap();
    assert_eq!(org.org_did, "did:kith:a");
    assert!(
        s.identity_node(a.scope.tenant, "ib")
            .await
            .unwrap()
            .is_none()
    );
    let entries = s.grant_entries(a.scope.tenant, 0).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].digest, "da");
    assert_eq!(s.rings(a.scope.tenant).await.unwrap(), [a.scope.account]);
    // Another entry under a held number is a fork; another tenant's org is not taken.
    let other = StoredEntry {
        seq: 1,
        digest: "other".into(),
        entry: "{}".into(),
    };
    assert!(matches!(
        s.add_grant_entry(a.scope.tenant, &other).await,
        Err(Error::Forked)
    ));
    let taken = OrgRow {
        tenant: a.scope.tenant,
        ..s.tenant_org(b.scope.tenant).await.unwrap().unwrap()
    };
    assert!(matches!(s.insert_org(&taken).await, Err(Error::OrgExists)));
    assert_eq!(snapshot(&db).await, reserved);

    // Files: likewise.
    none(s.file_tree(wrong).await.unwrap_err());
    none(s.folder_shares(wrong).await.unwrap_err());
    none(s.file_versions(wrong, &[]).await.unwrap_err());
    none(s.file_wraps(wrong, &[]).await.unwrap_err());
    none(
        s.file_part(wrong, ObjectId([0x0b; 16]), 0)
            .await
            .unwrap_err(),
    );
    none(s.part_written(wrong, b.pending).await.unwrap_err());
    none(s.drop_part(wrong, b.pending).await.unwrap_err());
    none(
        s.commit_files(wrong, &FileCommit::default())
            .await
            .unwrap_err(),
    );
    assert!(
        s.folder_share(a.scope.tenant, b.scope.account)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(snapshot(&db).await, reserved);

    // Forgetting names the tenant too.
    let claimed = s.claim_abandoned_objects(Duration::ZERO, 10).await.unwrap();
    assert!(claimed.contains(&(b.scope.tenant, b.pending)));
    let marked = snapshot(&db).await;
    s.forget_object(a.scope.tenant, b.pending).await.unwrap();
    assert_eq!(snapshot(&db).await, marked);
    s.forget_object(b.scope.tenant, b.pending).await.unwrap();
    assert_eq!(snapshot(&db).await.len(), marked.len() - 1);
    s.close().await;
    db.drop().await;
}

#[tokio::test]
async fn the_definer_functions_give_only_what_they_are_for() {
    let Some(db) = Scratch::migrated("rls").await else {
        return;
    };
    let (store, a, b) = two(&db).await;
    let mut su = connect(&db.url).await;
    // These, with these results, and no others.
    let functions: Vec<(String, String, Vec<String>, bool)> = sqlx::query_as(
        "SELECT p.proname::text, pg_get_function_result(p.oid), p.proconfig, \
           has_function_privilege('public', p.oid, 'EXECUTE') \
         FROM pg_proc p WHERE p.pronamespace = 'public'::regnamespace AND p.prosecdef \
         ORDER BY 1",
    )
    .fetch_all(&mut su)
    .await
    .unwrap();
    let results: Vec<(&str, &str)> = functions
        .iter()
        .map(|f| (f.0.as_str(), f.1.as_str()))
        .collect();
    assert_eq!(
        results,
        [
            ("openworkplace_account_tenant", "uuid"),
            (
                "openworkplace_claim_abandoned_objects",
                "TABLE(tenant uuid, object bytea)"
            ),
            (
                "openworkplace_dkim_keys",
                "TABLE(slot text, public_key bytea, private bytea)"
            ),
            ("openworkplace_hosts_domain", "boolean"),
            (
                "openworkplace_identity_accounts",
                "TABLE(tenant uuid, account uuid, binding bytea)"
            ),
            (
                "openworkplace_orgs",
                "TABLE(tenant uuid, org_did text, custody text, recovery text, binding bytea)"
            ),
            ("openworkplace_outbound_work", "TABLE(tenant uuid)"),
            (
                "openworkplace_route",
                "TABLE(tenant uuid, account uuid, mailbox_id integer, also_inbox boolean, \
                 binding bytea)"
            ),
        ]
    );
    for (name, _, config, public) in &functions {
        assert_eq!(config, &["search_path=pg_catalog, pg_temp"], "{name}");
        assert!(!public, "{name} is open to every role");
    }
    let calls = [
        "SELECT openworkplace_account_tenant(gen_random_uuid())",
        "SELECT * FROM openworkplace_route('bob@a.example')",
        "SELECT openworkplace_hosts_domain('a.example')",
        "SELECT * FROM openworkplace_claim_abandoned_objects(0, 10)",
        "SELECT * FROM openworkplace_identity_accounts('did:kith:x')",
        "SELECT * FROM openworkplace_outbound_work(10)",
        "SELECT * FROM openworkplace_dkim_keys('a.example')",
        "SELECT * FROM openworkplace_orgs()",
    ];
    // A role that was given nothing cannot call them.
    role(&db.admin, "openworkplace_test_stranger", "").await;
    let mut stranger = connect(&db.url_of("openworkplace_test_stranger")).await;
    for call in calls {
        assert_eq!(refusal(run(&mut stranger, call).await).0, "42501", "{call}");
    }

    let mut c = connect(&db.app_url).await;
    // A temporary table of the caller's does not stand in for a real one.
    run(
        &mut c,
        "CREATE TEMP TABLE address (address text, domain text); \
         INSERT INTO address VALUES ('x@evil.example', 'evil.example')",
    )
    .await
    .unwrap();
    assert!(
        !store.hosts_domain("evil.example").await.unwrap(),
        "temp table"
    );
    let shadowed: bool = sqlx::query_scalar("SELECT openworkplace_hosts_domain('evil.example')")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert!(!shadowed);
    // Exact matches only: no pattern, no list, no null that means all.
    for wanted in ["'%'", "'%@a.example'", "'bob@%'", "''", "NULL"] {
        let routes = format!("openworkplace_route({wanted})");
        assert_eq!(count(&mut c, &routes).await, 0, "{wanted}");
    }
    for wanted in ["'%'", "'%.example'", "''"] {
        let found: bool = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT openworkplace_hosts_domain({wanted})"
        )))
        .fetch_one(&mut c)
        .await
        .unwrap();
        assert!(!found, "{wanted}");
    }
    let route = store.resolve_address(&b.address).await.unwrap().unwrap();
    assert_eq!(
        (route.tenant, route.account),
        (b.scope.tenant, b.scope.account)
    );
    assert_eq!(store.account_scope(b.scope.account).await.unwrap(), b.scope);
    assert!(matches!(
        store.account_scope(AccountId([0; 16])).await,
        Err(Error::NotFound("account"))
    ));
    // Both accounts are bound to one identity; nothing but the exact name finds it.
    for wanted in ["'%'", "'did:kith:%'", "''", "NULL"] {
        let accounts = format!("openworkplace_identity_accounts({wanted})");
        assert_eq!(count(&mut c, &accounts).await, 0, "{wanted}");
    }
    let accounts: Vec<AccountScope> = store
        .identity_accounts("did:kith:x")
        .await
        .unwrap()
        .into_iter()
        .map(|a| a.scope)
        .collect();
    assert_eq!(accounts, [a.scope, b.scope]);
    // DKIM keys: of exactly the domain named.
    for wanted in ["'%'", "'%.example'", "''", "NULL"] {
        let keys = format!("openworkplace_dkim_keys({wanted})");
        assert_eq!(count(&mut c, &keys).await, 0, "{wanted}");
    }
    let keys = store.dkim_keys("b.example").await.unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].public_key, b"pb");
    // The queue: the tenants with something due, and nothing else of theirs.
    assert!(store.outbound_work(10).await.unwrap().is_empty());
    execute(
        &db.url,
        &format!(
            "UPDATE delivery SET next_attempt = now() WHERE tenant_no = {}",
            b.no
        ),
    )
    .await
    .unwrap();
    assert_eq!(store.outbound_work(10).await.unwrap(), [b.scope.tenant]);
    assert!(store.outbound_work(0).await.unwrap().is_empty());
    // The sweep: only abandoned objects, of any tenant, and only their names.
    for nothing in ["0, 0", "0, -5", "NULL, 10", "0, NULL", "3600, 10"] {
        let claim = format!("openworkplace_claim_abandoned_objects({nothing})");
        assert_eq!(count(&mut c, &claim).await, 0, "{nothing}");
    }
    let before = snapshot(&db).await;
    let mut claimed = store
        .claim_abandoned_objects(Duration::ZERO, 10)
        .await
        .unwrap();
    claimed.sort();
    let mut expected = vec![(a.scope.tenant, a.pending), (b.scope.tenant, b.pending)];
    expected.sort();
    assert_eq!(claimed, expected);
    let after = snapshot(&db).await;
    let changed: Vec<&String> = after.iter().filter(|r| !before.contains(r)).collect();
    assert_eq!(changed.len(), 2);
    assert!(
        changed
            .iter()
            .all(|r| r.starts_with("object ") && r.contains("\"deleting\""))
    );
    // Calling them leaves the caller seeing no more than before.
    for call in calls {
        run(&mut c, call).await.unwrap();
    }
    for table in TABLES {
        if table != "address" {
            assert_eq!(count(&mut c, table).await, 0, "{table}");
        }
    }
    assert_eq!(count(&mut c, "public.address").await, 0);
    store.close().await;
    db.drop().await;
}

/// What the isolation check says about a connection.
async fn problems(url: &str) -> String {
    let store = PgStore::connect(url, 1).await.unwrap();
    let said = match store.verify_isolation().await {
        Ok(()) => String::new(),
        Err(e) => {
            assert_eq!(e.code(), "unsafe_database", "{e}");
            e.to_string()
        }
    };
    store.close().await;
    said
}

#[tokio::test]
async fn a_role_that_could_bypass_row_level_security_is_refused() {
    let Some(db) = Scratch::migrated("rls").await else {
        return;
    };
    assert_eq!(problems(&db.app_url).await, "");
    assert!(problems(&db.url).await.contains("superuser"));
    assert!(problems(&db.owner_url).await.contains("owns"));
    for (name, attributes, said) in [
        ("openworkplace_test_bypass", "BYPASSRLS", "BYPASSRLS"),
        ("openworkplace_test_creator", "CREATEROLE", "CREATEROLE"),
        (
            "openworkplace_test_member",
            "IN ROLE openworkplace_test_owner",
            "owns",
        ),
        (
            "openworkplace_test_viabypass",
            "IN ROLE openworkplace_test_bypass",
            "BYPASSRLS",
        ),
    ] {
        role(&db.admin, name, attributes).await;
        execute(
            &db.owner_url,
            &format!("GRANT SELECT ON ALL TABLES IN SCHEMA public TO {name}"),
        )
        .await
        .unwrap();
        let text = problems(&db.url_of(name)).await;
        assert!(text.contains(said), "{name}: {text}");
    }
    // A role nobody granted anything.
    role(&db.admin, "openworkplace_test_stranger", "").await;
    let text = problems(&db.url_of("openworkplace_test_stranger")).await;
    assert!(text.contains("openworkplace migrate"), "{text}");

    // Changes to the tables.
    for (change, undo, said) in [
        (
            "ALTER TABLE message NO FORCE ROW LEVEL SECURITY",
            "ALTER TABLE message FORCE ROW LEVEL SECURITY",
            "message",
        ),
        (
            "ALTER TABLE mailbox DISABLE ROW LEVEL SECURITY",
            "ALTER TABLE mailbox ENABLE ROW LEVEL SECURITY",
            "mailbox",
        ),
        (
            "CREATE POLICY open_house ON account USING (true)",
            "DROP POLICY open_house ON account",
            "open_house",
        ),
        (
            "GRANT TRUNCATE ON change_log TO openworkplace_test_app",
            "REVOKE TRUNCATE ON change_log FROM openworkplace_test_app",
            "TRUNCATE",
        ),
        (
            "CREATE TABLE later (tenant_no int NOT NULL)",
            "DROP TABLE later",
            "later",
        ),
    ] {
        execute(&db.owner_url, change).await.unwrap();
        let text = problems(&db.app_url).await;
        assert!(text.contains(said), "{change}: {text}");
        execute(&db.owner_url, undo).await.unwrap();
        assert_eq!(problems(&db.app_url).await, "", "{undo}");
    }
    db.drop().await;
}

#[tokio::test]
async fn migrate_refuses_a_runtime_role_that_is_the_owner() {
    let Some(db) = Scratch::empty("rls").await else {
        return;
    };
    assert!(
        problems(&db.app_url)
            .await
            .contains("openworkplace migrate")
    );
    for role in [OWNER, "postgres", "openworkplace_no_such_role"] {
        let e = migrate(&db.owner_url, role).await.unwrap_err();
        assert_eq!(e.code(), "unsafe_database", "{role}: {e}");
    }
    migrate(&db.owner_url, APP).await.unwrap();
    // The owner keeps what it had.
    execute(&db.owner_url, "DELETE FROM change_log")
        .await
        .unwrap();
    // Granting again takes away what was added by hand.
    grant_everything(&db).await;
    assert!(problems(&db.app_url).await.contains("TRUNCATE"));
    migrate(&db.owner_url, APP).await.unwrap();
    assert_eq!(problems(&db.app_url).await, "");
    db.drop().await;
}

/// Rows of two tenants, as the schema before row-level security held them.
const OLD_DATA: &str = "
INSERT INTO tenant (id) VALUES
  ('00000000-0000-0000-0000-00000000000a'), ('00000000-0000-0000-0000-00000000000b');
INSERT INTO account (tenant_no, id, modseq, next_mailbox) VALUES
  (1, '10000000-0000-0000-0000-00000000000a', 3, 3),
  (2, '10000000-0000-0000-0000-00000000000b', 3, 3);
INSERT INTO mailbox (tenant_no, account_no, id, role, name, modseq)
  SELECT tenant_no, no, 1, 'inbox', 'Inbox', 1 FROM account;
INSERT INTO mailbox (tenant_no, account_no, id, name, modseq)
  SELECT tenant_no, no, 2, 'Addresses', 1 FROM account;
INSERT INTO address (address, domain, tenant_no, account_no, mailbox_id, binding) VALUES
  ('bob@a.example', 'a.example', 1, 1, 1, decode(repeat('01', 32), 'hex')),
  ('old@b.example', 'b.example', 2, 2, 1, NULL);
INSERT INTO account_identity (tenant_no, account_no, did, key_log, binding)
  SELECT tenant_no, no, 'did:kith:x', '[]', decode(repeat('02', 32), 'hex') FROM account;
INSERT INTO receive_key (tenant_no, account_no, device, n, record)
  SELECT tenant_no, no, 'd', 1, '{}' FROM account;
INSERT INTO object (tenant_no, object_id, account_no, state, size, created_at)
  SELECT tenant_no, decode(repeat('0' || tenant_no, 16), 'hex'), no, 'live', 3, now()
  FROM account;
INSERT INTO object (tenant_no, object_id, account_no, state, created_at)
  SELECT tenant_no, decode(repeat('f' || tenant_no, 16), 'hex'), no, 'pending',
         now() - interval '2 days' FROM account;
INSERT INTO message (tenant_no, account_no, id, thread_id, received_at, size, keywords,
    delivered_to, spf, dkim, dmarc, raw_object, raw_blob, raw_sealed_size, summary_object,
    summary, doc_object, doc, modseq)
  SELECT tenant_no, account_no, 1000, 1000, 1, 3, '{}', 'bob@a.example', 'none', 'none',
    'none', object_id, decode('01551220' || repeat('ab', 32), 'hex'), 3, object_id,
    '\\x01', object_id, '\\x02', 2
  FROM object WHERE state = 'live';
INSERT INTO message_mailbox (tenant_no, account_no, mailbox_id, email_id)
  SELECT tenant_no, account_no, 1, id FROM message;
INSERT INTO object_wrap (tenant_no, account_no, object_id, key_id, email_id, wrap)
  SELECT tenant_no, account_no, raw_object, decode(repeat('03', 8), 'hex'), id,
         decode(repeat('04', 95), 'hex') FROM message;
INSERT INTO change_log (tenant_no, account_no, modseq, kind, object, op)
  SELECT tenant_no, account_no, 2, 'email', id, 'created' FROM message;
";

#[tokio::test]
async fn a_database_with_data_is_migrated_and_then_isolated() {
    let Some(db) = Scratch::empty("rls").await else {
        return;
    };
    let mut before_rls = sqlx::migrate!("./migrations");
    before_rls.migrations = before_rls
        .migrations
        .iter()
        .filter(|m| m.version < 3)
        .cloned()
        .collect::<Vec<_>>()
        .into();
    let mut owner = connect(&db.owner_url).await;
    before_rls
        .run_direct(None, &mut owner, false)
        .await
        .unwrap();
    run(&mut owner, OLD_DATA).await.unwrap();
    let before = snapshot(&db).await;
    assert!(
        problems(&db.app_url)
            .await
            .contains("openworkplace migrate")
    );

    migrate(&db.owner_url, APP).await.unwrap();
    assert_eq!(snapshot(&db).await, before, "the migration changed data");
    let s = db.store().await;
    let scope = |n: u8| {
        let id = |first: u8| {
            let mut id = [0; 16];
            (id[0], id[15]) = (first, n);
            id
        };
        AccountScope {
            tenant: TenantId(id(0)),
            account: AccountId(id(0x10)),
        }
    };
    let (a, b) = (scope(0x0a), scope(0x0b));
    for (own, other) in [(a, b), (b, a)] {
        assert_eq!(s.account_scope(own.account).await.unwrap(), own);
        assert_eq!(s.account(own).await.unwrap().modseq, 3);
        let list = s.messages(own, MessageQuery::default()).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].mailbox_ids, [MailboxId(1)]);
        let objects = [list[0].raw.object_id];
        assert_eq!(s.wraps(own, &objects, None).await.unwrap().len(), 1);
        assert!(s.wraps(other, &objects, None).await.unwrap().is_empty());
        assert_eq!(s.mailboxes(own).await.unwrap()[0].total_emails, 1);
        assert!(s.identity(own).await.unwrap().is_some());
        assert_eq!(s.receive_keys(own).await.unwrap(), ["{}"]);
        assert_eq!(s.changes(own, 0, 10).await.unwrap().len(), 1);
    }
    let old: EmailAddress = "old@b.example".parse().unwrap();
    let route = s.resolve_address(&old).await.unwrap().unwrap();
    assert_eq!((route.account, route.binding), (b.account, None));
    // Writes work on migrated rows, the sweep included.
    s.add_address(b, &old, true, &[5; 32]).await.unwrap();
    let new: EmailAddress = "new@a.example".parse().unwrap();
    s.add_address(a, &new, true, &[5; 32]).await.unwrap();
    let claimed = s
        .claim_abandoned_objects(Duration::from_secs(86_400), 10)
        .await
        .unwrap();
    assert_eq!(claimed.len(), 2);
    for (tenant, object) in claimed {
        s.forget_object(tenant, object).await.unwrap();
    }
    assert_eq!(
        count(&mut connect(&db.url).await, "object").await,
        2,
        "only the live objects stay"
    );
    s.close().await;
    db.drop().await;
}
