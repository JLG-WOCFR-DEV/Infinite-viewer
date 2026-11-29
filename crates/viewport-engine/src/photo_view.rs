//! One photo in a viewport (v2, lot A4): fit, 100 %, zoom about a point and pan, on the engine's camera.
//!
//! World units are the photo's source pixels, with the origin at its top-left corner. The camera works in logical
//! viewport pixels; 100 % maps one source pixel to one physical pixel, whatever the display's scale.
//!
//! The view never loses the photo: the zoom stays between the fit and [`PHOTO_MAX_ZOOM_LOG2`] above 100 %, and the
//! photo keeps covering the viewport along each axis where it is large enough, and is centred along the others.
//!
//! A command can travel instead of jumping (M1, [`PhotoMotion::Travel`]): the camera then flies on the engine's
//! spring from what is on screen to the view the same command would give at once, and [`PhotoView::tick`]
//! advances it. Both ends are within the bounds; the bounds are not applied in between. Panning, dragging and
//! zooming by hand stop a flight where it is.

use glam::{DVec2, Vec2};

use crate::focus_inspect::{ActualSizeCap, actual_size_zoom, fit_camera_to_world_rect};
use crate::{Camera, ViewportController, WorldRect};

/// How far past 100 % the photo can be enlarged: three stops, 800 %.
pub const PHOTO_MAX_ZOOM_LOG2: f64 = 3.0;
/// The zoom change of one « Agrandir » or « Réduire » command: half a stop, so two steps double the size.
pub const PHOTO_ZOOM_STEP_LOG2: f64 = 0.5;

/// What the chrome asks of the view. Positions are in logical pixels from the viewport's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PhotoViewCommand {
    /// The whole photo, centred, never enlarged past 100 %. It then follows the viewport's size.
    Fit,
    /// 100 %, keeping the point under `anchor` where it is; about the viewport's centre without one.
    ActualSize {
        anchor: Option<[f32; 2]>,
    },
    /// 100 % from a fitted view, and back to the fit from anything else.
    ToggleFit {
        anchor: Option<[f32; 2]>,
    },
    /// Zooms by `delta_log2` stops, keeping the point under `anchor` where it is.
    ZoomBy {
        anchor: Option<[f32; 2]>,
        delta_log2: f64,
    },
    /// Moves the photo by `delta`, as a two-finger scroll does.
    PanBy {
        delta: [f32; 2],
    },
    DragStart {
        position: [f32; 2],
    },
    DragTo {
        position: [f32; 2],
    },
    DragEnd,
}

/// How a command reaches its view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PhotoMotion {
    /// At once: keyboard commands, direct manipulation, reduced motion. A flight in progress stops where it is.
    #[default]
    Instant,
    /// On the camera spring, for a command given with the pointer. Panning and dragging never travel.
    Travel,
}

/// The view of one photo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhotoView {
    controller: ViewportController,
    /// The photo's size in source pixels.
    photo: Option<[f64; 2]>,
    /// The view is the fit and follows the viewport's size. During a flight, it describes the destination.
    fitted: bool,
    /// Every command arrives at once, whatever it asks for.
    reduced_motion: bool,
}

impl Default for PhotoView {
    fn default() -> Self {
        Self::new()
    }
}

impl PhotoView {
    #[must_use]
    pub fn new() -> Self {
        Self {
            controller: ViewportController::default(),
            photo: None,
            fitted: true,
            reduced_motion: false,
        }
    }

    /// With reduced motion, commands asking to travel arrive at once, and a flight in progress lands.
    pub fn set_reduced_motion(&mut self, reduced_motion: bool) -> bool {
        self.reduced_motion = reduced_motion;
        let flying = self.controller.is_flying();
        if reduced_motion && flying {
            self.controller.land_flight();
            self.settle();
        }
        reduced_motion && flying
    }

    /// Advances a flight by `dt_seconds`. Answers whether the camera moved.
    pub fn tick(&mut self, dt_seconds: f32) -> bool {
        if !self.controller.is_flying() {
            return false;
        }
        let before = self.controller.camera;
        self.controller.tick(dt_seconds);
        if !self.controller.is_flying() {
            self.settle();
        }
        self.controller.camera != before
    }

    /// Whether the camera is flying to the view a command asked for.
    #[must_use]
    pub const fn is_flying(&self) -> bool {
        self.controller.is_flying()
    }

    /// Ends a flight on its destination at once.
    fn land(&mut self) {
        if self.controller.is_flying() {
            self.controller.land_flight();
            self.settle();
        }
    }

