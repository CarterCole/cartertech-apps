//! What a command can fail with. No variant holds a secret or message content.

/// Why a command failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A setting is missing or unusable. The text names the variable, never its value.
    #[error("{0}")]
    Config(String),
    /// A device or binding key file is missing, unreadable or unsafe.
    #[error("key file {path}: {reason}")]
    DeviceFile {
        /// The file.
        path: String,
        /// Why, never quoting the file.
        reason: String,
    },
    /// A key log, record or trial file is missing, unreadable or wrong.
    #[error("{path}: {reason}")]
    File {
        /// The file.
        path: String,
        /// Why, never quoting the file.
        reason: String,
    },
    /// The throwaway identity could not be made or changed.
    #[error("trial identity: {0}")]
    Trial(String),
    /// An identity, key log or receive key was refused or does not verify.
    #[error(transparent)]
    Directory(#[from] openworkplace_mail::DirectoryError),
    /// Storage failed.
    #[error(transparent)]
    Store(#[from] openworkplace_store::Error),
    /// A value is not usable.
    #[error(transparent)]
    Types(#[from] openworkplace_types::Error),
    /// A message did not open.
    #[error(transparent)]
    Open(#[from] openworkplace_mail::OpenError),
    /// The domain name is not usable.
    #[error(transparent)]
    Domain(#[from] openworkplace_dns::NameError),
    /// The DNS settings are not usable.
    #[error("DNS settings: {0} (see OPENWORKPLACE_HOSTNAME and OPENWORKPLACE_DNS_*)")]
    DnsConfig(#[from] openworkplace_dns::ConfigError),
    /// An ownership token or domain key is not usable.
    #[error(transparent)]
    Token(#[from] openworkplace_dns::TokenError),
    /// DKIM keys cannot be made or used.
    #[error(transparent)]
    Dkim(#[from] openworkplace_outbound::dkim::DkimError),
    /// The DNS resolver could not be set up.
    #[error("cannot set up the DNS resolver")]
    Resolver,
    /// The embedded hub did not start.
    #[cfg(feature = "embedded-hub")]
    #[error("embedded hub: {0}")]
    Hub(String),
    /// A listener or server failed.
    #[error("{what}: {source}")]
    Server {
        /// What was being done.
        what: &'static str,
        /// The cause.
        source: std::io::Error,
    },
    /// The running server is not ready, or does not answer.
    #[error("not ready: {0}")]
    Unhealthy(String),
    /// Input or output failed.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

impl Error {
    /// A stable code for scripts.
    pub fn code(&self) -> &'static str {
        match self {
            Error::Config(_) => "config",
            Error::DeviceFile { .. } => "device_file",
            Error::File { .. } => "file",
            Error::Trial(_) => "trial",
            Error::Directory(e) => e.code(),
            Error::Store(e) => e.code(),
            Error::Types(_) => "invalid",
            Error::Open(_) => "open",
            Error::Domain(e) => e.code(),
            Error::DnsConfig(e) => e.code(),
            Error::Token(e) => e.code(),
            Error::Dkim(e) => e.code(),
            Error::Resolver => "resolver.setup",
            #[cfg(feature = "embedded-hub")]
            Error::Hub(_) => "hub",
            Error::Server { .. } => "server",
            Error::Unhealthy(_) => "unhealthy",
            Error::Io(_) => "io",
        }
    }
}
