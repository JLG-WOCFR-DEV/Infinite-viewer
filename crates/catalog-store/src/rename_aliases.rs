//! Catalogue-only expansion of one physical rename to its verified overlapping locations.

use std::collections::{BTreeMap, HashMap, HashSet, hash_map::Entry};
use std::path::PathBuf;

use atlas_native_file_id::NativeFileIdKey;
use atlas_native_path_key::{NativePathKey, NativePathKind};
use rusqlite::Transaction;
use uuid::Uuid;

use super::{
    CatalogError, RenameJournalOperationRecord, storage::strict_u64, storage::timestamp_to_milliseconds,
};

pub fn stage_overlapping_aliases(
    transaction: &Transaction<'_>,
    operation: &RenameJournalOperationRecord,
) -> Result<usize, CatalogError> {
    let sources = operation
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (&entry.source_path, (index, entry)))
        .collect::<HashMap<_, _>>();
    // One catalogue pass for the batch, rather than scanning all locations once per selected file.
    let mut aliases = transaction.prepare(
        "SELECT locations.location_id, locations.asset_id, locations.root_id, roots.path_key,
                locations.relative_path_key, locations.file_id_key, locations.byte_size, locations.modified_at
         FROM asset_locations locations JOIN roots ON roots.id = locations.root_id
         WHERE locations.path_key_verified = 1 AND roots.path_key_verified = 1
           AND locations.file_action_missing = 0
           AND NOT EXISTS(SELECT 1 FROM pending_rename_catalogue pending
                          WHERE pending.location_id = locations.location_id)",
    )?;
    let mut rows = aliases.query([])?;
    let mut stage = transaction.prepare_cached(
        "INSERT INTO pending_rename_catalogue (
           entry_index, location_id, asset_id, target_path_key, target_path_display,
           post_file_id_key, post_byte_size, post_modified_at,
           post_modified_at_seconds, post_modified_at_nanoseconds, root_id
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?;
    let mut count = 0;
    let mut roots = HashMap::<Uuid, PathBuf>::new();
    while let Some(row) = rows.next()? {
        let location_id: Uuid = row.get(0)?;
        let root_id: Uuid = row.get(2)?;
        let root = match roots.entry(root_id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let key = NativePathKey::from_blob(row.get::<_, Vec<u8>>(3)?)?;
                if key.kind() != NativePathKind::Absolute {
                    return Err(CatalogError::RenameSourceChanged { location_id });
                }
                entry.insert(key.to_path_buf()?)
            }
        };
        let relative = NativePathKey::from_blob(row.get::<_, Vec<u8>>(4)?)?;
        if relative.kind() != NativePathKind::Relative {
            return Err(CatalogError::RenameSourceChanged { location_id });
        }
        let relative = relative.to_path_buf()?;
        let absolute = NativePathKey::from_absolute_path(&root.join(relative))?;
        let Some(&(index, entry)) = sources.get(&absolute) else {
            continue;
        };
        let asset_id: Uuid = row.get(1)?;
        let file_id = row
            .get::<_, Option<Vec<u8>>>(5)?
            .map(|bytes| NativeFileIdKey::try_from_blob(&bytes))
            .transpose()?;
        if file_id.as_ref() != Some(entry.source_fingerprint.file_id())
            || strict_u64(row.get(6)?)? != entry.source_fingerprint.byte_size()
            || row.get::<_, i64>(7)? != timestamp_to_milliseconds(entry.source_fingerprint.modified_at())?
        {
            return Err(CatalogError::RenameSourceChanged { location_id });
        }
        // Reuse the exact post-publication evidence; the alias keeps its own asset/location identity.
        let mut alias = entry.clone();
        alias.location_id = location_id;
        alias.asset_id = asset_id;
        super::rename::stage_rename_catalogue_target(&mut stage, index, &alias, root, root_id)?;
        count += 1;
    }
    Ok(count)
}

pub fn refresh_staged_search_documents(transaction: &Transaction<'_>) -> Result<(), CatalogError> {
    let mut statement = transaction.prepare("SELECT root_id, asset_id FROM pending_rename_catalogue")?;
    let rows = statement.query_map([], |row| Ok((row.get::<_, Uuid>(0)?, row.get::<_, Uuid>(1)?)))?;
    let mut roots = BTreeMap::<Uuid, HashSet<Uuid>>::new();
    for row in rows {
        let (root, asset) = row?;
        roots.entry(root).or_default().insert(asset);
    }
    for (root, assets) in roots {
        super::scan::refresh_reconciled_search_documents(transaction, root, &assets)?;
    }
    Ok(())
}
