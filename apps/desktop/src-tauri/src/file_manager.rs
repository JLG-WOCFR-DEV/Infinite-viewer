use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use cache_store::RgbaHistogram;
use catalog_store::{CatalogStore, CatalogStoreConfig};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State, WebviewWindow};
use uuid::Uuid;

use crate::exif_info::capture_info_from_bytes;
use crate::library_commands::catalog_database_path;
use crate::media_worker_host::MediaWorkerState;
use crate::preview_cache;

const MAX_CAPTURE_SCAN_BYTES: u64 = 1024 * 1024;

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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoTrashResult {
    pub trashed: bool,
    pub can_undo: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoUndoTrashResult {
    pub restored: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoHistogram {
    pub luma: Vec<u32>,
    pub red: Vec<u32>,
    pub green: Vec<u32>,
    pub blue: Vec<u32>,
}

impl PhotoHistogram {
    fn from_rgba_histogram(histogram: &RgbaHistogram) -> Self {
        Self {
            luma: histogram.luma.to_vec(),
            red: histogram.red.to_vec(),
            green: histogram.green.to_vec(),
            blue: histogram.blue.to_vec(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoInspectInfo {
    pub file_size_bytes: u64,
    pub modified_at_ms: Option<i64>,
    pub taken_at: Option<String>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub focal_length: Option<String>,
    pub aperture: Option<String>,
    pub shutter: Option<String>,
    pub iso: Option<String>,
    pub color_profile: Option<String>,
    pub histogram: Option<PhotoHistogram>,
}

#[derive(Clone)]
struct TrashedPhoto {
    asset_id: Uuid,
    original_path: PathBuf,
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

pub fn open_selection_command(family: HostFamily, path: &Path) -> Result<ExternalCommand, String> {
    let path = require_path(path)?;
    match family {
        HostFamily::Macos => Ok(ExternalCommand {
            program: "open".to_owned(),
            args: vec![path.as_os_str().to_os_string()],
            stdin: None,
        }),
        HostFamily::Windows => Ok(ExternalCommand {
            program: "cmd".to_owned(),
            args: vec![
                OsString::from("/C"),
                OsString::from("start"),
                OsString::from(""),
                path.as_os_str().to_os_string(),
            ],
            stdin: None,
        }),
        HostFamily::Linux => Ok(ExternalCommand {
            program: "xdg-open".to_owned(),
            args: vec![path.as_os_str().to_os_string()],
            stdin: None,
        }),
    }
}

pub fn open_with_picker_command(family: HostFamily, path: &Path) -> Result<ExternalCommand, String> {
    let path = require_path(path)?;
    match family {
        HostFamily::Macos => Ok(ExternalCommand {
            program: "osascript".to_owned(),
            args: vec![
                OsString::from("-e"),
                OsString::from(format!(
                    "tell application \"Finder\" to open POSIX file \"{}\" using (choose application)",
                    escape_applescript(&path.display().to_string())
                )),
            ],
            stdin: None,
        }),
        HostFamily::Windows => Ok(ExternalCommand {
            program: "rundll32".to_owned(),
            args: vec![
                OsString::from("shell32.dll,OpenAs_RunDLL"),
                path.as_os_str().to_os_string(),
            ],
            stdin: None,
        }),
        HostFamily::Linux => open_selection_command(family, path),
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

pub fn trash_selection_command(family: HostFamily, path: &Path) -> Result<ExternalCommand, String> {
    let path = require_path(path)?;
    match family {
        HostFamily::Macos => Ok(ExternalCommand {
            program: "osascript".to_owned(),
            args: vec![
                OsString::from("-e"),
                OsString::from(format!(
                    "tell application \"Finder\" to delete POSIX file \"{}\"",
                    escape_applescript(&path.display().to_string())
                )),
            ],
            stdin: None,
        }),
        HostFamily::Linux => Ok(ExternalCommand {
            program: "gio".to_owned(),
            args: vec![
                OsString::from("trash"),
                OsString::from("--"),
                path.as_os_str().to_os_string(),
            ],
            stdin: None,
        }),
        HostFamily::Windows => Ok(ExternalCommand {
            program: "powershell".to_owned(),
            args: vec![
                OsString::from("-NoProfile"),
                OsString::from("-Command"),
                OsString::from(format!(
                    "Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{}', 'OnlyErrorDialogs', 'SendToRecycleBin')",
                    path.display().to_string().replace('\'', "''")
                )),
            ],
            stdin: None,
        }),
    }
}

pub fn restore_trashed_command(
    family: HostFamily,
    original_path: &Path,
    trash_directory: &Path,
) -> Result<ExternalCommand, String> {
    let original_path = require_path(original_path)?;
    let file_name = original_path
        .file_name()
        .ok_or_else(|| "media source path has no file name".to_owned())?;
    match family {
        HostFamily::Windows => Err("restore from Recycle Bin is not available".to_owned()),
        HostFamily::Macos | HostFamily::Linux => Ok(ExternalCommand {
            program: "mv".to_owned(),
            args: vec![
                trash_directory.join(file_name).into_os_string(),
                original_path.as_os_str().to_os_string(),
            ],
            stdin: None,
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

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State and the command payload by value"
)]
pub fn photo_open_default(
    media_state: State<'_, MediaWorkerState>,
    payload: PhotoSelectionPayload,
) -> Result<(), String> {
    let path = media_state.source_path(payload.asset_id, payload.location_key)?;
    run_external_command(&open_selection_command(current_host_family(), &path)?)
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State and the command payload by value"
)]
pub fn photo_open_with(
    media_state: State<'_, MediaWorkerState>,
    payload: PhotoSelectionPayload,
) -> Result<(), String> {
    let path = media_state.source_path(payload.asset_id, payload.location_key)?;
    run_external_command(&open_with_picker_command(current_host_family(), &path)?)
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle, State and the command payload by value"
)]
pub fn photo_move_to_trash(
    app: AppHandle,
    media_state: State<'_, MediaWorkerState>,
    payload: PhotoSelectionPayload,
) -> Result<PhotoTrashResult, String> {
    let path = media_state.source_path(payload.asset_id, payload.location_key)?;
    run_external_command(&trash_selection_command(current_host_family(), &path)?)?;
    set_catalog_missing(&app, payload.asset_id, true)?;
    push_trashed_photo(TrashedPhoto {
        asset_id: payload.asset_id,
        original_path: path,
    })?;
    Ok(PhotoTrashResult {
        trashed: true,
        can_undo: true,
    })
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle, State and the command payload by value"
)]
pub fn photo_inspect_info(
    app: AppHandle,
    media_state: State<'_, MediaWorkerState>,
    payload: PhotoSelectionPayload,
) -> Result<PhotoInspectInfo, String> {
    let path = media_state.source_path(payload.asset_id, payload.location_key)?;
    let metadata = std::fs::metadata(&path).map_err(|_| "media file metadata is unavailable".to_owned())?;
    let capture = capture_info_from_bytes(&read_capture_prefix(&path)?);
    Ok(PhotoInspectInfo {
        file_size_bytes: metadata.len(),
        modified_at_ms: system_time_to_millis(metadata.modified().ok()),
        taken_at: capture.taken_at,
        camera: capture.camera,
        lens: capture.lens,
        focal_length: capture.focal_length,
        aperture: capture.aperture,
        shutter: capture.shutter,
        iso: capture.iso,
        color_profile: capture.color_profile,
        histogram: preview_cache::load_inspect_histogram(&app, payload.asset_id, payload.location_key)
            .as_ref()
            .map(PhotoHistogram::from_rgba_histogram),
    })
}

fn read_capture_prefix(path: &Path) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|_| "media file could not be read".to_owned())?;
    let mut bytes = Vec::new();
    file.take(MAX_CAPTURE_SCAN_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|_| "media file could not be read".to_owned())?;
    Ok(bytes)
}

fn system_time_to_millis(time: Option<SystemTime>) -> Option<i64> {
    time.and_then(|instant| instant.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri injects AppHandle by value")]
pub fn photo_undo_trash(app: AppHandle) -> Result<PhotoUndoTrashResult, String> {
    let Some(item) = pop_trashed_photo()? else {
        return Ok(PhotoUndoTrashResult { restored: false });
    };
    let family = current_host_family();
    let trash_directory =
        default_trash_directory(family).ok_or_else(|| "system trash directory is unavailable".to_owned())?;
    run_external_command(&restore_trashed_command(
        family,
        &item.original_path,
        &trash_directory,
    )?)?;
    set_catalog_missing(&app, item.asset_id, false)?;
    Ok(PhotoUndoTrashResult { restored: true })
}

fn trash_undo_stack() -> &'static Mutex<Vec<TrashedPhoto>> {
    static STACK: OnceLock<Mutex<Vec<TrashedPhoto>>> = OnceLock::new();
    STACK.get_or_init(|| Mutex::new(Vec::new()))
}

fn push_trashed_photo(item: TrashedPhoto) -> Result<(), String> {
    trash_undo_stack()
        .lock()
        .map_err(|_| "trash undo lock is poisoned".to_owned())?
        .push(item);
    Ok(())
}

fn pop_trashed_photo() -> Result<Option<TrashedPhoto>, String> {
    Ok(trash_undo_stack()
        .lock()
        .map_err(|_| "trash undo lock is poisoned".to_owned())?
        .pop())
}

fn default_trash_directory(family: HostFamily) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    match family {
        HostFamily::Macos => Some(PathBuf::from(home).join(".Trash")),
        HostFamily::Linux => Some(PathBuf::from(home).join(".local/share/Trash/files")),
        HostFamily::Windows => None,
    }
}

fn escape_applescript(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn set_catalog_missing(app: &AppHandle, asset_id: Uuid, missing: bool) -> Result<(), String> {
    let database_path = catalog_database_path(app)?;
    let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
        .map_err(|error| error.to_string())?;
    let updated_at = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_millis(),
    )
    .map_err(|_| "system clock is out of range".to_owned())?;
    if store
        .set_asset_missing(asset_id, missing, updated_at)
        .map_err(|error| error.to_string())?
    {
        Ok(())
    } else {
        Err("trashed asset is not in the catalogue".to_owned())
    }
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
    use super::{
        HostFamily, PhotoHistogram, PhotoInspectInfo, copy_path_command, escape_applescript,
        open_selection_command, open_with_picker_command, restore_trashed_command, reveal_selection_command,
        trash_selection_command,
    };
    use std::ffi::OsString;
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
        assert!(trash_selection_command(HostFamily::Macos, empty).is_err());
        assert!(open_selection_command(HostFamily::Macos, empty).is_err());
        assert!(open_with_picker_command(HostFamily::Linux, empty).is_err());
    }

    #[test]
    fn macos_open_uses_the_default_app_without_revealing() -> Result<(), String> {
        let path = Path::new("/Pictures/été/photo.jpg");
        let command = open_selection_command(HostFamily::Macos, path)?;
        assert_eq!(command.program, "open");
        assert_eq!(command.args, vec![path.as_os_str().to_os_string()]);
        assert!(!command.args.iter().any(|arg| arg == "-R"));
        Ok(())
    }

    #[test]
    fn macos_open_with_asks_finder_to_choose_an_application() -> Result<(), String> {
        let path = Path::new("/Pictures/été/photo.jpg");
        let command = open_with_picker_command(HostFamily::Macos, path)?;
        assert_eq!(command.program, "osascript");
        let script = command
            .args
            .iter()
            .find_map(|arg| arg.to_str().filter(|value| value.contains("choose application")))
            .ok_or_else(|| "missing choose application script".to_owned())?;
        assert!(script.contains("POSIX file"));
        assert!(script.contains("été"));
        Ok(())
    }

    #[test]
    fn windows_open_with_uses_the_system_picker() -> Result<(), String> {
        let path = PathBuf::from(r"C:\Photos\raw\shot.dng");
        let command = open_with_picker_command(HostFamily::Windows, &path)?;
        assert_eq!(command.program, "rundll32");
        assert_eq!(
            command.args,
            vec![
                OsString::from("shell32.dll,OpenAs_RunDLL"),
                path.as_os_str().to_os_string()
            ]
        );
        Ok(())
    }

    #[test]
    fn linux_open_opens_the_file_not_the_parent_folder() -> Result<(), String> {
        let path = Path::new("/home/me/Photos/shot.png");
        let command = open_selection_command(HostFamily::Linux, path)?;
        assert_eq!(command.program, "xdg-open");
        assert_eq!(command.args, vec![path.as_os_str().to_os_string()]);
        Ok(())
    }

    #[test]
    fn macos_trash_asks_finder_without_returning_the_path() -> Result<(), String> {
        let path = Path::new("/Pictures/été/photo.jpg");
        let command = trash_selection_command(HostFamily::Macos, path)?;
        assert_eq!(command.program, "osascript");
        assert!(
            command
                .args
                .iter()
                .any(|arg| arg.to_string_lossy().contains("delete POSIX file"))
        );
        assert!(
            command
                .args
                .iter()
                .any(|arg| arg.to_string_lossy().contains("été"))
        );
        assert_eq!(escape_applescript(r#"a"b\c"#), r#"a\"b\\c"#);
        Ok(())
    }

    #[test]
    fn restore_moves_the_trashed_name_back_to_the_original_path() -> Result<(), String> {
        let original = Path::new("/Pictures/été/photo.jpg");
        let trash = Path::new("/Users/me/.Trash");
        let command = restore_trashed_command(HostFamily::Macos, original, trash)?;
        assert_eq!(command.program, "mv");
        assert_eq!(
            command.args,
            vec![
                OsString::from("/Users/me/.Trash/photo.jpg"),
                original.as_os_str().to_os_string()
            ]
        );
        assert!(restore_trashed_command(HostFamily::Windows, original, trash).is_err());
        Ok(())
    }

    #[test]
    fn inspect_info_serializes_capture_fields_without_a_path() -> Result<(), String> {
        let json = serde_json::to_value(PhotoInspectInfo {
            file_size_bytes: 2048,
            modified_at_ms: Some(1_700_000_000_000),
            taken_at: Some("2024-09-15T20:30:01".to_owned()),
            camera: Some("Apple iPhone 15 Pro".to_owned()),
            lens: None,
            focal_length: Some("24 mm".to_owned()),
            aperture: Some("f/1.8".to_owned()),
            shutter: Some("1/120".to_owned()),
            iso: Some("ISO 64".to_owned()),
            color_profile: Some("sRGB".to_owned()),
            histogram: Some(PhotoHistogram {
                luma: vec![4, 0],
                red: vec![0, 4],
                green: vec![1, 3],
                blue: vec![2, 2],
            }),
        })
        .map_err(|error| error.to_string())?;
        assert!(json.get("path").is_none());
        assert!(json.get("originalPath").is_none());
        assert!(json.get("pixels").is_none());
        assert_eq!(
            json.get("fileSizeBytes").and_then(serde_json::Value::as_u64),
            Some(2048)
        );
        assert_eq!(
            json.get("takenAt").and_then(serde_json::Value::as_str),
            Some("2024-09-15T20:30:01")
        );
        assert_eq!(
            json.pointer("/histogram/luma")
                .and_then(serde_json::Value::as_array)
                .map(Vec::len),
            Some(2)
        );
        Ok(())
    }
}
