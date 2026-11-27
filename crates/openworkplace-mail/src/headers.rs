//! The header section of an incoming message: the strict checks made on it before the
//! `250` (`mail.md` D5 to D8), the removal of fields only this server may write, and the
//! trace fields it prepends.

use std::net::IpAddr;

use mail_parser::DateTime;
use openworkplace_types::EmailAddress;
use openworkplace_types::mail::Verdict;

use crate::auth::AuthReport;
use crate::smtp::TlsInfo;

const MAX_HEADER_LEN: usize = 256 << 10;
const MAX_FIELDS: usize = 1000;
const MAX_RECEIVED: usize = 100;
const MAX_OWN_RECEIVED: usize = 3;

/// One field: its name and its exact bytes, folding and final CRLF included.
#[derive(Clone, Copy)]
pub struct Field<'a> {
    /// The name, as written.
    pub name: &'a [u8],
    /// The whole field.
    pub raw: &'a [u8],
}

impl Field<'_> {
    /// Whether this is the field `name`.
    pub fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name.as_bytes())
    }

    /// What follows the colon, folding and CRLF included.
    pub fn value(&self) -> &'_ [u8] {
        self.raw
            .iter()
            .position(|b| *b == b':')
            .and_then(|i| self.raw.get(i + 1..))
            .unwrap_or_default()
    }
}

/// Why a header section is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Too many octets or fields.
    TooLarge,
    /// A line that is no field.
    Malformed,
    /// Not exactly one `From`.
    NotOneFrom,
    /// A field that may appear once appears twice.
    Repeated,
    /// A routing loop.
    Loop,
}

/// Split a CRLF message into its header fields and what follows them (the blank line and
/// the body).
pub fn split(message: &[u8]) -> Result<(Vec<Field<'_>>, &[u8]), Refused> {
    let mut fields: Vec<(usize, usize, usize)> = Vec::new(); // start, name end, end
    let mut at = 0;
    while at < message.len() {
        let rest = message.get(at..).unwrap_or_default();
        if rest.starts_with(b"\r\n") {
            break;
        }
        let len = rest
            .windows(2)
            .position(|w| w == b"\r\n")
            .map_or(rest.len(), |i| i + 2);
        let line = rest.get(..len).unwrap_or_default();
        if at + len > MAX_HEADER_LEN {
            return Err(Refused::TooLarge);
        }
        if matches!(line.first(), Some(b' ' | b'\t')) {
            fields.last_mut().ok_or(Refused::Malformed)?.2 = at + len;
        } else {
            let colon = line
                .iter()
                .position(|b| *b == b':')
                .ok_or(Refused::Malformed)?;
            // The obsolete syntax allows white space before the colon.
            let name = line.get(..colon).unwrap_or_default().trim_ascii_end();
            if name.is_empty() || !name.iter().all(|b| b.is_ascii_graphic()) {
                return Err(Refused::Malformed);
            }
            if fields.len() == MAX_FIELDS {
                return Err(Refused::TooLarge);
            }
            fields.push((at, at + name.len(), at + len));
        }
        at += len;
    }
    let slice = |a: usize, b: usize| message.get(a..b).unwrap_or_default();
    Ok((
        fields
            .into_iter()
            .map(|(start, name_end, end)| Field {
                name: slice(start, name_end),
                raw: slice(start, end),
            })
            .collect(),
        message.get(at..).unwrap_or_default(),
    ))
}

fn contains_ignore_case(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle))
}

/// Whether this is a `Received` field this installation wrote.
fn own_received(field: &Field<'_>, hostname: &str) -> bool {
    let words: Vec<&[u8]> = field
        .value()
        .split(u8::is_ascii_whitespace)
        .filter(|w| !w.is_empty())
        .collect();
    words.windows(2).any(|w| {
        matches!(w, [by, host] if by.eq_ignore_ascii_case(b"by")
            && host.eq_ignore_ascii_case(hostname.as_bytes()))
    })
}

