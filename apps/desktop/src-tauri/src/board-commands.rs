//! Revision-fenced document commands; original files are never mutated here.
use crate::board_write_registry::{BoardWriteRequest, WriteFailure, WriteOrigin};
use catalog_store::{CatalogStore, CatalogStoreConfig};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use uuid::Uuid;
pub type BoardOperationPayload = BoardWriteRequest;
/// Gesture commands retain their existing string error ABI. Only this bounded, identity-bound
/// admission result is encoded for the chrome; arbitrary native diagnostics are never decoded.
pub fn checkpoint_wait_error(error: WriteFailure, board_id: Uuid, operation_id: Uuid) -> String {
    if let WriteFailure::CheckpointBlocked(checkpoint_id) = error {
        serde_json::json!({"kind":"checkpointBlocked", "boardId":board_id,
            "operationId":operation_id, "checkpointId":checkpoint_id})
        .to_string()
    } else {
        error.to_string()
    }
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
    #[serde(skip_serializing_if = "Option::is_none")]
    checkpoint_id: Option<Uuid>,
}
impl BoardApplyFailure {
    const fn unconfirmed(payload: &BoardOperationPayload) -> Self {
        Self {
            kind: "unconfirmed",
            board_id: payload.board_id,
            operation_id: payload.operation_id,
            reason: None,
            checkpoint_id: None,
        }
    }
    const fn from_write(error: WriteFailure, payload: &BoardOperationPayload) -> Self {
        match error {
            WriteFailure::Rejected(reason) => Self {
                kind: "rejected",
                reason: Some(reason),
                ..Self::unconfirmed(payload)
            },
            WriteFailure::CheckpointBlocked(id) => Self {
                kind: "checkpointBlocked",
                checkpoint_id: Some(id),
                ..Self::unconfirmed(payload)
            },
            _ => Self::unconfirmed(payload),
        }
    }
}
#[tauri::command]
pub async fn library_board_apply(
    app: AppHandle,
    payload: BoardOperationPayload,
    prior_outcome_uncertain: Option<bool>,
) -> Result<serde_json::Value, BoardApplyFailure> {
    let operation = app
        .state::<crate::ViewportState>()
        .board_writes
        .queue(
            payload.clone(),
            WriteOrigin::Document,
            prior_outcome_uncertain.unwrap_or(false),
        )
        .map_err(|error| BoardApplyFailure::from_write(error, &payload))?;
    let uncertain = BoardApplyFailure::unconfirmed(&payload);
    operation
        .spawn(move |ready| async move {
            let operation = ready.map_err(|error| BoardApplyFailure::from_write(error, &payload))?;
            execute(app, payload, operation).await
        })
        .await
        .map_err(|_| uncertain)?
}

pub async fn reconcile(
    app: AppHandle,
    payload: BoardOperationPayload,
    permit: crate::native_admission::WritePermit,
) -> Result<(), String> {
    let operation = app
        .state::<crate::ViewportState>()
        .board_writes
        .admit_with_permit(payload.clone(), WriteOrigin::Document, permit)
        .map_err(|e| e.to_string())?;
    execute(app, payload, operation)
        .await
        .map(|_| ())
        .map_err(|_| "document operation could not be reconciled".into())
}

async fn execute(
    app: AppHandle,
    payload: BoardOperationPayload,
    operation: crate::board_write_registry::BoardWriteGuard,
) -> Result<serde_json::Value, BoardApplyFailure> {
    let uncertain = BoardApplyFailure::unconfirmed(&payload);
    let path = crate::library_commands::catalog_database_path(&app).map_err(|_| uncertain)?;
    operation.spawn(move |mut operation| {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|_| uncertain)?;
        let now = i64::try_from(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).map_err(|_| uncertain)?.as_millis())
            .map_err(|_| uncertain)?;
        let receipt = operation.apply(&mut store, now, || Ok(()))
            .map_err(|error| BoardApplyFailure::from_write(error, &payload))?;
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
        operation.finish().map_err(|_| uncertain)?;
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
    use catalog_store::{BoardCommand, CatalogError};

    #[test]
    fn board_apply_rejections_bind_identity_and_keep_uncertain_errors_private()
    -> Result<(), serde_json::Error> {
        let payload = BoardOperationPayload {
            board_id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            expected_revision: 1,
            command: BoardCommand::Undo,
        };
        for (error, expected_reason) in [
            (CatalogError::BoardRevisionConflict, "revision"),
            (CatalogError::BoardCapacityExceeded, "capacity"),
            (CatalogError::AssetLocationNotFound, "sourceUnavailable"),
            (CatalogError::InvalidBoardOperation, "invalidRequest"),
        ] {
            let reason = crate::board_write_registry::rejection_reason(&error)
                .ok_or_else(|| serde::ser::Error::custom("missing rejection reason"))?;
            let value = serde_json::to_value(BoardApplyFailure::from_write(
                WriteFailure::Rejected(reason),
                &payload,
            ))?;
            assert_eq!(
                value,
                serde_json::json!({"kind":"rejected", "boardId":payload.board_id,
                "operationId":payload.operation_id, "reason":expected_reason})
            );
        }
        assert_eq!(
            crate::board_write_registry::rejection_reason(&CatalogError::IntegrityCheckFailed(
                "private diagnostic".into()
            )),
            None
        );
        let failure = BoardApplyFailure::from_write(WriteFailure::Unconfirmed, &payload);
        assert_eq!(
            serde_json::to_value(failure)?,
            serde_json::json!({"kind":"unconfirmed",
            "boardId":payload.board_id, "operationId":payload.operation_id})
        );
        let checkpoint_id = Uuid::new_v4();
        assert_eq!(
            serde_json::to_value(BoardApplyFailure::from_write(
                WriteFailure::CheckpointBlocked(checkpoint_id),
                &payload
            ))?,
            serde_json::json!({"kind":"checkpointBlocked", "boardId":payload.board_id,
            "operationId":payload.operation_id, "checkpointId":checkpoint_id})
        );
        Ok(())
    }
}
