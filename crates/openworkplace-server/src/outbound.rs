//! Outbound mail for the server: its settings, and the administrator's DKIM commands.

use std::io::Write;
use std::sync::Arc;

use openworkplace_dns::{AddressFilter, DkimSlot, DomainName, HickoryResolver};
use openworkplace_outbound::{
    Credentials, DirectConfig, Mode, OutboundConfig, OutboundKey, RelayConfig, RelayTls, dkim,
    public_addresses,
};
use openworkplace_store::{CrossTenant, PgStore};
use openworkplace_types::TenantId;
use openworkplace_types::address::is_domain;
use zeroize::Zeroizing;

use crate::admin;
use crate::config::Env;
use crate::error::Error;

const MODE: &str = "OPENWORKPLACE_MAIL_MODE";
const KEY_FILE: &str = "OPENWORKPLACE_OUTBOUND_KEY_FILE";
const RELAY_HOST: &str = "OPENWORKPLACE_RELAY_HOST";
const RELAY_PORT: &str = "OPENWORKPLACE_RELAY_PORT";
const RELAY_TLS: &str = "OPENWORKPLACE_RELAY_TLS";
const RELAY_CA: &str = "OPENWORKPLACE_RELAY_CA_FILE";
const RELAY_USER: &str = "OPENWORKPLACE_RELAY_USERNAME_FILE";
const RELAY_PASSWORD: &str = "OPENWORKPLACE_RELAY_PASSWORD_FILE";
const REQUIRE_TLS: &str = "OPENWORKPLACE_OUTBOUND_REQUIRE_TLS";
const MAX_SIZE: &str = "OPENWORKPLACE_OUTBOUND_MAX_SIZE";
const PER_HOUR: &str = "OPENWORKPLACE_OUTBOUND_RECIPIENTS_PER_HOUR";
const PER_DAY: &str = "OPENWORKPLACE_OUTBOUND_RECIPIENTS_PER_DAY";

/// What `serve` needs to send mail.
pub struct Settings {
    /// Encrypts queued content and DKIM keys.
    pub key: OutboundKey,
    /// The rest.
    pub config: OutboundConfig,
}

fn bad(text: impl Into<String>) -> Error {
    Error::Config(text.into())
}

/// The text of a secret file named by the setting, without its final newline.
fn secret(env: &Env, name: &str) -> Result<Option<Zeroizing<String>>, Error> {
    let Some(path) = env.get(name) else {
        return Ok(None);
    };
    let text = Zeroizing::new(
        std::fs::read_to_string(path)
            .map_err(|e| bad(format!("{name}: cannot read the file: {}", e.kind())))?,
    );
    let text = Zeroizing::new(text.trim_end_matches(['\n', '\r']).to_owned());
    if text.is_empty() || text.contains(['\0', '\r', '\n']) {
        return Err(bad(format!("{name}: the file must hold one line")));
    }
    Ok(Some(text))
}

fn number<T: std::str::FromStr + PartialOrd>(
    env: &Env,
    name: &str,
    range: std::ops::RangeInclusive<T>,
) -> Result<Option<T>, Error> {
    env.get(name)
        .map(|v| {
            v.parse()
                .ok()
                .filter(|n| range.contains(n))
                .ok_or_else(|| bad(format!("{name} is not a usable number")))
        })
        .transpose()
}

/// The outbound key: 64 hex digits in a file.
pub fn key(env: &Env) -> Result<OutboundKey, Error> {
    env.secret_key(KEY_FILE, "openworkplace outbound-key new")
        .map(OutboundKey::from_bytes)
}

