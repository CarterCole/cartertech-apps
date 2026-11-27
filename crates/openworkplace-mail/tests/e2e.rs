//! End to end: speak SMTP to the receiver on a loopback port, open the mail with the
//! device key, and find the canary nowhere in the database, the blob files or the log.
//! Mail is sealed only to the keys the account's verified Kith identity allows.
//! Runs only when `OPENWORKPLACE_TEST_DATABASE_URL` is set (`scripts/test-db.sh`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

mod common;

use async_trait::async_trait;
use common::{Db, Person, now};
use data_encoding::BASE64_NOPAD;
use kith_core::kel::Event;
use openworkplace_mail::{
    AuthInput, AuthReport, Authenticator, BindingKey, Directory, DmarcPolicy, LogSource,
    MailConfig, MailService, NoAuthentication, OpenError, SmtpConfig, SmtpServer, TlsCertificate,
    open_message, open_summary,
};
use openworkplace_store::{
    BlobStore, CrossTenant, DirBlobStore, MessageQuery, PgStore, Store, sweep,
};
use openworkplace_types::mail::{DkimVerdict, Verdict};
use openworkplace_types::meta::{Account, Role};
use openworkplace_types::vault::ExchangeKey;
use openworkplace_types::vault::hpke::X25519Secret;
use openworkplace_types::vault::wrap::KeyId;
use openworkplace_types::{AccountScope, MailboxId, ObjectId, TenantId};
use sqlx::{AssertSqlSafe, Connection, PgConnection, Row};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::ring};

const CANARY: &str = "zebraquartz7319canary";

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Everything every test logs, at every level.
fn log() -> &'static Log {
    static LOG: OnceLock<Log> = OnceLock::new();
    LOG.get_or_init(|| {
        let log = Log::default();
        let writer = log.clone();
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .init();
        log
    })
}

struct Stack {
    store: PgStore,
    blobs: DirBlobStore,
    root: PathBuf,
    url: String,
    db: Db,
    tenant: TenantId,
    directory: Arc<Directory>,
}

impl Stack {
    async fn new() -> Option<Stack> {
        log();
        let db = Db::new().await?;
        let root = std::env::temp_dir().join(format!("openworkplace-{}", db.name));
        let blobs = DirBlobStore::open(&root).unwrap();
        let tenant = db.store.create_tenant().await.unwrap();
        let directory = Arc::new(Directory::new(Arc::new(db.store.clone()), binding()));
        Some(Stack {
            store: db.store.clone(),
            blobs,
            root,
            url: db.url.clone(),
            db,
            tenant,
            directory,
        })
    }

    /// An account whose identity has one signing device, with a receive-key record,
    /// for each of `keys`.
    async fn account(&self, addresses: &[&str], keys: &[&ExchangeKey]) -> Account {
        self.owned(addresses, keys).await.0
    }

    async fn owned(&self, addresses: &[&str], keys: &[&ExchangeKey]) -> (Account, Person) {
        let a = self.store.create_account(self.tenant).await.unwrap();
        for address in addresses {
            self.directory
                .add_address(a.scope(), &address.parse().unwrap(), true)
                .await
                .unwrap();
        }
        let mut person = Person::new();
        if keys.is_empty() {
            return (a, person);
        }
        let devices: Vec<_> = (0..keys.len())
            .map(|i| person.device(&format!("device-{i}"), None))
            .collect();
        let did = person.did();
        self.directory
            .bind(a.scope(), &did, Some(person.log.clone()))
            .await
            .unwrap();
        let records: Vec<_> = devices
            .iter()
            .zip(keys)
            .map(|(d, key)| d.record(&did, None, key, now() - 10, now() + 3600))
            .collect();
        self.directory.register(a.scope(), &records).await.unwrap();
        (a, person)
    }

    /// A receiver on a loopback port.
    async fn serve(&self, auth: Arc<dyn Authenticator>) -> Client {
        self.serve_with(auth, Arc::new(self.blobs.clone())).await
    }

    async fn serve_with(&self, auth: Arc<dyn Authenticator>, blobs: Arc<dyn BlobStore>) -> Client {
        self.start(blobs, self.directory.clone(), auth).await
    }

    async fn start(
        &self,
        blobs: Arc<dyn BlobStore>,
        directory: Arc<Directory>,
        auth: Arc<dyn Authenticator>,
    ) -> Client {
        let config = SmtpConfig::new("mx.example.net");
        self.listen(blobs, directory, auth, config).await
    }

