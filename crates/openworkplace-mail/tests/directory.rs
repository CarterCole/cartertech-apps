//! Which keys mail is sealed to: only what the account's verified Kith key log and
//! signed receive-key records allow, whatever the database says. Runs only when
//! `OPENWORKPLACE_TEST_DATABASE_URL` is set (`scripts/test-db.sh`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod common;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::{Db, Holder, Person, now, public};
use kith_core::kel::{Event, EventBody, new_inception, next_event};
use kith_core::keys::{KeyType, LocalSigner};
use kith_core::policy::SignerPolicy;
use openworkplace_mail::{BindingKey, Directory, DirectoryError, LogSource, Marks};
use openworkplace_store::{CrossTenant, Store};
use openworkplace_types::AccountScope;
use openworkplace_types::vault::ExchangeKey;
use openworkplace_types::vault::rkey::ReceiveKey;
use openworkplace_types::vault::share::{Access, DeviceScope};

const DAY: i64 = 86_400;

fn binding() -> BindingKey {
    BindingKey::from_bytes([7; 32])
}

fn directory(db: &Db) -> Directory {
    Directory::new(Arc::new(db.store.clone()), binding())
}

async fn account(db: &Db) -> AccountScope {
    let tenant = db.store.create_tenant().await.unwrap();
    db.store.create_account(tenant).await.unwrap().scope()
}

/// An account bound to a new identity with one signing device and its record.
struct Bound {
    account: AccountScope,
    person: Person,
    phone: Holder,
    key: ExchangeKey,
    record: ReceiveKey,
}

async fn bound(db: &Db, d: &Directory) -> Bound {
    let account = account(db).await;
    let mut person = Person::new();
    let phone = person.device("phone", None);
    let key = ExchangeKey::generate();
    let record = phone.record(&person.did(), None, &key, now() - 10, now() + DAY);
    d.bind(account, &person.did(), Some(person.log.clone()))
        .await
        .unwrap();
    d.register(account, std::slice::from_ref(&record))
        .await
        .unwrap();
    Bound {
        account,
        person,
        phone,
        key,
        record,
    }
}

async fn keys(d: &Directory, account: AccountScope) -> Result<BTreeSet<[u8; 32]>, String> {
    d.recipients(account)
        .await
        .map(|r| r.keys.iter().map(|k| k.key).collect())
        .map_err(|e| e.code().to_owned())
}

fn set(keys: &[&ExchangeKey]) -> BTreeSet<[u8; 32]> {
    keys.iter().map(|k| public(k)).collect()
}

async fn refused(d: &Directory, account: AccountScope, record: ReceiveKey, why: &str) {
    let e = d.register(account, &[record]).await.unwrap_err();
    assert!(matches!(e, DirectoryError::Refused(_)), "{why}: {e}");
    assert!(e.to_string().contains(why), "{why}: {e}");
}

#[tokio::test]
async fn an_account_without_an_identity_or_a_record_has_no_recipient() {
    let Some(db) = Db::new().await else { return };
    let d = directory(&db);
    let a = account(&db).await;
    assert_eq!(keys(&d, a).await.unwrap_err(), "no_identity");
    let mut person = Person::new();
    // The key log's xkey alone is not a signed receive-key record.
    let phone = person.device("phone", Some(&ExchangeKey::generate()));
    d.bind(a, &person.did(), Some(person.log.clone()))
        .await
        .unwrap();
    assert_eq!(keys(&d, a).await.unwrap_err(), "no_recipient_key");
    let key = ExchangeKey::generate();
    let record = phone.record(&person.did(), None, &key, now() - 10, now() + DAY);
    assert_eq!(
        d.register(a, std::slice::from_ref(&record)).await.unwrap(),
        1
    );
    assert_eq!(keys(&d, a).await.unwrap(), set(&[&key]));
    // The same record again changes nothing.
    assert_eq!(d.register(a, &[record]).await.unwrap(), 0);
    db.drop().await;
}

