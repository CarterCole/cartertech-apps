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
    /// The upload a submission names is gone.
    #[error("the upload is gone")]
    UploadGone,
    /// The account has sent as much as it may for now.
    #[error("the sending limit is reached")]
    RateLimited,
    /// A selector of the domain already has a key.
    #[error("the domain already has a DKIM key in that slot")]
    KeyExists,
    /// The tenant already has an org, or another tenant has this one.
    #[error("the organisation is already set up")]
    OrgExists,
    /// Another grant log entry is held under this number.
    #[error("the grant log forks from the one held")]
    Forked,
    /// This share or record is held already.
    #[error("the key share or record is held already")]
    ShareExists,
    /// The account's files changed since the caller read them.
    #[error("the files changed")]
    StateChanged,
    /// This part is held already, or the content is another's.
    #[error("the part is held already")]
    PartExists,
    /// The account's files would take more room than it has.
    #[error("the account's storage is full")]
    OverQuota,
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
            Error::UploadGone => "upload_gone",
            Error::RateLimited => "rate_limited",
            Error::KeyExists => "key_exists",
            Error::OrgExists => "org_exists",
            Error::Forked => "forked_grant_log",
            Error::ShareExists => "share_exists",
            Error::StateChanged => "state_changed",
            Error::PartExists => "part_exists",
            Error::OverQuota => "over_quota",
            Error::Invalid(_) => "invalid",
            Error::Database(_) => "database",
            Error::Migrate(_) => "migration",
            Error::Blob(_) => "blob",
        }
    }
}

/// The result type of this crate.
pub type Result<T> = std::result::Result<T, Error>;
