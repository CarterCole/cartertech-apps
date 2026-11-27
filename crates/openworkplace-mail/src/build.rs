//! The sealed records, built from the raw message with `mail-parser`.

use mail_parser::{Encoding, Message, MessageParser, MessagePart, PartKind, preview_html};
use openworkplace_types::BlobId;
use openworkplace_types::mail::{
    Address, Arrival, Attachment, Document, MAX_PART_DEPTH, Part, Summary, VERSION, flags,
    pack_auth,
};
use serde_bytes::ByteBuf;
use sha2::{Digest, Sha256};

use crate::auth::AuthReport;
use crate::headers;

/// Raise this when a change to this file should make clients re-derive documents.
const PARSER_BUILD: u32 = 1;
const MAX_PARTS: u32 = 1000;
/// Fields almost never shown, left in the raw message only (`storage.md` section 4.7).
const TRIMMED: [&str; 5] = [
    "arc-seal",
    "arc-message-signature",
    "arc-authentication-results",
    "dkim-signature",
    "x-google-dkim-signature",
];

pub(crate) fn parse(raw: &[u8]) -> Option<Message<'_>> {
    MessageParser::new()
        .max_depth(MAX_PART_DEPTH as _)
        .max_parts(MAX_PARTS as _)
        .parse(raw)
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// The header section of `[start, body)` without its blank line, and without trimmed
/// fields, whose names go to `omitted`.
fn header_bytes(raw: &[u8], start: u64, body: u64, omitted: &mut Vec<String>) -> Vec<u8> {
    let section = raw.get(start as usize..body as usize).unwrap_or_default();
    // A section the strict splitter refuses (only possible in a nested part) is kept
    // as it is.
    match headers::split(section) {
        Ok((fields, _)) => {
            let mut kept = Vec::with_capacity(section.len());
            for field in fields {
                match TRIMMED.iter().find(|name| field.is(name)) {
                    Some(name) => {
                        if !omitted.iter().any(|o| o == name) {
                            omitted.push((*name).to_owned());
                        }
                    }
                    None => kept.extend_from_slice(field.raw),
                }
            }
            kept
        }
        Err(_) => section.strip_suffix(b"\r\n").unwrap_or(section).to_vec(),
    }
}

struct Walk<'a> {
    raw: &'a [u8],
    omitted: Vec<String>,
    problems: bool,
}

impl Walk<'_> {
    fn part(&mut self, p: MessagePart<'_>, depth: usize) -> Part {
        let end = u64::from(p.offset_end()).min(self.raw.len() as u64);
        let body = u64::from(p.offset_body()).min(end);
        let start = u64::from(p.offset_header()).min(body);
        let content_type = p.content_type();
        let media_type = content_type.as_ref().map_or_else(
            || "text/plain".to_owned(),
            |t| {
                lower(&format!(
                    "{}/{}",
                    t.ctype(),
                    t.subtype().unwrap_or_default()
                ))
            },
        );
        let text = media_type.starts_with("text/");
        self.problems |= p.has_problems();
        let mut out = Part {
            header_start: start,
            headers: ByteBuf::from(header_bytes(self.raw, start, body, &mut self.omitted)),
            body_start: body,
            body_end: end,
            charset: content_type
                .as_ref()
                .and_then(|t| t.attribute("charset"))
                .map(lower)
                .or_else(|| text.then(|| "us-ascii".to_owned())),
            media_type,
            name: p.attachment_name().map(str::to_owned),
            disposition: p.content_disposition().map(|d| lower(d.ctype())),
            cid: p.content_id().map(str::to_owned),
            language: p
                .content_language()
                .map(|l| l.iter().map(str::to_owned).collect()),
            location: p.content_location().map(str::to_owned),
            ..Default::default()
        };
        if p.is_multipart() {
            if depth < MAX_PART_DEPTH {
                out.sub_parts = Some(p.children().map(|c| self.part(c, depth + 1)).collect());
            }
            return out;
        }
        out.encoding = Some(if !p.has_known_transfer_encoding() {
            4
        } else {
            match p.encoding() {
                Encoding::None => 0,
                Encoding::QuotedPrintable => 1,
                Encoding::Base64 => 2,
            }
        });
        let decoded = p.decoded();
        out.size = Some(decoded.len() as u64);
        out.sha256 = Some(ByteBuf::from(Sha256::digest(&decoded).to_vec()));
        out.lines = text.then(|| decoded.iter().filter(|b| **b == b'\n').count() as u64);
        out
    }
}

