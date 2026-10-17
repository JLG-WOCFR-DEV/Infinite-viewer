//! E2E-only pause after native admission and before the blocking producer's commit.
use crate::ViewportState;
use std::sync::{Mutex, mpsc};
use tauri::State;

#[derive(Default)]
pub struct WritePause(Mutex<Pause>);
#[derive(Default)]
struct Pause {
    release: Option<mpsc::Sender<()>>,
    receiver: Option<mpsc::Receiver<()>>,
    reached: bool,
    finished: bool,
    timed_out: bool,
}
impl WritePause {
    pub fn wait(&self) {
        let receiver = {
            let Ok(mut state) = self.0.lock() else { return };
            let receiver = state.receiver.take();
            state.reached |= receiver.is_some();
            receiver
        };
        if let Some(receiver) = receiver {
            let timed_out = receiver.recv_timeout(std::time::Duration::from_secs(30)).is_err();
            if let Ok(mut state) = self.0.lock() {
                state.timed_out = timed_out;
                state.finished = true;
            }
        }
    }
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri injects State by value")]
pub fn viewport_e2e_arm_board_write_pause(state: State<'_, ViewportState>) -> Result<(), String> {
    let mut pause = state
        .board_writes
        .e2e_pause
        .0
        .lock()
        .map_err(|_| "write pause unavailable")?;
    if pause.release.is_some() || (pause.reached && !pause.finished) {
        return Err("write pause is already armed".into());
    }
    let (release, receiver) = mpsc::channel();
    *pause = Pause {
        release: Some(release),
        receiver: Some(receiver),
        ..Pause::default()
    };
    drop(pause);
    Ok(())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri injects State by value")]
pub fn viewport_e2e_board_write_pause_state(
    state: State<'_, ViewportState>,
) -> Result<serde_json::Value, String> {
    let pause = state
        .board_writes
        .e2e_pause
        .0
        .lock()
        .map_err(|_| "write pause unavailable")?;
    Ok(serde_json::json!({"reached":pause.reached,"finished":pause.finished,"timedOut":pause.timed_out}))
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri injects State by value")]
pub fn viewport_e2e_release_board_write_pause(state: State<'_, ViewportState>) -> Result<bool, String> {
    let release = state
        .board_writes
        .e2e_pause
        .0
        .lock()
        .map_err(|_| "write pause unavailable")?
        .release
        .take();
    Ok(release.is_some_and(|sender| sender.send(()).is_ok()))
}
