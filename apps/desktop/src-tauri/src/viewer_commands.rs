use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use atlas_app::{AssetGeometryPayload, BrowseAssetPayload, NormalizedCropPayload};
use atlas_geometry_core::{GeometryEdit, NormalizedRect, PixelSize};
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

use crate::media_worker_host::{MediaWorkerState, PreviewDestination};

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
    open_revision: u64,
    publication_revision: u64,
    session: Option<ViewerSession>,
    pending_paths: VecDeque<PathBuf>,
    dimensions: HashMap<Uuid, (u32, u32)>,
    wrap_navigation: bool,
    geometry: HashMap<Uuid, GeometryEdit>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewerSessionPage {
    pub publication_revision: u64,
    pub snapshot: ViewerSnapshot,
    pub items: Vec<BrowseAssetPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewerSessionRetirement {
    pub publication_revision: u64,
    pub retired_session_id: Option<String>,
}

const MAX_PUBLICATION_REVISION: u64 = 9_007_199_254_740_991;

impl ViewerSessionInner {
    fn next_publication_revision(&self) -> Result<u64, String> {
        self.publication_revision
            .checked_add(1)
            .filter(|revision| *revision <= MAX_PUBLICATION_REVISION)
            .ok_or_else(|| "viewer publication revision exhausted".to_owned())
    }

    // Every page is captured and stamped under the same mutex, including reads
    // and metadata updates whose navigation sequence did not change.
    fn capture_page(&mut self) -> Result<Option<ViewerSessionPage>, String> {
        let Some(session) = self.session.as_ref() else {
            return Ok(None);
        };
        let revision = self.next_publication_revision()?;
        let page = session_page(session, &self.dimensions, &self.geometry, revision);
        self.publication_revision = revision;
        Ok(Some(page))
    }
}

impl ViewerSessionState {
    pub fn begin_open(&self) -> Result<u64, String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        inner.open_revision = inner
            .open_revision
            .checked_add(1)
            .ok_or("viewer open revision exhausted")?;
        Ok(inner.open_revision)
    }

    fn with_current_open<T>(
        &self,
        revision: u64,
        operation: impl FnOnce(&mut ViewerSessionInner) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        if inner.open_revision != revision {
            return Err("viewer open was superseded by a context change".to_owned());
        }
        let result = operation(&mut inner);
        drop(inner);
        result
    }

    fn retire_at_revision(
        &self,
        expected: Option<u64>,
        clear_sources: impl FnOnce() -> Result<(), String>,
    ) -> Result<ViewerSessionRetirement, String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        if expected.is_some_and(|revision| revision != inner.open_revision) {
            return Err("source intake was superseded by a newer open intent".to_owned());
        }
        let publication_revision = inner.next_publication_revision()?;
        inner.open_revision = inner
            .open_revision
            .checked_add(1)
            .ok_or("viewer open revision exhausted")?;
        clear_sources()?;
        let retired = inner.session.take().map(|session| session.snapshot().session_id);
        inner.pending_paths.clear();
        inner.dimensions.clear();
        inner.geometry.clear();
        inner.publication_revision = publication_revision;
        drop(inner);
        Ok(ViewerSessionRetirement {
            publication_revision,
            retired_session_id: retired,
        })
    }
    #[cfg(test)]
    fn retire(&self, clear_sources: impl FnOnce() -> Result<(), String>) -> Result<Option<String>, String> {
        self.retire_at_revision(None, clear_sources)
            .map(|retired| retired.retired_session_id)
    }
    pub fn color_recipe_key(&self, asset_id: Uuid) -> Result<Option<String>, String> {
        let inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        Ok(inner
            .session
            .as_ref()
            .and_then(|session| {
                session
                    .items()
                    .iter()
                    .find(|item| item.item_id.as_uuid() == asset_id)
            })
            .map(|item| format!("session:{}", blake3::hash(item.path_key.as_blob()).to_hex())))
    }

    pub fn edit_geometry(
        &self,
        asset_ids: &[Uuid],
        action: SessionGeometryAction,
    ) -> Result<Option<Vec<AssetGeometryPayload>>, String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        edit_session_geometry(&mut inner, asset_ids, action)
    }

    pub fn enqueue_open_path(&self, path: PathBuf) -> Result<(), String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        inner.pending_paths.clear();
        inner.pending_paths.push_back(path);
        inner.open_revision = inner
            .open_revision
            .checked_add(1)
            .ok_or("viewer open revision exhausted")?;
        drop(inner);
        Ok(())
    }

    pub fn take_pending_path(&self) -> Result<Option<(PathBuf, u64)>, String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "viewer session lock is poisoned".to_owned())?;
        Ok(inner
            .pending_paths
            .pop_back()
            .map(|path| (path, inner.open_revision)))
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
        inner.capture_page()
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
        inner.capture_page()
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
        if !inner.session.as_ref().is_some_and(|session| {
            session
                .items()
                .iter()
                .any(|item| item.item_id.as_uuid() == item_id)
        }) {
            return Ok(None);
        }
        inner.dimensions.insert(item_id, (width, height));
        inner.capture_page()
    }
}

