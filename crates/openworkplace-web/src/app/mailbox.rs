//! The mail: mailboxes, the list of one, and one message or the draft.

use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use openworkplace_types::AccountId;
use openworkplace_types::drafts::DraftRecord;
use openworkplace_types::sharing::Keyring;
use openworkplace_types::vault::ExchangeKey;

use super::shared::{self, Trouble};
use super::{Ui, compose, files, glue, http, panel, sign_out};
use crate::api::{self, Account, Email, Failure, Identity, Mailbox, Sending, Submission};
use crate::compose::Attached;
use crate::delivery;
use crate::draft::Kind;
use crate::drafts::{self, Listed};
use crate::keys::{self, Shortcut};
use crate::mail::{self, Reading, RowText, Unreadable};
use crate::team::{self, MailboxState};

/// The preference that turns keyboard shortcuts off.
const SHORTCUTS: &str = "shortcuts";
/// How many pages of the Inbox are searched for a delivery report.
const REPORT_PAGES: usize = 5;
/// The longest wait between looks at mail still on its way, in milliseconds.
const SLOWEST_POLL: u32 = 30_000;

/// Everything needed to read the account's mail on this browser.
pub struct Open {
    /// The signed-in, device-bound session.
    pub session: api::Session,
    /// Where JMAP is.
    pub jmap: api::JmapSession,
    /// This browser's receive keys, newest first.
    pub keys: Vec<ExchangeKey>,
    /// This browser's device key, which signs changes to sharing.
    pub signer: kith_core::keys::LocalSigner,
}

/// A row of the list.
#[derive(Clone)]
struct Item {
    email: Email,
    text: Result<RowText, Unreadable>,
}

