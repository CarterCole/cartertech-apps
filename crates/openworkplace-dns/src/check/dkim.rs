//! DKIM records, one set of rows per selector slot.

use data_encoding::BASE64;

use super::{Ctx, End, FixAction, Status, cname_target, show, tags, texts};
use crate::config::{PublicationMode, bare};
use crate::dkim::{DkimAlgorithm, DkimPublicKey, DkimSlot, rsa_modulus_bits};
use crate::resolver::{Answer, RecordType, Resolver};
use crate::zonefile::quoted_strings;

const OPERATOR: &str =
    "Your record is correct. There is a problem on our side and we are working on it.";

/// The key type and `p=` value (spaces removed) of a DKIM key record.
fn key_record(value: &str) -> Option<(String, String)> {
    let tags = tags(value);
    let get = |name| tags.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
    if get("v").is_some_and(|v| v != "DKIM1") {
        return None;
    }
    let p = get("p")?.split_ascii_whitespace().collect();
    Some((get("k").unwrap_or("rsa").to_string(), p))
}

fn is_key(value: &str, public: &DkimPublicKey) -> bool {
    key_record(value).is_some_and(|(k, p)| k == public.algorithm().tag() && p == public.to_base64())
}

pub(super) async fn check<R: Resolver>(ctx: &mut Ctx<'_, R>) {
    match ctx.input.provider.mode {
        PublicationMode::Delegated => {
            let mut verified = 0;
            for slot in DkimSlot::ALL {
                verified += usize::from(delegated(ctx, slot).await);
            }
            if verified == DkimSlot::ALL.len() {
                ctx.push(
                    "dkim.rotation",
                    Status::Pass,
                    "All 4 DKIM records are in place.",
                );
            } else if verified > 0 {
                let message = format!(
                    "{verified} of 4 DKIM records are in place. Your mail is signed, but keys cannot be renewed until all four exist."
                );
                ctx.push("dkim.rotation", Status::Warn, message);
            }
        }
        PublicationMode::Inline => {
            let input = ctx.input;
            for (&slot, key) in &input.claim.dkim {
                inline(ctx, slot, key).await;
            }
        }
    }
}

/// Returns whether the customer's CNAME is in place.
async fn delegated<R: Resolver>(ctx: &mut Ctx<'_, R>, slot: DkimSlot) -> bool {
    let domain = ctx.domain;
    let selector = slot.selector();
    let host = format!("{selector}._domainkey");
    let name = format!("{host}.{domain}");
    let provider = &ctx.input.provider;
    let expected = format!(
        "{selector}.dkim.{}.{}",
        ctx.input.claim.key.as_str(),
        bare(&provider.hosted_zone)
    );
    let id = |row: &str| format!("dkim.{selector}.{row}");
    let add = ctx.add_fixes(&host);

    let records = match ctx.lookup(&name, RecordType::Cname).await {
        Ok(Answer::Records(records)) => records,
        Ok(_) => Vec::new(),
        Err(e) => {
            ctx.unchecked(id("present"), &e);
            return false;
        }
    };
    if let Some(target) = cname_target(&records) {
        ctx.push(
            id("present"),
            Status::Pass,
            format!("DKIM record {selector} is published."),
        );
        if target != expected {
            let doubled = target == format!("{expected}.{domain}");
            let advice = if doubled {
                " Your DNS host added your domain to the end; enter the target with a final dot."
            } else {
                ""
            };
            let message = format!(
                "`{host}` points to `{}`. It should point to `{expected}`.{advice}",
                show(&target)
            );
            let fix = ctx.fix(
                FixAction::Replace,
                &host,
                RecordType::Cname,
                format!("{expected}."),
            );
            let reason = doubled.then_some("doubled");
            ctx.explain(id("target"), Status::Fail, reason, message, vec![fix]);
            return false;
        }
        ctx.push(id("target"), Status::Pass, "It points to the right name.");
        let input = ctx.input;
        let Some(key) = input.claim.dkim.get(&slot) else {
            return true;
        };
        let chain = ctx.follow(&expected, RecordType::Txt).await;
        if let Some(e) = chain.error() {
            ctx.unchecked(id("resolves"), e);
        } else if texts(chain.records()).iter().any(|t| is_key(&t.value, key)) {
            ctx.signing.insert(slot);
            ctx.push(
                id("resolves"),
                Status::Pass,
                "The key can be read from public DNS.",
            );
        } else {
            ctx.explain(
                id("resolves"),
                Status::Fail,
                Some("operator"),
                OPERATOR,
                Vec::new(),
            );
        }
        return true;
    }

    if ctx.exists(&name, &[RecordType::Txt]).await {
        ctx.push(
            id("present"),
            Status::Pass,
            format!("DKIM record {selector} is published."),
        );
        let message = format!(
            "`{host}` holds a TXT record. It needs to be a CNAME so that keys can be renewed for you. Delete the TXT record and add the CNAME with target `{expected}`."
        );
        ctx.explain(id("type"), Status::Fail, None, message, add);
    } else if ctx.exists(&name, &[RecordType::A, RecordType::Aaaa]).await {
        ctx.push(
            id("present"),
            Status::Pass,
            format!("DKIM record {selector} is published."),
        );
        let message = format!(
            "`{host}` is proxied or flattened by your DNS host, so the key cannot be read. In Cloudflare, set the record to 'DNS only' and turn off CNAME flattening for it."
        );
        ctx.explain(id("proxied"), Status::Fail, None, message, add);
    } else {
        let doubled = ctx
            .exists(
                &format!("{name}.{domain}"),
                &[RecordType::Cname, RecordType::Txt],
            )
            .await;
        let advice = if doubled {
            " It was created with your domain added twice; enter only the host shown."
        } else {
            ""
        };
        let message = format!(
            "DKIM record {selector} is missing. Add a CNAME with host `{host}` and target `{expected}`.{advice}"
        );
        let reason = doubled.then_some("doubled");
        ctx.explain(id("present"), Status::Fail, reason, message, add);
    }
    false
}

