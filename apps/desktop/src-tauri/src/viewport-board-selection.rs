//! Revision/scope fenced selection. No node lists or geometry are sent back to the chrome.
use crate::{ViewportState, viewport_host::BoardSelectionAction};
use catalog_store::{CatalogStore, CatalogStoreConfig};
use serde::Deserialize;
use std::sync::atomic::Ordering;
use tauri::{Manager, State};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SelectionActionPayload {
    Read,
    All,
    Clear,
    Point { x: f32, y: f32, toggle: bool },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardSelectionPayload {
    board_context: atlas_app::ViewportBoardContext,
    action: SelectionActionPayload,
}
#[tauri::command]
pub async fn viewport_board_select(
    app: tauri::AppHandle,
    state: State<'_, ViewportState>,
    payload: BoardSelectionPayload,
) -> Result<serde_json::Value, String> {
    let activity = state.board_writes.admission.activity()?;
    activity
        .run(async move {
            let state = app.state::<ViewportState>();
            viewport_board_select_owned(&app, state.inner(), payload).await
        })
        .await
}
async fn viewport_board_select_owned(
    app: &tauri::AppHandle,
    state: &ViewportState,
    payload: BoardSelectionPayload,
) -> Result<serde_json::Value, String> {
    // Serialize semantic mutations so rapid modifier clicks accumulate from the last accepted token.
    let serial = state.board_selection_actions.lock().await;
    let id = Uuid::parse_str(&payload.board_context.board_id).map_err(|e| e.to_string())?;
    let action = match payload.action {
        SelectionActionPayload::Read => BoardSelectionAction::Read,
        SelectionActionPayload::All => BoardSelectionAction::All,
        SelectionActionPayload::Clear => BoardSelectionAction::Clear,
        SelectionActionPayload::Point { x, y, toggle } => BoardSelectionAction::Point {
            point: glam::Vec2::new(x, y),
            toggle,
        },
    };
    let request = {
        let mut guard = state.host.lock().await;
        guard
            .as_mut()
            .ok_or("viewport unavailable")?
            .board_selection_request(id, payload.board_context.revision, action)?
    };
    let path = crate::library_commands::catalog_database_path(app)?;
    let install_app = app.clone();
    let accepted = tokio::task::spawn_blocking(move || -> Result<bool, String> {
        let mut store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
        let snapshot = store
            .board_selection_snapshot(id, request.context.revision, &request.token)
            .map_err(|e| e.to_string())?;
        store
            .with_board_revision(id, request.context.revision, || {
                let state = install_app.state::<ViewportState>();
                if state.scene_request_generation.load(Ordering::Acquire) != request.context.scope_generation
                {
                    return Err("document selection scope changed".to_owned());
                }
                let mut guard = state.host.blocking_lock();
                guard
                    .as_mut()
                    .ok_or_else(|| "viewport unavailable".to_owned())?
                    .apply_board_selection(request, snapshot)
            })
            .map_err(|e| e.to_string())?
    })
    .await
    .map_err(|e| e.to_string())??;
    if !accepted {
        return Err("document selection was superseded".into());
    }
    let result = {
        let guard = state.host.lock().await;
        let host = guard.as_ref().ok_or("viewport unavailable")?;
        let (count, active) = host
            .board_selection_state(id, payload.board_context.revision)
            .ok_or("document selection changed revision")?;
        drop(guard);
        serde_json::json!({"boardId":id,"revision":payload.board_context.revision,"selectedCount":count,"activeNodeId":active})
    };
    drop(serial);
    Ok(result)
}
