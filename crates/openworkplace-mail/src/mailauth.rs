//! SPF, DKIM and DMARC with `mail-auth` over DNS. ARC is not checked.

use async_trait::async_trait;
use mail_auth::dkim::VerifySignature;
use mail_auth::dmarc::Policy;
use mail_auth::dmarc::verify::DmarcParameters;
use mail_auth::spf::verify::SpfParameters;
use mail_auth::{AuthenticatedMessage, DkimResult, DmarcResult, MessageAuthenticator, SpfResult};
use openworkplace_types::mail::{DkimVerdict, Verdict};

use crate::auth::{AuthInput, AuthReport, Authenticator, DmarcPolicy};

/// The most DKIM signatures reported.
const MAX_SIGNATURES: usize = 8;

/// Authentication over DNS.
pub struct DnsAuthentication {
    resolver: MessageAuthenticator,
}

/// The DNS resolver could not be set up.
#[derive(Debug, thiserror::Error)]
#[error("cannot set up the DNS resolver")]
pub struct ResolverError;

impl DnsAuthentication {
    /// Use the system's resolvers.
    pub fn system() -> Result<Self, ResolverError> {
        Ok(DnsAuthentication {
            resolver: MessageAuthenticator::new_system_conf().map_err(|_| ResolverError)?,
        })
    }

    /// Use a configured `mail-auth` authenticator.
    pub fn new(resolver: MessageAuthenticator) -> Self {
        DnsAuthentication { resolver }
    }
}

fn spf_verdict(r: SpfResult) -> Verdict {
    match r {
        SpfResult::Pass => Verdict::Pass,
        SpfResult::Fail => Verdict::Fail,
        SpfResult::SoftFail => Verdict::Softfail,
        SpfResult::Neutral => Verdict::Neutral,
        SpfResult::TempError => Verdict::Temperror,
        SpfResult::PermError => Verdict::Permerror,
        SpfResult::None => Verdict::None,
    }
}

fn dkim_verdict(r: &DkimResult) -> Verdict {
    match r {
        DkimResult::Pass => Verdict::Pass,
        DkimResult::Fail(_) => Verdict::Fail,
        DkimResult::Neutral(_) => Verdict::Neutral,
        DkimResult::PermError(_) => Verdict::Permerror,
        DkimResult::TempError(_) => Verdict::Temperror,
        DkimResult::None => Verdict::None,
    }
}

#[async_trait]
impl Authenticator for DnsAuthentication {
    async fn authenticate(&self, input: AuthInput<'_>) -> AuthReport {
        let postmaster = format!("postmaster@{}", input.helo);
        let sender = input.mail_from.unwrap_or(&postmaster);
        let sender_domain = sender.rsplit_once('@').map_or(input.helo, |(_, d)| d);
        let spf = self
            .resolver
            .verify_spf(SpfParameters::mail_from(
                input.ip,
                input.helo,
                input.hostname,
                sender,
            ))
            .await;
        let Some(message) = AuthenticatedMessage::parse(input.message) else {
            return AuthReport {
                spf: spf_verdict(spf.result()),
                ..Default::default()
            };
        };
        let dkim = self.resolver.verify_dkim(&message).await;
        let dmarc = self
            .resolver
            .verify_dmarc(DmarcParameters::new(&message, &dkim, sender_domain, &spf))
            .await;
        AuthReport {
            spf: spf_verdict(spf.result()),
            dkim: dkim
                .iter()
                .take(MAX_SIGNATURES)
                .filter_map(|out| {
                    let signature = out.signature()?;
                    Some(DkimVerdict {
                        d: signature.domain().to_owned(),
                        s: Some(signature.selector().to_owned()),
                        result: dkim_verdict(out.result()),
                    })
                })
                .collect(),
            dmarc: match dmarc.result() {
                DmarcResult::Pass => Verdict::Pass,
                DmarcResult::Fail(_) => Verdict::Fail,
                DmarcResult::TempError(_) => Verdict::Temperror,
                DmarcResult::PermError(_) => Verdict::Permerror,
                DmarcResult::None => Verdict::None,
            },
            policy: match dmarc.policy() {
                Policy::Reject => Some(DmarcPolicy::Reject),
                Policy::Quarantine => Some(DmarcPolicy::Quarantine),
                Policy::None => Some(DmarcPolicy::None),
                Policy::Unspecified => None,
            },
        }
    }
}
