//! Native spatial IO loop. Camera notifications and pages never cross the `WebView` boundary.
use crate::{
    ViewportState,
    board_write_registry::{BoardWriteRequest, WriteOrigin},
    media_worker_host::{MediaWorkerState, PreviewDestination},
    viewport_board_runtime::{BoardContext, BoardWindowRequest},
};
use catalog_store::{CatalogStore, CatalogStoreConfig};
use std::sync::{Arc, atomic::Ordering};
use tauri::{Emitter, Manager, State};
use uuid::Uuid;

pub fn ensure_loop(app: tauri::AppHandle, state: &ViewportState) {
    if state.board_loop_started.swap(true, Ordering::AcqRel) {
        return;
    }
    let admission = Arc::clone(&state.board_writes.admission);
    let host = Arc::clone(&state.host);
    let notify = Arc::clone(&state.board_notify);
    tauri::async_runtime::spawn(async move {
        loop {
            notify.notified().await;
            let Ok(_activity) = admission.activity() else {
                continue;
            };
            let (request, notice) = {
                let mut guard = host.lock().await;
                guard.as_mut().map_or((None, None), |host| {
                    host.wake_note_text();
                    (host.board_request(), host.take_note_text_notice())
                })
            };
            if let Some(notice) = notice {
                let _ = app.emit("viewport://note-text", notice);
            }
            let Some(request) = request else { continue };
            let result = load_page(&app, Arc::clone(&host), request.clone()).await;
            match result {
                Ok((true, _)) => {
                    {
                        let mut guard = host.lock().await;
                        if let Some(host) = guard.as_mut() {
                            let _ = host.render_board_page();
                        }
                    }
                    let resources = {
                        let mut guard = host.lock().await;
                        guard
                            .as_mut()
                            .map_or_else(Vec::new, crate::viewport_host::ViewportHost::take_board_previews)
                    };
                    let media_app = app.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let media = media_app.state::<MediaWorkerState>();
                        for (resource, lod) in resources {
                            if let Err(error) = media.submit_preview_job(
                                resource.asset_id,
                                resource.location_key,
                                resource.geometry_revision,
                                lod,
                                atlas_media_protocol::JobPriority::Visible,
                                PreviewDestination::Viewport,
                            ) {
                                eprintln!("board preview request failed: {error}");
                            }
                        }
                    })
                    .await;
                }
                Ok((false, _)) => {}
                Err(error) => {
                    eprintln!("board window failed: {error}");
                    let mut guard = host.lock().await;
                    if let Some(host) = guard.as_mut() {
                        host.fail_board_page(&request);
                    }
                }
            }
            notify.notify_one();
        }
    });
}

#[tauri::command]
pub async fn viewport_board_text_status(
    state: State<'_, ViewportState>,
) -> Result<crate::viewport_note_text::NoticeSnapshot, String> {
    let guard = state.host.lock().await;
    Ok(guard.as_ref().map_or_else(
        crate::viewport_note_text::NoticeSnapshot::default,
        crate::viewport_host::ViewportHost::note_text_notice,
    ))
}
async fn load_page(
    app: &tauri::AppHandle,
    host: Arc<tokio::sync::Mutex<Option<crate::viewport_host::ViewportHost>>>,
    request: BoardWindowRequest,
) -> Result<(bool, Vec<catalog_store::BoardViewportResource>), String> {
    let path = crate::library_commands::catalog_database_path(app)?;
    let install_app = app.clone();
    tokio::task::spawn_blocking(move || {
        let mut store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
        let page = store
            .board_viewport_page(
                request.context.id,
                request.context.revision,
                request.bounds,
                request.cursor.as_ref(),
                request.limit,
            )
            .map_err(|e| e.to_string())?;
        let overview = if request.cursor.is_none() {
            Some(
                store
                    .board_overview(
                        request.context.id,
                        request.context.revision,
                        request.bounds,
                        64,
                        32,
                    )
                    .map_err(|e| e.to_string())?,
            )
        } else {
            None
        };
        let mut seen = std::collections::HashSet::new();
        let resources = page
            .nodes
            .iter()
            .filter_map(|n| n.resource.clone())
            .filter(|r| seen.insert((r.asset_id, r.location_key)))
            .collect();
        let applied = store
            .with_board_revision(request.context.id, request.context.revision, || {
                if install_app
                    .state::<ViewportState>()
                    .scene_request_generation
                    .load(Ordering::Acquire)
                    != request.context.scope_generation
                {
                    return Ok(false);
                }
                let mut guard = host.blocking_lock();
                guard
                    .as_mut()
                    .ok_or_else(|| "viewport unavailable".to_owned())?
                    .install_board_page(&request, page, overview)
            })
            .map_err(|e| e.to_string())??;
        Ok((applied, resources))
    })
    .await
    .map_err(|e| e.to_string())?
}

