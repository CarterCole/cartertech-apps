//! The queue's workers (`mail.md` sections 5.1 and 5.2): claim due recipients, deliver,
//! record what happened, file bounces.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use openworkplace_mail::Filing;
use openworkplace_mail::grants::Verdict as Permission;
use openworkplace_mail::smtp::Envelope;
use openworkplace_store::{
    Batch, CrossTenant, DelayNotices, DeliveryRecord, DeliveryState, Next, Outbox, Outcome, Report,
    Store, StoredReply, TlsState,
};
use openworkplace_types::meta::Role;
use openworkplace_types::{AccountScope, EmailAddress, ObjectId, TenantId};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use zeroize::Zeroizing;

use crate::dkim::Signers;
use crate::smtp::{self, Reply, Security, Target, Verdict};
use crate::submit::{context, reply_id, unix_time};
use crate::{DirectConfig, Mode, Outbound, RelayConfig, RelayTls, dsn, mx};

/// How long a worker holds what it claimed, and how long one batch may take of it.
const LEASE: Duration = Duration::from_secs(20 * 60);
const ATTEMPT: Duration = Duration::from_secs(18 * 60);
/// Before a bounce that could not be filed is tried again.
const REPORT_LEASE: Duration = Duration::from_secs(5 * 60);
/// Batches in flight at once.
const WORKERS: usize = 8;
/// Between looks at the queue when nothing wakes the worker.
const POLL: Duration = Duration::from_secs(5);
/// Tenants served per look.
const TENANTS: u32 = 64;
const NOTICES: DelayNotices = DelayNotices {
    first: Duration::from_secs(4 * 60 * 60),
    second: Duration::from_secs(24 * 60 * 60),
};
/// Where Ed25519 signatures are left out (`mail.md` D8).
const RSA_ONLY: [&str; 1] = ["yahoodns.net"];

/// Minutes after each failed attempt, when the server answered; the last repeats.
const ANSWERED: [u64; 8] = [2, 5, 10, 15, 30, 60, 120, 240];
/// And when it could not be reached.
const UNREACHED: [u64; 6] = [5, 15, 30, 60, 120, 240];

/// The wait before the next attempt, `attempts` having failed before this one. `random`
/// spreads it by a fifth either way.
fn retry_after(attempts: u32, answered: bool, random: u8) -> Duration {
    let schedule: &[u64] = if answered { &ANSWERED } else { &UNREACHED };
    let minutes = schedule
        .get(attempts as usize)
        .or_else(|| schedule.last())
        .copied()
        .unwrap_or(240);
    let permille = 800 + u64::from(random) * 400 / 255;
    Duration::from_millis(minutes * 60 * permille)
}

fn random_byte() -> u8 {
    let mut b = [128];
    let _ = getrandom::getrandom(&mut b);
    let [b] = b;
    b
}

/// What an attempt found for one recipient, before it is written down.
struct Found {
    next: Next,
    reply: Reply,
    mx: Option<String>,
    tls: Option<TlsState>,
    signed: Vec<String>,
}

impl Found {
    fn done(state: DeliveryState, reply: Reply) -> Self {
        Found {
            next: Next::Done(state),
            reply,
            mx: None,
            tls: None,
            signed: Vec::new(),
        }
    }

    fn retry(delivery: &DeliveryRecord, answered: bool, reply: Reply) -> Self {
        Found {
            next: Next::Retry(retry_after(delivery.attempts, answered, random_byte())),
            ..Found::done(DeliveryState::Failed, reply)
        }
    }
}

fn here(reply: openworkplace_mail::Reply) -> Reply {
    Reply::new(reply.code, reply.status, reply.text.to_string())
}

