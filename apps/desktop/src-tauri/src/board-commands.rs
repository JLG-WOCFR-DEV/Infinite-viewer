//! Revision-fenced document commands; original files are never mutated here.
use catalog_store::{BoardCommand, CatalogError, CatalogStore, CatalogStoreConfig};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use uuid::Uuid;
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardOperationPayload {
    board_id: Uuid,
    expected_revision: u64,
    operation_id: Uuid,
    command: BoardCommand,
}
/// Identity-bound failures contain no filesystem paths or native diagnostic strings.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardApplyFailure {
    kind: &'static str,
    board_id: Uuid,
    operation_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
}
impl BoardApplyFailure {
    const fn unconfirmed(payload: &BoardOperationPayload) -> Self {
        Self {
            kind: "unconfirmed",
            board_id: payload.board_id,
            operation_id: payload.operation_id,
            reason: None,
        }
    }
    // Classify only errors from apply_board_operation itself. Status/viewport failures
    // happen after the receipt and must never be reported as a certain rejection.
    const fn from_apply(error: &CatalogError, payload: &BoardOperationPayload) -> Self {
        let reason = match error {
            CatalogError::BoardRevisionConflict => "revision",
            CatalogError::BoardCapacityExceeded => "capacity",
            CatalogError::SourceQueryRevisionConflict { .. } => "sourceChanged",
            CatalogError::SourceQueryNotFound(_)
            | CatalogError::SourceQueryItemNotFound { .. }
            | CatalogError::AssetLocationNotFound
            | CatalogError::AssetNotFound(_) => "sourceUnavailable",
            CatalogError::InvalidBoardOperation
            | CatalogError::InvalidBoardDocument
            | CatalogError::BoardOperationLimit
            | CatalogError::InvalidSourceQueryItems
            | CatalogError::InvalidSourceQuerySelection => "invalidRequest",
            CatalogError::BoardHistoryUnavailable => "historyUnavailable",
            CatalogError::BoardDocumentNotFound(_) => "documentUnavailable",
            _ => return Self::unconfirmed(payload),
        };
        Self {
            kind: "rejected",
            reason: Some(reason),
            ..Self::unconfirmed(payload)
        }
    }
}
#[tauri::command]
pub async fn library_board_apply(
    app: AppHandle,
    payload: BoardOperationPayload,
) -> Result<serde_json::Value, BoardApplyFailure> {
    let uncertain = BoardApplyFailure::unconfirmed(&payload);
    let path = crate::library_commands::catalog_database_path(&app).map_err(|_| uncertain)?;
    tokio::task::spawn_blocking(move || {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|_| uncertain)?;
        let now = i64::try_from(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).map_err(|_| uncertain)?.as_millis())
            .map_err(|_| uncertain)?;
        let receipt = store.apply_board_operation(payload.board_id, payload.expected_revision,
            payload.operation_id, &payload.command, now)
            .map_err(|error| BoardApplyFailure::from_apply(&error, &payload))?;
        let (document, history, node_count) = store.board_document_status(payload.board_id)
            .map_err(|_| uncertain)?;
        {
            let state = app.state::<crate::ViewportState>();
            let mut guard = state.host.blocking_lock();
            if let Some(host) = guard.as_mut() {
                host.update_board_revision(document.id, document.revision, document.deleted_at_ms.is_some())
                    .map_err(|_| uncertain)?;
            }
        }
        Ok(serde_json::json!({"boardId":document.id,"name":document.name,"revision":document.revision,"deleted":document.deleted_at_ms.is_some(),"operationId":receipt.operation_id,"committedRevision":receipt.committed_revision,"replayed":receipt.replayed,"undoCount":history.undo_count,"redoCount":history.redo_count,"nodeCount":node_count}))
    }).await.map_err(|_| uncertain)?
}
#[tauri::command]
pub async fn library_board_read(app: AppHandle, board_id: Uuid) -> Result<serde_json::Value, String> {
    let path = crate::library_commands::catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
        let (document, history, count) = store.board_document_status(board_id).map_err(|e| e.to_string())?;
        Ok(serde_json::json!({"boardId":document.id,"name":document.name,"revision":document.revision,"deleted":document.deleted_at_ms.is_some(),"undoCount":history.undo_count,"redoCount":history.redo_count,"nodeCount":count}))
    }).await.map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn library_board_documents(
    app: AppHandle,
    after: Option<Uuid>,
    include_deleted: bool,
    limit: usize,
) -> Result<serde_json::Value, String> {
    let path = crate::library_commands::catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move||{
        let store=CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e|e.to_string())?;
        let page=store.board_documents(after,limit,include_deleted).map_err(|e|e.to_string())?;
        Ok(serde_json::json!({"documents":page.documents.iter().map(|doc|serde_json::json!({"boardId":doc.id,"name":doc.name,"revision":doc.revision,"deleted":doc.deleted_at_ms.is_some()})).collect::<Vec<_>>(),"nextAfterId":page.next_after_id}))
    }).await.map_err(|e|e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_apply_rejections_bind_identity_and_keep_uncertain_errors_private()
    -> Result<(), serde_json::Error> {
        let payload = BoardOperationPayload {
            board_id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            expected_revision: 1,
            command: BoardCommand::Undo,
        };
        for (error, reason) in [
            (CatalogError::BoardRevisionConflict, "revision"),
            (CatalogError::BoardCapacityExceeded, "capacity"),
            (CatalogError::AssetLocationNotFound, "sourceUnavailable"),
            (CatalogError::InvalidBoardOperation, "invalidRequest"),
        ] {
            let value = serde_json::to_value(BoardApplyFailure::from_apply(&error, &payload))?;
            assert_eq!(
                value,
                serde_json::json!({"kind":"rejected", "boardId":payload.board_id,
                "operationId":payload.operation_id, "reason":reason})
            );
        }
        let failure = BoardApplyFailure::from_apply(
            &CatalogError::IntegrityCheckFailed("private diagnostic".into()),
            &payload,
        );
        assert_eq!(
            serde_json::to_value(failure)?,
            serde_json::json!({"kind":"unconfirmed",
            "boardId":payload.board_id, "operationId":payload.operation_id})
        );
        Ok(())
    }
}
