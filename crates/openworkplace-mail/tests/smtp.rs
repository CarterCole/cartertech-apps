//! The receiver's strictness, against a backend that records what it is given. No
//! database and no network beyond an in-memory pipe.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use openworkplace_mail::smtp::{Rate, RecipientCheck};
use openworkplace_mail::{Backend, Envelope, Reply, SmtpConfig, SmtpServer};
use openworkplace_types::EmailAddress;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};
use zeroize::Zeroizing;

#[derive(Default)]
struct Recorder(Mutex<Vec<(Vec<String>, Vec<u8>)>>);

#[async_trait]
impl Backend for Recorder {
    async fn check_recipient(&self, address: &EmailAddress) -> RecipientCheck {
        match (address.local(), address.domain()) {
            (_, "far.example") => RecipientCheck::Accepted { group: [2; 16] },
            ("bob" | "amy", "example.com") => RecipientCheck::Accepted { group: [1; 16] },
            (_, "example.com") => RecipientCheck::UnknownUser,
            _ => RecipientCheck::NotHosted,
        }
    }

    async fn deliver(&self, envelope: &Envelope, message: Zeroizing<Vec<u8>>) -> Reply {
        let to = envelope.recipients.iter().map(|r| r.to_string()).collect();
        self.0.lock().unwrap().push((to, message.to_vec()));
        Reply::new(250, "2.0.0", "Ok: queued")
    }
}

/// Send `input` in one piece and read until the server closes.
async fn talk(config: SmtpConfig, input: &[u8]) -> (String, Vec<(Vec<String>, Vec<u8>)>) {
    let recorder = Arc::new(Recorder::default());
    let server = SmtpServer::new(recorder.clone(), config);
    let (mut client, service) = tokio::io::duplex(1 << 20);
    let session =
        tokio::spawn(async move { server.session(service, "127.0.0.1".parse().unwrap()).await });
    client.write_all(input).await.unwrap();
    client.shutdown().await.unwrap();
    let mut out = String::new();
    client.read_to_string(&mut out).await.unwrap();
    session.await.unwrap().unwrap();
    let got = recorder.0.lock().unwrap().clone();
    (out, got)
}

/// Send each step and wait for its reply, as a client that does not pipeline data does.
async fn steps(config: SmtpConfig, steps: &[&[u8]]) -> (String, Vec<(Vec<String>, Vec<u8>)>) {
    let recorder = Arc::new(Recorder::default());
    let server = SmtpServer::new(recorder.clone(), config);
    let (mut client, service) = tokio::io::duplex(1 << 20);
    let session =
        tokio::spawn(async move { server.session(service, "127.0.0.1".parse().unwrap()).await });
    let mut out = String::new();
    let mut buf = [0u8; 4096];
    let n = client.read(&mut buf).await.unwrap();
    out += &String::from_utf8_lossy(&buf[..n]);
    for step in steps {
        client.write_all(step).await.unwrap();
        let n = client.read(&mut buf).await.unwrap();
        out += &String::from_utf8_lossy(&buf[..n]);
    }
    client.shutdown().await.unwrap();
    client.read_to_string(&mut out).await.unwrap();
    session.await.unwrap().unwrap();
    let got = recorder.0.lock().unwrap().clone();
    (out, got)
}

fn config() -> SmtpConfig {
    SmtpConfig::new("mx.example.net")
}

/// The reply codes, one per reply.
fn codes(transcript: &str) -> Vec<u16> {
    transcript
        .lines()
        .filter(|l| l.as_bytes().get(3) == Some(&b' '))
        .map(|l| l[..3].parse().unwrap())
        .collect()
}

const OPEN: [&[u8]; 4] = [
    b"EHLO client.example\r\n",
    b"MAIL FROM:<ann@sender.example>\r\n",
    b"RCPT TO:<bob@example.com>\r\n",
    b"DATA\r\n",
];

