//! A minimal, strict ESMTP receiver for a mail exchanger: CRLF only, size limits, and no
//! relaying, because only recipients the [`Backend`] knows are accepted. No STARTTLS, no
//! AUTH, no CHUNKING and no SMTPUTF8 yet.

mod command;
mod data;
mod session;

use std::collections::HashMap;
use std::future::Future;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use openworkplace_types::EmailAddress;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use zeroize::Zeroizing;

/// A reply: basic code, enhanced status code and text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// The three-digit code.
    pub code: u16,
    /// The RFC 3463 status.
    pub status: &'static str,
    /// The text. Never holds anything the peer sent.
    pub text: String,
}

impl Reply {
    /// A one-line reply.
    pub fn new(code: u16, status: &'static str, text: impl Into<String>) -> Self {
        Reply {
            code,
            status,
            text: text.into(),
        }
    }

    pub(crate) fn line(&self) -> String {
        format!("{} {} {}\r\n", self.code, self.status, self.text)
    }
}

/// The envelope of one transaction.
#[derive(Clone)]
pub struct Envelope {
    /// The client's address.
    pub client_ip: IpAddr,
    /// The EHLO or HELO argument, a host name or address literal.
    pub helo: String,
    /// The reverse-path; `None` for `<>`.
    pub mail_from: Option<String>,
    /// The accepted recipients.
    pub recipients: Vec<EmailAddress>,
}

/// The answer to `RCPT TO`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecipientCheck {
    /// Accept. Recipients of one transaction must share `group` (the tenant).
    Accepted {
        /// The group.
        group: [u8; 16],
    },
    /// The domain is hosted, the address is not known.
    UnknownUser,
    /// The domain is not hosted: accepting it would be relaying.
    NotHosted,
    /// Known, but refused for now or for good.
    Refused(Reply),
}

/// What stands behind the receiver.
#[async_trait]
pub trait Backend: Send + Sync + 'static {
    /// Whether mail for this address is accepted.
    async fn check_recipient(&self, address: &EmailAddress) -> RecipientCheck;

    /// Take responsibility for a message, or refuse it. A `250` means it is durable.
    async fn deliver(&self, envelope: &Envelope, message: Zeroizing<Vec<u8>>) -> Reply;
}

/// Limits of the receiver.
#[derive(Debug, Clone)]
pub struct SmtpConfig {
    /// The name in the greeting.
    pub hostname: String,
    /// The most octets of one message (`SIZE`).
    pub max_message_size: usize,
    /// The most recipients of one transaction.
    pub max_recipients: usize,
    /// The most connections at once.
    pub max_connections: usize,
    /// The most connections at once from one address.
    pub max_connections_per_ip: usize,
    /// The most messages held in memory at once.
    pub max_messages_in_memory: usize,
    /// Error replies before the connection is closed.
    pub max_errors: usize,
    /// Unknown recipients before the connection is closed.
    pub max_unknown_recipients: usize,
    /// How long to wait for a command, or for more of a message.
    pub idle_timeout: Duration,
    /// How long one message may take to arrive.
    pub data_timeout: Duration,
}

impl SmtpConfig {
    /// The defaults for a server of this name.
    pub fn new(hostname: impl Into<String>) -> Self {
        SmtpConfig {
            hostname: hostname.into(),
            max_message_size: 50 << 20,
            max_recipients: 100,
            max_connections: 100,
            max_connections_per_ip: 10,
            max_messages_in_memory: 16,
            max_errors: 20,
            max_unknown_recipients: 5,
            idle_timeout: Duration::from_secs(300),
            data_timeout: Duration::from_secs(600),
        }
    }
}

/// How long open sessions may finish after shutdown is asked.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(30);

pub(crate) struct Shared {
    pub config: SmtpConfig,
    pub backend: Arc<dyn Backend>,
    pub messages: Semaphore,
}

/// The receiver.
#[derive(Clone)]
pub struct SmtpServer {
    shared: Arc<Shared>,
    connections: Arc<Semaphore>,
    per_ip: Arc<Mutex<HashMap<IpAddr, usize>>>,
}

/// Counts one address's connection while it lives.
struct IpSlot {
    map: Arc<Mutex<HashMap<IpAddr, usize>>>,
    ip: IpAddr,
}

impl Drop for IpSlot {
    fn drop(&mut self) {
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = map.get_mut(&self.ip) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.ip);
            }
        }
    }
}

impl SmtpServer {
    /// A receiver in front of `backend`.
    pub fn new(backend: Arc<dyn Backend>, config: SmtpConfig) -> Self {
        let connections = Arc::new(Semaphore::new(config.max_connections));
        SmtpServer {
            shared: Arc::new(Shared {
                messages: Semaphore::new(config.max_messages_in_memory),
                config,
                backend,
            }),
            connections,
            per_ip: Arc::default(),
        }
    }

    /// Run one session over an open connection.
    pub async fn session<S>(&self, stream: S, peer: IpAddr) -> std::io::Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send,
    {
        session::run(&self.shared, stream, peer).await
    }

    fn ip_slot(&self, ip: IpAddr) -> Option<IpSlot> {
        let mut map = self.per_ip.lock().unwrap_or_else(PoisonError::into_inner);
        let n = map.entry(ip).or_insert(0);
        if *n >= self.shared.config.max_connections_per_ip {
            return None;
        }
        *n += 1;
        Some(IpSlot {
            map: self.per_ip.clone(),
            ip,
        })
    }

    /// Accept connections until `shutdown` completes, then let open sessions finish for
    /// a while.
    pub async fn serve(
        &self,
        listener: TcpListener,
        shutdown: impl Future<Output = ()> + Send,
    ) -> std::io::Result<()> {
        let mut sessions = JoinSet::new();
        let mut shutdown = std::pin::pin!(shutdown);
        loop {
            while sessions.try_join_next().is_some() {}
            let accepted = tokio::select! {
                () = &mut shutdown => break,
                accepted = listener.accept() => accepted,
            };
            let (mut stream, peer) = match accepted {
                Ok(accepted) => accepted,
                Err(e) => {
                    tracing::warn!(kind = ?e.kind(), "accept failed");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            let ip = peer.ip().to_canonical();
            let slots = self
                .connections
                .clone()
                .try_acquire_owned()
                .ok()
                .zip(self.ip_slot(ip));
            let Some(slots) = slots else {
                let busy = Reply::new(421, "4.3.2", "Service busy, try again later");
                // A short line always fits the socket buffer; never wait for the peer.
                let _ = stream.try_write(busy.line().as_bytes());
                let _ = tokio::time::timeout(Duration::from_secs(1), stream.shutdown()).await;
                continue;
            };
            let server = self.clone();
            sessions.spawn(async move {
                let _slots = slots;
                if let Err(e) = server.session(stream, ip).await {
                    tracing::debug!(kind = ?e.kind(), "session ended");
                }
            });
        }
        let drain = async { while sessions.join_next().await.is_some() {} };
        if tokio::time::timeout(SHUTDOWN_GRACE, drain).await.is_err() {
            sessions.shutdown().await;
        }
        Ok(())
    }
}
