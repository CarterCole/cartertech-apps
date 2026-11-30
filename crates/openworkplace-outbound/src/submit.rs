//! Accepting mail from a signed-in account: upload, the checks that make the envelope the
//! server's own, the sealed Sent copy, the queue.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use openworkplace_mail::grants::{Asking, Grants, Verdict};
use openworkplace_mail::{Filing, MailService};
use openworkplace_store::{
    Actor, DeliveryRecord, NewRecipient, NewSubmission, Outbox, PgStore, Store, SubmissionRecord,
    Upload,
};
use openworkplace_types::meta::Role;
use openworkplace_types::{
    AccountScope, EmailAddress, EmailId, IdentityId, MailboxId, ObjectId, SubmissionId, ThreadId,
};
use tokio::sync::Notify;
use zeroize::Zeroizing;

use crate::dkim::Signers;
use crate::{MAX_RECIPIENTS, Mode, OutboundConfig, OutboundKey, message};

/// How long an upload is kept for a submission.
const UPLOAD_LIFETIME: std::time::Duration = std::time::Duration::from_secs(60 * 60);
/// Uploads held per account, as a multiple of the largest message.
const UPLOAD_QUOTA: u64 = 3;

/// Someone submitting from an account that is not their own: a delegate, or a member of
/// a shared mailbox.
#[derive(Debug, Clone)]
pub struct Delegate {
    /// Their own account.
    pub account: AccountScope,
    /// Their session, as verified.
    pub asking: Asking,
}

/// Outbound mail: submissions and the queue's workers.
pub struct Outbound {
    /// The grant logs; without them nobody sends from another account.
    pub(crate) grants: Option<Arc<Grants>>,
    pub(crate) store: PgStore,
    /// The ingest path, for local recipients, Sent copies and bounces.
    pub(crate) mail: Arc<MailService>,
    pub(crate) key: OutboundKey,
    pub(crate) config: OutboundConfig,
    /// Wakes the worker for a new submission.
    pub(crate) wake: Notify,
}

/// An address the account may send as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Its id.
    pub id: IdentityId,
    /// The address.
    pub email: String,
}

/// What to submit.
#[derive(Debug, Clone)]
pub struct SubmitRequest {
    /// The address sent as.
    pub identity: IdentityId,
    /// The uploaded message.
    pub upload: ObjectId,
    /// The envelope sender, if the client names it: it must be the author.
    pub mail_from: Option<String>,
    /// The envelope recipients; otherwise every address of `To`, `Cc` and `Bcc`.
    pub rcpt_to: Option<Vec<String>>,
    /// The sender's draft and its revision, removed with the submission if the account
    /// sends as itself and the draft is unchanged.
    pub draft: Option<(ObjectId, u32)>,
}

/// An accepted submission.
#[derive(Debug, Clone)]
pub struct Submitted {
    /// Its id.
    pub id: SubmissionId,
    /// The sealed copy in Sent.
    pub email: EmailId,
    /// That copy's thread.
    pub thread: ThreadId,
}

