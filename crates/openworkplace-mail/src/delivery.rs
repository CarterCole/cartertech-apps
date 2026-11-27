//! From an accepted envelope and its message to stored, sealed mail
//! (`storage.md` section 10.5, `e2ee.md` section 6.1).

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use openworkplace_store::{BlobStore, NewMessage, Route, Store};
use openworkplace_types::mail::{Arrival, Client, Recipient};
use openworkplace_types::meta::{RawObject, Role, SealedPart};
use openworkplace_types::seal::{self, PartKind, Sealed};
use openworkplace_types::{
    AccountId, AccountScope, BlobId, EmailAddress, EmailId, MailboxId, ObjectId, TenantId,
};
use serde_bytes::ByteBuf;
use zeroize::Zeroizing;

use crate::auth::{AuthInput, AuthReport, Authenticator, Disposition, disposition};
use crate::build;
use crate::directory::{Directory, DirectoryError, Recipients};
use crate::grants::Grants;
use crate::headers::{self, Refused};
use crate::smtp::{Backend, Envelope, RecipientCheck, Reply};

/// The most author domains of one message: each is looked up.
const MAX_AUTHOR_DOMAINS: usize = 16;
/// zstd level for the document.
const ZSTD_LEVEL: i32 = 3;

/// How mail is delivered.
#[derive(Debug, Clone)]
pub struct MailConfig {
    /// This server's name, as in its greeting, `Received` and
    /// `Authentication-Results`.
    pub hostname: String,
    /// Deliver `user+tag@` to `user@` when the whole address is unknown.
    pub subaddressing: bool,
    /// How long authentication may take before its results count as temporary errors.
    pub auth_timeout: Duration,
}

impl MailConfig {
    /// The defaults for a server of this name.
    pub fn new(hostname: impl Into<String>) -> Self {
        MailConfig {
            hostname: hostname.into(),
            subaddressing: true,
            auth_timeout: Duration::from_secs(20),
        }
    }
}

/// What an accepted message became.
#[derive(Debug, Clone)]
pub struct Receipt {
    /// The id in the `250` reply and the `Received` field.
    pub queue_id: String,
    /// One email per recipient account.
    pub emails: Vec<(AccountId, EmailId)>,
}

/// The delivery engine.
pub struct MailService {
    store: Arc<dyn Store>,
    blobs: Arc<dyn BlobStore>,
    directory: Arc<Directory>,
    auth: Arc<dyn Authenticator>,
    config: MailConfig,
    /// The grant logs; without them mail to a shared mailbox waits.
    shared: Option<Arc<Grants>>,
}

/// A message the server itself files into one account's mailbox: the Sent copy of a
/// submission, or a bounce.
#[derive(Debug, Clone)]
pub struct Filing {
    /// The system mailbox it goes in.
    pub role: Role,
    /// The account's address it concerns, filed in that address's mailbox too if given.
    pub address_mailbox: Option<MailboxId>,
    /// What the record shows as delivered to.
    pub delivered_to: String,
    /// JMAP keywords.
    pub keywords: Vec<String>,
    /// How it got here, kept sealed.
    pub via: &'static str,
    /// The envelope sender, kept sealed; empty for the null reverse-path.
    pub mail_from: String,
}

/// A route, and whether it took dropping a `+tag` to find it.
#[derive(Debug, Clone)]
struct Resolved {
    /// The stored address that matched.
    address: EmailAddress,
    route: Route,
    plus: bool,
}

/// One recipient account of a transaction.
struct Target {
    account: AccountId,
    tenant: TenantId,
    /// Its envelope recipients, in order.
    recipients: Vec<(EmailAddress, Resolved)>,
}

impl Target {
    fn scope(&self) -> AccountScope {
        AccountScope {
            tenant: self.tenant,
            account: self.account,
        }
    }
}

fn unavailable() -> Reply {
    Reply::new(451, "4.3.0", "Temporary server error, try again later")
}

