//! The "Shared mailboxes" screen: the organisation, creating a mailbox, who may read and
//! send, devices waiting for keys, and keys that are due.

use std::collections::BTreeMap;
use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use openworkplace_types::AccountId;
use openworkplace_types::shared::{identity_node, mailbox_node};
use openworkplace_types::sharing::{self, Granted, identity_fingerprint};

use super::mailbox::{self, State};
use super::shared::{self, NewMember, Trouble};
use super::{glue, http};
use crate::team::{self, MailboxState, OrgStatus};

/// Everything the screen shows, as last read.
struct Model {
    org: OrgStatus,
    cards: Vec<Card>,
    waiting: Vec<Waiting>,
    /// Addresses of other accounts one may send as without reading them.
    send_only: Vec<String>,
}

/// One shared mailbox.
#[derive(Clone)]
struct Card {
    account: AccountId,
    address: String,
    state: MailboxState,
    members: Vec<Member>,
    /// One may share it, by the verified log.
    steward: bool,
    /// One may say who sends as its address.
    delegates: bool,
    role: &'static str,
}

/// Someone the log names on a mailbox or its address.
#[derive(Clone)]
struct Member {
    did: String,
    address: Option<String>,
    /// None: they may only send.
    role: Option<&'static str>,
    send: &'static str,
    me: bool,
}

/// A device without the current key.
#[derive(Clone)]
struct Waiting {
    account: AccountId,
    mailbox: String,
    did: String,
    device: String,
    own: bool,
    who: Option<String>,
}

/// The screen's signals.
#[derive(Clone, Copy)]
pub struct Panel {
    model: RwSignal<Option<Arc<Model>>>,
    busy: RwSignal<bool>,
    problem: RwSignal<Option<String>>,
    /// Addresses found for identities, kept to ask the directory once.
    names: StoredValue<BTreeMap<String, String>>,
    /// One more for every load, so that a slow one does not replace a newer.
    asked: RwSignal<u64>,
}

impl Panel {
    pub fn new() -> Panel {
        Panel {
            model: RwSignal::new(None),
            busy: RwSignal::new(false),
            problem: RwSignal::new(None),
            names: StoredValue::new(BTreeMap::new()),
            asked: RwSignal::new(0),
        }
    }
}

/// Say what went wrong, here or, for the session, everywhere.
pub fn report(state: State, trouble: Trouble) {
    match trouble {
        Trouble::Server(e)
            if e.status() == Some(401)
                || matches!(e.code(), Some("device_not_active" | "device_not_bound")) =>
        {
            state.ui.failed("Sharing did not work", &e);
        }
        Trouble::Server(e) => {
            let _ = state.panel.problem.try_set(Some(team::explain(&e)));
        }
        Trouble::Here(why) => {
            let _ = state.panel.problem.try_set(Some(why));
        }
    }
}

async fn name_of(state: State, did: &str) -> Option<String> {
    if let Some(known) = state.panel.names.with_value(|n| n.get(did).cloned()) {
        return Some(known);
    }
    let found = shared::by_did(did).await.ok()?.address?;
    let _ = state
        .panel
        .names
        .try_update_value(|n| n.insert(did.to_owned(), found.clone()));
    Some(found)
}