pub(crate) fn document(
    message: &Message<'_>,
    raw: &[u8],
    blob: BlobId,
    received_at: i64,
    arrival: Arrival,
) -> Document {
    let mut walk = Walk {
        raw,
        omitted: Vec::new(),
        problems: false,
    };
    let root = walk.part(message.root_part(), 0);
    let mut bits = 0;
    if !raw.is_ascii() {
        bits |= flags::EIGHT_BIT;
    }
    let header_section = raw
        .get(root.header_start as usize..root.body_start as usize)
        .unwrap_or_default();
    if !header_section.is_ascii() {
        bits |= flags::SMTPUTF8;
    }
    if header_section.len() > 64 << 10 {
        bits |= flags::LARGE_HEADER;
    }
    if walk.problems {
        bits |= flags::MALFORMED_MIME;
    }
    Document {
        v: VERSION,
        parser: PARSER_BUILD,
        blob: blob.cid(),
        size: raw.len() as u64,
        received_at,
        arrival: Some(arrival),
        root,
        headers_omitted: walk.omitted,
        flags: (bits != 0).then_some(bits),
    }
}

fn address(m: mail_parser::Mailbox<'_>) -> Address {
    Address(
        m.name().unwrap_or_default().to_owned(),
        m.address().unwrap_or_default().to_owned(),
    )
}

/// At most this many octets of the body are asked for; `Summary::encode` cuts to its
/// own limit.
const PREVIEW: usize = 256;

/// Elements whose text does not run into what follows.
const BLOCKS: [&str; 15] = [
    "address",
    "blockquote",
    "caption",
    "div",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "li",
    "p",
    "td",
    "th",
    "tr",
];

/// `html` with a space before each end tag of a block, which `mail-parser`'s conversion
/// to text needs to keep a heading apart from the paragraph after it. (Not the
/// sanitizer's parser: html5ever logs what it reads, and this runs on the server.)
fn spaced(html: &str) -> String {
    let mut parts = html.split("</");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let name = part
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default();
        if BLOCKS.iter().any(|b| name.eq_ignore_ascii_case(b)) {
            out.push(' ');
        }
        out.push_str("</");
        out.push_str(part);
    }
    out
}

/// The start of the text body.
fn preview(message: &Message<'_>) -> Option<String> {
    let html = message
        .text_body()
        .next()
        .filter(|part| matches!(part.kind(), PartKind::Html))
        .and_then(|part| part.text());
    match html {
        Some(html) => Some(preview_html(&spaced(&html), PREVIEW)),
        None => message.body_preview(PREVIEW).map(|p| p.into_owned()),
    }
}

pub(crate) fn summary(message: &Message<'_>, blob: BlobId, report: &AuthReport) -> Summary {
    let mut s = Summary::new(blob);
    if let Some(from) = message.from() {
        s.from = from.mailboxes().take(2).map(address).collect();
    }
    let mut recipients = 0u32;
    for list in [message.to(), message.cc()].into_iter().flatten() {
        for m in list.mailboxes() {
            recipients = recipients.saturating_add(1);
            if s.to.len() < 3 {
                s.to.push(address(m));
            }
        }
    }
    if let Some(bcc) = message.bcc() {
        recipients = recipients.saturating_add(bcc.mailboxes().count() as u32);
    }
    s.recipients = Some(recipients);
    s.subject = message.subject().map(str::to_owned);
    s.sent_at = message.date().filter(|d| d.is_valid()).map(|d| {
        let offset = i32::from(d.tz_hour) * 60 + i32::from(d.tz_minute);
        (
            d.to_timestamp(),
            if d.tz_before_gmt { -offset } else { offset },
        )
    });
    s.preview = preview(message);
    s.attachments = message
        .attachments()
        .take(6)
        .map(|a| {
            Attachment(
                a.attachment_name().unwrap_or_default().to_owned(),
                a.content_type().map_or_else(
                    || "application/octet-stream".to_owned(),
                    |t| {
                        lower(&format!(
                            "{}/{}",
                            t.ctype(),
                            t.subtype().unwrap_or_default()
                        ))
                    },
                ),
                a.decoded_len() as u64,
            )
        })
        .collect();
    s.auth = Some(pack_auth(
        report.dmarc,
        report.best_dkim(),
        report.spf,
        Default::default(),
    ));
    s.list_id = message
        .headers()
        .get("List-ID")
        .map(|h| String::from_utf8_lossy(h.raw_value()).trim().to_owned());
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_of_an_html_message_keeps_its_blocks_apart() {
        let raw = b"Content-Type: text/html\r\n\r\n<h1>Quarterly report</h1><p>The \
            numbers</p><div>are in.</div>\r\n";
        let message = parse(raw).unwrap();
        let text = preview(&message).unwrap();
        let words: Vec<_> = text.split_whitespace().collect();
        assert_eq!(words.join(" "), "Quarterly report The numbers are in.");
        // Inline markup does not split a word.
        let inline = parse(b"Content-Type: text/html\r\n\r\n<p><b>Hel</b>lo</p>\r\n").unwrap();
        assert_eq!(preview(&inline).unwrap().trim(), "Hello");
        let plain = parse(b"Subject: s\r\n\r\nplain text\r\n").unwrap();
        assert!(preview(&plain).unwrap().starts_with("plain text"));
    }
}