    async fn listen(
        &self,
        blobs: Arc<dyn BlobStore>,
        directory: Arc<Directory>,
        auth: Arc<dyn Authenticator>,
        config: SmtpConfig,
    ) -> Client {
        let service = MailService::new(
            Arc::new(self.store.clone()),
            blobs,
            directory,
            auth,
            MailConfig::new("mx.example.net"),
        );
        let server = SmtpServer::new(Arc::new(service), config);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            server
                .serve(listener, std::future::pending())
                .await
                .unwrap();
        });
        let mut client = Client {
            stream: BufReader::new(TcpStream::connect(address).await.unwrap()),
        };
        assert_eq!(client.reply().await.0, 220);
        client
    }

    async fn count(&self, table: &str) -> i64 {
        let mut c = PgConnection::connect(&self.url).await.unwrap();
        sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(&mut c)
            .await
            .unwrap()
    }

    /// Every value of every column of every table, as bytes.
    async fn dump(&self) -> Vec<u8> {
        let mut c = PgConnection::connect(&self.url).await.unwrap();
        let columns = sqlx::query(
            "SELECT table_name::text, column_name::text, data_type::text \
             FROM information_schema.columns WHERE table_schema = 'public'",
        )
        .fetch_all(&mut c)
        .await
        .unwrap();
        assert!(columns.len() > 30);
        let mut out = Vec::new();
        for column in columns {
            let table: String = column.get(0);
            let name: String = column.get(1);
            let kind: String = column.get(2);
            let cast = if kind == "bytea" { "" } else { "::text" };
            let rows = sqlx::query(AssertSqlSafe(format!(
                "SELECT \"{name}\"{cast} FROM \"{table}\""
            )))
            .fetch_all(&mut c)
            .await
            .unwrap();
            for row in rows {
                let value: Option<Vec<u8>> = if kind == "bytea" {
                    row.get(0)
                } else {
                    row.get::<Option<String>, _>(0).map(String::into_bytes)
                };
                out.extend(value.unwrap_or_default());
                out.push(b'\n');
            }
        }
        out
    }

    fn files(&self) -> Vec<Vec<u8>> {
        fn walk(dir: &Path, out: &mut Vec<Vec<u8>>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    out.push(path.to_string_lossy().into_owned().into_bytes());
                    out.push(std::fs::read(path).unwrap());
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }

    async fn drop(self) {
        self.db.drop().await;
        std::fs::remove_dir_all(self.root).unwrap();
    }
}

fn binding() -> BindingKey {
    BindingKey::from_bytes([9; 32])
}

