//! Visible document fit targets, independent of resident textures and camera state.
use super::{BoardNodeId, BoardSpatialBounds, BoardSpatialExtent, CatalogError, CatalogStore};
use rusqlite::{OptionalExtension, Transaction, params, params_from_iter, types::Value};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const MAX_BOARD_FIT_IDS: usize = 1024;
#[derive(Clone, Debug)]
pub enum BoardFitTarget {
    All,
    Nodes(Vec<BoardNodeId>),
    AllExcept(Vec<BoardNodeId>),
}

// Depth accompanies the cache so a cached ancestor cannot hide a too-deep hierarchy.
#[derive(Default)]
pub struct BoardVisibility {
    ancestors: HashMap<Uuid, (bool, usize)>,
}
impl BoardVisibility {
    pub fn hidden(
        &mut self,
        tx: &Transaction<'_>,
        board: Uuid,
        parent: Option<Uuid>,
    ) -> Result<bool, CatalogError> {
        self.ancestor(tx, board, parent, &mut HashSet::new())
            .map(|(hidden, _)| hidden)
    }
    fn ancestor(
        &mut self,
        tx: &Transaction<'_>,
        board: Uuid,
        parent: Option<Uuid>,
        visited: &mut HashSet<Uuid>,
    ) -> Result<(bool, usize), CatalogError> {
        let Some(id) = parent else {
            return Ok((false, 0));
        };
        if let Some(&(hidden, depth)) = self.ancestors.get(&id) {
            if visited.len() + depth > 64 {
                return Err(CatalogError::InvalidBoardOperation);
            }
            return Ok((hidden, depth));
        }
        if !visited.insert(id) || visited.len() > 64 {
            return Err(CatalogError::InvalidBoardOperation);
        }
        let state = tx
            .prepare_cached(
                "SELECT parent_id,present,collapsed,node_kind FROM board_nodes WHERE board_id=?1 AND id=?2",
            )?
            .query_row(params![board, id], |r| {
                Ok((
                    r.get::<_, Option<Uuid>>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .optional()?
            .ok_or(CatalogError::InvalidBoardOperation)?;
        let value = if !state.1 || state.2 {
            (true, 1)
        } else {
            if state.3 != "group" {
                return Err(CatalogError::InvalidBoardOperation);
            }
            let (hidden, depth) = self.ancestor(tx, board, state.0, visited)?;
            (hidden, depth + 1)
        };
        visited.remove(&id);
        self.ancestors.insert(id, value);
        Ok(value)
    }
}

fn target_ids(target: &BoardFitTarget) -> &[BoardNodeId] {
    match target {
        BoardFitTarget::All => &[],
        BoardFitTarget::Nodes(ids) | BoardFitTarget::AllExcept(ids) => ids,
    }
}
impl CatalogStore {
    /// Canonical visible bounds for all content or a compact selection, including nonresident nodes.
    /// Four indexed walks skip hidden descendants; no node payloads, media bindings or pixels are read.
    /// # Errors
    /// Stale/deleted document, foreign/absent/duplicate IDs, over-limit target or malformed hierarchy.
    pub fn board_visible_extent(
        &mut self,
        board: Uuid,
        revision: u64,
        target: &BoardFitTarget,
    ) -> Result<BoardSpatialExtent, CatalogError> {
        let tx = self.connection.transaction()?;
        super::board_documents::check_revision(&tx, board, revision, false)?;
        let ids = target_ids(target);
        if ids.len() > MAX_BOARD_FIT_IDS {
            return Err(CatalogError::BoardOperationLimit);
        }
        let mut seen = HashSet::new();
        for id in ids {
            if !seen.insert(id.uuid()) {
                return Err(CatalogError::InvalidBoardOperation);
            }
        }
        if matches!(target, BoardFitTarget::Nodes(_)) && ids.is_empty() {
            return Ok(BoardSpatialExtent {
                revision,
                bounds: None,
            });
        }
        let key: i64 = tx.query_row(
            "SELECT spatial_board_id FROM board_spatial_documents WHERE board_id=?1",
            [board],
            |r| r.get(0),
        )?;
        let placeholders = std::iter::repeat_n("?", ids.len()).collect::<Vec<_>>().join(",");
        if !ids.is_empty() {
            let parameters = std::iter::once(Value::Blob(board.as_bytes().to_vec()))
                .chain(ids.iter().map(|id| Value::Blob(id.uuid().as_bytes().to_vec())))
                .collect::<Vec<_>>();
            let present:i64=tx.query_row(&format!("SELECT COUNT(*) FROM board_nodes WHERE board_id=? AND present=1 AND id IN ({placeholders})"),params_from_iter(parameters.iter()),|r|r.get(0))?;
            if usize::try_from(present).ok() != Some(ids.len()) {
                return Err(CatalogError::InvalidBoardOperation);
            }
        }
        let filter = if ids.is_empty() {
            String::new()
        } else {
            format!(
                " AND e.node_id {} IN ({placeholders})",
                if matches!(target, BoardFitTarget::AllExcept(_)) {
                    "NOT"
                } else {
                    ""
                }
            )
        };
        let parameters = std::iter::once(Value::Integer(key))
            .chain(ids.iter().map(|id| Value::Blob(id.uuid().as_bytes().to_vec())))
            .collect::<Vec<_>>();
        let mut visibility = BoardVisibility::default();
        let mut values = Vec::with_capacity(4);
        for (column, direction) in [
            ("min_x", "ASC"),
            ("max_x", "DESC"),
            ("min_y", "ASC"),
            ("max_y", "DESC"),
        ] {
            // Schema 24's unique node identity index bounds an explicit target before sorting.
            // Without this, SQLite can walk the entire document's extrema index for an IN list.
            let entries = if matches!(target, BoardFitTarget::Nodes(_)) {
                "board_spatial_entries e INDEXED BY sqlite_autoindex_board_spatial_entries_1"
            } else {
                "board_spatial_entries e"
            };
            let mut statement = tx.prepare(&format!("SELECT e.{column},n.parent_id FROM {entries} JOIN board_nodes n ON n.id=e.node_id WHERE e.spatial_board_id=? {filter} ORDER BY e.{column} {direction}"))?;
            let mut rows = statement.query(params_from_iter(parameters.iter()))?;
            let mut value = None;
            while let Some(row) = rows.next()? {
                if !visibility.hidden(&tx, board, row.get(1)?)? {
                    value = Some(row.get::<_, f64>(0)?);
                    break;
                }
            }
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
#[path = "board-fit-bench.rs"]
mod bench;
#[cfg(test)]
#[path = "board-visible-extent-tests.rs"]
mod tests;
