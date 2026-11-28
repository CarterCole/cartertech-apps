//! Shared mailboxes in the browser: the keys kept here, and every change this browser
//! signs. What to sign is `openworkplace_types::sharing`; what the answers mean is
//! [`crate::team`].

use std::collections::BTreeMap;

use kith_core::grants::{RekeyReason, Replica};
use kith_core::kel::{Event, KeyState};
use leptos::prelude::*;
use openworkplace_types::AccountId;
use openworkplace_types::shared::{identity_node, mailbox_node};
use openworkplace_types::sharing::{
    self, AddMember, GrantLog, Keyring, MailboxKeys, Past, Person, Reader, Signing,
};
use openworkplace_types::vault::ring::GroupKeyring;
use openworkplace_types::vault::share::HistoryGrant;
use serde_json::{Value, json};

use super::mailbox::State;
use super::{glue, http};
use crate::api::{self, Account, Failure};
use crate::team::{self, Checking, MailboxState, PendingList, Shares};

/// Why something about sharing did not happen.
pub enum Trouble {
    /// A request failed.
    Server(Failure),
    /// This browser would not, or could not.
    Here(String),
}

impl From<Failure> for Trouble {
    fn from(f: Failure) -> Self {
        Trouble::Server(f)
    }
}

impl From<sharing::SharingError> for Trouble {
    fn from(e: sharing::SharingError) -> Self {
        Trouble::Here(format!("{e}."))
    }
}

impl From<String> for Trouble {
    fn from(why: String) -> Self {
        Trouble::Here(why)
    }
}

fn here(why: &str) -> Trouble {
    Trouble::Here(why.to_owned())
}

type Done<T> = Result<T, Trouble>;

/// This session: who signs, and as which device.
fn session(state: State) -> Done<std::sync::Arc<super::mailbox::Open>> {
    state
        .open
        .try_get_value()
        .ok_or_else(|| here("The app is closing."))
}

