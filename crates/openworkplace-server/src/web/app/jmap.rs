//! JMAP (RFC 8620) for sealed accounts: the session resource, `Core/echo`,
//! `Mailbox/get`, `Email/query`, `Email/get` with the `sealed` property, and blob
//! download. Every route asks for a device-bound session; an account other than the
//! session's does not exist for it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use axum::body::{Body, to_bytes};
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use data_encoding::BASE64URL_NOPAD;
use kith_core::grants::{Subject, Target};
use mail_parser::DateTime;
use openworkplace_store::{BlobStore, Store};
use openworkplace_types::meta::{Mailbox, MessageRecord, ObjectWrap, Role};
use openworkplace_types::vault::wrap::KeyId;
use openworkplace_types::{AccountId, AccountScope, BlobId, EmailId, MailboxId};
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value, json};

use super::accounts::{self, Seen};
use super::session::{self, Bound, bound};
use super::{App, MAX_BODY, Problem, same_origin, sha256};
use super::{files, shared, submission};
use crate::web::Client;
use crate::web::limits::{Class, Who};

/// RFC 8620.
const CORE: &str = "urn:ietf:params:jmap:core";
/// Mail whose content only the account's devices can read.
const SEALED: &str = "https://apps.cartercole.net/ns/jmap/sealed";

/// Submission of mail by an account whose content is sealed: `Identity` and
/// `EmailSubmission`, made from an upload.
pub const SUBMISSION: &str = "https://apps.cartercole.net/ns/jmap/sealed/submission";

const MAX_CALLS: usize = 16;
pub(super) const MAX_GET: usize = 100;
/// The most octets of JSON that result references may copy in one request. Without a
/// bound, references to references multiply.
const MAX_REFERENCED: usize = 4 * MAX_BODY;
/// The most ids one `Email/query` returns.
const MAX_QUERY: u32 = 100;
/// The largest number JMAP allows, 2^53 - 1.
const MAX_INT: i64 = (1 << 53) - 1;

const MAILBOX_PROPERTIES: [&str; 13] = [
    "id",
    "name",
    "parentId",
    "role",
    "sortOrder",
    "totalEmails",
    "unreadEmails",
    "totalThreads",
    "unreadThreads",
    "myRights",
    "isSubscribed",
    "deliveryAddress",
    "shareWith",
];
const EMAIL_PROPERTIES: [&str; 10] = [
    "id",
    "blobId",
    "threadId",
    "mailboxIds",
    "keywords",
    "size",
    "receivedAt",
    "deliveredTo",
    "auth",
    "sealed",
];

// ------------------------------------------------------------------ session

/// The rights a Mailbox object names.
const MAILBOX_RIGHTS: [&str; 9] = [
    "mayReadItems",
    "mayAddItems",
    "mayRemoveItems",
    "maySetSeen",
    "maySetKeywords",
    "mayCreateChild",
    "mayRename",
    "mayDelete",
    "maySubmit",
];
/// Rights that change a mailbox.
const WRITES: [&str; 7] = [
    "mayAddItems",
    "mayRemoveItems",
    "maySetSeen",
    "maySetKeywords",
    "mayCreateChild",
    "mayRename",
    "mayDelete",
];

/// A `MailboxRights` object of qualified rights.
fn mailbox_rights<'a>(held: impl Fn(&str) -> bool + 'a) -> Value {
    MAILBOX_RIGHTS
        .iter()
        .map(|name| {
            let right = format!("Mailbox.{name}");
            ((*name).to_owned(), Value::Bool(held(&right)))
        })
        .collect::<Map<_, _>>()
        .into()
}

