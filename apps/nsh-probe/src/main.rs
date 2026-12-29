//! Infinite Viewer on Native Shell 0.8.1 (Rust-only, zero JS) + `viewer-controller` + WebGPU HDR (`wgpu 30`).
//!
//! Shares the exact same `viewer-controller`, `viewport-engine`, `viewport-renderer`, `viewport-surface`,
//! and isolated `infinite-viewer-decode-worker` process as `apps/viewer-gpui`.
//!
//! Features:
//! - Photo (Focus), continuous virtualized Grid, spatial Canvas, and Compare layouts (`viewport-engine::PhotoLayouts`)
//! - Native AppKit pointer gestures: drag pan, scroll wheel zoom/pan, trackpad pinch (`magnifyWithEvent:`), click & double-click
//! - Parallel HDR thumbnail decoding (`decode_thumbnail` + zstd `PreviewCache`) up to 4 concurrent tiles
//! - GPU gain maps (ISO 21496-1), WGSL luminance-preserving SDR `soft_clip`, crisp >200% zoom, HDR calibration pattern

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use media_transport::{Cancellation, ClientOptions, TransportError};
use nsh_core::file_dialog::{OpenDialog, OpenDialogKind};
use nsh_core::prelude::*;
use nsh_platform_macos as platform;
use platform::objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use platform::objc2_app_kit::{NSEvent, NSEventModifierFlags, NSView};
use platform::objc2_foundation::{NSPoint, NSRect, NSSize};
use serde_json::Value;
use viewer_controller::identity::Paths;
use viewer_controller::image_service::{ImageService, PreviewOptions};
use viewer_controller::photo_session::{NavigateCommand, PhotoSession};
use viewport_engine::{
    LayoutMode, LayoutPhoto, PHOTO_ZOOM_STEP_LOG2, PhotoLayouts, PhotoView, PhotoViewCommand,
};
use viewport_renderer::{ImagePass, ImageUploader, Limits, SceneTile, UploadedImage, prepare};
use viewport_surface::raw_window_handle::{
    AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use viewport_surface::{CalibrationPattern, LogicalRect, ViewportSurface};

const MAX_IN_FLIGHT_THUMBNAILS: usize = 4;
const THUMBNAIL_GPU_EDGE: u32 = 512;

static INITIAL_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
static SERVICES: OnceLock<SharedServices> = OnceLock::new();
static UI_HOOKS: OnceLock<Mutex<Option<UiSignals>>> = OnceLock::new();

#[derive(Clone, Copy)]
struct UiSignals {
    status: Signal<String>,
    zoom: Signal<String>,
    mode: Signal<String>,
}

fn ui_signals() -> Option<UiSignals> {
    UI_HOOKS.get().and_then(|m| m.lock().ok().and_then(|g| *g))
}

struct SharedServices {
    images: ImageService,
    session: Mutex<Option<PhotoSession>>,
    uploader: Mutex<Option<(ImageUploader, Limits, f32)>>,
}

impl SharedServices {
    fn new() -> Self {
        let paths = Paths::resolve(|k| std::env::var_os(k)).ok();
        let session_file = paths.as_ref().map(|p| p.data.join("nsh-decode-worker.session"));
        let mut images = ImageService::new(move |_| {
            let worker = resolve_worker_binary();
            let mut opts = ClientOptions::new(worker);
            opts.session_file = session_file.clone();
            Ok(opts)
        });
        if let Some(paths) = paths {
            images = images.with_previews(PreviewOptions::at(paths.previews));
        }
        Self {
            images,
            session: Mutex::new(None),
            uploader: Mutex::new(None),
        }
    }
}

fn services() -> &'static SharedServices {
    SERVICES.get_or_init(SharedServices::new)
}

fn resolve_worker_binary() -> PathBuf {
    let bin_name = format!("infinite-viewer-decode-worker{}", std::env::consts::EXE_SUFFIX);
    if let Ok(exe) = std::env::current_exe()
        && let Some(found) = exe
            .ancestors()
            .skip(1)
            .map(|dir| dir.join(&bin_name))
            .find(|p| p.is_file())
    {
        return found;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for profile in ["release-v2-fat", "release-v2-thin", "release", "debug"] {
        let candidate = root.join("target").join(profile).join(&bin_name);
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(bin_name)
}

fn mode_label(mode: LayoutMode) -> &'static str {
    match mode {
        LayoutMode::Focus => "Photo",
        LayoutMode::Grid => "Grille",
        LayoutMode::Canvas => "Canvas",
        LayoutMode::Compare => "Compare",
    }
}

struct Anchor(Retained<NSView>);

impl HasWindowHandle for Anchor {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = AppKitWindowHandle::new(NonNull::from(&*self.0).cast());
        // The main-thread anchor retains this live NSView for the duration of the borrow.
        Ok(unsafe { WindowHandle::borrow_raw(raw.into()) })
    }
}

