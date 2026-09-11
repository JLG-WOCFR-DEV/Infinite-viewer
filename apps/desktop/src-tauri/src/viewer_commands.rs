use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use atlas_app::BrowseAssetPayload;
use atlas_native_path_key::NativePathKey;
use atlas_viewer_session::{
    ContentItemId, ContentRevision, DeliveryDecision, EnumerationCancellation, NavigateCommand, SessionItem,
    SourceCapabilityId, SourceRef, ViewerSession, ViewerSnapshot, enumerate_direct_siblings,
    image_candidate_media_type, path_is_image_candidate,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

use crate::media_worker_host::MediaWorkerState;

pub const VIEWER_SNAPSHOT_EVENT: &str = "viewer://snapshot";
pub const VIEWER_OPENED_EVENT: &str = "viewer://opened";

const IMAGE_DIALOG_EXTENSIONS: &[&str] = &[
    "apng", "avif", "bmp", "dds", "dng", "exr", "gif", "hdr", "heic", "heif", "ico", "j2k", "jp2", "jpeg",
    "jpg", "jxl", "png", "psd", "svg", "svgz", "tif", "tiff", "webp",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropIntent {
    Folder,
    Images,
    Mixed,
    Rejected,
}

#[derive(Debug, Default)]
pub struct ViewerSessionState {
    inner: Mutex<ViewerSessionInner>,
}

#[derive(Debug, Default)]
struct ViewerSessionInner {
    session: Option<ViewerSession>,
    pending_paths: VecDeque<PathBuf>,
    dimensions: HashMap<Uuid, (u32, u32)>,
    wrap_navigation: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewerSessionPage {
    pub snapshot: ViewerSnapshot,
    pub items: Vec<BrowseAssetPayload>,
}

impl ViewerSessionState {
    pub fn enqueue_open_path(&self, path: PathBuf) -> Result<(), String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        inner.pending_paths.clear();
        inner.pending_paths.push_back(path);
        drop(inner);
        Ok(())
    }

    pub fn take_pending_path(&self) -> Result<Option<PathBuf>, String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        Ok(inner.pending_paths.pop_back())
    }

    pub fn wrap_navigation(&self) -> Result<bool, String> {
        let inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        Ok(inner.wrap_navigation)
    }

    pub fn set_wrap_navigation(&self, wrap: bool) -> Result<Option<ViewerSessionPage>, String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        inner.wrap_navigation = wrap;
        if let Some(session) = inner.session.as_mut() {
            session.set_wrap_navigation(wrap);
        }
        Ok(inner
            .session
            .as_ref()
            .map(|session| session_page(session, &inner.dimensions)))
    }

    pub fn present_item(&self, item_id: Uuid) -> Result<Option<ViewerSessionPage>, String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        {
            let Some(session) = inner.session.as_mut() else {
                return Ok(None);
            };
            let generation = session.request_generation();
            if session.present(ContentItemId::from_uuid(item_id), generation) != DeliveryDecision::Present {
                return Ok(None);
            }
        }
        Ok(inner
            .session
            .as_ref()
            .map(|session| session_page(session, &inner.dimensions)))
    }

    pub fn record_item_dimensions(
        &self,
        item_id: Uuid,
        width: u32,
        height: u32,
    ) -> Result<Option<ViewerSessionPage>, String> {
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        inner.dimensions.insert(item_id, (width, height));
        let Some(session) = inner.session.as_ref() else {
            return Ok(None);
        };
        Ok(Some(session_page(session, &inner.dimensions)))
    }
}

pub fn last_dropped_image(paths: &[PathBuf]) -> Option<PathBuf> {
    paths
        .iter()
        .rev()
        .find(|path| path.is_file() && path_is_image_candidate(path))
        .cloned()
}

pub fn classify_drop(paths: &[PathBuf]) -> DropIntent {
    if paths.is_empty() {
        return DropIntent::Rejected;
    }
    let folders = paths.iter().filter(|path| path.is_dir()).count();
    let images = paths
        .iter()
        .filter(|path| path.is_file() && path_is_image_candidate(path))
        .count();
    if folders == paths.len() {
        DropIntent::Folder
    } else if images == paths.len() {
        DropIntent::Images
    } else if images > 0 {
        DropIntent::Mixed
    } else {
        DropIntent::Rejected
    }
}

