//! The Kith hub inside this process (`docs/design.md`, "Web app and JMAP"). It answers
//! its own paths on the app's origin, which is its issuer; the server calls it without a
//! socket.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::Router;
use axum::http::Method;
use data_encoding::BASE64URL_NOPAD;
use kith_core::grants::{Entry, Heartbeat, SignedOp};
use kith_core::kel::{Event, KeyState};
use kith_core::vault::Signer;
use kith_hub::oidc::{Client, Consent};
use kith_hub::{Hub, HubConfig};
use openworkplace_mail::LogSource;
use openworkplace_mail::grants::{GrantHub, Refused};
use zeroize::Zeroizing;

use crate::config::PublicUrl;
use crate::error::Error;

/// The OpenID Connect client the server is.
pub const CLIENT_ID: &str = "openworkplace-web";
/// Between removals of the hub's expired sessions and codes.
const SWEEP_INTERVAL: Duration = Duration::from_secs(60);

/// What a request for the hub is, which decides what is checked before it is passed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubRoute {
    /// Passed on as it is.
    Open,
    /// A step toward a new identity, which invitation-only sign-up guards.
    SignUp,
    /// The step that makes the identity, which uses an invitation up.
    SignUpFinish,
    /// Publishing the key log of this identity.
    KeyLog(String),
    /// A path of the hub that this origin does not serve.
    Closed,
}

/// The hub's routes that are served, which are those its pages and the web client use:
/// sign-up, sign-in, key logs, joining a device and signing in with a phone. `*` is one
/// segment. Its token, registration, enrolment, challenge, profile, operator, registry,
/// grant and directory routes are not served; the server asks for tokens in process.
const GET: [&str; 17] = [
    ".well-known/openid-configuration",
    ".well-known/oauth-authorization-server",
    ".well-known/jwks.json",
    "whoami",
    "login",
    "signup",
    "oauth/authorize",
    "oauth/logout",
    "oauth/consent",
    "join/*",
    "join/*/qr.svg",
    "handoff/*",
    "handoff/*/qr.svg",
    "v1/join/*",
    "v1/handoff/*",
    "v1/kel/*",
    "v1/work/*",
];
const POST: [&str; 18] = [
    "whoami",
    "oauth/login",
    "oauth/consent",
    "v1/signup",
    "v1/signup/check",
    "v1/signup/*/key",
    "v1/signup/*/sig",
    "v1/work",
    "v1/join",
    "v1/join/invite",
    "v1/join/*/claim",
    "v1/join/*/device",
    "v1/join/*/approve",
    "v1/join/*/pop",
    "v1/handoff",
    "v1/handoff/*/approve",
    "v1/handoff/*/deny",
    "v1/handoff/*/finish",
];
/// Single paths and trees that are the hub's, served or not. The rest is the app's.
const OWN_PATHS: [&str; 6] = [
    ".well-known/openid-configuration",
    ".well-known/oauth-authorization-server",
    ".well-known/jwks.json",
    "whoami",
    "login",
    "signup",
];
const OWN_TREES: [&str; 6] = ["oauth", "join", "enroll", "handoff", "signup", "v1"];

fn matches(pattern: &str, path: &str) -> bool {
    let (mut pattern, mut path) = (pattern.split('/'), path.split('/'));
    loop {
        match (pattern.next(), path.next()) {
            (None, None) => return true,
            (Some("*"), Some(segment)) if !segment.is_empty() => {}
            (Some(want), Some(segment)) if want == segment => {}
            _ => return false,
        }
    }
}

/// The identity a path segment names, as the hub will read it.
fn named(segment: &str) -> String {
    segment.replace("%3A", ":").replace("%3a", ":")
}

