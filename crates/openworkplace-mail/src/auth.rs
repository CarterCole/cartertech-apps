//! Sender authentication, behind a trait so that the receiver can be tested without DNS,
//! and what its results mean for delivery (`mail.md` section 4.2).

use std::net::IpAddr;

use async_trait::async_trait;
use openworkplace_types::mail::{Authentication, DkimVerdict, Verdict};
use openworkplace_types::meta::AuthVerdicts;

/// What there is to authenticate.
#[derive(Clone, Copy)]
pub struct AuthInput<'a> {
    /// The client's address.
    pub ip: IpAddr,
    /// The EHLO or HELO argument.
    pub helo: &'a str,
    /// The envelope sender; `None` for the null reverse-path.
    pub mail_from: Option<&'a str>,
    /// This server's name.
    pub hostname: &'a str,
    /// The message as received.
    pub message: &'a [u8],
}

/// The Author Domain's published DMARC policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DmarcPolicy {
    /// Ask for nothing.
    None,
    /// Treat failures as suspicious.
    Quarantine,
    /// Refuse failures.
    Reject,
}

impl DmarcPolicy {
    /// The record's word.
    pub fn as_str(self) -> &'static str {
        match self {
            DmarcPolicy::None => "none",
            DmarcPolicy::Quarantine => "quarantine",
            DmarcPolicy::Reject => "reject",
        }
    }
}

/// The results of SPF, DKIM and DMARC.
#[derive(Debug, Clone, Default)]
pub struct AuthReport {
    /// SPF.
    pub spf: Verdict,
    /// One entry per signature.
    pub dkim: Vec<DkimVerdict>,
    /// DMARC.
    pub dmarc: Verdict,
    /// The published policy.
    pub policy: Option<DmarcPolicy>,
}

impl AuthReport {
    /// A report saying every lookup failed for now.
    pub fn unavailable() -> Self {
        AuthReport {
            spf: Verdict::Temperror,
            dkim: Vec::new(),
            dmarc: Verdict::Temperror,
            policy: None,
        }
    }

    /// A pass if any signature passed, else the first result.
    pub fn best_dkim(&self) -> Verdict {
        if self.dkim.iter().any(|d| d.result == Verdict::Pass) {
            Verdict::Pass
        } else {
            self.dkim.first().map(|d| d.result).unwrap_or_default()
        }
    }

    pub(crate) fn readable(&self) -> AuthVerdicts {
        AuthVerdicts {
            spf: self.spf,
            dkim: self.best_dkim(),
            dmarc: self.dmarc,
        }
    }

    pub(crate) fn sealed(&self) -> Authentication {
        Authentication {
            spf: Some(self.spf),
            dkim: self.dkim.clone(),
            dmarc: Some(self.dmarc),
            dmarc_policy: self.policy.map(|p| p.as_str().to_owned()),
            arc: None,
        }
    }
}

/// Checks who sent a message. It must answer within the delivery's time budget; the
/// caller stops waiting after [`crate::MailConfig::auth_timeout`].
#[async_trait]
pub trait Authenticator: Send + Sync + 'static {
    /// Authenticate one message.
    async fn authenticate(&self, input: AuthInput<'_>) -> AuthReport;
}

/// Checks nothing: every result is `none`.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoAuthentication;

#[async_trait]
impl Authenticator for NoAuthentication {
    async fn authenticate(&self, _: AuthInput<'_>) -> AuthReport {
        AuthReport::default()
    }
}

/// What to do with a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Disposition {
    Deliver,
    Junk,
    Reject,
    Defer,
}

/// `from_is_hosted`: the Author Domain is one of this installation's. `list`: the message
/// carries mailing-list fields, which marks an indirect flow.
pub(crate) fn disposition(report: &AuthReport, from_is_hosted: bool, list: bool) -> Disposition {
    match report.dmarc {
        Verdict::Fail if from_is_hosted => Disposition::Reject,
        Verdict::Fail => match report.policy {
            Some(DmarcPolicy::Reject) if !list => Disposition::Reject,
            Some(DmarcPolicy::Reject | DmarcPolicy::Quarantine) => Disposition::Junk,
            _ => Disposition::Deliver,
        },
        Verdict::Temperror if from_is_hosted => Disposition::Defer,
        _ => Disposition::Deliver,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_combine_as_designed() {
        use Disposition::*;
        let report = |dmarc, policy| AuthReport {
            dmarc,
            policy,
            ..Default::default()
        };
        for (dmarc, policy, hosted, list, want) in [
            (
                Verdict::Pass,
                Some(DmarcPolicy::Reject),
                true,
                false,
                Deliver,
            ),
            (Verdict::None, None, true, false, Deliver),
            (
                Verdict::Fail,
                Some(DmarcPolicy::None),
                false,
                false,
                Deliver,
            ),
            (
                Verdict::Fail,
                Some(DmarcPolicy::Quarantine),
                false,
                false,
                Junk,
            ),
            (
                Verdict::Fail,
                Some(DmarcPolicy::Reject),
                false,
                false,
                Reject,
            ),
            (Verdict::Fail, Some(DmarcPolicy::Reject), false, true, Junk),
            (Verdict::Fail, Some(DmarcPolicy::None), true, true, Reject),
            (Verdict::Temperror, None, false, false, Deliver),
            (Verdict::Temperror, None, true, false, Defer),
        ] {
            assert_eq!(disposition(&report(dmarc, policy), hosted, list), want);
        }
    }
}
