use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use uuid::Uuid;

pub const SOURCE_INTAKE_AVAILABLE_EVENT: &str = "library://source-intake-available";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceFolderIntake {
    pub batch_grant_id: Uuid,
    pub viewer_open_revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SourceIntakeNotice {
    Folders { intake: SourceFolderIntake },
    Rejected { code: String },
}

#[derive(Debug, Default)]
pub struct SourceIntakeState {
    pending: Mutex<Option<SourceIntakeNotice>>,
}

impl SourceIntakeState {
    pub fn replace(&self, notice: Option<SourceIntakeNotice>) -> Result<Option<Uuid>, String> {
        let previous = std::mem::replace(
            &mut *self
                .pending
                .lock()
                .map_err(|_| "source intake lock is poisoned".to_owned())?,
            notice,
        );
        Ok(match previous {
            Some(SourceIntakeNotice::Folders { intake }) => Some(intake.batch_grant_id),
            _ => None,
        })
    }
    pub fn take(&self) -> Result<Option<SourceIntakeNotice>, String> {
        Ok(self
            .pending
            .lock()
            .map_err(|_| "source intake lock is poisoned".to_owned())?
            .take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn newest_entry_releases_previous_capability_and_consumes_once() -> Result<(), String> {
        let state = SourceIntakeState::default();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let folder = |id| SourceIntakeNotice::Folders {
            intake: SourceFolderIntake {
                batch_grant_id: id,
                viewer_open_revision: 7,
            },
        };
        assert_eq!(state.replace(Some(folder(first)))?, None);
        assert_eq!(state.replace(Some(folder(second)))?, Some(first));
        assert_eq!(state.take()?, Some(folder(second)));
        assert_eq!(state.take()?, None);
        state.replace(Some(folder(first)))?;
        assert_eq!(state.replace(None)?, Some(first));
        assert_eq!(state.take()?, None);
        Ok(())
    }
}
