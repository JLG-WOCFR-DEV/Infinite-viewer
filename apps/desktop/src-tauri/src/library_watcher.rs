use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(feature = "e2e")]
use std::sync::atomic::{AtomicU64, Ordering};

use library_scanner::{RootWatcher, WatchSnapshot};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, watch};
use uuid::Uuid;

use crate::library_commands::rescan_watched_root;

const WATCH_EVENT_CAPACITY: usize = 4_096;
const WATCH_DEBOUNCE: Duration = Duration::from_millis(250);
pub const LIBRARY_WATCH_RESCANNED_EVENT: &str = "library://watch-rescanned";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryWatchRescanPayload {
    root_id: String,
    watch_id: String,
    snapshot_revision: u64,
    changed_path_count: usize,
    overflow_rescan: bool,
    discovered_count: Option<usize>,
    removed_location_count: Option<usize>,
    error: Option<String>,
}

#[derive(Default)]
pub struct LibraryWatchState {
    active: Mutex<Option<WatchedRoot>>,
    last_rescan: Arc<Mutex<Option<LibraryWatchRescanPayload>>>,
    scan_gate: Arc<AsyncMutex<()>>,
}

struct WatchedRoot {
    _watcher: RootWatcher,
    #[cfg(feature = "e2e")]
    watch_id: Uuid,
    #[cfg(feature = "e2e")]
    root_id: Uuid,
    #[cfg(feature = "e2e")]
    trigger: watch::Sender<Option<WatchSnapshot>>,
    #[cfg(feature = "e2e")]
    latest_revision: Arc<AtomicU64>,
}

impl LibraryWatchState {
    pub async fn acquire_scan_permit(&self) -> OwnedMutexGuard<()> {
        Arc::clone(&self.scan_gate).lock_owned().await
    }

    pub fn watch_root(&self, app: AppHandle, root_id: Uuid, path: &Path) -> Result<(), String> {
        self.last_rescan
            .lock()
            .map_err(|_| "library watcher diagnostic lock is poisoned".to_owned())?
            .take();
        let (sender, receiver) = watch::channel(None::<WatchSnapshot>);
        #[cfg(feature = "e2e")]
        let latest_revision = Arc::new(AtomicU64::new(0));
        #[cfg(feature = "e2e")]
        let callback_revision = Arc::clone(&latest_revision);
        let task_app = app;
        let task_path = path.to_path_buf();
        let task_last_rescan = Arc::clone(&self.last_rescan);
        let _task = tauri::async_runtime::spawn(async move {
            run_rescan_loop(task_app, task_path, receiver, task_last_rescan).await;
        });
        #[cfg(feature = "e2e")]
        let callback_sender = sender.clone();
        #[cfg(not(feature = "e2e"))]
        let callback_sender = sender;
        let watcher = RootWatcher::start(
            path,
            root_id,
            WATCH_EVENT_CAPACITY,
            WATCH_DEBOUNCE,
            move |snapshot| {
                #[cfg(feature = "e2e")]
                callback_revision.fetch_max(snapshot.revision, Ordering::AcqRel);
                let _ = callback_sender.send_replace(Some(snapshot));
            },
        )
        .map_err(|error| error.to_string())?;
        #[cfg(feature = "e2e")]
        let watch_id = watcher.watch_id();
        let previous = self
            .active
            .lock()
            .map_err(|_| "active library watcher lock is poisoned".to_owned())?
            .replace(WatchedRoot {
                _watcher: watcher,
                #[cfg(feature = "e2e")]
                watch_id,
                #[cfg(feature = "e2e")]
                root_id,
                #[cfg(feature = "e2e")]
                trigger: sender,
                #[cfg(feature = "e2e")]
                latest_revision,
            });
        drop(previous);
        Ok(())
    }

    #[cfg(feature = "e2e")]
    pub fn e2e_inject_overflow(&self, root_id: Uuid) -> Result<(), String> {
        let (watch_id, trigger, latest_revision) = {
            let active = self
                .active
                .lock()
                .map_err(|_| "active library watcher lock is poisoned".to_owned())?;
            let watched = active
                .as_ref()
                .filter(|watched| watched.root_id == root_id)
                .ok_or_else(|| "requested root is not the active library watcher".to_owned())?;
            let values = (
                watched.watch_id,
                watched.trigger.clone(),
                Arc::clone(&watched.latest_revision),
            );
            drop(active);
            values
        };
        let revision = latest_revision.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let snapshot = WatchSnapshot {
            root_id,
            watch_id,
            revision,
            relative_path_keys: Vec::new(),
            rescan_required: true,
        };
        if trigger.receiver_count() == 0 {
            return Err("library watcher rescan coordinator is unavailable".to_owned());
        }
        let _ = trigger.send_replace(Some(snapshot));
        Ok(())
    }

    #[cfg(feature = "e2e")]
    pub fn e2e_last_rescan(&self) -> Result<Option<LibraryWatchRescanPayload>, String> {
        self.last_rescan
            .lock()
            .map(|payload| payload.clone())
            .map_err(|_| "library watcher diagnostic lock is poisoned".to_owned())
    }
}

async fn run_rescan_loop(
    app: AppHandle,
    path: PathBuf,
    mut receiver: watch::Receiver<Option<WatchSnapshot>>,
    last_rescan: Arc<Mutex<Option<LibraryWatchRescanPayload>>>,
) {
    while receiver.changed().await.is_ok() {
        let snapshot = receiver.borrow_and_update().clone();
        let Some(snapshot) = snapshot else {
            continue;
        };
        let outcome = rescan_watched_root(app.clone(), snapshot.root_id, path.clone()).await;
        let (discovered_count, removed_location_count, error) = match outcome {
            Ok(result) => (
                Some(result.discovered_count),
                Some(result.removed_location_count),
                None,
            ),
            Err(error) => (None, None, Some(error)),
        };
        let payload = LibraryWatchRescanPayload {
            root_id: snapshot.root_id.to_string(),
            watch_id: snapshot.watch_id.to_string(),
            snapshot_revision: snapshot.revision,
            changed_path_count: snapshot.relative_path_keys.len(),
            overflow_rescan: snapshot.rescan_required,
            discovered_count,
            removed_location_count,
            error,
        };
        if let Ok(mut diagnostic) = last_rescan.lock() {
            diagnostic.replace(payload.clone());
        }
        let _ = app.emit(LIBRARY_WATCH_RESCANNED_EVENT, payload);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::LibraryWatchState;

    #[tokio::test]
    async fn scan_gate_serializes_manual_and_watcher_work() -> Result<(), String> {
        let state = Arc::new(LibraryWatchState::default());
        let first = state.acquire_scan_permit().await;
        let waiting_state = Arc::clone(&state);
        let mut waiting = Box::pin(async move { waiting_state.acquire_scan_permit().await });

        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut waiting)
                .await
                .is_err(),
            "a watcher rescan must not overlap a manual scan"
        );

        drop(first);
        let second = tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .map_err(|_| "scan gate waiter did not resume after release".to_owned())?;
        drop(second);
        Ok(())
    }
}
