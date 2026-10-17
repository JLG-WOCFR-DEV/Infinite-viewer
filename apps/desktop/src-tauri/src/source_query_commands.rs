use std::path::{Path, PathBuf};

use atlas_app::{
    ChosenSourcePayload, SourceFolderBatchPayload, SourceQueryItemPayload, SourceQueryItemsPayload,
    SourceQueryItemsRequestPayload, SourceQueryPagePayload, SourceQueryPageRequestPayload,
    SourceQueryPayload, SourceQuerySearchPagePayload, SourceQuerySearchRequestPayload,
    SourceQuerySelectionPayload, SourceQuerySelectionRequestPayload, SourceRemovalPayload,
    SourceScanDepthPayload, SourceScanGrantPayload,
};
use atlas_native_file_id::{NativeFileIdKey, NativeFileIdProbe, probe_path};
use catalog_store::{
    BrowseClassificationFilter, CatalogError, CatalogStore, CatalogStoreConfig, SourceQuery, SourceQueryPage,
    SourceQuerySearchRequest, SourceQuerySelectionRequest,
};
use library_scanner::ScanDepth;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

use crate::library_commands::{
    FolderBatchRegistration, LibraryScanState, browse_sort_from_payload, catalog_database_path,
    map_browse_asset, validate_label,
};

async fn with_catalog<T: Send + 'static>(
    app: &AppHandle,
    operation: impl FnOnce(&mut CatalogStore) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let database_path = catalog_database_path(app)?;
    tokio::task::spawn_blocking(move || {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        operation(&mut store)
    })
    .await
    .map_err(|error| format!("source query task failed: {error}"))?
}

struct ChosenSourceSnapshot {
    payload: ChosenSourcePayload,
    path: Option<PathBuf>,
    directory_file_id: Option<NativeFileIdKey>,
}

fn chosen_snapshots(store: &CatalogStore) -> Result<Vec<ChosenSourceSnapshot>, String> {
    store
        .chosen_sources()
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|source| {
            let path = match store.source_scan_path(source.root_id) {
                Ok(path) => Some(path),
                Err(CatalogError::RootNotFound(_)) => None,
                Err(error) => return Err(error.to_string()),
            };
            let depth = store
                .preferred_scan_depth(source.root_id)
                .map_err(|error| error.to_string())?;
            let directory_file_id = store
                .source_folder_identity(source.root_id)
                .map_err(|error| error.to_string())?
                .file_id_key;
            Ok(ChosenSourceSnapshot {
                path,
                directory_file_id,
                payload: ChosenSourcePayload {
                    root_id: source.root_id.to_string(),
                    name: source.name,
                    position: source.position,
                    chosen_at_ms: source.chosen_at_ms,
                    depth: match depth {
                        ScanDepth::Direct => SourceScanDepthPayload::Direct,
                        ScanDepth::Recursive => SourceScanDepthPayload::Recursive,
                    },
                    available: false,
                },
            })
        })
        .collect()
}

fn probe_chosen_snapshots(snapshots: Vec<ChosenSourceSnapshot>) -> Vec<ChosenSourcePayload> {
    snapshots
        .into_iter()
        .map(|mut snapshot| {
            snapshot.payload.available = snapshot
                .path
                .is_some_and(|path| {
                    path.is_dir()
                        && std::fs::read_dir(&path).is_ok()
                        && snapshot.directory_file_id.as_ref().is_none_or(|expected| {
                            matches!(probe_path(&path), Ok(NativeFileIdProbe::Supported(current)) if &current == expected)
                        })
                });
            snapshot.payload
        })
        .collect()
}

