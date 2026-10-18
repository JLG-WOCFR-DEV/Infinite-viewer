//! Native ownership of immutable writes, including outcomes that outlive their IPC caller.
//! Locks protect admission metadata only: never hold one during `SQLite`, host access or an await.
use crate::native_admission::{NativeAdmission, WritePermit};
use catalog_store::{BoardCameraRevision, BoardCommand, BoardOperationReceipt, CatalogError, CatalogStore};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tokio::sync::Notify;
use uuid::Uuid;

const MAX_PENDING_BYTES: usize = 32 * 1024 * 1024;
const MAX_PENDING_BOARDS: usize = 64;

#[path = "board-write-queue.rs"]
mod queue;
#[path = "board-session-write.rs"]
pub mod session;

#[derive(Default)]
struct RegistryState {
    boards: BTreeMap<Uuid, Entry>,
    session: Option<session::Slot>,
    session_outcome: session::outcome::Journal,
    session_status: session::status::Sequencer,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardWriteRequest {
    pub board_id: Uuid,
    pub expected_revision: u64,
    pub operation_id: Uuid,
    pub command: BoardCommand,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WriteOrigin {
    Document,
    Gesture,
    Camera { scope_generation: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CameraWriteReceipt {
    pub revision: u64,
    pub proof: Option<BoardCameraRevision>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WriteFailure {
    #[error("document operation rejected: {0}")]
    Rejected(&'static str),
    #[error("document operation outcome is unconfirmed; retry the original operation")]
    Unconfirmed,
    #[error("a document operation is still running or awaiting reconciliation")]
    Pending,
    #[error("session checkpoint {0} must complete before this document operation")]
    CheckpointBlocked(Uuid),
    #[error("session checkpoint {0} was rejected; explicit view recovery is required")]
    CheckpointRejected(Uuid),
    #[error("session checkpoint {0} could not be prepared; explicit view recovery is required")]
    CheckpointPreparationFailed(Uuid),
    #[error("document operation envelope changed")]
    ChangedEnvelope,
    #[error("native document operation capacity exceeded")]
    Capacity,
    #[error("native document operation registry unavailable")]
    Unavailable,
}

struct Entry {
    request: Arc<BoardWriteRequest>,
    origin: WriteOrigin,
    fingerprint: [u8; 32],
    bytes: usize,
    running: bool,
    uncertain: bool,
    receipt: Option<BoardOperationReceipt>,
}

#[derive(Default)]
pub struct BoardWriteRegistry {
    pub admission: Arc<NativeAdmission>,
    #[cfg(feature = "e2e")]
    pub e2e_pause: Arc<crate::board_write_e2e::WritePause>,
    state: Mutex<RegistryState>,
    write_changed: Notify,
}

impl BoardWriteRegistry {
    /// Register and enable the notification before checking whether reservation is possible.
    pub const fn changes(&self) -> &Notify {
        &self.write_changed
    }

    #[cfg(test)]
    pub fn admit(
        self: &Arc<Self>,
        request: BoardWriteRequest,
        origin: WriteOrigin,
    ) -> Result<BoardWriteGuard, WriteFailure> {
        let activity = self.admission.activity().map_err(|_| WriteFailure::Pending)?;
        self.admit_with_permit(request, origin, WritePermit::Activity(activity))
    }

    pub fn admit_with_permit(
        self: &Arc<Self>,
        request: BoardWriteRequest,
        origin: WriteOrigin,
        permit: WritePermit,
    ) -> Result<BoardWriteGuard, WriteFailure> {
        if !permit.belongs_to(&self.admission) {
            return Err(WriteFailure::Unavailable);
        }
        let prepared = Prepared::new(request, origin)?;
        let mut state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        if state.session.is_some() {
            return Err(WriteFailure::Pending);
        }
        let entry = prepared.retain(&mut state.boards, false)?;
        let guard = BoardWriteGuard {
            _permit: permit,
            registry: Arc::clone(self),
            request: Arc::clone(&entry.request),
            uncertain: entry.uncertain,
            receipt: entry.receipt,
            finished: false,
        };
        drop(state);
        Ok(guard)
    }

    pub fn unresolved(&self) -> Result<Vec<(BoardWriteRequest, WriteOrigin)>, WriteFailure> {
        let state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        let entries = &state.boards;
        if entries.values().any(|entry| entry.running) {
            return Err(WriteFailure::Pending);
        }
        let unresolved = entries
            .values()
            .map(|entry| ((*entry.request).clone(), entry.origin))
            .collect();
        drop(state);
        Ok(unresolved)
    }

    #[cfg(test)]
    pub fn pending_camera(&self, board: Uuid) -> Result<Option<(BoardWriteRequest, u64)>, WriteFailure> {
        let state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        let entries = &state.boards;
        let pending = entries.get(&board).and_then(|entry| match entry.origin {
            WriteOrigin::Camera { scope_generation } => Some(((*entry.request).clone(), scope_generation)),
            _ => None,
        });
        drop(state);
        Ok(pending)
    }

    pub fn contains(&self, board: Uuid, operation: Uuid) -> Result<bool, WriteFailure> {
        let state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        let entries = &state.boards;
        let contains = entries
            .get(&board)
            .is_some_and(|entry| entry.request.operation_id == operation);
        drop(state);
        Ok(contains)
    }
}

/// Encode once before taking the metadata lock, including when the command has to wait.
struct Prepared {
    request: Arc<BoardWriteRequest>,
    origin: WriteOrigin,
    fingerprint: [u8; 32],
    bytes: usize,
}

impl Prepared {
    fn new(request: BoardWriteRequest, origin: WriteOrigin) -> Result<Self, WriteFailure> {
        let encoded = serde_json::to_vec(&(request.board_id, request.expected_revision, &request.command))
            .map_err(|_| WriteFailure::Rejected("invalidRequest"))?;
        let limit = if matches!(
            request.command,
            BoardCommand::TranslateSelection { .. } | BoardCommand::ScaleSelection { .. }
        ) {
            8 * 1024 * 1024
        } else {
            2 * 1024 * 1024
        };
        if encoded.len() > limit {
            return Err(WriteFailure::Capacity);
        }
        if request.board_id.is_nil() || request.operation_id.is_nil() {
            return Err(WriteFailure::Rejected("invalidRequest"));
        }
        Ok(Self {
            request: Arc::new(request),
            origin,
            fingerprint: Sha256::digest(&encoded).into(),
            bytes: encoded.len(),
        })
    }

    fn retain(
        self,
        entries: &mut BTreeMap<Uuid, Entry>,
        prior_uncertain: bool,
    ) -> Result<&Entry, WriteFailure> {
        let Self {
            request,
            origin,
            fingerprint,
            bytes,
        } = self;
        if entries.values().any(|entry| {
            entry.request.operation_id == request.operation_id && entry.request.board_id != request.board_id
        }) {
            return Err(WriteFailure::ChangedEnvelope);
        }
        if let Some(entry) = entries.get_mut(&request.board_id) {
            if entry.request.operation_id != request.operation_id {
                return Err(WriteFailure::Pending);
            }
            if entry.fingerprint != fingerprint || entry.origin != origin {
                return Err(WriteFailure::ChangedEnvelope);
            }
            // Retry metadata is monotone and is not part of the immutable command hash.
            // Record it even when the original producer is still alive.
            entry.uncertain |= prior_uncertain;
            if entry.running {
                return Err(WriteFailure::Pending);
            }
            entry.running = true;
        } else {
            if entries.len() >= MAX_PENDING_BOARDS
                || entries.values().map(|e| e.bytes).sum::<usize>() + bytes > MAX_PENDING_BYTES
            {
                return Err(WriteFailure::Capacity);
            }
            entries.insert(
                request.board_id,
                Entry {
                    request: Arc::clone(&request),
                    origin,
                    fingerprint,
                    bytes,
                    running: true,
                    uncertain: prior_uncertain,
                    receipt: None,
                },
            );
        }
        entries.get(&request.board_id).ok_or(WriteFailure::Unavailable)
    }
}

/// Move the guard into the native producer, never leave it owned by the awaiting IPC future.
/// Dropping without a confirmed result retains the envelope and blocks other writes to this board.
pub struct BoardWriteGuard {
    _permit: WritePermit,
    registry: Arc<BoardWriteRegistry>,
    request: Arc<BoardWriteRequest>,
    uncertain: bool,
    receipt: Option<BoardOperationReceipt>,
    finished: bool,
}

impl BoardWriteGuard {
    pub fn spawn<T: Send + 'static>(
        self,
        work: impl FnOnce(Self) -> T + Send + 'static,
    ) -> tokio::task::JoinHandle<T> {
        tokio::task::spawn_blocking(move || {
            #[cfg(feature = "e2e")]
            self.registry.e2e_pause.wait();
            work(self)
        })
    }

    pub fn request(&self) -> &BoardWriteRequest {
        &self.request
    }

    pub const fn is_retry(&self) -> bool {
        self.uncertain
    }

    pub fn apply_camera(
        &mut self,
        store: &mut CatalogStore,
        now: i64,
    ) -> Result<CameraWriteReceipt, WriteFailure> {
        if self.finished {
            return Err(WriteFailure::Unavailable);
        }
        let BoardCommand::SaveCamera { camera } = self.request.command else {
            return self.reject("invalidRequest");
        };
        if !self.is_retry() {
            let current = store
                .board_document(self.request.board_id)
                .map_err(|_| WriteFailure::Unconfirmed)?;
            if current.revision != self.request.expected_revision {
                return self.reject("revision");
            }
            if current.camera == camera {
                return Ok(CameraWriteReceipt {
                    revision: current.revision,
                    proof: None,
                });
            }
        }
        self.apply(store, now, || Ok(()))
            .map(|receipt| CameraWriteReceipt {
                revision: receipt.current_revision,
                proof: receipt.camera_revision,
            })
    }

    pub fn apply(
        &mut self,
        store: &mut CatalogStore,
        now: i64,
        fence: impl FnMut() -> Result<(), CatalogError>,
    ) -> Result<BoardOperationReceipt, WriteFailure> {
        if self.finished {
            return Err(WriteFailure::Unavailable);
        }
        if let Some(receipt) = self.receipt {
            return Ok(BoardOperationReceipt {
                replayed: true,
                ..receipt
            });
        }
        let result = store.apply_board_operation_guarded(
            self.request.board_id,
            self.request.expected_revision,
            self.request.operation_id,
            &self.request.command,
            now,
            fence,
        );
        match result {
            Ok(receipt) => {
                let mut state = self
                    .registry
                    .state
                    .lock()
                    .map_err(|_| WriteFailure::Unavailable)?;
                let entry = state
                    .boards
                    .get_mut(&self.request.board_id)
                    .ok_or(WriteFailure::Unavailable)?;
                entry.receipt = Some(receipt);
                self.receipt = Some(receipt);
                drop(state);
                Ok(receipt)
            }
            Err(error) => {
                rejection_reason(&error).map_or(Err(WriteFailure::Unconfirmed), |reason| self.reject(reason))
            }
        }
    }

    pub fn reject<T>(&mut self, reason: &'static str) -> Result<T, WriteFailure> {
        // A stale revision after an unknown outcome is not proof of rejection: its receipt
        // could have expired or an external writer could have changed the catalogue.
        let mut state = self
            .registry
            .state
            .lock()
            .map_err(|_| WriteFailure::Unavailable)?;
        let entry = state
            .boards
            .get(&self.request.board_id)
            .ok_or(WriteFailure::Unavailable)?;
        if entry.uncertain || entry.receipt.is_some() {
            return Err(WriteFailure::Unconfirmed);
        }
        state.boards.remove(&self.request.board_id);
        self.finished = true;
        drop(state);
        self.write_finished();
        Err(WriteFailure::Rejected(reason))
    }

    pub fn finish(mut self) -> Result<(), WriteFailure> {
        self.remove()
    }

    fn remove(&mut self) -> Result<(), WriteFailure> {
        if self.finished {
            return Ok(());
        }
        let mut state = self
            .registry
            .state
            .lock()
            .map_err(|_| WriteFailure::Unavailable)?;
        state.boards.remove(&self.request.board_id);
        self.finished = true;
        drop(state);
        self.write_finished();
        Ok(())
    }

    fn write_finished(&self) {
        self.registry.changes().notify_waiters();
    }
}

impl Drop for BoardWriteGuard {
    fn drop(&mut self) {
        if !self.finished
            && let Ok(mut state) = self.registry.state.lock()
            && let Some(entry) = state.boards.get_mut(&self.request.board_id)
        {
            entry.running = false;
            entry.uncertain = true;
        }
    }
}

pub const fn rejection_reason(error: &CatalogError) -> Option<&'static str> {
    match error {
        CatalogError::BoardRevisionConflict => Some("revision"),
        CatalogError::BoardCapacityExceeded => Some("capacity"),
        CatalogError::SourceQueryRevisionConflict { .. } => Some("sourceChanged"),
        CatalogError::SourceQueryNotFound(_)
        | CatalogError::SourceQueryItemNotFound { .. }
        | CatalogError::AssetLocationNotFound
        | CatalogError::AssetNotFound(_) => Some("sourceUnavailable"),
        CatalogError::InvalidBoardOperation
        | CatalogError::InvalidBoardDocument
        | CatalogError::BoardOperationLimit
        | CatalogError::InvalidSourceQueryItems
        | CatalogError::InvalidSourceQuerySelection => Some("invalidRequest"),
        CatalogError::BoardHistoryUnavailable => Some("historyUnavailable"),
        CatalogError::BoardDocumentNotFound(_) => Some("documentUnavailable"),
        _ => None,
    }
}

#[cfg(test)]
#[path = "board-write-registry-bench.rs"]
mod bench;
#[cfg(test)]
#[path = "board-write-registry-tests.rs"]
mod tests;
