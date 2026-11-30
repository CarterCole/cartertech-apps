//! Writing an RFC 5322 message in the browser, as `docs/web-api.md`, "The message", asks.
//!
//! Nothing a person types, and nothing taken from a received message, can add a header
//! field or an envelope recipient: an address is a [`Recipient`], which only exists once
//! checked; names and the subject lose every control character and are written as atoms,
//! a quoted string or RFC 2047 encoded words; message identifiers that are not plain are
//! left out; and the body is after the blank line, in 7bit or quoted-printable.

use std::sync::Arc;

use data_encoding::BASE64;
use openworkplace_types::files::shown_name;
use openworkplace_types::meta::ObjectWrap;
use openworkplace_types::{EmailAddress, ObjectId};

/// The longest line this module writes in a header section, where it can fold.
const FOLD: usize = 76;
/// The most octets of text in one encoded word: with `=?utf-8?B?` and `?=` it stays
/// within the 75 characters of RFC 2047.
const WORD: usize = 39;
/// A longer ASCII word of a subject, or name, is written as encoded words.
const PLAIN_WORD: usize = 64;
/// The most identifiers `References` carries: the first and the newest.
const MAX_REFERENCES: usize = 20;
/// What parts of a message with attachments are apart at. `=_` appears in no
/// quoted-printable or base64 line, so no part can hold it.
const BOUNDARY: &str = "=_openworkplace_part";
/// The most characters of a file's name in one line of a header.
const NAME_PIECE: usize = 52;

/// A checked mailbox: a display name without controls, and an address the server takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    name: String,
    address: String,
}

/// Sender-controlled or typed text for one header field: controls (line breaks among
/// them) become spaces, marks that reorder text go, and spaces are single.
pub fn clean(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|&c| !reorders(c))
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A character that changes the order the text around it is shown in.
pub(crate) fn reorders(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

impl Recipient {
    /// A mailbox of `name` (may be empty) and `address`, if the address is one the
    /// server sends to: an ASCII dot-atom local part at a domain name with a dot.
    /// A domain in other letters is written as its A-labels (RFC 5891).
    pub fn new(name: &str, address: &str) -> Option<Recipient> {
        let (local, domain) = address.rsplit_once('@')?;
        if address.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return None;
        }
        let domain = if domain.is_ascii() {
            domain.to_owned()
        } else {
            idna::domain_to_ascii(domain).ok()?
        };
        EmailAddress::new(local, &domain).ok()?;
        let (_, last) = domain.rsplit_once('.')?;
        if last.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(Recipient {
            name: clean(name),
            address: format!("{local}@{domain}"),
        })
    }

    /// The display name, empty if there is none.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The address, ASCII.
    pub fn address(&self) -> &str {
        &self.address
    }
}

/// A mailbox as a person types it in a recipient field. What [`parse_list`] reads back.
pub fn written(name: &str, address: &str) -> String {
    let name = clean(name);
    if name.is_empty() {
        return address.to_owned();
    }
    if name.contains([',', ';', '<', '>', '"', '\\', '@']) {
        let name = name.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{name}\" <{address}>")
    } else {
        format!("{name} <{address}>")
    }
}

/// The entries of a recipient field, apart at commas and semicolons outside quotes and
/// angle brackets.
fn entries(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut quoted, mut escaped, mut angle) = (0, false, false, false);
    for (i, c) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' if !angle => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' | ';' if !quoted && !angle => {
                out.extend(text.get(start..i));
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.extend(text.get(start..));
    out.into_iter()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .collect()
}

/// A quoted string's content, if `text` is one whole quoted string.
fn unquoted(text: &str) -> Option<String> {
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for c in inner.chars() {
        if !escaped && c == '\\' {
            escaped = true;
            continue;
        }
        if !escaped && c == '"' {
            return None;
        }
        escaped = false;
        out.push(c);
    }
    (!escaped).then_some(out)
}

