//! Sending mail (`docs/web-api.md`, "Sending mail"): JMAP upload (RFC 8620 section 6.1),
//! `Identity/get` and `EmailSubmission` (RFC 8621 sections 6 and 7) in the sealed
//! profile, where a submission is made from an uploaded message, not a stored `Email`.

use std::collections::BTreeSet;

use axum::body::{Body, to_bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use mail_parser::DateTime;
use openworkplace_outbound::{
    MAX_RECIPIENTS, Outbound, SubmissionStatus, SubmitError, SubmitRequest,
};
use openworkplace_store::{DeliveryState, DraftStore};
use openworkplace_types::vault::share::Access;
use openworkplace_types::{AccountId, IdentityId, ObjectId, SubmissionId};
use serde_json::{Map, Value, json};

use super::accounts::{self, Seen};
use super::jmap::{
    MAX_GET, MethodError, SUBMISSION, account_arguments, only, optional, properties, state, strings,
};
use super::session::{Bound, bound};
use super::{App, Problem, same_origin};
use crate::web::limits::Class;

/// Uploads the server reads at once.
pub const MAX_CONCURRENT_UPLOADS: usize = 4;
/// Submissions one `EmailSubmission/set` may create, update or destroy.
const MAX_SET: usize = 10;

const IDENTITY_PROPERTIES: [&str; 9] = [
    "id",
    "name",
    "email",
    "replyTo",
    "bcc",
    "textSignature",
    "htmlSignature",
    "mayDelete",
    "sealedRights",
];
const PROPERTIES: [&str; 11] = [
    "id",
    "identityId",
    "emailId",
    "threadId",
    "envelope",
    "sendAt",
    "undoStatus",
    "deliveryStatus",
    "dsnBlobIds",
    "mdnBlobIds",
    "sealedDelivery",
];

/// Set a member of an object.
fn put(object: &mut Value, name: &str, value: impl Into<Value>) {
    if let Some(object) = object.as_object_mut() {
        object.insert(name.to_owned(), value.into());
    }
}

/// Add submission from an account to the session resource.
pub fn advertise(session: &mut Value, account: &str, primary_account: bool, outbound: &Outbound) {
    let config = outbound.config();
    if let Some(core) = session
        .get_mut("capabilities")
        .and_then(|c| c.get_mut("urn:ietf:params:jmap:core"))
    {
        put(core, "maxSizeUpload", config.max_size);
        put(core, "maxConcurrentUpload", MAX_CONCURRENT_UPLOADS);
        put(core, "maxObjectsInSet", MAX_SET);
    }
    if let Some(capabilities) = session.get_mut("capabilities") {
        put(capabilities, SUBMISSION, json!({}));
    }
    if let Some(own) = session.get_mut("accounts").and_then(|a| a.get_mut(account)) {
        put(own, "isReadOnly", false);
        if let Some(capabilities) = own.get_mut("accountCapabilities") {
            let submission = json!({
                "maxDelayedSend": 0,
                "submissionExtensions": {},
                "mailMode": config.mode.as_str(),
                "maxRecipients": MAX_RECIPIENTS,
                "maxRecipientsPerHour": config.limit.per_hour,
                "maxRecipientsPerDay": config.limit.per_day,
            });
            put(capabilities, SUBMISSION, submission);
        }
    }
    if primary_account && let Some(primary) = session.get_mut("primaryAccounts") {
        put(primary, SUBMISSION, account);
    }
}

/// The blob id of an upload.
fn upload_id(id: ObjectId) -> String {
    format!("u{id}")
}

fn parse_upload_id(id: &str) -> Option<ObjectId> {
    id.strip_prefix('u')?.parse().ok()
}

/// `POST /jmap/upload/{accountId}/`.
pub async fn upload(
    State(app): State<App>,
    headers: HeaderMap,
    Path(account): Path<String>,
    body: Body,
) -> Result<Response, Problem> {
    same_origin(&headers, &app.public)?;
    let who = bound(&app, &headers).await?;
    app.count(Class::Upload, who.scope.account)?;
    let missing = || Problem::not_found("no such upload endpoint");
    let account: Option<AccountId> = account.parse().ok();
    let seen = accounts::all(&app, &who).await?;
    let scope = seen
        .iter()
        .find(|s| s.send && Some(s.scope.account) == account)
        .ok_or_else(missing)?
        .scope;
    let outbound = app.outbound.as_ref().ok_or_else(missing)?;
    let media_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.len() <= 255)
        .unwrap_or("application/octet-stream")
        .to_owned();
    let _slot = app.uploads.try_acquire().map_err(|_| {
        Problem::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_uploads",
            "too many uploads at once; try again",
        )
    })?;
    let max = outbound.config().max_size;
    let too_large = || {
        Problem::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            format!("an upload may hold at most {max} octets"),
        )
    };
    let bytes = to_bytes(body, max).await.map_err(|_| too_large())?;
    let id = outbound
        .upload(scope, &bytes, &media_type)
        .await
        .map_err(|e| match e {
            SubmitError::TooLarge(_) => too_large(),
            _ => Problem::internal("upload"),
        })?;
    let answer = json!({
        "accountId": scope.account,
        "blobId": upload_id(id),
        "type": media_type,
        "size": bytes.len(),
    });
    Ok((StatusCode::CREATED, Json(answer)).into_response())
}

