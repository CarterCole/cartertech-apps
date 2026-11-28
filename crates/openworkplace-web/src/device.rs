//! This browser as a device of the identity: its keys, as kept in the browser, and
//! everything they sign. Nothing the server sends is signed without being checked or
//! built here.

use data_encoding::BASE64URL_NOPAD;
use kith_core::kel::{DeviceKind, Event, EventBody, verify_log};
use kith_core::keys::{KeyType, LocalSigner, Sig, VerifyOptions, verify_sig};
use kith_core::util::key_fingerprint;
use openworkplace_types::vault::hpke::X25519Secret;
use openworkplace_types::vault::rkey::{ReceiveKey, Window};
use openworkplace_types::vault::{ExchangeKey, encode_xkey};
use openworkplace_types::{AccountId, binding};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How long a receive-key record is valid.
pub const RECORD_LIFETIME: i64 = 30 * 24 * 60 * 60;
/// A record with less than this left is followed by the next one.
pub const RENEW_WITHIN: i64 = 7 * 24 * 60 * 60;
/// A record starts this long ago, so that a browser clock a little ahead of the
/// server's does not make a record that is not yet valid.
const CLOCK_SKEW: i64 = 5 * 60;
/// The longest device name the hub takes.
const MAX_NAME: usize = 40;

/// Why something was not done with the keys.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeviceError {
    /// What this browser stored cannot be read, or is for another identity.
    #[error("the keys stored in this browser cannot be used: {0}")]
    Stored(&'static str),
    /// The join request is not the one this browser made; nothing was signed.
    #[error("the request to add this browser was not signed: {0}")]
    Join(&'static str),
    /// Kith refused.
    #[error("{0}")]
    Kith(String),
}

fn kith(e: kith_core::Error) -> DeviceError {
    DeviceError::Kith(e.to_string())
}

/// A join request that has not finished.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingJoin {
    /// The hub's id of it.
    pub id: String,
    /// The approval page.
    pub url: String,
    /// The device name asked for.
    pub name: String,
}

/// What this browser keeps for one account. `js/glue.js` stores it sealed under a
/// non-extractable WebCrypto key; in the page the secrets are plain bytes, because Kith
/// signs and agrees on keys synchronously (`docs/design.md`, "Keys").
#[derive(Clone, Serialize, Deserialize)]
pub struct Stored {
    v: u32,
    /// The account.
    pub account: AccountId,
    /// Its identity.
    pub did: String,
    /// The signing key, as [`LocalSigner::to_json`] writes it.
    signing: Value,
    /// Every receive key's secret, oldest first, base64url. Old ones stay, to read old
    /// mail.
    receive: Vec<String>,
    /// Set once the key log has this browser.
    pub device_id: Option<String>,
    /// Set while joining.
    pub join: Option<PendingJoin>,
}

impl std::fmt::Debug for Stored {
    /// Never the keys.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stored")
            .field("account", &self.account)
            .field("device_id", &self.device_id)
            .finish_non_exhaustive()
    }
}

/// A join request as `GET /v1/join/{id}` reports it.
#[derive(Debug, Clone, Deserialize)]
pub struct JoinStatus {
    /// `waiting_for_identity`, `waiting_for_approval`, `done` or `failed`.
    pub state: String,
    /// Who claimed it.
    pub did: Option<String>,
    /// The `add_device` event, once claimed.
    pub event: Option<Value>,
    /// What to sign.
    pub message: Option<String>,
    /// Whether this device's proof has arrived.
    #[serde(default)]
    pub pop: bool,
    /// Why it failed.
    pub error: Option<String>,
}

fn secret(key: &ExchangeKey) -> String {
    BASE64URL_NOPAD.encode(&key.to_bytes())
}

fn xkey(key: &ExchangeKey) -> String {
    encode_xkey(&key.public())
}

impl Stored {
    /// New keys for this browser: a signing key and a first receive key.
    pub fn generate(account: AccountId, did: &str) -> Self {
        Stored {
            v: 1,
            account,
            did: did.to_owned(),
            signing: LocalSigner::generate(KeyType::Ed25519).to_json(),
            receive: vec![secret(&ExchangeKey::generate())],
            device_id: None,
            join: None,
        }
    }

    /// Read what was stored for `account`, which must be of identity `did`.
    pub fn decode(text: &str, account: AccountId, did: &str) -> Result<Self, DeviceError> {
        let stored: Stored =
            serde_json::from_str(text).map_err(|_| DeviceError::Stored("not readable"))?;
        if stored.v != 1 {
            return Err(DeviceError::Stored("made by another version"));
        }
        if stored.account != account || stored.did != did {
            return Err(DeviceError::Stored("made for another identity"));
        }
        stored.signer()?;
        if stored.receive_keys()?.is_empty() {
            return Err(DeviceError::Stored("no receive key"));
        }
        Ok(stored)
    }