async fn inline<R: Resolver>(ctx: &mut Ctx<'_, R>, slot: DkimSlot, key: &DkimPublicKey) {
    let domain = ctx.domain;
    let selector = slot.selector();
    let host = format!("{selector}._domainkey");
    let name = format!("{host}.{domain}");
    let id = |row: &str| format!("dkim.{selector}.{row}");
    let value = key.record_value();

    let chain = ctx.follow(&name, RecordType::Txt).await;
    if let Some(e) = chain.error() {
        return ctx.unchecked(id("present"), e);
    }
    let found: Vec<(String, String)> = texts(chain.records())
        .iter()
        .filter_map(|t| key_record(&t.value))
        .collect();
    let Some((kind, published)) = found.first() else {
        let doubled = matches!(chain.end, End::NxDomain)
            && ctx
                .exists(&format!("{name}.{domain}"), &[RecordType::Txt])
                .await;
        let (reason, advice) = if let Some((reason, fault)) = chain.fault().filter(|_| !doubled) {
            (
                Some(reason),
                format!(" The name cannot be read because {fault}."),
            )
        } else if doubled {
            (
                Some("doubled"),
                " It was created with your domain added twice; enter only the host shown.".into(),
            )
        } else {
            (None, String::new())
        };
        let message = format!(
            "DKIM record {selector} is missing. Add a TXT record with host `{host}` and value `{value}`.{advice}"
        );
        let fixes = ctx.add_fixes(&host);
        return ctx.explain(id("present"), Status::Fail, reason, message, fixes);
    };
    let replace = vec![ctx.fix(FixAction::Replace, &host, RecordType::Txt, value.clone())];
    if found.len() > 1 {
        let message = format!(
            "`{host}` holds {} key records. Keep only: `{value}`.",
            found.len()
        );
        return ctx.explain(
            id("present"),
            Status::Fail,
            Some("multiple"),
            message,
            replace,
        );
    }
    ctx.push(
        id("present"),
        Status::Pass,
        format!("DKIM record {selector} is published."),
    );

    let full = key.to_base64();
    if kind == key.algorithm().tag() && *published == full {
        ctx.signing.insert(slot);
        ctx.push(id("key"), Status::Pass, "The published key matches.");
    } else if !published.is_empty() && full.starts_with(published.as_str()) {
        let message = format!(
            "The key at `{host}` is cut off ({} of {} characters). Your DNS host limits one string to 255 characters. Enter it as quoted strings: {}",
            published.len(),
            full.len(),
            quoted_strings(&value)
        );
        ctx.explain(id("key"), Status::Fail, Some("truncated"), message, replace);
        return;
    } else {
        let message = format!(
            "The key at `{host}` is not the key this server signs with. Replace the value with: `{value}`."
        );
        ctx.explain(id("key"), Status::Fail, Some("different"), message, replace);
    }

    let bits = BASE64
        .decode(published.as_bytes())
        .ok()
        .and_then(|der| rsa_modulus_bits(&der));
    if key.algorithm() == DkimAlgorithm::Rsa
        && let Some(bits) = bits
    {
        let status = match bits {
            0..1024 => Status::Fail,
            1024..2048 => Status::Warn,
            _ => Status::Pass,
        };
        let message = if status == Status::Pass {
            format!("This key is {bits} bits.")
        } else {
            format!(
                "This key is {bits} bits. Receivers reject keys under 1024 and 2048 is recommended. Generate a new key and publish it."
            )
        };
        ctx.push(id("strength"), status, message);
    }
}
