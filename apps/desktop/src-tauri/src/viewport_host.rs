#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

#[path = "viewport_host/board-gesture.rs"]
mod board_gesture;
#[path = "viewport_host/board-marquee.rs"]
mod board_marquee;
pub use board_marquee::MarqueeEnd;
mod canvas;
pub use board_gesture::{GestureCandidate, MoveGesture};
mod compare;
mod gallery;
mod grid;

pub use board::BoardSelectionAction;
use canvas::CanvasMarquee;
use compare::CompareDrag;
use gallery::{PendingGalleryFocus, PendingGridDensity};
use grid::GridCatalog;
mod board;
#[path = "viewport_host/note-text.rs"]
mod note_text;
mod session;
#[path = "viewport_host/session-recovery.rs"]
mod session_recovery;

#[cfg(feature = "e2e")]
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use atlas_accessibility_bridge::{VirtualAccessibilityNode, VirtualAccessibilityTree};
use atlas_app::{
    NormalizedCropPayload, PhotoBackground, ThemeMode, ViewportAccessibilityNode,
    ViewportAccessibilitySnapshot, ViewportBenchmarkSnapshot, ViewportCanvasPositionCommit,
    ViewportCanvasSelectionCommit, ViewportCropUpdate, ViewportDisplayedPreviewSnapshot,
    ViewportFocusInspectMode, ViewportInputBatch, ViewportInputResult, ViewportPageWindow,
    ViewportPickPayload, ViewportPickResult, ViewportReplayResult, ViewportSceneAsset, ViewportScenePayload,
    ViewportSyncPayload, ViewportSyncResult, ViewportVisibilitySnapshot, photo_background_clear_srgb,
};
use atlas_geometry_core::{CropDrag, CropDragConstraints, NormalizedRect, hit_test_crop_handle};
use glam::{DVec2, Vec2};
use renderer_wgpu::{
    CameraUniform, PreviewStorage, SYNTHETIC_INSTANCE_COUNT, SceneAsset, SyntheticRenderer,
    canvas_page_window, grid_page_window,
};
use tauri::WebviewWindow;
use viewport_engine::{
    AnimationTimeline, COMPARE_MAX_ITEMS, Camera, CompareDetail, FOCUS_TRANSITION_SECONDS, FocusFitPolicy,
    FocusInspectAction, FocusInspectKind, LayoutMode, PlaybackSpeed, ViewportController, ViewportInputEvent,
    camera_follows_inspect, displayed_source_pixels, focus_inspect_after_navigation,
    inspect_action_log2_zoom, keep_view_camera, keep_view_source_scale, resolve_focus_inspect,
};

#[cfg(target_os = "linux")]
use crate::linux_viewport_overlay::{LinuxViewportInputSender, LinuxViewportOverlay, OverlayRect};
#[cfg(windows)]
use crate::windows_viewport_overlay::{OverlayRect, WindowsViewportInputSender, WindowsViewportOverlay};

#[cfg(not(any(windows, target_os = "linux")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OverlayRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[derive(Debug, Clone)]
struct CropInteraction {
    asset_key: u128,
    asset_id: String,
    source_pixel_aspect: f64,
    locked_pixel_aspect: Option<f64>,
    crop: NormalizedRect,
    drag: Option<CropDrag>,
}

#[derive(Debug, Default)]
struct CropInputOutcome {
    consumed: bool,
    committed: Option<ViewportCropUpdate>,
}

#[derive(Debug, Clone, Copy)]
struct FocusSource {
    asset_key: u128,
    source_width: u32,
    source_height: u32,
    quarter_turns: u8,
    crop_rect: [f32; 4],
    crop_editing: bool,
}

fn focus_source_from_scene(assets: &[ViewportSceneAsset]) -> (Option<FocusSource>, bool) {
    let Some(active) = assets.iter().find(|asset| asset.active) else {
        return (None, false);
    };
    let source = active.source_width.filter(|value| *value > 0).and_then(|width| {
        let height = active.source_height.filter(|value| *value > 0)?;
        Some(FocusSource {
            asset_key: stable_asset_key(&active.item_id),
            source_width: width,
            source_height: height,
            quarter_turns: active.quarter_turns,
            crop_rect: active.crop_rect,
            crop_editing: active.crop_editing,
        })
    });
    (source, active.vector)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourcePixelUpdate {
    /// The active photo's dimensions were unknown until now.
    FirstKnown,
    /// A later LOD of the same photo confirmed already-known dimensions.
    Refresh,
}

/// Decides whether decoded pixels belong to the Focus photo and whether they are news.
///
/// `fitted_focus_asset` is the photo Focus currently frames; when Focus has not framed anything
/// yet, the recorded `focus_source` key is the only identity available.
fn source_pixel_update(
    fitted_focus_asset: Option<u128>,
    focus_source_key: Option<u128>,
    asset_key: u128,
    width: u32,
    height: u32,
) -> Option<SourcePixelUpdate> {
    if width == 0 || height == 0 {
        return None;
    }
    let active = fitted_focus_asset.or(focus_source_key);
    match active {
        Some(active) if active != asset_key => None,
        _ if focus_source_key == Some(asset_key) => Some(SourcePixelUpdate::Refresh),
        _ => Some(SourcePixelUpdate::FirstKnown),
    }
}

const CANVAS_DRAG_THRESHOLD_PX: f32 = 4.0;
const MAX_CANVAS_DRAG_ITEMS: usize = 1_024;

#[derive(Debug, Clone)]
struct CanvasDraggedAsset {
    asset_key: u128,
    item_id: String,
    origin_rect: [f64; 4],
    rect: [f64; 4],
}

#[derive(Debug, Clone)]
struct CanvasInteraction {
    anchor_item_id: String,
    pointer_start_px: Vec2,
    pointer_start_world: DVec2,
    assets: Vec<CanvasDraggedAsset>,
    active: bool,
}

impl CanvasInteraction {
    fn update(&mut self, camera: Camera, pointer_px: Vec2) -> bool {
        if !self.active && pointer_px.distance(self.pointer_start_px) < CANVAS_DRAG_THRESHOLD_PX {
            return false;
        }
        self.active = true;
        let delta = camera.screen_to_world(pointer_px) - self.pointer_start_world;
        for asset in &mut self.assets {
            asset.rect[0] = asset.origin_rect[0] + delta.x;
            asset.rect[1] = asset.origin_rect[1] + delta.y;
        }
        true
    }
}

#[derive(Debug, Default)]
struct CanvasInputOutcome {
    consumed: bool,
    committed: Option<ViewportCanvasPositionCommit>,
    selection: Option<ViewportCanvasSelectionCommit>,
}

#[derive(Debug, Clone)]
struct ScenePreviewIdentity {
    item_id: String,
    asset_id: String,
    label: String,
    source_width: Option<u32>,
    source_height: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PixelGridMode {
    Hidden,
    Visible,
}

pub struct ViewportHost {
    lease_residency_observers:
        std::collections::HashMap<u128, atlas_media_protocol::lease_metrics::ResidencyTrace>,
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: SyntheticRenderer,
    controller: ViewportController,
    adapter_name: String,
    backend_name: String,
    renderer_generation: u64,
    device_lost: Arc<AtomicBool>,
    presentation_pending: bool,
    last_payload: ViewportSyncPayload,
    scene_item_ids: HashMap<u128, String>,
    scene_preview: HashMap<u128, ScenePreviewIdentity>,
    resource_bindings: crate::viewport_resources::ResidentResourceBindings,
    scene_accessibility: HashMap<u128, VirtualAccessibilityNode>,
    accessibility_tree: VirtualAccessibilityTree,
    scene_revision: u64,
    scene_total_assets: usize,
    scene_window_offset: usize,
    scene_window_limit: usize,
    grid_catalog: Option<GridCatalog>,
    board_content: Option<crate::viewport_board_runtime::BoardWindow>,
    board_selections: HashMap<uuid::Uuid, board::BoardSelectionMemory>,
    board_gesture: Option<board_gesture::BoardGesture>,
    board_marquee_completion: Option<board_marquee::MarqueeCompletion>,
    board_step_bounds: Option<(
        crate::viewport_board_runtime::BoardContext,
        catalog_store::BoardSpatialBounds,
    )>,
    board_edit_status: board_gesture::EditStatus,
    board_notify: Option<std::sync::Arc<tokio::sync::Notify>>,
    session_signal: crate::board_session_producer::Signal,
    session_stream_input: Option<tokio::time::Instant>,
    note_text: crate::viewport_note_text::NoteText,
    grid_target_height: f64,
    grid_density_pending: Option<PendingGridDensity>,
    gallery_focus_pending: Option<PendingGalleryFocus>,
    #[cfg(feature = "e2e")]
    gallery_trace: Option<Vec<serde_json::Value>>,
    camera_bookmarks: HashMap<LayoutMode, Camera>,
    fitted_compare_selection: Vec<u128>,
    compare_detail: CompareDetail,
    compare_drag: Option<CompareDrag>,
    focus_inspect: FocusInspectKind,
    pixel_grid: PixelGridMode,
    animation: Option<PhotoAnimation>,
    photo_colors: HashMap<u128, [i16; 3]>,
    focus_inspect_anchor: Option<Vec2>,
    focus_fit: FocusFitPolicy,
    keep_view: bool,
    focus_origin: LayoutMode,
    focus_source: Option<FocusSource>,
    focus_vector: bool,
    fitted_focus_asset: Option<u128>,
    crop_interaction: Option<CropInteraction>,
    canvas_interaction: Option<CanvasInteraction>,
    canvas_marquee: Option<CanvasMarquee>,
    #[cfg(feature = "e2e")]
    e2e_surface_fault: Cell<Option<ViewportE2eSurfaceFault>>,
    #[cfg(feature = "e2e")]
    e2e_surface_recovery_count: Cell<u64>,
    #[cfg(feature = "e2e")]
    e2e_last_frame_target: &'static str,
    #[cfg(windows)]
    overlay: WindowsViewportOverlay,
    #[cfg(target_os = "linux")]
    overlay: LinuxViewportOverlay,
}

struct PhotoAnimation {
    asset_key: u128,
    descriptor: atlas_media_protocol::AnimationBufferDescriptor,
    rgba: Vec<u8>,
    timeline: AnimationTimeline,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    pub frame: usize,
    pub frames: usize,
    pub playing: bool,
    pub speed: f64,
    pub width: u32,
    pub height: u32,
}

#[cfg(feature = "e2e")]
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewportE2eSurfaceFault {
    Lost,
    Outdated,
}

#[cfg(feature = "e2e")]
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportE2eSurfaceSnapshot {
    pub dpi_scale: f32,
    pub surface_width: u32,
    pub surface_height: u32,
    pub overlay_x: i32,
    pub overlay_y: i32,
    pub overlay_width: u32,
    pub overlay_height: u32,
    pub actual_overlay_width: u32,
    pub actual_overlay_height: u32,
    pub surface_recovery_count: u64,
    pub renderer_generation: u64,
    pub device_lost: bool,
    pub textured_assets: u32,
    pub frame_index: u64,
    pub frame_target: &'static str,
}

#[cfg(not(any(windows, target_os = "linux")))]
fn create_instance_and_surface(
    window: WebviewWindow,
) -> Result<(wgpu::Instance, wgpu::Surface<'static>), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let surface = instance
        .create_surface(window)
        .map_err(|error| format!("failed to create wgpu surface: {error}"))?;
    Ok((instance, surface))
}

#[cfg(windows)]
async fn create_windows_overlay_surface(
    window: WebviewWindow,
    payload: &ViewportSyncPayload,
    input_sender: WindowsViewportInputSender,
) -> Result<(wgpu::Instance, wgpu::Surface<'static>, WindowsViewportOverlay), String> {
    let rect = viewport_overlay_rect(payload);
    let dpi_scale = payload.dpi_scale;
    let dispatch_window = window.clone();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || {
            let _send_result = sender.send(create_windows_overlay_surface_on_main_thread(
                &dispatch_window,
                rect,
                dpi_scale,
                input_sender,
            ));
        })
        .map_err(|error| format!("failed to schedule the viewport overlay on the UI thread: {error}"))?;
    receiver
        .await
        .map_err(|error| format!("viewport overlay creation did not return from the UI thread: {error}"))?
}

#[cfg(windows)]
fn create_windows_overlay_surface_on_main_thread(
    window: &WebviewWindow,
    rect: OverlayRect,
    dpi_scale: f32,
    input_sender: WindowsViewportInputSender,
) -> Result<(wgpu::Instance, wgpu::Surface<'static>, WindowsViewportOverlay), String> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;

    let parent = match window
        .window_handle()
        .map_err(|error| format!("failed to read the Tauri window handle: {error}"))?
        .as_raw()
    {
        RawWindowHandle::Win32(handle) => handle.hwnd.get() as HWND,
        other => return Err(format!("viewport overlay requires a Win32 window, got {other:?}")),
    };
    let overlay = WindowsViewportOverlay::create(parent, rect, dpi_scale, input_sender)?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let surface = instance
        .create_surface(overlay.surface_target())
        .map_err(|error| format!("failed to create wgpu surface on the viewport overlay: {error}"))?;
    Ok((instance, surface, overlay))
}

#[cfg(target_os = "linux")]
async fn create_linux_overlay_surface(
    window: WebviewWindow,
    payload: &ViewportSyncPayload,
    input_sender: LinuxViewportInputSender,
) -> Result<(wgpu::Instance, wgpu::Surface<'static>, LinuxViewportOverlay), String> {
    let rect = viewport_overlay_rect(payload);
    let dpi_scale = payload.dpi_scale;
    let dispatch_window = window.clone();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || {
            let _send_result = sender.send(create_linux_overlay_surface_on_main_thread(
                &dispatch_window,
                rect,
                dpi_scale,
                input_sender,
            ));
        })
        .map_err(|error| format!("failed to schedule the viewport overlay on the UI thread: {error}"))?;
    receiver
        .await
        .map_err(|error| format!("viewport overlay creation did not return from the UI thread: {error}"))?
}

