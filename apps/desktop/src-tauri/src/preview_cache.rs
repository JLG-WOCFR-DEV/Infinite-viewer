use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(feature = "e2e")]
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use atlas_media_protocol::ImageBufferDescriptor;
use atlas_native_file_id::NativeFileIdKey;
use cache_store::{
    CacheError, CacheFormat, CacheKey, CacheRepresentation, CacheStore, ColorTarget, ContentHash,
    RgbaHistogram, RgbaPreview, decode_rgba_preview, encode_rgba_preview, photo_histogram_from_rgba,
};
use catalog_store::{CacheEntryRecord, CatalogStore, CatalogStoreConfig, PREVIEW_DECODER_REVISION};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

use crate::app_paths::{app_cache_directory, app_data_directory};
use crate::library_commands::catalog_database_path;
use crate::volume_locality::{VolumeLocality, classify_volume_path, should_persist_preview_cache};

/// 512 MiB cache palier.
pub const PREVIEW_CACHE_BUDGET_512_MIB_BYTES: u64 = 512 * 1024 * 1024;
/// Default 2 GiB cache palier.
pub const PREVIEW_CACHE_BUDGET_2_GIB_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// 8 GiB cache palier.
pub const PREVIEW_CACHE_BUDGET_8_GIB_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const DEFAULT_PREVIEW_CACHE_BUDGET_BYTES: u64 = PREVIEW_CACHE_BUDGET_2_GIB_BYTES;
const ORPHAN_GRACE_PERIOD: Duration = Duration::from_hours(1);
const PREVIEW_CACHE_BUDGET_FILE: &str = "preview-cache-budget-bytes";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheMaintenanceReport {
    pub registered_entries_scanned: usize,
    pub stale_records_removed: usize,
    pub evicted_entries: usize,
    pub orphan_files_removed: usize,
    pub empty_directories_removed: usize,
    pub disk_bytes_before: u64,
    pub disk_bytes_after: u64,
    pub budget_bytes: u64,
}

struct CacheBlobGroup {
    relative_path: PathBuf,
    byte_size: u64,
    last_accessed_at: i64,
    created_at: i64,
    cache_keys: Vec<String>,
}

pub struct PersistedPreview {
    pub relative_path: String,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewCacheNotification<'a> {
    pub asset_id: Uuid,
    pub location_key: Uuid,
    pub geometry_revision: u64,
    pub cache_path: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewSourceFingerprint {
    pub location_key: Uuid,
    pub file_id_key: NativeFileIdKey,
    pub byte_size: u64,
    pub modified_at_ms: i64,
}

/// Process-wide preview-cache budget, persisted next to the catalog (not inside the cache tree).
pub struct PreviewCacheBudgetState {
    budget_bytes: AtomicU64,
}

impl PreviewCacheBudgetState {
    pub fn load(app: &AppHandle) -> Self {
        Self {
            budget_bytes: AtomicU64::new(read_persisted_budget(app)),
        }
    }

    #[must_use]
    pub fn get(&self) -> u64 {
        normalize_preview_cache_budget_bytes(self.budget_bytes.load(Ordering::Relaxed))
    }

    pub fn set(&self, app: &AppHandle, budget_bytes: u64) -> Result<u64, String> {
        let budget = normalize_preview_cache_budget_bytes(budget_bytes);
        persist_budget(app, budget)?;
        self.budget_bytes.store(budget, Ordering::Relaxed);
        Ok(budget)
    }
}

/// Snaps an arbitrary byte count onto the 512 MiB / 2 GiB / 8 GiB paliers.
#[must_use]
pub const fn normalize_preview_cache_budget_bytes(budget_bytes: u64) -> u64 {
    if budget_bytes == PREVIEW_CACHE_BUDGET_512_MIB_BYTES {
        PREVIEW_CACHE_BUDGET_512_MIB_BYTES
    } else if budget_bytes == PREVIEW_CACHE_BUDGET_8_GIB_BYTES {
        PREVIEW_CACHE_BUDGET_8_GIB_BYTES
    } else {
        PREVIEW_CACHE_BUDGET_2_GIB_BYTES
    }
}

/// Longest preview edge written to disk. Screen-sized Fit and 100 % stay in RAM only so
/// they do not evict the 160 px grid thumbs from a 2 GiB budget.
pub const PERSISTED_PREVIEW_MAX_LOD: u16 = 640;

#[must_use]
pub const fn should_persist_preview_lod(lod: u16) -> bool {
    lod > 0 && lod <= PERSISTED_PREVIEW_MAX_LOD
}

/// Writes a preview only when the source volume is local. Network paths return `Ok(None)`.
pub fn persist_preview_with_policy<T>(
    locality: VolumeLocality,
    persist: impl FnOnce() -> Result<T, String>,
) -> Result<Option<T>, String> {
    if should_persist_preview_cache(locality) {
        persist().map(Some)
    } else {
        Ok(None)
    }
}

#[cfg(feature = "e2e")]
fn last_persist_outcome() -> &'static Mutex<String> {
    static LAST_PERSIST_OUTCOME: OnceLock<Mutex<String>> = OnceLock::new();
    LAST_PERSIST_OUTCOME.get_or_init(|| Mutex::new(String::from("never")))
}

