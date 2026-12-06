//! Owns the native viewport layer and its content, behind the two present modes of ADR 0035.
//!
//! The content is the calibration pattern of phase 1 until an image is opened, then the image (lot A3), drawn by
//! `viewport-renderer`. The host reads the pixels from the image service itself: they never pass through the
//! chrome. Preparing an image for the GPU is CPU work, so the host only describes it ([`ImageJob`]); the shell
//! runs it off the UI thread and hands the result back ([`ViewportHost::accept`]).
//!
//! The camera lives here too (lot A4), as `viewport-engine`'s [`PhotoView`]: the chrome sends it semantic commands
//! ([`ViewportHost::apply_view`]) and shows the zoom it reports. A command that changes the view presents a frame
//! at once, without waiting for GPUI's next paint.

mod gallery;
use gallery::Gallery;
use std::sync::Arc;
use std::time::Instant;
use viewport_engine::{LayoutMode, WorldRect};

use decoded_image::DecodedImage;
use serde::Serialize;
use ui_kit::{Bounds, Pixels, Window};
use viewport_engine::{PhotoEffects, PhotoMotion, PhotoView, PhotoViewCommand};
use viewport_renderer::{
    ImagePass, ImageUploader, Limits, PhotoSurface, RenderError, UploadedImage, prepare,
};
use viewport_surface::{
    CalibrationPattern, DrawFrame, FrameRecord, LogicalRect, ReadbackReport, SurfaceError, ViewportSurface,
    analyse,
};

use crate::catalog::group_digits;
use crate::image_service::{CurrentImage, ImageService, Ticket};

/// Frames kept for the autotest report; older ones are dropped.
const MAX_FRAMES: usize = 200_000;
/// View command timings kept for the latency report.
const MAX_COMMAND_TIMINGS: usize = 10_000;

/// One recorded frame with the phase it belongs to.
#[derive(Clone, Debug, Serialize)]
pub struct TaggedFrame {
    pub phase: &'static str,
    #[serde(flatten)]
    pub record: FrameRecord,
}

/// The layer and what is drawn into it.
struct Layer {
    surface: ViewportSurface,
    pattern: CalibrationPattern,
    images: ImagePass,
}

/// What the layer shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    /// The calibration pattern: nothing was opened yet, or the diagnostic command asked for it.
    Calibration,
    /// The image pass: an image over the background, or the background alone when there is nothing to show.
    Image,
}

/// What the layer shows when the image service has no image for the latest request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// Nothing was opened: the calibration pattern.
    Calibration,
    /// A request is running: what is shown stays until its first pixels arrive.
    Keep,
    /// The request failed with nothing to show: the background alone.
    Blank,
}

/// The image on the GPU.
struct Shown {
    request: Ticket,
    image: Arc<DecodedImage>,
    headroom: f32,
    /// A gain map was applied: the image is prepared again when the display headroom changes.
    follows_headroom: bool,
    /// Uploaded and decoded sizes, when the image was reduced to the texture budget.
    reduced: Option<((u32, u32), (u32, u32))>,
}

/// An image to prepare for the GPU and to upload, off the UI thread.
pub struct ImageJob {
    image: Arc<DecodedImage>,
    headroom: f32,
    limits: Limits,
    uploader: ImageUploader,
}

impl ImageJob {
    /// Applies the gain map, reduces to the texture budget and premultiplies, then uploads the texture and its
    /// mipmaps. **Blocks**: run it off the UI thread, then give the result to [`ViewportHost::accept`], which
    /// only swaps the texture in. What was made for the upload is freed here, before the image is shown.
    #[must_use]
    pub fn run(self) -> PreparedFrame {
        let uploaded = prepare(&self.image, self.headroom, self.limits).map(|prepared| Uploaded {
            texture: self.uploader.upload(&prepared),
            size: (prepared.width(), prepared.height()),
            follows_headroom: prepared.follows_headroom(),
            reduced_from: prepared.is_reduced().then(|| prepared.source_size()),
        });
        PreparedFrame {
            image: self.image,
            headroom: self.headroom,
            uploaded,
        }
    }
}