#[derive(Clone, Copy)]
pub enum SessionGeometryAction {
    Rotate(bool),
    CropAspect(Option<f64>),
    Set {
        crop: Option<NormalizedRect>,
        straighten: f64,
    },
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "validated normalized crop coordinates are intentionally narrowed for the renderer payload"
)]
const fn session_crop_payload(rect: NormalizedRect) -> NormalizedCropPayload {
    NormalizedCropPayload {
        x: rect.x as f32,
        y: rect.y as f32,
        width: rect.width as f32,
        height: rect.height as f32,
    }
}

fn edit_session_geometry(
    inner: &mut ViewerSessionInner,
    ids: &[Uuid],
    action: SessionGeometryAction,
) -> Result<Option<Vec<AssetGeometryPayload>>, String> {
    let Some(session) = &inner.session else {
        return Ok(None);
    };
    let count = ids
        .iter()
        .filter(|id| session.items().iter().any(|item| item.item_id.as_uuid() == **id))
        .count();
    if count == 0 {
        return Ok(None);
    }
    if count != ids.len() {
        return Err("cannot mix viewer session and catalog geometry".to_owned());
    }
    let mut updates = Vec::with_capacity(ids.len());
    for id in ids {
        let mut edit = inner.geometry.get(id).cloned().unwrap_or_default();
        let source_size = || {
            inner
                .dimensions
                .get(id)
                .ok_or_else(|| "photo dimensions are not ready".to_owned())
                .and_then(|&(w, h)| PixelSize::new(w, h).map_err(|error| error.to_string()))
        };
        match action {
            SessionGeometryAction::Rotate(clockwise) => {
                edit = if clockwise {
                    edit.rotate_clockwise()
                } else {
                    edit.rotate_counterclockwise()
                }
            }
            SessionGeometryAction::CropAspect(Some(aspect)) => edit
                .set_centered_crop_for_aspect(source_size()?, aspect)
                .map_err(|error| error.to_string())?,
            SessionGeometryAction::CropAspect(None) => {
                edit.set_crop(None).map_err(|error| error.to_string())?;
            }
            SessionGeometryAction::Set { crop, straighten } => edit
                .set_crop_and_straighten(source_size()?, crop, straighten)
                .map_err(|error| error.to_string())?,
        }
        updates.push((*id, edit));
    }
    let result = updates
        .iter()
        .map(|(id, edit)| AssetGeometryPayload {
            asset_id: id.to_string(),
            quarter_turns: edit.quarter_turns,
            straighten_degrees: edit.straighten_degrees,
            geometry_revision: edit.revision,
            crop: edit.crop.map(session_crop_payload),
        })
        .collect();
    inner.geometry.extend(updates);
    Ok(Some(result))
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

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for the native command"
)]
pub async fn viewer_choose_image(app: AppHandle) -> Result<Option<ViewerSessionPage>, String> {
    let revision = app.state::<ViewerSessionState>().begin_open()?;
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
    Ok(Some(open_image_path_at_revision(&app, &path, revision)?))
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for the native command"
)]
pub fn viewer_snapshot(state: State<'_, ViewerSessionState>) -> Result<Option<ViewerSessionPage>, String> {
    let mut inner = state
        .inner
        .lock()
        .map_err(|_| "viewer session lock is poisoned".to_owned())?;
    inner.capture_page()
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for the native command"
)]
pub fn viewer_set_wrap(app: AppHandle, wrap: bool) -> Result<Option<ViewerSessionPage>, String> {
    let _activity = crate::native_work::admission(&app).activity()?;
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
    let _activity = crate::native_work::admission(&app).activity()?;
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
            .capture_page()?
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
    let Some((path, revision)) = session.take_pending_path()? else {
        return viewer_snapshot(session);
    };
    Ok(Some(open_image_path_at_revision(&app, &path, revision)?))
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

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects the test-only command arguments by value"
)]
pub fn viewer_e2e_republish(app: AppHandle, page: ViewerSessionPage) -> Result<(), String> {
    app.emit(VIEWER_SNAPSHOT_EVENT, &page)
        .map_err(|error| error.to_string())
}

