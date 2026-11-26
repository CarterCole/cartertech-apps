//! The setup check against a fake resolver.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::*;
use openworkplace_dns::*;

const MODE: PublicationMode = PublicationMode::Delegated;
const CHALLENGE: &str = "_openworkplace-challenge.example.com";

async fn run(change: impl FnOnce(&mut Fake, &CheckInput)) -> CheckReport {
    run_mode(MODE, change).await
}

async fn run_mode(
    mode: PublicationMode,
    change: impl FnOnce(&mut Fake, &CheckInput),
) -> CheckReport {
    let input = input(mode);
    let mut dns = good(&input);
    change(&mut dns, &input);
    check_domain(&dns, &input).await
}

#[track_caller]
fn expect<'a>(report: &'a CheckReport, id: &str, status: Status) -> &'a CheckResult {
    let result = report
        .get(id)
        .unwrap_or_else(|| panic!("no result {id}: {:#?}", report.results));
    assert_eq!(result.status, status, "{id}: {result:?}");
    result
}

#[track_caller]
fn reason(report: &CheckReport, id: &str, status: Status, reason: &str) {
    assert_eq!(expect(report, id, status).reason, Some(reason), "{id}");
}

fn apex_spf(dns: &mut Fake, values: &[&str]) {
    dns.zone
        .get_mut(DOMAIN)
        .unwrap()
        .retain(|r| !matches!(r.data, RecordData::Txt(_)));
    for v in values {
        dns.txt(DOMAIN, v);
    }
}

fn apex_mx(dns: &mut Fake, values: &[(u16, &str)]) {
    dns.zone
        .get_mut(DOMAIN)
        .unwrap()
        .retain(|r| !matches!(r.data, RecordData::Mx { .. }));
    for (p, h) in values {
        dns.mx(DOMAIN, *p, h);
    }
}

#[tokio::test]
async fn a_correct_domain_is_ready_in_both_modes() {
    for mode in [PublicationMode::Delegated, PublicationMode::Inline] {
        let report = run_mode(mode, |_, _| {}).await;
        let bad: Vec<_> = report
            .results
            .iter()
            .filter(|r| matches!(r.status, Status::Warn | Status::Fail | Status::Error))
            .collect();
        assert!(bad.is_empty(), "{mode:?}: {bad:#?}");
        assert_eq!(report.health, Health::Ready);
        assert!(
            report.capabilities.receive && report.capabilities.send && report.capabilities.tls_rpt
        );
        assert_eq!(report.capabilities.mta_sts, Some(StsMode::Testing));
        for id in [
            "own.present",
            "own.matches",
            "mx.ours",
            "mx.target",
            "spf.authorises",
            "dmarc.present",
            "sts.fetch",
            "sts.mx_match",
            "tlsrpt.record",
            "srv.jmap",
        ] {
            expect(&report, id, Status::Pass);
        }
    }
}

#[tokio::test]
async fn every_problem_has_a_message_and_serialises() {
    let input = input(MODE);
    let report = check_domain(&Fake::default(), &input).await;
    expect(&report, "zone.exists", Status::Fail);
    assert_eq!(report.health, Health::Setup);
    let report = run(|dns, _| {
        dns.remove(CHALLENGE);
        apex_mx(dns, &[]);
        apex_spf(dns, &[]);
    })
    .await;
    for r in &report.results {
        assert!(!r.message.is_empty(), "{}", r.id);
    }
    assert!(
        serde_json::to_string(&report)
            .unwrap()
            .contains("\"id\":\"own.present\"")
    );
}

