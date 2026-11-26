//! SPF record parsing and merging (RFC 7208).

use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mechanism {
    All,
    Include,
    A,
    Mx,
    Ptr,
    Ip4,
    Ip6,
    Exists,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Mechanism {
        qualifier: char,
        mechanism: Mechanism,
        /// The domain or address after `:`, without any CIDR length.
        value: Option<String>,
    },
    Redirect(String),
    Modifier(String),
}

/// One term with its original spelling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Term {
    pub raw: String,
    pub kind: Kind,
}

impl Term {
    pub fn is_all(&self) -> bool {
        matches!(
            self.kind,
            Kind::Mechanism {
                mechanism: Mechanism::All,
                ..
            }
        )
    }

    /// Whether the term causes DNS queries.
    pub fn costs_lookup(&self) -> bool {
        match &self.kind {
            Kind::Mechanism { mechanism, .. } => matches!(
                mechanism,
                Mechanism::Include
                    | Mechanism::A
                    | Mechanism::Mx
                    | Mechanism::Ptr
                    | Mechanism::Exists
            ),
            Kind::Redirect(_) => true,
            Kind::Modifier(_) => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyntaxError {
    pub term: String,
    pub reason: &'static str,
}

/// Whether a TXT value is an SPF record.
pub(crate) fn is_spf(value: &str) -> bool {
    let first = value.split(' ').next().unwrap_or_default();
    first.eq_ignore_ascii_case("v=spf1")
}

fn cidr_ok(length: &str, max: u8) -> bool {
    !length.is_empty()
        && length.bytes().all(|b| b.is_ascii_digit())
        && length.parse::<u8>().is_ok_and(|n| n <= max)
}

/// Splits `domain/24//64` into the domain part, checking the lengths.
fn dual_cidr(text: &str) -> Option<&str> {
    // A macro may use `/` as a delimiter, so only look after the last `}`.
    let from = text.rfind('}').map_or(0, |i| i + 1);
    let Some(slash) = text.get(from..).and_then(|t| t.find('/')) else {
        return Some(text);
    };
    let (domain, lengths) = text.split_at_checked(from + slash)?;
    let ok = if let Some(six) = lengths.strip_prefix("//") {
        cidr_ok(six, 128)
    } else {
        let rest = lengths.strip_prefix('/')?;
        match rest.split_once("//") {
            Some((four, six)) => cidr_ok(four, 32) && cidr_ok(six, 128),
            None => cidr_ok(rest, 32),
        }
    };
    ok.then_some(domain)
}

fn parse_term(raw: &str) -> Result<Kind, &'static str> {
    if !raw.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("it contains a character that is not allowed");
    }
    // A modifier is `name=value`; mechanisms never have `=` before `:` or `/`.
    if let Some((name, value)) = raw.split_once('=')
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        if name.eq_ignore_ascii_case("redirect") {
            if value.is_empty() {
                return Err("redirect needs a domain");
            }
            return Ok(Kind::Redirect(value.to_string()));
        }
        return Ok(Kind::Modifier(name.to_ascii_lowercase()));
    }
    let (qualifier, body) = match raw.chars().next() {
        Some(q @ ('+' | '-' | '~' | '?')) => (q, raw.get(1..).unwrap_or_default()),
        _ => ('+', raw),
    };
    let end = body.find([':', '/']).unwrap_or(body.len());
    let (name, rest) = body.split_at_checked(end).unwrap_or((body, ""));
    let argument = rest.strip_prefix(':');
    let mechanism = match name.to_ascii_lowercase().as_str() {
        "all" => Mechanism::All,
        "include" => Mechanism::Include,
        "a" => Mechanism::A,
        "mx" => Mechanism::Mx,
        "ptr" => Mechanism::Ptr,
        "ip4" => Mechanism::Ip4,
        "ip6" => Mechanism::Ip6,
        "exists" => Mechanism::Exists,
        _ => return Err("this is not an SPF term"),
    };
    if argument == Some("") {
        return Err("nothing follows the colon");
    }
    let value = match mechanism {
        Mechanism::All => {
            if !rest.is_empty() {
                return Err("`all` takes no value");
            }
            None
        }
        Mechanism::Include | Mechanism::Exists => Some(
            argument
                .ok_or("a domain is needed after a colon")?
                .to_string(),
        ),
        Mechanism::Ptr => {
            if !rest.is_empty() && argument.is_none() {
                return Err("`ptr` takes no prefix length");
            }
            argument.map(str::to_string)
        }
        Mechanism::A | Mechanism::Mx => {
            let target = argument.unwrap_or(rest);
            let domain = dual_cidr(target).ok_or("the prefix length is not valid")?;
            if argument.is_some() && domain.is_empty() {
                return Err("a domain is needed after the colon");
            }
            argument.map(|_| domain.to_string())
        }
        Mechanism::Ip4 | Mechanism::Ip6 => {
            let text = argument.ok_or("an address is needed after a colon")?;
            let (address, length) = match text.split_once('/') {
                Some((a, l)) => (a, Some(l)),
                None => (text, None),
            };
            let four = mechanism == Mechanism::Ip4;
            let address_ok = if four {
                address.parse::<Ipv4Addr>().is_ok()
            } else {
                address.parse::<Ipv6Addr>().is_ok()
            };
            if !address_ok {
                return Err("the address is not valid");
            }
            if length.is_some_and(|l| !cidr_ok(l, if four { 32 } else { 128 })) {
                return Err("the prefix length is not valid");
            }
            Some(text.to_string())
        }
    };
    Ok(Kind::Mechanism {
        qualifier,
        mechanism,
        value,
    })
}

