//! Submission and delivery against a real database, the ingest path and a fake SMTP
//! server on loopback. Runs only when `OPENWORKPLACE_TEST_DATABASE_URL` is set
//! (`scripts/test-db.sh`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "../../openworkplace-mail/tests/common/mod.rs"]
mod common;
mod fake;

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use common::{Db, Person, now};
use fake::{Authority, Script, Server, Tls};
use mail_auth::dkim::DomainKey as VerifyKey;
use mail_auth::dns::{DnsCache, NoCache, Parameters, ResolverCache, TxtRecord, TxtRecordParser};
use mail_auth::{AuthenticatedMessage, DkimResult, MessageAuthenticator};
use mail_parser::MessageParser;
use openworkplace_dns::{Answer, LookupError, Record, RecordData, RecordType};
use openworkplace_mail::{
    BindingKey, Directory, MailConfig, MailService, NoAuthentication, open_message,
};
use openworkplace_outbound::{
    Credentials, DirectConfig, MailResolver, Mode, Outbound, OutboundConfig, OutboundKey,
    RelayConfig, RelayTls, SubmissionStatus, SubmitError, SubmitRequest, Submitted, dkim,
    public_addresses,
};
use openworkplace_store::{
    CrossTenant, DeliveryState, DirBlobStore, MessageQuery, PgStore, RateLimit, Store, TlsState,
};
use openworkplace_types::meta::{MessageRecord, Role};
use openworkplace_types::vault::ExchangeKey;
use openworkplace_types::{AccountScope, EmailAddress, IdentityId, TenantId};
use sqlx::{AssertSqlSafe, Connection, PgConnection, Row};

const CANARY: &str = "zebraquartz7319canary";

// ------------------------------------------------------------------ the log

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

// ------------------------------------------------------------------ the stack

/// An account with an address and a device that reads it.
struct User {
    scope: AccountScope,
    address: String,
    key: ExchangeKey,
}

struct Stack {
    db: Db,
    store: PgStore,
    blobs: DirBlobStore,
    root: PathBuf,
    directory: Arc<Directory>,
    tenant: TenantId,
    ada: User,
    bob: User,
}

fn mail_service(store: &PgStore, blobs: &DirBlobStore, directory: &Arc<Directory>) -> MailService {
    MailService::new(
        Arc::new(store.clone()),
        Arc::new(blobs.clone()),
        directory.clone(),
        Arc::new(NoAuthentication),
        MailConfig::new("mx.example.net"),
    )
}

impl Stack {
    /// Ada at example.com and Bob at example.org, each with a device.
    async fn new() -> Option<Stack> {
        log();
        let db = Db::new().await?;
        let store = db.store.clone();
        let root = std::env::temp_dir().join(format!("ow-outbound-{}", db.name));
        let blobs = DirBlobStore::open(&root).unwrap();
        let directory = Arc::new(Directory::new(
            Arc::new(store.clone()),
            BindingKey::from_bytes([9; 32]),
        ));
        let tenant = store.create_tenant().await.unwrap();
        let ada = user(&store, &directory, tenant, "ada@example.com", true).await;
        let other = store.create_tenant().await.unwrap();
        let bob = user(&store, &directory, other, "bob@example.org", true).await;
        Some(Stack {
            db,
            store,
            blobs,
            root,
            directory,
            tenant,
            ada,
            bob,
        })
    }

    fn outbound_with(&self, mode: Mode, change: impl FnOnce(&mut OutboundConfig)) -> Outbound {
        let mut config = OutboundConfig::new("mx.example.net", mode);
        config.timeouts.connect = Duration::from_secs(5);
        config.timeouts.command = Duration::from_secs(5);
        config.timeouts.data_end = Duration::from_secs(5);
        change(&mut config);
        Outbound::new(
            self.store.clone(),
            Arc::new(mail_service(&self.store, &self.blobs, &self.directory)),
            OutboundKey::from_bytes([7; 32]),
            config,
        )
    }

    fn outbound(&self, mode: Mode) -> Outbound {
        self.outbound_with(mode, |_| {})
    }

    async fn keys(&self) {
        let key = OutboundKey::from_bytes([7; 32]);
        dkim::create_domain_keys(&self.store, &key, self.tenant, "example.com")
            .await
            .unwrap();
    }

    async fn identity(&self, outbound: &Outbound, user: &User) -> IdentityId {
        outbound.identities(user.scope).await.unwrap()[0].id
    }

    /// Upload `message` as `user` and submit it.
    async fn try_send(
        &self,
        outbound: &Outbound,
        message: &str,
        rcpt_to: Option<Vec<&str>>,
    ) -> Result<Submitted, SubmitError> {
        let upload = outbound
            .upload(self.ada.scope, message.as_bytes(), "message/rfc822")
            .await?;
        let request = SubmitRequest {
            identity: self.identity(outbound, &self.ada).await,
            upload,
            mail_from: None,
            rcpt_to: rcpt_to.map(|r| r.into_iter().map(str::to_owned).collect()),
            draft: None,
        };
        outbound.submit(self.ada.scope, &request).await
    }

    async fn send(&self, outbound: &Outbound, to: &[&str]) -> Submitted {
        self.try_send(outbound, &letter(&to.join(", ")), None)
            .await
            .unwrap()
    }

    async fn status(&self, outbound: &Outbound, sent: &Submitted) -> SubmissionStatus {
        outbound
            .submissions(self.ada.scope, Some(&[sent.id]))
            .await
            .unwrap()
            .remove(0)
    }

    async fn sql(&self, statement: &str) -> u64 {
        self.db.sql(statement).await
    }

    /// Bring every queued retry forward to now.
    async fn due(&self) {
        self.sql(
            "UPDATE delivery SET next_attempt = clock_timestamp() - interval '1 second' \
             WHERE state = 'queued'",
        )
        .await;
    }

    async fn messages(&self, user: &User, role: Role) -> Vec<MessageRecord> {
        let boxes = self.store.mailboxes(user.scope).await.unwrap();
        let mailbox = boxes.iter().find(|m| m.role == Some(role)).unwrap().id;
        let query = MessageQuery {
            mailbox: Some(mailbox),
            ..Default::default()
        };
        self.store.messages(user.scope, query).await.unwrap()
    }

    /// The raw message of a record, opened with the user's device key.
    async fn open(&self, user: &User, record: &MessageRecord) -> String {
        let opened = open_message(&self.store, &self.blobs, user.scope, record.id, &user.key)
            .await
            .unwrap();
        String::from_utf8(opened.raw.to_vec()).unwrap()
    }

