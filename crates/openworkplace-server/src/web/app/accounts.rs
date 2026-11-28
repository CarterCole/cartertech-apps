//! The accounts a session sees (`docs/web-api.md`, "Accounts"): its own, the shared
//! mailboxes its identity may read, and the accounts whose address it may send as.
//! Which of the others they are is for the grant logs to say, and each method asks them
//! again for what it does.

use std::collections::BTreeMap;

use kith_core::grants::NodeRef;
use openworkplace_outbound::Delegate;
use openworkplace_store::{SharedStore, Store};
use openworkplace_types::shared::mailbox_node;
use openworkplace_types::vault::share::Access;
use openworkplace_types::{AccountId, AccountScope};

use super::session::Bound;
use super::{App, Problem, shared};

/// One account, as this session sees it.
#[derive(Debug, Clone)]
pub struct Seen {
    pub scope: AccountScope,
    /// The `Mailbox` node of a shared mailbox, which its mail is read by.
    pub node: Option<NodeRef>,
    /// The session's own account.
    pub own: bool,
    /// Its mail may be read.
    pub read: bool,
    /// Something may be sent from it.
    pub send: bool,
}

/// How the session submits from an account that is not its own.
pub fn delegate(who: &Bound) -> Delegate {
    Delegate {
        account: who.scope,
        asking: who.asking(),
    }
}

/// Every account the session may do anything with.
pub async fn all(app: &App, who: &Bound) -> Result<Vec<Seen>, Problem> {
    let mut found: BTreeMap<AccountId, Seen> = BTreeMap::new();
    // A person's own mail is in no container: a device limited to a list of containers
    // gets nothing of it.
    if who.access == Access::All {
        found.insert(
            who.scope.account,
            Seen {
                scope: who.scope,
                node: None,
                own: true,
                read: true,
                send: app.outbound.is_some(),
            },
        );
    }
    for scope in shared::readable(app, who).await? {
        // Shared folders are accounts of files, not of mail.
        if scope.account != who.scope.account && app.store.account(scope).await?.shared {
            found.insert(
                scope.account,
                Seen {
                    scope,
                    node: Some(mailbox_node(scope.account)),
                    own: false,
                    read: true,
                    send: false,
                },
            );
        }
    }
    if let Some(outbound) = &app.outbound {
        let mut identities = Vec::new();
        for (tenant, node) in app.grants.naming(&who.did).await? {
            if node.kind == "Identity"
                && let Some(row) = app.store.identity_node(tenant, &node.id).await?
                && row.account != who.scope.account
            {
                identities.push(AccountScope {
                    tenant,
                    account: row.account,
                });
            }
        }
        for scope in identities {
            let may = outbound
                .delegated_identities(scope, &delegate(who))
                .await
                .map_err(|_| Problem::internal("identities"))?;
            if may.is_empty() {
                continue;
            }
            let shared = app.store.account(scope).await?.shared;
            found
                .entry(scope.account)
                .or_insert_with(|| Seen {
                    scope,
                    node: shared.then(|| mailbox_node(scope.account)),
                    own: false,
                    read: false,
                    send: false,
                })
                .send = true;
        }
    }
    Ok(found.into_values().collect())
}
