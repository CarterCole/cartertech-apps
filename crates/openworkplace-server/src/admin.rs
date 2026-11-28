//! The administrator's commands. Like `serve`, they connect as the restricted runtime
//! role, to a database that `migrate` prepared: only `migrate` uses the owner role.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use data_encoding::BASE64URL_NOPAD;
use openworkplace_store::{CrossTenant, PgStore, Store};
use openworkplace_types::{AccountId, AccountScope, EmailAddress, TenantId};
use sha2::{Digest, Sha256};

use crate::config::Env;
use crate::error::Error;
use crate::identity;

/// The store of a one-shot command, refused if its role could cross tenants.
pub async fn store(env: &Env) -> Result<PgStore, Error> {
    let store = PgStore::connect(&env.database_url()?, 2).await?;
    store.verify_isolation().await?;
    Ok(store)
}

/// The store, and whose the account is that the administrator named.
pub async fn account_store(
    env: &Env,
    account: AccountId,
) -> Result<(PgStore, AccountScope), Error> {
    let store = store(env).await?;
    let scope = store.account_scope(account).await?;
    Ok((store, scope))
}

/// Bring the schema up to date, as its owner, and grant the runtime role its privileges.
pub async fn migrate(env: &Env, out: &mut impl Write) -> Result<(), Error> {
    let owner = env.database_owner_url()?;
    let role = match env.runtime_role() {
        Some(role) => role.to_owned(),
        // Ask the database who the application's URL connects as.
        None => {
            let runtime = PgStore::connect(&env.database_url()?, 1).await?;
            let role = runtime.role().await?;
            runtime.close().await;
            role
        }
    };
    openworkplace_store::migrate(&owner, &role).await?;
    writeln!(
        out,
        "the schema is up to date; privileges granted to {role}"
    )?;
    Ok(())
}

/// What an invitation's code is known by.
pub fn invitation_hash(code: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"openworkplace invitation v1\0");
    hash.update(code.as_bytes());
    hash.finalize().into()
}

/// Make an invitation to sign up that works once, for `days` days, and print its link.
pub async fn create_invitation(env: &Env, days: u16, out: &mut impl Write) -> Result<(), Error> {
    let public = env.public_url()?;
    let mut code = [0; 32];
    getrandom::getrandom(&mut code)
        .map_err(|_| Error::Types(openworkplace_types::Error::Random))?;
    let code = BASE64URL_NOPAD.encode(&code);
    let lifetime = Duration::from_secs(u64::from(days) * 24 * 60 * 60);
    store(env)
        .await?
        .add_invitation(&invitation_hash(&code), lifetime)
        .await?;
    writeln!(out, "{}/invite/{code}", public.origin())?;
    Ok(())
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
    let (store, scope) = account_store(env, account).await?;
    let mailbox = identity::directory(env, Arc::new(store))?
        .add_address(scope, address, also_inbox)
        .await?;
    writeln!(out, "{}", mailbox.id)?;
    Ok(())
}