impl Outbound {
    /// Deliver and report until `stop`.
    pub async fn run(self: Arc<Self>, stop: impl Future<Output = ()>) {
        let permits = Arc::new(Semaphore::new(WORKERS));
        let mut tasks = JoinSet::new();
        tokio::pin!(stop);
        loop {
            let claimed = tokio::select! {
                () = &mut stop => break,
                claimed = self.clone().dispatch(&permits, &mut tasks) => claimed,
            };
            while tasks.try_join_next().is_some() {}
            if claimed == 0 {
                tokio::select! {
                    () = &mut stop => break,
                    () = self.wake.notified() => {}
                    () = tokio::time::sleep(POLL) => {}
                }
            }
        }
        // What cannot finish now is taken again when its lease runs out.
        let finish = async { while tasks.join_next().await.is_some() {} };
        let _ = tokio::time::timeout(Duration::from_secs(5), finish).await;
        tasks.abort_all();
    }

    /// One look at the queue: for each tenant with work, one batch and one report.
    async fn dispatch(self: Arc<Self>, permits: &Arc<Semaphore>, tasks: &mut JoinSet<()>) -> usize {
        let tenants = match self.store.outbound_work(TENANTS).await {
            Ok(tenants) => tenants,
            Err(e) => {
                tracing::error!(code = e.code(), "the queue cannot be read");
                return 0;
            }
        };
        let mut claimed = 0;
        for tenant in tenants {
            // Held before claiming, so that nothing waits with a lease running.
            let Ok(permit) = permits.clone().acquire_owned().await else {
                break;
            };
            match self.claim(tenant).await {
                Ok(Some(batch)) => {
                    claimed += 1;
                    let worker = self.clone();
                    tasks.spawn(async move {
                        worker.deliver(tenant, batch).await;
                        drop(permit);
                    });
                }
                Ok(None) => drop(permit),
                Err(e) => tracing::error!(code = e.code(), "claiming deliveries failed"),
            }
            claimed += usize::from(self.report(tenant).await);
        }
        claimed
    }

    /// Do everything that is due now, one batch at a time, and say how many batches and
    /// reports that was. What a test or a one-shot command calls instead of [`run`].
    ///
    /// [`run`]: Outbound::run
    pub async fn run_due(&self) -> openworkplace_store::Result<usize> {
        let mut total = 0;
        loop {
            let mut done = 0;
            for tenant in self.store.outbound_work(1000).await? {
                if let Some(batch) = self.claim(tenant).await? {
                    self.deliver(tenant, batch).await;
                    done += 1;
                }
                done += usize::from(self.report(tenant).await);
            }
            if done == 0 {
                return Ok(total);
            }
            total += done;
        }
    }

    async fn claim(&self, tenant: TenantId) -> openworkplace_store::Result<Option<Batch>> {
        let frozen = self.store.tidy_outbound(tenant).await?;
        if frozen > 0 {
            tracing::error!(
                deliveries = frozen,
                "deliveries lost their worker three times and are set aside until they expire"
            );
        }
        // A relay takes every domain in one transaction.
        let all = matches!(self.config.mode, Mode::Relay(_));
        self.store.claim_deliveries(tenant, LEASE, all).await
    }

    /// Deliver a claimed batch and write down the outcome.
    async fn deliver(&self, tenant: TenantId, batch: Batch) {
        let scope = AccountScope {
            tenant,
            account: batch.account,
        };
        let results = tokio::time::timeout(ATTEMPT, self.attempt(scope, &batch)).await;
        let results = results.unwrap_or_else(|_| {
            batch
                .deliveries
                .iter()
                .map(|d| {
                    let reply = Reply::new(421, "4.4.2", "The attempt took too long");
                    (d.address.clone(), Found::retry(d, false, reply))
                })
                .collect()
        });
        let mut outcomes = Vec::with_capacity(results.len());
        for (address, r) in results {
            let id = reply_id(batch.submission, &address);
            let text = self
                .key
                .seal(&context("reply", &scope, &id), r.reply.text.as_bytes())
                .ok();
            tracing::info!(
                submission = %batch.submission,
                code = r.reply.code,
                status = r.reply.status,
                retry = matches!(r.next, Next::Retry(_)),
                "delivery attempt"
            );
            outcomes.push(Outcome {
                address,
                next: r.next,
                reply: StoredReply {
                    code: r.reply.code,
                    status: r.reply.status,
                    text,
                },
                mx: r.mx,
                tls: r.tls,
                signed: r.signed,
            });
        }
        if let Err(e) = self
            .store
            .record_outcomes(tenant, &batch, &outcomes, NOTICES)
            .await
        {
            // The lease runs out and the batch is tried again.
            tracing::error!(code = e.code(), "recording outcomes failed");
        }
    }