impl HasDisplayHandle for Anchor {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}

fn event_local_point(view: &Host, event: &NSEvent) -> [f32; 2] {
    let win_pt: NSPoint = event.locationInWindow();
    let local: NSPoint = view.convertPoint_fromView(win_pt, None);
    let h = view.bounds().size.height;
    [local.x as f32, (h - local.y) as f32]
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "InfiniteViewerNshViewportHost"]
    struct Host;

    impl Host {
        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            render_viewport(true);
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn did_move(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
            render_viewport(true);
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let pt = event_local_point(self, event);
            let clicks = event.clickCount();
            handle_mouse_down(pt, clicks);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let pt = event_local_point(self, event);
            handle_mouse_dragged(pt);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            handle_mouse_up();
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let pt = event_local_point(self, event);
            let dx = event.scrollingDeltaX() as f32;
            let dy = event.scrollingDeltaY() as f32;
            let precise = event.hasPreciseScrollingDeltas();
            let mods = event.modifierFlags();
            let cmd_or_opt = mods.contains(NSEventModifierFlags::Command)
                || mods.contains(NSEventModifierFlags::Option);
            handle_scroll_wheel(pt, dx, dy, precise, cmd_or_opt);
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, event: &NSEvent) {
            let pt = event_local_point(self, event);
            let mag = event.magnification();
            handle_magnify(pt, mag);
        }
    }
);

struct ComponentView(Retained<Host>);

impl platform::NativeComponent for ComponentView {
    fn view(&self) -> Retained<NSView> {
        Retained::into_super(self.0.clone())
    }

    fn set_prop(&mut self, _: &str, _: Option<&Value>) {}
}

struct ThumbEntry {
    texture: UploadedImage,
    aspect: f64,
}

struct ViewportState {
    host: Retained<Host>,
    anchor: Anchor,
    surface: Option<ViewportSurface>,
    calibration: Option<CalibrationPattern>,
    image_pass: Option<ImagePass>,
    photo_view: PhotoView,
    layouts: PhotoLayouts,
    active_uploaded: Option<UploadedImage>,
    active_aspect: Option<f64>,
    entries: Vec<(usize, PathBuf)>,
    active_index: usize,
    thumbnails: HashMap<usize, ThumbEntry>,
    failed_thumbs: HashSet<usize>,
    in_flight_thumbs: HashMap<usize, Cancellation>,
    thumb_generation: u64,
    show_calibration: bool,
    has_image: bool,
}

impl ViewportState {
    fn sync_layout_items(&mut self) {
        let photos = self
            .entries
            .iter()
            .map(|(idx, _)| LayoutPhoto {
                index: *idx,
                aspect: self
                    .active_aspect
                    .filter(|_| *idx == self.active_index)
                    .or_else(|| self.thumbnails.get(idx).map(|t| t.aspect))
                    .unwrap_or(1.5),
            })
            .collect();
        self.layouts.items(photos, self.active_index, None);
    }

    fn build_scene_tiles(&self, scale: f32) -> Option<Vec<SceneTile>> {
        if !self.layouts.needs_scene() {
            return None;
        }
        let tiles = self
            .layouts
            .poses()
            .into_iter()
            .filter_map(|pose| {
                let index = usize::try_from(pose.key).ok()?;
                let texture = self
                    .active_uploaded
                    .as_ref()
                    .filter(|_| index == self.active_index)
                    .or_else(|| self.thumbnails.get(&index).map(|t| &t.texture))
                    .cloned();
                let r = pose.rect;
                Some(SceneTile {
                    texture,
                    rect: [
                        r.min_x as f32 * scale,
                        r.min_y as f32 * scale,
                        r.width() as f32 * scale,
                        r.height() as f32 * scale,
                    ],
                    opacity: pose.opacity,
                    active: pose.active,
                })
            })
            .collect();
        Some(tiles)
    }

