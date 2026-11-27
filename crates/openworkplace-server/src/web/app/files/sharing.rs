//! Making a folder shared (`docs/files.md`, section 5): a container account for its
//! keys and grants, its first ring, and the rewrap of everything in it to that ring.
//! Members are then added and removed by the routes of shared mailboxes.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Json;
use kith_core::grants::{NodeRef, OpBody, SignedOp};
use openworkplace_mail::grants::{Route, SharingRequest};
use openworkplace_store::{FileCommit, FileOp, FileStore, FolderShare};
use openworkplace_types::shared::{InboundRecord, mailbox_node, person_container};
use openworkplace_types::vault::share::Access;
use openworkplace_types::{AccountId, AccountScope, FileNodeId};
use serde::Deserialize;
use serde_json::{Value, json};

use super::super::session::{self, Bound, bound};
use super::super::{App, Problem, same_origin, shared};
use super::methods::{self, SetError, Wrapped};
use super::tree::Tree;

/// The largest body of a rewrap, which names every object under a folder.
pub const MAX_REWRAP: usize = 8 << 20;

/// A change by the owner of files, whose device is limited to no containers.
async fn owner(app: &App, headers: &HeaderMap) -> Result<Bound, Problem> {
    same_origin(headers, &app.public)?;
    let who = bound(app, headers).await?;
    if who.access != Access::All {
        return Err(Problem::forbidden(
            "device_scope",
            "this device's access scope does not include your own files",
        ));
    }
    Ok(who)
}

fn body<T: for<'de> Deserialize<'de>>(bytes: &Bytes, what: &str) -> Result<T, Problem> {
    serde_json::from_slice(bytes).map_err(|_| Problem::bad_request(format!("expected {what}")))
}

fn conflict(code: &'static str, detail: impl Into<String>) -> Problem {
    Problem::new(StatusCode::CONFLICT, code, detail)
}

