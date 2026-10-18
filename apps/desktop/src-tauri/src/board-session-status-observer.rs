//! One semantic observer, independent of automatic capture policy. All notifications broadcast.
use crate::board_write_registry::{BoardWriteRegistry, session::status::Snapshot};
use std::{future::Future, sync::Arc};
use tokio::sync::Notify;

pub trait Backend: Send + Sync + 'static {
    fn snapshot(&self) -> impl Future<Output = Result<Snapshot, String>> + Send;
    /// None invalidates the last status if observation or event delivery fails.
    fn emit(&self, snapshot: Option<Snapshot>) -> Result<(), String>;
}

pub async fn run(
    backend: impl Backend,
    registry: Arc<BoardWriteRegistry>,
    changed: Arc<Notify>,
) -> Result<(), String> {
    let result = observe(&backend, &registry, &changed).await;
    if result.is_err() {
        registry.invalidate_session_status();
        // Delivery itself may be unavailable; never quietly retain a known stale "saved" result.
        let _ = backend.emit(None);
    }
    result
}

async fn observe(
    backend: &impl Backend,
    registry: &BoardWriteRegistry,
    changed: &Notify,
) -> Result<(), String> {
    let mut delivered = None;
    loop {
        let host_changed = changed.notified();
        let writes_changed = registry.changes().notified();
        tokio::pin!(host_changed, writes_changed);
        host_changed.as_mut().enable();
        writes_changed.as_mut().enable();
        let snapshot = backend.snapshot().await?;
        if delivered.as_ref() != Some(&snapshot.sequence) {
            let sequence = snapshot.sequence.clone();
            backend.emit(Some(snapshot))?;
            delivered = Some(sequence);
        }
        tokio::select! {
            () = &mut host_changed => {},
            () = &mut writes_changed => {},
        }
    }
}

#[cfg(test)]
#[path = "board-session-status-observer-tests.rs"]
mod tests;
