//! `serve`: check that the database role cannot cross tenants, receive mail, serve the
//! web app and health checks, sweep abandoned blobs, and stop cleanly. `migrate`
//! prepares the database; this process never holds its owner's credentials.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use openworkplace_mail::grants::Grants;
use openworkplace_mail::mailauth::DnsAuthentication;
use openworkplace_mail::{
    Authenticator, Directory, MailConfig, MailService, NoAuthentication, SmtpConfig, SmtpServer,
    TlsCertificate,
};
use openworkplace_outbound::Outbound;
use openworkplace_store::{BlobStore, DirBlobStore, PENDING_GRACE, PgStore, sweep};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::config::{Env, SenderAuth, ServeConfig, is_loopback};
use crate::error::Error;
use crate::web::limits::Limiter;
use crate::web::{self, Health, PROBE_TIMEOUT};
use crate::{identity, outbound};

/// Database connections of the server.
const CONNECTIONS: u32 = 20;
/// The most objects one call to the sweeper's store takes.
const SWEEP_BATCH: u64 = 1000;
/// Between looks at the grant logs.
#[cfg(feature = "embedded-hub")]
const FOLLOW_INTERVAL: Duration = Duration::from_secs(5);
/// Between looks at the certificate files for a change.
const TLS_RELOAD_INTERVAL: Duration = Duration::from_secs(60);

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

