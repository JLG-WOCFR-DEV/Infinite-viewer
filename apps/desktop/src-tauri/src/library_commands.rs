#[cfg(feature = "e2e")]
use std::collections::HashSet;
use std::collections::{HashMap, VecDeque};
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
    SearchBrowsePagePayload,
};
use catalog_store::{
    AssetClassificationUpdate, BrowseAssetRecord, BrowseClassificationFilter, BrowseFolder, BrowseSort,
    BrowseSortDirection, BrowseSortField, CanvasRect, CatalogStore, CatalogStoreConfig, LibraryRootSummary,
};
use library_scanner::{ScanCancellationToken, ScanOptions, ScanProgress, ScanSession};
use tauri::{AppHandle, Manager, State, ipc::Channel};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::app_paths::app_data_directory;
use crate::file_type_host::FileTypeHostState;
use crate::library_watcher::LibraryWatchState;

const MAX_BROWSE_PAGE_SIZE: usize = 5_000;
const MAX_BROWSE_LOCATION_KEYS: usize = 10_000;
const MAX_SEARCH_PAGE_SIZE: usize = 100;
const MAX_REPORTED_SCAN_ISSUES: usize = 100;
const SCAN_BATCH_SIZE: usize = 256;
const SCAN_LEASE_DURATION_MS: i64 = 30_000;
const SCAN_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(10);
const SCAN_HEARTBEAT_BUSY_RETRY: Duration = Duration::from_millis(250);
const SCAN_IDLE_WAIT_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_PRE_CANCELLED_SCANS: usize = 1_024;
const MAX_FOLDER_GRANTS: usize = 1_024;
const MAX_RECENT_LIBRARIES: usize = 24;
pub const LIBRARY_FOLDER_GRANTED_EVENT: &str = "library://folder-granted";
pub const LIBRARY_FOLDER_REJECTED_EVENT: &str = "library://folder-rejected";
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DroppedFolderError {
    FolderRequired,
    SingleFolderRequired,
}

impl DroppedFolderError {
    #[must_use]
    pub const fn as_code(self) -> &'static str {
        match self {
            Self::FolderRequired => "folderRequired",
            Self::SingleFolderRequired => "singleFolderRequired",
        }
    }
}

pub fn select_dropped_folder(paths: &[PathBuf]) -> Result<PathBuf, DroppedFolderError> {
    if paths.iter().any(|path| !path.is_dir()) {
        return Err(DroppedFolderError::FolderRequired);
    }
    match paths {
        [folder] => Ok(folder.clone()),
        [] => Err(DroppedFolderError::FolderRequired),
        _ => Err(DroppedFolderError::SingleFolderRequired),
    }
}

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
    folder_grants: Arc<Mutex<HashMap<Uuid, PathBuf>>>,
    #[cfg(feature = "e2e")]
    e2e_pause: E2eScanPause,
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
    active: HashMap<Uuid, ActiveScanEntry>,
    pre_cancelled: VecDeque<Uuid>,
}