#[tokio::test]
async fn ownership() {
    let r = run(|dns, _| {
        dns.remove(CHALLENGE);
    })
    .await;
    let found = expect(&r, "own.present", Status::Fail);
    assert_eq!(found.fixes[0].host, "_openworkplace-challenge");
    assert!(found.message.contains("expiry=never"));
    assert_eq!(r.health, Health::Setup);
    assert!(!r.capabilities.receive && !r.capabilities.send);

    let other = OwnershipToken::from_bytes([3; 32]);
    let r = run(|dns, _| {
        dns.remove(CHALLENGE).txt(CHALLENGE, &other.record_value());
    })
    .await;
    expect(&r, "own.matches", Status::Fail);
    assert!(
        !r.get("own.matches")
            .unwrap()
            .message
            .contains(other.as_str()),
        "never repeat someone else's value"
    );

    let mut i = input(MODE);
    i.previous_tokens = vec![other.clone()];
    let mut dns = good(&i);
    dns.remove(CHALLENGE).txt(CHALLENGE, &other.record_value());
    expect(&check_domain(&dns, &i).await, "own.matches", Status::Warn);

    // Several records are fine as long as one matches.
    let r = run(|dns, _| {
        dns.txt(CHALLENGE, &other.record_value());
    })
    .await;
    expect(&r, "own.matches", Status::Pass);

    let r = run(|dns, i| {
        dns.remove(CHALLENGE)
            .txt(DOMAIN, &i.claim.token.record_value());
    })
    .await;
    reason(&r, "own.location", Status::Fail, "apex");
    let r = run(|dns, i| {
        dns.remove(CHALLENGE).txt(
            &format!("{CHALLENGE}.{DOMAIN}"),
            &i.claim.token.record_value(),
        );
    })
    .await;
    reason(&r, "own.location", Status::Fail, "doubled");
    let r = run(|dns, i| {
        dns.remove(CHALLENGE)
            .txt(CHALLENGE, &format!("\"{}\"", i.claim.token.record_value()));
    })
    .await;
    reason(&r, "own.location", Status::Fail, "quoted");

    let mut i = input(MODE);
    i.previously_verified = true;
    let mut dns = good(&i);
    dns.remove(CHALLENGE);
    assert_eq!(check_domain(&dns, &i).await.health, Health::AtRisk);
}

#[tokio::test]
async fn lookup_errors_are_never_failures() {
    let r = run(|dns, _| {
        dns.failing.insert(CHALLENGE.into());
        dns.failing.insert(DOMAIN.into());
    })
    .await;
    expect(&r, "own.present", Status::Error);
    expect(&r, "mx.present", Status::Error);
    expect(&r, "spf.present", Status::Error);
    assert!(
        r.results.iter().all(|x| x.status != Status::Fail),
        "{:#?}",
        r.results
    );
    assert_eq!(r.health, Health::Unknown);
}

#[tokio::test]
async fn cname_chains() {
    // A CNAME to a CNAME to the proof is followed.
    let r = run(|dns, i| {
        dns.remove(CHALLENGE)
            .cname(CHALLENGE, "a.other-host.net")
            .cname("a.other-host.net", "b.other-host.net")
            .txt("b.other-host.net", &i.claim.token.record_value());
    })
    .await;
    expect(&r, "own.matches", Status::Pass);

    let r = run(|dns, _| {
        dns.remove(CHALLENGE)
            .cname(CHALLENGE, "a.other-host.net")
            .cname("a.other-host.net", CHALLENGE);
    })
    .await;
    reason(&r, "own.present", Status::Fail, "cname_loop");

    let r = run(|dns, _| {
        dns.remove(CHALLENGE).cname(CHALLENGE, "h0.other-host.net");
        for n in 0..12 {
            dns.cname(
                &format!("h{n}.other-host.net"),
                &format!("h{}.other-host.net", n + 1),
            );
        }
    })
    .await;
    reason(&r, "own.present", Status::Fail, "cname_too_long");

    let r = run(|dns, _| {
        dns.remove(CHALLENGE)
            .cname(CHALLENGE, "gone.other-host.net");
    })
    .await;
    reason(&r, "own.present", Status::Fail, "cname_dangling");
}

#[tokio::test]
async fn names_taken_from_dns_are_never_looked_up_if_internal() {
    let input = input(MODE);
    let mut dns = good(&input);
    dns.remove(CHALLENGE)
        .cname(CHALLENGE, "metadata.google.internal");
    apex_mx(&mut dns, &[(10, "localhost"), (20, "db.corp.local")]);
    apex_spf(
        &mut dns,
        &["v=spf1 include:_spf.op-mail.net include:evil.localhost a:printer.local ~all"],
    );
    let report = check_domain(&dns, &input).await;
    reason(&report, "own.present", Status::Fail, "blocked_name");
    expect(&report, "mx.target", Status::Fail);
    let asked = dns.asked.lock().unwrap();
    for (name, _) in asked.iter() {
        assert!(
            !name.ends_with("internal")
                && !name.ends_with("localhost")
                && !name.ends_with(".local"),
            "{name}"
        );
    }
}

