#[cfg(feature = "e2e")]
use std::collections::HashSet;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
#[cfg(feature = "e2e")]
use std::sync::Condvar;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use atlas_app::{
    AssetClassificationBatchPayload, AssetClassificationPayload, AssetCropPayload, AssetGeometryPayload,
    AssetGeometryUpdatePayload, AssetRotationBatchPayload, AssetRotationPayload, BrowseAssetPayload,
    BrowsePagePayload, NormalizedCropPayload, RotationDirection, ScanFolderResult, ScanIssuePayload,
    ScanProgressPayload, SearchBrowsePagePayload,
};
use catalog_store::{AssetClassificationUpdate, BrowseAssetRecord, CatalogStore, CatalogStoreConfig};
use library_scanner::{ScanCancellationToken, ScanOptions, ScanProgress, ScanSession};
use tauri::{AppHandle, Manager, State, ipc::Channel};
use tokio::sync::Notify;
use uuid::Uuid;

const MAX_BROWSE_PAGE_SIZE: usize = 5_000;
const MAX_SEARCH_PAGE_SIZE: usize = 100;
const MAX_REPORTED_SCAN_ISSUES: usize = 100;
const SCAN_BATCH_SIZE: usize = 256;
const SCAN_LEASE_DURATION_MS: i64 = 30_000;
const MAX_PRE_CANCELLED_SCANS: usize = 1_024;

#[derive(Debug, Clone, Default)]
pub struct LibraryScanState {
    registry: Arc<Mutex<LibraryScanRegistry>>,
    #[cfg(feature = "e2e")]
    e2e_pause: E2eScanPause,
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
    finished: Arc<Notify>,
}

