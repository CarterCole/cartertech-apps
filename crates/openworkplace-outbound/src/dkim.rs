//! DKIM keys and signatures (`mail.md` section 5.5): RSA-2048 and Ed25519 per domain,
//! private halves sealed at rest, `relaxed/relaxed`, the report's header set with
//! oversigning, signatures good for seven days.

use std::collections::BTreeMap;
use std::time::Duration;

use mail_auth::crypto::{Algorithm, CryptoError, Ed25519Key, Sha256, SigningKey};
use mail_auth::dkim::{Canonicalization, DkimSigner};
use mail_auth::headers::{HeaderWriter, Writable};
use openworkplace_dns::{DkimAlgorithm, DkimPublicKey, DkimSlot};
use openworkplace_mail::split_header;
use openworkplace_store::{CrossTenant, NewDkimKey, Outbox, PgStore};
use openworkplace_types::TenantId;
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
use zeroize::Zeroizing;

use crate::OutboundKey;

const RSA_BITS: usize = 2048;
const LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// The slots signed with. Rotation into the other two is not built.
const ACTIVE: [DkimSlot; 2] = [DkimSlot::R1, DkimSlot::E1];

/// Signed when present.
pub const SIGNED_HEADERS: [&str; 29] = [
    "From",
    "Sender",
    "Reply-To",
    "To",
    "Cc",
    "Subject",
    "Date",
    "Message-ID",
    "In-Reply-To",
    "References",
    "MIME-Version",
    "Content-Type",
    "Content-Transfer-Encoding",
    "Content-Disposition",
    "List-Id",
    "List-Unsubscribe",
    "List-Unsubscribe-Post",
    "List-Post",
    "List-Help",
    "List-Subscribe",
    "List-Owner",
    "List-Archive",
    "Feedback-ID",
    "Auto-Submitted",
    "TLS-Required",
    "Resent-Date",
    "Resent-From",
    "Resent-To",
    "Resent-Cc",
];

/// Listed once more than present, so that none can be added.
pub const OVERSIGNED_HEADERS: [&str; 12] = [
    "From",
    "Sender",
    "Reply-To",
    "To",
    "Cc",
    "Subject",
    "Date",
    "Message-ID",
    "In-Reply-To",
    "References",
    "MIME-Version",
    "Content-Type",
];

/// Why keys cannot be made or used.
#[derive(Debug, thiserror::Error)]
pub enum DkimError {
    /// A key could not be generated or sealed.
    #[error("cannot make a DKIM key")]
    Generate,
    /// A stored key does not open or parse.
    #[error("a stored DKIM key cannot be used: is this the outbound key it was made with?")]
    Key,
    /// Signing failed.
    #[error("DKIM signing failed")]
    Sign,
    /// Storage failed.
    #[error(transparent)]
    Store(#[from] openworkplace_store::Error),
}

impl DkimError {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            DkimError::Generate => "dkim_generate",
            DkimError::Key => "dkim_key",
            DkimError::Sign => "dkim_sign",
            DkimError::Store(e) => e.code(),
        }
    }
}

fn context(domain: &str, slot: DkimSlot) -> [&[u8]; 3] {
    [
        b"openworkplace dkim v1",
        domain.as_bytes(),
        slot.selector().as_bytes(),
    ]
}

fn slot_name(slot: DkimSlot) -> &'static str {
    match slot {
        DkimSlot::R1 => "r1",
        DkimSlot::R2 => "r2",
        DkimSlot::E1 => "e1",
        DkimSlot::E2 => "e2",
    }
}

fn slot_of(name: &str) -> Option<DkimSlot> {
    DkimSlot::ALL.into_iter().find(|s| slot_name(*s) == name)
}

/// Make the two keys of a domain. CPU-bound.
fn generate(key: &OutboundKey, domain: &str) -> Result<Vec<NewDkimKey>, DkimError> {
    let failed = || DkimError::Generate;
    let rsa =
        rsa::RsaPrivateKey::new(&mut rsa::rand_core::OsRng, RSA_BITS).map_err(|_| failed())?;
    let rsa_private = rsa.to_pkcs8_der().map_err(|_| failed())?;
    let rsa_public = rsa
        .to_public_key()
        .to_public_key_der()
        .map_err(|_| failed())?;
    let ed_private = Zeroizing::new(Ed25519Key::generate_pkcs8().map_err(|_| failed())?);
    let ed_public = Ed25519Key::from_pkcs8_der(&ed_private)
        .map_err(|_| failed())?
        .public_key();
    [
        (DkimSlot::R1, rsa_public.into_vec(), rsa_private.as_bytes()),
        (DkimSlot::E1, ed_public, ed_private.as_slice()),
    ]
    .into_iter()
    .map(|(slot, public_key, private)| {
        Ok(NewDkimKey {
            slot: slot_name(slot).to_owned(),
            public_key,
            private: key
                .seal(&context(domain, slot), private)
                .map_err(|_| failed())?,
        })
    })
    .collect()
}

/// Make and keep the keys of a domain for a tenant. Fails with
/// [`openworkplace_store::Error::KeyExists`] if the domain has keys.
pub async fn create_domain_keys(
    store: &PgStore,
    key: &OutboundKey,
    tenant: TenantId,
    domain: &str,
) -> Result<(), DkimError> {
    let domain = domain.to_ascii_lowercase();
    // Not worth generating if it cannot be kept.
    if !store.dkim_keys(&domain).await?.is_empty() {
        return Err(openworkplace_store::Error::KeyExists.into());
    }
    let new = generate(key, &domain)?;
    store.add_dkim_keys(tenant, &domain, &new).await?;
    Ok(())
}

