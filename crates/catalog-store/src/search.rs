//! Search documents and the full-text index.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    BrowseAssetRecord, BrowseClassificationFilter, BrowseSort, CatalogError, CatalogStore,
    browse::browse_folder_like_param, browse::browse_order_sql, browse::stored_browse_asset_from_row,
    storage::sqlite_integer, storage::sqlite_usize,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchDocument {
    pub asset_id: Uuid,
    pub file_name: String,
    pub path: String,
    pub tags: String,
    pub metadata: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchBrowseAssetRecord {
    pub layout_index: usize,
    pub asset: BrowseAssetRecord,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchBrowsePage {
    pub root_id: Uuid,
    pub query: String,
    pub offset: usize,
    pub total: usize,
    /// Images in the navigable scope. Distinct from [`Self::total`], which counts search hits.
    pub context_total: usize,
    pub assets: Vec<SearchBrowseAssetRecord>,
}

/// Optional navigation scope for one search. Absent fields keep the historical whole-root name order.
#[derive(Debug, Clone, Copy)]
pub struct SearchBrowseScope<'a> {
    pub collection_id: Option<Uuid>,
    pub filter: &'a BrowseClassificationFilter,
    pub sort: BrowseSort,
    pub folder_prefix: Option<&'a str>,
}

impl CatalogStore {
    /// Replaces one asset's full-text search document.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::Fts5Disabled`] when search is unavailable, or another catalogue
    /// error when the transaction fails.
    pub fn replace_search_document(&mut self, document: &SearchDocument) -> Result<(), CatalogError> {
        if !self.fts5_enabled {
            return Err(CatalogError::Fts5Disabled);
        }

        let transaction = self.connection.transaction()?;
        let asset_id = document.asset_id.to_string();
        transaction.execute("DELETE FROM asset_search WHERE asset_id = ?1", [&asset_id])?;
        transaction.execute(
            "INSERT INTO asset_search (asset_id, file_name, path, tags, metadata)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                asset_id,
                document.file_name,
                document.path,
                document.tags,
                document.metadata
            ],
        )?;
        bump_source_search_revision(&transaction, document.asset_id)?;
        transaction.commit()?;
        Ok(())
    }

    /// Searches the `FTS5` index and returns matching asset identifiers.
    ///
    /// # Errors
    ///
    /// Returns an error when `FTS5` is disabled, the limit is out of range, `SQLite` access fails, or
    /// an indexed asset identifier is malformed.
    pub fn search_asset_ids(&self, query: &str, limit: usize) -> Result<Vec<Uuid>, CatalogError> {
        if !self.fts5_enabled {
            return Err(CatalogError::Fts5Disabled);
        }

        let limit = u64::try_from(limit).map_err(|_| CatalogError::IntegerOverflow {
            field: "search limit",
        })?;
        let limit = sqlite_integer(limit, "search limit")?;
        let mut statement = self.connection.prepare_cached(
            "SELECT asset_id
             FROM asset_search
             WHERE asset_search MATCH ?1
             ORDER BY bm25(asset_search)
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![query, limit], |row| row.get::<_, String>(0))?;
        let mut asset_ids = Vec::new();

        for row in rows {
            let raw_id = row?;
            let asset_id =
                Uuid::parse_str(&raw_id).map_err(|_| CatalogError::InvalidAssetIdentifier(raw_id.clone()))?;
            asset_ids.push(asset_id);
        }

        Ok(asset_ids)
    }

    /// Searches one root with the historical whole-library name order.
    ///
    /// # Errors
    ///
    /// Returns an error when `FTS5` is disabled, paging values cannot be represented, `SQLite`
    /// access fails, or a stored browse row is malformed.
    pub fn search_browse_assets(
        &self,
        root_id: Uuid,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<SearchBrowsePage, CatalogError> {
        let filter = BrowseClassificationFilter::default();
        self.search_scoped_browse_assets(
            root_id,
            query,
            offset,
            limit,
            SearchBrowseScope {
                collection_id: None,
                filter: &filter,
                sort: BrowseSort::default(),
                folder_prefix: None,
            },
        )
    }

    /// Searches inside the same set and order used by grid and Photo navigation.
    ///
    /// Hits stay ranked by relevance. `layout_index` is the row number `SQLite` assigns over that
    /// navigable set, so Rust does not walk the catalogue to reconstruct positions. `total` counts
    /// hits. `context_total` counts the navigable set.
    ///
    /// # Errors
    ///
    /// Returns an error when `FTS5` is disabled, the scope is invalid, paging values cannot be
    /// represented, `SQLite` access fails, or a stored browse row is malformed.
    #[allow(
        clippy::too_many_lines,
        reason = "the navigable search statement stays beside its nine bound parameters"
    )]
    pub fn search_scoped_browse_assets(
        &self,
        root_id: Uuid,
        query: &str,
        offset: usize,
        limit: usize,
        scope: SearchBrowseScope<'_>,
    ) -> Result<SearchBrowsePage, CatalogError> {
        if !self.fts5_enabled {
            return Err(CatalogError::Fts5Disabled);
        }
        if let Some(rating) = scope.filter.minimum_rating
            && !(1..=5).contains(&rating)
        {
            return Err(CatalogError::InvalidMinimumBrowseRating(rating));
        }
        let folder_like = browse_folder_like_param(scope.folder_prefix)?;
        let context_total =
            self.scoped_browse_count(root_id, scope.collection_id, scope.filter, folder_like.as_deref())?;
        let normalized_query = query.trim().to_owned();
        let Some(fts_query) = fts_prefix_query(&normalized_query) else {
            return Ok(SearchBrowsePage {
                root_id,
                query: normalized_query,
                offset,
                total: 0,
                context_total,
                assets: Vec::new(),
            });
        };
        let total = self.scoped_search_count(
            root_id,
            scope.collection_id,
            scope.filter,
            folder_like.as_deref(),
            &fts_query,
        )?;
        let query_limit = sqlite_usize(limit.max(1), "search limit")?;
        let query_offset = sqlite_usize(offset, "search offset")?;
        let search_sql = format!(
            "WITH scoped AS (
               SELECT locations.location_id AS location_id,
                      ROW_NUMBER() OVER (
                        ORDER BY
                          CASE WHEN ?5 IS NULL THEN 0 ELSE (
                            SELECT items.position FROM collection_items AS items
                            WHERE items.collection_id = ?5 AND items.asset_id = assets.id
                          ) END,
                          {order}
                      ) - 1 AS layout_index
               FROM asset_locations locations
               JOIN assets ON assets.id = locations.asset_id
               WHERE locations.root_id = ?1
                 AND locations.path_key_verified = 1
                 AND assets.missing = 0 AND locations.file_action_missing = 0
                 AND (?2 IS NULL OR assets.rating >= ?2)
                 AND (?3 = 0 OR assets.favorite = 1)
                 AND (?4 IS NULL OR assets.label = ?4)
                 AND (?5 IS NULL OR EXISTS (
                   SELECT 1 FROM collection_items AS items
                   WHERE items.collection_id = ?5 AND items.asset_id = assets.id
                 ))
                 AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')
             )
             SELECT
               assets.id,
               locations.root_id,
               COALESCE(roots.path_display, roots.path),
               locations.relative_path,
               assets.media_type,
               assets.width,
               assets.height,
               assets.rating,
               assets.favorite,
               assets.label,
               assets.missing,
               assets.geometry_revision,
               COALESCE(geometry.quarter_turns, 0),
               COALESCE(geometry.straighten_degrees, 0),
               geometry.crop_x,
               geometry.crop_y,
               geometry.crop_width,
               geometry.crop_height,
               (
                 SELECT cache.relative_path
                 FROM cache_entries cache
                 WHERE cache.asset_id = assets.id
                   AND cache.representation = 'preview'
                   AND cache.geometry_revision = assets.geometry_revision
                   AND cache.source_location_id = locations.location_id
                   AND cache.source_file_id_key IS locations.file_id_key
                   AND cache.source_byte_size = locations.byte_size
                   AND cache.source_modified_at = locations.modified_at
                   AND instr(cache.relative_path, '/decoder-2/') > 0
                 ORDER BY ABS(cache.lod - 160), cache.created_at DESC
                 LIMIT 1
               ) AS preview_cache_path,
               locations.location_id,
               canvas_node.x,
               canvas_node.y,
               canvas_node.width,
               canvas_node.height,
               scoped.layout_index
             FROM asset_search
             JOIN asset_locations locations INDEXED BY asset_locations_root_search_idx
               ON locations.root_id = ?1 AND locations.asset_id_search = asset_search.asset_id
             JOIN scoped ON scoped.location_id = locations.location_id
             JOIN assets ON assets.id = locations.asset_id
             JOIN roots ON roots.id = locations.root_id
             LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
             LEFT JOIN boards canvas_board
               ON canvas_board.root_id = locations.root_id AND canvas_board.is_default = 1
             LEFT JOIN board_legacy_locations legacy
               ON legacy.board_id = canvas_board.id AND legacy.location_id = locations.location_id
             LEFT JOIN board_nodes canvas_node
               ON canvas_node.id = legacy.node_id AND canvas_node.node_kind = 'asset'
             WHERE asset_search MATCH ?7
             ORDER BY bm25(asset_search), locations.relative_path COLLATE NOCASE, assets.id
             LIMIT ?8 OFFSET ?9",
            order = browse_order_sql(scope.sort)
        );
        let mut statement = self.connection.prepare_cached(&search_sql)?;
        let rows = statement.query_map(
            params![
                root_id,
                scope.filter.minimum_rating,
                scope.filter.favorite_only,
                scope.filter.label.as_deref(),
                scope.collection_id,
                folder_like,
                fts_query,
                query_limit,
                query_offset,
            ],
            |row| {
                let stored = stored_browse_asset_from_row(row, 0)?;
                let layout_index = row.get::<_, i64>(24)?;
                Ok((stored, layout_index))
            },
        )?;
        let mut assets = Vec::new();
        for row in rows {
            let (stored, layout_index) = row?;
            assets.push(SearchBrowseAssetRecord {
                layout_index: usize::try_from(layout_index).map_err(|_| CatalogError::IntegerOverflow {
                    field: "search layout index",
                })?,
                asset: stored.try_into_browse_asset()?,
            });
        }

        Ok(SearchBrowsePage {
            root_id,
            query: normalized_query,
            offset,
            total,
            context_total,
            assets,
        })
    }

    fn scoped_search_count(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
        filter: &BrowseClassificationFilter,
        folder_like: Option<&str>,
        fts_query: &str,
    ) -> Result<usize, CatalogError> {
        let total_i64 = self.connection.query_row(
            "SELECT COUNT(*)
             FROM asset_search
             JOIN asset_locations locations INDEXED BY asset_locations_root_search_idx
               ON locations.root_id = ?1 AND locations.asset_id_search = asset_search.asset_id
             JOIN assets ON assets.id = locations.asset_id
             WHERE asset_search MATCH ?7
               AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR assets.rating >= ?2)
               AND (?3 = 0 OR assets.favorite = 1)
               AND (?4 IS NULL OR assets.label = ?4)
               AND (?5 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items AS items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ))
               AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')",
            params![
                root_id,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref(),
                collection_id,
                folder_like,
                fts_query,
            ],
            |row| row.get::<_, i64>(0),
        )?;
        usize::try_from(total_i64).map_err(|_| CatalogError::IntegerOverflow {
            field: "search total",
        })
    }
}

