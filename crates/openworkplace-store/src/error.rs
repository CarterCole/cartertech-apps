//! Errors with stable codes.

/// What can go wrong in storage.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No such thing.
    #[error("no such {0}")]
    NotFound(&'static str),
    /// Another account holds the address.
    #[error("the address is taken")]
    AddressTaken,
    /// The account already has an identity.
    #[error("the account already has an identity")]
    IdentityBound,
    /// The account has no recipient key, so nothing can be sealed for it.
    #[error("the account has no recipient key")]
    NoRecipientKey,
    /// The account's recipient keys changed between sealing and committing.
    #[error("the account's recipient keys changed")]
    RecipientsChanged,
    /// A raw object was not reserved, or was reclaimed.
    #[error("an object is not reserved")]
    ObjectGone,
    /// The database or its roles would not keep tenants apart, or are not set up.
    #[error("tenant isolation: {0}")]
    Isolation(String),
    /// A value does not have the shape it should.
    #[error("invalid {0}")]
    Invalid(&'static str),
    /// The database failed.
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
    /// A migration failed.
    #[error("migration: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    /// The blob store failed.
    #[error("blob store: {0}")]
    Blob(#[from] std::io::Error),
}

impl Error {
    /// A stable code for APIs and logs.
    pub fn code(&self) -> &'static str {
        match self {
            Error::NotFound(_) => "not_found",
            Error::AddressTaken => "address_taken",
            Error::IdentityBound => "identity_bound",
            Error::NoRecipientKey => "no_recipient_key",
            Error::RecipientsChanged => "recipients_changed",
            Error::ObjectGone => "object_gone",
            Error::Isolation(_) => "unsafe_database",
            Error::Invalid(_) => "invalid",
            Error::Database(_) => "database",
            Error::Migrate(_) => "migration",
            Error::Blob(_) => "blob",
        }
    }
}

/// The result type of this crate.
pub type Result<T> = std::result::Result<T, Error>;
