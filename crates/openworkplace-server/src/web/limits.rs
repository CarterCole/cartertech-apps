//! The web listener's limits (`docs/design.md`, "Web listener limits"): how often a
//! client or an account may do a thing, who a request comes from, and how many
//! connections and how much time a client gets. Counts live in this process and start
//! again with it.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::http::{HeaderMap, Method};
use openworkplace_types::AccountId;
use tokio::time::Instant;

/// The most clients and accounts counted at once.
const MAX_COUNTED: usize = 50_000;

/// At most `max` in any `window`, refilling evenly; a `max` of 0 is no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    pub max: u32,
    pub window: Duration,
}

const fn per(max: u32, seconds: u64) -> Quota {
    Quota {
        max,
        window: Duration::from_secs(seconds),
    }
}

/// What is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Class {
    /// Every request.
    Request,
    /// Starting and finishing a sign-in.
    SignIn,
    /// Starting a sign-up, or trying an invitation.
    SignUp,
    /// Reading and binding the session.
    Session,
    /// Publishing a key log.
    KeyLog,
    /// Uploading a message.
    Upload,
    /// Uploading one part of a file.
    FilePart,
    /// Sending a message.
    Send,
    /// The trial's sample message.
    Sample,
}

/// The names of the settings, each with its class and whether it counts an account.
const NAMES: [(&str, Class, bool); 15] = [
    ("requests", Class::Request, false),
    ("signin", Class::SignIn, false),
    ("signup", Class::SignUp, false),
    ("session", Class::Session, false),
    ("keylog", Class::KeyLog, false),
    ("upload", Class::Upload, false),
    ("send", Class::Send, false),
    ("sample", Class::Sample, false),
    ("account-signin", Class::SignIn, true),
    ("account-session", Class::Session, true),
    ("account-upload", Class::Upload, true),
    ("account-send", Class::Send, true),
    ("account-sample", Class::Sample, true),
    // At 4 MiB a part, a 2 GiB file is 512 parts.
    ("file-part", Class::FilePart, false),
    ("account-file-part", Class::FilePart, true),
];

/// Every limit of the web listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Per client address, in the order of [`NAMES`], then per account.
    quotas: [Quota; 15],
    /// The most sessions an account has at once; the oldest end. 0 is no limit.
    pub sessions_per_account: u32,
    /// The most connections at once.
    pub max_connections: u32,
    /// The most of them from one client address. Not applied behind a proxy.
    pub max_connections_per_client: u32,
    /// How long the head of a request may take to arrive, and a connection may be idle.
    pub header_timeout: Duration,
    /// How long one request may take, its body included.
    pub request_timeout: Duration,
    /// The same for an upload.
    pub upload_timeout: Duration,
    /// The age at which a connection takes no further request.
    pub connection_age: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            quotas: [
                per(1200, 60),
                per(60, 600),
                per(30, 3600),
                per(300, 60),
                per(60, 3600),
                per(600, 3600),
                per(600, 3600),
                per(60, 3600),
                per(30, 600),
                per(120, 60),
                per(200, 3600),
                per(120, 3600),
                per(20, 3600),
                per(8192, 3600),
                per(4096, 3600),
            ],
            sessions_per_account: 20,
            max_connections: 512,
            max_connections_per_client: 64,
            header_timeout: Duration::from_secs(15),
            request_timeout: Duration::from_secs(60),
            upload_timeout: Duration::from_secs(600),
            connection_age: Duration::from_secs(900),
        }
    }
}

impl Limits {
    /// The quota of `class` per client address, or per account.
    pub fn quota(&self, class: Class, account: bool) -> Option<Quota> {
        NAMES
            .iter()
            .zip(self.quotas)
            .find(|((_, c, a), _)| *c == class && *a == account)
            .map(|(_, quota)| quota)
    }

    /// The defaults, changed by `text`: `name=value` pairs separated by commas. A
    /// quota's value is `count/seconds` (`0` turns it off); the others are numbers, and
    /// times are in seconds. `Err` names what is wrong.
    pub fn parse(text: &str) -> Result<Limits, String> {
        let mut limits = Limits::default();
        for pair in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (name, value) = pair
                .split_once('=')
                .ok_or_else(|| format!("`{pair}` is not name=value"))?;
            let bad = || format!("`{name}` has a bad value");
            let number = || value.parse::<u32>().map_err(|_| bad());
            let positive = || number().and_then(|n| if n == 0 { Err(bad()) } else { Ok(n) });
            let seconds = || positive().map(|n| Duration::from_secs(n.into()));
            if let Some(slot) = NAMES
                .iter()
                .zip(limits.quotas.iter_mut())
                .find(|((n, ..), _)| *n == name)
                .map(|(_, slot)| slot)
            {
                *slot = if value == "0" {
                    per(0, 1)
                } else {
                    let (max, window) = value.split_once('/').ok_or_else(bad)?;
                    let max = max.parse::<u32>().map_err(|_| bad())?;
                    let window = window.parse::<u32>().map_err(|_| bad())?;
                    if window == 0 {
                        return Err(bad());
                    }
                    per(max, window.into())
                };
                continue;
            }
            match name {
                "sessions-per-account" => limits.sessions_per_account = number()?,
                "connections" => limits.max_connections = positive()?,
                "connections-per-client" => limits.max_connections_per_client = positive()?,
                "header-seconds" => limits.header_timeout = seconds()?,
                "request-seconds" => limits.request_timeout = seconds()?,
                "upload-seconds" => limits.upload_timeout = seconds()?,
                "connection-seconds" => limits.connection_age = seconds()?,
                _ => return Err(format!("there is no limit `{name}`")),
            }
        }
        Ok(limits)
    }
}

