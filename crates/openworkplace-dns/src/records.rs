//! The record generator.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::config::{ConfigError, ProviderConfig, PublicationMode, bare};
use crate::dkim::{DkimPublicKey, DkimSlot};
use crate::name::DomainName;
use crate::resolver::RecordType;
use crate::token::{DomainKey, OwnershipToken};

/// The label of the ownership record.
pub const OWNERSHIP_LABEL: &str = "_openworkplace-challenge";

/// One tenant's claim on one domain.
#[derive(Debug, Clone)]
pub struct DomainClaim {
    /// The customer's domain.
    pub domain: DomainName,
    /// Names the claim's subtree in the hosted zone.
    pub key: DomainKey,
    /// Proves ownership.
    pub token: OwnershipToken,
    /// Public keys by slot. An idle slot is absent.
    pub dkim: BTreeMap<DkimSlot, DkimPublicKey>,
}

/// How much a record matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// Needed for the domain to work.
    Required,
    /// Shown as a second group.
    Recommended,
}

/// What a record is for, to group the setup page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Prove the domain is yours.
    Ownership,
    /// Receive mail.
    ReceiveMail,
    /// Send mail that is trusted.
    SendMail,
    /// Encrypt mail in transit.
    TransportSecurity,
    /// Help apps set themselves up.
    Discovery,
}

/// The value of an expected record. Host targets have no final dot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "UPPERCASE")]
pub enum ExpectedData {
    /// TXT, as one string; exporters split it.
    Txt(String),
    /// MX.
    Mx {
        /// Preference.
        preference: u16,
        /// Mail host.
        exchange: String,
    },
    /// CNAME.
    Cname(String),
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

impl ExpectedData {
    /// The record type.
    pub fn record_type(&self) -> RecordType {
        match self {
            Self::Txt(_) => RecordType::Txt,
            Self::Mx { .. } => RecordType::Mx,
            Self::Cname(_) => RecordType::Cname,
            Self::Srv { .. } => RecordType::Srv,
        }
    }

    /// The value as a person pastes it: host names with a final dot, TXT unquoted.
    pub fn presentation(&self) -> String {
        match self {
            Self::Txt(v) => v.clone(),
            Self::Mx {
                preference,
                exchange,
            } => format!("{preference} {exchange}."),
            Self::Cname(target) => format!("{target}."),
            Self::Srv {
                priority,
                weight,
                port,
                target,
            } => format!("{priority} {weight} {port} {target}."),
        }
    }
}

/// One record to publish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExpectedRecord {
    /// Importance.
    pub tier: Tier,
    /// Grouping.
    pub purpose: Purpose,
    /// Host relative to the zone; `@` is the zone itself.
    pub host: String,
    /// Full name, no final dot.
    pub name: String,
    /// Suggested TTL.
    pub ttl: u32,
    /// The value.
    pub data: ExpectedData,
}

/// Everything to publish for a claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecordSet {
    /// The customer's zone.
    pub customer: Vec<ExpectedRecord>,
    /// The operator's hosted zone (delegated mode only).
    pub hosted: Vec<ExpectedRecord>,
}

struct Zone<'a> {
    origin: &'a str,
    ttl: u32,
    records: Vec<ExpectedRecord>,
}

impl Zone<'_> {
    fn add(&mut self, tier: Tier, purpose: Purpose, host: impl Into<String>, data: ExpectedData) {
        let host = host.into();
        let name = if host == "@" {
            self.origin.to_string()
        } else {
            format!("{host}.{}", self.origin)
        };
        self.records.push(ExpectedRecord {
            tier,
            purpose,
            host,
            name,
            ttl: self.ttl,
            data,
        });
    }
}

pub(crate) fn dmarc_value(domain: &str) -> String {
    format!("v=DMARC1; p=none; rua=mailto:dmarc-reports@{domain}")
}

