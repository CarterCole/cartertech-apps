//! A whole RFC 5322 message to render trees: every body part through the sanitizer.
//! The command line and the browser both show mail with this.

use mail_parser::{AddressList, MessageParser, PartKind};

use crate::{Document, Options, sanitize_html, sanitize_text};

/// A display name (empty if there is none) and an address (possibly empty).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// The display name.
    pub name: String,
    /// The address.
    pub address: String,
}

/// A file a message carries. All of it is whatever the sender wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    /// Its name, empty if there is none.
    pub name: String,
    /// `type/subtype`, empty if there is none.
    pub media_type: String,
    /// Its bytes, decoded.
    pub data: Vec<u8>,
}

/// What can be shown of a message.
#[derive(Debug)]
pub struct Message {
    /// The authors. Whatever the sender wrote.
    pub from: Vec<Person>,
    /// The To recipients.
    pub to: Vec<Person>,
    /// The Cc recipients.
    pub cc: Vec<Person>,
    /// Where the sender asks for replies.
    pub reply_to: Vec<Person>,
    /// The `Message-ID`, without angle brackets. Whatever the sender wrote.
    pub message_id: Option<String>,
    /// The identifiers of `References`, or of `In-Reply-To` when there is none, as a
    /// reply carries them on (RFC 5322 section 3.6.4). Whatever the sender wrote.
    pub references: Vec<String>,
    /// The files the message carries, inline images among them.
    pub attachments: Vec<Attachment>,
    /// The subject, empty if there is none.
    pub subject: String,
    /// The safe tree of every body part that could be shown, in order.
    pub bodies: Vec<Document>,
    /// Why parts of the message are missing from the view.
    pub notes: Vec<String>,
}

