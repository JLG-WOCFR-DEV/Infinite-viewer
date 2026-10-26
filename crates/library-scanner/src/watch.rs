use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel},
};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use atlas_native_path_key::NativePathKey;
use notify::event::{CreateKind, EventKind, ModifyKind, RemoveKind};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher, recommended_watcher};
use thiserror::Error;
use uuid::Uuid;

use crate::{has_supported_extension, is_hidden_relative_path};

/// The filesystem object class reported by a platform watcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchEventKind {
    File,
    Directory,
    Unknown,
}

/// Result of recording one filesystem notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchRecordOutcome {
    Queued,
    Coalesced,
    Ignored,
    RescanRequired,
}

/// A deterministic, root-owned batch of watcher changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchSnapshot {
    pub root_id: Uuid,
    pub watch_id: Uuid,
    pub revision: u64,
    pub relative_path_keys: Vec<NativePathKey>,
    pub rescan_required: bool,
}

#[derive(Debug, Error)]
pub enum WatchStartError {
    #[error("watch root could not be resolved: {0}")]
    Root(std::io::Error),
    #[error("watch coalescer worker could not start: {0}")]
    Worker(std::io::Error),
    #[error("filesystem watcher could not start: {0}")]
    Backend(#[from] notify::Error),
}

/// Coalesces watcher notifications without consulting filesystem metadata.
///
/// Platform backends must pass paths relative to the root bound to this instance. Absolute paths,
/// traversal, hidden paths and unsupported file extensions are rejected before any `stat`-like
/// operation can occur. Once the bounded file queue overflows, individual changes are discarded
/// and the next snapshot requests one authoritative rescan.
#[derive(Debug)]
pub struct RootWatchCoalescer {
    root_id: Uuid,
    watch_id: Uuid,
    capacity: usize,
    revision: u64,
    pending: BTreeMap<PathBuf, NativePathKey>,
    rescan_required: bool,
}

impl RootWatchCoalescer {
    #[must_use]
    pub fn new(root_id: Uuid, watch_id: Uuid, capacity: usize) -> Self {
        Self {
            root_id,
            watch_id,
            capacity: capacity.max(1),
            revision: 0,
            pending: BTreeMap::new(),
            rescan_required: false,
        }
    }

    /// Records a path already scoped by the platform backend to this watcher's root.
    #[must_use]
    pub fn record_path(&mut self, relative_path: &Path, kind: WatchEventKind) -> WatchRecordOutcome {
        let Ok(path_key) = NativePathKey::from_relative_path(relative_path) else {
            return WatchRecordOutcome::Ignored;
        };
        if is_hidden_relative_path(relative_path) {
            return WatchRecordOutcome::Ignored;
        }
        if self.rescan_required {
            return WatchRecordOutcome::RescanRequired;
        }
        if kind != WatchEventKind::File {
            return self.require_rescan();
        }
        if !has_supported_extension(relative_path) {
            return WatchRecordOutcome::Ignored;
        }
        if self.pending.contains_key(relative_path) {
            return WatchRecordOutcome::Coalesced;
        }
        if self.pending.len() >= self.capacity {
            return self.require_rescan();
        }
        self.pending.insert(relative_path.to_path_buf(), path_key);
        WatchRecordOutcome::Queued
    }

    /// Converts a platform queue overflow into one authoritative rescan request.
    #[must_use]
    pub fn record_overflow(&mut self) -> WatchRecordOutcome {
        self.require_rescan()
    }

    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    #[must_use]
    pub const fn rescan_required(&self) -> bool {
        self.rescan_required
    }

    /// Drains one stable snapshot. An empty coalescer produces no new revision.
    pub fn drain(&mut self) -> Option<WatchSnapshot> {
        if self.pending.is_empty() && !self.rescan_required {
            return None;
        }
        self.revision = self.revision.saturating_add(1);
        let snapshot = WatchSnapshot {
            root_id: self.root_id,
            watch_id: self.watch_id,
            revision: self.revision,
            relative_path_keys: std::mem::take(&mut self.pending).into_values().collect(),
            rescan_required: self.rescan_required,
        };
        self.rescan_required = false;
        Some(snapshot)
    }

