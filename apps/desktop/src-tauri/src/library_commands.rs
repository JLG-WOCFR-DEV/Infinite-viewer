use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use atlas_app::{
    AssetClassificationBatchPayload, AssetClassificationPayload, AssetCropPayload, AssetGeometryPayload,
    AssetGeometryUpdatePayload, AssetNotePayload, AssetRotationBatchPayload, AssetRotationPayload,
    BrowseAssetPayload, BrowseClassificationFilterPayload, BrowseLocationsPagePayload, BrowsePagePayload,
    BrowseSortDirectionPayload, BrowseSortFieldPayload, BrowseSortPayload, CanvasPositionBatchUpdatePayload,
    CanvasPositionEntryPayload, CanvasPositionUpdatePayload, CollectionMembershipMutationPayload,
    ManualCollectionSummaryPayload, NormalizedCropPayload, RecentLibrarySummaryPayload,
    ReopenedLibraryPayload, RotationDirection, ScanFolderResult, ScanIssuePayload, ScanProgressPayload,
    SearchBrowsePagePayload, SourceScanCancellationPayload, SourceScanDepthPayload, SourceScanGrantPayload,
    SourceScanRequestPayload, SourceScanResultPayload, SourceScanSettingsPayload, SourceScanStatePayload,
};
use catalog_store::{
    AssetClassificationUpdate, BrowseAssetRecord, BrowseClassificationFilter, BrowseFolder, BrowseSort,
    BrowseSortDirection, BrowseSortField, CanvasRect, CatalogStore, CatalogStoreConfig, LibraryRootSummary,
};
use library_scanner::{
    ScanAdmissionRegistry, ScanAdmissionSnapshot, ScanAdmissionToken, ScanCancellationToken, ScanOptions,
    ScanProgress, ScanSession,
};
use serde::Deserialize;
use tauri::{AppHandle, Manager, State, ipc::Channel};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::app_paths::app_data_directory;
use crate::file_type_host::FileTypeHostState;
use crate::folder_admission::{
    BatchReservation, FolderGrants, FolderPreparation, GrantedFolder, probe_folder_identity,
};
use crate::library_watcher::LibraryWatchState;
use crate::viewer_commands::SessionGeometryAction;

#[cfg(test)]
mod scan_admission_bench;

const MAX_BROWSE_PAGE_SIZE: usize = 5_000;
const MAX_BROWSE_LOCATION_KEYS: usize = 10_000;
const MAX_SEARCH_PAGE_SIZE: usize = 100;
const MAX_REPORTED_SCAN_ISSUES: usize = 100;
const SCAN_BATCH_SIZE: usize = 256;
const SCAN_LEASE_DURATION_MS: i64 = 30_000;
const SCAN_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(10);
const SCAN_HEARTBEAT_BUSY_RETRY: Duration = Duration::from_millis(250);
const SCAN_IDLE_WAIT_TIMEOUT: Duration = Duration::from_secs(1);
pub const SOURCE_SCAN_CANCELLED: &str = "sourceScanCancelled";
const MAX_RECENT_LIBRARIES: usize = 24;
pub const LIBRARY_DROP_HOVER_EVENT: &str = "library://drop-hover";

const SAMPLE_LIBRARY_FILES: &[(&str, &[u8])] = &[
    (
        "01-horizon.png",
        include_bytes!("../resources/sample-library/01-horizon.png"),
    ),
    (
        "02-portrait.png",
        include_bytes!("../resources/sample-library/02-portrait.png"),
    ),
    (
        "03-grid.png",
        include_bytes!("../resources/sample-library/03-grid.png"),
    ),
];

pub fn write_sample_library(destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination)
        .map_err(|error| format!("failed to create the sample library: {error}"))?;
    for (name, bytes) in SAMPLE_LIBRARY_FILES {
        let path = destination.join(name);
        let already_written = fs::metadata(&path)
            .ok()
            .is_some_and(|metadata| metadata.len() == bytes.len() as u64);
        if already_written {
            continue;
        }
        fs::write(&path, bytes).map_err(|error| format!("failed to write a sample image: {error}"))?;
    }
    Ok(())
}
type ScanHeartbeatStop = Arc<(Mutex<bool>, Condvar)>;

#[derive(Debug, Clone, Default)]
pub struct LibraryScanState {
    registry: Arc<Mutex<LibraryScanRegistry>>,
    folder_grants: Arc<Mutex<FolderGrants>>,
    source_changes: Arc<tokio::sync::Mutex<()>>,
    #[cfg(feature = "e2e")]
    e2e_pause: E2eScanPause,
    #[cfg(feature = "e2e")]
    e2e_availability: Arc<Mutex<HashMap<Uuid, (Uuid, bool)>>>,
    e2e_canvas_persist_fail: Arc<AtomicBool>,
}

#[cfg(feature = "e2e")]
#[derive(Debug, Clone, Default)]
struct E2eScanPause {
    inner: Arc<(Mutex<HashSet<Uuid>>, Condvar)>,
}

#[cfg(feature = "e2e")]
impl E2eScanPause {
    fn arm(&self, scan_id: Uuid) -> Result<(), String> {
        let (armed, _) = &*self.inner;
        armed
            .lock()
            .map_err(|_| "e2e scan pause lock is poisoned".to_owned())?
            .insert(scan_id);
        Ok(())
    }

    fn release(&self, scan_id: Uuid) -> Result<bool, String> {
        let (armed, wake) = &*self.inner;
        let removed = armed
            .lock()
            .map_err(|_| "e2e scan pause lock is poisoned".to_owned())?
            .remove(&scan_id);
        wake.notify_all();
        Ok(removed)
    }

    fn wait_if_armed(&self, scan_id: Uuid) -> Result<(), String> {
        let (armed, wake) = &*self.inner;
        let mut guard = armed
            .lock()
            .map_err(|_| "e2e scan pause lock is poisoned".to_owned())?;
        while guard.contains(&scan_id) {
            guard = wake
                .wait(guard)
                .map_err(|_| "e2e scan pause lock is poisoned".to_owned())?;
        }
        drop(guard);
        Ok(())
    }
}

#[derive(Debug, Default)]
struct LibraryScanRegistry {
    admission: ScanAdmissionRegistry,
    active: HashMap<Uuid, ActiveScanEntry>,
    removing_sources: HashSet<Uuid>,
}

#[derive(Debug, Clone)]
struct ActiveScanEntry {
    cancelled: Arc<Notify>,
    finished: Arc<ScanFinishedSignal>,
    heartbeat_stop: ScanHeartbeatStop,
    folder_evidence: Option<catalog_store::SourceFolderIdentity>,
}

#[derive(Debug, Default)]
struct ScanFinishedSignal {
    finished: AtomicBool,
    changed: Notify,
}

impl ScanFinishedSignal {
    fn finish(&self) {
        self.finished.store(true, Ordering::Release);
        self.changed.notify_waiters();
    }

    async fn wait(&self) {
        loop {
            let changed = self.changed.notified();
            if self.finished.load(Ordering::Acquire) {
                return;
            }
            changed.await;
        }
    }
}

impl LibraryScanState {
    fn grant_folder(&self, path: PathBuf) -> Result<Uuid, String> {
        self.grant_source_folder(path, None)
    }

    fn grant_source_folder(&self, path: PathBuf, source_id: Option<Uuid>) -> Result<Uuid, String> {
        let preparation = self.begin_folder_preparation(1, source_id)?;
        let evidence = probe_folder_identity(&path);
        self.issue_prepared_folder(&preparation, path, evidence)
    }

    fn begin_folder_preparation(
        &self,
        folder_count: usize,
        source_id: Option<Uuid>,
    ) -> Result<FolderPreparationRegistration, String> {
        let preparation = self
            .folder_grants
            .lock()
            .map_err(|_| "library folder grant lock is poisoned".to_owned())?
            .begin_preparation(folder_count, source_id)?;
        Ok(FolderPreparationRegistration {
            preparation,
            folder_grants: Arc::clone(&self.folder_grants),
        })
    }

    fn issue_prepared_folder(
        &self,
        registration: &FolderPreparationRegistration,
        path: PathBuf,
        evidence: catalog_store::SourceFolderIdentity,
    ) -> Result<Uuid, String> {
        self.folder_grants
            .lock()
            .map_err(|_| "library folder grant lock is poisoned".to_owned())?
            .issue_prepared_folder(&registration.preparation, path, evidence)
    }

    fn take_folder_grant(&self, grant_id: Uuid) -> Result<PathBuf, String> {
        self.take_source_folder_grant(grant_id).map(|folder| folder.path)
    }

    fn take_source_folder_grant(&self, grant_id: Uuid) -> Result<GrantedFolder, String> {
        self.folder_grants
            .lock()
            .map_err(|_| "library folder grant lock is poisoned".to_owned())?
            .take_folder(grant_id)
    }

    pub(crate) fn grant_folder_batch(&self, paths: &[PathBuf]) -> Result<Uuid, String> {
        let preparation = self.begin_folder_preparation(paths.len(), None)?;
        self.finish_folder_batch_preparation(&preparation, paths)
    }

    fn finish_folder_batch_preparation(
        &self,
        preparation: &FolderPreparationRegistration,
        paths: &[PathBuf],
    ) -> Result<Uuid, String> {
        let prepared = FolderGrants::prepare_batch(paths)?;
        self.folder_grants
            .lock()
            .map_err(|_| "library folder grant lock is poisoned".to_owned())?
            .grant_prepared_batch(&preparation.preparation, prepared)
    }

    #[cfg(feature = "e2e")]
    pub(crate) fn e2e_wait_source_availability(&self, roots: &[Uuid]) -> Result<(), String> {
        let pauses = {
            let mut active = self
                .e2e_availability
                .lock()
                .map_err(|_| "availability fixture lock poisoned".to_owned())?;
            let pauses = roots
                .iter()
                .filter_map(|root| {
                    active.get_mut(root).map(|(request, waiting)| {
                        *waiting = true;
                        *request
                    })
                })
                .collect::<Vec<_>>();
            drop(active);
            pauses
        };
        for request in pauses {
            self.e2e_pause.wait_if_armed(request)?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn admit_folder_batch(
        &self,
        store: &mut CatalogStore,
        grant_id: Uuid,
        chosen_at_ms: i64,
    ) -> Result<(catalog_store::ChosenSourceBatch, Vec<Uuid>), String> {
        let registration = self.prepare_folder_batch(grant_id)?;
        self.admit_validated_folder_batch(store, &registration, chosen_at_ms)
    }

    pub(crate) async fn acquire_source_change_permit(&self) -> tokio::sync::OwnedMutexGuard<()> {
        Arc::clone(&self.source_changes).lock_owned().await
    }

    pub(crate) fn prepare_folder_batch(&self, grant_id: Uuid) -> Result<FolderBatchRegistration, String> {
        let reservation = self
            .folder_grants
            .lock()
            .map_err(|_| "library folder grant lock is poisoned".to_owned())?
            .begin_batch(grant_id)?;
        let registration = FolderBatchRegistration {
            reservation,
            folder_grants: Arc::clone(&self.folder_grants),
        };
        registration.reservation.revalidate()?;
        Ok(registration)
    }

    pub(crate) fn admit_validated_folder_batch(
        &self,
        store: &mut CatalogStore,
        registration: &FolderBatchRegistration,
        chosen_at_ms: i64,
    ) -> Result<(catalog_store::ChosenSourceBatch, Vec<Uuid>), String> {
        self.folder_grants
            .lock()
            .map_err(|_| "library folder grant lock is poisoned".to_owned())?
            .admit_validated_batch(store, &registration.reservation, chosen_at_ms)
    }

    pub(crate) fn discard_folder_grant(&self, grant_id: Uuid) -> Result<bool, String> {
        Ok(self
            .folder_grants
            .lock()
            .map_err(|_| "library folder grant lock is poisoned".to_owned())?
            .discard(grant_id))
    }

    #[cfg(any(test, feature = "e2e"))]
    fn arm_canvas_persist_fail(&self) {
        self.e2e_canvas_persist_fail.store(true, Ordering::SeqCst);
    }

    fn take_canvas_persist_fail(&self) -> bool {
        self.e2e_canvas_persist_fail.swap(false, Ordering::SeqCst)
    }

    #[cfg(test)]
    fn register(&self, scan_id: Uuid) -> Result<ActiveScanRegistration, String> {
        self.register_source(scan_id, None)
    }

    fn register_source(
        &self,
        scan_id: Uuid,
        source_id: Option<Uuid>,
    ) -> Result<ActiveScanRegistration, String> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "library scan registry lock is poisoned".to_owned())?;
        self.register_locked(&mut registry, scan_id, source_id)
    }

    fn register_locked(
        &self,
        registry: &mut LibraryScanRegistry,
        scan_id: Uuid,
        source_id: Option<Uuid>,
    ) -> Result<ActiveScanRegistration, String> {
        if source_id.is_some_and(|source| registry.removing_sources.contains(&source)) {
            return Err("sourceRemovalInProgress".to_owned());
        }
        let admission = registry
            .admission
            .register(scan_id, source_id)
            .map_err(|error| error.to_string())?;
        let finished = Arc::new(ScanFinishedSignal::default());
        let heartbeat_stop = Arc::new((Mutex::new(false), Condvar::new()));
        let cancelled = Arc::new(Notify::new());
        registry.active.insert(
            scan_id,
            ActiveScanEntry {
                cancelled: Arc::clone(&cancelled),
                finished: Arc::clone(&finished),
                heartbeat_stop: Arc::clone(&heartbeat_stop),
                folder_evidence: None,
            },
        );
        Ok(ActiveScanRegistration {
            scan_id,
            cancellation: admission.cancellation.clone(),
            admission,
            cancelled,
            source_id,
            finished,
            heartbeat_stop,
            registry: Arc::clone(&self.registry),
            #[cfg(feature = "e2e")]
            e2e_pause: self.e2e_pause.clone(),
        })
    }

