//! From a sign-in to readable mail: this browser's keys, joining it to the identity
//! through the hub (Kith spec 7.13), its receive key and the session's binding.

use std::sync::Arc;

use leptos::prelude::*;
use serde_json::json;

use super::{Screen, Ui, glue, http, mailbox, sign_out, start};
use crate::api::{self, Failure};
use crate::device::{DeviceError, JoinStatus, PendingJoin, Stored, device_name};

/// What the person needs to approve this browser.
#[derive(Clone)]
pub struct Approval {
    /// The code to compare.
    code: String,
    /// The hub's approval page.
    url: String,
    /// The device name asked for.
    name: String,
    /// What is happening, updated while polling.
    progress: RwSignal<&'static str>,
}

/// Why setting up stopped.
#[derive(Clone)]
pub struct Stopped {
    title: &'static str,
    detail: String,
    /// Offer to discard this browser's keys and make new ones: the account's stored
    /// keys are under this name.
    reset: Option<String>,
}

impl Stopped {
    /// The identity no longer has this browser.
    pub fn revoked(detail: String) -> Stopped {
        Stopped {
            title: "This browser is no longer one of your devices",
            detail,
            reset: None,
        }
    }
}

/// How a step ends when it does not succeed.
enum End {
    /// Something newer took over.
    Superseded,
    Failure(Failure),
    Stopped(Stopped),
}

impl From<Failure> for End {
    fn from(f: Failure) -> Self {
        End::Failure(f)
    }
}

fn stopped(title: &'static str, detail: impl ToString) -> End {
    End::Stopped(Stopped {
        title,
        detail: detail.to_string(),
        reset: None,
    })
}

fn storage(detail: String) -> End {
    stopped(
        "This browser could not store its keys",
        format!("{detail}. Private windows and blocked site data can cause this."),
    )
}

fn keys(e: DeviceError) -> End {
    stopped("This browser could not be set up", e)
}

fn key_name(session: &api::Session) -> String {
    format!("device:{}", session.account_id)
}

/// Where setting up stands, and the keys it works with.
struct Setup {
    ui: Ui,
    epoch: u64,
    session: api::Session,
}

impl Setup {
    fn check(&self) -> Result<(), End> {
        if self.ui.current(self.epoch) {
            Ok(())
        } else {
            Err(End::Superseded)
        }
    }

    fn reset(&self, detail: impl ToString) -> End {
        End::Stopped(Stopped {
            reset: Some(key_name(&self.session)),
            ..Stopped::revoked(detail.to_string())
        })
    }

    /// One tab at a time changes the stored keys.
    async fn lock(&self) -> Result<glue::Lock, End> {
        glue::lock(&key_name(&self.session)).await.map_err(storage)
    }

    async fn read(&self) -> Result<Option<Stored>, End> {
        let name = key_name(&self.session);
        let Some(text) = glue::db_get(&name).await.map_err(storage)? else {
            return Ok(None);
        };
        Stored::decode(&text, self.session.account_id, &self.session.did)
            .map(Some)
            .map_err(|e| self.reset(e))
    }

    async fn write(&self, stored: &Stored) -> Result<(), End> {
        let text = stored.encode().map_err(keys)?;
        glue::db_put(&key_name(&self.session), &text)
            .await
            .map_err(storage)
    }

    /// Take what is stored now, which another tab may have changed. Under the lock.
    async fn reread(&self, stored: &mut Stored) -> Result<(), End> {
        if let Some(latest) = self.read().await? {
            *stored = latest;
        }
        Ok(())
    }

    /// The stored keys, made now if there are none.
    async fn load(&self) -> Result<Stored, End> {
        let _lock = self.lock().await?;
        if let Some(stored) = self.read().await? {
            return Ok(stored);
        }
        let stored = Stored::generate(self.session.account_id, &self.session.did);
        self.write(&stored).await?;
        Ok(stored)
    }

    /// The id the identity's key log has this browser under, if it does.
    async fn in_log(&self, stored: &Stored) -> Result<Option<String>, End> {
        let log = http::get(&format!("/v1/kel/{}", self.session.did)).await?;
        let log: Vec<_> = api::shape(log, "a key log")?;
        stored.find_in_log(&log).map_err(keys)
    }

