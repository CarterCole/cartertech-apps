//! A minimal, strict ESMTP receiver for a mail exchanger: CRLF only, limits on time,
//! rate, size and count, and no relaying, because only recipients the [`Backend`] knows
//! are accepted. STARTTLS (RFC 3207) is offered when there is a certificate and never
//! required. No AUTH, no CHUNKING and no SMTPUTF8 yet.

mod command;
mod data;
mod session;
mod tls;

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use openworkplace_types::EmailAddress;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time::Instant;
use zeroize::Zeroizing;

pub use tls::{TlsCertificate, TlsError, TlsInfo};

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
    /// The TLS session the message came over; `None` for cleartext.
    pub tls: Option<TlsInfo>,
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

/// How many connections may come at once, and how fast more may follow. A `burst` of 0
/// is no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    /// As many as this may come at once.
    pub burst: u32,
    /// Then this many a minute, evenly.
    pub per_minute: u32,
}

/// What the receiver offers, and its limits.
#[derive(Debug, Clone)]
pub struct SmtpConfig {
    /// The name in the greeting.
    pub hostname: String,
    /// The certificate for STARTTLS, which is offered only when there is one.
    pub tls: Option<Arc<TlsCertificate>>,
    /// The most octets of one message (`SIZE`).
    pub max_message_size: usize,
    /// The most recipients of one transaction.
    pub max_recipients: usize,
    /// The most `RCPT` commands of one session, accepted or not.
    pub max_session_recipients: usize,
    /// The most connections at once.
    pub max_connections: usize,
    /// The most connections at once from one client: an IPv4 address or an IPv6 /64.
    pub max_connections_per_ip: usize,
    /// The most connections at once from one network: an IPv4 /24 or an IPv6 /48.
    pub max_connections_per_network: usize,
    /// How fast one client's connections are taken.
    pub connection_rate_per_client: Rate,
    /// How fast one network's connections are taken.
    pub connection_rate_per_network: Rate,
    /// The most messages held in memory at once.
    pub max_messages_in_memory: usize,
    /// The most of those that one client may hold.
    pub max_messages_per_ip: usize,
    /// The most of those that one network may hold.
    pub max_messages_per_network: usize,
    /// Refused commands before the connection is closed.
    pub max_errors: usize,
    /// Unknown recipients before the connection is closed.
    pub max_unknown_recipients: usize,
    /// The most commands, `RCPT` and `QUIT` aside, from the start of a session or its
    /// last accepted message.
    pub max_commands: usize,
    /// How long to wait for a whole command line, or for the peer to take a reply.
    pub command_timeout: Duration,
    /// How long a TLS handshake may take.
    pub handshake_timeout: Duration,
    /// How long to wait for more of a message.
    pub data_block_timeout: Duration,
    /// How long one message may take to arrive.
    pub data_timeout: Duration,
    /// The least octets a second a message must arrive at, measured over each
    /// `data_rate_window` on its own; 0 for no minimum.
    pub min_data_rate: u32,
    /// The span the data rate is measured over.
    pub data_rate_window: Duration,
    /// The age at which a session gets no further command or handshake.
    pub session_timeout: Duration,
}

impl SmtpConfig {
    /// The defaults for a server of this name, without TLS. The command and data
    /// timeouts are those of RFC 5321 section 4.5.3.2.
    pub fn new(hostname: impl Into<String>) -> Self {
        SmtpConfig {
            hostname: hostname.into(),
            tls: None,
            max_message_size: 50 << 20,
            max_recipients: 100,
            max_session_recipients: 1000,
            max_connections: 100,
            max_connections_per_ip: 10,
            max_connections_per_network: 30,
            connection_rate_per_client: Rate {
                burst: 60,
                per_minute: 60,
            },
            connection_rate_per_network: Rate {
                burst: 240,
                per_minute: 240,
            },
            max_messages_in_memory: 16,
            max_messages_per_ip: 4,
            max_messages_per_network: 8,
            max_errors: 20,
            max_unknown_recipients: 5,
            max_commands: 100,
            command_timeout: Duration::from_secs(300),
            handshake_timeout: Duration::from_secs(60),
            data_block_timeout: Duration::from_secs(180),
            data_timeout: Duration::from_secs(600),
            min_data_rate: 500,
            data_rate_window: Duration::from_secs(60),
            session_timeout: Duration::from_secs(3600),
        }
    }
}