    /// Whether whoever submitted a batch may still send it: the grant stands, in a log
    /// confirmed within the bound, and their device is still theirs. A person's own
    /// submission needs no grant.
    async fn still_allowed(&self, scope: AccountScope, batch: &Batch) -> Permission {
        let shared = match self.store.account(scope).await {
            Ok(account) => account.shared,
            Err(_) => return Permission::Unavailable,
        };
        let Some(actor) = &batch.actor else {
            // A shared mailbox sends only for a member.
            return if shared {
                Permission::Denied
            } else {
                Permission::Allowed
            };
        };
        let Some(grants) = &self.grants else {
            return Permission::Unavailable;
        };
        let asking = match grants.asking(actor.scope, &actor.did, &actor.device).await {
            Ok(Some(asking)) => asking,
            Ok(None) => return Permission::Denied,
            Err(_) => return Permission::Unavailable,
        };
        let Ok(author) = batch.mail_from.parse::<EmailAddress>() else {
            return Permission::Denied;
        };
        // The sending address, without any tag the author added.
        let address = match self.mail.may_send_as(scope, &author).await {
            Ok(Some(route)) => match self.store.mailboxes(scope).await {
                Ok(all) => all
                    .into_iter()
                    .find(|m| m.id == route.address_mailbox)
                    .and_then(|m| m.delivery_address)
                    .and_then(|a| a.parse::<EmailAddress>().ok()),
                Err(_) => return Permission::Unavailable,
            },
            Ok(None) => None,
            Err(_) => return Permission::Unavailable,
        };
        match address {
            Some(address) => {
                grants
                    .may_send(scope, shared, &address, &asking, actor.on_behalf)
                    .await
            }
            None => Permission::Denied,
        }
    }

    /// Try every recipient of a batch.
    async fn attempt(&self, scope: AccountScope, batch: &Batch) -> Vec<(String, Found)> {
        let id = batch.submission.0.to_be_bytes();
        let deferred = |why: &str| {
            batch
                .deliveries
                .iter()
                .map(|d| {
                    let reply = Reply::new(451, "4.3.0", why);
                    (d.address.clone(), Found::retry(d, false, reply))
                })
                .collect()
        };
        match self.still_allowed(scope, batch).await {
            Permission::Allowed => {}
            Permission::Denied => {
                return batch
                    .deliveries
                    .iter()
                    .map(|d| {
                        let reply = Reply::new(
                            550,
                            "5.7.1",
                            "The permission to send as this address was withdrawn",
                        );
                        (d.address.clone(), Found::done(DeliveryState::Failed, reply))
                    })
                    .collect();
            }
            Permission::Unavailable => {
                return deferred("The permission to send cannot be confirmed yet");
            }
        }
        let Ok(message) = self
            .key
            .open(&context("content", &scope, &id), &batch.content)
        else {
            tracing::error!(
                submission = %batch.submission,
                "queued content does not open: is this the outbound key it was queued with?"
            );
            return deferred("The server cannot read the queued message");
        };
        let mut results = Vec::new();
        let mut external = Vec::new();
        for d in &batch.deliveries {
            match self.local(batch, d, &message).await {
                Some(result) => results.push((d.address.clone(), result)),
                None => external.push(d),
            }
        }
        if external.is_empty() {
            return results;
        }
        let domain = batch
            .mail_from
            .rsplit_once('@')
            .map(|(_, d)| d.to_ascii_lowercase())
            .unwrap_or_default();
        let signers = match Signers::load(&self.store, &self.key, &domain).await {
            Ok(signers) => signers,
            Err(e) => {
                tracing::error!(code = e.code(), "DKIM keys cannot be used");
                results.extend(external.iter().map(|d| {
                    let reply = Reply::new(451, "4.3.0", "The message cannot be signed yet");
                    (d.address.clone(), Found::retry(d, false, reply))
                }));
                return results;
            }
        };
        let found = match &self.config.mode {
            Mode::Sandbox => self.capture(&external, &signers, &message),
            Mode::Relay(relay) => {
                self.relay(relay, batch, &external, &signers, &message)
                    .await
            }
            Mode::Direct(direct) => {
                self.direct(direct, batch, &external, &signers, &message)
                    .await
            }
        };
        results.extend(external.iter().map(|d| d.address.clone()).zip(found));
        results
    }