    fn register_folder_scan(
        &self,
        scan_id: Uuid,
        grant_id: Uuid,
        expected_source: Option<Uuid>,
    ) -> Result<(GrantedFolder, ActiveScanRegistration), String> {
        // Cancellation and grant consumption use this same lock order, so a source
        // cannot slip from a consumed grant into the queue after cancellation.
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "library scan registry lock is poisoned".to_owned())?;
        let folder = self
            .folder_grants
            .lock()
            .map_err(|_| "library folder grant lock is poisoned".to_owned())?
            .take_folder(grant_id)?;
        if expected_source.is_some() && folder.source_id != expected_source {
            return Err("folder grant belongs to another source".to_owned());
        }
        let registration = self.register_locked(&mut registry, scan_id, folder.source_id)?;
        if let Some(entry) = registry.active.get_mut(&scan_id) {
            entry.folder_evidence = Some(folder.evidence.clone());
        }
        drop(registry);
        Ok((folder, registration))
    }

    pub fn source_scan_snapshots(&self) -> Result<Vec<ScanAdmissionSnapshot>, String> {
        self.registry
            .lock()
            .map(|registry| registry.admission.snapshots())
            .map_err(|_| "library scan registry lock is poisoned".to_owned())
    }

    pub(crate) fn begin_source_removal(
        &self,
        source_id: Uuid,
        identity: &catalog_store::SourceFolderIdentity,
    ) -> Result<SourceRemovalRegistration, String> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "library scan registry lock is poisoned".to_owned())?;
        if !registry.removing_sources.insert(source_id) {
            return Err("sourceRemovalInProgress".to_owned());
        }
        let block_result = self.folder_grants.lock().map_or_else(
            |_| Err("library folder grant lock is poisoned".to_owned()),
            |mut grants| {
                let result = grants.block_source(source_id, identity.clone());
                drop(grants);
                result
            },
        );
        let discarded = match block_result {
            Ok(count) => count,
            Err(error) => {
                registry.removing_sources.remove(&source_id);
                return Err(error);
            }
        };
        let requests = registry
            .admission
            .snapshots()
            .into_iter()
            .filter(|snapshot| {
                snapshot.source_id.map_or_else(
                    || {
                        registry
                            .active
                            .get(&snapshot.scan_id)
                            .and_then(|entry| entry.folder_evidence.as_ref())
                            .is_some_and(|evidence| evidence.matches(identity))
                    },
                    |bound| bound == source_id,
                )
            })
            .map(|snapshot| snapshot.scan_id)
            .collect::<Vec<_>>();
        let mut signals = Vec::new();
        for scan in &requests {
            let _ = registry.admission.cancel_scan(*scan);
            if let Some(entry) = registry.active.get(scan) {
                signals.push((
                    Arc::clone(&entry.cancelled),
                    Arc::clone(&entry.heartbeat_stop),
                    *scan,
                ));
            }
        }
        let registration = SourceRemovalRegistration {
            source_id,
            cancelled_scan_count: requests.len(),
            discarded_grant_count: discarded,
            registry: Arc::clone(&self.registry),
            folder_grants: Arc::clone(&self.folder_grants),
        };
        drop(registry);
        for (cancelled, heartbeat_stop, scan_id) in signals {
            cancelled.notify_waiters();
            signal_heartbeat_stop(&heartbeat_stop)?;
            #[cfg(feature = "e2e")]
            let _ = self.e2e_pause.release(scan_id);
            #[cfg(not(feature = "e2e"))]
            let _ = scan_id;
        }
        Ok(registration)
    }

    pub fn cancel_source(&self, source_id: Uuid) -> Result<(Vec<ScanAdmissionSnapshot>, usize), String> {
        let (snapshots, signals, discarded) = {
            let registry = self
                .registry
                .lock()
                .map_err(|_| "library scan registry lock is poisoned".to_owned())?;
            let snapshots = registry.admission.cancel_source(source_id);
            let signals = snapshots
                .iter()
                .filter_map(|snapshot| {
                    registry.active.get(&snapshot.scan_id).map(|entry| {
                        (
                            Arc::clone(&entry.cancelled),
                            Arc::clone(&entry.heartbeat_stop),
                            snapshot.scan_id,
                        )
                    })
                })
                .collect::<Vec<_>>();
            let discarded = self
                .folder_grants
                .lock()
                .map_err(|_| "library folder grant lock is poisoned".to_owned())?
                .discard_source(source_id);
            drop(registry);
            (snapshots, signals, discarded)
        };
        for (cancelled, heartbeat_stop, scan_id) in signals {
            cancelled.notify_waiters();
            signal_heartbeat_stop(&heartbeat_stop)?;
            #[cfg(feature = "e2e")]
            let _ = self.e2e_pause.release(scan_id);
            #[cfg(not(feature = "e2e"))]
            let _ = scan_id;
        }
        Ok((snapshots, discarded))
    }

    fn cancel(&self, scan_id: Uuid) -> Result<bool, String> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "library scan registry lock is poisoned".to_owned())?;
        let cancelled_scan = registry.admission.cancel_scan(scan_id);
        if let Some((cancelled, heartbeat_stop)) = registry
            .active
            .get(&scan_id)
            .map(|entry| (Arc::clone(&entry.cancelled), Arc::clone(&entry.heartbeat_stop)))
        {
            drop(registry);
            cancelled.notify_waiters();
            signal_heartbeat_stop(&heartbeat_stop)?;
        }
        Ok(cancelled_scan)
    }

    fn finished_signal(&self, scan_id: Uuid) -> Result<Option<Arc<ScanFinishedSignal>>, String> {
        let registry = self
            .registry
            .lock()
            .map_err(|_| "library scan registry lock is poisoned".to_owned())?;
        let finished = registry
            .active
            .get(&scan_id)
            .map(|entry| Arc::clone(&entry.finished));
        drop(registry);
        Ok(finished)
    }
}

#[tauri::command]
pub async fn library_choose_folder(
    app: AppHandle,
    state: State<'_, LibraryScanState>,
) -> Result<Option<String>, String> {
    let state = state.inner().clone();
    let admission = crate::native_work::admission(&app);
    let selected = tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Ajouter un dossier à Infinite Viewer")
            .blocking_pick_folder()
    })
    .await
    .map_err(|error| format!("folder picker task failed: {error}"))?;
    let Some(selected) = selected else {
        return Ok(None);
    };
    let _activity = admission.activity()?;
    let path = selected
        .into_path()
        .map_err(|_| "selected folder capability is invalid".to_owned())?;
    Ok(Some(state.grant_folder(path)?.to_string()))
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle and State by value"
)]
pub fn library_open_sample_library(
    app: AppHandle,
    state: State<'_, LibraryScanState>,
) -> Result<String, String> {
    let _activity = crate::native_work::admission(&app).activity()?;
    let mut destination = app_data_directory(&app)
        .map_err(|error| format!("failed to resolve the sample library directory: {error}"))?;
    destination.push("sample-library");
    write_sample_library(&destination)?;
    Ok(state.grant_folder(destination)?.to_string())
}

#[tauri::command]
pub async fn library_open_last_library(
    app: AppHandle,
    limit: usize,
) -> Result<Option<ReopenedLibraryPayload>, String> {
    crate::native_work::run(app, |app| async move {
        let state_app = app.clone();
        let watch_state = state_app.state::<LibraryWatchState>();
        let scans = app.state::<LibraryScanState>().inner().clone();
        let source_change = scans.acquire_source_change_permit().await;
        let database_path = catalog_database_path(&app)?;
        let snapshot_app = app.clone();
        let snapshot_database = database_path.clone();
        // Reserve identities while choice mutations are serialized; folder probes and
        // native subscriptions happen after releasing that gate and remain revocable.
        let (recent, reservations, explicit) = tokio::task::spawn_blocking(move || {
            let store = CatalogStore::open(&CatalogStoreConfig::local_default(snapshot_database))
                .map_err(|error| error.to_string())?;
            let explicit = store
                .source_selection_initialized()
                .map_err(|error| error.to_string())?;
            let chosen = chosen_watch_candidates(&store)?;
            let mut recent = store
                .recent_library_roots(MAX_RECENT_LIBRARIES)
                .map_err(|error| error.to_string())?;
            if explicit {
                recent.retain(|root| chosen.iter().any(|(id, _)| *id == root.id));
            }
            let candidates = if explicit {
                chosen
            } else {
                recent.iter().map(|root| (root.id, root.path.clone())).collect()
            };
            let watches = snapshot_app.state::<LibraryWatchState>();
            let reservations = candidates
                .into_iter()
                .filter_map(|(id, path)| {
                    watches.reserve_start(id).map_or_else(
                        |error| {
                            eprintln!("library watcher restore reservation failed: {error}");
                            None
                        },
                        |registration| Some((id, path, registration)),
                    )
                })
                .collect::<Vec<_>>();
            Ok::<_, String>((recent, reservations, explicit))
        })
        .await
        .map_err(|error| format!("last library snapshot task failed: {error}"))??;
        drop(source_change);
        let preparation_app = app.clone();
        let (reopened, prepared) = tokio::task::spawn_blocking(move || {
            let root = select_reopenable_recent_library_root(recent);
            let reopened = root
                .as_ref()
                .map(|root| {
                    let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                        .map_err(|error| error.to_string())?;
                    reopened_library_payload(&store, root.id, &root.path, limit)
                })
                .transpose()?;
            let watches = preparation_app.state::<LibraryWatchState>();
            let prepared = reservations
                .into_iter()
                .filter_map(|(id, path, registration)| {
                    if !explicit && root.as_ref().is_none_or(|root| root.id != id) {
                        return None;
                    }
                    watches.prepare_reserved_watch(registration, &path).map_or_else(
                        |error| {
                            eprintln!("library watcher restore preparation failed: {error}");
                            None
                        },
                        Some,
                    )
                })
                .collect::<Vec<_>>();
            Ok::<_, String>((reopened, prepared))
        })
        .await
        .map_err(|error| format!("last library preparation task failed: {error}"))??;
        let mut cleanup = Vec::new();
        let mut restored = Vec::new();
        for mut prepared in prepared {
            match watch_state.commit_watch(app.clone(), &mut prepared) {
                Ok(retired) => {
                    restored.push(prepared.root_id().to_string());
                    cleanup.push((Some(retired), prepared));
                }
                Err(error) => {
                    eprintln!("library watcher restore failed: {error}");
                    cleanup.push((None, prepared));
                }
            }
        }
        tokio::task::spawn_blocking(move || drop(cleanup))
            .await
            .map_err(|error| format!("last library watcher cleanup failed: {error}"))?;
        Ok(reopened.filter(|payload| restored.contains(&payload.root_id)))
    })
    .await
}

fn chosen_watch_candidates(store: &CatalogStore) -> Result<Vec<(Uuid, PathBuf)>, String> {
    let mut roots = Vec::new();
    for source in store.chosen_sources().map_err(|error| error.to_string())? {
        match store.source_scan_path(source.root_id) {
            Ok(path) => {
                roots.push((source.root_id, path));
            }
            Err(catalog_store::CatalogError::RootNotFound(_)) => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(roots)
}

#[cfg(test)]
fn chosen_watch_roots(store: &CatalogStore) -> Result<Vec<(Uuid, PathBuf)>, String> {
    Ok(chosen_watch_candidates(store)?
        .into_iter()
        .filter(|(_, path)| path.is_dir() && fs::read_dir(path).is_ok())
        .collect())
}

fn library_display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || "Bibliothèque".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn reopened_library_payload(
    store: &CatalogStore,
    root_id: Uuid,
    root_path: &Path,
    limit: usize,
) -> Result<ReopenedLibraryPayload, String> {
    let page = store
        .list_browse_assets(root_id, 0, limit.clamp(1, MAX_BROWSE_PAGE_SIZE))
        .map_err(|error| error.to_string())?;
    Ok(ReopenedLibraryPayload {
        root_id: page.root_id.to_string(),
        root_path: library_display_name(root_path),
        offset: page.offset,
        total: page.total,
        assets: page
            .assets
            .into_iter()
            .enumerate()
            .map(|(index, asset)| map_browse_asset(asset, page.offset.saturating_add(index)))
            .collect(),
    })
}

#[tauri::command]
pub async fn library_list_recent_libraries(
    app: AppHandle,
    limit: usize,
) -> Result<Vec<RecentLibrarySummaryPayload>, String> {
    let database_path = catalog_database_path(&app)?;
    let limit = limit.clamp(1, MAX_RECENT_LIBRARIES);
    tokio::task::spawn_blocking(move || {
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        Ok(available_recent_library_roots(
            store
                .recent_library_roots(MAX_RECENT_LIBRARIES)
                .map_err(|error| error.to_string())?,
            limit,
        )
        .into_iter()
        .map(|root| RecentLibrarySummaryPayload {
            root_id: root.id.to_string(),
            root_path: library_display_name(&root.path),
            total: root.total,
        })
        .collect::<Vec<_>>())
    })
    .await
    .map_err(|error| format!("recent libraries task failed: {error}"))?
}

#[tauri::command]
pub async fn library_read_source_scan_settings(
    app: AppHandle,
    root_id: Uuid,
) -> Result<SourceScanSettingsPayload, String> {
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let depth = match store
            .preferred_scan_depth(root_id)
            .map_err(|error| error.to_string())?
        {
            library_scanner::ScanDepth::Direct => SourceScanDepthPayload::Direct,
            library_scanner::ScanDepth::Recursive => SourceScanDepthPayload::Recursive,
        };
        Ok(SourceScanSettingsPayload {
            root_id: root_id.to_string(),
            depth,
        })
    })
    .await
    .map_err(|error| format!("source scan settings task failed: {error}"))?
}

#[cfg(test)]
fn prepare_source_scope_scan(
    store: &CatalogStore,
    state: &LibraryScanState,
    root_id: Uuid,
    depth: SourceScanDepthPayload,
) -> Result<SourceScanGrantPayload, String> {
    let preparation = state.begin_folder_preparation(1, Some(root_id))?;
    let (path, evidence) = prepare_source_scope_folder(store, root_id)?;
    commit_source_scope_scan(store, state, &preparation, root_id, depth, path, evidence)
}

fn prepare_source_scope_folder(
    store: &CatalogStore,
    root_id: Uuid,
) -> Result<(PathBuf, catalog_store::SourceFolderIdentity), String> {
    let path = store
        .source_scan_path(root_id)
        .map_err(|error| error.to_string())?;
    if !path.is_dir() || fs::read_dir(&path).is_err() {
        return Err("Ce dossier n’est plus accessible.".to_owned());
    }
    let evidence = probe_folder_identity(&path);
    Ok((path, evidence))
}

fn commit_source_scope_scan(
    store: &CatalogStore,
    state: &LibraryScanState,
    preparation: &FolderPreparationRegistration,
    root_id: Uuid,
    depth: SourceScanDepthPayload,
    path: PathBuf,
    evidence: catalog_store::SourceFolderIdentity,
) -> Result<SourceScanGrantPayload, String> {
    let grant_id = state.issue_prepared_folder(preparation, path, evidence)?;
    let scan_depth = match depth {
        SourceScanDepthPayload::Direct => library_scanner::ScanDepth::Direct,
        SourceScanDepthPayload::Recursive => library_scanner::ScanDepth::Recursive,
    };
    if let Err(error) = store.set_preferred_scan_depth(root_id, scan_depth) {
        let _discard = state.take_folder_grant(grant_id);
        return Err(error.to_string());
    }
    Ok(SourceScanGrantPayload {
        root_id: root_id.to_string(),
        depth,
        folder_grant_id: grant_id.to_string(),
    })
}

#[tauri::command]
pub async fn library_set_source_scan_depth(
    app: AppHandle,
    root_id: Uuid,
    depth: SourceScanDepthPayload,
) -> Result<SourceScanGrantPayload, String> {
    crate::native_work::run(app, |app| async move {
        let state_app = app.clone();
        let state = state_app.state::<LibraryScanState>();
        let database_path = catalog_database_path(&app)?;
        let scan_state = state.inner().clone();
        let preparation = scan_state.begin_folder_preparation(1, Some(root_id))?;
        let prepare_database = database_path.clone();
        let (path, evidence) = tokio::task::spawn_blocking(move || {
            let store = CatalogStore::open(&CatalogStoreConfig::local_default(prepare_database))
                .map_err(|error| error.to_string())?;
            prepare_source_scope_folder(&store, root_id)
        })
        .await
        .map_err(|error| format!("source scan folder task failed: {error}"))??;
        let _source_change = scan_state.acquire_source_change_permit().await;
        tokio::task::spawn_blocking(move || {
            let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            commit_source_scope_scan(&store, &scan_state, &preparation, root_id, depth, path, evidence)
        })
        .await
        .map_err(|error| format!("source scan preference task failed: {error}"))?
    })
    .await
}

#[tauri::command]
pub async fn library_list_collections(
    app: AppHandle,
    root_id: String,
) -> Result<Vec<ManualCollectionSummaryPayload>, String> {
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let root_id =
            Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        Ok(store
            .list_manual_collections(root_id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|collection| ManualCollectionSummaryPayload {
                collection_id: collection.id.to_string(),
                name: collection.name,
                asset_count: collection.asset_count,
            })
            .collect::<Vec<_>>())
    })
    .await
    .map_err(|error| format!("list collections task failed: {error}"))?
}

#[tauri::command]
pub async fn library_create_collection(
    app: AppHandle,
    name: String,
) -> Result<ManualCollectionSummaryPayload, String> {
    crate::native_work::run(app, |app| async move {
        let database_path = catalog_database_path(&app)?;
        let created_at = epoch_ms()?;
        tokio::task::spawn_blocking(move || {
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let collection = store
                .create_manual_collection(&name, created_at)
                .map_err(|error| error.to_string())?;
            Ok(ManualCollectionSummaryPayload {
                collection_id: collection.id.to_string(),
                name: collection.name,
                asset_count: collection.asset_count,
            })
        })
        .await
        .map_err(|error| format!("create collection task failed: {error}"))?
    })
    .await
}

