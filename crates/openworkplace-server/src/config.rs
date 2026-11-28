//! Settings, all from the environment so that a container needs no config file. Secrets
//! come from files (`*_FILE`, for Docker and Kubernetes secrets). Errors name a variable
//! and never its value.

use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use data_encoding::HEXLOWER;
use openworkplace_mail::smtp::TlsError;
use openworkplace_mail::{BindingKey, TlsCertificate};
use openworkplace_types::address::is_domain;
use reqwest::Url;
use zeroize::Zeroizing;

use crate::error::Error;
use crate::web::limits::Limits;
use crate::{hub, outbound};

const DATABASE_URL: &str = "OPENWORKPLACE_DATABASE_URL";
const OWNER_URL: &str = "OPENWORKPLACE_DATABASE_OWNER_URL";
const RUNTIME_ROLE: &str = "OPENWORKPLACE_DATABASE_RUNTIME_ROLE";
const BINDING_KEY_FILE: &str = "OPENWORKPLACE_BINDING_KEY_FILE";
const HUB_URL: &str = "OPENWORKPLACE_KITH_HUB_URL";
const MAX_AGE: &str = "OPENWORKPLACE_KEY_LOG_MAX_AGE_SECS";
const TLS_CERT_FILE: &str = "OPENWORKPLACE_TLS_CERT_FILE";
const TLS_KEY_FILE: &str = "OPENWORKPLACE_TLS_KEY_FILE";
const TLS_SELF_SIGNED: &str = "OPENWORKPLACE_TLS_SELF_SIGNED";
const APP_LISTEN: &str = "OPENWORKPLACE_APP_LISTEN";
const APP_INSECURE: &str = "OPENWORKPLACE_APP_ALLOW_INSECURE_PUBLIC";
const PUBLIC_URL: &str = "OPENWORKPLACE_PUBLIC_URL";
const WEB_DIR: &str = "OPENWORKPLACE_WEB_DIR";
const HUB_DATA_DIR: &str = "OPENWORKPLACE_HUB_DATA_DIR";
const TRIAL: &str = "OPENWORKPLACE_TRIAL";
const TRIAL_DOMAIN: &str = "OPENWORKPLACE_TRIAL_DOMAIN";
const APP_LIMITS: &str = "OPENWORKPLACE_APP_LIMITS";
const BEHIND_PROXY: &str = "OPENWORKPLACE_APP_BEHIND_PROXY";
const SIGNUP: &str = "OPENWORKPLACE_SIGNUP";
const HTTP_LISTEN: &str = "OPENWORKPLACE_HTTP_LISTEN";
const KEY_STATE_DIR: &str = "OPENWORKPLACE_KEY_STATE_DIR";

/// A source of settings: the process environment, or a map in tests.
pub struct Env(HashMap<String, String>);

fn bad(text: impl Into<String>) -> Error {
    Error::Config(text.into())
}

/// Whether a Postgres URL carries a password, in the authority or as a parameter.
fn url_has_password(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (location, query) = rest.split_once('?').unwrap_or((rest, ""));
    // An unescaped `/` or `@` in a password must not hide it, so the user information
    // is everything before the last `@`.
    let in_authority = location
        .rsplit_once('@')
        .is_some_and(|(user, _)| user.contains(':'));
    in_authority
        || query
            .split('&')
            .any(|p| p.split('=').next() == Some("password"))
}

impl Env {
    /// The process environment.
    pub fn from_process() -> Self {
        Env(std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect())
    }

    /// A fixed set.
    #[cfg(test)]
    pub fn from_pairs(pairs: &[(&str, &str)]) -> Self {
        Env(pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect())
    }

    /// A setting. An empty value counts as unset.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .get(name)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    /// A boolean: exactly `0`, `false`, `1` or `true`.
    pub fn flag(&self, name: &str) -> Result<bool, Error> {
        match self.get(name) {
            None | Some("0" | "false") => Ok(false),
            Some("1" | "true") => Ok(true),
            Some(_) => Err(bad(format!("{name} must be true or false"))),
        }
    }

    fn address(&self, name: &str, default: &str) -> Result<SocketAddr, Error> {
        self.get(name)
            .unwrap_or(default)
            .parse()
            .map_err(|_| bad(format!("{name} must be an IP address and a port")))
    }

