//! Sign-in: the server is the hub's OpenID Connect client (authorization code with
//! PKCE), so the browser never holds a token, only the session cookie.

use axum::body::{Body, to_bytes};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use data_encoding::BASE64URL_NOPAD;
use kith_core::jws;
use kith_core::keys::PublicKey;
use openworkplace_mail::is_kith_did;
use openworkplace_store::{CrossTenant, Store};
use openworkplace_types::{AccountScope, EmailAddress, ObjectId};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::hub::CLIENT_ID;
use super::session::{self, cookie, set_cookie};
use super::{App, Problem, random, same_origin, sha256};
use crate::web::limits::Class;

/// Holds the secret of one sign-in between leaving for the hub and coming back.
const LOGIN_COOKIE: &str = "ow_login";
/// How long a person has to sign in at the hub, in seconds.
const LOGIN_SECS: u64 = 600;
/// Clock difference allowed on a token's times, in seconds.
const LEEWAY: i64 = 60;
/// The largest answer read from the hub.
const MAX_ANSWER: usize = 64 * 1024;

/// What one sign-in sends and later checks, all derived from the secret in its cookie,
/// so the server keeps nothing for sign-ins that may never finish.
struct Flow {
    state: String,
    nonce: String,
    verifier: String,
}

impl Flow {
    fn new(seed: &[u8]) -> Flow {
        let derive = |label: &[u8]| {
            BASE64URL_NOPAD.encode(&sha256(&[b"openworkplace login ", label, b"\0", seed]))
        };
        Flow {
            state: derive(b"state"),
            nonce: derive(b"nonce"),
            verifier: derive(b"verifier"),
        }
    }
}

/// The login cookie. `Lax`, so that it also comes back when the sign-in was started by
/// a link on another site.
fn login_cookie(app: &App, value: &str, max_age: u64) -> Result<HeaderValue, Problem> {
    let secure = if app.public.is_https() {
        "; Secure"
    } else {
        ""
    };
    HeaderValue::from_str(&format!(
        "{LOGIN_COOKIE}={value}; Path=/auth; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .map_err(|_| Problem::internal("cookie"))
}

fn see_other(location: &str, cookies: Vec<HeaderValue>) -> Result<Response, Problem> {
    let mut response = StatusCode::SEE_OTHER.into_response();
    let location = HeaderValue::from_str(location).map_err(|_| Problem::internal("location"))?;
    response.headers_mut().insert(header::LOCATION, location);
    for cookie in cookies {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    Ok(response)
}

/// `application/x-www-form-urlencoded`, after `base` and a `?`.
fn query(base: &str, pairs: &[(&str, &str)]) -> Result<String, Problem> {
    let mut url = Url::parse(base).map_err(|_| Problem::internal("url"))?;
    url.query_pairs_mut().extend_pairs(pairs);
    Ok(url.into())
}

/// `GET /auth/login`: leave for the hub.
pub async fn login(State(app): State<App>) -> Result<Response, Problem> {
    let seed = random()?;
    let flow = Flow::new(&seed);
    let challenge = BASE64URL_NOPAD.encode(&sha256(&[flow.verifier.as_bytes()]));
    let redirect = format!("{}/auth/callback", app.public.origin());
    let to = query(
        &format!("{}/oauth/authorize", app.public.origin()),
        &[
            ("response_type", "code"),
            ("client_id", CLIENT_ID),
            ("redirect_uri", &redirect),
            ("scope", "openid"),
            ("state", &flow.state),
            ("nonce", &flow.nonce),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ],
    )?;
    let cookie = login_cookie(&app, &BASE64URL_NOPAD.encode(&seed), LOGIN_SECS)?;
    see_other(&to, vec![cookie])
}

#[derive(Deserialize)]
pub struct Callback {
    code: Option<String>,
    state: Option<String>,
    iss: Option<String>,
    error: Option<String>,
}

/// `GET /auth/callback`: back from the hub. Always answers with a redirect to the app,
/// with a session cookie, or with `/?signin_error=CODE`.
pub async fn callback(
    State(app): State<App>,
    headers: HeaderMap,
    Query(answer): Query<Callback>,
) -> Result<Response, Problem> {
    let spent = login_cookie(&app, "", 0)?;
    match signed_in(&app, &headers, answer).await {
        Ok(session) => see_other("/", vec![session, spent]),
        Err(code) => {
            tracing::info!(code, "a sign-in failed");
            see_other(&format!("/?signin_error={code}"), vec![spent])
        }
    }
}

/// The session cookie for a good answer of the hub, or why there is none.
async fn signed_in(
    app: &App,
    headers: &HeaderMap,
    answer: Callback,
) -> Result<HeaderValue, &'static str> {
    let flow = cookie(headers, LOGIN_COOKIE)
        .and_then(|seed| BASE64URL_NOPAD.decode(seed.as_bytes()).ok())
        .map(|seed| Flow::new(&seed))
        .filter(|flow| answer.state.as_deref() == Some(flow.state.as_str()))
        .ok_or("state_mismatch")?;
    // RFC 9207: the answer says which provider gave it.
    if answer.iss.as_deref() != Some(app.public.origin()) {
        return Err("wrong_issuer");
    }
    if answer.error.is_some() {
        return Err("refused_by_hub");
    }
    let code = answer.code.ok_or("refused_by_hub")?;
    let redirect = format!("{}/auth/callback", app.public.origin());
    let form = query(
        "http://hub.invalid/",
        &[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT_ID),
            ("client_secret", app.hub.client_secret()),
            ("redirect_uri", &redirect),
            ("code", &code),
            ("code_verifier", &flow.verifier),
        ],
    )
    .ok()
    .and_then(|url| url.split_once('?').map(|(_, form)| form.to_owned()))
    .ok_or("server_error")?;
    let request = Request::builder()
        .method(Method::POST)
        .uri("/oauth/token")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form))
        .map_err(|_| "server_error")?;
    let tokens = ask_hub(app, request).await.ok_or("token_exchange")?;
    let request = Request::builder()
        .uri("/.well-known/jwks.json")
        .body(Body::empty())
        .map_err(|_| "server_error")?;
    let jwks = ask_hub(app, request).await.ok_or("token_exchange")?;
    let token = tokens
        .get("id_token")
        .and_then(Value::as_str)
        .ok_or("token_exchange")?;
    let did = verify_id_token(
        token,
        &jwks,
        &Expected {
            issuer: app.public.origin(),
            audience: CLIENT_ID,
            nonce: &flow.nonce,
            now: session::unix_time().ok_or("server_error")?,
        },
    )
    .map_err(|why| {
        tracing::warn!("an ID token was refused: {why}");
        "invalid_id_token"
    })?;
    let scope = account(app, &did).await?;
    app.count(Class::SignIn, scope.account)
        .map_err(|_| "rate_limited")?;
    session::open(app, scope, &did)
        .await
        .map_err(|_| "server_error")
}

