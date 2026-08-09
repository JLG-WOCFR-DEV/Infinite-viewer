use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use atlas_media_protocol::{BufferLease, LeaseTransport};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum LeaseError {
    #[error("lease I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("lease payload is too large for the protocol")]
    PayloadTooLarge,
}

#[derive(Debug)]
pub struct LeaseManager {
    root: PathBuf,
    active: HashMap<Uuid, PathBuf>,
}

impl LeaseManager {
    /// Creates a file-backed lease manager rooted at `root`.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError`] when the lease directory cannot be created.
    pub fn new(root: PathBuf) -> Result<Self, LeaseError> {
        fs::create_dir_all(&root)?;
        Ok(Self {
            root,
            active: HashMap::new(),
        })
    }

    /// Atomically publishes bytes as a protocol buffer lease.
    ///
    /// # Errors
    ///
    /// Returns an error when the payload length exceeds the protocol range or the temporary lease
    /// file cannot be written, synchronized, or renamed.
    pub fn publish(&mut self, bytes: &[u8]) -> Result<BufferLease, LeaseError> {
        let lease_id = Uuid::new_v4();
        let final_path = self.root.join(format!("{lease_id}.rgba"));
        let temporary_path = self.root.join(format!(".{lease_id}.tmp"));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary_path, &final_path)?;

        let byte_len = u64::try_from(bytes.len()).map_err(|_| LeaseError::PayloadTooLarge)?;
        self.active.insert(lease_id, final_path.clone());
        Ok(BufferLease {
            lease_id,
            byte_len,
            mapping_name: final_path.to_string_lossy().into_owned(),
            transport: LeaseTransport::File,
            checksum_blake3: format!("blake3:{}", blake3::hash(bytes).to_hex()),
        })
    }

    /// Releases and removes an active lease.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError`] when the backing file cannot be removed.
    pub fn release(&mut self, lease_id: Uuid) -> Result<bool, LeaseError> {
        let Some(path) = self.active.remove(&lease_id) else {
            return Ok(false);
        };
        remove_if_exists(&path)?;
        Ok(true)
    }

    /// Releases every active lease owned by this manager.
    ///
    /// # Errors
    ///
    /// Returns [`LeaseError`] when a backing file cannot be removed.
    pub fn cleanup_all(&mut self) -> Result<(), LeaseError> {
        let paths = self.active.drain().map(|(_, path)| path).collect::<Vec<_>>();
        for path in paths {
            remove_if_exists(&path)?;
        }
        Ok(())
    }

    #[must_use]
    pub fn active_count(&self) -> usize {
        self.active.len()
    }
}

fn remove_if_exists(path: &Path) -> Result<(), std::io::Error> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::LeaseManager;

    #[test]
    fn publishes_and_releases_file_backed_lease() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let mut manager = LeaseManager::new(directory.path().to_path_buf())?;
        let lease = manager.publish(&[1, 2, 3, 4])?;
        assert_eq!(fs::read(&lease.mapping_name)?, vec![1, 2, 3, 4]);
        assert!(manager.release(lease.lease_id)?);
        assert!(!std::path::Path::new(&lease.mapping_name).exists());
        Ok(())
    }
}
