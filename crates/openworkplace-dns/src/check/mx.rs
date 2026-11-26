//! MX records.

use std::net::IpAddr;

use super::{Ctx, DeliveryMode, End, Fix, FixAction, Status, show};
use crate::config::bare;
use crate::resolver::{LookupError, RecordData, RecordType, Resolver};

struct Mx {
    preference: u16,
    /// Empty for the null MX.
    host: String,
    ttl: u32,
}

fn list<'a>(hosts: impl IntoIterator<Item = &'a str>) -> String {
    // The null MX names no host.
    let name = |host: &str| match host {
        "" => "the null record `MX 0 .`".to_owned(),
        host => show(host),
    };
    let shown: Vec<String> = hosts.into_iter().map(name).collect();
    shown.join(", ")
}

pub(super) async fn check<R: Resolver>(ctx: &mut Ctx<'_, R>) {
    let domain = ctx.domain;
    let records = match ctx.own_records(domain, RecordType::Mx).await {
        Ok(r) => r,
        Err(e) => return ctx.unchecked("mx.present", &e),
    };
    let found: Vec<Mx> = records
        .iter()
        .filter_map(|r| match &r.data {
            RecordData::Mx {
                preference,
                exchange,
            } => Some(Mx {
                preference: *preference,
                host: bare(exchange),
                ttl: r.ttl,
            }),
            _ => None,
        })
        .collect();
    let ours: Vec<(u16, String)> = ctx
        .input
        .provider
        .mx
        .iter()
        .map(|m| (m.preference, bare(&m.host)))
        .collect();
    let wanted: Vec<String> = ours.iter().map(|(p, h)| format!("MX {p} {h}")).collect();
    let wanted = wanted.join(" and ");

    if ctx.input.delivery == DeliveryMode::External {
        let hosts = list(found.iter().map(|m| m.host.as_str()));
        let message = if found.is_empty() {
            "Mail for this domain is delivered elsewhere, but it has no MX records.".to_owned()
        } else if found.iter().all(|m| m.host.is_empty()) {
            "The record `MX 0 .` says this domain accepts no mail, here or elsewhere.".to_owned()
        } else {
            format!("Mail for this domain is delivered elsewhere ({hosts}).")
        };
        ctx.push("mx.present", Status::Info, message.clone());
        ctx.push("mx.ours", Status::Info, message);
        return;
    }
    if found.is_empty() {
        let web = ctx
            .own_records(domain, RecordType::A)
            .await
            .unwrap_or_default();
        let web = web.iter().find_map(|r| match r.data {
            RecordData::A(ip) => Some(ip),
            _ => None,
        });
        let tried = web.map_or(String::new(), |ip| {
            format!(" Until then mail is being tried against your web server at {ip}.")
        });
        let message = format!(
            "{domain} has no MX records, so mail for it has nowhere to go. Add: {wanted}.{tried}"
        );
        let fixes = ctx.add_fixes("@");
        let fixes = fixes
            .into_iter()
            .filter(|f| f.record_type == RecordType::Mx);
        return ctx.explain("mx.present", Status::Fail, None, message, fixes.collect());
    }
    ctx.push("mx.present", Status::Pass, "The domain has MX records.");

    let delete = |ctx: &Ctx<'_, R>, m: &Mx| {
        let value = format!("{} {}.", m.preference, show(&m.host));
        ctx.fix(FixAction::Delete, "@", RecordType::Mx, value)
    };
    if let Some(null) = found.iter().find(|m| m.host.is_empty()) {
        let message = "The record 'MX 0 .' tells the world this domain accepts no mail. Delete it.";
        let fix = delete(ctx, null);
        ctx.explain("mx.null", Status::Fail, None, message, vec![fix]);
    }
    let real: Vec<&Mx> = found.iter().filter(|m| !m.host.is_empty()).collect();
    let preference_of = |host: &str| real.iter().find(|m| m.host == host).map(|m| m.preference);
    let declared: Vec<String> = match &ctx.input.delivery {
        DeliveryMode::Split { other_hosts } => other_hosts.iter().map(|h| bare(h)).collect(),
        _ => Vec::new(),
    };
    let missing: Vec<&(u16, String)> = ours
        .iter()
        .filter(|(_, h)| preference_of(h).is_none())
        .collect();
    let others: Vec<&&Mx> = real
        .iter()
        .filter(|m| !ours.iter().any(|(_, h)| *h == m.host))
        .collect();
    let unknown: Vec<&&Mx> = others
        .iter()
        .filter(|m| !declared.contains(&m.host))
        .copied()
        .collect();
    let mut fixes: Vec<Fix> = unknown.iter().map(|m| delete(ctx, m)).collect();
    for (preference, host) in &missing {
        let value = format!("{preference} {host}.");
        fixes.push(ctx.fix(FixAction::Add, "@", RecordType::Mx, value));
    }
    let our_best = real
        .iter()
        .filter(|m| ours.iter().any(|(_, h)| *h == m.host))
        .map(|m| m.preference)
        .min();

    if real.is_empty() {
        // Only the null MX: there is no other host to name.
        fixes.splice(0..0, found.iter().map(|m| delete(ctx, m)));
        let message = format!(
            "The record `MX 0 .` says {domain} accepts no mail. Replace it with: {wanted}."
        );
        ctx.explain("mx.ours", Status::Fail, Some("none_ours"), message, fixes);
    } else if missing.len() == ours.len() {
        let message = format!(
            "Mail for {domain} goes to {}, not to this service. Replace those MX records with: {wanted}.",
            list(real.iter().map(|m| m.host.as_str()))
        );
        ctx.explain("mx.ours", Status::Fail, Some("none_ours"), message, fixes);
    } else if !unknown.is_empty() {
        let message = format!(
            "Mail is still also sent to {}. Remove those MX records, or mail will be split between two systems.",
            list(unknown.iter().map(|m| m.host.as_str()))
        );
        ctx.explain("mx.ours", Status::Fail, Some("extra"), message, fixes);
    } else if !missing.is_empty() {
        let message = format!(
            "Only some of our mail servers are listed. Also add: {}.",
            list(missing.iter().map(|(_, h)| h.as_str()))
        );
        ctx.explain("mx.ours", Status::Warn, Some("partial"), message, fixes);
    } else if let Some(first) = others
        .iter()
        .find(|m| our_best.is_some_and(|best| m.preference < best))
    {
        let message = format!(
            "Our servers are listed, but {} has a higher priority (a lower number), so nearly all mail goes there.",
            show(&first.host)
        );
        ctx.explain("mx.ours", Status::Warn, Some("outranked"), message, fixes);
    } else {
        ctx.push(
            "mx.ours",
            Status::Pass,
            "Mail is delivered to this service.",
        );
    }

    if missing.is_empty() {
        // (issued, found) preference of each of our hosts.
        let pairs: Vec<(u16, u16)> = ours
            .iter()
            .filter_map(|(p, h)| preference_of(h).map(|f| (*p, f)))
            .collect();
        let reversed = pairs
            .iter()
            .any(|a| pairs.iter().any(|b| a.0 < b.0 && a.1 > b.1));
        if pairs.iter().all(|(issued, found)| issued == found) {
            ctx.push(
                "mx.priority",
                Status::Pass,
                "The MX priorities are correct.",
            );
        } else {
            let have: Vec<String> = pairs.iter().map(|(_, f)| f.to_string()).collect();
            let message = format!(
                "Both servers are listed, with priorities {}. Use: {wanted}.",
                have.join(" and ")
            );
            let status = if reversed { Status::Fail } else { Status::Warn };
            let fixes = ours
                .iter()
                .map(|(p, h)| ctx.fix(FixAction::Replace, "@", RecordType::Mx, format!("{p} {h}.")))
                .collect();
            ctx.explain("mx.priority", status, None, message, fixes);
        }
    }

    let hosts: Vec<String> = real.iter().map(|m| m.host.clone()).collect();
    targets(ctx, &hosts, &ours).await;

    if let Some(ttl) = found
        .iter()
        .map(|m| m.ttl)
        .find(|t| !(300..=86400).contains(t))
    {
        let message = format!(
            "The MX records are cached for {ttl} seconds. Use between 300 and 86400; before moving mail, 300 makes the change take effect quickly."
        );
        ctx.push("mx.ttl", Status::Warn, message);
    } else {
        ctx.push("mx.ttl", Status::Pass, "The MX cache time is reasonable.");
    }
}

