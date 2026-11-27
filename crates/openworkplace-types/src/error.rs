//! Errors with stable codes.

/// What can go wrong with a value of this crate.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A value does not have the shape it should.
    #[error("invalid {0}")]
    Invalid(&'static str),
    /// Encoded bytes could not be read or written.
    #[error("encoding: {0}")]
    Encoding(&'static str),
    /// Stored bytes are not the ones their record names.
    #[error("the stored object does not match its record")]
    Corrupt,
    /// There is no wrap of the object's key for this device.
    #[error("no wrap of this object for this device key")]
    NoWrap,
    /// A sealed object did not open, or is not the object that was asked for.
    #[error("sealed object: {0}")]
    Sealed(&'static str),
    /// Kith's vault refused.
    #[error("vault: {0}")]
    Vault(#[from] kith_core::Error),
    /// The system gave no random bytes.
    #[error("no random bytes")]
    Random,
}

impl Error {
    /// A stable code for APIs and logs.
    pub fn code(&self) -> &'static str {
        match self {
            Error::Invalid(_) => "invalid",
            Error::Encoding(_) => "encoding",
            Error::Corrupt => "corrupt",
            Error::NoWrap => "no_wrap",
            Error::Sealed(_) => "sealed",
            Error::Vault(_) => "vault",
            Error::Random => "random",
        }
    }
}

/// The result type of this crate.
pub type Result<T> = std::result::Result<T, Error>;
