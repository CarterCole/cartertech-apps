//! Opening a message with this browser's keys and making what the page shows of it. The
//! body goes only into [`Reading::frame`], written by the sanitizer.

use openworkplace_sanitizer::message::{self, Person};
use openworkplace_sanitizer::{Options, RemoteRef, TrackerKind, to_html_inert};
use openworkplace_types::AccountId;
use openworkplace_types::open::{self, Parts};
use openworkplace_types::vault::ExchangeKey;

use crate::api::{self, Email};
use crate::compose::Attached;
use crate::draft::{self, Original};

/// Why a message is not shown.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    /// No key of this browser has a wrap.
    #[error(
        "This message cannot be read on this device: it arrived before this browser had a \
         key."
    )]
    NoKey,
    /// A shared mailbox's mail from before this browser's access.
    #[error(
        "Sent before your access: the keys you were given start later than this message. \
         Someone who has them can share that history."
    )]
    BeforeAccess,
    /// No share of the key a shared mailbox's mail was sealed to has arrived.
    #[error(
        "Waiting for the key: a teammate who manages this mailbox, or another browser of \
         yours, has to send it to this browser."
    )]
    Waiting,
    /// What the server gave does not open or does not fit together.
    #[error("This message could not be opened: {0}.")]
    Damaged(String),
}

/// The decrypted part of a list row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowText {
    /// The authors.
    pub from: String,
    /// The subject.
    pub subject: String,
    /// The first To and Cc recipients.
    pub to: String,
    /// The start of the text.
    pub preview: String,
}

/// A remote reference that was not loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    /// The address, as text only.
    pub url: String,
    /// What it was for.
    pub kind: &'static str,
    /// Whether it looks like it only reports that the message was read.
    pub tracking_pixel: bool,
    /// The known tracker it matches, and why it looks like one.
    pub why: String,
}

/// A link of the message. The frame cannot follow it; the person may.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// An `http`, `https` or `mailto` address.
    pub url: String,
    /// The known click tracker it matches.
    pub tracker: Option<&'static str>,
}

/// What the page shows of an opened message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The authors.
    pub from: String,
    /// The To recipients.
    pub to: String,
    /// The Cc recipients.
    pub cc: String,
    /// The subject.
    pub subject: String,
    /// The whole document of the message's frame (`srcdoc`).
    pub frame: String,
    /// Remote content that was not loaded.
    pub blocked: Vec<Blocked>,
    /// Blocked references that are not listed.
    pub omitted: u32,
    /// Links in the body.
    pub links: Vec<Link>,
    /// Why parts are missing.
    pub notes: Vec<String>,
    /// The files it carries, to be saved.
    pub attachments: Vec<Attached>,
    /// What a reply or a forward starts from.
    pub original: Original,
}

/// Sender-controlled text on one line, without controls or the marks that reorder text
/// around them.
pub fn line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect()
}

fn person(name: &str, address: &str) -> String {
    line(&match (name.is_empty(), address.is_empty()) {
        (true, _) => address.to_owned(),
        (false, true) => name.to_owned(),
        (false, false) => format!("{name} <{address}>"),
    })
}

/// Try each key until one has the wraps.
fn with_keys<T>(
    keys: &[ExchangeKey],
    open: impl Fn(&ExchangeKey) -> openworkplace_types::Result<T>,
) -> Result<T, Unreadable> {
    for key in keys {
        match open(key) {
            Ok(opened) => return Ok(opened),
            Err(openworkplace_types::Error::NoWrap) => {}
            Err(e) => return Err(Unreadable::Damaged(e.to_string())),
        }
    }
    Err(Unreadable::NoKey)
}

fn damaged(e: api::Failure) -> Unreadable {
    Unreadable::Damaged(e.to_string())
}

/// Decrypt the summary of a listed email.
pub fn row(account: AccountId, keys: &[ExchangeKey], email: &Email) -> Result<RowText, Unreadable> {
    let wraps = email.wraps().map_err(damaged)?;
    let sealed = &email.sealed.summary;
    let data = api::bytes(&sealed.data).map_err(damaged)?;
    let summary = with_keys(keys, |key| {
        open::summary(
            key,
            account,
            &email.blob_id,
            (sealed.object_id, &data),
            &wraps,
        )
    })?;
    Ok(RowText {
        from: summary
            .from
            .iter()
            .map(|a| person(&a.0, &a.1))
            .collect::<Vec<_>>()
            .join(", "),
        subject: line(summary.subject.as_deref().unwrap_or_default()),
        to: summary
            .to
            .iter()
            .map(|a| person(&a.0, &a.1))
            .collect::<Vec<_>>()
            .join(", "),
        preview: line(summary.preview.as_deref().unwrap_or_default()),
    })
}