pub fn open_image_path(app: &AppHandle, path: &Path) -> Result<ViewerSessionPage, String> {
    let revision = app.state::<ViewerSessionState>().begin_open()?;
    open_image_path_at_revision(app, path, revision)
}

pub fn open_image_path_at_revision(
    app: &AppHandle,
    path: &Path,
    revision: u64,
) -> Result<ViewerSessionPage, String> {
    let _activity = crate::native_work::admission(app).activity()?;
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

    let viewer_state = app.state::<ViewerSessionState>();
    let page = viewer_state.with_current_open(revision, |inner| {
        inner.next_publication_revision()?;
        let media = app.state::<MediaWorkerState>();
        media.clear_session_sources()?;
        for item in session.items() {
            let path = item
                .path_key
                .to_path_buf()
                .map_err(|_| "session item path is invalid".to_owned())?;
            media.register_session_source(item.item_id.as_uuid(), &path)?;
        }

        submit_session_preloads(&media, &session)?;

        inner.session = Some(session);
        inner.pending_paths.clear();
        inner.dimensions.clear();
        inner.geometry.clear();
        inner
            .capture_page()?
            .ok_or_else(|| "viewer session is not open".to_owned())
    })?;
    let _ = app.emit(VIEWER_SNAPSHOT_EVENT, &page);
    let _ = app.emit(VIEWER_OPENED_EVENT, &page);
    Ok(page)
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle by value for the native command"
)]
pub fn viewer_retire(
    app: AppHandle,
    expected_open_revision: Option<u64>,
) -> Result<ViewerSessionRetirement, String> {
    let _activity = crate::native_work::admission(&app).activity()?;
    let state = app.state::<ViewerSessionState>();
    let media = app.state::<MediaWorkerState>();
    state.retire_at_revision(expected_open_revision, || media.clear_session_sources())
}

const SNAPSHOT_UI_ITEM_LIMIT: usize = 256;

