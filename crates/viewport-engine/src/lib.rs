#[cfg(feature = "spatial-canvas")]
mod canvas_index;
#[cfg(feature = "spatial-canvas")]
pub use canvas_index::{CanvasIndex, CanvasWindow};
mod photo_color;
pub use photo_color::{
    adjust_photo_linear, linear_channel_to_srgb, photo_color_uniform, srgb_channel_to_linear,
    valid_photo_color,
};
mod animation;
mod canvas_pack;
mod compare_detail;
mod focus_inspect;
mod gallery_motion;
mod grid;
mod grid_view;
mod motion;
mod photo_effects;
mod photo_inspection;
mod photo_layouts;
mod photo_view;
pub use photo_layouts::{CanvasPlacement, CanvasPlacements, LAYOUT_PAGE_SIZE, LayoutPhoto, PhotoLayouts};
mod scene;

pub use animation::{AnimationTimeline, PlaybackSpeed};

pub use canvas_pack::{
    CANVAS_FLOW_ROW_WIDTH, CANVAS_GAP, CANVAS_TARGET_HEIGHT, CanvasLayoutInput, CanvasPackedItem,
    canvas_display_size, canvas_gaps_satisfied, layout_canvas_items, pack_canvas_flow, resolve_canvas_drop,
    resolve_canvas_neighborhood,
};
pub use compare_detail::{
    COMPARE_DETAIL_MAX_SCALE, COMPARE_DETAIL_MIN_SCALE, CompareDetail, compare_displayed_crop,
    compare_pan_image_delta, pan_compare_detail, zoom_compare_detail,
};
pub use focus_inspect::{
    ActualSizeCap, FOCUS_FIT_MARGIN_PX, FOCUS_TRANSITION_SECONDS, FocusFitPolicy, FocusInspectAction,
    FocusInspectKind, actual_size_zoom, camera_follows_inspect, displayed_source_pixels, ease_out_cubic,
    fill_camera_to_world_rect, fit_camera_to_world_rect, focus_fit_display_lod,
    focus_inspect_after_navigation, inspect_action_log2_zoom, keep_view_camera, keep_view_source_scale,
    resolve_focus_inspect, zoom_camera_to_actual_size, zoom_camera_to_actual_size_at,
    zoom_camera_to_actual_size_with_dpi,
};
pub use gallery_motion::{
    GALLERY_DENSITY_SETTLE_SECONDS, GALLERY_FOCUS_SECONDS, GALLERY_REFLOW_SECONDS, GalleryMotion,
    GalleryPose, gallery_focus_destination,
};
pub use grid::{GridAnchor, GridDirection, GridLayout, GridNavigation, GridOptions, GridRow};
pub use grid_view::{GridIdentityAnchor, GridView};
pub use motion::{CameraFlight, DEFAULT_CAMERA_SPRING_FREQUENCY};
pub use photo_effects::PhotoEffects;
pub use photo_inspection::photo_source_uv;
pub use photo_view::{PHOTO_MAX_ZOOM_LOG2, PHOTO_ZOOM_STEP_LOG2, PhotoMotion, PhotoView, PhotoViewCommand};
pub use scene::{SceneNode, SpatialHash, WorldRect};

mod selection_resize;
pub use selection_resize::SelectionResize;
mod selection_marquee;
pub use selection_marquee::SelectionMarquee;

use glam::{DVec2, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum LayoutMode {
    Grid,
    Canvas,
    Compare,
    Focus,
}

pub const COMPARE_MAX_ITEMS: usize = 6;

const COMPARE_CELL_WIDTH: f32 = 720.0;
const COMPARE_CELL_HEIGHT: f32 = 640.0;
const COMPARE_MAX_WIDTH: f32 = 672.0;
const COMPARE_MAX_HEIGHT: f32 = 592.0;

/// Returns a centered, aspect-preserving rectangle for one item in a bounded
/// 2–6 image comparison board.
///
/// The renderer applies crop and orientation before passing the effective aspect ratio.
#[must_use]
pub fn compare_layout_rect(index: usize, item_count: usize, aspect_ratio: f32) -> [f32; 4] {
    let item_count = item_count.clamp(1, COMPARE_MAX_ITEMS);
    let index = index.min(item_count - 1);
    let columns = compare_columns(item_count);
    let rows = item_count.div_ceil(columns);
    let row = index / columns;
    let column = index % columns;
    let items_in_row = (item_count - row * columns).min(columns);
    let column_count = comparison_coordinate(columns);
    let row_count = comparison_coordinate(rows);
    let column_position = comparison_coordinate(column);
    let row_position = comparison_coordinate(row);
    let missing_column_count = comparison_coordinate(columns - items_in_row);
    let board_width = column_count * COMPARE_CELL_WIDTH;
    let board_height = row_count * COMPARE_CELL_HEIGHT;
    let row_offset = missing_column_count * (COMPARE_CELL_WIDTH * 0.5);
    let aspect_ratio = aspect_ratio.clamp(0.1, 10.0);
    let (width, height) = if aspect_ratio >= COMPARE_MAX_WIDTH / COMPARE_MAX_HEIGHT {
        (COMPARE_MAX_WIDTH, COMPARE_MAX_WIDTH / aspect_ratio)
    } else {
        (COMPARE_MAX_HEIGHT * aspect_ratio, COMPARE_MAX_HEIGHT)
    };
    let board_origin_x = (-board_width).mul_add(0.5, row_offset);
    let board_origin_y = -board_height * 0.5;
    let cell_x = column_position.mul_add(COMPARE_CELL_WIDTH, board_origin_x);
    let cell_y = row_position.mul_add(COMPARE_CELL_HEIGHT, board_origin_y);
    [
        (COMPARE_CELL_WIDTH - width).mul_add(0.5, cell_x),
        (COMPARE_CELL_HEIGHT - height).mul_add(0.5, cell_y),
        width,
        height,
    ]
}

#[must_use]
pub fn compare_layout_bounds(item_count: usize) -> WorldRect {
    let item_count = item_count.clamp(1, COMPARE_MAX_ITEMS);
    let columns = compare_columns(item_count);
    let rows = item_count.div_ceil(columns);
    WorldRect::from_center_size(
        [0.0, 0.0],
        [
            f64::from(comparison_coordinate(columns)) * f64::from(COMPARE_CELL_WIDTH),
            f64::from(comparison_coordinate(rows)) * f64::from(COMPARE_CELL_HEIGHT),
        ],
    )
}

const fn compare_columns(item_count: usize) -> usize {
    match item_count {
        1 => 1,
        2 | 4 => 2,
        _ => 3,
    }
}

const fn comparison_coordinate(value: usize) -> f32 {
    match value {
        0 => 0.0,
        1 => 1.0,
        2 => 2.0,
        3 => 3.0,
        4 => 4.0,
        5 => 5.0,
        _ => 6.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub world_center: DVec2,
    pub log2_zoom: f64,
    pub viewport_px: Vec2,
    pub dpi_scale: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            world_center: DVec2::ZERO,
            log2_zoom: 0.0,
            viewport_px: Vec2::new(1.0, 1.0),
            dpi_scale: 1.0,
        }
    }
}