#[derive(Debug, Clone)]
struct ActiveScanEntry {
    cancellation: ScanCancellationToken,
    finished: Arc<ScanFinishedSignal>,
    heartbeat_stop: ScanHeartbeatStop,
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
        let mut grants = self
            .folder_grants
            .lock()
            .map_err(|_| "library folder grant lock is poisoned".to_owned())?;
        if grants.len() >= MAX_FOLDER_GRANTS
            && let Some(expired) = grants.keys().next().copied()
        {
            grants.remove(&expired);
        }
        let grant_id = Uuid::new_v4();
        grants.insert(grant_id, path);
        drop(grants);
        Ok(grant_id)
    }

    fn take_folder_grant(&self, grant_id: Uuid) -> Result<PathBuf, String> {
        self.folder_grants
            .lock()
            .map_err(|_| "library folder grant lock is poisoned".to_owned())?
            .remove(&grant_id)
            .ok_or_else(|| "library folder grant is unavailable or already consumed".to_owned())
    }

    #[cfg(any(test, feature = "e2e"))]
    fn arm_canvas_persist_fail(&self) {
        self.e2e_canvas_persist_fail.store(true, Ordering::SeqCst);
    }

    fn take_canvas_persist_fail(&self) -> bool {
        self.e2e_canvas_persist_fail.swap(false, Ordering::SeqCst)
    }

    fn register(&self, scan_id: Uuid) -> Result<ActiveScanRegistration, String> {
        let cancellation = ScanCancellationToken::default();
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "library scan registry lock is poisoned".to_owned())?;
        if let Some(index) = registry
            .pre_cancelled
            .iter()
            .position(|candidate| *candidate == scan_id)
        {
            registry.pre_cancelled.remove(index);
            return Err(format!("scan {scan_id} was cancelled before registration"));
        }
        if registry.active.contains_key(&scan_id) {
            return Err(format!("scan identifier is already active: {scan_id}"));
        }
        let finished = Arc::new(ScanFinishedSignal::default());
        let heartbeat_stop = Arc::new((Mutex::new(false), Condvar::new()));
        registry.active.insert(
            scan_id,
            ActiveScanEntry {
                cancellation: cancellation.clone(),
                finished: Arc::clone(&finished),
                heartbeat_stop: Arc::clone(&heartbeat_stop),
            },
        );
        drop(registry);
        Ok(ActiveScanRegistration {
            scan_id,
            cancellation,
            finished,
            heartbeat_stop,
            registry: Arc::clone(&self.registry),
            #[cfg(feature = "e2e")]
            e2e_pause: self.e2e_pause.clone(),
        })
    }

    fn cancel(&self, scan_id: Uuid) -> Result<bool, String> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "library scan registry lock is poisoned".to_owned())?;
        if let Some((cancellation, heartbeat_stop)) = registry
            .active
            .get(&scan_id)
            .map(|entry| (entry.cancellation.clone(), Arc::clone(&entry.heartbeat_stop)))
        {
            drop(registry);
            let cancelled = cancellation.cancel();
            signal_heartbeat_stop(&heartbeat_stop)?;
            return Ok(cancelled);
        }
        if !registry.pre_cancelled.contains(&scan_id) {
            if registry.pre_cancelled.len() == MAX_PRE_CANCELLED_SCANS {
                registry.pre_cancelled.pop_front();
            }
            registry.pre_cancelled.push_back(scan_id);
        }
        drop(registry);
        Ok(true)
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
    watch_state: State<'_, LibraryWatchState>,
) -> Result<Option<ReopenedLibraryPayload>, String> {
    let database_path = catalog_database_path(&app)?;
    let reopened = tokio::task::spawn_blocking(
        move || -> Result<Option<(ReopenedLibraryPayload, Uuid, PathBuf)>, String> {
            let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|error| error.to_string())?;
            let Some(root) = select_reopenable_recent_library_root(
                store
                    .recent_library_roots(MAX_RECENT_LIBRARIES)
                    .map_err(|error| error.to_string())?,
            ) else {
                return Ok(None);
            };
            let payload = reopened_library_payload(&store, root.id, &root.path, limit)?;
            Ok(Some((payload, root.id, root.path)))
        },
    )
    .await
    .map_err(|error| format!("last library task failed: {error}"))??;
    let Some((payload, root_id, root_path)) = reopened else {
        return Ok(None);
    };
    if let Err(error) = watch_state.watch_root(app, root_id, &root_path) {
        eprintln!("library watcher restore failed: {error}");
    }
    Ok(Some(payload))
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
}

#[tauri::command]
pub async fn library_delete_collection(app: AppHandle, collection_id: String) -> Result<bool, String> {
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
            store.remove_locations_from_manual_collection(root_id, collection_id, &location_keys, updated_at)
        }
        .map_err(|error| error.to_string())?;
        Ok(CollectionMembershipMutationPayload {
            collection_id: collection_id.to_string(),
            changed_count,
        })
    })
    .await
    .map_err(|error| format!("collection membership task failed: {error}"))?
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
    watch_state: State<'_, LibraryWatchState>,
) -> Result<ReopenedLibraryPayload, String> {
    let requested_root_id =
        Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
    let database_path = catalog_database_path(&app)?;
    let (payload, root_path) = tokio::task::spawn_blocking(move || {
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let root = select_recent_library_root(
            store
                .recent_library_roots(MAX_RECENT_LIBRARIES)
                .map_err(|error| error.to_string())?,
            requested_root_id,
        )?;
        let payload = reopened_library_payload(&store, root.id, &root.path, limit)?;
        Ok::<_, String>((payload, root.path))
    })
    .await
    .map_err(|error| format!("open library task failed: {error}"))??;
    watch_state.watch_root(app, requested_root_id, &root_path)?;
    Ok(payload)
}

pub fn grant_dropped_folder(state: &LibraryScanState, paths: &[PathBuf]) -> Result<String, String> {
    let folder = select_dropped_folder(paths).map_err(|error| error.as_code().to_owned())?;
    Ok(state.grant_folder(folder)?.to_string())
}

