//! Fetching key logs from a Kith hub (`GET /v1/kel/{did}`). The log proves itself, but
//! an old one served by someone in the middle would hide a revocation, so only HTTPS is
//! used, or plain HTTP to this machine.

use std::time::Duration;

use async_trait::async_trait;
use kith_core::kel::Event;
use openworkplace_mail::{LogSource, MAX_LOG_BYTES, is_kith_did};
use reqwest::{Client, Url, redirect};

use crate::error::Error;

/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(5);

/// A hub reached over HTTP.
#[derive(Debug)]
pub struct HttpHub {
    client: Client,
    base: Url,
}

/// The hub's base URL, if it is one this server will use.
pub fn base_url(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let scheme = url.scheme() == "https" || (url.scheme() == "http" && local);
    let plain = url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    (scheme && plain && url.host_str().is_some()).then_some(url)
}

impl HttpHub {
    pub fn new(base: Url) -> Result<Self, Error> {
        let mut client = Client::builder()
            .timeout(TIMEOUT)
            .redirect(redirect::Policy::none())
            .user_agent(concat!("openworkplace/", env!("CARGO_PKG_VERSION")));
        if base.scheme() == "http" {
            // Loopback: a proxy would send it elsewhere.
            client = client.no_proxy();
        }
        let client = client
            .build()
            .map_err(|_| Error::Config("cannot set up the HTTP client".into()))?;
        Ok(HttpHub { client, base })
    }
}

/// The error without the URL, which names the account's identity.
fn failed(e: reqwest::Error) -> String {
    let e = e.without_url();
    format!("the request failed: {e}")
}

#[async_trait]
impl LogSource for HttpHub {
    async fn fetch(&self, did: &str) -> Result<Vec<Event>, String> {
        if !is_kith_did(did) {
            return Err("not a did:kith identity".into());
        }
        let url = format!("{}/v1/kel/{did}", self.base.as_str().trim_end_matches('/'));
        let mut response = self.client.get(url).send().await.map_err(failed)?;
        if !response.status().is_success() {
            return Err(format!("the hub answered {}", response.status()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            if body.len() + chunk.len() > MAX_LOG_BYTES {
                return Err("the key log is too large".into());
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| "the answer is not a key log".into())
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn only_https_or_this_machine_is_used() {
        for good in [
            "https://accounts.example.com",
            "https://example.com/hub/",
            "http://127.0.0.1:8787",
            "http://localhost:8787",
            "http://[::1]:8787",
        ] {
            assert!(base_url(good).is_some(), "{good}");
        }
        for bad in [
            "http://accounts.example.com",
            "http://127.0.0.1.example.com",
            "https://user:secret@example.com",
            "https://example.com/?a=b",
            "file:///tmp/log",
            "example.com",
        ] {
            assert!(base_url(bad).is_none(), "{bad}");
        }
    }

    /// Answer one request with `response`; returns the request line.
    async fn once(response: String) -> (Url, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let served = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 2048];
            let n = stream.read(&mut request).await.unwrap();
            // The client may hang up early on a response it refuses.
            let _ = stream.write_all(response.as_bytes()).await;
            String::from_utf8_lossy(&request[..n])
                .lines()
                .next()
                .unwrap()
                .to_owned()
        });
        (base_url(&format!("http://{address}/")).unwrap(), served)
    }

    fn ok(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
             connection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[tokio::test]
    async fn the_key_log_route_is_read_and_anything_else_refused() {
        let did = "did:kith:abc";
        let (url, served) = once(ok("[]")).await;
        assert!(
            HttpHub::new(url)
                .unwrap()
                .fetch(did)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(served.await.unwrap(), "GET /v1/kel/did:kith:abc HTTP/1.1");
        let large = ok(&" ".repeat(MAX_LOG_BYTES + 1));
        for (response, why) in [
            (ok("{}"), "not a key log"),
            (large, "too large"),
            (
                "HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:1/\r\ncontent-length: 0\r\n\r\n"
                    .to_owned(),
                "302",
            ),
        ] {
            let (url, _served) = once(response).await;
            let e = HttpHub::new(url).unwrap().fetch(did).await.unwrap_err();
            assert!(e.contains(why), "{why}: {e}");
        }
    }
}
