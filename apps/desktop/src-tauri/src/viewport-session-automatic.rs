//! Native adapter for the owned automatic producer. Enable only after motion qualification.
use crate::{
    ViewportState,
    board_session_producer::{self, Backend, Capture, Policy, View},
    board_write_registry::session::Guard,
    viewport_host::ViewportHost,
};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

// No inactivity duration has been selected without native wheel/pinch measurements.
const QUALIFIED_STREAM_QUIET: Option<Duration> = None;

pub fn configure(app: &tauri::AppHandle, host: &mut ViewportHost, state: &ViewportState) {
    let policy = QUALIFIED_STREAM_QUIET.and_then(Policy::new);
    if policy.is_none() {
        return;
    }
    host.attach_session_signal(Arc::clone(&state.session_notify));
    if state.session_loop_started.swap(true, Ordering::AcqRel) {
        return;
    }
    let backend = Native {
        app: app.clone(),
        host: Arc::clone(&state.host),
    };
    let registry = Arc::clone(&state.board_writes);
    let changed = Arc::clone(&state.session_notify);
    tauri::async_runtime::spawn(async move {
        if let Err(error) = board_session_producer::run(backend, registry, changed, policy).await {
            eprintln!("native session producer stopped: {error}");
        }
    });
}

struct Native {
    app: tauri::AppHandle,
    host: Arc<tokio::sync::Mutex<Option<ViewportHost>>>,
}

impl Backend for Native {
    async fn snapshot(&self) -> Option<View> {
        self.host
            .lock()
            .await
            .as_ref()
            .and_then(ViewportHost::session_view)
    }
    async fn capture(&self, expected: View, policy: Policy) -> Capture {
        self.host
            .lock()
            .await
            .as_mut()
            .map_or(Capture::Superseded, |host| {
                host.automatic_session_capture(expected, policy)
            })
    }
    async fn write(&self, operation: Guard) -> Result<(), String> {
        crate::viewport_session_checkpoint::write(&self.app, operation).await
    }
}