async fn card(state: State, account: AccountId, org: &str) -> Result<Card, Trouble> {
    let Some(open) = state.open.try_get_value() else {
        return Err(Trouble::Here("The app is closing.".to_owned()));
    };
    let me = open.session.did.clone();
    let now = shared::mailbox_state(account).await?;
    let replica = shared::followed(state, org).await?;
    let at = glue::now();
    let node = mailbox_node(account);
    let address = now.address.clone().unwrap_or_default();
    let identity = address.parse().ok().map(|a| identity_node(&a));
    let reading = sharing::grants_on(&replica, &node, at);
    let sending: Vec<Granted> = identity
        .as_ref()
        .map(|n| sharing::grants_on(&replica, n, at))
        .unwrap_or_default();
    let mine = sharing::rights_of(&replica, &me, &node, at);
    let steward = mine.contains(sharing::SHARE);
    let delegates = identity.as_ref().is_some_and(|n| {
        sharing::rights_of(&replica, &me, n, at).contains(sharing::SHARE_IDENTITY)
    });
    let mut dids: Vec<String> = reading
        .iter()
        .chain(&sending)
        .map(|g| g.did.clone())
        .collect();
    dids.sort();
    dids.dedup();
    let mut members = Vec::new();
    for did in dids {
        let is_me = did == me;
        let name = if is_me {
            open.session.address.clone()
        } else if steward {
            name_of(state, &did).await
        } else {
            None
        };
        members.push(Member {
            role: reading.iter().find(|g| g.did == did).map(team::role_name),
            send: team::send_value(sending.iter().find(|g| g.did == did)),
            address: name,
            me: is_me,
            did,
        });
    }
    let role = members
        .iter()
        .find(|m| m.me)
        .and_then(|m| m.role)
        .unwrap_or("Viewer");
    Ok(Card {
        account,
        address,
        state: now,
        members,
        steward,
        delegates,
        role,
    })
}

async fn read(state: State) -> Result<Model, Trouble> {
    let org = crate::api::shape(http::get("/api/org").await?, "the organisation")?;
    mailbox::refresh_accounts(state).await?;
    let refused = shared::sync_keys(state).await?;
    if let Some(why) = refused.first() {
        let _ = state.panel.problem.try_set(Some(why.clone()));
    }
    let accounts = state.accounts.try_get_untracked().unwrap_or_default();
    let mut cards = Vec::new();
    for account in accounts.iter().filter(|a| a.shared()) {
        let org = account.org.clone().unwrap_or_default();
        cards.push(card(state, account.id, &org).await?);
    }
    let listed = shared::pending().await?;
    let mut waiting = Vec::new();
    // Shared folders wait on the Files screen.
    let of_mail =
        |p: &&team::PendingItem| accounts.iter().any(|a| a.id == p.account_id && a.shared());
    for item in listed
        .pending
        .iter()
        .filter(|p| !p.rekey_due)
        .filter(of_mail)
    {
        let mailbox = accounts
            .iter()
            .find(|a| a.id == item.account_id)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let who = if item.own {
            None
        } else {
            name_of(state, &item.did).await
        };
        waiting.push(Waiting {
            account: item.account_id,
            mailbox,
            did: item.did.clone(),
            device: item.device.clone(),
            own: item.own,
            who,
        });
    }
    let _ = state.waiting.try_set(waiting.len());
    Ok(Model {
        org,
        cards,
        waiting,
        send_only: accounts
            .iter()
            .filter(|a| !a.read && a.sending.is_some())
            .map(|a| a.name.clone())
            .collect(),
    })
}

/// Read everything the screen shows again.
pub async fn reload(state: State) {
    let Some(ticket) = state
        .panel
        .asked
        .try_get_untracked()
        .map(|n| n.wrapping_add(1))
    else {
        return;
    };
    let _ = state.panel.asked.try_set(ticket);
    let model = read(state).await;
    if state.panel.asked.try_get_untracked() != Some(ticket) {
        return;
    }
    match model {
        Ok(model) => {
            let _ = state.panel.model.try_set(Some(Arc::new(model)));
        }
        Err(e) => report(state, e),
    }
}

/// Show the screen.
pub fn show(state: State) {
    state.selected.set(None);
    state.panel.problem.set(None);
    state.panel.model.set(None);
    state.pane.set(mailbox::Pane::Sharing);
    glue::focus_later("sharing-title");
    spawn_local(async move { reload(state).await });
}

/// Do one change, then show how things are.
fn change<F>(state: State, doing: &'static str, work: F)
where
    F: std::future::Future<Output = Result<String, Trouble>> + 'static,
{
    let panel = state.panel;
    if panel.busy.get_untracked() {
        return;
    }
    panel.busy.set(true);
    panel.problem.set(None);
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
        reload(state).await;
        let _ = panel.busy.try_set(false);
        mailbox::refresh(state, 0);
        match news {
            Some(news) => {
                glue::focus_later("sharing-title");
                state.ui.announce(&news).await;
            }
            None => state.ui.status.set(String::new()),
        }
    });
}

