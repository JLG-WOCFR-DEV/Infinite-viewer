//! One native session writer shares admission with all document writers. Its envelope survives
//! a lost waiter, commit result or publication. No metadata lock is held during I/O or host work.
use super::{BoardWriteRegistry, WriteFailure, rejection_reason};
use crate::native_admission::WritePermit;
use catalog_store::{
    CatalogError, CatalogStore, ViewerSessionBoardCheckpoint, ViewerSessionCheckpoint,
    ViewerSessionDestination, ViewerSessionReceipt,
};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct Draft {
    pub destination: ViewerSessionDestination,
    pub board: Option<ViewerSessionBoardCheckpoint>,
    pub saved_at_ms: i64,
    /// Native installation identity, never serialized into the durable session.
    pub activation_id: Option<uuid::Uuid>,
    /// Exact captured native state; not part of the durable envelope or request hash.
    pub capture_stamp: Option<crate::board_session_tracking::CaptureStamp>,
}

#[path = "board-session-action.rs"]
pub mod action;
#[path = "board-session-activation.rs"]
pub mod activation;
#[path = "board-session-recovery.rs"]
pub mod recovery;
#[path = "board-session-reservation.rs"]
mod reservation;
pub use reservation::ReservationKind;
#[path = "board-session-outcome.rs"]
pub mod outcome;
#[path = "board-session-status.rs"]
pub mod status;

pub(super) struct Slot {
    id: Uuid,
    kind: ReservationKind,
    entry: Option<Entry>,
}

impl Slot {
    pub(super) const fn id(&self) -> Uuid {
        self.id
    }
    pub(super) fn waitable(&self) -> bool {
        self.kind == ReservationKind::View
    }
    pub(super) fn running(&self) -> bool {
        self.entry.as_ref().is_none_or(|entry| entry.running)
    }

    fn bound_mut(&mut self, id: Uuid) -> Result<&mut Entry, WriteFailure> {
        if self.id != id {
            return Err(WriteFailure::Unavailable);
        }
        self.entry.as_mut().ok_or(WriteFailure::Unavailable)
    }
}

pub(super) struct Entry {
    draft: Arc<Draft>,
    checkpoint: Option<Arc<ViewerSessionCheckpoint>>,
    receipt: Option<ViewerSessionReceipt>,
    running: bool,
    attempted: bool,
    recovery_of: Option<Uuid>,
}

impl BoardWriteRegistry {
    pub fn automatic_session_ready(&self) -> Result<bool, WriteFailure> {
        let state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        if let Some(failure) = state.session_outcome.blocking_failure()? {
            return Err(failure);
        }
        let ready = state.session.is_none() && state.boards.is_empty();
        drop(state);
        Ok(ready)
    }
    pub fn session_outcome(&self) -> Result<outcome::Snapshot, WriteFailure> {
        self.state
            .lock()
            .map_err(|_| WriteFailure::Unavailable)?
            .session_outcome
            .snapshot()
    }
    pub fn admit_session(self: &Arc<Self>, draft: Draft, permit: WritePermit) -> Result<Guard, WriteFailure> {
        let kind = ReservationKind::of(&draft);
        self.reserve_session(kind, permit)?.bind(draft)
    }

    /// Retry has no replacement payload: only the original native envelope can resume.
    pub fn resume_session(self: &Arc<Self>, permit: WritePermit) -> Result<Option<Guard>, WriteFailure> {
        self.resume_session_matching(None, permit)
    }

    /// A visible retry must never resume a different checkpoint after a stale status event.
    pub fn resume_session_owner(
        self: &Arc<Self>,
        owner: Uuid,
        permit: WritePermit,
    ) -> Result<Option<Guard>, WriteFailure> {
        self.resume_session_matching(Some(owner), permit)
    }

    fn resume_session_matching(
        self: &Arc<Self>,
        owner: Option<Uuid>,
        permit: WritePermit,
    ) -> Result<Option<Guard>, WriteFailure> {
        if !permit.belongs_to(&self.admission) {
            return Err(WriteFailure::Unavailable);
        }
        let mut state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        let Some(slot) = state.session.as_ref() else {
            return Ok(None);
        };
        if owner.is_some_and(|id| id != slot.id) {
            return Err(WriteFailure::ChangedEnvelope);
        }
        let entry = slot.entry.as_ref().ok_or(WriteFailure::Pending)?;
        if entry.running {
            return Err(WriteFailure::Pending);
        }
        let id = slot.id;
        // A failed status transition must not leave an armed guard whose Drop would relock state.
        state
            .session_outcome
            .transition(id, outcome::Phase::Saving, None)?;
        let entry = state
            .session
            .as_mut()
            .ok_or(WriteFailure::Unavailable)?
            .bound_mut(id)?;
        entry.running = true;
        let guard = Guard::new(Arc::clone(self), id, entry, permit);
        drop(state);
        self.changes().notify_waiters();
        Ok(Some(guard))
    }
}

