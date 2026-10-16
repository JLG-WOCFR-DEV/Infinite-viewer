//! Revision-fenced document commands; original files are never mutated here.
use catalog_store::{BoardCommand, CatalogStore, CatalogStoreConfig};
use serde::Deserialize;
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
#[tauri::command]
pub async fn library_board_apply(
    app: AppHandle,
    payload: BoardOperationPayload,
) -> Result<serde_json::Value, String> {
    let path = crate::library_commands::catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move||{
        let mut store=CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e|e.to_string())?;
        let now=i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?.as_millis()).map_err(|e|e.to_string())?;
        let receipt=store.apply_board_operation(payload.board_id,payload.expected_revision,payload.operation_id,&payload.command,now).map_err(|e|e.to_string())?;
        let (document,history,node_count)=store.board_document_status(payload.board_id).map_err(|e|e.to_string())?;
        { let state=app.state::<crate::ViewportState>();let mut guard=state.host.blocking_lock();if let Some(host)=guard.as_mut(){host.update_board_revision(document.id,document.revision,document.deleted_at_ms.is_some())?;} }
        Ok(serde_json::json!({"boardId":document.id,"name":document.name,"revision":document.revision,"deleted":document.deleted_at_ms.is_some(),"operationId":receipt.operation_id,"committedRevision":receipt.committed_revision,"replayed":receipt.replayed,"undoCount":history.undo_count,"redoCount":history.redo_count,"nodeCount":node_count}))
    }).await.map_err(|e|e.to_string())?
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
