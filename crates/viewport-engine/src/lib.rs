mod motion;
mod scene;

pub use motion::{CameraTransition, DEFAULT_CAMERA_SPRING_FREQUENCY};

pub use scene::{SceneNode, SpatialHash, WorldRect};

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

    pub fn zoom_at(&mut self, anchor_px: Vec2, delta_log2: f64) {
        let before = self.screen_to_world(anchor_px);
        self.log2_zoom = (self.log2_zoom + delta_log2).clamp(-8.0, 8.0);
        let after = self.screen_to_world(anchor_px);
        self.world_center += before - after;
    }

    pub fn fit_world_rect(&mut self, rect: WorldRect, margin_px: f32) {
        let width = (rect.max_x - rect.min_x).max(1.0);
        let height = (rect.max_y - rect.min_y).max(1.0);
        let margin = margin_px.max(0.0) * 2.0;
        let available_width = f64::from((self.viewport_px.x - margin).max(1.0));
        let available_height = f64::from((self.viewport_px.y - margin).max(1.0));
        let zoom = (available_width / width)
            .min(available_height / height)
            .clamp(2.0_f64.powi(-8), 2.0_f64.powi(8));

        self.world_center = DVec2::new((rect.min_x + rect.max_x) * 0.5, (rect.min_y + rect.max_y) * 0.5);
        self.log2_zoom = zoom.log2();
    }
}

/// Frame-coalesced input expressed in logical viewport pixels.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ViewportInputEvent {
    PointerDown {
        x: f32,
        y: f32,
    },
    PointerMove {
        x: f32,
        y: f32,
        dt_ms: f32,
    },
    PointerUp,
    /// A fine pointer moving with no button held; drives hover feedback only.
    PointerHover {
        x: f32,
        y: f32,
    },
    /// The fine pointer left the viewport.
    PointerLeave,
    ScrollPan {
        delta_x: f32,
        delta_y: f32,
    },
    Zoom {
        x: f32,
        y: f32,
        delta_log2: f64,
    },
    Tick {
        dt_ms: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct DragState {
    position_px: Vec2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportController {
    pub camera: Camera,
    drag: Option<DragState>,
    velocity_px_per_second: Vec2,
    friction_per_second: f32,
    transition: Option<CameraTransition>,
    reduced_motion: bool,
}

impl Default for ViewportController {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            drag: None,
            velocity_px_per_second: Vec2::ZERO,
            friction_per_second: 8.5,
            transition: None,
            reduced_motion: false,
        }
    }
}

impl ViewportController {
    #[must_use]
    pub fn with_initial_zoom(log2_zoom: f64) -> Self {
        let mut controller = Self::default();
        controller.camera.log2_zoom = log2_zoom.clamp(-8.0, 8.0);
        controller
    }