#[tokio::test]
async fn lookups_are_bounded() {
    let input = input(MODE);
    let mut dns = good(&input);
    let many: String = (0..40)
        .map(|n| format!("include:s{n}.other-host.net "))
        .collect();
    apex_spf(&mut dns, &[&format!("v=spf1 {many}~all")]);
    for n in 0..40 {
        dns.txt(
            &format!("s{n}.other-host.net"),
            &format!(
                "v=spf1 include:s{}.other-host.net include:t{n}.other-host.net ~all",
                n + 1
            ),
        );
    }
    let report = check_domain(&dns, &input).await;
    expect(&report, "spf.lookups", Status::Fail);
    assert!(dns.asked.lock().unwrap().len() <= MAX_LOOKUPS);
}

#[tokio::test]
async fn wildcards_do_not_count_as_records() {
    let r = run(|dns, i| {
        dns.remove(CHALLENGE).remove("_dmarc.example.com");
        dns.txt("*.example.com", &i.claim.token.record_value());
        dns.txt("*.example.com", "v=DMARC1; p=none");
    })
    .await;
    expect(&r, "zone.wildcard", Status::Info);
    expect(&r, "own.present", Status::Fail);
    expect(&r, "dmarc.present", Status::Fail);
}

#[tokio::test]
async fn apex_alias() {
    let r = run(|dns, _| {
        dns.remove(DOMAIN).cname(DOMAIN, "site.other-host.net");
    })
    .await;
    expect(&r, "zone.apex_alias", Status::Fail);
}

#[tokio::test]
async fn mx() {
    let r = run(|dns, _| {
        apex_mx(dns, &[]);
        dns.a(DOMAIN, "93.184.215.99");
    })
    .await;
    let result = expect(&r, "mx.present", Status::Fail);
    assert!(result.message.contains("93.184.215.99"));
    assert_eq!(result.fixes.len(), 2);
    assert!(!r.capabilities.receive);
    assert_eq!(r.health, Health::NeedsAttention);

    let r = run(|dns, _| {
        apex_mx(dns, &[(1, "aspmx.l.google.com")]);
        dns.a("aspmx.l.google.com", "8.8.8.8");
    })
    .await;
    reason(&r, "mx.ours", Status::Fail, "none_ours");
    assert!(
        r.get("mx.ours")
            .unwrap()
            .fixes
            .iter()
            .any(|f| f.action == FixAction::Delete)
    );

    let r = run(|dns, _| {
        dns.mx(DOMAIN, 50, "old.other-host.net")
            .a("old.other-host.net", "8.8.8.8");
    })
    .await;
    reason(&r, "mx.ours", Status::Fail, "extra");

    let r = run(|dns, _| apex_mx(dns, &[(10, "MX1.op-mail.net.")])).await;
    reason(&r, "mx.ours", Status::Warn, "partial");

    let r = run(|dns, _| apex_mx(dns, &[(5, "mx1.op-mail.net"), (6, "mx2.op-mail.net")])).await;
    expect(&r, "mx.priority", Status::Warn);
    assert_eq!(r.health, Health::ReadyWithAdvice);
    let r = run(|dns, _| apex_mx(dns, &[(20, "mx1.op-mail.net"), (10, "mx2.op-mail.net")])).await;
    expect(&r, "mx.priority", Status::Fail);

    let r = run(|dns, _| apex_mx(dns, &[(0, ".")])).await;
    expect(&r, "mx.null", Status::Fail);

    let r = run(|dns, _| apex_mx(dns, &[(10, "mx1.op-mail.net.example.com")])).await;
    reason(&r, "mx.target", Status::Fail, "doubled");
    let r = run(|dns, _| apex_mx(dns, &[(10, "192.0.2.5")])).await;
    reason(&r, "mx.target", Status::Fail, "ip_address");
    let r = run(|dns, _| {
        dns.remove("mx1.op-mail.net")
            .cname("mx1.op-mail.net", "web.op-mail.net");
    })
    .await;
    reason(&r, "mx.target", Status::Fail, "alias");
    let r = run(|dns, _| {
        dns.remove("mx1.op-mail.net");
    })
    .await;
    reason(&r, "mx.target", Status::Fail, "no_address");

    let r = run(|dns, _| {
        for x in dns.zone.get_mut(DOMAIN).unwrap() {
            x.ttl = 60;
        }
    })
    .await;
    expect(&r, "mx.ttl", Status::Warn);
}

