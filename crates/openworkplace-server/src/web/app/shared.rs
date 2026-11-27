//! Shared mailboxes and delegation over HTTP (`docs/web-api.md`, "Shared mailboxes and
//! send-as"). Every route asks for a device-bound session, and every change for the
//! CSRF header. Who may do what is decided from the tenant's grant log; something a
//! caller has no grant on does not exist for them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Json;
use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use kith_core::grants::{NodeRef, OpBody, Replica, SignedOp, Subject, Target};
use openworkplace_mail::grants::{Asking, GrantError, Route, ShareUpload, SharingRequest};
use openworkplace_store::{CrossTenant, FileStore, SharedStore, Store};
use openworkplace_types::shared::{
    InboundRecord, identity_node, mailbox_node, person_container, shared_container,
};
use openworkplace_types::vault::rkey::{self, HighWater};
use openworkplace_types::vault::share::{Access, DeviceScope, HistoryGrant};
use openworkplace_types::{AccountId, AccountScope, EmailAddress, TenantId};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::orgs::{self, Org};
use super::session::{self, Bound, bound};
use super::{App, Problem, same_origin};
use crate::custody::{self, CUSTODY_NOTICE, RECOVERY_CHOICES};

/// Changes of grants and keys one identity may make in an hour.
const WRITES_PER_HOUR: u32 = 300;
/// Octets of shares one identity may upload in an hour.
const SHARE_BYTES_PER_HOUR: usize = 4 << 20;
const HOUR: Duration = Duration::from_secs(60 * 60);

/// What each identity has used of its limits, in this process.
#[derive(Default)]
pub struct Limits(Mutex<HashMap<String, (Instant, u32, usize)>>);

impl Limits {
    pub(super) fn take(&self, did: &str, bytes: usize) -> Result<(), Problem> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, (since, ..)| since.elapsed() < HOUR);
        let entry = all.entry(did.to_owned()).or_insert((Instant::now(), 0, 0));
        let writes = entry.1.saturating_add(1);
        let total = entry.2.saturating_add(bytes);
        if writes > WRITES_PER_HOUR || total > SHARE_BYTES_PER_HOUR {
            return Err(Problem::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "too many changes to sharing; try again later",
            ));
        }
        (entry.1, entry.2) = (writes, total);
        Ok(())
    }
}

impl From<GrantError> for Problem {
    fn from(e: GrantError) -> Self {
        let status = match &e {
            GrantError::Forbidden(_) | GrantError::DeviceScope => StatusCode::FORBIDDEN,
            GrantError::Conflict(_) | GrantError::RekeyRequired => StatusCode::CONFLICT,
            GrantError::Invalid(_) => StatusCode::BAD_REQUEST,
            GrantError::Stale => StatusCode::SERVICE_UNAVAILABLE,
            GrantError::NotFound(_) => StatusCode::NOT_FOUND,
            GrantError::Directory(_) | GrantError::Store(_) => {
                return match e {
                    GrantError::Directory(e) => e.into(),
                    GrantError::Store(openworkplace_store::Error::ShareExists) => Problem::new(
                        StatusCode::CONFLICT,
                        "share_exists",
                        "the key share or record is held already",
                    ),
                    GrantError::Store(openworkplace_store::Error::RecipientsChanged) => {
                        Problem::new(
                            StatusCode::CONFLICT,
                            "conflict",
                            "the keys changed meanwhile; read the state and try again",
                        )
                    }
                    GrantError::Store(e) => e.into(),
                    _ => Problem::internal("grants"),
                };
            }
        };
        Problem::new(status, e.code(), e.to_string())
    }
}

fn body<T: DeserializeOwned>(bytes: &Bytes, what: &str) -> Result<T, Problem> {
    serde_json::from_slice(bytes).map_err(|_| Problem::bad_request(format!("expected {what}")))
}

pub(super) fn operations(values: &[Value]) -> Result<Vec<SignedOp>, Problem> {
    if values.len() > kith_core::grants::MAX_OPS {
        return Err(Problem::bad_request("at most 256 operations"));
    }
    values
        .iter()
        .map(|v| SignedOp::parse(v).map_err(|e| Problem::bad_request(format!("an operation: {e}"))))
        .collect()
}

fn now() -> Result<i64, Problem> {
    session::unix_time().ok_or_else(|| Problem::internal("clock"))
}

/// A state-changing request of a bound session.
async fn changing(app: &App, headers: &HeaderMap) -> Result<Bound, Problem> {
    same_origin(headers, &app.public)?;
    bound(app, headers).await
}

/// Whether the identity is listed as an administrator of the tenant by this server.
async fn is_admin(app: &App, tenant: TenantId, did: &str) -> Result<bool, Problem> {
    Ok(app
        .store
        .tenant_admin(tenant, did)
        .await?
        .is_some_and(|tag| app.directory.is_admin_binding(tenant, did, &tag)))
}

