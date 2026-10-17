//! Accessible semantic size steps. Only direction/identity cross IPC; Rust owns membership and anchor.
use crate::{
    ViewportState,
    viewport_board_gesture::{GestureContext, commit_retained},
    viewport_board_runtime::BoardContext,
};
use catalog_store::{CatalogStore, CatalogStoreConfig};
use serde::Deserialize;
use std::sync::atomic::Ordering;
use tauri::{Manager, State};
use uuid::Uuid;
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScaleDirection {
    Grow,
    Shrink,
}
impl ScaleDirection {
    pub const fn factor(self) -> f64 {
        match self {
            Self::Grow => 1.1,
            Self::Shrink => 0.9,
        }
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScalePayload {
    context: GestureContext,
    interaction_id: Uuid,
    direction: ScaleDirection,
}
#[tauri::command]
pub async fn viewport_board_scale_selected(
    app: tauri::AppHandle,
    state: State<'_, ViewportState>,
    payload: ScalePayload,
) -> Result<serde_json::Value, String> {
    let activity = state.board_writes.admission.activity()?;
    let permit = crate::native_admission::WritePermit::Activity(activity.clone());
    activity
        .run(async move {
            let state = app.state::<ViewportState>();
            viewport_board_scale_selected_owned(&app, state.inner(), payload, permit).await
        })
        .await
}
async fn viewport_board_scale_selected_owned(
    app: &tauri::AppHandle,
    state: &ViewportState,
    payload: ScalePayload,
    permit: crate::native_admission::WritePermit,
) -> Result<serde_json::Value, String> {
    let serial = state.board_selection_actions.lock().await;
    if payload.interaction_id.is_nil() {
        return Err("invalid document scale identity".into());
    }
    let context = BoardContext::from(payload.context);
    let retained = {
        let pending = state.board_pending_gesture.lock().await;
        if let Some(p) = pending
            .as_ref()
            .filter(|p| p.gesture.interaction == payload.interaction_id)
        {
            if p.gesture.context != context || p.gesture.step != Some(payload.direction) {
                return Err("document scale envelope changed".into());
            }
            if let Some(result) = p.result.clone()
                && !state
                    .board_writes
                    .contains(context.id, payload.interaction_id)
                    .map_err(|e| e.to_string())?
            {
                return Ok(result);
            }
            Some(p.gesture.clone())
        } else {
            if let Some(p) = pending.as_ref()
                && (p.result.is_none()
                    || state
                        .board_writes
                        .contains(p.gesture.context.id, p.gesture.interaction)
                        .map_err(|e| e.to_string())?)
            {
                return Err("retry or cancel the pending document gesture".into());
            }
            drop(pending);
            None
        }
    };
    let gesture = if let Some(gesture) = retained {
        gesture
    } else {
        if state.scene_request_generation.load(Ordering::Acquire) != context.scope_generation {
            return Err("document scale scope changed".into());
        }
        let request = {
            let mut host = state.host.lock().await;
            host.as_mut()
                .ok_or("viewport unavailable")?
                .board_scale_request(context)?
        };
        let path = crate::library_commands::catalog_database_path(app)?;
        let prepare = app.clone();
        tokio::task::spawn_blocking(move || {
            let mut store =
                CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
            let snapshot = store
                .board_selection_snapshot(context.id, context.revision, &request.token)
                .map_err(|e| e.to_string())?;
            let targets = store
                .board_translation_targets(context.id, context.revision, &request.token)
                .map_err(|e| e.to_string())?;
            store
                .with_board_revision(context.id, context.revision, || {
                    let state = prepare.state::<ViewportState>();
                    if state.scene_request_generation.load(Ordering::Acquire) != context.scope_generation {
                        return Err("document scale scope changed".into());
                    }
                    let mut host = state.host.blocking_lock();
                    host.as_mut()
                        .ok_or("viewport unavailable")?
                        .install_board_scale_step(
                            request,
                            snapshot,
                            targets,
                            payload.interaction_id,
                            payload.direction,
                        )
                })
                .map_err(|e| e.to_string())?
        })
        .await
        .map_err(|e| e.to_string())??
    };
    let result = commit_retained(app, state, context, gesture, permit).await;
    drop(serial);
    result
}