fn offered(app: &App) -> Result<&Outbound, MethodError> {
    app.outbound
        .as_deref()
        .ok_or_else(|| MethodError::new("unknownMethod"))
}

fn failed(e: &SubmitError) -> MethodError {
    match e {
        SubmitError::Failed(code) => MethodError::server(code),
        _ => MethodError::new("serverFail"),
    }
}

pub async fn identity_get(
    app: &App,
    who: &Bound,
    seen: &[Seen],
    arguments: &Map<String, Value>,
) -> Result<Value, MethodError> {
    let one = account_arguments(seen, arguments, &["ids", "properties"])?;
    let account = one.scope.account;
    let wanted = properties(arguments, &IDENTITY_PROPERTIES)?;
    let ids = strings(arguments, "ids")?;
    if ids.as_ref().is_some_and(|ids| ids.len() > MAX_GET) {
        return Err(MethodError::new("requestTooLarge"));
    }
    let state = state(app, one.scope).await?;
    let outbound = offered(app)?;
    // The identities this session may use: its own account's, or those granted to it.
    let all = if one.own {
        outbound.identities(one.scope).await
    } else {
        outbound
            .delegated_identities(one.scope, &accounts::delegate(who))
            .await
    }
    .map_err(|e| failed(&e))?;
    let ids = ids.map(|ids| ids.into_iter().collect::<BTreeSet<_>>());
    let mut not_found = Vec::new();
    let chosen = match &ids {
        None => all.iter().collect(),
        Some(ids) => {
            let mut chosen = Vec::new();
            for id in ids {
                let wanted_id = id.parse::<IdentityId>().ok();
                match all.iter().find(|i| Some(i.id) == wanted_id) {
                    Some(i) => chosen.push(i),
                    None => not_found.push(id.clone()),
                }
            }
            chosen
        }
    };
    let mut list = Vec::new();
    for i in chosen {
        // The vendor property: which ways it may be sent as.
        let (send_as, on_behalf) = if one.own {
            (true, false)
        } else {
            outbound
                .send_rights(one.scope, &i.email, &accounts::delegate(who))
                .await
                .map_err(|e| failed(&e))?
        };
        let rights: Vec<&str> = [(send_as, "maySendAs"), (on_behalf, "maySendOnBehalf")]
            .into_iter()
            .filter_map(|(held, name)| held.then_some(name))
            .collect();
        list.push(only(
            json!({
                "id": i.id, "name": "", "email": i.email, "replyTo": null, "bcc": null,
                "textSignature": "", "htmlSignature": "", "mayDelete": false,
                "sealedRights": rights,
            }),
            &wanted,
        ));
    }
    Ok(json!({"accountId": account, "state": state, "list": list, "notFound": not_found}))
}

fn time(milliseconds: i64) -> String {
    DateTime::from_timestamp(milliseconds.div_euclid(1000)).to_rfc3339()
}

