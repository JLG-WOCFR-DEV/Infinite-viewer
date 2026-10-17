//! Last committed native foreground checkpoint, independent of document undo and command receipts.
//! The process owner orders admissions and retains immutable envelopes before calling this API.
use crate::{
    BoardCamera, BoardCameraRevision, BoardDocument, BoardNodeId, BoardRestoredSelection,
    BoardSelectionToken, CatalogError, CatalogStore,
};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use uuid::Uuid;

const FORMAT: i64 = 1;
const MAX_DESTINATION_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ViewerSessionDestination {
    None,
    Sources,
    Board {
        id: Uuid,
        selection: BoardSelectionToken,
        active: Option<BoardNodeId>,
    },
}
/// Automatic view checkpoints must not invalidate an already captured content command or gesture.
/// The mode is part of the immutable request hash, never a retry-time option.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewerSessionCameraMode {
    Document,
    View,
}
impl ViewerSessionCameraMode {
    // Serde's skip_serializing_if callback requires &T; this borrow is intentional.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    const fn is_document(&self) -> bool {
        matches!(self, Self::Document)
    }
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ViewerSessionBoardCheckpoint {
    pub expected_revision: u64,
    pub camera: BoardCamera,
    /// Omission preserves the exact encoding of existing document checkpoints.
    #[serde(skip_serializing_if = "ViewerSessionCameraMode::is_document")]
    pub camera_mode: ViewerSessionCameraMode,
}
/// An immutable envelope owned by the native coordinator, never a per-frame IPC payload.
#[derive(Clone, Debug, Serialize)]
pub struct ViewerSessionCheckpoint {
    pub generation: u64,
    pub destination: ViewerSessionDestination,
    pub board: Option<ViewerSessionBoardCheckpoint>,
    pub saved_at_ms: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewerSessionReceipt {
    pub generation: u64,
    pub committed_revision: Option<u64>,
    pub current_revision: Option<u64>,
    pub camera_revision: Option<BoardCameraRevision>,
    pub replayed: bool,
}
#[derive(Clone, Debug)]
pub struct ViewerSessionRestoredBoard {
    pub document: BoardDocument,
    pub selection: BoardRestoredSelection,
}
#[derive(Clone, Debug)]
pub enum ViewerSessionRestoredDestination {
    None,
    Sources,
    Board(Box<ViewerSessionRestoredBoard>),
}
#[derive(Clone, Debug)]
pub struct ViewerSessionRestore {
    pub generation: u64,
    pub destination: ViewerSessionRestoredDestination,
}
#[derive(Clone, Debug)]
pub enum ViewerSessionRead {
    Legacy,
    Ready(ViewerSessionRestore),
    UnknownFormat(i64),
    Corrupt,
    BoardUnavailable { generation: u64, board_id: Uuid },
}

fn encode(value: &impl Serialize) -> Result<Vec<u8>, CatalogError> {
    serde_json::to_vec(value).map_err(|_| CatalogError::InvalidViewerSession)
}
fn validate_destination(destination: &ViewerSessionDestination) -> Result<(), CatalogError> {
    if let ViewerSessionDestination::Board { id, selection, .. } = destination {
        if id.is_nil() {
            return Err(CatalogError::InvalidViewerSession);
        }
        selection.validate()?;
    }
    Ok(())
}
fn validate_checkpoint(checkpoint: &ViewerSessionCheckpoint) -> Result<(), CatalogError> {
    validate_destination(&checkpoint.destination)?;
    if checkpoint.generation == 0
        || checkpoint.generation > i64::MAX.unsigned_abs()
        || checkpoint.saved_at_ms < 0
    {
        return Err(CatalogError::InvalidViewerSession);
    }
    match (&checkpoint.destination, checkpoint.board) {
        (ViewerSessionDestination::Board { .. }, Some(board))
            if board.expected_revision <= i64::MAX.unsigned_abs() =>
        {
            BoardCamera::new(board.camera.x, board.camera.y, board.camera.log2_zoom)?;
        }
        (ViewerSessionDestination::None | ViewerSessionDestination::Sources, None) => (),
        _ => return Err(CatalogError::InvalidViewerSession),
    }
    Ok(())
}
fn checksum(
    generation: i64,
    destination: &str,
    request_hash: &[u8],
    revision: Option<i64>,
) -> Result<Vec<u8>, CatalogError> {
    Ok(Sha256::digest(encode(&(
        FORMAT,
        generation,
        destination,
        request_hash,
        revision,
    ))?)
    .to_vec())
}
struct Record {
    generation: i64,
    destination: ViewerSessionDestination,
    request_hash: Vec<u8>,
    committed_revision: Option<i64>,
}
enum Stored {
    Legacy,
    Ready(Arc<Record>),
    UnknownFormat(i64),
    Corrupt,
}
#[derive(PartialEq, Eq)]
struct RawRecord {
    format: i64,
    generation: i64,
    destination: Option<String>,
    request_hash: Vec<u8>,
    revision: Option<i64>,
    checksum: Vec<u8>,
}
/// At most one bounded, fully validated session per connection. Every use still reads the row and
/// clock in the current `SQLite` transaction and compares all stored bytes. Document state and
/// selection visibility are never cached; external writers cannot hide behind a generation match.
#[derive(Default)]
pub struct ValidationCache {
    entry: Option<(RawRecord, Arc<Record>)>,
}
impl ValidationCache {
    fn remember(&mut self, raw: RawRecord, record: Record) -> Arc<Record> {
        let record = Arc::new(record);
        self.entry = Some((raw, Arc::clone(&record)));
        record
    }
}
fn read_clock(tx: &Transaction<'_>) -> Result<Option<i64>, CatalogError> {
    Ok(tx
        .query_row(
            "SELECT generation FROM viewer_session_clock WHERE singleton=1",
            [],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .filter(|value| *value >= 0))
}
fn read_stored(
    tx: &Transaction<'_>,
    clock: Option<i64>,
    cache: &mut ValidationCache,
) -> Result<Stored, CatalogError> {
    let Some(clock) = clock else {
        cache.entry = None;
        return Ok(Stored::Corrupt);
    };
    let raw = tx.query_row(
        "SELECT format,generation,CASE WHEN length(CAST(destination AS BLOB)) <= 4194304 THEN destination END,request_hash,committed_revision,checksum FROM viewer_session WHERE singleton=1",
        [], |r| Ok(RawRecord { format:r.get(0)?, generation:r.get(1)?, destination:r.get(2)?, request_hash:r.get(3)?, revision:r.get(4)?, checksum:r.get(5)? }),
    ).optional()?;
    let Some(raw) = raw else {
        cache.entry = None;
        return Ok(Stored::Legacy);
    };
    if raw.generation <= 0 || raw.generation > clock {
        cache.entry = None;
        return Ok(Stored::Corrupt);
    }
    if let Some((previous, record)) = &cache.entry
        && *previous == raw
    {
        return Ok(Stored::Ready(Arc::clone(record)));
    }
    cache.entry = None;
    if raw.format != FORMAT {
        return Ok(if raw.format > 0 {
            Stored::UnknownFormat(raw.format)
        } else {
            Stored::Corrupt
        });
    }
    let Some(json) = raw.destination.as_deref() else {
        return Ok(Stored::Corrupt);
    };
    if json.len() > MAX_DESTINATION_BYTES
        || raw.request_hash.len() != 32
        || raw.revision.is_some_and(|r| r < 0)
        || raw.checksum != checksum(raw.generation, json, &raw.request_hash, raw.revision)?
    {
        return Ok(Stored::Corrupt);
    }
    #[cfg(test)]
    tests::phase_probe::record_session_decode();
    let Ok(destination) = serde_json::from_str::<ViewerSessionDestination>(json) else {
        return Ok(Stored::Corrupt);
    };
    // Reject ignored nested fields, duplicate exceptions and noncanonical encodings as corruption.
    if validate_destination(&destination).is_err()
        || encode(&destination)? != json.as_bytes()
        || matches!(destination, ViewerSessionDestination::Board { .. }) != raw.revision.is_some()
    {
        return Ok(Stored::Corrupt);
    }
    let record = Record {
        generation: raw.generation,
        destination,
        request_hash: raw.request_hash.clone(),
        committed_revision: raw.revision,
    };
    Ok(Stored::Ready(cache.remember(raw, record)))
}
fn read_document(tx: &Transaction<'_>, board: Uuid) -> Result<Option<BoardDocument>, CatalogError> {
    Ok(tx
        .query_row(
            &format!(
                "SELECT {} FROM boards WHERE id=?1 AND document_kind='moodboard'",
                crate::board_documents::DOCUMENT_COLUMNS
            ),
            [board],
            crate::board_documents::document,
        )
        .optional()?)
}
fn receipt(
    tx: &Transaction<'_>,
    checkpoint: &ViewerSessionCheckpoint,
    committed: Option<i64>,
    replayed: bool,
) -> Result<ViewerSessionReceipt, CatalogError> {
    let current = match checkpoint.destination {
        ViewerSessionDestination::Board { id, .. } => tx
            .query_row(
                "SELECT revision FROM boards WHERE id=?1 AND document_kind='moodboard'",
                [id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?,
        _ => None,
    };
    let convert = |value: i64| u64::try_from(value).map_err(|_| CatalogError::InvalidViewerSession);
    let committed_revision = committed.map(convert).transpose()?;
    let current_revision = current.map(convert).transpose()?;
    let camera_revision = match (
        &checkpoint.destination,
        checkpoint.board,
        committed_revision,
        current_revision,
    ) {
        (ViewerSessionDestination::Board { id, .. }, Some(board), Some(committed), Some(current))
            if board.camera_mode == ViewerSessionCameraMode::Document =>
        {
            crate::board_operations::camera_revision(
                &crate::BoardCommand::SaveCamera { camera: board.camera },
                *id,
                board.expected_revision,
                committed,
                current,
            )
        }
        _ => None,
    };
    Ok(ViewerSessionReceipt {
        generation: checkpoint.generation,
        committed_revision,
        current_revision,
        camera_revision,
        replayed,
    })
}

impl CatalogStore {
    /// Reserves one persistent monotone generation. A crash may leave a gap, never a reused number.
    /// Call under the native process owner; this does not bind an envelope or change the destination.
    /// # Errors
    /// Corrupt/unknown session, exhausted counter, or database failure. No silent counter repair.
    pub fn reserve_viewer_session_generation(&mut self) -> Result<u64, CatalogError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let clock = read_clock(&tx)?;
        if matches!(
            read_stored(&tx, clock, &mut self.viewer_session_cache)?,
            Stored::Corrupt | Stored::UnknownFormat(_)
        ) {
            return Err(CatalogError::InvalidViewerSession);
        }
        let next = clock
            .ok_or(CatalogError::InvalidViewerSession)?
            .checked_add(1)
            .ok_or(CatalogError::ViewerSessionGenerationExhausted)?;
        tx.execute(
            "UPDATE viewer_session_clock SET generation=?1 WHERE singleton=1",
            [next],
        )?;
        tx.commit()?;
        u64::try_from(next).map_err(|_| CatalogError::InvalidViewerSession)
    }
    /// Persists camera and foreground destination in one transaction, without touching undo or receipts.
    /// `View` preserves content revision and modification time; `Document` advances them for a changed camera.
    /// Exact retries must retain every field, including generation and timestamp. A superseded generation
    /// has an unknown historical outcome; it must never be retried with an automatic replacement identity.
    /// # Errors
    /// Invalid metadata, stale/conflicting generation, stale document revision, selection or database error.
    pub fn checkpoint_viewer_session(
        &mut self,
        checkpoint: &ViewerSessionCheckpoint,
    ) -> Result<ViewerSessionReceipt, CatalogError> {
        self.checkpoint_viewer_session_with_hook(checkpoint, &mut |_| Ok(()))
    }
    fn checkpoint_viewer_session_with_hook(
        &mut self,
        checkpoint: &ViewerSessionCheckpoint,
        hook: &mut dyn FnMut(CheckpointStep) -> Result<(), CatalogError>,
    ) -> Result<ViewerSessionReceipt, CatalogError> {
        validate_checkpoint(checkpoint)?;
        let destination = String::from_utf8(encode(&checkpoint.destination)?)
            .map_err(|_| CatalogError::InvalidViewerSession)?;
        if destination.len() > MAX_DESTINATION_BYTES {
            return Err(CatalogError::BoardOperationLimit);
        }
        let request_hash = Sha256::digest(encode(checkpoint)?).to_vec();
        let generation =
            i64::try_from(checkpoint.generation).map_err(|_| CatalogError::InvalidViewerSession)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let clock = read_clock(&tx)?;
        let existing = read_stored(&tx, clock, &mut self.viewer_session_cache)?;
        if clock.is_none_or(|clock| generation > clock) {
            return Err(CatalogError::InvalidViewerSession);
        }
        match existing {
            Stored::Corrupt | Stored::UnknownFormat(_) => return Err(CatalogError::InvalidViewerSession),
            Stored::Ready(record) if generation < record.generation => {
                return Err(CatalogError::ViewerSessionSuperseded);
            }
            Stored::Ready(record) if generation == record.generation => {
                if record.request_hash != request_hash {
                    return Err(CatalogError::ViewerSessionConflict);
                }
                return receipt(&tx, checkpoint, record.committed_revision, true);
            }
            _ => (),
        }
        hook(CheckpointStep::BeforeMutation)?;
        let committed = if let (
            ViewerSessionDestination::Board {
                id,
                selection,
                active,
            },
            Some(board),
        ) = (&checkpoint.destination, checkpoint.board)
        {
            crate::board_documents::check_revision(&tx, *id, board.expected_revision, false)?;
            Self::board_selection_snapshot_in_transaction(&tx, *id, board.expected_revision, selection)?;
            if Self::visible_selected_active(&tx, *id, selection, *active)? != *active {
                return Err(CatalogError::InvalidViewerSession);
            }
            let current = read_document(&tx, *id)?.ok_or(CatalogError::BoardDocumentNotFound(*id))?;
            if current.camera != board.camera {
                tx.execute(
                    "UPDATE boards SET camera_x=?2,camera_y=?3,camera_log2_zoom=?4 WHERE id=?1",
                    params![id, board.camera.x, board.camera.y, board.camera.log2_zoom],
                )?;
                if board.camera_mode == ViewerSessionCameraMode::Document {
                    crate::board_documents::increment_revision(&tx, *id, checkpoint.saved_at_ms)?;
                }
            }
            Some(
                tx.query_row("SELECT revision FROM boards WHERE id=?1", [id], |r| {
                    r.get::<_, i64>(0)
                })?,
            )
        } else {
            None
        };
        hook(CheckpointStep::CameraWritten)?;
        let checksum = checksum(generation, &destination, &request_hash, committed)?;
        tx.execute("INSERT INTO viewer_session(singleton,format,generation,destination,request_hash,committed_revision,checksum) VALUES (1,?1,?2,?3,?4,?5,?6) ON CONFLICT(singleton) DO UPDATE SET format=excluded.format,generation=excluded.generation,destination=excluded.destination,request_hash=excluded.request_hash,committed_revision=excluded.committed_revision,checksum=excluded.checksum", params![FORMAT,generation,destination,request_hash,committed,checksum])?;
        hook(CheckpointStep::SessionWritten)?;
        let result = receipt(&tx, checkpoint, committed, false)?;
        tx.commit()?;
        // Publish only after commit. If commit returns an error, the next attempt must read and
        // reconcile the actual durable bytes instead of assuming that this candidate was written.
        self.viewer_session_cache.remember(
            RawRecord {
                format: FORMAT,
                generation,
                destination: Some(destination),
                request_hash: request_hash.clone(),
                revision: committed,
                checksum,
            },
            Record {
                generation,
                destination: checkpoint.destination.clone(),
                request_hash,
                committed_revision: committed,
            },
        );
        hook(CheckpointStep::Committed)?;
        Ok(result)
    }
    /// Reads the durable destination and current document in one snapshot. Never repairs or writes.
    /// # Errors
    /// Database, hierarchy or bounds errors are propagated, never converted to an empty selection.
    pub fn read_viewer_session(&mut self) -> Result<ViewerSessionRead, CatalogError> {
        let tx = self.connection.transaction()?;
        let result = match read_stored(&tx, read_clock(&tx)?, &mut self.viewer_session_cache)? {
            Stored::Legacy => ViewerSessionRead::Legacy,
            Stored::Corrupt => ViewerSessionRead::Corrupt,
            Stored::UnknownFormat(format) => ViewerSessionRead::UnknownFormat(format),
            Stored::Ready(record) => {
                let generation =
                    u64::try_from(record.generation).map_err(|_| CatalogError::InvalidViewerSession)?;
                let destination = match &record.destination {
                    ViewerSessionDestination::None => ViewerSessionRestoredDestination::None,
                    ViewerSessionDestination::Sources => ViewerSessionRestoredDestination::Sources,
                    ViewerSessionDestination::Board {
                        id,
                        selection,
                        active,
                    } => {
                        let Some(document) = read_document(&tx, *id)?.filter(|d| d.deleted_at_ms.is_none())
                        else {
                            return Ok(ViewerSessionRead::BoardUnavailable {
                                generation,
                                board_id: *id,
                            });
                        };
                        if record.committed_revision.is_none_or(|revision| {
                            u64::try_from(revision).ok().is_none_or(|r| r > document.revision)
                        }) {
                            return Ok(ViewerSessionRead::Corrupt);
                        }
                        let selection = Self::restore_board_selection_in_transaction(
                            &tx,
                            *id,
                            document.revision,
                            selection,
                            *active,
                        )?;
                        ViewerSessionRestoredDestination::Board(Box::new(ViewerSessionRestoredBoard {
                            document,
                            selection,
                        }))
                    }
                };
                ViewerSessionRead::Ready(ViewerSessionRestore {
                    generation,
                    destination,
                })
            }
        };
        tx.commit()?;
        Ok(result)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CheckpointStep {
    BeforeMutation,
    CameraWritten,
    SessionWritten,
    Committed,
}
#[cfg(test)]
#[path = "viewer-session-tests.rs"]
pub mod tests;