    /// Every value of every column of every table, as bytes.
    async fn dump(&self) -> Vec<u8> {
        let mut c = PgConnection::connect(&self.db.url).await.unwrap();
        let columns = sqlx::query(
            "SELECT table_name::text, column_name::text, data_type::text \
             FROM information_schema.columns WHERE table_schema = 'public'",
        )
        .fetch_all(&mut c)
        .await
        .unwrap();
        assert!(columns.len() > 60);
        let mut out = Vec::new();
        for column in columns {
            let table: String = column.get(0);
            let name: String = column.get(1);
            let kind: String = column.get(2);
            let select = match kind.as_str() {
                "bytea" => format!("\"{name}\""),
                // Array elements as their bytes' hex or their text.
                _ => format!("\"{name}\"::text"),
            };
            let rows = sqlx::query(AssertSqlSafe(format!("SELECT {select} FROM \"{table}\"")))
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

    async fn count(&self, from: &str) -> i64 {
        let mut c = PgConnection::connect(&self.db.url).await.unwrap();
        sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {from}")))
            .fetch_one(&mut c)
            .await
            .unwrap()
    }

    fn files(&self) -> Vec<u8> {
        fn walk(dir: &Path, out: &mut Vec<u8>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                out.extend(path.to_string_lossy().bytes());
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    out.extend(std::fs::read(path).unwrap());
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }

    /// Fail if the canary is readable anywhere at rest or in the log.
    async fn no_canary(&self) {
        let hex: String = CANARY.bytes().map(|b| format!("{b:02x}")).collect();
        for (place, bytes) in [
            ("database", self.dump().await),
            ("blobs", self.files()),
            ("log", log().0.lock().unwrap().clone()),
        ] {
            let lower = bytes.to_ascii_lowercase();
            for needle in [CANARY.as_bytes(), hex.as_bytes()] {
                assert!(
                    !lower.windows(needle.len()).any(|w| w == needle),
                    "the canary is in the {place}"
                );
            }
        }
    }

    async fn drop(self) {
        self.db.drop().await;
        std::fs::remove_dir_all(self.root).unwrap();
    }
}

async fn user(
    store: &PgStore,
    directory: &Arc<Directory>,
    tenant: TenantId,
    address: &str,
    keyed: bool,
) -> User {
    let scope = store.create_account(tenant).await.unwrap().scope();
    let parsed: EmailAddress = address.parse().unwrap();
    directory.add_address(scope, &parsed, true).await.unwrap();
    let key = ExchangeKey::generate();
    if keyed {
        let mut person = Person::new();
        let device = person.device("device", None);
        let did = person.did();
        directory
            .bind(scope, &did, Some(person.log.clone()))
            .await
            .unwrap();
        let record = device.record(&did, None, &key, now() - 10, now() + 3600);
        directory.register(scope, &[record]).await.unwrap();
    }
    User {
        scope,
        address: address.to_owned(),
        key,
    }
}

/// A message from Ada with the canary in its name, subject and body.
fn letter(to: &str) -> String {
    format!(
        "From: Ada {CANARY} <ada@example.com>\r\nTo: {to}\r\nSubject: about {CANARY}\r\n\
         Content-Type: text/plain\r\n\r\nThe {CANARY} body.\r\n.a line that starts with a dot\r\n"
    )
}

// ------------------------------------------------------------------ modes

fn relay(server: &Server, ca: &Authority, tls: RelayTls, password: &str) -> Mode {
    Mode::Relay(RelayConfig {
        host: "localhost".into(),
        port: server.address.port(),
        tls,
        roots: ca.trusted(),
        auth: Some(Credentials {
            username: String::from("relayuser").into(),
            password: password.to_owned().into(),
        }),
    })
}

fn relay_script(tls: Tls) -> Script {
    Script {
        tls,
        auth: Some(("relayuser".into(), "relaypass".into())),
        ..Default::default()
    }
}

/// DNS from a table; names not in it do not exist.
#[derive(Default)]
struct Zone(HashMap<(String, &'static str), Result<Vec<RecordData>, LookupError>>);

impl Zone {
    fn mx(mut self, domain: &str, hosts: &[(u16, &str)]) -> Zone {
        let records = hosts
            .iter()
            .map(|(preference, host)| RecordData::Mx {
                preference: *preference,
                exchange: (*host).to_owned(),
            })
            .collect();
        self.0.insert((domain.to_owned(), "MX"), Ok(records));
        self
    }

    fn a(mut self, host: &str, ip: [u8; 4]) -> Zone {
        let record = RecordData::A(Ipv4Addr::from(ip));
        self.0.insert((host.to_owned(), "A"), Ok(vec![record]));
        self
    }

    fn broken(mut self, name: &str) -> Zone {
        self.0
            .insert((name.to_owned(), "MX"), Err(LookupError::ServFail));
        self
    }
}

#[async_trait]
impl MailResolver for Zone {
    async fn lookup(&self, name: &str, rtype: RecordType) -> Result<Answer, LookupError> {
        match self.0.get(&(name.to_owned(), rtype.as_str())) {
            Some(Ok(records)) => Ok(Answer::Records(
                records
                    .iter()
                    .map(|data| Record {
                        ttl: 60,
                        data: data.clone(),
                    })
                    .collect(),
            )),
            Some(Err(e)) => Err(e.clone()),
            None if self.0.keys().any(|(n, _)| n == name) => Ok(Answer::NoData),
            None => Ok(Answer::NxDomain),
        }
    }
}

const LOOPBACK: [u8; 4] = [127, 0, 0, 1];

fn remote_zone() -> Zone {
    Zone::default()
        .mx("remote.example", &[(10, "mx.remote.example")])
        .a("mx.remote.example", LOOPBACK)
}

/// Direct delivery to the fake server: the one place loopback is allowed.
fn direct(server: &Server, zone: Zone, ca: &Authority, require_tls: bool) -> Mode {
    Mode::Direct(DirectConfig {
        resolver: Arc::new(zone),
        allow: Arc::new(|ip| ip == IpAddr::V4(Ipv4Addr::LOCALHOST)),
        port: server.address.port(),
        require_tls,
        roots: ca.trusted(),
    })
}

// ------------------------------------------------------------------ DKIM verification

#[derive(Default)]
struct Txt(Mutex<HashMap<Box<str>, TxtRecord>>);

impl ResolverCache<Box<str>, TxtRecord> for Txt {
    fn get<Q>(&self, name: &Q) -> Option<TxtRecord>
    where
        Box<str>: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.lock().unwrap().get(name).cloned()
    }
    fn remove<Q>(&self, name: &Q) -> Option<TxtRecord>
    where
        Box<str>: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.lock().unwrap().remove(name)
    }
    fn insert(&self, name: Box<str>, value: TxtRecord, _: Instant) {
        self.0.lock().unwrap().insert(name, value);
    }
}

/// The only DNS the verifier gets: the records the generator would publish.
struct Published(Txt);

impl DnsCache for Published {
    type Txt = Txt;
    type Mx = NoCache;
    type Ipv4 = NoCache;
    type Ipv6 = NoCache;
    type Ptr = NoCache;
    fn txt(&self) -> Option<&Txt> {
        Some(&self.0)
    }
    fn mx(&self) -> Option<&NoCache> {
        None
    }
    fn ipv4(&self) -> Option<&NoCache> {
        None
    }
    fn ipv6(&self) -> Option<&NoCache> {
        None
    }
    fn ptr(&self) -> Option<&NoCache> {
        None
    }
}

/// `(selector, passed)` for every signature, as mail-auth judges them.
async fn verify(store: &PgStore, message: &[u8]) -> Vec<(String, bool)> {
    let published = Published(Txt::default());
    let keys = dkim::public_keys(store, "example.com").await.unwrap();
    assert_eq!(keys.len(), 2);
    for (slot, key) in keys {
        let name = format!("{}._domainkey.example.com.", slot.selector());
        let record = VerifyKey::parse(key.record_value().as_bytes()).unwrap();
        published.0.insert(
            name.into(),
            TxtRecord::DomainKey(Arc::new(record)),
            Instant::now() + Duration::from_secs(600),
        );
    }
    let resolver = MessageAuthenticator::new_system_conf().unwrap();
    let parsed = AuthenticatedMessage::parse(message).unwrap();
    resolver
        .verify_dkim(Parameters::new(&parsed).with_cache(&published))
        .await
        .iter()
        .map(|o| {
            (
                o.signature().unwrap().s.clone(),
                o.result() == &DkimResult::Pass,
            )
        })
        .collect()
}

fn states(status: &SubmissionStatus) -> Vec<(&str, DeliveryState)> {
    status
        .deliveries
        .iter()
        .map(|d| (d.record.address.as_str(), d.record.state))
        .collect()
}

/// The recipients of every `MAIL` transaction never reached.
fn no_transaction(server: &Server) {
    assert!(
        !server.commands().iter().any(|(c, _)| c.starts_with("MAIL")),
        "{:?}",
        server.commands()
    );
}

// ------------------------------------------------------------------ relay

#[tokio::test]
async fn a_relay_gets_the_message_over_verified_tls_signed_and_without_bcc() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    stack.keys().await;
    let ca = Authority::new();
    let server = Server::start(relay_script(Tls::Upgrade(ca.server(&["localhost"])))).await;
    let outbound = stack.outbound(relay(&server, &ca, RelayTls::StartTls, "relaypass"));
    let message = format!(
        "Bcc: Hidden@secret.example\r\n{}",
        letter("Bob <Bob@remote.example>, carol@other.example")
    );
    let sent = stack.try_send(&outbound, &message, None).await.unwrap();

    // Queued: held as ciphertext only.
    assert_eq!(stack.count("submission WHERE content IS NOT NULL").await, 1);
    assert_eq!(stack.count("upload").await, 0);
    stack.no_canary().await;

    assert_eq!(outbound.run_due().await.unwrap(), 1);
    let got = server.messages();
    assert_eq!(got.len(), 1, "one transaction for every domain");
    let m = &got[0];
    assert!(m.tls && m.authenticated);
    assert_eq!(m.mail_from, "ada@example.com");
    let mut to = m.recipients.clone();
    to.sort();
    // As written, whatever the queue compares.
    assert_eq!(
        to,
        [
            "Bob@remote.example",
            "Hidden@secret.example",
            "carol@other.example"
        ]
    );
    // Neither the password nor an address went out in cleartext.
    for (command, tls) in server.commands() {
        assert!(
            tls || command.starts_with("EHLO") || command == "STARTTLS",
            "{command}"
        );
    }
    let data = std::str::from_utf8(&m.data).unwrap();
    assert!(!data.contains("secret.example"));
    assert!(!data.to_ascii_lowercase().contains("\nbcc"));
    assert!(data.contains("\r\n.a line that starts with a dot\r\n"));
    assert!(data.contains("Message-ID: <") && data.contains("Date: "));

    // Both signatures verify against the published records; a change breaks them.
    assert_eq!(
        verify(&stack.store, &m.data).await,
        [
            ("openworkplace-r1".to_owned(), true),
            ("openworkplace-e1".to_owned(), true)
        ]
    );
    for signature in data.split("DKIM-Signature:").skip(1) {
        let tags: String = signature.chars().filter(|c| !c.is_whitespace()).collect();
        let tag = |name: &str| {
            tags.split(';')
                .find_map(|t| t.strip_prefix(name))
                .unwrap()
                .to_owned()
        };
        assert_eq!(tag("c="), "relaxed/relaxed");
        assert_eq!(tag("d="), "example.com");
        let signed: Vec<String> = tag("h=").split(':').map(str::to_ascii_lowercase).collect();
        let times = |name: &str| signed.iter().filter(|h| *h == name).count();
        // Once more than present, or once when absent.
        assert_eq!((times("from"), times("subject"), times("to")), (2, 2, 2));
        assert!(times("reply-to") >= 1 && times("received") == 0);
        let (t, x): (u64, u64) = (tag("t=").parse().unwrap(), tag("x=").parse().unwrap());
        assert_eq!(x - t, 7 * 86_400);
        assert!(!tags.contains(";l="));
    }
    let forged = format!("Subject: forged\r\n{data}");
    assert!(
        verify(&stack.store, forged.as_bytes())
            .await
            .iter()
            .all(|(_, passed)| !passed)
    );

    let status = stack.status(&outbound, &sent).await;
    for d in &status.deliveries {
        assert_eq!(d.record.state, DeliveryState::Relayed);
        assert_eq!(d.record.tls, Some(TlsState::Verified));
        assert_eq!(d.record.mx.as_deref(), Some("localhost"));
        assert_eq!(d.record.signed, ["openworkplace-r1", "openworkplace-e1"]);
        assert_eq!(d.reply, "250 2.0.0 queued");
    }
    // Every recipient is final: nothing of the message is left in the queue.
    assert!(!status.record.has_content && !status.record.has_headers);
    assert_eq!(
        stack
            .count("submission WHERE content IS NOT NULL OR headers IS NOT NULL")
            .await,
        0
    );
    // The Sent copy, sealed to Ada's device, still says whom she copied.
    let copies = stack.messages(&stack.ada, Role::Sent).await;
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].id, sent.email);
    assert_eq!(copies[0].keywords, ["$seen"]);
    let copy = stack.open(&stack.ada, &copies[0]).await;
    assert!(copy.contains("Bcc: Hidden@secret.example") && copy.contains(CANARY));
    assert!(stack.messages(&stack.ada, Role::Inbox).await.is_empty());
    stack.no_canary().await;
    stack.drop().await;
}