impl LibraryScanState {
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
        let finished = Arc::new(Notify::new());
        registry.active.insert(
            scan_id,
            ActiveScanEntry {
                cancellation: cancellation.clone(),
                finished: Arc::clone(&finished),
            },
        );
        drop(registry);
        Ok(ActiveScanRegistration {
            scan_id,
            cancellation,
            finished,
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
        if let Some(cancellation) = registry
            .active
            .get(&scan_id)
            .map(|entry| entry.cancellation.clone())
        {
            drop(registry);
            return Ok(cancellation.cancel());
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

    fn finished_notification(&self, scan_id: Uuid) -> Result<Option<Arc<Notify>>, String> {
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

struct ActiveScanRegistration {
    scan_id: Uuid,
    cancellation: ScanCancellationToken,
    finished: Arc<Notify>,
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
        self.finished.notify_one();
        #[cfg(feature = "e2e")]
        let _ = self.e2e_pause.release(self.scan_id);
    }
}

#[tauri::command]
pub async fn library_scan_folder(
    app: AppHandle,
    path: String,
    scan_id: String,
    on_progress: Channel<ScanProgressPayload>,
    state: State<'_, LibraryScanState>,
) -> Result<ScanFolderResult, String> {
    let scan_id = Uuid::parse_str(&scan_id).map_err(|error| format!("invalid scan identifier: {error}"))?;
    let registration = state.register(scan_id)?;
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let cancellation = registration.cancellation.clone();
        let mut session =
            ScanSession::start_cancellable(Path::new(&path), ScanOptions::default(), scan_id, &cancellation)
                .map_err(|error| error.to_string())?;
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let claimed_at_ms = epoch_ms()?;
        let claim = store
            .begin_scan(
                &session.progress(),
                claimed_at_ms,
                scan_lease_expiry(claimed_at_ms)?,
            )
            .map_err(|error| error.to_string())?;
        let recovered_from_scan_id = claim.recovered_scan_id;
        let root_id = session.progress().root_id;
        let mut committed_count = 0_usize;
        let mut issues = Vec::new();
        send_scan_progress(
            &on_progress,
            &session.progress(),
            committed_count,
            recovered_from_scan_id,
            false,
        );
        let scan_result = (|| -> Result<ScanFolderResult, String> {
            while let Some(batch) = session
                .next_batch_cancellable(SCAN_BATCH_SIZE, &cancellation)
                .map_err(|error| error.to_string())?
            {
                let lease_now_ms = epoch_ms()?;
                committed_count = committed_count.saturating_add(
                    store
                        .apply_scan_batch(&batch, lease_now_ms, scan_lease_expiry(lease_now_ms)?)
                        .map_err(|error| error.to_string())?,
                );
                if issues.len() < MAX_REPORTED_SCAN_ISSUES {
                    issues.extend(
                        batch
                            .issues
                            .iter()
                            .take(MAX_REPORTED_SCAN_ISSUES.saturating_sub(issues.len()))
                            .map(|issue| ScanIssuePayload {
                                path: issue.path.clone(),
                                message: issue.message.clone(),
                            }),
                    );
                }
                send_scan_progress(
                    &on_progress,
                    &batch.progress,
                    committed_count,
                    recovered_from_scan_id,
                    false,
                );
                #[cfg(feature = "e2e")]
                registration.wait_after_batch_if_armed()?;
            }
            if !cancellation.try_begin_completion() {
                return Err(format!("scan {scan_id} was cancelled"));
            }
            let completion = session.finish().map_err(|error| error.to_string())?;
            let completion_lease_check_ms = epoch_ms()?;
            let summary = store
                .complete_scan(&completion, completion_lease_check_ms)
                .map_err(|error| error.to_string())?;
            send_scan_progress(
                &on_progress,
                &completion.progress,
                committed_count,
                recovered_from_scan_id,
                true,
            );
            Ok(ScanFolderResult {
                scan_id: completion.progress.scan_id.to_string(),
                root_id: completion.progress.root_id.to_string(),
                root_path: completion.progress.root_path,
                discovered_count: summary.discovered_count,
                skipped_count: completion.progress.skipped_count,
                issue_count: summary.issue_count,
                removed_location_count: summary.removed_location_count,
                recovered_from_scan_id: recovered_from_scan_id.map(|id| id.to_string()),
                issues,
            })
        })();
        if scan_result.is_err() {
            let _ = store.cancel_scan(root_id, scan_id);
        }
        scan_result
    })
    .await
    .map_err(|error| format!("folder scan task failed: {error}"))?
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
) -> Result<(), String> {
    let scan_id = Uuid::parse_str(&scan_id).map_err(|error| format!("invalid scan identifier: {error}"))?;
    if let Some(finished) = state.finished_notification(scan_id)? {
        finished.notified().await;
    }
    Ok(())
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

fn scan_lease_expiry(now_ms: i64) -> Result<i64, String> {
    now_ms
        .checked_add(SCAN_LEASE_DURATION_MS)
        .ok_or_else(|| "scan lease timestamp overflow".to_owned())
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

pub fn catalog_database_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|directory| directory.join("catalog").join("atlas.sqlite3"))
        .map_err(|error| format!("failed to resolve Atlas app data directory: {error}"))
}

fn map_browse_asset(asset: BrowseAssetRecord, layout_index: usize) -> BrowseAssetPayload {
    BrowseAssetPayload {
        asset_id: asset.asset_id.to_string(),
        layout_index,
        root_id: asset.root_id.to_string(),
        absolute_path: asset.absolute_path,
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
    use super::{LibraryScanState, scan_lease_expiry};
    use uuid::Uuid;

    #[test]
    fn active_scan_registration_is_cancellable_and_released_on_drop() -> Result<(), String> {
        let state = LibraryScanState::default();
        let scan_id = Uuid::new_v4();
        let registration = state.register(scan_id)?;
        assert!(state.register(scan_id).is_err());
        assert!(state.cancel(scan_id)?);
        assert!(registration.cancellation.is_cancelled());

        drop(registration);
        assert!(state.cancel(scan_id)?);
        assert!(state.register(scan_id).is_err());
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

    #[test]
    fn scan_lease_expiry_rejects_timestamp_overflow() {
        assert!(scan_lease_expiry(i64::MAX).is_err());
    }
}