#[tokio::test]
async fn a_null_mx_is_named_and_never_shown_as_an_empty_host() {
    let r = run(|dns, _| apex_mx(dns, &[(0, ".")])).await;
    let ours = r.get("mx.ours").unwrap();
    reason(&r, "mx.ours", Status::Fail, "none_ours");
    assert!(
        ours.message.contains("MX 0 .") && !ours.message.contains("goes to ,"),
        "{}",
        ours.message
    );
    // The fixes replace the null record, not only add ours beside it.
    assert!(ours.fixes.iter().any(|f| f.action == FixAction::Delete));
    assert!(ours.fixes.iter().any(|f| f.action == FixAction::Add));

    let mut i = input(MODE);
    i.delivery = DeliveryMode::External;
    let mut dns = good(&i);
    apex_mx(&mut dns, &[(0, ".")]);
    let r = check_domain(&dns, &i).await;
    for id in ["mx.present", "mx.ours"] {
        let result = expect(&r, id, Status::Info);
        assert!(
            result.message.contains("MX 0 .") && !result.message.contains("()"),
            "{}",
            result.message
        );
    }
}

#[tokio::test]
async fn mx_delivery_modes() {
    let mut i = input(MODE);
    i.delivery = DeliveryMode::Split {
        other_hosts: vec!["old.other-host.net".into()],
    };
    let mut dns = good(&i);
    dns.mx(DOMAIN, 50, "old.other-host.net")
        .a("old.other-host.net", "8.8.8.8");
    expect(&check_domain(&dns, &i).await, "mx.ours", Status::Pass);
    apex_mx(
        &mut dns,
        &[
            (10, "mx1.op-mail.net"),
            (20, "mx2.op-mail.net"),
            (1, "old.other-host.net"),
        ],
    );
    reason(
        &check_domain(&dns, &i).await,
        "mx.ours",
        Status::Warn,
        "outranked",
    );

    i.delivery = DeliveryMode::External;
    apex_mx(&mut dns, &[(1, "old.other-host.net")]);
    let r = check_domain(&dns, &i).await;
    expect(&r, "mx.ours", Status::Info);
    assert!(!r.capabilities.receive);
    assert_ne!(r.health, Health::NeedsAttention);
}