impl Camera {
    #[must_use]
    pub fn zoom(self) -> f64 {
        self.log2_zoom.exp2()
    }

    pub fn resize(&mut self, viewport_px: Vec2, dpi_scale: f32) {
        self.viewport_px = viewport_px.max(Vec2::ONE);
        self.dpi_scale = dpi_scale.max(0.25);
    }

    #[must_use]
    pub fn world_bounds(self) -> WorldRect {
        let zoom = self.zoom();
        WorldRect::from_center_size(
            self.world_center.to_array(),
            [
                f64::from(self.viewport_px.x) / zoom,
                f64::from(self.viewport_px.y) / zoom,
            ],
        )
    }

    #[must_use]
    pub fn overscan_world_bounds(self, scale: f64) -> WorldRect {
        let scale = scale.max(1.0);
        let bounds = self.world_bounds();
        WorldRect::from_center_size(
            self.world_center.to_array(),
            [
                (bounds.max_x - bounds.min_x) * scale,
                (bounds.max_y - bounds.min_y) * scale,
            ],
        )
    }

    pub fn pan_screen_delta(&mut self, delta_px: Vec2) {
        let delta_world = DVec2::new(f64::from(delta_px.x), f64::from(delta_px.y)) / self.zoom();
        self.world_center -= delta_world;
    }

    #[must_use]
    pub fn screen_to_world(self, screen_px: Vec2) -> DVec2 {
        let local = screen_px - self.viewport_px * 0.5;
        self.world_center + DVec2::new(f64::from(local.x), f64::from(local.y)) / self.zoom()
    }

    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "viewport pixels are stored as f32"
    )]
    pub fn world_to_screen(self, world: DVec2) -> Vec2 {
        let local = (world - self.world_center) * self.zoom();
        Vec2::new(local.x as f32, local.y as f32) + self.viewport_px * 0.5
    }

    pub fn zoom_at(&mut self, anchor_px: Vec2, delta_log2: f64) {
        self.zoom_at_with_limits(anchor_px, delta_log2, [-8.0, 8.0]);
    }
    pub fn zoom_at_with_limits(&mut self, anchor_px: Vec2, delta_log2: f64, limits: [f64; 2]) {
        let before = self.screen_to_world(anchor_px);
        self.log2_zoom = (self.log2_zoom + delta_log2).clamp(limits[0], limits[1]);
        let after = self.screen_to_world(anchor_px);
        self.world_center += before - after;
    }

    pub fn zoom_to_actual_size(&mut self, rect: WorldRect, displayed_source_width: f64) {
        focus_inspect::zoom_camera_to_actual_size(self, rect, displayed_source_width);
    }

    pub fn fit_world_rect(&mut self, rect: WorldRect, margin_px: f32) {
        self.fit_world_rect_with_limits(rect, margin_px, [-8.0, 8.0]);
    }
    pub fn fit_world_rect_with_limits(&mut self, rect: WorldRect, margin_px: f32, limits: [f64; 2]) {
        let width = (rect.max_x - rect.min_x).max(1.0);
        let height = (rect.max_y - rect.min_y).max(1.0);
        let margin = margin_px.max(0.0) * 2.0;
        let available_width = f64::from((self.viewport_px.x - margin).max(1.0));
        let available_height = f64::from((self.viewport_px.y - margin).max(1.0));
        let zoom = (available_width / width)
            .min(available_height / height)
            .clamp(limits[0].exp2(), limits[1].exp2());

        self.world_center = DVec2::new(
            f64::midpoint(rect.min_x, rect.max_x),
            f64::midpoint(rect.min_y, rect.max_y),
        );
        self.log2_zoom = zoom.log2();
    }
}