    /// As stored.
    pub fn encode(&self) -> Result<String, DeviceError> {
        serde_json::to_string(self).map_err(|_| DeviceError::Stored("cannot be written"))
    }

    /// The signing key.
    pub fn signer(&self) -> Result<LocalSigner, DeviceError> {
        LocalSigner::from_json(&self.signing).map_err(|_| DeviceError::Stored("bad signing key"))
    }

    /// The receive keys, newest first.
    pub fn receive_keys(&self) -> Result<Vec<ExchangeKey>, DeviceError> {
        self.receive
            .iter()
            .rev()
            .map(|text| {
                BASE64URL_NOPAD
                    .decode(text.as_bytes())
                    .ok()
                    .and_then(|b| <[u8; 32]>::try_from(b).ok())
                    .map(ExchangeKey::from_bytes)
                    .ok_or(DeviceError::Stored("bad receive key"))
            })
            .collect()
    }

    /// The key's fingerprint, the code the person compares on the approval page.
    pub fn fingerprint(&self) -> Result<String, DeviceError> {
        Ok(key_fingerprint(&self.signer()?.id))
    }

    /// The receive key the join request names: the first one.
    fn join_xkey(&self) -> Result<String, DeviceError> {
        self.receive_keys()?
            .last()
            .map(xkey)
            .ok_or(DeviceError::Stored("no receive key"))
    }

    /// The body of `POST /v1/join`.
    pub fn join_request(&self, name: &str) -> Result<Value, DeviceError> {
        Ok(json!({"device": {
            "key": self.signer()?.id,
            "xkey": self.join_xkey()?,
            "name": name,
            "kind": "software",
            "aal": 1,
        }}))
    }

    /// Check a claimed join request and sign it: it must add exactly the device that was
    /// asked for to the signed-in identity, and the message must be that event's.
    pub fn sign_join(&self, status: &JoinStatus) -> Result<Sig, DeviceError> {
        let refused = |why| Err(DeviceError::Join(why));
        let Some(pending) = &self.join else {
            return refused("there is no request");
        };
        if status.did.as_deref() != Some(self.did.as_str()) {
            return refused("another identity claimed it");
        }
        let Some(event) = status
            .event
            .as_ref()
            .and_then(|e| serde_json::from_value::<Event>(e.clone()).ok())
        else {
            return refused("it holds no readable event");
        };
        if event.did.as_deref() != Some(self.did.as_str()) {
            return refused("its event is for another identity");
        }
        let EventBody::AddDevice { device } = &event.body else {
            return refused("its event does not add a device");
        };
        let signer = self.signer()?;
        let asked = device.key == signer.id
            && device.xkey.as_deref() == Some(self.join_xkey()?.as_str())
            && device.name == pending.name
            && device.kind == DeviceKind::Software
            && device.aal == 1
            && device.rp_id.is_none()
            && device.caps.iter().all(|c| c == "session" || c == "alias");
        if !asked {
            return refused("it adds another device than this browser asked for");
        }
        let message = event.signing_message().map_err(kith)?;
        if status.message.as_deref().map(str::as_bytes) != Some(message.as_slice()) {
            return refused("the message to sign is not its event's");
        }
        signer.sign(&message).map_err(kith)
    }

    /// The id under which a key log, verified here, has this browser as an active device.
    pub fn find_in_log(&self, log: &[Event]) -> Result<Option<String>, DeviceError> {
        let state = verify_log(log, &VerifyOptions::default()).map_err(kith)?;
        if state.did != self.did {
            return Err(DeviceError::Join("the key log is of another identity"));
        }
        let key = self.signer()?.id;
        Ok(state
            .devices
            .values()
            .find(|d| d.key == key && !state.revoked.contains(&d.id))
            .map(|d| d.id.clone()))
    }