#[cfg(feature = "e2e")]
fn record_persist_outcome(outcome: impl Into<String>) {
    if let Ok(mut last) = last_persist_outcome().lock() {
        *last = outcome.into();
    }
}

#[cfg(feature = "e2e")]
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewCacheE2eSnapshot {
    pub last_outcome: String,
    pub entry_count: i64,
}

#[cfg(feature = "e2e")]
pub fn preview_cache_e2e_snapshot(app: &AppHandle) -> Result<PreviewCacheE2eSnapshot, String> {
    let catalog = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_database_path(app)?))
        .map_err(|error| error.to_string())?;
    let entry_count = catalog.cache_entry_count().map_err(|error| error.to_string())?;
    let last_outcome = last_persist_outcome()
        .lock()
        .map_or_else(|_| "lock-poisoned".to_owned(), |guard| guard.as_str().to_owned());
    Ok(PreviewCacheE2eSnapshot {
        last_outcome,
        entry_count,
    })
}

pub fn schedule_preview_cache_maintenance(app: AppHandle) {
    let Ok(activity) = crate::native_work::admission(&app).activity() else {
        return;
    };
    let budget_bytes = app
        .try_state::<PreviewCacheBudgetState>()
        .map_or(DEFAULT_PREVIEW_CACHE_BUDGET_BYTES, |state| state.get());
    let _maintenance_task = tauri::async_runtime::spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            let _activity = activity;
            maintain_preview_cache(&app, budget_bytes)
        })
        .await;
        match result {
            Ok(Ok(report)) => {
                if report.stale_records_removed > 0
                    || report.evicted_entries > 0
                    || report.orphan_files_removed > 0
                {
                    eprintln!(
                        "preview cache maintained: stale={}, evicted={}, orphans={}, {} -> {} bytes",
                        report.stale_records_removed,
                        report.evicted_entries,
                        report.orphan_files_removed,
                        report.disk_bytes_before,
                        report.disk_bytes_after,
                    );
                }
            }
            Ok(Err(error)) => eprintln!("preview cache maintenance failed: {error}"),
            Err(error) => eprintln!("preview cache maintenance task failed: {error}"),
        }
    });
}

pub fn maintain_preview_cache(app: &AppHandle, budget_bytes: u64) -> Result<CacheMaintenanceReport, String> {
    let catalog = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_database_path(app)?))
        .map_err(|error| error.to_string())?;
    let cache = CacheStore::open(preview_cache_root(app)?).map_err(|error| error.to_string())?;
    maintain_cache_store(
        &cache,
        &catalog,
        budget_bytes,
        SystemTime::now(),
        ORPHAN_GRACE_PERIOD,
    )
}

