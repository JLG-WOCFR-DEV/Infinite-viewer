use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(feature = "e2e")]
use std::sync::atomic::{AtomicU64, Ordering};

use library_scanner::{RootWatcher, WatchLease, WatchRegistry, WatchSnapshot};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Mutex as AsyncMutex, Notify, OwnedMutexGuard, watch};
use uuid::Uuid;

use crate::library_commands::{SOURCE_SCAN_CANCELLED, rescan_watched_root};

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
    catalog_total: Option<usize>,
    removed_location_count: Option<usize>,
    error: Option<String>,
}

#[derive(Default)]
struct WatchDiagnostics {
    sources: HashMap<Uuid, LibraryWatchRescanPayload>,
    latest: Option<LibraryWatchRescanPayload>,
}

impl WatchDiagnostics {
    fn remove(&mut self, root: Uuid) {
        self.sources.remove(&root);
        if self
            .latest
            .as_ref()
            .is_some_and(|payload| payload.root_id == root.to_string())
        {
            self.latest.take();
        }
    }
}

#[derive(Default)]
pub struct LibraryWatchState {
    active: Mutex<WatchRegistry<WatchedRoot>>,
    last_rescan: Mutex<WatchDiagnostics>,
    scan_gate: Arc<AsyncMutex<()>>,
    starts: Arc<Mutex<WatchStarts>>,
}

#[derive(Clone)]
pub struct WatchTask {
    pub(crate) lease: WatchLease,
    stopped: Arc<Notify>,
}

impl WatchTask {
    fn stop(&self) {
        let _ = self.lease.stop();
        self.stopped.notify_waiters();
    }

    pub(crate) async fn cancelled(&self) {
        loop {
            let notified = self.stopped.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self.lease.is_active() {
                return;
            }
            notified.await;
        }
    }
}

struct WatchedRoot {
    _watcher: RootWatcher,
    path: PathBuf,
    task: WatchTask,
    #[cfg(feature = "e2e")]
    trigger: watch::Sender<Option<WatchSnapshot>>,
    #[cfg(feature = "e2e")]
    latest_revision: Arc<AtomicU64>,
}

impl Drop for WatchedRoot {
    fn drop(&mut self) {
        self.task.stop();
    }
}

type StartedWatch = (watch::Receiver<Option<WatchSnapshot>>, WatchTask);

#[derive(Default)]
struct WatchStarts {
    pending: HashMap<Uuid, WatchLease>,
    blocked: HashSet<Uuid>,
}

pub struct WatchStartRegistration {
    lease: WatchLease,
    starts: Arc<Mutex<WatchStarts>>,
}
impl Drop for WatchStartRegistration {
    fn drop(&mut self) {
        if let Ok(mut starts) = self.starts.lock() {
            starts.pending.remove(&self.lease.watch_id);
        }
    }
}

pub struct PreparedWatch {
    registration: WatchStartRegistration,
    path: PathBuf,
    native: Option<(WatchedRoot, watch::Receiver<Option<WatchSnapshot>>)>,
}
impl PreparedWatch {
    pub const fn root_id(&self) -> Uuid {
        self.registration.lease.root_id
    }
}

pub struct RetiredWatch {
    _retired: Option<WatchedRoot>,
}

pub struct WatchSourceRetirement {
    root_id: Uuid,
    starts: Arc<Mutex<WatchStarts>>,
    pub watch_stopped: bool,
    retired: Option<WatchedRoot>,
}
impl WatchSourceRetirement {
    pub const fn take_cleanup(&mut self) -> RetiredWatch {
        RetiredWatch {
            _retired: self.retired.take(),
        }
    }
}
impl Drop for WatchSourceRetirement {
    fn drop(&mut self) {
        if let Ok(mut starts) = self.starts.lock() {
            starts.blocked.remove(&self.root_id);
        }
    }
}

impl LibraryWatchState {
    pub(crate) fn shared_scan_gate(&self) -> Arc<AsyncMutex<()>> {
        Arc::clone(&self.scan_gate)
    }

