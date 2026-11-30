//! Shared mailboxes and send-as over HTTP, as browsers use them: each person is an
//! identity on the embedded hub with a software device that signs its own grant
//! operations, seals and opens key shares, and publishes inbound keys.

use std::collections::BTreeSet;

use kith_core::grants::{Cond, NodeRef, OpBody, RekeyReason, Subject};
use kith_core::kel::KeyState;
use openworkplace_types::sharing::{
    self, AddMember, GrantLog, Keyring, MailboxKeys, Past, Person as Keys, Published, Reach,
    Reader, Signing,
};
use openworkplace_types::vault::ring::{GroupKeyring, TemporalKey};
use openworkplace_types::vault::rkey::{HighWater, Recipient, recipients};
use openworkplace_types::vault::share::{
    Access, DeviceScope, History, HistoryGrant, OpenedKey, ShareCheck, ShareKey, ShareLedger,
    ShareOpts, Sharer, open_share, seal_share,
};

use super::*;

mod drafts;
mod files;

const READ: &str = "Mailbox.mayReadItems";

fn op_id() -> String {
    ObjectId::random().unwrap().to_string()
}

fn state_of(log: &Value) -> KeyState {
    let log: Vec<Event> = serde_json::from_value(log.clone()).unwrap();
    verify_log(&log, &VerifyOptions::default()).unwrap()
}

/// One person on one device, with their own account.
struct Member {
    person: Person,
    device: Device,
    account: String,
    address: String,
}

impl Member {
    async fn new(server: &Server) -> Member {
        let (person, device, account, address) = member(server).await;
        Member {
            person,
            device,
            account,
            address,
        }
    }

    /// The same identity in another browser, as a new device.
    async fn second_device(&mut self, server: &Server) -> Member {
        let mut person = Person {
            browser: Browser::new(server),
            passkey: self.person.passkey.clone(),
            handle: self.person.handle.clone(),
            did: self.person.did.clone(),
        };
        let mut browser = person.browser.clone();
        person.sign_in(&mut browser).await;
        person.browser = browser;
        let device = enrol(&mut person).await;
        Member {
            person,
            device,
            account: self.account.clone(),
            address: self.address.clone(),
        }
    }

    fn did(&self) -> String {
        self.person.did.clone()
    }

    /// This device, as the client's code signs with it.
    fn signing(&self) -> Signing<'_> {
        Signing {
            did: &self.person.did,
            device: &self.device.id,
            signer: &self.device.signer,
            now: now(),
        }
    }

    fn op(&self, org: &str, body: OpBody) -> Value {
        serde_json::to_value(self.signing().operation(org, body).unwrap()).unwrap()
    }

    fn sharer(&self) -> Sharer<'_> {
        Sharer {
            did: &self.person.did,
            device: &self.device.id,
            signer: &self.device.signer,
        }
    }

    fn inbound(&self, org: &str, key: &TemporalKey) -> Value {
        serde_json::to_value(self.signing().inbound(org, key).unwrap()).unwrap()
    }

    async fn get(&mut self, path: &str) -> Reply {
        self.person.browser.get(path).await
    }

    async fn post(&mut self, path: &str, body: Value) -> Reply {
        self.person.browser.post(path, &body).await
    }

    async fn put(&mut self, path: &str, body: Value) -> Reply {
        let origin = self.person.browser.origin.clone();
        self.person
            .browser
            .send(
                Method::PUT,
                path,
                &[
                    ("content-type", "application/json"),
                    ("x-openworkplace-request", "1"),
                    ("origin", &origin),
                ],
                Some(body.to_string().into_bytes()),
            )
            .await
    }

    async fn session(&mut self) -> Value {
        self.get("/.well-known/jmap").await.ok()
    }

    /// The receive keys of a person, as a sharer verifies them from the directory.
    async fn keys_of(&mut self, address: &str) -> Vec<Recipient> {
        let found = self
            .get(&format!("/api/directory?address={address}"))
            .await
            .ok();
        let state = state_of(&found["keyLog"]);
        assert_eq!(found["did"], state.did.as_str());
        let records: Vec<ReceiveKey> =
            serde_json::from_value(found["receiveKeys"].clone()).unwrap();
        recipients(&state, &records, &mut HighWater::default(), now())
            .unwrap()
            .into_iter()
            .filter(|r| r.n > 0)
            .collect()
    }

    /// The key a share sealed to this device carries, checked as a client checks it:
    /// `stewards` may share, besides this identity itself.
    async fn open_shares(&mut self, account: &str, stewards: &[&Member]) -> Vec<TemporalKey> {
        let listed = self.get("/api/shares").await.ok();
        let mut ledger = ShareLedger::default();
        let names: Vec<String> = stewards.iter().map(|s| s.did()).collect();
        let mut out = Vec::new();
        for share in listed["shares"].as_array().unwrap() {
            if share["accountId"] != account {
                continue;
            }
            let from = share["uploader"]["did"].as_str().unwrap();
            let log = self.get(&format!("/v1/kel/{from}")).await.ok();
            let sharer = state_of(&log);
            let check = ShareCheck {
                did: &self.person.did,
                device: &self.device.id,
                sharer: &sharer,
                signer_history: History::ALL,
                signer_access: &Access::All,
                recipient_access: &Access::All,
                stewards: &names,
                now: now(),
            };
            let opened = open_share(
                &decoded(&share["share"]),
                &self.device.receive,
                &check,
                &mut ledger,
            )
            .unwrap();
            let OpenedKey::Container(key) = opened.key else {
                panic!("not a ring key");
            };
            assert_eq!(key.group, account);
            out.push(key);
        }
        out
    }

    /// The subjects of a mailbox's mail this device can open with `keys`, newest
    /// first; `None` for a message no key reaches.
    async fn subjects(&mut self, account: &str, keys: &[TemporalKey]) -> Vec<Option<String>> {
        let mailbox = inbox(&mut self.person.browser, account).await;
        let emails = list(&mut self.person.browser, account, &mailbox).await;
        let id: AccountId = account.parse().unwrap();
        let mut out = Vec::new();
        for email in &emails {
            // One wrap for each object, however many read.
            assert_eq!(wraps(email).len(), 3);
            let ring = &email["sealed"]["ring"];
            let (lineage, epoch) = (
                ring["lineage"].as_u64().unwrap(),
                ring["epoch"].as_u64().unwrap(),
            );
            let key = keys
                .iter()
                .filter(|k| u64::from(k.lineage) == lineage)
                .find_map(|k| k.inbound_key(epoch));
            let Some(key) = key else {
                out.push(None);
                continue;
            };
            let blob = email["blobId"].as_str().unwrap();
            let raw = self
                .get(&format!("/jmap/download/{account}/{blob}/m"))
                .await;
            assert_eq!(raw.status, 200, "{}", raw.text());
            let reader = Device {
                id: self.device.id.clone(),
                signer: self.device.signer.clone(),
                receive: key,
            };
            let (summary, _, _) = open(&reader, id, email, &raw.body);
            out.push(summary.subject);
        }
        out
    }

    /// The error a method on an account answers.
    async fn method_error(&mut self, method: &str, account: &str) -> String {
        let mut arguments = json!({"accountId": account});
        if method == "Email/get" {
            arguments["ids"] = json!([]);
        }
        let responses = self
            .person
            .browser
            .jmap(json!([[method, arguments, "c"]]))
            .await;
        assert_eq!(responses[0][0], "error", "{}", responses[0]);
        responses[0][1]["type"].as_str().unwrap().to_owned()
    }
}

fn upload_of(
    share: &[u8],
    to: &Recipient,
    purpose: &str,
    key: &TemporalKey,
    grant: Option<&str>,
) -> Value {
    json!({
        "did": to.did,
        "device": to.device,
        "keyId": data_encoding::HEXLOWER.encode(&to.key_id.0),
        "purpose": purpose,
        "lineage": key.lineage,
        "fromEpoch": key.revision,
        "grantVersion": grant,
        "share": BASE64URL_NOPAD.encode(share),
    })
}