#[cfg(target_os = "linux")]
fn create_linux_overlay_surface_on_main_thread(
    window: &WebviewWindow,
    rect: OverlayRect,
    dpi_scale: f32,
    input_sender: LinuxViewportInputSender,
) -> Result<(wgpu::Instance, wgpu::Surface<'static>, LinuxViewportOverlay), String> {
    let overlay = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        LinuxViewportOverlay::create(window, rect, dpi_scale, input_sender)
    }))
    .unwrap_or_else(|_| Err("viewport overlay creation panicked on the UI thread".to_owned()))?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let surface = instance
        .create_surface(overlay.surface_target())
        .map_err(|error| format!("failed to create wgpu surface on the viewport overlay: {error}"))?;
    Ok((instance, surface, overlay))
}

#[cfg(target_os = "macos")]
async fn create_surface_on_main_thread(
    window: WebviewWindow,
) -> Result<(wgpu::Instance, wgpu::Surface<'static>), String> {
    let dispatch_window = window.clone();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || {
            let _send_result = sender.send(create_instance_and_surface(dispatch_window));
        })
        .map_err(|error| format!("failed to schedule wgpu surface creation on the main thread: {error}"))?;
    receiver
        .await
        .map_err(|error| format!("wgpu surface creation did not return from the main thread: {error}"))?
}

impl ViewportHost {
    pub async fn new(
        window: WebviewWindow,
        payload: &ViewportSyncPayload,
        renderer_generation: u64,
        #[cfg(windows)] input_sender: WindowsViewportInputSender,
        #[cfg(target_os = "linux")] input_sender: LinuxViewportInputSender,
    ) -> Result<Self, String> {
        #[cfg(target_os = "macos")]
        let (instance, surface) = create_surface_on_main_thread(window).await?;
        #[cfg(windows)]
        let (instance, surface, overlay) =
            create_windows_overlay_surface(window, payload, input_sender).await?;
        #[cfg(target_os = "linux")]
        let (instance, surface, overlay) =
            create_linux_overlay_surface(window, payload, input_sender).await?;
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let (instance, surface) = create_instance_and_surface(window)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .map_err(|error| format!("failed to request wgpu adapter: {error}"))?;
        let adapter_info = adapter.get_info();
        let limits = adapter.limits();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("Infinite Viewer viewport device"),
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                experimental_features: wgpu::ExperimentalFeatures::default(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|error| format!("failed to request wgpu device: {error}"))?;
        let device_lost = Arc::new(AtomicBool::new(false));
        let device_lost_callback = Arc::clone(&device_lost);
        device.set_device_lost_callback(move |reason, _message| {
            device_lost_callback.store(true, Ordering::Release);
            eprintln!("viewport wgpu device lost: {reason:?}");
        });

        let capabilities = surface.get_capabilities(&adapter);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or_else(|| capabilities.formats.first().copied())
            .ok_or_else(|| "wgpu surface exposed no texture formats".to_owned())?;
        let alpha_mode = preferred_alpha_mode(&capabilities.alpha_modes);
        let (width, height) = initial_surface_extent(payload);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        };
        configure_viewport_surface(&surface, &device, &config);

        let controller = ViewportController::with_initial_zoom(-3.0);
        let renderer = SyntheticRenderer::new(&device, format, SYNTHETIC_INSTANCE_COUNT);

