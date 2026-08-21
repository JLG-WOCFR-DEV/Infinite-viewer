use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use atlas_media_protocol::ImageBufferDescriptor;
use atlas_native_file_id::NativeFileIdKey;
use cache_store::{
    CacheError, CacheFormat, CacheKey, CacheRepresentation, CacheStore, ColorTarget, ContentHash,
    RgbaPreview, decode_rgba_preview, encode_rgba_preview,
};
use catalog_store::{CacheEntryRecord, CatalogStore, CatalogStoreConfig};
use tauri::AppHandle;
use uuid::Uuid;

use crate::app_paths::app_cache_directory;
use crate::library_commands::catalog_database_path;

const DECODER_REVISION: u32 = 1;
const DEFAULT_PREVIEW_CACHE_BUDGET_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const ORPHAN_GRACE_PERIOD: Duration = Duration::from_hours(1);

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewSourceFingerprint {
    pub location_key: Uuid,
    pub file_id_key: NativeFileIdKey,
    pub byte_size: u64,
    pub modified_at_ms: i64,
}

pub fn schedule_preview_cache_maintenance(app: AppHandle) {
    let _maintenance_task = tauri::async_runtime::spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            maintain_preview_cache(&app, DEFAULT_PREVIEW_CACHE_BUDGET_BYTES)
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

pub fn persist_preview(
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
        DECODER_REVISION,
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
    catalog
        .upsert_cache_entry(&CacheEntryRecord {
            cache_key: format!(
                "{asset_id}:preview:{geometry_revision}:{}:srgb:decoder-{DECODER_REVISION}",
                lod.max(1)
            ),
            asset_id,
            representation: "preview".to_owned(),
            lod: u32::from(lod.max(1)),
            geometry_revision,
            color_space: "srgb".to_owned(),
            relative_path: relative_path.clone(),
            byte_size: outcome.entry.byte_size,
            source_location_key: Some(source.location_key),
            source_file_id_key: Some(source.file_id_key.clone()),
            source_byte_size: Some(source.byte_size),
            source_modified_at_ms: Some(source.modified_at_ms),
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

fn preview_cache_root(app: &AppHandle) -> Result<PathBuf, String> {
    app_cache_directory(app)
        .map(|directory| directory.join("preview-cache"))
        .map_err(|error| format!("failed to resolve Infinite Viewer cache directory: {error}"))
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

    use super::maintain_cache_store;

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
}
