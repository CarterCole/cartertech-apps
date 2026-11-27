//! Shared mailboxes and sending for others, as the client decides them: what the server
//! says (`docs/web-api.md`, "Shared mailboxes and send-as"), which shares this browser
//! accepts, which keys open a shared message, whom to send from, and how a refusal is
//! explained. What is signed and sealed is `openworkplace_types::sharing`.

use std::collections::BTreeMap;

use openworkplace_types::AccountId;
use openworkplace_types::grants::{NodeRef, Replica};
use openworkplace_types::shared::mailbox_node;
use openworkplace_types::sharing::{self, Granted, Keyring, Past, Published, Reach};
use openworkplace_types::vault::ExchangeKey;
use openworkplace_types::vault::share::{Access, DeviceScope, History, Party, ShareCheck};
use serde::Deserialize;

use kith_core::kel::KeyState;

use crate::api::{self, Email, Failure, Identity};
use crate::mail::Unreadable;

/// The longest history choice that is not everything, in days.
const DAY: i64 = 24 * 60 * 60;

// ------------------------------------------------------------------ the answers

/// `GET /api/org`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgStatus {
    /// The tenant's organisation, if it has one.
    pub org: Option<OrgInfo>,
    /// The person administers it.
    pub is_admin: bool,
    /// They may make it.
    pub may_create: bool,
    /// Who holds its keys today.
    pub custody_notice: String,
    /// The choices at setup, each with its warning.
    pub choices: Vec<Choice>,
}

/// The tenant's organisation.
#[derive(Debug, Clone, Deserialize)]
pub struct OrgInfo {
    /// Its identity.
    pub did: String,
    /// The warning of the choice made.
    pub warning: Option<String>,
}

/// One choice of key recovery.
#[derive(Debug, Clone, Deserialize)]
pub struct Choice {
    /// What is sent.
    pub value: String,
    /// What the person is warned of.
    pub warning: String,
}

/// `GET /api/shared/{a}/state`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailboxState {
    /// The account.
    pub account_id: AccountId,
    /// Its address.
    pub address: Option<String>,
    /// Whose sharing log decides.
    pub org: String,
    /// Its keys, once the first ring is published.
    pub ring: Option<RingState>,
    /// The published inbound keys.
    #[serde(default)]
    pub inbound: Vec<Published>,
    /// The devices that hold a share of the current lineage.
    #[serde(default)]
    pub current_key_holders: Vec<Holder>,
    /// `ok`, `waiting` or `lost`, for this device.
    pub keys_status: String,
    /// The server says this session may share the mailbox.
    #[serde(default)]
    pub steward: bool,
}

/// A mailbox's current key.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RingState {
    /// The lineage.
    pub lineage: u32,
    /// The epoch.
    pub epoch: u64,
    /// A new lineage is due, and mail waits.
    pub rekey_due: bool,
    /// Why.
    pub reason: Option<String>,
}

/// A device holding a key.
#[derive(Debug, Clone, Deserialize)]
pub struct Holder {
    /// Its identity.
    pub did: String,
}

impl MailboxState {
    /// How many people hold the current key.
    pub fn holders(&self) -> usize {
        self.current_key_holders
            .iter()
            .map(|h| &h.did)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }
}

/// `GET /api/shares/pending`.
#[derive(Debug, Clone, Deserialize)]
pub struct PendingList {
    /// What waits.
    pub pending: Vec<PendingItem>,
    /// The keys of the people named.
    #[serde(default)]
    pub identities: BTreeMap<String, sharing::Person>,
}

/// A device without the current key, or a mailbox that needs a new one.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingItem {
    /// The mailbox.
    pub account_id: AccountId,
    /// A new key is due instead.
    #[serde(default)]
    pub rekey_due: bool,
    /// Whose device.
    #[serde(default)]
    pub did: String,
    /// Which.
    #[serde(default)]
    pub device: String,
    /// It is the person's own.
    #[serde(default)]
    pub own: bool,
}

/// `GET /api/shares`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shares {
    /// Those sealed to this device.
    pub shares: Vec<ListedShare>,
    /// This device's scope record, if it has one.
    #[serde(default)]
    pub device_scope: Option<DeviceScope>,
}

/// One of them.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedShare {
    /// Its number, to refuse it by.
    pub n: i64,
    /// The mailbox.
    pub account_id: AccountId,
    /// Whose sharing log names the stewards.
    pub org: String,
    /// The lineage.
    pub lineage: u32,
    /// The sealed share, base64url.
    pub share: String,
    /// Who sealed it.
    pub uploader: Party,
    /// The uploading device's scope record.
    #[serde(default)]
    pub uploader_scope: Option<DeviceScope>,
}

