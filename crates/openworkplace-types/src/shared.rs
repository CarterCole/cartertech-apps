//! Shared mailboxes and sender identities (`docs/shared-mailboxes.md`): the ids of their
//! nodes in a tenant's grant log, and the signed **inbound key record** by which a
//! steward publishes the key that mail to a shared mailbox is sealed to.
//!
//! Kith leaves that publication to the application. Until it defines a record, this one
//! follows its conventions: canonical JSON, a one-line-per-member signed message, and a
//! signature by a device in the signer's key log. A browser and the server use the same
//! code.

use kith_core::canon;
use kith_core::grants::NodeRef;
use kith_core::kel::{Device, KeyState};
use kith_core::keys::{Sig, VerifyOptions, verify_sig};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ids::{AccountId, base32_lower};
use crate::vault::ring::TemporalKey;
use crate::vault::share::Party;
use crate::vault::{Signer, encode_xkey, hpke::X25519Secret};
use crate::{EmailAddress, Error, Result};

/// The id of the `Account` node under which every shared mailbox and its identity lie.
pub const SHARED_CONTAINER: &str = "shared";

/// The `Account` node of the shared mailboxes of an org.
pub fn shared_container() -> NodeRef {
    NodeRef::new("Account", SHARED_CONTAINER)
}

/// The `Account` node of a person's own account, made when they first delegate.
pub fn person_container(account: AccountId) -> NodeRef {
    NodeRef::new("Account", account.to_string())
}

/// The `Mailbox` node of a shared mailbox. Its id is the account id, which is also the
/// name of its key ring.
pub fn mailbox_node(account: AccountId) -> NodeRef {
    NodeRef::new("Mailbox", account.to_string())
}

/// The `Identity` node of a sending address: `i` and the first 26 base32 characters of
/// the SHA-256 of the normalized address, so that whoever signs a grant on it can check
/// which address it names.
pub fn identity_node(address: &EmailAddress) -> NodeRef {
    let hash = Sha256::digest(address.as_str().as_bytes());
    let id = base32_lower(&hash);
    NodeRef::new("Identity", format!("i{}", id.get(..26).unwrap_or(&id)))
}

/// A steward's publication of the inbound key of one epoch of a shared mailbox's ring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InboundRecord {
    /// 1.
    pub v: u32,
    /// The org whose grant log holds the node.
    pub org: String,
    /// The `Mailbox` node's id.
    pub node: String,
    /// The ring's lineage.
    pub lineage: u32,
    /// The epoch within the lineage.
    pub epoch: u64,
    /// The X25519 public key, as a `did:key`.
    pub key: String,
    /// The device that publishes it.
    pub by: Party,
    /// When, in Unix seconds.
    pub iat: i64,
    /// The signature of that device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sig: Option<Sig>,
}

impl InboundRecord {
    /// The unsigned record of `key`'s inbound key at its epoch.
    pub fn new(org: &str, key: &TemporalKey, did: &str, device: &str, iat: i64) -> Result<Self> {
        let inbound = key
            .inbound_key(key.revision)
            .ok_or(Error::Invalid("ring epoch"))?;
        Ok(InboundRecord {
            v: 1,
            org: org.into(),
            node: key.group.clone(),
            lineage: key.lineage,
            epoch: key.revision,
            key: encode_xkey(&inbound.public()),
            by: Party {
                did: did.into(),
                device: device.into(),
            },
            iat,
            sig: None,
        })
    }

    /// The X25519 public key named.
    pub fn public_key(&self) -> Result<[u8; 32]> {
        crate::vault::decode_xkey(&self.key).map_err(|_| Error::Invalid("inbound key"))
    }

    /// What is signed. The digest is of the canonical JSON without `sig`.
    pub fn signing_message(&self) -> Result<Vec<u8>> {
        let mut unsigned = self.clone();
        unsigned.sig = None;
        let json =
            canon::canonical_of(&unsigned).map_err(|_| Error::Encoding("inbound key record"))?;
        let digest = data_encoding::BASE64URL_NOPAD.encode(&Sha256::digest(json.as_bytes()));
        Ok(format!(
            "openworkplace inbound key v1\norg: {}\nnode: {}\nlineage: {}\nepoch: {}\ndigest: \
             {digest}",
            self.org, self.node, self.lineage, self.epoch
        )
        .into_bytes())
    }

    /// Sign with the publishing device's key.
    pub fn sign(mut self, by: &dyn Signer) -> Result<Self> {
        let sig = by
            .sign(&self.signing_message()?)
            .map_err(|_| Error::Invalid("signature"))?;
        self.sig = Some(sig);
        Ok(self)
    }