/// The session resource, with its `state` (RFC 8620 section 2).
async fn resource(app: &App, who: &Bound, seen: &[Seen]) -> Result<Value, Problem> {
    let address = session::address(app, who.scope).await?.unwrap_or_default();
    let origin = app.public.origin();
    let mut session = json!({
        "capabilities": {
            CORE: {
                "maxSizeUpload": 0,
                "maxConcurrentUpload": 1,
                "maxSizeRequest": MAX_BODY,
                "maxConcurrentRequests": 4,
                "maxCallsInRequest": MAX_CALLS,
                "maxObjectsInGet": MAX_GET,
                "maxObjectsInSet": files::MAX_SET,
                "collationAlgorithms": [],
            },
            SEALED: {},
        },
        "accounts": {},
        "primaryAccounts": {},
        "username": address,
        "apiUrl": format!("{origin}/jmap/api"),
        "downloadUrl": format!("{origin}/jmap/download/{{accountId}}/{{blobId}}/{{name}}?type={{type}}"),
        // Uploads exist with submission; there is no push yet. The properties are required.
        "uploadUrl": format!("{origin}/jmap/upload/{{accountId}}/"),
        "eventSourceUrl": format!(
            "{origin}/jmap/eventsource/?types={{types}}&closeafter={{closeafter}}&ping={{ping}}"
        ),
    });
    for one in seen {
        let id = one.scope.account.to_string();
        let mut capabilities = Map::new();
        capabilities.insert(CORE.into(), json!({}));
        let mut writable = false;
        if one.read {
            let mut sealed = json!({"deviceId": who.device});
            if let Some(node) = &one.node {
                let rights = app
                    .grants
                    .rights(one.scope.tenant, &who.asking(), node)
                    .await;
                writable = WRITES
                    .iter()
                    .any(|w| rights.contains(&format!("Mailbox.{w}")));
                if let Some(sealed) = sealed.as_object_mut() {
                    sealed.insert("node".into(), json!(node));
                    sealed.insert(
                        "org".into(),
                        json!(app.grants.org_of(one.scope.tenant).await?),
                    );
                    sealed.insert(
                        "keysStatus".into(),
                        shared::keys_status(app, one.scope, who).await?.into(),
                    );
                }
            }
            capabilities.insert(SEALED.into(), sealed);
        }
        let account = json!({
            "name": if one.own {
                address.clone()
            } else {
                session::address(app, one.scope).await?.unwrap_or_default()
            },
            "isPersonal": one.own,
            "isReadOnly": !writable,
            "accountCapabilities": capabilities,
        });
        if let Some(accounts) = session.get_mut("accounts").and_then(Value::as_object_mut) {
            accounts.insert(id.clone(), account);
        }
        if one.own
            && let Some(primary) = session
                .get_mut("primaryAccounts")
                .and_then(Value::as_object_mut)
        {
            primary.insert(SEALED.into(), id.into());
        }
    }
    if let Some(outbound) = &app.outbound {
        for one in seen.iter().filter(|s| s.send) {
            submission::advertise(
                &mut session,
                &one.scope.account.to_string(),
                one.own,
                outbound,
            );
        }
    }
    files::advertise(app, who, &mut session).await?;
    let state = BASE64URL_NOPAD.encode(&sha256(&[session.to_string().as_bytes()]));
    if let Some(object) = session.as_object_mut() {
        object.insert("state".into(), state.get(..16).unwrap_or(&state).into());
    }
    Ok(session)
}

/// `GET /.well-known/jmap`.
pub async fn session(State(app): State<App>, headers: HeaderMap) -> Result<Response, Problem> {
    let who = bound(&app, &headers).await?;
    let seen = accounts::all(&app, &who).await?;
    let mut response = Json(resource(&app, &who, &seen).await?).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store, must-revalidate"),
    );
    Ok(response)
}

// ------------------------------------------------------------------ requests

/// Reads JSON as I-JSON (RFC 7493): no object names a member twice.
struct Strict;

impl<'de> DeserializeSeed<'de> for Strict {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(Number::from_f64(v).map_or(Value::Null, Value::Number))
    }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_string<E>(self, v: String) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut all = Vec::new();
        while let Some(value) = seq.next_element_seed(Strict)? {
            all.push(value);
        }
        Ok(Value::Array(all))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut all = Map::new();
        while let Some(name) = map.next_key::<String>()? {
            let value = map.next_value_seed(Strict)?;
            if all.insert(name, value).is_some() {
                return Err(serde::de::Error::custom("a member is named twice"));
            }
        }
        Ok(Value::Object(all))
    }
}

fn parse_json(bytes: &[u8]) -> Option<Value> {
    let mut d = serde_json::Deserializer::from_slice(bytes);
    let value = Strict.deserialize(&mut d).ok()?;
    d.end().ok()?;
    Some(value)
}

/// A request-level error (RFC 8620 section 3.6.1).
fn refuse(kind: &'static str, code: &'static str, detail: impl Into<String>) -> Problem {
    Problem {
        kind,
        ..Problem::new(StatusCode::BAD_REQUEST, code, detail)
    }
}

fn limit(name: &'static str) -> Problem {
    Problem {
        limit: Some(name),
        ..refuse(
            "urn:ietf:params:jmap:error:limit",
            "limit",
            format!("the request exceeds {name}"),
        )
    }
}

struct Invocation {
    name: String,
    arguments: Map<String, Value>,
    id: String,
}

struct Request {
    using: BTreeSet<String>,
    calls: Vec<Invocation>,
    created_ids: Option<Value>,
}