    fn next_thumbnail_jobs(&mut self) -> Vec<(u64, usize, PathBuf, Cancellation)> {
        if !self.layouts.needs_scene() {
            return Vec::new();
        }
        let mut jobs = Vec::new();
        for pose in self.layouts.poses() {
            if self.in_flight_thumbs.len() >= MAX_IN_FLIGHT_THUMBNAILS {
                break;
            }
            let Ok(idx) = usize::try_from(pose.key) else {
                continue;
            };
            if idx == self.active_index && self.active_uploaded.is_some() {
                continue;
            }
            if self.thumbnails.contains_key(&idx)
                || self.failed_thumbs.contains(&idx)
                || self.in_flight_thumbs.contains_key(&idx)
            {
                continue;
            }
            if let Some((_, path)) = self.entries.iter().find(|(i, _)| *i == idx) {
                let cancel = Cancellation::default();
                self.in_flight_thumbs.insert(idx, cancel.clone());
                jobs.push((self.thumb_generation, idx, path.clone(), cancel));
            }
        }
        jobs
    }

    fn cancel_thumbnails(&mut self) {
        self.thumb_generation = self.thumb_generation.wrapping_add(1);
        for (_, c) in self.in_flight_thumbs.drain() {
            c.cancel();
        }
    }
}

thread_local! {
    static VIEWPORT: RefCell<Option<ViewportState>> = const { RefCell::new(None) };
}

fn ensure_gpu(state: &mut ViewportState) -> bool {
    if state.surface.is_some() {
        return true;
    }
    let Ok(surface) = ViewportSurface::create(&state.anchor) else {
        return false;
    };
    let calibration = CalibrationPattern::new(surface.device());
    let mut image_pass = ImagePass::new(surface.device(), surface.queue());
    image_pass.set_background([0.07, 0.07, 0.08]);
    let uploader = image_pass.uploader(surface.device(), surface.queue());
    let limits = Limits::of_device(surface.device());
    let headroom = surface.headroom().effective();
    if let Ok(mut slot) = services().uploader.lock() {
        *slot = Some((uploader, limits, headroom));
    }
    state.surface = Some(surface);
    state.calibration = Some(calibration);
    state.image_pass = Some(image_pass);
    true
}

fn pump_thumbnails() {
    let jobs = VIEWPORT.with(|slot| {
        slot.try_borrow_mut()
            .ok()
            .and_then(|mut g| g.as_mut().map(ViewportState::next_thumbnail_jobs))
            .unwrap_or_default()
    });
    for (generation, index, path, cancel) in jobs {
        std::thread::spawn(move || {
            let svc = services();
            let result = (|| -> Option<ThumbEntry> {
                let (uploader, _, headroom) = svc.uploader.lock().ok()?.clone()?;
                let image = svc.images.gallery_image(&path, &cancel).ok()?;
                let aspect = f64::from(image.width()) / f64::from(image.height()).max(1.0);
                let prepared = prepare(
                    &image,
                    headroom,
                    Limits {
                        max_pixels: u64::from(THUMBNAIL_GPU_EDGE).pow(2),
                        max_edge: THUMBNAIL_GPU_EDGE,
                    },
                )
                .ok()?;
                Some(ThumbEntry {
                    texture: uploader.upload(&prepared),
                    aspect,
                })
            })();
            let _ = run_on_main_thread(move || {
                VIEWPORT.with(|slot| {
                    if let Ok(mut guard) = slot.try_borrow_mut()
                        && let Some(state) = guard.as_mut()
                        && state.thumb_generation == generation
                    {
                        state.in_flight_thumbs.remove(&index);
                        if let Some(entry) = result {
                            state.thumbnails.insert(index, entry);
                            state.sync_layout_items();
                        } else {
                            state.failed_thumbs.insert(index);
                        }
                    }
                });
                render_viewport(false);
                pump_thumbnails();
            });
        });
    }
}