#[tauri::command]
pub async fn library_delete_collection(app: AppHandle, collection_id: String) -> Result<bool, String> {
    crate::native_work::run(app, |app| async move {
        let database_path = catalog_database_path(&app)?;
        tokio::task::spawn_blocking(move || {
            let collection_id = Uuid::parse_str(&collection_id)
                .map_err(|error| format!("invalid collection identifier: {error}"))?;
            let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            store
                .delete_manual_collection(collection_id)
                .map_err(|error| error.to_string())
        })
        .await
        .map_err(|error| format!("delete collection task failed: {error}"))?
    })
    .await
}

#[tauri::command]
pub async fn library_add_to_collection(
    app: AppHandle,
    root_id: String,
    collection_id: String,
    location_keys: Vec<String>,
) -> Result<CollectionMembershipMutationPayload, String> {
    mutate_collection_membership(app, root_id, collection_id, location_keys, true).await
}

#[tauri::command]
pub async fn library_remove_from_collection(
    app: AppHandle,
    root_id: String,
    collection_id: String,
    location_keys: Vec<String>,
) -> Result<CollectionMembershipMutationPayload, String> {
    mutate_collection_membership(app, root_id, collection_id, location_keys, false).await
}

async fn mutate_collection_membership(
    app: AppHandle,
    root_id: String,
    collection_id: String,
    location_keys: Vec<String>,
    add: bool,
) -> Result<CollectionMembershipMutationPayload, String> {
    crate::native_work::run(app, |app| async move {
        if location_keys.len() > MAX_BROWSE_LOCATION_KEYS {
            return Err(format!(
                "at most {MAX_BROWSE_LOCATION_KEYS} collection locations may be requested at once"
            ));
        }
        let database_path = catalog_database_path(&app)?;
        let updated_at = epoch_ms()?;
        tokio::task::spawn_blocking(move || {
            let root_id =
                Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
            let collection_id = Uuid::parse_str(&collection_id)
                .map_err(|error| format!("invalid collection identifier: {error}"))?;
            let location_keys = location_keys
                .into_iter()
                .map(|location_key| {
                    Uuid::parse_str(&location_key)
                        .map_err(|error| format!("invalid location capability: {error}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let changed_count = if add {
                store.add_locations_to_manual_collection(root_id, collection_id, &location_keys, updated_at)
            } else {
                store.remove_locations_from_manual_collection(
                    root_id,
                    collection_id,
                    &location_keys,
                    updated_at,
                )
            }
            .map_err(|error| error.to_string())?;
            Ok(CollectionMembershipMutationPayload {
                collection_id: collection_id.to_string(),
                changed_count,
            })
        })
        .await
        .map_err(|error| format!("collection membership task failed: {error}"))?
    })
    .await
}

fn select_recent_library_root(
    roots: Vec<LibraryRootSummary>,
    root_id: Uuid,
) -> Result<LibraryRootSummary, String> {
    roots
        .into_iter()
        .find(|root| root.id == root_id && root.path.is_dir())
        .ok_or_else(|| "library root is unavailable or has no completed scan".to_owned())
}

fn available_recent_library_roots(roots: Vec<LibraryRootSummary>, limit: usize) -> Vec<LibraryRootSummary> {
    roots
        .into_iter()
        .filter(|root| root.path.is_dir())
        .take(limit)
        .collect()
}

fn select_reopenable_recent_library_root(roots: Vec<LibraryRootSummary>) -> Option<LibraryRootSummary> {
    available_recent_library_roots(roots, 1).into_iter().next()
}

#[tauri::command]
pub async fn library_open_library(
    app: AppHandle,
    root_id: String,
    limit: usize,
) -> Result<ReopenedLibraryPayload, String> {
    crate::native_work::run(app, |app| async move {
        let state_app = app.clone();
        let watch_state = state_app.state::<LibraryWatchState>();
        let requested_root_id =
            Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
        let watch_registration = watch_state.reserve_start(requested_root_id)?;
        let preparation_app = app.clone();
        let database_path = catalog_database_path(&app)?;
        let (payload, mut prepared) = tokio::task::spawn_blocking(move || {
            let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let root = select_recent_library_root(
                store
                    .recent_library_roots(MAX_RECENT_LIBRARIES)
                    .map_err(|error| error.to_string())?,
                requested_root_id,
            )?;
            let payload = reopened_library_payload(&store, root.id, &root.path, limit)?;
            let prepared = preparation_app
                .state::<LibraryWatchState>()
                .prepare_reserved_watch(watch_registration, &root.path)?;
            Ok::<_, String>((payload, prepared))
        })
        .await
        .map_err(|error| format!("open library task failed: {error}"))??;
        let result = watch_state.commit_watch(app, &mut prepared);
        let (retired, result) =
            result.map_or_else(|error| (None, Err(error)), |retired| (Some(retired), Ok(())));
        tokio::task::spawn_blocking(move || drop((retired, prepared)))
            .await
            .map_err(|error| format!("open library watcher cleanup failed: {error}"))?;
        result?;
        Ok(payload)
    })
    .await
}

pub struct FolderBatchRegistration {
    reservation: BatchReservation,
    folder_grants: Arc<Mutex<FolderGrants>>,
}

struct FolderPreparationRegistration {
    preparation: FolderPreparation,
    folder_grants: Arc<Mutex<FolderGrants>>,
}
impl Drop for FolderPreparationRegistration {
    fn drop(&mut self) {
        if let Ok(mut grants) = self.folder_grants.lock() {
            grants.finish_preparation(&self.preparation);
        }
    }
}

pub struct SourceRemovalRegistration {
    source_id: Uuid,
    pub cancelled_scan_count: usize,
    pub discarded_grant_count: usize,
    registry: Arc<Mutex<LibraryScanRegistry>>,
    folder_grants: Arc<Mutex<FolderGrants>>,
}

impl Drop for SourceRemovalRegistration {
    fn drop(&mut self) {
        if let Ok(mut registry) = self.registry.lock() {
            registry.removing_sources.remove(&self.source_id);
            if let Ok(mut grants) = self.folder_grants.lock() {
                grants.unblock_source(self.source_id);
            }
        }
    }
}

impl Drop for FolderBatchRegistration {
    fn drop(&mut self) {
        if let Ok(mut grants) = self.folder_grants.lock() {
            grants.finish_batch(&self.reservation);
        }
    }
}

struct ActiveScanRegistration {
    scan_id: Uuid,
    cancellation: ScanCancellationToken,
    admission: ScanAdmissionToken,
    cancelled: Arc<Notify>,
    source_id: Option<Uuid>,
    finished: Arc<ScanFinishedSignal>,
    heartbeat_stop: ScanHeartbeatStop,
    registry: Arc<Mutex<LibraryScanRegistry>>,
    #[cfg(feature = "e2e")]
    e2e_pause: E2eScanPause,
}

impl ActiveScanRegistration {
    async fn run_blocking<T: Send + 'static>(
        self,
        permit: tokio::sync::OwnedMutexGuard<()>,
        work: impl FnOnce(&Self) -> Result<T, String> + Send + 'static,
    ) -> Result<(Result<T, String>, Self, tokio::sync::OwnedMutexGuard<()>), String> {
        tokio::task::spawn_blocking(move || {
            // An aborted asynchronous waiter must not unlock the scan gate while SQLite
            // or filesystem reconciliation still runs. Return ownership for publication.
            let result = work(&self);
            (result, self, permit)
        })
        .await
        .map_err(|_| "source scan task stopped unexpectedly".to_owned())
    }

    fn checked_outcome<T>(&self, outcome: Result<T, String>) -> Result<T, String> {
        if !self.admission.is_valid() {
            return Err(SOURCE_SCAN_CANCELLED.to_owned());
        }
        outcome
    }
    async fn cancelled(&self) {
        loop {
            let notified = self.cancelled.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self.admission.is_valid() {
                return;
            }
            notified.await;
        }
    }

    async fn acquire_scan_permit(
        &self,
        state: &LibraryWatchState,
    ) -> Result<tokio::sync::OwnedMutexGuard<()>, String> {
        let permit = tokio::select! {
            biased;
            () = self.cancelled() => return Err(SOURCE_SCAN_CANCELLED.to_owned()),
            permit = state.acquire_scan_permit() => permit,
        };
        self.registry
            .lock()
            .map_err(|_| "library scan registry lock is poisoned".to_owned())?
            .admission
            .start(&self.admission)
            .map_err(|_| SOURCE_SCAN_CANCELLED.to_owned())?;
        Ok(permit)
    }

    fn bind_source(&self, source_id: Uuid) -> Result<(), String> {
        self.registry
            .lock()
            .map_err(|_| "library scan registry lock is poisoned".to_owned())?
            .admission
            .bind_source(&self.admission, source_id)
            .map_err(|error| error.to_string())
    }

    fn publish<T>(&self, operation: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let registry = self
            .registry
            .lock()
            .map_err(|_| "library scan registry lock is poisoned".to_owned())?;
        if !registry.admission.is_current(&self.admission) {
            return Err(SOURCE_SCAN_CANCELLED.to_owned());
        }
        let result = operation();
        drop(registry);
        result
    }
    #[cfg(feature = "e2e")]
    fn wait_after_batch_if_armed(&self) -> Result<(), String> {
        self.e2e_pause.wait_if_armed(self.scan_id)
    }
}

impl Drop for ActiveScanRegistration {
    fn drop(&mut self) {
        if let Ok(mut registry) = self.registry.lock()
            && registry.admission.release(&self.admission)
        {
            registry.active.remove(&self.scan_id);
        }
        self.finished.finish();
        #[cfg(feature = "e2e")]
        let _ = self.e2e_pause.release(self.scan_id);
    }
}

struct ScanLeaseHeartbeat {
    stop: ScanHeartbeatStop,
    failure: Arc<Mutex<Option<String>>>,
    thread: Option<JoinHandle<()>>,
}

impl ScanLeaseHeartbeat {
    fn start(
        database_path: PathBuf,
        root_id: Uuid,
        scan_id: Uuid,
        cancellation: ScanCancellationToken,
        stop: ScanHeartbeatStop,
    ) -> Result<Self, String> {
        let failure = Arc::new(Mutex::new(None));
        let thread_stop = Arc::clone(&stop);
        let thread_failure = Arc::clone(&failure);
        let thread_cancellation = cancellation;
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name(format!("library-scan-heartbeat-{scan_id}"))
            .spawn(move || {
                let config = CatalogStoreConfig::local_default(database_path);
                let mut store = loop {
                    match CatalogStore::open(&config) {
                        Ok(store) => break store,
                        Err(error) if error.is_busy_or_locked() => {
                            match wait_for_heartbeat(
                                &thread_stop,
                                &thread_cancellation,
                                SCAN_HEARTBEAT_BUSY_RETRY,
                            ) {
                                Ok(false) => {}
                                Ok(true) => {
                                    let _ = ready_sender.send(Err(format!(
                                        "scan {scan_id} was cancelled while its heartbeat was starting"
                                    )));
                                    return;
                                }
                                Err(error) => {
                                    report_heartbeat_start_failure(
                                        &ready_sender,
                                        &thread_failure,
                                        &thread_cancellation,
                                        error,
                                    );
                                    return;
                                }
                            }
                        }
                        Err(error) => {
                            report_heartbeat_start_failure(
                                &ready_sender,
                                &thread_failure,
                                &thread_cancellation,
                                error.to_string(),
                            );
                            return;
                        }
                    }
                };
                loop {
                    match store.heartbeat_scan(root_id, scan_id, SCAN_LEASE_DURATION_MS) {
                        Ok(()) => break,
                        Err(error) if error.is_busy_or_locked() => {
                            match wait_for_heartbeat(
                                &thread_stop,
                                &thread_cancellation,
                                SCAN_HEARTBEAT_BUSY_RETRY,
                            ) {
                                Ok(false) => {}
                                Ok(true) => {
                                    let _ = ready_sender.send(Err(format!(
                                        "scan {scan_id} was cancelled while its heartbeat was starting"
                                    )));
                                    return;
                                }
                                Err(error) => {
                                    report_heartbeat_start_failure(
                                        &ready_sender,
                                        &thread_failure,
                                        &thread_cancellation,
                                        error,
                                    );
                                    return;
                                }
                            }
                        }
                        Err(error) => {
                            report_heartbeat_start_failure(
                                &ready_sender,
                                &thread_failure,
                                &thread_cancellation,
                                error.to_string(),
                            );
                            return;
                        }
                    }
                }
                if ready_sender.send(Ok(())).is_err() {
                    return;
                }
                let mut wait_duration = SCAN_HEARTBEAT_INTERVAL;
                loop {
                    match wait_for_heartbeat(&thread_stop, &thread_cancellation, wait_duration) {
                        Ok(false) => {}
                        Ok(true) => return,
                        Err(error) => {
                            record_heartbeat_failure(&thread_failure, &thread_cancellation, error);
                            return;
                        }
                    }
                    match store.heartbeat_scan(root_id, scan_id, SCAN_LEASE_DURATION_MS) {
                        Ok(()) => wait_duration = SCAN_HEARTBEAT_INTERVAL,
                        Err(error) if error.is_busy_or_locked() => {
                            wait_duration = SCAN_HEARTBEAT_BUSY_RETRY;
                        }
                        Err(error) => {
                            record_heartbeat_failure(
                                &thread_failure,
                                &thread_cancellation,
                                error.to_string(),
                            );
                            return;
                        }
                    }
                }
            })
            .map_err(|error| format!("failed to start library scan heartbeat: {error}"))?;
        match ready_receiver.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                failure,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                if thread.join().is_err() {
                    return Err("library scan heartbeat thread panicked during startup".to_owned());
                }
                Err(error)
            }
            Err(error) => {
                if thread.join().is_err() {
                    return Err("library scan heartbeat thread panicked during startup".to_owned());
                }
                Err(format!("library scan heartbeat failed during startup: {error}"))
            }
        }
    }

    fn ensure_healthy(&self) -> Result<(), String> {
        let failure = self
            .failure
            .lock()
            .map_err(|_| "library scan heartbeat failure lock is poisoned".to_owned())?;
        let result = failure
            .as_ref()
            .map_or_else(|| Ok(()), |error| Err(error.clone()));
        drop(failure);
        result
    }

    fn stop(&mut self) -> Result<(), String> {
        signal_heartbeat_stop(&self.stop)?;
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| "library scan heartbeat thread panicked".to_owned())?;
        }
        self.ensure_healthy()
    }
}

fn signal_heartbeat_stop(stop: &ScanHeartbeatStop) -> Result<(), String> {
    let (stopped, wake) = &**stop;
    let mut guard = stopped
        .lock()
        .map_err(|_| "library scan heartbeat lock is poisoned".to_owned())?;
    *guard = true;
    drop(guard);
    wake.notify_all();
    Ok(())
}

fn wait_for_heartbeat(
    stop: &ScanHeartbeatStop,
    cancellation: &ScanCancellationToken,
    duration: Duration,
) -> Result<bool, String> {
    if cancellation.is_cancelled() {
        return Ok(true);
    }
    let should_stop = wait_for_heartbeat_stop_signal(stop, duration)?;
    Ok(should_stop || cancellation.is_cancelled())
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "Condvar::wait_timeout consumes the first guard and returns its replacement; both exit paths drop the live guard immediately"
)]
fn wait_for_heartbeat_stop_signal(stop: &ScanHeartbeatStop, duration: Duration) -> Result<bool, String> {
    let (stopped, wake) = &**stop;
    let guard = stopped
        .lock()
        .map_err(|_| "library scan heartbeat lock is poisoned".to_owned())?;
    if *guard {
        drop(guard);
        return Ok(true);
    }
    let (wait_guard, _) = wake
        .wait_timeout(guard, duration)
        .map_err(|_| "library scan heartbeat lock is poisoned".to_owned())?;
    let should_stop = *wait_guard;
    drop(wait_guard);
    Ok(should_stop)
}