struct ActiveScanRegistration {
    scan_id: Uuid,
    cancellation: ScanCancellationToken,
    finished: Arc<ScanFinishedSignal>,
    heartbeat_stop: ScanHeartbeatStop,
    registry: Arc<Mutex<LibraryScanRegistry>>,
    #[cfg(feature = "e2e")]
    e2e_pause: E2eScanPause,
}

impl ActiveScanRegistration {
    #[cfg(feature = "e2e")]
    fn wait_after_batch_if_armed(&self) -> Result<(), String> {
        self.e2e_pause.wait_if_armed(self.scan_id)
    }
}

impl Drop for ActiveScanRegistration {
    fn drop(&mut self) {
        if let Ok(mut registry) = self.registry.lock() {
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
    state: State<'_, LibraryScanState>,
    file_type_host: State<'_, FileTypeHostState>,
    watch_state: State<'_, LibraryWatchState>,
) -> Result<ScanFolderResult, String> {
    let scan_id = Uuid::parse_str(&scan_id).map_err(|error| format!("invalid scan identifier: {error}"))?;
    let folder_grant_id = Uuid::parse_str(&folder_grant_id)
        .map_err(|error| format!("invalid folder grant identifier: {error}"))?;
    let path = state.take_folder_grant(folder_grant_id)?;
    let watch_path = path.clone();
    let _scan_permit = watch_state.acquire_scan_permit().await;
    let registration = state.register(scan_id)?;
    let database_path = catalog_database_path(&app)?;
    let result = tokio::task::spawn_blocking(move || {
        run_scan_path(
            &path,
            database_path,
            scan_id,
            &registration,
            |progress, committed, recovered, completed| {
                send_scan_progress(&on_progress, progress, committed, recovered, completed);
            },
        )
    })
    .await
    .map_err(|error| format!("folder scan task failed: {error}"))??;
    let (result, root_id, generation) = result;
    let _ = file_type_host.notify_completed_generation(root_id, generation);
    if let Err(error) = watch_state.watch_root(app, root_id, &watch_path) {
        eprintln!("library watcher startup failed: {error}");
    }
    Ok(result)
}

fn run_scan_path(
    path: &Path,
    database_path: PathBuf,
    scan_id: Uuid,
    registration: &ActiveScanRegistration,
    mut report_progress: impl FnMut(&ScanProgress, usize, Option<Uuid>, bool),
) -> Result<(ScanFolderResult, Uuid, Uuid), String> {
    let cancellation = registration.cancellation.clone();
    let user_folder_options = ScanOptions {
        recursive: false,
        include_hidden: false,
        max_entries: None,
    };
    let mut session = ScanSession::start_cancellable(path, user_folder_options, scan_id, &cancellation)
        .map_err(|_| "selected folder could not be indexed".to_owned())?;
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))
        .map_err(|error| error.to_string())?;
    let claim = store
        .begin_scan_with_depth(
            &session.progress(),
            SCAN_LEASE_DURATION_MS,
            library_scanner::ScanDepth::Direct,
        )
        .map_err(|error| error.to_string())?;
    let recovered_from_scan_id = claim.recovered_scan_id;
    let root_id = claim.root_id;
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
) -> Result<ScanFolderResult, String> {
    let watch_state = app.state::<LibraryWatchState>();
    let _scan_permit = watch_state.acquire_scan_permit().await;
    let scan_id = Uuid::new_v4();
    let registration = app.state::<LibraryScanState>().register(scan_id)?;
    let database_path = catalog_database_path(&app)?;
    let (result, root_id, generation) = tokio::task::spawn_blocking(move || {
        run_scan_path(&path, database_path, scan_id, &registration, |_, _, _, _| {})
    })
    .await
    .map_err(|error| format!("watched folder scan task failed: {error}"))??;
    if root_id != expected_root_id {
        return Err(format!(
            "watched root identity changed: expected {expected_root_id}, received {root_id}"
        ));
    }
    let _ = app
        .state::<FileTypeHostState>()
        .notify_completed_generation(root_id, generation);
    Ok(result)
}

