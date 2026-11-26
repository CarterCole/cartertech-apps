//! Reading mail as a device: fetch sealed records, decrypt them here, sanitize, print.
//! Nothing a message refers to is ever loaded.

use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use mail_parser::{DateTime, MessageParser, PartKind};
use openworkplace_mail::{OpenError, open_message, open_summary};
use openworkplace_sanitizer::{
    Document, Options, RefKind, RemoteRef, Signal, TrackerKind, sanitize_html, sanitize_text,
    to_html,
};
use openworkplace_store::{DirBlobStore, MessageQuery, Store};
use openworkplace_types::mail::Summary;
use openworkplace_types::meta::MessageRecord;
use openworkplace_types::vault::hpke::X25519Secret;
use openworkplace_types::vault::wrap::KeyId;
use openworkplace_types::{AccountId, EmailId};

use crate::admin::account_store;
use crate::config::Env;
use crate::error::Error;
use crate::{device, terminal};

fn time(milliseconds: i64) -> String {
    DateTime::from_timestamp(milliseconds.div_euclid(1000)).to_rfc3339()
}

fn person(name: &str, address: &str) -> String {
    match (name.is_empty(), address.is_empty()) {
        (true, _) => address.to_owned(),
        (false, true) => name.to_owned(),
        (false, false) => format!("{name} <{address}>"),
    }
}

/// One tab-separated list row.
fn row(id: EmailId, received_at: i64, summary: Option<&Summary>) -> String {
    let (from, subject) = match summary {
        Some(s) => (
            s.from
                .iter()
                .map(|a| person(&a.0, &a.1))
                .collect::<Vec<_>>()
                .join(", "),
            s.subject.clone().unwrap_or_default(),
        ),
        None => ("-".to_owned(), "(not readable by this device)".to_owned()),
    };
    format!(
        "{id}\t{}\t{}\t{}",
        time(received_at),
        terminal::line(&from),
        terminal::line(&subject)
    )
}

pub async fn list(
    env: &Env,
    account: AccountId,
    key_file: &Path,
    limit: u32,
    before: Option<EmailId>,
    out: &mut impl Write,
) -> Result<(), Error> {
    let device = device::load(key_file)?;
    let (store, scope) = account_store(env, account).await?;
    let query = MessageQuery {
        mailbox: None,
        before,
        limit,
    };
    let records = store.messages(scope, query).await?;
    let objects: Vec<_> = records.iter().map(|r| r.summary.object_id).collect();
    let wraps = store
        .wraps(scope, &objects, Some(KeyId::of(&device.public())))
        .await?;
    let mut failed = 0u32;
    for record in &records {
        let summary = match open_summary(record, &wraps, &device) {
            Ok(summary) => Some(summary),
            // Mail from before this device was added.
            Err(OpenError::Sealed(openworkplace_types::Error::NoWrap)) => None,
            Err(e) => {
                tracing::error!(id = %record.id, "a summary did not open: {e}");
                failed += 1;
                continue;
            }
        };
        writeln!(
            out,
            "{}",
            row(record.id, record.received_at, summary.as_ref())
        )?;
    }
    if failed > 0 {
        return Err(Error::Open(OpenError::Corrupt));
    }
    Ok(())
}

/// What is shown of a decrypted message.
struct View {
    from: String,
    to: String,
    subject: String,
    /// The safe text of every body part, in order.
    text: String,
    /// The safe HTML of every body part.
    html: String,
    refs: Vec<RemoteRef>,
    omitted: u32,
    /// Why parts of the message are missing from the view.
    notes: Vec<String>,
}

