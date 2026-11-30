//! Drafts (`docs/drafts.md`, `docs/web-api.md`, "Drafts"): the sealed records of one's
//! unsent messages and the sealed files attached to them. The server checks that what
//! arrives is wrapped to exactly the keys it should be, and reads none of it.

use std::collections::BTreeSet;

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use data_encoding::BASE64URL_NOPAD;
use openworkplace_store::{BlobStore, DraftSave, DraftStore, DraftWrapRow, Error as StoreError};
use openworkplace_types::ObjectId;
use openworkplace_types::drafts::{MAX_ATTACHMENT, MAX_ATTACHMENTS, MAX_DRAFTS, MAX_RECORD, QUOTA};
use openworkplace_types::files::check_header;
use openworkplace_types::vault::share::Access;
use serde::Deserialize;
use serde_json::{Value, json};

use super::files::{Wrapped, recipients, wraps};
use super::session::{Bound, bound};
use super::{App, Problem, same_origin};
use crate::web::limits::Class;

/// The largest body of a save: the record in base64url and every wrap.
pub const MAX_SAVE: usize = 2 << 20;

fn conflict(code: &'static str, detail: impl Into<String>) -> Problem {
    Problem::new(StatusCode::CONFLICT, code, detail)
}

fn changed() -> Problem {
    conflict("conflict", "the draft was saved or removed elsewhere")
}

fn missing() -> Problem {
    Problem::not_found("no such draft or attachment")
}

/// The session, if its device holds the account's own drafts.
async fn whole(app: &App, headers: &HeaderMap) -> Result<Bound, Problem> {
    let who = bound(app, headers).await?;
    if who.access != Access::All {
        return Err(Problem::forbidden(
            "device_scope",
            "this device's access scope does not include your drafts",
        ));
    }
    Ok(who)
}