/// `pending` while a cancellation would still withdraw something and nothing has gone.
fn undo_status(states: &[DeliveryState]) -> &'static str {
    use DeliveryState::{Canceled, Captured, Delivered, Frozen, Leased, Queued, Relayed};
    let any = |wanted: &[DeliveryState]| states.iter().any(|s| wanted.contains(s));
    let gone = any(&[Leased, Delivered, Relayed, Captured]);
    if !gone && any(&[Queued, Frozen]) {
        "pending"
    } else if !gone && any(&[Canceled]) {
        "canceled"
    } else {
        "final"
    }
}

/// RFC 8621's word for whether a recipient has the message.
fn delivered(state: DeliveryState) -> &'static str {
    match state {
        DeliveryState::Queued | DeliveryState::Leased | DeliveryState::Frozen => "queued",
        DeliveryState::Delivered => "yes",
        // Accepted elsewhere, or kept by the sandbox: not known to have arrived.
        DeliveryState::Relayed | DeliveryState::Captured => "unknown",
        DeliveryState::Failed | DeliveryState::Expired | DeliveryState::Canceled => "no",
    }
}

fn submission(s: &SubmissionStatus) -> Value {
    let record = &s.record;
    let states: Vec<DeliveryState> = s.deliveries.iter().map(|d| d.record.state).collect();
    let mut status = Map::new();
    let mut detail = Map::new();
    for d in &s.deliveries {
        let r = &d.record;
        status.insert(
            r.rcpt.clone(),
            json!({
                "smtpReply": d.reply,
                "delivered": delivered(r.state),
                "displayed": "unknown",
            }),
        );
        detail.insert(
            r.rcpt.clone(),
            json!({
                "state": r.state.as_str(),
                "attempts": r.attempts,
                "nextAttempt": r.next_attempt.map(time),
                "mx": r.mx,
                "tls": r.tls.map(|t| t.as_str()),
                "dkimSelectors": r.signed,
            }),
        );
    }
    let address = |email: &str| json!({"email": email, "parameters": null});
    json!({
        "id": record.id,
        "identityId": IdentityId(record.identity.0),
        "emailId": record.email,
        "threadId": record.thread,
        "envelope": {
            "mailFrom": address(&record.mail_from),
            "rcptTo": s.deliveries.iter().map(|d| address(&d.record.rcpt)).collect::<Vec<_>>(),
        },
        "sendAt": time(record.created_at),
        "undoStatus": undo_status(&states),
        "deliveryStatus": status,
        "dsnBlobIds": record.dsn_blobs.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "mdnBlobIds": [],
        "sealedDelivery": detail,
    })
}

pub async fn get(
    app: &App,
    who: &Bound,
    seen: &[Seen],
    arguments: &Map<String, Value>,
) -> Result<Value, MethodError> {
    let one = account_arguments(seen, arguments, &["ids", "properties"])?;
    let account = one.scope.account;
    let wanted = properties(arguments, &PROPERTIES)?;
    let ids = strings(arguments, "ids")?;
    if ids.as_ref().is_some_and(|ids| ids.len() > MAX_GET) {
        return Err(MethodError::new("requestTooLarge"));
    }
    let outbound = offered(app)?;
    let state = state(app, one.scope).await?;
    let parsed: Option<Vec<SubmissionId>> = ids
        .as_ref()
        .map(|ids| ids.iter().filter_map(|i| i.parse().ok()).collect());
    let mut found = outbound
        .submissions(one.scope, parsed.as_deref())
        .await
        .map_err(|e| failed(&e))?;
    // From another's account, one sees what one sent.
    if !one.own {
        found.retain(|s| s.record.actor.as_ref().is_some_and(|a| a.did == who.did));
    }
    let not_found: BTreeSet<String> = ids
        .unwrap_or_default()
        .into_iter()
        .filter(|id| {
            let id = id.parse::<SubmissionId>().ok();
            !found.iter().any(|s| Some(s.record.id) == id)
        })
        .collect();
    let list: Vec<Value> = found.iter().map(|s| only(submission(s), &wanted)).collect();
    Ok(json!({"accountId": account, "state": state, "list": list, "notFound": not_found}))
}