#[tokio::test]
async fn binding_takes_only_the_named_identity_s_own_log_and_only_once() {
    let Some(db) = Db::new().await else { return };
    let d = directory(&db);
    let a = account(&db).await;
    let (person, other) = (Person::new(), Person::new());
    for log in [other.log.clone(), vec![]] {
        let e = d.bind(a, &person.did(), Some(log)).await.unwrap_err();
        assert!(matches!(e, DirectoryError::Refused(_)), "{e}");
    }
    let mut broken = person.log.clone();
    broken[0].sigs.clear();
    assert!(d.bind(a, &person.did(), Some(broken)).await.is_err());
    assert!(d.bind(a, &person.did(), None).await.is_err(), "no hub");
    d.bind(a, &person.did(), Some(person.log.clone()))
        .await
        .unwrap();
    for p in [&person, &other] {
        assert!(d.bind(a, &p.did(), Some(p.log.clone())).await.is_err());
    }
    db.drop().await;
}

#[tokio::test]
async fn registration_follows_kith_s_rules() {
    let Some(db) = Db::new().await else { return };
    let d = directory(&db);
    let mut b = bound(&db, &d).await;
    let did = b.person.did();
    let (a, t) = (b.account, now());
    let fresh = ExchangeKey::generate();
    let second = b
        .phone
        .record(&did, Some(&b.record), &fresh, t - 5, t + DAY);

    let mut unsigned = second.clone();
    unsigned.sig = None;
    refused(&d, a, unsigned, "unsigned").await;
    // Signed by another key, claiming this device.
    let impostor = Holder {
        id: "phone".into(),
        signer: Person::new().manage,
    };
    let forged = impostor.record(&did, Some(&b.record), &fresh, t - 5, t + DAY);
    refused(&d, a, forged, "own key").await;
    let mut changed = second.clone();
    changed.xkey = ExchangeKey::generate().public_did_key();
    assert!(d.register(a, &[changed]).await.is_err());
    let foreign = b
        .phone
        .record(&Person::new().did(), None, &fresh, t - 5, t + DAY);
    refused(&d, a, foreign, "another identity").await;
    let unknown = Holder {
        id: "ghost".into(),
        signer: b.phone.signer.clone(),
    };
    refused(
        &d,
        a,
        unknown.record(&did, None, &fresh, t - 5, t + DAY),
        "revoked or unknown",
    )
    .await;
    let expired = b.phone.record(&did, Some(&b.record), &fresh, t - 20, t - 1);
    refused(&d, a, expired, "expired").await;
    let skipped = b.phone.record(&did, Some(&second), &fresh, t - 5, t + DAY);
    assert_eq!(skipped.n, 3);
    refused(&d, a, skipped.clone(), "does not follow").await;
    let twin = b
        .phone
        .record(&did, None, &ExchangeKey::generate(), t - 5, t + DAY);
    refused(&d, a, twin, "two receive-key records").await;
    // A low-order point cannot be wrapped to.
    let mut low = second.clone();
    low.xkey = openworkplace_types::vault::encode_xkey(&[0; 32]);
    let low = low.sign(&b.phone.signer).unwrap();
    assert!(d.register(a, &[low]).await.is_err());
    assert_eq!(keys(&d, a).await.unwrap(), set(&[&b.key]));

    // A chain registers at once, and the newest valid key is used.
    let third_key = ExchangeKey::generate();
    let third = b
        .phone
        .record(&did, Some(&second), &third_key, t - 5, t + DAY);
    assert_eq!(d.register(a, &[third, second.clone()]).await.unwrap(), 2);
    assert_eq!(keys(&d, a).await.unwrap(), set(&[&third_key]));
    refused(&d, a, second, "rolled back").await;
    refused(&d, a, b.record.clone(), "rolled back").await;

    b.person.revoke("phone");
    d.update_log(a, Some(b.person.log.clone())).await.unwrap();
    assert_eq!(keys(&d, a).await.unwrap_err(), "no_recipient_key");
    let late = b.phone.record(&did, None, &fresh, t - 5, t + DAY);
    refused(&d, a, late, "revoked or unknown").await;
    db.drop().await;
}

