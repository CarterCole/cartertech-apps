//! The setup check: the rubric of dns.md section 5.6, as a function of what a
//! [`Resolver`] answers.

mod dkim;
mod dmarc;
mod mx;
mod spf;
mod transport;
mod zone;

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::config::{ProviderConfig, bare};
use crate::dkim::{DkimAlgorithm, DkimSlot};
use crate::name::is_queryable_name;
use crate::records::{DomainClaim, ExpectedRecord, RecordSet, generate};
use crate::resolver::{Answer, LookupError, Record, RecordData, RecordType, Resolver};
use crate::token::OwnershipToken;

/// The most questions one check puts to the resolver.
pub const MAX_LOOKUPS: usize = 100;
const MAX_CNAME_HOPS: usize = 8;

/// The verdict of one rubric row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Correct.
    Pass,
    /// Nothing to do.
    Info,
    /// Works, should be improved.
    Warn,
    /// Broken.
    Fail,
    /// Could not be checked; try again.
    Error,
    /// Not applicable or not possible here.
    Skipped,
}

/// What to do to a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FixAction {
    /// Create it.
    Add,
    /// Change its value.
    Replace,
    /// Remove it.
    Delete,
    /// Combine several records into this one.
    Merge,
}

/// A machine-readable repair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fix {
    /// What to do.
    pub action: FixAction,
    /// Host relative to the domain; `@` is the domain.
    pub host: String,
    /// Record type.
    pub record_type: RecordType,
    /// Value as pasted.
    pub value: String,
    /// Suggested TTL.
    pub ttl: u32,
}

/// One rubric row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckResult {
    /// Stable code of the row, such as `spf.single`.
    pub id: String,
    /// Verdict.
    pub status: Status,
    /// Stable code of the particular cause, where a row has several.
    pub reason: Option<&'static str>,
    /// Text for the user. It quotes DNS data, so escape it for display.
    pub message: String,
    /// Repairs.
    pub fixes: Vec<Fix>,
}

/// How mail for the domain is delivered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum DeliveryMode {
    /// This service is the only MX.
    #[default]
    Hosted,
    /// This service is MX; the listed hosts may be too.
    Split {
        /// Other MX hosts the admin declared.
        other_hosts: Vec<String>,
    },
    /// MX is elsewhere; the service only sends.
    External,
}

/// What to check.
#[derive(Debug, Clone)]
pub struct CheckInput {
    /// The claim.
    pub claim: DomainClaim,
    /// The operator's settings.
    pub provider: ProviderConfig,
    /// Delivery mode.
    pub delivery: DeliveryMode,
    /// Tokens of this tenant's earlier, expired claims of the domain.
    pub previous_tokens: Vec<OwnershipToken>,
    /// Whether the claim has been verified before.
    pub previously_verified: bool,
}

impl CheckInput {
    /// A first check of a hosted domain.
    pub fn new(claim: DomainClaim, provider: ProviderConfig) -> Self {
        Self {
            claim,
            provider,
            delivery: DeliveryMode::Hosted,
            previous_tokens: Vec::new(),
            previously_verified: false,
        }
    }
}

/// The one-word summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// Ownership is not proven yet.
    Setup,
    /// Everything required passes.
    Ready,
    /// Ready, with something to improve.
    ReadyWithAdvice,
    /// A required check fails.
    NeedsAttention,
    /// A verified domain lost its ownership proof.
    AtRisk,
    /// Something required could not be checked.
    Unknown,
}

/// MTA-STS policy mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StsMode {
    /// Report only.
    Testing,
    /// Required.
    Enforce,
    /// Withdrawn.
    None,
}

/// What this check shows the domain can do. Granting and withdrawing over time is the
/// caller's lifecycle.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    /// Ownership and MX pass.
    pub receive: bool,
    /// Ownership, SPF, an RSA and Ed25519 key (whichever are issued) and DMARC pass.
    pub send: bool,
    /// The policy mode being served, if every MTA-STS row passes.
    pub mta_sts: Option<StsMode>,
    /// TLS reporting is set up.
    pub tls_rpt: bool,
}

/// The result of a check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckReport {
    /// Rows, in the order checked. Each id occurs once.
    pub results: Vec<CheckResult>,
    /// Summary.
    pub health: Health,
    /// What works.
    pub capabilities: Capabilities,
}