    /// The record's shape, and a signature by an active `session` device, named in
    /// `by`, of `signer`, which must be `by`'s identity. Whether `by` may publish for
    /// the node (a steward, with the node in the device's scope, at the node's current
    /// lineage) is for the caller, who holds the grant log.
    pub fn verify_signature<'a>(&self, signer: &'a KeyState) -> Result<&'a Device> {
        if self.v != 1 {
            return Err(Error::Invalid("inbound key record version"));
        }
        self.public_key()?;
        if signer.did != self.by.did {
            return Err(Error::Invalid("inbound key record: another identity"));
        }
        let device = signer
            .device(&self.by.device)
            .filter(|d| d.has_cap("session"))
            .ok_or(Error::Invalid("inbound key record: no such session device"))?;
        let sig = self
            .sig
            .as_ref()
            .filter(|s| s.signer == device.key)
            .ok_or(Error::Invalid(
                "inbound key record: not signed by the device",
            ))?;
        verify_sig(sig, &self.signing_message()?, &VerifyOptions::default())
            .map_err(|_| Error::Invalid("inbound key record: bad signature"))?;
        Ok(device)
    }

    /// Whether the record names the inbound key a holder of `key` derives for its epoch.
    /// A reader refuses a record that does not.
    pub fn matches(&self, key: &TemporalKey) -> bool {
        self.node == key.group
            && self.lineage == key.lineage
            && key
                .inbound_key(self.epoch)
                .is_some_and(|k| self.public_key().is_ok_and(|p| p == k.public()))
    }
}

#[cfg(test)]
mod tests {
    use kith_core::kel::{DeviceKind, new_inception_at, verify_log};
    use kith_core::keys::{KeyType, LocalSigner};
    use kith_core::policy::SignerPolicy;

    use super::*;
    use crate::vault::ring::GroupKeyring;

    fn identity() -> (LocalSigner, KeyState) {
        let (manage, device) = (
            LocalSigner::generate(KeyType::Ed25519),
            LocalSigner::generate(KeyType::Ed25519),
        );
        let policy = SignerPolicy::single(&manage.id);
        let mut inception = new_inception_at(
            policy.clone(),
            &policy,
            vec![Device {
                id: "d".into(),
                key: device.id.clone(),
                name: "d".into(),
                kind: DeviceKind::Software,
                aal: 1,
                caps: vec!["session".into()],
                rp_id: None,
                xkey: None,
            }],
            1000,
        );
        inception.sign(&manage).unwrap();
        inception.sign(&device).unwrap();
        let state = verify_log(&[inception], &VerifyOptions::default()).unwrap();
        (device, state)
    }

    #[test]
    fn a_record_verifies_only_as_signed_by_its_device() {
        let (device, state) = identity();
        let mut ring = GroupKeyring::new("aring");
        let unsigned =
            InboundRecord::new("did:kith:o", &ring.temporal_key(), &state.did, "d", 5).unwrap();
        assert!(unsigned.verify_signature(&state).is_err());
        let record = unsigned.sign(&device).unwrap();
        record.verify_signature(&state).unwrap();
        assert!(record.matches(&ring.temporal_key()));
        // Any change breaks it.
        let (stranger, other) = identity();
        let changes: [fn(&mut InboundRecord); 5] = [
            |r| r.node = "aother".into(),
            |r| r.lineage += 1,
            |r| r.epoch += 1,
            |r| r.org = "did:kith:p".into(),
            |r| r.key = encode_xkey(&[9; 32]),
        ];
        for change in changes {
            let mut forged = record.clone();
            change(&mut forged);
            assert!(forged.verify_signature(&state).is_err());
        }
        assert!(record.verify_signature(&other).is_err());
        let mut theirs = record.clone();
        theirs.sig = None;
        let theirs = theirs.sign(&stranger).unwrap();
        assert!(theirs.verify_signature(&state).is_err());
        // A later epoch of the same lineage matches; a new lineage does not.
        let early = ring.temporal_key();
        ring.advance();
        let later =
            InboundRecord::new("did:kith:o", &ring.temporal_key(), &state.did, "d", 6).unwrap();
        assert!(later.matches(&early) && !record.matches(&ring.temporal_key()));
        ring.rekey();
        assert!(!record.matches(&ring.temporal_key()));
    }

    #[test]
    fn an_identity_node_names_its_address() {
        let address: EmailAddress = "Support@Example.com".parse().unwrap();
        let node = identity_node(&address);
        assert_eq!(node.id.len(), 27);
        assert!(node.id.starts_with('i'));
        assert_eq!(node, identity_node(&"support@example.com".parse().unwrap()));
        assert_ne!(node, identity_node(&"sales@example.com".parse().unwrap()));
    }
}