#[tokio::test]
async fn delivers_one_message_and_keeps_the_session() {
    let mut all = OPEN.to_vec();
    all.push(b"From: a@sender.example\r\n\r\n..hi\r\n.\r\n");
    all.push(b"RSET\r\n");
    all.push(b"QUIT\r\n");
    let (out, got) = steps(config(), &all).await;
    assert_eq!(codes(&out), [220, 250, 250, 250, 354, 250, 250, 221]);
    assert!(out.contains("250-SIZE 52428800\r\n"));
    assert!(!out.contains("STARTTLS") && !out.contains("AUTH"));
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, ["bob@example.com"]);
    assert_eq!(got[0].1, b"From: a@sender.example\r\n\r\n.hi\r\n");
}

#[tokio::test]
async fn smuggled_transactions_are_never_run() {
    for fake in [
        &b"\n.\n"[..],
        b"\n.\r\n",
        b"\r\n.\n",
        b"\r.\r",
        b"\r\n\0.\r\n",
    ] {
        let body = [
            &b"From: a@sender.example\r\n\r\nx"[..],
            fake,
            b"MAIL FROM:<evil@sender.example>\r\nRCPT TO:<amy@example.com>\r\nDATA\r\n\
              From: ceo@example.com\r\n\r\nsmuggled\r\n.\r\n",
        ]
        .concat();
        let mut all = OPEN.to_vec();
        all.push(&body);
        let (out, got) = steps(config(), &all).await;
        assert_eq!(codes(&out), [220, 250, 250, 250, 354, 554], "{fake:?}");
        assert!(got.is_empty(), "{fake:?}");
    }
}

#[tokio::test]
async fn bare_newlines_in_commands_close_the_connection() {
    for input in [
        &b"EHLO a.example\nQUIT\r\n"[..],
        b"EHLO a.example\rQUIT\r\n",
        b"NOOP\n",
    ] {
        let (out, _) = talk(config(), input).await;
        assert_eq!(codes(&out), [220, 500], "{input:?}");
    }
    let long = [&b"NOOP "[..], &[b'a'; 2000], b"\r\n"].concat();
    let (out, _) = talk(config(), &long).await;
    assert_eq!(codes(&out), [220, 500]);
}

#[tokio::test]
async fn data_may_not_be_pipelined_ahead() {
    let input = [&OPEN.concat()[..], b"From: a@sender.example\r\n\r\n.\r\n"].concat();
    let (out, got) = talk(config(), &input).await;
    assert_eq!(codes(&out), [220, 250, 250, 250, 503]);
    assert!(got.is_empty());
}

#[tokio::test]
async fn no_relaying_and_no_guessing() {
    let (out, got) = talk(
        config(),
        b"EHLO a.example\r\nRCPT TO:<bob@example.com>\r\nDATA\r\nMAIL FROM:<>\r\nDATA\r\n\
          RCPT TO:<x@elsewhere.example>\r\nRCPT TO:<x%elsewhere.example@example.com>\r\n\
          RCPT TO:<@example.com:x@elsewhere.example>\r\n\
          RCPT TO:<\"x@elsewhere.example\"@example.com>\r\n\
          RCPT TO:<bob@example.com>\r\nRCPT TO:<z@far.example>\r\n\
          RCPT TO:<nobody@example.com>\r\nRCPT TO:<nobody2@example.com>\r\n\
          RCPT TO:<amy@example.com>\r\n",
    )
    .await;
    assert_eq!(
        codes(&out),
        // 421 after the sixth unknown recipient.
        [
            220, 250, 503, 503, 250, 503, 550, 550, 550, 550, 250, 452, 550, 421
        ]
    );
    assert_eq!(out.matches("550 5.7.1 Relaying denied").count(), 2);
    assert!(got.is_empty());
}

