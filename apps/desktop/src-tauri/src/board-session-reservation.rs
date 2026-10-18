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
        if !permit.belongs_to(&self.admission) {
            return Err(WriteFailure::Unavailable);
        }
        let id = Uuid::new_v4();
        let mut state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        if state.session.is_some() || !state.boards.is_empty() {
            return Err(WriteFailure::Pending);
        }
        if kind == ReservationKind::View
            && let Some(owner) = state.session_outcome.rejected_owner()?
        {
            return Err(WriteFailure::CheckpointRejected(owner));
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
        })
    }
}

pub struct Reservation {
    registry: Arc<BoardWriteRegistry>,
    id: Uuid,
    kind: ReservationKind,
    permit: Option<WritePermit>,
}

impl Reservation {
    #[cfg(test)]
    pub const fn id(&self) -> Uuid {
        self.id
    }

    pub fn bind(mut self, draft: Draft) -> Result<Guard, WriteFailure> {
        // Validation/encoding are outside the metadata lock and happen once per capture.
        let bytes =
            serde_json::to_vec(&draft.destination).map_err(|_| WriteFailure::Rejected("invalidRequest"))?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(WriteFailure::Capacity);
        }
        if draft.saved_at_ms < 0
            || !valid_shape(&draft)
            || ReservationKind::of(&draft) != self.kind
            || (self.kind == ReservationKind::View && draft.activation_id.is_some())
        {
            return Err(WriteFailure::Rejected("invalidRequest"));
        }
        let entry = Entry {
            draft: Arc::new(draft),
            checkpoint: None,
            receipt: None,
            running: true,
            attempted: false,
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
        state.session_outcome.bind(self.id, &entry.draft, replacing)?;
        let slot = state.session.as_mut().ok_or(WriteFailure::Unavailable)?;
        let permit = self.permit.take().ok_or(WriteFailure::Unavailable)?;
        let guard = Guard::new(Arc::clone(&self.registry), self.id, &entry, permit);
        slot.entry = Some(entry);
        drop(state);
        self.registry.changes().notify_waiters();
        Ok(guard)
    }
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
