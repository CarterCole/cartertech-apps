//! Files (`docs/files.md`): the sealed name and info records of a node, and the sealing
//! of file content in parts, so that neither the browser nor the server holds a whole
//! large file. The web client and the tests use this one code.
//!
//! Every object is a Kith vault object under its own content key, with the context
//! `"openworkplace file v1" ‖ 0x00 ‖ owner account id ‖ 0x00 ‖ part`, where part is
//! `name`, `info` or `data`. The owner account is the one the node lives in, which a node
//! never leaves, so moving or sharing it only wraps content keys again.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;
use zeroize::Zeroizing;

use crate::ids::{AccountId, FileNodeId, ObjectId};
use crate::meta::ObjectWrap;
use crate::vault::hpke::X25519Secret;
use crate::vault::object::{self, HEADER_LEN, Header, Opener, Params, Sealer};
use crate::vault::wrap::{self, KeyId, Wrap};
use crate::{Error, Result, codec};

/// The purpose of a content-key wrap.
const PURPOSE: &str = "cek";
/// Plaintext octets in one chunk of a file's content.
const CHUNK: u32 = object::DEFAULT_CHUNK_SIZE;
/// Sealed octets a client puts in one part (the last may be shorter).
pub const PART_BYTES: usize = 4 << 20;
/// The most sealed octets a server takes as one part.
pub const MAX_PART: usize = (8 << 20) + (64 << 10);
/// The most parts of one file.
pub const MAX_PARTS: u32 = 1024;
/// The largest file, in octets.
pub const MAX_FILE: u64 = 2 << 30;
/// The longest name of a node, in octets of UTF-8.
pub const MAX_NAME: usize = 255;
/// The longest media type kept.
const MAX_MEDIA_TYPE: usize = 127;

/// Which sealed object of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePart {
    /// The [`NameRecord`].
    Name,
    /// The [`InfoRecord`] of one version.
    Info,
    /// The content of one version.
    Data,
}

/// The application context of a file object in `owner`'s account.
pub fn context(owner: AccountId, part: FilePart) -> Vec<u8> {
    let label: &[u8] = match part {
        FilePart::Name => b"name",
        FilePart::Info => b"info",
        FilePart::Data => b"data",
    };
    [&b"openworkplace file v1\0"[..], &owner.0, b"\0", label].concat()
}

/// The context a content key's wraps are bound to (generation 0, the only one here).
fn wrap_context(object: ObjectId, context: &[u8]) -> Vec<u8> {
    [&object.0[..], &0u32.to_be_bytes(), context].concat()
}

/// The sealed name of a node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NameRecord {
    /// 1.
    pub v: u8,
    /// The node it names, so that a name cannot be moved to another node.
    pub node: FileNodeId,
    /// The name.
    pub name: String,
}

/// The sealed description of one version of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InfoRecord {
    /// 1.
    pub v: u8,
    /// The file.
    pub node: FileNodeId,
    /// The content object, so that one version cannot be given another's content.
    pub content: ObjectId,
    /// The exact length of the content.
    pub size: u64,
    /// What the writer's device said the content is. Never trusted to run anything.
    pub media_type: String,
    /// When the writer's copy was last changed, in Unix seconds.
    pub modified: i64,
}

impl NameRecord {
    /// The record naming `node`, if the name is one a node may have.
    pub fn new(node: FileNodeId, name: &str) -> Result<Self> {
        check_name(name)?;
        Ok(NameRecord {
            v: 1,
            node,
            name: name.to_owned(),
        })
    }
}

impl InfoRecord {
    /// The record of a version of `node`.
    pub fn new(
        node: FileNodeId,
        content: ObjectId,
        size: u64,
        media_type: &str,
        modified: i64,
    ) -> Self {
        InfoRecord {
            v: 1,
            node,
            content,
            size,
            media_type: if media_type.len() <= MAX_MEDIA_TYPE
                && media_type.bytes().all(|b| b.is_ascii_graphic())
            {
                media_type.to_ascii_lowercase()
            } else {
                String::new()
            },
            modified,
        }
    }
}