    /// This server's host name.
    pub fn hostname(&self) -> Result<String, Error> {
        let name = self.get("OPENWORKPLACE_HOSTNAME").unwrap_or("localhost");
        // The name goes into protocol lines and header fields.
        if !is_domain(name) {
            return Err(bad("OPENWORKPLACE_HOSTNAME must be a host name"));
        }
        Ok(name.to_ascii_lowercase())
    }

    /// The Postgres URL of the restricted role the application runs as.
    pub fn database_url(&self) -> Result<Zeroizing<String>, Error> {
        self.postgres_url(DATABASE_URL)
    }

    /// The Postgres URL of the role that owns the schema, which only `migrate` reads.
    pub fn database_owner_url(&self) -> Result<Zeroizing<String>, Error> {
        self.postgres_url(OWNER_URL)
    }

    /// The runtime role `migrate` grants to, if named; otherwise the one the runtime
    /// URL connects as.
    pub fn runtime_role(&self) -> Option<&str> {
        self.get(RUNTIME_ROLE)
    }

    /// A Postgres URL: from `*_FILE`, or from the variable if it holds no password,
    /// which would show in the process environment and in `docker inspect`.
    fn postgres_url(&self, name: &str) -> Result<Zeroizing<String>, Error> {
        let file = format!("{name}_FILE");
        if let Some(path) = self.get(&file) {
            let text = Zeroizing::new(
                std::fs::read_to_string(path)
                    .map_err(|e| bad(format!("{file}: cannot read the file: {}", e.kind())))?,
            );
            let text = Zeroizing::new(text.trim_end_matches(['\n', '\r']).to_owned());
            if text.is_empty() {
                return Err(bad(format!("{file}: the file is empty")));
            }
            return Ok(text);
        }
        match self.get(name) {
            None => Err(bad(format!("{file} is required"))),
            Some(url) if url_has_password(url) => Err(bad(format!(
                "{name} holds a password; put the URL in a file and set {file}"
            ))),
            Some(url) => Ok(Zeroizing::new(url.to_owned())),
        }
    }

    /// The secret that binds accounts to identities and addresses to accounts:
    /// 64 hex digits in a file.
    pub fn binding_key(&self) -> Result<BindingKey, Error> {
        self.secret_key(BINDING_KEY_FILE, "openworkplace binding-key new")
            .map(BindingKey::from_bytes)
    }