/// Replace a mailbox's key, which a steward does when one is due.
pub fn replace_key(state: State, account: AccountId) {
    change(state, "Replacing the key…", async move {
        let left = shared::rekey(state, account, None).await?;
        Ok(replaced("The key was replaced.", &left))
    });
}

fn replaced(news: &str, left: &[String]) -> String {
    if left.is_empty() {
        news.to_owned()
    } else {
        format!(
            "{news} {} reader(s) have no usable device and are left waiting for it.",
            left.len()
        )
    }
}

fn options(list: &'static [(&'static str, &'static str)], chosen: &str) -> impl IntoView {
    let chosen = chosen.to_owned();
    list.iter()
        .map(|(value, label)| {
            let selected = *value == chosen;
            view! { <option value=*value selected=selected>{*label}</option> }
        })
        .collect_view()
}

fn organisation(state: State, org: &OrgStatus) -> impl IntoView + use<> {
    if let Some(info) = &org.org {
        let warning = info.warning.clone();
        let did = info.did.clone();
        return view! {
            <section class="box" aria-label="Organisation">
                <h3>"Your organisation"</h3>
                <p class="small">{warning}</p>
                <p class="small">{org.custody_notice.clone()}</p>
                <p class="url">{did}</p>
            </section>
        }
        .into_any();
    }
    if !org.may_create {
        return view! {
            <p class="small">
                "Your tenant has no organisation. Only an administrator can create one, which \
                 shared mailboxes need. Mailboxes others share with you show here all the same."
            </p>
        }
        .into_any();
    }
    let choice = RwSignal::new(String::new());
    let accepted = RwSignal::new(false);
    let choices = org
        .choices
        .iter()
        .map(|c| {
            let value = c.value.clone();
            let title = if c.value == "admins_only" {
                "Only our administrators hold the keys"
            } else {
                "CarterTech also keeps a recovery share"
            };
            view! {
                <label class="choice">
                    <input
                        type="radio"
                        name="recovery"
                        value=c.value.clone()
                        on:change=move |_| {
                            choice.set(value.clone());
                            accepted.set(false);
                        }
                    />
                    <span>
                        <strong>{title}</strong>
                        <span class="why">"Warning: " {c.warning.clone()}</span>
                    </span>
                </label>
            }
        })
        .collect_view();
    view! {
        <form class="box" id="org-create" on:submit=|e| e.prevent_default()>
            <h3>"Create your organisation"</h3>
            <p class="small">"Shared mailboxes belong to an organisation. Choose once."</p>
            <fieldset>
                <legend>"Who can recover the organisation's keys?"</legend>
                {choices}
            </fieldset>
            <p class="notice">{org.custody_notice.clone()}</p>
            <label class="choice">
                <input
                    id="org-accept"
                    type="checkbox"
                    prop:checked=move || accepted.get()
                    on:change=move |e| accepted.set(event_target_checked(&e))
                />
                <span>"I have read the warning of my choice and the notice above."</span>
            </label>
            <button
                id="org-submit"
                type="button"
                class="primary"
                disabled=move || !accepted.get() || choice.with(String::is_empty)
                on:click=move |_| {
                    let chosen = choice.get_untracked();
                    change(state, "Creating the organisation…", async move {
                        shared::create_org(&chosen).await?;
                        Ok("The organisation was created.".to_owned())
                    });
                }
            >
                "Create organisation"
            </button>
        </form>
    }
    .into_any()
}

