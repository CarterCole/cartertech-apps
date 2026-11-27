//! The web listener's limits, who may sign up, and what the embedded hub exposes.

use std::process::Command;
use std::time::Duration;

use kith_core::kel::new_inception;
use kith_core::keys::{KeyType, LocalSigner};
use kith_core::policy::SignerPolicy;
use reqwest::Method;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout};

use super::{Browser, Person, Server, enrol};

async fn server(trial: bool, settings: &[(&str, &str)]) -> Option<Server> {
    Server::start_env(trial, true, settings).await
}

fn limits(text: &str) -> [(&str, &str); 2] {
    [
        ("OPENWORKPLACE_APP_LIMITS", text),
        ("OPENWORKPLACE_SIGNUP", "open"),
    ]
}

async fn connect(server: &Server) -> TcpStream {
    let port = server.origin.rsplit(':').next().unwrap();
    TcpStream::connect(format!("127.0.0.1:{port}"))
        .await
        .unwrap()
}

/// Everything the server sends until it closes the connection, which it must within
/// `within`.
async fn until_closed(mut stream: TcpStream, within: Duration) -> String {
    let mut read = Vec::new();
    // A reset is a close too.
    let _ = timeout(within, stream.read_to_end(&mut read))
        .await
        .expect("the server kept the connection open");
    String::from_utf8_lossy(&read).into_owned()
}

/// The head of one answer on a connection that stays open.
async fn answer(stream: &mut TcpStream) -> String {
    let mut read = Vec::new();
    let mut byte = [0; 1];
    while !read.ends_with(b"\r\n\r\n") {
        let n = timeout(Duration::from_secs(5), stream.read(&mut byte))
            .await
            .unwrap()
            .unwrap();
        if n == 0 {
            break;
        }
        read.push(byte[0]);
    }
    String::from_utf8_lossy(&read).into_owned()
}

