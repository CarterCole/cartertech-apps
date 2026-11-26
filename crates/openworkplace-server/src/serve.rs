//! `serve`: check that the database role cannot cross tenants, receive mail, sweep
//! abandoned blobs, answer health checks, and stop cleanly. `migrate` prepares the
//! database; this process never holds its owner's credentials.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Json;
use axum::routing::get;
use openworkplace_mail::mailauth::DnsAuthentication;
use openworkplace_mail::{
    Authenticator, Directory, MailConfig, MailService, NoAuthentication, SmtpConfig, SmtpServer,
    TlsCertificate,
};
use openworkplace_store::{BlobStore, CrossTenant, DirBlobStore, PENDING_GRACE, PgStore, sweep};
use serde::Serialize;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::config::{Env, SenderAuth, ServeConfig, is_loopback};
use crate::error::Error;
use crate::identity;

/// Database connections of the server.
const CONNECTIONS: u32 = 20;
/// How long a readiness probe waits for the database.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// The most objects one call to the sweeper's store takes.
const SWEEP_BATCH: u64 = 1000;
/// Between looks at the certificate files for a change.
const TLS_RELOAD_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone)]
struct Health {
    store: PgStore,
    blob_dir: PathBuf,
    starttls: bool,
}

#[derive(Serialize)]
struct Readiness {
    database: bool,
    blobs: bool,
    /// Whether row-level security still binds the database role. False too when the
    /// database does not answer.
    isolation: bool,
    /// Whether SMTP offers STARTTLS. Not a dependency: it does not change the status.
    starttls: bool,
}

/// One boolean per dependency. Never writes.
async fn readyz(State(health): State<Health>) -> (StatusCode, Json<Readiness>) {
    let probe = health.store.hosts_domain("readyz.invalid");
    let database = matches!(tokio::time::timeout(PROBE_TIMEOUT, probe).await, Ok(Ok(_)));
    let blobs = tokio::fs::metadata(&health.blob_dir)
        .await
        .is_ok_and(|m| m.is_dir());
    let isolation = match tokio::time::timeout(PROBE_TIMEOUT, health.store.verify_isolation()).await
    {
        Ok(Ok(())) => true,
        Ok(Err(e)) => {
            // Role and table names, nothing secret.
            tracing::error!(code = e.code(), "tenant isolation check failed: {e}");
            false
        }
        Err(_) => false,
    };
    let status = if database && blobs && isolation {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let body = Readiness {
        database,
        blobs,
        isolation,
        starttls: health.starttls,
    };
    (status, Json(body))
}

fn router(health: Health) -> Router {
    Router::new()
        // Touches nothing.
        .route("/livez", get(|| async { "ok\n" }))
        .route("/readyz", get(readyz))
        .with_state(health)
}

/// Completes when shutdown is asked.
async fn stopped(mut stop: watch::Receiver<bool>) {
    // An error means the sender is gone, which also ends the server.
    let _ = stop.wait_for(|stop| *stop).await;
}

/// Remove abandoned objects, now and then every `every`.
async fn sweeper(
    store: PgStore,
    blobs: DirBlobStore,
    every: Duration,
    stop: watch::Receiver<bool>,
) {
    let mut ticks = tokio::time::interval(every);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let work = async {
        loop {
            ticks.tick().await;
            loop {
                let blobs: &dyn BlobStore = &blobs;
                match sweep(&store, blobs, PENDING_GRACE).await {
                    Ok(removed) => {
                        if removed > 0 {
                            tracing::info!(removed, "abandoned blobs removed");
                        }
                        if removed < SWEEP_BATCH {
                            break;
                        }
                    }
                    Err(e) => {
                        tracing::error!(code = e.code(), "blob sweep failed");
                        break;
                    }
                }
            }
        }
    };
    // Safe to cut off anywhere: a claimed object is picked up by the next sweep.
    tokio::select! {
        () = work => {}
        () = stopped(stop) => {}
    }
}

/// Read the certificate files again on SIGHUP, and now and then in case they changed.
/// Without a certificate, SIGHUP is only noted.
async fn reloader(
    certificate: Option<Arc<TlsCertificate>>,
    mut hangups: Hangups,
    stop: watch::Receiver<bool>,
) {
    let mut ticks = tokio::time::interval(TLS_RELOAD_INTERVAL);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let work = async {
        loop {
            let asked = tokio::select! {
                _ = ticks.tick() => false,
                () = hangups.next() => true,
            };
            match certificate.as_ref().map(|c| c.reload()) {
                None if asked => tracing::info!("SIGHUP: there is no TLS certificate to reload"),
                Some(Ok(true)) => tracing::info!("TLS certificate reloaded"),
                Some(Ok(false)) if asked => tracing::info!("TLS certificate unchanged"),
                Some(Err(e)) => tracing::warn!(
                    error = %e,
                    "TLS certificate not reloaded; the one loaded before stays in use"
                ),
                None | Some(Ok(false)) => {}
            }
        }
    };
    tokio::select! {
        () = work => {}
        () = stopped(stop) => {}
    }
}

/// SIGHUP, where there is one.
struct Hangups(#[cfg(unix)] tokio::signal::unix::Signal);

impl Hangups {
    /// The handler is installed when this returns.
    fn new() -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            Ok(Hangups(signal(SignalKind::hangup())?))
        }
        #[cfg(not(unix))]
        Ok(Hangups())
    }

    async fn next(&mut self) {
        #[cfg(unix)]
        if self.0.recv().await.is_some() {
            return;
        }
        std::future::pending().await
    }
}