fn render_viewport(transactional: bool) {
    VIEWPORT.with(|slot| {
        let Ok(mut guard) = slot.try_borrow_mut() else {
            return;
        };
        let Some(state) = guard.as_mut() else { return };
        let Some(window) = state.host.window() else { return };
        let size = state.host.bounds().size;
        if size.width < 2.0 || size.height < 2.0 {
            return;
        }
        if !ensure_gpu(state) {
            return;
        }
        let scale = window.backingScaleFactor() as f32;
        let logical_size = [size.width as f32, size.height as f32];
        let rect = LogicalRect::new(0.0, 0.0, logical_size[0], logical_size[1]);
        let phys_w = (logical_size[0] * scale).round().max(1.0);
        let phys_h = (logical_size[1] * scale).round().max(1.0);
        state.photo_view.set_viewport([phys_w, phys_h], scale);
        state.layouts.geometry(logical_size, None);
        let tiles = state.build_scene_tiles(scale);
        if let Some(pass) = state.image_pass.as_mut() {
            pass.set_scene(tiles);
            pass.set_placement(state.photo_view.photo_rect_px());
        }
        let show_cal = state.show_calibration || (!state.has_image && !state.layouts.needs_scene());
        let Some(surface) = state.surface.as_mut() else {
            return;
        };
        let calibration = state.calibration.as_mut();
        let image_pass = state.image_pass.as_mut();
        let draw = |device: &viewport_surface::wgpu::Device,
                    queue: &viewport_surface::wgpu::Queue,
                    encoder: &mut viewport_surface::wgpu::CommandEncoder,
                    view: &viewport_surface::wgpu::TextureView,
                    target: viewport_surface::FrameTarget| {
            if show_cal {
                if let Some(cal) = calibration {
                    cal.draw(device, queue, encoder, view, target);
                }
            } else if let Some(pass) = image_pass {
                pass.draw(device, queue, encoder, view, target);
            }
        };
        if transactional {
            let _ = surface.present_transactional(rect, scale, true, draw);
        } else {
            let _ = surface.present_async(draw);
        }
    });
}

fn update_zoom_signal(zoom_text: String) {
    if let Some(ui) = ui_signals()
        && !zoom_text.is_empty()
    {
        ui.zoom.set(zoom_text);
    }
}

fn format_current_zoom(state: &ViewportState) -> String {
    if state.layouts.needs_scene() {
        format!("{} %", state.layouts.zoom_percent().round() as u32)
    } else if let Some(pct) = state.photo_view.zoom_percent() {
        format!("{} %", pct.round() as u32)
    } else {
        "ajusté".to_owned()
    }
}

fn handle_mouse_down(pt: [f32; 2], clicks: isize) {
    let mut open_selected: Option<(usize, PathBuf, bool)> = None;
    let mut zoom_text = String::new();
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            if state.layouts.needs_scene() {
                if let Some(hit) = state.layouts.hit(pt) {
                    if let Some((_, path)) = state.entries.iter().find(|(i, _)| *i == hit) {
                        open_selected = Some((hit, path.clone(), clicks >= 2));
                    }
                } else {
                    state
                        .layouts
                        .command(PhotoViewCommand::DragStart { position: pt });
                }
            } else if clicks >= 2 {
                let scale = state.host.window().map_or(1.0, |w| w.backingScaleFactor() as f32);
                let phys = [pt[0] * scale, pt[1] * scale];
                state
                    .photo_view
                    .apply(PhotoViewCommand::ToggleFit { anchor: Some(phys) });
                zoom_text = format_current_zoom(state);
            } else {
                let scale = state.host.window().map_or(1.0, |w| w.backingScaleFactor() as f32);
                let phys = [pt[0] * scale, pt[1] * scale];
                state
                    .photo_view
                    .apply(PhotoViewCommand::DragStart { position: phys });
            }
        }
    });
    if let Some((idx, path, into_focus)) = open_selected {
        if let Ok(mut guard) = services().session.lock()
            && let Some(session) = guard.as_mut()
        {
            let _ = session.select_index(idx);
        }
        VIEWPORT.with(|slot| {
            if let Ok(mut guard) = slot.try_borrow_mut()
                && let Some(state) = guard.as_mut()
            {
                state.active_index = idx;
                if into_focus {
                    state.layouts.switch(LayoutMode::Focus, true);
                }
                state.sync_layout_items();
            }
        });
        if into_focus && let Some(ui) = ui_signals() {
            ui.mode.set(mode_label(LayoutMode::Focus).to_owned());
        }
        if let Some(ui) = ui_signals() {
            open_and_decode(path, ui.status, ui.zoom, false);
        }
    }
    update_zoom_signal(zoom_text);
    render_viewport(false);
}

fn handle_mouse_dragged(pt: [f32; 2]) {
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            if state.layouts.needs_scene() {
                state.layouts.command(PhotoViewCommand::DragTo { position: pt });
            } else {
                let scale = state.host.window().map_or(1.0, |w| w.backingScaleFactor() as f32);
                let phys = [pt[0] * scale, pt[1] * scale];
                state
                    .photo_view
                    .apply(PhotoViewCommand::DragTo { position: phys });
            }
        }
    });
    render_viewport(false);
    pump_thumbnails();
}