fn maintain_cache_store(
    cache: &CacheStore,
    catalog: &CatalogStore,
    budget_bytes: u64,
    now: SystemTime,
    orphan_grace_period: Duration,
) -> Result<CacheMaintenanceReport, String> {
    let disk_before = cache.list_files().map_err(|error| error.to_string())?;
    let disk_bytes_before = disk_before.iter().map(|file| file.byte_size).sum();
    let entries = catalog
        .list_cache_entries_lru("preview")
        .map_err(|error| error.to_string())?;
    let registered_entries_scanned = entries.len();
    let mut stale_records_removed = 0;
    let mut blobs_by_path = HashMap::<PathBuf, CacheBlobGroup>::new();

    for entry in entries {
        let probe = match cache.probe_relative(&entry.relative_path) {
            Ok(probe) => probe,
            Err(CacheError::InvalidRelativePath(_) | CacheError::PathEscapedRoot(_)) => {
                catalog
                    .remove_cache_entry_by_key(&entry.cache_key)
                    .map_err(|error| error.to_string())?;
                stale_records_removed += 1;
                continue;
            }
            Err(error) => return Err(error.to_string()),
        };
        let Some(file) = probe else {
            catalog
                .remove_cache_entry_by_key(&entry.cache_key)
                .map_err(|error| error.to_string())?;
            stale_records_removed += 1;
            continue;
        };
        if file.byte_size != entry.byte_size {
            catalog
                .remove_cache_entry_by_key(&entry.cache_key)
                .map_err(|error| error.to_string())?;
            stale_records_removed += 1;
            continue;
        }
        let blob = blobs_by_path
            .entry(entry.relative_path.clone())
            .or_insert_with(|| CacheBlobGroup {
                relative_path: entry.relative_path.clone(),
                byte_size: file.byte_size,
                last_accessed_at: entry.last_accessed_at,
                created_at: entry.created_at,
                cache_keys: Vec::new(),
            });
        blob.last_accessed_at = blob.last_accessed_at.max(entry.last_accessed_at);
        blob.created_at = blob.created_at.max(entry.created_at);
        blob.cache_keys.push(entry.cache_key);
    }

    let mut valid_blobs = blobs_by_path.into_values().collect::<Vec<_>>();
    valid_blobs.sort_by(|left, right| {
        left.last_accessed_at
            .cmp(&right.last_accessed_at)
            .then_with(|| left.created_at.cmp(&right.created_at))
            .then_with(|| left.relative_path.cmp(&right.relative_path))
    });
    let mut retained_paths = valid_blobs
        .iter()
        .map(|blob| blob.relative_path.clone())
        .collect::<HashSet<_>>();
    let mut catalogued_bytes = valid_blobs.iter().map(|blob| blob.byte_size).sum::<u64>();
    let mut evicted_entries = 0;
    for blob in &valid_blobs {
        if catalogued_bytes <= budget_bytes {
            break;
        }
        let _removed_file = cache
            .remove_relative(&blob.relative_path)
            .map_err(|error| error.to_string())?;
        for cache_key in &blob.cache_keys {
            catalog
                .remove_cache_entry_by_key(cache_key)
                .map_err(|error| error.to_string())?;
            evicted_entries += 1;
        }
        retained_paths.remove(&blob.relative_path);
        catalogued_bytes = catalogued_bytes.saturating_sub(blob.byte_size);
    }

    let mut orphan_files_removed = 0;
    for file in cache.list_files().map_err(|error| error.to_string())? {
        if retained_paths.contains(&file.relative_path) {
            continue;
        }
        let old_enough = file
            .modified_at
            .and_then(|modified_at| now.duration_since(modified_at).ok())
            .is_some_and(|age| age >= orphan_grace_period);
        if old_enough
            && cache
                .remove_relative(&file.relative_path)
                .map_err(|error| error.to_string())?
        {
            orphan_files_removed += 1;
        }
    }

    let empty_directories_removed = cache
        .remove_empty_directories()
        .map_err(|error| error.to_string())?;
    let disk_bytes_after = cache
        .list_files()
        .map_err(|error| error.to_string())?
        .iter()
        .map(|file| file.byte_size)
        .sum();

    Ok(CacheMaintenanceReport {
        registered_entries_scanned,
        stale_records_removed,
        evicted_entries,
        orphan_files_removed,
        empty_directories_removed,
        disk_bytes_before,
        disk_bytes_after,
        budget_bytes,
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "preview persist needs identity, optional source path for volume locality, and pixel payload together"
)]
pub fn persist_preview(
    app: &AppHandle,
    asset_id: Uuid,
    geometry_revision: u64,
    lod: u16,
    source: &PreviewSourceFingerprint,
    source_path: Option<&Path>,
    descriptor: &ImageBufferDescriptor,
    pixels: &[u8],
) -> Result<Option<PersistedPreview>, String> {
    if !should_persist_preview_lod(lod) {
        #[cfg(feature = "e2e")]
        record_persist_outcome(format!(
            "skipped:ephemeral-lod:{lod}:{:?}",
            source_path.map(Path::display)
        ));
        return Ok(None);
    }
    let locality = source_path.map_or(VolumeLocality::Local, classify_volume_path);
    let result = persist_preview_with_policy(locality, || {
        persist_preview_blob(app, asset_id, geometry_revision, lod, source, descriptor, pixels)
    });
    #[cfg(feature = "e2e")]
    record_persist_outcome(match &result {
        Ok(Some(persisted)) => format!(
            "wrote:{}:{}:{:?}",
            persisted.relative_path,
            lod,
            source_path.map(Path::display)
        ),
        Ok(None) => format!("skipped:{locality:?}:{:?}", source_path.map(Path::display)),
        Err(error) => format!("error:{error}:{:?}", source_path.map(Path::display)),
    });
    result
}

fn persist_preview_blob(
    app: &AppHandle,
    asset_id: Uuid,
    geometry_revision: u64,
    lod: u16,
    source: &PreviewSourceFingerprint,
    descriptor: &ImageBufferDescriptor,
    pixels: &[u8],
) -> Result<PersistedPreview, String> {
    let digest = descriptor
        .content_hash
        .strip_prefix("blake3:")
        .ok_or_else(|| "preview content hash is not BLAKE3".to_owned())?;
    let declared_hash = ContentHash::parse(digest).map_err(|error| error.to_string())?;
    let actual_hash = ContentHash::from_bytes(pixels);
    if declared_hash != actual_hash {
        return Err("preview descriptor hash does not match decoded pixels".to_owned());
    }
    let payload = encode_rgba_preview(
        descriptor.width,
        descriptor.height,
        descriptor.stride_bytes,
        pixels,
    )
    .map_err(|error| error.to_string())?;
    let key = CacheKey::new(
        ContentHash::from_bytes(&payload),
        geometry_revision,
        PREVIEW_DECODER_REVISION,
        ColorTarget::Srgb,
        CacheRepresentation::Thumbnail,
        lod.max(1),
        CacheFormat::Rgba,
    )
    .map_err(|error| error.to_string())?;
    let cache = CacheStore::open(preview_cache_root(app)?).map_err(|error| error.to_string())?;
    let outcome = cache
        .write_atomic(&key, &payload)
        .map_err(|error| error.to_string())?;
    let relative_path = key.relative_path();
    let now = epoch_ms()?;
    let catalog = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_database_path(app)?))
        .map_err(|error| error.to_string())?;
    let identity = catalog
        .resolve_native_location(asset_id, source.location_key)
        .ok();
    catalog
        .upsert_cache_entry(&CacheEntryRecord {
            cache_key: format!(
                "{asset_id}:preview:{geometry_revision}:{}:srgb:decoder-{PREVIEW_DECODER_REVISION}",
                lod.max(1)
            ),
            asset_id,
            representation: "preview".to_owned(),
            lod: u32::from(lod.max(1)),
            geometry_revision,
            color_space: "srgb".to_owned(),
            relative_path: relative_path.clone(),
            byte_size: outcome.entry.byte_size,
            source_location_key: Some(
                identity
                    .as_ref()
                    .map_or(source.location_key, |resolved| resolved.location_key),
            ),
            source_file_id_key: identity.as_ref().map_or_else(
                || Some(source.file_id_key.clone()),
                |resolved| resolved.expected_file_id_key.clone(),
            ),
            source_byte_size: Some(
                identity
                    .as_ref()
                    .map_or(source.byte_size, |resolved| resolved.expected_byte_size),
            ),
            source_modified_at_ms: Some(
                identity
                    .as_ref()
                    .map_or(source.modified_at_ms, |resolved| resolved.expected_modified_at_ms),
            ),
            last_accessed_at: now,
            created_at: now,
        })
        .map_err(|error| error.to_string())?;
    Ok(PersistedPreview {
        relative_path: relative_path.to_string_lossy().into_owned(),
    })
}

