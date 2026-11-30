//! A message being written: what a reply or a forward starts from, the text quoted from
//! an original, the checks before it is built, and its saved record.
//!
//! The quotation is taken from the sanitizer's render tree, never from the original's
//! HTML, and is plain text: it holds no element, attribute or reference that a reader of
//! the new message could load (requirement R4; `docs/research/tracking.md` section 7.5).

use openworkplace_sanitizer::message::Person;
use openworkplace_sanitizer::{Attr, DeclValue, Document, Element, Node, NodeId, Tag};
use openworkplace_types::ObjectId;
use openworkplace_types::drafts::{AttachedFile, DraftRecord, MAX_ATTACHMENTS};

use crate::api::Identity;
use crate::compose::{self, Attached, Recipient, Stored};

/// The most characters quoted from an original.
const MAX_QUOTE: usize = 100_000;
/// Said where a quotation stops early.
const CUT: &str = "[The rest of the message is not quoted.]";

/// What of an opened message a reply or a forward starts from. The text of its fields is
/// the sender's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Original {
    /// The authors.
    pub from: Vec<Person>,
    /// Where replies are asked for.
    pub reply_to: Vec<Person>,
    /// `To`.
    pub to: Vec<Person>,
    /// `Cc`.
    pub cc: Vec<Person>,
    /// The subject.
    pub subject: String,
    /// The `Message-ID`, without angle brackets.
    pub message_id: Option<String>,
    /// The identifiers before it.
    pub references: Vec<String>,
    /// Its attachments.
    pub attachments: Vec<Attached>,
    /// Its sanitized text.
    pub quote: String,
}

/// What a draft started as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A new message.
    New,
    /// A reply to the author.
    Reply,
    /// A reply to everyone.
    ReplyAll,
    /// A message passed on.
    Forward,
}

impl Kind {
    /// The name a saved record uses.
    fn name(self) -> &'static str {
        match self {
            Kind::New => "new",
            Kind::Reply => "reply",
            Kind::ReplyAll => "replyAll",
            Kind::Forward => "forward",
        }
    }

    fn named(name: &str) -> Kind {
        [Kind::Reply, Kind::ReplyAll, Kind::Forward]
            .into_iter()
            .find(|k| k.name() == name)
            .unwrap_or(Kind::New)
    }

    /// The heading of the compose screen.
    pub fn title(self) -> &'static str {
        match self {
            Kind::New => "New message",
            Kind::Reply => "Reply",
            Kind::ReplyAll => "Reply to all",
            Kind::Forward => "Forward",
        }
    }
}

/// A draft, as the fields of the compose screen hold it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// What it started as.
    pub kind: Kind,
    /// The id of the identity it is from.
    pub identity: String,
    /// The `To` field as typed.
    pub to: String,
    /// The `Cc` field.
    pub cc: String,
    /// The `Bcc` field.
    pub bcc: String,
    /// The subject.
    pub subject: String,
    /// The text.
    pub body: String,
    /// The identifier replied to.
    pub in_reply_to: Option<String>,
    /// The thread.
    pub references: Vec<String>,
    /// The files to send along.
    pub attachments: Vec<Attached>,
}

/// A part of the compose screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The sender.
    From,
    /// `To`.
    To,
    /// `Cc`.
    Cc,
    /// `Bcc`.
    Bcc,
    /// The attached files.
    Attachments,
    /// The message as a whole.
    Message,
}

/// Why a draft cannot be sent yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
    /// Where.
    pub field: Field,
    /// For the person.
    pub why: String,
}

/// Whether `address` is `identity`'s, or it with a `+tag`.
fn is_of(address: &str, identity: &str) -> bool {
    let address = address.to_ascii_lowercase();
    let identity = identity.to_ascii_lowercase();
    if address == identity {
        return true;
    }
    let (Some((local, domain)), Some((own, own_domain))) =
        (address.rsplit_once('@'), identity.rsplit_once('@'))
    else {
        return false;
    };
    domain == own_domain && local.split_once('+').is_some_and(|(base, _)| base == own)
}

fn own<'a>(address: &str, identities: &'a [Identity]) -> Option<&'a Identity> {
    identities
        .iter()
        .find(|i| i.email.eq_ignore_ascii_case(address))
        .or_else(|| identities.iter().find(|i| is_of(address, &i.email)))
}