fn relay(env: &Env) -> Result<RelayConfig, Error> {
    let host = env
        .get(RELAY_HOST)
        .ok_or_else(|| bad(format!("{MODE}=relay needs {RELAY_HOST}")))?;
    if !is_domain(host) && host.parse::<std::net::IpAddr>().is_err() {
        return Err(bad(format!(
            "{RELAY_HOST} must be a host name or an address"
        )));
    }
    let tls = match env.get(RELAY_TLS).unwrap_or("starttls") {
        "starttls" => RelayTls::StartTls,
        "implicit" => RelayTls::Implicit,
        _ => return Err(bad(format!("{RELAY_TLS} must be starttls or implicit"))),
    };
    let port = number(env, RELAY_PORT, 1..=u16::MAX)?.unwrap_or(match tls {
        RelayTls::StartTls => 587,
        RelayTls::Implicit => 465,
    });
    let extra = env
        .get(RELAY_CA)
        .map(|path| {
            std::fs::read(path)
                .map_err(|e| bad(format!("{RELAY_CA}: cannot read the file: {}", e.kind())))
        })
        .transpose()?;
    let roots = openworkplace_outbound::roots(extra.as_deref())
        .ok_or_else(|| bad(format!("{RELAY_CA}: the file holds no usable certificate")))?;
    let auth = match (secret(env, RELAY_USER)?, secret(env, RELAY_PASSWORD)?) {
        (None, None) => None,
        (Some(username), Some(password)) => Some(Credentials { username, password }),
        _ => {
            return Err(bad(format!(
                "{RELAY_USER} and {RELAY_PASSWORD} must be set together"
            )));
        }
    };
    Ok(RelayConfig {
        host: host.to_owned(),
        port,
        tls,
        roots,
        auth,
    })
}

/// The outbound settings: `None`, sending nothing and offering no submission, when no
/// outbound key is set and the mode is the sandbox.
pub fn settings(env: &Env) -> Result<Option<Settings>, Error> {
    let mode = env.get(MODE).unwrap_or("sandbox");
    if !matches!(mode, "sandbox" | "relay" | "direct") {
        return Err(bad(format!("{MODE} must be sandbox, relay or direct")));
    }
    if env.get(KEY_FILE).is_none() {
        return if mode == "sandbox" {
            Ok(None)
        } else {
            Err(bad(format!("{MODE}={mode} needs {KEY_FILE}")))
        };
    }
    let hostname = env.hostname()?;
    let mode = match mode {
        "relay" => Mode::Relay(relay(env)?),
        "direct" => {
            let resolver =
                HickoryResolver::system(AddressFilter::default()).map_err(|_| Error::Resolver)?;
            Mode::Direct(DirectConfig {
                resolver: Arc::new(resolver),
                allow: public_addresses(),
                port: 25,
                require_tls: env.flag(REQUIRE_TLS)?,
                roots: openworkplace_outbound::roots(None).ok_or(Error::Resolver)?,
            })
        }
        _ => Mode::Sandbox,
    };
    let mut config = OutboundConfig::new(hostname, mode);
    // Upper bounds: the server holds a message in memory.
    if let Some(size) = number(env, MAX_SIZE, 1024..=(100 << 20))? {
        config.max_size = size;
    }
    if let Some(limit) = number(env, PER_HOUR, 1..=1_000_000)? {
        config.limit.per_hour = limit;
    }
    if let Some(limit) = number(env, PER_DAY, 1..=1_000_000)? {
        config.limit.per_day = limit;
    }
    Ok(Some(Settings {
        key: key(env)?,
        config,
    }))
}

fn domain(name: &str) -> Result<String, Error> {
    Ok(DomainName::parse(name)?.as_str().to_owned())
}

/// The DKIM records of a domain, as lines to publish.
async fn show_keys(store: &PgStore, domain: &str, out: &mut impl Write) -> Result<(), Error> {
    let keys = dkim::public_keys(store, domain).await?;
    if keys.is_empty() {
        writeln!(out, "; {domain} has no DKIM key.")?;
    }
    for (slot, key) in keys {
        writeln!(
            out,
            "{}._domainkey.{domain}. TXT \"{}\"",
            DkimSlot::selector(slot),
            key.record_value()
        )?;
    }
    Ok(())
}

/// `dkim generate`.
pub async fn generate(
    env: &Env,
    tenant: TenantId,
    name: &str,
    out: &mut impl Write,
) -> Result<(), Error> {
    let name = domain(name)?;
    let key = key(env)?;
    let store = admin::store(env).await?;
    dkim::create_domain_keys(&store, &key, tenant, &name).await?;
    writeln!(
        out,
        "; Publish these (or run `openworkplace dns records {name}`):"
    )?;
    show_keys(&store, &name, out).await
}