#[tokio::test]
async fn a_relay_may_use_tls_from_the_start() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    let ca = Authority::new();
    let server = Server::start(relay_script(Tls::Implicit(ca.server(&["localhost"])))).await;
    let outbound = stack.outbound(relay(&server, &ca, RelayTls::Implicit, "relaypass"));
    // Without keys for the domain, a relayed message goes unsigned.
    let sent = stack.send(&outbound, &["bob@remote.example"]).await;
    outbound.run_due().await.unwrap();
    let got = server.messages();
    assert!(got[0].tls && got[0].authenticated);
    assert!(!got[0].data.windows(4).any(|w| w == b"DKIM"));
    assert!(
        server
            .commands()
            .iter()
            .all(|(c, tls)| *tls && c != "STARTTLS")
    );
    let status = stack.status(&outbound, &sent).await;
    assert_eq!(status.deliveries[0].record.state, DeliveryState::Relayed);
    stack.drop().await;
}

#[tokio::test]
async fn a_relay_without_good_tls_or_sign_in_gets_nothing_and_nothing_bounces() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    let ca = Authority::new();
    let stranger = Authority::new();
    for (tls, password, status) in [
        (Tls::Off, "relaypass", "4.7.10"),
        (
            Tls::Upgrade(stranger.server(&["localhost"])),
            "relaypass",
            "4.7.10",
        ),
        (
            Tls::Upgrade(ca.server(&["other.example"])),
            "relaypass",
            "4.7.10",
        ),
        (Tls::Broken, "relaypass", "4.7.10"),
        (Tls::Injected, "relaypass", "4.7.0"),
        (Tls::Upgrade(ca.server(&["localhost"])), "wrong", "4.7.8"),
    ] {
        let server = Server::start(relay_script(tls)).await;
        let outbound = stack.outbound(relay(&server, &ca, RelayTls::StartTls, password));
        let sent = stack.send(&outbound, &["bob@remote.example"]).await;
        outbound.run_due().await.unwrap();
        no_transaction(&server);
        assert!(server.connections() >= 1);
        let got = stack.status(&outbound, &sent).await;
        let d = &got.deliveries[0];
        assert_eq!(d.record.state, DeliveryState::Queued, "{status}");
        assert_eq!(
            d.record.reply.as_ref().unwrap().status,
            status,
            "{}",
            d.reply
        );
        assert!(got.record.has_content && got.record.dsn_blobs.is_empty());
        // Cancelled, so that the next case's worker does not take it.
        assert!(outbound.cancel(stack.ada.scope, sent.id).await.unwrap());
    }
    assert!(stack.messages(&stack.ada, Role::Inbox).await.is_empty());
    // The server repeated the sign-in it refused; it is not in the log or the queue.
    let secret = data_encoding::BASE64.encode(b"\0relayuser\0wrong");
    assert!(!String::from_utf8_lossy(&stack.dump().await).contains(&secret));
    assert!(!String::from_utf8_lossy(&log().0.lock().unwrap()).contains(&secret));
    stack.drop().await;
}