/// The JSON of a successful answer of the hub.
async fn ask_hub(app: &App, request: Request<Body>) -> Option<Value> {
    let Ok(response) = app.hub.router().oneshot(request).await;
    if !response.status().is_success() {
        tracing::warn!(status = %response.status(), "the hub refused a request");
        return None;
    }
    let body = to_bytes(response.into_body(), MAX_ANSWER).await.ok()?;
    serde_json::from_slice(&body).ok()
}

/// What an ID token must say.
struct Expected<'a> {
    issuer: &'a str,
    audience: &'a str,
    nonce: &'a str,
    /// Unix seconds.
    now: i64,
}

/// The identity an ID token names (OpenID Connect Core section 3.1.3.7): signed with
/// EdDSA by a key of the hub's JWKS, from the issuer, for this client, in date, and
/// answering this sign-in's nonce.
fn verify_id_token(token: &str, jwks: &Value, want: &Expected) -> Result<String, &'static str> {
    let parsed = jws::decode(token).map_err(|_| "not a token")?;
    // An access token is signed with the same key; its type tells it apart.
    if parsed.header.get("typ").and_then(Value::as_str) != Some("JWT") {
        return Err("not an ID token");
    }
    if parsed.header.get("alg").and_then(Value::as_str) != Some("EdDSA") {
        return Err("not signed with EdDSA");
    }
    let kid = parsed
        .header
        .get("kid")
        .and_then(Value::as_str)
        .ok_or("no key id")?;
    let key = jwks
        .get("keys")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|k| {
            k.get("kid").and_then(Value::as_str) == Some(kid)
                && k.get("kty").and_then(Value::as_str) == Some("OKP")
        })
        .and_then(|k| PublicKey::from_jwk(k).ok())
        .ok_or("unknown key")?;
    jws::verify(&parsed, &key).map_err(|_| "bad signature")?;

    let text = |name| parsed.claims.get(name).and_then(Value::as_str);
    let number = |name| parsed.claims.get(name).and_then(Value::as_i64);
    if text("iss") != Some(want.issuer) {
        return Err("another issuer");
    }
    if text("aud") != Some(want.audience)
        || parsed
            .claims
            .get("azp")
            .is_some_and(|azp| azp.as_str() != Some(want.audience))
    {
        return Err("another audience");
    }
    if number("exp").is_none_or(|exp| exp.saturating_add(LEEWAY) <= want.now) {
        return Err("expired");
    }
    if number("iat").is_none_or(|iat| iat.saturating_sub(LEEWAY) > want.now) {
        return Err("issued in the future");
    }
    if text("nonce") != Some(want.nonce) {
        return Err("another sign-in's nonce");
    }
    text("sub")
        .filter(|sub| is_kith_did(sub))
        .map(str::to_owned)
        .ok_or("no did:kith subject")
}

