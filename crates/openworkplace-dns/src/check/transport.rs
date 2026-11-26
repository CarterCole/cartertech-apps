//! MTA-STS (RFC 8461), TLS reporting (RFC 8460) and JMAP discovery.

use super::{Chain, Ctx, End, FixAction, Status, StsMode, clean, show, tags, texts};
use crate::config::{PublicationMode, bare, valid_sts_id};
use crate::resolver::{FetchError, PolicyResponse, RecordData, RecordType, Resolver};

const POLICY_LIMIT: usize = 64 * 1024;
const MAX_MAX_AGE: u64 = 31_557_600;

/// The single record with this version tag, or why there is none.
enum Single {
    Absent,
    One(String),
    Broken(String),
}

fn single(chain: &Chain, version: &str) -> Single {
    if let Some((_, fault)) = chain.fault() {
        return Single::Broken(format!("it cannot be read because {fault}"));
    }
    let all = texts(chain.records());
    let matching: Vec<&str> = all
        .iter()
        .map(|t| t.value.as_str())
        .filter(|v| tags(v).first() == Some(&("v", version)))
        .collect();
    match matching.as_slice() {
        [one] => Single::One((*one).to_string()),
        [] => {
            let wanted = version.to_ascii_lowercase();
            if all
                .iter()
                .any(|t| clean(&t.value).to_ascii_lowercase().contains(&wanted))
                || !chain.cnames.is_empty()
            {
                Single::Broken(format!("it must hold a record that begins `v={version}`"))
            } else {
                Single::Absent
            }
        }
        many => Single::Broken(format!(
            "it has {} records and only one is allowed",
            many.len()
        )),
    }
}

struct Policy {
    mode: StsMode,
    mx: Vec<String>,
}

fn parse_policy(response: &PolicyResponse) -> Result<Policy, &'static str> {
    if response.status != 200 {
        return Err("the server did not answer 200 OK (redirects are not followed)");
    }
    let media = response.content_type.as_deref().unwrap_or_default();
    let media = media.split(';').next().unwrap_or_default().trim();
    if !media.eq_ignore_ascii_case("text/plain") {
        return Err("it is not served as text/plain");
    }
    if response.body.len() > POLICY_LIMIT {
        return Err("it is larger than 64 KB");
    }
    let body = std::str::from_utf8(&response.body).map_err(|_| "it is not text")?;
    let (mut version, mut mode, mut max_age) = (None, None, None);
    let mut mx = Vec::new();
    for line in body.lines().filter(|l| !l.trim().is_empty()) {
        let (key, value) = line.split_once(':').ok_or("a line is not `key: value`")?;
        let value = value.trim();
        // For a repeated key, the first one counts.
        match key.trim() {
            "version" => version = version.or(Some(value)),
            "mode" => mode = mode.or(Some(value)),
            "max_age" => max_age = max_age.or(Some(value)),
            "mx" => mx.push(bare(value)),
            _ => {}
        }
    }
    if version != Some("STSv1") {
        return Err("`version: STSv1` is missing");
    }
    let mode = match mode {
        Some("testing") => StsMode::Testing,
        Some("enforce") => StsMode::Enforce,
        Some("none") => StsMode::None,
        _ => return Err("`mode` must be testing, enforce or none"),
    };
    if !max_age
        .and_then(|v| v.parse::<u64>().ok())
        .is_some_and(|n| n <= MAX_MAX_AGE)
    {
        return Err("`max_age` is missing or too large");
    }
    if mx.is_empty() && mode != StsMode::None {
        return Err("it lists no `mx`");
    }
    Ok(Policy { mode, mx })
}

/// `*.example.net` matches exactly one more label.
fn matches_pattern(pattern: &str, host: &str) -> bool {
    match pattern.strip_prefix("*.") {
        Some(suffix) => host.split_once('.').is_some_and(|(_, rest)| rest == suffix),
        None => pattern == host,
    }
}

