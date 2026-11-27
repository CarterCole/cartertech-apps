//! The Kith hub inside this process (`docs/design.md`, "Web app and JMAP"). It answers
//! its own paths on the app's origin, which is its issuer; the server calls it without a
//! socket.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::Router;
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

/// The hub's paths that this origin serves: sign-up, sign-in, sessions, key logs and
/// joining a device. Its operator, registry, grant and directory routes are not served.
const PATHS: [&str; 6] = [
    "/.well-known/openid-configuration",
    "/.well-known/oauth-authorization-server",
    "/.well-known/jwks.json",
    "/whoami",
    "/login",
    "/signup",
];
const PREFIXES: [&str; 14] = [
    "/oauth/",
    "/join/",
    "/enroll/",
    "/handoff/",
    "/v1/signup",
    "/v1/join",
    "/v1/enroll",
    "/v1/handoff",
    "/v1/kel/",
    "/v1/profile/",
    "/v1/whoami",
    "/v1/auth/",
    "/v1/account/",
    "/v1/work",
];

/// Whether a request for this path is the hub's.
pub fn is_hub_path(path: &str) -> bool {
    PATHS.contains(&path)
        || PREFIXES.iter().any(|prefix| {
            path.strip_prefix(prefix).is_some_and(|rest| {
                prefix.ends_with('/') || rest.is_empty() || rest.starts_with('/')
            })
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
    pub async fn open(public: &PublicUrl, data: &Path) -> Result<Arc<Self>, Error> {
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
        config.signup = true;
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
    fn the_hub_gets_its_paths_and_no_others() {
        for path in [
            "/signup",
            "/v1/signup",
            "/v1/signup/abc/key",
            "/oauth/authorize",
            "/join/abc",
            "/v1/join/abc/pop",
            "/v1/kel/did:kith:a",
            "/whoami",
            "/.well-known/jwks.json",
        ] {
            assert!(is_hub_path(path), "{path}");
        }
        for path in [
            "/",
            "/index.html",
            "/auth/login",
            "/api/session",
            "/jmap/api",
            "/.well-known/jmap",
            "/livez",
            "/v1/admin/stats",
            "/v1/domains/attest",
            "/v1/contacts",
            "/v1/grants/x",
            "/v1/blocks",
            "/v1/joint",
            "/signup.js",
            "/oauth",
        ] {
            assert!(!is_hub_path(path), "{path}");
        }
    }
}