/// What the request is to the hub; `None` if the path is not the hub's.
pub fn hub_route(method: &Method, path: &str) -> Option<HubRoute> {
    let path = path.strip_prefix('/')?;
    let own = OWN_PATHS.contains(&path)
        || path
            .split_once('/')
            .is_some_and(|(tree, _)| OWN_TREES.contains(&tree));
    if !own {
        return None;
    }
    let listed = |list: &[&str]| list.iter().any(|pattern| matches(pattern, path));
    Some(match *method {
        Method::GET | Method::HEAD if path == "signup" => HubRoute::SignUp,
        Method::GET | Method::HEAD if listed(&GET) => HubRoute::Open,
        Method::POST if matches("v1/signup/*/sig", path) => HubRoute::SignUpFinish,
        Method::POST if path == "v1/signup" || path.starts_with("v1/signup/") && listed(&POST) => {
            HubRoute::SignUp
        }
        Method::POST if listed(&POST) => HubRoute::Open,
        Method::PUT if matches("v1/kel/*", path) => {
            HubRoute::KeyLog(named(path.trim_start_matches("v1/kel/")))
        }
        _ => HubRoute::Closed,
    })
}

/// The hub.
pub struct EmbeddedHub {
    hub: Arc<Hub>,
    router: Router,
    /// Proves to the hub's token endpoint that the caller is this process.
    client_secret: Zeroizing<String>,
}

impl EmbeddedHub {
    /// Open the hub whose data is in `data`, made if it is not there, as the issuer
    /// `public`, with browser sign-up on and this server as its one client.
    pub async fn open(
        public: &PublicUrl,
        data: &Path,
        behind_proxy: bool,
    ) -> Result<Arc<Self>, Error> {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        // The hub's signing keys are in it.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(data)
            .map_err(|e| Error::Hub(format!("cannot create its data directory: {}", e.kind())))?;

        let client_secret = Zeroizing::new(BASE64URL_NOPAD.encode(&super::random()?));
        let mut config = HubConfig::new(public.origin(), data);
        // Who gets through to it is this server's to say (`front`).
        config.signup = true;
        config.behind_proxy = behind_proxy;
        config.clients = vec![Client {
            client_id: CLIENT_ID.into(),
            client_secret: Some(client_secret.to_string()),
            name: Some("OpenWorkplace".into()),
            redirect_uris: vec![format!("{}/auth/callback", public.origin())],
            post_logout_redirect_uris: vec![format!("{}/", public.origin())],
            id_token_signed_response_alg: "EdDSA".into(),
            // The app is the hub's own.
            consent: Consent::Implied,
            ..Client::default()
        }];
        // Reads files and makes keys at the first start, which takes a while.
        let hub = tokio::task::spawn_blocking(move || Hub::open(config))
            .await
            .map_err(|_| Error::Hub("it failed while starting".into()))?
            .map_err(|e| Error::Hub(format!("{e:#}")))?;
        Ok(Arc::new(EmbeddedHub {
            router: kith_hub::router(hub.clone()),
            hub,
            client_secret,
        }))
    }

    /// The hub's own routes.
    pub fn router(&self) -> Router {
        self.router.clone()
    }

    /// The secret of [`CLIENT_ID`], new at each start.
    pub fn client_secret(&self) -> &str {
        &self.client_secret
    }

    /// The hub's key logs, for the directory.
    pub fn log_source(&self) -> Arc<dyn LogSource> {
        Arc::new(Logs(self.hub.clone()))
    }

    /// Remove what has expired in the hub's store, now and then, until `stop`.
    pub async fn sweeper(self: Arc<Self>, stop: impl Future<Output = ()>) {
        let mut ticks = tokio::time::interval(SWEEP_INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let work = async {
            loop {
                ticks.tick().await;
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .and_then(|d| i64::try_from(d.as_secs()).ok());
                if let Some(now) = now
                    && let Err(e) = self.hub.store.sweep(now)
                {
                    tracing::error!("the hub's sweep failed: {e}");
                }
            }
        };
        tokio::select! {
            () = work => {}
            () = stop => {}
        }
    }
}

/// The grant logs of the embedded hub, in this process.
impl GrantHub for EmbeddedHub {
    fn key_log(&self, did: &str) -> Option<Vec<Event>> {
        self.hub.get_kel(did)
    }

    fn entries_after(&self, org: &str, after: u64) -> Result<Vec<Entry>, String> {
        self.hub
            .grants
            .store
            .entries_after(org, after, usize::MAX)
            .map_err(|e| format!("{e:#}"))
    }