#[tokio::test]
async fn spf_records() {
    let r = run(|dns, _| apex_spf(dns, &["some-verification=1"])).await;
    let result = expect(&r, "spf.present", Status::Fail);
    assert_eq!(
        result.fixes[0].value,
        "v=spf1 include:_spf.op-mail.net ~all"
    );
    assert!(!r.capabilities.send);

    let r = run(|dns, _| {
        apex_spf(
            dns,
            &["v=spf1 include:_spf.op-mail.net ~all", "v=spf1 mx -all"],
        )
    })
    .await;
    let result = expect(&r, "spf.single", Status::Fail);
    assert_eq!(result.fixes[0].action, FixAction::Merge);
    assert_eq!(
        result.fixes[0].value,
        "v=spf1 include:_spf.op-mail.net mx ~all"
    );
    assert!(!r.capabilities.send);

    let r =
        run(|dns, _| apex_spf(dns, &["v=spf1 include:_spf.op-mail.net ip4:999.1.1.1 ~all"])).await;
    let result = expect(&r, "spf.syntax", Status::Fail);
    assert!(result.message.contains("ip4:999.1.1.1"));
    assert!(!r.capabilities.send);

    for bad in [
        "v=spf1 foo ~all",
        "v=spf1 include: ~all",
        "v=spf1 redirect=a.example.com redirect=b.example.com",
        "v=spf1 a/33 ~all",
    ] {
        let r = run(|dns, _| apex_spf(dns, &[bad])).await;
        expect(&r, "spf.syntax", Status::Fail);
    }

    let r = run(|dns, _| apex_spf(dns, &["\"v=spf1 include:_spf.op-mail.net ~all\""])).await;
    reason(&r, "spf.syntax", Status::Fail, "quoted");
    let r = run(|dns, _| apex_spf(dns, &["v=spf1 include:_spf.op-mail.net\u{200b} ~all"])).await;
    reason(&r, "spf.syntax", Status::Fail, "invisible_characters");

    let r = run(|dns, _| apex_spf(dns, &["v=spf1 mx ~all"])).await;
    expect(&r, "spf.authorises", Status::Fail);
    let r = run(|dns, _| apex_spf(dns, &["v=spf1 -include:_spf.op-mail.net ~all"])).await;
    expect(&r, "spf.authorises", Status::Fail);
    let r = run(|dns, _| apex_spf(dns, &["v=spf1 redirect=_spf.op-mail.net"])).await;
    expect(&r, "spf.authorises", Status::Pass);
    let r = run(|dns, _| apex_spf(dns, &["v=spf1 ~all include:_spf.op-mail.net"])).await;
    expect(&r, "spf.order", Status::Fail);

    for (record, status) in [
        ("+all", Status::Fail),
        ("all", Status::Fail),
        ("?all", Status::Warn),
        ("", Status::Warn),
        ("-all", Status::Info),
    ] {
        let r =
            run(|dns, _| apex_spf(dns, &[&format!("v=spf1 include:_spf.op-mail.net {record}")]))
                .await;
        expect(&r, "spf.all", status);
    }
    let r = run(|dns, _| apex_spf(dns, &["v=spf1 include:_spf.op-mail.net ptr ~all"])).await;
    expect(&r, "spf.ptr", Status::Warn);
    let r = run(|dns, _| {
        apex_spf(
            dns,
            &["v=spf1 include:_spf.op-mail.net redirect=_spf.op-mail.net ~all"],
        )
    })
    .await;
    expect(&r, "spf.redirect", Status::Warn);
    let r = run(|dns, _| {
        dns.txt(DOMAIN, &"x".repeat(450));
    })
    .await;
    expect(&r, "spf.size", Status::Warn);
}

#[tokio::test]
async fn spf_multiple_strings_are_joined_without_spaces() {
    let r = run(|dns, _| {
        apex_spf(dns, &[]);
        dns.txt_strings(DOMAIN, &["v=spf1 include:_spf.op-", "mail.net ~all"]);
    })
    .await;
    expect(&r, "spf.authorises", Status::Pass);

    let r = run(|dns, _| {
        apex_spf(dns, &[]);
        dns.txt_strings(
            DOMAIN,
            &["v=spf1 ip4:8.8.8.8", "include:_spf.op-mail.net ~all"],
        );
    })
    .await;
    let result = expect(&r, "spf.syntax", Status::Fail);
    assert!(result.message.contains("joined"), "{}", result.message);
}

