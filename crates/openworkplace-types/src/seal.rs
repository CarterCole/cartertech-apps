//! The sealing profile over Kith vault v1 (spec §6): each part of a message is sealed
//! once under its own random content key, and that key is wrapped separately to every
//! recipient key.
//!
//! The application context, used both to seal the object and (after
//! `object_id ‖ u32(key_generation)`) to wrap its key, is
//! `"openworkplace mail v1" ‖ 0x00 ‖ account id (16 bytes) ‖ 0x00 ‖ part`, where part is
//! `raw`, `doc` or `sum`, and for what is being written `draft` or `att`. So an object moved to another account, or served as another
//! part, does not open.
//!
//! Sealing proves nothing about who wrote an object: anyone who knows the public keys
//! can make one.

use serde_bytes::ByteBuf;
use zeroize::Zeroizing;

use crate::ids::{AccountId, ObjectId};
use crate::meta::ObjectWrap;
use crate::vault::hpke::X25519Secret;
use crate::vault::object::{self, Header, Params};
use crate::vault::wrap::{self, KeyId, Wrap};
use crate::{Error, Result};

/// The purpose of a content-key wrap.
const PURPOSE: &str = "cek";

/// Which part of a message an object is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    /// The RFC 5322 octets.
    Raw,
    /// The [`crate::mail::Document`].
    Document,
    /// The [`crate::mail::Summary`].
    Summary,
    /// A [`crate::drafts::DraftRecord`].
    Draft,
    /// A file attached to a draft.
    Attachment,
}

impl PartKind {
    fn label(self) -> &'static [u8] {
        match self {
            PartKind::Raw => b"raw",
            PartKind::Document => b"doc",
            PartKind::Summary => b"sum",
            PartKind::Draft => b"draft",
            PartKind::Attachment => b"att",
        }
    }
}

/// The application context of a message object.
pub fn context(account: AccountId, part: PartKind) -> Vec<u8> {
    [
        &b"openworkplace mail v1\0"[..],
        &account.0,
        b"\0",
        part.label(),
    ]
    .concat()
}

/// A sealed object and its key's wraps.
#[derive(Debug, Clone)]
pub struct Sealed {
    /// The id in the header.
    pub object_id: ObjectId,
    /// Header and chunks.
    pub bytes: Vec<u8>,
    /// One per recipient key.
    pub wraps: Vec<ObjectWrap>,
}

/// Seal `plaintext` once and wrap its content key to each of `recipients`, of which
/// there must be at least one.
pub fn seal(
    account: AccountId,
    part: PartKind,
    plaintext: &[u8],
    recipients: &[[u8; 32]],
) -> Result<Sealed> {
    if recipients.is_empty() {
        return Err(Error::Invalid("recipient list: empty"));
    }
    let mut cek = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(cek.as_mut_slice()).map_err(|_| Error::Random)?;
    let object_id = ObjectId::random()?;
    let ctx = context(account, part);
    let bytes = object::seal(&cek, &Params::new(object_id.0), &ctx, plaintext)?;
    let wrap_ctx = Header::parse(&bytes)?.wrap_context(&ctx);
    let wraps = wrap::wrap(&cek, recipients, PURPOSE, &wrap_ctx)?
        .into_iter()
        .map(|w| ObjectWrap {
            object_id,
            wrap: ByteBuf::from(w.to_bytes()),
        })
        .collect();
    Ok(Sealed {
        object_id,
        bytes,
        wraps,
    })
}

/// Open an object that should be part `part`, with id `object_id`, of `account`, using
/// whichever of `wraps` is for `device`.
pub fn open(
    device: &dyn X25519Secret,
    account: AccountId,
    part: PartKind,
    object_id: ObjectId,
    sealed: &[u8],
    wraps: &[ObjectWrap],
) -> Result<Zeroizing<Vec<u8>>> {
    let header = Header::parse(sealed)?;
    if header.object_id != object_id.0 {
        return Err(Error::Sealed("not the object that was asked for"));
    }
    let me = KeyId::of(&device.public());
    let mine = wraps
        .iter()
        .filter(|w| w.object_id == object_id)
        .filter_map(|w| Wrap::from_bytes(&w.wrap).ok())
        .find(|w| w.key_id == me)
        .ok_or(Error::NoWrap)?;
    let ctx = context(account, part);
    let cek = Zeroizing::new(mine.open(device, PURPOSE, &header.wrap_context(&ctx))?);
    let (_, plaintext) = object::open(&cek, &ctx, sealed)?;
    Ok(Zeroizing::new(plaintext))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::ExchangeKey;

    #[test]
    fn every_recipient_opens_and_nobody_else_does() {
        let account = AccountId([1; 16]);
        let (a, b, other) = (
            ExchangeKey::generate(),
            ExchangeKey::generate(),
            ExchangeKey::generate(),
        );
        let s = seal(account, PartKind::Raw, b"hello", &[a.public(), b.public()]).unwrap();
        assert_eq!(s.wraps.len(), 2);
        for k in [&a, &b] {
            let pt = open(k, account, PartKind::Raw, s.object_id, &s.bytes, &s.wraps).unwrap();
            assert_eq!(pt.as_slice(), b"hello");
        }
        assert!(matches!(
            open(
                &other,
                account,
                PartKind::Raw,
                s.object_id,
                &s.bytes,
                &s.wraps
            ),
            Err(Error::NoWrap)
        ));
        // Bound to the account, the part and the object.
        let elsewhere = AccountId([2; 16]);
        assert!(
            open(
                &a,
                elsewhere,
                PartKind::Raw,
                s.object_id,
                &s.bytes,
                &s.wraps
            )
            .is_err()
        );
        assert!(
            open(
                &a,
                account,
                PartKind::Summary,
                s.object_id,
                &s.bytes,
                &s.wraps
            )
            .is_err()
        );
        assert!(
            open(
                &a,
                account,
                PartKind::Raw,
                ObjectId([0; 16]),
                &s.bytes,
                &s.wraps
            )
            .is_err()
        );
        assert!(seal(account, PartKind::Raw, b"x", &[]).is_err());
    }
}