    /// 32 secret bytes from the file `name` points at, written as 64 hex digits.
    pub fn secret_key(&self, name: &str, made_by: &str) -> Result<[u8; 32], Error> {
        let path = self
            .get(name)
            .ok_or_else(|| bad(format!("{name} is required")))?;
        let text = Zeroizing::new(
            std::fs::read_to_string(path)
                .map_err(|e| bad(format!("{name}: cannot read the file: {}", e.kind())))?,
        );
        let bytes = Zeroizing::new(
            HEXLOWER
                .decode(text.trim_end().as_bytes())
                .unwrap_or_default(),
        );
        <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| {
            bad(format!(
                "{name}: the file must hold 64 lower-case hex digits ({made_by})"
            ))
        })
    }

    /// The Kith hub that key logs are fetched from, if one is configured.
    pub fn hub(&self) -> Result<Option<HubConfig>, Error> {
        let max_age = self.key_log_max_age()?;
        let Some(url) = self.get(HUB_URL) else {
            return Ok(None);
        };
        let url = hub::base_url(url).ok_or_else(|| {
            bad(format!(
                "{HUB_URL} must be an https URL (http only to localhost), without \
                 credentials or a query"
            ))
        })?;
        Ok(Some(HubConfig { url, max_age }))
    }

    /// The age at which a key log the hub has not confirmed again is stale.
    pub fn key_log_max_age(&self) -> Result<Duration, Error> {
        self.get(MAX_AGE)
            .unwrap_or("120")
            .parse::<u64>()
            .ok()
            .filter(|s| (1..=86_400).contains(s))
            .map(Duration::from_secs)
            .ok_or_else(|| bad(format!("{MAX_AGE} must be 1 to 86400 seconds")))
    }

    /// The origin browsers use.
    pub fn public_url(&self) -> Result<PublicUrl, Error> {
        PublicUrl::parse(self.get(PUBLIC_URL).unwrap_or("http://localhost:8080")).ok_or_else(|| {
            bad(format!(
                "{PUBLIC_URL} must be an http or https origin, such as \
                 https://mail.example.com, with no path, query or credentials"
            ))
        })
    }

    /// The web listener and the app on it.
    pub fn web(&self) -> Result<WebConfig, Error> {
        let listen = self.address(APP_LISTEN, "127.0.0.1:8080")?;
        let public = self.public_url()?;
        let insecure = self.flag(APP_INSECURE)?;
        if !is_loopback(listen) && !public.is_https() && !insecure {
            return Err(bad(format!(
                "{APP_LISTEN} is not a loopback address, so the app needs an https \
                 {PUBLIC_URL} (behind a TLS proxy), or set {APP_INSECURE}=true to serve \
                 sign-in and session cookies in plain HTTP to whoever can reach it"
            )));
        }
        let hub_data = self.get(HUB_DATA_DIR).map(PathBuf::from);
        if hub_data.is_some() {
            if !cfg!(feature = "embedded-hub") {
                return Err(bad(format!(
                    "{HUB_DATA_DIR} is set, but this build has no embedded hub (cargo \
                     feature embedded-hub)"
                )));
            }
            if self.get(HUB_URL).is_some() {
                return Err(bad(format!(
                    "set either {HUB_DATA_DIR} (the embedded hub) or {HUB_URL}, not both"
                )));
            }
        }
        let domain = self.get(TRIAL_DOMAIN).unwrap_or("openworkplace.test");
        if !is_domain(domain) {
            return Err(bad(format!("{TRIAL_DOMAIN} must be a host name")));
        }
        let trial = if self.flag(TRIAL)? {
            if hub_data.is_none() {
                return Err(bad(format!(
                    "{TRIAL} needs the embedded hub: set {HUB_DATA_DIR}"
                )));
            }
            Some(domain.to_ascii_lowercase())
        } else {
            None
        };
        let signup = match self.get(SIGNUP) {
            // Anyone may try the server out; otherwise only whom the operator invites.
            None if trial.is_some() => Signup::Open,
            None | Some("invite") => Signup::Invite,
            Some("open") => Signup::Open,
            Some(_) => return Err(bad(format!("{SIGNUP} must be open or invite"))),
        };
        let limits = Limits::parse(self.get(APP_LIMITS).unwrap_or(""))
            .map_err(|e| bad(format!("{APP_LIMITS}: {e}")))?;
        Ok(WebConfig {
            behind_proxy: self.flag(BEHIND_PROXY)?,
            signup,
            limits,
            listen,
            public,
            files: self.get(WEB_DIR).map(PathBuf::from),
            hub_data,
            trial,
        })
    }

    /// The certificate and key of STARTTLS: both files, a self-signed one for trials, or
    /// neither.
    pub fn tls(&self) -> Result<Option<Arc<TlsCertificate>>, Error> {
        if self.flag(TLS_SELF_SIGNED)? {
            if self.get(TLS_CERT_FILE).is_some() || self.get(TLS_KEY_FILE).is_some() {
                return Err(bad(format!(
                    "set either {TLS_SELF_SIGNED} or the certificate files, not both"
                )));
            }
            let host = self.get("OPENWORKPLACE_HOSTNAME").unwrap_or("localhost");
            return self_signed(host).map(Some);
        }
        let (certificate, key) = match (self.get(TLS_CERT_FILE), self.get(TLS_KEY_FILE)) {
            (None, None) => return Ok(None),
            (Some(certificate), Some(key)) => (certificate, key),
            _ => {
                return Err(bad(format!(
                    "{TLS_CERT_FILE} and {TLS_KEY_FILE} must be set together"
                )));
            }
        };
        TlsCertificate::load(Path::new(certificate), Path::new(key))
            .map(Some)
            .map_err(|e| {
                let name = match e {
                    TlsError::Certificate(_) => TLS_CERT_FILE.to_owned(),
                    TlsError::Key(_) => TLS_KEY_FILE.to_owned(),
                    _ => format!("{TLS_CERT_FILE} and {TLS_KEY_FILE}"),
                };
                bad(format!("{name}: {e}"))
            })
    }

    /// Where what must not go back with the database is remembered: the directory
    /// named, or `key-state` among the blobs; none if neither is set.
    pub fn key_state_dir(&self) -> Option<PathBuf> {
        match self.get(KEY_STATE_DIR) {
            Some(dir) => Some(PathBuf::from(dir)),
            None => self.blob_dir().ok().map(|blobs| blobs.join("key-state")),
        }
    }

    /// Where this server's `/readyz` is: the health listener's address if there is
    /// one, else the web listener's.
    pub fn health_target(&self) -> Result<SocketAddr, Error> {
        if self.get(HTTP_LISTEN).is_some() {
            return self.address(HTTP_LISTEN, "");
        }
        self.address(APP_LISTEN, "127.0.0.1:8080")
    }

    /// The directory of the blob store.
    pub fn blob_dir(&self) -> Result<PathBuf, Error> {
        self.get("OPENWORKPLACE_BLOB_DIR")
            .map(PathBuf::from)
            .ok_or_else(|| bad("OPENWORKPLACE_BLOB_DIR is required"))
    }
}