/// A character that changes how the text around it is shown, which a name does not
/// need and which can disguise one.
fn disguises(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// Whether a node may be called `name`: 1 to 255 octets, no slash, not `.` or `..`, no
/// control or direction characters, no space at either end.
pub fn check_name(name: &str) -> Result<()> {
    let fits = !name.is_empty()
        && name.len() <= MAX_NAME
        && name != "."
        && name != ".."
        && name.trim() == name
        && !name.chars().any(|c| c == '/' || c == '\\' || disguises(c));
    if fits {
        Ok(())
    } else {
        Err(Error::Invalid("file name"))
    }
}

/// A name as it may be shown or given to a download, whatever a record holds: what
/// [`check_name`] refuses is replaced.
pub fn shown_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || disguises(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    while out.len() > MAX_NAME {
        out.pop();
    }
    match out.trim() {
        "" | "." | ".." => "unnamed".to_owned(),
        trimmed => trimmed.to_owned(),
    }
}

/// The content key of one object, in memory only.
pub struct ContentKey {
    /// The object it seals.
    pub object: ObjectId,
    cek: Zeroizing<[u8; 32]>,
}

impl std::fmt::Debug for ContentKey {
    /// Never the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContentKey")
            .field("object", &self.object)
            .finish_non_exhaustive()
    }
}

impl ContentKey {
    /// A fresh key for a fresh object.
    pub fn random() -> Result<Self> {
        let mut cek = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(cek.as_mut_slice()).map_err(|_| Error::Random)?;
        Ok(ContentKey {
            object: ObjectId::random()?,
            cek,
        })
    }

    /// The key of `object`, from whichever of `wraps` one of `keys` opens.
    pub fn unwrap(
        owner: AccountId,
        part: FilePart,
        object: ObjectId,
        wraps: &[ObjectWrap],
        keys: &[&dyn X25519Secret],
    ) -> Result<Self> {
        let ctx = wrap_context(object, &context(owner, part));
        for key in keys {
            let me = KeyId::of(&key.public());
            let mine = wraps
                .iter()
                .filter(|w| w.object_id == object)
                .filter_map(|w| Wrap::from_bytes(&w.wrap).ok())
                .find(|w| w.key_id == me);
            if let Some(mine) = mine {
                let cek = Zeroizing::new(mine.open(*key, PURPOSE, &ctx)?);
                return Ok(ContentKey { object, cek });
            }
        }
        Err(Error::NoWrap)
    }

    /// The key wrapped to each of `recipients`, of which there must be at least one.
    pub fn wrap(
        &self,
        owner: AccountId,
        part: FilePart,
        recipients: &[[u8; 32]],
    ) -> Result<Vec<ObjectWrap>> {
        if recipients.is_empty() {
            return Err(Error::Invalid("recipient list: empty"));
        }
        let ctx = wrap_context(self.object, &context(owner, part));
        Ok(wrap::wrap(&self.cek, recipients, PURPOSE, &ctx)?
            .into_iter()
            .map(|w| ObjectWrap {
                object_id: self.object,
                wrap: ByteBuf::from(w.to_bytes()),
            })
            .collect())
    }

    /// Seal a small record under this key.
    pub fn seal_record<T: Serialize>(
        &self,
        owner: AccountId,
        part: FilePart,
        record: &T,
    ) -> Result<Vec<u8>> {
        let plain = codec::to_cbor(record)?;
        Ok(object::seal(
            &self.cek,
            &Params::new(self.object.0),
            &context(owner, part),
            &plain,
        )?)
    }

