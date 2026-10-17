//! Application work that must settle before normal process/window shutdown.
//! Kept separate from document admission: a background scan need not block board navigation.
use std::{future::Future, sync::Arc};
use tauri::{AppHandle, Manager};

use crate::native_admission::NativeAdmission;

#[derive(Default)]
pub struct NativeWorkState {
    pub admission: Arc<NativeAdmission>,
}

pub fn admission(app: &AppHandle) -> Arc<NativeAdmission> {
    Arc::clone(&app.state::<NativeWorkState>().admission)
}

/// The producer owns the entire sequence, including asynchronous gates, blocking work,
/// publication and cleanup. Dropping an IPC waiter cannot release any of its guards.
pub async fn run<T: Send + 'static, F>(app: AppHandle, work: impl FnOnce(AppHandle) -> F) -> Result<T, String>
where
    F: Future<Output = Result<T, String>> + Send + 'static,
{
    admission(&app).activity()?.run(work(app)).await
}