    async fn joined(&self, stored: &mut Stored, id: String) -> Result<(), End> {
        let _lock = self.lock().await?;
        self.reread(stored).await?;
        stored.device_id = Some(id);
        stored.join = None;
        self.write(stored).await
    }

    async fn abandon(&self, stored: &mut Stored) -> Result<(), End> {
        let _lock = self.lock().await?;
        self.reread(stored).await?;
        stored.join = None;
        self.write(stored).await
    }

    /// Open a join request, or take up the one that is pending. None if another tab
    /// has joined meanwhile.
    async fn pending(&self, stored: &mut Stored) -> Result<Option<PendingJoin>, End> {
        let _lock = self.lock().await?;
        self.reread(stored).await?;
        if stored.device_id.is_some() {
            return Ok(None);
        }
        if let Some(pending) = &stored.join {
            return Ok(Some(pending.clone()));
        }
        let name = device_name(&glue::user_agent());
        let request = stored.join_request(&name).map_err(keys)?;
        let opened = http::post("/v1/join", Some(&request)).await?;
        let text = |key: &str| {
            opened
                .get(key)
                .and_then(|v| v.as_str())
                .map(str::to_owned)
                .ok_or(Failure::Answer("a join request"))
        };
        let pending = PendingJoin {
            id: text("id")?,
            url: text("url")?,
            name,
        };
        stored.join = Some(pending.clone());
        self.write(stored).await?;
        Ok(Some(pending))
    }

