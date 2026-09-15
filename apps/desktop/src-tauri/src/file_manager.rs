use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use tauri::{State, WebviewWindow};
use uuid::Uuid;

use crate::media_worker_host::MediaWorkerState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostFamily {
    Macos,
    Windows,
    Linux,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalCommand {
    pub program: String,
    pub args: Vec<OsString>,
    pub stdin: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSelectionPayload {
    pub asset_id: Uuid,
    pub location_key: Uuid,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoFullscreenState {
    pub fullscreen: bool,
}

#[must_use]
pub const fn current_host_family() -> HostFamily {
    if cfg!(target_os = "macos") {
        HostFamily::Macos
    } else if cfg!(windows) {
        HostFamily::Windows
    } else {
        HostFamily::Linux
    }
}

pub fn reveal_selection_command(family: HostFamily, path: &Path) -> Result<ExternalCommand, String> {
    let path = require_path(path)?;
    match family {
        HostFamily::Macos => Ok(ExternalCommand {
            program: "open".to_owned(),
            args: vec![OsString::from("-R"), path.as_os_str().to_os_string()],
            stdin: None,
        }),
        HostFamily::Windows => Ok(ExternalCommand {
            program: "explorer".to_owned(),
            args: vec![OsString::from(format!("/select,{}", path.display()))],
            stdin: None,
        }),
        HostFamily::Linux => {
            let folder = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or(path);
            Ok(ExternalCommand {
                program: "xdg-open".to_owned(),
                args: vec![folder.as_os_str().to_os_string()],
                stdin: None,
            })
        }
    }
}

pub fn copy_path_command(family: HostFamily, path: &Path) -> Result<ExternalCommand, String> {
    let path = require_path(path)?;
    let stdin = Some(path.as_os_str().as_encoded_bytes().to_vec());
    match family {
        HostFamily::Macos => Ok(ExternalCommand {
            program: "pbcopy".to_owned(),
            args: Vec::new(),
            stdin,
        }),
        HostFamily::Windows => Ok(ExternalCommand {
            program: "clip".to_owned(),
            args: Vec::new(),
            stdin,
        }),
        HostFamily::Linux => Ok(ExternalCommand {
            program: "wl-copy".to_owned(),
            args: Vec::new(),
            stdin,
        }),
    }
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects WebviewWindow by value"
)]
pub fn photo_toggle_fullscreen(window: WebviewWindow) -> Result<PhotoFullscreenState, String> {
    let next = !window.is_fullscreen().map_err(|error| error.to_string())?;
    window.set_fullscreen(next).map_err(|error| error.to_string())?;
    Ok(PhotoFullscreenState { fullscreen: next })
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State and the command payload by value"
)]
pub fn photo_reveal_in_file_manager(
    media_state: State<'_, MediaWorkerState>,
    payload: PhotoSelectionPayload,
) -> Result<(), String> {
    let path = media_state.source_path(payload.asset_id, payload.location_key)?;
    run_external_command(&reveal_selection_command(current_host_family(), &path)?)
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State and the command payload by value"
)]
pub fn photo_copy_path(
    media_state: State<'_, MediaWorkerState>,
    payload: PhotoSelectionPayload,
) -> Result<(), String> {
    let path = media_state.source_path(payload.asset_id, payload.location_key)?;
    run_external_command(&copy_path_command(current_host_family(), &path)?)
}

fn require_path(path: &Path) -> Result<&Path, String> {
    if path.as_os_str().is_empty() {
        return Err("media source path is empty".to_owned());
    }
    Ok(path)
}

fn run_external_command(spec: &ExternalCommand) -> Result<(), String> {
    let mut command = Command::new(&spec.program);
    command.args(&spec.args);
    if spec.stdin.is_some() {
        command.stdin(Stdio::piped());
    }
    command.stdout(Stdio::null());
    command.stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|error| format!("failed to start {}: {error}", spec.program))?;
    if let Some(bytes) = &spec.stdin {
        let Some(mut stdin) = child.stdin.take() else {
            return Err(format!("{} did not accept stdin", spec.program));
        };
        stdin
            .write_all(bytes)
            .map_err(|error| format!("failed to write to {}: {error}", spec.program))?;
    }
    let status = child
        .wait()
        .map_err(|error| format!("{} did not exit: {error}", spec.program))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{} exited with {status}", spec.program))
    }
}

#[cfg(test)]
mod tests {
    use super::{HostFamily, copy_path_command, reveal_selection_command};
    use std::path::{Path, PathBuf};

    #[test]
    fn macos_reveal_uses_open_reveal_and_never_returns_the_path() -> Result<(), String> {
        let path = Path::new("/Pictures/été/photo.jpg");
        let command = reveal_selection_command(HostFamily::Macos, path)?;
        assert_eq!(command.program, "open");
        assert_eq!(
            command.args,
            vec![std::ffi::OsString::from("-R"), path.as_os_str().to_os_string()]
        );
        assert!(command.stdin.is_none());
        Ok(())
    }

    #[test]
    fn windows_reveal_selects_the_file_in_explorer() -> Result<(), String> {
        let path = PathBuf::from(r"C:\Photos\raw\shot.dng");
        let command = reveal_selection_command(HostFamily::Windows, &path)?;
        assert_eq!(command.program, "explorer");
        assert_eq!(
            command.args,
            vec![std::ffi::OsString::from(format!("/select,{}", path.display()))]
        );
        Ok(())
    }

    #[test]
    fn linux_reveal_opens_the_parent_folder() -> Result<(), String> {
        let path = Path::new("/home/me/Photos/shot.png");
        let command = reveal_selection_command(HostFamily::Linux, path)?;
        assert_eq!(command.program, "xdg-open");
        assert_eq!(command.args, vec![std::ffi::OsString::from("/home/me/Photos")]);
        Ok(())
    }

    #[test]
    fn copy_commands_pipe_the_path_to_the_system_clipboard() -> Result<(), String> {
        let path = Path::new("/tmp/a b.jpg");
        let macos = copy_path_command(HostFamily::Macos, path)?;
        assert_eq!(macos.program, "pbcopy");
        assert_eq!(macos.stdin.as_deref(), Some(path.as_os_str().as_encoded_bytes()));
        let windows = copy_path_command(HostFamily::Windows, path)?;
        assert_eq!(windows.program, "clip");
        let linux = copy_path_command(HostFamily::Linux, path)?;
        assert_eq!(linux.program, "wl-copy");
        Ok(())
    }

    #[test]
    fn empty_paths_are_rejected() {
        let empty = Path::new("");
        assert!(reveal_selection_command(HostFamily::Macos, empty).is_err());
        assert!(copy_path_command(HostFamily::Linux, empty).is_err());
    }
}
