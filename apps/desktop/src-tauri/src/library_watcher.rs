use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use library_scanner::{RootWatcher, WatchSnapshot};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::watch;
use uuid::Uuid;

use crate::library_commands::rescan_watched_root;

const WATCH_EVENT_CAPACITY: usize = 4_096;
const WATCH_DEBOUNCE: Duration = Duration::from_millis(250);
pub const LIBRARY_WATCH_RESCANNED_EVENT: &str = "library://watch-rescanned";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryWatchRescanPayload {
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
}

struct WatchedRoot {
    _watcher: RootWatcher,
}

impl LibraryWatchState {
    pub fn watch_root(&self, app: AppHandle, root_id: Uuid, path: &Path) -> Result<(), String> {
        let (sender, receiver) = watch::channel(None::<WatchSnapshot>);
        let task_app = app;
        let task_path = path.to_path_buf();
        let _task = tauri::async_runtime::spawn(async move {
            run_rescan_loop(task_app, task_path, receiver).await;
        });
        let watcher = RootWatcher::start(
            path,
            root_id,
            WATCH_EVENT_CAPACITY,
            WATCH_DEBOUNCE,
            move |snapshot| {
                let _ = sender.send_replace(Some(snapshot));
            },
        )
        .map_err(|error| error.to_string())?;
        let previous = self
            .active
            .lock()
            .map_err(|_| "active library watcher lock is poisoned".to_owned())?
            .replace(WatchedRoot { _watcher: watcher });
        drop(previous);
        Ok(())
    }
}

async fn run_rescan_loop(
    app: AppHandle,
    path: PathBuf,
    mut receiver: watch::Receiver<Option<WatchSnapshot>>,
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
        let _ = app.emit(
            LIBRARY_WATCH_RESCANNED_EVENT,
            LibraryWatchRescanPayload {
                root_id: snapshot.root_id.to_string(),
                watch_id: snapshot.watch_id.to_string(),
                snapshot_revision: snapshot.revision,
                changed_path_count: snapshot.relative_path_keys.len(),
                overflow_rescan: snapshot.rescan_required,
                discovered_count,
                removed_location_count,
                error,
            },
        );
    }
}
