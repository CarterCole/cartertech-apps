//! The web app over HTTP, as a browser uses it: sign up on the embedded hub with a
//! software passkey, sign in, join a software device, register its receive key, bind
//! the session, receive mail, list it and open it with the device's key. Runs with the
//! feature `embedded-hub` when `OPENWORKPLACE_TEST_DATABASE_URL` is set
//! (`scripts/test-db.sh`).

#![cfg(feature = "embedded-hub")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "../../openworkplace-store/tests/support/mod.rs"]
mod support;

mod hardening;
mod shared;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use data_encoding::BASE64URL_NOPAD;
use kith_core::kel::{Event, EventBody, next_event, verify_log};
use kith_core::keys::{KeyType, LocalSigner, VerifyOptions};
use kith_core::webauthn;
use openworkplace_types::mail::{Document, Summary};
use openworkplace_types::meta::ObjectWrap;
use openworkplace_types::seal::{self, PartKind};
use openworkplace_types::vault::rkey::{ReceiveKey, Window};
use openworkplace_types::vault::{ExchangeKey, encode_xkey};
use openworkplace_types::{AccountId, BlobId, ObjectId};
use reqwest::header::HeaderMap;
use reqwest::{Client, Method, redirect};
use serde_bytes::ByteBuf;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::{Scratch, execute};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

const SEALED: &str = "https://apps.cartercole.net/ns/jmap/sealed";
const CORE: &str = "urn:ietf:params:jmap:core";
const SUBMISSION: &str = "https://apps.cartercole.net/ns/jmap/sealed/submission";
const CANARY: &str = "zebraquartz7319canary";

// ------------------------------------------------------------------ the server

struct Server {
    child: Child,
    db: Option<Scratch>,
    dir: PathBuf,
    origin: String,
    smtp: SocketAddr,
    /// What it logged after it started listening.
    log: Arc<Mutex<Vec<String>>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Server {
    /// A migrated database and a server on it, or `None` without a test database.
    async fn start(trial: bool) -> Option<Server> {
        Server::start_with(trial, true).await
    }

    /// With or without the outbound key, which is what offers submission.
    async fn start_with(trial: bool, outbound: bool) -> Option<Server> {
        // Open sign-up, so that a test can make people without invitations.
        let open = [("OPENWORKPLACE_SIGNUP", "open")];
        Server::start_env(trial, outbound, &open).await
    }

    /// With further settings; sign-up is as the server chooses unless they say.
    async fn start_env(trial: bool, outbound: bool, settings: &[(&str, &str)]) -> Option<Server> {
        let db = Scratch::migrated("web").await?;
        let dir = std::env::temp_dir().join(format!("ow-web-{}", db.name));
        std::fs::create_dir_all(dir.join("web")).unwrap();
        std::fs::write(dir.join("web/index.html"), "<p>the client</p>").unwrap();
        std::fs::write(dir.join("database-url"), &db.app_url).unwrap();
        std::fs::write(dir.join("binding-key"), "ab".repeat(32)).unwrap();
        std::fs::write(dir.join("outbound-key"), "cd".repeat(32)).unwrap();
        // The issuer names the port, so it is chosen before the server starts, and
        // another process may take it in between: then another is chosen.
        let mut tries = 0;
        let (child, log, seen, origin, smtp) = loop {
            tries += 1;
            let port = TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap()
                .port();
            let origin = format!("http://localhost:{port}");
            let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
            let mut command = Command::new(env!("CARGO_BIN_EXE_openworkplace"));
            command
                .arg("serve")
                .env_clear()
                .env("OPENWORKPLACE_DATABASE_URL_FILE", path("database-url"))
                .env("OPENWORKPLACE_BINDING_KEY_FILE", path("binding-key"))
                .env("OPENWORKPLACE_BLOB_DIR", path("blobs"))
                .env("OPENWORKPLACE_SMTP_LISTEN", "127.0.0.1:0")
                .env("OPENWORKPLACE_SMTP_AUTH", "none")
                .env("OPENWORKPLACE_APP_LISTEN", format!("127.0.0.1:{port}"))
                .env("OPENWORKPLACE_PUBLIC_URL", &origin)
                .env("OPENWORKPLACE_WEB_DIR", path("web"))
                .env("OPENWORKPLACE_HUB_DATA_DIR", path("hub"))
                .env("OPENWORKPLACE_TRIAL", trial.to_string())
                // A revocation is seen within half of this.
                .env("OPENWORKPLACE_KEY_LOG_MAX_AGE_SECS", "2")
                .env("RUST_LOG", "debug")
                .stderr(Stdio::piped());
            if outbound {
                command.env("OPENWORKPLACE_OUTBOUND_KEY_FILE", path("outbound-key"));
            }
            command.envs(settings.iter().copied());
            let mut child = command.spawn().unwrap();
            let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
            let mut seen = Vec::new();
            let smtp = loop {
                let Some(line) = log.next() else {
                    break None;
                };
                let line = line.unwrap();
                if let Some((_, rest)) = line.split_once(" smtp=") {
                    break Some(rest.split(' ').next().unwrap().parse().unwrap());
                }
                seen.push(line);
            };
            if let Some(smtp) = smtp {
                break (child, log, seen, origin, smtp);
            }
            let _ = child.wait();
            let taken = seen.iter().any(|l| l.contains("Address already in use"));
            assert!(taken && tries < 5, "the server stopped: {seen:#?}");
        };
        // Keep reading, so the server never blocks on a full pipe.
        let kept = Arc::new(Mutex::new(seen));
        let keeping = kept.clone();
        std::thread::spawn(move || {
            log.for_each(|line| keeping.lock().unwrap().extend(line.ok()));
        });
        Some(Server {
            child,
            db: Some(db),
            dir,
            origin,
            smtp,
            log: kept,
        })
    }

    async fn sql(&self, statements: &str) -> u64 {
        execute(&self.db.as_ref().unwrap().url, statements)
            .await
            .unwrap()
    }

    async fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.db.take().unwrap().drop().await;
    }

    /// Send a message over SMTP, as another server does.
    async fn mail(&self, to: &str, subject: &str) {
        let stream = tokio::net::TcpStream::connect(self.smtp).await.unwrap();
        let (read, mut write) = stream.into_split();
        let mut replies = tokio::io::BufReader::new(read).lines();
        let mut expect = async |code: &str| loop {
            let line = replies.next_line().await.unwrap().unwrap();
            if line.as_bytes().get(3) != Some(&b'-') {
                assert!(line.starts_with(code), "{line}");
                break;
            }
        };
        expect("220").await;
        for (command, code) in [
            ("EHLO client.example.com".to_owned(), "250"),
            ("MAIL FROM:<sender@sender.example>".to_owned(), "250"),
            (format!("RCPT TO:<{to}>"), "250"),
            ("DATA".to_owned(), "354"),
        ] {
            write
                .write_all(format!("{command}\r\n").as_bytes())
                .await
                .unwrap();
            expect(code).await;
        }
        let message = format!(
            "From: Sender <sender@sender.example>\r\nTo: <{to}>\r\nSubject: {subject}\r\n\
             Date: Fri, 27 Nov 2026 10:00:00 +0000\r\n\
             Message-ID: <one@sender.example>\r\n\r\nHello over SMTP.\r\n.\r\n"
        );
        write.write_all(message.as_bytes()).await.unwrap();
        expect("250").await;
    }
}