    pub async fn acquire_scan_permit(&self) -> OwnedMutexGuard<()> {
        self.shared_scan_gate().lock_owned().await
    }

    pub fn reserve_start(&self, root_id: Uuid) -> Result<WatchStartRegistration, String> {
        let mut starts = self
            .starts
            .lock()
            .map_err(|_| "watch start lock is poisoned".to_owned())?;
        if starts.blocked.contains(&root_id) {
            return Err("sourceRemovalInProgress".to_owned());
        }
        if starts.pending.len() >= 48
            || starts
                .pending
                .values()
                .filter(|lease| lease.root_id == root_id)
                .count()
                >= 2
        {
            return Err("library watcher start queue is full".to_owned());
        }
        self.active
            .lock()
            .map_err(|_| "active library watcher lock is poisoned".to_owned())?
            .ensure_capacity(root_id)
            .map_err(str::to_owned)?;
        let lease = WatchLease::new(root_id, Uuid::new_v4());
        starts.pending.insert(lease.watch_id, lease.clone());
        drop(starts);
        Ok(WatchStartRegistration {
            lease,
            starts: Arc::clone(&self.starts),
        })
    }

    pub fn prepare_watch(&self, root_id: Uuid, path: &Path) -> Result<PreparedWatch, String> {
        self.prepare_reserved_watch(self.reserve_start(root_id)?, path)
    }

