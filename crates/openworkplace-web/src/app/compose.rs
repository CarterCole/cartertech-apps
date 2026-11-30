//! Writing and sending: the compose screen, the draft being written and its saved copy,
//! its attachments, and what happens to a message once it is sent.

use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use openworkplace_types::drafts::MAX_ATTACHMENTS;
use openworkplace_types::{AccountId, ObjectId};

use super::mailbox::{Pane, State};
use super::shared::{self, Trouble};
use super::{glue, http};
use crate::api::{self, Failure};
use crate::compose::Attached;
use crate::draft::{Draft, Field, Invalid, Kind};
use crate::drafts::{self, Listed};
use crate::{files, team};

/// How long an upload is sent again rather than made anew: the server keeps it an hour.
const UPLOAD_KEPT: i64 = 55 * 60;

/// How long after a change the draft is saved, in milliseconds.
const SAVE_AFTER: u32 = 1500;

/// The draft being written. It outlives the mail screen, so that signing in again within
/// the page does not lose what is not saved yet, and is only ever shown to its account.
#[derive(Clone)]
pub struct Writing {
    /// Whose it is.
    pub account: AccountId,
    /// The fields.
    pub draft: Draft,
    /// The id it is saved under.
    id: ObjectId,
    /// The revision the server holds, once it holds one.
    revision: Option<u32>,
    /// Counts the changes made here.
    edits: u64,
    /// The count the server's copy was made at.
    saved: u64,
    /// An upload of it whose submission may or may not have happened.
    upload: Option<Upload>,
}

#[derive(Clone)]
struct Upload {
    account: AccountId,
    message: String,
    blob: String,
    at: i64,
}

impl Writing {
    /// Whether leaving it would lose something.
    pub fn unsaved(&self) -> bool {
        self.edits != self.saved || (self.upload.is_some() && self.revision.is_none())
    }

    /// Whether there is anything of it to throw away.
    fn kept(&self) -> bool {
        self.edits > 0 || self.revision.is_some()
    }

    fn new(account: AccountId, draft: Draft) -> Option<Writing> {
        Some(Writing {
            account,
            draft,
            id: ObjectId::random().ok()?,
            revision: None,
            edits: 0,
            saved: 0,
            upload: None,
        })
    }
}

/// What the compose screen says beside the draft.
#[derive(Clone, Copy)]
pub struct Notes {
    /// The fields that keep it from being sent.
    wrong: RwSignal<Vec<Invalid>>,
    /// Why the last attempt did not send it, or that a draft is already open.
    problem: RwSignal<Option<String>>,
    /// It is being sent.
    busy: RwSignal<bool>,
    /// "Discard" was chosen once.
    discarding: RwSignal<bool>,
    /// A save is under way.
    saving: RwSignal<bool>,
    /// Why the last save did not happen.
    unsaved: RwSignal<Option<String>>,
    /// This device keeps no drafts on the server.
    local: RwSignal<bool>,
}

impl Notes {
    pub fn new() -> Notes {
        Notes {
            wrong: RwSignal::new(Vec::new()),
            problem: RwSignal::new(None),
            busy: RwSignal::new(false),
            discarding: RwSignal::new(false),
            saving: RwSignal::new(false),
            unsaved: RwSignal::new(None),
            local: RwSignal::new(false),
        }
    }

    fn clear(self) {
        self.wrong.set(Vec::new());
        self.problem.set(None);
        self.discarding.set(false);
        self.unsaved.set(None);
    }
}

fn id_of(field: Field) -> &'static str {
    match field {
        Field::From => "compose-from",
        Field::To => "compose-to",
        Field::Cc => "compose-cc",
        Field::Bcc => "compose-bcc",
        Field::Attachments => "compose-files",
        Field::Message => "compose-body",
    }
}

/// Show the compose screen with the draft there is.
pub fn resume(state: State) {
    let Some(draft) = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().map(|w| w.draft.clone()))
    else {
        return;
    };
    // A message still being opened does not replace the draft.
    state.selected.set(None);
    state.pane.set(Pane::Compose);
    if draft.to.is_empty() {
        glue::focus_later("compose-to");
    } else {
        glue::focus_start("compose-body");
    }
}

