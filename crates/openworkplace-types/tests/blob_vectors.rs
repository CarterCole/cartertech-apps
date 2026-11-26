//! `dm-unixfs-1` golden cases: xorshift64* data, with CIDs that two Kubo versions agreed
//! on (the `drive-mind` project's `golden/files.json`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use openworkplace_types::BlobId;

fn golden(len: usize) -> Vec<u8> {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        out.extend_from_slice(&state.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes());
    }
    out.truncate(len);
    out
}

#[test]
fn matches_the_golden_table() {
    const M: usize = 1 << 20;
    for (len, want) in [
        (
            0,
            "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku",
        ),
        (
            1,
            "bafkreiczjzizvzezgevssqz3pxmks77qndppzouxkw3nluaoqtcsjvt3ay",
        ),
        (
            M - 1,
            "bafkreie2dp3ga5ucxepxj5mow3rwyc4z5o52gykmdtrw4zvecb2u7uslla",
        ),
        (
            M,
            "bafkreiah427eof7heijs3lesvzoqn3wjama466vevlyxlhiaa4nrnfhb34",
        ),
        (
            M + 1,
            "bafybeib5grbnypdlew6g6xog66xg7rjmqjegze3gkhed5z7eogptsgm2ty",
        ),
        (
            2 * M,
            "bafybeihszogno2vhc2slhobwnxzblm274jujk6jmhxmiafmvfwpxqmgg7a",
        ),
        (
            3 * M + 17,
            "bafybeibh3erf7snqlv2oesy6bbwdf64pciwfds5mha3cw7r4ug7dbadbfu",
        ),
        (
            17 * M,
            "bafybeicig4mdv3e63skx6cxcbxq4sw2rmyz5domumnmsroaoznqhzbkbxa",
        ),
    ] {
        let id = BlobId::of(&golden(len)).unwrap();
        assert_eq!(id.to_string(), want, "size {len}");
        assert_eq!(want.parse::<BlobId>().unwrap(), id);
        assert_eq!(BlobId::from_bytes(&id.to_bytes()).unwrap(), id);
    }
}

#[test]
fn refuses_other_cids() {
    for bad in [
        "",
        "b",
        "QmYwAPJzv5CZsnA625s3Xf2nemtYgPpHdWEz79ojWnPbdG",
        "bafy",
    ] {
        assert!(bad.parse::<BlobId>().is_err(), "{bad}");
    }
}