pub(super) async fn mta_sts<R: Resolver>(ctx: &mut Ctx<'_, R>) {
    let domain = ctx.domain;
    let chain = ctx
        .follow(&format!("_mta-sts.{domain}"), RecordType::Txt)
        .await;
    if let Some(e) = chain.error() {
        return ctx.unchecked("sts.record", e);
    }
    let mut setup = ctx.add_fixes("_mta-sts");
    setup.extend(ctx.add_fixes("mta-sts"));
    match single(&chain, "STSv1") {
        Single::Absent => {
            let message = "MTA-STS is not set up. It makes other mail servers insist on encryption when delivering to you. Add the two records shown.";
            return ctx.explain("sts.record", Status::Info, None, message, setup);
        }
        Single::Broken(why) => {
            let message = format!("_mta-sts.{domain} is not usable: {why}.");
            return ctx.explain("sts.record", Status::Fail, None, message, setup);
        }
        Single::One(record) => {
            let id = tags(&record)
                .iter()
                .find(|(n, _)| *n == "id")
                .map(|(_, v)| *v);
            if !id.is_some_and(valid_sts_id) {
                let message =
                    format!("_mta-sts.{domain} needs an `id` of 1 to 32 letters and digits.");
                return ctx.explain("sts.record", Status::Fail, None, message, setup);
            }
            ctx.push("sts.record", Status::Pass, "The MTA-STS record is valid.");
        }
    }

    // The policy host must lead to this service.
    let web = bare(&ctx.input.provider.web_host);
    let target = match ctx.input.provider.mode {
        PublicationMode::Delegated => format!(
            "sts-web.{}.{}",
            ctx.input.claim.key.as_str(),
            bare(&ctx.input.provider.hosted_zone)
        ),
        PublicationMode::Inline => web.clone(),
    };
    let host = ctx
        .follow(&format!("mta-sts.{domain}"), RecordType::A)
        .await;
    if let Some(e) = host.error() {
        return ctx.unchecked("sts.host", e);
    }
    let mut ours = host.cnames.iter().any(|c| *c == target || *c == web)
        && matches!(host.end, End::Records(_) | End::NoData);
    if !ours && ctx.input.provider.mode == PublicationMode::Inline {
        let server = ctx.follow(&web, RecordType::A).await;
        let addresses: Vec<&RecordData> = server.records().iter().map(|r| &r.data).collect();
        ours = !host.records().is_empty()
            && host.records().iter().all(|r| addresses.contains(&&r.data));
    }
    if !ours {
        let message = format!(
            "`_mta-sts` is set, but `mta-sts.{domain}` does not point to this service, so senders cannot fetch your policy. Add a CNAME with host `mta-sts` and target `{target}`."
        );
        let fixes = ctx.add_fixes("mta-sts");
        return ctx.explain("sts.host", Status::Fail, None, message, fixes);
    }
    ctx.push("sts.host", Status::Pass, "The policy host points here.");

    let url = format!("https://mta-sts.{domain}/.well-known/mta-sts.txt");
    let unusable = |why: &str| format!("The policy at {url} could not be used: {why}.");
    let policy = match ctx.resolver.fetch_mta_sts_policy(domain).await {
        Err(FetchError::Unsupported) => {
            let message = "The policy file was not fetched.";
            return ctx.push("sts.fetch", Status::Skipped, message);
        }
        Err(FetchError::Failed(why)) => {
            return ctx.push("sts.fetch", Status::Fail, unusable(&show(&why)));
        }
        Ok(response) => match parse_policy(&response) {
            Ok(policy) => policy,
            Err(why) => return ctx.push("sts.fetch", Status::Fail, unusable(why)),
        },
    };
    ctx.push(
        "sts.fetch",
        Status::Pass,
        "The policy can be fetched and read.",
    );
    if policy.mode == StsMode::None {
        ctx.sts_mode = Some(StsMode::None);
        return ctx.push(
            "sts.mx_match",
            Status::Info,
            "The policy is withdrawn (mode: none).",
        );
    }
    let records = match ctx.own_records(domain, RecordType::Mx).await {
        Ok(r) => r,
        Err(e) => return ctx.unchecked("sts.mx_match", &e),
    };
    let unmatched: Vec<String> = records
        .iter()
        .filter_map(|r| match &r.data {
            RecordData::Mx { exchange, .. } => Some(bare(exchange)),
            _ => None,
        })
        .filter(|host| !policy.mx.iter().any(|p| matches_pattern(p, host)))
        .map(|host| show(&host))
        .collect();
    if unmatched.is_empty() {
        ctx.sts_mode = Some(policy.mode);
        return ctx.push(
            "sts.mx_match",
            Status::Pass,
            "The policy covers every MX record.",
        );
    }
    let (status, mode, effect) = if policy.mode == StsMode::Enforce {
        (Status::Fail, "enforce", "refuse")
    } else {
        (Status::Warn, "testing", "report a problem when they")
    };
    let message = format!(
        "Your MTA-STS policy (mode: {mode}) lists {}, which does not cover {}. Servers that follow the policy will {effect} deliver your mail.",
        show(&policy.mx.join(", ")),
        unmatched.join(", ")
    );
    ctx.push("sts.mx_match", status, message);
}

