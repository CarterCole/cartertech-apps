//! The mail: mailboxes, the list of one, and one message.

use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use openworkplace_types::vault::ExchangeKey;

use super::{Ui, glue, http, sign_out};
use crate::api::{self, Email, Failure, Mailbox};
use crate::mail::{self, Reading, RowText, Unreadable};

/// Everything needed to read the account's mail on this browser.
pub struct Open {
    /// The signed-in, device-bound session.
    pub session: api::Session,
    /// Where JMAP is.
    pub jmap: api::JmapSession,
    /// This browser's receive keys, newest first.
    pub keys: Vec<ExchangeKey>,
}

/// A row of the list.
#[derive(Clone)]
struct Item {
    email: Email,
    text: Result<RowText, Unreadable>,
}

/// What the reading pane holds.
#[derive(Clone)]
enum Pane {
    Empty,
    Opening,
    Shown(Box<(Email, Reading)>),
    Unreadable(String),
}

#[derive(Clone, Copy)]
struct State {
    ui: Ui,
    open: StoredValue<Arc<Open>>,
    mailboxes: RwSignal<Vec<(Mailbox, bool)>>,
    mailbox: RwSignal<Option<String>>,
    items: RwSignal<Vec<Item>>,
    total: RwSignal<usize>,
    loading: RwSignal<bool>,
    selected: RwSignal<Option<String>>,
    pane: RwSignal<Pane>,
    /// One more for every list load, so that a slow answer does not replace a newer one.
    asked: RwSignal<u64>,
}

async fn call(open: &Open, calls: Vec<serde_json::Value>) -> Result<serde_json::Value, Failure> {
    let request = api::jmap_request(calls.into());
    http::post(&open.jmap.api_url, Some(&request)).await
}

/// The mailboxes and a page of the selected one (the inbox if none is), from
/// `position`.
async fn load(state: State, position: usize) -> Result<(), Failure> {
    let Some(open) = state.open.try_get_value() else {
        return Ok(());
    };
    let ticket = state.asked.try_get_untracked().map(|n| n.wrapping_add(1));
    let Some(ticket) = ticket else {
        return Ok(());
    };
    let _ = state.asked.try_set(ticket);
    let latest = || state.asked.try_get_untracked() == Some(ticket);
    let account = open.session.account_id;

    let answer = call(&open, vec![api::mailbox_call(account)]).await?;
    let list = api::response(&answer, "m", "Mailbox/get")?;
    let mailboxes: Vec<Mailbox> = api::shape(
        list.get("list").cloned().unwrap_or_default(),
        "the mailboxes",
    )?;
    let mailboxes = api::ordered(mailboxes);
    if !latest() {
        return Ok(());
    }
    let selected = state.mailbox.try_get_untracked().flatten().or_else(|| {
        mailboxes
            .iter()
            .find(|(m, _)| m.role.as_deref() == Some("inbox"))
            .or_else(|| mailboxes.first())
            .map(|(m, _)| m.id.clone())
    });
    let _ = state.mailboxes.try_set(mailboxes);
    let Some(selected) = selected else {
        return Ok(());
    };
    let _ = state.mailbox.try_set(Some(selected.clone()));

    let calls = api::list_calls(account, &selected, position);
    let answer = call(&open, calls.into()).await?;
    let query = api::response(&answer, "q", "Email/query")?;
    let got = api::response(&answer, "g", "Email/get")?;
    let emails: Vec<Email> =
        api::shape(got.get("list").cloned().unwrap_or_default(), "the messages")?;
    if !latest() {
        return Ok(());
    }
    let total = query.get("total").and_then(|t| t.as_u64()).unwrap_or(0);
    let new = emails.into_iter().map(|email| Item {
        text: mail::row(account, &open.keys, &email),
        email,
    });
    let _ = state.items.try_update(|items| {
        if position == 0 {
            items.clear();
        }
        // New mail moves the older rows down: do not list one twice.
        for item in new {
            if items.iter().all(|i| i.email.id != item.email.id) {
                items.push(item);
            }
        }
    });
    let _ = state
        .total
        .try_set(usize::try_from(total).unwrap_or(usize::MAX));
    Ok(())
}

fn refresh(state: State, position: usize) {
    let _ = state.loading.try_set(true);
    spawn_local(async move {
        let done = load(state, position).await;
        let _ = state.loading.try_set(false);
        if let Err(e) = done {
            state.ui.failed("The mail could not be listed", &e);
        }
    });
}

fn choose(state: State, mailbox: String) {
    state.mailbox.set(Some(mailbox));
    state.items.set(Vec::new());
    state.total.set(0);
    state.selected.set(None);
    state.pane.set(Pane::Empty);
    refresh(state, 0);
}

