//! One connection.

use std::io;
use std::net::IpAddr;
use std::time::Duration;

use openworkplace_types::EmailAddress;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{Instant, timeout, timeout_at};
use zeroize::Zeroizing;

use super::command::{self, Bad, Command};
use super::data::{Decoder, Fault};
use super::{Envelope, RecipientCheck, Reply, Shared};

/// The longest command line, CRLF included.
const MAX_COMMAND: usize = 1024;
const READ_SIZE: usize = 8192;

struct Connection<S> {
    stream: S,
    /// Received and not yet used.
    buffer: Zeroizing<Vec<u8>>,
    idle: Duration,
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
    /// Read more into the buffer; 0 at the end of the stream.
    async fn fill(&mut self, deadline: Instant) -> io::Result<Option<usize>> {
        let deadline = deadline.min(Instant::now() + self.idle);
        let mut chunk = Zeroizing::new([0u8; READ_SIZE]);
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

    async fn line(&mut self) -> io::Result<Line> {
        let deadline = Instant::now() + self.idle;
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
        timeout(self.idle, async {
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

pub(super) async fn run<S: AsyncRead + AsyncWrite + Unpin + Send>(
    shared: &Shared,
    stream: S,
    peer: IpAddr,
) -> io::Result<()> {
    let config = &shared.config;
    let mut c = Connection {
        stream,
        // Room for a read after a partial line, so it rarely moves.
        buffer: Zeroizing::new(Vec::with_capacity(MAX_COMMAND + READ_SIZE)),
        idle: config.idle_timeout,
    };
    c.send(&format!("220 {} ESMTP\r\n", config.hostname))
        .await?;

    let mut helo: Option<String> = None;
    let mut transaction: Option<Transaction> = None;
    let mut errors = 0;
    let mut unknown = 0;

    loop {
        let line = match c.line().await? {
            Line::Command(line) => line,
            Line::Bare => {
                let reply = Reply::new(500, "5.5.2", "Bare CR or LF in a command");
                return c.close(reply).await;
            }
            Line::TooLong => {
                return c.close(Reply::new(500, "5.5.2", "Line too long")).await;
            }
            Line::Closed => return Ok(()),
            Line::Timeout => {
                let reply = Reply::new(421, "4.4.2", "Timeout, closing the connection");
                return c.close(reply).await;
            }
        };
        let reply = match command::parse(&line) {
            Err(Bad::Unknown) => Reply::new(500, "5.5.2", "Command not recognized"),
            Err(Bad::Syntax) => Reply::new(501, "5.5.4", "Syntax error"),
            Err(Bad::Path) => Reply::new(501, "5.1.3", "Bad address syntax"),
            Err(Bad::Parameter) => Reply::new(555, "5.5.4", "Parameter not recognized"),
            Ok(Command::Ehlo(name)) => {
                helo = Some(name);
                transaction = None;
                c.send(&format!(
                    "250-{}\r\n250-PIPELINING\r\n250-SIZE {}\r\n250-8BITMIME\r\n\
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
                            unknown += 1;
                            if unknown > config.max_unknown_recipients {
                                let reply = Reply::new(421, "4.7.0", "Too many invalid recipients");
                                return c.close(reply).await;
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
                        let reply = Reply::new(503, "5.5.0", "Protocol synchronization error");
                        return c.close(reply).await;
                    }
                    let Ok(permit) = shared.messages.try_acquire() else {
                        // The transaction is over; the client retries later.
                        c.reply(&Reply::new(451, "4.3.2", "Too busy, try again later"))
                            .await?;
                        continue;
                    };
                    c.send("354 End data with <CR><LF>.<CR><LF>\r\n").await?;
                    let deadline = Instant::now() + config.data_timeout;
                    let mut decoder = Decoder::new(config.max_message_size);
                    loop {
                        if let Some(used) = decoder.push(&c.buffer) {
                            c.buffer.drain(..used);
                            break;
                        }
                        c.buffer.clear();
                        match c.fill(deadline).await? {
                            None => {
                                let reply = Reply::new(421, "4.4.2", "Timeout during DATA");
                                return c.close(reply).await;
                            }
                            // A message cut short is not a message.
                            Some(0) => return Ok(()),
                            Some(_) => {}
                        }
                    }
                    let reply = match decoder.finish() {
                        Ok(message) => shared.backend.deliver(&t.envelope, message).await,
                        Err(Fault::BareNewline) => {
                            let reply = Reply::new(
                                554,
                                "5.6.0",
                                "Bare CR or LF in message, see RFC 5321 section 2.3.8",
                            );
                            return c.close(reply).await;
                        }
                        Err(Fault::Nul) => Reply::new(554, "5.6.0", "NUL octet in message"),
                        Err(Fault::LineTooLong) => Reply::new(554, "5.6.0", "Line too long"),
                        Err(Fault::TooLarge) => Reply::new(552, "5.3.4", "Message too big"),
                    };
                    drop(permit);
                    tracing::info!(code = reply.code, status = reply.status, "end of data");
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
            Ok(Command::Quit) => return c.close(Reply::new(221, "2.0.0", "Bye")).await,
        };
        if matches!(reply.code, 500..=503 | 555) {
            errors += 1;
            if errors > config.max_errors {
                return c.close(Reply::new(421, "4.7.0", "Too many errors")).await;
            }
        }
        c.reply(&reply).await?;
    }
}