fn report_heartbeat_start_failure(
    ready: &mpsc::SyncSender<Result<(), String>>,
    failure: &Mutex<Option<String>>,
    cancellation: &ScanCancellationToken,
    message: String,
) {
    let _ = ready.send(Err(message.clone()));
    record_heartbeat_failure(failure, cancellation, message);
}

impl Drop for ScanLeaseHeartbeat {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("library scan heartbeat shutdown failed: {error}");
        }
    }
}

fn record_heartbeat_failure(
    failure: &Mutex<Option<String>>,
    cancellation: &ScanCancellationToken,
    message: String,
) {
    let _ = cancellation.cancel();
    if let Ok(mut failure) = failure.lock()
        && failure.is_none()
    {
        *failure = Some(message);
    }
}

fn resolve_scan_shutdown<T>(
    store: &CatalogStore,
    root_id: Uuid,
    scan_id: Uuid,
    scan_result: Result<T, String>,
    heartbeat_result: Result<(), String>,
) -> Result<T, String> {
    if scan_result.is_err() || heartbeat_result.is_err() {
        let _ = store.cancel_scan(root_id, scan_id);
    }
    heartbeat_result?;
    scan_result
}

#[tauri::command]
pub async fn library_scan_folder(
    app: AppHandle,
    folder_grant_id: String,
    scan_id: String,
    on_progress: Channel<ScanProgressPayload>,
) -> Result<ScanFolderResult, String> {
    crate::native_work::run(app, |app| async move {
        let state_app = app.clone();
        let state = state_app.state::<LibraryScanState>();
        let file_type_host = state_app.state::<FileTypeHostState>();
        let watch_state = state_app.state::<LibraryWatchState>();
        let scan_id =
            Uuid::parse_str(&scan_id).map_err(|error| format!("invalid scan identifier: {error}"))?;
        let folder_grant_id = Uuid::parse_str(&folder_grant_id)
            .map_err(|error| format!("invalid folder grant identifier: {error}"))?;
        scan_granted_folder(
            app,
            folder_grant_id,
            scan_id,
            None,
            on_progress,
            ScanFolderHosts {
                scans: &state,
                file_types: &file_type_host,
                watches: &watch_state,
            },
        )
        .await
        .map(|payload| payload.result)
    })
    .await
}

#[tauri::command]
pub async fn library_scan_source(
    app: AppHandle,
    payload: SourceScanRequestPayload,
    on_progress: Channel<ScanProgressPayload>,
) -> Result<SourceScanResultPayload, String> {
    crate::native_work::run(app, |app| async move {
        let state_app = app.clone();
        let state = state_app.state::<LibraryScanState>();
        let file_type_host = state_app.state::<FileTypeHostState>();
        let watch_state = state_app.state::<LibraryWatchState>();
        let source = Uuid::parse_str(&payload.root_id).map_err(|error| error.to_string())?;
        let scan = Uuid::parse_str(&payload.scan_id).map_err(|error| error.to_string())?;
        let grant = Uuid::parse_str(&payload.grant).map_err(|error| error.to_string())?;
        scan_granted_folder(
            app,
            grant,
            scan,
            Some(source),
            on_progress,
            ScanFolderHosts {
                scans: &state,
                file_types: &file_type_host,
                watches: &watch_state,
            },
        )
        .await
    })
    .await
}

struct ScanFolderHosts<'a> {
    scans: &'a LibraryScanState,
    file_types: &'a FileTypeHostState,
    watches: &'a LibraryWatchState,
}

async fn scan_granted_folder(
    app: AppHandle,
    grant_id: Uuid,
    scan_id: Uuid,
    source_id: Option<Uuid>,
    on_progress: Channel<ScanProgressPayload>,
    hosts: ScanFolderHosts<'_>,
) -> Result<SourceScanResultPayload, String> {
    let (folder, registration) = hosts.scans.register_folder_scan(scan_id, grant_id, source_id)?;
    let path = folder.path;
    let watch_path = path.clone();
    let generation_id = registration.admission.generation_id;
    let database_path = catalog_database_path(&app)?;
    let (outcome, registration, scan_permit) = {
        let scan_permit = registration.acquire_scan_permit(hosts.watches).await?;
        registration
            .run_blocking(scan_permit, move |registration| {
                run_source_scan_path(
                    &path,
                    database_path,
                    scan_id,
                    registration,
                    folder.source_id,
                    |progress, committed, recovered, completed| {
                        if registration.admission.is_valid() {
                            send_scan_progress(&on_progress, progress, committed, recovered, completed);
                        }
                    },
                )
            })
            .await?
    };
    let (result, root_id, generation) = if source_id.is_some() {
        registration.checked_outcome(outcome)?
    } else {
        outcome?
    };
    drop(scan_permit);
    let prepare_app = app.clone();
    let preparation = tokio::task::spawn_blocking(move || {
        prepare_app
            .state::<LibraryWatchState>()
            .prepare_watch(root_id, &watch_path)
    })
    .await
    .map_err(|error| format!("watcher preparation task failed: {error}"))?;
    let mut prepared = match preparation {
        Ok(watch) => Some(watch),
        Err(error) => {
            eprintln!("library watcher startup failed: {error}");
            None
        }
    };
    registration.checked_outcome(Ok(()))?;
    let (payload, retired) = registration.publish(|| {
        let retired = prepared
            .as_mut()
            .map(|watch| hosts.watches.commit_watch(app, watch))
            .transpose()?;
        let _ = hosts.file_types.notify_completed_generation(root_id, generation);
        Ok((
            SourceScanResultPayload {
                result,
                generation_id: generation_id.to_string(),
            },
            retired,
        ))
    })?;
    tokio::task::spawn_blocking(move || drop((retired, prepared)))
        .await
        .map_err(|error| format!("watcher cleanup task failed: {error}"))?;
    Ok(payload)
}

#[cfg(test)]
fn run_scan_path(
    path: &Path,
    database_path: PathBuf,
    scan_id: Uuid,
    registration: &ActiveScanRegistration,
    report_progress: impl FnMut(&ScanProgress, usize, Option<Uuid>, bool),
) -> Result<(ScanFolderResult, Uuid, Uuid), String> {
    run_source_scan_path(path, database_path, scan_id, registration, None, report_progress)
}

fn run_source_scan_path(
    path: &Path,
    database_path: PathBuf,
    scan_id: Uuid,
    registration: &ActiveScanRegistration,
    expected_root_id: Option<Uuid>,
    mut report_progress: impl FnMut(&ScanProgress, usize, Option<Uuid>, bool),
) -> Result<(ScanFolderResult, Uuid, Uuid), String> {
    let cancellation = registration.cancellation.clone();
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))
        .map_err(|error| error.to_string())?;
    // ScanSession records canonical roots; resolve aliases identically before
    // reading the preference so reopening through an OS alias keeps its scope.
    let source_path = path
        .canonicalize()
        .map_err(|_| "selected folder could not be indexed".to_owned())?;
    let depth = store
        .preferred_scan_depth_for_path(&source_path)
        .map_err(|error| error.to_string())?;
    let user_folder_options = ScanOptions {
        recursive: depth == library_scanner::ScanDepth::Recursive,
        include_hidden: false,
        max_entries: None,
    };
    let mut session =
        ScanSession::start_cancellable(&source_path, user_folder_options, scan_id, &cancellation)
            .map_err(|_| "selected folder could not be indexed".to_owned())?;
    let claim = match expected_root_id {
        Some(root_id) => {
            store.begin_source_scan_with_depth(&session.progress(), SCAN_LEASE_DURATION_MS, depth, root_id)
        }
        None => store.begin_scan_with_depth(&session.progress(), SCAN_LEASE_DURATION_MS, depth),
    }
    .map_err(|error| error.to_string())?;
    let recovered_from_scan_id = claim.recovered_scan_id;
    let root_id = claim.root_id;
    if let Err(error) = registration.bind_source(root_id) {
        let _ = store.cancel_scan(root_id, scan_id);
        return Err(error);
    }
    let mut heartbeat = match ScanLeaseHeartbeat::start(
        database_path,
        root_id,
        scan_id,
        cancellation.clone(),
        Arc::clone(&registration.heartbeat_stop),
    ) {
        Ok(heartbeat) => heartbeat,
        Err(error) => {
            let _ = store.cancel_scan(root_id, scan_id);
            return Err(error);
        }
    };
    let mut committed_count = 0_usize;
    let mut issues = Vec::new();
    report_progress(
        &durable_scan_progress(session.progress(), root_id),
        committed_count,
        recovered_from_scan_id,
        false,
    );
    let scan_result = (|| -> Result<ScanFolderResult, String> {
        while let Some(mut batch) = session
            .next_batch_cancellable(SCAN_BATCH_SIZE, &cancellation)
            .map_err(|error| error.to_string())?
        {
            batch.progress.root_id = root_id;
            for asset in &mut batch.assets {
                asset.root_id = root_id;
            }
            heartbeat.ensure_healthy()?;
            committed_count = committed_count.saturating_add(
                store
                    .apply_scan_batch(&batch, SCAN_LEASE_DURATION_MS)
                    .map_err(|error| error.to_string())?,
            );
            if issues.len() < MAX_REPORTED_SCAN_ISSUES {
                issues.extend(
                    batch
                        .issues
                        .iter()
                        .take(MAX_REPORTED_SCAN_ISSUES.saturating_sub(issues.len()))
                        .map(|issue| ScanIssuePayload {
                            path: issue_display_name(&issue.path),
                            message: "Le fichier n’a pas pu être indexé.".to_owned(),
                        }),
                );
            }
            report_progress(&batch.progress, committed_count, recovered_from_scan_id, false);
            #[cfg(feature = "e2e")]
            registration.wait_after_batch_if_armed()?;
        }
        heartbeat.stop()?;
        if !cancellation.try_begin_completion() {
            return Err(format!("scan {scan_id} was cancelled"));
        }
        let mut completion = session.finish().map_err(|error| error.to_string())?;
        completion.progress.root_id = root_id;
        let summary = store
            .complete_scan(&completion)
            .map_err(|error| error.to_string())?;
        report_progress(
            &completion.progress,
            committed_count,
            recovered_from_scan_id,
            true,
        );
        Ok(ScanFolderResult {
            scan_id: completion.progress.scan_id.to_string(),
            root_id: root_id.to_string(),
            root_path: issue_display_name(&completion.progress.root_path_display),
            discovered_count: summary.discovered_count,
            skipped_count: completion.progress.skipped_count,
            issue_count: summary.issue_count,
            removed_location_count: summary.removed_location_count,
            recovered_from_scan_id: recovered_from_scan_id.map(|id| id.to_string()),
            issues,
        })
    })();
    let heartbeat_result = heartbeat.stop();
    resolve_scan_shutdown(&store, root_id, scan_id, scan_result, heartbeat_result)
        .map(|result| (result, root_id, scan_id))
}

pub async fn rescan_watched_root(
    app: AppHandle,
    expected_root_id: Uuid,
    path: PathBuf,
    watch_task: &crate::library_watcher::WatchTask,
) -> Result<(ScanFolderResult, usize), String> {
    if expected_root_id != watch_task.lease.root_id || !watch_task.lease.is_active() {
        return Err(SOURCE_SCAN_CANCELLED.to_owned());
    }
    let watch_state = app.state::<LibraryWatchState>();
    let scan_id = Uuid::new_v4();
    let registration = app
        .state::<LibraryScanState>()
        .register_source(scan_id, Some(expected_root_id))?;
    let _watch_work = watch_task
        .lease
        .attach_scan(registration.admission.clone())
        .map_err(|_| SOURCE_SCAN_CANCELLED.to_owned())?;
    let database_path = catalog_database_path(&app)?;
    let (outcome, registration, publication_permit) = {
        let scan_permit = tokio::select! {
            biased;
            () = watch_task.cancelled() => return Err(SOURCE_SCAN_CANCELLED.to_owned()),
            permit = registration.acquire_scan_permit(&watch_state) => permit?,
        };
        registration
            .run_blocking(scan_permit, move |registration| {
                run_watched_scan_path(&path, database_path, scan_id, registration)
            })
            .await?
    };
    let (result, root_id, generation, catalog_total) = registration.checked_outcome(outcome)?;
    if root_id != expected_root_id {
        return Err(format!(
            "watched root identity changed: expected {expected_root_id}, received {root_id}"
        ));
    }
    let result = registration.publish(|| {
        watch_state.publish(watch_task, || {
            let _ = app
                .state::<FileTypeHostState>()
                .notify_completed_generation(root_id, generation);
            Ok((result, catalog_total))
        })
    });
    drop(publication_permit);
    result
}

fn run_watched_scan_path(
    path: &Path,
    database_path: PathBuf,
    scan_id: Uuid,
    registration: &ActiveScanRegistration,
) -> Result<(ScanFolderResult, Uuid, Uuid, usize), String> {
    let (result, root_id, generation) = run_source_scan_path(
        path,
        database_path.clone(),
        scan_id,
        registration,
        registration.source_id,
        |_, _, _, _| {},
    )?;
    // A direct scan only observes immediate children. Descendants indexed by a
    // previous recursive scan still belong to the catalogue total.
    let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
        .map_err(|error| error.to_string())?;
    let catalog_total = store
        .list_browse_assets(root_id, 0, 1)
        .map_err(|error| error.to_string())?
        .total;
    Ok((result, root_id, generation, catalog_total))
}

const fn durable_scan_progress(mut progress: ScanProgress, root_id: Uuid) -> ScanProgress {
    progress.root_id = root_id;
    progress
}

fn source_scan_state_payload(snapshot: &ScanAdmissionSnapshot) -> SourceScanStatePayload {
    SourceScanStatePayload {
        root_id: snapshot.source_id.map(|id| id.to_string()),
        scan_id: snapshot.scan_id.to_string(),
        generation_id: snapshot.generation_id.to_string(),
        state: match snapshot.stage {
            library_scanner::ScanAdmissionStage::Queued => "queued",
            library_scanner::ScanAdmissionStage::Running => "running",
            library_scanner::ScanAdmissionStage::Cancelling => "cancelling",
        }
        .to_owned(),
    }
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects owned State into command arguments"
)]
pub fn library_source_scan_snapshot(
    state: State<'_, LibraryScanState>,
) -> Result<Vec<SourceScanStatePayload>, String> {
    state
        .source_scan_snapshots()
        .map(|snapshots| snapshots.iter().map(source_scan_state_payload).collect())
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects owned State into command arguments"
)]
pub fn library_cancel_source_scan(
    state: State<'_, LibraryScanState>,
    root_id: Uuid,
) -> Result<SourceScanCancellationPayload, String> {
    let (snapshots, discarded_grant_count) = state.cancel_source(root_id)?;
    Ok(SourceScanCancellationPayload {
        root_id: root_id.to_string(),
        discarded_grant_count,
        requests: snapshots.iter().map(source_scan_state_payload).collect(),
    })
}

fn issue_display_name(path: &str) -> String {
    PathBuf::from(path).file_name().map_or_else(
        || "Dossier".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State and deserializes the scan identifier through owned command arguments"
)]
pub fn library_cancel_scan(state: State<'_, LibraryScanState>, scan_id: String) -> Result<bool, String> {
    let scan_id = Uuid::parse_str(&scan_id).map_err(|error| format!("invalid scan identifier: {error}"))?;
    state.cancel(scan_id)
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State and deserializes the scan identifier through owned command arguments"
)]
pub async fn library_wait_scan_idle(
    state: State<'_, LibraryScanState>,
    scan_id: String,
) -> Result<bool, String> {
    let scan_id = Uuid::parse_str(&scan_id).map_err(|error| format!("invalid scan identifier: {error}"))?;
    Ok(wait_for_scan_idle(state.finished_signal(scan_id)?, SCAN_IDLE_WAIT_TIMEOUT).await)
}

