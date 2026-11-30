//! The app on the web listener: sign-in through the embedded hub, browser sessions bound
//! to devices, and the JMAP mail API. Every route but sign-in names the tenant by the
//! session cookie, and every route that gives out mail asks for a session bound to a
//! device that is active in the account's key log.

mod accounts;
mod auth;
mod drafts;
mod files;
mod front;
mod hub;
mod jmap;
pub mod orgs;
mod sample;
mod session;
pub mod shared;
mod submission;

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post, put};
use openworkplace_mail::grants::Grants;
use openworkplace_mail::{Directory, DirectoryError, MailConfig, MailService, NoAuthentication};
use openworkplace_outbound::Outbound;
use openworkplace_store::{DirBlobStore, PgStore};
use serde::Serialize;
use sha2::{Digest, Sha256};

pub use front::Front;
pub use hub::{EmbeddedHub, hub_route};

use crate::config::{PublicUrl, Signup, WebConfig};
use crate::error::Error;
use crate::web::limits::{Class, Limiter, Who};

/// The largest body of a request, JMAP's included.
const MAX_BODY: usize = 1 << 20;

/// What the app's handlers work with.
#[derive(Clone)]
pub struct App(Arc<Inner>);

/// What shared mailboxes need.
pub struct SharedParts {
    /// Rights, from each tenant's grant log.
    pub grants: Arc<Grants>,
    /// Where the keys of the orgs the server holds are.
    pub org_dir: PathBuf,
}

pub struct Inner {
    public: PublicUrl,
    /// In trial mode, the domain of new addresses.
    trial: Option<String>,
    hub: Arc<EmbeddedHub>,
    store: PgStore,
    blobs: DirBlobStore,
    directory: Arc<Directory>,
    /// Rights, from each tenant's grant log.
    grants: Arc<Grants>,
    /// Where the keys of the orgs the server holds are.
    org_dir: PathBuf,
    /// Limits on changes to sharing.
    limits: shared::Limits,
    /// How often each client and account may do a thing.
    limiter: Limiter,
    /// Who may sign up.
    signup: Signup,
    /// The ingest path of the trial's sample message.
    samples: MailService,
    /// Outbound mail; none, no submission is offered.
    outbound: Option<Arc<Outbound>>,
    /// Uploads read into memory at once.
    uploads: tokio::sync::Semaphore,
    /// Parts of files read into memory at once.
    parts: tokio::sync::Semaphore,
    /// One first sign-in at a time, so that an identity gets one account.
    provisioning: tokio::sync::Mutex<()>,
}

impl std::ops::Deref for App {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl App {
    // Each is one part of the server, made once, in `serve`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config: &WebConfig,
        hub: Arc<EmbeddedHub>,
        store: PgStore,
        blobs: DirBlobStore,
        directory: Arc<Directory>,
        sharing: SharedParts,
        hostname: &str,
        outbound: Option<Arc<Outbound>>,
        limiter: Limiter,
    ) -> Result<Self, Error> {
        let SharedParts { grants, org_dir } = sharing;
        // The sample is made here, so there is no sender to authenticate over DNS.
        let samples = MailService::new(
            Arc::new(store.clone()),
            Arc::new(blobs.clone()),
            directory.clone(),
            Arc::new(NoAuthentication),
            MailConfig::new(hostname),
        )
        .with_shared(Some(grants.clone()));
        Ok(App(Arc::new(Inner {
            public: config.public.clone(),
            trial: config.trial.clone(),
            hub,
            store,
            blobs,
            directory,
            grants,
            org_dir,
            limits: shared::Limits::default(),
            limiter,
            signup: config.signup,
            samples,
            outbound,
            uploads: tokio::sync::Semaphore::new(submission::MAX_CONCURRENT_UPLOADS),
            parts: tokio::sync::Semaphore::new(files::MAX_CONCURRENT_PARTS),
            provisioning: tokio::sync::Mutex::new(()),
        })))
    }

    /// The embedded hub, behind what this server asks of its visitors.
    pub fn front(&self) -> Front {
        Front::new(self.clone())
    }

    /// Count one `class` against the account.
    fn count(&self, class: Class, account: openworkplace_types::AccountId) -> Result<(), Problem> {
        self.limiter
            .take(class, Who::Account(account))
            .map_err(Problem::too_many)
    }

