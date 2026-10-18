//! Recover the current installation without inventing a new activation. Prepare every fallible
//! input before engagement; once installed, even a definite first rejection retains the owner.
use super::{
    Draft, Guard,
    action::{Confirmation, Failure},
    outcome::Phase,
};
use crate::native_admission::Departure;
use catalog_store::{CatalogStore, ViewerSessionCheckpoint, ViewerSessionReceipt};

pub struct Reservation {
    pub(super) inner: super::reservation::Reservation,
}

pub struct Prepared {
    operation: Option<Guard>,
}

pub struct Installed {
    operation: Guard,
}

impl Reservation {
    pub fn prepare(self, draft: Draft) -> Result<Prepared, Failure> {
        self.inner
            .bind(draft)
            .map(|operation| Prepared {
                operation: Some(operation),
            })
            .map_err(Into::into)
    }
}

impl Prepared {
    pub fn install<T>(
        mut self,
        departure: &Departure,
        install: impl FnOnce() -> T,
    ) -> Result<(Installed, T), Failure> {
        // The successful current check engages the obligation, before the first host mutation.
        departure.current().map_err(|_| Failure::Stale)?;
        let operation = self.operation.take().ok_or(Failure::Unavailable)?;
        let value = install();
        Ok((Installed { operation }, value))
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if let Some(mut operation) = self.operation.take() {
            // No store access can have happened through this capability.
            let _ = operation.remove(Phase::Abandoned, None);
        }
    }
}

impl Installed {
    pub fn finish(
        mut self,
        store: &mut CatalogStore,
        publish: impl FnOnce(
            &ViewerSessionCheckpoint,
            ViewerSessionReceipt,
            crate::board_session_tracking::CaptureStamp,
        ) -> Result<(), String>,
    ) -> Result<Confirmation, Failure> {
        let confirmation = self.operation.action_capture()?;
        let stamp = self.operation.capture_stamp().ok_or(Failure::Unavailable)?;
        self.operation.apply(store)?;
        self.operation
            .acknowledge(|checkpoint, receipt| publish(checkpoint, receipt, stamp))
            .map_err(|_| Failure::Unconfirmed)?;
        Ok(confirmation)
    }
}

#[cfg(test)]
#[path = "board-session-recovery-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "board-session-recovery-bench.rs"]
mod bench;