fn refusal(r: Refused) -> Reply {
    match r {
        Refused::TooLarge => Reply::new(554, "5.6.0", "Header section too large"),
        Refused::Malformed => Reply::new(554, "5.6.0", "Malformed header section"),
        Refused::NotOneFrom => Reply::new(
            554,
            "5.6.0",
            "Message violates RFC 5322: it needs exactly one From field with a mailbox",
        ),
        Refused::Repeated => Reply::new(
            554,
            "5.6.0",
            "Message violates RFC 5322: a field that may appear once is repeated",
        ),
        Refused::Loop => Reply::new(554, "5.4.6", "Routing loop detected"),
    }
}

/// Unix milliseconds.
fn now_millis() -> Option<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
}

/// Log a failure by its code only: error texts may quote data.
fn store_failed(e: openworkplace_store::Error) -> Reply {
    tracing::error!(code = e.code(), "storage failed during delivery");
    match e {
        openworkplace_store::Error::NoRecipientKey => no_key(),
        _ => unavailable(),
    }
}

fn no_key() -> Reply {
    Reply::new(451, "4.3.0", "Recipient cannot receive mail yet")
}

/// Log why an account's keys cannot be used, by its code only, and defer the mail.
fn keys_failed(account: AccountId, e: &DirectoryError) -> Reply {
    tracing::warn!(%account, code = e.code(), "mail deferred: no usable recipient keys");
    no_key()
}

/// A message sealed for one account, not yet stored.
struct Prepared {
    message: NewMessage,
    raw: Vec<u8>,
}

/// Everything about one account's copy.
struct Copy {
    account: AccountId,
    recipients: Recipients,
    mailbox_ids: Vec<MailboxId>,
    delivered_to: String,
    keywords: Vec<String>,
    received_at: i64,
    arrival: Arrival,
    report: AuthReport,
}

/// Parse the stored form of the message and seal its three parts. CPU-bound.
fn prepare(raw: Zeroizing<Vec<u8>>, copy: Copy) -> Result<Prepared, Reply> {
    let failed = |_| unavailable();
    let parsed = build::parse(&raw).ok_or(Reply::new(554, "5.6.0", "Message cannot be parsed"))?;
    let keys: Vec<[u8; 32]> = copy.recipients.keys.iter().map(|r| r.key).collect();
    let seal = |part, bytes: &[u8]| -> Result<Sealed, Reply> {
        seal::seal(copy.account, part, bytes, &keys).map_err(failed)
    };
    let sealed_raw = seal(PartKind::Raw, &raw)?;
    let blob = BlobId::of(&sealed_raw.bytes).map_err(failed)?;

    let document = build::document(&parsed, &raw, blob, copy.received_at, copy.arrival);
    let document = document.encode().map_err(failed)?;
    let compressed =
        Zeroizing::new(zstd::bulk::compress(&document, ZSTD_LEVEL).map_err(|_| unavailable())?);
    let summary = build::summary(&parsed, blob, &copy.report)
        .encode()
        .map_err(failed)?;

    let sealed_document = seal(PartKind::Document, &compressed)?;
    let sealed_summary = seal(PartKind::Summary, &summary)?;
    let part = |s: Sealed| {
        (
            SealedPart {
                object_id: s.object_id,
                sealed: ByteBuf::from(s.bytes),
            },
            s.wraps,
        )
    };
    let (document, document_wraps) = part(sealed_document);
    let (summary, summary_wraps) = part(sealed_summary);
    Ok(Prepared {
        message: NewMessage {
            ring: copy.recipients.ring,
            account: copy.account,
            received_at: copy.received_at,
            size: raw.len() as u64,
            delivered_to: copy.delivered_to,
            auth: copy.report.readable(),
            keywords: copy.keywords,
            mailbox_ids: copy.mailbox_ids,
            raw: RawObject {
                object_id: sealed_raw.object_id,
                blob_id: blob,
                sealed_size: sealed_raw.bytes.len() as u64,
            },
            summary,
            document,
            recipients: copy.recipients.keys.iter().map(|r| r.key_id).collect(),
            keys_revision: copy.recipients.revision,
            wraps: [sealed_raw.wraps, summary_wraps, document_wraps].concat(),
        },
        raw: sealed_raw.bytes,
    })
}

