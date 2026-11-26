//! The two parsed records of a message, both sealed: the [`Summary`] (one list row) and
//! the [`Document`] (the parsed message). The schema is `storage.md` section 4.6, with
//! JMAP property names as keys. Readers ignore keys they do not know.
//!
//! Both link the sealed raw object by its blob id, so a reader can tell that a summary
//! or document belongs to a different message than the one it asked for.

use std::fmt;

use ipld_core::cid::Cid;
use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;
use zeroize::Zeroizing;

use crate::blob::BlobId;
use crate::codec::{from_cbor, to_cbor};
use crate::{Error, Result};

/// The schema version of both records.
pub const VERSION: u32 = 1;

/// A summary's encoded length is at most this, so that it seals into the 1 KiB class
/// (the vault adds an 8-byte length before padding).
pub const SUMMARY_MAX_LEN: usize = 1016;
/// Short summaries are padded to about this length.
const SUMMARY_PADDED_LEN: usize = 1000;

/// The deepest MIME tree a document describes.
pub const MAX_PART_DEPTH: usize = 32;

/// Largest integer every reader holds exactly.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// A display name (empty if there is none) and an address.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address(pub String, pub String);

/// An attachment's name, media type and decoded size.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment(pub String, pub String, pub u64);

/// An authentication result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// Authenticated.
    Pass,
    /// Not authorized.
    Fail,
    /// Probably not authorized.
    Softfail,
    /// No assertion.
    Neutral,
    /// Nothing to check, or not checked.
    #[default]
    None,
    /// A lookup failed for now.
    Temperror,
    /// The published record is unusable.
    Permerror,
    /// Refused or overridden by local policy.
    Policy,
}

impl Verdict {
    /// The word used in `Authentication-Results`.
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Fail => "fail",
            Verdict::Softfail => "softfail",
            Verdict::Neutral => "neutral",
            Verdict::None => "none",
            Verdict::Temperror => "temperror",
            Verdict::Permerror => "permerror",
            Verdict::Policy => "policy",
        }
    }

    /// Two bits for [`Summary::auth`]: 0 none, 1 pass, 2 fail, 3 anything else.
    fn packed(self) -> u32 {
        match self {
            Verdict::None => 0,
            Verdict::Pass => 1,
            Verdict::Fail => 2,
            _ => 3,
        }
    }
}

/// [`Summary::auth`]: two bits each for DMARC, aligned DKIM, SPF and ARC, from the low
/// end.
pub fn pack_auth(dmarc: Verdict, dkim: Verdict, spf: Verdict, arc: Verdict) -> u32 {
    dmarc.packed() | dkim.packed() << 2 | spf.packed() << 4 | arc.packed() << 6
}

/// One list row.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// Schema version.
    pub v: u32,
    /// The sealed raw object this summarizes.
    pub blob: Cid,
    /// At most 2 authors.
    pub from: Vec<Address>,
    /// The first 3 of To and Cc.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<Address>,
    /// How many recipients To, Cc and Bcc name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipients: Option<u32>,
    /// At most 200 octets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// The Date field: Unix seconds and the UTC offset in minutes.
    #[serde(default, rename = "sentAt", skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<(i64, i32)>,
    /// At most 256 characters of the text body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// At most 6.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// See [`pack_auth`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<u32>,
    /// Spam score in hundredths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spam: Option<i32>,
    /// The List-Id.
    #[serde(default, rename = "listId", skip_serializing_if = "Option::is_none")]
    pub list_id: Option<String>,
    /// How many remote resources the message refers to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<u32>,
    /// Padding, ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad: Option<ByteBuf>,
}

/// Cut `s` to at most `max` octets at a character boundary.
pub fn truncate_octets(s: &mut String, max: usize) {
    if s.len() > max {
        let cut = (0..=max)
            .rev()
            .find(|i| s.is_char_boundary(*i))
            .unwrap_or(0);
        s.truncate(cut);
    }
}