#[tokio::test]
async fn a_client_gets_so_much_time_and_so_many_connections() {
    let settings = limits("header-seconds=1,request-seconds=2,connections-per-client=3");
    let Some(server) = server(true, &settings).await else {
        return;
    };
    // A head that stops arriving, and a connection that asks nothing.
    for sent in ["GET /livez HTTP/1.1\r\nHost: x\r\n", ""] {
        let started = Instant::now();
        let mut stream = connect(&server).await;
        stream.write_all(sent.as_bytes()).await.unwrap();
        until_closed(stream, Duration::from_secs(6)).await;
        assert!(started.elapsed() >= Duration::from_millis(900), "{sent:?}");
    }
    // A body that never arrives.
    let started = Instant::now();
    let mut stream = connect(&server).await;
    stream
        .write_all(
            b"POST /api/session/nonce HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\
              X-OpenWorkplace-Request: 1\r\nContent-Type: application/json\r\n\r\n{",
        )
        .await
        .unwrap();
    // A route that does not read its body answers at once; one that does is cut off.
    let mut hub = connect(&server).await;
    hub.write_all(
        b"POST /v1/signup HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\
          Content-Type: application/json\r\n\r\n{",
    )
    .await
    .unwrap();
    let head = answer(&mut hub).await;
    assert!(head.starts_with("HTTP/1.1 408 "), "{head}");
    assert!(started.elapsed() >= Duration::from_millis(1900));
    drop((stream, hub));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    // Three at once, and no fourth until one goes.
    let mut held = Vec::new();
    for _ in 0..3 {
        let mut stream = connect(&server).await;
        stream
            .write_all(b"GET /livez HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        assert!(answer(&mut stream).await.starts_with("HTTP/1.1 200 "));
        held.push(stream);
    }
    let fourth = until_closed(connect(&server).await, Duration::from_millis(700)).await;
    assert!(fourth.starts_with("HTTP/1.1 503 "), "{fourth}");
    held.pop();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut again = connect(&server).await;
    again
        .write_all(b"GET /livez HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    assert!(answer(&mut again).await.starts_with("HTTP/1.1 200 "));
    server.stop().await;
}

#[tokio::test]
async fn each_client_has_its_own_quota_and_a_proxy_says_who_it_is() {
    let settings = [
        ("OPENWORKPLACE_APP_LIMITS", "signin=2/3600,requests=40/3600"),
        ("OPENWORKPLACE_APP_BEHIND_PROXY", "true"),
    ];
    let Some(server) = server(true, &settings).await else {
        return;
    };
    let mut browser = Browser::new(&server);
    let login = async |browser: &mut Browser, from: &str| {
        browser
            .send(
                Method::GET,
                "/auth/login",
                &[("x-forwarded-for", from)],
                None,
            )
            .await
    };
    for _ in 0..2 {
        assert_eq!(login(&mut browser, "192.0.2.1").await.status, 303);
    }
    // What the client claims before the proxy's entry changes nothing.
    let refused = login(&mut browser, "198.51.100.9, 192.0.2.1").await;
    refused.refused(429, "rate_limited");
    let wait: u64 = refused.header("retry-after").parse().unwrap();
    assert!((1..=1800).contains(&wait), "{wait}");
    assert_eq!(login(&mut browser, "192.0.2.2").await.status, 303);
    // And everything counts against the address.
    let mut last = 200;
    for _ in 0..45 {
        last = browser
            .send(
                Method::GET,
                "/livez",
                &[("x-forwarded-for", "192.0.2.3")],
                None,
            )
            .await
            .status;
    }
    assert_eq!(last, 429);
    server.stop().await;
}

#[tokio::test]
async fn an_account_has_its_own_limits_and_so_many_sessions() {
    let settings = limits("account-sample=1/3600,sessions-per-account=2,account-signin=3/3600");
    let Some(server) = server(true, &settings).await else {
        return;
    };
    let mut ada = Person::sign_up(&server).await;
    let mut first = ada.browser.clone();
    ada.sign_in(&mut first).await;
    ada.browser = first;
    enrol(&mut ada).await;
    ada.browser.post("/api/trial/sample", &json!({})).await.ok();
    ada.browser
        .post("/api/trial/sample", &json!({}))
        .await
        .refused(429, "rate_limited");
    // Two more sign-ins: the oldest session ends.
    let mut second = ada.browser.clone();
    second.cookies.remove("ow_session");
    ada.sign_in(&mut second).await;
    let mut third = second.clone();
    third.cookies.remove("ow_session");
    ada.sign_in(&mut third).await;
    ada.browser
        .get("/api/session")
        .await
        .refused(401, "no_session");
    second.get("/api/session").await.ok();
    third.get("/api/session").await.ok();
    // And no fourth sign-in within the hour.
    let mut fourth = third.clone();
    fourth.cookies.remove("ow_session");
    let back = ada.authorize(&mut fourth).await;
    let done = fourth.get(&back).await;
    assert_eq!(done.header("location"), "/?signin_error=rate_limited");
    assert!(!fourth.cookies.contains_key("ow_session"));
    server.stop().await;
}

#[tokio::test]
async fn the_hub_serves_what_the_app_uses_and_takes_no_stranger_s_key_log() {
    let Some(server) = server(true, &limits("")).await else {
        return;
    };
    let mut anyone = Browser::new(&server);
    for (method, path) in [
        (Method::POST, "/v1/auth/challenge"),
        (Method::POST, "/v1/enroll"),
        (Method::POST, "/oauth/register"),
        (Method::POST, "/oauth/token"),
        (Method::GET, "/v1/profile/did:kith:abc"),
        (Method::DELETE, "/v1/kel/did:kith:abc"),
        (Method::GET, "/enroll/abc"),
        (Method::GET, "/v1/signup"),
    ] {
        let reply = anyone.send(method.clone(), path, &[], None).await;
        assert_eq!(reply.status, 404, "{method} {path}: {}", reply.text());
    }
    // A whole, valid log of an identity the hub never saw.
    let manage = LocalSigner::generate(KeyType::P256);
    let policy = SignerPolicy::single(manage.id.clone());
    let mut inception = new_inception(policy.clone(), &policy, Vec::new());
    inception.sign(&manage).unwrap();
    let log = vec![inception];
    let did = kith_core::kel::verify_log(&log, &Default::default())
        .unwrap()
        .did;
    let body = serde_json::to_vec(&log).unwrap();
    let put = async |anyone: &mut Browser, did: &str| {
        anyone
            .send(
                Method::PUT,
                &format!("/v1/kel/{did}"),
                &[("content-type", "application/json")],
                Some(body.clone()),
            )
            .await
    };
    put(&mut anyone, &did)
        .await
        .refused(403, "unknown_identity");
    assert_eq!(anyone.get(&format!("/v1/kel/{did}")).await.status, 404);
    // Percent-encoding the name changes nothing.
    put(&mut anyone, &did.replace(':', "%3A"))
        .await
        .refused(403, "unknown_identity");
    // One the hub holds may be published again, as after a revocation.
    let ada = Person::sign_up(&server).await;
    let url = format!("/v1/kel/{}", ada.did);
    let held: Value = anyone.get(&url).await.ok();
    let again = anyone
        .send(
            Method::PUT,
            &url,
            &[("content-type", "application/json")],
            Some(serde_json::to_vec(&held).unwrap()),
        )
        .await;
    assert_eq!(again.status, 200, "{}", again.text());
    server.stop().await;
}

/// Run an admin command against the server's database.
fn command(server: &Server, args: &[&str]) -> String {
    let path = |name: &str| server.dir.join(name).to_str().unwrap().to_owned();
    let output = Command::new(env!("CARGO_BIN_EXE_openworkplace"))
        .args(args)
        .env_clear()
        .env("OPENWORKPLACE_DATABASE_URL_FILE", path("database-url"))
        .env("OPENWORKPLACE_PUBLIC_URL", &server.origin)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[tokio::test]
async fn outside_trial_mode_sign_up_takes_an_invitation_that_works_once() {
    let Some(server) = server(false, &[]).await else {
        return;
    };
    let mut stranger = Browser::new(&server);
    stranger
        .post("/v1/signup", &json!({}))
        .await
        .refused(403, "invitation_required");
    let page = stranger.get("/signup").await;
    assert_eq!(page.status, 403, "{}", page.text());
    assert!(page.text().contains("invitation"), "{}", page.text());
    let wrong = stranger
        .get("/invite/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")
        .await;
    assert_eq!(wrong.status, 403, "{}", wrong.text());
    assert!(stranger.cookies.is_empty());

    let printed = command(&server, &["invite", "create"]);
    let url = printed.trim();
    let prefix = format!("{}/invite/", server.origin);
    assert!(url.starts_with(&prefix), "{url}");
    // Only a hash is kept.
    let code = &url[prefix.len()..];
    let kept = server
        .sql(&format!(
            "SELECT 1 FROM signup_invitation WHERE position('{code}'::bytea in code_hash) > 0"
        ))
        .await;
    assert_eq!(kept, 0);
    let path = format!("/invite/{code}");
    let mut invited = Browser::new(&server);
    let taken = invited.get(&path).await;
    assert_eq!(taken.status, 303, "{}", taken.text());
    assert_eq!(taken.header("location"), "/signup");
    let cookie = taken.header("set-cookie");
    assert!(
        cookie.starts_with("ow_invite=") && cookie.contains("HttpOnly"),
        "{cookie}"
    );
    let mut copy = invited.clone();
    assert_eq!(invited.get("/signup").await.status, 200);
    // Two start; only one identity comes of it.
    let slow = begin(&mut copy).await;
    Person::sign_up_with(&server, invited.clone()).await;
    let refused = finish(&server, &mut copy, slow).await;
    refused.refused(403, "invitation_required");
    copy.post("/v1/signup", &json!({}))
        .await
        .refused(403, "invitation_required");
    assert_eq!(Browser::new(&server).get(&path).await.status, 403);

    // One that has expired.
    let late = command(&server, &["invite", "create"]);
    server
        .sql("UPDATE signup_invitation SET expires_at = clock_timestamp() WHERE used_at IS NULL")
        .await;
    let path = late.trim().strip_prefix(&server.origin).unwrap().to_owned();
    assert_eq!(Browser::new(&server).get(&path).await.status, 403);
    server.stop().await;
}

/// The first two steps of a sign-up: the id and the request that finishes it.
async fn begin(browser: &mut Browser) -> (String, Value) {
    let begun = browser.post("/v1/signup", &json!({})).await.ok();
    let id = begun["id"].as_str().unwrap().to_owned();
    let passkey = LocalSigner::generate(KeyType::P256);
    let recovery = LocalSigner::generate(KeyType::P256);
    let proposed = browser
        .post(
            &format!("/v1/signup/{id}/key"),
            &json!({"key": passkey.id, "recovery_key": recovery.id}),
        )
        .await
        .ok();
    let sig = kith_core::webauthn::soft_sign_message(
        &passkey,
        "localhost",
        &browser.origin,
        proposed["message"].as_str().unwrap().as_bytes(),
    )
    .unwrap();
    (id, json!({"sig": sig}))
}

async fn finish(
    _server: &Server,
    browser: &mut Browser,
    (id, sig): (String, Value),
) -> super::Reply {
    browser.post(&format!("/v1/signup/{id}/sig"), &sig).await
}
