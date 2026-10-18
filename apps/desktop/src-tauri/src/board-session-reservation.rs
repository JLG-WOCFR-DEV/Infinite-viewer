//! Reserve the global session writer before capturing host state. No generation or durable
//! envelope exists until capture succeeds; cancelled captures release only their own slot.
use super::{BoardWriteRegistry, Draft, Entry, Guard, Slot, WriteFailure, valid_shape};
use crate::native_admission::WritePermit;
use catalog_store::ViewerSessionCameraMode;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReservationKind {
    Document,
    View,
}

impl ReservationKind {
    pub(super) fn of(draft: &Draft) -> Self {
        if draft
            .board
            .is_some_and(|board| board.camera_mode == ViewerSessionCameraMode::View)
        {
            Self::View
        } else {
            Self::Document
        }
    }
}

impl BoardWriteRegistry {
    pub fn reserve_session(
        self: &Arc<Self>,
        kind: ReservationKind,
        permit: WritePermit,
    ) -> Result<Reservation, WriteFailure> {
        self.reserve_session_matching(kind, permit, None)
    }

    pub fn reserve_recovery(
        self: &Arc<Self>,
        target: super::action::Target,
        permit: WritePermit,
    ) -> Result<super::recovery::Reservation, super::action::Failure> {
        target.validate()?;
        if !matches!(permit, WritePermit::Departure(_)) {
            return Err(super::action::Failure::Invalid);
        }
        self.reserve_session_matching(ReservationKind::Document, permit, Some(target))
            .map(|inner| super::recovery::Reservation { inner })
            .map_err(Into::into)
    }

    fn reserve_session_matching(
        self: &Arc<Self>,
        kind: ReservationKind,
        permit: WritePermit,
        recovery: Option<super::action::Target>,
    ) -> Result<Reservation, WriteFailure> {
        if !permit.belongs_to(&self.admission) {
            return Err(WriteFailure::Unavailable);
        }
        let id = Uuid::new_v4();
        let mut state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        if state.session.is_some() || !state.boards.is_empty() {
            return Err(WriteFailure::Pending);
        }
        if let Some(target) = recovery {
            state
                .session_outcome
                .require_recovery(target)
                .map_err(|error| match error {
                    super::action::Failure::Stale => WriteFailure::ChangedEnvelope,
                    _ => WriteFailure::Unavailable,
                })?;
        }
        if kind == ReservationKind::View
            && let Some(failure) = state.session_outcome.blocking_failure()?
        {
            return Err(failure);
        }
        state.session_outcome.begin(id)?;
        state.session = Some(Slot {
            id,
            kind,
            entry: None,
        });
        drop(state);
        self.changes().notify_waiters();
        Ok(Reservation {
            registry: Arc::clone(self),
            id,
            kind,
            permit: Some(permit),
            recovery,
        })
    }
}

pub struct Reservation {
    registry: Arc<BoardWriteRegistry>,
    id: Uuid,
    kind: ReservationKind,
    permit: Option<WritePermit>,
    recovery: Option<super::action::Target>,
}

impl Reservation {
    #[cfg(test)]
    pub const fn id(&self) -> Uuid {
        self.id
    }

    pub fn preparation_failed(
        mut self,
        board: Uuid,
        installation: Option<Uuid>,
        captured: Option<crate::board_session_tracking::CaptureStamp>,
        reason: &'static str,
    ) -> Result<(), WriteFailure> {
        let mut state = self
            .registry
            .state
            .lock()
            .map_err(|_| WriteFailure::Unavailable)?;
        if state
            .session
            .as_ref()
            .is_none_or(|slot| slot.id != self.id || slot.entry.is_some())
        {
            return Err(WriteFailure::Unavailable);
        }
        state
            .session_outcome
            .preparation_failed(self.id, board, installation, captured, reason)?;
        state.session = None;
        // Disarm Drop while holding only registry metadata; release the admission lease afterward.
        let permit = self.permit.take();
        drop(state);
        drop(permit);
        self.registry.changes().notify_waiters();
        Ok(())
    }

