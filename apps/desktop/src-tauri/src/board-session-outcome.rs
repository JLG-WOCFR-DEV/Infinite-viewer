//! Bounded session outcomes under the registry lock. A released slot is not a saved view.
use super::action::{Confirmation, Failure as ActionFailure, Target};
use super::{Draft, WriteFailure};
use crate::board_session_tracking::CaptureStamp;
use catalog_store::ViewerSessionDestination;
use serde::Serialize;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Preparing,
    PreparationFailed,
    Saving,
    Unconfirmed,
    Rejected,
    Confirmed,
    Abandoned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Record {
    pub owner: Uuid,
    pub board: Option<Uuid>,
    pub installation: Option<Uuid>,
    pub captured: Option<CaptureStamp>,
    pub phase: Phase,
    pub reason: Option<&'static str>,
    /// Only an owned destination activation may retire an incompatible rejected capture.
    pub replaces: Option<Uuid>,
    /// Same-installation recovery has an installed obligation without a new activation.
    pub recovery_of: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub sequence: String,
    pub checkpoint_id: Option<Uuid>,
    pub board_id: Option<Uuid>,
    pub installation_id: Option<Uuid>,
    pub captured_sequence: Option<String>,
    pub phase: Phase,
    pub reason: Option<&'static str>,
    pub rejected: Option<Failure>,
    pub preparation_failure: Option<Failure>,
    pub retired_rejection: Option<Failure>,
    pub retired_preparation_failure: Option<Failure>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub checkpoint_id: Uuid,
    pub board_id: Option<Uuid>,
    pub installation_id: Option<Uuid>,
    pub captured_sequence: Option<String>,
    pub reason: &'static str,
}

#[derive(Default)]
pub struct Journal {
    sequence: u64,
    latest: Option<Record>,
    blocked: Option<Record>,
    retired: Option<Record>,
    exhausted: bool,
}

impl Journal {
    pub fn snapshot(&self) -> Result<Snapshot, WriteFailure> {
        if self.exhausted {
            return Err(WriteFailure::Unavailable);
        }
        let record = self.latest;
        let captured = record.and_then(|record| record.captured);
        Ok(Snapshot {
            sequence: self.sequence.to_string(),
            checkpoint_id: record.map(|record| record.owner),
            board_id: record.and_then(|record| record.board),
            installation_id: record.and_then(|record| record.installation),
            captured_sequence: captured.map(|stamp| stamp.sequence.to_string()),
            phase: record.map_or(Phase::Idle, |record| record.phase),
            reason: record.and_then(|record| record.reason),
            rejected: failure_of(self.blocked, Phase::Rejected)?,
            preparation_failure: failure_of(self.blocked, Phase::PreparationFailed)?,
            retired_rejection: failure_of(self.retired, Phase::Rejected)?,
            retired_preparation_failure: failure_of(self.retired, Phase::PreparationFailed)?,
        })
    }

    pub fn begin(&mut self, owner: Uuid) -> Result<(), WriteFailure> {
        self.record(Record {
            owner,
            board: None,
            installation: None,
            captured: None,
            phase: Phase::Preparing,
            reason: None,
            replaces: None,
            recovery_of: None,
        })?;
        self.retired = None;
        Ok(())
    }

    pub fn bind(&mut self, owner: Uuid, draft: &Draft, replacing: bool) -> Result<(), WriteFailure> {
        self.bind_owned(owner, draft, replacing, None)
    }

    pub(super) fn bind_recovery(
        &mut self,
        owner: Uuid,
        draft: &Draft,
        target: Target,
    ) -> Result<(), WriteFailure> {
        self.require_recovery(target)
            .map_err(|_| WriteFailure::ChangedEnvelope)?;
        self.bind_owned(owner, draft, false, Some(target))
    }

    fn bind_owned(
        &mut self,
        owner: Uuid,
        draft: &Draft,
        replacing: bool,
        recovery: Option<Target>,
    ) -> Result<(), WriteFailure> {
        self.matching(owner)?;
        let mut next = Record {
            owner,
            board: match draft.destination {
                ViewerSessionDestination::Board { id, .. } => Some(id),
                ViewerSessionDestination::Sources | ViewerSessionDestination::None => None,
            },
            captured: draft.capture_stamp,
            installation: draft.capture_stamp.map(|stamp| stamp.installation),
            phase: Phase::Saving,
            reason: None,
            replaces: None,
            recovery_of: recovery.map(|target| target.checkpoint),
        };
        if recovery.is_some() && self.blocked.is_none_or(|failed| !covers_recovery(next, failed)) {
            return Err(WriteFailure::ChangedEnvelope);
        }
        if let Some(rejected) = self.blocked
            && !covers(next, rejected)
            && recovery.is_none()
        {
            if !replacing {
                return Err(blocking_error(rejected));
            }
            next.replaces = Some(rejected.owner);
        }
        self.record(next)
    }

    pub fn preparation_failed(
        &mut self,
        owner: Uuid,
        board: Uuid,
        installation: Option<Uuid>,
        captured: Option<CaptureStamp>,
        reason: &'static str,
    ) -> Result<(), WriteFailure> {
        if self.matching(owner)?.phase != Phase::Preparing {
            return Err(WriteFailure::Unavailable);
        }
        let failure = Record {
            owner,
            board: Some(board),
            installation,
            captured,
            phase: Phase::PreparationFailed,
            reason: Some(reason),
            replaces: None,
            recovery_of: None,
        };
        self.record(failure)?;
        // A failed recovery preparation must not erase the previously retained failure.
        self.blocked.get_or_insert(failure);
        Ok(())
    }

