//! Document-wide translation and exact undo positions, without hydrating media or note bodies.
use crate::{BoardNodeId, BoardSelectionToken, CanvasRect, CatalogError};
use rusqlite::{Transaction, params};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Copy)]
pub struct Placement {
    parent: Option<Uuid>,
    present: bool,
    locked: bool,
    collapsed: bool,
    pub rect: CanvasRect,
}
#[derive(Clone, Copy)]
struct Ancestry {
    blocked: bool,
    collapsed: bool,
    selected: bool,
    depth: usize,
}
const ROOT: Ancestry = Ancestry {
    blocked: false,
    collapsed: false,
    selected: false,
    depth: 0,
};

pub fn validate(delta: [f64; 2], selection: &BoardSelectionToken) -> Result<(), CatalogError> {
    selection.validate()?;
    if delta.iter().any(|v| !v.is_finite() || v.abs() > 1.0e15) || delta == [0.0, 0.0] {
        return Err(CatalogError::InvalidBoardOperation);
    }
    Ok(())
}
fn ancestors(
    id: Option<Uuid>,
    nodes: &BTreeMap<Uuid, Placement>,
    selection: &BoardSelectionToken,
    cache: &mut BTreeMap<Uuid, Ancestry>,
    visiting: &mut HashSet<Uuid>,
) -> Result<Ancestry, CatalogError> {
    let Some(id) = id else {
        return Ok(ROOT);
    };
    if let Some(info) = cache.get(&id) {
        return Ok(*info);
    }
    if visiting.len() == 64 || !visiting.insert(id) {
        return Err(CatalogError::InvalidBoardOperation);
    }
    let node = nodes.get(&id).ok_or(CatalogError::InvalidBoardOperation)?;
    let parent = ancestors(node.parent, nodes, selection, cache, visiting)?;
    let selected = selection.contains(BoardNodeId::new(id)?) && !parent.collapsed;
    let depth = parent.depth + 1;
    if depth > 64 {
        return Err(CatalogError::InvalidBoardOperation);
    }
    let result = Ancestry {
        blocked: parent.blocked || !node.present || node.locked,
        collapsed: parent.collapsed || node.collapsed,
        selected: parent.selected || selected,
        depth,
    };
    visiting.remove(&id);
    cache.insert(id, result);
    Ok(result)
}
pub fn load_nodes(tx: &Transaction<'_>, board: Uuid) -> Result<BTreeMap<Uuid, Placement>, CatalogError> {
    let mut nodes = BTreeMap::new();
    {
        let mut stmt=tx.prepare("SELECT id,parent_id,present,locked,collapsed,x,y,width,height FROM board_nodes WHERE board_id=?1 ORDER BY id")?;
        let mut rows = stmt.query([board])?;
        while let Some(row) = rows.next()? {
            if nodes.len() == 100_000 {
                return Err(CatalogError::BoardOperationLimit);
            }
            nodes.insert(
                row.get(0)?,
                Placement {
                    parent: row.get(1)?,
                    present: row.get(2)?,
                    locked: row.get(3)?,
                    collapsed: row.get(4)?,
                    rect: CanvasRect::new(row.get(5)?, row.get(6)?, row.get(7)?, row.get(8)?)?,
                },
            );
        }
    }
    Ok(nodes)
}
pub fn target_ids(
    nodes: &BTreeMap<Uuid, Placement>,
    selection: &BoardSelectionToken,
) -> Result<Vec<Uuid>, CatalogError> {
    selection.validate()?;
    if selection.exception_ids().any(|id| !nodes.contains_key(&id)) {
        return Err(CatalogError::InvalidBoardOperation);
    }
    let mut cache = BTreeMap::new();
    let mut visiting = HashSet::new();
    let mut targets = Vec::new();
    for (id, node) in nodes {
        let parent = ancestors(node.parent, nodes, selection, &mut cache, &mut visiting)?;
        let selected = (selection.contains(BoardNodeId::new(*id)?) && !parent.collapsed) || parent.selected;
        if selected && node.present && !parent.blocked && !node.locked {
            targets.push(*id);
        }
    }
    Ok(targets)
}
impl crate::CatalogStore {
    /// Native preview membership, evaluated with the same locks/hierarchy policy as the commit.
    /// # Errors
    /// Stale document, foreign IDs or malformed hierarchy/coordinates.
    pub fn board_translation_targets(
        &mut self,
        board: Uuid,
        revision: u64,
        selection: &BoardSelectionToken,
    ) -> Result<Vec<BoardNodeId>, CatalogError> {
        let tx = self.connection.transaction()?;
        crate::board_documents::check_revision(&tx, board, revision, false)?;
        let targets = target_ids(&load_nodes(&tx, board)?, selection)?
            .into_iter()
            .map(BoardNodeId::new)
            .collect::<Result<Vec<_>, _>>()?;
        tx.commit()?;
        Ok(targets)
    }
}

