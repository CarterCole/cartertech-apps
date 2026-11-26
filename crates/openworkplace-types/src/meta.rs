//! The readable metadata: all a server may see of an account and its mail
//! (`docs/design.md`, "Readable metadata"). Nothing here comes from a message's header
//! or body.

use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;

use crate::blob::BlobId;
use crate::ids::{AccountId, EmailId, MailboxId, ObjectId, TenantId, ThreadId};
use crate::mail::Verdict;
use crate::vault::wrap::KeyId;
use crate::{Error, Result};

/// An account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    /// Its id.
    pub id: AccountId,
    /// Its tenant.
    pub tenant: TenantId,
    /// The change counter: one more for every write to the account.
    pub modseq: u64,
}

/// A mailbox's JMAP role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Inbox.
    Inbox,
    /// Junk.
    Junk,
    /// Trash.
    Trash,
    /// Sent.
    Sent,
    /// Drafts.
    Drafts,
}

impl Role {
    /// The JMAP name.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Inbox => "inbox",
            Role::Junk => "junk",
            Role::Trash => "trash",
            Role::Sent => "sent",
            Role::Drafts => "drafts",
        }
    }

    /// Parse the JMAP name.
    pub fn parse(s: &str) -> Option<Self> {
        [
            Role::Inbox,
            Role::Junk,
            Role::Trash,
            Role::Sent,
            Role::Drafts,
        ]
        .into_iter()
        .find(|r| r.as_str() == s)
    }
}

/// A mailbox. Only system mailboxes and address mailboxes exist so far; their names are
/// readable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mailbox {
    /// Its id.
    pub id: MailboxId,
    /// The parent mailbox.
    pub parent_id: Option<MailboxId>,
    /// The JMAP role.
    pub role: Option<Role>,
    /// The name.
    pub name: String,
    /// Set on the mailbox of a delivery address (the folder is the address).
    pub delivery_address: Option<String>,
    /// Emails in it.
    pub total_emails: u64,
    /// Emails in it without `$seen`.
    pub unread_emails: u64,
}

/// Sender authentication results without the domains they were about, which stay sealed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuthVerdicts {
    /// SPF.
    pub spf: Verdict,
    /// The best DKIM result.
    pub dkim: Verdict,
    /// DMARC.
    pub dmarc: Verdict,
}

/// The stored raw object of a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawObject {
    /// Names the object in the blob store and in its header.
    pub object_id: ObjectId,
    /// The content address of the sealed bytes.
    pub blob_id: BlobId,
    /// Length of the sealed bytes.
    pub sealed_size: u64,
}

/// A small sealed object kept with the message row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SealedPart {
    /// The id in the object's header, which its wraps name.
    pub object_id: ObjectId,
    /// The whole sealed object.
    pub sealed: ByteBuf,
}

/// One content key wrapped to one recipient key (95 bytes, Kith vault v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectWrap {
    /// The object whose key this is.
    pub object_id: ObjectId,
    /// The wrap.
    pub wrap: ByteBuf,
}

impl ObjectWrap {
    /// The recipient key the wrap is for, if the bytes are a wrap.
    pub fn key_id(&self) -> Result<KeyId> {
        Ok(crate::vault::wrap::Wrap::from_bytes(&self.wrap)?.key_id)
    }
}

/// What a server reads of a stored message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRecord {
    /// The account that holds it.
    pub account: AccountId,
    /// Its id.
    pub id: EmailId,
    /// Its thread.
    pub thread_id: ThreadId,
    /// The mailboxes it is in.
    pub mailbox_ids: Vec<MailboxId>,
    /// Unix milliseconds.
    pub received_at: i64,
    /// Octets of the raw message.
    pub size: u64,
    /// JMAP keywords.
    pub keywords: Vec<String>,
    /// The envelope recipient (the account's own address).
    pub delivered_to: String,
    /// Sender authentication results.
    pub auth: AuthVerdicts,
    /// The raw message.
    pub raw: RawObject,
    /// The sealed summary.
    pub summary: SealedPart,
    /// The sealed document.
    pub document: SealedPart,
    /// The account's change counter when it last changed.
    pub modseq: u64,
}

/// What holds a recipient key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeyKind {
    /// A registered device.
    Device,
    /// A recovery kit.
    Recovery,
    /// An organisation's recovery reader.
    OrgReader,
    /// An audit (compliance) certificate.
    Audit,
}

impl KeyKind {
    /// The stored name.
    pub fn as_str(self) -> &'static str {
        match self {
            KeyKind::Device => "device",
            KeyKind::Recovery => "recovery",
            KeyKind::OrgReader => "org-reader",
            KeyKind::Audit => "audit",
        }
    }

    /// Parse the stored name.
    pub fn parse(s: &str) -> Option<Self> {
        [
            KeyKind::Device,
            KeyKind::Recovery,
            KeyKind::OrgReader,
            KeyKind::Audit,
        ]
        .into_iter()
        .find(|k| k.as_str() == s)
    }
}

/// A public key that new objects of an account are wrapped to.
///
/// Not yet verified against the identity's key log (`docs/design.md`, "Known gaps").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipientKey {
    /// The X25519 public key.
    pub public: [u8; 32],
    /// What holds it.
    pub kind: KeyKind,
    /// The holder's identity, when known.
    pub did: Option<String>,
    /// The holder's device id.
    pub device: String,
    /// The Kith receive-key record number, 0 for the key log's `xkey`.
    pub n: u32,
    /// Unix milliseconds after which nothing new is wrapped to it.
    pub expires_at: Option<i64>,
}

impl RecipientKey {
    /// A device's receive key 0, without an expiry.
    pub fn device(device: &str, public: [u8; 32]) -> Self {
        RecipientKey {
            public,
            kind: KeyKind::Device,
            did: None,
            device: device.to_owned(),
            n: 0,
            expires_at: None,
        }
    }

    /// The id wraps carry: `SHA-256(public)[0..8]`.
    pub fn key_id(&self) -> KeyId {
        KeyId::of(&self.public)
    }

    /// Refuse keys that cannot be wrapped to and fields that are not names.
    pub fn validate(&self) -> Result<()> {
        // A wrap to a low-order point fails: find out when the key is added, not when
        // mail arrives.
        crate::vault::wrap::wrap(&[0; 32], &[self.public], "cek", b"check")?;
        let name = |s: &str| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control);
        if !name(&self.device) || self.did.as_deref().is_some_and(|d| !name(d)) {
            return Err(Error::Invalid("recipient key"));
        }
        Ok(())
    }
}
