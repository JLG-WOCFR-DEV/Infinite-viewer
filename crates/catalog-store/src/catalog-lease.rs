//! Process-lifetime ownership for cooperating application runtimes.
//! Separate `SQLite` connections within the admitted runtime remain supported.
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use fs2::FileExt;
use thiserror::Error;

/// Failure to acquire the application-level catalogue lease, before `SQLite` is opened.
#[derive(Debug, Error)]
pub enum CatalogLeaseError {
    /// Another runtime holds the advisory lock.
    #[error("Ce catalogue est déjà ouvert dans une autre instance d’Infinite Viewer.")]
    AlreadyOwned,
    /// The path cannot provide one stable catalogue identity.
    #[error("Le catalogue ne possède pas une identité de fichier prise en charge.")]
    InvalidIdentity,
    /// Filesystem access or locking failed; the path is not included in the public message.
    #[error("Le verrou du catalogue n’a pas pu être acquis.")]
    Io(#[from] io::Error),
}

/// An exclusive advisory lease for a canonical catalogue path.
///
/// Retain this guard for the whole runtime. Normal drop explicitly releases the lock;
/// process termination closes its descriptor. Never unlink the sidecar: another
/// process may already have opened that inode. External writers must cooperate;
/// moving/replacing the live database or its lock is outside this contract.
pub struct CatalogLease {
    database_path: PathBuf,
    lock: File,
}

impl Drop for CatalogLease {
    fn drop(&mut self) {
        // A concurrent spawn can retain the same open description briefly between
        // fork and exec. Closing only our descriptor would delay normal release.
        // Drop cannot return an error; closing the file remains the fallback.
        let _ = FileExt::unlock(&self.lock);
    }
}

impl CatalogLease {
    /// Acquires ownership without waiting and without opening a `SQLite` connection.
    /// Symlinks resolve to the same identity. On Unix, hard-linked databases are
    /// rejected because distinct paths would also create distinct `SQLite` WAL files.
    ///
    /// # Errors
    /// Returns [`CatalogLeaseError`] on contention, unsupported identity or I/O failure.
    pub fn acquire(database_path: &Path) -> Result<Self, CatalogLeaseError> {
        let database_path = resolve_database_path(database_path)?;
        validate_database(&database_path)?;
        let mut lock_name = database_path.as_os_str().to_owned();
        lock_name.push(".owner-lock");
        let lock = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(Path::new(&lock_name))?;
        lock.try_lock_exclusive().map_err(|error| {
            if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
                CatalogLeaseError::AlreadyOwned
            } else {
                CatalogLeaseError::Io(error)
            }
        })?;
        // Recheck after acquisition, before permitting migration or any other write.
        if resolve_database_path(&database_path)? != database_path {
            return Err(CatalogLeaseError::InvalidIdentity);
        }
        validate_database(&database_path)?;
        Ok(Self { database_path, lock })
    }

    /// The only database path the admitted runtime should hand to its workers.
    #[must_use]
    pub fn database_path(&self) -> &Path {
        &self.database_path
    }
}

fn resolve_database_path(path: &Path) -> Result<PathBuf, CatalogLeaseError> {
    let name = path.file_name().ok_or(CatalogLeaseError::InvalidIdentity)?;
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let path = parent.canonicalize()?.join(name);
    match fs::symlink_metadata(&path) {
        Ok(_) => Ok(path.canonicalize()?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path),
        Err(error) => Err(error.into()),
    }
}

fn validate_database(path: &Path) -> Result<(), CatalogLeaseError> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if !metadata.is_file() {
        return Err(CatalogLeaseError::InvalidIdentity);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(CatalogLeaseError::InvalidIdentity);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "catalog-lease-tests.rs"]
mod tests;