struct Client<S = TcpStream> {
    stream: BufReader<S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Client<S> {
    async fn reply(&mut self) -> (u16, String) {
        let mut all = String::new();
        loop {
            let mut line = String::new();
            let n = tokio::time::timeout(Duration::from_secs(30), self.stream.read_line(&mut line))
                .await
                .unwrap()
                .unwrap();
            assert!(n > 0, "connection closed after {all:?}");
            all += &line;
            if line.as_bytes().get(3) == Some(&b' ') {
                return (line[..3].parse().unwrap(), all);
            }
        }
    }

    async fn send(&mut self, data: &[u8]) -> (u16, String) {
        self.stream.get_mut().write_all(data).await.unwrap();
        self.reply().await
    }

    async fn command(&mut self, line: &str) -> u16 {
        self.send(format!("{line}\r\n").as_bytes()).await.0
    }

    /// One transaction; the reply to the end of data.
    async fn mail(&mut self, from: &str, to: &[&str], message: &str) -> (u16, String) {
        assert_eq!(self.command(&format!("MAIL FROM:<{from}>")).await, 250);
        for to in to {
            assert_eq!(self.command(&format!("RCPT TO:<{to}>")).await, 250);
        }
        assert_eq!(self.command("DATA").await, 354);
        let stuffed: String = message
            .split_inclusive("\r\n")
            .map(|l| {
                if l.starts_with('.') {
                    format!(".{l}")
                } else {
                    l.to_owned()
                }
            })
            .collect();
        self.send(format!("{stuffed}.\r\n").as_bytes()).await
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

fn assert_no_canary(what: &str, bytes: &[u8]) {
    let hex: String = CANARY.bytes().map(|b| format!("{b:02x}")).collect();
    // The canary in base64 at each of the three alignments, without the ends that
    // depend on its neighbours.
    let encoded = (0..3).map(|shift| {
        let shifted = [&b"xx"[..shift], CANARY.as_bytes()].concat();
        let text = BASE64_NOPAD.encode(&shifted);
        text[4..text.len() - 4].to_owned()
    });
    for needle in [CANARY.to_owned(), hex].into_iter().chain(encoded) {
        assert!(!contains(bytes, needle.as_bytes()), "{needle} in {what}");
    }
}

fn canary_message() -> String {
    let c = CANARY;
    format!(
        "Authentication-Results: mx.example.net; spf=pass smtp.mailfrom=forged.example\r\n\
         DKIM-Signature: v=1; d={c}.example; b=abc\r\n\
         From: \"Ann {c}\" <ann.{c}@{c}.example>\r\n\
         To: \"Bob {c}\" <bob@example.com>\r\n\
         Subject: The secret is {c}\r\n\
         Date: Thu, 26 Nov 2026 10:00:00 +0100\r\n\
         Message-ID: <{c}@{c}.example>\r\n\
         List-Id: <{c}.lists.example>\r\n\
         X-Note: {c}\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"b1\"\r\n\
         \r\n\
         --b1\r\n\
         Content-Type: text/html; charset=utf-8\r\n\
         \r\n\
         <p>{c}</p><img src=\"https://tracker.{c}.example/p.gif\">\r\n\
         .a line that starts with a dot\r\n\
         --b1\r\n\
         Content-Type: text/plain; name=\"{c}.txt\"\r\n\
         Content-Disposition: attachment; filename=\"{c}.txt\"\r\n\
         Content-Transfer-Encoding: base64\r\n\
         \r\n\
         emVicmFxdWFydHo3MzE5Y2FuYXJ5\r\n\
         --b1--\r\n"
    )
}

struct Fixed(AuthReport);

#[async_trait]
impl Authenticator for Fixed {
    async fn authenticate(&self, _: AuthInput<'_>) -> AuthReport {
        self.0.clone()
    }
}

#[tokio::test]
async fn mail_is_stored_sealed_and_opens_with_the_device_key() {
    let Some(s) = Stack::new().await else { return };
    let (phone, kit, stranger) = (
        ExchangeKey::generate(),
        ExchangeKey::generate(),
        ExchangeKey::generate(),
    );
    let account = s.account(&["bob@example.com"], &[&phone, &kit]).await;
    let auth = Fixed(AuthReport {
        spf: Verdict::Pass,
        dkim: vec![DkimVerdict {
            d: format!("{CANARY}.example"),
            s: Some("s1".into()),
            result: Verdict::Pass,
        }],
        dmarc: Verdict::Pass,
        policy: Some(DmarcPolicy::Reject),
    });
    let mut client = s.serve(Arc::new(auth)).await;
    assert_eq!(client.command(&format!("EHLO {CANARY}.example")).await, 250);
    let sender = format!("bounce.{CANARY}@{CANARY}.example");
    let message = canary_message();
    let (code, text) = client.mail(&sender, &["Bob@Example.com"], &message).await;
    assert_eq!(code, 250, "{text}");
    let queue_id = text.trim().rsplit(' ').next().unwrap().to_owned();

    // Stored and listed.
    let listed = s
        .store
        .messages(account.scope(), MessageQuery::default())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    let record = &listed[0];
    assert_eq!(record.delivered_to, "bob@example.com");
    assert_eq!(record.auth.dmarc, Verdict::Pass);
    let boxes = s.store.mailboxes(account.scope()).await.unwrap();
    let id_of = |want: &dyn Fn(&openworkplace_types::meta::Mailbox) -> bool| {
        boxes.iter().find(|m| want(m)).unwrap().id
    };
    let mut expected: Vec<MailboxId> = vec![
        id_of(&|m| m.role == Some(Role::Inbox)),
        id_of(&|m| m.delivery_address.as_deref() == Some("bob@example.com")),
    ];
    expected.sort_unstable();
    assert_eq!(record.mailbox_ids, expected);

    // The list row opens from the record and this device's wraps alone.
    let wraps = s
        .store
        .wraps(
            account.scope(),
            &[record.summary.object_id],
            Some(KeyId::of(&phone.public())),
        )
        .await
        .unwrap();
    let summary = open_summary(record, &wraps, &phone).unwrap();
    assert_eq!(
        summary.subject.as_deref(),
        Some(format!("The secret is {CANARY}").as_str())
    );

    // Both keys open everything; another key opens nothing.
    for key in [&phone, &kit] {
        let m = open_message(&s.store, &s.blobs, account.scope(), record.id, key)
            .await
            .unwrap();
        assert_eq!(m.raw.len() as u64, m.record.size);
        let raw = std::str::from_utf8(&m.raw).unwrap();
        // The trace fields, then the message byte for byte without the forged result.
        assert!(raw.starts_with(&format!("Return-Path: <{sender}>\r\n")));
        assert!(raw.contains("Delivered-To: bob@example.com\r\n"));
        assert!(raw.contains(&format!(
            "with ESMTP id {queue_id}\r\n\tfor <bob@example.com>;"
        )));
        assert!(raw.contains("spf=pass"));
        assert!(!raw.contains("forged.example"));
        let original = message.split_once("\r\n").unwrap().1;
        assert!(raw.ends_with(original));

        assert_eq!(
            m.summary.from[0].1,
            format!("ann.{CANARY}@{CANARY}.example")
        );
        assert_eq!(m.summary.attachments[0].0, format!("{CANARY}.txt"));
        assert_eq!(m.summary.sent_at, Some((1_795_683_600, 60)));
        assert_eq!(m.document.headers_omitted, ["dkim-signature"]);
        let arrival = m.document.arrival.as_ref().unwrap();
        assert_eq!(arrival.mail_from.as_deref(), Some(sender.as_str()));
        assert_eq!(arrival.rcpt[0].to, "bob@example.com");
        let parts = m.document.root.sub_parts.as_ref().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1].encoding, Some(2));
        assert_eq!(parts[1].size, Some(CANARY.len() as u64));
        let body = &m.raw[parts[1].body_start as usize..parts[1].body_end as usize];
        assert_eq!(body, b"emVicmFxdWFydHo3MzE5Y2FuYXJ5");
    }
    let refused = open_message(&s.store, &s.blobs, account.scope(), record.id, &stranger).await;
    assert!(matches!(
        refused,
        Err(OpenError::Sealed(openworkplace_types::Error::NoWrap))
    ));

    // Nothing readable at rest or in the log.
    let dump = s.dump().await;
    assert!(
        contains(&dump, b"bob@example.com"),
        "the dump reads the rows"
    );
    assert_no_canary("the database", &dump);
    let files = s.files();
    assert_eq!(files.len(), 2, "one raw object");
    for file in files {
        assert_no_canary("the blob store", &file);
    }
    let logged = log().0.lock().unwrap().clone();
    assert!(
        contains(&logged, queue_id.as_bytes()),
        "the log is captured"
    );
    assert_no_canary("the log", &logged);
    assert!(!contains(&logged, b"bob@example.com"));
    s.drop().await;
}

#[tokio::test]
async fn refusals_store_nothing() {
    let Some(s) = Stack::new().await else { return };
    let key = ExchangeKey::generate();
    s.account(&["bob@example.com"], &[&key]).await;
    s.account(&["new@example.com"], &[]).await;
    let mut client = s.serve(Arc::new(NoAuthentication)).await;
    assert_eq!(client.command("EHLO client.example").await, 250);
    assert_eq!(client.command("MAIL FROM:<a@sender.example>").await, 250);
    // No recipient key: try again later.
    assert_eq!(client.command("RCPT TO:<new@example.com>").await, 451);
    assert_eq!(client.command("RCPT TO:<new+x@example.com>").await, 451);
    assert_eq!(client.command("RCPT TO:<nobody@example.com>").await, 550);
    assert_eq!(client.command("RCPT TO:<a@elsewhere.example>").await, 550);
    assert_eq!(client.command("DATA").await, 503);
    assert_eq!(client.command("RSET").await, 250);

    for (message, code) in [
        ("Subject: no author\r\n\r\nx\r\n", 554),
        ("From: a@x.example\r\nFrom: b@x.example\r\n\r\nx\r\n", 554),
        ("From: nobody\r\n\r\nx\r\n", 554),
    ] {
        let got = client
            .mail("a@sender.example", &["bob@example.com"], message)
            .await;
        assert_eq!(got.0, code, "{message:?}: {}", got.1);
    }
    // A smuggled second transaction: one refusal, and the connection is gone.
    assert_eq!(client.command("MAIL FROM:<a@sender.example>").await, 250);
    assert_eq!(client.command("RCPT TO:<bob@example.com>").await, 250);
    assert_eq!(client.command("DATA").await, 354);
    let smuggle = b"From: a@sender.example\r\n\r\nx\n.\r\nMAIL FROM:<e@sender.example>\r\n\
                    RCPT TO:<bob@example.com>\r\nDATA\r\n.\r\n";
    assert_eq!(client.send(smuggle).await.0, 554);

    assert_eq!(s.count("message").await, 0);
    assert_eq!(s.count("object").await, 0);
    s.drop().await;
}

#[tokio::test]
async fn several_accounts_plus_addresses_and_large_messages() {
    let Some(s) = Stack::new().await else { return };
    let (bob_key, amy_key) = (ExchangeKey::generate(), ExchangeKey::generate());
    let bob = s
        .account(&["bob@example.com", "sales@example.com"], &[&bob_key])
        .await;
    let amy = s.account(&["amy@example.com"], &[&amy_key]).await;
    let mut client = s.serve(Arc::new(NoAuthentication)).await;
    assert_eq!(client.command("HELO client.example").await, 250);
    // Over 1 MiB, so the blob id is a tree.
    let message = format!(
        "From: a@sender.example\r\n\r\n{}",
        "0123456789012345678901234567890123456789\r\n".repeat(40_000)
    );
    let to = [
        "bob+news@example.com",
        "sales@example.com",
        "amy@example.com",
    ];
    assert_eq!(client.mail("", &to, &message).await.0, 250);

    for (account, key, address, boxes) in [
        (&bob, &bob_key, "bob+news@example.com", 3),
        (&amy, &amy_key, "amy@example.com", 2),
    ] {
        let listed = s
            .store
            .messages(account.scope(), MessageQuery::default())
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].delivered_to, address);
        assert_eq!(listed[0].mailbox_ids.len(), boxes);
        assert!(listed[0].raw.blob_id.to_string().starts_with("bafybei"));
        let m = open_message(&s.store, &s.blobs, account.scope(), listed[0].id, key)
            .await
            .unwrap();
        let raw = std::str::from_utf8(&m.raw).unwrap();
        assert!(raw.ends_with(&message));
        // With several recipients no copy names them all.
        assert!(!raw.contains("\tfor <"));
        let arrival = m.document.arrival.unwrap();
        assert_eq!(arrival.mail_from.as_deref(), Some(""));
        if account.id == bob.id {
            assert_eq!(arrival.rcpt.len(), 2);
            assert_eq!(arrival.rcpt[0].detail.as_deref(), Some("news"));
            assert!(!raw.contains("amy@example.com"));
        }
    }
    // One account's key does not open the other's mail.
    let amys = s
        .store
        .messages(amy.scope(), MessageQuery::default())
        .await
        .unwrap();
    assert!(
        open_message(&s.store, &s.blobs, amy.scope(), amys[0].id, &bob_key)
            .await
            .is_err()
    );
    s.drop().await;
}