/// What a client is counted by: an IPv4 address, or the /64 of an IPv6 address.
pub fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() & (u128::MAX << 64))),
        ip => ip,
    }
}

/// The address a request came from: the peer's, or behind a trusted proxy the entry
/// that proxy appended to `X-Forwarded-For` (earlier ones are whatever the client
/// claimed).
pub fn client_address(headers: &HeaderMap, peer: IpAddr, behind_proxy: bool) -> IpAddr {
    if !behind_proxy {
        return peer.to_canonical();
    }
    headers
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .map(str::trim)
        .and_then(|v| {
            v.parse::<IpAddr>()
                .or_else(|_| v.parse::<SocketAddr>().map(|a| a.ip()))
                .ok()
        })
        .unwrap_or(peer)
        .to_canonical()
}

/// The classes a request counts against besides [`Class::Request`], by its path.
pub fn class_of(method: &Method, path: &str) -> Option<Class> {
    let post = method == Method::POST;
    match path {
        "/auth/login" | "/auth/callback" => Some(Class::SignIn),
        "/oauth/login" | "/whoami" if post => Some(Class::SignIn),
        "/v1/signup" | "/v1/signup/check" if post => Some(Class::SignUp),
        "/api/session" | "/api/session/nonce" | "/api/session/device" => Some(Class::Session),
        "/api/trial/sample" if post => Some(Class::Sample),
        _ if path.starts_with("/invite/") => Some(Class::SignUp),
        _ if path.starts_with("/jmap/upload/") && post => Some(Class::Upload),
        _ if path.starts_with("/jmap/files/") && method == Method::PUT => Some(Class::FilePart),
        _ if path.starts_with("/api/drafts/attachments/") && method == Method::PUT => {
            Some(Class::Upload)
        }
        _ if path.starts_with("/v1/kel/") && method == Method::PUT => Some(Class::KeyLog),
        _ => None,
    }
}

/// Who is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Who {
    /// A client, by [`network`].
    Client(IpAddr),
    /// An account, which only the app counts.
    #[cfg_attr(not(feature = "embedded-hub"), allow(dead_code))]
    Account(AccountId),
}

/// How often each client and account did each thing.
#[derive(Debug, Clone)]
pub struct Limiter {
    pub limits: Arc<Limits>,
    /// For each, when its quota will be whole again (GCRA's theoretical arrival time).
    held: Arc<Mutex<HashMap<(Class, Who), Instant>>>,
    capacity: usize,
}

impl Limiter {
    pub fn new(limits: Limits) -> Self {
        Limiter {
            limits: Arc::new(limits),
            held: Arc::default(),
            capacity: MAX_COUNTED,
        }
    }