/// The account of a signed-in identity. In trial mode a new identity gets one, with an
/// address on the trial domain.
async fn account(app: &App, did: &str) -> Result<AccountScope, &'static str> {
    let failed = |code: &str| {
        tracing::error!(code, "an account could not be set up");
        "server_error"
    };
    let _one = app.provisioning.lock().await;
    let found = app
        .directory
        .account_of(did)
        .await
        .map_err(|e| failed(e.code()))?;
    let Some(domain) = &app.trial else {
        return found.ok_or("no_account");
    };
    let scope = match found {
        Some(scope) => scope,
        None => {
            let tenant = app
                .store
                .create_tenant()
                .await
                .map_err(|e| failed(e.code()))?;
            let scope = app
                .store
                .create_account(tenant)
                .await
                .map_err(|e| failed(e.code()))?
                .scope();
            app.directory
                .bind(scope, did, None)
                .await
                .map_err(|e| failed(e.code()))?;
            tracing::info!(account = %scope.account, "trial account created");
            scope
        }
    };
    // Also for an account whose address a failure left out.
    let has_address = app
        .store
        .mailboxes(scope)
        .await
        .map_err(|e| failed(e.code()))?
        .iter()
        .any(|m| m.delivery_address.is_some());
    if !has_address {
        // Random, so it says nothing of the identity and collides with nothing.
        let random = ObjectId::random()
            .map_err(|_| failed("random"))?
            .to_string();
        let local = format!("u{}", random.get(..12).unwrap_or(&random));
        let address = EmailAddress::new(&local, domain).map_err(|_| failed("address"))?;
        app.directory
            .add_address(scope, &address, true)
            .await
            .map_err(|e| failed(e.code()))?;
    }
    Ok(scope)
}

/// `POST /auth/logout`: end the session. The answer names the hub's logout page, which
/// ends the hub's own sign-in when the browser goes there.
pub async fn logout(State(app): State<App>, headers: HeaderMap) -> Result<Response, Problem> {
    same_origin(&headers, &app.public)?;
    session::end(&app, &headers).await?;
    let hub = query(
        &format!("{}/oauth/logout", app.public.origin()),
        &[
            ("client_id", CLIENT_ID),
            (
                "post_logout_redirect_uri",
                &format!("{}/", app.public.origin()),
            ),
        ],
    )?;
    let mut response = Json(json!({"hubLogoutUrl": hub})).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, set_cookie(&app.public, "", 0)?);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use kith_core::keys::{KeyType, SecretKey};

    use super::*;

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn only_a_token_for_this_sign_in_names_an_identity() {
        let key = SecretKey::generate(KeyType::Ed25519);
        let mut jwk = key.public().to_jwk();
        jwk["kid"] = json!("k1");
        let jwks = json!({"keys": [jwk]});
        let claims = json!({
            "iss": "https://mail.example.com", "aud": CLIENT_ID, "azp": CLIENT_ID,
            "sub": "did:kith:abc", "nonce": "n", "iat": NOW, "exp": NOW + 900,
        });
        let want = Expected {
            issuer: "https://mail.example.com",
            audience: CLIENT_ID,
            nonce: "n",
            now: NOW,
        };
        let header = json!({"typ": "JWT", "kid": "k1"});
        let sign = |header: &Value, claims: &Value, key: &SecretKey| {
            jws::sign(header.clone(), claims, key).unwrap()
        };
        let good = sign(&header, &claims, &key);
        assert_eq!(
            verify_id_token(&good, &jwks, &want).unwrap(),
            "did:kith:abc"
        );
        for (claim, value) in [
            ("iss", json!("https://evil.example")),
            ("aud", json!("another")),
            ("aud", json!([CLIENT_ID, "another"])),
            ("azp", json!("another")),
            ("exp", json!(NOW - LEEWAY)),
            ("exp", Value::Null),
            ("iat", json!(NOW + LEEWAY + 1)),
            ("nonce", json!("m")),
            ("nonce", Value::Null),
            ("sub", json!("someone")),
        ] {
            let mut wrong = claims.clone();
            wrong[claim] = value.clone();
            let token = sign(&header, &wrong, &key);
            assert!(
                verify_id_token(&token, &jwks, &want).is_err(),
                "{claim}: {value}"
            );
        }
        for header in [
            json!({"typ": "at+jwt", "kid": "k1"}),
            json!({"typ": "JWT", "kid": "k2"}),
            json!({"typ": "JWT"}),
        ] {
            let token = sign(&header, &claims, &key);
            assert!(verify_id_token(&token, &jwks, &want).is_err(), "{header}");
        }
        // Another key under the hub's key id, and a token without a signature.
        let forged = sign(&header, &claims, &SecretKey::generate(KeyType::Ed25519));
        assert!(verify_id_token(&forged, &jwks, &want).is_err());
        let unsigned = format!("{}.", good.rsplit_once('.').unwrap().0);
        assert!(verify_id_token(&unsigned, &jwks, &want).is_err());
    }

    #[test]
    fn a_sign_in_derives_distinct_values_from_its_secret() {
        let (a, b) = (Flow::new(&[1; 32]), Flow::new(&[2; 32]));
        assert_eq!(a.verifier.len(), 43);
        assert!(a.state != a.nonce && a.nonce != a.verifier && a.state != b.state);
    }
}
