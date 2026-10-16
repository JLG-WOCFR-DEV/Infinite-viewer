//! Explicit source membership and bounded, native aggregate catalogue queries.

use std::cmp::Ordering;
use std::collections::HashSet;

use atlas_native_file_id::NativeFileIdKey;
use atlas_native_path_key::{NativePathKey, NativePathKind};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, functions::FunctionFlags, params};
use uuid::Uuid;

use super::{
    BrowseAssetRecord, BrowseClassificationFilter, BrowseLayoutAsset, BrowseSort, BrowseSortDirection,
    BrowseSortField, CatalogError, CatalogStore, StoredBrowseAsset, sqlite_integer, sqlite_usize,
    stored_browse_asset_from_row,
};

pub const MAX_CHOSEN_SOURCES: usize = 24;
const MAX_QUERY_PAGE_SIZE: usize = 5_000;

#[path = "source_query/board-append.rs"]
mod board_append;
pub use board_append::resolve as board_append_assets;
pub use selection::MAX_SOURCE_SELECTION_ITEMS;
mod search;
mod selection;
pub use selection::{SourceQuerySelection, SourceQuerySelectionRequest};

#[derive(Debug, Clone, Copy)]
pub struct SourceQuerySearchRequest<'a> {
    pub query_id: Uuid,
    pub expected_revision: u64,
    pub query: &'a str,
    pub filter: &'a BrowseClassificationFilter,
    pub sort: BrowseSort,
    pub offset: usize,
    pub limit: usize,
}

/// Search hits retain their global ordinal in the navigable source view.
/// Native path evidence stays inside the core; map to a dedicated IPC DTO.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceQuerySearchPage {
    pub query_id: Uuid,
    pub revision: u64,
    pub query: String,
    pub offset: usize,
    pub total: usize,
    pub context_total: usize,
    pub catalog_total: usize,
    pub items: Vec<SourceQueryItem>,
}

