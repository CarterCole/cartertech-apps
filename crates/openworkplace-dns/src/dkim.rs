//! DKIM selector slots and public keys.

use data_encoding::BASE64;
use serde::Serialize;

/// The four selector slots: two RSA, two Ed25519.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DkimSlot {
    /// First RSA slot.
    R1,
    /// Second RSA slot.
    R2,
    /// First Ed25519 slot.
    E1,
    /// Second Ed25519 slot.
    E2,
}

impl DkimSlot {
    /// Every slot.
    pub const ALL: [Self; 4] = [Self::R1, Self::R2, Self::E1, Self::E2];

    /// The selector published in DNS.
    pub fn selector(self) -> &'static str {
        match self {
            Self::R1 => "openworkplace-r1",
            Self::R2 => "openworkplace-r2",
            Self::E1 => "openworkplace-e1",
            Self::E2 => "openworkplace-e2",
        }
    }

    /// The algorithm the slot holds.
    pub fn algorithm(self) -> DkimAlgorithm {
        match self {
            Self::R1 | Self::R2 => DkimAlgorithm::Rsa,
            Self::E1 | Self::E2 => DkimAlgorithm::Ed25519,
        }
    }
}

/// DKIM key type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DkimAlgorithm {
    /// `rsa`.
    Rsa,
    /// `ed25519`.
    Ed25519,
}

impl DkimAlgorithm {
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Rsa => "rsa",
            Self::Ed25519 => "ed25519",
        }
    }
}

/// A public key was not usable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    /// Not a DER SubjectPublicKeyInfo with an RSA modulus.
    #[error("not a DER-encoded RSA SubjectPublicKeyInfo")]
    BadRsa,
}

impl KeyError {
    /// Stable machine-readable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRsa => "dkim.bad_rsa_key",
        }
    }
}

/// A public key as DKIM publishes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DkimPublicKey {
    algorithm: DkimAlgorithm,
    bytes: Vec<u8>,
}

impl DkimPublicKey {
    /// An RSA key from its DER SubjectPublicKeyInfo.
    pub fn rsa(spki: Vec<u8>) -> Result<Self, KeyError> {
        rsa_modulus_bits(&spki).ok_or(KeyError::BadRsa)?;
        Ok(Self {
            algorithm: DkimAlgorithm::Rsa,
            bytes: spki,
        })
    }

    /// An Ed25519 key from its 32 raw bytes.
    pub fn ed25519(raw: [u8; 32]) -> Self {
        Self {
            algorithm: DkimAlgorithm::Ed25519,
            bytes: raw.to_vec(),
        }
    }

    /// The key type.
    pub fn algorithm(&self) -> DkimAlgorithm {
        self.algorithm
    }

    /// The `p=` value.
    pub fn to_base64(&self) -> String {
        BASE64.encode(&self.bytes)
    }

    /// The whole TXT value.
    pub fn record_value(&self) -> String {
        format!(
            "v=DKIM1; k={}; p={}",
            self.algorithm.tag(),
            self.to_base64()
        )
    }
}

/// Splits one DER element: (tag, contents, rest).
fn der(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, mut rest) = rest.split_first()?;
    let length = if first < 0x80 {
        usize::from(first)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 3 {
            return None;
        }
        let (digits, after) = rest.split_at_checked(count)?;
        rest = after;
        digits.iter().fold(0, |n, &d| (n << 8) | usize::from(d))
    };
    let (body, rest) = rest.split_at_checked(length)?;
    Some((tag, body, rest))
}

fn expect_der(input: &[u8], wanted: u8) -> Option<(&[u8], &[u8])> {
    let (tag, body, rest) = der(input)?;
    (tag == wanted).then_some((body, rest))
}

/// Length in bits of the modulus of a DER SubjectPublicKeyInfo.
pub(crate) fn rsa_modulus_bits(spki: &[u8]) -> Option<usize> {
    let (outer, _) = expect_der(spki, 0x30)?;
    let (_algorithm, rest) = expect_der(outer, 0x30)?;
    let (bits, _) = expect_der(rest, 0x03)?;
    let (_unused, key) = bits.split_first()?;
    let (key, _) = expect_der(key, 0x30)?;
    let (modulus, _) = expect_der(key, 0x02)?;
    let start = modulus.iter().position(|&b| b != 0)?;
    let significant = modulus.get(start..)?;
    let top = significant.first()?.leading_zeros() as usize;
    Some(significant.len() * 8 - top)
}