// ------------------------------------------------------------------ keys

/// What shares are checked against.
pub struct Checking<'a> {
    /// This identity.
    pub did: &'a str,
    /// This device.
    pub device: &'a str,
    /// Its receive keys.
    pub receive: &'a [ExchangeKey],
    /// The followed sharing logs, by organisation.
    pub logs: &'a BTreeMap<String, Replica>,
    /// The verified key states of this identity and of the sharers.
    pub people: &'a BTreeMap<String, KeyState>,
    /// The time.
    pub now: i64,
}

/// A share this browser would not take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedShare {
    /// Its number.
    pub n: i64,
    /// The mailbox.
    pub account: AccountId,
    /// Why.
    pub why: String,
}

/// Whether a device of `owner` with this scope record may read `node`, as the access
/// Kith's share check takes.
fn access(
    replica: &Replica,
    node: &NodeRef,
    owner: &KeyState,
    device: &str,
    record: Option<&DeviceScope>,
    now: i64,
) -> Access {
    let records: Vec<DeviceScope> = record.cloned().into_iter().collect();
    let held = sharing::access_of(owner, device, &records, now);
    if replica.device_allows(&held, &openworkplace_types::grants::Target::Node(node)) {
        Access::All
    } else {
        Access::Only(Default::default())
    }
}

/// Accept every new share, oldest lineage first. A share is refused only on what was
/// verified; one whose log or sharer could not be read is left for later.
pub fn accept_shares(
    held: &mut Keyring,
    listed: &Shares,
    with: &Checking<'_>,
) -> Vec<RefusedShare> {
    let mut order: Vec<&ListedShare> = listed.shares.iter().collect();
    order.sort_by_key(|s| (s.lineage, s.n));
    let mut refused = Vec::new();
    for share in order {
        let mut refuse = |why: String| {
            refused.push(RefusedShare {
                n: share.n,
                account: share.account_id,
                why,
            });
        };
        let Ok(bytes) = api::bytes(&share.share) else {
            refuse("it is not base64url".to_owned());
            continue;
        };
        if held.accepted(&bytes) {
            continue;
        }
        let (Some(replica), Some(sharer), Some(me)) = (
            with.logs.get(&share.org),
            with.people.get(&share.uploader.did),
            with.people.get(with.did),
        ) else {
            continue;
        };
        // A mailbox stays in the organisation it was first seen in.
        let account = share.account_id.to_string();
        if held.orgs.get(&account).is_some_and(|org| *org != share.org) {
            refuse("it names another organisation than this mailbox's".to_owned());
            continue;
        }
        let node = mailbox_node(share.account_id);
        let stewards = sharing::stewards(replica, &node, with.now);
        let signer_access = access(
            replica,
            &node,
            sharer,
            &share.uploader.device,
            share.uploader_scope.as_ref(),
            with.now,
        );
        let recipient_access = access(
            replica,
            &node,
            me,
            with.device,
            listed.device_scope.as_ref(),
            with.now,
        );
        let check = ShareCheck {
            did: with.did,
            device: with.device,
            sharer,
            // The server holds a sharer to the history it was given; a recipient has
            // no record of it.
            signer_history: History::ALL,
            signer_access: &signer_access,
            recipient_access: &recipient_access,
            stewards: &stewards,
            now: with.now,
        };
        match held.accept(share.account_id, &bytes, with.receive, &check) {
            Ok(()) => {
                held.orgs.insert(account, share.org.clone());
            }
            Err(e) => refuse(e.to_string()),
        }
    }
    refused
}

/// The keys that may open a listed email: a person's own receive keys, or the inbound
/// key of the epoch a shared mailbox's mail was sealed to.
pub fn mail_keys(
    account: AccountId,
    own: &[ExchangeKey],
    held: &Keyring,
    email: &Email,
) -> Result<Vec<ExchangeKey>, Unreadable> {
    let Some(ring) = email.sealed.ring else {
        return Ok(own.to_vec());
    };
    let account = account.to_string();
    match held.reach(&account, ring.lineage, ring.epoch) {
        Reach::Open => held
            .inbound_key(&account, ring.lineage, ring.epoch)
            .map(|k| vec![k])
            .ok_or(Unreadable::Waiting),
        Reach::Before => Err(Unreadable::BeforeAccess),
        Reach::Waiting => Err(Unreadable::Waiting),
    }
}