pub(super) async fn tls_rpt<R: Resolver>(ctx: &mut Ctx<'_, R>) {
    let domain = ctx.domain;
    let chain = ctx
        .follow(&format!("_smtp._tls.{domain}"), RecordType::Txt)
        .await;
    if let Some(e) = chain.error() {
        return ctx.unchecked("tlsrpt.record", e);
    }
    let must = format!(
        "_smtp._tls.{domain} must hold exactly one record that begins `v=TLSRPTv1` and has a `rua=` with a mailto: or https: address."
    );
    let fixes = ctx.add_fixes("_smtp._tls");
    match single(&chain, "TLSRPTv1") {
        Single::Absent => {
            let message = "TLS reporting is not set up. Add the record shown to hear about delivery problems.";
            ctx.explain("tlsrpt.record", Status::Info, None, message, fixes);
        }
        Single::One(record)
            if tags(&record).iter().any(|(name, value)| {
                *name == "rua"
                    && value.split(',').any(|u| {
                        let u = u.trim();
                        u.starts_with("mailto:") || u.starts_with("https:")
                    })
            }) =>
        {
            ctx.push("tlsrpt.record", Status::Pass, "TLS reporting is set up.");
        }
        _ => ctx.explain("tlsrpt.record", Status::Fail, None, must, fixes),
    }
}

pub(super) async fn jmap<R: Resolver>(ctx: &mut Ctx<'_, R>) {
    let Some(jmap) = ctx.input.provider.jmap_host.as_deref().map(bare) else {
        return;
    };
    let name = format!("_jmap._tcp.{}", ctx.domain);
    let records = match ctx.own_records(&name, RecordType::Srv).await {
        Ok(r) => r,
        Err(e) => return ctx.unchecked("srv.jmap", &e),
    };
    let ours = records.iter().any(
        |r| matches!(&r.data, RecordData::Srv { port: 443, target, .. } if bare(target) == jmap),
    );
    if ours {
        return ctx.push("srv.jmap", Status::Pass, "Mail apps can find the server.");
    }
    let message = format!(
        "Mail apps that support JMAP can set themselves up from the address alone if you add: `_jmap._tcp SRV 0 1 443 {jmap}.`"
    );
    let mut fixes = ctx.add_fixes("_jmap._tcp");
    if !records.is_empty() {
        for fix in &mut fixes {
            fix.action = FixAction::Replace;
        }
    }
    ctx.explain("srv.jmap", Status::Warn, None, message, fixes);
}
