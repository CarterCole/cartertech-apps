//! OpenWorkplace outbound mail (`docs/design.md`, "Outbound mail"; `mail.md` section 5):
//! accept a message from a signed-in account, own its envelope, file the sealed Sent
//! copy, queue one delivery per recipient, deliver (to local mailboxes through the ingest
//! path; to others by sandbox capture, a relay or direct SMTP), sign with DKIM at exit,
//! and return bounces to the sender's mailbox.
//!
//! The server sees an outbound message in plaintext, as SMTP requires. At rest it is
//! ciphertext under the [`OutboundKey`], which is not in the database, and it is deleted
//! once every recipient is final. Nothing from a header or body is logged.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )
)]

pub mod dkim;
mod dsn;
mod message;
mod mx;
mod seal;
mod smtp;
mod submit;
mod worker;

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use openworkplace_dns::AddressFilter;
use openworkplace_store::RateLimit;
use tokio_rustls::rustls::RootCertStore;
use tokio_rustls::rustls::pki_types::CertificateDer;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use zeroize::Zeroizing;

pub use mx::MailResolver;
pub use seal::{OutboundKey, SealError};
pub use submit::{
    Delegate, DeliveryStatus, Identity, Outbound, SubmissionStatus, SubmitError, SubmitRequest,
    Submitted,
};

/// What leaves the machine.
#[derive(Clone)]
pub enum Mode {
    /// Nothing: mail for other servers is recorded as captured.
    Sandbox,
    /// Everything for other servers goes to one smart host over TLS.
    Relay(RelayConfig),
    /// MX lookup and SMTP to each destination.
    Direct(DirectConfig),
}

impl Mode {
    /// The setting's word.
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::Sandbox => "sandbox",
            Mode::Relay(_) => "relay",
            Mode::Direct(_) => "direct",
        }
    }
}

/// How TLS starts with a relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayTls {
    /// `STARTTLS` on a plain connection (port 587).
    StartTls,
    /// TLS from the first byte (port 465).
    Implicit,
}

/// A relay's account.
#[derive(Clone)]
pub struct Credentials {
    /// The user name.
    pub username: Zeroizing<String>,
    /// The password.
    pub password: Zeroizing<String>,
}

/// A smart host. TLS is required and its certificate must verify for `host`.
#[derive(Clone)]
pub struct RelayConfig {
    /// Its name or address.
    pub host: String,
    /// Its port.
    pub port: u16,
    /// How TLS starts.
    pub tls: RelayTls,
    /// What its certificate must chain to.
    pub roots: Arc<RootCertStore>,
    /// `AUTH PLAIN`, sent only inside TLS.
    pub auth: Option<Credentials>,
}

/// Which addresses direct delivery may connect to.
pub type AddressPolicy = Arc<dyn Fn(IpAddr) -> bool + Send + Sync>;

/// Direct delivery.
#[derive(Clone)]
pub struct DirectConfig {
    /// Where MX and address records come from.
    pub resolver: Arc<dyn MailResolver>,
    /// Which addresses may be contacted. [`public_addresses`] outside tests.
    pub allow: AddressPolicy,
    /// 25 outside tests.
    pub port: u16,
    /// Never send in cleartext. TLS is otherwise opportunistic.
    pub require_tls: bool,
    /// What certificates are checked against, to record whether they verify.
    pub roots: Arc<RootCertStore>,
}

/// Refuses loopback, private, link-local and other reserved addresses.
pub fn public_addresses() -> AddressPolicy {
    let filter = AddressFilter::default();
    Arc::new(move |ip| filter.allows(ip.to_canonical()))
}

/// The public certificate authorities, plus those in `extra` (PEM).
pub fn roots(extra: Option<&[u8]>) -> Option<Arc<RootCertStore>> {
    let mut roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    if let Some(pem) = extra {
        let mut added = 0;
        for certificate in CertificateDer::pem_slice_iter(pem) {
            roots.add(certificate.ok()?).ok()?;
            added += 1;
        }
        if added == 0 {
            return None;
        }
    }
    Some(Arc::new(roots))
}

/// How long each step of an SMTP client session may take (RFC 5321 section 4.5.3.2).
#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    /// A TCP connection to one address.
    pub connect: Duration,
    /// A reply to a command, the greeting, or the TLS handshake.
    pub command: Duration,
    /// The reply after the message.
    pub data_end: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Timeouts {
            connect: Duration::from_secs(30),
            command: Duration::from_secs(300),
            data_end: Duration::from_secs(600),
        }
    }
}

/// The largest message accepted by default: 36 MiB (`mail.md` D24).
pub const DEFAULT_MAX_SIZE: usize = 36 << 20;
/// The most recipients of one message.
pub const MAX_RECIPIENTS: usize = openworkplace_store::MAX_CLAIM as usize;

/// How outbound mail works here.
#[derive(Clone)]
pub struct OutboundConfig {
    /// This server's name, in `EHLO` and bounces.
    pub hostname: String,
    /// What leaves the machine.
    pub mode: Mode,
    /// The largest message, in octets.
    pub max_size: usize,
    /// Recipients per account.
    pub limit: RateLimit,
    /// How long delivery is tried (`mail.md` section 5.2).
    pub expiry: Duration,
    /// SMTP timeouts.
    pub timeouts: Timeouts,
}

impl OutboundConfig {
    /// The defaults for a server of this name.
    pub fn new(hostname: impl Into<String>, mode: Mode) -> Self {
        OutboundConfig {
            hostname: hostname.into(),
            mode,
            max_size: DEFAULT_MAX_SIZE,
            limit: RateLimit {
                per_hour: 100,
                per_day: 500,
            },
            expiry: Duration::from_secs(5 * 24 * 60 * 60),
            timeouts: Timeouts::default(),
        }
    }
}
