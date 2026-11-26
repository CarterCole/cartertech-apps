//! The record generator, ownership tokens, names and the zone-file export.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::*;
use openworkplace_dns::*;

fn lines(records: &[ExpectedRecord]) -> Vec<String> {
    records
        .iter()
        .map(|r| {
            format!(
                "{} {} {}",
                r.host,
                r.data.record_type().as_str(),
                r.data.presentation()
            )
        })
        .collect()
}

#[test]
fn delegated_records_are_exactly_these() {
    let claim = claim();
    let (key, token) = (
        claim.key.as_str().to_string(),
        claim.token.as_str().to_string(),
    );
    let set = generate(&claim, &provider(PublicationMode::Delegated)).unwrap();
    let hz = format!("{key}.op-dns.net.");
    assert_eq!(
        lines(&set.customer),
        vec![
            format!("_openworkplace-challenge TXT token={token} expiry=never"),
            "@ MX 10 mx1.op-mail.net.".into(),
            "@ MX 20 mx2.op-mail.net.".into(),
            "@ TXT v=spf1 include:_spf.op-mail.net ~all".into(),
            format!("openworkplace-r1._domainkey CNAME openworkplace-r1.dkim.{hz}"),
            format!("openworkplace-r2._domainkey CNAME openworkplace-r2.dkim.{hz}"),
            format!("openworkplace-e1._domainkey CNAME openworkplace-e1.dkim.{hz}"),
            format!("openworkplace-e2._domainkey CNAME openworkplace-e2.dkim.{hz}"),
            format!("_dmarc CNAME dmarc.{hz}"),
            format!("_mta-sts CNAME sts-id.{hz}"),
            format!("mta-sts CNAME sts-web.{hz}"),
            format!("_smtp._tls CNAME tlsrpt.{hz}"),
            "_jmap._tcp SRV 0 1 443 jmap.op-mail.net.".into(),
        ]
    );
    // The operator's zone holds the real values; idle DKIM slots have no record.
    let hosted: Vec<&str> = set.hosted.iter().map(|r| r.host.as_str()).collect();
    assert_eq!(
        hosted,
        vec![
            format!("openworkplace-r1.dkim.{key}"),
            format!("openworkplace-e1.dkim.{key}"),
            format!("dmarc.{key}"),
            format!("sts-id.{key}"),
            format!("sts-web.{key}"),
            format!("tlsrpt.{key}"),
        ]
    );
}

#[test]
fn inline_records_hold_real_values() {
    let set = generate(&claim(), &provider(PublicationMode::Inline)).unwrap();
    assert!(set.hosted.is_empty());
    let all = lines(&set.customer);
    let ed = all
        .iter()
        .find(|l| l.starts_with("openworkplace-e1._domainkey "))
        .unwrap();
    assert_eq!(
        ed,
        "openworkplace-e1._domainkey TXT v=DKIM1; k=ed25519; p=CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk="
    );
    assert!(!all.iter().any(|l| l.starts_with("openworkplace-r2.")));
    assert!(all.contains(
        &"_dmarc TXT v=DMARC1; p=none; rua=mailto:dmarc-reports@example.com".to_string()
    ));
    assert!(all.contains(&"_mta-sts TXT v=STSv1; id=20261126T000000Z".to_string()));
    assert!(all.contains(&"mta-sts CNAME web.op-mail.net.".to_string()));
    assert!(
        all.contains(
            &"_smtp._tls TXT v=TLSRPTv1; rua=https://web.op-mail.net/tlsrpt/v1".to_string()
        )
    );
}

#[test]
fn inline_without_an_include_uses_mx() {
    let mut p = provider(PublicationMode::Inline);
    p.spf_include = None;
    let set = generate(&claim(), &p).unwrap();
    assert!(lines(&set.customer).contains(&"@ TXT v=spf1 mx ~all".to_string()));
}