/// `GET /api/files/keys`: the identity's own public keys, which the client verifies
/// before it wraps a file's keys to them.
pub async fn keys(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Problem> {
    let who = bound(&app, &headers).await?;
    shared::public_keys(&app, who.scope).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewShare {
    node_id: FileNodeId,
}

/// `POST /api/files/share`: the container of a folder to be shared, with the owner's
/// person container in the grant log. The same folder again answers the same.
pub async fn share(
    State(app): State<App>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = owner(&app, &headers).await?;
    let asked: NewShare = body(&bytes, "{nodeId}")?;
    app.limits.take(&who.did, 0)?;
    let tenant = who.scope.tenant;
    let _one = app.provisioning.lock().await;
    let (org, replica) = shared::own_org(&app, tenant).await?;
    let rows = app.store.file_tree(who.scope).await?;
    let tree = Tree::new(&rows);
    let node = tree
        .node(asked.node_id)
        .ok_or_else(|| Problem::not_found("no such folder"))?;
    if !node.directory || tree.in_trash(node.id) {
        return Err(Problem::bad_request(
            "only a folder that is not in the trash is shared",
        ));
    }
    let held = tree.share_at(node.id);
    if held.is_none()
        && (node.parent.is_some_and(|p| tree.under_share(p)) || tree.holds_share(node.id))
    {
        return Err(conflict(
            "nested_share",
            "a shared folder cannot be in, or hold, another",
        ));
    }
    let container = person_container(who.scope.account);
    if replica.node(&container).is_none() {
        let op = org.create(
            container.clone(),
            NodeRef::tenant(&org.did),
            Some(&who.did),
            session::unix_time().ok_or_else(|| Problem::internal("clock"))?,
        )?;
        app.grants.org_change(tenant, &[op]).await?;
    }
    let (account, active) = match held {
        Some(share) => (share.container, share.active),
        None => {
            let link = FolderShare {
                container: who.scope.account,
                owner: who.scope.account,
                node: node.id,
                owner_did: who.did.clone(),
                active: false,
            };
            (app.store.create_folder_share(tenant, &link).await?, false)
        }
    };
    Ok(Json(json!({
        "accountId": account,
        "org": org.did,
        "node": mailbox_node(account),
        "parent": container,
        "active": active,
    })))
}

/// The folder share `account` is the container of, which must be the caller's.
async fn mine(app: &App, who: &Bound, account: &str) -> Result<FolderShare, Problem> {
    let missing = || Problem::not_found("no such shared folder");
    let account: AccountId = account.parse().map_err(|_| missing())?;
    app.store
        .folder_share(who.scope.tenant, account)
        .await?
        .filter(|s| s.owner == who.scope.account && s.owner_did == who.did)
        .ok_or_else(missing)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FirstRing {
    ops: Vec<Value>,
    shares: Vec<openworkplace_mail::grants::ShareUpload>,
    inbound: InboundRecord,
}

/// `POST /api/files/shared/{a}/ring`: the owner creates the folder's node and its first
/// ring, shared to their own devices.
pub async fn ring(
    State(app): State<App>,
    headers: HeaderMap,
    Path(account): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = owner(&app, &headers).await?;
    let asked: FirstRing = body(&bytes, "{ops, shares, inbound}")?;
    let link = mine(&app, &who, &account).await?;
    app.limits
        .take(&who.did, asked.shares.iter().map(|s| s.share.len()).sum())?;
    let scope = AccountScope {
        tenant: who.scope.tenant,
        account: link.container,
    };
    let ops: Vec<SignedOp> = shared::operations(&asked.ops)?;
    let node = mailbox_node(link.container);
    let (creates, rest): (Vec<_>, Vec<_>) = ops
        .into_iter()
        .partition(|op| matches!(op.body, OpBody::NodeCreate { .. }));
    for op in &creates {
        let fits = matches!(
            &op.body,
            OpBody::NodeCreate { node: made, parent, owner: None }
                if *made == node && *parent == person_container(link.owner)
        );
        if !fits {
            return Err(Problem::bad_request(
                "only node.create of the folder's node under your own container",
            ));
        }
    }
    if app
        .grants
        .snapshot(scope.tenant)
        .await?
        .node(&node)
        .is_none()
    {
        if creates.len() != 1 {
            return Err(Problem::bad_request(
                "one node.create makes the folder's node",
            ));
        }
        app.grants
            .own_change(scope.tenant, &who.asking(), &creates)
            .await?;
    }
    let request = SharingRequest {
        ops: rest,
        shares: asked.shares,
        inbound: Some(asked.inbound),
        history_grant: None,
    };
    app.grants
        .share(Route::Ring, scope, &who.asking(), &request)
        .await?;
    shared::state_of(&app, &who, scope).await.map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Activate {
    if_in_state: String,
    wraps: Vec<Wrapped>,
}

impl From<SetError> for Problem {
    fn from(e: SetError) -> Self {
        match e.kind {
            "recipientsChanged" => conflict("recipients_changed", e.description),
            "rekeyRequired" => conflict("rekey_required", e.description),
            "noRecipientKey" => conflict("no_recipient_key", e.description),
            "invalidProperties" => Problem::bad_request(e.description),
            _ => Problem::internal(e.kind),
        }
    }
}

/// `POST /api/files/shared/{a}/wraps`: everything under the folder wrapped to its ring,
/// from the file state named; it is shared from then on.
pub async fn activate(
    State(app): State<App>,
    headers: HeaderMap,
    Path(account): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    let who = owner(&app, &headers).await?;
    let asked: Activate = body(&bytes, "{ifInState, wraps}")?;
    let link = mine(&app, &who, &account).await?;
    app.limits.take(&who.did, 0)?;
    if link.active {
        return Ok(Json(json!({"active": true})));
    }
    let changed = || {
        conflict(
            "state_changed",
            "the files changed; read them again and wrap",
        )
    };
    let rows = app.store.file_tree(who.scope).await?;
    if rows.state.to_string() != asked.if_in_state {
        return Err(changed());
    }
    let tree = Tree::new(&rows);
    let objects = methods::objects_of(&app, who.scope, &tree, &tree.subtree(link.node)).await?;
    let to = methods::recipients(&app, who.scope, Some(link.container)).await?;
    let commit = FileCommit {
        expect: rows.state,
        guards: vec![to.guard],
        wraps: methods::wraps(&asked.wraps, &objects, &to)?,
        ops: vec![
            FileOp::Rewrap(objects.into_iter().collect()),
            FileOp::Activate(link.container),
        ],
    };
    match app.store.commit_files(who.scope, &commit).await {
        Ok(done) => Ok(Json(
            json!({"active": true, "state": done.state.to_string()}),
        )),
        Err(openworkplace_store::Error::StateChanged) => Err(changed()),
        Err(openworkplace_store::Error::RecipientsChanged) => Err(conflict(
            "recipients_changed",
            "the folder's key changed; wrap again",
        )),
        Err(e) => Err(e.into()),
    }
}