/// How long open sessions may finish after shutdown is asked.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(30);

/// What one client is counted by: an IPv4 address, or the /64 of an IPv6 address, which
/// is the least one host is usually given.
fn client(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() & (u128::MAX << 64))),
        ip => ip,
    }
}

/// The IPv4 /24 or IPv6 /48 an address is in: what one operator often holds many
/// addresses of.
fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V4(ip) => IpAddr::V4(Ipv4Addr::from_bits(ip.to_bits() & (u32::MAX << 8))),
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() & (u128::MAX << 80))),
    }
}

/// The most clients or networks whose rate is remembered.
const MAX_BUCKETS: usize = 20_000;

/// For each client or network, when its burst will be whole again (the theoretical
/// arrival time of the generic cell rate algorithm).
#[derive(Clone, Default)]
struct Buckets(Arc<Mutex<HashMap<IpAddr, Instant>>>);

impl Buckets {
    /// One more connection of `key`, if its rate has room. A refusal costs nothing.
    fn take(&self, key: IpAddr, rate: Rate) -> bool {
        if rate.burst == 0 {
            return true;
        }
        let one = Duration::from_secs(60) / rate.per_minute.max(1);
        let now = Instant::now();
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let next = held.get(&key).copied().unwrap_or(now).max(now) + one;
        if next.duration_since(now) > one * rate.burst {
            return false;
        }
        if held.len() >= MAX_BUCKETS && !held.contains_key(&key) {
            held.retain(|_, whole| *whole > now);
            if held.len() >= MAX_BUCKETS {
                // Whoever has this many addresses is not held by a rate per address:
                // forget some rather than refuse every newcomer.
                let mut n = 0usize;
                held.retain(|_, _| {
                    n += 1;
                    !n.is_multiple_of(8)
                });
            }
        }
        held.insert(key, next);
        true
    }
}

/// How many of something each client holds.
#[derive(Clone, Default)]
pub(crate) struct PerClient(Arc<Mutex<HashMap<IpAddr, usize>>>);

/// Counts one of them while it lives.
pub(crate) struct ClientSlot {
    held: PerClient,
    client: IpAddr,
}

impl PerClient {
    /// One more for `client`, a [`client`] or [`network`], unless it already holds
    /// `max`.
    pub fn take(&self, client: IpAddr, max: usize) -> Option<ClientSlot> {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let held = map.get(&client).copied().unwrap_or(0);
        if held >= max {
            return None;
        }
        map.insert(client, held + 1);
        Some(ClientSlot {
            held: self.clone(),
            client,
        })
    }
}

impl Drop for ClientSlot {
    fn drop(&mut self) {
        let mut map = self.held.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = map.get_mut(&self.client) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.client);
            }
        }
    }
}

pub(crate) struct Shared {
    pub config: SmtpConfig,
    pub backend: Arc<dyn Backend>,
    pub messages: Semaphore,
    pub messages_per_client: PerClient,
    pub messages_per_network: PerClient,
}

impl Shared {
    /// The places a message from `peer` takes while it is in memory, if its client and
    /// network have them.
    pub fn message_places(&self, peer: IpAddr) -> Option<(ClientSlot, ClientSlot)> {
        let own = self
            .messages_per_client
            .take(client(peer), self.config.max_messages_per_ip)?;
        let near = self
            .messages_per_network
            .take(network(peer), self.config.max_messages_per_network)?;
        Some((own, near))
    }
}

/// The receiver.
#[derive(Clone)]
pub struct SmtpServer {
    shared: Arc<Shared>,
    connections: Arc<Semaphore>,
    connections_per_client: PerClient,
    connections_per_network: PerClient,
    client_rates: Buckets,
    network_rates: Buckets,
}

impl SmtpServer {
    /// A receiver in front of `backend`.
    pub fn new(backend: Arc<dyn Backend>, config: SmtpConfig) -> Self {
        let connections = Arc::new(Semaphore::new(config.max_connections));
        SmtpServer {
            shared: Arc::new(Shared {
                messages: Semaphore::new(config.max_messages_in_memory),
                messages_per_client: PerClient::default(),
                messages_per_network: PerClient::default(),
                config,
                backend,
            }),
            connections,
            connections_per_client: PerClient::default(),
            connections_per_network: PerClient::default(),
            client_rates: Buckets::default(),
            network_rates: Buckets::default(),
        }
    }