pub fn find_preview_path(
    app: &AppHandle,
    asset_id: Uuid,
    location_key: Uuid,
    geometry_revision: u64,
    lod: u16,
) -> Result<Option<PathBuf>, String> {
    let catalog = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_database_path(app)?))
        .map_err(|error| error.to_string())?;
    catalog
        .cache_entry_path(
            asset_id,
            location_key,
            "preview",
            u32::from(lod.max(1)),
            geometry_revision,
        )
        .map_err(|error| error.to_string())
}

pub fn load_preview(
    app: &AppHandle,
    asset_id: Uuid,
    location_key: Uuid,
    relative_path: &Path,
) -> Result<RgbaPreview, String> {
    let catalog = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_database_path(app)?))
        .map_err(|error| error.to_string())?;
    if !catalog
        .cache_entry_is_current(asset_id, location_key, "preview", relative_path)
        .map_err(|error| error.to_string())?
    {
        return Err("preview cache entry is stale or does not belong to the asset".to_owned());
    }

    let cache = CacheStore::open(preview_cache_root(app)?).map_err(|error| error.to_string())?;
    let preview = cache
        .read_relative(relative_path)
        .map_err(|error| error.to_string())
        .and_then(|payload| decode_rgba_preview(&payload).map_err(|error| error.to_string()));

    match preview {
        Ok(preview) => {
            let _touched = catalog
                .touch_cache_entry(asset_id, "preview", relative_path, epoch_ms()?)
                .map_err(|error| error.to_string())?;
            Ok(preview)
        }
        Err(error) => {
            let _removed_record = catalog.remove_cache_entry(asset_id, "preview", relative_path);
            let _removed_file = cache.remove_relative(relative_path);
            Err(format!("cached preview was discarded: {error}"))
        }
    }
}

