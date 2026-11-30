//! OpenWorkplace types: ids, the sealed message record (summary and document), the
//! readable metadata a server may see, and the sealing profile over Kith's vault.
//! Builds natively and for `wasm32-unknown-unknown`.
//!
//! What is sealed and what is readable follows `docs/design.md`: everything taken from a
//! message's header or body is in [`mail::Summary`] or [`mail::Document`], which only
//! exist sealed outside memory; [`meta`] holds what a server may read.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )
)]

pub mod address;
pub mod binding;
pub mod blob;
pub mod codec;
pub mod drafts;
pub mod error;
pub mod files;
pub mod ids;
pub mod mail;
pub mod meta;
pub mod open;
pub mod seal;
pub mod shared;
pub mod sharing;

pub use address::EmailAddress;
pub use blob::BlobId;
pub use error::{Error, Result};
pub use ids::{
    AccountId, AccountScope, EmailId, FileNodeId, IdentityId, MailboxId, ObjectId, SubmissionId,
    TenantId, ThreadId,
};
/// Kith's grant log and replica, re-exported likewise.
pub use kith_core::grants;
/// Kith's vault, the sealing layer, re-exported so callers use the same version.
pub use kith_core::vault;
