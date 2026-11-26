//! [`Resolver`] over hickory-resolver, with the address filter.

use std::net::IpAddr;

use hickory_resolver::config::{CLOUDFLARE, NameServerConfig, QUAD9, ResolveHosts, ResolverConfig};
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::proto::rr::{RData, RecordType as WireType};
use hickory_resolver::{ResolverBuilder, TokioResolver};

use crate::address::AddressFilter;
use crate::config::bare;
use crate::name::is_queryable_name;
use crate::resolver::{Answer, LookupError, Record, RecordData, RecordType, Resolver};

/// The resolver could not be built.
#[derive(Debug, thiserror::Error)]
#[error("could not set up the DNS resolver: {0}")]
pub struct HickoryError(String);

impl HickoryError {
    /// Stable machine-readable code.
    pub fn code(&self) -> &'static str {
        "resolver.setup"
    }
}

/// A caching stub resolver that asks recursive servers.
///
/// It refuses private and reserved names, never consults the hosts file or search
/// domains, and rejects answers holding an address the [`AddressFilter`] refuses. It does
/// not fetch MTA-STS policies.
pub struct HickoryResolver {
    inner: TokioResolver,
    filter: AddressFilter,
}

impl HickoryResolver {
    /// Uses the system's configured name servers.
    pub fn system(filter: AddressFilter) -> Result<Self, HickoryError> {
        let builder = TokioResolver::builder_tokio().map_err(|e| HickoryError(e.to_string()))?;
        Self::build(builder, filter)
    }

    /// Uses Cloudflare and Quad9 over UDP and TCP.
    pub fn public(filter: AddressFilter) -> Result<Self, HickoryError> {
        let servers = CLOUDFLARE
            .udp_and_tcp()
            .chain(QUAD9.udp_and_tcp())
            .collect();
        Self::with_config(servers, filter)
    }

    /// Uses these recursive name servers, which the operator chooses and may be private.
    pub fn with_name_servers(
        servers: &[IpAddr],
        filter: AddressFilter,
    ) -> Result<Self, HickoryError> {
        let servers = servers.iter().map(|&ip| NameServerConfig::udp_and_tcp(ip));
        Self::with_config(servers.collect(), filter)
    }

    fn with_config(
        servers: Vec<NameServerConfig>,
        filter: AddressFilter,
    ) -> Result<Self, HickoryError> {
        let config = ResolverConfig::from_name_servers(servers);
        let provider = TokioRuntimeProvider::default();
        Self::build(TokioResolver::builder_with_config(config, provider), filter)
    }

    fn build(
        mut builder: ResolverBuilder<TokioRuntimeProvider>,
        filter: AddressFilter,
    ) -> Result<Self, HickoryError> {
        let options = builder.options_mut();
        options.use_hosts_file = ResolveHosts::Never;
        options.timeout = std::time::Duration::from_secs(3);
        options.attempts = 1;
        options.preserve_intermediates = true;
        // A user who has just fixed a record must not be told it is still missing.
        options.negative_max_ttl = Some(std::time::Duration::from_secs(10));
        options.positive_max_ttl = Some(std::time::Duration::from_secs(60));
        let inner = builder.build().map_err(|e| HickoryError(e.to_string()))?;
        Ok(Self { inner, filter })
    }

    async fn query(&self, name: &str, rtype: WireType) -> Result<Answer, LookupError> {
        // The final dot stops search domains being appended.
        let absolute = format!("{name}.");
        match self.inner.lookup(absolute.as_str(), rtype).await {
            Ok(lookup) => convert(name, rtype, lookup.answers(), &self.filter),
            Err(e) if e.is_nx_domain() => Ok(Answer::NxDomain),
            Err(e) if e.is_no_records_found() => Ok(Answer::NoData),
            Err(e) => Err(classify(&e)),
        }
    }
}

fn classify(error: &hickory_resolver::net::NetError) -> LookupError {
    use hickory_resolver::net::{DnsError, NetError};
    use hickory_resolver::proto::op::ResponseCode;
    match error {
        NetError::Timeout => LookupError::Timeout,
        NetError::Dns(DnsError::ResponseCode(ResponseCode::ServFail)) => LookupError::ServFail,
        NetError::Dns(DnsError::ResponseCode(ResponseCode::Refused)) => LookupError::Refused,
        other => LookupError::Other(other.to_string()),
    }
}

fn convert_data(data: &RData) -> Option<RecordData> {
    Some(match data {
        RData::A(a) => RecordData::A(a.0),
        RData::AAAA(a) => RecordData::Aaaa(a.0),
        RData::CNAME(c) => RecordData::Cname(bare(&c.0.to_ascii())),
        RData::NS(n) => RecordData::Ns(bare(&n.0.to_ascii())),
        RData::MX(mx) => RecordData::Mx {
            preference: mx.preference,
            exchange: bare(&mx.exchange.to_ascii()),
        },
        RData::TXT(txt) => RecordData::Txt(txt.txt_data.iter().map(|s| s.to_vec()).collect()),
        RData::SRV(srv) => RecordData::Srv {
            priority: srv.priority,
            weight: srv.weight,
            port: srv.port,
            target: bare(&srv.target.to_ascii()),
        },
        _ => return None,
    })
}

