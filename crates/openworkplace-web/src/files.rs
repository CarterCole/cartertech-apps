//! Files in the web client (`docs/files.md`): what the server lists, what this browser
//! can open of it, the tree on the screen, and the sealed objects of each change. No
//! browser calls here.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use openworkplace_types::files::{
    ContentKey, FilePart, InfoRecord, NameRecord, open_info, open_name, seal_record, shown_name,
};
use openworkplace_types::meta::ObjectWrap;
use openworkplace_types::sharing::{Keyring, Person, access_of, verified_identity};
use openworkplace_types::vault::ExchangeKey;
use openworkplace_types::vault::hpke::X25519Secret;
use openworkplace_types::vault::rkey::{HighWater, recipients};
use openworkplace_types::vault::share::Access;
use openworkplace_types::{AccountId, FileNodeId, ObjectId};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{self, Failure};

/// The JMAP capability of files.
pub const FILES: &str = "https://apps.cartercole.net/ns/jmap/sealed/files";
const CORE: &str = "urn:ietf:params:jmap:core";
/// The most versions asked about in one call.
pub const VERSION_BATCH: usize = 100;

/// A request of file methods.
pub fn request(calls: Value) -> Value {
    json!({"using": [CORE, FILES], "methodCalls": calls})
}

/// A call on an account's files.
pub fn call(method: &str, mut arguments: Value, account: AccountId) -> Value {
    if let Some(a) = arguments.as_object_mut() {
        a.insert("accountId".into(), json!(account));
    }
    request(json!([[method, arguments, "f"]]))
}

// ------------------------------------------------------------------ accounts

/// An account of files: one's own, or a folder someone shares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAccount {
    /// Its id.
    pub id: AccountId,
    /// The owner's address, for a shared folder.
    pub owner: String,
    /// One's own files.
    pub own: bool,
    /// Something may be written there.
    pub writable: bool,
    /// For a shared folder, its organisation and root node.
    pub shared: Option<(String, FileNodeId)>,
}

/// The accounts of files a JMAP session lists: one's own first.
pub fn accounts(session: &api::JmapSession) -> Vec<FileAccount> {
    let Some(all) = session.accounts.as_object() else {
        return Vec::new();
    };
    let mut out: Vec<FileAccount> = all
        .iter()
        .filter_map(|(id, value)| {
            let files = value.get("accountCapabilities")?.get(FILES)?;
            let own = value.get("isPersonal").and_then(Value::as_bool) == Some(true);
            let text = |name: &str| files.get(name).and_then(Value::as_str);
            let shared = match (text("org"), text("root")) {
                (Some(org), Some(root)) => Some((org.to_owned(), root.parse().ok()?)),
                _ => None,
            };
            if !own && shared.is_none() {
                return None;
            }
            Some(FileAccount {
                id: id.parse().ok()?,
                owner: value.get("name").and_then(Value::as_str)?.to_owned(),
                own,
                writable: value.get("isReadOnly").and_then(Value::as_bool) == Some(false),
                shared,
            })
        })
        .collect();
    out.sort_by(|a, b| (!a.own, &a.owner, a.id).cmp(&(!b.own, &b.owner, b.id)));
    out
}

// ------------------------------------------------------------------ the wire

/// A sealed record as listed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    /// Its object.
    pub object_id: ObjectId,
    /// Its bytes, base64url.
    pub data: String,
}

/// Where a content's parts are.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Content {
    /// The sealed object.
    pub object_id: ObjectId,
    /// The sealed length of each part.
    pub parts: Vec<u64>,
}

/// The ring key a wrap was made to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Ring {
    /// The container account.
    pub account: AccountId,
    /// The lineage.
    pub lineage: u32,
    /// The epoch.
    pub epoch: u64,
}

/// A key wrap as listed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wrapped {
    /// The object.
    pub object_id: ObjectId,
    /// The wrap, base64url.
    pub wrap: String,
    /// For a shared folder.
    #[serde(default)]
    pub ring: Option<Ring>,
}

/// The sealed side of a node or version.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sealed {
    /// The account the files are in, part of every sealing context.
    pub account: AccountId,
    /// The name; a version has none.
    #[serde(default)]
    pub name: Option<Record>,
    /// The description of a file's version.
    #[serde(default)]
    pub info: Option<Record>,
    /// Its content.
    #[serde(default)]
    pub content: Option<Content>,
    /// The wraps this session is given.
    pub wraps: Vec<Wrapped>,
}