fn request(value: Value) -> Option<Request> {
    let Value::Object(mut object) = value else {
        return None;
    };
    let using = serde_json::from_value(object.remove("using")?).ok()?;
    let calls: Vec<(String, Map<String, Value>, String)> =
        serde_json::from_value(object.remove("methodCalls")?).ok()?;
    let created_ids = object.remove("createdIds");
    if created_ids.as_ref().is_some_and(|c| !c.is_object()) {
        return None;
    }
    Some(Request {
        using,
        calls: calls
            .into_iter()
            .map(|(name, arguments, id)| Invocation {
                name,
                arguments,
                id,
            })
            .collect(),
        created_ids,
    })
}

/// `POST /jmap/api`.
pub async fn api(
    State(app): State<App>,
    Extension(client): Extension<Client>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<Value>, Problem> {
    same_origin(&headers, &app.public)?;
    let who = bound(&app, &headers).await?;
    let not_json = || {
        refuse(
            "urn:ietf:params:jmap:error:notJSON",
            "notJSON",
            "the request is not application/json holding I-JSON",
        )
    };
    let json_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"));
    if !json_type {
        return Err(not_json());
    }
    let bytes = to_bytes(body, MAX_BODY)
        .await
        .map_err(|_| limit("maxSizeRequest"))?;
    let value = parse_json(&bytes).ok_or_else(not_json)?;
    let asked = request(value).ok_or_else(|| {
        refuse(
            "urn:ietf:params:jmap:error:notRequest",
            "notRequest",
            "the JSON is not a JMAP Request",
        )
    })?;
    let known = |u: &String| {
        u == CORE || u == SEALED || u == files::FILES || (u == SUBMISSION && app.outbound.is_some())
    };
    if !asked.using.iter().all(known) {
        return Err(refuse(
            "urn:ietf:params:jmap:error:unknownCapability",
            "unknownCapability",
            "`using` names a capability this server does not have",
        ));
    }
    if asked.calls.len() > MAX_CALLS {
        return Err(limit("maxCallsInRequest"));
    }
    // What sends mail counts against the client too.
    for call in &asked.calls {
        if call.name == "EmailSubmission/set" && call.arguments.contains_key("create") {
            app.limiter
                .take(Class::Send, Who::Client(client.0))
                .map_err(Problem::too_many)?;
        }
    }
    let seen = accounts::all(&app, &who).await?;
    let mut responses: Vec<(String, Value, String)> = Vec::new();
    let mut budget = MAX_REFERENCED;
    // What this request created, by creation id.
    let mut made = Map::new();
    for call in asked.calls {
        let result = match resolve(call.arguments, &responses, &mut budget) {
            Ok(arguments) => invoke(&app, &who, &seen, &asked.using, &call.name, arguments).await,
            Err(e) => Err(e),
        };
        if let Ok(response) = &result
            && let Some(created) = response.get("created").and_then(Value::as_object)
        {
            for (key, object) in created {
                if let Some(id) = object.get("id") {
                    made.insert(key.clone(), id.clone());
                }
            }
        }
        responses.push(match result {
            Ok(response) => (call.name, response, call.id),
            Err(e) => ("error".into(), e.to_json(), call.id),
        });
    }
    let seen = accounts::all(&app, &who).await?;
    let state = resource(&app, &who, &seen).await?;
    let mut response = json!({
        "methodResponses": responses,
        "sessionState": state.get("state"),
    });
    if let (Some(mut created), Some(object)) = (asked.created_ids, response.as_object_mut()) {
        if let Some(created) = created.as_object_mut() {
            created.extend(made);
        }
        object.insert("createdIds".into(), created);
    }
    Ok(Json(response))
}

// ------------------------------------------------------------------ methods

/// A method-level error (RFC 8620 section 3.6.2).
#[derive(Debug)]
pub(super) struct MethodError {
    kind: &'static str,
    description: Option<String>,
}

impl MethodError {
    pub(super) fn new(kind: &'static str) -> Self {
        MethodError {
            kind,
            description: None,
        }
    }

    pub(super) fn arguments(why: impl Into<String>) -> Self {
        MethodError {
            kind: "invalidArguments",
            description: Some(why.into()),
        }
    }

    /// Something failed here. The cause goes to the log, by its code only.
    pub(super) fn server(code: &str) -> Self {
        tracing::error!(code, "a JMAP method failed");
        MethodError::new("serverFail")
    }

    fn to_json(&self) -> Value {
        let mut error = json!({"type": self.kind});
        if let (Some(d), Some(object)) = (&self.description, error.as_object_mut()) {
            object.insert("description".into(), d.clone().into());
        }
        error
    }
}

impl From<openworkplace_store::Error> for MethodError {
    fn from(e: openworkplace_store::Error) -> Self {
        MethodError::server(e.code())
    }
}

/// The values at `path` in `value`: a JSON Pointer in which `*` stands for every
/// element of an array (RFC 8620 section 3.7).
fn pointer(value: &Value, path: &[String]) -> Option<Value> {
    let Some((token, rest)) = path.split_first() else {
        return Some(value.clone());
    };
    match value {
        Value::Array(all) if token == "*" => {
            let mut out = Vec::new();
            for item in all {
                match pointer(item, rest)? {
                    Value::Array(inner) => out.extend(inner),
                    one => out.push(one),
                }
                // However references multiply, nothing larger is of use.
                if out.len() > 10_000 {
                    return None;
                }
            }
            Some(Value::Array(out))
        }
        Value::Array(all) => {
            let canonical = token == "0" || !token.starts_with(['0', '+']);
            let index: usize = token.parse().ok().filter(|_| canonical)?;
            pointer(all.get(index)?, rest)
        }
        Value::Object(object) => pointer(object.get(token)?, rest),
        _ => None,
    }
}

/// Replace each `#name` argument with what its result reference points at.
fn resolve(
    arguments: Map<String, Value>,
    responses: &[(String, Value, String)],
    budget: &mut usize,
) -> Result<Map<String, Value>, MethodError> {
    let mut out = Map::new();
    for (name, value) in &arguments {
        let Some(target) = name.strip_prefix('#') else {
            out.insert(name.clone(), value.clone());
            continue;
        };
        if arguments.contains_key(target) {
            return Err(MethodError::arguments(format!(
                "both {target} and #{target}"
            )));
        }
        let failed = || MethodError::new("invalidResultReference");
        let text = |key| value.get(key).and_then(Value::as_str).ok_or_else(failed);
        let (of, method, path) = (text("resultOf")?, text("name")?, text("path")?);
        let (found, result, _) = responses
            .iter()
            .find(|(_, _, id)| id == of)
            .ok_or_else(failed)?;
        let tokens: Vec<String> = match path.strip_prefix('/') {
            Some(rest) => rest
                .split('/')
                .map(|t| t.replace("~1", "/").replace("~0", "~"))
                .collect(),
            None if path.is_empty() => Vec::new(),
            None => return Err(failed()),
        };
        if found != method {
            return Err(failed());
        }
        let found = pointer(result, &tokens).ok_or_else(failed)?;
        *budget = budget
            .checked_sub(found.to_string().len())
            .ok_or_else(|| MethodError::new("requestTooLarge"))?;
        out.insert(target.to_owned(), found);
    }
    Ok(out)
}

/// The arguments of a method on an account: `accountId` is one the session sees, and
/// nothing but `known` besides.
pub(super) fn account_arguments<'a>(
    seen: &'a [Seen],
    arguments: &Map<String, Value>,
    known: &[&str],
) -> Result<&'a Seen, MethodError> {
    let account = arguments
        .get("accountId")
        .and_then(Value::as_str)
        .ok_or_else(|| MethodError::arguments("accountId is required"))?;
    let account: Option<AccountId> = account.parse().ok();
    let found = seen
        .iter()
        .find(|s| Some(s.scope.account) == account)
        .ok_or_else(|| MethodError::new("accountNotFound"))?;
    if let Some(unknown) = arguments
        .keys()
        .find(|k| *k != "accountId" && !known.contains(&k.as_str()))
    {
        return Err(MethodError::arguments(format!(
            "unknown argument {unknown}"
        )));
    }
    Ok(found)
}