/// Why a submission or upload is refused.
#[derive(Debug, thiserror::Error)]
pub enum SubmitError {
    /// No such identity of the account.
    #[error("no such identity")]
    UnknownIdentity,
    /// No such upload: it was never made, expired, or was submitted.
    #[error("no such upload: it expired or was already submitted")]
    UploadNotFound,
    /// The message is not acceptable.
    #[error("{why}")]
    InvalidEmail {
        /// Why.
        why: &'static str,
        /// The field at fault.
        field: Option<&'static str>,
    },
    /// Nobody to send to.
    #[error("the message has no recipient")]
    NoRecipients,
    /// Addresses that cannot be sent to.
    #[error("some recipients are not usable addresses")]
    InvalidRecipients(Vec<String>),
    /// Too many.
    #[error("too many recipients")]
    TooManyRecipients(usize),
    /// The author is not an address of the identity.
    #[error("the account may not send as the From or Sender address with this identity")]
    ForbiddenFrom,
    /// The envelope sender is not the author.
    #[error("the envelope sender must be the From address")]
    ForbiddenMailFrom,
    /// Sending is not possible for now.
    #[error("{0}")]
    ForbiddenToSend(&'static str),
    /// Over the size limit.
    #[error("the message is too large")]
    TooLarge(usize),
    /// Over the sending limit.
    #[error("the sending limit is reached; try again later")]
    RateLimited,
    /// Failed here.
    #[error("the server could not do this: {0}")]
    Failed(&'static str),
}

impl From<openworkplace_store::Error> for SubmitError {
    fn from(e: openworkplace_store::Error) -> Self {
        match e {
            openworkplace_store::Error::UploadGone => SubmitError::UploadNotFound,
            openworkplace_store::Error::RateLimited => SubmitError::RateLimited,
            openworkplace_store::Error::NoRecipientKey
            | openworkplace_store::Error::RecipientsChanged => SubmitError::ForbiddenToSend(
                "the account's keys changed or none is valid; try again",
            ),
            e => {
                tracing::error!(code = e.code(), "storage failed in submission");
                SubmitError::Failed(e.code())
            }
        }
    }
}

/// One recipient's state, with the answer's text opened.
#[derive(Debug, Clone)]
pub struct DeliveryStatus {
    /// The stored row.
    pub record: DeliveryRecord,
    /// An SMTP-style reply line.
    pub reply: String,
}

/// A submission with its recipients.
#[derive(Debug, Clone)]
pub struct SubmissionStatus {
    /// The stored submission.
    pub record: SubmissionRecord,
    /// By address.
    pub deliveries: Vec<DeliveryStatus>,
}

/// What a ciphertext of the queue is bound to.
pub(crate) fn context<'a>(use_: &'a str, scope: &'a AccountScope, id: &'a [u8]) -> [&'a [u8]; 4] {
    [use_.as_bytes(), &scope.tenant.0, &scope.account.0, id]
}

pub(crate) fn unix_time() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or_default()
}

/// A recipient the queue can take.
fn recipient(written: &str) -> Option<NewRecipient> {
    let address: EmailAddress = written.parse().ok()?;
    // A public domain name: no single label, no address in dotted form.
    let (_, last) = address.domain().rsplit_once('.')?;
    if last.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(NewRecipient {
        rcpt: written.to_owned(),
        domain: address.domain().to_owned(),
        address: address.as_str().to_owned(),
    })
}

fn random_id() -> Result<SubmissionId, SubmitError> {
    let mut b = [0; 8];
    getrandom::getrandom(&mut b).map_err(|_| SubmitError::Failed("random"))?;
    Ok(SubmissionId(i64::from_be_bytes(b) & i64::MAX))
}

impl Outbound {
    /// Outbound mail on this store, using `mail` to file what stays here.
    pub fn new(
        store: PgStore,
        mail: Arc<MailService>,
        key: OutboundKey,
        config: OutboundConfig,
    ) -> Self {
        Outbound {
            grants: None,
            store,
            mail,
            key,
            config,
            wake: Notify::new(),
        }
    }

    /// Also let delegates and members of shared mailboxes send, as `grants` allows.
    #[must_use]
    pub fn with_shared(mut self, grants: Option<Arc<Grants>>) -> Self {
        self.grants = grants;
        self
    }

    /// The configuration.
    pub fn config(&self) -> &OutboundConfig {
        &self.config
    }

    /// Keep a message, sealed, until it is submitted: an hour.
    pub async fn upload(
        &self,
        scope: AccountScope,
        content: &[u8],
        media_type: &str,
    ) -> Result<ObjectId, SubmitError> {
        let max = self.config.max_size;
        if content.len() > max {
            return Err(SubmitError::TooLarge(max));
        }
        let id = ObjectId::random().map_err(|_| SubmitError::Failed("random"))?;
        let sealed = self
            .key
            .seal(&context("upload", &scope, &id.0), content)
            .map_err(|_| SubmitError::Failed("seal"))?;
        let upload = Upload {
            sealed,
            size: content.len() as u64,
            media_type: media_type.to_owned(),
        };
        let quota = (max as u64).saturating_mul(UPLOAD_QUOTA);
        self.store
            .add_upload(scope, id, &upload, UPLOAD_LIFETIME, quota)
            .await?;
        Ok(id)
    }