/// Every MX target must be a host name with addresses. Reports the first fault.
async fn targets<R: Resolver>(ctx: &mut Ctx<'_, R>, hosts: &[String], ours: &[(u16, String)]) {
    let domain = ctx.domain;
    let suggest = ours.first().map_or("", |(_, h)| h.as_str()).to_string();
    let mut unchecked = None;
    for host in hosts {
        let doubled = ours.iter().any(|(_, h)| *host == format!("{h}.{domain}"))
            || host.ends_with(&format!(".{domain}.{domain}"));
        let shown = show(host);
        let fault = if host.parse::<IpAddr>().is_ok() {
            Some((
                "ip_address",
                format!("The MX record points to the address {shown}; it must name a host."),
            ))
        } else if doubled {
            Some((
                "doubled",
                format!(
                    "The MX record points to {shown}. Your DNS host added your domain to the end. Enter the server name with a final dot: `{suggest}.`"
                ),
            ))
        } else {
            let mut answer = ctx.follow(host, RecordType::A).await;
            if answer.cnames.is_empty() && matches!(answer.end, End::NoData) {
                answer = ctx.follow(host, RecordType::Aaaa).await;
            }
            if !answer.cnames.is_empty() {
                Some((
                    "alias",
                    format!("{shown} is an alias; MX records must point to a real host name."),
                ))
            } else {
                match &answer.end {
                    End::Records(_) => None,
                    End::Error(LookupError::Blocked) => Some((
                        "blocked_name",
                        format!("{shown} is a private or reserved name, not a public mail server."),
                    )),
                    End::Error(e) => {
                        unchecked = Some(e.clone());
                        None
                    }
                    _ => Some((
                        "no_address",
                        format!("{shown} has no address, so mail cannot be delivered to it."),
                    )),
                }
            }
        };
        if let Some((reason, message)) = fault {
            return ctx.explain("mx.target", Status::Fail, Some(reason), message, Vec::new());
        }
    }
    match unchecked {
        Some(e) => ctx.unchecked("mx.target", &e),
        None => ctx.push("mx.target", Status::Pass, "The mail servers resolve."),
    }
}