#[tokio::test]
async fn dmarc_files_junk_or_refuses() {
    let Some(s) = Stack::new().await else { return };
    let key = ExchangeKey::generate();
    let account = s.account(&["bob@example.com"], &[&key]).await;
    let failing = |policy| {
        Arc::new(Fixed(AuthReport {
            dmarc: Verdict::Fail,
            policy: Some(policy),
            ..Default::default()
        }))
    };
    let message = "From: a@sender.example\r\n\r\nx\r\n";
    for (auth, from, code) in [
        (failing(DmarcPolicy::Reject), message, 550),
        // Our own domain, whatever it publishes.
        (
            failing(DmarcPolicy::None),
            "From: ceo@example.com\r\n\r\nx\r\n",
            550,
        ),
        (failing(DmarcPolicy::Quarantine), message, 250),
    ] {
        let mut client = s.serve(auth).await;
        assert_eq!(client.command("EHLO client.example").await, 250);
        let got = client
            .mail("a@sender.example", &["bob@example.com"], from)
            .await;
        assert_eq!(got.0, code, "{}", got.1);
    }
    let listed = s
        .store
        .messages(account.scope(), MessageQuery::default())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].keywords, ["$junk"]);
    let boxes = s.store.mailboxes(account.scope()).await.unwrap();
    let junk = boxes.iter().find(|m| m.role == Some(Role::Junk)).unwrap();
    assert_eq!(listed[0].mailbox_ids, [junk.id]);
    s.drop().await;
}