async fn finish_chosen_payloads(
    app: &AppHandle,
    snapshots: Vec<ChosenSourceSnapshot>,
) -> Result<Vec<ChosenSourcePayload>, String> {
    #[cfg(feature = "e2e")]
    let scans = app.state::<LibraryScanState>().inner().clone();
    #[cfg(not(feature = "e2e"))]
    let _ = app;
    tokio::task::spawn_blocking(move || {
        #[cfg(feature = "e2e")]
        scans.e2e_wait_source_availability(
            &snapshots
                .iter()
                .map(|snapshot| Uuid::parse_str(&snapshot.payload.root_id).map_err(|error| error.to_string()))
                .collect::<Result<Vec<_>, _>>()?,
        )?;
        Ok::<_, String>(probe_chosen_snapshots(snapshots))
    })
    .await
    .map_err(|error| format!("source availability task failed: {error}"))?
}

#[cfg(test)]
fn chosen_payloads(store: &CatalogStore) -> Result<Vec<ChosenSourcePayload>, String> {
    Ok(probe_chosen_snapshots(chosen_snapshots(store)?))
}

fn map_query(query: SourceQuery) -> SourceQueryPayload {
    SourceQueryPayload {
        query_id: query.query_id.to_string(),
        revision: query.revision,
        source_ids: query.source_ids.into_iter().map(|id| id.to_string()).collect(),
    }
}

fn map_page(page: SourceQueryPage) -> SourceQueryPagePayload {
    SourceQueryPagePayload {
        query_id: page.query_id.to_string(),
        revision: page.revision,
        offset: page.offset,
        total: page.total,
        catalog_total: page.catalog_total,
        items: page
            .items
            .into_iter()
            .map(|item| SourceQueryItemPayload {
                item_id: item.item_id.to_string(),
                asset: map_browse_asset(item.asset, item.layout_index),
            })
            .collect(),
    }
}

#[tauri::command]
pub async fn library_list_chosen_sources(app: AppHandle) -> Result<Vec<ChosenSourcePayload>, String> {
    finish_chosen_payloads(&app, with_catalog(&app, |store| chosen_snapshots(store)).await?).await
}

#[tauri::command]
pub async fn library_remove_chosen_source(
    app: AppHandle,
    root_id: Uuid,
) -> Result<SourceRemovalPayload, String> {
    crate::native_work::run(app, |app| async move {
        let scans = app.state::<LibraryScanState>().inner().clone();
        let source_change = scans.acquire_source_change_permit().await;
        let identity = with_catalog(&app, move |store| {
            if !store
                .chosen_sources()
                .map_err(|error| error.to_string())?
                .iter()
                .any(|source| source.root_id == root_id)
            {
                return Ok(None);
            }
            store
                .source_folder_identity(root_id)
                .map(Some)
                .map_err(|error| error.to_string())
        })
        .await?;
        let Some(identity) = identity else {
            let snapshots = with_catalog(&app, |store| chosen_snapshots(store)).await?;
            drop(source_change);
            return Ok(SourceRemovalPayload {
                root_id: root_id.to_string(),
                removed: false,
                watch_stopped: false,
                cancelled_scan_count: 0,
                discarded_grant_count: 0,
                chosen_sources: finish_chosen_payloads(&app, snapshots).await?,
            });
        };
        let mut watch_retirement = app
            .state::<crate::library_watcher::LibraryWatchState>()
            .retire_source(root_id)?;
        let removal = scans.begin_source_removal(root_id, &identity)?;
        let watch_stopped = watch_retirement.watch_stopped;
        let cleanup = watch_retirement.take_cleanup();
        tokio::task::spawn_blocking(move || drop(cleanup))
            .await
            .map_err(|error| format!("source watcher stop task failed: {error}"))?;
        let (removed, chosen_sources) = with_catalog(&app, move |store| {
            let removed = store
                .remove_chosen_source(root_id, epoch_ms()?)
                .map_err(|error| error.to_string())?;
            Ok((removed, chosen_snapshots(store)?))
        })
        .await?;
        let cancelled_scan_count = removal.cancelled_scan_count;
        let discarded_grant_count = removal.discarded_grant_count;
        drop(removal);
        drop(watch_retirement);
        drop(source_change);
        Ok(SourceRemovalPayload {
            root_id: root_id.to_string(),
            removed,
            watch_stopped,
            cancelled_scan_count,
            discarded_grant_count,
            chosen_sources: finish_chosen_payloads(&app, chosen_sources).await?,
        })
    })
    .await
}