    /// Bind an automatic capture using the identity rechecked under the host lock, even when
    /// the returned draft is malformed. Invalid drafts never decide which failure is retained.
    pub fn bind_view(
        self,
        draft: Draft,
        context: crate::viewport_board_runtime::BoardContext,
        installation: Uuid,
        captured: Option<crate::board_session_tracking::CaptureStamp>,
    ) -> Result<Guard, WriteFailure> {
        let valid = self.kind == ReservationKind::View
            && captured.is_some_and(|stamp| stamp.installation == installation)
            && draft.capture_stamp == captured
            && matches!(draft.destination, catalog_store::ViewerSessionDestination::Board { id, .. } if id == context.id)
            && draft.board.is_some_and(|board| {
                board.expected_revision == context.revision
                    && board.camera_mode == ViewerSessionCameraMode::View
            });
        let validation = if valid {
            validate(&draft, self.kind)
        } else {
            Err(WriteFailure::Rejected("invalidCapture"))
        };
        if let Err(error) = validation {
            self.preparation_failed(context.id, Some(installation), captured, "invalidCapture")?;
            return Err(error);
        }
        self.bind_validated(draft)
    }

    pub fn bind(self, draft: Draft) -> Result<Guard, WriteFailure> {
        // Validation/encoding are outside the metadata lock and happen once per capture.
        if let Err(error) = validate(&draft, self.kind) {
            if self.kind == ReservationKind::View
                && let catalog_store::ViewerSessionDestination::Board { id, .. } = draft.destination
            {
                self.preparation_failed(
                    id,
                    draft.capture_stamp.map(|stamp| stamp.installation),
                    draft.capture_stamp,
                    "invalidCapture",
                )?;
            }
            return Err(error);
        }
        self.bind_validated(draft)
    }

    fn bind_validated(mut self, draft: Draft) -> Result<Guard, WriteFailure> {
        if let Some(target) = self.recovery
            && (draft.activation_id.is_some() || !target.matches(target.checkpoint, &draft))
        {
            return Err(WriteFailure::ChangedEnvelope);
        }
        let entry = Entry {
            draft: Arc::new(draft),
            checkpoint: None,
            receipt: None,
            running: true,
            attempted: false,
            recovery_of: self.recovery.map(|target| target.checkpoint),
        };
        let mut state = self
            .registry
            .state
            .lock()
            .map_err(|_| WriteFailure::Unavailable)?;
        state
            .session
            .as_ref()
            .filter(|slot| slot.id == self.id && slot.entry.is_none())
            .ok_or(WriteFailure::Unavailable)?;
        // This exception belongs only to an explicit installed destination under the
        // drained departure lease. A foreground capture cannot retire another installation.
        let replacing = entry.draft.activation_id.is_some_and(|id| {
            entry.draft.capture_stamp == Some(crate::board_session_tracking::CaptureStamp::initial(id))
        }) && matches!(self.permit, Some(WritePermit::Departure(_)));
        if let Some(target) = self.recovery {
            state
                .session_outcome
                .bind_recovery(self.id, &entry.draft, target)?;
        } else {
            state.session_outcome.bind(self.id, &entry.draft, replacing)?;
        }
        let slot = state.session.as_mut().ok_or(WriteFailure::Unavailable)?;
        let permit = self.permit.take().ok_or(WriteFailure::Unavailable)?;
        let guard = Guard::new(Arc::clone(&self.registry), self.id, &entry, permit);
        slot.entry = Some(entry);
        drop(state);
        self.registry.changes().notify_waiters();
        Ok(guard)
    }
}

fn validate(draft: &Draft, kind: ReservationKind) -> Result<(), WriteFailure> {
    let bytes =
        serde_json::to_vec(&draft.destination).map_err(|_| WriteFailure::Rejected("invalidRequest"))?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err(WriteFailure::Capacity);
    }
    if draft.saved_at_ms < 0
        || !valid_shape(draft)
        || ReservationKind::of(draft) != kind
        || (kind == ReservationKind::View && draft.activation_id.is_some())
    {
        return Err(WriteFailure::Rejected("invalidRequest"));
    }
    Ok(())
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if self.permit.is_some()
            && let Ok(mut state) = self.registry.state.lock()
            && state
                .session
                .as_ref()
                .is_some_and(|slot| slot.id == self.id && slot.entry.is_none())
        {
            let _ = state
                .session_outcome
                .transition(self.id, super::outcome::Phase::Abandoned, None);
            state.session = None;
            drop(state);
            self.registry.write_changed.notify_waiters();
        }
    }
}