/// Frame-coalesced input expressed in logical viewport pixels.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ViewportInputEvent {
    PointerDown { x: f32, y: f32 },
    PointerMove { x: f32, y: f32, dt_ms: f32 },
    PointerUp,
    ScrollPan { delta_x: f32, delta_y: f32 },
    Zoom { x: f32, y: f32, delta_log2: f64 },
    Tick { dt_ms: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct DragState {
    position_px: Vec2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum CameraPath {
    WorldLinear,
    ScreenAnchor,
}
#[derive(Debug, Clone, Copy, PartialEq)]
struct CameraTransition {
    path: CameraPath,
    from_center: DVec2,
    from_log2_zoom: f64,
    to_center: DVec2,
    to_log2_zoom: f64,
    elapsed: f32,
    duration: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportController {
    pub camera: Camera,
    drag: Option<DragState>,
    velocity_px_per_second: Vec2,
    friction_per_second: f32,
    transition: Option<CameraTransition>,
    /// A spring flight ([`ViewportController::fly_to_camera`]); never set together with `transition`.
    flight: Option<CameraFlight>,
    zoom_limits: [f64; 2],
}

impl Default for ViewportController {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            drag: None,
            velocity_px_per_second: Vec2::ZERO,
            friction_per_second: 8.5,
            transition: None,
            flight: None,
            zoom_limits: [-8.0, 8.0],
        }
    }
}

impl ViewportController {
    pub fn set_zoom_limits(&mut self, limits: [f64; 2]) -> bool {
        if !limits.into_iter().all(f64::is_finite)
            || limits[0] < -32.0
            || limits[1] > 32.0
            || limits[0] >= limits[1]
        {
            return false;
        }
        self.zoom_limits = limits;
        self.camera.log2_zoom = self.camera.log2_zoom.clamp(limits[0], limits[1]);
        self.cancel_camera_transition();
        true
    }

    #[must_use]
    pub fn with_initial_zoom(log2_zoom: f64) -> Self {
        let mut controller = Self::default();
        controller.camera.log2_zoom = log2_zoom.clamp(controller.zoom_limits[0], controller.zoom_limits[1]);
        controller
    }

    pub fn apply(&mut self, event: ViewportInputEvent) {
        match event {
            ViewportInputEvent::PointerDown { x, y } => {
                self.cancel_camera_transition();
                self.pointer_down(Vec2::new(x, y));
            }
            ViewportInputEvent::PointerMove { x, y, dt_ms } => {
                self.pointer_move(Vec2::new(x, y), milliseconds(dt_ms));
            }
            ViewportInputEvent::PointerUp => self.pointer_up(),
            ViewportInputEvent::ScrollPan { delta_x, delta_y } => {
                self.cancel_camera_transition();
                self.camera.pan_screen_delta(Vec2::new(delta_x, delta_y));
                self.velocity_px_per_second = Vec2::ZERO;
            }
            ViewportInputEvent::Zoom { x, y, delta_log2 } => {
                self.cancel_camera_transition();
                self.camera
                    .zoom_at_with_limits(Vec2::new(x, y), delta_log2, self.zoom_limits);
                self.velocity_px_per_second = Vec2::ZERO;
            }
            ViewportInputEvent::Tick { dt_ms } => self.tick(milliseconds(dt_ms)),
        }
    }

    pub fn apply_all(&mut self, events: impl IntoIterator<Item = ViewportInputEvent>) -> usize {
        let mut applied = 0;
        for event in events {
            self.apply(event);
            applied += 1;
        }
        applied
    }

    pub const fn pointer_down(&mut self, position_px: Vec2) {
        self.drag = Some(DragState { position_px });
        self.velocity_px_per_second = Vec2::ZERO;
    }

    pub fn pointer_move(&mut self, position_px: Vec2, dt_seconds: f32) {
        let Some(previous) = self.drag else {
            return;
        };

        let delta = position_px - previous.position_px;
        self.camera.pan_screen_delta(delta);
        if dt_seconds > f32::EPSILON {
            let instantaneous_velocity = delta / dt_seconds;
            self.velocity_px_per_second = self.velocity_px_per_second.lerp(instantaneous_velocity, 0.35);
        }
        self.drag = Some(DragState { position_px });
    }

    pub const fn pointer_up(&mut self) {
        self.drag = None;
    }

    pub fn tick(&mut self, dt_seconds: f32) {
        if dt_seconds <= 0.0 {
            return;
        }
        if self.tick_flight(dt_seconds) || self.tick_camera_transition(dt_seconds) {
            return;
        }
        if self.drag.is_some() {
            return;
        }

        if self.velocity_px_per_second.length_squared() < 0.25 {
            self.velocity_px_per_second = Vec2::ZERO;
            return;
        }

        self.camera
            .pan_screen_delta(self.velocity_px_per_second * dt_seconds);
        let decay = (-self.friction_per_second * dt_seconds).exp();
        self.velocity_px_per_second *= decay;
    }

    pub const fn reset(&mut self, log2_zoom: f64) {
        self.camera.world_center = DVec2::ZERO;
        self.camera.log2_zoom = log2_zoom.clamp(self.zoom_limits[0], self.zoom_limits[1]);
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        self.transition = None;
        self.flight = None;
    }

    pub const fn center_on(&mut self, world_center: DVec2) {
        self.camera.world_center = world_center;
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        self.transition = None;
        self.flight = None;
    }

    pub const fn set_camera(&mut self, camera: Camera) {
        self.camera = camera;
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        self.transition = None;
        self.flight = None;
    }

    /// Stop an active drag or inertial movement without changing the camera.
    /// Native viewport tools use this when they temporarily take ownership of
    /// pointer input, for example while manipulating a crop rectangle.
    pub const fn cancel_motion(&mut self) {
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
    }
    #[must_use]
    pub const fn is_dragging(self) -> bool {
        self.drag.is_some()
    }

    pub fn fit_world_rect(&mut self, rect: WorldRect, margin_px: f32) {
        self.cancel_camera_transition();
        self.camera
            .fit_world_rect_with_limits(rect, margin_px, self.zoom_limits);
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
    }

    pub fn animate_fit_world_rect(&mut self, rect: WorldRect, margin_px: f32, duration_seconds: f32) {
        self.animate_fit_world_rect_capped(rect, margin_px, None, duration_seconds);
    }
    /// Fit spatial content while keeping a screen-space anchor visible during large zoom changes.
    pub fn animate_spatial_fit(&mut self, rect: WorldRect, margin_px: f32, duration_seconds: f32) {
        self.animate_fit_world_rect(rect, margin_px, duration_seconds);
        if let Some(transition) = &mut self.transition {
            transition.path = CameraPath::ScreenAnchor;
        }
    }

    /// Animated fit that stops at 100 % when `cap` describes the source pixels.
    pub fn animate_fit_world_rect_capped(
        &mut self,
        rect: WorldRect,
        margin_px: f32,
        cap: Option<focus_inspect::ActualSizeCap>,
        duration_seconds: f32,
    ) {
        let mut target = self.camera;
        if cap.is_none() {
            target.fit_world_rect_with_limits(rect, margin_px, self.zoom_limits);
        } else {
            focus_inspect::fit_camera_to_world_rect(&mut target, rect, margin_px, cap);
        }
        self.animate_to_camera(target, duration_seconds);
    }

    pub fn animate_fill_world_rect(&mut self, rect: WorldRect, duration_seconds: f32) {
        let mut target = self.camera;
        focus_inspect::fill_camera_to_world_rect(&mut target, rect);
        self.animate_to_camera(target, duration_seconds);
    }

    pub fn animate_actual_size(
        &mut self,
        rect: WorldRect,
        displayed_source_width: f64,
        duration_seconds: f32,
    ) {
        self.animate_actual_size_with_dpi(
            rect,
            displayed_source_width,
            self.camera.dpi_scale,
            duration_seconds,
        );
    }

    pub fn animate_actual_size_with_dpi(
        &mut self,
        rect: WorldRect,
        displayed_source_width: f64,
        dpi_scale: f32,
        duration_seconds: f32,
    ) {
        let mut target = self.camera;
        focus_inspect::zoom_camera_to_actual_size_with_dpi(
            &mut target,
            rect,
            displayed_source_width,
            dpi_scale,
        );
        self.animate_to_camera(target, duration_seconds);
    }

    /// Animated 100 % that keeps the detail under `anchor_px` in place (double-click inspect).
    pub fn animate_actual_size_at(
        &mut self,
        rect: WorldRect,
        displayed_source_width: f64,
        dpi_scale: f32,
        anchor_px: Vec2,
        duration_seconds: f32,
    ) {
        let mut target = self.camera;
        focus_inspect::zoom_camera_to_actual_size_at(
            &mut target,
            rect,
            displayed_source_width,
            dpi_scale,
            anchor_px,
        );
        self.animate_to_camera(target, duration_seconds);
    }

    pub fn animate_to_camera(&mut self, target: Camera, duration_seconds: f32) {
        self.apply_displayed_camera();
        self.flight = None;
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        if duration_seconds <= 0.0 {
            self.camera.world_center = target.world_center;
            self.camera.log2_zoom = target.log2_zoom.clamp(self.zoom_limits[0], self.zoom_limits[1]);
            self.transition = None;
            return;
        }
        self.transition = Some(CameraTransition {
            path: CameraPath::WorldLinear,
            from_center: self.camera.world_center,
            from_log2_zoom: self.camera.log2_zoom,
            to_center: target.world_center,
            to_log2_zoom: target.log2_zoom.clamp(self.zoom_limits[0], self.zoom_limits[1]),
            elapsed: 0.0,
            duration: duration_seconds,
        });
    }

    /// Stops a timed transition or a spring flight where it is.
    pub fn cancel_camera_transition(&mut self) {
        self.apply_displayed_camera();
        self.transition = None;
        self.flight = None;
    }

    /// Travels to `target`'s centre and zoom on an interruptible, critically damped spring (M1).
    ///
    /// The flight starts from the displayed camera; a timed transition in progress is replaced by it. Asking for
    /// the destination of the flight in progress changes nothing, and another destination bends the flight
    /// without losing its speed. Any direct manipulation stops it where it is.
    pub fn fly_to_camera(&mut self, target: Camera) {
        self.apply_displayed_camera();
        self.transition = None;
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        let to = (
            target.world_center,
            target.log2_zoom.clamp(self.zoom_limits[0], self.zoom_limits[1]),
        );
        let from = (self.camera.world_center, self.camera.log2_zoom);
        let next = match self.flight {
            Some(current) if current.targets(to.0, to.1) => return,
            Some(current) => current.retarget(from, to),
            None => CameraFlight::new(from, to, DEFAULT_CAMERA_SPRING_FREQUENCY),
        };
        if next.is_trivial(self.camera.zoom()) {
            self.flight = None;
            (self.camera.world_center, self.camera.log2_zoom) = to;
        } else {
            self.flight = Some(next);
        }
    }

    /// Ends a spring flight on its destination at once.
    pub const fn land_flight(&mut self) {
        if let Some(flight) = self.flight.take() {
            (self.camera.world_center, self.camera.log2_zoom) = flight.target();
        }
    }

    /// Whether a spring flight is in progress.
    #[must_use]
    pub const fn is_flying(self) -> bool {
        self.flight.is_some()
    }

    /// The camera a spring flight lands on, or `None` without one.
    #[must_use]
    pub fn flight_target(self) -> Option<Camera> {
        self.flight.map(|flight| {
            let mut camera = self.camera;
            (camera.world_center, camera.log2_zoom) = flight.target();
            camera
        })
    }

    #[must_use]
    pub fn transition_progress(self) -> Option<f32> {
        let transition = self.transition?;
        Some((transition.elapsed / transition.duration.max(f32::EPSILON)).clamp(0.0, 1.0))
    }

    #[must_use]
    pub fn is_animating(self) -> bool {
        self.transition.is_some()
            || self.flight.is_some()
            || (self.drag.is_none() && self.velocity_px_per_second.length_squared() >= 0.25)
    }

    fn apply_displayed_camera(&mut self) {
        let Some(progress) = self.transition_progress() else {
            return;
        };
        let Some(transition) = self.transition else {
            return;
        };
        let eased = f64::from(focus_inspect::ease_out_cubic(progress));
        self.camera.log2_zoom = (transition.to_log2_zoom - transition.from_log2_zoom)
            .mul_add(eased, transition.from_log2_zoom)
            .clamp(self.zoom_limits[0], self.zoom_limits[1]);
        self.camera.world_center = match transition.path {
            CameraPath::WorldLinear => transition.from_center.lerp(transition.to_center, eased),
            CameraPath::ScreenAnchor if transition.to_log2_zoom <= transition.from_log2_zoom => {
                transition.from_center
                    + (transition.to_center - transition.from_center)
                        * (eased * (transition.to_log2_zoom - self.camera.log2_zoom).exp2())
            }
            CameraPath::ScreenAnchor => {
                transition.to_center
                    - (transition.to_center - transition.from_center)
                        * ((1.0 - eased) * (transition.from_log2_zoom - self.camera.log2_zoom).exp2())
            }
        };
    }

    fn tick_flight(&mut self, dt_seconds: f32) -> bool {
        let Some(mut flight) = self.flight else {
            return false;
        };
        let landed = flight.step(f64::from(dt_seconds));
        (self.camera.world_center, self.camera.log2_zoom) = flight.sample();
        self.flight = (!landed).then_some(flight);
        true
    }

    fn tick_camera_transition(&mut self, dt_seconds: f32) -> bool {
        let Some(mut transition) = self.transition else {
            return false;
        };
        transition.elapsed = (transition.elapsed + dt_seconds).min(transition.duration);
        self.transition = Some(transition);
        self.apply_displayed_camera();
        if transition.elapsed >= transition.duration {
            self.camera.world_center = transition.to_center;
            self.camera.log2_zoom = transition.to_log2_zoom;
            self.transition = None;
        }
        true
    }

    #[must_use]
    pub const fn velocity_px_per_second(self) -> Vec2 {
        self.velocity_px_per_second
    }
}

fn milliseconds(value: f32) -> f32 {
    value.max(0.0) / 1_000.0
}

#[cfg(test)]
mod tests {
    use glam::Vec2;

    use super::{
        COMPARE_MAX_ITEMS, Camera, ViewportController, ViewportInputEvent, compare_layout_bounds,
        compare_layout_rect,
    };

    #[test]
    fn compare_layout_keeps_two_to_six_items_centered_and_non_overlapping() {
        for item_count in 2..=COMPARE_MAX_ITEMS {
            let bounds = compare_layout_bounds(item_count);
            let aspects = [0.55, 1.0, 1.45, 1.9, 2.35, 2.8];
            let rects = (0..item_count)
                .map(|index| compare_layout_rect(index, item_count, aspects[index]))
                .collect::<Vec<_>>();

            for (index, rect) in rects.iter().enumerate() {
                assert!(rect.iter().all(|value| value.is_finite()));
                assert!(f64::from(rect[0]) >= bounds.min_x);
                assert!(f64::from(rect[1]) >= bounds.min_y);
                assert!(f64::from(rect[0] + rect[2]) <= bounds.max_x);
                assert!(f64::from(rect[1] + rect[3]) <= bounds.max_y);
                for other in rects.iter().skip(index + 1) {
                    let overlaps_x = rect[0] < other[0] + other[2] && rect[0] + rect[2] > other[0];
                    let overlaps_y = rect[1] < other[1] + other[3] && rect[1] + rect[3] > other[1];
                    assert!(!(overlaps_x && overlaps_y));
                }
            }
        }
    }

    #[test]
    fn compare_layout_centers_an_incomplete_last_row() {
        let fourth = compare_layout_rect(3, 5, 1.0);
        let fifth = compare_layout_rect(4, 5, 1.0);
        let fourth_center = fourth[2].mul_add(0.5, fourth[0]);
        let fifth_center = fifth[2].mul_add(0.5, fifth[0]);
        let pair_center = f32::midpoint(fourth_center, fifth_center);
        assert!(pair_center.abs() < 1.0e-5);
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "these bounds are exact results of binary scaling and form a regression contract"
    )]
    fn camera_world_bounds_follow_zoom_and_viewport() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 2.0);
        camera.log2_zoom = 1.0;
        camera.world_center = glam::DVec2::new(250.0, 100.0);

        let bounds = camera.world_bounds();
        assert_eq!(bounds.min_x, 0.0);
        assert_eq!(bounds.max_x, 500.0);
        assert_eq!(bounds.min_y, -100.0);
        assert_eq!(bounds.max_y, 300.0);

        let overscan = camera.overscan_world_bounds(1.5);
        assert_eq!(overscan.min_x, -125.0);
        assert_eq!(overscan.max_x, 625.0);
        assert_eq!(overscan.min_y, -200.0);
        assert_eq!(overscan.max_y, 400.0);
    }

    #[test]
    fn camera_fits_a_world_rect_with_logical_margin() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_200.0, 800.0), 2.0);
        camera.fit_world_rect(
            super::WorldRect {
                min_x: -500.0,
                min_y: -250.0,
                max_x: 500.0,
                max_y: 250.0,
            },
            40.0,
        );

        assert_eq!(camera.world_center, glam::DVec2::ZERO);
        assert!((camera.zoom() - 1.12).abs() < 0.001);
    }

    #[test]
    fn cursor_anchored_zoom_preserves_world_position() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 1.0);
        let anchor = Vec2::new(320.0, 240.0);
        let before = camera.screen_to_world(anchor);
        camera.zoom_at(anchor, 1.0);
        let after = camera.screen_to_world(anchor);
        assert!((before - after).length() < 1.0e-9);
    }

    #[test]
    fn world_to_screen_inverts_screen_to_world() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_000.0, 800.0), 2.0);
        camera.log2_zoom = -1.0;
        camera.world_center = glam::DVec2::new(40.0, -12.0);
        let screen = Vec2::new(120.0, 80.0);
        let world = camera.screen_to_world(screen);
        let roundtrip = camera.world_to_screen(world);
        assert!((f64::from(roundtrip.x) - f64::from(screen.x)).abs() < 0.01);
        assert!((f64::from(roundtrip.y) - f64::from(screen.y)).abs() < 0.01);
    }

    #[test]
    fn drag_and_inertia_continue_in_the_same_direction() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::new(1_000.0, 800.0), 1.0);
        controller.apply_all([
            ViewportInputEvent::PointerDown { x: 100.0, y: 100.0 },
            ViewportInputEvent::PointerMove {
                x: 160.0,
                y: 100.0,
                dt_ms: 16.0,
            },
            ViewportInputEvent::PointerUp,
        ]);

        let after_drag = controller.camera.world_center.x;
        controller.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
        assert!(controller.camera.world_center.x < after_drag);
        assert!(controller.is_animating());
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "reset assigns the exact supplied zoom and the exact origin"
    )]
    fn reset_clears_motion_and_origin() {
        let mut controller = ViewportController::with_initial_zoom(-2.0);
        controller.apply_all([
            ViewportInputEvent::PointerDown { x: 0.0, y: 0.0 },
            ViewportInputEvent::PointerMove {
                x: 80.0,
                y: 20.0,
                dt_ms: 8.0,
            },
            ViewportInputEvent::PointerUp,
        ]);
        controller.reset(-3.0);

        assert_eq!(controller.camera.world_center, glam::DVec2::ZERO);
        assert_eq!(controller.camera.log2_zoom, -3.0);
        assert!(!controller.is_animating());
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "centering must preserve the exact zoom and assign the exact requested center"
    )]
    fn center_on_clears_motion_and_preserves_zoom() {
        let mut controller = ViewportController::with_initial_zoom(-2.0);
        controller.apply_all([
            ViewportInputEvent::PointerDown { x: 0.0, y: 0.0 },
            ViewportInputEvent::PointerMove {
                x: 60.0,
                y: 10.0,
                dt_ms: 8.0,
            },
            ViewportInputEvent::PointerUp,
        ]);
        controller.center_on(glam::DVec2::new(240.0, 180.0));

        assert_eq!(controller.camera.world_center, glam::DVec2::new(240.0, 180.0));
        assert_eq!(controller.camera.log2_zoom, -2.0);
        assert!(!controller.is_animating());
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "cancelling motion must leave every camera bit unchanged"
    )]
    fn cancel_motion_preserves_camera_and_stops_animation() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::new(800.0, 600.0), 1.0);
        controller.apply_all([
            ViewportInputEvent::PointerDown { x: 0.0, y: 0.0 },
            ViewportInputEvent::PointerMove {
                x: 60.0,
                y: 0.0,
                dt_ms: 16.0,
            },
            ViewportInputEvent::PointerUp,
        ]);
        assert!(controller.is_animating());

        let camera = controller.camera;
        controller.cancel_motion();

        assert_eq!(controller.camera, camera);
        assert!(!controller.is_animating());
    }

    #[test]
    fn frontend_camel_case_input_events_deserialize() -> Result<(), serde_json::Error> {
        let pointer_move = serde_json::from_value::<ViewportInputEvent>(serde_json::json!({
            "type": "pointerMove",
            "x": 5.0,
            "y": 8.0,
            "dtMs": 10.0
        }))?;
        assert_eq!(
            pointer_move,
            ViewportInputEvent::PointerMove {
                x: 5.0,
                y: 8.0,
                dt_ms: 10.0
            }
        );

        let scroll_pan = serde_json::from_value::<ViewportInputEvent>(serde_json::json!({
            "type": "scrollPan",
            "deltaX": 1.0,
            "deltaY": -2.0
        }))?;
        assert_eq!(
            scroll_pan,
            ViewportInputEvent::ScrollPan {
                delta_x: 1.0,
                delta_y: -2.0
            }
        );

        let zoom = serde_json::from_value::<ViewportInputEvent>(serde_json::json!({
            "type": "zoom",
            "x": 12.0,
            "y": 24.0,
            "deltaLog2": -0.25
        }))?;
        assert_eq!(
            zoom,
            ViewportInputEvent::Zoom {
                x: 12.0,
                y: 24.0,
                delta_log2: -0.25
            }
        );
        Ok(())
    }

    #[test]
    fn camera_transition_is_interruptible_and_reduced_motion_snaps() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::new(1_000.0, 800.0), 2.0);
        let rect = super::WorldRect {
            min_x: -200.0,
            min_y: -100.0,
            max_x: 200.0,
            max_y: 100.0,
        };
        controller.animate_fit_world_rect(rect, 48.0, 0.28);
        assert!(controller.is_animating());
        controller.apply(ViewportInputEvent::Tick { dt_ms: 40.0 });
        let mid_zoom = controller.camera.log2_zoom;
        assert!(controller.transition_progress().is_some());

        controller.apply(ViewportInputEvent::PointerDown { x: 10.0, y: 10.0 });
        assert!(controller.transition_progress().is_none());
        assert!((controller.camera.log2_zoom - mid_zoom).abs() < 1.0e-9);

        controller.animate_fit_world_rect(rect, 48.0, 0.0);
        assert!(!controller.is_animating());
        let mut snapped = Camera::default();
        snapped.resize(Vec2::new(1_000.0, 800.0), 2.0);
        snapped.fit_world_rect(rect, 48.0);
        assert!((controller.camera.log2_zoom - snapped.log2_zoom).abs() < 1.0e-9);
    }

    #[test]
    fn fill_transition_covers_viewport_and_pan_interrupts_it() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::new(1_200.0, 800.0), 2.0);
        let rect = super::WorldRect::from_xywh(100.0, 50.0, 400.0, 200.0);
        controller.animate_fill_world_rect(rect, 0.28);
        assert!(controller.is_animating());
        controller.tick(0.14);
        controller.apply(ViewportInputEvent::ScrollPan {
            delta_x: 80.0,
            delta_y: 0.0,
        });
        assert!(!controller.is_animating());
        let interrupted = controller.camera;
        controller.tick(0.28);
        assert!((controller.camera.world_center - interrupted.world_center).length() < 1.0e-9);
        controller.animate_fill_world_rect(rect, 0.0);
        assert!(!controller.is_animating());
        assert!((controller.camera.log2_zoom - 2.0).abs() < 1.0e-9);
        assert!((controller.camera.world_center - glam::DVec2::new(300.0, 150.0)).length() < 1.0e-9);
        controller.animate_fill_world_rect(rect, 0.28);
        controller.tick(0.28);
        assert!(!controller.is_animating());
        assert!((controller.camera.log2_zoom - 2.0).abs() < 1.0e-9);
    }

    #[test]
    fn reversing_a_transition_starts_from_the_displayed_pose() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::new(800.0, 600.0), 1.0);
        let fit = super::WorldRect::from_xywh(-80.0, -40.0, 160.0, 80.0);
        controller.animate_fit_world_rect(fit, 0.0, 0.28);
        controller.apply(ViewportInputEvent::Tick { dt_ms: 80.0 });
        let displayed = controller.camera.log2_zoom;
        controller.animate_to_camera(Camera::default(), 0.28);
        assert!((controller.camera.log2_zoom - displayed).abs() < 1.0e-9);
        assert!(controller.is_animating());
    }
}