    fn require_rescan(&mut self) -> WatchRecordOutcome {
        self.pending.clear();
        self.rescan_required = true;
        WatchRecordOutcome::RescanRequired
    }
}

/// Owns one recursive operating-system watcher and emits debounced, bounded snapshots.
pub struct RootWatcher {
    root: PathBuf,
    watch_id: Uuid,
    backend: Option<RecommendedWatcher>,
    worker: Option<JoinHandle<()>>,
}

impl RootWatcher {
    /// Starts the recommended native backend for one canonical library root.
    ///
    /// # Errors
    ///
    /// Returns an error when the root cannot be canonicalized, the worker cannot be spawned, or
    /// the operating-system watcher cannot subscribe recursively.
    pub fn start(
        root: &Path,
        root_id: Uuid,
        event_capacity: usize,
        debounce: Duration,
        on_snapshot: impl Fn(WatchSnapshot) + Send + 'static,
    ) -> Result<Self, WatchStartError> {
        let root = root.canonicalize().map_err(WatchStartError::Root)?;
        let watch_id = Uuid::new_v4();
        let (sender, receiver) = sync_channel(event_capacity.max(1));
        let queue_overflow = Arc::new(AtomicBool::new(false));
        let worker_overflow = Arc::clone(&queue_overflow);
        let worker_root = root.clone();
        let worker = thread::Builder::new()
            .name("atlas-library-watch-coalescer".to_owned())
            .spawn(move || {
                run_watch_worker(
                    &receiver,
                    &worker_overflow,
                    &worker_root,
                    RootWatchCoalescer::new(root_id, watch_id, event_capacity),
                    debounce.max(Duration::from_millis(1)),
                    on_snapshot,
                );
            })
            .map_err(WatchStartError::Worker)?;
        let callback_overflow = Arc::clone(&queue_overflow);
        let mut backend = match recommended_watcher(move |event| {
            enqueue_watch_event(&sender, &callback_overflow, event);
        }) {
            Ok(backend) => backend,
            Err(error) => {
                if worker.join().is_err() {
                    tracing::error!("library watcher worker panicked while backend startup failed");
                }
                return Err(error.into());
            }
        };
        if let Err(error) = backend.watch(&root, RecursiveMode::Recursive) {
            drop(backend);
            if worker.join().is_err() {
                tracing::error!("library watcher worker panicked while subscription failed");
            }
            return Err(error.into());
        }
        Ok(Self {
            root,
            watch_id,
            backend: Some(backend),
            worker: Some(worker),
        })
    }

    #[must_use]
    pub const fn watch_id(&self) -> Uuid {
        self.watch_id
    }
}

impl Drop for RootWatcher {
    fn drop(&mut self) {
        if let Some(mut backend) = self.backend.take() {
            if let Err(error) = backend.unwatch(&self.root) {
                tracing::warn!(%error, "library watcher unsubscribe failed");
            }
            drop(backend);
        }
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::error!("library watcher worker panicked during shutdown");
        }
    }
}

fn enqueue_watch_event(
    sender: &SyncSender<notify::Result<Event>>,
    queue_overflow: &AtomicBool,
    event: notify::Result<Event>,
) {
    match sender.try_send(event) {
        Ok(()) | Err(TrySendError::Disconnected(_)) => {}
        Err(TrySendError::Full(_)) => queue_overflow.store(true, Ordering::Release),
    }
}

fn run_watch_worker(
    receiver: &Receiver<notify::Result<Event>>,
    queue_overflow: &AtomicBool,
    root: &Path,
    mut coalescer: RootWatchCoalescer,
    debounce: Duration,
    on_snapshot: impl Fn(WatchSnapshot),
) {
    let mut dirty = false;
    loop {
        let wait = if dirty { debounce } else { Duration::from_mins(1) };
        match receiver.recv_timeout(wait) {
            Ok(Ok(event)) => {
                record_notify_event(&mut coalescer, root, &event);
                dirty = coalescer.pending_count() > 0 || coalescer.rescan_required();
            }
            Ok(Err(_)) => {
                let _ = coalescer.record_overflow();
                dirty = true;
            }
            Err(RecvTimeoutError::Timeout) if dirty => {
                if let Some(snapshot) = coalescer.drain() {
                    on_snapshot(snapshot);
                }
                dirty = false;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                if queue_overflow.swap(false, Ordering::AcqRel) {
                    let _ = coalescer.record_overflow();
                }
                if let Some(snapshot) = coalescer.drain() {
                    on_snapshot(snapshot);
                }
                return;
            }
        }
        if queue_overflow.swap(false, Ordering::AcqRel) {
            let _ = coalescer.record_overflow();
            dirty = true;
        }
    }
}