        Ok(Self {
            lease_residency_observers: std::collections::HashMap::new(),
            instance,
            surface,
            config,
            device,
            queue,
            renderer,
            controller,
            adapter_name: adapter_info.name,
            backend_name: format!("{:?}", adapter_info.backend),
            renderer_generation,
            device_lost,
            presentation_pending: false,
            last_payload: payload.clone(),
            scene_item_ids: HashMap::new(),
            scene_preview: HashMap::new(),
            resource_bindings: crate::viewport_resources::ResidentResourceBindings::default(),
            scene_accessibility: HashMap::new(),
            accessibility_tree: VirtualAccessibilityTree::default(),
            scene_revision: 0,
            scene_total_assets: 0,
            scene_window_offset: 0,
            scene_window_limit: 0,
            grid_catalog: None,
            board_content: None,
            board_selections: HashMap::new(),
            board_gesture: None,
            board_marquee_completion: None,
            board_step_bounds: None,
            board_edit_status: board_gesture::EditStatus::Idle,
            board_notify: None,
            session_signal: crate::board_session_producer::Signal::default(),
            session_stream_input: None,
            note_text: crate::viewport_note_text::NoteText::default(),
            grid_target_height: 164.0,
            grid_density_pending: None,
            gallery_focus_pending: None,
            #[cfg(feature = "e2e")]
            gallery_trace: None,
            camera_bookmarks: HashMap::new(),
            fitted_compare_selection: Vec::new(),
            compare_detail: CompareDetail::default(),
            compare_drag: None,
            focus_inspect: FocusInspectKind::Fit,
            pixel_grid: PixelGridMode::Hidden,
            animation: None,
            photo_colors: HashMap::new(),
            focus_inspect_anchor: None,
            focus_fit: FocusFitPolicy::default(),
            keep_view: false,
            focus_origin: LayoutMode::Grid,
            focus_source: None,
            focus_vector: false,
            fitted_focus_asset: None,
            crop_interaction: None,
            canvas_interaction: None,
            canvas_marquee: None,
            #[cfg(feature = "e2e")]
            e2e_surface_fault: Cell::new(None),
            #[cfg(feature = "e2e")]
            e2e_surface_recovery_count: Cell::new(0),
            #[cfg(feature = "e2e")]
            e2e_last_frame_target: "none",
            #[cfg(any(windows, target_os = "linux"))]
            overlay,
        })
    }

    pub async fn recover_device(&mut self) -> Result<(), String> {
        let adapter = self
            .instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&self.surface),
                force_fallback_adapter: false,
            })
            .await
            .map_err(|error| format!("failed to request replacement wgpu adapter: {error}"))?;
        let adapter_info = adapter.get_info();
        let limits = adapter.limits();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("Infinite Viewer replacement viewport device"),
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                experimental_features: wgpu::ExperimentalFeatures::default(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|error| format!("failed to request replacement wgpu device: {error}"))?;
        let device_lost = Arc::new(AtomicBool::new(false));
        let device_lost_callback = Arc::clone(&device_lost);
        device.set_device_lost_callback(move |reason, _message| {
            device_lost_callback.store(true, Ordering::Release);
            eprintln!("viewport replacement wgpu device lost: {reason:?}");
        });

        let capabilities = self.surface.get_capabilities(&adapter);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or_else(|| capabilities.formats.first().copied())
            .ok_or_else(|| "replacement wgpu surface exposed no texture formats".to_owned())?;
        self.config.format = format;
        self.config.alpha_mode = preferred_alpha_mode(&capabilities.alpha_modes);
        configure_viewport_surface(&self.surface, &device, &self.config);
        let renderer = SyntheticRenderer::new(&device, format, SYNTHETIC_INSTANCE_COUNT);

        self.renderer = renderer;
        self.queue = queue;
        self.device = device;
        self.publish_compare_detail();
        self.device_lost = device_lost;
        self.adapter_name = adapter_info.name;
        self.backend_name = format!("{:?}", adapter_info.backend);
        self.renderer_generation = self.renderer_generation.saturating_add(1);
        self.presentation_pending = false;
        self.restore_grid_layout_to_renderer();
        #[cfg(feature = "e2e")]
        {
            self.e2e_last_frame_target = "none";
        }
        Ok(())
    }

    pub fn sync(&mut self, payload: &ViewportSyncPayload) -> Result<ViewportSyncResult, String> {
        let previous_layout = self.last_payload.layout_mode;
        self.prepare_gallery_layout(payload);
        if previous_layout != payload.layout_mode {
            self.canvas_interaction = None;
            self.canvas_marquee = None;
            self.camera_bookmarks
                .insert(previous_layout, self.controller.camera);
            let duration = if self.gallery_focus_pending.is_some() {
                0.0
            } else {
                Self::focus_transition_duration(payload.reduced_motion)
            };
            if payload.layout_mode == LayoutMode::Focus {
                self.focus_origin = previous_layout;
                self.fitted_focus_asset = None;
            } else if previous_layout == LayoutMode::Focus {
                self.fitted_focus_asset = None;
                self.focus_source = None;
                self.focus_vector = false;
                self.focus_inspect = FocusInspectKind::Fit;
                self.renderer.set_focus_neighbor_opacity(&self.queue, 0.0);
                if let Some(camera) = self.camera_bookmarks.get(&payload.layout_mode).copied() {
                    self.controller.animate_to_camera(camera, duration);
                } else if payload.layout_mode == LayoutMode::Canvas {
                    self.controller
                        .animate_to_camera(ViewportController::with_initial_zoom(-3.0).camera, duration);
                }
            } else if let Some(camera) = self.camera_bookmarks.get(&payload.layout_mode).copied() {
                self.controller.set_camera(camera);
            } else if payload.layout_mode == LayoutMode::Canvas {
                self.controller
                    .set_camera(ViewportController::with_initial_zoom(-3.0).camera);
            }
            if payload.layout_mode == LayoutMode::Compare {
                self.fitted_compare_selection.clear();
                self.reset_compare_window();
            } else {
                self.compare_drag = None;
            }
        }
        self.observe_board_session_camera();
        self.last_payload.clone_from(payload);
        self.renderer
            .set_board_light_theme(&self.queue, payload.theme == atlas_app::ThemeMode::Light);
        #[cfg(any(windows, target_os = "linux"))]
        let (target_width, target_height) = self.surface_extent(payload)?;
        #[cfg(not(any(windows, target_os = "linux")))]
        let (target_width, target_height) = Self::surface_extent(payload);
        if self.config.width != target_width || self.config.height != target_height {
            self.config.width = target_width;
            self.config.height = target_height;
            configure_viewport_surface(&self.surface, &self.device, &self.config);
        }

        self.renderer.set_layout(
            &self.queue,
            payload.layout_mode,
            payload.instance_count.min(SYNTHETIC_INSTANCE_COUNT),
        );
        let restore_grid = previous_layout != payload.layout_mode && payload.layout_mode == LayoutMode::Grid;
        self.refresh_grid_layout(restore_grid);
        self.render_current()
    }

    #[cfg(feature = "e2e")]
    #[cfg_attr(
        not(any(windows, target_os = "linux")),
        allow(
            clippy::unnecessary_wraps,
            reason = "the shared E2E command must retain the native overlay error contract"
        )
    )]
    pub fn e2e_surface_snapshot(&self) -> Result<ViewportE2eSurfaceSnapshot, String> {
        let overlay = viewport_overlay_rect(&self.last_payload);
        #[cfg(any(windows, target_os = "linux"))]
        let (actual_overlay_width, actual_overlay_height) = self.overlay.client_extent()?;
        #[cfg(not(any(windows, target_os = "linux")))]
        let (actual_overlay_width, actual_overlay_height) = (self.config.width, self.config.height);
        let stats = self.renderer.stats();
        Ok(ViewportE2eSurfaceSnapshot {
            dpi_scale: self.last_payload.dpi_scale,
            surface_width: self.config.width,
            surface_height: self.config.height,
            overlay_x: overlay.x,
            overlay_y: overlay.y,
            overlay_width: u32_dimension(overlay.width),
            overlay_height: u32_dimension(overlay.height),
            actual_overlay_width,
            actual_overlay_height,
            surface_recovery_count: self.e2e_surface_recovery_count.get(),
            renderer_generation: self.renderer_generation,
            device_lost: self.is_device_lost(),
            textured_assets: stats.textured_assets,
            frame_index: stats.frame_index,
            frame_target: self.e2e_last_frame_target,
        })
    }

    #[cfg(feature = "e2e")]
    pub fn e2e_arm_surface_fault(&self, fault: ViewportE2eSurfaceFault) {
        self.e2e_surface_fault.set(Some(fault));
    }

    #[cfg(feature = "e2e")]
    pub fn e2e_mark_device_lost(&self) {
        self.device_lost.store(true, Ordering::Release);
    }

    #[cfg(feature = "e2e")]
    pub fn e2e_destroy_device(&self) -> Result<(), String> {
        self.device.destroy();
        let poll_result = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(1)),
        });
        if self.is_device_lost() {
            Ok(())
        } else {
            Err(format!(
                "destroyed E2E viewport device did not invoke its loss callback: {poll_result:?}"
            ))
        }
    }

    #[must_use]
    pub fn is_device_lost(&self) -> bool {
        self.device_lost.load(Ordering::Acquire)
    }

    #[must_use]
    pub const fn presentation_pending(&self) -> bool {
        self.presentation_pending
    }

    pub fn retry_pending_presentation(&mut self) -> Result<bool, String> {
        if !self.presentation_pending {
            return Ok(false);
        }
        self.render_current()?;
        Ok(self.presentation_pending)
    }

    pub fn apply_input(&mut self, batch: ViewportInputBatch) -> Result<ViewportInputResult, String> {
        let mut applied_events = 0;
        let mut crop_update = None;
        let mut canvas_position_commit = None;
        let mut canvas_selection_commit = None;
        for event in batch.events {
            if self.board_content.is_some()
                && matches!(
                    event,
                    ViewportInputEvent::ScrollPan { .. } | ViewportInputEvent::Zoom { .. }
                )
            {
                self.session_stream_input = Some(tokio::time::Instant::now());
                self.signal_session_change();
            }
            if matches!(
                event,
                ViewportInputEvent::ScrollPan { .. } | ViewportInputEvent::Zoom { .. }
            ) && self.board_gesture.is_some()
            {
                self.cancel_board_gesture();
            }
            if let Some(board) = &mut self.board_content {
                board.note_fit_input(event, self.controller.is_dragging());
            }
            self.interrupt_gallery_input(event);
            self.observe_board_session_camera();
            let crop_outcome = self.apply_crop_input(event)?;
            if let Some(committed) = crop_outcome.committed {
                crop_update = Some(committed);
            }
            let canvas_outcome = if crop_outcome.consumed {
                CanvasInputOutcome::default()
            } else {
                self.apply_canvas_input(event)?
            };
            if let Some(committed) = canvas_outcome.committed {
                canvas_position_commit = Some(committed);
            }
            if let Some(selection) = canvas_outcome.selection {
                canvas_selection_commit = Some(selection);
            }
            if !crop_outcome.consumed
                && !canvas_outcome.consumed
                && !self.apply_grid_input(event)
                && !self.apply_compare_input(event)
            {
                self.controller.apply(event);
                self.observe_board_session_camera();
            }
            applied_events += 1;
        }
        let viewport = self.render_current()?;
        Ok(ViewportInputResult {
            applied_events,
            world_center: self.controller.camera.world_center.to_array(),
            log2_zoom: self.controller.camera.log2_zoom,
            animating: self.is_animating(),
            crop_update,
            canvas_position_commit,
            canvas_selection_commit,
            canvas_marquee: self.canvas_marquee_css(),
            viewport,
        })
    }

    pub fn tick_animation(&mut self, elapsed: Duration) -> Result<bool, String> {
        let gallery_changed = self.tick_gallery_motion(elapsed.as_secs_f32().min(0.05));
        let camera_animating = self.controller.is_animating();
        if camera_animating {
            self.controller.apply(ViewportInputEvent::Tick {
                dt_ms: elapsed.as_secs_f32().min(0.05) * 1_000.0,
            });
            self.observe_board_session_camera();
            self.sync_focus_neighbor_opacity();
        }
        let changed = self
            .animation
            .as_mut()
            .is_some_and(|animation| animation.timeline.advance(elapsed));
        if changed {
            self.upload_animation_frame();
        }
        if camera_animating || changed || gallery_changed {
            let frame = self.render_current();
            let frame = crate::viewport_board_runtime::finish_camera_tick(&mut self.controller, frame);
            self.observe_board_session_camera();
            frame?;
        }
        Ok(self.is_animating())
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.controller.is_animating()
            || self.renderer.gallery_is_animating()
            || self.grid_density_pending.is_some()
            || self
                .animation
                .as_ref()
                .is_some_and(|animation| animation.timeline.is_playing())
    }

    pub fn set_photo_color(&mut self, item_id: &str, color: [i16; 3]) -> Result<(), String> {
        if !viewport_engine::valid_photo_color(color) {
            return Err("invalid photo color settings".to_owned());
        }
        self.photo_colors.insert(stable_asset_key(item_id), color);
        self.render_current()?;
        Ok(())
    }

    pub fn set_resource_photo_color(
        &mut self,
        asset_id: uuid::Uuid,
        location_key: uuid::Uuid,
        color: [i16; 3],
    ) -> Result<(), String> {
        let item_id = match self.resource_item_id(asset_id, location_key) {
            Some(item_id) => item_id.to_owned(),
            // Legacy Photo can read saved settings before its scene is installed.
            None if !self.grid_catalog.as_ref().is_some_and(|catalog| {
                matches!(catalog.context, atlas_app::ViewportContentContext::SourceQuery(_))
            }) =>
            {
                location_key.to_string()
            }
            None => return Err("photo resource is no longer displayed".to_owned()),
        };
        self.set_photo_color(&item_id, color)
    }

    pub fn photo_edit_recipe(&mut self, item_id: &str) -> Option<atlas_media_protocol::PhotoEditRecipe> {
        let key = stable_asset_key(item_id);
        if self.last_payload.layout_mode != LayoutMode::Focus
            || self.focus_source.is_none_or(|source| source.asset_key != key)
        {
            return None;
        }
        if let Some(animation) = &mut self.animation {
            animation.timeline.pause();
        }
        let asset = self.renderer.scene_asset(key)?;
        Some(atlas_media_protocol::PhotoEditRecipe {
            quarter_turns: asset.quarter_turns,
            straighten_bits: asset.straighten_degrees.to_bits(),
            crop_bits: asset.crop_rect.map(f32::to_bits),
            color: self.photo_colors.get(&key).copied().unwrap_or([0, 1000, 1000]),
            frame: self
                .animation
                .as_ref()
                .and_then(|animation| u16::try_from(animation.timeline.frame_index()).ok()),
        })
    }

    pub fn playback_snapshot(&self) -> Option<PlaybackSnapshot> {
        self.animation.as_ref().map(|animation| PlaybackSnapshot {
            frame: animation.timeline.frame_index(),
            frames: animation.timeline.frame_count(),
            playing: animation.timeline.is_playing(),
            speed: animation.timeline.speed().multiplier(),
            width: animation.descriptor.width,
            height: animation.descriptor.height,
        })
    }

    pub fn install_animation(
        &mut self,
        item_id: &str,
        descriptor: atlas_media_protocol::AnimationBufferDescriptor,
        rgba: impl Into<crate::media_worker_host::VerifiedLeaseBytes>,
    ) -> Result<Option<PlaybackSnapshot>, String> {
        let rgba = rgba.into().into_unreserved()?;
        let asset_key = stable_asset_key(item_id);
        if self.last_payload.layout_mode != LayoutMode::Focus
            || self
                .focus_source
                .is_none_or(|source| source.asset_key != asset_key)
        {
            return Ok(None);
        }
        let durations: Vec<_> = descriptor
            .frame_durations_us
            .iter()
            .map(|value| Duration::from_micros(*value))
            .collect();
        let mut timeline =
            AnimationTimeline::new(&durations, descriptor.play_count).ok_or("invalid animation timing")?;
        let frame_len = usize::try_from(u64::from(descriptor.stride_bytes) * u64::from(descriptor.height))
            .map_err(|_| "invalid animation size")?;
        if descriptor.stride_bytes != descriptor.width.saturating_mul(4)
            || rgba.len()
                != frame_len
                    .checked_mul(durations.len())
                    .ok_or("animation size overflow")?
            || rgba.len() > 128 * 1024 * 1024
        {
            return Err("invalid animation buffer".to_owned());
        }
        self.animation = None;
        self.renderer.prepare_animation_upload(asset_key);
        self.queue_preview(
            asset_key,
            u16::MAX,
            descriptor.width,
            descriptor.height,
            rgba[..frame_len].to_vec(),
        )?;
        timeline.play();
        self.animation = Some(PhotoAnimation {
            asset_key,
            descriptor,
            rgba,
            timeline,
        });
        Ok(self.playback_snapshot())
    }

    fn restore_animation_residency(&mut self) -> Result<(), String> {
        let missing = self
            .animation
            .as_ref()
            .is_some_and(|animation| self.renderer.displayed_preview(animation.asset_key).is_none());
        if !missing {
            return Ok(());
        }
        let Some(animation) = self.animation.take() else {
            return Ok(());
        };
        let len = animation.descriptor.stride_bytes as usize * animation.descriptor.height as usize;
        let start = len * animation.timeline.frame_index();
        let result = self.queue_preview(
            animation.asset_key,
            u16::MAX,
            animation.descriptor.width,
            animation.descriptor.height,
            animation.rgba[start..start + len].to_vec(),
        );
        self.animation = Some(animation);
        result.map(|_| ())
    }

    fn upload_animation_frame(&self) {
        if let Some(animation) = &self.animation {
            let len = animation.descriptor.stride_bytes as usize * animation.descriptor.height as usize;
            let start = len * animation.timeline.frame_index();
            let _uploaded = self.renderer.update_animation_frame(
                &self.queue,
                animation.asset_key,
                animation.descriptor.width,
                animation.descriptor.height,
                &animation.rgba[start..start + len],
            );
        }
    }

    pub fn playback_action(
        &mut self,
        action: &str,
        value: Option<f64>,
    ) -> Result<Option<PlaybackSnapshot>, String> {
        if action == "stop" {
            self.animation = None;
            return Ok(None);
        }
        if let Some(animation) = &mut self.animation {
            match action {
                "play" => animation.timeline.play(),
                "pause" => animation.timeline.pause(),
                "seek" => {
                    if !animation.timeline.seek(
                        value
                            .filter(|value| value.is_finite() && *value >= 0.0 && value.fract() == 0.0)
                            .ok_or("invalid frame")? as usize,
                    ) {
                        return Err("invalid frame".to_owned());
                    }
                }
                "speed" => animation.timeline.set_speed(match value {
                    Some(0.25) => PlaybackSpeed::Quarter,
                    Some(0.5) => PlaybackSpeed::Half,
                    Some(1.0) => PlaybackSpeed::Normal,
                    Some(2.0) => PlaybackSpeed::Double,
                    Some(4.0) => PlaybackSpeed::Quadruple,
                    _ => return Err("invalid playback speed".to_owned()),
                }),
                "snapshot" => {}
                _ => return Err("invalid playback action".to_owned()),
            }
            self.upload_animation_frame();
            self.render_current()?;
        }
        Ok(self.playback_snapshot())
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn surface_extent(&mut self, payload: &ViewportSyncPayload) -> Result<(u32, u32), String> {
        let rect = viewport_overlay_rect(payload);
        self.overlay.sync_rect(rect, payload.dpi_scale)?;
        Ok((u32_dimension(rect.width), u32_dimension(rect.height)))
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    fn surface_extent(payload: &ViewportSyncPayload) -> (u32, u32) {
        (
            physical_dimension(payload.window_width, payload.dpi_scale),
            physical_dimension(payload.window_height, payload.dpi_scale),
        )
    }

    fn render_current(&mut self) -> Result<ViewportSyncResult, String> {
        self.observe_board_session_camera();
        let frame_started = Instant::now();
        let overview_selected = self
            .board_content
            .as_ref()
            .and_then(|b| self.board_selections.get(&b.context.id))
            .is_some_and(|s| s.token.all_without_exceptions());
        let overview_color = match (self.last_payload.theme, overview_selected) {
            (ThemeMode::Dark, true) => [0.91, 0.85, 0.47, 0.95],
            (ThemeMode::Light, true) => [0.435, 0.373, 0.0, 0.95],
            (ThemeMode::Dark, false) => [0.65, 0.65, 0.67, 0.85],
            (ThemeMode::Light, false) => [0.12, 0.12, 0.14, 0.90],
        };
        self.renderer.recolor_overview(&self.queue, overview_color);
        if self.board_content.is_some()
            && let Some(notify) = &self.board_notify
        {
            notify.notify_one();
        }
        let payload = self.last_payload.clone();
        let viewport = self.render_scissor(&payload);
        self.controller.camera.resize(
            Vec2::new(payload.viewport.width, payload.viewport.height),
            payload.dpi_scale,
        );
        self.update_board_resize_handles()?;
        self.constrain_grid_camera();
        self.observe_board_session_camera();
        self.prepare_gallery_frame();
        #[cfg(feature = "e2e")]
        self.record_gallery_trace();
        let uniform = CameraUniform::from_camera(
            self.controller.camera,
            [viewport[0] as f32, viewport[1] as f32],
            [self.config.width as f32, self.config.height as f32],
        )
        .with_selection_color(match payload.theme {
            ThemeMode::Dark => [232, 216, 121],
            ThemeMode::Light => [215, 197, 95],
        })
        .with_pixel_grid(
            self.pixel_grid == PixelGridMode::Visible && self.last_payload.layout_mode == LayoutMode::Focus,
        )
        .with_photo_color(if self.last_payload.layout_mode == LayoutMode::Focus {
            self.focus_source
                .and_then(|source| self.photo_colors.get(&source.asset_key).copied())
        } else {
            None
        });
        self.renderer
            .update_camera_rebased(&self.queue, self.controller.camera, uniform);
        self.prepare_note_text();
        self.renderer.begin_upload_frame();
        self.upload_note_text();
        self.renderer.process_preview_uploads_in_frame(&self.queue);
        self.upload_note_text();

        let surface_wait_started = Instant::now();
        let Some(output) = self.acquire_surface_texture()? else {
            self.presentation_pending = true;
            #[cfg(feature = "e2e")]
            self.render_e2e_offscreen(frame_started, &payload, viewport);
            return Ok(self.sync_result());
        };
        self.presentation_pending = false;
        #[cfg(feature = "e2e")]
        {
            self.e2e_last_frame_target = "surface";
        }
        let surface_wait = surface_wait_started.elapsed();
        let target = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Infinite Viewer viewport encoder"),
            });
        self.renderer.encode(
            &mut encoder,
            &target,
            clear_color(
                payload.theme,
                payload.photo_background,
                payload.layout_mode,
                self.config.format,
            ),
            viewport,
            payload.photo_background.draws_checker(payload.layout_mode),
        );
        let submission = self.queue.submit(Some(encoder.finish()));
        self.observe_lease_residency(submission);
        self.renderer
            .record_frame_time(frame_started.elapsed().saturating_sub(surface_wait));
        output.present();

        Ok(self.sync_result())
    }

    #[cfg(feature = "e2e")]
    fn render_e2e_offscreen(
        &mut self,
        frame_started: Instant,
        payload: &ViewportSyncPayload,
        viewport: [u32; 4],
    ) {
        let target_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Infinite Viewer E2E occluded viewport target"),
            size: wgpu::Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target = target_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Infinite Viewer E2E occluded viewport encoder"),
            });
        self.renderer.encode(
            &mut encoder,
            &target,
            clear_color(
                payload.theme,
                payload.photo_background,
                payload.layout_mode,
                self.config.format,
            ),
            viewport,
            payload.photo_background.draws_checker(payload.layout_mode),
        );
        let submission = self.queue.submit(Some(encoder.finish()));
        self.observe_lease_residency(submission);
        self.renderer.record_frame_time(frame_started.elapsed());
        self.e2e_last_frame_target = "offscreenE2e";
    }

    fn synchronize_animation_target(&mut self, active_item_key: Option<u128>) {
        if self.animation.as_ref().is_some_and(|animation| {
            Some(animation.asset_key) != active_item_key || self.last_payload.layout_mode != LayoutMode::Focus
        }) {
            self.animation = None;
        }
        if self.crop_interaction.is_some()
            && let Some(animation) = &mut self.animation
        {
            animation.timeline.pause();
        }
    }

    fn register_scene_identity(
        &mut self,
        asset: &atlas_app::ViewportSceneAsset,
        asset_key: u128,
        total_assets: usize,
    ) {
        self.scene_item_ids.insert(asset_key, asset.item_id.clone());
        self.scene_preview.insert(
            asset_key,
            ScenePreviewIdentity {
                item_id: asset.item_id.clone(),
                asset_id: asset.asset_id.clone(),
                label: asset.accessibility_label.clone(),
                source_width: asset.source_width,
                source_height: asset.source_height,
            },
        );
        self.scene_accessibility.insert(
            asset_key,
            VirtualAccessibilityNode {
                asset_id: asset.item_id.clone(),
                label: asset.accessibility_label.clone(),
                selected: asset.selected,
                focused: asset.active,
                position_in_set: asset.layout_index.saturating_add(1),
                set_size: total_assets,
            },
        );
    }

    pub fn set_scene(&mut self, payload: ViewportScenePayload) -> Result<ViewportSyncResult, String> {
        self.set_scene_internal(payload, true)
    }
    fn set_scene_internal(
        &mut self,
        mut payload: ViewportScenePayload,
        render: bool,
    ) -> Result<ViewportSyncResult, String> {
        if payload.board_context.is_none() {
            self.retire_board_scene();
        }
        if payload.content_context()?.is_none() {
            self.clear_layout_catalog();
        }
        self.validate_catalog_scene(&payload)?;
        self.align_catalog_scene(&mut payload);
        self.resource_bindings =
            crate::viewport_resources::ResidentResourceBindings::from_scene(&payload.assets);
        self.synchronize_crop_interaction(&payload);
        self.update_grid_metadata(&payload);
        self.scene_item_ids.clear();
        self.scene_preview.clear();
        self.scene_accessibility.clear();
        let total_assets = payload.total_assets;
        self.scene_total_assets = total_assets;
        self.scene_window_offset = payload.window_offset.min(payload.total_assets);
        self.scene_window_limit = payload
            .window_limit
            .min(payload.total_assets.saturating_sub(self.scene_window_offset));
        let board_resources = self
            .board_content
            .as_ref()
            .map(|_| self.board_resident_resources());
        let resident_start = self.scene_window_offset;
        let resident_end = resident_start.saturating_add(self.scene_window_limit);
        let active_item_key = payload
            .assets
            .iter()
            .find(|asset| asset.active)
            .map(|asset| stable_asset_key(&asset.item_id));
        self.synchronize_animation_target(active_item_key);
        let compare_item_keys = payload
            .assets
            .iter()
            .filter(|asset| asset.selected)
            .take(COMPARE_MAX_ITEMS)
            .map(|asset| stable_asset_key(&asset.item_id))
            .collect::<Vec<_>>();
        let interactive_crop = self
            .crop_interaction
            .as_ref()
            .map(|interaction| (interaction.asset_key, normalized_crop_array(interaction.crop)));
        let interactive_canvas = self
            .canvas_interaction
            .as_ref()
            .filter(|interaction| interaction.active)
            .map(|interaction| {
                interaction
                    .assets
                    .iter()
                    .map(|asset| (asset.asset_key, asset.rect))
                    .collect::<HashMap<_, _>>()
            });
        let catalog_canvas = if self.board_content.is_some() {
            HashMap::new()
        } else {
            self.canvas_layout_rect_map()
        };
        let previous_focus_source = self.focus_source;
        let previous_vector = self.focus_vector;
        let (next_focus_source, focus_vector) = focus_source_from_scene(&payload.assets);
        self.focus_vector = focus_vector;
        let assets = payload
            .assets
            .into_iter()
            .map(|asset| {
                let asset_key = stable_asset_key(&asset.item_id);
                self.register_scene_identity(&asset, asset_key, total_assets);
                let resident = if let Some(resources) = &board_resources {
                    asset.resource.as_ref().is_some_and(|resource| {
                        uuid::Uuid::parse_str(&asset.asset_id)
                            .ok()
                            .zip(uuid::Uuid::parse_str(&resource.location_key).ok())
                            .is_some_and(|key| resources.contains(&key))
                    })
                } else {
                    (self.last_payload.layout_mode == LayoutMode::Focus && asset.active)
                        || (self.last_payload.layout_mode == LayoutMode::Compare
                            && compare_item_keys.contains(&asset_key))
                        || (asset.layout_index >= resident_start && asset.layout_index < resident_end)
                };
                let crop_rect = interactive_crop
                    .filter(|(active_key, _)| *active_key == asset_key)
                    .map_or(asset.crop_rect, |(_, crop)| crop);
                let canvas_rect = if self.last_payload.layout_mode == LayoutMode::Focus
                    && self.focus_origin != LayoutMode::Canvas
                {
                    None
                } else {
                    interactive_canvas
                        .as_ref()
                        .and_then(|positions| positions.get(&asset_key).copied())
                        .or_else(|| {
                            Self::stamp_canvas_layout_rect(&asset.item_id, asset.canvas_rect, &catalog_canvas)
                        })
                };
                SceneAsset {
                    grid_rect: None,
                    asset_key,
                    media_key: crate::viewport_resources::scene_media_key(&asset).unwrap_or(asset_key),
                    layout_index: asset.layout_index,
                    resident,
                    aspect_ratio: asset.aspect_ratio,
                    color_seed: stable_color_seed(&asset.asset_id),
                    quarter_turns: asset.quarter_turns,
                    straighten_degrees: asset.straighten_degrees,
                    crop_rect,
                    crop_editing: asset.crop_editing,
                    canvas_rect,
                    canvas_rotation_degrees: asset.canvas_rotation_degrees,
                    selected: asset.selected,
                    active: asset.active,
                }
            })
            .collect::<Vec<_>>();
        self.focus_source = next_focus_source.or_else(|| {
            self.focus_source
                .filter(|source| active_item_key == Some(source.asset_key))
        });
        let previous_focus_rect = self.current_focus_world_rect();
        self.set_renderer_scene(&assets)?;
        self.update_fitted_focus(
            active_item_key,
            previous_focus_rect,
            previous_focus_source,
            previous_vector,
        );
        if self.last_payload.layout_mode == LayoutMode::Compare
            && compare_item_keys != self.fitted_compare_selection
        {
            self.fit_asset_keys(&compare_item_keys, 32.0);
            self.fitted_compare_selection = compare_item_keys;
        } else if self.last_payload.layout_mode != LayoutMode::Compare {
            self.fitted_compare_selection.clear();
        }
        self.finish_scene_frame(render)
    }
    fn finish_scene_frame(&mut self, render: bool) -> Result<ViewportSyncResult, String> {
        self.scene_revision = self.scene_revision.saturating_add(1);
        self.restore_animation_residency()?;
        let payload = self.last_payload.clone();
        if render {
            self.sync(&payload)
        } else {
            Ok(self.sync_result())
        }
    }

    fn fit_asset_keys(&mut self, asset_keys: &[u128], margin_px: f32) {
        let bounds = asset_keys
            .iter()
            .filter_map(|asset_key| self.renderer.asset_rect(*asset_key))
            .fold(None, |bounds: Option<viewport_engine::WorldRect>, rect| {
                let rect = viewport_engine::WorldRect {
                    min_x: rect[0],
                    min_y: rect[1],
                    max_x: rect[0] + rect[2],
                    max_y: rect[1] + rect[3],
                };
                Some(bounds.map_or(rect, |bounds| viewport_engine::WorldRect {
                    min_x: bounds.min_x.min(rect.min_x),
                    min_y: bounds.min_y.min(rect.min_y),
                    max_x: bounds.max_x.max(rect.max_x),
                    max_y: bounds.max_y.max(rect.max_y),
                }))
            });
        if let Some(bounds) = bounds {
            self.controller.fit_world_rect(bounds, margin_px);
            self.observe_board_session_camera();
        }
    }

    /// `anchor` is a viewport CSS pixel kept fixed while zooming to 100 %; it is consumed by this
    /// call only, later refits (source pixels arriving, scene refresh) recentre as usual.
    pub fn set_focus_inspect(
        &mut self,
        mode: ViewportFocusInspectMode,
        anchor: Option<[f32; 2]>,
    ) -> Result<ViewportSyncResult, String> {
        self.focus_inspect = match mode {
            ViewportFocusInspectMode::Fit => FocusInspectKind::Fit,
            ViewportFocusInspectMode::Fill => FocusInspectKind::Fill,
            ViewportFocusInspectMode::Actual => FocusInspectKind::ActualSize,
        };
        self.focus_inspect_anchor = anchor
            .filter(|_| self.focus_inspect == FocusInspectKind::ActualSize)
            .map(|anchor| Vec2::new(anchor[0], anchor[1]));
        self.apply_focus_inspect(true);
        self.focus_inspect_anchor = None;
        self.render_current()
    }

    pub fn set_keep_view(&mut self, keep_view: bool) -> Result<ViewportSyncResult, String> {
        self.keep_view = keep_view;
        self.render_current()
    }

    /// Updates the Ajuster margin / upscale policy and refits the current photo when it is
    /// displayed with Ajuster, so toggling the preference or hiding the chrome is visible at once.
    pub fn set_focus_fit_policy(&mut self, policy: FocusFitPolicy) -> Result<ViewportSyncResult, String> {
        let changed = self.focus_fit != policy;
        self.focus_fit = policy;
        if changed && self.focus_inspect == FocusInspectKind::Fit {
            self.apply_focus_inspect(true);
        }
        self.render_current()
    }

    fn current_focus_world_rect(&self) -> Option<(u128, viewport_engine::WorldRect)> {
        let asset_key = self.fitted_focus_asset?;
        let rect = self.renderer.asset_rect(asset_key)?;
        Some((
            asset_key,
            viewport_engine::WorldRect::from_xywh(rect[0], rect[1], rect[2], rect[3]),
        ))
    }

    fn update_fitted_focus(
        &mut self,
        active_item_key: Option<u128>,
        previous_focus_rect: Option<(u128, viewport_engine::WorldRect)>,
        previous_source: Option<FocusSource>,
        previous_vector: bool,
    ) {
        if self.last_payload.layout_mode != LayoutMode::Focus {
            self.fitted_focus_asset = None;
            return;
        }
        let Some(asset_key) = active_item_key else {
            return;
        };
        if self.fitted_focus_asset == Some(asset_key) {
            return;
        }
        self.apply_focus_item_transition(asset_key, previous_focus_rect, previous_source, previous_vector);
        self.fitted_focus_asset = Some(asset_key);
    }

    fn apply_focus_item_transition(
        &mut self,
        asset_key: u128,
        previous_focus_rect: Option<(u128, viewport_engine::WorldRect)>,
        previous_source: Option<FocusSource>,
        previous_vector: bool,
    ) {
        if self.keep_view {
            if let Some((_, previous_world)) = previous_focus_rect.filter(|(key, _)| *key != asset_key)
                && let Some(next_rect) = self.renderer.asset_rect(asset_key)
            {
                let next_world = viewport_engine::WorldRect::from_xywh(
                    next_rect[0],
                    next_rect[1],
                    next_rect[2],
                    next_rect[3],
                );
                let previous_action = resolve_focus_inspect(
                    self.focus_inspect,
                    previous_source.map(|source| source.source_width),
                    previous_source.map(|source| source.source_height),
                    previous_source.map_or(0, |source| source.quarter_turns),
                    previous_source.map_or([0.0, 0.0, 1.0, 1.0], |source| source.crop_rect),
                    previous_source.is_some_and(|source| source.crop_editing),
                    previous_vector,
                    self.focus_fit.upscale_small,
                );
                if let Some(target_log2) = inspect_action_log2_zoom(
                    previous_action,
                    self.controller.camera,
                    previous_world,
                    self.focus_fit.margin_px,
                ) && camera_follows_inspect(&self.controller.camera, target_log2)
                {
                    // Fit stays Fit, 100 % stays 100 % — do not copy a raw log2 onto a
                    // differently sized neighbour.
                    self.apply_focus_inspect(true);
                    return;
                }
                let previous_width = previous_source.map(|source| {
                    displayed_source_pixels(
                        source.source_width,
                        source.source_height,
                        source.quarter_turns,
                        source.crop_rect,
                        source.crop_editing,
                    )[0]
                });
                let next_width = self.focus_source.map(|source| {
                    displayed_source_pixels(
                        source.source_width,
                        source.source_height,
                        source.quarter_turns,
                        source.crop_rect,
                        source.crop_editing,
                    )[0]
                });
                let target = match (previous_width, next_width) {
                    (Some(previous_source_width), Some(next_source_width))
                        if previous_source_width > 0.0 && next_source_width > 0.0 =>
                    {
                        keep_view_source_scale(
                            previous_world,
                            next_world,
                            self.controller.camera,
                            previous_source_width,
                            next_source_width,
                        )
                    }
                    _ => keep_view_camera(previous_world, next_world, self.controller.camera),
                };
                let duration = Self::focus_transition_duration(self.last_payload.reduced_motion);
                self.controller.animate_to_camera(target, duration);
                self.observe_board_session_camera();
                self.sync_focus_neighbor_opacity();
                return;
            }
            self.apply_focus_inspect(true);
            return;
        }
        self.focus_inspect = focus_inspect_after_navigation(self.focus_inspect, false);
        self.apply_focus_inspect(true);
    }

    fn apply_focus_inspect(&mut self, animated: bool) {
        if self.last_payload.layout_mode != LayoutMode::Focus {
            self.renderer.set_focus_neighbor_opacity(&self.queue, 0.0);
            return;
        }
        if self.gallery_focus_pending.is_none() && self.renderer.gallery_is_animating() {
            self.gallery_focus_pending = Some(PendingGalleryFocus {
                snapshot: self.renderer.gallery_snapshot(),
                opening: true,
            });
        }
        let Some(asset_key) = self
            .focus_source
            .map(|source| source.asset_key)
            .or(self.fitted_focus_asset)
            .or_else(|| {
                self.scene_item_ids
                    .keys()
                    .copied()
                    .find(|asset_key| self.renderer.asset_rect(*asset_key).is_some())
            })
        else {
            return;
        };
        let Some(rect) = self.renderer.asset_rect(asset_key) else {
            return;
        };
        let world = viewport_engine::WorldRect {
            min_x: rect[0],
            min_y: rect[1],
            max_x: rect[0] + rect[2],
            max_y: rect[1] + rect[3],
        };
        let duration = if animated && self.gallery_focus_pending.is_none() {
            Self::focus_transition_duration(self.last_payload.reduced_motion)
        } else {
            0.0
        };
        match resolve_focus_inspect(
            self.focus_inspect,
            self.focus_source.map(|source| source.source_width),
            self.focus_source.map(|source| source.source_height),
            self.focus_source.map_or(0, |source| source.quarter_turns),
            self.focus_source
                .map_or([0.0, 0.0, 1.0, 1.0], |source| source.crop_rect),
            self.focus_source.is_some_and(|source| source.crop_editing),
            self.focus_vector,
            self.focus_fit.upscale_small,
        ) {
            FocusInspectAction::Fill => {
                self.controller.animate_fill_world_rect(world, duration);
            }
            FocusInspectAction::Fit { cap } => {
                self.controller
                    .animate_fit_world_rect_capped(world, self.focus_fit.margin_px, cap, duration);
            }
            FocusInspectAction::ActualSize {
                displayed_source_width,
            } => {
                if let Some(anchor) = self.focus_inspect_anchor {
                    let dpi = self.controller.camera.dpi_scale;
                    self.controller.animate_actual_size_at(
                        world,
                        displayed_source_width,
                        dpi,
                        anchor,
                        duration,
                    );
                } else {
                    self.controller
                        .animate_actual_size(world, displayed_source_width, duration);
                }
            }
            FocusInspectAction::CssActualSize {
                displayed_source_width,
            } => {
                if let Some(anchor) = self.focus_inspect_anchor {
                    self.controller.animate_actual_size_at(
                        world,
                        displayed_source_width,
                        1.0,
                        anchor,
                        duration,
                    );
                } else {
                    self.controller.animate_actual_size_with_dpi(
                        world,
                        displayed_source_width,
                        1.0,
                        duration,
                    );
                }
            }
            FocusInspectAction::Keep => {}
        }
        self.observe_board_session_camera();
        self.sync_focus_neighbor_opacity();
    }

    /// Records decoded source pixels for the Focus photo.
    ///
    /// Previews for neighbours also flow through here; they must never replace the active
    /// photo's source, otherwise 100 % would recentre on an off-screen neighbour rectangle.
    pub fn note_source_pixels(&mut self, asset_key: u128, width: u32, height: u32) {
        let Some(update) = source_pixel_update(
            self.fitted_focus_asset,
            self.focus_source.map(|source| source.asset_key),
            asset_key,
            width,
            height,
        ) else {
            return;
        };
        let (quarter_turns, crop_rect, crop_editing) = self
            .focus_source
            .filter(|source| source.asset_key == asset_key)
            .map_or((0, [0.0, 0.0, 1.0, 1.0], false), |source| {
                (source.quarter_turns, source.crop_rect, source.crop_editing)
            });
        self.focus_source = Some(FocusSource {
            asset_key,
            source_width: width,
            source_height: height,
            quarter_turns,
            crop_rect,
            crop_editing,
        });
        match self.focus_inspect {
            FocusInspectKind::ActualSize => self.apply_focus_inspect(true),
            // A capped Ajuster only depends on the source once; refitting on every later LOD
            // would undo a wheel zoom the user made in the meantime.
            FocusInspectKind::Fit
                if update == SourcePixelUpdate::FirstKnown && !self.focus_fit.upscale_small =>
            {
                self.apply_focus_inspect(true);
            }
            FocusInspectKind::Fit | FocusInspectKind::Fill => {}
        }
    }

    fn sync_focus_neighbor_opacity(&mut self) {
        let opacity = if self.last_payload.layout_mode == LayoutMode::Focus {
            self.controller
                .transition_progress()
                .map_or(0.0, |progress| 1.0 - progress)
        } else {
            0.0
        };
        self.renderer.set_focus_neighbor_opacity(&self.queue, opacity);
    }

    const fn focus_transition_duration(reduced_motion: bool) -> f32 {
        if reduced_motion {
            0.0
        } else {
            FOCUS_TRANSITION_SECONDS
        }
    }

    fn synchronize_crop_interaction(&mut self, payload: &ViewportScenePayload) {
        let Some(asset) = payload
            .assets
            .iter()
            .find(|asset| asset.crop_editing && asset.active)
        else {
            self.crop_interaction = None;
            return;
        };
        let Some(crop) = normalized_rect_from_array(asset.crop_rect) else {
            self.crop_interaction = None;
            return;
        };
        let asset_key = stable_asset_key(&asset.item_id);
        let source_pixel_aspect = oriented_source_aspect(f64::from(asset.aspect_ratio), asset.quarter_turns);
        let locked_pixel_aspect = asset.crop_aspect_ratio.map(f64::from);

        if let Some(current) = self.crop_interaction.as_mut()
            && current.asset_key == asset_key
            && current.drag.is_some()
        {
            current.source_pixel_aspect = source_pixel_aspect;
            current.locked_pixel_aspect = locked_pixel_aspect;
            return;
        }

        self.crop_interaction = Some(CropInteraction {
            asset_key,
            asset_id: asset.asset_id.clone(),
            source_pixel_aspect,
            locked_pixel_aspect,
            crop,
            drag: None,
        });
    }

    fn apply_crop_input(&mut self, event: ViewportInputEvent) -> Result<CropInputOutcome, String> {
        match event {
            ViewportInputEvent::PointerDown { x, y } => {
                let Some(interaction) = self.crop_interaction.as_ref() else {
                    return Ok(CropInputOutcome::default());
                };
                let Some(rect) = self.renderer.asset_rect(interaction.asset_key) else {
                    return Ok(CropInputOutcome::default());
                };
                let pointer = crop_space_pointer(self.controller.camera, rect, [x, y]);
                let metrics = crop_interaction_metrics(self.controller.camera, rect);
                let Some(handle) = hit_test_crop_handle(interaction.crop, pointer, metrics.handle_radius)
                else {
                    return Ok(CropInputOutcome::default());
                };
                let drag = CropDrag::new(
                    interaction.crop,
                    pointer,
                    handle,
                    CropDragConstraints {
                        minimum_size: metrics.minimum_size,
                        locked_pixel_aspect: interaction.locked_pixel_aspect,
                        source_pixel_aspect: interaction.source_pixel_aspect,
                        snap_threshold: metrics.snap_threshold,
                    },
                )
                .map_err(|error| format!("failed to start crop interaction: {error}"))?;
                if let Some(interaction) = self.crop_interaction.as_mut() {
                    interaction.drag = Some(drag);
                }
                self.controller.cancel_motion();
                Ok(CropInputOutcome {
                    consumed: true,
                    committed: None,
                })
            }
            ViewportInputEvent::PointerMove { x, y, .. } => {
                let Some((asset_key, drag)) = self
                    .crop_interaction
                    .as_ref()
                    .and_then(|interaction| interaction.drag.map(|drag| (interaction.asset_key, drag)))
                else {
                    return Ok(CropInputOutcome::default());
                };
                let Some(rect) = self.renderer.asset_rect(asset_key) else {
                    return Ok(CropInputOutcome::default());
                };
                let pointer = crop_space_pointer(self.controller.camera, rect, [x, y]);
                let crop = drag
                    .update(pointer)
                    .map_err(|error| format!("failed to update crop interaction: {error}"))?;
                if let Some(interaction) = self.crop_interaction.as_mut() {
                    interaction.crop = crop;
                }
                self.renderer
                    .update_asset_crop(&self.queue, asset_key, normalized_crop_array(crop));
                Ok(CropInputOutcome {
                    consumed: true,
                    committed: None,
                })
            }
            ViewportInputEvent::PointerUp => {
                let Some(interaction) = self.crop_interaction.as_mut() else {
                    return Ok(CropInputOutcome::default());
                };
                if interaction.drag.take().is_none() {
                    return Ok(CropInputOutcome::default());
                }
                Ok(CropInputOutcome {
                    consumed: true,
                    committed: Some(ViewportCropUpdate {
                        asset_id: interaction.asset_id.clone(),
                        crop: normalized_crop_payload(interaction.crop),
                    }),
                })
            }
            ViewportInputEvent::ScrollPan { .. }
            | ViewportInputEvent::Zoom { .. }
            | ViewportInputEvent::Tick { .. } => Ok(CropInputOutcome::default()),
        }
    }

    fn apply_canvas_input(&mut self, event: ViewportInputEvent) -> Result<CanvasInputOutcome, String> {
        if self.board_content.is_some() {
            return Ok(CanvasInputOutcome::default());
        }
        if self.last_payload.layout_mode != LayoutMode::Canvas || self.crop_interaction.is_some() {
            self.canvas_interaction = None;
            self.canvas_marquee = None;
            return Ok(CanvasInputOutcome::default());
        }
        match event {
            ViewportInputEvent::PointerDown { x, y } => {
                let pointer_px = Vec2::new(x, y);
                let pointer_world = self.controller.camera.screen_to_world(pointer_px);
                let Some(asset_key) = self.renderer.hit_test(pointer_world.to_array()) else {
                    self.canvas_interaction = None;
                    self.canvas_marquee = Some(CanvasMarquee {
                        pointer_start_px: pointer_px,
                        start_world: pointer_world,
                        current_world: pointer_world,
                        active: false,
                    });
                    self.controller.cancel_motion();
                    return Ok(CanvasInputOutcome {
                        consumed: true,
                        committed: None,
                        selection: None,
                    });
                };
                let Some(anchor_item_id) = self.scene_item_ids.get(&asset_key).cloned() else {
                    return Ok(CanvasInputOutcome::default());
                };
                self.canvas_marquee = None;
                let target_is_selected = self
                    .scene_accessibility
                    .get(&asset_key)
                    .is_some_and(|node| node.selected);
                let mut asset_keys = if target_is_selected {
                    self.scene_accessibility
                        .iter()
                        .filter_map(|(key, node)| node.selected.then_some((*key, node.position_in_set)))
                        .collect::<Vec<_>>()
                } else {
                    vec![(asset_key, 0)]
                };
                asset_keys.sort_unstable_by_key(|(_, position)| *position);
                if asset_keys.len() > MAX_CANVAS_DRAG_ITEMS {
                    return Err(format!(
                        "Canvas drag is limited to {MAX_CANVAS_DRAG_ITEMS} selected images"
                    ));
                }
                let assets = asset_keys
                    .into_iter()
                    .map(|(key, _)| {
                        let rect = self
                            .renderer
                            .asset_rect(key)
                            .ok_or_else(|| "Canvas drag target left the native scene".to_owned())?;
                        let item_id = self
                            .scene_item_ids
                            .get(&key)
                            .cloned()
                            .ok_or_else(|| "Canvas drag target has no semantic identity".to_owned())?;
                        Ok(CanvasDraggedAsset {
                            asset_key: key,
                            item_id,
                            origin_rect: rect,
                            rect,
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                self.canvas_interaction = Some(CanvasInteraction {
                    anchor_item_id,
                    pointer_start_px: pointer_px,
                    pointer_start_world: pointer_world,
                    assets,
                    active: false,
                });
                self.controller.cancel_motion();
                Ok(CanvasInputOutcome {
                    consumed: true,
                    committed: None,
                    selection: None,
                })
            }
            ViewportInputEvent::PointerMove { x, y, .. } => {
                if let Some(marquee) = self.canvas_marquee.as_mut() {
                    marquee.update(self.controller.camera, Vec2::new(x, y));
                    return Ok(CanvasInputOutcome {
                        consumed: true,
                        committed: None,
                        selection: None,
                    });
                }
                let Some(interaction) = self.canvas_interaction.as_mut() else {
                    return Ok(CanvasInputOutcome::default());
                };
                if interaction.update(self.controller.camera, Vec2::new(x, y)) {
                    let all_updated = interaction.assets.iter().all(|asset| {
                        self.renderer
                            .update_asset_canvas_rect(&self.queue, asset.asset_key, asset.rect)
                    });
                    if !all_updated {
                        self.canvas_interaction = None;
                        return Err("Canvas drag target left the native scene".to_owned());
                    }
                }
                Ok(CanvasInputOutcome {
                    consumed: true,
                    committed: None,
                    selection: None,
                })
            }
            ViewportInputEvent::PointerUp => {
                if let Some(marquee) = self.canvas_marquee.take() {
                    return Ok(CanvasInputOutcome {
                        consumed: true,
                        committed: None,
                        selection: self.commit_canvas_marquee(&marquee),
                    });
                }
                let Some(interaction) = self.canvas_interaction.take() else {
                    return Ok(CanvasInputOutcome::default());
                };
                Ok(CanvasInputOutcome {
                    consumed: true,
                    committed: self.commit_canvas_drop(interaction),
                    selection: None,
                })
            }
            ViewportInputEvent::ScrollPan { .. }
            | ViewportInputEvent::Zoom { .. }
            | ViewportInputEvent::Tick { .. } => Ok(CanvasInputOutcome::default()),
        }
    }

    #[must_use]
    pub fn pick(&self, payload: ViewportPickPayload) -> ViewportPickResult {
        let screen_point = Vec2::new(payload.x, payload.y);
        let world_point = self.controller.camera.screen_to_world(screen_point);
        let item_id = self
            .renderer
            .hit_test(world_point.to_array())
            .and_then(|asset_key| self.scene_item_ids.get(&asset_key).cloned());
        ViewportPickResult { item_id }
    }

    pub fn set_pixel_grid(&mut self, enabled: bool) -> Result<ViewportSyncResult, String> {
        self.pixel_grid = if enabled {
            PixelGridMode::Visible
        } else {
            PixelGridMode::Hidden
        };
        let payload = self.last_payload.clone();
        self.sync(&payload)
    }

    pub fn read_color(
        &mut self,
        point: ViewportPickPayload,
    ) -> Result<atlas_app::ViewportColorReadout, String> {
        if self.last_payload.layout_mode != LayoutMode::Focus || self.focus_vector {
            return Err("color inspection requires a raster photo".to_owned());
        }
        if let Some(animation) = &mut self.animation {
            animation.timeline.pause();
        }
        let source = self.focus_source.ok_or("photo source is unavailable")?;
        let asset = self
            .renderer
            .scene_asset(source.asset_key)
            .ok_or("photo geometry is unavailable")?;
        let rect = self
            .renderer
            .asset_rect(source.asset_key)
            .ok_or("photo bounds are unavailable")?;
        let local = crop_space_pointer(self.controller.camera, rect, [point.x, point.y]);
        let aspect = oriented_source_aspect(f64::from(asset.aspect_ratio), asset.quarter_turns);
        let uv = viewport_engine::photo_source_uv(
            local,
            asset.crop_rect,
            asset.crop_editing,
            asset.quarter_turns,
            asset.straighten_degrees,
            aspect,
        )
        .ok_or("color point is outside the photo")?;
        let sample = self
            .renderer
            .read_preview_color(&self.device, &self.queue, source.asset_key, uv)?;
        Ok(atlas_app::ViewportColorReadout {
            item_id: self
                .scene_item_ids
                .get(&source.asset_key)
                .cloned()
                .ok_or("photo identity is unavailable")?,
            hex: sample.hex,
            rgb: sample.rgb,
            opacity_percent: sample.opacity_percent,
            x: sample.texel[0],
            y: sample.texel[1],
            sample_width: sample.dimensions[0],
            sample_height: sample.dimensions[1],
            source_complete: sample.dimensions[0] >= source.source_width
                && sample.dimensions[1] >= source.source_height,
        })
    }

    pub fn reveal_item(&mut self, item_id: &str) -> Result<ViewportSyncResult, String> {
        if self.last_payload.layout_mode == LayoutMode::Grid && self.reveal_grid_item(item_id) {
            let payload = self.last_payload.clone();
            return self.sync(&payload);
        }
        let asset_key = stable_asset_key(item_id);
        let rect = self
            .renderer
            .asset_rect(asset_key)
            .ok_or_else(|| "requested item is not present in the viewport scene".to_owned())?;
        self.controller
            .center_on(revealed_camera_center(self.controller.camera, rect, 24.0));
        self.observe_board_session_camera();
        let payload = self.last_payload.clone();
        self.sync(&payload)
    }

    pub fn visibility_snapshot(&mut self) -> ViewportVisibilitySnapshot {
        let visibility = self.renderer.visibility(self.controller.camera, 1.75);
        ViewportVisibilitySnapshot {
            visible_item_ids: visibility
                .visible_asset_keys
                .iter()
                .filter_map(|key| self.scene_item_ids.get(key).cloned())
                .collect(),
            overscan_item_ids: visibility
                .overscan_asset_keys
                .iter()
                .filter_map(|key| self.scene_item_ids.get(key).cloned())
                .collect(),
            scene_revision: self.scene_revision,
            viewport_css_width: self.controller.camera.viewport_px.x,
            viewport_css_height: self.controller.camera.viewport_px.y,
            dpi_scale: self.controller.camera.dpi_scale.max(0.25),
        }
    }

    pub fn displayed_preview_snapshot(&self) -> ViewportDisplayedPreviewSnapshot {
        let dpi_scale = self.controller.camera.dpi_scale.max(0.25);
        let empty = ViewportDisplayedPreviewSnapshot {
            item_id: None,
            asset_id: None,
            label: None,
            source_width: None,
            source_height: None,
            resident_width: None,
            resident_height: None,
            resident_lod: None,
            storage: "none".to_owned(),
            upload_lod: None,
            upload_percent: None,
            pending_uploads: 0,
            deferred_uploads: 0,
            screen_css_width: None,
            screen_css_height: None,
            dpi_scale,
            zoom_percent: None,
            preview_limited: false,
        };
        let Some(asset_key) = self.renderer.active_asset_key() else {
            return empty;
        };
        let identity = self.scene_preview.get(&asset_key);
        let resident = self.renderer.displayed_preview(asset_key);
        let (pending_uploads, deferred_uploads) = self.renderer.preview_upload_counts(asset_key);
        let upload = self.renderer.preview_upload_progress(asset_key);
        let upload_percent = upload.and_then(|progress| {
            if progress.deferred || progress.height == 0 {
                return None;
            }
            Some(
                u8::try_from(
                    u64::from(progress.uploaded_rows).saturating_mul(100) / u64::from(progress.height),
                )
                .unwrap_or(100),
            )
        });
        let screen = self
            .renderer
            .asset_rect(asset_key)
            .map(|rect| preview_screen_extent(rect, self.controller.camera.zoom()));
        let (zoom_percent, preview_limited) = if self.last_payload.layout_mode == LayoutMode::Focus {
            self.focus_source
                .filter(|source| source.asset_key == asset_key)
                .zip(screen)
                .map_or((None, false), |(source, screen)| {
                    let displayed = viewport_engine::displayed_source_pixels(
                        source.source_width,
                        source.source_height,
                        source.quarter_turns,
                        source.crop_rect,
                        source.crop_editing,
                    );
                    let zoom = displayed_zoom_percent(screen[0], dpi_scale, displayed[0], self.focus_vector);
                    let limited = resident.is_some_and(|preview| {
                        preview_is_limited(
                            screen[0],
                            screen[1],
                            dpi_scale,
                            displayed[0],
                            displayed[1],
                            self.focus_vector,
                            preview.width,
                            preview.height,
                        )
                    });
                    (zoom, limited)
                })
        } else {
            (None, false)
        };
        ViewportDisplayedPreviewSnapshot {
            item_id: identity.map(|identity| identity.item_id.clone()),
            asset_id: identity.map(|identity| identity.asset_id.clone()),
            label: identity.map(|identity| identity.label.clone()),
            source_width: identity.and_then(|identity| identity.source_width),
            source_height: identity.and_then(|identity| identity.source_height),
            resident_width: resident.map(|preview| preview.width),
            resident_height: resident.map(|preview| preview.height),
            resident_lod: resident.map(|preview| preview.lod),
            storage: match resident.map(|preview| preview.storage) {
                Some(PreviewStorage::PhotoDetail) => "photoDetail".to_owned(),
                Some(PreviewStorage::Atlas) => "atlas".to_owned(),
                None => "none".to_owned(),
            },
            upload_lod: upload.map(|progress| progress.lod),
            upload_percent,
            pending_uploads,
            deferred_uploads,
            screen_css_width: screen.map(|extent| extent[0]),
            screen_css_height: screen.map(|extent| extent[1]),
            zoom_percent,
            preview_limited,
            ..empty
        }
    }

    pub fn accessibility_snapshot(&mut self) -> ViewportAccessibilitySnapshot {
        const MAX_VIRTUAL_NODES: usize = 256;
        let visibility = self.renderer.visibility(self.controller.camera, 1.0);
        let position = |asset_key: &u128| {
            self.scene_accessibility
                .get(asset_key)
                .map_or(usize::MAX, |node| node.position_in_set)
        };
        let mut focused = self
            .scene_accessibility
            .iter()
            .filter_map(|(asset_key, node)| node.focused.then_some(*asset_key))
            .collect::<Vec<_>>();
        let mut selected = self
            .scene_accessibility
            .iter()
            .filter_map(|(asset_key, node)| node.selected.then_some(*asset_key))
            .collect::<Vec<_>>();
        let mut visible = visibility.visible_asset_keys;
        focused.sort_by_key(position);
        selected.sort_by_key(position);
        visible.sort_by_key(position);

        let mut keys = Vec::with_capacity(MAX_VIRTUAL_NODES);
        let mut seen = HashSet::with_capacity(MAX_VIRTUAL_NODES);
        for asset_key in focused.into_iter().chain(selected).chain(visible) {
            if seen.insert(asset_key) {
                keys.push(asset_key);
                if keys.len() == MAX_VIRTUAL_NODES {
                    break;
                }
            }
        }
        keys.sort_by_key(position);

        let nodes = keys
            .into_iter()
            .filter_map(|asset_key| self.scene_accessibility.get(&asset_key).cloned())
            .collect::<Vec<_>>();
        self.accessibility_tree.replace_visible_nodes(nodes);
        let snapshot = self
            .accessibility_tree
            .snapshot(self.scene_revision, self.scene_total_assets);
        ViewportAccessibilitySnapshot {
            nodes: snapshot
                .nodes
                .into_iter()
                .map(|node| ViewportAccessibilityNode {
                    item_id: node.asset_id,
                    label: node.label,
                    selected: node.selected,
                    focused: node.focused,
                    position_in_set: node.position_in_set,
                    set_size: node.set_size,
                })
                .collect(),
            scene_revision: snapshot.scene_revision,
            total_assets: snapshot.total_assets,
        }
    }

    #[must_use]
    pub fn page_window(&self, page_size: usize, max_pages: usize) -> ViewportPageWindow {
        let total = self
            .scene_total_assets
            .max(self.last_payload.instance_count as usize);
        let (offset, limit, virtualized) = match self.last_payload.layout_mode {
            LayoutMode::Grid => {
                if let Some(window) = self.justified_grid_page_window(page_size, max_pages) {
                    return window;
                }
                let window = grid_page_window(self.controller.camera, total, page_size, max_pages);
                (window.offset, window.limit, total > window.limit)
            }
            LayoutMode::Canvas => {
                if let Some(window) = self.canvas_catalog_page_window(page_size, max_pages) {
                    return window;
                }
                let window = canvas_page_window(self.controller.camera, total, page_size, max_pages);
                (window.offset, window.limit, total > window.limit)
            }
            LayoutMode::Compare | LayoutMode::Focus => {
                let offset = self.scene_window_offset.min(total);
                let limit = if self.scene_window_limit > 0 {
                    self.scene_window_limit.min(total.saturating_sub(offset))
                } else {
                    page_size.min(total.saturating_sub(offset))
                };
                (offset, limit, false)
            }
        };
        ViewportPageWindow {
            offset,
            limit,
            total,
            scene_revision: self.scene_revision,
            virtualized,
        }
    }

    pub fn resource_item_id(&self, asset_id: uuid::Uuid, location_key: uuid::Uuid) -> Option<&str> {
        self.resource_bindings.unique_target(asset_id, location_key)
    }

    pub fn note_resource_source_pixels(
        &mut self,
        asset_id: uuid::Uuid,
        location_key: uuid::Uuid,
        width: u32,
        height: u32,
    ) {
        let Some(key) = self.fitted_focus_asset else {
            return;
        };
        if self.scene_item_ids.get(&key).is_some_and(|item| {
            self.resource_bindings
                .contains_target(asset_id, location_key, item)
        }) {
            self.note_source_pixels(key, width, height);
        }
    }

    pub fn queue_resource_preview(
        &mut self,
        asset_id: uuid::Uuid,
        location_key: uuid::Uuid,
        lod: u16,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<Option<ViewportSyncResult>, String> {
        let Some(media_key) = self.resource_bindings.media_key(asset_id, location_key) else {
            return Ok(None);
        };
        if let Some(mut trace) =
            atlas_media_protocol::lease_metrics::take_ingress(asset_id, location_key, lod)
        {
            trace.width = width;
            trace.height = height;
            self.lease_residency_observers.insert(media_key, trace);
        }
        self.queue_media_preview(media_key, lod, width, height, rgba)
    }

    pub fn queue_preview(
        &mut self,
        asset_key: u128,
        lod: u16,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<Option<ViewportSyncResult>, String> {
        let media_key = self
            .renderer
            .scene_asset(asset_key)
            .map_or(asset_key, |asset| asset.media_key);
        self.queue_media_preview(media_key, lod, width, height, rgba)
    }

    fn queue_media_preview(
        &mut self,
        media_key: u128,
        lod: u16,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<Option<ViewportSyncResult>, String> {
        if self
            .animation
            .as_ref()
            .and_then(|a| self.renderer.scene_asset(a.asset_key))
            .is_some_and(|asset| asset.media_key == media_key)
        {
            return Ok(None);
        }
        if !self.renderer.queue_preview(media_key, lod, width, height, rgba)? {
            return Ok(None);
        }
        let payload = self.last_payload.clone();
        self.sync(&payload).map(Some)
    }

    pub fn reset_camera(&mut self) -> Result<ViewportSyncResult, String> {
        if self.last_payload.layout_mode == LayoutMode::Grid && self.grid_catalog.is_some() {
            self.grid_target_height = 164.0;
            self.refresh_grid_layout(true);
        } else if self.last_payload.layout_mode == LayoutMode::Focus {
            self.focus_inspect = FocusInspectKind::Fit;
            self.apply_focus_inspect(true);
        } else if self.last_payload.layout_mode == LayoutMode::Compare {
            self.reset_compare_window();
            let asset_keys = self.fitted_compare_selection.clone();
            self.fit_asset_keys(&asset_keys, 32.0);
        } else {
            self.controller.reset(-3.0);
        }
        self.render_current()
    }

    pub fn replay_input(&mut self, batch: ViewportInputBatch) -> ViewportReplayResult {
        let applied_events = self.controller.apply_all(batch.events);
        self.observe_board_session_camera();
        ViewportReplayResult {
            applied_events,
            world_center: self.controller.camera.world_center.to_array(),
            log2_zoom: self.controller.camera.log2_zoom,
            animating: self.controller.is_animating(),
        }
    }

    #[must_use]
    pub const fn benchmark_snapshot(&self) -> ViewportBenchmarkSnapshot {
        let stats = self.renderer.stats();
        ViewportBenchmarkSnapshot {
            frame_index: stats.frame_index,
            instance_count: stats.instance_count,
            frame_cpu_ms: stats.last_frame_cpu_ms,
            frame_sample_count: stats.frame_sample_count,
            frame_cpu_p50_ms: stats.frame_cpu_p50_ms,
            frame_cpu_p95_ms: stats.frame_cpu_p95_ms,
            frame_cpu_p99_ms: stats.frame_cpu_p99_ms,
            frame_cpu_max_ms: stats.frame_cpu_max_ms,
            upload_bytes: stats.upload_bytes,
        }
    }

    #[cfg(feature = "e2e")]
    pub fn reset_benchmark_stats(&mut self) {
        self.renderer.reset_frame_stats();
    }

    fn observe_lease_residency(&mut self, submission: wgpu::SubmissionIndex) {
        static POLLER: std::sync::OnceLock<
            std::sync::mpsc::SyncSender<(wgpu::Device, wgpu::SubmissionIndex)>,
        > = std::sync::OnceLock::new();
        if self.lease_residency_observers.is_empty() {
            return;
        }
        let complete: Vec<u128> = self
            .lease_residency_observers
            .iter()
            .filter_map(|(key, trace)| {
                let resident = self.renderer.displayed_preview(*key)?;
                (resident.lod == trace.lod()
                    && resident.width == trace.width
                    && resident.height == trace.height
                    && self.renderer.preview_upload_counts(*key) == (0, 0))
                    .then_some(*key)
            })
            .collect();
        if complete.is_empty() {
            return;
        }
        for key in complete {
            if let Some(trace) = self.lease_residency_observers.remove(&key) {
                let adapter = self.adapter_name.clone();
                let backend = self.backend_name.clone();
                self.queue.on_submitted_work_done(move || {
                    atlas_media_protocol::lease_metrics::gpu_completed(&trace, &adapter, &backend);
                });
            }
        }
        let poller = POLLER.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::sync_channel::<(wgpu::Device, wgpu::SubmissionIndex)>(64);
            std::thread::spawn(move || {
                for (device, submission) in rx {
                    let _completed = device.poll(wgpu::PollType::Wait {
                        submission_index: Some(submission),
                        timeout: Some(Duration::from_secs(5)),
                    });
                }
            });
            tx
        });
        let _queued = poller.try_send((self.device.clone(), submission));
    }

    fn acquire_surface_texture(&self) -> Result<Option<wgpu::SurfaceTexture>, String> {
        #[cfg(feature = "e2e")]
        let current_texture = self.e2e_surface_fault.take().map_or_else(
            || self.surface.get_current_texture(),
            |fault| match fault {
                ViewportE2eSurfaceFault::Lost => wgpu::CurrentSurfaceTexture::Lost,
                ViewportE2eSurfaceFault::Outdated => wgpu::CurrentSurfaceTexture::Outdated,
            },
        );
        #[cfg(not(feature = "e2e"))]
        let current_texture = self.surface.get_current_texture();
        match current_texture {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Ok(Some(texture)),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                #[cfg(feature = "e2e")]
                {
                    self.e2e_surface_recovery_count
                        .set(self.e2e_surface_recovery_count.get().saturating_add(1));
                }
                for _ in 0..8 {
                    configure_viewport_surface(&self.surface, &self.device, &self.config);
                    match self.surface.get_current_texture() {
                        wgpu::CurrentSurfaceTexture::Success(texture)
                        | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => return Ok(Some(texture)),
                        wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                            return Ok(None);
                        }
                        wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {}
                        other @ wgpu::CurrentSurfaceTexture::Validation => {
                            return Err(format!("surface did not recover after reconfigure: {other:?}"));
                        }
                    }
                }
                Err("surface did not recover after reconfigure: Outdated".to_owned())
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => Ok(None),
            other @ wgpu::CurrentSurfaceTexture::Validation => {
                Err(format!("failed to acquire surface texture: {other:?}"))
            }
        }
    }

    fn render_scissor(&self, payload: &ViewportSyncPayload) -> [u32; 4] {
        if cfg!(windows) {
            [0, 0, self.config.width, self.config.height]
        } else {
            physical_viewport(payload, self.config.width, self.config.height)
        }
    }

    fn sync_result(&self) -> ViewportSyncResult {
        let stats = self.renderer.stats();
        ViewportSyncResult {
            ready: true,
            backend: self.backend_name.clone(),
            adapter: self.adapter_name.clone(),
            renderer_generation: self.renderer_generation,
            instance_count: stats.instance_count,
            frame_index: stats.frame_index,
            last_frame_cpu_ms: stats.last_frame_cpu_ms,
        }
    }
}

fn configure_viewport_surface(
    surface: &wgpu::Surface<'_>,
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
) {
    surface.configure(device, config);
    // wgpu disables the drawable timeout on every configure. A synchronous WebDriver script
    // holds the WebView main thread, so nextDrawable can block forever once the pool is empty.
    // The E2E binary restores the timeout; an exhausted acquire already falls back offscreen.
    #[cfg(all(target_os = "macos", feature = "e2e"))]
    allow_bounded_metal_drawable_wait(surface);
}

#[cfg(all(target_os = "macos", feature = "e2e"))]
#[allow(
    unsafe_code,
    reason = "wgpu turns CAMetalLayer.allowsNextDrawableTimeout off, and only the HAL surface can turn it back on"
)]
fn allow_bounded_metal_drawable_wait(surface: &wgpu::Surface<'_>) {
    // SAFETY: the guard only flips the timeout wgpu just disabled. The layer stays owned by
    // wgpu, and the guard is dropped before the next texture acquire.
    let Some(hal_surface) = (unsafe { surface.as_hal::<wgpu::hal::api::Metal>() }) else {
        return;
    };
    hal_surface
        .render_layer()
        .lock()
        .setAllowsNextDrawableTimeout(true);
}

#[derive(Debug, Clone, Copy)]
struct CropInteractionMetrics {
    handle_radius: f64,
    minimum_size: [f64; 2],
    snap_threshold: f64,
}

fn crop_interaction_metrics(camera: Camera, rect: [f64; 4]) -> CropInteractionMetrics {
    let zoom = camera.zoom().max(f64::EPSILON);
    let screen_width = (rect[2].abs() * zoom).max(1.0);
    let screen_height = (rect[3].abs() * zoom).max(1.0);
    CropInteractionMetrics {
        handle_radius: (10.0 / screen_width).max(10.0 / screen_height).clamp(0.008, 0.12),
        minimum_size: [
            (24.0 / screen_width).clamp(0.01, 0.5),
            (24.0 / screen_height).clamp(0.01, 0.5),
        ],
        snap_threshold: (6.0 / screen_width).max(6.0 / screen_height).clamp(0.002, 0.03),
    }
}

fn crop_space_pointer(camera: Camera, rect: [f64; 4], screen_point: [f32; 2]) -> [f64; 2] {
    let world = camera.screen_to_world(Vec2::new(screen_point[0], screen_point[1]));
    [
        (world.x - rect[0]) / rect[2].max(f64::EPSILON),
        (world.y - rect[1]) / rect[3].max(f64::EPSILON),
    ]
}

fn oriented_source_aspect(aspect_ratio: f64, quarter_turns: u8) -> f64 {
    let aspect_ratio = aspect_ratio.max(f64::EPSILON);
    if quarter_turns % 2 == 1 {
        1.0 / aspect_ratio
    } else {
        aspect_ratio
    }
}

fn normalized_rect_from_array(crop: [f32; 4]) -> Option<NormalizedRect> {
    NormalizedRect::new(
        f64::from(crop[0]),
        f64::from(crop[1]),
        f64::from(crop[2]),
        f64::from(crop[3]),
    )
    .ok()
}

const fn normalized_crop_array(crop: NormalizedRect) -> [f32; 4] {
    [
        crop.x as f32,
        crop.y as f32,
        crop.width as f32,
        crop.height as f32,
    ]
}

const fn normalized_crop_payload(crop: NormalizedRect) -> NormalizedCropPayload {
    NormalizedCropPayload {
        x: crop.x as f32,
        y: crop.y as f32,
        width: crop.width as f32,
        height: crop.height as f32,
    }
}

fn revealed_camera_center(camera: Camera, rect: [f64; 4], margin_px: f64) -> DVec2 {
    let zoom = camera.zoom();
    let half_view = DVec2::new(
        f64::from(camera.viewport_px.x) / (2.0 * zoom),
        f64::from(camera.viewport_px.y) / (2.0 * zoom),
    );
    let margin = DVec2::splat(margin_px.max(0.0) / zoom);
    let rect_min = DVec2::new(rect[0], rect[1]);
    let rect_max = rect_min + DVec2::new(rect[2], rect[3]);
    let rect_size = rect_max - rect_min;
    let inner_half = (half_view - margin).max(DVec2::ZERO);
    let inner_size = inner_half * 2.0;
    let mut center = camera.world_center;

    if rect_size.x > inner_size.x {
        center.x = (rect_min.x + rect_max.x) * 0.5;
    } else {
        let view_min = center.x - inner_half.x;
        let view_max = center.x + inner_half.x;
        if rect_min.x < view_min {
            center.x += rect_min.x - view_min;
        } else if rect_max.x > view_max {
            center.x += rect_max.x - view_max;
        }
    }

    if rect_size.y > inner_size.y {
        center.y = (rect_min.y + rect_max.y) * 0.5;
    } else {
        let view_min = center.y - inner_half.y;
        let view_max = center.y + inner_half.y;
        if rect_min.y < view_min {
            center.y += rect_min.y - view_min;
        } else if rect_max.y > view_max {
            center.y += rect_max.y - view_max;
        }
    }

    center
}

const fn preview_screen_extent(rect: [f64; 4], zoom: f64) -> [f32; 2] {
    [(rect[2] * zoom).max(0.0) as f32, (rect[3] * zoom).max(0.0) as f32]
}

/// Screen pixels may exceed the texture by this factor before the photo counts as a reduced preview.
const PREVIEW_SOFT_RATIO: f64 = 1.25;

/// True when the texture is stretched on screen and still coarser than the displayed source.
///
/// A zoom past 100 % of a texture that already holds every source pixel is magnification,
/// not a limited preview. Vector sources compare CSS pixels, matching their 100 % scale.
#[allow(
    clippy::too_many_arguments,
    reason = "screen, source and texture edges are independent inputs of one coverage check"
)]
fn preview_is_limited(
    screen_css_width: f32,
    screen_css_height: f32,
    dpi_scale: f32,
    displayed_source_width: f64,
    displayed_source_height: f64,
    vector: bool,
    resident_width: u32,
    resident_height: u32,
) -> bool {
    if resident_width == 0 || resident_height == 0 {
        return false;
    }
    let device = if vector {
        1.0
    } else {
        f64::from(dpi_scale.max(0.25))
    };
    let physical_long = f64::from(screen_css_width.max(screen_css_height)).max(0.0) * device;
    let source_long = displayed_source_width.max(displayed_source_height);
    let resident_long = f64::from(resident_width.max(resident_height));
    if physical_long <= 0.0 || source_long <= 0.0 || !physical_long.is_finite() || !source_long.is_finite() {
        return false;
    }
    let covered = resident_long * PREVIEW_SOFT_RATIO;
    physical_long > covered && covered < source_long
}

