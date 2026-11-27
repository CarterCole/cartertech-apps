//! A submitted message: checked strictly, so that nothing a client writes can add to the
//! envelope or forge what only the server writes, then given the two forms kept: the one
//! sent (no `Bcc`) and the sender's copy (`Bcc` kept).

use mail_parser::{DateTime, MessageParser};
use openworkplace_mail::{Field, split_header};
use openworkplace_types::{EmailAddress, ObjectId};
use zeroize::Zeroizing;

/// The longest line, without its CRLF (RFC 5322 section 2.1.1).
const MAX_LINE: usize = 998;

/// Fields that only a server writes: removed from what is submitted.
const SERVER_FIELDS: [&str; 12] = [
    "Return-Path",
    "Received",
    "Delivered-To",
    "DKIM-Signature",
    "DKIM2-Signature",
    "Message-Instance",
    "ARC-Seal",
    "ARC-Message-Signature",
    "ARC-Authentication-Results",
    "Authentication-Results",
    "BIMI-Location",
    "BIMI-Indicator",
];

/// Fields that may appear once.
const ONCE: [&str; 13] = [
    "Date",
    "Sender",
    "Reply-To",
    "To",
    "Cc",
    "Bcc",
    "Message-ID",
    "Subject",
    "In-Reply-To",
    "References",
    "MIME-Version",
    "Content-Type",
    "Content-Transfer-Encoding",
];

/// Why a message is refused: the text, which quotes none of it, and the field at fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Invalid {
    pub why: &'static str,
    pub field: Option<&'static str>,
}

fn invalid(why: &'static str) -> Invalid {
    Invalid { why, field: None }
}

/// A mailbox of `From` or `Sender`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sender {
    /// As written.
    pub written: String,
    /// Normalized.
    pub address: EmailAddress,
}

/// A checked message.
pub(crate) struct Checked {
    /// The author.
    pub from: Sender,
    /// The `Sender` field's mailbox.
    pub sender: Option<Sender>,
    /// Every address of `To`, `Cc` and `Bcc`, as written. One that is no address is
    /// empty.
    pub recipients: Vec<String>,
    /// The message to send.
    pub wire: Zeroizing<Vec<u8>>,
    /// The sender's copy.
    pub sent: Zeroizing<Vec<u8>>,
}

impl Checked {
    /// The header section of the message sent, for bounces.
    pub fn headers(&self) -> &[u8] {
        match split_header(&self.wire) {
            Ok((_, body)) => self
                .wire
                .get(..self.wire.len() - body.len())
                .unwrap_or_default(),
            Err(_) => &[],
        }
    }
}

/// CRLF line endings only, no NUL, no line over the limit.
fn lines(message: &[u8]) -> Result<(), Invalid> {
    let mut length = 0;
    let mut bytes = message.iter().peekable();
    while let Some(&b) = bytes.next() {
        match b {
            0 => return Err(invalid("the message holds a NUL octet")),
            b'\r' => {
                if bytes.next_if_eq(&&b'\n').is_none() {
                    return Err(invalid("the message holds a bare CR"));
                }
                length = 0;
            }
            b'\n' => return Err(invalid("the message holds a bare LF: lines end with CRLF")),
            _ => {
                length += 1;
                if length > MAX_LINE {
                    return Err(invalid("a line is longer than 998 octets"));
                }
            }
        }
    }
    Ok(())
}

/// One mailbox and nothing else: `local@domain` or `phrase <local@domain>`, with no
/// group, list or comment, so that no reader can take another address for the author.
fn mailbox(field: &Field<'_>, name: &'static str) -> Result<Sender, Invalid> {
    let bad = || Invalid {
        why: "the field must hold exactly one mailbox, as local@domain or Name <local@domain>",
        field: Some(name),
    };
    let value: String = std::str::from_utf8(field.value())
        .map_err(|_| bad())?
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n'))
        .collect();
    let value = value.trim_matches([' ', '\t']);
    let address = match value.strip_suffix('>') {
        None => value,
        Some(rest) => {
            let mut quoted = false;
            let mut escaped = false;
            let mut open = None;
            for (i, c) in rest.char_indices() {
                if escaped {
                    escaped = false;
                } else if quoted {
                    match c {
                        '\\' => escaped = true,
                        '"' => quoted = false,
                        _ => {}
                    }
                } else if open.is_none() {
                    match c {
                        '"' => quoted = true,
                        '<' => open = Some(i),
                        '>' | '(' | ')' | ',' | ';' | ':' | '@' | '\\' | '[' | ']' => {
                            return Err(bad());
                        }
                        _ => {}
                    }
                }
            }
            let open = open.ok_or_else(bad)?;
            rest.get(open + 1..).ok_or_else(bad)?
        }
    };
    let normalized: EmailAddress = address.parse().map_err(|_| bad())?;
    Ok(Sender {
        written: address.to_owned(),
        address: normalized,
    })
}

