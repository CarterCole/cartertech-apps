//! Who holds a tenant's org keys (`docs/shared-mailboxes.md`, section 4, and the
//! owner's decision: the administrator chooses at tenant setup, and is warned).
//!
//! Today the server holds them, in trial custody. The choice for administrator-held keys
//! is recorded, bound to the org, and shown with its warning; it has no other effect
//! yet. Admin-held keys, passkey manage policies, the offline recovery key and
//! CarterTech's recovery share are not built.

use std::io::Write;
use std::sync::Arc;

use openworkplace_store::{CrossTenant, OrgRow, SharedStore};
use openworkplace_types::{AccountId, TenantId};

use crate::admin;
use crate::config::Env;
use crate::error::Error;
use crate::identity;

/// The two ways administrator-held org keys could be kept, and what each risks.
pub const RECOVERY_CHOICES: [(&str, &str); 2] = [
    (
        "admins_only",
        "Only your company's administrators will hold the organisation keys. CarterTech \
         cannot take over your sharing. If every administrator's passkey and the recovery key \
         are lost, sharing is stranded for good: nobody can add or remove members of shared \
         mailboxes.",
    ),
    (
        "cartertech_share",
        "CarterTech will also keep a recovery share of the organisation keys. Recovery is \
         easier, but it is a way into your company's sharing: with it, CarterTech could grant \
         itself rights to shared mailboxes and be given keys to new mail.",
    ),
];

/// What holds today, whatever was chosen.
pub const CUSTODY_NOTICE: &str = "Not in effect yet: this server holds the organisation keys \
    itself (trial custody), so whoever runs it can grant rights, and could grant itself keys \
    to new mail of shared mailboxes. It cannot open stored mail. Your choice is recorded for \
    the move to administrator-held keys, which this version cannot make.";

/// The warning of a choice, if it is one.
pub fn warning(choice: &str) -> Option<&'static str> {
    RECOVERY_CHOICES
        .iter()
        .find(|(value, _)| *value == choice)
        .map(|(_, warning)| *warning)
}

async fn org(env: &Env, tenant: TenantId) -> Result<(openworkplace_store::PgStore, OrgRow), Error> {
    let store = admin::store(env).await?;
    let row = store
        .tenant_org(tenant)
        .await?
        .ok_or(openworkplace_store::Error::NotFound("organisation"))?;
    if !identity::directory(env, Arc::new(store.clone()))?.is_own_org(&row) {
        return Err(openworkplace_mail::DirectoryError::Untrusted("organisation").into());
    }
    Ok((store, row))
}

fn describe(row: &OrgRow, out: &mut impl Write) -> Result<(), Error> {
    writeln!(out, "org: {}", row.org_did)?;
    writeln!(out, "custody: {}", row.custody)?;
    writeln!(out, "key recovery: {}", row.recovery)?;
    if let Some(warning) = warning(&row.recovery) {
        writeln!(out, "warning: {warning}")?;
    }
    writeln!(out, "{CUSTODY_NOTICE}")?;
    Ok(())
}

/// `org show`.
pub async fn show(env: &Env, tenant: TenantId, out: &mut impl Write) -> Result<(), Error> {
    let (_, row) = org(env, tenant).await?;
    describe(&row, out)
}

/// `org recovery`: record the choice, once its warning is accepted.
pub async fn recovery(
    env: &Env,
    tenant: TenantId,
    choice: &str,
    accepted: bool,
    out: &mut impl Write,
) -> Result<(), Error> {
    let warning = warning(choice)
        .ok_or_else(|| Error::Config("the choice is admins_only or cartertech_share".into()))?;
    if !accepted {
        writeln!(out, "warning: {warning}")?;
        writeln!(out, "{CUSTODY_NOTICE}")?;
        return Err(Error::Config(
            "nothing changed: run again with --accept-warning".into(),
        ));
    }
    let (store, row) = org(env, tenant).await?;
    let binding = identity::directory(env, Arc::new(store.clone()))?.org_binding(
        tenant,
        &row.org_did,
        &row.custody,
        choice,
    )?;
    store.set_org_recovery(tenant, choice, &binding).await?;
    describe(
        &OrgRow {
            recovery: choice.to_owned(),
            binding,
            ..row
        },
        out,
    )
}

/// `org admin`: list an account's identity as an administrator of its tenant.
pub async fn add_admin(env: &Env, account: AccountId, out: &mut impl Write) -> Result<(), Error> {
    let store = admin::store(env).await?;
    let scope = store.account_scope(account).await?;
    let directory = identity::directory(env, Arc::new(store.clone()))?;
    let did = directory.identity_keys(scope).await?.state.did;
    let tag = directory.admin_binding(scope.tenant, &did)?;
    store.add_admin(scope.tenant, &did, &tag).await?;
    writeln!(out, "{did} administers tenant {}", scope.tenant)?;
    Ok(())
}