/// Displayed scale of a photo: 100 % is one displayed source pixel per physical pixel, or per
/// CSS pixel for vector sources whose design size is the reference.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a percentage fits comfortably in f32"
)]
fn displayed_zoom_percent(
    screen_css_width: f32,
    dpi_scale: f32,
    displayed_source_width: f64,
    vector: bool,
) -> Option<f32> {
    // NaN inputs fall through to the final `is_finite` guard.
    if screen_css_width <= 0.0 || displayed_source_width <= 0.0 {
        return None;
    }
    let device = if vector {
        1.0
    } else {
        f64::from(dpi_scale.max(0.25))
    };
    let percent = f64::from(screen_css_width) * device / displayed_source_width * 100.0;
    percent.is_finite().then_some(percent as f32)
}

fn stable_asset_key(value: &str) -> u128 {
    uuid::Uuid::parse_str(value).map_or_else(
        |_| u128::from(stable_color_seed(value)),
        |asset_id| asset_id.as_u128(),
    )
}

fn stable_color_seed(value: &str) -> u32 {
    value.bytes().fold(2_166_136_261_u32, |hash, byte| {
        hash.wrapping_mul(16_777_619) ^ u32::from(byte)
    })
}

fn preferred_alpha_mode(alpha_modes: &[wgpu::CompositeAlphaMode]) -> wgpu::CompositeAlphaMode {
    [
        wgpu::CompositeAlphaMode::Opaque,
        wgpu::CompositeAlphaMode::PreMultiplied,
        wgpu::CompositeAlphaMode::PostMultiplied,
        wgpu::CompositeAlphaMode::Auto,
    ]
    .into_iter()
    .find(|candidate| alpha_modes.contains(candidate))
    .unwrap_or(wgpu::CompositeAlphaMode::Auto)
}

