//! OpenWorkplace mail core: a strict ESMTP receiver that authenticates, parses, seals
//! and stores each message before it answers `250`, and the functions that open a stored
//! message with a device key.
//!
//! Mail is sealed only to keys that [`Directory`] verifies against the account's Kith
//! identity.
//!
//! Plaintext exists only in memory. Nothing from a message's envelope sender, headers or
//! body is written to the database, the blob store or the log. An account with no
//! recipient key gets `451`, never unreadable or unsealed mail.
//!
//! There is no STARTTLS yet, so this listener must not face the internet without a TLS
//! terminating proxy in front of it, and the proxy hides the client address that SPF
//! needs.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )
)]

pub mod auth;
mod build;
mod delivery;
mod directory;
mod headers;
#[cfg(feature = "mail-auth")]
pub mod mailauth;
mod open;
pub mod smtp;

pub use auth::{AuthInput, AuthReport, Authenticator, DmarcPolicy, NoAuthentication};
pub use delivery::{MailConfig, MailService, Receipt};
pub use directory::{
    BindingKey, Directory, DirectoryError, LogSource, MAX_LOG_BYTES, MAX_RECORDS, Recipients,
    Update, is_kith_did,
};
pub use open::{OpenError, OpenedMessage, open_message, open_summary};
pub use smtp::{Backend, Envelope, Reply, SmtpConfig, SmtpServer};