/// Completes on Ctrl-C or SIGTERM. The handlers are installed when this returns.
fn signals() -> std::io::Result<impl Future<Output = ()>> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        let mut interrupt = signal(SignalKind::interrupt())?;
        Ok(async move {
            tokio::select! {
                _ = term.recv() => {}
                _ = interrupt.recv() => {}
            }
        })
    }
    #[cfg(not(unix))]
    Ok(async {
        let _ = tokio::signal::ctrl_c().await;
    })
}

async fn bind(what: &'static str, address: std::net::SocketAddr) -> Result<TcpListener, Error> {
    TcpListener::bind(address)
        .await
        .map_err(|source| Error::Server { what, source })
}

/// Run until asked to stop.
pub async fn run(env: &Env) -> Result<(), Error> {
    let config = ServeConfig::read(env)?;
    let no_signals = |source| Error::Server {
        what: "cannot handle signals",
        source,
    };
    let signals = signals().map_err(no_signals)?;
    let hangups = Hangups::new().map_err(no_signals)?;

    let store = PgStore::connect(&config.database_url, CONNECTIONS).await?;
    // Refuse to receive a byte as a role that could read or write across tenants.
    store.verify_isolation().await?;
    let blobs = DirBlobStore::open(&config.blob_dir)?;
    if config.hub.is_none() {
        tracing::warn!(
            "no Kith hub is configured: a revocation takes effect only once the newer key \
             log is imported (identity update)"
        );
    }
    let directory = identity::with_hub(
        Directory::new(Arc::new(store.clone()), config.binding_key),
        config.hub,
    )?;
    let auth: Arc<dyn Authenticator> = match config.auth {
        SenderAuth::Dns => Arc::new(DnsAuthentication::system().map_err(|_| Error::Resolver)?),
        SenderAuth::None => {
            tracing::warn!("OPENWORKPLACE_SMTP_AUTH=none: senders are not authenticated");
            Arc::new(NoAuthentication)
        }
    };
    let service = MailService::new(
        Arc::new(store.clone()),
        Arc::new(blobs.clone()),
        Arc::new(directory),
        auth,
        MailConfig::new(config.hostname.clone()),
    );
    let mut smtp_config = SmtpConfig::new(config.hostname.clone());
    smtp_config.tls = config.tls.clone();
    let smtp = SmtpServer::new(Arc::new(service), smtp_config);

    let smtp_listener = bind("cannot listen for SMTP", config.smtp_listen).await?;
    let http_listener = bind("cannot listen for HTTP", config.http_listen).await?;
    let smtp_address = smtp_listener.local_addr()?;
    let http_address = http_listener.local_addr()?;
    if config.tls.is_some() {
        tracing::info!("SMTP offers STARTTLS; senders that do not ask for it send in plaintext");
    } else {
        tracing::warn!(
            "no TLS certificate: SMTP does not offer STARTTLS, mail arrives in plaintext"
        );
        if !is_loopback(smtp_address) {
            tracing::warn!("SMTP accepts plaintext connections from the network");
        }
    }
    tracing::info!(smtp = %smtp_address, http = %http_address, "listening");

    let (ask, stop) = watch::channel(false);
    let sweeping = tokio::spawn(sweeper(
        store.clone(),
        blobs,
        config.sweep_interval,
        stop.clone(),
    ));
    let reloading = tokio::spawn(reloader(config.tls.clone(), hangups, stop.clone()));
    let health = router(Health {
        starttls: config.tls.is_some(),
        store: store.clone(),
        blob_dir: config.blob_dir.clone(),
    });
    let http = axum::serve(http_listener, health)
        .with_graceful_shutdown(stopped(stop.clone()))
        .into_future();
    let mail = smtp.serve(smtp_listener, stopped(stop.clone()));
    let signalled = async {
        tokio::select! {
            () = signals => tracing::info!("shutting down"),
            () = stopped(stop.clone()) => {}
        }
        ask.send_replace(true);
    };
    // A listener that fails takes the others down with it.
    let (mail, http, ()) = tokio::join!(
        async {
            let result = mail.await;
            ask.send_replace(true);
            result
        },
        async {
            // A health probe holding its connection open must not delay the exit.
            let result = tokio::select! {
                result = http => result,
                () = async {
                    stopped(stop.clone()).await;
                    tokio::time::sleep(PROBE_TIMEOUT * 2).await;
                } => Ok(()),
            };
            ask.send_replace(true);
            result
        },
        signalled,
    );
    if sweeping.await.is_err() {
        tracing::error!("the blob sweeper failed");
    }
    if reloading.await.is_err() {
        tracing::error!("the certificate reloader failed");
    }
    store.close().await;
    mail.map_err(|source| Error::Server {
        what: "the SMTP listener failed",
        source,
    })?;
    http.map_err(|source| Error::Server {
        what: "the HTTP listener failed",
        source,
    })?;
    tracing::info!("stopped");
    Ok(())
}