/// `dkim show`.
pub async fn show(env: &Env, name: &str, out: &mut impl Write) -> Result<(), Error> {
    let name = domain(name)?;
    show_keys(&admin::store(env).await?, &name, out).await
}

/// In trial mode, give the trial domain keys if it has none, under a tenant of its own.
pub async fn trial_keys(store: &PgStore, key: &OutboundKey, name: &str) -> Result<(), Error> {
    if !store.dkim_keys(name).await?.is_empty() {
        return Ok(());
    }
    let tenant = store.create_tenant().await?;
    match dkim::create_domain_keys(store, key, tenant, name).await {
        Ok(()) => {
            tracing::info!(domain = name, "made DKIM keys for the trial domain");
            Ok(())
        }
        // Another process was first.
        Err(e) if e.code() == "key_exists" => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_file(name: &str, content: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("ow-outbound-{name}-{}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        path
    }

    fn read(pairs: &[(&str, &str)]) -> Result<Option<Settings>, Error> {
        settings(&Env::from_pairs(pairs))
    }

    fn refusal(pairs: &[(&str, &str)]) -> String {
        read(pairs).map(|_| ()).unwrap_err().to_string()
    }

    #[test]
    fn the_sandbox_is_the_default_and_other_modes_need_their_settings() {
        assert!(read(&[]).unwrap().is_none());
        assert!(refusal(&[(MODE, "open")]).contains(MODE));
        for mode in ["relay", "direct"] {
            assert!(refusal(&[(MODE, mode)]).contains(KEY_FILE), "{mode}");
        }
        let path = key_file("key", &"ab".repeat(32));
        let key = (KEY_FILE, path.to_str().unwrap());
        let s = read(&[key]).unwrap().unwrap();
        assert_eq!(s.config.mode.as_str(), "sandbox");
        assert_eq!(s.config.max_size, 36 << 20);
        assert_eq!(
            (s.config.limit.per_hour, s.config.limit.per_day),
            (100, 500)
        );
        // A relay named in the sandbox changes nothing.
        let s = read(&[key, (RELAY_HOST, "smtp.example.com")]).unwrap();
        assert_eq!(s.unwrap().config.mode.as_str(), "sandbox");
        assert!(refusal(&[key, (MODE, "relay")]).contains(RELAY_HOST));
        let host = (RELAY_HOST, "smtp.example.com");
        let relay = (MODE, "relay");
        for (tls, port) in [("starttls", 587), ("implicit", 465)] {
            let s = read(&[key, relay, host, (RELAY_TLS, tls)])
                .unwrap()
                .unwrap();
            let Mode::Relay(r) = s.config.mode else {
                panic!("not a relay")
            };
            assert_eq!((r.port, r.auth.is_none()), (port, true));
        }
        for (name, value) in [
            (RELAY_TLS, "none"),
            (RELAY_PORT, "0"),
            (RELAY_CA, "/nonexistent"),
            (PER_HOUR, "0"),
            (MAX_SIZE, "1"),
        ] {
            let pairs = [key, relay, host, (name, value)];
            assert!(refusal(&pairs).contains(name), "{name}");
        }
        let password = key_file("password", "hunter2secret\n");
        let file = password.to_str().unwrap();
        let text = refusal(&[key, relay, host, (RELAY_PASSWORD, file)]);
        assert!(text.contains(RELAY_USER) && !text.contains("hunter2"));
        let s = read(&[key, relay, host, (RELAY_USER, file), (RELAY_PASSWORD, file)]);
        let Mode::Relay(r) = s.unwrap().unwrap().config.mode else {
            panic!("not a relay")
        };
        assert_eq!(r.auth.unwrap().password.as_str(), "hunter2secret");
        let text = refusal(&[key, relay, host, (RELAY_CA, file)]);
        assert!(text.contains(RELAY_CA) && !text.contains("hunter2"));
        std::fs::write(&path, "hunter2secret").unwrap();
        let text = refusal(&[key]);
        assert!(
            text.contains(KEY_FILE) && !text.contains("hunter2"),
            "{text}"
        );
        for p in [path, password] {
            std::fs::remove_file(p).unwrap();
        }
    }
}