// ------------------------------------------------------------------ choices

/// The history offered when someone is given keys: the value of the field and what it
/// says.
pub const HISTORY: [(&str, &str); 5] = [
    ("none", "None: only mail from now on"),
    ("7", "Recent: the last 7 days"),
    ("30", "Recent: the last 30 days"),
    ("90", "Recent: the last 90 days"),
    ("all", "All of it"),
];

/// The choice of that value, at `now`.
pub fn past(value: &str, now: i64) -> Past {
    match value {
        "all" => Past::Everything,
        days => days
            .parse::<i64>()
            .ok()
            .filter(|d| *d > 0)
            .map_or(Past::Nothing, |d| {
                Past::Since(now.saturating_sub(d.saturating_mul(DAY)))
            }),
    }
}

/// The ways of sending as a mailbox: the value of the field and what it says.
pub const SENDING: [(&str, &str); 4] = [
    ("none", "May not send as this address"),
    ("as", "Send as: only the address shows"),
    ("behalf", "Send on behalf: their own address shows too"),
    ("both", "Either way"),
];

/// The rights of that choice.
pub fn send_rights(value: &str) -> Vec<String> {
    let wanted: &[&str] = match value {
        "as" => &[sharing::SEND_AS],
        "behalf" => &[sharing::SEND_ON_BEHALF],
        "both" => &[sharing::SEND_AS, sharing::SEND_ON_BEHALF],
        _ => &[],
    };
    wanted.iter().map(|r| (*r).to_owned()).collect()
}

/// The choice that these rights are.
pub fn send_value(rights: Option<&Granted>) -> &'static str {
    let has = |right: &str| rights.is_some_and(|g| g.rights.contains(right));
    match (has(sharing::SEND_AS), has(sharing::SEND_ON_BEHALF)) {
        (true, true) => "both",
        (true, false) => "as",
        (false, true) => "behalf",
        (false, false) => "none",
    }
}

/// What a grant on a mailbox lets someone do, in a word.
pub fn role_name(granted: &Granted) -> &'static str {
    if granted.rights.contains(sharing::SHARE) {
        "Manager"
    } else if granted.rights.contains("Mailbox.mayAddItems") {
        "Editor"
    } else {
        "Viewer"
    }
}

/// What this device has of a mailbox's keys, for the person.
pub fn keys_text(status: &str) -> Option<&'static str> {
    match status {
        "ok" => None,
        "lost" => Some(
            "No device of anyone holds this mailbox's key any more, so its earlier mail \
             cannot be read by anyone. A manager can start a new key for new mail.",
        ),
        _ => Some(
            "This browser has no key for this mailbox yet. A manager, or another browser \
             of yours, has to send it one (Shared mailboxes, then Devices waiting for \
             keys).",
        ),
    }
}

/// Why a new key is due, for the person.
pub fn due_text(reason: Option<&str>) -> &'static str {
    match reason {
        Some("revoked") => "Someone's access was removed or ended",
        Some("device") => "A device that held the key was removed or limited",
        _ => "The key has to be replaced",
    }
}

// ------------------------------------------------------------------ sending

/// The addresses to send from, from what `Identity/get` answered for each account: the
/// person's own first, then for every other account one choice for each way granted.
pub fn senders(
    own_address: &str,
    mut accounts: Vec<(AccountId, bool, Vec<Identity>)>,
) -> Vec<Identity> {
    accounts.sort_by_key(|(_, own, _)| !*own);
    let mut out = Vec::new();
    for (account, own, identities) in accounts {
        for identity in identities {
            let choice = |way: &str, sender: Option<&str>| Identity {
                id: format!("{account}/{}/{way}", identity.id),
                jmap_id: identity.id.clone(),
                account: Some(account),
                sender: sender.map(str::to_owned),
                ..identity.clone()
            };
            if own {
                out.push(choice("own", None));
                continue;
            }
            let has = |right: &str| identity.sealed_rights.iter().any(|r| r == right);
            if has("maySendAs") {
                out.push(choice("as", None));
            }
            if has("maySendOnBehalf") {
                out.push(choice("behalf", Some(own_address)));
            }
        }
    }
    out
}

/// The addresses that count as oneself when answering mail of `current`: one's own and
/// that mailbox's. Another address one may send as is somebody to reply to, from
/// anywhere else.
pub fn answering_as(all: &[Identity], own: AccountId, current: AccountId) -> Vec<Identity> {
    all.iter()
        .filter(|i| i.account == Some(own) || i.account == Some(current))
        .cloned()
        .collect()
}