/// Download, decrypt and show one message.
fn read(state: State, email: Email) {
    let id = email.id.clone();
    state.selected.set(Some(id.clone()));
    state.pane.set(Pane::Opening);
    let Some(open) = state.open.try_get_value() else {
        return;
    };
    spawn_local(async move {
        let account = open.session.account_id;
        // Nothing to download if no key of this browser has the wraps.
        let result = match mail::row(account, &open.keys, &email) {
            Err(Unreadable::NoKey) => Ok(Err(Unreadable::NoKey)),
            _ => {
                let url = open.jmap.download(account, &email.blob_id);
                http::download(&url)
                    .await
                    .map(|raw| mail::read(account, &open.keys, &email, &raw))
            }
        };
        // Another message may have been chosen meanwhile.
        if state.selected.try_get_untracked().flatten() != Some(id) {
            return;
        }
        match result {
            Ok(Ok(reading)) => {
                let _ = state.pane.try_set(Pane::Shown(Box::new((email, reading))));
            }
            Ok(Err(why)) => {
                let _ = state.pane.try_set(Pane::Unreadable(why.to_string()));
            }
            Err(e) => {
                let _ = state.pane.try_set(Pane::Empty);
                state.ui.failed("The message could not be downloaded", &e);
                return;
            }
        }
        glue::focus_later("message-title");
    });
}

fn send_sample(state: State) {
    state.ui.status.set("Sending a sample message…".to_owned());
    spawn_local(async move {
        match http::post("/api/trial/sample", None).await {
            Ok(_) => {
                refresh(state, 0);
                state.ui.announce("The sample message arrived.").await;
            }
            Err(e) => {
                state.ui.status.set(String::new());
                state.ui.failed("The sample message was not delivered", &e);
            }
        }
    });
}

fn mailbox_list(state: State) -> impl IntoView {
    view! {
        <nav class="mailboxes" aria-label="Mailboxes">
            <ul>
                {move || {
                    state
                        .mailboxes
                        .get()
                        .into_iter()
                        .map(|(m, inner)| {
                            let id = m.id.clone();
                            let current = move || {
                                (state.mailbox.get().as_deref() == Some(id.as_str()))
                                    .then_some("true")
                            };
                            let id = m.id.clone();
                            view! {
                                <li class:inner=inner>
                                    <button
                                        type="button"
                                        aria-current=current
                                        on:click=move |_| choose(state, id.clone())
                                    >
                                        <span class="name">{m.name}</span>
                                        <span class="count">{m.total_emails}</span>
                                    </button>
                                </li>
                            }
                        })
                        .collect_view()
                }}
            </ul>
        </nav>
    }
}

fn message_row(state: State, item: Item) -> impl IntoView {
    let id = item.email.id.clone();
    let current = move || (state.selected.get().as_deref() == Some(id.as_str())).then_some("true");
    let when = glue::local_time(&item.email.received_at);
    let (from, subject, preview) = match item.text {
        Ok(text) => (
            text.from,
            if text.subject.is_empty() {
                "(no subject)".to_owned()
            } else {
                text.subject
            },
            text.preview,
        ),
        Err(Unreadable::NoKey) => (
            "Sealed message".to_owned(),
            "Cannot be read on this device".to_owned(),
            String::new(),
        ),
        Err(e) => ("Sealed message".to_owned(), e.to_string(), String::new()),
    };
    let email = item.email;
    view! {
        <li>
            <button
                type="button"
                class="row"
                aria-current=current
                on:click=move |_| read(state, email.clone())
            >
                <span class="from" dir="auto">{from}</span>
                <span class="when">{when}</span>
                <span class="subject" dir="auto">{subject}</span>
                <span class="preview" dir="auto">{preview}</span>
            </button>
        </li>
    }
}

fn message_list(state: State) -> impl IntoView {
    let empty = move || {
        state.items.with(Vec::is_empty).then(|| {
            if state.loading.get() {
                "Loading…"
            } else {
                "No mail here yet."
            }
        })
    };
    let older = move || state.items.with(Vec::len) < state.total.get();
    view! {
        <section class="list" aria-label="Messages" aria-busy=move || state.loading.get().to_string()>
            <p class="empty">{empty}</p>
            <ul id="messages">
                {move || {
                    state.items.get().into_iter().map(|i| message_row(state, i)).collect_view()
                }}
            </ul>
            <button
                type="button"
                class="quiet older"
                class:hidden=move || !older()
                on:click=move |_| refresh(state, state.items.with_untracked(Vec::len))
            >
                "Show older messages"
            </button>
        </section>
    }
}

