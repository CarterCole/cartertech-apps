//! The administrator's commands. They write to the database that `serve` migrated.

use std::io::Write;
use std::path::Path;

use openworkplace_store::{PgStore, Store};
use openworkplace_types::meta::RecipientKey;
use openworkplace_types::vault::hpke::X25519Secret;
use openworkplace_types::{AccountId, EmailAddress, TenantId};

use crate::config::Env;
use crate::device;
use crate::error::Error;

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
    let mailbox = store(env)
        .await?
        .add_address(account, address, also_inbox)
        .await?;
    writeln!(out, "{}", mailbox.id)?;
    Ok(())
}

/// A device's record, named after its file unless told otherwise.
fn record(file: &Path, name: Option<String>, public: [u8; 32]) -> Result<RecipientKey, Error> {
    let name = name
        .or_else(|| Some(file.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let key = RecipientKey::device(&name, public);
    key.validate()?;
    Ok(key)
}

pub async fn add_device(
    env: &Env,
    account: AccountId,
    file: &Path,
    name: Option<String>,
    out: &mut impl Write,
) -> Result<(), Error> {
    // Only the public half leaves this function.
    let public = device::load(file)?.public();
    let key = record(file, name, public)?;
    store(env).await?.add_recipient_key(account, &key).await?;
    writeln!(out, "{}", device::public_name(&public))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use openworkplace_types::vault::ExchangeKey;

    use super::*;

    #[test]
    fn a_device_is_named_after_its_file_and_bad_names_are_refused() {
        let public = ExchangeKey::generate().public();
        let key = record(Path::new("/x/laptop.key"), None, public).unwrap();
        assert_eq!(key.device, "laptop.key");
        assert!(record(Path::new("k"), Some("a\nb".into()), public).is_err());
        assert!(record(Path::new("k"), None, [0; 32]).is_err());
    }
}
