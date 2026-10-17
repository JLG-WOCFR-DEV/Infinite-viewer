//! Revision-fenced spatial reads. No camera, image pixels or renderer state lives here.
use super::{BoardNode, BoardTransform, CanvasRect, CatalogError, CatalogStore};
use rusqlite::{Connection, OptionalExtension, Transaction, functions::FunctionFlags, params};
use uuid::Uuid;

pub const MAX_BOARD_SPATIAL_NODES: usize = 256;
pub const MAX_BOARD_SPATIAL_CANDIDATES: usize = 1_024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardSpatialBounds {
    pub min_x: f64,
    pub max_x: f64,
    pub min_y: f64,
    pub max_y: f64,
}
impl BoardSpatialBounds {
    /// # Errors
    /// Rejects inverted, non-finite or unsafe world bounds.
    pub fn validate(self) -> Result<(), CatalogError> {
        if [self.min_x, self.max_x, self.min_y, self.max_y]
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 1.0e15)
            || self.min_x > self.max_x
            || self.min_y > self.max_y
        {
            return Err(CatalogError::InvalidBoardOperation);
        }
        Ok(())
    }
    #[must_use]
    pub fn for_transform(transform: BoardTransform) -> Self {
        let rect = transform.rect;
        if axis_aligned(transform) {
            return Self {
                min_x: rect.x,
                max_x: rect.x + rect.width,
                min_y: rect.y,
                max_y: rect.y + rect.height,
            };
        }
        let (sin, cos) = transform.rotation_degrees.to_radians().sin_cos();
        let half_x = cos.abs().mul_add(rect.width * 0.5, sin.abs() * rect.height * 0.5);
        let half_y = sin.abs().mul_add(rect.width * 0.5, cos.abs() * rect.height * 0.5);
        let center_x = rect.width.mul_add(0.5, rect.x);
        let center_y = rect.height.mul_add(0.5, rect.y);
        Self {
            min_x: center_x - half_x,
            max_x: center_x + half_x,
            min_y: center_y - half_y,
            max_y: center_y + half_y,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BoardSpatialCursor {
    board: Uuid,
    revision: u64,
    bounds: BoardSpatialBounds,
    after: i64,
}
impl BoardSpatialCursor {
    /// Advance only through an exact camera-only commit, preserving board, bounds and scan position.
    /// A subsequent content mutation still fails the normal catalogue revision check.
    #[must_use]
    pub fn after_camera_save(&self, proof: super::BoardCameraRevision) -> Option<Self> {
        proof
            .matches(self.board, self.revision, proof.current())
            .then(|| Self {
                revision: proof.current(),
                ..self.clone()
            })
    }
}
pub struct BoardSpatialPage {
    pub revision: u64,
    pub nodes: Vec<BoardNode>,
    pub scanned_candidates: usize,
    /// May accompany an empty page when rotated candidates missed the query.
    pub next: Option<BoardSpatialCursor>,
}
pub struct BoardSpatialExtent {
    pub revision: u64,
    pub bounds: Option<BoardSpatialBounds>,
}

pub fn configure_functions(connection: &Connection) -> Result<(), CatalogError> {
    connection.create_scalar_function(
        "board_spatial_bound",
        6,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS,
        |context| {
            let transform = BoardTransform {
                rect: CanvasRect {
                    x: context.get(0)?,
                    y: context.get(1)?,
                    width: context.get(2)?,
                    height: context.get(3)?,
                },
                rotation_degrees: context.get(4)?,
                crop: None,
            };
            transform
                .validate()
                .map_err(|e| rusqlite::Error::UserFunctionError(Box::new(e)))?;
            let bounds = BoardSpatialBounds::for_transform(transform);
            match context.get::<i64>(5)? {
                0 => Ok(bounds.min_x),
                1 => Ok(bounds.max_x),
                2 => Ok(bounds.min_y),
                3 => Ok(bounds.max_y),
                _ => Err(rusqlite::Error::UserFunctionError(Box::new(
                    CatalogError::InvalidBoardOperation,
                ))),
            }
        },
    )?;
    Ok(())
}

fn axis_aligned(transform: BoardTransform) -> bool {
    transform.rotation_degrees.rem_euclid(360.0).abs().to_bits() == 0.0_f64.to_bits()
}

// Separating axes for a rotated rectangle and an axis-aligned viewport, in f64.
pub fn intersects(transform: BoardTransform, bounds: BoardSpatialBounds) -> bool {
    let rect = transform.rect;
    if axis_aligned(transform) {
        return rect.x <= bounds.max_x
            && rect.x + rect.width >= bounds.min_x
            && rect.y <= bounds.max_y
            && rect.y + rect.height >= bounds.min_y;
    }
    let (sin, cos) = transform.rotation_degrees.to_radians().sin_cos();
    let dx = f64::midpoint(bounds.min_x, bounds.max_x) - (rect.width.mul_add(0.5, rect.x));
    let dy = f64::midpoint(bounds.min_y, bounds.max_y) - (rect.height.mul_add(0.5, rect.y));
    let query_x = (bounds.max_x - bounds.min_x) * 0.5;
    let query_y = (bounds.max_y - bounds.min_y) * 0.5;
    let half_x = rect.width * 0.5;
    let half_y = rect.height * 0.5;
    dx.abs() <= cos.abs().mul_add(half_x, sin.abs().mul_add(half_y, query_x))
        && dy.abs() <= sin.abs().mul_add(half_x, cos.abs().mul_add(half_y, query_y))
        && dx.mul_add(cos, dy * sin).abs() <= cos.abs().mul_add(query_x, sin.abs().mul_add(query_y, half_x))
        && (-dx).mul_add(sin, dy * cos).abs()
            <= sin.abs().mul_add(query_x, cos.abs().mul_add(query_y, half_y))
}

fn spatial_board(tx: &Transaction<'_>, board: Uuid, revision: u64) -> Result<i64, CatalogError> {
    super::board_documents::check_revision(tx, board, revision, false)?;
    tx.query_row(
        "SELECT spatial_board_id FROM board_spatial_documents WHERE board_id=?1",
        [board],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(CatalogError::InvalidBoardOperation)
}

const CANDIDATES_SQL: &str = "
WITH candidates AS MATERIALIZED (
  SELECT e.spatial_id, e.node_id
  FROM board_spatial_index r CROSS JOIN board_spatial_entries e ON e.spatial_id=r.spatial_id
  WHERE r.min_x<=?3 AND r.max_x>=?2 AND r.min_y<=?5 AND r.max_y>=?4
    AND r.min_board<=?1 AND r.max_board>=?1 AND e.spatial_board_id=?1 AND e.spatial_id>?6
    AND e.min_x<=?3 AND e.max_x>=?2 AND e.min_y<=?5 AND e.max_y>=?4
  ORDER BY e.spatial_id LIMIT ?7
)
SELECT c.spatial_id, c.node_id, n.x, n.y, n.width, n.height, n.rotation_degrees
FROM candidates c CROSS JOIN board_nodes n ON n.id=c.node_id ORDER BY c.spatial_id";

pub fn page_in_transaction(
    tx: &Transaction<'_>,
    board: Uuid,
    revision: u64,
    bounds: BoardSpatialBounds,
    cursor: Option<&BoardSpatialCursor>,
    limit: usize,
) -> Result<BoardSpatialPage, CatalogError> {
    bounds.validate()?;
    if !(1..=MAX_BOARD_SPATIAL_NODES).contains(&limit) {
        return Err(CatalogError::BoardOperationLimit);
    }
    if cursor.is_some_and(|c| c.board != board || c.revision != revision || c.bounds != bounds) {
        return Err(CatalogError::InvalidBoardOperation);
    }
    let key = spatial_board(tx, board, revision)?;
    let candidates = tx
        .prepare(CANDIDATES_SQL)?
        .query_map(
            params![
                key,
                bounds.min_x,
                bounds.max_x,
                bounds.min_y,
                bounds.max_y,
                cursor.map_or(0, |c| c.after),
                i64::try_from(MAX_BOARD_SPATIAL_CANDIDATES + 1)
                    .map_err(|_| CatalogError::BoardOperationLimit)?
            ],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Uuid>(1)?,
                    BoardTransform {
                        rect: CanvasRect {
                            x: r.get(2)?,
                            y: r.get(3)?,
                            width: r.get(4)?,
                            height: r.get(5)?,
                        },
                        rotation_degrees: r.get(6)?,
                        crop: None,
                    },
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    let mut nodes = Vec::with_capacity(limit);
    let mut scanned_candidates = 0;
    let mut after = 0;
    for &(spatial_id, id, transform) in candidates.iter().take(MAX_BOARD_SPATIAL_CANDIDATES) {
        after = spatial_id;
        scanned_candidates += 1;
        transform.validate()?;
        if intersects(transform, bounds) {
            nodes.push(super::board_node_operations::public_node(tx, board, id)?);
            if nodes.len() == limit {
                break;
            }
        }
    }
    let next = (candidates.len() > scanned_candidates).then_some(BoardSpatialCursor {
        board,
        revision,
        bounds,
        after,
    });
    Ok(BoardSpatialPage {
        revision,
        nodes,
        scanned_candidates,
        next,
    })
}

impl CatalogStore {
    /// Reads up to 256 exact rectangle intersections, checking at most 1024 candidates.
    /// SQL candidate sorting can examine the overlapping region; this is not a per-frame call.
    /// Groups retain world rectangles; collapse visibility is a renderer concern.
    /// # Errors
    /// Rejects stale revisions, deleted documents, invalid bounds and cursor reuse for another query.
    pub fn board_spatial_page(
        &mut self,
        board: Uuid,
        revision: u64,
        bounds: BoardSpatialBounds,
        cursor: Option<&BoardSpatialCursor>,
        limit: usize,
    ) -> Result<BoardSpatialPage, CatalogError> {
        let tx = self.connection.transaction()?;
        page_in_transaction(&tx, board, revision, bounds, cursor, limit)
    }

    /// Reads global canonical bounds with four indexed extrema, without loading nodes or textures.
    /// # Errors
    /// Rejects stale revisions, deleted documents and malformed stored bounds.
    pub fn board_spatial_extent(
        &mut self,
        board: Uuid,
        revision: u64,
    ) -> Result<BoardSpatialExtent, CatalogError> {
        let tx = self.connection.transaction()?;
        let key = spatial_board(&tx, board, revision)?;
        let mut values = Vec::with_capacity(4);
        for (column, direction) in [
            ("min_x", "ASC"),
            ("max_x", "DESC"),
            ("min_y", "ASC"),
            ("max_y", "DESC"),
        ] {
            let value = tx.query_row(&format!("SELECT {column} FROM board_spatial_entries WHERE spatial_board_id=?1 ORDER BY {column} {direction} LIMIT 1"), [key], |r| r.get::<_,f64>(0)).optional()?;
            values.push(value);
        }
        let bounds = match values.as_slice() {
            [Some(min_x), Some(max_x), Some(min_y), Some(max_y)] => Some(BoardSpatialBounds {
                min_x: *min_x,
                max_x: *max_x,
                min_y: *min_y,
                max_y: *max_y,
            }),
            [None, None, None, None] => None,
            _ => return Err(CatalogError::InvalidBoardOperation),
        };
        if let Some(bounds) = bounds {
            bounds.validate()?;
        }
        Ok(BoardSpatialExtent { revision, bounds })
    }
}

#[cfg(test)]
#[path = "board-spatial-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "board-spatial-bench.rs"]
mod bench;