/// A row of the saved drafts.
type SavedDraft = (Listed, Result<DraftRecord, &'static str>);

/// What the reading pane holds.
#[derive(Clone)]
pub enum Pane {
    Empty,
    Compose,
    Opening,
    Shown(Box<(Email, Reading)>),
    Unreadable(String),
    /// The shared mailboxes screen.
    Sharing,
}

#[derive(Clone, Copy)]
pub struct State {
    pub ui: Ui,
    pub open: StoredValue<Arc<Open>>,
    mailboxes: RwSignal<Vec<(Mailbox, bool)>>,
    mailbox: RwSignal<Option<String>>,
    items: RwSignal<Vec<Item>>,
    total: RwSignal<usize>,
    /// The saved drafts, while the Drafts mailbox is listed.
    drafts: RwSignal<Vec<SavedDraft>>,
    loading: RwSignal<bool>,
    pub selected: RwSignal<Option<String>>,
    pub pane: RwSignal<Pane>,
    /// One more for every list load, so that a slow answer does not replace a newer one.
    asked: RwSignal<u64>,
    /// The accounts the session has now.
    pub accounts: RwSignal<Vec<Account>>,
    /// The one whose mail is listed.
    pub current: RwSignal<AccountId>,
    /// The keys of shared mailboxes this browser holds.
    pub keyring: StoredValue<Keyring>,
    /// The state of the shared mailbox listed.
    shared_state: RwSignal<Option<(MailboxState, bool)>>,
    /// Devices waiting for keys this session may send.
    pub waiting: RwSignal<usize>,
    /// The shared mailboxes screen.
    pub panel: panel::Panel,
    /// The addresses to send from, in every account.
    pub identities: RwSignal<Vec<Identity>>,
    /// A draft kept across a new sign-in has not been shown again yet.
    resume: StoredValue<bool>,
    /// What became of what it sent.
    submissions: RwSignal<Vec<Submission>>,
    /// Whether something is watching mail still on its way.
    polling: RwSignal<bool>,
    /// Whether keyboard shortcuts act.
    pub shortcuts: RwSignal<bool>,
    /// What the compose screen says.
    pub notes: compose::Notes,
    /// The files screen.
    pub files: files::Files,
}

impl State {
    /// The session's own account.
    pub fn account(self) -> AccountId {
        self.open.with_value(|o| o.session.account_id)
    }

    /// How `account` sends, if something may be sent from it.
    pub fn sending(self, account: AccountId) -> Option<Sending> {
        self.accounts.with_untracked(|all| {
            all.iter()
                .find(|a| a.id == account)
                .and_then(|a| a.sending.clone())
        })
    }
}

async fn call(open: &Open, calls: Vec<serde_json::Value>) -> Result<serde_json::Value, Failure> {
    let request = api::jmap_request(calls.into());
    http::post(&open.jmap.api_url, Some(&request)).await
}

/// Read the session's accounts again: grants come and go.
pub async fn refresh_accounts(state: State) -> Result<(), Failure> {
    let Some(open) = state.open.try_get_value() else {
        return Ok(());
    };
    let jmap: api::JmapSession =
        api::shape(http::get("/.well-known/jmap").await?, "the JMAP session")?;
    let accounts = jmap.check(&glue::origin())?.listed();
    let own = open.session.account_id;
    let Some(current) = state.current.try_get_untracked() else {
        return Ok(());
    };
    if current != own && !accounts.iter().any(|a| a.id == current && a.read) {
        let name = state
            .accounts
            .try_with_untracked(|all| all.iter().find(|a| a.id == current).map(|a| a.name.clone()));
        state.ui.alert.set(Some(format!(
            "You no longer have access to {}. What you downloaded stays with you; new mail \
             is not sealed to you.",
            name.flatten().unwrap_or_else(|| "that mailbox".to_owned())
        )));
        switch(state, own);
    }
    if state
        .accounts
        .try_with_untracked(|old| *old != accounts)
        .unwrap_or(false)
    {
        let _ = state.accounts.try_set(accounts);
    }
    Ok(())
}

/// What every account that may be sent from lets this session send as.
async fn load_identities(state: State) -> Result<(), Failure> {
    let Some(open) = state.open.try_get_value() else {
        return Ok(());
    };
    let senders: Vec<Account> = state
        .accounts
        .try_with_untracked(|all| {
            all.iter()
                .filter(|a| a.sending.is_some())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let mut listed = Vec::new();
    if !senders.is_empty() {
        let calls: Vec<_> = senders
            .iter()
            .enumerate()
            .map(|(i, a)| api::identity_call(a.id, &format!("i{i}")))
            .collect();
        let request = api::submission_request(calls.into());
        let answer = http::post(&open.jmap.api_url, Some(&request)).await?;
        for (i, account) in senders.iter().enumerate() {
            let found = api::list(&answer, &format!("i{i}"), "Identity/get", "the identities");
            match found {
                Ok(found) => listed.push((account.id, account.own, found)),
                // Access to another account may end between the two requests.
                Err(_) if !account.own => {}
                Err(e) => return Err(e),
            }
        }
    }
    let own = open.session.address.clone().unwrap_or_default();
    let found = team::senders(&own, listed);
    if state
        .identities
        .try_with_untracked(|old| *old != found)
        .unwrap_or(false)
    {
        let _ = state.identities.try_set(found);
    }
    // A draft kept across a new sign-in is shown again.
    if state.resume.try_get_value() == Some(true) {
        state.resume.set_value(false);
        if state.ui.draft.with_untracked(Option::is_some) {
            compose::resume(state);
        }
    }
    Ok(())
}

/// For a shared mailbox: take new keys, and look at its state.
async fn load_shared(state: State, account: AccountId) -> Result<(), Trouble> {
    for why in shared::sync_keys(state).await? {
        let _ = state.ui.alert.try_set(Some(why));
    }
    let now = shared::mailbox_state(account).await?;
    let steward = now.steward;
    let contradicted = state
        .keyring
        .try_with_value(|ring| now.inbound.iter().any(|p| ring.contradicts(&p.record)));
    if contradicted == Some(true) {
        let _ = state.ui.alert.try_set(Some(
            "Warning: a published key of this mailbox is not the one its members hold. New \
             mail may be sealed to someone else. Tell your administrator."
                .to_owned(),
        ));
    }
    if state.current.try_get_untracked() == Some(account) {
        let _ = state.shared_state.try_set(Some((now, steward)));
    }
    Ok(())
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

    if position == 0 {
        refresh_accounts(state).await?;
        load_identities(state).await?;
        count_waiting(state);
    }
    let Some(account) = state.current.try_get_untracked() else {
        return Ok(());
    };
    // A device limited to some mailboxes has no mail of its own.
    let readable = state
        .accounts
        .try_with_untracked(|all| all.iter().any(|a| a.id == account && a.read))
        .unwrap_or(false);
    if !readable || !latest() {
        return Ok(());
    }
    if account != open.session.account_id {
        // Trouble with the keys does not hide the list: its rows say what they lack.
        if let Err(e) = load_shared(state, account).await {
            panel_trouble(state, e);
        }
    }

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
    load_drafts(state).await?;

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
    let new: Vec<Item> = emails
        .into_iter()
        .map(|email| Item {
            text: row_text(state, &open, account, &email),
            email,
        })
        .collect();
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

/// Whether the list shown is the account's own Drafts.
fn listing_drafts(state: State) -> bool {
    let Some(open) = state.open.try_get_value() else {
        return false;
    };
    let selected = state.mailbox.try_get_untracked().flatten();
    state.current.try_get_untracked() == Some(open.session.account_id)
        && state
            .mailboxes
            .try_with_untracked(|all| {
                all.iter().any(|(m, _)| {
                    Some(&m.id) == selected.as_ref() && m.role.as_deref() == Some("drafts")
                })
            })
            .unwrap_or(false)
}

/// The saved drafts, if their mailbox is the one listed.
async fn load_drafts(state: State) -> Result<(), Failure> {
    if !listing_drafts(state) {
        return Ok(());
    }
    let Some(open) = state.open.try_get_value() else {
        return Ok(());
    };
    let found = match http::get(drafts::URL).await {
        Ok(answer) => drafts::listed(answer)?,
        // A device limited to some mailboxes keeps none.
        Err(e) if e.code() == Some("device_scope") => Vec::new(),
        Err(e) => return Err(e),
    };
    let rows = found
        .into_iter()
        .map(|d| {
            let record = d.open(open.session.account_id, &open.keys);
            (d, record)
        })
        .collect();
    if listing_drafts(state) {
        let _ = state.drafts.try_set(rows);
    }
    Ok(())
}

/// A draft was saved or removed: show that, if drafts are listed.
pub fn drafts_changed(state: State) {
    spawn_local(async move {
        if let Err(e) = load_drafts(state).await {
            state.ui.failed("The drafts could not be listed", &e);
        }
    });
}

fn panel_trouble(state: State, trouble: Trouble) {
    match trouble {
        Trouble::Server(e) => state.ui.failed("The mailbox's keys could not be read", &e),
        Trouble::Here(why) => {
            let _ = state.ui.alert.try_set(Some(why));
        }
    }
}

/// The keys that open this email of `account`.
fn keys_of(
    state: State,
    open: &Open,
    account: AccountId,
    email: &Email,
) -> Result<Vec<ExchangeKey>, Unreadable> {
    state
        .keyring
        .try_with_value(|ring| team::mail_keys(account, &open.keys, ring, email))
        .unwrap_or(Err(Unreadable::Waiting))
}

fn row_text(
    state: State,
    open: &Open,
    account: AccountId,
    email: &Email,
) -> Result<RowText, Unreadable> {
    mail::row(account, &keys_of(state, open, account, email)?, email)
}

/// How many devices wait for keys this session could send, for the button's label.
fn count_waiting(state: State) {
    let anything = state
        .accounts
        .try_with_untracked(|all| all.iter().any(Account::shared));
    if anything != Some(true) {
        let _ = state.waiting.try_set(0);
        return;
    }
    spawn_local(async move {
        // Only a hint: the screen itself reports what goes wrong.
        if let Ok(listed) = shared::pending().await {
            // Shared folders wait on the Files screen.
            let mine = state.accounts.try_with_untracked(|all| {
                listed
                    .pending
                    .iter()
                    .filter(|p| all.iter().any(|a| a.id == p.account_id && a.shared()))
                    .count()
            });
            let _ = state.waiting.try_set(mine.unwrap_or(0));
        }
    });
}

/// What became of the newest mail sent, from every account one sends from.
async fn load_submissions(state: State) -> Result<(), Failure> {
    let Some(open) = state.open.try_get_value() else {
        return Ok(());
    };
    let senders: Vec<AccountId> = state
        .accounts
        .try_with_untracked(|all| {
            all.iter()
                .filter(|a| a.sending.is_some())
                .map(|a| a.id)
                .collect()
        })
        .unwrap_or_default();
    if senders.is_empty() {
        return Ok(());
    }
    let calls: Vec<_> = senders
        .iter()
        .enumerate()
        .map(|(i, account)| api::submissions_call(*account, &format!("e{i}")))
        .collect();
    let request = api::submission_request(calls.into());
    let answer = http::post(&open.jmap.api_url, Some(&request)).await?;
    let mut found: Vec<Submission> = Vec::new();
    for (i, account) in senders.iter().enumerate() {
        let id = format!("e{i}");
        match api::list(&answer, &id, "EmailSubmission/get", "the submissions") {
            Ok(list) => found.extend(list),
            Err(_) if *account != open.session.account_id => {}
            Err(e) => return Err(e),
        }
    }
    if state
        .submissions
        .try_with_untracked(|old| *old != found)
        .unwrap_or(false)
    {
        let _ = state.submissions.try_set(found);
    }
    Ok(())
}

fn unsettled(state: State) -> bool {
    state
        .submissions
        .try_with_untracked(|all| all.iter().any(delivery::unsettled))
        .unwrap_or(false)
}

/// Look again, less and less often, while mail is still on its way: there is no push.
fn watch(state: State) {
    if state.polling.try_get_untracked() != Some(false) || !unsettled(state) {
        return;
    }
    let _ = state.polling.try_set(true);
    spawn_local(async move {
        let mut wait = 1000;
        loop {
            glue::sleep(wait).await;
            let Some(before) = state.submissions.try_get_untracked() else {
                return;
            };
            // A request that did not arrive is tried again; a session or device that
            // ended is not.
            if let Err(e) = load_submissions(state).await
                && (e.status() == Some(401) || e.code() == Some("device_not_active"))
            {
                state.ui.failed("The delivery status could not be read", &e);
                return;
            }
            // A change may have filed a bounce, or a local copy.
            let changed = state.submissions.try_get_untracked() != Some(before);
            let first_page = state.items.try_with_untracked(|i| i.len() <= api::PAGE);
            if changed && first_page == Some(true) {
                refresh(state, 0);
            }
            if !unsettled(state) {
                break;
            }
            wait = (wait * 2).min(SLOWEST_POLL);
        }
        let _ = state.polling.try_set(false);
    });
}

/// After a message was accepted: list it, and watch it.
pub fn sent(state: State) {
    spawn_local(async move {
        if let Err(e) = load_submissions(state).await {
            state.ui.failed("The delivery status could not be read", &e);
        }
        refresh(state, 0);
        watch(state);
    });
}

/// Find a delivery report in the Inbox by its blob id, and open it.
fn open_report(state: State, blob: String) {
    let Some(open) = state.open.try_get_value() else {
        return;
    };
    let inbox = state.mailboxes.with_untracked(|all| {
        all.iter()
            .find(|(m, _)| m.role.as_deref() == Some("inbox"))
            .map(|(m, _)| m.id.clone())
    });
    let Some(inbox) = inbox else {
        return;
    };
    let account = state.current.get_untracked();
    spawn_local(async move {
        for page in 0..REPORT_PAGES {
            let calls = api::list_calls(account, &inbox, page * api::PAGE);
            let found = call(&open, calls.into())
                .await
                .and_then(|a| api::list::<Email>(&a, "g", "Email/get", "the messages"));
            let emails = match found {
                Ok(emails) => emails,
                Err(e) => return state.ui.failed("The report could not be looked for", &e),
            };
            let end = emails.len() < api::PAGE;
            if let Some(email) = emails.into_iter().find(|e| e.blob_id.to_string() == blob) {
                return read(state, email);
            }
            if end {
                break;
            }
        }
        state.ui.alert.set(Some(
            "The delivery report is not among the newest messages of the Inbox.".to_owned(),
        ));
    });
}

pub fn refresh(state: State, position: usize) {
    let _ = state.loading.try_set(true);
    spawn_local(async move {
        let done = load(state, position).await;
        let _ = state.loading.try_set(false);
        if let Err(e) = done {
            state.ui.failed("The mail could not be listed", &e);
            return;
        }
        if let Err(e) = load_submissions(state).await {
            state.ui.failed("The delivery status could not be read", &e);
            return;
        }
        watch(state);
    });
}

fn choose(state: State, mailbox: String) {
    state.mailbox.set(Some(mailbox));
    clear_list(state);
    refresh(state, 0);
}

fn clear_list(state: State) {
    state.items.set(Vec::new());
    state.total.set(0);
    state.drafts.set(Vec::new());
    state.selected.set(None);
    if !state.pane.with_untracked(|p| matches!(p, Pane::Compose)) {
        state.pane.set(Pane::Empty);
    }
}

/// Show another account's mail, without loading it yet.
fn switch(state: State, account: AccountId) {
    state.current.set(account);
    state.mailbox.set(None);
    state.mailboxes.set(Vec::new());
    state.shared_state.set(None);
    clear_list(state);
}

/// Show another account's mail.
pub fn choose_account(state: State, account: AccountId) {
    switch(state, account);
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
    let account = state.current.get_untracked();
    spawn_local(async move {
        let keys = keys_of(state, &open, account, &email);
        // Nothing to download if no key of this browser has the wraps.
        let result = match keys.and_then(|k| mail::row(account, &k, &email).map(|_| k)) {
            Err(why) => Ok(Err(why)),
            Ok(keys) => {
                let url = open.jmap.download(account, &email.blob_id);
                http::download(&url)
                    .await
                    .map(|raw| mail::read(account, &keys, &email, &raw))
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

/// The accounts, when there is more than one to read.
fn account_list(state: State) -> impl IntoView {
    move || {
        let readable: Vec<Account> = state
            .accounts
            .with(|all| all.iter().filter(|a| a.read).cloned().collect());
        (readable.iter().any(|a| !a.own)).then(|| {
            let rows = readable
                .into_iter()
                .map(|a| {
                    let id = a.id;
                    let current = move || (state.current.get() == id).then_some("true");
                    view! {
                        <li>
                            <button
                                type="button"
                                aria-current=current
                                on:click=move |_| choose_account(state, id)
                            >
                                <span class="name">{a.name}</span>
                                <span class="count">{if a.own { "you" } else { "shared" }}</span>
                            </button>
                        </li>
                    }
                })
                .collect_view();
            view! {
                <nav class="accounts" aria-label="Accounts">
                    <ul>{rows}</ul>
                </nav>
            }
        })
    }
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
                            // One's own drafts are no `Email`s the server counts: their
                            // number is known while they are listed.
                            let drafts = m.role.as_deref() == Some("drafts")
                                && state.current.get_untracked() == state.account();
                            let listed = m.id.clone();
                            let count = move || {
                                if !drafts {
                                    return Some(m.total_emails.to_string());
                                }
                                (state.mailbox.get().as_deref() == Some(listed.as_str()))
                                    .then(|| state.drafts.with(Vec::len).to_string())
                            };
                            view! {
                                <li class:inner=inner>
                                    <button
                                        type="button"
                                        aria-current=current
                                        on:click=move |_| choose(state, id.clone())
                                    >
                                        <span class="name">{m.name}</span>
                                        <span class="count">{count}</span>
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
    // In Sent, who it went to says more than who sent it.
    let sent = state.mailboxes.with_untracked(|all| {
        let chosen = state.mailbox.get_untracked();
        all.iter()
            .any(|(m, _)| Some(&m.id) == chosen.as_ref() && m.role.as_deref() == Some("sent"))
    });
    let (from, subject, preview) = match item.text {
        Ok(text) => (
            if sent && !text.to.is_empty() {
                format!("To: {}", text.to)
            } else {
                text.from
            },
            if text.subject.is_empty() {
                "(no subject)".to_owned()
            } else {
                text.subject
            },
            text.preview,
        ),
        Err(why @ (Unreadable::NoKey | Unreadable::BeforeAccess | Unreadable::Waiting)) => (
            "Sealed message".to_owned(),
            match why {
                Unreadable::BeforeAccess => "Sent before your access",
                Unreadable::Waiting => "Waiting for the key",
                _ => "Cannot be read on this device",
            }
            .to_owned(),
            String::new(),
        ),
        Err(e) => ("Sealed message".to_owned(), e.to_string(), String::new()),
    };
    let email = item.email;
    let (id, blob) = (email.id.clone(), email.blob_id.to_string());
    let badge =
        move || {
            state.submissions.with(|all| {
            if let Some(s) = all.iter().find(|s| s.email_id == id) {
                let s = delivery::overall(s);
                Some(view! { <span class="label delivery" class:pixel=s.bad()>{s.label()}</span> }
                    .into_any())
            } else if all.iter().any(|s| s.dsn_blob_ids.contains(&blob)) {
                Some(view! { <span class="label report">"Delivery report"</span> }.into_any())
            } else {
                None
            }
        })
        };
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
                {badge}
            </button>
        </li>
    }
}

fn draft_row(state: State, (listed, record): SavedDraft) -> impl IntoView {
    let when = glue::local_time_of(listed.saved);
    match record {
        Ok(record) => {
            let to = if record.to.is_empty() {
                "(no recipient yet)".to_owned()
            } else {
                mail::line(&record.to)
            };
            let subject = if record.subject.is_empty() {
                "(no subject)".to_owned()
            } else {
                mail::line(&record.subject)
            };
            let preview = mail::line(
                record
                    .body
                    .trim_start()
                    .chars()
                    .take(200)
                    .collect::<String>()
                    .as_str(),
            );
            let files = record.attachments.len();
            view! {
                <li>
                    <button
                        type="button"
                        class="row draft"
                        on:click=move |_| compose::open_saved(state, listed.clone())
                    >
                        <span class="from" dir="auto">{to}</span>
                        <span class="when">{when}</span>
                        <span class="subject" dir="auto">{subject}</span>
                        <span class="preview" dir="auto">{preview}</span>
                        {(files > 0).then(|| view! {
                            <span class="label">"Attachments: " {files}</span>
                        })}
                    </button>
                </li>
            }
            .into_any()
        }
        Err(why) => {
            let (id, revision) = (listed.id, listed.revision);
            view! {
                <li class="sealed-draft">
                    <p class="notice">{why} " Saved " {when} "."</p>
                    <button
                        type="button"
                        class="quiet"
                        on:click=move |_| compose::remove_saved(state, id, revision)
                    >
                        "Delete this draft"
                    </button>
                </li>
            }
            .into_any()
        }
    }
}

fn message_list(state: State) -> impl IntoView {
    let empty = move || {
        (state.items.with(Vec::is_empty) && state.drafts.with(Vec::is_empty)).then(|| {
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
            {move || {
                state.shared_state.get().map(|(now, steward)| {
                    panel::key_notice(state, now.account_id, &now, steward)
                })
            }}
            <p class="empty">{empty}</p>
            <ul id="drafts">
                {move || {
                    state.drafts.get().into_iter().map(|d| draft_row(state, d)).collect_view()
                }}
            </ul>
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

/// What became of a message the account sent.
fn delivery_view(state: State, email: String) -> impl IntoView {
    move || {
        let submission = state
            .submissions
            .with(|all| all.iter().find(|s| s.email_id == email).cloned())?;
        let lines = delivery::lines(&submission)
            .into_iter()
            .map(|l| {
                let next = l.next_attempt.as_deref().map(|at| {
                    format!(
                        "Attempts: {}. Next one: {}.",
                        l.attempts,
                        glue::local_time(at)
                    )
                });
                view! {
                    <li data-state=l.state.label()>
                        <span class="label" class:pixel=l.state.bad()>{l.state.label()}</span>
                        <code class="url">{l.address}</code>
                        <span class="why">{l.state.meaning()} " " {next}</span>
                        <span class="why">{mail::line(&l.reply)}</span>
                        {l.cleartext.then(|| view! {
                            <span class="label pixel">"Sent without encryption"</span>
                        })}
                    </li>
                }
            })
            .collect_view();
        let reports = submission
            .dsn_blob_ids
            .into_iter()
            .enumerate()
            .map(|(i, blob)| {
                view! {
                    <button
                        type="button"
                        class="show-report"
                        on:click=move |_| open_report(state, blob.clone())
                    >
                        "Show delivery report " {i + 1}
                    </button>
                }
            })
            .collect_view();
        Some(view! {
            <section class="remote" id="delivery" aria-label="Delivery" aria-live="polite">
                <p>"Delivery"</p>
                <ul>{lines}</ul>
                {reports}
            </section>
        })
    }
}

fn actions(state: State) -> impl IntoView {
    let button = move |id: &'static str, key: &'static str, kind: Kind| {
        view! {
            <button
                id=id
                type="button"
                aria-keyshortcuts=move || state.shortcuts.get().then_some(key)
                on:click=move |_| compose::answer(state, kind)
            >
                {match kind {
                    Kind::ReplyAll => "Reply all",
                    kind => kind.title(),
                }}
            </button>
        }
    };
    move || {
        (!state.identities.with(Vec::is_empty)).then(|| {
            view! {
                <div class="actions" role="group" aria-label="Answer">
                    {button("reply", "r", Kind::Reply)}
                    {button("reply-all", "a", Kind::ReplyAll)}
                    {button("forward", "f", Kind::Forward)}
                </div>
            }
        })
    }
}

/// The files a message carries, each to be saved.
fn attachment_list(files: Vec<Attached>) -> impl IntoView {
    (!files.is_empty()).then(|| {
        let rows = files
            .into_iter()
            .map(|file| {
                let size = crate::files::size(file.size);
                let name = file.name.clone();
                view! {
                    <li>
                        <span class="url" dir="auto">{name}</span>
                        <span class="why">{size}</span>
                        <button
                            type="button"
                            class="save-attachment"
                            aria-label=format!("Download {}", file.name)
                            on:click=move |_| {
                                if let Some(data) = &file.data {
                                    let pieces = glue::new_pieces();
                                    glue::add_piece(&pieces, data);
                                    glue::save_file(&pieces, &file.name);
                                }
                            }
                        >
                            "Download"
                        </button>
                    </li>
                }
            })
            .collect_view();
        view! {
            <section class="remote" id="attachments" aria-label="Attachments">
                <p>"Attachments (check who sent a file before opening it)"</p>
                <ul class="attachments">{rows}</ul>
            </section>
        }
    })
}

fn shown(state: State, email: Email, reading: Reading) -> impl IntoView {
    let delivery = delivery_view(state, email.id.clone());
    let blob = email.blob_id.to_string();
    let report = move || {
        state
            .submissions
            .with(|all| all.iter().any(|s| s.dsn_blob_ids.contains(&blob)))
            .then(|| {
                view! {
                    <p id="delivery-report" class="notice">
                        "A delivery report about a message you sent."
                    </p>
                }
            })
    };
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
                {(!reading.cc.is_empty()).then(|| view! {
                    <dt>"Cc"</dt>
                    <dd dir="auto">{reading.cc}</dd>
                })}
                <dt>"Delivered to"</dt>
                <dd>{email.delivered_to}</dd>
                <dt>"Received"</dt>
                <dd>{glue::local_time(&email.received_at)}</dd>
                <dt>"Checks"</dt>
                <dd>{auth}</dd>
            </dl>
        </header>
        {actions(state)}
        {delivery}
        {report}
        <section class="remote" aria-label="Remote content">
            <p id="blocked-summary">{summary}</p>
            <ul id="blocked" class:hidden={count == 0}>{blocked} {omitted}</ul>
        </section>
        {notes}
        {attachment_list(reading.attachments)}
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

/// Sign out, unless that would lose a draft.
fn leave(state: State) {
    let ui = state.ui;
    spawn_local(async move {
        if !compose::flush(state).await {
            compose::resume(state);
            ui.alert.set(Some(
                "You have an unsent draft that is not saved. Send or discard it before \
                 signing out."
                    .to_owned(),
            ));
            return;
        }
        ui.draft.set(None);
        sign_out(ui);
    });
}

/// Do what a key asks, and say whether it did.
fn pressed(state: State, key: keys::Key<'_>) -> bool {
    let Some(enabled) = state.shortcuts.try_get_untracked() else {
        return false;
    };
    let Some(shortcut) = keys::shortcut(key, enabled) else {
        return false;
    };
    // The keys are the mail's.
    if state.files.open.get_untracked() {
        return false;
    }
    let composing = state.pane.with_untracked(|p| matches!(p, Pane::Compose));
    let reading = state.pane.with_untracked(|p| matches!(p, Pane::Shown(_)));
    let can_send = !state.identities.with_untracked(Vec::is_empty);
    match shortcut {
        Shortcut::Send if composing => compose::send(state),
        Shortcut::Compose if can_send && !composing => compose::new_message(state),
        Shortcut::Reply if reading => compose::answer(state, Kind::Reply),
        Shortcut::ReplyAll if reading => compose::answer(state, Kind::ReplyAll),
        Shortcut::Forward if reading => compose::answer(state, Kind::Forward),
        _ => return false,
    }
    true
}

fn shortcut_help(state: State) -> impl IntoView {
    let keys = keys::HELP
        .iter()
        .map(|(key, what)| view! { <dt><kbd>{*key}</kbd></dt><dd>{*what}</dd> })
        .collect_view();
    view! {
        <details class="shortcuts">
            <summary>"Shortcuts"</summary>
            <div>
                <label>
                    <input
                        id="shortcuts-on"
                        type="checkbox"
                        prop:checked=move || state.shortcuts.get()
                        on:change=move |e| {
                            let on = event_target_checked(&e);
                            state.shortcuts.set(on);
                            glue::set_preference(SHORTCUTS, if on { "on" } else { "off" });
                        }
                    />
                    " Use keyboard shortcuts"
                </label>
                <dl>{keys}</dl>
                <p class="small">"Single keys do nothing while you type."</p>
            </div>
        </details>
    }
}

/// The mail screen.
#[component]
pub fn Mail(ui: Ui, open: Arc<Open>) -> impl IntoView {
    let address = open.session.address.clone().unwrap_or_default();
    let trial = open.session.trial;
    let account = open.session.account_id;
    let accounts = open.jmap.listed();
    // A draft of another account is never shown.
    if ui
        .draft
        .with_untracked(|w| w.as_ref().is_some_and(|w| w.account != account))
    {
        ui.draft.set(None);
    }
    let state = State {
        ui,
        open: StoredValue::new(open),
        mailboxes: RwSignal::new(Vec::new()),
        mailbox: RwSignal::new(None),
        items: RwSignal::new(Vec::new()),
        total: RwSignal::new(0),
        drafts: RwSignal::new(Vec::new()),
        loading: RwSignal::new(false),
        selected: RwSignal::new(None),
        pane: RwSignal::new(Pane::Empty),
        asked: RwSignal::new(0),
        accounts: RwSignal::new(accounts),
        current: RwSignal::new(account),
        keyring: StoredValue::new(Keyring::default()),
        shared_state: RwSignal::new(None),
        waiting: RwSignal::new(0),
        panel: panel::Panel::new(),
        identities: RwSignal::new(Vec::new()),
        resume: StoredValue::new(true),
        submissions: RwSignal::new(Vec::new()),
        polling: RwSignal::new(false),
        shortcuts: RwSignal::new(glue::preference(SHORTCUTS).as_deref() != Some("off")),
        notes: compose::Notes::new(),
        files: files::Files::new(),
    };
    refresh(state, 0);
    let listening = StoredValue::new_local(Some(glue::listen_keys(
        move |key, command, alt, typing, held| {
            let key = keys::Key {
                key: &key,
                command,
                alt,
                typing,
                held,
            };
            pressed(state, key)
        },
    )));
    // The listener goes with the screen.
    on_cleanup(move || {
        let _ = listening.try_update_value(Option::take);
    });
    let can_send = move || !state.identities.with(Vec::is_empty);
    let filing = move || state.files.open.get();
    let resumable = move || {
        ui.draft.with(Option::is_some)
            && !state.pane.with(|p| matches!(p, Pane::Compose))
            && !state.files.open.get()
    };
    view! {
        <div class="app">
            <header class="top">
                <img src="/icon.svg" alt="" width="28" height="28"/>
                <h1>"OpenWorkplace"</h1>
                <span id="address" class="address">{address}</span>
                <span class="spacer"></span>
                <button
                    id="compose"
                    type="button"
                    class="primary"
                    class:hidden=move || !can_send() || filing()
                    aria-keyshortcuts=move || state.shortcuts.get().then_some("c")
                    on:click=move |_| compose::new_message(state)
                >
                    "Compose"
                </button>
                <button
                    id="resume-draft"
                    type="button"
                    class:hidden=move || !resumable()
                    on:click=move |_| compose::resume(state)
                >
                    "Continue draft"
                </button>
                <button
                    id="open-files"
                    type="button"
                    class:hidden=filing
                    on:click=move |_| files::show(state)
                >
                    "Files"
                </button>
                <button
                    id="open-mail"
                    type="button"
                    class:hidden=move || !filing()
                    on:click=move |_| files::hide(state)
                >
                    "Mail"
                </button>
                <button
                    id="open-sharing"
                    type="button"
                    class:hidden=filing
                    on:click=move |_| panel::show(state)
                >
                    "Shared mailboxes"
                    {move || {
                        let n = state.waiting.get();
                        (n > 0).then(|| view! { " " <span class="label">{n} " to do"</span> })
                    }}
                </button>
                {trial.then(|| view! {
                    <button
                        id="sample"
                        type="button"
                        class:hidden=filing
                        on:click=move |_| send_sample(state)
                    >
                        "Send me a sample message"
                    </button>
                })}
                <button
                    id="refresh"
                    type="button"
                    class:hidden=filing
                    on:click=move |_| refresh(state, 0)
                >
                    "Refresh"
                </button>
                {shortcut_help(state)}
                <button id="sign-out" type="button" on:click=move |_| leave(state)>
                    "Sign out"
                </button>
            </header>
            {move || filing().then(|| files::view(state))}
            <div class="panes" class:hidden=filing>
                <div class="side">
                    {account_list(state)}
                    {mailbox_list(state)}
                </div>
                {message_list(state)}
                <main class="reader">
                    {move || match state.pane.get() {
                        Pane::Empty => view! { <p class="empty">"Choose a message to read it."</p> }
                            .into_any(),
                        Pane::Compose => compose::view(state).into_any(),
                        Pane::Sharing => panel::view(state).into_any(),
                        Pane::Opening => view! { <p class="empty" role="status">"Decrypting…"</p> }
                            .into_any(),
                        Pane::Shown(shown_message) => {
                            let (email, reading) = *shown_message;
                            shown(state, email, reading).into_any()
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
