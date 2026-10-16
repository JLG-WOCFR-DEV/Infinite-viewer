//! Controlled async boundary for scene ordering regressions; compiled only with the E2E feature.
use crate::ViewportState;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::State;
use tokio::sync::{Mutex, oneshot};

#[derive(Default)]
pub struct ScenePause {
    inner: Mutex<PauseState>,
    completed: AtomicBool,
}
pub struct PauseCompletion<'a>(&'a AtomicBool);
impl Drop for PauseCompletion<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}
#[derive(Default)]
struct PauseState {
    receiver: Option<oneshot::Receiver<()>>,
    release: Option<oneshot::Sender<()>>,
    reached: bool,
}
impl ScenePause {
    pub async fn wait_after_bookmark(&self) -> Option<PauseCompletion<'_>> {
        let receiver = {
            let mut state = self.inner.lock().await;
            let receiver = state.receiver.take();
            if receiver.is_some() {
                state.reached = true;
            }
            receiver
        };
        if let Some(receiver) = receiver {
            let completion = PauseCompletion(&self.completed);
            let _ = receiver.await;
            Some(completion)
        } else {
            None
        }
    }
}
#[tauri::command]
pub async fn viewport_e2e_arm_scene_pause(state: State<'_, ViewportState>) -> Result<(), String> {
    let mut pause = state.scene_e2e_pause.inner.lock().await;
    if pause.release.is_some() || (pause.reached && !state.scene_e2e_pause.completed.load(Ordering::Acquire))
    {
        return Err("scene ordering gate is already armed".into());
    }
    let (release, receiver) = oneshot::channel();
    *pause = PauseState {
        receiver: Some(receiver),
        release: Some(release),
        reached: false,
    };
    state.scene_e2e_pause.completed.store(false, Ordering::Release);
    drop(pause);
    Ok(())
}
#[tauri::command]
pub async fn viewport_e2e_scene_pause_reached(state: State<'_, ViewportState>) -> Result<bool, String> {
    Ok(state.scene_e2e_pause.inner.lock().await.reached)
}
#[tauri::command]
pub async fn viewport_e2e_release_scene_pause(state: State<'_, ViewportState>) -> Result<bool, String> {
    let release = state.scene_e2e_pause.inner.lock().await.release.take();
    Ok(release.is_some_and(|sender| sender.send(()).is_ok()))
}
#[tauri::command]
pub async fn viewport_e2e_scene_pause_completed(state: State<'_, ViewportState>) -> Result<bool, String> {
    let pause = state.scene_e2e_pause.inner.lock().await;
    let completed = pause.reached && state.scene_e2e_pause.completed.load(Ordering::Acquire);
    drop(pause);
    Ok(completed)
}
