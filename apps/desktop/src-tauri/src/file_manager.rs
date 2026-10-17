use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
#[cfg(not(target_os = "macos"))]
use std::path::PathBuf;
use std::process::{Command, Stdio};
#[cfg(any(not(target_os = "macos"), feature = "e2e"))]
use std::sync::Mutex;
#[cfg(not(target_os = "macos"))]
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use cache_store::RgbaHistogram;
use catalog_store::{CatalogStore, CatalogStoreConfig};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager as _, State, WebviewWindow};
use uuid::Uuid;

use crate::exif_info::capture_info_from_bytes;
use crate::library_commands::catalog_database_path;
use crate::library_watcher::LibraryWatchState;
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

#[cfg(not(target_os = "macos"))]
#[derive(Clone)]
struct TrashedPhoto {
    asset_id: Uuid,
    location_key: Uuid,
    original_path: PathBuf,
    source_restored: bool,
    #[cfg(target_os = "macos")]
    trashed_path: PathBuf,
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

#[cfg(any(not(target_os = "macos"), test))]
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

#[cfg(any(not(target_os = "macos"), test))]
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
pub fn photo_copy_name(
    media_state: State<'_, MediaWorkerState>,
    payload: PhotoSelectionPayload,
) -> Result<(), String> {
    let path = media_state.source_path(payload.asset_id, payload.location_key)?;
    let name = path
        .file_name()
        .ok_or_else(|| "The selected file has no name".to_owned())?;
    atlas_platform_integration::clipboard::copy_text(&name.to_string_lossy())
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State and the command payload by value"
)]
pub fn photo_copy_file(
    media_state: State<'_, MediaWorkerState>,
    payload: PhotoSelectionPayload,
) -> Result<(), String> {
    let path = media_state.source_path(payload.asset_id, payload.location_key)?;
    atlas_platform_integration::clipboard::copy_file(&path).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn photo_copy_image(app: AppHandle, payload: PhotoSelectionPayload) -> Result<(), String> {
    crate::native_work::run(app, move |app| async move {
        let recipe = crate::photo_edit::current_recipe(&app, payload).await?;
        let crate::media_worker_host::NativeDecodedMedia::Image(image) = app
            .state::<MediaWorkerState>()
            .request_native_media(
                payload.asset_id,
                payload.location_key,
                atlas_media_protocol::MediaJobKind::DecodeEditedImage { recipe },
            )
            .await?
        else {
            return Err("The displayed image could not be copied".to_owned());
        };
        tauri::async_runtime::spawn_blocking(move || {
            let state = app.state::<MediaWorkerState>();
            let result = (|| {
                let expected = u64::from(image.image.stride_bytes) * u64::from(image.image.height);
                let payload = state.read_verified_lease(&image.lease, image.asset_id, expected)?;
                atlas_platform_integration::clipboard::copy_image(
                    image.image.width,
                    image.image.height,
                    &payload.bytes,
                )
                .map_err(|error| error.to_string())
            })();
            let release = state.release_lease(image.lease.lease_id);
            result.and(release)
        })
        .await
        .map_err(|_| "The clipboard operation stopped unexpectedly".to_owned())?
    })
    .await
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
pub async fn photo_move_to_trash(
    app: AppHandle,
    payload: PhotoSelectionPayload,
) -> Result<PhotoTrashResult, String> {
    crate::native_work::run(app, |app| async move {
        let state_app = app.clone();
        let media_state = state_app.state::<MediaWorkerState>();
        let scan_permit = app.state::<LibraryWatchState>().acquire_scan_permit().await;
        let path = media_state.source_path(payload.asset_id, payload.location_key)?;
        tauri::async_runtime::spawn_blocking(move || {
            let _permit = scan_permit;
            trash_photo_file(&app, &path, payload)
        })
        .await
        .map_err(|_| "the file action stopped unexpectedly".to_owned())?
    })
    .await
}

fn trash_photo_file(
    app: &AppHandle,
    path: &Path,
    payload: PhotoSelectionPayload,
) -> Result<PhotoTrashResult, String> {
    #[cfg(target_os = "macos")]
    {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_database_path(app)?))
            .map_err(|error| error.to_string())?;
        crate::trash_journal_host::move_to_trash(
            &mut store,
            &crate::trash_journal_host::MacosTrashFilesystem,
            path,
            payload.asset_id,
            payload.location_key,
        )?;
        Ok(PhotoTrashResult {
            trashed: true,
            can_undo: true,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut history = trash_undo_stack()
            .lock()
            .map_err(|_| "trash undo lock is poisoned".to_owned())?;
        #[cfg(target_os = "macos")]
        let trashed_path = crate::macos_trash::move_to_trash(&path)?;
        #[cfg(not(target_os = "macos"))]
        run_external_command(&trash_selection_command(current_host_family(), &path)?)?;
        history.push(TrashedPhoto {
            asset_id: payload.asset_id,
            location_key: payload.location_key,
            original_path: path.to_path_buf(),
            source_restored: false,
            #[cfg(target_os = "macos")]
            trashed_path,
        });
        drop(history);
        set_catalog_file_missing(app, payload.asset_id, payload.location_key, true)?;
        Ok(PhotoTrashResult {
            trashed: true,
            can_undo: !cfg!(target_os = "windows"),
        })
    }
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
pub async fn photo_undo_trash(app: AppHandle) -> Result<PhotoUndoTrashResult, String> {
    crate::native_work::run(app, |app| async move {
        let scan_permit = app.state::<LibraryWatchState>().acquire_scan_permit().await;
        tauri::async_runtime::spawn_blocking(move || {
            let _permit = scan_permit;
            restore_last_trashed_photo(&app)
        })
        .await
        .map_err(|_| "the restore action stopped unexpectedly".to_owned())?
    })
    .await
}

fn restore_last_trashed_photo(app: &AppHandle) -> Result<PhotoUndoTrashResult, String> {
    #[cfg(target_os = "macos")]
    {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_database_path(app)?))
            .map_err(|error| error.to_string())?;
        Ok(PhotoUndoTrashResult {
            restored: crate::trash_journal_host::undo(
                &mut store,
                &crate::trash_journal_host::MacosTrashFilesystem,
            )?,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut history = trash_undo_stack()
            .lock()
            .map_err(|_| "trash undo lock is poisoned".to_owned())?;
        let Some(item) = history.last_mut() else {
            return Ok(PhotoUndoTrashResult { restored: false });
        };
        if !item.source_restored {
            #[cfg(target_os = "macos")]
            crate::macos_trash::restore(&item.trashed_path, &item.original_path)?;
            #[cfg(not(target_os = "macos"))]
            {
                if item
                    .original_path
                    .try_exists()
                    .map_err(|_| "restore destination is unavailable")?
                {
                    return Err("restore destination is already occupied".to_owned());
                }
                let family = current_host_family();
                let directory =
                    default_trash_directory(family).ok_or("system trash directory is unavailable")?;
                run_external_command(&restore_trashed_command(family, &item.original_path, &directory)?)?;
            }
            item.source_restored = true;
        }
        set_catalog_file_missing(app, item.asset_id, item.location_key, false)?;
        history.pop();
        drop(history);
        Ok(PhotoUndoTrashResult { restored: true })
    }
}

#[cfg(not(target_os = "macos"))]
fn trash_undo_stack() -> &'static Mutex<Vec<TrashedPhoto>> {
    static STACK: OnceLock<Mutex<Vec<TrashedPhoto>>> = OnceLock::new();
    STACK.get_or_init(|| Mutex::new(Vec::new()))
}

#[cfg(feature = "e2e")]
#[tauri::command]
pub fn photo_e2e_arm_trash_interrupt(stage: u8, hold: Option<bool>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        crate::trash_journal_host::arm_e2e_interrupt(stage, hold.unwrap_or(false))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (stage, hold);
        Err("durable trash interruption is macOS-only".to_owned())
    }
}

#[cfg(feature = "e2e")]
#[tauri::command]
pub fn photo_e2e_trash_interrupt_reached() -> u8 {
    #[cfg(target_os = "macos")]
    {
        crate::trash_journal_host::e2e_reached()
    }
    #[cfg(not(target_os = "macos"))]
    {
        0
    }
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri supplies owned E2E command arguments"
)]
pub fn photo_e2e_trash_recovery_probe(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_database_path(&app)?))
            .map_err(|error| error.to_string())?;
        crate::trash_journal_host::e2e_recovery_probe(&mut store)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("durable trash recovery probe is macOS-only".to_owned())
    }
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri supplies owned E2E command arguments"
)]
pub fn photo_e2e_trash_undo_available(app: AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_database_path(&app)?))
            .map_err(|error| error.to_string())?;
        Ok(store.last_trash().map_err(|error| error.to_string())?.is_some())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        trash_undo_stack()
            .lock()
            .map(|history| !history.is_empty())
            .map_err(|_| "trash fixture history lock is poisoned".to_owned())
    }
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri supplies owned E2E command arguments"
)]
pub fn photo_e2e_restore_owned_trash_fixture(
    app: AppHandle,
    payload: PhotoSelectionPayload,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use atlas_native_file_id::{NativeFileIdProbe, probe_path};
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_database_path(&app)?))
            .map_err(|error| error.to_string())?;
        let source = store
            .resolve_native_location(payload.asset_id, payload.location_key)
            .map_err(|error| error.to_string())?;
        let name = source
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("invalid fixture name")?;
        let uuid = name
            .strip_prefix("iv-owned-restart-trash-")
            .and_then(|name| name.strip_suffix(".png"))
            .ok_or("not an owned trash fixture")?;
        Uuid::parse_str(uuid).map_err(|_| "invalid owned fixture UUID")?;
        let receipt = crate::macos_trash::trash_directory_for(&source.path)?.join(name);
        let expected = source
            .expected_file_id_key
            .ok_or("fixture lacks native identity")?;
        if !matches!(probe_path(&receipt), Ok(NativeFileIdProbe::Supported(actual)) if actual == expected) {
            return Err("owned fixture receipt identity changed".to_owned());
        }
        crate::macos_trash::restore(&receipt, &source.path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, payload);
        Err("owned fixture recovery is macOS-only".to_owned())
    }
}

