//! The server's answers (`docs/web-api.md`), as far as the client reads them.

use std::collections::BTreeMap;

use data_encoding::BASE64URL_NOPAD;
use openworkplace_types::meta::{ObjectWrap, RingEpoch};
use openworkplace_types::{AccountId, BlobId, ObjectId};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// RFC 8620.
pub const CORE: &str = "urn:ietf:params:jmap:core";
/// Mail whose content only the account's devices can read.
pub const SEALED: &str = "https://apps.cartercole.net/ns/jmap/sealed";
/// Sending a message made in the client.
pub const SUBMISSION: &str = "https://apps.cartercole.net/ns/jmap/sealed/submission";
/// The most messages one page of the list asks for.
pub const PAGE: usize = 50;

/// Why a request gave no usable answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    /// The server, or the hub, refused.
    #[error("{detail} ({status} {code})")]
    Refused {
        /// The HTTP status.
        status: u16,
        /// The stable code.
        code: String,
        /// For people.
        detail: String,
    },
    /// No answer arrived.
    #[error("the server could not be reached ({0})")]
    Network(String),
    /// The answer does not have the documented shape.
    #[error("the server's answer was not understood ({0})")]
    Answer(&'static str),
}

impl Failure {
    /// The refusal in a response that is not a success: problem details from the app,
    /// or an OAuth-style error from the hub.
    pub fn refused(status: u16, body: &[u8]) -> Failure {
        let value: Value = serde_json::from_slice(body).unwrap_or_default();
        let text = |names: [&str; 2]| {
            names
                .iter()
                .find_map(|n| value.get(n).and_then(Value::as_str))
                .map(str::to_owned)
        };
        Failure::Refused {
            status,
            code: text(["code", "error"]).unwrap_or_else(|| "unknown".to_owned()),
            detail: text(["detail", "error_description"])
                .unwrap_or_else(|| "the request was refused".to_owned()),
        }
    }

    /// The stable code of a refusal.
    pub fn code(&self) -> Option<&str> {
        match self {
            Failure::Refused { code, .. } => Some(code),
            _ => None,
        }
    }

    /// The HTTP status of a refusal.
    pub fn status(&self) -> Option<u16> {
        match self {
            Failure::Refused { status, .. } => Some(*status),
            _ => None,
        }
    }
}

/// A value of the expected shape, out of a JSON value.
pub fn shape<T: DeserializeOwned>(value: Value, what: &'static str) -> Result<T, Failure> {
    serde_json::from_value(value).map_err(|_| Failure::Answer(what))
}

/// `GET /api/session`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// The account.
    pub account_id: AccountId,
    /// The signed-in identity.
    pub did: String,
    /// The first delivery address.
    pub address: Option<String>,
    /// The device the session is bound to.
    pub device_id: Option<String>,
    /// Whether the server is in trial mode.
    pub trial: bool,
}

/// What of the JMAP session resource the client uses.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JmapSession {
    /// Where method calls go.
    pub api_url: String,
    /// The blob download URI template.
    pub download_url: String,
    /// The upload URI template.
    #[serde(default)]
    pub upload_url: String,
    /// The accounts, with what each may do.
    #[serde(default)]
    pub accounts: Value,
    /// The server's capabilities.
    #[serde(default)]
    pub capabilities: Value,
}

/// What the server says about sending.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sending {
    /// `sandbox`, `relay` or `direct`.
    pub mail_mode: String,
    /// The most recipients of one message.
    pub max_recipients: usize,
    /// The largest upload in octets.
    #[serde(skip)]
    pub max_size: usize,
}

impl JmapSession {
    /// Refuse a resource that would send requests, and the session cookie's authority,
    /// anywhere but `origin`.
    pub fn check(self, origin: &str) -> Result<Self, Failure> {
        let own = format!("{origin}/");
        let upload = self.upload_url.is_empty() || self.upload_url.starts_with(&own);
        if self.api_url.starts_with(&own) && self.download_url.starts_with(&own) && upload {
            Ok(self)
        } else {
            Err(Failure::Answer("a URL of another origin"))
        }
    }

