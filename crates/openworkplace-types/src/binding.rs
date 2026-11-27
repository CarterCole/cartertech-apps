//! Binding a web session to a device (`docs/web-api.md`, "Binding the session to the
//! device"). The client builds the message itself and signs nothing the server merely
//! hands it.

use crate::ids::AccountId;

/// What a device signs to bind a session to itself. `nonce` is the string as received.
pub fn message(origin: &str, account: AccountId, did: &str, device: &str, nonce: &str) -> String {
    format!(
        "openworkplace device binding v1\norigin: {origin}\naccount: {account}\ndid: {did}\n\
         device: {device}\nnonce: {nonce}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_has_the_documented_lines_and_no_trailing_newline() {
        let account = AccountId([0; 16]);
        assert_eq!(
            message("http://localhost:8080", account, "did:kith:a", "dev_1", "n"),
            format!(
                "openworkplace device binding v1\norigin: http://localhost:8080\n\
                 account: {account}\ndid: did:kith:a\ndevice: dev_1\nnonce: n"
            )
        );
    }
}