/// Keeps the records `name` itself owns, and applies the address filter.
fn convert(
    name: &str,
    rtype: WireType,
    answers: &[hickory_resolver::proto::rr::Record],
    filter: &AddressFilter,
) -> Result<Answer, LookupError> {
    let mut records = Vec::new();
    let mut blocked = false;
    for record in answers {
        if record.record_type() != rtype || bare(&record.name.to_ascii()) != name {
            continue;
        }
        let Some(data) = convert_data(&record.data) else {
            continue;
        };
        let allowed = match &data {
            RecordData::A(ip) => filter.allows(IpAddr::V4(*ip)),
            RecordData::Aaaa(ip) => filter.allows(IpAddr::V6(*ip)),
            _ => true,
        };
        if allowed {
            records.push(Record {
                ttl: record.ttl,
                data,
            });
        } else {
            blocked = true;
        }
    }
    match (records.is_empty(), blocked) {
        (false, _) => Ok(Answer::Records(records)),
        (true, true) => Err(LookupError::Blocked),
        (true, false) => Ok(Answer::NoData),
    }
}

fn wire(rtype: RecordType) -> WireType {
    match rtype {
        RecordType::A => WireType::A,
        RecordType::Aaaa => WireType::AAAA,
        RecordType::Cname => WireType::CNAME,
        RecordType::Mx => WireType::MX,
        RecordType::Ns => WireType::NS,
        RecordType::Txt => WireType::TXT,
        RecordType::Srv => WireType::SRV,
    }
}

impl Resolver for HickoryResolver {
    async fn lookup(&self, name: &str, rtype: RecordType) -> Result<Answer, LookupError> {
        let name = bare(name);
        if !is_queryable_name(&name) {
            return Err(LookupError::Blocked);
        }
        // Ask for an alias first: a recursive server would otherwise follow it, and
        // report a dangling alias as a missing name.
        if rtype != RecordType::Cname {
            match self.query(&name, WireType::CNAME).await? {
                Answer::NoData => {}
                other => return Ok(other),
            }
        }
        self.query(&name, wire(rtype)).await
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::net::Ipv4Addr;

    use hickory_resolver::proto::rr::rdata::{A, CNAME, TXT};
    use hickory_resolver::proto::rr::{Name, Record as WireRecord};

    use super::*;

    fn record(name: &str, data: RData) -> WireRecord {
        WireRecord::from_rdata(Name::from_ascii(name).unwrap(), 60, data)
    }

    fn a(ip: [u8; 4]) -> RData {
        RData::A(A(Ipv4Addr::from(ip)))
    }

    #[test]
    fn private_answers_are_refused() {
        let filter = AddressFilter::default();
        let private = [record("a.example.com.", a([10, 0, 0, 1]))];
        assert_eq!(
            convert("a.example.com", WireType::A, &private, &filter),
            Err(LookupError::Blocked)
        );
        let mixed = [
            record("a.example.com.", a([127, 0, 0, 1])),
            record("a.example.com.", a([8, 8, 8, 8])),
        ];
        let Ok(Answer::Records(kept)) = convert("a.example.com", WireType::A, &mixed, &filter)
        else {
            unreachable!("one address is public");
        };
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn only_records_the_name_owns_are_kept() {
        let target = CNAME(Name::from_ascii("B.Example.NET.").unwrap());
        let answers = [
            record("A.example.com.", RData::CNAME(target)),
            record(
                "b.example.net.",
                RData::TXT(TXT::try_from("x".to_string()).unwrap()),
            ),
        ];
        let filter = AddressFilter::default();
        assert_eq!(
            convert("a.example.com", WireType::TXT, &answers, &filter),
            Ok(Answer::NoData)
        );
        let Ok(Answer::Records(r)) = convert("a.example.com", WireType::CNAME, &answers, &filter)
        else {
            unreachable!("the alias is owned by the name");
        };
        assert_eq!(
            r.first().map(|r| r.data.clone()),
            Some(RecordData::Cname("b.example.net".into()))
        );
    }

    #[tokio::test]
    async fn internal_names_are_refused_without_a_query() {
        // A documentation address: nothing could answer if a query were sent.
        let server = [IpAddr::from([192, 0, 2, 1])];
        let resolver =
            HickoryResolver::with_name_servers(&server, AddressFilter::default()).unwrap();
        for name in [
            "localhost",
            "metadata.google.internal",
            "x.local",
            "10.0.0.1",
        ] {
            assert_eq!(
                resolver.lookup(name, RecordType::A).await,
                Err(LookupError::Blocked),
                "{name}"
            );
        }
    }

    #[test]
    fn the_lookup_future_is_send() {
        fn send<T: Send>(_: &T) {}
        let resolver = HickoryResolver::with_name_servers(&[], AddressFilter::default()).unwrap();
        send(&resolver.lookup("example.com", RecordType::Txt));
    }
}
