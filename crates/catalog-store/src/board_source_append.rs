//! Complete identity-only append, resolved and committed under the operation's writer transaction.
#[cfg(test)]
use crate::board_source_append_bench::{Phase, WritePhase, mark, mark_write, record_sql_work};
use crate::{BrowseClassificationFilter, BrowseSort, CatalogError};
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

pub const MAX_BOARD_SOURCE_SELECTION: usize = crate::source_query::MAX_SOURCE_SELECTION_ITEMS;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum BoardSourceSelection {
    Library {
        root_id: Uuid,
        location_ids: Vec<Uuid>,
    },
    Query {
        query_id: Uuid,
        expected_revision: u64,
        filter: BrowseClassificationFilter,
        sort: BrowseSort,
        item_ids: Vec<Uuid>,
    },
}

impl BoardSourceSelection {
    pub(super) fn ids(&self) -> &[Uuid] {
        match self {
            Self::Library { location_ids, .. } => location_ids,
            Self::Query { item_ids, .. } => item_ids,
        }
    }

    pub(super) fn validate(&self) -> Result<(), CatalogError> {
        let ids = self.ids();
        if ids.is_empty() || ids.len() > MAX_BOARD_SOURCE_SELECTION {
            return Err(CatalogError::BoardOperationLimit);
        }
        let mut unique = HashSet::with_capacity(ids.len());
        if ids.iter().any(|id| id.is_nil() || !unique.insert(*id)) {
            return Err(CatalogError::InvalidBoardOperation);
        }
        let context = match self {
            Self::Library { root_id, .. } => root_id,
            Self::Query {
                query_id,
                expected_revision,
                filter,
                ..
            } => {
                if *expected_revision > i64::MAX.unsigned_abs() {
                    return Err(CatalogError::InvalidBoardOperation);
                }
                if let Some(rating) = filter.minimum_rating
                    && !(1..=5).contains(&rating)
                {
                    return Err(CatalogError::InvalidMinimumBrowseRating(rating));
                }
                query_id
            }
        };
        if context.is_nil() {
            return Err(CatalogError::InvalidBoardOperation);
        }
        Ok(())
    }
}