fn new_mailbox(state: State) -> impl IntoView {
    let own_domain = state
        .open
        .with_value(|o| o.session.address.clone())
        .and_then(|a| a.rsplit_once('@').map(|(_, d)| d.to_owned()))
        .unwrap_or_default();
    let address = RwSignal::new(String::new());
    view! {
        <form class="box" id="new-shared" on:submit=|e| e.prevent_default()>
            <h3>"Create a shared mailbox"</h3>
            <label for="new-shared-address">
                "Its address (for example support@" {own_domain} ")"
            </label>
            <input
                id="new-shared-address"
                type="text"
                inputmode="email"
                autocomplete="off"
                autocapitalize="none"
                spellcheck="false"
                prop:value=move || address.get()
                on:input=move |e| address.set(event_target_value(&e))
            />
            <button
                id="new-shared-create"
                type="submit"
                class="primary"
                on:click=move |_| {
                    let asked = address.get_untracked().trim().to_owned();
                    if asked.is_empty() {
                        state.panel.problem.set(Some("Write the mailbox's address.".to_owned()));
                        return;
                    }
                    change(state, "Creating the mailbox and its key…", async move {
                        shared::create_mailbox(state, &asked).await?;
                        Ok(format!("{asked} is ready."))
                    });
                }
            >
                "Create mailbox"
            </button>
            <p class="small">"You become its manager, and its key is made in this browser."</p>
        </form>
    }
}

fn identity_line(did: &str) -> impl IntoView + use<> {
    view! {
        <span class="why">
            "Identity fingerprint " <code class="fingerprint">{identity_fingerprint(did)}</code>
        </span>
        <code class="url">{did.to_owned()}</code>
    }
}

fn member_row(state: State, card: &Card, member: Member) -> impl IntoView + use<> {
    let account = card.account;
    let name = member
        .address
        .clone()
        .unwrap_or_else(|| "Another person".to_owned());
    let role = member.role.unwrap_or("No reading access");
    let removing = RwSignal::new(false);
    let send = RwSignal::new(member.send.to_owned());
    let current = member.send;
    let may_remove = card.steward && !member.me && member.role.is_some();
    let delegates = card.delegates && !member.me;
    let did = member.did.clone();
    let sending = delegates.then(|| {
        let did = did.clone();
        let label = format!("Sending by {name}");
        view! {
            <div class="actions">
                <select
                    class="member-send"
                    aria-label=label
                    on:change=move |e| send.set(event_target_value(&e))
                >
                    {options(&team::SENDING, current)}
                </select>
                <button
                    type="button"
                    class="member-send-save"
                    disabled=move || send.with(|s| s == current)
                    on:click=move |_| {
                        let (did, rights) = (did.clone(), team::send_rights(&send.get_untracked()));
                        change(state, "Changing who may send…", async move {
                            shared::set_sending(state, account, &did, rights).await?;
                            Ok("Sending rights changed.".to_owned())
                        });
                    }
                >
                    "Save sending"
                </button>
            </div>
        }
    });
    let remove = may_remove.then(|| {
        let did = did.clone();
        let (full, only) = (did.clone(), did);
        let who = name.clone();
        let label = format!("Remove {name}");
        view! {
            <button
                type="button"
                class="member-remove"
                aria-label=label
                aria-expanded=move || removing.get().to_string()
                on:click=move |_| removing.update(|r| *r = !*r)
            >
                "Remove…"
            </button>
            <div class="confirm" class:hidden=move || !removing.get()>
                <p>
                    "Remove " {who} "? Their access ends at once. What they already downloaded, \
                     and the old keys, stay with them."
                </p>
                <div class="actions">
                    <button
                        type="button"
                        class="primary remove-rekey"
                        on:click=move |_| {
                            let did = full.clone();
                            change(state, "Removing and replacing the key…", async move {
                                let left = shared::rekey(state, account, Some(&did)).await?;
                                Ok(replaced("Removed, and the key was replaced.", &left))
                            });
                        }
                    >
                        "Remove and replace the key"
                    </button>
                    <button
                        type="button"
                        class="remove-only"
                        on:click=move |_| {
                            let did = only.clone();
                            change(state, "Removing access…", async move {
                                shared::revoke(state, account, &did).await?;
                                Ok("Access removed. A new key is due; mail waits until then."
                                    .to_owned())
                            });
                        }
                    >
                        "Remove access only (mail waits for a new key)"
                    </button>
                    <button type="button" on:click=move |_| removing.set(false)>"Keep"</button>
                </div>
            </div>
        }
    });
    let send_now = (!delegates && member.send != "none").then(|| {
        team::SENDING
            .iter()
            .find(|(v, _)| *v == member.send)
            .map(|(_, l)| view! { <span class="why">{*l}</span> })
    });
    view! {
        <li class="member" data-member=member.address.clone().unwrap_or_default()>
            <p>
                <strong>{name.clone()}</strong>
                {member.me.then_some(" (you)")}
                " " <span class="label">{role}</span>
            </p>
            {identity_line(&member.did)}
            {send_now}
            {sending}
            {remove}
        </li>
    }
}