#[tokio::test]
async fn spf_lookup_limits() {
    for (extra, status) in [
        (7, Status::Pass),
        (8, Status::Warn),
        (9, Status::Warn),
        (10, Status::Fail),
    ] {
        let r = run(|dns, _| {
            let mut record = "v=spf1 include:_spf.op-mail.net".to_string();
            for n in 0..extra {
                record.push_str(&format!(" include:s{n}.other-host.net"));
                dns.txt(&format!("s{n}.other-host.net"), "v=spf1 ip4:8.8.8.8 -all");
            }
            apex_spf(dns, &[&format!("{record} ~all")]);
        })
        .await;
        expect(&r, "spf.lookups", status);
        assert_eq!(r.capabilities.send, status != Status::Fail);
    }
    // Nested includes count.
    let r = run(|dns, _| {
        apex_spf(
            dns,
            &["v=spf1 include:_spf.op-mail.net include:big.other-host.net ~all"],
        );
        dns.txt("big.other-host.net", "v=spf1 a mx a mx a mx a mx a mx ~all");
        dns.a("big.other-host.net", "8.8.8.8")
            .mx("big.other-host.net", 1, "big.other-host.net");
    })
    .await;
    assert!(
        expect(&r, "spf.lookups", Status::Fail)
            .message
            .contains("12")
    );

    let r = run(|dns, _| apex_spf(dns, &["v=spf1 include:_spf.op-mail.net a:g1.other-host.net a:g2.other-host.net mx:g3.other-host.net ~all"])).await;
    expect(&r, "spf.void", Status::Fail);
    let r = run(|dns, _| {
        apex_spf(
            dns,
            &["v=spf1 include:_spf.op-mail.net include:nospf.other-host.net ~all"],
        )
    })
    .await;
    expect(&r, "spf.include", Status::Fail);
}

#[tokio::test]
async fn dkim_delegated() {
    let name = "openworkplace-r1._domainkey.example.com";
    let r = run(|dns, _| {
        dns.remove(name);
    })
    .await;
    let result = expect(&r, "dkim.openworkplace-r1.present", Status::Fail);
    assert_eq!(result.fixes[0].record_type, RecordType::Cname);
    expect(&r, "dkim.rotation", Status::Warn);
    assert!(!r.capabilities.send, "no verified RSA slot");
    // An idle slot missing does not stop sending.
    let r = run(|dns, _| {
        dns.remove("openworkplace-r2._domainkey.example.com");
    })
    .await;
    assert!(r.capabilities.send);

    let r = run(|dns, _| {
        dns.remove(name).cname(name, "sel.other-host.net");
    })
    .await;
    expect(&r, "dkim.openworkplace-r1.target", Status::Fail);
    let r = run(|dns, i| {
        let t = format!(
            "openworkplace-r1.dkim.{}.op-dns.net.example.com",
            i.claim.key.as_str()
        );
        dns.remove(name).cname(name, &t);
    })
    .await;
    reason(&r, "dkim.openworkplace-r1.target", Status::Fail, "doubled");
    let r = run(|dns, _| {
        dns.remove(name).txt(name, "v=DKIM1; p=AAAA");
    })
    .await;
    expect(&r, "dkim.openworkplace-r1.type", Status::Fail);
    let r = run(|dns, _| {
        dns.remove(name).a(name, "104.16.0.1");
    })
    .await;
    expect(&r, "dkim.openworkplace-r1.proxied", Status::Fail);
    let r = run(|dns, _| {
        dns.remove(name).txt(&format!("{name}.{DOMAIN}"), "x");
    })
    .await;
    reason(&r, "dkim.openworkplace-r1.present", Status::Fail, "doubled");
    // The operator's side is broken.
    let r = run(|dns, i| {
        dns.remove(&format!(
            "openworkplace-r1.dkim.{}.op-dns.net",
            i.claim.key.as_str()
        ));
    })
    .await;
    let result = expect(&r, "dkim.openworkplace-r1.resolves", Status::Fail);
    assert!(result.message.contains("our side") && result.fixes.is_empty());
}