// ------------------------------------------------------------------ a browser

struct Reply {
    status: u16,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|_| panic!("{}: {}", self.status, self.text()))
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |v| v.to_str().unwrap())
    }

    fn ok(self) -> Value {
        assert_eq!(self.status, 200, "{}", self.text());
        self.json()
    }

    /// A refusal with this status and problem code.
    fn refused(&self, status: u16, code: &str) {
        assert_eq!(self.status, status, "{}", self.text());
        assert_eq!(self.json()["code"], code, "{}", self.text());
    }
}

/// A browser: its cookies, and what it says about where a request comes from.
#[derive(Clone)]
struct Browser {
    http: Client,
    origin: String,
    cookies: BTreeMap<String, String>,
}

impl Browser {
    fn new(server: &Server) -> Browser {
        Browser {
            http: Client::builder()
                .redirect(redirect::Policy::none())
                .no_proxy()
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap(),
            origin: server.origin.clone(),
            cookies: BTreeMap::new(),
        }
    }

    async fn send(
        &mut self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Reply {
        let url = if path.starts_with("http") {
            path.to_owned()
        } else {
            format!("{}{path}", self.origin)
        };
        let mut request = self.http.request(method, url);
        if !self.cookies.is_empty() {
            let cookies: Vec<String> = self
                .cookies
                .iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect();
            request = request.header("cookie", cookies.join("; "));
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(body) = body {
            request = request.body(body);
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        for set in headers.get_all("set-cookie") {
            let set = set.to_str().unwrap();
            let (name, value) = set.split(';').next().unwrap().split_once('=').unwrap();
            if set.contains("Max-Age=0") {
                self.cookies.remove(name);
            } else {
                self.cookies.insert(name.to_owned(), value.to_owned());
            }
        }
        let body = response.bytes().await.unwrap().to_vec();
        Reply {
            status,
            headers,
            body,
        }
    }

    async fn get(&mut self, path: &str) -> Reply {
        self.send(Method::GET, path, &[], None).await
    }

    /// A POST of JSON from the app's own page.
    async fn post(&mut self, path: &str, body: &Value) -> Reply {
        let origin = self.origin.clone();
        self.send(
            Method::POST,
            path,
            &[
                ("content-type", "application/json"),
                ("x-openworkplace-request", "1"),
                ("sec-fetch-site", "same-origin"),
                ("origin", &origin),
            ],
            Some(body.to_string().into_bytes()),
        )
        .await
    }

    async fn jmap(&mut self, calls: Value) -> Vec<Value> {
        let reply = self
            .post(
                "/jmap/api",
                &json!({"using": [CORE, SEALED], "methodCalls": calls}),
            )
            .await
            .ok();
        reply["methodResponses"].as_array().unwrap().clone()
    }
}

// ------------------------------------------------------------------ a person

/// An identity made on the hub's sign-up page, and the browser that made it.
struct Person {
    browser: Browser,
    passkey: LocalSigner,
    handle: String,
    did: String,
}

/// A software device with its signing key and receive key.
struct Device {
    id: String,
    signer: LocalSigner,
    receive: ExchangeKey,
}

fn now() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

/// The data a hub page embeds.
fn page_data(html: &str) -> Value {
    let tag = r#"<script id="kith-data" type="application/json">"#;
    let start = html.find(tag).unwrap() + tag.len();
    let end = start + html[start..].find("</script>").unwrap();
    serde_json::from_str(&html[start..end]).unwrap()
}

/// A passkey's answer to `message`, as a browser sends it.
fn assertion(passkey: &LocalSigner, origin: &str, message: &str) -> Value {
    let (data, signature) = webauthn::soft_assert(
        &passkey.secret,
        "localhost",
        origin,
        &Sha256::digest(message.as_bytes()),
        true,
        1,
    )
    .unwrap();
    json!({
        "authenticator_data": data.authenticator_data,
        "client_data_json": data.client_data_json,
        "signature": BASE64URL_NOPAD.encode(&signature),
    })
}

impl Person {
    async fn sign_up(server: &Server) -> Person {
        Person::sign_up_with(server, Browser::new(server)).await
    }

    async fn sign_up_with(server: &Server, mut browser: Browser) -> Person {
        let passkey = LocalSigner::generate(KeyType::P256);
        let recovery = LocalSigner::generate(KeyType::P256);
        let begun = browser.post("/v1/signup", &json!({})).await.ok();
        let id = begun["id"].as_str().unwrap();
        let proposed = browser
            .post(
                &format!("/v1/signup/{id}/key"),
                &json!({"key": passkey.id, "recovery_key": recovery.id}),
            )
            .await
            .ok();
        let sig = webauthn::soft_sign_message(
            &passkey,
            "localhost",
            &server.origin,
            proposed["message"].as_str().unwrap().as_bytes(),
        )
        .unwrap();
        let done = browser
            .post(&format!("/v1/signup/{id}/sig"), &json!({"sig": sig}))
            .await
            .ok();
        Person {
            browser,
            passkey,
            handle: begun["handle"].as_str().unwrap().to_owned(),
            did: done["did"].as_str().unwrap().to_owned(),
        }
    }

    /// Go through sign-in up to the hub's redirect back to the app.
    async fn authorize(&self, browser: &mut Browser) -> String {
        let leave = browser.get("/auth/login").await;
        assert_eq!(leave.status, 303);
        let to = leave.header("location").to_owned();
        assert!(to.starts_with(&format!("{}/oauth/authorize?", browser.origin)));
        assert!(to.contains("code_challenge_method=S256") && to.contains("state="));
        let page = browser.get(&to).await;
        // A browser already signed in at the hub is sent straight back.
        if page.status == 303 {
            return page.header("location").to_owned();
        }
        assert_eq!(page.status, 200, "{}", page.text());
        let data = page_data(&page.text());
        let mut factor = assertion(
            &self.passkey,
            &browser.origin,
            data["message"].as_str().unwrap(),
        );
        factor["type"] = json!("webauthn");
        let login = browser
            .post(
                "/oauth/login",
                &json!({
                    "request_id": data["request_id"],
                    "challenge_id": data["challenge_id"],
                    "did": self.handle,
                    "factors": [factor],
                }),
            )
            .await
            .ok();
        login["redirect"].as_str().unwrap().to_owned()
    }

    /// Sign this browser in to the app.
    async fn sign_in(&self, browser: &mut Browser) {
        let back = self.authorize(browser).await;
        let done = browser.get(&back).await;
        assert_eq!(done.status, 303, "{}", done.text());
        assert_eq!(done.header("location"), "/");
        let cookie = done
            .headers
            .get_all("set-cookie")
            .iter()
            .map(|v| v.to_str().unwrap())
            .find(|v| v.starts_with("ow_session="))
            .unwrap();
        for attribute in ["HttpOnly", "SameSite=Strict", "Path=/", "Max-Age=43200"] {
            assert!(cookie.contains(attribute), "{cookie}");
        }
        // Plain http, for localhost: `Secure` is for https.
        assert!(!cookie.contains("Secure"));
        assert!(!browser.cookies.contains_key("ow_login"));
    }

    /// Join a new software device through the hub (spec 7.13).
    async fn join(&mut self) -> Device {
        let signer = LocalSigner::generate(KeyType::Ed25519);
        let receive = ExchangeKey::generate();
        let public = openworkplace_types::vault::hpke::X25519Secret::public(&receive);
        let opened = self
            .browser
            .post(
                "/v1/join",
                &json!({"device": {
                    "key": signer.id, "xkey": encode_xkey(&public), "name": "test browser",
                    "kind": "software", "aal": 1,
                }}),
            )
            .await
            .ok();
        let request = format!("/v1/join/{}", opened["id"].as_str().unwrap());
        let claimed = self
            .browser
            .post(&format!("{request}/claim"), &json!({}))
            .await
            .ok();
        assert_eq!(claimed["did"], self.did.as_str());
        let message = claimed["message"].as_str().unwrap();
        // The device checks that the message is the event's before it signs.
        let event: Event = serde_json::from_value(claimed["event"].clone()).unwrap();
        assert_eq!(event.signing_message().unwrap(), message.as_bytes());
        let proof = signer.sign(message.as_bytes()).unwrap();
        self.browser
            .post(&format!("{request}/pop"), &json!({"sig": proof}))
            .await
            .ok();
        let approval = assertion(&self.passkey, &self.browser.origin, message);
        let done = self
            .browser
            .post(
                &format!("{request}/approve"),
                &json!({"webauthn": approval}),
            )
            .await
            .ok();
        assert_eq!(done["state"], "done", "{done}");
        Device {
            id: done["device"]["id"].as_str().unwrap().to_owned(),
            signer,
            receive,
        }
    }

    fn record(&self, device: &Device) -> ReceiveKey {
        let public = openworkplace_types::vault::hpke::X25519Secret::public(&device.receive);
        ReceiveKey::next(
            &self.did,
            &device.id,
            None,
            encode_xkey(&public),
            now() - 60,
            now() + 86_400,
            Window::All,
        )
        .unwrap()
        .sign(&device.signer)
        .unwrap()
    }
}

/// The binding message, built as `docs/web-api.md` says.
fn binding(origin: &str, account: &str, did: &str, device: &str, nonce: &str) -> String {
    format!(
        "openworkplace device binding v1\norigin: {origin}\naccount: {account}\ndid: {did}\n\
         device: {device}\nnonce: {nonce}"
    )
}

/// Ask for a nonce and send `signer`'s signature over it for device `id`.
async fn bind_as(browser: &mut Browser, id: &str, signer: &LocalSigner) -> Reply {
    let session = browser.get("/api/session").await.ok();
    let nonce = browser.post("/api/session/nonce", &json!({})).await.ok();
    let message = binding(
        &browser.origin,
        session["accountId"].as_str().unwrap(),
        session["did"].as_str().unwrap(),
        id,
        nonce["nonce"].as_str().unwrap(),
    );
    let signature = signer.sign(message.as_bytes()).unwrap();
    browser
        .post(
            "/api/session/device",
            &json!({"deviceId": id, "signature": signature}),
        )
        .await
}

/// Join a device, register its key and bind this person's session to it.
async fn enrol(person: &mut Person) -> Device {
    let device = person.join().await;
    let record = person.record(&device);
    let added = person
        .browser
        .post("/api/keys/receive", &json!({"records": [record]}))
        .await
        .ok();
    assert_eq!(added["added"], 1);
    let bound = bind_as(&mut person.browser, &device.id, &device.signer)
        .await
        .ok();
    assert_eq!(bound["deviceId"], device.id.as_str());
    device
}

// ------------------------------------------------------------------ opening mail

fn decoded(value: &Value) -> Vec<u8> {
    BASE64URL_NOPAD
        .decode(value.as_str().unwrap().as_bytes())
        .unwrap()
}

fn object(value: &Value) -> ObjectId {
    value.as_str().unwrap().parse().unwrap()
}

fn wraps(email: &Value) -> Vec<ObjectWrap> {
    email["sealed"]["wraps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| ObjectWrap {
            object_id: object(&w["objectId"]),
            wrap: ByteBuf::from(decoded(&w["wrap"])),
        })
        .collect()
}

/// Decrypt the summary, the document and the downloaded raw message of an email.
fn open(
    device: &Device,
    account: AccountId,
    email: &Value,
    raw: &[u8],
) -> (Summary, Document, String) {
    let wraps = wraps(email);
    let sealed = &email["sealed"];
    let part = |kind, name: &str, bytes: &[u8]| {
        let id = object(&sealed[name]["objectId"]);
        seal::open(&device.receive, account, kind, id, bytes, &wraps).unwrap()
    };
    let blob: BlobId = email["blobId"].as_str().unwrap().parse().unwrap();
    assert_eq!(BlobId::of(raw).unwrap(), blob);
    let summary = part(
        PartKind::Summary,
        "summary",
        &decoded(&sealed["summary"]["data"]),
    );
    let document = part(
        PartKind::Document,
        "document",
        &decoded(&sealed["document"]["data"]),
    );
    let message = part(PartKind::Raw, "raw", raw);
    (
        Summary::decode(&summary).unwrap(),
        Document::decode(&document, &blob).unwrap(),
        String::from_utf8(message.to_vec()).unwrap(),
    )
}

/// Newest first, the ids and then the messages, in one request.
async fn list(browser: &mut Browser, account: &str, mailbox: &Value) -> Vec<Value> {
    let responses = browser
        .jmap(json!([
            ["Email/query", {
                "accountId": account,
                "filter": {"inMailbox": mailbox},
                "sort": [{"property": "receivedAt", "isAscending": false}],
                "position": 0, "limit": 10, "calculateTotal": true,
            }, "q"],
            ["Email/get", {
                "accountId": account,
                "#ids": {"resultOf": "q", "name": "Email/query", "path": "/ids"},
            }, "g"],
        ]))
        .await;
    assert_eq!(responses[0][0], "Email/query", "{}", responses[0]);
    assert_eq!(responses[1][0], "Email/get", "{}", responses[1]);
    let ids = responses[0][1]["ids"].as_array().unwrap();
    assert_eq!(responses[0][1]["total"], ids.len());
    let emails = responses[1][1]["list"].as_array().unwrap();
    // In the query's order.
    assert_eq!(
        ids.iter().collect::<Vec<_>>(),
        emails.iter().map(|e| &e["id"]).collect::<Vec<_>>()
    );
    emails.clone()
}

async fn inbox(browser: &mut Browser, account: &str) -> Value {
    let responses = browser
        .jmap(json!([["Mailbox/get", {"accountId": account, "ids": null}, "m"]]))
        .await;
    responses[0][1]["list"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "inbox")
        .unwrap()["id"]
        .clone()
}

// ------------------------------------------------------------------ the tests

#[tokio::test]
async fn a_new_person_signs_in_adds_the_browser_and_reads_sealed_mail() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut anyone = Browser::new(&server);

    // The app's files under its policy; the hub's pages under their own.
    let page = anyone.get("/").await;
    assert_eq!(
        (page.status, page.text().as_str()),
        (200, "<p>the client</p>")
    );
    assert!(
        page.header("content-security-policy")
            .contains("script-src 'self' 'wasm-unsafe-eval';")
    );
    assert_eq!(anyone.get("/livez").await.status, 200);
    assert_eq!(anyone.get("/readyz").await.status, 200);
    for path in ["/signup", "/whoami"] {
        let page = anyone.get(path).await;
        assert_eq!(page.status, 200, "{path}");
        let policies: Vec<_> = page
            .headers
            .get_all("content-security-policy")
            .iter()
            .collect();
        assert_eq!(policies.len(), 1, "{path}");
        let policy = policies[0].to_str().unwrap();
        assert!(policy.contains("script-src 'nonce-"), "{path}: {policy}");
        assert!(!page.headers.contains_key("x-frame-options"));
    }
    let discovery = anyone.get("/.well-known/openid-configuration").await.ok();
    assert_eq!(discovery["issuer"], server.origin.as_str());
    // The hub's operator and registry routes are not served.
    anyone
        .get("/v1/admin/stats")
        .await
        .refused(404, "not_found");

    // Sign up, sign in, and be given an account and an address.
    let mut ada = Person::sign_up(&server).await;
    let mut browser = ada.browser.clone();
    ada.sign_in(&mut browser).await;
    ada.browser = browser;
    let session = ada.browser.get("/api/session").await.ok();
    assert_eq!(session["did"], ada.did.as_str());
    assert_eq!(session["deviceId"], Value::Null);
    assert_eq!(session["trial"], true);
    let account = session["accountId"].as_str().unwrap().to_owned();
    let address = session["address"].as_str().unwrap().to_owned();
    assert!(address.ends_with("@openworkplace.test"), "{address}");

    // No mail before the session is bound to a device.
    ada.browser
        .get("/.well-known/jmap")
        .await
        .refused(403, "device_not_bound");
    ada.browser
        .post("/api/trial/sample", &json!({}))
        .await
        .refused(403, "device_not_bound");

    // Join this browser, register its receive key, bind the session.
    let device = ada.join().await;
    let record = ada.record(&device);
    let added = ada
        .browser
        .post("/api/keys/receive", &json!({"records": [record]}))
        .await
        .ok();
    assert_eq!(added["added"], 1);
    let held = ada.browser.get("/api/keys/receive").await.ok();
    assert_eq!(held["records"], json!([record]));
    let unbound = ada.browser.cookies["ow_session"].clone();
    bind_as(&mut ada.browser, &device.id, &device.signer)
        .await
        .ok();
    // Binding gives a new cookie, and the old one is dead.
    assert_ne!(ada.browser.cookies["ow_session"], unbound);
    let mut old = ada.browser.clone();
    old.cookies.insert("ow_session".into(), unbound);
    old.get("/api/session").await.refused(401, "no_session");

    let jmap = ada.browser.get("/.well-known/jmap").await;
    assert!(jmap.header("cache-control").contains("no-store"));
    let jmap = jmap.ok();
    assert_eq!(jmap["primaryAccounts"][SEALED], account.as_str());
    assert_eq!(jmap["username"], address.as_str());
    assert_eq!(
        jmap["accounts"][&account]["accountCapabilities"][SEALED]["deviceId"],
        device.id.as_str()
    );
    assert_eq!(jmap["apiUrl"], format!("{}/jmap/api", server.origin));

    // Mail: the sample through the ingest path, then one over SMTP.
    let sample = ada.browser.post("/api/trial/sample", &json!({})).await.ok();
    server.mail(&address, "Over SMTP").await;
    let mailbox = inbox(&mut ada.browser, &account).await;
    let emails = list(&mut ada.browser, &account, &mailbox).await;
    assert_eq!(emails.len(), 2);
    assert_eq!(emails[1]["id"], sample["emailId"]);
    assert_eq!(emails[0]["deliveredTo"], address.as_str());
    // Nothing readable of the content leaves the server.
    for email in &emails {
        let text = email.to_string();
        for secret in ["Welcome", "Over SMTP", "sender", "pixel.tracker"] {
            assert!(!text.contains(secret), "{secret}");
        }
        assert_eq!(wraps(email).len(), 3);
    }

    let account_id: AccountId = account.parse().unwrap();
    let download = |email: &Value| {
        format!(
            "/jmap/download/{account}/{}/message.sealed?type=text/html",
            email["blobId"].as_str().unwrap()
        )
    };
    let mut subjects = Vec::new();
    for email in &emails {
        let raw = ada.browser.get(&download(email)).await;
        assert_eq!(raw.status, 200, "{}", raw.text());
        assert_eq!(raw.header("content-type"), "application/octet-stream");
        assert_eq!(raw.header("content-disposition"), "attachment");
        assert!(raw.header("content-security-policy").contains("sandbox"));
        let (summary, document, message) = open(&device, account_id, email, &raw.body);
        assert_eq!(document.size, message.len() as u64);
        subjects.push(summary.subject.unwrap());
        if email["id"] == sample["emailId"] {
            assert_eq!(summary.from[0].1, "newsletter@sample.example");
            assert!(message.contains("https://pixel.tracker.example/o/"));
            let html = message
                .split("Content-Type: text/html")
                .nth(1)
                .unwrap()
                .split_once("\r\n\r\n")
                .unwrap()
                .1;
            let safe = openworkplace_sanitizer::sanitize_html(html, &Default::default()).unwrap();
            let text = format!("{safe:?}");
            assert!(text.contains("pixel.tracker.example"), "{text}");
            assert!(text.contains("images.sample.example"), "{text}");
        } else {
            assert!(message.contains("Hello over SMTP."));
        }
    }
    assert_eq!(subjects, ["Over SMTP", "Welcome to OpenWorkplace (sample)"]);

    // Signing in again is the same account and address, not a new one.
    let mut again = ada.browser.clone();
    again.cookies.remove("ow_session");
    ada.sign_in(&mut again).await;
    let session = again.get("/api/session").await.ok();
    assert_eq!(session["accountId"], account.as_str());
    assert_eq!(session["address"], address.as_str());

    // Another device of the same person sees only the keys made for it.
    let mut second = Person {
        browser: again,
        passkey: ada.passkey.clone(),
        handle: ada.handle.clone(),
        did: ada.did.clone(),
    };
    let other = enrol(&mut second).await;
    let theirs = list(&mut second.browser, &account, &mailbox).await;
    assert!(theirs.iter().all(|e| wraps(e).is_empty()));
    second
        .browser
        .post("/api/trial/sample", &json!({}))
        .await
        .ok();
    let theirs = list(&mut second.browser, &account, &mailbox).await;
    let mine = list(&mut ada.browser, &account, &mailbox).await;
    let (theirs, mine) = (wraps(&theirs[0]), wraps(&mine[0]));
    assert_eq!((theirs.len(), mine.len()), (3, 3));
    assert!(theirs.iter().all(|w| !mine.contains(w)));

    // A revoked device loses its session.
    let url = format!("/v1/kel/{}", ada.did);
    let mut log: Vec<Event> = serde_json::from_value(second.browser.get(&url).await.ok()).unwrap();
    let state = verify_log(&log, &VerifyOptions::default()).unwrap();
    let mut revoke = next_event(
        &state,
        EventBody::RevokeDevice {
            device_id: other.id.clone(),
            reason: None,
        },
    );
    revoke.sign(&other.signer).unwrap();
    log.push(revoke);
    let put = second
        .browser
        .send(
            Method::PUT,
            &url,
            &[("content-type", "application/json")],
            Some(serde_json::to_vec(&log).unwrap()),
        )
        .await;
    assert_eq!(put.status, 200, "{}", put.text());
    tokio::time::sleep(Duration::from_millis(1500)).await;
    second
        .browser
        .get("/.well-known/jmap")
        .await
        .refused(403, "device_not_active");
    bind_as(&mut second.browser, &other.id, &other.signer)
        .await
        .refused(403, "unknown_device");
    ada.browser.get("/.well-known/jmap").await.ok();

    // Sign out.
    let mut gone = ada.browser.clone();
    let out = ada.browser.post("/auth/logout", &json!({})).await;
    assert!(out.header("set-cookie").contains("Max-Age=0"));
    let hub = out.ok()["hubLogoutUrl"].as_str().unwrap().to_owned();
    let left = ada.browser.get(&hub).await;
    assert_eq!(left.status, 303, "{}", left.text());
    assert_eq!(left.header("location"), format!("{}/", server.origin));
    gone.get("/api/session").await.refused(401, "no_session");
    server.stop().await;
}

#[tokio::test]
async fn requests_without_the_right_session_device_tenant_or_origin_are_refused() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut ada = Person::sign_up(&server).await;
    let mut browser = ada.browser.clone();
    ada.sign_in(&mut browser).await;
    ada.browser = browser;
    let ada_device = enrol(&mut ada).await;
    let session = ada.browser.get("/api/session").await.ok();
    let account = session["accountId"].as_str().unwrap().to_owned();
    ada.browser.post("/api/trial/sample", &json!({})).await.ok();
    let mailbox = inbox(&mut ada.browser, &account).await;
    let email = list(&mut ada.browser, &account, &mailbox).await[0].clone();
    let download = format!(
        "/jmap/download/{account}/{}/m",
        email["blobId"].as_str().unwrap()
    );
    let request = json!({"using": [CORE], "methodCalls": [["Core/echo", {"a": 1}, "e"]]});
    let changes = [
        ("/api/session/nonce", json!({})),
        ("/api/session/device", json!({})),
        ("/api/keys/receive", json!({"records": []})),
        ("/api/trial/sample", json!({})),
        ("/jmap/api", request.clone()),
        ("/auth/logout", json!({})),
    ];