/// RFC 5322 field counts and loop detection. `From` is also required to hold a mailbox,
/// which the caller checks with the parser.
pub(crate) fn check(
    fields: &[Field<'_>],
    hostname: &str,
    recipients: &[EmailAddress],
) -> Result<(), Refused> {
    let count = |name: &str| fields.iter().filter(|f| f.is(name)).count();
    if count("From") != 1 {
        return Err(Refused::NotOneFrom);
    }
    for name in [
        "Date",
        "Sender",
        "Reply-To",
        "To",
        "Cc",
        "Message-ID",
        "Subject",
    ] {
        if count(name) > 1 {
            return Err(Refused::Repeated);
        }
    }
    let own = fields
        .iter()
        .filter(|f| f.is("Received") && own_received(f, hostname))
        .count();
    let delivered_here = fields.iter().any(|f| {
        f.is("Delivered-To")
            && recipients.iter().any(|r| {
                f.value()
                    .trim_ascii()
                    .eq_ignore_ascii_case(r.as_str().as_bytes())
            })
    });
    if count("Received") >= MAX_RECEIVED || own >= MAX_OWN_RECEIVED || (own > 0 && delivered_here) {
        return Err(Refused::Loop);
    }
    Ok(())
}

/// Whether a received field must not survive: only this server may write it.
pub(crate) fn untrusted(field: &Field<'_>, hostname: &str) -> bool {
    let prefix = b"X-OpenWorkplace-";
    if field.is("Return-Path")
        || field.is("BIMI-Location")
        || field.is("BIMI-Indicator")
        || field
            .name
            .get(..prefix.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(prefix))
    {
        return true;
    }
    // The authserv-id may be wrapped in comments or quotes, so look for it anywhere
    // before the first result.
    field.is("Authentication-Results")
        && contains_ignore_case(
            field
                .value()
                .split(|b| *b == b';')
                .next()
                .unwrap_or_default(),
            hostname.as_bytes(),
        )
}

/// A value from the peer that is safe inside a header field, or nothing.
fn token(s: &str) -> Option<&str> {
    (!s.is_empty()
        && s.len() <= 253
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
    .then_some(s)
}

fn authentication_results(
    hostname: &str,
    report: &AuthReport,
    mail_from: Option<&str>,
    from_domain: Option<&str>,
) -> String {
    let mut out = format!("Authentication-Results: {hostname}");
    let mut any = false;
    if report.spf != Verdict::None {
        out += &format!(";\r\n\tspf={}", report.spf.as_str());
        if let Some(d) = mail_from
            .and_then(|m| m.rsplit_once('@'))
            .and_then(|(_, d)| token(d))
        {
            out += &format!(" smtp.mailfrom={d}");
        }
        any = true;
    }
    for dkim in &report.dkim {
        out += &format!(";\r\n\tdkim={}", dkim.result.as_str());
        if let Some(d) = token(&dkim.d) {
            out += &format!(" header.d={d}");
        }
        if let Some(s) = dkim.s.as_deref().and_then(token) {
            out += &format!(" header.s={s}");
        }
        any = true;
    }
    if report.dmarc != Verdict::None {
        out += &format!(";\r\n\tdmarc={}", report.dmarc.as_str());
        if let Some(d) = from_domain.and_then(token) {
            out += &format!(" header.from={d}");
        }
        any = true;
    }
    if !any {
        out += "; none";
    }
    out + "\r\n"
}

/// What the trace fields say.
pub(crate) struct Trace<'a> {
    pub hostname: &'a str,
    pub queue_id: &'a str,
    pub ip: IpAddr,
    pub helo: &'a str,
    /// `None` for a message that came in cleartext.
    pub tls: Option<&'a TlsInfo>,
    pub mail_from: Option<&'a str>,
    pub delivered_to: &'a str,
    /// Named only when the transaction had exactly one recipient.
    pub only_recipient: Option<&'a str>,
    pub seconds: i64,
    pub report: &'a AuthReport,
    pub from_domain: Option<&'a str>,
}

impl Trace<'_> {
    /// `Return-Path`, `Delivered-To`, `Received` and `Authentication-Results`.
    pub fn fields(&self) -> String {
        let ip = match self.ip {
            IpAddr::V4(ip) => ip.to_string(),
            IpAddr::V6(ip) => format!("IPv6:{ip}"),
        };
        let for_clause = self
            .only_recipient
            .map(|r| format!("\r\n\tfor <{r}>"))
            .unwrap_or_default();
        // RFC 8314 section 4.3: the protocol says TLS was used, and a clause says how.
        let (protocol, tls_clause) = match self.tls {
            Some(tls) => (
                "ESMTPS",
                format!("\r\n\ttls {} ({})", tls.cipher, tls.version),
            ),
            None => ("ESMTP", String::new()),
        };
        format!(
            "Return-Path: <{}>\r\nDelivered-To: {}\r\n\
             Received: from {} ([{ip}])\r\n\tby {} with {protocol} id {}{for_clause}{tls_clause};\r\n\t{}\r\n{}",
            self.mail_from.unwrap_or_default(),
            self.delivered_to,
            self.helo,
            self.hostname,
            self.queue_id,
            DateTime::from_timestamp(self.seconds).to_rfc822(),
            authentication_results(self.hostname, self.report, self.mail_from, self.from_domain),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "mx.example.net";

    fn checked(message: &str) -> Result<(), Refused> {
        let (fields, _) = split(message.as_bytes())?;
        check(&fields, HOST, &["bob@example.com".parse().unwrap()])
    }

    #[test]
    fn the_received_field_says_whether_tls_was_used() {
        let report = AuthReport::unavailable();
        let mut trace = Trace {
            hostname: HOST,
            queue_id: "q1",
            ip: "192.0.2.1".parse().unwrap(),
            helo: "client.example",
            tls: None,
            mail_from: None,
            delivered_to: "bob@example.com",
            only_recipient: Some("bob@example.com"),
            seconds: 0,
            report: &report,
            from_domain: None,
        };
        let plain = trace.fields();
        assert!(plain.contains(&format!("by {HOST} with ESMTP id q1\r\n\tfor")));
        assert!(!plain.contains("ESMTPS") && !plain.contains("tls"));
        let tls = TlsInfo {
            version: "TLSv1.3",
            cipher: "TLS_AES_256_GCM_SHA384".into(),
        };
        trace.tls = Some(&tls);
        let sealed = trace.fields();
        assert!(sealed.contains(&format!(
            "by {HOST} with ESMTPS id q1\r\n\tfor <bob@example.com>\r\n\t\
             tls TLS_AES_256_GCM_SHA384 (TLSv1.3);\r\n"
        )));
        // The loop check still knows the field as this server's.
        let (fields, _) = split(sealed.as_bytes()).unwrap();
        assert!(
            fields
                .iter()
                .any(|f| f.is("Received") && own_received(f, HOST))
        );
    }

    #[test]
    fn splits_folded_fields_and_keeps_every_byte() {
        let m = b"From: a@b.example\r\nSubject : one\r\n two\r\n\r\nbody: no\r\n";
        let (fields, rest) = split(m).unwrap();
        assert_eq!(fields.len(), 2);
        assert!(fields[1].is("subject"));
        assert_eq!(fields[1].raw, b"Subject : one\r\n two\r\n");
        assert_eq!(rest, b"\r\nbody: no\r\n");
    }

    #[test]
    fn refuses_what_the_rules_refuse() {
        let from = "From: a@b.example\r\n";
        assert_eq!(checked(&format!("{from}\r\nx")), Ok(()));
        assert_eq!(checked("Subject: x\r\n\r\n"), Err(Refused::NotOneFrom));
        assert_eq!(checked("\r\nbody"), Err(Refused::NotOneFrom));
        assert_eq!(
            checked(&format!("{from}from : c@d.example\r\n\r\n")),
            Err(Refused::NotOneFrom)
        );
        assert_eq!(
            checked(&format!("{from}Subject: a\r\nSubject: b\r\n\r\n")),
            Err(Refused::Repeated)
        );
        assert_eq!(checked(" folded\r\n\r\n"), Err(Refused::Malformed));
        assert_eq!(checked("no colon\r\n\r\n"), Err(Refused::Malformed));
        let hop = "Received: from x by other.example; now\r\n";
        assert_eq!(
            checked(&format!("{from}{}\r\n", hop.repeat(100))),
            Err(Refused::Loop)
        );
        let ours = format!("Received: from x\r\n\tby {HOST} with ESMTP; now\r\n");
        assert_eq!(checked(&format!("{from}{ours}{ours}\r\n")), Ok(()));
        assert_eq!(
            checked(&format!("{from}{}\r\n", ours.repeat(3))),
            Err(Refused::Loop)
        );
        let delivered = "Delivered-To: Bob@example.com\r\n";
        assert_eq!(checked(&format!("{from}{delivered}\r\n")), Ok(()));
        assert_eq!(
            checked(&format!("{from}{ours}{delivered}\r\n")),
            Err(Refused::Loop)
        );
        assert_eq!(
            checked(&format!("{from}{}\r\n", "X-A: b\r\n".repeat(1000))),
            Err(Refused::TooLarge)
        );
        assert_eq!(
            checked(&format!("{from}X-A: {}\r\n\r\n", "b".repeat(300_000))),
            Err(Refused::TooLarge)
        );
    }

    #[test]
    fn drops_forged_trace_fields_only() {
        let m = format!(
            "Return-Path: <x@y.example>\r\nX-openworkplace-Spam: no\r\n\
             Authentication-Results: (c)\r\n {HOST}; spf=pass\r\n\
             Authentication-Results: other.example; spf=pass\r\nDKIM-Signature: v=1\r\n\r\n"
        );
        let (fields, _) = split(m.as_bytes()).unwrap();
        let kept: Vec<bool> = fields.iter().map(|f| !untrusted(f, HOST)).collect();
        assert_eq!(kept, [false, false, false, true, true]);
    }

    #[test]
    fn trace_fields_never_carry_unsafe_peer_text() {
        let report = AuthReport {
            spf: Verdict::Pass,
            dkim: vec![openworkplace_types::mail::DkimVerdict {
                d: "a.example\r\nBcc: x@y.example".into(),
                s: Some("s1".into()),
                result: Verdict::Fail,
            }],
            ..Default::default()
        };
        let text = Trace {
            hostname: HOST,
            queue_id: "q1",
            ip: "2001:db8::1".parse().unwrap(),
            helo: "client.example",
            tls: None,
            mail_from: None,
            delivered_to: "bob@example.com",
            only_recipient: Some("bob@example.com"),
            seconds: 0,
            report: &report,
            from_domain: None,
        }
        .fields();
        assert!(!text.contains("Bcc"));
        assert!(text.contains("Return-Path: <>\r\n"));
        assert!(text.contains("([IPv6:2001:db8::1])"));
        assert!(text.contains("dkim=fail header.s=s1"));
        let (fields, rest) = split(text.as_bytes()).unwrap();
        assert_eq!((fields.len(), rest.len()), (4, 0));
    }
}