    /// Add this browser to the identity, with the person's approval at the hub.
    async fn join(&self, stored: &mut Stored) -> Result<(), End> {
        // Approved while this page was closed.
        if let Some(id) = self.in_log(stored).await? {
            return self.joined(stored, id).await;
        }
        let Some(pending) = self.pending(stored).await? else {
            return Ok(());
        };
        self.check()?;
        if !pending
            .url
            .starts_with(&format!("{}/join/", glue::origin()))
        {
            self.abandon(stored).await?;
            return Err(stopped(
                "This browser was not added",
                "the approval page is not on this server",
            ));
        }
        let progress = RwSignal::new("Waiting for you to open the approval page…");
        self.ui.screen.set(Screen::Join(Approval {
            code: stored.fingerprint().map_err(keys)?,
            url: pending.url.clone(),
            name: pending.name.clone(),
            progress,
        }));
        let url = format!("/v1/join/{}", pending.id);
        let mut missed = 0u8;
        loop {
            self.check()?;
            let status: JoinStatus = match http::get(&url).await {
                Ok(answer) => api::shape(answer, "a join request")?,
                Err(e) if e.status() == Some(404) => {
                    if let Some(id) = self.in_log(stored).await? {
                        return self.joined(stored, id).await;
                    }
                    self.abandon(stored).await?;
                    return Err(stopped(
                        "The request to add this browser expired",
                        "It is valid for 15 minutes. Try again for a new one.",
                    ));
                }
                // A moment without the network does not end the wait.
                Err(Failure::Network(_)) if missed < 30 => {
                    missed = missed.saturating_add(1);
                    glue::sleep(2000).await;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            missed = 0;
            self.check()?;
            if status
                .did
                .as_ref()
                .is_some_and(|did| *did != self.session.did)
            {
                self.abandon(stored).await?;
                return Err(stopped(
                    "This browser was not added",
                    "Another identity claimed the request. Nothing was signed.",
                ));
            }
            match status.state.as_str() {
                "waiting_for_approval" if !status.pop => {
                    let signature = match stored.sign_join(&status) {
                        Ok(signature) => signature,
                        Err(e) => {
                            self.abandon(stored).await?;
                            return Err(stopped("This browser was not added", e));
                        }
                    };
                    let proof = json!({"sig": signature});
                    match http::post(&format!("{url}/pop"), Some(&proof)).await {
                        // The next look says how it ended.
                        Ok(_) => {}
                        Err(e) if e.status() == Some(409) => {}
                        Err(e) => return Err(e.into()),
                    }
                    let _ = progress.try_set("Waiting for your approval…");
                    continue;
                }
                "waiting_for_approval" => {
                    let _ = progress.try_set("Waiting for your approval…");
                }
                "done" => {
                    let Some(id) = self.in_log(stored).await? else {
                        self.abandon(stored).await?;
                        return Err(stopped(
                            "This browser was not added",
                            "Your key log does not list this browser.",
                        ));
                    };
                    return self.joined(stored, id).await;
                }
                "failed" => {
                    self.abandon(stored).await?;
                    return Err(stopped(
                        "This browser was not added",
                        status.error.unwrap_or_else(|| "The request failed.".into()),
                    ));
                }
                _ => {}
            }
            glue::sleep(1000).await;
        }
    }

    /// Register a receive-key record if there is none, or the newest is running out.
    async fn receive_key(&self, stored: &mut Stored) -> Result<(), End> {
        let _lock = self.lock().await?;
        self.reread(stored).await?;
        let answer = http::get("/api/keys/receive").await?;
        let records = answer.get("records").cloned().unwrap_or_default();
        let records: Vec<_> = api::shape(records, "receive-key records")?;
        let Some(record) = stored.next_record(&records, glue::now()).map_err(keys)? else {
            return Ok(());
        };
        // The new private key is kept before anyone can seal mail to it.
        self.write(stored).await?;
        match http::post("/api/keys/receive", Some(&json!({"records": [record]}))).await {
            Ok(_) => Ok(()),
            // Only a browser the identity no longer has is offered new keys: another
            // refusal, such as a wrong clock, must not cost the old ones.
            Err(e) if e.code() == Some("refused") => {
                if self.in_log(stored).await? == stored.device_id {
                    Err(stopped("The receive key was refused", e))
                } else {
                    Err(self.reset(e))
                }
            }
            Err(e) => Err(e.into()),
        }
    }

    async fn bind(&mut self, stored: &Stored) -> Result<(), End> {
        let nonce = http::post("/api/session/nonce", None).await?;
        let nonce = nonce
            .get("nonce")
            .and_then(|n| n.as_str())
            .ok_or(Failure::Answer("a nonce"))?;
        let binding = stored.binding(&glue::origin(), nonce).map_err(keys)?;
        match http::post("/api/session/device", Some(&binding)).await {
            Ok(session) => {
                self.session = api::shape(session, "a session")?;
                Ok(())
            }
            Err(e) if e.code() == Some("unknown_device") => Err(self.reset(e)),
            Err(e) => Err(e.into()),
        }
    }

    async fn steps(&mut self) -> Result<mailbox::Open, End> {
        self.ui.screen.set(Screen::Wait("Preparing this browser…"));
        let mut stored = self.load().await?;
        if stored.device_id.is_none() {
            self.join(&mut stored).await?;
        }
        self.check()?;
        self.ui.screen.set(Screen::Wait("Opening your mail…"));
        self.receive_key(&mut stored).await?;
        if self.session.device_id.is_none() || self.session.device_id != stored.device_id {
            self.bind(&stored).await?;
        }
        let jmap = http::get("/.well-known/jmap").await;
        let jmap = match jmap {
            Ok(jmap) => jmap,
            Err(e) if e.code() == Some("device_not_active") => return Err(self.reset(e)),
            Err(e) => return Err(e.into()),
        };
        let jmap: api::JmapSession = api::shape(jmap, "the JMAP session")?;
        Ok(mailbox::Open {
            jmap: jmap.check(&glue::origin())?,
            session: self.session.clone(),
            keys: stored.receive_keys().map_err(keys)?,
            signer: stored.signer().map_err(keys)?,
        })
    }
}

/// Go from the session cookie to the mail, or to whichever screen is in the way.
pub async fn run(ui: Ui, epoch: u64) {
    let session = match http::get("/api/session").await {
        Ok(answer) => api::shape::<api::Session>(answer, "a session"),
        Err(e) => Err(e),
    };
    if !ui.current(epoch) {
        return;
    }
    let session = match session {
        Ok(session) => session,
        Err(e) if e.status() == Some(401) => return ui.signed_out(None),
        Err(e) if e.status() == Some(404) => {
            return ui.screen.set(Screen::Stopped(Stopped {
                title: "Sign-in is not set up",
                detail: "This server runs without the identity hub, so it has no web mail."
                    .to_owned(),
                reset: None,
            }));
        }
        Err(e) => {
            return ui.screen.set(Screen::Stopped(Stopped {
                title: "OpenWorkplace could not be reached",
                detail: e.to_string(),
                reset: None,
            }));
        }
    };
    let name = key_name(&session);
    let mut setup = Setup { ui, epoch, session };
    let end = setup.steps().await;
    if !ui.current(epoch) {
        return;
    }
    match end {
        Ok(open) => ui.screen.set(Screen::Mail(Arc::new(open))),
        Err(End::Superseded) => {}
        Err(End::Failure(e)) if e.status() == Some(401) => {
            ui.signed_out(Some("Your session ended. Sign in again."));
        }
        Err(End::Failure(e)) => ui.screen.set(Screen::Stopped(Stopped {
            title: "Setting up this browser did not finish",
            // A revocation seen late, or a key log that could not be refreshed.
            reset: (e.code() == Some("device_not_active")).then_some(name),
            detail: e.to_string(),
        })),
        Err(End::Stopped(stopped)) => ui.screen.set(Screen::Stopped(stopped)),
    }
}

/// The screen while the person approves this browser.
pub fn approval_view(ui: Ui, approval: Approval) -> impl IntoView {
    let Approval {
        code,
        url,
        name,
        progress,
    } = approval;
    view! {
        <main class="card">
            <h1>"Add this browser as a device"</h1>
            <p>
                "Your mail is sealed to your devices. Approve this browser, “" {name}
                "”, with your passkey so that it can receive and read mail."
            </p>
            <ol class="steps">
                <li>"Open the approval page."</li>
                <li>"Choose “Add it to my identity” (sign in there first if asked)."</li>
                <li>"Check that it shows this code:"<code id="join-code" class="code">{code}</code></li>
                <li>"Choose “Approve with your passkey”, then come back here."</li>
            </ol>
            <a id="approval-link" class="primary button" href=url target="_blank" rel="noopener">
                "Open the approval page"
            </a>
            <p class="small" role="status" aria-live="polite">{move || progress.get()}</p>
            <button type="button" class="quiet" on:click=move |_| sign_out(ui)>"Sign out"</button>
        </main>
    }
}

/// The screen when setting up stopped.
pub fn stopped_view(ui: Ui, stopped: Stopped) -> impl IntoView {
    let Stopped {
        title,
        detail,
        reset,
    } = stopped;
    let again = match reset {
        Some(name) => view! {
            <p>
                "You can set this browser up again with new keys. Its old keys are then "
                "deleted, and mail that only they could open can no longer be read here."
            </p>
            <button
                id="reset-device"
                class="primary"
                type="button"
                on:click=move |_| {
                    let name = name.clone();
                    leptos::task::spawn_local(async move {
                        // The shared mailboxes' keys go with the device's.
                        let shared = name.replacen("device:", "shared:", 1);
                        let done = match glue::db_delete(&shared).await {
                            Ok(()) => glue::db_delete(&name).await,
                            failed => failed,
                        };
                        match done {
                            Ok(()) => start(ui),
                            Err(e) => ui.alert.set(Some(format!("Could not delete the keys: {e}"))),
                        }
                    });
                }
            >
                "Delete the old keys and set up again"
            </button>
        }
        .into_any(),
        None => view! {
            <button id="try-again" class="primary" type="button" on:click=move |_| start(ui)>
                "Try again"
            </button>
        }
        .into_any(),
    };
    view! {
        <main class="card">
            <h1>{title}</h1>
            <p class="notice" role="alert">{detail}</p>
            {again}
            <button type="button" class="quiet" on:click=move |_| sign_out(ui)>"Sign out"</button>
        </main>
    }
}