    // No session, and a cookie that names none.
    let tenant = ada.browser.cookies["ow_session"]
        .split('.')
        .next()
        .unwrap()
        .to_owned();
    for forged in [None, Some(format!("{tenant}.AAAA")), Some("junk".into())] {
        let mut nobody = Browser::new(&server);
        if let Some(value) = forged {
            nobody.cookies.insert("ow_session".into(), value);
        }
        for path in [
            "/api/session",
            "/api/keys/receive",
            "/.well-known/jmap",
            &download,
        ] {
            nobody.get(path).await.refused(401, "no_session");
        }
        for (path, body) in &changes {
            if *path != "/auth/logout" {
                nobody.post(path, body).await.refused(401, "no_session");
            }
        }
    }

    // Without the header, or from another site, nothing changes.
    let origin = server.origin.clone();
    let json_type = ("content-type", "application/json");
    let header = ("x-openworkplace-request", "1");
    for headers in [
        vec![json_type],
        vec![
            json_type,
            ("sec-fetch-site", "same-origin"),
            ("origin", &origin),
        ],
        vec![json_type, header, ("sec-fetch-site", "cross-site")],
        vec![json_type, header, ("sec-fetch-site", "same-site")],
        vec![json_type, header, ("origin", "https://evil.example")],
    ] {
        for (path, body) in &changes {
            ada.browser
                .send(
                    Method::POST,
                    path,
                    &headers,
                    Some(body.to_string().into_bytes()),
                )
                .await
                .refused(403, "csrf");
        }
    }
    ada.browser.get("/api/session").await.ok();

