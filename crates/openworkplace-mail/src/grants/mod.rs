//! Rights from each tenant's Kith grant log (`docs/shared-mailboxes.md`, sections 6 to
//! 8): the log follower, the decision, the checks on a change before it is sequenced,
//! and the key a shared mailbox's mail is sealed to.
//!
//! The server holds one replica per tenant org and decides from it with no network call.
//! Nothing is decided from a log that was not confirmed within 120 seconds, that holds
//! an entry a follower skips, or that does not extend what this server stored: after a
//! restart the stored entries are replayed first, and the hub's log must extend them.
//!
//! A replay judges each entry by the keys at the key-log positions it cites. Kith still
//! judges set memberships, submitters and administrators as they are now, which could
//! skip old operations. This server uses none of them: every subject is one identity,
//! no submitter is configured and nobody is an administrator in Kith's sense. It refuses
//! set subjects and submitters before an operation is sequenced, and its replicas are
//! given an empty directory, so a replay depends on nothing that can change.

mod decide;
mod ring;
mod sharing;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use kith_core::grants::{
    Entry, Heartbeat, NoDirectory, NodeRef, Replica, ReplicaConfig, RightsTable, SignedOp, Subject,
};
use kith_core::kel::{Event, KeyState, verify_log};
use kith_core::keys::VerifyOptions;
use kith_core::session::KelHistory;
use kith_core::vault::Signer;
use openworkplace_store::{SharedStore, Store, StoredEntry};
use openworkplace_types::TenantId;
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use crate::directory::{Directory, DirectoryError};

pub use decide::{Asking, Verdict};
pub use sharing::{Route, ShareUpload, SharingRequest};

/// How old the last look at the hub may be before a decision looks again, in seconds.
const SYNC_AFTER: i64 = 5;

/// Where grant logs are sequenced and where key logs are read: the Kith hub. Nothing it
/// returns is trusted without its signatures.
pub trait GrantHub: Send + Sync + 'static {
    /// The key log of an identity.
    fn key_log(&self, did: &str) -> Option<Vec<Event>>;
    /// The entries of an org's log after `after`, in order.
    fn entries_after(&self, org: &str, after: u64) -> Result<Vec<Entry>, String>;
    /// A heartbeat of the log, signed now.
    fn heartbeat(&self, org: &str) -> Result<Heartbeat, String>;
    /// The key that signs entries, to try operations out before they are sequenced.
    fn sequencer(&self) -> &dyn Signer;
    /// Check and sequence operations in one entry, all or none. The same operations
    /// again answer the entry that holds them.
    fn sequence(&self, org: &str, ops: Vec<SignedOp>) -> Result<Entry, Refused>;
}

/// An operation the hub refused.
#[derive(Debug, Clone)]
pub struct Refused {
    /// Kith's code: `forbidden`, `conflict`, `invalid`, `unknown_node`, `stale_op` or
    /// `id_reused`.
    pub code: String,
    /// For people.
    pub detail: String,
}

/// Why something about grants or sharing is refused.
#[derive(Debug, thiserror::Error)]
pub enum GrantError {
    /// The actor may not do this.
    #[error("{0}")]
    Forbidden(String),
    /// The state is not what the request was made against.
    #[error("{0}")]
    Conflict(String),
    /// Malformed or not acceptable.
    #[error("{0}")]
    Invalid(String),
    /// The grant log cannot be relied on for now.
    #[error("the sharing log is not confirmed; try again")]
    Stale,
    /// The shared mailbox needs a new key lineage first.
    #[error("the shared mailbox needs a new key first")]
    RekeyRequired,
    /// The device's access scope excludes this.
    #[error("this device's access scope does not include it")]
    DeviceScope,
    /// There is no such thing, for this caller.
    #[error("no such {0}")]
    NotFound(&'static str),
    /// Keys or storage failed.
    #[error(transparent)]
    Directory(#[from] DirectoryError),
    /// Storage failed.
    #[error(transparent)]
    Store(#[from] openworkplace_store::Error),
}

impl GrantError {
    /// A stable code for APIs and logs.
    pub fn code(&self) -> &'static str {
        match self {
            GrantError::Forbidden(_) => "forbidden",
            GrantError::Conflict(_) => "conflict",
            GrantError::Invalid(_) => "invalid_request",
            GrantError::Stale => "stale_grants",
            GrantError::RekeyRequired => "rekey_required",
            GrantError::DeviceScope => "device_scope",
            GrantError::NotFound(_) => "not_found",
            GrantError::Directory(e) => e.code(),
            GrantError::Store(e) => e.code(),
        }
    }
}

fn invalid(why: impl Into<String>) -> GrantError {
    GrantError::Invalid(why.into())
}

fn forbidden(why: impl Into<String>) -> GrantError {
    GrantError::Forbidden(why.into())
}

/// One tenant's log, as followed.
struct Followed {
    replica: Replica,
    /// Entries applied here that the database does not hold yet.
    unkept: VecDeque<Entry>,
    /// Something no later look can mend: a fork, or a skipped operation.
    broken: Option<&'static str>,
    /// What the last look at the hub found wrong. A later look may find it mended.
    refused: Option<&'static str>,
    /// When the hub was last asked.
    asked: Option<i64>,
}

/// The time, in Unix seconds.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

fn system_clock() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        // A clock before 1970 makes every log stale.
        .unwrap_or(i64::MAX / 4)
}

/// The key logs an entry cites, from the hub.
struct HubKeys<'a>(&'a dyn GrantHub);