impl Summary {
    /// A summary with nothing but its link.
    pub fn new(blob: BlobId) -> Self {
        Summary {
            v: VERSION,
            blob: blob.cid(),
            from: Vec::new(),
            to: Vec::new(),
            recipients: None,
            subject: None,
            sent_at: None,
            preview: None,
            attachments: Vec::new(),
            auth: None,
            spam: None,
            list_id: None,
            remote: None,
            pad: None,
        }
    }

    /// Apply the field limits, shorten until the encoding fits [`SUMMARY_MAX_LEN`], pad
    /// short ones, and encode. Senders control these fields; none of them can make a
    /// summary fail to encode.
    pub fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        let mut s = self.clone();
        s.pad = None;
        s.from.truncate(2);
        s.to.truncate(3);
        s.attachments.truncate(6);
        if let Some(subject) = &mut s.subject {
            truncate_octets(subject, 200);
        }
        if let Some(preview) = &mut s.preview
            && let Some((cut, _)) = preview.char_indices().nth(256)
        {
            preview.truncate(cut);
        }
        let mut cbor = to_cbor(&s)?;
        // Cut every field harder until it fits. At a limit of 0 only 40 octets of the
        // subject and some empty strings are left, which always fits.
        for limit in [160, 80, 40, 20, 0] {
            if cbor.len() <= SUMMARY_MAX_LEN {
                break;
            }
            if let Some(p) = &mut s.preview {
                truncate_octets(p, limit * 2);
            }
            for a in &mut s.attachments {
                truncate_octets(&mut a.0, limit / 2);
                truncate_octets(&mut a.1, limit / 2);
            }
            for a in s.from.iter_mut().chain(&mut s.to) {
                truncate_octets(&mut a.0, limit / 2);
                truncate_octets(&mut a.1, limit);
            }
            if let Some(l) = &mut s.list_id {
                truncate_octets(l, limit);
            }
            if let Some(subject) = &mut s.subject {
                truncate_octets(subject, limit + 40);
            }
            cbor = to_cbor(&s)?;
        }
        if cbor.len() > SUMMARY_MAX_LEN {
            return Err(Error::Encoding("summary does not fit"));
        }
        // "pad" costs 4 octets of key and at most 3 of byte-string header.
        if let Some(n) = SUMMARY_PADDED_LEN.checked_sub(cbor.len() + 7) {
            s.pad = Some(ByteBuf::from(vec![0; n]));
            cbor = to_cbor(&s)?;
        }
        Ok(cbor)
    }

    /// Decode and check the version.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let s: Summary = from_cbor(bytes)?;
        if s.v != VERSION {
            return Err(Error::Encoding("unknown summary version"));
        }
        Ok(s)
    }
}

/// One MIME part. Offsets are into the raw message; header bytes are exactly as stored.
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    /// Where this part's header section starts.
    pub header_start: u64,
    /// The header section, without the blank line, minus omitted fields.
    pub headers: ByteBuf,
    /// Where the body starts.
    pub body_start: u64,
    /// Just past the body (encoded octets).
    pub body_end: u64,
    /// Lower-case media type.
    #[serde(rename = "type")]
    pub media_type: String,
    /// Lower-case charset of a text part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charset: Option<String>,
    /// Decoded file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `inline`, `attachment` or other, lower case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disposition: Option<String>,
    /// Content-ID without angle brackets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cid: Option<String>,
    /// Content-Language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<Vec<String>>,
    /// Content-Location.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// 0 none, 1 quoted-printable, 2 base64, 3 uuencode, 4 unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<u8>,
    /// Decoded octets of a leaf part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// SHA-256 of a leaf part's decoded octets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<ByteBuf>,
    /// Lines of a text part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<u64>,
    /// The children of a multipart, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_parts: Option<Vec<Part>>,
    /// The root of an embedded message; offsets are relative to this part's decoded body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Box<Part>>,
}

/// How an envelope recipient was resolved.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipient {
    /// The address as received.
    pub to: String,
    /// The address before rewriting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
    /// The subaddress after `+`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// `exact`, `alias`, `plus`, `alias-domain`, `catch-all` or `list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_by: Option<String>,
}

/// The sending client.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Client {
    /// 4 or 16 octets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<ByteBuf>,
    /// The EHLO argument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helo: Option<String>,
    /// The TLS cipher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<String>,
}

