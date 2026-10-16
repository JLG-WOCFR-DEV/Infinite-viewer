//! Append history changes presence only: retained composition and nullable source links survive.
use crate::CatalogError;
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

use crate::MAX_BOARD_SOURCE_SELECTION;

#[derive(Serialize, Deserialize)]
enum Kind {
    #[serde(rename = "presence-v1")]
    V1,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    kind: Kind,
    present: bool,
    ids: Vec<Uuid>,
}

pub(super) fn record_append(
    tx: &Transaction<'_>,
    board: Uuid,
    operation: Uuid,
    ids: Vec<Uuid>,
) -> Result<(), CatalogError> {
    let before = Snapshot {
        kind: Kind::V1,
        present: false,
        ids: ids.clone(),
    };
    let after = Snapshot {
        kind: Kind::V1,
        present: true,
        ids,
    };
    super::record_history(tx, board, operation, &before, &after)?;
    Ok(())
}

pub(super) fn replay(
    tx: &Transaction<'_>,
    board: Uuid,
    before: &Snapshot,
    after: &Snapshot,
    redo: bool,
    now: i64,
) -> Result<(), CatalogError> {
    if before.present
        || !after.present
        || before.ids != after.ids
        || before.ids.is_empty()
        || before.ids.len() > MAX_BOARD_SOURCE_SELECTION
    {
        return Err(CatalogError::InvalidBoardOperation);
    }
    let mut unique = HashSet::with_capacity(before.ids.len());
    if before.ids.iter().any(|id| id.is_nil() || !unique.insert(*id)) {
        return Err(CatalogError::InvalidBoardOperation);
    }
    // A bounded request table avoids SQLite's parameter limit and repeated scans of the board.
    // It is connection-local and is cleared within the same writer transaction as the replay.
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS board_presence_replay_ids (
            id BLOB PRIMARY KEY NOT NULL CHECK(length(id)=16)
         ) STRICT, WITHOUT ROWID;
         DELETE FROM board_presence_replay_ids;",
    )?;
    {
        let mut insert = tx.prepare("INSERT INTO board_presence_replay_ids(id) VALUES (?1)")?;
        for id in &before.ids {
            insert.execute([id])?;
        }
    }
    let count = i64::try_from(before.ids.len()).map_err(|_| CatalogError::InvalidBoardOperation)?;
    let expected = i64::from(!redo);
    let found: i64 = tx.query_row(
        "SELECT COUNT(*) FROM board_presence_replay_ids r
         JOIN board_nodes n ON n.id=r.id
         WHERE n.board_id=?1 AND n.present=?2 AND n.node_kind='asset'",
        params![board, expected],
        |row| row.get(0),
    )?;
    if found != count {
        return Err(CatalogError::InvalidBoardOperation);
    }
    let changed = tx.execute(
        "UPDATE board_nodes SET present=?3,updated_at=MAX(updated_at,?4)
         WHERE board_id=?1 AND present=?2 AND node_kind='asset'
           AND id IN (SELECT id FROM board_presence_replay_ids)",
        params![board, expected, i64::from(redo), now],
    )?;
    if changed != before.ids.len() {
        return Err(CatalogError::InvalidBoardOperation);
    }
    tx.execute("DELETE FROM board_presence_replay_ids", [])?;
    Ok(())
}