/// A share of `key` from `by` to each of `to`, as the request lists it.
fn shares(by: &Member, key: &TemporalKey, to: &[Recipient], grant: Option<&str>) -> Vec<Value> {
    let made = by.signing().join_shares(key, to, grant).unwrap();
    made.iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect()
}

/// A shared mailbox and what its creator holds.
struct Shared {
    account: String,
    address: String,
    org: String,
    node: NodeRef,
    identity: NodeRef,
    ring: GroupKeyring,
    /// The version of the creator's grant.
    version: String,
}

impl Shared {
    fn path(&self, what: &str) -> String {
        format!("/api/shared/{}/{what}", self.account)
    }

    /// A viewer grant, signed by a steward; the operation and its id.
    fn viewer(&self, by: &Member, to: &Member) -> (Value, String) {
        let op = by.op(
            &self.org,
            OpBody::GrantPut {
                node: self.node.clone(),
                subject: Subject::did(to.did()),
                rights: vec![READ.into()],
                role: Some("viewer".into()),
                cond: None,
                base: None,
            },
        );
        let id = op["id"].as_str().unwrap().to_owned();
        (op, id)
    }

    fn attach(&self, by: &Member, to: &Member, version: &str) -> Value {
        by.op(
            &self.org,
            OpBody::KeysAttach {
                node: self.node.clone(),
                subject: Subject::did(to.did()),
                version: version.into(),
                lineage: u64::from(self.ring.temporal_key().lineage),
            },
        )
    }

    fn rekeyed(&self, by: &Member, lineage: u32, reason: RekeyReason) -> Value {
        by.op(
            &self.org,
            OpBody::NodeRekeyed {
                node: self.node.clone(),
                ring: Some(self.account.clone()),
                lineage: u64::from(lineage),
                reason,
            },
        )
    }

    /// The request that publishes the first ring.
    async fn first_ring(&self, admin: &mut Member) -> Value {
        let own = admin.address.clone();
        let mine = admin.keys_of(&own).await;
        let account = self.account.parse().unwrap();
        let change = admin
            .signing()
            .first_ring(&self.org, account, &self.version, &self.ring, &mine)
            .unwrap();
        serde_json::to_value(change).unwrap()
    }

    /// Add a viewer who reads from a new epoch on (`history` none).
    async fn add_from_now(&mut self, admin: &mut Member, to: &Member) -> (Value, String) {
        self.ring.advance();
        let key = self.ring.temporal_key();
        let (put, version) = self.viewer(admin, to);
        let theirs = admin.keys_of(&to.address).await;
        let request = json!({
            "ops": [put, self.attach(admin, to, &version)],
            "shares": shares(admin, &key, &theirs, Some(&version)),
            "inbound": admin.inbound(&self.org, &key),
        });
        (request, version)
    }
}

async fn create_org(admin: &mut Member) -> String {
    let made = admin
        .post(
            "/api/org",
            json!({"keyRecovery": "admins_only", "acceptWarning": true}),
        )
        .await
        .ok();
    made["org"]["did"].as_str().unwrap().to_owned()
}

async fn create_shared(admin: &mut Member, local: &str) -> Shared {
    let org = create_org(admin).await;
    let address = format!("{local}@openworkplace.test");
    let made = admin
        .post("/api/shared", json!({"address": address}))
        .await
        .ok();
    assert_eq!(made["lineage"], Value::Null);
    let account = made["accountId"].as_str().unwrap().to_owned();
    let node: NodeRef = serde_json::from_value(made["node"].clone()).unwrap();
    assert_eq!(made["org"], org.as_str());
    assert_eq!(node, NodeRef::new("Mailbox", account.clone()));
    Shared {
        ring: GroupKeyring::new(account.clone()),
        identity: serde_json::from_value(made["identityNode"].clone()).unwrap(),
        version: made["grantVersion"].as_str().unwrap().to_owned(),
        account,
        address,
        org,
        node,
    }
}

/// A shared mailbox whose first ring is published.
async fn ready(admin: &mut Member, local: &str) -> Shared {
    let shared = create_shared(admin, local).await;
    let ring = shared.first_ring(admin).await;
    admin.post(&shared.path("ring"), ring).await.ok();
    shared
}

/// Offer a message over SMTP; the server's answer to the first step it refused, or to
/// the end of the data.
async fn offer(server: &Server, to: &str, subject: &str) -> String {
    let stream = tokio::net::TcpStream::connect(server.smtp).await.unwrap();
    let (read, mut write) = stream.into_split();
    let mut replies = tokio::io::BufReader::new(read).lines();
    let message = format!(
        "From: Sender <sender@sender.example>\r\nTo: <{to}>\r\nSubject: {subject}\r\n\
         Date: Fri, 27 Nov 2026 10:00:00 +0000\r\n\
         Message-ID: <{}@sender.example>\r\n\r\nBody {CANARY}\r\n.\r\n",
        op_id()
    );
    let steps = [
        (None, "220"),
        (Some("EHLO client.example.com\r\n".to_owned()), "250"),
        (
            Some("MAIL FROM:<sender@sender.example>\r\n".to_owned()),
            "250",
        ),
        (Some(format!("RCPT TO:<{to}>\r\n")), "250"),
        (Some("DATA\r\n".to_owned()), "354"),
        (Some(message), "250"),
    ];
    let mut last = String::new();
    for (send, expect) in steps {
        if let Some(send) = send {
            write.write_all(send.as_bytes()).await.unwrap();
        }
        loop {
            last = replies.next_line().await.unwrap().unwrap();
            if last.as_bytes().get(3) != Some(&b'-') {
                break;
            }
        }
        if !last.starts_with(expect) {
            break;
        }
    }
    last[..3].to_owned()
}

/// Everything every table holds, as text.
async fn database_text(server: &Server) -> String {
    let mut c = support::connect(&server.db.as_ref().unwrap().url).await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'public'",
    )
    .fetch_all(&mut c)
    .await
    .unwrap();
    let mut all = String::new();
    for table in tables {
        let rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT to_jsonb(t)::text FROM {table} t"
        )))
        .fetch_all(&mut c)
        .await
        .unwrap();
        all.push_str(&rows.join("\n"));
    }
    all
}

