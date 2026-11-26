#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use openworkplace_dns::*;

/// A resolver over a fixed table. Unknown names are NXDOMAIN.
#[derive(Default)]
pub struct Fake {
    pub zone: BTreeMap<String, Vec<Record>>,
    pub failing: BTreeSet<String>,
    pub policy: Option<Result<PolicyResponse, FetchError>>,
    pub asked: Mutex<Vec<(String, RecordType)>>,
}

impl Fake {
    pub fn add(&mut self, name: &str, data: RecordData) -> &mut Self {
        self.zone
            .entry(name.to_ascii_lowercase())
            .or_default()
            .push(Record { ttl: 3600, data });
        self
    }
    pub fn txt(&mut self, name: &str, value: &str) -> &mut Self {
        let strings = value.as_bytes().chunks(255).map(<[u8]>::to_vec).collect();
        self.add(name, RecordData::Txt(strings))
    }
    pub fn txt_strings(&mut self, name: &str, values: &[&str]) -> &mut Self {
        let strings = values.iter().map(|v| v.as_bytes().to_vec()).collect();
        self.add(name, RecordData::Txt(strings))
    }
    pub fn cname(&mut self, name: &str, target: &str) -> &mut Self {
        self.add(name, RecordData::Cname(target.to_string()))
    }
    pub fn mx(&mut self, name: &str, preference: u16, exchange: &str) -> &mut Self {
        self.add(
            name,
            RecordData::Mx {
                preference,
                exchange: exchange.to_string(),
            },
        )
    }
    pub fn a(&mut self, name: &str, ip: &str) -> &mut Self {
        self.add(name, RecordData::A(ip.parse().unwrap()))
    }
    pub fn remove(&mut self, name: &str) -> &mut Self {
        self.zone.remove(name);
        self
    }
}

impl Resolver for Fake {
    async fn lookup(&self, name: &str, rtype: RecordType) -> Result<Answer, LookupError> {
        self.asked.lock().unwrap().push((name.to_string(), rtype));
        if self.failing.contains(name) {
            return Err(LookupError::Timeout);
        }
        let records = self.zone.get(name).or_else(|| {
            let (_, parent) = name.split_once('.')?;
            self.zone.get(&format!("*.{parent}"))
        });
        let Some(records) = records else {
            return Ok(Answer::NxDomain);
        };
        let cname: Vec<_> = records
            .iter()
            .filter(|r| r.data.record_type() == RecordType::Cname)
            .cloned()
            .collect();
        if !cname.is_empty() {
            return Ok(Answer::Records(cname));
        }
        let found: Vec<_> = records
            .iter()
            .filter(|r| r.data.record_type() == rtype)
            .cloned()
            .collect();
        Ok(if found.is_empty() {
            Answer::NoData
        } else {
            Answer::Records(found)
        })
    }

    async fn fetch_mta_sts_policy(&self, _domain: &str) -> Result<PolicyResponse, FetchError> {
        self.policy.clone().unwrap_or(Err(FetchError::Unsupported))
    }
}

pub const DOMAIN: &str = "example.com";
pub const RSA_BITS: usize = 2048;

/// A syntactically valid DER SubjectPublicKeyInfo with a modulus of `bits` bits.
pub fn fake_rsa_spki(bits: usize, fill: u8) -> Vec<u8> {
    fn der(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        if body.len() < 128 {
            out.push(body.len() as u8);
        } else {
            out.extend([0x82, (body.len() >> 8) as u8, body.len() as u8]);
        }
        out.extend(body);
        out
    }
    let mut modulus = vec![0u8, 0x80 | fill];
    modulus.extend(std::iter::repeat_n(fill, bits / 8 - 1));
    let key = der(0x30, &[der(0x02, &modulus), der(0x02, &[1, 0, 1])].concat());
    let algorithm = der(
        0x30,
        &[0x06, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1, 5, 0],
    );
    let mut bit_string = vec![0u8];
    bit_string.extend(key);
    der(0x30, &[algorithm, der(0x03, &bit_string)].concat())
}

pub fn claim() -> DomainClaim {
    let mut dkim = BTreeMap::new();
    dkim.insert(
        DkimSlot::R1,
        DkimPublicKey::rsa(fake_rsa_spki(RSA_BITS, 7)).unwrap(),
    );
    dkim.insert(DkimSlot::E1, DkimPublicKey::ed25519([9; 32]));
    DomainClaim {
        domain: DomainName::parse(DOMAIN).unwrap(),
        key: DomainKey::from_bytes([1; 16]),
        token: OwnershipToken::from_bytes([2; 32]),
        dkim,
    }
}

pub fn provider(mode: PublicationMode) -> ProviderConfig {
    ProviderConfig {
        mx: vec![
            MxHost::new(10, "mx1.op-mail.net"),
            MxHost::new(20, "mx2.op-mail.net"),
        ],
        spf_include: Some("_spf.op-mail.net".into()),
        hosted_zone: "op-dns.net".into(),
        mode,
        web_host: "web.op-mail.net".into(),
        jmap_host: Some("jmap.op-mail.net".into()),
        mta_sts_id: "20261126T000000Z".into(),
        ttl: 3600,
    }
}

pub fn input(mode: PublicationMode) -> CheckInput {
    CheckInput::new(claim(), provider(mode))
}

/// DNS with every expected record published correctly.
pub fn good(input: &CheckInput) -> Fake {
    let set = generate(&input.claim, &input.provider).unwrap();
    let mut dns = Fake::default();
    dns.add(DOMAIN, RecordData::Ns("ns1.dnshost.net".into()));
    for record in set.customer.iter().chain(&set.hosted) {
        match &record.data {
            ExpectedData::Txt(v) => dns.txt(&record.name, v),
            ExpectedData::Mx {
                preference,
                exchange,
            } => dns.mx(&record.name, *preference, exchange),
            ExpectedData::Cname(t) => dns.cname(&record.name, t),
            ExpectedData::Srv {
                priority,
                weight,
                port,
                target,
            } => dns.add(
                &record.name,
                RecordData::Srv {
                    priority: *priority,
                    weight: *weight,
                    port: *port,
                    target: target.clone(),
                },
            ),
        };
    }
    for host in [
        "mx1.op-mail.net",
        "mx2.op-mail.net",
        "web.op-mail.net",
        "jmap.op-mail.net",
    ] {
        dns.a(host, "93.184.215.14");
    }
    dns.txt("_spf.op-mail.net", "v=spf1 ip4:93.184.215.0/24 -all");
    dns.policy = Some(Ok(PolicyResponse {
        status: 200,
        content_type: Some("text/plain; charset=utf-8".into()),
        body: b"version: STSv1\r\nmode: testing\r\nmx: mx1.op-mail.net\r\nmx: mx2.op-mail.net\r\nmax_age: 86400\r\n".to_vec(),
    }));
    dns
}