#[tokio::test]
async fn a_temporary_failure_is_retried_on_schedule_and_then_delivered() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    let ca = Authority::new();
    let tls = Tls::Upgrade(ca.server(&["localhost"]));
    let server = Server::start(relay_script(tls)).await;
    server.set(|s| {
        s.rcpt.insert(
            "bob@remote.example".into(),
            format!("451 4.7.1 greylisted {CANARY}"),
        );
    });
    let outbound = stack.outbound(relay(&server, &ca, RelayTls::StartTls, "relaypass"));
    let sent = stack
        .send(&outbound, &["bob@remote.example", "ok@remote.example"])
        .await;
    outbound.run_due().await.unwrap();
    let status = stack.status(&outbound, &sent).await;
    assert_eq!(
        states(&status),
        [
            ("bob@remote.example", DeliveryState::Queued),
            ("ok@remote.example", DeliveryState::Relayed)
        ]
    );
    let bob = &status.deliveries[0];
    assert_eq!(bob.record.attempts, 1);
    // The sender sees what the server said; at rest it is sealed.
    assert_eq!(bob.reply, format!("451 4.7.1 greylisted {CANARY}"));
    let wait = bob.record.next_attempt.unwrap() - now() * 1000;
    assert!((90_000..=150_000).contains(&wait), "{wait}");
    assert!(status.record.has_content);
    stack.no_canary().await;
    // Not before it is due.
    assert_eq!(outbound.run_due().await.unwrap(), 0);

    server.set(|s| s.rcpt.clear());
    stack.due().await;
    assert_eq!(outbound.run_due().await.unwrap(), 1);
    let got = server.messages();
    assert_eq!(got.len(), 2);
    assert_eq!(got[1].recipients, ["bob@remote.example"]);
    let status = stack.status(&outbound, &sent).await;
    assert_eq!(status.deliveries[0].record.attempts, 2);
    assert!(
        status
            .deliveries
            .iter()
            .all(|d| d.record.state == DeliveryState::Relayed)
    );
    assert!(!status.record.has_content);
    assert!(status.record.dsn_blobs.is_empty());

    // A temporary refusal of the whole message, and of the sender.
    for change in [
        (|s: &mut Script| s.data = Some("452 4.3.1 full".into())) as fn(&mut Script),
        |s| s.mail = Some("421 4.3.2 closing".into()),
        |s| s.greeting = Some("554 5.3.2 go away".into()),
    ] {
        server.set(|s| {
            (s.data, s.mail, s.greeting) = (None, None, None);
            change(s);
        });
        let sent = stack.send(&outbound, &["bob@remote.example"]).await;
        outbound.run_due().await.unwrap();
        let status = stack.status(&outbound, &sent).await;
        assert_eq!(status.deliveries[0].record.state, DeliveryState::Queued);
        assert!(outbound.cancel(stack.ada.scope, sent.id).await.unwrap());
    }
    stack.drop().await;
}

