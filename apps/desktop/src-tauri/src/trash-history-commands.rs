//! Redacted, bounded file-history IPC. Native mutation retains the scan permit.
use crate::library_commands::catalog_database_path;
use crate::library_watcher::LibraryWatchState;
#[cfg(target_os = "macos")]
use catalog_store::{CatalogStore, CatalogStoreConfig};
use catalog_store::{MAX_ACTIVE_TRASH_OPERATIONS, MAX_TERMINAL_TRASH_HISTORY};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryRequest {
    cursor: Option<Uuid>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    operation_id: Uuid,
    file_name: String,
    state: String,
    failure_code: Option<String>,
    updated_at_ms: i64,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    supported: bool,
    entries: Vec<HistoryEntry>,
    next_cursor: Option<Uuid>,
    total: usize,
    pending: usize,
    active: usize,
    capacity: usize,
    terminal_capacity: usize,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryAction {
    operation_id: Uuid,
    action: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryActionResult {
    applied: bool,
    restored: bool,
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects owned command arguments"
)]
pub async fn photo_read_trash_history(
    app: AppHandle,
    payload: HistoryRequest,
) -> Result<HistoryPage, String> {
    let database = catalog_database_path(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        {
            let store = CatalogStore::open(&CatalogStoreConfig::local_default(database))
                .map_err(|_| "trash history catalogue unavailable".to_owned())?;
            let page = store
                .trash_history(payload.cursor, 20)
                .map_err(|_| "trash history catalogue unavailable".to_owned())?;
            Ok(HistoryPage {
                supported: true,
                entries: page
                    .entries
                    .into_iter()
                    .map(|entry| HistoryEntry {
                        operation_id: entry.operation_id,
                        file_name: entry.file_name,
                        state: entry.state.code().to_owned(),
                        failure_code: entry.failure_code,
                        updated_at_ms: entry.updated_at_ms,
                    })
                    .collect(),
                next_cursor: page.next_cursor,
                total: page.total,
                pending: page.pending,
                active: page.active,
                capacity: MAX_ACTIVE_TRASH_OPERATIONS,
                terminal_capacity: MAX_TERMINAL_TRASH_HISTORY,
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (database, payload.cursor);
            Ok(HistoryPage {
                supported: false,
                entries: Vec::new(),
                next_cursor: None,
                total: 0,
                pending: 0,
                active: 0,
                capacity: MAX_ACTIVE_TRASH_OPERATIONS,
                terminal_capacity: MAX_TERMINAL_TRASH_HISTORY,
            })
        }
    })
    .await
    .map_err(|_| "history read stopped unexpectedly".to_owned())?
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects owned command arguments"
)]
pub async fn photo_apply_trash_history_action(
    app: AppHandle,
    payload: HistoryAction,
) -> Result<HistoryActionResult, String> {
    crate::native_work::run(app, |app| async move {
        if payload.operation_id.is_nil()
            || !matches!(payload.action.as_str(), "recover" | "restore" | "forget")
        {
            return Err("invalid trash history action".to_owned());
        }
        let permit = app.state::<LibraryWatchState>().acquire_scan_permit().await;
        let database = catalog_database_path(&app)?;
        tauri::async_runtime::spawn_blocking(move || {
            let _permit = permit;
            #[cfg(target_os = "macos")]
            {
                let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database))
                    .map_err(|_| "trash history catalogue unavailable".to_owned())?;
                let result = crate::trash_journal_host::history_action(
                    &mut store,
                    &crate::trash_journal_host::MacosTrashFilesystem,
                    payload.operation_id,
                    &payload.action,
                );
                // Details are persisted as redacted failure codes; no private path or receipt enters the response.
                Ok(HistoryActionResult {
                    applied: result.is_ok(),
                    restored: result.unwrap_or(false),
                })
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (database, payload);
                Err("durable trash history is unavailable on this platform".to_owned())
            }
        })
        .await
        .map_err(|_| "history action stopped unexpectedly".to_owned())?
    })
    .await
}
