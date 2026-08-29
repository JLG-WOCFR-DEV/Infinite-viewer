#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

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
    NormalizedCropPayload, ThemeMode, ViewportAccessibilityNode, ViewportAccessibilitySnapshot,
    ViewportBenchmarkSnapshot, ViewportCropUpdate, ViewportInputBatch, ViewportInputResult,
    ViewportPageWindow, ViewportPickPayload, ViewportPickResult, ViewportReplayResult, ViewportScenePayload,
    ViewportSyncPayload, ViewportSyncResult, ViewportVisibilitySnapshot,
};
use atlas_geometry_core::{CropDrag, CropDragConstraints, NormalizedRect, hit_test_crop_handle};
use glam::{DVec2, Vec2};
use renderer_wgpu::{
    CameraUniform, SYNTHETIC_INSTANCE_COUNT, SceneAsset, SyntheticRenderer, grid_page_window,
};
use tauri::WebviewWindow;
use viewport_engine::{COMPARE_MAX_ITEMS, Camera, LayoutMode, ViewportController, ViewportInputEvent};

#[cfg(windows)]
use crate::windows_viewport_overlay::{OverlayRect, WindowsViewportInputSender, WindowsViewportOverlay};

#[cfg(not(windows))]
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

pub struct ViewportHost {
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
    scene_accessibility: HashMap<u128, VirtualAccessibilityNode>,
    accessibility_tree: VirtualAccessibilityTree,
    scene_revision: u64,
    scene_total_assets: usize,
    scene_window_offset: usize,
    scene_window_limit: usize,
    camera_bookmarks: HashMap<LayoutMode, Camera>,
    fitted_compare_selection: Vec<u128>,
    crop_interaction: Option<CropInteraction>,
    #[cfg(feature = "e2e")]
    e2e_surface_fault: Cell<Option<ViewportE2eSurfaceFault>>,
    #[cfg(feature = "e2e")]
    e2e_surface_recovery_count: Cell<u64>,
    #[cfg(windows)]
    overlay: WindowsViewportOverlay,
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
}

