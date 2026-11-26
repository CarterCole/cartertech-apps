//! DMARC (RFC 9989).

use super::{Chain, Ctx, FixAction, Status, clean, show, tags, texts};
use crate::config::{PublicationMode, bare};
use crate::name::organisational_domain;
use crate::records::dmarc_value;
use crate::resolver::{LookupError, RecordType, Resolver};

const KNOWN: &[&str] = &[
    "v", "p", "sp", "np", "adkim", "aspf", "fo", "rua", "ruf", "t", "psd",
];
const REMOVED: &[&str] = &["pct", "rf", "ri"];
/// External report destinations checked per record.
const MAX_REPORT_HOSTS: usize = 5;

fn is_dmarc(value: &str) -> bool {
    tags(value).first() == Some(&("v", "DMARC1"))
}

/// Starts like a DMARC record but is not one.
fn looks_like_dmarc(value: &str) -> bool {
    clean(value)
        .to_ascii_lowercase()
        .replace(' ', "")
        .starts_with("v=dmarc1")
}

fn records(chain: &Chain) -> (Vec<String>, Option<String>) {
    let all = texts(chain.records());
    let valid = all
        .iter()
        .filter(|t| is_dmarc(&t.value))
        .map(|t| t.value.clone())
        .collect();
    let near = all
        .iter()
        .find(|t| !is_dmarc(&t.value) && looks_like_dmarc(&t.value))
        .map(|t| t.value.clone());
    (valid, near)
}

fn rank(policy: &str) -> u8 {
    match policy {
        "reject" => 2,
        "quarantine" => 1,
        _ => 0,
    }
}

pub(super) async fn check<R: Resolver>(ctx: &mut Ctx<'_, R>) {
    let domain = ctx.domain;
    let name = format!("_dmarc.{domain}");
    let chain = ctx.follow(&name, RecordType::Txt).await;
    if let Some(e) = chain.error() {
        return ctx.unchecked("dmarc.present", e);
    }
    let (mut found, near) = records(&chain);
    let mut applies_to = domain.to_string();

    // A subdomain inherits the organisational domain's record.
    let organisation = organisational_domain(domain);
    if found.is_empty() && near.is_none() && chain.cnames.is_empty() && organisation != domain {
        let parent = ctx
            .follow(&format!("_dmarc.{organisation}"), RecordType::Txt)
            .await;
        if let Some(e) = parent.error() {
            return ctx.unchecked("dmarc.present", e);
        }
        found = records(&parent).0;
        if !found.is_empty() {
            applies_to = organisation.to_string();
        }
    }

    let add = ctx.add_fixes("_dmarc");
    let wrong_start = near.as_ref().map(|value| {
        let start: String = value.chars().take(20).collect();
        format!(
            "A DMARC record must begin with `v=DMARC1` in capitals, with no quotation marks. Found: `{}`.",
            show(&start)
        )
    });
    if let Some(message) = &wrong_start {
        let fix = ctx.fix(
            FixAction::Replace,
            "_dmarc",
            RecordType::Txt,
            dmarc_value(domain),
        );
        ctx.explain(
            "dmarc.syntax",
            Status::Fail,
            None,
            message.clone(),
            vec![fix],
        );
    }
    let Some(record) = found.first().cloned() else {
        let managed = ctx.input.provider.mode == PublicationMode::Delegated
            && chain.cnames.first().is_some_and(|t| {
                *t == format!(
                    "dmarc.{}.{}",
                    ctx.input.claim.key.as_str(),
                    bare(&ctx.input.provider.hosted_zone)
                )
            });
        let doubled = ctx
            .exists(
                &format!("{name}.{domain}"),
                &[RecordType::Cname, RecordType::Txt],
            )
            .await;
        let (reason, message) = if managed {
            (
                Some("operator"),
                "Your record is correct. There is a problem on our side and we are working on it."
                    .to_string(),
            )
        } else {
            let (reason, extra) = match chain.fault() {
                _ if doubled => (
                    Some("doubled"),
                    " It was created with your domain added twice; enter only `_dmarc`.".into(),
                ),
                Some((reason, fault)) => (
                    Some(reason),
                    format!(" The name cannot be read because {fault}."),
                ),
                None => (None, String::new()),
            };
            let value = add.first().map(|f| f.value.as_str()).unwrap_or_default();
            let kind = add.first().map_or("TXT", |f| f.record_type.as_str());
            (
                reason,
                format!(
                    "No DMARC record. Large mail providers ask senders for one, and without it anyone can put your domain in a From address. Add a {kind} record with host `_dmarc` and value `{value}`, or your own TXT record starting `v=DMARC1; p=none`.{extra}"
                ),
            )
        };
        let fixes = if managed { Vec::new() } else { add };
        return ctx.explain("dmarc.present", Status::Fail, reason, message, fixes);
    };
    ctx.push("dmarc.present", Status::Pass, "A DMARC record applies.");

    if found.len() > 1 {
        let message = format!(
            "{} DMARC records found at _dmarc.{applies_to}. When there is more than one, receivers ignore all of them. Keep one: `{}`.",
            found.len(),
            show(&record)
        );
        let fix = ctx.fix(FixAction::Merge, "_dmarc", RecordType::Txt, record);
        return ctx.explain("dmarc.single", Status::Fail, None, message, vec![fix]);
    }
    ctx.push("dmarc.single", Status::Pass, "There is one DMARC record.");

    let pairs = tags(&record);
    let get = |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
    let policy = get("p").map(str::to_ascii_lowercase);
    let names = |wanted: &dyn Fn(&str) -> bool| -> String {
        let list: Vec<String> = pairs
            .iter()
            .filter(|(n, _)| wanted(n))
            .map(|(n, _)| show(n))
            .collect();
        list.join(", ")
    };
    let removed = names(&|n| REMOVED.contains(&n));
    let unknown = names(&|n| !REMOVED.contains(&n) && !KNOWN.contains(&n));
    if wrong_start.is_some() {
        // Already reported against the other record.
    } else if let Some(bad) = policy
        .as_deref()
        .filter(|p| !["none", "quarantine", "reject"].contains(p))
    {
        let message = format!(
            "`p={}` is not a DMARC policy. Use none, quarantine or reject.",
            show(bad)
        );
        ctx.push("dmarc.syntax", Status::Fail, message);
    } else if policy.is_none() {
        let message = "The record has no `p=` policy. Add `p=none`.";
        ctx.push("dmarc.syntax", Status::Warn, message);
    } else if !removed.is_empty() {
        let message = format!(
            "`{removed}` were removed from DMARC by RFC 9989 and newer receivers ignore them. To test a stricter policy use `t=y`."
        );
        ctx.push("dmarc.syntax", Status::Warn, message);
    } else if !unknown.is_empty() {
        let message = format!("The record has unknown tags: {unknown}.");
        ctx.push("dmarc.syntax", Status::Warn, message);
    } else {
        ctx.push(
            "dmarc.syntax",
            Status::Pass,
            "The DMARC record is well formed.",
        );
    }

    match policy.as_deref() {
        Some("quarantine") => ctx.push(
            "dmarc.policy",
            Status::Pass,
            "Mail that fails the checks is treated as suspicious.",
        ),
        Some("reject") => ctx.push(
            "dmarc.policy",
            Status::Info,
            "With `p=reject`, messages your users send to mailing lists may be refused by other receivers.",
        ),
        Some("none") => ctx.push(
            "dmarc.policy",
            Status::Info,
            "The domain is only monitored. Tighten the policy once reports show your mail passes.",
        ),
        _ => {}
    }
    if let (Some(p), Some(sp)) = (&policy, get("sp"))
        && rank(&sp.to_ascii_lowercase()) < rank(p)
    {
        let message = format!(
            "Subdomains are less protected (`sp={}`). Remove `sp` unless a subdomain sends mail that fails checks.",
            show(sp)
        );
        ctx.push("dmarc.subdomains", Status::Warn, message);
    }
    reports(ctx, &applies_to, get("rua")).await;
}