/// Whether the session may do `action` in a shared mailbox, asked of the grant log
/// now; its own account needs no grant. A refusal says the account is unknown.
async fn permit(app: &App, who: &Bound, seen: &Seen, action: &str) -> Result<(), MethodError> {
    if !seen.read {
        return Err(MethodError::new("accountNotSupportedByMethod"));
    }
    let Some(node) = &seen.node else {
        return Ok(());
    };
    let target = Target::Node(node);
    if app
        .grants
        .allows(seen.scope.tenant, &who.asking(), action, &target)
        .await
    {
        Ok(())
    } else {
        Err(MethodError::new("accountNotFound"))
    }
}

/// [`permit`] for one message of the mailbox.
async fn permit_email(app: &App, who: &Bound, seen: &Seen, id: &str) -> bool {
    let Some(node) = &seen.node else {
        return seen.own;
    };
    let target = Target::Item {
        kind: "Email",
        id,
        containers: std::slice::from_ref(node),
    };
    app.grants
        .allows(seen.scope.tenant, &who.asking(), "Email.get", &target)
        .await
}

/// An argument that may be left out or null.
pub(super) fn optional<'a>(arguments: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    arguments.get(name).filter(|v| !v.is_null())
}

/// An argument that is a list of strings, if it is there.
pub(super) fn strings(
    arguments: &Map<String, Value>,
    name: &str,
) -> Result<Option<Vec<String>>, MethodError> {
    optional(arguments, name)
        .map(|v| {
            serde_json::from_value(v.clone())
                .map_err(|_| MethodError::arguments(format!("{name} must be a list of strings")))
        })
        .transpose()
}