/// Parses a record for which [`is_spf`] holds.
pub(crate) fn parse(record: &str) -> Result<Vec<Term>, SyntaxError> {
    let mut terms: Vec<Term> = Vec::new();
    let mut seen_exp = false;
    for raw in record.split(' ').skip(1).filter(|t| !t.is_empty()) {
        let fail = |reason| SyntaxError {
            term: raw.to_string(),
            reason,
        };
        let kind = parse_term(raw).map_err(fail)?;
        match &kind {
            Kind::Redirect(_) if terms.iter().any(|t| matches!(t.kind, Kind::Redirect(_))) => {
                return Err(fail("`redirect` appears twice"));
            }
            Kind::Modifier(name) if name == "exp" => {
                if seen_exp {
                    return Err(fail("`exp` appears twice"));
                }
                seen_exp = true;
            }
            _ => {}
        }
        terms.push(Term {
            raw: raw.to_string(),
            kind,
        });
    }
    Ok(terms)
}

/// Strictness of an `all` term; lower is more lenient.
fn strictness(raw: &str) -> u8 {
    match raw.chars().next() {
        Some('~') => 2,
        Some('-') => 3,
        Some('?') => 1,
        // `+all` is never carried into a merged record.
        _ => 4,
    }
}

fn same_term(a: &str, b: &str) -> bool {
    let norm = |t: &str| {
        let t = t.strip_prefix('+').unwrap_or(t);
        t.strip_suffix('.').unwrap_or(t).to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

/// The one record to publish, given the SPF records found and the term that authorises
/// this service (`include:...` or `mx`). Existing terms keep their order and spelling.
/// Terms that do not parse are left out.
pub fn merge_spf(records: &[&str], ours: &str) -> String {
    let mut body: Vec<String> = Vec::new();
    let mut all: Option<String> = None;
    let mut redirect: Option<String> = None;
    for record in records {
        for raw in record.split(' ').skip(1).filter(|t| !t.is_empty()) {
            let Ok(kind) = parse_term(raw) else { continue };
            let term = Term {
                raw: raw.to_string(),
                kind,
            };
            if term.is_all() {
                let lenient = strictness(raw) < all.as_deref().map_or(5, strictness);
                if strictness(raw) < 4 && lenient {
                    all = Some(term.raw);
                }
            } else if matches!(term.kind, Kind::Redirect(_)) {
                redirect.get_or_insert(term.raw);
            } else if !body.iter().any(|t| same_term(t, raw)) {
                body.push(term.raw);
            }
        }
    }
    // A qualified copy of our term (`-include:...`) would block us; replace it.
    body.retain(|t| same_term(t, ours) || !same_term(t.trim_start_matches(['-', '~', '?']), ours));
    if !body.iter().any(|t| same_term(t, ours)) {
        body.push(ours.to_string());
    }
    // `redirect` is ignored beside `all`, so keep only one of them.
    match (all, redirect) {
        (Some(all), _) => body.push(all),
        (None, Some(redirect)) => body.push(redirect),
        (None, None) => body.push("~all".to_string()),
    }
    format!("v=spf1 {}", body.join(" "))
}