/// Check a submitted message and make its two forms. `now` is Unix seconds.
pub(crate) fn check(message: &[u8], now: i64) -> Result<Checked, Invalid> {
    lines(message)?;
    let (fields, body) = split_header(message)
        .map_err(|_| invalid("the header section is malformed or too large"))?;
    if fields.iter().any(|f| {
        f.raw
            .iter()
            .any(|b| !matches!(b, b'\t' | b'\r' | b'\n' | 0x20..=0x7e))
    }) {
        return Err(invalid(
            "header fields must be ASCII without control characters (encode text by RFC 2047)",
        ));
    }
    let count = |name: &str| fields.iter().filter(|f| f.is(name)).count();
    for name in ONCE {
        if count(name) > 1 {
            return Err(Invalid {
                why: "a field that may appear once is repeated",
                field: Some(name),
            });
        }
    }
    if fields.iter().any(|f| {
        f.name
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"Resent-"))
    }) {
        return Err(invalid("Resent- fields are not accepted"));
    }
    let mut authors = fields.iter().filter(|f| f.is("From"));
    let (Some(author), None) = (authors.next(), authors.next()) else {
        return Err(Invalid {
            why: "the message needs exactly one From field",
            field: Some("From"),
        });
    };
    let from = mailbox(author, "From")?;
    let sender = fields
        .iter()
        .find(|f| f.is("Sender"))
        .map(|f| mailbox(f, "Sender"))
        .transpose()?;

    let parsed = MessageParser::new()
        .parse_headers(message)
        .ok_or_else(|| invalid("the message cannot be parsed"))?;
    let recipients = [parsed.to(), parsed.cc(), parsed.bcc()]
        .into_iter()
        .flatten()
        .flat_map(|list| list.mailboxes())
        .map(|m| m.address().unwrap_or_default().to_owned())
        .collect();

    let mut added = String::new();
    if count("Date") == 0 {
        added += &format!("Date: {}\r\n", DateTime::from_timestamp(now).to_rfc822());
    }
    if count("Message-ID") == 0 {
        let id = ObjectId::random().map_err(|_| invalid("no randomness"))?;
        added += &format!("Message-ID: <{id}@{}>\r\n", from.address.domain());
    }
    let build = |keep_bcc: bool| {
        // Sized once, so no copy of the message is left behind by a reallocation.
        let mut out = Zeroizing::new(Vec::with_capacity(added.len() + message.len() + 4));
        out.extend_from_slice(added.as_bytes());
        for field in &fields {
            let server = SERVER_FIELDS.iter().any(|name| field.is(name))
                || field
                    .name
                    .get(..16)
                    .is_some_and(|p| p.eq_ignore_ascii_case(b"X-OpenWorkplace-"));
            if server || (!keep_bcc && field.is("Bcc")) {
                continue;
            }
            out.extend_from_slice(field.raw);
            if !field.raw.ends_with(b"\r\n") {
                out.extend_from_slice(b"\r\n");
            }
        }
        if body.is_empty() {
            out.extend_from_slice(b"\r\n");
        } else {
            out.extend_from_slice(body);
            if !body.ends_with(b"\r\n") {
                out.extend_from_slice(b"\r\n");
            }
        }
        out
    };
    Ok(Checked {
        wire: build(false),
        sent: build(true),
        from,
        sender,
        recipients,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MESSAGE: &str = "From: Ada <Ada@Example.com>\r\nTo: bob@remote.example,\r\n \
        Carol <carol@remote.example>\r\nCc: team: dan@remote.example;\r\n\
        Bcc: eve@remote.example\r\nSubject: hi\r\n\r\nbody\r\n";

    fn checked(m: &str) -> Checked {
        check(m.as_bytes(), 1_795_000_000).unwrap_or_else(|e| panic!("{e:?}: {m:?}"))
    }

    fn refused(m: &str) -> Invalid {
        check(m.as_bytes(), 0).map(|_| ()).unwrap_err()
    }

    fn text(b: &[u8]) -> &str {
        std::str::from_utf8(b).unwrap()
    }

    #[test]
    fn bcc_leaves_the_message_sent_and_stays_in_the_copy() {
        let c = checked(MESSAGE);
        assert_eq!(c.from.address.as_str(), "ada@example.com");
        assert_eq!(c.from.written, "Ada@Example.com");
        assert_eq!(
            c.recipients,
            [
                "bob@remote.example",
                "carol@remote.example",
                "dan@remote.example",
                "eve@remote.example"
            ]
        );
        let wire = text(&c.wire);
        assert!(!wire.contains("eve@") && !wire.contains("Bcc"));
        assert!(text(&c.sent).contains("Bcc: eve@remote.example\r\n"));
        for form in [wire, text(&c.sent)] {
            assert!(form.contains("Date: "));
            assert!(form.contains("Message-ID: <"));
            assert!(form.contains("@example.com>\r\n"));
            assert!(form.ends_with("\r\n\r\nbody\r\n"));
        }
        assert!(text(c.headers()).ends_with("Subject: hi\r\n"));
        // The copy and the message sent carry one Message-ID.
        let id = |s: &str| {
            s.lines()
                .find(|l| l.starts_with("Message-ID"))
                .map(str::to_owned)
        };
        assert_eq!(id(wire), id(text(&c.sent)));
    }

    #[test]
    fn a_folded_bcc_goes_whole_and_given_ids_and_dates_stay() {
        let c = checked(
            "From: a@example.com\r\nbcc : x@remote.example,\r\n y@remote.example\r\n\
             Date: Fri, 27 Nov 2026 10:00:00 +0000\r\nMessage-ID: <m@example.com>\r\n\r\n",
        );
        assert_eq!(
            text(&c.wire),
            "From: a@example.com\r\nDate: Fri, 27 Nov 2026 10:00:00 +0000\r\n\
             Message-ID: <m@example.com>\r\n\r\n"
        );
    }

    #[test]
    fn fields_only_a_server_writes_are_removed() {
        let c = checked(
            "Return-Path: <x@evil.example>\r\nReceived: from a by b\r\n\
             DKIM-Signature: v=1\r\nAuthentication-Results: here; dkim=pass\r\n\
             X-openworkplace-Spam: no\r\nDelivered-To: z@example.com\r\n\
             From: a@example.com\r\nX-Other: kept\r\n\r\nx",
        );
        let wire = text(&c.wire);
        for gone in [
            "Return-Path",
            "Received",
            "DKIM",
            "Authentication",
            "Spam",
            "Delivered",
        ] {
            assert!(!wire.contains(gone), "{gone}: {wire}");
        }
        assert!(wire.contains("X-Other: kept") && wire.ends_with("x\r\n"));
    }

    #[test]
    fn line_tricks_and_header_smuggling_are_refused() {
        for bad in [
            "From: a@example.com\nBcc: x@y.example\r\n\r\n",
            "From: a@example.com\r\n\r\nbody\n.\nMAIL FROM:<x@y.example>\r\n",
            "From: a@example.com\r\n\r\nbody\r.\r\n",
            "From: a@example.com\r\n\r\nbo\0dy",
            "From: a@example.com\r\nSubject: caf\u{e9}\r\n\r\n",
            "From: a@example.com\r\nSubject: \u{1b}[2J\r\n\r\n",
            "From: a@example.com\r\nResent-From: b@example.com\r\n\r\n",
            "From: a@example.com\r\nnot a field\r\n\r\n",
            " From: a@example.com\r\n\r\n",
            "From: a@example.com\r\nSubject: a\r\nSubject: b\r\n\r\n",
        ] {
            refused(bad);
        }
        refused(&format!("From: a@example.com\r\n\r\n{}", "x".repeat(999)));
        checked(&format!("From: a@example.com\r\n\r\n{}", "x".repeat(998)));
        // Eight bits are allowed in a body.
        checked("From: a@example.com\r\n\r\ncaf\u{e9}\r\n");
    }

    #[test]
    fn the_author_is_exactly_one_plain_mailbox() {
        for good in [
            "a@example.com",
            "<a@example.com>",
            "Ada Q. Lovelace <a@example.com>",
            "\"Lovelace, <Ada> \\\" @\" <a@example.com>",
            "=?utf-8?q?Ad=C3=A1?= <a@example.com>",
            "Ada\r\n <a@example.com>",
        ] {
            let c = checked(&format!("From: {good}\r\n\r\n"));
            assert_eq!(c.from.address.as_str(), "a@example.com", "{good}");
        }
        for bad in [
            "",
            "Ada",
            "a@example.com, b@example.com",
            "a@example.com <b@example.com>",
            "<a@example.com> <b@example.com>",
            "x <a@example.com>, <b@example.com>",
            "group: a@example.com;",
            "a@example.com (b@evil.example)",
            "(x) <a@example.com>",
            "\"unclosed <a@example.com>",
            "<a@example.com> trailing",
            "< a@example.com >",
            "<@relay.example:a@example.com>",
        ] {
            let e = refused(&format!("From: {bad}\r\n\r\n"));
            assert_eq!(e.field, Some("From"), "{bad:?}");
        }
        assert_eq!(refused("To: a@example.com\r\n\r\n").field, Some("From"));
        let two = "From: a@example.com\r\nfrom: b@example.com\r\n\r\n";
        assert_eq!(refused(two).field, Some("From"));
        let e = refused("From: a@example.com\r\nSender: x, y\r\n\r\n");
        assert_eq!(e.field, Some("Sender"));
    }
}