fn handle_mouse_up() {
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            if state.layouts.needs_scene() {
                state.layouts.command(PhotoViewCommand::DragEnd);
            } else {
                state.photo_view.apply(PhotoViewCommand::DragEnd);
            }
        }
    });
}

fn handle_scroll_wheel(pt: [f32; 2], dx: f32, dy: f32, precise: bool, cmd_or_opt: bool) {
    let mut zoom_text = String::new();
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            if state.layouts.needs_scene() {
                if cmd_or_opt {
                    let delta_log2 = f64::from(dy) * if precise { 0.01 } else { 0.12 };
                    state.layouts.command(PhotoViewCommand::ZoomBy {
                        anchor: Some(pt),
                        delta_log2,
                    });
                } else {
                    let gain = if precise { 1.5 } else { 24.0 };
                    let delta = if state.layouts.mode() == LayoutMode::Grid {
                        [0.0, dy * gain]
                    } else {
                        [dx * gain, dy * gain]
                    };
                    state.layouts.command(PhotoViewCommand::PanBy { delta });
                }
                zoom_text = format_current_zoom(state);
            } else {
                let scale = state.host.window().map_or(1.0, |w| w.backingScaleFactor() as f32);
                let phys = [pt[0] * scale, pt[1] * scale];
                if precise && !cmd_or_opt {
                    state.photo_view.apply(PhotoViewCommand::PanBy {
                        delta: [dx * scale * 1.5, dy * scale * 1.5],
                    });
                } else {
                    let delta_log2 = f64::from(dy) * if precise { 0.01 } else { 0.15 };
                    state.photo_view.apply(PhotoViewCommand::ZoomBy {
                        anchor: Some(phys),
                        delta_log2,
                    });
                }
                zoom_text = format_current_zoom(state);
            }
        }
    });
    update_zoom_signal(zoom_text);
    render_viewport(false);
    pump_thumbnails();
}

fn handle_magnify(pt: [f32; 2], magnification: f64) {
    let mut zoom_text = String::new();
    let delta_log2 = magnification * 1.4;
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            if state.layouts.needs_scene() {
                state.layouts.command(PhotoViewCommand::ZoomBy {
                    anchor: Some(pt),
                    delta_log2,
                });
            } else {
                let scale = state.host.window().map_or(1.0, |w| w.backingScaleFactor() as f32);
                let phys = [pt[0] * scale, pt[1] * scale];
                state.photo_view.apply(PhotoViewCommand::ZoomBy {
                    anchor: Some(phys),
                    delta_log2,
                });
            }
            zoom_text = format_current_zoom(state);
        }
    });
    update_zoom_signal(zoom_text);
    render_viewport(false);
}

fn show_uploaded_on_main(uploaded: UploadedImage, size: (u32, u32), new_photo: bool) -> String {
    let mut zoom_text = String::new();
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
            && let Some(pass) = state.image_pass.as_mut()
        {
            if pass.show(uploaded.clone()) {
                state.active_uploaded = Some(uploaded);
                state.active_aspect = Some(f64::from(size.0) / f64::from(size.1).max(1.0));
                state.has_image = true;
                state.show_calibration = false;
                state.photo_view.set_photo(Some([size.0, size.1]), !new_photo);
                state.sync_layout_items();
                zoom_text = format_current_zoom(state);
            }
        }
    });
    render_viewport(false);
    zoom_text
}

fn sync_entries_on_main(entries: Vec<(usize, PathBuf)>, active_index: usize) {
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            if state.entries != entries {
                state.cancel_thumbnails();
                state.thumbnails.clear();
                state.failed_thumbs.clear();
                state.entries = entries;
            }
            state.active_index = active_index;
            state.sync_layout_items();
        }
    });
    render_viewport(false);
    pump_thumbnails();
}

fn switch_mode_on_main(mode: LayoutMode) -> String {
    let mut zoom_text = String::new();
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            state.layouts.switch(mode, true);
            state.sync_layout_items();
            zoom_text = format_current_zoom(state);
        }
    });
    render_viewport(false);
    pump_thumbnails();
    zoom_text
}

fn apply_camera_on_main(command: PhotoViewCommand) -> String {
    let mut zoom_text = String::new();
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            if state.layouts.needs_scene() {
                state.layouts.command(command);
            } else {
                state.photo_view.apply(command);
            }
            zoom_text = format_current_zoom(state);
        }
    });
    render_viewport(false);
    zoom_text
}