#[tokio::test]
async fn a_permanent_failure_bounces_into_the_sender_s_mailbox() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    let ca = Authority::new();
    let server = Server::start(relay_script(Tls::Upgrade(ca.server(&["localhost"])))).await;
    server.set(|s| {
        for who in ["no@remote.example", "gone@remote.example"] {
            s.rcpt
                .insert(who.into(), format!("550 5.1.1 unknown {CANARY}"));
        }
    });
    let outbound = stack.outbound(relay(&server, &ca, RelayTls::StartTls, "relaypass"));
    let to = [
        "no@remote.example",
        "gone@remote.example",
        "ok@remote.example",
    ];
    let sent = stack.send(&outbound, &to).await;
    outbound.run_due().await.unwrap();

    let status = stack.status(&outbound, &sent).await;
    assert_eq!(
        states(&status),
        [
            ("gone@remote.example", DeliveryState::Failed),
            ("no@remote.example", DeliveryState::Failed),
            ("ok@remote.example", DeliveryState::Relayed)
        ]
    );
    assert!(!status.record.has_content && !status.record.has_headers);
    // One bounce for both, in the sender's Inbox, sealed.
    let inbox = stack.messages(&stack.ada, Role::Inbox).await;
    assert_eq!(inbox.len(), 1);
    assert_eq!(status.record.dsn_blobs, [inbox[0].raw.blob_id]);
    assert_eq!(
        inbox[0].mailbox_ids.len(),
        2,
        "Inbox and the address's mailbox"
    );
    let bounce = stack.open(&stack.ada, &inbox[0]).await;
    for part in [
        "Content-Type: multipart/report; report-type=delivery-status",
        "Content-Type: message/delivery-status",
        "Reporting-MTA: dns; mx.example.net",
        "Final-Recipient: rfc822; no@remote.example",
        "Final-Recipient: rfc822; gone@remote.example",
        "Action: failed",
        "Status: 5.1.1",
        "Remote-MTA: dns; localhost",
        "Content-Type: text/rfc822-headers",
        "Auto-Submitted: auto-replied",
    ] {
        assert!(bounce.contains(part), "{part}\n{bounce}");
    }
    assert!(!bounce.contains("ok@remote.example\r\nAction"));
    assert!(bounce.contains(&format!("Subject: about {CANARY}")));
    assert!(!bounce.contains("body."), "headers only");
    MessageParser::new().parse(bounce.as_bytes()).unwrap();
    // Only once.
    stack.due().await;
    assert_eq!(outbound.run_due().await.unwrap(), 0);
    assert_eq!(stack.messages(&stack.ada, Role::Inbox).await.len(), 1);

    // A refusal after the message, and of the sender, are final too.
    for change in [
        (|s: &mut Script| s.data = Some("554 5.7.1 spam".into())) as fn(&mut Script),
        |s| s.mail = Some("550 5.7.1 not you".into()),
    ] {
        server.set(|s| {
            (s.data, s.mail) = (None, None);
            change(s);
        });
        let sent = stack.send(&outbound, &["ok@remote.example"]).await;
        outbound.run_due().await.unwrap();
        let status = stack.status(&outbound, &sent).await;
        assert_eq!(status.deliveries[0].record.state, DeliveryState::Failed);
        assert_eq!(status.record.dsn_blobs.len(), 1);
    }
    stack.no_canary().await;
    stack.drop().await;
}

#[tokio::test]
async fn delays_are_reported_and_after_five_days_delivery_expires() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    let ca = Authority::new();
    let server = Server::start(relay_script(Tls::Upgrade(ca.server(&["localhost"])))).await;
    server.set(|s| {
        s.rcpt
            .insert("slow@remote.example".into(), "450 4.2.1 later".into());
    });
    let outbound = stack.outbound(relay(&server, &ca, RelayTls::StartTls, "relaypass"));
    let sent = stack.send(&outbound, &["slow@remote.example"]).await;
    let status = stack.status(&outbound, &sent).await;
    assert!(status.record.has_content);
    assert_eq!(
        stack
            .count("submission WHERE expires_at = created_at + interval '5 days'")
            .await,
        1
    );
    // Reports owed after each attempt past 4 and 24 hours, once each.
    let mut reports = 0;
    for (age, expected) in [
        ("1 hour", 0),
        ("5 hours", 1),
        ("6 hours", 1),
        ("25 hours", 2),
        ("26 hours", 2),
    ] {
        stack
            .sql(&format!(
                "UPDATE submission SET created_at = clock_timestamp() - interval '{age}'"
            ))
            .await;
        stack.due().await;
        outbound.run_due().await.unwrap();
        reports = stack.status(&outbound, &sent).await.record.dsn_blobs.len();
        assert_eq!(reports, expected, "{age}");
    }
    let inbox = stack.messages(&stack.ada, Role::Inbox).await;
    assert_eq!(inbox.len(), reports);
    let delayed = stack.open(&stack.ada, &inbox[0]).await;
    assert!(delayed.contains("Action: delayed") && delayed.contains("Will-Retry-Until: "));

    // Past expiry nothing more is tried.
    stack
        .sql("UPDATE submission SET expires_at = clock_timestamp() - interval '1 second'")
        .await;
    let before = server.connections();
    outbound.run_due().await.unwrap();
    assert_eq!(server.connections(), before);
    let status = stack.status(&outbound, &sent).await;
    let d = &status.deliveries[0];
    assert_eq!(d.record.state, DeliveryState::Expired);
    assert_eq!(d.reply, "421 4.4.7 Delivery time expired");
    assert!(!status.record.has_content && !status.record.has_headers);
    assert_eq!(status.record.dsn_blobs.len(), 3);
    let newest = stack.messages(&stack.ada, Role::Inbox).await.remove(0);
    let failed = stack.open(&stack.ada, &newest).await;
    assert!(failed.contains("Action: failed") && failed.contains("Status: 4.4.7"));
    stack.drop().await;
}