    /// The viewport's size in logical pixels and the display's scale. A fitted view is fitted again; any other
    /// keeps its centre and its zoom, within the bounds. Answers whether the view changed.
    pub fn set_viewport(&mut self, size_px: [f32; 2], dpi_scale: f32) -> bool {
        let before = self.controller.camera;
        let size = Vec2::new(size_px[0], size_px[1]);
        if before.viewport_px != size || (before.dpi_scale - dpi_scale).abs() > f32::EPSILON {
            // The destination was computed for the old size: a resize lands the flight first.
            self.land();
        }
        self.controller.camera.resize(size, dpi_scale);
        self.settle();
        self.controller.camera != before
    }

    /// The photo's size in source pixels, or `None` when there is nothing to show.
    ///
    /// With `keep_view`, the same picture arrives at another resolution (its preview, then the full image): what
    /// is on screen stays where it is. Otherwise the new photo is fitted. Answers whether the view changed.
    pub fn set_photo(&mut self, size: Option<[u32; 2]>, keep_view: bool) -> bool {
        // The other resolution of the same picture, or another photo: either way, the flight ends here.
        self.land();
        let before = (self.controller.camera, self.photo, self.fitted);
        let next = size
            .filter(|size| size[0] > 0 && size[1] > 0)
            .map(|size| [f64::from(size[0]), f64::from(size[1])]);
        match (self.photo, next) {
            (Some(previous), Some(next)) if keep_view && !self.fitted => {
                // Same place in the picture, same size on screen.
                let camera = &mut self.controller.camera;
                camera.world_center = DVec2::new(
                    camera.world_center.x / previous[0] * next[0],
                    camera.world_center.y / previous[1] * next[1],
                );
                camera.log2_zoom += (previous[0] / next[0]).log2();
            }
            _ => self.fitted = true,
        }
        self.photo = next;
        self.settle();
        (self.controller.camera, self.photo, self.fitted) != before
    }

    /// Applies `command` at once. Answers whether the view changed.
    pub fn apply(&mut self, command: PhotoViewCommand) -> bool {
        self.apply_with(command, PhotoMotion::Instant)
    }

    /// Applies `command`, travelling to its view when `motion` asks for it and the command is one that can
    /// travel (fit, 100 %, zoom steps). Answers whether the view changed or a flight started.
    pub fn apply_with(&mut self, command: PhotoViewCommand, motion: PhotoMotion) -> bool {
        let travels = matches!(
            command,
            PhotoViewCommand::Fit
                | PhotoViewCommand::ActualSize { .. }
                | PhotoViewCommand::ToggleFit { .. }
                | PhotoViewCommand::ZoomBy { .. }
        );
        if motion == PhotoMotion::Travel && travels && !self.reduced_motion {
            return self.travel(command);
        }
        // A command given at once (a key, the wheel, a drag) takes the photo where it is on screen.
        if self.controller.is_flying() {
            self.controller.cancel_camera_transition();
            self.settle();
        }
        self.apply_now(command)
    }

    /// Flies from what is on screen to the view `command` gives from the destination of the flight in progress,
    /// so that repeated steps add up.
    fn travel(&mut self, command: PhotoViewCommand) -> bool {
        let mut target = *self;
        target.land();
        if !target.apply_now(command) {
            return false;
        }
        self.fitted = target.fitted;
        self.controller.fly_to_camera(target.controller.camera);
        if !self.controller.is_flying() {
            self.settle();
        }
        true
    }

    fn apply_now(&mut self, command: PhotoViewCommand) -> bool {
        let Some(rect) = self.rect() else {
            return false;
        };
        let before = (self.controller.camera, self.fitted, self.controller.is_dragging());
        let centre = self.controller.camera.viewport_px * 0.5;
        let point = |anchor: Option<[f32; 2]>| anchor.map_or(centre, |[x, y]| Vec2::new(x, y));
        match command {
            PhotoViewCommand::Fit => self.fitted = true,
            PhotoViewCommand::ActualSize { anchor } => self.zoom_to_actual(rect, point(anchor)),
            PhotoViewCommand::ToggleFit { anchor } => {
                if self.fitted && self.fit_log2(rect) < self.actual_log2() {
                    self.zoom_to_actual(rect, point(anchor));
                } else {
                    self.fitted = true;
                }
            }
            PhotoViewCommand::ZoomBy { anchor, delta_log2 } => {
                if delta_log2.is_finite() {
                    let limits = self.limits(rect);
                    self.controller
                        .camera
                        .zoom_at_with_limits(point(anchor), delta_log2, limits);
                    self.fitted = false;
                }
            }
            PhotoViewCommand::PanBy { delta } => {
                self.controller
                    .camera
                    .pan_screen_delta(Vec2::new(delta[0], delta[1]));
                self.fitted = false;
            }
            PhotoViewCommand::DragStart { position } => {
                self.controller.pointer_down(Vec2::new(position[0], position[1]));
            }
            PhotoViewCommand::DragTo { position } => {
                if self.controller.is_dragging() {
                    // No inertia yet: the time step is zero, so the controller keeps no velocity.
                    self.controller
                        .pointer_move(Vec2::new(position[0], position[1]), 0.0);
                    self.fitted = false;
                }
            }
            PhotoViewCommand::DragEnd => self.controller.pointer_up(),
        }
        self.settle();
        // A pan the bounds refused leaves the fit as it was.
        if self.controller.camera == before.0 && before.1 {
            self.fitted = true;
        }
        (self.controller.camera, self.fitted, self.controller.is_dragging()) != before
    }

