//! Isolated native fixture: advance the test catalogue without a host publication, then retain
//! the real first rejection. This hook is absent from production builds.
use super::{CatalogStore, CatalogStoreConfig, Manager, Target, ViewportState, WritePermit};
use crate::board_write_registry::{WriteFailure, session::ReservationKind};
use catalog_store::{BoardCommand, BoardNodeId, BoardNodeMutation};
use uuid::Uuid;

#[tauri::command]
pub async fn viewport_e2e_reject_session_after_remove(
    app: tauri::AppHandle,
    board_id: Uuid,
    node_id: Uuid,
) -> Result<Target, String> {
    let activity = app.state::<ViewportState>().board_writes.admission.activity()?;
    let permit = WritePermit::Activity(activity.clone());
    activity
        .run(async move {
            let state = app.state::<ViewportState>();
            let reservation = state
                .board_writes
                .reserve_session(ReservationKind::Document, permit)
                .map_err(|e| e.to_string())?;
            let capture = {
                let mut guard = state.host.lock().await;
                let capture = guard
                    .as_mut()
                    .ok_or("host unavailable")?
                    .board_session_capture()?
                    .ok_or("board unavailable")?;
                drop(guard);
                capture
            };
            if capture.context.id != board_id {
                return Err("fixture board changed".into());
            }
            let revision = capture.context.revision;
            let operation = reservation
                .bind(capture.into_draft(None)?)
                .map_err(|e| e.to_string())?;
            let target = operation.action_capture().map_err(|e| e.to_string())?.target;
            let path = crate::library_commands::catalog_database_path(&app)?;
            operation
                .spawn(move |mut operation| {
                    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path))
                        .map_err(|e| e.to_string())?;
                    store
                        .apply_board_operation(
                            board_id,
                            revision,
                            Uuid::new_v4(),
                            &BoardCommand::EditNodes {
                                mutations: vec![BoardNodeMutation::Remove {
                                    id: BoardNodeId::new(node_id).map_err(|e| e.to_string())?,
                                }],
                            },
                            100,
                        )
                        .map_err(|e| e.to_string())?;
                    if operation.apply(&mut store) != Err(WriteFailure::Rejected("revision")) {
                        return Err("fixture did not retain the expected first rejection".into());
                    }
                    Ok(target)
                })
                .await
                .map_err(|e| e.to_string())?
        })
        .await
}
