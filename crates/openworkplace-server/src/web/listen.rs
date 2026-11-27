//! Accepting the web app's connections: so many at once, in all and from one client, a
//! bounded time for the head of each request (which also ends an idle connection), and
//! an age after which a connection takes no further request.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;
use tower::ServiceExt;

use super::limits::{Limits, network};

/// The most the head of a request may be.
const MAX_HEAD: usize = 64 * 1024;
/// How long open requests may finish after shutdown is asked.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(6);
const BUSY: &[u8] = b"HTTP/1.1 503 Service Unavailable\r\nconnection: close\r\n\
    retry-after: 5\r\ncontent-length: 0\r\n\r\n";

/// How many connections each client has open.
#[derive(Clone, Default)]
struct PerClient(Arc<Mutex<HashMap<IpAddr, u32>>>);

/// Counts one of them while it lives.
struct Slot {
    held: PerClient,
    client: IpAddr,
}

impl PerClient {
    fn take(&self, ip: IpAddr, max: u32) -> Option<Slot> {
        let client = network(ip);
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let held = map.get(&client).copied().unwrap_or(0);
        if held >= max {
            return None;
        }
        map.insert(client, held + 1);
        Some(Slot {
            held: self.clone(),
            client,
        })
    }
}

impl Drop for Slot {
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

async fn stopped(mut stop: watch::Receiver<bool>) {
    // An error means the sender is gone, which also ends the server.
    let _ = stop.wait_for(|stop| *stop).await;
}

/// Serve one connection until it ends, grows old or the server stops.
async fn connection(
    stream: TcpStream,
    peer: SocketAddr,
    router: Router,
    limits: Arc<Limits>,
    stop: watch::Receiver<bool>,
) {
    let service = service_fn(move |request: hyper::Request<Incoming>| {
        let mut request = request.map(Body::new);
        // Who the peer is, for the limits and the hub's own.
        request.extensions_mut().insert(ConnectInfo(peer));
        let router = router.clone();
        async move { Ok::<_, Infallible>(router.oneshot(request).await.unwrap_or_else(|e| match e {})) }
    });
    let served = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_timeout)
        .max_buf_size(MAX_HEAD)
        .serve_connection(TokioIo::new(stream), service);
    let mut served = std::pin::pin!(served);
    let grace = tokio::select! {
        done = served.as_mut() => return ended(done),
        // A request under way then may still take its whole time.
        () = tokio::time::sleep(limits.connection_age) => limits.upload_timeout,
        () = stopped(stop) => SHUTDOWN_GRACE,
    };
    served.as_mut().graceful_shutdown();
    if let Ok(done) = tokio::time::timeout(grace, served).await {
        ended(done);
    }
}

fn ended(done: hyper::Result<()>) {
    if let Err(e) = done {
        tracing::debug!(timeout = e.is_timeout(), "a web connection ended");
    }
}

/// Serve `router` until asked to stop. Behind a proxy every connection is the proxy's,
/// so only the total is limited.
pub async fn serve(
    listener: TcpListener,
    router: Router,
    limits: Arc<Limits>,
    behind_proxy: bool,
    stop: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let total = Arc::new(Semaphore::new(limits.max_connections as usize));
    let clients = PerClient::default();
    let per_client = if behind_proxy {
        u32::MAX
    } else {
        limits.max_connections_per_client
    };
    let mut connections = JoinSet::new();
    let shutdown = stopped(stop.clone());
    let mut shutdown = std::pin::pin!(shutdown);
    loop {
        while connections.try_join_next().is_some() {}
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
        let slots = total
            .clone()
            .try_acquire_owned()
            .ok()
            .zip(clients.take(peer.ip(), per_client));
        let Some(slots) = slots else {
            // A short answer fits the socket buffer; never wait for the peer.
            let _ = stream.try_write(BUSY);
            let _ = tokio::time::timeout(Duration::from_millis(100), stream.shutdown()).await;
            continue;
        };
        let served = connection(stream, peer, router.clone(), limits.clone(), stop.clone());
        connections.spawn(async move {
            let _slots = slots;
            served.await;
        });
    }
    let drain = async { while connections.join_next().await.is_some() {} };
    if tokio::time::timeout(SHUTDOWN_GRACE, drain).await.is_err() {
        connections.shutdown().await;
    }
    Ok(())
}
