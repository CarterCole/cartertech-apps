//! SPF.

use super::{Ctx, End, FixAction, Status, Text, clean, show, text_problem, texts};
use crate::config::bare;
use crate::resolver::{LookupError, RecordType, Resolver};
use crate::spf::{Kind, Mechanism, Term, is_spf, merge_spf, parse};

const LOOKUP_LIMIT: usize = 10;
/// Stop walking here; the record is already far over the limit.
const WALK_LIMIT: usize = 20;
const SIZE_LIMIT: usize = 450;

pub(super) async fn check<R: Resolver>(ctx: &mut Ctx<'_, R>) {
    let domain = ctx.domain;
    let apex = match ctx.own_records(domain, RecordType::Txt).await {
        Ok(r) => texts(&r),
        Err(e) => return ctx.unchecked("spf.present", &e),
    };
    let ours = ctx.input.provider.spf_mechanism();
    let suggested = format!("v=spf1 {ours} ~all");

    let size: usize = apex.iter().map(|t| t.value.len() + t.strings).sum();
    if size > SIZE_LIMIT {
        let message = format!(
            "The TXT records on {domain} add up to {size} bytes. Above about {SIZE_LIMIT}, some receivers cannot fetch them reliably. Delete old verification records you no longer need."
        );
        ctx.push("spf.size", Status::Warn, message);
    } else {
        ctx.push("spf.size", Status::Pass, "The TXT records are a safe size.");
    }

    let found: Vec<&Text> = apex.iter().filter(|t| is_spf(&clean(&t.value))).collect();
    let Some(&first) = found.first() else {
        let message = format!(
            "No SPF record. Add a TXT record on {domain} (host `@`) with value `{suggested}`."
        );
        let fix = ctx.fix(FixAction::Add, "@", RecordType::Txt, suggested);
        return ctx.explain("spf.present", Status::Fail, None, message, vec![fix]);
    };
    ctx.push("spf.present", Status::Pass, "An SPF record is published.");
    let cleaned: Vec<String> = found.iter().map(|t| clean(&t.value)).collect();
    let cleaned: Vec<&str> = cleaned.iter().map(String::as_str).collect();
    let merged = merge_spf(&cleaned, &ours);
    if found.len() > 1 {
        let message = format!(
            "{} SPF records found. Only one is allowed; with more than one, receivers treat SPF as failed for all your mail. Replace them with this single record: `{}`. Then delete the others.",
            found.len(),
            show(&merged)
        );
        let fix = ctx.fix(FixAction::Merge, "@", RecordType::Txt, merged);
        ctx.explain("spf.single", Status::Fail, None, message, vec![fix]);
        return ctx.push(
            "spf.authorises",
            Status::Skipped,
            "Fix the duplicate SPF records first.",
        );
    }
    ctx.push("spf.single", Status::Pass, "There is one SPF record.");

    let replace = ctx.fix(FixAction::Replace, "@", RecordType::Txt, merged.clone());
    if let Some((reason, advice)) = text_problem(&first.value) {
        let message = format!("{advice} Suggested record: `{}`.", show(&merged));
        return ctx.explain(
            "spf.syntax",
            Status::Fail,
            Some(reason),
            message,
            vec![replace],
        );
    }
    let terms = match parse(&first.value) {
        Ok(terms) => terms,
        Err(error) => {
            let split = if first.strings > 1 {
                " The record is split into several strings, which are joined with no space between them; put the space inside one of the strings."
            } else {
                ""
            };
            let message = format!(
                "The SPF record has an error at `{}`: {}. Receivers treat the whole record as broken.{split} Suggested record: `{}`.",
                show(&error.term),
                error.reason,
                show(&merged)
            );
            return ctx.explain("spf.syntax", Status::Fail, None, message, vec![replace]);
        }
    };
    ctx.push("spf.syntax", Status::Pass, "The SPF record is well formed.");

    let all = terms.iter().position(Term::is_all);
    let include = ctx.input.provider.spf_include.as_deref().map(bare);
    let authorising = terms.iter().position(|t| match &t.kind {
        Kind::Mechanism {
            qualifier: '+',
            mechanism,
            value,
        } => match &include {
            Some(include) => {
                *mechanism == Mechanism::Include
                    && value.as_deref().map(bare).as_ref() == Some(include)
            }
            None => *mechanism == Mechanism::Mx && value.is_none(),
        },
        Kind::Redirect(target) => all.is_none() && include.as_ref() == Some(&bare(target)),
        _ => false,
    });
    let not_authorised = format!(
        "The SPF record does not authorise this service to send for {domain}. Change it to: `{}`.",
        show(&merged)
    );
    match (authorising, all) {
        (Some(ours_at), Some(all_at)) if ours_at > all_at => {
            let message = format!(
                "`{ours}` comes after `all`. Everything after `all` is ignored. Use: `{}`.",
                show(&merged)
            );
            ctx.explain(
                "spf.order",
                Status::Fail,
                None,
                message,
                vec![replace.clone()],
            );
            ctx.explain(
                "spf.authorises",
                Status::Fail,
                None,
                not_authorised,
                vec![replace.clone()],
            );
        }
        (Some(_), _) => {
            ctx.push(
                "spf.order",
                Status::Pass,
                "The SPF terms are in a working order.",
            );
            ctx.push(
                "spf.authorises",
                Status::Pass,
                "SPF authorises this service.",
            );
        }
        (None, _) => {
            ctx.explain(
                "spf.authorises",
                Status::Fail,
                None,
                not_authorised,
                vec![replace.clone()],
            );
        }
    }

    let redirected = terms.iter().any(|t| matches!(t.kind, Kind::Redirect(_)));
    let qualifier = all.and_then(|i| terms.get(i)).map(|t| match t.kind {
        Kind::Mechanism { qualifier, .. } => qualifier,
        _ => '+',
    });
    let (status, message) = match qualifier {
        Some('+') => (
            Status::Fail,
            "The record ends in `+all`, which lets every server on the internet send as you. Change it to `~all`.",
        ),
        Some('~') => (Status::Pass, "Other servers are marked as not authorised."),
        Some('-') => (
            Status::Info,
            "`-all` can make some receivers reject forwarded mail before they look at DKIM. `~all` is the safer choice once DMARC is on.",
        ),
        None if redirected => (
            Status::Pass,
            "The redirect target decides about other servers.",
        ),
        _ => (
            Status::Warn,
            "The record does not say what to do about other servers. End it with `~all`.",
        ),
    };
    let fixes = if matches!(status, Status::Fail | Status::Warn) {
        let mut safe: Vec<&str> = terms
            .iter()
            .filter(|t| !t.is_all())
            .map(|t| t.raw.as_str())
            .collect();
        safe.push("~all");
        let value = format!("v=spf1 {}", safe.join(" "));
        vec![ctx.fix(FixAction::Replace, "@", RecordType::Txt, value)]
    } else {
        Vec::new()
    };
    ctx.explain("spf.all", status, None, message, fixes);

    if terms.iter().any(|t| {
        matches!(
            t.kind,
            Kind::Mechanism {
                mechanism: Mechanism::Ptr,
                ..
            }
        )
    }) {
        let message = "`ptr` is slow and discouraged by the SPF standard. Remove it.";
        ctx.push("spf.ptr", Status::Warn, message);
    }
    if redirected && all.is_some() {
        let message = "The record has both `redirect=` and `all`; the redirect is ignored.";
        ctx.push("spf.redirect", Status::Warn, message);
    }
    cost(ctx, terms).await;
}