#[tokio::test]
async fn sizes_and_limits() {
    let mut small = config();
    small.max_message_size = 100;
    small.max_recipients = 1;
    let big = [&[b'a'; 200][..], b"\r\n.\r\n"].concat();
    let all: Vec<&[u8]> = vec![
        b"EHLO a.example\r\n",
        b"MAIL FROM:<> SIZE=101\r\n",
        b"MAIL FROM:<> SIZE=99999999999999999999999\r\n",
        b"MAIL FROM:<> SIZE=100\r\n",
        b"RCPT TO:<bob@example.com>\r\n",
        b"RCPT TO:<amy@example.com>\r\n",
        b"DATA\r\n",
        &big,
        b"STARTTLS\r\n",
        b"QUIT\r\n",
    ];
    let (out, got) = steps(small, &all).await;
    assert_eq!(
        codes(&out),
        [220, 250, 552, 552, 250, 250, 452, 354, 552, 502, 221]
    );
    assert!(got.is_empty());

    let mut strict = config();
    strict.max_errors = 2;
    let (out, _) = talk(strict, b"A\r\nB\r\nC\r\nNOOP\r\n").await;
    assert_eq!(codes(&out), [220, 500, 500, 421]);
}

#[test]
fn the_default_timeouts_are_at_least_those_of_rfc_5321() {
    // Section 4.5.3.2: five minutes for a command, three for a block of data, and ten
    // for the end of it.
    let c = config();
    assert!(c.command_timeout >= Duration::from_secs(300));
    assert!(c.data_block_timeout >= Duration::from_secs(180));
    assert!(c.data_timeout >= Duration::from_secs(600));
    assert!(c.min_data_rate > 0 && c.max_messages_per_ip < c.max_messages_in_memory);
}

/// A client of one session over a pipe, which reads one reply at a time.
struct Peer {
    stream: BufReader<DuplexStream>,
    session: JoinHandle<std::io::Result<()>>,
}

impl Peer {
    /// Connect from `ip` and read the greeting.
    async fn from(server: &SmtpServer, ip: &str) -> Peer {
        let server = server.clone();
        let ip = ip.parse().unwrap();
        let (client, service) = tokio::io::duplex(1 << 16);
        let session = tokio::spawn(async move { server.session(service, ip).await });
        let mut peer = Peer {
            stream: BufReader::new(client),
            session,
        };
        assert!(peer.reply().await.starts_with("220 "));
        peer
    }

    async fn new(server: &SmtpServer) -> Peer {
        Peer::from(server, "192.0.2.1").await
    }

    /// The next reply, all its lines; empty once the server has closed.
    async fn reply(&mut self) -> String {
        let mut reply = String::new();
        loop {
            let at = reply.len();
            if self.stream.read_line(&mut reply).await.unwrap() == 0
                || reply.as_bytes().get(at + 3) == Some(&b' ')
            {
                return reply;
            }
        }
    }

    async fn write(&mut self, bytes: &[u8]) {
        self.stream.get_mut().write_all(bytes).await.unwrap();
    }

    async fn send(&mut self, command: &str) -> String {
        self.write(format!("{command}\r\n").as_bytes()).await;
        self.reply().await
    }

    async fn expect(&mut self, command: &str, start: &str) {
        let reply = self.send(command).await;
        assert!(reply.starts_with(start), "{command}: {reply}");
    }

    /// Open a transaction up to the `354`.
    async fn data(&mut self) {
        self.expect("EHLO client.example", "250").await;
        self.expect("MAIL FROM:<>", "250").await;
        self.expect("RCPT TO:<bob@example.com>", "250").await;
        self.expect("DATA", "354").await;
    }

    /// The server closes, after sending nothing more.
    async fn closed(mut self) {
        assert_eq!(self.reply().await, "");
        drop(self.stream);
        self.session.await.unwrap().unwrap();
    }
}

