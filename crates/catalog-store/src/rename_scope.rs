//! Explicit rename scope validation, independent of filesystem execution and Tauri.

use atlas_native_path_key::{NativePathKey, NativePathKind};
use atlas_rename_core::{
    PreparedRenameOperation, RenameOperationLineage, RenameOwner, SourceQueryRenameContext,
};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use super::{CatalogError, CatalogStore};

impl CatalogStore {
    /// Reads the immutable semantic owner without exposing native file capabilities.
    ///
    /// # Errors
    /// Rejects malformed owner evidence and reports catalogue read failures.
    pub fn rename_operation_owner(&self, operation_id: Uuid) -> Result<Option<RenameOwner>, CatalogError> {
        let root_id = self
            .connection
            .query_row(
                "SELECT root_id FROM rename_operations WHERE operation_id = ?1",
                [operation_id],
                |row| row.get::<_, Uuid>(0),
            )
            .optional()?;
        root_id
            .map(|root| load_owner(&self.connection, operation_id, root))
            .transpose()
    }
}

pub fn decode_owner(
    root_id: Uuid,
    kind: &str,
    query_id: Option<Uuid>,
    revision: Option<i64>,
) -> Result<RenameOwner, CatalogError> {
    match (kind, query_id, revision) {
        ("root", None, None) if !root_id.is_nil() => Ok(RenameOwner::Root(root_id)),
        ("source_query", Some(query_id), Some(revision)) if !query_id.is_nil() => {
            Ok(RenameOwner::SourceQuery(SourceQueryRenameContext {
                query_id,
                expected_revision: super::storage::strict_u64(revision)?,
            }))
        }
        _ => Err(CatalogError::MalformedRenameJournal),
    }
}

pub fn load_owner(
    connection: &Connection,
    operation_id: Uuid,
    root_id: Uuid,
) -> Result<RenameOwner, CatalogError> {
    let (kind, query, revision) = connection.query_row(
        "SELECT operation.owner_kind, owner.query_id, owner.expected_revision
         FROM rename_operations operation LEFT JOIN rename_query_owners owner USING(operation_id)
         WHERE operation.operation_id = ?1",
        [operation_id],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<Uuid>>(1)?,
                row.get::<_, Option<i64>>(2)?,
            ))
        },
    )?;
    decode_owner(root_id, &kind, query, revision)
}

pub fn prepare_owner(
    connection: &Connection,
    operation: &PreparedRenameOperation,
) -> Result<(), CatalogError> {
    if let RenameOwner::SourceQuery(context) = operation.owner() {
        check_revision(connection, context)?;
        if operation.lineage() == RenameOperationLineage::Forward {
            for entry in operation.entries() {
                let root = validate_location(connection, context, entry.asset_id(), entry.location_id())?;
                if Some(root) != operation.entry_root(entry.location_id()) {
                    return Err(CatalogError::RenameSourceChanged {
                        location_id: entry.location_id(),
                    });
                }
            }
        }
        connection.execute(
            "INSERT INTO rename_query_owners VALUES (?1, ?2, ?3)",
            params![
                operation.operation_id(),
                context.query_id,
                super::storage::sqlite_integer(context.expected_revision, "rename query revision")?
            ],
        )?;
    }
    if let RenameOperationLineage::Undo { parent_operation_id } = operation.lineage() {
        let parent = load_owner(connection, parent_operation_id, operation.root_id())?;
        if !same_scope(operation.owner(), parent) {
            return Err(CatalogError::RenameUndoParentInvalid);
        }
        if matches!(operation.owner(), RenameOwner::SourceQuery(_)) {
            validate_exact_inverse(connection, operation, parent_operation_id)?;
        }
    }
    Ok(())
}

fn validate_exact_inverse(
    connection: &Connection,
    operation: &PreparedRenameOperation,
    parent_id: Uuid,
) -> Result<(), CatalogError> {
    let count: i64 = connection.query_row(
        "SELECT COUNT(*) FROM rename_entries WHERE operation_id = ?1",
        [parent_id],
        |row| row.get(0),
    )?;
    if super::storage::strict_usize(count)? != operation.entries().len() {
        return Err(CatalogError::RenameUndoParentInvalid);
    }
    let mut statement = connection.prepare(
        "SELECT parent.asset_id, parent.source_path_key, parent.target_path_key,
                parent.post_file_id_key, parent.post_byte_size, parent.post_modified_at_seconds,
                parent.post_modified_at_nanoseconds, frozen.root_id, frozen.root_path_key,
                frozen.directory_file_id_key, roots.path_key, roots.directory_file_id_key
         FROM rename_entries parent JOIN rename_entry_roots frozen USING(operation_id, location_id)
         LEFT JOIN roots ON roots.id = frozen.root_id
         WHERE parent.operation_id = ?1 AND parent.location_id = ?2",
    )?;
    for entry in operation.entries() {
        let valid = statement
            .query_row(params![parent_id, entry.location_id()], |row| {
                let parent_root = row.get::<_, Uuid>(7)?;
                let root_path = row.get::<_, Option<Vec<u8>>>(8)?;
                let directory_id = row.get::<_, Option<Vec<u8>>>(9)?;
                Ok(row.get::<_, Uuid>(0)? == entry.asset_id()
                    && row.get::<_, Vec<u8>>(1)?.as_slice() == entry.target_path().as_blob()
                    && row.get::<_, Vec<u8>>(2)?.as_slice() == entry.source_path().as_blob()
                    && row.get::<_, Option<Vec<u8>>>(3)?.as_deref()
                        == Some(entry.source_fingerprint().file_id().as_blob())
                    && row.get::<_, Option<i64>>(4)?
                        == i64::try_from(entry.source_fingerprint().byte_size()).ok()
                    && row.get::<_, Option<i64>>(5)?
                        == Some(entry.source_fingerprint().modified_at().seconds())
                    && row.get::<_, Option<i64>>(6)?
                        == Some(i64::from(entry.source_fingerprint().modified_at().nanoseconds()))
                    && Some(parent_root) == operation.entry_root(entry.location_id())
                    && (root_path.is_none() || root_path == row.get::<_, Option<Vec<u8>>>(10)?)
                    && (directory_id.is_none() || directory_id == row.get::<_, Option<Vec<u8>>>(11)?))
            })
            .optional()?
            .unwrap_or(false);
        if !valid {
            return Err(CatalogError::RenameUndoParentInvalid);
        }
    }
    Ok(())
}

