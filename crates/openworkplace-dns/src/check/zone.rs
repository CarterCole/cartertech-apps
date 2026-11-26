//! The zone itself, and the ownership proof.

use super::{Ctx, FixAction, Status, clean, cname_target, data_of, show, text_problem, texts};
use crate::records::OWNERSHIP_LABEL;
use crate::resolver::{Answer, RecordType, Resolver};
use crate::token::ProofMatch;

/// Returns false if the domain does not exist, so nothing else is worth checking.
pub(super) async fn zone<R: Resolver>(ctx: &mut Ctx<'_, R>) -> bool {
    let domain = ctx.domain;
    if ctx.input.claim.domain.is_private_suffix() {
        let message = format!("{domain} is a suffix that other people register names under.");
        ctx.push("name.public_suffix", Status::Warn, message);
    }
    match ctx.lookup(domain, RecordType::Ns).await {
        Ok(Answer::NxDomain) => {
            let message = format!(
                "'{domain}' does not exist in DNS. Check the spelling. If you registered it in the last few minutes, wait and try again."
            );
            ctx.push("zone.exists", Status::Fail, message);
            return false;
        }
        Ok(_) => ctx.push(
            "zone.exists",
            Status::Pass,
            format!("{domain} exists in DNS."),
        ),
        Err(e) => ctx.unchecked("zone.exists", &e),
    }
    match ctx.lookup(domain, RecordType::Cname).await {
        Ok(Answer::Records(records)) => {
            if let Some(target) = cname_target(&records) {
                let message = format!(
                    "{domain} is an alias (CNAME) to {}. A name that is an alias cannot also have MX or TXT records, so it cannot receive mail. Replace the CNAME with A and AAAA records or your DNS host's ALIAS feature.",
                    show(&target)
                );
                let fix = ctx.fix(
                    FixAction::Delete,
                    "@",
                    RecordType::Cname,
                    format!("{}.", show(&target)),
                );
                ctx.explain("zone.apex_alias", Status::Fail, None, message, vec![fix]);
            }
        }
        Ok(_) => ctx.push(
            "zone.apex_alias",
            Status::Pass,
            "The domain is not an alias.",
        ),
        Err(e) => ctx.unchecked("zone.apex_alias", &e),
    }
    // A random label that nobody publishes: any answer comes from a wildcard.
    let probe = format!(
        "openworkplace-probe-{}.{domain}",
        ctx.input.claim.key.as_str()
    );
    let mut found = Vec::new();
    for rtype in [RecordType::Txt, RecordType::Cname, RecordType::Mx] {
        if let Ok(Answer::Records(records)) = ctx.lookup(&probe, rtype).await {
            found.push((rtype, data_of(&records)));
        }
    }
    if !found.is_empty() {
        let types: Vec<&str> = found.iter().map(|(t, _)| t.as_str()).collect();
        let message = format!(
            "This zone answers for any name (wildcard {}). The checks allow for it.",
            types.join(", ")
        );
        ctx.push("zone.wildcard", Status::Info, message);
        ctx.wildcard.extend(found);
    }
    true
}

pub(super) async fn ownership<R: Resolver>(ctx: &mut Ctx<'_, R>) {
    let domain = ctx.domain;
    let token = &ctx.input.claim.token;
    let value = token.record_value();
    let label = OWNERSHIP_LABEL;
    let name = format!("{label}.{domain}");
    let add = format!("Add a TXT record with host `{label}` and value `{value}`.");
    let chain = ctx.follow(&name, RecordType::Txt).await;
    if let Some(error) = chain.error() {
        ctx.unchecked("own.present", error);
        return;
    }
    let found = texts(chain.records());
    if let Some((reason, fault)) = chain.fault() {
        let message = format!("The ownership record cannot be read because {fault}. {add}");
        let fixes = ctx.add_fixes(label);
        ctx.explain("own.present", Status::Fail, Some(reason), message, fixes);
    } else if found.is_empty() {
        let message = format!("We could not find the ownership record. {add}");
        let fixes = ctx.add_fixes(label);
        ctx.explain("own.present", Status::Fail, None, message, fixes);
    } else {
        ctx.push(
            "own.present",
            Status::Pass,
            "The ownership record is published.",
        );
        if found
            .iter()
            .any(|t| token.check(&t.value) == ProofMatch::Match)
        {
            ctx.push(
                "own.matches",
                Status::Pass,
                "The record holds this domain's code.",
            );
            return;
        }
        let old = found.iter().any(|t| {
            ctx.input
                .previous_tokens
                .iter()
                .any(|p| p.check(&t.value) == ProofMatch::Match)
        });
        let fix = vec![ctx.fix(FixAction::Replace, label, RecordType::Txt, value.clone())];
        if old {
            let message = format!(
                "The record at {label}.{domain} holds an old code. Replace it with `{value}`."
            );
            ctx.explain("own.matches", Status::Warn, Some("old_token"), message, fix);
        } else {
            // Never repeat what was found: it may be someone else's.
            let message = format!(
                "The record at {label}.{domain} does not contain this domain's code. If you copied it from another account or another domain, replace it with `{value}`."
            );
            ctx.explain(
                "own.matches",
                Status::Fail,
                Some("wrong_value"),
                message,
                fix,
            );
        }
    }

    // Look for the likely mistakes.
    let proves = |v: &str| token.check(v) == ProofMatch::Match;
    let damaged = found
        .iter()
        .find(|t| proves(&clean(&t.value)))
        .and_then(|t| text_problem(&t.value));
    let location = if let Some((reason, message)) = damaged {
        Some((reason, message.to_string()))
    } else if ctx
        .own_records(domain, RecordType::Txt)
        .await
        .is_ok_and(|r| texts(&r).iter().any(|t| proves(&clean(&t.value))))
    {
        Some((
            "apex",
            format!(
                "We found the value on {domain} itself. It belongs on the host `{label}`. Move it."
            ),
        ))
    } else if ctx
        .exists(&format!("{name}.{domain}"), &[RecordType::Txt])
        .await
    {
        Some((
            "doubled",
            format!(
                "The record was created as {name}.{domain}. Your DNS host adds the domain for you; enter only `{label}` as the host."
            ),
        ))
    } else {
        None
    };
    if let Some((reason, message)) = location {
        let fixes = ctx.add_fixes(label);
        ctx.explain("own.location", Status::Fail, Some(reason), message, fixes);
    }
}