    /// The addresses the account may send as: its delivery addresses.
    pub async fn identities(&self, scope: AccountScope) -> Result<Vec<Identity>, SubmitError> {
        let mut out = Vec::new();
        for mailbox in self.store.mailboxes(scope).await? {
            let Some(address) = mailbox.delivery_address else {
                continue;
            };
            let Ok(parsed) = address.parse::<EmailAddress>() else {
                continue;
            };
            if self.mail.may_send_as(scope, &parsed).await?.is_some() {
                out.push(Identity {
                    id: IdentityId(mailbox.id.0),
                    email: address,
                });
            }
        }
        Ok(out)
    }

    /// The addresses of another account that `who` may send as, or on behalf of.
    pub async fn delegated_identities(
        &self,
        scope: AccountScope,
        who: &Delegate,
    ) -> Result<Vec<Identity>, SubmitError> {
        let Some(grants) = &self.grants else {
            return Ok(Vec::new());
        };
        let shared = self.store.account(scope).await?.shared;
        let mut out = Vec::new();
        for identity in self.identities(scope).await? {
            let Ok(address) = identity.email.parse::<EmailAddress>() else {
                continue;
            };
            for on_behalf in [false, true] {
                let verdict = grants
                    .may_send(scope, shared, &address, &who.asking, on_behalf)
                    .await;
                if verdict == Verdict::Allowed {
                    out.push(identity);
                    break;
                }
            }
        }
        Ok(out)
    }

    /// Which ways `who` may send as `address` of another account: with the identity
    /// alone, and on its behalf.
    pub async fn send_rights(
        &self,
        scope: AccountScope,
        address: &str,
        who: &Delegate,
    ) -> Result<(bool, bool), SubmitError> {
        let (Some(grants), Ok(address)) = (&self.grants, address.parse::<EmailAddress>()) else {
            return Ok((false, false));
        };
        let shared = self.store.account(scope).await?.shared;
        let mut held = [false; 2];
        for (held, on_behalf) in held.iter_mut().zip([false, true]) {
            *held = grants
                .may_send(scope, shared, &address, &who.asking, on_behalf)
                .await
                == Verdict::Allowed;
        }
        let [send_as, on_behalf] = held;
        Ok((send_as, on_behalf))
    }

    /// Accept an uploaded message: check it, file the sealed Sent copy and queue it, in
    /// one transaction that consumes the upload.
    pub async fn submit(
        &self,
        scope: AccountScope,
        request: &SubmitRequest,
    ) -> Result<Submitted, SubmitError> {
        // A shared mailbox is nobody's own account.
        if self.store.account(scope).await?.shared {
            return Err(SubmitError::UnknownIdentity);
        }
        self.accept(scope, request, None).await
    }

    /// [`Outbound::submit`] from another account, by the grant on its identity. The
    /// message, its Sent copy and its limits are that account's, and the permission is
    /// checked again before it leaves.
    pub async fn submit_as(
        &self,
        scope: AccountScope,
        request: &SubmitRequest,
        who: &Delegate,
    ) -> Result<Submitted, SubmitError> {
        self.accept(scope, request, Some(who)).await
    }

    /// Check what a delegate's message says of its author against their grant. Returns
    /// whether it is sent on behalf of the address: then `Sender` names the delegate.
    async fn delegated(
        &self,
        scope: AccountScope,
        address: &str,
        checked: &message::Checked,
        who: &Delegate,
    ) -> Result<bool, SubmitError> {
        let grants = self.grants.as_ref().ok_or(SubmitError::UnknownIdentity)?;
        let address: EmailAddress = address.parse().map_err(|_| SubmitError::UnknownIdentity)?;
        let sender = checked
            .sender
            .as_ref()
            .filter(|s| s.address != checked.from.address);
        if let Some(sender) = sender
            && self
                .mail
                .may_send_as(who.account, &sender.address)
                .await?
                .is_none()
        {
            return Err(SubmitError::ForbiddenFrom);
        }
        let on_behalf = sender.is_some();
        let shared = self.store.account(scope).await?.shared;
        match grants
            .may_send(scope, shared, &address, &who.asking, on_behalf)
            .await
        {
            Verdict::Allowed => Ok(on_behalf),
            Verdict::Denied => Err(SubmitError::ForbiddenFrom),
            Verdict::Unavailable => Err(SubmitError::ForbiddenToSend(
                "the sharing log is not confirmed; try again",
            )),
        }
    }

