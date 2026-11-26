//! Opening stored mail with a device key: what a client does, as library functions for
//! the command line and tests.

use openworkplace_store::{BlobStore, Store};
use openworkplace_types::mail::{Document, Summary};
use openworkplace_types::meta::{MessageRecord, ObjectWrap};
use openworkplace_types::seal::{self, PartKind};
use openworkplace_types::vault::hpke::X25519Secret;
use openworkplace_types::vault::wrap::KeyId;
use openworkplace_types::{AccountId, BlobId, EmailId};
use zeroize::Zeroizing;

/// Why a message did not open.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The account has no such message.
    #[error("no such message")]
    NotFound,
    /// The stored bytes are not the ones the record names.
    #[error("the stored object does not match its blob id")]
    Corrupt,
    /// Storage failed.
    #[error(transparent)]
    Store(#[from] openworkplace_store::Error),
    /// Opening or decoding failed; `NoWrap` means this device was given no key.
    #[error(transparent)]
    Sealed(#[from] openworkplace_types::Error),
}

/// A decrypted message.
pub struct OpenedMessage {
    /// The readable record.
    pub record: MessageRecord,
    /// The RFC 5322 octets.
    pub raw: Zeroizing<Vec<u8>>,
    /// The parsed message.
    pub document: Document,
    /// The list row.
    pub summary: Summary,
}

impl std::fmt::Debug for OpenedMessage {
    /// Never the content.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenedMessage")
            .field("account", &self.record.account)
            .field("id", &self.record.id)
            .finish_non_exhaustive()
    }
}

/// Open the summary of a listed message. `wraps` must include the one of the summary
/// object for `device` ([`Store::wraps`]).
pub fn open_summary(
    record: &MessageRecord,
    wraps: &[ObjectWrap],
    device: &dyn X25519Secret,
) -> Result<Summary, OpenError> {
    let bytes = seal::open(
        device,
        record.account,
        PartKind::Summary,
        record.summary.object_id,
        &record.summary.sealed,
        wraps,
    )?;
    let summary = Summary::decode(&bytes)?;
    if summary.blob != record.raw.blob_id.cid() {
        return Err(OpenError::Corrupt);
    }
    Ok(summary)
}

/// Fetch a message and decrypt all of it.
pub async fn open_message<D: X25519Secret + Sync + ?Sized>(
    store: &dyn Store,
    blobs: &dyn BlobStore,
    account: AccountId,
    id: EmailId,
    device: &D,
) -> Result<OpenedMessage, OpenError> {
    let record = store
        .message(account, id)
        .await?
        .ok_or(OpenError::NotFound)?;
    let tenant = store.account(account).await?.tenant;
    let objects = [
        record.raw.object_id,
        record.summary.object_id,
        record.document.object_id,
    ];
    let wraps = store
        .wraps(account, &objects, Some(KeyId::of(&device.public())))
        .await?;
    if wraps.is_empty() {
        return Err(openworkplace_types::Error::NoWrap.into());
    }
    let sealed = blobs.get(tenant, record.raw.object_id).await?;
    if BlobId::of(&sealed)? != record.raw.blob_id {
        return Err(OpenError::Corrupt);
    }
    let open = |part, object, sealed: &[u8]| {
        // `?Sized` devices cannot become `&dyn` directly.
        seal::open(&Borrowed(device), account, part, object, sealed, &wraps)
    };
    let raw = open(PartKind::Raw, record.raw.object_id, &sealed)?;
    let document = open(
        PartKind::Document,
        record.document.object_id,
        &record.document.sealed,
    )?;
    let document = Document::decode(&document, &record.raw.blob_id)?;
    if document.size != raw.len() as u64 {
        return Err(OpenError::Corrupt);
    }
    let summary = open_summary(&record, &wraps, &Borrowed(device))?;
    Ok(OpenedMessage {
        record,
        raw,
        document,
        summary,
    })
}

struct Borrowed<'a, D: ?Sized>(&'a D);

impl<D: X25519Secret + ?Sized> X25519Secret for Borrowed<'_, D> {
    fn public(&self) -> [u8; 32] {
        self.0.public()
    }
    fn dh(&self, peer: &[u8; 32]) -> kith_core::Result<[u8; 32]> {
        self.0.dh(peer)
    }
}
