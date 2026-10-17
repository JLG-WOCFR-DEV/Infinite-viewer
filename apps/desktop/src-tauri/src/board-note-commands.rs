//! Bounded note editor reads. Placement is captured once from the native camera.
use crate::ViewportState;
use catalog_store::{BoardNodeId, BoardTransform, CanvasRect, CatalogStore, CatalogStoreConfig};
use std::sync::atomic::Ordering;
use tauri::State;
use uuid::Uuid;

fn note_placement(center: [f64; 2]) -> Result<BoardTransform, catalog_store::CatalogError> {
    Ok(BoardTransform {
        rect: CanvasRect::new(center[0] - 160.0, center[1] - 110.0, 320.0, 220.0)?,
        rotation_degrees: 0.0,
        crop: None,
    })
}

#[tauri::command]
pub async fn viewport_board_note_placement(
    state: State<'_, ViewportState>,
    board_context: atlas_app::ViewportBoardContext,
) -> Result<serde_json::Value, &'static str> {
    let id = Uuid::parse_str(&board_context.board_id).map_err(|_| "invalid note context")?;
    let guard = state.host.lock().await;
    let host = guard.as_ref().ok_or("viewport unavailable")?;
    if host.board_gesture_identity().is_some() {
        return Err("finish the active gesture before adding a note");
    }
    let (context, camera) = host
        .board_bookmark()
        .map_err(|_| "note placement unavailable")?
        .filter(|(context, _)| context.id == id && context.revision == board_context.revision)
        .ok_or("note document context changed")?;
    drop(guard);
    if state.scene_request_generation.load(Ordering::Acquire) != context.scope_generation {
        return Err("note document scope changed");
    }
    let transform =
        note_placement([camera.x, camera.y]).map_err(|_| "note placement exceeds document bounds")?;
    Ok(serde_json::json!({"boardId":id,"revision":context.revision,"transform":transform}))
}

#[tauri::command]
pub async fn library_board_note_read(
    app: tauri::AppHandle,
    board_id: Uuid,
    revision: u64,
    node_id: Uuid,
) -> Result<serde_json::Value, &'static str> {
    let path = crate::library_commands::catalog_database_path(&app).map_err(|_| "note unavailable")?;
    tokio::task::spawn_blocking(move || {
        let mut store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|_| "note unavailable")?;
        let text = store
            .board_note_text(
                board_id,
                revision,
                BoardNodeId::new(node_id).map_err(|_| "invalid note identity")?,
            )
            .map_err(|_| "note document changed or note unavailable")?;
        Ok(serde_json::json!({"boardId":board_id,"revision":revision,"nodeId":node_id,"text":text}))
    })
    .await
    .map_err(|_| "note read unavailable")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_is_centered_in_native_world_space_and_rejects_invalid_bounds()
    -> Result<(), catalog_store::CatalogError> {
        let transform = note_placement([123_456_789.25, -200_000_000.5])?;
        assert!((transform.rect.x + transform.rect.width / 2.0 - 123_456_789.25).abs() < 1e-6);
        assert!((transform.rect.y + transform.rect.height / 2.0 + 200_000_000.5).abs() < 1e-6);
        assert!(transform.crop.is_none());
        assert!(transform.rotation_degrees.abs() < f64::EPSILON);
        assert!(note_placement([f64::NAN, 0.0]).is_err());
        assert!(note_placement([-1_000_000_000.0, 0.0]).is_err());
        Ok(())
    }
}