const fn durable_scan_progress(mut progress: ScanProgress, root_id: Uuid) -> ScanProgress {
    progress.root_id = root_id;
    progress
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

#[tauri::command]
pub async fn library_search_assets(
    app: AppHandle,
    root_id: String,
    query: String,
    offset: usize,
    limit: usize,
) -> Result<SearchBrowsePagePayload, String> {
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let root_id =
            Uuid::parse_str(&root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let page = store
            .search_browse_assets(root_id, &query, offset, limit.clamp(1, MAX_SEARCH_PAGE_SIZE))
            .map_err(|error| error.to_string())?;
        Ok(SearchBrowsePagePayload {
            root_id: page.root_id.to_string(),
            query: page.query,
            offset: page.offset,
            total: page.total,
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
}

#[tauri::command]
pub async fn library_update_classifications(
    app: AppHandle,
    payload: AssetClassificationBatchPayload,
) -> Result<AssetClassificationBatchPayload, String> {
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
}

#[tauri::command]
pub async fn library_set_asset_note(
    app: AppHandle,
    payload: AssetNotePayload,
) -> Result<AssetNotePayload, String> {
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
}

#[tauri::command]
pub async fn library_rotate_assets(
    app: AppHandle,
    payload: AssetRotationBatchPayload,
) -> Result<Vec<AssetGeometryPayload>, String> {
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
}

#[tauri::command]
pub async fn library_set_crop(
    app: AppHandle,
    payload: AssetCropPayload,
) -> Result<AssetGeometryPayload, String> {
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
}

#[tauri::command]
pub async fn library_set_geometry(
    app: AppHandle,
    payload: AssetGeometryUpdatePayload,
) -> Result<AssetGeometryPayload, String> {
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
}

#[tauri::command]
pub async fn library_set_canvas_position(
    app: AppHandle,
    payload: CanvasPositionUpdatePayload,
) -> Result<CanvasPositionUpdatePayload, String> {
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let root_id =
            Uuid::parse_str(&payload.root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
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
}

#[tauri::command]
pub async fn library_set_canvas_positions(
    app: AppHandle,
    state: State<'_, LibraryScanState>,
    payload: CanvasPositionBatchUpdatePayload,
) -> Result<CanvasPositionBatchUpdatePayload, String> {
    if state.take_canvas_persist_fail() {
        return Err("e2e canvas persist failure".to_owned());
    }
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let root_id =
            Uuid::parse_str(&payload.root_id).map_err(|error| format!("invalid root identifier: {error}"))?;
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
}

pub fn catalog_database_path(app: &AppHandle) -> Result<PathBuf, String> {
    app_data_directory(app).map(|directory| crate::catalog_migration::canonical_catalog_path(&directory))
}

fn map_browse_asset(asset: BrowseAssetRecord, layout_index: usize) -> BrowseAssetPayload {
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

fn validate_label(label: Option<&str>) -> Result<(), String> {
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
    use std::sync::{Arc, Mutex};

    use catalog_store::{CatalogError, CatalogStore, CatalogStoreConfig, LibraryRootSummary};
    use library_scanner::{ScanCancellationToken, ScanOptions, ScanSession};

    use super::{
        DroppedFolderError, LibraryScanState, SCAN_HEARTBEAT_INTERVAL, SCAN_LEASE_DURATION_MS,
        ScanFinishedSignal, ScanLeaseHeartbeat, available_recent_library_roots, record_heartbeat_failure,
        resolve_scan_shutdown, select_dropped_folder, select_recent_library_root,
        select_reopenable_recent_library_root, wait_for_scan_idle, write_sample_library,
    };
    #[cfg(windows)]
    use super::{SAMPLE_LIBRARY_FILES, SCAN_IDLE_WAIT_TIMEOUT};
    use uuid::Uuid;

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
    fn dropped_paths_accept_a_single_directory_and_reject_loose_files() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|error| error.to_string())?;
        let folder = root.path().join("album");
        let nested = folder.join("nested");
        let file = root.path().join("loose.png");
        fs::create_dir_all(&nested).map_err(|error| error.to_string())?;
        fs::write(&file, [1, 2, 3]).map_err(|error| error.to_string())?;

        assert_eq!(
            select_dropped_folder(std::slice::from_ref(&folder)),
            Ok(folder.clone())
        );
        assert_eq!(
            select_dropped_folder(std::slice::from_ref(&file)),
            Err(DroppedFolderError::FolderRequired)
        );
        assert_eq!(
            select_dropped_folder(&[folder.clone(), nested]),
            Err(DroppedFolderError::SingleFolderRequired)
        );
        assert_eq!(
            select_dropped_folder(&[folder, file]),
            Err(DroppedFolderError::FolderRequired)
        );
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