#[cfg(not(target_os = "macos"))]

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

#[cfg(not(target_os = "macos"))]
fn set_catalog_file_missing(
    app: &AppHandle,
    asset_id: Uuid,
    location_key: Uuid,
    missing: bool,
) -> Result<(), String> {
    let database_path = catalog_database_path(app)?;
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
        .map_err(|error| error.to_string())?;
    let updated_at = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_millis(),
    )
    .map_err(|_| "system clock is out of range".to_owned())?;
    store
        .set_file_location_missing(asset_id, location_key, missing, updated_at)
        .map_err(|error| error.to_string())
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

#[cfg(feature = "e2e")]
static E2E_CLIPBOARD_SNAPSHOT: Mutex<Option<atlas_platform_integration::clipboard::ClipboardSnapshot>> =
    Mutex::new(None);

#[cfg(feature = "e2e")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardE2eObservation {
    name_matches: bool,
    file_matches: bool,
    image_width: Option<usize>,
    image_height: Option<usize>,
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State and payload by value"
)]
pub fn photo_e2e_clipboard(
    media_state: State<'_, MediaWorkerState>,
    payload: PhotoSelectionPayload,
    operation: String,
) -> Result<ClipboardE2eObservation, String> {
    use atlas_platform_integration::clipboard;
    match operation.as_str() {
        "save" => {
            let mut saved = E2E_CLIPBOARD_SNAPSHOT
                .lock()
                .map_err(|_| "clipboard backup lock is poisoned".to_owned())?;
            if saved.is_none() {
                *saved = Some(clipboard::save_snapshot().map_err(|error| error.to_string())?);
            }
        }
        "restore" => {
            let saved = E2E_CLIPBOARD_SNAPSHOT
                .lock()
                .map_err(|_| "clipboard backup lock is poisoned".to_owned())?
                .take();
            if let Some(saved) = saved {
                clipboard::restore_snapshot(saved).map_err(|error| error.to_string())?;
            }
        }
        "observe" => {}
        _ => return Err("Unknown clipboard test operation".to_owned()),
    }
    // Saving/restoring must never inspect or serialize the user's existing clipboard.
    if operation != "observe" {
        return Ok(ClipboardE2eObservation {
            name_matches: false,
            file_matches: false,
            image_width: None,
            image_height: None,
        });
    }
    let path = media_state.source_path(payload.asset_id, payload.location_key)?;
    let observation = clipboard::observe(&path).map_err(|error| error.to_string())?;
    Ok(ClipboardE2eObservation {
        name_matches: observation.name_matches,
        file_matches: observation.file_matches,
        image_width: observation.image_dimensions.map(|dimensions| dimensions.0),
        image_height: observation.image_dimensions.map(|dimensions| dimensions.1),
    })
}
