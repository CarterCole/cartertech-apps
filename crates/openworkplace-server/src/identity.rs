//! Accounts' Kith identities and receive keys. Everything is verified by
//! [`Directory`] before it is stored.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kith_core::kel::Event;
use openworkplace_mail::{Directory, DirectoryError, MAX_LOG_BYTES, Marks};
use openworkplace_store::Store;
use openworkplace_types::vault::rkey::ReceiveKey;
use openworkplace_types::{AccountId, AccountScope};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::admin::account_store;
use crate::config::{Env, HubConfig};
use crate::error::Error;
use crate::hub::HttpHub;
use crate::terminal;

/// The directory over `store`, with the hub if one is configured.
pub fn directory(env: &Env, store: Arc<dyn Store>) -> Result<Directory, Error> {
    let directory = Directory::new(store, env.binding_key()?);
    let directory = match env.key_state_dir() {
        Some(dir) => directory.with_marks(marks(&dir)?),
        None => directory,
    };
    with_hub(directory, env.hub()?)
}

/// The key state kept in `dir`.
pub fn marks(dir: &Path) -> Result<Marks, Error> {
    Marks::open(dir).map_err(|e| DirectoryError::Marks(e).into())
}

pub fn with_hub(directory: Directory, hub: Option<HubConfig>) -> Result<Directory, Error> {
    Ok(match hub {
        Some(hub) => directory.with_hub(Arc::new(HttpHub::new(hub.url)?), hub.max_age),
        None => directory,
    })
}

/// The directory, and whose the account is.
async fn open(env: &Env, account: AccountId) -> Result<(Directory, AccountScope), Error> {
    let (store, scope) = account_store(env, account).await?;
    Ok((directory(env, Arc::new(store))?, scope))
}

/// Read a JSON file no larger than a key log may be. Errors never quote it.
pub fn read_json<T: DeserializeOwned>(path: &Path, what: &str) -> Result<T, Error> {
    let failed = |reason: String| Error::File {
        path: path.display().to_string(),
        reason,
    };
    let unreadable = |e: std::io::Error| failed(format!("cannot read it: {}", e.kind()));
    let file = std::fs::File::open(path).map_err(unreadable)?;
    let mut bytes = Vec::new();
    file.take(MAX_LOG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() > MAX_LOG_BYTES {
        return Err(failed("too large".into()));
    }
    serde_json::from_slice(&bytes).map_err(|_| failed(format!("not {what}")))
}

fn read_log(path: &Path) -> Result<Vec<Event>, Error> {
    read_json(path, "a Kith key log (the JSON array `kith kel` prints)")
}

/// One record, or a chain of them.
#[derive(Deserialize)]
#[serde(untagged)]
enum Records {
    One(Box<ReceiveKey>),
    Many(Vec<ReceiveKey>),
}

fn read_records(path: &Path) -> Result<Vec<ReceiveKey>, Error> {
    Ok(
        match read_json(path, "a signed Kith receive-key record, or a list of them")? {
            Records::One(record) => vec![*record],
            Records::Many(records) => records,
        },
    )
}

pub async fn bind(
    env: &Env,
    account: AccountId,
    did: &str,
    log: Option<&Path>,
    out: &mut impl Write,
) -> Result<(), Error> {
    let log = log.map(read_log).transpose()?;
    let (directory, scope) = open(env, account).await?;
    let state = directory.bind(scope, did, log).await?;
    writeln!(out, "bound to {} at sequence {}", state.did, state.seq)?;
    Ok(())
}

pub async fn update(
    env: &Env,
    account: AccountId,
    log: Option<&Path>,
    out: &mut impl Write,
) -> Result<(), Error> {
    let log = log.map(read_log).transpose()?;
    let (directory, scope) = open(env, account).await?;
    let update = directory.update_log(scope, log).await?;
    let what = if update.changed {
        "updated to"
    } else {
        "unchanged at"
    };
    writeln!(out, "key log {what} sequence {}", update.seq)?;
    Ok(())
}

/// The keys new mail is sealed to, one per line: device, record number, public key.
pub async fn show(env: &Env, account: AccountId, out: &mut impl Write) -> Result<(), Error> {
    let (directory, scope) = open(env, account).await?;
    for key in directory.recipients(scope).await?.keys {
        let kind = if key.receive_only {
            "receive-only"
        } else {
            "record"
        };
        writeln!(
            out,
            "{}\t{kind} {}\t{}",
            terminal::line(&key.device),
            key.n,
            openworkplace_types::vault::encode_xkey(&key.key)
        )?;
    }
    Ok(())
}

pub async fn add_records(
    env: &Env,
    account: AccountId,
    files: &[PathBuf],
    out: &mut impl Write,
) -> Result<(), Error> {
    let mut records = Vec::new();
    for file in files {
        records.extend(read_records(file)?);
    }
    let (directory, scope) = open(env, account).await?;
    let added = directory.register(scope, &records).await?;
    writeln!(out, "{added} new receive-key record(s)")?;
    Ok(())
}