    pub fn apply(&mut self, event: ViewportInputEvent) {
        match event {
            ViewportInputEvent::PointerDown { x, y } => self.pointer_down(Vec2::new(x, y)),
            ViewportInputEvent::PointerMove { x, y, dt_ms } => {
                self.pointer_move(Vec2::new(x, y), milliseconds(dt_ms));
            }
            ViewportInputEvent::PointerUp => self.pointer_up(),
            // Hover never moves the camera.
            ViewportInputEvent::PointerHover { .. } | ViewportInputEvent::PointerLeave => {}
            ViewportInputEvent::ScrollPan { delta_x, delta_y } => {
                self.transition = None;
                self.camera.pan_screen_delta(Vec2::new(delta_x, delta_y));
                self.velocity_px_per_second = Vec2::ZERO;
            }
            ViewportInputEvent::Zoom { x, y, delta_log2 } => {
                self.transition = None;
                self.camera.zoom_at(Vec2::new(x, y), delta_log2);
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
        self.transition = None;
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
        if self.drag.is_some() || dt_seconds <= 0.0 {
            return;
        }

        if let Some(transition) = self.transition.as_mut() {
            let settled = transition.step(f64::from(dt_seconds));
            let (world_center, log2_zoom) = transition.sample();
            self.camera.world_center = world_center;
            self.camera.log2_zoom = log2_zoom;
            if settled {
                self.transition = None;
            }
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
        self.camera.log2_zoom = log2_zoom.clamp(-8.0, 8.0);
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        self.transition = None;
    }

    pub const fn center_on(&mut self, world_center: DVec2) {
        self.camera.world_center = world_center;
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        self.transition = None;
    }

    pub const fn set_camera(&mut self, camera: Camera) {
        self.camera = camera;
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        self.transition = None;
    }

    /// Stop an active drag or inertial movement without changing the camera.
    /// Native viewport tools use this when they temporarily take ownership of
    /// pointer input, for example while manipulating a crop rectangle.
    pub const fn cancel_motion(&mut self) {
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        self.transition = None;
    }

    pub fn fit_world_rect(&mut self, rect: WorldRect, margin_px: f32) {
        self.camera.fit_world_rect(rect, margin_px);
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        self.transition = None;
    }

    /// When enabled, every programmatic camera move lands immediately instead
    /// of travelling. Direct manipulation (drag, wheel, pinch) is unaffected.
    pub const fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
        if reduced_motion && let Some(transition) = self.transition.take() {
            let (world_center, log2_zoom) = transition.target();
            self.camera.world_center = world_center;
            self.camera.log2_zoom = log2_zoom;
        }
    }

    #[must_use]
    pub const fn reduced_motion(self) -> bool {
        self.reduced_motion
    }

    /// Travel to a camera with an interruptible, critically damped spring.
    ///
    /// Re-targeting an in-flight transition keeps its velocity, so repeated
    /// requests for the same destination never restart the motion. Any direct
    /// manipulation cancels it.
    pub fn animate_to(&mut self, world_center: DVec2, log2_zoom: f64) {
        let log2_zoom = log2_zoom.clamp(-8.0, 8.0);
        self.drag = None;
        self.velocity_px_per_second = Vec2::ZERO;
        if self.reduced_motion {
            self.transition = None;
            self.camera.world_center = world_center;
            self.camera.log2_zoom = log2_zoom;
            return;
        }
        let from = (self.camera.world_center, self.camera.log2_zoom);
        let next = match self.transition {
            Some(current) if current.targets(world_center, log2_zoom) => return,
            Some(current) => current.retarget(from, (world_center, log2_zoom)),
            None => CameraTransition::new(from, (world_center, log2_zoom), DEFAULT_CAMERA_SPRING_FREQUENCY),
        };
        self.transition = (!next.is_trivial(self.camera.zoom())).then_some(next);
        if self.transition.is_none() {
            self.camera.world_center = world_center;
            self.camera.log2_zoom = log2_zoom;
        }
    }

    pub fn animate_fit_world_rect(&mut self, rect: WorldRect, margin_px: f32) {
        let mut target = self.camera;
        target.fit_world_rect(rect, margin_px);
        self.animate_to(target.world_center, target.log2_zoom);
    }

    pub fn animate_center_on(&mut self, world_center: DVec2) {
        let log2_zoom = self
            .transition
            .map_or(self.camera.log2_zoom, |transition| transition.target().1);
        self.animate_to(world_center, log2_zoom);
    }

    pub fn animate_reset(&mut self, log2_zoom: f64) {
        self.animate_to(DVec2::ZERO, log2_zoom);
    }

    /// The camera the controller is travelling towards, or the current one.
    #[must_use]
    pub const fn target_camera(self) -> Camera {
        let mut camera = self.camera;
        if let Some(transition) = self.transition {
            (camera.world_center, camera.log2_zoom) = transition.target();
        }
        camera
    }

    #[must_use]
    pub const fn is_transitioning(self) -> bool {
        self.transition.is_some()
    }

    #[must_use]
    pub fn is_animating(self) -> bool {
        self.drag.is_none()
            && (self.transition.is_some() || self.velocity_px_per_second.length_squared() >= 0.25)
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
        let pair_center = (fourth_center + fifth_center) * 0.5;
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

    fn settle(controller: &mut ViewportController) -> f32 {
        let mut elapsed = 0.0;
        while controller.is_animating() {
            controller.apply(ViewportInputEvent::Tick { dt_ms: 8.333 });
            elapsed += 0.008_333;
            assert!(elapsed < 3.0, "camera never settled");
        }
        elapsed
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "a settled flight lands exactly on the fitted camera, which is the contract"
    )]
    fn animated_fit_travels_then_lands_on_the_instant_fit() {
        let rect = super::WorldRect {
            min_x: 2_000.0,
            min_y: 600.0,
            max_x: 2_800.0,
            max_y: 1_100.0,
        };
        let mut instant = ViewportController::default();
        instant.camera.resize(Vec2::new(1_200.0, 800.0), 1.0);
        instant.fit_world_rect(rect, 48.0);

        let mut animated = ViewportController::default();
        animated.camera.resize(Vec2::new(1_200.0, 800.0), 1.0);
        animated.animate_fit_world_rect(rect, 48.0);
        assert!(animated.is_animating());
        assert_eq!(
            animated.camera.world_center,
            glam::DVec2::ZERO,
            "the flight starts where the camera is"
        );
        assert_eq!(animated.target_camera(), instant.camera);

        animated.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
        let partway = animated.camera.world_center;
        assert!(partway.x > 0.0 && partway.x < instant.camera.world_center.x);

        let elapsed = settle(&mut animated);
        assert!(elapsed < 1.0);
        assert_eq!(animated.camera, instant.camera);
    }

    #[test]
    fn direct_manipulation_interrupts_a_flight_where_it_is() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::new(1_000.0, 800.0), 1.0);
        controller.animate_center_on(glam::DVec2::new(5_000.0, 0.0));
        controller.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
        let caught = controller.camera.world_center;
        controller.apply(ViewportInputEvent::PointerDown { x: 10.0, y: 10.0 });
        assert!(!controller.is_transitioning());
        controller.apply(ViewportInputEvent::PointerUp);
        controller.apply(ViewportInputEvent::Tick { dt_ms: 16.0 });
        assert_eq!(controller.camera.world_center, caught);

        controller.animate_center_on(glam::DVec2::new(5_000.0, 0.0));
        controller.apply(ViewportInputEvent::Zoom {
            x: 500.0,
            y: 400.0,
            delta_log2: 0.5,
        });
        assert!(!controller.is_animating());
    }

