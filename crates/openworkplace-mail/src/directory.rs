//! Which keys an account's mail is sealed to (`docs/design.md`, "Recipient keys").
//!
//! An account is bound to one Kith identity. Its recipients are what `kith-core`
//! verifies from that identity's key log (spec §1.6): for each active signing device,
//! the newest valid **signed receive-key record** (spec §6.3.2), and each receive-only
//! device's `xkey`, which the identity's manage policy signed into the log (Kith
//! refuses records for those). A signing device without a record gets nothing, even if
//! the log names an `xkey` for it.
//!
//! The database only holds copies, and is verified on every use:
//! - the binding of an account to its identity, and of an address to its account, carry
//!   a MAC made with a [`BindingKey`] that is not in the database;
//! - the key log must hash to that identity and be signed throughout, and a record must
//!   be signed by its device;
//! - the longest log, the newest records and the newest device scopes accepted are
//!   remembered, in the process and, with [`Directory::with_marks`], in files outside the
//!   database, and nothing goes back behind them;
//! - the wraps for a revoked device's keys are deleted.
//!
//! With a hub ([`Directory::with_hub`]) the log must also have been fetched from it
//! within a bound, so a revocation takes effect within that bound.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use hmac::{Hmac, Mac};
use kith_core::kel::{Device, Event, EventBody, KeyState, extends, verify_log};
use kith_core::keys::VerifyOptions;
use openworkplace_store::{OrgRow, Route, Store, StoredReceiveKey};
use openworkplace_types::meta::{Mailbox, RingEpoch};
use openworkplace_types::vault::decode_xkey;
use openworkplace_types::vault::rkey::{self, HighWater, ReceiveKey, Recipient};
use openworkplace_types::vault::share::{Access, DeviceScope};
use openworkplace_types::vault::wrap::{self, KeyId};
use openworkplace_types::{AccountId, AccountScope, EmailAddress, TenantId};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use tokio::time::Instant;
use zeroize::Zeroizing;

use crate::marks::{MarkError, Marks};

/// The largest key log, as JSON.
pub const MAX_LOG_BYTES: usize = 1 << 20;
/// The most receive-key records of one account.
pub const MAX_RECORDS: usize = 4096;

/// The server's secret for the bindings it keeps in the database.
pub struct BindingKey(Zeroizing<[u8; 32]>);

impl BindingKey {
    /// The key of these bytes, which must be secret and random.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        BindingKey(Zeroizing::new(bytes))
    }

    fn mac(&self, parts: &[&[u8]]) -> Result<Hmac<Sha256>, DirectoryError> {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.0.as_slice())
            .map_err(|_| DirectoryError::Untrusted("binding key"))?;
        for part in parts {
            // Length first, so no two lists of parts read the same.
            mac.update(&(part.len() as u64).to_be_bytes());
            mac.update(part);
        }
        Ok(mac)
    }

    fn tag(&self, parts: &[&[u8]]) -> Result<Vec<u8>, DirectoryError> {
        Ok(self.mac(parts)?.finalize().into_bytes().to_vec())
    }

    fn check(&self, parts: &[&[u8]], tag: &[u8]) -> bool {
        self.mac(parts)
            .is_ok_and(|mac| mac.verify_slice(tag).is_ok())
    }
}

fn identity_parts<'a>(account: &'a AccountId, did: &'a str) -> [&'a [u8]; 3] {
    [b"openworkplace identity v1", &account.0, did.as_bytes()]
}

fn address_parts<'a>(address: &'a EmailAddress, account: &'a AccountId) -> [&'a [u8]; 3] {
    [
        b"openworkplace address v1",
        address.as_str().as_bytes(),
        &account.0,
    ]
}

/// Where newer key logs come from: a Kith hub.
#[async_trait]
pub trait LogSource: Send + Sync + 'static {
    /// The key log the hub holds for `did` (`GET /v1/kel/{did}`). Nothing about it is
    /// trusted. The error says why there is none, for the log.
    async fn fetch(&self, did: &str) -> Result<Vec<Event>, String>;
}