#[tokio::test]
async fn receive_only_devices_come_from_the_key_log_and_refuse_records() {
    let Some(db) = Db::new().await else { return };
    let d = directory(&db);
    let mut b = bound(&db, &d).await;
    let kit = ExchangeKey::generate();
    b.person.kit("kit", &kit);
    d.update_log(b.account, Some(b.person.log.clone()))
        .await
        .unwrap();
    assert_eq!(keys(&d, b.account).await.unwrap(), set(&[&b.key, &kit]));
    let holder = Holder {
        id: "kit".into(),
        signer: b.phone.signer.clone(),
    };
    let record = holder.record(&b.person.did(), None, &b.key, now() - 5, now() + DAY);
    refused(&d, b.account, record, "does not rotate").await;
    b.person.revoke("phone");
    d.update_log(b.account, Some(b.person.log.clone()))
        .await
        .unwrap();
    assert_eq!(keys(&d, b.account).await.unwrap(), set(&[&kit]));
    b.person.revoke("kit");
    d.update_log(b.account, Some(b.person.log.clone()))
        .await
        .unwrap();
    assert_eq!(keys(&d, b.account).await.unwrap_err(), "no_recipient_key");
    db.drop().await;
}

#[tokio::test]
async fn a_key_log_is_only_ever_extended() {
    let Some(db) = Db::new().await else { return };
    let d = directory(&db);
    let mut b = bound(&db, &d).await;
    let a = b.account;
    let old = b.person.log.clone();
    let mut fork = b.person.fork();
    b.person.revoke("phone");
    d.update_log(a, Some(b.person.log.clone())).await.unwrap();
    // The same log again is fine and changes nothing.
    let again = d.update_log(a, Some(b.person.log.clone())).await.unwrap();
    assert!(!again.changed);
    fork.link("mailto:fork@example.com");
    fork.link("mailto:longer@example.com");
    let mut unsigned = b.person.fork();
    unsigned.link("mailto:x@example.com");
    unsigned.log.last_mut().unwrap().sigs.clear();
    // A fresh process knows only the database, and still refuses.
    for d in [&d, &directory(&db)] {
        for (log, why) in [
            (old.clone(), "older"),
            (fork.log.clone(), "forks"),
            (unsigned.log.clone(), "verify"),
            (Person::new().log, "forks"),
        ] {
            let e = d.update_log(a, Some(log)).await.unwrap_err();
            assert!(matches!(e, DirectoryError::Refused(_)), "{why}: {e}");
            assert!(e.to_string().contains(why), "{why}: {e}");
        }
    }
    assert_eq!(keys(&d, a).await.unwrap_err(), "no_recipient_key");
    db.drop().await;
}

#[tokio::test]
async fn an_expired_record_in_the_database_gets_nothing() {
    let Some(db) = Db::new().await else { return };
    let d = directory(&db);
    let b = bound(&db, &d).await;
    let did = b.person.did();
    let lapsed = b.phone.record(&did, None, &b.key, now() - 100, now() - 1);
    db.sql(&format!(
        "UPDATE receive_key SET record = '{}'",
        serde_json::to_string(&lapsed).unwrap()
    ))
    .await;
    assert_eq!(
        keys(&directory(&db), b.account).await.unwrap_err(),
        "no_recipient_key"
    );
    db.drop().await;
}

fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

