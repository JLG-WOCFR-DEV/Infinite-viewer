//! Bounded native viewport projection. Source evidence, paths and pixels stay private.
use super::{BoardNode, BoardSpatialBounds, BoardSpatialCursor, CatalogError, CatalogStore};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub struct BoardViewportResource {
    pub asset_id: Uuid,
    pub location_key: Uuid,
    pub root_id: Uuid,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub geometry_revision: u64,
    pub quarter_turns: u8,
    pub straighten_degrees: f64,
    pub crop: [f64; 4],
}
#[derive(Clone, Debug, PartialEq)]
pub struct BoardViewportNode {
    pub node: BoardNode,
    pub resource: Option<BoardViewportResource>,
}
pub struct BoardViewportPage {
    pub revision: u64,
    pub nodes: Vec<BoardViewportNode>,
    pub scanned_candidates: usize,
    pub next: Option<BoardSpatialCursor>,
}

fn resource(tx: &Transaction<'_>, node: &BoardNode) -> Result<Option<BoardViewportResource>, CatalogError> {
    let (Some(asset), Some(location)) = (node.asset_id, node.location_key) else {
        return Ok(None);
    };
    let binding = tx.query_row(
        "SELECT a.id,l.location_id,l.root_id,a.width,a.height,a.geometry_revision,
          COALESCE(g.quarter_turns,0),COALESCE(g.straighten_degrees,0),
          COALESCE(g.crop_x,0),COALESCE(g.crop_y,0),COALESCE(g.crop_width,1),COALESCE(g.crop_height,1)
         FROM asset_locations l JOIN assets a ON a.id=l.asset_id
         JOIN roots r ON r.id=l.root_id
         LEFT JOIN geometry_edits g ON g.asset_id=a.id
         WHERE a.id=?1 AND l.location_id=?2 AND a.missing=0 AND l.file_action_missing=0 AND l.path_key_verified=1 AND r.path_key_verified=1",
        params![asset,location], |row| Ok(BoardViewportResource {
            asset_id: row.get(0)?, location_key: row.get(1)?, root_id: row.get(2)?,
            width: row.get(3)?, height: row.get(4)?, geometry_revision: { let value: i64=row.get(5)?; u64::try_from(value).map_err(|_|rusqlite::Error::IntegralValueOutOfRange(5,value))? },
            quarter_turns: row.get(6)?, straighten_degrees: row.get(7)?,
            crop: [row.get(8)?,row.get(9)?,row.get(10)?,row.get(11)?],
        }),
    ).optional()?;
    Ok(binding)
}

impl CatalogStore {
    /// Read the document header and its bookmark from one revision-fenced snapshot.
    /// # Errors
    /// Missing, deleted, stale or invalid document.
    pub fn board_viewport_document(
        &mut self,
        board: Uuid,
        revision: u64,
    ) -> Result<super::BoardDocument, CatalogError> {
        let tx = self.connection.transaction()?;
        super::board_documents::check_revision(&tx, board, revision, false)?;
        Ok(tx.query_row(
            &format!(
                "SELECT {} FROM boards WHERE id=?1",
                super::board_documents::DOCUMENT_COLUMNS
            ),
            [board],
            super::board_documents::document,
        )?)
    }

    /// Read exact composition geometry, hierarchy visibility and source bindings in one snapshot.
    /// An empty page can still carry a cursor; callers must continue it within their resident budget.
    /// # Errors
    /// Invalid/stale document, cursor, bounds, hierarchy or stored metadata.
    pub fn board_viewport_page(
        &mut self,
        board: Uuid,
        revision: u64,
        bounds: BoardSpatialBounds,
        cursor: Option<&BoardSpatialCursor>,
        limit: usize,
    ) -> Result<BoardViewportPage, CatalogError> {
        let tx = self.connection.transaction()?;
        let page = super::board_spatial::page_in_transaction(&tx, board, revision, bounds, cursor, limit)?;
        let mut resources: HashMap<(Option<Uuid>, Option<Uuid>), Option<BoardViewportResource>> =
            HashMap::new();
        let mut nodes = Vec::with_capacity(page.nodes.len());
        let mut visibility = super::board_visible_extent::BoardVisibility::default();
        for node in page.nodes {
            if visibility.hidden(&tx, board, node.parent.map(super::BoardNodeId::uuid))? {
                continue;
            }
            let key = (node.asset_id, node.location_key);
            let binding = if let Some(binding) = resources.get(&key) {
                binding.clone()
            } else {
                let binding = resource(&tx, &node)?;
                resources.insert(key, binding.clone());
                binding
            };
            nodes.push(BoardViewportNode {
                node,
                resource: binding,
            });
        }
        Ok(BoardViewportPage {
            revision,
            nodes,
            scanned_candidates: page.scanned_candidates,
            next: page.next,
        })
    }

    /// Fence writers through installation after off-thread viewport loading.
    /// Do not perform bulk reads or decoding in the consumer.
    /// # Errors
    /// Stale/deleted document or database failure, before calling the consumer.
    pub fn with_board_revision<T>(
        &mut self,
        board: Uuid,
        revision: u64,
        consume: impl FnOnce() -> T,
    ) -> Result<T, CatalogError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        super::board_documents::check_revision(&tx, board, revision, false)?;
        let value = consume();
        tx.commit()?;
        Ok(value)
    }
}

#[cfg(test)]
#[path = "board-viewport-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "board-viewport-bench.rs"]
mod bench;
