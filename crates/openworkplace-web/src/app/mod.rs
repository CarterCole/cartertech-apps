//! The user interface: which screen is shown, and what moves between them.

mod compose;
mod files;
mod glue;
mod http;
mod mailbox;
mod panel;
mod setup;
mod shared;

use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::prelude::*;

use crate::api::Failure;

/// What is on the page.
#[derive(Clone)]
enum Screen {
    /// Working; says on what.
    Wait(&'static str),
    /// Nobody is signed in.
    SignedOut(Option<String>),
    /// Waiting for the person to approve this browser at the hub.
    Join(setup::Approval),
    /// Setting up stopped; the person decides what happens next.
    Stopped(setup::Stopped),
    /// The mail.
    Mail(Arc<mailbox::Open>),
}

/// The signals that outlive every screen.
#[derive(Clone, Copy)]
struct Ui {
    screen: RwSignal<Screen>,
    /// An error to show above any screen.
    alert: RwSignal<Option<String>>,
    /// Short news, read out by screen readers.
    status: RwSignal<String>,
    /// One more for every new start or sign-out: older work stops.
    epoch: RwSignal<u64>,
    /// The draft being written. In memory only.
    draft: RwSignal<Option<compose::Writing>>,
}

impl Ui {
    /// Say something for a few seconds.
    async fn announce(self, news: &str) {
        self.status.set(news.to_owned());
        glue::sleep(5000).await;
        if self
            .status
            .try_get_untracked()
            .is_some_and(|now| now == news)
        {
            self.status.set(String::new());
        }
    }

    fn current(self, epoch: u64) -> bool {
        self.epoch.try_get_untracked() == Some(epoch)
    }

    fn next_epoch(self) -> u64 {
        self.epoch.update(|e| *e = e.wrapping_add(1));
        self.epoch.get_untracked()
    }

    /// Show a failure. A session that ended leads back to signing in, and a device the
    /// identity no longer has to setting up again.
    fn failed(self, what: &str, failure: &Failure) {
        match (failure.status(), failure.code()) {
            (Some(401), _) => self.signed_out(Some("Your session ended. Sign in again.")),
            (_, Some("device_not_active")) => {
                self.next_epoch();
                self.screen.set(Screen::Stopped(setup::Stopped::revoked(
                    failure.to_string(),
                )));
            }
            (_, Some("device_not_bound")) => start(self),
            _ => self.alert.set(Some(format!("{what}: {failure}"))),
        }
    }

    fn signed_out(self, notice: Option<&str>) {
        self.next_epoch();
        self.status.set(String::new());
        self.screen
            .set(Screen::SignedOut(notice.map(str::to_owned)));
    }
}

/// Look at the session and go to the screen it calls for.
fn start(ui: Ui) {
    let epoch = ui.next_epoch();
    ui.alert.set(None);
    ui.screen.set(Screen::Wait("Checking your sign-in…"));
    spawn_local(async move { setup::run(ui, epoch).await });
}

fn sign_out(ui: Ui) {
    ui.alert.set(None);
    spawn_local(async move {
        let answer = http::post("/auth/logout", None).await;
        match answer {
            Ok(answer) => {
                ui.signed_out(Some("You are signed out."));
                // The hub's own sign-in ends there; it comes back to `/`.
                let hub = answer.get("hubLogoutUrl").and_then(|u| u.as_str());
                let own = format!("{}/", glue::origin());
                if let Some(url) = hub.filter(|u| u.starts_with(&own)) {
                    glue::go(url);
                }
            }
            Err(e) => ui.failed("Sign-out failed", &e),
        }
    });
}

/// What `/?signin_error=CODE` means.
fn signin_error(query: &str) -> Option<String> {
    let code = query
        .trim_start_matches('?')
        .split('&')
        .find_map(|pair| pair.strip_prefix("signin_error="))?;
    let why = match code {
        "state_mismatch" => "it was not started in this browser, or took over 10 minutes",
        "no_account" => "no account exists for this identity; ask your administrator",
        "rate_limited" => "there were too many sign-ins; wait a few minutes",
        "wrong_issuer" | "refused_by_hub" | "token_exchange" | "invalid_id_token" => {
            "the identity service's answer was not accepted"
        }
        _ => "the server had a problem",
    };
    let code: String = code
        .chars()
        .filter(|c| c.is_ascii_lowercase() || *c == '_')
        .take(40)
        .collect();
    Some(format!("Sign-in did not work: {why} ({code})."))
}

fn signed_out_view(ui: Ui, notice: Option<String>) -> impl IntoView {
    // An unsent draft is only in this page, which signing in leaves.
    let draft = ui.draft.with_untracked(|w| {
        w.as_ref()
            .filter(|w| w.unsaved())
            .map(|w| w.draft.body.clone())
    });
    view! {
        <main class="card">
            <img class="logo" src="/icon.svg" alt="" width="56" height="56"/>
            <h1>"OpenWorkplace"</h1>
            <p>"Mail that only your devices can read."</p>
            {notice.map(|n| view! { <p class="notice">{n}</p> })}
            {draft.map(|text| view! {
                <label for="kept-draft">
                    "Your unsent message is only in this page, and signing in leaves the page. \
                     Copy what you need first."
                </label>
                <textarea id="kept-draft" readonly prop:value=text></textarea>
            })}
            <button id="sign-in" class="primary" type="button" on:click=|_| glue::go("/auth/login")>
                "Sign in or create an account"
            </button>
            <p class="small">
                "You sign in with a passkey. New here? On the next page, choose “Create one”, "
                "then sign in."
            </p>
        </main>
    }
}

#[component]
fn App() -> impl IntoView {
    let ui = Ui {
        screen: RwSignal::new(Screen::Wait("Starting…")),
        alert: RwSignal::new(None),
        status: RwSignal::new(String::new()),
        epoch: RwSignal::new(0),
        draft: RwSignal::new(None),
    };
    // The browser asks before a page with an unsent draft is left.
    Effect::new(move || {
        glue::guard_unload(
            ui.draft
                .with(|w| w.as_ref().is_some_and(compose::Writing::unsaved)),
        );
    });
    let query = glue::query();
    if let Some(error) = signin_error(&query) {
        glue::forget_query();
        ui.screen.set(Screen::SignedOut(Some(error)));
    } else {
        start(ui);
    }
    view! {
        <div class="alert" role="alert" class:hidden=move || ui.alert.get().is_none()>
            <span>{move || ui.alert.get()}</span>
            <button type="button" on:click=move |_| ui.alert.set(None)>"Dismiss"</button>
        </div>
        {move || match ui.screen.get() {
            Screen::Wait(what) => view! {
                <main class="card" aria-busy="true"><h1>"OpenWorkplace"</h1><p>{what}</p></main>
            }
            .into_any(),
            Screen::SignedOut(notice) => signed_out_view(ui, notice).into_any(),
            Screen::Join(approval) => setup::approval_view(ui, approval).into_any(),
            Screen::Stopped(stopped) => setup::stopped_view(ui, stopped).into_any(),
            Screen::Mail(open) => view! { <mailbox::Mail ui=ui open=open/> }.into_any(),
        }}
        <div class="status" role="status" aria-live="polite">{move || ui.status.get()}</div>
    }
}

/// Called when the module has loaded.
#[wasm_bindgen(start)]
pub fn run() {
    std::panic::set_hook(Box::new(|info| glue::fatal(&info.to_string())));
    glue::remove_element("boot");
    leptos::mount::mount_to_body(App);
}