/// An image on the GPU, and what the host says of it.
struct Uploaded {
    texture: UploadedImage,
    size: (u32, u32),
    follows_headroom: bool,
    /// The decoded size, when the image was reduced to the texture budget.
    reduced_from: Option<(u32, u32)>,
}

/// The result of an [`ImageJob`].
pub struct PreparedFrame {
    image: Arc<DecodedImage>,
    headroom: f32,
    uploaded: Result<Uploaded, RenderError>,
}

/// Surface readback and the offscreen reference render.
#[derive(Clone, Debug, Serialize)]
pub struct Readback {
    pub surface: Option<ReadbackReport>,
    pub offscreen: Option<ReadbackReport>,
}

impl Default for ViewportHost {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ViewportHost {
    /// False in headless tests: no native layer is created.
    native: bool,
    layer: Option<Layer>,
    error: Option<SurfaceError>,
    bounds: Option<Bounds<Pixels>>,
    force: bool,
    frames: Vec<TaggedFrame>,
    /// Phase label of the recorded frames, for the autotest.
    pub phase: &'static str,
    /// GPUI paints of the viewport element.
    pub paints: u64,
    readback: Option<Readback>,
    /// Where the pixels come from. Without it, the layer shows the calibration pattern only.
    images: Option<ImageService>,
    content: Content,
    /// The diagnostic command shows the calibration pattern over whatever is open.
    calibration_forced: bool,
    shown: Option<Shown>,
    /// The image being prepared, and the headroom it is prepared for.
    preparing: Option<(Arc<DecodedImage>, f32)>,
    /// sRGB-encoded colour around the image.
    background: [f32; 3],
    /// The camera on the open photo.
    gallery: Gallery,
    view: PhotoView,
    effects: PhotoEffects,
    surface_style: PhotoSurface,
    pointer: Option<[f32; 2]>,
    /// The request and the image the camera frames.
    viewed: Option<(Ticket, Arc<DecodedImage>)>,
    /// Where the image on the GPU is drawn. While that image is not yet the one the camera frames, it stays
    /// where it was.
    placement: Option<[f32; 4]>,
    /// Milliseconds from a view command to the end of the present it caused.
    command_timings: Vec<f64>,
}

impl ViewportHost {
    #[must_use]
    pub fn new() -> Self {
        Self {
            native: true,
            layer: None,
            error: None,
            bounds: None,
            force: false,
            frames: Vec::new(),
            phase: "interactive",
            paints: 0,
            readback: None,
            images: None,
            content: Content::Calibration,
            calibration_forced: false,
            shown: None,
            preparing: None,
            background: [0.0; 3],
            gallery: Gallery::default(),
            view: PhotoView::new(),
            effects: PhotoEffects::default(),
            surface_style: PhotoSurface::default(),
            pointer: None,
            viewed: None,
            placement: None,
            command_timings: Vec::new(),
        }
    }

    /// Gives the host the service it reads pixels from.
    pub fn set_images(&mut self, images: ImageService) {
        self.images = Some(images);
    }

    /// The colour around the image, sRGB-encoded as the theme gives it.
    pub fn set_theme(&mut self, srgb: [f32; 3], focus: [f32; 3], dark: bool) {
        self.surface_style.focus_srgb = focus;
        self.surface_style.shadow_opacity = if dark { 0.55 } else { 0.16 };
        if self.background.map(f32::to_bits) != srgb.map(f32::to_bits) {
            self.background = srgb;
            if let Some(layer) = self.layer.as_mut() {
                layer.images.set_background(srgb);
            }
            self.force = true;
        }
    }