pub const fn same_scope(left: RenameOwner, right: RenameOwner) -> bool {
    match (left, right) {
        (RenameOwner::Root(a), RenameOwner::Root(b)) => a.as_u128() == b.as_u128(),
        (RenameOwner::SourceQuery(a), RenameOwner::SourceQuery(b)) => {
            a.query_id.as_u128() == b.query_id.as_u128()
        }
        _ => false,
    }
}

pub fn reserve_roots(connection: &Connection, operation_id: Uuid) -> Result<(), CatalogError> {
    connection.execute(
        "INSERT OR IGNORE INTO rename_operation_roots
         SELECT ?1, locations.root_id FROM asset_locations locations JOIN roots ON roots.id = locations.root_id
         WHERE roots.path_key_verified = 1 AND locations.path_key_verified = 1
           AND atlas_query_absolute_path(roots.path_key, locations.relative_path_key)
               IN (SELECT source_path_key FROM rename_entries WHERE operation_id = ?1)", [operation_id])?;
    let conflict: bool = connection.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM rename_operation_roots current
           JOIN rename_operation_roots other ON other.root_id = current.root_id AND other.operation_id != current.operation_id
           JOIN rename_operations operation ON operation.operation_id = other.operation_id
           WHERE current.operation_id = ?1 AND operation.state NOT IN ('completed','rolled_back','cancelled')
         ) OR EXISTS (
           SELECT 1 FROM rename_entries current JOIN rename_entries other
             ON (current.source_path_key IN (other.source_path_key,other.target_path_key,other.staging_path_key)
                 OR current.target_path_key IN (other.source_path_key,other.target_path_key,other.staging_path_key)
                 OR current.staging_path_key IN (other.source_path_key,other.target_path_key,other.staging_path_key))
           JOIN rename_operations operation ON operation.operation_id = other.operation_id
           WHERE current.operation_id = ?1 AND other.operation_id != ?1
             AND operation.state NOT IN ('completed','rolled_back','cancelled')
         )", [operation_id], |row| row.get(0))?;
    if conflict {
        return Err(CatalogError::RenameTargetCatalogConflict);
    }
    Ok(())
}