/// A folder's share, as its owner sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedAs {
    /// The container account.
    pub account_id: AccountId,
    /// Whether it is shared yet.
    pub active: bool,
}

/// What may be done with a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rights {
    /// Change it or add to it.
    pub may_write: bool,
    /// Share it.
    pub may_share: bool,
    /// Remove it for good.
    pub may_destroy: bool,
}

/// A node as `FileNode/get` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    /// Its id.
    pub id: FileNodeId,
    /// The folder it is in.
    pub parent_id: Option<FileNodeId>,
    /// `file` or `directory`.
    pub node_type: String,
    /// When it last changed.
    pub modified: String,
    /// When it was put in the trash.
    pub trashed: Option<String>,
    /// A file's current version.
    pub version: Option<u32>,
    /// Its own share.
    #[serde(default)]
    pub shared_as: Option<SharedAs>,
    /// The container whose ring covers it.
    #[serde(default)]
    pub sealed_to: Option<AccountId>,
    /// What may be done.
    pub my_rights: Rights,
    /// What is sealed.
    pub sealed: Sealed,
}

impl Node {
    /// A folder.
    pub fn folder(&self) -> bool {
        self.node_type == "directory"
    }
}

/// A version as `FileVersion/get` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    /// The file.
    pub node_id: FileNodeId,
    /// Its number.
    pub version: u32,
    /// Whether it is the file now.
    pub current: bool,
    /// When it was written.
    pub created: String,
    /// The version it restored.
    #[serde(default)]
    pub restored_from: Option<u32>,
    /// What is sealed.
    pub sealed: Sealed,
}

/// The first method response, or the error it was.
pub fn answer(response: &Value, method: &str) -> Result<Value, Failure> {
    api::response(response, "f", method)
}

// ------------------------------------------------------------------ opening

/// The keys this browser holds: its own receive keys, and the rings it was given.
#[derive(Clone, Copy)]
pub struct Held<'a> {
    /// Its receive keys.
    pub own: &'a [ExchangeKey],
    /// The ring keys.
    pub rings: &'a Keyring,
}

fn wraps_of(sealed: &Sealed) -> Vec<ObjectWrap> {
    sealed
        .wraps
        .iter()
        .filter_map(|w| {
            Some(ObjectWrap {
                object_id: w.object_id,
                wrap: api::bytes(&w.wrap).ok()?.into(),
            })
        })
        .collect()
}

impl Held<'_> {
    /// The keys that may open the wraps listed.
    fn keys(&self, sealed: &Sealed) -> Vec<ExchangeKey> {
        let mut out: Vec<ExchangeKey> = self.own.to_vec();
        let rings: BTreeSet<(AccountId, u32, u64)> = sealed
            .wraps
            .iter()
            .filter_map(|w| w.ring.map(|r| (r.account, r.lineage, r.epoch)))
            .collect();
        out.extend(rings.into_iter().filter_map(|(account, lineage, epoch)| {
            self.rings.inbound_key(&account.to_string(), lineage, epoch)
        }));
        out
    }

    fn with<T>(&self, sealed: &Sealed, f: impl FnOnce(&[&dyn X25519Secret]) -> T) -> T {
        let keys = self.keys(sealed);
        let keys: Vec<&dyn X25519Secret> = keys.iter().map(|k| k as &dyn X25519Secret).collect();
        f(&keys)
    }

    /// A node's name, if this browser can open it.
    pub fn name(&self, node: &Node) -> Option<String> {
        let record = node.sealed.name.as_ref()?;
        let data = api::bytes(&record.data).ok()?;
        self.with(&node.sealed, |keys| {
            open_name(
                node.sealed.account,
                node.id,
                record.object_id,
                &data,
                &wraps_of(&node.sealed),
                keys,
            )
        })
        .ok()
        .map(|r| shown_name(&r.name))
    }

    /// What a version of `node` is, if this browser can open it.
    pub fn info(&self, node: FileNodeId, sealed: &Sealed) -> Option<InfoRecord> {
        let (record, content) = (sealed.info.as_ref()?, sealed.content.as_ref()?);
        let data = api::bytes(&record.data).ok()?;
        self.with(sealed, |keys| {
            open_info(
                sealed.account,
                node,
                content.object_id,
                record.object_id,
                &data,
                &wraps_of(sealed),
                keys,
            )
        })
        .ok()
    }

    /// The content key of one of the objects listed.
    pub fn key(&self, sealed: &Sealed, part: FilePart, object: ObjectId) -> Option<ContentKey> {
        self.with(sealed, |keys| {
            ContentKey::unwrap(sealed.account, part, object, &wraps_of(sealed), keys)
        })
        .ok()
    }
}