fn physical_dimension(css_pixels: f32, dpi_scale: f32) -> u32 {
    (css_pixels.max(1.0) * dpi_scale.max(0.25)).round() as u32
}

fn initial_surface_extent(payload: &ViewportSyncPayload) -> (u32, u32) {
    if cfg!(any(windows, target_os = "linux")) {
        let rect = viewport_overlay_rect(payload);
        (u32_dimension(rect.width), u32_dimension(rect.height))
    } else {
        (
            physical_dimension(payload.window_width, payload.dpi_scale),
            physical_dimension(payload.window_height, payload.dpi_scale),
        )
    }
}

fn u32_dimension(value: i32) -> u32 {
    u32::try_from(value.max(1)).unwrap_or(1)
}

fn viewport_overlay_rect(payload: &ViewportSyncPayload) -> OverlayRect {
    let scale = payload.dpi_scale.max(0.25);
    OverlayRect {
        x: (payload.viewport.x.max(0.0) * scale).floor() as i32,
        y: (payload.viewport.y.max(0.0) * scale).floor() as i32,
        width: (payload.viewport.width.max(1.0) * scale).ceil().max(1.0) as i32,
        height: (payload.viewport.height.max(1.0) * scale).ceil().max(1.0) as i32,
    }
}

fn physical_viewport(payload: &ViewportSyncPayload, surface_width: u32, surface_height: u32) -> [u32; 4] {
    let scale = payload.dpi_scale.max(0.25);
    let x = (payload.viewport.x.max(0.0) * scale).floor() as u32;
    let y = (payload.viewport.y.max(0.0) * scale).floor() as u32;
    let width = (payload.viewport.width.max(1.0) * scale).ceil() as u32;
    let height = (payload.viewport.height.max(1.0) * scale).ceil() as u32;
    let clamped_x = x.min(surface_width.saturating_sub(1));
    let clamped_y = y.min(surface_height.saturating_sub(1));
    let clamped_width = width.min(surface_width.saturating_sub(clamped_x));
    let clamped_height = height.min(surface_height.saturating_sub(clamped_y));
    [clamped_x, clamped_y, clamped_width, clamped_height]
}

