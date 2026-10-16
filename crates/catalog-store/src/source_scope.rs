//! Persistent scan preferences. Changing a preference never reconciles or removes catalogue rows.

use atlas_library_scanner::ScanDepth;
use atlas_native_file_id::NativeFileIdKey;
use atlas_native_path_key::NativePathKey;
use rusqlite::{OptionalExtension, params};
use std::path::{Path, PathBuf};
use uuid::Uuid;

use super::{CatalogError, CatalogStore};

/// Catalogue evidence for revoking native capabilities, including unavailable sources.
/// Intentionally not serializable: neither key may cross the IPC boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFolderIdentity {
    pub path_key: Option<NativePathKey>,
    pub file_id_key: Option<NativeFileIdKey>,
}

impl SourceFolderIdentity {
    #[must_use]
    pub fn matches(&self, other: &Self) -> bool {
        match (&self.file_id_key, &other.file_id_key) {
            (Some(first), Some(second)) => first == second,
            _ => self
                .path_key
                .as_ref()
                .is_some_and(|path| Some(path) == other.path_key.as_ref()),
        }
    }
}

impl CatalogStore {
    /// Reads stored native evidence without accessing the filesystem or requiring verification.
    ///
    /// # Errors
    /// Reports unknown roots, malformed stored keys and `SQLite` errors.
    pub fn source_folder_identity(&self, root_id: Uuid) -> Result<SourceFolderIdentity, CatalogError> {
        let (path, file) = self
            .connection
            .query_row(
                "SELECT path_key, directory_file_id_key FROM roots WHERE id = ?1",
                [root_id],
                |row| {
                    Ok((
                        row.get::<_, Option<Vec<u8>>>(0)?,
                        row.get::<_, Option<Vec<u8>>>(1)?,
                    ))
                },
            )
            .optional()?
            .ok_or(CatalogError::RootNotFound(root_id))?;
        Ok(SourceFolderIdentity {
            path_key: path.map(NativePathKey::from_blob).transpose()?,
            file_id_key: file.as_deref().map(NativeFileIdKey::try_from_blob).transpose()?,
        })
    }
    /// Resolves a verified source identifier to its private native path.
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown source, invalid native key or `SQLite` failure.
    pub fn source_scan_path(&self, root_id: Uuid) -> Result<PathBuf, CatalogError> {
        let key = self
            .connection
            .query_row(
                "SELECT path_key FROM roots WHERE id = ?1 AND path_key_verified = 1 AND path_key IS NOT NULL",
                [root_id],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .ok_or(CatalogError::RootNotFound(root_id))?;
        Ok(NativePathKey::from_blob(key)?.to_path_buf()?)
    }
    /// Reads persisted metadata, including sources whose directory is no longer verified.
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown source, malformed stored preference or `SQLite` failure.
    pub fn preferred_scan_depth(&self, root_id: Uuid) -> Result<ScanDepth, CatalogError> {
        let value = self
            .connection
            .query_row(
                "SELECT preferred_scan_depth FROM roots WHERE id = ?1",
                [root_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .ok_or(CatalogError::RootNotFound(root_id))?;
        decode_scan_depth(&value)
    }

    /// Stores a source preference without scanning, removing descendants or modifying boards.
    ///
    /// # Errors
    ///
    /// Returns an error if the root capability is unknown or `SQLite` rejects the update.
    pub fn set_preferred_scan_depth(&self, root_id: Uuid, depth: ScanDepth) -> Result<(), CatalogError> {
        let changed = self.connection.execute(
            "UPDATE roots SET preferred_scan_depth = ?2 WHERE id = ?1 AND path_key_verified = 1",
            params![root_id, depth.as_str()],
        )?;
        if changed == 0 {
            return Err(CatalogError::RootNotFound(root_id));
        }
        Ok(())
    }

    /// Resolves the preference from an exact native path before a chosen source starts scanning.
    /// New sources use direct children, independently of historical recursive scan records.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid native path, malformed preference or `SQLite` failure.
    pub fn preferred_scan_depth_for_path(&self, path: &Path) -> Result<ScanDepth, CatalogError> {
        let key = NativePathKey::from_absolute_path(path)?;
        let value = self
            .connection
            .query_row(
                "SELECT preferred_scan_depth FROM roots WHERE path_key = ?1 AND path_key_verified = 1",
                [key.as_blob()],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        value.as_deref().map_or(Ok(ScanDepth::Direct), decode_scan_depth)
    }
}

fn decode_scan_depth(value: &str) -> Result<ScanDepth, CatalogError> {
    match value {
        "direct" => Ok(ScanDepth::Direct),
        "recursive" => Ok(ScanDepth::Recursive),
        _ => Err(CatalogError::MalformedScanPreference),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CatalogStoreConfig, RootRecord};

    #[test]
    fn identity_evidence_survives_unverification_without_filesystem_access()
    -> Result<(), Box<dyn std::error::Error>> {
        let store = CatalogStore::open_in_memory(false)?;
        let temporary = tempfile::tempdir()?;
        let root = RootRecord {
            id: Uuid::new_v4(),
            path: temporary.path().canonicalize()?,
            volume_id: None,
            created_at: 1,
        };
        store.upsert_root(&root)?;
        let file_key = match atlas_native_file_id::probe_path(&root.path)? {
            atlas_native_file_id::NativeFileIdProbe::Supported(key) => Some(key),
            atlas_native_file_id::NativeFileIdProbe::Unsupported(_) => None,
        };
        store.connection.execute(
            "UPDATE roots SET directory_file_id_key = ?2 WHERE id = ?1",
            params![root.id, file_key.as_ref().map(NativeFileIdKey::as_blob)],
        )?;
        let expected = store.source_folder_identity(root.id)?;
        assert_eq!(
            expected.path_key,
            Some(NativePathKey::from_absolute_path(&root.path)?)
        );
        store.connection.execute(
            "UPDATE roots SET path_key = NULL, path_key_verified = 0 WHERE id = ?1",
            [root.id],
        )?;
        let unavailable = store.source_folder_identity(root.id)?;
        assert_eq!(unavailable.path_key, None);
        assert_eq!(unavailable.file_id_key, expected.file_id_key);
        if file_key.is_some() {
            assert!(unavailable.matches(&expected));
        }
        assert!(matches!(
            store.source_scan_path(root.id),
            Err(CatalogError::RootNotFound(_))
        ));
        assert!(expected.matches(&expected));
        assert!(!expected.matches(&super::SourceFolderIdentity {
            path_key: None,
            file_id_key: None
        }));
        Ok(())
    }

    fn source(id: Uuid, name: &str) -> RootRecord {
        RootRecord {
            id,
            path: std::env::temp_dir().join(name),
            volume_id: None,
            created_at: 1,
        }
    }

    #[test]
    fn preferences_are_exact_path_scoped_and_survive_reopening() -> Result<(), CatalogError> {
        let temporary = tempfile::tempdir()?;
        let config = CatalogStoreConfig::local_default(temporary.path().join("catalog.sqlite3"));
        let parent = source(Uuid::new_v4(), "iv-source-scope");
        let mut sibling = source(Uuid::new_v4(), "iv-source-scope-other");
        sibling.path = parent.path.join("nested");
        let store = CatalogStore::open(&config)?;
        store.upsert_root(&parent)?;
        store.upsert_root(&sibling)?;
        assert_eq!(store.source_scan_path(parent.id)?, parent.path);
        assert_eq!(store.preferred_scan_depth(parent.id)?, ScanDepth::Direct);
        store.set_preferred_scan_depth(parent.id, ScanDepth::Recursive)?;
        assert_eq!(store.preferred_scan_depth(sibling.id)?, ScanDepth::Direct);
        assert_eq!(
            store.preferred_scan_depth_for_path(&parent.path)?,
            ScanDepth::Recursive
        );
        assert_eq!(
            store.preferred_scan_depth_for_path(&sibling.path)?,
            ScanDepth::Direct
        );
        drop(store);
        let reopened = CatalogStore::open(&config)?;
        assert_eq!(reopened.preferred_scan_depth(parent.id)?, ScanDepth::Recursive);
        reopened.set_preferred_scan_depth(parent.id, ScanDepth::Direct)?;
        assert_eq!(
            reopened.preferred_scan_depth_for_path(&parent.path)?,
            ScanDepth::Direct
        );
        reopened.quick_check()?;
        Ok(())
    }

    #[test]
    fn unknown_roots_are_rejected_and_new_paths_default_to_direct() -> Result<(), CatalogError> {
        let store = CatalogStore::open_in_memory(false)?;
        let unknown = Uuid::new_v4();
        assert!(
            matches!(store.source_scan_path(unknown), Err(CatalogError::RootNotFound(id)) if id == unknown)
        );
        assert!(
            matches!(store.preferred_scan_depth(unknown), Err(CatalogError::RootNotFound(id)) if id == unknown)
        );
        assert!(
            matches!(store.set_preferred_scan_depth(unknown, ScanDepth::Recursive), Err(CatalogError::RootNotFound(id)) if id == unknown)
        );
        let unregistered = std::env::temp_dir().join("iv-source-not-registered");
        assert_eq!(
            store.preferred_scan_depth_for_path(&unregistered)?,
            ScanDepth::Direct
        );
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM roots", [], |row| row.get::<_, i64>(0))?,
            0
        );
        Ok(())
    }
}