fn files_under(dir: &std::path::Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .flat_map(|e| {
            let path = e.unwrap().path();
            if path.is_dir() {
                files_under(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

#[tokio::test]
async fn a_shared_mailbox_takes_mail_gains_and_loses_members() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut ada = Member::new(&server).await;
    let mut bob = Member::new(&server).await;
    let mut carol = Member::new(&server).await;

    // The organisation: the administrator chooses, and accepts the warning.
    let before = ada.get("/api/org").await.ok();
    assert_eq!(before["org"], Value::Null);
    assert_eq!(before["mayCreate"], true);
    assert_eq!(before["choices"].as_array().unwrap().len(), 2);
    ada.post("/api/org", json!({"keyRecovery": "admins_only"}))
        .await
        .refused(400, "warning_not_accepted");
    ada.post(
        "/api/org",
        json!({"keyRecovery": "nobody", "acceptWarning": true}),
    )
    .await
    .refused(400, "invalid_request");
    ada.post(
        "/api/shared",
        json!({"address": "support@openworkplace.test"}),
    )
    .await
    .refused(403, "forbidden");
    let mut team = create_shared(&mut ada, "support").await;
    let org = ada.get("/api/org").await.ok();
    assert_eq!(org["org"]["custody"], "server");
    assert!(
        org["org"]["warning"]
            .as_str()
            .unwrap()
            .contains("Only your company's administrators")
    );
    assert_eq!(org["isAdmin"], true);
    // Asking again is the same mailbox; the key file is the server's alone.
    let again = ada
        .post("/api/shared", json!({"address": team.address}))
        .await
        .ok();
    assert_eq!(again["accountId"], team.account.as_str());
    let key_files = files_under(&server.dir.join("hub/org-keys"));
    assert_eq!(key_files.len(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&key_files[0])
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // The command that changes the choice warns first, and what it records is what the
    // app shows.
    let tenant: String = {
        let mut c = support::connect(&server.db.as_ref().unwrap().url).await;
        sqlx::query_scalar(
            "SELECT replace(t.id::text, '-', '') FROM tenant t \
             JOIN tenant_org o ON o.tenant_no = t.no",
        )
        .fetch_one(&mut c)
        .await
        .unwrap()
    };
    let admin = |arguments: &[&str]| {
        let path = |name: &str| server.dir.join(name);
        std::process::Command::new(env!("CARGO_BIN_EXE_openworkplace"))
            .args(arguments)
            .env_clear()
            .env("OPENWORKPLACE_DATABASE_URL_FILE", path("database-url"))
            .env("OPENWORKPLACE_BINDING_KEY_FILE", path("binding-key"))
            .output()
            .unwrap()
    };
    let choose = [
        "org",
        "recovery",
        "--tenant",
        &tenant,
        "--choice",
        "cartertech_share",
    ];
    let refused = admin(&choose);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stdout).contains("a way into your company's sharing"));
    let chosen = admin(&[&choose[..], &["--accept-warning"]].concat());
    assert!(chosen.status.success(), "{chosen:?}");
    let shown = admin(&["org", "show", "--tenant", &tenant]);
    assert!(String::from_utf8_lossy(&shown.stdout).contains("key recovery: cartertech_share"));
    let org = ada.get("/api/org").await.ok();
    assert_eq!(org["org"]["keyRecovery"], "cartertech_share");
    let added = admin(&["org", "admin", "--account", &bob.account]);
    assert!(added.status.success(), "{added:?}");
    assert_eq!(bob.get("/api/org").await.ok()["mayCreate"], true);

    // No ring yet: mail waits.
    assert_eq!(offer(&server, &team.address, "Too early").await, "451");
    let session = ada.session().await;
    let listed = &session["accounts"][&team.account];
    assert_eq!(listed["isPersonal"], false, "{session}");
    assert_eq!(
        listed["accountCapabilities"][SEALED]["keysStatus"],
        "waiting"
    );
    assert_eq!(session["primaryAccounts"][SEALED], ada.account.as_str());

    let ring = team.first_ring(&mut ada).await;
    let state = ada.post(&team.path("ring"), ring.clone()).await.ok();
    assert_eq!(state["ring"]["lineage"], 0);
    assert_eq!(state["ring"]["rekeyDue"], false);
    assert_eq!(state["keysStatus"], "ok");
    // The same request again is completed, not refused.
    ada.post(&team.path("ring"), ring).await.ok();

    // Mail is sealed once and the creator opens it.
    assert_eq!(offer(&server, &team.address, "First").await, "250");
    let ada_keys = ada.open_shares(&team.account, &[]).await;
    assert_eq!(
        ada.subjects(&team.account, &ada_keys).await,
        [Some("First".into())]
    );
    let boxes = ada
        .person
        .browser
        .jmap(json!([["Mailbox/get", {"accountId": team.account, "ids": null}, "m"]]))
        .await;
    let mine = &boxes[0][1]["list"][0];
    assert_eq!(mine["myRights"]["mayShare"], Value::Null);
    assert_eq!(mine["myRights"]["mayReadItems"], true);
    assert_eq!(mine["myRights"]["mayAddItems"], true);
    assert_eq!(mine["shareWith"], json!({}));

    // Bob has no grant: for him there is no such mailbox.
    assert!(bob.session().await["accounts"][&team.account].is_null());
    for method in ["Mailbox/get", "Email/query", "Email/get"] {
        assert_eq!(
            bob.method_error(method, &team.account).await,
            "accountNotFound",
            "{method}"
        );
    }
    bob.get(&team.path("state")).await.refused(404, "not_found");
    assert_eq!(bob.get("/api/shares").await.ok()["shares"], json!([]));

    // Bob is added with no history.
    let (request, bob_version) = team.add_from_now(&mut ada, &bob).await;
    ada.post(&team.path("members"), request.clone()).await.ok();
    assert_eq!(offer(&server, &team.address, "Second").await, "250");
    let session = bob.session().await;
    let listed = &session["accounts"][&team.account];
    assert_eq!(listed["isReadOnly"], true);
    assert_eq!(listed["accountCapabilities"][SEALED]["keysStatus"], "ok");
    assert!(listed["accountCapabilities"][SUBMISSION].is_null());
    let bob_keys = bob.open_shares(&team.account, &[&ada]).await;
    assert_eq!(
        bob.subjects(&team.account, &bob_keys).await,
        [Some("Second".into()), None]
    );
    // A viewer sees the state, but not who else may do what.
    let state = bob.get(&team.path("state")).await.ok();
    assert_eq!(state["steward"], false);
    let boxes = bob
        .person
        .browser
        .jmap(json!([["Mailbox/get", {"accountId": team.account, "ids": null}, "m"]]))
        .await;
    assert_eq!(boxes[0][1]["list"][0]["shareWith"], Value::Null);
    let log = bob.get(&format!("/api/grant-log/{}", team.org)).await.ok();
    assert!(log["entries"].as_array().unwrap().len() >= 3);
    assert!(log["keyLogs"][ada.did().as_str()].is_array());

    // Carol is added with all of it: the current key, and the lineage from its start.
    let (put, version) = team.viewer(&ada, &carol);
    let theirs = ada.keys_of(&carol.address).await;
    let start = team.ring.lineage_start();
    let mut offered = shares(&ada, &team.ring.temporal_key(), &theirs, Some(&version));
    for r in &theirs {
        let opts = ShareOpts::history(History::ALL, now()).with_grant(Some(version.clone()));
        let share = seal_share(&ShareKey::Container(&start), r, &ada.sharer(), &opts).unwrap();
        offered.push(upload_of(&share, r, "history", &start, Some(&version)));
    }
    let attach = team.attach(&ada, &carol, &version);
    ada.post(
        &team.path("members"),
        json!({"ops": [put, attach], "shares": offered}),
    )
    .await
    .ok();
    let carol_keys = carol.open_shares(&team.account, &[&ada]).await;
    assert_eq!(
        carol.subjects(&team.account, &carol_keys).await,
        [Some("Second".into()), Some("First".into())]
    );

    // Bob's second device: listed as pending, and served by his first.
    let mut laptop = bob.second_device(&server).await;
    let session = laptop.session().await;
    assert_eq!(
        session["accounts"][&team.account]["accountCapabilities"][SEALED]["keysStatus"],
        "waiting"
    );
    let pending = bob.get("/api/shares/pending").await.ok();
    let wanted = pending["pending"].as_array().unwrap();
    assert_eq!(wanted.len(), 1, "{pending}");
    assert_eq!(wanted[0]["device"], laptop.device.id.as_str());
    assert_eq!(wanted[0]["own"], true);
    assert!(pending["identities"][bob.did().as_str()]["keyLog"].is_array());
    let state = state_of(&pending["identities"][bob.did().as_str()]["keyLog"]);
    let records: Vec<ReceiveKey> =
        serde_json::from_value(pending["identities"][bob.did().as_str()]["receiveKeys"].clone())
            .unwrap();
    let to: Vec<Recipient> = recipients(&state, &records, &mut HighWater::default(), now())
        .unwrap()
        .into_iter()
        .filter(|r| r.device == laptop.device.id)
        .collect();
    // He may not give it more than his device was given: here, recent only.
    let since = now() - 10;
    let first = bob_keys[0].clone();
    let given = HistoryGrant::new(
        &bob.did(),
        &laptop.device.id,
        History::recent(since),
        &bob.device.id,
        now(),
    )
    .sign(&bob.device.signer)
    .unwrap();
    let past = |history: History, since: Option<i64>| {
        let opts = ShareOpts::history(history, now());
        let share = seal_share(&ShareKey::Container(&first), &to[0], &bob.sharer(), &opts).unwrap();
        let mut upload = upload_of(&share, &to[0], "history", &first, None);
        upload["since"] = json!(since);
        upload
    };
    bob.post(
        "/api/shares",
        json!({"accountId": team.account, "shares": [past(History::ALL, None)], "historyGrant": given}),
    )
    .await
    .refused(403, "forbidden");
    let own = shares(&bob, &first, &to, None);
    let request = json!({"accountId": team.account, "shares": own});
    assert_eq!(
        bob.post("/api/shares", request.clone()).await.ok()["added"],
        1
    );
    // The same share again is refused, and so is it for another mailbox.
    bob.post("/api/shares", request)
        .await
        .refused(409, "share_exists");
    let keys = laptop.open_shares(&team.account, &[&ada]).await;
    assert_eq!(
        laptop.subjects(&team.account, &keys).await,
        [Some("Second".into()), None]
    );
    // The laptop refuses one: it goes, and is pending again.
    let listed = laptop.get("/api/shares").await.ok();
    let n = listed["shares"][0]["n"].as_i64().unwrap();
    let reject = json!({"accountId": team.account});
    carol
        .post(&format!("/api/shares/{n}/reject"), reject.clone())
        .await
        .refused(404, "not_found");
    laptop
        .post(&format!("/api/shares/{n}/reject"), reject)
        .await
        .ok();
    let pending = laptop.get("/api/shares/pending").await.ok();
    assert_eq!(pending["pending"].as_array().unwrap().len(), 1);

    // Bob is removed: a new lineage in the same entry.
    let revoke = ada.op(
        &team.org,
        OpBody::GrantRevoke {
            node: team.node.clone(),
            subject: Subject::did(bob.did()),
        },
    );
    team.ring.rekey();
    let key = team.ring.temporal_key();
    let own_address = ada.address.clone();
    let mine = ada.keys_of(&own_address).await;
    let mut remaining = shares(&ada, &key, &mine, None);
    let carols = ada.keys_of(&carol.address).await;
    remaining.extend(shares(&ada, &key, &carols, Some(&version)));
    let rekeyed = team.rekeyed(&ada, 1, RekeyReason::Revoked);
    // A share for the one being removed is refused, and nothing happens.
    let bobs = ada.keys_of(&bob.address).await;
    let mut with_bob = remaining.clone();
    with_bob.extend(shares(&ada, &key, &bobs, Some(&bob_version)));
    let inbound = ada.inbound(&team.org, &key);
    ada.post(
        &team.path("rekey"),
        json!({"ops": [revoke, rekeyed], "shares": with_bob, "inbound": inbound}),
    )
    .await
    .refused(403, "forbidden");
    bob.get(&team.path("state")).await.ok();
    let state = ada
        .post(
            &team.path("rekey"),
            json!({"ops": [revoke, rekeyed], "shares": remaining, "inbound": inbound}),
        )
        .await
        .ok();
    assert_eq!(state["ring"]["lineage"], 1);
    assert_eq!(state["ring"]["rekeyDue"], false);
    assert!(
        state["currentKeyHolders"]
            .as_array()
            .unwrap()
            .iter()
            .all(|h| h["did"] != bob.did().as_str())
    );
    // Bob is out at once, and his keys reach nothing new.
    assert!(bob.session().await["accounts"][&team.account].is_null());
    assert_eq!(
        bob.method_error("Email/query", &team.account).await,
        "accountNotFound"
    );
    bob.get(&team.path("state")).await.refused(404, "not_found");
    assert_eq!(bob.get("/api/shares").await.ok()["shares"], json!([]));
    assert_eq!(offer(&server, &team.address, "After Bob").await, "250");
    assert!(bob_keys.iter().all(|k| k.lineage == 0));
    let carol_keys = carol.open_shares(&team.account, &[&ada]).await;
    assert_eq!(
        carol.subjects(&team.account, &carol_keys).await,
        [
            Some("After Bob".into()),
            Some("Second".into()),
            Some("First".into())
        ]
    );

    // Carol leaves, with no steward present: mail waits for a new lineage.
    let leave = carol.op(
        &team.org,
        OpBody::GrantRevoke {
            node: team.node.clone(),
            subject: Subject::did(carol.did()),
        },
    );
    carol
        .post("/api/grants", json!({"ops": [leave]}))
        .await
        .ok();
    assert_eq!(offer(&server, &team.address, "Deferred").await, "451");
    // Whoever writes to the database cannot call the key good again: the grant log says
    // otherwise.
    server
        .sql("UPDATE ring SET rekey_due = false, reason = NULL")
        .await;
    assert_eq!(offer(&server, &team.address, "Deferred").await, "451");
    let state = ada.get(&team.path("state")).await.ok();
    assert_eq!(state["ring"]["rekeyDue"], true);
    ada.post(&team.path("members"), json!({"ops": [], "shares": []}))
        .await
        .refused(409, "rekey_required");
    team.ring.rekey();
    let key = team.ring.temporal_key();
    let mine = ada.keys_of(&own_address).await;
    let request = json!({
        "ops": [team.rekeyed(&ada, 2, RekeyReason::Revoked)],
        "shares": shares(&ada, &key, &mine, None),
        "inbound": ada.inbound(&team.org, &key),
    });
    ada.post(&team.path("rekey"), request).await.ok();
    assert_eq!(offer(&server, &team.address, "Resumed").await, "250");

    // A reader's device is revoked in their key log: noticed within the bound.
    let (request, _) = team.add_from_now(&mut ada, &bob).await;
    ada.post(&team.path("members"), request).await.ok();
    assert_eq!(offer(&server, &team.address, "For Bob again").await, "250");
    let url = format!("/v1/kel/{}", bob.did());
    let mut log: Vec<Event> = serde_json::from_value(laptop.get(&url).await.ok()).unwrap();
    let state = verify_log(&log, &VerifyOptions::default()).unwrap();
    let mut revoke = next_event(
        &state,
        EventBody::RevokeDevice {
            device_id: bob.device.id.clone(),
            reason: None,
        },
    );
    revoke.sign(&bob.device.signer).unwrap();
    log.push(revoke);
    // Whoever writes to the database deletes what shows the device was given the key.
    let hidden = server
        .sql(&format!(
            "DELETE FROM ring_share WHERE device = '{}' AND did = '{}'",
            bob.device.id,
            bob.did()
        ))
        .await;
    assert!(hidden > 0);
    let put = laptop.put(&url, serde_json::to_value(&log).unwrap()).await;
    assert_eq!(put.status, 200, "{}", put.text());
    assert_eq!(
        offer(&server, &team.address, "After the device").await,
        "451"
    );
    let state = ada.get(&team.path("state")).await.ok();
    assert_eq!(state["ring"]["reason"], "device", "{state}");

    // Nothing readable of the content is kept or logged.
    let database = database_text(&server).await;
    assert!(database.contains(&team.address));
    for word in [CANARY, "After Bob"] {
        assert!(!database.contains(word), "{word}");
        for file in files_under(&server.dir.join("blobs")) {
            let bytes = std::fs::read(file).unwrap();
            assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()));
        }
        assert!(!server.log.lock().unwrap().iter().any(|l| l.contains(word)));
    }
    server.stop().await;
}

#[tokio::test]
async fn sharing_is_refused_to_outsiders_forgers_and_limited_devices() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut ada = Member::new(&server).await;
    let mut bob = Member::new(&server).await;
    let mut dave = Member::new(&server).await;
    let mut team = ready(&mut ada, "help").await;
    let (request, bob_version) = team.add_from_now(&mut ada, &bob).await;
    ada.post(&team.path("members"), request.clone()).await.ok();
    assert_eq!(offer(&server, &team.address, "Held").await, "250");

    // Another tenant, even as its own administrator, finds nothing.
    create_org(&mut dave).await;
    dave.get(&team.path("state"))
        .await
        .refused(404, "not_found");
    for what in ["ring", "members", "rekey"] {
        dave.post(&team.path(what), json!({"ops": [], "shares": []}))
            .await
            .refused(404, "not_found");
    }
    dave.post(&team.path("managers"), json!({"did": dave.did()}))
        .await
        .refused(404, "not_found");
    dave.post(
        "/api/shares",
        json!({"accountId": team.account, "shares": []}),
    )
    .await
    .refused(404, "not_found");
    dave.get(&format!("/api/grant-log/{}", team.org))
        .await
        .refused(404, "not_found");
    dave.post("/api/shared", json!({"address": team.address}))
        .await
        .refused(409, "address_taken");
    dave.post("/api/shared", json!({"address": "x@elsewhere.example"}))
        .await
        .refused(403, "domain_not_allowed");
    dave.get(&format!("/api/directory?address={}", team.address))
        .await
        .refused(404, "not_found");
    bob.get(&format!("/api/directory?address={}", ada.address))
        .await
        .refused(403, "forbidden");

    // A change needs the app's own page.
    ada.person
        .browser
        .send(
            Method::POST,
            &team.path("members"),
            &[("content-type", "application/json")],
            Some(b"{}".to_vec()),
        )
        .await
        .refused(403, "csrf");

    // A viewer is no steward: no grant, no inbound key, no share for another.
    let (put, _) = team.viewer(&bob, &dave);
    bob.post(&team.path("members"), json!({"ops": [put], "shares": []}))
        .await
        .refused(403, "forbidden");
    let published = team.ring.temporal_key();
    // The next epoch, which only a steward may publish.
    team.ring.advance();
    let next = team.ring.temporal_key();
    bob.post(
        &team.path("members"),
        json!({"ops": [], "shares": [], "inbound": bob.inbound(&team.org, &next)}),
    )
    .await
    .refused(403, "forbidden");
    // A record in a steward's name that the steward's device did not sign.
    let mut forged = ada.inbound(&team.org, &next);
    let planted_ring = GroupKeyring::new(team.account.clone());
    forged["key"] = ada.inbound(&team.org, &planted_ring.temporal_key())["key"].clone();
    ada.post(
        &team.path("members"),
        json!({"ops": [], "shares": [], "inbound": forged}),
    )
    .await
    .refused(403, "forbidden");
    // A stale record: an epoch already past, and another lineage.
    let mut other = GroupKeyring::new(team.account.clone());
    let stale = ada.inbound(&team.org, &other.temporal_key());
    ada.post(
        &team.path("members"),
        json!({"ops": [], "shares": [], "inbound": stale}),
    )
    .await
    .refused(400, "invalid_request");
    other.rekey();
    for _ in 0..5 {
        other.advance();
    }
    let ahead = ada.inbound(&team.org, &other.temporal_key());
    ada.post(
        &team.path("members"),
        json!({"ops": [], "shares": [], "inbound": ahead}),
    )
    .await
    .refused(400, "invalid_request");

    // A share a viewer makes for another is refused by the server, and, planted
    // anyway, by the recipient.
    let adas = ada.keys_of(&ada.address.clone()).await;
    let planted = GroupKeyring::new(team.account.clone()).temporal_key();
    bob.post(
        "/api/shares",
        json!({"accountId": team.account,
            "shares": shares(&bob, &planted, &adas, Some(&team.version))}),
    )
    .await
    .refused(403, "forbidden");
    let opts = ShareOpts::join(now()).with_grant(Some(team.version.clone()));
    let share = seal_share(
        &ShareKey::Container(&planted),
        &adas[0],
        &bob.sharer(),
        &opts,
    )
    .unwrap();
    let url = format!("/v1/kel/{}", bob.did());
    let bobs = state_of(&ada.get(&url).await.ok());
    let stewards = [ada.did()];
    let check = ShareCheck {
        did: &ada.person.did,
        device: &ada.device.id,
        sharer: &bobs,
        signer_history: History::ALL,
        signer_access: &Access::All,
        recipient_access: &Access::All,
        stewards: &stewards,
        now: now(),
    };
    let mut ledger = ShareLedger::default();
    assert!(open_share(&share, &ada.device.receive, &check, &mut ledger).is_err());
    // To someone without a grant, and sealed to a key that is not the device's.
    // (The epoch was never published, so shares are of the one before.)
    let key = published;
    let daves = ada.keys_of(&dave.address).await;
    ada.post(
        &team.path("members"),
        json!({"ops": [], "shares": shares(&ada, &key, &daves, Some(&bob_version))}),
    )
    .await
    .refused(403, "forbidden");
    let mut swapped = ada.keys_of(&bob.address).await;
    swapped[0].key = daves[0].key;
    swapped[0].key_id = daves[0].key_id;
    ada.post(
        &team.path("members"),
        json!({"ops": [], "shares": shares(&ada, &key, &swapped, Some(&bob_version))}),
    )
    .await
    .refused(400, "invalid_request");
    // A replay of a request's share, in a new request.
    ada.post(
        &team.path("members"),
        json!({"ops": [], "shares": request["shares"]}),
    )
    .await
    .refused(409, "share_exists");

    // Operations: a manager is the org's to make; reading is not narrowed away; a
    // lineage never goes back.
    let manager = ada.op(
        &team.org,
        OpBody::GrantPut {
            node: team.node.clone(),
            subject: Subject::did(bob.did()),
            rights: vec![READ.into(), "Mailbox.mayShare".into()],
            role: None,
            cond: None,
            base: None,
        },
    );
    let narrow = ada.op(
        &team.org,
        OpBody::GrantPut {
            node: team.node.clone(),
            subject: Subject::did(bob.did()),
            rights: vec!["Mailbox.mayAddItems".into()],
            role: None,
            cond: None,
            base: None,
        },
    );
    for op in [manager, narrow] {
        ada.post(&team.path("members"), json!({"ops": [op], "shares": []}))
            .await
            .refused(403, "forbidden");
    }
    ada.post(
        &team.path("rekey"),
        json!({"ops": [team.rekeyed(&ada, 0, RekeyReason::Shared)], "shares": [],
            "inbound": ada.inbound(&team.org, &key)}),
    )
    .await
    .refused(400, "invalid_request");
    // The org's key signs a new manager, at the administrator's request only.
    bob.post(&team.path("managers"), json!({"did": bob.did()}))
        .await
        .refused(404, "not_found");

    // Device scopes, signed by the identity's passkey. A device limited to other
    // containers gets nothing: not the mailbox, and not the person's own mail.
    let mut phone = bob.second_device(&server).await;
    assert!(!phone.session().await["accounts"][&team.account].is_null());
    let (bobs_did, phone_id, origin) = (bob.did(), phone.device.id.clone(), server.origin.clone());
    let scope = |n: u32, access: Access, signer: &LocalSigner| {
        let mut record = DeviceScope::new(&bobs_did, &phone_id, n, access, now());
        let sig = webauthn::soft_sign_message(
            signer,
            "localhost",
            &origin,
            &record.signing_message().unwrap(),
        )
        .unwrap();
        record.sigs.push(sig);
        json!({"record": record})
    };
    let elsewhere = Access::Only(BTreeSet::from(["aother".to_owned()]));
    let stranger = LocalSigner::generate(KeyType::P256);
    let unsigned = scope(1, elsewhere.clone(), &stranger);
    let limited = scope(1, elsewhere, &bob.person.passkey);
    let widened = scope(1, Access::All, &bob.person.passkey);
    bob.put("/api/device-scopes", unsigned)
        .await
        .refused(400, "refused");
    bob.put("/api/device-scopes", limited).await.ok();
    // No going back to an older or equal number.
    bob.put("/api/device-scopes", widened)
        .await
        .refused(400, "refused");
    let session = phone.session().await;
    assert_eq!(session["accounts"], json!({}), "{session}");
    assert_eq!(session["primaryAccounts"], json!({}));
    for account in [&team.account, &bob.account.clone()] {
        assert_eq!(
            phone.method_error("Email/query", account).await,
            "accountNotFound"
        );
    }
    phone
        .post("/api/trial/sample", json!({}))
        .await
        .refused(403, "device_scope");
    phone
        .get(&team.path("state"))
        .await
        .refused(404, "not_found");
    assert_eq!(phone.get("/api/shares").await.ok()["shares"], json!([]));
    let phones: Vec<Recipient> = ada
        .keys_of(&bob.address)
        .await
        .into_iter()
        .filter(|r| r.device == phone.device.id)
        .collect();
    ada.post(
        &team.path("members"),
        json!({"ops": [], "shares": shares(&ada, &key, &phones, Some(&bob_version))}),
    )
    .await
    .refused(403, "forbidden");
    // The person's own new mail is not sealed to it.
    bob.post("/api/trial/sample", json!({})).await.ok();
    let mailbox = inbox(&mut bob.person.browser, &bob.account.clone()).await;
    let account = bob.account.clone();
    let mine = list(&mut bob.person.browser, &account, &mailbox).await;
    assert_eq!(wraps(&mine[0]).len(), 3);
    let held = database_text(&server).await;
    assert!(held.contains(&phone.device.id));
    // The mailbox itself lies under the shared container: a scope naming it allows it.
    let allowed = scope(
        2,
        Access::Only(BTreeSet::from([team.account.clone()])),
        &bob.person.passkey,
    );
    bob.put("/api/device-scopes", allowed).await.ok();
    let session = phone.session().await;
    assert_eq!(session["accounts"].as_object().unwrap().len(), 1);
    assert!(!session["accounts"][&team.account].is_null());

    // An inbound record changed in the database is not sealed to.
    assert_eq!(offer(&server, &team.address, "Still taken").await, "250");
    server
        .sql(
            "UPDATE ring_inbound SET record = \
             regexp_replace(record, '\"iat\":[0-9]+', '\"iat\":1') \
             WHERE (lineage, epoch) = (SELECT lineage, epoch FROM ring LIMIT 1)",
        )
        .await;
    assert_eq!(offer(&server, &team.address, "Not taken").await, "451");

    // A limited device does not act for the organisation, whoever its owner is.
    let mut desk = ada.second_device(&server).await;
    let mut record = DeviceScope::new(
        &ada.did(),
        &desk.device.id,
        1,
        Access::Only(BTreeSet::from([team.account.clone()])),
        now(),
    );
    let sig = webauthn::soft_sign_message(
        &ada.person.passkey,
        "localhost",
        &server.origin,
        &record.signing_message().unwrap(),
    )
    .unwrap();
    record.sigs.push(sig);
    ada.put("/api/device-scopes", json!({"record": record}))
        .await
        .ok();
    desk.post(&team.path("managers"), json!({"did": dave.did()}))
        .await
        .refused(403, "device_scope");
    desk.post("/api/shared", json!({"address": "more@openworkplace.test"}))
        .await
        .refused(403, "device_scope");
    desk.post("/api/identities", json!({}))
        .await
        .refused(403, "device_scope");

    // The org signs a second manager, who may then share.
    ada.post(&team.path("managers"), json!({"did": bob.did()}))
        .await
        .ok();
    let state = bob.get(&team.path("state")).await.ok();
    assert_eq!(state["steward"], true);
    server.stop().await;
}

