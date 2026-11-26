//! Where sealed raw objects live. Keys are opaque: tenant and random object id
//! (`storage.md` section 10.2).

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use openworkplace_types::{ObjectId, TenantId};

use crate::{Error, Result};

/// A store of immutable sealed objects.
#[async_trait]
pub trait BlobStore: Send + Sync + 'static {
    /// Write an object. When this returns, the bytes survive a crash, and a reader never
    /// sees part of an object.
    async fn put(&self, tenant: TenantId, object: ObjectId, bytes: Vec<u8>) -> Result<()>;

    /// Read a whole object.
    async fn get(&self, tenant: TenantId, object: ObjectId) -> Result<Vec<u8>>;

    /// Remove an object. Removing a missing one succeeds.
    async fn delete(&self, tenant: TenantId, object: ObjectId) -> Result<()>;
}

/// Objects as files: `v1/<tenant>/<first 2 hex of object>/<object>`.
#[derive(Debug, Clone)]
pub struct DirBlobStore {
    root: PathBuf,
}

static TEMP: AtomicU64 = AtomicU64::new(0);

fn private_dir(path: &Path) -> io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(path)
}

fn sync_dir(path: &Path) -> io::Result<()> {
    // Only Unix lets a directory be opened and flushed.
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| Error::Blob(io::Error::other("blob task failed")))?
        .map_err(Error::Blob)
}

impl DirBlobStore {
    /// Use `root`, creating it if needed.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        private_dir(&root)?;
        Ok(DirBlobStore { root })
    }

    /// Where an object is, relative to nothing but this layout.
    pub fn path(&self, tenant: TenantId, object: ObjectId) -> PathBuf {
        let name = object.to_string();
        let shard = name.get(..2).unwrap_or_default().to_owned();
        self.root
            .join("v1")
            .join(tenant.to_string())
            .join(shard)
            .join(name)
    }

    fn write(&self, tenant: TenantId, object: ObjectId, bytes: &[u8]) -> io::Result<()> {
        let path = self.path(tenant, object);
        let shard = path
            .parent()
            .ok_or_else(|| io::Error::other("object path has no parent"))?;
        private_dir(shard)?;
        let temp = shard.join(format!(
            ".tmp-{object}-{}-{}",
            std::process::id(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let written = (|| {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&temp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            fs::rename(&temp, &path)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&temp);
        }
        written?;
        // The new name, and any directory just created above it.
        for dir in shard.ancestors().take(4) {
            sync_dir(dir)?;
        }
        Ok(())
    }

    fn remove(&self, tenant: TenantId, object: ObjectId) -> io::Result<()> {
        let path = self.path(tenant, object);
        let Some(shard) = path.parent() else {
            return Ok(());
        };
        let entries = match fs::read_dir(shard) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        // The object, and temporary files a crash may have left for it.
        let temp = format!(".tmp-{object}-");
        let name = object.to_string();
        for entry in entries {
            let entry = entry?;
            let file = entry.file_name();
            let file = file.to_string_lossy();
            if file == name.as_str() || file.starts_with(&temp) {
                match fs::remove_file(entry.path()) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
        }
        sync_dir(shard)
    }
}

#[async_trait]
impl BlobStore for DirBlobStore {
    async fn put(&self, tenant: TenantId, object: ObjectId, bytes: Vec<u8>) -> Result<()> {
        let me = self.clone();
        blocking(move || me.write(tenant, object, &bytes)).await
    }

    async fn get(&self, tenant: TenantId, object: ObjectId) -> Result<Vec<u8>> {
        let path = self.path(tenant, object);
        match blocking(move || fs::read(path)).await {
            Err(Error::Blob(e)) if e.kind() == io::ErrorKind::NotFound => {
                Err(Error::NotFound("object"))
            }
            other => other,
        }
    }

    async fn delete(&self, tenant: TenantId, object: ObjectId) -> Result<()> {
        let me = self.clone();
        blocking(move || me.remove(tenant, object)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn puts_gets_and_deletes() {
        let root = std::env::temp_dir().join(format!(
            "openworkplace-blobs-{}",
            ObjectId::random().unwrap()
        ));
        let blobs = DirBlobStore::open(&root).unwrap();
        let (t, o) = (TenantId([1; 16]), ObjectId([0xab; 16]));
        assert!(matches!(blobs.get(t, o).await, Err(Error::NotFound(_))));
        blobs.delete(t, o).await.unwrap();
        blobs.put(t, o, b"sealed".to_vec()).await.unwrap();
        blobs.put(t, o, b"sealed".to_vec()).await.unwrap();
        assert_eq!(blobs.get(t, o).await.unwrap(), b"sealed");
        let path = blobs.path(t, o);
        assert!(path.ends_with(format!("v1/{t}/ab/{o}")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        // A leftover of a crashed write goes with the object.
        let left = path.with_file_name(format!(".tmp-{o}-1-1"));
        fs::write(&left, b"half").unwrap();
        blobs.delete(t, o).await.unwrap();
        assert!(!path.exists() && !left.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
