//! Owns the native viewport layer and its content. Phase 1 draws the calibration pattern; the renderer of phase 3
//! replaces it behind the same two present modes (ADR 0035).

use serde::Serialize;
use ui_kit::{Bounds, Pixels, Window};
use viewport_surface::{
    CalibrationPattern, FrameRecord, LogicalRect, ReadbackReport, SurfaceError, ViewportSurface, analyse,
};

/// Frames kept for the autotest report; older ones are dropped.
const MAX_FRAMES: usize = 200_000;

/// One recorded frame with the phase it belongs to.
#[derive(Clone, Debug, Serialize)]
pub struct TaggedFrame {
    pub phase: &'static str,
    #[serde(flatten)]
    pub record: FrameRecord,
}

/// The layer and the pattern drawn into it.
struct Layer {
    surface: ViewportSurface,
    pattern: CalibrationPattern,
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
        }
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
                    self.layer = Some(Layer { surface, pattern });
                }
                Err(error) => {
                    tracing::warn!(%error, "viewport layer unavailable");
                    self.error = Some(error);
                }
            }
        }
        let rect = logical(bounds);
        let force = std::mem::take(&mut self.force);
        let Some(Layer { surface, pattern }) = self.layer.as_mut() else {
            return;
        };
        let record = surface.present_transactional(
            rect,
            window.scale_factor(),
            force,
            |device, queue, encoder, view, target| {
                pattern.draw(device, queue, encoder, view, target);
            },
        );
        self.push(record);
    }

    /// Engine-owned asynchronous present at the current geometry. Returns false when there is no layer.
    pub fn present_async(&mut self) -> bool {
        let Some(Layer { surface, pattern }) = self.layer.as_mut() else {
            return false;
        };
        let record = surface.present_async(|device, queue, encoder, view, target| {
            pattern.draw(device, queue, encoder, view, target);
        });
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

    /// Reads the presented drawable back, and renders the pattern offscreen as a reference.
    pub fn read_back(&mut self) {
        let Some(Layer { surface, pattern }) = self.layer.as_mut() else {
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