    #[test]
    fn repeating_the_same_target_does_not_restart_the_flight() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::new(1_000.0, 800.0), 1.0);
        controller.animate_to(glam::DVec2::new(1_200.0, 0.0), 1.0);
        for _ in 0..10 {
            controller.apply(ViewportInputEvent::Tick { dt_ms: 8.333 });
        }
        let before = controller.camera;
        controller.animate_to(glam::DVec2::new(1_200.0, 0.0), 1.0);
        assert_eq!(controller.camera, before);
        controller.apply(ViewportInputEvent::Tick { dt_ms: 8.333 });
        assert!(controller.camera.world_center.x > before.world_center.x);
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "reduced motion must assign the exact destination"
    )]
    fn reduced_motion_lands_immediately() {
        let mut controller = ViewportController::default();
        controller.camera.resize(Vec2::new(1_000.0, 800.0), 1.0);
        controller.animate_to(glam::DVec2::new(300.0, 0.0), 0.0);
        controller.set_reduced_motion(true);
        assert!(!controller.is_animating());
        assert_eq!(controller.camera.world_center, glam::DVec2::new(300.0, 0.0));

        controller.animate_reset(-3.0);
        assert!(!controller.is_animating());
        assert_eq!(controller.camera.world_center, glam::DVec2::ZERO);
        assert_eq!(controller.camera.log2_zoom, -3.0);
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

        let hover = serde_json::from_value::<ViewportInputEvent>(serde_json::json!({
            "type": "pointerHover",
            "x": 3.0,
            "y": 4.0
        }))?;
        assert_eq!(hover, ViewportInputEvent::PointerHover { x: 3.0, y: 4.0 });
        let leave =
            serde_json::from_value::<ViewportInputEvent>(serde_json::json!({ "type": "pointerLeave" }))?;
        assert_eq!(leave, ViewportInputEvent::PointerLeave);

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
}