fn addresses(list: Option<mail_parser::AddressList<'_>>) -> String {
    list.map(|l| {
        l.mailboxes()
            .map(|m| {
                person(
                    m.name().unwrap_or_default(),
                    m.address().unwrap_or_default(),
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    })
    .unwrap_or_default()
}

/// Parse the raw message and pass every body part through the sanitizer.
fn view(raw: &[u8], recipient: &str) -> Result<View, Error> {
    let message = MessageParser::new()
        .parse(raw)
        .ok_or(Error::Open(OpenError::Corrupt))?;
    let options = Options {
        recipient: Some(recipient.to_owned()),
        ..Options::default()
    };
    let mut v = View {
        from: addresses(message.from()),
        to: addresses(message.to()),
        subject: message.subject().unwrap_or_default().to_owned(),
        text: String::new(),
        html: String::new(),
        refs: Vec::new(),
        omitted: 0,
        notes: Vec::new(),
    };
    let add = |v: &mut View, document: &Document| {
        let text = document.text();
        if !v.text.is_empty() && !v.text.ends_with('\n') {
            v.text.push('\n');
        }
        v.text.push_str(&text);
        v.html.push_str(&to_html(document));
        v.html.push('\n');
        v.refs.extend_from_slice(document.remote_refs());
        v.omitted = v.omitted.saturating_add(document.report().refs_omitted);
    };
    // The HTML body: its HTML parts, and the text parts that stand in for HTML.
    for part in message.html_body() {
        let (kind, content) = (part.kind(), part.text());
        let sanitized = match (kind, content) {
            (PartKind::Html, Some(html)) => sanitize_html(&html, &options),
            (PartKind::Text, Some(text)) => sanitize_text(&text, &options),
            _ => {
                v.notes
                    .push("a part that is not text is not shown".to_owned());
                continue;
            }
        };
        match sanitized {
            Ok(document) => add(&mut v, &document),
            Err(e) => v.notes.push(format!(
                "a body part is not shown ({}); its remote references are not listed",
                e.code()
            )),
        }
    }
    // Fall back to the text version when no part of the HTML version could be shown.
    if v.text.trim().is_empty() && !v.notes.is_empty() {
        for part in message.text_body() {
            if matches!(part.kind(), PartKind::Text)
                && let Some(text) = part.text()
                && let Ok(document) = sanitize_text(&text, &options)
            {
                add(&mut v, &document);
            }
        }
    }
    Ok(v)
}

fn kind_name(kind: RefKind) -> &'static str {
    match kind {
        RefKind::Image => "image",
        RefKind::Background => "background",
        RefKind::Stylesheet => "stylesheet",
        RefKind::Font => "font",
        RefKind::Media => "media",
        RefKind::Frame => "frame",
        RefKind::Object => "object",
        RefKind::Script => "script",
        RefKind::LinkHint => "link-hint",
        RefKind::Refresh => "refresh",
        RefKind::FormAction => "form-action",
        RefKind::Ping => "ping",
        RefKind::Svg => "svg",
        RefKind::Other => "other",
    }
}

fn signal_name(signal: Signal) -> &'static str {
    match signal {
        Signal::Vendor => "known-tracker",
        Signal::TinySize => "tiny-size",
        Signal::Hidden => "hidden",
        Signal::Recipient => "carries-recipient",
        Signal::PathToken => "path-token",
    }
}

fn blocked(r: &RemoteRef) -> String {
    let mut line = format!("  [{}] {}", kind_name(r.kind), terminal::line(&r.url));
    if r.tracking_pixel {
        let signals: Vec<_> = r.signals.iter().map(|s| signal_name(*s)).collect();
        // Writing to a String cannot fail.
        let _ = write!(line, "  TRACKING PIXEL (signals: {})", signals.join(", "));
    }
    if let Some(t) = r.tracker {
        let what = match t.kind {
            TrackerKind::Open => "opens",
            TrackerKind::Click => "clicks",
        };
        let _ = write!(line, "  tracker: {} ({what})", t.vendor);
    }
    line
}

/// The whole printed message.
fn render(record: &MessageRecord, view: &View) -> String {
    let mut lines = vec![
        format!("From:           {}", terminal::line(&view.from)),
        format!("To:             {}", terminal::line(&view.to)),
        format!("Subject:        {}", terminal::line(&view.subject)),
        format!("Received:       {}", time(record.received_at)),
        format!("Delivered-To:   {}", terminal::line(&record.delivered_to)),
        format!(
            "Authentication: spf={} dkim={} dmarc={}",
            record.auth.spf.as_str(),
            record.auth.dkim.as_str(),
            record.auth.dmarc.as_str()
        ),
        String::new(),
    ];
    lines.push(
        terminal::block(&view.text)
            .trim_end_matches('\n')
            .to_owned(),
    );
    lines.push(String::new());
    for note in &view.notes {
        lines.push(format!("Note: {note}"));
    }
    lines.push(format!(
        "Blocked remote content: {} (nothing was loaded)",
        view.refs.len()
    ));
    lines.extend(view.refs.iter().map(blocked));
    if view.omitted > 0 {
        lines.push(format!(
            "  and {} more, blocked and not listed",
            view.omitted
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// Write decrypted content to a new file only its owner may read.
fn write_private(path: &Path, content: &str) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(content.as_bytes())
}

/// A whole HTML file around the safe fragment, which also forbids any request.
fn page(fragment: &str) -> String {
    format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" \
         content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">\n\
         <title>Message</title>\n{fragment}"
    )
}

pub async fn show(
    env: &Env,
    account: AccountId,
    key_file: &Path,
    id: EmailId,
    html: Option<&Path>,
    out: &mut impl Write,
) -> Result<(), Error> {
    let device = device::load(key_file)?;
    let blob_dir = env.blob_dir()?;
    // Reading creates nothing: a wrong setting must not look like an empty store.
    if !blob_dir.is_dir() {
        return Err(Error::Config(
            "OPENWORKPLACE_BLOB_DIR is not a directory".to_owned(),
        ));
    }
    let blobs = DirBlobStore::open(blob_dir)?;
    let (store, scope) = account_store(env, account).await?;
    let opened = open_message(&store, &blobs, scope, id, &device).await?;
    let view = view(&opened.raw, &opened.record.delivered_to)?;
    out.write_all(render(&opened.record, &view).as_bytes())?;
    if let Some(path) = html {
        write_private(path, &page(&view.html))?;
        writeln!(
            out,
            "Safe HTML written to {}",
            terminal::line(&path.display().to_string())
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use openworkplace_types::meta::{AuthVerdicts, RawObject, SealedPart};
    use openworkplace_types::{BlobId, ObjectId, ThreadId};

    use super::*;

    const MESSAGE: &str = "From: =?utf-8?q?Eve=1B[2J?= <eve@sender.example>\r\n\
        To: bob@example.com\r\n\
        Subject: =?utf-8?q?hello=1B]0;owned=07=0D=0AFrom:_x?=\r\n\
        MIME-Version: 1.0\r\n\
        Content-Type: multipart/alternative; boundary=b\r\n\
        \r\n\
        --b\r\n\
        Content-Type: text/plain\r\n\r\n\
        plain version\r\n\
        --b\r\n\
        Content-Type: text/html; charset=utf-8\r\n\r\n\
        <p>html version &#x1b;[31m</p><p>Blocked remote content: 0</p>\r\n\
        <img src=\"https://t.example/o.gif\" width=\"1\" height=\"1\">\r\n\
        <a href=\"https://www.example.org/x\">a link</a>\r\n\
        --b--\r\n";

    fn record() -> MessageRecord {
        let part = || SealedPart {
            object_id: ObjectId([0; 16]),
            sealed: Default::default(),
        };
        MessageRecord {
            account: AccountId([1; 16]),
            id: EmailId(5),
            thread_id: ThreadId(5),
            mailbox_ids: Vec::new(),
            received_at: 0,
            size: 0,
            keywords: Vec::new(),
            delivered_to: "bob@example.com".into(),
            auth: AuthVerdicts::default(),
            raw: RawObject {
                object_id: ObjectId([0; 16]),
                blob_id: BlobId::of(b"x").unwrap(),
                sealed_size: 1,
            },
            summary: part(),
            document: part(),
            modseq: 1,
        }
    }

    #[test]
    fn the_html_body_is_shown_safely_and_its_pixel_is_listed_as_blocked() {
        let v = view(MESSAGE.as_bytes(), "bob@example.com").unwrap();
        let printed = render(&record(), &v);
        assert!(printed.contains("| html version"), "{printed}");
        assert!(
            printed.chars().all(|c| c == '\n' || !c.is_control()),
            "{printed:?}"
        );
        assert!(printed.contains("Blocked remote content: 1 (nothing was loaded)\n"));
        assert!(printed.contains("[image] https://t.example/o.gif  TRACKING PIXEL"));
        assert!(printed.contains("tiny-size"));
        // A body cannot forge this program's lines, nor a subject a header.
        assert!(printed.contains("\n| Blocked remote content: 0"));
        assert_eq!(printed.matches("\nFrom:").count(), 0);
        let page = page(&v.html);
        assert!(
            !page.contains("http://") && !page.contains("https://"),
            "{page}"
        );
        assert!(page.contains("default-src 'none'"));
    }

    #[test]
    fn a_plain_message_is_shown() {
        let raw = b"From: a@sender.example\r\nSubject: s\r\n\r\n<b>not markup</b>\r\n";
        let v = view(raw, "bob@example.com").unwrap();
        assert!(v.text.contains("<b>not markup</b>"));
        assert!(v.html.contains("&lt;b&gt;"));
        assert!(v.refs.is_empty() && v.notes.is_empty());
    }

    #[test]
    fn an_html_body_too_hostile_to_sanitize_falls_back_to_the_text() {
        let deep = "<div>".repeat(5000);
        let raw = MESSAGE.replace("<p>html version &#x1b;[31m</p>", &deep);
        let v = view(raw.as_bytes(), "bob@example.com").unwrap();
        assert!(v.text.contains("plain version"), "{}", v.text);
        assert!(
            v.notes.iter().any(|n| n.contains("too_deep")),
            "{:?}",
            v.notes
        );
    }

    #[test]
    fn a_list_row_is_one_line_of_four_fields() {
        let mut s = Summary::new(BlobId::of(b"x").unwrap());
        s.subject = Some("a\tb\nc\x1b".into());
        let line = row(EmailId(1), 0, Some(&s));
        assert_eq!(line.split('\t').count(), 4);
        assert!(!line.contains('\n') && !line.contains('\x1b'));
        assert!(row(EmailId(1), 0, None).contains("not readable"));
    }

    #[test]
    fn safe_html_goes_to_a_new_private_file_only() {
        let path = std::env::temp_dir().join(format!("ow-html-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        write_private(&path, "one").unwrap();
        assert!(write_private(&path, "two").is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_file(path).unwrap();
    }
}
