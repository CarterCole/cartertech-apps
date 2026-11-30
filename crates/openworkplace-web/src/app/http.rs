//! Requests to the app's own origin.

use serde_json::Value;

use super::glue;
use crate::api::Failure;

const JSON: &str = "application/json";

async fn send(
    method: &str,
    url: &str,
    body: Option<String>,
    content_type: &str,
) -> Result<Vec<u8>, Failure> {
    let (status, body) = glue::request(method, url, body, content_type)
        .await
        .map_err(Failure::Network)?;
    if (200..300).contains(&status) {
        Ok(body)
    } else {
        Err(Failure::refused(status, &body))
    }
}

fn json(bytes: &[u8]) -> Result<Value, Failure> {
    serde_json::from_slice(bytes).map_err(|_| Failure::Answer("not JSON"))
}

/// A `GET` of JSON.
pub async fn get(url: &str) -> Result<Value, Failure> {
    json(&send("GET", url, None, JSON).await?)
}

/// A `GET` of bytes.
pub async fn download(url: &str) -> Result<Vec<u8>, Failure> {
    send("GET", url, None, JSON).await
}

/// A `POST` of JSON, or of nothing, answered by JSON.
pub async fn post(url: &str, body: Option<&Value>) -> Result<Value, Failure> {
    json(&send("POST", url, body.map(Value::to_string), JSON).await?)
}

/// Upload a message to be submitted: the blob id the server gives it.
pub async fn upload_message(url: &str, message: &str) -> Result<String, Failure> {
    let answer = send("POST", url, Some(message.to_owned()), "message/rfc822").await?;
    json(&answer)?
        .get("blobId")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(Failure::Answer("an upload without a blobId"))
}

/// A `PUT` of JSON, answered by JSON.
pub async fn put(url: &str, body: &Value) -> Result<Value, Failure> {
    json(&send("PUT", url, Some(body.to_string()), JSON).await?)
}

/// A `DELETE`.
pub async fn delete(url: &str) -> Result<(), Failure> {
    send("DELETE", url, None, JSON).await.map(|_| ())
}

/// Upload one part of a sealed file, or an attachment of a draft.
pub async fn put_part(url: &str, bytes: &[u8]) -> Result<(), Failure> {
    let (status, body) = glue::put_bytes(url, bytes)
        .await
        .map_err(Failure::Network)?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(Failure::refused(status, &body))
    }
}
