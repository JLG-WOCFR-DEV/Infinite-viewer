//! A read never installs selection or takes a departure. Cancellation may only discard its response.
use crate::{
    ViewportState,
    board_session_refresh::{Document, Identity, Refresh, Selection},
    board_write_registry::session::{action::Failure, status::Current},
    viewport_host::ViewportHost,
};
use catalog_store::{CatalogStore, CatalogStoreConfig};
use tauri::Manager;

#[tauri::command]
pub async fn viewport_board_session_refresh(
    app: tauri::AppHandle,
    identity: Identity,
) -> Result<Refresh, Failure> {
    let state = app.state::<ViewportState>();
    let fence = {
        let host = state.host.lock().await;
        identity.capture(host.as_ref().and_then(ViewportHost::session_view))?
    };
    let path = crate::library_commands::catalog_database_path(&app).map_err(|_| Failure::Unavailable)?;
    let document = tokio::task::spawn_blocking(move || {
        let store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|_| Failure::Unavailable)?;
        Document::read(&store, identity.board_id)
    })
    .await
    .map_err(|_| Failure::Unavailable)??;
    let host = state.host.lock().await;
    let current = host.as_ref().and_then(ViewportHost::session_view);
    fence.validate(current, &document)?;
    let (selected_count, active_node_id) = host
        .as_ref()
        .and_then(|host| host.board_selection_state(identity.board_id, document.revision))
        .ok_or(Failure::Stale)?;
    let status = state.board_writes.session_status(current.map(Current::from))?;
    let selection = Selection {
        board_id: identity.board_id,
        revision: document.revision,
        selected_count,
        active_node_id,
    };
    drop(host);
    Ok(Refresh {
        identity,
        status,
        document,
        selection,
    })
}