/// Writes the object, then reports failure, as a crash between the write and the commit
/// would leave things.
struct Failing(DirBlobStore);

#[async_trait]
impl BlobStore for Failing {
    async fn put(
        &self,
        tenant: TenantId,
        object: ObjectId,
        bytes: Vec<u8>,
    ) -> openworkplace_store::Result<()> {
        self.0.put(tenant, object, bytes).await?;
        Err(openworkplace_store::Error::Blob(io::Error::other("disk")))
    }
    async fn get(&self, t: TenantId, o: ObjectId) -> openworkplace_store::Result<Vec<u8>> {
        self.0.get(t, o).await
    }
    async fn delete(&self, t: TenantId, o: ObjectId) -> openworkplace_store::Result<()> {
        self.0.delete(t, o).await
    }
}

#[tokio::test]
async fn a_storage_failure_answers_451_and_leaves_only_what_the_sweeper_removes() {
    let Some(s) = Stack::new().await else { return };
    let key = ExchangeKey::generate();
    s.account(&["bob@example.com"], &[&key]).await;
    let blobs = Arc::new(Failing(s.blobs.clone()));
    let mut client = s.serve_with(Arc::new(NoAuthentication), blobs).await;
    assert_eq!(client.command("EHLO client.example").await, 250);
    let got = client
        .mail(
            "a@sender.example",
            &["bob@example.com"],
            "From: a@sender.example\r\n\r\nx\r\n",
        )
        .await;
    assert_eq!(got.0, 451, "{}", got.1);
    assert_eq!(s.count("message").await, 0);
    assert_eq!(s.count("object").await, 1);
    assert_eq!(s.files().len(), 2);
    assert_eq!(sweep(&s.store, &s.blobs, Duration::ZERO).await.unwrap(), 1);
    assert_eq!(s.count("object").await, 0);
    assert!(s.files().is_empty());
    s.drop().await;
}