/// A SetError (RFC 8620 section 5.3).
fn set_error(kind: &str, description: impl Into<String>) -> Value {
    json!({"type": kind, "description": description.into()})
}

/// A SetError with one more member.
fn set_error_with(
    kind: &str,
    description: impl Into<String>,
    name: &str,
    value: impl Into<Value>,
) -> Value {
    let mut e = set_error(kind, description);
    put(&mut e, name, value);
    e
}

fn invalid(properties: &[&str], description: impl Into<String>) -> Value {
    set_error_with(
        "invalidProperties",
        description,
        "properties",
        json!(properties),
    )
}

fn refusal(e: SubmitError) -> Value {
    let text = e.to_string();
    match e {
        SubmitError::UnknownIdentity => invalid(&["identityId"], text),
        SubmitError::UploadNotFound => invalid(&["blobId"], text),
        SubmitError::InvalidEmail { field, .. } => set_error_with(
            "invalidEmail",
            text,
            "properties",
            json!(field.into_iter().collect::<Vec<_>>()),
        ),
        SubmitError::NoRecipients => set_error("noRecipients", text),
        SubmitError::InvalidRecipients(bad) => {
            set_error_with("invalidRecipients", text, "invalidRecipients", json!(bad))
        }
        SubmitError::TooManyRecipients(max) => {
            set_error_with("tooManyRecipients", text, "maxRecipients", max)
        }
        SubmitError::ForbiddenFrom => set_error("forbiddenFrom", text),
        SubmitError::ForbiddenMailFrom => set_error("forbiddenMailFrom", text),
        SubmitError::ForbiddenToSend(_) => set_error("forbiddenToSend", text),
        SubmitError::TooLarge(max) => set_error_with("tooLarge", text, "maxSize", max),
        SubmitError::RateLimited => set_error("rateLimit", text),
        SubmitError::Failed(code) => {
            tracing::error!(code, "a submission failed");
            set_error("serverFail", "the submission failed; try again later")
        }
    }
}

/// An `Address` of an envelope: no parameters are supported.
fn envelope_address(value: &Value) -> Option<String> {
    let object = value.as_object()?;
    let parameters = object.get("parameters");
    let none = parameters.is_none_or(|p| p.is_null() || p.as_object().is_some_and(Map::is_empty));
    if !none || object.keys().any(|k| k != "email" && k != "parameters") {
        return None;
    }
    object.get("email")?.as_str().map(str::to_owned)
}

/// The create object, as a request to the outbound side.
fn request(object: &Value) -> Result<SubmitRequest, Value> {
    let object = object
        .as_object()
        .ok_or_else(|| invalid(&[], "an EmailSubmission is an object"))?;
    if object.contains_key("emailId") {
        return Err(invalid(
            &["emailId"],
            "the server cannot read a sealed Email: upload the message and give its blobId",
        ));
    }
    if let Some(unknown) = object
        .keys()
        .find(|k| !["identityId", "blobId", "envelope", "sealedDraft"].contains(&k.as_str()))
    {
        return Err(invalid(&[unknown], "not a property a client may set"));
    }
    let text = |name| object.get(name).and_then(Value::as_str);
    let identity = text("identityId")
        .and_then(|i| i.parse().ok())
        .ok_or_else(|| invalid(&["identityId"], "an identity id is required"))?;
    let upload = text("blobId")
        .and_then(parse_upload_id)
        .ok_or_else(|| invalid(&["blobId"], "the blobId of an upload is required"))?;
    let mut request = SubmitRequest {
        identity,
        upload,
        mail_from: None,
        rcpt_to: None,
        draft: None,
    };
    if let Some(draft) = object.get("sealedDraft").filter(|d| !d.is_null()) {
        let named = || {
            let draft = draft.as_object().filter(|d| d.len() == 2)?;
            let id = draft.get("id")?.as_str()?.parse().ok()?;
            let revision = u32::try_from(draft.get("revision")?.as_u64()?).ok()?;
            Some((id, revision))
        };
        request.draft = Some(
            named().ok_or_else(|| invalid(&["sealedDraft"], "a draft is its id and revision"))?,
        );
    }
    if let Some(envelope) = object.get("envelope").filter(|e| !e.is_null()) {
        let bad = || {
            invalid(
                &["envelope"],
                "an envelope holds mailFrom and rcptTo addresses, without parameters",
            )
        };
        let envelope = envelope.as_object().ok_or_else(bad)?;
        if envelope.keys().any(|k| k != "mailFrom" && k != "rcptTo") {
            return Err(bad());
        }
        request.mail_from = Some(
            envelope
                .get("mailFrom")
                .and_then(envelope_address)
                .ok_or_else(bad)?,
        );
        let rcpt = envelope
            .get("rcptTo")
            .and_then(Value::as_array)
            .ok_or_else(bad)?;
        request.rcpt_to = Some(
            rcpt.iter()
                .map(|a| envelope_address(a).ok_or_else(bad))
                .collect::<Result<_, _>>()?,
        );
    }
    Ok(request)
}