pub async fn open(
    app: tauri::AppHandle,
    state: &ViewportState,
    context: atlas_app::ViewportBoardContext,
    generation: u64,
    departure: crate::native_admission::Departure,
    phase: crate::native_admission::DeparturePhase,
) -> Result<atlas_app::ViewportSyncResult, String> {
    let id = Uuid::parse_str(&context.board_id).map_err(|_| "invalid document identity".to_owned())?;
    let path = crate::library_commands::catalog_database_path(&app)?;
    let install_app = app.clone();
    // Both the async owner and detached producer retain the phase. Losing an IPC waiter
    // cannot let another destination overtake installation or its durable acknowledgement.
    let install_phase = phase.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _phase = install_phase.clone();
        let mut store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
        let document = store
            .board_viewport_document(id, context.revision)
            .map_err(|e| e.to_string())?;
        let state = install_app.state::<ViewportState>();
        let context = BoardContext {
            id,
            revision: document.revision,
            scope_generation: generation,
        };
        let (resident, capture) = {
            let guard = state.host.blocking_lock();
            let host = guard.as_ref().ok_or("viewport unavailable")?;
            let capture = (
                host.board_gesture_context(),
                host.board_activation_capture(context, document.camera)?,
            );
            drop(guard);
            capture
        };
        let activation = capture.as_ref().map(|_| Uuid::new_v4());
        // Admission/serialization happen outside the host and revision transaction locks.
        let prepared = capture
            .map(|capture| {
                state
                    .board_writes
                    .prepare_activation(
                        capture.into_draft(activation)?,
                        crate::native_admission::WritePermit::Departure(install_phase),
                    )
                    .map_err(|e| e.to_string())
            })
            .transpose()?;
        let mut installed = None;
        let installation_result = store
            .with_board_revision(id, context.revision, || {
                if state.scene_request_generation.load(Ordering::Acquire) != generation {
                    return Err("document request superseded".to_owned());
                }
                let mut guard = state.host.blocking_lock();
                let host = guard.as_mut().ok_or("viewport unavailable")?;
                if host.board_gesture_context() != resident {
                    return Err("native document changed before installation".into());
                }
                let mut install = || {
                    host.set_board_notifier(Arc::clone(&state.board_notify));
                    host.open_board(context, document.camera, activation)
                };
                let result = if let Some(prepared) = prepared {
                    let (operation, result) = prepared.install(&departure, install)?;
                    installed = Some(operation);
                    result
                } else {
                    departure.current()?;
                    install()
                };
                drop(guard);
                Ok(result)
            })
            .map_err(|e| e.to_string())
            .and_then(std::convert::identity);
        // with_board_revision commits AFTER its callback. Even if that commit failed,
        // an installed board is an obligation; never return before checkpoint reconciliation.
        if let Some(installed) = installed {
            let stamp = installed.capture_stamp();
            installed.finish(
                &mut store,
                installation_result,
                |checkpoint, receipt, activation| {
                    crate::viewport_session_checkpoint::publish(
                        &install_app,
                        checkpoint,
                        receipt,
                        Some(activation),
                        stamp,
                    )
                },
            )
        } else {
            installation_result
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    let mut guard = state.host.lock().await;
    if let Some(host) = guard.as_mut() {
        host.render_board_page()?;
    }
    drop(guard);
    ensure_loop(app, state);
    state.board_notify.notify_one();
    drop(phase);
    Ok(result)
}

/// A rejected latest open keeps the active document usable without reviving superseded requests.
pub async fn recover_failed_open(
    state: &ViewportState,
    generation: u64,
    departure: &crate::native_admission::Departure,
) {
    let mut guard = state.host.lock().await;
    if departure.current().is_err() || state.scene_request_generation.load(Ordering::Acquire) != generation {
        return;
    }
    if let Some(host) = guard.as_mut() {
        host.resume_board_scope_after_failed_open(generation);
        state.board_notify.notify_one();
    }
}
#[tauri::command]
pub async fn viewport_board_snapshot(state: State<'_, ViewportState>) -> Result<serde_json::Value, String> {
    let guard = state.host.lock().await;
    Ok(guard
        .as_ref()
        .ok_or_else(|| "viewport unavailable".to_owned())?
        .board_snapshot())
}

#[tauri::command]
pub async fn viewport_board_save(
    app: tauri::AppHandle,
    state: State<'_, ViewportState>,
    board_id: Uuid,
) -> Result<(), String> {
    let activity = state.board_writes.admission.activity()?;
    let permit = crate::native_admission::WritePermit::Activity(activity.clone());
    activity
        .run(async move {
            let state = app.state::<ViewportState>();
            save_bookmark(&app, state.inner(), Some(board_id), None, permit).await
        })
        .await
}

#[tauri::command]
pub async fn viewport_board_leave(
    app: tauri::AppHandle,
    state: State<'_, ViewportState>,
    board_id: Uuid,
) -> Result<(), String> {
    let departure = state.board_writes.admission.depart()?;
    tokio::spawn(async move {
        let state = app.state::<ViewportState>();
        let result = leave_owned(&app, state.inner(), board_id, &departure).await;
        drop(departure);
        crate::board_departure::wake(state.inner());
        result
    })
    .await
    .map_err(|_| "native departure producer failed".to_owned())?
}
async fn leave_owned(
    app: &tauri::AppHandle,
    state: &ViewportState,
    board_id: Uuid,
    departure: &crate::native_admission::Departure,
) -> Result<(), String> {
    let (generation, _phase) =
        crate::board_departure::prepare(app, state, departure, None, Some(board_id)).await?;
    let mut guard = state.host.lock().await;
    departure.current()?;
    if state.scene_request_generation.load(Ordering::Acquire) != generation {
        return Err("document departure superseded by a newer scene".into());
    }
    if let Some(host) = guard.as_mut() {
        host.retire_board_scene();
    }
    drop(guard);
    Ok(())
}
pub async fn save_bookmark(
    app: &tauri::AppHandle,
    state: &ViewportState,
    expected: Option<Uuid>,
    generation: Option<u64>,
    permit: crate::native_admission::WritePermit,
) -> Result<(), String> {
    crate::viewport_session_checkpoint::save(app, state, expected, generation, permit).await
}

pub async fn write_bookmark(
    app: &tauri::AppHandle,
    state: &ViewportState,
    request: BoardWriteRequest,
    scope_generation: u64,
    permit: crate::native_admission::WritePermit,
) -> Result<(), String> {
    let path = crate::library_commands::catalog_database_path(app)?;
    let operation = state
        .board_writes
        .admit_with_permit(request, WriteOrigin::Camera { scope_generation }, permit)
        .map_err(|e| e.to_string())?;
    let acknowledge = app.clone();
    operation
        .spawn(move |mut operation| -> Result<(), String> {
            let mut store =
                CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
            let now = i64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_millis(),
            )
            .map_err(|e| e.to_string())?;
            let request = operation.request();
            let board = request.board_id;
            let expected = request.expected_revision;
            let receipt = operation
                .apply_camera(&mut store, now)
                .map_err(|e| e.to_string())?;
            // This acknowledgement belongs to the producer, not the potentially cancelled IPC.
            // A rescope cannot erase an accepted write; acknowledge only its matching revision.
            let state = acknowledge.state::<ViewportState>();
            let mut guard = state.host.blocking_lock();
            if let Some(host) = guard.as_mut()
                && let Some(context) = host
                    .board_gesture_context()
                    .filter(|context| context.id == board && context.revision == expected)
            {
                host.acknowledge_board_bookmark(context, receipt)?;
            }
            let selection = guard
                .as_ref()
                .and_then(|host| host.board_selection_state(board, receipt.revision));
            let notice =
                state
                    .board_publications
                    .record(crate::board_publication::CameraPublication::new(
                        board, expected, receipt, selection,
                    )?)?;
            drop(guard);
            crate::board_publication::finish_publication(operation, notice, |notice| {
                acknowledge
                    .emit(crate::board_publication::EVENT, notice)
                    .map_err(|e| e.to_string())
            })
        })
        .await
        .map_err(|e| e.to_string())?
}