impl CheckReport {
    /// The row with this id.
    pub fn get(&self, id: &str) -> Option<&CheckResult> {
        self.results.iter().find(|r| r.id == id)
    }

    fn passes(&self, id: &str) -> bool {
        self.get(id).is_some_and(|r| r.status == Status::Pass)
    }

    fn fails(&self, id: &str) -> bool {
        self.get(id).is_some_and(|r| r.status == Status::Fail)
    }
}

/// Where a chain of aliases ended.
enum End {
    Records(Vec<Record>),
    NoData,
    NxDomain,
    Loop,
    TooLong,
    Error(LookupError),
}

struct Chain {
    /// Alias targets followed, in order.
    cnames: Vec<String>,
    end: End,
}

impl Chain {
    fn records(&self) -> &[Record] {
        match &self.end {
            End::Records(r) => r,
            _ => &[],
        }
    }

    /// The lookup error, if the chain gives no definite answer.
    fn error(&self) -> Option<&LookupError> {
        match &self.end {
            End::Error(LookupError::Blocked) => None,
            End::Error(e) => Some(e),
            _ => None,
        }
    }

    /// A definite fault in the chain itself: (reason, description).
    fn fault(&self) -> Option<(&'static str, &'static str)> {
        match &self.end {
            End::Loop => Some(("cname_loop", "its aliases point back to each other")),
            End::TooLong => Some(("cname_too_long", "it goes through more than 8 aliases")),
            End::NxDomain if !self.cnames.is_empty() => {
                Some(("cname_dangling", "it points to a name that does not exist"))
            }
            End::Error(LookupError::Blocked) => Some((
                "blocked_name",
                "it points at a private or reserved name, which is not looked up",
            )),
            _ => None,
        }
    }
}

/// Text from DNS made safe to quote: no control characters, bounded length.
fn show(value: &str) -> String {
    let mut out: String = value
        .chars()
        .filter(|c| !c.is_control() && !is_invisible(*c))
        .take(200)
        .collect();
    if value.chars().count() > 200 {
        out.push_str("...");
    }
    out
}

fn is_invisible(c: char) -> bool {
    matches!(c, '\u{a0}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}' | '\u{feff}')
}

fn is_quote(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | '\u{201c}' | '\u{201d}' | '\u{2018}' | '\u{2019}'
    )
}

/// Stray quotes or invisible characters pasted into a value.
fn text_problem(value: &str) -> Option<(&'static str, &'static str)> {
    if value.starts_with(is_quote) || value.ends_with(is_quote) {
        Some((
            "quoted",
            "The value has an extra pair of quotation marks around it. Remove them.",
        ))
    } else if value.chars().any(|c| is_invisible(c) || c.is_control()) {
        Some((
            "invisible_characters",
            "The value contains invisible characters, usually copied from a web page. Type it again.",
        ))
    } else {
        None
    }
}

/// The value as it was probably meant, for recognising a damaged record.
fn clean(value: &str) -> String {
    let visible: String = value
        .chars()
        .filter(|c| !is_invisible(*c) && !c.is_control())
        .collect();
    visible
        .trim_matches(|c: char| is_quote(c) || c == ' ')
        .to_string()
}

/// One TXT record with its strings joined.
struct Text {
    value: String,
    strings: usize,
}

fn texts(records: &[Record]) -> Vec<Text> {
    records
        .iter()
        .filter_map(|r| match &r.data {
            RecordData::Txt(strings) => Some(Text {
                value: String::from_utf8_lossy(&strings.concat()).into_owned(),
                strings: strings.len(),
            }),
            _ => None,
        })
        .collect()
}

/// A `name=value; ...` list, as DKIM, DMARC, MTA-STS and TLS-RPT use.
fn tags(value: &str) -> Vec<(&str, &str)> {
    value
        .split(';')
        .filter(|part| !part.trim().is_empty())
        .map(|part| {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            (name.trim(), value.trim())
        })
        .collect()
}

fn cname_target(records: &[Record]) -> Option<String> {
    records.iter().find_map(|r| match &r.data {
        RecordData::Cname(t) => Some(bare(t)),
        _ => None,
    })
}

type Cached = Result<Answer, LookupError>;