#[test]
fn bad_provider_settings_are_refused() {
    let mut p = provider(PublicationMode::Delegated);
    p.mx.clear();
    assert_eq!(generate(&claim(), &p).unwrap_err().code(), "config.no_mx");
    let mut p = provider(PublicationMode::Delegated);
    p.hosted_zone = "bad zone\n@ IN A 1.2.3.4".into();
    assert_eq!(generate(&claim(), &p).unwrap_err().code(), "config.host");
    let mut p = provider(PublicationMode::Delegated);
    p.mta_sts_id = "not valid!".into();
    assert_eq!(
        generate(&claim(), &p).unwrap_err().code(),
        "config.mta_sts_id"
    );
}

#[test]
fn zone_file_is_fully_qualified_and_splits_long_txt() {
    let set = generate(&claim(), &provider(PublicationMode::Inline)).unwrap();
    let zone = zone_file("example.com", &set.customer);
    assert!(zone.starts_with("$ORIGIN example.com.\n$TTL 3600\n"));
    assert!(zone.contains("IN MX    10 mx1.op-mail.net.\n"));
    assert!(zone.contains("; SPF: merge into your existing record if you have one\n"));
    let rsa = zone
        .lines()
        .find(|l| l.starts_with("openworkplace-r1._domainkey"))
        .unwrap();
    let strings: Vec<&str> = rsa.split('"').skip(1).step_by(2).collect();
    assert!(strings.len() > 1);
    assert!(strings.iter().all(|s| s.len() <= 255));
    let ExpectedData::Txt(full) = &set
        .customer
        .iter()
        .find(|r| r.host == "openworkplace-r1._domainkey")
        .unwrap()
        .data
    else {
        panic!("not TXT")
    };
    assert_eq!(&strings.concat(), full);
}

#[test]
fn zone_file_escapes_txt() {
    let record = ExpectedRecord {
        tier: Tier::Required,
        purpose: Purpose::SendMail,
        host: "x".into(),
        name: "x.example.com".into(),
        ttl: 60,
        data: ExpectedData::Txt("a\"b\\c\nd".into()),
    };
    assert!(zone_file("example.com", &[record]).contains("\"a\\\"b\\\\c\\010d\""));
}

#[test]
fn records_serialise() {
    let set = generate(&claim(), &provider(PublicationMode::Delegated)).unwrap();
    let json = serde_json::to_string(&set).unwrap();
    assert!(json.contains("\"purpose\":\"ownership\""));
}

#[test]
fn tokens() {
    let token = OwnershipToken::from_bytes([0; 32]);
    assert_eq!(token.as_str(), "a".repeat(52));
    assert_eq!(DomainKey::from_bytes([0; 16]).as_str(), "a".repeat(26));
    assert_eq!(OwnershipToken::parse(token.as_str()).unwrap(), token);
    assert!(OwnershipToken::parse("short").is_err());
    assert!(OwnershipToken::parse(&"1".repeat(52)).is_err());
    assert_ne!(
        OwnershipToken::generate().unwrap(),
        OwnershipToken::generate().unwrap()
    );
    assert_ne!(
        DomainKey::generate().unwrap(),
        DomainKey::generate().unwrap()
    );

    let value = token.record_value();
    assert_eq!(token.check(&value), ProofMatch::Match);
    assert_eq!(
        token.check(&format!("token={}", token.as_str().to_uppercase())),
        ProofMatch::Match
    );
    assert_eq!(
        token.check(&OwnershipToken::from_bytes([1; 32]).record_value()),
        ProofMatch::OtherToken
    );
    assert_eq!(token.check(token.as_str()), ProofMatch::NotAProof);
    assert_eq!(
        token.check(&format!("{value}x")),
        ProofMatch::Match,
        "expiry does not decide a persistent proof"
    );
    assert_eq!(
        token.check(&format!("token={}x", token.as_str())),
        ProofMatch::OtherToken
    );
}

