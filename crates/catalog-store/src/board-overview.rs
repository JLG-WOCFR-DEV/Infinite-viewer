//! Bounded visible composition overview, without media, image pixels or node payload hydration.
use super::{BoardSpatialBounds, BoardTransform, CanvasRect, CatalogError, CatalogStore};
use rusqlite::params;
use std::collections::BTreeMap;
use uuid::Uuid;

pub const MAX_BOARD_OVERVIEW_CELLS: usize = 2048;
#[derive(Clone, Debug, PartialEq)]
pub struct BoardOverviewCell {
    pub column: u16,
    pub row: u16,
    pub count: u32,
    pub non_image_count: u32,
    pub center: [f64; 2],
    pub bounds: BoardSpatialBounds,
    pub maximum_edge: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct BoardOverview {
    pub revision: u64,
    pub bounds: BoardSpatialBounds,
    pub columns: u16,
    pub rows: u16,
    pub cells: Vec<BoardOverviewCell>,
    pub visible_nodes: u32,
    pub scanned_candidates: u32,
}
impl CatalogStore {
    /// Represent every visible candidate within a region using at most 2048 aggregate cells.
    /// Uses exact f64 intersection and ancestor visibility; missing-source nodes keep their geometry.
    /// # Errors
    /// Stale/deleted document, invalid region/grid, malformed hierarchy or over-limit document.
    pub fn board_overview(
        &mut self,
        board: Uuid,
        revision: u64,
        bounds: BoardSpatialBounds,
        columns: u16,
        rows: u16,
    ) -> Result<BoardOverview, CatalogError> {
        bounds.validate()?;
        if columns == 0
            || rows == 0
            || columns > 64
            || rows > 32
            || usize::from(columns) * usize::from(rows) > MAX_BOARD_OVERVIEW_CELLS
        {
            return Err(CatalogError::InvalidBoardOperation);
        }
        let tx = self.connection.transaction()?;
        super::board_documents::check_revision(&tx, board, revision, false)?;
        let key: i64 = tx.query_row(
            "SELECT spatial_board_id FROM board_spatial_documents WHERE board_id=?1",
            [board],
            |r| r.get(0),
        )?;
        let mut statement=tx.prepare("SELECT n.parent_id,n.x,n.y,n.width,n.height,n.rotation_degrees,n.node_kind FROM board_spatial_index r CROSS JOIN board_spatial_entries e ON e.spatial_id=r.spatial_id CROSS JOIN board_nodes n ON n.id=e.node_id WHERE r.min_x<=?3 AND r.max_x>=?2 AND r.min_y<=?5 AND r.max_y>=?4 AND r.min_board<=?1 AND r.max_board>=?1 AND e.spatial_board_id=?1 AND e.min_x<=?3 AND e.max_x>=?2 AND e.min_y<=?5 AND e.max_y>=?4")?;
        let mut candidates = statement.query(params![
            key,
            bounds.min_x,
            bounds.max_x,
            bounds.min_y,
            bounds.max_y
        ])?;
        let mut visibility = super::board_visible_extent::BoardVisibility::default();
        let mut cells: BTreeMap<(u16, u16), BoardOverviewCell> = BTreeMap::new();
        let mut scanned_candidates = 0_u32;
        let mut visible_nodes = 0_u32;
        while let Some(row) = candidates.next()? {
            scanned_candidates += 1;
            if scanned_candidates > 100_000 {
                return Err(CatalogError::BoardOperationLimit);
            }
            let transform = BoardTransform {
                rect: CanvasRect {
                    x: row.get(1)?,
                    y: row.get(2)?,
                    width: row.get(3)?,
                    height: row.get(4)?,
                },
                rotation_degrees: row.get(5)?,
                crop: None,
            };
            transform.validate()?;
            if !super::board_spatial::intersects(transform, bounds)
                || visibility.hidden(&tx, board, row.get(0)?)?
            {
                continue;
            }
            visible_nodes += 1;
            let non_image = u32::from(row.get::<_, String>(6)? != "asset");
            let rect = super::board_spatial::BoardSpatialBounds::for_transform(transform);
            let center = [
                f64::midpoint(rect.min_x.max(bounds.min_x), rect.max_x.min(bounds.max_x)),
                f64::midpoint(rect.min_y.max(bounds.min_y), rect.max_y.min(bounds.max_y)),
            ];
            let column = cell_index(center[0], bounds.min_x, bounds.max_x, columns);
            let line = cell_index(center[1], bounds.min_y, bounds.max_y, rows);
            let edge = transform.rect.width.max(transform.rect.height);
            cells
                .entry((column, line))
                .and_modify(|cell| {
                    cell.count += 1;
                    cell.non_image_count += non_image;
                    let count = f64::from(cell.count);
                    cell.center[0] += (center[0] - cell.center[0]) / count;
                    cell.center[1] += (center[1] - cell.center[1]) / count;
                    cell.bounds.min_x = cell.bounds.min_x.min(rect.min_x);
                    cell.bounds.max_x = cell.bounds.max_x.max(rect.max_x);
                    cell.bounds.min_y = cell.bounds.min_y.min(rect.min_y);
                    cell.bounds.max_y = cell.bounds.max_y.max(rect.max_y);
                    cell.maximum_edge = cell.maximum_edge.max(edge);
                })
                .or_insert(BoardOverviewCell {
                    column,
                    row: line,
                    count: 1,
                    non_image_count: non_image,
                    center,
                    bounds: rect,
                    maximum_edge: edge,
                });
        }
        Ok(BoardOverview {
            revision,
            bounds,
            columns,
            rows,
            cells: cells.into_values().collect(),
            visible_nodes,
            scanned_candidates,
        })
    }
}
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "validated finite point maps to the bounded u16 grid"
)]
fn cell_index(point: f64, min: f64, max: f64, count: u16) -> u16 {
    if max <= min {
        return 0;
    }
    (((point - min) / (max - min) * f64::from(count))
        .floor()
        .clamp(0.0, f64::from(count - 1))) as u16
}

#[cfg(test)]
#[path = "board-overview-bench.rs"]
mod bench;
#[cfg(test)]
#[path = "board-overview-tests.rs"]
mod tests;