/// Cancel, the one change a client may make.
async fn cancel(app: &App, who: &Bound, one: &Seen, id: &str, patch: &Value) -> Result<(), Value> {
    let outbound = app
        .outbound
        .as_deref()
        .ok_or_else(|| set_error("serverFail", "nothing is sent here"))?;
    let only_cancel = patch.as_object().is_some_and(|p| {
        p.len() == 1 && p.get("undoStatus").and_then(Value::as_str) == Some("canceled")
    });
    if !only_cancel {
        return Err(invalid(
            &["undoStatus"],
            "only undoStatus may change, to canceled",
        ));
    }
    let missing = || set_error("notFound", "no such submission");
    let id: SubmissionId = id.parse().map_err(|_| missing())?;
    if !one.own {
        let theirs = outbound
            .submissions(one.scope, Some(&[id]))
            .await
            .map_err(|_| set_error("serverFail", "try again later"))?
            .iter()
            .any(|s| s.record.actor.as_ref().is_some_and(|a| a.did == who.did));
        if !theirs {
            return Err(missing());
        }
    }
    match outbound.cancel(one.scope, id).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(set_error("cannotUnsend", "it is too late to cancel")),
        Err(openworkplace_store::Error::NotFound(_)) => Err(missing()),
        Err(e) => {
            tracing::error!(code = e.code(), "cancelling failed");
            Err(set_error("serverFail", "try again later"))
        }
    }
}

