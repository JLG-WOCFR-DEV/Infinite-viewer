//! The OS veto is synchronous. The detached producer owns recovery and both admissions.
use crate::{
    ViewportState, board_departure,
    file_type_host::FileTypeHostState,
    media_worker_host::MediaWorkerState,
    native_close_state::{CloseSnapshot, CloseTarget, CloseWork, NativeCloseState},
    native_work,
};
use std::{sync::atomic::Ordering, time::Duration};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent};
use uuid::Uuid;

const EVENT: &str = "application://close-state";
const CLOSE_ERROR: &str = "La fermeture n’a pas abouti. Vos opérations acceptées restent conservées. Réessayez lorsque l’application est prête.";

fn publish(app: &AppHandle) {
    if let Ok(snapshot) = app.state::<NativeCloseState>().snapshot() {
        let _ = app.emit_to("main", EVENT, snapshot);
    }
}

pub fn handle_event(app: &AppHandle, event: &RunEvent) {
    let target = match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            if app.state::<NativeCloseState>().allows_exit() {
                return;
            }
            api.prevent_close();
            CloseTarget::Window
        }
        RunEvent::ExitRequested { api, .. } => {
            if app.state::<NativeCloseState>().allows_exit() {
                return;
            }
            api.prevent_exit();
            CloseTarget::Application
        }
        _ => return,
    };
    // No async work, scene lock or I/O occurs before admission is closed.
    if request(app, target).is_err() {
        eprintln!("native close request unavailable; original request vetoed");
    }
}

fn request(app: &AppHandle, target: CloseTarget) -> Result<(), String> {
    let work = app.state::<NativeCloseState>().request(
        target,
        &native_work::admission(app),
        &app.state::<ViewportState>().board_writes.admission,
    )?;
    publish(app);
    if let Some(work) = work {
        let app = app.clone();
        drop(tauri::async_runtime::spawn(async move {
            run(app, work).await;
        }));
    }
    Ok(())
}

async fn run(app: AppHandle, mut work: CloseWork) {
    let decision = tokio::time::timeout(Duration::from_mins(2), &mut work.decision).await;
    match decision {
        Ok(Ok(true)) => {}
        other => {
            let error = (!matches!(other, Ok(Ok(false)))).then(|| CLOSE_ERROR.to_owned());
            let _ = app.state::<NativeCloseState>().recovered(work, error);
            publish(&app);
            board_departure::wake(app.state::<ViewportState>().inner());
            return;
        }
    }
    let mut workers_stopped = false;
    let result = prepare_and_close(&app, &work, &mut workers_stopped).await;
    if result.is_ok() {
        return;
    } // State retains both terminal leases until actual exit.

    // Revoke the terminal exit permission before any asynchronous recovery.
    if app.state::<NativeCloseState>().recovering(work.id).is_err() {
        return;
    }
    publish(&app);
    let recovery_failed = if workers_stopped {
        let recovery = app.clone();
        !matches!(
            tokio::task::spawn_blocking(move || {
                let media = recovery.state::<MediaWorkerState>().restore_after_failed_close();
                let types = recovery
                    .state::<FileTypeHostState>()
                    .restore_after_failed_close(&recovery);
                media.and(types)
            })
            .await,
            Ok(Ok(()))
        )
    } else {
        false
    };
    let state = app.state::<ViewportState>();
    let generation = state.scene_request_generation.load(Ordering::Acquire);
    crate::viewport_board::recover_failed_open(state.inner(), generation, &work.document).await;
    let _ = app
        .state::<NativeCloseState>()
        .recovered(work, Some(if recovery_failed {
            "La fermeture a échoué et le traitement des images reste indisponible. Réessayez depuis cette fenêtre.".into()
        } else { CLOSE_ERROR.into() }));
    publish(&app);
    board_departure::wake(state.inner());
}

async fn prepare_and_close(
    app: &AppHandle,
    work: &CloseWork,
    workers_stopped: &mut bool,
) -> Result<(), String> {
    app.state::<NativeCloseState>().draining(work.id)?;
    publish(app);
    app.state::<FileTypeHostState>().cancel_background()?;
    let application = work.application.drain(board_departure::DRAIN_LIMIT).await?;
    let (_, document) = board_departure::prepare(
        app,
        app.state::<ViewportState>().inner(),
        &work.document,
        None,
        None,
    )
    .await?;
    *workers_stopped = true; // Even a partial stop requires recovery before reopening.
    let stop_app = app.clone();
    tokio::task::spawn_blocking(move || {
        // These permits remain owned even if an enclosing waiter ever disappears.
        let _permits = (application, document);
        stop_app.state::<FileTypeHostState>().stop_after_drain()?;
        stop_app.state::<MediaWorkerState>().stop_after_drain()
    })
    .await
    .map_err(|_| "native worker stop failed")??;
    app.state::<NativeCloseState>().prepared(work.id)?;
    publish(app);
    match app.state::<NativeCloseState>().closing(work.id)? {
        CloseTarget::Window => {
            if let Some(window) = app.get_webview_window("main") {
                window.close().map_err(|_| "native close failed")?;
            } else {
                app.exit(0);
            }
        }
        CloseTarget::Application => app.exit(0),
    }
    Ok(())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri injects managed state")]
pub fn app_close_read(state: State<'_, NativeCloseState>) -> Result<CloseSnapshot, String> {
    state.snapshot()
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri injects managed state")]
pub fn app_close_decide(
    state: State<'_, NativeCloseState>,
    request_id: Uuid,
    approved: bool,
) -> Result<(), String> {
    state.decide(request_id, approved)
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri injects AppHandle")]
pub fn app_close_retry(app: AppHandle, target: CloseTarget) -> Result<(), String> {
    request(&app, target)
}