/// Someone looked up, whose fingerprint is to be confirmed.
#[derive(Clone)]
struct Found {
    address: String,
    did: String,
}

fn add_member(state: State, card: &Card, admin: bool) -> impl IntoView + use<> {
    let account = card.account;
    let delegates = card.delegates;
    let address = RwSignal::new(String::new());
    let found = RwSignal::new(None::<Found>);
    let confirmed = RwSignal::new(false);
    let role = RwSignal::new("viewer".to_owned());
    let history = RwSignal::new("none".to_owned());
    let send = RwSignal::new("none".to_owned());
    let field = format!("add-address-{account}");
    let look_up = move |_| {
        let asked = address.get_untracked().trim().to_owned();
        if asked.is_empty() {
            state
                .panel
                .problem
                .set(Some("Write the person's address.".to_owned()));
            return;
        }
        state.panel.problem.set(None);
        confirmed.set(false);
        found.set(None);
        spawn_local(async move {
            let person = shared::by_address(&asked).await.and_then(|p| {
                sharing::verified_identity(&p.did, &p.key_log)?;
                Ok(p)
            });
            match person {
                Ok(p) => {
                    let _ = found.try_set(Some(Found {
                        address: asked,
                        did: p.did,
                    }));
                }
                Err(e) => report(state, e),
            }
        });
    };
    let person = move || {
        found.get().map(|p| {
            view! {
                <div class="found">
                    <p>
                        "The server says " <strong>{p.address.clone()}</strong> " is this identity. \
                         Compare the fingerprint with them, in person or by phone: they see it \
                         under Shared mailboxes."
                    </p>
                    {identity_line(&p.did)}
                    <label class="choice">
                        <input
                            type="checkbox"
                            class="confirm-fingerprint"
                            prop:checked=move || confirmed.get()
                            on:change=move |e| confirmed.set(event_target_checked(&e))
                        />
                        <span>"The fingerprint matches theirs."</span>
                    </label>
                </div>
            }
        })
    };
    let roles = [
        Some(("viewer", "Viewer: reads")),
        Some((
            "editor",
            "Editor: reads (filing is not offered in this app yet)",
        )),
        admin.then_some(("manager", "Manager: reads, shares and sends")),
    ]
    .into_iter()
    .flatten()
    .map(|(v, l)| view! { <option value=v>{l}</option> })
    .collect_view();
    view! {
        <form class="add-member" on:submit=|e| e.prevent_default()>
            <h4>"Add a member"</h4>
            <label for=field.clone()>"Their address"</label>
            <div class="actions">
                <input
                    id=field.clone()
                    class="member-address"
                    type="text"
                    inputmode="email"
                    autocomplete="off"
                    autocapitalize="none"
                    spellcheck="false"
                    prop:value=move || address.get()
                    on:input=move |e| {
                        address.set(event_target_value(&e));
                        found.set(None);
                        confirmed.set(false);
                    }
                />
                <button type="submit" class="member-lookup" on:click=look_up>"Look up"</button>
            </div>
            {person}
            <label>
                "Role"
                <select class="role" on:change=move |e| role.set(event_target_value(&e))>
                    {roles}
                </select>
            </label>
            <label>
                "Earlier mail they may read"
                <select class="history" on:change=move |e| history.set(event_target_value(&e))>
                    {options(&team::HISTORY, "none")}
                </select>
            </label>
            {delegates.then(|| view! {
                <label class:hidden=move || role.with(|r| r == "manager")>
                    "Sending as this mailbox"
                    <select class="send" on:change=move |e| send.set(event_target_value(&e))>
                        {options(&team::SENDING, "none")}
                    </select>
                </label>
            })}
            <button
                type="button"
                class="primary member-add"
                disabled=move || !confirmed.get() || found.with(Option::is_none)
                on:click=move |_| {
                    let Some(p) = found.get_untracked() else {
                        return;
                    };
                    let new = NewMember {
                        did: p.did,
                        address: p.address.clone(),
                        role: role.get_untracked(),
                        past: team::past(&history.get_untracked(), glue::now()),
                        send: team::send_rights(&send.get_untracked()),
                    };
                    change(state, "Sharing the mailbox…", async move {
                        shared::add_member(state, account, new).await?;
                        Ok(format!("{} was added.", p.address))
                    });
                }
            >
                "Add member"
            </button>
        </form>
    }
}