#[tokio::test]
async fn dkim_inline() {
    let name = "openworkplace-r1._domainkey.example.com";
    let record = |spki: Vec<u8>| {
        format!(
            "v=DKIM1; k=rsa; p={}",
            DkimPublicKey::rsa(spki).unwrap().to_base64()
        )
    };
    let r = run_mode(PublicationMode::Inline, |dns, _| {
        dns.remove(name).txt(name, &record(fake_rsa_spki(2048, 8)));
    })
    .await;
    reason(&r, "dkim.openworkplace-r1.key", Status::Fail, "different");
    assert!(!r.capabilities.send);

    let r = run_mode(PublicationMode::Inline, |dns, _| {
        let full = record(fake_rsa_spki(2048, 7));
        dns.remove(name).txt(name, &full[..255]);
    })
    .await;
    let result = expect(&r, "dkim.openworkplace-r1.key", Status::Fail);
    assert_eq!(result.reason, Some("truncated"));
    assert!(result.message.contains("255") && result.message.contains("\" \""));

    // A key split over strings, with stray spaces, is the same key.
    let r = run_mode(PublicationMode::Inline, |dns, _| {
        let full = record(fake_rsa_spki(2048, 7));
        dns.remove(name)
            .txt_strings(name, &[&full[..100], " ", &full[100..]]);
    })
    .await;
    expect(&r, "dkim.openworkplace-r1.key", Status::Pass);

    let r = run_mode(PublicationMode::Inline, |dns, _| {
        dns.txt(name, "v=DKIM1; p=AAAA");
    })
    .await;
    reason(
        &r,
        "dkim.openworkplace-r1.present",
        Status::Fail,
        "multiple",
    );

    for (bits, status) in [
        (512, Status::Fail),
        (1024, Status::Warn),
        (2048, Status::Pass),
    ] {
        let mut i = input(PublicationMode::Inline);
        i.claim.dkim.insert(
            DkimSlot::R1,
            DkimPublicKey::rsa(fake_rsa_spki(bits, 7)).unwrap(),
        );
        let dns = good(&i);
        expect(
            &check_domain(&dns, &i).await,
            "dkim.openworkplace-r1.strength",
            status,
        );
    }
}

#[tokio::test]
async fn dmarc() {
    let name = "_dmarc.example.com";
    let set = |value: &'static str| {
        move |dns: &mut Fake, _: &CheckInput| {
            dns.remove(name).txt(name, value);
        }
    };

    let r = run(|dns, _| {
        dns.remove(name);
    })
    .await;
    expect(&r, "dmarc.present", Status::Fail);
    assert!(!r.capabilities.send);
    let r = run(|dns, _| {
        dns.remove(name)
            .txt(name, "v=DMARC1; p=none")
            .txt(name, "v=DMARC1; p=reject");
    })
    .await;
    expect(&r, "dmarc.single", Status::Fail);
    assert!(!r.capabilities.send);
    let r = run(set("v=dmarc1; p=none")).await;
    expect(&r, "dmarc.syntax", Status::Fail);
    let r = run(set("v=DMARC1; p=banana")).await;
    expect(&r, "dmarc.syntax", Status::Fail);
    let r = run(set(
        "v=DMARC1; p=quarantine; pct=50; rua=mailto:d@example.com",
    ))
    .await;
    expect(&r, "dmarc.syntax", Status::Warn);
    expect(&r, "dmarc.policy", Status::Pass);
    let r = run(set("v=DMARC1; p=reject; sp=none; rua=mailto:d@example.com")).await;
    expect(&r, "dmarc.policy", Status::Info);
    expect(&r, "dmarc.subdomains", Status::Warn);
    let r = run(set("v=DMARC1; p=none")).await;
    expect(&r, "dmarc.reports", Status::Warn);
    let r = run(set("v=DMARC1; p=none; rua=mailto:d@reports.other-host.net")).await;
    let result = expect(&r, "dmarc.reports", Status::Fail);
    assert!(
        result
            .message
            .contains("example.com._report._dmarc.reports.other-host.net")
    );
    let r = run(|dns, _| {
        dns.remove(name).txt(
            name,
            "v=DMARC1; p=none; rua=mailto:d@reports.other-host.net!10m",
        );
        dns.txt(
            "example.com._report._dmarc.reports.other-host.net",
            "v=DMARC1",
        );
    })
    .await;
    expect(&r, "dmarc.reports", Status::Pass);
    let r = run(|dns, i| {
        dns.remove(&format!("dmarc.{}.op-dns.net", i.claim.key.as_str()));
    })
    .await;
    reason(&r, "dmarc.present", Status::Fail, "operator");
}

#[tokio::test]
async fn dmarc_is_inherited_by_a_subdomain() {
    let mut i = input(MODE);
    i.claim.domain = DomainName::parse("team.example.com").unwrap();
    let mut dns = good(&input(MODE));
    dns.txt("team.example.com", "x");
    expect(&check_domain(&dns, &i).await, "dmarc.present", Status::Pass);
}