pub struct Guard {
    id: Uuid,
    registry: Arc<BoardWriteRegistry>,
    _permit: WritePermit,
    draft: Arc<Draft>,
    checkpoint: Option<Arc<ViewerSessionCheckpoint>>,
    receipt: Option<ViewerSessionReceipt>,
    attempted: bool,
    recovery_of: Option<Uuid>,
    finished: bool,
    confirmed: bool,
}

impl Guard {
    pub fn capture_stamp(&self) -> Option<crate::board_session_tracking::CaptureStamp> {
        self.draft.capture_stamp
    }

    pub fn activation_id(&self) -> Option<uuid::Uuid> {
        self.draft.activation_id
    }

    fn new(registry: Arc<BoardWriteRegistry>, id: Uuid, entry: &Entry, permit: WritePermit) -> Self {
        Self {
            id,
            registry,
            _permit: permit,
            draft: Arc::clone(&entry.draft),
            checkpoint: entry.checkpoint.clone(),
            receipt: entry.receipt,
            attempted: entry.attempted,
            recovery_of: entry.recovery_of,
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
            .bound_mut(self.id)?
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
            state
                .session
                .as_mut()
                .ok_or(WriteFailure::Unavailable)?
                .bound_mut(self.id)?
                .attempted = true;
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
                state
                    .session
                    .as_mut()
                    .ok_or(WriteFailure::Unavailable)?
                    .bound_mut(self.id)?
                    .receipt = Some(receipt);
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
            && self.recovery_of.is_none()
            && !self.attempted
            && self.receipt.is_none()
            && let Some(reason) = rejection_reason(error)
        {
            return self
                .remove(outcome::Phase::Rejected, Some(reason))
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
        self.remove(outcome::Phase::Confirmed, None)
            .map_err(|e| e.to_string())
    }

    fn remove(&mut self, phase: outcome::Phase, reason: Option<&'static str>) -> Result<(), WriteFailure> {
        let mut state = self
            .registry
            .state
            .lock()
            .map_err(|_| WriteFailure::Unavailable)?;
        if state.session.as_ref().is_none_or(|slot| slot.id != self.id) {
            return Err(WriteFailure::Unavailable);
        }
        // Record the terminal result before release/wakeup, under this same metadata lock.
        state.session_outcome.transition(self.id, phase, reason)?;
        state.session = None;
        self.finished = true;
        drop(state);
        self.registry.write_changed.notify_waiters();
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
                && draft.capture_stamp.is_none_or(|stamp| {
                    !stamp.installation.is_nil()
                        && draft
                            .activation_id
                            .is_none_or(|id| stamp.installation == id && stamp.sequence == 0)
                })
                && active.is_none_or(|id| !id.uuid().is_nil())
                && selection.exception_count() <= catalog_store::MAX_BOARD_SELECTION_EXCEPTIONS
                && board.expected_revision <= i64::MAX.unsigned_abs()
                && catalog_store::BoardCamera::new(board.camera.x, board.camera.y, board.camera.log2_zoom)
                    .is_ok()
        }
        (ViewerSessionDestination::None | ViewerSessionDestination::Sources, None) => {
            draft.activation_id.is_none() && draft.capture_stamp.is_none()
        }
        _ => false,
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.finished
            && let Ok(mut state) = self.registry.state.lock()
            && let Some(slot) = state.session.as_mut()
            && let Ok(entry) = slot.bound_mut(self.id)
        {
            entry.running = false;
            let _ = state
                .session_outcome
                .transition(self.id, outcome::Phase::Unconfirmed, None);
            drop(state);
            self.registry.write_changed.notify_waiters();
        }
    }
}

#[cfg(test)]
#[path = "board-session-write-bench.rs"]
mod bench;

#[cfg(test)]
#[path = "board-session-refresh-bench.rs"]
mod refresh_bench;
#[cfg(test)]
#[path = "board-session-write-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "board-session-view-bench.rs"]
mod view_bench;