pub fn check_revision(
    connection: &Connection,
    context: SourceQueryRenameContext,
) -> Result<(), CatalogError> {
    let revision = connection
        .query_row(
            "SELECT revision FROM source_queries WHERE id = ?1",
            [context.query_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .ok_or(CatalogError::SourceQueryNotFound(context.query_id))?;
    let actual = super::storage::strict_u64(revision)?;
    if actual != context.expected_revision {
        return Err(CatalogError::SourceQueryRevisionConflict {
            query_id: context.query_id,
            expected: context.expected_revision,
            actual,
        });
    }
    Ok(())
}

pub fn validate_location(
    connection: &Connection,
    context: SourceQueryRenameContext,
    asset_id: Uuid,
    location_id: Uuid,
) -> Result<Uuid, CatalogError> {
    let row = connection
        .query_row(
            "SELECT locations.root_id, locations.relative_path_key, roots.preferred_scan_depth
         FROM asset_locations locations JOIN roots ON roots.id = locations.root_id
         JOIN assets ON assets.id = locations.asset_id
         JOIN source_query_members members ON members.root_id = locations.root_id
         WHERE members.query_id = ?1 AND locations.location_id = ?2 AND locations.asset_id = ?3
           AND roots.path_key_verified = 1 AND locations.path_key_verified = 1
           AND locations.file_action_missing = 0 AND assets.missing = 0",
            params![context.query_id, location_id, asset_id],
            |row| {
                Ok((
                    row.get::<_, Uuid>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?
        .ok_or(CatalogError::RenameSourceChanged { location_id })?;
    let relative = NativePathKey::from_blob(row.1)?;
    if relative.kind() != NativePathKind::Relative
        || (row.2 == "direct" && relative.to_path_buf()?.components().count() != 1)
        || !matches!(row.2.as_str(), "direct" | "recursive")
    {
        return Err(CatalogError::RenameSourceChanged { location_id });
    }
    Ok(row.0)
}

impl CatalogStore {
    /// Checks frozen physical roots without requiring current aggregate membership.
    ///
    /// # Errors
    /// Rejects a disappeared or rebound catalogue root before a filesystem mutation.
    pub fn validate_rename_operation_roots(&self, operation_id: Uuid) -> Result<(), CatalogError> {
        let mut statement = self.connection.prepare(
            "SELECT frozen.location_id, frozen.root_path_key, frozen.directory_file_id_key,
                    roots.path_key, roots.directory_file_id_key, roots.path_key_verified
             FROM rename_entry_roots frozen LEFT JOIN roots ON roots.id = frozen.root_id
             WHERE frozen.operation_id = ?1",
        )?;
        let mut rows = statement.query([operation_id])?;
        while let Some(row) = rows.next()? {
            let frozen_path = row.get::<_, Option<Vec<u8>>>(1)?;
            let frozen_directory = row.get::<_, Option<Vec<u8>>>(2)?;
            let current_path = row.get::<_, Option<Vec<u8>>>(3)?;
            let current_directory = row.get::<_, Option<Vec<u8>>>(4)?;
            if row.get::<_, Option<i64>>(5)? != Some(1)
                || (frozen_path.is_some() && frozen_path != current_path)
                || (frozen_directory.is_some() && frozen_directory != current_directory)
            {
                return Err(CatalogError::RenameSourceChanged {
                    location_id: row.get(0)?,
                });
            }
        }
        Ok(())
    }

    /// Validates one current aggregate rename capability without filesystem I/O.
    ///
    /// # Errors
    /// Rejects stale revisions, unavailable locations and paths outside the chosen source depth.
    pub fn validate_source_query_rename_location(
        &self,
        context: SourceQueryRenameContext,
        asset_id: Uuid,
        location_id: Uuid,
    ) -> Result<Uuid, CatalogError> {
        check_revision(&self.connection, context)?;
        validate_location(&self.connection, context, asset_id, location_id)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use atlas_rename_core::RenameEntryRoot;

    #[test]
    fn aggregate_owner_and_roots_are_immutable_and_rebinding_fails_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        image::ImageBuffer::from_pixel(7, 5, image::Rgba([11_u8, 23, 37, 255]))
            .save(directory.path().join("before.png"))?;
        let mut store = CatalogStore::open_in_memory(true)?;
        crate::tests::reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let legacy = crate::tests::prepared_operation_for_single_location(
            &store,
            directory.path(),
            Uuid::new_v4(),
            100,
        )?;
        let root_id = legacy.root_id();
        store.choose_sources(&[(root_id, "Chosen".into())], 10)?;
        let query = store.create_source_query(&[root_id], 10)?;
        let roots = legacy
            .entries()
            .iter()
            .map(|entry| RenameEntryRoot {
                location_id: entry.location_id(),
                root_id,
            })
            .collect();
        let operation = legacy.with_source_query(
            SourceQueryRenameContext {
                query_id: query.query_id,
                expected_revision: query.revision,
            },
            roots,
        )?;
        store.prepare_rename_operation(&operation)?;
        for sql in [
            "UPDATE rename_operations SET owner_kind = 'root' WHERE operation_id = ?1",
            "UPDATE rename_query_owners SET expected_revision = expected_revision + 1 WHERE operation_id = ?1",
            "DELETE FROM rename_query_owners WHERE operation_id = ?1",
            "UPDATE rename_entry_roots SET root_path_key = X'00' WHERE operation_id = ?1",
            "DELETE FROM rename_entry_roots WHERE operation_id = ?1",
            "DELETE FROM rename_operation_roots WHERE operation_id = ?1",
            "UPDATE rename_entries SET target_path_key = X'00' WHERE operation_id = ?1",
            "DELETE FROM rename_entries WHERE operation_id = ?1",
        ] {
            assert!(store.connection.execute(sql, [operation.operation_id()]).is_err());
        }
        let replacement = tempfile::tempdir()?;
        store.connection.execute(
            "UPDATE roots SET path_key = ?1 WHERE id = ?2",
            params![
                NativePathKey::from_absolute_path(replacement.path())?.as_blob(),
                root_id
            ],
        )?;
        assert!(matches!(
            store.validate_rename_operation_roots(operation.operation_id()),
            Err(CatalogError::RenameSourceChanged { .. })
        ));
        assert!(directory.path().join("before.png").exists());
        assert!(!directory.path().join("after.png").exists());
        store
            .connection
            .execute_batch("DROP TRIGGER rename_query_owner_delete_guard")?;
        store.connection.execute(
            "DELETE FROM rename_query_owners WHERE operation_id = ?1",
            [operation.operation_id()],
        )?;
        assert!(matches!(
            store.load_unresolved_rename_operations(),
            Err(CatalogError::MalformedRenameJournal)
        ));
        Ok(())
    }
}
