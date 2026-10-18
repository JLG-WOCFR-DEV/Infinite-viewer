//! Standalone retry/recovery adapter. Admission belongs to the shared native producer.
use crate::{
    ViewportState, board_departure,
    board_write_registry::session::action::{Confirmation, Failure, Kind, Request, Retry, Target},
    native_admission::{Departure, DeparturePhase, WritePermit},
    viewport_session_checkpoint,
};
use catalog_store::{CatalogStore, CatalogStoreConfig};
use std::sync::Arc;
use tauri::Manager;

#[tauri::command]
pub async fn viewport_board_session_action(
    app: tauri::AppHandle,
    request: Request,
) -> Result<Confirmation, Failure> {
    let actions = Arc::clone(&app.state::<ViewportState>().session_actions);
    actions
        .run(request, move || async move {
            match request.kind {
                Kind::Retry => retry(app, request.target).await,
                Kind::Recover => recover(app, request.target).await,
            }
        })
        .await
}

async fn retry(app: tauri::AppHandle, target: Target) -> Result<Confirmation, Failure> {
    let state = app.state::<ViewportState>();
    let activity = state
        .board_writes
        .admission
        .activity()
        .map_err(|_| Failure::Busy)?;
    let operation = state
        .board_writes
        .retry_session(target, WritePermit::Activity(activity))?;
    match operation {
        Retry::Confirmed(confirmation) => Ok(confirmation),
        Retry::Write(operation) => {
            let confirmation = operation.action_capture()?;
            let result = viewport_session_checkpoint::write(&app, operation)
                .await
                .map_err(|_| Failure::Unconfirmed);
            board_departure::wake(&state);
            result.map(|()| confirmation)
        }
    }
}

/// All later guards are dropped before this owner. The blocking recovery task takes it by value;
/// no cancellation of an IPC waiter can release its phase or omit the final wakeup.
struct RecoveryOwner {
    app: tauri::AppHandle,
    departure: Option<Departure>,
    phase: Option<DeparturePhase>,
}

impl Drop for RecoveryOwner {
    fn drop(&mut self) {
        drop(self.phase.take());
        drop(self.departure.take());
        board_departure::wake(&self.app.state::<ViewportState>());
    }
}

async fn recover(app: tauri::AppHandle, target: Target) -> Result<Confirmation, Failure> {
    app.state::<ViewportState>()
        .board_writes
        .check_session_recovery(target)?;
    let departure = app
        .state::<ViewportState>()
        .board_writes
        .admission
        .recover()
        .map_err(|_| Failure::Busy)?;
    let mut owner = RecoveryOwner {
        app,
        departure: Some(departure),
        phase: None,
    };
    {
        let state = owner.app.state::<ViewportState>();
        let departure = owner.departure.as_ref().ok_or(Failure::Unavailable)?;
        owner.phase = Some(
            departure
                .drain(board_departure::DRAIN_LIMIT)
                .await
                .map_err(|_| Failure::Busy)?,
        );
        state.board_writes.check_session_recovery(target)?;
        let permit = WritePermit::Departure(owner.phase.as_ref().ok_or(Failure::Unavailable)?.clone());
        board_departure::reconcile_content(&owner.app, &state, departure, &permit)
            .await
            .map_err(|_| Failure::Unconfirmed)?;
    }
    tokio::task::spawn_blocking(move || recover_owned(&owner, target))
        .await
        .map_err(|_| Failure::Unavailable)?
}

fn recover_owned(owner: &RecoveryOwner, target: Target) -> Result<Confirmation, Failure> {
    let state = owner.app.state::<ViewportState>();
    let departure = owner.departure.as_ref().ok_or(Failure::Unavailable)?;
    departure.current().map_err(|_| Failure::Stale)?;
    let permit = WritePermit::Departure(owner.phase.as_ref().ok_or(Failure::Unavailable)?.clone());
    let reservation = state.board_writes.reserve_recovery(target, permit)?;
    #[cfg(feature = "e2e")]
    state.board_writes.e2e_pause.wait();
    let path =
        crate::library_commands::catalog_database_path(&owner.app).map_err(|_| Failure::Unavailable)?;
    let mut store =
        CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|_| Failure::Unavailable)?;
    let capture = {
        let mut guard = state.host.blocking_lock();
        let host = guard.as_mut().ok_or(Failure::Unavailable)?;
        let view = host.session_view().ok_or(Failure::Stale)?;
        if view.context.id != target.board_id || view.installation != target.installation_id {
            return Err(Failure::Stale);
        }
        host.freeze_board_departure();
        let capture = host
            .board_session_capture()
            .map_err(|_| Failure::Unavailable)?
            .ok_or(Failure::Stale)?;
        drop(guard);
        capture
    };
    let restored = store
        .restore_board_selection(target.board_id, &capture.selection, capture.active)
        .map_err(|_| Failure::Unavailable)?;
    let installed = {
        let mut guard = state.host.blocking_lock();
        let host = guard.as_mut().ok_or(Failure::Unavailable)?;
        let (draft, install) = host
            .prepare_session_recovery(&capture, restored)
            .map_err(|_| Failure::Stale)?;
        let prepared = reservation.prepare(draft)?;
        let installed = prepared.install(departure, install)?.0;
        drop(guard);
        installed
    };
    installed.finish(&mut store, |checkpoint, receipt, stamp| {
        viewport_session_checkpoint::publish(&owner.app, checkpoint, receipt, None, Some(stamp))
    })
}

#[cfg(feature = "e2e")]
#[path = "viewport-session-action-e2e.rs"]
pub mod e2e;