/// The public keys of a domain, as the DNS record generator takes them.
pub async fn public_keys(
    store: &PgStore,
    domain: &str,
) -> Result<BTreeMap<DkimSlot, DkimPublicKey>, DkimError> {
    store
        .dkim_keys(&domain.to_ascii_lowercase())
        .await?
        .into_iter()
        .map(|k| {
            let slot = slot_of(&k.slot).ok_or(DkimError::Key)?;
            let public = match slot.algorithm() {
                DkimAlgorithm::Rsa => {
                    DkimPublicKey::rsa(k.public_key).map_err(|_| DkimError::Key)?
                }
                DkimAlgorithm::Ed25519 => DkimPublicKey::ed25519(
                    <[u8; 32]>::try_from(k.public_key).map_err(|_| DkimError::Key)?,
                ),
            };
            Ok((slot, public))
        })
        .collect()
}

/// An RSA key that signs with ring.
struct RingRsa<'a>(&'a RsaKeyPair);

impl SigningKey for RingRsa<'_> {
    type Hasher = Sha256;

    fn sign(&self, input: impl Writable) -> mail_auth::Result<Vec<u8>> {
        let mut data = Vec::new();
        input.write(&mut data);
        let mut signature = vec![0; self.0.public().modulus_len()];
        self.0
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                &data,
                &mut signature,
            )
            .map_err(|_| {
                mail_auth::Error::Crypto(CryptoError::Library("RSA signing failed".to_owned()))
            })?;
        Ok(signature)
    }

    fn algorithm(&self) -> Algorithm {
        Algorithm::RsaSha256
    }
}

/// A borrowed Ed25519 key.
struct Ed<'a>(&'a Ed25519Key);

impl SigningKey for Ed<'_> {
    type Hasher = Sha256;

    fn sign(&self, input: impl Writable) -> mail_auth::Result<Vec<u8>> {
        self.0.sign(input)
    }

    fn algorithm(&self) -> Algorithm {
        Algorithm::Ed25519Sha256
    }
}

enum Private {
    Rsa(Box<RsaKeyPair>),
    Ed25519(Box<Ed25519Key>),
}

/// One `DKIM-Signature` field.
fn signature(
    key: impl SigningKey,
    domain: &str,
    selector: &str,
    headers: &[&str],
    message: &[u8],
) -> Result<String, DkimError> {
    DkimSigner::from_key(key)
        .domain(domain)
        .selector(selector)
        .headers(headers.iter().copied())
        .header_canonicalization(Canonicalization::Relaxed)
        .body_canonicalization(Canonicalization::Relaxed)
        .expiration(LIFETIME)
        .sign(message)
        .map(|s| s.to_header())
        .map_err(|_| DkimError::Sign)
}

/// The signing keys of one domain, opened.
pub(crate) struct Signers {
    domain: String,
    keys: Vec<(DkimSlot, Private)>,
}

impl Signers {
    /// The active keys of a domain; none if it has none.
    pub(crate) async fn load(
        store: &PgStore,
        key: &OutboundKey,
        domain: &str,
    ) -> Result<Signers, DkimError> {
        let mut keys = Vec::new();
        for stored in store.dkim_keys(domain).await? {
            let slot = slot_of(&stored.slot).ok_or(DkimError::Key)?;
            if !ACTIVE.contains(&slot) {
                continue;
            }
            let private = key
                .open(&context(domain, slot), &stored.private)
                .map_err(|_| DkimError::Key)?;
            keys.push((
                slot,
                match slot.algorithm() {
                    DkimAlgorithm::Rsa => Private::Rsa(Box::new(
                        RsaKeyPair::from_pkcs8(&private).map_err(|_| DkimError::Key)?,
                    )),
                    DkimAlgorithm::Ed25519 => Private::Ed25519(Box::new(
                        Ed25519Key::from_pkcs8_der(&private).map_err(|_| DkimError::Key)?,
                    )),
                },
            ));
        }
        // RSA first: it is the signature every receiver verifies.
        keys.sort_by_key(|(slot, _)| *slot);
        Ok(Signers {
            domain: domain.to_owned(),
            keys,
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The message with its `DKIM-Signature` fields before it, and the selectors used.
    /// `rsa_only` leaves the Ed25519 signature out (`mail.md` D8).
    pub(crate) fn sign(
        &self,
        message: &[u8],
        rsa_only: bool,
    ) -> Result<(Zeroizing<Vec<u8>>, Vec<String>), DkimError> {
        let (fields, _) = split_header(message).map_err(|_| DkimError::Sign)?;
        let mut names = Vec::new();
        for name in SIGNED_HEADERS {
            let present = fields.iter().any(|f| f.is(name));
            if present {
                names.push(name);
            }
            if OVERSIGNED_HEADERS.contains(&name) {
                names.push(name);
            }
        }
        let mut headers = String::new();
        let mut selectors = Vec::new();
        for (slot, private) in &self.keys {
            if rsa_only && slot.algorithm() != DkimAlgorithm::Rsa {
                continue;
            }
            let selector = slot.selector();
            let signature = match private {
                Private::Rsa(key) => {
                    signature(RingRsa(key), &self.domain, selector, &names, message)
                }
                Private::Ed25519(key) => {
                    signature(Ed(key), &self.domain, selector, &names, message)
                }
            }?;
            headers.push_str(&signature);
            selectors.push(slot.selector().to_owned());
        }
        let mut signed = Zeroizing::new(Vec::with_capacity(headers.len() + message.len()));
        signed.extend_from_slice(headers.as_bytes());
        signed.extend_from_slice(message);
        Ok((signed, selectors))
    }
}