    /// Open a small record sealed under this key.
    pub fn open_record<T: DeserializeOwned>(
        &self,
        owner: AccountId,
        part: FilePart,
        sealed: &[u8],
    ) -> Result<T> {
        check_header(sealed, self.object)?;
        let (_, plain) = object::open(&self.cek, &context(owner, part), sealed)?;
        let plain = Zeroizing::new(plain);
        codec::from_cbor(&plain)
    }

    /// Start sealing `len` octets of a file of `owner` into parts.
    pub fn part_sealer(&self, owner: AccountId, len: u64) -> Result<PartSealer> {
        if len > MAX_FILE {
            return Err(Error::Invalid("file size"));
        }
        let params = Params {
            object_id: self.object.0,
            key_generation: 0,
            chunk_size: CHUNK,
        };
        let (sealer, header) =
            Sealer::new(&self.cek, &params, &context(owner, FilePart::Data), len)?;
        Ok(PartSealer {
            sealer,
            pending: header.to_vec(),
        })
    }

    /// Start opening a file of `owner` from its parts, in order.
    pub fn part_opener(&self, owner: AccountId) -> PartOpener {
        PartOpener {
            cek: self.cek.clone(),
            object: self.object,
            context: context(owner, FilePart::Data),
            start: Vec::new(),
            opener: None,
        }
    }
}

/// The header of a sealed object that should be `object`, at generation 0.
pub fn check_header(sealed: &[u8], object: ObjectId) -> Result<Header> {
    let header = Header::parse(sealed)?;
    if header.object_id != object.0 || header.key_generation != 0 {
        return Err(Error::Sealed("not the object that was asked for"));
    }
    Ok(header)
}

/// A sealed record and the wraps of its key.
#[derive(Debug, Clone)]
pub struct SealedRecord {
    /// The id in the header.
    pub object_id: ObjectId,
    /// Header and chunks.
    pub bytes: Vec<u8>,
    /// One per recipient key.
    pub wraps: Vec<ObjectWrap>,
}

/// Seal a name or info record under a fresh key, wrapped to `recipients`.
pub fn seal_record<T: Serialize>(
    owner: AccountId,
    part: FilePart,
    record: &T,
    recipients: &[[u8; 32]],
) -> Result<SealedRecord> {
    let key = ContentKey::random()?;
    Ok(SealedRecord {
        object_id: key.object,
        bytes: key.seal_record(owner, part, record)?,
        wraps: key.wrap(owner, part, recipients)?,
    })
}

/// Open the name of `node`.
pub fn open_name(
    owner: AccountId,
    node: FileNodeId,
    object: ObjectId,
    sealed: &[u8],
    wraps: &[ObjectWrap],
    keys: &[&dyn X25519Secret],
) -> Result<NameRecord> {
    let key = ContentKey::unwrap(owner, FilePart::Name, object, wraps, keys)?;
    let record: NameRecord = key.open_record(owner, FilePart::Name, sealed)?;
    if record.v != 1 || record.node != node {
        return Err(Error::Sealed("the name is of another node"));
    }
    Ok(record)
}

/// Open the description of a version of `node` whose content is `content`.
pub fn open_info(
    owner: AccountId,
    node: FileNodeId,
    content: ObjectId,
    object: ObjectId,
    sealed: &[u8],
    wraps: &[ObjectWrap],
    keys: &[&dyn X25519Secret],
) -> Result<InfoRecord> {
    let key = ContentKey::unwrap(owner, FilePart::Info, object, wraps, keys)?;
    let record: InfoRecord = key.open_record(owner, FilePart::Info, sealed)?;
    if record.v != 1 || record.node != node || record.content != content {
        return Err(Error::Sealed("the description is of another version"));
    }
    Ok(record)
}

/// Seals a file's content as it is read, handing out parts of [`PART_BYTES`].
pub struct PartSealer {
    sealer: Sealer,
    pending: Vec<u8>,
}