    /// How `account` may send, if the server offers it.
    pub fn sending(&self, account: AccountId) -> Option<Sending> {
        let own = self.accounts.get(account.to_string())?;
        let offered = own.get("accountCapabilities")?.get(SUBMISSION)?;
        let mut sending: Sending = serde_json::from_value(offered.clone()).ok()?;
        let max = self
            .capabilities
            .get(CORE)?
            .get("maxSizeUpload")?
            .as_u64()?;
        sending.max_size = usize::try_from(max).ok()?;
        (!self.upload_url.is_empty()).then_some(sending)
    }

    /// Where a message to be submitted is uploaded.
    pub fn upload(&self, account: AccountId) -> String {
        self.upload_url.replace("{accountId}", &account.to_string())
    }

    /// Where the sealed raw object of a message is downloaded.
    pub fn download(&self, account: AccountId, blob: &BlobId) -> String {
        self.download_url
            .replace("{accountId}", &account.to_string())
            .replace("{blobId}", &blob.to_string())
            .replace("{name}", "message.sealed")
            .replace("{type}", "application%2Foctet-stream")
    }
}

/// An account the session may read or send from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// Its id.
    pub id: AccountId,
    /// Its address.
    pub name: String,
    /// The session's own.
    pub own: bool,
    /// Its mail may be read.
    pub read: bool,
    /// The organisation of a shared mailbox.
    pub org: Option<String>,
    /// For a shared mailbox, what this device has of its keys: `ok`, `waiting` or
    /// `lost`.
    pub keys_status: Option<String>,
    /// How it sends, if something may be sent from it.
    pub sending: Option<Sending>,
}

impl Account {
    /// Whether it is a shared mailbox this device reads.
    pub fn shared(&self) -> bool {
        self.read && !self.own
    }
}

impl JmapSession {
    /// Every account: one's own first, then by address.
    pub fn listed(&self) -> Vec<Account> {
        let Some(accounts) = self.accounts.as_object() else {
            return Vec::new();
        };
        let mut out: Vec<Account> = accounts
            .iter()
            .filter_map(|(id, value)| {
                let id: AccountId = id.parse().ok()?;
                let sealed = value.get("accountCapabilities").and_then(|c| c.get(SEALED));
                let text = |name: &str| {
                    sealed
                        .and_then(|s| s.get(name))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                };
                Some(Account {
                    id,
                    name: value.get("name").and_then(Value::as_str)?.to_owned(),
                    own: value.get("isPersonal").and_then(Value::as_bool) == Some(true),
                    read: sealed.is_some(),
                    org: text("org"),
                    keys_status: text("keysStatus"),
                    sending: self.sending(id),
                })
            })
            .collect();
        out.sort_by(|a, b| (!a.own, &a.name, a.id).cmp(&(!b.own, &b.name, b.id)));
        out
    }
}

/// A mailbox, as `Mailbox/get` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mailbox {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The mailbox it is in.
    pub parent_id: Option<String>,
    /// The JMAP role.
    pub role: Option<String>,
    /// Where it sorts.
    pub sort_order: u32,
    /// Emails in it.
    pub total_emails: u64,
}

/// Sender authentication results.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Auth {
    /// SPF.
    pub spf: String,
    /// DKIM.
    pub dkim: String,
    /// DMARC.
    pub dmarc: String,
}

/// The sealed raw object, downloaded apart.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawRef {
    /// The id in its header.
    pub object_id: ObjectId,
}

/// A sealed object that comes with the email.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Inline {
    /// The id in its header.
    pub object_id: ObjectId,
    /// The bytes, base64url.
    pub data: String,
}

/// A content key wrapped to one of this device's receive keys.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireWrap {
    /// The object.
    pub object_id: ObjectId,
    /// The wrap, base64url.
    pub wrap: String,
}

/// The `sealed` property.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Sealed {
    /// The raw message.
    pub raw: RawRef,
    /// The list row.
    pub summary: Inline,
    /// The parsed message.
    pub document: Inline,
    /// This device's wraps.
    pub wraps: Vec<WireWrap>,
    /// In a shared mailbox, the key the mail was sealed to.
    #[serde(default)]
    pub ring: Option<RingEpoch>,
}

/// An email, as `Email/get` gives it: only what the server can read, and the sealed
/// content.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Email {
    /// Its id.
    pub id: String,
    /// The content address of the sealed raw object.
    pub blob_id: BlobId,
    /// RFC 3339.
    pub received_at: String,
    /// The envelope recipient.
    pub delivered_to: String,
    /// Sender authentication.
    pub auth: Auth,
    /// The sealed content.
    pub sealed: Sealed,
}