/// A hub to fetch key logs from.
#[derive(Debug, Clone)]
pub struct HubConfig {
    /// Its base URL.
    pub url: Url,
    /// The age at which a log it has not confirmed again is stale.
    pub max_age: Duration,
}

/// The origin browsers reach the app at: the issuer of the embedded hub, and what
/// cookies, redirects and absolute URLs are made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicUrl(String);

impl PublicUrl {
    /// An `http` or `https` origin.
    pub fn parse(text: &str) -> Option<PublicUrl> {
        let url = Url::parse(text).ok()?;
        let origin_only = matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path() == "/";
        origin_only.then(|| PublicUrl(url.origin().ascii_serialization()))
    }

    /// `scheme://host[:port]`, with no slash at the end, as browsers write an origin.
    pub fn origin(&self) -> &str {
        &self.0
    }

    /// Whether browsers reach the app over TLS.
    pub fn is_https(&self) -> bool {
        self.0.starts_with("https://")
    }
}

/// Who may make an identity on the embedded hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signup {
    /// Anyone who reaches it.
    Open,
    /// Whoever holds an unused invitation.
    Invite,
}

/// The web listener and the app on it.
#[derive(Debug, Clone)]
// Without the embedded hub there is no app to use the last three.
#[cfg_attr(not(feature = "embedded-hub"), allow(dead_code))]
pub struct WebConfig {
    /// Where it listens.
    pub listen: SocketAddr,
    /// Its public origin.
    pub public: PublicUrl,
    /// The web client's built files.
    pub files: Option<PathBuf>,
    /// The embedded hub's data directory; none, no hub, and so no sign-in and no API.
    pub hub_data: Option<PathBuf>,
    /// In trial mode, the domain a first sign-in gets an address on.
    pub trial: Option<String>,
    /// Whether every request comes from one reverse proxy, which names the client last
    /// in `X-Forwarded-For`.
    pub behind_proxy: bool,
    /// Who may sign up.
    pub signup: Signup,
    /// How often, how many and how long.
    pub limits: Limits,
}

/// How senders are authenticated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SenderAuth {
    /// SPF, DKIM and DMARC over DNS.
    Dns,
    /// Nothing is checked.
    None,
}

/// Everything `serve` needs.
pub struct ServeConfig {
    /// The Postgres URL. Holds a password, so it is never printed.
    pub database_url: Zeroizing<String>,
    /// The blob directory.
    pub blob_dir: PathBuf,
    /// What is remembered outside the database.
    pub key_state_dir: PathBuf,
    /// The binding secret.
    pub binding_key: BindingKey,
    /// The Kith hub.
    pub hub: Option<HubConfig>,
    /// This server's name.
    pub hostname: String,
    /// The SMTP listener.
    pub smtp_listen: SocketAddr,
    /// The certificate of STARTTLS.
    pub tls: Option<Arc<TlsCertificate>>,
    /// A further listener for the health endpoints alone, on loopback.
    pub health_listen: Option<SocketAddr>,
    /// The web listener.
    pub web: WebConfig,
    /// The age at which a key log is stale.
    #[cfg_attr(not(feature = "embedded-hub"), allow(dead_code))]
    pub key_log_max_age: Duration,
    /// Sender authentication.
    pub auth: SenderAuth,
    /// Between sweeps of abandoned blobs.
    pub sweep_interval: Duration,
    /// Outbound mail; none, nothing is sent.
    pub outbound: Option<outbound::Settings>,
}