    /// The photo in physical pixels of the viewport: `[x, y, width, height]`, from the top-left corner. The
    /// origin is on a whole pixel, so that 100 % shows each source pixel on exactly one pixel.
    #[must_use]
    pub fn photo_rect_px(&self) -> Option<[f32; 4]> {
        let rect = self.rect()?;
        let camera = self.controller.camera;
        let scale = camera.dpi_scale;
        let top_left = camera.world_to_screen(DVec2::new(rect.min_x, rect.min_y)) * scale;
        let bottom_right = camera.world_to_screen(DVec2::new(rect.max_x, rect.max_y)) * scale;
        let size = bottom_right - top_left;
        Some([top_left.x.round(), top_left.y.round(), size.x, size.y])
    }

    /// Hit-tests the unlifted photo so that the hover animation cannot move it out from under the pointer.
    #[must_use]
    pub fn contains_point(&self, [x, y]: [f32; 2]) -> bool {
        self.photo_rect_px().is_some_and(|[left, top, width, height]| {
            let scale = self.controller.camera.dpi_scale;
            (left..left + width).contains(&(x * scale)) && (top..top + height).contains(&(y * scale))
        })
    }

    /// The zoom in percent: 100 shows one source pixel on one physical pixel.
    #[must_use]
    pub fn zoom_percent(&self) -> Option<f64> {
        self.photo?;
        let camera = self.controller.camera;
        Some(camera.zoom() * f64::from(camera.dpi_scale) * 100.0)
    }

    /// Whether the view is the fit, which follows the viewport's size.
    #[must_use]
    pub const fn is_fitted(&self) -> bool {
        self.fitted
    }

    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.controller.is_dragging()
    }

    #[must_use]
    pub const fn camera(&self) -> Camera {
        self.controller.camera
    }

    fn rect(&self) -> Option<WorldRect> {
        self.photo
            .map(|[width, height]| WorldRect::from_xywh(0.0, 0.0, width, height))
    }

    /// The zoom (log2, logical pixels per source pixel) that shows one source pixel on one physical pixel.
    fn actual_log2(&self) -> f64 {
        -f64::from(self.controller.camera.dpi_scale).log2()
    }

    /// The zoom of the fit: the whole photo, never past 100 %.
    fn fit_log2(&self, rect: WorldRect) -> f64 {
        let mut camera = self.controller.camera;
        let cap = ActualSizeCap {
            displayed_source_width: rect.width(),
            css_pixels: false,
        };
        fit_camera_to_world_rect(&mut camera, rect, 0.0, Some(cap));
        camera.log2_zoom
    }

    fn limits(&self, rect: WorldRect) -> [f64; 2] {
        let actual = self.actual_log2();
        [self.fit_log2(rect).min(actual), actual + PHOTO_MAX_ZOOM_LOG2]
    }

    fn zoom_to_actual(&mut self, rect: WorldRect, anchor: Vec2) {
        let camera = &mut self.controller.camera;
        let target = actual_size_zoom(rect.width(), rect.width(), camera.dpi_scale).log2() - camera.log2_zoom;
        let limits = [f64::MIN, f64::MAX];
        camera.zoom_at_with_limits(anchor, target, limits);
        self.fitted = false;
    }

    /// Brings the camera back within the bounds: the fit when fitted, otherwise the zoom limits and a centre
    /// that keeps the photo over the viewport.
    fn settle(&mut self) {
        let Some(rect) = self.rect() else {
            return;
        };
        if self.controller.is_flying() {
            // Both ends of a flight are within the bounds; the path between them is the spring's.
            return;
        }
        let limits = self.limits(rect);
        let camera = &mut self.controller.camera;
        if self.fitted {
            camera.log2_zoom = limits[0];
        } else {
            camera.log2_zoom = camera.log2_zoom.clamp(limits[0], limits[1]);
        }
        let half_view = DVec2::new(f64::from(camera.viewport_px.x), f64::from(camera.viewport_px.y)) * 0.5
            / camera.zoom();
        let centre = rect.center();
        let axis = |position: f64, centre: f64, half_photo: f64, half_view: f64| {
            let slack = half_photo - half_view;
            if slack <= 0.0 {
                centre
            } else {
                position.clamp(centre - slack, centre + slack)
            }
        };
        camera.world_center = DVec2::new(
            axis(camera.world_center.x, centre[0], rect.width() * 0.5, half_view.x),
            axis(camera.world_center.y, centre[1], rect.height() * 0.5, half_view.y),
        );
    }
}
