//! The binary and its two database roles. Runs only when
//! `OPENWORKPLACE_TEST_DATABASE_URL` is set (`scripts/test-db.sh`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

#[path = "../../openworkplace-store/tests/support/mod.rs"]
mod support;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};

use support::{Scratch, execute, role};

/// The settings a command reads: database URLs in files, as they hold passwords.
struct Settings {
    dir: PathBuf,
}

impl Settings {
    fn new(db: &Scratch) -> Settings {
        let dir = std::env::temp_dir().join(format!("ow-database-{}", db.name));
        std::fs::create_dir(&dir).unwrap();
        Settings { dir }
    }

    /// A file holding `content`.
    fn file(&self, name: &str, content: &str) -> String {
        let path = self.dir.join(name);
        std::fs::write(&path, content).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn command(&self, args: &[&str], env: &[(&str, &str)]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_openworkplace"));
        command.args(args).env_clear().envs(env.iter().copied());
        command
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        self.command(args, env).output().unwrap()
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const RUNTIME: &str = "OPENWORKPLACE_DATABASE_URL_FILE";
const OWNER: &str = "OPENWORKPLACE_DATABASE_OWNER_URL_FILE";

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The command failed with this code, without printing a password.
fn refused(output: &Output, code: &str) -> String {
    let error = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(error.contains(&format!("[{code}]")), "{error}");
    assert!(!error.contains("openworkplace-test"), "{error}");
    error
}

#[tokio::test]
async fn migrate_prepares_the_database_and_only_the_restricted_role_may_use_it() {
    let Some(db) = Scratch::empty("server").await else {
        return;
    };
    let settings = Settings::new(&db);
    let app = settings.file("app", &db.app_url);
    let owner = settings.file("owner", &db.owner_url);
    let superuser = settings.file("superuser", &db.url);

    let early = settings.run(&["tenant", "create"], &[(RUNTIME, &app)]);
    assert!(refused(&early, "unsafe_database").contains("openworkplace migrate"));
    // The runtime role is the one the runtime URL connects as, or the one named.
    let own = settings.run(&["migrate"], &[(OWNER, &owner), (RUNTIME, &owner)]);
    refused(&own, "unsafe_database");
    for env in [
        [(OWNER, owner.as_str()), (RUNTIME, app.as_str())],
        [
            (OWNER, owner.as_str()),
            ("OPENWORKPLACE_DATABASE_RUNTIME_ROLE", support::APP),
        ],
    ] {
        let migrated = settings.run(&["migrate"], &env);
        assert!(migrated.status.success(), "{}", text(&migrated.stderr));
        assert!(text(&migrated.stdout).contains(support::APP));
    }

    let made = settings.run(&["tenant", "create"], &[(RUNTIME, &app)]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    let tenant = text(&made.stdout);
    let account = settings.run(
        &["account", "create", "--tenant", tenant.trim()],
        &[(RUNTIME, &app)],
    );
    assert!(account.status.success(), "{}", text(&account.stderr));
    // Named by itself, as an administrator does.
    let key = settings.file("binding", &"ab".repeat(32));
    let added = settings.run(
        &[
            "address",
            "add",
            "--account",
            text(&account.stdout).trim(),
            "bob@example.com",
        ],
        &[(RUNTIME, &app), ("OPENWORKPLACE_BINDING_KEY_FILE", &key)],
    );
    assert!(added.status.success(), "{}", text(&added.stderr));

    let blobs = settings.dir.join("blobs");
    for url in [&superuser, &owner] {
        let refused_command = settings.run(&["tenant", "create"], &[(RUNTIME, url)]);
        refused(&refused_command, "unsafe_database");
        let served = settings.run(
            &["serve"],
            &[
                (RUNTIME, url),
                ("OPENWORKPLACE_BINDING_KEY_FILE", &key),
                ("OPENWORKPLACE_BLOB_DIR", blobs.to_str().unwrap()),
                ("OPENWORKPLACE_SMTP_LISTEN", "127.0.0.1:0"),
                ("OPENWORKPLACE_HTTP_LISTEN", "127.0.0.1:0"),
            ],
        );
        refused(&served, "unsafe_database");
        assert!(!text(&served.stderr).contains("listening"));
    }
    db.drop().await;
}

/// A running server, killed when dropped.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The status and body of `GET /readyz`.
fn readyz(address: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "GET /readyz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
    (status, answer.rsplit("\r\n\r\n").next().unwrap().to_owned())
}

#[tokio::test]
async fn readyz_reports_a_role_that_gains_a_way_past_row_level_security() {
    let Some(db) = Scratch::empty("server").await else {
        return;
    };
    // A role of this test's own, as it is about to be changed.
    let name = format!("{}_app", db.name);
    role(&db.admin, &name, "NOSUPERUSER NOBYPASSRLS").await;
    let settings = Settings::new(&db);
    let app = settings.file("app", &db.url_of(&name));
    let owner = settings.file("owner", &db.owner_url);
    let key = settings.file("binding", &"ab".repeat(32));
    let migrated = settings.run(&["migrate"], &[(OWNER, &owner), (RUNTIME, &app)]);
    assert!(migrated.status.success(), "{}", text(&migrated.stderr));

    let blobs = settings.dir.join("blobs");
    let mut server = Server(
        settings
            .command(
                &["serve"],
                &[
                    (RUNTIME, &app),
                    ("OPENWORKPLACE_BINDING_KEY_FILE", &key),
                    ("OPENWORKPLACE_BLOB_DIR", blobs.to_str().unwrap()),
                    ("OPENWORKPLACE_SMTP_LISTEN", "127.0.0.1:0"),
                    ("OPENWORKPLACE_HTTP_LISTEN", "127.0.0.1:0"),
                    ("OPENWORKPLACE_SMTP_AUTH", "none"),
                ],
            )
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut log = BufReader::new(server.0.stderr.take().unwrap()).lines();
    let address = loop {
        let line = log.next().expect("the server stopped").unwrap();
        if let Some((_, address)) = line.split_once(" http=") {
            break address.trim().to_owned();
        }
    };
    // Keep reading, so the server never blocks on a full pipe.
    std::thread::spawn(move || log.for_each(drop));

    let (status, body) = readyz(&address);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"isolation\":true"), "{body}");
    execute(&db.admin, &format!("ALTER ROLE {name} BYPASSRLS"))
        .await
        .unwrap();
    let (status, body) = readyz(&address);
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("\"isolation\":false"), "{body}");
    assert!(body.contains("\"database\":true"), "{body}");

    drop(server);
    let admin = db.admin.clone();
    db.drop().await;
    execute(&admin, &format!("DROP ROLE {name}")).await.unwrap();
}