fn people(list: &[Person]) -> String {
    list.iter()
        .map(|p| person(&p.name, &p.address))
        .collect::<Vec<_>>()
        .join(", ")
}

fn blocked(r: &RemoteRef) -> Blocked {
    let mut why = Vec::new();
    if let Some(t) = r.tracker {
        let what = match t.kind {
            TrackerKind::Open => "opens",
            TrackerKind::Click => "clicks",
        };
        why.push(format!("tracker: {} ({what})", t.vendor));
    }
    if r.tracking_pixel {
        why.extend(r.signals.iter().map(|s| s.as_str().to_owned()));
    }
    Blocked {
        url: r.url.clone(),
        kind: r.kind.as_str(),
        tracking_pixel: r.tracking_pixel,
        why: why.join(", "),
    }
}

/// The frame's own document around the sanitized fragments. The frame also inherits
/// the page's policy and has an empty `sandbox`; this policy is narrower still.
fn frame(fragments: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         img-src data:; style-src 'unsafe-inline'\">\
         <meta name=\"referrer\" content=\"no-referrer\"><title>Message</title>\
         <style>:root{{color-scheme:light}}html{{background:#fff;color:#1a1a1a}}\
         body{{margin:16px;font:15px/1.5 system-ui,sans-serif;overflow-wrap:anywhere}}\
         img{{max-width:100%}}[data-ow-link]{{color:#1d4ed8;text-decoration:underline}}\
         </style></head><body>{fragments}</body></html>"
    )
}

/// Decrypt a message, whose sealed raw object was downloaded as `raw`, and sanitize it.
pub fn read(
    account: AccountId,
    keys: &[ExchangeKey],
    email: &Email,
    raw: &[u8],
) -> Result<Reading, Unreadable> {
    let wraps = email.wraps().map_err(damaged)?;
    let sealed = &email.sealed;
    let document = api::bytes(&sealed.document.data).map_err(damaged)?;
    let summary = api::bytes(&sealed.summary.data).map_err(damaged)?;
    let parts = Parts {
        account,
        blob: email.blob_id,
        raw: (sealed.raw.object_id, raw),
        document: (sealed.document.object_id, &document),
        summary: (sealed.summary.object_id, &summary),
    };
    let opened = with_keys(keys, |key| open::message(key, &parts, &wraps))?;
    let options = Options {
        recipient: Some(email.delivered_to.clone()),
        ..Options::default()
    };
    let message = message::read(&opened.raw, &options)
        .ok_or_else(|| Unreadable::Damaged("it is not a message".to_owned()))?;
    let attachments: Vec<Attached> = message
        .attachments
        .into_iter()
        .map(|a| Attached::new(&a.name, &a.media_type, a.data))
        .collect();
    let mut reading = Reading {
        from: people(&message.from),
        to: people(&message.to),
        cc: people(&message.cc),
        subject: line(&message.subject),
        frame: String::new(),
        blocked: Vec::new(),
        omitted: 0,
        links: Vec::new(),
        notes: message.notes,
        attachments: attachments.clone(),
        original: Original {
            quote: draft::quote_text(&message.bodies),
            from: message.from,
            reply_to: message.reply_to,
            to: message.to,
            cc: message.cc,
            subject: message.subject,
            message_id: message.message_id,
            references: message.references,
            attachments,
        },
    };
    let mut fragments = String::new();
    for body in &message.bodies {
        fragments.push_str(&to_html_inert(body));
        fragments.push('\n');
        reading
            .blocked
            .extend(body.remote_refs().iter().map(blocked));
        reading.omitted = reading.omitted.saturating_add(body.report().refs_omitted);
        for link in body.links() {
            let link = Link {
                url: link.url.clone(),
                tracker: link.tracker.map(|t| t.vendor),
            };
            if !reading.links.contains(&link) {
                reading.links.push(link);
            }
        }
    }
    // Tracking pixels first.
    reading.blocked.sort_by_key(|b| !b.tracking_pixel);
    reading.frame = frame(&fragments);
    Ok(reading)
}

#[cfg(test)]
mod tests {
    use data_encoding::BASE64URL_NOPAD;
    use openworkplace_types::mail::{Document, Part, Summary, VERSION};
    use openworkplace_types::seal::{PartKind, Sealed, seal};
    use openworkplace_types::vault::hpke::X25519Secret;
    use openworkplace_types::{BlobId, ObjectId};
    use serde_json::json;

