//! One native session writer shares admission with all document writers. Its envelope survives
//! a lost waiter, commit result or publication. No metadata lock is held during I/O or host work.
use super::{BoardWriteRegistry, WriteFailure, rejection_reason};
use crate::native_admission::WritePermit;
use catalog_store::{
    CatalogError, CatalogStore, ViewerSessionBoardCheckpoint, ViewerSessionCheckpoint,
    ViewerSessionDestination, ViewerSessionReceipt,
};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Draft {
    pub destination: ViewerSessionDestination,
    pub board: Option<ViewerSessionBoardCheckpoint>,
    pub saved_at_ms: i64,
    /// Native installation identity, never serialized into the durable session.
    pub activation_id: Option<uuid::Uuid>,
}

#[path = "board-session-activation.rs"]
pub mod activation;

pub(super) struct Entry {
    draft: Arc<Draft>,
    checkpoint: Option<Arc<ViewerSessionCheckpoint>>,
    receipt: Option<ViewerSessionReceipt>,
    running: bool,
    attempted: bool,
}

impl BoardWriteRegistry {
    pub fn admit_session(self: &Arc<Self>, draft: Draft, permit: WritePermit) -> Result<Guard, WriteFailure> {
        if !permit.belongs_to(&self.admission) {
            return Err(WriteFailure::Unavailable);
        }
        // Encoding and bounded payload checks happen before the admission metadata lock.
        let bytes =
            serde_json::to_vec(&draft.destination).map_err(|_| WriteFailure::Rejected("invalidRequest"))?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(WriteFailure::Capacity);
        }
        if draft.saved_at_ms < 0 || !valid_shape(&draft) {
            return Err(WriteFailure::Rejected("invalidRequest"));
        }
        let mut state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        // Global exclusion also protects the singleton session when the next destination is
        // another board, Sources or None. An unresolved content receipt always goes first.
        if state.session.is_some() || !state.boards.is_empty() {
            return Err(WriteFailure::Pending);
        }
        let entry = Entry {
            draft: Arc::new(draft),
            checkpoint: None,
            receipt: None,
            running: true,
            attempted: false,
        };
        let guard = Guard::new(Arc::clone(self), &entry, permit);
        state.session = Some(entry);
        drop(state);
        Ok(guard)
    }

    /// Retry has no replacement payload: only the original native envelope can resume.
    pub fn resume_session(self: &Arc<Self>, permit: WritePermit) -> Result<Option<Guard>, WriteFailure> {
        if !permit.belongs_to(&self.admission) {
            return Err(WriteFailure::Unavailable);
        }
        let mut state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        let Some(entry) = state.session.as_mut() else {
            return Ok(None);
        };
        if entry.running {
            return Err(WriteFailure::Pending);
        }
        entry.running = true;
        let guard = Guard::new(Arc::clone(self), entry, permit);
        drop(state);
        Ok(Some(guard))
    }
}

pub struct Guard {
    registry: Arc<BoardWriteRegistry>,
    _permit: WritePermit,
    draft: Arc<Draft>,
    checkpoint: Option<Arc<ViewerSessionCheckpoint>>,
    receipt: Option<ViewerSessionReceipt>,
    attempted: bool,
    finished: bool,
    confirmed: bool,
}

impl Guard {
    pub fn activation_id(&self) -> Option<uuid::Uuid> {
        self.draft.activation_id
    }

    fn new(registry: Arc<BoardWriteRegistry>, entry: &Entry, permit: WritePermit) -> Self {
        Self {
            registry,
            _permit: permit,
            draft: Arc::clone(&entry.draft),
            checkpoint: entry.checkpoint.clone(),
            receipt: entry.receipt,
            attempted: entry.attempted,
            finished: false,
            confirmed: false,
        }
    }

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

    fn prepare(&mut self, store: &mut CatalogStore) -> Result<Arc<ViewerSessionCheckpoint>, WriteFailure> {
        if let Some(checkpoint) = &self.checkpoint {
            return Ok(Arc::clone(checkpoint));
        }
        let mut destination = self.draft.destination.clone();
        if let (
            ViewerSessionDestination::Board {
                id,
                selection,
                active,
            },
            Some(board),
        ) = (&mut destination, self.draft.board)
        {
            // A stored active identity can have become hidden or deleted after a content edit.
            // Normalize only that hint before binding the envelope; the full predicate remains
            // unchanged and receives strict document-wide validation in the checkpoint transaction.
            *active = store
                .board_selection_active(*id, board.expected_revision, selection, *active)
                .map_err(|error| self.failure(&error))?;
        }
        let generation = store
            .reserve_viewer_session_generation()
            .map_err(|error| self.failure(&error))?;
        let checkpoint = Arc::new(ViewerSessionCheckpoint {
            generation,
            destination,
            board: self.draft.board,
            saved_at_ms: self.draft.saved_at_ms,
        });
        let mut state = self
            .registry
            .state
            .lock()
            .map_err(|_| WriteFailure::Unavailable)?;
        state
            .session
            .as_mut()
            .ok_or(WriteFailure::Unavailable)?
            .checkpoint = Some(Arc::clone(&checkpoint));
        self.checkpoint = Some(Arc::clone(&checkpoint));
        drop(state);
        Ok(checkpoint)
    }

