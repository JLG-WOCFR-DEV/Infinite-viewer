//! Manual collections.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use uuid::Uuid;

use crate::{
    BrowseClassificationFilter, BrowsePage, BrowseSort, CatalogError, CatalogStore,
    browse::MAX_BROWSE_LOCATION_KEYS, storage::sqlite_usize,
};

pub const MAX_COLLECTION_NAME_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualCollectionSummary {
    pub id: Uuid,
    pub name: String,
    pub asset_count: usize,
}

impl CatalogStore {
    /// Creates one top-level manual collection with a stable opaque identifier.
    ///
    /// # Errors
    ///
    /// Returns an error when the normalized name is empty, contains control characters, exceeds
    /// the durable bound, or the transaction fails.
    pub fn create_manual_collection(
        &mut self,
        name: &str,
        created_at: i64,
    ) -> Result<ManualCollectionSummary, CatalogError> {
        let name = normalized_collection_name(name)?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let sort_order = transaction.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1
             FROM collections
             WHERE parent_id IS NULL AND kind = 'manual'",
            [],
            |row| row.get::<_, i64>(0),
        )?;
        let id = Uuid::new_v4();
        transaction.execute(
            "INSERT INTO collections (
               id, parent_id, name, kind, query_json, sort_order, created_at, updated_at
             ) VALUES (?1, NULL, ?2, 'manual', NULL, ?3, ?4, ?4)",
            params![id, name, sort_order, created_at],
        )?;
        transaction.commit()?;
        Ok(ManualCollectionSummary {
            id,
            name,
            asset_count: 0,
        })
    }

    /// Lists top-level manual collections and their visible asset count for one catalogue root.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access fails or a count cannot be represented.
    pub fn list_manual_collections(
        &self,
        root_id: Uuid,
    ) -> Result<Vec<ManualCollectionSummary>, CatalogError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT
               collections.id,
               collections.name,
               (
                 SELECT COUNT(*)
                 FROM collection_items AS items
                 JOIN asset_locations AS locations ON locations.asset_id = items.asset_id
                 WHERE items.collection_id = collections.id
                   AND locations.root_id = ?1
                   AND locations.path_key_verified = 1
               ) AS asset_count
             FROM collections
             WHERE collections.parent_id IS NULL AND collections.kind = 'manual'
             ORDER BY collections.sort_order, collections.name COLLATE NOCASE, collections.id",
        )?;
        let rows = statement.query_map([root_id], |row| {
            Ok((
                row.get::<_, Uuid>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        let mut collections = Vec::new();
        for row in rows {
            let (id, name, asset_count) = row?;
            collections.push(ManualCollectionSummary {
                id,
                name,
                asset_count: usize::try_from(asset_count).map_err(|_| CatalogError::IntegerOverflow {
                    field: "manual collection asset count",
                })?,
            });
        }
        Ok(collections)
    }

    /// Deletes one manual collection without deleting its assets or locations.
    ///
    /// # Errors
    ///
    /// Returns an error when the `SQLite` write fails.
    pub fn delete_manual_collection(&self, collection_id: Uuid) -> Result<bool, CatalogError> {
        Ok(self.connection.execute(
            "DELETE FROM collections WHERE id = ?1 AND kind = 'manual'",
            [collection_id],
        )? > 0)
    }

    /// Adds the assets owned by opaque, verified root locations to one manual collection.
    ///
    /// Every requested location must still belong to the requested root. Existing memberships are
    /// idempotent and do not count as changes.
    ///
    /// # Errors
    ///
    /// Returns an error for an oversized request, an unknown capability or collection, or a failed
    /// transaction.
    pub fn add_locations_to_manual_collection(
        &mut self,
        root_id: Uuid,
        collection_id: Uuid,
        location_keys: &[Uuid],
        added_at: i64,
    ) -> Result<usize, CatalogError> {
        let requested_count = self.prepare_collection_location_request(location_keys)?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        require_manual_collection(&transaction, collection_id)?;
        verify_collection_location_request(&transaction, root_id, requested_count)?;
        let changed = transaction.execute(
            "WITH requested_assets AS (
               SELECT DISTINCT locations.asset_id
               FROM requested_collection_locations AS requested
               JOIN asset_locations AS locations ON locations.location_id = requested.location_id
               WHERE locations.root_id = ?1 AND locations.path_key_verified = 1
             ),
             positioned AS (
               SELECT asset_id, ROW_NUMBER() OVER (ORDER BY asset_id) - 1 AS position_offset
               FROM requested_assets
             ),
             next_position AS (
               SELECT COALESCE(MAX(position), -1) + 1 AS value
               FROM collection_items
               WHERE collection_id = ?2
             )
             INSERT OR IGNORE INTO collection_items (collection_id, asset_id, position, added_at)
             SELECT ?2, positioned.asset_id, next_position.value + positioned.position_offset, ?3
             FROM positioned CROSS JOIN next_position",
            params![root_id, collection_id, added_at],
        )?;
        if changed > 0 {
            transaction.execute(
                "UPDATE collections SET updated_at = ?2 WHERE id = ?1",
                params![collection_id, added_at],
            )?;
        }
        transaction.commit()?;
        Ok(changed)
    }

    /// Removes the assets owned by opaque, verified root locations from one manual collection.
    ///
    /// # Errors
    ///
    /// Returns an error for an oversized request, an unknown capability or collection, or a failed
    /// transaction.
    pub fn remove_locations_from_manual_collection(
        &mut self,
        root_id: Uuid,
        collection_id: Uuid,
        location_keys: &[Uuid],
        updated_at: i64,
    ) -> Result<usize, CatalogError> {
        let requested_count = self.prepare_collection_location_request(location_keys)?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        require_manual_collection(&transaction, collection_id)?;
        verify_collection_location_request(&transaction, root_id, requested_count)?;
        let changed = transaction.execute(
            "DELETE FROM collection_items
             WHERE collection_id = ?1
               AND asset_id IN (
                 SELECT DISTINCT locations.asset_id
                 FROM requested_collection_locations AS requested
                 JOIN asset_locations AS locations ON locations.location_id = requested.location_id
                 WHERE locations.root_id = ?2 AND locations.path_key_verified = 1
               )",
            params![collection_id, root_id],
        )?;
        if changed > 0 {
            transaction.execute(
                "UPDATE collections SET updated_at = ?2 WHERE id = ?1",
                params![collection_id, updated_at],
            )?;
        }
        transaction.commit()?;
        Ok(changed)
    }

    /// Loads one root-scoped page from a manual collection with optional classification filters.
    ///
    /// # Errors
    ///
    /// Returns an error when the collection is unavailable or browse validation fails.
    pub fn list_manual_collection_assets(
        &self,
        root_id: Uuid,
        collection_id: Uuid,
        filter: &BrowseClassificationFilter,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        require_manual_collection_on_connection(&self.connection, collection_id)?;
        self.list_sorted_manual_collection_assets(
            root_id,
            collection_id,
            filter,
            BrowseSort::default(),
            None,
            offset,
            limit,
        )
    }

    /// Loads one collection page using the caller-selected browse order as a tie-breaker.
    ///
    /// # Errors
    ///
    /// Returns an error when the collection is unavailable or browse validation fails.
    pub fn list_sorted_manual_collection_assets(
        &self,
        root_id: Uuid,
        collection_id: Uuid,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
        folder_prefix: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        require_manual_collection_on_connection(&self.connection, collection_id)?;
        self.list_scoped_browse_assets(
            root_id,
            Some(collection_id),
            filter,
            sort,
            folder_prefix,
            offset,
            limit,
        )
    }

    fn prepare_collection_location_request(&self, location_keys: &[Uuid]) -> Result<usize, CatalogError> {
        if location_keys.len() > MAX_BROWSE_LOCATION_KEYS {
            return Err(CatalogError::BrowseLocationLimitExceeded);
        }
        self.connection.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS requested_collection_locations (
               location_id BLOB PRIMARY KEY CHECK(length(location_id) = 16)
             ) WITHOUT ROWID;
             DELETE FROM requested_collection_locations;",
        )?;
        let mut insert = self.connection.prepare_cached(
            "INSERT INTO requested_collection_locations(location_id) VALUES (?1)
             ON CONFLICT(location_id) DO NOTHING",
        )?;
        let mut unique = 0;
        for location_key in location_keys {
            unique += insert.execute([location_key])?;
        }
        Ok(unique)
    }
}