fn clear_color(
    theme: ThemeMode,
    photo_background: PhotoBackground,
    layout_mode: LayoutMode,
    format: wgpu::TextureFormat,
) -> wgpu::Color {
    let srgb = photo_background_clear_srgb(theme, photo_background, layout_mode);
    // The macOS Metal sRGB attachment encodes a linear clear value. Decode the CSS
    // palette there; the Windows/Linux overlay color path retains its existing behavior.
    let [r, g, b] = srgb.map(|channel| {
        let encoded = f64::from(channel) / 255.0;
        if !cfg!(target_os = "macos") || !format.is_srgb() {
            encoded
        } else if encoded <= 0.040_45 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        }
    });
    wgpu::Color { r, g, b, a: 1.0 }
}

#[cfg(test)]
mod tests {
    use glam::{DVec2, Vec2};
    use viewport_engine::Camera;

    use atlas_app::{PhotoBackground, ThemeMode, ViewportRect, ViewportSyncPayload};
    use viewport_engine::LayoutMode;

    use std::collections::HashMap;

    use super::{
        CanvasDraggedAsset, CanvasInteraction, SourcePixelUpdate, ViewportHost, clear_color,
        crop_interaction_metrics, crop_space_pointer, displayed_zoom_percent, oriented_source_aspect,
        preview_is_limited, preview_screen_extent, revealed_camera_center, source_pixel_update,
        viewport_overlay_rect,
    };

