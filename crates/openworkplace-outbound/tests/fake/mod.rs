//! A fake SMTP server on loopback that records what it is told and answers what a test
//! scripts, and the throwaway certificates it uses.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use data_encoding::BASE64;
use openworkplace_outbound::roots;
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::{RootCertStore, ServerConfig, crypto::ring};

/// A certificate authority made for one test.
pub struct Authority {
    pem: String,
    issuer: Issuer<'static, KeyPair>,
}

impl Authority {
    pub fn new() -> Authority {
        let mut params = CertificateParams::new(Vec::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().unwrap();
        let pem = params.self_signed(&key).unwrap().pem();
        Authority {
            pem,
            issuer: Issuer::new(params, key),
        }
    }

    /// The public roots and this authority.
    pub fn trusted(&self) -> Arc<RootCertStore> {
        roots(Some(self.pem.as_bytes())).unwrap()
    }

    /// A server configuration with a certificate for `names`.
    pub fn server(&self, names: &[&str]) -> Arc<ServerConfig> {
        let key = KeyPair::generate().unwrap();
        let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        let certificate = CertificateParams::new(names)
            .unwrap()
            .signed_by(&key, &self.issuer)
            .unwrap();
        let config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from_pem_slice(certificate.pem().as_bytes()).unwrap()],
                PrivateKeyDer::from_pem_slice(key.serialize_pem().as_bytes()).unwrap(),
            )
            .unwrap();
        Arc::new(config)
    }
}

/// How TLS is offered.
#[derive(Clone, Default)]
pub enum Tls {
    #[default]
    Off,
    Upgrade(Arc<ServerConfig>),
    Implicit(Arc<ServerConfig>),
    /// STARTTLS is offered and accepted, and the handshake then fails.
    Broken,
    /// Bytes follow the reply to STARTTLS in the same packet.
    Injected,
}

/// What the server does.
#[derive(Clone, Default)]
pub struct Script {
    pub tls: Tls,
    /// `AUTH PLAIN` user and password demanded.
    pub auth: Option<(String, String)>,
    /// Replies to `RCPT TO` for these addresses; others get `250`.
    pub rcpt: HashMap<String, String>,
    /// The reply to `MAIL`, if not `250`.
    pub mail: Option<String>,
    /// The reply after the message, if not `250`.
    pub data: Option<String>,
    /// The greeting, if not `220`.
    pub greeting: Option<String>,
}

/// A message the server accepted or refused after its final dot.
#[derive(Clone, Debug)]
pub struct Message {
    pub mail_from: String,
    pub recipients: Vec<String>,
    /// Dot-stuffing removed.
    pub data: Vec<u8>,
    pub tls: bool,
    pub authenticated: bool,
}

#[derive(Default)]
pub struct Seen {
    pub connections: usize,
    /// Every command line, with whether it came inside TLS.
    pub commands: Vec<(String, bool)>,
    pub messages: Vec<Message>,
}