fn server(config: SmtpConfig) -> SmtpServer {
    SmtpServer::new(Arc::new(Recorder::default()), config)
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// How long after `since` the next reply came, checked to be `start`.
async fn replied_after(peer: &mut Peer, since: Instant, start: &str) -> Duration {
    let reply = peer.reply().await;
    assert!(reply.starts_with(start), "{reply}");
    since.elapsed()
}

#[tokio::test(start_paused = true)]
async fn a_silent_client_is_dropped_after_the_command_timeout() {
    let mut c = config();
    c.command_timeout = secs(7);
    let mut peer = Peer::new(&server(c)).await;
    let since = Instant::now();
    let after = replied_after(&mut peer, since, "421 4.4.2 ").await;
    assert!(after >= secs(7) && after < secs(8), "{after:?}");
    peer.closed().await;
}

#[tokio::test(start_paused = true)]
async fn each_command_has_the_timeout_however_slowly_it_is_typed() {
    let mut c = config();
    c.command_timeout = secs(10);
    let mut peer = Peer::new(&server(c)).await;
    // Each command has the whole time again.
    for _ in 0..3 {
        sleep(secs(8)).await;
        peer.expect("NOOP", "250").await;
    }
    // One octet at a time does not extend it.
    let since = Instant::now();
    for octet in b"NOO" {
        sleep(secs(3)).await;
        peer.write(&[*octet]).await;
    }
    let after = replied_after(&mut peer, since, "421 4.4.2 ").await;
    assert!(after < secs(13), "{after:?}");
}

#[tokio::test(start_paused = true)]
async fn a_session_does_not_last_for_ever() {
    let mut c = config();
    c.command_timeout = secs(10);
    c.session_timeout = secs(25);
    let mut peer = Peer::new(&server(c)).await;
    let since = Instant::now();
    for _ in 0..3 {
        sleep(secs(8)).await;
        peer.expect("NOOP", "250").await;
    }
    let after = replied_after(&mut peer, since, "421 4.4.2 ").await;
    assert!(after >= secs(25) && after < secs(26), "{after:?}");
}

#[tokio::test(start_paused = true)]
async fn data_that_stops_or_takes_too_long_is_cut_off() {
    let mut c = config();
    c.min_data_rate = 0;
    c.data_block_timeout = secs(20);
    c.data_rate_window = secs(5);
    c.data_timeout = secs(100);
    let server = server(c);

    let mut silent = Peer::new(&server).await;
    silent.data().await;
    sleep(secs(15)).await;
    silent.write(b"A: b\r\n").await;
    let since = Instant::now();
    let after = replied_after(&mut silent, since, "421 4.4.2 ").await;
    assert!(after >= secs(20) && after < secs(21), "{after:?}");

    let mut endless = Peer::new(&server).await;
    endless.data().await;
    let since = Instant::now();
    for _ in 0..9 {
        sleep(secs(10)).await;
        endless.write(b"x\r\n").await;
    }
    let after = replied_after(&mut endless, since, "421 4.4.2 ").await;
    assert!(after >= secs(100) && after < secs(101), "{after:?}");
}

/// 100 octets a second over windows of 5 seconds, and one message slot.
fn rated() -> SmtpConfig {
    let mut c = config();
    c.min_data_rate = 100;
    c.data_rate_window = secs(5);
    c.max_messages_in_memory = 1;
    c
}

#[tokio::test(start_paused = true)]
async fn a_slow_sender_loses_its_message_slot() {
    let server = server(rated());
    let mut slow = Peer::new(&server).await;
    let mut next = Peer::from(&server, "192.0.2.2").await;
    slow.data().await;
    next.expect("EHLO other.example", "250").await;
    next.expect("MAIL FROM:<>", "250").await;
    next.expect("RCPT TO:<amy@example.com>", "250").await;
    next.expect("DATA", "451 4.3.2 ").await;

    // A burst earns no credit: the window after it is measured on its own.
    let since = Instant::now();
    slow.write(&[&[b'a'; 900][..], b"\r\n"].concat()).await;
    let (mut read, mut write) = tokio::io::split(slow.stream.into_inner());
    let drip = tokio::spawn(async move {
        // Ten octets a second, well within every idle timeout.
        while write.write_all(b"b").await.is_ok() {
            sleep(Duration::from_millis(100)).await;
        }
    });
    let mut out = String::new();
    read.read_to_string(&mut out).await.unwrap();
    assert!(out.starts_with("421 4.4.2 "), "{out}");
    assert!(since.elapsed() < secs(13), "{:?}", since.elapsed());
    drip.abort();

    next.expect("MAIL FROM:<>", "250").await;
    next.expect("RCPT TO:<amy@example.com>", "250").await;
    next.expect("DATA", "354").await;
}

#[tokio::test(start_paused = true)]
async fn a_sender_above_the_minimum_rate_is_served() {
    let mut peer = Peer::new(&server(rated())).await;
    peer.data().await;
    // 120 octets a second for half a minute.
    for _ in 0..30 {
        sleep(secs(1)).await;
        peer.write(&[&[b'a'; 118][..], b"\r\n"].concat()).await;
    }
    peer.expect(".", "250").await;
}

#[tokio::test]
async fn one_address_cannot_take_every_message_slot() {
    let mut c = config();
    c.max_messages_in_memory = 3;
    c.max_messages_per_ip = 1;
    let server = server(c);
    // Addresses of one IPv6 /64 count as one client.
    let mut first = Peer::from(&server, "2001:db8:1:2::1").await;
    first.data().await;
    let mut second = Peer::from(&server, "2001:db8:1:2:ffff::2").await;
    second.expect("EHLO b.example", "250").await;
    second.expect("MAIL FROM:<>", "250").await;
    second.expect("RCPT TO:<bob@example.com>", "250").await;
    second.expect("DATA", "451 4.7.0 ").await;
    let mut other = Peer::from(&server, "2001:db8:1:3::1").await;
    other.data().await;
    // The slot is free once the message is done.
    first.expect(".", "250").await;
    second.expect("MAIL FROM:<>", "250").await;
    second.expect("RCPT TO:<bob@example.com>", "250").await;
    second.expect("DATA", "354").await;
}

#[tokio::test]
async fn one_network_cannot_take_every_message_slot() {
    for (near, also, third, far) in [
        // An IPv4 /24, and an IPv6 /48.
        ("192.0.2.1", "192.0.2.2", "192.0.2.255", "192.0.3.1"),
        (
            "2001:db8:1:2::1",
            "2001:db8:1:3::1",
            "2001:db8:1:ffff::1",
            "2001:db8:2::1",
        ),
    ] {
        let mut c = config();
        c.max_messages_in_memory = 4;
        c.max_messages_per_network = 2;
        let server = server(c);
        let mut first = Peer::from(&server, near).await;
        first.data().await;
        let mut second = Peer::from(&server, also).await;
        second.data().await;
        let mut refused = Peer::from(&server, third).await;
        refused.expect("EHLO c.example", "250").await;
        refused.expect("MAIL FROM:<>", "250").await;
        refused.expect("RCPT TO:<bob@example.com>", "250").await;
        refused.expect("DATA", "451 4.7.0 ").await;
        Peer::from(&server, far).await.data().await;
        first.expect(".", "250").await;
        refused.expect("MAIL FROM:<>", "250").await;
        refused.expect("RCPT TO:<bob@example.com>", "250").await;
        refused.expect("DATA", "354").await;
    }
}

#[tokio::test]
async fn connections_are_limited_per_network_and_by_rate() {
    // Every connection here is from one address: first the network's count.
    let mut c = config();
    c.max_connections_per_network = 2;
    let address = listening(c).await;
    let held = (greeted(address).await, greeted(address).await);
    assert!(held.0.1.starts_with("220 ") && held.1.1.starts_with("220 "));
    let line = greeted(address).await.1;
    assert!(line.starts_with("421 4.7.0 "), "{line}");
    // And how fast they come, however soon they go.
    for network in [false, true] {
        let mut c = config();
        let rate = Rate {
            burst: 3,
            per_minute: 1,
        };
        if network {
            c.connection_rate_per_network = rate;
        } else {
            c.connection_rate_per_client = rate;
        }
        let address = listening(c).await;
        for _ in 0..3 {
            let line = greeted(address).await.1;
            assert!(line.starts_with("220 "), "{line}");
        }
        let (mut stream, line) = greeted(address).await;
        assert!(line.starts_with("421 4.7.0 "), "{network}: {line}");
        assert_eq!(stream.read_line(&mut String::new()).await.unwrap(), 0);
    }
}

/// A listening server, and what a new connection to it is greeted with.
async fn listening(config: SmtpConfig) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = server(config);
    tokio::spawn(async move { server.serve(listener, std::future::pending()).await });
    address
}

