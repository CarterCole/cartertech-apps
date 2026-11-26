//! A scratch database with the roles a deployment has: an owner that migrates and a
//! restricted role that the application connects as. Neither is a superuser, so row-level
//! security binds both. Also used by the tests of the other crates (`#[path]`).

#![allow(dead_code)]

use openworkplace_store::{PgStore, migrate};
use openworkplace_types::ObjectId;
use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, ConnectOptions, PgConnection};

/// The role that owns the schema.
pub const OWNER: &str = "openworkplace_test_owner";
/// The role the application connects as.
pub const APP: &str = "openworkplace_test_app";
/// The password of every test role. The test server holds nothing.
const PASSWORD: &str = "openworkplace-test";

/// Run statements on a new connection. Not logged: some tests search the log.
pub async fn execute(url: &str, statements: &str) -> sqlx::Result<u64> {
    let mut c = connect(url).await;
    let done = sqlx::raw_sql(AssertSqlSafe(statements.to_owned()))
        .execute(&mut c)
        .await?;
    Ok(done.rows_affected())
}

/// A connection that logs no statement.
pub async fn connect(url: &str) -> PgConnection {
    url.parse::<PgConnectOptions>()
        .unwrap()
        .disable_statement_logging()
        .connect()
        .await
        .unwrap()
}

/// Create a role of the test server, if it is not there yet. Roles belong to the whole
/// server, and tests run at once.
pub async fn role(admin: &str, name: &str, attributes: &str) {
    execute(
        admin,
        &format!(
            "DO $$ BEGIN CREATE ROLE {name} LOGIN PASSWORD '{PASSWORD}' {attributes}; \
             EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$"
        ),
    )
    .await
    .unwrap();
}

/// A database of its own.
pub struct Scratch {
    /// The test server's superuser, on its own database.
    pub admin: String,
    /// The database.
    pub name: String,
    /// The superuser on this database, which row-level security does not bind.
    pub url: String,
    /// The owner role.
    pub owner_url: String,
    /// The restricted role.
    pub app_url: String,
}

impl Scratch {
    /// An empty database owned by [`OWNER`], or `None` when no test server is configured.
    pub async fn empty(prefix: &str) -> Option<Scratch> {
        let Ok(admin) = std::env::var("OPENWORKPLACE_TEST_DATABASE_URL") else {
            eprintln!("skipped: OPENWORKPLACE_TEST_DATABASE_URL is not set");
            return None;
        };
        let name = format!("{prefix}_{}", ObjectId::random().unwrap());
        role(&admin, OWNER, "NOSUPERUSER NOBYPASSRLS").await;
        role(&admin, APP, "NOSUPERUSER NOBYPASSRLS").await;
        execute(&admin, &format!("CREATE DATABASE {name} OWNER {OWNER}"))
            .await
            .unwrap();
        let url = format!("{}/{name}", admin.rsplit_once('/').unwrap().0);
        let scratch = Scratch {
            owner_url: String::new(),
            app_url: String::new(),
            admin,
            name,
            url,
        };
        Some(Scratch {
            owner_url: scratch.url_of(OWNER),
            app_url: scratch.url_of(APP),
            ..scratch
        })
    }

    /// A migrated database.
    pub async fn migrated(prefix: &str) -> Option<Scratch> {
        let scratch = Scratch::empty(prefix).await?;
        migrate(&scratch.owner_url, APP).await.unwrap();
        // Migrating again changes nothing.
        migrate(&scratch.owner_url, APP).await.unwrap();
        Some(scratch)
    }

    /// The URL of this database for a test role.
    pub fn url_of(&self, role: &str) -> String {
        let server = self.url.rsplit_once('@').unwrap().1;
        format!("postgres://{role}:{PASSWORD}@{server}")
    }

    /// The application's store, which must pass its own isolation check.
    pub async fn store(&self) -> PgStore {
        let store = PgStore::connect(&self.app_url, 8).await.unwrap();
        store.verify_isolation().await.unwrap();
        store
    }

    /// Drop the database.
    pub async fn drop(self) {
        execute(
            &self.admin,
            &format!("DROP DATABASE {} WITH (FORCE)", self.name),
        )
        .await
        .unwrap();
    }
}
