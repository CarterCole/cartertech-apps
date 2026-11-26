//! STARTTLS (RFC 3207): what is offered, what the handshake discards, and the certificate
//! files. No database and no network beyond an in-memory pipe.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use openworkplace_mail::smtp::{RecipientCheck, TlsError, TlsInfo};
use openworkplace_mail::{Backend, Envelope, Reply, SmtpConfig, SmtpServer, TlsCertificate};
use openworkplace_types::EmailAddress;
use tokio::io::DuplexStream;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::{self, ClientConfig, RootCertStore, SupportedProtocolVersion};
use zeroize::Zeroizing;

const HOST: &str = "mx.example.net";

/// What reached the backend.
#[derive(Default)]
struct Recorder {
    checked: AtomicUsize,
    envelopes: Mutex<Vec<Envelope>>,
}

#[async_trait]
impl Backend for Recorder {
    async fn check_recipient(&self, _: &EmailAddress) -> RecipientCheck {
        self.checked.fetch_add(1, Ordering::SeqCst);
        RecipientCheck::Accepted { group: [1; 16] }
    }

    async fn deliver(&self, envelope: &Envelope, _: Zeroizing<Vec<u8>>) -> Reply {
        self.envelopes.lock().unwrap().push(envelope.clone());
        Reply::new(250, "2.0.0", "Ok: queued")
    }
}

/// A directory of certificate files, removed when dropped.
struct Files {
    dir: PathBuf,
    cert: PathBuf,
    key: PathBuf,
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Files {
    fn new(name: &str) -> Files {
        let dir = std::env::temp_dir().join(format!("ow-tls-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Files {
            cert: dir.join("cert.pem"),
            key: dir.join("key.pem"),
            dir,
        }
    }

    /// Write a new self-signed certificate and its key; the certificate.
    fn issue(&self) -> CertificateDer<'static> {
        let issued = rcgen::generate_simple_self_signed(vec![HOST.to_owned()]).unwrap();
        std::fs::write(&self.cert, issued.cert.pem()).unwrap();
        std::fs::write(&self.key, issued.signing_key.serialize_pem()).unwrap();
        issued.cert.der().clone()
    }

    fn load(&self) -> Result<Arc<TlsCertificate>, TlsError> {
        TlsCertificate::load(&self.cert, &self.key)
    }
}

struct Setup {
    server: SmtpServer,
    recorder: Arc<Recorder>,
    certificate: Arc<TlsCertificate>,
    der: CertificateDer<'static>,
    files: Files,
}

fn setup_with(name: &str, change: impl FnOnce(&mut SmtpConfig)) -> Setup {
    let files = Files::new(name);
    let der = files.issue();
    let certificate = files.load().unwrap();
    let mut config = SmtpConfig::new(HOST);
    config.tls = Some(certificate.clone());
    change(&mut config);
    let recorder = Arc::new(Recorder::default());
    Setup {
        server: SmtpServer::new(recorder.clone(), config),
        recorder,
        certificate,
        der,
        files,
    }
}

fn setup(name: &str) -> Setup {
    setup_with(name, |_| {})
}

type Session = JoinHandle<std::io::Result<()>>;

/// The next reply, all its lines; empty once the server has closed.
async fn reply<S: AsyncRead + Unpin>(stream: &mut BufReader<S>) -> String {
    let mut reply = String::new();
    loop {
        let at = reply.len();
        match stream.read_line(&mut reply).await {
            Ok(0) | Err(_) => return reply,
            Ok(_) if reply.as_bytes().get(at + 3) == Some(&b' ') => return reply,
            Ok(_) => {}
        }
    }
}

async fn send<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut BufReader<S>, line: &str) -> String {
    stream
        .get_mut()
        .write_all(format!("{line}\r\n").as_bytes())
        .await
        .unwrap();
    stream.get_mut().flush().await.unwrap();
    reply(stream).await
}

impl Setup {
    /// A connection that has read the greeting.
    async fn connect(&self) -> (BufReader<DuplexStream>, Session) {
        let server = self.server.clone();
        let (client, service) = tokio::io::duplex(1 << 16);
        let session =
            tokio::spawn(
                async move { server.session(service, "192.0.2.7".parse().unwrap()).await },
            );
        let mut client = BufReader::new(client);
        assert!(reply(&mut client).await.starts_with("220 "));
        (client, session)
    }

    /// A connection that was told to start TLS.
    async fn ready(&self) -> (DuplexStream, Session) {
        let (mut client, session) = self.connect().await;
        assert!(
            send(&mut client, "EHLO a.example")
                .await
                .contains("250-STARTTLS\r\n")
        );
        let ready = send(&mut client, "STARTTLS").await;
        assert!(ready.starts_with("220 2.0.0 "), "{ready}");
        assert!(client.buffer().is_empty());
        (client.into_inner(), session)
    }
}