    /// The receive-key record to register now, if any, given every record the server
    /// has. It may add a new receive key, which must be stored before the record is
    /// sent: mail sealed to a lost key cannot be read.
    pub fn next_record(
        &mut self,
        records: &[ReceiveKey],
        now: i64,
    ) -> Result<Option<ReceiveKey>, DeviceError> {
        let device = self
            .device_id
            .clone()
            .ok_or(DeviceError::Stored("not joined yet"))?;
        let signer = self.signer()?;
        // Only what this browser signed counts, whatever the server lists.
        let mine: Vec<&ReceiveKey> = records
            .iter()
            .filter(|r| r.did == self.did && r.device == device)
            .filter(|r| {
                r.sig.as_ref().is_some_and(|sig| {
                    sig.signer == signer.id
                        && r.signing_message()
                            .is_ok_and(|m| verify_sig(sig, &m, &VerifyOptions::default()).is_ok())
                })
            })
            .collect();
        let latest = mine.iter().max_by_key(|r| r.n).copied();
        let held: Vec<String> = self.receive_keys()?.iter().map(xkey).collect();
        if let Some(latest) = latest
            && latest.valid_at(now)
            && latest.exp.saturating_sub(now) > RENEW_WITHIN
            && held.contains(&latest.xkey)
        {
            return Ok(None);
        }
        // A key made for a record that never arrived is used before a new one.
        let unused = held
            .into_iter()
            .find(|key| mine.iter().all(|r| r.xkey != *key));
        let key = match unused {
            Some(key) => key,
            None => {
                let new = ExchangeKey::generate();
                self.receive.push(secret(&new));
                xkey(&new)
            }
        };
        ReceiveKey::next(
            &self.did,
            &device,
            latest,
            key,
            now.saturating_sub(CLOCK_SKEW),
            now.saturating_add(RECORD_LIFETIME),
            Window::All,
        )
        .and_then(|record| record.sign(&signer))
        .map(Some)
        .map_err(kith)
    }

    /// The body of `POST /api/session/device` for the nonce as received, on the page's
    /// own origin.
    pub fn binding(&self, origin: &str, nonce: &str) -> Result<Value, DeviceError> {
        let device = self
            .device_id
            .as_deref()
            .ok_or(DeviceError::Stored("not joined yet"))?;
        let message = binding::message(origin, self.account, &self.did, device, nonce);
        let signature = self.signer()?.sign(message.as_bytes()).map_err(kith)?;
        Ok(json!({"deviceId": device, "signature": signature}))
    }
}