pub fn handle_run_event(app: &AppHandle, event: &tauri::RunEvent) {
    if let tauri::RunEvent::Opened { urls } = event {
        let mut last_file = None;
        for url in urls {
            if let Ok(path) = url.to_file_path()
                && path.is_file()
                && path_is_image_candidate(&path)
            {
                last_file = Some(path);
            }
        }
        if let Some(path) = last_file {
            let _ = open_image_path(app, &path);
        }
    }
}

pub fn enqueue_startup_paths(state: &ViewerSessionState) -> Result<(), String> {
    let last = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .rfind(|path| path.is_file() && path_is_image_candidate(path));
    if let Some(path) = last {
        state.enqueue_open_path(path)?;
    }
    Ok(())
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for the native command"
)]
pub async fn viewer_choose_image(app: AppHandle) -> Result<Option<ViewerSessionPage>, String> {
    let selected = tokio::task::spawn_blocking({
        let app = app.clone();
        move || {
            app.dialog()
                .file()
                .set_title("Ouvrir une image")
                .add_filter("Images", IMAGE_DIALOG_EXTENSIONS)
                .blocking_pick_file()
        }
    })
    .await
    .map_err(|error| format!("image picker task failed: {error}"))?;
    let Some(selected) = selected else {
        return Ok(None);
    };
    let path = selected
        .into_path()
        .map_err(|_| "selected image capability is invalid".to_owned())?;
    Ok(Some(open_image_path(&app, &path)?))
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for the native command"
)]
pub fn viewer_snapshot(state: State<'_, ViewerSessionState>) -> Result<Option<ViewerSessionPage>, String> {
    let inner = state
        .inner
        .lock()
        .map_err(|_| "viewer session lock is poisoned".to_owned())?;
    Ok(inner
        .session
        .as_ref()
        .map(|session| session_page(session, &inner.dimensions)))
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for the native command"
)]
pub fn viewer_set_wrap(app: AppHandle, wrap: bool) -> Result<Option<ViewerSessionPage>, String> {
    let state = app.state::<ViewerSessionState>();
    let page = state.set_wrap_navigation(wrap)?;
    if let Some(page) = &page {
        let _ = app.emit(VIEWER_SNAPSHOT_EVENT, page);
    }
    Ok(page)
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for the native command"
)]
pub fn viewer_navigate(
    app: AppHandle,
    state: State<'_, ViewerSessionState>,
    media: State<'_, MediaWorkerState>,
    command: String,
    content_revision: u64,
) -> Result<ViewerSessionPage, String> {
    let parsed = match command.as_str() {
        "previous" => NavigateCommand::Previous,
        "next" => NavigateCommand::Next,
        "first" => NavigateCommand::First,
        "last" => NavigateCommand::Last,
        other => return Err(format!("unsupported viewer navigation command: {other}")),
    };
    let page = {
        let mut inner = state
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        {
            let session = inner
                .session
                .as_mut()
                .ok_or_else(|| "viewer session is not open".to_owned())?;
            session
                .navigate(ContentRevision::from_raw(content_revision), parsed)
                .map_err(|error| error.to_string())?;
            submit_session_preloads(&media, session)?;
        }
        inner
            .session
            .as_ref()
            .map(|session| session_page(session, &inner.dimensions))
            .ok_or_else(|| "viewer session is not open".to_owned())?
    };
    let _ = app.emit(VIEWER_SNAPSHOT_EVENT, &page);
    Ok(page)
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for the native command"
)]
pub fn viewer_consume_pending(
    app: AppHandle,
    session: State<'_, ViewerSessionState>,
) -> Result<Option<ViewerSessionPage>, String> {
    let Some(path) = session.take_pending_path()? else {
        return viewer_snapshot(session);
    };
    Ok(Some(open_image_path(&app, &path)?))
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle by value for the feature-gated native E2E command"
)]
pub fn viewer_e2e_open_path(app: AppHandle, path: String) -> Result<ViewerSessionPage, String> {
    open_image_path(&app, Path::new(&path))
}