    async fn accept(
        &self,
        scope: AccountScope,
        request: &SubmitRequest,
        who: Option<&Delegate>,
    ) -> Result<Submitted, SubmitError> {
        let identity = MailboxId(request.identity.0);
        let usable = match who {
            None => self.identities(scope).await?,
            Some(who) => self.delegated_identities(scope, who).await?,
        };
        let Some(chosen) = usable.into_iter().find(|i| i.id == request.identity) else {
            return Err(SubmitError::UnknownIdentity);
        };
        let upload = self
            .store
            .upload(scope, request.upload)
            .await?
            .ok_or(SubmitError::UploadNotFound)?;
        let content = self
            .key
            .open(
                &context("upload", &scope, &request.upload.0),
                &upload.sealed,
            )
            .map_err(|_| SubmitError::Failed("open"))?;
        let max = self.config.max_size;
        if content.len() > max {
            return Err(SubmitError::TooLarge(max));
        }
        let checked =
            message::check(&content, unix_time()).map_err(|e| SubmitError::InvalidEmail {
                why: e.why,
                field: e.field,
            })?;
        drop(content);

        // The author must be the identity's address, or it with a +tag.
        self.mail
            .may_send_as(scope, &checked.from.address)
            .await?
            .filter(|route| route.address_mailbox == identity)
            .ok_or(SubmitError::ForbiddenFrom)?;
        let mut actor = None;
        if let Some(who) = who {
            let on_behalf = self.delegated(scope, &chosen.email, &checked, who).await?;
            actor = Some(Actor {
                scope: who.account,
                did: who.asking.did.clone(),
                device: who.asking.device.clone(),
                on_behalf,
            });
        } else if let Some(sender) = &checked.sender
            && self
                .mail
                .may_send_as(scope, &sender.address)
                .await?
                .is_none()
        {
            return Err(SubmitError::ForbiddenFrom);
        }
        if let Some(named) = &request.mail_from
            && named.parse::<EmailAddress>().ok().as_ref() != Some(&checked.from.address)
        {
            return Err(SubmitError::ForbiddenMailFrom);
        }

        let wanted = request.rcpt_to.as_ref().unwrap_or(&checked.recipients);
        let mut recipients: Vec<NewRecipient> = Vec::new();
        let mut bad = Vec::new();
        for written in wanted {
            match recipient(written) {
                Some(r) if recipients.iter().any(|o| o.address == r.address) => {}
                Some(r) => recipients.push(r),
                None => bad.push(written.chars().take(254).collect()),
            }
            if recipients.len() > MAX_RECIPIENTS || bad.len() > MAX_RECIPIENTS {
                return Err(SubmitError::TooManyRecipients(MAX_RECIPIENTS));
            }
        }
        if !bad.is_empty() {
            return Err(SubmitError::InvalidRecipients(bad));
        }
        if recipients.is_empty() {
            return Err(SubmitError::NoRecipients);
        }
        let domain = checked.from.address.domain();
        if matches!(self.config.mode, Mode::Direct(_)) {
            let signers = Signers::load(&self.store, &self.key, domain)
                .await
                .map_err(|e| SubmitError::Failed(e.code()))?;
            if signers.is_empty() {
                return Err(SubmitError::ForbiddenToSend(
                    "the domain has no DKIM key: an administrator must run `dkim generate`",
                ));
            }
        }

        // Before anything is written for a message that would be refused.
        if !self
            .store
            .within_limit(scope, recipients.len(), self.config.limit)
            .await?
        {
            return Err(SubmitError::RateLimited);
        }
        let id = random_id()?;
        let id_bytes = id.0.to_be_bytes();
        let seal = |use_, bytes: &[u8]| {
            self.key
                .seal(&context(use_, &scope, &id_bytes), bytes)
                .map_err(|_| SubmitError::Failed("seal"))
        };
        let submission = NewSubmission {
            id,
            identity,
            upload: request.upload,
            mail_from: checked.from.written.clone(),
            size: checked.wire.len() as u64,
            content: seal("content", &checked.wire)?,
            headers: seal("headers", checked.headers())?,
            expires_in: self.config.expiry,
            recipients,
            // A delegate's drafts are in the delegate's account, not this one.
            draft: request.draft.filter(|_| actor.is_none()),
            actor,
        };
        let filing = Filing {
            role: Role::Sent,
            address_mailbox: None,
            delivered_to: checked.from.address.to_string(),
            keywords: vec!["$seen".to_owned()],
            via: "submission",
            mail_from: checked.from.written.clone(),
        };
        let copy = Zeroizing::new(checked.sent.to_vec());
        let sent = self.mail.seal_own(scope, copy, filing).await.map_err(|r| {
            if r.code == 451 {
                SubmitError::ForbiddenToSend(
                    "the Sent copy cannot be sealed: no device has a valid receive key, or the \
                     shared mailbox needs a new one",
                )
            } else {
                SubmitError::Failed("sent_copy")
            }
        })?;
        let email = self
            .store
            .commit_submission(scope, &sent, &submission, self.config.limit)
            .await?;
        tracing::info!(
            submission = %id,
            recipients = submission.recipients.len(),
            octets = submission.size,
            "message queued"
        );
        self.wake.notify_one();
        Ok(Submitted {
            id,
            email,
            // A new message starts its own thread.
            thread: ThreadId(email.0),
        })
    }