pub async fn set(
    app: &App,
    who: &Bound,
    seen: &[Seen],
    arguments: &Map<String, Value>,
) -> Result<Value, MethodError> {
    let one = account_arguments(
        seen,
        arguments,
        &[
            "ifInState",
            "create",
            "update",
            "destroy",
            "onSuccessUpdateEmail",
            "onSuccessDestroyEmail",
        ],
    )?;
    let account = one.scope.account;
    let outbound = offered(app)?;
    if !one.send {
        return Err(MethodError::new("accountNotSupportedByMethod"));
    }
    // There is no `Email/set` yet to run them with.
    for name in ["onSuccessUpdateEmail", "onSuccessDestroyEmail"] {
        if optional(arguments, name).is_some() {
            return Err(MethodError::arguments(format!("{name} is not supported")));
        }
    }
    let object = |name: &str| {
        optional(arguments, name)
            .map(|v| {
                v.as_object()
                    .cloned()
                    .ok_or_else(|| MethodError::arguments(format!("{name} must be an object")))
            })
            .transpose()
            .map(Option::unwrap_or_default)
    };
    let create = object("create")?;
    let update = object("update")?;
    let destroy = strings(arguments, "destroy")?.unwrap_or_default();
    if create.len() + update.len() + destroy.len() > MAX_SET {
        return Err(MethodError::new("requestTooLarge"));
    }
    let old = state(app, one.scope).await?;
    if let Some(expected) = optional(arguments, "ifInState")
        && expected.as_str() != Some(old.as_str())
    {
        return Err(MethodError::new("stateMismatch"));
    }
    let mut created = Map::new();
    let mut not_created = Map::new();
    for (key, value) in create {
        // Each is one send, counted against whoever is signed in.
        if app.count(Class::Send, who.scope.account).is_err() {
            let error = json!({"type": "rateLimit", "description": "too many messages; wait"});
            not_created.insert(key, error);
            continue;
        }
        // Only a device that holds the account's drafts removes one by sending.
        let parsed = request(&value).map(|mut r| {
            r.draft = r.draft.filter(|_| who.access == Access::All);
            r
        });
        let sent = match parsed {
            Ok(request) if one.own => outbound.submit(one.scope, &request).await.map_err(refusal),
            Ok(request) => {
                let sent = outbound
                    .submit_as(one.scope, &request, &accounts::delegate(who))
                    .await
                    .map_err(refusal);
                // The draft is the writer's, apart from the account sent from.
                if sent.is_ok()
                    && let Some((id, revision)) = request.draft
                    && let Err(e) = app.store.delete_draft(who.scope, id, revision).await
                {
                    tracing::warn!(code = e.code(), "a sent draft was not removed");
                }
                sent
            }
            Err(e) => Err(e),
        };
        match sent {
            Ok(sent) => {
                let found = outbound.submissions(one.scope, Some(&[sent.id])).await;
                let object = found
                    .ok()
                    .and_then(|f| f.first().map(submission))
                    // It was accepted, whatever reading it back did.
                    .unwrap_or_else(
                        || json!({"id": sent.id, "emailId": sent.email, "threadId": sent.thread}),
                    );
                created.insert(key, object);
            }
            Err(e) => {
                not_created.insert(key, e);
            }
        }
    }
    let mut updated = Map::new();
    let mut not_updated = Map::new();
    for (id, patch) in update {
        match cancel(app, who, one, &id, &patch).await {
            Ok(()) => {
                updated.insert(id, Value::Null);
            }
            Err(e) => {
                not_updated.insert(id, e);
            }
        }
    }
    let not_destroyed: Map<String, Value> = destroy
        .into_iter()
        .map(|id| {
            let e = set_error("forbidden", "submissions are removed by the server");
            (id, e)
        })
        .collect();
    let new = state(app, one.scope).await?;
    let or_null = |m: Map<String, Value>| (!m.is_empty()).then_some(m);
    Ok(json!({
        "accountId": account,
        "oldState": old,
        "newState": new,
        "created": or_null(created),
        "notCreated": or_null(not_created),
        "updated": or_null(updated),
        "notUpdated": or_null(not_updated),
        "destroyed": null,
        "notDestroyed": or_null(not_destroyed),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_undo_status_follows_the_recipients() {
        use DeliveryState::{Canceled, Failed, Queued, Relayed};
        assert_eq!(undo_status(&[Queued, Failed]), "pending");
        assert_eq!(undo_status(&[Queued, Relayed]), "final");
        assert_eq!(undo_status(&[Canceled, Failed]), "canceled");
        assert_eq!(undo_status(&[Failed]), "final");
    }

    #[test]
    fn a_create_object_takes_only_what_the_profile_allows() {
        let upload = format!("u{}", "ab".repeat(16));
        let good = json!({"identityId": IdentityId(7), "blobId": upload});
        assert!(request(&good).is_ok());
        let with = |name: &str, value: Value| {
            let mut object = good.clone();
            object[name] = value;
            request(&object)
        };
        let envelope = json!({
            "mailFrom": {"email": "a@example.com", "parameters": null},
            "rcptTo": [{"email": "b@example.com"}],
        });
        let asked = with("envelope", envelope).unwrap();
        assert_eq!(asked.rcpt_to.unwrap(), ["b@example.com"]);
        for (name, value) in [
            ("emailId", json!("m1")),
            ("undoStatus", json!("pending")),
            ("blobId", json!("b123")),
            ("identityId", json!("f1")),
            ("envelope", json!({"mailFrom": {"email": "a@example.com"}})),
            (
                "envelope",
                json!({"mailFrom": {"email": "a@example.com",
                    "parameters": {"HOLDFOR": "60"}}, "rcptTo": []}),
            ),
        ] {
            let e = with(name, value).unwrap_err();
            assert_eq!(e["type"], "invalidProperties", "{name}: {e}");
        }
    }
}