/// The expected records of a claim.
pub fn generate(claim: &DomainClaim, provider: &ProviderConfig) -> Result<RecordSet, ConfigError> {
    use ExpectedData::{Cname, Mx, Srv, Txt};
    use Purpose::{Discovery, Ownership, ReceiveMail, SendMail, TransportSecurity};
    use Tier::{Recommended, Required};

    provider.validate()?;
    let domain = claim.domain.as_str();
    let key = claim.key.as_str();
    let hz = bare(&provider.hosted_zone);
    let web = bare(&provider.web_host);
    let sts_id = format!("v=STSv1; id={}", provider.mta_sts_id);
    let mut customer = Zone {
        origin: domain,
        ttl: provider.ttl,
        records: Vec::new(),
    };
    let mut hosted = Zone {
        origin: &hz,
        ttl: 300,
        records: Vec::new(),
    };

    customer.add(
        Required,
        Ownership,
        OWNERSHIP_LABEL,
        Txt(claim.token.record_value()),
    );
    for mx in &provider.mx {
        let data = Mx {
            preference: mx.preference,
            exchange: bare(&mx.host),
        };
        customer.add(Required, ReceiveMail, "@", data);
    }
    let spf = format!("v=spf1 {} ~all", provider.spf_mechanism());
    customer.add(Required, SendMail, "@", Txt(spf));

    match provider.mode {
        PublicationMode::Delegated => {
            for slot in DkimSlot::ALL {
                let selector = slot.selector();
                let target = format!("{selector}.dkim.{key}.{hz}");
                let host = format!("{selector}._domainkey");
                customer.add(Required, SendMail, host, Cname(target));
                if let Some(public) = claim.dkim.get(&slot) {
                    let host = format!("{selector}.dkim.{key}");
                    hosted.add(Required, SendMail, host, Txt(public.record_value()));
                }
            }
            let mut delegate = |tier, purpose, host: &str, label: &str| {
                customer.add(tier, purpose, host, Cname(format!("{label}.{key}.{hz}")));
            };
            delegate(Required, SendMail, "_dmarc", "dmarc");
            delegate(Recommended, TransportSecurity, "_mta-sts", "sts-id");
            delegate(Recommended, TransportSecurity, "mta-sts", "sts-web");
            delegate(Recommended, TransportSecurity, "_smtp._tls", "tlsrpt");

            let mut host = |tier, purpose, label: &str, data| {
                hosted.add(tier, purpose, format!("{label}.{key}"), data);
            };
            host(Required, SendMail, "dmarc", Txt(dmarc_value(domain)));
            host(Recommended, TransportSecurity, "sts-id", Txt(sts_id));
            host(
                Recommended,
                TransportSecurity,
                "sts-web",
                Cname(web.clone()),
            );
            let rpt = format!("v=TLSRPTv1; rua=https://{web}/tlsrpt/v1/{key}");
            host(Recommended, TransportSecurity, "tlsrpt", Txt(rpt));
        }
        PublicationMode::Inline => {
            for (slot, public) in &claim.dkim {
                let host = format!("{}._domainkey", slot.selector());
                customer.add(Required, SendMail, host, Txt(public.record_value()));
            }
            customer.add(Required, SendMail, "_dmarc", Txt(dmarc_value(domain)));
            customer.add(Recommended, TransportSecurity, "_mta-sts", Txt(sts_id));
            customer.add(
                Recommended,
                TransportSecurity,
                "mta-sts",
                Cname(web.clone()),
            );
            let rpt = format!("v=TLSRPTv1; rua=https://{web}/tlsrpt/v1");
            customer.add(Recommended, TransportSecurity, "_smtp._tls", Txt(rpt));
        }
    }
    if let Some(jmap) = &provider.jmap_host {
        let data = Srv {
            priority: 0,
            weight: 1,
            port: 443,
            target: bare(jmap),
        };
        customer.add(Recommended, Discovery, "_jmap._tcp", data);
    }
    Ok(RecordSet {
        customer: customer.records,
        hosted: hosted.records,
    })
}
