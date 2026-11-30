//! A message being written (`docs/drafts.md`): its sealed record and the limits on it
//! and its attachments. The web client and the tests use this one code.
//!
//! The record and each attached file are sealed as parts of the account's mail
//! ([`crate::seal`]), each under its own content key.

use serde::{Deserialize, Serialize};

use crate::ids::{AccountId, ObjectId};
use crate::meta::ObjectWrap;
use crate::seal::{self, PartKind, Sealed};
use crate::vault::hpke::X25519Secret;
use crate::{Error, Result, codec};

/// The most drafts one account holds.
pub const MAX_DRAFTS: usize = 50;
/// The most files attached to one draft.
pub const MAX_ATTACHMENTS: usize = 50;
/// The most sealed octets of one draft record.
pub const MAX_RECORD: usize = 512 << 10;
/// The most sealed octets of one attached file.
pub const MAX_ATTACHMENT: usize = 32 << 20;
/// The most sealed octets of all an account's attachments.
pub const QUOTA: u64 = 200 << 20;

/// A file attached to a draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachedFile {
    /// The sealed object holding its bytes.
    pub content: ObjectId,
    /// Its name, as the message will carry it.
    pub name: String,
    /// What the writer's device said it is.
    pub media_type: String,
    /// Its exact length.
    pub size: u64,
}

/// The sealed fields of a draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DraftRecord {
    /// 1.
    pub v: u8,
    /// The draft, so that one cannot be given another's record.
    pub draft: ObjectId,
    /// What it started as: `new`, `reply`, `replyAll` or `forward`.
    pub kind: String,
    /// The id of the identity it is from.
    pub identity: String,
    /// `To` as typed.
    pub to: String,
    /// `Cc` as typed.
    pub cc: String,
    /// `Bcc` as typed.
    pub bcc: String,
    /// The subject.
    pub subject: String,
    /// The text.
    pub body: String,
    /// The identifier replied to.
    pub in_reply_to: Option<String>,
    /// The thread's identifiers.
    pub references: Vec<String>,
    /// The attached files.
    pub attachments: Vec<AttachedFile>,
}

impl DraftRecord {
    /// Seal the record to `recipients`.
    pub fn seal(&self, account: AccountId, recipients: &[[u8; 32]]) -> Result<Sealed> {
        let plain = codec::to_cbor(self)?;
        let sealed = seal::seal(account, PartKind::Draft, &plain, recipients)?;
        if sealed.bytes.len() > MAX_RECORD {
            return Err(Error::Invalid("draft: too long to save"));
        }
        Ok(sealed)
    }

    /// Open the record of draft `draft` of `account`.
    pub fn open(
        device: &dyn X25519Secret,
        account: AccountId,
        draft: ObjectId,
        object: ObjectId,
        sealed: &[u8],
        wraps: &[ObjectWrap],
    ) -> Result<Self> {
        let plain = seal::open(device, account, PartKind::Draft, object, sealed, wraps)?;
        let record: DraftRecord = codec::from_cbor(&plain)?;
        if record.v != 1 || record.draft != draft {
            return Err(Error::Sealed("not the draft that was asked for"));
        }
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::ExchangeKey;

    #[test]
    fn a_record_opens_only_as_its_own_draft() {
        let account = AccountId([1; 16]);
        let key = ExchangeKey::generate();
        let record = DraftRecord {
            v: 1,
            draft: ObjectId([2; 16]),
            kind: "new".into(),
            identity: "i".into(),
            to: "a@example.com".into(),
            cc: String::new(),
            bcc: String::new(),
            subject: "s".into(),
            body: "b".into(),
            in_reply_to: None,
            references: Vec::new(),
            attachments: vec![AttachedFile {
                content: ObjectId([3; 16]),
                name: "a.txt".into(),
                media_type: "text/plain".into(),
                size: 1,
            }],
        };
        let s = record.seal(account, &[key.public()]).unwrap();
        let open = |draft| DraftRecord::open(&key, account, draft, s.object_id, &s.bytes, &s.wraps);
        assert_eq!(open(record.draft).unwrap(), record);
        assert!(open(ObjectId([9; 16])).is_err());
        let mut long = record;
        long.body = "x".repeat(MAX_RECORD);
        assert!(long.seal(account, &[key.public()]).is_err());
    }
}
