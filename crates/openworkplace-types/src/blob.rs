//! Blob ids: the content address of stored, sealed bytes (`storage.md` sections 5.2 and
//! 5.3). A CIDv1 over sha2-256 in the `dm-unixfs-1` layout: one `raw` block up to 1 MiB,
//! and above that a dag-pb stem over 1 MiB raw leaves.

use std::fmt;
use std::str::FromStr;

use ipld_core::cid::Cid;
use ipld_core::cid::multihash::Multihash;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};

use crate::ids::{base32_lower, base32_lower_decode};
use crate::{Error, Result};

const LEAF: usize = 1 << 20;
const MAX_LINKS: usize = 1024;
const RAW: u64 = 0x55;
const DAG_PB: u64 = 0x70;
const SHA2_256: u64 = 0x12;

/// The JMAP `blobId` of a whole stored object.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlobId(Cid);

fn cid(codec: u64, block: &[u8]) -> Result<Cid> {
    let digest = Sha256::digest(block);
    let mh = Multihash::<64>::wrap(SHA2_256, &digest).map_err(|_| Error::Encoding("multihash"))?;
    Ok(Cid::new_v1(codec, mh))
}

fn varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push((n as u8) | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

/// A length-delimited protobuf field.
fn field_bytes(out: &mut Vec<u8>, number: u64, bytes: &[u8]) {
    varint(out, number << 3 | 2);
    varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn field_varint(out: &mut Vec<u8>, number: u64, n: u64) {
    varint(out, number << 3);
    varint(out, n);
}

impl BlobId {
    /// The id of `bytes`. Objects over 1 GiB need a second tree level, which this
    /// version does not build.
    pub fn of(bytes: &[u8]) -> Result<Self> {
        if bytes.len() <= LEAF {
            return cid(RAW, bytes).map(BlobId);
        }
        if bytes.len().div_ceil(LEAF) > MAX_LINKS {
            return Err(Error::Invalid("blob over 1 GiB"));
        }
        // PBNode, links first: Links (field 2), then Data (field 1).
        let mut node = Vec::new();
        // UnixFS Data: Type = File (2), filesize, then one blocksize per link.
        let mut unixfs = Vec::new();
        field_varint(&mut unixfs, 1, 2);
        field_varint(&mut unixfs, 3, bytes.len() as u64);
        for leaf in bytes.chunks(LEAF) {
            let mut link = Vec::new();
            field_bytes(&mut link, 1, &cid(RAW, leaf)?.to_bytes());
            field_bytes(&mut link, 2, b"");
            field_varint(&mut link, 3, leaf.len() as u64);
            field_bytes(&mut node, 2, &link);
            field_varint(&mut unixfs, 4, leaf.len() as u64);
        }
        field_bytes(&mut node, 1, &unixfs);
        cid(DAG_PB, &node).map(BlobId)
    }

    /// The CID, as the sealed records link it (CBOR tag 42).
    pub fn cid(&self) -> Cid {
        self.0
    }

    /// The binary CID.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.to_bytes()
    }

    /// A CID of this profile: version 1, sha2-256, `raw` or `dag-pb`.
    pub fn from_cid(c: Cid) -> Result<Self> {
        let ok = c.version() == ipld_core::cid::Version::V1
            && c.hash().code() == SHA2_256
            && c.hash().size() == 32
            && (c.codec() == RAW || c.codec() == DAG_PB);
        ok.then_some(BlobId(c)).ok_or(Error::Invalid("blob id"))
    }

    /// Parse the binary CID.
    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        let c = Cid::try_from(b).map_err(|_| Error::Invalid("blob id"))?;
        if c.to_bytes() != b {
            return Err(Error::Invalid("blob id"));
        }
        Self::from_cid(c)
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "b{}", base32_lower(&self.0.to_bytes()))
    }
}

impl fmt::Debug for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlobId({self})")
    }
}

impl FromStr for BlobId {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let bytes = s
            .strip_prefix('b')
            .and_then(base32_lower_decode)
            .ok_or(Error::Invalid("blob id"))?;
        Self::from_bytes(&bytes)
    }
}

impl Serialize for BlobId {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for BlobId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}