impl MailService {
    /// A delivery engine.
    pub fn new(
        store: Arc<dyn Store>,
        blobs: Arc<dyn BlobStore>,
        directory: Arc<Directory>,
        auth: Arc<dyn Authenticator>,
        config: MailConfig,
    ) -> Self {
        MailService {
            store,
            blobs,
            directory,
            auth,
            config,
            shared: None,
        }
    }

    /// Also deliver to shared mailboxes, whose keys `grants` verifies.
    #[must_use]
    pub fn with_shared(mut self, grants: Option<Arc<Grants>>) -> Self {
        self.shared = grants;
        self
    }

    /// The keys to seal an account's mail to now: a person's own, or the one inbound
    /// key of a shared mailbox's ring.
    async fn recipients_for(&self, scope: AccountScope) -> Result<Recipients, DirectoryError> {
        if !self.store.account(scope).await?.shared {
            return self.directory.recipients(scope).await;
        }
        match &self.shared {
            Some(grants) => grants.ring_recipient(scope).await,
            None => Err(DirectoryError::NoRecipient),
        }
    }

    /// The configuration.
    pub fn config(&self) -> &MailConfig {
        &self.config
    }

    /// Where mail for an address goes, trying `user@` for an unknown `user+tag@`.
    pub async fn route(
        &self,
        address: &EmailAddress,
    ) -> openworkplace_store::Result<Option<Route>> {
        Ok(self.resolve(address).await?.map(|r| r.route))
    }

    async fn resolve(
        &self,
        address: &EmailAddress,
    ) -> openworkplace_store::Result<Option<Resolved>> {
        if let Some(route) = self.store.resolve_address(address).await? {
            return Ok(Some(Resolved {
                address: address.clone(),
                route,
                plus: false,
            }));
        }
        let base = address.local().split_once('+').map(|(base, _)| base);
        let base = base.and_then(|b| EmailAddress::new(b, address.domain()).ok());
        let Some(base) = base.filter(|_| self.config.subaddressing) else {
            return Ok(None);
        };
        Ok(self
            .store
            .resolve_address(&base)
            .await?
            .map(|route| Resolved {
                address: base,
                route,
                plus: true,
            }))
    }

    /// Whether the address is the account's: one the server gave to it (or such an
    /// address with a `+tag`). Returns the address's route.
    ///
    /// An account sends as its own addresses. Anyone else, and every member of a shared
    /// mailbox, also needs a grant on the address's `Identity` node, which the
    /// submission checks.
    pub async fn may_send_as(
        &self,
        scope: AccountScope,
        address: &EmailAddress,
    ) -> openworkplace_store::Result<Option<Route>> {
        Ok(self
            .resolve(address)
            .await?
            .filter(|r| {
                r.route.scope() == scope && self.directory.is_authentic(&r.address, &r.route)
            })
            .map(|r| r.route))
    }