pub fn open_image_path(app: &AppHandle, path: &Path) -> Result<ViewerSessionPage, String> {
    let canonical = path
        .canonicalize()
        .map_err(|_| "selected image could not be opened".to_owned())?;
    if !canonical.is_file() {
        return Err("selected path is not an image file".to_owned());
    }
    let path_key = NativePathKey::from_absolute_path(&canonical)
        .map_err(|_| "selected image path is invalid".to_owned())?;
    let file_name = path_key
        .file_name_payload()
        .map_err(|_| "selected image name is invalid".to_owned())?
        .to_vec();
    let capability_id = SourceCapabilityId::new();
    let item = SessionItem {
        item_id: ContentItemId::new(),
        source: SourceRef::SessionCapability { capability_id },
        path_key,
        file_name,
    };
    let wrap = app.state::<ViewerSessionState>().wrap_navigation()?;
    let mut session = ViewerSession::open_file(item, capability_id);
    session.set_wrap_navigation(wrap);
    let listing = enumerate_direct_siblings(&canonical, false, &EnumerationCancellation::default())
        .map_err(|_| "the parent folder could not be listed".to_owned())?;
    session
        .apply_direct_listing(listing)
        .map_err(|error| error.to_string())?;

    let media = app.state::<MediaWorkerState>();
    media.clear_session_sources()?;
    for item in session.items() {
        let path = item
            .path_key
            .to_path_buf()
            .map_err(|_| "session item path is invalid".to_owned())?;
        media.register_session_source(item.item_id.as_uuid(), &path)?;
    }

    let page = session_page(&session, &HashMap::new());
    submit_session_preloads(&media, &session)?;

    let viewer_state = app.state::<ViewerSessionState>();
    let mut inner = viewer_state
        .inner
        .lock()
        .map_err(|_| "viewer session lock is poisoned".to_owned())?;
    inner.session = Some(session);
    inner.pending_paths.clear();
    inner.dimensions.clear();
    drop(inner);
    let _ = app.emit(VIEWER_SNAPSHOT_EVENT, &page);
    let _ = app.emit(VIEWER_OPENED_EVENT, &page);
    Ok(page)
}

const SNAPSHOT_UI_ITEM_LIMIT: usize = 256;

fn session_page(session: &ViewerSession, dimensions: &HashMap<Uuid, (u32, u32)>) -> ViewerSessionPage {
    let snapshot = session.snapshot();
    let items = session.items();
    let requested_index = session
        .requested_item_id()
        .and_then(|requested| items.iter().position(|item| item.item_id == requested))
        .unwrap_or(0);
    let window = snapshot_item_window(items.len(), requested_index, SNAPSHOT_UI_ITEM_LIMIT);
    ViewerSessionPage {
        snapshot,
        items: items
            .iter()
            .enumerate()
            .skip(window.start)
            .take(window.len)
            .map(|(index, item)| session_item_payload(session.id().as_uuid(), index, item, dimensions))
            .collect(),
    }
}

struct ItemWindow {
    start: usize,
    len: usize,
}

fn snapshot_item_window(len: usize, requested_index: usize, limit: usize) -> ItemWindow {
    if len <= limit {
        return ItemWindow { start: 0, len };
    }
    let half = limit / 2;
    let start = requested_index
        .saturating_sub(half)
        .min(len.saturating_sub(limit));
    ItemWindow { start, len: limit }
}

fn session_item_display_name(item: &SessionItem) -> String {
    item.path_key
        .to_path_buf()
        .ok()
        .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| String::from_utf8_lossy(&item.file_name).into_owned())
}

