//! Revision-checked operations and durable bounded undo/redo, owned by the Rust catalogue.
use super::board_documents::{check_revision, increment_revision, name, time};
use super::board_node_operations::{self as nodes, NodeSnapshot};
use super::{BoardCamera, BoardNodeMutation, CatalogError, CatalogStore};
#[cfg(test)]
use crate::board_source_append_bench::{Phase, mark};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[path = "board-presence-history.rs"]
mod presence;

pub const MAX_BOARD_HISTORY_ENTRIES: usize = 128;
pub const MAX_BOARD_OPERATION_RECEIPTS: usize = 512;
const MAX_COMMAND_BYTES: usize = 2 * 1024 * 1024;
const MAX_HISTORY_BYTES: i64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum BoardCommand {
    CreateDocument {
        name: String,
    },
    Rename {
        name: String,
    },
    SetDeleted {
        deleted: bool,
    },
    SaveCamera {
        camera: BoardCamera,
    },
    EditNodes {
        mutations: Vec<BoardNodeMutation>,
    },
    AppendAssets {
        assets: Vec<super::BoardAppendAsset>,
    },
    AppendSourceSelection {
        source: super::BoardSourceSelection,
    },
    TranslateSelection {
        selection: super::BoardSelectionToken,
        delta: [f64; 2],
    },
    ScaleSelection {
        selection: super::BoardSelectionToken,
        anchor: [f64; 2],
        factor: f64,
    },
    Undo,
    Redo,
}
impl BoardCommand {
    fn validate(&self) -> Result<(), CatalogError> {
        match self {
            Self::CreateDocument { name: title } | Self::Rename { name: title } => {
                name(title)?;
                Ok(())
            }
            Self::SaveCamera { camera } => {
                BoardCamera::new(camera.x, camera.y, camera.log2_zoom)?;
                Ok(())
            }
            Self::EditNodes { mutations } => {
                if mutations.is_empty() || mutations.len() > super::MAX_BOARD_MUTATION_NODES {
                    return Err(CatalogError::BoardOperationLimit);
                }
                for mutation in mutations {
                    mutation.validate()?;
                }
                Ok(())
            }
            Self::AppendAssets { assets } => super::board_append::validate(assets),
            Self::AppendSourceSelection { source } => source.validate(),
            Self::TranslateSelection { selection, delta } => {
                super::board_translation::validate(*delta, selection)
            }
            Self::ScaleSelection {
                selection,
                anchor,
                factor,
            } => {
                selection.validate()?;
                super::BoardScale::new(*anchor, *factor).map(|_| ())
            }
            _ => Ok(()),
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardOperationReceipt {
    pub board_id: Uuid,
    pub operation_id: Uuid,
    pub committed_revision: u64,
    pub current_revision: u64,
    pub replayed: bool,
    /// Proof that this exact revision step changed only the persisted camera.
    pub camera_revision: Option<BoardCameraRevision>,
}
/// Minted only after a matching committed camera operation, never from IPC or deserialization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardCameraRevision {
    board: Uuid,
    previous: u64,
    current: u64,
}
impl BoardCameraRevision {
    #[must_use]
    pub fn matches(self, board: Uuid, previous: u64, current: u64) -> bool {
        self.board == board && self.previous == previous && self.current == current
    }
    #[must_use]
    pub const fn current(self) -> u64 {
        self.current
    }
}
pub fn camera_revision(
    command: &BoardCommand,
    board: Uuid,
    expected: u64,
    committed: u64,
    current: u64,
) -> Option<BoardCameraRevision> {
    (matches!(command, BoardCommand::SaveCamera { .. })
        && expected.checked_add(1) == Some(committed)
        && committed == current)
        .then_some(BoardCameraRevision {
            board,
            previous: expected,
            current,
        })
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardHistoryStatus {
    pub revision: u64,
    pub undo_count: usize,
    pub redo_count: usize,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct HeaderState {
    name: String,
    deleted_at: Option<i64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    header: Option<HeaderState>,
    nodes: Vec<NodeSnapshot>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum HistorySnapshot {
    Legacy(Snapshot),
    Presence(presence::Snapshot),
}
fn header(tx: &Transaction<'_>, board: Uuid) -> Result<HeaderState, CatalogError> {
    Ok(tx.query_row(
        "SELECT name,deleted_at FROM boards WHERE id=?1 AND document_kind='moodboard'",
        [board],
        |r| {
            Ok(HeaderState {
                name: r.get(0)?,
                deleted_at: r.get(1)?,
            })
        },
    )?)
}
fn replay(tx: &Transaction<'_>, board: Uuid, snapshot: &Snapshot, now: i64) -> Result<(), CatalogError> {
    if let Some(header) = &snapshot.header {
        name(&header.name)?;
        if let Some(deleted) = header.deleted_at {
            time(deleted)?;
        }
        tx.execute(
            "UPDATE boards SET name=?2,deleted_at=?3 WHERE id=?1 AND document_kind='moodboard'",
            params![board, header.name, header.deleted_at],
        )?;
    }
    nodes::replay(tx, board, &snapshot.nodes, now)
}
fn serialize(snapshot: &impl Serialize) -> Result<String, CatalogError> {
    let encoded = serde_json::to_string(snapshot).map_err(|_| CatalogError::InvalidBoardOperation)?;
    if encoded.len() > MAX_COMMAND_BYTES {
        return Err(CatalogError::BoardOperationLimit);
    }
    Ok(encoded)
}
fn read_revision(tx: &Transaction<'_>, board: Uuid) -> Result<u64, CatalogError> {
    let revision: i64 = tx.query_row(
        "SELECT revision FROM boards WHERE id=?1 AND document_kind='moodboard'",
        [board],
        |r| r.get(0),
    )?;
    u64::try_from(revision).map_err(|_| CatalogError::InvalidBoardOperation)
}
fn record_history<S: Serialize>(
    tx: &Transaction<'_>,
    board: Uuid,
    operation: Uuid,
    before: &S,
    after: &S,
) -> Result<i64, CatalogError> {
    let before = serialize(before)?;
    let after = serialize(after)?;
    let (cursor, next): (i64, i64) = tx.query_row(
        "SELECT cursor_sequence,next_sequence FROM board_history_state WHERE board_id=?1",
        [board],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    tx.execute(
        "DELETE FROM board_history WHERE board_id=?1 AND sequence>?2",
        params![board, cursor],
    )?;
    tx.execute("INSERT INTO board_history(board_id,sequence,operation_id,before_json,after_json,byte_count) VALUES (?1,?2,?3,?4,?5,?6)",params![board,next,operation,before,after,i64::try_from(before.len()+after.len()).map_err(|_|CatalogError::BoardOperationLimit)?])?;
    tx.execute(
        "UPDATE board_history_state SET cursor_sequence=?2,next_sequence=?3 WHERE board_id=?1",
        params![
            board,
            next,
            next.checked_add(1).ok_or(CatalogError::BoardOperationLimit)?
        ],
    )?;
    prune_history(tx, board)?;
    Ok(next)
}
fn prune_history(tx: &Transaction<'_>, board: Uuid) -> Result<(), CatalogError> {
    tx.execute("DELETE FROM board_history WHERE board_id=?1 AND sequence NOT IN (SELECT sequence FROM board_history WHERE board_id=?1 ORDER BY sequence DESC LIMIT ?2)",params![board,i64::try_from(MAX_BOARD_HISTORY_ENTRIES).map_err(|_|CatalogError::BoardOperationLimit)?])?;
    while tx.query_row(
        "SELECT COALESCE(SUM(byte_count),0) FROM board_history WHERE board_id=?1",
        [board],
        |r| r.get::<_, i64>(0),
    )? > MAX_HISTORY_BYTES
    {
        tx.execute("DELETE FROM board_history WHERE board_id=?1 AND sequence=(SELECT MIN(sequence) FROM board_history WHERE board_id=?1)",[board])?;
    }
    Ok(())
}
fn move_cursor(tx: &Transaction<'_>, board: Uuid, redo: bool, now: i64) -> Result<(), CatalogError> {
    let cursor: i64 = tx.query_row(
        "SELECT cursor_sequence FROM board_history_state WHERE board_id=?1",
        [board],
        |r| r.get(0),
    )?;
    let query = if redo {
        "SELECT sequence,before_json,after_json,geometry_count FROM board_history WHERE board_id=?1 AND sequence>?2 ORDER BY sequence LIMIT 1"
    } else {
        "SELECT sequence,before_json,after_json,geometry_count FROM board_history WHERE board_id=?1 AND sequence<=?2 ORDER BY sequence DESC LIMIT 1"
    };
    let (sequence, before, after, geometry_count): (i64, String, String, i64) = tx
        .query_row(query, params![board, cursor], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?
        .ok_or(CatalogError::BoardHistoryUnavailable)?;
    if before.len() > MAX_COMMAND_BYTES || after.len() > MAX_COMMAND_BYTES {
        return Err(CatalogError::BoardOperationLimit);
    }
    let before: HistorySnapshot =
        serde_json::from_str(&before).map_err(|_| CatalogError::InvalidBoardOperation)?;
    let after: HistorySnapshot =
        serde_json::from_str(&after).map_err(|_| CatalogError::InvalidBoardOperation)?;
    match (before, after) {
        (HistorySnapshot::Legacy(before), HistorySnapshot::Legacy(after)) => {
            if geometry_count > 0 {
                super::board_translation::replay(
                    tx,
                    board,
                    sequence,
                    usize::try_from(geometry_count).map_err(|_| CatalogError::InvalidBoardOperation)?,
                    redo,
                    now,
                )?;
            } else {
                replay(tx, board, if redo { &after } else { &before }, now)?;
            }
        }
        (HistorySnapshot::Presence(before), HistorySnapshot::Presence(after)) if geometry_count == 0 => {
            presence::replay(tx, board, &before, &after, redo, now)?;
        }
        _ => return Err(CatalogError::InvalidBoardOperation),
    }
    let new_cursor = if redo {
        sequence
    } else {
        tx.query_row(
            "SELECT COALESCE(MAX(sequence),0) FROM board_history WHERE board_id=?1 AND sequence<?2",
            params![board, sequence],
            |r| r.get::<_, i64>(0),
        )?
    };
    tx.execute(
        "UPDATE board_history_state SET cursor_sequence=?2 WHERE board_id=?1",
        params![board, new_cursor],
    )?;
    Ok(())
}
fn apply(
    tx: &Transaction<'_>,
    board: Uuid,
    operation: Uuid,
    command: &BoardCommand,
    now: i64,
) -> Result<(), CatalogError> {
    match command {
        BoardCommand::CreateDocument { name: title } => {
            tx.execute("INSERT INTO boards(id,name,created_at,updated_at,document_kind) VALUES (?1,?2,?3,?3,'moodboard')",params![board,name(title)?,now])?;
            tx.execute("INSERT INTO board_history_state(board_id) VALUES (?1)", [board])?;
        }
        BoardCommand::SaveCamera { camera } => {
            tx.execute(
                "UPDATE boards SET camera_x=?2,camera_y=?3,camera_log2_zoom=?4 WHERE id=?1",
                params![board, camera.x, camera.y, camera.log2_zoom],
            )?;
        }
        BoardCommand::Undo => {
            #[cfg(test)]
            mark(Phase::History);
            move_cursor(tx, board, false, now)?;
        }
        BoardCommand::Redo => {
            #[cfg(test)]
            mark(Phase::History);
            move_cursor(tx, board, true, now)?;
        }
        BoardCommand::Rename { .. } | BoardCommand::SetDeleted { .. } => {
            let before = Snapshot {
                header: Some(header(tx, board)?),
                nodes: Vec::new(),
            };
            match command {
                BoardCommand::Rename { name: title } => {
                    tx.execute(
                        "UPDATE boards SET name=?2 WHERE id=?1",
                        params![board, name(title)?],
                    )?;
                }
                BoardCommand::SetDeleted { deleted } => {
                    tx.execute(
                        "UPDATE boards SET deleted_at=?2 WHERE id=?1",
                        params![board, deleted.then_some(now)],
                    )?;
                }
                _ => return Err(CatalogError::InvalidBoardOperation),
            }
            let after = Snapshot {
                header: Some(header(tx, board)?),
                nodes: Vec::new(),
            };
            record_history(tx, board, operation, &before, &after)?;
        }
        BoardCommand::TranslateSelection { selection, delta } => {
            let empty = Snapshot {
                header: None,
                nodes: Vec::new(),
            };
            let sequence = record_history(tx, board, operation, &empty, &empty)?;
            let count = super::board_translation::apply(tx, board, sequence, selection, *delta, now)?;
            let count = i64::try_from(count).map_err(|_| CatalogError::BoardOperationLimit)?;
            tx.execute("UPDATE board_history SET geometry_count=?3,byte_count=byte_count+?4 WHERE board_id=?1 AND sequence=?2", params![board,sequence,count,count*128])?;
            prune_history(tx, board)?;
        }
        BoardCommand::ScaleSelection {
            selection,
            anchor,
            factor,
        } => {
            let empty = Snapshot {
                header: None,
                nodes: Vec::new(),
            };
            let sequence = record_history(tx, board, operation, &empty, &empty)?;
            let scale = super::BoardScale::new(*anchor, *factor)?;
            let count = super::board_scale::apply(tx, board, sequence, selection, scale, now)?;
            let count = i64::try_from(count).map_err(|_| CatalogError::BoardOperationLimit)?;
            tx.execute("UPDATE board_history SET geometry_count=?3,byte_count=byte_count+?4 WHERE board_id=?1 AND sequence=?2", params![board,sequence,count,count*192])?;
            prune_history(tx, board)?;
        }
        BoardCommand::EditNodes { mutations } => {
            let (before, after) = nodes::mutate(tx, board, mutations, now)?;
            record_history(
                tx,
                board,
                operation,
                &Snapshot {
                    header: None,
                    nodes: before,
                },
                &Snapshot {
                    header: None,
                    nodes: after,
                },
            )?;
        }
        BoardCommand::AppendAssets { assets } => {
            let mutations = super::board_append::mutations(tx, board, assets)?;
            let (before, after) = nodes::mutate(tx, board, &mutations, now)?;
            record_history(
                tx,
                board,
                operation,
                &Snapshot {
                    header: None,
                    nodes: before,
                },
                &Snapshot {
                    header: None,
                    nodes: after,
                },
            )?;
        }
        BoardCommand::AppendSourceSelection { source } => {
            let ids = super::board_source_append::append(tx, board, source, now)?;
            #[cfg(test)]
            mark(Phase::History);
            presence::record_append(tx, board, operation, ids)?;
        }
    }
    Ok(())
}
impl CatalogStore {
    /// Commits a native action with an external scope fence under the writer transaction.
    /// A matching durable receipt is returned before that fence: replay never performs a mutation.
    /// # Errors
    /// Usual operation errors or a rejected fence; rejection rolls back all writes/history.
    pub fn apply_board_operation_guarded(
        &mut self,
        board: Uuid,
        expected: u64,
        operation: Uuid,
        command: &BoardCommand,
        now: i64,
        mut guard: impl FnMut() -> Result<(), CatalogError>,
    ) -> Result<BoardOperationReceipt, CatalogError> {
        self.apply_board_operation_with_hook(board, expected, operation, command, now, &mut |step| {
            if matches!(step, OperationStep::Committed) {
                Ok(())
            } else {
                guard()
            }
        })
    }

    /// Reads header, history and count from one `SQLite` snapshot.
    /// # Errors
    /// Missing document or malformed stored rows.
    pub fn board_document_status(
        &self,
        board: Uuid,
    ) -> Result<(super::BoardDocument, BoardHistoryStatus, usize), CatalogError> {
        let tx = self.connection.unchecked_transaction()?;
        let document = self.board_document(board)?;
        let history = self.board_history_status(board)?;
        let count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM board_nodes WHERE board_id=?1 AND present=1",
            [board],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok((
            document,
            history,
            usize::try_from(count).map_err(|_| CatalogError::InvalidBoardOperation)?,
        ))
    }
    /// Commits one bounded semantic command; retries reuse the exact original envelope.
    /// Receipts retain the last 512 operations, history 128 entries within 32 MiB.
    /// Source links remain nullable; undo restores composition, never an original file.
    /// # Errors
    /// Rejects stale revisions, identifier collisions, foreign nodes, invalid hierarchy or limits.
    pub fn apply_board_operation(
        &mut self,
        board: Uuid,
        expected: u64,
        operation: Uuid,
        command: &BoardCommand,
        now: i64,
    ) -> Result<BoardOperationReceipt, CatalogError> {
        self.apply_board_operation_with_hook(board, expected, operation, command, now, &mut |_| Ok(()))
    }
    fn apply_board_operation_with_hook(
        &mut self,
        board: Uuid,
        expected: u64,
        operation: Uuid,
        command: &BoardCommand,
        now: i64,
        hook: &mut dyn FnMut(OperationStep) -> Result<(), CatalogError>,
    ) -> Result<BoardOperationReceipt, CatalogError> {
        time(now)?;
        command.validate()?;
        if board.is_nil() || operation.is_nil() || expected > i64::MAX.unsigned_abs() {
            return Err(CatalogError::InvalidBoardOperation);
        }
        let request = serde_json::to_vec(&(board, expected, command))
            .map_err(|_| CatalogError::InvalidBoardOperation)?;
        let max_request = if matches!(
            command,
            BoardCommand::TranslateSelection { .. } | BoardCommand::ScaleSelection { .. }
        ) {
            8 * 1024 * 1024
        } else {
            MAX_COMMAND_BYTES
        };
        if request.len() > max_request {
            return Err(CatalogError::BoardOperationLimit);
        }
        let hash = Sha256::digest(&request).to_vec();
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing:Option<(Uuid,Vec<u8>,i64)>=tx.query_row("SELECT board_id,request_hash,committed_revision FROM board_operation_receipts WHERE operation_id=?1",[operation],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        if let Some((owner, original_hash, revision)) = existing {
            if owner != board || original_hash != hash {
                return Err(CatalogError::InvalidBoardOperation);
            }
            let committed_revision =
                u64::try_from(revision).map_err(|_| CatalogError::InvalidBoardOperation)?;
            let current_revision = read_revision(&tx, board)?;
            return Ok(BoardOperationReceipt {
                board_id: board,
                operation_id: operation,
                committed_revision,
                current_revision,
                replayed: true,
                camera_revision: camera_revision(
                    command,
                    board,
                    expected,
                    committed_revision,
                    current_revision,
                ),
            });
        }
        let create = matches!(command, BoardCommand::CreateDocument { .. });
        if create {
            if expected != 0 {
                return Err(CatalogError::BoardRevisionConflict);
            }
        } else {
            check_revision(
                &tx,
                board,
                expected,
                matches!(
                    command,
                    BoardCommand::SetDeleted { .. } | BoardCommand::Undo | BoardCommand::Redo
                ),
            )?;
        }
        // A matching durable receipt is a read; only a new mutation needs the current external scope.
        hook(OperationStep::BeforeMutation)?;
        apply(&tx, board, operation, command, now)?;
        #[cfg(test)]
        mark(Phase::Receipt);
        hook(OperationStep::MutationAndHistory)?;
        if !create {
            increment_revision(&tx, board, now)?;
        }
        let revision = read_revision(&tx, board)?;
        tx.execute("INSERT INTO board_operation_receipts(operation_id,board_id,request_hash,committed_revision) VALUES (?1,?2,?3,?4)",params![operation,board,hash,i64::try_from(revision).map_err(|_|CatalogError::InvalidBoardOperation)?])?;
        tx.execute("DELETE FROM board_operation_receipts WHERE board_id=?1 AND operation_id NOT IN (SELECT operation_id FROM board_operation_receipts WHERE board_id=?1 ORDER BY committed_revision DESC LIMIT ?2)",params![board,i64::try_from(MAX_BOARD_OPERATION_RECEIPTS).map_err(|_|CatalogError::BoardOperationLimit)?])?;
        hook(OperationStep::ReceiptAndRevision)?;
        #[cfg(test)]
        mark(Phase::Commit);
        tx.commit()?;
        #[cfg(test)]
        mark(Phase::Return);
        hook(OperationStep::Committed)?;
        Ok(BoardOperationReceipt {
            board_id: board,
            operation_id: operation,
            committed_revision: revision,
            current_revision: revision,
            replayed: false,
            camera_revision: camera_revision(command, board, expected, revision, revision),
        })
    }
    /// Returns durable undo/redo availability without exposing history payloads.
    /// # Errors
    /// Unavailable document or malformed stored counters.
    pub fn board_history_status(&self, board: Uuid) -> Result<BoardHistoryStatus, CatalogError> {
        self.board_document(board)?;
        let (revision,undo,redo):(i64,i64,i64)=self.connection.query_row("SELECT b.revision,(SELECT COUNT(*) FROM board_history h WHERE h.board_id=s.board_id AND h.sequence<=s.cursor_sequence), (SELECT COUNT(*) FROM board_history h WHERE h.board_id=s.board_id AND h.sequence>s.cursor_sequence) FROM board_history_state s JOIN boards b ON b.id=s.board_id AND b.document_kind='moodboard' WHERE s.board_id=?1",[board],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        Ok(BoardHistoryStatus {
            revision: u64::try_from(revision).map_err(|_| CatalogError::InvalidBoardOperation)?,
            undo_count: usize::try_from(undo).map_err(|_| CatalogError::InvalidBoardOperation)?,
            redo_count: usize::try_from(redo).map_err(|_| CatalogError::InvalidBoardOperation)?,
        })
    }
}
#[derive(Clone, Copy, Debug)]
enum OperationStep {
    BeforeMutation,
    MutationAndHistory,
    ReceiptAndRevision,
    Committed,
}
#[cfg(test)]
#[path = "board-operations-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "board-operations-bench.rs"]
mod bench;

#[cfg(test)]
#[path = "board-append-bench.rs"]
mod append_bench;

#[cfg(test)]
#[path = "board-selection-bench.rs"]
mod selection_bench;