/// Encode a base64url field.
pub fn base64url(bytes: &[u8]) -> String {
    BASE64URL_NOPAD.encode(bytes)
}

/// Decode a base64url field.
pub fn bytes(text: &str) -> Result<Vec<u8>, Failure> {
    BASE64URL_NOPAD
        .decode(text.as_bytes())
        .map_err(|_| Failure::Answer("base64url"))
}

impl Email {
    /// The wraps, decoded.
    pub fn wraps(&self) -> Result<Vec<ObjectWrap>, Failure> {
        self.sealed
            .wraps
            .iter()
            .map(|w| {
                Ok(ObjectWrap {
                    object_id: w.object_id,
                    wrap: bytes(&w.wrap)?.into(),
                })
            })
            .collect()
    }
}

/// The mailboxes in the order they are listed, each with whether it is inside another:
/// by sort order and name, and the children of one right after it.
pub fn ordered(mut all: Vec<Mailbox>) -> Vec<(Mailbox, bool)> {
    all.sort_by(|a, b| (a.sort_order, &a.name).cmp(&(b.sort_order, &b.name)));
    let known: Vec<String> = all.iter().map(|m| m.id.clone()).collect();
    let (inner, top): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|m| m.parent_id.as_ref().is_some_and(|p| known.contains(p)));
    let mut out = Vec::new();
    for parent in top {
        let id = parent.id.clone();
        out.push((parent, false));
        // One level: deeper ones are listed after every top mailbox.
        out.extend(
            inner
                .iter()
                .filter(|m| m.parent_id.as_ref() == Some(&id))
                .map(|m| (m.clone(), true)),
        );
    }
    for m in inner {
        if out.iter().all(|(listed, _)| listed.id != m.id) {
            out.push((m, true));
        }
    }
    out
}

/// A JMAP request of `calls`.
pub fn jmap_request(calls: Value) -> Value {
    json!({"using": [CORE, SEALED], "methodCalls": calls})
}

/// `Mailbox/get` of every mailbox, as call `m`.
pub fn mailbox_call(account: AccountId) -> Value {
    json!(["Mailbox/get", {"accountId": account, "ids": null}, "m"])
}

/// A page of a mailbox, newest first, from `position`: calls `q` and `g`.
pub fn list_calls(account: AccountId, mailbox: &str, position: usize) -> [Value; 2] {
    [
        json!(["Email/query", {
            "accountId": account,
            "filter": {"inMailbox": mailbox},
            "sort": [{"property": "receivedAt", "isAscending": false}],
            "position": position, "limit": PAGE, "calculateTotal": true,
        }, "q"]),
        json!(["Email/get", {
            "accountId": account,
            "#ids": {"resultOf": "q", "name": "Email/query", "path": "/ids"},
        }, "g"]),
    ]
}

/// An address to send from: as `Identity/get` gives it, and, once listed as a choice
/// ([`crate::team::senders`]), which account it sends from and how.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    /// Its id; as a choice, the account, the identity and the way of sending.
    pub id: String,
    /// The address.
    pub email: String,
    /// The ways another account's address may be sent as.
    #[serde(default)]
    pub sealed_rights: Vec<String>,
    /// The account it sends from.
    #[serde(skip)]
    pub account: Option<AccountId>,
    /// The id the server knows it by.
    #[serde(skip)]
    pub jmap_id: String,
    /// When sending on its behalf, the person's own address, for `Sender`.
    #[serde(skip)]
    pub sender: Option<String>,
}

/// One recipient in `deliveryStatus`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryStatus {
    /// What was answered.
    pub smtp_reply: String,
}

/// One recipient in `sealedDelivery`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    /// The server's state.
    pub state: String,
    /// Attempts made.
    pub attempts: u32,
    /// When the next one is.
    pub next_attempt: Option<String>,
    /// `none`, `unverified`, `verified` or null.
    pub tls: Option<String>,
}

/// A submission, as `EmailSubmission/get` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Submission {
    /// Its id.
    pub id: String,
    /// The Sent copy.
    pub email_id: String,
    /// By recipient.
    pub delivery_status: BTreeMap<String, DeliveryStatus>,
    /// By recipient.
    pub sealed_delivery: BTreeMap<String, Delivery>,
    /// The blob ids of the bounces about it.
    pub dsn_blob_ids: Vec<String>,
}

