//! Files (`docs/files.md`, `docs/web-api.md`, "Files"): the vendor JMAP capability
//! over each account's tree, the parts of sealed content, and what makes a folder
//! shared. The server never sees a name or a byte of content: it keeps the tree, checks
//! that what arrives is wrapped to exactly the keys it should be, and asks the grant log
//! who may do what in a shared folder.

mod methods;
mod parts;
mod sharing;
mod tree;

use kith_core::grants::{NodeRef, Target};
use openworkplace_store::{CrossTenant, FileStore, FolderShare};
use openworkplace_types::files::{MAX_FILE, MAX_NAME, MAX_PART, MAX_PARTS};
use openworkplace_types::shared::mailbox_node;
use openworkplace_types::vault::share::Access;
use openworkplace_types::{AccountId, AccountScope};
use serde_json::{Map, Value, json};

use super::session::{self, Bound};
use super::{App, Problem};

pub use methods::{MAX_SET, get, set, versions};
pub(super) use methods::{Wrapped, recipients, wraps};
pub use parts::{MAX_CONCURRENT_PARTS, download, upload};
pub use sharing::{MAX_REWRAP, activate, keys, ring, share};

/// Files whose names and content only their readers' devices can read.
pub const FILES: &str = "https://apps.cartercole.net/ns/jmap/sealed/files";

/// Adding to a folder, which writing anything there takes.
const ADD: &str = "Email.import";
/// Removing from a folder, which putting something in the trash takes.
const REMOVE: &str = "Email.destroy";
/// Seeing a folder.
const SEE: &str = "Mailbox.get";

/// The most octets of parts one account holds.
const QUOTA: u64 = 10 << 30;
/// The most nodes of one account.
const MAX_NODES: usize = 5000;
/// The most versions of one file.
const MAX_VERSIONS: u32 = 1000;

/// One account of files, as a session sees it.
#[derive(Debug, Clone)]
pub struct View {
    /// The account the requests name: one's own, or a shared folder's container.
    pub scope: AccountScope,
    /// The account the files are in.
    pub owner: AccountScope,
    /// For a shared folder that is another's, the link.
    pub share: Option<FolderShare>,
}

impl View {
    /// The session's own files.
    pub fn own(&self) -> bool {
        self.share.is_none()
    }

    /// The `Mailbox` node of a shared folder's grants.
    pub fn node(&self) -> Option<NodeRef> {
        self.share.as_ref().map(|s| mailbox_node(s.container))
    }

    /// Whether the session may do `action` here now; its own files need no grant.
    pub async fn may(&self, app: &App, who: &Bound, action: &str) -> bool {
        let Some(node) = self.node() else {
            return true;
        };
        app.grants
            .allows(
                self.scope.tenant,
                &who.asking(),
                action,
                &Target::Node(&node),
            )
            .await
    }
}

/// The view of one account, if the session has it.
pub async fn view(app: &App, who: &Bound, account: AccountId) -> Result<Option<View>, Problem> {
    if account == who.scope.account {
        // A person's own files are in no container: a device limited to a list of
        // containers gets nothing of them.
        return Ok((who.access == Access::All).then_some(View {
            scope: who.scope,
            owner: who.scope,
            share: None,
        }));
    }
    let scope = match app.store.account_scope(account).await {
        Ok(scope) => scope,
        Err(openworkplace_store::Error::NotFound(_)) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let Some(share) = app.store.folder_share(scope.tenant, account).await? else {
        return Ok(None);
    };
    // An owner reads and writes it among their own files.
    if !share.active || share.owner == who.scope.account {
        return Ok(None);
    }
    let found = View {
        scope,
        owner: AccountScope {
            tenant: scope.tenant,
            account: share.owner,
        },
        share: Some(share),
    };
    Ok(found.may(app, who, SEE).await.then_some(found))
}

/// Every account of files the session sees.
pub async fn views(app: &App, who: &Bound) -> Result<Vec<View>, Problem> {
    let mut out = Vec::new();
    out.extend(view(app, who, who.scope.account).await?);
    for (_, node) in app.grants.naming(&who.did).await? {
        if node.kind != "Mailbox" {
            continue;
        }
        let Ok(account) = node.id.parse::<AccountId>() else {
            continue;
        };
        if account != who.scope.account {
            out.extend(view(app, who, account).await?);
        }
    }
    Ok(out)
}

/// Add the file accounts to the JMAP session resource.
pub async fn advertise(app: &App, who: &Bound, resource: &mut Value) -> Result<(), Problem> {
    let found = views(app, who).await?;
    if let Some(capabilities) = resource
        .get_mut("capabilities")
        .and_then(Value::as_object_mut)
    {
        capabilities.insert(
            FILES.into(),
            json!({
                "maxFileSize": MAX_FILE,
                "maxPartSize": MAX_PART,
                "maxParts": MAX_PARTS,
                "maxSizeFileNodeName": MAX_NAME,
                "maxNodes": MAX_NODES,
            }),
        );
    }
    for one in found {
        let id = one.scope.account.to_string();
        let mut mine = json!({"deviceId": who.device});
        let mut writable = true;
        let mut name = String::new();
        if let (Some(share), Some(node)) = (&one.share, one.node()) {
            writable = one.may(app, who, ADD).await;
            name = session::address(app, one.owner).await?.unwrap_or_default();
            if let Some(mine) = mine.as_object_mut() {
                mine.insert("node".into(), json!(node));
                mine.insert(
                    "org".into(),
                    json!(app.grants.org_of(one.scope.tenant).await?),
                );
                mine.insert("root".into(), json!(share.node));
                mine.insert("ownerDid".into(), json!(share.owner_did));
                mine.insert(
                    "keysStatus".into(),
                    super::shared::keys_status(app, one.scope, who)
                        .await?
                        .into(),
                );
            }
        }
        let own = one.own();
        let accounts = resource.get_mut("accounts").and_then(Value::as_object_mut);
        if let Some(accounts) = accounts {
            let account = accounts.entry(id.clone()).or_insert_with(|| {
                json!({
                    "name": name,
                    "isPersonal": own,
                    "isReadOnly": !writable,
                    "accountCapabilities": {},
                })
            });
            if own && let Some(account) = account.as_object_mut() {
                account.insert("isReadOnly".into(), false.into());
            }
            if let Some(capabilities) = account
                .get_mut("accountCapabilities")
                .and_then(Value::as_object_mut)
            {
                capabilities.insert(FILES.into(), mine);
            }
        }
        if own
            && let Some(primary) = resource
                .get_mut("primaryAccounts")
                .and_then(Value::as_object_mut)
        {
            primary.insert(FILES.into(), id.into());
        }
    }
    Ok(())
}

/// A JMAP method's arguments with nothing but `accountId` and `known`, and the view of
/// that account.
async fn account_view(
    app: &App,
    who: &Bound,
    arguments: &Map<String, Value>,
    known: &[&str],
) -> Result<View, super::jmap::MethodError> {
    use super::jmap::MethodError;
    let account = arguments
        .get("accountId")
        .and_then(Value::as_str)
        .ok_or_else(|| MethodError::arguments("accountId is required"))?;
    let found = match account.parse() {
        Ok(account) => view(app, who, account)
            .await
            .map_err(|_| MethodError::server("files"))?,
        Err(_) => None,
    };
    let found = found.ok_or_else(|| MethodError::new("accountNotFound"))?;
    if let Some(unknown) = arguments
        .keys()
        .find(|k| *k != "accountId" && !known.contains(&k.as_str()))
    {
        return Err(MethodError::arguments(format!(
            "unknown argument {unknown}"
        )));
    }
    Ok(found)
}
