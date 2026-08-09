use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use atlas_app::{
    AssetClassificationBatchPayload, AssetClassificationPayload, AssetCropPayload, AssetGeometryPayload,
    AssetGeometryUpdatePayload, AssetRotationBatchPayload, AssetRotationPayload, BrowseAssetPayload,
    BrowsePagePayload, NormalizedCropPayload, RotationDirection, ScanFolderResult, ScanIssuePayload,
    ScanProgressPayload, SearchBrowsePagePayload,
};
use catalog_store::{AssetClassificationUpdate, BrowseAssetRecord, CatalogStore, CatalogStoreConfig};
use library_scanner::{ScanOptions, ScanProgress, ScanSession};
use tauri::{AppHandle, Manager, ipc::Channel};
use uuid::Uuid;

const MAX_BROWSE_PAGE_SIZE: usize = 5_000;
const MAX_SEARCH_PAGE_SIZE: usize = 100;
const MAX_REPORTED_SCAN_ISSUES: usize = 100;
const SCAN_BATCH_SIZE: usize = 256;

#[tauri::command]
pub async fn library_scan_folder(
    app: AppHandle,
    path: String,
    on_progress: Channel<ScanProgressPayload>,
) -> Result<ScanFolderResult, String> {
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let mut session = ScanSession::start(Path::new(&path), ScanOptions::default())
            .map_err(|error| error.to_string())?;
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let mut committed_count = 0_usize;
        let mut issues = Vec::new();
        send_scan_progress(&on_progress, &session.progress(), committed_count, false);
        while let Some(batch) = session.next_batch(SCAN_BATCH_SIZE) {
            committed_count = committed_count.saturating_add(
                store
                    .apply_scan_batch(&batch)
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
            send_scan_progress(&on_progress, &batch.progress, committed_count, false);
        }
        let completion = session.finish().map_err(|error| error.to_string())?;
        let summary = store
            .complete_scan(&completion)
            .map_err(|error| error.to_string())?;
        send_scan_progress(&on_progress, &completion.progress, committed_count, true);
        Ok(ScanFolderResult {
            root_id: completion.progress.root_id.to_string(),
            root_path: completion.progress.root_path,
            discovered_count: summary.discovered_count,
            skipped_count: completion.progress.skipped_count,
            issue_count: summary.issue_count,
            removed_location_count: summary.removed_location_count,
            issues,
        })
    })
    .await
    .map_err(|error| format!("folder scan task failed: {error}"))?
}

fn send_scan_progress(
    channel: &Channel<ScanProgressPayload>,
    progress: &ScanProgress,
    committed_count: usize,
    completed: bool,
) {
    if let Err(error) = channel.send(ScanProgressPayload {
        root_id: progress.root_id.to_string(),
        processed_count: progress.processed_count,
        total_count: progress.total_count,
        discovered_count: progress.discovered_count,
        skipped_count: progress.skipped_count,
        issue_count: progress.issue_count,
        committed_count,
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