/// Histogram bins from the current persisted preview (640 preferred, 160 fallback).
#[must_use]
pub fn load_inspect_histogram(app: &AppHandle, asset_id: Uuid, location_key: Uuid) -> Option<RgbaHistogram> {
    let catalog = CatalogStore::open(&CatalogStoreConfig::local_default(
        catalog_database_path(app).ok()?,
    ))
    .ok()?;
    let relative_path = catalog
        .current_preview_relative_path(asset_id, location_key, u32::from(PERSISTED_PREVIEW_MAX_LOD))
        .ok()??;
    let preview = load_preview(app, asset_id, location_key, &relative_path).ok()?;
    photo_histogram_from_rgba(&preview)
}

pub fn preview_cache_root(app: &AppHandle) -> Result<PathBuf, String> {
    app_cache_directory(app)
        .map(|directory| directory.join("preview-cache"))
        .map_err(|error| format!("failed to resolve Infinite Viewer cache directory: {error}"))
}

fn preview_cache_budget_path(app: &AppHandle) -> Result<PathBuf, String> {
    app_data_directory(app)
        .map(|directory| directory.join(PREVIEW_CACHE_BUDGET_FILE))
        .map_err(|error| format!("failed to resolve Infinite Viewer app data directory: {error}"))
}

fn read_persisted_budget(app: &AppHandle) -> u64 {
    let Ok(path) = preview_cache_budget_path(app) else {
        return DEFAULT_PREVIEW_CACHE_BUDGET_BYTES;
    };
    let Ok(contents) = fs::read_to_string(path) else {
        return DEFAULT_PREVIEW_CACHE_BUDGET_BYTES;
    };
    contents.trim().parse::<u64>().map_or(
        DEFAULT_PREVIEW_CACHE_BUDGET_BYTES,
        normalize_preview_cache_budget_bytes,
    )
}