fn normalized_collection_name(name: &str) -> Result<String, CatalogError> {
    let normalized = name.trim();
    let character_count = normalized.chars().count();
    if character_count == 0
        || character_count > MAX_COLLECTION_NAME_CHARS
        || normalized.chars().any(char::is_control)
    {
        return Err(CatalogError::InvalidCollectionName);
    }
    Ok(normalized.to_owned())
}

fn require_manual_collection(transaction: &Transaction<'_>, collection_id: Uuid) -> Result<(), CatalogError> {
    let exists = transaction
        .query_row(
            "SELECT 1 FROM collections WHERE id = ?1 AND kind = 'manual'",
            [collection_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if exists {
        Ok(())
    } else {
        Err(CatalogError::ManualCollectionNotFound(collection_id))
    }
}

fn require_manual_collection_on_connection(
    connection: &Connection,
    collection_id: Uuid,
) -> Result<(), CatalogError> {
    let exists = connection
        .query_row(
            "SELECT 1 FROM collections WHERE id = ?1 AND kind = 'manual'",
            [collection_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if exists {
        Ok(())
    } else {
        Err(CatalogError::ManualCollectionNotFound(collection_id))
    }
}

fn verify_collection_location_request(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    requested_count: usize,
) -> Result<(), CatalogError> {
    let resolved_count = transaction.query_row(
        "SELECT COUNT(*)
         FROM requested_collection_locations AS requested
         JOIN asset_locations AS locations ON locations.location_id = requested.location_id
         WHERE locations.root_id = ?1 AND locations.path_key_verified = 1",
        [root_id],
        |row| row.get::<_, i64>(0),
    )?;
    if resolved_count == sqlite_usize(requested_count, "manual collection location count")? {
        Ok(())
    } else {
        Err(CatalogError::AssetLocationNotFound)
    }
}