/// What is wrong with a mailbox's keys, and the button that mends it, for its screen
/// and for the list of its mail.
pub fn key_notice(
    state: State,
    account: AccountId,
    now: &MailboxState,
    steward: bool,
) -> impl IntoView + use<> {
    let due = now.ring.as_ref().filter(|r| r.rekey_due);
    let button = move |label: &'static str| {
        view! {
            <button
                type="button"
                class="primary rekey-now"
                disabled=move || state.panel.busy.get()
                on:click=move |_| replace_key(state, account)
            >
                {label}
            </button>
        }
    };
    let org = now.org.clone();
    if now.ring.is_none() {
        return view! {
            <div class="notice keys">
                <p>"This mailbox has no key yet, so mail to it waits."</p>
                {steward.then(|| view! {
                    <button
                        type="button"
                        class="primary publish-ring"
                        on:click=move |_| {
                            let org = org.clone();
                            change(state, "Making the first key…", async move {
                                shared::publish_ring(state, account, &org).await?;
                                Ok("The mailbox is ready.".to_owned())
                            });
                        }
                    >
                        "Make the first key"
                    </button>
                })}
            </div>
        }
        .into_any();
    }
    if let Some(ring) = due {
        let why = team::due_text(ring.reason.as_deref());
        return view! {
            <div class="notice keys rekey-due" role="status">
                <p>
                    <strong>"A new key is due. "</strong>
                    {why} ". Mail to this mailbox waits with its sender until a manager \
                     replaces the key; none is lost meanwhile."
                </p>
                {if steward {
                    button("Replace the key now").into_any()
                } else {
                    view! { <p>"A manager of this mailbox has to do that."</p> }.into_any()
                }}
            </div>
        }
        .into_any();
    }
    match team::keys_text(&now.keys_status) {
        None => ().into_any(),
        Some(text) => view! {
            <div class="notice keys keys-missing">
                <p>{text}</p>
                {(steward && now.keys_status == "lost").then(|| button("Start a new key"))}
            </div>
        }
        .into_any(),
    }
}

fn card_view(state: State, card: Card, admin: bool) -> impl IntoView {
    let notice = key_notice(state, card.account, &card.state, card.steward);
    let thin = card.state.ring.is_some() && card.state.holders() < 2;
    let members = card
        .members
        .clone()
        .into_iter()
        .map(|m| member_row(state, &card, m))
        .collect_view();
    let add = card.steward.then(|| add_member(state, &card, admin));
    let account = card.account;
    let label = format!("Shared mailbox {}", card.address);
    view! {
        <section class="box mailbox-card" data-account=card.address.clone() aria-label=label>
            <h3>{card.address.clone()}</h3>
            <p class="small">"Your role: " {card.role} ". "
                {(!card.steward).then_some("Only a manager changes who may read or send.")}
            </p>
            {notice}
            {thin.then(|| view! {
                <p class="notice thin">
                    "Only one person holds this mailbox's key. If their devices are lost, its \
                     mail cannot be read by anyone: add another member."
                </p>
            })}
            <button
                type="button"
                class="open-mailbox"
                on:click=move |_| mailbox::choose_account(state, account)
            >
                "Read this mailbox"
            </button>
            <h4>"Who has access"</h4>
            <ul class="members">{members}</ul>
            {add}
        </section>
    }
}

