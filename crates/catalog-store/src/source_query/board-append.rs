//! Resolve a complete ordered board selection in the caller's immediate transaction.
use super::{QUERY_FILTER, QUERY_ITEM_BINDINGS, QUERY_SCOPED, check_revision, prepare_item_requests};
use crate::{BrowseClassificationFilter, CatalogError, board_source_append::SourceAsset};
use rusqlite::{Transaction, params};
use std::collections::HashSet;
use uuid::Uuid;

pub fn resolve(
    tx: &Transaction<'_>,
    query: Uuid,
    expected: u64,
    filter: &BrowseClassificationFilter,
    ids: &[Uuid],
) -> Result<Vec<SourceAsset>, CatalogError> {
    check_revision(tx, query, expected)?;
    prepare_item_requests(tx, ids)?;
    // Canonical physical representatives and identity precedence are shared with source_query_items.
    // The caller's ordered IDs already express intent: no global layout rank is needed here.
    let sql = format!(
        "{QUERY_SCOPED} SELECT requests.item_id,assets.id,locations.location_id,assets.width,assets.height
         {QUERY_ITEM_BINDINGS}
         JOIN source_query_item_requests requests ON requests.item_id=COALESCE(direct.item_id,by_path.item_id)
         WHERE {QUERY_FILTER} ORDER BY requests.position",
    );
    let mut statement = tx.prepare(&sql)?;
    let rows = statement
        .query_map(
            params![
                query,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref()
            ],
            |row| {
                Ok((
                    row.get::<_, Uuid>(0)?,
                    SourceAsset {
                        asset_id: row.get(1)?,
                        location_id: row.get(2)?,
                        width: row.get(3)?,
                        height: row.get(4)?,
                    },
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.len() != ids.len() || rows.iter().zip(ids).any(|((found, _), wanted)| found != wanted) {
        let found = rows.iter().map(|(id, _)| id).collect::<HashSet<_>>();
        let item_id = ids
            .iter()
            .find(|id| !found.contains(id))
            .copied()
            .ok_or(CatalogError::MalformedSourceQuery)?;
        return Err(CatalogError::SourceQueryItemNotFound {
            query_id: query,
            item_id,
        });
    }
    tx.execute("DELETE FROM source_query_item_requests", [])?;
    Ok(rows.into_iter().map(|(_, asset)| asset).collect())
}