fn entry(text: &str) -> Option<Recipient> {
    if text.chars().any(|c| c.is_control() && c != '\t') {
        return None;
    }
    let Some(rest) = text.strip_suffix('>') else {
        return Recipient::new("", text);
    };
    let (name, address) = rest.rsplit_once('<')?;
    let name = name.trim();
    let name = if name.starts_with('"') {
        unquoted(name)?
    } else if name.contains(['<', '>']) {
        return None;
    } else {
        name.to_owned()
    };
    Recipient::new(&name, address.trim())
}

/// Every mailbox of a recipient field (`a@example.com, Name <b@example.com>`).
///
/// # Errors
///
/// The first entry that is not one, as typed.
pub fn parse_list(text: &str) -> Result<Vec<Recipient>, String> {
    entries(text)
        .into_iter()
        .map(|e| entry(e).ok_or_else(|| clean(e)))
        .collect()
}

/// Where the sealed copy of a draft's attachment is on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// The sealed object.
    pub object: ObjectId,
    /// The wraps of its key, until a save of the draft has carried them.
    pub wraps: Vec<ObjectWrap>,
}

/// A file a message carries: one received, or one being attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attached {
    /// Its name, safe to show and to save as.
    pub name: String,
    /// `type/subtype`.
    pub media_type: String,
    /// Its exact length.
    pub size: u64,
    /// Its bytes; none if this browser cannot open the saved copy.
    pub data: Option<Arc<Vec<u8>>>,
    /// Its saved copy, once it has one.
    pub stored: Option<Stored>,
}

/// A media type that may be written in a header as it is. A part that holds parts or a
/// message may not be encoded (RFC 2046 section 5), so those go as plain bytes.
fn media_type(text: &str) -> String {
    let token = |t: &str| {
        !t.is_empty()
            && t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b))
    };
    let lower = text.to_ascii_lowercase();
    match lower.split_once('/') {
        Some((main, sub))
            if lower.len() <= 127
                && token(main)
                && token(sub)
                && main != "multipart"
                && main != "message" =>
        {
            lower
        }
        _ => "application/octet-stream".to_owned(),
    }
}

impl Attached {
    /// A file with its bytes, under a name and type cleaned of what neither may hold.
    pub fn new(name: &str, kind: &str, data: Vec<u8>) -> Attached {
        let name = if name.trim().is_empty() {
            "attachment"
        } else {
            name
        };
        Attached {
            name: shown_name(name),
            media_type: media_type(kind),
            size: data.len() as u64,
            data: Some(Arc::new(data)),
            stored: None,
        }
    }
}

/// `Content-Disposition` for a file called `name`: a quoted string if that says it,
/// otherwise RFC 2231's encoding, in pieces that fit a line.
fn disposition(name: &str, out: &mut String) {
    out.push_str("Content-Disposition: attachment;\r\n");
    let quoted = name.len() <= NAME_PIECE
        && !name.contains("=?")
        && name
            .bytes()
            .all(|b| (b.is_ascii_graphic() && b != b'"' && b != b'\\') || b == b' ');
    if quoted {
        out.push_str(&format!(" filename=\"{name}\"\r\n"));
        return;
    }
    let mut pieces = vec![String::new()];
    for b in name.bytes() {
        let encoded = if b.is_ascii_alphanumeric() || b"-._".contains(&b) {
            char::from(b).to_string()
        } else {
            format!("%{b:02X}")
        };
        match pieces.last_mut() {
            Some(piece) if piece.len() + encoded.len() <= NAME_PIECE => piece.push_str(&encoded),
            _ => pieces.push(encoded),
        }
    }
    let count = pieces.len();
    for (i, piece) in pieces.into_iter().enumerate() {
        let charset = if i == 0 { "utf-8''" } else { "" };
        let end = if i + 1 < count { ";" } else { "" };
        out.push_str(&format!(" filename*{i}*={charset}{piece}{end}\r\n"));
    }
}