    /// The app's routes. Their responses are not to be stored.
    pub fn routes(self) -> Router {
        let unknown = || async { Problem::not_found("no such route") };
        Router::new()
            .route("/invite/{code}", get(front::invite))
            .route("/auth/login", get(auth::login))
            .route("/auth/callback", get(auth::callback))
            .route("/auth/logout", post(auth::logout))
            .route("/api/session", get(session::status))
            .route("/api/session/nonce", post(session::nonce))
            .route("/api/session/device", post(session::bind_device))
            .route(
                "/api/keys/receive",
                get(session::receive_keys).post(session::add_receive_keys),
            )
            .route("/api/trial/sample", post(sample::deliver))
            .route("/api/org", get(shared::org_get).post(shared::org_create))
            .route("/api/shared", post(shared::create))
            .route("/api/shared/{account}/state", get(shared::state))
            .route("/api/shared/{account}/ring", post(shared::ring))
            .route("/api/shared/{account}/members", post(shared::members))
            .route("/api/shared/{account}/rekey", post(shared::rekey))
            .route("/api/shared/{account}/managers", post(shared::add_manager))
            .route("/api/directory", get(shared::directory))
            .route("/api/shares", get(shared::shares).post(shared::add_shares))
            .route("/api/shares/pending", get(shared::pending))
            .route("/api/shares/{n}/reject", post(shared::reject))
            .route("/api/identities", post(shared::identities))
            .route("/api/grants", post(shared::grants))
            .route("/api/device-scopes", put(shared::device_scopes))
            .route("/api/grant-log/{org}", get(shared::grant_log))
            .route("/.well-known/jmap", get(jmap::session))
            .route("/jmap/api", post(jmap::api))
            .route("/jmap/upload/{account}/", post(submission::upload))
            .route(
                "/jmap/download/{account}/{blob}/{name}",
                get(jmap::download),
            )
            .route("/api/files/keys", get(files::keys))
            .route("/api/files/share", post(files::share))
            .route("/api/files/shared/{account}/ring", post(files::ring))
            .route(
                "/api/files/shared/{account}/wraps",
                post(files::activate).layer(DefaultBodyLimit::max(files::MAX_REWRAP)),
            )
            .route(
                "/jmap/files/{account}/{object}/{part}",
                get(files::download).put(files::upload),
            )
            .route("/api/drafts", get(drafts::list))
            .route(
                "/api/drafts/{id}",
                put(drafts::save)
                    .delete(drafts::delete)
                    .layer(DefaultBodyLimit::max(drafts::MAX_SAVE)),
            )
            .route(
                "/api/drafts/attachments/{object}",
                get(drafts::download).put(drafts::upload),
            )
            .route("/api/{*rest}", any(unknown))
            .route("/auth/{*rest}", any(unknown))
            .route("/jmap/{*rest}", any(unknown))
            .layer(DefaultBodyLimit::max(MAX_BODY))
            .layer(axum::middleware::map_response(
                |mut response: Response| async move {
                    response
                        .headers_mut()
                        .entry(header::CACHE_CONTROL)
                        .or_insert(HeaderValue::from_static("no-store"));
                    response
                },
            ))
            .with_state(self)
    }
}

/// 32 random bytes.
fn random() -> Result<[u8; 32], Error> {
    let mut bytes = [0; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|_| Error::Types(openworkplace_types::Error::Random))?;
    Ok(bytes)
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

/// A refused or failed request, as problem details (RFC 9457).
#[derive(Debug, Serialize)]
pub struct Problem {
    /// A URI: JMAP's for its request errors, otherwise `about:blank`.
    #[serde(rename = "type")]
    kind: &'static str,
    status: u16,
    /// A stable code.
    code: &'static str,
    /// For people; never quotes content or secrets.
    detail: String,
    /// The limit that was exceeded (JMAP `limit` errors).
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<&'static str>,
    /// For `Retry-After`.
    #[serde(skip)]
    wait: Option<std::time::Duration>,
}

impl Problem {
    fn new(status: StatusCode, code: &'static str, detail: impl Into<String>) -> Self {
        Problem {
            kind: "about:blank",
            status: status.as_u16(),
            code,
            detail: detail.into(),
            limit: None,
            wait: None,
        }
    }

    fn too_many(wait: std::time::Duration) -> Self {
        let mut problem = Problem::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many requests; wait and try again",
        );
        problem.wait = Some(wait);
        problem
    }

    fn bad_request(detail: impl Into<String>) -> Self {
        Problem::new(StatusCode::BAD_REQUEST, "invalid_request", detail)
    }

    fn forbidden(code: &'static str, detail: impl Into<String>) -> Self {
        Problem::new(StatusCode::FORBIDDEN, code, detail)
    }

    fn not_found(detail: impl Into<String>) -> Self {
        Problem::new(StatusCode::NOT_FOUND, "not_found", detail)
    }

    fn no_session() -> Self {
        Problem::new(StatusCode::UNAUTHORIZED, "no_session", "sign in first")
    }

    /// Something failed here. The cause goes to the log, by its code only.
    fn internal(code: &str) -> Self {
        tracing::error!(code, "a web request failed");
        Problem::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server_error",
            "the request failed; try again later",
        )
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let body = serde_json::to_vec(&self).unwrap_or_default();
        let mut response = Response::new(Body::from(body));
        *response.status_mut() = status;
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        if let Some(wait) = self.wait {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, crate::web::retry_after(wait));
        }
        response
    }
}