struct Ctx<'a, R> {
    resolver: &'a R,
    input: &'a CheckInput,
    set: RecordSet,
    domain: &'a str,
    results: Vec<CheckResult>,
    cache: BTreeMap<(String, RecordType), Cached>,
    wildcard: BTreeMap<RecordType, Vec<RecordData>>,
    /// DKIM slots with a key that verify.
    signing: BTreeSet<DkimSlot>,
    sts_mode: Option<StsMode>,
}

fn data_of(records: &[Record]) -> Vec<RecordData> {
    records.iter().map(|r| r.data.clone()).collect()
}

/// Whether two answers hold the same data, in any order.
fn same_data(a: &[RecordData], b: &[RecordData]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

impl<R: Resolver> Ctx<'_, R> {
    /// One question, without following aliases. Refuses internal names, counts against
    /// the budget, and treats a wildcard's answer below the domain as absence.
    async fn lookup(&mut self, name: &str, rtype: RecordType) -> Cached {
        let name = bare(name);
        if !is_queryable_name(&name) {
            return Err(LookupError::Blocked);
        }
        let key = (name, rtype);
        let answer = match self.cache.get(&key) {
            Some(cached) => cached.clone(),
            None => {
                if self.cache.len() >= MAX_LOOKUPS {
                    return Err(LookupError::Budget);
                }
                let answer = self.resolver.lookup(&key.0, rtype).await;
                self.cache.insert(key.clone(), answer.clone());
                answer
            }
        };
        if let (Ok(Answer::Records(records)), Some(wild)) = (&answer, self.wildcard.get(&rtype)) {
            let below = key
                .0
                .strip_suffix(self.domain)
                .is_some_and(|p| p.ends_with('.'));
            if below && same_data(&data_of(records), wild) {
                return Ok(Answer::NoData);
            }
        }
        answer
    }

    /// Records of a type at exactly this name; an alias or an absence gives none.
    async fn own_records(
        &mut self,
        name: &str,
        rtype: RecordType,
    ) -> Result<Vec<Record>, LookupError> {
        match self.lookup(name, rtype).await? {
            Answer::Records(mut records) => {
                records.retain(|r| r.data.record_type() == rtype);
                Ok(records)
            }
            Answer::NoData | Answer::NxDomain => Ok(Vec::new()),
        }
    }

    /// A question, following aliases.
    async fn follow(&mut self, name: &str, rtype: RecordType) -> Chain {
        let mut cnames: Vec<String> = Vec::new();
        let mut current = bare(name);
        let start = current.clone();
        let end = loop {
            match self.lookup(&current, rtype).await {
                Err(e) => break End::Error(e),
                Ok(Answer::NoData) => break End::NoData,
                Ok(Answer::NxDomain) => break End::NxDomain,
                Ok(Answer::Records(records)) => {
                    let alias = (rtype != RecordType::Cname)
                        .then(|| cname_target(&records))
                        .flatten();
                    let Some(target) = alias else {
                        break End::Records(records);
                    };
                    if target == start || cnames.contains(&target) {
                        break End::Loop;
                    }
                    if cnames.len() >= MAX_CNAME_HOPS {
                        break End::TooLong;
                    }
                    cnames.push(target.clone());
                    current = target;
                }
            }
        };
        Chain { cnames, end }
    }

    /// Whether anything of these types exists at a name (for spotting doubled names).
    async fn exists(&mut self, name: &str, types: &[RecordType]) -> bool {
        for &rtype in types {
            if matches!(self.lookup(name, rtype).await, Ok(Answer::Records(_))) {
                return true;
            }
        }
        false
    }

    fn push(&mut self, id: impl Into<String>, status: Status, message: impl Into<String>) {
        self.explain(id, status, None, message, Vec::new());
    }

    fn explain(
        &mut self,
        id: impl Into<String>,
        status: Status,
        reason: Option<&'static str>,
        message: impl Into<String>,
        fixes: Vec<Fix>,
    ) {
        self.results.push(CheckResult {
            id: id.into(),
            status,
            reason,
            message: message.into(),
            fixes,
        });
    }

    fn unchecked(&mut self, id: impl Into<String>, error: &LookupError) {
        let message = format!("This could not be checked ({error}). It will be tried again.");
        self.push(id, Status::Error, message);
    }

    /// The expected customer records at a host.
    fn expected(&self, host: &str) -> impl Iterator<Item = &ExpectedRecord> {
        self.set.customer.iter().filter(move |r| r.host == host)
    }

    fn fix(
        &self,
        action: FixAction,
        host: &str,
        record_type: RecordType,
        value: impl Into<String>,
    ) -> Fix {
        Fix {
            action,
            host: host.to_string(),
            record_type,
            value: value.into(),
            ttl: self.input.provider.ttl,
        }
    }

    /// Adds the expected records at a host.
    fn add_fixes(&self, host: &str) -> Vec<Fix> {
        self.expected(host)
            .map(|r| {
                self.fix(
                    FixAction::Add,
                    host,
                    r.data.record_type(),
                    r.data.presentation(),
                )
            })
            .collect()
    }

    fn report(self) -> CheckReport {
        let mut report = CheckReport {
            results: self.results,
            health: Health::Unknown,
            capabilities: Capabilities::default(),
        };
        let owned = report.passes("own.matches");
        let external = self.input.delivery == DeliveryMode::External;
        let keys = &self.input.claim.dkim;
        let signs = |algorithm: DkimAlgorithm| {
            !keys.keys().any(|s| s.algorithm() == algorithm)
                || self.signing.iter().any(|s| s.algorithm() == algorithm)
        };
        let spf_ok = report.passes("spf.authorises")
            && ![
                "spf.single",
                "spf.syntax",
                "spf.lookups",
                "spf.void",
                "spf.include",
            ]
            .iter()
            .any(|id| report.fails(id));
        let dmarc_ok = report.passes("dmarc.present")
            && !report.fails("dmarc.single")
            && !report.fails("dmarc.syntax");
        report.capabilities = Capabilities {
            receive: owned && !external && report.passes("mx.ours") && !report.fails("mx.target"),
            send: owned
                && spf_ok
                && dmarc_ok
                && !keys.is_empty()
                && signs(DkimAlgorithm::Rsa)
                && signs(DkimAlgorithm::Ed25519),
            mta_sts: self.sts_mode,
            tls_rpt: report.passes("tlsrpt.record"),
        };

        let required = |r: &&CheckResult| {
            ["name.", "zone.", "own.", "mx.", "spf.", "dkim.", "dmarc."]
                .iter()
                .any(|p| r.id.starts_with(p))
        };
        let any = |status| {
            report
                .results
                .iter()
                .filter(required)
                .any(|r| r.status == status)
        };
        let ownership_unknown = report
            .results
            .iter()
            .any(|r| r.id.starts_with("own.") && r.status == Status::Error);
        report.health = if ownership_unknown {
            Health::Unknown
        } else if !owned {
            if self.input.previously_verified {
                Health::AtRisk
            } else {
                Health::Setup
            }
        } else if any(Status::Fail) {
            Health::NeedsAttention
        } else if any(Status::Error) {
            Health::Unknown
        } else if report
            .results
            .iter()
            .any(|r| matches!(r.status, Status::Warn | Status::Fail))
        {
            Health::ReadyWithAdvice
        } else {
            Health::Ready
        };
        report
    }
}