impl fmt::Debug for ServeConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServeConfig")
            .field("hostname", &self.hostname)
            .field("smtp_listen", &self.smtp_listen)
            .field("tls", &self.tls)
            .field("health_listen", &self.health_listen)
            .field("web", &self.web)
            .finish_non_exhaustive()
    }
}

/// A certificate made at start, for trials: senders can encrypt, but cannot check who they
/// reach. It lives in memory and changes at each start.
fn self_signed(host: &str) -> Result<Arc<TlsCertificate>, Error> {
    let failed = |e: String| bad(format!("{TLS_SELF_SIGNED}: {e}"));
    let mut names = vec![host.to_owned()];
    if host != "localhost" {
        names.push("localhost".to_owned());
    }
    let made = rcgen::generate_simple_self_signed(names).map_err(|e| failed(e.to_string()))?;
    tracing::warn!(
        "using a self-signed TLS certificate made at start: for trials only, senders cannot verify it"
    );
    TlsCertificate::from_pem(
        made.cert.pem().as_bytes(),
        made.signing_key.serialize_pem().as_bytes(),
    )
    .map_err(|e| failed(e.to_string()))
}

/// Whether only this machine can reach the address.
pub fn is_loopback(address: SocketAddr) -> bool {
    address.ip().to_canonical().is_loopback()
}