/// What a choice of sender says.
pub fn sender_label(identity: &Identity) -> String {
    let way = identity.id.rsplit('/').next();
    match (way, &identity.sender) {
        (Some("behalf"), Some(own)) => {
            format!("{} (on behalf: shows {own} too)", identity.email)
        }
        (Some("as"), _) => format!("{} (send as)", identity.email),
        _ => identity.email.clone(),
    }
}

// ------------------------------------------------------------------ refusals

/// A refusal of the sharing routes, for the person.
pub fn explain(failure: &Failure) -> String {
    let Failure::Refused { code, detail, .. } = failure else {
        return failure.to_string();
    };
    let said = match code.as_str() {
        "forbidden" => return format!("You are not permitted to do this: {detail}."),
        "device_scope" => "This browser's access is limited and does not include this.",
        "conflict" => "It changed meanwhile. Reload this page and try again.",
        "share_exists" => "These keys were sent already. Reload this page.",
        "rekey_required" => "A new key is due first: replace the key, then try again.",
        "stale_grants" => {
            "The sharing log could not be confirmed just now, so nothing is decided. Try \
             again in a moment."
        }
        "no_org" => "Create the organisation first.",
        "address_taken" => "That address is already in use.",
        "domain_not_allowed" => "Your organisation may not use addresses on that domain.",
        "rate_limited" => "Too many changes in the last hour. Try again later.",
        "not_found" => "There is no such person or mailbox, or you have no access to it.",
        _ => return failure.to_string(),
    };
    said.to_owned()
}

/// The grants of readers of a mailbox, leaving out `without`.
pub fn readers(replica: &Replica, account: AccountId, without: &[&str], now: i64) -> Vec<Granted> {
    sharing::grants_on(replica, &mailbox_node(account), now)
        .into_iter()
        .filter(|g| g.rights.contains(sharing::READ) && !without.contains(&g.did.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn senders_list_ones_own_first_and_each_way_granted() {
        let identity = |id: &str, email: &str, rights: &[&str]| -> Identity {
            serde_json::from_value(json!({"id": id, "email": email, "sealedRights": rights}))
                .unwrap()
        };
        let (own, other) = (AccountId([1; 16]), AccountId([2; 16]));
        let listed = senders(
            "me@example.com",
            vec![
                (
                    other,
                    false,
                    vec![
                        identity(
                            "i9",
                            "support@example.com",
                            &["maySendAs", "maySendOnBehalf"],
                        ),
                        identity("i8", "none@example.com", &[]),
                    ],
                ),
                (
                    own,
                    true,
                    vec![identity("i1", "me@example.com", &["maySendAs"])],
                ),
            ],
        );
        let labels: Vec<_> = listed.iter().map(sender_label).collect();
        assert_eq!(
            labels,
            [
                "me@example.com",
                "support@example.com (send as)",
                "support@example.com (on behalf: shows me@example.com too)",
            ]
        );
        assert_eq!(listed[0].account, Some(own));
        assert_eq!(listed[1].jmap_id, "i9");
        assert_eq!(listed[1].sender, None);
        assert_eq!(listed[2].sender.as_deref(), Some("me@example.com"));
        assert_ne!(listed[1].id, listed[2].id);
        // In one's own mail the shared address is somebody else; in its mailbox, oneself.
        assert_eq!(answering_as(&listed, own, own), listed[..1]);
        assert_eq!(answering_as(&listed, own, other), listed);
    }

    #[test]
    fn choices_become_history_and_rights() {
        assert_eq!(past("none", 100), Past::Nothing);
        assert_eq!(past("all", 100), Past::Everything);
        assert_eq!(past("7", 1_000_000), Past::Since(1_000_000 - 7 * DAY));
        assert_eq!(past("-1", 100), Past::Nothing);
        for (value, _) in SENDING {
            let granted = Granted {
                did: "d".into(),
                rights: send_rights(value).into_iter().collect(),
                role: None,
                version: "v".into(),
            };
            assert_eq!(send_value(Some(&granted)), value);
        }
    }

    #[test]
    fn refusals_are_explained() {
        let refused = |code: &str| {
            explain(&Failure::Refused {
                status: 409,
                code: code.into(),
                detail: "why".into(),
            })
        };
        assert!(refused("forbidden").contains("why"));
        assert!(refused("rekey_required").contains("replace the key"));
        assert!(refused("other").contains("other"));
    }
}
