//! Standalone session actions. Joining happens before admission, and callers never own the work.
use super::{BoardWriteRegistry, Draft, Guard, WriteFailure, outcome::Phase};
use crate::{board_session_tracking::CaptureStamp, native_admission::WritePermit};
use catalog_store::ViewerSessionDestination;
use serde::{Deserialize, Serialize};
use std::{
    future::Future,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    #[serde(rename = "checkpointId")]
    pub checkpoint: Uuid,
    pub board_id: Uuid,
    pub installation_id: Uuid,
}

impl Target {
    pub const fn validate(self) -> Result<Self, Failure> {
        if self.checkpoint.is_nil() || self.board_id.is_nil() || self.installation_id.is_nil() {
            Err(Failure::Invalid)
        } else {
            Ok(self)
        }
    }

    pub(super) fn matches(self, owner: Uuid, draft: &Draft) -> bool {
        self.checkpoint == owner
            && matches!(draft.destination, ViewerSessionDestination::Board { id, .. } if id == self.board_id)
            && draft
                .capture_stamp
                .is_some_and(|stamp| stamp.installation == self.installation_id)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Retry,
    Recover,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub kind: Kind,
    pub target: Target,
}

/// This is evidence for one capture, never a claim that the current view is clean.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Confirmation {
    pub target: Target,
    pub captured_sequence: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    #[error("invalid session action")]
    Invalid,
    #[error("another native operation is in progress")]
    Busy,
    #[error("session action no longer matches the retained outcome")]
    Stale,
    #[error("the rejected capture must be recovered explicitly")]
    RecoveryRequired,
    #[error("session outcome is unconfirmed")]
    Unconfirmed,
    #[error("session action is unavailable")]
    Unavailable,
}

impl From<WriteFailure> for Failure {
    fn from(error: WriteFailure) -> Self {
        match error {
            WriteFailure::Pending | WriteFailure::CheckpointBlocked(_) => Self::Busy,
            WriteFailure::ChangedEnvelope => Self::Stale,
            WriteFailure::CheckpointRejected(_) | WriteFailure::CheckpointPreparationFailed(_) => {
                Self::RecoveryRequired
            }
            WriteFailure::Unconfirmed => Self::Unconfirmed,
            WriteFailure::Rejected(_) | WriteFailure::Capacity | WriteFailure::Unavailable => {
                Self::Unavailable
            }
        }
    }
}

pub enum Retry {
    Write(Guard),
    Confirmed(Confirmation),
}

impl BoardWriteRegistry {
    /// An absent slot is not success. All identity checks and ownership changes are atomic.
    pub fn retry_session(self: &Arc<Self>, target: Target, permit: WritePermit) -> Result<Retry, Failure> {
        target.validate()?;
        if !permit.belongs_to(&self.admission) {
            return Err(Failure::Unavailable);
        }
        let mut state = self.state.lock().map_err(|_| Failure::Unavailable)?;
        let Some(slot) = state.session.as_ref() else {
            return state.session_outcome.retry_result(target).map(Retry::Confirmed);
        };
        if slot.id != target.checkpoint {
            return Err(Failure::Stale);
        }
        let entry = slot.entry.as_ref().ok_or(Failure::Busy)?;
        if !target.matches(slot.id, &entry.draft) {
            return Err(Failure::Stale);
        }
        if entry.running {
            return Err(Failure::Busy);
        }
        state
            .session_outcome
            .transition(target.checkpoint, Phase::Saving, None)?;
        let entry = state
            .session
            .as_mut()
            .ok_or(Failure::Unavailable)?
            .bound_mut(target.checkpoint)?;
        entry.running = true;
        let operation = Guard::new(Arc::clone(self), target.checkpoint, entry, permit);
        drop(state);
        self.changes().notify_waiters();
        Ok(Retry::Write(operation))
    }

    pub fn check_session_recovery(&self, target: Target) -> Result<(), Failure> {
        target.validate()?;
        let state = self.state.lock().map_err(|_| Failure::Unavailable)?;
        if state.session.is_some() {
            return Err(Failure::Busy);
        }
        state.session_outcome.require_recovery(target)
    }
}

impl Guard {
    pub fn action_capture(&self) -> Result<Confirmation, Failure> {
        let ViewerSessionDestination::Board { id, .. } = self.draft.destination else {
            return Err(Failure::Invalid);
        };
        let CaptureStamp {
            installation,
            sequence,
        } = self.capture_stamp().ok_or(Failure::Invalid)?;
        Ok(Confirmation {
            target: Target {
                checkpoint: self.id,
                board_id: id,
                installation_id: installation,
            },
            captured_sequence: sequence.to_string(),
        })
    }
}

type ResultValue = Result<Confirmation, Failure>;
type SharedResult = watch::Receiver<Option<ResultValue>>;

struct Entry {
    request: Request,
    task: Uuid,
    result: SharedResult,
}

#[derive(Default)]
pub struct Actions {
    entry: Mutex<Option<Entry>>,
}

impl Actions {
    pub async fn run<F, Fut>(self: &Arc<Self>, request: Request, work: F) -> ResultValue
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = ResultValue> + Send + 'static,
    {
        request.target.validate()?;
        let mut result = self.start_or_join(request, work)?;
        loop {
            let value = result.borrow_and_update().clone();
            if let Some(value) = value {
                return value;
            }
            result.changed().await.map_err(|_| Failure::Unavailable)?;
        }
    }

    fn start_or_join<F, Fut>(self: &Arc<Self>, request: Request, work: F) -> Result<SharedResult, Failure>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = ResultValue> + Send + 'static,
    {
        let mut slot = self.entry.lock().map_err(|_| Failure::Unavailable)?;
        if let Some(entry) = slot.as_ref() {
            return if entry.request == request {
                Ok(entry.result.clone())
            } else {
                Err(Failure::Busy)
            };
        }
        let task = Uuid::new_v4();
        let (sender, result) = watch::channel(None);
        *slot = Some(Entry {
            request,
            task,
            result: result.clone(),
        });
        let actions = Arc::clone(self);
        // Spawn both producer and supervisor before yielding. The work closure is invoked only
        // inside the supervised task, so even a panic before its first await has a terminal result.
        tokio::spawn(async move {
            let value = tokio::spawn(async move { work().await })
                .await
                .unwrap_or(Err(Failure::Unavailable));
            // Publish before removing the slot; receivers retain their own terminal result.
            sender.send_replace(Some(value));
            if let Ok(mut slot) = actions.entry.lock()
                && slot.as_ref().is_some_and(|entry| entry.task == task)
            {
                *slot = None;
            }
        });
        drop(slot);
        Ok(result)
    }
}

#[cfg(test)]
#[path = "board-session-action-tests.rs"]
mod tests;