struct Step {
    term: Term,
    /// The domain whose record holds the term.
    at: String,
    /// Index of the top-level term this one is reached through.
    top: usize,
    /// Domains included on the way here.
    path: Vec<String>,
}

fn steps(terms: Vec<Term>, at: &str, top: Option<usize>, path: &[String]) -> Vec<Step> {
    let has_all = terms.iter().any(Term::is_all);
    terms
        .into_iter()
        .enumerate()
        // `redirect` is ignored beside `all`.
        .filter(|(_, t)| t.costs_lookup() && !(has_all && matches!(t.kind, Kind::Redirect(_))))
        .map(|(i, term)| Step {
            term,
            at: at.to_string(),
            top: top.unwrap_or(i),
            path: path.to_vec(),
        })
        .rev()
        .collect()
}

/// Counts the DNS lookups evaluating the record causes, and the lookups that find
/// nothing (RFC 7208 section 4.6.4). Macros cannot be expanded and are only counted.
async fn cost<R: Resolver>(ctx: &mut Ctx<'_, R>, terms: Vec<Term>) {
    let domain = ctx.domain.to_string();
    let mut total = 0;
    let mut table: Vec<(usize, String, usize)> = Vec::new();
    let mut void: Vec<String> = Vec::new();
    let mut broken: Option<(String, &'static str)> = None;
    let mut unchecked: Option<LookupError> = None;
    let mut stack = steps(terms, &domain, None, &[]);

    while let Some(step) = stack.pop() {
        total += 1;
        match table.iter_mut().find(|row| row.0 == step.top) {
            Some(row) => row.2 += 1,
            None => table.push((step.top, show(&step.term.raw), 1)),
        }
        if total > WALK_LIMIT {
            break;
        }
        let (mechanism, value) = match &step.term.kind {
            Kind::Mechanism {
                mechanism, value, ..
            } => (*mechanism, value.clone()),
            Kind::Redirect(target) => (Mechanism::Include, Some(target.clone())),
            Kind::Modifier(_) => continue,
        };
        let target = bare(value.as_deref().unwrap_or(&step.at));
        if target.contains('%') || mechanism == Mechanism::Ptr {
            continue;
        }
        if mechanism == Mechanism::Include {
            if target == domain || step.path.contains(&target) || step.path.len() >= LOOKUP_LIMIT {
                broken.get_or_insert((target, "includes itself"));
                continue;
            }
            let chain = ctx.follow(&target, RecordType::Txt).await;
            if let Some(e) = chain.error() {
                unchecked = Some(e.clone());
                continue;
            }
            let records = texts(chain.records());
            if records.is_empty() {
                void.push(show(&target));
            }
            let mut spf = records.iter().filter(|t| is_spf(&t.value));
            match (spf.next(), spf.next()) {
                (Some(one), None) => match parse(&one.value) {
                    Ok(inner) => {
                        let mut path = step.path.clone();
                        path.push(target.clone());
                        stack.extend(steps(inner, &target, Some(step.top), &path));
                    }
                    Err(_) => {
                        broken.get_or_insert((target, "has an SPF record with an error"));
                    }
                },
                (Some(_), Some(_)) => {
                    broken.get_or_insert((target, "has more than one SPF record"));
                }
                _ => {
                    broken.get_or_insert((target, "has no SPF record"));
                }
            }
        } else {
            let rtype = if mechanism == Mechanism::Mx {
                RecordType::Mx
            } else {
                RecordType::A
            };
            let mut chain = ctx.follow(&target, rtype).await;
            if mechanism == Mechanism::A && matches!(chain.end, End::NoData) {
                chain = ctx.follow(&target, RecordType::Aaaa).await;
            }
            match chain.error() {
                Some(e) => unchecked = Some(e.clone()),
                None if chain.records().is_empty() => void.push(show(&target)),
                None => {}
            }
        }
    }

    let costs: Vec<String> = table.iter().map(|(_, t, n)| format!("{t}: {n}")).collect();
    let costs = costs.join(", ");
    let more = if total > WALK_LIMIT { "more than " } else { "" };
    let shown = total.min(WALK_LIMIT);
    if total > LOOKUP_LIMIT {
        let message = format!(
            "This SPF record needs {more}{shown} DNS lookups. The limit is {LOOKUP_LIMIT}; above it receivers treat SPF as failed. Cost of each entry: {costs}. Remove senders you no longer use."
        );
        ctx.push("spf.lookups", Status::Fail, message);
    } else if let Some(e) = &unchecked {
        ctx.unchecked("spf.lookups", e);
    } else if total > 8 {
        let message = format!(
            "This SPF record needs {total} of the {LOOKUP_LIMIT} DNS lookups allowed. Cost of each entry: {costs}."
        );
        ctx.push("spf.lookups", Status::Warn, message);
    } else {
        let message = format!("The SPF record needs {total} of {LOOKUP_LIMIT} DNS lookups.");
        ctx.push("spf.lookups", Status::Pass, message);
    }
    if void.len() > 2 {
        let message = format!(
            "{} entries in the SPF record point at names that no longer exist ({}). More than two makes SPF fail. Remove them.",
            void.len(),
            void.join(", ")
        );
        ctx.push("spf.void", Status::Fail, message);
    } else {
        ctx.push(
            "spf.void",
            Status::Pass,
            "The SPF record has few empty lookups.",
        );
    }
    if let Some((target, what)) = broken {
        let ours = ctx.input.provider.spf_include.as_deref().map(bare);
        let (reason, message) = if ours.as_ref() == Some(&target) {
            (
                "operator",
                "Your record is correct. There is a problem on our side and we are working on it."
                    .to_string(),
            )
        } else {
            (
                "customer",
                format!(
                    "The SPF record includes {}, which {what}. Receivers treat your SPF as failed. Remove that entry.",
                    show(&target)
                ),
            )
        };
        ctx.explain(
            "spf.include",
            Status::Fail,
            Some(reason),
            message,
            Vec::new(),
        );
    }
}
