//! The SMTP client: one connection, one transaction (RFC 5321; STARTTLS RFC 3207; AUTH
//! PLAIN RFC 4954). Nothing of a message is logged.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use data_encoding::BASE64;
use openworkplace_store::TlsState;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::client::WebPkiServerVerifier;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{
    ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore, SignatureScheme,
};
use zeroize::Zeroizing;

use crate::{Credentials, Timeouts};

/// The longest reply line read, and the most lines of one reply.
const MAX_REPLY_LINE: u64 = 4096;
const MAX_REPLY_LINES: usize = 128;
/// The most characters of a reply kept.
const MAX_TEXT: usize = 500;

/// How the connection must be protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Security {
    /// STARTTLS if offered, whatever the certificate.
    Opportunistic,
    /// No STARTTLS: the retry after a failed handshake.
    Cleartext,
    /// STARTTLS, whatever the certificate.
    Encrypted,
    /// STARTTLS to a verified certificate.
    Verified,
    /// TLS from the start, to a verified certificate.
    Implicit,
}

/// Where to connect and as whom.
pub(crate) struct Target<'a> {
    pub address: SocketAddr,
    /// The name the certificate is for.
    pub host: &'a str,
    pub security: Security,
    pub auth: Option<&'a Credentials>,
    pub roots: &'a Arc<RootCertStore>,
}

/// A reply, normalized as RFC 8621 section 7 does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reply {
    pub code: u16,
    /// The enhanced status code: the peer's, or `x.0.0`.
    pub status: String,
    /// Printable text without the codes.
    pub text: String,
}

impl Reply {
    pub fn new(code: u16, status: &str, text: impl Into<String>) -> Self {
        Reply {
            code,
            status: status.to_owned(),
            text: text.into(),
        }
    }

    fn class(&self) -> u16 {
        self.code / 100
    }
}

/// What became of one recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    Accepted(Reply),
    Temporary(Reply),
    Permanent(Reply),
}

/// A transaction that reached a verdict for every recipient.
#[derive(Debug)]
pub(crate) struct Done {
    pub tls: TlsState,
    /// In the order of the recipients given.
    pub results: Vec<Verdict>,
}

/// The transaction got no further: another address or a later attempt may.
#[derive(Debug)]
pub(crate) struct Failed {
    pub reply: Reply,
    /// A 4xx came back after connecting, which has its own retry schedule.
    pub answered: bool,
    /// The TLS handshake failed: opportunistic delivery retries in cleartext.
    pub handshake: bool,
    pub tls: TlsState,
}

/// Accepts any certificate and notes whether it would have verified. The handshake's
/// signatures are still checked.
#[derive(Debug)]
struct Noting {
    inner: Arc<WebPkiServerVerifier>,
    verified: Arc<AtomicBool>,
}

impl ServerCertVerifier for Noting {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        let verified = self
            .inner
            .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
            .is_ok();
        self.verified.store(verified, Ordering::SeqCst);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

fn tls_config(
    roots: &Arc<RootCertStore>,
    must_verify: bool,
    verified: &Arc<AtomicBool>,
) -> Option<ClientConfig> {
    let provider = Arc::new(ring::default_provider());
    let verifier = WebPkiServerVerifier::builder_with_provider(roots.clone(), provider.clone())
        .build()
        .ok()?;
    let builder = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .ok()?;
    Some(if must_verify {
        verified.store(true, Ordering::SeqCst);
        builder.with_webpki_verifier(verifier).with_no_client_auth()
    } else {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Noting {
                inner: verifier,
                verified: verified.clone(),
            }))
            .with_no_client_auth()
    })
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// The peer went away, stayed silent or spoke nonsense.
const LOST: &str = "4.4.2";

fn lost(why: &str) -> Reply {
    Reply::new(421, LOST, why)
}

/// Whether `s` is an enhanced status code of class `class`.
fn enhanced(s: &str, class: u16) -> bool {
    let mut parts = s.split('.');
    let number = |p: Option<&str>| {
        p.is_some_and(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()))
    };
    parts.next() == Some(class.to_string().as_str())
        && number(parts.next())
        && number(parts.next())
        && parts.next().is_none()
}

struct Session {
    stream: BufReader<Box<dyn Stream>>,
    timeouts: Timeouts,
}

/// What `EHLO` offered.
#[derive(Debug, Default)]
struct Offered {
    starttls: bool,
    auth_plain: bool,
    size: Option<u64>,
    eight_bit: bool,
}