fn waiting_row(state: State, waiting: Waiting) -> impl IntoView {
    let history = RwSignal::new("none".to_owned());
    let who = if waiting.own {
        "Another browser of yours".to_owned()
    } else {
        waiting.who.clone().unwrap_or_else(|| "A member".to_owned())
    };
    let label = format!(
        "Earlier mail of {} for device {}",
        waiting.mailbox, waiting.device
    );
    let (account, did, device) = (waiting.account, waiting.did.clone(), waiting.device.clone());
    view! {
        <li class="waiting" data-mailbox=waiting.mailbox.clone()>
            <p>
                <strong>{who}</strong> " waits for the key of " {waiting.mailbox.clone()}
                " (device " <code>{waiting.device.clone()}</code> ")."
            </p>
            {identity_line(&waiting.did)}
            <div class="actions">
                <select
                    class="history"
                    aria-label=label
                    on:change=move |e| history.set(event_target_value(&e))
                >
                    {options(&team::HISTORY, "none")}
                </select>
                <button
                    type="button"
                    class="send-keys"
                    on:click=move |_| {
                        let (did, device) = (did.clone(), device.clone());
                        let past = team::past(&history.get_untracked(), glue::now());
                        change(state, "Sending the keys…", async move {
                            shared::send_keys(state, account, &did, &device, past).await?;
                            Ok("The keys were sent.".to_owned())
                        });
                    }
                >
                    "Send keys"
                </button>
            </div>
        </li>
    }
}

/// The screen.
pub fn view(state: State) -> impl IntoView {
    let panel = state.panel;
    let did = state.open.with_value(|o| o.session.did.clone());
    let body = move || {
        let Some(model) = panel.model.get() else {
            return view! { <p class="empty" role="status">"Loading…"</p> }.into_any();
        };
        let admin = model.org.is_admin;
        let org = organisation(state, &model.org);
        let create = (admin && model.org.org.is_some()).then(|| new_mailbox(state));
        let cards = model
            .cards
            .clone()
            .into_iter()
            .map(|c| card_view(state, c, admin))
            .collect_view();
        let none = model.cards.is_empty().then(|| {
            view! { <p class="small">"No shared mailbox is shared with you."</p> }
        });
        let waiting = (!model.waiting.is_empty()).then(|| {
            let rows = model
                .waiting
                .clone()
                .into_iter()
                .map(|w| waiting_row(state, w))
                .collect_view();
            view! {
                <section class="box" id="waiting" aria-label="Devices waiting for keys">
                    <h3>"Devices waiting for keys"</h3>
                    <ul>{rows}</ul>
                </section>
            }
        });
        let send_only = (!model.send_only.is_empty()).then(|| {
            view! {
                <p class="small">
                    "You may also send as, without reading: " {model.send_only.join(", ")}
                </p>
            }
        });
        view! {
            <fieldset class="plain" disabled=move || panel.busy.get()>
                {waiting} {none} {cards} {send_only} {create} {org}
            </fieldset>
        }
        .into_any()
    };
    view! {
        <div class="sharing" id="sharing">
            <h2 id="sharing-title" tabindex="-1">"Shared mailboxes"</h2>
            <section class="box" aria-label="Your identity">
                <p>
                    "Your identity fingerprint, to read to whoever adds you: "
                    <code id="my-fingerprint">{identity_fingerprint(&did)}</code>
                </p>
            </section>
            <p
                id="sharing-problem"
                class="notice"
                role="alert"
                class:hidden=move || panel.problem.get().is_none()
            >
                {move || panel.problem.get()}
            </p>
            <button
                id="sharing-reload"
                type="button"
                class="quiet"
                on:click=move |_| {
                    panel.problem.set(None);
                    spawn_local(async move { reload(state).await });
                }
            >
                "Reload this page"
            </button>
            {body}
        </div>
    }
}