fn record_notify_event(coalescer: &mut RootWatchCoalescer, root: &Path, event: &Event) {
    if event.need_rescan() {
        let _ = coalescer.record_overflow();
        return;
    }
    let Some(kind) = map_notify_kind(event.kind) else {
        return;
    };
    if event.paths.is_empty() {
        let _ = coalescer.record_overflow();
        return;
    }
    for path in &event.paths {
        let Ok(relative_path) = path.strip_prefix(root) else {
            continue;
        };
        if relative_path.as_os_str().is_empty() {
            let _ = coalescer.record_overflow();
            continue;
        }
        let Some(path_kind) = classify_notify_path(kind, relative_path) else {
            continue;
        };
        let _ = coalescer.record_path(relative_path, path_kind);
    }
}

fn classify_notify_path(kind: WatchEventKind, relative_path: &Path) -> Option<WatchEventKind> {
    if kind != WatchEventKind::Unknown {
        return Some(kind);
    }
    if has_supported_extension(relative_path) {
        return Some(WatchEventKind::File);
    }
    if relative_path.extension().is_some() {
        return None;
    }
    Some(WatchEventKind::Unknown)
}

const fn map_notify_kind(kind: EventKind) -> Option<WatchEventKind> {
    match kind {
        EventKind::Access(_) => None,
        EventKind::Create(CreateKind::File)
        | EventKind::Remove(RemoveKind::File)
        | EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Metadata(_)) => Some(WatchEventKind::File),
        EventKind::Create(CreateKind::Folder) | EventKind::Remove(RemoveKind::Folder) => {
            Some(WatchEventKind::Directory)
        }
        EventKind::Any
        | EventKind::Create(_)
        | EventKind::Modify(_)
        | EventKind::Remove(_)
        | EventKind::Other => Some(WatchEventKind::Unknown),
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use std::fs;
    use std::path::{Path, PathBuf};
    #[cfg(windows)]
    use std::sync::mpsc;
    #[cfg(windows)]
    use std::time::Duration;

    use atlas_native_path_key::NativePathKey;
    use notify::event::CreateKind;
    use notify::{Event, EventKind};
    use uuid::Uuid;

    #[cfg(windows)]
    use super::RootWatcher;
    use super::{RootWatchCoalescer, WatchEventKind, WatchRecordOutcome, record_notify_event};

    fn coalescer(capacity: usize) -> RootWatchCoalescer {
        RootWatchCoalescer::new(Uuid::from_u128(0x101), Uuid::from_u128(0x202), capacity)
    }

    #[test]
    fn rejects_unscoped_hidden_and_unsupported_paths_without_touching_the_filesystem() {
        let mut watcher = coalescer(4);
        for path in [
            Path::new("/outside.png"),
            Path::new("../outside.png"),
            Path::new("./inside.png"),
            Path::new(".hidden/inside.png"),
            Path::new("visible/.hidden.png"),
            Path::new("visible/readme.txt"),
        ] {
            assert_eq!(
                watcher.record_path(path, WatchEventKind::File),
                WatchRecordOutcome::Ignored
            );
        }
        assert_eq!(watcher.pending_count(), 0);
        assert!(watcher.drain().is_none());

        assert_eq!(
            watcher.record_path(Path::new("missing-but-valid.png"), WatchEventKind::File),
            WatchRecordOutcome::Queued
        );
    }

    #[test]
    fn coalesces_exact_native_paths_and_drains_them_in_stable_order() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut watcher = coalescer(4);
        assert_eq!(
            watcher.record_path(Path::new("z.png"), WatchEventKind::File),
            WatchRecordOutcome::Queued
        );
        assert_eq!(
            watcher.record_path(Path::new("a.jpeg"), WatchEventKind::File),
            WatchRecordOutcome::Queued
        );
        assert_eq!(
            watcher.record_path(Path::new("z.png"), WatchEventKind::File),
            WatchRecordOutcome::Coalesced
        );

        let snapshot = watcher.drain().ok_or("watch snapshot missing")?;
        assert_eq!(snapshot.root_id, Uuid::from_u128(0x101));
        assert_eq!(snapshot.watch_id, Uuid::from_u128(0x202));
        assert_eq!(snapshot.revision, 1);
        assert!(!snapshot.rescan_required);
        let paths = snapshot
            .relative_path_keys
            .iter()
            .map(NativePathKey::to_path_buf)
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(paths, [Path::new("a.jpeg"), Path::new("z.png")]);
        assert!(watcher.drain().is_none());
        Ok(())
    }

    #[test]
    fn overflow_discards_individual_paths_and_collapses_until_the_rescan_snapshot()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut watcher = coalescer(2);
        assert_eq!(
            watcher.record_path(Path::new("one.png"), WatchEventKind::File),
            WatchRecordOutcome::Queued
        );
        assert_eq!(
            watcher.record_path(Path::new("two.jpg"), WatchEventKind::File),
            WatchRecordOutcome::Queued
        );
        assert_eq!(
            watcher.record_path(Path::new("three.jpeg"), WatchEventKind::File),
            WatchRecordOutcome::RescanRequired
        );
        assert_eq!(watcher.pending_count(), 0);
        assert!(watcher.rescan_required());
        assert_eq!(
            watcher.record_path(Path::new("four.png"), WatchEventKind::File),
            WatchRecordOutcome::RescanRequired
        );

        let snapshot = watcher.drain().ok_or("rescan snapshot missing")?;
        assert_eq!(snapshot.revision, 1);
        assert!(snapshot.rescan_required);
        assert!(snapshot.relative_path_keys.is_empty());

        assert_eq!(
            watcher.record_path(Path::new("after.png"), WatchEventKind::File),
            WatchRecordOutcome::Queued
        );
        let after = watcher.drain().ok_or("post-rescan snapshot missing")?;
        assert_eq!(after.revision, 2);
        assert!(!after.rescan_required);
        Ok(())
    }

    #[test]
    fn directory_unknown_and_backend_overflow_each_require_one_rescan()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut watcher = coalescer(8);
        assert_eq!(
            watcher.record_path(Path::new("nested"), WatchEventKind::Directory),
            WatchRecordOutcome::RescanRequired
        );
        assert!(
            watcher
                .drain()
                .ok_or("directory snapshot missing")?
                .rescan_required
        );

        assert_eq!(
            watcher.record_path(Path::new("maybe.png"), WatchEventKind::Unknown),
            WatchRecordOutcome::RescanRequired
        );
        assert!(watcher.drain().ok_or("unknown snapshot missing")?.rescan_required);

        assert_eq!(watcher.record_overflow(), WatchRecordOutcome::RescanRequired);
        let overflow = watcher.drain().ok_or("overflow snapshot missing")?;
        assert_eq!(overflow.revision, 3);
        assert!(overflow.rescan_required);
        Ok(())
    }

    #[test]
    fn notify_events_remain_root_scoped_and_share_scanner_exclusions()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = Path::new("library-root");
        let mut watcher = coalescer(8);
        let event = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("library-root/visible.png"))
            .add_path(PathBuf::from("library-root/ignored.txt"))
            .add_path(PathBuf::from("library-root/.hidden/inside.png"))
            .add_path(PathBuf::from("another-root/outside.png"));
        record_notify_event(&mut watcher, root, &event);

        let snapshot = watcher.drain().ok_or("notify snapshot missing")?;
        assert!(!snapshot.rescan_required);
        let paths = snapshot
            .relative_path_keys
            .iter()
            .map(NativePathKey::to_path_buf)
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(paths, [Path::new("visible.png")]);
        Ok(())
    }

    #[test]
    fn imprecise_notify_events_queue_images_ignore_non_images_and_rescan_directories()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = Path::new("library-root");
        let mut watcher = coalescer(8);
        let files = Event::new(EventKind::Any)
            .add_path(PathBuf::from("library-root/visible.jpeg"))
            .add_path(PathBuf::from("library-root/ignored.txt"));
        record_notify_event(&mut watcher, root, &files);
        let file_snapshot = watcher.drain().ok_or("imprecise file snapshot missing")?;
        assert!(!file_snapshot.rescan_required);
        assert_eq!(file_snapshot.relative_path_keys.len(), 1);

        let directory = Event::new(EventKind::Any).add_path(PathBuf::from("library-root/nested"));
        record_notify_event(&mut watcher, root, &directory);
        assert!(
            watcher
                .drain()
                .ok_or("imprecise directory snapshot missing")?
                .rescan_required
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_backend_emits_one_bounded_native_snapshot_for_an_image_change()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let root_id = Uuid::from_u128(0x303);
        let (sender, receiver) = mpsc::channel();
        let watcher = RootWatcher::start(
            root.path(),
            root_id,
            16,
            Duration::from_millis(100),
            move |snapshot| {
                let _ = sender.send(snapshot);
            },
        )?;

        fs::write(root.path().join("native.png"), b"watcher fixture")?;
        let snapshot = receiver.recv_timeout(Duration::from_secs(5))?;
        assert_eq!(snapshot.root_id, root_id);
        assert_eq!(snapshot.revision, 1);
        assert!(!snapshot.rescan_required);
        let paths = snapshot
            .relative_path_keys
            .iter()
            .map(NativePathKey::to_path_buf)
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(paths, [Path::new("native.png")]);
        drop(watcher);
        Ok(())
    }
}