// ------------------------------------------------------------------ the tree

/// A node with what this browser can open of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// As listed.
    pub node: Node,
    /// Its name; none if no key here opens it.
    pub name: Option<String>,
    /// A file's description.
    pub info: Option<InfoRecord>,
}

impl Entry {
    /// What to call it on the screen.
    pub fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| {
            if self.node.folder() {
                "Sealed folder".to_owned()
            } else {
                "Sealed file".to_owned()
            }
        })
    }
}

/// Open every node listed.
pub fn open(nodes: Vec<Node>, held: Held<'_>) -> Vec<Entry> {
    nodes
        .into_iter()
        .map(|node| Entry {
            name: held.name(&node),
            info: held.info(node.id, &node.sealed),
            node,
        })
        .collect()
}

/// An account's files on the screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    /// The file state they were read at.
    pub state: String,
    entries: Vec<Entry>,
    at: HashMap<FileNodeId, usize>,
}

fn order(a: &&Entry, b: &&Entry) -> std::cmp::Ordering {
    (!a.node.folder(), a.label().to_lowercase(), a.node.id).cmp(&(
        !b.node.folder(),
        b.label().to_lowercase(),
        b.node.id,
    ))
}

impl Tree {
    /// The tree of what was listed.
    pub fn new(state: String, entries: Vec<Entry>) -> Self {
        let at = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.node.id, i))
            .collect();
        Tree { state, entries, at }
    }

    /// The node of that id.
    pub fn get(&self, id: FileNodeId) -> Option<&Entry> {
        self.at.get(&id).and_then(|i| self.entries.get(*i))
    }

    /// The node and the folders it is in, outermost first.
    pub fn path(&self, id: FileNodeId) -> Vec<&Entry> {
        let mut out = Vec::new();
        let mut next = self.get(id);
        while let Some(entry) = next {
            if out.len() > 64 {
                break;
            }
            out.push(entry);
            next = entry.node.parent_id.and_then(|p| self.get(p));
        }
        out.reverse();
        out
    }

    /// Whether the node or a folder it is in is in the trash.
    pub fn in_trash(&self, id: FileNodeId) -> bool {
        self.path(id).iter().any(|e| e.node.trashed.is_some())
    }

    /// What is in a folder (none: the top), folders first, by name; nothing trashed.
    pub fn children(&self, folder: Option<FileNodeId>) -> Vec<&Entry> {
        let mut out: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| e.node.parent_id == folder && e.node.trashed.is_none())
            .collect();
        out.sort_by(order);
        out
    }

    /// What was put in the trash, itself and not inside something else there.
    pub fn trash(&self) -> Vec<&Entry> {
        let mut out: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| {
                e.node.trashed.is_some() && e.node.parent_id.is_none_or(|p| !self.in_trash(p))
            })
            .collect();
        out.sort_by(order);
        out
    }

    /// The node and everything under it.
    pub fn subtree(&self, id: FileNodeId) -> Vec<&Entry> {
        let mut children: BTreeMap<Option<FileNodeId>, Vec<&Entry>> = BTreeMap::new();
        for e in &self.entries {
            children.entry(e.node.parent_id).or_default().push(e);
        }
        let mut out: Vec<&Entry> = self.get(id).into_iter().collect();
        let mut seen: BTreeSet<FileNodeId> = out.iter().map(|e| e.node.id).collect();
        let mut i = 0;
        while let Some(parent) = out.get(i).map(|e| e.node.id) {
            i += 1;
            for child in children.get(&Some(parent)).into_iter().flatten() {
                if seen.insert(child.node.id) {
                    out.push(child);
                }
            }
        }
        out
    }

    /// The file of that name in a folder, whose next version an upload of that name is.
    pub fn file_named(&self, folder: Option<FileNodeId>, name: &str) -> Option<&Entry> {
        self.children(folder)
            .into_iter()
            .find(|e| !e.node.folder() && e.name.as_deref() == Some(name))
    }

    /// Whether the node or anything under it is, or is in, a shared folder.
    fn share_within(&self, id: FileNodeId) -> bool {
        self.subtree(id).iter().any(|e| e.node.shared_as.is_some())
    }

    fn under_share(&self, id: FileNodeId) -> bool {
        self.path(id).iter().any(|e| e.node.shared_as.is_some())
    }

    /// Whether a folder may be shared: not in or around a shared one.
    pub fn may_share(&self, id: FileNodeId) -> bool {
        self.get(id)
            .is_some_and(|e| e.node.folder() && e.node.my_rights.may_share && !self.in_trash(id))
            && (self.get(id).is_some_and(|e| e.node.shared_as.is_some())
                || (!self.under_share(id) && !self.share_within(id)))
    }

    /// The folders a node may be moved to, with their paths as text; none is the top.
    pub fn destinations(&self, id: FileNodeId, own: bool) -> Vec<(Option<FileNodeId>, String)> {
        let Some(entry) = self.get(id) else {
            return Vec::new();
        };
        let moving: BTreeSet<FileNodeId> = self.subtree(id).iter().map(|e| e.node.id).collect();
        let shares = self.share_within(id);
        let mut out: Vec<(Option<FileNodeId>, String)> = self
            .entries
            .iter()
            .filter(|e| {
                e.node.folder()
                    && !moving.contains(&e.node.id)
                    && Some(e.node.id) != entry.node.parent_id
                    && !self.in_trash(e.node.id)
                    && !(shares && self.under_share(e.node.id))
            })
            .map(|e| {
                let path: Vec<String> = self.path(e.node.id).iter().map(|e| e.label()).collect();
                (Some(e.node.id), path.join(" / "))
            })
            .collect();
        out.sort_by_key(|a| a.1.to_lowercase());
        if own && entry.node.parent_id.is_some() {
            out.insert(0, (None, "My files".to_owned()));
        }
        out
    }

    /// The container whose ring covers what is put into a folder.
    pub fn ring_of(&self, folder: Option<FileNodeId>) -> Option<AccountId> {
        folder
            .and_then(|f| self.get(f))
            .and_then(|e| e.node.sealed_to)
    }

    /// Where a node's keys go if it moves to `parent`: `None` if they stay as they
    /// are, else the ring to wrap to (or one's own keys).
    pub fn rewrap_for(
        &self,
        id: FileNodeId,
        parent: Option<FileNodeId>,
    ) -> Option<Option<AccountId>> {
        let node = &self.get(id)?.node;
        // A shared folder keeps its ring wherever it goes.
        if node.shared_as.is_some_and(|s| s.active) {
            return None;
        }
        let to = self.ring_of(parent);
        (to != node.sealed_to).then_some(to)
    }
}

