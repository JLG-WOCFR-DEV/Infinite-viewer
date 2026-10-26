use super::{
    CatalogError, CatalogStore, QUERY_ASSET_COLUMNS, QUERY_ASSET_JOINS, QUERY_BASE, QUERY_FILTER,
    QUERY_SCOPED, SourceQueryItem, SourceQuerySearchPage, SourceQuerySearchRequest, bind_item,
    check_revision, query_order, resolve_item_id, sqlite_usize, stored_browse_asset_from_row,
};
use rusqlite::{TransactionBehavior, params};

impl CatalogStore {
    /// Searches the deduplicated source view without reading image files or collecting its full result.
    /// FTS relevance ranks hits; the window ordinal remains the one used by Grid and Photo.
    ///
    /// # Errors
    /// Rejects stale revisions, disabled FTS, invalid bounds/ratings and malformed catalogue rows.
    #[allow(
        clippy::too_many_lines,
        reason = "transactional search keeps counts, bounded rows and item bindings together"
    )]
    pub fn search_source_query(
        &mut self,
        request: SourceQuerySearchRequest<'_>,
    ) -> Result<SourceQuerySearchPage, CatalogError> {
        if request.limit == 0 || request.limit > 100 || request.query.len() > 512 {
            return Err(CatalogError::InvalidSourceQuerySearch);
        }
        if !self.fts5_enabled {
            return Err(CatalogError::Fts5Disabled);
        }
        if let Some(rating) = request.filter.minimum_rating
            && !(1..=5).contains(&rating)
        {
            return Err(CatalogError::InvalidMinimumBrowseRating(rating));
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_revision(&tx, request.query_id, request.expected_revision)?;
        let query = request.query.trim().to_owned();
        let catalog_total: i64 = tx.query_row(
            &format!("{QUERY_BASE} SELECT COUNT(DISTINCT absolute_key) FROM catalogue"),
            [request.query_id],
            |row| row.get(0),
        )?;
        let context_total: i64 = tx.query_row(
            &format!("{QUERY_SCOPED} SELECT COUNT(*) FROM representative JOIN assets ON assets.id = representative.asset_id WHERE {QUERY_FILTER}"),
            params![request.query_id, request.filter.minimum_rating, request.filter.favorite_only, request.filter.label.as_deref()],
            |row| row.get(0),
        )?;
        let mut page = SourceQuerySearchPage {
            query_id: request.query_id,
            revision: request.expected_revision,
            query,
            offset: request.offset,
            total: 0,
            context_total: usize::try_from(context_total).map_err(|_| CatalogError::MalformedSourceQuery)?,
            catalog_total: usize::try_from(catalog_total).map_err(|_| CatalogError::MalformedSourceQuery)?,
            items: Vec::new(),
        };
        if let Some(fts_query) = super::super::search::fts_prefix_query(&page.query) {
            // Materialize MATCH once: joining the unindexed FTS asset_id directly lets
            // SQLite rescan every matching document for each representative location.
            let total: i64 = tx.query_row(
                &format!(
                    "{QUERY_SCOPED}, fts_hits AS MATERIALIZED (
                        SELECT asset_id FROM asset_search WHERE asset_search MATCH ?5
                    ) SELECT COUNT(*) {QUERY_ASSET_JOINS}
                    JOIN fts_hits ON fts_hits.asset_id = locations.asset_id_search
                    WHERE {QUERY_FILTER}"
                ),
                params![
                    request.query_id,
                    request.filter.minimum_rating,
                    request.filter.favorite_only,
                    request.filter.label.as_deref(),
                    fts_query
                ],
                |row| row.get(0),
            )?;
            page.total = usize::try_from(total).map_err(|_| CatalogError::MalformedSourceQuery)?;
            let sql = format!("{QUERY_SCOPED}, indexed AS (
                    SELECT representative.location_id,
                      ROW_NUMBER() OVER (ORDER BY {}, representative.source_order, locations.location_id) - 1 AS layout_index
                    {QUERY_ASSET_JOINS} WHERE {QUERY_FILTER}
                ), fts_hits AS MATERIALIZED (
                    SELECT asset_id, bm25(asset_search) AS relevance
                    FROM asset_search WHERE asset_search MATCH ?5
                )
                SELECT {QUERY_ASSET_COLUMNS}, indexed.layout_index {QUERY_ASSET_JOINS}
                JOIN indexed ON indexed.location_id = locations.location_id
                JOIN fts_hits ON fts_hits.asset_id = locations.asset_id_search
                ORDER BY fts_hits.relevance, representative.file_name COLLATE atlas_query_natural,
                    representative.source_order, locations.location_id LIMIT ?6 OFFSET ?7", query_order(request.sort));
            let rows = {
                let mut statement = tx.prepare(&sql)?;
                statement
                    .query_map(
                        params![
                            request.query_id,
                            request.filter.minimum_rating,
                            request.filter.favorite_only,
                            request.filter.label.as_deref(),
                            fts_query,
                            sqlite_usize(request.limit, "source search limit")?,
                            sqlite_usize(request.offset, "source search offset")?
                        ],
                        |row| {
                            Ok((
                                stored_browse_asset_from_row(row, 0)?,
                                row.get::<_, Vec<u8>>(24)?,
                                row.get::<_, i64>(25)?,
                            ))
                        },
                    )?
                    .collect::<Result<Vec<_>, _>>()?
            };
            let mut bindings = Vec::with_capacity(rows.len());
            for (stored, absolute_key, layout_index) in rows {
                let asset = stored.try_into_browse_asset()?;
                let item_id = resolve_item_id(&tx, request.query_id, &absolute_key, asset.location_key)?;
                page.items.push(SourceQueryItem {
                    item_id,
                    asset,
                    layout_index: usize::try_from(layout_index)
                        .map_err(|_| CatalogError::MalformedSourceQuery)?,
                });
                bindings.push(absolute_key);
            }
            for (item, key) in page.items.iter().zip(&bindings) {
                tx.execute("UPDATE source_query_items SET absolute_path_key = NULL WHERE query_id = ?1 AND item_id = ?2 AND absolute_path_key IS NOT ?3",
                    params![request.query_id, item.item_id, key])?;
            }
            for (item, key) in page.items.iter().zip(bindings) {
                bind_item(&tx, request.query_id, &key, item)?;
            }
        }
        tx.commit()?;
        Ok(page)
    }
}