impl ServeConfig {
    /// Read and check the settings.
    pub fn read(env: &Env) -> Result<Self, Error> {
        let smtp_listen = env.address("OPENWORKPLACE_SMTP_LISTEN", "127.0.0.1:2525")?;
        let public = env.flag("OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC")?;
        let tls = env.tls()?;
        if !is_loopback(smtp_listen) && tls.is_none() && !public {
            return Err(bad(format!(
                "OPENWORKPLACE_SMTP_LISTEN is not a loopback address, so SMTP needs STARTTLS: \
                 set {TLS_CERT_FILE} and {TLS_KEY_FILE}, or set \
                 OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC=true to accept mail only in \
                 plaintext from the network"
            )));
        }
        let health_listen = env
            .get(HTTP_LISTEN)
            .map(|_| env.address(HTTP_LISTEN, ""))
            .transpose()?;
        if health_listen.is_some_and(|a| !is_loopback(a)) {
            return Err(bad("OPENWORKPLACE_HTTP_LISTEN must be a loopback address"));
        }
        let auth = match env.get("OPENWORKPLACE_SMTP_AUTH").unwrap_or("dns") {
            "dns" => SenderAuth::Dns,
            "none" => SenderAuth::None,
            _ => return Err(bad("OPENWORKPLACE_SMTP_AUTH must be dns or none")),
        };
        let seconds = env
            .get("OPENWORKPLACE_SWEEP_INTERVAL_SECS")
            .unwrap_or("3600")
            .parse::<u64>()
            .ok()
            .filter(|s| (1..=31_536_000).contains(s))
            .ok_or_else(|| {
                bad("OPENWORKPLACE_SWEEP_INTERVAL_SECS must be a number of seconds, at least 1")
            })?;
        Ok(ServeConfig {
            database_url: env.database_url()?,
            blob_dir: env.blob_dir()?,
            key_state_dir: match env.key_state_dir() {
                Some(dir) => dir,
                None => env.blob_dir()?,
            },
            binding_key: env.binding_key()?,
            hub: env.hub()?,
            hostname: env.hostname()?,
            smtp_listen,
            tls,
            health_listen,
            web: env.web()?,
            key_log_max_age: env.key_log_max_age()?,
            auth,
            sweep_interval: Duration::from_secs(seconds),
            outbound: outbound::settings(env)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: [(&str, &str); 2] = [
        ("OPENWORKPLACE_DATABASE_URL", "postgres://localhost/ow"),
        ("OPENWORKPLACE_BLOB_DIR", "/var/lib/ow"),
    ];

    /// A binding key file of the test's own.
    fn key_file(name: &str, content: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("ow-binding-{name}-{}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        path
    }

    fn with(extra: &[(&str, &str)]) -> Result<ServeConfig, Error> {
        static KEY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        let key = KEY.get_or_init(|| key_file("config", &"ab".repeat(32)));
        let binding = [(BINDING_KEY_FILE, key.to_str().unwrap())];
        ServeConfig::read(&Env::from_pairs(&[&BASE[..], &binding, extra].concat()))
    }

    fn refusal(extra: &[(&str, &str)]) -> String {
        with(extra).unwrap_err().to_string()
    }

    #[test]
    fn the_defaults_listen_on_loopback_and_authenticate_over_dns() {
        let c = with(&[]).unwrap();
        assert_eq!(c.smtp_listen.to_string(), "127.0.0.1:2525");
        assert_eq!(c.web.listen.to_string(), "127.0.0.1:8080");
        assert_eq!(c.web.public.origin(), "http://localhost:8080");
        assert_eq!(c.health_listen, None);
        assert!(c.web.hub_data.is_none() && c.web.trial.is_none());
        assert_eq!(c.auth, SenderAuth::Dns);
        assert_eq!(c.hostname, "localhost");
        assert!(with(&[("OPENWORKPLACE_SMTP_LISTEN", "[::1]:25")]).is_ok());
    }

    /// A self-signed certificate and its key, in files of the test's own.
    fn tls_files(name: &str) -> (PathBuf, PathBuf) {
        let issued = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
        (
            key_file(&format!("{name}-cert"), &issued.cert.pem()),
            key_file(&format!("{name}-key"), &issued.signing_key.serialize_pem()),
        )
    }

    #[test]
    fn with_a_certificate_smtp_may_leave_loopback() {
        assert!(with(&[]).unwrap().tls.is_none());
        let (cert, key) = tls_files("public");
        let files = [
            (TLS_CERT_FILE, cert.to_str().unwrap()),
            (TLS_KEY_FILE, key.to_str().unwrap()),
        ];
        for address in ["127.0.0.1:2525", "0.0.0.0:25", "[::]:25"] {
            let listen = ("OPENWORKPLACE_SMTP_LISTEN", address);
            let c = with(&[&files[..], &[listen]].concat()).unwrap();
            assert!(c.tls.is_some(), "{address}");
        }
        std::fs::remove_file(cert).unwrap();
        std::fs::remove_file(key).unwrap();
    }

    #[test]
    fn a_certificate_needs_both_files_and_both_must_be_usable() {
        let (cert, key) = tls_files("half");
        let (cert, key) = (cert.to_str().unwrap(), key.to_str().unwrap());
        for one in [(TLS_CERT_FILE, cert), (TLS_KEY_FILE, key)] {
            let text = refusal(&[one]);
            assert!(text.contains(TLS_CERT_FILE) && text.contains(TLS_KEY_FILE));
            // The override does not excuse half a setting.
            refusal(&[one, ("OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC", "true")]);
        }
        let junk = key_file("junk", "secretmarker");
        let text = refusal(&[
            (TLS_CERT_FILE, cert),
            (TLS_KEY_FILE, junk.to_str().unwrap()),
        ]);
        assert!(text.contains(TLS_KEY_FILE), "{text}");
        assert!(!text.contains("secretmarker"));
        let text = refusal(&[(TLS_CERT_FILE, "/nonexistent"), (TLS_KEY_FILE, key)]);
        assert!(text.contains(TLS_CERT_FILE), "{text}");
        for path in [cert, key] {
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_file(junk).unwrap();
    }

    #[test]
    fn a_self_signed_certificate_is_enough_to_listen_publicly() {
        let c = with(&[
            ("OPENWORKPLACE_SMTP_LISTEN", "0.0.0.0:2525"),
            (TLS_SELF_SIGNED, "true"),
        ])
        .unwrap();
        assert!(c.tls.is_some());
        let (cert, key) = tls_files("both");
        let text = refusal(&[
            (TLS_SELF_SIGNED, "true"),
            (TLS_CERT_FILE, cert.to_str().unwrap()),
            (TLS_KEY_FILE, key.to_str().unwrap()),
        ]);
        assert!(text.contains(TLS_SELF_SIGNED), "{text}");
    }

    #[test]
    fn smtp_leaves_loopback_without_tls_only_when_a_setting_says_so() {
        for address in ["0.0.0.0:25", "[::]:25", "192.0.2.1:25"] {
            let listen = ("OPENWORKPLACE_SMTP_LISTEN", address);
            let text = refusal(&[listen]);
            assert!(text.contains("OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC"));
            assert!(text.contains(TLS_CERT_FILE) && text.contains(TLS_KEY_FILE));
            assert!(
                refusal(&[
                    listen,
                    ("OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC", "false")
                ])
                .contains("STARTTLS")
            );
            assert!(
                with(&[
                    listen,
                    ("OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC", "true")
                ])
                .is_ok()
            );
        }
        assert!(
            refusal(&[("OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC", "yes")])
                .contains("true or false")
        );
    }

    #[test]
    fn the_health_endpoint_stays_on_loopback() {
        let text = refusal(&[
            ("OPENWORKPLACE_HTTP_LISTEN", "0.0.0.0:8080"),
            ("OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC", "true"),
        ]);
        assert!(text.contains("OPENWORKPLACE_HTTP_LISTEN"));
    }

    #[test]
    fn the_app_leaves_loopback_only_behind_https_or_when_told_to() {
        let insecure = (APP_INSECURE, "true");
        for address in ["0.0.0.0:8080", "[::]:8080", "192.0.2.1:80"] {
            let listen = (APP_LISTEN, address);
            let text = refusal(&[listen]);
            assert!(
                text.contains(PUBLIC_URL) && text.contains(APP_INSECURE),
                "{text}"
            );
            refusal(&[listen, (PUBLIC_URL, "http://mail.example.com")]);
            refusal(&[listen, (APP_INSECURE, "false")]);
            assert!(with(&[listen, insecure]).is_ok());
            assert!(with(&[listen, (PUBLIC_URL, "https://mail.example.com")]).is_ok());
        }
        assert!(with(&[(APP_LISTEN, "[::1]:9000")]).is_ok());
    }

    #[test]
    fn the_public_url_is_an_origin() {
        for (given, origin) in [
            ("http://localhost:8080/", "http://localhost:8080"),
            ("https://Mail.Example.com:443", "https://mail.example.com"),
        ] {
            let c = with(&[(PUBLIC_URL, given)]).unwrap();
            assert_eq!(c.web.public.origin(), origin);
        }
        for bad in [
            "mail.example.com",
            "ftp://example.com",
            "https://example.com/app",
            "https://user@example.com",
            "https://example.com/?a",
            "https://example.com/#a",
        ] {
            assert!(refusal(&[(PUBLIC_URL, bad)]).contains(PUBLIC_URL), "{bad}");
        }
    }

    #[test]
    fn the_embedded_hub_and_trial_mode_need_each_other_in_order() {
        let data = (HUB_DATA_DIR, "/var/lib/ow/hub");
        assert!(refusal(&[(TRIAL, "true")]).contains(HUB_DATA_DIR));
        assert!(refusal(&[(TRIAL_DOMAIN, "a b")]).contains(TRIAL_DOMAIN));
        if cfg!(feature = "embedded-hub") {
            let c = with(&[data, (TRIAL, "true")]).unwrap();
            assert_eq!(c.web.trial.as_deref(), Some("openworkplace.test"));
            assert!(with(&[data]).unwrap().web.trial.is_none());
            let text = refusal(&[data, (HUB_URL, "https://accounts.example.com")]);
            assert!(text.contains(HUB_DATA_DIR) && text.contains(HUB_URL));
        } else {
            assert!(refusal(&[data]).contains("embedded-hub"));
        }
    }

    #[test]
    fn the_hub_is_optional_its_bound_is_120_seconds_and_plain_http_stays_local() {
        assert!(with(&[]).unwrap().hub.is_none());
        let url = (HUB_URL, "https://accounts.example.com");
        let hub = with(&[url]).unwrap().hub.unwrap();
        assert_eq!(hub.max_age, Duration::from_secs(120));
        let hub = with(&[url, (MAX_AGE, "30")]).unwrap().hub.unwrap();
        assert_eq!(hub.max_age, Duration::from_secs(30));
        assert!(refusal(&[(HUB_URL, "http://accounts.example.com")]).contains(HUB_URL));
        for bad in ["0", "86401", "soon"] {
            assert!(refusal(&[url, (MAX_AGE, bad)]).contains(MAX_AGE), "{bad}");
        }
    }

    #[test]
    fn the_binding_key_comes_from_a_file_and_never_shows() {
        let env = Env::from_pairs(&BASE);
        let e = env.binding_key().map(|_| ()).unwrap_err().to_string();
        assert!(e.contains(BINDING_KEY_FILE));
        let path = key_file("bad", "secretmarker");
        let e = refusal(&[(BINDING_KEY_FILE, path.to_str().unwrap())]);
        assert!(e.contains("64 lower-case hex"), "{e}");
        assert!(!e.contains("secretmarker"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_owner_url_is_a_setting_of_its_own_with_the_same_rules() {
        let env = Env::from_pairs(&BASE);
        let e = env.database_owner_url().unwrap_err().to_string();
        assert!(e.contains("OPENWORKPLACE_DATABASE_OWNER_URL_FILE"), "{e}");
        let env = Env::from_pairs(&[(OWNER_URL, "postgres://ow:hunter2secret@localhost/ow")]);
        let e = env.database_owner_url().unwrap_err().to_string();
        assert!(e.contains("OPENWORKPLACE_DATABASE_OWNER_URL_FILE"), "{e}");
        assert!(!e.contains("hunter2"));
        let env = Env::from_pairs(&[(OWNER_URL, "postgres://ow@localhost/ow")]);
        assert!(env.database_owner_url().is_ok());
        assert!(env.database_url().is_err());
    }

    #[test]
    fn unusable_values_are_refused() {
        for (name, value) in [
            ("OPENWORKPLACE_SMTP_LISTEN", "localhost:25"),
            ("OPENWORKPLACE_SMTP_AUTH", "off"),
            ("OPENWORKPLACE_SWEEP_INTERVAL_SECS", "0"),
            ("OPENWORKPLACE_HOSTNAME", "mx\r\nX: y"),
        ] {
            assert!(refusal(&[(name, value)]).contains(name), "{name}");
        }
    }

    #[test]
    fn a_password_comes_only_from_a_file_and_never_shows() {
        for url in [
            "postgres://ow:hunter2secret@localhost/ow",
            "postgres://ow:hunter2/se@cret@localhost/ow",
            "postgres://localhost/ow?password=hunter2secret",
        ] {
            let env = Env::from_pairs(&[("OPENWORKPLACE_DATABASE_URL", url)]);
            let text = env.database_url().unwrap_err().to_string();
            assert!(text.contains("OPENWORKPLACE_DATABASE_URL_FILE"), "{url}");
            assert!(!text.contains("hunter2"));
        }
        assert!(!url_has_password("postgres://ow@localhost:5432/ow"));

        let path = std::env::temp_dir().join(format!("ow-url-{}", std::process::id()));
        std::fs::write(&path, "postgres://ow:hunter2secret@localhost/ow\n").unwrap();
        let file = path.to_str().unwrap();
        let binding = key_file("password", &"cd".repeat(32));
        let c = ServeConfig::read(&Env::from_pairs(&[
            ("OPENWORKPLACE_DATABASE_URL_FILE", file),
            ("OPENWORKPLACE_BLOB_DIR", "/var/lib/ow"),
            (BINDING_KEY_FILE, binding.to_str().unwrap()),
        ]))
        .unwrap();
        std::fs::remove_file(binding).unwrap();
        assert_eq!(
            c.database_url.as_str(),
            "postgres://ow:hunter2secret@localhost/ow"
        );
        assert!(!format!("{c:?}").contains("hunter2"));
        std::fs::write(&path, "\n").unwrap();
        let env = Env::from_pairs(&[("OPENWORKPLACE_DATABASE_URL_FILE", file)]);
        assert!(
            env.database_url()
                .unwrap_err()
                .to_string()
                .contains("empty")
        );
        std::fs::remove_file(path).unwrap();
    }
}
