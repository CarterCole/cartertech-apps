//! Requests to the app's own origin.

use serde_json::Value;

use super::glue;
use crate::api::Failure;

async fn send(method: &str, url: &str, body: Option<String>) -> Result<Vec<u8>, Failure> {
    let (status, body) = glue::request(method, url, body)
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
    json(&send("GET", url, None).await?)
}

/// A `GET` of bytes.
pub async fn download(url: &str) -> Result<Vec<u8>, Failure> {
    send("GET", url, None).await
}

/// A `POST` of JSON, or of nothing, answered by JSON.
pub async fn post(url: &str, body: Option<&Value>) -> Result<Value, Failure> {
    json(&send("POST", url, body.map(Value::to_string)).await?)
}