impl From<openworkplace_store::Error> for Problem {
    fn from(e: openworkplace_store::Error) -> Self {
        match e {
            openworkplace_store::Error::NotFound("session") => Problem::no_session(),
            e => Problem::internal(e.code()),
        }
    }
}

impl From<DirectoryError> for Problem {
    fn from(e: DirectoryError) -> Self {
        match e {
            DirectoryError::Refused(why) => Problem::new(StatusCode::BAD_REQUEST, "refused", why),
            DirectoryError::RekeyDue => Problem::new(
                StatusCode::CONFLICT,
                "rekey_required",
                "the shared mailbox needs a new key first",
            ),
            DirectoryError::Stale => Problem::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "stale_key_log",
                "the identity's key log could not be refreshed; try again",
            ),
            DirectoryError::Store(e) => e.into(),
            e => Problem::internal(e.code()),
        }
    }
}

impl From<Error> for Problem {
    fn from(e: Error) -> Self {
        Problem::internal(e.code())
    }
}

/// The header that a state-changing request carries. A page of another origin cannot
/// send it without a CORS preflight, which the app never grants.
const CSRF_HEADER: &str = "x-openworkplace-request";

/// Refuse a state-changing request that another site could have caused: it needs the
/// custom header, and what the browser says about its origin (Fetch Metadata and
/// `Origin`) must be this origin.
fn same_origin(headers: &HeaderMap, public: &PublicUrl) -> Result<(), Problem> {
    let refused = |why| Err(Problem::forbidden("csrf", why));
    if headers.get(CSRF_HEADER).is_none_or(|v| v != "1") {
        return refused("the X-OpenWorkplace-Request: 1 header is missing");
    }
    if headers
        .get_all("sec-fetch-site")
        .iter()
        .any(|v| v != "same-origin")
    {
        return refused("the request does not come from this origin");
    }
    if headers
        .get_all(header::ORIGIN)
        .iter()
        .any(|v| v.as_bytes() != public.origin().as_bytes())
    {
        return refused("the request does not come from this origin");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderName;

    use super::*;

    #[test]
    fn a_change_needs_the_header_and_this_origin() {
        let public = PublicUrl::parse("https://mail.example.com").unwrap();
        let check = |pairs: &[(&'static str, &'static str)]| {
            let mut headers = HeaderMap::new();
            for (name, value) in pairs {
                headers.append(
                    HeaderName::from_static(name),
                    HeaderValue::from_static(value),
                );
            }
            same_origin(&headers, &public).is_ok()
        };
        let own = (CSRF_HEADER, "1");
        assert!(check(&[own]));
        assert!(check(&[
            own,
            ("sec-fetch-site", "same-origin"),
            ("origin", "https://mail.example.com"),
        ]));
        assert!(!check(&[]));
        assert!(!check(&[("sec-fetch-site", "same-origin")]));
        assert!(!check(&[(CSRF_HEADER, "0")]));
        for site in ["cross-site", "same-site", "none"] {
            assert!(!check(&[own, ("sec-fetch-site", site)]), "{site}");
        }
        for origin in ["null", "http://mail.example.com", "https://evil.example"] {
            assert!(!check(&[own, ("origin", origin)]), "{origin}");
        }
    }
}
