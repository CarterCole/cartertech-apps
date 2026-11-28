//! The parts of sealed content: `PUT` and `GET /jmap/files/{account}/{object}/{part}`.
//! The server holds one part at a time, and only ever ciphertext.

use crate::web::limits::Class;
use axum::body::{Body, to_bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use openworkplace_store::{BlobStore, Error as StoreError, FileStore, NewPart};
use openworkplace_types::files::{MAX_PART, MAX_PARTS, check_header};
use openworkplace_types::{AccountId, ObjectId};
use serde_json::json;

use super::super::session::{Bound, bound};
use super::super::{App, Problem, same_origin};
use super::methods::Shown;
use super::tree::Tree;
use super::{ADD, QUOTA, View, view};

/// Parts read into memory at once.
pub const MAX_CONCURRENT_PARTS: usize = 4;

type Place = Path<(String, String, u32)>;

fn missing() -> Problem {
    Problem::not_found("no such part")
}

async fn place(
    app: &App,
    who: &Bound,
    account: &str,
    object: &str,
    idx: u32,
) -> Result<(View, ObjectId), Problem> {
    let account: AccountId = account.parse().map_err(|_| missing())?;
    let object: ObjectId = object.parse().map_err(|_| missing())?;
    if idx >= MAX_PARTS {
        return Err(missing());
    }
    let view = view(app, who, account).await?.ok_or_else(missing)?;
    Ok((view, object))
}

pub async fn upload(
    State(app): State<App>,
    headers: HeaderMap,
    Path((account, object, idx)): Place,
    body: Body,
) -> Result<Response, Problem> {
    same_origin(&headers, &app.public)?;
    let who = bound(&app, &headers).await?;
    app.count(Class::FilePart, who.scope.account)?;
    let (view, content) = place(&app, &who, &account, &object, idx).await?;
    if !view.may(&app, &who, ADD).await {
        return Err(Problem::forbidden(
            "forbidden",
            "you may not add to this folder",
        ));
    }
    let _slot = app.parts.try_acquire().map_err(|_| {
        Problem::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_uploads",
            "too many uploads at once; try again",
        )
    })?;
    let bytes = to_bytes(body, MAX_PART).await.map_err(|_| {
        Problem::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            format!("a part holds at most {MAX_PART} octets"),
        )
    })?;
    if bytes.is_empty() || (idx == 0 && check_header(&bytes, content).is_err()) {
        return Err(Problem::bad_request(
            "part 0 begins with the header of the sealed object it is of; no part is empty",
        ));
    }
    let blob = ObjectId::random().map_err(|_| Problem::internal("random"))?;
    let size = bytes.len() as u64;
    let part = NewPart {
        content,
        idx,
        object: blob,
        size,
        did: &who.did,
        device: &who.device,
    };
    app.store
        .reserve_part(view.owner, &part, QUOTA)
        .await
        .map_err(|e| match e {
            StoreError::PartExists => Problem::new(
                StatusCode::CONFLICT,
                "part_exists",
                "this part is held already; upload under a new object id",
            ),
            StoreError::OverQuota => Problem::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "over_quota",
                "the account's file storage is full",
            ),
            e => e.into(),
        })?;
    let written = match app.blobs.put(view.owner.tenant, blob, bytes.to_vec()).await {
        Ok(()) => app.store.part_written(view.owner, blob).await,
        Err(e) => Err(e),
    };
    if let Err(e) = written {
        app.store.drop_part(view.owner, blob).await?;
        return Err(e.into());
    }
    Ok((StatusCode::CREATED, Json(json!({"size": size}))).into_response())
}

pub async fn download(
    State(app): State<App>,
    headers: HeaderMap,
    Path((account, object, idx)): Place,
) -> Result<Response, Problem> {
    let who = bound(&app, &headers).await?;
    let (view, content) = place(&app, &who, &account, &object, idx).await?;
    let node = app
        .store
        .file_of_content(view.owner, content)
        .await?
        .ok_or_else(missing)?;
    let shown = Shown::read(&app, &who, &view)
        .await
        .map_err(|_| Problem::internal("files"))?;
    if !shown.sees(&Tree::new(&shown.rows), &view, node) {
        return Err(missing());
    }
    let part = app
        .store
        .file_part(view.owner, content, idx)
        .await?
        .ok_or_else(missing)?;
    let bytes = app.blobs.get(view.owner.tenant, part.object).await?;
    if bytes.len() as u64 != part.size {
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