fn toggle_calibration_on_main() {
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            state.show_calibration = !state.show_calibration;
        }
    });
    render_viewport(false);
}

fn snapshot_session_entries() -> (Vec<(usize, PathBuf)>, usize) {
    services()
        .session
        .lock()
        .ok()
        .and_then(|guard| {
            let session = guard.as_ref()?;
            let mut entries = Vec::with_capacity(session.len());
            for i in 0..session.len() {
                if let Some(p) = session.path_at(i) {
                    entries.push((i, p));
                }
            }
            let active = session
                .position()
                .and_then(|p| usize::try_from(p.index.saturating_sub(1)).ok())
                .unwrap_or(0);
            Some((entries, active))
        })
        .unwrap_or_default()
}

fn open_and_decode(path: PathBuf, status: Signal<String>, _zoom: Signal<String>, new_session: bool) {
    let svc = services();
    let ticket = svc.images.begin();
    let name = viewer_controller::image_service::file_name(&path);
    status.set(format!("{name} · décodage…"));

    if new_session {
        if let Some(session) = PhotoSession::open(&path) {
            let list_path = path.clone();
            if let Ok(mut guard) = svc.session.lock() {
                *guard = Some(session);
            }
            let (initial_entries, initial_active) = snapshot_session_entries();
            let _ = run_on_main_thread(move || sync_entries_on_main(initial_entries, initial_active));
            spawn(async move {
                if let Ok(Ok(listed)) = blocking(move || PhotoSession::list(&list_path)).await {
                    if let Ok(mut guard) = services().session.lock()
                        && let Some(session) = guard.as_mut()
                    {
                        let _ = session.apply_listing(listed);
                    }
                    let (entries, active) = snapshot_session_entries();
                    let _ = run_on_main_thread(move || sync_entries_on_main(entries, active));
                }
            });
        }
    } else {
        let (entries, active) = snapshot_session_entries();
        let _ = run_on_main_thread(move || sync_entries_on_main(entries, active));
    }

    spawn(async move {
        let decode_path = path.clone();
        let decoded = blocking(move || {
            let svc = services();
            let info = svc.images.decode(ticket, &decode_path)?;
            let image = svc.images.current_image().ok_or_else(|| {
                viewer_controller::error::ViewerError::Undecodable(TransportError::Decode(
                    "image absente après décodage".to_owned(),
                ))
            })?;
            let (uploader, limits, headroom) =
                svc.uploader.lock().ok().and_then(|g| g.clone()).ok_or_else(|| {
                    viewer_controller::error::ViewerError::Undecodable(TransportError::Decode(
                        "surface GPU non initialisée".to_owned(),
                    ))
                })?;
            let prepared = prepare(&image, headroom, limits).map_err(|e| {
                viewer_controller::error::ViewerError::Undecodable(TransportError::Decode(e.to_string()))
            })?;
            let size = (prepared.width(), prepared.height());
            let uploaded = uploader.upload(&prepared);
            Ok::<_, viewer_controller::error::ViewerError>((info, uploaded, size))
        })
        .await;

        match decoded {
            Ok(Ok((info, uploaded, size))) => {
                let pos = services()
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().and_then(|s| s.position()))
                    .map(|p| format!(" · {} / {}", p.index, p.total))
                    .unwrap_or_default();
                let summary = format!(
                    "{} · {} · {}{}",
                    info.file_name,
                    info.dimensions(),
                    info.encoding(),
                    pos
                );
                status.set(summary);
                let _ = run_on_main_thread(move || {
                    let z = show_uploaded_on_main(uploaded, size, true);
                    update_zoom_signal(z);
                });
            }
            Ok(Err(err)) => {
                status.set(format!("Erreur : {err}"));
            }
            Err(err) => {
                status.set(format!("Erreur interne : {err}"));
            }
        }
    });
}

fn navigate(cmd: NavigateCommand, status: Signal<String>, zoom: Signal<String>) {
    let next_path = services()
        .session
        .lock()
        .ok()
        .and_then(|mut g| g.as_mut().and_then(|s| s.navigate(cmd)));
    if let Some(path) = next_path {
        open_and_decode(path, status, zoom, false);
    }
}

