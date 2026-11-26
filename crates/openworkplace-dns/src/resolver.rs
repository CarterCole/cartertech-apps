//! What the setup check needs from the network.

use std::future::Future;
use std::net::{Ipv4Addr, Ipv6Addr};

use serde::Serialize;

/// Record types the check asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum RecordType {
    /// IPv4 address.
    A,
    /// IPv6 address.
    Aaaa,
    /// Alias.
    Cname,
    /// Mail exchanger.
    Mx,
    /// Name server.
    Ns,
    /// Text.
    Txt,
    /// Service location.
    Srv,
}

impl RecordType {
    /// The name used in zone files.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::Aaaa => "AAAA",
            Self::Cname => "CNAME",
            Self::Mx => "MX",
            Self::Ns => "NS",
            Self::Txt => "TXT",
            Self::Srv => "SRV",
        }
    }
}

/// Record data. Host names may carry a final dot and any case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordData {
    /// A.
    A(Ipv4Addr),
    /// AAAA.
    Aaaa(Ipv6Addr),
    /// CNAME target.
    Cname(String),
    /// MX.
    Mx {
        /// Preference.
        preference: u16,
        /// Mail host; `.` or empty is the null MX.
        exchange: String,
    },
    /// NS.
    Ns(String),
    /// The character-strings of one TXT record.
    Txt(Vec<Vec<u8>>),
    /// SRV.
    Srv {
        /// Priority.
        priority: u16,
        /// Weight.
        weight: u16,
        /// Port.
        port: u16,
        /// Target host.
        target: String,
    },
}

impl RecordData {
    /// The record's type.
    pub fn record_type(&self) -> RecordType {
        match self {
            Self::A(_) => RecordType::A,
            Self::Aaaa(_) => RecordType::Aaaa,
            Self::Cname(_) => RecordType::Cname,
            Self::Mx { .. } => RecordType::Mx,
            Self::Ns(_) => RecordType::Ns,
            Self::Txt(_) => RecordType::Txt,
            Self::Srv { .. } => RecordType::Srv,
        }
    }
}

/// One resource record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Remaining TTL in seconds.
    pub ttl: u32,
    /// The data.
    pub data: RecordData,
}

/// A definite answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// At least one record.
    Records(Vec<Record>),
    /// The name exists without records of this type.
    NoData,
    /// The name does not exist.
    NxDomain,
}

/// No definite answer. A check never counts this as a failure of the domain.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LookupError {
    /// No reply in time.
    #[error("the DNS server did not answer in time")]
    Timeout,
    /// SERVFAIL (including a broken DNSSEC chain).
    #[error("the DNS server reported a failure")]
    ServFail,
    /// REFUSED.
    #[error("the DNS server refused the question")]
    Refused,
    /// The name or its addresses are internal, so it was not used.
    #[error("the name points at a private or reserved destination")]
    Blocked,
    /// The check asked too many questions.
    #[error("too many DNS lookups")]
    Budget,
    /// Anything else.
    #[error("DNS lookup failed: {0}")]
    Other(String),
}

/// The reply to the MTA-STS policy request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyResponse {
    /// HTTP status.
    pub status: u16,
    /// `Content-Type` header.
    pub content_type: Option<String>,
    /// Body; an implementation may stop reading just past 64 KiB.
    pub body: Vec<u8>,
}

/// The policy could not be fetched.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// This implementation cannot make HTTPS requests; the check is skipped.
    #[error("policy fetching is not available")]
    Unsupported,
    /// Connection, TLS or timeout failure.
    #[error("{0}")]
    Failed(String),
}

/// DNS (and the one HTTPS request) behind the setup check.
pub trait Resolver: Sync {
    /// Looks up `name` (lower case, no final dot) without following aliases: if the name
    /// has a CNAME and another type is asked for, answer with the CNAME record alone;
    /// otherwise answer with the records of `rtype` that `name` itself owns.
    fn lookup(
        &self,
        name: &str,
        rtype: RecordType,
    ) -> impl Future<Output = Result<Answer, LookupError>> + Send;

    /// Fetches `https://mta-sts.{domain}/.well-known/mta-sts.txt`.
    ///
    /// An implementation must resolve first, connect only to an address that
    /// [`crate::AddressFilter`] allows, use port 443, follow no redirects, verify the
    /// certificate, and stop at 64 KiB or 10 seconds.
    fn fetch_mta_sts_policy(
        &self,
        _domain: &str,
    ) -> impl Future<Output = Result<PolicyResponse, FetchError>> + Send {
        async { Err(FetchError::Unsupported) }
    }
}