/// Start the draft `make` gives, from the mail of `current`. One with changes that are
/// not saved is saved first; if it cannot be, it is shown instead.
fn begin(state: State, current: AccountId, make: impl FnOnce(&[api::Identity]) -> Draft) {
    let identities = state.identities.get_untracked();
    if identities.is_empty() {
        return;
    }
    if state.notes.busy.get_untracked() {
        return resume(state);
    }
    let draft = make(&identities);
    let open = move |state: State| {
        let Some(writing) = Writing::new(state.account(), draft) else {
            return;
        };
        state.notes.clear();
        state.ui.draft.set(Some(writing));
        resume(state);
        explain_from(state, current);
    };
    if !unsaved(state) {
        return open(state);
    }
    spawn_local(async move {
        if flush(state).await {
            open(state);
        } else {
            resume(state);
            state.notes.problem.set(Some(
                "You have an unsent draft that is not saved. Send or discard it first.".to_owned(),
            ));
        }
    });
}

fn unsaved(state: State) -> bool {
    state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().is_some_and(Writing::unsaved))
}

// ------------------------------------------------------------------ saving

/// The keys a draft is sealed to: the account's own.
async fn own_keys(state: State) -> Result<Vec<[u8; 32]>, Trouble> {
    let person = shared::own_keys().await?;
    let did = state
        .open
        .try_get_value()
        .map(|o| o.session.did.clone())
        .unwrap_or_default();
    files::own_recipients(&person, &did, glue::now()).map_err(Trouble::Here)
}

/// Change the draft with id `id`, if it is still the one being written.
fn with_writing<T>(state: State, id: ObjectId, f: impl FnOnce(&mut Writing) -> T) -> Option<T> {
    state
        .ui
        .draft
        .try_update(|w| w.as_mut().filter(|w| w.id == id).map(f))
        .flatten()
}

/// Upload the files that have no saved copy yet.
async fn upload_files(state: State, id: ObjectId, keys: &[[u8; 32]]) -> Result<(), Trouble> {
    loop {
        let next = with_writing(state, id, |w| {
            let file = w
                .draft
                .attachments
                .iter()
                .find(|a| a.stored.is_none() && a.data.is_some());
            file.cloned().map(|f| (w.account, f))
        });
        let Some(Some((account, file))) = next else {
            return Ok(());
        };
        state.notes.unsaved.set(None);
        let (stored, bytes) =
            drafts::seal_attachment(account, &file, keys).map_err(Trouble::Here)?;
        http::put_part(&drafts::attachment_url(stored.object), &bytes).await?;
        with_writing(state, id, |w| {
            let same = |a: &&mut Attached| {
                a.stored.is_none()
                    && a.data
                        .as_ref()
                        .zip(file.data.as_ref())
                        .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
            };
            if let Some(a) = w.draft.attachments.iter_mut().find(same) {
                a.stored = Some(stored);
            }
        });
    }
}

/// One save of the draft as it is now.
async fn save_once(state: State, id: ObjectId) -> Result<(), Trouble> {
    let keys = own_keys(state).await?;
    upload_files(state, id, &keys).await?;
    let Some(now) = with_writing(state, id, |w| w.clone()) else {
        return Ok(());
    };
    let body = drafts::save_body(now.account, id, now.revision, &now.draft, &keys)
        .map_err(Trouble::Here)?;
    let answer = http::put(&format!("{}/{id}", drafts::URL), &body).await?;
    let revision = answer
        .get("revision")
        .and_then(|r| r.as_u64())
        .and_then(|r| u32::try_from(r).ok())
        .ok_or(Failure::Answer("a save without a revision"))?;
    with_writing(state, id, |w| {
        w.revision = Some(revision);
        w.saved = now.edits;
        // Their wraps are held now.
        for stored in w
            .draft
            .attachments
            .iter_mut()
            .filter_map(|a| a.stored.as_mut())
        {
            let sent = now
                .draft
                .attachments
                .iter()
                .filter_map(|a| a.stored.as_ref())
                .any(|s| s.object == stored.object);
            if sent {
                stored.wraps.clear();
            }
        }
    });
    Ok(())
}

/// Upload the files again at the next save: those not yet part of the saved draft, or
/// with `all` every one whose bytes are here.
fn upload_again(w: &mut Writing, all: bool) {
    for file in &mut w.draft.attachments {
        let pending = file.stored.as_ref().is_some_and(|s| !s.wraps.is_empty());
        if file.data.is_some() && (all || pending) {
            file.stored = None;
        }
    }
}