/// Follow every tenant's grant log, and check every shared mailbox for a new key
/// being due.
#[cfg(feature = "embedded-hub")]
async fn follower(grants: Arc<Grants>, stop: watch::Receiver<bool>) {
    let mut ticks = tokio::time::interval(FOLLOW_INTERVAL);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let work = async {
        loop {
            ticks.tick().await;
            if let Err(e) = grants.tick().await {
                tracing::error!(code = e.code(), "the grant logs were not followed");
            }
        }
    };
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

async fn bind(what: &'static str, address: SocketAddr) -> Result<TcpListener, Error> {
    TcpListener::bind(address)
        .await
        .map_err(|source| Error::Server { what, source })
}

/// Serve the health checks' own listener, on loopback, until asked to stop.
async fn serve_http(
    listener: TcpListener,
    router: Router,
    stop: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let http = axum::serve(listener, router)
        .with_graceful_shutdown(stopped(stop.clone()))
        .into_future();
    // A client holding its connection open must not delay the exit.
    tokio::select! {
        result = http => result,
        () = async {
            stopped(stop).await;
            tokio::time::sleep(PROBE_TIMEOUT * 2).await;
        } => Ok(()),
    }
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
    let embedded = config.web.hub_data.is_some();
    if config.hub.is_none() && !embedded {
        tracing::warn!(
            "no Kith hub is configured: a revocation takes effect only once the newer key \
             log is imported (identity update)"
        );
    }
    let directory = Directory::new(Arc::new(store.clone()), config.binding_key)
        .with_marks(identity::marks(&config.key_state_dir)?);
    #[cfg(feature = "embedded-hub")]
    let hub = match &config.web.hub_data {
        Some(data) => Some(
            web::app::EmbeddedHub::open(&config.web.public, data, config.web.behind_proxy).await?,
        ),
        None => None,
    };
    #[cfg(feature = "embedded-hub")]
    let directory = match &hub {
        Some(hub) => directory.with_hub(hub.log_source(), config.key_log_max_age),
        None => directory,
    };
    let directory = Arc::new(identity::with_hub(directory, config.hub)?);
    let auth: Arc<dyn Authenticator> = match config.auth {
        SenderAuth::Dns => Arc::new(DnsAuthentication::system().map_err(|_| Error::Resolver)?),
        SenderAuth::None => {
            tracing::warn!("OPENWORKPLACE_SMTP_AUTH=none: senders are not authenticated");
            Arc::new(NoAuthentication)
        }
    };
    // Shared mailboxes need the grant logs, which the embedded hub sequences.
    #[cfg(feature = "embedded-hub")]
    let grants = match &hub {
        Some(hub) => Some(Arc::new(
            Grants::new(hub.clone(), Arc::new(store.clone()), directory.clone())
                .map_err(|e| Error::Hub(e.to_string()))?,
        )),
        None => None,
    };
    #[cfg(not(feature = "embedded-hub"))]
    let grants: Option<Arc<Grants>> = None;
    let service = MailService::new(
        Arc::new(store.clone()),
        Arc::new(blobs.clone()),
        directory.clone(),
        auth,
        MailConfig::new(config.hostname.clone()),
    )
    .with_shared(grants.clone());
    let outbound = match config.outbound {
        Some(settings) => {
            if let Some(domain) = &config.web.trial {
                outbound::trial_keys(&store, &settings.key, domain).await?;
            }
            // What stays here is filed by the same ingest path, from a signed-in sender.
            let local = MailService::new(
                Arc::new(store.clone()),
                Arc::new(blobs.clone()),
                directory.clone(),
                Arc::new(NoAuthentication),
                MailConfig::new(config.hostname.clone()),
            )
            .with_shared(grants.clone());
            tracing::info!(mode = settings.config.mode.as_str(), "outbound mail");
            let outbound = Outbound::new(
                store.clone(),
                Arc::new(local),
                settings.key,
                settings.config,
            );
            Some(Arc::new(outbound.with_shared(grants.clone())))
        }
        None => {
            tracing::warn!(
                "no OPENWORKPLACE_OUTBOUND_KEY_FILE: this server sends no mail and offers no \
                 submission"
            );
            None
        }
    };
    let mut smtp_config = SmtpConfig::new(config.hostname.clone());
    smtp_config.tls = config.tls.clone();
    let smtp = SmtpServer::new(Arc::new(service), smtp_config);

    let limiter = Limiter::new(config.web.limits.clone());
    let health = Health::new(store.clone(), config.blob_dir.clone(), config.tls.is_some());
    #[cfg(feature = "embedded-hub")]
    let (app, hub_sweeping) = match hub.zip(grants.clone()) {
        Some((hub, grants)) => {
            let org_dir = config
                .web
                .hub_data
                .as_ref()
                .map(|data| data.join("org-keys"))
                .unwrap_or_default();
            let sweeping = hub.clone();
            let app = web::app::App::new(
                &config.web,
                hub,
                store.clone(),
                blobs.clone(),
                directory.clone(),
                web::app::SharedParts { grants, org_dir },
                &config.hostname,
                outbound.clone(),
                limiter.clone(),
            )?;
            (Some(app), Some(sweeping))
        }
        None => (None, None),
    };
    #[cfg(feature = "embedded-hub")]
    let web_router = web::router(&config.web, health.clone(), limiter.clone(), app);
    #[cfg(not(feature = "embedded-hub"))]
    let web_router = {
        drop(directory);
        web::router(&config.web, health.clone(), limiter.clone())
    };

    let smtp_listener = bind("cannot listen for SMTP", config.smtp_listen).await?;
    let web_listener = bind("cannot listen for the web app", config.web.listen).await?;
    let health_listener = match config.health_listen {
        Some(address) => Some(bind("cannot listen for health checks", address).await?),
        None => None,
    };
    let smtp_address = smtp_listener.local_addr()?;
    let web_address = web_listener.local_addr()?;
    if let Some(listener) = &health_listener {
        tracing::info!(health = %listener.local_addr()?, "health checks have their own listener");
    }
    if !config.web.public.is_https() && !is_loopback(web_address) {
        tracing::warn!("the web app answers the network in plain HTTP");
    }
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
    tracing::info!(smtp = %smtp_address, app = %web_address, "listening");

    let (ask, stop) = watch::channel(false);
    let sweeping = tokio::spawn(sweeper(
        store.clone(),
        blobs,
        config.sweep_interval,
        stop.clone(),
    ));
    let reloading = tokio::spawn(reloader(config.tls.clone(), hangups, stop.clone()));
    #[cfg(feature = "embedded-hub")]
    let following = grants.map(|grants| tokio::spawn(follower(grants, stop.clone())));
    let sending = outbound.map(|outbound| tokio::spawn(outbound.run(stopped(stop.clone()))));
    #[cfg(feature = "embedded-hub")]
    let hub_sweeping = hub_sweeping.map(|hub| tokio::spawn(hub.sweeper(stopped(stop.clone()))));
    let http = web::listen::serve(
        web_listener,
        web_router,
        limiter.limits.clone(),
        config.web.behind_proxy,
        stop.clone(),
    );
    let probes = async {
        match health_listener {
            Some(listener) => serve_http(listener, web::health_router(health), stop.clone()).await,
            None => {
                stopped(stop.clone()).await;
                Ok(())
            }
        }
    };
    let mail = smtp.serve(smtp_listener, stopped(stop.clone()));
    let signalled = async {
        tokio::select! {
            () = signals => tracing::info!("shutting down"),
            () = stopped(stop.clone()) => {}
        }
        ask.send_replace(true);
    };
    // A listener that fails takes the others down with it.
    let (mail, http, probes, ()) = tokio::join!(
        async {
            let result = mail.await;
            ask.send_replace(true);
            result
        },
        async {
            let result = http.await;
            ask.send_replace(true);
            result
        },
        async {
            let result = probes.await;
            ask.send_replace(true);
            result
        },
        signalled,
    );
    #[cfg(feature = "embedded-hub")]
    if let Some(sweeping) = hub_sweeping
        && sweeping.await.is_err()
    {
        tracing::error!("the hub sweeper failed");
    }
    #[cfg(feature = "embedded-hub")]
    if let Some(following) = following
        && following.await.is_err()
    {
        tracing::error!("the grant log follower failed");
    }
    if let Some(sending) = sending
        && sending.await.is_err()
    {
        tracing::error!("the outbound queue failed");
    }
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
    http.and(probes).map_err(|source| Error::Server {
        what: "the HTTP listener failed",
        source,
    })?;
    tracing::info!("stopped");
    Ok(())
}