    use super::*;

    const RAW: &str = "From: Ann <ann@sender.example>\r\nTo: bob@example.com\r\n\
        Subject: hi \u{202e}there\r\nContent-Type: text/html\r\n\r\n\
        <p>canary</p><a href=\"https://www.example.org/x\">a link</a>\
        <img src=\"https://images.sender.example/b.png\" width=\"500\" height=\"100\">\
        <img src=\"https://pixel.tracker.example/o.gif\" width=\"1\" height=\"1\">\r\n";

    /// A message sealed as the server seals it, in the server's JSON.
    fn delivered(account: AccountId, key: &ExchangeKey) -> (Email, Vec<u8>) {
        let seal =
            |part, plain: &[u8]| -> Sealed { seal(account, part, plain, &[key.public()]).unwrap() };
        let raw = seal(PartKind::Raw, RAW.as_bytes());
        let blob = BlobId::of(&raw.bytes).unwrap();
        let document = Document {
            v: VERSION,
            parser: 1,
            blob: blob.cid(),
            size: RAW.len() as u64,
            received_at: 0,
            arrival: None,
            root: Part::default(),
            headers_omitted: Vec::new(),
            flags: None,
        };
        let document = seal(PartKind::Document, &document.encode().unwrap());
        let mut summary = Summary::new(blob);
        summary.subject = Some("hi".into());
        let summary = seal(PartKind::Summary, &summary.encode().unwrap());
        let b64 = |b: &[u8]| BASE64URL_NOPAD.encode(b);
        let wraps: Vec<_> = [&raw, &document, &summary]
            .iter()
            .flat_map(|s| &s.wraps)
            .map(|w| json!({"objectId": w.object_id, "wrap": b64(&w.wrap)}))
            .collect();
        let inline = |s: &Sealed| json!({"objectId": s.object_id, "data": b64(&s.bytes)});
        let email = json!({
            "id": "m1", "blobId": blob, "receivedAt": "2026-11-27T10:00:00Z",
            "deliveredTo": "bob@example.com",
            "auth": {"spf": "none", "dkim": "none", "dmarc": "none"},
            "sealed": {
                "raw": {"objectId": raw.object_id, "size": raw.bytes.len()},
                "summary": inline(&summary), "document": inline(&document),
                "wraps": wraps,
            },
        });
        (serde_json::from_value(email).unwrap(), raw.bytes)
    }

    #[test]
    fn a_message_opens_with_the_key_that_has_its_wraps() {
        let account = AccountId([3; 16]);
        let (old, new) = (ExchangeKey::generate(), ExchangeKey::generate());
        let (email, raw) = delivered(account, &old);
        // Newest first, as the browser holds them.
        let keys = [new.clone(), old];
        assert_eq!(row(account, &keys, &email).unwrap().subject, "hi");
        let r = read(account, &keys, &email, &raw).unwrap();
        assert_eq!(r.from, "Ann <ann@sender.example>");
        assert_eq!(r.subject, "hi there");
        assert!(r.frame.contains("canary"), "{}", r.frame);
        assert!(r.frame.contains("default-src 'none'"));
        // Nothing in the frame can request or navigate anywhere.
        for address in ["https://", "http://", "href="] {
            assert!(!r.frame.contains(address), "{address}: {}", r.frame);
        }
        assert_eq!(r.blocked.len(), 2);
        assert!(r.blocked[0].tracking_pixel);
        assert!(r.blocked[0].url.contains("pixel.tracker.example"));
        assert!(!r.blocked[1].tracking_pixel);
        assert_eq!(r.links[0].url, "https://www.example.org/x");
        // A reply quotes text only: no address of anything the message referred to.
        assert_eq!(r.original.quote, "canary\n\na link");
        assert_eq!(r.original.from[0].address, "ann@sender.example");

        assert_eq!(read(account, &[new], &email, &raw), Err(Unreadable::NoKey));
        let mut other = raw.clone();
        other.push(0);
        assert!(matches!(
            read(account, &keys, &email, &other),
            Err(Unreadable::Damaged(_))
        ));
        let mut moved = email;
        moved.sealed.summary.object_id = ObjectId([0; 16]);
        assert!(matches!(
            row(account, &keys, &moved),
            Err(Unreadable::Damaged(_)) | Err(Unreadable::NoKey)
        ));
    }
}
