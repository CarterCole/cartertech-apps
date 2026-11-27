//! Where direct delivery goes (RFC 5321 section 5.1; `mail.md` section 5.3). IPv4 only.

use std::net::IpAddr;

use async_trait::async_trait;
use openworkplace_dns::{Answer, LookupError, RecordData, RecordType, Resolver};

use crate::AddressPolicy;

const MAX_ALIASES: usize = 8;
/// MX hosts tried in one attempt, and addresses of each.
const MAX_HOSTS: usize = 5;
const MAX_ADDRESSES: usize = 2;

/// DNS for delivery. Every [`openworkplace_dns::Resolver`] is one.
#[async_trait]
pub trait MailResolver: Send + Sync {
    /// As [`Resolver::lookup`]: aliases are not followed.
    async fn lookup(&self, name: &str, rtype: RecordType) -> Result<Answer, LookupError>;
}

#[async_trait]
impl<T: Resolver + Send + Sync> MailResolver for T {
    async fn lookup(&self, name: &str, rtype: RecordType) -> Result<Answer, LookupError> {
        Resolver::lookup(self, name, rtype).await
    }
}

/// Why there is nowhere to send to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NoRoute {
    pub permanent: bool,
    pub code: u16,
    pub status: &'static str,
    pub why: &'static str,
}

const fn permanent(code: u16, status: &'static str, why: &'static str) -> NoRoute {
    NoRoute {
        permanent: true,
        code,
        status,
        why,
    }
}

const LOOKUP_FAILED: NoRoute = NoRoute {
    permanent: false,
    code: 451,
    status: "4.4.3",
    why: "DNS lookup failed",
};
const UNUSABLE: NoRoute = permanent(
    554,
    "5.4.4",
    "No mail host of the domain has an address that may be contacted",
);

/// The records of a name, following aliases.
async fn follow(
    resolver: &dyn MailResolver,
    name: &str,
    rtype: RecordType,
) -> Result<(String, Answer), LookupError> {
    let mut name = name.to_owned();
    for _ in 0..MAX_ALIASES {
        let answer = resolver.lookup(&name, rtype).await?;
        let alias = match &answer {
            Answer::Records(records) => records.iter().find_map(|r| match &r.data {
                RecordData::Cname(target) => Some(target.clone()),
                _ => None,
            }),
            _ => None,
        };
        match alias {
            Some(target) => name = target.trim_end_matches('.').to_ascii_lowercase(),
            None => return Ok((name, answer)),
        }
    }
    Err(LookupError::Other("too many aliases".to_owned()))
}

/// The mail hosts of a domain, best first; hosts of equal preference in random order.
pub(crate) async fn hosts(
    resolver: &dyn MailResolver,
    domain: &str,
    own_name: &str,
) -> Result<Vec<String>, NoRoute> {
    let (name, answer) = match follow(resolver, domain, RecordType::Mx).await {
        Ok(found) => found,
        Err(LookupError::Blocked) => return Err(UNUSABLE),
        Err(_) => return Err(LOOKUP_FAILED),
    };
    let records = match answer {
        Answer::NxDomain => return Err(permanent(550, "5.1.2", "The domain does not exist")),
        Answer::NoData => Vec::new(),
        Answer::Records(records) => records,
    };
    let mut found: Vec<(u16, u16, String)> = records
        .into_iter()
        .filter_map(|r| match r.data {
            RecordData::Mx {
                preference,
                exchange,
            } => Some((
                preference,
                random(),
                exchange.trim_end_matches('.').to_ascii_lowercase(),
            )),
            _ => None,
        })
        .collect();
    if found.is_empty() {
        // The implicit MX.
        return Ok(vec![name]);
    }
    if found.iter().all(|(_, _, host)| host.is_empty()) {
        return Err(permanent(
            556,
            "5.1.10",
            "The domain accepts no mail (null MX)",
        ));
    }
    found.sort_unstable();
    // This server among them: only hosts preferred to it may be used (section 5.1).
    if let Some(own) = found
        .iter()
        .find(|(_, _, host)| host.eq_ignore_ascii_case(own_name))
        .map(|f| f.0)
    {
        found.retain(|f| f.0 < own);
        if found.is_empty() {
            return Err(permanent(554, "5.4.6", "The mail would loop back here"));
        }
    }
    Ok(found
        .into_iter()
        .map(|(_, _, host)| host)
        .filter(|h| !h.is_empty())
        .take(MAX_HOSTS)
        .collect())
}

fn random() -> u16 {
    let mut b = [0; 2];
    // Without randomness the order is by name, which still delivers.
    let _ = getrandom::getrandom(&mut b);
    u16::from_le_bytes(b)
}

/// The addresses of a host that may be contacted.
pub(crate) async fn addresses(
    resolver: &dyn MailResolver,
    host: &str,
    allow: &AddressPolicy,
) -> Result<Vec<IpAddr>, NoRoute> {
    let (_, answer) = match follow(resolver, host, RecordType::A).await {
        Ok(found) => found,
        Err(LookupError::Blocked) => return Err(UNUSABLE),
        Err(_) => return Err(LOOKUP_FAILED),
    };
    let Answer::Records(records) = answer else {
        return Err(UNUSABLE);
    };
    let found: Vec<IpAddr> = records
        .into_iter()
        .filter_map(|r| match r.data {
            RecordData::A(ip) => Some(IpAddr::V4(ip)),
            _ => None,
        })
        .filter(|ip| allow(*ip))
        .take(MAX_ADDRESSES)
        .collect();
    if found.is_empty() {
        return Err(UNUSABLE);
    }
    Ok(found)
}
