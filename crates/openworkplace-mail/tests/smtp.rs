//! The receiver's strictness, against a backend that records what it is given. No
//! database and no network beyond an in-memory pipe.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use openworkplace_mail::smtp::RecipientCheck;
use openworkplace_mail::{Backend, Envelope, Reply, SmtpConfig, SmtpServer};
use openworkplace_types::EmailAddress;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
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

#[tokio::test(start_paused = true)]
async fn a_silent_client_is_dropped() {
    let server = SmtpServer::new(Arc::new(Recorder::default()), config());
    let (mut client, service) = tokio::io::duplex(1024);
    let session =
        tokio::spawn(async move { server.session(service, "127.0.0.1".parse().unwrap()).await });
    let mut out = String::new();
    client.read_to_string(&mut out).await.unwrap();
    assert_eq!(codes(&out), [220, 421]);
    session.await.unwrap().unwrap();
}