async fn handshake(
    stream: DuplexStream,
    trusted: &CertificateDer<'static>,
    version: &'static SupportedProtocolVersion,
) -> std::io::Result<BufReader<TlsStream<DuplexStream>>> {
    let mut roots = RootCertStore::empty();
    roots.add(trusted.clone()).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[version])
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(HOST).unwrap();
    let stream = TlsConnector::from(Arc::new(config))
        .connect(name, stream)
        .await?;
    Ok(BufReader::new(stream))
}

const TLS13: &SupportedProtocolVersion = &rustls::version::TLS13;
const TLS12: &SupportedProtocolVersion = &rustls::version::TLS12;

#[tokio::test]
async fn starttls_is_offered_only_with_a_certificate() {
    let mut config = SmtpConfig::new(HOST);
    assert!(config.tls.is_none());
    config.tls = None;
    let server = SmtpServer::new(Arc::new(Recorder::default()), config);
    let (client, service) = tokio::io::duplex(1 << 16);
    tokio::spawn(async move { server.session(service, "192.0.2.7".parse().unwrap()).await });
    let mut client = BufReader::new(client);
    reply(&mut client).await;
    assert!(
        !send(&mut client, "EHLO a.example")
            .await
            .contains("STARTTLS")
    );
    assert!(
        send(&mut client, "STARTTLS")
            .await
            .starts_with("502 5.5.1 ")
    );
}

#[tokio::test]
async fn mail_arrives_over_tls_1_2_and_1_3_and_the_envelope_says_so() {
    for (version, name) in [(TLS13, "TLSv1.3"), (TLS12, "TLSv1.2")] {
        let s = setup(name);
        let (stream, session) = s.ready().await;
        let mut tls = handshake(stream, &s.der, version).await.unwrap();
        // No second greeting: the client speaks first.
        let ehlo = send(&mut tls, "EHLO a.example").await;
        assert!(ehlo.starts_with("250-"), "{ehlo}");
        assert!(!ehlo.contains("STARTTLS"));
        assert!(send(&mut tls, "STARTTLS").await.starts_with("503 5.5.1 "));
        for (line, code) in [
            ("MAIL FROM:<>", "250"),
            ("RCPT TO:<bob@example.com>", "250"),
            ("DATA", "354"),
            ("Subject: x\r\n.", "250"),
            ("QUIT", "221"),
        ] {
            let got = send(&mut tls, line).await;
            assert!(got.starts_with(code), "{line}: {got}");
        }
        tls.shutdown().await.unwrap();
        session.await.unwrap().unwrap();
        let envelopes = s.recorder.envelopes.lock().unwrap();
        let TlsInfo { version, cipher } = envelopes[0].tls.clone().unwrap();
        assert_eq!(version, name);
        assert!(
            cipher.starts_with("TLS_") && !cipher.starts_with("TLS13_"),
            "{cipher}"
        );
    }
}

#[tokio::test]
async fn nothing_known_before_tls_survives_it() {
    let s = setup("discard");
    let (mut client, _session) = s.connect().await;
    send(&mut client, "EHLO a.example").await;
    assert!(send(&mut client, "MAIL FROM:<>").await.starts_with("250"));
    assert!(
        send(&mut client, "RCPT TO:<bob@example.com>")
            .await
            .starts_with("250")
    );
    assert!(send(&mut client, "STARTTLS").await.starts_with("220"));
    let mut tls = handshake(client.into_inner(), &s.der, TLS13).await.unwrap();
    // The transaction is gone, and so is the EHLO.
    assert!(send(&mut tls, "DATA").await.starts_with("503"));
    let mail = send(&mut tls, "MAIL FROM:<>").await;
    assert_eq!(mail, "503 5.5.1 Send EHLO first\r\n");
}

#[tokio::test]
async fn starttls_takes_no_parameters() {
    let s = setup("parameters");
    let (mut client, _session) = s.connect().await;
    let got = send(&mut client, "STARTTLS now").await;
    assert!(got.starts_with("501 5.5.4 "), "{got}");
}

