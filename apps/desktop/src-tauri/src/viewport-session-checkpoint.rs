//! Foreground/departure checkpoints. Automatic end-of-motion admission is deliberately separate:
//! it must order captured user command revisions before enabling background camera writes.
use crate::{
    ViewportState,
    board_publication::CameraPublication,
    board_write_registry::{
        CameraWriteReceipt,
        session::{Draft, Guard},
    },
    native_admission::WritePermit,
    viewport_board_runtime::BoardContext,
};
use catalog_store::{
    BoardCamera, BoardNodeId, BoardSelectionToken, CatalogStore, CatalogStoreConfig,
    ViewerSessionBoardCheckpoint, ViewerSessionCheckpoint, ViewerSessionDestination, ViewerSessionReceipt,
};
use std::sync::atomic::Ordering;
use tauri::{Emitter, Manager};
use uuid::Uuid;

pub struct Capture {
    pub context: BoardContext,
    pub camera: BoardCamera,
    pub selection: BoardSelectionToken,
    pub active: Option<BoardNodeId>,
}

pub async fn reconcile(
    app: &tauri::AppHandle,
    state: &ViewportState,
    permit: WritePermit,
) -> Result<(), String> {
    if let Some(operation) = state
        .board_writes
        .resume_session(permit)
        .map_err(|e| e.to_string())?
    {
        write(app, operation).await?;
    }
    Ok(())
}

pub async fn save(
    app: &tauri::AppHandle,
    state: &ViewportState,
    expected: Option<Uuid>,
    generation: Option<u64>,
    permit: WritePermit,
) -> Result<(), String> {
    reconcile(app, state, permit.clone()).await?;
    let capture = {
        let guard = state.host.lock().await;
        if generation.is_some_and(|value| state.scene_request_generation.load(Ordering::Acquire) != value) {
            return Err("viewport scene was superseded by a newer request".into());
        }
        guard
            .as_ref()
            .map(crate::viewport_host::ViewportHost::board_session_capture)
            .transpose()?
            .flatten()
    };
    let Some(capture) = capture else {
        return Ok(());
    };
    if expected.is_some_and(|id| id != capture.context.id) {
        return Err("another document is active".into());
    }
    let saved_at_ms = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis(),
    )
    .map_err(|e| e.to_string())?;
    let operation = state
        .board_writes
        .admit_session(
            Draft {
                destination: ViewerSessionDestination::Board {
                    id: capture.context.id,
                    selection: capture.selection,
                    active: capture.active,
                },
                board: Some(ViewerSessionBoardCheckpoint {
                    expected_revision: capture.context.revision,
                    camera: capture.camera,
                }),
                saved_at_ms,
            },
            permit,
        )
        .map_err(|e| e.to_string())?;
    write(app, operation).await
}

async fn write(app: &tauri::AppHandle, operation: Guard) -> Result<(), String> {
    let path = crate::library_commands::catalog_database_path(app)?;
    let app = app.clone();
    operation
        .spawn(move |mut operation| {
            let mut store =
                CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
            operation.apply(&mut store).map_err(|e| e.to_string())?;
            operation.acknowledge(|checkpoint, receipt| publish(&app, checkpoint, receipt))
        })
        .await
        .map_err(|e| e.to_string())?
}

fn publish(
    app: &tauri::AppHandle,
    checkpoint: &ViewerSessionCheckpoint,
    receipt: ViewerSessionReceipt,
) -> Result<(), String> {
    let (ViewerSessionDestination::Board { id, .. }, Some(board)) =
        (&checkpoint.destination, checkpoint.board)
    else {
        return Ok(());
    };
    let revision = receipt
        .current_revision
        .filter(|value| Some(*value) == receipt.committed_revision)
        .ok_or("session camera outcome cannot be acknowledged at the current document revision")?;
    let camera_receipt = CameraWriteReceipt {
        revision,
        proof: receipt.camera_revision,
    };
    let state = app.state::<ViewportState>();
    let mut guard = state.host.blocking_lock();
    if let Some(host) = guard.as_mut()
        && let Some(context) = host
            .board_gesture_context()
            .filter(|context| context.id == *id && context.revision == board.expected_revision)
    {
        host.acknowledge_board_bookmark(context, camera_receipt)?;
    }
    let selection = guard
        .as_ref()
        .and_then(|host| host.board_selection_state(*id, revision));
    let notice = state.board_publications.record(CameraPublication::new(
        *id,
        board.expected_revision,
        camera_receipt,
        selection,
    )?)?;
    drop(guard);
    if let Some(notice) = notice {
        app.emit(crate::board_publication::EVENT, notice)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