#[test]
fn domain_names() {
    assert_eq!(
        DomainName::parse("Example.COM.").unwrap().as_str(),
        "example.com"
    );
    assert_eq!(
        DomainName::parse("bücher.example.com").unwrap().as_str(),
        "xn--bcher-kva.example.com"
    );
    for (input, code) in [
        ("http://example.com", "name.syntax"),
        ("example.com/path", "name.syntax"),
        ("a..com", "name.syntax"),
        ("localhost", "name.special_use"),
        ("printer.local", "name.special_use"),
        ("x.test", "name.special_use"),
        ("db.internal", "name.special_use"),
        ("10.0.0.1", "name.syntax"),
        ("com", "name.public_suffix"),
        ("co.uk", "name.public_suffix"),
        ("single", "name.syntax"),
        ("xn--a.com", "name.idn"),
    ] {
        let error = DomainName::parse(input).unwrap_err();
        assert_eq!(error.code(), code, "{input}: {error}");
    }
    assert!(DomainName::parse(&format!("{}.com", "a".repeat(64))).is_err());
    assert!(DomainName::parse("github.io").unwrap().is_private_suffix());
}

#[test]
fn addresses() {
    let filter = AddressFilter::default();
    for blocked in [
        "0.0.0.0",
        "10.1.2.3",
        "100.64.0.1",
        "127.0.0.1",
        "169.254.169.254",
        "172.31.255.255",
        "192.0.2.1",
        "192.168.1.1",
        "198.18.0.1",
        "198.19.255.255",
        "224.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:8.8.8.8",
        "64:ff9b::a00:1",
        "64:ff9b:1::1",
        "2002:a00:1::",
        "2001::1",
        "2001:db8::1",
        "fc00::1",
        "fd12::1",
        "fe80::1",
        "ff02::1",
        "100::1",
    ] {
        assert!(!filter.allows(blocked.parse().unwrap()), "{blocked}");
    }
    for ok in [
        "8.8.8.8",
        "93.184.215.14",
        "172.32.0.1",
        "198.20.0.1",
        "2606:4700:4700::1111",
        "2001:4860:4860::8888",
    ] {
        assert!(filter.allows(ok.parse().unwrap()), "{ok}");
    }
    let own = AddressFilter::new(vec![IpNetwork::parse("93.184.215.0/24").unwrap()]);
    assert!(!own.allows("93.184.215.14".parse().unwrap()));
    assert!(own.allows("93.184.216.1".parse().unwrap()));
    assert!(IpNetwork::parse("1.2.3.4/33").is_none());
}

#[test]
fn spf_merge() {
    let include = "include:_spf.op-mail.net";
    let merge = |records: &[&str]| merge_spf(records, include);
    assert_eq!(merge(&[]), "v=spf1 include:_spf.op-mail.net ~all");
    assert_eq!(
        merge(&["v=spf1 include:_spf.google.com include:servers.mcsv.net -all"]),
        "v=spf1 include:_spf.google.com include:servers.mcsv.net include:_spf.op-mail.net -all"
    );
    assert_eq!(
        merge(&["v=spf1 mx"]),
        "v=spf1 mx include:_spf.op-mail.net ~all"
    );
    assert_eq!(
        merge(&["v=spf1 mx redirect=x.example.com"]),
        "v=spf1 mx include:_spf.op-mail.net redirect=x.example.com"
    );
    assert_eq!(
        merge(&["v=spf1 include:_spf.op-mail.net ~all"]),
        "v=spf1 include:_spf.op-mail.net ~all"
    );
    assert_eq!(
        merge(&[
            "v=spf1 a ip4:1.2.3.4 -all",
            "v=spf1 a include:b.example.com ~all"
        ]),
        "v=spf1 a ip4:1.2.3.4 include:b.example.com include:_spf.op-mail.net ~all"
    );
    assert_eq!(
        merge(&["v=spf1 include:_spf.op-mail.net -all", "v=spf1 mx -all"]),
        "v=spf1 include:_spf.op-mail.net mx -all"
    );
    // Anything after `all` is ignored by receivers, so the include moves before it.
    assert_eq!(
        merge(&["v=spf1 ~all include:_spf.op-mail.net"]),
        "v=spf1 include:_spf.op-mail.net ~all"
    );
}