/// CVE-2011-0411: commands sent in the clear behind STARTTLS must not run, in the clear
/// or inside the session.
#[tokio::test]
async fn commands_pipelined_behind_starttls_are_never_run() {
    for injected in [
        "MAIL FROM:<>\r\nRCPT TO:<bob@example.com>\r\n",
        "RCPT TO:<bob@example.com>\r\n",
        // Even half a command.
        "N",
    ] {
        let s = setup("injection");
        let (mut client, session) = s.connect().await;
        send(&mut client, "EHLO a.example").await;
        send(&mut client, "MAIL FROM:<>").await;
        let one_segment = format!("STARTTLS\r\n{injected}");
        client
            .get_mut()
            .write_all(one_segment.as_bytes())
            .await
            .unwrap();
        // Closed without a word: no 220, and no reply to what was smuggled.
        let mut out = String::new();
        client.read_to_string(&mut out).await.unwrap();
        assert_eq!(out, "", "{injected:?}");
        session.await.unwrap().unwrap();
        assert_eq!(s.recorder.checked.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn cleartext_after_the_go_ahead_ends_the_connection() {
    let s = setup("late");
    let (mut stream, session) = s.ready().await;
    // In a packet of its own, after the server has looked at what it had: the handshake
    // reads it, so it can never become a command.
    stream
        .write_all(b"MAIL FROM:<>\r\nRCPT TO:<bob@example.com>\r\n")
        .await
        .unwrap();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).await.unwrap();
    // At most a TLS alert, never an SMTP reply.
    assert!(
        !out.windows(3).any(|w| w == b"250" || w == b"503"),
        "{out:?}"
    );
    session.await.unwrap().unwrap_err();
    assert_eq!(s.recorder.checked.load(Ordering::SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn a_handshake_that_does_not_finish_is_cut_off() {
    let s = setup_with("stalled", |c| c.handshake_timeout = Duration::from_secs(9));
    let (mut stream, session) = s.ready().await;
    let since = Instant::now();
    // The start of a record, and no more.
    stream.write_all(&[22, 3, 1]).await.unwrap();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).await.unwrap();
    assert!(out.is_empty());
    let after = since.elapsed();
    assert!(
        after >= Duration::from_secs(9) && after < Duration::from_secs(10),
        "{after:?}"
    );
    session.await.unwrap().unwrap_err();
}

#[tokio::test(start_paused = true)]
async fn limits_outlast_the_handshake() {
    let s = setup_with("limits", |c| c.max_commands = 4);
    let (stream, _session) = s.ready().await;
    // EHLO and STARTTLS used two of four.
    let mut tls = handshake(stream, &s.der, TLS13).await.unwrap();
    assert!(send(&mut tls, "NOOP").await.starts_with("250"));
    assert!(send(&mut tls, "NOOP").await.starts_with("250"));
    assert!(send(&mut tls, "NOOP").await.starts_with("421 4.7.0 "));
}

async fn served(s: &Setup, trusted: &CertificateDer<'static>) -> std::io::Result<()> {
    let (stream, _session) = s.ready().await;
    handshake(stream, trusted, TLS13).await.map(|_| ())
}

#[tokio::test]
async fn a_changed_certificate_is_taken_without_a_restart() {
    let s = setup("reload");
    assert!(!s.certificate.reload().unwrap(), "nothing changed");
    served(&s, &s.der).await.unwrap();

    let next = s.files.issue();
    served(&s, &next).await.unwrap_err();
    assert!(s.certificate.reload().unwrap());
    served(&s, &next).await.unwrap();
    served(&s, &s.der).await.unwrap_err();

    // A half-written or mismatched pair changes nothing.
    let key = std::fs::read(&s.files.key).unwrap();
    s.files.issue();
    std::fs::write(&s.files.key, &key).unwrap();
    assert!(matches!(s.certificate.reload(), Err(TlsError::Mismatch)));
    std::fs::write(&s.files.cert, "-----BEGIN CERTIFICATE-----\nMII").unwrap();
    s.certificate.reload().unwrap_err();
    std::fs::remove_file(&s.files.cert).unwrap();
    s.certificate.reload().unwrap_err();
    served(&s, &next).await.unwrap();
}

#[test]
fn unusable_certificate_files_are_refused_without_quoting_them() {
    let files = Files::new("unusable");
    let missing = files.load().unwrap_err();
    assert!(matches!(missing, TlsError::Certificate(_)), "{missing}");
    files.issue();
    let key = std::fs::read_to_string(&files.key).unwrap();
    std::fs::write(&files.key, "secretmarker").unwrap();
    let e = files.load().unwrap_err();
    assert!(matches!(e, TlsError::Key(_)), "{e}");
    assert!(!format!("{e} {e:?}").contains("secretmarker"));
    // The files swapped round.
    std::fs::write(&files.key, &key).unwrap();
    TlsCertificate::load(&files.key, &files.cert).unwrap_err();
    // Neither the key nor the certificate shows in debug output.
    let loaded = files.load().unwrap();
    let body = key.lines().nth(1).unwrap();
    assert!(!format!("{loaded:?}").contains(body));
}