impl KelHistory for HubKeys<'_> {
    fn resolve_at(&self, did: &str, seq: u64) -> kith_core::Result<KeyState> {
        let log = self
            .0
            .key_log(did)
            .ok_or_else(|| kith_core::Error::NotFound(format!("no key log for {did}")))?;
        kith_core::session::state_at(did, &log, seq)
    }
}

/// The configuration of every replica here: no submitter, no beacon (the hub is this
/// process, and shares its clock).
fn replica(org: &str) -> Replica {
    let mut config = ReplicaConfig::default();
    config.policy.require_beacon = false;
    Replica::new(org, RightsTable::mail(), config)
}

type Shared = Arc<AsyncMutex<Followed>>;

/// The grant logs of every tenant with an org, followed, and decisions from them.
pub struct Grants {
    hub: Arc<dyn GrantHub>,
    store: Arc<dyn Store>,
    shared: Arc<dyn SharedStore>,
    directory: Arc<Directory>,
    clock: Clock,
    engines: decide::Engines,
    tenants: Mutex<BTreeMap<TenantId, Shared>>,
    /// One change to a tenant's sharing at a time.
    writes: Mutex<HashMap<TenantId, Arc<AsyncMutex<()>>>>,
    /// The newest lineage and epoch sealed to, per shared mailbox: never gone back on.
    sealed: Mutex<HashMap<openworkplace_types::AccountId, (u32, u64)>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every update leaves the maps consistent, so a poisoned lock is usable.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Grants {
    /// The grant logs of `store`'s tenants, sequenced by `hub`.
    pub fn new<S: Store + SharedStore>(
        hub: Arc<dyn GrantHub>,
        store: Arc<S>,
        directory: Arc<Directory>,
    ) -> Result<Self, GrantError> {
        Ok(Grants {
            hub,
            store: store.clone(),
            shared: store,
            directory,
            clock: Arc::new(system_clock),
            engines: decide::Engines::new()?,
            tenants: Mutex::default(),
            writes: Mutex::default(),
            sealed: Mutex::default(),
        })
    }

    /// Take the time from `clock`.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// The keys and identities decisions are made with.
    pub fn directory(&self) -> &Directory {
        &self.directory
    }

    /// The rows of shared mailboxes.
    pub fn store(&self) -> &dyn SharedStore {
        self.shared.as_ref()
    }

    /// The hub.
    pub fn hub(&self) -> &dyn GrantHub {
        self.hub.as_ref()
    }

    /// Unix seconds.
    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    /// The verified current key state of any identity, from the hub, which this server
    /// shares a process with.
    pub fn key_state(&self, did: &str) -> Option<KeyState> {
        let log = self.hub.key_log(did)?;
        let state = verify_log(&log, &VerifyOptions::default()).ok()?;
        (state.did == did).then_some(state)
    }

    /// Follow a tenant's log, replaying what is stored. `None` if it has no org that
    /// this server wrote; [`GrantError::Stale`] if the stored log cannot be replayed
    /// yet.
    async fn followed(&self, tenant: TenantId) -> Result<Option<Shared>, GrantError> {
        if let Some(found) = lock(&self.tenants).get(&tenant) {
            return Ok(Some(found.clone()));
        }
        let Some(row) = self.shared.tenant_org(tenant).await? else {
            return Ok(None);
        };
        if !self.directory.is_own_org(&row) {
            tracing::error!(
                code = "untrusted_org",
                "a tenant's org does not verify; nothing is decided for it"
            );
            return Ok(None);
        }
        let mut followed = Followed {
            replica: replica(&row.org_did),
            unkept: VecDeque::new(),
            broken: None,
            refused: None,
            asked: None,
        };
        let keys = HubKeys(self.hub.as_ref());
        for stored in self.shared.grant_entries(tenant, 0).await? {
            let Ok(entry) = serde_json::from_str::<Entry>(&stored.entry) else {
                followed.broken = Some("a stored entry cannot be read");
                break;
            };
            if entry.seq != stored.seq || entry.digest().ok().as_ref() != Some(&stored.digest) {
                followed.broken = Some("a stored entry is not the one recorded");
                break;
            }
            match followed.replica.apply_entry(&keys, &NoDirectory, &entry) {
                Ok(applied) if applied.skipped.is_empty() && applied.seq == stored.seq => {}
                Ok(applied) => {
                    for s in &applied.skipped {
                        tracing::error!(seq = s.seq, reason = %s.reason, "a grant was skipped");
                    }
                    followed.broken = Some("a stored entry does not apply in full");
                    break;
                }
                // The key logs may not reach the position cited yet.
                Err(e) => {
                    tracing::error!("a grant log cannot be replayed: {e}");
                    return Err(GrantError::Stale);
                }
            }
        }
        if let Some(why) = followed.broken {
            tracing::error!(code = "grant_log", why, "nothing is decided for a tenant");
        }
        let followed = Arc::new(AsyncMutex::new(followed));
        Ok(Some(
            lock(&self.tenants)
                .entry(tenant)
                .or_insert(followed)
                .clone(),
        ))
    }

    /// Take what is new from the hub, and a heartbeat.
    async fn look(&self, tenant: TenantId, f: &mut Followed) {
        let now = self.now();
        f.asked = Some(now);
        if f.broken.is_some() {
            return;
        }
        match self.take(tenant, f, now).await {
            Ok(()) => f.refused = None,
            Err(Look::Broken(why)) => {
                tracing::error!(code = "grant_log", why, "nothing is decided for a tenant");
                f.broken = Some(why);
            }
            Err(Look::Refused(why)) => {
                tracing::error!(code = "grant_log", why, "the hub's grant log was refused");
                f.refused = Some(why);
            }
            // The heartbeat ages, and decisions stop at the bound.
            Err(Look::Later(why)) => tracing::warn!("a grant log was not refreshed: {why}"),
        }
    }

    async fn take(&self, tenant: TenantId, f: &mut Followed, now: i64) -> Result<(), Look> {
        // Nothing newer is taken, nor the log confirmed, until what was applied is kept.
        self.keep(tenant, f).await?;
        let org = f.replica.org.clone();
        let head = f.replica.head();
        // From the newest held entry, which the hub must still have as it was.
        let after = f.replica.seq().saturating_sub(1);
        let mut entries = self
            .hub
            .entries_after(&org, after)
            .map_err(Look::Later)?
            .into_iter();
        if let Some((seq, digest)) = head {
            let held = entries
                .next()
                .ok_or(Look::Refused("the hub's log is shorter than the one held"))?;
            if held.seq != seq || held.digest().ok().as_ref() != Some(&digest) {
                return Err(Look::Broken("the hub's log forks from the one held"));
            }
        }
        let keys = HubKeys(self.hub.as_ref());
        for entry in entries {
            let applied = f
                .replica
                .apply_entry(&keys, &NoDirectory, &entry)
                .map_err(|e| Look::Later(e.to_string()))?;
            if !applied.skipped.is_empty() {
                for s in &applied.skipped {
                    tracing::error!(seq = s.seq, reason = %s.reason, "a grant was skipped");
                }
                return Err(Look::Broken("an entry does not apply in full"));
            }
            if applied.seq != entry.seq {
                return Err(Look::Later("an entry is missing".into()));
            }
            f.unkept.push_back(entry);
            self.keep(tenant, f).await?;
        }
        let heartbeat = self.hub.heartbeat(&org).map_err(Look::Later)?;
        // Kith takes an old head's heartbeat as news; a log that went back is none.
        if heartbeat.seq < f.replica.seq() {
            return Err(Look::Refused("the hub's log is shorter than the one held"));
        }
        let state = self
            .key_state(&org)
            .ok_or_else(|| Look::Later("the org has no key log".into()))?;
        f.replica
            .apply_heartbeat(
                &state,
                &heartbeat,
                &|_| Err(kith_core::Error::Invalid("no beacon is expected".into())),
                now,
            )
            .map_err(|e| Look::Later(e.to_string()))
    }

    /// Store the applied entries the database does not hold, in order, so that what is
    /// stored never has a gap.
    async fn keep(&self, tenant: TenantId, f: &mut Followed) -> Result<(), Look> {
        while let Some(entry) = f.unkept.front() {
            let stored = StoredEntry {
                seq: entry.seq,
                digest: entry.digest().map_err(|e| Look::Later(e.to_string()))?,
                entry: serde_json::to_string(entry).map_err(|e| Look::Later(e.to_string()))?,
            };
            match self.shared.add_grant_entry(tenant, &stored).await {
                Ok(()) => {
                    f.unkept.pop_front();
                }
                Err(openworkplace_store::Error::Forked) => {
                    return Err(Look::Broken("the stored log holds another entry"));
                }
                Err(e) => return Err(Look::Later(format!("storing an entry: {}", e.code()))),
            }
        }
        Ok(())
    }

    /// The tenant's log, looked at recently, if it can be decided from now.
    async fn ready(&self, tenant: TenantId) -> Result<OwnedMutexGuard<Followed>, GrantError> {
        let followed = self
            .followed(tenant)
            .await?
            .ok_or(GrantError::NotFound("organisation"))?;
        let mut f = followed.lock_owned().await;
        let now = self.now();
        if f.asked
            .is_none_or(|at| now.saturating_sub(at) >= SYNC_AFTER)
        {
            self.look(tenant, &mut f).await;
        }
        let fresh = f.replica.freshness(now).allows_decisions();
        if f.broken.is_some() || f.refused.is_some() || !fresh {
            return Err(GrantError::Stale);
        }
        Ok(f)
    }

    /// Look at the hub for one tenant now.
    pub async fn sync(&self, tenant: TenantId) -> Result<(), GrantError> {
        if let Some(followed) = self.followed(tenant).await? {
            let mut f = followed.lock().await;
            self.look(tenant, &mut f).await;
        }
        Ok(())
    }

    /// Every tenant with an org.
    async fn load_all(&self) -> Result<Vec<TenantId>, GrantError> {
        let mut found = Vec::new();
        for row in self.shared.orgs().await? {
            // One tenant's trouble does not stop the others.
            match self.followed(row.tenant).await {
                Ok(Some(_)) => found.push(row.tenant),
                Ok(None) => {}
                Err(e) => tracing::warn!(code = e.code(), "a grant log is not followed"),
            }
        }
        Ok(found)
    }

    /// One round of the follower: every log looked at, and every shared mailbox checked
    /// for a new lineage being due.
    pub async fn tick(&self) -> Result<(), GrantError> {
        for tenant in self.load_all().await? {
            self.sync(tenant).await?;
            for account in self.shared.rings(tenant).await? {
                let scope = openworkplace_types::AccountScope { tenant, account };
                match self.check_rekey(scope).await {
                    Ok(_) | Err(GrantError::Stale) => {}
                    Err(e) => tracing::warn!(code = e.code(), "a key ring was not checked"),
                }
            }
        }
        Ok(())
    }

    /// The org of a tenant, if it has one that can be followed.
    pub async fn org_of(&self, tenant: TenantId) -> Result<Option<String>, GrantError> {
        match self.followed(tenant).await? {
            Some(f) => Ok(Some(f.lock().await.replica.org.clone())),
            None => Ok(None),
        }
    }

    /// The tenant whose org this is.
    pub async fn tenant_of(&self, org: &str) -> Result<Option<TenantId>, GrantError> {
        Ok(self
            .shared
            .orgs()
            .await?
            .into_iter()
            .find(|row| row.org_did == org && self.directory.is_own_org(row))
            .map(|row| row.tenant))
    }

    /// The nodes whose grants name `did`, in every tenant. Naming is no access: decide.
    pub async fn naming(&self, did: &str) -> Result<Vec<(TenantId, NodeRef)>, GrantError> {
        let mut out = Vec::new();
        for tenant in self.load_all().await? {
            let Ok(f) = self.ready(tenant).await else {
                continue;
            };
            out.extend(
                f.replica
                    .naming(&Subject::did(did))
                    .into_iter()
                    .map(|n| (tenant, n.clone())),
            );
        }
        Ok(out)
    }

    /// A copy of a tenant's replica, as it can be decided from now.
    pub async fn snapshot(&self, tenant: TenantId) -> Result<Replica, GrantError> {
        Ok(self.ready(tenant).await?.replica.clone())
    }

    /// Hold off other changes to the tenant's sharing.
    pub async fn lock_changes(&self, tenant: TenantId) -> OwnedMutexGuard<()> {
        let one = lock(&self.writes).entry(tenant).or_default().clone();
        one.lock_owned().await
    }
}

/// What a look at the hub found wrong.
enum Look {
    Broken(&'static str),
    Refused(&'static str),
    Later(String),
}