// ------------------------------------------------------------------ writing

/// The keys one's own files are wrapped to: those of every device that may read
/// everything, and of the receive-only ones, as the identity signed them.
pub fn own_recipients(person: &Person, did: &str, now: i64) -> Result<Vec<[u8; 32]>, String> {
    let state = verified_identity(did, &person.key_log).map_err(|e| e.to_string())?;
    let listed = recipients(&state, &person.receive_keys, &mut HighWater::default(), now)
        .map_err(|e| format!("your receive keys do not verify: {e}"))?;
    let keys: BTreeSet<[u8; 32]> = listed
        .into_iter()
        .filter(|r| r.receive_only || r.n > 0)
        .filter(|r| access_of(&state, &r.device, &person.device_scopes, now) == Access::All)
        .map(|r| r.key)
        .collect();
    if keys.is_empty() {
        return Err("no device of yours has a receive key".to_owned());
    }
    Ok(keys.into_iter().collect())
}

/// A random id for a new node.
pub fn node_id() -> Result<FileNodeId, String> {
    let bytes = ObjectId::random().map_err(|e| e.to_string())?.0;
    let mut first = [0; 8];
    for (to, from) in first.iter_mut().zip(bytes) {
        *to = from;
    }
    Ok(FileNodeId((i64::from_be_bytes(first) & i64::MAX).max(1)))
}

