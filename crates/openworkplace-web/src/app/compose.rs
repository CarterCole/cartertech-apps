//! Writing and sending: the compose screen, the one draft, and what happens to a message
//! once it is sent.

use leptos::prelude::*;
use leptos::task::spawn_local;
use openworkplace_types::AccountId;

use super::mailbox::{Pane, State};
use super::{glue, http};
use crate::api::{self, Failure};
use crate::draft::{Draft, Field, Invalid, Kind};

/// How long an upload is sent again rather than made anew: the server keeps it an hour.
const UPLOAD_KEPT: i64 = 55 * 60;

/// The draft being written, in memory only. It outlives the mail screen, so that signing
/// in again within the page does not lose it, and is only ever shown to its account.
#[derive(Clone)]
pub struct Writing {
    /// Whose it is.
    pub account: AccountId,
    /// The fields.
    pub draft: Draft,
    /// As it began.
    start: Draft,
    /// An upload of it whose submission may or may not have happened.
    upload: Option<Upload>,
}

#[derive(Clone)]
struct Upload {
    message: String,
    blob: String,
    at: i64,
}

impl Writing {
    /// Whether leaving it would lose something.
    pub fn unsaved(&self) -> bool {
        self.draft != self.start || self.upload.is_some()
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
}

impl Notes {
    pub fn new() -> Notes {
        Notes {
            wrong: RwSignal::new(Vec::new()),
            problem: RwSignal::new(None),
            busy: RwSignal::new(false),
            discarding: RwSignal::new(false),
        }
    }

    fn clear(self) {
        self.wrong.set(Vec::new());
        self.problem.set(None);
        self.discarding.set(false);
    }
}

fn id_of(field: Field) -> &'static str {
    match field {
        Field::From => "compose-from",
        Field::To => "compose-to",
        Field::Cc => "compose-cc",
        Field::Bcc => "compose-bcc",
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

/// Start the draft `make` gives, unless one with something in it is open: that one is
/// shown instead.
pub fn begin(state: State, make: impl FnOnce(&[api::Identity]) -> Draft) {
    let identities = state.identities.get_untracked();
    if identities.is_empty() {
        return;
    }
    let busy = state.notes.busy.get_untracked();
    let held = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().is_some_and(Writing::unsaved));
    if busy || held {
        resume(state);
        state.notes.problem.set(Some(
            "You have an unsent draft. Send or discard it first.".to_owned(),
        ));
        return;
    }
    let draft = make(&identities);
    state.notes.clear();
    state.ui.draft.set(Some(Writing {
        account: state.account(),
        start: draft.clone(),
        draft,
        upload: None,
    }));
    resume(state);
}

/// A new, empty message.
pub fn new_message(state: State) {
    begin(state, Draft::new);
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
    begin(state, |identities| match kind {
        Kind::New => Draft::new(identities),
        Kind::Reply => Draft::reply(&original, identities, &to, &when, false),
        Kind::ReplyAll => Draft::reply(&original, identities, &to, &when, true),
        Kind::Forward => Draft::forward(&original, identities, &to, &when),
    });
}

fn discard(state: State) {
    let unsaved = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().is_some_and(Writing::unsaved));
    if unsaved && !state.notes.discarding.get_untracked() {
        state.notes.discarding.set(true);
        return;
    }
    state.ui.draft.set(None);
    state.notes.clear();
    state.pane.set(Pane::Empty);
    glue::focus_later("compose");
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

async fn attempt(state: State, identity: String, message: String) -> Sent {
    let Some(open) = state.open.try_get_value() else {
        return Sent::No("The app is closing.".to_owned());
    };
    let account = open.session.account_id;
    let earlier = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().and_then(|w| w.upload.clone()))
        .filter(|u| u.message == message && glue::now() - u.at < UPLOAD_KEPT);
    let again = earlier.is_some();
    let upload = match earlier {
        Some(upload) => upload,
        None => match http::upload_message(&open.jmap.upload(account), &message).await {
            Ok(blob) => Upload {
                message,
                blob,
                at: glue::now(),
            },
            Err(e) if session_trouble(&e) => return Sent::Elsewhere(e),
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
    let request = api::submission_request(vec![api::submit_call(account, &identity, &blob)].into());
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
            Sent::No(format!(
                "The message was not sent: {} ({}).",
                refused.description, refused.kind
            ))
        }
        Err(e) if session_trouble(&e) => Sent::Elsewhere(e),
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
    let Some(sending) = state.sending.get_value() else {
        return;
    };
    let Some(draft) = state
        .ui
        .draft
        .with_untracked(|w| w.as_ref().map(|w| w.draft.clone()))
    else {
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
        let sent = attempt(state, draft.identity, message).await;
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
        }
    });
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
    let sandbox = state
        .sending
        .get_value()
        .is_some_and(|s| s.mail_mode == "sandbox");
    let chosen = draft.identity.clone();
    let identities = move || {
        state
            .identities
            .get()
            .into_iter()
            .map(|i| {
                let selected = i.id == chosen;
                view! { <option value=i.id selected=selected>{i.email}</option> }
            })
            .collect_view()
    };
    let left = (draft.attachments_left > 0).then(|| {
        view! {
            <p id="attachments-left" class="notice">
                "Attachments are not sent along: this app cannot attach files yet. The \
                 original has "
                {draft.attachments_left}
                "."
            </p>
        }
    });
    view! {
        <form
            class="compose"
            aria-labelledby="compose-title"
            novalidate
            // Enter in a field sends nothing: only the button and its shortcut do.
            on:submit=|e| e.prevent_default()
        >
            <h2 id="compose-title" tabindex="-1">{draft.kind.title()}</h2>
            {sandbox.then(|| view! {
                <p id="sandbox" class="notice">
                    "Sandbox mode: mail for other servers is not sent. It is captured, and \
                     Sent shows that. Addresses on this server receive it."
                </p>
            })}
            {left}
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
                    <span class="small">"The draft is kept only while this page is open."</span>
                </div>
            </fieldset>
        </form>
    }
    .into_any()
}