pub fn apply(
    tx: &Transaction<'_>,
    board: Uuid,
    sequence: i64,
    selection: &BoardSelectionToken,
    delta: [f64; 2],
    now: i64,
) -> Result<usize, CatalogError> {
    validate(delta, selection)?;
    let nodes = load_nodes(tx, board)?;
    let targets = target_ids(&nodes, selection)?;
    let mut count = 0;
    let mut history=tx.prepare("INSERT INTO board_geometry_history(board_id,sequence,node_id,before_x,before_y,after_x,after_y) VALUES (?1,?2,?3,?4,?5,?6,?7)")?;
    let mut update = tx.prepare(
        "UPDATE board_nodes SET x=?3,y=?4,updated_at=?5 WHERE board_id=?1 AND id=?2 AND present=1",
    )?;
    for id in targets {
        let node = nodes.get(&id).ok_or(CatalogError::InvalidBoardOperation)?;
        let moved = CanvasRect::new(
            node.rect.x + delta[0],
            node.rect.y + delta[1],
            node.rect.width,
            node.rect.height,
        )?;
        if moved.x.to_bits() == node.rect.x.to_bits() && moved.y.to_bits() == node.rect.y.to_bits() {
            continue;
        }
        history.execute(params![
            board,
            sequence,
            id,
            node.rect.x,
            node.rect.y,
            moved.x,
            moved.y
        ])?;
        if update.execute(params![board, id, moved.x, moved.y, now])? != 1 {
            return Err(CatalogError::InvalidBoardOperation);
        }
        count += 1;
    }
    if count == 0 {
        return Err(CatalogError::InvalidBoardOperation);
    }
    Ok(count)
}
pub fn replay(
    tx: &Transaction<'_>,
    board: Uuid,
    sequence: i64,
    expected: usize,
    redo: bool,
    now: i64,
) -> Result<(), CatalogError> {
    if expected == 0 || expected > 100_000 {
        return Err(CatalogError::BoardOperationLimit);
    }
    let query = if redo {
        "SELECT g.node_id,g.after_x,g.after_y,s.after_width,s.after_height FROM board_geometry_history g LEFT JOIN board_size_history s USING(board_id,sequence,node_id) WHERE g.board_id=?1 AND g.sequence=?2 ORDER BY g.node_id"
    } else {
        "SELECT g.node_id,g.before_x,g.before_y,s.before_width,s.before_height FROM board_geometry_history g LEFT JOIN board_size_history s USING(board_id,sequence,node_id) WHERE g.board_id=?1 AND g.sequence=?2 ORDER BY g.node_id"
    };
    let mut history = tx.prepare(query)?;
    let mut rows = history.query(params![board, sequence])?;
    let mut update = tx.prepare(
        "UPDATE board_nodes SET x=?3,y=?4,updated_at=?5 WHERE board_id=?1 AND id=?2 AND present=1",
    )?;
    let mut resize = tx.prepare("UPDATE board_nodes SET x=?3,y=?4,width=?5,height=?6,updated_at=?7 WHERE board_id=?1 AND id=?2 AND present=1")?;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        let id: Uuid = row.get(0)?;
        let x: f64 = row.get(1)?;
        let y: f64 = row.get(2)?;
        if !x.is_finite() || !y.is_finite() || x.abs() > 1.0e15 || y.abs() > 1.0e15 || count == expected {
            return Err(CatalogError::InvalidBoardOperation);
        }
        let width: Option<f64> = row.get(3)?;
        let height: Option<f64> = row.get(4)?;
        let changed = match (width, height) {
            (None, None) => update.execute(params![board, id, x, y, now])?,
            (Some(w), Some(h)) => {
                CanvasRect::new(x, y, w, h)?;
                resize.execute(params![board, id, x, y, w, h, now])?
            }
            _ => return Err(CatalogError::InvalidBoardOperation),
        };
        if changed != 1 {
            return Err(CatalogError::InvalidBoardOperation);
        }
        count += 1;
    }
    if count != expected {
        return Err(CatalogError::InvalidBoardOperation);
    }
    Ok(())
}
#[cfg(test)]
#[path = "board-translation-bench.rs"]
mod bench;
#[cfg(test)]
#[path = "board-translation-tests.rs"]
mod tests;