    /// Deliver to a mailbox here through the ingest path; `None` if the domain is not
    /// hosted here.
    async fn local(&self, batch: &Batch, d: &DeliveryRecord, message: &[u8]) -> Option<Found> {
        let later = || {
            let reply = Reply::new(451, "4.3.0", "Temporary server error");
            Some(Found::retry(d, true, reply))
        };
        let Ok(address) = d.address.parse::<EmailAddress>() else {
            let reply = Reply::new(550, "5.1.3", "The address is not usable");
            return Some(Found::done(DeliveryState::Failed, reply));
        };
        match self.mail.route(&address).await {
            Err(_) => return later(),
            Ok(Some(_)) => {}
            Ok(None) => match self.store.hosts_domain(address.domain()).await {
                Err(_) => return later(),
                Ok(false) => return None,
                Ok(true) => {
                    let reply = Reply::new(550, "5.1.1", "No such user here");
                    return Some(Found::done(DeliveryState::Failed, reply));
                }
            },
        }
        let envelope = Envelope {
            client_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            helo: self.config.hostname.clone(),
            mail_from: Some(batch.mail_from.clone()),
            recipients: vec![address],
            tls: None,
        };
        let copy = Zeroizing::new(message.to_vec());
        Some(match self.mail.receive(&envelope, copy).await {
            Ok(_) => Found::done(
                DeliveryState::Delivered,
                Reply::new(250, "2.0.0", "Delivered to a mailbox here"),
            ),
            Err(refused) if refused.code >= 500 => {
                Found::done(DeliveryState::Failed, here(refused))
            }
            Err(refused) => Found::retry(d, true, here(refused)),
        })
    }

    /// Sandbox mode: signed as it would be, and kept here.
    fn capture(
        &self,
        external: &[&DeliveryRecord],
        signers: &Signers,
        message: &[u8],
    ) -> Vec<Found> {
        let signed = signers
            .sign(message, false)
            .map(|(_, selectors)| selectors)
            .unwrap_or_default();
        external
            .iter()
            .map(|_| Found {
                signed: signed.clone(),
                ..Found::done(
                    DeliveryState::Captured,
                    Reply::new(
                        250,
                        "2.0.0",
                        "Captured by sandbox mode: nothing left this server",
                    ),
                )
            })
            .collect()
    }

    async fn relay(
        &self,
        relay: &RelayConfig,
        batch: &Batch,
        external: &[&DeliveryRecord],
        signers: &Signers,
        message: &[u8],
    ) -> Vec<Found> {
        let everyone = |answered: bool, reply: Reply, tls: Option<TlsState>| {
            external
                .iter()
                .map(|d| Found {
                    mx: Some(relay.host.clone()),
                    tls,
                    ..Found::retry(d, answered, reply.clone())
                })
                .collect::<Vec<_>>()
        };
        let Ok((signed, selectors)) = signers.sign(message, false) else {
            return everyone(false, Reply::new(451, "4.3.0", "Signing failed"), None);
        };
        let addresses: Vec<SocketAddr> =
            match tokio::net::lookup_host((relay.host.as_str(), relay.port)).await {
                Ok(found) => found.take(4).collect(),
                Err(_) => Vec::new(),
            };
        let security = match relay.tls {
            RelayTls::StartTls => Security::Verified,
            RelayTls::Implicit => Security::Implicit,
        };
        let recipients: Vec<&str> = external.iter().map(|d| d.rcpt.as_str()).collect();
        let mut last = everyone(
            false,
            Reply::new(421, "4.4.3", "The relay's name does not resolve"),
            None,
        );
        for address in addresses {
            let target = Target {
                address,
                host: &relay.host,
                security,
                auth: relay.auth.as_ref(),
                roots: &relay.roots,
            };
            match smtp::send(
                &target,
                &self.config.hostname,
                &batch.mail_from,
                &recipients,
                &signed,
                self.config.timeouts,
            )
            .await
            {
                Ok(done) => {
                    return answered(external, done, &relay.host, &selectors);
                }
                Err(f) => last = everyone(f.answered, f.reply, Some(f.tls)),
            }
        }
        last
    }