#[cfg(test)]
mod zoom_limits_tests {
    use super::*;
    #[test]
    fn spatial_fit_keeps_an_anchor_on_screen_during_billion_unit_zoom_and_retargets_from_presentation() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::splat(800.0), 2.0);
        assert!(controller.set_zoom_limits([-32.0, 32.0]));
        let all = WorldRect {
            min_x: 0.0,
            max_x: 900_000_000.0,
            min_y: 0.0,
            max_y: 120.0,
        };
        controller.animate_spatial_fit(all, 24.0, 0.28);
        for _ in 0..32 {
            controller.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
            let point = controller.camera.world_to_screen(DVec2::ZERO);
            assert!((23.9..=400.1).contains(&point.x));
        }
        assert!(!controller.is_animating());
        let narrow = WorldRect {
            min_x: 0.0,
            max_x: 120.0,
            min_y: 0.0,
            max_y: 120.0,
        };
        controller.animate_spatial_fit(narrow, 24.0, 0.28);
        for _ in 0..8 {
            controller.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
            let point = controller.camera.world_to_screen(DVec2::splat(60.0));
            assert!((23.9..=400.1).contains(&point.x));
        }
        let displayed = controller.camera;
        controller.animate_spatial_fit(all, 24.0, 0.28);
        assert_eq!(controller.camera, displayed);
        controller.apply(ViewportInputEvent::ScrollPan {
            delta_x: 40.0,
            delta_y: 0.0,
        });
        let stopped = controller.camera;
        controller.apply(ViewportInputEvent::Tick { dt_ms: 280.0 });
        assert_eq!(controller.camera, stopped);
        controller.animate_spatial_fit(narrow, 24.0, 0.0);
        assert!(!controller.is_animating());
        assert!((controller.camera.world_to_screen(DVec2::ZERO).x - 24.0).abs() < 1e-3);
    }
    #[test]
    fn animated_document_fit_uses_wide_zoom_limits_and_pointer_input_interrupts_it() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::splat(800.0), 2.0);
        assert!(controller.set_zoom_limits([-32.0, 32.0]));
        let rect = WorldRect {
            min_x: -900_000_000.0,
            max_x: 900_000_000.0,
            min_y: -10.0,
            max_y: 10.0,
        };
        let mut expected = controller.camera;
        expected.fit_world_rect_with_limits(rect, 24.0, [-32.0, 32.0]);
        controller.animate_fit_world_rect(rect, 24.0, 0.28);
        assert!(controller.is_animating());
        for _ in 0..32 {
            controller.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
        }
        assert!(!controller.is_animating());
        assert!((controller.camera.log2_zoom - expected.log2_zoom).abs() < 1e-12);
        assert!(controller.camera.log2_zoom < -8.0);
        let left = controller.camera.world_to_screen(DVec2::new(rect.min_x, 0.0));
        assert!((f64::from(left.x) - 24.0).abs() < 1e-3);
        controller.animate_fit_world_rect(
            WorldRect {
                min_x: 0.0,
                max_x: 100.0,
                min_y: 0.0,
                max_y: 100.0,
            },
            24.0,
            0.28,
        );
        controller.apply(ViewportInputEvent::ScrollPan {
            delta_x: 40.0,
            delta_y: 0.0,
        });
        let after = controller.camera;
        controller.apply(ViewportInputEvent::Tick { dt_ms: 280.0 });
        assert_eq!(controller.camera, after);
    }
    #[test]
    fn document_zoom_keeps_its_anchor_and_default_limits_can_be_restored() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::splat(800.0), 2.0);
        controller.camera.world_center = DVec2::new(2000.0, -2000.0);
        let anchor = Vec2::new(320.0, 240.0);
        assert!(controller.set_zoom_limits([-32.0, 32.0]));
        let before = controller.camera.screen_to_world(anchor);
        controller.apply(ViewportInputEvent::Zoom {
            x: anchor.x,
            y: anchor.y,
            delta_log2: -20.0,
        });
        assert!((controller.camera.log2_zoom + 20.0).abs() < 1e-12);
        assert!((before - controller.camera.screen_to_world(anchor)).length() < 1e-6);
        let unchanged = controller;
        assert!(!controller.set_zoom_limits([f64::NAN, 8.0]));
        assert_eq!(controller, unchanged);
        assert!(controller.set_zoom_limits([-8.0, 8.0]));
        assert!((controller.camera.log2_zoom + 8.0).abs() < 1e-12);
    }
}