/// Wraps as a request lists them.
pub fn wraps_json(wraps: &[ObjectWrap]) -> Vec<Value> {
    wraps
        .iter()
        .map(|w| json!({"objectId": w.object_id, "wrap": api::base64url(&w.wrap)}))
        .collect()
}

/// A new sealed record, its wraps added to `wraps`.
fn record<T: serde::Serialize>(
    owner: AccountId,
    part: FilePart,
    value: &T,
    to: &[[u8; 32]],
    wraps: &mut Vec<ObjectWrap>,
) -> Result<Value, String> {
    let sealed = seal_record(owner, part, value, to).map_err(|e| e.to_string())?;
    wraps.extend(sealed.wraps);
    Ok(json!({"objectId": sealed.object_id, "data": api::base64url(&sealed.bytes)}))
}

/// Where a change is sealed: the account the files are in and the keys to wrap to.
#[derive(Debug, Clone)]
pub struct SealTo {
    /// The owner of the files.
    pub owner: AccountId,
    /// The recipient keys.
    pub keys: Vec<[u8; 32]>,
}

/// An uploaded content and what it is.
#[derive(Debug)]
pub struct Uploaded {
    /// Its key.
    pub key: ContentKey,
    /// The exact length.
    pub size: u64,
    /// What this device says it is.
    pub media_type: String,
    /// Unix seconds.
    pub modified: i64,
}

impl Uploaded {
    fn version(
        &self,
        node: FileNodeId,
        to: &SealTo,
        wraps: &mut Vec<ObjectWrap>,
    ) -> Result<(Value, ObjectId), String> {
        wraps.extend(
            self.key
                .wrap(to.owner, FilePart::Data, &to.keys)
                .map_err(|e| e.to_string())?,
        );
        let info = InfoRecord::new(
            node,
            self.key.object,
            self.size,
            &self.media_type,
            self.modified,
        );
        let info = record(to.owner, FilePart::Info, &info, &to.keys, wraps)?;
        Ok((info, self.key.object))
    }
}

/// The `create` of a folder, or of a file with its first version.
pub fn create(
    to: &SealTo,
    node: FileNodeId,
    parent: Option<FileNodeId>,
    name: &str,
    content: Option<&Uploaded>,
) -> Result<Value, String> {
    let mut wraps = Vec::new();
    let name = NameRecord::new(node, name).map_err(|_| BAD_NAME.to_owned())?;
    let name = record(to.owner, FilePart::Name, &name, &to.keys, &mut wraps)?;
    let mut out = json!({
        "id": node,
        "parentId": parent,
        "nodeType": if content.is_some() { "file" } else { "directory" },
        "name": name,
    });
    if let Some(out) = out.as_object_mut() {
        if let Some(content) = content {
            let (info, content) = content.version(node, to, &mut wraps)?;
            out.insert("version".into(), json!({"info": info, "content": content}));
        }
        out.insert("wraps".into(), wraps_json(&wraps).into());
    }
    Ok(out)
}

/// What is said of a name that cannot be used.
pub const BAD_NAME: &str =
    "A name is 1 to 255 characters, without slashes, and without spaces at either end.";

/// The patch that writes a new version over `base`.
pub fn new_version(
    to: &SealTo,
    node: FileNodeId,
    base: u32,
    content: &Uploaded,
) -> Result<Value, String> {
    let mut wraps = Vec::new();
    let (info, content) = content.version(node, to, &mut wraps)?;
    Ok(json!({
        "version": {"info": info, "content": content, "base": base},
        "wraps": wraps_json(&wraps),
    }))
}

/// The patch that renames a node.
pub fn rename(to: &SealTo, node: FileNodeId, name: &str) -> Result<Value, String> {
    let mut wraps = Vec::new();
    let name = NameRecord::new(node, name).map_err(|_| BAD_NAME.to_owned())?;
    let name = record(to.owner, FilePart::Name, &name, &to.keys, &mut wraps)?;
    Ok(json!({"name": name, "wraps": wraps_json(&wraps)}))
}

