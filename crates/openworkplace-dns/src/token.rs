//! The ownership token and the domain key.

use data_encoding::BASE32_NOPAD;
use serde::Serialize;

/// A token or key could not be made or read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    /// Not the expected length of base32.
    #[error("not a valid token")]
    Malformed,
    /// The system gave no randomness.
    #[error("the system random number generator failed")]
    Random,
}

impl TokenError {
    /// Stable machine-readable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Malformed => "token.malformed",
            Self::Random => "token.random",
        }
    }
}

fn encode(bytes: &[u8]) -> String {
    BASE32_NOPAD.encode(bytes).to_ascii_lowercase()
}

fn parse<const N: usize>(text: &str) -> Result<String, TokenError> {
    let upper = text.to_ascii_uppercase();
    match BASE32_NOPAD.decode(upper.as_bytes()) {
        Ok(bytes) if bytes.len() == N => Ok(text.to_ascii_lowercase()),
        _ => Err(TokenError::Malformed),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn random<const N: usize>() -> Result<[u8; N], TokenError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| TokenError::Random)?;
    Ok(bytes)
}

/// What a TXT value at the ownership label says about a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProofMatch {
    /// It proves this claim.
    Match,
    /// It is a proof record with another code.
    OtherToken,
    /// It is something else.
    NotAProof,
}

/// The ownership token of one (tenant, domain) claim: 32 random bytes, base32.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct OwnershipToken(String);

impl OwnershipToken {
    /// A new random token. In the browser, use [`Self::from_bytes`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn generate() -> Result<Self, TokenError> {
        random().map(Self::from_bytes)
    }

    /// A token from bytes the caller drew from a secure random source.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(encode(&bytes))
    }

    /// Reads a stored token.
    pub fn parse(text: &str) -> Result<Self, TokenError> {
        parse::<32>(text).map(Self)
    }

    /// The 52 base32 characters.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The TXT value the customer publishes.
    pub fn record_value(&self) -> String {
        format!("token={} expiry=never", self.0)
    }

    /// Reads a TXT value (strings already joined). The `expiry` key does not decide a
    /// persistent proof, so it is ignored.
    pub fn check(&self, value: &str) -> ProofMatch {
        let first = value.split_ascii_whitespace().next();
        match first.and_then(|f| f.strip_prefix("token=")) {
            Some(token) if token.eq_ignore_ascii_case(&self.0) => ProofMatch::Match,
            Some(_) => ProofMatch::OtherToken,
            None => ProofMatch::NotAProof,
        }
    }
}

/// Names a claim's subtree in the operator's hosted zone: 16 random bytes, base32.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct DomainKey(String);

impl DomainKey {
    /// A new random key. In the browser, use [`Self::from_bytes`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn generate() -> Result<Self, TokenError> {
        random().map(Self::from_bytes)
    }

    /// A key from bytes the caller drew from a secure random source.
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(encode(&bytes))
    }

    /// Reads a stored key.
    pub fn parse(text: &str) -> Result<Self, TokenError> {
        parse::<16>(text).map(Self)
    }

    /// The 26 base32 characters.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