#[tauri::command]
pub async fn library_choose_catalog_sources(
    app: AppHandle,
    source_ids: Vec<Uuid>,
) -> Result<Vec<ChosenSourcePayload>, String> {
    crate::native_work::run(app, |app| async move {
        let scans = app.state::<LibraryScanState>().inner().clone();
        let source_change = scans.acquire_source_change_permit().await;
        let snapshots = with_catalog(&app, move |store| {
            // The caller supplies existing opaque root identities, never a filesystem path.
            // Core validation rejects duplicates and oversized batches atomically.
            if source_ids.is_empty() || source_ids.len() > 24 {
                return Err("choose between 1 and 24 distinct catalogue sources".to_owned());
            }
            let sources = source_ids
                .iter()
                .map(|id| {
                    let path = store.source_scan_path(*id).map_err(|error| error.to_string())?;
                    Ok((*id, display_name(&path)))
                })
                .collect::<Result<Vec<_>, String>>()?;
            store
                .choose_sources(&sources, epoch_ms()?)
                .map_err(|error| error.to_string())?;
            chosen_snapshots(store)
        })
        .await?;
        drop(source_change);
        finish_chosen_payloads(&app, snapshots).await
    })
    .await
}

pub fn display_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map_or_else(|| "Source".to_owned(), |name| name.to_string_lossy().into_owned());
    let name = name
        .chars()
        .filter(|character| !character.is_control())
        .take(80)
        .collect::<String>();
    if name.trim().is_empty() {
        "Source".to_owned()
    } else {
        name.trim().to_owned()
    }
}

