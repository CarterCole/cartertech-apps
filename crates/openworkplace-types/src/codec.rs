//! The binary form of sealed records: strict deterministic DAG-CBOR, optionally inside a
//! zstd frame (`storage.md` section 4.5). Writers choose whether to compress; readers
//! accept both, telling them apart by the zstd magic number, which is not the start of
//! any CBOR map.

use std::io::Read;

use serde::Serialize;
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use crate::{Error, Result};

/// The first bytes of a zstd frame.
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

/// The most a compressed record may expand to.
pub const MAX_RECORD_LEN: u64 = 16 << 20;

/// Encode as deterministic DAG-CBOR.
pub fn to_cbor<T: Serialize>(value: &T) -> Result<Zeroizing<Vec<u8>>> {
    serde_ipld_dagcbor::to_vec(value)
        .map(Zeroizing::new)
        .map_err(|_| Error::Encoding("cannot encode as DAG-CBOR"))
}

/// Decode DAG-CBOR, or a zstd frame holding it.
pub fn from_cbor<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let decompressed;
    let cbor: &[u8] = if bytes.starts_with(&ZSTD_MAGIC) {
        let decoder = ruzstd::decoding::StreamingDecoder::new(bytes)
            .map_err(|_| Error::Encoding("bad zstd frame"))?;
        let mut out = Zeroizing::new(Vec::new());
        decoder
            .take(MAX_RECORD_LEN + 1)
            .read_to_end(&mut out)
            .map_err(|_| Error::Encoding("bad zstd frame"))?;
        if out.len() as u64 > MAX_RECORD_LEN {
            return Err(Error::Encoding("record too large"));
        }
        decompressed = out;
        &decompressed
    } else {
        bytes
    };
    serde_ipld_dagcbor::from_slice(cbor).map_err(|_| Error::Encoding("not a valid record"))
}
