//! Saved drafts in the web client (`docs/drafts.md`): what the server lists, what this
//! browser can open of it, and the sealed objects of a save. No browser calls here.

use openworkplace_types::drafts::DraftRecord;
use openworkplace_types::meta::ObjectWrap;
use openworkplace_types::seal::{self, PartKind};
use openworkplace_types::vault::ExchangeKey;
use openworkplace_types::{AccountId, ObjectId};
use serde::Deserialize;
use serde_bytes::ByteBuf;
use serde_json::{Value, json};

use crate::api::{self, Failure};
use crate::compose::{Attached, Stored};
use crate::draft::Draft;

/// Where drafts are listed and saved.
pub const URL: &str = "/api/drafts";

/// A sealed record as listed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    /// Its object.
    pub object_id: ObjectId,
    /// Its bytes, base64url.
    pub data: String,
}

/// A key wrap as listed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wrapped {
    /// The object.
    pub object_id: ObjectId,
    /// The wrap, base64url.
    pub wrap: String,
}

/// A draft as the server lists it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Listed {
    /// Its id.
    pub id: ObjectId,
    /// The saved revision.
    pub revision: u32,
    /// When, in Unix seconds.
    pub saved: i64,
    /// The sealed fields.
    pub record: Record,
    /// The wraps for this device's keys.
    pub wraps: Vec<Wrapped>,
}

/// The drafts of a listing, newest first.
pub fn listed(answer: Value) -> Result<Vec<Listed>, Failure> {
    let list = answer.get("drafts").cloned().unwrap_or_default();
    api::shape(list, "the drafts")
}

impl Listed {
    /// The wraps this device was given.
    pub fn wraps(&self) -> Vec<ObjectWrap> {
        self.wraps
            .iter()
            .filter_map(|w| {
                Some(ObjectWrap {
                    object_id: w.object_id,
                    wrap: ByteBuf::from(api::bytes(&w.wrap).ok()?),
                })
            })
            .collect()
    }

    /// The fields, if one of `keys` opens them.
    pub fn open(
        &self,
        account: AccountId,
        keys: &[ExchangeKey],
    ) -> Result<DraftRecord, &'static str> {
        const DAMAGED: &str = "This draft is damaged and cannot be opened.";
        let data = api::bytes(&self.record.data).map_err(|_| DAMAGED)?;
        let wraps = self.wraps();
        for key in keys {
            match DraftRecord::open(key, account, self.id, self.record.object_id, &data, &wraps) {
                Ok(record) => return Ok(record),
                Err(openworkplace_types::Error::NoWrap) => {}
                Err(_) => return Err(DAMAGED),
            }
        }
        Err(
            "Saved before this browser had a key. Open and change it in the browser that \
             wrote it, and it can be read here.",
        )
    }
}

/// An attachment's bytes from its sealed copy, if one of `keys` opens it.
pub fn open_attachment(
    account: AccountId,
    keys: &[ExchangeKey],
    object: ObjectId,
    sealed: &[u8],
    wraps: &[ObjectWrap],
) -> Option<Vec<u8>> {
    keys.iter().find_map(|key| {
        let plain = seal::open(key, account, PartKind::Attachment, object, sealed, wraps).ok()?;
        Some(plain.to_vec())
    })
}

/// A file sealed to be uploaded: where it goes, and the bytes to put there.
pub fn seal_attachment(
    account: AccountId,
    file: &Attached,
    keys: &[[u8; 32]],
) -> Result<(Stored, Vec<u8>), String> {
    let data = file.data.as_ref().ok_or("its bytes are not here")?;
    let sealed =
        seal::seal(account, PartKind::Attachment, data, keys).map_err(|e| e.to_string())?;
    Ok((
        Stored {
            object: sealed.object_id,
            wraps: sealed.wraps,
        },
        sealed.bytes,
    ))
}

/// Where an attachment is uploaded and downloaded.
pub fn attachment_url(object: ObjectId) -> String {
    format!("{URL}/attachments/{object}")
}

/// The body of a save of `draft`, whose attachments have all been uploaded.
pub fn save_body(
    account: AccountId,
    id: ObjectId,
    base: Option<u32>,
    draft: &Draft,
    keys: &[[u8; 32]],
) -> Result<Value, String> {
    let record = draft.record(id);
    let sealed = record.seal(account, keys).map_err(|e| e.to_string())?;
    let attached = draft
        .attachments
        .iter()
        .filter_map(|a| a.stored.as_ref())
        .flat_map(|s| &s.wraps);
    let wraps: Vec<Value> = sealed
        .wraps
        .iter()
        .chain(attached)
        .map(|w| json!({"objectId": w.object_id, "wrap": api::base64url(&w.wrap)}))
        .collect();
    let attachments: Vec<ObjectId> = record.attachments.iter().map(|a| a.content).collect();
    Ok(json!({
        "base": base,
        "record": {"objectId": sealed.object_id, "data": api::base64url(&sealed.bytes)},
        "attachments": attachments,
        "wraps": wraps,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_is_read_back_from_a_listing() {
        let account = AccountId([1; 16]);
        let key = ExchangeKey::generate();
        let id = ObjectId([2; 16]);
        let mut draft = Draft::new(&[]);
        draft.subject = "s".into();
        let file = Attached::new("a.txt", "text/plain", b"abc".to_vec());
        let (stored, bytes) = seal_attachment(
            account,
            &file,
            &[openworkplace_types::vault::hpke::X25519Secret::public(&key)],
        )
        .unwrap();
        let object = stored.object;
        draft.attachments = vec![Attached {
            stored: Some(stored),
            ..file
        }];
        let public = openworkplace_types::vault::hpke::X25519Secret::public(&key);
        let body = save_body(account, id, None, &draft, &[public]).unwrap();
        let found = listed(json!({"drafts": [{
            "id": id, "revision": 1, "saved": 5, "record": body["record"],
            "attachments": [], "wraps": body["wraps"],
        }]}))
        .unwrap();
        let record = found[0].open(account, std::slice::from_ref(&key)).unwrap();
        assert_eq!(record, draft.record(id));
        assert_eq!(
            open_attachment(
                account,
                std::slice::from_ref(&key),
                object,
                &bytes,
                &found[0].wraps()
            ),
            Some(b"abc".to_vec())
        );
        assert!(found[0].open(account, &[ExchangeKey::generate()]).is_err());
    }
}