/// Why there are no keys to seal to, or a change to them was refused.
#[derive(Debug, thiserror::Error)]
pub enum DirectoryError {
    /// The account has no Kith identity.
    #[error("the account has no Kith identity")]
    NoIdentity,
    /// What the database holds does not verify.
    #[error("the stored {0} does not verify")]
    Untrusted(&'static str),
    /// The hub has not confirmed the key log recently enough.
    #[error("the key log was not refreshed from the hub in time")]
    Stale,
    /// No device may receive.
    #[error("the identity has no valid recipient key")]
    NoRecipient,
    /// A key log or record that was offered is not acceptable.
    #[error("{0}")]
    Refused(String),
    /// A shared mailbox waits for a steward to start a new key lineage.
    #[error("the shared mailbox needs a new key")]
    RekeyDue,
    /// What is remembered outside the database cannot be used.
    #[error(transparent)]
    Marks(#[from] MarkError),
    /// Storage failed.
    #[error(transparent)]
    Store(#[from] openworkplace_store::Error),
}

impl DirectoryError {
    /// A stable code for scripts and logs.
    pub fn code(&self) -> &'static str {
        match self {
            DirectoryError::NoIdentity => "no_identity",
            DirectoryError::Untrusted(_) => "untrusted_keys",
            DirectoryError::Stale => "stale_key_log",
            DirectoryError::NoRecipient => "no_recipient_key",
            DirectoryError::Refused(_) => "refused",
            DirectoryError::RekeyDue => "rekey_required",
            DirectoryError::Marks(_) => "key_state",
            DirectoryError::Store(e) => e.code(),
        }
    }
}

fn refused(why: impl Into<String>) -> DirectoryError {
    DirectoryError::Refused(why.into())
}

/// The verified keys of an account at one moment.
#[derive(Debug, Clone)]
pub struct Recipients {
    /// Where to wrap, at least one, each public key once.
    pub keys: Vec<Recipient>,
    /// The stored key revision they were computed at.
    pub revision: u64,
    /// For a shared mailbox, the ring epoch of the one key.
    pub ring: Option<RingEpoch>,
    pub(crate) fresh_until: Option<Instant>,
}

impl Recipients {
    /// Whether the key log they came from is still fresh enough to write with.
    pub fn is_fresh(&self) -> bool {
        self.fresh_until.is_none_or(|until| Instant::now() < until)
    }
}

/// The outcome of [`Directory::update_log`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// The sequence number of the last event now held.
    pub seq: u64,
    /// Whether the stored log grew.
    pub changed: bool,
}

/// What this process has accepted for one account.
#[derive(Default, Clone)]
struct Seen {
    log: Vec<Event>,
    high: HighWater,
    /// When the hub last confirmed the log: the start of that request.
    fetched: Option<Instant>,
}

/// The part of [`Seen`] that is kept outside the database.
#[derive(Default, Serialize, Deserialize)]
struct IdentityMark {
    log: Vec<Event>,
    high: HighWater,
}

fn identity_mark(account: AccountId) -> String {
    format!("identity-{account}")
}

/// The highest scope record number accepted for an identity's device.
fn scope_mark(did: &str, device: &str) -> String {
    format!("scope {did} {device}")
}

/// Keep the higher record of each device.
fn raise_records(held: &mut HighWater, new: HighWater) {
    for (device, record) in new.0 {
        if held.0.get(&device).is_none_or(|h| record.n > h.n) {
            held.0.insert(device, record);
        }
    }
}

/// Take a log that goes further along the same history.
fn raise_log(held: &mut Vec<Event>, new: &[Event]) {
    if new.len() > held.len() && is_extension(held, new) {
        *held = new.to_vec();
    }
}

/// A verified key log, and the stored row it was checked against.
struct Current {
    did: String,
    log: Vec<Event>,
    state: KeyState,
    revision: u64,
    grew: bool,
    fresh_until: Option<Instant>,
}

struct Hub {
    source: Arc<dyn LogSource>,
    max_age: Duration,
}

fn org_parts<'a>(tenant: &'a TenantId, row: [&'a str; 3]) -> [&'a [u8]; 5] {
    let [did, custody, recovery] = row;
    [
        b"openworkplace org v1",
        &tenant.0,
        did.as_bytes(),
        custody.as_bytes(),
        recovery.as_bytes(),
    ]
}

fn admin_parts<'a>(tenant: &'a TenantId, did: &'a str) -> [&'a [u8]; 3] {
    [b"openworkplace tenant admin v1", &tenant.0, did.as_bytes()]
}

/// An identity with its verified key log and signed receive-key records.
#[derive(Debug, Clone)]
pub struct IdentityKeys {
    /// An account bound to it, with its tenant.
    pub scope: AccountScope,
    /// The key log.
    pub log: Vec<Event>,
    /// Its state.
    pub state: KeyState,
    /// The receive-key records of that account.
    pub records: Vec<ReceiveKey>,
}