/// The `properties` of a `/get`: all of `known` if left out; `id` always.
pub(super) fn properties(
    arguments: &Map<String, Value>,
    known: &[&'static str],
) -> Result<BTreeSet<&'static str>, MethodError> {
    let Some(asked) = strings(arguments, "properties")? else {
        return Ok(known.iter().copied().collect());
    };
    let mut out = BTreeSet::from(["id"]);
    for name in asked {
        let property = known
            .iter()
            .find(|k| **k == name)
            .ok_or_else(|| MethodError::arguments(format!("unknown property {name}")))?;
        out.insert(property);
    }
    Ok(out)
}

pub(super) fn only(object: Value, wanted: &BTreeSet<&str>) -> Value {
    let Value::Object(mut object) = object else {
        return object;
    };
    object.retain(|k, _| wanted.contains(k.as_str()));
    Value::Object(object)
}

async fn invoke(
    app: &App,
    who: &Bound,
    seen: &[Seen],
    using: &BTreeSet<String>,
    name: &str,
    arguments: Map<String, Value>,
) -> Result<Value, MethodError> {
    let needs = match name {
        "Core/echo" => CORE,
        "Mailbox/get" | "Email/query" | "Email/get" => SEALED,
        "Identity/get" | "EmailSubmission/get" | "EmailSubmission/set" => SUBMISSION,
        "FileNode/get" | "FileNode/set" | "FileVersion/get" => files::FILES,
        _ => return Err(MethodError::new("unknownMethod")),
    };
    if !using.contains(needs) {
        return Err(MethodError::new("unknownMethod"));
    }
    match name {
        "Core/echo" => Ok(Value::Object(arguments)),
        "Mailbox/get" => mailbox_get(app, who, seen, &arguments).await,
        "Email/query" => email_query(app, who, seen, &arguments).await,
        "FileNode/get" => files::get(app, who, &arguments).await,
        "FileNode/set" => files::set(app, who, &arguments).await,
        "FileVersion/get" => files::versions(app, who, &arguments).await,
        "Identity/get" => submission::identity_get(app, who, seen, &arguments).await,
        "EmailSubmission/get" => submission::get(app, who, seen, &arguments).await,
        "EmailSubmission/set" => submission::set(app, who, seen, &arguments).await,
        _ => email_get(app, who, seen, &arguments).await,
    }
}

fn mailbox(m: &Mailbox, rights: &Value, share_with: &Value) -> Value {
    let order = match m.role {
        Some(Role::Inbox) => 1,
        Some(Role::Drafts) => 2,
        Some(Role::Sent) => 3,
        Some(Role::Junk) => 4,
        Some(Role::Trash) => 5,
        None => 10,
    };
    json!({
        "id": m.id,
        "name": m.name,
        "parentId": m.parent_id,
        "role": m.role.map(Role::as_str),
        "sortOrder": order,
        "totalEmails": m.total_emails,
        "unreadEmails": m.unread_emails,
        // Every message is a thread of its own so far.
        "totalThreads": m.total_emails,
        "unreadThreads": m.unread_emails,
        "myRights": rights,
        "shareWith": share_with,
        "isSubscribed": true,
        "deliveryAddress": m.delivery_address,
    })
}

/// The account's change counter, as a JMAP state.
pub(super) async fn state(app: &App, scope: AccountScope) -> Result<String, MethodError> {
    Ok(app.store.account(scope).await?.modseq.to_string())
}

/// What the session may do in the account's mailboxes, and, for who may share a shared
/// one, who else may do what.
async fn rights_in(app: &App, who: &Bound, seen: &Seen) -> Result<(Value, Value), MethodError> {
    let Some(node) = &seen.node else {
        let read = mailbox_rights(|r| r == "Mailbox.mayReadItems");
        return Ok((read, Value::Null));
    };
    let held = app
        .grants
        .rights(seen.scope.tenant, &who.asking(), node)
        .await;
    let mine = mailbox_rights(|r| held.contains(r));
    if !held.contains("Mailbox.mayShare") {
        return Ok((mine, Value::Null));
    }
    let replica = app
        .grants
        .snapshot(seen.scope.tenant)
        .await
        .map_err(|e| MethodError::server(e.code()))?;
    let others: Map<String, Value> = replica
        .grants_on(node)
        .filter_map(|g| match &g.subject {
            Subject::Did { did } if *did != who.did => {
                Some((did.clone(), mailbox_rights(|r| g.rights.contains(r))))
            }
            _ => None,
        })
        .collect();
    Ok((mine, others.into()))
}