#[tokio::test]
async fn the_database_cannot_inject_a_recipient() {
    let Some(db) = Db::new().await else { return };
    let d = directory(&db);
    let victim = bound(&db, &d).await;
    let attacker = bound(&db, &d).await;
    let (v, did) = (victim.account, victim.person.did());
    let honest = json(&victim.record);
    let set_record = |record: String| {
        format!(
            "UPDATE receive_key SET record = '{record}' WHERE record LIKE '%{did}%' \
             OR record = 'tampered'"
        )
    };
    let t = now();

    // The attacker's key in a record for the victim's device, signed by the attacker,
    // and the honest record with only the key swapped.
    let forger = Holder {
        id: "phone".into(),
        signer: attacker.phone.signer.clone(),
    };
    let forged = forger.record(&did, None, &attacker.key, t - 5, t + DAY);
    let mut swapped = victim.record.clone();
    swapped.xkey = attacker.key.public_did_key();
    for record in [json(&forged), json(&swapped)] {
        assert_eq!(db.sql(&set_record(record)).await, 1);
        for d in [&d, &directory(&db)] {
            assert_eq!(keys(d, v).await.unwrap_err(), "untrusted_keys");
        }
        db.sql(&format!(
            "UPDATE receive_key SET record = '{honest}' WHERE record LIKE '%{did}%'"
        ))
        .await;
    }
    assert_eq!(keys(&d, v).await.unwrap(), set(&[&victim.key]));

    // The attacker's whole key log, then also the DID, then also the attacker's binding.
    let theirs = attacker.person.did();
    let victim_row = format!("key_log LIKE '%{}%'", victim.person.manage.id);
    let attacker_log = json(&attacker.person.log);
    for change in [
        format!("UPDATE account_identity SET key_log = '{attacker_log}' WHERE {victim_row}"),
        format!("UPDATE account_identity SET did = '{theirs}' WHERE did = '{did}'"),
        format!(
            "UPDATE account_identity v SET binding = o.binding FROM account_identity o \
             WHERE o.did = '{theirs}' AND v.did = '{theirs}' AND o.account_no > v.account_no"
        ),
    ] {
        db.sql(&change).await;
        db.sql(&format!(
            "UPDATE receive_key r SET record = '{}' FROM account_identity i \
             WHERE i.account_no = r.account_no AND r.record LIKE '%{did}%'",
            json(&attacker.record)
        ))
        .await;
        for d in [&d, &directory(&db)] {
            assert_eq!(keys(d, v).await.unwrap_err(), "untrusted_keys", "{change}");
        }
    }
    assert_eq!(
        keys(&d, attacker.account).await.unwrap(),
        set(&[&attacker.key])
    );
    db.drop().await;
}

#[tokio::test]
async fn a_running_server_notices_a_rolled_back_database() {
    let Some(db) = Db::new().await else { return };
    let d = directory(&db);
    let mut b = bound(&db, &d).await;
    let did = b.person.did();
    let kit = ExchangeKey::generate();
    b.person.kit("kit", &kit);
    d.update_log(b.account, Some(b.person.log.clone()))
        .await
        .unwrap();
    let next_key = ExchangeKey::generate();
    let second = b
        .phone
        .record(&did, Some(&b.record), &next_key, now() - 5, now() + DAY);
    d.register(b.account, &[second]).await.unwrap();
    assert_eq!(keys(&d, b.account).await.unwrap(), set(&[&next_key, &kit]));
    // The newer record is deleted: the older key does not come back.
    assert_eq!(db.sql("DELETE FROM receive_key WHERE n = 2").await, 1);
    assert_eq!(keys(&d, b.account).await.unwrap_err(), "untrusted_keys");

    let c = bound(&db, &d).await;
    let mut person = c.person;
    let before = json(&person.log);
    let spare = ExchangeKey::generate();
    person.kit("spare", &spare);
    person.revoke("phone");
    d.update_log(c.account, Some(person.log.clone()))
        .await
        .unwrap();
    assert_eq!(keys(&d, c.account).await.unwrap(), set(&[&spare]));
    // The log is rolled back to before the revocation.
    db.sql(&format!(
        "UPDATE account_identity SET key_log = '{before}' WHERE did = '{}'",
        person.did()
    ))
    .await;
    assert_eq!(keys(&d, c.account).await.unwrap(), set(&[&spare]));
    db.drop().await;
}

/// A server that keeps its key state in `dir`, as one started now would.
fn restarted(db: &Db, dir: &std::path::Path) -> Directory {
    directory(db).with_marks(Marks::open(dir).unwrap())
}

fn state_dir(db: &Db) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("ow-marks-{}", db.name))
}

