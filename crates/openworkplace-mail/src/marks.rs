//! High-water marks kept **outside the database**: how far each key log, receive-key
//! chain, device scope and shared key ring has been seen. A database that is restored to
//! an earlier state, or rewritten by someone, is compared with them, so it cannot bring
//! back a revoked device or an earlier key.
//!
//! One small JSON file per thing in a directory only the server writes (mode 0700). A
//! mark is only ever raised: it is read, changed and replaced under a lock that the
//! server's processes share, so an admin command and a running server do not lose each
//! other's. A file that is there and cannot be read stops what depends on it; a file
//! that is not there is a mark never set.
//!
//! This protects against the database going back, not against someone who can write this
//! directory. Do not restore it from a backup together with the database.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

/// A mark could not be read or kept.
#[derive(Debug, thiserror::Error)]
pub enum MarkError {
    /// The directory or a file in it.
    #[error("cannot use the key state directory: {0}")]
    Io(#[from] std::io::Error),
    /// A file holds something else than a mark.
    #[error("a key state file cannot be read")]
    Damaged,
}

#[derive(Debug)]
enum Place {
    /// For one process only: what was seen is forgotten when it ends.
    Memory(Mutex<HashMap<String, Vec<u8>>>),
    Directory(PathBuf),
}

/// Where the marks are.
#[derive(Debug, Clone)]
pub struct Marks(Arc<Place>);

impl Default for Marks {
    /// Marks that last as long as the process.
    fn default() -> Self {
        Marks(Arc::new(Place::Memory(Mutex::default())))
    }
}

/// The file of a mark: its name where that is plainly a file name, so that an operator
/// can find it, and otherwise a hash that cannot leave the directory.
fn file_name(name: &str) -> String {
    let plain = (1..=100).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if plain && name != "lock" {
        format!("{name}.json")
    } else {
        let digest = Sha256::digest(name.as_bytes());
        format!("{}.json", data_encoding::HEXLOWER.encode(&digest))
    }
}

fn decode<T: DeserializeOwned + Default>(bytes: Option<&[u8]>) -> Result<T, MarkError> {
    match bytes {
        None => Ok(T::default()),
        Some(bytes) => serde_json::from_slice(bytes).map_err(|_| MarkError::Damaged),
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, MarkError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options
}

impl Marks {
    /// Marks kept in `directory`, which is made if it is not there.
    pub fn open(directory: &Path) -> Result<Self, MarkError> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(directory)?;
        Ok(Marks(Arc::new(Place::Directory(directory.to_owned()))))
    }

    /// The mark `name`.
    pub fn get<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T, MarkError> {
        match &*self.0 {
            Place::Memory(map) => {
                let map = map.lock().unwrap_or_else(PoisonError::into_inner);
                decode(map.get(name).map(Vec::as_slice))
            }
            Place::Directory(directory) => {
                decode(read(&directory.join(file_name(name)))?.as_deref())
            }
        }
    }

    /// Change the mark `name` with `change`, which must only ever raise it, and return
    /// what it is then. Written, and on disk, only if it changed.
    pub fn raise<T: Serialize + DeserializeOwned + Default>(
        &self,
        name: &str,
        change: impl FnOnce(&mut T),
    ) -> Result<T, MarkError> {
        match &*self.0 {
            Place::Memory(map) => {
                let mut map = map.lock().unwrap_or_else(PoisonError::into_inner);
                let mut value: T = decode(map.get(name).map(Vec::as_slice))?;
                change(&mut value);
                let bytes = serde_json::to_vec(&value).map_err(|_| MarkError::Damaged)?;
                map.insert(name.to_owned(), bytes);
                Ok(value)
            }
            Place::Directory(directory) => {
                // One lock for the directory: changes are rare and short.
                let lock: File = private(OpenOptions::new().create(true).append(true))
                    .open(directory.join("lock"))?;
                lock.lock()?;
                let path = directory.join(file_name(name));
                let held = read(&path)?;
                let mut value: T = decode(held.as_deref())?;
                change(&mut value);
                let bytes = serde_json::to_vec(&value).map_err(|_| MarkError::Damaged)?;
                if held.as_deref() != Some(bytes.as_slice()) {
                    let new = path.with_extension("new");
                    let mut file =
                        private(OpenOptions::new().create(true).write(true).truncate(true))
                            .open(&new)?;
                    file.write_all(&bytes)?;
                    file.sync_all()?;
                    fs::rename(&new, &path)?;
                    #[cfg(unix)]
                    File::open(directory)?.sync_all()?;
                }
                Ok(value)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ow-marks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn up_to(n: u32) -> impl FnOnce(&mut u32) {
        move |held| *held = n.max(*held)
    }

    #[test]
    fn a_mark_outlives_the_process_that_set_it() {
        let dir = directory("keep");
        let first = Marks::open(&dir).unwrap();
        assert_eq!(first.get::<u32>("a").unwrap(), 0);
        assert_eq!(first.raise("a", up_to(7)).unwrap(), 7);
        // Another process, and one that offers less.
        let second = Marks::open(&dir).unwrap();
        assert_eq!(second.get::<u32>("a").unwrap(), 7);
        assert_eq!(second.raise("a", up_to(3)).unwrap(), 7);
        assert_eq!(second.get::<u32>("b").unwrap(), 0);
        // A name is never a path.
        second.raise("../../escape", up_to(1)).unwrap();
        for entry in fs::read_dir(&dir).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let hashed = name.len() == 69 && name.ends_with(".json");
            assert!(
                name == "lock" || name == "a.json" || name == "b.json" || hashed,
                "{name}"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_reads_them() {
        use std::os::unix::fs::PermissionsExt;
        let dir = directory("mode");
        Marks::open(&dir).unwrap().raise("a", up_to(1)).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join(file_name("a"))), 0o600);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_mark_is_an_error_and_is_left_alone() {
        let dir = directory("damaged");
        let marks = Marks::open(&dir).unwrap();
        fs::write(dir.join(file_name("a")), b"not a number").unwrap();
        assert!(matches!(marks.get::<u32>("a"), Err(MarkError::Damaged)));
        assert!(matches!(
            marks.raise("a", up_to(9)),
            Err(MarkError::Damaged)
        ));
        assert_eq!(fs::read(dir.join(file_name("a"))).unwrap(), b"not a number");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn marks_in_memory_are_shared_by_their_clones() {
        let marks = Marks::default();
        marks.clone().raise("a", up_to(2)).unwrap();
        assert_eq!(marks.get::<u32>("a").unwrap(), 2);
    }
}