#[cfg(test)]
mod flight_tests {
    use glam::{DVec2, Vec2};

    use super::{Camera, ViewportController, ViewportInputEvent, WorldRect};

    fn controller() -> ViewportController {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::new(1_200.0, 800.0), 1.0);
        controller
    }

    fn settle(controller: &mut ViewportController) -> f32 {
        let mut elapsed = 0.0;
        while controller.is_animating() {
            controller.apply(ViewportInputEvent::Tick { dt_ms: 8.333 });
            elapsed += 0.008_333;
            assert!(elapsed < 3.0, "camera never settled");
        }
        elapsed
    }

    fn fitted(rect: WorldRect) -> Camera {
        let mut target = controller();
        target.fit_world_rect(rect, 48.0);
        target.camera
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "a landed flight is exactly on its destination, which is the contract"
    )]
    fn a_flight_travels_then_lands_exactly_on_its_destination() {
        let rect = WorldRect::from_xywh(2_000.0, 600.0, 800.0, 500.0);
        let target = fitted(rect);
        let mut flying = controller();
        flying.fly_to_camera(target);
        assert!(flying.is_flying() && flying.is_animating());
        assert_eq!(
            flying.camera.world_center,
            DVec2::ZERO,
            "the flight starts where the camera is"
        );
        assert_eq!(flying.flight_target(), Some(target));

        flying.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
        let partway = flying.camera.world_center;
        assert!(partway.x > 0.0 && partway.x < target.world_center.x);

        let elapsed = settle(&mut flying);
        assert!(elapsed < 1.0, "a flight lands within a second, took {elapsed} s");
        assert_eq!(flying.camera, target);
        assert!(!flying.is_flying());
    }

    #[test]
    fn direct_manipulation_stops_a_flight_where_it_is() {
        let mut target = controller().camera;
        target.world_center = DVec2::new(5_000.0, 0.0);
        let mut flying = controller();
        flying.fly_to_camera(target);
        flying.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
        let caught = flying.camera.world_center;
        flying.apply(ViewportInputEvent::PointerDown { x: 10.0, y: 10.0 });
        assert!(!flying.is_flying());
        flying.apply(ViewportInputEvent::PointerUp);
        flying.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
        assert_eq!(flying.camera.world_center, caught);

        flying.fly_to_camera(target);
        flying.apply(ViewportInputEvent::Zoom {
            x: 600.0,
            y: 400.0,
            delta_log2: 0.5,
        });
        assert!(!flying.is_animating());
    }

    #[test]
    fn asking_again_for_the_same_destination_does_not_restart_the_flight() {
        let mut target = controller().camera;
        target.world_center = DVec2::new(1_200.0, 0.0);
        target.log2_zoom = 1.0;
        let mut flying = controller();
        flying.fly_to_camera(target);
        for _ in 0..10 {
            flying.apply(ViewportInputEvent::Tick { dt_ms: 8.333 });
        }
        let before = flying.camera;
        flying.fly_to_camera(target);
        assert_eq!(flying.camera, before);
        flying.apply(ViewportInputEvent::Tick { dt_ms: 8.333 });
        assert!(flying.camera.world_center.x > before.world_center.x);
    }

    #[test]
    #[allow(clippy::float_cmp, reason = "landing assigns the exact destination")]
    fn landing_and_the_zoom_limits_hold() {
        let mut target = controller().camera;
        target.world_center = DVec2::new(300.0, 0.0);
        target.log2_zoom = 20.0;
        let mut flying = controller();
        flying.fly_to_camera(target);
        flying.land_flight();
        assert!(!flying.is_animating());
        assert_eq!(flying.camera.world_center, DVec2::new(300.0, 0.0));
        assert_eq!(
            flying.camera.log2_zoom, 8.0,
            "the destination is clamped to the zoom limits"
        );
    }

    #[test]
    fn a_timed_transition_and_a_flight_replace_each_other() {
        let rect = WorldRect::from_xywh(2_000.0, 600.0, 800.0, 500.0);
        let mut controller = controller();
        controller.animate_fit_world_rect(rect, 48.0, 0.3);
        controller.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
        let displayed = controller.camera;
        controller.fly_to_camera(fitted(rect));
        assert!(controller.is_flying());
        assert!(controller.transition_progress().is_none());
        assert_eq!(
            controller.camera, displayed,
            "the flight starts from the displayed pose"
        );

        controller.animate_fit_world_rect(rect, 48.0, 0.3);
        assert!(!controller.is_flying());
        assert!(controller.transition_progress().is_some());
    }
}