fn people(list: Option<AddressList<'_>>) -> Vec<Person> {
    list.map(|list| {
        list.mailboxes()
            .map(|a| Person {
                name: a.name().unwrap_or_default().to_owned(),
                address: a.address().unwrap_or_default().to_owned(),
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Parse a raw message and sanitize its body: the HTML version, and the text parts that
/// stand in for HTML, falling back to the text version when none of that can be shown.
/// `None` if the bytes are not a message.
pub fn read(raw: &[u8], options: &Options) -> Option<Message> {
    let message = MessageParser::new().parse(raw)?;
    let ids = |list: Option<_>| -> Vec<String> {
        list.map(|list: mail_parser::TextList<'_>| list.iter().map(str::to_owned).collect())
            .unwrap_or_default()
    };
    let mut references = ids(message.references());
    if references.is_empty() {
        // Only a single parent can be carried on.
        references = ids(message.in_reply_to());
        references.truncate(usize::from(references.len() == 1));
    }
    let mut out = Message {
        from: people(message.from()),
        to: people(message.to()),
        cc: people(message.cc()),
        reply_to: people(message.reply_to()),
        message_id: message.message_id().map(str::to_owned),
        references,
        attachments: message
            .attachments()
            .map(|part| Attachment {
                name: part.attachment_name().unwrap_or_default().to_owned(),
                media_type: part
                    .content_type()
                    .map(|t| match t.subtype() {
                        Some(subtype) => format!("{}/{subtype}", t.ctype()),
                        None => t.ctype().to_owned(),
                    })
                    .unwrap_or_default(),
                data: part.decoded().into_owned(),
            })
            .collect(),
        subject: message.subject().unwrap_or_default().to_owned(),
        bodies: Vec::new(),
        notes: Vec::new(),
    };
    for part in message.html_body() {
        let sanitized = match (part.kind(), part.text()) {
            (PartKind::Html, Some(html)) => sanitize_html(&html, options),
            (PartKind::Text, Some(text)) => sanitize_text(&text, options),
            _ => {
                out.notes
                    .push("a part that is not text is not shown".to_owned());
                continue;
            }
        };
        match sanitized {
            Ok(document) => out.bodies.push(document),
            Err(e) => out.notes.push(format!(
                "a body part is not shown ({}); its remote references are not listed",
                e.code()
            )),
        }
    }
    let blank = out.bodies.iter().all(|d| d.text().trim().is_empty());
    if blank && !out.notes.is_empty() {
        for part in message.text_body() {
            if matches!(part.kind(), PartKind::Text)
                && let Some(text) = part.text()
                && let Ok(document) = sanitize_text(&text, options)
            {
                out.bodies.push(document);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const MESSAGE: &str = "From: Ann <ann@sender.example>\r\n\
        To: bob@example.com, \"Cat\" <cat@example.com>\r\n\
        Subject: hello\r\n\
        MIME-Version: 1.0\r\n\
        Content-Type: multipart/alternative; boundary=b\r\n\
        \r\n\
        --b\r\n\
        Content-Type: text/plain\r\n\r\n\
        plain version\r\n\
        --b\r\n\
        Content-Type: text/html; charset=utf-8\r\n\r\n\
        <p>html version</p><img src=\"https://t.example/o.gif\" width=\"1\" height=\"1\">\r\n\
        --b--\r\n";

    #[test]
    fn the_html_version_is_read_with_its_people_and_remote_content() {
        let m = read(MESSAGE.as_bytes(), &Options::default()).unwrap();
        assert_eq!(m.subject, "hello");
        assert_eq!(m.from[0].name, "Ann");
        assert_eq!(m.to.len(), 2);
        assert_eq!(m.to[1].address, "cat@example.com");
        assert!(m.bodies[0].text().contains("html version"));
        assert!(m.bodies[0].remote_refs()[0].tracking_pixel);
    }

    #[test]
    fn attachments_are_read_with_their_bytes() {
        let raw = "From: a@example.com\r\nMIME-Version: 1.0\r\n\
            Content-Type: multipart/mixed; boundary=b\r\n\r\n\
            --b\r\nContent-Type: text/plain\r\n\r\nsee attached\r\n\
            --b\r\nContent-Type: Application/PDF\r\n\
            Content-Disposition: attachment; filename*=utf-8''na%C3%AFve.pdf\r\n\
            Content-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--b--\r\n";
        let m = read(raw.as_bytes(), &Options::default()).unwrap();
        assert_eq!(m.attachments.len(), 1);
        assert_eq!(m.attachments[0].name, "na\u{ef}ve.pdf");
        assert!(
            m.attachments[0]
                .media_type
                .eq_ignore_ascii_case("application/pdf")
        );
        assert_eq!(m.attachments[0].data, b"hello");
        assert!(m.bodies[0].text().contains("see attached"));
    }

    #[test]
    fn what_a_reply_needs_is_read() {
        let raw = "From: a@example.com\r\nCc: c@example.com\r\nReply-To: r@example.com\r\n\
            Message-ID: <3@example.com>\r\nReferences: <1@example.com>\r\n <2@example.com>\r\n\
            In-Reply-To: <2@example.com>\r\n\r\nx";
        let m = read(raw.as_bytes(), &Options::default()).unwrap();
        assert_eq!(m.cc[0].address, "c@example.com");
        assert_eq!(m.reply_to[0].address, "r@example.com");
        assert_eq!(m.message_id.as_deref(), Some("3@example.com"));
        assert_eq!(m.references, ["1@example.com", "2@example.com"]);
        let raw = raw.replace("References:", "X-Gone:");
        let m = read(raw.as_bytes(), &Options::default()).unwrap();
        assert_eq!(m.references, ["2@example.com"]);
    }

    #[test]
    fn an_html_body_that_cannot_be_sanitized_falls_back_to_the_text() {
        let raw = MESSAGE.replace("<p>html version</p>", &"<div>".repeat(5000));
        let m = read(raw.as_bytes(), &Options::default()).unwrap();
        assert!(m.bodies[0].text().contains("plain version"));
        assert!(m.notes.iter().any(|n| n.contains("too_deep")), "{m:?}");
    }
}
