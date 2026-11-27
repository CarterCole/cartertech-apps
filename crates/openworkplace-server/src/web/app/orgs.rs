//! The trial's org custody (`docs/shared-mailboxes.md`, section 4): the server makes a
//! Kith org for a tenant and holds its keys, one file per tenant, readable by the server
//! alone, beside the embedded hub's data. With them it can grant rights; it still cannot
//! open stored mail, whose keys come only from a steward's device.
//!
//! The administrator's other choice, that only the company's admins hold the keys (with
//! or without a recovery share kept by CarterTech), is recorded and not yet possible:
//! see [`openworkplace_types::shared`] and `docs/web-api.md`.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use kith_core::grants::{NodeRef, OpBody, RightsTable, SignedOp, Subject};
use kith_core::kel::{Device, DeviceKind, Event, EventBody, new_inception, next_event, verify_log};
use kith_core::keys::{KeyType, LocalSigner, VerifyOptions};
use kith_core::policy::SignerPolicy;
use openworkplace_types::{ObjectId, TenantId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::EmbeddedHub;
use crate::error::Error;

fn failed(what: impl std::fmt::Display) -> Error {
    Error::Hub(format!("the organisation's keys: {what}"))
}

/// What is in a tenant's key file. Secrets: it is never logged.
#[derive(Serialize, Deserialize)]
struct File {
    /// The manage key, which signs the org's operations.
    manage: Value,
    /// The committed next rotation key.
    next: Value,
    /// The org's inception, which names the DID.
    inception: Event,
}

/// An org the server holds the keys of.
pub struct Org {
    /// Its `did:kith`.
    pub did: String,
    manage: LocalSigner,
}

impl Org {
    /// An operation signed by the org's manage policy.
    pub fn sign(&self, body: OpBody, now: i64) -> Result<SignedOp, Error> {
        let id = ObjectId::random().map_err(|_| failed("no randomness"))?;
        let mut op = SignedOp::new(&self.did, &id.to_string(), now, &self.did, body);
        op.sign(&self.manage).map_err(failed)?;
        Ok(op)
    }

    /// Create `node` under `parent`.
    pub fn create(
        &self,
        node: NodeRef,
        parent: NodeRef,
        owner: Option<&str>,
        now: i64,
    ) -> Result<SignedOp, Error> {
        self.sign(
            OpBody::NodeCreate {
                node,
                parent,
                owner: owner.map(str::to_owned),
            },
            now,
        )
    }

    /// Make `did` a manager of `node`: the one way anyone becomes one.
    pub fn manager(&self, node: NodeRef, did: &str, now: i64) -> Result<SignedOp, Error> {
        let rights = RightsTable::mail()
            .role_rights(&node.kind, "manager")
            .ok_or_else(|| failed("no such role"))?;
        self.sign(
            OpBody::GrantPut {
                node,
                subject: Subject::did(did),
                rights: rights.into_iter().collect(),
                role: Some("manager".into()),
                cond: None,
                base: None,
            },
            now,
        )
    }
}

fn path(dir: &Path, tenant: TenantId) -> PathBuf {
    dir.join(format!("{tenant}.json"))
}

fn read(path: &Path) -> Result<Option<File>, Error> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => zeroize::Zeroizing::new(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e.kind())),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| failed("the file cannot be read"))
}

/// Write a new file, readable by the owner alone, in place only once it is whole.
fn write(dir: &Path, path: &Path, file: &File) -> Result<(), Error> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(|e| failed(e.kind()))?;
    let bytes = zeroize::Zeroizing::new(serde_json::to_vec(file).map_err(failed)?);
    let temporary = path.with_extension("new");
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(&temporary).map_err(|e| failed(e.kind()))?;
    out.write_all(&bytes).map_err(|e| failed(e.kind()))?;
    out.sync_all().map_err(|e| failed(e.kind()))?;
    std::fs::rename(&temporary, path).map_err(|e| failed(e.kind()))
}

fn org(file: &File) -> Result<Org, Error> {
    let state = verify_log(
        std::slice::from_ref(&file.inception),
        &VerifyOptions::default(),
    )
    .map_err(failed)?;
    Ok(Org {
        did: state.did,
        manage: LocalSigner::from_json(&file.manage).map_err(failed)?,
    })
}

/// The org whose keys are held for `tenant`, if any.
pub fn held(dir: &Path, tenant: TenantId) -> Result<Option<Org>, Error> {
    read(&path(dir, tenant))?.as_ref().map(org).transpose()
}

/// Make (or finish making) the org of a tenant: its keys, its inception and the hub's
/// sequencer as its `sequence` device. A start cut off anywhere is taken up again.
pub fn establish(dir: &Path, hub: &EmbeddedHub, tenant: TenantId) -> Result<Org, Error> {
    let path = path(dir, tenant);
    let file = match read(&path)? {
        Some(file) => file,
        None => {
            let manage = LocalSigner::generate(KeyType::Ed25519);
            let next = LocalSigner::generate(KeyType::Ed25519);
            let mut inception = new_inception(
                SignerPolicy::single(&manage.id),
                &SignerPolicy::single(&next.id),
                Vec::new(),
            );
            inception.sign(&manage).map_err(failed)?;
            let file = File {
                manage: manage.to_json(),
                next: next.to_json(),
                inception,
            };
            write(dir, &path, &file)?;
            file
        }
    };
    let org = org(&file)?;
    let mut log = match openworkplace_mail::grants::GrantHub::key_log(hub, &org.did) {
        Some(log) => log,
        None => {
            let log = vec![file.inception.clone()];
            hub.publish(&org.did, log.clone())?;
            log
        }
    };
    let state = verify_log(&log, &VerifyOptions::default()).map_err(failed)?;
    let sequencer = hub.sequencer_key().to_owned();
    if !state
        .devices
        .values()
        .any(|d| d.key == sequencer && d.has_cap("sequence"))
    {
        let device = Device {
            id: "hub-sequencer".into(),
            key: sequencer,
            name: "hub sequencer".into(),
            kind: DeviceKind::Software,
            aal: 1,
            caps: vec!["sequence".into()],
            rp_id: None,
            xkey: None,
        };
        let mut event = next_event(&state, EventBody::AddDevice { device });
        event.sign(&org.manage).map_err(failed)?;
        hub.sign_event(&mut event)?;
        log.push(event);
        hub.publish(&org.did, log)?;
    }
    Ok(org)
}