async fn mailbox_get(
    app: &App,
    who: &Bound,
    seen: &[Seen],
    arguments: &Map<String, Value>,
) -> Result<Value, MethodError> {
    let one = account_arguments(seen, arguments, &["ids", "properties"])?;
    permit(app, who, one, "Mailbox.get").await?;
    let account = one.scope.account;
    let wanted = properties(arguments, &MAILBOX_PROPERTIES)?;
    let ids = strings(arguments, "ids")?;
    if ids.as_ref().is_some_and(|ids| ids.len() > MAX_GET) {
        return Err(MethodError::new("requestTooLarge"));
    }
    // Read first: a change in between then shows as a newer state later.
    let state = state(app, one.scope).await?;
    let all = app.store.mailboxes(one.scope).await?;
    let (rights, share_with) = rights_in(app, who, one).await?;
    let mailbox = |m: &Mailbox| mailbox(m, &rights, &share_with);
    let mut list = Vec::new();
    let mut not_found = Vec::new();
    match ids {
        None => list = all.iter().map(|m| only(mailbox(m), &wanted)).collect(),
        Some(ids) => {
            for id in ids.into_iter().collect::<BTreeSet<_>>() {
                let wanted_id = id.parse::<MailboxId>().ok();
                match all.iter().find(|m| Some(m.id) == wanted_id) {
                    Some(m) => list.push(only(mailbox(m), &wanted)),
                    None => not_found.push(id),
                }
            }
        }
    }
    Ok(json!({"accountId": account, "state": state, "list": list, "notFound": not_found}))
}

/// The one filter there is: `{"inMailbox": id}`, or none. An id no mailbox can have
/// matches nothing.
fn filter(arguments: &Map<String, Value>) -> Result<Option<MailboxId>, MethodError> {
    let Some(filter) = optional(arguments, "filter") else {
        return Ok(None);
    };
    let object = filter
        .as_object()
        .ok_or_else(|| MethodError::arguments("filter must be an object"))?;
    if object.keys().any(|k| k != "inMailbox") {
        return Err(MethodError::new("unsupportedFilter"));
    }
    object
        .get("inMailbox")
        .map(|id| {
            id.as_str()
                .map(|id| id.parse().unwrap_or(MailboxId(0)))
                .ok_or_else(|| MethodError::arguments("inMailbox must be an id"))
        })
        .transpose()
}

/// The one order there is: newest first.
fn sort(arguments: &Map<String, Value>) -> Result<(), MethodError> {
    let Some(sort) = optional(arguments, "sort") else {
        return Ok(());
    };
    let comparators = sort
        .as_array()
        .ok_or_else(|| MethodError::arguments("sort must be a list"))?;
    let newest_first = |c: &Value| {
        c.get("property").and_then(Value::as_str) == Some("receivedAt")
            && c.get("isAscending") == Some(&Value::Bool(false))
    };
    if comparators.len() > 1 || !comparators.iter().all(newest_first) {
        return Err(MethodError::new("unsupportedSort"));
    }
    Ok(())
}

fn flag(arguments: &Map<String, Value>, name: &str) -> Result<bool, MethodError> {
    optional(arguments, name).map_or(Ok(false), |v| {
        v.as_bool()
            .ok_or_else(|| MethodError::arguments(format!("{name} must be a boolean")))
    })
}

async fn email_query(
    app: &App,
    who: &Bound,
    seen: &[Seen],
    arguments: &Map<String, Value>,
) -> Result<Value, MethodError> {
    let one = account_arguments(
        seen,
        arguments,
        &[
            "filter",
            "sort",
            "position",
            "anchor",
            "anchorOffset",
            "limit",
            "calculateTotal",
            "collapseThreads",
        ],
    )?;
    permit(app, who, one, "Email.query").await?;
    let account = one.scope.account;
    let mailbox = filter(arguments)?;
    sort(arguments)?;
    if optional(arguments, "anchor").is_some() {
        return Err(MethodError::arguments("anchor is not supported"));
    }
    // Every thread is one message, so collapsing changes nothing.
    flag(arguments, "collapseThreads")?;
    let total = flag(arguments, "calculateTotal")?;
    let position = optional(arguments, "position").map_or(Ok(0), |v| {
        v.as_i64()
            .filter(|p| (-MAX_INT..=MAX_INT).contains(p))
            .ok_or_else(|| MethodError::arguments("position must be an integer"))
    })?;
    let asked = optional(arguments, "limit")
        .map(|v| {
            v.as_u64()
                .ok_or_else(|| MethodError::arguments("limit must be an unsigned integer"))
        })
        .transpose()?;
    let limit = asked
        .and_then(|l| u32::try_from(l).ok())
        .map_or(MAX_QUERY, |l| l.min(MAX_QUERY));
    let page = app
        .store
        .message_page(one.scope, mailbox, position, limit)
        .await?;
    let mut response = json!({
        "accountId": account,
        "queryState": page.modseq.to_string(),
        "canCalculateChanges": false,
        "position": page.position,
        "ids": page.ids,
    });
    if let Some(object) = response.as_object_mut() {
        if total {
            object.insert("total".into(), page.total.into());
        }
        // Said when the server chose it.
        if asked != Some(u64::from(limit)) {
            object.insert("limit".into(), limit.into());
        }
    }
    Ok(response)
}

