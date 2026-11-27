//! Bounces (RFC 3464, in `multipart/report`, RFC 6522): what is returned to a local
//! sender about the recipients of one submission.

use mail_parser::DateTime;
use openworkplace_mail::split_header;
use openworkplace_store::NoticeKind;
use zeroize::Zeroizing;

/// One recipient of a bounce.
pub(crate) struct Recipient {
    /// As written in the envelope.
    pub address: String,
    pub status: String,
    pub code: u16,
    /// The answer's text.
    pub text: String,
    /// The host that gave it; `None` for an answer of this server's own.
    pub mx: Option<String>,
    /// Unix seconds.
    pub last_attempt: Option<i64>,
}

/// A bounce to make.
pub(crate) struct Bounce<'a> {
    pub hostname: &'a str,
    /// The sender it goes to.
    pub to: &'a str,
    pub domain: &'a str,
    pub envelope_id: &'a str,
    pub kind: NoticeKind,
    /// Unix seconds.
    pub now: i64,
    pub arrived: i64,
    pub expires: i64,
    pub recipients: &'a [Recipient],
    /// The header section of the message sent.
    pub original: &'a [u8],
    /// Random, for the boundary and the Message-ID.
    pub random: &'a str,
}

/// Text safe inside one line of a field.
fn line(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c == ' ' || c.is_ascii_graphic() {
                c
            } else {
                '?'
            }
        })
        .take(500)
        .collect()
}

fn date(seconds: i64) -> String {
    DateTime::from_timestamp(seconds).to_rfc822()
}

/// The original's `Message-ID`, if it is one plain `<id>`.
fn message_id(original: &[u8]) -> Option<String> {
    let (fields, _) = split_header(original).ok()?;
    let value = fields.iter().find(|f| f.is("Message-ID"))?.value();
    let value = std::str::from_utf8(value).ok()?.trim();
    (value.starts_with('<')
        && value.ends_with('>')
        && value.len() <= 250
        && value.bytes().all(|b| b.is_ascii_graphic()))
    .then(|| value.to_owned())
}

/// The whole message.
pub(crate) fn build(b: &Bounce<'_>) -> Zeroizing<Vec<u8>> {
    let (subject, opening, action) = match b.kind {
        NoticeKind::Failed => (
            "Undelivered Mail Returned to Sender",
            "Your message could not be delivered to the recipients below. No further attempt \
             will be made.",
            "failed",
        ),
        NoticeKind::Delayed => (
            "Delayed Mail (still being retried)",
            "Your message has not yet been delivered to the recipients below. Delivery is \
             still being tried; you need not send it again.",
            "delayed",
        ),
    };
    let boundary = format!("ow-report-{}", b.random);
    let mut out = vec![
        format!("From: Mail Delivery System <mailer-daemon@{}>", b.domain),
        format!("To: <{}>", b.to),
        format!("Subject: {subject}"),
        format!("Date: {}", date(b.now)),
        format!("Message-ID: <{}@{}>", b.random, b.hostname),
        "Auto-Submitted: auto-replied".to_owned(),
    ];
    if let Some(id) = message_id(b.original) {
        out.push(format!("References: {id}"));
    }
    out.extend([
        "MIME-Version: 1.0".to_owned(),
        "Content-Type: multipart/report; report-type=delivery-status;".to_owned(),
        format!("\tboundary=\"{boundary}\""),
        String::new(),
        format!("--{boundary}"),
        "Content-Type: text/plain; charset=us-ascii".to_owned(),
        String::new(),
        opening.to_owned(),
        String::new(),
    ]);
    for r in b.recipients {
        out.push(line(&format!(
            "<{}>: {} {} {}",
            r.address, r.code, r.status, r.text
        )));
    }
    out.extend([
        String::new(),
        format!("--{boundary}"),
        "Content-Type: message/delivery-status".to_owned(),
        String::new(),
        format!("Reporting-MTA: dns; {}", b.hostname),
        format!("Original-Envelope-Id: {}", b.envelope_id),
        format!("Arrival-Date: {}", date(b.arrived)),
    ]);
    for r in b.recipients {
        out.extend([
            String::new(),
            format!("Final-Recipient: rfc822; {}", r.address),
            format!("Action: {action}"),
            format!("Status: {}", line(&r.status)),
        ]);
        if let Some(mx) = &r.mx {
            out.push(format!("Remote-MTA: dns; {}", line(mx)));
            out.push(line(&format!(
                "Diagnostic-Code: smtp; {} {} {}",
                r.code, r.status, r.text
            )));
        }
        if let Some(at) = r.last_attempt {
            out.push(format!("Last-Attempt-Date: {}", date(at)));
        }
        if b.kind == NoticeKind::Delayed {
            out.push(format!("Will-Retry-Until: {}", date(b.expires)));
        }
    }
    out.extend([
        String::new(),
        format!("--{boundary}"),
        "Content-Type: text/rfc822-headers".to_owned(),
        String::new(),
        String::new(),
    ]);
    let head = Zeroizing::new(out.join("\r\n"));
    let tail = format!("\r\n--{boundary}--\r\n");
    let mut message = Zeroizing::new(Vec::with_capacity(
        head.len() + b.original.len() + tail.len(),
    ));
    message.extend_from_slice(head.as_bytes());
    message.extend_from_slice(b.original);
    message.extend_from_slice(tail.as_bytes());
    message
}

