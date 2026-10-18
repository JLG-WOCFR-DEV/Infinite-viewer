//! Semantic session status. Observe under host -> registry locks; publish only after both release.
use super::{BoardWriteRegistry, Slot, WriteFailure, action, outcome};
use serde::Serialize;
use uuid::Uuid;

/// Only identity and the dirty edge leave the native host. No camera or change counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Current {
    pub board_id: Uuid,
    pub installation_id: Uuid,
    pub modified: bool,
}

impl From<crate::board_session_producer::View> for Current {
    fn from(view: crate::board_session_producer::View) -> Self {
        Self {
            board_id: view.context.id,
            installation_id: view.installation,
            modified: view.dirty,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Idle,
    Modified,
    Saving,
    Unconfirmed,
    RecoveryRequired,
    Saved,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub phase: outcome::Phase,
    pub target: Option<action::Target>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FailureKind {
    Rejected,
    PreparationFailed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub kind: FailureKind,
    pub checkpoint_id: Uuid,
    pub board_id: Option<Uuid>,
    pub installation_id: Option<Uuid>,
    pub reason: &'static str,
}

impl Failure {
    const fn new(kind: FailureKind, failure: &outcome::Failure) -> Self {
        Self {
            kind,
            checkpoint_id: failure.checkpoint_id,
            board_id: failure.board_id,
            installation_id: failure.installation_id,
            reason: failure.reason,
        }
    }

    fn target(&self) -> Option<action::Target> {
        target(Some(self.checkpoint_id), self.board_id, self.installation_id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Value {
    pub current: Option<Current>,
    pub state: State,
    pub attempt: Attempt,
    /// The original failure remains visible during a newer attempt, including an uncertain recovery.
    pub failure: Option<Failure>,
    pub action: Option<action::Request>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub sequence: String,
    #[serde(flatten)]
    pub value: Value,
}

#[derive(Default)]
pub struct Sequencer {
    sequence: u64,
    latest: Option<Value>,
    exhausted: bool,
}

impl Sequencer {
    fn observe(&mut self, value: Value) -> Result<Snapshot, WriteFailure> {
        if self.exhausted {
            return Err(WriteFailure::Unavailable);
        }
        if self.latest.as_ref() != Some(&value) {
            let Some(next) = self.sequence.checked_add(1) else {
                self.exhausted = true;
                return Err(WriteFailure::Unavailable);
            };
            self.sequence = next;
            self.latest = Some(value.clone());
        }
        Ok(Snapshot {
            sequence: self.sequence.to_string(),
            value,
        })
    }
}

impl BoardWriteRegistry {
    /// Observer failure is terminal for this process. A later read must not revalidate a status
    /// whose next dirty edge can no longer be delivered. There is no implicit observer restart.
    pub fn invalidate_session_status(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.session_status.exhausted = true;
        }
    }

    /// The caller holds the host lock until this observation is sequenced. No I/O or callbacks.
    pub fn session_status(&self, current: Option<Current>) -> Result<Snapshot, WriteFailure> {
        let mut state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        let journal = state.session_outcome.snapshot()?;
        let value = Value::new(current, &journal, state.session.as_ref());
        state.session_status.observe(value)
    }
}

impl Value {
    fn new(current: Option<Current>, journal: &outcome::Snapshot, slot: Option<&Slot>) -> Self {
        let failure = journal
            .rejected
            .as_ref()
            .map(|failure| Failure::new(FailureKind::Rejected, failure))
            .or_else(|| {
                journal
                    .preparation_failure
                    .as_ref()
                    .map(|failure| Failure::new(FailureKind::PreparationFailed, failure))
            });
        let attempt = Attempt {
            phase: journal.phase,
            target: target(journal.checkpoint_id, journal.board_id, journal.installation_id),
        };
        // A host acknowledgement alone cannot hide a still-owned or unconfirmed journal outcome.
        let state = match slot.map(Slot::running) {
            Some(true) => State::Saving,
            Some(false) => State::Unconfirmed,
            None => match journal.phase {
                outcome::Phase::Preparing | outcome::Phase::Saving => State::Saving,
                outcome::Phase::Unconfirmed => State::Unconfirmed,
                _ if failure.is_some() => State::RecoveryRequired,
                _ => current.map_or(State::Idle, |view| {
                    if view.modified {
                        State::Modified
                    } else {
                        State::Saved
                    }
                }),
            },
        };
        let action = next_action(slot, current, &attempt, failure.as_ref());
        Self {
            current,
            state,
            attempt,
            failure,
            action,
        }
    }
}

fn next_action(
    slot: Option<&Slot>,
    current: Option<Current>,
    attempt: &Attempt,
    failure: Option<&Failure>,
) -> Option<action::Request> {
    if let Some(slot) = slot {
        let entry = slot.entry.as_ref()?;
        let target = attempt.target?;
        return (!entry.running && target.matches(slot.id, &entry.draft)).then_some(action::Request {
            kind: action::Kind::Retry,
            target,
        });
    }
    let target = failure?.target()?;
    let current = current?;
    (current.board_id == target.board_id && current.installation_id == target.installation_id).then_some(
        action::Request {
            kind: action::Kind::Recover,
            target,
        },
    )
}

fn target(
    checkpoint: Option<Uuid>,
    board: Option<Uuid>,
    installation: Option<Uuid>,
) -> Option<action::Target> {
    action::Target {
        checkpoint: checkpoint?,
        board_id: board?,
        installation_id: installation?,
    }
    .validate()
    .ok()
}

#[cfg(test)]
#[path = "board-session-status-tests.rs"]
mod tests;