/// The `Email` object of a stored message, with the wraps for one device only.
fn email(record: &MessageRecord, wraps: &[ObjectWrap]) -> Value {
    let bytes = |b: &[u8]| BASE64URL_NOPAD.encode(b);
    let objects = [
        record.raw.object_id,
        record.summary.object_id,
        record.document.object_id,
    ];
    let wraps: Vec<Value> = wraps
        .iter()
        .filter(|w| objects.contains(&w.object_id))
        .map(|w| json!({"objectId": w.object_id, "wrap": bytes(&w.wrap)}))
        .collect();
    let set = |items: Vec<String>| -> Value {
        items
            .into_iter()
            .map(|i| (i, Value::Bool(true)))
            .collect::<Map<_, _>>()
            .into()
    };
    let mut email = json!({
        "id": record.id,
        "blobId": record.raw.blob_id.to_string(),
        "threadId": record.thread_id,
        "mailboxIds": set(record.mailbox_ids.iter().map(ToString::to_string).collect()),
        "keywords": set(record.keywords.clone()),
        "size": record.size,
        "receivedAt": DateTime::from_timestamp(record.received_at.div_euclid(1000)).to_rfc3339(),
        "deliveredTo": record.delivered_to,
        "auth": record.auth,
        "sealed": {
            "raw": {
                "objectId": record.raw.object_id,
                "size": record.raw.sealed_size,
            },
            "summary": {
                "objectId": record.summary.object_id,
                "data": bytes(&record.summary.sealed),
            },
            "document": {
                "objectId": record.document.object_id,
                "data": bytes(&record.document.sealed),
            },
            "wraps": wraps,
        },
    });
    // The inbound key the one wrap of each object is for.
    if let (Some(ring), Some(sealed)) = (
        record.ring,
        email.get_mut("sealed").and_then(Value::as_object_mut),
    ) {
        sealed.insert("ring".into(), json!(ring));
    }
    email
}

async fn email_get(
    app: &App,
    who: &Bound,
    seen: &[Seen],
    arguments: &Map<String, Value>,
) -> Result<Value, MethodError> {
    let one = account_arguments(seen, arguments, &["ids", "properties"])?;
    permit(app, who, one, "Mailbox.get").await?;
    let account = one.scope.account;
    let wanted = properties(arguments, &EMAIL_PROPERTIES)?;
    // Without ids it would be every message of the account.
    let ids = strings(arguments, "ids")?.ok_or_else(|| MethodError::new("requestTooLarge"))?;
    if ids.len() > MAX_GET {
        return Err(MethodError::new("requestTooLarge"));
    }
    let state = state(app, one.scope).await?;
    let mut records = Vec::new();
    let mut not_found = Vec::new();
    let mut asked = BTreeSet::new();
    for id in ids {
        if !asked.insert(id.clone()) {
            continue;
        }
        let record = match id.parse::<EmailId>() {
            Ok(id) => app.store.message(one.scope, id).await?,
            Err(_) => None,
        };
        match record {
            Some(record) if permit_email(app, who, one, &id).await => records.push(record),
            _ => not_found.push(id),
        }
    }
    let mut wraps: BTreeMap<_, Vec<ObjectWrap>> = BTreeMap::new();
    if wanted.contains("sealed") && !records.is_empty() {
        // A shared mailbox's objects have one wrap each, to its ring's inbound key,
        // which a reader derives from a share. A person's have one per device key.
        let mine: Option<Vec<KeyId>> = match one.node {
            Some(_) => None,
            None => Some(
                app.directory
                    .device_key_ids(one.scope, &who.device)
                    .await
                    .map_err(|e| MethodError::server(e.code()))?,
            ),
        };
        let objects: Vec<_> = records
            .iter()
            .flat_map(|r| [r.raw.object_id, r.summary.object_id, r.document.object_id])
            .collect();
        for wrap in app.store.wraps(one.scope, &objects, None).await? {
            if wrap
                .key_id()
                .is_ok_and(|id| mine.as_ref().is_none_or(|mine| mine.contains(&id)))
            {
                wraps.entry(wrap.object_id).or_default().push(wrap);
            }
        }
    }
    let list: Vec<Value> = records
        .iter()
        .map(|r| {
            let mine: Vec<ObjectWrap> =
                [r.raw.object_id, r.summary.object_id, r.document.object_id]
                    .iter()
                    .filter_map(|o| wraps.get(o))
                    .flatten()
                    .cloned()
                    .collect();
            only(email(r, &mine), &wanted)
        })
        .collect();
    Ok(json!({"accountId": account, "state": state, "list": list, "notFound": not_found}))
}

