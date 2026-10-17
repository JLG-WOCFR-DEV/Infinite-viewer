//! Whole-document rectangle selection. The token and geometry remain inside Rust.
use crate::{
    BoardNodeId, BoardSelectionSnapshot, BoardSelectionToken, BoardSpatialBounds, BoardTransform, CanvasRect,
    CatalogError, CatalogStore,
};
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardMarqueeMode {
    Replace,
    Add,
    Toggle,
}

pub struct BoardMarqueeSelection {
    pub token: BoardSelectionToken,
    pub snapshot: BoardSelectionSnapshot,
}

// RTree values are conservative f32 candidates; the canonical f64 bounds and exact SAT test
// reject their false positives. No LIMIT: residency and viewport pagination do not bound selection.
const CANDIDATES: &str = "
SELECT n.id,n.parent_id,n.x,n.y,n.width,n.height,n.rotation_degrees
FROM board_spatial_index r CROSS JOIN board_spatial_entries e ON e.spatial_id=r.spatial_id
CROSS JOIN board_nodes n ON n.id=e.node_id
WHERE r.min_board<=?2 AND r.max_board>=?2 AND e.spatial_board_id=?2
  AND n.board_id=?1 AND n.present=1
  AND r.min_x<=?4 AND r.max_x>=?3 AND r.min_y<=?6 AND r.max_y>=?5
  AND e.min_x<=?4 AND e.max_x>=?3 AND e.min_y<=?6 AND e.max_y>=?5";

impl CatalogStore {
    /// Selects every visible occurrence intersecting a world rectangle at one document revision.
    /// Rotations use exact rectangle intersection; edge contact counts. Collapsed descendants are
    /// hidden, but locked nodes and missing images remain selectable. No media or text is loaded.
    /// `Replace` discards the previous predicate; `Add` and `Toggle` preserve its other identities,
    /// including tombstones for Undo. Selection changes create no durable operation or revision.
    ///
    /// # Errors
    /// Rejects stale/deleted documents, unsafe bounds, oversized tokens, invalid transforms or
    /// hierarchy, and foreign identities retained by `Add`/`Toggle`. The input token is never mutated.
    pub fn board_marquee_selection(
        &mut self,
        board: Uuid,
        revision: u64,
        bounds: BoardSpatialBounds,
        base: &BoardSelectionToken,
        mode: BoardMarqueeMode,
    ) -> Result<BoardMarqueeSelection, CatalogError> {
        bounds.validate()?;
        base.validate()?;
        let tx = self.connection.transaction()?;
        crate::board_documents::check_revision(&tx, board, revision, false)?;
        let key: i64 = tx
            .query_row(
                "SELECT spatial_board_id FROM board_spatial_documents WHERE board_id=?1",
                [board],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(CatalogError::InvalidBoardOperation)?;
        let mut token = if mode == BoardMarqueeMode::Replace {
            BoardSelectionToken::default()
        } else {
            base.clone()
        };
        let only_matches = mode == BoardMarqueeMode::Replace || *base == BoardSelectionToken::default();
        let mut count = 0;
        let mut single_node = None;
        let mut selected_bounds = None;
        let mut visibility = crate::board_visible_extent::BoardVisibility::default();
        {
            let mut statement = tx.prepare(CANDIDATES)?;
            let mut rows = statement.query(params![
                board,
                key,
                bounds.min_x,
                bounds.max_x,
                bounds.min_y,
                bounds.max_y
            ])?;
            while let Some(row) = rows.next()? {
                let id = BoardNodeId::new(row.get(0)?)?;
                let transform = BoardTransform {
                    rect: CanvasRect {
                        x: row.get(2)?,
                        y: row.get(3)?,
                        width: row.get(4)?,
                        height: row.get(5)?,
                    },
                    rotation_degrees: row.get(6)?,
                    crop: None,
                };
                transform.validate()?;
                if visibility.hidden(&tx, board, row.get(1)?)?
                    || !crate::board_spatial::intersects(transform, bounds)
                {
                    continue;
                }
                if mode == BoardMarqueeMode::Toggle || !token.contains(id) {
                    token.point(Some(id), true)?;
                }
                count += 1;
                single_node = if count == 1 { Some(id) } else { None };
                selected_bounds = Some(crate::board_selection::union(
                    selected_bounds,
                    BoardSpatialBounds::for_transform(transform),
                ));
            }
        }
        let snapshot = if only_matches {
            BoardSelectionSnapshot {
                revision,
                count,
                single_node,
                bounds: selected_bounds,
            }
        } else {
            Self::board_selection_snapshot_in_transaction(&tx, board, revision, &token)?
        };
        tx.commit()?;
        Ok(BoardMarqueeSelection { token, snapshot })
    }
}

#[cfg(test)]
#[path = "board-marquee-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "board-marquee-bench.rs"]
mod bench;