/// The key ids anything is wrapped to.
async fn wrapped_to(s: &Stack, account: AccountScope) -> Vec<KeyId> {
    let mut out = Vec::new();
    for record in s
        .store
        .messages(account, MessageQuery::default())
        .await
        .unwrap()
    {
        let objects = [
            record.raw.object_id,
            record.summary.object_id,
            record.document.object_id,
        ];
        for wrap in s.store.wraps(account, &objects, None).await.unwrap() {
            out.push(wrap.key_id().unwrap());
        }
    }
    out
}

const PLAIN: &str = "From: a@sender.example\r\nSubject: s\r\n\r\nhi\r\n";

#[tokio::test]
async fn a_revoked_device_loses_the_wraps_it_had() {
    let Some(s) = Stack::new().await else { return };
    let (phone, laptop) = (ExchangeKey::generate(), ExchangeKey::generate());
    let (account, mut person) = s.owned(&["bob@example.com"], &[&phone, &laptop]).await;
    let (other, _) = s
        .owned(&["ann@example.com"], &[&ExchangeKey::generate()])
        .await;
    let mut client = s.serve(Arc::new(NoAuthentication)).await;
    assert_eq!(client.command("EHLO client.example").await, 250);
    let to = ["bob@example.com", "ann@example.com"];
    for recipient in to {
        let (code, text) = client.mail("a@sender.example", &[recipient], PLAIN).await;
        assert_eq!(code, 250, "{text}");
    }
    let key_of = |key: &ExchangeKey| KeyId::of(&key.public());
    let count = |wraps: &[KeyId], key| wraps.iter().filter(|w| **w == key).count();
    let before = wrapped_to(&s, account.scope()).await;
    assert_eq!(count(&before, key_of(&phone)), 3);
    assert_eq!(count(&before, key_of(&laptop)), 3);
    let others = wrapped_to(&s, other.scope()).await;
    // What a backup taken now would bring back.
    s.db.sql("CREATE TABLE saved_wrap AS SELECT * FROM object_wrap")
        .await;

    person.revoke("device-0");
    s.directory
        .update_log(account.scope(), Some(person.log.clone()))
        .await
        .unwrap();
    let after = wrapped_to(&s, account.scope()).await;
    assert_eq!(count(&after, key_of(&phone)), 0);
    assert_eq!(count(&after, key_of(&laptop)), 3);
    assert_eq!(wrapped_to(&s, other.scope()).await, others);
    // The mail is still the laptop's to read.
    let listed = s
        .store
        .messages(account.scope(), MessageQuery::default())
        .await
        .unwrap();
    open_message(&s.store, &s.blobs, account.scope(), listed[0].id, &laptop)
        .await
        .unwrap();
    // A database put back as it was loses them again when a server next looks.
    s.db.sql("INSERT INTO object_wrap SELECT * FROM saved_wrap ON CONFLICT DO NOTHING")
        .await;
    assert_eq!(
        count(&wrapped_to(&s, account.scope()).await, key_of(&phone)),
        3
    );
    let restarted = Directory::new(Arc::new(s.store.clone()), binding());
    restarted.recipients(account.scope()).await.unwrap();
    assert_eq!(
        count(&wrapped_to(&s, account.scope()).await, key_of(&phone)),
        0
    );
    s.drop().await;
}