    /// These submissions of the account, or its newest 100.
    pub async fn submissions(
        &self,
        scope: AccountScope,
        ids: Option<&[SubmissionId]>,
    ) -> Result<Vec<SubmissionStatus>, SubmitError> {
        Ok(self
            .store
            .submissions(scope, ids)
            .await?
            .into_iter()
            .map(|record| {
                let deliveries = record
                    .deliveries
                    .iter()
                    .map(|d| DeliveryStatus {
                        reply: self.reply_line(scope, record.id, d),
                        record: d.clone(),
                    })
                    .collect();
                SubmissionStatus { record, deliveries }
            })
            .collect())
    }

    /// The text of a stored answer, or this server's words for one without.
    pub(crate) fn reply_text(
        &self,
        scope: AccountScope,
        submission: SubmissionId,
        d: &DeliveryRecord,
    ) -> String {
        let Some(reply) = &d.reply else {
            return "Queued".to_owned();
        };
        let id = reply_id(submission, &d.address);
        match &reply.text {
            Some(sealed) => self
                .key
                .open(&context("reply", &scope, &id), sealed)
                .ok()
                .and_then(|t| String::from_utf8(t.to_vec()).ok())
                .unwrap_or_else(|| "(the reply cannot be read)".to_owned()),
            None => "Delivery time expired".to_owned(),
        }
    }

    fn reply_line(&self, scope: AccountScope, id: SubmissionId, d: &DeliveryRecord) -> String {
        let (code, status) = d
            .reply
            .as_ref()
            .map_or((250, "2.0.0"), |r| (r.code, r.status.as_str()));
        format!("{code} {status} {}", self.reply_text(scope, id, d))
    }

    /// Withdraw the recipients still waiting; `false` if it is too late.
    pub async fn cancel(
        &self,
        scope: AccountScope,
        id: SubmissionId,
    ) -> openworkplace_store::Result<bool> {
        self.store.cancel_submission(scope, id).await
    }
}

/// What a reply text is bound to.
pub(crate) fn reply_id(submission: SubmissionId, address: &str) -> Vec<u8> {
    [&submission.0.to_be_bytes()[..], address.as_bytes()].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recipient_is_an_address_at_a_domain_name() {
        let r = recipient("Bob.Smith+x@Remote.Example").unwrap();
        assert_eq!(r.rcpt, "Bob.Smith+x@Remote.Example");
        assert_eq!(r.address, "bob.smith+x@remote.example");
        assert_eq!(r.domain, "remote.example");
        for bad in [
            "",
            "bob",
            "bob@localhost",
            "bob@127.0.0.1",
            "bob@[127.0.0.1]",
            "bob@remote.example>\r\nRCPT TO:<x@y.example",
            "<bob@remote.example>",
            "a b@remote.example",
        ] {
            assert!(recipient(bad).is_none(), "{bad:?}");
        }
    }
}