/// A public, plain name for this browser from its user agent, such as "Firefox on Mac".
pub fn device_name(user_agent: &str) -> String {
    let first = |table: &[(&str, &'static str)], other| {
        table
            .iter()
            .find(|(mark, _)| user_agent.contains(mark))
            .map_or(other, |(_, name)| *name)
    };
    // Order matters: Edge and Opera say "Chrome" too, and Chrome says "Safari".
    let browser = first(
        &[
            ("Edg", "Edge"),
            ("OPR/", "Opera"),
            ("Firefox/", "Firefox"),
            ("FxiOS", "Firefox"),
            ("CriOS", "Chrome"),
            ("Chrome/", "Chrome"),
            ("Safari/", "Safari"),
        ],
        "Browser",
    );
    let system = first(
        &[
            ("iPhone", "iPhone"),
            ("iPad", "iPad"),
            ("Android", "Android"),
            ("Mac OS X", "Mac"),
            ("Windows", "Windows"),
            ("CrOS", "ChromeOS"),
            ("Linux", "Linux"),
        ],
        "",
    );
    let mut name = if system.is_empty() {
        browser.to_owned()
    } else {
        format!("{browser} on {system}")
    };
    name.truncate(MAX_NAME);
    name
}

#[cfg(test)]
mod tests {
    use kith_core::kel::{Device, new_inception, next_event};
    use kith_core::policy::SignerPolicy;

    use super::*;

    const NOW: i64 = 1_800_000_000;

    /// An identity with one manage key, and a browser of it that has asked to join.
    fn joining() -> (LocalSigner, Vec<Event>, Stored) {
        let manage = LocalSigner::generate(KeyType::P256);
        let policy = SignerPolicy::single(manage.id.clone());
        let mut inception = new_inception(policy.clone(), &policy, Vec::new());
        inception.sign(&manage).unwrap();
        let log = vec![inception];
        let did = verify_log(&log, &VerifyOptions::default()).unwrap().did;
        let mut stored = Stored::generate(AccountId([1; 16]), &did);
        stored.join = Some(PendingJoin {
            id: "j".into(),
            url: "u".into(),
            name: "Chrome on Mac".into(),
        });
        (manage, log, stored)
    }

    fn asked(stored: &Stored) -> Device {
        let request = stored.join_request("Chrome on Mac").unwrap();
        let mut device = request["device"].clone();
        device["id"] = json!("dev_1");
        device["caps"] = json!(["session", "alias"]);
        serde_json::from_value(device).unwrap()
    }

    fn claimed(log: &[Event], device: Device) -> (Event, JoinStatus) {
        let state = verify_log(log, &VerifyOptions::default()).unwrap();
        let event = next_event(&state, EventBody::AddDevice { device });
        let message = String::from_utf8(event.signing_message().unwrap()).unwrap();
        let status = JoinStatus {
            state: "waiting_for_approval".into(),
            did: Some(state.did),
            event: Some(serde_json::to_value(&event).unwrap()),
            message: Some(message),
            pop: false,
            error: None,
        };
        (event, status)
    }

    #[test]
    fn only_the_event_that_adds_this_browser_is_signed() {
        let (manage, mut log, stored) = joining();
        let (mut event, status) = claimed(&log, asked(&stored));
        let proof = stored.sign_join(&status).unwrap();
        // The proof and the approval make a log that has the browser.
        assert_eq!(stored.find_in_log(&log).unwrap(), None);
        event.add_sig(proof);
        event.sign(&manage).unwrap();
        log.push(event);
        assert_eq!(stored.find_in_log(&log).unwrap().as_deref(), Some("dev_1"));

        let (_, log, stored) = joining();
        let other = LocalSigner::generate(KeyType::Ed25519);
        let changes: [fn(&mut Device, &str); 6] = [
            |d, other| d.key = other.to_owned(),
            |d, _| d.xkey = Some(encode_xkey(&ExchangeKey::generate().public())),
            |d, _| d.xkey = None,
            |d, _| d.name = "another".into(),
            |d, _| d.aal = 2,
            |d, _| d.caps.push("revoke".into()),
        ];
        for change in changes {
            let mut device = asked(&stored);
            change(&mut device, &other.id);
            let (_, status) = claimed(&log, device);
            assert!(stored.sign_join(&status).is_err());
        }
        let (_, good) = claimed(&log, asked(&stored));
        let mut wrong = good.clone();
        wrong.did = Some("did:kith:someoneelse".into());
        assert!(stored.sign_join(&wrong).is_err());
        let mut wrong = good.clone();
        wrong.message = Some("openworkplace device binding v1".into());
        assert!(stored.sign_join(&wrong).is_err());
        let mut wrong = good;
        wrong.event = None;
        assert!(stored.sign_join(&wrong).is_err());
    }

    #[test]
    fn records_chain_and_renew_without_losing_a_key() {
        let (_, _, mut stored) = joining();
        stored.device_id = Some("dev_1".into());
        let first = stored.next_record(&[], NOW).unwrap().unwrap();
        assert_eq!((first.n, first.prev.as_deref()), (1, None));
        assert_eq!(first.xkey, stored.join_xkey().unwrap());
        assert!(first.valid_at(NOW) && stored.receive.len() == 1);
        let registered = vec![first.clone()];
        assert_eq!(stored.next_record(&registered, NOW).unwrap(), None);

        let later = first.exp - RENEW_WITHIN;
        let second = stored.next_record(&registered, later).unwrap().unwrap();
        assert_eq!(second.n, 2);
        assert_eq!(second.prev, Some(first.digest().unwrap()));
        assert!(second.xkey != first.xkey && stored.receive.len() == 2);
        // Not sent: the same key is used again.
        let again = stored.next_record(&registered, later).unwrap().unwrap();
        assert_eq!(again.xkey, second.xkey);
        assert_eq!(stored.receive.len(), 2);

        // A record this browser did not sign is not followed.
        let mut forged = second.clone();
        forged.n = 9;
        let third = stored
            .next_record(&[first.clone(), forged], later)
            .unwrap()
            .unwrap();
        assert_eq!(third.n, 2);
    }

    #[test]
    fn what_is_stored_reads_back_only_for_its_identity() {
        let stored = Stored::generate(AccountId([1; 16]), "did:kith:a");
        let text = stored.encode().unwrap();
        let back = Stored::decode(&text, AccountId([1; 16]), "did:kith:a").unwrap();
        assert_eq!(back.fingerprint().unwrap(), stored.fingerprint().unwrap());
        assert_eq!(stored.fingerprint().unwrap().len(), 14);
        assert!(Stored::decode(&text, AccountId([2; 16]), "did:kith:a").is_err());
        assert!(Stored::decode(&text, AccountId([1; 16]), "did:kith:b").is_err());
        assert!(Stored::decode("{}", AccountId([1; 16]), "did:kith:a").is_err());
        assert!(!format!("{stored:?}").contains(&stored.receive[0]));
    }

    #[test]
    fn a_browser_gets_a_plain_name() {
        let chrome = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                      (KHTML, like Gecko) Chrome/158.0 Safari/537.36";
        assert_eq!(device_name(chrome), "Chrome on Mac");
        assert_eq!(
            device_name("Mozilla/5.0 (Windows NT 10.0; rv:140.0) Gecko/20100101 Firefox/140.0"),
            "Firefox on Windows"
        );
        assert_eq!(device_name(""), "Browser");
    }
}
