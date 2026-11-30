//! `FileNode/get`, `FileNode/set` and `FileVersion/get`.

use std::collections::{BTreeMap, BTreeSet};

use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use mail_parser::DateTime;
use openworkplace_mail::DirectoryError;
use openworkplace_store::{
    BlobStore, Error as StoreError, FileCommit, FileNodeRow, FileOp, FileStore, FileTree,
    FileVersionRow, FileWrapRow, KeyGuard, Store,
};
use openworkplace_types::files::check_header;
use openworkplace_types::shared::mailbox_node;
use openworkplace_types::vault::wrap::{KeyId, Wrap};
use openworkplace_types::{AccountId, AccountScope, FileNodeId, ObjectId};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};

use super::super::jmap::{MAX_GET, MethodError, only, optional, properties, strings};
use super::super::session::Bound;
use super::tree::{MAX_DEPTH, Tree};
use super::{ADD, App, MAX_NODES, MAX_VERSIONS, REMOVE, View, account_view};

const PROPERTIES: [&str; 12] = [
    "id", "parentId", "nodeType", "created", "modified", "trashed", "version", "size", "sharedAs",
    "sealedTo", "myRights", "sealed",
];
/// The most objects one `FileNode/set` names.
pub const MAX_SET: usize = 10;
/// The most octets of a sealed name or description.
const MAX_RECORD: usize = 4096;
/// How often a change is made again when the files changed meanwhile.
const ATTEMPTS: usize = 4;

fn date(seconds: i64) -> String {
    DateTime::from_timestamp(seconds).to_rfc3339()
}

fn b64(bytes: &[u8]) -> String {
    BASE64URL_NOPAD.encode(bytes)
}

// ------------------------------------------------------------------ what is seen

/// The tree of a view, and which of it the session is shown.
pub(super) struct Shown {
    pub rows: FileTree,
    /// A shared folder's content may be written.
    pub writable: bool,
}

impl Shown {
    pub(super) async fn read(app: &App, who: &Bound, view: &View) -> Result<Self, MethodError> {
        let writable = view.may(app, who, ADD).await;
        let rows = app.store.file_tree(view.owner).await?;
        Ok(Shown { rows, writable })
    }

    /// Whether the view shows the node: in a shared folder, what is under it and not in
    /// the trash; who may write sees the trash inside it too.
    pub(super) fn sees(&self, tree: &Tree<'_>, view: &View, id: FileNodeId) -> bool {
        match &view.share {
            None => tree.node(id).is_some(),
            Some(share) => {
                tree.within(id, share.node)
                    && !tree.in_trash(share.node)
                    && (self.writable || !tree.in_trash(id))
            }
        }
    }
}

/// The wraps a view is given: the ring's for what a ring covers, and for one's own files
/// those to keys of the session's device.
struct Wraps {
    all: BTreeMap<ObjectId, Vec<FileWrapRow>>,
    own: BTreeSet<[u8; 8]>,
}

impl Wraps {
    async fn read(
        app: &App,
        who: &Bound,
        view: &View,
        objects: &[ObjectId],
    ) -> Result<Self, MethodError> {
        let mut all: BTreeMap<ObjectId, Vec<FileWrapRow>> = BTreeMap::new();
        for w in app.store.file_wraps(view.owner, objects).await? {
            all.entry(w.object).or_default().push(w);
        }
        let own = if view.own() {
            app.directory
                .device_key_ids(who.scope, &who.device)
                .await
                .map_err(|e| MethodError::server(e.code()))?
                .into_iter()
                .map(|k| k.0)
                .collect()
        } else {
            BTreeSet::new()
        };
        Ok(Wraps { all, own })
    }

    fn of(&self, objects: &[ObjectId], ring: Option<AccountId>) -> Vec<Value> {
        objects
            .iter()
            .filter_map(|o| self.all.get(o))
            .flatten()
            .filter(|w| w.ring.is_some() || self.own.contains(&w.key_id))
            .map(|w| {
                let mut out = json!({"objectId": w.object, "wrap": b64(&w.wrap)});
                if let (Some((lineage, epoch)), Some(account), Some(out)) =
                    (w.ring, ring, out.as_object_mut())
                {
                    out.insert(
                        "ring".into(),
                        json!({"account": account, "lineage": lineage, "epoch": epoch}),
                    );
                }
                out
            })
            .collect()
    }
}

