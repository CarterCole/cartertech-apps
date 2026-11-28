//! The Files screen: browsing, uploading and downloading sealed files, versions, the
//! trash, previews and shared folders. What the answers mean, and every sealed object of
//! a change, is [`crate::files`].

use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use openworkplace_types::files::{ContentKey, FilePart, MAX_FILE, PART_BYTES, shown_name};
use openworkplace_types::shared::mailbox_node;
use openworkplace_types::sharing::{self, Past, identity_fingerprint};
use openworkplace_types::{AccountId, FileNodeId};
use serde_json::{Value, json};
use wasm_bindgen::JsValue;

use super::mailbox::State;
use super::shared::{self, NewMember, Trouble};
use super::{glue, http};
use crate::api::{self, Failure};
use crate::files::{self, Entry, FileAccount, Held, Node, SealTo, Sealed, Tree, Uploaded, Version};
use crate::preview::{self, MAX_PREVIEW, Preview};
use crate::team::{self, MailboxState, OrgStatus};

type Done<T> = Result<T, Trouble>;

/// What the side panel shows of the chosen node.
#[derive(Clone)]
enum Detail {
    Actions,
    /// A file's preview.
    Preview(Arc<Preview>),
    Versions(Arc<Vec<VersionRow>>),
    Share(Arc<ShareModel>),
}

/// A version with what this browser can open of it.
struct VersionRow {
    version: Version,
    size: Option<u64>,
}

/// Someone a shared folder is shared with.
#[derive(Clone)]
struct Member {
    did: String,
    address: Option<String>,
    role: &'static str,
}

/// A folder's sharing, as last read.
struct ShareModel {
    folder: FileNodeId,
    /// None: not shared yet.
    shared: Option<Shared>,
    org: OrgStatus,
}

struct Shared {
    account: AccountId,
    state: MailboxState,
    members: Vec<Member>,
    /// Devices without the current key: whose, which, and their address.
    waiting: Vec<(String, String, Option<String>, bool)>,
}

/// The screen's signals.
#[derive(Clone, Copy)]
pub struct Files {
    /// The screen is shown.
    pub open: RwSignal<bool>,
    accounts: RwSignal<Vec<FileAccount>>,
    account: RwSignal<Option<AccountId>>,
    folder: RwSignal<Option<FileNodeId>>,
    trash: RwSignal<bool>,
    tree: RwSignal<Arc<Tree>>,
    selected: RwSignal<Option<FileNodeId>>,
    detail: RwSignal<Detail>,
    loading: RwSignal<bool>,
    busy: RwSignal<bool>,
    problem: RwSignal<Option<String>>,
    /// One more for every load, so that a slow one does not replace a newer.
    asked: RwSignal<u64>,
}

impl Files {
    pub fn new() -> Files {
        Files {
            open: RwSignal::new(false),
            accounts: RwSignal::new(Vec::new()),
            account: RwSignal::new(None),
            folder: RwSignal::new(None),
            trash: RwSignal::new(false),
            tree: RwSignal::new(Arc::new(Tree::default())),
            selected: RwSignal::new(None),
            detail: RwSignal::new(Detail::Actions),
            loading: RwSignal::new(false),
            busy: RwSignal::new(false),
            problem: RwSignal::new(None),
            asked: RwSignal::new(0),
        }
    }
}

fn here(why: impl Into<String>) -> Trouble {
    Trouble::Here(why.into())
}

fn report(state: State, trouble: Trouble) {
    match trouble {
        Trouble::Server(e)
            if e.status() == Some(401)
                || matches!(e.code(), Some("device_not_active" | "device_not_bound")) =>
        {
            state.ui.failed("Files did not work", &e);
        }
        Trouble::Server(e) => {
            let _ = state.files.problem.try_set(Some(team::explain(&e)));
        }
        Trouble::Here(why) => {
            let _ = state.files.problem.try_set(Some(why));
        }
    }
}

// ------------------------------------------------------------------ the server

/// A file method on an account: its response's arguments.
async fn method(state: State, account: AccountId, name: &str, args: Value) -> Done<Value> {
    let open = state
        .open
        .try_get_value()
        .ok_or_else(|| here("The app is closing."))?;
    let request = files::call(name, args, account);
    let response = http::post(&open.jmap.api_url, Some(&request)).await?;
    Ok(files::answer(&response, name)?)
}