/// A JMAP request of `calls` that may send.
pub fn submission_request(calls: Value) -> Value {
    json!({"using": [CORE, SEALED, SUBMISSION], "methodCalls": calls})
}

/// `Identity/get` of every identity, as call `id`.
pub fn identity_call(account: AccountId, id: &str) -> Value {
    json!(["Identity/get", {"accountId": account, "ids": null}, id])
}

/// `EmailSubmission/get` of the newest submissions, as call `id`.
pub fn submissions_call(account: AccountId, id: &str) -> Value {
    json!(["EmailSubmission/get", {"accountId": account, "ids": null}, id])
}

/// The `list` of the response to call `id`.
pub fn list<T: DeserializeOwned>(
    answer: &Value,
    id: &str,
    method: &str,
    what: &'static str,
) -> Result<Vec<T>, Failure> {
    let arguments = response(answer, id, method)?;
    shape(arguments.get("list").cloned().unwrap_or_default(), what)
}

/// `EmailSubmission/set` creating one submission of an upload, as call `s`.
pub fn submit_call(
    account: AccountId,
    identity: &str,
    blob: &str,
    draft: Option<(ObjectId, u32)>,
) -> Value {
    let mut create = json!({"identityId": identity, "blobId": blob});
    // The saved draft goes with the message.
    if let (Some((id, revision)), Some(create)) = (draft, create.as_object_mut()) {
        create.insert(
            "sealedDraft".into(),
            json!({"id": id, "revision": revision}),
        );
    }
    json!(["EmailSubmission/set", {
        "accountId": account,
        "create": {"c": create},
    }, "s"])
}

/// Why a submission was not created (a SetError).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SetError {
    /// The kind.
    #[serde(rename = "type")]
    pub kind: String,
    /// For people.
    #[serde(default)]
    pub description: String,
    /// The properties at fault.
    #[serde(default)]
    pub properties: Vec<String>,
}

impl SetError {
    /// The upload is gone: it expired, or a submission already used it.
    pub fn upload_gone(&self) -> bool {
        self.kind == "invalidProperties" && self.properties.iter().any(|p| p == "blobId")
    }
}

/// Whether the submission of call `s` was created, or why not.
pub fn submitted(answer: &Value) -> Result<Result<(), SetError>, Failure> {
    let arguments = response(answer, "s", "EmailSubmission/set")?;
    let of = |name: &str| arguments.get(name).and_then(|m| m.get("c")).cloned();
    if of("created").is_some() {
        return Ok(Ok(()));
    }
    let refused = of("notCreated").ok_or(Failure::Answer("neither created nor refused"))?;
    shape(refused, "a refusal").map(Err)
}