fn rights(view: &View, writable: bool, trashed: bool, directory: bool) -> Value {
    json!({
        "mayRead": true,
        "mayWrite": writable && !trashed,
        "mayShare": view.own() && directory,
        "mayDestroy": view.own(),
    })
}

pub async fn get(
    app: &App,
    who: &Bound,
    arguments: &Map<String, Value>,
) -> Result<Value, MethodError> {
    let view = account_view(app, who, arguments, &["ids", "properties"]).await?;
    let wanted = properties(arguments, &PROPERTIES)?;
    let asked = strings(arguments, "ids")?;
    if asked.as_ref().is_some_and(|ids| ids.len() > MAX_NODES) {
        return Err(MethodError::new("requestTooLarge"));
    }
    let shown = Shown::read(app, who, &view).await?;
    let tree = Tree::new(&shown.rows);
    let mut not_found = Vec::new();
    let nodes: Vec<&FileNodeRow> = match asked {
        None => shown
            .rows
            .nodes
            .iter()
            .filter(|n| shown.sees(&tree, &view, n.id))
            .collect(),
        Some(ids) => {
            let mut found = Vec::new();
            for id in ids.into_iter().collect::<BTreeSet<_>>() {
                match id
                    .parse::<FileNodeId>()
                    .ok()
                    .filter(|id| shown.sees(&tree, &view, *id))
                    .and_then(|id| tree.node(id))
                {
                    Some(node) => found.push(node),
                    None => not_found.push(id),
                }
            }
            found
        }
    };
    let files: Vec<FileNodeId> = nodes
        .iter()
        .filter(|n| !n.directory)
        .map(|n| n.id)
        .collect();
    let current: BTreeMap<FileNodeId, FileVersionRow> = app
        .store
        .file_versions(view.owner, &files)
        .await?
        .into_iter()
        .filter(|v| tree.node(v.node).and_then(|n| n.version) == Some(v.no))
        .map(|v| (v.node, v))
        .collect();
    let objects: Vec<ObjectId> = nodes
        .iter()
        .map(|n| n.name_object)
        .chain(current.values().flat_map(|v| [v.info_object, v.content]))
        .collect();
    let wraps = Wraps::read(app, who, &view, &objects).await?;
    let root = view.share.as_ref().map(|s| s.node);
    let list: Vec<Value> = nodes
        .iter()
        .map(|n| {
            let ring = tree.ring_of(n.id);
            let version = current.get(&n.id);
            let mut sealed = json!({
                "account": view.owner.account,
                "name": {"objectId": n.name_object, "data": b64(&n.name)},
            });
            let mut mine = vec![n.name_object];
            if let (Some(v), Some(sealed)) = (version, sealed.as_object_mut()) {
                sealed.insert(
                    "info".into(),
                    json!({"objectId": v.info_object, "data": b64(&v.info)}),
                );
                sealed.insert(
                    "content".into(),
                    json!({"objectId": v.content, "parts": v.parts}),
                );
                mine.extend([v.info_object, v.content]);
            }
            if let Some(sealed) = sealed.as_object_mut() {
                sealed.insert("wraps".into(), wraps.of(&mine, ring).into());
            }
            let share = tree.share_at(n.id).filter(|_| view.own());
            only(
                json!({
                    "id": n.id,
                    "parentId": n.parent.filter(|_| Some(n.id) != root),
                    "nodeType": if n.directory { "directory" } else { "file" },
                    "created": date(n.created),
                    "modified": date(n.modified),
                    "trashed": n.trashed.map(date),
                    "version": n.version,
                    "size": version.map(|v| v.parts.iter().sum::<u64>()),
                    "sharedAs": share.map(|s| json!({"accountId": s.container, "active": s.active})),
                    "sealedTo": ring,
                    "myRights": rights(&view, shown.writable, tree.in_trash(n.id), n.directory),
                    "sealed": sealed,
                }),
                &wanted,
            )
        })
        .collect();
    Ok(json!({
        "accountId": view.scope.account,
        "state": shown.rows.state.to_string(),
        "list": list,
        "notFound": not_found,
    }))
}