/// One attached file as a part, after its boundary.
fn part(file: &Attached, data: &[u8], out: &mut String) {
    out.push_str(&format!(
        "\r\n--{BOUNDARY}\r\nContent-Type: {}\r\n",
        media_type(&file.media_type)
    ));
    disposition(&shown_name(&file.name), out);
    out.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
    // 57 octets make a line of 76.
    for (i, line) in data.chunks(57).enumerate() {
        if i > 0 {
            out.push_str("\r\n");
        }
        BASE64.encode_append(line, out);
    }
}

/// What a message says.
#[derive(Debug, Clone)]
pub struct Message<'a> {
    /// The author.
    pub from: &'a Recipient,
    /// `Sender`: who sends on behalf of `from`.
    pub sender: Option<&'a Recipient>,
    /// `To`.
    pub to: &'a [Recipient],
    /// `Cc`.
    pub cc: &'a [Recipient],
    /// `Bcc`: the server removes it from what is sent and keeps it in the Sent copy.
    pub bcc: &'a [Recipient],
    /// The subject, any text.
    pub subject: &'a str,
    /// The identifier replied to, without angle brackets.
    pub in_reply_to: Option<&'a str>,
    /// The thread's identifiers, oldest first, without angle brackets.
    pub references: &'a [String],
    /// Plain text, any line endings.
    pub body: &'a str,
    /// The files it carries; one without its bytes is left out.
    pub attachments: &'a [Attached],
}

/// Whether `id` can stand between angle brackets in a header field.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 250
        && id
            .bytes()
            .all(|b| b.is_ascii_graphic() && b != b'<' && b != b'>')
}

/// One header field, folded between the tokens it is given.
struct Field {
    out: String,
    column: usize,
    empty: bool,
}

impl Field {
    fn new(name: &str) -> Field {
        Field {
            out: format!("{name}:"),
            column: name.len() + 1,
            empty: true,
        }
    }

    /// A space and `token`, on a new line if it would pass the fold.
    fn push(&mut self, token: &str) {
        if !self.empty && self.column + 1 + token.len() > FOLD {
            self.out.push_str("\r\n");
            self.column = 0;
        }
        self.out.push(' ');
        self.out.push_str(token);
        self.column += 1 + token.len();
        self.empty = false;
    }

    /// A suffix of the last token.
    fn glue(&mut self, text: &str) {
        self.out.push_str(text);
        self.column += text.len();
    }

    fn end(self, message: &mut String) {
        message.push_str(&self.out);
        message.push_str("\r\n");
    }
}

/// `text` as RFC 2047 encoded words, split between characters.
fn encoded_words(text: &str) -> Vec<String> {
    let word = |s: &str| format!("=?utf-8?B?{}?=", BASE64.encode(s.as_bytes()));
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if i + c.len_utf8() - start > WORD {
            out.extend(text.get(start..i).map(word));
            start = i;
        }
    }
    out.extend(text.get(start..).filter(|s| !s.is_empty()).map(word));
    out
}

/// Whether cleaned text may stand in a header as it is.
fn plain(text: &str) -> bool {
    text.is_ascii() && !text.contains("=?") && text.split(' ').all(|w| w.len() <= PLAIN_WORD)
}

/// RFC 5322 `atext`.
fn atom(word: &str) -> bool {
    !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&b))
}

/// The tokens of a mailbox's display name.
fn phrase(name: &str) -> Vec<String> {
    if plain(name) && name.split(' ').all(atom) {
        name.split(' ').map(str::to_owned).collect()
    } else if name.is_ascii() && !name.contains("=?") && name.len() <= PLAIN_WORD {
        let name = name.replace('\\', "\\\\").replace('"', "\\\"");
        vec![format!("\"{name}\"")]
    } else {
        encoded_words(name)
    }
}

/// A field of mailboxes.
fn mailboxes(message: &mut String, name: &str, list: &[Recipient]) {
    if list.is_empty() {
        return;
    }
    let mut field = Field::new(name);
    for (i, mailbox) in list.iter().enumerate() {
        if mailbox.name.is_empty() {
            field.push(&mailbox.address);
        } else {
            for token in phrase(&mailbox.name) {
                field.push(&token);
            }
            field.push(&format!("<{}>", mailbox.address));
        }
        if i + 1 < list.len() {
            field.glue(",");
        }
    }
    field.end(message);
}