#[derive(Clone)]
pub struct Server {
    pub address: SocketAddr,
    pub script: Arc<Mutex<Script>>,
    pub seen: Arc<Mutex<Seen>>,
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

impl Server {
    pub async fn start(script: Script) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = Server {
            address: listener.local_addr().unwrap(),
            script: Arc::new(Mutex::new(script)),
            seen: Arc::default(),
        };
        let accepting = server.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                accepting.seen.lock().unwrap().connections += 1;
                let session = accepting.clone();
                tokio::spawn(async move {
                    let script = session.script.lock().unwrap().clone();
                    session.session(Box::new(stream), script).await;
                });
            }
        });
        server
    }

    pub fn set(&self, change: impl FnOnce(&mut Script)) {
        change(&mut self.script.lock().unwrap());
    }

    pub fn messages(&self) -> Vec<Message> {
        self.seen.lock().unwrap().messages.clone()
    }

    pub fn commands(&self) -> Vec<(String, bool)> {
        self.seen.lock().unwrap().commands.clone()
    }

    pub fn connections(&self) -> usize {
        self.seen.lock().unwrap().connections
    }

    async fn session(&self, mut stream: Box<dyn Stream>, script: Script) {
        let mut tls = false;
        if let Tls::Implicit(config) = &script.tls {
            let Ok(secured) = TlsAcceptor::from(config.clone()).accept(stream).await else {
                return;
            };
            stream = Box::new(secured);
            tls = true;
        }
        let mut stream = BufReader::new(stream);
        let say = async |stream: &mut BufReader<Box<dyn Stream>>, text: &str| {
            let _ = stream
                .get_mut()
                .write_all(format!("{text}\r\n").as_bytes())
                .await;
            let _ = stream.get_mut().flush().await;
        };
        say(
            &mut stream,
            script.greeting.as_deref().unwrap_or("220 fake ESMTP"),
        )
        .await;
        let mut authenticated = false;
        let mut mail_from = String::new();
        let mut recipients = Vec::new();
        loop {
            let mut line = String::new();
            if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end().to_owned();
            self.seen.lock().unwrap().commands.push((line.clone(), tls));
            let upper = line.to_ascii_uppercase();
            if upper.starts_with("EHLO") {
                let mut offers = vec!["fake", "8BITMIME", "SIZE 10000000"];
                if !tls && !matches!(script.tls, Tls::Off | Tls::Implicit(_)) {
                    offers.push("STARTTLS");
                }
                if script.auth.is_some() && tls {
                    offers.push("AUTH PLAIN LOGIN");
                }
                let last = offers.len() - 1;
                for (i, offer) in offers.iter().enumerate() {
                    let dash = if i == last { ' ' } else { '-' };
                    say(&mut stream, &format!("250{dash}{offer}")).await;
                }
            } else if upper == "STARTTLS" {
                match &script.tls {
                    Tls::Upgrade(config) => {
                        say(&mut stream, "220 go ahead").await;
                        let plain = stream.into_inner();
                        let Ok(secured) = TlsAcceptor::from(config.clone()).accept(plain).await
                        else {
                            return;
                        };
                        stream = BufReader::new(Box::new(secured));
                        tls = true;
                    }
                    Tls::Injected => {
                        say(&mut stream, "220 go ahead\r\n250 injected").await;
                    }
                    Tls::Broken => {
                        say(&mut stream, "220 go ahead").await;
                        // Answer the client's hello with something else.
                        let mut hello = [0; 5];
                        let _ = stream.read_exact(&mut hello).await;
                        say(&mut stream, "this is not a TLS handshake").await;
                        return;
                    }
                    _ => say(&mut stream, "502 no").await,
                }
            } else if let Some(token) = line.strip_prefix("AUTH PLAIN ") {
                let expected = script
                    .auth
                    .as_ref()
                    .map(|(user, password)| format!("\0{user}\0{password}"));
                let given = BASE64.decode(token.as_bytes()).unwrap_or_default();
                if expected.is_some_and(|e| e.as_bytes() == given) {
                    authenticated = true;
                    say(&mut stream, "235 2.7.0 welcome").await;
                } else {
                    // Repeats what it was sent, as some servers do.
                    say(&mut stream, &format!("535 5.7.8 bad credentials {token}")).await;
                }
            } else if let Some(rest) = line.strip_prefix("MAIL FROM:<") {
                if script.auth.is_some() && !authenticated {
                    say(&mut stream, "530 5.7.0 authentication required").await;
                    continue;
                }
                mail_from = rest.split('>').next().unwrap_or_default().to_owned();
                recipients.clear();
                say(
                    &mut stream,
                    script.mail.as_deref().unwrap_or("250 2.1.0 ok"),
                )
                .await;
            } else if let Some(rest) = line.strip_prefix("RCPT TO:<") {
                let to = rest.split('>').next().unwrap_or_default().to_owned();
                // Read now, so a test can change it between attempts.
                let reply = script.rcpt.get(&to).cloned();
                match reply {
                    Some(reply) => {
                        if reply.starts_with('2') {
                            recipients.push(to);
                        }
                        say(&mut stream, &reply).await;
                    }
                    None => {
                        recipients.push(to);
                        say(&mut stream, "250 2.1.5 ok").await;
                    }
                }
            } else if upper == "DATA" {
                say(&mut stream, "354 end with .").await;
                let mut data = Vec::new();
                loop {
                    let mut raw = Vec::new();
                    if stream.read_until(b'\n', &mut raw).await.unwrap_or(0) == 0 {
                        return;
                    }
                    if raw == b".\r\n" {
                        break;
                    }
                    let kept = raw.strip_prefix(b".").unwrap_or(&raw);
                    data.extend_from_slice(kept);
                }
                self.seen.lock().unwrap().messages.push(Message {
                    mail_from: mail_from.clone(),
                    recipients: recipients.clone(),
                    data,
                    tls,
                    authenticated,
                });
                say(
                    &mut stream,
                    script.data.as_deref().unwrap_or("250 2.0.0 queued"),
                )
                .await;
            } else if upper == "QUIT" {
                say(&mut stream, "221 bye").await;
                return;
            } else {
                say(&mut stream, "502 5.5.1 unknown").await;
            }
        }
    }
}