#[tokio::test]
async fn a_revoked_device_gets_nothing_new_and_then_mail_is_deferred() {
    let Some(s) = Stack::new().await else { return };
    let (phone, laptop) = (ExchangeKey::generate(), ExchangeKey::generate());
    let (account, mut person) = s.owned(&["bob@example.com"], &[&phone, &laptop]).await;
    let mut client = s.serve(Arc::new(NoAuthentication)).await;
    assert_eq!(client.command("EHLO client.example").await, 250);
    let from = "ann@sender.example";

    person.revoke("device-0");
    s.directory
        .update_log(account.scope(), Some(person.log.clone()))
        .await
        .unwrap();
    assert_eq!(client.mail(from, &["bob@example.com"], PLAIN).await.0, 250);
    let ids = wrapped_to(&s, account.scope()).await;
    assert_eq!(ids, [KeyId::of(&laptop.public()); 3]);

    // Revoked between RCPT and the end of data.
    assert_eq!(client.command(&format!("MAIL FROM:<{from}>")).await, 250);
    assert_eq!(client.command("RCPT TO:<bob@example.com>").await, 250);
    person.revoke("device-1");
    s.directory
        .update_log(account.scope(), Some(person.log.clone()))
        .await
        .unwrap();
    assert_eq!(client.command("DATA").await, 354);
    let got = client.send(format!("{PLAIN}.\r\n").as_bytes()).await;
    assert_eq!(got.0, 451, "{}", got.1);
    assert_eq!(client.command(&format!("MAIL FROM:<{from}>")).await, 250);
    assert_eq!(client.command("RCPT TO:<bob@example.com>").await, 451);
    assert_eq!(s.count("message").await, 1);
    assert_eq!(s.count("object").await, 1);
    s.drop().await;
}

#[tokio::test]
async fn tampering_with_the_database_never_seals_mail_to_an_attacker() {
    let Some(s) = Stack::new().await else { return };
    let key = || ExchangeKey::generate();
    s.account(&["bob@example.com"], &[&key()]).await;
    let carol = s.account(&["carol@example.com"], &[&key()]).await;
    let evil = s.account(&["evil@example.com"], &[&key()]).await;
    let mut client = s.serve(Arc::new(NoAuthentication)).await;
    assert_eq!(client.command("EHLO client.example").await, 250);
    assert_eq!(client.command("MAIL FROM:<ann@sender.example>").await, 250);

    // Bob's address repointed at the attacker's own, properly bound, account: first
    // alone, then with the attacker's address binding too.
    for binding in ["a.binding", "e.binding"] {
        let changed =
            s.db.sql(&format!(
                "UPDATE address a SET account_no = e.account_no, mailbox_id = e.mailbox_id, \
                 binding = {binding} FROM address e \
                 WHERE a.address = 'bob@example.com' AND e.address = 'evil@example.com'"
            ))
            .await;
        assert_eq!(changed, 1);
        for to in ["bob@example.com", "bob+x@example.com"] {
            assert_eq!(client.command(&format!("RCPT TO:<{to}>")).await, 451);
        }
    }
    // Carol's receive-key record replaced with the attacker's.
    let account_no =
        |address: &str| format!("(SELECT account_no FROM address WHERE address = '{address}')");
    let changed =
        s.db.sql(&format!(
            "UPDATE receive_key SET record = (SELECT record FROM receive_key \
             WHERE account_no = {}) WHERE account_no = {}",
            account_no("evil@example.com"),
            account_no("carol@example.com"),
        ))
        .await;
    assert_eq!(changed, 1);
    assert_eq!(client.command("RCPT TO:<carol@example.com>").await, 451);
    assert_eq!(s.count("message").await, 0);
    for account in [carol.scope(), evil.scope()] {
        assert!(wrapped_to(&s, account).await.is_empty());
    }
    s.drop().await;
}