#[tokio::test]
async fn sending_is_delegated_by_a_grant_and_withdrawn_even_from_the_queue() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut ada = Member::new(&server).await;
    let mut bob = Member::new(&server).await;
    let mut eve = Member::new(&server).await;
    let team = ready(&mut ada, "sales").await;
    // A mailbox with no ring: mail to it waits in the queue.
    let unready = create_shared(&mut ada, "later").await;

    // Ada's own address goes into the log: the organisation makes a container she
    // owns, and she creates the identity in it. Then she delegates it.
    let nodes = ada.post("/api/identities", json!({})).await.ok();
    let wanted = &nodes["identities"][0];
    assert_eq!(wanted["created"], false);
    let mine: NodeRef = serde_json::from_value(wanted["node"].clone()).unwrap();
    let parent: NodeRef = serde_json::from_value(wanted["parent"].clone()).unwrap();
    let create = |by: &Member, node: &NodeRef| {
        by.op(
            &team.org,
            OpBody::NodeCreate {
                node: node.clone(),
                parent: parent.clone(),
                owner: None,
            },
        )
    };
    // Only the node of an own address, and only by its owner.
    let other = openworkplace_types::shared::identity_node(&bob.address.parse().unwrap());
    let wrong = create(&ada, &other);
    ada.post("/api/identities", json!({"ops": [wrong]}))
        .await
        .refused(400, "invalid_request");
    let theirs = create(&eve, &mine);
    ada.post("/api/identities", json!({"ops": [theirs]}))
        .await
        .refused(403, "forbidden");
    let made = create(&ada, &mine);
    let done = ada
        .post("/api/identities", json!({"ops": [made]}))
        .await
        .ok();
    assert_eq!(done["identities"][0]["created"], true);
    eve.post("/api/identities", json!({}))
        .await
        .refused(409, "no_org");
    let grant = |by: &Member, node: &NodeRef, to: &str, right: &str| {
        by.op(
            &team.org,
            OpBody::GrantPut {
                node: node.clone(),
                subject: Subject::did(to),
                rights: vec![right.into()],
                role: None,
                cond: None,
                base: None,
            },
        )
    };
    let revoke = |by: &Member, node: &NodeRef, to: &str| {
        by.op(
            &team.org,
            OpBody::GrantRevoke {
                node: node.clone(),
                subject: Subject::did(to),
            },
        )
    };
    // Nobody delegates what is not theirs.
    let stolen = grant(&eve, &mine, &eve.did(), "Identity.maySendAs");
    eve.post("/api/grants", json!({"ops": [stolen]}))
        .await
        .refused(403, "forbidden");

    let from = ada.address.clone();
    let account = ada.account.clone();
    let message = |from: &str, sender: Option<&str>, to: &str| {
        let sender = sender.map_or(String::new(), |s| format!("Sender: <{s}>\r\n"));
        format!("From: <{from}>\r\n{sender}To: <{to}>\r\nSubject: {CANARY}\r\n\r\nHello.\r\n")
    };
    assert!(bob.session().await["accounts"][&account].is_null());
    assert_eq!(
        upload(&mut bob.person.browser, &account, "x").await.status,
        404
    );

    let send_as = grant(&ada, &mine, &bob.did(), "Identity.maySendAs");
    ada.post("/api/grants", json!({"ops": [send_as]}))
        .await
        .ok();
    let session = bob.session().await;
    let listed = &session["accounts"][&account];
    assert!(
        !listed["accountCapabilities"][SUBMISSION].is_null(),
        "{session}"
    );
    assert!(listed["accountCapabilities"][SEALED].is_null());
    assert_eq!(
        bob.method_error("Email/query", &account).await,
        "accountNotSupportedByMethod"
    );
    let found = submission(
        &mut bob.person.browser,
        json!([["Identity/get", {"accountId": account}, "i"]]),
    )
    .await;
    let identities = found["methodResponses"][0][1]["list"].as_array().unwrap();
    assert_eq!(identities.len(), 1);
    assert_eq!(identities[0]["email"], from.as_str());
    let identity = identities[0]["id"].clone();

    // Send-as writes only the identity.
    let blob = upload(
        &mut bob.person.browser,
        &account,
        &message(&from, None, &eve.address),
    )
    .await;
    assert_eq!(blob.status, 201, "{}", blob.text());
    let sent = submit(
        &mut bob.person.browser,
        &account,
        &identity,
        &blob.json()["blobId"],
    )
    .await;
    let id = sent["created"]["c1"]["id"].clone();
    assert!(id.is_string(), "{sent}");
    settled(&mut bob.person.browser, &account, &id).await;
    // The copy is Ada's, sealed to her devices; Ada sees it, and the delegate only
    // their own submissions.
    let box_ = mailbox_of(&mut ada.person.browser, &account, "sent").await;
    let copies = list(&mut ada.person.browser, &account, &box_).await;
    assert_eq!(copies.len(), 1);
    let text = read(&mut ada.person.browser, &ada.device, &account, &copies[0]).await;
    assert!(text.contains(&format!("From: <{from}>")) && !text.contains("Sender:"));

    // Naming oneself in Sender is on-behalf, which this grant is not.
    let try_send = async |bob: &mut Member, text: String| {
        let blob = upload(&mut bob.person.browser, &account, &text).await;
        submit(
            &mut bob.person.browser,
            &account,
            &identity,
            &blob.json()["blobId"],
        )
        .await
    };
    let on_behalf_message = message(&from, Some(&bob.address), &eve.address);
    let reply = try_send(&mut bob, on_behalf_message.clone()).await;
    assert_eq!(
        reply["notCreated"]["c1"]["type"], "forbiddenFrom",
        "{reply}"
    );
    // With on-behalf alone: only with Sender naming the delegate.
    let on_behalf = grant(&ada, &mine, &bob.did(), "Identity.maySendOnBehalf");
    ada.post("/api/grants", json!({"ops": [on_behalf]}))
        .await
        .ok();
    let reply = try_send(&mut bob, message(&from, None, &eve.address)).await;
    assert_eq!(
        reply["notCreated"]["c1"]["type"], "forbiddenFrom",
        "{reply}"
    );
    let reply = try_send(&mut bob, message(&from, Some(&eve.address), &eve.address)).await;
    assert_eq!(
        reply["notCreated"]["c1"]["type"], "forbiddenFrom",
        "{reply}"
    );
    let reply = try_send(&mut bob, on_behalf_message).await;
    assert!(reply["created"]["c1"].is_object(), "{reply}");

    // A queued message is checked again: withdrawn, it is not sent.
    let bobs = bob.address.clone();
    let queued = try_send(&mut bob, message(&from, Some(&bobs), &unready.address)).await;
    let queued = queued["created"]["c1"]["id"].clone();
    assert!(queued.is_string());
    let get = json!({"accountId": account, "ids": [queued]});
    for _ in 0..100 {
        let found = submission(
            &mut bob.person.browser,
            json!([["EmailSubmission/get", get.clone(), "g"]]),
        )
        .await;
        let one = &found["methodResponses"][0][1]["list"][0];
        if one["sealedDelivery"][&unready.address]["attempts"].as_u64() >= Some(1) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let withdraw = revoke(&ada, &mine, &bob.did());
    ada.post("/api/grants", json!({"ops": [withdraw]}))
        .await
        .ok();
    assert!(bob.session().await["accounts"][&account].is_null());
    server
        .sql("UPDATE delivery SET next_attempt = clock_timestamp() WHERE state = 'queued'")
        .await;
    let found = {
        let mut found = Value::Null;
        for _ in 0..150 {
            let reply = submission(
                &mut ada.person.browser,
                json!([["EmailSubmission/get", get.clone(), "g"]]),
            )
            .await;
            found = reply["methodResponses"][0][1]["list"][0].clone();
            if found["deliveryStatus"][&unready.address]["delivered"] == "no" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        found
    };
    let status = &found["deliveryStatus"][&unready.address];
    assert_eq!(status["delivered"], "no", "{found}");
    assert!(
        status["smtpReply"]
            .as_str()
            .unwrap()
            .starts_with("550 5.7.1")
    );

    // A shared identity: its manager sends as it; the copy is the mailbox's.
    let found = submission(
        &mut ada.person.browser,
        json!([["Identity/get", {"accountId": team.account}, "i"]]),
    )
    .await;
    let shared_identity = found["methodResponses"][0][1]["list"][0]["id"].clone();
    assert!(shared_identity.is_string(), "{found}");
    let blob = upload(
        &mut ada.person.browser,
        &team.account,
        &message(&team.address, None, &eve.address),
    )
    .await;
    let sent = submit(
        &mut ada.person.browser,
        &team.account,
        &shared_identity,
        &blob.json()["blobId"],
    )
    .await;
    let id = sent["created"]["c1"]["id"].clone();
    assert!(id.is_string(), "{sent}");
    settled(&mut ada.person.browser, &team.account, &id).await;
    let keys = ada.open_shares(&team.account, &[]).await;
    let sent_box = mailbox_of(&mut ada.person.browser, &team.account, "sent").await;
    let copies = list(&mut ada.person.browser, &team.account, &sent_box).await;
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0]["sealed"]["ring"]["lineage"], 0);
    assert_eq!(wraps(&copies[0]).len(), 3);
    assert!(!keys.is_empty());
    // Someone with no grant on it cannot, and a viewer's grant alone gives none.
    assert_eq!(
        upload(&mut bob.person.browser, &team.account, "x")
            .await
            .status,
        404
    );
    let shared_grant = grant(&ada, &team.identity, &bob.did(), "Identity.maySendAs");
    ada.post("/api/grants", json!({"ops": [shared_grant]}))
        .await
        .ok();
    assert_eq!(
        upload(&mut bob.person.browser, &team.account, "x")
            .await
            .status,
        201
    );
    assert_eq!(
        bob.method_error("Email/query", &team.account).await,
        "accountNotSupportedByMethod"
    );

    // Grants may expire. A delegation ends by itself, and a reader's expiry makes a new
    // key due as a revocation does.
    let soon = |node: &NodeRef, right: &str| {
        ada.op(
            &team.org,
            OpBody::GrantPut {
                node: node.clone(),
                subject: Subject::did(eve.did()),
                rights: vec![right.into()],
                role: None,
                cond: Some(Cond {
                    exp: Some(now() + 4),
                    ..Cond::default()
                }),
                base: None,
            },
        )
    };
    let send = soon(&team.identity, "Identity.maySendAs");
    let read = soon(&team.node, READ);
    let version = read["id"].as_str().unwrap().to_owned();
    ada.post("/api/grants", json!({"ops": [send]})).await.ok();
    let theirs = ada.keys_of(&eve.address).await;
    let key = team.ring.temporal_key();
    let offered = shares(&ada, &key, &theirs, Some(&version));
    ada.post(
        &team.path("members"),
        json!({"ops": [read], "shares": offered}),
    )
    .await
    .ok();
    assert!(!eve.session().await["accounts"][&team.account].is_null());
    assert_eq!(offer(&server, &team.address, "In time").await, "250");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(eve.session().await["accounts"][&team.account].is_null());
    assert_eq!(offer(&server, &team.address, "Too late").await, "451");
    server.stop().await;
}

