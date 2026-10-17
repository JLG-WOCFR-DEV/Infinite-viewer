//! Semantic fit commands; geometry and camera remain native.
use crate::{ViewportState, viewport_board_runtime::BoardFitRequest};
use catalog_store::{BoardFitTarget, BoardNodeId, CatalogStore, CatalogStoreConfig};
use serde::Deserialize;
use std::sync::atomic::Ordering;
use tauri::{Manager, State};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FitTargetPayload {
    All,
    Selected,
    Nodes { node_ids: Vec<Uuid> },
    AllExcept { node_ids: Vec<Uuid> },
}
impl FitTargetPayload {
    fn native(self) -> Result<BoardFitTarget, String> {
        let (ids, except) = match self {
            Self::All => return Ok(BoardFitTarget::All),
            Self::Selected => return Err("selected target needs native selection state".into()),
            Self::Nodes { node_ids } => (node_ids, false),
            Self::AllExcept { node_ids } => (node_ids, true),
        };
        if ids.len() > catalog_store::MAX_BOARD_FIT_IDS {
            return Err("document fit target exceeds 1024 identities".to_owned());
        }
        let ids = ids
            .into_iter()
            .map(BoardNodeId::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(if except {
            BoardFitTarget::AllExcept(ids)
        } else {
            BoardFitTarget::Nodes(ids)
        })
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardFitPayload {
    board_context: atlas_app::ViewportBoardContext,
    target: FitTargetPayload,
}
#[tauri::command]
pub async fn viewport_board_fit(
    app: tauri::AppHandle,
    state: State<'_, ViewportState>,
    payload: BoardFitPayload,
) -> Result<serde_json::Value, String> {
    let activity = state.board_writes.admission.activity()?;
    activity
        .run(async move {
            let state = app.state::<ViewportState>();
            viewport_board_fit_owned(&app, state.inner(), payload).await
        })
        .await
}
async fn viewport_board_fit_owned(
    app: &tauri::AppHandle,
    state: &ViewportState,
    payload: BoardFitPayload,
) -> Result<serde_json::Value, String> {
    let id = Uuid::parse_str(&payload.board_context.board_id)
        .map_err(|_| "invalid document identity".to_owned())?;
    let target = if matches!(payload.target, FitTargetPayload::Selected) {
        None
    } else {
        Some(payload.target.native()?)
    };
    let (request, selection) = {
        let mut guard = state.host.lock().await;
        let host = guard.as_mut().ok_or("viewport unavailable")?;
        let selection = target.is_none().then(|| host.board_selected_fit(id));
        let request = host.begin_board_fit(id, payload.board_context.revision)?;
        drop(guard);
        (request, selection)
    };
    let path = crate::library_commands::catalog_database_path(app)?;
    let fit_app = app.clone();
    let fitted = tokio::task::spawn_blocking(move || {
        let mut store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
        let bounds = match &target {
            Some(target) => {
                store
                    .board_visible_extent(id, request.context.revision, target)
                    .map_err(|e| e.to_string())?
                    .bounds
            }
            None => {
                store
                    .board_selection_snapshot(
                        id,
                        request.context.revision,
                        &selection.as_ref().ok_or("missing native selection")?.0,
                    )
                    .map_err(|e| e.to_string())?
                    .bounds
            }
        };
        store
            .with_board_revision(id, request.context.revision, || {
                let state = fit_app.state::<ViewportState>();
                if state.scene_request_generation.load(Ordering::Acquire) != request.context.scope_generation
                {
                    return false;
                }
                let mut guard = state.host.blocking_lock();
                guard.as_mut().is_some_and(|host| {
                    selection
                        .as_ref()
                        .is_none_or(|(_, epoch)| host.board_selection_epoch_matches(id, *epoch))
                        && host.apply_board_fit(request, bounds)
                })
            })
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    present(state, request).await?;
    Ok(serde_json::json!({"fitted":fitted}))
}
async fn present(state: &ViewportState, request: BoardFitRequest) -> Result<(), String> {
    let mut guard = state.host.lock().await;
    if state.scene_request_generation.load(Ordering::Acquire) == request.context.scope_generation
        && let Some(host) = guard.as_mut()
    {
        host.render_board_page()?;
        crate::notify_viewport_animation(state, host);
    }
    drop(guard);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewRevealPayload {
    board_context: atlas_app::ViewportBoardContext,
    x: f32,
    y: f32,
}
#[tauri::command]
pub async fn viewport_board_reveal_overview(
    app: tauri::AppHandle,
    state: State<'_, ViewportState>,
    payload: OverviewRevealPayload,
) -> Result<serde_json::Value, String> {
    let activity = state.board_writes.admission.activity()?;
    activity
        .run(async move {
            let state = app.state::<ViewportState>();
            viewport_board_reveal_overview_owned(&app, state.inner(), payload).await
        })
        .await
}
async fn viewport_board_reveal_overview_owned(
    app: &tauri::AppHandle,
    state: &ViewportState,
    payload: OverviewRevealPayload,
) -> Result<serde_json::Value, String> {
    let id = Uuid::parse_str(&payload.board_context.board_id)
        .map_err(|_| "invalid document identity".to_owned())?;
    let hit = {
        let mut guard = state.host.lock().await;
        guard
            .as_mut()
            .ok_or("viewport unavailable")?
            .begin_overview_reveal(
                id,
                payload.board_context.revision,
                glam::Vec2::new(payload.x, payload.y),
            )?
    };
    let Some((request, bounds, count)) = hit else {
        return Ok(serde_json::json!({"revealed":false,"count":0}));
    };
    let path = crate::library_commands::catalog_database_path(app)?;
    let install_app = app.clone();
    let revealed = tokio::task::spawn_blocking(move || {
        let mut store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
        store
            .with_board_revision(id, request.context.revision, || {
                let state = install_app.state::<ViewportState>();
                if state.scene_request_generation.load(Ordering::Acquire) != request.context.scope_generation
                {
                    return false;
                }
                let mut guard = state.host.blocking_lock();
                guard
                    .as_mut()
                    .is_some_and(|host| host.apply_board_fit(request, Some(bounds)))
            })
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    present(state, request).await?;
    Ok(serde_json::json!({"revealed":revealed,"count":count}))
}