struct Down;

#[async_trait]
impl LogSource for Down {
    async fn fetch(&self, _: &str) -> Result<Vec<Event>, String> {
        Err("down".into())
    }
}

#[tokio::test]
async fn a_stale_key_log_defers_mail() {
    let Some(s) = Stack::new().await else { return };
    let key = ExchangeKey::generate();
    s.account(&["bob@example.com"], &[&key]).await;
    let directory = Directory::new(Arc::new(s.store.clone()), binding())
        .with_hub(Arc::new(Down), Duration::from_secs(120));
    let mut client = s
        .start(
            Arc::new(s.blobs.clone()),
            Arc::new(directory),
            Arc::new(NoAuthentication),
        )
        .await;
    assert_eq!(client.command("EHLO client.example").await, 250);
    assert_eq!(client.command("MAIL FROM:<ann@sender.example>").await, 250);
    assert_eq!(client.command("RCPT TO:<bob@example.com>").await, 451);
    assert_eq!(s.count("message").await, 0);
    s.drop().await;
}

#[tokio::test]
async fn mail_over_starttls_records_the_tls_session() {
    let Some(s) = Stack::new().await else { return };
    let phone = ExchangeKey::generate();
    let account = s.account(&["bob@example.com"], &[&phone]).await;
    let issued = rcgen::generate_simple_self_signed(vec!["mx.example.net".to_owned()]).unwrap();
    std::fs::create_dir_all(&s.root).unwrap();
    let (cert, key) = (s.root.join("tls-cert.pem"), s.root.join("tls-key.pem"));
    std::fs::write(&cert, issued.cert.pem()).unwrap();
    std::fs::write(&key, issued.signing_key.serialize_pem()).unwrap();
    let mut config = SmtpConfig::new("mx.example.net");
    config.tls = Some(TlsCertificate::load(&cert, &key).unwrap());
    let blobs = Arc::new(s.blobs.clone());
    let auth = Arc::new(NoAuthentication);
    let mut clear = s.listen(blobs, s.directory.clone(), auth, config).await;
    assert_eq!(clear.command("EHLO client.example").await, 250);
    assert_eq!(clear.command("STARTTLS").await, 220);

    let mut roots = RootCertStore::empty();
    roots.add(issued.cert.der().clone()).unwrap();
    let tls = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let stream = TlsConnector::from(Arc::new(tls))
        .connect(
            ServerName::try_from("mx.example.net").unwrap(),
            clear.stream.into_inner(),
        )
        .await
        .unwrap();
    let mut client = Client {
        stream: BufReader::new(stream),
    };
    assert_eq!(client.command("EHLO client.example").await, 250);
    let message = "From: a@sender.example\r\n\r\nhello\r\n";
    let (code, text) = client.mail("", &["bob@example.com"], message).await;
    assert_eq!(code, 250, "{text}");

    let listed = s
        .store
        .messages(account.scope(), MessageQuery::default())
        .await
        .unwrap();
    let m = open_message(&s.store, &s.blobs, account.scope(), listed[0].id, &phone)
        .await
        .unwrap();
    let raw = std::str::from_utf8(&m.raw).unwrap();
    assert!(raw.contains("by mx.example.net with ESMTPS id "), "{raw}");
    assert!(raw.contains("\r\n\ttls TLS_"), "{raw}");
    assert!(raw.ends_with(message));
    let cipher = m.document.arrival.unwrap().client.unwrap().tls.unwrap();
    assert!(raw.contains(&cipher));
    s.drop().await;
}
