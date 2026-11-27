//! Browser sessions, and binding one to a device of the signed-in identity.
//!
//! The cookie is `TENANT.SECRET`: the tenant says where to look, under row-level
//! security, and the database holds only the SHA-256 of the secret.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use data_encoding::BASE64URL_NOPAD;
use kith_core::kel::DeviceKind;
use kith_core::keys::{Sig, VerifyOptions, verify_sig};
use openworkplace_store::{Store, WebSession};
use openworkplace_types::vault::rkey::ReceiveKey;
use openworkplace_types::vault::share::Access;
use openworkplace_types::{AccountScope, TenantId, binding};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{App, Problem, random, same_origin, sha256};
use crate::config::PublicUrl;
use crate::error::Error;
use crate::web::limits::Class;

/// How long a session lasts, however much it is used.
pub const LIFETIME: Duration = Duration::from_secs(12 * 60 * 60);
/// How long a device has to sign a nonce.
const NONCE_LIFETIME: Duration = Duration::from_secs(5 * 60);

/// The session cookie's name. Over https the prefix makes browsers refuse one set by
/// another host of the domain.
fn cookie_name(public: &PublicUrl) -> &'static str {
    if public.is_https() {
        "__Host-ow_session"
    } else {
        "ow_session"
    }
}

/// The session cookie holding `value`.
pub fn set_cookie(public: &PublicUrl, value: &str, max_age: u64) -> Result<HeaderValue, Problem> {
    let name = cookie_name(public);
    let secure = if public.is_https() { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    ))
    .map_err(|_| Problem::internal("cookie"))
}

/// The value of the request's cookie `name`.
pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(n, value)| (n == name).then_some(value))
}

/// Unix seconds.
pub fn unix_time() -> Option<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
}

/// A new secret, as the cookie carries it and as the store knows it.
fn new_secret(tenant: TenantId) -> Result<(String, [u8; 32]), Problem> {
    let secret = BASE64URL_NOPAD.encode(&random()?);
    let hash = sha256(&[secret.as_bytes()]);
    Ok((format!("{tenant}.{secret}"), hash))
}

/// Open a session for a signed-in identity; the cookie to set.
pub async fn open(app: &App, scope: AccountScope, did: &str) -> Result<HeaderValue, Problem> {
    let (value, hash) = new_secret(scope.tenant)?;
    app.store
        .create_session(scope, &hash, did, LIFETIME)
        .await?;
    let keep = app.limiter.limits.sessions_per_account;
    if keep > 0 {
        app.store.trim_sessions(scope, keep).await?;
    }
    set_cookie(&app.public, &value, LIFETIME.as_secs())
}

/// The tenant and secret hash the request's cookie names.
fn named(app: &App, headers: &HeaderMap) -> Option<(TenantId, [u8; 32])> {
    let (tenant, secret) = cookie(headers, cookie_name(&app.public))?.split_once('.')?;
    Some((tenant.parse().ok()?, sha256(&[secret.as_bytes()])))
}

/// End the request's session, if it has one.
pub async fn end(app: &App, headers: &HeaderMap) -> Result<(), Problem> {
    if let Some((tenant, hash)) = named(app, headers) {
        app.store.delete_session(tenant, &hash).await?;
    }
    Ok(())
}

/// A request's live session.
pub struct Session {
    pub scope: AccountScope,
    pub did: String,
    /// The device it is bound to, which may since have been revoked: see [`bound`].
    pub device: Option<String>,
    hash: [u8; 32],
}

/// The session of the request, or `401`.
pub async fn current(app: &App, headers: &HeaderMap) -> Result<Session, Problem> {
    let (tenant, hash) = named(app, headers).ok_or_else(Problem::no_session)?;
    let WebSession {
        account,
        did,
        device,
    } = app
        .store
        .session(tenant, &hash)
        .await?
        .ok_or_else(Problem::no_session)?;
    Ok(Session {
        scope: AccountScope { tenant, account },
        did,
        device,
        hash,
    })
}

/// A session bound to a device that is still active.
pub struct Bound {
    pub scope: AccountScope,
    pub device: String,
    /// The identity signed in.
    pub did: String,
    /// The device's assurance level in the key log.
    pub aal: u8,
    /// The containers the device may reach. Anything but all excludes the person's
    /// own mail, which is in none.
    pub access: Access,
}

/// The device-bound session of the request: `401` without a session, `403` without a
/// device or once the key log no longer has the device.
pub async fn bound(app: &App, headers: &HeaderMap) -> Result<Bound, Problem> {
    let session = current(app, headers).await?;
    let device = session.device.ok_or_else(|| {
        Problem::forbidden("device_not_bound", "bind the session to a device first")
    })?;
    let keys = app.directory.identity_keys(session.scope).await?;
    let gone = || {
        Problem::forbidden(
            "device_not_active",
            "the session's device is no longer a device of the identity",
        )
    };
    let aal = keys
        .state
        .device(&device)
        .filter(|_| keys.state.did == session.did)
        .ok_or_else(gone)?
        .aal;
    let access = app.directory.device_access(&keys.state, &device).await?;
    Ok(Bound {
        scope: session.scope,
        device,
        did: session.did,
        aal,
        access,
    })
}

/// The account's delivery address: the first it was given.
pub async fn address(app: &App, scope: AccountScope) -> Result<Option<String>, Problem> {
    Ok(app
        .store
        .mailboxes(scope)
        .await?
        .into_iter()
        .find_map(|m| m.delivery_address))
}