/// Who a message is answered as: the author's identity if the person wrote it, else the
/// address it was delivered to, else one it names, else the first.
fn answering<'a>(
    original: &Original,
    identities: &'a [Identity],
    delivered_to: &str,
) -> Option<&'a Identity> {
    let named = |list: &[Person]| list.iter().find_map(|p| own(&p.address, identities));
    named(&original.from)
        .or_else(|| own(delivered_to, identities))
        .or_else(|| named(&original.to))
        .or_else(|| named(&original.cc))
        .or_else(|| identities.first())
}

/// The people of `list` as a recipient field, without any address in `taken`, to which
/// theirs are added.
fn field(list: &[&Person], taken: &mut Vec<String>) -> String {
    let mut out = Vec::new();
    for p in list {
        let address = compose::clean(&p.address);
        let key = address.to_ascii_lowercase();
        if address.is_empty() || taken.contains(&key) {
            continue;
        }
        taken.push(key);
        out.push(compose::written(&p.name, &address));
    }
    out.join(", ")
}

fn prefixed(prefix: &str, known: &[&str], subject: &str) -> String {
    let subject = compose::clean(subject);
    let lower = subject.to_ascii_lowercase();
    if known.iter().any(|k| lower.starts_with(k)) {
        subject
    } else {
        format!("{prefix} {subject}").trim_end().to_owned()
    }
}