    async fn direct(
        &self,
        direct: &DirectConfig,
        batch: &Batch,
        external: &[&DeliveryRecord],
        signers: &Signers,
        message: &[u8],
    ) -> Vec<Found> {
        // A direct batch has one domain.
        let Some(domain) = external.first().map(|d| d.domain.as_str()) else {
            return Vec::new();
        };
        let everyone = |make: &dyn Fn(&DeliveryRecord) -> Found| {
            external.iter().map(|d| make(d)).collect::<Vec<_>>()
        };
        let no_route = |e: mx::NoRoute| {
            everyone(&|d| {
                let reply = Reply::new(e.code, e.status, e.why);
                if e.permanent {
                    Found::done(DeliveryState::Failed, reply)
                } else {
                    Found::retry(d, false, reply)
                }
            })
        };
        let resolver = direct.resolver.as_ref();
        let hosts = match mx::hosts(resolver, domain, &self.config.hostname).await {
            Ok(hosts) => hosts,
            Err(e) => return no_route(e),
        };
        let recipients: Vec<&str> = external.iter().map(|d| d.rcpt.as_str()).collect();
        // What to say if nothing is reached; a temporary reason outweighs a permanent one.
        let mut unreachable: Option<mx::NoRoute> = None;
        let mut failure: Option<(smtp::Failed, String)> = None;
        for host in &hosts {
            let addresses = match mx::addresses(resolver, host, &direct.allow).await {
                Ok(addresses) => addresses,
                Err(e) => {
                    if unreachable.is_none_or(|u| u.permanent) {
                        unreachable = Some(e);
                    }
                    continue;
                }
            };
            let rsa_only = RSA_ONLY
                .iter()
                .any(|s| host.strip_suffix(s).is_some_and(|h| h.ends_with('.')));
            let Ok((signed, selectors)) = signers.sign(message, rsa_only) else {
                return everyone(&|d| {
                    let reply = Reply::new(451, "4.3.0", "Signing failed");
                    Found::retry(d, false, reply)
                });
            };
            for ip in addresses {
                let first = if direct.require_tls {
                    Security::Encrypted
                } else {
                    Security::Opportunistic
                };
                let mut security = first;
                loop {
                    let target = Target {
                        address: SocketAddr::new(ip, direct.port),
                        host,
                        security,
                        auth: None,
                        roots: &direct.roots,
                    };
                    let attempt = smtp::send(
                        &target,
                        &self.config.hostname,
                        &batch.mail_from,
                        &recipients,
                        &signed,
                        self.config.timeouts,
                    )
                    .await;
                    match attempt {
                        Ok(done) => return answered(external, done, host, &selectors),
                        // One retry in cleartext (`mail.md` section 5.4 step 3).
                        Err(f) if f.handshake && security == Security::Opportunistic => {
                            security = Security::Cleartext;
                        }
                        Err(f) => {
                            failure = Some((f, host.clone()));
                            break;
                        }
                    }
                }
            }
        }
        match (failure, unreachable) {
            (Some((f, host)), _) => everyone(&|d| Found {
                mx: Some(host.clone()),
                tls: Some(f.tls),
                ..Found::retry(d, f.answered, f.reply.clone())
            }),
            (None, Some(e)) => no_route(e),
            (None, None) => no_route(mx::NoRoute {
                permanent: false,
                code: 451,
                status: "4.4.4",
                why: "No mail host to try",
            }),
        }
    }

    /// File one bounce owed to a sender of this tenant; whether there was one.
    async fn report(&self, tenant: TenantId) -> bool {
        let report = match self.store.claim_report(tenant, REPORT_LEASE).await {
            Ok(Some(report)) => report,
            Ok(None) => return false,
            Err(e) => {
                tracing::error!(code = e.code(), "claiming a bounce failed");
                return false;
            }
        };
        match self.file_report(tenant, &report).await {
            Ok(()) => tracing::info!(submission = %report.submission, "bounce filed"),
            // Tried again when the lease runs out, for a day.
            Err(code) => tracing::warn!(
                submission = %report.submission,
                code,
                "a bounce could not be filed"
            ),
        }
        true
    }

