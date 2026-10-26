use super::{CatalogError, CatalogStore, params};
use uuid::Uuid;

impl CatalogStore {
    /// Marks the selected physical file and its overlapping catalogue aliases unavailable or restored.
    /// Distinct copies keep their availability. Location identities and board references remain durable.
    ///
    /// # Errors
    /// Rejects unverified or mismatched capabilities and reports transaction failures.
    pub fn set_file_location_missing(
        &mut self,
        asset_id: Uuid,
        location_key: Uuid,
        missing: bool,
        updated_at: i64,
    ) -> Result<(), CatalogError> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        set_missing_in_transaction(&tx, asset_id, location_key, missing, updated_at)?;
        tx.commit()?;
        Ok(())
    }
}

pub fn set_missing_in_transaction(
    tx: &rusqlite::Transaction<'_>,
    asset_id: Uuid,
    location_key: Uuid,
    missing: bool,
    updated_at: i64,
) -> Result<(), CatalogError> {
    let absolute_key = tx
        .query_row(
            "SELECT atlas_query_absolute_path(roots.path_key, locations.relative_path_key)
             FROM asset_locations locations JOIN roots ON roots.id = locations.root_id
             WHERE locations.location_id = ?1 AND locations.asset_id = ?2
               AND locations.path_key_verified = 1 AND roots.path_key_verified = 1",
            params![location_key, asset_id],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .map_err(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => CatalogError::AssetLocationNotFound,
            other => CatalogError::from(other),
        })?;
    let affected = {
        let mut statement = tx.prepare(
            "SELECT DISTINCT locations.asset_id FROM asset_locations locations
                 JOIN roots ON roots.id = locations.root_id
                 WHERE locations.path_key_verified = 1 AND roots.path_key_verified = 1
                   AND atlas_query_absolute_path(roots.path_key, locations.relative_path_key) = ?1",
        )?;
        statement
            .query_map([&absolute_key], |row| row.get::<_, Uuid>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    tx.execute(
        "UPDATE asset_locations SET file_action_missing = ?2
             WHERE location_id IN (
               SELECT locations.location_id FROM asset_locations locations
               JOIN roots ON roots.id = locations.root_id
               WHERE locations.path_key_verified = 1 AND roots.path_key_verified = 1
                 AND atlas_query_absolute_path(roots.path_key, locations.relative_path_key) = ?1
             ) AND file_action_missing != ?2",
        params![absolute_key, super::storage::bool_as_integer(missing)],
    )?;
    for id in affected {
        tx.execute(
            "UPDATE assets SET missing = NOT EXISTS (
                   SELECT 1 FROM asset_locations WHERE asset_id = ?1
                     AND path_key_verified = 1 AND file_action_missing = 0
                 ), updated_at = ?2 WHERE id = ?1",
            params![id, updated_at],
        )?;
    }
    Ok(())
}