fn people(list: &[Person]) -> String {
    list.iter()
        .map(|p| compose::written(&p.name, &compose::clean(&p.address)))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Draft {
    /// A new, empty message from the first identity.
    pub fn new(identities: &[Identity]) -> Draft {
        Draft {
            kind: Kind::New,
            identity: identities.first().map(|i| i.id.clone()).unwrap_or_default(),
            to: String::new(),
            cc: String::new(),
            bcc: String::new(),
            subject: String::new(),
            body: String::new(),
            in_reply_to: None,
            references: Vec::new(),
            attachments: Vec::new(),
        }
    }

    /// A reply to `original`, which was delivered to `delivered_to` at `when`. With
    /// `all`, everyone else it named is copied in.
    pub fn reply(
        original: &Original,
        identities: &[Identity],
        delivered_to: &str,
        when: &str,
        all: bool,
    ) -> Draft {
        let mine = |p: &Person| own(&p.address, identities).is_some();
        // A reply to one's own message goes where that one went.
        let sent = !original.from.is_empty() && original.from.iter().all(mine);
        let to: Vec<&Person> = if sent {
            original.to.iter().collect()
        } else if original.reply_to.is_empty() {
            original.from.iter().collect()
        } else {
            original.reply_to.iter().collect()
        };
        let mut taken = Vec::new();
        let to = field(&to, &mut taken);
        let cc = if all {
            let first: &[Person] = if sent { &[] } else { &original.to };
            let others: Vec<&Person> = first
                .iter()
                .chain(&original.cc)
                .filter(|p| !mine(p))
                .collect();
            field(&others, &mut taken)
        } else {
            String::new()
        };
        let mut references = original.references.clone();
        references.extend(original.message_id.clone());
        let author = compose::clean(&people(&original.from));
        let quoted: Vec<String> = original
            .quote
            .lines()
            .map(|l| match l {
                "" => ">".to_owned(),
                l if l.starts_with('>') => format!(">{l}"),
                l => format!("> {l}"),
            })
            .collect();
        Draft {
            kind: if all { Kind::ReplyAll } else { Kind::Reply },
            identity: answering(original, identities, delivered_to)
                .map(|i| i.id.clone())
                .unwrap_or_default(),
            to,
            cc,
            subject: prefixed("Re:", &["re:"], &original.subject),
            body: format!(
                "\n\nOn {}, {author} wrote:\n{}",
                compose::clean(when),
                quoted.join("\n")
            ),
            in_reply_to: original.message_id.clone(),
            references,
            ..Draft::new(identities)
        }
    }

    /// `original` passed on: its main header fields, its text and its attachments.
    pub fn forward(
        original: &Original,
        identities: &[Identity],
        delivered_to: &str,
        when: &str,
    ) -> Draft {
        let mut head = vec![
            "---------- Forwarded message ----------".to_owned(),
            format!("From: {}", people(&original.from)),
            format!("Date: {}", compose::clean(when)),
            format!("Subject: {}", compose::clean(&original.subject)),
            format!("To: {}", people(&original.to)),
        ];
        if !original.cc.is_empty() {
            head.push(format!("Cc: {}", people(&original.cc)));
        }
        let mut references = original.references.clone();
        references.extend(original.message_id.clone());
        Draft {
            kind: Kind::Forward,
            identity: answering(original, identities, delivered_to)
                .map(|i| i.id.clone())
                .unwrap_or_default(),
            subject: prefixed("Fwd:", &["fwd:", "fw:"], &original.subject),
            body: format!("\n\n{}\n\n{}", head.join("\n"), original.quote),
            references,
            attachments: original.attachments.clone(),
            ..Draft::new(identities)
        }
    }

    /// What is saved of draft `id`: its fields and the files that have a saved copy.
    pub fn record(&self, id: ObjectId) -> DraftRecord {
        DraftRecord {
            v: 1,
            draft: id,
            kind: self.kind.name().to_owned(),
            identity: self.identity.clone(),
            to: self.to.clone(),
            cc: self.cc.clone(),
            bcc: self.bcc.clone(),
            subject: self.subject.clone(),
            body: self.body.clone(),
            in_reply_to: self.in_reply_to.clone(),
            references: self.references.clone(),
            attachments: self
                .attachments
                .iter()
                .filter_map(|a| {
                    Some(AttachedFile {
                        content: a.stored.as_ref()?.object,
                        name: a.name.clone(),
                        media_type: a.media_type.clone(),
                        size: a.size,
                    })
                })
                .collect(),
        }
    }

    /// The draft a saved record holds, its files' bytes still to be fetched.
    pub fn saved(record: DraftRecord) -> Draft {
        Draft {
            kind: Kind::named(&record.kind),
            identity: record.identity,
            to: record.to,
            cc: record.cc,
            bcc: record.bcc,
            subject: record.subject,
            body: record.body,
            in_reply_to: record.in_reply_to,
            references: record.references,
            attachments: record
                .attachments
                .into_iter()
                .take(MAX_ATTACHMENTS)
                .map(|a| {
                    let mut file = Attached::new(&a.name, &a.media_type, Vec::new());
                    file.size = a.size;
                    file.data = None;
                    file.stored = Some(Stored {
                        object: a.content,
                        wraps: Vec::new(),
                    });
                    file
                })
                .collect(),
        }
    }

    /// The message to upload, if the draft can be sent.
    ///
    /// # Errors
    ///
    /// Everything that is wrong, by field.
    pub fn message(
        &self,
        identities: &[Identity],
        max_recipients: usize,
        max_size: usize,
    ) -> Result<String, Vec<Invalid>> {
        let mut wrong = Vec::new();
        let mut list = |field, text: &str| {
            compose::parse_list(text).unwrap_or_else(|entry| {
                wrong.push(Invalid {
                    field,
                    why: format!(
                        "“{entry}” is not an address this server sends to. Write \
                         name@example.com or Name <name@example.com>, apart with commas."
                    ),
                });
                Vec::new()
            })
        };
        let to = list(Field::To, &self.to);
        let cc = list(Field::Cc, &self.cc);
        let bcc = list(Field::Bcc, &self.bcc);
        let from = identities
            .iter()
            .find(|i| i.id == self.identity)
            .and_then(|i| Recipient::new("", &i.email));
        if from.is_none() {
            wrong.push(Invalid {
                field: Field::From,
                why: "Choose an address to send from.".to_owned(),
            });
        }
        let mut unique: Vec<String> = to
            .iter()
            .chain(&cc)
            .chain(&bcc)
            .map(|r| r.address().to_ascii_lowercase())
            .collect();
        unique.sort_unstable();
        unique.dedup();
        if wrong.is_empty() && unique.is_empty() {
            wrong.push(Invalid {
                field: Field::To,
                why: "Add at least one recipient.".to_owned(),
            });
        }
        if unique.len() > max_recipients {
            wrong.push(Invalid {
                field: Field::To,
                why: format!("A message may have at most {max_recipients} recipients."),
            });
        }
        if self.attachments.len() > MAX_ATTACHMENTS {
            wrong.push(Invalid {
                field: Field::Attachments,
                why: format!("A message may have at most {MAX_ATTACHMENTS} attachments."),
            });
        } else if let Some(file) = self.attachments.iter().find(|a| a.data.is_none()) {
            wrong.push(Invalid {
                field: Field::Attachments,
                why: format!(
                    "{} cannot be opened in this browser. Remove it, or send from the browser \
                     that attached it.",
                    file.name
                ),
            });
        }
        // Refused before a message of that length is made: encoded, files only grow.
        let files = self
            .attachments
            .iter()
            .fold(0u64, |n, a| n.saturating_add(a.size));
        let too_large = || Invalid {
            field: Field::Message,
            why: format!(
                "The message, attachments included, is over the server's limit of {max_size} \
                 octets."
            ),
        };
        if files > max_size as u64 {
            wrong.push(too_large());
        }
        let Some(from) = from.filter(|_| wrong.is_empty()) else {
            return Err(wrong);
        };
        let sender = identities
            .iter()
            .find(|i| i.id == self.identity)
            .and_then(|i| i.sender.as_deref())
            .and_then(|own| Recipient::new("", own));
        let message = compose::build(&compose::Message {
            from: &from,
            sender: sender.as_ref(),
            to: &to,
            cc: &cc,
            bcc: &bcc,
            subject: &self.subject,
            in_reply_to: self.in_reply_to.as_deref(),
            references: &self.references,
            body: &self.body,
            attachments: &self.attachments,
        });
        if message.len() > max_size {
            return Err(vec![too_large()]);
        }
        Ok(message)
    }
}

// ------------------------------------------------------------------ the quotation

/// Whether the element's own style says `property: value`, for a value starting so.
fn styled(element: &Element, property: &str, value: &str) -> bool {
    element.attrs().iter().any(|a| match a {
        Attr::Style(all) => all.iter().any(|d| {
            d.property() == property
                && matches!(d.value(), DeclValue::Components(c) if c.iter().any(|c| matches!(
                    c,
                    openworkplace_sanitizer::Component::Keyword(k) if k.as_str().starts_with(value)
                )))
        }),
        _ => false,
    })
}

/// End the current line, and leave `blank` empty lines (0 or 1).
fn line_break(out: &mut String, blank: usize) {
    if out.is_empty() {
        return;
    }
    while out.ends_with(' ') {
        out.pop();
    }
    let have = out.len() - out.trim_end_matches('\n').len();
    for _ in have..=blank {
        out.push('\n');
    }
}

fn document_text(document: &Document, out: &mut String) {
    enum Step {
        Enter(NodeId, bool),
        Break(usize),
        /// Put `> ` before every line from here on.
        Quote(usize),
    }
    let mut stack = vec![Step::Enter(document.root(), false)];
    while let Some(step) = stack.pop() {
        if out.len() > MAX_QUOTE.saturating_mul(4) {
            break;
        }
        match step {
            Step::Break(blank) => line_break(out, blank),
            Step::Quote(from) => {
                let quoted: Vec<String> = out
                    .split_off(from)
                    .trim_end()
                    .lines()
                    .map(|l| match l {
                        "" => ">".to_owned(),
                        l if l.starts_with('>') => format!(">{l}"),
                        l => format!("> {l}"),
                    })
                    .collect();
                out.push_str(&quoted.join("\n"));
                line_break(out, 1);
            }
            Step::Enter(id, preformatted) => match document.node(id) {
                Some(Node::Text(text)) => {
                    let text = text
                        .chars()
                        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
                        .filter(|&c| !compose::reorders(c))
                        .map(|c| if c == '\u{a0}' { ' ' } else { c });
                    for c in text {
                        if preformatted || !c.is_ascii_whitespace() {
                            out.push(c);
                        } else if !out.is_empty() && !out.ends_with([' ', '\n']) {
                            out.push(' ');
                        }
                    }
                }
                Some(Node::Element(el)) => {
                    // What the reader did not see is not passed on.
                    if styled(el, "display", "none") {
                        continue;
                    }
                    let preformatted =
                        preformatted || el.tag() == Tag::Pre || styled(el, "white-space", "pre");
                    use Tag::{Blockquote, Br, Caption, Dd, Div, Dl, Dt, H1, H2, H3, H4, H5, H6};
                    use Tag::{Li, Ol, P, Pre, Table, Td, Th, Tr, Ul};
                    match el.tag() {
                        Br => {
                            while out.ends_with(' ') {
                                out.pop();
                            }
                            out.push('\n');
                        }
                        Td | Th => {
                            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                                out.push(' ');
                            }
                        }
                        Blockquote => {
                            line_break(out, 1);
                            stack.push(Step::Quote(out.len()));
                        }
                        P | Pre | Table | Ul | Ol | Dl | H1 | H2 | H3 | H4 | H5 | H6 => {
                            line_break(out, 1);
                            stack.push(Step::Break(1));
                        }
                        Li => {
                            line_break(out, 0);
                            out.push_str("- ");
                            stack.push(Step::Break(0));
                        }
                        Caption | Dd | Div | Dt | Tr => {
                            line_break(out, 0);
                            stack.push(Step::Break(0));
                        }
                        _ => {}
                    }
                    stack.extend(
                        el.children()
                            .iter()
                            .rev()
                            .map(|c| Step::Enter(*c, preformatted)),
                    );
                }
                None => {}
            },
        }
    }
}

