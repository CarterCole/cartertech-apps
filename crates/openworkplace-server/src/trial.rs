//! **For trials only.** A throwaway Kith identity with one software device and a signed
//! receive-key record, so the server can be tried without a real identity. Every secret
//! is a plain file, and the identity's management key is thrown away at once, so no
//! device can ever be added. Never use it for real mail.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use kith_core::kel::{Device, DeviceKind, Event, EventBody, new_inception, next_event, verify_log};
use kith_core::keys::{KeyType, LocalSigner, VerifyOptions};
use kith_core::policy::SignerPolicy;
use openworkplace_types::vault::encode_xkey;
use openworkplace_types::vault::rkey::{ReceiveKey, Window};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::device;
use crate::error::Error;
use crate::identity::read_json;

const DEVICE: &str = "trial-device";
/// How long the trial's receive key is valid, in seconds.
const LIFETIME: i64 = 30 * 86_400;

fn failed(path: &Path, reason: impl Into<String>) -> Error {
    Error::File {
        path: path.display().to_string(),
        reason: reason.into(),
    }
}

fn kith(e: kith_core::Error) -> Error {
    Error::Trial(e.to_string())
}

/// Write a new file only its owner may read.
fn write_new(path: &Path, value: &impl Serialize) -> Result<(), Error> {
    let text = Zeroizing::new(
        serde_json::to_string_pretty(value).map_err(|_| failed(path, "cannot encode it"))?,
    );
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|e| failed(path, format!("cannot write it: {}", e.kind())))
}

/// Make the identity in `dir`, which must not exist. Returns its DID.
pub fn create(dir: &Path) -> Result<String, Error> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(dir)
        .map_err(|e| failed(dir, format!("cannot create it: {}", e.kind())))?;

    let manage = LocalSigner::generate(KeyType::Ed25519);
    let next = SignerPolicy::single(LocalSigner::generate(KeyType::Ed25519).id);
    let signer = LocalSigner::generate(KeyType::Ed25519);
    let device = Device {
        id: DEVICE.into(),
        key: signer.id.clone(),
        name: "trial device".into(),
        kind: DeviceKind::Software,
        aal: 1,
        caps: vec!["session".into()],
        rp_id: None,
        // No key in the log: the signed record is the only way in.
        xkey: None,
    };
    let mut inception = new_inception(SignerPolicy::single(&manage.id), &next, vec![device]);
    inception.sign(&manage).map_err(kith)?;
    inception.sign(&signer).map_err(kith)?;
    let log = [inception];
    let did = verify_log(&log, &VerifyOptions::default())
        .map_err(kith)?
        .did;

    let receive = device::create(&dir.join("device.key"))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .ok_or_else(|| Error::Trial("the clock is unusable".into()))?;
    let record = ReceiveKey::next(
        &did,
        DEVICE,
        None,
        encode_xkey(&receive),
        now,
        now.saturating_add(LIFETIME),
        Window::All,
    )
    .and_then(|r| r.sign(&signer))
    .map_err(kith)?;
    write_new(&dir.join("signer.json"), &signer.to_json())?;
    write_new(&dir.join("log.json"), &log)?;
    write_new(&dir.join("record.json"), &record)?;
    Ok(did)
}

/// Append the device's own revocation to the trial identity's `log.json`.
pub fn revoke(dir: &Path) -> Result<(), Error> {
    let path = dir.join("log.json");
    let mut log: Vec<Event> = read_json(&path, "a key log")?;
    let secret: serde_json::Value = read_json(&dir.join("signer.json"), "a signer")?;
    let signer = LocalSigner::from_json(&secret).map_err(kith)?;
    let state = verify_log(&log, &VerifyOptions::default()).map_err(kith)?;
    let body = EventBody::RevokeDevice {
        device_id: DEVICE.into(),
        reason: None,
    };
    let mut event = next_event(&state, body);
    event.sign(&signer).map_err(kith)?;
    log.push(event);
    verify_log(&log, &VerifyOptions::default()).map_err(kith)?;
    let new = dir.join("log.json.new");
    write_new(&new, &log)?;
    fs::rename(&new, &path).map_err(|e| failed(&path, format!("cannot replace it: {}", e.kind())))
}

#[cfg(test)]
mod tests {
    use openworkplace_types::vault::hpke::X25519Secret;
    use openworkplace_types::vault::rkey::{self, HighWater};

    use super::*;

    #[test]
    fn the_trial_identity_verifies_is_private_and_can_be_revoked() {
        let dir = std::env::temp_dir().join(format!("ow-trial-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let did = create(&dir).unwrap();
        assert!(create(&dir).is_err(), "never overwritten");
        let log: Vec<Event> = read_json(&dir.join("log.json"), "a log").unwrap();
        let record: ReceiveKey = read_json(&dir.join("record.json"), "a record").unwrap();
        let state = verify_log(&log, &VerifyOptions::default()).unwrap();
        assert_eq!(state.did, did);
        let keys = rkey::recipients(
            &state,
            std::slice::from_ref(&record),
            &mut HighWater::default(),
            record.nbf,
        )
        .unwrap();
        let mine = device::load(&dir.join("device.key")).unwrap().public();
        assert_eq!(keys.iter().map(|k| k.key).collect::<Vec<_>>(), [mine]);
        #[cfg(unix)]
        for file in fs::read_dir(&dir).unwrap() {
            use std::os::unix::fs::PermissionsExt;
            let mode = file.unwrap().metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        revoke(&dir).unwrap();
        let revoked: Vec<Event> = read_json(&dir.join("log.json"), "a log").unwrap();
        assert!(kith_core::kel::extends(&log, &revoked).unwrap());
        let state = verify_log(&revoked, &VerifyOptions::default()).unwrap();
        assert!(state.revoked.contains(DEVICE));
        assert!(revoke(&dir).is_err(), "already revoked");
        fs::remove_dir_all(dir).unwrap();
    }
}