#[tokio::test]
async fn after_a_restart_a_rolled_back_database_does_not_revive_a_revoked_device() {
    let Some(db) = Db::new().await else { return };
    let dir = state_dir(&db);
    let d = restarted(&db, &dir);
    let mut b = bound(&db, &d).await;
    let did = b.person.did();
    let kit = ExchangeKey::generate();
    b.person.kit("kit", &kit);
    let before = json(&b.person.log);
    d.update_log(b.account, Some(b.person.log.clone()))
        .await
        .unwrap();
    b.person.revoke("phone");
    d.update_log(b.account, Some(b.person.log.clone()))
        .await
        .unwrap();
    assert_eq!(keys(&d, b.account).await.unwrap(), set(&[&kit]));
    let roll_back = format!("UPDATE account_identity SET key_log = '{before}' WHERE did = '{did}'");
    db.sql(&roll_back).await;
    // Without the state kept outside the database, a new process believes it.
    assert_eq!(
        keys(&directory(&db), b.account).await.unwrap(),
        set(&[&b.key, &kit])
    );
    let d = restarted(&db, &dir);
    assert_eq!(keys(&d, b.account).await.unwrap(), set(&[&kit]));
    // And the database is put right.
    let stored = db.store.identity(b.account).await.unwrap().unwrap();
    assert_eq!(stored.log, json(&b.person.log));
    // A log that forks from the one seen is not taken either.
    let mut fork = Person {
        manage: b.person.manage.clone(),
        log: serde_json::from_str(&before).unwrap(),
    };
    fork.link("mailto:a@example.com");
    fork.link("mailto:b@example.com");
    db.sql(&format!(
        "UPDATE account_identity SET key_log = '{}' WHERE did = '{did}'",
        json(&fork.log)
    ))
    .await;
    let d = restarted(&db, &dir);
    assert_eq!(keys(&d, b.account).await.unwrap_err(), "untrusted_keys");
    std::fs::remove_dir_all(dir).unwrap();
    db.drop().await;
}

#[tokio::test]
async fn after_a_restart_an_earlier_receive_key_or_scope_does_not_come_back() {
    let Some(db) = Db::new().await else { return };
    let dir = state_dir(&db);
    let d = restarted(&db, &dir);
    let b = bound(&db, &d).await;
    let did = b.person.did();
    let next_key = ExchangeKey::generate();
    let second = b
        .phone
        .record(&did, Some(&b.record), &next_key, now() - 5, now() + DAY);
    d.register(b.account, &[second]).await.unwrap();
    // Deleted before any mail used it, and the server started again.
    assert_eq!(db.sql("DELETE FROM receive_key WHERE n = 2").await, 1);
    let d = restarted(&db, &dir);
    assert_eq!(keys(&d, b.account).await.unwrap_err(), "untrusted_keys");
    // Nor another second record in its place.
    let other = b.phone.record(
        &did,
        Some(&b.record),
        &ExchangeKey::generate(),
        now() - 5,
        now() + DAY,
    );
    let e = d.register(b.account, &[other]).await.unwrap_err();
    assert!(matches!(e, DirectoryError::Refused(_)), "{e}");

    // A device limited to no container stays limited when the record is deleted.
    let c = bound(&db, &d).await;
    let nothing = Access::Only(BTreeSet::new());
    let scope = DeviceScope::new(&c.person.did(), "phone", 1, nothing, now() - 5)
        .sign(&c.person.manage)
        .unwrap();
    d.set_device_scope(c.account, &scope).await.unwrap();
    assert_eq!(keys(&d, c.account).await.unwrap_err(), "no_recipient_key");
    assert_eq!(db.sql("DELETE FROM device_scope").await, 1);
    let d = restarted(&db, &dir);
    assert_eq!(keys(&d, c.account).await.unwrap_err(), "no_recipient_key");
    std::fs::remove_dir_all(dir).unwrap();
    db.drop().await;
}

#[tokio::test]
async fn damaged_key_state_gives_no_keys() {
    let Some(db) = Db::new().await else { return };
    let dir = state_dir(&db);
    let d = restarted(&db, &dir);
    let b = bound(&db, &d).await;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        std::fs::write(path, b"{").unwrap();
    }
    let d = restarted(&db, &dir);
    assert_eq!(keys(&d, b.account).await.unwrap_err(), "key_state");
    std::fs::remove_dir_all(dir).unwrap();
    db.drop().await;
}