/// Save the draft, once more if the first try says what to change.
async fn save_draft(state: State) -> Result<(), String> {
    let Some(mut id) = state.ui.draft.with_untracked(|w| w.as_ref().map(|w| w.id)) else {
        return Ok(());
    };
    for again in [false, true] {
        let trouble = match save_once(state, id).await {
            Ok(()) => return Ok(()),
            Err(trouble) => trouble,
        };
        let failure = match trouble {
            Trouble::Here(why) => return Err(why),
            Trouble::Server(e) => e,
        };
        match failure.code() {
            Some("device_scope") => {
                state.notes.local.set(true);
                return Err(String::new());
            }
            Some("recipients_changed") if !again => {
                with_writing(state, id, |w| upload_again(w, false));
            }
            Some("attachment_gone") if !again => {
                with_writing(state, id, |w| upload_again(w, true));
            }
            // Another browser saved or removed it: what is here becomes its own draft.
            Some("conflict") if !again => {
                let fresh = ObjectId::random().map_err(|e| e.to_string())?;
                with_writing(state, id, |w| {
                    w.id = fresh;
                    w.revision = None;
                    upload_again(w, true);
                    w.draft.attachments.retain(|a| a.data.is_some());
                });
                id = fresh;
                state.notes.problem.set(Some(
                    "This draft was changed or removed elsewhere. What you wrote here is \
                     kept as another draft."
                        .to_owned(),
                ));
            }
            _ => {
                if session_trouble(&failure) {
                    state.ui.failed("The draft was not saved", &failure);
                }
                return Err(failure.to_string());
            }
        }
    }
    Err("it keeps changing".to_owned())
}

/// Wait for a save under way to end.
async fn settled(state: State) {
    while state.notes.saving.try_get_untracked() == Some(true) {
        glue::sleep(100).await;
    }
}

/// Save what is not saved, and say whether nothing is left unsaved.
pub async fn flush(state: State) -> bool {
    loop {
        settled(state).await;
        if !unsaved(state) {
            return true;
        }
        if state.notes.local.try_get_untracked() != Some(false) {
            return false;
        }
        let before = state
            .ui
            .draft
            .with_untracked(|w| w.as_ref().map(|w| (w.id, w.saved)));
        if state.notes.saving.try_set(true).is_some() {
            return false;
        }
        let done = save_draft(state).await;
        let _ = state.notes.saving.try_set(false);
        match done {
            Ok(()) => {
                let _ = state.notes.unsaved.try_set(None);
                super::mailbox::drafts_changed(state);
                let after = state
                    .ui
                    .draft
                    .with_untracked(|w| w.as_ref().map(|w| (w.id, w.saved)));
                // Only an upload of unknown outcome is left, which a save cannot help.
                if before == after {
                    return !unsaved(state);
                }
            }
            Err(why) => {
                let why = (!why.is_empty()).then_some(why);
                let _ = state.notes.unsaved.try_set(why);
                return false;
            }
        }
    }
}

/// Save a while after a change, unless another follows it.
fn save_later(state: State) {
    let Some(at) = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().map(|w| (w.id, w.edits)))
    else {
        return;
    };
    spawn_local(async move {
        glue::sleep(SAVE_AFTER).await;
        let now = state
            .ui
            .draft
            .try_with_untracked(|w| w.as_ref().map(|w| (w.id, w.edits)))
            .flatten();
        // While it is being sent, a save would only race with its removal.
        if now == Some(at) && state.notes.busy.try_get_untracked() == Some(false) {
            flush(state).await;
        }
    });
}