fn persist_budget(app: &AppHandle, budget_bytes: u64) -> Result<(), String> {
    let path = preview_cache_budget_path(app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create preview cache budget directory: {error}"))?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, budget_bytes.to_string())
        .map_err(|error| format!("failed to write preview cache budget: {error}"))?;
    fs::rename(&temporary, path).map_err(|error| format!("failed to persist preview cache budget: {error}"))
}

fn epoch_ms() -> Result<i64, String> {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?;
    i64::try_from(duration.as_millis()).map_err(|_| "system time exceeds i64 milliseconds".to_owned())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use cache_store::CacheStore;
    use catalog_store::{AssetRecord, CacheEntryRecord, CatalogStore};
    use uuid::Uuid;

    use super::{
        PREVIEW_CACHE_BUDGET_2_GIB_BYTES, PREVIEW_CACHE_BUDGET_8_GIB_BYTES,
        PREVIEW_CACHE_BUDGET_512_MIB_BYTES, PersistedPreview, maintain_cache_store,
        normalize_preview_cache_budget_bytes, persist_preview_with_policy, should_persist_preview_lod,
    };
    use crate::volume_locality::{VolumeLocality, classify_volume_path};

    fn test_asset(asset_id: Uuid) -> AssetRecord {
        AssetRecord {
            id: asset_id,
            content_hash: None,
            media_type: "image/jpeg".to_owned(),
            width: Some(4000),
            height: Some(3000),
            captured_at: None,
            rating: 0,
            favorite: false,
            label: None,
            missing: false,
            geometry_revision: 0,
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn maintenance_counts_shared_blobs_once_and_removes_stale_state() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let cache = CacheStore::open(directory.path().join("cache"))?;
        std::fs::write(cache.root().join("old.rgba"), vec![1_u8; 50])?;
        std::fs::write(cache.root().join("shared.rgba"), vec![2_u8; 60])?;
        std::fs::write(cache.root().join("mismatch.rgba"), vec![3_u8; 20])?;
        std::fs::write(cache.root().join("orphan.rgba"), vec![4_u8; 40])?;

        let store = CatalogStore::open_in_memory(false)?;
        let asset_id = Uuid::new_v4();
        store.upsert_asset(&test_asset(asset_id))?;
        for entry in [
            CacheEntryRecord {
                cache_key: "old".to_owned(),
                asset_id,
                representation: "preview".to_owned(),
                lod: 160,
                geometry_revision: 0,
                color_space: "srgb".to_owned(),
                relative_path: PathBuf::from("old.rgba"),
                byte_size: 50,
                source_location_key: None,
                source_file_id_key: None,
                source_byte_size: None,
                source_modified_at_ms: None,
                last_accessed_at: 1,
                created_at: 1,
            },
            CacheEntryRecord {
                cache_key: "shared-a".to_owned(),
                asset_id,
                representation: "preview".to_owned(),
                lod: 160,
                geometry_revision: 0,
                color_space: "srgb".to_owned(),
                relative_path: PathBuf::from("shared.rgba"),
                byte_size: 60,
                source_location_key: None,
                source_file_id_key: None,
                source_byte_size: None,
                source_modified_at_ms: None,
                last_accessed_at: 10,
                created_at: 2,
            },
            CacheEntryRecord {
                cache_key: "shared-b".to_owned(),
                asset_id,
                representation: "preview".to_owned(),
                lod: 640,
                geometry_revision: 0,
                color_space: "srgb".to_owned(),
                relative_path: PathBuf::from("shared.rgba"),
                byte_size: 60,
                source_location_key: None,
                source_file_id_key: None,
                source_byte_size: None,
                source_modified_at_ms: None,
                last_accessed_at: 100,
                created_at: 3,
            },
            CacheEntryRecord {
                cache_key: "missing".to_owned(),
                asset_id,
                representation: "preview".to_owned(),
                lod: 320,
                geometry_revision: 0,
                color_space: "srgb".to_owned(),
                relative_path: PathBuf::from("missing.rgba"),
                byte_size: 15,
                source_location_key: None,
                source_file_id_key: None,
                source_byte_size: None,
                source_modified_at_ms: None,
                last_accessed_at: 5,
                created_at: 4,
            },
            CacheEntryRecord {
                cache_key: "mismatch".to_owned(),
                asset_id,
                representation: "preview".to_owned(),
                lod: 1280,
                geometry_revision: 0,
                color_space: "srgb".to_owned(),
                relative_path: PathBuf::from("mismatch.rgba"),
                byte_size: 30,
                source_location_key: None,
                source_file_id_key: None,
                source_byte_size: None,
                source_modified_at_ms: None,
                last_accessed_at: 6,
                created_at: 5,
            },
        ] {
            store.upsert_cache_entry(&entry)?;
        }

        let report = maintain_cache_store(&cache, &store, 70, SystemTime::now(), Duration::ZERO)
            .map_err(std::io::Error::other)?;
        assert_eq!(report.stale_records_removed, 2);
        assert_eq!(report.evicted_entries, 1);
        assert_eq!(report.orphan_files_removed, 2);
        assert_eq!(report.disk_bytes_after, 60);
        assert_eq!(
            store
                .list_cache_entries_lru("preview")?
                .into_iter()
                .map(|entry| entry.cache_key)
                .collect::<Vec<_>>(),
            vec!["shared-a".to_owned(), "shared-b".to_owned()],
        );
        Ok(())
    }

    fn sized_cache_entry(
        asset_id: Uuid,
        cache_key: &str,
        relative_path: &str,
        byte_size: u64,
        last_accessed_at: i64,
    ) -> CacheEntryRecord {
        CacheEntryRecord {
            cache_key: cache_key.to_owned(),
            asset_id,
            representation: "preview".to_owned(),
            lod: 160,
            geometry_revision: 0,
            color_space: "srgb".to_owned(),
            relative_path: PathBuf::from(relative_path),
            byte_size,
            source_location_key: None,
            source_file_id_key: None,
            source_byte_size: None,
            source_modified_at_ms: None,
            last_accessed_at,
            created_at: last_accessed_at,
        }
    }

    #[test]
    fn maintenance_evicts_oldest_blobs_until_the_injected_budget() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let cache = CacheStore::open(directory.path().join("cache"))?;
        std::fs::write(cache.root().join("old.rgba"), vec![1_u8; 40])?;
        std::fs::write(cache.root().join("fresh.rgba"), vec![2_u8; 40])?;

        let store = CatalogStore::open_in_memory(false)?;
        let asset_id = Uuid::new_v4();
        store.upsert_asset(&test_asset(asset_id))?;
        store.upsert_cache_entry(&sized_cache_entry(asset_id, "old", "old.rgba", 40, 1))?;
        store.upsert_cache_entry(&sized_cache_entry(asset_id, "fresh", "fresh.rgba", 40, 2))?;

        let report = maintain_cache_store(&cache, &store, 50, SystemTime::now(), Duration::from_mins(1))
            .map_err(std::io::Error::other)?;
        assert_eq!(report.budget_bytes, 50);
        assert_eq!(report.evicted_entries, 1);
        assert_eq!(report.disk_bytes_after, 40);
        assert_eq!(
            store
                .list_cache_entries_lru("preview")?
                .into_iter()
                .map(|entry| entry.cache_key)
                .collect::<Vec<_>>(),
            vec!["fresh".to_owned()],
        );
        Ok(())
    }

    #[test]
    fn screen_sized_previews_are_not_written_to_disk() {
        assert!(should_persist_preview_lod(160));
        assert!(should_persist_preview_lod(640));
        assert!(!should_persist_preview_lod(0));
        assert!(!should_persist_preview_lod(641));
        assert!(!should_persist_preview_lod(2_944));
        assert!(!should_persist_preview_lod(4_096));
    }

    #[test]
    fn budget_paliers_are_the_only_accepted_values() {
        assert_eq!(
            normalize_preview_cache_budget_bytes(PREVIEW_CACHE_BUDGET_512_MIB_BYTES),
            PREVIEW_CACHE_BUDGET_512_MIB_BYTES,
        );
        assert_eq!(
            normalize_preview_cache_budget_bytes(PREVIEW_CACHE_BUDGET_8_GIB_BYTES),
            PREVIEW_CACHE_BUDGET_8_GIB_BYTES,
        );
        assert_eq!(
            normalize_preview_cache_budget_bytes(PREVIEW_CACHE_BUDGET_2_GIB_BYTES),
            PREVIEW_CACHE_BUDGET_2_GIB_BYTES,
        );
        assert_eq!(
            normalize_preview_cache_budget_bytes(0),
            PREVIEW_CACHE_BUDGET_2_GIB_BYTES,
        );
        assert_eq!(
            normalize_preview_cache_budget_bytes(u64::MAX),
            PREVIEW_CACHE_BUDGET_2_GIB_BYTES,
        );
    }

    #[test]
    fn network_volume_policy_does_not_write_a_preview_blob() -> Result<(), String> {
        let mut writes = 0_u32;
        let skipped = persist_preview_with_policy(VolumeLocality::Network, || {
            writes += 1;
            Ok(PersistedPreview {
                relative_path: "must-not-exist.rgba".to_owned(),
            })
        })?;
        assert!(skipped.is_none());
        assert_eq!(writes, 0);

        let written = persist_preview_with_policy(VolumeLocality::Local, || {
            writes += 1;
            Ok(PersistedPreview {
                relative_path: "local.rgba".to_owned(),
            })
        })?;
        assert_eq!(
            written.map(|preview| preview.relative_path),
            Some("local.rgba".to_owned()),
        );
        assert_eq!(writes, 1);
        Ok(())
    }

    #[test]
    fn local_temporary_files_are_classified_for_preview_persist() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let path = directory.path().join("01-horizon.png");
        std::fs::write(&path, [0_u8; 16]).map_err(|error| error.to_string())?;
        assert_eq!(classify_volume_path(&path), VolumeLocality::Local);
        let mut writes = 0_u32;
        let written = persist_preview_with_policy(classify_volume_path(&path), || {
            writes += 1;
            Ok(())
        })?;
        assert_eq!(writes, 1);
        assert!(written.is_some());
        Ok(())
    }
}
