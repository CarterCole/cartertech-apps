//! `healthcheck`: ask the server running with these settings whether it is ready, for a
//! container's health check, where there is no shell or HTTP client.

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use reqwest::{Client, redirect};

use crate::config::Env;
use crate::error::Error;

/// How long the answer may take: longer than `/readyz` waits for the database.
const TIMEOUT: Duration = Duration::from_secs(8);
/// How much of an answer is repeated.
const SHOWN: usize = 300;

/// `GET /readyz` on the health listener if there is one, else on the web listener.
pub async fn run(env: &Env, out: &mut impl Write) -> Result<(), Error> {
    let mut address = env.health_target()?;
    // A listener on every address is asked on this machine.
    if address.ip().is_unspecified() {
        address.set_ip(match address.ip() {
            IpAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
            IpAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
        });
    }
    let unhealthy = |why: String| Error::Unhealthy(format!("{address}: {why}"));
    let client = Client::builder()
        .timeout(TIMEOUT)
        .redirect(redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|_| unhealthy("cannot set up the HTTP client".into()))?;
    let answer = client
        .get(format!("http://{address}/readyz"))
        .send()
        .await
        .map_err(|e| unhealthy(format!("no answer: {}", e.without_url())))?;
    let status = answer.status();
    if status.is_success() {
        writeln!(out, "ready")?;
        return Ok(());
    }
    let body: String = answer
        .text()
        .await
        .unwrap_or_default()
        .chars()
        .take(SHOWN)
        .collect();
    Err(unhealthy(format!("{status}: {body}")))
}