/// The text of a sanitized message, as a reply or a forward quotes it.
pub fn quote_text(bodies: &[Document]) -> String {
    let mut out = String::new();
    for body in bodies {
        line_break(&mut out, 1);
        document_text(body, &mut out);
    }
    let mut out = out.trim_matches('\n').trim_end().to_owned();
    if let Some((cut, _)) = out.char_indices().nth(MAX_QUOTE) {
        out.truncate(cut);
        out.push('\n');
        out.push_str(CUT);
    }
    out
}

#[cfg(test)]
mod tests {
    use openworkplace_sanitizer::{Options, sanitize_html, sanitize_text};

    use super::*;

    #[test]
    fn sending_on_behalf_names_oneself_in_sender() {
        let identities = [Identity {
            id: "b".into(),
            email: "support@example.com".into(),
            sender: Some("me@example.com".into()),
            ..Identity::default()
        }];
        let mut draft = Draft::new(&identities);
        draft.to = "ann@example.org".into();
        let message = draft.message(&identities, 10, 10_000).unwrap();
        assert!(
            message.starts_with("From: support@example.com\r\nSender: me@example.com\r\n"),
            "{message}"
        );
    }

    fn identities() -> Vec<Identity> {
        [("i1", "me@example.com"), ("i2", "other@example.com")]
            .map(|(id, email)| Identity {
                id: id.into(),
                email: email.into(),
                ..Identity::default()
            })
            .to_vec()
    }