/// One change of `FileNode/set`: the refusal, if it was refused.
async fn set(state: State, account: AccountId, args: Value) -> Done<Result<(), (String, String)>> {
    let answer = method(state, account, "FileNode/set", args).await?;
    for list in ["notCreated", "notUpdated", "notDestroyed"] {
        let refused = answer
            .get(list)
            .and_then(Value::as_object)
            .and_then(|o| o.values().next());
        if let Some(refused) = refused {
            let text = |name: &str| {
                refused
                    .get(name)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            return Ok(Err((text("type"), text("description"))));
        }
    }
    Ok(Ok(()))
}

async fn changed(state: State, account: AccountId, args: Value) -> Done<()> {
    set(state, account, args)
        .await?
        .map_err(|(kind, why)| here(files::refusal(&kind, &why)))
}

fn update(id: FileNodeId, patch: Value) -> Value {
    json!({"update": {id.to_string(): patch}})
}

fn with_held<T>(state: State, f: impl FnOnce(Held<'_>) -> T) -> Done<T> {
    let open = state
        .open
        .try_get_value()
        .ok_or_else(|| here("The app is closing."))?;
    state
        .keyring
        .try_with_value(|rings| {
            f(Held {
                own: &open.keys,
                rings,
            })
        })
        .ok_or_else(|| here("The app is closing."))
}

/// An account's tree, read and opened.
async fn read_tree(state: State, account: AccountId) -> Done<Tree> {
    let answer = method(state, account, "FileNode/get", json!({})).await?;
    let text = answer
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let list = answer.get("list").cloned().unwrap_or_default();
    let nodes: Vec<Node> = api::shape(list, "the files")?;
    let entries = with_held(state, |held| files::open(nodes, held))?;
    Ok(Tree::new(text, entries))
}

async fn read_versions(state: State, account: AccountId, ids: &[FileNodeId]) -> Done<Vec<Version>> {
    let mut out = Vec::new();
    for batch in ids.chunks(files::VERSION_BATCH) {
        let answer = method(state, account, "FileVersion/get", json!({"ids": batch})).await?;
        let list = answer.get("list").cloned().unwrap_or_default();
        out.extend(api::shape::<Vec<Version>>(list, "the versions")?);
    }
    Ok(out)
}

/// Read the accounts and the current one's files again.
async fn load(state: State) -> Done<()> {
    let files = state.files;
    let jmap: api::JmapSession =
        api::shape(http::get("/.well-known/jmap").await?, "the JMAP session")?;
    let accounts = files::accounts(&jmap.check(&glue::origin())?);
    for why in shared::sync_keys(state).await? {
        let _ = files.problem.try_set(Some(why));
    }
    let own = state.account();
    let mut account = files.account.try_get_untracked().flatten().unwrap_or(own);
    if !accounts.iter().any(|a| a.id == account) {
        if account != own {
            let _ = files
                .problem
                .try_set(Some("You no longer have access to that folder.".to_owned()));
        }
        account = own;
    }
    if !accounts.iter().any(|a| a.id == account) {
        return Err(here("This browser's access does not include your files."));
    }
    let tree = read_tree(state, account).await?;
    // Where one was may be gone.
    let root = accounts
        .iter()
        .find(|a| a.id == account)
        .and_then(|a| a.shared.as_ref())
        .map(|s| s.1);
    let folder = files
        .folder
        .try_get_untracked()
        .flatten()
        .filter(|f| tree.get(*f).is_some() && !tree.in_trash(*f))
        .or(root);
    let _ = files.accounts.try_set(accounts);
    let _ = files.account.try_set(Some(account));
    let _ = files.folder.try_set(folder);
    if files
        .selected
        .try_get_untracked()
        .flatten()
        .is_some_and(|s| tree.get(s).is_none())
    {
        let _ = files.selected.try_set(None);
        let _ = files.detail.try_set(Detail::Actions);
    }
    let _ = files.tree.try_set(Arc::new(tree));
    Ok(())
}

fn reload(state: State) {
    let files = state.files;
    let Some(ticket) = files.asked.try_get_untracked().map(|n| n.wrapping_add(1)) else {
        return;
    };
    files.asked.set(ticket);
    files.loading.set(true);
    spawn_local(async move {
        let done = load(state).await;
        if files.asked.try_get_untracked() != Some(ticket) {
            return;
        }
        let _ = files.loading.try_set(false);
        if let Err(e) = done {
            report(state, e);
        }
    });
}

/// Show the screen.
pub fn show(state: State) {
    state.files.open.set(true);
    state.files.problem.set(None);
    glue::focus_later("files-title");
    reload(state);
}

/// Back to the mail.
pub fn hide(state: State) {
    state.files.open.set(false);
}

/// Do one change, then show how things are. One at a time.
fn change<F>(state: State, doing: &'static str, work: F)
where
    F: std::future::Future<Output = Done<String>> + 'static,
{
    let files = state.files;
    if files.busy.get_untracked() {
        return;
    }
    files.busy.set(true);
    files.problem.set(None);
    state.ui.status.set(doing.to_owned());
    spawn_local(async move {
        let done = work.await;
        let news = match done {
            Ok(news) => Some(news),
            Err(e) => {
                report(state, e);
                None
            }
        };
        if let Err(e) = load(state).await {
            report(state, e);
        }
        let _ = files.busy.try_set(false);
        match news {
            Some(news) => state.ui.announce(&news).await,
            None => state.ui.status.set(String::new()),
        }
    });
}

// ------------------------------------------------------------------ where to seal

fn account_now(state: State) -> Done<FileAccount> {
    let id = state.files.account.get_untracked();
    state
        .files
        .accounts
        .with_untracked(|all| all.iter().find(|a| Some(a.id) == id).cloned())
        .ok_or_else(|| here("Open your files first."))
}

/// What to wrap to for something covered by the ring `ring` (none: one's own files) in
/// the account shown.
async fn seal_to(state: State, tree: &Tree, ring: Option<AccountId>) -> Done<SealTo> {
    let account = account_now(state)?;
    let me = state.account();
    // In another's folder, the files are theirs and the ring is the folder's.
    let (owner, ring) = if account.own {
        (me, ring)
    } else {
        let owner = account
            .shared
            .as_ref()
            .and_then(|s| tree.get(s.1))
            .map(|e| e.node.sealed.account)
            .ok_or_else(|| here("The shared folder is not there any more."))?;
        (owner, Some(account.id))
    };
    let keys = match ring {
        Some(container) => vec![shared::ring_key(state, container).await?],
        None => {
            let person = shared::own_keys().await?;
            let did = state
                .open
                .try_get_value()
                .map(|o| o.session.did.clone())
                .unwrap_or_default();
            files::own_recipients(&person, &did, glue::now()).map_err(here)?
        }
    };
    Ok(SealTo { owner, keys })
}

// ------------------------------------------------------------------ changes

async fn new_folder(state: State, name: String) -> Done<String> {
    let files = state.files;
    let account = account_now(state)?;
    let tree = files.tree.get_untracked();
    let parent = files.folder.get_untracked();
    let to = seal_to(state, &tree, tree.ring_of(parent)).await?;
    let id = files::node_id().map_err(here)?;
    let node = files::create(&to, id, parent, &name, None).map_err(here)?;
    changed(state, account.id, json!({"create": {"n": node}})).await?;
    Ok(format!("The folder {name} was made."))
}

/// Seal a file part by part and upload each part as it is made.
async fn upload_content(
    state: State,
    account: AccountId,
    owner: AccountId,
    file: &JsValue,
    name: &str,
) -> Done<Uploaded> {
    // Lengths of files are whole numbers, held exactly.
    let size = glue::file_size(file) as u64;
    if size > MAX_FILE {
        return Err(here(format!(
            "{name} is larger than {}, the most a file may be.",
            files::size(MAX_FILE)
        )));
    }
    let types = |e: openworkplace_types::Error| here(e.to_string());
    let key = ContentKey::random().map_err(types)?;
    let mut sealer = key.part_sealer(owner, size).map_err(types)?;
    let url = format!("/jmap/files/{account}/{}", key.object);
    let mut idx = 0u32;
    let mut at = 0u64;
    while at < size {
        let end = size.min(at + PART_BYTES as u64);
        let plain = glue::read_slice(file, at, end)
            .await
            .map_err(|e| here(format!("{name} could not be read: {e}")))?;
        if plain.len() as u64 != end - at {
            return Err(here(format!("{name} changed while it was read.")));
        }
        for part in sealer.push(&plain).map_err(types)? {
            http::put_part(&format!("{url}/{idx}"), &part).await?;
            idx += 1;
        }
        at = end;
        state
            .ui
            .status
            .set(format!("Uploading {name}: {}%", at * 100 / size));
    }
    for part in sealer.finish().map_err(types)? {
        http::put_part(&format!("{url}/{idx}"), &part).await?;
        idx += 1;
    }
    Ok(Uploaded {
        key,
        size,
        media_type: glue::file_type(file),
        modified: glue::file_modified(file) as i64,
    })
}

/// Upload one file into a folder: a new file, or the next version of `target` or of the
/// file of that name there.
async fn upload_one(
    state: State,
    folder: Option<FileNodeId>,
    target: Option<FileNodeId>,
    file: JsValue,
) -> Done<String> {
    let account = account_now(state)?;
    // As it is now: an earlier upload of the same batch counts.
    let tree = read_tree(state, account.id).await?;
    let name = shown_name(&glue::file_name(&file));
    let existing = match target {
        Some(id) => Some(
            tree.get(id)
                .ok_or_else(|| here("That file is not there any more."))?,
        ),
        None => tree.file_named(folder, &name),
    };
    let ring = match existing {
        Some(e) => e.node.sealed_to,
        None => tree.ring_of(folder),
    };
    let to = seal_to(state, &tree, ring).await?;
    let uploaded = upload_content(state, account.id, to.owner, &file, &name).await?;
    let mut to = to;
    for again in [false, true] {
        let args = match existing {
            Some(e) => {
                let base = e.node.version.ok_or_else(|| here("That is a folder."))?;
                let patch = files::new_version(&to, e.node.id, base, &uploaded).map_err(here)?;
                update(e.node.id, patch)
            }
            None => {
                let id = files::node_id().map_err(here)?;
                let node = files::create(&to, id, folder, &name, Some(&uploaded)).map_err(here)?;
                json!({"create": {"n": node}})
            }
        };
        match set(state, account.id, args).await? {
            Ok(()) => break,
            // The keys changed during a long upload: wrap to the new ones.
            Err((kind, _)) if kind == "recipientsChanged" && !again => {
                to = seal_to(state, &tree, ring).await?;
            }
            Err((kind, why)) => return Err(here(files::refusal(&kind, &why))),
        }
    }
    Ok(match existing {
        Some(e) => format!("A new version of {} was saved.", e.label()),
        None => format!("{name} was uploaded."),
    })
}

fn upload(state: State, chosen: js_sys::Array, target: Option<FileNodeId>) {
    if chosen.length() == 0 {
        return;
    }
    if state.files.busy.get_untracked() {
        state.files.problem.set(Some(
            "Wait for the current change to finish, then add the files.".to_owned(),
        ));
        return;
    }
    let folder = state.files.folder.get_untracked();
    change(state, "Sealing and uploading…", async move {
        let mut news = Vec::new();
        for file in chosen.iter() {
            news.push(upload_one(state, folder, target, file).await?);
        }
        Ok(if news.len() == 1 {
            news.pop().unwrap_or_default()
        } else {
            format!("{} files were uploaded.", news.len())
        })
    });
}

/// Download and open a file's content, part by part, handing each verified piece on.
/// Nothing is complete until this returns.
async fn content(state: State, sealed: &Sealed, mut take: impl FnMut(Vec<u8>)) -> Done<()> {
    let account = account_now(state)?;
    let listed = sealed
        .content
        .as_ref()
        .ok_or_else(|| here("There is no content."))?;
    let key = with_held(state, |held| {
        held.key(sealed, FilePart::Data, listed.object_id)
    })?
    .ok_or_else(|| here("This browser has no key to this file."))?;
    let mut opener = key.part_opener(sealed.account);
    let broken = |e: openworkplace_types::Error| here(format!("The file does not verify: {e}"));
    for idx in 0..listed.parts.len() {
        let url = format!("/jmap/files/{}/{}/{idx}", account.id, listed.object_id);
        let part = http::download(&url).await?;
        take(opener.push(&part).map_err(broken)?);
    }
    take(opener.finish().map_err(broken)?);
    Ok(())
}

fn download(state: State, sealed: Sealed, name: String) {
    change(state, "Downloading and opening…", async move {
        let pieces = glue::new_pieces();
        content(state, &sealed, |piece| glue::add_piece(&pieces, &piece)).await?;
        glue::save_file(&pieces, &name);
        Ok(format!("{name} was downloaded."))
    });
}

fn show_preview(state: State, entry: Entry) {
    change(state, "Opening the preview…", async move {
        let info = entry
            .info
            .as_ref()
            .ok_or_else(|| here("This browser has no key to this file."))?;
        if info.size > MAX_PREVIEW {
            return Err(here(
                "This file is too large to preview. Download it instead.",
            ));
        }
        let mut data = Vec::new();
        content(state, &entry.node.sealed, |piece| data.extend(piece)).await?;
        let shown = preview::document(data, &info.media_type).map_err(here)?;
        if state.files.selected.get_untracked() == Some(entry.node.id) {
            state.files.detail.set(Detail::Preview(Arc::new(shown)));
        }
        Ok("The preview is shown.".to_owned())
    });
}

async fn rename(state: State, id: FileNodeId, name: String) -> Done<String> {
    let account = account_now(state)?;
    let tree = state.files.tree.get_untracked();
    let entry = tree
        .get(id)
        .ok_or_else(|| here("It is not there any more."))?;
    let to = seal_to(state, &tree, entry.node.sealed_to).await?;
    let patch = files::rename(&to, id, &name).map_err(here)?;
    changed(state, account.id, update(id, patch)).await?;
    Ok(format!("Renamed to {name}."))
}

/// Everything sealed under a node: names, and every version of every file.
async fn sealed_under(state: State, tree: &Tree, id: FileNodeId) -> Done<Vec<Sealed>> {
    let account = account_now(state)?;
    let entries = tree.subtree(id);
    let ids: Vec<FileNodeId> = entries
        .iter()
        .filter(|e| !e.node.folder())
        .map(|e| e.node.id)
        .collect();
    let mut out: Vec<Sealed> = entries.iter().map(|e| e.node.sealed.clone()).collect();
    out.extend(
        read_versions(state, account.id, &ids)
            .await?
            .into_iter()
            .map(|v| v.sealed),
    );
    Ok(out)
}

async fn move_to(state: State, id: FileNodeId, parent: Option<FileNodeId>) -> Done<String> {
    let account = account_now(state)?;
    let tree = read_tree(state, account.id).await?;
    let mut patch = json!({"parentId": parent});
    // Into or out of a shared folder, its keys are wrapped for the other side.
    if let Some(ring) = tree.rewrap_for(id, parent) {
        if !account.own {
            return Err(here(
                "Only the owner moves things in or out of a shared folder.",
            ));
        }
        let to = seal_to(state, &tree, ring).await?;
        let sealed = sealed_under(state, &tree, id).await?;
        let wraps = with_held(state, |held| files::rewrap(held, &sealed, &to))?.map_err(here)?;
        if let Some(patch) = patch.as_object_mut() {
            patch.insert("wraps".into(), files::wraps_json(&wraps).into());
        }
    }
    changed(state, account.id, update(id, patch)).await?;
    state.files.selected.set(None);
    Ok("Moved.".to_owned())
}

async fn trash(state: State, id: FileNodeId, trashed: bool) -> Done<String> {
    let account = account_now(state)?;
    changed(state, account.id, update(id, json!({"trashed": trashed}))).await?;
    state.files.selected.set(None);
    Ok(if trashed {
        "Moved to the trash."
    } else {
        "Restored."
    }
    .to_owned())
}

async fn destroy(state: State, id: FileNodeId) -> Done<String> {
    let account = account_now(state)?;
    changed(state, account.id, json!({"destroy": [id]})).await?;
    state.files.selected.set(None);
    Ok("Removed for good.".to_owned())
}

async fn versions(state: State, id: FileNodeId) -> Done<Vec<VersionRow>> {
    let account = account_now(state)?;
    let mut found = read_versions(state, account.id, &[id]).await?;
    found.reverse();
    with_held(state, |held| {
        found
            .into_iter()
            .map(|version| VersionRow {
                size: held.info(id, &version.sealed).map(|i| i.size),
                version,
            })
            .collect()
    })
}

fn show_versions(state: State, id: FileNodeId) {
    spawn_local(async move {
        match versions(state, id).await {
            Ok(found) => {
                if state.files.selected.try_get_untracked() == Some(Some(id)) {
                    let _ = state
                        .files
                        .detail
                        .try_set(Detail::Versions(Arc::new(found)));
                }
            }
            Err(e) => report(state, e),
        }
    });
}

async fn restore(state: State, id: FileNodeId, version: u32) -> Done<String> {
    let account = account_now(state)?;
    let tree = state.files.tree.get_untracked();
    let base = tree
        .get(id)
        .and_then(|e| e.node.version)
        .ok_or_else(|| here("It is not there any more."))?;
    let patch = json!({"restore": {"version": version, "base": base}});
    changed(state, account.id, update(id, patch)).await?;
    state.files.detail.set(Detail::Actions);
    Ok(format!("Version {version} is the file again."))
}

// ------------------------------------------------------------------ sharing

async fn post(url: &str, body: &Value) -> Done<Value> {
    Ok(http::post(url, Some(body)).await?)
}

async fn share_model(state: State, folder: FileNodeId) -> Done<ShareModel> {
    let org: OrgStatus = api::shape(http::get("/api/org").await?, "the organisation")?;
    let tree = read_tree(state, state.account()).await?;
    let share = tree
        .get(folder)
        .and_then(|e| e.node.shared_as)
        .filter(|s| s.active);
    let Some(share) = share else {
        return Ok(ShareModel {
            folder,
            shared: None,
            org,
        });
    };
    let account = share.account_id;
    shared::sync_keys(state).await?;
    let now = shared::mailbox_state(account).await?;
    let replica = shared::followed(state, &now.org).await?;
    let mut members = Vec::new();
    for grant in sharing::grants_on(&replica, &mailbox_node(account), glue::now()) {
        members.push(Member {
            address: shared::by_did(&grant.did)
                .await
                .ok()
                .and_then(|p| p.address),
            role: team::role_name(&grant),
            did: grant.did,
        });
    }
    let listed = shared::pending().await?;
    let waiting = listed
        .pending
        .iter()
        .filter(|p| p.account_id == account && !p.rekey_due)
        .map(|p| {
            let address = members
                .iter()
                .find(|m| m.did == p.did)
                .and_then(|m| m.address.clone());
            (p.did.clone(), p.device.clone(), address, p.own)
        })
        .collect();
    Ok(ShareModel {
        folder,
        shared: Some(Shared {
            account,
            state: now,
            members,
            waiting,
        }),
        org,
    })
}

async fn refresh_share(state: State, folder: FileNodeId) -> Done<()> {
    let model = share_model(state, folder).await?;
    if state.files.selected.try_get_untracked() == Some(Some(folder)) {
        let _ = state.files.detail.try_set(Detail::Share(Arc::new(model)));
    }
    Ok(())
}

fn show_share(state: State, folder: FileNodeId) {
    state.files.problem.set(None);
    spawn_local(async move {
        if let Err(e) = refresh_share(state, folder).await {
            report(state, e);
        }
    });
}

/// Make a folder shared: its container and first key, then everything in it wrapped to
/// that key.
async fn share_folder(state: State, folder: FileNodeId) -> Done<String> {
    let made = post("/api/files/share", &json!({"nodeId": folder})).await?;
    let text = |name: &str| made.get(name).and_then(Value::as_str);
    let odd = || Failure::Answer("a new shared folder");
    let account: AccountId = text("accountId")
        .and_then(|a| a.parse().ok())
        .ok_or_else(odd)?;
    let org = text("org").ok_or_else(odd)?;
    let parent = made
        .get("parent")
        .cloned()
        .and_then(|p| serde_json::from_value(p).ok())
        .ok_or_else(odd)?;
    if shared::mailbox_state(account)
        .await
        .map_or(true, |s| s.ring.is_none())
    {
        shared::publish_folder_ring(state, account, org, parent).await?;
    }
    let me = state.account();
    let mut last = None;
    // The files may change while their keys are wrapped.
    for _ in 0..3 {
        let tree = read_tree(state, me).await?;
        let to = SealTo {
            owner: me,
            keys: vec![shared::ring_key(state, account).await?],
        };
        let sealed = sealed_under(state, &tree, folder).await?;
        let wraps = with_held(state, |held| files::rewrap(held, &sealed, &to))?.map_err(here)?;
        let body = json!({"ifInState": tree.state, "wraps": files::wraps_json(&wraps)});
        match http::post(&format!("/api/files/shared/{account}/wraps"), Some(&body)).await {
            Ok(_) => return Ok("The folder is shared. Add people to it.".to_owned()),
            Err(e) if e.code() == Some("state_changed") => last = Some(e),
            Err(e) => return Err(e.into()),
        }
    }
    Err(last.map_or_else(|| here("The folder was not shared."), Into::into))
}

/// A change to sharing, after which the panel is read again.
fn share_change<F>(state: State, folder: FileNodeId, doing: &'static str, work: F)
where
    F: std::future::Future<Output = Done<String>> + 'static,
{
    change(state, doing, async move {
        let done = work.await;
        refresh_share(state, folder).await?;
        done
    });
}

// ------------------------------------------------------------------ views

fn choose_account(state: State, account: AccountId) {
    let files = state.files;
    files.account.set(Some(account));
    files.folder.set(None);
    files.trash.set(false);
    files.selected.set(None);
    files.detail.set(Detail::Actions);
    files.problem.set(None);
    files.tree.set(Arc::new(Tree::default()));
    reload(state);
}

fn open_folder(state: State, folder: Option<FileNodeId>) {
    state.files.folder.set(folder);
    state.files.trash.set(false);
    state.files.selected.set(None);
    state.files.detail.set(Detail::Actions);
}

fn side(state: State) -> impl IntoView {
    let files = state.files;
    let accounts = move || {
        files
            .accounts
            .get()
            .into_iter()
            .map(|a| {
                let id = a.id;
                let current = move || {
                    (files.account.get() == Some(id) && !files.trash.get()).then_some("true")
                };
                let (name, class) = if a.own {
                    ("My files".to_owned(), "file-account own")
                } else {
                    // Its folder's name is sealed; its owner is not.
                    (format!("Shared by {}", a.owner), "file-account theirs")
                };
                view! {
                    <li>
                        <button
                            type="button"
                            class=class
                            aria-current=current
                            on:click=move |_| choose_account(state, id)
                        >
                            <span class="name">{name}</span>
                        </button>
                    </li>
                }
            })
            .collect_view()
    };
    view! {
        <nav class="mailboxes side" aria-label="Files">
            <ul>
                {accounts}
                <li>
                    <button
                        id="files-trash"
                        type="button"
                        aria-current=move || files.trash.get().then_some("true")
                        on:click=move |_| {
                            files.trash.set(true);
                            files.selected.set(None);
                            files.detail.set(Detail::Actions);
                        }
                    >
                        <span class="name">"Trash"</span>
                        <span class="count">{move || files.tree.with(|t| t.trash().len())}</span>
                    </button>
                </li>
            </ul>
        </nav>
    }
}

fn writable_here(state: State) -> bool {
    let files = state.files;
    let account = files.account.get();
    let writable = files
        .accounts
        .with(|all| all.iter().any(|a| Some(a.id) == account && a.writable));
    writable && !files.trash.get()
}

fn toolbar(state: State) -> impl IntoView {
    let files = state.files;
    let name = RwSignal::new(String::new());
    let crumbs = move || {
        let tree = files.tree.get();
        if files.trash.get() {
            return view! { <span>"Trash"</span> }.into_any();
        }
        let own = files.accounts.with(|all| {
            all.iter()
                .any(|a| Some(a.id) == files.account.get() && a.own)
        });
        let top = own.then(|| {
            view! {
                <button type="button" class="crumb" on:click=move |_| open_folder(state, None)>
                    "My files"
                </button>
            }
        });
        let path = files.folder.get().map(|f| {
            tree.path(f)
                .into_iter()
                .map(|e| {
                    let id = e.node.id;
                    view! {
                        <button
                            type="button"
                            class="crumb"
                            dir="auto"
                            on:click=move |_| open_folder(state, Some(id))
                        >
                            {e.label()}
                        </button>
                    }
                })
                .collect_view()
        });
        view! { {top} {path} }.into_any()
    };
    view! {
        <div class="files-bar">
            <h2 id="files-title" tabindex="-1">"Files"</h2>
            <nav class="crumbs" aria-label="Folder">{crumbs}</nav>
            <fieldset
                class="plain actions"
                class:hidden=move || !writable_here(state)
                disabled=move || files.busy.get()
            >
                <form
                    class="actions"
                    on:submit=move |e| {
                        e.prevent_default();
                        let asked = name.get_untracked();
                        if !asked.is_empty() {
                            name.set(String::new());
                            change(state, "Making the folder…", new_folder(state, asked));
                        }
                    }
                >
                    <input
                        id="new-folder-name"
                        type="text"
                        aria-label="Name of a new folder"
                        placeholder="New folder"
                        autocomplete="off"
                        prop:value=move || name.get()
                        on:input=move |e| name.set(event_target_value(&e))
                    />
                    <button id="new-folder" type="submit">"Make folder"</button>
                </form>
                <label class="button upload">
                    "Upload files"
                    <input
                        id="upload"
                        type="file"
                        multiple
                        on:change=move |_| upload(state, glue::input_files("upload"), None)
                    />
                </label>
            </fieldset>
            <button id="files-refresh" type="button" on:click=move |_| reload(state)>
                "Refresh"
            </button>
        </div>
    }
}

fn row(state: State, entry: &Entry) -> impl IntoView + use<> {
    let files = state.files;
    let id = entry.node.id;
    let folder = entry.node.folder();
    let label = entry.label();
    let about = if folder {
        "Folder".to_owned()
    } else {
        entry.info.as_ref().map_or_else(
            || "Cannot be read on this device".to_owned(),
            |i| files::size(i.size),
        )
    };
    let when = glue::local_time(&entry.node.modified);
    let shared = entry.node.shared_as.is_some_and(|s| s.active);
    let current = move || (files.selected.get() == Some(id)).then_some("true");
    let in_trash = entry.node.trashed.is_some();
    view! {
        <li class="file-row" data-name=label.clone()>
            <button
                type="button"
                class="row"
                aria-current=current
                on:click=move |_| {
                    if folder && !in_trash {
                        open_folder(state, Some(id));
                    } else {
                        files.selected.set(Some(id));
                        files.detail.set(Detail::Actions);
                    }
                }
            >
                <span class="from" dir="auto">
                    {if folder { "📁 " } else { "📄 " }}
                    {label.clone()}
                </span>
                <span class="when">{when}</span>
                <span class="preview">{about}</span>
                {shared.then(|| view! { <span class="label shared">"Shared"</span> })}
            </button>
            {(folder && !in_trash).then(|| view! {
                <button
                    type="button"
                    class="more"
                    aria-label=format!("Details of {label}")
                    on:click=move |_| {
                        files.selected.set(Some(id));
                        files.detail.set(Detail::Actions);
                    }
                >
                    "Details"
                </button>
            })}
        </li>
    }
}

fn list(state: State) -> impl IntoView {
    let files = state.files;
    let over = RwSignal::new(false);
    let rows = move || {
        let tree = files.tree.get();
        let shown = if files.trash.get() {
            tree.trash()
        } else {
            let folder = files.folder.get();
            // Another's folder is shown from itself down.
            tree.children(folder)
        };
        if shown.is_empty() {
            let why = if files.loading.get() {
                "Loading…"
            } else if files.trash.get() {
                "The trash is empty."
            } else {
                "This folder is empty."
            };
            view! { <p class="empty">{why}</p> }.into_any()
        } else {
            let rows = shown.into_iter().map(|e| row(state, e)).collect_view();
            view! { <ul>{rows}</ul> }.into_any()
        }
    };
    view! {
        <section
            id="drop-zone"
            class="list"
            class:over=move || over.get()
            aria-label="Folder contents"
            aria-busy=move || files.loading.get().to_string()
            on:dragover=move |e| {
                e.prevent_default();
                over.set(writable_here(state));
            }
            on:dragleave=move |_| over.set(false)
            on:drop=move |e| {
                e.prevent_default();
                over.set(false);
                if writable_here(state) {
                    upload(state, glue::dropped_files(e.as_ref()), None);
                }
            }
        >
            {rows}
            <p class="small drop-hint" class:hidden=move || !writable_here(state)>
                "Drop files here to upload them. A file of the same name becomes its next version."
            </p>
        </section>
    }
}

/// A button that asks to be pressed twice.
fn confirmed(
    class: &'static str,
    label: &'static str,
    sure: &'static str,
    act: impl Fn() + Copy + Send + 'static,
) -> impl IntoView {
    let asked = RwSignal::new(false);
    view! {
        <button
            type="button"
            class=class
            class:confirm=move || asked.get()
            on:click=move |_| {
                if asked.get_untracked() {
                    act();
                } else {
                    asked.set(true);
                }
            }
        >
            {move || if asked.get() { sure } else { label }}
        </button>
    }
}

fn actions(state: State, tree: &Tree, entry: Entry) -> AnyView {
    let files = state.files;
    let node = entry.node.clone();
    let id = node.id;
    let rights = node.my_rights;
    let account = files.account.get_untracked();
    let current = files
        .accounts
        .with_untracked(|all| all.iter().find(|a| Some(a.id) == account).cloned());
    let own = current.as_ref().is_some_and(|a| a.own);
    let root = current.and_then(|a| a.shared).map(|s| s.1) == Some(id);

    if tree.in_trash(id) {
        return view! {
            <div class="actions">
                <button
                    type="button"
                    class="restore"
                    class:hidden=node.trashed.is_none()
                    on:click=move |_| change(state, "Restoring…", trash(state, id, false))
                >
                    "Restore"
                </button>
                {rights.may_destroy.then(|| confirmed(
                    "destroy",
                    "Delete for good",
                    "Delete for good: this cannot be undone",
                    move || change(state, "Removing…", destroy(state, id)),
                ))}
            </div>
        }
        .into_any();
    }

    let file = (!node.folder()).then(|| {
        let (sealed, name) = (node.sealed.clone(), entry.label());
        let shown = entry.clone();
        view! {
            <div class="actions">
                <button
                    id="file-preview"
                    type="button"
                    class="primary"
                    on:click=move |_| show_preview(state, shown.clone())
                >
                    "Preview"
                </button>
                <button
                    id="file-download"
                    type="button"
                    on:click=move |_| download(state, sealed.clone(), name.clone())
                >
                    "Download"
                </button>
                <button id="file-versions" type="button" on:click=move |_| show_versions(state, id)>
                    "Versions"
                </button>
                {rights.may_write.then(|| view! {
                    <label class="button upload">
                        "Upload a new version"
                        <input
                            id="upload-version"
                            type="file"
                            on:change=move |_| {
                                upload(state, glue::input_files("upload-version"), Some(id));
                            }
                        />
                    </label>
                })}
            </div>
        }
    });
    let sharing = (own && tree.may_share(id)).then(|| {
        view! {
            <button id="file-share" type="button" on:click=move |_| show_share(state, id)>
                "Sharing"
            </button>
        }
    });
    // The shared folder itself is its owner's to change.
    let changes = (rights.may_write && !root).then(|| {
        let name = RwSignal::new(entry.name.clone().unwrap_or_default());
        let destinations = tree.destinations(id, own);
        let chosen = RwSignal::new(0usize);
        let options = destinations
            .iter()
            .enumerate()
            .map(|(i, (_, path))| view! { <option value=i.to_string()>{path.clone()}</option> })
            .collect_view();
        let none = destinations.is_empty();
        let destinations = StoredValue::new(destinations);
        view! {
            <form
                class="actions"
                on:submit=move |e| {
                    e.prevent_default();
                    change(state, "Renaming…", rename(state, id, name.get_untracked()));
                }
            >
                <input
                    id="file-name"
                    type="text"
                    aria-label="Name"
                    autocomplete="off"
                    prop:value=move || name.get()
                    on:input=move |e| name.set(event_target_value(&e))
                />
                <button id="file-rename" type="submit">"Rename"</button>
            </form>
            <div class="actions" class:hidden=none>
                <select
                    id="file-move-to"
                    aria-label="Move to"
                    on:change=move |e| chosen.set(event_target_value(&e).parse().unwrap_or(0))
                >
                    {options}
                </select>
                <button
                    id="file-move"
                    type="button"
                    on:click=move |_| {
                        let to = destinations
                            .with_value(|d| d.get(chosen.get_untracked()).map(|d| d.0));
                        if let Some(to) = to {
                            change(state, "Moving…", move_to(state, id, to));
                        }
                    }
                >
                    "Move"
                </button>
            </div>
            <button
                id="file-trash"
                type="button"
                on:click=move |_| change(state, "Moving to the trash…", trash(state, id, true))
            >
                "Move to the trash"
            </button>
        }
    });
    view! { {file} {sharing} {changes} }.into_any()
}

fn versions_view(state: State, id: FileNodeId, rows: &[VersionRow]) -> AnyView {
    let may_write = state
        .files
        .tree
        .with_untracked(|t| t.get(id).is_some_and(|e| e.node.my_rights.may_write));
    let name = state
        .files
        .tree
        .with_untracked(|t| t.get(id).map(Entry::label))
        .unwrap_or_default();
    let rows = rows
        .iter()
        .map(|row| {
            let v = &row.version;
            let no = v.version;
            let sealed = v.sealed.clone();
            let name = name.clone();
            let size = row
                .size
                .map_or_else(|| "cannot be read on this device".to_owned(), files::size);
            let from = v
                .restored_from
                .map(|f| format!(" (restored from version {f})"));
            view! {
                <li class="version" data-version=no.to_string()>
                    <span>
                        <strong>"Version " {no}</strong> {from} " · " {size} " · "
                        {glue::local_time(&v.created)}
                        {v.current.then_some(" · current")}
                    </span>
                    <div class="actions">
                        <button
                            type="button"
                            class="version-download"
                            on:click=move |_| download(state, sealed.clone(), name.clone())
                        >
                            "Download"
                        </button>
                        {(may_write && !v.current).then(|| view! {
                            <button
                                type="button"
                                class="version-restore"
                                on:click=move |_| {
                                    change(state, "Restoring…", restore(state, id, no));
                                }
                            >
                                "Restore"
                            </button>
                        })}
                    </div>
                </li>
            }
        })
        .collect_view();
    view! { <h4>"Versions"</h4> <ul class="members" id="versions">{rows}</ul> }.into_any()
}

/// Making the organisation, which sharing needs, with its warning accepted.
fn org_setup(state: State, folder: FileNodeId, org: &OrgStatus) -> AnyView {
    if !org.may_create {
        return view! {
            <p class="notice">
                "Sharing needs your organisation, which an administrator sets up."
            </p>
        }
        .into_any();
    }
    let choice = RwSignal::new(None::<(String, String)>);
    let accepted = RwSignal::new(false);
    let choices = org
        .choices
        .iter()
        .map(|c| {
            let (value, warning) = (c.value.clone(), c.warning.clone());
            let label = warning.clone();
            view! {
                <label class="choice">
                    <input
                        type="radio"
                        name="org-choice"
                        class="org-choice"
                        value=value.clone()
                        on:change=move |_| {
                            choice.set(Some((value.clone(), warning.clone())));
                            accepted.set(false);
                        }
                    />
                    <span>{label}</span>
                </label>
            }
        })
        .collect_view();
    view! {
        <p>"Sharing is recorded in your organisation's log. Set it up first."</p>
        <p class="notice">{org.custody_notice.clone()}</p>
        {choices}
        <label class="choice">
            <input
                type="checkbox"
                id="org-accept"
                prop:checked=move || accepted.get()
                on:change=move |e| accepted.set(event_target_checked(&e))
            />
            <span>"I have read the warning of my choice."</span>
        </label>
        <button
            id="org-create"
            type="button"
            class="primary"
            disabled=move || !accepted.get() || choice.with(Option::is_none)
            on:click=move |_| {
                let Some((value, _)) = choice.get_untracked() else {
                    return;
                };
                share_change(state, folder, "Setting up the organisation…", async move {
                    shared::create_org(&value).await?;
                    Ok("The organisation was set up.".to_owned())
                });
            }
        >
            "Set up the organisation"
        </button>
    }
    .into_any()
}

fn add_person(state: State, folder: FileNodeId, account: AccountId) -> impl IntoView {
    let address = RwSignal::new(String::new());
    let found = RwSignal::new(None::<(String, String)>);
    let sure = RwSignal::new(false);
    let role = RwSignal::new("viewer".to_owned());
    let look_up = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let asked = address.get_untracked().trim().to_owned();
        sure.set(false);
        found.set(None);
        if asked.is_empty() {
            return;
        }
        state.files.problem.set(None);
        spawn_local(async move {
            let person = shared::by_address(&asked).await.and_then(|p| {
                sharing::verified_identity(&p.did, &p.key_log)?;
                Ok(p)
            });
            match person {
                Ok(p) => {
                    let _ = found.try_set(Some((asked, p.did)));
                }
                Err(e) => report(state, e),
            }
        });
    };
    let person = move || {
        found.get().map(|(address, did)| {
            view! {
                <div class="found">
                    <p>
                        "The server says " <strong>{address}</strong> " is this identity. Compare \
                         the fingerprint with them, in person or by phone: they see it under \
                         Shared mailboxes."
                    </p>
                    <p>"Identity fingerprint " <code class="fingerprint">
                        {identity_fingerprint(&did)}
                    </code></p>
                    <label class="choice">
                        <input
                            type="checkbox"
                            class="confirm-fingerprint"
                            prop:checked=move || sure.get()
                            on:change=move |e| sure.set(event_target_checked(&e))
                        />
                        <span>"The fingerprint matches theirs."</span>
                    </label>
                </div>
            }
        })
    };
    view! {
        <form class="add-member" on:submit=look_up>
            <h4>"Add someone"</h4>
            <div class="actions">
                <input
                    id="share-address"
                    type="text"
                    inputmode="email"
                    aria-label="Their address"
                    placeholder="Their address"
                    autocomplete="off"
                    autocapitalize="none"
                    spellcheck="false"
                    prop:value=move || address.get()
                    on:input=move |e| {
                        address.set(event_target_value(&e));
                        found.set(None);
                        sure.set(false);
                    }
                />
                <button id="share-lookup" type="submit">"Look up"</button>
            </div>
            {person}
            <label>
                "They may"
                <select id="share-role" on:change=move |e| role.set(event_target_value(&e))>
                    <option value="viewer">"View and download"</option>
                    <option value="editor">"Also add and change"</option>
                </select>
            </label>
            <p class="small">"They see everything in the folder, earlier versions included."</p>
            <button
                id="share-add"
                type="button"
                class="primary"
                disabled=move || !sure.get() || found.with(Option::is_none)
                on:click=move |_| {
                    let Some((address, did)) = found.get_untracked() else {
                        return;
                    };
                    let new = NewMember {
                        did,
                        address: address.clone(),
                        role: role.get_untracked(),
                        past: Past::Everything,
                        send: Vec::new(),
                    };
                    share_change(state, folder, "Sharing…", async move {
                        shared::add_member(state, account, new).await?;
                        Ok(format!("{address} was added."))
                    });
                }
            >
                "Share with them"
            </button>
        </form>
    }
}

fn share_view(state: State, model: &ShareModel) -> AnyView {
    let folder = model.folder;
    let Some(shared_as) = &model.shared else {
        if model.org.org.is_none() {
            return view! { <h4>"Sharing"</h4> {org_setup(state, folder, &model.org)} }.into_any();
        }
        return view! {
            <h4>"Sharing"</h4>
            <p>"Only you can read this folder."</p>
            <button
                id="share-folder"
                type="button"
                class="primary"
                on:click=move |_| {
                    share_change(state, folder, "Sharing the folder…", share_folder(state, folder));
                }
            >
                "Share this folder"
            </button>
        }
        .into_any();
    };
    let account = shared_as.account;
    let due = shared_as.state.ring.as_ref().is_some_and(|r| r.rekey_due);
    let reason = shared_as.state.ring.as_ref().and_then(|r| r.reason.clone());
    let members = shared_as
        .members
        .iter()
        .map(|m| {
            let did = m.did.clone();
            let name = m.address.clone().unwrap_or_else(|| m.did.clone());
            let who = name.clone();
            let remove = StoredValue::new((did, who));
            view! {
                <li class="share-member" data-address=name.clone()>
                    <span><strong>{name.clone()}</strong> " · " {m.role}</span>
                    {confirmed(
                        "share-remove",
                        "Remove",
                        "Remove them and replace the key",
                        move || {
                            let (did, who) = remove.get_value();
                            share_change(state, folder, "Removing…", async move {
                                let left =
                                    shared::folder_rekey(state, account, Some(&did)).await?;
                                Ok(if left.is_empty() {
                                    format!("{who} was removed.")
                                } else {
                                    format!(
                                        "{who} was removed. {} people wait for the new key.",
                                        left.len()
                                    )
                                })
                            });
                        },
                    )}
                </li>
            }
        })
        .collect_view();
    let nobody = shared_as.members.is_empty();
    let waiting = shared_as
        .waiting
        .iter()
        .map(|(did, device, address, own)| {
            let who = if *own {
                "Another browser of yours".to_owned()
            } else {
                address.clone().unwrap_or_else(|| did.clone())
            };
            let to = StoredValue::new((did.clone(), device.clone()));
            view! {
                <li class="share-waiting">
                    <span>{who} " waits for the folder's keys."</span>
                    <button
                        type="button"
                        class="share-send-keys"
                        on:click=move |_| {
                            let (did, device) = to.get_value();
                            share_change(state, folder, "Sending the keys…", async move {
                                shared::send_keys(
                                        state,
                                        account,
                                        &did,
                                        &device,
                                        Past::Everything,
                                    )
                                    .await?;
                                Ok("The keys were sent.".to_owned())
                            });
                        }
                    >
                        "Send keys"
                    </button>
                </li>
            }
        })
        .collect_view();
    view! {
        <h4>"Sharing"</h4>
        {due.then(|| view! {
            <div class="notice">
                <p>{team::due_text(reason.as_deref())}</p>
                <button
                    id="share-rekey"
                    type="button"
                    on:click=move |_| {
                        share_change(state, folder, "Replacing the key…", async move {
                            shared::folder_rekey(state, account, None).await?;
                            Ok("The key was replaced.".to_owned())
                        });
                    }
                >
                    "Replace the key"
                </button>
            </div>
        })}
        {nobody.then(|| view! { <p>"Nobody else has access yet."</p> })}
        <ul class="members">{members}{waiting}</ul>
        {add_person(state, folder, account)}
    }
    .into_any()
}

fn detail(state: State) -> impl IntoView {
    let files = state.files;
    move || {
        let tree = files.tree.get();
        let Some(entry) = files.selected.get().and_then(|id| tree.get(id)).cloned() else {
            return view! { <p class="empty">"Choose a file, or a folder's details."</p> }
                .into_any();
        };
        let id = entry.node.id;
        let label = entry.label();
        let about = entry.info.as_ref().map(|i| {
            format!(
                "{} · version {}",
                files::size(i.size),
                entry.node.version.unwrap_or(1)
            )
        });
        let shown = match files.detail.get() {
            Detail::Actions => actions(state, &tree, entry),
            // The preview itself is below, apart: see `preview_pane`.
            Detail::Preview(_) => actions(state, &tree, entry),
            Detail::Versions(rows) => view! {
                {actions(state, &tree, entry)}
                {versions_view(state, id, &rows)}
            }
            .into_any(),
            Detail::Share(model) => share_view(state, &model),
        };
        view! {
            <h3 id="file-title" dir="auto">{label}</h3>
            {about.map(|a| view! { <p class="small">{a}</p> })}
            <fieldset class="plain sharing" disabled=move || files.busy.get()>{shown}</fieldset>
        }
        .into_any()
    }
}

/// The preview of the chosen file. It is made again only for another preview, so a PDF
/// keeps its page while the files are read again.
fn preview_pane(state: State) -> impl IntoView {
    let files = state.files;
    let shown = Memo::new_owning(move |old: Option<Option<Arc<Preview>>>| {
        let new = match files.detail.get() {
            Detail::Preview(shown) => Some(shown),
            _ => None,
        };
        let changed = match (old.flatten(), &new) {
            (Some(old), Some(new)) => !Arc::ptr_eq(&old, new),
            (old, new) => old.is_some() || new.is_some(),
        };
        (new, changed)
    });
    move || {
        shown.get().map(|shown| match &*shown {
            Preview::Page(page) => view! {
                <iframe
                    id="file-preview-frame"
                    title="Preview"
                    sandbox=""
                    referrerpolicy="no-referrer"
                    srcdoc=page.clone()
                ></iframe>
            }
            .into_any(),
            Preview::Pdf(data) => {
                glue::show_pdf("pdf-preview", data);
                view! { <div id="pdf-preview" class="pdf-preview"></div> }.into_any()
            }
        })
    }
}

pub fn view(state: State) -> impl IntoView {
    let files = state.files;
    view! {
        <div class="files" id="files">
            {side(state)}
            <div class="files-main">
                {toolbar(state)}
                <p
                    id="files-problem"
                    class="notice"
                    role="alert"
                    class:hidden=move || files.problem.get().is_none()
                >
                    {move || files.problem.get()}
                </p>
                {list(state)}
            </div>
            <main class="reader file-detail">{detail(state)}{preview_pane(state)}</main>
        </div>
    }
}