    /// Brings the layer in line with the image service's current image. Answers the preparation to run when the
    /// image or the display headroom changed; `fallback` says what to show when the service has no image.
    ///
    /// It needs the layer, for the device's limits and the display's headroom: before the first paint it answers
    /// `None`, and the caller asks again later.
    /// Whether an image is being prepared for the GPU: its frame has not been accepted yet.
    #[must_use]
    pub const fn is_preparing(&self) -> bool {
        self.preparing.is_some()
    }

    pub fn sync_image(&mut self, fallback: Fallback) -> Option<ImageJob> {
        let current = self.images.as_ref().and_then(ImageService::current);
        self.frame(current.as_ref(), fallback);
        let layer = self.layer.as_mut()?;
        let Some(image) = current.map(|current| current.image) else {
            let content = match fallback {
                Fallback::Keep => return None,
                Fallback::Calibration => Content::Calibration,
                Fallback::Blank => Content::Image,
            };
            self.preparing = None;
            if self.shown.take().is_some() || self.content != content {
                layer.images.clear_image();
                self.content = content;
                self.force = true;
            }
            return None;
        };
        let headroom = layer.surface.headroom().effective();
        let shown = self
            .shown
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(&shown.image, &image));
        let preparing = self
            .preparing
            .as_ref()
            .is_some_and(|(queued, _)| Arc::ptr_eq(queued, &image));
        if shown {
            self.preparing = None;
            if let Some(shown) = &mut self.shown {
                if shown.follows_headroom && (shown.headroom - headroom).abs() >= f32::EPSILON {
                    shown.headroom = headroom;
                    self.force = true;
                }
                if let Some((request, _)) = &self.viewed
                    && shown.request != *request
                {
                    shown.request = *request;
                    self.effects.reveal();
                    self.force = true;
                }
            }
            return None;
        }
        if preparing {
            return None;
        }
        self.preparing = Some((Arc::clone(&image), headroom));
        Some(ImageJob {
            image,
            headroom,
            limits: Limits::of_device(layer.surface.device()),
            uploader: layer
                .images
                .uploader(layer.surface.device(), layer.surface.queue()),
        })
    }

    /// Points the camera at the service's current image. The same request at another resolution (a preview, then
    /// its full image) keeps what is on screen where it is; another photo is fitted. It needs no layer.
    fn frame(&mut self, current: Option<&CurrentImage>, fallback: Fallback) {
        let Some(current) = current else {
            if fallback != Fallback::Keep {
                self.view.set_photo(None, false);
                self.viewed = None;
            }
            return;
        };
        let (same_request, same_image) = self.viewed.as_ref().map_or((false, false), |(request, image)| {
            (*request == current.request, Arc::ptr_eq(image, &current.image))
        });
        if !same_image || !same_request {
            let size = [current.image.width(), current.image.height()];
            self.view.set_photo(Some(size), same_request);
            self.viewed = Some((current.request, Arc::clone(&current.image)));
            self.refresh_gallery();
        }
    }

    /// Applies a view command, and presents the result at once when it moved the photo. Answers whether the view
    /// changed: its zoom, its place, or a drag starting or ending, which moves nothing yet.
    pub fn apply_view(&mut self, command: PhotoViewCommand) -> bool {
        self.apply_view_with(command, PhotoMotion::Instant)
    }

    /// [`Self::apply_view`], travelling to the new view on the camera spring when `motion` asks for it (M1). A
    /// flight presents nothing yet: [`Self::advance_view`] moves it, frame by frame.
    pub fn apply_view_with(&mut self, command: PhotoViewCommand, motion: PhotoMotion) -> bool {
        if self.layout_mode() != LayoutMode::Focus {
            let changed = self.gallery.layouts.command(command);
            if changed {
                self.present_async();
            }
            return changed;
        }
        let started = Instant::now();
        let framed = self.framed_photo();
        let before = self.view.photo_rect_px();
        if !self.view.apply_with(command, motion) {
            return false;
        }
        if (self.view.photo_rect_px() != before || self.framed_photo() != framed)
            && self.present_async()
            && self.command_timings.len() < MAX_COMMAND_TIMINGS
        {
            self.command_timings
                .push(started.elapsed().as_secs_f64() * 1000.0);
        }
        true
    }