async fn describe(
    app: &App,
    scope: AccountScope,
    did: &str,
    device: Option<&str>,
) -> Result<Value, Problem> {
    Ok(json!({
        "accountId": scope.account,
        "did": did,
        "address": address(app, scope).await?,
        "deviceId": device,
        "trial": app.trial.is_some(),
    }))
}

/// `GET /api/session`: who is signed in, and to which device the session is bound.
pub async fn status(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Problem> {
    let s = current(&app, &headers).await?;
    describe(&app, s.scope, &s.did, s.device.as_deref())
        .await
        .map(Json)
}

/// `POST /api/session/nonce`: a fresh value for the device to sign.
pub async fn nonce(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Problem> {
    same_origin(&headers, &app.public)?;
    let s = current(&app, &headers).await?;
    app.count(Class::Session, s.scope.account)?;
    let nonce = random()?;
    app.store
        .set_session_nonce(s.scope.tenant, &s.hash, &nonce, NONCE_LIFETIME)
        .await?;
    Ok(Json(json!({
        "nonce": BASE64URL_NOPAD.encode(&nonce),
        "expiresIn": NONCE_LIFETIME.as_secs(),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Binding {
    device_id: String,
    signature: Sig,
}

/// A request body, as JSON of the right shape.
fn body<T: serde::de::DeserializeOwned>(
    bytes: &axum::body::Bytes,
    what: &str,
) -> Result<T, Problem> {
    serde_json::from_slice(bytes).map_err(|_| Problem::bad_request(format!("expected {what}")))
}

/// `POST /api/session/device`: bind the session to a device that signed its nonce.
/// The session gets a new cookie.
pub async fn bind_device(
    State(app): State<App>,
    headers: HeaderMap,
    bytes: axum::body::Bytes,
) -> Result<Response, Problem> {
    same_origin(&headers, &app.public)?;
    let s = current(&app, &headers).await?;
    app.count(Class::Session, s.scope.account)?;
    let asked: Binding = body(&bytes, "{deviceId, signature}")?;
    // Used up by this attempt, whatever comes of it.
    let nonce = app
        .store
        .take_session_nonce(s.scope.tenant, &s.hash)
        .await?
        .ok_or_else(|| {
            Problem::new(
                StatusCode::CONFLICT,
                "no_nonce",
                "ask for a nonce, then sign it within five minutes",
            )
        })?;
    // The device may have joined a moment ago.
    app.directory.refresh(s.scope).await?;
    let device = app
        .directory
        .device(s.scope, &asked.device_id)
        .await?
        // A browser holds its own key. Passkeys sign only in the hub's pages, and
        // receive-only devices have no session.
        .filter(|d| {
            matches!(d.kind, DeviceKind::Software | DeviceKind::Hardware) && d.has_cap("session")
        })
        .ok_or_else(|| {
            Problem::forbidden(
                "unknown_device",
                "the identity's key log has no such device that can hold a session",
            )
        })?;
    let message = binding::message(
        app.public.origin(),
        s.scope.account,
        &s.did,
        &device.id,
        &BASE64URL_NOPAD.encode(&nonce),
    );
    let signed = asked.signature.signer == device.key
        && asked.signature.alg != "WebAuthn"
        && verify_sig(
            &asked.signature,
            message.as_bytes(),
            &VerifyOptions::default(),
        )
        .is_ok();
    if !signed {
        return Err(Problem::forbidden(
            "bad_signature",
            "the signature is not the device's over this session's nonce",
        ));
    }
    let (value, hash) = new_secret(s.scope.tenant)?;
    app.store
        .bind_session(s.scope.tenant, &s.hash, &hash, &device.id)
        .await?;
    let status = describe(&app, s.scope, &s.did, Some(&device.id)).await?;
    let mut response = Json(status).into_response();
    // The cookie ends with the browser's session or the server's, whichever is first.
    response.headers_mut().insert(
        header::SET_COOKIE,
        set_cookie(&app.public, &value, LIFETIME.as_secs())?,
    );
    Ok(response)
}

/// `GET /api/keys/receive`: every receive-key record registered for the account.
pub async fn receive_keys(
    State(app): State<App>,
    headers: HeaderMap,
) -> Result<Json<Value>, Problem> {
    let s = current(&app, &headers).await?;
    let records = app
        .store
        .receive_keys(s.scope)
        .await?
        .iter()
        .map(|r| serde_json::from_str::<Value>(r))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Problem::from(Error::Types(openworkplace_types::Error::Encoding("record"))))?;
    Ok(Json(json!({"records": records})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Records {
    records: Vec<ReceiveKey>,
}

/// `POST /api/keys/receive`: register signed receive-key records, by the rules of
/// `openworkplace device add`.
pub async fn add_receive_keys(
    State(app): State<App>,
    headers: HeaderMap,
    bytes: axum::body::Bytes,
) -> Result<Json<Value>, Problem> {
    same_origin(&headers, &app.public)?;
    let s = current(&app, &headers).await?;
    let asked: Records = body(&bytes, "{records: [signed receive-key records]}")?;
    // Their device may have joined a moment ago.
    app.directory.refresh(s.scope).await?;
    let added = app.directory.register(s.scope, &asked.records).await?;
    Ok(Json(json!({"added": added})))
}