#[cfg(not(windows))]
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
    ) -> Result<Self, String> {
        #[cfg(target_os = "macos")]
        let (instance, surface) = create_surface_on_main_thread(window).await?;
        #[cfg(windows)]
        let (instance, surface, overlay) =
            create_windows_overlay_surface(window, payload, input_sender).await?;
        #[cfg(not(any(windows, target_os = "macos")))]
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
        surface.configure(&device, &config);

        let controller = ViewportController::with_initial_zoom(-3.0);
        let renderer = SyntheticRenderer::new(&device, format, SYNTHETIC_INSTANCE_COUNT);

        Ok(Self {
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
            scene_accessibility: HashMap::new(),
            accessibility_tree: VirtualAccessibilityTree::default(),
            scene_revision: 0,
            scene_total_assets: 0,
            scene_window_offset: 0,
            scene_window_limit: 0,
            camera_bookmarks: HashMap::new(),
            fitted_compare_selection: Vec::new(),
            crop_interaction: None,
            #[cfg(feature = "e2e")]
            e2e_surface_fault: Cell::new(None),
            #[cfg(feature = "e2e")]
            e2e_surface_recovery_count: Cell::new(0),
            #[cfg(windows)]
            overlay,
        })
    }

    pub fn sync(&mut self, payload: &ViewportSyncPayload) -> Result<ViewportSyncResult, String> {
        let previous_layout = self.last_payload.layout_mode;
        if previous_layout != payload.layout_mode {
            self.camera_bookmarks
                .insert(previous_layout, self.controller.camera);
            if let Some(camera) = self.camera_bookmarks.get(&payload.layout_mode).copied() {
                self.controller.set_camera(camera);
            }
            if payload.layout_mode == LayoutMode::Compare {
                self.fitted_compare_selection.clear();
            }
        }
        self.last_payload.clone_from(payload);
        #[cfg(windows)]
        let (target_width, target_height) = self.surface_extent(payload)?;
        #[cfg(not(windows))]
        let (target_width, target_height) = Self::surface_extent(payload);
        if self.config.width != target_width || self.config.height != target_height {
            self.config.width = target_width;
            self.config.height = target_height;
            self.surface.configure(&self.device, &self.config);
        }

        self.renderer.set_layout(
            &self.queue,
            payload.layout_mode,
            payload.instance_count.min(SYNTHETIC_INSTANCE_COUNT),
        );
        self.render_current()
    }

    #[cfg(feature = "e2e")]
    #[cfg_attr(
        not(windows),
        allow(
            clippy::unnecessary_wraps,
            reason = "the shared E2E command must retain the Windows overlay error contract"
        )
    )]
    pub fn e2e_surface_snapshot(&self) -> Result<ViewportE2eSurfaceSnapshot, String> {
        let overlay = viewport_overlay_rect(&self.last_payload);
        #[cfg(windows)]
        let (actual_overlay_width, actual_overlay_height) = self.overlay.client_extent()?;
        #[cfg(not(windows))]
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
        })
    }

    #[cfg(feature = "e2e")]
    pub fn e2e_arm_surface_fault(&self, fault: ViewportE2eSurfaceFault) {
        self.e2e_surface_fault.set(Some(fault));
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

    #[must_use]
    pub const fn renderer_generation(&self) -> u64 {
        self.renderer_generation
    }

    pub fn apply_input(&mut self, batch: ViewportInputBatch) -> Result<ViewportInputResult, String> {
        let mut applied_events = 0;
        let mut crop_update = None;
        for event in batch.events {
            let outcome = self.apply_crop_input(event)?;
            if let Some(committed) = outcome.committed {
                crop_update = Some(committed);
            }
            if !outcome.consumed {
                self.controller.apply(event);
            }
            applied_events += 1;
        }
        let viewport = self.render_current()?;
        Ok(ViewportInputResult {
            applied_events,
            world_center: self.controller.camera.world_center.to_array(),
            log2_zoom: self.controller.camera.log2_zoom,
            animating: self.controller.is_animating(),
            crop_update,
            viewport,
        })
    }

    pub fn tick_animation(&mut self, elapsed: Duration) -> Result<bool, String> {
        if !self.controller.is_animating() {
            return Ok(false);
        }
        self.controller.apply(ViewportInputEvent::Tick {
            dt_ms: elapsed.as_secs_f32() * 1_000.0,
        });
        self.render_current()?;
        Ok(self.controller.is_animating())
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.controller.is_animating()
    }

    #[cfg(windows)]
    fn surface_extent(&mut self, payload: &ViewportSyncPayload) -> Result<(u32, u32), String> {
        let rect = viewport_overlay_rect(payload);
        self.overlay.sync_rect(rect, payload.dpi_scale)?;
        Ok((u32_dimension(rect.width), u32_dimension(rect.height)))
    }

    #[cfg(not(windows))]
    fn surface_extent(payload: &ViewportSyncPayload) -> (u32, u32) {
        (
            physical_dimension(payload.window_width, payload.dpi_scale),
            physical_dimension(payload.window_height, payload.dpi_scale),
        )
    }

    fn render_current(&mut self) -> Result<ViewportSyncResult, String> {
        let frame_started = Instant::now();
        let payload = self.last_payload.clone();
        let viewport = self.render_scissor(&payload);
        self.controller.camera.resize(
            Vec2::new(payload.viewport.width, payload.viewport.height),
            payload.dpi_scale,
        );
        let uniform = CameraUniform::from_camera(
            self.controller.camera,
            [viewport[0] as f32, viewport[1] as f32],
            [self.config.width as f32, self.config.height as f32],
        );
        self.renderer.update_camera(&self.queue, uniform);
        self.renderer.process_preview_uploads(&self.queue);

        let surface_wait_started = Instant::now();
        let Some(output) = self.acquire_surface_texture()? else {
            self.presentation_pending = true;
            return Ok(self.sync_result());
        };
        self.presentation_pending = false;
        let surface_wait = surface_wait_started.elapsed();
        let target = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Infinite Viewer viewport encoder"),
            });
        self.renderer
            .encode(&mut encoder, &target, clear_color(payload.theme), viewport);
        self.queue.submit(Some(encoder.finish()));
        self.renderer
            .record_frame_time(frame_started.elapsed().saturating_sub(surface_wait));
        output.present();

        Ok(self.sync_result())
    }

    pub fn set_scene(&mut self, payload: ViewportScenePayload) -> Result<ViewportSyncResult, String> {
        self.synchronize_crop_interaction(&payload);
        self.scene_item_ids.clear();
        self.scene_accessibility.clear();
        let total_assets = payload.total_assets;
        self.scene_total_assets = total_assets;
        self.scene_window_offset = payload.window_offset.min(payload.total_assets);
        self.scene_window_limit = payload
            .window_limit
            .min(payload.total_assets.saturating_sub(self.scene_window_offset));
        let resident_start = self.scene_window_offset;
        let resident_end = resident_start.saturating_add(self.scene_window_limit);
        let active_item_key = payload
            .assets
            .iter()
            .find(|asset| asset.active)
            .map(|asset| stable_asset_key(&asset.item_id));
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
        let assets = payload
            .assets
            .into_iter()
            .map(|asset| {
                let asset_key = stable_asset_key(&asset.item_id);
                self.scene_item_ids.insert(asset_key, asset.item_id.clone());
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
                let resident = (self.last_payload.layout_mode == LayoutMode::Focus && asset.active)
                    || (self.last_payload.layout_mode == LayoutMode::Compare
                        && compare_item_keys.contains(&asset_key))
                    || (asset.layout_index >= resident_start && asset.layout_index < resident_end);
                let crop_rect = interactive_crop
                    .filter(|(active_key, _)| *active_key == asset_key)
                    .map_or(asset.crop_rect, |(_, crop)| crop);
                SceneAsset {
                    asset_key,
                    layout_index: asset.layout_index,
                    resident,
                    aspect_ratio: asset.aspect_ratio,
                    color_seed: stable_color_seed(&asset.asset_id),
                    quarter_turns: asset.quarter_turns,
                    straighten_degrees: asset.straighten_degrees,
                    crop_rect,
                    crop_editing: asset.crop_editing,
                    selected: asset.selected,
                    active: asset.active,
                }
            })
            .collect::<Vec<_>>();
        self.renderer.set_scene(&self.queue, &assets);
        if self.last_payload.layout_mode == LayoutMode::Focus
            && let Some(asset_key) = active_item_key
            && let Some(rect) = self.renderer.asset_rect(asset_key)
        {
            self.controller.fit_world_rect(
                viewport_engine::WorldRect {
                    min_x: rect[0],
                    min_y: rect[1],
                    max_x: rect[0] + rect[2],
                    max_y: rect[1] + rect[3],
                },
                48.0,
            );
        }
        if self.last_payload.layout_mode == LayoutMode::Compare
            && compare_item_keys != self.fitted_compare_selection
        {
            self.fit_asset_keys(&compare_item_keys, 32.0);
            self.fitted_compare_selection = compare_item_keys;
        } else if self.last_payload.layout_mode != LayoutMode::Compare {
            self.fitted_compare_selection.clear();
        }
        self.scene_revision = self.scene_revision.saturating_add(1);
        let payload = self.last_payload.clone();
        self.sync(&payload)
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

    pub fn reveal_item(&mut self, item_id: &str) -> Result<ViewportSyncResult, String> {
        let asset_key = stable_asset_key(item_id);
        let rect = self
            .renderer
            .asset_rect(asset_key)
            .ok_or_else(|| "requested item is not present in the viewport scene".to_owned())?;
        self.controller
            .center_on(revealed_camera_center(self.controller.camera, rect, 24.0));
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
                let window = grid_page_window(self.controller.camera, total, page_size, max_pages);
                (window.offset, window.limit, total > window.limit)
            }
            LayoutMode::Canvas | LayoutMode::Compare | LayoutMode::Focus => {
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

    pub fn queue_preview(
        &mut self,
        asset_key: u128,
        lod: u16,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<Option<ViewportSyncResult>, String> {
        if !self.renderer.queue_preview(asset_key, lod, width, height, rgba)? {
            return Ok(None);
        }
        let payload = self.last_payload.clone();
        self.sync(&payload).map(Some)
    }

    pub fn reset_camera(&mut self) -> Result<ViewportSyncResult, String> {
        if self.last_payload.layout_mode == LayoutMode::Focus {
            let active = self
                .scene_item_ids
                .keys()
                .copied()
                .find(|asset_key| self.renderer.asset_rect(*asset_key).is_some());
            if let Some(asset_key) = active
                && let Some(rect) = self.renderer.asset_rect(asset_key)
            {
                self.controller.fit_world_rect(
                    viewport_engine::WorldRect {
                        min_x: rect[0],
                        min_y: rect[1],
                        max_x: rect[0] + rect[2],
                        max_y: rect[1] + rect[3],
                    },
                    48.0,
                );
            }
        } else if self.last_payload.layout_mode == LayoutMode::Compare {
            let asset_keys = self.fitted_compare_selection.clone();
            self.fit_asset_keys(&asset_keys, 32.0);
        } else {
            self.controller.reset(-3.0);
        }
        self.render_current()
    }

    pub fn replay_input(&mut self, batch: ViewportInputBatch) -> ViewportReplayResult {
        let applied_events = self.controller.apply_all(batch.events);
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
                self.surface.configure(&self.device, &self.config);
                match self.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(texture)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Ok(Some(texture)),
                    other => Err(format!("surface did not recover after reconfigure: {other:?}")),
                }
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
    if cfg!(windows) {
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

fn clear_color(theme: ThemeMode) -> wgpu::Color {
    match theme {
        ThemeMode::Dark => wgpu::Color {
            r: 17.0 / 255.0,
            g: 17.0 / 255.0,
            b: 16.0 / 255.0,
            a: 1.0,
        },
        ThemeMode::Light => wgpu::Color {
            r: 237.0 / 255.0,
            g: 237.0 / 255.0,
            b: 232.0 / 255.0,
            a: 1.0,
        },
    }
}

#[cfg(test)]
mod tests {
    use glam::{DVec2, Vec2};
    use viewport_engine::Camera;

    use atlas_app::{ThemeMode, ViewportRect, ViewportSyncPayload};
    use viewport_engine::LayoutMode;

    use super::{
        crop_interaction_metrics, crop_space_pointer, oriented_source_aspect, revealed_camera_center,
        viewport_overlay_rect,
    };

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
            instance_count: 3,
        });
        assert_eq!(rect.x, 360);
        assert_eq!(rect.y, 72);
        assert_eq!(rect.width, 1_440);
        assert_eq!(rect.height, 1_080);
    }
}