fn session_page(
    session: &ViewerSession,
    dimensions: &HashMap<Uuid, (u32, u32)>,
    geometry: &HashMap<Uuid, GeometryEdit>,
    publication_revision: u64,
) -> ViewerSessionPage {
    let snapshot = session.snapshot();
    let items = session.items();
    let requested_index = session
        .requested_item_id()
        .and_then(|requested| items.iter().position(|item| item.item_id == requested))
        .unwrap_or(0);
    let window = snapshot_item_window(items.len(), requested_index, SNAPSHOT_UI_ITEM_LIMIT);
    ViewerSessionPage {
        publication_revision,
        snapshot,
        items: items
            .iter()
            .enumerate()
            .skip(window.start)
            .take(window.len)
            .map(|(index, item)| {
                session_item_payload(session.id().as_uuid(), index, item, dimensions, geometry)
            })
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
    geometry: &HashMap<Uuid, GeometryEdit>,
) -> BrowseAssetPayload {
    let file_name = session_item_display_name(item);
    let (width, height) = dimensions
        .get(&item.item_id.as_uuid())
        .copied()
        .map_or((None, None), |(width, height)| (Some(width), Some(height)));
    let edit = geometry.get(&item.item_id.as_uuid()).cloned().unwrap_or_default();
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
        geometry_revision: edit.revision,
        quarter_turns: edit.quarter_turns,
        straighten_degrees: edit.straighten_degrees,
        crop: edit.crop.map(session_crop_payload),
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
    media.submit_preview_job(
        asset_id,
        location_key,
        geometry_revision,
        max_edge,
        priority,
        PreviewDestination::Viewport,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DropIntent, classify_drop};

    fn publication_fixture()
    -> Result<(super::ViewerSessionState, atlas_viewer_session::ContentItemId), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let item_id = atlas_viewer_session::ContentItemId::new();
        let capability_id = atlas_viewer_session::SourceCapabilityId::new();
        let item = atlas_viewer_session::SessionItem {
            item_id,
            source: atlas_viewer_session::SourceRef::SessionCapability { capability_id },
            path_key: atlas_native_path_key::NativePathKey::from_absolute_path(
                &directory.path().join("image.png"),
            )
            .map_err(|error| error.to_string())?,
            file_name: b"image.png".to_vec(),
        };
        let state = super::ViewerSessionState::default();
        state.with_current_open(state.begin_open()?, |inner| {
            inner.session = Some(atlas_viewer_session::ViewerSession::open_file(
                item,
                capability_id,
            ));
            Ok(())
        })?;
        Ok((state, item_id))
    }

    #[test]
    fn pages_order_metadata_updates_independently_of_navigation_sequence() -> Result<(), String> {
        let (state, item_id) = publication_fixture()?;
        let first = state
            .record_item_dimensions(item_id.as_uuid(), 4, 3)?
            .ok_or("missing first page")?;
        let next = state
            .record_item_dimensions(item_id.as_uuid(), 8, 6)?
            .ok_or("missing next page")?;
        assert_eq!(first.snapshot.sequence, next.snapshot.sequence);
        let first_json = serde_json::to_value(first).map_err(|error| error.to_string())?;
        let next_json = serde_json::to_value(next).map_err(|error| error.to_string())?;
        let before = first_json["publicationRevision"]
            .as_u64()
            .ok_or("missing publication order")?;
        let after = next_json["publicationRevision"]
            .as_u64()
            .ok_or("missing publication order")?;
        assert!(before > 0 && after > before);
        Ok(())
    }

    #[test]
    fn retirement_fences_unseen_pages_and_does_not_reset_publication_order() -> Result<(), String> {
        let (state, _) = publication_fixture()?;
        let old = state.set_wrap_navigation(false)?.ok_or("missing page")?;
        let session = state
            .inner
            .lock()
            .map_err(|error| error.to_string())?
            .session
            .clone();
        let retired = state.retire_at_revision(None, || Ok(()))?;
        assert_eq!(retired.retired_session_id, Some(old.snapshot.session_id));
        assert!(retired.publication_revision > old.publication_revision);
        assert!(state.set_wrap_navigation(false)?.is_none());
        let empty = state.retire_at_revision(None, || Ok(()))?;
        assert!(empty.retired_session_id.is_none());
        assert!(empty.publication_revision > retired.publication_revision);
        state.with_current_open(state.begin_open()?, |inner| {
            inner.session = session;
            Ok(())
        })?;
        let next = state.set_wrap_navigation(false)?.ok_or("missing reopened page")?;
        assert!(next.publication_revision > empty.publication_revision);
        Ok(())
    }

    #[test]
    fn concurrent_snapshot_captures_have_unique_native_publication_order() -> Result<(), String> {
        let (state, _) = publication_fixture()?;
        let shared = std::sync::Arc::new(state);
        let tasks: Vec<_> = (0..8)
            .map(|_| {
                let state = std::sync::Arc::clone(&shared);
                std::thread::spawn(move || state.set_wrap_navigation(false))
            })
            .collect();
        let mut revisions = Vec::new();
        for task in tasks {
            revisions.push(
                task.join()
                    .map_err(|_| "snapshot task panicked")??
                    .ok_or("missing page")?
                    .publication_revision,
            );
        }
        revisions.sort_unstable();
        assert_eq!(revisions, (1..=8).collect::<Vec<u64>>());
        Ok(())
    }

    #[test]
    fn publication_exhaustion_fails_without_wrapping_or_retiring_the_session() -> Result<(), String> {
        let (state, _) = publication_fixture()?;
        state
            .inner
            .lock()
            .map_err(|error| error.to_string())?
            .publication_revision = super::MAX_PUBLICATION_REVISION;
        assert!(state.set_wrap_navigation(false).is_err());
        let cleared = std::cell::Cell::new(false);
        assert!(
            state
                .retire_at_revision(None, || {
                    cleared.set(true);
                    Ok(())
                })
                .is_err()
        );
        assert!(!cleared.get());
        let inner = state.inner.lock().map_err(|error| error.to_string())?;
        assert!(inner.session.is_some());
        assert_eq!(inner.publication_revision, super::MAX_PUBLICATION_REVISION);
        drop(inner);
        Ok(())
    }

    #[test]
    fn retirement_and_new_open_intents_reject_late_session_installation() -> Result<(), String> {
        let state = super::ViewerSessionState::default();
        let previous = state.begin_open()?;
        state.enqueue_open_path(std::path::PathBuf::from("queued.png"))?;
        let (_, queued_revision) = state.take_pending_path()?.ok_or("missing pending path")?;
        let cleanup = std::cell::Cell::new(0);
        assert_eq!(
            state.retire(|| {
                cleanup.set(cleanup.get() + 1);
                Ok(())
            })?,
            None
        );
        let admitted = std::cell::Cell::new(false);
        for revision in [previous, queued_revision] {
            assert!(
                state
                    .with_current_open(revision, |_| {
                        admitted.set(true);
                        Ok(())
                    })
                    .is_err()
            );
        }
        assert!(!admitted.get());
        assert_eq!(cleanup.get(), 1);
        assert!(state.take_pending_path()?.is_none());
        let current = state.begin_open()?;
        state.with_current_open(current, |_| {
            admitted.set(true);
            Ok(())
        })?;
        assert!(admitted.get());
        Ok(())
    }

    #[test]
    fn older_source_intake_cannot_retire_a_newer_file_open() -> Result<(), String> {
        let state = super::ViewerSessionState::default();
        let intake_revision = state.begin_open()?;
        let file_revision = state.begin_open()?;
        let cleanup = std::cell::Cell::new(false);
        assert!(
            state
                .retire_at_revision(Some(intake_revision), || {
                    cleanup.set(true);
                    Ok(())
                })
                .is_err()
        );
        assert!(!cleanup.get());
        state.with_current_open(file_revision, |_| Ok(()))?;
        assert_eq!(
            state
                .retire_at_revision(Some(file_revision), || {
                    cleanup.set(true);
                    Ok(())
                })?
                .retired_session_id,
            None
        );
        assert!(cleanup.get());
        assert!(state.with_current_open(file_revision, |_| Ok(())).is_err());
        Ok(())
    }

    #[test]
    fn retired_or_foreign_preview_dimensions_do_not_republish_or_grow_session_state() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let item_id = atlas_viewer_session::ContentItemId::new();
        let capability_id = atlas_viewer_session::SourceCapabilityId::new();
        let item = atlas_viewer_session::SessionItem {
            item_id,
            source: atlas_viewer_session::SourceRef::SessionCapability { capability_id },
            path_key: atlas_native_path_key::NativePathKey::from_absolute_path(
                &directory.path().join("image.png"),
            )
            .map_err(|error| error.to_string())?,
            file_name: b"image.png".to_vec(),
        };
        let state = super::ViewerSessionState::default();
        let revision = state.begin_open()?;
        state.with_current_open(revision, |inner| {
            inner.session = Some(atlas_viewer_session::ViewerSession::open_file(
                item,
                capability_id,
            ));
            Ok(())
        })?;
        assert!(
            state
                .record_item_dimensions(uuid::Uuid::new_v4(), 4, 3)?
                .is_none()
        );
        let before = state
            .record_item_dimensions(item_id.as_uuid(), 4, 3)?
            .ok_or("missing current page")?;
        assert_eq!(state.retire(|| Ok(()))?, Some(before.snapshot.session_id));
        assert!(state.record_item_dimensions(item_id.as_uuid(), 8, 6)?.is_none());
        assert!(state.present_item(item_id.as_uuid())?.is_none());
        assert!(state.set_wrap_navigation(true)?.is_none());
        let inner = state.inner.lock().map_err(|error| error.to_string())?;
        assert!(inner.dimensions.is_empty());
        assert!(inner.geometry.is_empty());
        drop(inner);
        Ok(())
    }

    #[test]
    fn direct_file_geometry_survives_dimension_and_presentation_snapshots() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let path = directory.path().join("source.png");
        let original = b"unchanged source";
        std::fs::write(&path, original).map_err(|error| error.to_string())?;
        let id = atlas_viewer_session::ContentItemId::new();
        let capability_id = atlas_viewer_session::SourceCapabilityId::new();
        let item = atlas_viewer_session::SessionItem {
            item_id: id,
            source: atlas_viewer_session::SourceRef::SessionCapability { capability_id },
            path_key: atlas_native_path_key::NativePathKey::from_absolute_path(&path)
                .map_err(|error| error.to_string())?,
            file_name: b"source.png".to_vec(),
        };
        let state = super::ViewerSessionState::default();
        {
            let mut inner = state.inner.lock().map_err(|error| error.to_string())?;
            inner.session = Some(atlas_viewer_session::ViewerSession::open_file(
                item,
                capability_id,
            ));
        }
        state.record_item_dimensions(id.as_uuid(), 3, 2)?;
        state.edit_geometry(&[id.as_uuid()], super::SessionGeometryAction::Rotate(true))?;
        let result = state
            .edit_geometry(
                &[id.as_uuid()],
                super::SessionGeometryAction::CropAspect(Some(1.0)),
            )?
            .ok_or("missing geometry")?;
        assert_eq!(result[0].quarter_turns, 1);
        let before = result[0].clone();
        assert!(
            state
                .edit_geometry(
                    &[id.as_uuid()],
                    super::SessionGeometryAction::CropAspect(Some(f64::NAN))
                )
                .is_err()
        );
        let page = state
            .record_item_dimensions(id.as_uuid(), 3, 2)?
            .ok_or("missing snapshot")?;
        assert_eq!(page.items[0].geometry_revision, before.geometry_revision);
        assert_eq!(page.items[0].quarter_turns, 1);
        assert_eq!(page.items[0].crop, before.crop);
        let page = state.present_item(id.as_uuid())?.ok_or("missing presentation")?;
        assert_eq!(page.items[0].crop, before.crop);
        let color_key = state.color_recipe_key(id.as_uuid())?.ok_or("missing color key")?;
        let next_id = atlas_viewer_session::ContentItemId::new();
        {
            let mut inner = state.inner.lock().map_err(|error| error.to_string())?;
            let mut item = inner.session.as_ref().ok_or("missing session")?.items()[0].clone();
            item.item_id = next_id;
            inner.session = Some(atlas_viewer_session::ViewerSession::open_file(
                item,
                capability_id,
            ));
        }
        assert_eq!(state.color_recipe_key(next_id.as_uuid())?, Some(color_key));
        assert_eq!(std::fs::read(path).map_err(|error| error.to_string())?, original);
        Ok(())
    }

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