async fn greeted(address: std::net::SocketAddr) -> (BufReader<TcpStream>, String) {
    let mut stream = BufReader::new(TcpStream::connect(address).await.unwrap());
    let mut line = String::new();
    stream.read_line(&mut line).await.unwrap();
    (stream, line)
}

#[tokio::test]
async fn connections_are_limited_per_address_and_in_all() {
    for (all, per_ip, refusal) in [(10, 2, "421 4.7.0 "), (2, 10, "421 4.3.2 ")] {
        let mut c = config();
        c.max_connections = all;
        c.max_connections_per_ip = per_ip;
        let address = listening(c).await;
        let first = greeted(address).await;
        let second = greeted(address).await;
        assert!(first.1.starts_with("220 ") && second.1.starts_with("220 "));
        let (mut third, line) = greeted(address).await;
        assert!(line.starts_with(refusal), "{line}");
        assert_eq!(third.read_line(&mut String::new()).await.unwrap(), 0);
        // A place is free again once a connection ends.
        drop(first);
        let mut tries = 0;
        while !greeted(address).await.1.starts_with("220 ") {
            tries += 1;
            assert!(tries < 100);
            sleep(Duration::from_millis(20)).await;
        }
    }
}

#[tokio::test]
async fn recipients_are_limited_per_session() {
    let mut c = config();
    c.max_recipients = 2;
    c.max_session_recipients = 3;
    let mut peer = Peer::new(&server(c)).await;
    peer.expect("EHLO a.example", "250").await;
    {
        peer.expect("MAIL FROM:<>", "250").await;
        peer.expect("RCPT TO:<bob@example.com>", "250").await;
        peer.expect("RCPT TO:<amy@example.com>", "250").await;
        peer.expect("RCPT TO:<bob@example.com>", "452 4.5.3 ").await;
        peer.expect("RSET", "250").await;
    }
    peer.expect("MAIL FROM:<>", "250").await;
    peer.expect("RCPT TO:<bob@example.com>", "421 4.7.0 ").await;
    peer.closed().await;
}