#[tokio::test]
async fn a_new_member_may_be_given_history_since_a_time() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut ada = Member::new(&server).await;
    let mut dave = Member::new(&server).await;
    let mut team = ready(&mut ada, "since").await;
    assert_eq!(offer(&server, &team.address, "Oldest").await, "250");
    // Two more epochs, as a steward's client starts now and then, with mail in each.
    let mut from = None;
    for subject in ["Middle", "Newest"] {
        tokio::time::sleep(Duration::from_millis(1100)).await;
        team.ring.advance();
        let inbound = ada.inbound(&team.org, &team.ring.temporal_key());
        let state = ada
            .post(&team.path("members"), json!({"inbound": inbound}))
            .await
            .ok();
        if from.is_none() {
            let published = state["inbound"][1]["publishedAt"].as_i64().unwrap();
            from = Some((published, team.ring.temporal_key()));
        }
        assert_eq!(offer(&server, &team.address, subject).await, "250");
    }
    let (since, first) = from.unwrap();
    let (put, version) = team.viewer(&ada, &dave);
    let theirs = ada.keys_of(&dave.address).await;
    let mut offered = shares(&ada, &team.ring.temporal_key(), &theirs, Some(&version));
    for r in &theirs {
        let opts =
            ShareOpts::history(History::recent(since), now()).with_grant(Some(version.clone()));
        let share = seal_share(&ShareKey::Container(&first), r, &ada.sharer(), &opts).unwrap();
        let mut upload = upload_of(&share, r, "history", &first, Some(&version));
        upload["since"] = json!(since);
        offered.push(upload);
    }
    let attach = team.attach(&ada, &dave, &version);
    ada.post(
        &team.path("members"),
        json!({"ops": [put, attach], "shares": offered}),
    )
    .await
    .ok();
    let keys = dave.open_shares(&team.account, &[&ada]).await;
    assert_eq!(
        dave.subjects(&team.account, &keys).await,
        [Some("Newest".into()), Some("Middle".into()), None]
    );
    server.stop().await;
}