    // The nonce is signed once, by the device it names, which the log has.
    let mut fresh = ada.browser.clone();
    fresh.cookies.remove("ow_session");
    ada.sign_in(&mut fresh).await;
    let stranger = LocalSigner::generate(KeyType::Ed25519);
    bind_as(&mut fresh, "dev_unknown", &stranger)
        .await
        .refused(403, "unknown_device");
    bind_as(&mut fresh, &ada_device.id, &stranger)
        .await
        .refused(403, "bad_signature");
    // The identity's passkey device is not one a browser binds.
    let log: Vec<Event> =
        serde_json::from_value(fresh.get(&format!("/v1/kel/{}", ada.did)).await.ok()).unwrap();
    let state = verify_log(&log, &VerifyOptions::default()).unwrap();
    let passkey = state
        .devices
        .values()
        .find(|d| d.id != ada_device.id)
        .unwrap();
    bind_as(&mut fresh, &passkey.id, &ada.passkey)
        .await
        .refused(403, "unknown_device");
    // A signature over another nonce, and the same one twice.
    let nonce = fresh.post("/api/session/nonce", &json!({})).await.ok();
    let sign = |nonce: &str| {
        let message = binding(&origin, &account, &ada.did, &ada_device.id, nonce);
        json!({
            "deviceId": ada_device.id,
            "signature": ada_device.signer.sign(message.as_bytes()).unwrap(),
        })
    };
    fresh
        .post("/api/session/device", &sign("another"))
        .await
        .refused(403, "bad_signature");
    fresh
        .post(
            "/api/session/device",
            &sign(nonce["nonce"].as_str().unwrap()),
        )
        .await
        .refused(409, "no_nonce");
    fresh
        .get("/.well-known/jmap")
        .await
        .refused(403, "device_not_bound");

