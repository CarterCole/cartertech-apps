//! `dns records` and `dns check`. The server does not store domain claims yet, so the
//! ownership token and domain key are printed once and passed back on the command line.

use std::collections::BTreeMap;
use std::io::Write;

use openworkplace_dns::{
    AddressFilter, CheckInput, CheckReport, DomainClaim, DomainKey, DomainName, Health,
    HickoryResolver, MxHost, OwnershipToken, ProviderConfig, PublicationMode, check_domain,
    generate, zone_file,
};

use openworkplace_outbound::dkim;

use crate::config::Env;
use crate::error::Error;
use crate::{admin, terminal};

/// The operator's settings, `OPENWORKPLACE_DNS_*`.
fn provider(env: &Env) -> Result<ProviderConfig, Error> {
    let hostname = env.hostname()?;
    let get = |name| env.get(name).map(str::to_owned);
    let mx = match env.get("OPENWORKPLACE_DNS_MX") {
        None => vec![MxHost::new(10, hostname.clone())],
        Some(list) => list
            .split(',')
            .map(|entry| {
                let (preference, host) = entry.trim().split_once(' ')?;
                Some(MxHost::new(preference.parse().ok()?, host.trim()))
            })
            .collect::<Option<_>>()
            .ok_or_else(|| {
                Error::Config(
                    "OPENWORKPLACE_DNS_MX must be like '10 mx1.example.net,20 mx2.example.net'"
                        .to_owned(),
                )
            })?,
    };
    let mode = match env.get("OPENWORKPLACE_DNS_MODE").unwrap_or("inline") {
        "inline" => PublicationMode::Inline,
        "delegated" => PublicationMode::Delegated,
        _ => {
            return Err(Error::Config(
                "OPENWORKPLACE_DNS_MODE must be inline or delegated".to_owned(),
            ));
        }
    };
    Ok(ProviderConfig {
        mx,
        spf_include: get("OPENWORKPLACE_DNS_SPF_INCLUDE"),
        hosted_zone: get("OPENWORKPLACE_DNS_HOSTED_ZONE").unwrap_or_default(),
        mode,
        web_host: get("OPENWORKPLACE_DNS_WEB_HOST").unwrap_or(hostname),
        jmap_host: get("OPENWORKPLACE_DNS_JMAP_HOST"),
        mta_sts_id: get("OPENWORKPLACE_DNS_MTA_STS_ID").unwrap_or_else(|| "1".to_owned()),
        ttl: 3600,
    })
}

fn claim(domain: &str, token: Option<&str>, key: Option<&str>) -> Result<DomainClaim, Error> {
    Ok(DomainClaim {
        domain: DomainName::parse(domain)?,
        key: key.map_or_else(DomainKey::generate, DomainKey::parse)?,
        token: token.map_or_else(OwnershipToken::generate, OwnershipToken::parse)?,
        dkim: BTreeMap::new(),
    })
}

/// Add the domain's DKIM public keys, if a database is configured.
async fn with_dkim(env: &Env, mut claim: DomainClaim) -> Result<DomainClaim, Error> {
    if env.get("OPENWORKPLACE_DATABASE_URL_FILE").is_some()
        || env.get("OPENWORKPLACE_DATABASE_URL").is_some()
    {
        let store = admin::store(env).await?;
        claim.dkim = dkim::public_keys(&store, claim.domain.as_str()).await?;
    }
    Ok(claim)
}

pub async fn records(
    env: &Env,
    domain: &str,
    token: Option<&str>,
    key: Option<&str>,
    out: &mut impl Write,
) -> Result<(), Error> {
    let provider = provider(env)?;
    let claim = with_dkim(env, claim(domain, token, key)?).await?;
    let set = generate(&claim, &provider)?;
    writeln!(
        out,
        "; Check these later with:\n;   openworkplace dns check {} --token {} --key {}",
        claim.domain,
        claim.token.as_str(),
        claim.key.as_str()
    )?;
    if claim.dkim.is_empty() {
        writeln!(
            out,
            "; No DKIM keys are listed: make them with `openworkplace dkim generate`."
        )?;
    }
    write!(out, "{}", zone_file(claim.domain.as_str(), &set.customer))?;
    if !set.hosted.is_empty() {
        writeln!(out, "\n; In the operator's zone:")?;
        write!(out, "{}", zone_file(&provider.hosted_zone, &set.hosted))?;
    }
    Ok(())
}