/// What a browser keeps and reads, all through the client's own code
/// (`openworkplace_types::sharing`).
impl Member {
    async fn log(&mut self, org: &str) -> openworkplace_types::grants::Replica {
        let log: GrantLog =
            serde_json::from_value(self.get(&format!("/api/grant-log/{org}")).await.ok()).unwrap();
        sharing::follow(&log, org, None, now()).unwrap()
    }

    /// The keys of someone the log names, as a sharer looks them up.
    async fn by_did(&mut self, did: &str) -> Keys {
        serde_json::from_value(self.get(&format!("/api/directory?did={did}")).await.ok()).unwrap()
    }

    /// Accept every new share into `held`, as the client does, with the scope records
    /// the server gives beside them.
    async fn take(&mut self, team: &Shared, held: &mut Keyring) {
        let listed = self.get("/api/shares").await.ok();
        assert!(
            listed.as_object().unwrap().contains_key("deviceScope"),
            "{listed}"
        );
        let replica = self.log(&team.org).await;
        let stewards = sharing::stewards(&replica, &team.node, now());
        for share in listed["shares"].as_array().unwrap() {
            assert!(share.as_object().unwrap().contains_key("uploaderScope"));
            let bytes = decoded(&share["share"]);
            if held.accepted(&bytes) {
                continue;
            }
            let from = share["uploader"]["did"].as_str().unwrap();
            let log = self.get(&format!("/v1/kel/{from}")).await.ok();
            let sharer = state_of(&log);
            let check = ShareCheck {
                did: &self.person.did,
                device: &self.device.id,
                sharer: &sharer,
                signer_history: History::ALL,
                signer_access: &Access::All,
                recipient_access: &Access::All,
                stewards: &stewards,
                now: now(),
            };
            let account = team.account.parse().unwrap();
            held.accept(
                account,
                &bytes,
                std::slice::from_ref(&self.device.receive),
                &check,
            )
            .unwrap();
        }
    }

