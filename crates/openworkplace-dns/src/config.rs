//! The operator's settings.

use serde::Serialize;

use crate::name::is_queryable_name;

/// Whether the customer publishes CNAMEs into the operator's zone, or real values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PublicationMode {
    /// CNAMEs for DKIM, DMARC, MTA-STS and TLS-RPT point into the hosted zone.
    Delegated,
    /// Every record holds its real value.
    Inline,
}

/// One inbound mail host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MxHost {
    /// MX preference.
    pub preference: u16,
    /// Host name, with or without a final dot.
    pub host: String,
}

impl MxHost {
    /// A mail host.
    pub fn new(preference: u16, host: impl Into<String>) -> Self {
        Self {
            preference,
            host: host.into(),
        }
    }
}

/// The settings are unusable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// No MX host.
    #[error("at least one MX host is needed")]
    NoMx,
    /// A setting is not a public host name.
    #[error("'{0}' is not a public host name")]
    Host(String),
    /// The MTA-STS id is not 1 to 32 letters and digits.
    #[error("the MTA-STS id must be 1 to 32 letters and digits")]
    MtaStsId,
}

impl ConfigError {
    /// Stable machine-readable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoMx => "config.no_mx",
            Self::Host(_) => "config.host",
            Self::MtaStsId => "config.mta_sts_id",
        }
    }
}

/// What the operator runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProviderConfig {
    /// Inbound mail hosts.
    pub mx: Vec<MxHost>,
    /// The name in `include:`. `None` publishes `v=spf1 mx ~all` (a single box).
    pub spf_include: Option<String>,
    /// The zone delegated CNAMEs point into. Unused in inline mode.
    pub hosted_zone: String,
    /// How records are published.
    pub mode: PublicationMode,
    /// The host serving MTA-STS policies and receiving TLS reports.
    pub web_host: String,
    /// JMAP discovery target, if offered.
    pub jmap_host: Option<String>,
    /// Current MTA-STS policy id.
    pub mta_sts_id: String,
    /// TTL to suggest.
    pub ttl: u32,
}

/// Lower case, no final dot.
pub(crate) fn bare(host: &str) -> String {
    host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase()
}

impl ProviderConfig {
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        if self.mx.is_empty() {
            return Err(ConfigError::NoMx);
        }
        let hosted = (self.mode == PublicationMode::Delegated).then_some(&self.hosted_zone);
        let hosts = self
            .mx
            .iter()
            .map(|m| &m.host)
            .chain(&self.spf_include)
            .chain(hosted)
            .chain([&self.web_host])
            .chain(&self.jmap_host);
        for host in hosts {
            if !is_queryable_name(host) {
                return Err(ConfigError::Host(host.escape_debug().to_string()));
            }
        }
        let id = &self.mta_sts_id;
        if !valid_sts_id(id) {
            return Err(ConfigError::MtaStsId);
        }
        Ok(())
    }

    /// The SPF mechanism that authorises this service.
    pub(crate) fn spf_mechanism(&self) -> String {
        match &self.spf_include {
            Some(include) => format!("include:{}", bare(include)),
            None => "mx".to_string(),
        }
    }
}

pub(crate) fn valid_sts_id(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}