/// Take up a saved draft, with the files this browser can open.
pub fn open_saved(state: State, listed: Listed) {
    if state.notes.busy.get_untracked() {
        return resume(state);
    }
    let held = state.ui.draft.with_untracked(|w| {
        w.as_ref().is_some_and(|w| {
            w.id == listed.id && (w.unsaved() || w.revision >= Some(listed.revision))
        })
    });
    if held {
        return resume(state);
    }
    let Some(open) = state.open.try_get_value() else {
        return;
    };
    let account = open.session.account_id;
    let record = match listed.open(account, &open.keys) {
        Ok(record) => record,
        Err(why) => return state.ui.alert.set(Some(why.to_owned())),
    };
    state.ui.status.set("Opening the draft…".to_owned());
    spawn_local(async move {
        if unsaved(state) && !flush(state).await {
            state.ui.status.set(String::new());
            resume(state);
            state.notes.problem.set(Some(
                "You have an unsent draft that is not saved. Send or discard it first.".to_owned(),
            ));
            return;
        }
        let mut draft = Draft::saved(record);
        let wraps = listed.wraps();
        for file in &mut draft.attachments {
            let Some(object) = file.stored.as_ref().map(|s| s.object) else {
                continue;
            };
            match http::download(&drafts::attachment_url(object)).await {
                Ok(sealed) => {
                    file.data =
                        drafts::open_attachment(account, &open.keys, object, &sealed, &wraps)
                            .map(Arc::new);
                }
                Err(e) => state.ui.failed("An attachment could not be downloaded", &e),
            }
        }
        state.ui.status.set(String::new());
        let Some(mut writing) = Writing::new(account, draft) else {
            return;
        };
        writing.id = listed.id;
        writing.revision = Some(listed.revision);
        state.notes.clear();
        state.ui.draft.set(Some(writing));
        resume(state);
    });
}

/// Remove a saved draft this browser cannot open.
pub fn remove_saved(state: State, id: ObjectId, revision: u32) {
    spawn_local(async move {
        let url = format!("{}/{id}?revision={revision}", drafts::URL);
        if let Err(e) = http::delete(&url).await {
            state.ui.failed("The draft was not removed", &e);
        }
        super::mailbox::drafts_changed(state);
    });
}

// ------------------------------------------------------------------ attachments

/// Attach the chosen files.
fn attach(state: State, chosen: js_sys::Array) {
    if chosen.length() == 0 || state.notes.busy.get_untracked() {
        return;
    }
    let Some(id) = state.ui.draft.with_untracked(|w| w.as_ref().map(|w| w.id)) else {
        return;
    };
    // No message over the largest the server takes can be sent.
    let most = state.accounts.with_untracked(|all| {
        all.iter()
            .filter_map(|a| a.sending.as_ref().map(|s| s.max_size as u64))
            .max()
            .unwrap_or(0)
    });
    state.notes.wrong.update(|wrong| {
        wrong.retain(|e| e.field != Field::Attachments && e.field != Field::Message);
    });
    spawn_local(async move {
        for file in chosen.iter() {
            let name = glue::file_name(&file);
            // Lengths of files are whole numbers, held exactly.
            let size = glue::file_size(&file) as u64;
            let Some((count, held)) = with_writing(state, id, |w| {
                let files = &w.draft.attachments;
                (files.len(), files.iter().map(|a| a.size).sum::<u64>())
            }) else {
                return;
            };
            let refused = if count >= MAX_ATTACHMENTS {
                Some(format!(
                    "A message may have at most {MAX_ATTACHMENTS} attachments."
                ))
            } else if held.saturating_add(size) > most / 4 * 3 {
                Some(format!(
                    "{name} was not attached: with it the message would be over the server's \
                     limit. Attachments may hold about {} together.",
                    files::size(most / 4 * 3)
                ))
            } else {
                None
            };
            let read = match refused {
                Some(why) => Err(why),
                None => glue::read_slice(&file, 0, size)
                    .await
                    .map_err(|e| format!("{name} could not be read: {e}.")),
            };
            match read {
                Ok(data) => {
                    let attached = Attached::new(&name, &glue::file_type(&file), data);
                    // Another draft may be open by now.
                    if with_writing(state, id, |_| ()).is_some() {
                        edit(state, None, |d| d.attachments.push(attached));
                    }
                }
                Err(why) => {
                    state.notes.wrong.update(|wrong| {
                        wrong.push(Invalid {
                            field: Field::Attachments,
                            why,
                        });
                    });
                }
            }
        }
    });
}