    /// Which of a shared inbox's messages `held` reaches, newest first.
    async fn reached(&mut self, account: &str, held: &Keyring) -> Vec<bool> {
        let mailbox = inbox(&mut self.person.browser, account).await;
        list(&mut self.person.browser, account, &mailbox)
            .await
            .iter()
            .map(|email| {
                let ring = &email["sealed"]["ring"];
                let lineage = u32::try_from(ring["lineage"].as_u64().unwrap()).unwrap();
                let epoch = ring["epoch"].as_u64().unwrap();
                held.reach(account, lineage, epoch) == Reach::Open
            })
            .collect()
    }

    /// Add `to` with the history asked for, as the client does.
    async fn adds(&mut self, team: &Shared, held: &mut Keyring, to: &Member, past: Past) {
        self.take(team, held).await;
        let state = self.get(&team.path("state")).await.ok();
        let published: Vec<Published> = serde_json::from_value(state["inbound"].clone()).unwrap();
        let replica = self.log(&team.org).await;
        let found: Keys = serde_json::from_value(
            self.get(&format!("/api/directory?address={}", to.address))
                .await
                .ok(),
        )
        .unwrap();
        let recipients = found
            .recipients(&to.did(), &replica, &team.node, now())
            .unwrap();
        let change = self
            .signing()
            .add_member(
                held,
                &AddMember {
                    org: &team.org,
                    mailbox: MailboxKeys {
                        account: team.account.parse().unwrap(),
                        current: (
                            u32::try_from(state["ring"]["lineage"].as_u64().unwrap()).unwrap(),
                            state["ring"]["epoch"].as_u64().unwrap(),
                        ),
                        published: &published,
                        fresh: None,
                    },
                    member: &to.did(),
                    role: "viewer",
                    version: None,
                    send: Some((team.identity.clone(), vec!["Identity.maySendAs".into()])),
                    past,
                    to: &recipients,
                },
            )
            .unwrap();
        self.post(&team.path("members"), serde_json::to_value(change).unwrap())
            .await
            .ok();
        self.take(team, held).await;
    }
}