async fn wait_for_scan_idle(signal: Option<Arc<ScanFinishedSignal>>, timeout: Duration) -> bool {
    match signal {
        None => true,
        Some(signal) => tokio::time::timeout(timeout, signal.wait()).await.is_ok(),
    }
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State and deserializes owned arguments for feature-gated E2E commands"
)]
pub fn library_e2e_arm_scan_pause(state: State<'_, LibraryScanState>, scan_id: String) -> Result<(), String> {
    let scan_id = Uuid::parse_str(&scan_id).map_err(|error| format!("invalid scan identifier: {error}"))?;
    state.e2e_pause.arm(scan_id)
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State and deserializes owned arguments for feature-gated E2E commands"
)]
pub fn library_e2e_release_scan_pause(
    state: State<'_, LibraryScanState>,
    scan_id: String,
) -> Result<bool, String> {
    let scan_id = Uuid::parse_str(&scan_id).map_err(|error| format!("invalid scan identifier: {error}"))?;
    state.e2e_pause.release(scan_id)
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "feature-gated native E2E command deserializes an owned fixture path and never exists in production builds"
)]
pub fn library_e2e_grant_folder(state: State<'_, LibraryScanState>, path: String) -> Result<String, String> {
    state
        .grant_folder(PathBuf::from(path))
        .map(|grant_id| grant_id.to_string())
}

#[cfg(feature = "e2e")]
#[tauri::command]
pub async fn library_e2e_grant_suspended_folders(
    state: State<'_, LibraryScanState>,
    paths: Vec<PathBuf>,
    root_id: Option<Uuid>,
    request_id: Uuid,
) -> Result<String, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let preparation = state.begin_folder_preparation(paths.len(), root_id)?;
        state.e2e_pause.wait_if_armed(request_id)?;
        root_id
            .map_or_else(
                || state.finish_folder_batch_preparation(&preparation, &paths),
                |_| {
                    state.issue_prepared_folder(
                        &preparation,
                        paths[0].clone(),
                        probe_folder_identity(&paths[0]),
                    )
                },
            )
            .map(|id| id.to_string())
    })
    .await
    .map_err(|error| format!("suspended folder fixture failed: {error}"))?
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects feature-gated State by value"
)]
pub fn library_e2e_folder_preparation_snapshot(
    state: State<'_, LibraryScanState>,
) -> Result<Vec<(Uuid, Option<Uuid>, usize)>, String> {
    Ok(state
        .folder_grants
        .lock()
        .map_err(|_| "folder preparation lock poisoned".to_owned())?
        .preparation_snapshot())
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects feature-gated State by value"
)]
pub fn library_e2e_arm_source_availability(
    state: State<'_, LibraryScanState>,
    root_id: Uuid,
    request_id: Uuid,
) -> Result<(), String> {
    let mut active = state
        .e2e_availability
        .lock()
        .map_err(|_| "availability fixture lock poisoned".to_owned())?;
    if active.contains_key(&root_id) || active.len() >= 24 {
        return Err("availability fixture already armed or full".to_owned());
    }
    state.e2e_pause.arm(request_id)?;
    active.insert(root_id, (request_id, false));
    drop(active);
    Ok(())
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects feature-gated State by value"
)]
pub fn library_e2e_release_source_availability(
    state: State<'_, LibraryScanState>,
    root_id: Uuid,
) -> Result<bool, String> {
    let request = state
        .e2e_availability
        .lock()
        .map_err(|_| "availability fixture lock poisoned".to_owned())?
        .remove(&root_id);
    request.map_or(Ok(false), |(id, _)| state.e2e_pause.release(id))
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects feature-gated State by value"
)]
pub fn library_e2e_source_availability_snapshot(
    state: State<'_, LibraryScanState>,
) -> Result<Vec<(Uuid, Uuid, bool)>, String> {
    let active = state
        .e2e_availability
        .lock()
        .map_err(|_| "availability fixture lock poisoned".to_owned())?;
    let mut snapshot = active
        .iter()
        .map(|(root, (request, waiting))| (*root, *request, *waiting))
        .collect::<Vec<_>>();
    drop(active);
    snapshot.sort_unstable();
    Ok(snapshot)
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    reason = "Tauri E2E commands keep a Result contract; this one-shot arm cannot fail"
)]
pub fn library_e2e_arm_canvas_persist_fail(state: State<'_, LibraryScanState>) -> Result<(), String> {
    state.arm_canvas_persist_fail();
    Ok(())
}

fn send_scan_progress(
    channel: &Channel<ScanProgressPayload>,
    progress: &ScanProgress,
    committed_count: usize,
    recovered_from_scan_id: Option<Uuid>,
    completed: bool,
) {
    if let Err(error) = channel.send(ScanProgressPayload {
        scan_id: progress.scan_id.to_string(),
        root_id: progress.root_id.to_string(),
        processed_count: progress.processed_count,
        total_count: progress.total_count,
        discovered_count: progress.discovered_count,
        skipped_count: progress.skipped_count,
        issue_count: progress.issue_count,
        committed_count,
        recovered_from_scan_id: recovered_from_scan_id.map(|id| id.to_string()),
        completed,
    }) {
        eprintln!("library scan progress channel closed: {error}");
    }
}

#[tauri::command]
pub async fn library_browse_page(
    app: AppHandle,
    root_id: String,
    offset: usize,
    limit: usize,
) -> Result<BrowsePagePayload, String> {
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let root_id =
            Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let page = store
            .list_browse_assets(root_id, offset, limit.clamp(1, MAX_BROWSE_PAGE_SIZE))
            .map_err(|error| error.to_string())?;
        let page_offset = page.offset;
        Ok(BrowsePagePayload {
            root_id: page.root_id.to_string(),
            offset: page_offset,
            total: page.total,
            assets: page
                .assets
                .into_iter()
                .enumerate()
                .map(|(index, asset)| map_browse_asset(asset, page_offset.saturating_add(index)))
                .collect(),
        })
    })
    .await
    .map_err(|error| format!("browse page task failed: {error}"))?
}

#[tauri::command]
pub async fn library_browse_filtered_page(
    app: AppHandle,
    root_id: String,
    filter: BrowseClassificationFilterPayload,
    sort: Option<BrowseSortPayload>,
    folder_prefix: Option<String>,
    offset: usize,
    limit: usize,
) -> Result<BrowsePagePayload, String> {
    if let Some(rating) = filter.minimum_rating
        && !(1..=5).contains(&rating)
    {
        return Err("minimum rating must be between 1 and 5".to_owned());
    }
    validate_label(filter.label.as_deref())?;
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let root_id =
            Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let page = store
            .list_sorted_browse_assets(
                root_id,
                &BrowseClassificationFilter {
                    minimum_rating: filter.minimum_rating,
                    favorite_only: filter.favorite_only,
                    label: filter.label,
                },
                browse_sort_from_payload(sort.unwrap_or_default()),
                folder_prefix.as_deref(),
                offset,
                limit.clamp(1, MAX_BROWSE_PAGE_SIZE),
            )
            .map_err(|error| error.to_string())?;
        let page_offset = page.offset;
        Ok(BrowsePagePayload {
            root_id: page.root_id.to_string(),
            offset: page_offset,
            total: page.total,
            assets: page
                .assets
                .into_iter()
                .enumerate()
                .map(|(index, asset)| map_browse_asset(asset, page_offset.saturating_add(index)))
                .collect(),
        })
    })
    .await
    .map_err(|error| format!("filtered browse page task failed: {error}"))?
}

#[tauri::command]
pub async fn library_browse_collection_page(
    app: AppHandle,
    root_id: String,
    collection_id: String,
    filter: BrowseClassificationFilterPayload,
    sort: Option<BrowseSortPayload>,
    folder_prefix: Option<String>,
    offset: usize,
    limit: usize,
) -> Result<BrowsePagePayload, String> {
    if let Some(rating) = filter.minimum_rating
        && !(1..=5).contains(&rating)
    {
        return Err("minimum rating must be between 1 and 5".to_owned());
    }
    validate_label(filter.label.as_deref())?;
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let root_id =
            Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
        let collection_id = Uuid::parse_str(&collection_id)
            .map_err(|error| format!("invalid collection identifier: {error}"))?;
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let page = store
            .list_sorted_manual_collection_assets(
                root_id,
                collection_id,
                &BrowseClassificationFilter {
                    minimum_rating: filter.minimum_rating,
                    favorite_only: filter.favorite_only,
                    label: filter.label,
                },
                browse_sort_from_payload(sort.unwrap_or_default()),
                folder_prefix.as_deref(),
                offset,
                limit.clamp(1, MAX_BROWSE_PAGE_SIZE),
            )
            .map_err(|error| error.to_string())?;
        let page_offset = page.offset;
        Ok(BrowsePagePayload {
            root_id: page.root_id.to_string(),
            offset: page_offset,
            total: page.total,
            assets: page
                .assets
                .into_iter()
                .enumerate()
                .map(|(index, asset)| map_browse_asset(asset, page_offset.saturating_add(index)))
                .collect(),
        })
    })
    .await
    .map_err(|error| format!("collection browse page task failed: {error}"))?
}

#[tauri::command]
pub async fn library_list_browse_folders(
    app: AppHandle,
    root_id: String,
    collection_id: Option<String>,
) -> Result<Vec<BrowseFolder>, String> {
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let root_id =
            Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
        let collection_id = collection_id
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|error| format!("invalid collection identifier: {error}"))?;
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        store
            .list_browse_folders(root_id, collection_id)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| format!("browse folders task failed: {error}"))?
}

#[tauri::command]
pub async fn library_browse_locations(
    app: AppHandle,
    root_id: String,
    location_keys: Vec<String>,
) -> Result<BrowseLocationsPagePayload, String> {
    if location_keys.len() > MAX_BROWSE_LOCATION_KEYS {
        return Err(format!(
            "at most {MAX_BROWSE_LOCATION_KEYS} browse locations may be requested at once"
        ));
    }
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let root_id =
            Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
        let location_keys = location_keys
            .into_iter()
            .map(|location_key| {
                Uuid::parse_str(&location_key)
                    .map_err(|error| format!("invalid location capability: {error}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let page = store
            .list_browse_locations(root_id, &location_keys)
            .map_err(|error| error.to_string())?;
        Ok(BrowseLocationsPagePayload {
            root_id: page.root_id.to_string(),
            total: page.total,
            assets: page
                .assets
                .into_iter()
                .map(|result| map_browse_asset(result.asset, result.layout_index))
                .collect(),
        })
    })
    .await
    .map_err(|error| format!("browse locations task failed: {error}"))?
}

/// Optional navigation scope. Omitted arguments keep the historical whole-library name order.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySearchScopeArgs {
    #[serde(default)]
    filter: Option<BrowseClassificationFilterPayload>,
    #[serde(default)]
    sort: Option<BrowseSortPayload>,
    #[serde(default)]
    collection_id: Option<String>,
    #[serde(default)]
    folder_prefix: Option<String>,
}

#[tauri::command]
pub async fn library_search_assets(
    app: AppHandle,
    root_id: String,
    query: String,
    offset: usize,
    limit: usize,
    scope: Option<LibrarySearchScopeArgs>,
) -> Result<SearchBrowsePagePayload, String> {
    let scope = scope.unwrap_or_default();
    let filter = scope.filter.unwrap_or(BrowseClassificationFilterPayload {
        minimum_rating: None,
        favorite_only: false,
        label: None,
    });
    if let Some(rating) = filter.minimum_rating
        && !(1..=5).contains(&rating)
    {
        return Err("minimum rating must be between 1 and 5".to_owned());
    }
    validate_label(filter.label.as_deref())?;
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let root_id =
            Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
        let collection_id = scope
            .collection_id
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|error| format!("invalid collection identifier: {error}"))?;
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let classification = catalog_store::BrowseClassificationFilter {
            minimum_rating: filter.minimum_rating,
            favorite_only: filter.favorite_only,
            label: filter.label,
        };
        let page = store
            .search_scoped_browse_assets(
                root_id,
                &query,
                offset,
                limit.clamp(1, MAX_SEARCH_PAGE_SIZE),
                catalog_store::SearchBrowseScope {
                    collection_id,
                    filter: &classification,
                    sort: browse_sort_from_payload(scope.sort.unwrap_or_default()),
                    folder_prefix: scope.folder_prefix.as_deref(),
                },
            )
            .map_err(|error| error.to_string())?;
        Ok(SearchBrowsePagePayload {
            root_id: page.root_id.to_string(),
            query: page.query,
            offset: page.offset,
            total: page.total,
            context_total: page.context_total,
            assets: page
                .assets
                .into_iter()
                .map(|result| map_browse_asset(result.asset, result.layout_index))
                .collect(),
        })
    })
    .await
    .map_err(|error| format!("library search task failed: {error}"))?
}

#[tauri::command]
pub async fn library_update_classification(
    app: AppHandle,
    payload: AssetClassificationPayload,
) -> Result<AssetClassificationPayload, String> {
    crate::native_work::run(app, |app| async move {
        validate_label(payload.label.as_deref())?;
        let database_path = catalog_database_path(&app)?;
        tokio::task::spawn_blocking(move || {
            let asset_id = Uuid::parse_str(&payload.asset_id)
                .map_err(|error| format!("invalid asset identifier: {error}"))?;
            let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let updated = store
                .update_asset_classification(
                    asset_id,
                    payload.rating,
                    payload.favorite,
                    payload.label.as_deref(),
                    epoch_ms()?,
                )
                .map_err(|error| error.to_string())?;
            if !updated {
                return Err("asset classification target was not found".to_owned());
            }
            Ok(payload)
        })
        .await
        .map_err(|error| format!("classification update task failed: {error}"))?
    })
    .await
}