fn session_item_payload(
    session_id: Uuid,
    layout_index: usize,
    item: &SessionItem,
    dimensions: &HashMap<Uuid, (u32, u32)>,
) -> BrowseAssetPayload {
    let file_name = session_item_display_name(item);
    let (width, height) = dimensions
        .get(&item.item_id.as_uuid())
        .copied()
        .map_or((None, None), |(width, height)| (Some(width), Some(height)));
    BrowseAssetPayload {
        asset_id: item.item_id.to_string(),
        location_key: item.item_id.to_string(),
        layout_index,
        root_id: session_id.to_string(),
        relative_path: file_name.clone(),
        file_name,
        media_type: image_candidate_media_type(&item.file_name, item.path_key.platform()).to_owned(),
        width,
        height,
        rating: 0,
        favorite: false,
        label: None,
        missing: false,
        geometry_revision: 0,
        quarter_turns: 0,
        straighten_degrees: 0.0,
        crop: None,
        preview_cache_path: None,
        canvas_rect: None,
    }
}

fn submit_session_preloads(media: &MediaWorkerState, session: &ViewerSession) -> Result<(), String> {
    let requested = session.requested_item_id();
    let preload = session.preload_item_ids();
    for item in session.items() {
        if !preload.contains(&item.item_id) {
            continue;
        }
        let max_edge = session_item_preview_edge(requested == Some(item.item_id));
        let priority = if requested == Some(item.item_id) {
            atlas_media_protocol::JobPriority::Focus
        } else {
            atlas_media_protocol::JobPriority::Predicted
        };
        submit_preview_now(
            media,
            item.item_id.as_uuid(),
            item.item_id.as_uuid(),
            0,
            max_edge,
            priority,
        )?;
    }
    Ok(())
}

const fn session_item_preview_edge(requested: bool) -> u16 {
    if requested {
        renderer_wgpu::BROWSE_PREVIEW_LOD
    } else {
        renderer_wgpu::FOCUS_PREVIEW_LOD
    }
}

fn submit_preview_now(
    media: &MediaWorkerState,
    asset_id: Uuid,
    location_key: Uuid,
    geometry_revision: u64,
    max_edge: u16,
    priority: atlas_media_protocol::JobPriority,
) -> Result<(), String> {
    media.submit_preview_job(asset_id, location_key, geometry_revision, max_edge, priority)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DropIntent, classify_drop};

    #[test]
    fn drop_intent_separates_folders_from_images() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|error| error.to_string())?;
        let folder = root.path().join("album");
        let image = root.path().join("photo.jpg");
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        std::fs::write(&image, [1_u8, 2, 3]).map_err(|error| error.to_string())?;
        let notes = root.path().join("notes.txt");
        std::fs::write(&notes, b"not an image").map_err(|error| error.to_string())?;
        assert_eq!(classify_drop(std::slice::from_ref(&folder)), DropIntent::Folder);
        assert_eq!(classify_drop(std::slice::from_ref(&image)), DropIntent::Images);
        let vector = root.path().join("icon.svg");
        std::fs::write(&vector, b"<svg xmlns='http://www.w3.org/2000/svg'/>")
            .map_err(|error| error.to_string())?;
        assert_eq!(classify_drop(std::slice::from_ref(&vector)), DropIntent::Images);
        assert_eq!(classify_drop(&[folder, image]), DropIntent::Mixed);
        assert_eq!(classify_drop(std::slice::from_ref(&notes)), DropIntent::Rejected);
        Ok(())
    }

    #[test]
    fn snapshot_window_keeps_the_requested_item_without_sending_the_whole_folder() {
        let small = super::snapshot_item_window(12, 3, 256);
        assert_eq!(small.start, 0);
        assert_eq!(small.len, 12);
        let start = super::snapshot_item_window(400, 10, 256);
        assert_eq!(start.start, 0);
        assert_eq!(start.len, 256);
        let late = super::snapshot_item_window(400, 300, 256);
        assert_eq!(late.start, 144);
        assert_eq!(late.len, 256);
    }

    #[test]
    fn session_preloads_browse_lod_for_the_requested_photo_until_fit_size_is_known() {
        assert_eq!(super::session_item_preview_edge(true), 160);
        assert_eq!(super::session_item_preview_edge(false), 640);
        assert_ne!(
            super::session_item_preview_edge(true),
            renderer_wgpu::PHOTO_DETAIL_MAX_EDGE
        );
    }
}