impl Session {
    async fn lines(&mut self) -> std::result::Result<(u16, Vec<String>), Reply> {
        let mut lines = Vec::new();
        loop {
            let mut raw = Vec::new();
            let n = (&mut self.stream)
                .take(MAX_REPLY_LINE)
                .read_until(b'\n', &mut raw)
                .await
                .map_err(|_| lost("The connection failed"))?;
            if n == 0 || !raw.ends_with(b"\n") {
                return Err(lost("The connection ended"));
            }
            let line: String = String::from_utf8_lossy(&raw)
                .trim_end_matches(['\r', '\n'])
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let code = line
                .get(..3)
                .filter(|c| c.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|c| c.parse::<u16>().ok())
                .filter(|c| (200..600).contains(c))
                .ok_or_else(|| lost("The server's reply is not SMTP"))?;
            let more = line.as_bytes().get(3) == Some(&b'-');
            lines.push(line.get(4..).unwrap_or_default().to_owned());
            if lines.len() > MAX_REPLY_LINES {
                return Err(lost("The server's reply is too long"));
            }
            if !more {
                return Ok((code, lines));
            }
        }
    }

    fn normalize(code: u16, lines: &[String]) -> Reply {
        let class = code / 100;
        let mut status = None;
        let mut text = String::new();
        for line in lines {
            let mut rest = line.as_str();
            if let Some((first, after)) = line.split_once(' ').or(Some((line.as_str(), "")))
                && enhanced(first, class)
            {
                status.get_or_insert_with(|| first.to_owned());
                rest = after;
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(rest.trim());
        }
        Reply {
            code,
            status: status.unwrap_or_else(|| format!("{class}.0.0")),
            text: text.chars().take(MAX_TEXT).collect(),
        }
    }

    async fn reply_within(&mut self, time: Duration) -> std::result::Result<Reply, Reply> {
        let (code, lines) = tokio::time::timeout(time, self.lines())
            .await
            .map_err(|_| lost("The server did not answer in time"))??;
        Ok(Self::normalize(code, &lines))
    }

    async fn reply(&mut self) -> std::result::Result<Reply, Reply> {
        self.reply_within(self.timeouts.command).await
    }

    async fn write(&mut self, bytes: &[u8]) -> std::result::Result<(), Reply> {
        let time = self.timeouts.command;
        let stream = self.stream.get_mut();
        tokio::time::timeout(time, async {
            stream.write_all(bytes).await?;
            stream.flush().await
        })
        .await
        .map_err(|_| lost("Sending timed out"))?
        .map_err(|_| lost("The connection failed"))
    }

    async fn command(&mut self, line: &str) -> std::result::Result<Reply, Reply> {
        self.write(format!("{line}\r\n").as_bytes()).await?;
        self.reply().await
    }

    async fn ehlo(&mut self, name: &str) -> std::result::Result<Offered, Reply> {
        self.write(format!("EHLO {name}\r\n").as_bytes()).await?;
        let (code, lines) = tokio::time::timeout(self.timeouts.command, self.lines())
            .await
            .map_err(|_| lost("The server did not answer in time"))??;
        if code != 250 {
            return Err(Self::normalize(code, &lines));
        }
        let mut offered = Offered::default();
        for line in lines.iter().skip(1) {
            let mut words = line.split_ascii_whitespace();
            let keyword = words.next().unwrap_or_default().to_ascii_uppercase();
            match keyword.as_str() {
                "STARTTLS" => offered.starttls = true,
                "8BITMIME" => offered.eight_bit = true,
                "SIZE" => offered.size = words.next().and_then(|s| s.parse().ok()),
                "AUTH" => offered.auth_plain = words.any(|m| m.eq_ignore_ascii_case("PLAIN")),
                _ => {}
            }
        }
        Ok(offered)
    }
}

/// Put TLS on the connection.
async fn handshake(
    stream: Box<dyn Stream>,
    target: &Target<'_>,
    timeouts: Timeouts,
) -> std::result::Result<(Box<dyn Stream>, TlsState), Failed> {
    let failed = |status: &str, why: &str| Failed {
        reply: Reply::new(451, status, why),
        answered: false,
        handshake: true,
        tls: TlsState::None,
    };
    let verified = Arc::new(AtomicBool::new(false));
    let must = matches!(target.security, Security::Verified | Security::Implicit);
    let config = tls_config(target.roots, must, &verified)
        .ok_or_else(|| failed("4.3.0", "TLS cannot be set up here"))?;
    let name = ServerName::try_from(target.host.to_owned())
        .map_err(|_| failed("4.7.10", "The host name cannot be used for TLS"))?;
    let secured = tokio::time::timeout(
        timeouts.command,
        TlsConnector::from(Arc::new(config)).connect(name, stream),
    )
    .await
    .map_err(|_| failed("4.7.10", "The TLS handshake timed out"))?
    .map_err(|_| {
        failed(
            "4.7.10",
            if must {
                "The TLS handshake failed or the certificate did not verify"
            } else {
                "The TLS handshake failed"
            },
        )
    })?;
    let state = if verified.load(Ordering::SeqCst) {
        TlsState::Verified
    } else {
        TlsState::Unverified
    };
    Ok((Box::new(secured), state))
}

/// The message as DATA sends it: dots stuffed, and the final dot. `message` ends in CRLF.
fn stuffed(message: &[u8]) -> Zeroizing<Vec<u8>> {
    let dots = message
        .split_inclusive(|b| *b == b'\n')
        .filter(|line| line.starts_with(b"."))
        .count();
    let mut out = Zeroizing::new(Vec::with_capacity(message.len() + dots + 3));
    for line in message.split_inclusive(|b| *b == b'\n') {
        if line.starts_with(b".") {
            out.push(b'.');
        }
        out.extend_from_slice(line);
    }
    out.extend_from_slice(b".\r\n");
    out
}

/// Run one transaction. Addresses must be checked `EmailAddress` forms: they go into
/// command lines.
pub(crate) async fn send(
    target: &Target<'_>,
    ehlo_name: &str,
    mail_from: &str,
    recipients: &[&str],
    message: &[u8],
    timeouts: Timeouts,
) -> std::result::Result<Done, Failed> {
    let mut tls = TlsState::None;
    // A reply before the transaction: `answered` if the peer said it.
    let failed = |reply: Reply, tls| Failed {
        answered: reply.status != LOST && reply.class() == 4,
        reply,
        handshake: false,
        tls,
    };
    let tcp = tokio::time::timeout(timeouts.connect, TcpStream::connect(target.address))
        .await
        .map_err(|_| failed(Reply::new(421, "4.4.1", "Connection timed out"), tls))?
        .map_err(|_| failed(Reply::new(421, "4.4.1", "Connection failed"), tls))?;
    let mut stream: Box<dyn Stream> = Box::new(tcp);
    if target.security == Security::Implicit {
        (stream, tls) = handshake(stream, target, timeouts).await?;
    }
    let mut session = Session {
        stream: BufReader::new(stream),
        timeouts,
    };
    let greeting = session.reply().await.map_err(|r| failed(r, tls))?;
    if greeting.code != 220 {
        let mut f = failed(greeting, tls);
        // A greeting refusal is about this host, not the recipients.
        if f.reply.class() == 5 {
            f.reply = Reply::new(
                421,
                "4.3.2",
                format!("Refused at greeting: {}", f.reply.text),
            );
        }
        return Err(f);
    }
    // A host's refusal of the session is not a verdict on a recipient.
    let session_refused = |r: Reply, tls| {
        let r = if r.class() == 5 {
            Reply::new(
                451,
                "4.5.0",
                format!("Refused by the server: {} {}", r.code, r.text),
            )
        } else {
            r
        };
        failed(r, tls)
    };
    let mut offered = session
        .ehlo(ehlo_name)
        .await
        .map_err(|r| session_refused(r, tls))?;
    let needs_tls = matches!(target.security, Security::Encrypted | Security::Verified);
    let no_tls = || Failed {
        reply: Reply::new(
            451,
            "4.7.10",
            "Encryption needed, and STARTTLS is not available",
        ),
        answered: false,
        handshake: false,
        tls: TlsState::None,
    };
    if !matches!(target.security, Security::Implicit | Security::Cleartext) {
        if offered.starttls {
            let go = session
                .command("STARTTLS")
                .await
                .map_err(|r| failed(r, tls))?;
            if go.code == 220 {
                // Bytes received past the reply were not protected: someone between may
                // have added them (CVE-2011-0411 class).
                if !session.stream.buffer().is_empty() {
                    return Err(failed(
                        Reply::new(421, "4.7.0", "Data followed the STARTTLS reply"),
                        tls,
                    ));
                }
                let (secured, state) =
                    handshake(session.stream.into_inner(), target, timeouts).await?;
                tls = state;
                session = Session {
                    stream: BufReader::new(secured),
                    timeouts,
                };
                offered = session
                    .ehlo(ehlo_name)
                    .await
                    .map_err(|r| session_refused(r, tls))?;
            } else if needs_tls {
                return Err(no_tls());
            }
        } else if needs_tls {
            return Err(no_tls());
        }
    }
    if let Some(auth) = target.auth {
        // Never in cleartext.
        if tls == TlsState::None {
            return Err(no_tls());
        }
        if !offered.auth_plain {
            return Err(failed(
                Reply::new(451, "4.7.0", "The relay does not offer AUTH PLAIN"),
                tls,
            ));
        }
        let token = Zeroizing::new(format!(
            "\0{}\0{}",
            auth.username.as_str(),
            auth.password.as_str()
        ));
        let line = Zeroizing::new(format!("AUTH PLAIN {}", BASE64.encode(token.as_bytes())));
        let reply = session.command(&line).await.map_err(|r| failed(r, tls))?;
        if reply.code != 235 {
            // The operator's fault, so never a bounce. The text may repeat the token.
            return Err(failed(
                Reply::new(
                    451,
                    "4.7.8",
                    format!("The relay refused the sign-in ({})", reply.code),
                ),
                tls,
            ));
        }
    }

    // From here replies are about the message and its recipients.
    let all = |result: Verdict| Done {
        tls,
        results: vec![result; recipients.len()],
    };
    let eight_bit = !message.is_ascii();
    if eight_bit && !offered.eight_bit {
        return Ok(all(Verdict::Permanent(Reply::new(
            554,
            "5.6.3",
            "The server takes only 7-bit messages",
        ))));
    }
    if offered
        .size
        .is_some_and(|max| max > 0 && message.len() as u64 > max)
    {
        return Ok(all(Verdict::Permanent(Reply::new(
            552,
            "5.3.4",
            "The message is larger than the server takes",
        ))));
    }
    let mut mail = format!("MAIL FROM:<{mail_from}>");
    if offered.size.is_some() {
        mail += &format!(" SIZE={}", message.len());
    }
    if eight_bit {
        mail += " BODY=8BITMIME";
    }
    let reply = session.command(&mail).await.map_err(|r| failed(r, tls))?;
    match reply.class() {
        2 => {}
        // 530 asks for a sign-in: a setting, not the message.
        5 if reply.code != 530 => return Ok(all(Verdict::Permanent(reply))),
        _ => return Err(session_refused(reply, tls)),
    }
    let mut results = Vec::with_capacity(recipients.len());
    for recipient in recipients {
        let reply = session
            .command(&format!("RCPT TO:<{recipient}>"))
            .await
            .map_err(|r| failed(r, tls))?;
        if reply.code == 421 {
            return Err(failed(reply, tls));
        }
        results.push(match reply.class() {
            2 => Verdict::Accepted(reply),
            5 => Verdict::Permanent(reply),
            _ => Verdict::Temporary(reply),
        });
    }
    if !results.iter().any(|r| matches!(r, Verdict::Accepted(_))) {
        let _ = session.command("QUIT").await;
        return Ok(Done { tls, results });
    }
    // A verdict on the message, for those accepted.
    let verdict = |results: Vec<Verdict>, reply: Reply| Done {
        tls,
        results: results
            .into_iter()
            .map(|r| match r {
                Verdict::Accepted(_) if reply.class() == 2 => Verdict::Accepted(reply.clone()),
                Verdict::Accepted(_) => Verdict::Permanent(reply.clone()),
                other => other,
            })
            .collect(),
    };
    let reply = session.command("DATA").await.map_err(|r| failed(r, tls))?;
    match reply.code {
        354 => {}
        500..600 => return Ok(verdict(results, reply)),
        _ => return Err(failed(reply, tls)),
    }
    session
        .write(&stuffed(message))
        .await
        .map_err(|r| failed(r, tls))?;
    // Lost here, the message may have arrived: it is retried (RFC 1047).
    let reply = session
        .reply_within(timeouts.data_end)
        .await
        .map_err(|r| failed(r, tls))?;
    let done = match reply.class() {
        2 | 5 => verdict(results, reply),
        _ => return Err(failed(reply, tls)),
    };
    let _ = tokio::time::timeout(Duration::from_secs(10), session.command("QUIT")).await;
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_are_stuffed_and_the_end_added() {
        let out = stuffed(b".a\r\nb.\r\n.\r\n..c\r\n");
        assert_eq!(out.as_slice(), b"..a\r\nb.\r\n..\r\n...c\r\n.\r\n");
    }

    #[test]
    fn a_reply_is_one_line_with_its_codes() {
        let lines = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let r = Session::normalize(550, &lines(&["5.1.1 No such", "5.1.1 user here"]));
        assert_eq!(r, Reply::new(550, "5.1.1", "No such user here"));
        let r = Session::normalize(451, &lines(&["try 4.2.1 later"]));
        assert_eq!(r, Reply::new(451, "4.0.0", "try 4.2.1 later"));
        // A status of another class is only text.
        let r = Session::normalize(250, &lines(&["5.0.0"]));
        assert_eq!(r, Reply::new(250, "2.0.0", "5.0.0"));
        let long = Session::normalize(250, &lines(&["x".repeat(900).as_str()]));
        assert_eq!(long.text.len(), MAX_TEXT);
    }
}