    // Another tenant.
    let mut eve = Person::sign_up(&server).await;
    let mut browser = eve.browser.clone();
    eve.sign_in(&mut browser).await;
    eve.browser = browser;
    // Ada's device is none of Eve's.
    bind_as(&mut eve.browser, &ada_device.id, &ada_device.signer)
        .await
        .refused(403, "unknown_device");
    eve.browser
        .post(
            "/api/keys/receive",
            &json!({"records": [ada.record(&ada_device)]}),
        )
        .await
        .refused(400, "refused");
    enrol(&mut eve).await;
    let session = eve.browser.get("/api/session").await.ok();
    let eves = session["accountId"].as_str().unwrap().to_owned();
    assert_ne!(eves, account);
    let responses = eve
        .browser
        .jmap(json!([
            ["Mailbox/get", {"accountId": account}, "1"],
            ["Email/query", {"accountId": account}, "2"],
            ["Email/get", {"accountId": account, "ids": [email["id"]]}, "3"],
            ["Email/get", {"accountId": eves, "ids": [email["id"]]}, "4"],
            ["Email/query", {"accountId": eves}, "5"],
        ]))
        .await;
    for response in &responses[..3] {
        assert_eq!(response[1]["type"], "accountNotFound", "{response}");
    }
    assert_eq!(responses[3][1]["list"], json!([]));
    assert_eq!(responses[3][1]["notFound"], json!([email["id"]]));
    assert_eq!(responses[4][1]["ids"], json!([]));
    eve.browser.get(&download).await.refused(404, "not_found");
    eve.browser
        .get(&download.replace(&account, &eves))
        .await
        .refused(404, "not_found");
    // Eve's secret under Ada's tenant is no session.
    let mut moved = eve.browser.clone();
    let secret = moved.cookies["ow_session"]
        .split_once('.')
        .unwrap()
        .1
        .to_owned();
    moved
        .cookies
        .insert("ow_session".into(), format!("{tenant}.{secret}"));
    moved.get("/api/session").await.refused(401, "no_session");