    /// Seal a message the server files itself, to the account's verified keys, and put
    /// its raw object in the blob store. Nothing refers to it until the returned record
    /// is committed, which the store refuses if the keys changed meanwhile.
    pub async fn seal_own(
        &self,
        scope: AccountScope,
        raw: Zeroizing<Vec<u8>>,
        filing: Filing,
    ) -> Result<NewMessage, Reply> {
        let boxes = self.store.mailboxes(scope).await.map_err(store_failed)?;
        let role = boxes
            .iter()
            .find(|m| m.role == Some(filing.role))
            .map(|m| m.id)
            .ok_or_else(unavailable)?;
        let mut mailbox_ids = vec![role];
        mailbox_ids.extend(filing.address_mailbox.filter(|m| *m != role));
        let recipients = self
            .recipients_for(scope)
            .await
            .map_err(|e| keys_failed(scope.account, &e))?;
        let received_at = now_millis().ok_or_else(unavailable)?;
        let arrival = Arrival {
            via: filing.via.into(),
            at: received_at,
            mail_from: Some(filing.mail_from),
            rcpt: Vec::new(),
            client: None,
            auth: None,
        };
        let copy = Copy {
            account: scope.account,
            recipients: recipients.clone(),
            mailbox_ids,
            delivered_to: filing.delivered_to,
            keywords: filing.keywords,
            received_at,
            arrival,
            report: AuthReport::default(),
        };
        let prepared = tokio::task::spawn_blocking(move || prepare(raw, copy))
            .await
            .map_err(|_| unavailable())??;
        let object = prepared.message.raw.object_id;
        self.store
            .reserve_objects(scope.tenant, &[(scope.account, object)])
            .await
            .map_err(store_failed)?;
        self.blobs
            .put(scope.tenant, object, prepared.raw)
            .await
            .map_err(store_failed)?;
        if !recipients.is_fresh() {
            return Err(no_key());
        }
        Ok(prepared.message)
    }

    async fn targets(&self, recipients: &[EmailAddress]) -> Result<Vec<Target>, Reply> {
        let mut targets: Vec<Target> = Vec::new();
        let mut tenant = None;
        for address in recipients {
            let resolved = self
                .resolve(address)
                .await
                .map_err(store_failed)?
                .ok_or(Reply::new(
                    550,
                    "5.1.1",
                    "Recipient address rejected: user unknown",
                ))?;
            let route = &resolved.route;
            // The database alone does not say whose mail this is.
            if !self.directory.is_authentic(&resolved.address, route) {
                tracing::warn!(
                    account = %route.account,
                    code = "untrusted_address",
                    "mail deferred: the address binding does not verify"
                );
                return Err(no_key());
            }
            if *tenant.get_or_insert(route.tenant) != route.tenant {
                return Err(Reply::new(452, "4.5.3", "Send other recipients separately"));
            }
            match targets.iter_mut().find(|t| t.account == route.account) {
                Some(t) => t.recipients.push((address.clone(), resolved)),
                None => targets.push(Target {
                    account: route.account,
                    tenant: route.tenant,
                    recipients: vec![(address.clone(), resolved)],
                }),
            }
        }
        if targets.is_empty() {
            return Err(Reply::new(554, "5.5.1", "No valid recipients"));
        }
        Ok(targets)
    }

    /// The mailboxes of one account's copy.
    async fn mailboxes(&self, target: &Target, junk: bool) -> Result<Vec<MailboxId>, Reply> {
        let boxes = self
            .store
            .mailboxes(target.scope())
            .await
            .map_err(store_failed)?;
        let role = |role| {
            boxes
                .iter()
                .find(|m| m.role == Some(role))
                .map(|m| m.id)
                .ok_or_else(unavailable)
        };
        if junk {
            return Ok(vec![role(Role::Junk)?]);
        }
        let mut ids = Vec::new();
        for (_, Resolved { route, .. }) in &target.recipients {
            if route.also_inbox {
                ids.push(role(Role::Inbox)?);
            }
            ids.push(route.address_mailbox);
        }
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }

    /// Check, authenticate, seal and store one message for every recipient. Returns only
    /// when all of it is durable; on an error nothing was filed for anyone.
    ///
    /// `message` is the content as received: CRLF line endings, dot-stuffing removed.
    pub async fn receive(
        &self,
        envelope: &Envelope,
        message: Zeroizing<Vec<u8>>,
    ) -> Result<Receipt, Reply> {
        let targets = self.targets(&envelope.recipients).await?;
        let hostname = self.config.hostname.as_str();

        let (fields, body) = headers::split(&message).map_err(refusal)?;
        headers::check(&fields, hostname, &envelope.recipients).map_err(refusal)?;
        let list = fields.iter().any(|f| f.is("List-Id") || f.is("List-Post"));
        let mut from_domains: Vec<String> = {
            let parsed = build::parse(&message).ok_or(Reply::new(
                554,
                "5.6.0",
                "Message cannot be parsed",
            ))?;
            let from: Vec<_> = parsed
                .from()
                .map(|l| l.mailboxes().filter_map(|m| m.address()).collect())
                .unwrap_or_default();
            if from.is_empty() {
                return Err(refusal(Refused::NotOneFrom));
            }
            from.iter()
                .filter_map(|a| a.rsplit_once('@'))
                .map(|(_, d)| d.to_ascii_lowercase())
                .collect()
        };
        let author = from_domains.first().cloned();
        from_domains.sort_unstable();
        from_domains.dedup();
        if from_domains.len() > MAX_AUTHOR_DOMAINS {
            return Err(Reply::new(554, "5.6.0", "Too many authors"));
        }

        let report = tokio::time::timeout(
            self.config.auth_timeout,
            self.auth.authenticate(AuthInput {
                ip: envelope.client_ip,
                helo: &envelope.helo,
                mail_from: envelope.mail_from.as_deref(),
                hostname,
                message: &message,
            }),
        )
        .await
        .unwrap_or_else(|_| AuthReport::unavailable());
        let mut hosted = false;
        for domain in &from_domains {
            hosted |= self
                .store
                .hosts_domain(domain)
                .await
                .map_err(store_failed)?;
        }
        let junk = match disposition(&report, hosted, list) {
            Disposition::Deliver => false,
            Disposition::Junk => true,
            Disposition::Reject => {
                return Err(Reply::new(550, "5.7.1", "Email rejected per DMARC policy"));
            }
            Disposition::Defer => {
                return Err(Reply::new(451, "4.7.1", "DMARC policy lookup failed"));
            }
        };

        // The message without the fields only this server may write.
        let mut cleaned = Zeroizing::new(Vec::with_capacity(message.len()));
        for field in fields.iter().filter(|f| !headers::untrusted(f, hostname)) {
            cleaned.extend_from_slice(field.raw);
        }
        cleaned.extend_from_slice(body);
        drop(fields);

        let queue_id = ObjectId::random().map_err(|_| unavailable())?.to_string();
        let received_at = now_millis().ok_or_else(unavailable)?;

        // One tenant for all of them: `targets` refuses a second.
        let tenant = targets.first().map(|t| t.tenant).ok_or_else(unavailable)?;
        let mut messages = Vec::with_capacity(targets.len());
        let mut used = Vec::with_capacity(targets.len());
        for target in &targets {
            // Verified now, whatever RCPT found.
            let recipients = self
                .recipients_for(target.scope())
                .await
                .map_err(|e| keys_failed(target.account, &e))?;
            used.push(recipients.clone());
            let delivered_to = target
                .recipients
                .first()
                .map(|(a, _)| a.to_string())
                .ok_or_else(unavailable)?;
            let trace = headers::Trace {
                hostname,
                queue_id: &queue_id,
                ip: envelope.client_ip,
                helo: &envelope.helo,
                tls: envelope.tls.as_ref(),
                mail_from: envelope.mail_from.as_deref(),
                delivered_to: &delivered_to,
                only_recipient: (envelope.recipients.len() == 1).then_some(delivered_to.as_str()),
                seconds: received_at / 1000,
                report: &report,
                from_domain: author.as_deref(),
            }
            .fields();
            // Sized once, so no copy of the message is left behind by a reallocation.
            let mut raw = Zeroizing::new(Vec::with_capacity(trace.len() + cleaned.len()));
            raw.extend_from_slice(trace.as_bytes());
            raw.extend_from_slice(&cleaned);

            let arrival = Arrival {
                via: "smtp".into(),
                at: received_at,
                mail_from: Some(envelope.mail_from.clone().unwrap_or_default()),
                rcpt: target
                    .recipients
                    .iter()
                    .map(|(address, resolved)| Recipient {
                        to: address.to_string(),
                        original: None,
                        detail: address
                            .local()
                            .split_once('+')
                            .filter(|_| resolved.plus)
                            .map(|(_, detail)| detail.to_owned()),
                        resolved_by: Some(if resolved.plus { "plus" } else { "exact" }.to_owned()),
                    })
                    .collect(),
                client: Some(Client {
                    ip: Some(ByteBuf::from(match envelope.client_ip {
                        std::net::IpAddr::V4(ip) => ip.octets().to_vec(),
                        std::net::IpAddr::V6(ip) => ip.octets().to_vec(),
                    })),
                    helo: Some(envelope.helo.clone()),
                    tls: envelope.tls.as_ref().map(|t| t.cipher.clone()),
                }),
                auth: Some(report.sealed()),
            };
            let copy = Copy {
                account: target.account,
                recipients,
                mailbox_ids: self.mailboxes(target, junk).await?,
                delivered_to,
                keywords: if junk { vec!["$junk".into()] } else { vec![] },
                received_at,
                arrival,
                report: report.clone(),
            };
            let prepared = tokio::task::spawn_blocking(move || prepare(raw, copy))
                .await
                .map_err(|_| unavailable())??;

            // Intent, then bytes; the references come last, for all accounts at once.
            let object = prepared.message.raw.object_id;
            self.store
                .reserve_objects(tenant, &[(target.account, object)])
                .await
                .map_err(store_failed)?;
            self.blobs
                .put(target.tenant, object, prepared.raw)
                .await
                .map_err(store_failed)?;
            messages.push(prepared.message);
        }
        if !used.iter().all(Recipients::is_fresh) {
            return Err(no_key());
        }
        let committed = self
            .store
            .commit_delivery(tenant, &messages)
            .await
            .map_err(store_failed)?;
        tracing::info!(
            queue_id,
            accounts = committed.len(),
            octets = message.len(),
            junk,
            "message stored"
        );
        Ok(Receipt {
            queue_id,
            emails: committed.iter().map(|c| (c.account, c.id)).collect(),
        })
    }
}