pub fn upsert_search_note_in_transaction(
    transaction: &Transaction<'_>,
    asset_id: Uuid,
    note: &str,
) -> Result<(), CatalogError> {
    let asset_id_text = asset_id.to_string();
    let updated = transaction.execute(
        "UPDATE asset_search SET metadata = ?2 WHERE asset_id = ?1",
        params![asset_id_text, note],
    )?;
    if updated > 0 {
        return Ok(());
    }
    let (file_name, path): (String, String) = transaction
        .query_row(
            "SELECT COALESCE(relative_path_display, relative_path),
                    COALESCE(relative_path_display, relative_path)
             FROM asset_locations
             WHERE asset_id = ?1 AND path_key_verified = 1
             ORDER BY location_id
             LIMIT 1",
            [asset_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .unwrap_or_else(|| (String::new(), String::new()));
    transaction.execute(
        "INSERT INTO asset_search (asset_id, file_name, path, tags, metadata)
         VALUES (?1, ?2, ?3, '', ?4)",
        params![asset_id_text, file_name, path, note],
    )?;
    Ok(())
}

pub fn bump_source_search_revision(connection: &Connection, asset_id: Uuid) -> Result<(), CatalogError> {
    connection.execute(
        "UPDATE source_queries SET revision = revision + 1 WHERE id IN (
           SELECT members.query_id FROM source_query_members members
           JOIN asset_locations locations ON locations.root_id = members.root_id
           WHERE locations.asset_id = ?1
         )",
        [asset_id],
    )?;
    Ok(())
}

pub fn fts_prefix_query(query: &str) -> Option<String> {
    let terms = query
        .split(|character: char| !character.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .map(|term| format!("\"{term}\"*"))
        .collect::<Vec<_>>();
    (!terms.is_empty()).then(|| terms.join(" AND "))
}