    pub fn transition(
        &mut self,
        owner: Uuid,
        phase: Phase,
        reason: Option<&'static str>,
    ) -> Result<(), WriteFailure> {
        let current = self.matching(owner)?;
        let next = Record {
            phase,
            reason,
            ..current
        };
        // Installed activations retain their exact envelope on every failure. A replacement
        // must never turn its predecessor into an implicitly resolved second rejection.
        if phase == Phase::Rejected && (next.replaces.is_some() || next.recovery_of.is_some()) {
            return Err(WriteFailure::Unavailable);
        }
        self.record(next)?;
        if phase == Phase::Rejected {
            self.blocked = Some(next);
        } else if phase == Phase::Confirmed
            && let Some(rejected) = self.blocked
        {
            if next.replaces == Some(rejected.owner) {
                self.retired = Some(rejected);
                self.blocked = None;
            } else if covers(next, rejected)
                || (next.recovery_of == Some(rejected.owner) && covers_recovery(next, rejected))
            {
                self.blocked = None;
            }
        }
        Ok(())
    }

    pub fn blocking_failure(&self) -> Result<Option<WriteFailure>, WriteFailure> {
        if self.exhausted {
            return Err(WriteFailure::Unavailable);
        }
        Ok(self.blocked.map(blocking_error))
    }

    pub(super) fn require_recovery(&self, target: Target) -> Result<(), ActionFailure> {
        if self.exhausted {
            return Err(ActionFailure::Unavailable);
        }
        self.blocked
            .filter(|record| matches_target(*record, target))
            .map(|_| ())
            .ok_or(ActionFailure::Stale)
    }

    pub(super) fn retry_result(&self, target: Target) -> Result<Confirmation, ActionFailure> {
        if self.exhausted {
            return Err(ActionFailure::Unavailable);
        }
        if self.blocked.is_some_and(|record| matches_target(record, target)) {
            return Err(ActionFailure::RecoveryRequired);
        }
        let record = self
            .latest
            .filter(|record| record.phase == Phase::Confirmed && matches_target(*record, target))
            .ok_or(ActionFailure::Stale)?;
        Ok(Confirmation {
            target,
            captured_sequence: record
                .captured
                .ok_or(ActionFailure::Unavailable)?
                .sequence
                .to_string(),
        })
    }

    #[cfg(test)]
    fn rejected_owner(&self) -> Result<Option<Uuid>, WriteFailure> {
        self.blocking_failure().map(|failure| match failure {
            Some(WriteFailure::CheckpointRejected(owner)) => Some(owner),
            _ => None,
        })
    }

    fn matching(&self, owner: Uuid) -> Result<Record, WriteFailure> {
        if self.exhausted {
            return Err(WriteFailure::Unavailable);
        }
        self.latest
            .filter(|record| record.owner == owner)
            .ok_or(WriteFailure::Unavailable)
    }

    fn record(&mut self, record: Record) -> Result<(), WriteFailure> {
        if self.exhausted {
            return Err(WriteFailure::Unavailable);
        }
        if self.latest == Some(record) {
            return Ok(());
        }
        let Some(next) = self.sequence.checked_add(1) else {
            self.exhausted = true;
            return Err(WriteFailure::Unavailable);
        };
        self.sequence = next;
        self.latest = Some(record);
        Ok(())
    }
}

fn matches_target(record: Record, target: Target) -> bool {
    record.owner == target.checkpoint
        && record.board == Some(target.board_id)
        && record.installation == Some(target.installation_id)
}

fn covers_recovery(next: Record, rejected: Record) -> bool {
    rejected.board == next.board
        && rejected.installation == next.installation
        && next.captured.is_some_and(|saved| {
            rejected
                .captured
                .is_none_or(|failed| saved.sequence >= failed.sequence)
        })
}

fn covers(next: Record, rejected: Record) -> bool {
    rejected.board == next.board
        && rejected.installation == next.installation
        && match (rejected.captured, next.captured) {
            (Some(failed), Some(saved)) => {
                failed.installation == saved.installation && saved.sequence >= failed.sequence
            }
            (None, None) => true,
            _ => false,
        }
}

fn failure_of(record: Option<Record>, phase: Phase) -> Result<Option<Failure>, WriteFailure> {
    record
        .filter(|record| record.phase == phase)
        .map(failure_snapshot)
        .transpose()
}

fn blocking_error(record: Record) -> WriteFailure {
    if record.phase == Phase::PreparationFailed {
        WriteFailure::CheckpointPreparationFailed(record.owner)
    } else {
        WriteFailure::CheckpointRejected(record.owner)
    }
}

fn failure_snapshot(record: Record) -> Result<Failure, WriteFailure> {
    Ok(Failure {
        checkpoint_id: record.owner,
        board_id: record.board,
        installation_id: record.installation,
        captured_sequence: record.captured.map(|stamp| stamp.sequence.to_string()),
        reason: record.reason.ok_or(WriteFailure::Unavailable)?,
    })
}

#[cfg(test)]
#[path = "board-session-outcome-tests.rs"]
mod tests;