#[tauri::command]
pub async fn library_update_classifications(
    app: AppHandle,
    payload: AssetClassificationBatchPayload,
) -> Result<AssetClassificationBatchPayload, String> {
    crate::native_work::run(app, |app| async move {
        for asset in &payload.assets {
            validate_label(asset.label.as_deref())?;
        }
        let database_path = catalog_database_path(&app)?;
        tokio::task::spawn_blocking(move || {
            let updates = payload
                .assets
                .iter()
                .map(|asset| {
                    Ok(AssetClassificationUpdate {
                        asset_id: Uuid::parse_str(&asset.asset_id)
                            .map_err(|error| format!("invalid asset identifier: {error}"))?,
                        rating: asset.rating,
                        favorite: asset.favorite,
                        label: asset.label.clone(),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            store
                .update_asset_classifications(&updates, epoch_ms()?)
                .map_err(|error| error.to_string())?;
            Ok(payload)
        })
        .await
        .map_err(|error| format!("classification batch task failed: {error}"))?
    })
    .await
}

#[tauri::command]
pub async fn library_set_asset_note(
    app: AppHandle,
    payload: AssetNotePayload,
) -> Result<AssetNotePayload, String> {
    crate::native_work::run(app, |app| async move {
        let database_path = catalog_database_path(&app)?;
        tokio::task::spawn_blocking(move || {
            let asset_id = Uuid::parse_str(&payload.asset_id)
                .map_err(|error| format!("invalid asset identifier: {error}"))?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            store
                .set_asset_note(asset_id, payload.note.as_deref().unwrap_or(""))
                .map_err(|error| error.to_string())?;
            Ok(AssetNotePayload {
                asset_id: payload.asset_id,
                note: store.asset_note(asset_id).map_err(|error| error.to_string())?,
            })
        })
        .await
        .map_err(|error| format!("asset note update task failed: {error}"))?
    })
    .await
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri deserializes the asset identifier through an owned command argument"
)]
pub async fn library_read_asset_note(app: AppHandle, asset_id: String) -> Result<AssetNotePayload, String> {
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let parsed_id =
            Uuid::parse_str(&asset_id).map_err(|error| format!("invalid asset identifier: {error}"))?;
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        Ok(AssetNotePayload {
            asset_id,
            note: store.asset_note(parsed_id).map_err(|error| error.to_string())?,
        })
    })
    .await
    .map_err(|error| format!("asset note read task failed: {error}"))?
}

#[tauri::command]
pub async fn library_rotate_asset(
    app: AppHandle,
    payload: AssetRotationPayload,
) -> Result<AssetGeometryPayload, String> {
    crate::native_work::run(app, |app| async move {
        let id = Uuid::parse_str(&payload.asset_id)
            .map_err(|error| format!("invalid asset identifier: {error}"))?;
        if let Some(mut edits) = app
            .state::<crate::viewer_commands::ViewerSessionState>()
            .edit_geometry(
                &[id],
                SessionGeometryAction::Rotate(matches!(payload.direction, RotationDirection::Clockwise)),
            )?
        {
            return edits
                .pop()
                .ok_or_else(|| "missing session geometry result".to_owned());
        }
        let database_path = catalog_database_path(&app)?;
        tokio::task::spawn_blocking(move || {
            let asset_id = Uuid::parse_str(&payload.asset_id)
                .map_err(|error| format!("invalid asset identifier: {error}"))?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let clockwise = matches!(payload.direction, RotationDirection::Clockwise);
            let edit = store
                .rotate_asset(asset_id, clockwise, epoch_ms()?)
                .map_err(|error| error.to_string())?;
            Ok(AssetGeometryPayload {
                asset_id: payload.asset_id,
                quarter_turns: edit.quarter_turns,
                straighten_degrees: edit.straighten_degrees,
                geometry_revision: edit.revision,
                crop: edit.crop.map(map_crop),
            })
        })
        .await
        .map_err(|error| format!("asset rotation task failed: {error}"))?
    })
    .await
}

#[tauri::command]
pub async fn library_rotate_assets(
    app: AppHandle,
    payload: AssetRotationBatchPayload,
) -> Result<Vec<AssetGeometryPayload>, String> {
    crate::native_work::run(app, |app| async move {
        let ids = payload
            .asset_ids
            .iter()
            .map(|id| Uuid::parse_str(id).map_err(|error| format!("invalid asset identifier: {error}")))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(edits) = app
            .state::<crate::viewer_commands::ViewerSessionState>()
            .edit_geometry(
                &ids,
                SessionGeometryAction::Rotate(matches!(payload.direction, RotationDirection::Clockwise)),
            )?
        {
            return Ok(edits);
        }
        let database_path = catalog_database_path(&app)?;
        tokio::task::spawn_blocking(move || {
            let asset_ids = payload
                .asset_ids
                .iter()
                .map(|asset_id| {
                    Uuid::parse_str(asset_id).map_err(|error| format!("invalid asset identifier: {error}"))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let clockwise = matches!(payload.direction, RotationDirection::Clockwise);
            let edits = store
                .rotate_assets(&asset_ids, clockwise, epoch_ms()?)
                .map_err(|error| error.to_string())?;
            Ok(edits
                .into_iter()
                .map(|(asset_id, edit)| AssetGeometryPayload {
                    asset_id: asset_id.to_string(),
                    quarter_turns: edit.quarter_turns,
                    straighten_degrees: edit.straighten_degrees,
                    geometry_revision: edit.revision,
                    crop: edit.crop.map(map_crop),
                })
                .collect())
        })
        .await
        .map_err(|error| format!("asset rotation batch task failed: {error}"))?
    })
    .await
}

#[tauri::command]
pub async fn library_set_crop(
    app: AppHandle,
    payload: AssetCropPayload,
) -> Result<AssetGeometryPayload, String> {
    crate::native_work::run(app, |app| async move {
        let id = Uuid::parse_str(&payload.asset_id)
            .map_err(|error| format!("invalid asset identifier: {error}"))?;
        if let Some(mut edits) = app
            .state::<crate::viewer_commands::ViewerSessionState>()
            .edit_geometry(&[id], SessionGeometryAction::CropAspect(payload.aspect_ratio))?
        {
            return edits
                .pop()
                .ok_or_else(|| "missing session geometry result".to_owned());
        }
        let database_path = catalog_database_path(&app)?;
        tokio::task::spawn_blocking(move || {
            let asset_id = Uuid::parse_str(&payload.asset_id)
                .map_err(|error| format!("invalid asset identifier: {error}"))?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let edit = store
                .set_asset_crop_aspect(asset_id, payload.aspect_ratio, epoch_ms()?)
                .map_err(|error| error.to_string())?;
            Ok(AssetGeometryPayload {
                asset_id: payload.asset_id,
                quarter_turns: edit.quarter_turns,
                straighten_degrees: edit.straighten_degrees,
                geometry_revision: edit.revision,
                crop: edit.crop.map(map_crop),
            })
        })
        .await
        .map_err(|error| format!("asset crop task failed: {error}"))?
    })
    .await
}

#[tauri::command]
pub async fn library_set_geometry(
    app: AppHandle,
    payload: AssetGeometryUpdatePayload,
) -> Result<AssetGeometryPayload, String> {
    crate::native_work::run(app, |app| async move {
        let id = Uuid::parse_str(&payload.asset_id)
            .map_err(|error| format!("invalid asset identifier: {error}"))?;
        if let Some(mut edits) = app
            .state::<crate::viewer_commands::ViewerSessionState>()
            .edit_geometry(
                &[id],
                SessionGeometryAction::Set {
                    crop: payload.crop.map(try_map_crop_payload).transpose()?,
                    straighten: payload.straighten_degrees,
                },
            )?
        {
            return edits
                .pop()
                .ok_or_else(|| "missing session geometry result".to_owned());
        }
        let database_path = catalog_database_path(&app)?;
        tokio::task::spawn_blocking(move || {
            let asset_id = Uuid::parse_str(&payload.asset_id)
                .map_err(|error| format!("invalid asset identifier: {error}"))?;
            let crop = payload.crop.map(try_map_crop_payload).transpose()?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let edit = store
                .set_asset_geometry(asset_id, crop, payload.straighten_degrees, epoch_ms()?)
                .map_err(|error| error.to_string())?;
            Ok(AssetGeometryPayload {
                asset_id: payload.asset_id,
                quarter_turns: edit.quarter_turns,
                straighten_degrees: edit.straighten_degrees,
                geometry_revision: edit.revision,
                crop: edit.crop.map(map_crop),
            })
        })
        .await
        .map_err(|error| format!("asset geometry task failed: {error}"))?
    })
    .await
}

#[tauri::command]
pub async fn library_set_canvas_position(
    app: AppHandle,
    payload: CanvasPositionUpdatePayload,
) -> Result<CanvasPositionUpdatePayload, String> {
    crate::native_work::run(app, |app| async move {
        let database_path = catalog_database_path(&app)?;
        tokio::task::spawn_blocking(move || {
            let root_id = Uuid::parse_str(&payload.root_id)
                .map_err(|error| format!("invalid root identifier: {error}"))?;
            let location_key = Uuid::parse_str(&payload.location_key)
                .map_err(|error| format!("invalid location capability: {error}"))?;
            let rect = CanvasRect::new(payload.rect[0], payload.rect[1], payload.rect[2], payload.rect[3])
                .map_err(|error| error.to_string())?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let persisted = store
                .set_canvas_position(root_id, location_key, rect, epoch_ms()?)
                .map_err(|error| error.to_string())?;
            Ok(CanvasPositionUpdatePayload {
                root_id: payload.root_id,
                location_key: payload.location_key,
                rect: persisted.to_array(),
            })
        })
        .await
        .map_err(|error| format!("Canvas position task failed: {error}"))?
    })
    .await
}

#[tauri::command]
pub async fn library_set_canvas_positions(
    app: AppHandle,
    payload: CanvasPositionBatchUpdatePayload,
) -> Result<CanvasPositionBatchUpdatePayload, String> {
    crate::native_work::run(app, |app| async move {
        let state_app = app.clone();
        let state = state_app.state::<LibraryScanState>();
        if state.take_canvas_persist_fail() {
            return Err("e2e canvas persist failure".to_owned());
        }
        let database_path = catalog_database_path(&app)?;
        tokio::task::spawn_blocking(move || {
            let root_id = Uuid::parse_str(&payload.root_id)
                .map_err(|error| format!("invalid root identifier: {error}"))?;
            let positions = payload
                .positions
                .iter()
                .map(|position| {
                    let location_key = Uuid::parse_str(&position.location_key)
                        .map_err(|error| format!("invalid location capability: {error}"))?;
                    let rect = CanvasRect::new(
                        position.rect[0],
                        position.rect[1],
                        position.rect[2],
                        position.rect[3],
                    )
                    .map_err(|error| error.to_string())?;
                    Ok((location_key, rect))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let persisted = store
                .set_canvas_positions(root_id, &positions, epoch_ms()?)
                .map_err(|error| error.to_string())?;
            Ok(CanvasPositionBatchUpdatePayload {
                root_id: payload.root_id,
                positions: persisted
                    .into_iter()
                    .map(|(location_key, rect)| CanvasPositionEntryPayload {
                        location_key: location_key.to_string(),
                        rect: rect.to_array(),
                    })
                    .collect(),
            })
        })
        .await
        .map_err(|error| format!("Canvas positions task failed: {error}"))?
    })
    .await
}

pub fn catalog_database_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.try_state::<crate::catalog_migration::OwnedCatalog>()
        .map(|catalog| catalog.database_path().to_owned())
        .ok_or_else(|| "Le catalogue n’est pas disponible dans cette instance.".to_owned())
}

pub fn map_browse_asset(asset: BrowseAssetRecord, layout_index: usize) -> BrowseAssetPayload {
    BrowseAssetPayload {
        asset_id: asset.asset_id.to_string(),
        location_key: asset.location_key.to_string(),
        layout_index,
        root_id: asset.root_id.to_string(),
        relative_path: asset.relative_path,
        file_name: asset.file_name,
        media_type: asset.media_type,
        width: asset.width,
        height: asset.height,
        rating: asset.rating,
        favorite: asset.favorite,
        label: asset.label,
        missing: asset.missing,
        geometry_revision: asset.geometry_revision,
        quarter_turns: asset.quarter_turns,
        straighten_degrees: asset.straighten_degrees,
        crop: asset.crop.map(map_crop),
        preview_cache_path: asset.preview_cache_path,
        canvas_rect: asset.canvas_rect.map(CanvasRect::to_array),
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "validated normalized crop coordinates are intentionally narrowed for the f32 renderer payload"
)]
const fn map_crop(crop: atlas_geometry_core::NormalizedRect) -> NormalizedCropPayload {
    NormalizedCropPayload {
        x: crop.x as f32,
        y: crop.y as f32,
        width: crop.width as f32,
        height: crop.height as f32,
    }
}

fn try_map_crop_payload(crop: NormalizedCropPayload) -> Result<atlas_geometry_core::NormalizedRect, String> {
    atlas_geometry_core::NormalizedRect::new(
        f64::from(crop.x),
        f64::from(crop.y),
        f64::from(crop.width),
        f64::from(crop.height),
    )
    .map_err(|error| error.to_string())
}

pub const fn browse_sort_from_payload(sort: BrowseSortPayload) -> BrowseSort {
    BrowseSort {
        field: match sort.field {
            BrowseSortFieldPayload::Name => BrowseSortField::Name,
            BrowseSortFieldPayload::Modified => BrowseSortField::Modified,
            BrowseSortFieldPayload::Captured => BrowseSortField::Captured,
            BrowseSortFieldPayload::Size => BrowseSortField::Size,
            BrowseSortFieldPayload::Rating => BrowseSortField::Rating,
        },
        direction: match sort.direction {
            BrowseSortDirectionPayload::Asc => BrowseSortDirection::Asc,
            BrowseSortDirectionPayload::Desc => BrowseSortDirection::Desc,
        },
    }
}

pub fn validate_label(label: Option<&str>) -> Result<(), String> {
    match label {
        None | Some("yellow" | "red" | "blue" | "green") => Ok(()),
        Some(value) => Err(format!("unsupported asset label: {value}")),
    }
}

fn epoch_ms() -> Result<i64, String> {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?;
    i64::try_from(duration.as_millis()).map_err(|_| "system time exceeds i64 milliseconds".to_owned())
}

#[cfg(test)]
mod scan_state_tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use catalog_store::{CatalogError, CatalogStore, CatalogStoreConfig, LibraryRootSummary};
    use library_scanner::{ScanCancellationToken, ScanOptions, ScanSession};

    use super::{
        LibraryScanState, SCAN_HEARTBEAT_INTERVAL, SCAN_LEASE_DURATION_MS, ScanFinishedSignal,
        ScanLeaseHeartbeat, available_recent_library_roots, chosen_watch_roots, record_heartbeat_failure,
        resolve_scan_shutdown, select_recent_library_root, select_reopenable_recent_library_root,
        wait_for_scan_idle, write_sample_library,
    };
    #[cfg(windows)]
    use super::{SAMPLE_LIBRARY_FILES, SCAN_IDLE_WAIT_TIMEOUT};
    use uuid::Uuid;

    #[test]
    fn source_removal_retires_known_and_unbound_work_and_prevents_old_batches_from_rechoosing_it()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first");
        let other = directory.path().join("other");
        fs::create_dir(&first)?;
        fs::create_dir(&other)?;
        let state = LibraryScanState::default();
        let root = Uuid::new_v4();
        let other_root = Uuid::new_v4();
        let grant = state.grant_folder(first.clone())?;
        let (_, legacy) = state.register_folder_scan(Uuid::new_v4(), grant, None)?;
        let known = state.register_source(Uuid::new_v4(), Some(root))?;
        let unaffected = state.register_source(Uuid::new_v4(), Some(other_root))?;
        let pending = state.grant_folder_batch(&[first.clone(), other])?;
        let prepared = state.prepare_folder_batch(pending)?;
        let retirement =
            state.begin_source_removal(root, &crate::folder_admission::probe_folder_identity(&first))?;
        assert_eq!(retirement.cancelled_scan_count, 2);
        assert_eq!(retirement.discarded_grant_count, 1);
        assert!(legacy.checked_outcome(Ok(())).is_err());
        assert!(known.checked_outcome(Ok(())).is_err());
        assert!(unaffected.checked_outcome(Ok(())).is_ok());
        assert!(state.register_source(Uuid::new_v4(), Some(root)).is_err());
        assert!(state.grant_folder(first.clone()).is_err());
        let mut store = CatalogStore::open_in_memory(false)?;
        assert!(
            state
                .admit_validated_folder_batch(&mut store, &prepared, 1)
                .is_err()
        );
        assert!(store.chosen_sources()?.is_empty());
        drop(retirement);
        drop(known);
        drop(legacy);
        assert!(state.grant_source_folder(first, Some(root)).is_ok());
        drop(prepared);
        drop(unaffected);
        assert!(state.source_scan_snapshots()?.is_empty());
        Ok(())
    }

    #[test]
    fn chosen_watch_restore_is_independent_of_recents_and_preserves_disconnected_choices()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        fs::create_dir(&first)?;
        fs::create_dir(&second)?;
        let first = first.canonicalize()?;
        let second = second.canonicalize()?;
        let state = LibraryScanState::default();
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(
            directory.path().join("catalog.sqlite"),
        ))?;
        let grant = state.grant_folder_batch(&[second.clone(), first.clone()])?;
        let (batch, _) = state.admit_folder_batch(&mut store, grant, 1)?;
        assert!(store.recent_library_roots(10)?.is_empty());
        assert_eq!(
            chosen_watch_roots(&store)?,
            vec![
                (batch.source_ids[0], second.clone()),
                (batch.source_ids[1], first.clone())
            ]
        );
        fs::remove_dir(&first)?;
        assert_eq!(chosen_watch_roots(&store)?, vec![(batch.source_ids[0], second)]);
        assert_eq!(store.chosen_sources()?.len(), 2);
        Ok(())
    }

    #[test]
    fn retired_scope_preparation_cannot_issue_a_grant_or_change_the_saved_preference()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().canonicalize()?;
        let state = LibraryScanState::default();
        let mut store = CatalogStore::open_in_memory(false)?;
        let batch = state.grant_folder_batch(std::slice::from_ref(&path))?;
        let (selected, _) = state.admit_folder_batch(&mut store, batch, 1)?;
        let root = selected.source_ids[0];
        let preparation = state.begin_folder_preparation(1, Some(root))?;
        let (prepared_path, evidence) = super::prepare_source_scope_folder(&store, root)?;
        let retirement = state.begin_source_removal(root, &store.source_folder_identity(root)?)?;
        drop(retirement);
        assert!(
            super::commit_source_scope_scan(
                &store,
                &state,
                &preparation,
                root,
                atlas_app::SourceScanDepthPayload::Recursive,
                prepared_path,
                evidence
            )
            .is_err()
        );
        assert_eq!(
            store.preferred_scan_depth(root)?,
            library_scanner::ScanDepth::Direct
        );
        Ok(())
    }

    #[tokio::test]
    async fn interrupted_scan_waiter_cannot_release_the_running_scanners_permit()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source");
        let database = directory.path().join("catalog.sqlite3");
        write_sample_library(&source)?;
        let state = LibraryScanState::default();
        let watches = crate::library_watcher::LibraryWatchState::default();
        let scan_id = Uuid::new_v4();
        let registration = state.register(scan_id)?;
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let caller = {
            let permit = registration.acquire_scan_permit(&watches).await?;
            tokio::spawn(registration.run_blocking(permit, move |registration| {
                let _ = started_tx.send(());
                release_rx
                    .blocking_recv()
                    .map_err(|_| "scan release unavailable")?;
                let result = super::run_scan_path(&source, database, scan_id, registration, |_, _, _, _| {});
                let _ = result_tx.send(result.map(|(result, _, _)| result.discovered_count));
                Ok(())
            }))
        };
        tokio::time::timeout(Duration::from_secs(2), started_rx).await??;
        caller.abort();
        assert!(caller.await.is_err_and(|e| e.is_cancelled()));
        let held = watches.shared_scan_gate().try_lock_owned().is_err();
        let still_registered = state.source_scan_snapshots()?.len();
        let _ = release_tx.send(());
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(5), result_rx).await???,
            3
        );
        let _permit = tokio::time::timeout(Duration::from_secs(2), watches.acquire_scan_permit()).await?;
        assert!(held, "rename and trash must not overlap a still running scan");
        assert_eq!(still_registered, 1);
        assert!(state.source_scan_snapshots()?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn cancelling_a_queued_source_finishes_before_the_catalogue_permit_is_released()
    -> Result<(), String> {
        let state = Arc::new(LibraryScanState::default());
        let watches = Arc::new(crate::library_watcher::LibraryWatchState::default());
        let permit = watches.acquire_scan_permit().await;
        let first_root = Uuid::new_v4();
        let second_root = Uuid::new_v4();
        let first = state.register_source(Uuid::new_v4(), Some(first_root))?;
        let second = state.register_source(Uuid::new_v4(), Some(second_root))?;
        let first_watches = Arc::clone(&watches);
        let first_task =
            tokio::spawn(async move { first.acquire_scan_permit(&first_watches).await.map(|_| ()) });
        let second_watches = Arc::clone(&watches);
        let second_task = tokio::spawn(async move {
            let _permit = second.acquire_scan_permit(&second_watches).await?;
            second.publish(|| Ok(second.admission.generation_id))
        });
        tokio::task::yield_now().await;
        let (cancelled, discarded) = state.cancel_source(first_root)?;
        assert_eq!(cancelled.len(), 1);
        assert_eq!(discarded, 0);
        let outcome = tokio::time::timeout(Duration::from_millis(500), first_task)
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
        assert_eq!(outcome, Err(super::SOURCE_SCAN_CANCELLED.to_owned()));
        assert!(!second_task.is_finished());
        let snapshots = state.source_scan_snapshots()?;
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].source_id, Some(second_root));
        let generation = snapshots[0].generation_id;
        drop(permit);
        assert_eq!(second_task.await.map_err(|error| error.to_string())??, generation);
        assert!(state.source_scan_snapshots()?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn cancellation_before_wait_registration_and_after_scanner_completion_blocks_publication()
    -> Result<(), String> {
        let state = LibraryScanState::default();
        let root = Uuid::new_v4();
        let watches = crate::library_watcher::LibraryWatchState::default();
        let permit = watches.acquire_scan_permit().await;
        let queued = state.register_source(Uuid::new_v4(), Some(root))?;
        state.cancel_source(root)?;
        assert!(
            tokio::time::timeout(Duration::from_millis(500), queued.acquire_scan_permit(&watches))
                .await
                .map_err(|error| error.to_string())?
                .is_err()
        );
        drop(queued);
        drop(permit);
        let completed = state.register_source(Uuid::new_v4(), Some(root))?;
        assert!(completed.cancellation.try_begin_completion());
        state.cancel_source(root)?;
        let published = AtomicBool::new(false);
        assert_eq!(
            completed.checked_outcome::<()>(Err("scanner cancelled".to_owned())),
            Err(super::SOURCE_SCAN_CANCELLED.to_owned())
        );
        assert!(
            completed
                .publish(|| {
                    published.store(true, Ordering::Release);
                    Ok(())
                })
                .is_err()
        );
        assert!(!published.load(Ordering::Acquire));
        Ok(())
    }

    #[test]
    fn source_cancellation_revokes_only_its_unused_bound_grants_and_preserves_other_admission()
    -> Result<(), String> {
        let state = LibraryScanState::default();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let revoked = state.grant_source_folder(std::env::temp_dir(), Some(first))?;
        let retained = state.grant_source_folder(std::env::temp_dir(), Some(second))?;
        let (requests, discarded) = state.cancel_source(first)?;
        assert!(requests.is_empty());
        assert_eq!(discarded, 1);
        assert!(
            state
                .register_folder_scan(Uuid::new_v4(), revoked, Some(first))
                .is_err()
        );
        let (_, registration) = state.register_folder_scan(Uuid::new_v4(), retained, Some(second))?;
        assert!(registration.admission.is_valid());
        assert_eq!(state.source_scan_snapshots()?[0].source_id, Some(second));
        drop(registration);
        let wrong = state.grant_source_folder(std::env::temp_dir(), Some(first))?;
        assert!(
            state
                .register_folder_scan(Uuid::new_v4(), wrong, Some(second))
                .is_err()
        );
        assert!(state.source_scan_snapshots()?.is_empty());
        Ok(())
    }

    #[test]
    fn source_scope_grants_are_private_single_use_and_do_not_scan_implicitly()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let root_id = Uuid::new_v4();
        let store = CatalogStore::open_in_memory(false)?;
        let state = LibraryScanState::default();
        let source = catalog_store::RootRecord {
            id: root_id,
            path: directory.path().to_path_buf(),
            volume_id: None,
            created_at: 1,
        };
        store.upsert_root(&source)?;
        let grant = super::prepare_source_scope_scan(
            &store,
            &state,
            root_id,
            atlas_app::SourceScanDepthPayload::Recursive,
        )?;
        let token = Uuid::parse_str(&grant.folder_grant_id)?;
        assert_eq!(state.take_folder_grant(token)?, source.path);
        assert!(state.take_folder_grant(token).is_err());
        assert_eq!(
            store.preferred_scan_depth(root_id)?,
            library_scanner::ScanDepth::Recursive
        );
        assert!(store.recent_library_roots(24)?.is_empty());
        assert!(
            super::prepare_source_scope_scan(
                &store,
                &state,
                Uuid::new_v4(),
                atlas_app::SourceScanDepthPayload::Direct
            )
            .is_err()
        );
        fs::remove_dir(directory.path())?;
        assert!(
            super::prepare_source_scope_scan(
                &store,
                &state,
                root_id,
                atlas_app::SourceScanDepthPayload::Direct
            )
            .is_err()
        );
        assert_eq!(
            store.preferred_scan_depth(root_id)?,
            library_scanner::ScanDepth::Recursive
        );
        Ok(())
    }

    #[test]
    fn source_scan_uses_persisted_depth_and_preserves_out_of_scope_descendants()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source");
        let database = directory.path().join("catalog.sqlite3");
        let config = CatalogStoreConfig::local_default(database.clone());
        write_sample_library(&source)?;
        write_sample_library(&source.join("nested"))?;
        let state = LibraryScanState::default();
        let scan = |state: &LibraryScanState| -> Result<_, String> {
            let scan_id = Uuid::new_v4();
            let registration = state.register(scan_id)?;
            super::run_scan_path(&source, database.clone(), scan_id, &registration, |_, _, _, _| {})
        };

        let (initial, root_id, _) = scan(&state)?;
        assert_eq!(initial.discovered_count, 3);
        let store = CatalogStore::open(&config)?;
        store.set_preferred_scan_depth(root_id, library_scanner::ScanDepth::Recursive)?;
        // Selecting a scope is not itself a reconciliation or catalogue mutation.
        assert_eq!(store.list_browse_assets(root_id, 0, 20)?.total, 3);
        drop(store);
        let (recursive, recursive_root, _) = scan(&state)?;
        assert_eq!(recursive_root, root_id);
        assert_eq!(recursive.discovered_count, 6);
        let mut store = CatalogStore::open(&config)?;
        let page = store.list_browse_assets(root_id, 0, 20)?;
        let nested = page
            .assets
            .iter()
            .find(|asset| asset.relative_path.starts_with("nested/"))
            .ok_or("recursive source omitted nested images")?;
        let nested_id = nested.asset_id;
        store.set_asset_note(nested_id, "Keep across scope changes")?;
        store.set_preferred_scan_depth(root_id, library_scanner::ScanDepth::Direct)?;
        assert_eq!(store.list_browse_assets(root_id, 0, 20)?.total, 6);
        drop(store);
        fs::remove_file(source.join("03-grid.png"))?;
        // An inaccessible/missing descendant is outside a direct scan's authority.
        fs::remove_file(source.join("nested/03-grid.png"))?;
        let watch_scan_id = Uuid::new_v4();
        let watch_registration = state.register(watch_scan_id)?;
        let (direct, direct_root, _, catalog_total) =
            super::run_watched_scan_path(&source, database, watch_scan_id, &watch_registration)?;
        assert_eq!(direct_root, root_id);
        assert_eq!(direct.discovered_count, 2);
        assert_eq!(catalog_total, 5);
        let reopened = CatalogStore::open(&config)?;
        let after = reopened.list_browse_assets(root_id, 0, 20)?;
        assert_eq!(after.total, 5);
        assert_eq!(
            after
                .assets
                .iter()
                .filter(|asset| asset.relative_path.starts_with("nested/") && !asset.missing)
                .count(),
            3
        );
        assert_eq!(
            reopened.asset_note(nested_id)?.as_deref(),
            Some("Keep across scope changes")
        );
        assert_eq!(
            reopened.preferred_scan_depth(root_id)?,
            library_scanner::ScanDepth::Direct
        );
        reopened.quick_check()?;
        Ok(())
    }

    #[test]
    fn active_scan_registration_is_cancellable_and_released_on_drop() -> Result<(), String> {
        let state = LibraryScanState::default();
        let scan_id = Uuid::new_v4();
        let registration = state.register(scan_id)?;
        assert!(state.register(scan_id).is_err());
        assert!(state.cancel(scan_id)?);
        assert!(registration.cancellation.is_cancelled());
        assert!(
            *registration
                .heartbeat_stop
                .0
                .lock()
                .map_err(|_| "heartbeat stop lock is poisoned")?
        );

        drop(registration);
        assert!(state.cancel(scan_id)?);
        assert!(state.register(scan_id).is_err());
        Ok(())
    }

    #[test]
    fn canvas_persist_failure_is_consumed_once() {
        let state = LibraryScanState::default();
        assert!(!state.take_canvas_persist_fail());
        state.arm_canvas_persist_fail();
        assert!(state.take_canvas_persist_fail());
        assert!(!state.take_canvas_persist_fail());
    }

    #[test]
    fn folder_grants_are_opaque_and_single_use() -> Result<(), String> {
        let state = LibraryScanState::default();
        let selected = PathBuf::from("/private/library");
        let grant_id = state.grant_folder(selected.clone())?;
        assert_eq!(state.take_folder_grant(grant_id)?, selected);
        assert!(state.take_folder_grant(grant_id).is_err());
        Ok(())
    }

    #[test]
    fn sample_library_writes_the_bundled_pngs_once() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|error| error.to_string())?;
        write_sample_library(root.path())?;
        write_sample_library(root.path())?;
        let mut names = fs::read_dir(root.path())
            .map_err(|error| error.to_string())?
            .map(|entry| entry.map(|item| item.file_name().to_string_lossy().into_owned()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        names.sort();
        assert_eq!(names, ["01-horizon.png", "02-portrait.png", "03-grid.png"]);
        Ok(())
    }

    #[test]
    fn recent_library_selection_accepts_only_a_listed_opaque_root() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        fs::create_dir(&first).map_err(|error| error.to_string())?;
        fs::create_dir(&second).map_err(|error| error.to_string())?;
        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let roots = vec![
            LibraryRootSummary {
                id: first_id,
                path: first,
                total: 2,
            },
            LibraryRootSummary {
                id: second_id,
                path: second,
                total: 3,
            },
        ];

        assert_eq!(select_recent_library_root(roots.clone(), second_id)?, roots[1]);
        assert!(select_recent_library_root(roots, Uuid::new_v4()).is_err());
        Ok(())
    }

    #[test]
    fn recent_library_selection_rejects_a_missing_listed_root() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let root_id = Uuid::new_v4();
        let roots = vec![LibraryRootSummary {
            id: root_id,
            path: directory.path().join("missing"),
            total: 2,
        }];

        assert!(select_recent_library_root(roots, root_id).is_err());
        Ok(())
    }

    #[test]
    fn last_library_restore_skips_a_missing_recent_root() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let available = directory.path().join("available");
        fs::create_dir(&available).map_err(|error| error.to_string())?;
        let available_id = Uuid::new_v4();
        let roots = vec![
            LibraryRootSummary {
                id: Uuid::new_v4(),
                path: directory.path().join("missing"),
                total: 3,
            },
            LibraryRootSummary {
                id: available_id,
                path: available,
                total: 2,
            },
        ];

        let selected = select_reopenable_recent_library_root(roots)
            .ok_or_else(|| "an available recent library should be restored".to_owned())?;
        assert_eq!(selected.id, available_id);
        Ok(())
    }

    #[test]
    fn recent_library_list_hides_missing_roots_without_reordering_available_ones() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        fs::create_dir(&first).map_err(|error| error.to_string())?;
        fs::create_dir(&second).map_err(|error| error.to_string())?;
        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let roots = vec![
            LibraryRootSummary {
                id: Uuid::new_v4(),
                path: directory.path().join("missing"),
                total: 3,
            },
            LibraryRootSummary {
                id: first_id,
                path: first,
                total: 2,
            },
            LibraryRootSummary {
                id: second_id,
                path: second,
                total: 1,
            },
        ];

        let available = available_recent_library_roots(roots, 2);
        assert_eq!(
            available.iter().map(|root| root.id).collect::<Vec<_>>(),
            [first_id, second_id]
        );
        Ok(())
    }

    #[test]
    fn completion_fences_late_cancellation() -> Result<(), String> {
        let state = LibraryScanState::default();
        let scan_id = Uuid::new_v4();
        let registration = state.register(scan_id)?;
        assert!(registration.cancellation.try_begin_completion());
        assert!(!state.cancel(scan_id)?);
        Ok(())
    }

    #[tokio::test]
    async fn finished_signal_is_terminal_and_releases_every_waiter() -> Result<(), String> {
        let state = LibraryScanState::default();
        let scan_id = Uuid::new_v4();
        let registration = state.register(scan_id)?;
        let first = state
            .finished_signal(scan_id)?
            .ok_or_else(|| "missing first finished signal".to_owned())?;
        let second = state
            .finished_signal(scan_id)?
            .ok_or_else(|| "missing second finished signal".to_owned())?;

        drop(registration);
        tokio::join!(first.wait(), second.wait());
        Ok(())
    }

    #[tokio::test]
    async fn idle_wait_is_bounded_and_distinguishes_abandoned_ownership() {
        assert!(wait_for_scan_idle(None, std::time::Duration::ZERO).await);

        let finished = std::sync::Arc::new(ScanFinishedSignal::default());
        finished.finish();
        assert!(wait_for_scan_idle(Some(std::sync::Arc::clone(&finished)), std::time::Duration::ZERO).await);

        let blocked = std::sync::Arc::new(ScanFinishedSignal::default());
        assert!(!wait_for_scan_idle(Some(blocked), std::time::Duration::ZERO).await);
    }

    #[tokio::test]
    async fn cancelled_old_registration_stops_its_heartbeat_and_releases_a_new_scan_id() -> Result<(), String>
    {
        let state = LibraryScanState::default();
        let old_scan_id = Uuid::new_v4();
        let new_scan_id = Uuid::new_v4();
        let old = state.register(old_scan_id)?;
        let old_finished = state
            .finished_signal(old_scan_id)?
            .ok_or_else(|| "missing old scan registration".to_owned())?;

        assert!(state.cancel(old_scan_id)?);
        assert!(old.cancellation.is_cancelled());
        assert!(
            *old.heartbeat_stop
                .0
                .lock()
                .map_err(|_| "heartbeat stop lock is poisoned")?
        );
        assert!(state.finished_signal(old_scan_id)?.is_some());
        assert!(!wait_for_scan_idle(Some(Arc::clone(&old_finished)), std::time::Duration::ZERO).await);

        let new = state.register(new_scan_id)?;
        assert!(state.finished_signal(new_scan_id)?.is_some());

        drop(old);
        assert!(wait_for_scan_idle(Some(old_finished), std::time::Duration::ZERO).await);
        drop(new);
        assert!(wait_for_scan_idle(state.finished_signal(new_scan_id)?, std::time::Duration::ZERO).await);
        Ok(())
    }

    #[test]
    fn heartbeat_failure_cancels_the_scanner_and_preserves_the_cause() -> Result<(), String> {
        let cancellation = ScanCancellationToken::default();
        let failure = Mutex::new(None);

        record_heartbeat_failure(&failure, &cancellation, "lease heartbeat lost".to_owned());

        assert!(cancellation.is_cancelled());
        assert_eq!(
            failure
                .lock()
                .map_err(|_| "heartbeat failure lock is poisoned")?
                .as_deref(),
            Some("lease heartbeat lost")
        );
        Ok(())
    }

    #[test]
    fn heartbeat_failure_releases_the_lease_and_wins_over_scanner_cancellation() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let session = ScanSession::start(directory.path(), ScanOptions::default())
            .map_err(|error| error.to_string())?;
        let root_id = session.progress().root_id;
        let scan_id = session.progress().scan_id;
        let mut store = CatalogStore::open_in_memory(false).map_err(|error| error.to_string())?;
        store
            .begin_scan(&session.progress(), SCAN_LEASE_DURATION_MS)
            .map_err(|error| error.to_string())?;

        let result = resolve_scan_shutdown::<()>(
            &store,
            root_id,
            scan_id,
            Err("scanner cancelled".to_owned()),
            Err("heartbeat database failure".to_owned()),
        );

        assert_eq!(result, Err("heartbeat database failure".to_owned()));
        assert!(
            !store
                .cancel_scan(root_id, scan_id)
                .map_err(|error| error.to_string())?
        );
        Ok(())
    }

    #[test]
    fn scan_heartbeat_extends_the_lease_without_a_scan_batch() -> Result<(), String> {
        let library = tempfile::tempdir().map_err(|error| error.to_string())?;
        let session =
            ScanSession::start(library.path(), ScanOptions::default()).map_err(|error| error.to_string())?;
        let catalog_root = tempfile::tempdir().map_err(|error| error.to_string())?;
        let database_path = catalog_root.path().join("catalog.sqlite3");
        let config = CatalogStoreConfig::local_default(database_path.clone());
        let mut owner = CatalogStore::open(&config).map_err(|error| error.to_string())?;
        let claim = owner
            .begin_scan(&session.progress(), 20_000)
            .map_err(|error| error.to_string())?;

        let state = LibraryScanState::default();
        let registration = state.register(session.progress().scan_id)?;
        let mut heartbeat = ScanLeaseHeartbeat::start(
            database_path.clone(),
            claim.root_id,
            session.progress().scan_id,
            registration.cancellation.clone(),
            Arc::clone(&registration.heartbeat_stop),
        )?;
        let observer = rusqlite::Connection::open(&database_path).map_err(|error| error.to_string())?;
        let (lease_expires_at, observed_at): (i64, i64) = observer
            .query_row(
                "SELECT lease_expires_at, CAST(unixepoch('subsec') * 1000 AS INTEGER)
                 FROM active_root_scans WHERE root_id = ?1",
                [claim.root_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|error| error.to_string())?;
        assert!(
            lease_expires_at - observed_at >= SCAN_LEASE_DURATION_MS - 5_000,
            "heartbeat startup must extend the lease to the production duration before it reports ready"
        );
        let contender_session =
            ScanSession::start(library.path(), ScanOptions::default()).map_err(|error| error.to_string())?;
        let mut contender = CatalogStore::open(&config).map_err(|error| error.to_string())?;
        assert!(matches!(
            contender.begin_scan(&contender_session.progress(), SCAN_LEASE_DURATION_MS),
            Err(CatalogError::ScanAlreadyRunning { scan_id, .. })
                if scan_id == session.progress().scan_id
        ));

        heartbeat.stop()?;
        drop(registration);
        Ok(())
    }

    #[test]
    fn scan_heartbeat_cancel_wakes_the_interval_wait() -> Result<(), String> {
        use std::time::{Duration, Instant};

        let library = tempfile::tempdir().map_err(|error| error.to_string())?;
        let session =
            ScanSession::start(library.path(), ScanOptions::default()).map_err(|error| error.to_string())?;
        let catalog_root = tempfile::tempdir().map_err(|error| error.to_string())?;
        let database_path = catalog_root.path().join("catalog.sqlite3");
        let config = CatalogStoreConfig::local_default(database_path.clone());
        let mut owner = CatalogStore::open(&config).map_err(|error| error.to_string())?;
        let claim = owner
            .begin_scan(&session.progress(), SCAN_LEASE_DURATION_MS)
            .map_err(|error| error.to_string())?;

        let state = LibraryScanState::default();
        let registration = state.register(session.progress().scan_id)?;
        let mut heartbeat = ScanLeaseHeartbeat::start(
            database_path,
            claim.root_id,
            session.progress().scan_id,
            registration.cancellation.clone(),
            Arc::clone(&registration.heartbeat_stop),
        )?;

        let started = Instant::now();
        assert!(state.cancel(session.progress().scan_id)?);
        heartbeat.stop()?;
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "cancel must wake the {}s heartbeat wait instead of finishing the interval",
            SCAN_HEARTBEAT_INTERVAL.as_secs()
        );
        drop(registration);
        Ok(())
    }

    #[test]
    fn scan_heartbeat_retries_busy_startup_without_cancelling() -> Result<(), String> {
        use std::thread;
        use std::time::Duration;

        let library = tempfile::tempdir().map_err(|error| error.to_string())?;
        let session =
            ScanSession::start(library.path(), ScanOptions::default()).map_err(|error| error.to_string())?;
        let catalog_root = tempfile::tempdir().map_err(|error| error.to_string())?;
        let database_path = catalog_root.path().join("catalog.sqlite3");
        let config = CatalogStoreConfig::local_default(database_path.clone());
        let mut owner = CatalogStore::open(&config).map_err(|error| error.to_string())?;
        let claim = owner
            .begin_scan(&session.progress(), SCAN_LEASE_DURATION_MS)
            .map_err(|error| error.to_string())?;

        let blocker = rusqlite::Connection::open(&database_path).map_err(|error| error.to_string())?;
        blocker
            .busy_timeout(Duration::ZERO)
            .map_err(|error| error.to_string())?;
        blocker
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|error| error.to_string())?;

        let state = LibraryScanState::default();
        let registration = state.register(session.progress().scan_id)?;
        let cancellation = registration.cancellation.clone();
        let heartbeat_stop = Arc::clone(&registration.heartbeat_stop);
        let root_id = claim.root_id;
        let scan_id = session.progress().scan_id;
        let starter = thread::spawn(move || {
            ScanLeaseHeartbeat::start(database_path, root_id, scan_id, cancellation, heartbeat_stop)
        });

        thread::sleep(Duration::from_secs(4));
        assert!(
            !starter.is_finished(),
            "heartbeat startup must still be waiting on the contended SQLite writer"
        );
        thread::sleep(Duration::from_millis(1_500));
        blocker
            .execute_batch("COMMIT")
            .map_err(|error| error.to_string())?;

        let mut heartbeat = starter
            .join()
            .map_err(|_| "heartbeat start thread panicked".to_owned())??;
        assert!(
            !registration.cancellation.is_cancelled(),
            "a healthy writer must not be cancelled because heartbeat hit SQLITE_BUSY"
        );
        heartbeat.ensure_healthy()?;
        heartbeat.stop()?;
        drop(registration);
        drop(owner);
        Ok(())
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn blocked_ntfs_open_abandon_ack_is_bounded_and_allows_takeover() -> Result<(), String> {
        use std::thread;
        use std::time::{Duration, Instant};

        let library = tempfile::tempdir().map_err(|error| error.to_string())?;
        write_sample_library(library.path())?;
        let mut session =
            ScanSession::start(library.path(), ScanOptions::default()).map_err(|error| error.to_string())?;
        let scan_id = session.progress().scan_id;
        let takeover_id = Uuid::new_v4();
        let takeover_session =
            ScanSession::start_with_id(library.path(), ScanOptions::default(), takeover_id)
                .map_err(|error| error.to_string())?;
        let oplocks = hold_batch_oplocks_on_sample_library(library.path())?;

        let catalog_root = tempfile::tempdir().map_err(|error| error.to_string())?;
        let config = CatalogStoreConfig::local_default(catalog_root.path().join("catalog.sqlite3"));
        let mut owner = CatalogStore::open(&config).map_err(|error| error.to_string())?;
        let claim = owner
            .begin_scan(&session.progress(), 400)
            .map_err(|error| error.to_string())?;

        let state = LibraryScanState::default();
        let registration = state.register(scan_id)?;
        let cancellation = registration.cancellation.clone();
        let (started_sender, started_receiver) = std::sync::mpsc::sync_channel(1);
        let scanner = thread::spawn(move || {
            let _ = started_sender.send(());
            session.next_batch_cancellable(256, &cancellation)
        });
        started_receiver.recv().map_err(|error| error.to_string())?;
        let blocked_deadline = Instant::now() + Duration::from_secs(1);
        while !scanner.is_finished() && Instant::now() < blocked_deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !scanner.is_finished(),
            "NTFS batch oplock must keep CreateFile blocked inside the scanner"
        );

        let ack_started = Instant::now();
        assert!(state.cancel(scan_id)?);
        assert!(
            *registration
                .heartbeat_stop
                .0
                .lock()
                .map_err(|_| "heartbeat stop lock is poisoned")?
        );
        let idle = wait_for_scan_idle(state.finished_signal(scan_id)?, SCAN_IDLE_WAIT_TIMEOUT).await;
        assert!(
            !idle,
            "idle ack must return false while file I/O is still blocked"
        );
        assert!(
            ack_started.elapsed() < SCAN_IDLE_WAIT_TIMEOUT + Duration::from_millis(250),
            "idle ack must stay bounded while the scanner is stuck in NTFS I/O"
        );

        thread::sleep(Duration::from_millis(500));
        let mut contender = CatalogStore::open(&config).map_err(|error| error.to_string())?;
        let recovered = contender
            .begin_scan(&takeover_session.progress(), SCAN_LEASE_DURATION_MS)
            .map_err(|error| error.to_string())?;
        assert_eq!(recovered.recovered_scan_id, Some(scan_id));
        assert_eq!(recovered.root_id, claim.root_id);

        drop(oplocks);
        let scanner_batch = scanner
            .join()
            .map_err(|_| "blocked scanner thread panicked".to_owned())?;
        drop(registration);
        if let Ok(Some(batch)) = scanner_batch {
            assert!(matches!(
                owner.apply_scan_batch(&batch, SCAN_LEASE_DURATION_MS),
                Err(CatalogError::ScanLeaseLost { scan_id: lost, .. }) if lost == scan_id
            ));
        }
        Ok(())
    }

    #[cfg(windows)]
    fn hold_batch_oplocks_on_sample_library(root: &std::path::Path) -> Result<Vec<HeldBatchOplock>, String> {
        SAMPLE_LIBRARY_FILES
            .iter()
            .map(|(name, _)| hold_batch_oplock(&root.join(name)))
            .collect()
    }

    #[cfg(windows)]
    struct HeldBatchOplock {
        file: Option<std::fs::File>,
        _overlapped: Box<windows_sys::Win32::System::IO::OVERLAPPED>,
        event: windows_sys::Win32::Foundation::HANDLE,
    }

    #[cfg(windows)]
    #[allow(
        unsafe_code,
        reason = "closing the oplock event HANDLE is required after the overlapped file is dropped"
    )]
    impl Drop for HeldBatchOplock {
        fn drop(&mut self) {
            self.file.take();
            let _ = unsafe { windows_sys::Win32::Foundation::CloseHandle(self.event) };
        }
    }

    #[cfg(windows)]
    #[allow(
        unsafe_code,
        reason = "NTFS batch oplocks are the supported way to keep a later CreateFile blocked until this holder closes"
    )]
    fn hold_batch_oplock(path: &std::path::Path) -> Result<HeldBatchOplock, String> {
        use std::fs::OpenOptions;
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, HANDLE};
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OVERLAPPED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        use windows_sys::Win32::System::IO::{DeviceIoControl, OVERLAPPED};
        use windows_sys::Win32::System::Ioctl::FSCTL_REQUEST_BATCH_OPLOCK;
        use windows_sys::Win32::System::Threading::CreateEventW;

        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            .open(path)
            .map_err(|error| format!("failed to open {path:?} for a batch oplock: {error}"))?;
        let event: HANDLE = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            return Err(format!(
                "failed to create the oplock event for {path:?}: {}",
                std::io::Error::last_os_error()
            ));
        }
        let mut overlapped = Box::new(OVERLAPPED {
            hEvent: event,
            ..OVERLAPPED::default()
        });
        let mut bytes_returned = 0_u32;
        let granted = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                FSCTL_REQUEST_BATCH_OPLOCK,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &raw mut bytes_returned,
                &raw mut *overlapped,
            )
        };
        if granted != 0 {
            let _ = unsafe { CloseHandle(event) };
            return Err(format!(
                "NTFS batch oplock for {path:?} completed synchronously instead of pending"
            ));
        }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_IO_PENDING.cast_signed()) {
            let _ = unsafe { CloseHandle(event) };
            return Err(format!("NTFS batch oplock for {path:?} was not granted: {error}"));
        }
        Ok(HeldBatchOplock {
            file: Some(file),
            _overlapped: overlapped,
            event,
        })
    }
}