    pub const fn set_pointer(&mut self, point: Option<[f32; 2]>) {
        self.pointer = point;
    }

    pub const fn set_photo_focus(&mut self, focused: bool) {
        if self.surface_style.focused != focused {
            self.surface_style.focused = focused;
            self.force = true;
        }
    }

    const fn framed_photo(&self) -> bool {
        self.view.is_fitted() && !self.view.is_flying() && !self.view.is_dragging()
    }

    fn hovered(&self) -> bool {
        self.framed_photo() && self.pointer.is_some_and(|point| self.view.contains_point(point))
    }

    /// The camera and photo effects share one present per tick.
    pub fn advance_view(&mut self, dt_seconds: f32) {
        let layout = self.gallery.layouts.tick(dt_seconds);
        let was_flying = self.view.is_flying();
        let camera = self.view.tick(dt_seconds);
        let hovered = self.hovered();
        let effects = self.shows_image() && !self.shows_calibration() && self.effects.moving(hovered);
        if effects {
            self.effects.tick(dt_seconds, hovered);
        }
        if layout || camera || (was_flying && !self.view.is_flying()) || effects {
            self.present_async();
        }
    }

    pub fn view_in_motion(&self) -> bool {
        self.gallery.layouts.moving()
            || self.view.is_flying()
            || (self.shows_image() && !self.shows_calibration() && self.effects.moving(self.hovered()))
    }

    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        if reduced_motion && self.gallery.layouts.moving() {
            self.gallery.layouts.settle();
            self.force = true;
        }
        let changed = self.surface_style.lift == reduced_motion;
        self.surface_style.lift = !reduced_motion;
        if self.view.set_reduced_motion(reduced_motion) || (changed && self.shows_image()) {
            self.present_async();
        }
    }

    /// Whether a drag of the photo is in progress.
    pub const fn is_dragging_view(&self) -> bool {
        self.view.is_dragging() || self.gallery.layouts.dragging()
    }

    /// The zoom for the status bar: `ajusté · 20 %`, `zoom 141 %`. `None` when no photo is open.
    #[must_use]
    pub fn zoom_label(&self) -> Option<String> {
        if self.layout_mode() != LayoutMode::Focus {
            return Some(format!("zoom {:.0} %", self.gallery.layouts.zoom_percent()));
        }
        let percent = self.view.zoom_percent()?;
        let percent = if percent < 10.0 {
            format!("{percent:.1}").replace('.', ",")
        } else {
            format!("{percent:.0}")
        };
        Some(if self.view.is_fitted() {
            format!("ajusté · {percent} %")
        } else {
            format!("zoom {percent} %")
        })
    }

    /// The zoom in percent of source pixels, for the autotest report.
    #[must_use]
    pub fn zoom_percent(&self) -> Option<f64> {
        self.view.zoom_percent()
    }

    /// Milliseconds from each view command to the end of the present it caused, in the order they ran.
    #[must_use]
    pub fn command_timings(&self) -> &[f64] {
        &self.command_timings
    }

    /// Where the image on the GPU is drawn. The camera decides once that image is the one it frames; until then
    /// (the next photo is still being prepared) the image stays where it was.
    fn place(&mut self) -> Option<[f32; 4]> {
        let framed = match (&self.shown, &self.viewed) {
            (Some(shown), Some((_, viewed))) => Arc::ptr_eq(&shown.image, viewed),
            _ => false,
        };
        if framed {
            self.placement = self.view.photo_rect_px();
        } else if self.shown.is_none() {
            self.placement = None;
        }
        self.placement
    }

    fn layout_geometry(&mut self) {
        let camera = self.view.camera();
        let scale = f64::from(camera.dpi_scale);
        let rect = self
            .view
            .photo_rect_px()
            .filter(|_| {
                self.viewed
                    .as_ref()
                    .is_some_and(|(t, _)| Some(*t) == self.gallery.ticket)
            })
            .map(|r| {
                let [x, y, w, h] = r.map(|v| f64::from(v) / scale);
                WorldRect::from_xywh(x, y, w, h)
            });
        self.gallery.layouts.geometry(camera.viewport_px.to_array(), rect);
    }

    fn update_image_pass(&mut self) {
        self.layout_geometry();
        let correct = self
            .shown_request()
            .is_some_and(|ticket| Some(ticket) == self.gallery.ticket);
        if correct && !self.gallery.layouts.needs_scene() {
            self.gallery.focus_pending = false;
        }
        let scale = self.view.camera().dpi_scale;
        let placement = self.place();
        let mut style = self.surface_style;
        style.scale = if self.framed_photo() {
            self.view.camera().dpi_scale
        } else {
            0.0
        };
        style.hover = self.effects.hover;
        if let Some(layer) = &mut self.layer {
            let full = if correct {
                layer.images.current_texture()
            } else {
                None
            };
            let tiles = self.gallery.tiles(full.as_ref(), scale);
            if tiles.is_some() {
                style.scale = scale;
            }
            layer.images.set_scene(tiles);
            layer.images.set_placement(placement);
            layer.images.set_surface(style, self.effects.opacity);
        }
    }

    /// Shows an image an [`ImageJob`] uploaded: the texture is swapped in, nothing is copied on the UI thread. A
    /// result that a later request superseded is dropped. Answers whether the layer must be repainted.
    pub fn accept(&mut self, frame: PreparedFrame) -> bool {
        let wanted = self.preparing.as_ref().is_some_and(|(image, headroom)| {
            Arc::ptr_eq(image, &frame.image) && (headroom - frame.headroom).abs() < f32::EPSILON
        });
        let Some((request, _)) = self
            .viewed
            .as_ref()
            .filter(|(_, viewed)| Arc::ptr_eq(viewed, &frame.image))
        else {
            return false;
        };
        let Some(layer) = self.layer.as_mut().filter(|_| wanted) else {
            return false;
        };
        self.preparing = None;
        match frame.uploaded {
            Ok(uploaded) => {
                if !layer.images.show(uploaded.texture) {
                    // The layer was made again while the image was uploaded: the next sync uploads it for this one.
                    tracing::warn!(target: "viewport", "the image was uploaded for another layer");
                    return false;
                }
                tracing::info!(
                    target: "viewport",
                    width = uploaded.size.0,
                    height = uploaded.size.1,
                    reduced = uploaded.reduced_from.is_some(),
                    headroom = frame.headroom,
                    "image uploaded"
                );
                if self.shown.as_ref().is_none_or(|shown| shown.request != *request) {
                    self.effects.reveal();
                }
                self.shown = Some(Shown {
                    request: *request,
                    image: frame.image,
                    headroom: frame.headroom,
                    follows_headroom: uploaded.follows_headroom,
                    reduced: uploaded.reduced_from.map(|source| (uploaded.size, source)),
                });
            }
            Err(error) => {
                tracing::warn!(target: "viewport", %error, "the image cannot be prepared for the GPU");
                layer.images.clear_image();
                self.shown = None;
            }
        }
        self.content = Content::Image;
        self.force = true;
        true
    }

    /// Whether an image is on the GPU.
    pub const fn shows_image(&self) -> bool {
        self.shown.is_some()
    }

    /// The request whose pixels are on the GPU: its preview or its full image.
    #[must_use]
    pub fn shown_request(&self) -> Option<Ticket> {
        let shown = self.shown.as_ref()?;
        self.viewed
            .as_ref()
            .filter(|(_, image)| Arc::ptr_eq(image, &shown.image))
            .map(|(request, _)| *request)
    }

    /// Says that the image is shown reduced, for the status bar: `affichée à 8 000 × 5 333 px`. `None` when the
    /// image is shown whole or nothing is shown.
    #[must_use]
    pub fn reduction_note(&self) -> Option<String> {
        let ((width, height), _) = self.shown.as_ref()?.reduced?;
        Some(format!(
            "affichée réduite à {} × {} px",
            group_digits(u64::from(width)),
            group_digits(u64::from(height))
        ))
    }

    /// Shows or hides the calibration pattern over whatever is open (diagnostic command).
    pub const fn toggle_calibration(&mut self) {
        self.calibration_forced = !self.calibration_forced;
        self.force = true;
    }

    /// Whether the layer draws the calibration pattern.
    pub const fn shows_calibration(&self) -> bool {
        self.calibration_forced
            || matches!(self.content, Content::Calibration) && !self.gallery.layouts.needs_scene()
    }

    /// Whether the host drives a native layer (false in headless tests).
    pub const fn is_native(&self) -> bool {
        self.native
    }

    /// Whether the native layer was tried and refused (an X11 session, a compositor or driver failure). The
    /// viewport then paints an opaque background, so the chrome never sits over a transparent hole.
    pub const fn is_unavailable(&self) -> bool {
        self.native && self.error.is_some()
    }

    /// A host whose layer was refused, for headless tests of that fallback.
    #[must_use]
    pub fn unavailable(error: SurfaceError) -> Self {
        let mut host = Self::new();
        host.error = Some(error);
        host
    }

    /// A host that never creates the native layer, for headless UI tests.
    #[must_use]
    pub fn headless() -> Self {
        let mut host = Self::new();
        host.native = false;
        host
    }

    /// Called from GPUI's paint of the viewport element: creates the layer on first use, then presents
    /// transactionally when the geometry changed or a repaint was requested.
    ///
    /// Answers whether the camera's view changed with the viewport's size: the chrome rendered its zoom before
    /// this paint, so it must render again.
    pub fn paint(&mut self, bounds: Bounds<Pixels>, window: &Window) -> bool {
        if self.pointer.is_some() {
            let position = window.mouse_position();
            self.pointer = bounds.contains(&position).then(|| {
                [
                    f32::from(position.x - bounds.origin.x),
                    f32::from(position.y - bounds.origin.y),
                ]
            });
        }
        self.bounds = Some(bounds);
        self.paints += 1;
        let view_changed = self.view.set_viewport(
            [f32::from(bounds.size.width), f32::from(bounds.size.height)],
            window.scale_factor(),
        );
        self.layout_geometry();
        if !self.native {
            return view_changed;
        }
        if self.layer.is_none() && self.error.is_none() {
            match ViewportSurface::create(window) {
                Ok(surface) => {
                    let pattern = CalibrationPattern::new(surface.device());
                    let mut images = ImagePass::new(surface.device(), surface.queue());
                    images.set_background(self.background);
                    self.layer = Some(Layer {
                        surface,
                        pattern,
                        images,
                    });
                }
                Err(error) => {
                    tracing::warn!(%error, "viewport layer unavailable");
                    self.error = Some(error);
                }
            }
        }
        let rect = logical(bounds);
        let force = std::mem::take(&mut self.force);
        let calibration = self.shows_calibration();
        self.update_image_pass();
        let Some(layer) = self.layer.as_mut() else {
            return view_changed;
        };
        let record = layer.surface.present_transactional(
            rect,
            window.scale_factor(),
            force,
            content(&mut layer.pattern, &mut layer.images, calibration),
        );
        self.push(record);
        view_changed
    }

    /// Engine-owned asynchronous present at the current geometry. Returns false when there is no layer.
    pub fn present_async(&mut self) -> bool {
        let calibration = self.shows_calibration();
        self.update_image_pass();
        let Some(layer) = self.layer.as_mut() else {
            return false;
        };
        let record = layer
            .surface
            .present_async(content(&mut layer.pattern, &mut layer.images, calibration));
        self.push(record);
        true
    }

    fn push(&mut self, record: FrameRecord) {
        if self.frames.len() < MAX_FRAMES {
            self.frames.push(TaggedFrame {
                phase: self.phase,
                record,
            });
        }
    }

    /// Requests a transactional repaint on the next GPUI frame.
    pub const fn request_repaint(&mut self) {
        self.force = true;
    }

    /// Polls the display headroom and failed presents. Returns true when the viewport must be repainted.
    pub fn poll(&mut self) -> bool {
        self.layer
            .as_mut()
            .is_some_and(|layer| layer.surface.refresh_headroom() || layer.surface.needs_retry())
    }

    pub fn animating(&self) -> bool {
        self.layer.as_ref().is_some_and(|layer| layer.pattern.animate)
    }

    pub const fn set_animating(&mut self, on: bool) {
        if let Some(layer) = self.layer.as_mut() {
            layer.pattern.animate = on;
        }
    }

    /// Reads the presented drawable back, and renders the pattern offscreen as a reference. The readback always
    /// draws the calibration pattern, whatever the layer shows: its bands are what the report measures.
    pub fn read_back(&mut self) {
        let Some(Layer { surface, pattern, .. }) = self.layer.as_mut() else {
            return;
        };
        let surface_report = surface
            .present_and_read_back(|device, queue, encoder, view, target| {
                pattern.draw(device, queue, encoder, view, target);
            })
            .map(|snapshot| analyse(&snapshot, "surface texture (before present)"));
        let (width, height) = surface.geometry().map_or((1024, 768), |(rect, scale)| {
            (rect.device_size(scale)[0], rect.device_size(scale)[1])
        });
        let offscreen = pattern
            .render_offscreen(
                surface.device(),
                surface.queue(),
                width,
                height,
                surface.headroom().effective(),
            )
            .map_err(|error| tracing::warn!(%error, "offscreen readback failed"))
            .ok()
            .map(|snapshot| analyse(&snapshot, "offscreen Rgba16Float (linear extended sRGB)"));
        self.readback = Some(Readback {
            surface: surface_report,
            offscreen,
        });
    }

    pub const fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds
    }

    pub fn surface(&self) -> Option<&ViewportSurface> {
        self.layer.as_ref().map(|layer| &layer.surface)
    }

    #[cfg(feature = "autotest")]
    pub const fn error(&self) -> Option<&SurfaceError> {
        self.error.as_ref()
    }

    pub fn frames(&self) -> &[TaggedFrame] {
        &self.frames
    }

    pub const fn readback(&self) -> Option<&Readback> {
        self.readback.as_ref()
    }

    /// One-line status for the toolbar.
    pub fn status(&self) -> String {
        match (self.surface(), &self.error) {
            (Some(surface), _) => {
                let headroom = surface.headroom();
                format!(
                    "{} · {} · headroom {} (potential {}, reference {})",
                    surface.report().format,
                    surface.report().color_space,
                    format_optional(headroom.tone_map_headroom),
                    format_optional(headroom.potential),
                    format_optional(headroom.reference),
                )
            }
            (None, Some(error)) => format!("viewport layer unavailable: {error}"),
            (None, None) => "viewport layer starting".to_owned(),
        }
    }
}

/// The draw of one frame: the calibration pattern, or the image pass.
fn content<'a>(
    pattern: &'a mut CalibrationPattern,
    images: &'a mut ImagePass,
    calibration: bool,
) -> impl DrawFrame + 'a {
    move |device, queue, encoder, view, target| {
        if calibration {
            pattern.draw(device, queue, encoder, view, target);
        } else {
            images.draw(device, queue, encoder, view, target);
        }
    }
}

/// GPUI bounds as a viewport-surface rectangle.
#[must_use]
pub fn logical(bounds: Bounds<Pixels>) -> LogicalRect {
    LogicalRect::new(
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    )
}

fn format_optional(value: Option<f32>) -> String {
    value.map_or_else(|| "n/a".to_owned(), |value| format!("{value:.2}"))
}