fn attachments_view(state: State) -> impl IntoView {
    let rows = move || {
        let files = state.ui.draft.with(|w| {
            w.as_ref()
                .map(|w| w.draft.attachments.clone())
                .unwrap_or_default()
        });
        files
            .into_iter()
            .enumerate()
            .map(|(i, file)| {
                let missing = file.data.is_none();
                let label = format!("Remove {}", file.name);
                view! {
                    <li>
                        <span class="url" dir="auto">{file.name}</span>
                        <span class="why">{files::size(file.size)}</span>
                        {missing.then(|| view! {
                            <span class="label pixel">"Cannot be opened here"</span>
                        })}
                        <button
                            type="button"
                            class="quiet remove-attachment"
                            aria-label=label
                            on:click=move |_| {
                                edit(state, Some(Field::Attachments), |d| {
                                    if i < d.attachments.len() {
                                        d.attachments.remove(i);
                                    }
                                });
                            }
                        >
                            "Remove"
                        </button>
                    </li>
                }
            })
            .collect_view()
    };
    view! {
        <label for="compose-files">"Attach files (or drop them here)"</label>
        <input
            id="compose-files"
            type="file"
            multiple
            aria-describedby="compose-files-error"
            on:change=move |_| attach(state, glue::input_files("compose-files"))
        />
        <ul id="compose-attachments" class="attachments">{rows}</ul>
        {field_error(state.notes, Field::Attachments)}
    }
}

/// A new, empty message, from the mailbox being read if one may send as it.
pub fn new_message(state: State) {
    let current = state.current.get_untracked();
    begin(state, current, |identities| {
        let mut draft = Draft::new(identities);
        if let Some(mine) = identities.iter().find(|i| i.account == Some(current)) {
            draft.identity = mine.id.clone();
        }
        draft
    });
}

/// When writing from a shared mailbox's mail but not as it, say so.
fn explain_from(state: State, current: AccountId) {
    // Something else is being said already, such as that a draft is open.
    if current == state.account() || state.notes.problem.with_untracked(Option::is_some) {
        return;
    }
    let may = state
        .identities
        .with_untracked(|all| all.iter().any(|i| i.account == Some(current)));
    if !may {
        state.notes.problem.set(Some(
            "You may not send as this mailbox's address, so this message goes from another \
             of your addresses. A manager of the mailbox can allow it."
                .to_owned(),
        ));
    }
}

/// Reply to, or forward, the message shown.
pub fn answer(state: State, kind: Kind) {
    let Some((email, original)) = state.pane.with_untracked(|p| match p {
        Pane::Shown(shown) => Some((shown.0.clone(), shown.1.original.clone())),
        _ => None,
    }) else {
        return;
    };
    let when = glue::local_time(&email.received_at);
    let to = email.delivered_to;
    let (own, current) = (state.account(), state.current.get_untracked());
    begin(state, current, |identities| {
        let identities = team::answering_as(identities, own, current);
        let identities = &identities;
        match kind {
            Kind::New => Draft::new(identities),
            Kind::Reply => Draft::reply(&original, identities, &to, &when, false),
            Kind::ReplyAll => Draft::reply(&original, identities, &to, &when, true),
            Kind::Forward => Draft::forward(&original, identities, &to, &when),
        }
    });
}

fn discard(state: State) {
    if state.notes.busy.get_untracked() {
        return;
    }
    let kept = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().is_some_and(Writing::kept));
    if kept && !state.notes.discarding.get_untracked() {
        state.notes.discarding.set(true);
        return;
    }
    state.notes.busy.set(true);
    spawn_local(async move {
        // A save under way would bring it back.
        settled(state).await;
        let saved = state
            .ui
            .draft
            .with_untracked(|w| w.as_ref().and_then(|w| Some((w.id, w.revision?))));
        if let Some((id, revision)) = saved {
            let url = format!("{}/{id}?revision={revision}", drafts::URL);
            if let Err(e) = http::delete(&url).await {
                let _ = state.notes.busy.try_set(false);
                if session_trouble(&e) {
                    state.ui.failed("The draft was not removed", &e);
                    return;
                }
                let _ = state.notes.discarding.try_set(false);
                let _ = state
                    .notes
                    .problem
                    .try_set(Some(format!("The draft was not removed: {e}.")));
                return;
            }
        }
        state.ui.draft.set(None);
        if state.notes.busy.try_set(false).is_some() {
            return;
        }
        state.notes.clear();
        state.pane.set(Pane::Empty);
        super::mailbox::drafts_changed(state);
        glue::focus_later("compose");
    });
}

/// How an attempt to send ended.
enum Sent {
    /// The server has queued it, now or on an earlier attempt.
    Yes,
    /// It was not queued, and why.
    No(String),
    /// A failure that the app handles elsewhere (the session, the device).
    Elsewhere(Failure),
}

/// Whether the session or the device is the trouble.
fn session_trouble(e: &Failure) -> bool {
    e.status() == Some(401) || matches!(e.code(), Some("device_not_active" | "device_not_bound"))
}