/// Reports sent to another organisation need that organisation's permission
/// (RFC 9990 section 4).
async fn reports<R: Resolver>(ctx: &mut Ctx<'_, R>, domain: &str, rua: Option<&str>) {
    let mut hosts: Vec<String> = rua
        .unwrap_or_default()
        .split(',')
        .filter_map(|uri| {
            let uri = uri.trim();
            let (scheme, address) = uri.split_once(':')?;
            if !scheme.eq_ignore_ascii_case("mailto") {
                return None;
            }
            let address = address.split('!').next()?;
            address.rsplit_once('@').map(|(_, host)| bare(host))
        })
        .collect();
    if hosts.is_empty() {
        let message = format!(
            "The record asks for no reports, so problems stay invisible. Add `rua=mailto:dmarc-reports@{domain}`."
        );
        return ctx.push("dmarc.reports", Status::Warn, message);
    }
    hosts.retain(|h| organisational_domain(h) != organisational_domain(domain));
    hosts.sort();
    hosts.dedup();
    let mut unchecked: Option<LookupError> = None;
    for host in hosts.iter().take(MAX_REPORT_HOSTS) {
        let name = format!("{domain}._report._dmarc.{host}");
        let chain = ctx.follow(&name, RecordType::Txt).await;
        if let Some(e) = chain.error() {
            unchecked = Some(e.clone());
        } else if !texts(chain.records()).iter().any(|t| is_dmarc(&t.value)) {
            let host = show(host);
            let message = format!(
                "Reports are addressed to {host}, which has not agreed to receive them for {domain}, so receivers will not send them. {host} must publish: `{} TXT \"v=DMARC1\"`.",
                show(&name)
            );
            return ctx.push("dmarc.reports", Status::Fail, message);
        }
    }
    match unchecked {
        Some(e) => ctx.unchecked("dmarc.reports", &e),
        None => ctx.push("dmarc.reports", Status::Pass, "Reports can be delivered."),
    }
}