    /// Count one `class` by `who`; `Err` is how long until there is room.
    pub fn take(&self, class: Class, who: Who) -> Result<(), Duration> {
        let account = matches!(who, Who::Account(_));
        let who = match who {
            Who::Client(ip) => Who::Client(network(ip)),
            who => who,
        };
        let Some(quota) = self.limits.quota(class, account).filter(|q| q.max > 0) else {
            return Ok(());
        };
        // What one use adds, and how far ahead of now the total may run.
        let one = quota.window / quota.max;
        let now = Instant::now();
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let whole = held.get(&(class, who)).copied().unwrap_or(now).max(now);
        let next = whole + one;
        let ahead = next.duration_since(now);
        // The rounding of `one` must not cost the last use.
        let room = one * quota.max;
        if ahead > room {
            return Err(ahead - room);
        }
        if held.len() >= self.capacity && !held.contains_key(&(class, who)) {
            held.retain(|_, whole| *whole > now);
            if held.len() >= self.capacity {
                // Whoever holds this many addresses gets past the limits anyway: forget
                // some rather than refuse every newcomer.
                let mut n = 0usize;
                held.retain(|_, _| {
                    n += 1;
                    !n.is_multiple_of(8)
                });
            }
        }
        held.insert((class, who), next);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn limiter(text: &str) -> Limiter {
        Limiter::new(Limits::parse(text).unwrap())
    }

    #[tokio::test(start_paused = true)]
    async fn a_quota_is_spent_and_refills_evenly() {
        let limiter = limiter("signin=3/60");
        let a = Who::Client(ip("192.0.2.1"));
        for _ in 0..3 {
            limiter.take(Class::SignIn, a).unwrap();
        }
        let wait = limiter.take(Class::SignIn, a).unwrap_err();
        assert!(wait <= Duration::from_secs(20) && wait > Duration::from_secs(19));
        // A refusal costs nothing, and others have their own.
        limiter
            .take(Class::SignIn, Who::Client(ip("192.0.2.2")))
            .unwrap();
        limiter.take(Class::SignUp, a).unwrap();
        tokio::time::advance(wait).await;
        limiter.take(Class::SignIn, a).unwrap();
        assert!(limiter.take(Class::SignIn, a).is_err());
        tokio::time::advance(Duration::from_secs(600)).await;
        for _ in 0..3 {
            limiter.take(Class::SignIn, a).unwrap();
        }
        assert!(limiter.take(Class::SignIn, a).is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_is_an_address_or_a_64_and_an_account_has_its_own_quota() {
        let limiter = limiter("sample=1/60,account-sample=2/60");
        let take = |who| limiter.take(Class::Sample, who).is_ok();
        assert!(take(Who::Client(ip("2001:db8:1:2::1"))));
        assert!(!take(Who::Client(ip("2001:db8:1:2:ffff::9"))));
        assert!(take(Who::Client(ip("2001:db8:1:3::1"))));
        assert!(take(Who::Client(ip("192.0.2.1"))));
        assert!(!take(Who::Client(ip("::ffff:192.0.2.1"))));
        let account = Who::Account(AccountId([7; 16]));
        assert!(take(account) && take(account) && !take(account));
    }

    #[tokio::test(start_paused = true)]
    async fn zero_is_no_limit_and_memory_is_bounded() {
        let mut limiter = limiter("requests=0,signin=1/3600");
        let a = Who::Client(ip("192.0.2.1"));
        for _ in 0..10_000 {
            limiter.take(Class::Request, a).unwrap();
        }
        limiter.capacity = 64;
        for n in 0..1000u32 {
            let who = Who::Client(IpAddr::from(n.to_be_bytes()));
            limiter.take(Class::SignIn, who).unwrap();
        }
        assert!(limiter.held.lock().unwrap().len() <= 64);
    }

    #[test]
    fn settings_change_the_defaults_and_nothing_else_is_taken() {
        let limits = Limits::parse(" signin=5/60 , connections=9,header-seconds=2").unwrap();
        assert_eq!(limits.quota(Class::SignIn, false), Some(per(5, 60)));
        assert_eq!(
            limits.quota(Class::SignIn, true),
            Limits::default().quota(Class::SignIn, true)
        );
        assert_eq!(limits.max_connections, 9);
        assert_eq!(limits.header_timeout, Duration::from_secs(2));
        assert_eq!(Limits::parse("").unwrap(), Limits::default());
        for bad in [
            "signin",
            "signin=5",
            "signin=5/0",
            "signin=-1/60",
            "connections=0",
            "header-seconds=0",
            "nothing=1",
        ] {
            assert!(Limits::parse(bad).is_err(), "{bad}");
        }
        // Every setting has a quota.
        for (name, class, account) in NAMES {
            let limits = Limits::parse(&format!("{name}=7/7")).unwrap();
            assert_eq!(limits.quota(class, account), Some(per(7, 7)), "{name}");
        }
    }

    #[test]
    fn the_proxy_s_entry_counts_only_behind_a_proxy() {
        let mut headers = HeaderMap::new();
        headers.append("x-forwarded-for", HeaderValue::from_static("198.51.100.1"));
        headers.append(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.5, 192.0.2.77"),
        );
        let peer = ip("10.0.0.1");
        assert_eq!(client_address(&headers, peer, false), peer);
        assert_eq!(client_address(&headers, peer, true), ip("192.0.2.77"));
        assert_eq!(client_address(&HeaderMap::new(), peer, true), peer);
        headers.append("x-forwarded-for", HeaderValue::from_static("nonsense"));
        assert_eq!(client_address(&headers, peer, true), peer);
    }

    #[test]
    fn requests_are_counted_by_what_they_do() {
        let of = |method, path| class_of(&method, path);
        assert_eq!(of(Method::GET, "/auth/login"), Some(Class::SignIn));
        assert_eq!(of(Method::POST, "/oauth/login"), Some(Class::SignIn));
        assert_eq!(of(Method::POST, "/v1/signup"), Some(Class::SignUp));
        assert_eq!(of(Method::GET, "/invite/abc"), Some(Class::SignUp));
        assert_eq!(of(Method::POST, "/api/session/nonce"), Some(Class::Session));
        assert_eq!(of(Method::POST, "/jmap/upload/a/"), Some(Class::Upload));
        assert_eq!(of(Method::PUT, "/jmap/files/a/o/0"), Some(Class::FilePart));
        assert_eq!(of(Method::GET, "/jmap/files/a/o/0"), None);
        assert_eq!(
            of(Method::PUT, "/api/drafts/attachments/o"),
            Some(Class::Upload)
        );
        assert_eq!(of(Method::PUT, "/v1/kel/did:kith:a"), Some(Class::KeyLog));
        assert_eq!(of(Method::GET, "/v1/kel/did:kith:a"), None);
        assert_eq!(of(Method::GET, "/index.html"), None);
    }
}
