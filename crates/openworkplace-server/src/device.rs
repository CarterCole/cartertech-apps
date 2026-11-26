//! A device's X25519 key (and the server's binding key) in a file only its owner may
//! read. The secret is never
//! printed, logged or sent anywhere.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use data_encoding::HEXLOWER;
use openworkplace_types::vault::ExchangeKey;
use openworkplace_types::vault::hpke::X25519Secret;
use zeroize::Zeroizing;

use crate::error::Error;

/// What the file's one line starts with.
const PREFIX: &str = "openworkplace-device-key-v1:";
/// Longer than any key file.
const MAX_FILE: u64 = 256;

fn failed(path: &Path, reason: impl Into<String>) -> Error {
    Error::DeviceFile {
        path: path.display().to_string(),
        reason: reason.into(),
    }
}

/// Make a new key in `path`, which must not exist. Returns the public key.
pub fn create(path: &Path) -> Result<[u8; 32], Error> {
    let key = ExchangeKey::generate();
    let secret = Zeroizing::new(key.to_bytes());
    let encoded = Zeroizing::new(HEXLOWER.encode(secret.as_slice()));
    let text = Zeroizing::new(format!("{PREFIX}{}\n", encoded.as_str()));
    write_secret(path, &text)?;
    Ok(key.public())
}

/// Write a new file only its owner may read.
fn write_secret(path: &Path, text: &str) -> Result<(), Error> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(path)
        .map_err(|e| failed(path, format!("cannot create it: {}", e.kind())))?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    if let Err(e) = written {
        let _ = fs::remove_file(path);
        return Err(failed(path, format!("cannot write it: {}", e.kind())));
    }
    Ok(())
}

/// Read a key made by [`create`]. Refuses a file that others may read.
pub fn load(path: &Path) -> Result<ExchangeKey, Error> {
    let unreadable = |e: std::io::Error| failed(path, format!("cannot read it: {}", e.kind()));
    let file = fs::File::open(path).map_err(unreadable)?;
    let metadata = file.metadata().map_err(unreadable)?;
    if !metadata.is_file() {
        return Err(failed(path, "not a regular file"));
    }
    #[cfg(unix)]
    if std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o077 != 0 {
        return Err(failed(path, "others may access it; run chmod 600 on it"));
    }
    // Sized once, so a reallocation leaves no copy behind.
    let mut text = Zeroizing::new(String::with_capacity(MAX_FILE as usize + 1));
    file.take(MAX_FILE)
        .read_to_string(&mut text)
        .map_err(unreadable)?;
    let malformed = || failed(path, "not a device key file");
    let encoded = text.trim_end().strip_prefix(PREFIX).ok_or_else(malformed)?;
    let bytes = Zeroizing::new(
        HEXLOWER
            .decode(encoded.as_bytes())
            .map_err(|_| malformed())?,
    );
    let secret = Zeroizing::new(<[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| malformed())?);
    Ok(ExchangeKey::from_bytes(*secret))
}

/// Write a new binding key to `path`, which must not exist: 64 hex digits.
pub fn create_binding_key(path: &Path) -> Result<(), Error> {
    // An X25519 secret is 32 random bytes, which is all this needs.
    let secret = Zeroizing::new(ExchangeKey::generate().to_bytes());
    let encoded = Zeroizing::new(HEXLOWER.encode(secret.as_slice()));
    let text = Zeroizing::new(format!("{}\n", encoded.as_str()));
    write_secret(path, &text)
}

/// The public key as a `did:key`, which is safe to show.
pub fn public_name(public: &[u8; 32]) -> String {
    openworkplace_types::vault::encode_xkey(public)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("ow-device-{name}-{}", std::process::id()));
        let _ = fs::remove_file(&p);
        p
    }

    #[test]
    fn a_new_key_is_private_loads_again_and_is_never_overwritten() {
        let path = scratch("new");
        let public = create(&path).unwrap();
        assert_eq!(load(&path).unwrap().public(), public);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let before = fs::read(&path).unwrap();
        assert!(create(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::remove_file(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_key_others_can_read_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let path = scratch("open");
        create(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let e = load(&path).map(|_| ()).unwrap_err();
        assert!(e.to_string().contains("chmod 600"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_bad_file_is_refused_without_quoting_it() {
        let path = scratch("bad");
        create(&path).unwrap();
        for content in [
            "secretmarker".to_owned(),
            format!("{PREFIX}secretmarker"),
            format!("{PREFIX}abcd"),
        ] {
            fs::write(&path, &content).unwrap();
            let e = load(&path).map(|_| ()).unwrap_err().to_string();
            assert!(e.contains("not a device key file"), "{e}");
            assert!(!e.contains("secretmarker"));
        }
        fs::remove_file(path).unwrap();
    }
}
