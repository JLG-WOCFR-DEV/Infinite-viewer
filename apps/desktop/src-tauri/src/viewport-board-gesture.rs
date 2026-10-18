//! Scoped native pointer gestures and semantic receipts. No rectangles, node lists or cameras cross IPC.
use crate::board_write_registry::{BoardWriteRequest, WriteOrigin};
use crate::{ViewportState, viewport_board_runtime::BoardContext, viewport_host::MoveGesture};
use catalog_store::{BoardCommand, CatalogStore, CatalogStoreConfig};
use glam::Vec2;
use serde::Deserialize;
use std::sync::atomic::Ordering;
use tauri::{Manager, State};
use uuid::Uuid;
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureContext {
    board_id: Uuid,
    revision: u64,
    scope_generation: u64,
}
impl From<GestureContext> for BoardContext {
    fn from(c: GestureContext) -> Self {
        Self {
            id: c.board_id,
            revision: c.revision,
            scope_generation: c.scope_generation,
        }
    }
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GestureAction {
    Begin {
        x: f32,
        y: f32,
        pan: bool,
        #[serde(default)]
        selection_mode: crate::viewport_board_marquee::SelectionMode,
    },
    Update {
        x: f32,
        y: f32,
        dt_ms: f32,
    },
    End,
    Cancel,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GesturePayload {
    context: GestureContext,
    interaction_id: Uuid,
    action: GestureAction,
}
pub struct PendingGesture {
    pub gesture: Box<MoveGesture>,
    pub receipt: Option<catalog_store::BoardOperationReceipt>,
    pub result: Option<serde_json::Value>,
}
#[tauri::command]
pub async fn viewport_board_gesture_context(
    state: State<'_, ViewportState>,
    board_context: atlas_app::ViewportBoardContext,
) -> Result<serde_json::Value, String> {
    let id = Uuid::parse_str(&board_context.board_id).map_err(|e| e.to_string())?;
    let guard = state.host.lock().await;
    let context = guard
        .as_ref()
        .and_then(crate::viewport_host::ViewportHost::board_gesture_context)
        .filter(|c| c.id == id && c.revision == board_context.revision)
        .ok_or("document gesture context is not active")?;
    drop(guard);
    if state.scene_request_generation.load(Ordering::Acquire) != context.scope_generation {
        return Err("document gesture scope is loading".into());
    }

    Ok(
        serde_json::json!({"boardId":context.id,"revision":context.revision,"scopeGeneration":context.scope_generation}),
    )
}
#[tauri::command]
pub async fn viewport_board_gesture(
    app: tauri::AppHandle,
    state: State<'_, ViewportState>,
    payload: GesturePayload,
) -> Result<serde_json::Value, String> {
    let activity = state.board_writes.admission.activity()?;
    let permit = crate::native_admission::WritePermit::Activity(activity.clone());
    activity
        .run(async move {
            let state = app.state::<ViewportState>();
            viewport_board_gesture_owned(&app, state.inner(), payload, permit).await
        })
        .await
}
async fn viewport_board_gesture_owned(
    app: &tauri::AppHandle,
    state: &ViewportState,
    payload: GesturePayload,
    permit: crate::native_admission::WritePermit,
) -> Result<serde_json::Value, String> {
    let serial = state.board_selection_actions.lock().await;
    if payload.interaction_id.is_nil() {
        return Err("invalid document gesture identity".into());
    }
    let context = BoardContext::from(payload.context);
    let mut retained_end = false;
    if matches!(payload.action, GestureAction::End) {
        let pending = state.board_pending_gesture.lock().await;
        retained_end = pending
            .as_ref()
            .is_some_and(|p| p.gesture.interaction == payload.interaction_id && p.gesture.context == context);
        let result = pending
            .as_ref()
            .filter(|p| p.gesture.interaction == payload.interaction_id && p.gesture.context == context)
            .and_then(|p| p.result.clone());
        drop(pending);
        if let Some(result) = result
            && !state
                .board_writes
                .contains(context.id, payload.interaction_id)
                .map_err(|e| e.to_string())?
        {
            return Ok(result);
        }
    }
    if matches!(payload.action, GestureAction::Cancel) {
        cancel_scoped_gesture(state, context, payload.interaction_id).await?;
        return Ok(serde_json::json!({"active":false,"document":null}));
    }
    if !retained_end && state.scene_request_generation.load(Ordering::Acquire) != context.scope_generation {
        return Err("document gesture scope changed".into());
    }
    match payload.action {
        GestureAction::Begin {
            x,
            y,
            pan,
            selection_mode,
        } => {
            {
                let mut pending = state.board_pending_gesture.lock().await;
                if let Some(p) = pending.as_ref()
                    && (p.result.is_none()
                        || state
                            .board_writes
                            .contains(p.gesture.context.id, p.gesture.interaction)
                            .map_err(|e| e.to_string())?)
                {
                    return Err("retry or cancel the pending document gesture".into());
                }
                *pending = None;
            }
            let candidate = {
                let mut host = state.host.lock().await;
                host.as_mut()
                    .ok_or("viewport unavailable")?
                    .prepare_board_gesture(
                        context,
                        payload.interaction_id,
                        Vec2::new(x, y),
                        pan,
                        selection_mode.into(),
                    )?
            };
            if let Some(candidate) = candidate {
                begin_move(app, state, context, candidate).await?;
            }
        }
        GestureAction::Update { x, y, dt_ms } => {
            let mut guard = state.host.lock().await;
            let host = guard.as_mut().ok_or("viewport unavailable")?;
            host.check_board_gesture_context(context)?;
            let active =
                host.update_board_gesture(payload.interaction_id, Vec2::new(x, y), dt_ms.clamp(0.0, 50.0))?;
            host.render_board_gesture()?;
            drop(guard);
            return Ok(serde_json::json!({"active":active,"document":null}));
        }
        GestureAction::End => {
            if let Some(answer) =
                crate::viewport_board_marquee::finish(app, state, context, payload.interaction_id).await?
            {
                return Ok(answer);
            }
            let retained = {
                let p = state.board_pending_gesture.lock().await;
                p.as_ref()
                    .filter(|p| {
                        p.gesture.interaction == payload.interaction_id && p.gesture.context == context
                    })
                    .map(|p| p.gesture.clone())
            };
            let gesture = if let Some(g) = retained {
                Some(g)
            } else {
                let mut host = state.host.lock().await;
                host.as_mut()
                    .ok_or("viewport unavailable")?
                    .finish_board_gesture(payload.interaction_id)?
            };
            if let Some(gesture) = gesture {
                let result = commit_retained(app, state, context, gesture, permit).await;
                drop(serial);
                return result;
            }
        }
        GestureAction::Cancel => {}
    }
    let mut host = state.host.lock().await;
    let animating = host
        .as_mut()
        .ok_or("viewport unavailable")?
        .render_board_gesture()?;
    drop(host);
    if animating {
        state.animation_notify.notify_one();
    }
    drop(serial);
    Ok(serde_json::json!({"active":false,"document":null}))
}

pub async fn commit_retained(
    app: &tauri::AppHandle,
    state: &ViewportState,
    context: BoardContext,
    gesture: Box<MoveGesture>,
    permit: crate::native_admission::WritePermit,
) -> Result<serde_json::Value, String> {
    {
        let mut pending = state.board_pending_gesture.lock().await;
        if pending
            .as_ref()
            .is_none_or(|p| p.gesture.context != context || p.gesture.interaction != gesture.interaction)
        {
            if let Some(p) = pending.as_ref()
                && (p.result.is_none()
                    || state
                        .board_writes
                        .contains(p.gesture.context.id, p.gesture.interaction)
                        .map_err(|e| e.to_string())?)
            {
                return Err("retry or cancel the pending document gesture".into());
            }
            *pending = Some(PendingGesture {
                gesture: gesture.clone(),
                receipt: None,
                result: None,
            });
        }
    }
    if gesture.step.is_some() {
        let presentation = {
            let mut host = state.host.lock().await;
            let result = host
                .as_mut()
                .filter(|h| h.board_gesture_context() == Some(context))
                .map_or(Ok(()), |h| h.render_board_gesture().map(|_| ()));
            drop(host);
            result
        };
        if let Err(error) = presentation {
            restore_unconfirmed(state, &gesture).await?;
            return Err(error);
        }
    }
    match commit_move(app, state, context, gesture.clone(), permit).await {
        Ok(result) => Ok(result),
        Err(error) => {
            restore_unconfirmed(state, &gesture).await?;
            Err(error)
        }
    }
}

async fn cancel_scoped_gesture(
    state: &ViewportState,
    context: BoardContext,
    interaction: Uuid,
) -> Result<(), String> {
    if state
        .board_writes
        .contains(context.id, interaction)
        .map_err(|e| e.to_string())?
    {
        return Err("retry the pending document gesture before cancelling".into());
    }
    let retained = {
        let mut pending = state.board_pending_gesture.lock().await;
        if pending.as_ref().is_some_and(|p| {
            p.gesture.interaction == interaction && p.gesture.context == context && p.result.is_none()
        }) {
            pending.take()
        } else {
            None
        }
    };
    let mut host = state.host.lock().await;
    if let Some(h) = host.as_mut() {
        if let Some(p) = retained
            && h.board_gesture_context() == Some(p.gesture.context)
        {
            if let Some(receipt) = p.receipt {
                h.finish_board_edit();
                h.update_board_revision(receipt.board_id, receipt.current_revision, false)?;
            } else {
                h.restore_board_gesture_preview(&p.gesture);
                h.finish_board_edit();
            }
        }
        if h.board_gesture_context() == Some(context) && h.board_gesture_identity() == Some(interaction) {
            h.cancel_board_gesture();
        }
        h.render_board_gesture()?;
    }
    drop(host);
    Ok(())
}

async fn restore_unconfirmed(state: &ViewportState, gesture: &MoveGesture) -> Result<(), String> {
    let pending = state.board_pending_gesture.lock().await;
    let receipt = pending.as_ref().and_then(|p| p.receipt);
    let answered = pending.as_ref().is_some_and(|p| p.result.is_some());
    drop(pending);
    if answered {
        return Ok(());
    }
    let mut host = state.host.lock().await;
    if let Some(h) = host
        .as_mut()
        .filter(|h| h.board_gesture_context() == Some(gesture.context))
    {
        if let Some(receipt) = receipt {
            // Even without a status response, the durable revision owns the scene and camera save.
            h.finish_board_edit();
            h.update_board_revision(receipt.board_id, receipt.current_revision, false)?;
        } else {
            h.restore_board_gesture_preview(gesture);
            h.finish_board_edit();
            h.render_board_gesture()?;
        }
    }
    drop(host);
    Ok(())
}

async fn begin_move(
    app: &tauri::AppHandle,
    _state: &ViewportState,
    context: BoardContext,
    candidate: crate::viewport_host::GestureCandidate,
) -> Result<(), String> {
    let path = crate::library_commands::catalog_database_path(app)?;
    let install = app.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let mut store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
        let snapshot = store
            .board_selection_snapshot(context.id, context.revision, &candidate.selection.token)
            .map_err(|e| e.to_string())?;
        let targets = store
            .board_translation_targets(context.id, context.revision, &candidate.selection.token)
            .map_err(|e| e.to_string())?;
        store
            .with_board_revision(context.id, context.revision, || {
                let state = install.state::<ViewportState>();
                if state.scene_request_generation.load(Ordering::Acquire) != context.scope_generation {
                    return Err("document gesture scope changed".into());
                }
                let mut host = state.host.blocking_lock();
                host.as_mut()
                    .ok_or("viewport unavailable")?
                    .install_board_gesture(candidate, snapshot, targets)
            })
            .map_err(|e| e.to_string())?
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(())
}

async fn commit_move(
    app: &tauri::AppHandle,
    state: &ViewportState,
    context: BoardContext,
    gesture: Box<MoveGesture>,
    permit: crate::native_admission::WritePermit,
) -> Result<serde_json::Value, String> {
    let path = crate::library_commands::catalog_database_path(app)?;
    let commit = app.clone();
    let command = gesture.resize.as_ref().map_or_else(
        || BoardCommand::TranslateSelection {
            selection: gesture.token.clone(),
            delta: gesture.delta.to_array(),
        },
        |resize| BoardCommand::ScaleSelection {
            selection: gesture.token.clone(),
            anchor: resize.anchor.to_array(),
            factor: resize.factor,
        },
    );
    let operation = state
        .board_writes
        .queue_with_permit(
            BoardWriteRequest {
                board_id: context.id,
                expected_revision: context.revision,
                operation_id: gesture.interaction,
                command: command.clone(),
            },
            WriteOrigin::Gesture,
            // Unknown outcomes remain in the registry; after finish the retained native
            // gesture result is returned above, without recreating a forgotten command.
            false,
            permit,
        )
        .map_err(|e| e.to_string())?;
    operation.spawn(move |ready| async move {
        let operation = ready.map_err(|error| crate::board_commands::checkpoint_wait_error(error, context.id, gesture.interaction))?;
        operation.spawn(move |mut operation| -> Result<serde_json::Value, String> {
        let mut store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
        let now = i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_millis(),
        )
        .map_err(|e| e.to_string())?;
        let state = commit.state::<ViewportState>();
        let receipt = operation
            .apply(
                &mut store,
                now,
                || {
                    if state.scene_request_generation.load(Ordering::Acquire) != context.scope_generation {
                        return Err(catalog_store::CatalogError::InvalidBoardOperation);
                    }
                    let host = state.host.blocking_lock();
                    let valid = host.as_ref().is_some_and(|h| {
                        h.board_gesture_context() == Some(context)
                            && h.board_selection_epoch_matches(context.id, gesture.epoch)
                    });
                    drop(host);
                    if !valid {
                        return Err(catalog_store::CatalogError::InvalidBoardOperation);
                    }
                    Ok(())
                },
            )
            .map_err(|e| e.to_string())?;
        {
            let mut pending = state.board_pending_gesture.blocking_lock();
            if let Some(p) = pending
                .as_mut()
                .filter(|p| p.gesture.interaction == receipt.operation_id && p.gesture.context == context)
            {
                p.receipt = Some(receipt);
            }
        }
        #[cfg(feature = "e2e")]
        fail_after_commit(&state, CommitFailureStage::Status)?;
        let (doc, history, count) = store
            .board_document_status(context.id)
            .map_err(|e| e.to_string())?;
        let (BoardCommand::ScaleSelection{selection:token,..}|BoardCommand::TranslateSelection{selection:token,..}) = &command
            else {return Err("unsupported native transform".into());};
        let selected=if doc.deleted_at_ms.is_some(){0}else{
            store.board_selection_snapshot(doc.id,doc.revision,token).map_err(|e|e.to_string())?.count
        };
        let active=gesture.selected_active.filter(|node|selected>0&&token.contains(*node)).map(catalog_store::BoardNodeId::uuid);
        let result = serde_json::json!({"active":false,"selection":{"boardId":doc.id,"revision":doc.revision,"selectedCount":selected,"activeNodeId":active},"document":{"boardId":doc.id,"name":doc.name,
            "revision":doc.revision,"deleted":doc.deleted_at_ms.is_some(),"nodeCount":count,
            "undoCount":history.undo_count,"redoCount":history.redo_count,"operationId":receipt.operation_id,
            "committedRevision":receipt.committed_revision,"replayed":receipt.replayed}});
        // Retain the durable answer before any fallible GPU/presentation operation.
        {
            let mut pending = state.board_pending_gesture.blocking_lock();
            if let Some(p) = pending
                .as_mut()
                .filter(|p| p.gesture.interaction == receipt.operation_id && p.gesture.context == context)
            {
                p.result = Some(result.clone());
            }
        }
        {
            let mut host = state.host.blocking_lock();
            if let Some(h) = host
                .as_mut()
                .filter(|h| h.board_gesture_context() == Some(context))
            {
                h.finish_board_edit();
                h.update_board_revision(doc.id, doc.revision, doc.deleted_at_ms.is_some())?;
                h.render_board_gesture()?;
            }
        }
        #[cfg(feature = "e2e")]
        fail_after_commit(&state, CommitFailureStage::Presentation)?;
            operation.finish().map_err(|e| e.to_string())?;
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
    }).await.map_err(|e| e.to_string())?
}

/// One-shot deterministic post-commit failures, absent from production builds.
#[cfg(feature = "e2e")]
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommitFailureStage {
    Status,
    Presentation,
    MarqueePresentation,
}
#[cfg(feature = "e2e")]
#[tauri::command]
pub async fn viewport_e2e_arm_board_commit_failure(
    viewport: State<'_, ViewportState>,
    stage: CommitFailureStage,
) -> Result<(), String> {
    let mut armed = viewport.board_e2e_commit_failure.lock().await;
    if armed.is_some() {
        return Err("document commit failure is already armed".into());
    }
    *armed = Some(stage);
    drop(armed);
    Ok(())
}
#[cfg(feature = "e2e")]
pub fn fail_after_commit(viewport: &ViewportState, stage: CommitFailureStage) -> Result<(), String> {
    let mut armed = viewport.board_e2e_commit_failure.blocking_lock();
    let fail = *armed == Some(stage);
    if fail {
        *armed = None;
    }
    drop(armed);
    if fail {
        Err("injected post-commit document failure".into())
    } else {
        Ok(())
    }
}

#[cfg(feature = "e2e")]
#[tauri::command]
pub async fn viewport_e2e_board_resize_points(
    state: State<'_, ViewportState>,
) -> Result<Option<[[f32; 2]; 4]>, String> {
    let host = state.host.lock().await;
    let points = host
        .as_ref()
        .and_then(crate::viewport_host::ViewportHost::board_resize_screen_points);
    drop(host);
    Ok(points)
}