#[tokio::test]
async fn a_bounce_that_cannot_be_sealed_waits_and_content_is_already_gone() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    let ca = Authority::new();
    let server = Server::start(relay_script(Tls::Upgrade(ca.server(&["localhost"])))).await;
    server.set(|s| s.mail = Some("550 5.7.1 no".into()));
    let outbound = stack.outbound(relay(&server, &ca, RelayTls::StartTls, "relaypass"));
    let sent = stack.send(&outbound, &["bob@remote.example"]).await;
    // Ada's receive key expires before the bounce.
    let records = "CREATE TABLE kept AS SELECT * FROM receive_key; DELETE FROM receive_key";
    stack.sql(records).await;
    // A directory that has seen nothing, as after a restart.
    let mail = mail_service(
        &stack.store,
        &stack.blobs,
        &Arc::new(Directory::new(
            Arc::new(stack.store.clone()),
            BindingKey::from_bytes([9; 32]),
        )),
    );
    let restarted = Outbound::new(
        stack.store.clone(),
        Arc::new(mail),
        OutboundKey::from_bytes([7; 32]),
        outbound.config().clone(),
    );
    restarted.run_due().await.unwrap();
    let status = stack.status(&restarted, &sent).await;
    assert!(!status.record.has_content && status.record.has_headers);
    assert!(status.record.dsn_blobs.is_empty());
    stack
        .sql("INSERT INTO receive_key SELECT * FROM kept; DROP TABLE kept")
        .await;
    stack
        .sql("UPDATE submission SET report_lease_until = clock_timestamp()")
        .await;
    restarted.run_due().await.unwrap();
    let status = stack.status(&restarted, &sent).await;
    assert_eq!(status.record.dsn_blobs.len(), 1);
    assert!(!status.record.has_headers);
    stack.drop().await;
}

// ------------------------------------------------------------------ direct

#[tokio::test]
async fn direct_delivery_follows_mx_and_records_what_tls_it_got() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    stack.keys().await;
    let ca = Authority::new();
    let stranger = Authority::new();
    let names = ["mx.remote.example"];
    for (tls, recorded) in [
        (Tls::Upgrade(ca.server(&names)), TlsState::Verified),
        (Tls::Upgrade(stranger.server(&names)), TlsState::Unverified),
        (
            Tls::Upgrade(ca.server(&["wrong.example"])),
            TlsState::Unverified,
        ),
        (Tls::Off, TlsState::None),
        (Tls::Broken, TlsState::None),
    ] {
        let server = Server::start(Script {
            tls,
            ..Default::default()
        })
        .await;
        // The preferred host has only an address that may not be contacted.
        let zone = Zone::default()
            .mx(
                "remote.example",
                &[(20, "mx.remote.example"), (10, "inside.remote.example")],
            )
            .a("inside.remote.example", [10, 0, 0, 1])
            .a("mx.remote.example", LOOPBACK);
        let outbound = stack.outbound(direct(&server, zone, &ca, false));
        let sent = stack.send(&outbound, &["Bob@remote.example"]).await;
        outbound.run_due().await.unwrap();
        let status = stack.status(&outbound, &sent).await;
        let d = &status.deliveries[0];
        assert_eq!(d.record.state, DeliveryState::Relayed, "{}", d.reply);
        assert_eq!(d.record.tls, Some(recorded));
        assert_eq!(d.record.mx.as_deref(), Some("mx.remote.example"));
        let got = server.messages();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].tls, recorded != TlsState::None);
        assert!(
            verify(&stack.store, &got[0].data)
                .await
                .iter()
                .all(|(_, passed)| *passed)
        );
    }
    stack.no_canary().await;
    stack.drop().await;
}

#[tokio::test]
async fn direct_delivery_requires_tls_when_told_to_and_never_takes_injected_replies() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    stack.keys().await;
    let ca = Authority::new();
    for (tls, require) in [
        (Tls::Off, true),
        (Tls::Broken, true),
        (Tls::Injected, false),
    ] {
        let server = Server::start(Script {
            tls,
            ..Default::default()
        })
        .await;
        let outbound = stack.outbound(direct(&server, remote_zone(), &ca, require));
        let sent = stack.send(&outbound, &["bob@remote.example"]).await;
        outbound.run_due().await.unwrap();
        no_transaction(&server);
        let status = stack.status(&outbound, &sent).await;
        assert_eq!(status.deliveries[0].record.state, DeliveryState::Queued);
        assert!(outbound.cancel(stack.ada.scope, sent.id).await.unwrap());
    }
    stack.drop().await;
}

#[tokio::test]
async fn direct_delivery_refuses_private_addresses_and_judges_dns_answers() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    stack.keys().await;
    let ca = Authority::new();
    let server = Server::start(Script::default()).await;
    let zone = Zone::default()
        .mx("loop.example", &[(10, "mx.loop.example")])
        .a("mx.loop.example", LOOPBACK)
        .mx("lan.example", &[(10, "mx.lan.example")])
        .a("mx.lan.example", [192, 168, 1, 1])
        .a("implicit.example", [169, 254, 169, 254])
        .mx("null.example", &[(0, "")])
        .mx("self.example", &[(10, "mx.example.net")])
        .broken("servfail.example");
    // The policy a server runs with.
    let mut mode = direct(&server, zone, &ca, false);
    if let Mode::Direct(config) = &mut mode {
        config.allow = public_addresses();
    }
    let outbound = stack.outbound(mode);
    let cases = [
        ("a@loop.example", DeliveryState::Failed, "5.4.4"),
        ("a@lan.example", DeliveryState::Failed, "5.4.4"),
        ("a@implicit.example", DeliveryState::Failed, "5.4.4"),
        ("a@null.example", DeliveryState::Failed, "5.1.10"),
        ("a@self.example", DeliveryState::Failed, "5.4.6"),
        ("a@nowhere.example", DeliveryState::Failed, "5.1.2"),
        ("a@servfail.example", DeliveryState::Queued, "4.4.3"),
    ];
    let to: Vec<&str> = cases.iter().map(|c| c.0).collect();
    let sent = stack.send(&outbound, &to).await;
    // One batch per domain.
    assert!(outbound.run_due().await.unwrap() >= cases.len());
    let status = stack.status(&outbound, &sent).await;
    for (address, state, code) in cases {
        let d = status
            .deliveries
            .iter()
            .find(|d| d.record.address == address)
            .unwrap();
        assert_eq!(d.record.state, state, "{address}: {}", d.reply);
        assert_eq!(d.record.reply.as_ref().unwrap().status, code, "{address}");
    }
    assert_eq!(server.connections(), 0);
    assert!(!status.record.dsn_blobs.is_empty());
    stack.drop().await;
}