    fn person(name: &str, address: &str) -> Person {
        Person {
            name: name.into(),
            address: address.into(),
        }
    }

    fn original() -> Original {
        Original {
            from: vec![person("Ann, A.", "ann@sender.example")],
            to: vec![
                person("", "Other+news@example.com"),
                person("Bob", "bob@x.example"),
                person("", "ann@sender.example"),
            ],
            cc: vec![person("", "me@example.com"), person("C", "c@x.example")],
            subject: "Plans".into(),
            message_id: Some("3@sender.example".into()),
            references: vec!["1@sender.example".into()],
            attachments: vec![Attached::new("a.txt", "text/plain", b"a".to_vec())],
            quote: "one\n\n> older".into(),
            ..Original::default()
        }
    }

    #[test]
    fn a_reply_goes_to_the_author_and_quotes_text() {
        let ids = identities();
        let d = Draft::reply(&original(), &ids, "other+news@example.com", "today", false);
        assert_eq!(d.identity, "i2");
        assert_eq!(d.to, "\"Ann, A.\" <ann@sender.example>");
        assert_eq!(d.cc, "");
        assert_eq!(d.subject, "Re: Plans");
        assert_eq!(
            d.body,
            "\n\nOn today, \"Ann, A.\" <ann@sender.example> wrote:\n> one\n>\n>> older"
        );
        assert_eq!(d.in_reply_to.as_deref(), Some("3@sender.example"));
        assert_eq!(d.references, ["1@sender.example", "3@sender.example"]);

        let all = Draft::reply(&original(), &ids, "unknown@example.net", "today", true);
        // The first of the account's addresses the message names.
        assert_eq!(all.identity, "i2");
        assert_eq!(all.cc, "Bob <bob@x.example>, C <c@x.example>");

        let mut asked = original();
        asked.reply_to = vec![person("List", "list@x.example")];
        asked.subject = "RE: Plans".into();
        let d = Draft::reply(&asked, &ids, "me@example.com", "today", false);
        assert_eq!(
            (d.to.as_str(), d.subject.as_str()),
            ("List <list@x.example>", "RE: Plans")
        );
    }

    #[test]
    fn a_reply_to_ones_own_message_goes_where_it_went() {
        let ids = identities();
        let mut sent = original();
        sent.from = vec![person("", "me@example.com")];
        let d = Draft::reply(&sent, &ids, "me@example.com", "today", true);
        assert_eq!(d.identity, "i1");
        assert_eq!(
            d.to,
            "Other+news@example.com, Bob <bob@x.example>, ann@sender.example"
        );
        assert_eq!(d.cc, "C <c@x.example>");
    }