/// One DKIM signature's result.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DkimVerdict {
    /// The signing domain.
    pub d: String,
    /// The selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s: Option<String>,
    /// The result.
    pub result: Verdict,
}

/// Sender authentication, with the domains it was about.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Authentication {
    /// SPF.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spf: Option<Verdict>,
    /// Every DKIM signature checked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dkim: Vec<DkimVerdict>,
    /// DMARC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dmarc: Option<Verdict>,
    /// The published policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dmarc_policy: Option<String>,
    /// ARC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arc: Option<Verdict>,
}

/// How the message arrived.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Arrival {
    /// `smtp`, `lmtp`, `submission`, `internal`, `jmap` or `import`.
    pub via: String,
    /// Unix milliseconds.
    pub at: i64,
    /// The envelope sender, empty for the null reverse-path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mail_from: Option<String>,
    /// This account's envelope recipients.
    pub rcpt: Vec<Recipient>,
    /// The sending client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<Client>,
    /// Sender authentication.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<Authentication>,
}

/// Bits of [`Document::flags`].
pub mod flags {
    /// 8-bit content.
    pub const EIGHT_BIT: u32 = 1;
    /// Raw UTF-8 headers.
    pub const SMTPUTF8: u32 = 1 << 1;
    /// MIME the parser had to repair or cut.
    pub const MALFORMED_MIME: u32 = 1 << 3;
    /// The header section is over 64 KiB.
    pub const LARGE_HEADER: u32 = 1 << 7;
}

/// The parsed message.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    /// Schema version.
    pub v: u32,
    /// Build of the parser that produced it.
    pub parser: u32,
    /// The sealed raw object (the JMAP `Email.blobId`).
    pub blob: Cid,
    /// Octets of the plaintext raw message.
    pub size: u64,
    /// Unix milliseconds.
    pub received_at: i64,
    /// Absent for drafts and imports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrival: Option<Arrival>,
    /// The message's own part.
    pub root: Part,
    /// Lower-case field names left only in the raw message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers_omitted: Vec<String>,
    /// See [`flags`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flags: Option<u32>,
}

impl Document {
    /// Encode as DAG-CBOR (not compressed).
    pub fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        to_cbor(self)
    }

    /// Decode, then apply the reader rules: known version, the expected raw blob, and
    /// offsets inside the message.
    pub fn decode(bytes: &[u8], raw_blob: &BlobId) -> Result<Self> {
        let d: Document = from_cbor(bytes)?;
        if d.v != VERSION {
            return Err(Error::Encoding("unknown document version"));
        }
        if d.blob != raw_blob.cid() {
            return Err(Error::Sealed("the document describes another message"));
        }
        if d.size > MAX_SAFE_INTEGER {
            return Err(Error::Encoding("size out of range"));
        }
        let mut stack = vec![&d.root];
        while let Some(p) = stack.pop() {
            if p.header_start > p.body_start || p.body_start > p.body_end || p.body_end > d.size {
                return Err(Error::Encoding("part offsets run past the message"));
            }
            // An embedded message's offsets are into decoded bytes, not into `raw`.
            stack.extend(p.sub_parts.iter().flatten());
        }
        Ok(d)
    }
}

