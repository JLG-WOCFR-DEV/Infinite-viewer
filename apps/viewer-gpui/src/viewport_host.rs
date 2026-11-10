//! Owns the native viewport layer and its content, behind the two present modes of ADR 0035.
//!
//! The content is the calibration pattern of phase 1 until an image is opened, then the image (lot A3), drawn by
//! `viewport-renderer`. The host reads the pixels from the image service itself: they never pass through the
//! chrome. Preparing an image for the GPU is CPU work, so the host only describes it ([`ImageJob`]); the shell
//! runs it off the UI thread and hands the result back ([`ViewportHost::accept`]).

use std::sync::Arc;

use decoded_image::DecodedImage;
use serde::Serialize;
use ui_kit::{Bounds, Pixels, Window};
use viewport_renderer::{ImagePass, Limits, PreparedImage, RenderError, prepare};
use viewport_surface::{
    CalibrationPattern, DrawFrame, FrameRecord, LogicalRect, ReadbackReport, SurfaceError, ViewportSurface,
    analyse,
};

use crate::catalog::group_digits;
use crate::image_service::ImageService;

/// Frames kept for the autotest report; older ones are dropped.
const MAX_FRAMES: usize = 200_000;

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
    image: Arc<DecodedImage>,
    headroom: f32,
    /// A gain map was applied: the image is prepared again when the display headroom changes.
    follows_headroom: bool,
    /// Uploaded and decoded sizes, when the image was reduced to the texture budget.
    reduced: Option<((u32, u32), (u32, u32))>,
}

/// An image to prepare for the GPU, off the UI thread.
pub struct ImageJob {
    image: Arc<DecodedImage>,
    headroom: f32,
    limits: Limits,
}

impl ImageJob {
    /// Applies the gain map, reduces to the texture budget and premultiplies. **Blocks**: run it off the UI
    /// thread, then give the result to [`ViewportHost::accept`].
    #[must_use]
    pub fn run(self) -> PreparedFrame {
        let prepared = prepare(&self.image, self.headroom, self.limits);
        PreparedFrame {
            image: self.image,
            headroom: self.headroom,
            prepared,
        }
    }
}

/// The result of an [`ImageJob`].
pub struct PreparedFrame {
    image: Arc<DecodedImage>,
    headroom: f32,
    prepared: Result<PreparedImage, RenderError>,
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
}

impl ViewportHost {
    #[must_use]
    pub const fn new() -> Self {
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
        }
    }

    /// Gives the host the service it reads pixels from.
    pub fn set_images(&mut self, images: ImageService) {
        self.images = Some(images);
    }

    /// The colour around the image, sRGB-encoded as the theme gives it.
    pub fn set_background(&mut self, srgb: [f32; 3]) {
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
    pub fn sync_image(&mut self, fallback: Fallback) -> Option<ImageJob> {
        let layer = self.layer.as_mut()?;
        let Some(image) = self.images.as_ref().and_then(ImageService::current_image) else {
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
        let same = |other: &Arc<DecodedImage>, prepared_for: f32, follows: bool| {
            Arc::ptr_eq(other, &image) && (!follows || (prepared_for - headroom).abs() < f32::EPSILON)
        };
        let shown = self
            .shown
            .as_ref()
            .is_some_and(|shown| same(&shown.image, shown.headroom, shown.follows_headroom));
        let preparing = self
            .preparing
            .as_ref()
            .is_some_and(|(image, headroom)| same(image, *headroom, true));
        if shown || preparing {
            return None;
        }
        self.preparing = Some((Arc::clone(&image), headroom));
        Some(ImageJob {
            image,
            headroom,
            limits: Limits::of_device(layer.surface.device()),
        })
    }

    /// Uploads a prepared image and shows it. A result that a later request superseded is dropped. Answers
    /// whether the layer must be repainted.
    pub fn accept(&mut self, frame: PreparedFrame) -> bool {
        let wanted = self.preparing.as_ref().is_some_and(|(image, headroom)| {
            Arc::ptr_eq(image, &frame.image) && (headroom - frame.headroom).abs() < f32::EPSILON
        });
        let Some(layer) = self.layer.as_mut().filter(|_| wanted) else {
            return false;
        };
        self.preparing = None;
        match frame.prepared {
            Ok(prepared) => {
                layer
                    .images
                    .set_image(layer.surface.device(), layer.surface.queue(), &prepared);
                tracing::info!(
                    target: "viewport",
                    width = prepared.width(),
                    height = prepared.height(),
                    reduced = prepared.is_reduced(),
                    headroom = frame.headroom,
                    "image uploaded"
                );
                self.shown = Some(Shown {
                    image: frame.image,
                    headroom: frame.headroom,
                    follows_headroom: prepared.follows_headroom(),
                    reduced: prepared
                        .is_reduced()
                        .then(|| ((prepared.width(), prepared.height()), prepared.source_size())),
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
        self.calibration_forced || matches!(self.content, Content::Calibration)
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
    pub const fn headless() -> Self {
        let mut host = Self::new();
        host.native = false;
        host
    }

    /// Called from GPUI's paint of the viewport element: creates the layer on first use, then presents
    /// transactionally when the geometry changed or a repaint was requested.
    pub fn paint(&mut self, bounds: Bounds<Pixels>, window: &Window) {
        self.bounds = Some(bounds);
        self.paints += 1;
        if !self.native {
            return;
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
        let Some(layer) = self.layer.as_mut() else {
            return;
        };
        let record = layer.surface.present_transactional(
            rect,
            window.scale_factor(),
            force,
            content(&mut layer.pattern, &mut layer.images, calibration),
        );
        self.push(record);
    }

    /// Engine-owned asynchronous present at the current geometry. Returns false when there is no layer.
    pub fn present_async(&mut self) -> bool {
        let calibration = self.shows_calibration();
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