#[tokio::test]
async fn mta_sts() {
    let name = "_mta-sts.example.com";
    let r = run(|dns, _| {
        dns.remove(name).remove("mta-sts.example.com");
    })
    .await;
    assert_eq!(expect(&r, "sts.record", Status::Info).fixes.len(), 2);
    assert_eq!(r.capabilities.mta_sts, None);
    assert_ne!(r.health, Health::NeedsAttention);

    let r = run(|dns, _| {
        dns.remove(name)
            .txt(name, "v=STSv1; id=1")
            .txt(name, "v=STSv1; id=2");
    })
    .await;
    expect(&r, "sts.record", Status::Fail);
    assert_eq!(r.health, Health::ReadyWithAdvice);
    let r = run(|dns, _| {
        dns.remove(name).txt(name, "v=STSv1; id=bad id!");
    })
    .await;
    expect(&r, "sts.record", Status::Fail);
    let r = run(|dns, _| {
        dns.remove("mta-sts.example.com");
    })
    .await;
    expect(&r, "sts.host", Status::Fail);

    let policy = |status, content_type: &str, body: &str| {
        Some(Ok(PolicyResponse {
            status,
            content_type: Some(content_type.into()),
            body: body.as_bytes().to_vec(),
        }))
    };
    let good_body = "version: STSv1\nmode: enforce\nmx: *.op-mail.net\nmax_age: 604800\n";
    let r = run(|dns, _| dns.policy = policy(200, "text/plain", good_body)).await;
    expect(&r, "sts.mx_match", Status::Pass);
    assert_eq!(r.capabilities.mta_sts, Some(StsMode::Enforce));
    for p in [
        policy(301, "text/plain", good_body),
        policy(200, "text/html", good_body),
        policy(
            200,
            "text/plain",
            "version: STSv1\nmode: enforce\nmax_age: 1\n",
        ),
        policy(
            200,
            "text/plain",
            "mode: enforce\nmx: a.op-mail.net\nmax_age: 1\n",
        ),
        policy(200, "text/plain", &"a".repeat(70_000)),
        Some(Err(FetchError::Failed("certificate expired".into()))),
    ] {
        let r = run(|dns, _| dns.policy = p).await;
        expect(&r, "sts.fetch", Status::Fail);
        assert_eq!(r.capabilities.mta_sts, None);
    }
    let r = run(|dns, _| dns.policy = None).await;
    expect(&r, "sts.fetch", Status::Skipped);
    for (mode, status) in [("enforce", Status::Fail), ("testing", Status::Warn)] {
        let body = format!("version: STSv1\nmode: {mode}\nmx: mx.old-host.net\nmax_age: 86400\n");
        let r = run(|dns, _| dns.policy = policy(200, "text/plain", &body)).await;
        expect(&r, "sts.mx_match", status);
    }
}

#[tokio::test]
async fn tlsrpt_and_srv() {
    let name = "_smtp._tls.example.com";
    let r = run(|dns, _| {
        dns.remove(name);
    })
    .await;
    expect(&r, "tlsrpt.record", Status::Info);
    assert!(!r.capabilities.tls_rpt);
    let r = run(|dns, _| {
        dns.remove(name).txt(name, "v=TLSRPTv1; rua=ftp://x");
    })
    .await;
    expect(&r, "tlsrpt.record", Status::Fail);
    let r = run(|dns, _| {
        dns.remove(name)
            .txt(name, "v=TLSRPTv1; rua=mailto:a@b.net")
            .txt(name, "v=TLSRPTv1; rua=mailto:a@b.net");
    })
    .await;
    expect(&r, "tlsrpt.record", Status::Fail);
    let r = run(|dns, _| {
        dns.remove("_jmap._tcp.example.com");
    })
    .await;
    expect(&r, "srv.jmap", Status::Warn);
    assert_eq!(r.health, Health::ReadyWithAdvice);
}

#[test]
fn the_check_future_is_send() {
    fn send<T: Send>(_: &T) {}
    let dns = Fake::default();
    let input = input(MODE);
    send(&check_domain(&dns, &input));
}