fn shown(email: Email, reading: Reading) -> impl IntoView {
    let subject = if reading.subject.is_empty() {
        "(no subject)".to_owned()
    } else {
        reading.subject
    };
    let auth = format!(
        "SPF {}, DKIM {}, DMARC {}",
        email.auth.spf, email.auth.dkim, email.auth.dmarc
    );
    let count = reading.blocked.len();
    let pixels = reading.blocked.iter().filter(|b| b.tracking_pixel).count();
    let summary = match (count, pixels) {
        (0, _) => "This message refers to no remote content.".to_owned(),
        (_, 0) => format!("Blocked remote content: {count}. Nothing was loaded."),
        _ => format!(
            "Blocked remote content: {count}, of which tracking pixels: {pixels}. Nothing was \
             loaded."
        ),
    };
    let blocked = reading
        .blocked
        .into_iter()
        .map(|b| {
            view! {
                <li>
                    {b.tracking_pixel
                        .then(|| view! { <span class="label pixel">"Tracking pixel"</span> })}
                    <span class="label">{b.kind}</span>
                    <code class="url">{b.url}</code>
                    <span class="why">{b.why}</span>
                </li>
            }
        })
        .collect_view();
    let omitted = (reading.omitted > 0).then(|| {
        view! { <li>{format!("and {} more, blocked and not listed", reading.omitted)}</li> }
    });
    let links = (!reading.links.is_empty()).then(|| {
        let links = reading
            .links
            .into_iter()
            .map(|l| {
                let href = l.url.clone();
                view! {
                    <li>
                        {l.tracker
                            .map(|v| view! { <span class="label pixel">"Tracks clicks: " {v}</span> })}
                        <a class="url" href=href target="_blank" rel="noopener noreferrer">
                            {l.url}
                        </a>
                    </li>
                }
            })
            .collect_view();
        view! {
            <details class="links">
                <summary>"Links in this message (check the address before opening)"</summary>
                <ul>{links}</ul>
            </details>
        }
    });
    let notes = reading
        .notes
        .into_iter()
        .map(|n| view! { <p class="notice">{n}</p> })
        .collect_view();
    view! {
        <header>
            <h2 id="message-title" tabindex="-1" dir="auto">{subject}</h2>
            <dl>
                <dt>"From"</dt>
                <dd dir="auto">{reading.from}</dd>
                <dt>"To"</dt>
                <dd dir="auto">{reading.to}</dd>
                <dt>"Delivered to"</dt>
                <dd>{email.delivered_to}</dd>
                <dt>"Received"</dt>
                <dd>{glue::local_time(&email.received_at)}</dd>
                <dt>"Checks"</dt>
                <dd>{auth}</dd>
            </dl>
        </header>
        <section class="remote" aria-label="Remote content">
            <p id="blocked-summary">{summary}</p>
            <ul id="blocked" class:hidden={count == 0}>{blocked} {omitted}</ul>
        </section>
        {notes}
        // `sandbox` is empty: no scripts, forms, popups, navigation or origin. It
        // stands before `srcdoc`, so that it is set when the content loads.
        <iframe
            id="message-frame"
            title="Message body"
            sandbox=""
            referrerpolicy="no-referrer"
            srcdoc=reading.frame
        ></iframe>
        {links}
    }
}

/// The mail screen.
#[component]
pub fn Mail(ui: Ui, open: Arc<Open>) -> impl IntoView {
    let address = open.session.address.clone().unwrap_or_default();
    let trial = open.session.trial;
    let state = State {
        ui,
        open: StoredValue::new(open),
        mailboxes: RwSignal::new(Vec::new()),
        mailbox: RwSignal::new(None),
        items: RwSignal::new(Vec::new()),
        total: RwSignal::new(0),
        loading: RwSignal::new(false),
        selected: RwSignal::new(None),
        pane: RwSignal::new(Pane::Empty),
        asked: RwSignal::new(0),
    };
    refresh(state, 0);
    view! {
        <div class="app">
            <header class="top">
                <img src="/icon.svg" alt="" width="28" height="28"/>
                <h1>"OpenWorkplace"</h1>
                <span id="address" class="address">{address}</span>
                <span class="spacer"></span>
                {trial.then(|| view! {
                    <button id="sample" type="button" on:click=move |_| send_sample(state)>
                        "Send me a sample message"
                    </button>
                })}
                <button id="refresh" type="button" on:click=move |_| refresh(state, 0)>
                    "Refresh"
                </button>
                <button id="sign-out" type="button" on:click=move |_| sign_out(ui)>
                    "Sign out"
                </button>
            </header>
            <div class="panes">
                {mailbox_list(state)}
                {message_list(state)}
                <main class="reader">
                    {move || match state.pane.get() {
                        Pane::Empty => view! { <p class="empty">"Choose a message to read it."</p> }
                            .into_any(),
                        Pane::Opening => view! { <p class="empty" role="status">"Decrypting…"</p> }
                            .into_any(),
                        Pane::Shown(shown_message) => {
                            let (email, reading) = *shown_message;
                            shown(email, reading).into_any()
                        }
                        Pane::Unreadable(why) => view! {
                            <h2 id="message-title" tabindex="-1">"Sealed message"</h2>
                            <p class="notice" role="alert">{why}</p>
                        }
                        .into_any(),
                    }}
                </main>
            </div>
        </div>
    }
}