/// The accounts' identities and receive keys.
pub struct Directory {
    store: Arc<dyn Store>,
    binding: BindingKey,
    hub: Option<Hub>,
    seen: Mutex<HashMap<AccountId, Seen>>,
    /// What is remembered whatever the database says.
    marks: Marks,
    /// The revoked devices whose wraps this process has deleted.
    purged: Mutex<HashSet<(AccountId, String)>>,
}

/// Verify a log that claims to be `did`'s.
fn verify(log: &[Event], did: &str) -> Result<KeyState, String> {
    let state =
        verify_log(log, &VerifyOptions::default()).map_err(|e| format!("does not verify: {e}"))?;
    if state.did != did {
        return Err(format!("is the log of another identity, {}", state.did));
    }
    Ok(state)
}

fn is_extension(old: &[Event], new: &[Event]) -> bool {
    extends(old, new).unwrap_or(false)
}

/// Take `new` in place of `held` only if it verifies and extends it (§1.6): never a
/// shorter, forked or older log.
fn newer(held: &[Event], new: Vec<Event>, did: &str) -> Result<(Vec<Event>, KeyState), String> {
    if serde_json::to_vec(&new).map_or(true, |bytes| bytes.len() > MAX_LOG_BYTES) {
        return Err("the key log is too large".into());
    }
    if new.len() < held.len() && is_extension(&new, held) {
        return Err("the key log is older than the one held".into());
    }
    if !is_extension(held, &new) {
        return Err("the key log forks from the one held".into());
    }
    let state = verify(&new, did).map_err(|e| format!("the key log {e}"))?;
    // Equally long means equal: keep what is held.
    let log = if new.len() > held.len() {
        new
    } else {
        held.to_vec()
    };
    Ok((log, state))
}

fn encode<T: serde::Serialize>(value: &T) -> Result<String, DirectoryError> {
    serde_json::to_string(value).map_err(|_| refused("cannot be encoded"))
}

fn unix_time() -> Result<i64, DirectoryError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .ok_or(DirectoryError::Untrusted("clock"))
}

/// Whether a content key can be wrapped to `key`: not so for a low-order point.
fn wrappable(key: &[u8; 32]) -> bool {
    wrap::wrap(&[0; 32], &[*key], "cek", b"check").is_ok()
}

/// Whether `did` has the shape of a `did:kith`, which also makes it safe in a URL.
pub fn is_kith_did(did: &str) -> bool {
    did.strip_prefix("did:kith:").is_some_and(|rest| {
        (1..=128).contains(&rest.len())
            && rest
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    })
}

/// The highest record number of each device.
fn tops(records: &[ReceiveKey]) -> BTreeMap<&str, u32> {
    let mut out = BTreeMap::new();
    for r in records {
        let top = out.entry(r.device.as_str()).or_insert(r.n);
        *top = r.n.max(*top);
    }
    out
}

impl Directory {
    /// Keys that change only by [`Directory::update_log`].
    pub fn new(store: Arc<dyn Store>, binding: BindingKey) -> Self {
        Directory {
            store,
            binding,
            hub: None,
            seen: Mutex::default(),
            marks: Marks::default(),
            purged: Mutex::default(),
        }
    }

    /// Remember how far logs, records, scopes and key rings have been seen in `marks`,
    /// so that a database that goes back is noticed after a restart too.
    pub fn with_marks(mut self, marks: Marks) -> Self {
        self.marks = marks;
        self
    }

    pub(crate) fn marks(&self) -> &Marks {
        &self.marks
    }

    /// Also fetch logs from a hub, and give no keys unless the log was fetched less
    /// than `max_age` ago. It is fetched again once half that old.
    pub fn with_hub(mut self, source: Arc<dyn LogSource>, max_age: Duration) -> Self {
        self.hub = Some(Hub { source, max_age });
        self
    }

    fn seen(&self) -> MutexGuard<'_, HashMap<AccountId, Seen>> {
        // Every update leaves the map consistent, so a poisoned lock is usable.
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What has been accepted for an account, by this process or one before it.
    fn recall(&self, account: AccountId) -> Result<Seen, DirectoryError> {
        let mark: IdentityMark = self.marks.get(&identity_mark(account))?;
        let mut all = self.seen();
        let entry = all.entry(account).or_default();
        raise_log(&mut entry.log, &mark.log);
        raise_records(&mut entry.high, mark.high);
        Ok(entry.clone())
    }

