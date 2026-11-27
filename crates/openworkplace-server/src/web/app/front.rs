//! What stands between a visitor and the embedded hub (`docs/design.md`, "Who may sign
//! up" and "What the hub exposes"): only the routes the app uses, sign-up by invitation
//! unless it is open, and no key log of an identity nobody here knows.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use openworkplace_mail::grants::GrantHub;
use openworkplace_mail::is_kith_did;
use tower::ServiceExt;

use super::hub::HubRoute;
use super::session::cookie;
use super::{App, MAX_BODY, Problem};
use crate::admin::invitation_hash;
use crate::config::Signup;
use crate::web::secure;

/// Holds the invitation of a browser that opened one.
const INVITE_COOKIE: &str = "ow_invite";
/// How long it has to finish signing up.
const INVITE_SECS: u64 = 3600;
const NEEDED: &str = "sign-up here is by invitation: open the invitation link you were given";

/// The hub's routes and the app that decides who reaches them.
#[derive(Clone)]
pub struct Front {
    app: App,
    hub: Router,
}

/// A refusal a person reads in the browser.
fn page(app: &App, text: &str) -> Response {
    let mut response = (StatusCode::FORBIDDEN, format!("{text}\n")).into_response();
    secure(response.headers_mut(), app.public.is_https());
    response
}

fn invitation_required() -> Problem {
    Problem::forbidden("invitation_required", NEEDED)
}

/// The hash of the invitation the request carries.
fn carried(headers: &HeaderMap) -> Option<[u8; 32]> {
    cookie(headers, INVITE_COOKIE).map(invitation_hash)
}

impl Front {
    pub(super) fn new(app: App) -> Self {
        let hub = app.hub.router();
        Front { app, hub }
    }

    async fn forward(&self, request: Request) -> Response {
        let Ok(response) = self.hub.clone().oneshot(request).await;
        response
    }

    /// Answer a request for one of the hub's paths.
    pub async fn serve(&self, route: HubRoute, request: Request) -> Response {
        self.check(route, request)
            .await
            .unwrap_or_else(IntoResponse::into_response)
    }

    async fn check(&self, route: HubRoute, request: Request) -> Result<Response, Problem> {
        let app = &self.app;
        let invite = app.signup == Signup::Invite;
        match route {
            HubRoute::Closed => Err(Problem::not_found("no such route")),
            HubRoute::SignUp if invite => {
                let open = match carried(request.headers()) {
                    Some(hash) => app.store.invitation_open(&hash).await?,
                    None => false,
                };
                if open {
                    Ok(self.forward(request).await)
                } else if request.method() == Method::POST {
                    Err(invitation_required())
                } else {
                    Ok(page(app, NEEDED))
                }
            }
            HubRoute::SignUpFinish if invite => {
                let hash = carried(request.headers()).ok_or_else(invitation_required)?;
                // All of the request first: one that never ends must not use anything up.
                let (parts, body) = request.into_parts();
                let body = to_bytes(body, MAX_BODY)
                    .await
                    .map_err(|_| Problem::bad_request("the request is too large"))?;
                if !app.store.claim_invitation(&hash).await? {
                    return Err(invitation_required());
                }
                let response = self
                    .forward(Request::from_parts(parts, Body::from(body)))
                    .await;
                if !response.status().is_success() {
                    app.store.release_invitation(&hash).await?;
                }
                Ok(response)
            }
            HubRoute::KeyLog(did) => {
                // One the hub holds, to be extended; or one an account is bound to,
                // which an administrator did before it was ever published.
                let known = is_kith_did(&did)
                    && (app.hub.key_log(&did).is_some()
                        || !app.directory.identity_scopes(&did).await?.is_empty());
                if !known {
                    return Err(Problem::forbidden(
                        "unknown_identity",
                        "this server takes key logs only of identities it knows",
                    ));
                }
                Ok(self.forward(request).await)
            }
            HubRoute::Open | HubRoute::SignUp | HubRoute::SignUpFinish => {
                Ok(self.forward(request).await)
            }
        }
    }
}

/// `GET /invite/{code}`: remember the invitation in this browser and go to sign-up.
pub async fn invite(State(app): State<App>, Path(code): Path<String>) -> Result<Response, Problem> {
    let mut response = StatusCode::SEE_OTHER.into_response();
    response
        .headers_mut()
        .insert(header::LOCATION, HeaderValue::from_static("/signup"));
    if app.signup == Signup::Open {
        return Ok(response);
    }
    // Only what could be a code goes into a header.
    let plain = code.len() <= 64
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !plain || !app.store.invitation_open(&invitation_hash(&code)).await? {
        return Ok(page(
            &app,
            "This invitation is not valid: it may be used up or too old. Ask for a new one.",
        ));
    }
    let secure = if app.public.is_https() {
        "; Secure"
    } else {
        ""
    };
    let cookie = HeaderValue::from_str(&format!(
        "{INVITE_COOKIE}={code}; Path=/; HttpOnly; SameSite=Lax; Max-Age={INVITE_SECS}{secure}"
    ))
    .map_err(|_| Problem::internal("cookie"))?;
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    Ok(response)
}