#[async_trait]
impl Backend for MailService {
    async fn check_recipient(&self, address: &EmailAddress) -> RecipientCheck {
        let checked = async {
            let Some(resolved) = self.resolve(address).await? else {
                return Ok(if self.store.hosts_domain(address.domain()).await? {
                    RecipientCheck::UnknownUser
                } else {
                    RecipientCheck::NotHosted
                });
            };
            let route = &resolved.route;
            if !self.directory.is_authentic(&resolved.address, route) {
                tracing::warn!(
                    account = %route.account,
                    code = "untrusted_address",
                    "recipient deferred: the address binding does not verify"
                );
                return Ok(RecipientCheck::Refused(no_key()));
            }
            Ok::<_, openworkplace_store::Error>(match self.recipients_for(route.scope()).await {
                Ok(_) => RecipientCheck::Accepted {
                    group: route.tenant.0,
                },
                Err(e) => RecipientCheck::Refused(keys_failed(route.account, &e)),
            })
        };
        checked
            .await
            .unwrap_or_else(|e| RecipientCheck::Refused(store_failed(e)))
    }

    async fn deliver(&self, envelope: &Envelope, message: Zeroizing<Vec<u8>>) -> Reply {
        match self.receive(envelope, message).await {
            Ok(receipt) => Reply::new(250, "2.0.0", format!("Ok: queued as {}", receipt.queue_id)),
            Err(reply) => reply,
        }
    }
}
