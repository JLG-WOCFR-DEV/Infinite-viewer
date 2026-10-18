//! Tauri adapter. Reads and events share a sequencer; neither holds host/registry locks while emitting.
use crate::{
    ViewportState, board_session_status_observer,
    board_write_registry::session::status::{Current, Snapshot},
    viewport_host::ViewportHost,
};
use std::sync::{Arc, atomic::Ordering};
use tauri::{Emitter, Manager};

const EVENT: &str = "viewport://board-session-status";

#[tauri::command]
pub async fn viewport_board_session_status(
    state: tauri::State<'_, ViewportState>,
) -> Result<Snapshot, String> {
    snapshot(&state).await
}

async fn snapshot(state: &ViewportState) -> Result<Snapshot, String> {
    let host = state.host.lock().await;
    let current = host
        .as_ref()
        .and_then(ViewportHost::session_view)
        .map(Current::from);
    let snapshot = state
        .board_writes
        .session_status(current)
        .map_err(|error| error.to_string());
    drop(host);
    snapshot
}

pub fn configure(app: &tauri::AppHandle, host: &mut ViewportHost, state: &ViewportState) {
    host.attach_session_status_signal(Arc::clone(&state.session_status_notify));
    if state.session_status_loop_started.swap(true, Ordering::AcqRel) {
        return;
    }
    let backend = Native(app.clone());
    let registry = Arc::clone(&state.board_writes);
    let changed = Arc::clone(&state.session_status_notify);
    tauri::async_runtime::spawn(async move {
        if let Err(error) = board_session_status_observer::run(backend, registry, changed).await {
            eprintln!("native session status stopped: {error}");
        }
    });
}

struct Native(tauri::AppHandle);

impl board_session_status_observer::Backend for Native {
    async fn snapshot(&self) -> Result<Snapshot, String> {
        snapshot(&self.0.state::<ViewportState>()).await
    }

    fn emit(&self, snapshot: Option<Snapshot>) -> Result<(), String> {
        self.0
            .emit(EVENT, snapshot)
            .map_err(|_| "native session status delivery unavailable".into())
    }
}