#[tokio::test]
async fn direct_delivery_uses_the_implicit_mx_and_needs_a_dkim_key() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    let ca = Authority::new();
    let server = Server::start(Script::default()).await;
    let zone = Zone::default().a("plain.example", LOOPBACK);
    let outbound = stack.outbound(direct(&server, zone, &ca, false));
    let refused = stack
        .try_send(&outbound, &letter("a@plain.example"), None)
        .await;
    assert!(
        matches!(&refused, Err(SubmitError::ForbiddenToSend(why)) if why.contains("DKIM")),
        "{refused:?}"
    );
    stack.keys().await;
    let sent = stack.send(&outbound, &["a@plain.example"]).await;
    outbound.run_due().await.unwrap();
    let status = stack.status(&outbound, &sent).await;
    assert_eq!(status.deliveries[0].record.state, DeliveryState::Relayed);
    assert_eq!(
        status.deliveries[0].record.mx.as_deref(),
        Some("plain.example")
    );
    stack.drop().await;
}

// ------------------------------------------------------------------ sandbox and local

#[tokio::test]
async fn the_sandbox_captures_other_servers_mail_and_delivers_local_mail_sealed() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    stack.keys().await;
    let outbound = stack.outbound(Mode::Sandbox);
    let message = format!(
        "Bcc: bob@example.org\r\nIn-Reply-To: <earlier@example.org>\r\n\
         References: <earlier@example.org>\r\n{}",
        letter("x@remote.example, nobody@example.org, Ada@Example.com")
    );
    let sent = stack.try_send(&outbound, &message, None).await.unwrap();
    outbound.run_due().await.unwrap();
    let status = stack.status(&outbound, &sent).await;
    assert_eq!(
        states(&status),
        [
            ("ada@example.com", DeliveryState::Delivered),
            ("bob@example.org", DeliveryState::Delivered),
            ("nobody@example.org", DeliveryState::Failed),
            ("x@remote.example", DeliveryState::Captured),
        ]
    );
    let captured = &status.deliveries[3];
    assert!(captured.reply.contains("nothing left this server"));
    assert_eq!(captured.record.signed.len(), 2);
    assert_eq!(captured.record.mx, None);
    assert!(status.deliveries[2].reply.starts_with("550 5.1.1 "));
    assert!(!status.record.has_content);

    // Bob, in another tenant, reads it; he is not told who else was copied blind.
    let bob = stack.messages(&stack.bob, Role::Inbox).await;
    assert_eq!(bob.len(), 1);
    assert_eq!(bob[0].delivered_to, stack.bob.address);
    let received = stack.open(&stack.bob, &bob[0]).await;
    assert!(received.contains(CANARY) && received.contains("Return-Path: <ada@example.com>"));
    assert!(received.contains("In-Reply-To: <earlier@example.org>"));
    assert!(!received.to_ascii_lowercase().contains("bcc:"));
    // Ada has her own copy and the bounce for the unknown user.
    let inbox = stack.messages(&stack.ada, Role::Inbox).await;
    assert_eq!(inbox.len(), 2);
    assert_eq!(stack.messages(&stack.ada, Role::Sent).await.len(), 1);
    stack.no_canary().await;
    stack.drop().await;
}

#[tokio::test]
async fn local_mail_waits_for_a_recipient_key_and_survives_a_lost_worker() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    let carol = user(
        &stack.store,
        &stack.directory,
        stack.tenant,
        "carol@example.com",
        false,
    )
    .await;
    let outbound = stack.outbound(Mode::Sandbox);
    let sent = stack.send(&outbound, &[&carol.address]).await;
    outbound.run_due().await.unwrap();
    let status = stack.status(&outbound, &sent).await;
    assert_eq!(status.deliveries[0].record.state, DeliveryState::Queued);
    assert!(status.deliveries[0].reply.starts_with("451 4.3.0 "));

    // A worker that takes it and dies, three times: it is set aside, not retried for ever.
    for lost in 1..=3 {
        stack.due().await;
        let lease = Duration::from_millis(1);
        let tenant = stack.tenant;
        let batch =
            openworkplace_store::Outbox::claim_deliveries(&stack.store, tenant, lease, false)
                .await
                .unwrap();
        assert!(batch.is_some(), "{lost}");
        assert!(!outbound.cancel(stack.ada.scope, sent.id).await.unwrap());
        tokio::time::sleep(Duration::from_millis(20)).await;
        openworkplace_store::Outbox::tidy_outbound(&stack.store, tenant)
            .await
            .unwrap();
    }
    let status = stack.status(&outbound, &sent).await;
    assert_eq!(status.deliveries[0].record.state, DeliveryState::Frozen);
    assert!(status.record.has_content);
    stack.drop().await;
}

// ------------------------------------------------------------------ the envelope