/// A device limited to some containers does not act for the organisation.
fn unlimited(who: &Bound) -> Result<(), Problem> {
    if who.access == Access::All {
        Ok(())
    } else {
        Err(GrantError::DeviceScope.into())
    }
}

async fn admin(app: &App, who: &Bound) -> Result<(), Problem> {
    unlimited(who)?;
    if is_admin(app, who.scope.tenant, &who.did).await? {
        Ok(())
    } else {
        Err(Problem::forbidden(
            "forbidden",
            "only an administrator of the organisation may do this",
        ))
    }
}

/// The tenant's org with the keys this server holds for it.
fn keys_of(app: &App, tenant: TenantId, did: &str) -> Result<Org, Problem> {
    orgs::held(&app.org_dir, tenant)?
        .filter(|org| org.did == did)
        .ok_or_else(|| Problem::internal("org_keys_missing"))
}

pub(super) async fn own_org(app: &App, tenant: TenantId) -> Result<(Org, Replica), Problem> {
    let did = app.grants.org_of(tenant).await?.ok_or_else(|| {
        Problem::new(
            StatusCode::CONFLICT,
            "no_org",
            "create the organisation first (POST /api/org)",
        )
    })?;
    Ok((
        keys_of(app, tenant, &did)?,
        app.grants.snapshot(tenant).await?,
    ))
}

// ------------------------------------------------------------------ the org

async fn describe_org(app: &App, who: &Bound) -> Result<Value, Problem> {
    let tenant = who.scope.tenant;
    let row = app
        .store
        .tenant_org(tenant)
        .await?
        .filter(|row| app.directory.is_own_org(row));
    let admin = is_admin(app, tenant, &who.did).await?;
    let may_create =
        row.is_none() && (admin || (app.trial.is_some() && !app.store.has_admin(tenant).await?));
    Ok(json!({
        "org": row.map(|row| json!({
            "did": row.org_did,
            "custody": row.custody,
            "keyRecovery": row.recovery,
            "warning": custody::warning(&row.recovery),
        })),
        "isAdmin": admin,
        "mayCreate": may_create,
        "custodyNotice": CUSTODY_NOTICE,
        "choices": RECOVERY_CHOICES.map(|(value, warning)| {
            json!({"value": value, "warning": warning})
        }),
    }))
}

