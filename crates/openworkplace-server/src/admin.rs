//! The administrator's commands. They write to the database that `serve` migrated.

use std::io::Write;
use std::sync::Arc;

use openworkplace_store::{PgStore, Store};
use openworkplace_types::{AccountId, EmailAddress, TenantId};

use crate::config::Env;
use crate::error::Error;
use crate::identity;

/// The store of a one-shot command.
pub async fn store(env: &Env) -> Result<PgStore, Error> {
    Ok(PgStore::connect(&env.database_url()?, 2).await?)
}

pub async fn create_tenant(env: &Env, out: &mut impl Write) -> Result<(), Error> {
    let tenant = store(env).await?.create_tenant().await?;
    writeln!(out, "{tenant}")?;
    Ok(())
}

pub async fn create_account(
    env: &Env,
    tenant: TenantId,
    out: &mut impl Write,
) -> Result<(), Error> {
    let account = store(env).await?.create_account(tenant).await?;
    writeln!(out, "{}", account.id)?;
    Ok(())
}

pub async fn add_address(
    env: &Env,
    account: AccountId,
    address: &EmailAddress,
    also_inbox: bool,
    out: &mut impl Write,
) -> Result<(), Error> {
    let store = Arc::new(store(env).await?);
    let mailbox = identity::directory(env, store)?
        .add_address(account, address, also_inbox)
        .await?;
    writeln!(out, "{}", mailbox.id)?;
    Ok(())
}