/// Sign something with this browser's device key.
fn signed<T>(
    state: State,
    make: impl FnOnce(&Signing<'_>) -> Result<T, sharing::SharingError>,
) -> Done<T> {
    let open = session(state)?;
    let device = open
        .session
        .device_id
        .as_deref()
        .ok_or_else(|| here("This browser is not bound to a device."))?;
    Ok(make(&Signing {
        did: &open.session.did,
        device,
        signer: &open.signer,
        now: glue::now(),
    })?)
}

async fn get<T: serde::de::DeserializeOwned>(url: &str, what: &'static str) -> Done<T> {
    Ok(api::shape(http::get(url).await?, what)?)
}

async fn post(url: &str, body: &impl serde::Serialize) -> Done<Value> {
    let body = serde_json::to_value(body).map_err(|_| here("The request could not be written."))?;
    Ok(http::post(url, Some(&body)).await?)
}

/// A query parameter's value, percent-encoded.
fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

// ------------------------------------------------------------------ the keys kept here

fn ring_name(account: AccountId) -> String {
    format!("shared:{account}")
}

/// Change the keys this browser keeps, one tab at a time, and keep them in the page.
async fn change_ring<T>(state: State, change: impl FnOnce(&mut Keyring) -> Done<T>) -> Done<T> {
    let name = ring_name(session(state)?.session.account_id);
    let storage = |e: String| Trouble::Here(format!("This browser's storage failed: {e}"));
    let _lock = glue::lock(&name).await.map_err(storage)?;
    let mut ring: Keyring = match glue::db_get(&name).await.map_err(storage)? {
        Some(text) => serde_json::from_str(&text)
            .map_err(|_| here("The mailbox keys stored in this browser cannot be read."))?,
        None => Keyring::default(),
    };
    let done = change(&mut ring)?;
    let text =
        serde_json::to_string(&ring).map_err(|_| here("The mailbox keys could not be written."))?;
    glue::db_put(&name, &text).await.map_err(storage)?;
    let _ = state.keyring.try_set_value(ring);
    Ok(done)
}

/// An organisation's sharing log, verified here and never shorter than seen before.
pub async fn followed(state: State, org: &str) -> Done<Replica> {
    // What was seen before this log was asked for: another request may see a newer one
    // meanwhile, which is no reason to refuse this answer.
    let held = change_ring(state, |ring| Ok(ring.heads.get(org).cloned())).await?;
    let log: GrantLog = get(
        &format!("/api/grant-log/{}", encoded(org)),
        "the sharing log",
    )
    .await?;
    let replica = sharing::follow(&log, org, held.as_ref(), glue::now())?;
    change_ring(state, |ring| {
        if let Some(head) = sharing::head_of(&replica)
            && ring.heads.get(org).is_none_or(|h| h.seq < head.seq)
        {
            ring.heads.insert(org.to_owned(), head);
        }
        Ok(())
    })
    .await?;
    Ok(replica)
}

/// An identity's key state, from its log, verified.
async fn key_state(did: &str) -> Done<KeyState> {
    let log: Vec<Event> = get(&format!("/v1/kel/{}", encoded(did)), "a key log").await?;
    Ok(sharing::verified_identity(did, &log)?)
}

/// Take the key shares sealed to this browser that it has not taken yet. Answers why
/// any was refused.
pub async fn sync_keys(state: State) -> Done<Vec<String>> {
    let open = session(state)?;
    let device = open
        .session
        .device_id
        .clone()
        .ok_or_else(|| here("This browser is not bound to a device."))?;
    let did = open.session.did.clone();
    let listed: Shares = get("/api/shares", "the key shares").await?;
    let ring = change_ring(state, |ring| Ok(ring.clone())).await?;
    let new: Vec<&team::ListedShare> = listed
        .shares
        .iter()
        .filter(|s| api::bytes(&s.share).is_ok_and(|b| !ring.accepted(&b)))
        .collect();
    if new.is_empty() {
        return Ok(Vec::new());
    }
    let mut logs = BTreeMap::new();
    let mut people = BTreeMap::from([(did.clone(), key_state(&did).await?)]);
    for share in new {
        if !logs.contains_key(&share.org) {
            logs.insert(share.org.clone(), followed(state, &share.org).await?);
        }
        if !people.contains_key(&share.uploader.did) {
            let sharer = key_state(&share.uploader.did).await?;
            people.insert(share.uploader.did.clone(), sharer);
        }
    }
    let refused = change_ring(state, |ring| {
        let checking = Checking {
            did: &did,
            device: &device,
            receive: &open.keys,
            logs: &logs,
            people: &people,
            now: glue::now(),
        };
        Ok(team::accept_shares(ring, &listed, &checking))
    })
    .await?;
    let mut why = Vec::new();
    for share in refused {
        // Refused for good: it goes, and this browser is listed as waiting again.
        post(
            &format!("/api/shares/{}/reject", share.n),
            &json!({"accountId": share.account}),
        )
        .await?;
        why.push(share.why);
    }
    Ok(why)
}

// ------------------------------------------------------------------ reading the server

/// A shared mailbox's state.
pub async fn mailbox_state(account: AccountId) -> Done<MailboxState> {
    get(
        &format!("/api/shared/{account}/state"),
        "the mailbox's state",
    )
    .await
}

/// What waits for keys.
pub async fn pending() -> Done<PendingList> {
    get("/api/shares/pending", "the waiting devices").await
}

/// Whose an address is, with their keys. The mapping is the server's word.
pub async fn by_address(address: &str) -> Done<Person> {
    let url = format!("/api/directory?address={}", encoded(address));
    get(&url, "the person").await
}

/// The keys of an identity the sharing log names.
pub async fn by_did(did: &str) -> Done<Person> {
    let url = format!("/api/directory?did={}", encoded(did));
    get(&url, "the person").await
}

/// The shared account of that id, as the session has it now.
fn account_of(state: State, account: AccountId) -> Done<Account> {
    state
        .accounts
        .with_untracked(|all| all.iter().find(|a| a.id == account).cloned())
        .ok_or_else(|| here("You no longer have access to this mailbox."))
}

/// Everything a change to a mailbox starts from.
struct Mailbox {
    state: MailboxState,
    replica: Replica,
    address: String,
}

async fn mailbox(state: State, account: AccountId) -> Done<Mailbox> {
    let now = mailbox_state(account).await?;
    // A shared folder of one's own is no account of mail: the organisation its keys
    // came from is remembered.
    let org = account_of(state, account)
        .ok()
        .and_then(|a| a.org)
        .or_else(|| {
            state
                .keyring
                .with_value(|k| k.orgs.get(&account.to_string()).cloned())
        })
        .unwrap_or(now.org.clone());
    let replica = followed(state, &org).await?;
    if replica.node(&mailbox_node(account)).is_none() {
        return Err(here("The sharing log does not know this mailbox."));
    }
    let address = now.address.clone().unwrap_or_default();
    Ok(Mailbox {
        state: now,
        replica,
        address,
    })
}

// ------------------------------------------------------------------ changes

/// Make the organisation, with the choice whose warning was accepted.
pub async fn create_org(choice: &str) -> Done<()> {
    let body = json!({"keyRecovery": choice, "acceptWarning": true});
    post("/api/org", &body).await.map(drop)
}

/// Create a shared mailbox and publish its first key.
pub async fn create_mailbox(state: State, address: &str) -> Done<()> {
    let made = post("/api/shared", &json!({"address": address})).await?;
    let text = |name: &str| made.get(name).and_then(Value::as_str);
    let account: AccountId = text("accountId")
        .and_then(|a| a.parse().ok())
        .ok_or(Failure::Answer("a new mailbox"))?;
    let org = text("org").ok_or(Failure::Answer("a new mailbox"))?;
    if made.get("lineage").is_some_and(Value::is_null) {
        publish_ring(state, account, org).await?;
    }
    Ok(())
}

/// A new mailbox's first key, made here and shared to this identity's devices.
pub async fn publish_ring(state: State, account: AccountId, org: &str) -> Done<()> {
    let did = session(state)?.session.did.clone();
    let replica = followed(state, org).await?;
    let node = mailbox_node(account);
    let version = sharing::grants_on(&replica, &node, glue::now())
        .into_iter()
        .find(|g| g.did == did)
        .ok_or_else(|| here("The sharing log gives you no grant on this mailbox."))?
        .version;
    let own = by_did(&did)
        .await?
        .recipients(&did, &replica, &node, glue::now())?;
    let ring = GroupKeyring::new(account.to_string());
    let change = signed(state, |me| {
        me.first_ring(org, account, &version, &ring, &own)
    })?;
    post(&format!("/api/shared/{account}/ring"), &change).await?;
    sync_keys(state).await.map(drop)
}

/// What the person chose for a new member.
pub struct NewMember {
    /// The identity whose fingerprint they confirmed.
    pub did: String,
    /// The address they looked up.
    pub address: String,
    /// `viewer`, `editor` or `manager`.
    pub role: String,
    /// Which of the past.
    pub past: Past,
    /// The rights to send as the mailbox.
    pub send: Vec<String>,
}

/// Add a member to a mailbox.
pub async fn add_member(state: State, account: AccountId, new: NewMember) -> Done<()> {
    sync_keys(state).await?;
    let person = by_address(&new.address).await?;
    // The identity confirmed, not whatever the address answers now.
    if person.did != new.did {
        return Err(here(
            "The address now answers with another identity than the one you confirmed. \
             Nothing was shared.",
        ));
    }
    let manager = new.role == "manager";
    // A manager's grant is the organisation key's to sign.
    let version = if manager {
        let url = format!("/api/shared/{account}/managers");
        let made = post(&url, &json!({"did": new.did})).await?;
        let version = made.get("grantVersion").and_then(Value::as_str);
        Some(
            version
                .ok_or(Failure::Answer("a manager's grant"))?
                .to_owned(),
        )
    } else {
        None
    };
    let now = mailbox(state, account).await?;
    let ring = now
        .state
        .ring
        .as_ref()
        .ok_or_else(|| here("The mailbox has no key yet."))?;
    let node = mailbox_node(account);
    let to = person.recipients(&new.did, &now.replica, &node, glue::now())?;
    if to.is_empty() {
        return Err(here(
            "None of their devices can be given keys. They have to open the app once.",
        ));
    }
    let send = match now.address.parse() {
        Ok(address) if !manager && !new.send.is_empty() => {
            Some((identity_node(&address), new.send.clone()))
        }
        _ => None,
    };
    let held = state.keyring.with_value(Clone::clone);
    let change = signed(state, |me| {
        me.add_member(
            &held,
            &AddMember {
                org: &now.replica.org,
                mailbox: MailboxKeys {
                    account,
                    current: (ring.lineage, ring.epoch),
                    published: &now.state.inbound,
                    fresh: None,
                },
                member: &new.did,
                role: &new.role,
                version: version.as_deref(),
                send,
                past: new.past,
                to: &to,
            },
        )
    })?;
    post(&format!("/api/shared/{account}/members"), &change).await?;
    sync_keys(state).await.map(drop)
}

/// The operations that take away `did`'s grants on a mailbox and its address.
fn removals(
    state: State,
    now: &Mailbox,
    account: AccountId,
    did: &str,
) -> Done<Vec<kith_core::grants::SignedOp>> {
    let mut nodes = vec![mailbox_node(account)];
    if let Ok(address) = now.address.parse() {
        nodes.push(identity_node(&address));
    }
    let mut ops = Vec::new();
    for node in nodes {
        let held = sharing::grants_on(&now.replica, &node, glue::now())
            .iter()
            .any(|g| g.did == did);
        if held {
            ops.push(signed(state, |me| me.revoke(&now.replica.org, node, did))?);
        }
    }
    if ops.is_empty() {
        return Err(here("They have no grant on this mailbox."));
    }
    Ok(ops)
}

/// Take someone's access away and nothing else: mail waits until a new key is made.
pub async fn revoke(state: State, account: AccountId, did: &str) -> Done<()> {
    let now = mailbox(state, account).await?;
    let ops = removals(state, &now, account, did)?;
    post("/api/grants", &json!({"ops": ops})).await.map(drop)
}

/// Replace a mailbox's key, removing `remove` in the same change. Answers the readers
/// who could not be given the new key and are left waiting.
pub async fn rekey(state: State, account: AccountId, remove: Option<&str>) -> Done<Vec<String>> {
    let now = mailbox(state, account).await?;
    let node = mailbox_node(account);
    let ring = now
        .state
        .ring
        .as_ref()
        .ok_or_else(|| here("The mailbox has no key yet."))?;
    let logged = now.replica.node(&node).and_then(|n| n.lineage);
    let lineage = u32::try_from(logged.unwrap_or(0))
        .unwrap_or(u32::MAX)
        .max(ring.lineage)
        .checked_add(1)
        .ok_or_else(|| here("The mailbox has no further lineage."))?;
    let reason = match (remove, ring.reason.as_deref()) {
        (Some(_), _) | (None, Some("revoked")) => RekeyReason::Revoked,
        (None, _) => RekeyReason::Device,
    };
    let ops = match remove {
        Some(did) => removals(state, &now, account, did)?,
        None => Vec::new(),
    };
    let without: Vec<&str> = remove.into_iter().collect();
    let mut readers = Vec::new();
    let mut left = Vec::new();
    for grant in team::readers(&now.replica, account, &without, glue::now()) {
        let keys = by_did(&grant.did).await.and_then(|person| {
            Ok(person.recipients(&grant.did, &now.replica, &node, glue::now())?)
        });
        match keys {
            Ok(recipients) if !recipients.is_empty() => readers.push(Reader {
                version: grant.version,
                recipients,
            }),
            // A session or network failure stops the change; a reader without usable
            // keys waits for them.
            Err(Trouble::Server(e)) if e.status() != Some(404) => return Err(e.into()),
            _ => left.push(grant.did),
        }
    }
    let change = signed(state, |me| {
        me.rekey(&now.replica.org, account, lineage, reason, ops, &readers)
    })?;
    post(&format!("/api/shared/{account}/rekey"), &change).await?;
    sync_keys(state).await?;
    Ok(left)
}

/// Change how someone may send as a mailbox.
pub async fn set_sending(
    state: State,
    account: AccountId,
    did: &str,
    rights: Vec<String>,
) -> Done<()> {
    let now = mailbox(state, account).await?;
    let node = identity_node(
        &now.address
            .parse()
            .map_err(|_| here("The mailbox has no address."))?,
    );
    let org = now.replica.org.clone();
    let op = signed(state, |me| {
        if rights.is_empty() {
            me.revoke(&org, node, did)
        } else {
            me.grant(&org, node, did, rights, None)
        }
    })?;
    post("/api/grants", &json!({"ops": [op]})).await.map(drop)
}

/// Send a waiting device the keys: the current one, and the past chosen.
pub async fn send_keys(
    state: State,
    account: AccountId,
    did: &str,
    device: &str,
    past: Past,
) -> Done<()> {
    sync_keys(state).await?;
    let open = session(state)?;
    let own = open.session.did == did;
    let now = mailbox(state, account).await?;
    let ring = now
        .state
        .ring
        .as_ref()
        .ok_or_else(|| here("The mailbox has no key yet."))?;
    let node = mailbox_node(account);
    // Whether they read is the verified log's word, not the pending list's. The owner
    // of a shared folder reads by no grant.
    let grant = team::readers(&now.replica, account, &[], glue::now())
        .into_iter()
        .find(|g| g.did == did);
    let owner =
        own && sharing::stewards(&now.replica, &node, glue::now()).contains(&open.session.did);
    if grant.is_none() && !owner {
        return Err(here("The sharing log gives them no access to this."));
    }
    let listed = pending().await?;
    let person = listed
        .identities
        .get(did)
        .ok_or_else(|| here("That device is not waiting any more."))?;
    let mut to = person.recipients(did, &now.replica, &node, glue::now())?;
    to.retain(|r| r.device == device);
    if to.is_empty() {
        return Err(here("That device cannot be given keys."));
    }
    let held = state.keyring.with_value(Clone::clone);
    let (shares, history) = signed(state, |me| {
        let mailbox = MailboxKeys {
            account,
            current: (ring.lineage, ring.epoch),
            published: &now.state.inbound,
            fresh: None,
        };
        let version = grant.as_ref().filter(|_| !own).map(|g| g.version.as_str());
        let shares = me.key_shares(&held, &mailbox, past, &to, version)?;
        // To one's own device, a signed record of the history it was given.
        let history = own
            .then(|| {
                HistoryGrant::new(me.did, device, past.history(), me.device, me.now)
                    .sign(me.signer)
                    .map_err(|e| sharing::SharingError::Make(e.to_string()))
            })
            .transpose()?;
        Ok((shares, history))
    })?;
    let body = json!({"accountId": account, "shares": shares, "historyGrant": history});
    post("/api/shares", &body).await.map(drop)
}

// ------------------------------------------------------------------ shared folders

/// The one key that what is written into a shared folder is wrapped to, taken from the
/// newest inbound record only if the verified sharing log bears it out.
pub async fn ring_key(state: State, account: AccountId) -> Done<[u8; 32]> {
    sync_keys(state).await?;
    let now = mailbox(state, account).await?;
    let ring = now
        .state
        .ring
        .as_ref()
        .ok_or_else(|| here("The folder has no key yet."))?;
    if ring.rekey_due {
        return Err(here(
            "The shared folder needs a new key before anything is written there; its \
             owner makes one under Sharing.",
        ));
    }
    let record = &now
        .state
        .inbound
        .iter()
        .find(|p| p.record.lineage == ring.lineage && p.record.epoch == ring.epoch)
        .ok_or_else(|| here("The folder's key is not published."))?
        .record;
    let node = mailbox_node(account);
    let publisher = key_state(&record.by.did).await?;
    let sound = record.org == now.replica.org
        && record.node == node.id
        && now.replica.node(&node).and_then(|n| n.lineage) == Some(u64::from(record.lineage))
        && record.verify_signature(&publisher).is_ok()
        && sharing::stewards(&now.replica, &node, glue::now()).contains(&record.by.did)
        && !state.keyring.with_value(|k| k.contradicts(record));
    if !sound {
        return Err(here(
            "The folder's published key does not match its sharing log. Nothing was \
             written.",
        ));
    }
    record
        .public_key()
        .map_err(|_| here("The folder's key cannot be read."))
}

/// This identity's own public keys.
pub async fn own_keys() -> Done<Person> {
    get("/api/files/keys", "your keys").await
}

/// A folder's first ring: its node under the owner's container, and the key on the
/// owner's devices.
pub async fn publish_folder_ring(
    state: State,
    account: AccountId,
    org: &str,
    parent: kith_core::grants::NodeRef,
) -> Done<()> {
    let did = session(state)?.session.did.clone();
    let replica = followed(state, org).await?;
    let node = mailbox_node(account);
    let own = own_keys()
        .await?
        .recipients(&did, &replica, &node, glue::now())?;
    let ring = GroupKeyring::new(account.to_string());
    let create = replica.node(&node).is_none();
    let change = signed(state, |me| {
        me.folder_ring(org, account, parent, create, &ring, &own)
    })?;
    post(&format!("/api/files/shared/{account}/ring"), &change).await?;
    sync_keys(state).await.map(drop)
}

/// Replace a shared folder's key, removing `remove` in the same change. Answers the
/// readers who could not be given the new key.
pub async fn folder_rekey(
    state: State,
    account: AccountId,
    remove: Option<&str>,
) -> Done<Vec<String>> {
    sync_keys(state).await?;
    let did = session(state)?.session.did.clone();
    let now = mailbox(state, account).await?;
    let node = mailbox_node(account);
    let ring = now
        .state
        .ring
        .as_ref()
        .ok_or_else(|| here("The folder has no key yet."))?;
    let logged = now.replica.node(&node).and_then(|n| n.lineage);
    let lineage = u32::try_from(logged.unwrap_or(0))
        .unwrap_or(u32::MAX)
        .max(ring.lineage)
        .checked_add(1)
        .ok_or_else(|| here("The folder has no further lineage."))?;
    let reason = match (remove, ring.reason.as_deref()) {
        (Some(_), _) | (None, Some("revoked")) => RekeyReason::Revoked,
        (None, _) => RekeyReason::Device,
    };
    let own = own_keys()
        .await?
        .recipients(&did, &now.replica, &node, glue::now())?;
    let mut readers = Vec::new();
    let mut left = Vec::new();
    let without: Vec<&str> = remove.into_iter().collect();
    for grant in team::readers(&now.replica, account, &without, glue::now()) {
        let keys = by_did(&grant.did).await.and_then(|person| {
            Ok(person.recipients(&grant.did, &now.replica, &node, glue::now())?)
        });
        match keys {
            Ok(recipients) if !recipients.is_empty() => readers.push(Reader {
                version: grant.version,
                recipients,
            }),
            Err(Trouble::Server(e)) if e.status() != Some(404) => return Err(e.into()),
            _ => left.push(grant.did),
        }
    }
    let revoke = match remove {
        Some(gone) => vec![signed(state, |me| {
            me.revoke(&now.replica.org, node.clone(), gone)
        })?],
        None => Vec::new(),
    };
    let change = signed(state, |me| {
        me.folder_rekey(
            &now.replica.org,
            account,
            lineage,
            reason,
            revoke,
            &readers,
            &own,
        )
    })?;
    post(&format!("/api/shared/{account}/rekey"), &change).await?;
    sync_keys(state).await?;
    Ok(left)
}