fn trigger_open_dialog(status: Signal<String>, zoom: Signal<String>) {
    spawn(async move {
        let mut dialog = OpenDialog::default();
        dialog.kind = OpenDialogKind::Files;
        dialog.title = Some("Ouvrir une photo HDR".to_owned());
        dialog.button_label = Some("Ouvrir".to_owned());
        if let Ok(Some(paths)) = pick_paths(dialog).await
            && let Some(first) = paths.into_iter().next()
        {
            open_and_decode(first, status, zoom, true);
        }
    });
}

fn select_layout_mode(mode: LayoutMode, mode_sig: Signal<String>) {
    mode_sig.set(mode_label(mode).to_owned());
    let _ = run_on_main_thread(move || {
        let z = switch_mode_on_main(mode);
        update_zoom_signal(z);
    });
}

fn toolbar_button(label: &'static str, on_click: impl Fn() + 'static) -> impl IntoElement {
    text(label)
        .label(label)
        .role(AccessibilityRole::Button)
        .focusable(true)
        .px(px(8.0))
        .py(px(4.0))
        .on_press(move |_: &PressEvent| on_click())
}

#[component]
fn InfiniteViewerNsh() -> impl IntoElement {
    let status = signal("Infinite Viewer · NSH 0.8.1 + WebGPU HDR · ⌘O ou déposer une photo".to_owned());
    let zoom = signal("ajusté".to_owned());
    let mode = signal("Photo".to_owned());

    let hooks = UI_HOOKS.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = hooks.lock() {
        *guard = Some(UiSignals { status, zoom, mode });
    }

    if let Some(Some(initial)) = INITIAL_PATH.get() {
        let initial = initial.clone();
        open_and_decode(initial, status, zoom, true);
    }

    on_key("cmd+o", move |_| trigger_open_dialog(status, zoom));
    on_key("left", move |_| navigate(NavigateCommand::Previous, status, zoom));
    on_key("right", move |_| navigate(NavigateCommand::Next, status, zoom));
    on_key("1", move |_| select_layout_mode(LayoutMode::Focus, mode));
    on_key("2", move |_| select_layout_mode(LayoutMode::Grid, mode));
    on_key("3", move |_| select_layout_mode(LayoutMode::Canvas, mode));
    on_key("4", move |_| select_layout_mode(LayoutMode::Compare, mode));
    on_key("escape", move |_| select_layout_mode(LayoutMode::Focus, mode));
    on_key("cmd+0", move |_| {
        let _ = run_on_main_thread(|| {
            let z = apply_camera_on_main(PhotoViewCommand::Fit);
            update_zoom_signal(z);
        });
    });
    on_key("cmd+1", move |_| {
        let _ = run_on_main_thread(|| {
            let z = apply_camera_on_main(PhotoViewCommand::ActualSize { anchor: None });
            update_zoom_signal(z);
        });
    });
    on_key("cmd+plus", move |_| {
        let _ = run_on_main_thread(|| {
            let z = apply_camera_on_main(PhotoViewCommand::ZoomBy {
                anchor: None,
                delta_log2: PHOTO_ZOOM_STEP_LOG2,
            });
            update_zoom_signal(z);
        });
    });
    on_key("cmd+minus", move |_| {
        let _ = run_on_main_thread(|| {
            let z = apply_camera_on_main(PhotoViewCommand::ZoomBy {
                anchor: None,
                delta_log2: -PHOTO_ZOOM_STEP_LOG2,
            });
            update_zoom_signal(z);
        });
    });

    view()
        .flex_1()
        .flex_col()
        .on_file_drop(move |drop: &FileDropEvent| {
            if let Some(uri) = drop.uris.first() {
                let raw = uri.strip_prefix("file://").unwrap_or(uri);
                open_and_decode(PathBuf::from(raw), status, zoom, true);
            }
        })
        .child(
            view()
                .flex_row()
                .gap(px(4.0))
                .px(px(10.0))
                .py(px(6.0))
                .child(toolbar_button("Ouvrir…", move || {
                    trigger_open_dialog(status, zoom)
                }))
                .child(toolbar_button("←", move || {
                    navigate(NavigateCommand::Previous, status, zoom);
                }))
                .child(toolbar_button("→", move || {
                    navigate(NavigateCommand::Next, status, zoom);
                }))
                .child(toolbar_button("Photo", move || {
                    select_layout_mode(LayoutMode::Focus, mode);
                }))
                .child(toolbar_button("Grille", move || {
                    select_layout_mode(LayoutMode::Grid, mode);
                }))
                .child(toolbar_button("Canvas", move || {
                    select_layout_mode(LayoutMode::Canvas, mode);
                }))
                .child(toolbar_button("Compare", move || {
                    select_layout_mode(LayoutMode::Compare, mode);
                }))
                .child(toolbar_button("Ajuster", || {
                    let _ = run_on_main_thread(|| {
                        let z = apply_camera_on_main(PhotoViewCommand::Fit);
                        update_zoom_signal(z);
                    });
                }))
                .child(toolbar_button("1:1", || {
                    let _ = run_on_main_thread(|| {
                        let z = apply_camera_on_main(PhotoViewCommand::ActualSize { anchor: None });
                        update_zoom_signal(z);
                    });
                }))
                .child(toolbar_button("Mire", || {
                    let _ = run_on_main_thread(toggle_calibration_on_main);
                })),
        )
        .child(nsh_core::element::native("viewer.viewport").flex_1())
        .child(
            view()
                .flex_row()
                .gap(px(10.0))
                .px(px(10.0))
                .py(px(4.0))
                .child(text(move || format!("[{}]", mode.get())))
                .child(text(move || status.get()))
                .child(text(move || format!("· {}", zoom.get()))),
        )
}