    async fn file_report(&self, tenant: TenantId, report: &Report) -> Result<(), &'static str> {
        let scope = AccountScope {
            tenant,
            account: report.account,
        };
        let id = report.submission.0.to_be_bytes();
        let original = self
            .key
            .open(&context("headers", &scope, &id), &report.headers)
            .map_err(|_| "open")?;
        let sender: EmailAddress = report.mail_from.parse().map_err(|_| "address")?;
        let recipients: Vec<dsn::Recipient> = report
            .deliveries
            .iter()
            .map(|d| {
                let reply = d.reply.as_ref();
                dsn::Recipient {
                    address: d.rcpt.clone(),
                    status: reply.map_or_else(|| "4.0.0".to_owned(), |r| r.status.clone()),
                    code: reply.map_or(451, |r| r.code),
                    text: self.reply_text(scope, report.submission, d),
                    mx: d
                        .mx
                        .clone()
                        .filter(|_| reply.is_some_and(|r| r.text.is_some())),
                    last_attempt: (d.attempts > 0).then(unix_time),
                }
            })
            .collect();
        let random = ObjectId::random().map_err(|_| "random")?.to_string();
        let envelope_id = report.submission.to_string();
        let message = dsn::build(&dsn::Bounce {
            hostname: &self.config.hostname,
            to: &report.mail_from,
            domain: sender.domain(),
            envelope_id: &envelope_id,
            kind: report.kind,
            now: unix_time(),
            arrived: report.created_at.div_euclid(1000),
            expires: report.expires_at.div_euclid(1000),
            recipients: &recipients,
            original: &original,
            random: &random,
        });
        // Into the sender's own mailbox: Inbox and the address's.
        let mailbox = self
            .mail
            .may_send_as(scope, &sender)
            .await
            .map_err(|_| "store")?
            .map(|r| r.address_mailbox);
        let filing = Filing {
            role: Role::Inbox,
            address_mailbox: mailbox,
            delivered_to: sender.to_string(),
            keywords: Vec::new(),
            via: "dsn",
            mail_from: String::new(),
        };
        let bounce = self
            .mail
            .seal_own(scope, message, filing)
            .await
            .map_err(|_| "seal")?;
        self.store
            .commit_report(tenant, report, &bounce)
            .await
            .map_err(|e| e.code())?;
        Ok(())
    }
}

/// The results of a transaction that reached a verdict for every recipient.
fn answered(
    external: &[&DeliveryRecord],
    done: smtp::Done,
    host: &str,
    selectors: &[String],
) -> Vec<Found> {
    external
        .iter()
        .zip(done.results)
        .map(|(d, verdict)| {
            let result = match verdict {
                Verdict::Accepted(reply) => Found::done(DeliveryState::Relayed, reply),
                Verdict::Permanent(reply) => Found::done(DeliveryState::Failed, reply),
                Verdict::Temporary(reply) => Found::retry(d, true, reply),
            };
            Found {
                mx: Some(host.to_owned()),
                tls: Some(done.tls),
                signed: selectors.to_vec(),
                ..result
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_retry_schedule_is_the_report_s_within_a_fifth() {
        let minutes = |a, answered| retry_after(a, answered, 128).as_secs() / 60;
        let answered: Vec<u64> = (0..10).map(|a| minutes(a, true)).collect();
        assert_eq!(answered, [2, 5, 10, 15, 30, 60, 120, 240, 240, 240]);
        let unreached: Vec<u64> = (0..7).map(|a| minutes(a, false)).collect();
        assert_eq!(unreached, [5, 15, 30, 60, 120, 240, 240]);
        assert_eq!(retry_after(0, false, 0), Duration::from_secs(4 * 60));
        assert_eq!(retry_after(0, false, 255), Duration::from_secs(6 * 60));
    }
}