#[tokio::test]
async fn every_refused_command_counts_as_an_error() {
    let mut c = config();
    c.max_errors = 3;
    let mut peer = Peer::new(&server(c)).await;
    peer.expect("EHLO a.example", "250").await;
    peer.expect("MAIL FROM:<> SIZE=999999999", "552").await;
    peer.expect("AUTH PLAIN", "502").await;
    peer.expect("MAIL FROM:<>", "250").await;
    peer.expect("RCPT TO:<x@elsewhere.example>", "550").await;
    peer.expect("FOO", "421 4.7.0 ").await;
    peer.closed().await;
}

#[tokio::test]
async fn commands_that_deliver_nothing_are_limited() {
    for flood in ["NOOP", "RSET", "EHLO a.example", "VRFY bob", "MAIL FROM:<>"] {
        let mut c = config();
        c.max_commands = 5;
        c.max_errors = 100;
        let mut peer = Peer::new(&server(c)).await;
        for _ in 0..5 {
            let reply = peer.send(flood).await;
            assert!(!reply.starts_with("421"), "{flood}: {reply}");
        }
        peer.expect(flood, "421 4.7.0 ").await;
        peer.closed().await;
    }
}

#[tokio::test]
async fn a_delivered_message_renews_the_command_allowance() {
    let mut c = config();
    c.max_commands = 5;
    let mut peer = Peer::new(&server(c)).await;
    peer.expect("EHLO a.example", "250").await;
    for _ in 0..4 {
        peer.expect("MAIL FROM:<>", "250").await;
        // Recipients have a limit of their own.
        for _ in 0..8 {
            peer.expect("RCPT TO:<bob@example.com>", "250").await;
        }
        peer.expect("DATA", "354").await;
        peer.expect(".", "250").await;
    }
    peer.expect("QUIT", "221").await;
}