fn subject(message: &mut String, text: &str) {
    let text = clean(text);
    if text.is_empty() {
        return;
    }
    let mut field = Field::new("Subject");
    if plain(&text) {
        for word in text.split(' ') {
            field.push(word);
        }
    } else {
        for word in encoded_words(&text) {
            field.push(&word);
        }
    }
    field.end(message);
}

/// The body's lines, with no control characters but the tab.
fn body_lines(body: &str) -> Vec<String> {
    let body = body.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<String> = body
        .split('\n')
        .map(|l| {
            l.chars()
                .filter(|&c| c == '\t' || !c.is_control())
                .collect()
        })
        .collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// One line in quoted-printable (RFC 2045 section 6.7), with its soft line breaks.
fn quoted_printable(line: &str, out: &mut String) {
    let mut column = 0;
    let last = line.len().saturating_sub(1);
    for (i, b) in line.bytes().enumerate() {
        // A space or tab at the end of a line would be lost.
        let literal = match b {
            b'=' => false,
            b' ' | b'\t' => i != last,
            // A line that begins with one is never "From " to a mailbox file.
            b'F' if column == 0 => false,
            _ => b.is_ascii_graphic(),
        };
        let width = if literal { 1 } else { 3 };
        // Room for the "=" of a soft break.
        if column + width > FOLD - 1 {
            out.push_str("=\r\n");
            column = 0;
        }
        // The break may have put an "F" first.
        if literal && !(b == b'F' && column == 0) {
            out.push(char::from(b));
            column += 1;
        } else {
            out.push_str(&format!("={b:02X}"));
            column += 3;
        }
    }
    out.push_str("\r\n");
}

/// The message, ASCII with CRLF line endings. `Date` and `Message-ID` are the server's to
/// add.
pub fn build(m: &Message<'_>) -> String {
    let mut out = String::new();
    mailboxes(&mut out, "From", std::slice::from_ref(m.from));
    if let Some(sender) = m.sender {
        mailboxes(&mut out, "Sender", std::slice::from_ref(sender));
    }
    mailboxes(&mut out, "To", m.to);
    mailboxes(&mut out, "Cc", m.cc);
    mailboxes(&mut out, "Bcc", m.bcc);
    subject(&mut out, m.subject);
    if let Some(id) = m.in_reply_to.filter(|id| plain_id(id)) {
        let mut field = Field::new("In-Reply-To");
        field.push(&format!("<{id}>"));
        field.end(&mut out);
    }
    let ids: Vec<&String> = m.references.iter().filter(|id| plain_id(id)).collect();
    if !ids.is_empty() {
        let mut field = Field::new("References");
        let skipped = ids.len().saturating_sub(MAX_REFERENCES);
        for (i, id) in ids.iter().enumerate() {
            // The first, then the newest.
            if i == 0 || i > skipped {
                field.push(&format!("<{id}>"));
            }
        }
        field.end(&mut out);
    }
    let lines = body_lines(m.body);
    let mixed = !m.attachments.is_empty();
    // Short ASCII lines go as they are; anything else is quoted-printable, as is the
    // text beside attachments, so that no line of it can be a boundary.
    let seven = !mixed
        && lines
            .iter()
            .all(|l| l.is_ascii() && l.len() <= FOLD && !l.ends_with([' ', '\t']));
    let ascii = lines.iter().all(|l| l.is_ascii());
    out.push_str("MIME-Version: 1.0\r\n");
    if mixed {
        out.push_str(&format!(
            "Content-Type: multipart/mixed;\r\n boundary=\"{BOUNDARY}\"\r\n\r\n\
             --{BOUNDARY}\r\n"
        ));
    }
    out.push_str(if ascii {
        "Content-Type: text/plain; charset=us-ascii\r\n"
    } else {
        "Content-Type: text/plain; charset=utf-8\r\n"
    });
    out.push_str(if seven {
        "Content-Transfer-Encoding: 7bit\r\n\r\n"
    } else {
        "Content-Transfer-Encoding: quoted-printable\r\n\r\n"
    });
    for line in &lines {
        if seven {
            out.push_str(line);
            out.push_str("\r\n");
        } else {
            quoted_printable(line, &mut out);
        }
    }
    if mixed {
        for file in m.attachments {
            if let Some(data) = &file.data {
                part(file, data, &mut out);
            }
        }
        out.push_str(&format!("\r\n--{BOUNDARY}--\r\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use mail_parser::MessageParser;
    use proptest::prelude::*;

    use super::*;

    fn who(name: &str, address: &str) -> Recipient {
        Recipient::new(name, address).unwrap()
    }

    fn simple<'a>(from: &'a Recipient, to: &'a [Recipient]) -> Message<'a> {
        Message {
            from,
            sender: None,
            to,
            cc: &[],
            bcc: &[],
            subject: "hello",
            in_reply_to: None,
            references: &[],
            body: "hi",
            attachments: &[],
        }
    }

    #[test]
    fn attached_files_arrive_as_they_were() {
        let from = who("", "a@example.com");
        let to = [who("", "b@example.com")];
        let long = format!("{}\u{e9} \"q\".bin", "long name ".repeat(12));
        let files = [
            Attached::new("notes.txt", "text/plain", b"a\r\nb\n".to_vec()),
            Attached::new(&long, "bad type\r\nBcc: x@y.example", (0..=255).collect()),
            Attached::new("inner.eml", "message/rfc822", Vec::new()),
        ];
        let mut m = simple(&from, &to);
        // Text that looks like a boundary stays text.
        m.body = "hi\n--=_openworkplace_part--\nbye";
        m.attachments = &files;
        let built = build(&m);
        well_formed(&built);
        let read = MessageParser::new().parse(built.as_bytes()).unwrap();
        assert!(read.bcc().is_none());
        assert_eq!(
            read.body_text(0).unwrap().replace("\r\n", "\n").trim_end(),
            m.body
        );
        let parts: Vec<_> = read.attachments().collect();
        assert_eq!(parts.len(), files.len());
        for (part, file) in parts.iter().zip(&files) {
            assert_eq!(part.attachment_name(), Some(file.name.as_str()));
            assert_eq!(&*part.decoded(), file.data.as_ref().unwrap().as_slice());
        }
        assert_eq!(files[1].media_type, "application/octet-stream");
        assert_eq!(files[2].media_type, "application/octet-stream");
    }

    /// CRLF only, ASCII, short lines, no control but the tab.
    fn well_formed(message: &str) {
        assert!(message.is_ascii(), "{message:?}");
        assert!(message.ends_with("\r\n"));
        for line in message.split("\r\n") {
            assert!(
                line.bytes()
                    .all(|b| b == b'\t' || (0x20..0x7f).contains(&b)),
                "{line:?}"
            );
        }
        let (head, body) = message.split_once("\r\n\r\n").unwrap();
        for line in head.split("\r\n") {
            assert!(line.len() <= 270, "{line:?}");
            assert!(!line.trim().is_empty(), "{head:?}");
        }
        for line in body.split("\r\n") {
            assert!(line.len() <= FOLD, "{line:?}");
        }
    }

    /// The names of the header fields, as any reader splits them.
    fn fields(message: &str) -> Vec<String> {
        let (head, _) = message.split_once("\r\n\r\n").unwrap();
        head.split("\r\n")
            .filter(|l| !l.starts_with([' ', '\t']))
            .map(|l| l.split_once(':').unwrap().0.to_owned())
            .collect()
    }

    #[test]
    fn a_plain_message_is_written_plainly() {
        let from = who("", "ada@example.com");
        let to = [
            who("Bob Smith", "bob@example.com"),
            who("", "c@example.com"),
        ];
        let message = build(&simple(&from, &to));
        assert_eq!(
            message,
            "From: ada@example.com\r\nTo: Bob Smith <bob@example.com>, c@example.com\r\n\
             Subject: hello\r\nMIME-Version: 1.0\r\n\
             Content-Type: text/plain; charset=us-ascii\r\n\
             Content-Transfer-Encoding: 7bit\r\n\r\nhi\r\n"
        );
        well_formed(&message);
    }

    #[test]
    fn other_letters_are_encoded_and_read_back() {
        let from = who("Ada Łovelace 😀", "ada@example.com");
        let long = "Grüße ".repeat(40) + "end";
        let to = [
            who(&long, "bob@bücher.example"),
            who("Smith, \"Bob\" \\ <x@y.example>", "s@example.com"),
            who("=?utf-8?q?not_decoded?=", "t@example.com"),
        ];
        let body = format!(
            "Grüße 😀 = equals \nFrom here\n.\n{}\ntrailing\t \n\nlast",
            "ü".repeat(500)
        );
        let message = build(&Message {
            subject: &long,
            body: &body,
            bcc: &to[2..],
            ..simple(&from, &to)
        });
        well_formed(&message);
        assert!(message.contains("bob@xn--bcher-kva.example"));
        assert!(!message.contains("\r\nFrom here"));
        for line in message.split("\r\n").filter(|l| l.contains("=?utf-8?B?")) {
            assert!(line.len() <= FOLD + 4, "{line}");
        }
        let parsed = MessageParser::new().parse(message.as_bytes()).unwrap();
        assert_eq!(parsed.subject().unwrap(), clean(&long));
        let read: Vec<_> = parsed
            .to()
            .unwrap()
            .mailboxes()
            .map(|m| {
                (
                    m.name().unwrap().to_owned(),
                    m.address().unwrap().to_owned(),
                )
            })
            .collect();
        let sent: Vec<_> = to
            .iter()
            .map(|r| (r.name.clone(), r.address.clone()))
            .collect();
        assert_eq!(read, sent);
        let author = parsed.from().unwrap().mailboxes().next().unwrap();
        assert_eq!(author.name().unwrap(), "Ada Łovelace 😀");
        let text = parsed.body_text(0).unwrap().replace("\r\n", "\n");
        assert_eq!(text.trim_end_matches('\n'), body);
    }

    #[test]
    fn nothing_typed_or_received_adds_a_field_or_a_recipient() {
        let evil = "x\r\nBcc: eve@evil.example\r\n\r\nbody";
        let from = who(evil, "ada@example.com");
        let to = [who(evil, "bob@example.com")];
        let references = vec![
            "good@example.com".to_owned(),
            "a>\r\nBcc: eve@evil.example".to_owned(),
            "two words".to_owned(),
        ];
        let message = build(&Message {
            subject: evil,
            in_reply_to: Some("x\r\nBcc: eve@evil.example"),
            references: &references,
            body: "\r.\r\nbare\rreturns\0",
            ..simple(&from, &to)
        });
        well_formed(&message);
        assert_eq!(
            fields(&message),
            [
                "From",
                "To",
                "Subject",
                "References",
                "MIME-Version",
                "Content-Type",
                "Content-Transfer-Encoding"
            ]
        );
        assert!(message.contains("References: <good@example.com>\r\n"));
        let parsed = MessageParser::new().parse(message.as_bytes()).unwrap();
        assert!(parsed.bcc().is_none());
        assert_eq!(parsed.to().unwrap().mailboxes().count(), 1);
        for bad in [
            "a@example.com\r\nBcc: e@evil.example",
            "a@example.com>, <e@evil.example",
            "a b@example.com",
            "a@localhost",
            "a@127.0.0.1",
            "a@[127.0.0.1]",
            "é@example.com",
            "\"a\"@example.com",
            "a@exa mple.com",
            "a@example.com.",
        ] {
            assert!(Recipient::new("", bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn a_reply_carries_its_thread() {
        let from = who("", "ada@example.com");
        let to = [who("", "bob@example.com")];
        let references: Vec<String> = (0..60).map(|i| format!("{i}@example.com")).collect();
        let message = build(&Message {
            in_reply_to: Some("59@example.com"),
            references: &references,
            ..simple(&from, &to)
        });
        well_formed(&message);
        let parsed = MessageParser::new().parse(message.as_bytes()).unwrap();
        let read: Vec<_> = parsed.references().unwrap().iter().collect();
        assert_eq!(read.len(), MAX_REFERENCES);
        assert_eq!(read.first(), Some(&"0@example.com"));
        assert_eq!(read.last(), Some(&"59@example.com"));
        assert!(message.contains("In-Reply-To: <59@example.com>\r\n"));
    }

    #[test]
    fn recipient_fields_are_read_and_written_back() {
        let list = parse_list(
            " a@example.com, Bob B <b@example.com>;\"Smith, \\\"C\\\"\" <c@example.com>,, <d@example.com>",
        )
        .unwrap();
        let read: Vec<_> = list.iter().map(|r| (r.name(), r.address())).collect();
        assert_eq!(
            read,
            [
                ("", "a@example.com"),
                ("Bob B", "b@example.com"),
                ("Smith, \"C\"", "c@example.com"),
                ("", "d@example.com"),
            ]
        );
        let back: Vec<String> = list.iter().map(|r| written(&r.name, &r.address)).collect();
        assert_eq!(parse_list(&back.join(", ")).unwrap(), list);
        assert_eq!(parse_list("").unwrap(), []);
        for bad in [
            "bob",
            "a@example.com b@example.com",
            "Bob <b@example.com> x",
            "<a@example.com> <b@example.com>",
            "\"open <a@example.com>",
            "a@example.com\nb@example.com",
        ] {
            assert!(parse_list(bad).is_err(), "{bad:?}");
        }
        assert_eq!(parse_list("a@example.com, oops").unwrap_err(), "oops");
    }

    proptest! {
        #[test]
        fn any_text_gives_a_well_formed_message_that_reads_back(
            name in "\\PC{0,90}|(?s).{0,40}",
            title in "\\PC{0,200}|(?s).{0,60}",
            body in "(?s).{0,400}",
            id in "(?s).{0,40}",
        ) {
            let from = who(&name, "ada@example.com");
            let to = [who(&title, "bob@example.com"), who(&name, "c@example.com")];
            let references = vec![id.clone()];
            let message = build(&Message {
                subject: &title,
                body: &body,
                in_reply_to: Some(&id),
                references: &references,
                ..simple(&from, &to)
            });
            well_formed(&message);
            for field in fields(&message) {
                prop_assert!([
                    "From", "To", "Subject", "In-Reply-To", "References", "MIME-Version",
                    "Content-Type", "Content-Transfer-Encoding",
                ].contains(&field.as_str()));
            }
            let parsed = MessageParser::new().parse(message.as_bytes()).unwrap();
            let addresses: Vec<_> = parsed.to().unwrap().mailboxes()
                .map(|m| m.address().unwrap().to_owned()).collect();
            prop_assert_eq!(addresses, ["bob@example.com", "c@example.com"]);
            prop_assert_eq!(parsed.subject().unwrap_or_default(), clean(&title));
            let text = parsed.body_text(0).unwrap_or_default().replace("\r\n", "\n");
            let written = body_lines(&body).join("\n");
            prop_assert_eq!(text.trim_end_matches('\n'), written.trim_end_matches('\n'));
        }

        #[test]
        fn a_recipient_field_never_gives_an_unchecked_address(text in "(?s).{0,80}") {
            if let Ok(list) = parse_list(&text) {
                for r in list {
                    prop_assert!(r.address().parse::<EmailAddress>().is_ok());
                    prop_assert!(!r.name().chars().any(char::is_control));
                }
            }
        }
    }
}
