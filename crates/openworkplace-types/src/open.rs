//! Opening a stored message with a device key: what every reader does, natively or in a
//! browser. Each part is decrypted and then checked to belong to the same raw message,
//! so a server that mixes up records is found out.

use zeroize::Zeroizing;

use crate::blob::BlobId;
use crate::ids::{AccountId, ObjectId};
use crate::mail::{Document, Summary};
use crate::meta::ObjectWrap;
use crate::seal::{self, PartKind};
use crate::vault::hpke::X25519Secret;
use crate::{Error, Result};

/// Open the summary of the message whose sealed raw object is `blob`. `sealed` is the
/// summary's object id and bytes.
pub fn summary(
    device: &dyn X25519Secret,
    account: AccountId,
    blob: &BlobId,
    sealed: (ObjectId, &[u8]),
    wraps: &[ObjectWrap],
) -> Result<Summary> {
    let bytes = seal::open(
        device,
        account,
        PartKind::Summary,
        sealed.0,
        sealed.1,
        wraps,
    )?;
    let summary = Summary::decode(&bytes)?;
    if summary.blob != blob.cid() {
        return Err(Error::Corrupt);
    }
    Ok(summary)
}

/// The sealed objects of one message, each with the object id its record names.
#[derive(Debug, Clone, Copy)]
pub struct Parts<'a> {
    /// The account that holds it.
    pub account: AccountId,
    /// The content address of the sealed raw object.
    pub blob: BlobId,
    /// The raw message, as stored or downloaded.
    pub raw: (ObjectId, &'a [u8]),
    /// The document.
    pub document: (ObjectId, &'a [u8]),
    /// The summary.
    pub summary: (ObjectId, &'a [u8]),
}

/// A decrypted message.
pub struct Opened {
    /// The RFC 5322 octets.
    pub raw: Zeroizing<Vec<u8>>,
    /// The parsed message.
    pub document: Document,
    /// The list row.
    pub summary: Summary,
}

impl std::fmt::Debug for Opened {
    /// Never the content.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Opened { redacted }")
    }
}

/// Decrypt all of a message.
pub fn message(
    device: &dyn X25519Secret,
    parts: &Parts<'_>,
    wraps: &[ObjectWrap],
) -> Result<Opened> {
    let account = parts.account;
    if BlobId::of(parts.raw.1)? != parts.blob {
        return Err(Error::Corrupt);
    }
    let open = |part, (object, sealed): (ObjectId, &[u8])| {
        seal::open(device, account, part, object, sealed, wraps)
    };
    let raw = open(PartKind::Raw, parts.raw)?;
    let document = open(PartKind::Document, parts.document)?;
    let document = Document::decode(&document, &parts.blob)?;
    if document.size != raw.len() as u64 {
        return Err(Error::Corrupt);
    }
    let summary = summary(device, account, &parts.blob, parts.summary, wraps)?;
    Ok(Opened {
        raw,
        document,
        summary,
    })
}