/// `GET /api/drafts`: every draft, with the wraps for keys of the session's device.
pub async fn list(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Problem> {
    let who = whole(&app, &headers).await?;
    let mine: BTreeSet<[u8; 8]> = app
        .directory
        .device_key_ids(who.scope, &who.device)
        .await
        .map_err(|e| Problem::internal(e.code()))?
        .into_iter()
        .map(|k| k.0)
        .collect();
    let drafts: Vec<Value> = app
        .store
        .drafts(who.scope)
        .await?
        .into_iter()
        .map(|d| {
            let wraps: Vec<Value> = d
                .wraps
                .iter()
                .filter(|w| mine.contains(&w.key_id))
                .map(|w| json!({"objectId": w.object, "wrap": BASE64URL_NOPAD.encode(&w.wrap)}))
                .collect();
            let attachments: Vec<Value> = d
                .attachments
                .iter()
                .map(|(object, size)| json!({"objectId": object, "size": size}))
                .collect();
            json!({
                "id": d.id,
                "revision": d.revision,
                "saved": d.saved,
                "record": {"objectId": d.object, "data": BASE64URL_NOPAD.encode(&d.record)},
                "attachments": attachments,
                "wraps": wraps,
            })
        })
        .collect();
    Ok(Json(json!({"drafts": drafts})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Record {
    object_id: ObjectId,
    data: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    base: Option<u32>,
    record: Record,
    attachments: Vec<ObjectId>,
    wraps: Vec<Wrapped>,
}

/// `PUT /api/drafts/{id}`.
pub async fn save(
    State(app): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, Problem> {
    same_origin(&headers, &app.public)?;
    let who = whole(&app, &headers).await?;
    let id: ObjectId = id.parse().map_err(|_| missing())?;
    let asked: Save = serde_json::from_slice(&bytes)
        .map_err(|_| Problem::bad_request("expected {base, record, attachments, wraps}"))?;
    let record = BASE64URL_NOPAD
        .decode(asked.record.data.as_bytes())
        .map_err(|_| Problem::bad_request("the record is base64url"))?;
    if record.len() > MAX_RECORD {
        return Err(Problem::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            format!("a draft's record holds at most {MAX_RECORD} octets"),
        ));
    }
    check_header(&record, asked.record.object_id).map_err(|_| {
        Problem::bad_request("the record begins with the header of the object it names")
    })?;
    let attachments: BTreeSet<ObjectId> = asked.attachments.iter().copied().collect();
    if attachments.len() != asked.attachments.len()
        || attachments.len() > MAX_ATTACHMENTS
        || attachments.contains(&asked.record.object_id)
    {
        return Err(Problem::bad_request(format!(
            "at most {MAX_ATTACHMENTS} attachments, each once"
        )));
    }
    // What the draft has already is wrapped. A save in between fails on its revision.
    let had = app.store.draft_files(who.scope, id).await?;
    let mut objects: BTreeSet<ObjectId> = attachments
        .iter()
        .filter(|a| had.as_ref().is_none_or(|had| !had.contains(a)))
        .copied()
        .collect();
    objects.insert(asked.record.object_id);
    let to = recipients(&app, who.scope, None).await.map_err(|e| {
        if e.kind == "noRecipientKey" {
            conflict("no_recipient_key", "there is no key to seal a draft to")
        } else {
            Problem::internal("recipients")
        }
    })?;
    let rows = wraps(&asked.wraps, &objects, &to)
        .map_err(|e| {
            if e.kind == "recipientsChanged" {
                conflict(
                    "recipients_changed",
                    "wrap the record and each new attachment once to each current key",
                )
            } else {
                Problem::bad_request("not a key wrap")
            }
        })?
        .into_iter()
        .map(|w| DraftWrapRow {
            object: w.object,
            key_id: w.key_id,
            wrap: w.wrap,
        })
        .collect();
    let save = DraftSave {
        id,
        base: asked.base,
        object: asked.record.object_id,
        record,
        attachments,
        wraps: rows,
        guard: to.guard,
        at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX)),
        most: MAX_DRAFTS,
    };
    let revision = app
        .store
        .save_draft(who.scope, &save)
        .await
        .map_err(|e| match e {
            StoreError::StateChanged => changed(),
            StoreError::RecipientsChanged => conflict("recipients_changed", "the keys changed"),
            StoreError::ObjectGone => conflict(
                "attachment_gone",
                "an attachment was not uploaded, or was removed",
            ),
            StoreError::OverQuota => conflict(
                "too_many_drafts",
                format!("an account holds at most {MAX_DRAFTS} drafts"),
            ),
            StoreError::Invalid(_) => Problem::bad_request("the object id is in use"),
            e => e.into(),
        })?;
    Ok(Json(json!({"revision": revision})))
}

#[derive(Deserialize)]
pub struct Revision {
    revision: u32,
}

/// `DELETE /api/drafts/{id}?revision=n`. A draft that is gone already is done.
pub async fn delete(
    State(app): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(at): Query<Revision>,
) -> Result<Json<Value>, Problem> {
    same_origin(&headers, &app.public)?;
    let who = whole(&app, &headers).await?;
    let id: ObjectId = id.parse().map_err(|_| missing())?;
    if !app.store.delete_draft(who.scope, id, at.revision).await?
        && app
            .store
            .drafts(who.scope)
            .await?
            .iter()
            .any(|d| d.id == id)
    {
        return Err(changed());
    }
    Ok(Json(json!({})))
}

/// `PUT /api/drafts/attachments/{object}`: one whole sealed file.
pub async fn upload(
    State(app): State<App>,
    headers: HeaderMap,
    Path(content): Path<String>,
    body: Body,
) -> Result<Response, Problem> {
    same_origin(&headers, &app.public)?;
    let who = whole(&app, &headers).await?;
    app.count(Class::Upload, who.scope.account)?;
    let content: ObjectId = content.parse().map_err(|_| missing())?;
    let _slot = app.uploads.try_acquire().map_err(|_| {
        Problem::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_uploads",
            "too many uploads at once; try again",
        )
    })?;
    let bytes = to_bytes(body, MAX_ATTACHMENT).await.map_err(|_| {
        Problem::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            format!("an attachment holds at most {MAX_ATTACHMENT} sealed octets"),
        )
    })?;
    if check_header(&bytes, content).is_err() {
        return Err(Problem::bad_request(
            "an attachment begins with the header of the sealed object it is",
        ));
    }
    let blob = ObjectId::random().map_err(|_| Problem::internal("random"))?;
    let size = bytes.len() as u64;
    app.store
        .reserve_attachment(who.scope, content, blob, size, QUOTA)
        .await
        .map_err(|e| match e {
            StoreError::PartExists => conflict(
                "attachment_exists",
                "this attachment is held already; upload under a new object id",
            ),
            StoreError::OverQuota => Problem::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "over_quota",
                "your drafts' attachments take all the room there is for them",
            ),
            e => e.into(),
        })?;
    let written = match app.blobs.put(who.scope.tenant, blob, bytes.to_vec()).await {
        Ok(()) => app.store.attachment_written(who.scope, blob).await,
        Err(e) => Err(e),
    };
    if let Err(e) = written {
        app.store.drop_attachment(who.scope, blob).await?;
        return Err(e.into());
    }
    Ok((StatusCode::CREATED, Json(json!({"size": size}))).into_response())
}

/// `GET /api/drafts/attachments/{object}`.
pub async fn download(
    State(app): State<App>,
    headers: HeaderMap,
    Path(content): Path<String>,
) -> Result<Response, Problem> {
    let who = whole(&app, &headers).await?;
    let content: ObjectId = content.parse().map_err(|_| missing())?;
    let (blob, size) = app
        .store
        .attachment(who.scope, content)
        .await?
        .ok_or_else(missing)?;
    let bytes = app.blobs.get(who.scope.tenant, blob).await?;
    if bytes.len() as u64 != size {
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