fn choose_sources_in_transaction(
    tx: &Connection,
    sources: &[(Uuid, String)],
    chosen_at_ms: i64,
) -> Result<(), CatalogError> {
    let count: i64 = tx.query_row("SELECT COUNT(*) FROM chosen_sources", [], |row| row.get(0))?;
    let count = usize::try_from(count).map_err(|_| CatalogError::MalformedSourceQuery)?;
    let mut additions = 0;
    for (id, _) in sources {
        let verified: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM roots WHERE id = ?1 AND path_key_verified = 1 AND path_key IS NOT NULL)",
            [id], |row| row.get(0),
        )?;
        if !verified {
            return Err(CatalogError::RootNotFound(*id));
        }
        let chosen: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM chosen_sources WHERE root_id = ?1)",
            [id],
            |row| row.get(0),
        )?;
        additions += usize::from(!chosen);
    }
    if count + additions > MAX_CHOSEN_SOURCES {
        return Err(CatalogError::ChosenSourceLimitExceeded);
    }
    let mut position: i64 = tx.query_row(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM chosen_sources",
        [],
        |row| row.get(0),
    )?;
    for (id, name) in sources {
        let added = tx.execute(
            "INSERT INTO chosen_sources(root_id, name, position, chosen_at_ms) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(root_id) DO NOTHING",
            params![id, name.trim(), position, chosen_at_ms],
        )?;
        position += i64::try_from(added).map_err(|_| CatalogError::MalformedSourceQuery)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenSource {
    pub root_id: Uuid,
    pub name: String,
    pub position: usize,
    pub chosen_at_ms: i64,
}

/// Private native evidence supplied by folder admission, without enumerating images.
/// Intentionally not serializable; use opaque source identities at the IPC boundary.
#[derive(Debug, Clone)]
pub struct SourceFolderCandidate {
    pub provisional_root_id: Uuid,
    pub path_key: NativePathKey,
    pub file_id_key: Option<NativeFileIdKey>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenSourceBatch {
    pub source_ids: Vec<Uuid>,
    pub chosen_sources: Vec<ChosenSource>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceQuery {
    pub query_id: Uuid,
    pub revision: u64,
    pub source_ids: Vec<Uuid>,
}

// These core records intentionally do not implement Serialize: BrowseAssetRecord
// contains private native path evidence. IPC must use a dedicated path-free DTO.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceQueryItem {
    pub item_id: Uuid,
    pub layout_index: usize,
    pub asset: BrowseAssetRecord,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SourceQueryPage {
    pub query_id: Uuid,
    pub revision: u64,
    pub offset: usize,
    pub total: usize,
    pub catalog_total: usize,
    pub items: Vec<SourceQueryItem>,
}

/// Complete native layout metadata. Display identity and real resource identity remain distinct.
/// Deliberately not serializable: only bounded resident pages belong at the IPC boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceQueryLayoutItem {
    pub item_id: Uuid,
    pub root_id: Uuid,
    pub asset: BrowseLayoutAsset,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SourceQueryLayout {
    pub query_id: Uuid,
    pub revision: u64,
    pub catalog_total: usize,
    pub items: Vec<SourceQueryLayoutItem>,
}

impl CatalogStore {
    /// Runs a native consumer while the verified query revision cannot change.
    ///
    /// The short immediate transaction fences all writers, including content-triggered
    /// revisions. The consumer must not perform catalogue writes or wait for external I/O.
    /// Complete layout reads and pixel decoding belong outside this boundary.
    ///
    /// # Errors
    /// Rejects stale/malformed revisions before invoking the consumer, and reports `SQLite` failures.
    pub fn with_source_query_revision<T>(
        &mut self,
        query_id: Uuid,
        expected_revision: u64,
        consume: impl FnOnce() -> T,
    ) -> Result<T, CatalogError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_revision(&tx, query_id, expected_revision)?;
        let result = consume();
        tx.commit()?;
        Ok(result)
    }

    /// Loads the complete globally ordered result for native layout, without paging away distant identities.
    /// Keeps file paths, previews and pixels out of the returned metadata and binds display IDs atomically.
    ///
    /// # Errors
    /// Rejects stale revisions, invalid ratings and malformed catalogue metadata without partial bindings.
    pub fn source_query_layout(
        &mut self,
        query_id: Uuid,
        expected_revision: u64,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
    ) -> Result<SourceQueryLayout, CatalogError> {
        if let Some(rating) = filter.minimum_rating
            && !(1..=5).contains(&rating)
        {
            return Err(CatalogError::InvalidMinimumBrowseRating(rating));
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_revision(&tx, query_id, expected_revision)?;
        let catalog_total: i64 = tx.query_row(
            &format!("{QUERY_BASE} SELECT COUNT(DISTINCT absolute_key) FROM catalogue"),
            [query_id],
            |row| row.get(0),
        )?;
        let sql = format!("{QUERY_SCOPED}
            SELECT assets.id, locations.root_id, locations.location_id, assets.width, assets.height,
                COALESCE(geometry.quarter_turns, 0), COALESCE(geometry.crop_width, 1.0), COALESCE(geometry.crop_height, 1.0), representative.absolute_key
            FROM representative JOIN assets ON assets.id = representative.asset_id
            JOIN asset_locations locations ON locations.location_id = representative.location_id
            LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
            WHERE {QUERY_FILTER} ORDER BY {}, representative.source_order, locations.location_id", query_order(sort));
        let rows = {
            let mut statement = tx.prepare(&sql)?;
            statement
                .query_map(
                    params![
                        query_id,
                        filter.minimum_rating,
                        filter.favorite_only,
                        filter.label.as_deref()
                    ],
                    |row| {
                        Ok((
                            row.get::<_, Uuid>(1)?,
                            BrowseLayoutAsset {
                                asset_id: row.get(0)?,
                                location_key: row.get(2)?,
                                width: row.get(3)?,
                                height: row.get(4)?,
                                quarter_turns: row.get(5)?,
                                crop_width: row.get(6)?,
                                crop_height: row.get(7)?,
                                canvas_rect: None,
                            },
                            row.get::<_, Vec<u8>>(8)?,
                        ))
                    },
                )?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut items = Vec::with_capacity(rows.len());
        let mut bindings = Vec::with_capacity(rows.len());
        for (root_id, asset, absolute_key) in rows {
            let item_id = resolve_item_id(&tx, query_id, &absolute_key, asset.location_key)?;
            items.push(SourceQueryLayoutItem {
                item_id,
                root_id,
                asset,
            });
            bindings.push(absolute_key);
        }
        for (item, key) in items.iter().zip(&bindings) {
            tx.execute("UPDATE source_query_items SET absolute_path_key = NULL WHERE query_id = ?1 AND item_id = ?2 AND absolute_path_key IS NOT ?3", params![query_id, item.item_id, key])?;
        }
        for (item, key) in items.iter().zip(bindings) {
            bind_item_identity(
                &tx,
                query_id,
                &key,
                item.item_id,
                item.asset.location_key,
                item.root_id,
            )?;
        }
        tx.commit()?;
        Ok(SourceQueryLayout {
            query_id,
            revision: expected_revision,
            catalog_total: usize::try_from(catalog_total).map_err(|_| CatalogError::MalformedSourceQuery)?,
            items,
        })
    }

    /// Whether an explicit selection has replaced automatic legacy restoration.
    /// Remains true after removing the last chosen source.
    ///
    /// # Errors
    /// Returns a database error if the selection state cannot be read.
    pub fn source_selection_initialized(&self) -> Result<bool, CatalogError> {
        Ok(self.connection.query_row(
            "SELECT initialized FROM source_selection_state WHERE singleton = 1",
            [],
            |row| row.get(0),
        )?)
    }

    /// Resolves and chooses an entire explicit folder batch in one transaction.
    /// Reuses scan identity resolution, including moved and replaced directories.
    /// Does not enumerate files, begin a scan or create a recent-library entry.
    ///
    /// # Errors
    /// Rejects empty/oversized batches, duplicate paths/identities, invalid names,
    /// ambiguous directory identities and the global choice limit without partial writes.
    pub fn choose_source_folders(
        &mut self,
        folders: &[SourceFolderCandidate],
        chosen_at_ms: i64,
    ) -> Result<ChosenSourceBatch, CatalogError> {
        if folders.is_empty() || folders.len() > MAX_CHOSEN_SOURCES {
            return Err(CatalogError::InvalidSourceQueryMembership);
        }
        if folders.iter().any(|folder| !valid_name(&folder.name)) {
            return Err(CatalogError::InvalidChosenSourceName);
        }
        let unique_paths = folders
            .iter()
            .map(|folder| folder.path_key.as_blob())
            .collect::<HashSet<_>>();
        if unique_paths.len() != folders.len() {
            return Err(CatalogError::InvalidSourceQueryMembership);
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sources = folders
            .iter()
            .map(|folder| {
                super::resolve_scan_root_in_transaction(
                    &tx,
                    folder.provisional_root_id,
                    &folder.path_key,
                    folder.file_id_key.as_ref(),
                    &folder.path_key.display_lossy(),
                    chosen_at_ms,
                )
                .map(|root_id| (root_id, folder.name.clone()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let source_ids = sources.iter().map(|(id, _)| *id).collect::<Vec<_>>();
        validate_membership(&source_ids)?;
        choose_sources_in_transaction(&tx, &sources, chosen_at_ms)?;
        let chosen_sources = read_chosen_sources(&tx)?;
        tx.commit()?;
        Ok(ChosenSourceBatch {
            source_ids,
            chosen_sources,
        })
    }

    /// Chooses verified catalogue roots atomically, preserving caller order.
    ///
    /// # Errors
    /// Rejects unknown roots, duplicates, unsafe names and the 24-source limit before any write.
    pub fn choose_sources(
        &mut self,
        sources: &[(Uuid, String)],
        chosen_at_ms: i64,
    ) -> Result<Vec<ChosenSource>, CatalogError> {
        let ids = sources.iter().map(|(id, _)| *id).collect::<Vec<_>>();
        validate_membership(&ids)?;
        if sources.iter().any(|(_, name)| !valid_name(name)) {
            return Err(CatalogError::InvalidChosenSourceName);
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        choose_sources_in_transaction(&tx, sources, chosen_at_ms)?;
        let chosen = read_chosen_sources(&tx)?;
        tx.commit()?;
        Ok(chosen)
    }

    /// Lists explicitly chosen sources without filtering out disconnected paths.
    ///
    /// # Errors
    /// Returns an error for malformed stored data or a `SQLite` read failure.
    pub fn chosen_sources(&self) -> Result<Vec<ChosenSource>, CatalogError> {
        read_chosen_sources(&self.connection)
    }

    /// Removes only a chosen source and its query membership; preserves catalogue and originals.
    ///
    /// # Errors
    /// Returns an error if a transaction or revision update fails.
    pub fn remove_chosen_source(&mut self, root_id: Uuid, updated_at_ms: i64) -> Result<bool, CatalogError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let chosen: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM chosen_sources WHERE root_id = ?1)",
            [root_id],
            |row| row.get(0),
        )?;
        if !chosen {
            tx.commit()?;
            return Ok(false);
        }
        tx.execute(
            "UPDATE source_queries SET revision = revision + 1, updated_at_ms = ?2
             WHERE id IN (SELECT query_id FROM source_query_members WHERE root_id = ?1)",
            params![root_id, updated_at_ms],
        )?;
        tx.execute(
            "UPDATE source_query_items SET location_id = NULL, root_id = NULL WHERE root_id = ?1",
            [root_id],
        )?;
        let removed = tx.execute("DELETE FROM chosen_sources WHERE root_id = ?1", [root_id])? != 0;
        tx.commit()?;
        Ok(removed)
    }

    /// Creates a persistent aggregate from explicitly chosen sources, never by importing a fake root.
    ///
    /// # Errors
    /// Rejects empty, duplicate or unknown membership, and reports `SQLite` failures atomically.
    pub fn create_source_query(
        &mut self,
        source_ids: &[Uuid],
        created_at_ms: i64,
    ) -> Result<SourceQuery, CatalogError> {
        validate_membership(source_ids)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        validate_chosen(&tx, source_ids)?;
        let id = Uuid::new_v4();
        tx.execute(
            "INSERT INTO source_queries(id, created_at_ms, updated_at_ms) VALUES (?1, ?2, ?2)",
            params![id, created_at_ms],
        )?;
        insert_members(&tx, id, source_ids)?;
        let query = read_query(&tx, id)?;
        tx.commit()?;
        Ok(query)
    }

    /// Reads the stable membership and revision of one source query.
    ///
    /// # Errors
    /// Returns an error for an unknown query or malformed catalogue data.
    pub fn source_query(&self, query_id: Uuid) -> Result<SourceQuery, CatalogError> {
        read_query(&self.connection, query_id)
    }

    /// Replaces membership in one revision-checked transaction.
    ///
    /// # Errors
    /// Rejects stale revisions and invalid membership without changing any query or item identity.
    pub fn set_source_query_members(
        &mut self,
        query_id: Uuid,
        expected_revision: u64,
        source_ids: &[Uuid],
        updated_at_ms: i64,
    ) -> Result<SourceQuery, CatalogError> {
        validate_membership(source_ids)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let previous = check_revision(&tx, query_id, expected_revision)?;
        validate_chosen(&tx, source_ids)?;
        if previous.source_ids == source_ids {
            return Ok(previous);
        }
        tx.execute("DELETE FROM source_query_members WHERE query_id = ?1", [query_id])?;
        insert_members(&tx, query_id, source_ids)?;
        tx.execute(
            "UPDATE source_query_items SET location_id = NULL, root_id = NULL
             WHERE query_id = ?1 AND root_id NOT IN (SELECT root_id FROM source_query_members WHERE query_id = ?1)",
            [query_id],
        )?;
        tx.execute(
            "UPDATE source_queries SET revision = revision + 1, updated_at_ms = ?2 WHERE id = ?1",
            params![query_id, updated_at_ms],
        )?;
        let query = read_query(&tx, query_id)?;
        tx.commit()?;
        Ok(query)
    }

    /// Pages the complete native query, with natural sorting, depth, filters and overlap deduplication.
    ///
    /// # Errors
    /// Rejects invalid limits, stale query revisions or malformed native paths. Item identities and the
    /// result snapshot are committed atomically; no original file is read or changed.
    pub fn source_query_page(
        &mut self,
        query_id: Uuid,
        expected_revision: u64,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
        offset: usize,
        limit: usize,
    ) -> Result<SourceQueryPage, CatalogError> {
        if limit == 0 || limit > MAX_QUERY_PAGE_SIZE {
            return Err(CatalogError::InvalidSourceQueryPage);
        }
        if let Some(rating) = filter.minimum_rating
            && !(1..=5).contains(&rating)
        {
            return Err(CatalogError::InvalidMinimumBrowseRating(rating));
        }
        let query_offset = sqlite_usize(offset, "source query offset")?;
        let query_limit = sqlite_usize(limit, "source query limit")?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_revision(&tx, query_id, expected_revision)?;
        let catalog_total: i64 = tx.query_row(
            &format!("{QUERY_BASE} SELECT COUNT(DISTINCT absolute_key) FROM catalogue"),
            [query_id],
            |row| row.get(0),
        )?;
        let total: i64 = tx.query_row(
            &format!("{QUERY_SCOPED} SELECT COUNT(*) FROM representative JOIN assets ON assets.id = representative.asset_id WHERE {QUERY_FILTER}"),
            params![query_id, filter.minimum_rating, filter.favorite_only, filter.label.as_deref()], |row| row.get(0),
        )?;
        let catalog_total = usize::try_from(catalog_total).map_err(|_| CatalogError::MalformedSourceQuery)?;
        let total = usize::try_from(total).map_err(|_| CatalogError::MalformedSourceQuery)?;
        let rows = query_rows(&tx, query_id, filter, sort, query_offset, query_limit)?;
        let mut items = Vec::with_capacity(rows.len());
        let mut bindings = Vec::with_capacity(rows.len());
        for (index, (stored, absolute_key)) in rows.into_iter().enumerate() {
            let asset = stored.try_into_browse_asset()?;
            let item_id = resolve_item_id(&tx, query_id, &absolute_key, asset.location_key)?;
            bindings.push(absolute_key);
            items.push(SourceQueryItem {
                item_id,
                layout_index: offset + index,
                asset,
            });
        }
        // Clear the bounded page's old path bindings first so rename cycles do not collide.
        for (item, absolute_key) in items.iter().zip(&bindings) {
            tx.execute("UPDATE source_query_items SET absolute_path_key = NULL WHERE query_id = ?1 AND item_id = ?2 AND absolute_path_key IS NOT ?3",
                params![query_id, item.item_id, absolute_key])?;
        }
        for (item, absolute_key) in items.iter().zip(bindings) {
            bind_item(&tx, query_id, &absolute_key, item)?;
        }
        tx.commit()?;
        Ok(SourceQueryPage {
            query_id,
            revision: expected_revision,
            offset,
            total,
            catalog_total,
            items,
        })
    }

    /// Resolves a bounded display selection in its current global view, including off-page items.
    /// Catalogue identities and global indices remain authoritative; no filesystem reads occur here.
    ///
    /// # Errors
    /// Rejects stale revisions, duplicate/unknown display IDs and selections outside the requested filter.
    pub fn source_query_items(
        &mut self,
        query_id: Uuid,
        expected_revision: u64,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
        item_ids: &[Uuid],
    ) -> Result<Vec<SourceQueryItem>, CatalogError> {
        if item_ids.is_empty()
            || item_ids.len() > MAX_QUERY_PAGE_SIZE
            || item_ids.iter().copied().collect::<HashSet<_>>().len() != item_ids.len()
        {
            return Err(CatalogError::InvalidSourceQueryItems);
        }
        if let Some(rating) = filter.minimum_rating
            && !(1..=5).contains(&rating)
        {
            return Err(CatalogError::InvalidMinimumBrowseRating(rating));
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_revision(&tx, query_id, expected_revision)?;
        prepare_item_requests(&tx, item_ids)?;
        // Location binding wins over path binding, matching resolve_item_id during rename cycles.
        let sql = format!("{QUERY_SCOPED}, ordered_scope AS (
          SELECT locations.location_id,
            ROW_NUMBER() OVER (ORDER BY {}, representative.source_order, locations.location_id) - 1 AS layout_index,
            COALESCE(direct.item_id, by_path.item_id) AS item_id
          {QUERY_ITEM_BINDINGS}
          WHERE {QUERY_FILTER}
        ) SELECT {QUERY_ASSET_COLUMNS}, ordered_scope.layout_index, requests.item_id
        {QUERY_ASSET_JOINS}
        JOIN ordered_scope ON ordered_scope.location_id = locations.location_id
        JOIN source_query_item_requests requests ON requests.item_id = ordered_scope.item_id
        ORDER BY requests.position", query_order(sort));
        let rows = {
            let mut statement = tx.prepare(&sql)?;
            statement
                .query_map(
                    params![
                        query_id,
                        filter.minimum_rating,
                        filter.favorite_only,
                        filter.label.as_deref()
                    ],
                    |row| {
                        Ok((
                            stored_browse_asset_from_row(row, 0)?,
                            row.get::<_, Vec<u8>>(24)?,
                            row.get::<_, i64>(25)?,
                            row.get::<_, Uuid>(26)?,
                        ))
                    },
                )?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut items = Vec::with_capacity(rows.len());
        let mut keys = Vec::with_capacity(rows.len());
        for (stored, key, index, item_id) in rows {
            items.push(SourceQueryItem {
                item_id,
                layout_index: usize::try_from(index).map_err(|_| CatalogError::MalformedSourceQuery)?,
                asset: stored.try_into_browse_asset()?,
            });
            keys.push(key);
        }
        if items.len() != item_ids.len() {
            let found = items.iter().map(|item| item.item_id).collect::<HashSet<_>>();
            let item_id = item_ids
                .iter()
                .find(|id| !found.contains(id))
                .copied()
                .ok_or(CatalogError::MalformedSourceQuery)?;
            return Err(CatalogError::SourceQueryItemNotFound { query_id, item_id });
        }
        // Refresh representatives only after the complete selection was resolved successfully.
        // Clear changed bindings first so rename cycles cannot transfer another item's identity.
        for (item, key) in items.iter().zip(&keys) {
            tx.execute("UPDATE source_query_items SET absolute_path_key = NULL WHERE query_id = ?1 AND item_id = ?2 AND absolute_path_key IS NOT ?3", params![query_id, item.item_id, key])?;
        }
        for (item, key) in items.iter().zip(&keys) {
            bind_item(&tx, query_id, key, item)?;
        }
        tx.execute("DELETE FROM source_query_item_requests", [])?;
        tx.commit()?;
        Ok(items)
    }
}

fn prepare_item_requests(tx: &Connection, item_ids: &[Uuid]) -> Result<(), CatalogError> {
    tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS source_query_item_requests(position INTEGER PRIMARY KEY, item_id BLOB NOT NULL UNIQUE); DELETE FROM source_query_item_requests;")?;
    {
        let mut insert =
            tx.prepare("INSERT INTO source_query_item_requests(position,item_id) VALUES (?1,?2)")?;
        for (position, item_id) in item_ids.iter().enumerate() {
            insert.execute(params![sqlite_usize(position, "source item position")?, item_id])?;
        }
    }
    Ok(())
}

const QUERY_BASE: &str = "WITH catalogue AS (
 SELECT locations.location_id, locations.asset_id, members.position AS source_order,
        roots.preferred_scan_depth, locations.relative_path_key,
        atlas_query_absolute_path(roots.path_key, locations.relative_path_key) AS absolute_key,
        atlas_query_file_name(locations.relative_path_key) AS file_name
 FROM source_query_members members
 JOIN roots ON roots.id = members.root_id
 JOIN asset_locations locations ON locations.root_id = roots.id
 JOIN assets ON assets.id = locations.asset_id
 WHERE members.query_id = ?1 AND roots.path_key_verified = 1 AND locations.path_key_verified = 1
   AND locations.relative_path_key IS NOT NULL AND assets.missing = 0 AND locations.file_action_missing = 0
)";
const QUERY_SCOPED: &str = "WITH catalogue AS (
 SELECT locations.location_id, locations.asset_id, members.position AS source_order,
        roots.preferred_scan_depth, locations.relative_path_key,
        atlas_query_absolute_path(roots.path_key, locations.relative_path_key) AS absolute_key,
        atlas_query_file_name(locations.relative_path_key) AS file_name
 FROM source_query_members members
 JOIN roots ON roots.id = members.root_id
 JOIN asset_locations locations ON locations.root_id = roots.id
 JOIN assets ON assets.id = locations.asset_id
 WHERE members.query_id = ?1 AND roots.path_key_verified = 1 AND locations.path_key_verified = 1
   AND locations.relative_path_key IS NOT NULL AND assets.missing = 0 AND locations.file_action_missing = 0
), ranked AS (
 SELECT *, ROW_NUMBER() OVER (PARTITION BY absolute_key ORDER BY source_order, location_id) AS occurrence
 FROM catalogue WHERE preferred_scan_depth = 'recursive' OR atlas_query_relative_depth(relative_path_key) = 1
), representative AS (SELECT * FROM ranked WHERE occurrence = 1)";
// Shared by global view lookup and identity-only board append: location binding wins.
const QUERY_ITEM_BINDINGS: &str = "FROM representative
          JOIN asset_locations locations ON locations.location_id = representative.location_id
          JOIN assets ON assets.id = representative.asset_id
          LEFT JOIN source_query_items direct ON direct.query_id = ?1 AND direct.location_id = locations.location_id
          LEFT JOIN source_query_items by_path ON by_path.query_id = ?1 AND by_path.absolute_path_key = representative.absolute_key
            AND (by_path.location_id IS NULL OR EXISTS (
              SELECT 1 FROM asset_locations previous JOIN roots previous_root ON previous_root.id = previous.root_id
              WHERE previous.location_id = by_path.location_id AND previous_root.path_key_verified = 1 AND previous.path_key_verified = 1
                AND atlas_query_absolute_path(previous_root.path_key, previous.relative_path_key) = representative.absolute_key))";

const QUERY_FILTER: &str = "(?2 IS NULL OR assets.rating >= ?2) AND (?3 = 0 OR assets.favorite = 1) AND (?4 IS NULL OR assets.label = ?4)";
const QUERY_ASSET_COLUMNS: &str = "assets.id, locations.root_id, COALESCE(roots.path_display, roots.path),
        locations.relative_path, assets.media_type, assets.width, assets.height,
        assets.rating, assets.favorite, assets.label, assets.missing, assets.geometry_revision,
        COALESCE(geometry.quarter_turns, 0), COALESCE(geometry.straighten_degrees, 0),
        geometry.crop_x, geometry.crop_y, geometry.crop_width, geometry.crop_height,
        (SELECT cache.relative_path FROM cache_entries cache
         WHERE cache.asset_id = assets.id AND cache.source_location_id = locations.location_id
           AND cache.representation = 'preview' AND cache.geometry_revision = assets.geometry_revision
           AND cache.source_file_id_key IS locations.file_id_key
           AND cache.source_byte_size = locations.byte_size AND cache.source_modified_at = locations.modified_at
           AND instr(cache.relative_path, '/decoder-2/') > 0
         ORDER BY ABS(cache.lod - 160), cache.created_at DESC LIMIT 1),
        locations.location_id, NULL, NULL, NULL, NULL, representative.absolute_key";
const QUERY_ASSET_JOINS: &str = "FROM representative
 JOIN asset_locations locations ON locations.location_id = representative.location_id
 JOIN assets ON assets.id = representative.asset_id
 JOIN roots ON roots.id = locations.root_id
 LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id";

fn query_rows(
    connection: &Connection,
    query_id: Uuid,
    filter: &BrowseClassificationFilter,
    sort: BrowseSort,
    offset: i64,
    limit: i64,
) -> Result<Vec<(StoredBrowseAsset, Vec<u8>)>, CatalogError> {
    let sql = format!(
        "{QUERY_SCOPED} SELECT {QUERY_ASSET_COLUMNS} {QUERY_ASSET_JOINS} WHERE {QUERY_FILTER}
         ORDER BY {}, representative.source_order, locations.location_id LIMIT ?5 OFFSET ?6",
        query_order(sort),
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(
        params![
            query_id,
            filter.minimum_rating,
            filter.favorite_only,
            filter.label.as_deref(),
            limit,
            offset
        ],
        |row| Ok((stored_browse_asset_from_row(row, 0)?, row.get::<_, Vec<u8>>(24)?)),
    )?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn validate_membership(ids: &[Uuid]) -> Result<(), CatalogError> {
    if ids.is_empty()
        || ids.len() > MAX_CHOSEN_SOURCES
        || ids.iter().copied().collect::<HashSet<_>>().len() != ids.len()
    {
        return Err(CatalogError::InvalidSourceQueryMembership);
    }
    Ok(())
}
fn valid_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty() && trimmed.chars().count() <= 80 && !name.chars().any(char::is_control)
}
fn validate_chosen(connection: &Connection, ids: &[Uuid]) -> Result<(), CatalogError> {
    for id in ids {
        let chosen: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM chosen_sources WHERE root_id = ?1)",
            [id],
            |row| row.get(0),
        )?;
        if !chosen {
            return Err(CatalogError::SourceNotChosen(*id));
        }
    }
    Ok(())
}
fn insert_members(connection: &Connection, query_id: Uuid, ids: &[Uuid]) -> Result<(), CatalogError> {
    for (position, id) in ids.iter().enumerate() {
        connection.execute(
            "INSERT INTO source_query_members(query_id, root_id, position) VALUES (?1, ?2, ?3)",
            params![query_id, id, sqlite_usize(position, "source position")?],
        )?;
    }
    Ok(())
}
fn read_query(connection: &Connection, query_id: Uuid) -> Result<SourceQuery, CatalogError> {
    let revision: Option<i64> = connection
        .query_row(
            "SELECT revision FROM source_queries WHERE id = ?1",
            [query_id],
            |row| row.get(0),
        )
        .optional()?;
    let revision = revision.ok_or(CatalogError::SourceQueryNotFound(query_id))?;
    let revision = u64::try_from(revision).map_err(|_| CatalogError::MalformedSourceQuery)?;
    let mut statement = connection
        .prepare_cached("SELECT root_id FROM source_query_members WHERE query_id = ?1 ORDER BY position")?;
    let source_ids = statement
        .query_map([query_id], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(SourceQuery {
        query_id,
        revision,
        source_ids,
    })
}
fn check_revision(
    connection: &Connection,
    query_id: Uuid,
    expected: u64,
) -> Result<SourceQuery, CatalogError> {
    sqlite_integer(expected, "source query revision")?;
    let query = read_query(connection, query_id)?;
    if query.revision != expected {
        return Err(CatalogError::SourceQueryRevisionConflict {
            query_id,
            expected,
            actual: query.revision,
        });
    }
    Ok(query)
}
fn resolve_item_id(
    connection: &Connection,
    query_id: Uuid,
    absolute_key: &[u8],
    location_key: Uuid,
) -> Result<Uuid, CatalogError> {
    let existing: Option<Uuid> = connection
        .query_row(
            "SELECT item_id FROM source_query_items WHERE query_id = ?1 AND location_id = ?2",
            params![query_id, location_key],
            |row| row.get(0),
        )
        .optional()?;
    let existing = if existing.is_some() {
        existing
    } else {
        connection
            .query_row(
                "SELECT items.item_id FROM source_query_items items
                 LEFT JOIN asset_locations locations ON locations.location_id = items.location_id
                 LEFT JOIN roots ON roots.id = locations.root_id
                 WHERE items.query_id = ?1 AND items.absolute_path_key = ?2
                   AND (items.location_id IS NULL OR
                     (roots.path_key_verified = 1 AND locations.path_key_verified = 1 AND
                      atlas_query_absolute_path(roots.path_key, locations.relative_path_key) = ?2))",
                params![query_id, absolute_key],
                |row| row.get(0),
            )
            .optional()?
    };
    Ok(existing.unwrap_or_else(Uuid::new_v4))
}

fn bind_item(
    connection: &Connection,
    query_id: Uuid,
    absolute_key: &[u8],
    item: &SourceQueryItem,
) -> Result<(), CatalogError> {
    bind_item_identity(
        connection,
        query_id,
        absolute_key,
        item.item_id,
        item.asset.location_key,
        item.asset.root_id,
    )
}

fn bind_item_identity(
    connection: &Connection,
    query_id: Uuid,
    absolute_key: &[u8],
    item_id: Uuid,
    location_key: Uuid,
    root_id: Uuid,
) -> Result<(), CatalogError> {
    connection.execute(
        "UPDATE source_query_items SET absolute_path_key = NULL
         WHERE query_id = ?1 AND absolute_path_key = ?2 AND item_id != ?3",
        params![query_id, absolute_key, item_id],
    )?;
    connection.execute(
        "INSERT INTO source_query_items(query_id, item_id, absolute_path_key, location_id, root_id) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(query_id, item_id) DO UPDATE SET absolute_path_key = excluded.absolute_path_key, location_id = excluded.location_id, root_id = excluded.root_id
         WHERE source_query_items.absolute_path_key IS NOT excluded.absolute_path_key OR source_query_items.location_id IS NOT excluded.location_id OR source_query_items.root_id IS NOT excluded.root_id",
        params![query_id, item_id, absolute_key, location_key, root_id],
    )?;
    Ok(())
}

const fn query_order(sort: BrowseSort) -> &'static str {
    match (sort.field, sort.direction) {
        (BrowseSortField::Name, BrowseSortDirection::Asc) => {
            "representative.file_name COLLATE atlas_query_natural ASC"
        }
        (BrowseSortField::Name, BrowseSortDirection::Desc) => {
            "representative.file_name COLLATE atlas_query_natural DESC"
        }
        (BrowseSortField::Rating, BrowseSortDirection::Asc) => {
            "assets.rating ASC, representative.file_name COLLATE atlas_query_natural"
        }
        (BrowseSortField::Rating, BrowseSortDirection::Desc) => {
            "assets.rating DESC, representative.file_name COLLATE atlas_query_natural"
        }
        (BrowseSortField::Size, BrowseSortDirection::Asc) => {
            "locations.byte_size ASC, representative.file_name COLLATE atlas_query_natural"
        }
        (BrowseSortField::Size, BrowseSortDirection::Desc) => {
            "locations.byte_size DESC, representative.file_name COLLATE atlas_query_natural"
        }
        (BrowseSortField::Modified, BrowseSortDirection::Asc) => {
            "COALESCE(locations.modified_at_seconds, locations.modified_at) ASC, COALESCE(locations.modified_at_nanoseconds, 0) ASC, representative.file_name COLLATE atlas_query_natural"
        }
        (BrowseSortField::Modified, BrowseSortDirection::Desc) => {
            "COALESCE(locations.modified_at_seconds, locations.modified_at) DESC, COALESCE(locations.modified_at_nanoseconds, 0) DESC, representative.file_name COLLATE atlas_query_natural"
        }
        (BrowseSortField::Captured, BrowseSortDirection::Asc) => {
            "assets.captured_at IS NULL, assets.captured_at ASC, representative.file_name COLLATE atlas_query_natural"
        }
        (BrowseSortField::Captured, BrowseSortDirection::Desc) => {
            "assets.captured_at IS NULL, assets.captured_at DESC, representative.file_name COLLATE atlas_query_natural"
        }
    }
}

pub fn configure_query_functions(connection: &Connection) -> Result<(), CatalogError> {
    let flags =
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS;
    connection.create_scalar_function("atlas_query_absolute_path", 2, flags, |context| {
        let root = NativePathKey::from_blob(context.get::<Vec<u8>>(0)?).map_err(sql_path_error)?;
        let relative = NativePathKey::from_blob(context.get::<Vec<u8>>(1)?).map_err(sql_path_error)?;
        if root.kind() != NativePathKind::Absolute || relative.kind() != NativePathKind::Relative {
            return Err(rusqlite::Error::UserFunctionError(Box::new(
                CatalogError::MalformedSourceQuery,
            )));
        }
        let path = root
            .to_path_buf()
            .map_err(sql_path_error)?
            .join(relative.to_path_buf().map_err(sql_path_error)?);
        let key = NativePathKey::from_absolute_path(&path).map_err(sql_path_error)?;
        Ok(key.as_blob().to_vec())
    })?;
    connection.create_scalar_function("atlas_query_file_name", 1, flags, |context| {
        let relative = NativePathKey::from_blob(context.get::<Vec<u8>>(0)?).map_err(sql_path_error)?;
        let path = relative.to_path_buf().map_err(sql_path_error)?;
        Ok(path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()))
    })?;
    connection.create_scalar_function("atlas_query_relative_depth", 1, flags, |context| {
        let relative = NativePathKey::from_blob(context.get::<Vec<u8>>(0)?).map_err(sql_path_error)?;
        let count = relative.relative_component_count().map_err(sql_path_error)?;
        i64::try_from(count).map_err(|error| rusqlite::Error::UserFunctionError(Box::new(error)))
    })?;
    connection.create_collation("atlas_query_natural", natural_order)?;
    Ok(())
}
fn sql_path_error(error: atlas_native_path_key::NativePathKeyError) -> rusqlite::Error {
    rusqlite::Error::UserFunctionError(Box::new(error))
}
fn natural_order(left: &str, right: &str) -> Ordering {
    let left = left.to_lowercase();
    let right = right.to_lowercase();
    let mut left = left.as_bytes();
    let mut right = right.as_bytes();
    while let (Some(&a), Some(&b)) = (left.first(), right.first()) {
        if a.is_ascii_digit() && b.is_ascii_digit() {
            let a_len = left.iter().take_while(|byte| byte.is_ascii_digit()).count();
            let b_len = right.iter().take_while(|byte| byte.is_ascii_digit()).count();
            let a = significant_digits(&left[..a_len]);
            let b = significant_digits(&right[..b_len]);
            let order = a.len().cmp(&b.len()).then_with(|| a.cmp(b));
            if order != Ordering::Equal {
                return order;
            }
            left = &left[a_len..];
            right = &right[b_len..];
        } else {
            let order = a.cmp(&b);
            if order != Ordering::Equal {
                return order;
            }
            left = &left[1..];
            right = &right[1..];
        }
    }
    left.len().cmp(&right.len())
}
fn significant_digits(bytes: &[u8]) -> &[u8] {
    &bytes[bytes.iter().take_while(|byte| **byte == b'0').count()..]
}

fn read_chosen_sources(connection: &Connection) -> Result<Vec<ChosenSource>, CatalogError> {
    let mut statement = connection.prepare_cached(
        "SELECT root_id, name, position, chosen_at_ms FROM chosen_sources ORDER BY position LIMIT 25",
    )?;
    let rows = statement.query_map([], |row| {
        let position: i64 = row.get(2)?;
        Ok(ChosenSource {
            root_id: row.get(0)?,
            name: row.get(1)?,
            position: usize::try_from(position)
                .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(2, position))?,
            chosen_at_ms: row.get(3)?,
        })
    })?;
    let sources = rows.collect::<Result<Vec<_>, _>>()?;
    if sources.len() > MAX_CHOSEN_SOURCES {
        return Err(CatalogError::ChosenSourceLimitExceeded);
    }
    if sources.iter().any(|source| !valid_name(&source.name)) {
        return Err(CatalogError::MalformedSourceQuery);
    }
    Ok(sources)
}

#[cfg(test)]
#[path = "source_query_tests.rs"]
mod tests;