    #[test]
    fn a_forward_names_the_original_and_takes_its_attachments() {
        let d = Draft::forward(&original(), &identities(), "me@example.com", "today");
        assert_eq!(d.subject, "Fwd: Plans");
        assert_eq!((d.to.as_str(), d.in_reply_to), ("", None));
        assert!(
            d.body
                .contains("From: \"Ann, A.\" <ann@sender.example>\nDate: today\n")
        );
        assert!(d.body.ends_with("\n\none\n\n> older"));
        assert_eq!(d.attachments, original().attachments);
    }

    #[test]
    fn a_saved_draft_comes_back_and_waits_for_its_files() {
        let ids = identities();
        let mut d = Draft::forward(&original(), &ids, "me@example.com", "today");
        d.to = "a@x.example".into();
        // A file with no saved copy is not in the record.
        assert!(d.record(ObjectId([1; 16])).attachments.is_empty());
        d.attachments[0].stored = Some(Stored {
            object: ObjectId([2; 16]),
            wraps: Vec::new(),
        });
        let back = Draft::saved(d.record(ObjectId([1; 16])));
        let mut expected = d.clone();
        expected.attachments[0].data = None;
        assert_eq!(back, expected);
        let wrong = back.message(&ids, 10, 10_000).unwrap_err();
        assert_eq!(wrong[0].field, Field::Attachments);
        assert!(
            d.message(&ids, 10, 10_000)
                .unwrap()
                .contains("multipart/mixed")
        );
        assert_eq!(
            d.message(&ids, 10, 200).unwrap_err()[0].field,
            Field::Message
        );
    }

    #[test]
    fn a_draft_is_checked_by_field() {
        let ids = identities();
        let mut d = Draft::new(&ids);
        let fields = |d: &Draft| -> Vec<Field> {
            d.message(&ids, 2, 10_000)
                .unwrap_err()
                .iter()
                .map(|e| e.field)
                .collect()
        };
        assert_eq!(fields(&d), [Field::To]);
        d.to = "nobody".into();
        d.bcc = "x@y".into();
        assert_eq!(fields(&d), [Field::To, Field::Bcc]);
        d.to = "a@x.example, b@x.example".into();
        d.bcc = "c@x.example".into();
        assert_eq!(fields(&d), [Field::To]);
        d.bcc = "A@X.example".into();
        let message = d.message(&ids, 2, 10_000).unwrap();
        assert!(message.starts_with("From: me@example.com\r\n"));
        assert!(message.contains("Bcc: A@X.example\r\n"));
        d.identity = "i9".into();
        assert_eq!(fields(&d), [Field::From]);
        d.identity = "i1".into();
        d.body = "x".repeat(20_000);
        assert_eq!(fields(&d), [Field::Message]);
    }

    #[test]
    fn the_quotation_is_the_sanitized_text_and_refers_to_nothing() {
        let html = "<head><style>.x{background:url(https://css.t.example/a)}</style></head>\
            <body><div style=\"display:none\">hidden</div><h1>Title</h1>\n  <p>Some\n  <b>bold</b>\
            &nbsp;text<br>next</p><ul><li>one</li><li><a href=\"https://t.example/click\">two</a>\
            </li></ul><blockquote><p>old</p><blockquote>older</blockquote></blockquote>\
            <pre>  kept\n    so</pre><table><tr><td>a</td><td>b</td></tr></table>\
            <img src=\"https://pixel.t.example/o.gif\" alt=\"alt\"><script>bad()</script>\
            <p>\u{202e}end</p></body>";
        let body = sanitize_html(html, &Options::default()).unwrap();
        let quote = quote_text(&[body]);
        assert_eq!(
            quote,
            "Title\n\nSome bold text\nnext\n\n- one\n- two\n\n> old\n>\n>> older\n\n  kept\n    so\
             \n\na b\n\nend"
        );
        let plain = sanitize_text("a  b\r\n\r\n> c\r\n", &Options::default()).unwrap();
        assert_eq!(quote_text(&[plain]), "a  b\n\n> c");
        let long = sanitize_text(&"é".repeat(MAX_QUOTE + 5), &Options::default()).unwrap();
        assert!(quote_text(&[long]).ends_with(CUT));
    }
}
