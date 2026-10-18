//! Common native document departure: close admission, drain, reconcile, freeze, save, rescope.
//! No scene/selection/host lock is retained while waiting for admitted work.
use crate::{
    ViewportState,
    board_write_registry::WriteOrigin,
    native_admission::{Departure, DeparturePhase, WritePermit},
};
use std::time::Duration;
use uuid::Uuid;

pub const DRAIN_LIMIT: Duration = Duration::from_secs(5);

pub async fn prepare(
    app: &tauri::AppHandle,
    state: &ViewportState,
    departure: &Departure,
    next: Option<(Uuid, u64)>,
    expected: Option<Uuid>,
) -> Result<(u64, DeparturePhase), String> {
    // A timeout releases the waiter. A started producer retains its exclusive permit,
    // so admission cannot reopen while that write or acknowledgement is still running.
    tokio::time::timeout(
        Duration::from_secs(15),
        prepare_owned(app, state, departure, next, expected),
    )
    .await
    .map_err(|_| "native departure preparation timed out; retry the retained operation".to_owned())?
}

async fn prepare_owned(
    app: &tauri::AppHandle,
    state: &ViewportState,
    departure: &Departure,
    next: Option<(Uuid, u64)>,
    expected: Option<Uuid>,
) -> Result<(u64, DeparturePhase), String> {
    let phase = departure.drain(DRAIN_LIMIT).await?;
    let permit = WritePermit::Departure(phase.clone());
    // A session was reserved before every coexisting queued command. Reconcile that
    // dependency first; otherwise a retained command would wait on our own departure.
    crate::viewport_session_checkpoint::reconcile(app, state, permit.clone()).await?;
    reconcile_content(app, state, departure, &permit).await?;
    departure.current()?;
    let leaving = {
        let mut guard = state.host.lock().await;
        let active = guard
            .as_ref()
            .and_then(crate::viewport_host::ViewportHost::board_gesture_context);
        if active.is_some_and(|context| expected.is_some_and(|id| context.id != id)) {
            return Err("another document is active".into());
        }
        let leaving = active.is_some_and(|context| next.is_none_or(|(id, _)| context.id != id));
        if leaving && let Some(host) = guard.as_mut() {
            // No accepted edit remains. This cancels only the uncommitted preview and motion.
            host.freeze_board_departure();
        }
        drop(guard);
        leaving
    };
    if leaving {
        crate::viewport_board::save_bookmark(app, state, expected, None, permit).await?;
    }
    departure.current()?;
    // The outgoing scope stays valid through every accepted commit and camera acknowledgement.
    let generation = state.publish_scene_request(next, &phase, departure).await?;
    Ok((generation, phase))
}

pub async fn reconcile_content(
    app: &tauri::AppHandle,
    state: &ViewportState,
    departure: &Departure,
    permit: &WritePermit,
) -> Result<(), String> {
    // These are immutable retained envelopes. Internal reconciliation does not reacquire
    // public admission, wait on its own lease, or allocate replacement operation identities.
    for (request, origin) in state.board_writes.unresolved().map_err(|e| e.to_string())? {
        departure.current()?;
        match origin {
            WriteOrigin::Document => {
                crate::board_commands::reconcile(app.clone(), request, permit.clone()).await?;
            }
            WriteOrigin::Gesture => {
                let gesture = {
                    let pending = state.board_pending_gesture.lock().await;
                    pending
                        .as_ref()
                        .filter(|p| {
                            p.gesture.interaction == request.operation_id
                                && p.gesture.context.id == request.board_id
                        })
                        .map(|p| p.gesture.clone())
                        .ok_or("retained document gesture unavailable")?
                };
                crate::viewport_board_gesture::commit_retained(
                    app,
                    state,
                    gesture.context,
                    gesture,
                    permit.clone(),
                )
                .await?;
            }
            WriteOrigin::Camera { scope_generation } => {
                crate::viewport_board::write_bookmark(app, state, request, scope_generation, permit.clone())
                    .await?;
            }
        }
    }
    Ok(())
}

pub fn wake(state: &ViewportState) {
    state.board_notify.notify_one();
    state.animation_notify.notify_one();
    state.presentation_notify.notify_one();
}
