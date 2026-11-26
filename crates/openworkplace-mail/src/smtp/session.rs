//! One connection.

use std::io;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use openworkplace_types::EmailAddress;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{Instant, timeout, timeout_at};
use zeroize::Zeroizing;

use super::command::{self, Bad, Command};
use super::data::{Decoder, Fault};
use super::{Envelope, RecipientCheck, Reply, Shared, SmtpConfig, TlsCertificate, TlsInfo};

/// The longest command line, CRLF included.
const MAX_COMMAND: usize = 1024;
const READ_SIZE: usize = 8192;

struct Connection<S> {
    stream: S,
    /// Received and not yet used.
    buffer: Zeroizing<Vec<u8>>,
    /// How long a command may take to arrive, and a reply to leave.
    patience: Duration,
}

enum Line {
    Command(Vec<u8>),
    /// A bare CR or LF.
    Bare,
    TooLong,
    Closed,
    Timeout,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Connection<S> {
    fn new(stream: S, patience: Duration) -> Self {
        Connection {
            stream,
            // Room for a read after a partial line, so it rarely moves.
            buffer: Zeroizing::new(Vec::with_capacity(MAX_COMMAND + READ_SIZE)),
            patience,
        }
    }

    /// Read more into the buffer; 0 at the end of the stream, `None` past `deadline`.
    async fn fill(&mut self, deadline: Instant) -> io::Result<Option<usize>> {
        let mut chunk = Zeroizing::new([0u8; READ_SIZE]);
        // A timeout alone would let a peer that always has bytes ready run past it.
        if Instant::now() >= deadline {
            return Ok(None);
        }
        match timeout_at(deadline, self.stream.read(chunk.as_mut_slice())).await {
            Ok(n) => {
                let n = n?;
                self.buffer
                    .extend_from_slice(chunk.get(..n).unwrap_or_default());
                Ok(Some(n))
            }
            Err(_) => Ok(None),
        }
    }

    /// The next command line, which must be complete by the earlier of `session_end`
    /// and the command timeout, however many pieces it comes in.
    async fn line(&mut self, session_end: Instant) -> io::Result<Line> {
        let deadline = session_end.min(Instant::now() + self.patience);
        if Instant::now() >= session_end {
            return Ok(Line::Timeout);
        }
        loop {
            // The first CR or LF must be a CR followed by an LF.
            if let Some(at) = self.buffer.iter().position(|b| matches!(b, b'\r' | b'\n')) {
                if at + 2 > MAX_COMMAND {
                    return Ok(Line::TooLong);
                }
                match (self.buffer.get(at), self.buffer.get(at + 1)) {
                    (Some(b'\r'), Some(b'\n')) => {
                        let mut line: Vec<u8> = self.buffer.drain(..at + 2).collect();
                        line.truncate(at);
                        return Ok(Line::Command(line));
                    }
                    (Some(b'\r'), None) => {}
                    _ => return Ok(Line::Bare),
                }
            } else if self.buffer.len() >= MAX_COMMAND {
                return Ok(Line::TooLong);
            }
            match self.fill(deadline).await? {
                None => return Ok(Line::Timeout),
                Some(0) => return Ok(Line::Closed),
                Some(_) => {}
            }
        }
    }

    async fn send(&mut self, text: &str) -> io::Result<()> {
        timeout(self.patience, async {
            self.stream.write_all(text.as_bytes()).await?;
            self.stream.flush().await
        })
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
    }

    async fn reply(&mut self, reply: &Reply) -> io::Result<()> {
        self.send(&reply.line()).await
    }

    /// Send a last reply and close.
    async fn close(mut self, reply: Reply) -> io::Result<()> {
        self.reply(&reply).await?;
        // Say we are done writing and let the peer's remaining bytes arrive, so that
        // closing does not reset the connection before the reply is read.
        let _ = timeout(Duration::from_secs(2), async {
            self.stream.shutdown().await?;
            let mut sink = Zeroizing::new([0u8; READ_SIZE]);
            while self.stream.read(sink.as_mut_slice()).await? > 0 {}
            io::Result::Ok(())
        })
        .await;
        Ok(())
    }
}

struct Transaction {
    envelope: Envelope,
    group: Option<[u8; 16]>,
}

fn sequence(text: &'static str) -> Reply {
    Reply::new(503, "5.5.1", text)
}

/// What a session has used of its allowances. It is the server's own count, so it
/// outlasts the TLS handshake.
struct Spent {
    /// When the session may take no further command.
    end: Instant,
    errors: usize,
    unknown: usize,
    /// Commands since the start or the last accepted message.
    commands: usize,
    recipients: usize,
}

/// How a message ended.
enum Received {
    Message(Zeroizing<Vec<u8>>),
    Refused(Reply),
    /// Send this, if anything, and close.
    Close(Option<Reply>),
}

/// Read what follows the `354`, within the size limit, the timeouts and the least rate.
async fn receive<S: AsyncRead + AsyncWrite + Unpin>(
    c: &mut Connection<S>,
    config: &SmtpConfig,
) -> io::Result<Received> {
    let slow = |text| Ok(Received::Close(Some(Reply::new(421, "4.4.2", text))));
    let start = Instant::now();
    let end = start + config.data_timeout;
    let least = u128::from(config.min_data_rate) * config.data_rate_window.as_millis() / 1000;
    let mut window_end = start + config.data_rate_window;
    let mut in_window: u128 = 0;
    let mut last = start;
    let mut decoder = Decoder::new(config.max_message_size);
    loop {
        if let Some(used) = decoder.push(&c.buffer) {
            c.buffer.drain(..used);
            break;
        }
        in_window += c.buffer.len() as u128;
        c.buffer.clear();
        let now = Instant::now();
        let idle_end = last + config.data_block_timeout;
        if now >= end || now >= idle_end {
            return slow("Timeout during DATA");
        }
        if now >= window_end {
            if in_window < least {
                return slow("Message arriving too slowly");
            }
            // Each window stands alone: a burst earns no time to dawdle in.
            window_end = now + config.data_rate_window;
            in_window = 0;
        }
        match c.fill(end.min(idle_end).min(window_end)).await? {
            // One of the deadlines passed; the checks above say which.
            None => {}
            // A message cut short is not a message.
            Some(0) => return Ok(Received::Close(None)),
            Some(_) => last = Instant::now(),
        }
    }
    Ok(match decoder.finish() {
        Ok(message) => Received::Message(message),
        Err(Fault::BareNewline) => Received::Close(Some(Reply::new(
            554,
            "5.6.0",
            "Bare CR or LF in message, see RFC 5321 section 2.3.8",
        ))),
        Err(Fault::Nul) => Received::Refused(Reply::new(554, "5.6.0", "NUL octet in message")),
        Err(Fault::LineTooLong) => Received::Refused(Reply::new(554, "5.6.0", "Line too long")),
        Err(Fault::TooLarge) => Received::Refused(Reply::new(552, "5.3.4", "Message too big")),
    })
}

/// One connection: the greeting, and the dialogue before and after STARTTLS.
pub(super) async fn run<S: AsyncRead + AsyncWrite + Unpin + Send>(
    shared: &Shared,
    stream: S,
    peer: IpAddr,
) -> io::Result<()> {
    let config = &shared.config;
    let mut spent = Spent {
        end: Instant::now() + config.session_timeout,
        errors: 0,
        unknown: 0,
        commands: 0,
        recipients: 0,
    };
    let mut c = Connection::new(stream, config.command_timeout);
    c.send(&format!("220 {} ESMTP\r\n", config.hostname))
        .await?;
    let Some((stream, certificate)) = dialogue(shared, c, peer, None, &mut spent).await? else {
        return Ok(());
    };
    let deadline = spent.end.min(Instant::now() + config.handshake_timeout);
    let stream = timeout_at(deadline, certificate.acceptor().accept(stream))
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
    let info = TlsInfo::of(stream.get_ref().1)?;
    // A new connection: nothing read or learned before the handshake comes along.
    let c = Connection::new(stream, config.command_timeout);
    dialogue(shared, c, peer, Some(info), &mut spent).await?;
    Ok(())
}

/// Commands and replies over one stream, until it ends or turns to TLS: then the stream
/// comes back, with the certificate to hand it to.
async fn dialogue<S: AsyncRead + AsyncWrite + Unpin + Send>(
    shared: &Shared,
    mut c: Connection<S>,
    peer: IpAddr,
    tls: Option<TlsInfo>,
    spent: &mut Spent,
) -> io::Result<Option<(S, Arc<TlsCertificate>)>> {
    let config = &shared.config;
    let mut helo: Option<String> = None;
    let mut transaction: Option<Transaction> = None;

    /// Send a last reply, close, and leave the dialogue.
    macro_rules! close {
        ($reply:expr) => {{
            c.close($reply).await?;
            return Ok(None);
        }};
    }

    loop {
        let line = match c.line(spent.end).await? {
            Line::Command(line) => line,
            Line::Bare => close!(Reply::new(500, "5.5.2", "Bare CR or LF in a command")),
            Line::TooLong => close!(Reply::new(500, "5.5.2", "Line too long")),
            Line::Closed => return Ok(None),
            Line::Timeout => {
                close!(Reply::new(421, "4.4.2", "Timeout, closing the connection"))
            }
        };
        let command = command::parse(&line);
        match command {
            Ok(Command::Quit) => close!(Reply::new(221, "2.0.0", "Bye")),
            // Recipients have a count of their own: one message may need many.
            Ok(Command::Rcpt { .. }) => {
                spent.recipients += 1;
                if spent.recipients > config.max_session_recipients {
                    close!(Reply::new(
                        421,
                        "4.7.0",
                        "Too many recipients in one session"
                    ));
                }
            }
            _ => {
                spent.commands += 1;
                if spent.commands > config.max_commands {
                    close!(Reply::new(421, "4.7.0", "Too many commands without mail"));
                }
            }
        }
        let reply = match command {
            Err(Bad::Unknown) => Reply::new(500, "5.5.2", "Command not recognized"),
            Err(Bad::Syntax) => Reply::new(501, "5.5.4", "Syntax error"),
            Err(Bad::Path) => Reply::new(501, "5.1.3", "Bad address syntax"),
            Err(Bad::Parameter) => Reply::new(555, "5.5.4", "Parameter not recognized"),
            Ok(Command::Ehlo(name)) => {
                helo = Some(name);
                transaction = None;
                let starttls = if config.tls.is_some() && tls.is_none() {
                    "250-STARTTLS\r\n"
                } else {
                    ""
                };
                c.send(&format!(
                    "250-{}\r\n250-PIPELINING\r\n250-SIZE {}\r\n250-8BITMIME\r\n{starttls}\
                     250-ENHANCEDSTATUSCODES\r\n250 LIMITS RCPTMAX={}\r\n",
                    config.hostname, config.max_message_size, config.max_recipients
                ))
                .await?;
                continue;
            }
            Ok(Command::Helo(name)) => {
                helo = Some(name);
                transaction = None;
                c.send(&format!("250 {}\r\n", config.hostname)).await?;
                continue;
            }
            Ok(Command::StartTls) => match (&config.tls, &tls) {
                (_, Some(_)) => sequence("TLS already active"),
                (None, None) => Reply::new(502, "5.5.1", "Command not implemented"),
                (Some(certificate), None) => {
                    // Anything sent behind the command was sent in the clear, perhaps
                    // by someone else (CVE-2011-0411): no go-ahead, no reply. What
                    // arrives later is read by the handshake, never as a command.
                    if !c.buffer.is_empty() {
                        return Ok(None);
                    }
                    c.reply(&Reply::new(220, "2.0.0", "Ready to start TLS"))
                        .await?;
                    return Ok(Some((c.stream, certificate.clone())));
                }
            },
            Ok(Command::Mail { from, size }) => match (&helo, &transaction) {
                (None, _) => sequence("Send EHLO first"),
                (_, Some(_)) => sequence("A transaction is already open"),
                (Some(_), None) if size.is_some_and(|s| s > config.max_message_size as u64) => {
                    Reply::new(552, "5.3.4", "Message size exceeds the limit")
                }
                (Some(helo), None) => {
                    transaction = Some(Transaction {
                        envelope: Envelope {
                            client_ip: peer,
                            helo: helo.clone(),
                            mail_from: from,
                            recipients: Vec::new(),
                            tls: tls.clone(),
                        },
                        group: None,
                    });
                    Reply::new(250, "2.1.0", "Ok")
                }
            },
            Ok(Command::Rcpt { local, domain }) => match &mut transaction {
                None => sequence("Need MAIL first"),
                Some(t) if t.envelope.recipients.len() >= config.max_recipients => {
                    Reply::new(452, "4.5.3", "Too many recipients")
                }
                Some(t) => {
                    // An address the store could not hold is an address it does not know.
                    let address = EmailAddress::new(&local, &domain);
                    let check = match &address {
                        Ok(address) => shared.backend.check_recipient(address).await,
                        Err(_) => match EmailAddress::new("postmaster", &domain) {
                            Ok(probe) => match shared.backend.check_recipient(&probe).await {
                                RecipientCheck::NotHosted => RecipientCheck::NotHosted,
                                _ => RecipientCheck::UnknownUser,
                            },
                            Err(_) => RecipientCheck::NotHosted,
                        },
                    };
                    match (check, address) {
                        (RecipientCheck::Accepted { group }, Ok(address)) => {
                            if *t.group.get_or_insert(group) != group {
                                Reply::new(452, "4.5.3", "Send this recipient separately")
                            } else {
                                if !t.envelope.recipients.contains(&address) {
                                    t.envelope.recipients.push(address);
                                }
                                Reply::new(250, "2.1.5", "Ok")
                            }
                        }
                        (RecipientCheck::Refused(reply), _) => reply,
                        (check, _) => {
                            spent.unknown += 1;
                            if spent.unknown > config.max_unknown_recipients {
                                close!(Reply::new(421, "4.7.0", "Too many invalid recipients"));
                            }
                            if check == RecipientCheck::NotHosted {
                                Reply::new(550, "5.7.1", "Relaying denied")
                            } else {
                                Reply::new(550, "5.1.1", "Recipient address rejected: user unknown")
                            }
                        }
                    }
                }
            },
            Ok(Command::Data) => match transaction.take() {
                None => sequence("Need MAIL first"),
                Some(t) if t.envelope.recipients.is_empty() => {
                    transaction = Some(t);
                    sequence("No valid recipients")
                }
                Some(t) => {
                    if !c.buffer.is_empty() {
                        close!(Reply::new(503, "5.5.0", "Protocol synchronization error"));
                    }
                    // Held to the end of delivery. Each refusal ends the transaction;
                    // the client retries later.
                    let own = shared
                        .messages_per_client
                        .take(peer, config.max_messages_per_ip);
                    let Some(own) = own else {
                        let text = "Too many messages at once from your network, try again later";
                        c.reply(&Reply::new(451, "4.7.0", text)).await?;
                        continue;
                    };
                    let Ok(permit) = shared.messages.try_acquire() else {
                        c.reply(&Reply::new(451, "4.3.2", "Too busy, try again later"))
                            .await?;
                        continue;
                    };
                    c.send("354 End data with <CR><LF>.<CR><LF>\r\n").await?;
                    let reply = match receive(&mut c, config).await? {
                        Received::Message(message) => {
                            shared.backend.deliver(&t.envelope, message).await
                        }
                        Received::Refused(reply) => reply,
                        Received::Close(reply) => {
                            // Free the slots before waiting on the peer.
                            drop((permit, own));
                            match reply {
                                Some(reply) => close!(reply),
                                None => return Ok(None),
                            }
                        }
                    };
                    drop((permit, own));
                    tracing::info!(code = reply.code, status = reply.status, "end of data");
                    if matches!(reply.code, 200..=299) {
                        spent.commands = 0;
                    }
                    c.reply(&reply).await?;
                    continue;
                }
            },
            Ok(Command::Rset) => {
                transaction = None;
                Reply::new(250, "2.0.0", "Ok")
            }
            Ok(Command::Noop) => Reply::new(250, "2.0.0", "Ok"),
            Ok(Command::Vrfy) => Reply::new(252, "2.5.0", "Cannot verify the user"),
            Ok(Command::NotImplemented) => Reply::new(502, "5.5.1", "Command not implemented"),
            // Answered above.
            Ok(Command::Quit) => close!(Reply::new(221, "2.0.0", "Bye")),
        };
        if matches!(reply.code, 500..=599) {
            spent.errors += 1;
            if spent.errors > config.max_errors {
                close!(Reply::new(421, "4.7.0", "Too many errors"));
            }
        }
        c.reply(&reply).await?;
    }
}