/// Why sending from another account was refused, when it is no longer permitted.
fn not_permitted(from: &api::Identity) -> String {
    format!(
        "The message was not sent: you may not send as {} this way. The permission was \
         withdrawn, or your access ended. Choose another address in From, or ask whoever \
         manages that address.",
        from.email
    )
}

async fn attempt(state: State, from: api::Identity, account: AccountId, message: String) -> Sent {
    let Some(open) = state.open.try_get_value() else {
        return Sent::No("The app is closing.".to_owned());
    };
    let delegated = account != open.session.account_id;
    let earlier = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().and_then(|w| w.upload.clone()))
        .filter(|u| {
            u.account == account && u.message == message && glue::now() - u.at < UPLOAD_KEPT
        });
    let again = earlier.is_some();
    let upload = match earlier {
        Some(upload) => upload,
        None => match http::upload_message(&open.jmap.upload(account), &message).await {
            Ok(blob) => Upload {
                account,
                message,
                blob,
                at: glue::now(),
            },
            Err(e) if session_trouble(&e) => return Sent::Elsewhere(e),
            // Another account one has no part in does not exist for the session.
            Err(e) if delegated && e.status() == Some(404) => {
                return Sent::No(not_permitted(&from));
            }
            Err(e) => return Sent::No(format!("The message was not sent: {e}.")),
        },
    };
    let blob = upload.blob.clone();
    // Kept before the submission, whose answer may never arrive.
    state.ui.draft.update(|w| {
        if let Some(w) = w {
            w.upload = Some(upload);
        }
    });
    let draft = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().and_then(|w| Some((w.id, w.revision?))));
    let call = api::submit_call(account, &from.jmap_id, &blob, draft);
    let request = api::submission_request(vec![call].into());
    let answer = http::post(&open.jmap.api_url, Some(&request)).await;
    match answer.and_then(|a| api::submitted(&a)) {
        Ok(Ok(())) => Sent::Yes,
        // An upload sends only once: the earlier attempt queued it.
        Ok(Err(refused)) if again && refused.upload_gone() => Sent::Yes,
        Ok(Err(refused)) => {
            if refused.upload_gone() {
                state.ui.draft.update(|w| {
                    if let Some(w) = w {
                        w.upload = None;
                    }
                });
            }
            let unknown = refused.kind == "invalidProperties"
                && refused.properties.iter().any(|p| p == "identityId");
            if delegated && (unknown || refused.kind == "forbiddenFrom") {
                return Sent::No(not_permitted(&from));
            }
            let waits = if delegated && refused.kind == "forbiddenToSend" {
                " The mailbox may be waiting for a new key, which a manager of it makes \
                 under Shared mailboxes."
            } else {
                ""
            };
            Sent::No(format!(
                "The message was not sent: {} ({}).{waits}",
                refused.description, refused.kind
            ))
        }
        Err(e) if session_trouble(&e) => Sent::Elsewhere(e),
        Err(e) if delegated && e.code() == Some("accountNotFound") => {
            Sent::No(not_permitted(&from))
        }
        Err(e) => Sent::No(format!(
            "It is not known whether the message was sent ({e}). Look in Sent, or choose \
             Send again without changing anything: it will not be sent twice."
        )),
    }
}