#[tokio::test]
async fn the_server_owns_the_envelope() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    let outbound = stack.outbound_with(Mode::Sandbox, |c| {
        c.max_size = 4096;
        c.limit = RateLimit {
            per_hour: 3,
            per_day: 5,
        };
    });
    let ada = stack.identity(&outbound, &stack.ada).await;
    let identities = outbound.identities(stack.ada.scope).await.unwrap();
    assert_eq!(identities.len(), 1);
    assert_eq!(identities[0].email, "ada@example.com");

    let from = |author: &str| format!("From: {author}\r\nTo: x@remote.example\r\n\r\nhi\r\n");
    for author in [
        "bob@example.org",
        "ada@example.org",
        "mailer-daemon@example.com",
        "Ada <ada@evil.example>",
    ] {
        let e = stack.try_send(&outbound, &from(author), None).await;
        assert!(
            matches!(e, Err(SubmitError::ForbiddenFrom)),
            "{author}: {e:?}"
        );
    }
    let sender = format!("Sender: bob@example.org\r\n{}", from("ada@example.com"));
    let e = stack.try_send(&outbound, &sender, None).await;
    assert!(matches!(e, Err(SubmitError::ForbiddenFrom)), "{e:?}");
    for (bad, rcpt) in [
        ("x@remote.example>\r\nRCPT TO:<y@remote.example", true),
        ("x@localhost", true),
        ("not an address", true),
    ] {
        let rcpt = rcpt.then(|| vec![bad]);
        let e = stack
            .try_send(&outbound, &from("ada@example.com"), rcpt)
            .await;
        assert!(matches!(e, Err(SubmitError::InvalidRecipients(_))), "{e:?}");
    }
    let e = stack
        .try_send(&outbound, "From: ada@example.com\r\n\r\n", None)
        .await;
    assert!(matches!(e, Err(SubmitError::NoRecipients)), "{e:?}");
    let many: Vec<String> = (0..101).map(|i| format!("u{i}@remote.example")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let e = stack
        .try_send(&outbound, &from("ada@example.com"), Some(many))
        .await;
    assert!(
        matches!(e, Err(SubmitError::TooManyRecipients(100))),
        "{e:?}"
    );
    let big = format!("{}{}", from("ada@example.com"), "x\r\n".repeat(2000));
    let e = stack.try_send(&outbound, &big, None).await;
    assert!(matches!(e, Err(SubmitError::TooLarge(4096))), "{e:?}");
    // Nothing of any refusal was queued or filed.
    assert_eq!(stack.count("submission").await, 0);
    assert!(stack.messages(&stack.ada, Role::Sent).await.is_empty());

    let message = from("ada@example.com");
    let upload = outbound
        .upload(stack.ada.scope, message.as_bytes(), "message/rfc822")
        .await
        .unwrap();
    let mut request = SubmitRequest {
        identity: ada,
        upload,
        mail_from: Some("other@example.com".into()),
        rcpt_to: None,
        draft: None,
    };
    let e = outbound.submit(stack.ada.scope, &request).await;
    assert!(matches!(e, Err(SubmitError::ForbiddenMailFrom)), "{e:?}");
    request.mail_from = Some("Ada@Example.com".into());
    request.identity = IdentityId(1);
    let e = outbound.submit(stack.ada.scope, &request).await;
    assert!(matches!(e, Err(SubmitError::UnknownIdentity)), "{e:?}");
    request.identity = ada;
    // Another account cannot use the upload, even with its own identity.
    let theirs = SubmitRequest {
        identity: stack.identity(&outbound, &stack.bob).await,
        mail_from: None,
        ..request.clone()
    };
    let e = outbound.submit(stack.bob.scope, &theirs).await;
    assert!(matches!(e, Err(SubmitError::UploadNotFound)), "{e:?}");
    // A +tag of the identity's address is the account's too. Once only.
    let sent = outbound.submit(stack.ada.scope, &request).await.unwrap();
    let again = outbound.submit(stack.ada.scope, &request).await;
    assert!(
        matches!(again, Err(SubmitError::UploadNotFound)),
        "{again:?}"
    );
    assert!(
        outbound
            .submissions(stack.bob.scope, Some(&[sent.id]))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(outbound.cancel(stack.bob.scope, sent.id).await.is_err());
    let tagged = from("ada+news@example.com");
    stack.try_send(&outbound, &tagged, None).await.unwrap();

    // Three an hour: one more recipient is the third, then no more.
    stack
        .try_send(&outbound, &from("ada@example.com"), None)
        .await
        .unwrap();
    let e = stack
        .try_send(&outbound, &from("ada@example.com"), None)
        .await;
    assert!(matches!(e, Err(SubmitError::RateLimited)), "{e:?}");
    // And five a day.
    stack
        .sql("UPDATE submission SET created_at = created_at - interval '2 hours'")
        .await;
    let two = Some(vec![
        "a@remote.example",
        "b@remote.example",
        "c@remote.example",
    ]);
    let e = stack
        .try_send(&outbound, &from("ada@example.com"), two)
        .await;
    assert!(matches!(e, Err(SubmitError::RateLimited)), "{e:?}");
    assert_eq!(stack.count("submission").await, 3);
    stack.drop().await;
}

#[tokio::test]
async fn without_a_receive_key_nothing_is_sent_and_a_cancelled_message_is_deleted() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    let carol = user(
        &stack.store,
        &stack.directory,
        stack.tenant,
        "carol@example.com",
        false,
    )
    .await;
    let outbound = stack.outbound(Mode::Sandbox);
    let upload = outbound
        .upload(
            carol.scope,
            b"From: carol@example.com\r\nTo: x@remote.example\r\n\r\n",
            "message/rfc822",
        )
        .await
        .unwrap();
    let request = SubmitRequest {
        identity: stack.identity(&outbound, &carol).await,
        upload,
        mail_from: None,
        rcpt_to: None,
        draft: None,
    };
    let e = outbound.submit(carol.scope, &request).await;
    assert!(matches!(e, Err(SubmitError::ForbiddenToSend(_))), "{e:?}");
    assert_eq!(stack.count("submission").await, 0);

    let sent = stack.send(&outbound, &["x@remote.example"]).await;
    assert!(outbound.cancel(stack.ada.scope, sent.id).await.unwrap());
    assert!(!outbound.cancel(stack.ada.scope, sent.id).await.unwrap());
    outbound.run_due().await.unwrap();
    let status = stack.status(&outbound, &sent).await;
    assert_eq!(status.deliveries[0].record.state, DeliveryState::Canceled);
    assert!(!status.record.has_content && !status.record.has_headers);
    // An upload that expires is deleted by the worker.
    stack
        .sql("UPDATE upload SET expires_at = clock_timestamp()")
        .await;
    outbound.run_due().await.unwrap();
    assert_eq!(stack.count("upload").await, 0);
    stack.drop().await;
}

#[tokio::test]
async fn dkim_keys_belong_to_one_tenant_and_are_sealed() {
    let Some(stack) = Stack::new().await else {
        return;
    };
    stack.keys().await;
    let key = OutboundKey::from_bytes([7; 32]);
    let other = stack.store.create_tenant().await.unwrap();
    let again = dkim::create_domain_keys(&stack.store, &key, other, "Example.COM").await;
    assert_eq!(again.unwrap_err().code(), "key_exists");
    let keys = dkim::public_keys(&stack.store, "example.com")
        .await
        .unwrap();
    let values: Vec<String> = keys.values().map(|k| k.record_value()).collect();
    assert!(values[0].starts_with("v=DKIM1; k=rsa; p=MIIBIjAN"));
    assert!(values[1].starts_with("v=DKIM1; k=ed25519; p="));
    // A PKCS #8 private key begins with a sequence and version 0; none is stored so.
    for stored in stack.store.dkim_keys("example.com").await.unwrap() {
        assert!(!stored.private.windows(3).any(|w| w == [2, 1, 0]) || stored.private[0] == 1);
        assert_eq!(stored.private[0], 1, "the sealed form's version");
    }
    // The wrong outbound key signs nothing, and says so by deferring.
    let server = Server::start(Script::default()).await;
    let ca = Authority::new();
    let outbound = stack.outbound(direct(&server, remote_zone(), &ca, false));
    let sent = stack.send(&outbound, &["bob@remote.example"]).await;
    let wrong = Outbound::new(
        stack.store.clone(),
        Arc::new(mail_service(&stack.store, &stack.blobs, &stack.directory)),
        OutboundKey::from_bytes([8; 32]),
        outbound.config().clone(),
    );
    wrong.run_due().await.unwrap();
    assert_eq!(server.connections(), 0);
    let status = stack.status(&outbound, &sent).await;
    assert_eq!(status.deliveries[0].record.state, DeliveryState::Queued);
    stack.drop().await;
}