/// Wrap the keys of every object of `sealed` again, to `to`: nodes' names and their
/// versions. Fails if this browser cannot open one of them.
pub fn rewrap<'a>(
    held: Held<'_>,
    sealed: impl IntoIterator<Item = &'a Sealed>,
    to: &SealTo,
) -> Result<Vec<ObjectWrap>, String> {
    let mut done = BTreeSet::new();
    let mut out = Vec::new();
    for sealed in sealed {
        let objects = [
            sealed.name.as_ref().map(|r| (FilePart::Name, r.object_id)),
            sealed.info.as_ref().map(|r| (FilePart::Info, r.object_id)),
            sealed
                .content
                .as_ref()
                .map(|c| (FilePart::Data, c.object_id)),
        ];
        for (part, object) in objects.into_iter().flatten() {
            if done.contains(&object) {
                continue;
            }
            // A node lists its current version too; it is wrapped from whichever
            // listing this browser can open.
            let Some(key) = held.key(sealed, part, object) else {
                return Err("This browser cannot open everything in it (something was \
                            uploaded before this browser was added). Do this from a \
                            browser that can."
                    .to_owned());
            };
            done.insert(object);
            out.extend(
                key.wrap(to.owner, part, &to.keys)
                    .map_err(|e| e.to_string())?,
            );
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ words

/// A length as a person reads it.
pub fn size(octets: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if octets < 1000 {
        return format!("{octets} bytes");
    }
    // Tenths of the unit, in whole numbers.
    let mut scale = 1000u64;
    let mut unit = UNITS[0];
    for next in UNITS.iter().skip(1) {
        if octets < scale.saturating_mul(1000) {
            break;
        }
        scale = scale.saturating_mul(1000);
        unit = next;
    }
    let tenths = octets.saturating_mul(10) / scale;
    format!("{}.{} {unit}", tenths / 10, tenths % 10)
}

/// Why a change was refused, for people.
pub fn refusal(kind: &str, description: &str) -> String {
    match kind {
        "conflict" => "Someone else saved a newer version. Look at it, then try again.".to_owned(),
        "rekeyRequired" => "The shared folder needs a new key before anything is written there; \
                            its owner makes one under Sharing."
            .to_owned(),
        "stillShared" => "Remove everyone from the shared folder first.".to_owned(),
        "stateMismatch" => "The files changed meanwhile. Try again.".to_owned(),
        _ => format!("{description} ({kind})"),
    }
}

#[cfg(test)]
mod tests {
    use openworkplace_types::files::PartSealer;

    use super::*;

    const OWNER: AccountId = AccountId([1; 16]);

    fn listed(value: &Value, ring: Option<AccountId>) -> Sealed {
        let wraps: Vec<Value> = value["wraps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| {
                let mut w = w.clone();
                if let Some(ring) = ring {
                    w["ring"] = json!({"account": ring, "lineage": 0, "epoch": 0});
                }
                w
            })
            .collect();
        serde_json::from_value(json!({
            "account": OWNER,
            "name": value["name"],
            "info": value["version"]["info"],
            "content": value["version"]["content"]
                .as_str()
                .map(|id| json!({"objectId": id, "parts": [100]})),
            "wraps": wraps,
        }))
        .unwrap()
    }

    fn node(id: i64, parent: Option<i64>, folder: bool, sealed: Sealed) -> Node {
        Node {
            id: FileNodeId(id),
            parent_id: parent.map(FileNodeId),
            node_type: if folder { "directory" } else { "file" }.into(),
            modified: "2026-11-27T10:00:00Z".into(),
            trashed: None,
            version: (!folder).then_some(1),
            shared_as: None,
            sealed_to: None,
            my_rights: Rights {
                may_write: true,
                may_share: folder,
                may_destroy: true,
            },
            sealed,
        }
    }

    #[test]
    fn what_is_created_opens_and_can_be_wrapped_again() {
        let (mine, other) = (ExchangeKey::generate(), ExchangeKey::generate());
        let to = SealTo {
            owner: OWNER,
            keys: vec![mine.public()],
        };
        let key = ContentKey::random().unwrap();
        let _: PartSealer = key.part_sealer(OWNER, 3).unwrap();
        let content = Uploaded {
            key,
            size: 3,
            media_type: "text/plain".into(),
            modified: 5,
        };
        let id = FileNodeId(9);
        let made = create(&to, id, None, "a.txt", Some(&content)).unwrap();
        assert_eq!(made["nodeType"], "file");
        assert_eq!(made["wraps"].as_array().unwrap().len(), 3);
        let sealed = listed(&made, None);
        let none = Keyring::default();
        let held = Held {
            own: std::slice::from_ref(&mine),
            rings: &none,
        };
        let entry = open(vec![node(9, None, false, sealed.clone())], held)
            .pop()
            .unwrap();
        assert_eq!(entry.name.as_deref(), Some("a.txt"));
        assert_eq!(entry.info.unwrap().size, 3);
        let stranger = Held {
            own: std::slice::from_ref(&other),
            rings: &none,
        };
        assert_eq!(stranger.name(&node(9, None, false, sealed.clone())), None);
        assert!(rewrap(stranger, [&sealed], &to).is_err());
        let theirs = SealTo {
            owner: OWNER,
            keys: vec![other.public()],
        };
        // Each object once, however often it is listed.
        let again = rewrap(held, [&sealed, &sealed], &theirs).unwrap();
        assert_eq!(again.len(), 3);
        assert!(create(&to, id, None, "a/b", None).is_err());
        assert!(new_version(&to, id, 1, &content).unwrap()["version"]["base"] == 1);
        assert!(rename(&to, id, "..").is_err());
    }

    fn tree() -> Tree {
        let to = SealTo {
            owner: OWNER,
            keys: vec![ExchangeKey::generate().public()],
        };
        let entry = |id: i64, parent: Option<i64>, name: &str, folder: bool| {
            let sealed = listed(
                &create(&to, FileNodeId(id), None, name, None).unwrap(),
                None,
            );
            Entry {
                node: node(id, parent, folder, sealed),
                name: Some(name.to_owned()),
                info: None,
            }
        };
        let mut entries = vec![
            entry(1, None, "b folder", true),
            entry(2, Some(1), "inner", true),
            entry(3, Some(2), "deep.txt", false),
            entry(4, None, "a.txt", false),
            entry(5, None, "Shared", true),
            entry(6, Some(5), "old", true),
        ];
        let ring = AccountId([7; 16]);
        entries[4].node.shared_as = Some(SharedAs {
            account_id: ring,
            active: true,
        });
        entries[4].node.sealed_to = Some(ring);
        entries[5].node.sealed_to = Some(ring);
        entries[5].node.trashed = Some("2026-11-27T10:00:00Z".into());
        Tree::new("3".into(), entries)
    }

    #[test]
    fn the_tree_lists_folders_first_and_keeps_trash_apart() {
        let t = tree();
        let names = |all: Vec<&Entry>| all.iter().map(|e| e.label()).collect::<Vec<_>>();
        assert_eq!(names(t.children(None)), ["b folder", "Shared", "a.txt"]);
        assert!(t.children(Some(FileNodeId(5))).is_empty());
        assert_eq!(names(t.trash()), ["old"]);
        assert_eq!(
            names(t.path(FileNodeId(3))),
            ["b folder", "inner", "deep.txt"]
        );
        assert_eq!(t.subtree(FileNodeId(1)).len(), 3);
        assert!(t.file_named(None, "a.txt").is_some());
        assert!(t.file_named(None, "Shared").is_none());
    }

    #[test]
    fn moves_and_sharing_follow_the_servers_rules() {
        let t = tree();
        let id = FileNodeId;
        // Not into itself, its own folder, the trash, or where it is.
        let to: Vec<Option<FileNodeId>> = t.destinations(id(2), true).iter().map(|d| d.0).collect();
        assert_eq!(to, [None, Some(id(5))]);
        // A shared folder goes into no other.
        assert!(
            t.destinations(id(5), true)
                .iter()
                .all(|d| d.0 != Some(id(6)))
        );
        assert!(t.may_share(id(1)) && t.may_share(id(5)) && !t.may_share(id(4)));
        assert!(!t.may_share(id(6)));
        assert_eq!(
            t.rewrap_for(id(4), Some(id(5))),
            Some(Some(AccountId([7; 16])))
        );
        assert_eq!(t.rewrap_for(id(4), Some(id(1))), None);
        assert_eq!(t.rewrap_for(id(5), Some(id(1))), None);
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(size(0), "0 bytes");
        assert_eq!(size(999), "999 bytes");
        assert_eq!(size(1500), "1.5 KB");
        assert_eq!(size(4_194_304), "4.1 MB");
        assert_eq!(size(2_000_000_000), "2.0 GB");
    }
}