pub async fn versions(
    app: &App,
    who: &Bound,
    arguments: &Map<String, Value>,
) -> Result<Value, MethodError> {
    let view = account_view(app, who, arguments, &["ids"]).await?;
    let ids =
        strings(arguments, "ids")?.ok_or_else(|| MethodError::arguments("ids is required"))?;
    if ids.len() > MAX_GET {
        return Err(MethodError::new("requestTooLarge"));
    }
    let shown = Shown::read(app, who, &view).await?;
    let tree = Tree::new(&shown.rows);
    let mut found = Vec::new();
    let mut not_found = Vec::new();
    for id in ids.into_iter().collect::<BTreeSet<_>>() {
        match id.parse::<FileNodeId>().ok().filter(|id| {
            shown.sees(&tree, &view, *id) && tree.node(*id).is_some_and(|n| !n.directory)
        }) {
            Some(id) => found.push(id),
            None => not_found.push(id),
        }
    }
    let all = app.store.file_versions(view.owner, &found).await?;
    let objects: Vec<ObjectId> = all
        .iter()
        .flat_map(|v| [v.info_object, v.content])
        .collect();
    let wraps = Wraps::read(app, who, &view, &objects).await?;
    let list: Vec<Value> = all
        .iter()
        .map(|v| {
            json!({
                "nodeId": v.node,
                "version": v.no,
                "current": tree.node(v.node).and_then(|n| n.version) == Some(v.no),
                "created": date(v.created),
                "by": {"did": v.by_did, "device": v.by_device},
                "restoredFrom": v.restored_from,
                "size": v.parts.iter().sum::<u64>(),
                "sealed": {
                    "account": view.owner.account,
                    "info": {"objectId": v.info_object, "data": b64(&v.info)},
                    "content": {"objectId": v.content, "parts": v.parts},
                    "wraps": wraps.of(&[v.info_object, v.content], tree.ring_of(v.node)),
                },
            })
        })
        .collect();
    Ok(json!({
        "accountId": view.scope.account,
        "state": shown.rows.state.to_string(),
        "list": list,
        "notFound": not_found,
    }))
}

// ------------------------------------------------------------------ changes

/// Why one object of a `/set` was not changed (RFC 8620 section 5.3).
#[derive(Debug)]
pub(in crate::web::app) struct SetError {
    pub kind: &'static str,
    pub description: String,
}

impl SetError {
    pub(super) fn new(kind: &'static str, description: impl Into<String>) -> Self {
        SetError {
            kind,
            description: description.into(),
        }
    }
    fn invalid(why: impl Into<String>) -> Self {
        SetError::new("invalidProperties", why)
    }
    fn forbidden(why: impl Into<String>) -> Self {
        SetError::new("forbidden", why)
    }
    fn missing() -> Self {
        SetError::new("notFound", "no such node")
    }
    fn to_json(&self) -> Value {
        json!({"type": self.kind, "description": self.description})
    }
}

impl From<StoreError> for SetError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::StateChanged => SetError::new("stateMismatch", "the files changed"),
            StoreError::RecipientsChanged => SetError::new(
                "recipientsChanged",
                "the keys to wrap to changed; fetch them and wrap again",
            ),
            StoreError::ObjectGone => SetError::new(
                "blobNotFound",
                "the content is not uploaded whole by this identity",
            ),
            StoreError::Invalid(what) => SetError::invalid(what),
            StoreError::NotFound(_) => SetError::missing(),
            e => {
                tracing::error!(code = e.code(), "a file change failed");
                SetError::new("serverFail", "the change failed; try again later")
            }
        }
    }
}