#[tokio::test]
async fn a_rotation_that_revokes_every_device_is_acted_on() {
    let Some(db) = Db::new().await else { return };
    let d = directory(&db);
    let a = account(&db).await;
    // An identity whose rotation key is kept.
    let manage = LocalSigner::generate(KeyType::Ed25519);
    let rotation = LocalSigner::generate(KeyType::Ed25519);
    let next = SignerPolicy::single(&rotation.id);
    let mut inception = new_inception(SignerPolicy::single(&manage.id), &next, vec![]);
    inception.sign(&manage).unwrap();
    let mut person = Person {
        manage,
        log: vec![inception],
    };
    let phone = person.device("phone", None);
    let key = ExchangeKey::generate();
    let record = phone.record(&person.did(), None, &key, now() - 10, now() + DAY);
    d.bind(a, &person.did(), Some(person.log.clone()))
        .await
        .unwrap();
    d.register(a, &[record]).await.unwrap();
    let mut rotate = next_event(
        &person.state(),
        EventBody::Rotate {
            rotation: next,
            manage: SignerPolicy::single(&person.manage.id),
            next: SignerPolicy::single(LocalSigner::generate(KeyType::Ed25519).id).digest(),
            revoke_devices: true,
        },
    );
    rotate.sign(&rotation).unwrap();
    person.log.push(rotate);
    assert!(person.state().revoked.contains("phone"));
    d.update_log(a, Some(person.log.clone())).await.unwrap();
    assert_eq!(keys(&d, a).await.unwrap_err(), "no_recipient_key");
    db.drop().await;
}

/// A hub that serves what the test puts there, or nothing.
#[derive(Default)]
struct FakeHub(Mutex<Option<Vec<Event>>>);

impl FakeHub {
    fn serve(&self, log: Option<&[Event]>) {
        *self.0.lock().unwrap() = log.map(<[Event]>::to_vec);
    }
}

#[async_trait]
impl LogSource for FakeHub {
    async fn fetch(&self, _did: &str) -> Result<Vec<Event>, String> {
        self.0.lock().unwrap().clone().ok_or_else(|| "down".into())
    }
}

#[tokio::test]
async fn with_a_hub_a_log_that_is_not_refreshed_goes_stale() {
    let Some(db) = Db::new().await else { return };
    let mut b = bound(&db, &directory(&db)).await;
    let hub = Arc::new(FakeHub::default());
    let max_age = Duration::from_millis(600);
    let d = directory(&db).with_hub(hub.clone(), max_age);
    // Down from the start: the stored log was never refreshed.
    assert_eq!(keys(&d, b.account).await.unwrap_err(), "stale_key_log");
    hub.serve(Some(&b.person.log));
    assert_eq!(keys(&d, b.account).await.unwrap(), set(&[&b.key]));
    // Within the bound an outage is ridden out; past it, refused.
    hub.serve(None);
    assert!(keys(&d, b.account).await.is_ok());
    tokio::time::sleep(max_age).await;
    assert_eq!(keys(&d, b.account).await.unwrap_err(), "stale_key_log");
    // An older or forked log from the hub is no refresh.
    hub.serve(Some(&b.person.log[..1]));
    assert_eq!(keys(&d, b.account).await.unwrap_err(), "stale_key_log");
    let mut fork = Person {
        manage: b.person.manage.clone(),
        log: b.person.log[..1].to_vec(),
    };
    fork.link("mailto:a@example.com");
    fork.link("mailto:b@example.com");
    hub.serve(Some(&fork.log));
    assert_eq!(keys(&d, b.account).await.unwrap_err(), "stale_key_log");
    // A revocation arrives from the hub and is kept in the database.
    b.person.revoke("phone");
    hub.serve(Some(&b.person.log));
    assert_eq!(keys(&d, b.account).await.unwrap_err(), "no_recipient_key");
    let stored = db.store.identity(b.account).await.unwrap().unwrap();
    assert_eq!(stored.log, json(&b.person.log));
    // Binding can fetch from the hub too.
    let a = account(&db).await;
    let person = Person::new();
    hub.serve(Some(&person.log));
    d.bind(a, &person.did(), None).await.unwrap();
    db.drop().await;
}