fn register_components(components: &platform::Components) {
    components.register(
        "viewer.viewport",
        Rc::new(|_ctx| {
            let mtm = MainThreadMarker::new().expect("NSH NativeComponent runs on main thread");
            let host: Retained<Host> = unsafe { msg_send![mtm.alloc::<Host>(), initWithFrame: NSRect::ZERO] };
            let anchor = Anchor(Retained::into_super(host.clone()));
            let mut layouts = PhotoLayouts::default();
            layouts.set_virtual_grid(true);
            VIEWPORT.with(|slot| {
                *slot.borrow_mut() = Some(ViewportState {
                    host: host.clone(),
                    anchor,
                    surface: None,
                    calibration: None,
                    image_pass: None,
                    photo_view: PhotoView::new(),
                    layouts,
                    active_uploaded: None,
                    active_aspect: None,
                    entries: Vec::new(),
                    active_index: 0,
                    thumbnails: HashMap::new(),
                    failed_thumbs: HashSet::new(),
                    in_flight_thumbs: HashMap::new(),
                    thumb_generation: 0,
                    show_calibration: false,
                    has_image: false,
                });
            });
            Box::new(ComponentView(host))
        }),
    );
}

/// Headless end-to-end verification (`--check-decode <path>`): decodes a real photo through
/// `viewer-controller::ImageService` (`infinite-viewer-decode-worker`), verifies both full decode
/// and fast thumbnail decode (`gallery_image`), and prepares it for `viewport-renderer`.
fn run_headless_check(path: &Path) -> ExitCode {
    let svc = services();
    let ticket = svc.images.begin();
    let info = match svc.images.decode(ticket, path) {
        Ok(info) => info,
        Err(err) => {
            eprintln!("FAIL decode: {err}");
            return ExitCode::FAILURE;
        }
    };
    let Some(image) = svc.images.current_image() else {
        eprintln!("FAIL: current_image missing after decode");
        return ExitCode::FAILURE;
    };
    let prepared = match prepare(
        &image,
        4.0,
        Limits {
            max_pixels: 64_000_000,
            max_edge: 16_384,
        },
    ) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("FAIL prepare: {err}");
            return ExitCode::FAILURE;
        }
    };
    let thumb = match svc.images.gallery_image(path, &Cancellation::default()) {
        Ok(t) => t,
        Err(err) => {
            eprintln!("FAIL gallery_image: {err}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "PASS nsh-0.8.1 + viewer-controller + viewport-renderer: {} ({}, {}, zero_copy={}, thumb={}x{})",
        info.file_name,
        info.dimensions(),
        info.encoding(),
        prepared.borrows_the_image(),
        thumb.width(),
        thumb.height(),
    );
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() >= 2 && args[0] == "--check-decode" {
        return run_headless_check(Path::new(&args[1]));
    }
    let initial = args.into_iter().last().map(PathBuf::from);
    let _ = INITIAL_PATH.set(initial);
    platform::set_components(register_components);
    let mut options = platform::AppOptions::default();
    options.app_id = "com.infiniteviewer.nsh".to_owned();
    options.title = "Infinite Viewer · NSH 0.8.1 + WebGPU HDR".to_owned();
    options.size = (1200, 780);
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<InfiniteViewerNsh>()),
        options,
    )
}