impl From<MethodError> for SetError {
    fn from(_: MethodError) -> Self {
        SetError::new("serverFail", "the change failed; try again later")
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Record {
    object_id: ObjectId,
    data: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::web::app) struct Wrapped {
    object_id: ObjectId,
    wrap: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewVersion {
    info: Record,
    content: ObjectId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Create {
    id: FileNodeId,
    #[serde(default)]
    parent_id: Option<FileNodeId>,
    node_type: String,
    name: Record,
    #[serde(default)]
    version: Option<NewVersion>,
    wraps: Vec<Wrapped>,
}

/// A member that may be left out, or be null.
fn nullable<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<FileNodeId>>, D::Error> {
    Option::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Replace {
    info: Record,
    content: ObjectId,
    base: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Restore {
    version: u32,
    base: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Patch {
    #[serde(default, deserialize_with = "nullable")]
    parent_id: Option<Option<FileNodeId>>,
    #[serde(default)]
    trashed: Option<bool>,
    #[serde(default)]
    name: Option<Record>,
    #[serde(default)]
    version: Option<Replace>,
    #[serde(default)]
    restore: Option<Restore>,
    #[serde(default)]
    wraps: Vec<Wrapped>,
}

/// A sealed record as sent: its header must name the object it is listed as.
fn record(r: &Record) -> Result<Vec<u8>, SetError> {
    let bytes = BASE64URL_NOPAD
        .decode(r.data.as_bytes())
        .ok()
        .filter(|b| b.len() <= MAX_RECORD)
        .ok_or_else(|| SetError::invalid("a sealed record is base64url of at most 4096 octets"))?;
    check_header(&bytes, r.object_id)
        .map_err(|_| SetError::invalid("a sealed record is not the object it names"))?;
    Ok(bytes)
}

/// The keys that something must be wrapped to now.
pub(in crate::web::app) struct Recipients {
    keys: BTreeSet<[u8; 8]>,
    ring: Option<(u32, u64)>,
    pub guard: KeyGuard,
}

/// The keys for what lies in `owner`'s files: the identity's own, or a shared folder's
/// ring.
pub(in crate::web::app) async fn recipients(
    app: &App,
    owner: AccountScope,
    container: Option<AccountId>,
) -> Result<Recipients, SetError> {
    let failed = |e: DirectoryError| match e {
        DirectoryError::RekeyDue => SetError::new(
            "rekeyRequired",
            "the shared folder needs a new key before anything is written there",
        ),
        DirectoryError::NoRecipient => SetError::new(
            "noRecipientKey",
            "there is no key that this could be wrapped to",
        ),
        e => {
            tracing::warn!(code = e.code(), "keys for a file were not found");
            SetError::new("serverFail", "the keys cannot be confirmed now; try again")
        }
    };
    let found = match container {
        None => app.directory.recipients(owner).await.map_err(failed)?,
        Some(account) => app
            .grants
            .ring_recipient(AccountScope {
                tenant: owner.tenant,
                account,
            })
            .await
            .map_err(failed)?,
    };
    Ok(Recipients {
        keys: found.keys.iter().map(|k| k.key_id.0).collect(),
        ring: found.ring.map(|r| (r.lineage, r.epoch)),
        guard: match container {
            None => KeyGuard::Identity {
                account: owner.account,
                revision: found.revision,
            },
            Some(container) => KeyGuard::Ring {
                container,
                revision: found.revision,
            },
        },
    })
}

/// The wraps sent, which must be exactly one for each recipient key of each of
/// `objects`, and nothing else.
pub(in crate::web::app) fn wraps(
    sent: &[Wrapped],
    objects: &BTreeSet<ObjectId>,
    to: &Recipients,
) -> Result<Vec<FileWrapRow>, SetError> {
    let wrong = || {
        SetError::new(
            "recipientsChanged",
            "wrap each new or moved object once to each of the current keys",
        )
    };
    let mut held = BTreeSet::new();
    let mut out = Vec::new();
    for w in sent {
        let bytes = BASE64URL_NOPAD
            .decode(w.wrap.as_bytes())
            .map_err(|_| SetError::invalid("a wrap is base64url"))?;
        let KeyId(key_id) = Wrap::from_bytes(&bytes)
            .map_err(|_| SetError::invalid("not a key wrap"))?
            .key_id;
        if !objects.contains(&w.object_id)
            || !to.keys.contains(&key_id)
            || !held.insert((w.object_id, key_id))
        {
            tracing::debug!(key = %HEXLOWER.encode(&key_id), "an unwanted wrap");
            return Err(wrong());
        }
        out.push(FileWrapRow {
            object: w.object_id,
            key_id,
            wrap: bytes,
            ring: to.ring,
        });
    }
    if held.len() != objects.len().saturating_mul(to.keys.len()) {
        return Err(wrong());
    }
    Ok(out)
}

fn distinct(objects: &[ObjectId]) -> Result<BTreeSet<ObjectId>, SetError> {
    let set: BTreeSet<ObjectId> = objects.iter().copied().collect();
    if set.len() == objects.len() {
        Ok(set)
    } else {
        Err(SetError::invalid("each object has its own id"))
    }
}

/// A version row of new content.
fn new_version(
    who: &Bound,
    node: FileNodeId,
    no: u32,
    info: &Record,
    content: ObjectId,
    at: i64,
) -> Result<FileVersionRow, SetError> {
    Ok(FileVersionRow {
        node,
        no,
        info_object: info.object_id,
        info: record(info)?,
        content,
        parts: Vec::new(),
        restored_from: None,
        by_did: who.did.clone(),
        by_device: who.device.clone(),
        created: at,
    })
}

/// A folder something may be put in, as this view may name it.
fn destination(
    shown: &Shown,
    tree: &Tree<'_>,
    view: &View,
    parent: Option<FileNodeId>,
) -> Result<(), SetError> {
    let Some(id) = parent else {
        return if view.own() {
            Ok(())
        } else {
            Err(SetError::forbidden(
                "only the folder itself and what is in it",
            ))
        };
    };
    let node = tree
        .node(id)
        .filter(|_| shown.sees(tree, view, id))
        .ok_or_else(|| SetError::invalid("no such folder"))?;
    if !node.directory {
        return Err(SetError::invalid("the parent is not a folder"));
    }
    if tree.in_trash(id) {
        return Err(SetError::forbidden("the folder is in the trash"));
    }
    Ok(())
}

async fn create(
    app: &App,
    who: &Bound,
    view: &View,
    shown: &Shown,
    asked: &Create,
    at: i64,
) -> Result<FileCommit, SetError> {
    if !shown.writable {
        return Err(SetError::forbidden("you may not add to this folder"));
    }
    let tree = Tree::new(&shown.rows);
    if shown.rows.nodes.len() >= MAX_NODES {
        return Err(SetError::new("overQuota", "too many files and folders"));
    }
    if asked.id.0 <= 0 || tree.node(asked.id).is_some() {
        return Err(SetError::invalid("id: choose another random id"));
    }
    destination(shown, &tree, view, asked.parent_id)?;
    if asked.parent_id.map_or(0, |p| tree.chain(p).len()) >= MAX_DEPTH {
        return Err(SetError::invalid("folders are nested too deeply"));
    }
    let directory = match asked.node_type.as_str() {
        "directory" => true,
        "file" => false,
        _ => return Err(SetError::invalid("nodeType is file or directory")),
    };
    if directory != asked.version.is_none() {
        return Err(SetError::invalid("a file has a version, a folder none"));
    }
    let version = asked
        .version
        .as_ref()
        .map(|v| new_version(who, asked.id, 1, &v.info, v.content, at))
        .transpose()?;
    let mut objects = vec![asked.name.object_id];
    if let Some(v) = &version {
        objects.extend([v.info_object, v.content]);
    }
    let objects = distinct(&objects)?;
    let ring = asked.parent_id.and_then(|p| tree.ring_of(p));
    let to = recipients(app, view.owner, ring).await?;
    let row = FileNodeRow {
        id: asked.id,
        parent: asked.parent_id,
        directory,
        version: version.as_ref().map(|v| v.no),
        name_object: asked.name.object_id,
        name: record(&asked.name)?,
        trashed: None,
        created: at,
        modified: at,
    };
    Ok(FileCommit {
        expect: shown.rows.state,
        guards: vec![to.guard],
        wraps: wraps(&asked.wraps, &objects, &to)?,
        ops: vec![FileOp::Create(row, version)],
    })
}

/// Every sealed object of `nodes`: names, and the descriptions and contents of every
/// version.
pub(super) async fn objects_of(
    app: &App,
    owner: AccountScope,
    tree: &Tree<'_>,
    nodes: &[FileNodeId],
) -> Result<BTreeSet<ObjectId>, SetError> {
    let mut out: BTreeSet<ObjectId> = nodes
        .iter()
        .filter_map(|n| tree.node(*n))
        .map(|n| n.name_object)
        .collect();
    for v in app.store.file_versions(owner, nodes).await? {
        out.extend([v.info_object, v.content]);
    }
    Ok(out)
}

async fn update(
    app: &App,
    who: &Bound,
    view: &View,
    shown: &Shown,
    id: FileNodeId,
    patch: &Patch,
    at: i64,
) -> Result<FileCommit, SetError> {
    let tree = Tree::new(&shown.rows);
    let node = tree
        .node(id)
        .filter(|_| shown.sees(&tree, view, id))
        .ok_or_else(SetError::missing)?;
    if !shown.writable {
        return Err(SetError::forbidden("you may not change this folder"));
    }
    if view.share.as_ref().is_some_and(|s| s.node == id) {
        return Err(SetError::forbidden(
            "the shared folder itself is its owner's to change",
        ));
    }
    let mut commit = FileCommit {
        expect: shown.rows.state,
        ..FileCommit::default()
    };
    let other = patch.parent_id.is_some()
        || patch.name.is_some()
        || patch.version.is_some()
        || patch.restore.is_some();
    if let Some(trashed) = patch.trashed {
        if other || !patch.wraps.is_empty() {
            return Err(SetError::invalid("trashed is changed on its own"));
        }
        if trashed {
            if !view.may(app, who, REMOVE).await {
                return Err(SetError::forbidden("you may not remove from this folder"));
            }
            if tree.in_trash(id) {
                return Err(SetError::invalid("it is in the trash already"));
            }
        } else {
            if node.trashed.is_none() {
                return Err(SetError::invalid(
                    "it is not what was put in the trash; restore that",
                ));
            }
            if node.parent.is_some_and(|p| tree.in_trash(p)) {
                return Err(SetError::forbidden("restore the folder it is in first"));
            }
        }
        commit.ops.push(FileOp::Trash {
            node: id,
            at: trashed.then_some(at),
        });
        return Ok(commit);
    }
    if !other {
        return Err(SetError::invalid("nothing to change"));
    }
    if tree.in_trash(id) {
        return Err(SetError::forbidden("it is in the trash"));
    }
    let moved = patch.parent_id.is_some();
    if moved && (patch.version.is_some() || patch.restore.is_some()) {
        return Err(SetError::invalid("move and write in separate changes"));
    }
    if patch.version.is_some() && patch.restore.is_some() {
        return Err(SetError::invalid("one new version at a time"));
    }
    let mut ring = tree.ring_of(id);
    // What must be wrapped again, and what is new.
    let mut again = BTreeSet::new();
    let mut new = Vec::new();
    if let Some(parent) = patch.parent_id {
        destination(shown, &tree, view, parent)?;
        if parent.is_some_and(|p| tree.within(p, id)) {
            return Err(SetError::invalid("a folder cannot go into itself"));
        }
        if parent.map_or(0, |p| tree.chain(p).len()) + tree.height(id) > MAX_DEPTH {
            return Err(SetError::invalid("folders are nested too deeply"));
        }
        if parent.is_some_and(|p| tree.under_share(p)) && tree.holds_share(id) {
            return Err(SetError::forbidden(
                "a shared folder cannot be put into another",
            ));
        }
        // A shared folder keeps its own ring wherever it goes.
        let to = match tree.share_at(id).filter(|s| s.active) {
            Some(share) => Some(share.container),
            None => parent.and_then(|p| tree.ring_of(p)),
        };
        if to != ring {
            if !view.own() {
                return Err(SetError::forbidden(
                    "only the owner moves things in or out of a shared folder",
                ));
            }
            again = objects_of(app, view.owner, &tree, &tree.subtree(id)).await?;
            ring = to;
        }
        commit.ops.push(FileOp::Move {
            node: id,
            parent,
            at,
        });
    }
    if let Some(name) = &patch.name {
        again.remove(&node.name_object);
        new.push(name.object_id);
        commit.ops.push(FileOp::Rename {
            node: id,
            name_object: name.object_id,
            name: record(name)?,
            at,
        });
    }
    let current = |base: u32| {
        let current = node
            .version
            .ok_or_else(|| SetError::invalid("a folder has no versions"))?;
        if current != base {
            return Err(SetError::new(
                "conflict",
                format!("the current version is {current}"),
            ));
        }
        if current >= MAX_VERSIONS {
            return Err(SetError::new("overQuota", "the file has too many versions"));
        }
        current
            .checked_add(1)
            .ok_or_else(|| SetError::invalid("version"))
    };
    if let Some(v) = &patch.version {
        let row = new_version(who, id, current(v.base)?, &v.info, v.content, at)?;
        new.extend([row.info_object, row.content]);
        commit.ops.push(FileOp::Version(row));
    }
    if let Some(r) = &patch.restore {
        let no = current(r.base)?;
        let from = app
            .store
            .file_versions(view.owner, &[id])
            .await?
            .into_iter()
            .find(|v| v.no == r.version)
            .ok_or_else(|| SetError::invalid("no such version"))?;
        commit.ops.push(FileOp::Version(FileVersionRow {
            no,
            restored_from: Some(from.no),
            by_did: who.did.clone(),
            by_device: who.device.clone(),
            created: at,
            ..from
        }));
    }
    let mut needed = distinct(&new)?;
    if !again.is_empty() {
        commit
            .ops
            .insert(0, FileOp::Rewrap(again.iter().copied().collect()));
        needed.extend(again);
    }
    if needed.is_empty() {
        if !patch.wraps.is_empty() {
            return Err(SetError::invalid("nothing here needs wraps"));
        }
    } else {
        let to = recipients(app, view.owner, ring).await?;
        commit.guards.push(to.guard);
        commit.wraps = wraps(&patch.wraps, &needed, &to)?;
    }
    Ok(commit)
}

async fn destroy(
    app: &App,
    view: &View,
    shown: &Shown,
    id: FileNodeId,
) -> Result<FileCommit, SetError> {
    let tree = Tree::new(&shown.rows);
    if !shown.sees(&tree, view, id) {
        return Err(SetError::missing());
    }
    if !view.own() {
        return Err(SetError::forbidden("only the owner removes for good"));
    }
    if !tree.in_trash(id) {
        return Err(SetError::forbidden("put it in the trash first"));
    }
    let nodes = tree.subtree(id);
    for node in &nodes {
        if let Some(share) = tree.share_at(*node) {
            let tenant = view.owner.tenant;
            let granted = match app.grants.snapshot(tenant).await {
                Ok(replica) => replica
                    .grants_on(&mailbox_node(share.container))
                    .next()
                    .is_some(),
                Err(_) => true,
            };
            if granted {
                return Err(SetError::new(
                    "stillShared",
                    "remove everyone from the shared folder first",
                ));
            }
        }
    }
    Ok(FileCommit {
        expect: shown.rows.state,
        ops: vec![FileOp::Destroy(nodes)],
        ..FileCommit::default()
    })
}

/// One change of a `/set`.
enum Asked {
    Create(Box<Create>),
    Update(FileNodeId, Box<Patch>),
    Destroy(FileNodeId),
}

/// Make one change, from the tree as it is, again if it changed meanwhile.
async fn make(
    app: &App,
    who: &Bound,
    view: &View,
    asked: &Asked,
    expected: Option<u64>,
) -> Result<u64, SetError> {
    let at = super::super::session::unix_time()
        .ok_or_else(|| SetError::new("serverFail", "no clock"))?;
    for _ in 0..ATTEMPTS {
        let shown = Shown::read(app, who, view).await?;
        if expected.is_some_and(|e| e != shown.rows.state) {
            return Err(SetError::new("stateMismatch", "the files changed"));
        }
        let commit = match asked {
            Asked::Create(c) => create(app, who, view, &shown, c, at).await?,
            Asked::Update(id, patch) => update(app, who, view, &shown, *id, patch, at).await?,
            Asked::Destroy(id) => destroy(app, view, &shown, *id).await?,
        };
        match app.store.commit_files(view.owner, &commit).await {
            Ok(done) => {
                for object in done.gone {
                    // What is left, the sweeper removes.
                    if app.blobs.delete(view.owner.tenant, object).await.is_ok() {
                        let _ = app.store.forget_object(view.owner.tenant, object).await;
                    }
                }
                return Ok(done.state);
            }
            Err(StoreError::StateChanged) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(SetError::new(
        "stateMismatch",
        "the files keep changing; try again",
    ))
}

pub async fn set(
    app: &App,
    who: &Bound,
    arguments: &Map<String, Value>,
) -> Result<Value, MethodError> {
    let view = account_view(
        app,
        who,
        arguments,
        &["ifInState", "create", "update", "destroy"],
    )
    .await?;
    let object = |name: &str| match optional(arguments, name) {
        None => Ok(Map::new()),
        Some(Value::Object(o)) => Ok(o.clone()),
        Some(_) => Err(MethodError::arguments(format!("{name} must be an object"))),
    };
    let (creates, updates) = (object("create")?, object("update")?);
    let destroys = strings(arguments, "destroy")?.unwrap_or_default();
    if creates.len() + updates.len() + destroys.len() > MAX_SET {
        return Err(MethodError::new("requestTooLarge"));
    }
    let old = app.store.file_tree(view.owner).await?.state;
    let mut expected = match optional(arguments, "ifInState") {
        None => None,
        Some(v) => {
            if v.as_str() != Some(old.to_string().as_str()) {
                return Err(MethodError::new("stateMismatch"));
            }
            Some(old)
        }
    };
    let mut changes: Vec<(&str, String, Result<Asked, SetError>)> = Vec::new();
    // Parents before what goes into them.
    let mut waiting: Vec<(String, Result<Create, SetError>)> = creates
        .into_iter()
        .map(|(key, v)| {
            let create =
                serde_json::from_value::<Create>(v).map_err(|e| SetError::invalid(e.to_string()));
            (key, create)
        })
        .collect();
    while !waiting.is_empty() {
        let later: BTreeSet<FileNodeId> = waiting
            .iter()
            .filter_map(|(_, c)| c.as_ref().ok().map(|c| c.id))
            .collect();
        let at = waiting
            .iter()
            .position(|(_, c)| {
                c.as_ref()
                    .map_or(true, |c| c.parent_id.is_none_or(|p| !later.contains(&p)))
            })
            .unwrap_or(0);
        let (key, create) = waiting.remove(at);
        changes.push(("create", key, create.map(|c| Asked::Create(Box::new(c)))));
    }
    for (key, v) in updates {
        let asked = key
            .parse::<FileNodeId>()
            .map_err(|_| SetError::missing())
            .and_then(|id| {
                serde_json::from_value::<Patch>(v)
                    .map(|p| Asked::Update(id, Box::new(p)))
                    .map_err(|e| SetError::invalid(e.to_string()))
            });
        changes.push(("update", key, asked));
    }
    for key in destroys {
        let asked = key
            .parse::<FileNodeId>()
            .map(Asked::Destroy)
            .map_err(|_| SetError::missing());
        changes.push(("destroy", key, asked));
    }

    let mut new = old;
    let (mut created, mut updated, mut destroyed) = (Map::new(), Map::new(), Vec::new());
    let (mut not_created, mut not_updated, mut not_destroyed) =
        (Map::new(), Map::new(), Map::new());
    for (kind, key, asked) in changes {
        let (done, id) = match asked {
            Ok(asked) => {
                let id = match &asked {
                    Asked::Create(c) => Some(c.id),
                    _ => None,
                };
                (make(app, who, &view, &asked, expected).await, id)
            }
            Err(e) => (Err(e), None),
        };
        match done {
            Ok(state) => {
                new = state;
                expected = expected.map(|_| state);
                match kind {
                    "create" => {
                        created.insert(key, json!({"id": id}));
                    }
                    "update" => {
                        updated.insert(key, Value::Null);
                    }
                    _ => destroyed.push(key),
                }
            }
            Err(e) => {
                let not = match kind {
                    "create" => &mut not_created,
                    "update" => &mut not_updated,
                    _ => &mut not_destroyed,
                };
                not.insert(key, e.to_json());
            }
        }
    }
    Ok(json!({
        "accountId": view.scope.account,
        "oldState": old.to_string(),
        "newState": new.to_string(),
        "created": created,
        "updated": updated,
        "destroyed": destroyed,
        "notCreated": not_created,
        "notUpdated": not_updated,
        "notDestroyed": not_destroyed,
    }))
}