    // The callback takes only the answer to a sign-in this browser started, once.
    let mut mallory = Browser::new(&server);
    let back = ada.authorize(&mut mallory).await;
    let mut other = Browser::new(&server);
    for (browser, url) in [
        (&mut other, back.clone()),
        (&mut mallory, back.replace("state=", "state=x")),
    ] {
        let done = browser.get(&url).await;
        assert_eq!(done.header("location"), "/?signin_error=state_mismatch");
        assert!(!browser.cookies.contains_key("ow_session"));
    }
    let mut browser = Browser::new(&server);
    let back = ada.authorize(&mut browser).await;
    let kept = browser.clone();
    assert_eq!(browser.get(&back).await.header("location"), "/");
    let mut replay = kept;
    let done = replay.get(&back).await;
    assert_eq!(done.header("location"), "/?signin_error=token_exchange");
    assert!(!replay.cookies.contains_key("ow_session"));

    // An expired session.
    ada.browser.get("/api/session").await.ok();
    server
        .sql("UPDATE web_session SET expires_at = now() - interval '1 second'")
        .await;
    ada.browser
        .get("/api/session")
        .await
        .refused(401, "no_session");
    server.stop().await;
}

#[tokio::test]
async fn jmap_answers_with_the_standard_errors() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut ada = Person::sign_up(&server).await;
    let mut browser = ada.browser.clone();
    ada.sign_in(&mut browser).await;
    ada.browser = browser;
    // The sample needs a key to seal to.
    let device = ada.join().await;
    bind_as(&mut ada.browser, &device.id, &device.signer)
        .await
        .ok();
    ada.browser
        .post("/api/trial/sample", &json!({}))
        .await
        .refused(409, "no_recipient_key");
    ada.browser
        .post(
            "/api/keys/receive",
            &json!({"records": [ada.record(&device)]}),
        )
        .await
        .ok();
    for _ in 0..3 {
        ada.browser.post("/api/trial/sample", &json!({})).await.ok();
    }
    let session = ada.browser.get("/api/session").await.ok();
    let a = session["accountId"].as_str().unwrap().to_owned();

    let origin = server.origin.clone();
    let headers = [
        ("x-openworkplace-request", "1"),
        ("origin", origin.as_str()),
    ];
    let urn = "urn:ietf:params:jmap:error:";
    let too_many: Vec<Value> = (0..17)
        .map(|i| json!(["Core/echo", {}, i.to_string()]))
        .collect();
    for (content_type, body, kind) in [
        ("text/plain", "{}".to_owned(), "notJSON"),
        ("application/json", "{".to_owned(), "notJSON"),
        (
            "application/json",
            r#"{"using":[],"using":[]}"#.to_owned(),
            "notJSON",
        ),
        ("application/json", "[]".to_owned(), "notRequest"),
        (
            "application/json",
            r#"{"using":[]}"#.to_owned(),
            "notRequest",
        ),
        (
            "application/json; charset=utf-8",
            r#"{"using":["urn:ietf:params:jmap:mail"],"methodCalls":[]}"#.to_owned(),
            "unknownCapability",
        ),
        (
            "application/json",
            json!({"using": [CORE], "methodCalls": too_many}).to_string(),
            "limit",
        ),
        ("application/json", " ".repeat((1 << 20) + 1), "limit"),
    ] {
        let mut all = vec![("content-type", content_type)];
        all.extend(headers);
        let reply = ada
            .browser
            .send(Method::POST, "/jmap/api", &all, Some(body.into_bytes()))
            .await;
        assert_eq!(reply.status, 400, "{kind}: {}", reply.text());
        assert_eq!(reply.header("content-type"), "application/problem+json");
        assert_eq!(reply.json()["type"], format!("{urn}{kind}"));
    }

    let echo = ada
        .browser
        .post(
            "/jmap/api",
            &json!({
                "using": [CORE],
                "createdIds": {},
                "methodCalls": [
                    ["Core/echo", {"x": [1, {"y": null}]}, "e"],
                    // Its capability is not in `using`.
                    ["Mailbox/get", {"accountId": a}, "m"],
                    ["Email/set", {}, "s"],
                ],
            }),
        )
        .await
        .ok();
    let responses = &echo["methodResponses"];
    assert_eq!(
        responses[0],
        json!(["Core/echo", {"x": [1, {"y": null}]}, "e"])
    );
    assert_eq!(
        responses[1],
        json!(["error", {"type": "unknownMethod"}, "m"])
    );
    assert_eq!(responses[2][1]["type"], "unknownMethod");
    assert_eq!(echo["createdIds"], json!({}));
    assert!(echo["sessionState"].is_string());

    for (method, arguments, kind) in [
        ("Mailbox/get", json!({}), "invalidArguments"),
        ("Mailbox/get", json!({"accountId": "a"}), "accountNotFound"),
        (
            "Mailbox/get",
            json!({"accountId": a, "properties": ["secret"]}),
            "invalidArguments",
        ),
        (
            "Email/get",
            json!({"accountId": a, "ids": null}),
            "requestTooLarge",
        ),
        (
            "Email/get",
            json!({"accountId": a, "ids": vec!["x"; 101]}),
            "requestTooLarge",
        ),
        (
            "Email/get",
            json!({"accountId": a, "ids": [], "properties": ["subject"]}),
            "invalidArguments",
        ),
        (
            "Email/get",
            json!({"accountId": a, "#ids": {"resultOf": "no", "name": "x", "path": "/ids"}}),
            "invalidResultReference",
        ),
        (
            "Email/query",
            json!({"accountId": a, "filter": {"text": "x"}}),
            "unsupportedFilter",
        ),
        (
            "Email/query",
            json!({"accountId": a, "sort": [{"property": "size"}]}),
            "unsupportedSort",
        ),
        (
            "Email/query",
            json!({"accountId": a, "sort": [{"property": "receivedAt"}]}),
            "unsupportedSort",
        ),
        (
            "Email/query",
            json!({"accountId": a, "limit": -1}),
            "invalidArguments",
        ),
        (
            "Email/query",
            json!({"accountId": a, "anchor": "x"}),
            "invalidArguments",
        ),
        (
            "Email/query",
            json!({"accountId": a, "unknown": 1}),
            "invalidArguments",
        ),
    ] {
        let responses = ada.browser.jmap(json!([[method, arguments, "c"]])).await;
        assert_eq!(responses[0][0], "error", "{method} {arguments}");
        assert_eq!(responses[0][1]["type"], kind, "{method} {arguments}");
    }

    let responses = ada
        .browser
        .jmap(json!([
            ["Email/query", {"accountId": a}, "all"],
            ["Email/query", {"accountId": a, "position": 1, "limit": 1}, "one"],
            ["Email/query", {"accountId": a, "position": -1, "limit": 500}, "last"],
            ["Email/query", {"accountId": a, "filter": {"inMailbox": "nothing"}}, "none"],
            ["Email/get", {"accountId": a, "ids": ["nothing"], "properties": ["size"]}, "get"],
            ["Mailbox/get", {"accountId": a, "ids": ["nothing"]}, "box"],
        ]))
        .await;
    let all = responses[0][1]["ids"].as_array().unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(responses[0][1]["limit"], 100);
    assert_eq!(responses[1][1]["ids"], json!([all[1]]));
    assert_eq!(responses[1][1]["position"], 1);
    assert_eq!(responses[1][1].get("limit"), None);
    assert_eq!(responses[2][1]["ids"], json!([all[2]]));
    assert_eq!(responses[2][1]["position"], 2);
    assert_eq!(responses[2][1]["limit"], 100);
    assert_eq!(responses[3][1]["ids"], json!([]));
    assert_eq!(responses[4][1]["notFound"], json!(["nothing"]));
    assert_eq!(responses[5][1]["notFound"], json!(["nothing"]));
    server.stop().await;
}