    pub fn prepare_reserved_watch(
        &self,
        registration: WatchStartRegistration,
        path: &Path,
    ) -> Result<PreparedWatch, String> {
        let root_id = registration.lease.root_id;
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        if !registration.lease.is_active() {
            return Err(SOURCE_SCAN_CANCELLED.to_owned());
        }
        let reuse = {
            let active = self
                .active
                .lock()
                .map_err(|_| "active library watcher lock is poisoned".to_owned())?;
            let reuse = active.get(&root_id).is_some_and(|watched| watched.path == path);
            drop(active);
            reuse
        };
        if reuse {
            return Ok(PreparedWatch {
                registration,
                path,
                native: None,
            });
        }
        let (sender, receiver) = watch::channel(None::<WatchSnapshot>);
        #[cfg(feature = "e2e")]
        let latest_revision = Arc::new(AtomicU64::new(0));
        #[cfg(feature = "e2e")]
        let callback_revision = Arc::clone(&latest_revision);
        #[cfg(feature = "e2e")]
        let callback_sender = sender.clone();
        #[cfg(not(feature = "e2e"))]
        let callback_sender = sender;
        let watcher = RootWatcher::start(
            &path,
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
        let task = WatchTask {
            lease: WatchLease::new(root_id, watcher.watch_id()),
            stopped: Arc::new(Notify::new()),
        };
        Ok(PreparedWatch {
            registration,
            path: path.clone(),
            native: Some((
                WatchedRoot {
                    _watcher: watcher,
                    path,
                    task,
                    #[cfg(feature = "e2e")]
                    trigger: sender,
                    #[cfg(feature = "e2e")]
                    latest_revision,
                },
                receiver,
            )),
        })
    }

    fn install_prepared(
        &self,
        prepared: &mut PreparedWatch,
    ) -> Result<(Option<StartedWatch>, RetiredWatch), String> {
        let mut active = self
            .active
            .lock()
            .map_err(|_| "active library watcher lock is poisoned".to_owned())?;
        if !prepared.registration.lease.is_active() {
            return Err(SOURCE_SCAN_CANCELLED.to_owned());
        }
        let root = prepared.registration.lease.root_id;
        if active
            .get(&root)
            .is_some_and(|watched| watched.path == prepared.path)
        {
            drop(active);
            return Ok((None, RetiredWatch { _retired: None }));
        }
        active.ensure_capacity(root).map_err(str::to_owned)?;
        let mut diagnostic = self
            .last_rescan
            .lock()
            .map_err(|_| "watcher diagnostic lock is poisoned".to_owned())?;
        let (watched, receiver) = prepared
            .native
            .take()
            .ok_or_else(|| "prepared watch no longer owns its source".to_owned())?;
        let task = watched.task.clone();
        let previous = active.insert(root, watched).map_err(str::to_owned)?;
        if let Some(old) = previous.as_ref() {
            old.task.stop();
        }
        diagnostic.remove(root);
        drop(diagnostic);
        drop(active);
        Ok((Some((receiver, task)), RetiredWatch { _retired: previous }))
    }

    pub fn commit_watch(&self, app: AppHandle, prepared: &mut PreparedWatch) -> Result<RetiredWatch, String> {
        let (started, retired) = self.install_prepared(prepared)?;
        if let Some((receiver, task)) = started {
            let path = prepared.path.clone();
            let _task = tauri::async_runtime::spawn(async move {
                run_rescan_loop(app, path, receiver, task).await;
            });
        }
        Ok(retired)
    }

    #[cfg(test)]
    fn start_watch(&self, root_id: Uuid, path: &Path) -> Result<Option<StartedWatch>, String> {
        let mut prepared = self.prepare_watch(root_id, path)?;
        let (started, retired) = self.install_prepared(&mut prepared)?;
        drop(retired);
        Ok(started)
    }

    pub fn retire_source(&self, root_id: Uuid) -> Result<WatchSourceRetirement, String> {
        {
            let mut starts = self
                .starts
                .lock()
                .map_err(|_| "watch start lock is poisoned".to_owned())?;
            if !starts.blocked.insert(root_id) {
                return Err("sourceRemovalInProgress".to_owned());
            }
            for lease in starts.pending.values().filter(|lease| lease.root_id == root_id) {
                let _ = lease.stop();
            }
        }
        let mut retirement = WatchSourceRetirement {
            root_id,
            starts: Arc::clone(&self.starts),
            watch_stopped: false,
            retired: None,
        };
        let mut active = self
            .active
            .lock()
            .map_err(|_| "active library watcher lock is poisoned".to_owned())?;
        retirement.retired = active.remove(&root_id);
        retirement.watch_stopped = retirement.retired.is_some();
        if let Some(watched) = retirement.retired.as_ref() {
            watched.task.stop();
        }
        self.last_rescan
            .lock()
            .map_err(|_| "watcher diagnostic lock is poisoned".to_owned())?
            .remove(root_id);
        drop(active);
        Ok(retirement)
    }

    /// Stops only this source. Pending receivers and already registered rescans become stale.
    #[cfg(any(test, feature = "e2e"))]
    pub fn stop_root(&self, root_id: Uuid) -> Result<bool, String> {
        let retirement = self.retire_source(root_id)?;
        Ok(retirement.watch_stopped)
    }

    pub(crate) fn publish<T>(
        &self,
        task: &WatchTask,
        operation: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let active = self
            .active
            .lock()
            .map_err(|_| "active library watcher lock is poisoned".to_owned())?;
        if !task.lease.is_active()
            || active
                .get(&task.lease.root_id)
                .is_none_or(|watched| watched.task.lease.watch_id != task.lease.watch_id)
        {
            return Err(SOURCE_SCAN_CANCELLED.to_owned());
        }
        let result = operation();
        drop(active);
        result
    }

    #[cfg(test)]
    fn stop_all_for_benchmark(&self) -> Result<(), String> {
        let roots = {
            let active = self.active.lock().map_err(|_| "watch lock poisoned".to_owned())?;
            let roots = active.keys().copied().collect::<Vec<_>>();
            drop(active);
            roots
        };
        for root in roots {
            self.stop_root(root)?;
        }
        Ok(())
    }

    #[cfg(feature = "e2e")]
    pub fn e2e_watched_sources(&self) -> Result<Vec<(Uuid, Uuid)>, String> {
        let active = self.active.lock().map_err(|_| "watch lock poisoned".to_owned())?;
        let mut roots = active
            .iter()
            .map(|(root, watched)| (*root, watched.task.lease.watch_id))
            .collect::<Vec<_>>();
        drop(active);
        roots.sort_unstable();
        Ok(roots)
    }

    #[cfg(feature = "e2e")]
    pub fn e2e_inject_overflow(&self, root_id: Uuid) -> Result<(), String> {
        let (watch_id, trigger, latest_revision) = {
            let active = self
                .active
                .lock()
                .map_err(|_| "active library watcher lock is poisoned".to_owned())?;
            let watched = active
                .get(&root_id)
                .ok_or_else(|| "requested source is not watched".to_owned())?;
            let values = (
                watched.task.lease.watch_id,
                watched.trigger.clone(),
                Arc::clone(&watched.latest_revision),
            );
            drop(active);
            values
        };
        let revision = latest_revision.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        if trigger.receiver_count() == 0 {
            return Err("library watcher rescan coordinator is unavailable".to_owned());
        }
        let _ = trigger.send_replace(Some(WatchSnapshot {
            root_id,
            watch_id,
            revision,
            relative_path_keys: Vec::new(),
            rescan_required: true,
        }));
        Ok(())
    }

    #[cfg(feature = "e2e")]
    pub fn e2e_last_rescan_for_source(
        &self,
        root_id: Uuid,
    ) -> Result<Option<LibraryWatchRescanPayload>, String> {
        self.last_rescan
            .lock()
            .map(|payloads| payloads.sources.get(&root_id).cloned())
            .map_err(|_| "watcher diagnostic lock is poisoned".to_owned())
    }

    #[cfg(feature = "e2e")]
    pub fn e2e_last_rescan(&self) -> Result<Option<LibraryWatchRescanPayload>, String> {
        self.last_rescan
            .lock()
            .map(|diagnostic| diagnostic.latest.clone())
            .map_err(|_| "watcher diagnostic lock is poisoned".to_owned())
    }
}

async fn next_admitted_snapshot(
    admission: &Arc<crate::native_admission::NativeAdmission>,
    receiver: &mut watch::Receiver<Option<WatchSnapshot>>,
    task: &WatchTask,
) -> Option<(crate::native_admission::Activity, WatchSnapshot)> {
    loop {
        tokio::select! {
            biased;
            () = task.cancelled() => return None,
            changed = receiver.changed() => if changed.is_err() { return None; },
        }
        let activity = tokio::select! {
            biased;
            () = task.cancelled() => return None,
            activity = admission.wait_activity() => match activity {
                Ok(activity) => activity,
                Err(_) => return None,
            },
        };
        let Some(snapshot) = receiver.borrow_and_update().clone() else {
            continue;
        };
        if snapshot.root_id != task.lease.root_id || snapshot.watch_id != task.lease.watch_id {
            continue;
        }
        return Some((activity, snapshot));
    }
}

async fn run_rescan_loop(
    app: AppHandle,
    path: PathBuf,
    mut receiver: watch::Receiver<Option<WatchSnapshot>>,
    task: WatchTask,
) {
    let admission = crate::native_work::admission(&app);
    while let Some((activity, snapshot)) = next_admitted_snapshot(&admission, &mut receiver, &task).await {
        let (app, path, task) = (app.clone(), path.clone(), task.clone());
        let _ = activity
            .run(async move {
                let outcome = rescan_watched_root(app.clone(), snapshot.root_id, path, &task).await;
                let (discovered_count, catalog_total, removed_location_count, error) = match outcome {
                    Ok((result, catalog_total)) => (
                        Some(result.discovered_count),
                        Some(catalog_total),
                        Some(result.removed_location_count),
                        None,
                    ),
                    Err(error) if error == SOURCE_SCAN_CANCELLED => return Ok(()),
                    Err(error) => (None, None, None, Some(error)),
                };
                let payload = LibraryWatchRescanPayload {
                    root_id: snapshot.root_id.to_string(),
                    watch_id: snapshot.watch_id.to_string(),
                    snapshot_revision: snapshot.revision,
                    changed_path_count: snapshot.relative_path_keys.len(),
                    overflow_rescan: snapshot.rescan_required,
                    discovered_count,
                    catalog_total,
                    removed_location_count,
                    error,
                };
                let state = app.state::<LibraryWatchState>();
                state.publish(&task, || {
                    let mut diagnostic = state
                        .last_rescan
                        .lock()
                        .map_err(|_| "watcher diagnostic lock is poisoned".to_owned())?;
                    diagnostic.sources.insert(snapshot.root_id, payload.clone());
                    diagnostic.latest = Some(payload.clone());
                    drop(diagnostic);
                    app.emit(LIBRARY_WATCH_RESCANNED_EVENT, payload)
                        .map_err(|error| error.to_string())
                })
            })
            .await;
    }
}

#[cfg(test)]
#[path = "library_watcher/bench.rs"]
mod bench;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancelled_shutdown_resumes_the_latest_coalesced_watch_snapshot()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::future::Future as _;
        let admission = Arc::new(crate::native_admission::NativeAdmission::default());
        let departure = admission.depart()?;
        let task = WatchTask {
            lease: WatchLease::new(Uuid::new_v4(), Uuid::new_v4()),
            stopped: Arc::new(Notify::new()),
        };
        let snapshot = |revision| WatchSnapshot {
            root_id: task.lease.root_id,
            watch_id: task.lease.watch_id,
            revision,
            relative_path_keys: Vec::new(),
            rescan_required: true,
        };
        let (sender, mut receiver) = watch::channel(None);
        sender.send_replace(Some(snapshot(1)));
        let work = {
            let mut next = std::pin::pin!(next_admitted_snapshot(&admission, &mut receiver, &task));
            assert!(
                std::future::poll_fn(|cx| std::task::Poll::Ready(next.as_mut().poll(cx).is_pending())).await
            );
            // The waiting watcher owns no activity and therefore cannot hold shutdown open.
            drop(departure.drain(Duration::from_secs(1)).await?);
            sender.send_replace(Some(snapshot(2)));
            sender.send_replace(Some(snapshot(3)));
            drop(departure);
            next.await.ok_or("watcher unexpectedly stopped")?
        };
        assert_eq!(work.1.revision, 3);
        assert!(!receiver.has_changed()?);
        let closing = admission.depart()?;
        assert!(closing.drain(Duration::ZERO).await.is_err());
        drop(work);
        drop(closing.drain(Duration::from_secs(1)).await?);
        Ok(())
    }

    #[tokio::test]
    async fn retired_watcher_stops_while_application_admission_is_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::future::Future as _;
        let admission = Arc::new(crate::native_admission::NativeAdmission::default());
        let closing = admission.depart()?;
        let task = WatchTask {
            lease: WatchLease::new(Uuid::new_v4(), Uuid::new_v4()),
            stopped: Arc::new(Notify::new()),
        };
        let (sender, mut receiver) = watch::channel(None);
        sender.send_replace(Some(WatchSnapshot {
            root_id: task.lease.root_id,
            watch_id: task.lease.watch_id,
            revision: 1,
            relative_path_keys: Vec::new(),
            rescan_required: true,
        }));
        let mut next = std::pin::pin!(next_admitted_snapshot(&admission, &mut receiver, &task));
        assert!(std::future::poll_fn(|cx| std::task::Poll::Ready(next.as_mut().poll(cx).is_pending())).await);
        task.stop();
        assert!(next.await.is_none());
        drop(closing.drain(Duration::from_secs(1)).await?);
        Ok(())
    }

    #[test]
    fn retired_prepared_and_unprepared_starts_stay_stale_after_the_removal_guard_ends()
    -> Result<(), Box<dyn std::error::Error>> {
        let folders = tempfile::tempdir()?;
        let first_path = folders.path().join("first");
        let second_path = folders.path().join("second");
        std::fs::create_dir(&first_path)?;
        std::fs::create_dir(&second_path)?;
        let state = LibraryWatchState::default();
        let first_root = Uuid::new_v4();
        let second_root = Uuid::new_v4();
        let mut first = state.prepare_watch(first_root, &first_path)?;
        let unprepared = state.reserve_start(first_root)?;
        let mut other = state.prepare_watch(second_root, &second_path)?;
        let retirement = state.retire_source(first_root)?;
        assert!(!retirement.watch_stopped);
        assert!(state.reserve_start(first_root).is_err());
        drop(retirement);
        assert!(
            state
                .install_prepared(&mut first)
                .is_err_and(|error| error == SOURCE_SCAN_CANCELLED)
        );
        assert!(
            state
                .prepare_reserved_watch(unprepared, &first_path)
                .is_err_and(|error| error == SOURCE_SCAN_CANCELLED)
        );
        let (started, retired) = state.install_prepared(&mut other)?;
        assert!(started.is_some());
        drop((started, retired, first, other));
        assert!(state.start_watch(first_root, &first_path)?.is_some());
        state.stop_all_for_benchmark()?;
        Ok(())
    }

    #[test]
    #[allow(
        clippy::panic,
        reason = "The caught panic intentionally poisons the fixture mutex to test cleanup"
    )]
    fn a_failed_retirement_releases_the_start_block() -> Result<(), String> {
        let state = LibraryWatchState::default();
        let root = Uuid::new_v4();
        let _ = std::panic::catch_unwind(|| -> Result<(), String> {
            let _guard = state
                .active
                .lock()
                .map_err(|_| "fixture already poisoned".to_owned())?;
            panic!("poison active watch registry");
        });
        assert!(state.retire_source(root).is_err());
        assert!(
            !state
                .starts
                .lock()
                .map_err(|_| "start lock poisoned".to_owned())?
                .blocked
                .contains(&root)
        );
        Ok(())
    }

    #[tokio::test]
    async fn scan_gate_serializes_manual_and_watcher_work() -> Result<(), String> {
        let state = Arc::new(LibraryWatchState::default());
        let first = state.acquire_scan_permit().await;
        let waiting_state = Arc::clone(&state);
        let mut waiting = Box::pin(async move { waiting_state.acquire_scan_permit().await });
        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut waiting)
                .await
                .is_err()
        );
        drop(first);
        let second = tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .map_err(|_| "scan gate waiter did not resume".to_owned())?;
        drop(second);
        Ok(())
    }

    #[tokio::test]
    async fn two_native_watches_remain_independent_and_stale_results_are_rejected()
    -> Result<(), Box<dyn std::error::Error>> {
        let folders = tempfile::tempdir()?;
        let first_path = folders.path().join("first");
        let second_path = folders.path().join("second");
        std::fs::create_dir(&first_path)?;
        std::fs::create_dir(&second_path)?;
        let state = LibraryWatchState::default();
        let first_root = Uuid::new_v4();
        let second_root = Uuid::new_v4();
        let (first_receiver, first) = state
            .start_watch(first_root, &first_path)?
            .ok_or("first watch absent")?;
        let (_second_receiver, second) = state
            .start_watch(second_root, &second_path)?
            .ok_or("second watch absent")?;
        assert!(state.start_watch(first_root, &first_path)?.is_none());
        assert!(state.stop_root(first_root)?);
        assert!(
            state
                .publish(&first, || Err::<(), _>("stale closure must not run".to_owned()))
                .is_err_and(|error| error == SOURCE_SCAN_CANCELLED)
        );
        assert!(state.publish(&second, || Ok(())).is_ok());
        tokio::time::timeout(Duration::from_millis(100), first.cancelled()).await?;
        drop(first_receiver);
        let (_replacement_receiver, replacement) = state
            .start_watch(first_root, &first_path)?
            .ok_or("replacement absent")?;
        assert_ne!(first.lease.watch_id, replacement.lease.watch_id);
        assert!(state.publish(&first, || Ok(())).is_err());
        assert!(state.publish(&replacement, || Ok(())).is_ok());
        state.stop_all_for_benchmark()?;
        Ok(())
    }
}