/// `Debug` names the type only: these records are message content and must never reach a
/// log.
macro_rules! redacted_debug {
    ($($t:ident),*) => {$(
        impl fmt::Debug for $t {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($t), " { redacted }"))
            }
        }
    )*};
}
redacted_debug!(
    Address,
    Attachment,
    Summary,
    Part,
    Recipient,
    Client,
    DkimVerdict,
    Authentication,
    Arrival,
    Document
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::object::padme;

    fn blob() -> BlobId {
        BlobId::of(b"sealed").unwrap()
    }

    fn document() -> Document {
        Document {
            v: VERSION,
            parser: 1,
            blob: blob().cid(),
            size: 100,
            received_at: 1_795_000_000_000,
            arrival: Some(Arrival {
                via: "smtp".into(),
                at: 1_795_000_000_001,
                mail_from: Some("ann@sender.example".into()),
                rcpt: vec![Recipient {
                    to: "bob@example.com".into(),
                    original: None,
                    detail: None,
                    resolved_by: Some("exact".into()),
                }],
                client: None,
                auth: Some(Authentication {
                    spf: Some(Verdict::Pass),
                    ..Default::default()
                }),
            }),
            root: Part {
                header_start: 0,
                headers: ByteBuf::from(b"Subject: x\r\n".to_vec()),
                body_start: 14,
                body_end: 100,
                media_type: "text/plain".into(),
                ..Default::default()
            },
            headers_omitted: vec!["dkim-signature".into()],
            flags: None,
        }
    }

    #[test]
    fn document_round_trips_and_is_deterministic() {
        let d = document();
        let a = d.encode().unwrap();
        let back = Document::decode(&a, &blob()).unwrap();
        assert_eq!(back, d);
        assert_eq!(*back.encode().unwrap(), *a);
    }

    #[test]
    fn keys_are_jmap_names_in_dag_cbor_order() {
        use ipld_core::ipld::Ipld;
        let bytes = document().encode().unwrap();
        let Ipld::Map(map) = from_cbor::<Ipld>(&bytes).unwrap() else {
            panic!("not a map");
        };
        for key in [
            "v",
            "blob",
            "size",
            "receivedAt",
            "root",
            "headersOmitted",
            "arrival",
        ] {
            assert!(map.contains_key(key), "{key}");
        }
        assert!(matches!(map["blob"], Ipld::Link(_)));
        // The first key of the encoding is the shortest: length first, then bytes.
        assert_eq!(&bytes[1..3], b"\x61v");
    }

    #[test]
    fn readers_ignore_unknown_keys_and_refuse_what_the_rules_refuse() {
        #[derive(Serialize)]
        struct Newer {
            #[serde(flatten)]
            d: std::collections::BTreeMap<String, ipld_core::ipld::Ipld>,
        }
        let bytes = document().encode().unwrap();
        let mut map: std::collections::BTreeMap<String, ipld_core::ipld::Ipld> =
            from_cbor(&bytes).unwrap();
        map.insert("someday".into(), ipld_core::ipld::Ipld::Integer(1));
        let newer = to_cbor(&Newer { d: map }).unwrap();
        assert!(Document::decode(&newer, &blob()).is_ok());

        let other = BlobId::of(b"other").unwrap();
        assert!(Document::decode(&bytes, &other).is_err());
        let mut d = document();
        d.v = 2;
        assert!(Document::decode(&d.encode().unwrap(), &blob()).is_err());
        let mut d = document();
        d.root.body_end = 101;
        assert!(Document::decode(&d.encode().unwrap(), &blob()).is_err());
    }

    #[test]
    fn every_summary_seals_into_the_one_kib_class() {
        let long = "é\u{1F600}x".repeat(2000);
        let mut huge = Summary::new(blob());
        huge.from = vec![Address(long.clone(), long.clone()); 9];
        huge.to = huge.from.clone();
        huge.subject = Some(long.clone());
        huge.preview = Some(long.clone());
        huge.list_id = Some(long.clone());
        huge.attachments = vec![Attachment(long.clone(), long, u64::MAX >> 12); 20];
        let mut lengths = vec![huge, Summary::new(blob())];
        for n in 0..300 {
            let mut s = Summary::new(blob());
            s.preview = Some("a".repeat(n));
            s.subject = Some("b".repeat(n * 3));
            s.from = vec![Address("n".repeat(n), "a@example.com".into()); 2];
            lengths.push(s);
        }
        for s in lengths {
            let bytes = s.encode().unwrap();
            assert!(bytes.len() <= SUMMARY_MAX_LEN, "{}", bytes.len());
            assert_eq!(padme(bytes.len() as u64 + 8), 1024, "{}", bytes.len());
            let back = Summary::decode(&bytes).unwrap();
            assert!(back.from.len() <= 2 && back.attachments.len() <= 6);
        }
    }

    #[test]
    fn debug_output_holds_no_content() {
        let mut s = Summary::new(blob());
        s.subject = Some("canary".into());
        assert!(!format!("{s:?} {:?}", document()).contains("canary"));
        assert!(!format!("{:?}", document()).contains("sender.example"));
    }
}