impl PartSealer {
    /// Add content; returns the parts it completed.
    pub fn push(&mut self, plain: &[u8]) -> Result<Vec<Vec<u8>>> {
        let sealed = self.sealer.update(plain)?;
        self.pending.extend_from_slice(&sealed);
        let mut parts = Vec::new();
        while self.pending.len() >= PART_BYTES {
            let rest = self.pending.split_off(PART_BYTES);
            parts.push(std::mem::replace(&mut self.pending, rest));
        }
        Ok(parts)
    }

    /// The remaining parts. Fails unless exactly the length given was added.
    pub fn finish(self) -> Result<Vec<Vec<u8>>> {
        let mut pending = self.pending;
        pending.extend(self.sealer.finish()?);
        Ok(pending.chunks(PART_BYTES).map(<[u8]>::to_vec).collect())
    }
}

/// Opens a file's content part by part. Nothing is released before its chunk verified,
/// and [`PartOpener::finish`] fails on a truncated file: keep nothing until it succeeds.
pub struct PartOpener {
    cek: Zeroizing<[u8; 32]>,
    object: ObjectId,
    context: Vec<u8>,
    /// What has arrived of the header.
    start: Vec<u8>,
    opener: Option<Opener>,
}

impl PartOpener {
    /// Add the next sealed octets; returns the content they completed.
    pub fn push(&mut self, sealed: &[u8]) -> Result<Vec<u8>> {
        if let Some(opener) = &mut self.opener {
            return Ok(opener.update(sealed)?);
        }
        self.start.extend_from_slice(sealed);
        if self.start.len() < HEADER_LEN {
            return Ok(Vec::new());
        }
        check_header(&self.start, self.object)?;
        let mut opener = Opener::new(&self.cek, &self.start, &self.context)?;
        let rest = self.start.get(HEADER_LEN..).unwrap_or_default();
        let plain = opener.update(rest)?;
        self.opener = Some(opener);
        self.start = Vec::new();
        Ok(plain)
    }