    fn assert_rect_close(actual: [f64; 4], expected: [f64; 4]) {
        for (actual_value, expected_value) in actual.into_iter().zip(expected) {
            assert!((actual_value - expected_value).abs() < 1.0e-9);
        }
    }

    #[test]
    fn neighbour_previews_never_replace_the_focus_source() {
        let active = 7_u128;
        let neighbour = 8_u128;
        assert_eq!(source_pixel_update(Some(active), None, neighbour, 640, 480), None);
        assert_eq!(
            source_pixel_update(Some(active), Some(active), neighbour, 640, 480),
            None
        );
        assert_eq!(
            source_pixel_update(Some(active), None, active, 640, 480),
            Some(SourcePixelUpdate::FirstKnown)
        );
        assert_eq!(
            source_pixel_update(Some(active), Some(active), active, 2_944, 1_960),
            Some(SourcePixelUpdate::Refresh)
        );
    }

    #[test]
    fn source_pixels_before_focus_frames_anything_are_first_known_once() {
        assert_eq!(
            source_pixel_update(None, None, 3, 160, 120),
            Some(SourcePixelUpdate::FirstKnown)
        );
        assert_eq!(
            source_pixel_update(None, Some(3), 3, 640, 480),
            Some(SourcePixelUpdate::Refresh)
        );
        assert_eq!(source_pixel_update(None, Some(3), 4, 640, 480), None);
        assert_eq!(source_pixel_update(None, None, 3, 0, 480), None);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn srgb_surface_clear_matches_the_css_canvas_color() {
        let dark = clear_color(
            ThemeMode::Dark,
            PhotoBackground::Theme,
            LayoutMode::Grid,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        );
        assert_rect_close(
            [dark.r, dark.g, dark.b, dark.a],
            [
                0.005_605_391_624_202_723,
                0.005_605_391_624_202_723,
                0.005_181_516_702_338_386,
                1.0,
            ],
        );
        let light = clear_color(
            ThemeMode::Light,
            PhotoBackground::Theme,
            LayoutMode::Focus,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        );
        assert_rect_close(
            [light.r, light.g, light.b, light.a],
            [
                0.846_873_231_509_858,
                0.846_873_231_509_858,
                0.806_952_257_669_251_6,
                1.0,
            ],
        );
    }

    #[test]
    fn unorm_surface_clear_keeps_encoded_canvas_values() {
        let color = clear_color(
            ThemeMode::Dark,
            PhotoBackground::Black,
            LayoutMode::Grid,
            wgpu::TextureFormat::Bgra8Unorm,
        );
        assert_rect_close(
            [color.r, color.g, color.b, color.a],
            [17.0 / 255.0, 17.0 / 255.0, 16.0 / 255.0, 1.0],
        );
        let photo = clear_color(
            ThemeMode::Dark,
            PhotoBackground::Black,
            LayoutMode::Focus,
            wgpu::TextureFormat::Bgra8Unorm,
        );
        assert_rect_close([photo.r, photo.g, photo.b, photo.a], [0.0, 0.0, 0.0, 1.0]);
        assert!(PhotoBackground::Checker.draws_checker(LayoutMode::Focus));
        assert!(!PhotoBackground::Checker.draws_checker(LayoutMode::Grid));
    }

    #[test]
    fn reveal_keeps_visible_rect_stable() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 1.0);
        let center = revealed_camera_center(camera, [-100.0, -50.0, 200.0, 100.0], 24.0);
        assert_eq!(center, DVec2::ZERO);
    }

    #[test]
    fn reveal_pans_only_far_enough_to_show_the_rect() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 1.0);
        let center = revealed_camera_center(camera, [600.0, 0.0, 100.0, 100.0], 24.0);
        assert_eq!(center, DVec2::new(224.0, 0.0));
    }

    #[test]
    fn reveal_centers_oversized_rect() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 1.0);
        let center = revealed_camera_center(camera, [-900.0, -100.0, 2_000.0, 200.0], 24.0);
        assert_eq!(center, DVec2::new(100.0, 0.0));
    }

    #[test]
    fn crop_pointer_maps_logical_screen_pixels_to_normalized_image_space() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 2.0);
        camera.log2_zoom = 1.0;
        let pointer = crop_space_pointer(camera, [-200.0, -100.0, 400.0, 200.0], [500.0, 400.0]);
        assert!((pointer[0] - 0.5).abs() < 1.0e-9);
        assert!((pointer[1] - 0.5).abs() < 1.0e-9);
    }

    #[test]
    fn crop_metrics_are_expressed_in_screen_sized_normalized_units() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 1.0);
        let metrics = crop_interaction_metrics(camera, [0.0, 0.0, 1_000.0, 500.0]);
        assert!((metrics.minimum_size[0] - 0.024).abs() < 1.0e-9);
        assert!((metrics.minimum_size[1] - 0.048).abs() < 1.0e-9);
        assert!((metrics.handle_radius - 0.02).abs() < 1.0e-9);
    }

    #[test]
    fn oriented_source_aspect_swaps_on_odd_quarter_turns() {
        assert!((oriented_source_aspect(1.5, 0) - 1.5).abs() < 1.0e-9);
        assert!((oriented_source_aspect(1.5, 1) - (2.0 / 3.0)).abs() < 1.0e-9);
    }

    #[test]
    fn canvas_drag_waits_for_threshold_then_moves_a_group_one_to_one() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 2.0);
        camera.log2_zoom = 1.0;
        let pointer_start_px = Vec2::new(500.0, 400.0);
        let mut interaction = CanvasInteraction {
            anchor_item_id: "00000000-0000-4000-8000-000000000010".to_owned(),
            pointer_start_px,
            pointer_start_world: camera.screen_to_world(pointer_start_px),
            assets: vec![
                CanvasDraggedAsset {
                    asset_key: 10,
                    item_id: "00000000-0000-4000-8000-000000000010".to_owned(),
                    origin_rect: [-100.0, -50.0, 200.0, 100.0],
                    rect: [-100.0, -50.0, 200.0, 100.0],
                },
                CanvasDraggedAsset {
                    asset_key: 11,
                    item_id: "00000000-0000-4000-8000-000000000011".to_owned(),
                    origin_rect: [400.0, 250.0, 160.0, 90.0],
                    rect: [400.0, 250.0, 160.0, 90.0],
                },
            ],
            active: false,
        };

        assert!(!interaction.update(camera, Vec2::new(503.0, 400.0)));
        assert!(interaction.update(camera, Vec2::new(520.0, 410.0)));
        assert_rect_close(interaction.assets[0].rect, [-90.0, -45.0, 200.0, 100.0]);
        assert_rect_close(interaction.assets[1].rect, [410.0, 255.0, 160.0, 90.0]);
        assert!(interaction.active);
    }

    #[test]
    fn canvas_stamp_prefers_restored_layout_over_a_persisted_overlap() {
        let mut layout = HashMap::new();
        layout.insert("a".to_owned(), [200.0_f64, 0.0, 120.0, 80.0]);
        let payload = Some([0.0_f64, 0.0, 120.0, 80.0]);
        let stamped = ViewportHost::stamp_canvas_layout_rect("a", payload, &layout);
        assert!(stamped.is_some());
        if let Some(rect) = stamped {
            assert!((rect[0] - 200.0).abs() < 0.05);
            assert!(rect[1].abs() < 0.05);
            assert!((rect[2] - 120.0).abs() < 0.05);
            assert!((rect[3] - 80.0).abs() < 0.05);
        }
        assert!(ViewportHost::stamp_canvas_layout_rect("missing", payload, &layout).is_some());
        assert!(ViewportHost::stamp_canvas_layout_rect("missing", None, &layout).is_none());
    }

    #[test]
    fn overlay_rect_uses_viewport_css_pixels_and_dpi() {
        let rect = viewport_overlay_rect(&ViewportSyncPayload {
            window_width: 1_440.0,
            window_height: 900.0,
            viewport: ViewportRect {
                x: 240.0,
                y: 48.0,
                width: 960.0,
                height: 720.0,
            },
            dpi_scale: 1.5,
            layout_mode: LayoutMode::Grid,
            theme: ThemeMode::Dark,
            photo_background: PhotoBackground::Theme,
            instance_count: 3,
            reduced_motion: false,
        });
        assert_eq!(rect.x, 360);
        assert_eq!(rect.y, 72);
        assert_eq!(rect.width, 1_440);
        assert_eq!(rect.height, 1_080);
    }

    #[test]
    fn zoom_percent_is_one_source_pixel_per_physical_pixel_at_one_hundred() {
        let close =
            |value: Option<f32>, expected: f32| value.is_some_and(|value| (value - expected).abs() < 1.0e-4);
        // 4000 px photo shown 2000 CSS px wide on a 2× display: 4000 physical px → 100 %.
        assert!(close(displayed_zoom_percent(2_000.0, 2.0, 4_000.0, false), 100.0));
        // Fitted to 1000 CSS px on the same display → 50 %.
        assert!(close(displayed_zoom_percent(1_000.0, 2.0, 4_000.0, false), 50.0));
        // A 24 px vector icon shown 24 CSS px wide is 100 % regardless of the display scale.
        assert!(close(displayed_zoom_percent(24.0, 2.0, 24.0, true), 100.0));
        assert_eq!(displayed_zoom_percent(0.0, 2.0, 4_000.0, false), None);
        assert_eq!(displayed_zoom_percent(100.0, 2.0, 0.0, false), None);
    }

    #[test]
    fn capped_detail_at_actual_size_is_a_limited_preview() {
        // 6000×4000 source shown at 100 % on a 2× display, texture stopped at 4096.
        assert!(preview_is_limited(
            3_000.0, 2_000.0, 2.0, 6_000.0, 4_000.0, false, 4_096, 2_731,
        ));
    }

    #[test]
    fn fitted_view_covered_by_its_texture_is_not_a_limited_preview() {
        assert!(!preview_is_limited(
            1_000.0, 667.0, 2.0, 6_000.0, 4_000.0, false, 4_096, 2_731,
        ));
    }

    #[test]
    fn magnifying_a_complete_texture_is_not_a_limited_preview() {
        assert!(!preview_is_limited(
            2_000.0, 1_500.0, 2.0, 2_000.0, 1_500.0, false, 2_000, 1_500,
        ));
    }

    #[test]
    fn coarse_retina_fit_is_a_limited_preview_until_a_sharper_texture_arrives() {
        assert!(preview_is_limited(
            1_420.0, 947.0, 2.0, 6_000.0, 4_000.0, false, 1_280, 853,
        ));
    }

    #[test]
    fn vector_actual_size_compares_css_pixels() {
        assert!(!preview_is_limited(24.0, 24.0, 2.0, 24.0, 24.0, true, 512, 512));
        assert!(!preview_is_limited(24.0, 24.0, 2.0, 24.0, 24.0, true, 0, 0));
    }

    #[test]
    fn preview_screen_extent_maps_world_quad_through_camera_zoom() {
        let extent = preview_screen_extent([-100.0, -50.0, 400.0, 300.0], 2.0);
        assert!((f64::from(extent[0]) - 800.0).abs() < 1.0e-6);
        assert!((f64::from(extent[1]) - 600.0).abs() < 1.0e-6);
    }
}