fn print(report: &CheckReport, out: &mut impl Write) -> std::io::Result<()> {
    for r in &report.results {
        let status = format!("{:?}", r.status).to_ascii_lowercase();
        // Messages quote DNS data.
        writeln!(
            out,
            "{status:<7} {:<24} {}",
            terminal::line(&r.id),
            terminal::line(&r.message)
        )?;
        for fix in &r.fixes {
            let action = format!("{:?}", fix.action).to_ascii_lowercase();
            writeln!(
                out,
                "        fix: {action} {} {} {}",
                terminal::line(&fix.host),
                fix.record_type.as_str(),
                terminal::line(&fix.value)
            )?;
        }
    }
    let c = &report.capabilities;
    writeln!(
        out,
        "health: {:?}; receive: {}; send: {}",
        report.health, c.receive, c.send
    )
}

/// Ask real DNS. Says whether the domain is ready.
pub async fn check(
    env: &Env,
    domain: &str,
    token: Option<&str>,
    key: Option<&str>,
    out: &mut impl Write,
) -> Result<bool, Error> {
    let provider = provider(env)?;
    let delegated = provider.mode == PublicationMode::Delegated;
    if token.is_none() || (delegated && key.is_none()) {
        return Err(Error::Config(
            "dns check needs --token (and --key when delegated), as printed by dns records"
                .to_owned(),
        ));
    }
    let claim = with_dkim(env, claim(domain, token, key)?).await?;
    let input = CheckInput::new(claim, provider);
    // Unusable settings are the operator's error, not a verdict on the domain.
    generate(&input.claim, &input.provider)?;
    let resolver =
        HickoryResolver::system(AddressFilter::default()).map_err(|_| Error::Resolver)?;
    let report = check_domain(&resolver, &input).await;
    print(&report, out)?;
    Ok(matches!(
        report.health,
        Health::Ready | Health::ReadyWithAdvice
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: (&str, &str) = ("OPENWORKPLACE_HOSTNAME", "mx.example.net");

    fn run<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    fn printed(env: &Env, token: Option<&str>) -> Result<String, Error> {
        let mut out = Vec::new();
        run(records(env, "example.com", token, None, &mut out))?;
        Ok(String::from_utf8(out).unwrap())
    }

    #[test]
    fn records_name_the_host_and_keep_a_given_token() {
        let token = OwnershipToken::from_bytes([7; 32]);
        let out = printed(&Env::from_pairs(&[HOST]), Some(token.as_str())).unwrap();
        assert!(out.contains("10 mx.example.net."), "{out}");
        assert!(out.contains("v=spf1 mx ~all"));
        assert!(out.contains(&token.record_value()));
        assert!(out.contains(&format!("--token {}", token.as_str())));
    }

    #[test]
    fn settings_shape_the_records() {
        let env = Env::from_pairs(&[
            HOST,
            ("OPENWORKPLACE_DNS_MX", "5 a.example.net, 20 b.example.net"),
            ("OPENWORKPLACE_DNS_MODE", "delegated"),
            ("OPENWORKPLACE_DNS_HOSTED_ZONE", "dns.example.net"),
        ]);
        let out = printed(&env, None).unwrap();
        assert!(out.contains("5 a.example.net.") && out.contains("20 b.example.net."));
        assert!(out.contains("$ORIGIN dns.example.net."), "{out}");
    }

    #[test]
    fn unusable_settings_and_domains_are_refused() {
        assert!(matches!(
            printed(&Env::from_pairs(&[]), None),
            Err(Error::DnsConfig(_))
        ));
        let env = Env::from_pairs(&[HOST, ("OPENWORKPLACE_DNS_MX", "mx.example.net")]);
        assert!(matches!(printed(&env, None), Err(Error::Config(_))));
        let mut out = Vec::new();
        let env = Env::from_pairs(&[HOST]);
        assert!(run(records(&env, "localhost", None, None, &mut out)).is_err());
    }

    #[tokio::test]
    async fn a_check_without_the_token_asks_nothing() {
        let env = Env::from_pairs(&[HOST]);
        let mut out = Vec::new();
        let e = check(&env, "example.com", None, None, &mut out).await;
        assert!(matches!(e, Err(Error::Config(_))));
        assert!(out.is_empty());
    }
}