/// Check the draft, upload it and submit it.
pub fn send(state: State) {
    let notes = state.notes;
    if notes.busy.get_untracked() {
        return;
    }
    let Some(draft) = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().map(|w| w.draft.clone()))
    else {
        return;
    };
    let from = state
        .identities
        .with_untracked(|all| all.iter().find(|i| i.id == draft.identity).cloned());
    let chosen = from
        .as_ref()
        .and_then(|f| f.account)
        .and_then(|account| Some((account, state.sending(account)?)));
    let (Some(from), Some((account, sending))) = (from, chosen) else {
        notes.wrong.set(vec![Invalid {
            field: Field::From,
            why: "You may no longer send from the address you chose. Choose another.".to_owned(),
        }]);
        glue::focus_later(id_of(Field::From));
        return;
    };
    notes.problem.set(None);
    notes.discarding.set(false);
    let built = state.identities.with_untracked(|identities| {
        draft.message(identities, sending.max_recipients, sending.max_size)
    });
    let message = match built {
        Ok(message) => message,
        Err(wrong) => {
            if let Some(first) = wrong.first() {
                glue::focus_later(id_of(first.field));
            }
            notes.wrong.set(wrong);
            return;
        }
    };
    notes.wrong.set(Vec::new());
    notes.busy.set(true);
    state.ui.status.set("Sending…".to_owned());
    spawn_local(async move {
        // The saved copy is brought up to date, so that sending removes it. If it
        // cannot be, the message goes all the same.
        flush(state).await;
        let sent = attempt(state, from, account, message).await;
        // The mail screen may be gone; the draft is not.
        let here = notes.busy.try_set(false).is_none();
        match sent {
            Sent::Yes => {
                state.ui.draft.set(None);
                if !here {
                    return;
                }
                notes.clear();
                if state.pane.with_untracked(|p| matches!(p, Pane::Compose)) {
                    state.pane.set(Pane::Empty);
                    glue::focus_later("compose");
                }
                super::mailbox::drafts_changed(state);
                super::mailbox::sent(state);
                let news = if sending.mail_mode == "sandbox" {
                    "Message accepted. Sandbox mode: mail for other servers is captured, \
                     not sent."
                } else {
                    "Message accepted for delivery."
                };
                state.ui.announce(news).await;
            }
            Sent::No(why) => {
                state.ui.status.set(String::new());
                if here {
                    notes.problem.set(Some(why));
                    // What may be sent from may have changed.
                    super::mailbox::refresh(state, 0);
                }
            }
            Sent::Elsewhere(e) => {
                state.ui.status.set(String::new());
                state.ui.failed("The message was not sent", &e);
            }
        }
    });
}

/// A change to the draft in a field, which clears what was said against it.
fn edit(state: State, field: Option<Field>, change: impl FnOnce(&mut Draft)) {
    state.notes.discarding.set(false);
    if field.is_some_and(|f| error_of(state.notes, f).is_some()) {
        state
            .notes
            .wrong
            .update(|wrong| wrong.retain(|e| Some(e.field) != field));
    }
    state.ui.draft.update(|w| {
        if let Some(w) = w {
            change(&mut w.draft);
            w.edits = w.edits.wrapping_add(1);
        }
    });
    save_later(state);
}

fn error_of(notes: Notes, field: Field) -> Option<String> {
    notes.wrong.with(|wrong| {
        wrong
            .iter()
            .find(|e| e.field == field)
            .map(|e| e.why.clone())
    })
}

/// What is wrong with a field, under it.
fn field_error(notes: Notes, field: Field) -> impl IntoView {
    let id = format!("{}-error", id_of(field));
    view! {
        <p id=id class="error" class:hidden=move || error_of(notes, field).is_none()>
            {move || error_of(notes, field)}
        </p>
    }
}

fn recipients(
    state: State,
    field: Field,
    label: &'static str,
    value: String,
    set: fn(&mut Draft, String),
) -> impl IntoView {
    let id = id_of(field);
    let described = format!("{id}-error");
    let invalid = move || error_of(state.notes, field).map(|_| "true");
    view! {
        <label for=id>{label}</label>
        <input
            id=id
            type="text"
            inputmode="email"
            autocomplete="off"
            autocapitalize="none"
            spellcheck="false"
            aria-invalid=invalid
            aria-describedby=described
            prop:value=value
            on:input=move |e| {
                let value = event_target_value(&e);
                edit(state, Some(field), |d| set(d, value));
            }
        />
        {field_error(state.notes, field)}
    }
}

