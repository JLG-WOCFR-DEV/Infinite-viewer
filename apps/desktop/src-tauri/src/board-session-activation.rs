//! Reserve before installation; after installation, persistence is an owned obligation.
use super::{BoardWriteRegistry, CatalogStore, Draft, Guard, WriteFailure, WritePermit};
use catalog_store::{ViewerSessionCheckpoint, ViewerSessionReceipt};
use std::sync::Arc;

pub struct Prepared {
    operation: Option<Guard>,
}

pub struct Installed {
    operation: Guard,
}

impl BoardWriteRegistry {
    pub fn prepare_activation(
        self: &Arc<Self>,
        draft: Draft,
        permit: WritePermit,
    ) -> Result<Prepared, WriteFailure> {
        if draft.activation_id.is_none() {
            return Err(WriteFailure::Rejected("invalidRequest"));
        }
        self.admit_session(draft, permit).map(|operation| Prepared {
            operation: Some(operation),
        })
    }
}

impl Prepared {
    /// Consume before touching the host. A panic after entry retains the obligation too.
    /// This closure is infallible; loading and validation belong before this boundary.
    pub fn install<T>(
        mut self,
        departure: &crate::native_admission::Departure,
        install: impl FnOnce() -> T,
    ) -> Result<(Installed, T), String> {
        // This successful check is the engagement point, not the later host mutation.
        // A newer departure after it waits for our phase, including checkpoint publication.
        departure.current()?;
        let operation = self
            .operation
            .take()
            .ok_or("prepared activation owner is unavailable")?;
        let value = install();
        Ok((Installed { operation }, value))
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if let Some(mut operation) = self.operation.take() {
            // This type never exposes apply/prepare: no generation or SQLite write exists yet.
            let _ = operation.remove(super::outcome::Phase::Abandoned, None);
        }
    }
}

impl Installed {
    pub fn capture_stamp(&self) -> Option<crate::board_session_tracking::CaptureStamp> {
        self.operation.capture_stamp()
    }

    /// Persist even if validation-transaction completion failed after the host changed.
    /// Call only after the host lock AND that transaction have been released.
    pub fn finish<T>(
        mut self,
        store: &mut CatalogStore,
        installed_result: Result<T, String>,
        publish: impl FnOnce(&ViewerSessionCheckpoint, ViewerSessionReceipt, uuid::Uuid) -> Result<(), String>,
    ) -> Result<T, String> {
        let activation = self
            .operation
            .activation_id()
            .ok_or("activation identity unavailable")?;
        self.operation.apply(store).map_err(|error| error.to_string())?;
        self.operation
            .acknowledge(|checkpoint, receipt| publish(checkpoint, receipt, activation))?;
        installed_result
    }
}

#[cfg(test)]
#[path = "board-session-activation-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "board-session-activation-bench.rs"]
mod bench;