    // The hub signs heartbeats itself only when it runs on its own.
    fn heartbeat(&self, org: &str) -> Result<Heartbeat, String> {
        self.hub.beat_grants(org, None).map_err(|e| e.2)
    }

    fn sequencer(&self) -> &dyn Signer {
        &self.hub.grants.sequencer
    }

    fn sequence(&self, org: &str, ops: Vec<SignedOp>) -> Result<Entry, Refused> {
        self.hub.sequence_ops(org, ops).map_err(|e| Refused {
            code: e.1,
            detail: e.2,
        })
    }
}

impl EmbeddedHub {
    /// Publish a key log, which must extend the one held.
    pub fn publish(&self, did: &str, log: Vec<Event>) -> Result<KeyState, Error> {
        self.hub.put_kel(did, log).map_err(|e| Error::Hub(e.2))
    }

    /// The id of the hub's sequencer key, which an org adds to its key log.
    pub fn sequencer_key(&self) -> &str {
        &self.hub.grants.sequencer.id
    }

    /// The sequencer's signature over an event that adds it.
    pub fn sign_event(&self, event: &mut Event) -> Result<(), Error> {
        event
            .sign(&self.hub.grants.sequencer)
            .map_err(|e| Error::Hub(e.to_string()))
    }
}

struct Logs(Arc<Hub>);

#[async_trait]
impl LogSource for Logs {
    async fn fetch(&self, did: &str) -> Result<Vec<Event>, String> {
        self.0
            .get_kel(did)
            .ok_or_else(|| "the hub has no log of this identity".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hub_gets_what_the_app_uses_and_nothing_else() {
        let get = |path| hub_route(&Method::GET, path);
        let post = |path| hub_route(&Method::POST, path);
        for path in [
            "/join/abc",
            "/v1/join/abc",
            "/v1/kel/did:kith:a",
            "/oauth/authorize",
            "/whoami",
            "/.well-known/jwks.json",
        ] {
            assert_eq!(get(path), Some(HubRoute::Open), "{path}");
        }
        for path in [
            "/oauth/login",
            "/v1/join",
            "/v1/join/abc/pop",
            "/v1/handoff",
        ] {
            assert_eq!(post(path), Some(HubRoute::Open), "{path}");
        }
        assert_eq!(get("/signup"), Some(HubRoute::SignUp));
        for path in ["/v1/signup", "/v1/signup/check", "/v1/signup/abc/key"] {
            assert_eq!(post(path), Some(HubRoute::SignUp), "{path}");
        }
        assert_eq!(post("/v1/signup/abc/sig"), Some(HubRoute::SignUpFinish));
        assert_eq!(
            hub_route(&Method::PUT, "/v1/kel/did%3Akith%3aab"),
            Some(HubRoute::KeyLog("did:kith:ab".into()))
        );
        for (method, path) in [
            (Method::GET, "/v1/admin/stats"),
            (Method::GET, "/v1/signup"),
            (Method::GET, "/v1/kel/"),
            (Method::GET, "/v1/kel/a/b"),
            (Method::GET, "/enroll/abc"),
            (Method::GET, "/signup/"),
            (Method::POST, "/oauth/token"),
            (Method::POST, "/oauth/register"),
            (Method::POST, "/v1/auth/challenge"),
            (Method::POST, "/v1/signup/abc/other"),
            (Method::POST, "/v1/join//claim"),
            (Method::PUT, "/v1/kel/a/b"),
            (Method::PUT, "/v1/blocks"),
            (Method::DELETE, "/v1/kel/did:kith:a"),
            (Method::OPTIONS, "/v1/join"),
        ] {
            assert_eq!(
                hub_route(&method, path),
                Some(HubRoute::Closed),
                "{method} {path}"
            );
        }
        for path in [
            "/",
            "/index.html",
            "/auth/login",
            "/api/session",
            "/jmap/api",
            "/.well-known/jmap",
            "/invite/abc",
            "/livez",
            "/signup.js",
            "/oauth",
        ] {
            assert_eq!(get(path), None, "{path}");
        }
    }
}