/// The compose screen.
pub fn view(state: State) -> impl IntoView {
    let notes = state.notes;
    let Some(draft) = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().map(|w| w.draft.clone()))
    else {
        return view! { <p class="empty">"There is no draft."</p> }.into_any();
    };
    let sandbox = state.accounts.with_untracked(|all| {
        all.iter()
            .any(|a| a.sending.as_ref().is_some_and(|s| s.mail_mode == "sandbox"))
    });
    let identities = move || {
        let all = state.identities.get();
        let chosen = state
            .ui
            .draft
            .with_untracked(|w| w.as_ref().map(|w| w.draft.identity.clone()))
            .unwrap_or_default();
        // A choice that is gone stays shown, so that nothing else is chosen unseen.
        let gone = (!all.iter().any(|i| i.id == chosen)).then(|| {
            view! {
                <option value=chosen.clone() selected=true>
                    "An address you may no longer send from"
                </option>
            }
        });
        let rows = all
            .into_iter()
            .map(|i| {
                let selected = i.id == chosen;
                let label = team::sender_label(&i);
                view! { <option value=i.id selected=selected>{label}</option> }
            })
            .collect_view();
        view! { {gone} {rows} }
    };
    let over = RwSignal::new(false);
    let saving = move || {
        if notes.local.get() {
            return "The draft is kept only while this page is open: this device has no drafts \
                    on the server."
                .to_owned();
        }
        if let Some(why) = notes.unsaved.get() {
            return format!("The draft is not saved: {why}");
        }
        let state_of = state.ui.draft.with(|w| {
            w.as_ref()
                .map(|w| (w.edits != w.saved, w.revision.is_some()))
        });
        match state_of {
            Some((true, _)) if notes.saving.get() => "Saving…",
            Some((true, _)) => "Not saved yet.",
            Some((false, true)) => "Saved, sealed for your devices.",
            _ => "Drafts are saved as you write, sealed for your devices.",
        }
        .to_owned()
    };
    view! {
        <form
            class="compose"
            aria-labelledby="compose-title"
            novalidate
            // Enter in a field sends nothing: only the button and its shortcut do.
            on:submit=|e| e.prevent_default()
            class:over=move || over.get()
            on:dragover=move |e| {
                e.prevent_default();
                over.set(true);
            }
            on:dragleave=move |_| over.set(false)
            on:drop=move |e| {
                over.set(false);
                let files = glue::dropped_files(e.as_ref());
                // Text dragged into a field is the field's.
                if files.length() > 0 {
                    e.prevent_default();
                    attach(state, files);
                }
            }
        >
            <h2 id="compose-title" tabindex="-1">{draft.kind.title()}</h2>
            {sandbox.then(|| view! {
                <p id="sandbox" class="notice">
                    "Sandbox mode: mail for other servers is not sent. It is captured, and \
                     Sent shows that. Addresses on this server receive it."
                </p>
            })}
            <fieldset disabled=move || notes.busy.get()>
                <label for="compose-from">"From"</label>
                <select
                    id="compose-from"
                    on:change=move |e| {
                        let value = event_target_value(&e);
                        edit(state, Some(Field::From), |d| d.identity = value);
                    }
                >
                    {identities}
                </select>
                {field_error(notes, Field::From)}
                {recipients(state, Field::To, "To", draft.to, |d, v| d.to = v)}
                {recipients(state, Field::Cc, "Cc", draft.cc, |d, v| d.cc = v)}
                {recipients(state, Field::Bcc, "Bcc", draft.bcc, |d, v| d.bcc = v)}
                <label for="compose-subject">"Subject"</label>
                <input
                    id="compose-subject"
                    type="text"
                    autocomplete="off"
                    prop:value=draft.subject
                    on:input=move |e| {
                        let value = event_target_value(&e);
                        edit(state, None, |d| d.subject = value);
                    }
                />
                <label for="compose-body">"Message (plain text)"</label>
                <textarea
                    id="compose-body"
                    dir="auto"
                    autocomplete="off"
                    aria-describedby="compose-body-error"
                    prop:value=draft.body
                    on:input=move |e| {
                        let value = event_target_value(&e);
                        edit(state, Some(Field::Message), |d| d.body = value);
                    }
                ></textarea>
                {field_error(notes, Field::Message)}
                {attachments_view(state)}
                <p
                    id="compose-problem"
                    class="notice"
                    role="alert"
                    class:hidden=move || notes.problem.get().is_none()
                >
                    {move || notes.problem.get()}
                </p>
                <div class="actions">
                    <button
                        id="send"
                        type="button"
                        class="primary"
                        aria-keyshortcuts=move || {
                            state.shortcuts.get().then_some("Control+Enter Meta+Enter")
                        }
                        on:click=move |_| send(state)
                    >
                        {move || if notes.busy.get() { "Sending…" } else { "Send" }}
                    </button>
                    <button id="discard" type="button" on:click=move |_| discard(state)>
                        {move || {
                            if notes.discarding.get() {
                                "Discard the draft for good"
                            } else {
                                "Discard"
                            }
                        }}
                    </button>
                    <span id="draft-saved" class="small" role="status">{saving}</span>
                </div>
            </fieldset>
        </form>
    }
    .into_any()
}
