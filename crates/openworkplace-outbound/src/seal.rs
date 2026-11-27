//! Encryption of what the outbound side keeps: XChaCha20-Poly1305 with a random nonce
//! under a key that is not in the database. The associated data names what a ciphertext
//! is and whose, so a row moved elsewhere does not open.

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

const VERSION: u8 = 1;
const NONCE: usize = 24;

/// The server's outbound key.
pub struct OutboundKey(Zeroizing<[u8; 32]>);

/// Sealing or opening failed.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SealError {
    /// No randomness.
    #[error("no randomness")]
    Random,
    /// The ciphertext was not made with this key for this use.
    #[error("the ciphertext does not open with the outbound key")]
    Open,
}

impl OutboundKey {
    /// The key of these bytes, which must be secret and random.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        OutboundKey(Zeroizing::new(bytes))
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(Key::from_slice(self.0.as_slice()))
    }

    /// Seal `plaintext` for the use `context` names.
    pub(crate) fn seal(&self, context: &[&[u8]], plaintext: &[u8]) -> Result<Vec<u8>, SealError> {
        let mut nonce = [0u8; NONCE];
        getrandom::getrandom(&mut nonce).map_err(|_| SealError::Random)?;
        let sealed = self
            .cipher()
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: &associated(context),
                },
            )
            .map_err(|_| SealError::Open)?;
        let mut out = Vec::with_capacity(1 + NONCE + sealed.len());
        out.push(VERSION);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// Open what [`OutboundKey::seal`] made for the same `context`.
    pub(crate) fn open(
        &self,
        context: &[&[u8]],
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, SealError> {
        let (&version, rest) = sealed.split_first().ok_or(SealError::Open)?;
        let (nonce, body) = rest.split_at_checked(NONCE).ok_or(SealError::Open)?;
        if version != VERSION {
            return Err(SealError::Open);
        }
        self.cipher()
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: body,
                    aad: &associated(context),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| SealError::Open)
    }
}

/// Each part with its length first, so no two lists read the same.
fn associated(context: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in context {
        out.extend_from_slice(&(part.len() as u64).to_be_bytes());
        out.extend_from_slice(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_key_and_context_open() {
        let key = OutboundKey::from_bytes([1; 32]);
        let sealed = key.seal(&[b"content", b"a"], b"zebra canary").unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"zebra"));
        assert_ne!(
            sealed,
            key.seal(&[b"content", b"a"], b"zebra canary").unwrap()
        );
        assert_eq!(
            key.open(&[b"content", b"a"], &sealed).unwrap().as_slice(),
            b"zebra canary"
        );
        for context in [&[&b"content"[..], b"b"], &[&b"headers"[..], b"a"]] {
            assert_eq!(key.open(context, &sealed), Err(SealError::Open));
        }
        assert_eq!(
            key.open(&[b"contenta"], &sealed),
            Err(SealError::Open),
            "lengths are bound"
        );
        let other = OutboundKey::from_bytes([2; 32]);
        assert!(other.open(&[b"content", b"a"], &sealed).is_err());
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(key.open(&[b"content", b"a"], &changed).is_err());
        for short in [&sealed[..0], &sealed[..1], &sealed[..20]] {
            assert!(key.open(&[b"content", b"a"], short).is_err());
        }
    }
}