/// `GET /api/org`.
pub async fn org_get(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Problem> {
    let who = bound(&app, &headers).await?;
    describe_org(&app, &who).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewOrg {
    key_recovery: String,
    #[serde(default)]
    accept_warning: bool,
}

/// `POST /api/org`: make the tenant's organisation, with the server holding its keys.
pub async fn org_create(
    State(app): State<App>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = changing(&app, &headers).await?;
    let asked: NewOrg = body(&bytes, "{keyRecovery, acceptWarning}")?;
    if custody::warning(&asked.key_recovery).is_none() {
        return Err(Problem::bad_request(
            "keyRecovery is admins_only or cartertech_share",
        ));
    }
    if !asked.accept_warning {
        return Err(Problem::new(
            StatusCode::BAD_REQUEST,
            "warning_not_accepted",
            "show the person the warning of their choice (GET /api/org) and send \
             acceptWarning: true",
        ));
    }
    unlimited(&who)?;
    app.limits.take(&who.did, 0)?;
    let tenant = who.scope.tenant;
    let _one = app.provisioning.lock().await;
    if app.store.tenant_org(tenant).await?.is_none() {
        let first = app.trial.is_some() && !app.store.has_admin(tenant).await?;
        if !(first || is_admin(&app, tenant, &who.did).await?) {
            return Err(Problem::forbidden(
                "forbidden",
                "only an administrator of the organisation may create it",
            ));
        }
        let tag = app.directory.admin_binding(tenant, &who.did)?;
        app.store.add_admin(tenant, &who.did, &tag).await?;
        let org = orgs::establish(&app.org_dir, &app.hub, tenant)?;
        let binding = app
            .directory
            .org_binding(tenant, &org.did, "server", &asked.key_recovery)?;
        app.store
            .insert_org(&openworkplace_store::OrgRow {
                tenant,
                org_did: org.did,
                custody: "server".into(),
                recovery: asked.key_recovery,
                binding,
            })
            .await?;
        tracing::info!("an organisation was created, its keys held by this server");
    } else {
        admin(&app, &who).await?;
    }
    // The container of shared mailboxes, also if a failure left it out.
    let (org, replica) = own_org(&app, tenant).await?;
    if replica.node(&shared_container()).is_none() {
        let op = org.create(shared_container(), NodeRef::tenant(&org.did), None, now()?)?;
        app.grants.org_change(tenant, &[op]).await?;
    }
    describe_org(&app, &who).await.map(Json)
}

// ------------------------------------------------------------------ shared mailboxes

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewShared {
    address: String,
}

/// The domain a tenant's shared addresses may use: the trial's, or that of the
/// administrator's own address. There is no domain verification yet.
async fn may_use(app: &App, who: &Bound, address: &EmailAddress) -> Result<bool, Problem> {
    if let Some(domain) = &app.trial {
        return Ok(address.domain() == domain);
    }
    Ok(session::address(app, who.scope)
        .await?
        .and_then(|a| a.parse::<EmailAddress>().ok())
        .is_some_and(|own| own.domain() == address.domain()))
}

/// `POST /api/shared`: a shared mailbox with an address, whose creator the org makes its
/// first manager. Its mail waits until a manager publishes a ring.
pub async fn create(
    State(app): State<App>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = changing(&app, &headers).await?;
    let asked: NewShared = body(&bytes, "{address}")?;
    admin(&app, &who).await?;
    app.limits.take(&who.did, 0)?;
    let tenant = who.scope.tenant;
    let address: EmailAddress = asked
        .address
        .parse()
        .ok()
        .filter(|a: &EmailAddress| !a.local().contains('+'))
        .ok_or_else(|| Problem::bad_request("not an address a mailbox can have"))?;
    if !may_use(&app, &who, &address).await? {
        return Err(Problem::forbidden(
            "domain_not_allowed",
            "this organisation may not use that domain",
        ));
    }
    let _one = app.provisioning.lock().await;
    let (org, replica) = own_org(&app, tenant).await?;
    let taken = || {
        Problem::new(
            StatusCode::CONFLICT,
            "address_taken",
            "the address is taken",
        )
    };
    let scope = match app.store.resolve_address(&address).await? {
        Some(route) => {
            let scope = route.scope();
            if route.tenant != tenant || !app.store.account(scope).await?.shared {
                return Err(taken());
            }
            scope
        }
        None => {
            let scope = app.store.create_shared_account(tenant).await?.scope();
            app.directory
                .add_address(scope, &address, true)
                .await
                .map_err(|e| match e {
                    openworkplace_mail::DirectoryError::Store(
                        openworkplace_store::Error::AddressTaken,
                    ) => taken(),
                    e => e.into(),
                })?;
            scope
        }
    };
    let route = app
        .store
        .resolve_address(&address)
        .await?
        .ok_or_else(taken)?;
    let (mailbox, identity) = (mailbox_node(scope.account), identity_node(&address));
    // An existing mailbox someone manages is theirs: nobody is added by asking again.
    if replica.grants_on(&mailbox).next().is_some()
        && replica
            .grant(&mailbox, &Subject::did(who.did.clone()))
            .is_none()
    {
        return Err(taken());
    }
    app.store
        .add_identity_node(scope, &identity.id, route.address_mailbox)
        .await?;
    let at = now()?;
    let mut ops = Vec::new();
    for node in [&mailbox, &identity] {
        if replica.node(node).is_none() {
            ops.push(org.create(node.clone(), shared_container(), None, at)?);
        }
    }
    if replica.grants_on(&mailbox).next().is_none() {
        for node in [&mailbox, &identity] {
            ops.push(org.manager(node.clone(), &who.did, at)?);
        }
    }
    if !ops.is_empty() {
        app.grants.org_change(tenant, &ops).await?;
    }
    let replica = app.grants.snapshot(tenant).await?;
    Ok(Json(json!({
        "accountId": scope.account,
        "address": address.as_str(),
        "org": org.did,
        "node": mailbox,
        "identityNode": identity,
        "grantVersion": replica
            .grant(&mailbox, &Subject::did(who.did.clone()))
            .map(|g| &g.version),
        "lineage": replica.node(&mailbox).and_then(|n| n.lineage),
    })))
}

/// A shared mailbox, or a shared folder's container, named in a path: its tenant is the account's. What the caller may do
/// there is for the grant log to say.
async fn mailbox(app: &App, account: &str) -> Result<AccountScope, Problem> {
    let missing = || Problem::not_found("no such shared mailbox");
    let account: AccountId = account.parse().map_err(|_| missing())?;
    let scope = match app.store.account_scope(account).await {
        Ok(scope) => scope,
        Err(openworkplace_store::Error::NotFound(_)) => return Err(missing()),
        Err(e) => return Err(e.into()),
    };
    if !(app.store.account(scope).await?.shared || is_folder(app, scope).await?) {
        return Err(missing());
    }
    Ok(scope)
}

/// Whether the account is the container of a shared folder.
async fn is_folder(app: &App, scope: AccountScope) -> Result<bool, Problem> {
    Ok(app
        .store
        .folder_share(scope.tenant, scope.account)
        .await?
        .is_some())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewManager {
    did: String,
}

/// `POST /api/shared/{a}/managers`: the org signs a new manager.
pub async fn add_manager(
    State(app): State<App>,
    headers: HeaderMap,
    Path(account): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = changing(&app, &headers).await?;
    let asked: NewManager = body(&bytes, "{did}")?;
    let scope = mailbox(&app, &account).await?;
    // The administrator of another tenant knows nothing of it.
    // A shared folder is its owner's: no organisation key makes anyone its manager.
    if scope.tenant != who.scope.tenant || is_folder(&app, scope).await? {
        return Err(Problem::not_found("no such shared mailbox"));
    }
    admin(&app, &who).await?;
    app.limits.take(&who.did, 0)?;
    if app.directory.identity_scopes(&asked.did).await?.is_empty() {
        return Err(Problem::bad_request("that identity has no account here"));
    }
    let (org, replica) = own_org(&app, scope.tenant).await?;
    let node = mailbox_node(scope.account);
    if replica.node(&node).is_none() {
        return Err(Problem::not_found("no such shared mailbox"));
    }
    let at = now()?;
    let mut ops = vec![org.manager(node.clone(), &asked.did, at)?];
    for identity in app.store.identity_nodes(scope).await? {
        let identity = NodeRef::new("Identity", identity.node);
        if replica.node(&identity).is_some() {
            ops.push(org.manager(identity, &asked.did, at)?);
        }
    }
    let version = ops.first().map(|op| op.id.clone());
    app.grants.org_change(scope.tenant, &ops).await?;
    app.grants.check_rekey(scope).await?;
    Ok(Json(json!({"grantVersion": version})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sharing {
    #[serde(default)]
    ops: Vec<Value>,
    #[serde(default)]
    shares: Vec<ShareUpload>,
    #[serde(default)]
    inbound: Option<InboundRecord>,
}

async fn sharing(
    app: App,
    headers: HeaderMap,
    account: String,
    bytes: Bytes,
    route: Route,
) -> Result<Json<Value>, Problem> {
    let who = changing(&app, &headers).await?;
    let asked: Sharing = body(&bytes, "{ops, shares, inbound}")?;
    let scope = mailbox(&app, &account).await?;
    app.limits
        .take(&who.did, asked.shares.iter().map(|s| s.share.len()).sum())?;
    let request = SharingRequest {
        ops: operations(&asked.ops)?,
        shares: asked.shares,
        inbound: asked.inbound,
        history_grant: None,
    };
    app.grants
        .share(route, scope, &who.asking(), &request)
        .await?;
    state_of(&app, &who, scope).await.map(Json)
}

macro_rules! sharing_route {
    ($(#[$doc:meta])* $name:ident, $route:ident) => {
        $(#[$doc])*
        pub async fn $name(
            State(app): State<App>,
            headers: HeaderMap,
            Path(account): Path<String>,
            bytes: Bytes,
        ) -> Result<Json<Value>, Problem> {
            sharing(app, headers, account, bytes, Route::$route).await
        }
    };
}

sharing_route!(
    /// `POST /api/shared/{a}/ring`.
    ring,
    Ring
);
sharing_route!(
    /// `POST /api/shared/{a}/members`.
    members,
    Members
);
sharing_route!(
    /// `POST /api/shared/{a}/rekey`.
    rekey,
    Rekey
);

/// What a device has of a mailbox's keys (`keysStatus`): `ok` with a share of the
/// current lineage, `lost` when no active device of anyone holds any, else `waiting`.
pub async fn keys_status(
    app: &App,
    scope: AccountScope,
    who: &Bound,
) -> Result<&'static str, Problem> {
    let Some(ring) = app.store.ring(scope).await? else {
        return Ok("waiting");
    };
    let shares = app.store.ring_shares(scope).await?;
    if shares.iter().any(|r| {
        r.share.did == who.did && r.share.device == who.device && r.share.lineage == ring.lineage
    }) {
        return Ok("ok");
    }
    let held = shares.iter().any(|r| {
        app.grants
            .key_state(&r.share.did)
            .is_some_and(|s| s.device(&r.share.device).is_some())
    });
    Ok(if held { "waiting" } else { "lost" })
}

pub(super) async fn state_of(
    app: &App,
    who: &Bound,
    scope: AccountScope,
) -> Result<Value, Problem> {
    let missing = || Problem::not_found("no such shared mailbox");
    let node = mailbox_node(scope.account);
    let asking = who.asking();
    if !app
        .grants
        .allows(scope.tenant, &asking, "Mailbox.get", &Target::Node(&node))
        .await
    {
        // Say so only to someone who has the grant.
        let named = app.grants.snapshot(scope.tenant).await;
        return Err(match named {
            Err(GrantError::Stale) if scope.tenant == who.scope.tenant => GrantError::Stale.into(),
            _ => missing(),
        });
    }
    app.grants.check_rekey(scope).await?;
    let replica = app.grants.snapshot(scope.tenant).await?;
    let ring = app.store.ring(scope).await?;
    let shares = app.store.ring_shares(scope).await?;
    let inbound: Vec<Value> = app
        .store
        .inbound_records(scope)
        .await?
        .into_iter()
        .filter_map(|r| {
            let record: Value = serde_json::from_str(&r.record).ok()?;
            Some(json!({"record": record, "publishedAt": r.published_at}))
        })
        .collect();
    let identities = app.store.identity_nodes(scope).await?;
    let grants = |n: &NodeRef| -> Vec<Value> {
        replica
            .grants_on(n)
            .filter_map(|g| serde_json::to_value(g).ok())
            .collect()
    };
    let current = ring.as_ref().map(|r| r.lineage);
    let holders: Vec<Value> = shares
        .iter()
        .filter(|r| Some(r.share.lineage) == current)
        .map(|r| (r.share.did.clone(), r.share.device.clone()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|(did, device)| json!({"did": did, "device": device}))
        .collect();
    let steward = app
        .grants
        .rights(scope.tenant, &asking, &node)
        .await
        .contains("Mailbox.mayShare");
    let address = session::address(app, scope).await?;
    Ok(json!({
        "accountId": scope.account,
        "address": address,
        "org": replica.org,
        "node": node,
        "identityNodes": identities
            .iter()
            .map(|i| {
                let n = NodeRef::new("Identity", i.node.clone());
                json!({"node": n, "identityId": openworkplace_types::IdentityId(i.mailbox.0),
                    "grants": grants(&n)})
            })
            .collect::<Vec<_>>(),
        "grants": grants(&node),
        "lineage": replica.node(&node).and_then(|n| n.lineage),
        "ring": ring.map(|r| json!({
            "lineage": r.lineage,
            "epoch": r.epoch,
            "revision": r.revision,
            "rekeyDue": r.rekey_due,
            "reason": r.reason,
        })),
        "inbound": inbound,
        "currentKeyHolders": holders,
        "keysStatus": keys_status(app, scope, who).await?,
        "steward": steward,
    }))
}

/// `GET /api/shared/{a}/state`.
pub async fn state(
    State(app): State<App>,
    headers: HeaderMap,
    Path(account): Path<String>,
) -> Result<Json<Value>, Problem> {
    let who = bound(&app, &headers).await?;
    let scope = mailbox(&app, &account).await?;
    state_of(&app, &who, scope).await.map(Json)
}

// ------------------------------------------------------------------ the directory

/// An identity's public keys, for a client to verify for itself: its key log, signed
/// receive-key records and device scope records.
pub(super) async fn public_keys(app: &App, scope: AccountScope) -> Result<Value, Problem> {
    let keys = app.directory.identity_keys(scope).await?;
    let mut scopes = Vec::new();
    for device in keys.state.devices.keys() {
        if let Some(newest) = app.store.device_scopes(scope, device).await?.pop() {
            scopes.push(
                serde_json::from_str::<Value>(&newest).map_err(|_| Problem::internal("scope"))?,
            );
        }
    }
    Ok(json!({
        "did": keys.state.did,
        "accountId": scope.account,
        "keyLog": keys.log,
        "receiveKeys": keys.records,
        "deviceScopes": scopes,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    did: Option<String>,
}

/// Whether the caller may share a node whose grants name `did`: whoever may is already
/// told of that identity by the sharing log, and needs its keys to give it new ones.
async fn shares_with(app: &App, who: &Bound, did: &str) -> Result<bool, Problem> {
    let asking = who.asking();
    for (tenant, node) in app.grants.naming(did).await? {
        let rights = app.grants.rights(tenant, &asking, &node).await;
        if rights.iter().any(|r| r.ends_with(".mayShare")) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `GET /api/directory?address=`: whose an address is, for someone who shares. The
/// mapping from address to identity is the server's word: the person adding them
/// compares the DID with its owner. `?did=` gives the keys of an identity that holds a
/// grant on something the caller may share.
pub async fn directory(
    State(app): State<App>,
    headers: HeaderMap,
    Query(asked): Query<Named>,
) -> Result<Json<Value>, Problem> {
    let who = bound(&app, &headers).await?;
    let asking = who.asking();
    let mut sharer =
        who.access == Access::All && is_admin(&app, who.scope.tenant, &who.did).await?;
    if !sharer {
        for (tenant, node) in app.grants.naming(&who.did).await? {
            let rights = app.grants.rights(tenant, &asking, &node).await;
            if rights.iter().any(|r| r.ends_with(".mayShare")) {
                sharer = true;
                break;
            }
        }
    }
    if !sharer && who.access == Access::All {
        sharer = !app.store.file_tree(who.scope).await?.shares.is_empty();
    }
    if !sharer {
        return Err(Problem::forbidden(
            "forbidden",
            "only an administrator or someone who shares may look people up",
        ));
    }
    app.limits.take(&who.did, 0)?;
    let missing = || Problem::not_found("no such person");
    let (scope, address) = match (asked.address, asked.did) {
        (Some(address), None) => {
            let address: EmailAddress = address.parse().map_err(|_| missing())?;
            let route = app
                .store
                .resolve_address(&address)
                .await?
                .filter(|route| app.directory.is_authentic(&address, route))
                .ok_or_else(missing)?;
            if app.store.account(route.scope()).await?.shared {
                return Err(missing());
            }
            (route.scope(), Some(address.as_str().to_owned()))
        }
        (None, Some(did)) => {
            if !shares_with(&app, &who, &did).await? {
                return Err(missing());
            }
            let scope = app
                .directory
                .identity_scopes(&did)
                .await?
                .first()
                .copied()
                .ok_or_else(missing)?;
            (scope, session::address(&app, scope).await?)
        }
        _ => return Err(Problem::bad_request("name an address or a did")),
    };
    let mut found = public_keys(&app, scope).await?;
    if let Some(found) = found.as_object_mut() {
        found.insert("address".into(), address.into());
    }
    Ok(Json(found))
}

/// The newest scope record of a device of `did`, if it has any, for a client to verify.
async fn newest_scope(app: &App, did: &str, device: &str) -> Result<Option<Value>, Problem> {
    let mut newest: Option<(u32, Value)> = None;
    for account in app.directory.identity_scopes(did).await? {
        for record in app.store.device_scopes(account, device).await? {
            let bad = |_| Problem::internal("scope");
            let value: Value = serde_json::from_str(&record).map_err(bad)?;
            let n = serde_json::from_value::<DeviceScope>(value.clone())
                .map_err(bad)?
                .n;
            if newest.as_ref().is_none_or(|(held, _)| n > *held) {
                newest = Some((n, value));
            }
        }
    }
    Ok(newest.map(|(_, value)| value))
}

// ------------------------------------------------------------------ shares

/// The shared mailboxes and shared folders this session may read, with their scopes:
/// those a grant names the identity on, and the folders it shares itself.
pub async fn readable(app: &App, who: &Bound) -> Result<Vec<AccountScope>, Problem> {
    let asking = who.asking();
    let mut named = Vec::new();
    for (tenant, node) in app.grants.naming(&who.did).await? {
        if node.kind != "Mailbox" {
            continue;
        }
        if let Ok(account) = node.id.parse::<AccountId>() {
            named.push(AccountScope { tenant, account });
        }
    }
    // An owner holds no grant on what is theirs.
    for share in app.store.file_tree(who.scope).await?.shares {
        named.push(AccountScope {
            tenant: who.scope.tenant,
            account: share.container,
        });
    }
    let mut out = Vec::new();
    for scope in named {
        let node = mailbox_node(scope.account);
        if app
            .grants
            .allows(scope.tenant, &asking, "Mailbox.get", &Target::Node(&node))
            .await
        {
            match app.store.account(scope).await {
                Ok(a) if a.shared || is_folder(app, scope).await? => out.push(scope),
                Ok(_) | Err(openworkplace_store::Error::NotFound(_)) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    out.sort_by_key(|s| s.account);
    out.dedup_by_key(|s| s.account);
    Ok(out)
}

/// `GET /api/shares`: the shares sealed to this session's device, with the scope
/// records the recipient checks them against.
pub async fn shares(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Problem> {
    let who = bound(&app, &headers).await?;
    let asking = who.asking();
    let mut out = Vec::new();
    for scope in readable(&app, &who).await? {
        let node = mailbox_node(scope.account);
        let item = Target::Item {
            kind: "Email",
            id: "keys",
            containers: std::slice::from_ref(&node),
        };
        if !app
            .grants
            .allows(scope.tenant, &asking, "Email.get", &item)
            .await
        {
            continue;
        }
        let org = app.grants.org_of(scope.tenant).await?;
        for row in app.store.ring_shares(scope).await? {
            let s = row.share;
            if s.did != who.did || s.device != who.device {
                continue;
            }
            out.push(json!({
                "n": row.no,
                "accountId": scope.account,
                "org": org,
                "node": node,
                "lineage": s.lineage,
                "fromEpoch": s.from_epoch,
                "purpose": s.purpose,
                "since": s.since,
                "grantVersion": s.grant_version,
                "keyId": HEXLOWER.encode(&s.key_id),
                "share": BASE64URL_NOPAD.encode(&s.share),
                "uploaderScope": newest_scope(&app, &s.uploader_did, &s.uploader_device).await?,
                "uploader": {"did": s.uploader_did, "device": s.uploader_device},
            }));
        }
    }
    let own = newest_scope(&app, &who.did, &who.device).await?;
    Ok(Json(json!({"shares": out, "deviceScope": own})))
}

/// `GET /api/shares/pending`: devices that read a mailbox, have no share of its current
/// lineage, and that this session may seal one to: its own identity's, and, for a
/// steward, every reader's.
pub async fn pending(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Problem> {
    let who = bound(&app, &headers).await?;
    let asking = who.asking();
    let at = now()?;
    let mut out = Vec::new();
    let mut identities: BTreeMap<String, Value> = BTreeMap::new();
    for scope in readable(&app, &who).await? {
        app.grants.check_rekey(scope).await?;
        let Some(ring) = app.store.ring(scope).await? else {
            continue;
        };
        if ring.rekey_due {
            out.push(json!({"accountId": scope.account, "rekeyDue": true}));
            continue;
        }
        let node = mailbox_node(scope.account);
        let replica = app.grants.snapshot(scope.tenant).await?;
        let steward = app
            .grants
            .rights(scope.tenant, &asking, &node)
            .await
            .contains("Mailbox.mayShare");
        let shares = app.store.ring_shares(scope).await?;
        let mut readers: Vec<(String, Option<String>)> = replica
            .grants_on(&node)
            .filter(|g| g.rights.contains("Mailbox.mayReadItems") && g.cond.holds(3, at))
            .filter_map(|g| match &g.subject {
                Subject::Did { did } => Some((did.clone(), Some(g.version.clone()))),
                Subject::Set { .. } => None,
            })
            .filter(|(did, _)| steward || *did == who.did)
            .collect();
        // The owner of a shared folder reads it by no grant: their own other devices.
        if app
            .store
            .folder_share(scope.tenant, scope.account)
            .await?
            .is_some_and(|s| s.owner_did == who.did)
        {
            readers.push((who.did.clone(), None));
        }
        for (did, version) in readers {
            let Some(state) = app.grants.key_state(&did) else {
                continue;
            };
            for account in app.directory.identity_scopes(&did).await? {
                let keys = app.directory.identity_keys(account).await?;
                let Ok(listed) =
                    rkey::recipients(&state, &keys.records, &mut HighWater::default(), at)
                else {
                    continue;
                };
                for r in listed.iter().filter(|r| r.receive_only || r.n > 0) {
                    let held = shares.iter().any(|row| {
                        row.share.did == did
                            && row.share.device == r.device
                            && row.share.lineage == ring.lineage
                    });
                    let access: Access = app.directory.device_access(&state, &r.device).await?;
                    if held || !replica.device_allows(&access, &Target::Node(&node)) {
                        continue;
                    }
                    out.push(json!({
                        "accountId": scope.account,
                        "did": did,
                        "device": r.device,
                        "keyId": HEXLOWER.encode(&r.key_id.0),
                        "lineage": ring.lineage,
                        "epoch": ring.epoch,
                        "grantVersion": version,
                        "own": did == who.did,
                    }));
                    if !identities.contains_key(&did) {
                        identities.insert(did.clone(), public_keys(&app, account).await?);
                    }
                }
                // One account's records are enough: they are the identity's.
                break;
            }
        }
    }
    Ok(Json(json!({"pending": out, "identities": identities})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewShares {
    account_id: String,
    shares: Vec<ShareUpload>,
    #[serde(default)]
    history_grant: Option<HistoryGrant>,
}

/// `POST /api/shares`.
pub async fn add_shares(
    State(app): State<App>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = changing(&app, &headers).await?;
    let asked: NewShares = body(&bytes, "{accountId, shares, historyGrant?}")?;
    let scope = mailbox(&app, &asked.account_id).await?;
    app.limits
        .take(&who.did, asked.shares.iter().map(|s| s.share.len()).sum())?;
    let request = SharingRequest {
        ops: Vec::new(),
        shares: asked.shares,
        inbound: None,
        history_grant: asked.history_grant,
    };
    app.grants
        .share(Route::Shares, scope, &who.asking(), &request)
        .await?;
    Ok(Json(json!({"added": request.shares.len()})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rejected {
    account_id: String,
}

/// `POST /api/shares/{n}/reject`: the recipient could not accept a share; it goes, and
/// the device is listed as pending again.
pub async fn reject(
    State(app): State<App>,
    headers: HeaderMap,
    Path(no): Path<i64>,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = changing(&app, &headers).await?;
    let asked: Rejected = body(&bytes, "{accountId}")?;
    let scope = mailbox(&app, &asked.account_id).await?;
    app.limits.take(&who.did, 0)?;
    if !app
        .store
        .reject_share(scope, no, &who.did, &who.device)
        .await?
    {
        return Err(Problem::not_found("no such share of this device"));
    }
    tracing::warn!(account = %scope.account, "a key share was refused by its recipient");
    Ok(Json(json!({"rejected": true})))
}

// ------------------------------------------------------------------ delegation

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identities {
    #[serde(default)]
    ops: Vec<Value>,
}

/// `POST /api/identities`: put the caller's own addresses in the tenant's grant log, so
/// that they can be delegated. The org makes a container the caller owns; the caller
/// then signs the `Identity` nodes into it, which the org's key cannot do, nor grant
/// anything on them.
pub async fn identities(
    State(app): State<App>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = changing(&app, &headers).await?;
    let asked: Identities = body(&bytes, "{ops?}")?;
    app.limits.take(&who.did, 0)?;
    // A person's own data is in no container, so a limited device has no part in it.
    if who.access != Access::All {
        return Err(GrantError::DeviceScope.into());
    }
    let ops = operations(&asked.ops)?;
    let _one = app.provisioning.lock().await;
    let (org, replica) = own_org(&app, who.scope.tenant).await?;
    let container = person_container(who.scope.account);
    if replica.node(&container).is_none() {
        let op = org.create(
            container.clone(),
            NodeRef::tenant(&org.did),
            Some(&who.did),
            now()?,
        )?;
        app.grants.org_change(who.scope.tenant, &[op]).await?;
    }
    let mut own = Vec::new();
    for m in app.store.mailboxes(who.scope).await? {
        let Some(address) = m
            .delivery_address
            .and_then(|a| a.parse::<EmailAddress>().ok())
        else {
            continue;
        };
        let authentic =
            app.store.resolve_address(&address).await?.is_some_and(|r| {
                r.scope() == who.scope && app.directory.is_authentic(&address, &r)
            });
        if !authentic {
            continue;
        }
        let node = identity_node(&address);
        app.store
            .add_identity_node(who.scope, &node.id, m.id)
            .await?;
        own.push((node, address, m.id));
    }
    for op in &ops {
        let fits = matches!(
            &op.body,
            OpBody::NodeCreate { node, parent, owner: None }
                if *parent == container && own.iter().any(|(n, ..)| n == node)
        );
        if !fits {
            return Err(Problem::bad_request(
                "only node.create of an own address's identity in the own container",
            ));
        }
    }
    if !ops.is_empty() {
        app.grants
            .own_change(who.scope.tenant, &who.asking(), &ops)
            .await?;
    }
    let replica = app.grants.snapshot(who.scope.tenant).await?;
    let list: Vec<Value> = own
        .iter()
        .map(|(node, address, mailbox)| {
            json!({
                "org": org.did,
                "node": node,
                "parent": container,
                "address": address.as_str(),
                "identityId": openworkplace_types::IdentityId(mailbox.0),
                "created": replica.node(node).is_some(),
            })
        })
        .collect();
    Ok(Json(json!({"identities": list})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operations {
    ops: Vec<Value>,
}

/// `POST /api/grants`: delegate or withdraw sending, or revoke a grant.
pub async fn grants(
    State(app): State<App>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = changing(&app, &headers).await?;
    let asked: Operations = body(&bytes, "{ops}")?;
    app.limits.take(&who.did, 0)?;
    let ops = operations(&asked.ops)?;
    // A revocation of one's own needs no right, but changes nothing it should not.
    app.grants.change_grants(&who.asking(), &ops).await?;
    Ok(Json(json!({
        "ids": ops.iter().map(|op| &op.id).collect::<Vec<_>>(),
        "revoked": ops.iter().filter(|op| matches!(op.body, OpBody::GrantRevoke { .. })).count(),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScopeRecord {
    record: DeviceScope,
}

/// `PUT /api/device-scopes`: which containers a device of the caller's identity may
/// reach, signed by the identity's manage policy.
pub async fn device_scopes(
    State(app): State<App>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = changing(&app, &headers).await?;
    let asked: ScopeRecord = body(&bytes, "{record}")?;
    app.limits.take(&who.did, 0)?;
    app.directory
        .set_device_scope(who.scope, &asked.record)
        .await?;
    // A device that may no longer read a mailbox makes a new key due there.
    app.grants.tick().await?;
    Ok(Json(
        json!({"device": asked.record.device, "n": asked.record.n}),
    ))
}

/// `GET /api/grant-log/{org}`: the whole sharing log, its newest heartbeat and the key
/// logs it cites, for a member of it to verify.
pub async fn grant_log(
    State(app): State<App>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Result<Json<Value>, Problem> {
    let who = bound(&app, &headers).await?;
    let missing = || Problem::not_found("no such sharing log");
    let tenant = app.grants.tenant_of(&org).await?.ok_or_else(missing)?;
    let replica = app.grants.snapshot(tenant).await?;
    let named = !replica.naming(&Subject::did(who.did.clone())).is_empty();
    // A session limited to some containers still needs the log to check its keys.
    let admin = tenant == who.scope.tenant && is_admin(&app, tenant, &who.did).await?;
    let owns = replica
        .nodes()
        .any(|n| n.owner.as_deref() == Some(who.did.as_str()));
    if !(named || owns || admin) {
        return Err(missing());
    }
    let entries = app
        .grants
        .hub()
        .entries_after(&org, 0)
        .map_err(|_| Problem::internal("grant_log"))?;
    let heartbeat = app
        .grants
        .hub()
        .heartbeat(&org)
        .map_err(|_| Problem::internal("heartbeat"))?;
    let cited: BTreeSet<&String> = entries.iter().flat_map(|e| e.keys.keys()).collect();
    let key_logs: BTreeMap<&String, Value> = cited
        .into_iter()
        .filter_map(|did| {
            Some((
                did,
                serde_json::to_value(app.grants.hub().key_log(did)?).ok()?,
            ))
        })
        .collect();
    Ok(Json(json!({
        "org": org,
        "entries": entries,
        "heartbeat": heartbeat,
        "keyLogs": key_logs,
    })))
}

/// The session's identity as the grant log sees it.
impl Bound {
    pub fn asking(&self) -> Asking {
        Asking {
            did: self.did.clone(),
            device: self.device.clone(),
            aal: self.aal,
            tenant: self.scope.tenant,
            access: self.access.clone(),
        }
    }
}
