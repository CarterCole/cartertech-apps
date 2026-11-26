//! Throwaway Kith identities and a scratch database for the tests.

#![allow(dead_code)]

use std::time::{SystemTime, UNIX_EPOCH};

use kith_core::kel::{
    Device, DeviceKind, Event, EventBody, KeyState, new_inception, next_event, verify_log,
};
use kith_core::keys::{KeyType, LocalSigner, VerifyOptions};
use kith_core::policy::SignerPolicy;
use openworkplace_store::PgStore;
use openworkplace_types::ObjectId;
use openworkplace_types::vault::ExchangeKey;
use openworkplace_types::vault::hpke::X25519Secret;
use openworkplace_types::vault::rkey::{ReceiveKey, Window};
use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, PgConnection};

pub fn now() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

/// A database of its own, or `None` when no test server is configured.
pub struct Db {
    pub store: PgStore,
    pub url: String,
    admin: String,
    pub name: String,
}

impl Db {
    pub async fn new() -> Option<Db> {
        let Ok(admin) = std::env::var("OPENWORKPLACE_TEST_DATABASE_URL") else {
            eprintln!("skipped: OPENWORKPLACE_TEST_DATABASE_URL is not set");
            return None;
        };
        let name = format!("mail_{}", ObjectId::random().unwrap());
        let mut c = PgConnection::connect(&admin).await.unwrap();
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut c)
            .await
            .unwrap();
        let url = format!("{}/{name}", admin.rsplit_once('/').unwrap().0);
        let store = PgStore::connect(&url, 8).await.unwrap();
        store.migrate().await.unwrap();
        Some(Db {
            store,
            url,
            admin,
            name,
        })
    }

    /// Run SQL as someone who can write to the database would.
    pub async fn sql(&self, statement: &str) -> u64 {
        // Not logged: the tests search the log for what mail holds.
        let mut c: PgConnection = self
            .url
            .parse::<PgConnectOptions>()
            .unwrap()
            .disable_statement_logging()
            .connect()
            .await
            .unwrap();
        sqlx::query(AssertSqlSafe(statement.to_owned()))
            .execute(&mut c)
            .await
            .unwrap()
            .rows_affected()
    }

    pub async fn drop(self) {
        self.store.close().await;
        let mut c = PgConnection::connect(&self.admin).await.unwrap();
        sqlx::query(AssertSqlSafe(format!(
            "DROP DATABASE {} WITH (FORCE)",
            self.name
        )))
        .execute(&mut c)
        .await
        .unwrap();
    }
}

/// A signing device of a [`Person`].
pub struct Holder {
    pub id: String,
    pub signer: LocalSigner,
}

impl Holder {
    /// The signed receive-key record after `prev`, for a fresh or given key.
    pub fn record(
        &self,
        did: &str,
        prev: Option<&ReceiveKey>,
        key: &ExchangeKey,
        nbf: i64,
        exp: i64,
    ) -> ReceiveKey {
        ReceiveKey::next(
            did,
            &self.id,
            prev,
            key.public_did_key(),
            nbf,
            exp,
            Window::All,
        )
        .unwrap()
        .sign(&self.signer)
        .unwrap()
    }
}

/// A Kith identity with its keys.
pub struct Person {
    pub manage: LocalSigner,
    pub log: Vec<Event>,
}

impl Person {
    pub fn new() -> Person {
        let manage = LocalSigner::generate(KeyType::Ed25519);
        let next = SignerPolicy::single(LocalSigner::generate(KeyType::Ed25519).id);
        let mut inception = new_inception(SignerPolicy::single(&manage.id), &next, vec![]);
        inception.sign(&manage).unwrap();
        Person {
            manage,
            log: vec![inception],
        }
    }

    pub fn state(&self) -> KeyState {
        verify_log(&self.log, &VerifyOptions::default()).unwrap()
    }

    pub fn did(&self) -> String {
        self.state().did
    }

    fn add(&mut self, id: &str, signer: &LocalSigner, caps: &[&str], xkey: Option<String>) {
        let device = Device {
            id: id.into(),
            key: signer.id.clone(),
            name: id.into(),
            kind: DeviceKind::Software,
            aal: 1,
            caps: caps.iter().map(|c| (*c).to_owned()).collect(),
            rp_id: None,
            xkey,
        };
        let mut event = next_event(&self.state(), EventBody::AddDevice { device });
        event.sign(&self.manage).unwrap();
        event.sign(signer).unwrap();
        self.log.push(event);
    }

    /// A device that signs, and so rotates receive keys.
    pub fn device(&mut self, id: &str, xkey: Option<&ExchangeKey>) -> Holder {
        let signer = LocalSigner::generate(KeyType::Ed25519);
        let xkey = xkey.map(ExchangeKey::public_did_key);
        self.add(id, &signer, &["session"], xkey);
        Holder {
            id: id.into(),
            signer,
        }
    }

    /// A receive-only device, such as a recovery kit.
    pub fn kit(&mut self, id: &str, xkey: &ExchangeKey) {
        let signer = LocalSigner::generate(KeyType::Ed25519);
        self.add(id, &signer, &[], Some(xkey.public_did_key()));
    }

    pub fn revoke(&mut self, id: &str) {
        let mut event = next_event(
            &self.state(),
            EventBody::RevokeDevice {
                device_id: id.into(),
                reason: None,
            },
        );
        event.sign(&self.manage).unwrap();
        self.log.push(event);
    }

    /// Any further event, to make logs differ.
    pub fn link(&mut self, alias: &str) {
        let mut event = next_event(
            &self.state(),
            EventBody::AliasLink {
                alias: alias.into(),
            },
        );
        event.sign(&self.manage).unwrap();
        self.log.push(event);
    }

    pub fn fork(&self) -> Person {
        Person {
            manage: self.manage.clone(),
            log: self.log.clone(),
        }
    }
}

/// The public half of a key.
pub fn public(key: &ExchangeKey) -> [u8; 32] {
    key.public()
}