/// Checks a domain's DNS against the claim. It changes nothing and depends only on its
/// input and the resolver's answers.
pub async fn check_domain<R: Resolver>(resolver: &R, input: &CheckInput) -> CheckReport {
    let set = match generate(&input.claim, &input.provider) {
        Ok(set) => set,
        Err(error) => {
            return CheckReport {
                results: vec![CheckResult {
                    id: "config.invalid".into(),
                    status: Status::Error,
                    reason: Some(error.code()),
                    message: "There is a problem on our side and we are working on it.".into(),
                    fixes: Vec::new(),
                }],
                health: Health::Unknown,
                capabilities: Capabilities::default(),
            };
        }
    };
    let mut ctx = Ctx {
        resolver,
        input,
        set,
        domain: input.claim.domain.as_str(),
        results: Vec::new(),
        cache: BTreeMap::new(),
        wildcard: BTreeMap::new(),
        signing: BTreeSet::new(),
        sts_mode: None,
    };
    if zone::zone(&mut ctx).await {
        zone::ownership(&mut ctx).await;
        mx::check(&mut ctx).await;
        spf::check(&mut ctx).await;
        dkim::check(&mut ctx).await;
        dmarc::check(&mut ctx).await;
        transport::mta_sts(&mut ctx).await;
        transport::tls_rpt(&mut ctx).await;
        transport::jmap(&mut ctx).await;
    }
    ctx.report()
}