// ------------------------------------------------------------------ download

/// `GET /jmap/download/{accountId}/{blobId}/{name}`: the sealed raw object. Whatever
/// name and type are asked for, it is served as opaque bytes to be saved: the content
/// is ciphertext, and nothing from this origin should render what a URL says.
pub async fn download(
    State(app): State<App>,
    headers: HeaderMap,
    Path((account, blob, _name)): Path<(String, String, String)>,
) -> Result<Response, Problem> {
    let who = bound(&app, &headers).await?;
    let missing = || Problem::not_found("no such blob");
    let account: Option<AccountId> = account.parse().ok();
    let seen = accounts::all(&app, &who).await?;
    let one = seen
        .iter()
        .find(|s| s.read && Some(s.scope.account) == account)
        .ok_or_else(missing)?;
    let blob: BlobId = blob.parse().map_err(|_| missing())?;
    let record = app
        .store
        .message_by_blob(one.scope, blob)
        .await?
        .ok_or_else(missing)?;
    if !permit_email(&app, &who, one, &record.id.to_string()).await {
        return Err(missing());
    }
    let bytes = app
        .blobs
        .get(one.scope.tenant, record.raw.object_id)
        .await?;
    if BlobId::of(&bytes).ok() != Some(blob) {
        return Err(Problem::internal("corrupt_blob"));
    }
    let mut response = Response::new(Body::from(bytes));
    for (name, value) in [
        (header::CONTENT_TYPE, "application/octet-stream"),
        (header::CONTENT_DISPOSITION, "attachment"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        ),
        (header::CACHE_CONTROL, "private, no-store"),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_i_json_is_read() {
        assert_eq!(
            parse_json(br#"{"a":[1,2.5,null,true,"b"]}"#),
            Some(json!({"a": [1, 2.5, null, true, "b"]}))
        );
        for bad in [
            &br#"{"a":1,"a":2}"#[..],
            br#"[{"b":{"c":1,"c":1}}]"#,
            b"{} {}",
            b"{",
            b"\"\xff\"",
        ] {
            assert_eq!(parse_json(bad), None);
        }
        assert_eq!(parse_json("[".repeat(10_000).as_bytes()), None);
    }

    #[test]
    fn result_references_follow_pointers_and_stars() {
        let earlier = vec![(
            "Email/query".to_owned(),
            json!({"ids": ["a", "b"], "list": [{"x": ["1"]}, {"x": ["2", "3"]}], "a/b": 4}),
            "q".to_owned(),
        )];
        let call = |path: &str, name: &str| {
            let arguments = json!({"#ids": {"resultOf": "q", "name": name, "path": path}});
            let mut budget = MAX_REFERENCED;
            resolve(
                arguments.as_object().unwrap().clone(),
                &earlier,
                &mut budget,
            )
        };
        for (path, want) in [
            ("/ids", json!(["a", "b"])),
            ("/ids/1", json!("b")),
            ("/list/*/x", json!(["1", "2", "3"])),
            ("/a~1b", json!(4)),
        ] {
            assert_eq!(call(path, "Email/query").unwrap()["ids"], want, "{path}");
        }
        for (path, name) in [
            ("/missing", "Email/query"),
            ("/ids/01", "Email/query"),
            ("ids", "Email/query"),
            ("/ids", "Email/get"),
        ] {
            assert_eq!(
                call(path, name).unwrap_err().kind,
                "invalidResultReference",
                "{path} {name}"
            );
        }
        let both = json!({"ids": [], "#ids": {}});
        let mut budget = MAX_REFERENCED;
        let e = resolve(both.as_object().unwrap().clone(), &earlier, &mut budget).unwrap_err();
        assert_eq!(e.kind, "invalidArguments");
        let ids = json!({"#ids": {"resultOf": "q", "name": "Email/query", "path": "/ids"}});
        let mut budget = 9;
        let once = resolve(ids.as_object().unwrap().clone(), &earlier, &mut budget);
        assert!(once.is_ok() && budget == 0);
        let e = resolve(ids.as_object().unwrap().clone(), &earlier, &mut budget).unwrap_err();
        assert_eq!(e.kind, "requestTooLarge");
    }
}
