//! The binary as a user runs it. None of these needs a database or the network.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::process::{Command, Output};

fn run(args: &[&str], env: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_openworkplace"))
        .args(args)
        .env_clear()
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn device_new_writes_a_private_file_and_never_prints_the_secret() {
    let path = std::env::temp_dir().join(format!("ow-cli-device-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let file = path.to_str().unwrap();
    let made = run(&["device", "new", file], &[("RUST_LOG", "trace")]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    let content = std::fs::read_to_string(&path).unwrap();
    let secret = content.trim().rsplit_once(':').unwrap().1;
    assert_eq!(secret.len(), 64);
    let printed = text(&made.stdout) + &text(&made.stderr);
    assert!(printed.starts_with("did:key:z"));
    assert!(!printed.contains(secret));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let again = run(&["device", "new", file], &[]);
    assert_eq!(again.status.code(), Some(1));
    assert!(text(&again.stderr).contains("[device_file]"));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn serve_refuses_a_public_smtp_address_before_it_connects_to_anything() {
    let refused = run(
        &["serve"],
        &[
            ("OPENWORKPLACE_SMTP_LISTEN", "0.0.0.0:0"),
            ("OPENWORKPLACE_DATABASE_URL", "postgres://127.0.0.1:1/none"),
            ("OPENWORKPLACE_BLOB_DIR", "/nonexistent"),
        ],
    );
    assert_eq!(refused.status.code(), Some(1));
    let error = text(&refused.stderr);
    assert!(
        error.contains("STARTTLS")
            && error.contains("OPENWORKPLACE_TLS_CERT_FILE")
            && error.contains("[config]"),
        "{error}"
    );
}

#[test]
fn usage_errors_exit_2_and_a_missing_setting_is_named() {
    assert_eq!(run(&["frobnicate"], &[]).status.code(), Some(2));
    let missing = run(&["tenant", "create"], &[]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(text(&missing.stderr).contains("OPENWORKPLACE_DATABASE_URL_FILE"));
    let missing = run(&["migrate"], &[]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(text(&missing.stderr).contains("OPENWORKPLACE_DATABASE_OWNER_URL_FILE"));
}

#[test]
fn dns_records_prints_a_zone_file() {
    let out = run(
        &["dns", "records", "example.com"],
        &[("OPENWORKPLACE_HOSTNAME", "mx.example.net")],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("$ORIGIN example.com."));
    assert!(text(&out.stdout).contains("_openworkplace-challenge"));
}

#[test]
fn a_trial_identity_and_binding_key_are_made_without_printing_secrets() {
    let base = std::env::temp_dir().join(format!("ow-cli-trial-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir(&base).unwrap();
    let (dir, key) = (base.join("trial"), base.join("binding.key"));
    let made = run(
        &["trial", "new", dir.to_str().unwrap()],
        &[("RUST_LOG", "trace")],
    );
    assert!(made.status.success(), "{}", text(&made.stderr));
    assert!(text(&made.stdout).starts_with("did:kith:"));
    let signer = std::fs::read_to_string(dir.join("signer.json")).unwrap();
    let device = std::fs::read_to_string(dir.join("device.key")).unwrap();
    let bound = run(&["binding-key", "new", key.to_str().unwrap()], &[]);
    assert!(bound.status.success() && bound.stdout.is_empty());
    let binding = std::fs::read_to_string(&key).unwrap();
    assert_eq!(binding.trim_end().len(), 64);
    let printed = text(&made.stdout) + &text(&made.stderr) + &text(&bound.stderr);
    let secret = signer.split('"').find(|s| s.len() == 43).unwrap();
    for secret in [secret, device.trim().rsplit_once(':').unwrap().1] {
        assert!(!printed.contains(secret));
    }
    let revoked = run(&["trial", "revoke", dir.to_str().unwrap()], &[]);
    assert!(revoked.status.success(), "{}", text(&revoked.stderr));
    std::fs::remove_dir_all(base).unwrap();
}

/// Answer one request on a loopback port with `status`; the port and the request line.
fn answering(status: &'static str) -> (u16, std::thread::JoinHandle<String>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let served = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let request = lines.next().unwrap().unwrap();
        while !lines.next().unwrap().unwrap().is_empty() {}
        let body = "{\"database\":false}";
        let answer = format!(
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        (&stream).write_all(answer.as_bytes()).unwrap();
        request
    });
    (port, served)
}

#[test]
fn healthcheck_asks_this_server_whether_it_is_ready() {
    // The address the server listens on, a wildcard asked on loopback; or the health
    // listener where there is one. A proxy in the environment is not used.
    for (setting, host) in [
        ("OPENWORKPLACE_APP_LISTEN", "127.0.0.1"),
        ("OPENWORKPLACE_APP_LISTEN", "0.0.0.0"),
        ("OPENWORKPLACE_HTTP_LISTEN", "127.0.0.1"),
    ] {
        let (port, served) = answering("200 OK");
        let address = format!("{host}:{port}");
        let healthy = run(
            &["healthcheck"],
            &[
                (setting, address.as_str()),
                ("http_proxy", "http://192.0.2.1:9"),
            ],
        );
        assert!(healthy.status.success(), "{}", text(&healthy.stderr));
        assert_eq!(served.join().unwrap(), "GET /readyz HTTP/1.1");
    }
    let (port, served) = answering("503 Service Unavailable");
    let address = format!("127.0.0.1:{port}");
    let unready = run(&["healthcheck"], &[("OPENWORKPLACE_APP_LISTEN", &address)]);
    assert_eq!(unready.status.code(), Some(1));
    let error = text(&unready.stderr);
    assert!(
        error.contains("503")
            && error.contains("\"database\":false")
            && error.contains("[unhealthy]"),
        "{error}"
    );
    served.join().unwrap();
    // Nobody listening: the port was just given back.
    let gone = run(&["healthcheck"], &[("OPENWORKPLACE_APP_LISTEN", &address)]);
    assert_eq!(gone.status.code(), Some(1));
    assert!(text(&gone.stderr).contains("[unhealthy]"));
}