#[tokio::test]
async fn the_clients_own_steps_share_remove_and_rekey() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut ada = Member::new(&server).await;
    let mut bob = Member::new(&server).await;
    let mut carol = Member::new(&server).await;
    let team = ready(&mut ada, "desk").await;
    let (mut adas, mut bobs, mut carols) =
        (Keyring::default(), Keyring::default(), Keyring::default());
    assert_eq!(offer(&server, &team.address, "Old").await, "250");

    // Keys by identity are for those who share something that identity is named on.
    ada.get(&format!("/api/directory?did={}", bob.did()))
        .await
        .refused(404, "not_found");
    ada.adds(&team, &mut adas, &bob, Past::Nothing).await;
    ada.adds(&team, &mut adas, &carol, Past::Since(now() - 3600))
        .await;
    assert_eq!(offer(&server, &team.address, "New").await, "250");
    bob.take(&team, &mut bobs).await;
    carol.take(&team, &mut carols).await;
    assert_eq!(bob.reached(&team.account, &bobs).await, [true, false]);
    assert_eq!(carol.reached(&team.account, &carols).await, [true, true]);
    assert_eq!(
        ada.by_did(&bob.did()).await.did,
        bob.did(),
        "a steward is given a reader's keys"
    );
    bob.get(&format!("/api/directory?did={}", ada.did()))
        .await
        .refused(403, "forbidden");

    // What an identity may do as the address is said with the identity.
    let found = submission(
        &mut bob.person.browser,
        json!([["Identity/get", {"accountId": team.account}, "i"]]),
    )
    .await;
    assert_eq!(
        found["methodResponses"][0][1]["list"][0]["sealedRights"],
        json!(["maySendAs"]),
        "{found}"
    );

    // Bob goes, with a new lineage for those who remain.
    let replica = ada.log(&team.org).await;
    let mut readers = Vec::new();
    for grant in sharing::grants_on(&replica, &team.node, now()) {
        if grant.did == bob.did() {
            continue;
        }
        let recipients = ada
            .by_did(&grant.did)
            .await
            .recipients(&grant.did, &replica, &team.node, now())
            .unwrap();
        readers.push(Reader {
            version: grant.version,
            recipients,
        });
    }
    let me = ada.signing();
    let revoke = vec![
        me.revoke(&team.org, team.node.clone(), &bob.did()).unwrap(),
        me.revoke(&team.org, team.identity.clone(), &bob.did())
            .unwrap(),
    ];
    let change = me
        .rekey(
            &team.org,
            team.account.parse().unwrap(),
            1,
            RekeyReason::Revoked,
            revoke,
            &readers,
        )
        .unwrap();
    ada.post(&team.path("rekey"), serde_json::to_value(change).unwrap())
        .await
        .ok();
    assert_eq!(offer(&server, &team.address, "Without Bob").await, "250");
    carol.take(&team, &mut carols).await;
    assert_eq!(
        carol.reached(&team.account, &carols).await,
        [true, true, true]
    );
    assert_eq!(bobs.reach(&team.account, 1, 0), Reach::Waiting);
    // A log shorter than one seen is refused.
    let log: GrantLog =
        serde_json::from_value(ada.get(&format!("/api/grant-log/{}", team.org)).await.ok())
            .unwrap();
    let replica = sharing::follow(&log, &team.org, None, now()).unwrap();
    let mut head = sharing::head_of(&replica).unwrap();
    head.seq += 1;
    assert!(sharing::follow(&log, &team.org, Some(&head), now()).is_err());
    server.stop().await;
}