    /// Remember a log, never going back.
    fn remember(
        &self,
        account: AccountId,
        log: &[Event],
        fetched: Option<Instant>,
    ) -> Result<(), DirectoryError> {
        self.marks
            .raise(&identity_mark(account), |mark: &mut IdentityMark| {
                raise_log(&mut mark.log, log);
            })?;
        let mut all = self.seen();
        let entry = all.entry(account).or_default();
        raise_log(&mut entry.log, log);
        entry.fetched = entry.fetched.max(fetched);
        Ok(())
    }

    /// Remember the newest records, never going back.
    fn remember_records(&self, account: AccountId, high: HighWater) -> Result<(), DirectoryError> {
        self.marks
            .raise(&identity_mark(account), |mark: &mut IdentityMark| {
                raise_records(&mut mark.high, high.clone());
            })?;
        raise_records(&mut self.seen().entry(account).or_default().high, high);
        Ok(())
    }

    /// Delete the wraps for the keys of the identity's revoked devices: the key log says
    /// who they are and which keys were theirs. A key an active device also holds stays.
    async fn purge(
        &self,
        scope: AccountScope,
        log: &[Event],
        state: &KeyState,
    ) -> Result<(), DirectoryError> {
        let account = scope.account;
        let due: Vec<&String> = {
            let purged = self.purged.lock().unwrap_or_else(PoisonError::into_inner);
            state
                .revoked
                .iter()
                .filter(|id| !purged.contains(&(account, (*id).clone())))
                .collect()
        };
        if due.is_empty() {
            return Ok(());
        }
        let mut records = self.records(scope).await?;
        records.extend(self.recall(account)?.high.0.into_values());
        let xkey = |d: &Device| d.xkey.as_deref().and_then(|x| decode_xkey(x).ok());
        let mut active: BTreeSet<[u8; 32]> = state.devices.values().filter_map(xkey).collect();
        active.extend(
            records
                .iter()
                .filter(|r| r.verify_signed(state).is_ok())
                .filter_map(|r| r.key().ok()),
        );
        let mut gone = BTreeSet::new();
        for id in &due {
            // The identity as it last was with the device: just before the event that
            // revoked it, which names it or is a rotation that revoked them all.
            let before = log
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, e)| match &e.body {
                    EventBody::RevokeDevice { device_id, .. } => device_id == *id,
                    EventBody::Rotate { revoke_devices, .. } => *revoke_devices,
                    _ => false,
                })
                .filter_map(|(at, _)| verify(log.get(..at)?, &state.did).ok())
                .find(|before| before.device(id).is_some())
                .ok_or(DirectoryError::Untrusted("key log"))?;
            gone.extend(before.device(id).and_then(xkey));
            gone.extend(
                records
                    .iter()
                    .filter(|r| r.device == **id && r.verify_signed(&before).is_ok())
                    .filter_map(|r| r.key().ok()),
            );
        }
        let ids: Vec<KeyId> = gone.difference(&active).map(KeyId::of).collect();
        if !ids.is_empty() {
            let deleted = self.store.delete_wraps(scope, &ids).await?;
            if deleted > 0 {
                tracing::info!(%account, deleted, "wraps of a revoked device deleted");
            }
        }
        let mut purged = self.purged.lock().unwrap_or_else(PoisonError::into_inner);
        purged.extend(due.into_iter().map(|id| (account, id.clone())));
        Ok(())
    }

    /// Bind an account to `did`, for good, with its key log or the hub's.
    pub async fn bind(
        &self,
        scope: AccountScope,
        did: &str,
        log: Option<Vec<Event>>,
    ) -> Result<KeyState, DirectoryError> {
        if !is_kith_did(did) {
            return Err(refused("not a did:kith identity"));
        }
        let log = match log {
            Some(log) => log,
            None => self.fetch(did).await?,
        };
        let (log, state) = newer(&[], log, did).map_err(refused)?;
        let tag = self.binding.tag(&identity_parts(&scope.account, did))?;
        self.store
            .create_identity(scope, did, &encode(&log)?, &tag)
            .await?;
        self.remember(scope.account, &log, None)?;
        Ok(state)
    }

    async fn fetch(&self, did: &str) -> Result<Vec<Event>, DirectoryError> {
        let hub = self
            .hub
            .as_ref()
            .ok_or_else(|| refused("no Kith hub is configured: give a key log file"))?;
        hub.source
            .fetch(did)
            .await
            .map_err(|e| refused(format!("the hub gave no key log: {e}")))
    }

    /// Give an account a delivery address, with the server's binding.
    pub async fn add_address(
        &self,
        scope: AccountScope,
        address: &EmailAddress,
        also_inbox: bool,
    ) -> Result<Mailbox, DirectoryError> {
        let tag = self.binding.tag(&address_parts(address, &scope.account))?;
        Ok(self
            .store
            .add_address(scope, address, also_inbox, &tag)
            .await?)
    }

    /// Whether this server gave `address` to the route's account.
    pub fn is_authentic(&self, address: &EmailAddress, route: &Route) -> bool {
        route.binding.as_deref().is_some_and(|tag| {
            self.binding
                .check(&address_parts(address, &route.account), tag)
        })
    }

    /// The server's tag over a tenant's org: its identity, custody and recovery choice.
    pub fn org_binding(
        &self,
        tenant: TenantId,
        did: &str,
        custody: &str,
        recovery: &str,
    ) -> Result<Vec<u8>, DirectoryError> {
        self.binding
            .tag(&org_parts(&tenant, [did, custody, recovery]))
    }

    /// Whether this server wrote the row.
    pub fn is_own_org(&self, row: &OrgRow) -> bool {
        self.binding.check(
            &org_parts(&row.tenant, [&row.org_did, &row.custody, &row.recovery]),
            &row.binding,
        )
    }

    /// The server's tag that lists `did` as an administrator of a tenant.
    pub fn admin_binding(&self, tenant: TenantId, did: &str) -> Result<Vec<u8>, DirectoryError> {
        self.binding.tag(&admin_parts(&tenant, did))
    }

    /// Whether this server listed `did` so.
    pub fn is_admin_binding(&self, tenant: TenantId, did: &str, tag: &[u8]) -> bool {
        self.binding.check(&admin_parts(&tenant, did), tag)
    }

    /// The accounts whose binding to `did` verifies, oldest first.
    pub async fn identity_scopes(&self, did: &str) -> Result<Vec<AccountScope>, DirectoryError> {
        Ok(self
            .store
            .identity_accounts(did)
            .await?
            .iter()
            .filter(|a| {
                self.binding
                    .check(&identity_parts(&a.scope.account, did), &a.binding)
            })
            .map(|a| a.scope)
            .collect())
    }

    /// An account's identity, with its key log (confirmed by the hub, with one) and
    /// records.
    pub async fn identity_keys(&self, scope: AccountScope) -> Result<IdentityKeys, DirectoryError> {
        let current = self.current(scope, self.hub.as_ref()).await?;
        let records = self.records(scope).await?;
        Ok(IdentityKeys {
            scope,
            log: current.log,
            state: current.state,
            records,
        })
    }

    /// Which containers a device of `did`, whose key state is `state`, may reach (Kith
    /// spec 6.3.4): everything without a scope record; what the newest record lists,
    /// signed by the identity's manage policy; and nothing if that record does not
    /// verify, has expired, or is older than one accepted before.
    pub async fn device_access(
        &self,
        state: &KeyState,
        device: &str,
    ) -> Result<Access, DirectoryError> {
        let nothing = || Ok(Access::Only(BTreeSet::new()));
        let mut newest: Option<DeviceScope> = None;
        for scope in self.identity_scopes(&state.did).await? {
            for record in self.store.device_scopes(scope, device).await? {
                let Ok(record) = serde_json::from_str::<DeviceScope>(&record) else {
                    return nothing();
                };
                if newest.as_ref().is_none_or(|held| record.n > held.n) {
                    newest = Some(record);
                }
            }
        }
        let mark = scope_mark(&state.did, device);
        let seen: u32 = self.marks.get(&mark)?;
        let Some(record) = newest else {
            return if seen == 0 {
                Ok(Access::All)
            } else {
                nothing()
            };
        };
        // Temporary devices, whose scope another device signs, are not offered yet.
        if record.n < seen || record.device != device || record.by.is_some() {
            return nothing();
        }
        // Remembered once it is shown to be the identity's, even if it has expired since.
        if record.verify(state, record.iat, &Access::All).is_ok() {
            self.marks
                .raise(&mark, |held: &mut u32| *held = record.n.max(*held))?;
        }
        record
            .access_at(state, unix_time()?, &Access::All)
            .or_else(|_| nothing())
    }

    /// Keep a scope record of a device of the account's identity: the next number,
    /// signed by the identity's manage policy.
    pub async fn set_device_scope(
        &self,
        scope: AccountScope,
        record: &DeviceScope,
    ) -> Result<(), DirectoryError> {
        self.refresh(scope).await?;
        let current = self.current(scope, self.hub.as_ref()).await?;
        if record.by.is_some() {
            return Err(refused("temporary devices are not supported yet"));
        }
        record
            .verify(&current.state, unix_time()?, &Access::All)
            .map_err(|e| refused(e.to_string()))?;
        let json = encode(record)?;
        let mark = scope_mark(&current.did, &record.device);
        // Every account of the identity learns it, so that none seals to the device
        // what it may no longer read.
        for other in self.identity_scopes(&current.did).await? {
            let held = self.store.device_scopes(other, &record.device).await?;
            let top = held
                .iter()
                .filter_map(|r| serde_json::from_str::<DeviceScope>(r).ok())
                .map(|r| r.n)
                .max();
            if top.is_some_and(|top| record.n <= top) {
                if other == scope {
                    return Err(refused("a scope record needs a higher number"));
                }
                continue;
            }
            self.store
                .add_device_scope(other, &record.device, record.n, &json)
                .await?;
        }
        self.marks
            .raise(&mark, |held: &mut u32| *held = record.n.max(*held))?;
        Ok(())
    }

    /// The account this server bound to `did`: the oldest, if there are several. For a
    /// sign-in. Fails if the database names accounts but none of the bindings verifies,
    /// so that a damaged one is not answered with a new account.
    pub async fn account_of(&self, did: &str) -> Result<Option<AccountScope>, DirectoryError> {
        let found = self.store.identity_accounts(did).await?;
        if found.is_empty() {
            return Ok(None);
        }
        found
            .iter()
            .find(|a| {
                self.binding
                    .check(&identity_parts(&a.scope.account, did), &a.binding)
            })
            .map(|a| Some(a.scope))
            .ok_or(DirectoryError::Untrusted("identity binding"))
    }

    /// Ask the hub for the account's log now, however fresh the one held is, so that a
    /// device that just joined, or was just revoked, is seen.
    pub async fn refresh(&self, scope: AccountScope) -> Result<(), DirectoryError> {
        self.current_after(scope, self.hub.as_ref(), true).await?;
        Ok(())
    }

    /// The device `id` of the account's identity, if it is active in the key log (with
    /// a hub, one confirmed recently enough).
    pub async fn device(
        &self,
        scope: AccountScope,
        id: &str,
    ) -> Result<Option<Device>, DirectoryError> {
        let current = self.current(scope, self.hub.as_ref()).await?;
        Ok(current.state.device(id).cloned())
    }

    /// The ids of every receive key that an active device signed a record for, expired
    /// ones included: the keys whose wraps are that device's.
    pub async fn device_key_ids(
        &self,
        scope: AccountScope,
        id: &str,
    ) -> Result<Vec<KeyId>, DirectoryError> {
        let current = self.current(scope, self.hub.as_ref()).await?;
        let keys: BTreeSet<[u8; 32]> = self
            .records(scope)
            .await?
            .iter()
            .filter(|r| r.device == id && r.verify_signed(&current.state).is_ok())
            .filter_map(|r| r.key().ok())
            .collect();
        Ok(keys.iter().map(KeyId::of).collect())
    }

    /// The stored identity, verified against the binding, and the newest log known:
    /// the database's, this process's, or `hub`'s. With a hub, fails unless it
    /// confirmed the log recently enough.
    async fn current(
        &self,
        scope: AccountScope,
        hub: Option<&Hub>,
    ) -> Result<Current, DirectoryError> {
        self.current_after(scope, hub, false).await
    }

    /// [`Directory::current`]; with `ask`, the hub is asked even if the log is fresh.
    /// Another caller may store the same newer log at the same time, so a lost race
    /// for the revision is tried again.
    async fn current_after(
        &self,
        scope: AccountScope,
        hub: Option<&Hub>,
        ask: bool,
    ) -> Result<Current, DirectoryError> {
        let mut tries = 0;
        loop {
            tries += 1;
            match self.read_current(scope, hub, ask).await {
                Err(DirectoryError::Store(openworkplace_store::Error::RecipientsChanged))
                    if tries < 4 => {}
                other => return other,
            }
        }
    }

    async fn read_current(
        &self,
        scope: AccountScope,
        hub: Option<&Hub>,
        ask: bool,
    ) -> Result<Current, DirectoryError> {
        let account = scope.account;
        let stored = self
            .store
            .identity(scope)
            .await?
            .ok_or(DirectoryError::NoIdentity)?;
        if !self
            .binding
            .check(&identity_parts(&account, &stored.did), &stored.binding)
        {
            return Err(DirectoryError::Untrusted("identity binding"));
        }
        let untrusted = || DirectoryError::Untrusted("key log");
        if stored.log.len() > MAX_LOG_BYTES {
            return Err(untrusted());
        }
        let database: Vec<Event> = serde_json::from_str(&stored.log).map_err(|_| untrusted())?;
        verify(&database, &stored.did).map_err(|_| untrusted())?;
        let seen = self.recall(account)?;
        let mut fetched = seen.fetched;
        let mut log = if is_extension(&seen.log, &database) {
            database.clone()
        } else if is_extension(&database, &seen.log) {
            tracing::warn!(%account, "the stored key log went back; keeping the newer one");
            seen.log
        } else {
            return Err(untrusted());
        };

        let mut fresh_until = None;
        if let Some(hub) = hub {
            if ask || fetched.is_none_or(|at| at.elapsed() >= hub.max_age / 2) {
                let started = Instant::now();
                let answer = hub.source.fetch(&stored.did).await;
                match answer.and_then(|new| newer(&log, new, &stored.did)) {
                    Ok((longer, _)) => {
                        log = longer;
                        fetched = Some(started);
                    }
                    Err(e) => {
                        tracing::warn!(%account, "the key log was not refreshed: {e}");
                    }
                }
            }
            fresh_until = fetched.and_then(|at| at.checked_add(hub.max_age));
        }
        let state = verify(&log, &stored.did).map_err(|_| untrusted())?;
        self.remember(account, &log, fetched)?;
        // Keep what is newer than the database's, whatever happens next.
        let grew = log.len() > database.len();
        let revision = if grew {
            self.store
                .replace_key_log(scope, stored.revision, &encode(&log)?)
                .await?
        } else {
            stored.revision
        };
        // A revocation is acted on even when the log is too old to seal with.
        self.purge(scope, &log, &state).await?;
        if hub.is_some() && fresh_until.is_none_or(|until| Instant::now() >= until) {
            return Err(DirectoryError::Stale);
        }
        Ok(Current {
            did: stored.did,
            log,
            state,
            revision,
            grew,
            fresh_until,
        })
    }

    /// Import a newer key log, from `log` or else the hub. Only an extension of the one
    /// held is taken.
    pub async fn update_log(
        &self,
        scope: AccountScope,
        log: Option<Vec<Event>>,
    ) -> Result<Update, DirectoryError> {
        // With a hub, `current` has already taken its newer log. A file import does
        // not need the hub to answer.
        let Some(log) = log else {
            let Some(hub) = &self.hub else {
                return Err(refused("no Kith hub is configured: give a key log file"));
            };
            let current = self.current(scope, Some(hub)).await?;
            return Ok(Update {
                seq: current.state.seq,
                changed: current.grew,
            });
        };
        let current = self.current(scope, None).await?;
        let (log, state) = newer(&current.log, log, &current.did).map_err(refused)?;
        let changed = log.len() > current.log.len();
        if changed {
            self.store
                .replace_key_log(scope, current.revision, &encode(&log)?)
                .await?;
        }
        self.remember(scope.account, &log, None)?;
        self.purge(scope, &log, &state).await?;
        Ok(Update {
            seq: state.seq,
            changed: changed || current.grew,
        })
    }

    async fn records(&self, scope: AccountScope) -> Result<Vec<ReceiveKey>, DirectoryError> {
        let stored = self.store.receive_keys(scope).await?;
        if stored.len() > MAX_RECORDS {
            return Err(DirectoryError::Untrusted("receive-key records"));
        }
        stored
            .iter()
            .map(|r| {
                serde_json::from_str(r)
                    .map_err(|_| DirectoryError::Untrusted("receive-key records"))
            })
            .collect()
    }

    /// Register signed receive-key records, one or a chain, by Kith's rules. Returns
    /// how many were new. Refuses all of them if any is unsigned, signed by another
    /// key, for another identity or a revoked, unknown or receive-only device, a
    /// rollback, a gap or a second record with a number, or if a device's newest one
    /// has expired.
    pub async fn register(
        &self,
        scope: AccountScope,
        records: &[ReceiveKey],
    ) -> Result<usize, DirectoryError> {
        if records.is_empty() || records.len() > MAX_RECORDS {
            return Err(refused("no receive-key records, or too many"));
        }
        let current = self.current(scope, self.hub.as_ref()).await?;
        let stored = self.records(scope).await?;
        let now = unix_time()?;
        for r in records {
            r.verify_signed(&current.state)
                .map_err(|e| refused(e.to_string()))?;
            if !r.key().is_ok_and(|key| wrappable(&key)) {
                return Err(refused("receive-key record: its key cannot be wrapped to"));
            }
        }
        let held = tops(&stored);
        for (device, top) in tops(records) {
            if held.get(device).is_some_and(|held| top < *held) {
                return Err(refused(format!(
                    "receive keys of {device} rolled back below record {}",
                    held.get(device).copied().unwrap_or_default()
                )));
            }
            if records
                .iter()
                .any(|r| r.device == device && r.n == top && now >= r.exp)
            {
                return Err(refused(format!("the receive key of {device} has expired")));
            }
        }
        // Kith checks the whole chains: no gap, no second record with a number. And
        // nothing may differ from, or end before, what was accepted earlier.
        let all = [stored.as_slice(), records].concat();
        rkey::recipients(&current.state, &all, &mut HighWater::default(), now)
            .map_err(|e| refused(e.to_string()))?;
        let mut high = self.recall(scope.account)?.high;
        rkey::recipients(&current.state, &all, &mut high, now)
            .map_err(|e| refused(e.to_string()))?;
        let mut new = BTreeMap::new();
        for r in records {
            if held.get(r.device.as_str()).is_none_or(|top| r.n > *top) {
                new.insert((r.device.clone(), r.n), encode(r)?);
            }
        }
        if stored.len() + new.len() > MAX_RECORDS {
            return Err(refused("too many receive-key records"));
        }
        let new: Vec<StoredReceiveKey> = new
            .into_iter()
            .map(|((device, n), record)| StoredReceiveKey { device, n, record })
            .collect();
        if !new.is_empty() {
            self.store
                .add_receive_keys(scope, current.revision, &new)
                .await?;
        }
        self.remember_records(scope.account, high)?;
        Ok(new.len())
    }

    /// The keys to seal to now, verified from scratch.
    pub async fn recipients(&self, scope: AccountScope) -> Result<Recipients, DirectoryError> {
        let account = scope.account;
        let current = self.current(scope, self.hub.as_ref()).await?;
        let records = self.records(scope).await?;
        let now = unix_time()?;
        let untrusted = |e: kith_core::Error| {
            tracing::warn!(%account, "receive-key records refused: {e}");
            DirectoryError::Untrusted("receive-key records")
        };
        // Nothing below what has been accepted before.
        let mut high = self.recall(account)?.high;
        rkey::recipients(&current.state, &records, &mut high, now).map_err(untrusted)?;
        self.remember_records(account, high)?;
        // And every chain whole from its first record.
        let listed = rkey::recipients(&current.state, &records, &mut HighWater::default(), now)
            .map_err(untrusted)?;
        let mut unique = BTreeSet::new();
        let mut keys: Vec<Recipient> = Vec::new();
        for r in listed {
            // A signing device's `xkey` (number 0) is not a signed record.
            if !(r.receive_only || r.n > 0) {
                continue;
            }
            // A person's own mail is in no container: a device limited to a list of
            // containers gets no key to it.
            if self.device_access(&current.state, &r.device).await? != Access::All {
                continue;
            }
            if unique.insert(r.key) {
                keys.push(r);
            }
        }
        if keys.is_empty() {
            return Err(DirectoryError::NoRecipient);
        }
        Ok(Recipients {
            keys,
            revision: current.revision,
            ring: None,
            fresh_until: current.fresh_until,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_binding_names_exactly_one_pair() {
        let key = BindingKey::from_bytes([1; 32]);
        let (a, b) = (AccountId([2; 16]), AccountId([3; 16]));
        let address: EmailAddress = "bob@example.com".parse().unwrap();
        let tag = key.tag(&address_parts(&address, &a)).unwrap();
        assert!(key.check(&address_parts(&address, &a), &tag));
        assert!(!key.check(&address_parts(&address, &b), &tag));
        assert!(!key.check(&identity_parts(&a, "bob@example.com"), &tag));
        let other = BindingKey::from_bytes([4; 32]);
        assert!(!other.check(&address_parts(&address, &a), &tag));
        assert!(!key.check(&address_parts(&address, &a), &tag[..31]));
    }

    #[test]
    fn a_did_that_could_change_a_url_is_not_one() {
        assert!(is_kith_did("did:kith:abc234"));
        for bad in ["did:kith:", "did:kith:a/b", "did:kith:a?x", "did:key:z6Mk"] {
            assert!(!is_kith_did(bad), "{bad}");
        }
    }
}