#[tokio::test]
async fn without_trial_mode_a_sign_in_makes_no_account_and_gives_no_sample() {
    let Some(server) = Server::start(false).await else {
        return;
    };
    let ada = Person::sign_up(&server).await;
    let mut browser = ada.browser.clone();
    let back = ada.authorize(&mut browser).await;
    let done = browser.get(&back).await;
    assert_eq!(done.header("location"), "/?signin_error=no_account");
    assert!(!browser.cookies.contains_key("ow_session"));
    assert_eq!(server.sql("DELETE FROM account").await, 0);
    server.stop().await;
}

// ------------------------------------------------------------------ sending

/// A signed-in person with a bound device, and their account and address.
async fn member(server: &Server) -> (Person, Device, String, String) {
    let mut person = Person::sign_up(server).await;
    let mut browser = person.browser.clone();
    person.sign_in(&mut browser).await;
    person.browser = browser;
    let device = enrol(&mut person).await;
    let session = person.browser.get("/api/session").await.ok();
    let account = session["accountId"].as_str().unwrap().to_owned();
    let address = session["address"].as_str().unwrap().to_owned();
    (person, device, account, address)
}

async fn upload(browser: &mut Browser, account: &str, message: &str) -> Reply {
    let origin = browser.origin.clone();
    browser
        .send(
            Method::POST,
            &format!("/jmap/upload/{account}/"),
            &[
                ("content-type", "message/rfc822"),
                ("x-openworkplace-request", "1"),
                ("origin", &origin),
            ],
            Some(message.as_bytes().to_vec()),
        )
        .await
}

/// A JMAP request that uses submission.
async fn submission(browser: &mut Browser, calls: Value) -> Value {
    browser
        .post(
            "/jmap/api",
            &json!({"using": [CORE, SEALED, SUBMISSION], "createdIds": {}, "methodCalls": calls}),
        )
        .await
        .ok()
}

/// Submit an uploaded message; the method's response.
async fn submit(browser: &mut Browser, account: &str, identity: &Value, blob: &Value) -> Value {
    let create = json!({"accountId": account, "create": {"c1": {
        "identityId": identity, "blobId": blob,
    }}});
    let reply = submission(browser, json!([["EmailSubmission/set", create, "s"]])).await;
    let response = reply["methodResponses"][0].clone();
    assert_eq!(response[0], "EmailSubmission/set", "{response}");
    if let Some(id) = response[1]["created"]["c1"]["id"].as_str() {
        assert_eq!(reply["createdIds"]["c1"], id);
    }
    response[1].clone()
}

