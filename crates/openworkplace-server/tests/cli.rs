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
