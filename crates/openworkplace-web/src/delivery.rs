//! What became of a message that was sent, in words (`docs/web-api.md`,
//! "`EmailSubmission/get`").

use crate::api::Submission;

/// Where one recipient, or a whole submission, stands. Worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// Refused.
    Failed,
    /// Not delivered in time.
    Expired,
    /// Set aside until an operator acts.
    Stuck,
    /// An attempt failed; another comes.
    Retrying,
    /// On its way.
    Sending,
    /// A state this client does not know.
    Unknown,
    /// Kept by the sandbox: not sent.
    Captured,
    /// Withdrawn.
    Canceled,
    /// Accepted by the next server.
    Relayed,
    /// In a mailbox on this server.
    Delivered,
}

impl State {
    /// The state of a recipient, from `sealedDelivery`.
    pub fn of(state: &str, attempts: u32) -> State {
        match state {
            "queued" | "leased" if attempts > 0 && state == "queued" => State::Retrying,
            "queued" | "leased" => State::Sending,
            "frozen" => State::Stuck,
            "delivered" => State::Delivered,
            "relayed" => State::Relayed,
            "captured" => State::Captured,
            "failed" => State::Failed,
            "expired" => State::Expired,
            "canceled" => State::Canceled,
            _ => State::Unknown,
        }
    }

    /// A word or two.
    pub fn label(self) -> &'static str {
        match self {
            State::Failed => "Failed",
            State::Expired => "Expired",
            State::Stuck => "Stuck",
            State::Retrying => "Retrying",
            State::Sending => "Sending",
            State::Unknown => "Unknown",
            State::Captured => "Captured",
            State::Canceled => "Canceled",
            State::Relayed => "Relayed",
            State::Delivered => "Delivered",
        }
    }

    /// What it means.
    pub fn meaning(self) -> &'static str {
        match self {
            State::Failed => "Refused. A bounce is in the Inbox.",
            State::Expired => "Not delivered in five days. A bounce is in the Inbox.",
            State::Stuck => "It will expire unless an operator acts.",
            State::Retrying => "An attempt failed; the server will try again.",
            State::Sending => "On its way.",
            State::Unknown => "The server reports a state this app does not know.",
            State::Captured => "Sandbox mode: not sent. Nothing left the server.",
            State::Canceled => "Withdrawn before it was sent.",
            State::Relayed => "Accepted by the next server.",
            State::Delivered => "Delivered to a mailbox on this server.",
        }
    }

    /// Whether it is bad news.
    pub fn bad(self) -> bool {
        matches!(self, State::Failed | State::Expired | State::Stuck)
    }
}

/// One recipient's line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The recipient.
    pub address: String,
    /// Where it stands.
    pub state: State,
    /// The server's reply.
    pub reply: String,
    /// When the next attempt is, RFC 3339.
    pub next_attempt: Option<String>,
    /// How often it was tried.
    pub attempts: u32,
    /// It went to the next server without encryption.
    pub cleartext: bool,
}

/// Every recipient of a submission.
pub fn lines(submission: &Submission) -> Vec<Line> {
    submission
        .sealed_delivery
        .iter()
        .map(|(address, d)| Line {
            address: address.clone(),
            state: State::of(&d.state, d.attempts),
            reply: submission
                .delivery_status
                .get(address)
                .map(|s| s.smtp_reply.clone())
                .unwrap_or_default(),
            next_attempt: d.next_attempt.clone(),
            attempts: d.attempts,
            cleartext: d.tls.as_deref() == Some("none"),
        })
        .collect()
}

/// The submission in one state: the worst of its recipients'.
pub fn overall(submission: &Submission) -> State {
    lines(submission)
        .iter()
        .map(|l| l.state)
        .min()
        .unwrap_or(State::Unknown)
}

/// Whether asking again soon may show something new: a recipient is on its way, or one
/// failed and its bounce is not filed yet.
pub fn unsettled(submission: &Submission) -> bool {
    lines(submission).iter().any(|l| {
        matches!(l.state, State::Sending | State::Retrying)
            || matches!(l.state, State::Failed | State::Expired)
                && submission.dsn_blob_ids.is_empty()
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn submission(states: &[(&str, &str, u32)], bounces: &[&str]) -> Submission {
        let delivery: serde_json::Map<_, _> = states
            .iter()
            .map(|(a, s, n)| {
                let tls = (*s == "relayed").then_some("none");
                (
                    (*a).to_owned(),
                    json!({"state": s, "attempts": n, "nextAttempt": null, "mx": null,
                        "tls": tls, "dkimSelectors": []}),
                )
            })
            .collect();
        serde_json::from_value(json!({
            "id": "s1", "emailId": "m1", "undoStatus": "final",
            "sendAt": "2026-11-27T10:00:00Z",
            "deliveryStatus": {"a@x.example": {"smtpReply": "250 ok", "delivered": "unknown"}},
            "sealedDelivery": delivery, "dsnBlobIds": bounces,
        }))
        .unwrap()
    }

    #[test]
    fn each_state_of_the_server_has_its_words() {
        for (state, attempts, want) in [
            ("queued", 0, State::Sending),
            ("queued", 2, State::Retrying),
            ("leased", 3, State::Sending),
            ("frozen", 3, State::Stuck),
            ("delivered", 1, State::Delivered),
            ("relayed", 1, State::Relayed),
            ("captured", 1, State::Captured),
            ("failed", 1, State::Failed),
            ("expired", 9, State::Expired),
            ("canceled", 0, State::Canceled),
            ("later", 0, State::Unknown),
        ] {
            assert_eq!(State::of(state, attempts), want, "{state}");
        }
        assert!(State::Captured.meaning().contains("not sent"));
    }

    #[test]
    fn a_submission_shows_its_worst_recipient() {
        let s = submission(
            &[("a@x.example", "captured", 1), ("b@x.example", "failed", 1)],
            &[],
        );
        assert_eq!(overall(&s), State::Failed);
        assert!(unsettled(&s), "the bounce is still to come");
        assert_eq!(lines(&s)[0].reply, "250 ok");
        let s = submission(&[("b@x.example", "failed", 1)], &["bafy"]);
        assert!(!unsettled(&s));
        let s = submission(
            &[
                ("a@x.example", "delivered", 1),
                ("b@x.example", "queued", 1),
            ],
            &[],
        );
        assert_eq!((overall(&s), unsettled(&s)), (State::Retrying, true));
        let s = submission(&[("a@x.example", "relayed", 1)], &[]);
        assert!(lines(&s)[0].cleartext && !unsettled(&s));
    }
}
