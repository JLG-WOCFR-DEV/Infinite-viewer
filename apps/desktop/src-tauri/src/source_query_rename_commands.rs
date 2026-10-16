//! Read-only aggregate journal commands; query identity is never a root capability.

use atlas_rename_core::RenameOperationLineage;
use atlas_rename_runtime::{SourceQueryRenameReport, source_query_rename_operation_report};
use catalog_store::{
    CatalogStore, CatalogStoreConfig, SourceQueryRenameCursor, UserRenameOperation, UserRenameOperationAction,
};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use uuid::Uuid;

use crate::library_commands::catalog_database_path;
use crate::rename_commands::{
    RenameCommandError, parse_query_uuid, rename_entry_state_payload, rename_operation_state_payload,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceQueryRenameListPayload {
    query_id: String,
    limit: Option<usize>,
    cursor: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceQueryRenameStatusPayload {
    query_id: String,
    operation_id: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceQueryRenameSummaryPayload {
    query_id: String,
    operation_id: String,
    kind: &'static str,
    parent_operation_id: Option<String>,
    state: &'static str,
    entry_count: usize,
    revision: String,
    created_at_ms: String,
    updated_at_ms: String,
    available_action: Option<&'static str>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceQueryRenamePagePayload {
    query_id: String,
    operations: Vec<SourceQueryRenameSummaryPayload>,
    next_cursor: Option<String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceQueryRenameReportEntryPayload {
    root_id: String,
    entry_index: usize,
    asset_id: String,
    location_key: String,
    source_name: String,
    target_name: String,
    state: &'static str,
    updated_at_ms: String,
    attention_required: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceQueryRenameReportPayload {
    query_id: String,
    operation_id: String,
    state: &'static str,
    revision: String,
    updated_at_ms: String,
    attention_required: bool,
    entry_count: usize,
    entries: Vec<SourceQueryRenameReportEntryPayload>,
}

fn summary_payload(query_id: Uuid, operation: UserRenameOperation) -> SourceQueryRenameSummaryPayload {
    let (kind, parent_operation_id) = match operation.lineage {
        RenameOperationLineage::Legacy => ("legacy", None),
        RenameOperationLineage::Forward => ("forward", None),
        RenameOperationLineage::Undo { parent_operation_id } => {
            ("undo", Some(parent_operation_id.to_string()))
        }
    };
    SourceQueryRenameSummaryPayload {
        query_id: query_id.to_string(),
        operation_id: operation.operation_id.to_string(),
        kind,
        parent_operation_id,
        state: rename_operation_state_payload(operation.state),
        entry_count: operation.entry_count,
        revision: operation.revision.to_string(),
        created_at_ms: operation.created_at_ms.to_string(),
        updated_at_ms: operation.updated_at_ms.to_string(),
        available_action: match operation.action {
            UserRenameOperationAction::Undo => Some("undo"),
            UserRenameOperationAction::Resume => Some("resume"),
            UserRenameOperationAction::ReviewSourceQuery => Some("reviewSourceQuery"),
            UserRenameOperationAction::None | UserRenameOperationAction::ReviewRoot => None,
        },
    }
}

fn report_payload(report: SourceQueryRenameReport) -> SourceQueryRenameReportPayload {
    SourceQueryRenameReportPayload {
        query_id: report.query_id.to_string(),
        operation_id: report.operation_id.to_string(),
        state: rename_operation_state_payload(report.state),
        revision: report.revision.to_string(),
        updated_at_ms: report.updated_at_ms.to_string(),
        attention_required: report.attention_required,
        entry_count: report.entries.len(),
        entries: report
            .entries
            .into_iter()
            .map(|entry| SourceQueryRenameReportEntryPayload {
                root_id: entry.root_id.to_string(),
                entry_index: entry.entry.entry_index,
                asset_id: entry.entry.asset_id.to_string(),
                location_key: entry.entry.location_id.to_string(),
                source_name: entry.entry.source_name,
                target_name: entry.entry.target_name,
                state: rename_entry_state_payload(entry.entry.state),
                updated_at_ms: entry.entry.updated_at_ms.to_string(),
                attention_required: entry.entry.attention_required,
            })
            .collect(),
    }
}

async fn with_catalog<T: Send + 'static>(
    app: &AppHandle,
    operation: impl FnOnce(&mut CatalogStore) -> Result<T, RenameCommandError> + Send + 'static,
) -> Result<T, RenameCommandError> {
    let path = catalog_database_path(app).map_err(|_| RenameCommandError::unavailable())?;
    tokio::task::spawn_blocking(move || {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path))
            .map_err(|_| RenameCommandError::unavailable())?;
        operation(&mut store)
    })
    .await
    .map_err(|_| RenameCommandError::unavailable())?
}

#[derive(Clone, Copy)]
struct HistoryRequest {
    query_id: Uuid,
    limit: usize,
    cursor: Option<SourceQueryRenameCursor>,
}

fn parse_history_request(
    payload: &SourceQueryRenameListPayload,
) -> Result<HistoryRequest, RenameCommandError> {
    let query_id = parse_query_uuid(&payload.query_id)?;
    let limit = payload.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return Err(RenameCommandError::invalid_request());
    }
    let cursor = payload
        .cursor
        .as_deref()
        .map(|token| SourceQueryRenameCursor::decode_token(query_id, token))
        .transpose()
        .map_err(|_| RenameCommandError::invalid_request())?;
    Ok(HistoryRequest {
        query_id,
        limit,
        cursor,
    })
}

fn read_history(
    store: &CatalogStore,
    request: HistoryRequest,
) -> Result<SourceQueryRenamePagePayload, RenameCommandError> {
    let HistoryRequest {
        query_id,
        limit,
        cursor,
    } = request;
    let page = store
        .list_source_query_rename_operations(query_id, cursor, limit)
        .map_err(|_| RenameCommandError::unavailable())?;
    Ok(SourceQueryRenamePagePayload {
        query_id: query_id.to_string(),
        operations: page
            .operations
            .into_iter()
            .map(|operation| summary_payload(query_id, operation))
            .collect(),
        next_cursor: page.next_cursor.map(SourceQueryRenameCursor::encode_token),
    })
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri owns the command arguments")]
pub async fn rename_source_query_operations_list(
    app: AppHandle,
    payload: SourceQueryRenameListPayload,
) -> Result<SourceQueryRenamePagePayload, RenameCommandError> {
    let request = parse_history_request(&payload)?;
    with_catalog(&app, move |store| read_history(store, request)).await
}
#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri owns the command arguments")]
pub async fn rename_source_query_operation_status(
    app: AppHandle,
    payload: SourceQueryRenameStatusPayload,
) -> Result<Option<SourceQueryRenameSummaryPayload>, RenameCommandError> {
    let query_id = parse_query_uuid(&payload.query_id)?;
    let operation_id = parse_query_uuid(&payload.operation_id)?;
    with_catalog(&app, move |store| {
        store
            .source_query_rename_operation_status(query_id, operation_id)
            .map(|operation| operation.map(|operation| summary_payload(query_id, operation)))
            .map_err(|_| RenameCommandError::unavailable())
    })
    .await
}
#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri owns the command arguments")]
pub async fn rename_source_query_operation_report(
    app: AppHandle,
    payload: SourceQueryRenameStatusPayload,
) -> Result<Option<SourceQueryRenameReportPayload>, RenameCommandError> {
    let query_id = parse_query_uuid(&payload.query_id)?;
    let operation_id = parse_query_uuid(&payload.operation_id)?;
    with_catalog(&app, move |store| {
        source_query_rename_operation_report(store, query_id, operation_id)
            .map(|report| report.map(report_payload))
            .map_err(|_| RenameCommandError::unavailable())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_rename_core::{RenameOperationState, SourceQueryRenameContext};
    use atlas_rename_runtime::{
        BatchRenameSelection, SystemJournalClock, execute_prepared_rename, prepare_source_query_batch_rename,
    };
    use library_scanner::{ScanOptions, scan_root};

    #[test]
    fn history_requests_refuse_root_fields_nils_foreign_cursors_and_unbounded_pages()
    -> Result<(), Box<dyn std::error::Error>> {
        let query_id = Uuid::new_v4();
        let operation_id = Uuid::new_v4();
        for value in [
            serde_json::json!({"rootId": query_id}),
            serde_json::json!({"queryId": query_id,"rootId":query_id}),
        ] {
            assert!(serde_json::from_value::<SourceQueryRenameListPayload>(value).is_err());
        }
        for (query, limit, cursor) in [
            (Uuid::nil(), 25, None),
            (query_id, 0, None),
            (query_id, 101, None),
            (
                query_id,
                25,
                Some(format!(
                    "ivq1_{}_10_{}",
                    Uuid::new_v4().simple(),
                    operation_id.simple()
                )),
            ),
            (query_id, 25, Some(format!("ivr1_{}", "0".repeat(80)))),
        ] {
            let result = parse_history_request(&SourceQueryRenameListPayload {
                query_id: query.to_string(),
                limit: Some(limit),
                cursor,
            });
            let Err(error) = result else {
                return Err("invalid history request was accepted".into());
            };
            assert_eq!(serde_json::to_value(error)?["code"], "invalidRequest");
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn query_payload_keeps_actual_roots_after_source_removal_without_native_capabilities()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let mut roots = Vec::new();
        let mut selections = Vec::new();
        for name in ["first", "second"] {
            let path = directory.path().join(name);
            std::fs::create_dir(&path)?;
            image::ImageBuffer::from_pixel(7, 5, image::Rgba([11_u8, 23, 37, 255]))
                .save(path.join("before.png"))?;
            let root_id = store
                .apply_scan_report(&scan_root(&path, ScanOptions::default())?)?
                .root_id;
            let asset = store.list_browse_assets(root_id, 0, 1)?.assets[0].clone();
            roots.push(root_id);
            selections.push(BatchRenameSelection {
                asset_id: asset.asset_id,
                location_id: asset.location_key,
            });
        }
        store.choose_sources(&[(roots[0], "First".into()), (roots[1], "Second".into())], 1)?;
        let query = store.create_source_query(&roots, 1)?;
        let operation = prepare_source_query_batch_rename(
            &store,
            SourceQueryRenameContext {
                query_id: query.query_id,
                expected_revision: query.revision,
            },
            &selections,
            &["after-", "{seq:00}", ".", "{ext}"].concat(),
            Uuid::new_v4(),
            10,
        )?
        .into_operation();
        execute_prepared_rename(&mut store, &operation, &mut SystemJournalClock)?;
        store.remove_chosen_source(roots[0], 20)?;
        store.remove_chosen_source(roots[1], 21)?;
        let request = parse_history_request(&SourceQueryRenameListPayload {
            query_id: query.query_id.to_string(),
            limit: None,
            cursor: None,
        })
        .map_err(|_| "history request rejected")?;
        let page = read_history(&store, request).map_err(|_| "query history rejected")?;
        let value = serde_json::to_value(page)?;
        assert_eq!(value["queryId"], query.query_id.to_string());
        assert_eq!(value["operations"][0]["availableAction"], "undo");
        assert!(value["operations"][0].get("rootId").is_none());
        assert!(
            store
                .list_user_rename_operations(roots[0], None, 10)?
                .operations
                .is_empty()
        );
        let report =
            source_query_rename_operation_report(&mut store, query.query_id, operation.operation_id())?
                .ok_or("missing report")?;
        assert_eq!(report.state, RenameOperationState::Completed);
        let value = serde_json::to_value(report_payload(report))?;
        assert_eq!(value["entries"][0]["rootId"], roots[0].to_string());
        assert_eq!(value["entries"][1]["rootId"], roots[1].to_string());
        assert_eq!(value["entries"][0]["targetName"], "after-01.png");
        assert_eq!(value["entries"][1]["targetName"], "after-02.png");
        assert!(value.get("rootId").is_none());
        for key in [
            "absolutePath",
            "pathKey",
            "sourcePath",
            "targetPath",
            "stagingPath",
            "planHash",
        ] {
            assert!(!value.to_string().contains(key));
        }
        Ok(())
    }
}
