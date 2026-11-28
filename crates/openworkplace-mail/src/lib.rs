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
//! The receiver offers STARTTLS when [`SmtpConfig::tls`] holds a certificate. It does not
//! require it (RFC 3207 section 4), so mail from a sender that does not ask for TLS still
//! arrives in cleartext.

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
pub mod grants;
mod headers;
#[cfg(feature = "mail-auth")]
pub mod mailauth;
mod marks;
mod open;
pub mod smtp;

pub use auth::{AuthInput, AuthReport, Authenticator, DmarcPolicy, NoAuthentication};
pub use delivery::{Filing, MailConfig, MailService, Receipt};
pub use directory::{
    BindingKey, Directory, DirectoryError, IdentityKeys, LogSource, MAX_LOG_BYTES, MAX_RECORDS,
    Recipients, Update, is_kith_did,
};
pub use headers::{Field, Refused, split as split_header};
pub use marks::{MarkError, Marks};
pub use open::{OpenError, OpenedMessage, open_message, open_summary};
pub use smtp::{Backend, Envelope, Reply, SmtpConfig, SmtpServer, TlsCertificate};