    /// The places a new connection from `ip` takes while it lasts, or the reply that
    /// refuses it.
    fn admit(
        &self,
        ip: IpAddr,
    ) -> Result<(tokio::sync::OwnedSemaphorePermit, ClientSlot, ClientSlot), Reply> {
        let config = &self.shared.config;
        let crowded = || Reply::new(421, "4.7.0", "Too many connections from your network");
        // The client's rate first, so that one past it does not use up its neighbours'.
        let in_time = self
            .client_rates
            .take(client(ip), config.connection_rate_per_client)
            && self
                .network_rates
                .take(network(ip), config.connection_rate_per_network);
        if !in_time {
            return Err(crowded());
        }
        let all = self
            .connections
            .clone()
            .try_acquire_owned()
            .map_err(|_| Reply::new(421, "4.3.2", "Service busy, try again later"))?;
        let own = self
            .connections_per_client
            .take(client(ip), config.max_connections_per_ip)
            .ok_or_else(crowded)?;
        let near = self
            .connections_per_network
            .take(network(ip), config.max_connections_per_network)
            .ok_or_else(crowded)?;
        Ok((all, own, near))
    }

    /// Run one session over an open connection.
    pub async fn session<S>(&self, stream: S, peer: IpAddr) -> std::io::Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send,
    {
        session::run(&self.shared, stream, peer).await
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
            let slots = match self.admit(ip) {
                Ok(slots) => slots,
                Err(busy) => {
                    // A short line always fits the socket buffer; never wait for the peer.
                    let _ = stream.try_write(busy.line().as_bytes());
                    let _ = tokio::time::timeout(Duration::from_secs(1), stream.shutdown()).await;
                    continue;
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_is_an_ipv4_address_or_an_ipv6_64() {
        let of = |ip: &str| client(ip.parse().unwrap()).to_string();
        assert_eq!(of("192.0.2.9"), "192.0.2.9");
        assert_eq!(of("::ffff:192.0.2.9"), "192.0.2.9");
        assert_eq!(of("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2::");
        let held = PerClient::default();
        let first = held.take("192.0.2.9".parse().unwrap(), 1).unwrap();
        assert!(held.take("192.0.2.9".parse().unwrap(), 1).is_none());
        drop(first);
        assert!(held.0.lock().unwrap().is_empty());
        assert!(held.take("192.0.2.9".parse().unwrap(), 0).is_none());
    }

    #[test]
    fn a_network_is_an_ipv4_24_or_an_ipv6_48() {
        let of = |ip: &str| network(ip.parse().unwrap()).to_string();
        assert_eq!(of("192.0.2.9"), "192.0.2.0");
        assert_eq!(of("::ffff:192.0.2.9"), "192.0.2.0");
        assert_eq!(of("2001:db8:1:2:3:4:5:6"), "2001:db8:1::");
    }

    #[tokio::test(start_paused = true)]
    async fn connections_refill_evenly_and_a_refusal_costs_nothing() {
        let buckets = Buckets::default();
        let rate = Rate {
            burst: 2,
            per_minute: 6,
        };
        let ip: IpAddr = "192.0.2.1".parse().unwrap();
        let one: IpAddr = "192.0.2.2".parse().unwrap();
        assert!(buckets.take(ip, rate) && buckets.take(ip, rate));
        for _ in 0..100 {
            assert!(!buckets.take(ip, rate));
        }
        assert!(buckets.take(one, rate));
        tokio::time::advance(Duration::from_secs(10)).await;
        assert!(buckets.take(ip, rate) && !buckets.take(ip, rate));
        let off = Rate {
            burst: 0,
            per_minute: 0,
        };
        assert!((0..1000).all(|_| buckets.take(ip, off)));
        // Memory stays bounded however many addresses come.
        for n in 0..(2 * MAX_BUCKETS as u32) {
            buckets.take(IpAddr::from(n.to_be_bytes()), rate);
        }
        assert!(buckets.0.lock().unwrap().len() <= MAX_BUCKETS);
    }
}
