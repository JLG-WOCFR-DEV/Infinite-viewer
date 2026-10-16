//! Uniform native resizing. Positions/dimensions use exact snapshots, shared selection/lock policy.
use crate::{BoardSelectionToken, CanvasRect, CatalogError};
use rusqlite::{Transaction, params};
use uuid::Uuid;
#[derive(Clone, Copy, Debug)]
pub struct BoardScale {
    anchor: [f64; 2],
    factor: f64,
}
impl BoardScale {
    /// Constructs a proportional scale around a fixed native world point.
    /// # Errors
    /// Non-finite/out-of-range values, negative/zero or identity scale.
    pub fn new(anchor: [f64; 2], factor: f64) -> Result<Self, CatalogError> {
        if anchor.iter().any(|v| !v.is_finite() || v.abs() > 1.0e15)
            || !factor.is_finite()
            || !(1.0e-6..=1.0e6).contains(&factor)
            || factor.to_bits() == 1.0_f64.to_bits()
        {
            return Err(CatalogError::InvalidBoardOperation);
        }
        Ok(Self { anchor, factor })
    }
    /// The same f64 transform is used for preview and durable commit.
    /// # Errors
    /// A transformed rectangle exceeds the catalogue's finite world/dimension limits.
    pub fn apply(self, rect: CanvasRect) -> Result<CanvasRect, CatalogError> {
        CanvasRect::new(
            (rect.x - self.anchor[0]).mul_add(self.factor, self.anchor[0]),
            (rect.y - self.anchor[1]).mul_add(self.factor, self.anchor[1]),
            rect.width * self.factor,
            rect.height * self.factor,
        )
    }
}
pub fn apply(
    tx: &Transaction<'_>,
    board: Uuid,
    sequence: i64,
    selection: &BoardSelectionToken,
    scale: BoardScale,
    now: i64,
) -> Result<usize, CatalogError> {
    let nodes = crate::board_translation::load_nodes(tx, board)?;
    let targets = crate::board_translation::target_ids(&nodes, selection)?;
    let mut history = tx.prepare("INSERT INTO board_geometry_history(board_id,sequence,node_id,before_x,before_y,after_x,after_y) VALUES (?1,?2,?3,?4,?5,?6,?7)")?;
    let mut sizes = tx.prepare("INSERT INTO board_size_history(board_id,sequence,node_id,before_width,before_height,after_width,after_height) VALUES (?1,?2,?3,?4,?5,?6,?7)")?;
    let mut count = 0;
    for id in targets {
        let original = nodes.get(&id).ok_or(CatalogError::InvalidBoardOperation)?.rect;
        let rect = scale.apply(original)?;
        if [original.x, original.y, original.width, original.height].map(f64::to_bits)
            == [rect.x, rect.y, rect.width, rect.height].map(f64::to_bits)
        {
            continue;
        }
        history.execute(params![
            board, sequence, id, original.x, original.y, rect.x, rect.y
        ])?;
        sizes.execute(params![
            board,
            sequence,
            id,
            original.width,
            original.height,
            rect.width,
            rect.height
        ])?;
        count += 1;
    }
    if count == 0 {
        return Err(CatalogError::InvalidBoardOperation);
    }
    // Reuse the validated f64 snapshots in one statement. Both history primary keys
    // guarantee one joined row per node; spatial triggers still run inside this transaction.
    let changed = tx.execute(
        "UPDATE board_nodes AS n
         SET x=g.after_x,y=g.after_y,width=s.after_width,height=s.after_height,updated_at=?3
         FROM board_geometry_history AS g
         JOIN board_size_history AS s USING(board_id,sequence,node_id)
         WHERE g.board_id=?1 AND g.sequence=?2
           AND n.board_id=g.board_id AND n.id=g.node_id AND n.present=1",
        params![board, sequence, now],
    )?;
    if changed != count {
        return Err(CatalogError::InvalidBoardOperation);
    }
    Ok(count)
}
#[cfg(test)]
#[path = "board-scale-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "board-scale-bench.rs"]
mod bench;

#[cfg(test)]
#[path = "board-size-step-bench.rs"]
mod size_step_bench;