// Deliberately not serializable: the frontend supplies neither geometry nor source metadata.
pub struct SourceAsset {
    pub asset_id: Uuid,
    pub location_id: Uuid,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

// The writer transaction owns the new visible z-order suffix. Hidden occurrences can reuse these
// ordinals after Undo, so present=1 is essential; their frozen recovery evidence must stay intact.
const APPENDED_SOURCE_EVIDENCE_SQL: &str = "INSERT INTO board_node_sources
    SELECT n.id,l.asset_id,l.location_id,l.root_id,r.path_key,l.relative_path_key,
           l.file_id_key,l.byte_size,l.modified_at_seconds,l.modified_at_nanoseconds,
           l.relative_path_display,a.media_type,a.width,a.height
    FROM board_nodes n
    JOIN asset_locations l ON l.location_id=n.location_id
    JOIN roots r ON r.id=l.root_id JOIN assets a ON a.id=l.asset_id
    WHERE n.board_id=?1 AND n.present=1 AND n.z_order>?2";

fn library_assets(tx: &Transaction<'_>, root: Uuid, ids: &[Uuid]) -> Result<Vec<SourceAsset>, CatalogError> {
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS board_source_append_requests (
            position INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE
         ) STRICT;
         DELETE FROM board_source_append_requests;",
    )?;
    {
        let mut insert = tx.prepare("INSERT INTO board_source_append_requests VALUES (?1,?2)")?;
        for (position, id) in ids.iter().enumerate() {
            insert.execute(params![
                i64::try_from(position).map_err(|_| CatalogError::BoardOperationLimit)?,
                id
            ])?;
        }
    }
    let mut statement = tx.prepare(
        "SELECT a.id,l.location_id,a.width,a.height FROM board_source_append_requests request
         JOIN asset_locations l ON l.location_id=request.id
         JOIN roots r ON r.id=l.root_id JOIN assets a ON a.id=l.asset_id
         WHERE l.root_id=?1 AND r.path_key_verified=1 AND l.path_key_verified=1
           AND r.path_key IS NOT NULL AND l.relative_path_key IS NOT NULL
           AND a.missing=0 AND l.file_action_missing=0 ORDER BY request.position",
    )?;
    let rows = statement
        .query_map([root], |row| {
            Ok(SourceAsset {
                asset_id: row.get(0)?,
                location_id: row.get(1)?,
                width: row.get(2)?,
                height: row.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.len() != ids.len() || rows.iter().zip(ids).any(|(row, id)| row.location_id != *id) {
        return Err(CatalogError::AssetLocationNotFound);
    }
    tx.execute("DELETE FROM board_source_append_requests", [])?;
    Ok(rows)
}

pub fn append(
    tx: &Transaction<'_>,
    board: Uuid,
    source: &BoardSourceSelection,
    now: i64,
) -> Result<Vec<Uuid>, CatalogError> {
    #[cfg(test)]
    mark(Phase::Capacity);
    // Count retained records, including tombstones. Read order once, never once per occurrence.
    let (retained, last_order): (i64, i64) = tx.query_row(
        "SELECT COUNT(*),COALESCE(MAX(CASE WHEN present=1 THEN z_order END),-1)
         FROM board_nodes WHERE board_id=?1",
        [board],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let count = i64::try_from(source.ids().len()).map_err(|_| CatalogError::BoardOperationLimit)?;
    if retained
        .checked_add(count)
        .is_none_or(|total| total > crate::board_node_operations::MAX_BOARD_NODE_RECORDS)
    {
        return Err(CatalogError::BoardCapacityExceeded);
    }
    last_order
        .checked_add(count)
        .ok_or(CatalogError::BoardOperationLimit)?;
    #[cfg(test)]
    mark(Phase::Resolution);
    let assets = match source {
        BoardSourceSelection::Library {
            root_id,
            location_ids,
        } => library_assets(tx, *root_id, location_ids)?,
        BoardSourceSelection::Query {
            query_id,
            expected_revision,
            filter,
            item_ids,
            ..
        } => crate::source_query::board_append_assets(tx, *query_id, *expected_revision, filter, item_ids)?,
    };
    #[cfg(test)]
    mark(Phase::Placement);
    let mut placement = crate::board_append::Placement::new(tx, board)?;
    #[cfg(test)]
    mark_write(WritePhase::Setup);
    let mut insert = tx.prepare(
        "INSERT INTO board_nodes(id,board_id,asset_id,location_id,node_kind,x,y,width,height,z_order,updated_at)
         VALUES (?1,?2,?3,?4,'asset',?5,?6,?7,?8,?9,?10)",
    )?;
    let mut evidence = tx.prepare(APPENDED_SOURCE_EVIDENCE_SQL)?;
    let mut ids = Vec::with_capacity(assets.len());
    for (index, asset) in assets.into_iter().enumerate() {
        #[cfg(test)]
        mark(Phase::Placement);
        let rect = placement.next(asset.width, asset.height)?;
        #[cfg(test)]
        mark_write(WritePhase::Identity);
        let id = Uuid::new_v4();
        let order = last_order + i64::try_from(index).map_err(|_| CatalogError::BoardOperationLimit)? + 1;
        #[cfg(test)]
        mark_write(WritePhase::NodeInsert);
        if insert.execute(params![
            id,
            board,
            asset.asset_id,
            asset.location_id,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            order,
            now
        ])? != 1
        {
            return Err(CatalogError::InvalidBoardOperation);
        }
        #[cfg(test)]
        mark_write(WritePhase::CollectIds);
        ids.push(id);
    }
    #[cfg(test)]
    mark_write(WritePhase::SourceEvidence);
    // Group source writes after node/spatial writes without changing their transaction or history.
    // A skipped/missing source is an incomplete append and must roll the entire operation back.
    if evidence.execute(params![board, last_order])? != ids.len() {
        return Err(CatalogError::InvalidBoardOperation);
    }
    #[cfg(test)]
    record_sql_work(&insert, &evidence);
    Ok(ids)
}
