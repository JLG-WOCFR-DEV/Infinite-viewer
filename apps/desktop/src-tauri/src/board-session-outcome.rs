//! Bounded session outcomes under the registry lock. A released slot is not a saved view.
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
    pub captured: Option<CaptureStamp>,
    pub phase: Phase,
    pub reason: Option<&'static str>,
    /// Only an owned destination activation may retire an incompatible rejected capture.
    pub replaces: Option<Uuid>,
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
    pub rejected: Option<Rejection>,
    pub retired_rejection: Option<Rejection>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rejection {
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
    rejected: Option<Record>,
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
            installation_id: captured.map(|stamp| stamp.installation),
            captured_sequence: captured.map(|stamp| stamp.sequence.to_string()),
            phase: record.map_or(Phase::Idle, |record| record.phase),
            reason: record.and_then(|record| record.reason),
            rejected: self.rejected.map(rejection).transpose()?,
            retired_rejection: self.retired.map(rejection).transpose()?,
        })
    }

    pub fn begin(&mut self, owner: Uuid) -> Result<(), WriteFailure> {
        self.record(Record {
            owner,
            board: None,
            captured: None,
            phase: Phase::Preparing,
            reason: None,
            replaces: None,
        })?;
        self.retired = None;
        Ok(())
    }

    pub fn bind(&mut self, owner: Uuid, draft: &Draft, replacing: bool) -> Result<(), WriteFailure> {
        self.matching(owner)?;
        let mut next = Record {
            owner,
            board: match draft.destination {
                ViewerSessionDestination::Board { id, .. } => Some(id),
                ViewerSessionDestination::Sources | ViewerSessionDestination::None => None,
            },
            captured: draft.capture_stamp,
            phase: Phase::Saving,
            reason: None,
            replaces: None,
        };
        if let Some(rejected) = self.rejected
            && !covers(next, rejected)
        {
            if !replacing {
                return Err(WriteFailure::CheckpointRejected(rejected.owner));
            }
            next.replaces = Some(rejected.owner);
        }
        self.record(next)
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
        if phase == Phase::Rejected && next.replaces.is_some() {
            return Err(WriteFailure::Unavailable);
        }
        self.record(next)?;
        if phase == Phase::Rejected {
            self.rejected = Some(next);
        } else if phase == Phase::Confirmed
            && let Some(rejected) = self.rejected
        {
            if next.replaces == Some(rejected.owner) {
                self.retired = Some(rejected);
                self.rejected = None;
            } else if covers(next, rejected) {
                self.rejected = None;
            }
        }
        Ok(())
    }

    pub fn rejected_owner(&self) -> Result<Option<Uuid>, WriteFailure> {
        if self.exhausted {
            return Err(WriteFailure::Unavailable);
        }
        Ok(self.rejected.map(|record| record.owner))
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

fn covers(next: Record, rejected: Record) -> bool {
    rejected.board == next.board
        && match (rejected.captured, next.captured) {
            (Some(failed), Some(saved)) => {
                failed.installation == saved.installation && saved.sequence >= failed.sequence
            }
            (None, None) => true,
            _ => false,
        }
}

fn rejection(record: Record) -> Result<Rejection, WriteFailure> {
    Ok(Rejection {
        checkpoint_id: record.owner,
        board_id: record.board,
        installation_id: record.captured.map(|stamp| stamp.installation),
        captured_sequence: record.captured.map(|stamp| stamp.sequence.to_string()),
        reason: record.reason.ok_or(WriteFailure::Unavailable)?,
    })
}

#[cfg(test)]
#[path = "board-session-outcome-tests.rs"]
mod tests;