#[tauri::command]
pub async fn library_choose_folders(
    app: AppHandle,
    state: State<'_, LibraryScanState>,
) -> Result<Option<crate::source_intake::SourceFolderIntake>, String> {
    let viewer_open_revision = app
        .state::<crate::viewer_commands::ViewerSessionState>()
        .begin_open()?;
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let Some(selected) = app
            .dialog()
            .file()
            .set_title("Ajouter des dossiers à Infinite Viewer")
            .blocking_pick_folders()
        else {
            return Ok(None);
        };
        let _activity = crate::native_work::admission(&app).activity()?;
        let paths = selected
            .into_iter()
            .map(|selected| {
                selected
                    .into_path()
                    .map_err(|_| "Le dossier choisi n’est pas disponible.".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()?;
        state.grant_folder_batch(&paths).map(|grant| {
            Some(crate::source_intake::SourceFolderIntake {
                batch_grant_id: grant,
                viewer_open_revision,
            })
        })
    })
    .await
    .map_err(|error| format!("folder picker task failed: {error}"))?
}

#[tauri::command]
pub async fn library_prepare_source_folders(
    app: AppHandle,
    batch_grant_id: Uuid,
) -> Result<SourceFolderBatchPayload, String> {
    crate::native_work::run(app, |app| async move {
        let state_app = app.clone();
        let state = state_app.state::<LibraryScanState>();
        let state = state.inner().clone();
        let preparation_state = state.clone();
        let registration =
            tokio::task::spawn_blocking(move || preparation_state.prepare_folder_batch(batch_grant_id))
                .await
                .map_err(|error| format!("folder validation task failed: {error}"))??;
        let source_change = state.acquire_source_change_permit().await;
        let (mut payload, snapshots) = with_catalog(&app, move |store| {
            prepare_validated_source_folders(store, &state, &registration, batch_grant_id)
        })
        .await?;
        drop(source_change);
        payload.chosen_sources = finish_chosen_payloads(&app, snapshots).await?;
        Ok(payload)
    })
    .await
}

#[cfg(test)]
fn prepare_source_folders(
    store: &mut CatalogStore,
    state: &LibraryScanState,
    batch_grant_id: Uuid,
) -> Result<SourceFolderBatchPayload, String> {
    let registration = state.prepare_folder_batch(batch_grant_id)?;
    let (mut payload, snapshots) =
        prepare_validated_source_folders(store, state, &registration, batch_grant_id)?;
    payload.chosen_sources = probe_chosen_snapshots(snapshots);
    Ok(payload)
}

fn prepare_validated_source_folders(
    store: &mut CatalogStore,
    state: &LibraryScanState,
    registration: &FolderBatchRegistration,
    batch_grant_id: Uuid,
) -> Result<(SourceFolderBatchPayload, Vec<ChosenSourceSnapshot>), String> {
    let (batch, grants) = state.admit_validated_folder_batch(store, registration, epoch_ms()?)?;
    let snapshots = chosen_snapshots(store)?;
    let scan_grants = batch
        .source_ids
        .iter()
        .zip(grants)
        .map(|(root_id, folder_grant_id)| {
            let depth = store
                .preferred_scan_depth(*root_id)
                .map_err(|error| error.to_string())?;
            Ok(SourceScanGrantPayload {
                root_id: root_id.to_string(),
                folder_grant_id: folder_grant_id.to_string(),
                depth: match depth {
                    ScanDepth::Direct => SourceScanDepthPayload::Direct,
                    ScanDepth::Recursive => SourceScanDepthPayload::Recursive,
                },
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((
        SourceFolderBatchPayload {
            batch_grant_id: batch_grant_id.to_string(),
            source_ids: batch.source_ids.into_iter().map(|id| id.to_string()).collect(),
            chosen_sources: Vec::new(),
            scan_grants,
        },
        snapshots,
    ))
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects owned State into command arguments"
)]
pub fn library_discard_folder_grant(
    folder_grant_id: Uuid,
    state: State<'_, LibraryScanState>,
) -> Result<bool, String> {
    state.discard_folder_grant(folder_grant_id)
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects owned State and deserializes owned fixture paths; this command is absent from production builds"
)]
pub fn library_e2e_grant_folders(
    state: State<'_, LibraryScanState>,
    paths: Vec<std::path::PathBuf>,
) -> Result<String, String> {
    state.grant_folder_batch(&paths).map(|id| id.to_string())
}

#[tauri::command]
pub async fn library_create_source_query(
    app: AppHandle,
    source_ids: Vec<Uuid>,
) -> Result<SourceQueryPayload, String> {
    crate::native_work::run(app, |app| async move {
        with_catalog(&app, move |store| {
            store
                .create_source_query(&source_ids, epoch_ms()?)
                .map(map_query)
                .map_err(|error| error.to_string())
        })
        .await
    })
    .await
}

#[tauri::command]
pub async fn library_read_source_query(app: AppHandle, query_id: Uuid) -> Result<SourceQueryPayload, String> {
    with_catalog(&app, move |store| {
        store
            .source_query(query_id)
            .map(map_query)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn library_set_source_query_members(
    app: AppHandle,
    query_id: Uuid,
    expected_revision: u64,
    source_ids: Vec<Uuid>,
) -> Result<SourceQueryPayload, String> {
    crate::native_work::run(app, |app| async move {
        let scans = app.state::<LibraryScanState>().inner().clone();
        let source_change = scans.acquire_source_change_permit().await;
        let result = with_catalog(&app, move |store| {
            store
                .set_source_query_members(query_id, expected_revision, &source_ids, epoch_ms()?)
                .map(map_query)
                .map_err(|error| error.to_string())
        })
        .await;
        drop(source_change);
        result
    })
    .await
}

#[tauri::command]
pub async fn library_browse_source_query(
    app: AppHandle,
    payload: SourceQueryPageRequestPayload,
) -> Result<SourceQueryPagePayload, String> {
    with_catalog(&app, move |store| query_page_request(store, payload)).await
}

fn query_page_request(
    store: &mut CatalogStore,
    payload: SourceQueryPageRequestPayload,
) -> Result<SourceQueryPagePayload, String> {
    validate_label(payload.filter.label.as_deref())?;
    let query_id = Uuid::parse_str(&payload.query_id).map_err(|error| error.to_string())?;
    let filter = BrowseClassificationFilter {
        minimum_rating: payload.filter.minimum_rating,
        favorite_only: payload.filter.favorite_only,
        label: payload.filter.label,
    };
    store
        .source_query_page(
            query_id,
            payload.expected_revision,
            &filter,
            browse_sort_from_payload(payload.sort),
            payload.offset,
            payload.limit,
        )
        .map(map_page)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn library_reconcile_source_query_selection(
    app: AppHandle,
    payload: SourceQuerySelectionRequestPayload,
) -> Result<SourceQuerySelectionPayload, String> {
    with_catalog(&app, move |store| query_selection_request(store, payload)).await
}

fn query_selection_request(
    store: &mut CatalogStore,
    payload: SourceQuerySelectionRequestPayload,
) -> Result<SourceQuerySelectionPayload, String> {
    validate_label(payload.filter.label.as_deref())?;
    let parse = |value: &str| Uuid::parse_str(value).map_err(|error| error.to_string());
    let ids = payload
        .selected_item_ids
        .iter()
        .map(|id| parse(id))
        .collect::<Result<Vec<_>, _>>()?;
    let filter = BrowseClassificationFilter {
        minimum_rating: payload.filter.minimum_rating,
        favorite_only: payload.filter.favorite_only,
        label: payload.filter.label,
    };
    let result = store
        .reconcile_source_query_selection(SourceQuerySelectionRequest {
            query_id: parse(&payload.query_id)?,
            expected_revision: payload.expected_revision,
            filter: &filter,
            sort: browse_sort_from_payload(payload.sort),
            selected_item_ids: &ids,
            active_item_id: payload.active_item_id.as_deref().map(parse).transpose()?,
            selection_anchor_item_id: payload
                .selection_anchor_item_id
                .as_deref()
                .map(parse)
                .transpose()?,
            fallback_index: payload.fallback_index,
        })
        .map_err(|error| error.to_string())?;
    Ok(SourceQuerySelectionPayload {
        query_id: result.query_id.to_string(),
        revision: result.revision,
        total: result.total,
        selected_item_ids: result.selected_item_ids.iter().map(ToString::to_string).collect(),
        active_item_id: result.active_item_id.map(|id| id.to_string()),
        active_index: result.active_index,
        selection_anchor_item_id: result.selection_anchor_item_id.map(|id| id.to_string()),
    })
}

#[tauri::command]
pub async fn library_search_source_query(
    app: AppHandle,
    payload: SourceQuerySearchRequestPayload,
) -> Result<SourceQuerySearchPagePayload, String> {
    with_catalog(&app, move |store| query_search_request(store, payload)).await
}

fn query_search_request(
    store: &mut CatalogStore,
    payload: SourceQuerySearchRequestPayload,
) -> Result<SourceQuerySearchPagePayload, String> {
    validate_label(payload.filter.label.as_deref())?;
    let query_id = Uuid::parse_str(&payload.query_id).map_err(|error| error.to_string())?;
    let filter = BrowseClassificationFilter {
        minimum_rating: payload.filter.minimum_rating,
        favorite_only: payload.filter.favorite_only,
        label: payload.filter.label,
    };
    let page = store
        .search_source_query(SourceQuerySearchRequest {
            query_id,
            expected_revision: payload.expected_revision,
            query: &payload.query,
            filter: &filter,
            sort: browse_sort_from_payload(payload.sort),
            offset: payload.offset,
            limit: payload.limit,
        })
        .map_err(|error| error.to_string())?;
    Ok(SourceQuerySearchPagePayload {
        query_id: page.query_id.to_string(),
        revision: page.revision,
        query: page.query,
        offset: page.offset,
        total: page.total,
        context_total: page.context_total,
        catalog_total: page.catalog_total,
        items: page
            .items
            .into_iter()
            .map(|item| SourceQueryItemPayload {
                item_id: item.item_id.to_string(),
                asset: map_browse_asset(item.asset, item.layout_index),
            })
            .collect(),
    })
}

#[tauri::command]
pub async fn library_read_source_query_items(
    app: AppHandle,
    payload: SourceQueryItemsRequestPayload,
) -> Result<SourceQueryItemsPayload, String> {
    with_catalog(&app, move |store| query_items_request(store, payload)).await
}

fn query_items_request(
    store: &mut CatalogStore,
    payload: SourceQueryItemsRequestPayload,
) -> Result<SourceQueryItemsPayload, String> {
    if payload.item_ids.is_empty() || payload.item_ids.len() > 5_000 {
        return Err(CatalogError::InvalidSourceQueryItems.to_string());
    }
    validate_label(payload.filter.label.as_deref())?;
    let query_id = Uuid::parse_str(&payload.query_id).map_err(|error| error.to_string())?;
    let item_ids = payload
        .item_ids
        .iter()
        .map(|id| Uuid::parse_str(id).map_err(|error| error.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let filter = BrowseClassificationFilter {
        minimum_rating: payload.filter.minimum_rating,
        favorite_only: payload.filter.favorite_only,
        label: payload.filter.label,
    };
    let items = store
        .source_query_items(
            query_id,
            payload.expected_revision,
            &filter,
            browse_sort_from_payload(payload.sort),
            &item_ids,
        )
        .map_err(|error| error.to_string())?;
    Ok(SourceQueryItemsPayload {
        query_id: query_id.to_string(),
        revision: payload.expected_revision,
        items: items
            .into_iter()
            .map(|item| SourceQueryItemPayload {
                item_id: item.item_id.to_string(),
                asset: map_browse_asset(item.asset, item.layout_index),
            })
            .collect(),
    })
}

fn epoch_ms() -> Result<i64, String> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| error.to_string())?;
    i64::try_from(elapsed.as_millis()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use catalog_store::{AssetLocationRecord, AssetRecord, BrowseSort, RootRecord};

    #[test]
    fn batch_response_is_opaque_and_reuses_existing_sources_in_caller_order()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        std::fs::create_dir(&first)?;
        std::fs::create_dir(&second)?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let root_id = Uuid::new_v4();
        store.upsert_root(&RootRecord {
            id: root_id,
            path: first.canonicalize()?,
            volume_id: None,
            created_at: 1,
        })?;
        store.set_preferred_scan_depth(root_id, ScanDepth::Recursive)?;
        let state = LibraryScanState::default();
        let token = state.grant_folder_batch(&[second, first])?;
        let batch = prepare_source_folders(&mut store, &state, token)?;
        assert_eq!(batch.batch_grant_id, token.to_string());
        assert_eq!(batch.source_ids[1], root_id.to_string());
        assert_eq!(
            batch
                .scan_grants
                .iter()
                .map(|grant| &grant.root_id)
                .collect::<Vec<_>>(),
            batch.source_ids.iter().collect::<Vec<_>>()
        );
        assert_eq!(batch.scan_grants[1].depth, SourceScanDepthPayload::Recursive);
        assert!(batch.chosen_sources.iter().all(|source| source.available));
        assert!(prepare_source_folders(&mut store, &state, token).is_err());
        let json = serde_json::to_string(&batch)?;
        assert!(!json.contains(&directory.path().to_string_lossy().to_string()));
        assert!(!json.contains("pathKey"));
        assert!(!json.contains("absolutePath"));
        for grant in batch.scan_grants {
            assert!(state.discard_folder_grant(Uuid::parse_str(&grant.folder_grant_id)?)?);
        }
        Ok(())
    }

    #[test]
    fn unverifiable_chosen_source_remains_visible_with_its_preference()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("folder");
        std::fs::create_dir(&path)?;
        let state = LibraryScanState::default();
        let mut store = CatalogStore::open_in_memory(false)?;
        let token = state.grant_folder_batch(std::slice::from_ref(&path))?;
        let batch = prepare_source_folders(&mut store, &state, token)?;
        let root = Uuid::parse_str(&batch.source_ids[0])?;
        store.set_preferred_scan_depth(root, ScanDepth::Recursive)?;
        std::fs::rename(&path, directory.path().join("old"))?;
        std::fs::create_dir(&path)?;
        let token = state.grant_folder_batch(std::slice::from_ref(&path))?;
        let replacement = prepare_source_folders(&mut store, &state, token)?;
        let old = replacement
            .chosen_sources
            .iter()
            .find(|source| source.root_id == root.to_string())
            .ok_or("missing old source")?;
        // Directory replacement is detectable where the platform supplies file identity.
        if replacement.source_ids[0] != root.to_string() {
            assert!(!old.available);
            assert_eq!(old.depth, SourceScanDepthPayload::Recursive);
        }
        Ok(())
    }

    #[test]
    fn chosen_source_checks_directory_identity_before_readmission_and_recovers_original()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("folder");
        let parked = directory.path().join("parked-original");
        std::fs::create_dir(&path)?;
        let state = LibraryScanState::default();
        let mut store = CatalogStore::open_in_memory(false)?;
        let token = state.grant_folder_batch(std::slice::from_ref(&path))?;
        let batch = prepare_source_folders(&mut store, &state, token)?;
        let root = Uuid::parse_str(&batch.source_ids[0])?;
        store.set_preferred_scan_depth(root, ScanDepth::Recursive)?;
        let identity = store.source_folder_identity(root)?;
        assert!(
            identity.file_id_key.is_some(),
            "fixture requires native directory identity"
        );
        assert!(chosen_payloads(&store)?[0].available);
        std::fs::rename(&path, &parked)?;
        let absent = chosen_payloads(&store)?;
        assert!(!absent[0].available);
        std::fs::create_dir(&path)?;
        let replaced = chosen_payloads(&store)?;
        assert!(
            !replaced[0].available,
            "a readable replacement must not impersonate the chosen directory"
        );
        assert_eq!(replaced[0].root_id, root.to_string());
        assert_eq!(replaced[0].depth, SourceScanDepthPayload::Recursive);
        assert_eq!(store.source_folder_identity(root)?, identity);
        std::fs::remove_dir(&path)?;
        std::fs::rename(&parked, &path)?;
        let restored = chosen_payloads(&store)?;
        assert!(restored[0].available);
        assert_eq!(restored[0].root_id, root.to_string());
        assert_eq!(restored[0].depth, SourceScanDepthPayload::Recursive);
        Ok(())
    }

    #[test]
    fn unsupported_query_label_is_rejected_before_resolving_a_query() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut store = CatalogStore::open_in_memory(false)?;
        let request = SourceQueryPageRequestPayload {
            query_id: Uuid::new_v4().to_string(),
            expected_revision: 0,
            filter: atlas_app::BrowseClassificationFilterPayload {
                minimum_rating: None,
                favorite_only: false,
                label: Some("orange".to_owned()),
            },
            sort: atlas_app::BrowseSortPayload::default(),
            offset: 0,
            limit: 20,
        };
        assert_eq!(
            query_page_request(&mut store, request).err().as_deref(),
            Some("unsupported asset label: orange")
        );
        Ok(())
    }

    #[test]
    fn native_query_dto_keeps_catalogue_identity_and_drops_absolute_path_evidence()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let root = Uuid::new_v4();
        let asset = Uuid::new_v4();
        store.upsert_root(&RootRecord {
            id: root,
            path: directory.path().join("private-source"),
            volume_id: None,
            created_at: 1,
        })?;
        store.upsert_asset(&AssetRecord {
            id: asset,
            content_hash: None,
            media_type: "image/png".to_owned(),
            width: Some(8),
            height: Some(8),
            captured_at: None,
            rating: 0,
            favorite: false,
            label: None,
            missing: false,
            geometry_revision: 0,
            created_at: 1,
            updated_at: 1,
        })?;
        store.upsert_asset_location(&AssetLocationRecord {
            asset_id: asset,
            root_id: root,
            relative_path: "image.png".into(),
            file_id: None,
            byte_size: 1,
            modified_at: 1,
            last_seen_at: 1,
        })?;
        store.replace_search_document(&catalog_store::SearchDocument {
            asset_id: asset,
            file_name: "image.png".to_owned(),
            path: "image.png".to_owned(),
            tags: String::new(),
            metadata: String::new(),
        })?;
        store.choose_sources(&[(root, "Private source".to_owned())], 1)?;
        assert!(!chosen_payloads(&store)?[0].available);
        let query = store.create_source_query(&[root], 1)?;
        let page = store.source_query_page(
            query.query_id,
            query.revision,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
            0,
            20,
        )?;
        let dto = map_page(page);
        assert_eq!(dto.items[0].asset.root_id, root.to_string());
        assert_ne!(dto.items[0].asset.root_id, dto.query_id);
        assert_ne!(dto.items[0].item_id, dto.items[0].asset.location_key);
        let serialized = serde_json::to_string(&dto)?;
        assert!(!serialized.contains("absolutePath"));
        assert!(!serialized.contains("private-source"));
        assert!(!serialized.contains("pathKey"));
        let search = query_search_request(
            &mut store,
            SourceQuerySearchRequestPayload {
                query_id: dto.query_id.clone(),
                expected_revision: dto.revision,
                query: "image".to_owned(),
                filter: atlas_app::BrowseClassificationFilterPayload {
                    minimum_rating: None,
                    favorite_only: false,
                    label: None,
                },
                sort: atlas_app::BrowseSortPayload::default(),
                offset: 0,
                limit: 40,
            },
        )?;
        assert_eq!(search.items, dto.items);
        assert_eq!(search.context_total, 1);
        assert_selection_dto_private(&mut store, &dto)?;
        let serialized = serde_json::to_string(&search)?;
        for forbidden in ["private-source", "absolutePath", "pathKey", "base64", "pixels"] {
            assert!(!serialized.contains(forbidden));
        }
        let request = SourceQueryItemsRequestPayload {
            query_id: dto.query_id.clone(),
            expected_revision: dto.revision,
            filter: atlas_app::BrowseClassificationFilterPayload {
                minimum_rating: None,
                favorite_only: false,
                label: None,
            },
            sort: atlas_app::BrowseSortPayload::default(),
            item_ids: vec![dto.items[0].item_id.clone()],
        };
        let selection = query_items_request(&mut store, request.clone())?;
        assert_eq!(selection.items, dto.items);
        let serialized = serde_json::to_string(&selection)?;
        assert!(!serialized.contains("private-source"));
        assert!(!serialized.contains("pathKey"));
        assert!(
            query_items_request(
                &mut store,
                SourceQueryItemsRequestPayload {
                    item_ids: vec![dto.items[0].asset.location_key.clone()],
                    ..request.clone()
                }
            )
            .is_err()
        );
        assert!(
            query_items_request(
                &mut store,
                SourceQueryItemsRequestPayload {
                    expected_revision: dto.revision + 1,
                    ..request
                }
            )
            .is_err()
        );
        Ok(())
    }
    fn assert_selection_dto_private(
        store: &mut CatalogStore,
        dto: &SourceQueryPagePayload,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let restored = query_selection_request(
            store,
            SourceQuerySelectionRequestPayload {
                query_id: dto.query_id.clone(),
                expected_revision: dto.revision,
                filter: atlas_app::BrowseClassificationFilterPayload {
                    minimum_rating: None,
                    favorite_only: false,
                    label: None,
                },
                sort: atlas_app::BrowseSortPayload::default(),
                selected_item_ids: vec![dto.items[0].item_id.clone()],
                active_item_id: Some(dto.items[0].item_id.clone()),
                selection_anchor_item_id: Some(dto.items[0].item_id.clone()),
                fallback_index: Some(0),
            },
        )?;
        assert_eq!(restored.selected_item_ids, [dto.items[0].item_id.clone()]);
        let identity_json = serde_json::to_string(&restored)?;
        for forbidden in [
            "private-source",
            "absolutePath",
            "pathKey",
            "fileName",
            "pixels",
            "base64",
        ] {
            assert!(!identity_json.contains(forbidden));
        }
        Ok(())
    }
}
