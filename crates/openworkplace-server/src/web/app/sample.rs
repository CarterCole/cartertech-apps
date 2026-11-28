//! The trial's sample message: something to read, with the remote content that reading
//! it must not load. It goes through the same ingest path as mail from SMTP.

use std::net::{IpAddr, Ipv4Addr};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Json;
use mail_parser::DateTime;
use openworkplace_mail::{DirectoryError, Envelope};
use openworkplace_types::vault::share::Access;
use openworkplace_types::{EmailAddress, ObjectId};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::session::{self, bound};
use super::{App, Problem, same_origin};
use crate::web::limits::Class;

/// A domain nobody hosts and no resolver answers for.
const SENDER: &str = "newsletter@sample.example";

/// A message to `to` with a tracking pixel and a remote image, both on hosts under
/// `.example`, which does not resolve.
fn message(to: &EmailAddress, id: &str, now: i64) -> String {
    let date = DateTime::from_timestamp(now).to_rfc822();
    let boundary = format!("ow-sample-{id}");
    [
        &format!("From: Sample Newsletter <{SENDER}>"),
        &format!("To: <{to}>"),
        "Subject: Welcome to OpenWorkplace (sample)",
        &format!("Date: {date}"),
        &format!("Message-ID: <{id}@sample.example>"),
        "MIME-Version: 1.0",
        &format!("Content-Type: multipart/alternative; boundary=\"{boundary}\""),
        "",
        &format!("--{boundary}"),
        "Content-Type: text/plain; charset=us-ascii",
        "",
        "This is a sample message. It was sealed to your devices before it was stored.",
        "Its images are remote and are not loaded.",
        &format!("--{boundary}"),
        "Content-Type: text/html; charset=us-ascii",
        "",
        "<h1>Welcome to OpenWorkplace</h1>",
        "<p>This is a sample message. It was sealed to your devices before it was stored.</p>",
        "<p><img src=\"https://images.sample.example/banner.png\" alt=\"A remote banner\" \
         width=\"600\" height=\"200\"></p>",
        "<p>Opening this must tell the sender nothing.</p>",
        &format!(
            "<img src=\"https://pixel.tracker.example/o/{id}.gif\" width=\"1\" height=\"1\" alt=\"\">"
        ),
        &format!("--{boundary}--"),
        "",
    ]
    .join("\r\n")
}

/// `POST /api/trial/sample`: deliver the sample to the signed-in account.
pub async fn deliver(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Problem> {
    same_origin(&headers, &app.public)?;
    let who = bound(&app, &headers).await?;
    if app.trial.is_none() {
        return Err(Problem::not_found("this server is not in trial mode"));
    }
    app.count(Class::Sample, who.scope.account)?;
    if who.access != Access::All {
        return Err(Problem::forbidden(
            "device_scope",
            "this device's access scope does not include the person's own mail",
        ));
    }
    let address: EmailAddress = session::address(&app, who.scope)
        .await?
        .and_then(|a| a.parse().ok())
        .ok_or_else(|| {
            Problem::new(
                StatusCode::CONFLICT,
                "no_address",
                "the account has no delivery address",
            )
        })?;
    // Said apart from other failures, as it is the one a person can act on.
    app.directory.refresh(who.scope).await?;
    if let Err(e) = app.directory.recipients(who.scope).await {
        return Err(match e {
            DirectoryError::NoRecipient => Problem::new(
                StatusCode::CONFLICT,
                "no_recipient_key",
                "no device of the account has a valid receive key yet",
            ),
            e => e.into(),
        });
    }
    let id = ObjectId::random()
        .map_err(|_| Problem::internal("random"))?
        .to_string();
    let now = session::unix_time().ok_or_else(|| Problem::internal("clock"))?;
    let envelope = Envelope {
        client_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
        helo: "localhost".into(),
        mail_from: Some(SENDER.into()),
        recipients: vec![address.clone()],
        tls: None,
    };
    let message = Zeroizing::new(message(&address, &id, now).into_bytes());
    let receipt = app
        .samples
        .receive(&envelope, message)
        .await
        .map_err(|reply| {
            tracing::error!(
                code = reply.code,
                status = reply.status,
                "the sample message was not accepted"
            );
            Problem::internal("delivery")
        })?;
    let (_, email) = receipt
        .emails
        .iter()
        .find(|(account, _)| *account == who.scope.account)
        .ok_or_else(|| Problem::internal("delivery"))?;
    Ok(Json(json!({"emailId": email})))
}