#[cfg(test)]
mod tests {
    use mail_parser::MessageParser;

    use super::*;

    #[test]
    fn a_bounce_is_a_report_of_three_parts() {
        let recipients = [Recipient {
            address: "bob@remote.example".into(),
            status: "5.1.1".into(),
            code: 550,
            text: "no such\r\nBcc: x@y.example \u{1b}".into(),
            mx: Some("mx.remote.example".into()),
            last_attempt: Some(0),
        }];
        for (kind, action) in [
            (NoticeKind::Failed, "failed"),
            (NoticeKind::Delayed, "delayed"),
        ] {
            let message = build(&Bounce {
                hostname: "mx.example.net",
                to: "ada@example.com",
                domain: "example.com",
                envelope_id: "sabc",
                kind,
                now: 1_795_000_000,
                arrived: 1_794_000_000,
                expires: 1_795_400_000,
                recipients: &recipients,
                original: b"Subject: hello\r\nMessage-ID: <m@example.com>\r\n",
                random: "r1",
            });
            let text = std::str::from_utf8(&message).unwrap();
            assert!(
                !text.contains("\nBcc:") && !text.contains('\u{1b}'),
                "{text}"
            );
            assert!(text.contains(&format!("Action: {action}\r\n")));
            assert!(text.contains("Status: 5.1.1\r\n"));
            assert!(text.contains("Final-Recipient: rfc822; bob@remote.example\r\n"));
            assert!(text.contains("Diagnostic-Code: smtp; 550 5.1.1 no such"));
            assert!(text.contains("References: <m@example.com>\r\n"));
            assert!(text.contains("From: Mail Delivery System <mailer-daemon@example.com>"));
            assert!(text.contains("Auto-Submitted: auto-replied\r\n"));
            assert_eq!(
                text.contains("Will-Retry-Until"),
                kind == NoticeKind::Delayed
            );
            assert!(!text.replace("\r\n", "").contains(['\r', '\n']));
            let parsed = MessageParser::new().parse(message.as_slice()).unwrap();
            let kinds: Vec<_> = parsed
                .parts()
                .map(|p| {
                    p.content_type()
                        .map(|t| format!("{}/{}", t.ctype(), t.subtype().unwrap_or_default()))
                })
                .collect();
            assert!(
                kinds.contains(&Some("multipart/report".into())),
                "{kinds:?}"
            );
        }
    }
}