    pub fn apply(&mut self, store: &mut CatalogStore) -> Result<ViewerSessionReceipt, WriteFailure> {
        self.apply_with(store, CatalogStore::checkpoint_viewer_session)
    }

    fn apply_with(
        &mut self,
        store: &mut CatalogStore,
        write: impl FnOnce(
            &mut CatalogStore,
            &ViewerSessionCheckpoint,
        ) -> Result<ViewerSessionReceipt, CatalogError>,
    ) -> Result<ViewerSessionReceipt, WriteFailure> {
        if self.finished {
            return Err(WriteFailure::Unavailable);
        }
        self.confirmed = false;
        let checkpoint = self.prepare(store)?;
        {
            let mut state = self
                .registry
                .state
                .lock()
                .map_err(|_| WriteFailure::Unavailable)?;
            state.session.as_mut().ok_or(WriteFailure::Unavailable)?.attempted = true;
        }
        // Read the durable receipt again even after a known commit: an external writer must not
        // be hidden by a cached revision. Superseded/conflicting generations remain unresolved.
        let result = write(store, &checkpoint);
        match result {
            Ok(receipt) => {
                let mut state = self
                    .registry
                    .state
                    .lock()
                    .map_err(|_| WriteFailure::Unavailable)?;
                state.session.as_mut().ok_or(WriteFailure::Unavailable)?.receipt = Some(receipt);
                self.receipt = Some(receipt);
                self.attempted = true;
                self.confirmed = true;
                drop(state);
                Ok(receipt)
            }
            Err(error) => {
                let failure = self.failure(&error);
                self.attempted = true;
                Err(failure)
            }
        }
    }

    fn failure(&mut self, error: &CatalogError) -> WriteFailure {
        if self.draft.activation_id.is_none()
            && !self.attempted
            && self.receipt.is_none()
            && let Some(reason) = rejection_reason(error)
        {
            return self
                .remove()
                .map_or_else(|e| e, |()| WriteFailure::Rejected(reason));
        }
        WriteFailure::Unconfirmed
    }

    /// Publication is part of the producer's job. Any failure preserves the exact envelope.
    pub fn acknowledge(
        mut self,
        publish: impl FnOnce(&ViewerSessionCheckpoint, ViewerSessionReceipt) -> Result<(), String>,
    ) -> Result<(), String> {
        if !self.confirmed || self.finished {
            return Err("session outcome has not been confirmed by this producer".into());
        }
        let checkpoint = self.checkpoint.as_ref().ok_or("session envelope unavailable")?;
        let receipt = self.receipt.ok_or("session receipt unavailable")?;
        publish(checkpoint, receipt)?;
        self.remove().map_err(|e| e.to_string())
    }

    fn remove(&mut self) -> Result<(), WriteFailure> {
        let mut state = self
            .registry
            .state
            .lock()
            .map_err(|_| WriteFailure::Unavailable)?;
        state.session = None;
        self.finished = true;
        drop(state);
        Ok(())
    }
}

fn valid_shape(draft: &Draft) -> bool {
    match (&draft.destination, draft.board) {
        (
            ViewerSessionDestination::Board {
                id,
                selection,
                active,
            },
            Some(board),
        ) => {
            !id.is_nil()
                && draft.activation_id.is_none_or(|id| !id.is_nil())
                && active.is_none_or(|id| !id.uuid().is_nil())
                && selection.exception_count() <= catalog_store::MAX_BOARD_SELECTION_EXCEPTIONS
                && board.expected_revision <= i64::MAX.unsigned_abs()
                && catalog_store::BoardCamera::new(board.camera.x, board.camera.y, board.camera.log2_zoom)
                    .is_ok()
        }
        (ViewerSessionDestination::None | ViewerSessionDestination::Sources, None) => {
            draft.activation_id.is_none()
        }
        _ => false,
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.finished
            && let Ok(mut state) = self.registry.state.lock()
            && let Some(entry) = state.session.as_mut()
        {
            entry.running = false;
        }
    }
}

#[cfg(test)]
#[path = "board-session-write-bench.rs"]
mod bench;
#[cfg(test)]
#[path = "board-session-write-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "board-session-view-bench.rs"]
mod view_bench;