/// Poll until the queue is done with every recipient.
async fn settled(browser: &mut Browser, account: &str, id: &Value) -> Value {
    for _ in 0..300 {
        let get = json!({"accountId": account, "ids": [id]});
        let reply = submission(browser, json!([["EmailSubmission/get", get, "g"]])).await;
        let found = reply["methodResponses"][0][1]["list"][0].clone();
        let queued = found["deliveryStatus"]
            .as_object()
            .unwrap()
            .values()
            .any(|d| d["delivered"] == "queued");
        if !queued {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the submission stayed queued");
}

async fn mailbox_of(browser: &mut Browser, account: &str, role: &str) -> Value {
    let responses = browser
        .jmap(json!([["Mailbox/get", {"accountId": account, "ids": null}, "m"]]))
        .await;
    responses[0][1]["list"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == role)
        .unwrap()["id"]
        .clone()
}

/// Download and decrypt an email's raw message.
async fn read(browser: &mut Browser, device: &Device, account: &str, email: &Value) -> String {
    let blob = email["blobId"].as_str().unwrap();
    let raw = browser
        .get(&format!("/jmap/download/{account}/{blob}/m"))
        .await;
    assert_eq!(raw.status, 200);
    open(device, account.parse().unwrap(), email, &raw.body).2
}

#[tokio::test]
async fn a_person_sends_mail_which_the_sandbox_keeps_here() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let (mut ada, ada_device, a, ada_address) = member(&server).await;
    let (mut bob, bob_device, b, bob_address) = member(&server).await;

    // What the session offers.
    let session = ada.browser.get("/.well-known/jmap").await.ok();
    let own = &session["accounts"][&a];
    assert_eq!(own["isReadOnly"], false);
    let offered = &own["accountCapabilities"][SUBMISSION];
    assert_eq!(offered["mailMode"], "sandbox");
    assert_eq!(offered["maxRecipients"], 100);
    assert_eq!(session["primaryAccounts"][SUBMISSION], a.as_str());
    assert_eq!(session["capabilities"][CORE]["maxSizeUpload"], 36 << 20);

    let reply = submission(
        &mut ada.browser,
        json!([["Identity/get", {"accountId": a, "ids": null}, "i"]]),
    )
    .await;
    let identity = reply["methodResponses"][0][1]["list"][0].clone();
    assert_eq!(identity["email"], ada_address.as_str());
    let identity = identity["id"].clone();
    // Without the capability in `using`, the method is not there.
    let responses = ada
        .browser
        .jmap(json!([["Identity/get", {"accountId": a}, "i"]]))
        .await;
    assert_eq!(responses[0][1]["type"], "unknownMethod");

    let message = format!(
        "From: Ada {CANARY} <{ada_address}>\r\nTo: outside@remote.example\r\n\
         Bcc: {bob_address}\r\nSubject: sending {CANARY}\r\n\
         In-Reply-To: <earlier@remote.example>\r\n\r\nHello {CANARY}.\r\n"
    );

    // The upload has the same checks as every other change.
    let url = format!("/jmap/upload/{a}/");
    let origin = server.origin.clone();
    let header = ("x-openworkplace-request", "1");
    for headers in [
        vec![("origin", origin.as_str())],
        vec![header, ("origin", "https://evil.example")],
        vec![header, ("sec-fetch-site", "cross-site")],
    ] {
        ada.browser
            .send(Method::POST, &url, &headers, Some(b"x".to_vec()))
            .await
            .refused(403, "csrf");
    }
    upload(&mut Browser::new(&server), &a, &message)
        .await
        .refused(401, "no_session");
    upload(&mut bob.browser, &a, &message)
        .await
        .refused(404, "not_found");
    let mut unbound = ada.browser.clone();
    unbound.cookies.remove("ow_session");
    ada.sign_in(&mut unbound).await;
    upload(&mut unbound, &a, &message)
        .await
        .refused(403, "device_not_bound");
    upload(&mut ada.browser, &a, &"x".repeat((36 << 20) + 1))
        .await
        .refused(413, "too_large");

    let made = upload(&mut ada.browser, &a, &message).await;
    assert_eq!(made.status, 201, "{}", made.text());
    let made = made.json();
    assert_eq!(made["accountId"], a.as_str());
    assert_eq!(made["type"], "message/rfc822");
    assert_eq!(made["size"], message.len());
    let blob = made["blobId"].clone();
    // Bob cannot submit Ada's upload, nor name her account.
    let reply = submission(
        &mut bob.browser,
        json!([["Identity/get", {"accountId": b}, "i"]]),
    )
    .await;
    let bob_identity = reply["methodResponses"][0][1]["list"][0]["id"].clone();
    let refused = submit(&mut bob.browser, &b, &bob_identity, &blob).await;
    assert_eq!(refused["notCreated"]["c1"]["properties"], json!(["blobId"]));
    let reply = submission(
        &mut bob.browser,
        json!([["EmailSubmission/get", {"accountId": a}, "g"]]),
    )
    .await;
    assert_eq!(reply["methodResponses"][0][1]["type"], "accountNotFound");

    let sent = submit(&mut ada.browser, &a, &identity, &blob).await;
    assert_eq!(sent["notCreated"], Value::Null, "{sent}");
    let created = sent["created"]["c1"].clone();
    assert_ne!(sent["oldState"], sent["newState"]);
    // The same upload sends nothing twice.
    let again = submit(&mut ada.browser, &a, &identity, &blob).await;
    assert_eq!(again["notCreated"]["c1"]["type"], "invalidProperties");

    let done = settled(&mut ada.browser, &a, &created["id"]).await;
    assert_eq!(done["undoStatus"], "final");
    assert_eq!(done["identityId"], identity);
    assert_eq!(done["envelope"]["mailFrom"]["email"], ada_address.as_str());
    let outside = &done["deliveryStatus"]["outside@remote.example"];
    assert_eq!(outside["delivered"], "unknown");
    assert!(outside["smtpReply"].as_str().unwrap().contains("sandbox"));
    let detail = &done["sealedDelivery"]["outside@remote.example"];
    assert_eq!(detail["state"], "captured");
    // The trial domain was given keys at start.
    assert_eq!(
        detail["dkimSelectors"],
        json!(["openworkplace-r1", "openworkplace-e1"])
    );
    assert_eq!(done["deliveryStatus"][&bob_address]["delivered"], "yes");

    // Ada's copy is in Sent, sealed to her device; Bob got it without the blind copy.
    let sent_box = mailbox_of(&mut ada.browser, &a, "sent").await;
    let copies = list(&mut ada.browser, &a, &sent_box).await;
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0]["id"], created["emailId"]);
    let copy = read(&mut ada.browser, &ada_device, &a, &copies[0]).await;
    assert!(copy.contains(CANARY) && copy.contains(&format!("Bcc: {bob_address}")));
    let bob_inbox = inbox(&mut bob.browser, &b).await;
    let received = list(&mut bob.browser, &b, &bob_inbox).await;
    let received = read(&mut bob.browser, &bob_device, &b, &received[0]).await;
    assert!(received.contains(CANARY) && !received.contains("Bcc:"));
    assert!(received.contains("In-Reply-To: <earlier@remote.example>"));

    // Another's address, and a recipient nobody has.
    let spoof = format!("From: {bob_address}\r\nTo: x@remote.example\r\n\r\n");
    let blob = upload(&mut ada.browser, &a, &spoof).await.json()["blobId"].clone();
    let refused = submit(&mut ada.browser, &a, &identity, &blob).await;
    assert_eq!(refused["notCreated"]["c1"]["type"], "forbiddenFrom");
    let lost =
        format!("From: {ada_address}\r\nTo: nobody@openworkplace.test\r\nSubject: lost\r\n\r\n");
    let blob = upload(&mut ada.browser, &a, &lost).await.json()["blobId"].clone();
    let sent = submit(&mut ada.browser, &a, &identity, &blob).await;
    let id = sent["created"]["c1"]["id"].clone();
    let mut done = settled(&mut ada.browser, &a, &id).await;
    for _ in 0..100 {
        if done["dsnBlobIds"] != json!([]) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        done = settled(&mut ada.browser, &a, &id).await;
    }
    assert_eq!(
        done["deliveryStatus"]["nobody@openworkplace.test"]["delivered"],
        "no"
    );
    let ada_inbox = inbox(&mut ada.browser, &a).await;
    let bounces = list(&mut ada.browser, &a, &ada_inbox).await;
    assert_eq!(done["dsnBlobIds"], json!([bounces[0]["blobId"]]));
    let bounce = read(&mut ada.browser, &ada_device, &a, &bounces[0]).await;
    assert!(bounce.contains("report-type=delivery-status") && bounce.contains("Status: 5.1.1"));

    // Too late to cancel; nobody destroys; each sees only their own.
    let change = json!({
        "accountId": a,
        "update": {id.as_str().unwrap(): {"undoStatus": "canceled"}, "snone": {"undoStatus": "canceled"}},
        "destroy": [id],
    });
    let reply = submission(
        &mut ada.browser,
        json!([["EmailSubmission/set", change, "s"]]),
    )
    .await;
    let response = &reply["methodResponses"][0][1];
    assert_eq!(
        response["notUpdated"][id.as_str().unwrap()]["type"],
        "cannotUnsend"
    );
    assert_eq!(response["notUpdated"]["snone"]["type"], "notFound");
    assert_eq!(
        response["notDestroyed"][id.as_str().unwrap()]["type"],
        "forbidden"
    );
    let reply = submission(
        &mut bob.browser,
        json!([
            ["EmailSubmission/get", {"accountId": b}, "all"],
            ["EmailSubmission/get", {"accountId": b, "ids": [id]}, "one"],
            ["EmailSubmission/set", {"accountId": b, "ifInState": "0"}, "state"],
            ["EmailSubmission/set", {"accountId": b, "onSuccessDestroyEmail": []}, "no"],
        ]),
    )
    .await;
    let responses = &reply["methodResponses"];
    assert_eq!(responses[0][1]["list"], json!([]));
    assert_eq!(responses[1][1]["notFound"], json!([id]));
    assert_eq!(responses[2][1]["type"], "stateMismatch");
    assert_eq!(responses[3][1]["type"], "invalidArguments");

    // Nothing of what was written is readable at rest, or in the log.
    let url = &server.db.as_ref().unwrap().url;
    let mut c = support::connect(url).await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'public'",
    )
    .fetch_all(&mut c)
    .await
    .unwrap();
    assert!(tables.len() > 15);
    let hex: String = CANARY.bytes().map(|b| format!("{b:02x}")).collect();
    for table in tables {
        let rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT to_jsonb(t)::text FROM \"{table}\" t"
        )))
        .fetch_all(&mut c)
        .await
        .unwrap();
        for row in rows {
            let row = row.to_ascii_lowercase();
            assert!(!row.contains(CANARY) && !row.contains(&hex), "{table}");
        }
    }
    let log = server.log.lock().unwrap().join("\n");
    assert!(log.contains("message queued"));
    assert!(!log.contains(CANARY));
    server.stop().await;
}

#[tokio::test]
async fn without_an_outbound_key_no_submission_is_offered() {
    let Some(server) = Server::start_with(true, false).await else {
        return;
    };
    let (mut ada, _, a, _) = member(&server).await;
    let session = ada.browser.get("/.well-known/jmap").await.ok();
    assert_eq!(session["capabilities"].get(SUBMISSION), None);
    // Its files can be written; its mail account offers no submission.
    assert_eq!(session["accounts"][&a]["isReadOnly"], false);
    upload(&mut ada.browser, &a, "x")
        .await
        .refused(404, "not_found");
    ada.browser
        .post(
            "/jmap/api",
            &json!({"using": [SUBMISSION], "methodCalls": []}),
        )
        .await
        .refused(400, "unknownCapability");
    server.stop().await;
}