/// The arguments of the response to call `id`, which must be of `method`.
pub fn response(answer: &Value, id: &str, method: &str) -> Result<Value, Failure> {
    let found = answer
        .get("methodResponses")
        .and_then(Value::as_array)
        .and_then(|all| {
            all.iter()
                .find(|r| r.get(2).and_then(Value::as_str) == Some(id))
        })
        .ok_or(Failure::Answer("a method response is missing"))?;
    let arguments = found.get(1).cloned().unwrap_or_default();
    if found.get(0).and_then(Value::as_str) == Some(method) {
        return Ok(arguments);
    }
    let kind = arguments.get("type").and_then(Value::as_str);
    Err(Failure::Refused {
        status: 200,
        code: kind.unwrap_or("unknown").to_owned(),
        detail: format!("{method} failed"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_of_the_app_and_of_the_hub_keep_their_codes() {
        let app = Failure::refused(
            403,
            br#"{"type":"about:blank","code":"csrf","detail":"no"}"#,
        );
        assert_eq!((app.status(), app.code()), (Some(403), Some("csrf")));
        let hub = Failure::refused(409, br#"{"error":"conflict","error_description":"taken"}"#);
        assert_eq!(hub.code(), Some("conflict"));
        assert!(hub.to_string().contains("taken"));
        assert_eq!(Failure::refused(502, b"<html>").code(), Some("unknown"));
    }

    #[test]
    fn urls_of_another_origin_are_refused() {
        let session = |api: &str, download: &str| JmapSession {
            api_url: api.into(),
            download_url: download.into(),
            upload_url: String::new(),
            accounts: Value::Null,
            capabilities: Value::Null,
        };
        let own = "http://localhost:8080";
        let good = session(
            "http://localhost:8080/jmap/api",
            "http://localhost:8080/jmap/download/{accountId}/{blobId}/{name}?type={type}",
        )
        .check(own)
        .unwrap();
        let blob = BlobId::of(b"x").unwrap();
        let url = good.download(AccountId([0; 16]), &blob);
        assert!(
            url.contains(&blob.to_string()) && !url.contains('{'),
            "{url}"
        );
        for bad in [
            "https://evil.example/jmap/api",
            "http://localhost:8080.evil.example/x",
        ] {
            assert!(session(bad, bad).check(own).is_err(), "{bad}");
        }
    }

    #[test]
    fn mailboxes_are_listed_under_their_parents() {
        let mailbox = |id: &str, parent: Option<&str>, order| Mailbox {
            id: id.into(),
            name: id.into(),
            parent_id: parent.map(str::to_owned),
            role: None,
            sort_order: order,
            total_emails: 0,
        };
        let listed = ordered(vec![
            mailbox("child", Some("addresses"), 1),
            mailbox("deep", Some("child"), 1),
            mailbox("trash", None, 5),
            mailbox("addresses", None, 10),
            mailbox("inbox", None, 1),
        ]);
        let listed: Vec<_> = listed.iter().map(|(m, i)| (m.id.as_str(), *i)).collect();
        assert_eq!(
            listed,
            [
                ("inbox", false),
                ("trash", false),
                ("addresses", false),
                ("child", true),
                ("deep", true),
            ]
        );
    }

    #[test]
    fn sending_is_offered_as_the_session_says_and_only_to_this_origin() {
        let account = AccountId([1; 16]);
        let session = |upload: &str| -> JmapSession {
            serde_json::from_value(json!({
                "apiUrl": "http://localhost:8080/jmap/api",
                "downloadUrl": "http://localhost:8080/jmap/download/{blobId}",
                "uploadUrl": upload,
                "capabilities": {CORE: {"maxSizeUpload": 1000}},
                "accounts": {account.to_string(): {"accountCapabilities": {SUBMISSION: {
                    "mailMode": "sandbox", "maxRecipients": 100, "maxDelayedSend": 0}}}},
            }))
            .unwrap()
        };
        let own = "http://localhost:8080";
        let good = session("http://localhost:8080/jmap/upload/{accountId}/");
        let good = good.check(own).unwrap();
        let sending = good.sending(account).unwrap();
        assert_eq!(
            (sending.mail_mode.as_str(), sending.max_size),
            ("sandbox", 1000)
        );
        assert!(good.upload(account).ends_with(&format!("{account}/")));
        assert_eq!(good.sending(AccountId([2; 16])), None);
        assert!(session("https://evil.example/u").check(own).is_err());
    }

    #[test]
    fn a_submission_is_created_or_refused() {
        let answer = |arguments: Value| json!({"methodResponses": [["EmailSubmission/set", arguments, "s"]]});
        let created = answer(json!({"created": {"c": {"id": "s1"}}, "notCreated": null}));
        assert_eq!(submitted(&created), Ok(Ok(())));
        let refused = answer(json!({"created": null, "notCreated": {"c": {
            "type": "invalidProperties", "properties": ["blobId"], "description": "gone"}}}));
        assert!(submitted(&refused).unwrap().unwrap_err().upload_gone());
        let limited = answer(json!({"notCreated": {"c": {"type": "rateLimit"}}}));
        assert!(!submitted(&limited).unwrap().unwrap_err().upload_gone());
        assert!(submitted(&answer(json!({}))).is_err());
        let failed = json!({"methodResponses": [["error", {"type": "serverFail"}, "s"]]});
        assert!(submitted(&failed).is_err());
    }

    #[test]
    fn a_method_error_is_a_refusal() {
        let answer = json!({"methodResponses": [
            ["error", {"type": "serverFail"}, "q"],
            ["Email/get", {"list": []}, "g"],
        ]});
        assert!(response(&answer, "g", "Email/get").is_ok());
        let e = response(&answer, "q", "Email/query").unwrap_err();
        assert_eq!(e.code(), Some("serverFail"));
        assert!(response(&answer, "x", "Email/get").is_err());
    }
}