    /// The rest of the content, once every part was added.
    pub fn finish(self) -> Result<Vec<u8>> {
        let opener = self.opener.ok_or(Error::Sealed("the file is truncated"))?;
        Ok(opener.finish()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::ExchangeKey;

    fn sealed(key: &ContentKey, owner: AccountId, data: &[u8], step: usize) -> Vec<Vec<u8>> {
        let mut s = key.part_sealer(owner, data.len() as u64).unwrap();
        let mut parts = Vec::new();
        for piece in data.chunks(step.max(1)) {
            parts.extend(s.push(piece).unwrap());
        }
        parts.extend(s.finish().unwrap());
        parts
    }

    fn opened(key: &ContentKey, owner: AccountId, parts: &[Vec<u8>]) -> Result<Vec<u8>> {
        let mut o = key.part_opener(owner);
        let mut out = Vec::new();
        for part in parts {
            out.extend(o.push(part)?);
        }
        out.extend(o.finish()?);
        Ok(out)
    }

    #[test]
    fn content_goes_through_parts_and_back() {
        let owner = AccountId([1; 16]);
        let key = ContentKey::random().unwrap();
        for len in [0, 1, 70_000, PART_BYTES - 200, 2 * PART_BYTES + 12_345] {
            let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let parts = sealed(&key, owner, &data, 1 << 20);
            assert!(parts.iter().all(|p| p.len() <= PART_BYTES));
            assert_eq!(opened(&key, owner, &parts).unwrap(), data, "{len}");
            // Whatever the pieces the sealed octets arrive in.
            let whole = parts.concat();
            let small: Vec<Vec<u8>> = whole.chunks(40 + len / 7).map(<[u8]>::to_vec).collect();
            assert_eq!(opened(&key, owner, &small).unwrap(), data);
        }
    }

    #[test]
    fn a_changed_missing_or_foreign_part_is_refused() {
        let owner = AccountId([1; 16]);
        let key = ContentKey::random().unwrap();
        let data = vec![9u8; PART_BYTES + 100_000];
        let parts = sealed(&key, owner, &data, 1 << 16);
        assert_eq!(parts.len(), 2);
        assert!(opened(&key, owner, &parts[..1]).is_err(), "truncated");
        assert!(
            opened(&key, owner, &[parts[1].clone(), parts[0].clone()]).is_err(),
            "reordered"
        );
        assert!(opened(&key, AccountId([2; 16]), &parts).is_err(), "moved");
        let other = ContentKey::random().unwrap();
        assert!(opened(&other, owner, &parts).is_err());
        let mut changed = parts.clone();
        changed[1][500] ^= 1;
        assert!(opened(&key, owner, &changed).is_err());
        assert!(key.part_sealer(owner, MAX_FILE + 1).is_err());
    }

    #[test]
    fn records_open_only_as_what_they_are() {
        let owner = AccountId([1; 16]);
        let (a, b, other) = (
            ExchangeKey::generate(),
            ExchangeKey::generate(),
            ExchangeKey::generate(),
        );
        let node = FileNodeId(7);
        let name = NameRecord::new(node, "Plan.pdf").unwrap();
        let s = seal_record(owner, FilePart::Name, &name, &[a.public(), b.public()]).unwrap();
        for k in [&a, &b] {
            let got = open_name(owner, node, s.object_id, &s.bytes, &s.wraps, &[k]).unwrap();
            assert_eq!(got, name);
        }
        let open = |owner, node, keys: &[&dyn X25519Secret]| {
            open_name(owner, node, s.object_id, &s.bytes, &s.wraps, keys)
        };
        assert!(matches!(open(owner, node, &[&other]), Err(Error::NoWrap)));
        assert!(open(owner, FileNodeId(8), &[&a]).is_err());
        assert!(open(AccountId([2; 16]), node, &[&a]).is_err());

        let content = ObjectId([5; 16]);
        let info = InfoRecord::new(node, content, 3, "Text/Plain", 10);
        assert_eq!(info.media_type, "text/plain");
        let i = seal_record(owner, FilePart::Info, &info, &[a.public()]).unwrap();
        let open =
            |content| open_info(owner, node, content, i.object_id, &i.bytes, &i.wraps, &[&a]);
        assert_eq!(open(content).unwrap(), info);
        assert!(open(ObjectId([6; 16])).is_err());
    }

    #[test]
    fn a_key_is_wrapped_again_for_others() {
        let owner = AccountId([1; 16]);
        let (mine, ring) = (ExchangeKey::generate(), ExchangeKey::generate());
        let key = ContentKey::random().unwrap();
        let wraps = key.wrap(owner, FilePart::Data, &[mine.public()]).unwrap();
        let again = ContentKey::unwrap(owner, FilePart::Data, key.object, &wraps, &[&mine])
            .unwrap()
            .wrap(owner, FilePart::Data, &[ring.public()])
            .unwrap();
        let parts = sealed(&key, owner, b"content", 3);
        let theirs =
            ContentKey::unwrap(owner, FilePart::Data, key.object, &again, &[&ring]).unwrap();
        assert_eq!(opened(&theirs, owner, &parts).unwrap(), b"content");
        // A wrap says which part it was made for.
        assert!(ContentKey::unwrap(owner, FilePart::Name, key.object, &again, &[&ring]).is_err());
    }

    #[test]
    fn names_that_could_mislead_are_refused() {
        for good in ["a", "Report 2026.pdf", "résumé", "..hidden", "...", "a b"] {
            check_name(good).unwrap();
        }
        let long = "x".repeat(MAX_NAME + 1);
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "a\nb",
            "a\u{202e}fdp.exe",
            " a",
            "a ",
            "\u{200b}",
            &long,
        ] {
            assert!(check_name(bad).is_err(), "{bad:?}");
            check_name(&shown_name(bad)).unwrap();
        }
        assert_eq!(shown_name("a/\u{202e}b"), "a__b");
        assert_eq!(shown_name(".."), "unnamed");
    }
}
