//! Accepted commands retain their immutable envelope and activity while a View checkpoint owns
//! the session slot. Waiting is not execution and must not manufacture an uncertain outcome.
use super::{BoardWriteGuard, BoardWriteRegistry, BoardWriteRequest, Prepared, WriteFailure, WriteOrigin};
use crate::native_admission::WritePermit;
use std::{future::Future, sync::Arc, time::Duration};

const WAIT_LIMIT: Duration = Duration::from_secs(5);

impl BoardWriteRegistry {
    pub fn queue(
        self: &Arc<Self>,
        request: BoardWriteRequest,
        origin: WriteOrigin,
        prior_uncertain: bool,
    ) -> Result<QueuedWrite, WriteFailure> {
        let activity = self.admission.activity().map_err(|_| WriteFailure::Pending)?;
        self.queue_with_permit(request, origin, prior_uncertain, WritePermit::Activity(activity))
    }

    pub fn queue_with_permit(
        self: &Arc<Self>,
        request: BoardWriteRequest,
        origin: WriteOrigin,
        prior_uncertain: bool,
        permit: WritePermit,
    ) -> Result<QueuedWrite, WriteFailure> {
        if !permit.belongs_to(&self.admission) || matches!(origin, WriteOrigin::Camera { .. }) {
            return Err(WriteFailure::Unavailable);
        }
        let prepared = Prepared::new(request, origin).map_err(|error| {
            // Invalid input cannot disprove an earlier commit whose reply was lost.
            if prior_uncertain && matches!(error, WriteFailure::Rejected(_)) {
                WriteFailure::Unconfirmed
            } else {
                error
            }
        })?;
        let mut state = self.state.lock().map_err(|_| WriteFailure::Unavailable)?;
        // Document checkpoints may advance R, so they retain their foreground exclusion.
        // Camera's legacy writer also advances R and must never queue behind a View capture.
        if state.session.as_ref().is_some_and(|slot| !slot.waitable()) {
            return Err(WriteFailure::Pending);
        }
        let entry = prepared.retain(&mut state.boards, prior_uncertain)?;
        let queued = QueuedWrite {
            registry: Arc::clone(self),
            permit: Some(permit),
            request: Arc::clone(&entry.request),
        };
        drop(state);
        Ok(queued)
    }
}

/// The producer owns this guard before its first await. Dropping the IPC join handle does not
/// cancel the producer. An admission timeout retains the envelope without claiming it ran.
pub struct QueuedWrite {
    registry: Arc<BoardWriteRegistry>,
    permit: Option<WritePermit>,
    request: Arc<BoardWriteRequest>,
}

impl QueuedWrite {
    pub fn spawn<T, F>(
        self,
        work: impl FnOnce(Result<BoardWriteGuard, WriteFailure>) -> F + Send + 'static,
    ) -> tokio::task::JoinHandle<T>
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        tokio::spawn(async move { work(self.wait(WAIT_LIMIT).await).await })
    }

    async fn wait(mut self, limit: Duration) -> Result<BoardWriteGuard, WriteFailure> {
        let registry = Arc::clone(&self.registry);
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            // Enable before observing the slot: publication between observation and await must
            // not lose its wakeup. No registry or host lock crosses this await.
            let notified = registry.session_changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let blocked_by = {
                let state = registry.state.lock().map_err(|_| WriteFailure::Unavailable)?;
                if let Some(slot) = &state.session {
                    if !slot.running() {
                        return Err(WriteFailure::CheckpointBlocked(slot.id()));
                    }
                    slot.id()
                } else {
                    let entry = state
                        .boards
                        .get(&self.request.board_id)
                        .ok_or(WriteFailure::Unavailable)?;
                    // Transfer the permit and disarm the queued guard under the metadata lock.
                    // Entry.running stays true: there is never a gap for a second producer.
                    let guard = BoardWriteGuard {
                        _permit: self.permit.take().ok_or(WriteFailure::Unavailable)?,
                        registry: Arc::clone(&registry),
                        request: Arc::clone(&entry.request),
                        uncertain: entry.uncertain,
                        receipt: entry.receipt,
                        finished: false,
                    };
                    drop(state);
                    return Ok(guard);
                }
            };
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return Err(WriteFailure::CheckpointBlocked(blocked_by));
            }
        }
    }
}

impl Drop for QueuedWrite {
    fn drop(&mut self) {
        if self.permit.is_some()
            && let Ok(mut state) = self.registry.state.lock()
            && let Some(entry) = state.boards.get_mut(&self.request.board_id)
            && entry.request.operation_id == self.request.operation_id
        {
            entry.running = false;
            // Preserve prior uncertainty. This producer has not entered execution yet.
        }
    }
}

#[cfg(test)]
impl QueuedWrite {
    pub(super) async fn wait_for_test(self, limit: Duration) -> Result<BoardWriteGuard, WriteFailure> {
        self.wait(limit).await
    }
}
